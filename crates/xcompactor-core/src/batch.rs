use crate::archive_engine::{compress_to_archive, extract_archive};
use crate::detect::{detect_category, is_office_zip_extension};
use crate::document_engine::compress_document;
use crate::error::{CompactorError, Result};
use crate::ffmpeg::{
    audio_output_extension, compress_audio, compress_video, probe_media, video_output_extension,
};
use crate::image_engine::{compress_image, image_output_extension};
use crate::pdf_engine::compress_pdf;
use crate::types::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{watch, Semaphore};

#[derive(Clone, Default)]
pub struct BatchCancelHandle {
    global: Arc<Mutex<Option<watch::Sender<bool>>>>,
    items: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
}

impl BatchCancelHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_item(&self, id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        if let Ok(mut guard) = self.items.lock() {
            guard.insert(id.to_string(), tx);
        }
        rx
    }

    pub fn cancel_item(&self, id: &str) {
        if let Ok(guard) = self.items.lock() {
            if let Some(tx) = guard.get(id) {
                let _ = tx.send(true);
            }
        }
    }

    pub fn cancel_all(&self) {
        if let Ok(guard) = self.global.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(true);
            }
        }
        if let Ok(guard) = self.items.lock() {
            for tx in guard.values() {
                let _ = tx.send(true);
            }
        }
    }

    fn init_global(&self) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        if let Ok(mut guard) = self.global.lock() {
            *guard = Some(tx);
        }
        rx
    }
}

pub trait BatchCallbacks: Send + Sync + 'static {
    fn on_progress(&self, progress: JobProgress);
    fn on_item_done(&self, result: JobResult);
}

fn build_output_path(input_path: &Path, new_ext: &str, config: &CompressionConfig) -> PathBuf {
    let dir = config
        .output_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            input_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        });

    let _ = std::fs::create_dir_all(&dir);
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");

    let suffix = if config.overwrite {
        ""
    } else {
        &config.output_suffix
    };
    let mut candidate = dir.join(format!("{stem}{suffix}.{new_ext}"));

    if candidate == input_path && !config.overwrite {
        candidate = dir.join(format!("{stem}_xc.{new_ext}"));
    }

    if !config.overwrite && candidate.exists() {
        let mut idx = 1u32;
        loop {
            let alt = dir.join(format!("{stem}{suffix}_{idx}.{new_ext}"));
            if !alt.exists() {
                candidate = alt;
                break;
            }
            idx += 1;
        }
    }
    candidate
}

fn build_temp_path(final_path: &Path, ext: &str) -> PathBuf {
    let parent = final_path.parent().unwrap_or_else(|| Path::new("."));
    let name = final_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    parent.join(format!(
        ".{name}.{}.xcompactor.tmp.{ext}",
        uuid::Uuid::new_v4().simple()
    ))
}

fn compute_savings(original: u64, compressed: u64) -> (i64, f64) {
    let saved_bytes = original as i64 - compressed as i64;
    let saved_percent = if original > 0 {
        (saved_bytes as f64 / original as f64) * 100.0
    } else {
        0.0
    };
    (saved_bytes, (saved_percent * 10.0).round() / 10.0)
}

