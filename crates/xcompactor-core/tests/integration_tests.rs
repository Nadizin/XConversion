use image::{Rgb, RgbImage};
use lopdf::{dictionary, Document, Object, Stream};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use tempfile::tempdir;
use xcompactor_core::archive_engine::{compress_to_archive, extract_archive};
use xcompactor_core::batch::{run_batch, BatchCallbacks, BatchCancelHandle};
use xcompactor_core::detect::detect_category;
use xcompactor_core::document_engine::compress_document;
use xcompactor_core::ffmpeg::{compress_audio, compress_video, detect_capabilities, find_ffmpeg};
use xcompactor_core::image_engine::compress_image;
use xcompactor_core::pdf_engine::compress_pdf;
use xcompactor_core::presets::config_for_preset;
use xcompactor_core::types::*;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn make_gradient_image(path: &Path, w: u32, h: u32) -> RgbImage {
    let mut img = RgbImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let r = ((x * 255) / w.max(1)) as u8;
            let g = ((y * 255) / h.max(1)) as u8;
            let b = (((x ^ y) * 3) % 255) as u8;
            img.put_pixel(x, y, Rgb([r, g, b]));
        }
    }
    img.save(path).expect("failed to save test image");
    img
}

fn make_sample_pdf_with_image(path: &Path) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();

    let w = 240u32;
    let h = 180u32;
    let mut raw = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            raw.push(((x * 255) / w) as u8);
            raw.push(((y * 255) / h) as u8);
            raw.push((((x + y) * 2) % 255) as u8);
        }
    }
    let img_stream = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => w as i64,
            "Height" => h as i64,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        raw,
    );
    let img_id = doc.add_object(img_stream);

    let resources_id = doc.add_object(dictionary! {
        "XObject" => dictionary! {
            "Im0" => img_id,
        },
    });
    let content = Stream::new(
        dictionary! {},
        b"q 240 0 0 180 50 500 cm /Im0 Do Q".to_vec(),
    );
    let content_id = doc.add_object(content);
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => resources_id,
        "Contents" => content_id,
    });
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.save(path).expect("failed to save sample pdf");
}

fn make_sample_docx(path: &Path, img_path: &Path) {
    let f = std::fs::File::create(path).expect("create docx");
    let mut z = ZipWriter::new(f);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("word/document.xml", opts).unwrap();
    z.write_all(b"<w:document><w:body><w:p><w:r><w:t>Hello XCompactor</w:t></w:r></w:p></w:body></w:document>")
        .unwrap();
    z.start_file("word/media/pic.png", opts).unwrap();
    let img_bytes = std::fs::read(img_path).unwrap();
    z.write_all(&img_bytes).unwrap();
    z.finish().unwrap();
}

struct NoopCallbacks;
impl BatchCallbacks for NoopCallbacks {
    fn on_progress(&self, _progress: JobProgress) {}
    fn on_item_done(&self, _result: JobResult) {}
}

#[test]
fn test_detect_categories() {
    assert_eq!(detect_category(Path::new("video.mp4")), FileCategory::Video);
    assert_eq!(
        detect_category(Path::new("photo.avif")),
        FileCategory::Image
    );
    assert_eq!(detect_category(Path::new("song.opus")), FileCategory::Audio);
    assert_eq!(detect_category(Path::new("doc.pdf")), FileCategory::Pdf);
    assert_eq!(
        detect_category(Path::new("report.docx")),
        FileCategory::Document
    );
    assert_eq!(
        detect_category(Path::new("backup.tar.zst")),
        FileCategory::Archive
    );
    assert_eq!(
        detect_category(Path::new("bundle.7z")),
        FileCategory::Archive
    );
}

