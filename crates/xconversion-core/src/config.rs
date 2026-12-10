use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

use crate::paths::AppPaths;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Ffmpeg,
    /// Pure-Rust native image/data engine (instant, zero external binary needed)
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
    Theora,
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
pub enum OutputFormat {
    Mp4,
    Mkv,
    Webm,
    Ogv,
    Avi,
    Gif,
    Mp3,
    Aac,
    Ogg,
    Flac,
    Wav,
    Opus,
    Png,
    Jpg,
    Webp,
    Avif,
    Ico,
    Bmp,
    Tiff,
}

impl OutputFormat {
    pub const ALL: &'static [OutputFormat] = &[
        OutputFormat::Mp4,
        OutputFormat::Mkv,
        OutputFormat::Webm,
        OutputFormat::Ogv,
        OutputFormat::Avi,
        OutputFormat::Gif,
        OutputFormat::Mp3,
        OutputFormat::Aac,
        OutputFormat::Ogg,
        OutputFormat::Flac,
        OutputFormat::Wav,
        OutputFormat::Opus,
        OutputFormat::Png,
        OutputFormat::Jpg,
        OutputFormat::Webp,
        OutputFormat::Avif,
        OutputFormat::Ico,
        OutputFormat::Bmp,
        OutputFormat::Tiff,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OutputFormat::Mp4 => "Mp4",
            OutputFormat::Mkv => "Mkv",
            OutputFormat::Webm => "Webm",
            OutputFormat::Ogv => "Ogv",
            OutputFormat::Avi => "Avi",
            OutputFormat::Gif => "Gif",
            OutputFormat::Mp3 => "Mp3",
            OutputFormat::Aac => "Aac (M4a)",
            OutputFormat::Ogg => "Ogg",
            OutputFormat::Flac => "Flac",
            OutputFormat::Wav => "Wav",
            OutputFormat::Opus => "Opus",
            OutputFormat::Png => "Png",
            OutputFormat::Jpg => "Jpg",
            OutputFormat::Webp => "Webp",
            OutputFormat::Avif => "Avif",
            OutputFormat::Ico => "Ico",
            OutputFormat::Bmp => "Bmp",
            OutputFormat::Tiff => "Tiff",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            OutputFormat::Mp4 => "mp4",
            OutputFormat::Mkv => "mkv",
            OutputFormat::Webm => "webm",
            OutputFormat::Ogv => "ogv",
            OutputFormat::Avi => "avi",
            OutputFormat::Gif => "gif",
            OutputFormat::Mp3 => "mp3",
            OutputFormat::Aac => "m4a",
            OutputFormat::Ogg => "ogg",
            OutputFormat::Flac => "flac",
            OutputFormat::Wav => "wav",
            OutputFormat::Opus => "opus",
            OutputFormat::Png => "png",
            OutputFormat::Jpg => "jpg",
            OutputFormat::Webp => "webp",
            OutputFormat::Avif => "avif",
            OutputFormat::Ico => "ico",
            OutputFormat::Bmp => "bmp",
            OutputFormat::Tiff => "tiff",
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            OutputFormat::Mp4
            | OutputFormat::Mkv
            | OutputFormat::Webm
            | OutputFormat::Ogv
            | OutputFormat::Avi
            | OutputFormat::Gif => "Video",
            OutputFormat::Mp3
            | OutputFormat::Aac
            | OutputFormat::Ogg
            | OutputFormat::Flac
            | OutputFormat::Wav
            | OutputFormat::Opus => "Audio",
            OutputFormat::Png
            | OutputFormat::Jpg
            | OutputFormat::Webp
            | OutputFormat::Avif
            | OutputFormat::Ico
            | OutputFormat::Bmp
            | OutputFormat::Tiff => "Image",
        }
    }

    pub fn default_video_codec(self) -> VideoCodec {
        match self {
            OutputFormat::Mp4 | OutputFormat::Mkv | OutputFormat::Avi => VideoCodec::H264,
            OutputFormat::Webm => VideoCodec::Vp9,
            OutputFormat::Ogv => VideoCodec::Theora,
            OutputFormat::Gif => VideoCodec::Gif,
            _ => VideoCodec::None,
        }
    }

    pub fn default_audio_codec(self) -> AudioCodec {
        match self {
            OutputFormat::Mp4 | OutputFormat::Mkv | OutputFormat::Aac => AudioCodec::Aac,
            OutputFormat::Webm | OutputFormat::Opus => AudioCodec::Opus,
            OutputFormat::Ogv | OutputFormat::Ogg => AudioCodec::Vorbis,
            OutputFormat::Avi | OutputFormat::Mp3 => AudioCodec::Mp3,
            OutputFormat::Flac => AudioCodec::Flac,
            OutputFormat::Wav => AudioCodec::Pcm,
            _ => AudioCodec::None,
        }
    }

    pub fn default_engine(self) -> EngineKind {
        match self {
            OutputFormat::Png
            | OutputFormat::Jpg
            | OutputFormat::Webp
            | OutputFormat::Ico
            | OutputFormat::Bmp
            | OutputFormat::Tiff => EngineKind::NativeRust,
            _ => EngineKind::Ffmpeg,
        }
    }

    pub fn has_lossy_audio_bitrate(self) -> bool {
        matches!(
            self,
            OutputFormat::Mp4
                | OutputFormat::Mkv
                | OutputFormat::Webm
                | OutputFormat::Ogv
                | OutputFormat::Avi
                | OutputFormat::Mp3
                | OutputFormat::Aac
                | OutputFormat::Ogg
                | OutputFormat::Opus
        )
    }

    pub fn supports_quality_slider(self) -> bool {
        matches!(
            self,
            OutputFormat::Mp4
                | OutputFormat::Mkv
                | OutputFormat::Webm
                | OutputFormat::Ogv
                | OutputFormat::Avi
                | OutputFormat::Gif
                | OutputFormat::Jpg
                | OutputFormat::Webp
                | OutputFormat::Avif
        )
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EncodingSpeed {
    UltraFast,
    Fast,
    #[default]
    Medium,
    Slow,
}

impl EncodingSpeed {
    pub const ALL: &'static [EncodingSpeed] = &[
        EncodingSpeed::UltraFast,
        EncodingSpeed::Fast,
        EncodingSpeed::Medium,
        EncodingSpeed::Slow,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EncodingSpeed::UltraFast => "UltraFast",
            EncodingSpeed::Fast => "Fast",
            EncodingSpeed::Medium => "Medium",
            EncodingSpeed::Slow => "Slow",
        }
    }

    pub fn nvenc_preset(self) -> &'static str {
        match self {
            EncodingSpeed::UltraFast => "p1",
            EncodingSpeed::Fast => "p3",
            EncodingSpeed::Medium => "p5",
            EncodingSpeed::Slow => "p7",
        }
    }

    pub fn x264_preset(self) -> &'static str {
        match self {
            EncodingSpeed::UltraFast => "ultrafast",
            EncodingSpeed::Fast => "fast",
            EncodingSpeed::Medium => "medium",
            EncodingSpeed::Slow => "slow",
        }
    }
}