fn size_limit_bytes(enabled: bool, max_size_mb: f64) -> Option<u64> {
    if !enabled || !max_size_mb.is_finite() || max_size_mb <= 0.0 {
        return None;
    }
    Some((max_size_mb.max(0.05) * 1024.0 * 1024.0) as u64)
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn format_mb(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if (mb - mb.round()).abs() < 0.005 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

fn limit_probe_path(output: &Path) -> PathBuf {
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    let ext = output.extension().and_then(|s| s.to_str()).unwrap_or("tmp");
    parent.join(format!(
        ".xcompactor_limit_{}.{}",
        uuid::Uuid::new_v4().simple(),
        ext
    ))
}

fn compress_image_limited(
    input: &Path,
    output: &Path,
    settings: &ImageSettings,
    max_bytes: Option<u64>,
) -> Result<()> {
    compress_image(input, output, settings)?;
    let Some(limit) = max_bytes else {
        return Ok(());
    };
    if file_len(output) <= limit {
        return Ok(());
    }

    let mut attempts: Vec<ImageSettings> = Vec::new();
    if !settings.lossless {
        for q in [70u8, 55, 42, 32, 22, 14] {
            if q < settings.quality {
                let mut s = settings.clone();
                s.quality = q;
                attempts.push(s);
            }
        }
    }
    for pct in [80u8, 65, 50, 38, 28, 20, 12] {
        let mut s = settings.clone();
        s.resize_mode = ImageResizeMode::Percentage;
        s.scale_percent = pct;
        if !s.lossless {
            let base_q = attempts.last().map(|a| a.quality).unwrap_or(s.quality);
            s.quality = s.quality.min(base_q.min(40));
        }
        attempts.push(s);
    }
    let out_ext = image_output_extension(input, settings);
    if settings.lossless && matches!(out_ext.as_str(), "jpg" | "jpeg" | "webp" | "avif") {
        for (q, pct) in [(45u8, 80u8), (30, 60), (20, 45), (12, 30), (8, 18)] {
            let mut s = settings.clone();
            s.lossless = false;
            s.quality = q;
            s.resize_mode = ImageResizeMode::Percentage;
            s.scale_percent = pct;
            attempts.push(s);
        }
    }

    let probe = limit_probe_path(output);
    for attempt in &attempts {
        let _ = std::fs::remove_file(&probe);
        if compress_image(input, &probe, attempt).is_ok() && file_len(&probe) > 0 {
            let _ = std::fs::remove_file(output);
            let moved = std::fs::rename(&probe, output).is_ok();
            if !moved {
                let _ = std::fs::copy(&probe, output);
                let _ = std::fs::remove_file(&probe);
            }
        }
        if file_len(output) <= limit {
            break;
        }
    }
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

fn compress_pdf_limited(
    input: &Path,
    output: &Path,
    settings: &PdfSettings,
    max_bytes: Option<u64>,
) -> Result<()> {
    compress_pdf(input, output, settings)?;
    let Some(limit) = max_bytes else {
        return Ok(());
    };
    if file_len(output) <= limit {
        return Ok(());
    }

    let attempts = [
        (48u8, 1100u32, false),
        (36, 900, false),
        (28, 750, true),
        (20, 600, true),
        (14, 480, true),
    ];
    let probe = limit_probe_path(output);
    for (quality, dim, gray) in attempts {
        let mut s = settings.clone();
        s.mode = PdfMode::Custom;
        s.image_quality = quality;
        s.max_image_dimension = dim;
        s.grayscale = settings.grayscale || gray;
        s.recompress_streams = true;
        let _ = std::fs::remove_file(&probe);
        if compress_pdf(input, &probe, &s).is_ok() && file_len(&probe) > 0 {
            let _ = std::fs::remove_file(output);
            let moved = std::fs::rename(&probe, output).is_ok();
            if !moved {
                let _ = std::fs::copy(&probe, output);
                let _ = std::fs::remove_file(&probe);
            }
        }
        if file_len(output) <= limit {
            break;
        }
    }
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

fn compress_document_limited(
    input: &Path,
    output: &Path,
    settings: &DocumentSettings,
    max_bytes: Option<u64>,
) -> Result<()> {
    compress_document(input, output, settings)?;
    let Some(limit) = max_bytes else {
        return Ok(());
    };
    if file_len(output) <= limit || !settings.recompress_office_media {
        return Ok(());
    }

    let attempts = [(55u8, 1200u32), (40, 960), (28, 720), (18, 520)];
    let probe = limit_probe_path(output);
    for (quality, dim) in attempts {
        let mut s = settings.clone();
        s.image_quality = quality;
        s.max_image_dimension = dim;
        s.zip_level = 9;
        let _ = std::fs::remove_file(&probe);
        if compress_document(input, &probe, &s).is_ok() && file_len(&probe) > 0 {
            let _ = std::fs::remove_file(output);
            let moved = std::fs::rename(&probe, output).is_ok();
            if !moved {
                let _ = std::fs::copy(&probe, output);
                let _ = std::fs::remove_file(&probe);
            }
        }
        if file_len(output) <= limit {
            break;
        }
    }
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

async fn process_single_item(
    item: BatchItemInput,
    base_config: CompressionConfig,
    cancel_rx: watch::Receiver<bool>,
    callbacks: Arc<dyn BatchCallbacks>,
) -> JobResult {
    let start = Instant::now();
    let mut cfg = item.override_config.unwrap_or(base_config);
    let input_path = PathBuf::from(&item.path);

    let original_size = std::fs::metadata(&input_path).map(|m| m.len()).unwrap_or(0);
    if !input_path.exists() {
        return JobResult {
            id: item.id,
            input_path: item.path,
            output_path: None,
            status: JobStatus::Error,
            original_size: 0,
            compressed_size: 0,
            saved_bytes: 0,
            saved_percent: 0.0,
            elapsed_ms: start.elapsed().as_millis() as u64,
            message: None,
            error: Some("Arquivo não encontrado.".to_string()),
        };
    }

    if *cancel_rx.borrow() {
        return JobResult {
            id: item.id,
            input_path: item.path,
            output_path: None,
            status: JobStatus::Cancelled,
            original_size,
            compressed_size: 0,
            saved_bytes: 0,
            saved_percent: 0.0,
            elapsed_ms: start.elapsed().as_millis() as u64,
            message: None,
            error: None,
        };
    }

    let input_ext = input_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let category = detect_category(&input_path);
    let max_bytes = size_limit_bytes(cfg.size_limit_enabled, cfg.max_size_mb);

    // A hard size cap on lossless audio formats only works with a lossy codec.
    if max_bytes.is_some() && category == FileCategory::Audio {
        let ext = audio_output_extension(&input_path, &cfg.audio);
        if matches!(ext.as_str(), "flac" | "wav") {
            cfg.audio.format = AudioOutputFormat::Opus;
        }
    }

    // Extract mode for archives
    if cfg.archive.extract_mode && category == FileCategory::Archive {
        callbacks.on_progress(JobProgress {
            id: item.id.clone(),
            status: JobStatus::Running,
            percent: 25.0,
            stage: "Extraindo".to_string(),
            speed: None,
            eta_secs: None,
        });
        let base_dir = cfg
            .output_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                input_path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf()
            });
        let stem = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("extracted");
        let dest_dir = base_dir.join(format!("{stem}_extracted"));
        let ip = input_path.clone();
        let dd = dest_dir.clone();
        let res = tokio::task::spawn_blocking(move || extract_archive(&ip, &dd))
            .await
            .map_err(|e| CompactorError::Archive(e.to_string()))
            .and_then(|r| r);

        return match res {
            Ok(_) => JobResult {
                id: item.id,
                input_path: item.path,
                output_path: Some(dest_dir.to_string_lossy().to_string()),
                status: JobStatus::Done,
                original_size,
                compressed_size: original_size,
                saved_bytes: 0,
                saved_percent: 0.0,
                elapsed_ms: start.elapsed().as_millis() as u64,
                message: Some("Extraído com sucesso".to_string()),
                error: None,
            },
            Err(e) => JobResult {
                id: item.id,
                input_path: item.path,
                output_path: None,
                status: JobStatus::Error,
                original_size,
                compressed_size: 0,
                saved_bytes: 0,
                saved_percent: 0.0,
                elapsed_ms: start.elapsed().as_millis() as u64,
                message: None,
                error: Some(e.to_string()),
            },
        };
    }

    // Decide target extension and whether format changed
    let target_ext = if cfg.force_archive_all {
        cfg.archive.format.extension().to_string()
    } else {
        match category {
            FileCategory::Video => video_output_extension(&input_path, &cfg.video),
            FileCategory::Image => image_output_extension(&input_path, &cfg.image),
            FileCategory::Audio => audio_output_extension(&input_path, &cfg.audio),
            FileCategory::Pdf => "pdf".to_string(),
            FileCategory::Document => {
                if is_office_zip_extension(&input_ext) || input_ext == "svg" || input_ext == "json"
                {
                    input_ext.clone()
                } else {
                    cfg.archive.format.extension().to_string()
                }
            }
            FileCategory::Archive | FileCategory::Other => {
                cfg.archive.format.extension().to_string()
            }
        }
    };

    let format_changed = target_ext.to_ascii_lowercase() != input_ext;
    let final_path = build_output_path(&input_path, &target_ext, &cfg);
    let tmp_path = build_temp_path(&final_path, &target_ext);

    callbacks.on_progress(JobProgress {
        id: item.id.clone(),
        status: JobStatus::Running,
        percent: 5.0,
        stage: "Iniciando".to_string(),
        speed: None,
        eta_secs: None,
    });

    let result: Result<()> = if cfg.force_archive_all {
        let ip = input_path.clone();
        let tp = tmp_path.clone();
        let aset = cfg.archive.clone();
        tokio::task::spawn_blocking(move || compress_to_archive(&[ip], &tp, &aset))
            .await
            .map_err(|e| CompactorError::Archive(e.to_string()))
            .and_then(|r| r)
    } else {
        match category {
            FileCategory::Video => {
                let mut video_cfg = cfg.video.clone();
                if let Some(limit) = max_bytes {
                    let limit_mb = limit as f64 / (1024.0 * 1024.0);
                    if matches!(video_cfg.rate_mode, VideoRateMode::TargetSizeMb)
                        && video_cfg.target_size_mb > limit_mb
                    {
                        video_cfg.target_size_mb = limit_mb;
                    }
                }

                let cb_first = Arc::clone(&callbacks);
                let id_first = item.id.clone();
                let first = compress_video(
                    &input_path,
                    &tmp_path,
                    &video_cfg,
                    cancel_rx.clone(),
                    move |pct, stage, speed, eta| {
                        cb_first.on_progress(JobProgress {
                            id: id_first.clone(),
                            status: JobStatus::Running,
                            percent: pct,
                            stage,
                            speed,
                            eta_secs: eta,
                        });
                    },
                )
                .await;

                match first {
                    Ok(()) => {
                        if let Some(limit) = max_bytes {
                            if file_len(&tmp_path) > limit && target_ext != "gif" {
                                let _ = std::fs::remove_file(&tmp_path);
                                let limit_mb = limit as f64 / (1024.0 * 1024.0);
                                let mut fallback = video_cfg.clone();
                                fallback.rate_mode = VideoRateMode::TargetSizeMb;
                                fallback.target_size_mb = limit_mb;
                                fallback.two_pass = true;
                                if matches!(fallback.codec, VideoCodec::Copy | VideoCodec::Gif) {
                                    fallback.codec = VideoCodec::Auto;
                                }
                                let cb_retry = Arc::clone(&callbacks);
                                let id_retry = item.id.clone();
                                compress_video(
                                    &input_path,
                                    &tmp_path,
                                    &fallback,
                                    cancel_rx.clone(),
                                    move |pct, stage, speed, eta| {
                                        cb_retry.on_progress(JobProgress {
                                            id: id_retry.clone(),
                                            status: JobStatus::Running,
                                            percent: pct,
                                            stage,
                                            speed,
                                            eta_secs: eta,
                                        });
                                    },
                                )
                                .await
                            } else {
                                Ok(())
                            }
                        } else {
                            Ok(())
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            FileCategory::Audio => {
                let mut audio_cfg = cfg.audio.clone();
                if let Some(limit) = max_bytes {
                    if let Ok(info) = probe_media(&input_path) {
                        if let Some(dur) = info.duration_secs.filter(|d| *d > 0.1) {
                            let target_kbps =
                                ((limit as f64 * 8.0 * 0.92) / dur / 1000.0).floor() as u32;
                            audio_cfg.bitrate_kbps =
                                audio_cfg.bitrate_kbps.min(target_kbps.max(16));
                        }
                    }
                }

                let mut audio_result: Result<()> = Ok(());
                for attempt in 0..3 {
                    let _ = std::fs::remove_file(&tmp_path);
                    let cb_audio = Arc::clone(&callbacks);
                    let id_audio = item.id.clone();
                    let res = compress_audio(
                        &input_path,
                        &tmp_path,
                        &audio_cfg,
                        cancel_rx.clone(),
                        move |pct, stage, speed, eta| {
                            cb_audio.on_progress(JobProgress {
                                id: id_audio.clone(),
                                status: JobStatus::Running,
                                percent: pct,
                                stage,
                                speed,
                                eta_secs: eta,
                            });
                        },
                    )
                    .await;
                    if let Err(e) = res {
                        audio_result = Err(e);
                        break;
                    }
                    let Some(limit) = max_bytes else {
                        audio_result = Ok(());
                        break;
                    };
                    let produced = file_len(&tmp_path);
                    if produced <= limit {
                        audio_result = Ok(());
                        break;
                    }
                    if attempt < 2 {
                        let next = ((audio_cfg.bitrate_kbps as f64
                            * (limit as f64 / produced.max(1) as f64)
                            * 0.9)
                            .floor() as u32)
                            .max(12);
                        if next < audio_cfg.bitrate_kbps {
                            audio_cfg.bitrate_kbps = next;
                            continue;
                        }
                    }
                    audio_result = Ok(());
                    break;
                }
                audio_result
            }
            FileCategory::Image => {
                let ip = input_path.clone();
                let tp = tmp_path.clone();
                let iset = cfg.image.clone();
                let limit = max_bytes;
                tokio::task::spawn_blocking(move || compress_image_limited(&ip, &tp, &iset, limit))
                    .await
                    .map_err(|e| CompactorError::Png(e.to_string()))
                    .and_then(|r| r)
            }
            FileCategory::Pdf => {
                let ip = input_path.clone();
                let tp = tmp_path.clone();
                let pset = cfg.pdf.clone();
                let limit = max_bytes;
                tokio::task::spawn_blocking(move || compress_pdf_limited(&ip, &tp, &pset, limit))
                    .await
                    .map_err(|e| CompactorError::Pdf(e.to_string()))
                    .and_then(|r| r)
            }
            FileCategory::Document => {
                let ip = input_path.clone();
                let tp = tmp_path.clone();
                let dset = cfg.document.clone();
                let aset = cfg.archive.clone();
                let ext_copy = input_ext.clone();
                let limit = max_bytes;
                tokio::task::spawn_blocking(move || {
                    if is_office_zip_extension(&ext_copy) || ext_copy == "svg" || ext_copy == "json"
                    {
                        compress_document_limited(&ip, &tp, &dset, limit)
                    } else {
                        compress_to_archive(&[ip], &tp, &aset)
                    }
                })
                .await
                .map_err(|e| CompactorError::Archive(e.to_string()))
                .and_then(|r| r)
            }
            FileCategory::Archive | FileCategory::Other => {
                let ip = input_path.clone();
                let tp = tmp_path.clone();
                let aset = cfg.archive.clone();
                tokio::task::spawn_blocking(move || compress_to_archive(&[ip], &tp, &aset))
                    .await
                    .map_err(|e| CompactorError::Archive(e.to_string()))
                    .and_then(|r| r)
            }
        }
    };

    match result {
        Ok(()) => {
            let compressed_size = std::fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0);
            let limit_note = max_bytes.and_then(|limit| {
                if compressed_size > limit {
                    Some(format!("Acima do limite de {}", format_mb(limit)))
                } else {
                    None
                }
            });
            if cfg.keep_smaller_only
                && !format_changed
                && compressed_size >= original_size
                && original_size > 0
            {
                let _ = std::fs::remove_file(&tmp_path);
                return JobResult {
                    id: item.id,
                    input_path: item.path,
                    output_path: None,
                    status: JobStatus::SkippedKeptOriginal,
                    original_size,
                    compressed_size: original_size,
                    saved_bytes: 0,
                    saved_percent: 0.0,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    message: Some("Já estava otimizado; original mantido.".to_string()),
                    error: None,
                };
            }

            if cfg.overwrite && final_path.exists() {
                let _ = std::fs::remove_file(&final_path);
            }
            if let Err(e) = std::fs::rename(&tmp_path, &final_path) {
                // Fallback across filesystems
                if let Err(ce) = std::fs::copy(&tmp_path, &final_path) {
                    let _ = std::fs::remove_file(&tmp_path);
                    return JobResult {
                        id: item.id,
                        input_path: item.path,
                        output_path: None,
                        status: JobStatus::Error,
                        original_size,
                        compressed_size: 0,
                        saved_bytes: 0,
                        saved_percent: 0.0,
                        elapsed_ms: start.elapsed().as_millis() as u64,
                        message: None,
                        error: Some(format!("Erro ao mover saída: {e} / {ce}")),
                    };
                }
                let _ = std::fs::remove_file(&tmp_path);
            }

            let (saved_bytes, saved_percent) = compute_savings(original_size, compressed_size);
            JobResult {
                id: item.id,
                input_path: item.path,
                output_path: Some(final_path.to_string_lossy().to_string()),
                status: JobStatus::Done,
                original_size,
                compressed_size,
                saved_bytes,
                saved_percent,
                elapsed_ms: start.elapsed().as_millis() as u64,
                message: limit_note,
                error: None,
            }
        }
        Err(CompactorError::Cancelled) => {
            let _ = std::fs::remove_file(&tmp_path);
            JobResult {
                id: item.id,
                input_path: item.path,
                output_path: None,
                status: JobStatus::Cancelled,
                original_size,
                compressed_size: 0,
                saved_bytes: 0,
                saved_percent: 0.0,
                elapsed_ms: start.elapsed().as_millis() as u64,
                message: None,
                error: None,
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            JobResult {
                id: item.id,
                input_path: item.path,
                output_path: None,
                status: JobStatus::Error,
                original_size,
                compressed_size: 0,
                saved_bytes: 0,
                saved_percent: 0.0,
                elapsed_ms: start.elapsed().as_millis() as u64,
                message: None,
                error: Some(e.to_string()),
            }
        }
    }
}

pub async fn run_batch(
    items: Vec<BatchItemInput>,
    config: CompressionConfig,
    cancel_handle: BatchCancelHandle,
    callbacks: Arc<dyn BatchCallbacks>,
) -> BatchSummary {
    let start = Instant::now();
    let _global_rx = cancel_handle.init_global();

    // Special path: bundle all items into a single archive
    if config.force_archive_all && config.archive.bundle_mode == ArchiveBundleMode::SingleArchive {
        let total_original: u64 = items
            .iter()
            .map(|i| std::fs::metadata(&i.path).map(|m| m.len()).unwrap_or(0))
            .sum();
        let inputs: Vec<PathBuf> = items.iter().map(|i| PathBuf::from(&i.path)).collect();
        let ext = config.archive.format.extension();
        let out_dir = config
            .output_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                inputs
                    .first()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .unwrap_or_else(|| PathBuf::from("."))
            });
        let _ = std::fs::create_dir_all(&out_dir);
        let bundle_name = if config.archive.bundle_name.trim().is_empty() {
            "xcompactor-bundle"
        } else {
            config.archive.bundle_name.trim()
        };
        let out_path = out_dir.join(format!("{bundle_name}.{ext}"));
        let out_path_clone = out_path.clone();
        let aset = config.archive.clone();
        let res = tokio::task::spawn_blocking(move || {
            compress_to_archive(&inputs, &out_path_clone, &aset)
        })
        .await
        .map_err(|e| CompactorError::Archive(e.to_string()))
        .and_then(|r| r);

        let elapsed_ms = start.elapsed().as_millis() as u64;
        return match res {
            Ok(()) => {
                let comp = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                let (saved_bytes, saved_percent) = compute_savings(total_original, comp);
                let r = JobResult {
                    id: items
                        .first()
                        .map(|i| i.id.clone())
                        .unwrap_or_else(|| "bundle".to_string()),
                    input_path: format!("{} arquivos", items.len()),
                    output_path: Some(out_path.to_string_lossy().to_string()),
                    status: JobStatus::Done,
                    original_size: total_original,
                    compressed_size: comp,
                    saved_bytes,
                    saved_percent,
                    elapsed_ms,
                    message: Some(format!("Pacote criado com {} arquivos", items.len())),
                    error: None,
                };
                callbacks.on_item_done(r.clone());
                BatchSummary {
                    total_files: items.len(),
                    succeeded: 1,
                    skipped: 0,
                    failed: 0,
                    cancelled: 0,
                    total_original_size: total_original,
                    total_compressed_size: comp,
                    total_saved_bytes: saved_bytes,
                    total_saved_percent: saved_percent,
                    elapsed_ms,
                    results: vec![r],
                }
            }
            Err(e) => {
                let r = JobResult {
                    id: "bundle".to_string(),
                    input_path: format!("{} arquivos", items.len()),
                    output_path: None,
                    status: JobStatus::Error,
                    original_size: total_original,
                    compressed_size: 0,
                    saved_bytes: 0,
                    saved_percent: 0.0,
                    elapsed_ms,
                    message: None,
                    error: Some(e.to_string()),
                };
                callbacks.on_item_done(r.clone());
                BatchSummary {
                    total_files: items.len(),
                    succeeded: 0,
                    skipped: 0,
                    failed: items.len(),
                    cancelled: 0,
                    total_original_size: total_original,
                    total_compressed_size: 0,
                    total_saved_bytes: 0,
                    total_saved_percent: 0.0,
                    elapsed_ms,
                    results: vec![r],
                }
            }
        };
    }

    let auto_workers = (num_cpus::get() / 2).clamp(2, 6);
    let max_workers = if config.concurrency > 0 {
        config.concurrency.clamp(1, 16)
    } else {
        auto_workers
    };
    let sem = Arc::new(Semaphore::new(max_workers));
    let ffmpeg_sem = Arc::new(Semaphore::new((max_workers / 2).max(1).min(2)));

    let mut handles = Vec::with_capacity(items.len());
    for item in items {
        let cfg = config.clone();
        let cb = Arc::clone(&callbacks);
        let cancel_rx = cancel_handle.register_item(&item.id);
        let sem_c = Arc::clone(&sem);
        let ff_sem_c = Arc::clone(&ffmpeg_sem);
        let is_media = matches!(
            detect_category(Path::new(&item.path)),
            FileCategory::Video | FileCategory::Audio
        ) && !cfg.force_archive_all;

        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await.expect("semaphore closed");
            let _ff_permit = if is_media {
                Some(ff_sem_c.acquire().await.expect("ffmpeg semaphore closed"))
            } else {
                None
            };
            let res = process_single_item(item, cfg, cancel_rx, Arc::clone(&cb)).await;
            cb.on_item_done(res.clone());
            res
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(r) = h.await {
            results.push(r);
        }
    }

    let mut succeeded = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    let mut cancelled = 0usize;
    let mut total_orig = 0u64;
    let mut total_comp = 0u64;

    for r in &results {
        total_orig += r.original_size;
        match r.status {
            JobStatus::Done => {
                succeeded += 1;
                total_comp += r.compressed_size;
            }
            JobStatus::SkippedKeptOriginal => {
                skipped += 1;
                total_comp += r.original_size;
            }
            JobStatus::Cancelled => {
                cancelled += 1;
                total_comp += r.original_size;
            }
            JobStatus::Error => {
                failed += 1;
                total_comp += r.original_size;
            }
            _ => {}
        }
    }

    let (total_saved_bytes, total_saved_percent) = compute_savings(total_orig, total_comp);
    BatchSummary {
        total_files: results.len(),
        succeeded,
        skipped,
        failed,
        cancelled,
        total_original_size: total_orig,
        total_compressed_size: total_comp,
        total_saved_bytes,
        total_saved_percent,
        elapsed_ms: start.elapsed().as_millis() as u64,
        results,
    }
}
