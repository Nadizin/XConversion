use crate::error::{CompactorError, Result};
use crate::ffmpeg::{encode_webp_lossy_ffmpeg, find_ffmpeg};
use crate::types::{ChromaSubsampling, ImageOutputFormat, ImageResizeMode, ImageSettings};
use color_quant::NeuQuant;
use image::{imageops::FilterType, DynamicImage, ImageFormat};
use jpeg_encoder::{ColorType as JpegColorType, Encoder as JpegEncoder, SamplingFactor};
use std::io::Cursor;
use std::path::Path;

pub fn image_output_extension(input_path: &Path, settings: &ImageSettings) -> String {
    match settings.format {
        ImageOutputFormat::Same => {
            let ext = input_path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "png".to_string());
            if ext == "jpeg" {
                "jpg".to_string()
            } else {
                ext
            }
        }
        ImageOutputFormat::Png | ImageOutputFormat::Png8 => "png".to_string(),
        ImageOutputFormat::Jpeg => "jpg".to_string(),
        ImageOutputFormat::Webp => "webp".to_string(),
        ImageOutputFormat::Avif => "avif".to_string(),
        ImageOutputFormat::Bmp => "bmp".to_string(),
        ImageOutputFormat::Tiff => "tiff".to_string(),
        ImageOutputFormat::Ico => "ico".to_string(),
        ImageOutputFormat::Qoi => "qoi".to_string(),
    }
}

fn load_image_with_fallback(input_path: &Path) -> Result<DynamicImage> {
    if let Ok(img) = image::open(input_path) {
        return Ok(img);
    }
    // Fallback via FFmpeg for HEIC/HEIF/JXL/unusual formats
    if let Some(ffmpeg) = find_ffmpeg() {
        let tmp = input_path.with_extension("xcompactor_dec.png");
        let mut cmd = std::process::Command::new(ffmpeg);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(input_path)
            .args(["-frames:v", "1"])
            .arg(&tmp);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        if let Ok(s) = cmd.status() {
            if s.success() && tmp.is_file() {
                let res = image::open(&tmp).map_err(CompactorError::Image);
                let _ = std::fs::remove_file(&tmp);
                return res;
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }
    Err(CompactorError::Unsupported(format!(
        "Não foi possível decodificar a imagem: {}",
        input_path.display()
    )))
}

fn apply_transforms(mut img: DynamicImage, settings: &ImageSettings) -> DynamicImage {
    match settings.resize_mode {
        ImageResizeMode::None => {}
        ImageResizeMode::Percentage => {
            let pct = settings.scale_percent.clamp(5, 100) as f32 / 100.0;
            if pct < 0.999 {
                let nw = ((img.width() as f32 * pct).round() as u32).max(1);
                let nh = ((img.height() as f32 * pct).round() as u32).max(1);
                img = img.resize_exact(nw, nh, FilterType::Lanczos3);
            }
        }
        ImageResizeMode::MaxDimensions => {
            let mw = settings.max_width.max(16);
            let mh = settings.max_height.max(16);
            if img.width() > mw || img.height() > mh {
                img = img.resize(mw, mh, FilterType::Lanczos3);
            }
        }
    }
    if settings.grayscale {
        img = DynamicImage::ImageLuma8(img.to_luma8());
    }
    img
}

fn encode_png_raw(img: &DynamicImage) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)?;
    Ok(buf)
}

fn optimize_png_bytes(raw_png: &[u8], level: u8, use_zopfli: bool, strip: bool) -> Result<Vec<u8>> {
    let mut opts = oxipng::Options::from_preset(level.min(6));
    opts.strip = if strip {
        oxipng::StripChunks::Safe
    } else {
        oxipng::StripChunks::None
    };
    if use_zopfli {
        opts.deflate = oxipng::Deflaters::Zopfli {
            iterations: std::num::NonZeroU8::new(8).unwrap(),
        };
    }
    oxipng::optimize_from_memory(raw_png, &opts).map_err(|e| CompactorError::Png(e.to_string()))
}

