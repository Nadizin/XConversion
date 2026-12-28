use crate::error::{CompactorError, Result};
use crate::types::{ArchiveFormat, ArchiveSettings, ZipMethod};
use bzip2::read::BzDecoder;
use bzip2::write::BzEncoder;
use bzip2::Compression as BzCompression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression as GzCompression;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

fn write_tar_bytes(inputs: &[PathBuf]) -> Result<Vec<u8>> {
    let mut tar_buf = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_buf);
        for p in inputs {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("file");
            if p.is_file() {
                let mut f = File::open(p)?;
                builder.append_file(name, &mut f)?;
            } else if p.is_dir() {
                builder.append_dir_all(name, p)?;
            }
        }
        builder.finish()?;
    }
    Ok(tar_buf)
}

fn write_zip(inputs: &[PathBuf], output_path: &Path, method: ZipMethod, level: u8) -> Result<()> {
    let out = File::create(output_path)?;
    let mut writer = ZipWriter::new(BufWriter::new(out));

    let (cm, comp_level): (CompressionMethod, Option<i64>) = match method {
        ZipMethod::Store => (CompressionMethod::Stored, None),
        ZipMethod::Deflate => (CompressionMethod::Deflated, Some(level.clamp(0, 9) as i64)),
        ZipMethod::Bzip2 => (CompressionMethod::Bzip2, Some(level.clamp(1, 9) as i64)),
        ZipMethod::Zstd => (CompressionMethod::Zstd, Some(level.clamp(1, 22) as i64)),
    };

    for p in inputs {
        if p.is_file() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("file");
            let mut opts = SimpleFileOptions::default().compression_method(cm);
            if let Some(lv) = comp_level {
                opts = opts.compression_level(Some(lv));
            }
            writer
                .start_file(name, opts)
                .map_err(|e| CompactorError::Archive(e.to_string()))?;
            let mut f = File::open(p)?;
            io::copy(&mut f, &mut writer)?;
        } else if p.is_dir() {
            let base = p.parent().unwrap_or_else(|| Path::new(""));
            for entry in walkdir::WalkDir::new(p).into_iter().flatten() {
                let ep = entry.path();
                let rel = ep.strip_prefix(base).unwrap_or(ep);
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if ep.is_dir() {
                    writer
                        .add_directory(rel_str, SimpleFileOptions::default())
                        .map_err(|e| CompactorError::Archive(e.to_string()))?;
                } else {
                    let mut opts = SimpleFileOptions::default().compression_method(cm);
                    if let Some(lv) = comp_level {
                        opts = opts.compression_level(Some(lv));
                    }
                    writer
                        .start_file(rel_str, opts)
                        .map_err(|e| CompactorError::Archive(e.to_string()))?;
                    let mut f = File::open(ep)?;
                    io::copy(&mut f, &mut writer)?;
                }
            }
        }
    }

    writer
        .finish()
        .map_err(|e| CompactorError::Archive(e.to_string()))?;
    Ok(())
}

fn write_7z(inputs: &[PathBuf], output_path: &Path) -> Result<()> {
    if inputs.len() == 1 && inputs[0].is_file() {
        let input = &inputs[0];
        let name = input
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_string();
        let mut sz = sevenz_rust2::ArchiveWriter::create(output_path)
            .map_err(|e| CompactorError::Archive(e.to_string()))?;
        let mut f = File::open(input)?;
        sz.push_archive_entry(
            sevenz_rust2::ArchiveEntry::from_path(input, name),
            Some(&mut f),
        )
        .map_err(|e| CompactorError::Archive(e.to_string()))?;
        sz.finish()
            .map_err(|e| CompactorError::Archive(e.to_string()))?;
        return Ok(());
    }

    let mut sz = sevenz_rust2::ArchiveWriter::create(output_path)
        .map_err(|e| CompactorError::Archive(e.to_string()))?;
    for p in inputs {
        if p.is_file() {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file")
                .to_string();
            let mut f = File::open(p)?;
            sz.push_archive_entry(sevenz_rust2::ArchiveEntry::from_path(p, name), Some(&mut f))
                .map_err(|e| CompactorError::Archive(e.to_string()))?;
        } else if p.is_dir() {
            sz.push_source_path(p, |_| true)
                .map_err(|e| CompactorError::Archive(e.to_string()))?;
        }
    }
    sz.finish()
        .map_err(|e| CompactorError::Archive(e.to_string()))?;
    Ok(())
}

