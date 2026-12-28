use crate::detect::is_office_zip_extension;
use crate::error::{CompactorError, Result};
use crate::image_engine::recompress_image_bytes;
use crate::types::DocumentSettings;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

fn compress_office_container(
    input_path: &Path,
    output_path: &Path,
    settings: &DocumentSettings,
) -> Result<()> {
    let infile = File::open(input_path)?;
    let mut archive =
        ZipArchive::new(infile).map_err(|e| CompactorError::Archive(e.to_string()))?;

    let outfile = File::create(output_path)?;
    let mut writer = ZipWriter::new(outfile);
    let level = settings.zip_level.clamp(0, 9) as i64;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| CompactorError::Archive(e.to_string()))?;
        let name = entry.name().to_string();

        if entry.is_dir() {
            writer
                .add_directory(name, SimpleFileOptions::default())
                .map_err(|e| CompactorError::Archive(e.to_string()))?;
            continue;
        }

        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;

        let lower = name.to_ascii_lowercase();
        let is_media = lower.contains("/media/")
            || lower.contains("/images/")
            || lower.starts_with("media/")
            || lower.starts_with("images/");

        if settings.recompress_office_media && is_media {
            if let Some(ext) = Path::new(&lower).extension().and_then(|s| s.to_str()) {
                if matches!(ext, "jpg" | "jpeg" | "png") {
                    if let Some(smaller) = recompress_image_bytes(
                        &data,
                        ext,
                        settings.image_quality,
                        settings.max_image_dimension,
                    ) {
                        data = smaller;
                    }
                }
            }
        }

        // mimetype in EPUB / ODT must stay stored first uncompressed
        let method = if lower == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };

        let opts = if method == CompressionMethod::Stored {
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
        } else {
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(level))
        };

        writer
            .start_file(name, opts)
            .map_err(|e| CompactorError::Archive(e.to_string()))?;
        writer.write_all(&data)?;
    }

    writer
        .finish()
        .map_err(|e| CompactorError::Archive(e.to_string()))?;
    Ok(())
}

fn minify_svg(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut s = text;

    // Strip XML comments
    while let Some(start) = s.find("<!--") {
        out.push_str(&s[..start]);
        if let Some(end) = s[start + 4..].find("-->") {
            s = &s[start + 4 + end + 3..];
        } else {
            s = "";
            break;
        }
    }
    out.push_str(s);

    // Strip <metadata>...</metadata>
    let mut cleaned = String::with_capacity(out.len());
    let mut cur = out.as_str();
    while let Some(start) = cur.find("<metadata") {
        cleaned.push_str(&cur[..start]);
        if let Some(end) = cur[start..].find("</metadata>") {
            cur = &cur[start + end + 11..];
        } else {
            cur = "";
            break;
        }
    }
    cleaned.push_str(cur);

    // Collapse runs of whitespace between tags
    let mut final_str = String::with_capacity(cleaned.len());
    let mut prev_ws = false;
    for ch in cleaned.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                final_str.push(' ');
                prev_ws = true;
            }
        } else {
            prev_ws = false;
            final_str.push(ch);
        }
    }
    final_str.replace("> <", "><").trim().to_string()
}

pub fn compress_document(
    input_path: &Path,
    output_path: &Path,
    settings: &DocumentSettings,
) -> Result<()> {
    let ext = input_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if is_office_zip_extension(&ext) {
        return compress_office_container(input_path, output_path, settings);
    }

    if settings.minify_svg_json && ext == "svg" {
        let text = std::fs::read_to_string(input_path)?;
        let min = minify_svg(&text);
        std::fs::write(output_path, min)?;
        return Ok(());
    }

    if settings.minify_svg_json && ext == "json" {
        let text = std::fs::read_to_string(input_path)?;
        let val: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| CompactorError::InvalidConfig(format!("JSON inválido: {e}")))?;
        let min = serde_json::to_string(&val)
            .map_err(|e| CompactorError::InvalidConfig(format!("Falha ao serializar JSON: {e}")))?;
        std::fs::write(output_path, min)?;
        return Ok(());
    }

    // Fallback for plain text / xml / html / csv / log: zstd or copy (handled by archive fallback)
    Err(CompactorError::Unsupported(format!(
        "Documento .{ext} deve ser compactado via arquivo (.zst/.7z/.zip)."
    )))
}