#[test]
fn test_image_engines_all_modes() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("sample.png");
    make_gradient_image(&src, 320, 240);
    let orig_size = std::fs::metadata(&src).unwrap().len();

    // PNG lossless (oxipng)
    let png_out = dir.path().join("out_lossless.png");
    let mut cfg = ImageSettings {
        format: ImageOutputFormat::Png,
        lossless: true,
        oxipng_level: 2,
        ..ImageSettings::default()
    };
    compress_image(&src, &png_out, &cfg).unwrap();
    assert!(png_out.exists() && std::fs::metadata(&png_out).unwrap().len() > 0);

    // PNG8 quantized
    let png8_out = dir.path().join("out_png8.png");
    cfg.format = ImageOutputFormat::Png8;
    cfg.lossless = false;
    cfg.quality = 75;
    compress_image(&src, &png8_out, &cfg).unwrap();
    assert!(png8_out.exists() && std::fs::metadata(&png8_out).unwrap().len() < orig_size);

    // JPEG progressive
    let jpg_out = dir.path().join("out.jpg");
    cfg.format = ImageOutputFormat::Jpeg;
    cfg.quality = 78;
    compress_image(&src, &jpg_out, &cfg).unwrap();
    assert!(jpg_out.exists() && std::fs::metadata(&jpg_out).unwrap().len() < orig_size);

    // WebP lossless / lossy
    let webp_out = dir.path().join("out.webp");
    cfg.format = ImageOutputFormat::Webp;
    cfg.lossless = true;
    compress_image(&src, &webp_out, &cfg).unwrap();
    assert!(webp_out.exists() && std::fs::metadata(&webp_out).unwrap().len() > 0);

    // AVIF (pure Rust ravif)
    let avif_out = dir.path().join("out.avif");
    cfg.format = ImageOutputFormat::Avif;
    cfg.lossless = false;
    cfg.quality = 60;
    cfg.avif_speed = 8;
    compress_image(&src, &avif_out, &cfg).unwrap();
    assert!(avif_out.exists() && std::fs::metadata(&avif_out).unwrap().len() > 0);
}

#[test]
fn test_pdf_lossless_and_aggressive() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("sample.pdf");
    make_sample_pdf_with_image(&src);
    let orig = std::fs::metadata(&src).unwrap().len();

    let out_lossless = dir.path().join("out_lossless.pdf");
    compress_pdf(
        &src,
        &out_lossless,
        &PdfSettings {
            mode: PdfMode::Lossless,
            ..PdfSettings::default()
        },
    )
    .unwrap();
    assert!(out_lossless.exists() && std::fs::metadata(&out_lossless).unwrap().len() > 0);

    let out_extreme = dir.path().join("out_extreme.pdf");
    compress_pdf(
        &src,
        &out_extreme,
        &PdfSettings {
            mode: PdfMode::Extreme,
            ..PdfSettings::default()
        },
    )
    .unwrap();
    let extreme_len = std::fs::metadata(&out_extreme).unwrap().len();
    assert!(extreme_len > 0 && extreme_len < orig);
}

#[test]
fn test_document_engines_docx_svg_json() {
    let dir = tempdir().unwrap();
    let img = dir.path().join("pic.png");
    make_gradient_image(&img, 300, 200);

    let docx = dir.path().join("sample.docx");
    make_sample_docx(&docx, &img);
    let docx_out = dir.path().join("sample_out.docx");
    compress_document(&docx, &docx_out, &DocumentSettings::default()).unwrap();
    assert!(std::fs::metadata(&docx_out).unwrap().len() < std::fs::metadata(&docx).unwrap().len());

    let svg = dir.path().join("icon.svg");
    std::fs::write(
        &svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\">\n  <!-- comment -->\n  <metadata>author</metadata>\n  <rect width=\"10\" height=\"10\" />\n</svg>",
    )
    .unwrap();
    let svg_out = dir.path().join("icon_out.svg");
    compress_document(&svg, &svg_out, &DocumentSettings::default()).unwrap();
    let min_svg = std::fs::read_to_string(&svg_out).unwrap();
    assert!(!min_svg.contains("comment") && !min_svg.contains("metadata"));

    let json = dir.path().join("data.json");
    std::fs::write(
        &json,
        "{\n  \"hello\": \"world\",\n  \"nums\": [1, 2, 3]\n}\n",
    )
    .unwrap();
    let json_out = dir.path().join("data_out.json");
    compress_document(&json, &json_out, &DocumentSettings::default()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&json_out).unwrap(),
        r#"{"hello":"world","nums":[1,2,3]}"#
    );
}

#[test]
fn test_archive_formats_roundtrip() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("payload.txt");
    let content = "XCompactor universal archive compression test payload!\n".repeat(400);
    std::fs::write(&src, &content).unwrap();

    for fmt in [
        ArchiveFormat::Zst,
        ArchiveFormat::Sevenz,
        ArchiveFormat::Zip,
        ArchiveFormat::Xz,
        ArchiveFormat::Br,
        ArchiveFormat::Gz,
        ArchiveFormat::Bz2,
        ArchiveFormat::TarZst,
    ] {
        let out = dir.path().join(format!("out.{}", fmt.extension()));
        let settings = ArchiveSettings {
            format: fmt,
            level: 5,
            zip_method: ZipMethod::Zstd,
            ..ArchiveSettings::default()
        };
        compress_to_archive(std::slice::from_ref(&src), &out, &settings).unwrap();
        let comp_len = std::fs::metadata(&out).unwrap().len();
        assert!(
            comp_len > 0 && comp_len < content.len() as u64,
            "format {:?} failed to shrink",
            fmt
        );

        let ext_dir = dir
            .path()
            .join(format!("extract_{}", fmt.extension().replace('.', "_")));
        extract_archive(&out, &ext_dir).unwrap();
        let extracted = ext_dir.join(match fmt {
            ArchiveFormat::TarZst | ArchiveFormat::Zip | ArchiveFormat::Sevenz => "payload.txt",
            _ => "out",
        });
        assert!(extracted.exists(), "missing extracted file for {:?}", fmt);
        assert_eq!(std::fs::read_to_string(&extracted).unwrap(), content);
    }
}

