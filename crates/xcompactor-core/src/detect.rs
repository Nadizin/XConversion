use crate::error::Result;
use crate::ffmpeg::probe_media;
use crate::types::{FileCategory, FileEntry};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use uuid::Uuid;

pub fn detect_category(path: &Path) -> FileCategory {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let name_lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // Compound archive extensions
    if name_lower.ends_with(".tar.gz")
        || name_lower.ends_with(".tar.xz")
        || name_lower.ends_with(".tar.zst")
        || name_lower.ends_with(".tar.bz2")
    {
        return FileCategory::Archive;
    }

    match ext.as_str() {
        // Video
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "flv" | "wmv" | "m4v" | "mpg" | "mpeg" | "3gp"
        | "3g2" | "ogv" | "ts" | "mts" | "m2ts" | "vob" | "asf" | "rm" | "rmvb" | "divx"
        | "f4v" | "mxf" => FileCategory::Video,

        // Image
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "webp" | "avif" | "heic" | "heif" | "jxl"
        | "gif" | "bmp" | "tif" | "tiff" | "ico" | "tga" | "qoi" | "dds" | "hdr" | "exr"
        | "psd" | "cr2" | "nef" | "arw" | "dng" | "ppm" | "pgm" | "pbm" => FileCategory::Image,

        // Audio
        "mp3" | "wav" | "flac" | "ogg" | "oga" | "opus" | "aac" | "m4a" | "wma" | "aiff"
        | "aif" | "alac" | "ape" | "ac3" | "dts" | "amr" | "mka" | "wv" | "mid" | "midi" => {
            FileCategory::Audio
        }

        // PDF
        "pdf" => FileCategory::Pdf,

        // Documents (Office, EPUB, SVG, JSON, XML, text)
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub" | "svg" | "json" | "xml"
        | "html" | "htm" | "css" | "txt" | "md" | "csv" | "log" | "rtf" => FileCategory::Document,

        // Archives
        "zip" | "7z" | "zst" | "zstd" | "gz" | "gzip" | "bz2" | "bzip2" | "xz" | "lzma" | "br"
        | "tar" | "tgz" | "tbz2" | "txz" | "tzst" | "rar" | "cab" | "iso" | "apk" | "jar" => {
            FileCategory::Archive
        }

        _ => detect_by_magic_bytes(path).unwrap_or(FileCategory::Other),
    }
}

fn detect_by_magic_bytes(path: &Path) -> Option<FileCategory> {
    let mut file = File::open(path).ok()?;
    let mut buf = [0u8; 32];
    let n = file.read(&mut buf).ok()?;
    let b = &buf[..n];

    if b.len() >= 4 {
        if &b[0..4] == b"%PDF" {
            return Some(FileCategory::Pdf);
        }
        if &b[0..4] == b"\x89PNG" || &b[0..3] == b"\xFF\xD8\xFF" || &b[0..4] == b"GIF8" {
            return Some(FileCategory::Image);
        }
        if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
            return Some(FileCategory::Image);
        }
        if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" {
            return Some(FileCategory::Audio);
        }
        if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"AVI " {
            return Some(FileCategory::Video);
        }
        if &b[0..4] == b"fLaC" || &b[0..3] == b"ID3" {
            return Some(FileCategory::Audio);
        }
        if &b[0..4] == b"\x1A\x45\xDF\xA3" {
            return Some(FileCategory::Video); // MKV / WebM
        }
        if b.len() >= 8 && &b[4..8] == b"ftyp" {
            if b.len() >= 12 {
                let brand = &b[8..12];
                if brand == b"avif"
                    || brand == b"avis"
                    || brand == b"heic"
                    || brand == b"heix"
                    || brand == b"mif1"
                {
                    return Some(FileCategory::Image);
                }
                if brand == b"M4A " || brand == b"M4B " {
                    return Some(FileCategory::Audio);
                }
            }
            return Some(FileCategory::Video);
        }
        if &b[0..4] == b"\x28\xB5\x2F\xFD" || &b[0..2] == b"\x1F\x8B" || &b[0..3] == b"BZh" {
            return Some(FileCategory::Archive);
        }
        if b.len() >= 6 && &b[0..6] == b"\x37\x7A\xBC\xAF\x27\x1C" {
            return Some(FileCategory::Archive); // 7z
        }
        if b.len() >= 6 && &b[0..6] == b"\xFD\x37\x7A\x58\x5A\x00" {
            return Some(FileCategory::Archive); // xz
        }
        if &b[0..2] == b"PK" {
            return Some(FileCategory::Archive);
        }
    }
    None
}

pub fn is_office_zip_extension(ext: &str) -> bool {
    matches!(
        ext,
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub"
    )
}

pub fn inspect_file(path_str: &str, with_probe: bool) -> Result<FileEntry> {
    let path = Path::new(path_str);
    let metadata = std::fs::metadata(path)?;
    let size_bytes = metadata.len();
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_string();
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let category = detect_category(path);

    let probe = if with_probe && matches!(category, FileCategory::Video | FileCategory::Audio) {
        probe_media(path).ok()
    } else {
        None
    };

    Ok(FileEntry {
        id: Uuid::new_v4().to_string(),
        path: path_str.to_string(),
        name,
        extension,
        size_bytes,
        category,
        probe,
    })
}
