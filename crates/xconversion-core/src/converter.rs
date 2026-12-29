use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, Semaphore};

use crate::config::{
    AppConfig, AudioCodec, EngineKind, OutputFormat, PostConversionAction, PreferredGpuVendor,
    Preset, Rotation, VideoCodec,
};
use crate::extra_converters::{
    convert_archive_native, convert_data_native, convert_image_to_pdf_native,
    convert_with_libreoffice, convert_with_pandoc,
};
use crate::extras::ExtrasManager;
use crate::gpu::{GpuCapabilities, GpuVendor};
use crate::image_converter::{
    can_convert_natively, can_decode_natively, convert_image_native, convert_pdf_to_images_native,
    decode_image, decode_pdf_page_from_bytes, is_ffmpeg_image_ext, is_pdf_path, load_pdf_bytes,
};
use crate::paths::AppPaths;
use crate::probe::{probe_media, MediaInfo};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversionBackend {
    Remux,
    NativeRust { label: String },
    ExternalTool { label: String },
    Gpu { label: String, encoder: String },
    Cpu { encoder: String },
    CpuFallback { encoder: String, gpu_error: String },
}

impl ConversionBackend {
    pub fn badge(&self) -> String {
        match self {
            ConversionBackend::Remux => "REMUX".into(),
            ConversionBackend::NativeRust { label } => label.clone(),
            ConversionBackend::ExternalTool { label } => label.clone(),
            ConversionBackend::Gpu { label, .. } => label.clone(),
            ConversionBackend::Cpu { .. } => "CPU".into(),
            ConversionBackend::CpuFallback { .. } => "CPU FALLBACK".into(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProgressMetrics {
    pub percent: f32,
    pub out_time_secs: f64,
    pub total_duration_secs: f64,
    pub fps: f32,
    pub speed_x: f32,
    pub eta_secs: Option<f64>,
    pub output_size_bytes: u64,
}

#[derive(Debug, Clone)]
pub enum ConversionEvent {
    Queued {
        job_id: usize,
        input: PathBuf,
        output: PathBuf,
        preset_name: String,
    },
    Started {
        job_id: usize,
        backend: ConversionBackend,
        duration_secs: f64,
    },
    Progress {
        job_id: usize,
        metrics: ProgressMetrics,
    },
    FallbackToCpu {
        job_id: usize,
        reason: String,
    },
    Completed {
        job_id: usize,
        result: ConversionResult,
    },
    Failed {
        job_id: usize,
        error: String,
    },
    Cancelled {
        job_id: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ConversionResult {
    pub input: PathBuf,
    pub output: PathBuf,
    pub extra_outputs: Vec<PathBuf>,
    pub backend: ConversionBackend,
    pub elapsed_secs: f64,
    pub input_size_bytes: u64,
    pub output_size_bytes: u64,
}

impl ConversionResult {
    pub fn output_count(&self) -> usize {
        1 + self.extra_outputs.len()
    }
}

#[derive(Debug, Clone)]
pub struct ConversionJob {
    pub id: usize,
    pub input: PathBuf,
    pub preset: Preset,
}

pub struct ConversionManager {
    ffmpeg_path: Option<PathBuf>,
    ffprobe_path: Option<PathBuf>,
    gpu: Arc<GpuCapabilities>,
    config: Arc<AppConfig>,
    ffmpeg_semaphore: Arc<Semaphore>,
    native_semaphore: Arc<Semaphore>,
}

fn is_native_job(job: &ConversionJob) -> bool {
    let cat = job.preset.category.as_str();
    if matches!(cat, "Data" | "Archive") {
        return true;
    }
    if cat == "Document" {
        return job.preset.output_format == OutputFormat::Pdf
            && can_decode_natively(&job.input);
    }
    can_convert_natively(&job.input, &job.preset)
}

impl ConversionManager {
    pub fn new(
        ffmpeg_path: Option<PathBuf>,
        ffprobe_path: Option<PathBuf>,
        gpu: Option<GpuCapabilities>,
        config: AppConfig,
    ) -> Self {
        let gpu_concurrency = config.max_concurrent_gpu_jobs.clamp(1, 8);
        let native_concurrency = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 12);
        let default_gpu = gpu.unwrap_or(GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: String::new(),
            gpu_name: None,
            driver_version: None,
            primary_vendor: GpuVendor::CpuOnly,
            detected_gpus: Vec::new(),
            encoders: Vec::new(),
        });
        Self {
            ffmpeg_path,
            ffprobe_path,
            gpu: Arc::new(default_gpu),
            config: Arc::new(config),
            ffmpeg_semaphore: Arc::new(Semaphore::new(gpu_concurrency)),
            native_semaphore: Arc::new(Semaphore::new(native_concurrency)),
        }
    }

    pub fn needs_ffmpeg(jobs: &[ConversionJob]) -> bool {
        jobs.iter().any(|j| {
            let cat = j.preset.category.as_str();
            if cat == "Document" {
                return j.preset.output_format == OutputFormat::Pdf
                    && is_ffmpeg_image_ext(&j.input);
            }
            if matches!(cat, "Data" | "Archive") {
                return false;
            }
            !can_convert_natively(&j.input, &j.preset)
        })
    }

    pub async fn run_batch(
        &self,
        jobs: Vec<ConversionJob>,
        tx: mpsc::UnboundedSender<ConversionEvent>,
        cancel_flag: Arc<AtomicBool>,
    ) {
        let mut handles = Vec::with_capacity(jobs.len());

        for job in jobs {
            let output =
                resolve_output_path(&job.input, &job.preset, self.config.overwrite_existing);
            let _ = tx.send(ConversionEvent::Queued {
                job_id: job.id,
                input: job.input.clone(),
                output: output.clone(),
                preset_name: job.preset.name.clone(),
            });

            let ffmpeg = self.ffmpeg_path.clone();
            let ffprobe = self.ffprobe_path.clone();
            let gpu = Arc::clone(&self.gpu);
            let config = Arc::clone(&self.config);
            let sem = if is_native_job(&job) {
                Arc::clone(&self.native_semaphore)
            } else {
                Arc::clone(&self.ffmpeg_semaphore)
            };
            let tx_clone = tx.clone();
            let cancel = Arc::clone(&cancel_flag);

            handles.push(tokio::spawn(async move {
                let _permit = match sem.acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => return,
                };
                if cancel.load(Ordering::Relaxed) {
                    let _ = tx_clone.send(ConversionEvent::Cancelled { job_id: job.id });
                    return;
                }
                execute_single_job(
                    job,
                    output,
                    ffmpeg.as_deref(),
                    ffprobe.as_deref(),
                    &gpu,
                    &config,
                    &tx_clone,
                    cancel,
                )
                .await;
            }));
        }

        for h in handles {
            let _ = h.await;
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_single_job(
    job: ConversionJob,
    output: PathBuf,
    ffmpeg_path: Option<&Path>,
    ffprobe_path: Option<&Path>,
    gpu: &GpuCapabilities,
    config: &AppConfig,
    tx: &mpsc::UnboundedSender<ConversionEvent>,
    cancel_flag: Arc<AtomicBool>,
) {
    let started_at = std::time::Instant::now();
    let input_size = std::fs::metadata(&job.input).map(|m| m.len()).unwrap_or(0);

    // 0. Extra Categories: Structured Data, Archives, Documents/Office/PDF
    if matches!(job.preset.category.as_str(), "Data" | "Archive" | "Document") {
        let backend = if job.preset.category == "Data"
            || job.preset.category == "Archive"
            || (job.preset.output_format == OutputFormat::Pdf && can_decode_natively(&job.input))
        {
            ConversionBackend::NativeRust {
                label: "RUST NATIVO".into(),
            }
        } else if job.preset.output_format == OutputFormat::Pdf && is_ffmpeg_image_ext(&job.input) {
            ConversionBackend::Cpu {
                encoder: "ffmpeg-pdf".into(),
            }
        } else if job.preset.engine == EngineKind::External("pandoc".into()) {
            ConversionBackend::ExternalTool {
                label: "PANDOC".into(),
            }
        } else {
            ConversionBackend::ExternalTool {
                label: "LIBREOFFICE".into(),
            }
        };

        let _ = tx.send(ConversionEvent::Started {
            job_id: job.id,
            backend: backend.clone(),
            duration_secs: 0.0,
        });

        let inp = job.input.clone();
        let out = output.clone();
        let preset_clone = job.preset.clone();

        let res: Result<()> = async {
            match job.preset.category.as_str() {
                "Data" => {
                    tokio::task::spawn_blocking(move || convert_data_native(&inp, &out, &preset_clone))
                        .await
                        .map_err(|e| anyhow!("Erro na thread de dados: {e}"))?
                }
                "Archive" => {
                    tokio::task::spawn_blocking(move || convert_archive_native(&inp, &out, &preset_clone))
                        .await
                        .map_err(|e| anyhow!("Erro na thread de compactacao: {e}"))?
                }
                _ => {
                    if job.preset.output_format == OutputFormat::Pdf && can_decode_natively(&inp) {
                        let q = preset_clone.quality_percent;
                        tokio::task::spawn_blocking(move || convert_image_to_pdf_native(&inp, &out, q))
                            .await
                            .map_err(|e| anyhow!("Erro na thread PDF: {e}"))?
                    } else if job.preset.output_format == OutputFormat::Pdf && is_ffmpeg_image_ext(&inp) {
                        let ff = ffmpeg_path.ok_or_else(|| {
                            anyhow!("Motor FFmpeg nao disponivel para decodificar {}.", inp.display())
                        })?;
                        let tmp_png = unique_temp_path("xconv_pdfimg", job.id, "png");
                        let _tmp_guard = TempFileGuard(tmp_png.clone());
                        decode_ffmpeg_image_to_png(ff, &inp, &tmp_png).await?;
                        let q = preset_clone.quality_percent;
                        let tmp_clone = tmp_png.clone();
                        tokio::task::spawn_blocking(move || convert_image_to_pdf_native(&tmp_clone, &out, q))
                            .await
                            .map_err(|e| anyhow!("Erro na thread PDF: {e}"))?
                    } else if job.preset.engine == EngineKind::External("pandoc".into()) {
                        let paths = AppPaths::resolve()?;
                        let mgr = ExtrasManager::new(paths);
                        let pandoc = mgr.resolve_pandoc().ok_or_else(|| {
                            anyhow!("Pandoc nao encontrado. Instale o pacote 'Texto, Markdown & Documentos' na aba Extras & Codecs.")
                        })?;
                        convert_with_pandoc(&pandoc, &inp, &out, &preset_clone).await
                    } else {
                        let paths = AppPaths::resolve()?;
                        let mgr = ExtrasManager::new(paths);
                        let soffice = mgr.resolve_libreoffice().ok_or_else(|| {
                            anyhow!("LibreOffice nao encontrado. Instale o pacote 'Office & PDF' na aba Extras & Codecs.")
                        })?;
                        convert_with_libreoffice(&soffice, &inp, &out, &preset_clone.output_extension)
                            .await
                    }
                }
            }
        }
        .await;

        match res {
            Ok(()) => {
                let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                let _ = apply_post_action(&job.input, job.preset.post_action);
                let _ = tx.send(ConversionEvent::Completed {
                    job_id: job.id,
                    result: ConversionResult {
                        input: job.input,
                        output,
                        extra_outputs: Vec::new(),
                        backend,
                        elapsed_secs: started_at.elapsed().as_secs_f64(),
                        input_size_bytes: input_size,
                        output_size_bytes: output_size,
                    },
                });
            }
            Err(err) => {
                let _ = std::fs::remove_file(&output);
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("{err:#}"),
                });
            }
        }
        return;
    }

    // 1. Pure-Rust Instant Image Pipeline (PNG/JPG/WebP/ICO/BMP/TIFF/SVG/PDF)
    if can_convert_natively(&job.input, &job.preset) {
        let backend = ConversionBackend::NativeRust {
            label: "RUST NATIVO".into(),
        };
        let _ = tx.send(ConversionEvent::Started {
            job_id: job.id,
            backend: backend.clone(),
            duration_secs: 0.0,
        });

        if is_pdf_path(&job.input) {
            let inp = job.input.clone();
            let preset_clone = job.preset.clone();
            let overwrite = config.overwrite_existing;
            let cancel_clone = Arc::clone(&cancel_flag);
            let tx_prog = tx.clone();
            let job_id = job.id;

            let res = tokio::task::spawn_blocking(move || {
                convert_pdf_to_images_native(&inp, &preset_clone, overwrite, &cancel_clone, |done, total| {
                    let pct = if total > 0 {
                        (done as f32 / total as f32) * 100.0
                    } else {
                        100.0
                    };
                    let _ = tx_prog.send(ConversionEvent::Progress {
                        job_id,
                        metrics: ProgressMetrics {
                            percent: pct,
                            ..Default::default()
                        },
                    });
                })
            })
            .await;

            match res {
                Ok(Ok(Some(outputs))) if !outputs.is_empty() => {
                    let output_size: u64 = outputs
                        .iter()
                        .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
                        .sum();
                    let primary = outputs[0].clone();
                    let extra_outputs = outputs[1..].to_vec();
                    let _ = apply_post_action(&job.input, job.preset.post_action);
                    let _ = tx.send(ConversionEvent::Completed {
                        job_id: job.id,
                        result: ConversionResult {
                            input: job.input,
                            output: primary,
                            extra_outputs,
                            backend,
                            elapsed_secs: started_at.elapsed().as_secs_f64(),
                            input_size_bytes: input_size,
                            output_size_bytes: output_size,
                        },
                    });
                }
                Ok(Ok(Some(_))) => {
                    let _ = tx.send(ConversionEvent::Failed {
                        job_id: job.id,
                        error: "PDF nao gerou nenhuma pagina.".into(),
                    });
                }
                Ok(Ok(None)) => {
                    let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
                }
                Ok(Err(err)) => {
                    let _ = tx.send(ConversionEvent::Failed {
                        job_id: job.id,
                        error: format!("{err:#}"),
                    });
                }
                Err(join_err) => {
                    let _ = tx.send(ConversionEvent::Failed {
                        job_id: job.id,
                        error: format!("Erro na thread de PDF: {join_err}"),
                    });
                }
            }
            return;
        }

        let inp = job.input.clone();
        let out = output.clone();
        let preset_clone = job.preset.clone();
        let res = tokio::task::spawn_blocking(move || convert_image_native(&inp, &out, &preset_clone))
            .await;

        match res {
            Ok(Ok(())) => {
                let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                let _ = apply_post_action(&job.input, job.preset.post_action);
                let _ = tx.send(ConversionEvent::Completed {
                    job_id: job.id,
                    result: ConversionResult {
                        input: job.input,
                        output,
                        extra_outputs: Vec::new(),
                        backend,
                        elapsed_secs: started_at.elapsed().as_secs_f64(),
                        input_size_bytes: input_size,
                        output_size_bytes: output_size,
                    },
                });
            }
            Ok(Err(err)) => {
                let _ = std::fs::remove_file(&output);
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("{err:#}"),
                });
            }
            Err(join_err) => {
                let _ = std::fs::remove_file(&output);
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("Erro na thread de imagem: {join_err}"),
                });
            }
        }
        return;
    }

