use anyhow::{anyhow, Context, Result};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use tokio::process::Command;

use crate::config::{OutputFormat, Preset};
use crate::image_converter::{decode_image, flatten_alpha_white};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// =============================================================================
// 1. Structured Data Converter (JSON <-> YAML <-> TOML <-> CSV) - Pure Rust
// =============================================================================

pub fn convert_data_native(input: &Path, output: &Path, preset: &Preset) -> Result<()> {
    let raw = std::fs::read_to_string(input)
        .with_context(|| format!("Falha ao ler arquivo de dados {}", input.display()))?;
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let value: Value = match ext.as_str() {
        "json" => serde_json::from_str(&raw).context("JSON de entrada invalido")?,
        "yaml" | "yml" => serde_yml::from_str(&raw).context("YAML de entrada invalido")?,
        "toml" => {
            let tv: toml::Value = toml::from_str(&raw).context("TOML de entrada invalido")?;
            serde_json::to_value(tv)?
        }
        "csv" => parse_csv_to_json(&raw)?,
        other => return Err(anyhow!("Formato de dados de entrada nao suportado: .{other}")),
    };

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    match preset.output_format {
        OutputFormat::Json => {
            let out_str = serde_json::to_string_pretty(&value)?;
            std::fs::write(output, out_str)?;
        }
        OutputFormat::Yaml => {
            let out_str = serde_yml::to_string(&value)?;
            std::fs::write(output, out_str)?;
        }
        OutputFormat::Toml => {
            let normalized = match value {
                Value::Object(_) => value,
                other => {
                    let mut m = Map::new();
                    m.insert("items".into(), other);
                    Value::Object(m)
                }
            };
            let out_str = toml::to_string_pretty(&normalized)
                .context("Nao foi possivel serializar estrutura para TOML (verifique valores null)")?;
            std::fs::write(output, out_str)?;
        }
        OutputFormat::Csv => {
            let out_str = serialize_json_to_csv(&value)?;
            std::fs::write(output, out_str)?;
        }
        other => return Err(anyhow!("Formato de dados de saida nao suportado: {:?}", other)),
    }

    Ok(())
}

fn parse_csv_to_json(raw: &str) -> Result<Value> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(raw.as_bytes());
    let headers: Vec<String> = rdr
        .headers()
        .context("CSV sem cabecalho")?
        .iter()
        .map(String::from)
        .collect();

    let mut rows = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let mut obj = Map::new();
        for (idx, h) in headers.iter().enumerate() {
            let cell = rec.get(idx).unwrap_or("");
            obj.insert(h.clone(), Value::String(cell.to_string()));
        }
        rows.push(Value::Object(obj));
    }
    Ok(Value::Array(rows))
}

fn serialize_json_to_csv(val: &Value) -> Result<String> {
    let rows: Vec<Map<String, Value>> = match val {
        Value::Array(arr) => arr
            .iter()
            .map(|item| match item {
                Value::Object(m) => m.clone(),
                other => {
                    let mut m = Map::new();
                    m.insert("value".into(), other.clone());
                    m
                }
            })
            .collect(),
        Value::Object(m) => {
            // If object wraps an array like {"items": [...]}, flatten that array
            if m.len() == 1 {
                if let Some(Value::Array(arr)) = m.values().next() {
                    arr.iter()
                        .map(|item| match item {
                            Value::Object(obj) => obj.clone(),
                            other => {
                                let mut single = Map::new();
                                single.insert("value".into(), other.clone());
                                single
                            }
                        })
                        .collect()
                } else {
                    vec![m.clone()]
                }
            } else {
                vec![m.clone()]
            }
        }
        other => {
            let mut m = Map::new();
            m.insert("value".into(), other.clone());
            vec![m]
        }
    };

    let mut col_set = BTreeSet::new();
    for r in &rows {
        for k in r.keys() {
            col_set.insert(k.clone());
        }
    }
    let cols: Vec<String> = col_set.into_iter().collect();

    let mut wtr = csv::Writer::from_writer(Vec::new());
    wtr.write_record(&cols)?;
    for r in &rows {
        let record: Vec<String> = cols
            .iter()
            .map(|c| match r.get(c) {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(Value::Bool(b)) => b.to_string(),
                Some(Value::Number(n)) => n.to_string(),
                Some(other) => other.to_string(),
            })
            .collect();
        wtr.write_record(&record)?;
    }
    let bytes = wtr.into_inner()?;
    Ok(String::from_utf8(bytes)?)
}

