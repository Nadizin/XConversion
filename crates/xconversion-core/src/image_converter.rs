use anyhow::{anyhow, Context, Result};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage, RgbaImage};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::config::{OutputFormat, Preset, Rotation};
use crate::converter::resolve_page_output_path;

/// Returns true if the input path has a `.pdf` extension (case-insensitive).
pub fn is_pdf_path(input: &Path) -> bool {
    input
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
}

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
    let img = decode_image(input)?;
    transform_and_save_image(img, output, preset)
}

/// Applies rotation, scaling, and encodes `img` to the target format in `preset`.
pub(crate) fn transform_and_save_image(
    mut img: DynamicImage,
    output: &Path,
    preset: &Preset,
) -> Result<()> {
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
            ensure_8bit_for_standard_save(img)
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
            ensure_8bit_for_standard_save(img)
                .save_with_format(output, ImageFormat::WebP)
                .with_context(|| format!("Falha ao salvar WebP em {}", output.display()))?;
        }
        OutputFormat::Bmp => {
            let rgb = DynamicImage::ImageRgb8(flatten_alpha_white(&img));
            rgb.save_with_format(output, ImageFormat::Bmp)
                .with_context(|| format!("Falha ao salvar BMP em {}", output.display()))?;
        }
        OutputFormat::Tiff => {
            ensure_8bit_for_standard_save(img)
                .save_with_format(output, ImageFormat::Tiff)
                .with_context(|| format!("Falha ao salvar TIFF em {}", output.display()))?;
        }
        OutputFormat::Ico => {
            let img8 = ensure_8bit_for_standard_save(img);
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

fn ensure_8bit_for_standard_save(img: DynamicImage) -> DynamicImage {
    match img {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            DynamicImage::ImageRgba8(img.to_rgba8())
        }
        other => other,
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
    decode_pdf_page_from_path(input, 0)
}

pub(crate) fn open_pdf(input: &Path) -> Result<hayro::hayro_syntax::Pdf> {
    let data = std::fs::read(input)
        .with_context(|| format!("Falha ao ler PDF {}", input.display()))?;
    hayro::hayro_syntax::Pdf::new(Arc::new(data))
        .map_err(|_| anyhow!("PDF invalido ou criptografado: {}", input.display()))
}

/// Reads PDF bytes once and returns `(bytes, total_pages)` for per-page decoding across async tasks.
pub(crate) fn load_pdf_bytes(input: &Path) -> Result<(Arc<Vec<u8>>, usize)> {
    let data = Arc::new(
        std::fs::read(input).with_context(|| format!("Falha ao ler PDF {}", input.display()))?,
    );
    let pdf = hayro::hayro_syntax::Pdf::new(Arc::clone(&data))
        .map_err(|_| anyhow!("PDF invalido ou criptografado: {}", input.display()))?;
    let count = pdf.pages().len();
    if count == 0 {
        return Err(anyhow!("PDF sem paginas renderizaveis: {}", input.display()));
    }
    Ok((data, count))
}

/// Decodes a single 0-based PDF page from pre-loaded PDF bytes.
pub(crate) fn decode_pdf_page_from_bytes(
    data: Arc<Vec<u8>>,
    page_index: usize,
    input_for_err: &Path,
) -> Result<DynamicImage> {
    let pdf = hayro::hayro_syntax::Pdf::new(data)
        .map_err(|_| anyhow!("PDF invalido ou criptografado: {}", input_for_err.display()))?;
    let cache = hayro::RenderCache::new();
    decode_pdf_page_with_cache(&pdf, &cache, page_index, input_for_err)
}

/// Returns the total number of pages in a PDF file.
pub fn pdf_page_count(input: &Path) -> Result<usize> {
    let pdf = open_pdf(input)?;
    let count = pdf.pages().len();
    if count == 0 {
        return Err(anyhow!("PDF sem paginas renderizaveis: {}", input.display()));
    }
    Ok(count)
}

/// Renders a single 0-based page from an already-parsed PDF document using a shared render cache.
pub(crate) fn decode_pdf_page_with_cache<'a>(
    pdf: &'a hayro::hayro_syntax::Pdf,
    cache: &hayro::RenderCache<'a>,
    page_index: usize,
    input_for_err: &Path,
) -> Result<DynamicImage> {
    let pages = pdf.pages();
    let page = pages.get(page_index).ok_or_else(|| {
        anyhow!(
            "Pagina {} fora do intervalo (total {}) em {}",
            page_index + 1,
            pages.len(),
            input_for_err.display()
        )
    })?;
    let pixmap = hayro::render(
        page,
        cache,
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &hayro::PixmapSettings {
            x_scale: 2.0,
            y_scale: 2.0,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    let w = pixmap.width() as u32;
    let h = pixmap.height() as u32;
    let rgba_raw: Vec<u8> = pixmap.data_as_u8_slice().to_vec();
    let rgba = RgbaImage::from_raw(w, h, rgba_raw)
        .ok_or_else(|| anyhow!("Falha ao converter pixels do PDF"))?;
    Ok(DynamicImage::ImageRgba8(rgba))
}

/// Renders a single 0-based page from a PDF file.
pub fn decode_pdf_page_from_path(input: &Path, page_index: usize) -> Result<DynamicImage> {
    let pdf = open_pdf(input)?;
    if pdf.pages().is_empty() {
        return Err(anyhow!("PDF sem paginas renderizaveis: {}", input.display()));
    }
    let cache = hayro::RenderCache::new();
    decode_pdf_page_with_cache(&pdf, &cache, page_index, input)
}

/// Converts every page of a PDF into individual native image files sequentially.
/// Returns `Ok(None)` if cancelled via `cancel_flag` (cleaning up any partial outputs).
pub fn convert_pdf_to_images_native<F>(
    input: &Path,
    preset: &Preset,
    overwrite: bool,
    cancel_flag: &AtomicBool,
    mut on_page_done: F,
) -> Result<Option<Vec<PathBuf>>>
where
    F: FnMut(usize, usize),
{
    let pdf = open_pdf(input)?;
    let total_pages = pdf.pages().len();
    if total_pages == 0 {
        return Err(anyhow!("PDF sem paginas renderizaveis: {}", input.display()));
    }

    let cache = hayro::RenderCache::new();
    let mut outputs = Vec::with_capacity(total_pages);

    for page_idx in 0..total_pages {
        if cancel_flag.load(Ordering::Relaxed) {
            for p in &outputs {
                let _ = std::fs::remove_file(p);
            }
            return Ok(None);
        }

        let page_out = resolve_page_output_path(input, preset, page_idx + 1, total_pages, overwrite);
        let res = (|| -> Result<()> {
            let img = decode_pdf_page_with_cache(&pdf, &cache, page_idx, input)?;
            transform_and_save_image(img, &page_out, preset)
        })();

        if let Err(err) = res {
            let _ = std::fs::remove_file(&page_out);
            for p in &outputs {
                let _ = std::fs::remove_file(p);
            }
            return Err(err.context(format!("Erro na pagina {} de {}", page_idx + 1, total_pages)));
        }

        outputs.push(page_out);
        on_page_done(page_idx + 1, total_pages);
    }

    Ok(Some(outputs))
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
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }

    let owned_rgba;
    let rgba = if let Some(borrowed) = img.as_rgba8() {
        borrowed
    } else {
        owned_rgba = img.to_rgba8();
        &owned_rgba
    };

    let (w, h) = rgba.dimensions();
    let src = rgba.as_raw();
    let mut out = vec![0u8; (w as usize) * (h as usize) * 3];

    for (px, dst) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<3>().0.iter_mut())
    {
        let a = px[3];
        if a == 255 {
            dst[0] = px[0];
            dst[1] = px[1];
            dst[2] = px[2];
        } else if a == 0 {
            dst[0] = 255;
            dst[1] = 255;
            dst[2] = 255;
        } else {
            let a16 = a as u16;
            let inv = 255 - a16;
            dst[0] = ((px[0] as u16 * a16 + 255 * inv + 127) / 255) as u8;
            dst[1] = ((px[1] as u16 * a16 + 255 * inv + 127) / 255) as u8;
            dst[2] = ((px[2] as u16 * a16 + 255 * inv + 127) / 255) as u8;
        }
    }

    image::RgbImage::from_raw(w, h, out).expect("Output buffer size matches width * height * 3")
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

    fn build_test_multipage_pdf(num_pages: usize) -> Vec<u8> {
        let mut pdf = Vec::from(&b"%PDF-1.4\n"[..]);
        let total_objs = 2 + num_pages * 2;
        let mut offsets = vec![0usize; total_objs + 1];

        offsets[1] = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

        let kids: String = (0..num_pages)
            .map(|i| format!("{} 0 R", 3 + i * 2))
            .collect::<Vec<_>>()
            .join(" ");
        offsets[2] = pdf.len();
        pdf.extend_from_slice(
            format!("2 0 obj\n<< /Type /Pages /Count {num_pages} /Kids [{kids}] >>\nendobj\n")
                .as_bytes(),
        );

        let colors = ["0.9 0.1 0.1", "0.1 0.8 0.2", "0.1 0.2 0.9"];
        for i in 0..num_pages {
            let page_id = 3 + i * 2;
            let content_id = page_id + 1;

            offsets[page_id] = pdf.len();
            pdf.extend_from_slice(
                format!(
                    "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] /Contents {content_id} 0 R >>\nendobj\n"
                )
                .as_bytes(),
            );

            let color = colors[i % colors.len()];
            let stream_body = format!("{color} rg 0 0 60 60 re f\n");
            offsets[content_id] = pdf.len();
            pdf.extend_from_slice(
                format!(
                    "{content_id} 0 obj\n<< /Length {} >>\nstream\n{stream_body}endstream\nendobj\n",
                    stream_body.len()
                )
                .as_bytes(),
            );
        }

        let xref_pos = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n", total_objs + 1).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for off in offsets.iter().skip(1) {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                total_objs + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn multipage_pdf_converts_all_pages_with_expected_names_and_single_page_keeps_plain_name() {
        let dir = std::env::temp_dir().join(format!("xconv_multipage_pdf_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let presets = default_presets();
        let to_png = presets.iter().find(|p| p.id == "to-png").unwrap();
        let to_jpg = presets.iter().find(|p| p.id == "to-jpg").unwrap();
        let cancel = AtomicBool::new(false);

        // 1. 3-page PDF -> 3 PNGs and 3 JPGs
        let pdf_3 = dir.join("relatorio.pdf");
        std::fs::write(&pdf_3, build_test_multipage_pdf(3)).unwrap();
        assert_eq!(pdf_page_count(&pdf_3).unwrap(), 3);

        let mut progress_calls = Vec::new();
        let png_outputs = convert_pdf_to_images_native(&pdf_3, to_png, true, &cancel, |done, total| {
            progress_calls.push((done, total));
        })
        .unwrap()
        .expect("should not cancel");

        assert_eq!(progress_calls, vec![(1, 3), (2, 3), (3, 3)]);
        assert_eq!(
            png_outputs,
            vec![
                dir.join("relatorio - Pagina 01.png"),
                dir.join("relatorio - Pagina 02.png"),
                dir.join("relatorio - Pagina 03.png"),
            ]
        );
        for out in &png_outputs {
            assert!(out.exists(), "Missing {}", out.display());
            let decoded = image::open(out).unwrap();
            assert!(decoded.width() > 0 && decoded.height() > 0);
        }

        // Verify different pages actually rendered distinct colors
        let p1_px = image::open(&png_outputs[0]).unwrap().to_rgb8().get_pixel(10, 10).0;
        let p2_px = image::open(&png_outputs[1]).unwrap().to_rgb8().get_pixel(10, 10).0;
        let p3_px = image::open(&png_outputs[2]).unwrap().to_rgb8().get_pixel(10, 10).0;
        assert_ne!(p1_px, p2_px);
        assert_ne!(p2_px, p3_px);

        let jpg_outputs = convert_pdf_to_images_native(&pdf_3, to_jpg, true, &cancel, |_, _| {})
            .unwrap()
            .unwrap();
        assert_eq!(
            jpg_outputs,
            vec![
                dir.join("relatorio - Pagina 01.jpg"),
                dir.join("relatorio - Pagina 02.jpg"),
                dir.join("relatorio - Pagina 03.jpg"),
            ]
        );
        for out in &jpg_outputs {
            assert!(out.exists());
            let decoded = image::open(out).unwrap();
            assert!(decoded.width() > 0 && decoded.height() > 0);
        }

        // 2. 1-page PDF -> plain name without "- Pagina 01"
        let pdf_1 = dir.join("sample.pdf");
        std::fs::write(&pdf_1, build_test_multipage_pdf(1)).unwrap();
        assert_eq!(pdf_page_count(&pdf_1).unwrap(), 1);
        let single_outputs = convert_pdf_to_images_native(&pdf_1, to_png, true, &cancel, |_, _| {})
            .unwrap()
            .unwrap();
        assert_eq!(single_outputs, vec![dir.join("sample.png")]);
        assert!(single_outputs[0].exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flatten_alpha_white_handles_opaque_transparent_mid_and_no_alpha() {
        let mut rgba = RgbaImage::new(3, 1);
        rgba.put_pixel(0, 0, image::Rgba([20, 40, 60, 255]));
        rgba.put_pixel(1, 0, image::Rgba([20, 40, 60, 0]));
        rgba.put_pixel(2, 0, image::Rgba([0, 0, 0, 128]));
        let flat = flatten_alpha_white(&DynamicImage::ImageRgba8(rgba));
        assert_eq!(flat.get_pixel(0, 0).0, [20, 40, 60]);
        assert_eq!(flat.get_pixel(1, 0).0, [255, 255, 255]);
        assert_eq!(flat.get_pixel(2, 0).0, [127, 127, 127]);

        let mut rgb = RgbImage::new(2, 1);
        rgb.put_pixel(0, 0, image::Rgb([11, 22, 33]));
        rgb.put_pixel(1, 0, image::Rgb([200, 150, 100]));
        let flat_rgb = flatten_alpha_white(&DynamicImage::ImageRgb8(rgb));
        assert_eq!(flat_rgb.get_pixel(0, 0).0, [11, 22, 33]);
        assert_eq!(flat_rgb.get_pixel(1, 0).0, [200, 150, 100]);
    }
}