    // 2. FFmpeg Pipeline (Video / Audio / AVIF / HEIC / PSD images)
    let Some(ffmpeg_path) = ffmpeg_path else {
        let _ = tx.send(ConversionEvent::Failed {
            job_id: job.id,
            error: "Motor FFmpeg nao disponivel para este formato.".into(),
        });
        return;
    };

    // 2a. FFmpeg-decoded image (HEIC/AVIF/PSD) -> ICO (FFmpeg has no ICO encoder)
    if job.preset.category == "Image"
        && job.preset.output_format == OutputFormat::Ico
        && is_ffmpeg_image_ext(&job.input)
    {
        let backend = ConversionBackend::Cpu {
            encoder: "ffmpeg-ico".into(),
        };
        let _ = tx.send(ConversionEvent::Started {
            job_id: job.id,
            backend: backend.clone(),
            duration_secs: 0.0,
        });

        let tmp_png = unique_temp_path("xconv_ico", job.id, "png");
        let _tmp_guard = TempFileGuard(tmp_png.clone());
        let res: Result<()> = async {
            decode_ffmpeg_image_to_png(ffmpeg_path, &job.input, &tmp_png).await?;
            let tmp_clone = tmp_png.clone();
            let out = output.clone();
            let preset_clone = job.preset.clone();
            tokio::task::spawn_blocking(move || convert_image_native(&tmp_clone, &out, &preset_clone))
                .await
                .map_err(|e| anyhow!("Erro na thread ICO: {e}"))?
        }
        .await;

        match res {
            Ok(()) => {
                let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                let _ = apply_post_action(&job.input, job.preset.post_action);
                let _ = tx.send(ConversionEvent::Completed {
                    job_id: job.id,
                    result: ConversionResult {
                        input: job.input,
                        output,
                        extra_outputs: Vec::new(),
                        backend,
                        elapsed_secs: started_at.elapsed().as_secs_f64(),
                        input_size_bytes: input_size,
                        output_size_bytes: output_size,
                    },
                });
            }
            Err(err) => {
                let _ = std::fs::remove_file(&output);
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("{err:#}"),
                });
            }
        }
        return;
    }

    // 2b. Rust-decoded-only images (SVG, PDF, RAW, QOI) -> AVIF or GIF via temp PNG + FFmpeg
    if is_pdf_path(&job.input)
        && matches!(
            job.preset.output_format,
            OutputFormat::Avif | OutputFormat::Gif
        )
    {
        execute_pdf_via_ffmpeg_job(
            job,
            ffmpeg_path,
            gpu,
            config,
            tx,
            cancel_flag,
            started_at,
            input_size,
        )
        .await;
        return;
    }

    let mut _rust_img_guard: Option<TempFileGuard> = None;
    let effective_input: PathBuf = if matches!(
        job.preset.output_format,
        OutputFormat::Avif | OutputFormat::Gif
    ) && matches!(
        job.input
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "svg" | "pdf" | "arw" | "cr2" | "nef" | "raf" | "dng" | "dns" | "qoi"
    ) {
        let tmp_png = unique_temp_path("xconv_img", job.id, "png");
        let inp = job.input.clone();
        let tmp_clone = tmp_png.clone();
        let decode_res = tokio::task::spawn_blocking(move || -> Result<()> {
            let img = decode_image(&inp)?;
            img.save_with_format(&tmp_clone, image::ImageFormat::Png)
                .with_context(|| "Falha ao preparar PNG temporario para AVIF".to_string())?;
            Ok(())
        })
        .await;
        match decode_res {
            Ok(Ok(())) => {
                _rust_img_guard = Some(TempFileGuard(tmp_png.clone()));
                tmp_png
            }
            Ok(Err(err)) => {
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("{err:#}"),
                });
                return;
            }
            Err(err) => {
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("Erro na thread de decodificacao: {err}"),
                });
                return;
            }
        }
    } else {
        job.input.clone()
    };

    let media = if let Some(fp) = ffprobe_path {
        probe_media(fp, &job.input).await.unwrap_or_default()
    } else {
        MediaInfo::default()
    };

    if job.preset.video_codec == VideoCodec::Gif {
        let palette_path = unique_temp_palette_path(job.id);
        let _palette_guard = TempFileGuard(palette_path.clone());

        let (primary_backend, pass1_args, pass2_args) = build_gif_two_pass_args(
            &effective_input,
            &palette_path,
            &output,
            &job.preset,
            &media,
            gpu,
            config.prefer_gpu,
            config.preferred_gpu_vendor,
            false,
        );

        let _ = tx.send(ConversionEvent::Started {
            job_id: job.id,
            backend: primary_backend.clone(),
            duration_secs: media.duration_secs,
        });
        let _ = tx.send(ConversionEvent::Progress {
            job_id: job.id,
            metrics: ProgressMetrics {
                percent: 5.0,
                total_duration_secs: media.duration_secs,
                ..Default::default()
            },
        });

        match run_gif_two_pass(
            job.id,
            ffmpeg_path,
            &pass1_args,
            &pass2_args,
            media.duration_secs,
            tx,
            Arc::clone(&cancel_flag),
        )
        .await
        {
            Ok(()) => {
                let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                let _ = apply_post_action(&job.input, job.preset.post_action);
                let _ = tx.send(ConversionEvent::Completed {
                    job_id: job.id,
                    result: ConversionResult {
                        input: job.input,
                        output,
                        extra_outputs: Vec::new(),
                        backend: primary_backend,
                        elapsed_secs: started_at.elapsed().as_secs_f64(),
                        input_size_bytes: input_size,
                        output_size_bytes: output_size,
                    },
                });
            }
            Err(RunError::Cancelled) => {
                let _ = std::fs::remove_file(&output);
                let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
            }
            Err(RunError::Failed(first_err)) => {
                let _ = std::fs::remove_file(&output);
                let _ = std::fs::remove_file(&palette_path);

                if !cancel_flag.load(Ordering::Relaxed) {
                    if matches!(primary_backend, ConversionBackend::Gpu { .. }) {
                        let _ = tx.send(ConversionEvent::FallbackToCpu {
                            job_id: job.id,
                            reason: first_err.clone(),
                        });
                    }

                    let (cpu_backend_raw, cpu_p1, cpu_p2) = build_gif_two_pass_args(
                        &effective_input,
                        &palette_path,
                        &output,
                        &job.preset,
                        &media,
                        gpu,
                        false,
                        PreferredGpuVendor::Auto,
                        true,
                    );

                    let fallback_backend = if matches!(primary_backend, ConversionBackend::Gpu { .. }) {
                        match cpu_backend_raw {
                            ConversionBackend::Cpu { encoder } => ConversionBackend::CpuFallback {
                                encoder,
                                gpu_error: first_err.clone(),
                            },
                            other => other,
                        }
                    } else {
                        cpu_backend_raw
                    };

                    let _ = tx.send(ConversionEvent::Started {
                        job_id: job.id,
                        backend: fallback_backend.clone(),
                        duration_secs: media.duration_secs,
                    });
                    let _ = tx.send(ConversionEvent::Progress {
                        job_id: job.id,
                        metrics: ProgressMetrics {
                            percent: 5.0,
                            total_duration_secs: media.duration_secs,
                            ..Default::default()
                        },
                    });

                    match run_gif_two_pass(
                        job.id,
                        ffmpeg_path,
                        &cpu_p1,
                        &cpu_p2,
                        media.duration_secs,
                        tx,
                        cancel_flag,
                    )
                    .await
                    {
                        Ok(()) => {
                            let output_size =
                                std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                            let _ = apply_post_action(&job.input, job.preset.post_action);
                            let _ = tx.send(ConversionEvent::Completed {
                                job_id: job.id,
                                result: ConversionResult {
                                    input: job.input,
                                    output,
                                    extra_outputs: Vec::new(),
                                    backend: fallback_backend,
                                    elapsed_secs: started_at.elapsed().as_secs_f64(),
                                    input_size_bytes: input_size,
                                    output_size_bytes: output_size,
                                },
                            });
                        }
                        Err(RunError::Cancelled) => {
                            let _ = std::fs::remove_file(&output);
                            let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
                        }
                        Err(RunError::Failed(cpu_err)) => {
                            let _ = std::fs::remove_file(&output);
                            let msg = if matches!(primary_backend, ConversionBackend::Gpu { .. }) {
                                format!("Falha GPU: {first_err}\nFalha CPU: {cpu_err}")
                            } else {
                                format!("Falha stats=diff: {first_err}\nFalha stats=full: {cpu_err}")
                            };
                            let _ = tx.send(ConversionEvent::Failed {
                                job_id: job.id,
                                error: msg,
                            });
                        }
                    }
                } else {
                    let _ = tx.send(ConversionEvent::Failed {
                        job_id: job.id,
                        error: first_err,
                    });
                }
            }
        }
        return;
    }

    let (primary_backend, primary_args) = build_ffmpeg_args(
        &effective_input,
        &output,
        &job.preset,
        &media,
        gpu,
        config.prefer_gpu,
        config.preferred_gpu_vendor,
        false,
    );

    let _ = tx.send(ConversionEvent::Started {
        job_id: job.id,
        backend: primary_backend.clone(),
        duration_secs: media.duration_secs,
    });

    match run_ffmpeg_with_progress(
        job.id,
        ffmpeg_path,
        &primary_args,
        media.duration_secs,
        tx,
        Arc::clone(&cancel_flag),
        0.0,
        100.0,
    )
    .await
    {
        Ok(()) => {
            let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
            let _ = apply_post_action(&job.input, job.preset.post_action);
            let _ = tx.send(ConversionEvent::Completed {
                job_id: job.id,
                result: ConversionResult {
                    input: job.input,
                    output,
                    extra_outputs: Vec::new(),
                    backend: primary_backend,
                    elapsed_secs: started_at.elapsed().as_secs_f64(),
                    input_size_bytes: input_size,
                    output_size_bytes: output_size,
                },
            });
        }
        Err(RunError::Cancelled) => {
            let _ = std::fs::remove_file(&output);
            let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
        }
        Err(RunError::Failed(gpu_err)) => {
            let _ = std::fs::remove_file(&output);

            // Automatic safe fallback from GPU / Remux to CPU software encoding
            let can_fallback = matches!(
                primary_backend,
                ConversionBackend::Gpu { .. } | ConversionBackend::Remux
            );

            if can_fallback && !cancel_flag.load(Ordering::Relaxed) {
                let _ = tx.send(ConversionEvent::FallbackToCpu {
                    job_id: job.id,
                    reason: gpu_err.clone(),
                });

                let (cpu_backend_raw, cpu_args) = build_ffmpeg_args(
                    &effective_input,
                    &output,
                    &job.preset,
                    &media,
                    gpu,
                    false,
                    PreferredGpuVendor::Auto,
                    true,
                );

                let fallback_backend = match cpu_backend_raw {
                    ConversionBackend::Cpu { encoder } => ConversionBackend::CpuFallback {
                        encoder,
                        gpu_error: gpu_err.clone(),
                    },
                    other => other,
                };

                let _ = tx.send(ConversionEvent::Started {
                    job_id: job.id,
                    backend: fallback_backend.clone(),
                    duration_secs: media.duration_secs,
                });

                match run_ffmpeg_with_progress(
                    job.id,
                    ffmpeg_path,
                    &cpu_args,
                    media.duration_secs,
                    tx,
                    cancel_flag,
                    0.0,
                    100.0,
                )
                .await
                {
                    Ok(()) => {
                        let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                        let _ = apply_post_action(&job.input, job.preset.post_action);
                        let _ = tx.send(ConversionEvent::Completed {
                            job_id: job.id,
                            result: ConversionResult {
                                input: job.input,
                                output,
                                extra_outputs: Vec::new(),
                                backend: fallback_backend,
                                elapsed_secs: started_at.elapsed().as_secs_f64(),
                                input_size_bytes: input_size,
                                output_size_bytes: output_size,
                            },
                        });
                    }
                    Err(RunError::Cancelled) => {
                        let _ = std::fs::remove_file(&output);
                        let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
                    }
                    Err(RunError::Failed(cpu_err)) => {
                        let _ = std::fs::remove_file(&output);
                        let _ = tx.send(ConversionEvent::Failed {
                            job_id: job.id,
                            error: format!("Falha GPU: {gpu_err}\nFalha CPU: {cpu_err}"),
                        });
                    }
                }
            } else {
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: gpu_err,
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_pdf_via_ffmpeg_job(
    job: ConversionJob,
    ffmpeg_path: &Path,
    gpu: &GpuCapabilities,
    config: &AppConfig,
    tx: &mpsc::UnboundedSender<ConversionEvent>,
    cancel_flag: Arc<AtomicBool>,
    started_at: std::time::Instant,
    input_size: u64,
) {
    let inp_for_load = job.input.clone();
    let load_res = tokio::task::spawn_blocking(move || load_pdf_bytes(&inp_for_load)).await;
    let (pdf_bytes, total_pages) = match load_res {
        Ok(Ok(pair)) => pair,
        Ok(Err(err)) => {
            let _ = tx.send(ConversionEvent::Failed {
                job_id: job.id,
                error: format!("{err:#}"),
            });
            return;
        }
        Err(join_err) => {
            let _ = tx.send(ConversionEvent::Failed {
                job_id: job.id,
                error: format!("Erro na thread de PDF: {join_err}"),
            });
            return;
        }
    };

    let media = MediaInfo::default();
    let dummy_path = Path::new("page.png");
    let primary_backend = if job.preset.video_codec == VideoCodec::Gif {
        build_gif_two_pass_args(
            dummy_path,
            dummy_path,
            dummy_path,
            &job.preset,
            &media,
            gpu,
            config.prefer_gpu,
            config.preferred_gpu_vendor,
            false,
        )
        .0
    } else {
        build_ffmpeg_args(
            dummy_path,
            dummy_path,
            &job.preset,
            &media,
            gpu,
            config.prefer_gpu,
            config.preferred_gpu_vendor,
            false,
        )
        .0
    };

    let _ = tx.send(ConversionEvent::Started {
        job_id: job.id,
        backend: primary_backend.clone(),
        duration_secs: 0.0,
    });

    let mut outputs: Vec<PathBuf> = Vec::with_capacity(total_pages);
    let mut final_backend = primary_backend.clone();
    let (noop_tx, _noop_rx) = mpsc::unbounded_channel();

    for page_idx in 0..total_pages {
        if cancel_flag.load(Ordering::Relaxed) {
            for p in &outputs {
                let _ = std::fs::remove_file(p);
            }
            let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
            return;
        }

        let page_output = resolve_page_output_path(
            &job.input,
            &job.preset,
            page_idx + 1,
            total_pages,
            config.overwrite_existing,
        );
        if let Some(parent) = page_output.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let tmp_png = unique_temp_path("xconv_pdf", job.id, "png");
        let _tmp_guard = TempFileGuard(tmp_png.clone());

        let bytes_clone = Arc::clone(&pdf_bytes);
        let inp_clone = job.input.clone();
        let tmp_clone = tmp_png.clone();
        let decode_res = tokio::task::spawn_blocking(move || -> Result<()> {
            let img = decode_pdf_page_from_bytes(bytes_clone, page_idx, &inp_clone)?;
            img.save_with_format(&tmp_clone, image::ImageFormat::Png)
                .with_context(|| "Falha ao preparar PNG temporario para conversao".to_string())?;
            Ok(())
        })
        .await;

        match decode_res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                for p in &outputs {
                    let _ = std::fs::remove_file(p);
                }
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("Pagina {}/{}: {err:#}", page_idx + 1, total_pages),
                });
                return;
            }
            Err(join_err) => {
                for p in &outputs {
                    let _ = std::fs::remove_file(p);
                }
                let _ = tx.send(ConversionEvent::Failed {
                    job_id: job.id,
                    error: format!("Erro na thread de decodificacao do PDF: {join_err}"),
                });
                return;
            }
        }

        if job.preset.video_codec == VideoCodec::Gif {
            let palette_path = unique_temp_palette_path(job.id);
            let _palette_guard = TempFileGuard(palette_path.clone());
            let (p_backend, pass1_args, pass2_args) = build_gif_two_pass_args(
                &tmp_png,
                &palette_path,
                &page_output,
                &job.preset,
                &media,
                gpu,
                config.prefer_gpu,
                config.preferred_gpu_vendor,
                false,
            );
            match run_gif_two_pass(
                job.id,
                ffmpeg_path,
                &pass1_args,
                &pass2_args,
                0.0,
                &noop_tx,
                Arc::clone(&cancel_flag),
            )
            .await
            {
                Ok(()) => {}
                Err(RunError::Cancelled) => {
                    let _ = std::fs::remove_file(&page_output);
                    for p in &outputs {
                        let _ = std::fs::remove_file(p);
                    }
                    let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
                    return;
                }
                Err(RunError::Failed(first_err)) => {
                    let _ = std::fs::remove_file(&page_output);
                    let _ = std::fs::remove_file(&palette_path);
                    let (cpu_backend_raw, cpu_p1, cpu_p2) = build_gif_two_pass_args(
                        &tmp_png,
                        &palette_path,
                        &page_output,
                        &job.preset,
                        &media,
                        gpu,
                        false,
                        PreferredGpuVendor::Auto,
                        true,
                    );
                    if matches!(p_backend, ConversionBackend::Gpu { .. }) {
                        if let ConversionBackend::Cpu { encoder } = cpu_backend_raw {
                            final_backend = ConversionBackend::CpuFallback {
                                encoder,
                                gpu_error: first_err.clone(),
                            };
                        }
                    }
                    match run_gif_two_pass(
                        job.id,
                        ffmpeg_path,
                        &cpu_p1,
                        &cpu_p2,
                        0.0,
                        &noop_tx,
                        Arc::clone(&cancel_flag),
                    )
                    .await
                    {
                        Ok(()) => {}
                        Err(RunError::Cancelled) => {
                            let _ = std::fs::remove_file(&page_output);
                            for p in &outputs {
                                let _ = std::fs::remove_file(p);
                            }
                            let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
                            return;
                        }
                        Err(RunError::Failed(cpu_err)) => {
                            let _ = std::fs::remove_file(&page_output);
                            for p in &outputs {
                                let _ = std::fs::remove_file(p);
                            }
                            let _ = tx.send(ConversionEvent::Failed {
                                job_id: job.id,
                                error: format!(
                                    "Pagina {}/{}: {first_err}\n{cpu_err}",
                                    page_idx + 1,
                                    total_pages
                                ),
                            });
                            return;
                        }
                    }
                }
            }
        } else {
            let (p_backend, primary_args) = build_ffmpeg_args(
                &tmp_png,
                &page_output,
                &job.preset,
                &media,
                gpu,
                config.prefer_gpu,
                config.preferred_gpu_vendor,
                false,
            );
            match run_ffmpeg_with_progress(
                job.id,
                ffmpeg_path,
                &primary_args,
                0.0,
                &noop_tx,
                Arc::clone(&cancel_flag),
                0.0,
                100.0,
            )
            .await
            {
                Ok(()) => {}
                Err(RunError::Cancelled) => {
                    let _ = std::fs::remove_file(&page_output);
                    for p in &outputs {
                        let _ = std::fs::remove_file(p);
                    }
                    let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
                    return;
                }
                Err(RunError::Failed(err)) => {
                    let _ = std::fs::remove_file(&page_output);
                    let can_fallback = matches!(
                        p_backend,
                        ConversionBackend::Gpu { .. } | ConversionBackend::Remux
                    );
                    if can_fallback && !cancel_flag.load(Ordering::Relaxed) {
                        let (cpu_backend_raw, cpu_args) = build_ffmpeg_args(
                            &tmp_png,
                            &page_output,
                            &job.preset,
                            &media,
                            gpu,
                            false,
                            PreferredGpuVendor::Auto,
                            true,
                        );
                        if let ConversionBackend::Cpu { encoder } = cpu_backend_raw {
                            final_backend = ConversionBackend::CpuFallback {
                                encoder,
                                gpu_error: err.clone(),
                            };
                        }
                        if let Err(e2) = run_ffmpeg_with_progress(
                            job.id,
                            ffmpeg_path,
                            &cpu_args,
                            0.0,
                            &noop_tx,
                            Arc::clone(&cancel_flag),
                            0.0,
                            100.0,
                        )
                        .await
                        {
                            let _ = std::fs::remove_file(&page_output);
                            for p in &outputs {
                                let _ = std::fs::remove_file(p);
                            }
                            match e2 {
                                RunError::Cancelled => {
                                    let _ = tx.send(ConversionEvent::Cancelled { job_id: job.id });
                                }
                                RunError::Failed(cpu_err) => {
                                    let _ = tx.send(ConversionEvent::Failed {
                                        job_id: job.id,
                                        error: format!(
                                            "Pagina {}/{}: {err}\n{cpu_err}",
                                            page_idx + 1,
                                            total_pages
                                        ),
                                    });
                                }
                            }
                            return;
                        }
                    } else {
                        for p in &outputs {
                            let _ = std::fs::remove_file(p);
                        }
                        let _ = tx.send(ConversionEvent::Failed {
                            job_id: job.id,
                            error: format!("Pagina {}/{}: {err}", page_idx + 1, total_pages),
                        });
                        return;
                    }
                }
            }
        }

        outputs.push(page_output);
        let pct = ((page_idx + 1) as f32 / total_pages as f32) * 100.0;
        let _ = tx.send(ConversionEvent::Progress {
            job_id: job.id,
            metrics: ProgressMetrics {
                percent: pct,
                ..Default::default()
            },
        });
    }

    if outputs.is_empty() {
        let _ = tx.send(ConversionEvent::Failed {
            job_id: job.id,
            error: "PDF nao gerou nenhuma pagina.".into(),
        });
        return;
    }

    let output_size: u64 = outputs
        .iter()
        .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
        .sum();
    let primary = outputs[0].clone();
    let extra_outputs = outputs[1..].to_vec();
    let _ = apply_post_action(&job.input, job.preset.post_action);
    let _ = tx.send(ConversionEvent::Completed {
        job_id: job.id,
        result: ConversionResult {
            input: job.input,
            output: primary,
            extra_outputs,
            backend: final_backend,
            elapsed_secs: started_at.elapsed().as_secs_f64(),
            input_size_bytes: input_size,
            output_size_bytes: output_size,
        },
    });
}