#[tokio::test]
async fn test_video_audio_and_batch_if_ffmpeg_present() {
    let caps = detect_capabilities();
    if !caps.ffmpeg_available {
        return;
    }
    let ffmpeg = find_ffmpeg().unwrap();
    let dir = tempdir().unwrap();

    // Generate 2-second test video + audio
    let vid = dir.path().join("input.mp4");
    let status = std::process::Command::new(&ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=640x360:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "18",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&vid)
        .status()
        .unwrap();
    assert!(status.success());

    let cancel = BatchCancelHandle::new();
    let rx = cancel.register_item("v1");

    // H.265 CRF
    let out_h265 = dir.path().join("out_h265.mp4");
    compress_video(
        &vid,
        &out_h265,
        &VideoSettings {
            codec: VideoCodec::H265,
            crf: 32,
            speed_preset: VideoSpeedPreset::Ultrafast,
            ..VideoSettings::default()
        },
        rx.clone(),
        |_, _, _, _| {},
    )
    .await
    .unwrap();
    assert!(out_h265.exists() && std::fs::metadata(&out_h265).unwrap().len() > 0);

    // Target size mode (2-pass)
    let out_target = dir.path().join("out_target.mp4");
    compress_video(
        &vid,
        &out_target,
        &VideoSettings {
            codec: VideoCodec::H264,
            rate_mode: VideoRateMode::TargetSizeMb,
            target_size_mb: 0.5,
            two_pass: true,
            speed_preset: VideoSpeedPreset::Ultrafast,
            ..VideoSettings::default()
        },
        rx.clone(),
        |_, _, _, _| {},
    )
    .await
    .unwrap();
    assert!(out_target.exists() && std::fs::metadata(&out_target).unwrap().len() > 0);

    // Audio Opus
    let wav = dir.path().join("tone.wav");
    let st = std::process::Command::new(&ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
        ])
        .arg(&wav)
        .status()
        .unwrap();
    assert!(st.success());

    let opus_out = dir.path().join("tone.opus");
    compress_audio(
        &wav,
        &opus_out,
        &AudioSettings::default(),
        rx,
        |_, _, _, _| {},
    )
    .await
    .unwrap();
    assert!(std::fs::metadata(&opus_out).unwrap().len() < std::fs::metadata(&wav).unwrap().len());

    // Batch run mixing image + pdf + text
    let img = dir.path().join("b.png");
    make_gradient_image(&img, 160, 120);
    let pdf = dir.path().join("b.pdf");
    make_sample_pdf_with_image(&pdf);
    let txt = dir.path().join("b.txt");
    std::fs::write(&txt, "hello ".repeat(500)).unwrap();

    let mut cfg = config_for_preset(CompressionPreset::HighCompression);
    cfg.output_dir = Some(dir.path().join("batch_out").to_string_lossy().to_string());
    let summary = run_batch(
        vec![
            BatchItemInput {
                id: "1".into(),
                path: img.to_string_lossy().into(),
                override_config: None,
            },
            BatchItemInput {
                id: "2".into(),
                path: pdf.to_string_lossy().into(),
                override_config: None,
            },
            BatchItemInput {
                id: "3".into(),
                path: txt.to_string_lossy().into(),
                override_config: None,
            },
        ],
        cfg,
        cancel,
        Arc::new(NoopCallbacks),
    )
    .await;
    assert_eq!(summary.total_files, 3);
    assert_eq!(summary.failed, 0);
}

