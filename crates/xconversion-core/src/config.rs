use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::paths::AppPaths;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Ffmpeg,
    /// Reserved for upcoming pure-Rust image/archive/data conversions
    NativeRust,
    /// Reserved for optional external tools (ImageMagick, Pandoc, LibreOffice, etc.)
    External(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
    Vp9,
    Gif,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    Aac,
    Mp3,
    Pcm,
    Flac,
    Vorbis,
    Opus,
    Copy,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityProfile {
    /// High fidelity, larger file (CQ 17 / CRF 18)
    High,
    /// Balanced speed & visual quality (CQ 21 / CRF 21)
    Balanced,
    /// Fast encode (legacy / quick balanced, CQ 24 / CRF 24)
    Fast,
    /// Compressed for sharing/Discord/WhatsApp (CQ 27 / CRF 27)
    Compressed,
    /// Low quality / maximum size reduction (CQ 33 / CRF 32)
    Low,
}

impl QualityProfile {
    pub fn nvenc_cq(self) -> u8 {
        match self {
            QualityProfile::High => 17,
            QualityProfile::Balanced => 21,
            QualityProfile::Fast => 24,
            QualityProfile::Compressed => 27,
            QualityProfile::Low => 33,
        }
    }

    pub fn nvenc_preset(self) -> &'static str {
        match self {
            QualityProfile::High => "p6",
            QualityProfile::Balanced => "p5",
            QualityProfile::Fast => "p3",
            QualityProfile::Compressed => "p5",
            QualityProfile::Low => "p4",
        }
    }

    pub fn cpu_crf(self) -> u8 {
        match self {
            QualityProfile::High => 18,
            QualityProfile::Balanced => 21,
            QualityProfile::Fast => 24,
            QualityProfile::Compressed => 27,
            QualityProfile::Low => 32,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            QualityProfile::High => "Alta",
            QualityProfile::Balanced => "Equilibrado",
            QualityProfile::Fast => "Rapido",
            QualityProfile::Compressed => "Comprimido",
            QualityProfile::Low => "Baixa",
        }
    }

    pub fn next(self) -> Self {
        match self {
            QualityProfile::High => QualityProfile::Balanced,
            QualityProfile::Balanced => QualityProfile::Compressed,
            QualityProfile::Compressed => QualityProfile::Low,
            QualityProfile::Low => QualityProfile::High,
            QualityProfile::Fast => QualityProfile::Compressed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub category: String,
    pub engine: EngineKind,
    pub enabled: bool,
    pub input_extensions: Vec<String>,
    pub output_extension: String,
    pub video_codec: VideoCodec,
    pub audio_codec: AudioCodec,
    pub quality: QualityProfile,
    /// When true, copies compatible streams directly (-c copy) instead of re-encoding.
    /// For H.264 presets, remux ONLY happens if the input is ALREADY 8-bit H.264 + compatible audio.
    pub allow_remux: bool,
    /// Audio bitrate in kbps for lossy codecs (e.g. 192, 320, 128, 96).
    pub audio_bitrate_kbps: Option<u32>,
    /// Optional target FPS (useful for GIF or light video).
    pub target_fps: Option<u32>,
    /// Optional max width preserving aspect ratio (no upscale).
    pub max_width: Option<u32>,
    /// Optional max height preserving aspect ratio (e.g. 720, 480; no upscale).
    #[serde(default)]
    pub max_height: Option<u32>,
    /// Optional suffix appended to filename stem (e.g. "_compressed", "_720p").
    pub output_suffix: Option<String>,
}

impl Preset {
    pub fn matches_extension(&self, ext: &str) -> bool {
        let normalized = ext.trim_start_matches('.').to_ascii_lowercase();
        self.input_extensions
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(&normalized))
    }

    pub fn matches_path(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| self.matches_extension(e))
            .unwrap_or(false)
    }

    pub fn resolution_label(&self) -> String {
        if let Some(h) = self.max_height {
            format!("{h}p")
        } else if let Some(w) = self.max_width {
            format!("{w}px")
        } else {
            "Original".into()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub prefer_gpu: bool,
    pub prefer_managed_ffmpeg: bool,
    pub max_concurrent_gpu_jobs: usize,
    pub auto_close_on_success: bool,
    pub auto_close_delay_ms: u64,
    pub overwrite_existing: bool,
    pub presets: Vec<Preset>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            prefer_gpu: true,
            prefer_managed_ffmpeg: true,
            max_concurrent_gpu_jobs: 2,
            auto_close_on_success: true,
            auto_close_delay_ms: 1500,
            overwrite_existing: false,
            presets: default_presets(),
        }
    }
}

