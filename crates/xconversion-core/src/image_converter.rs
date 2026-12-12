use anyhow::{anyhow, Context, Result};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage, Rgba, RgbaImage};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::Arc;

use crate::config::{OutputFormat, Preset, Rotation};

/// Returns true if the input file extension can be decoded natively in Rust without FFmpeg.
pub fn can_decode_natively(input: &Path) -> bool {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "jfif"
            | "webp"
            | "gif"
            | "bmp"
            | "ico"
            | "tif"
            | "tiff"
            | "tga"
            | "qoi"
            | "svg"
            | "dds"
            | "exr"
            | "arw"
            | "cr2"
            | "nef"
            | "raf"
            | "dng"
            | "dns"
            | "pdf"
    )
}

/// Returns true if the input image extension requires FFmpeg to decode (HEIC, AVIF, PSD).
pub fn is_ffmpeg_image_ext(input: &Path) -> bool {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "heic" | "avif" | "psd")
}

/// Returns true if the preset + input can execute purely in Rust without spawning FFmpeg.
pub fn can_convert_natively(input: &Path, preset: &Preset) -> bool {
    if preset.output_format == OutputFormat::Pdf {
        return false;
    }
    let output_supported = matches!(
        preset.output_format,
        OutputFormat::Png
            | OutputFormat::Jpg
            | OutputFormat::Webp
            | OutputFormat::Ico
            | OutputFormat::Bmp
            | OutputFormat::Tiff
    );
    output_supported && can_decode_natively(input)
}

pub fn convert_image_native(input: &Path, output: &Path, preset: &Preset) -> Result<()> {
    let mut img = decode_image(input)?;

    // 1. Apply rotation
    img = match preset.rotation {
        Rotation::None => img,
        Rotation::Deg90 => img.rotate90(),
        Rotation::Deg180 => img.rotate180(),
        Rotation::Deg270 => img.rotate270(),
    };

    // 2. Apply scaling (never upscales on max_height / max_width)
    let (w, h) = img.dimensions();
    if let Some(max_h) = preset.max_height {
        if h > max_h && max_h > 0 {
            let new_w = ((w as f64) * (max_h as f64 / h as f64)).round().max(1.0) as u32;
            img = img.resize_exact(new_w, max_h, FilterType::Lanczos3);
        }
    } else if let Some(max_w) = preset.max_width {
        if w > max_w && max_w > 0 {
            let new_h = ((h as f64) * (max_w as f64 / w as f64)).round().max(1.0) as u32;
            img = img.resize_exact(max_w, new_h, FilterType::Lanczos3);
        }
    } else if preset.scale_percent > 0 && preset.scale_percent < 100 {
        let factor = preset.scale_percent as f64 / 100.0;
        let new_w = ((w as f64) * factor).round().max(1.0) as u32;
        let new_h = ((h as f64) * factor).round().max(1.0) as u32;
        img = img.resize_exact(new_w, new_h, FilterType::Lanczos3);
    }

    // 3. Encode target format
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    match preset.output_format {
        OutputFormat::Png => {
            ensure_8bit_for_standard_save(&img)
                .save_with_format(output, ImageFormat::Png)
                .with_context(|| format!("Falha ao salvar PNG em {}", output.display()))?;
        }
        OutputFormat::Jpg => {
            let rgb = flatten_alpha_white(&img);
            let file = File::create(output)?;
            let mut writer = BufWriter::new(file);
            let q = preset.quality_percent.clamp(1, 100);
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, q);
            enc.encode_image(&DynamicImage::ImageRgb8(rgb))
                .with_context(|| format!("Falha ao salvar JPG em {}", output.display()))?;
        }
        OutputFormat::Webp => {
            // image 0.25 encodes lossless WebP natively
            ensure_8bit_for_standard_save(&img)
                .save_with_format(output, ImageFormat::WebP)
                .with_context(|| format!("Falha ao salvar WebP em {}", output.display()))?;
        }
        OutputFormat::Bmp => {
            let rgb = DynamicImage::ImageRgb8(flatten_alpha_white(&img));
            rgb.save_with_format(output, ImageFormat::Bmp)
                .with_context(|| format!("Falha ao salvar BMP em {}", output.display()))?;
        }
        OutputFormat::Tiff => {
            ensure_8bit_for_standard_save(&img)
                .save_with_format(output, ImageFormat::Tiff)
                .with_context(|| format!("Falha ao salvar TIFF em {}", output.display()))?;
        }
        OutputFormat::Ico => {
            let img8 = ensure_8bit_for_standard_save(&img);
            let (cw, ch) = img8.dimensions();
            let ico_img = if cw > 256 || ch > 256 {
                img8.resize(256, 256, FilterType::Lanczos3)
            } else {
                img8
            };
            ico_img
                .save_with_format(output, ImageFormat::Ico)
                .with_context(|| format!("Falha ao salvar ICO em {}", output.display()))?;
        }
        other => {
            return Err(anyhow!(
                "Formato {:?} nao suportado no conversor nativo",
                other
            ));
        }
    }

    Ok(())
}