pub fn apply_post_action(input: &Path, action: PostConversionAction) -> Result<()> {
    match action {
        PostConversionAction::None => Ok(()),
        PostConversionAction::MoveToTrash => {
            #[cfg(not(target_os = "android"))]
            {
                trash::delete(input)
                    .with_context(|| format!("Falha ao mover para lixeira: {}", input.display()))
            }
            #[cfg(target_os = "android")]
            {
                std::fs::remove_file(input)
                    .with_context(|| format!("Falha ao remover arquivo temporario: {}", input.display()))
            }
        }
        PostConversionAction::DeleteInput => {
            std::fs::remove_file(input).with_context(|| format!("Falha ao excluir: {}", input.display()))
        }
    }
}

enum RunError {
    Cancelled,
    Failed(String),
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn unique_temp_path(prefix: &str, job_id: usize, ext: &str) -> PathBuf {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "{prefix}_{}_{}_{}.{ext}",
        std::process::id(),
        job_id,
        ts
    ))
}

fn unique_temp_palette_path(job_id: usize) -> PathBuf {
    unique_temp_path("xconv_pal", job_id, "png")
}

async fn decode_ffmpeg_image_to_png(ffmpeg_path: &Path, input: &Path, out_png: &Path) -> Result<()> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args(["-y", "-loglevel", "error", "-i"])
        .arg(input)
        .args(["-frames:v", "1"])
        .arg(out_png)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .await
        .with_context(|| format!("Falha ao executar FFmpeg para decodificar {}", input.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!(
            "FFmpeg nao conseguiu decodificar {}: {}",
            input.display(),
            stderr.trim()
        ));
    }
    Ok(())
}