// =============================================================================
// 2. Archive Converter (ZIP / TAR / TAR.GZ / 7Z) - Pure Rust
// =============================================================================

pub fn convert_archive_native(input: &Path, output: &Path, preset: &Preset) -> Result<()> {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging = std::env::temp_dir().join(format!(
        "xconversion_arc_{}_{}",
        std::process::id(),
        unique
    ));
    std::fs::create_dir_all(&staging)?;

    let res = (|| -> Result<()> {
        extract_archive(input, &staging)?;
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match preset.output_format {
            OutputFormat::Zip => pack_zip(&staging, output)?,
            OutputFormat::TarGz => pack_targz(&staging, output)?,
            OutputFormat::SevenZ => sevenz_rust2::compress_to_path(&staging, output)
                .map_err(|e| anyhow!("Falha ao compactar 7z: {e}"))?,
            other => {
                return Err(anyhow!(
                    "Formato de arquivo compactado nao suportado: {:?}",
                    other
                ))
            }
        }
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&staging);
    res
}

fn extract_archive(input: &Path, dest: &Path) -> Result<()> {
    let name_lower = input
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if name_lower.ends_with(".zip") {
        let file = File::open(input)?;
        let mut zip = zip::ZipArchive::new(file)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let outpath = dest.join(enclosed);
            if entry.is_dir() {
                std::fs::create_dir_all(&outpath)?;
            } else {
                if let Some(parent) = outpath.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out = File::create(&outpath)?;
                std::io::copy(&mut entry, &mut out)?;
            }
        }
        Ok(())
    } else if name_lower.ends_with(".tar.gz") || name_lower.ends_with(".tgz") {
        let file = File::open(input)?;
        let dec = GzDecoder::new(file);
        let mut archive = tar::Archive::new(dec);
        archive.unpack(dest)?;
        Ok(())
    } else if name_lower.ends_with(".tar") {
        let file = File::open(input)?;
        let mut archive = tar::Archive::new(file);
        archive.unpack(dest)?;
        Ok(())
    } else if name_lower.ends_with(".gz") {
        let file = File::open(input)?;
        let mut dec = GzDecoder::new(file);
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("output");
        let mut out = File::create(dest.join(stem))?;
        std::io::copy(&mut dec, &mut out)?;
        Ok(())
    } else if name_lower.ends_with(".7z") {
        sevenz_rust2::decompress_file(input, dest)
            .map_err(|e| anyhow!("Falha ao extrair 7z: {e}"))?;
        Ok(())
    } else {
        Err(anyhow!("Formato de arquivo compactado nao suportado: {}", input.display()))
    }
}

fn pack_zip(src_dir: &Path, output: &Path) -> Result<()> {
    let file = File::create(output)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut files = Vec::new();
    collect_files_recursive(src_dir, src_dir, &mut files)?;
    for (rel, full) in files {
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        zip.start_file(rel_str, options)?;
        let mut f = File::open(full)?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        zip.write_all(&buf)?;
    }
    zip.finish()?;
    Ok(())
}

fn pack_targz(src_dir: &Path, output: &Path) -> Result<()> {
    let file = File::create(output)?;
    let enc = GzEncoder::new(file, Compression::default());
    let mut tar_builder = tar::Builder::new(enc);
    tar_builder.append_dir_all(".", src_dir)?;
    let enc = tar_builder.into_inner()?;
    enc.finish()?;
    Ok(())
}

fn collect_files_recursive(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(root)?.to_path_buf();
            out.push((rel, path));
        }
    }
    Ok(())
}

// =============================================================================
// 3. Native Image -> PDF (Pure Rust PDF 1.4 DCTDecode wrapper)
// =============================================================================

