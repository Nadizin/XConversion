use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Command;

use crate::config::VideoCodec;
use crate::paths::AppPaths;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    CpuOnly,
}

impl GpuVendor {
    pub fn label(self) -> &'static str {
        match self {
            GpuVendor::Nvidia => "NVIDIA NVENC",
            GpuVendor::Amd => "AMD AMF / VAAPI",
            GpuVendor::Intel => "Intel QSV / VAAPI",
            GpuVendor::CpuOnly => "CPU",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareEncoder {
    pub codec: VideoCodec,
    pub ffmpeg_name: String,
    pub vendor: GpuVendor,
    pub badge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuCapabilities {
    pub ffmpeg_signature: String,
    pub gpu_name: Option<String>,
    pub driver_version: Option<String>,
    pub primary_vendor: GpuVendor,
    pub encoders: Vec<HardwareEncoder>,
}

impl GpuCapabilities {
    pub fn best_encoder_for(&self, codec: VideoCodec) -> Option<&HardwareEncoder> {
        self.encoders.iter().find(|e| e.codec == codec)
    }

    pub fn load_cached(paths: &AppPaths, ffmpeg_signature: &str) -> Option<Self> {
        let raw = std::fs::read_to_string(paths.gpu_cache_file()).ok()?;
        let cached: Self = serde_json::from_str(&raw).ok()?;
        if cached.ffmpeg_signature == ffmpeg_signature {
            Some(cached)
        } else {
            None
        }
    }

    pub fn save_cache(&self, paths: &AppPaths) -> Result<()> {
        paths.ensure_dirs()?;
        let data = serde_json::to_string_pretty(self)?;
        std::fs::write(paths.gpu_cache_file(), data)?;
        Ok(())
    }

    /// Runs a real 2-frame hardware test encode for each candidate encoder so we know
    /// for a fact which codecs work on the current GPU + driver + FFmpeg build.
    pub async fn probe(ffmpeg_path: &Path, ffmpeg_signature: &str) -> Self {
        let (gpu_name, driver_version) = detect_nvidia_smi().await;

        let candidates: Vec<(VideoCodec, &str, GpuVendor, &str, bool)> = vec![
            // NVIDIA NVENC (Windows & Linux)
            (VideoCodec::H264, "h264_nvenc", GpuVendor::Nvidia, "NVENC", false),
            (VideoCodec::Hevc, "hevc_nvenc", GpuVendor::Nvidia, "NVENC", false),
            (VideoCodec::Av1, "av1_nvenc", GpuVendor::Nvidia, "NVENC AV1", false),
            // AMD AMF (Windows)
            (VideoCodec::H264, "h264_amf", GpuVendor::Amd, "AMD AMF", false),
            (VideoCodec::Hevc, "hevc_amf", GpuVendor::Amd, "AMD AMF", false),
            (VideoCodec::Av1, "av1_amf", GpuVendor::Amd, "AMD AMF", false),
            // Intel QuickSync (Windows & Linux)
            (VideoCodec::H264, "h264_qsv", GpuVendor::Intel, "Intel QSV", false),
            (VideoCodec::Hevc, "hevc_qsv", GpuVendor::Intel, "Intel QSV", false),
            (VideoCodec::Av1, "av1_qsv", GpuVendor::Intel, "Intel QSV", false),
            // Linux VAAPI (AMD / Intel on Linux)
            #[cfg(target_os = "linux")]
            (VideoCodec::H264, "h264_vaapi", GpuVendor::Amd, "VAAPI", true),
            #[cfg(target_os = "linux")]
            (VideoCodec::Hevc, "hevc_vaapi", GpuVendor::Amd, "VAAPI", true),
            #[cfg(target_os = "linux")]
            (VideoCodec::Av1, "av1_vaapi", GpuVendor::Amd, "VAAPI", true),
        ];

        // Quick pre-filter by querying `ffmpeg -hide_banner -encoders`
        let available_list = list_ffmpeg_encoders(ffmpeg_path).await.unwrap_or_default();

        let mut working = Vec::new();
        for (codec, name, vendor, badge, is_vaapi) in candidates {
            if !available_list.contains(name) {
                continue;
            }
            // Skip lower-priority vendors if we already have a working encoder for this codec
            if working.iter().any(|e: &HardwareEncoder| e.codec == codec) {
                continue;
            }
            if test_encoder_2frames(ffmpeg_path, name, is_vaapi).await {
                working.push(HardwareEncoder {
                    codec,
                    ffmpeg_name: name.to_string(),
                    vendor,
                    badge: badge.to_string(),
                });
            }
        }

        let primary_vendor = working
            .first()
            .map(|e| e.vendor)
            .unwrap_or(GpuVendor::CpuOnly);

        Self {
            ffmpeg_signature: ffmpeg_signature.to_string(),
            gpu_name,
            driver_version,
            primary_vendor,
            encoders: working,
        }
    }
}

async fn list_ffmpeg_encoders(ffmpeg_path: &Path) -> Result<String> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args(["-hide_banner", "-encoders"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().await?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn test_encoder_2frames(ffmpeg_path: &Path, encoder: &str, is_vaapi: bool) -> bool {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args(["-hide_banner", "-loglevel", "error"]);
    if is_vaapi {
        cmd.args([
            "-vaapi_device",
            "/dev/dri/renderD128",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=256x256:d=0.08",
            "-vf",
            "format=nv12,hwupload",
            "-frames:v",
            "2",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ]);
    } else {
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=256x256:d=0.08",
            "-pix_fmt",
            "yuv420p",
            "-frames:v",
            "2",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ]);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    match tokio::time::timeout(std::time::Duration::from_secs(6), cmd.output()).await {
        Ok(Ok(out)) => out.status.success(),
        _ => false,
    }
}

async fn detect_nvidia_smi() -> (Option<String>, Option<String>) {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=name,driver_version", "--format=csv,noheader"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(out) = cmd.output().await else {
        return (None, None);
    };
    if !out.status.success() {
        return (None, None);
    }
    let line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let mut parts = line.split(',').map(|s| s.trim().to_string());
    let name = parts.next().filter(|s| !s.is_empty());
    let driver = parts.next().filter(|s| !s.is_empty());
    (name, driver)
}