impl AppConfig {
    pub fn load_or_create(paths: &AppPaths) -> Result<Self> {
        paths.ensure_dirs()?;
        let path = paths.config_file();
        if path.exists() {
            let raw = std::fs::read_to_string(&path)
                .with_context(|| format!("Falha ao ler configuracao em {}", path.display()))?;
            match toml::from_str::<Self>(&raw) {
                Ok(mut cfg) => {
                    // Gently merge any newly added default presets (e.g. compressed/720p/480p)
                    if cfg.merge_missing_defaults() {
                        let _ = cfg.save(paths);
                    }
                    return Ok(cfg);
                }
                Err(err) => {
                    tracing::warn!(
                        "Config invalida em {} ({err}); recriando configuracao padrao",
                        path.display()
                    );
                }
            }
        }
        let cfg = Self::default();
        cfg.save(paths)?;
        Ok(cfg)
    }

    /// Adds newly introduced built-in presets without overwriting existing user customizations.
    fn merge_missing_defaults(&mut self) -> bool {
        let mut changed = false;
        for def in default_presets() {
            if !self.presets.iter().any(|p| p.id == def.id) {
                self.presets.push(def);
                changed = true;
            }
        }
        changed
    }

    pub fn reset_presets(&mut self) {
        self.presets = default_presets();
    }

    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        paths.ensure_dirs()?;
        let path = paths.config_file();
        let serialized = toml::to_string_pretty(self)?;
        std::fs::write(&path, serialized)
            .with_context(|| format!("Falha ao salvar configuracao em {}", path.display()))?;
        Ok(())
    }

    pub fn find_preset(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == id)
    }

    pub fn matching_presets_for_extension(&self, ext: &str) -> Vec<&Preset> {
        self.presets
            .iter()
            .filter(|p| p.enabled && p.matches_extension(ext))
            .collect()
    }
}