async fn run_gif_two_pass(
    job_id: usize,
    ffmpeg_path: &Path,
    pass1_args: &[String],
    pass2_args: &[String],
    total_duration_secs: f64,
    tx: &mpsc::UnboundedSender<ConversionEvent>,
    cancel_flag: Arc<AtomicBool>,
) -> std::result::Result<(), RunError> {
    run_ffmpeg_with_progress(
        job_id,
        ffmpeg_path,
        pass1_args,
        total_duration_secs,
        tx,
        Arc::clone(&cancel_flag),
        5.0,
        25.0,
    )
    .await?;

    let _ = tx.send(ConversionEvent::Progress {
        job_id,
        metrics: ProgressMetrics {
            percent: 25.0,
            total_duration_secs,
            ..Default::default()
        },
    });

    run_ffmpeg_with_progress(
        job_id,
        ffmpeg_path,
        pass2_args,
        total_duration_secs,
        tx,
        cancel_flag,
        25.0,
        100.0,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_ffmpeg_with_progress(
    job_id: usize,
    ffmpeg_path: &Path,
    args: &[String],
    total_duration_secs: f64,
    tx: &mpsc::UnboundedSender<ConversionEvent>,
    cancel_flag: Arc<AtomicBool>,
    progress_start: f32,
    progress_end: f32,
) -> std::result::Result<(), RunError> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| RunError::Failed(format!("Erro ao iniciar FFmpeg: {e}")))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| RunError::Failed("Falha ao capturar stdout do FFmpeg".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| RunError::Failed("Falha ao capturar stderr do FFmpeg".into()))?;

    // Drain stderr concurrently so its OS pipe buffer can NEVER fill and deadlock FFmpeg
    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        let mut reader = BufReader::new(stderr);
        let _ = reader.read_to_string(&mut buf).await;
        buf
    });

    // Read structured `-progress pipe:1` key=value blocks asynchronously
    let tx_prog = tx.clone();
    let stdout_task = tokio::spawn(async move {
        let mut reader = BufReader::new(stdout).lines();
        let mut current = ProgressMetrics {
            total_duration_secs,
            ..Default::default()
        };

        while let Ok(Some(line)) = reader.next_line().await {
            if let Some((key, val)) = line.split_once('=') {
                let val = val.trim();
                match key.trim() {
                    "fps" => {
                        if let Ok(fps) = val.parse::<f32>() {
                            current.fps = fps;
                        }
                    }
                    "out_time_us" | "out_time_ms" => {
                        if let Ok(us) = val.parse::<i64>() {
                            if us >= 0 {
                                current.out_time_secs = us as f64 / 1_000_000.0;
                            }
                        }
                    }
                    "total_size" => {
                        if let Ok(bytes) = val.parse::<u64>() {
                            current.output_size_bytes = bytes;
                        }
                    }
                    "speed" => {
                        let cleaned = val.trim_end_matches('x');
                        if let Ok(sp) = cleaned.parse::<f32>() {
                            current.speed_x = sp;
                        }
                    }
                    "progress" => {
                        let span = (progress_end - progress_start).max(0.0);
                        if total_duration_secs > 0.0 {
                            let raw_pct = ((current.out_time_secs / total_duration_secs) * 100.0)
                                .clamp(0.0, 100.0) as f32;
                            let mapped = progress_start + (raw_pct / 100.0) * span;
                            let max_cap = if val == "end" {
                                progress_end
                            } else {
                                (progress_end - 0.5).max(progress_start)
                            };
                            current.percent = mapped.clamp(progress_start, max_cap);

                            let remaining = (total_duration_secs - current.out_time_secs).max(0.0);
                            if current.speed_x > 0.01 {
                                current.eta_secs = Some(remaining / current.speed_x as f64);
                            }
                        } else if val == "end" {
                            current.percent = progress_end;
                        }

                        let _ = tx_prog.send(ConversionEvent::Progress {
                            job_id,
                            metrics: current.clone(),
                        });
                    }
                    _ => {}
                }
            }
        }
    });

    // Wait for child completion OR cancellation signal
    let status = loop {
        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill().await;
            let _ = child.wait().await;
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            return Err(RunError::Cancelled);
        }

        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => tokio::time::sleep(std::time::Duration::from_millis(60)).await,
            Err(e) => {
                let _ = child.kill().await;
                return Err(RunError::Failed(format!("Erro aguardando FFmpeg: {e}")));
            }
        }
    };

    let _ = stdout_task.await;
    let stderr_text = stderr_task.await.unwrap_or_default();

    if status.success() {
        Ok(())
    } else {
        let trimmed = stderr_text.trim();
        let msg = if trimmed.is_empty() {
            format!("FFmpeg encerrou com codigo {:?}", status.code())
        } else {
            trimmed
                .lines()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n")
        };
        Err(RunError::Failed(msg))
    }
}

pub fn can_smart_remux(input: &Path, preset: &Preset, media: &MediaInfo) -> bool {
    if !preset.allow_remux {
        return false;
    }
    if preset.category == "Image" {
        return false;
    }
    // Never remux if resizing, rotating, changing FPS, stripping audio, targeting compression/low quality, or capping output size
    if preset.max_height.is_some()
        || preset.max_width.is_some()
        || preset.scale_percent != 100
        || preset.rotation != Rotation::None
        || preset.target_fps.is_some()
        || !preset.audio_enabled
        || preset.quality_percent < 70
        || preset.max_size_mb.is_some()
    {
        return false;
    }

    let input_ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let out_ext = preset.output_extension.to_ascii_lowercase();

    // Only smart-remux when changing container (if user converts mp4 -> mp4, they want re-encode)
    if input_ext == out_ext {
        return false;
    }

    let Some(ref v) = media.video else {
        return false;
    };
    let vcodec = v.codec_name.to_ascii_lowercase();
    let pix_fmt = v
        .pix_fmt
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let acodec = media
        .audio
        .as_ref()
        .map(|a| a.codec_name.to_ascii_lowercase());

    // Strict H.264 compatibility check:
    // If preset targets H.264, ONLY allow remux when input is ALREADY 8-bit H.264 (yuv420p/nv12).
    // HEVC (H.265), AV1, VP9, 10-bit streams, etc. will ALWAYS be transcoded to universal H.264!
    let v_ok = match preset.video_codec {
        VideoCodec::H264 => {
            let is_8bit_420 = pix_fmt.is_empty()
                || matches!(pix_fmt.as_str(), "yuv420p" | "yuvj420p" | "nv12");
            vcodec == "h264" && is_8bit_420
        }
        VideoCodec::Hevc => matches!(vcodec.as_str(), "hevc" | "h265"),
        VideoCodec::Av1 => vcodec == "av1",
        VideoCodec::Vp9 => vcodec == "vp9",
        VideoCodec::Theora | VideoCodec::Gif | VideoCodec::None => false,
    };

    if !v_ok {
        return false;
    }

    match out_ext.as_str() {
        "mp4" | "mov" => matches!(acodec.as_deref(), None | Some("aac" | "mp3")),
        "mkv" => true,
        _ => false,
    }
}