fn encode_stream(
    reader: impl Read,
    output_path: &Path,
    fmt: ArchiveFormat,
    level: u8,
) -> Result<()> {
    let out = BufWriter::new(File::create(output_path)?);
    match fmt {
        ArchiveFormat::Zst | ArchiveFormat::TarZst => {
            let mut enc = zstd::stream::Encoder::new(out, level.clamp(1, 22) as i32)?;
            let mut r = reader;
            io::copy(&mut r, &mut enc)?;
            enc.finish()?;
        }
        ArchiveFormat::Gz | ArchiveFormat::TarGz => {
            let mut enc = GzEncoder::new(out, GzCompression::new(level.clamp(0, 9) as u32));
            let mut r = reader;
            io::copy(&mut r, &mut enc)?;
            enc.finish()?;
        }
        ArchiveFormat::Bz2 => {
            let mut enc = BzEncoder::new(out, BzCompression::new(level.clamp(1, 9) as u32));
            let mut r = reader;
            io::copy(&mut r, &mut enc)?;
            enc.finish()?;
        }
        ArchiveFormat::Br => {
            let quality = level.clamp(1, 11) as u32;
            let mut enc = brotli::CompressorWriter::new(out, 4096, quality, 22);
            let mut r = reader;
            io::copy(&mut r, &mut enc)?;
            enc.flush()?;
        }
        ArchiveFormat::Xz | ArchiveFormat::TarXz => {
            let options = lzma_rust2::XZOptions::with_preset(level.clamp(0, 9) as u32);
            let mut enc = lzma_rust2::XZWriter::new(out, options)
                .map_err(|e| CompactorError::Archive(format!("XZ init error: {e}")))?;
            let mut r = reader;
            io::copy(&mut r, &mut enc)?;
            enc.finish()
                .map_err(|e| CompactorError::Archive(format!("XZ finish error: {e}")))?;
        }
        ArchiveFormat::Zip | ArchiveFormat::Sevenz => unreachable!(),
    }
    Ok(())
}

pub fn compress_to_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    settings: &ArchiveSettings,
) -> Result<()> {
    if inputs.is_empty() {
        return Err(CompactorError::InvalidConfig(
            "Nenhum arquivo informado.".to_string(),
        ));
    }

    match settings.format {
        ArchiveFormat::Zip => write_zip(inputs, output_path, settings.zip_method, settings.level),
        ArchiveFormat::Sevenz => write_7z(inputs, output_path),
        ArchiveFormat::TarZst | ArchiveFormat::TarXz | ArchiveFormat::TarGz => {
            let tar_bytes = write_tar_bytes(inputs)?;
            encode_stream(
                tar_bytes.as_slice(),
                output_path,
                settings.format,
                settings.level,
            )
        }
        fmt => {
            if inputs.len() == 1 && inputs[0].is_file() {
                let f = BufReader::new(File::open(&inputs[0])?);
                encode_stream(f, output_path, fmt, settings.level)
            } else {
                // Multiple files with a single-stream format: wrap in TAR first
                let tar_bytes = write_tar_bytes(inputs)?;
                let mapped = match fmt {
                    ArchiveFormat::Zst => ArchiveFormat::TarZst,
                    ArchiveFormat::Xz => ArchiveFormat::TarXz,
                    ArchiveFormat::Gz => ArchiveFormat::TarGz,
                    other => other,
                };
                encode_stream(tar_bytes.as_slice(), output_path, mapped, settings.level)
            }
        }
    }
}