fn ensure_8bit_for_standard_save(img: &DynamicImage) -> DynamicImage {
    match img {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            DynamicImage::ImageRgba8(img.to_rgba8())
        }
        _ => img.clone(),
    }
}

pub(crate) fn decode_image(input: &Path) -> Result<DynamicImage> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "svg" => decode_svg(input),
        "pdf" => decode_pdf_first_page(input),
        "arw" | "cr2" | "nef" | "raf" | "dng" | "dns" => decode_raw_camera(input),
        _ => image::open(input)
            .with_context(|| format!("Falha ao abrir imagem {}", input.display())),
    }
}

fn decode_raw_camera(input: &Path) -> Result<DynamicImage> {
    let srgb = imagepipe::simple_decode_8bit(input, 0, 0)
        .map_err(|e| anyhow!("Falha ao decodificar RAW {}: {e}", input.display()))?;
    let rgb = RgbImage::from_raw(srgb.width as u32, srgb.height as u32, srgb.data)
        .ok_or_else(|| anyhow!("Buffer RAW invalido em {}", input.display()))?;
    Ok(DynamicImage::ImageRgb8(rgb))
}

fn decode_pdf_first_page(input: &Path) -> Result<DynamicImage> {
    let data = std::fs::read(input)
        .with_context(|| format!("Falha ao ler PDF {}", input.display()))?;
    let pdf = hayro::hayro_syntax::Pdf::new(Arc::new(data))
        .map_err(|_| anyhow!("PDF invalido ou criptografado: {}", input.display()))?;
    let pixmaps = hayro::render_pdf(
        &pdf,
        2.0,
        hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        Some(0..=0),
    )
    .ok_or_else(|| anyhow!("PDF sem paginas renderizaveis: {}", input.display()))?;
    let pixmap = pixmaps
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("PDF vazio: {}", input.display()))?;
    let w = pixmap.width() as u32;
    let h = pixmap.height() as u32;
    let rgba_raw: Vec<u8> = pixmap.data_as_u8_slice().to_vec();
    let rgba = RgbaImage::from_raw(w, h, rgba_raw)
        .ok_or_else(|| anyhow!("Falha ao converter pixels do PDF"))?;
    Ok(DynamicImage::ImageRgba8(rgba))
}

fn decode_svg(input: &Path) -> Result<DynamicImage> {
    let data = std::fs::read(input)?;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&data, &opt)
        .map_err(|e| anyhow!("SVG invalido {}: {e}", input.display()))?;
    let size = tree.size().to_int_size();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| anyhow!("Falha ao alocar canvas para SVG"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );

    let rgba_raw = pixmap.take();
    let rgba = RgbaImage::from_raw(size.width(), size.height(), rgba_raw)
        .ok_or_else(|| anyhow!("Falha ao converter pixels do SVG"))?;
    Ok(DynamicImage::ImageRgba8(rgba))
}