fn build_gif_scale_expr(preset: &Preset, max_dim: u32, flags: &str) -> String {
    if let Some(max_h) = preset.max_height {
        format!("scale=-2:'min({max_h},ih)':flags={flags}")
    } else if preset.scale_percent > 0 && preset.scale_percent < 100 {
        let pct = preset.scale_percent;
        format!("scale=trunc(iw*{pct}/100/2)*2:trunc(ih*{pct}/100/2)*2:flags={flags}")
    } else {
        format!(
            "scale='min({max_dim},iw)':'min({max_dim},ih)':force_original_aspect_ratio=decrease:flags={flags}"
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_gif_two_pass_args(
    input: &Path,
    palette_path: &Path,
    output: &Path,
    preset: &Preset,
    media: &MediaInfo,
    gpu: &GpuCapabilities,
    prefer_gpu: bool,
    preferred_gpu: PreferredGpuVendor,
    force_cpu: bool,
) -> (ConversionBackend, Vec<String>, Vec<String>) {
    let input_ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let is_static_or_gif_image = matches!(
        input_ext.as_str(),
        "gif"
            | "png"
            | "jpg"
            | "jpeg"
            | "jfif"
            | "webp"
            | "bmp"
            | "ico"
            | "tif"
            | "tiff"
            | "tga"
            | "exr"
            | "dds"
            | "psd"
            | "avif"
            | "heic"
    );
    let hw_dec = if !force_cpu && prefer_gpu && !is_static_or_gif_image {
        gpu.best_hwaccel_for_decode(preferred_gpu)
    } else {
        None
    };

    let mut fps = preset.target_fps.unwrap_or(15).clamp(2, 30);
    let mut max_dim = preset.max_width.unwrap_or(720);
    let (mut max_colors, bayer_scale) = if preset.quality_percent >= 70 {
        (256u16, 3u8)
    } else if preset.quality_percent >= 45 {
        (128u16, 4u8)
    } else if preset.quality_percent >= 25 {
        (96u16, 5u8)
    } else {
        (64u16, 5u8)
    };

    if let Some(mb) = preset.max_size_mb.filter(|v| v.is_finite() && *v > 0.0) {
        if media.duration_secs > 0.1 {
            let bytes_per_sec = (mb as f64 * 1_048_576.0) / media.duration_secs;
            if bytes_per_sec < 120_000.0 {
                fps = fps.min(8);
                max_dim = max_dim.min(320);
                max_colors = max_colors.min(64);
            } else if bytes_per_sec < 280_000.0 {
                fps = fps.min(10);
                max_dim = max_dim.min(480);
                max_colors = max_colors.min(96);
            } else if bytes_per_sec < 550_000.0 {
                fps = fps.min(12);
                max_dim = max_dim.min(600);
                max_colors = max_colors.min(128);
            }
        }
    }

    let palette_fps = if media.duration_secs > 10.0 {
        fps.clamp(2, 5)
    } else {
        fps
    };
    let stats_mode = if force_cpu { "full" } else { "diff" };
    let rot_prefix = match preset.rotation {
        Rotation::None => String::new(),
        Rotation::Deg90 => "transpose=1,".into(),
        Rotation::Deg180 => "transpose=2,transpose=2,".into(),
        Rotation::Deg270 => "transpose=2,".into(),
    };

    let push_hwaccel = |args: &mut Vec<String>| {
        if let Some(ref hw) = hw_dec {
            args.extend(["-hwaccel".into(), hw.hwaccel.into()]);
            if hw.hwaccel == "vaapi" {
                if let Some(ref dev) = hw.device_path {
                    args.extend(["-hwaccel_device".into(), dev.clone()]);
                }
            }
        }
    };

    let scale_p1 = build_gif_scale_expr(preset, max_dim, "bilinear");
    let scale_p2 = build_gif_scale_expr(preset, max_dim, "lanczos");

    let mut pass1_args = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-loglevel".into(),
        "error".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
    ];
    push_hwaccel(&mut pass1_args);
    pass1_args.extend([
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-map".into(),
        "0:v:0".into(),
        "-vf".into(),
        format!(
            "{rot_prefix}fps={palette_fps},{scale_p1},palettegen=max_colors={max_colors}:stats_mode={stats_mode}"
        ),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-frames:v".into(),
        "1".into(),
        "-update".into(),
        "1".into(),
        palette_path.to_string_lossy().into_owned(),
    ]);

    let mut pass2_args = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-loglevel".into(),
        "error".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
    ];
    push_hwaccel(&mut pass2_args);
    pass2_args.extend([
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-i".into(),
        palette_path.to_string_lossy().into_owned(),
        "-filter_complex".into(),
        format!(
            "[0:v:0]{rot_prefix}fps={fps},{scale_p2}[x];[x][1:v]paletteuse=dither=bayer:bayer_scale={bayer_scale}:diff_mode=rectangle[out]"
        ),
        "-map".into(),
        "[out]".into(),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-c:v".into(),
        "gif".into(),
        "-loop".into(),
        "0".into(),
        "-f".into(),
        "gif".into(),
        output.to_string_lossy().into_owned(),
    ]);

    let backend = match hw_dec {
        Some(hw) => ConversionBackend::Gpu {
            label: hw.label,
            encoder: "gif-palette".into(),
        },
        None => ConversionBackend::Cpu {
            encoder: "gif-palette".into(),
        },
    };

    (backend, pass1_args, pass2_args)
}

fn build_video_filters(
    preset: &Preset,
    needs_even_scale: bool,
    size_budget_video_kbps: Option<u32>,
) -> Vec<String> {
    let mut vf_parts: Vec<String> = Vec::new();

    match preset.rotation {
        Rotation::None => {}
        Rotation::Deg90 => vf_parts.push("transpose=1".into()),
        Rotation::Deg180 => vf_parts.push("transpose=2,transpose=2".into()),
        Rotation::Deg270 => vf_parts.push("transpose=2".into()),
    }

    let (auto_h, auto_fps) = match size_budget_video_kbps {
        Some(vk) if vk < 300 => (Some(360u32), Some(24u32)),
        Some(vk) if vk < 600 => (Some(480u32), Some(24u32)),
        Some(vk) if vk < 1300 => (Some(720u32), Some(30u32)),
        _ => (None, None),
    };

    let eff_fps = match (preset.target_fps, auto_fps) {
        (Some(u), Some(a)) => Some(u.min(a)),
        (Some(u), None) => Some(u),
        (None, Some(a)) => Some(a),
        (None, None) => None,
    };
    if let Some(fps) = eff_fps {
        vf_parts.push(format!("fps={fps}"));
    }

    if let Some(max_h) = preset.max_height {
        let cap_h = auto_h.map(|a| max_h.min(a)).unwrap_or(max_h);
        vf_parts.push(format!("scale=-2:'min({cap_h},ih)':flags=lanczos"));
    } else if let Some(max_w) = preset.max_width {
        vf_parts.push(format!("scale='min({max_w},iw)':-2:flags=lanczos"));
    } else if preset.scale_percent > 0 && preset.scale_percent < 100 {
        let pct = preset.scale_percent;
        vf_parts.push(format!(
            "scale=trunc(iw*{pct}/100/2)*2:trunc(ih*{pct}/100/2)*2:flags=lanczos"
        ));
    } else if let Some(cap_h) = auto_h {
        vf_parts.push(format!("scale=-2:'min({cap_h},ih)':flags=lanczos"));
    } else if needs_even_scale {
        vf_parts.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
    }

    vf_parts
}

#[allow(clippy::too_many_arguments)]
pub fn build_ffmpeg_args(
    input: &Path,
    output: &Path,
    preset: &Preset,
    media: &MediaInfo,
    gpu: &GpuCapabilities,
    prefer_gpu: bool,
    preferred_gpu: PreferredGpuVendor,
    force_cpu: bool,
) -> (ConversionBackend, Vec<String>) {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-loglevel".into(),
        "error".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
    ];

    // 0. FFmpeg Image fallback path (e.g. AVIF output or HEIC/AVIF input)
    if preset.category == "Image" {
        args.push("-i".into());
        args.push(input.to_string_lossy().into_owned());
        let vf = build_video_filters(preset, false, None);
        if !vf.is_empty() {
            args.extend(["-vf".into(), vf.join(",")]);
        }
        args.extend(["-frames:v".into(), "1".into()]);
        match preset.output_format {
            OutputFormat::Avif => {
                let crf = preset.cpu_crf().clamp(18, 48);
                args.extend([
                    "-c:v".into(),
                    "libaom-av1".into(),
                    "-still-picture".into(),
                    "1".into(),
                    "-crf".into(),
                    crf.to_string(),
                ]);
            }
            OutputFormat::Webp => {
                args.extend([
                    "-c:v".into(),
                    "libwebp".into(),
                    "-q:v".into(),
                    preset.quality_percent.clamp(1, 100).to_string(),
                ]);
            }
            OutputFormat::Jpg => {
                let qscale = (31.0 - (preset.quality_percent.clamp(1, 100) as f32 / 100.0) * 29.0)
                    .round()
                    .clamp(2.0, 31.0) as u8;
                args.extend(["-q:v".into(), qscale.to_string()]);
            }
            _ => {}
        }
        args.push(output.to_string_lossy().into_owned());
        return (
            ConversionBackend::Cpu {
                encoder: "ffmpeg-image".into(),
            },
            args,
        );
    }

    // 1. Smart Remux path (1-second lossless container switch when strictly compatible)
    if !force_cpu && can_smart_remux(input, preset, media) {
        args.push("-i".into());
        args.push(input.to_string_lossy().into_owned());
        args.extend(["-map".into(), "0:v:0".into(), "-map".into(), "0:a?".into()]);
        args.extend(["-c".into(), "copy".into()]);
        if matches!(
            preset.output_extension.to_ascii_lowercase().as_str(),
            "mp4" | "mov"
        ) {
            args.extend(["-movflags".into(), "+faststart".into()]);
        }
        args.push(output.to_string_lossy().into_owned());
        return (ConversionBackend::Remux, args);
    }

    // Choose hardware encoder if available and enabled
    let hw_enc = if prefer_gpu && !force_cpu && preset.video_codec != VideoCodec::None {
        gpu.best_encoder_for(preset.video_codec, preferred_gpu)
    } else {
        None
    };

    let is_vaapi = hw_enc
        .map(|e| e.ffmpeg_name.ends_with("_vaapi"))
        .unwrap_or(false);

    if is_vaapi {
        let dev = hw_enc
            .and_then(|e| e.device_path.as_deref())
            .unwrap_or("/dev/dri/renderD128");
        args.extend(["-vaapi_device".into(), dev.into()]);
    }

    args.push("-i".into());
    args.push(input.to_string_lossy().into_owned());

    // 2. Video encoding stage
    let backend = match preset.video_codec {
        VideoCodec::None => {
            args.push("-vn".into());
            ConversionBackend::Cpu {
                encoder: "audio-only".into(),
            }
        }
        VideoCodec::Gif => {
            let fps = preset.target_fps.unwrap_or(15).clamp(2, 30);
            let max_dim = preset.max_width.unwrap_or(720);
            let scale_expr = build_gif_scale_expr(preset, max_dim, "lanczos");
            let max_colors = if preset.quality_percent <= 45 { 96 } else { 256 };
            let rot_prefix = match preset.rotation {
                Rotation::None => String::new(),
                Rotation::Deg90 => "transpose=1,".into(),
                Rotation::Deg180 => "transpose=2,transpose=2,".into(),
                Rotation::Deg270 => "transpose=2,".into(),
            };
            let vf = format!(
                "{rot_prefix}fps={fps},{scale_expr},split[s0][s1];[s0]palettegen=max_colors={max_colors}:stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3"
            );
            args.extend([
                "-map".into(),
                "0:v:0".into(),
                "-vf".into(),
                vf,
                "-sn".into(),
                "-dn".into(),
                "-c:v".into(),
                "gif".into(),
                "-loop".into(),
                "0".into(),
                "-f".into(),
                "gif".into(),
            ]);
            ConversionBackend::Cpu {
                encoder: "gif-palette".into(),
            }
        }
        codec => {
            let needs_even_scale = media
                .video
                .as_ref()
                .and_then(|v| Some((v.width?, v.height?)))
                .map(|(w, h)| w % 2 != 0 || h % 2 != 0)
                .unwrap_or(false);

            let cq = preset.nvenc_cq();
            let crf = preset.cpu_crf();
            let is_compressed_tier = preset.quality_percent <= 55;
            let size_budget = compute_target_bitrates_kbps(
                preset.max_size_mb,
                media.duration_secs,
                preset.audio_enabled,
                preset.audio_codec,
                preset.audio_bitrate_kbps,
            );
            let base_vf = build_video_filters(
                preset,
                needs_even_scale,
                size_budget.map(|(vk, _)| vk),
            );

            if let Some(hw) = hw_enc {
                let mut vf_parts = base_vf;
                if is_vaapi {
                    vf_parts.push("format=nv12,hwupload".into());
                }
                if !vf_parts.is_empty() {
                    args.extend(["-vf".into(), vf_parts.join(",")]);
                }

                args.extend(["-c:v".into(), hw.ffmpeg_name.clone()]);

                match hw.vendor {
                    GpuVendor::Nvidia => {
                        args.extend([
                            "-preset".into(),
                            preset.encoding_speed.nvenc_preset().into(),
                            "-rc".into(),
                            "vbr".into(),
                        ]);
                        if let Some((vk, _)) = size_budget {
                            args.extend([
                                "-b:v".into(),
                                format!("{vk}k"),
                                "-maxrate".into(),
                                format!("{vk}k"),
                                "-bufsize".into(),
                                format!("{}k", vk.max(120)),
                                "-pix_fmt".into(),
                                "yuv420p".into(),
                            ]);
                        } else {
                            args.extend([
                                "-cq".into(),
                                cq.to_string(),
                                "-b:v".into(),
                                "0".into(),
                                "-pix_fmt".into(),
                                "yuv420p".into(),
                            ]);
                            if is_compressed_tier {
                                // Force true low-bitrate compression on NVENC (disable spatial AQ inflation & set qmin)
                                let qmin = cq.saturating_sub(4);
                                args.extend(["-qmin".into(), qmin.to_string()]);
                            } else {
                                args.extend(["-spatial-aq".into(), "1".into()]);
                            }
                        }
                        if codec == VideoCodec::H264 {
                            args.extend(["-profile:v".into(), "high".into()]);
                        }
                    }
                    GpuVendor::Amd => {
                        if is_vaapi {
                            if let Some((vk, _)) = size_budget {
                                args.extend([
                                    "-rc_mode".into(),
                                    "VBR".into(),
                                    "-b:v".into(),
                                    format!("{vk}k"),
                                    "-maxrate".into(),
                                    format!("{vk}k"),
                                    "-bufsize".into(),
                                    format!("{}k", vk.max(120)),
                                ]);
                            } else {
                                args.extend(["-qp".into(), cq.to_string()]);
                            }
                            if codec == VideoCodec::H264 {
                                args.extend(["-profile:v".into(), "high".into()]);
                            }
                        } else {
                            args.extend([
                                "-usage".into(),
                                "transcoding".into(),
                                "-quality".into(),
                                preset.encoding_speed.amf_quality().into(),
                            ]);
                            if let Some((vk, _)) = size_budget {
                                args.extend([
                                    "-rc".into(),
                                    "vbr_peak".into(),
                                    "-b:v".into(),
                                    format!("{vk}k"),
                                    "-maxrate".into(),
                                    format!("{vk}k"),
                                    "-bufsize".into(),
                                    format!("{}k", vk.max(120)),
                                    "-pix_fmt".into(),
                                    "nv12".into(),
                                ]);
                            } else {
                                args.extend([
                                    "-rc".into(),
                                    "cqp".into(),
                                    "-qp_i".into(),
                                    cq.to_string(),
                                    "-qp_p".into(),
                                    cq.to_string(),
                                    "-pix_fmt".into(),
                                    "nv12".into(),
                                ]);
                                if codec == VideoCodec::H264 {
                                    args.extend([
                                        "-qp_b".into(),
                                        cq.saturating_add(2).min(51).to_string(),
                                    ]);
                                }
                            }
                            if codec == VideoCodec::H264 {
                                args.extend(["-profile:v".into(), "high".into()]);
                            }
                        }
                    }
                    GpuVendor::Intel => {
                        if is_vaapi {
                            if let Some((vk, _)) = size_budget {
                                args.extend([
                                    "-rc_mode".into(),
                                    "VBR".into(),
                                    "-b:v".into(),
                                    format!("{vk}k"),
                                    "-maxrate".into(),
                                    format!("{vk}k"),
                                    "-bufsize".into(),
                                    format!("{}k", vk.max(120)),
                                ]);
                            } else {
                                args.extend(["-qp".into(), cq.to_string()]);
                            }
                            if codec == VideoCodec::H264 {
                                args.extend(["-profile:v".into(), "high".into()]);
                            }
                        } else if let Some((vk, _)) = size_budget {
                            args.extend([
                                "-preset".into(),
                                preset.encoding_speed.qsv_preset().into(),
                                "-b:v".into(),
                                format!("{vk}k"),
                                "-maxrate".into(),
                                format!("{vk}k"),
                                "-bufsize".into(),
                                format!("{}k", vk.max(120)),
                                "-pix_fmt".into(),
                                "nv12".into(),
                            ]);
                            if codec == VideoCodec::H264 {
                                args.extend(["-profile:v".into(), "high".into()]);
                            }
                        } else if codec == VideoCodec::Vp9 {
                            args.extend([
                                "-preset".into(),
                                preset.encoding_speed.qsv_preset().into(),
                                "-global_quality".into(),
                                cq.saturating_add(4).min(51).to_string(),
                                "-pix_fmt".into(),
                                "nv12".into(),
                            ]);
                        } else {
                            args.extend([
                                "-preset".into(),
                                preset.encoding_speed.qsv_preset().into(),
                                "-global_quality".into(),
                                cq.to_string(),
                                "-pix_fmt".into(),
                                "nv12".into(),
                            ]);
                            if codec == VideoCodec::H264 {
                                args.extend(["-profile:v".into(), "high".into()]);
                            }
                        }
                    }
                    GpuVendor::MediaFoundation => {
                        if let Some((vk, _)) = size_budget {
                            args.extend([
                                "-rate_control".into(),
                                "u_vbr".into(),
                                "-b:v".into(),
                                format!("{vk}k"),
                                "-maxrate".into(),
                                format!("{vk}k"),
                                "-bufsize".into(),
                                format!("{}k", vk.max(120)),
                                "-pix_fmt".into(),
                                "nv12".into(),
                            ]);
                        } else {
                            args.extend([
                                "-rate_control".into(),
                                "quality".into(),
                                "-quality".into(),
                                preset.quality_percent.clamp(10, 100).to_string(),
                                "-pix_fmt".into(),
                                "nv12".into(),
                            ]);
                        }
                    }
                    GpuVendor::CpuOnly => {}
                }

                ConversionBackend::Gpu {
                    label: hw.badge.clone(),
                    encoder: hw.ffmpeg_name.clone(),
                }
            } else {
                // Pure CPU high-compatibility encoding
                if !base_vf.is_empty() {
                    args.extend(["-vf".into(), base_vf.join(",")]);
                }
                let (enc, mut extra) = match codec {
                    VideoCodec::H264 => (
                        "libx264",
                        vec![
                            "-preset".into(),
                            preset.encoding_speed.x264_preset().into(),
                            "-profile:v".into(),
                            "high".into(),
                            "-crf".into(),
                            crf.to_string(),
                            "-pix_fmt".into(),
                            "yuv420p".into(),
                        ],
                    ),
                    VideoCodec::Hevc => (
                        "libx265",
                        vec![
                            "-preset".into(),
                            preset.encoding_speed.x264_preset().into(),
                            "-crf".into(),
                            crf.saturating_add(3).min(51).to_string(),
                            "-pix_fmt".into(),
                            "yuv420p".into(),
                        ],
                    ),
                    VideoCodec::Av1 => (
                        "libsvtav1",
                        vec![
                            "-preset".into(),
                            "6".into(),
                            "-crf".into(),
                            crf.saturating_add(6).min(63).to_string(),
                            "-pix_fmt".into(),
                            "yuv420p".into(),
                        ],
                    ),
                    VideoCodec::Vp9 => (
                        "libvpx-vp9",
                        vec![
                            "-crf".into(),
                            crf.saturating_add(6).min(63).to_string(),
                            "-b:v".into(),
                            if let Some((vk, _)) = size_budget {
                                format!("{vk}k")
                            } else {
                                "0".into()
                            },
                            "-row-mt".into(),
                            "1".into(),
                            "-deadline".into(),
                            "good".into(),
                            "-cpu-used".into(),
                            "4".into(),
                        ],
                    ),
                    VideoCodec::Theora => {
                        let q = ((preset.quality_percent as f32 / 100.0) * 9.0 + 1.0)
                            .round()
                            .clamp(1.0, 10.0) as u8;
                        (
                            "libtheora",
                            vec!["-q:v".into(), q.to_string(), "-pix_fmt".into(), "yuv420p".into()],
                        )
                    }
                    _ => ("libx264", vec![]),
                };
                if let Some((vk, _)) = size_budget {
                    if !matches!(codec, VideoCodec::Theora) {
                        extra.extend([
                            "-maxrate".into(),
                            format!("{vk}k"),
                            "-bufsize".into(),
                            format!("{}k", vk.max(120)),
                        ]);
                    }
                }
                args.extend(["-c:v".into(), enc.into()]);
                args.extend(extra);
                ConversionBackend::Cpu {
                    encoder: enc.into(),
                }
            }
        }
    };

    // 3. Audio encoding stage
    let budgeted_audio_kbps = compute_target_bitrates_kbps(
        preset.max_size_mb,
        media.duration_secs,
        preset.audio_enabled,
        preset.audio_codec,
        preset.audio_bitrate_kbps,
    )
    .and_then(|(_, ak)| ak);
    let eff_audio_kbps = budgeted_audio_kbps.or(preset.audio_bitrate_kbps);

    if !preset.audio_enabled || preset.audio_codec == AudioCodec::None {
        args.push("-an".into());
    } else {
        match preset.audio_codec {
            AudioCodec::None => args.push("-an".into()),
            AudioCodec::Copy => args.extend(["-c:a".into(), "copy".into()]),
            AudioCodec::Aac => {
                let br = format!("{}k", eff_audio_kbps.unwrap_or(192));
                args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), br]);
            }
            AudioCodec::Mp3 => {
                let br = format!("{}k", eff_audio_kbps.unwrap_or(320));
                args.extend(["-c:a".into(), "libmp3lame".into(), "-b:a".into(), br]);
            }
            AudioCodec::Pcm => args.extend(["-c:a".into(), "pcm_s16le".into()]),
            AudioCodec::Flac => {
                args.extend(["-c:a".into(), "flac".into(), "-compression_level".into(), "5".into()]);
            }
            AudioCodec::Vorbis => {
                let br = format!("{}k", eff_audio_kbps.unwrap_or(192));
                args.extend(["-c:a".into(), "libvorbis".into(), "-b:a".into(), br]);
            }
            AudioCodec::Opus => {
                let br = format!("{}k", eff_audio_kbps.unwrap_or(128));
                args.extend(["-c:a".into(), "libopus".into(), "-b:a".into(), br]);
            }
        }
    }

    // Fast-start MP4/MOV moov atom for instant playback & web upload
    if matches!(
        preset.output_extension.to_ascii_lowercase().as_str(),
        "mp4" | "mov"
    ) {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    args.push(output.to_string_lossy().into_owned());
    (backend, args)
}

