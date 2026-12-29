use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Command;

use crate::config::{PreferredGpuVendor, VideoCodec};
use crate::paths::AppPaths;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const CURRENT_GPU_CACHE_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    MediaFoundation,
    CpuOnly,
}

impl GpuVendor {
    pub fn label(self) -> &'static str {
        match self {
            GpuVendor::Nvidia => "NVIDIA NVENC",
            GpuVendor::Amd => "AMD AMF / VAAPI",
            GpuVendor::Intel => "Intel QSV / VAAPI",
            GpuVendor::MediaFoundation => "Windows MediaFoundation (GPU)",
            GpuVendor::CpuOnly => "CPU",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedGpu {
    pub name: String,
    pub driver_version: Option<String>,
    pub vendor: GpuVendor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwDecodeConfig {
    pub hwaccel: &'static str,
    pub label: String,
    pub device_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareEncoder {
    pub codec: VideoCodec,
    pub ffmpeg_name: String,
    pub vendor: GpuVendor,
    pub badge: String,
    #[serde(default)]
    pub device_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuCapabilities {
    #[serde(default)]
    pub cache_version: u32,
    pub ffmpeg_signature: String,
    pub gpu_name: Option<String>,
    pub driver_version: Option<String>,
    pub primary_vendor: GpuVendor,
    #[serde(default)]
    pub detected_gpus: Vec<DetectedGpu>,
    pub encoders: Vec<HardwareEncoder>,
}

impl GpuCapabilities {
    pub fn best_hwaccel_for_decode(&self, preferred: PreferredGpuVendor) -> Option<HwDecodeConfig> {
        let has_vendor = |v: GpuVendor| {
            self.encoders.iter().any(|e| e.vendor == v)
                || self.detected_gpus.iter().any(|g| g.vendor == v)
        };

        let target_vendor = match preferred {
            PreferredGpuVendor::Auto => None,
            PreferredGpuVendor::Nvidia if has_vendor(GpuVendor::Nvidia) => Some(GpuVendor::Nvidia),
            PreferredGpuVendor::Amd if has_vendor(GpuVendor::Amd) => Some(GpuVendor::Amd),
            PreferredGpuVendor::Intel if has_vendor(GpuVendor::Intel) => Some(GpuVendor::Intel),
            _ => None,
        };

        let vendor = target_vendor
            .or_else(|| {
                [
                    GpuVendor::Nvidia,
                    GpuVendor::Amd,
                    GpuVendor::Intel,
                    GpuVendor::MediaFoundation,
                ]
                .into_iter()
                .find(|&v| self.encoders.iter().any(|e| e.vendor == v))
            })
            .or_else(|| {
                if self.primary_vendor != GpuVendor::CpuOnly {
                    Some(self.primary_vendor)
                } else {
                    None
                }
            })?;

        match vendor {
            GpuVendor::Nvidia => Some(HwDecodeConfig {
                hwaccel: "cuda",
                label: "NVDEC + GIF".into(),
                device_path: None,
            }),
            GpuVendor::Amd => {
                #[cfg(target_os = "linux")]
                {
                    let dev = self
                        .encoders
                        .iter()
                        .find(|e| e.vendor == GpuVendor::Amd && e.device_path.is_some())
                        .and_then(|e| e.device_path.clone())
                        .unwrap_or_else(|| "/dev/dri/renderD128".into());
                    Some(HwDecodeConfig {
                        hwaccel: "vaapi",
                        label: "AMD VAAPI + GIF".into(),
                        device_path: Some(dev),
                    })
                }
                #[cfg(not(target_os = "linux"))]
                {
                    Some(HwDecodeConfig {
                        hwaccel: "d3d11va",
                        label: "AMD GPU + GIF".into(),
                        device_path: None,
                    })
                }
            }
            GpuVendor::Intel => {
                #[cfg(target_os = "linux")]
                {
                    let dev = self
                        .encoders
                        .iter()
                        .find(|e| e.vendor == GpuVendor::Intel && e.device_path.is_some())
                        .and_then(|e| e.device_path.clone())
                        .unwrap_or_else(|| "/dev/dri/renderD128".into());
                    Some(HwDecodeConfig {
                        hwaccel: "vaapi",
                        label: "Intel VAAPI + GIF".into(),
                        device_path: Some(dev),
                    })
                }
                #[cfg(not(target_os = "linux"))]
                {
                    Some(HwDecodeConfig {
                        hwaccel: "d3d11va",
                        label: "Intel GPU + GIF".into(),
                        device_path: None,
                    })
                }
            }
            GpuVendor::MediaFoundation => Some(HwDecodeConfig {
                hwaccel: "d3d11va",
                label: "GPU D3D11 + GIF".into(),
                device_path: None,
            }),
            GpuVendor::CpuOnly => None,
        }
    }

    pub fn best_encoder_for(
        &self,
        codec: VideoCodec,
        preferred: PreferredGpuVendor,
    ) -> Option<&HardwareEncoder> {
        let target_vendor = match preferred {
            PreferredGpuVendor::Auto => None,
            PreferredGpuVendor::Nvidia => Some(GpuVendor::Nvidia),
            PreferredGpuVendor::Amd => Some(GpuVendor::Amd),
            PreferredGpuVendor::Intel => Some(GpuVendor::Intel),
        };

        if let Some(vendor) = target_vendor {
            if let Some(enc) = self
                .encoders
                .iter()
                .find(|e| e.codec == codec && e.vendor == vendor)
            {
                return Some(enc);
            }
        }

        for priority in [
            GpuVendor::Nvidia,
            GpuVendor::Amd,
            GpuVendor::Intel,
            GpuVendor::MediaFoundation,
        ] {
            if let Some(enc) = self
                .encoders
                .iter()
                .find(|e| e.codec == codec && e.vendor == priority)
            {
                return Some(enc);
            }
        }
        None
    }

    pub fn load_cached(paths: &AppPaths, ffmpeg_signature: &str) -> Option<Self> {
        let raw = std::fs::read_to_string(paths.gpu_cache_file()).ok()?;
        let cached: Self = serde_json::from_str(&raw).ok()?;
        if cached.cache_version >= CURRENT_GPU_CACHE_VERSION
            && cached.ffmpeg_signature == ffmpeg_signature
        {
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

    /// Probes ALL available hardware encoders across NVIDIA, AMD, Intel, Linux VAAPI, and Windows MediaFoundation
    /// using a real 2-frame hardware test encode so multi-GPU PCs and all major vendors work reliably.
    pub async fn probe(ffmpeg_path: &Path, ffmpeg_signature: &str) -> Self {
        let (detected_gpus, available_res) =
            tokio::join!(detect_system_gpus(), list_ffmpeg_encoders(ffmpeg_path));
        let available_list = available_res.unwrap_or_default();

        struct ProbeSpec<'a> {
            codec: VideoCodec,
            name: &'a str,
            vendor: GpuVendor,
            badge: &'a str,
            pix_fmt: &'a str,
            vaapi_device: Option<String>,
        }

        let mut candidates: Vec<ProbeSpec<'_>> = vec![
            // 1. NVIDIA NVENC (Windows & Linux)
            ProbeSpec {
                codec: VideoCodec::H264,
                name: "h264_nvenc",
                vendor: GpuVendor::Nvidia,
                badge: "NVENC",
                pix_fmt: "yuv420p",
                vaapi_device: None,
            },
            ProbeSpec {
                codec: VideoCodec::Hevc,
                name: "hevc_nvenc",
                vendor: GpuVendor::Nvidia,
                badge: "NVENC",
                pix_fmt: "yuv420p",
                vaapi_device: None,
            },
            ProbeSpec {
                codec: VideoCodec::Av1,
                name: "av1_nvenc",
                vendor: GpuVendor::Nvidia,
                badge: "NVENC AV1",
                pix_fmt: "yuv420p",
                vaapi_device: None,
            },
            // 2. AMD AMF (Windows — RX 500/5000/6000/7000/9000 & Ryzen iGPU; requires nv12)
            ProbeSpec {
                codec: VideoCodec::H264,
                name: "h264_amf",
                vendor: GpuVendor::Amd,
                badge: "AMD AMF",
                pix_fmt: "nv12",
                vaapi_device: None,
            },
            ProbeSpec {
                codec: VideoCodec::Hevc,
                name: "hevc_amf",
                vendor: GpuVendor::Amd,
                badge: "AMD AMF",
                pix_fmt: "nv12",
                vaapi_device: None,
            },
            ProbeSpec {
                codec: VideoCodec::Av1,
                name: "av1_amf",
                vendor: GpuVendor::Amd,
                badge: "AMD AMF AV1",
                pix_fmt: "nv12",
                vaapi_device: None,
            },
            // 3. Intel QuickSync (Windows & Linux — Arc / Iris Xe / Core Ultra / UHD; requires nv12)
            ProbeSpec {
                codec: VideoCodec::H264,
                name: "h264_qsv",
                vendor: GpuVendor::Intel,
                badge: "Intel QSV",
                pix_fmt: "nv12",
                vaapi_device: None,
            },
            ProbeSpec {
                codec: VideoCodec::Hevc,
                name: "hevc_qsv",
                vendor: GpuVendor::Intel,
                badge: "Intel QSV",
                pix_fmt: "nv12",
                vaapi_device: None,
            },
            ProbeSpec {
                codec: VideoCodec::Av1,
                name: "av1_qsv",
                vendor: GpuVendor::Intel,
                badge: "Intel QSV AV1",
                pix_fmt: "nv12",
                vaapi_device: None,
            },
            ProbeSpec {
                codec: VideoCodec::Vp9,
                name: "vp9_qsv",
                vendor: GpuVendor::Intel,
                badge: "Intel QSV VP9",
                pix_fmt: "nv12",
                vaapi_device: None,
            },
        ];

        // 4. Linux VAAPI across all /dev/dri/renderD* nodes (AMD & Intel)
        #[cfg(target_os = "linux")]
        {
            let nodes = discover_linux_vaapi_nodes();
            for (node_path, vendor) in nodes {
                let badge_base = match vendor {
                    GpuVendor::Intel => "Intel VAAPI",
                    _ => "AMD VAAPI",
                };
                candidates.push(ProbeSpec {
                    codec: VideoCodec::H264,
                    name: "h264_vaapi",
                    vendor,
                    badge: badge_base,
                    pix_fmt: "nv12",
                    vaapi_device: Some(node_path.clone()),
                });
                candidates.push(ProbeSpec {
                    codec: VideoCodec::Hevc,
                    name: "hevc_vaapi",
                    vendor,
                    badge: badge_base,
                    pix_fmt: "nv12",
                    vaapi_device: Some(node_path.clone()),
                });
                candidates.push(ProbeSpec {
                    codec: VideoCodec::Av1,
                    name: "av1_vaapi",
                    vendor,
                    badge: badge_base,
                    pix_fmt: "nv12",
                    vaapi_device: Some(node_path.clone()),
                });
                candidates.push(ProbeSpec {
                    codec: VideoCodec::Vp9,
                    name: "vp9_vaapi",
                    vendor,
                    badge: badge_base,
                    pix_fmt: "nv12",
                    vaapi_device: Some(node_path),
                });
            }
        }

        // 5. Windows MediaFoundation universal hardware fallback (DXVA/WDDM across AMD, Intel, Qualcomm, etc.)
        #[cfg(windows)]
        {
            candidates.push(ProbeSpec {
                codec: VideoCodec::H264,
                name: "h264_mf",
                vendor: GpuVendor::MediaFoundation,
                badge: "Win MF GPU",
                pix_fmt: "nv12",
                vaapi_device: None,
            });
            candidates.push(ProbeSpec {
                codec: VideoCodec::Hevc,
                name: "hevc_mf",
                vendor: GpuVendor::MediaFoundation,
                badge: "Win MF GPU",
                pix_fmt: "nv12",
                vaapi_device: None,
            });
        }

        let has_detected_gpu = !detected_gpus.is_empty();
        let filtered: Vec<ProbeSpec<'_>> = candidates
            .into_iter()
            .filter(|spec| {
                if !available_list.contains(spec.name) {
                    return false;
                }
                if has_detected_gpu
                    && matches!(
                        spec.vendor,
                        GpuVendor::Nvidia | GpuVendor::Amd | GpuVendor::Intel
                    )
                {
                    return detected_gpus.iter().any(|g| g.vendor == spec.vendor);
                }
                true
            })
            .collect();

        let probe_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        let probe_results = futures_util::future::join_all(filtered.iter().map(|spec| {
            let sem = std::sync::Arc::clone(&probe_sem);
            async move {
                let _permit = match sem.acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => return false,
                };
                test_encoder_2frames(
                    ffmpeg_path,
                    spec.name,
                    spec.pix_fmt,
                    spec.vaapi_device.as_deref(),
                )
                .await
            }
        }))
        .await;

        let mut working: Vec<HardwareEncoder> = Vec::new();
        for (spec, ok) in filtered.into_iter().zip(probe_results) {
            if !ok {
                continue;
            }
            // Keep at most one verified encoder per (codec, vendor) pair (e.g. QSV beats VAAPI for Intel if both work)
            if working
                .iter()
                .any(|e| e.codec == spec.codec && e.vendor == spec.vendor)
            {
                continue;
            }
            working.push(HardwareEncoder {
                codec: spec.codec,
                ffmpeg_name: spec.name.to_string(),
                vendor: spec.vendor,
                badge: spec.badge.to_string(),
                device_path: spec.vaapi_device,
            });
        }

        let primary_vendor = working
            .first()
            .map(|e| e.vendor)
            .or_else(|| detected_gpus.first().map(|g| g.vendor))
            .unwrap_or(GpuVendor::CpuOnly);

        let primary_gpu = detected_gpus
            .iter()
            .find(|g| g.vendor == primary_vendor)
            .or_else(|| detected_gpus.first());

        Self {
            cache_version: CURRENT_GPU_CACHE_VERSION,
            ffmpeg_signature: ffmpeg_signature.to_string(),
            gpu_name: primary_gpu.map(|g| g.name.clone()),
            driver_version: primary_gpu.and_then(|g| g.driver_version.clone()),
            primary_vendor,
            detected_gpus,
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

async fn test_encoder_2frames(
    ffmpeg_path: &Path,
    encoder: &str,
    pix_fmt: &str,
    vaapi_device: Option<&str>,
) -> bool {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args(["-hide_banner", "-loglevel", "error"]);
    if let Some(dev) = vaapi_device {
        cmd.args([
            "-vaapi_device",
            dev,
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
            pix_fmt,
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

fn infer_vendor_from_name(name: &str) -> Option<GpuVendor> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("microsoft basic")
        || lower.contains("parsec")
        || lower.contains("virtual")
        || lower.contains("remote display")
    {
        return None;
    }
    if lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("quadro")
    {
        Some(GpuVendor::Nvidia)
    } else if lower.contains("amd") || lower.contains("radeon") {
        Some(GpuVendor::Amd)
    } else if lower.contains("intel")
        || lower.contains("arc")
        || lower.contains("iris")
        || lower.contains("uhd graphics")
        || lower.contains("hd graphics")
    {
        Some(GpuVendor::Intel)
    } else {
        Some(GpuVendor::MediaFoundation)
    }
}

async fn detect_system_gpus() -> Vec<DetectedGpu> {
    let mut gpus: Vec<DetectedGpu> = Vec::new();

    if let (Some(nv_name), nv_drv) = detect_nvidia_smi().await {
        gpus.push(DetectedGpu {
            name: nv_name,
            driver_version: nv_drv,
            vendor: GpuVendor::Nvidia,
        });
    }

    #[cfg(windows)]
    {
        if let Ok(out) = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Get-CimInstance Win32_VideoController | ForEach-Object { \"$($_.Name)|$($_.DriverVersion)\" }",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .await
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let (name, drv) = match line.split_once('|') {
                        Some((n, d)) => (
                            n.trim().to_string(),
                            Some(d.trim().to_string()).filter(|s| !s.is_empty()),
                        ),
                        None => (line.to_string(), None),
                    };
                    let Some(vendor) = infer_vendor_from_name(&name) else {
                        continue;
                    };
                    if gpus
                        .iter()
                        .any(|g| g.name.eq_ignore_ascii_case(&name) || (vendor == GpuVendor::Nvidia && g.vendor == GpuVendor::Nvidia))
                    {
                        continue;
                    }
                    gpus.push(DetectedGpu {
                        name,
                        driver_version: drv,
                        vendor,
                    });
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("lspci").args(["-mm"]).output().await {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let lower = line.to_ascii_lowercase();
                    if !lower.contains("vga") && !lower.contains("3d") && !lower.contains("display") {
                        continue;
                    }
                    let quoted: Vec<&str> = line.split('"').collect();
                    // lspci -mm fields: slot "class" "vendor" "device" ...
                    if quoted.len() >= 6 {
                        let vendor_str = quoted[3];
                        let dev_str = quoted[5];
                        let full = format!("{vendor_str} {dev_str}");
                        let Some(vendor) = infer_vendor_from_name(&full) else {
                            continue;
                        };
                        if gpus
                            .iter()
                            .any(|g| g.name.eq_ignore_ascii_case(&full) || (vendor == GpuVendor::Nvidia && g.vendor == GpuVendor::Nvidia))
                        {
                            continue;
                        }
                        gpus.push(DetectedGpu {
                            name: full,
                            driver_version: None,
                            vendor,
                        });
                    }
                }
            }
        }
    }

    gpus
}

#[cfg(target_os = "linux")]
fn discover_linux_vaapi_nodes() -> Vec<(String, GpuVendor)> {
    let mut nodes = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with("renderD"))
            .collect();
        names.sort();

        for name in names {
            let vendor_path = format!("/sys/class/drm/{name}/device/vendor");
            let vendor_hex = std::fs::read_to_string(&vendor_path)
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let vendor = match vendor_hex.as_str() {
                "0x1002" => GpuVendor::Amd,
                "0x8086" => GpuVendor::Intel,
                _ => continue,
            };
            let dev_path = format!("/dev/dri/{name}");
            if Path::new(&dev_path).exists() {
                nodes.push((dev_path, vendor));
            }
        }
    }

    if nodes.is_empty() && Path::new("/dev/dri/renderD128").exists() {
        nodes.push(("/dev/dri/renderD128".into(), GpuVendor::Amd));
    }
    nodes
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