fn encode_png8_quantized(img: &DynamicImage, settings: &ImageSettings) -> Result<Vec<u8>> {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut pixels = rgba.into_raw();

    // Sample factor inversely tied to quality (1 = best, 30 = fastest)
    let sample_fac = if settings.quality >= 85 {
        1
    } else if settings.quality >= 60 {
        5
    } else {
        10
    };
    let nq = NeuQuant::new(sample_fac, 256, &pixels);
    for px in pixels.as_chunks_mut::<4>().0 {
        let idx = nq.index_of(px);
        let mapped = nq.lookup(idx).unwrap_or([px[0], px[1], px[2], px[3]]);
        px[0] = mapped[0];
        px[1] = mapped[1];
        px[2] = mapped[2];
        px[3] = mapped[3];
    }

    let quantized = image::RgbaImage::from_raw(w, h, pixels)
        .ok_or_else(|| CompactorError::Png("Failed to rebuild quantized image".to_string()))?;
    let raw = encode_png_raw(&DynamicImage::ImageRgba8(quantized))?;
    optimize_png_bytes(
        &raw,
        settings.oxipng_level.min(6),
        settings.zopfli,
        settings.strip_metadata,
    )
}

pub fn encode_jpeg_bytes(
    img: &DynamicImage,
    quality: u8,
    progressive: bool,
    chroma: ChromaSubsampling,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new(&mut out, quality.clamp(1, 100));
    encoder.set_progressive(progressive);
    encoder.set_optimized_huffman_tables(true);
    encoder.set_sampling_factor(match chroma {
        ChromaSubsampling::S444 => SamplingFactor::R_4_4_4,
        ChromaSubsampling::S422 => SamplingFactor::R_4_2_2,
        ChromaSubsampling::S420 => SamplingFactor::R_4_2_0,
    });

    if matches!(img, DynamicImage::ImageLuma8(_)) {
        let gray = img.to_luma8();
        encoder
            .encode(
                gray.as_raw(),
                gray.width() as u16,
                gray.height() as u16,
                JpegColorType::Luma,
            )
            .map_err(|e| CompactorError::Jpeg(e.to_string()))?;
    } else {
        let rgb = img.to_rgb8();
        encoder
            .encode(
                rgb.as_raw(),
                rgb.width() as u16,
                rgb.height() as u16,
                JpegColorType::Rgb,
            )
            .map_err(|e| CompactorError::Jpeg(e.to_string()))?;
    }
    Ok(out)
}

fn encode_webp_lossless_bytes(img: &DynamicImage) -> Result<Vec<u8>> {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut out = Vec::new();
    let encoder = image_webp::WebPEncoder::new(Cursor::new(&mut out));
    encoder
        .encode(rgba.as_raw(), w, h, image_webp::ColorType::Rgba8)
        .map_err(|e| CompactorError::WebP(e.to_string()))?;
    Ok(out)
}

fn encode_avif_bytes(img: &DynamicImage, quality: u8, speed: u8) -> Result<Vec<u8>> {
    use ravif::{Encoder, Img};
    use rgb::FromSlice;

    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let raw = rgba.into_raw();
    let buffer = Img::new(raw.as_rgba(), w, h);

    let res = Encoder::new()
        .with_quality(quality.clamp(1, 100) as f32)
        .with_speed(speed.clamp(1, 10))
        .encode_rgba(buffer)
        .map_err(|e| CompactorError::Avif(e.to_string()))?;

    Ok(res.avif_file)
}