/// Computes constrained `(video_kbps, optional_capped_audio_kbps)` when a target `max_size_mb` is set.
pub fn compute_target_bitrates_kbps(
    max_size_mb: Option<f32>,
    duration_secs: f64,
    audio_enabled: bool,
    audio_codec: AudioCodec,
    requested_audio_kbps: Option<u32>,
) -> Option<(u32, Option<u32>)> {
    let mb = max_size_mb.filter(|v| v.is_finite() && *v > 0.0)?;
    let dur = if duration_secs > 0.1 {
        duration_secs
    } else {
        10.0
    };
    // 0.88 safety headroom accounts for MP4/MKV mux overhead & GOP keyframe spikes
    let total_kbps = ((mb as f64) * 1024.0 * 1024.0 * 8.0 * 0.88) / (dur * 1000.0);

    let has_lossy_audio = audio_enabled
        && !matches!(
            audio_codec,
            AudioCodec::None | AudioCodec::Copy | AudioCodec::Pcm | AudioCodec::Flac
        );
    let capped_audio_kbps = if has_lossy_audio {
        let req = requested_audio_kbps.unwrap_or(128) as f64;
        let max_audio = (total_kbps * 0.25).clamp(32.0, 192.0);
        Some(req.min(max_audio).round() as u32)
    } else {
        None
    };

    let audio_drain = capped_audio_kbps.unwrap_or(0) as f64;
    let video_kbps = (total_kbps - audio_drain).clamp(80.0, 100_000.0).round() as u32;
    Some((video_kbps, capped_audio_kbps))
}

/// Expands FileConverter-style `(p)(f)` template into a concrete path (without extension).
pub fn render_template_base(input: &Path, preset: &Preset) -> PathBuf {
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");

    let tpl = preset.filename_template.trim();
    if tpl.is_empty() || tpl == "(p)(f)" {
        let suffix = preset.output_suffix.as_deref().unwrap_or("");
        return parent.join(format!("{stem}{suffix}"));
    }

    let mut parent_with_sep = parent.to_string_lossy().to_string();
    if !parent_with_sep.is_empty()
        && !parent_with_sep.ends_with(std::path::MAIN_SEPARATOR)
        && !parent_with_sep.ends_with('/')
        && !parent_with_sep.ends_with('\\')
    {
        parent_with_sep.push(std::path::MAIN_SEPARATOR);
    }

    let rendered = tpl.replace("(p)", &parent_with_sep).replace("(f)", stem);
    PathBuf::from(rendered)
}