impl fmt::Display for EncodingSpeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    #[default]
    None,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub const ALL: &'static [Rotation] = &[
        Rotation::None,
        Rotation::Deg90,
        Rotation::Deg180,
        Rotation::Deg270,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Rotation::None => "None",
            Rotation::Deg90 => "90°",
            Rotation::Deg180 => "180°",
            Rotation::Deg270 => "270°",
        }
    }
}

impl fmt::Display for Rotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PostConversionAction {
    #[default]
    None,
    MoveToTrash,
    DeleteInput,
}

impl PostConversionAction {
    pub const ALL: &'static [PostConversionAction] = &[
        PostConversionAction::None,
        PostConversionAction::MoveToTrash,
        PostConversionAction::DeleteInput,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PostConversionAction::None => "None",
            PostConversionAction::MoveToTrash => "Move input to Recycle Bin",
            PostConversionAction::DeleteInput => "Delete input file",
        }
    }
}

impl fmt::Display for PostConversionAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

fn default_output_format() -> OutputFormat {
    OutputFormat::Mp4
}

fn default_true() -> bool {
    true
}

fn default_quality_percent() -> u8 {
    75
}

fn default_scale_percent() -> u16 {
    100
}

fn default_filename_template() -> String {
    "(p)(f)".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    /// Optional nested submenu folder path (e.g. ["Scale 75%"] or ["Rotate left"])
    #[serde(default)]
    pub folder_path: Vec<String>,
    pub category: String,
    pub engine: EngineKind,
    pub enabled: bool,
    pub input_extensions: Vec<String>,
    pub output_extension: String,
    #[serde(default = "default_output_format")]
    pub output_format: OutputFormat,
    pub video_codec: VideoCodec,
    #[serde(default = "default_true")]
    pub audio_enabled: bool,
    pub audio_codec: AudioCodec,
    /// 0..=100 quality slider (75 = standard balanced, 35 = aggressive low quality)
    #[serde(default = "default_quality_percent")]
    pub quality_percent: u8,
    #[serde(default)]
    pub encoding_speed: EncodingSpeed,
    /// 10..=100 percentage scale (100 = original size)
    #[serde(default = "default_scale_percent")]
    pub scale_percent: u16,
    #[serde(default)]
    pub rotation: Rotation,
    /// When true, copies compatible streams directly (-c copy) ONLY when input already matches H.264 8-bit + compatible audio and no transforms apply.
    #[serde(default)]
    pub allow_remux: bool,
    /// Audio bitrate in kbps for lossy codecs (64..=320).
    pub audio_bitrate_kbps: Option<u32>,
    /// Optional target FPS (useful for GIF).
    pub target_fps: Option<u32>,
    /// Optional max width preserving aspect ratio (no upscale).
    pub max_width: Option<u32>,
    /// Optional max height preserving aspect ratio (e.g. 720, 1080; no upscale).
    #[serde(default)]
    pub max_height: Option<u32>,
    /// Output filename template: `(p)` = parent directory with separator, `(f)` = input stem.
    #[serde(default = "default_filename_template")]
    pub filename_template: String,
    #[serde(default)]
    pub post_action: PostConversionAction,
    /// Backward-compat optional suffix (prefer `filename_template`).
    #[serde(default)]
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

    pub fn nvenc_cq(&self) -> u8 {
        let q = self.quality_percent.clamp(0, 100) as f32;
        (50.0 - (q / 100.0) * 34.0).round().clamp(16.0, 50.0) as u8
    }

    pub fn cpu_crf(&self) -> u8 {
        let q = self.quality_percent.clamp(0, 100) as f32;
        (48.0 - (q / 100.0) * 32.0).round().clamp(16.0, 48.0) as u8
    }

    pub fn display_sidebar_name(&self) -> String {
        if self.folder_path.is_empty() {
            self.name.clone()
        } else {
            format!("{} / {}", self.folder_path.join(" / "), self.name)
        }
    }

    pub fn resolution_label(&self) -> String {
        if let Some(h) = self.max_height {
            format!("{h}p")
        } else if self.scale_percent < 100 {
            format!("{}%", self.scale_percent)
        } else if let Some(w) = self.max_width {
            format!("{w}px")
        } else {
            "Original".into()
        }
    }

    pub fn sync_from_output_format(&mut self, fmt: OutputFormat) {
        self.output_format = fmt;
        self.output_extension = fmt.extension().to_string();
        self.category = fmt.category().to_string();
        self.engine = fmt.default_engine();
        self.video_codec = fmt.default_video_codec();
        self.audio_codec = fmt.default_audio_codec();
        match fmt.category() {
            "Video" => {
                self.audio_enabled = !matches!(fmt, OutputFormat::Gif);
                if fmt == OutputFormat::Gif && self.target_fps.is_none() {
                    self.target_fps = Some(15);
                    self.max_width = Some(720);
                } else if fmt != OutputFormat::Gif {
                    self.target_fps = None;
                }
                if self.audio_enabled && self.audio_bitrate_kbps.is_none() {
                    self.audio_bitrate_kbps = Some(192);
                }
            }
            "Audio" => {
                self.audio_enabled = true;
                self.allow_remux = false;
                if fmt.has_lossy_audio_bitrate() && self.audio_bitrate_kbps.is_none() {
                    self.audio_bitrate_kbps = Some(192);
                }
            }
            "Image" => {
                self.audio_enabled = false;
                self.allow_remux = false;
                self.audio_bitrate_kbps = None;
                self.target_fps = None;
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub config_version: u32,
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
            config_version: 2,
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
                    if cfg.config_version < 2 {
                        tracing::info!(
                            "Migrando config v{} -> v2 (presets padrao estilo FileConverter + Video/Audio/Imagem)",
                            cfg.config_version
                        );
                        cfg.config_version = 2;
                        cfg.presets = default_presets();
                        let _ = cfg.save(paths);
                    }
                    return Ok(cfg);
                }
                Err(err) => {
                    tracing::warn!(
                        "Config invalida/legada em {} ({err}); recriando configuracao padrao v2",
                        path.display()
                    );
                }
            }
        }
        let cfg = Self::default();
        cfg.save(paths)?;
        Ok(cfg)
    }

    pub fn reset_presets(&mut self) {
        self.config_version = 2;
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

pub fn all_known_input_groups() -> Vec<(&'static str, &'static [&'static str])> {
    vec![
        (
            "Video",
            &[
                "3gp", "avi", "flv", "m4v", "mkv", "mov", "mp4", "mpg", "mpeg", "ogv", "ts", "mts",
                "webm", "wmv",
            ],
        ),
        ("Animated Image", &["gif"]),
        (
            "Audio",
            &[
                "aac", "aiff", "alac", "flac", "m4a", "mp3", "ogg", "opus", "wav", "wma",
            ],
        ),
        (
            "Image",
            &[
                "avif", "bmp", "gif", "heic", "ico", "jfif", "jpeg", "jpg", "png", "qoi", "svg",
                "tga", "tif", "tiff", "webp",
            ],
        ),
    ]
}

fn video_inputs() -> Vec<String> {
    [
        "3gp", "avi", "flv", "m4v", "mkv", "mov", "mp4", "mpg", "mpeg", "ogv", "ts", "mts",
        "webm", "wmv", "gif",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn audio_inputs() -> Vec<String> {
    [
        "aac", "aiff", "alac", "flac", "m4a", "mp3", "ogg", "opus", "wav", "wma",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn audio_and_video_inputs() -> Vec<String> {
    let mut v = video_inputs();
    v.extend(audio_inputs());
    v
}

fn image_inputs() -> Vec<String> {
    [
        "avif", "bmp", "gif", "heic", "ico", "jfif", "jpeg", "jpg", "png", "qoi", "svg", "tga",
        "tif", "tiff", "webp",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

struct PresetBuilder(Preset);

impl PresetBuilder {
    fn video(id: &str, name: &str, fmt: OutputFormat) -> Self {
        Self(Preset {
            id: id.into(),
            name: name.into(),
            folder_path: Vec::new(),
            category: "Video".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: video_inputs(),
            output_extension: fmt.extension().into(),
            output_format: fmt,
            video_codec: fmt.default_video_codec(),
            audio_enabled: fmt != OutputFormat::Gif,
            audio_codec: fmt.default_audio_codec(),
            quality_percent: 75,
            encoding_speed: EncodingSpeed::Medium,
            scale_percent: 100,
            rotation: Rotation::None,
            allow_remux: matches!(fmt, OutputFormat::Mp4 | OutputFormat::Mkv),
            audio_bitrate_kbps: if fmt == OutputFormat::Gif {
                None
            } else {
                Some(192)
            },
            target_fps: if fmt == OutputFormat::Gif {
                Some(15)
            } else {
                None
            },
            max_width: if fmt == OutputFormat::Gif {
                Some(720)
            } else {
                None
            },
            max_height: None,
            filename_template: "(p)(f)".into(),
            post_action: PostConversionAction::None,
            output_suffix: None,
        })
    }

    fn audio(id: &str, name: &str, fmt: OutputFormat, bitrate: Option<u32>) -> Self {
        Self(Preset {
            id: id.into(),
            name: name.into(),
            folder_path: Vec::new(),
            category: "Audio".into(),
            engine: EngineKind::Ffmpeg,
            enabled: true,
            input_extensions: audio_and_video_inputs(),
            output_extension: fmt.extension().into(),
            output_format: fmt,
            video_codec: VideoCodec::None,
            audio_enabled: true,
            audio_codec: fmt.default_audio_codec(),
            quality_percent: 85,
            encoding_speed: EncodingSpeed::Medium,
            scale_percent: 100,
            rotation: Rotation::None,
            allow_remux: false,
            audio_bitrate_kbps: bitrate,
            target_fps: None,
            max_width: None,
            max_height: None,
            filename_template: "(p)(f)".into(),
            post_action: PostConversionAction::None,
            output_suffix: None,
        })
    }

    fn image(id: &str, name: &str, fmt: OutputFormat) -> Self {
        Self(Preset {
            id: id.into(),
            name: name.into(),
            folder_path: Vec::new(),
            category: "Image".into(),
            engine: fmt.default_engine(),
            enabled: true,
            input_extensions: image_inputs(),
            output_extension: fmt.extension().into(),
            output_format: fmt,
            video_codec: VideoCodec::None,
            audio_enabled: false,
            audio_codec: AudioCodec::None,
            quality_percent: 88,
            encoding_speed: EncodingSpeed::Medium,
            scale_percent: 100,
            rotation: Rotation::None,
            allow_remux: false,
            audio_bitrate_kbps: None,
            target_fps: None,
            max_width: None,
            max_height: None,
            filename_template: "(p)(f)".into(),
            post_action: PostConversionAction::None,
            output_suffix: None,
        })
    }

    fn folder(mut self, folder: &str) -> Self {
        self.0.folder_path = vec![folder.into()];
        self
    }

    fn quality(mut self, q: u8) -> Self {
        self.0.quality_percent = q;
        self
    }

    fn audio_kbps(mut self, kbps: u32) -> Self {
        self.0.audio_bitrate_kbps = Some(kbps);
        self
    }

    fn no_remux(mut self) -> Self {
        self.0.allow_remux = false;
        self
    }

    fn scale(mut self, pct: u16) -> Self {
        self.0.scale_percent = pct;
        self.0.allow_remux = false;
        self
    }

    fn max_height(mut self, h: u32) -> Self {
        self.0.max_height = Some(h);
        self.0.allow_remux = false;
        self
    }

    fn max_width(mut self, w: u32) -> Self {
        self.0.max_width = Some(w);
        self
    }

    fn fps(mut self, fps: u32) -> Self {
        self.0.target_fps = Some(fps);
        self
    }

    fn rotate(mut self, rot: Rotation) -> Self {
        self.0.rotation = rot;
        self.0.allow_remux = false;
        self
    }

    fn template(mut self, tpl: &str) -> Self {
        self.0.filename_template = tpl.into();
        self
    }

    fn build(self) -> Preset {
        self.0
    }
}

pub fn default_presets() -> Vec<Preset> {
    vec![
        // === Root Video & Audio (exact File Converter order) ===
        PresetBuilder::video("to-mkv", "To Mkv", OutputFormat::Mkv).build(),
        PresetBuilder::video("to-mp4", "To Mp4", OutputFormat::Mp4).build(),
        PresetBuilder::video("to-mp4-low", "To Mp4 (low quality)", OutputFormat::Mp4)
            .quality(35)
            .audio_kbps(96)
            .no_remux()
            .template("(p)(f)_low")
            .build(),
        PresetBuilder::video("to-webm", "To Webm", OutputFormat::Webm)
            .quality(70)
            .audio_kbps(128)
            .build(),
        PresetBuilder::video("to-ogv", "To Ogv", OutputFormat::Ogv)
            .quality(65)
            .audio_kbps(128)
            .build(),
        PresetBuilder::video("to-avi", "To Avi", OutputFormat::Avi).build(),
        PresetBuilder::video("to-gif", "To Gif", OutputFormat::Gif).build(),
        PresetBuilder::video("to-gif-low", "To Gif (low quality)", OutputFormat::Gif)
            .quality(35)
            .fps(10)
            .max_width(480)
            .template("(p)(f)_low")
            .build(),
        PresetBuilder::audio("to-ogg", "To Ogg", OutputFormat::Ogg, Some(192)).build(),
        PresetBuilder::audio("to-flac", "To Flac", OutputFormat::Flac, None).build(),
        PresetBuilder::audio("to-wav", "To Wav", OutputFormat::Wav, None).build(),
        PresetBuilder::audio("to-mp3", "To Mp3", OutputFormat::Mp3, Some(320)).build(),
        PresetBuilder::audio("to-aac", "To Aac", OutputFormat::Aac, Some(192)).build(),
        // === Root Images (all enabled by default) ===
        PresetBuilder::image("to-png", "To Png", OutputFormat::Png).build(),
        PresetBuilder::image("to-webp", "To Webp", OutputFormat::Webp)
            .quality(85)
            .build(),
        PresetBuilder::image("to-avif", "To Avif", OutputFormat::Avif)
            .quality(75)
            .build(),
        PresetBuilder::image("to-jpg", "To Jpg", OutputFormat::Jpg)
            .quality(88)
            .build(),
        PresetBuilder::image("to-jpg-low", "To Jpg (low quality)", OutputFormat::Jpg)
            .quality(45)
            .template("(p)(f)_low")
            .build(),
        PresetBuilder::image("to-ico", "To Ico", OutputFormat::Ico).build(),
        PresetBuilder::image("to-bmp", "To Bmp", OutputFormat::Bmp).build(),
        PresetBuilder::image("to-tiff", "To Tiff", OutputFormat::Tiff).build(),
        // === Subfolder: Scale 75% ===
        PresetBuilder::video("scale-75-mp4", "To Mp4", OutputFormat::Mp4)
            .folder("Scale 75%")
            .scale(75)
            .template("(p)(f)_75p")
            .build(),
        PresetBuilder::video("scale-75-mkv", "To Mkv", OutputFormat::Mkv)
            .folder("Scale 75%")
            .scale(75)
            .template("(p)(f)_75p")
            .build(),
        PresetBuilder::video("scale-75-gif", "To Gif", OutputFormat::Gif)
            .folder("Scale 75%")
            .scale(75)
            .template("(p)(f)_75p")
            .build(),
        PresetBuilder::image("scale-75-png", "To Png", OutputFormat::Png)
            .folder("Scale 75%")
            .scale(75)
            .template("(p)(f)_75p")
            .build(),
        PresetBuilder::image("scale-75-jpg", "To Jpg", OutputFormat::Jpg)
            .folder("Scale 75%")
            .scale(75)
            .template("(p)(f)_75p")
            .build(),
        PresetBuilder::image("scale-75-webp", "To Webp", OutputFormat::Webp)
            .folder("Scale 75%")
            .scale(75)
            .template("(p)(f)_75p")
            .build(),
        // === Subfolder: Scale 50% ===
        PresetBuilder::video("scale-50-mp4", "To Mp4", OutputFormat::Mp4)
            .folder("Scale 50%")
            .scale(50)
            .template("(p)(f)_50p")
            .build(),
        PresetBuilder::image("scale-50-png", "To Png", OutputFormat::Png)
            .folder("Scale 50%")
            .scale(50)
            .template("(p)(f)_50p")
            .build(),
        PresetBuilder::image("scale-50-jpg", "To Jpg", OutputFormat::Jpg)
            .folder("Scale 50%")
            .scale(50)
            .template("(p)(f)_50p")
            .build(),
        PresetBuilder::image("scale-50-webp", "To Webp", OutputFormat::Webp)
            .folder("Scale 50%")
            .scale(50)
            .template("(p)(f)_50p")
            .build(),
        // === Subfolder: Scale 25% ===
        PresetBuilder::video("scale-25-mp4", "To Mp4", OutputFormat::Mp4)
            .folder("Scale 25%")
            .scale(25)
            .template("(p)(f)_25p")
            .build(),
        PresetBuilder::video("scale-25-gif", "To Gif", OutputFormat::Gif)
            .folder("Scale 25%")
            .scale(25)
            .template("(p)(f)_25p")
            .build(),
        PresetBuilder::image("scale-25-png", "To Png", OutputFormat::Png)
            .folder("Scale 25%")
            .scale(25)
            .template("(p)(f)_25p")
            .build(),
        PresetBuilder::image("scale-25-jpg", "To Jpg", OutputFormat::Jpg)
            .folder("Scale 25%")
            .scale(25)
            .template("(p)(f)_25p")
            .build(),
        // === Subfolder: Scale 720p ===
        PresetBuilder::video("scale-720p-mp4", "To Mp4", OutputFormat::Mp4)
            .folder("Scale 720p")
            .max_height(720)
            .template("(p)(f)_720p")
            .build(),
        PresetBuilder::video("scale-720p-mkv", "To Mkv", OutputFormat::Mkv)
            .folder("Scale 720p")
            .max_height(720)
            .template("(p)(f)_720p")
            .build(),
        // === Subfolder: Scale 1080p ===
        PresetBuilder::video("scale-1080p-mp4", "To Mp4", OutputFormat::Mp4)
            .folder("Scale 1080p")
            .max_height(1080)
            .template("(p)(f)_1080p")
            .build(),
        PresetBuilder::video("scale-1080p-mkv", "To Mkv", OutputFormat::Mkv)
            .folder("Scale 1080p")
            .max_height(1080)
            .template("(p)(f)_1080p")
            .build(),
        // === Subfolder: Rotate left ===
        PresetBuilder::video("rotate-left-mp4", "To Mp4", OutputFormat::Mp4)
            .folder("Rotate left")
            .rotate(Rotation::Deg270)
            .template("(p)(f)_rotL")
            .build(),
        PresetBuilder::image("rotate-left-png", "To Png", OutputFormat::Png)
            .folder("Rotate left")
            .rotate(Rotation::Deg270)
            .template("(p)(f)_rotL")
            .build(),
        PresetBuilder::image("rotate-left-jpg", "To Jpg", OutputFormat::Jpg)
            .folder("Rotate left")
            .rotate(Rotation::Deg270)
            .template("(p)(f)_rotL")
            .build(),
        PresetBuilder::image("rotate-left-webp", "To Webp", OutputFormat::Webp)
            .folder("Rotate left")
            .rotate(Rotation::Deg270)
            .template("(p)(f)_rotL")
            .build(),
        // === Subfolder: Rotate right ===
        PresetBuilder::video("rotate-right-mp4", "To Mp4", OutputFormat::Mp4)
            .folder("Rotate right")
            .rotate(Rotation::Deg90)
            .template("(p)(f)_rotR")
            .build(),
        PresetBuilder::image("rotate-right-png", "To Png", OutputFormat::Png)
            .folder("Rotate right")
            .rotate(Rotation::Deg90)
            .template("(p)(f)_rotR")
            .build(),
        PresetBuilder::image("rotate-right-jpg", "To Jpg", OutputFormat::Jpg)
            .folder("Rotate right")
            .rotate(Rotation::Deg90)
            .template("(p)(f)_rotR")
            .build(),
        PresetBuilder::image("rotate-right-webp", "To Webp", OutputFormat::Webp)
            .folder("Rotate right")
            .rotate(Rotation::Deg90)
            .template("(p)(f)_rotR")
            .build(),
    ]
}