/// Composites transparent pixels onto solid white (#FFFFFF) for formats without alpha (JPG/BMP).
pub(crate) fn flatten_alpha_white(img: &DynamicImage) -> image::RgbImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, Rgba([r, g, b, a])) in rgba.enumerate_pixels() {
        let alpha = *a as f32 / 255.0;
        let inv = 1.0 - alpha;
        let out_r = ((*r as f32) * alpha + 255.0 * inv).round() as u8;
        let out_g = ((*g as f32) * alpha + 255.0 * inv).round() as u8;
        let out_b = ((*b as f32) * alpha + 255.0 * inv).round() as u8;
        rgb.put_pixel(x, y, image::Rgb([out_r, out_g, out_b]));
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_presets;
    use crate::extra_converters::convert_image_to_pdf_native;

    #[test]
    fn pdf_and_exr_decode_and_convert_to_png_and_ico() {
        let dir = std::env::temp_dir().join(format!("xconv_imgtest_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        // 1. Create a tiny EXR and convert it to PNG + ICO
        let exr_path = dir.join("sample.exr");
        let img = DynamicImage::ImageRgb32F(image::Rgb32FImage::from_pixel(
            32,
            24,
            image::Rgb([0.8, 0.2, 0.4]),
        ));
        img.save_with_format(&exr_path, ImageFormat::OpenExr).unwrap();

        let presets = default_presets();
        let to_png = presets.iter().find(|p| p.id == "to-png").unwrap();
        let to_ico = presets.iter().find(|p| p.id == "to-ico").unwrap();

        assert!(can_convert_natively(&exr_path, to_png));
        let exr_png = dir.join("from_exr.png");
        convert_image_native(&exr_path, &exr_png, to_png).unwrap();
        assert!(exr_png.exists());

        let exr_ico = dir.join("from_exr.ico");
        convert_image_native(&exr_path, &exr_ico, to_ico).unwrap();
        assert!(exr_ico.exists());

        // 2. Create a PDF from that PNG and convert PDF -> PNG + ICO
        let pdf_path = dir.join("sample.pdf");
        convert_image_to_pdf_native(&exr_png, &pdf_path, 88).unwrap();
        assert!(can_convert_natively(&pdf_path, to_png));

        let pdf_png = dir.join("from_pdf.png");
        convert_image_native(&pdf_path, &pdf_png, to_png).unwrap();
        assert!(pdf_png.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_requested_non_office_inputs_are_supported_in_presets() {
        let cfg = crate::config::AppConfig::default();
        for ext in [
            // Video
            "3gp", "3gpp", "avi", "bik", "flv", "gif", "m4v", "mkv", "mp4", "mpg", "mpeg",
            "mov", "ogv", "rm", "ts", "vob", "webm", "wmv",
        ] {
            assert!(
                cfg.matching_presets_for_extension(ext)
                    .iter()
                    .any(|p| p.id == "to-mp4"),
                "Video preset should accept .{ext}"
            );
        }
        for ext in [
            // Audio
            "3gp", "3gpp", "aac", "aiff", "ape", "avi", "bik", "cda", "flac", "flv", "gif",
            "m4v", "mkv", "mp4", "m4a", "m4b", "mp3", "mpg", "mpeg", "mov", "oga", "ogg",
            "ogv", "opus", "rm", "ts", "vob", "wav", "webm", "wma", "wmv",
        ] {
            assert!(
                cfg.matching_presets_for_extension(ext)
                    .iter()
                    .any(|p| p.id == "to-mp3"),
                "Audio preset should accept .{ext}"
            );
        }
        for ext in [
            // Image (excluding Office/LibreOffice)
            "arw", "avif", "bmp", "cr2", "dds", "dng", "dns", "exr", "heic", "ico", "jfif",
            "jpg", "jpeg", "nef", "png", "psd", "raf", "svg", "tif", "tiff", "tga", "webp",
            "pdf",
        ] {
            assert!(
                cfg.matching_presets_for_extension(ext)
                    .iter()
                    .any(|p| p.id == "to-png"),
                "Image preset should accept .{ext}"
            );
            assert!(
                cfg.matching_presets_for_extension(ext)
                    .iter()
                    .any(|p| p.id == "to-gif"),
                "To Gif preset should accept .{ext}"
            );
        }

        let png_order: Vec<&str> = cfg
            .matching_presets_for_extension("png")
            .into_iter()
            .map(|p| p.id.as_str())
            .collect();
        let pos_png = png_order.iter().position(|&id| id == "to-png").unwrap();
        let pos_webp = png_order.iter().position(|&id| id == "to-webp").unwrap();
        let pos_avif = png_order.iter().position(|&id| id == "to-avif").unwrap();
        let pos_gif = png_order.iter().position(|&id| id == "to-gif").unwrap();
        assert!(pos_png < pos_gif && pos_webp < pos_gif && pos_avif < pos_gif);
    }
}
