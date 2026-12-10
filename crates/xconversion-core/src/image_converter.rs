use anyhow::{anyhow, Context, Result};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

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
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "bmp" | "ico" | "tif" | "tiff" | "tga"
            | "qoi" | "svg"
    )
}

/// Returns true if the preset + input can execute purely in Rust without spawning FFmpeg.
pub fn can_convert_natively(input: &Path, preset: &Preset) -> bool {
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
            img.save_with_format(output, ImageFormat::Png)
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
            img.save_with_format(output, ImageFormat::WebP)
                .with_context(|| format!("Falha ao salvar WebP em {}", output.display()))?;
        }
        OutputFormat::Bmp => {
            let rgb = DynamicImage::ImageRgb8(flatten_alpha_white(&img));
            rgb.save_with_format(output, ImageFormat::Bmp)
                .with_context(|| format!("Falha ao salvar BMP em {}", output.display()))?;
        }
        OutputFormat::Tiff => {
            img.save_with_format(output, ImageFormat::Tiff)
                .with_context(|| format!("Falha ao salvar TIFF em {}", output.display()))?;
        }
        OutputFormat::Ico => {
            let (cw, ch) = img.dimensions();
            let ico_img = if cw > 256 || ch > 256 {
                img.resize(256, 256, FilterType::Lanczos3)
            } else {
                img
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

pub(crate) fn decode_image(input: &Path) -> Result<DynamicImage> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if ext == "svg" {
        return decode_svg(input);
    }

    image::open(input).with_context(|| format!("Falha ao abrir imagem {}", input.display()))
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