fn video_inputs() -> Vec<String> {
    [
        "mp4", "mkv", "mov", "avi", "webm", "wmv", "flv", "m4v", "ts", "mts", "m2ts", "3gp", "ogv",
        "mpg", "mpeg", "gif",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn audio_and_video_inputs() -> Vec<String> {
    let mut v = video_inputs();
    for ext in [
        "mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "aiff", "alac", "ac3", "amr",
    ] {
        v.push(ext.to_string());
    }
    v
}

pub fn default_presets() -> Vec<Preset> {
    let vid = video_inputs();
    let av = audio_and_video_inputs();

    vec![
        // === Primary H.264 Universal Video Presets (enabled by default) ===
        Preset {
            id: "mp4-h264".into(),
            name: "MP4 (H.264 Compativel)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "mp4".into(),
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::Balanced,
            allow_remux: true,
            audio_bitrate_kbps: Some(192),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        Preset {
            id: "mp4-compressed".into(),
            name: "MP4 (Comprimido)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "mp4".into(),
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::Compressed,
            allow_remux: false,
            audio_bitrate_kbps: Some(128),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: Some("_compressed".into()),
        },
        Preset {
            id: "mp4-low".into(),
            name: "MP4 (Baixa Qualidade)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "mp4".into(),
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::Low,
            allow_remux: false,
            audio_bitrate_kbps: Some(96),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: Some("_low".into()),
        },
        Preset {
            id: "mp4-720p".into(),
            name: "MP4 (720p Leve)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "mp4".into(),
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::Compressed,
            allow_remux: false,
            audio_bitrate_kbps: Some(128),
            target_fps: None,
            max_width: None,
            max_height: Some(720),
            output_suffix: Some("_720p".into()),
        },
        Preset {
            id: "mp4-480p".into(),
            name: "MP4 (480p Baixa Res.)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "mp4".into(),
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::Low,
            allow_remux: false,
            audio_bitrate_kbps: Some(96),
            target_fps: None,
            max_width: None,
            max_height: Some(480),
            output_suffix: Some("_480p".into()),
        },
        Preset {
            id: "mkv-remux".into(),
            name: "MKV (H.264 Compativel)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "mkv".into(),
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::Balanced,
            allow_remux: true,
            audio_bitrate_kbps: Some(192),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        Preset {
            id: "mov-h264".into(),
            name: "MOV (QuickTime H.264)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "mov".into(),
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::High,
            allow_remux: true,
            audio_bitrate_kbps: Some(256),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        Preset {
            id: "gif-hq".into(),
            name: "GIF (Animado)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: vid.clone(),
            output_extension: "gif".into(),
            video_codec: VideoCodec::Gif,
            audio_codec: AudioCodec::None,
            quality: QualityProfile::Balanced,
            allow_remux: false,
            audio_bitrate_kbps: None,
            target_fps: Some(15),
            max_width: Some(720),
            max_height: None,
            output_suffix: None,
        },
        // === Audio Presets ===
        Preset {
            id: "mp3-320".into(),
            name: "MP3 (320 kbps)".into(),
            category: "Audio".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: av.clone(),
            output_extension: "mp3".into(),
            video_codec: VideoCodec::None,
            audio_codec: AudioCodec::Mp3,
            quality: QualityProfile::High,
            allow_remux: false,
            audio_bitrate_kbps: Some(320),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        Preset {
            id: "wav-pcm".into(),
            name: "WAV (Sem Perdas)".into(),
            category: "Audio".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: av.clone(),
            output_extension: "wav".into(),
            video_codec: VideoCodec::None,
            audio_codec: AudioCodec::Pcm,
            quality: QualityProfile::High,
            allow_remux: false,
            audio_bitrate_kbps: None,
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        Preset {
            id: "flac-lossless".into(),
            name: "FLAC (Lossless)".into(),
            category: "Audio".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: av.clone(),
            output_extension: "flac".into(),
            video_codec: VideoCodec::None,
            audio_codec: AudioCodec::Flac,
            quality: QualityProfile::High,
            allow_remux: false,
            audio_bitrate_kbps: None,
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        Preset {
            id: "ogg-vorbis".into(),
            name: "OGG (Vorbis)".into(),
            category: "Audio".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: av.clone(),
            output_extension: "ogg".into(),
            video_codec: VideoCodec::None,
            audio_codec: AudioCodec::Vorbis,
            quality: QualityProfile::Balanced,
            allow_remux: false,
            audio_bitrate_kbps: Some(192),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        Preset {
            id: "opus-hq".into(),
            name: "OPUS (128 kbps)".into(),
            category: "Audio".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: av,
            output_extension: "opus".into(),
            video_codec: VideoCodec::None,
            audio_codec: AudioCodec::Opus,
            quality: QualityProfile::Balanced,
            allow_remux: false,
            audio_bitrate_kbps: Some(128),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
        // === Optional Advanced Video Codecs (off by default to keep menu H.264-focused) ===
        Preset {
            id: "mp4-hevc".into(),
            name: "MP4 (HEVC / H.265)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: false,
            input_extensions: vid.clone(),
            output_extension: "mp4".into(),
            video_codec: VideoCodec::Hevc,
            audio_codec: AudioCodec::Aac,
            quality: QualityProfile::Balanced,
            allow_remux: false,
            audio_bitrate_kbps: Some(192),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: Some("_hevc".into()),
        },
        Preset {
            id: "mp4-av1".into(),
            name: "MP4 (AV1 GPU)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: false,
            input_extensions: vid.clone(),
            output_extension: "mp4".into(),
            video_codec: VideoCodec::Av1,
            audio_codec: AudioCodec::Opus,
            quality: QualityProfile::Balanced,
            allow_remux: false,
            audio_bitrate_kbps: Some(160),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: Some("_av1".into()),
        },
        Preset {
            id: "webm-vp9".into(),
            name: "WebM (Web)".into(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: false,
            input_extensions: vid,
            output_extension: "webm".into(),
            video_codec: VideoCodec::Vp9,
            audio_codec: AudioCodec::Opus,
            quality: QualityProfile::Balanced,
            allow_remux: false,
            audio_bitrate_kbps: Some(128),
            target_fps: None,
            max_width: None,
            max_height: None,
            output_suffix: None,
        },
    ]
}