pub fn compress_image(
    input_path: &Path,
    output_path: &Path,
    settings: &ImageSettings,
) -> Result<()> {
    let input_ext = input_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // Fast pure lossless PNG optimization without re-decoding if no transform requested
    let no_transforms =
        matches!(settings.resize_mode, ImageResizeMode::None) && !settings.grayscale;
    let target_is_same_png = matches!(
        settings.format,
        ImageOutputFormat::Same | ImageOutputFormat::Png
    ) && input_ext == "png";

    if no_transforms && target_is_same_png && settings.lossless {
        let raw = std::fs::read(input_path)?;
        let optimized = optimize_png_bytes(
            &raw,
            settings.oxipng_level,
            settings.zopfli,
            settings.strip_metadata,
        )?;
        std::fs::write(output_path, optimized)?;
        return Ok(());
    }

    let img = load_image_with_fallback(input_path)?;
    let img = apply_transforms(img, settings);

    let effective_format = match settings.format {
        ImageOutputFormat::Same => match input_ext.as_str() {
            "png" => {
                if settings.lossless {
                    ImageOutputFormat::Png
                } else {
                    ImageOutputFormat::Png8
                }
            }
            "jpg" | "jpeg" | "jpe" | "jfif" => ImageOutputFormat::Jpeg,
            "webp" => ImageOutputFormat::Webp,
            "avif" => ImageOutputFormat::Avif,
            "bmp" => ImageOutputFormat::Bmp,
            "tif" | "tiff" => ImageOutputFormat::Tiff,
            "ico" => ImageOutputFormat::Ico,
            "qoi" => ImageOutputFormat::Qoi,
            _ => ImageOutputFormat::Webp,
        },
        other => other,
    };

    let bytes = match effective_format {
        ImageOutputFormat::Png => {
            if settings.lossless {
                let raw = encode_png_raw(&img)?;
                optimize_png_bytes(
                    &raw,
                    settings.oxipng_level,
                    settings.zopfli,
                    settings.strip_metadata,
                )?
            } else {
                encode_png8_quantized(&img, settings)?
            }
        }
        ImageOutputFormat::Png8 => encode_png8_quantized(&img, settings)?,
        ImageOutputFormat::Jpeg => {
            let q = if settings.lossless {
                98
            } else {
                settings.quality
            };
            encode_jpeg_bytes(
                &img,
                q,
                settings.progressive_jpeg,
                settings.chroma_subsampling,
            )?
        }
        ImageOutputFormat::Webp => {
            if settings.lossless {
                encode_webp_lossless_bytes(&img)?
            } else if find_ffmpeg().is_some() {
                let png_bytes = encode_png_raw(&img)?;
                match encode_webp_lossy_ffmpeg(&png_bytes, output_path, settings.quality) {
                    Ok(()) => return Ok(()),
                    Err(_) => encode_webp_lossless_bytes(&img)?,
                }
            } else {
                // Pure-Rust fallback (lossless WebP) when FFmpeg is unavailable (e.g. Android without binary)
                encode_webp_lossless_bytes(&img)?
            }
        }
        ImageOutputFormat::Avif => {
            let q = if settings.lossless {
                95
            } else {
                settings.quality
            };
            encode_avif_bytes(&img, q, settings.avif_speed)?
        }
        ImageOutputFormat::Bmp => {
            let mut b = Vec::new();
            img.write_to(&mut Cursor::new(&mut b), ImageFormat::Bmp)?;
            b
        }
        ImageOutputFormat::Tiff => {
            let mut b = Vec::new();
            img.write_to(&mut Cursor::new(&mut b), ImageFormat::Tiff)?;
            b
        }
        ImageOutputFormat::Ico => {
            let icon_img = if img.width() > 256 || img.height() > 256 {
                img.resize(256, 256, FilterType::Lanczos3)
            } else {
                img
            };
            let mut b = Vec::new();
            icon_img.write_to(&mut Cursor::new(&mut b), ImageFormat::Ico)?;
            b
        }
        ImageOutputFormat::Qoi => {
            let mut b = Vec::new();
            img.write_to(&mut Cursor::new(&mut b), ImageFormat::Qoi)?;
            b
        }
        ImageOutputFormat::Same => unreachable!(),
    };

    std::fs::write(output_path, bytes)?;
    Ok(())
}

pub fn recompress_image_bytes(
    input_bytes: &[u8],
    ext: &str,
    quality: u8,
    max_dim: u32,
) -> Option<Vec<u8>> {
    let img = image::load_from_memory(input_bytes).ok()?;
    let img = if img.width() > max_dim || img.height() > max_dim {
        img.resize(max_dim, max_dim, FilterType::Lanczos3)
    } else {
        img
    };

    let candidate = match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => encode_jpeg_bytes(&img, quality, true, ChromaSubsampling::S420).ok()?,
        "png" => {
            let raw = encode_png_raw(&img).ok()?;
            optimize_png_bytes(&raw, 3, false, true).ok()?
        }
        _ => return None,
    };

    if candidate.len() < input_bytes.len() {
        Some(candidate)
    } else {
        None
    }
}