pub fn extract_archive(input_path: &Path, output_dir: &Path) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(output_dir)?;
    let name_lower = input_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let ext = input_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // Compound TAR archives
    if name_lower.ends_with(".tar.gz") || name_lower.ends_with(".tgz") {
        let dec = GzDecoder::new(BufReader::new(File::open(input_path)?));
        tar::Archive::new(dec).unpack(output_dir)?;
        return Ok(vec![output_dir.to_path_buf()]);
    }
    if name_lower.ends_with(".tar.zst") || name_lower.ends_with(".tzst") {
        let dec = zstd::stream::Decoder::new(BufReader::new(File::open(input_path)?))?;
        tar::Archive::new(dec).unpack(output_dir)?;
        return Ok(vec![output_dir.to_path_buf()]);
    }
    if name_lower.ends_with(".tar.xz") || name_lower.ends_with(".txz") {
        let dec = lzma_rust2::XZReader::new(BufReader::new(File::open(input_path)?), false);
        tar::Archive::new(dec).unpack(output_dir)?;
        return Ok(vec![output_dir.to_path_buf()]);
    }
    if name_lower.ends_with(".tar.bz2") || name_lower.ends_with(".tbz2") {
        let dec = BzDecoder::new(BufReader::new(File::open(input_path)?));
        tar::Archive::new(dec).unpack(output_dir)?;
        return Ok(vec![output_dir.to_path_buf()]);
    }

    match ext.as_str() {
        "zip" => {
            let mut archive = ZipArchive::new(File::open(input_path)?)
                .map_err(|e| CompactorError::Archive(e.to_string()))?;
            archive
                .extract(output_dir)
                .map_err(|e| CompactorError::Archive(e.to_string()))?;
            Ok(vec![output_dir.to_path_buf()])
        }
        "7z" => {
            sevenz_rust2::decompress_file(input_path, output_dir)
                .map_err(|e| CompactorError::Archive(e.to_string()))?;
            Ok(vec![output_dir.to_path_buf()])
        }
        "tar" => {
            tar::Archive::new(File::open(input_path)?).unpack(output_dir)?;
            Ok(vec![output_dir.to_path_buf()])
        }
        "zst" | "zstd" => {
            let stem = input_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("output");
            let dest = output_dir.join(stem);
            let mut dec = zstd::stream::Decoder::new(BufReader::new(File::open(input_path)?))?;
            let mut out = BufWriter::new(File::create(&dest)?);
            io::copy(&mut dec, &mut out)?;
            Ok(vec![dest])
        }
        "gz" | "gzip" => {
            let stem = input_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("output");
            let dest = output_dir.join(stem);
            let mut dec = GzDecoder::new(BufReader::new(File::open(input_path)?));
            let mut out = BufWriter::new(File::create(&dest)?);
            io::copy(&mut dec, &mut out)?;
            Ok(vec![dest])
        }
        "bz2" | "bzip2" => {
            let stem = input_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("output");
            let dest = output_dir.join(stem);
            let mut dec = BzDecoder::new(BufReader::new(File::open(input_path)?));
            let mut out = BufWriter::new(File::create(&dest)?);
            io::copy(&mut dec, &mut out)?;
            Ok(vec![dest])
        }
        "xz" => {
            let stem = input_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("output");
            let dest = output_dir.join(stem);
            let mut dec = lzma_rust2::XZReader::new(BufReader::new(File::open(input_path)?), false);
            let mut out = BufWriter::new(File::create(&dest)?);
            io::copy(&mut dec, &mut out)?;
            Ok(vec![dest])
        }
        "br" => {
            let stem = input_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("output");
            let dest = output_dir.join(stem);
            let mut dec = brotli::Decompressor::new(BufReader::new(File::open(input_path)?), 4096);
            let mut out = BufWriter::new(File::create(&dest)?);
            io::copy(&mut dec, &mut out)?;
            Ok(vec![dest])
        }
        other => Err(CompactorError::Unsupported(format!(
            "Formato de extração não suportado: .{other}"
        ))),
    }
}