#[tokio::test]
async fn test_size_limit_image_pdf_and_audio() {
    let dir = tempdir().unwrap();
    let out_dir = dir.path().join("limited_out");
    let limit_mb = 0.035;
    let limit_bytes = (limit_mb * 1024.0 * 1024.0) as u64;

    let img = dir.path().join("photo.png");
    make_gradient_image(&img, 720, 540);
    let pdf = dir.path().join("doc.pdf");
    make_sample_pdf_with_image(&pdf);

    let mut cfg = CompressionConfig {
        preset: CompressionPreset::Custom,
        keep_smaller_only: false,
        size_limit_enabled: true,
        max_size_mb: limit_mb,
        output_dir: Some(out_dir.to_string_lossy().to_string()),
        ..Default::default()
    };
    cfg.image.format = ImageOutputFormat::Jpeg;
    cfg.image.quality = 95;
    cfg.image.resize_mode = ImageResizeMode::None;

    let summary = run_batch(
        vec![
            BatchItemInput {
                id: "img".into(),
                path: img.to_string_lossy().into(),
                override_config: None,
            },
            BatchItemInput {
                id: "pdf".into(),
                path: pdf.to_string_lossy().into(),
                override_config: None,
            },
        ],
        cfg,
        BatchCancelHandle::new(),
        Arc::new(NoopCallbacks),
    )
    .await;

    assert_eq!(summary.total_files, 2);
    assert_eq!(summary.failed, 0);
    for result in &summary.results {
        assert!(matches!(result.status, JobStatus::Done));
        assert!(
            result.compressed_size <= limit_bytes,
            "{} exceeded size limit: {} > {}",
            result.input_path,
            result.compressed_size,
            limit_bytes
        );
    }

    // Audio in a lossless format should fall back to a lossy codec to respect the cap.
    if detect_capabilities().ffmpeg_available {
        let ffmpeg = find_ffmpeg().unwrap();
        let wav = dir.path().join("tone.wav");
        let status = std::process::Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=6",
            ])
            .arg(&wav)
            .status()
            .unwrap();
        assert!(status.success());

        let audio_out = dir.path().join("audio_out");
        let mut audio_cfg = CompressionConfig {
            preset: CompressionPreset::Custom,
            keep_smaller_only: false,
            size_limit_enabled: true,
            max_size_mb: 0.08,
            output_dir: Some(audio_out.to_string_lossy().to_string()),
            ..Default::default()
        };
        audio_cfg.audio.format = AudioOutputFormat::Wav;

        let summary = run_batch(
            vec![BatchItemInput {
                id: "audio".into(),
                path: wav.to_string_lossy().into(),
                override_config: None,
            }],
            audio_cfg,
            BatchCancelHandle::new(),
            Arc::new(NoopCallbacks),
        )
        .await;
        assert_eq!(summary.failed, 0);
        let res = &summary.results[0];
        assert!(matches!(res.status, JobStatus::Done));
        assert!(res.output_path.as_deref().unwrap_or("").ends_with(".opus"));
        assert!(
            res.compressed_size <= (0.08 * 1024.0 * 1024.0) as u64,
            "audio exceeded size limit: {}",
            res.compressed_size
        );
    }
}

#[tokio::test]
async fn test_size_limit_video_if_ffmpeg_present() {
    if !detect_capabilities().ffmpeg_available {
        return;
    }
    let ffmpeg = find_ffmpeg().unwrap();
    let dir = tempdir().unwrap();
    let vid = dir.path().join("input.mp4");
    let status = std::process::Command::new(&ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=3:size=1280x720:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "18",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&vid)
        .status()
        .unwrap();
    assert!(status.success());

    let limit_mb = 0.5;
    let limit_bytes = (limit_mb * 1024.0 * 1024.0) as u64;
    let out_dir = dir.path().join("video_out");
    let mut cfg = CompressionConfig {
        preset: CompressionPreset::Custom,
        keep_smaller_only: false,
        size_limit_enabled: true,
        max_size_mb: limit_mb,
        output_dir: Some(out_dir.to_string_lossy().to_string()),
        ..Default::default()
    };
    cfg.video.codec = VideoCodec::H264;
    cfg.video.rate_mode = VideoRateMode::Crf;
    cfg.video.crf = 18;
    cfg.video.speed_preset = VideoSpeedPreset::Ultrafast;

    let summary = run_batch(
        vec![BatchItemInput {
            id: "vid".into(),
            path: vid.to_string_lossy().into(),
            override_config: None,
        }],
        cfg,
        BatchCancelHandle::new(),
        Arc::new(NoopCallbacks),
    )
    .await;
    assert_eq!(summary.failed, 0);
    let res = &summary.results[0];
    assert!(matches!(res.status, JobStatus::Done));
    assert!(
        res.compressed_size <= limit_bytes,
        "video exceeded size limit: {} > {}",
        res.compressed_size,
        limit_bytes
    );
    assert!(res.message.is_none(), "unexpected note: {:?}", res.message);
}