/// Computes a safe non-destructive output path based on `filename_template` and `overwrite`.
pub fn resolve_output_path(input: &Path, preset: &Preset, overwrite: bool) -> PathBuf {
    let base_no_ext = render_template_base(input, preset);
    let parent = base_no_ext.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_no_ext
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = preset.output_extension.trim_start_matches('.');

    resolve_unique_path(parent, stem, ext, input, overwrite)
}

/// Computes a safe output path for a specific page (`1..=total_pages`) of a multipage document.
/// Single-page documents keep the standard filename; multi-page documents append
/// ` - Pagina 01`, ` - Pagina 02`, ... (zero-padded to at least 2 digits, or more for >=100 pages).
pub fn resolve_page_output_path(
    input: &Path,
    preset: &Preset,
    page_1based: usize,
    total_pages: usize,
    overwrite: bool,
) -> PathBuf {
    if total_pages <= 1 {
        return resolve_output_path(input, preset, overwrite);
    }

    let base_no_ext = render_template_base(input, preset);
    let parent = base_no_ext.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_no_ext
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = preset.output_extension.trim_start_matches('.');

    let width = total_pages.to_string().len().max(2);
    let paged_stem = format!("{stem} - Pagina {page_1based:0width$}");
    resolve_unique_path(parent, &paged_stem, ext, input, overwrite)
}

