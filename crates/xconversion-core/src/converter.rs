use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, Semaphore};

use crate::config::{AppConfig, AudioCodec, Preset, VideoCodec};
use crate::gpu::{GpuCapabilities, GpuVendor};
use crate::probe::{probe_media, MediaInfo};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversionBackend {
    Remux,
    Gpu { label: String, encoder: String },
    Cpu { encoder: String },
    CpuFallback { encoder: String, gpu_error: String },
}

impl ConversionBackend {
    pub fn badge(&self) -> String {
        match self {
            ConversionBackend::Remux => "REMUX".into(),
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
    pub backend: ConversionBackend,
    pub elapsed_secs: f64,
    pub input_size_bytes: u64,
    pub output_size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ConversionJob {
    pub id: usize,
    pub input: PathBuf,
    pub preset: Preset,
}

pub struct ConversionManager {
    ffmpeg_path: PathBuf,
    ffprobe_path: PathBuf,
    gpu: Arc<GpuCapabilities>,
    config: Arc<AppConfig>,
    semaphore: Arc<Semaphore>,
}

impl ConversionManager {
    pub fn new(
        ffmpeg_path: PathBuf,
        ffprobe_path: PathBuf,
        gpu: GpuCapabilities,
        config: AppConfig,
    ) -> Self {
        let concurrency = config.max_concurrent_gpu_jobs.clamp(1, 8);
        Self {
            ffmpeg_path,
            ffprobe_path,
            gpu: Arc::new(gpu),
            config: Arc::new(config),
            semaphore: Arc::new(Semaphore::new(concurrency)),
        }
    }

    pub async fn run_batch(
        &self,
        jobs: Vec<ConversionJob>,
        tx: mpsc::UnboundedSender<ConversionEvent>,
        cancel_flag: Arc<AtomicBool>,
    ) {
        let mut handles = Vec::with_capacity(jobs.len());

        for job in jobs {
            let output = resolve_output_path(&job.input, &job.preset, self.config.overwrite_existing);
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
            let sem = Arc::clone(&self.semaphore);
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
                    job, output, &ffmpeg, &ffprobe, &gpu, &config, &tx_clone, cancel,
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
    ffmpeg_path: &Path,
    ffprobe_path: &Path,
    gpu: &GpuCapabilities,
    config: &AppConfig,
    tx: &mpsc::UnboundedSender<ConversionEvent>,
    cancel_flag: Arc<AtomicBool>,
) {
    let started_at = std::time::Instant::now();
    let media = probe_media(ffprobe_path, &job.input).await.unwrap_or_default();
    let input_size = std::fs::metadata(&job.input).map(|m| m.len()).unwrap_or(0);

    let (primary_backend, primary_args) =
        build_ffmpeg_args(&job.input, &output, &job.preset, &media, gpu, config.prefer_gpu, false);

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
    )
    .await
    {
        Ok(()) => {
            let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
            let _ = tx.send(ConversionEvent::Completed {
                job_id: job.id,
                result: ConversionResult {
                    input: job.input,
                    output,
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

                let (cpu_backend_raw, cpu_args) =
                    build_ffmpeg_args(&job.input, &output, &job.preset, &media, gpu, false, true);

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
                )
                .await
                {
                    Ok(()) => {
                        let output_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                        let _ = tx.send(ConversionEvent::Completed {
                            job_id: job.id,
                            result: ConversionResult {
                                input: job.input,
                                output,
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

enum RunError {
    Cancelled,
    Failed(String),
}

async fn run_ffmpeg_with_progress(
    job_id: usize,
    ffmpeg_path: &Path,
    args: &[String],
    total_duration_secs: f64,
    tx: &mpsc::UnboundedSender<ConversionEvent>,
    cancel_flag: Arc<AtomicBool>,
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
                        if total_duration_secs > 0.0 {
                            let pct = ((current.out_time_secs / total_duration_secs) * 100.0)
                                .clamp(0.0, if val == "end" { 100.0 } else { 99.5 })
                                as f32;
                            current.percent = pct;

                            let remaining = (total_duration_secs - current.out_time_secs).max(0.0);
                            if current.speed_x > 0.01 {
                                current.eta_secs = Some(remaining / current.speed_x as f64);
                            }
                        } else if val == "end" {
                            current.percent = 100.0;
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
            // Keep the last 12 lines of stderr for concise diagnostics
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
    // Never remux if resizing, changing FPS, or targeting compression/low quality
    if preset.max_height.is_some()
        || preset.max_width.is_some()
        || preset.target_fps.is_some()
        || matches!(preset.quality, crate::config::QualityProfile::Compressed | crate::config::QualityProfile::Low)
    {
        return false;
    }

    let input_ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let out_ext = preset.output_extension.to_ascii_lowercase();

    // Only smart-remux when changing container (if user converts mp4 -> mp4, they likely want re-encode)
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

    // Strict codec compatibility check:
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
        VideoCodec::Gif | VideoCodec::None => false,
    };

    if !v_ok {
        return false;
    }

    match out_ext.as_str() {
        "mp4" | "mov" => match acodec.as_deref() {
            None => true,
            Some("aac" | "mp3") => true,
            _ => false,
        },
        "mkv" => true,
        _ => false,
    }
}

pub fn build_ffmpeg_args(
    input: &Path,
    output: &Path,
    preset: &Preset,
    media: &MediaInfo,
    gpu: &GpuCapabilities,
    prefer_gpu: bool,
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

    // 1. Smart Remux path (1-second lossless container switch)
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
        gpu.best_encoder_for(preset.video_codec)
    } else {
        None
    };

    let is_vaapi = hw_enc
        .map(|e| e.ffmpeg_name.ends_with("_vaapi"))
        .unwrap_or(false);

    if is_vaapi {
        args.extend(["-vaapi_device".into(), "/dev/dri/renderD128".into()]);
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
            let fps = preset.target_fps.unwrap_or(15);
            let max_w = preset.max_width.unwrap_or(720);
            let vf = format!(
                "fps={fps},scale='min({max_w},iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3"
            );
            args.extend(["-vf".into(), vf, "-loop".into(), "0".into()]);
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

            let mut base_vf: Vec<String> = Vec::new();
            if let Some(fps) = preset.target_fps {
                base_vf.push(format!("fps={fps}"));
            }
            if let Some(max_h) = preset.max_height {
                // Downscale preserving aspect ratio, force even width (-2), never upscale
                base_vf.push(format!("scale=-2:'min({max_h},ih)':flags=lanczos"));
            } else if let Some(max_w) = preset.max_width {
                base_vf.push(format!("scale='min({max_w},iw)':-2:flags=lanczos"));
            } else if needs_even_scale {
                base_vf.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
            }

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
                        // RTX 5060 / Blackwell & Turing+ NVENC best-practice flags:
                        // No unstable CUDA filter graphs, pure VBR CQ mode, spatial AQ, universal 8-bit yuv420p.
                        args.extend([
                            "-preset".into(),
                            preset.quality.nvenc_preset().into(),
                            "-rc".into(),
                            "vbr".into(),
                            "-cq".into(),
                            preset.quality.nvenc_cq().to_string(),
                            "-b:v".into(),
                            "0".into(),
                            "-spatial-aq".into(),
                            "1".into(),
                            "-pix_fmt".into(),
                            "yuv420p".into(),
                        ]);
                        if codec == VideoCodec::H264 {
                            args.extend(["-profile:v".into(), "high".into()]);
                        }
                    }
                    GpuVendor::Amd => {
                        if is_vaapi {
                            args.extend(["-qp".into(), preset.quality.nvenc_cq().to_string()]);
                        } else {
                            args.extend([
                                "-quality".into(),
                                "balanced".into(),
                                "-rc".into(),
                                "cqp".into(),
                                "-qp_i".into(),
                                preset.quality.nvenc_cq().to_string(),
                                "-qp_p".into(),
                                preset.quality.nvenc_cq().to_string(),
                                "-pix_fmt".into(),
                                "yuv420p".into(),
                            ]);
                        }
                    }
                    GpuVendor::Intel => {
                        args.extend([
                            "-global_quality".into(),
                            preset.quality.nvenc_cq().to_string(),
                            "-pix_fmt".into(),
                            "yuv420p".into(),
                        ]);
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
                let (enc, extra) = match codec {
                    VideoCodec::H264 => (
                        "libx264",
                        vec![
                            "-preset".into(),
                            "medium".into(),
                            "-profile:v".into(),
                            "high".into(),
                            "-crf".into(),
                            preset.quality.cpu_crf().to_string(),
                            "-pix_fmt".into(),
                            "yuv420p".into(),
                        ],
                    ),
                    VideoCodec::Hevc => (
                        "libx265",
                        vec![
                            "-preset".into(),
                            "medium".into(),
                            "-crf".into(),
                            (preset.quality.cpu_crf() + 3).to_string(),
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
                            (preset.quality.cpu_crf() + 7).to_string(),
                            "-pix_fmt".into(),
                            "yuv420p".into(),
                        ],
                    ),
                    VideoCodec::Vp9 => (
                        "libvpx-vp9",
                        vec![
                            "-crf".into(),
                            (preset.quality.cpu_crf() + 8).to_string(),
                            "-b:v".into(),
                            "0".into(),
                            "-row-mt".into(),
                            "1".into(),
                            "-deadline".into(),
                            "good".into(),
                            "-cpu-used".into(),
                            "4".into(),
                        ],
                    ),
                    _ => ("libx264", vec![]),
                };
                args.extend(["-c:v".into(), enc.into()]);
                args.extend(extra);
                ConversionBackend::Cpu {
                    encoder: enc.into(),
                }
            }
        }
    };

    // 3. Audio encoding stage
    match preset.audio_codec {
        AudioCodec::None => {
            args.push("-an".into());
        }
        AudioCodec::Copy => {
            args.extend(["-c:a".into(), "copy".into()]);
        }
        AudioCodec::Aac => {
            let br = format!("{}k", preset.audio_bitrate_kbps.unwrap_or(192));
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), br]);
        }
        AudioCodec::Mp3 => {
            let br = format!("{}k", preset.audio_bitrate_kbps.unwrap_or(320));
            args.extend(["-c:a".into(), "libmp3lame".into(), "-b:a".into(), br]);
        }
        AudioCodec::Pcm => {
            args.extend(["-c:a".into(), "pcm_s16le".into()]);
        }
        AudioCodec::Flac => {
            args.extend(["-c:a".into(), "flac".into(), "-compression_level".into(), "5".into()]);
        }
        AudioCodec::Vorbis => {
            let br = format!("{}k", preset.audio_bitrate_kbps.unwrap_or(192));
            args.extend(["-c:a".into(), "libvorbis".into(), "-b:a".into(), br]);
        }
        AudioCodec::Opus => {
            let br = format!("{}k", preset.audio_bitrate_kbps.unwrap_or(128));
            args.extend(["-c:a".into(), "libopus".into(), "-b:a".into(), br]);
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

/// Computes a safe non-destructive output path next to the input file.
pub fn resolve_output_path(input: &Path, preset: &Preset, overwrite: bool) -> PathBuf {
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let suffix = preset.output_suffix.as_deref().unwrap_or("");
    let ext = preset.output_extension.trim_start_matches('.');

    let base_candidate = parent.join(format!("{stem}{suffix}.{ext}"));
    if overwrite && base_candidate != input {
        return base_candidate;
    }
    if !base_candidate.exists() && base_candidate != input {
        return base_candidate;
    }

    for idx in 1..=999 {
        let candidate = parent.join(format!("{stem}{suffix} ({idx}).{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}{suffix}_converted.{ext}"))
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
    use crate::probe::StreamInfo;

    #[test]
    fn remux_allowed_for_mkv_to_mp4_h264_aac() {
        let preset = default_presets()
            .into_iter()
            .find(|p| p.id == "mp4-h264")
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
        // Same container should re-encode instead of copying itself
        assert!(!can_smart_remux(Path::new("clip.mp4"), &preset, &media));
    }

    #[test]
    fn hevc_and_av1_never_remux_when_target_is_h264() {
        let preset = default_presets()
            .into_iter()
            .find(|p| p.id == "mp4-h264")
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
    fn mp4_720p_applies_downscale_filter_and_h264_profile() {
        let preset = default_presets()
            .into_iter()
            .find(|p| p.id == "mp4-720p")
            .unwrap();
        let media = MediaInfo::default();
        let gpu = GpuCapabilities {
            ffmpeg_signature: "test".into(),
            gpu_name: None,
            driver_version: None,
            primary_vendor: GpuVendor::CpuOnly,
            encoders: vec![],
        };

        let (_, args) = build_ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("in_720p.mp4"),
            &preset,
            &media,
            &gpu,
            false,
            true,
        );
        assert!(args.iter().any(|a| a.contains("min(720,ih)")));
        assert!(args.iter().any(|a| a == "libx264"));
        assert!(args.iter().any(|a| a == "high"));
    }

    #[test]
    fn output_path_adds_suffix_and_avoids_self_overwrite() {
        let preset = default_presets()
            .into_iter()
            .find(|p| p.id == "mp4-av1")
            .unwrap();
        let out = resolve_output_path(Path::new("video.mkv"), &preset, false);
        assert_eq!(out.file_name().unwrap().to_str().unwrap(), "video_av1.mp4");
    }
}