pub fn convert_image_to_pdf_native(input: &Path, output: &Path, quality: u8) -> Result<()> {
    let img = decode_image(input)?;
    let rgb = flatten_alpha_white(&img);
    let (w, h) = rgb.dimensions();

    let mut jpg_bytes = Vec::new();
    {
        let mut enc =
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg_bytes, quality.clamp(10, 100));
        enc.encode_image(&image::DynamicImage::ImageRgb8(rgb))?;
    }

    // Fit within max 792pt page dimension while preserving aspect ratio (1px = 0.75pt @ 96dpi)
    let pt_w = (w as f64) * 0.75;
    let pt_h = (h as f64) * 0.75;

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let file = File::create(output)?;
    let mut out = BufWriter::new(file);

    let mut pdf = Vec::<u8>::new();
    let mut offsets = Vec::<usize>::new();

    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    // 1: Catalog
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // 2: Pages
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");

    // 3: Page
    offsets.push(pdf.len());
    let page_obj = format!(
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pt_w:.2} {pt_h:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\nendobj\n"
    );
    pdf.extend_from_slice(page_obj.as_bytes());

    // 4: Image XObject
    offsets.push(pdf.len());
    let img_header = format!(
        "4 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
        jpg_bytes.len()
    );
    pdf.extend_from_slice(img_header.as_bytes());
    pdf.extend_from_slice(&jpg_bytes);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    // 5: Content stream
    let content_stream = format!("q\n{pt_w:.2} 0 0 {pt_h:.2} 0 0 cm\n/Im0 Do\nQ\n");
    offsets.push(pdf.len());
    let content_obj = format!(
        "5 0 obj\n<< /Length {} >>\nstream\n{content_stream}endstream\nendobj\n",
        content_stream.len()
    );
    pdf.extend_from_slice(content_obj.as_bytes());

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            6
        )
        .as_bytes(),
    );

    out.write_all(&pdf)?;
    out.flush()?;
    Ok(())
}

// =============================================================================
// 4. Pandoc Document Converter
// =============================================================================

pub async fn convert_with_pandoc(
    pandoc_path: &Path,
    input: &Path,
    output: &Path,
    preset: &Preset,
) -> Result<()> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let in_ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut cmd = Command::new(pandoc_path);
    if in_ext == "txt" {
        cmd.args(["-f", "markdown"]);
    }
    cmd.arg(input);

    match preset.output_format {
        OutputFormat::Html | OutputFormat::Epub | OutputFormat::Rtf => {
            cmd.arg("--standalone");
        }
        OutputFormat::Markdown => {
            cmd.args(["-t", "gfm"]);
        }
        OutputFormat::Txt => {
            cmd.args(["-t", "plain"]);
        }
        _ => {}
    }

    cmd.arg("-o").arg(output);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .await
        .with_context(|| format!("Falha ao executar Pandoc em {}", input.display()))?;

    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(anyhow!("Pandoc falhou: {}", stderr.trim()))
    }
}

// =============================================================================
// 5. LibreOffice Headless Converter
// =============================================================================