fn resolve_unique_path(
    parent: &Path,
    stem: &str,
    ext: &str,
    input: &Path,
    overwrite: bool,
) -> PathBuf {
    let base_candidate = parent.join(format!("{stem}.{ext}"));
    if overwrite && base_candidate != input {
        return base_candidate;
    }
    if !base_candidate.exists() && base_candidate != input {
        return base_candidate;
    }

    for idx in 1..=999 {
        let candidate = parent.join(format!("{stem} ({idx}).{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}_converted.{ext}"))
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn validate_input_file(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(anyhow!("Arquivo nao encontrado: {}", path.display()));
    }
    if !path.is_file() {
        return Err(anyhow!("Caminho nao e um arquivo valido: {}", path.display()))
            .context("Esperado arquivo de midia");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_presets;
    use crate::gpu::HardwareEncoder;
    use crate::probe::StreamInfo;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn remux_allowed_for_mkv_to_mp4_h264_aac() {
        let preset = default_presets()
            .into_iter()
            .find(|p| p.id == "to-mp4")
            .unwrap();
        let media = MediaInfo {
            duration_secs: 10.0,
            format_name: "matroska".into(),
            size_bytes: 1024,
            video: Some(StreamInfo {
                codec_type: "video".into(),
                codec_name: "h264".into(),
                width: Some(1920),
                height: Some(1080),
                pix_fmt: Some("yuv420p".into()),
            }),
            audio: Some(StreamInfo {
                codec_type: "audio".into(),
                codec_name: "aac".into(),
                width: None,
                height: None,
                pix_fmt: None,
            }),
        };

        assert!(can_smart_remux(Path::new("clip.mkv"), &preset, &media));
        assert!(!can_smart_remux(Path::new("clip.mp4"), &preset, &media));
    }

    #[test]
    fn hevc_and_av1_never_remux_when_target_is_h264() {
        let preset = default_presets()
            .into_iter()
            .find(|p| p.id == "to-mp4")
            .unwrap();

        for (codec, pix) in [
            ("hevc", "yuv420p"),
            ("av1", "yuv420p"),
            ("h264", "yuv420p10le"),
        ] {
            let media = MediaInfo {
                duration_secs: 10.0,
                format_name: "matroska".into(),
                size_bytes: 1024,
                video: Some(StreamInfo {
                    codec_type: "video".into(),
                    codec_name: codec.into(),
                    width: Some(1920),
                    height: Some(1080),
                    pix_fmt: Some(pix.into()),
                }),
                audio: Some(StreamInfo {
                    codec_type: "audio".into(),
                    codec_name: "aac".into(),
                    width: None,
                    height: None,
                    pix_fmt: None,
                }),
            };
            assert!(
                !can_smart_remux(Path::new("clip.mkv"), &preset, &media),
                "Expected {codec}/{pix} to transcode to H.264 instead of remuxing"
            );
        }
    }

    #[test]
    fn mp4_low_quality_tiers_use_expected_folder_and_nvenc_cq_without_spatial_aq() {
        let all = default_presets();
        let alto = all.iter().find(|p| p.id == "to-mp4-low-high").unwrap();
        let medio = all.iter().find(|p| p.id == "to-mp4-low-medium").unwrap();
        let baixo = all.iter().find(|p| p.id == "to-mp4-low-light").unwrap();

        assert_eq!(alto.folder_path, vec!["To Mp4 (low quality)"]);
        assert_eq!(medio.folder_path, vec!["To Mp4 (low quality)"]);
        assert_eq!(baixo.folder_path, vec!["To Mp4 (low quality)"]);

        assert_eq!(alto.quality_percent, 18);
        assert_eq!(alto.nvenc_cq(), 44);
        assert_eq!(medio.quality_percent, 35);
        assert_eq!(medio.nvenc_cq(), 38);
        assert_eq!(baixo.quality_percent, 55);
        assert_eq!(baixo.nvenc_cq(), 31);

        let gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: Some("RTX 5060".into()),
            driver_version: Some("616.92".into()),
            primary_vendor: GpuVendor::Nvidia,
            detected_gpus: Vec::new(),
            encoders: vec![HardwareEncoder {
                codec: VideoCodec::H264,
                ffmpeg_name: "h264_nvenc".into(),
                vendor: GpuVendor::Nvidia,
                badge: "NVENC".into(),
                device_path: None,
            }],
        };

        for (preset, expected_cq) in [(alto, "44"), (medio, "38"), (baixo, "31")] {
            let (_, args) = build_ffmpeg_args(
                Path::new("in.mp4"),
                Path::new("out.mp4"),
                preset,
                &MediaInfo::default(),
                &gpu,
                true,
                PreferredGpuVendor::Auto,
                false,
            );
            assert!(args.contains(&expected_cq.to_string()));
            assert!(args.contains(&"-qmin".to_string()));
            assert!(!args.contains(&"-spatial-aq".to_string()));
        }
    }

    #[test]
    fn scale_720p_and_rotate_right_generate_expected_filters() {
        let scale_preset = default_presets()
            .into_iter()
            .find(|p| p.id == "scale-720p-mp4")
            .unwrap();
        let rot_preset = default_presets()
            .into_iter()
            .find(|p| p.id == "rotate-right-mp4")
            .unwrap();
        let gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: None,
            driver_version: None,
            primary_vendor: GpuVendor::CpuOnly,
            detected_gpus: Vec::new(),
            encoders: vec![],
        };

        let (_, s_args) = build_ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("in_720p.mp4"),
            &scale_preset,
            &MediaInfo::default(),
            &gpu,
            false,
            PreferredGpuVendor::Auto,
            true,
        );
        assert!(s_args.iter().any(|a| a.contains("min(720,ih)")));

        let (_, r_args) = build_ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("in_rotR.mp4"),
            &rot_preset,
            &MediaInfo::default(),
            &gpu,
            false,
            PreferredGpuVendor::Auto,
            true,
        );
        assert!(r_args.iter().any(|a| a.contains("transpose=1")));
    }

    #[test]
    fn multi_gpu_selection_and_vendor_flags_for_amd_intel_vaapi_and_mf() {
        let h264_preset = default_presets()
            .into_iter()
            .find(|p| p.id == "to-mp4")
            .unwrap();

        let multi_gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: Some("Multi-GPU".into()),
            driver_version: None,
            primary_vendor: GpuVendor::Nvidia,
            detected_gpus: Vec::new(),
            encoders: vec![
                HardwareEncoder {
                    codec: VideoCodec::H264,
                    ffmpeg_name: "h264_nvenc".into(),
                    vendor: GpuVendor::Nvidia,
                    badge: "NVENC".into(),
                    device_path: None,
                },
                HardwareEncoder {
                    codec: VideoCodec::H264,
                    ffmpeg_name: "h264_amf".into(),
                    vendor: GpuVendor::Amd,
                    badge: "AMD AMF".into(),
                    device_path: None,
                },
                HardwareEncoder {
                    codec: VideoCodec::H264,
                    ffmpeg_name: "h264_qsv".into(),
                    vendor: GpuVendor::Intel,
                    badge: "Intel QSV".into(),
                    device_path: None,
                },
            ],
        };

        // Auto prioritizes NVIDIA
        let (b_auto, _) = build_ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("out.mp4"),
            &h264_preset,
            &MediaInfo::default(),
            &multi_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(matches!(b_auto, ConversionBackend::Gpu { ref encoder, .. } if encoder == "h264_nvenc"));

        // Selecting AMD picks h264_amf with tuned AMF flags
        let (b_amd, amd_args) = build_ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("out.mp4"),
            &h264_preset,
            &MediaInfo::default(),
            &multi_gpu,
            true,
            PreferredGpuVendor::Amd,
            false,
        );
        assert!(matches!(b_amd, ConversionBackend::Gpu { ref encoder, .. } if encoder == "h264_amf"));
        assert!(amd_args.contains(&"-usage".to_string()));
        assert!(amd_args.contains(&"transcoding".to_string()));
        assert!(amd_args.contains(&"-qp_b".to_string()));
        assert!(amd_args.contains(&"nv12".to_string()));
        assert!(amd_args.contains(&"high".to_string()));

        // Selecting Intel picks h264_qsv with tuned QSV flags
        let (b_intel, intel_args) = build_ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("out.mp4"),
            &h264_preset,
            &MediaInfo::default(),
            &multi_gpu,
            true,
            PreferredGpuVendor::Intel,
            false,
        );
        assert!(matches!(b_intel, ConversionBackend::Gpu { ref encoder, .. } if encoder == "h264_qsv"));
        assert!(intel_args.contains(&"-global_quality".to_string()));
        assert!(intel_args.contains(&"medium".to_string()));
        assert!(intel_args.contains(&"nv12".to_string()));
        assert!(intel_args.contains(&"high".to_string()));

        // Linux VAAPI with custom render node
        let vaapi_gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: Some("AMD Radeon RX".into()),
            driver_version: None,
            primary_vendor: GpuVendor::Amd,
            detected_gpus: Vec::new(),
            encoders: vec![HardwareEncoder {
                codec: VideoCodec::H264,
                ffmpeg_name: "h264_vaapi".into(),
                vendor: GpuVendor::Amd,
                badge: "AMD VAAPI".into(),
                device_path: Some("/dev/dri/renderD129".into()),
            }],
        };
        let (_, vaapi_args) = build_ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("out.mp4"),
            &h264_preset,
            &MediaInfo::default(),
            &vaapi_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(vaapi_args.contains(&"/dev/dri/renderD129".to_string()));
        assert!(vaapi_args.iter().any(|a| a.contains("format=nv12,hwupload")));

        // Windows MediaFoundation fallback
        let mf_gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: Some("Generic WDDM GPU".into()),
            driver_version: None,
            primary_vendor: GpuVendor::MediaFoundation,
            detected_gpus: Vec::new(),
            encoders: vec![HardwareEncoder {
                codec: VideoCodec::H264,
                ffmpeg_name: "h264_mf".into(),
                vendor: GpuVendor::MediaFoundation,
                badge: "Win MF GPU".into(),
                device_path: None,
            }],
        };
        let (_, mf_args) = build_ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("out.mp4"),
            &h264_preset,
            &MediaInfo::default(),
            &mf_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(mf_args.contains(&"-rate_control".to_string()));
        assert!(mf_args.contains(&"quality".to_string()));
        assert!(mf_args.contains(&"nv12".to_string()));
    }

    #[test]
    fn template_expansion_handles_low_suffix_and_parent() {
        let presets = default_presets();
        let alto = presets.iter().find(|p| p.id == "to-mp4-low-high").unwrap();
        let medio = presets.iter().find(|p| p.id == "to-mp4-low-medium").unwrap();
        let baixo = presets.iter().find(|p| p.id == "to-mp4-low-light").unwrap();

        let input = Path::new("dir_test").join("clip.mp4");
        assert_eq!(
            resolve_output_path(&input, alto, false).file_name().unwrap().to_str().unwrap(),
            "clip_low_alto.mp4"
        );
        assert_eq!(
            resolve_output_path(&input, medio, false).file_name().unwrap().to_str().unwrap(),
            "clip_low_medio.mp4"
        );
        assert_eq!(
            resolve_output_path(&input, baixo, false).file_name().unwrap().to_str().unwrap(),
            "clip_low_baixo.mp4"
        );
    }

    #[test]
    fn max_size_mb_calculates_bitrate_budget_and_emits_vbv_caps() {
        let (vk, ak) = compute_target_bitrates_kbps(Some(2.0), 8.0, true, AudioCodec::Aac, Some(96))
            .expect("budget should be computed");
        assert_eq!(ak, Some(96));
        assert!((1650..=1800).contains(&vk), "unexpected video kbps: {vk}");

        // Tight limit on long video clamps audio below requested bitrate
        let (vk_long, ak_long) =
            compute_target_bitrates_kbps(Some(2.0), 60.0, true, AudioCodec::Aac, Some(128))
                .expect("budget should be computed");
        assert!(ak_long.unwrap() < 96, "audio should clamp for tight budget: {ak_long:?}");
        assert!(
            (150..=220).contains(&vk_long),
            "unexpected long video kbps: {vk_long}"
        );

        let mut preset = default_presets()
            .into_iter()
            .find(|p| p.id == "to-mp4-low-medium")
            .unwrap();
        preset.max_size_mb = Some(2.0);

        let media = MediaInfo {
            duration_secs: 8.0,
            format_name: "mp4".into(),
            size_bytes: 10_000_000,
            video: None,
            audio: None,
        };
        let nvenc_gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: Some("RTX 5060".into()),
            driver_version: None,
            primary_vendor: GpuVendor::Nvidia,
            detected_gpus: Vec::new(),
            encoders: vec![HardwareEncoder {
                codec: VideoCodec::H264,
                ffmpeg_name: "h264_nvenc".into(),
                vendor: GpuVendor::Nvidia,
                badge: "NVENC".into(),
                device_path: None,
            }],
        };

        let (_, nv_args) = build_ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            &preset,
            &media,
            &nvenc_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(nv_args.contains(&"-maxrate".to_string()));
        assert!(nv_args.contains(&"-bufsize".to_string()));
        assert!(nv_args.contains(&format!("{vk}k")));
        assert!(!nv_args.iter().any(|a| a.contains("fps=") || a.contains("min(")));

        // Tight 1.0 MB on 8s video (< 1300 kbps) triggers 720p30 auto-downscale
        preset.max_size_mb = Some(1.0);
        let (_, tight_args) = build_ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            &preset,
            &media,
            &nvenc_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(tight_args.iter().any(|a| a.contains("fps=30") && a.contains("min(720,ih)")));

        // Ultra-tight 2.0 MB on 60s video (< 300 kbps) triggers 360p24 auto-downscale
        preset.max_size_mb = Some(2.0);
        let long_media = MediaInfo {
            duration_secs: 60.0,
            format_name: "mp4".into(),
            size_bytes: 50_000_000,
            video: None,
            audio: None,
        };
        let (_, ultra_tight_args) = build_ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            &preset,
            &long_media,
            &nvenc_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(ultra_tight_args.iter().any(|a| a.contains("fps=24") && a.contains("min(360,ih)")));

        // Verify remux is disabled when max_size_mb is set
        let mut remux_preset = default_presets().into_iter().find(|p| p.id == "to-mp4").unwrap();
        remux_preset.max_size_mb = Some(2.0);
        assert!(!can_smart_remux(Path::new("in.mkv"), &remux_preset, &media));
    }

    #[test]
    fn native_rust_image_pipeline_converts_scales_and_rotates() {
        let tmp = std::env::temp_dir().join("xconversion_img_unit_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let src_png = tmp.join("sample.png");
        let img = ImageBuffer::from_pixel(400u32, 200u32, Rgba([20u8, 120, 220, 128]));
        img.save(&src_png).unwrap();

        // 1. PNG -> JPG
        let jpg_preset = default_presets().into_iter().find(|p| p.id == "to-jpg").unwrap();
        let jpg_out = tmp.join("sample.jpg");
        convert_image_native(&src_png, &jpg_out, &jpg_preset).unwrap();
        let jpg_dim = image::image_dimensions(&jpg_out).unwrap();
        assert_eq!(jpg_dim, (400, 200));

        // 2. PNG -> Scale 50% PNG
        let scale_preset = default_presets()
            .into_iter()
            .find(|p| p.id == "scale-50-png")
            .unwrap();
        let scale_out = tmp.join("sample_50p.png");
        convert_image_native(&src_png, &scale_out, &scale_preset).unwrap();
        assert_eq!(image::image_dimensions(&scale_out).unwrap(), (200, 100));

        // 3. PNG -> Rotate Right PNG (400x200 -> 200x400)
        let rot_preset = default_presets()
            .into_iter()
            .find(|p| p.id == "rotate-right-png")
            .unwrap();
        let rot_out = tmp.join("sample_rotR.png");
        convert_image_native(&src_png, &rot_out, &rot_preset).unwrap();
        assert_eq!(image::image_dimensions(&rot_out).unwrap(), (200, 400));

        // 4. PNG -> ICO
        let ico_preset = default_presets().into_iter().find(|p| p.id == "to-ico").unwrap();
        let ico_out = tmp.join("sample.ico");
        convert_image_native(&src_png, &ico_out, &ico_preset).unwrap();
        assert!(std::fs::metadata(&ico_out).unwrap().len() > 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gif_two_pass_uses_gpu_decode_and_constant_ram_pipeline() {
        let preset = default_presets()
            .into_iter()
            .find(|p| p.id == "to-gif")
            .unwrap();
        let media = MediaInfo {
            duration_secs: 30.0,
            format_name: "mp4".into(),
            size_bytes: 20_000_000,
            video: None,
            audio: None,
        };
        let nvenc_gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: Some("RTX 5060".into()),
            driver_version: None,
            primary_vendor: GpuVendor::Nvidia,
            detected_gpus: Vec::new(),
            encoders: vec![HardwareEncoder {
                codec: VideoCodec::H264,
                ffmpeg_name: "h264_nvenc".into(),
                vendor: GpuVendor::Nvidia,
                badge: "NVENC".into(),
                device_path: None,
            }],
        };

        let (backend, p1, p2) = build_gif_two_pass_args(
            Path::new("clip.mp4"),
            Path::new("pal.png"),
            Path::new("clip.gif"),
            &preset,
            &media,
            &nvenc_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );

        assert!(matches!(backend, ConversionBackend::Gpu { ref label, .. } if label == "NVDEC + GIF"));
        assert!(p1.windows(2).any(|w| w == ["-hwaccel", "cuda"]));
        assert!(p2.windows(2).any(|w| w == ["-hwaccel", "cuda"]));
        assert!(!p1.iter().any(|a| a == "-hwaccel_output_format"));
        assert!(!p2.iter().any(|a| a == "-hwaccel_output_format"));
        assert!(p1.iter().any(|a| a.contains("palettegen=max_colors=256:stats_mode=diff") && a.contains("fps=5")));
        assert!(p2.iter().any(|a| a.contains("paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle")));
        assert!(!p1.iter().any(|a| a.contains("split[s0][s1]")));
        assert!(!p2.iter().any(|a| a.contains("split[s0][s1]")));
        assert!(p2.windows(2).any(|w| w == ["-f", "gif"]));

        // AMD/Intel selection on Windows picks d3d11va, CPU fallback omits hwaccel and uses stats_mode=full
        let amd_gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: Some("Radeon RX 7800 XT".into()),
            driver_version: None,
            primary_vendor: GpuVendor::Amd,
            detected_gpus: Vec::new(),
            encoders: vec![HardwareEncoder {
                codec: VideoCodec::H264,
                ffmpeg_name: "h264_amf".into(),
                vendor: GpuVendor::Amd,
                badge: "AMD AMF".into(),
                device_path: None,
            }],
        };
        let (amd_backend, amd_p1, _) = build_gif_two_pass_args(
            Path::new("clip.mp4"),
            Path::new("pal.png"),
            Path::new("clip.gif"),
            &preset,
            &media,
            &amd_gpu,
            true,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(matches!(amd_backend, ConversionBackend::Gpu { .. }));
        #[cfg(not(target_os = "linux"))]
        assert!(amd_p1.windows(2).any(|w| w == ["-hwaccel", "d3d11va"]));

        let (cpu_backend, cpu_p1, _) = build_gif_two_pass_args(
            Path::new("clip.mp4"),
            Path::new("pal.png"),
            Path::new("clip.gif"),
            &preset,
            &media,
            &nvenc_gpu,
            true,
            PreferredGpuVendor::Auto,
            true,
        );
        assert!(matches!(cpu_backend, ConversionBackend::Cpu { .. }));
        assert!(!cpu_p1.iter().any(|a| a == "-hwaccel"));
        assert!(cpu_p1.iter().any(|a| a.contains("stats_mode=full")));
    }

    #[test]
    fn gif_scale_percent_and_max_size_mb_take_effect() {
        let gpu = GpuCapabilities {
            cache_version: 2,
            ffmpeg_signature: "test".into(),
            gpu_name: None,
            driver_version: None,
            primary_vendor: GpuVendor::CpuOnly,
            detected_gpus: Vec::new(),
            encoders: vec![],
        };
        let scale_75 = default_presets()
            .into_iter()
            .find(|p| p.id == "scale-75-gif")
            .unwrap();
        assert_eq!(scale_75.scale_percent, 75);
        assert_eq!(scale_75.max_width, None);

        let media = MediaInfo {
            duration_secs: 20.0,
            format_name: "mp4".into(),
            size_bytes: 10_000_000,
            video: None,
            audio: None,
        };
        let (_, _, p2) = build_gif_two_pass_args(
            Path::new("clip.mp4"),
            Path::new("pal.png"),
            Path::new("clip_75p.gif"),
            &scale_75,
            &media,
            &gpu,
            false,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(p2.iter().any(|a| a.contains("iw*75/100/2")));

        let mut capped = default_presets()
            .into_iter()
            .find(|p| p.id == "to-gif")
            .unwrap();
        capped.max_size_mb = Some(2.0);
        let (_, cap_p1, cap_p2) = build_gif_two_pass_args(
            Path::new("clip.mp4"),
            Path::new("pal.png"),
            Path::new("clip_cap.gif"),
            &capped,
            &media,
            &gpu,
            false,
            PreferredGpuVendor::Auto,
            false,
        );
        assert!(cap_p1.iter().any(|a| a.contains("max_colors=64")));
        assert!(cap_p2.iter().any(|a| a.contains("fps=8") && a.contains("min(320,iw)")));
    }

    #[test]
    fn resolve_page_output_path_formats_padding_and_avoids_overwrite() {
        let dir = std::env::temp_dir().join(format!("xconv_page_path_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let to_png = default_presets().into_iter().find(|p| p.id == "to-png").unwrap();
        let pdf = dir.join("apostila.pdf");

        // Single page -> plain filename
        assert_eq!(
            resolve_page_output_path(&pdf, &to_png, 1, 1, false),
            dir.join("apostila.png")
        );

        // < 100 pages -> 2-digit zero padding
        let p1 = resolve_page_output_path(&pdf, &to_png, 1, 12, false);
        assert_eq!(p1, dir.join("apostila - Pagina 01.png"));
        assert_eq!(
            resolve_page_output_path(&pdf, &to_png, 12, 12, false),
            dir.join("apostila - Pagina 12.png")
        );

        // >= 100 pages -> 3-digit zero padding
        assert_eq!(
            resolve_page_output_path(&pdf, &to_png, 5, 120, false),
            dir.join("apostila - Pagina 005.png")
        );

        // Non-overwrite collision appends " (1)"
        std::fs::write(&p1, b"existing").unwrap();
        assert_eq!(
            resolve_page_output_path(&pdf, &to_png, 1, 12, false),
            dir.join("apostila - Pagina 01 (1).png")
        );
        assert_eq!(
            resolve_page_output_path(&pdf, &to_png, 1, 12, true),
            p1
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