pub async fn convert_with_libreoffice(
    soffice_path: &Path,
    input: &Path,
    output: &Path,
    target_ext: &str,
) -> Result<()> {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_out = std::env::temp_dir().join(format!(
        "xconversion_lo_{}_{}",
        std::process::id(),
        unique
    ));
    std::fs::create_dir_all(&tmp_out)?;

    let mut cmd = Command::new(soffice_path);
    cmd.args([
        "--headless",
        "--norestore",
        "--convert-to",
        target_ext,
        "--outdir",
    ])
    .arg(&tmp_out)
    .arg(input);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .await
        .with_context(|| format!("Falha ao executar LibreOffice em {}", input.display()))?;

    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&tmp_out);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!("LibreOffice falhou: {}", stderr.trim()));
    }

    let generated = std::fs::read_dir(&tmp_out)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.is_file());

    let Some(gen_path) = generated else {
        let _ = std::fs::remove_dir_all(&tmp_out);
        return Err(anyhow!("LibreOffice nao gerou arquivo de saida"));
    };

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(&gen_path, output).is_err() {
        std::fs::copy(&gen_path, output)?;
    }
    let _ = std::fs::remove_dir_all(&tmp_out);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{extra_pack_presets, ExtraPackId};
    use image::{ImageBuffer, Rgba};

    #[test]
    fn data_roundtrips_json_yaml_toml_csv() {
        let tmp = std::env::temp_dir().join("xconversion_data_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let src_json = tmp.join("items.json");
        std::fs::write(
            &src_json,
            r#"[{"name":"Alice","age":30},{"name":"Bob","age":25}]"#,
        )
        .unwrap();

        let presets = extra_pack_presets(ExtraPackId::DataStructured);
        let to_yaml = presets.iter().find(|p| p.output_format == OutputFormat::Yaml).unwrap();
        let to_toml = presets.iter().find(|p| p.output_format == OutputFormat::Toml).unwrap();
        let to_csv = presets.iter().find(|p| p.output_format == OutputFormat::Csv).unwrap();
        let to_json = presets.iter().find(|p| p.output_format == OutputFormat::Json).unwrap();

        let yaml_path = tmp.join("items.yaml");
        let toml_path = tmp.join("items.toml");
        let csv_path = tmp.join("items.csv");
        let json_back = tmp.join("items_back.json");

        convert_data_native(&src_json, &yaml_path, to_yaml).unwrap();
        convert_data_native(&yaml_path, &toml_path, to_toml).unwrap();
        convert_data_native(&toml_path, &csv_path, to_csv).unwrap();
        convert_data_native(&csv_path, &json_back, to_json).unwrap();

        let csv_txt = std::fs::read_to_string(&csv_path).unwrap();
        assert!(csv_txt.contains("Alice"));
        assert!(csv_txt.contains("Bob"));
        let back_txt = std::fs::read_to_string(&json_back).unwrap();
        assert!(back_txt.contains("Alice"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn archive_roundtrips_zip_targz_7z() {
        let tmp = std::env::temp_dir().join("xconversion_arc_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let src_zip = tmp.join("bundle.zip");
        {
            let f = File::create(&src_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("hello.txt", opts).unwrap();
            zw.write_all(b"XConversion Archive Test").unwrap();
            zw.finish().unwrap();
        }

        let presets = extra_pack_presets(ExtraPackId::Archives);
        let to_tgz = presets.iter().find(|p| p.output_format == OutputFormat::TarGz).unwrap();
        let to_7z = presets.iter().find(|p| p.output_format == OutputFormat::SevenZ).unwrap();
        let to_zip = presets.iter().find(|p| p.output_format == OutputFormat::Zip).unwrap();

        let tgz_path = tmp.join("bundle.tar.gz");
        let sz_path = tmp.join("bundle.7z");
        let zip_back = tmp.join("bundle_back.zip");

        convert_archive_native(&src_zip, &tgz_path, to_tgz).unwrap();
        convert_archive_native(&tgz_path, &sz_path, to_7z).unwrap();
        convert_archive_native(&sz_path, &zip_back, to_zip).unwrap();

        let zf = File::open(&zip_back).unwrap();
        let mut zr = zip::ZipArchive::new(zf).unwrap();
        let mut entry = zr.by_name("hello.txt").unwrap();
        let mut content = String::new();
        entry.read_to_string(&mut content).unwrap();
        assert_eq!(content, "XConversion Archive Test");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn native_image_to_pdf_writes_valid_pdf_header() {
        let tmp = std::env::temp_dir().join("xconversion_pdf_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let src_png = tmp.join("doc.png");
        let img = ImageBuffer::from_pixel(120u32, 80u32, Rgba([255u8, 0, 0, 255]));
        img.save(&src_png).unwrap();

        let out_pdf = tmp.join("doc.pdf");
        convert_image_to_pdf_native(&src_png, &out_pdf, 88).unwrap();

        let bytes = std::fs::read(&out_pdf).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(bytes.windows(5).any(|w| w == b"%%EOF"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
