use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::i18n::{AppLanguage, ResolvedLanguage};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraPackId {
    DocumentsText,
    DataStructured,
    Archives,
    OfficePdf,
}

impl ExtraPackId {
    pub const ALL: &'static [ExtraPackId] = &[
        ExtraPackId::DocumentsText,
        ExtraPackId::DataStructured,
        ExtraPackId::Archives,
        ExtraPackId::OfficePdf,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            ExtraPackId::DocumentsText => "documents",
            ExtraPackId::DataStructured => "data",
            ExtraPackId::Archives => "archives",
            ExtraPackId::OfficePdf => "office",
        }
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "documents" | "documents_text" | "text" | "pandoc" => Some(ExtraPackId::DocumentsText),
            "data" | "data_structured" => Some(ExtraPackId::DataStructured),
            "archives" | "archive" | "zip" => Some(ExtraPackId::Archives),
            "office" | "office_pdf" | "pdf" | "libreoffice" => Some(ExtraPackId::OfficePdf),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        self.title_localized(ResolvedLanguage::PtBr)
    }

    pub fn title_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            ExtraPackId::DocumentsText => {
                lang.pick("Texto, Markdown & Documentos", "Text, Markdown & Documents")
            }
            ExtraPackId::DataStructured => {
                lang.pick("Dados & Configurações", "Data & Configuration")
            }
            ExtraPackId::Archives => lang.pick("Arquivos Compactados", "Compressed Archives"),
            ExtraPackId::OfficePdf => lang.pick("Office & PDF", "Office & PDF"),
        }
    }

    pub fn subtitle(self) -> &'static str {
        self.subtitle_localized(ResolvedLanguage::PtBr)
    }

    pub fn subtitle_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            ExtraPackId::DocumentsText => lang.pick(
                "Baixa o Pandoc oficial (~40 MB) sob demanda para converter textos e documentos.",
                "Downloads official Pandoc (~40 MB) on demand to convert text and documents.",
            ),
            ExtraPackId::DataStructured => lang.pick(
                "100% nativo em Rust (0 MB extra) — converte arquivos estruturados na hora.",
                "100% native Rust (0 MB extra) — converts structured data files instantly.",
            ),
            ExtraPackId::Archives => lang.pick(
                "100% nativo em Rust (0 MB extra) — reempacota arquivos compactados localmente.",
                "100% native Rust (0 MB extra) — repacks compressed archives locally.",
            ),
            ExtraPackId::OfficePdf => lang.pick(
                "Imagem → PDF nativo em Rust + documentos Office via LibreOffice (winget/sistema).",
                "Native Rust Image → PDF + Office documents via LibreOffice (winget/system).",
            ),
        }
    }

    pub fn dependency_label(self) -> &'static str {
        self.dependency_label_localized(ResolvedLanguage::PtBr)
    }

    pub fn dependency_label_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            ExtraPackId::DocumentsText => lang.pick(
                "Pandoc (~40 MB, download automático)",
                "Pandoc (~40 MB, automatic download)",
            ),
            ExtraPackId::DataStructured => lang.pick("Rust Nativo (0 MB)", "Native Rust (0 MB)"),
            ExtraPackId::Archives => lang.pick("Rust Nativo (0 MB)", "Native Rust (0 MB)"),
            ExtraPackId::OfficePdf => lang.pick(
                "LibreOffice (winget no Windows / pacote no Linux)",
                "LibreOffice (winget on Windows / package on Linux)",
            ),
        }
    }

    pub fn formats_summary(self) -> &'static str {
        self.formats_summary_localized(ResolvedLanguage::PtBr)
    }

    pub fn formats_summary_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            ExtraPackId::DocumentsText => "MD, TXT, HTML, DOCX, EPUB, ODT, RTF, TEX, RST",
            ExtraPackId::DataStructured => "JSON, YAML, TOML, CSV",
            ExtraPackId::Archives => lang.pick(
                "ZIP, TAR.GZ, 7Z (entrada inclui TAR/TGZ)",
                "ZIP, TAR.GZ, 7Z (input includes TAR/TGZ)",
            ),
            ExtraPackId::OfficePdf => lang.pick(
                "PDF, DOCX, XLSX, PPTX, ODT, ODS, ODP, Imagem → PDF",
                "PDF, DOCX, XLSX, PPTX, ODT, ODS, ODP, Image → PDF",
            ),
        }
    }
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
    // Extra: Documents & Text
    Html,
    Docx,
    Markdown,
    Txt,
    Epub,
    Odt,
    Rtf,
    Pdf,
    // Extra: Office
    Xlsx,
    Pptx,
    // Extra: Data
    Json,
    Yaml,
    Toml,
    Csv,
    // Extra: Archives
    Zip,
    TarGz,
    SevenZ,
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
        OutputFormat::Html,
        OutputFormat::Docx,
        OutputFormat::Markdown,
        OutputFormat::Txt,
        OutputFormat::Epub,
        OutputFormat::Odt,
        OutputFormat::Rtf,
        OutputFormat::Pdf,
        OutputFormat::Xlsx,
        OutputFormat::Pptx,
        OutputFormat::Json,
        OutputFormat::Yaml,
        OutputFormat::Toml,
        OutputFormat::Csv,
        OutputFormat::Zip,
        OutputFormat::TarGz,
        OutputFormat::SevenZ,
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
            OutputFormat::Html => "Html",
            OutputFormat::Docx => "Docx",
            OutputFormat::Markdown => "Markdown",
            OutputFormat::Txt => "Txt",
            OutputFormat::Epub => "Epub",
            OutputFormat::Odt => "Odt",
            OutputFormat::Rtf => "Rtf",
            OutputFormat::Pdf => "Pdf",
            OutputFormat::Xlsx => "Xlsx",
            OutputFormat::Pptx => "Pptx",
            OutputFormat::Json => "Json",
            OutputFormat::Yaml => "Yaml",
            OutputFormat::Toml => "Toml",
            OutputFormat::Csv => "Csv",
            OutputFormat::Zip => "Zip",
            OutputFormat::TarGz => "Tar.Gz",
            OutputFormat::SevenZ => "7z",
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
            OutputFormat::Html => "html",
            OutputFormat::Docx => "docx",
            OutputFormat::Markdown => "md",
            OutputFormat::Txt => "txt",
            OutputFormat::Epub => "epub",
            OutputFormat::Odt => "odt",
            OutputFormat::Rtf => "rtf",
            OutputFormat::Pdf => "pdf",
            OutputFormat::Xlsx => "xlsx",
            OutputFormat::Pptx => "pptx",
            OutputFormat::Json => "json",
            OutputFormat::Yaml => "yaml",
            OutputFormat::Toml => "toml",
            OutputFormat::Csv => "csv",
            OutputFormat::Zip => "zip",
            OutputFormat::TarGz => "tar.gz",
            OutputFormat::SevenZ => "7z",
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
            OutputFormat::Html
            | OutputFormat::Docx
            | OutputFormat::Markdown
            | OutputFormat::Txt
            | OutputFormat::Epub
            | OutputFormat::Odt
            | OutputFormat::Rtf
            | OutputFormat::Pdf
            | OutputFormat::Xlsx
            | OutputFormat::Pptx => "Document",
            OutputFormat::Json | OutputFormat::Yaml | OutputFormat::Toml | OutputFormat::Csv => {
                "Data"
            }
            OutputFormat::Zip | OutputFormat::TarGz | OutputFormat::SevenZ => "Archive",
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
            | OutputFormat::Tiff
            | OutputFormat::Json
            | OutputFormat::Yaml
            | OutputFormat::Toml
            | OutputFormat::Csv
            | OutputFormat::Zip
            | OutputFormat::TarGz
            | OutputFormat::SevenZ => EngineKind::NativeRust,
            OutputFormat::Html
            | OutputFormat::Docx
            | OutputFormat::Markdown
            | OutputFormat::Txt
            | OutputFormat::Epub
            | OutputFormat::Odt
            | OutputFormat::Rtf => EngineKind::External("pandoc".into()),
            OutputFormat::Pdf | OutputFormat::Xlsx | OutputFormat::Pptx => {
                EngineKind::External("libreoffice".into())
            }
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
        self.label_localized(ResolvedLanguage::En)
    }

    pub fn label_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            EncodingSpeed::UltraFast => lang.pick("Ultrarrápido", "UltraFast"),
            EncodingSpeed::Fast => lang.pick("Rápido", "Fast"),
            EncodingSpeed::Medium => lang.pick("Médio", "Medium"),
            EncodingSpeed::Slow => lang.pick("Lento", "Slow"),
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

    pub fn amf_quality(self) -> &'static str {
        match self {
            EncodingSpeed::UltraFast | EncodingSpeed::Fast => "speed",
            EncodingSpeed::Medium => "balanced",
            EncodingSpeed::Slow => "quality",
        }
    }

    pub fn qsv_preset(self) -> &'static str {
        match self {
            EncodingSpeed::UltraFast => "veryfast",
            EncodingSpeed::Fast => "faster",
            EncodingSpeed::Medium => "medium",
            EncodingSpeed::Slow => "slow",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PreferredGpuVendor {
    #[default]
    Auto,
    Nvidia,
    Amd,
    Intel,
}

impl PreferredGpuVendor {
    pub const ALL: &'static [PreferredGpuVendor] = &[
        PreferredGpuVendor::Auto,
        PreferredGpuVendor::Nvidia,
        PreferredGpuVendor::Amd,
        PreferredGpuVendor::Intel,
    ];

    pub fn label(self) -> &'static str {
        self.label_localized(ResolvedLanguage::PtBr)
    }

    pub fn label_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            PreferredGpuVendor::Auto => lang.pick("Auto (Melhor GPU)", "Auto (Best GPU)"),
            PreferredGpuVendor::Nvidia => "NVIDIA (NVENC)",
            PreferredGpuVendor::Amd => "AMD (AMF / VAAPI)",
            PreferredGpuVendor::Intel => "Intel (QSV / VAAPI)",
        }
    }
}

impl fmt::Display for PreferredGpuVendor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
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
        self.label_localized(ResolvedLanguage::En)
    }

    pub fn label_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            Rotation::None => lang.pick("Nenhuma", "None"),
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
        self.label_localized(ResolvedLanguage::En)
    }

    pub fn label_localized(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            PostConversionAction::None => lang.pick("Nenhuma", "None"),
            PostConversionAction::MoveToTrash => {
                lang.pick("Mover original para a Lixeira", "Move input to Recycle Bin")
            }
            PostConversionAction::DeleteInput => {
                lang.pick("Excluir arquivo original", "Delete input file")
            }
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
    /// Optional target maximum output file size in MB (caps video/audio bitrate automatically by duration).
    #[serde(default)]
    pub max_size_mb: Option<f32>,
    /// Output filename template: `(p)` = parent directory with separator, `(f)` = input stem.
    #[serde(default = "default_filename_template")]
    pub filename_template: String,
    #[serde(default)]
    pub post_action: PostConversionAction,
    /// Backward-compat optional suffix (prefer `filename_template`).
    #[serde(default)]
    pub output_suffix: Option<String>,
    /// Optional extra pack this preset belongs to (None for built-in Video/Audio/Image).
    #[serde(default)]
    pub extra_pack: Option<ExtraPackId>,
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

#[derive(Debug, Clone)]
pub struct BatchCompatibility<'a> {
    pub compatible: Vec<&'a Preset>,
    pub primary: Vec<&'a Preset>,
    pub transforms: Vec<&'a Preset>,
    pub input_extensions: Vec<String>,
    pub unsupported_extensions: Vec<String>,
    pub mixed_incompatible: bool,
    pub suggested_extra_packs: Vec<ExtraPackId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub config_version: u32,
    #[serde(default)]
    pub language: AppLanguage,
    pub prefer_gpu: bool,
    #[serde(default)]
    pub preferred_gpu_vendor: PreferredGpuVendor,
    pub prefer_managed_ffmpeg: bool,
    pub max_concurrent_gpu_jobs: usize,
    pub auto_close_on_success: bool,
    pub auto_close_delay_ms: u64,
    pub overwrite_existing: bool,
    #[serde(default)]
    pub installed_extras: Vec<ExtraPackId>,
    pub presets: Vec<Preset>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: 6,
            language: AppLanguage::System,
            prefer_gpu: true,
            preferred_gpu_vendor: PreferredGpuVendor::Auto,
            prefer_managed_ffmpeg: true,
            max_concurrent_gpu_jobs: 2,
            auto_close_on_success: true,
            auto_close_delay_ms: 1500,
            overwrite_existing: false,
            installed_extras: Vec::new(),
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
                    if cfg.config_version < 6 {
                        if cfg.config_version < 2 {
                            tracing::info!(
                                "Migrando config v{} -> v6 (presets padrao estilo FileConverter + imagem -> GIF)",
                                cfg.config_version
                            );
                            cfg.presets = default_presets();
                            let active = cfg.installed_extras.clone();
                            for pack in active {
                                cfg.activate_extra_pack(pack);
                            }
                        } else {
                            if cfg.config_version == 2 {
                                tracing::info!(
                                    "Migrando config v2 -> v6 (subpasta Alto/Medio/Baixo + novos formatos + imagem -> GIF)"
                                );
                                let tiered = low_quality_mp4_presets();
                                if let Some(pos) = cfg.presets.iter().position(|p| p.id == "to-mp4-low") {
                                    cfg.presets.splice(pos..=pos, tiered);
                                } else if !cfg.presets.iter().any(|p| p.id == "to-mp4-low-high") {
                                    let insert_at = cfg
                                        .presets
                                        .iter()
                                        .position(|p| p.id == "to-mp4")
                                        .map(|i| i + 1)
                                        .unwrap_or(cfg.presets.len());
                                    for (offset, preset) in tiered.into_iter().enumerate() {
                                        cfg.presets.insert(insert_at + offset, preset);
                                    }
                                }
                            }
                            if cfg.config_version < 4 {
                                merge_v4_input_extensions(&mut cfg.presets);
                            }
                            if cfg.config_version < 5 {
                                merge_v5_gif_image_inputs(&mut cfg.presets);
                            }
                            tracing::info!(
                                "Migrando config v{} -> v6 (movendo To Gif para abaixo de To Png/Webp/Avif/Jpg)",
                                cfg.config_version
                            );
                            reorder_gif_after_images(&mut cfg.presets);
                        }
                        cfg.config_version = 6;
                        let _ = cfg.save(paths);
                    }
                    return Ok(cfg);
                }
                Err(err) => {
                    tracing::warn!(
                        "Config invalida/legada em {} ({err}); recriando configuracao padrao v3",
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
        self.config_version = 6;
        self.presets = default_presets();
        let active = self.installed_extras.clone();
        for pack in active {
            self.activate_extra_pack(pack);
        }
    }

    pub fn activate_extra_pack(&mut self, pack: ExtraPackId) {
        if !self.installed_extras.contains(&pack) {
            self.installed_extras.push(pack);
        }
        for preset in extra_pack_presets(pack) {
            if !self.presets.iter().any(|p| p.id == preset.id) {
                self.presets.push(preset);
            }
        }
    }

    pub fn deactivate_extra_pack(&mut self, pack: ExtraPackId) {
        self.installed_extras.retain(|&p| p != pack);
        self.presets.retain(|p| p.extra_pack != Some(pack));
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

    pub fn analyze_batch_compatibility(&self, files: &[PathBuf]) -> BatchCompatibility<'_> {
        if files.is_empty() {
            return BatchCompatibility {
                compatible: Vec::new(),
                primary: Vec::new(),
                transforms: Vec::new(),
                input_extensions: Vec::new(),
                unsupported_extensions: Vec::new(),
                mixed_incompatible: false,
                suggested_extra_packs: Vec::new(),
            };
        }

        let mut input_extensions: Vec<String> = Vec::new();
        let mut has_no_extension = false;
        for f in files {
            match f.extension().and_then(|e| e.to_str()) {
                Some(ext) if !ext.is_empty() => {
                    let norm = ext.trim_start_matches('.').to_ascii_lowercase();
                    if !input_extensions.contains(&norm) {
                        input_extensions.push(norm);
                    }
                }
                _ => {
                    has_no_extension = true;
                }
            }
        }
        input_extensions.sort();

        let compatible: Vec<&Preset> = self
            .presets
            .iter()
            .filter(|p| p.enabled && files.iter().all(|f| p.matches_path(f)))
            .collect();

        let mut primary = Vec::new();
        let mut transforms = Vec::new();
        for &p in &compatible {
            if p.folder_path.is_empty() {
                primary.push(p);
            } else {
                transforms.push(p);
            }
        }

        let mut unsupported_extensions: Vec<String> = input_extensions
            .iter()
            .filter(|ext| {
                !self
                    .presets
                    .iter()
                    .any(|p| p.enabled && p.matches_extension(ext))
            })
            .cloned()
            .collect();
        if has_no_extension && !unsupported_extensions.iter().any(|e| e.is_empty()) {
            unsupported_extensions.push(String::new());
        }

        let mixed_incompatible =
            compatible.is_empty() && unsupported_extensions.is_empty() && !has_no_extension;

        let mut suggested_extra_packs = Vec::new();
        for ext in &unsupported_extensions {
            if ext.is_empty() {
                continue;
            }
            for &pack in ExtraPackId::ALL {
                if self.installed_extras.contains(&pack)
                    || suggested_extra_packs.contains(&pack)
                {
                    continue;
                }
                if extra_pack_presets(pack)
                    .iter()
                    .any(|p| p.matches_extension(ext))
                {
                    suggested_extra_packs.push(pack);
                }
            }
        }

        BatchCompatibility {
            compatible,
            primary,
            transforms,
            input_extensions,
            unsupported_extensions,
            mixed_incompatible,
            suggested_extra_packs,
        }
    }

    pub fn recommended_preset_for_batch(
        &self,
        files: &[PathBuf],
        current_id: &str,
    ) -> Option<String> {
        let compat = self.analyze_batch_compatibility(files);
        if compat.compatible.is_empty() {
            return None;
        }
        if compat.compatible.iter().any(|p| p.id == current_id) {
            return Some(current_id.to_string());
        }
        if compat.input_extensions.len() == 1 {
            let single = &compat.input_extensions[0];
            if let Some(p) = compat
                .primary
                .iter()
                .find(|p| !p.output_extension.eq_ignore_ascii_case(single))
            {
                return Some(p.id.clone());
            }
        }
        compat
            .primary
            .first()
            .or_else(|| compat.compatible.first())
            .map(|p| p.id.clone())
    }
}

pub fn all_known_input_groups() -> Vec<(&'static str, &'static [&'static str])> {
    vec![
        (
            "Video",
            &[
                "3gp", "3gpp", "avi", "bik", "flv", "m4v", "mkv", "mov", "mp4", "mpg", "mpeg",
                "mts", "ogv", "rm", "ts", "vob", "webm", "wmv",
            ],
        ),
        ("Animated Image", &["gif"]),
        (
            "Audio",
            &[
                "aac", "aiff", "alac", "ape", "cda", "flac", "m4a", "m4b", "mp3", "oga", "ogg",
                "opus", "wav", "wma",
            ],
        ),
        (
            "Image",
            &[
                "arw", "avif", "bmp", "cr2", "dds", "dng", "dns", "exr", "gif", "heic", "ico",
                "jfif", "jpeg", "jpg", "nef", "pdf", "png", "psd", "qoi", "raf", "svg", "tga",
                "tif", "tiff", "webp",
            ],
        ),
        (
            "Documents",
            &[
                "doc", "docx", "epub", "htm", "html", "md", "odp", "ods", "odt", "ppt", "pptx",
                "rst", "rtf", "tex", "txt", "xls", "xlsx",
            ],
        ),
        ("Data", &["csv", "json", "toml", "yaml", "yml"]),
        ("Archives", &["7z", "gz", "tar", "tgz", "zip"]),
    ]
}

fn merge_v4_input_extensions(presets: &mut [Preset]) {
    let push_missing = |list: &mut Vec<String>, extras: &[&str]| {
        for ext in extras {
            if !list.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                list.push((*ext).to_string());
            }
        }
    };
    for p in presets.iter_mut() {
        match p.category.as_str() {
            "Video" => push_missing(&mut p.input_extensions, &["3gpp", "bik", "rm", "vob"]),
            "Audio" => push_missing(
                &mut p.input_extensions,
                &["3gpp", "bik", "rm", "vob", "ape", "cda", "m4b", "oga"],
            ),
            "Image" => push_missing(
                &mut p.input_extensions,
                &[
                    "arw", "cr2", "dds", "dng", "dns", "exr", "nef", "pdf", "psd", "raf",
                ],
            ),
            "Document" if p.id == "extra-to-pdf" => push_missing(
                &mut p.input_extensions,
                &[
                    "arw", "avif", "cr2", "dds", "dng", "dns", "exr", "gif", "heic", "ico",
                    "jfif", "nef", "psd", "qoi", "raf", "svg", "tga", "tif", "tiff",
                ],
            ),
            _ => {}
        }
    }
}

fn merge_v5_gif_image_inputs(presets: &mut [Preset]) {
    let imgs = image_inputs();
    for p in presets.iter_mut() {
        if p.output_format == OutputFormat::Gif {
            for ext in &imgs {
                if !p.input_extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                    p.input_extensions.push(ext.clone());
                }
            }
        }
    }
}

fn reorder_gif_after_images(presets: &mut Vec<Preset>) {
    let gif_ids = ["to-gif", "to-gif-low"];
    let mut extracted = Vec::new();
    let mut i = 0;
    while i < presets.len() {
        if gif_ids.contains(&presets[i].id.as_str()) {
            extracted.push(presets.remove(i));
        } else {
            i += 1;
        }
    }
    if extracted.is_empty() {
        return;
    }
    let anchor = presets
        .iter()
        .rposition(|p| {
            matches!(
                p.id.as_str(),
                "to-png" | "to-webp" | "to-avif" | "to-jpg" | "to-jpg-low" | "to-ico" | "to-bmp" | "to-tiff"
            )
        })
        .map(|idx| idx + 1)
        .unwrap_or(presets.len());
    for (offset, preset) in extracted.into_iter().enumerate() {
        presets.insert(anchor + offset, preset);
    }
}

fn video_inputs() -> Vec<String> {
    [
        "3gp", "3gpp", "avi", "bik", "flv", "gif", "m4v", "mkv", "mov", "mp4", "mpg", "mpeg",
        "mts", "ogv", "rm", "ts", "vob", "webm", "wmv",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn audio_inputs() -> Vec<String> {
    [
        "aac", "aiff", "alac", "ape", "cda", "flac", "m4a", "m4b", "mp3", "oga", "ogg", "opus",
        "wav", "wma",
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
        "arw", "avif", "bmp", "cr2", "dds", "dng", "dns", "exr", "gif", "heic", "ico", "jfif",
        "jpeg", "jpg", "nef", "pdf", "png", "psd", "qoi", "raf", "svg", "tga", "tif", "tiff",
        "webp",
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
            max_size_mb: None,
            filename_template: "(p)(f)".into(),
            post_action: PostConversionAction::None,
            output_suffix: None,
            extra_pack: None,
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
            max_size_mb: None,
            filename_template: "(p)(f)".into(),
            post_action: PostConversionAction::None,
            output_suffix: None,
            extra_pack: None,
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
            max_size_mb: None,
            filename_template: "(p)(f)".into(),
            post_action: PostConversionAction::None,
            output_suffix: None,
            extra_pack: None,
        })
    }

    fn extra(
        id: &str,
        name: &str,
        fmt: OutputFormat,
        pack: ExtraPackId,
        inputs: Vec<String>,
    ) -> Self {
        Self(Preset {
            id: id.into(),
            name: name.into(),
            folder_path: Vec::new(),
            category: fmt.category().into(),
            engine: fmt.default_engine(),
            enabled: true,
            input_extensions: inputs,
            output_extension: fmt.extension().into(),
            output_format: fmt,
            video_codec: VideoCodec::None,
            audio_enabled: false,
            audio_codec: AudioCodec::None,
            quality_percent: 85,
            encoding_speed: EncodingSpeed::Medium,
            scale_percent: 100,
            rotation: Rotation::None,
            allow_remux: false,
            audio_bitrate_kbps: None,
            target_fps: None,
            max_width: None,
            max_height: None,
            max_size_mb: None,
            filename_template: "(p)(f)".into(),
            post_action: PostConversionAction::None,
            output_suffix: None,
            extra_pack: Some(pack),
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
        self.0.max_width = None;
        self.0.max_height = None;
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

    fn with_image_inputs(mut self) -> Self {
        for ext in image_inputs() {
            if !self
                .0
                .input_extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&ext))
            {
                self.0.input_extensions.push(ext);
            }
        }
        self
    }

    fn build(self) -> Preset {
        self.0
    }
}

pub fn low_quality_mp4_presets() -> Vec<Preset> {
    vec![
        PresetBuilder::video("to-mp4-low-high", "Alto", OutputFormat::Mp4)
            .folder("To Mp4 (low quality)")
            .quality(18)
            .audio_kbps(64)
            .no_remux()
            .template("(p)(f)_low_alto")
            .build(),
        PresetBuilder::video("to-mp4-low-medium", "Medio", OutputFormat::Mp4)
            .folder("To Mp4 (low quality)")
            .quality(35)
            .audio_kbps(96)
            .no_remux()
            .template("(p)(f)_low_medio")
            .build(),
        PresetBuilder::video("to-mp4-low-light", "Baixo", OutputFormat::Mp4)
            .folder("To Mp4 (low quality)")
            .quality(55)
            .audio_kbps(128)
            .no_remux()
            .template("(p)(f)_low_baixo")
            .build(),
    ]
}

pub fn default_presets() -> Vec<Preset> {
    let mut presets = vec![
        // === Root Video & Audio (exact File Converter order) ===
        PresetBuilder::video("to-mkv", "To Mkv", OutputFormat::Mkv).build(),
        PresetBuilder::video("to-mp4", "To Mp4", OutputFormat::Mp4).build(),
    ];
    presets.extend(low_quality_mp4_presets());
    presets.extend(vec![
        PresetBuilder::video("to-webm", "To Webm", OutputFormat::Webm)
            .quality(70)
            .audio_kbps(128)
            .build(),
        PresetBuilder::video("to-ogv", "To Ogv", OutputFormat::Ogv)
            .quality(65)
            .audio_kbps(128)
            .build(),
        PresetBuilder::video("to-avi", "To Avi", OutputFormat::Avi).build(),
        // === Root Images (before To Gif so image context menu shows PNG/WebP/AVIF/JPG first) ===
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
        // === GIF (below main image formats, before Audio) ===
        PresetBuilder::video("to-gif", "To Gif", OutputFormat::Gif)
            .with_image_inputs()
            .build(),
        PresetBuilder::video("to-gif-low", "To Gif (low quality)", OutputFormat::Gif)
            .with_image_inputs()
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
            .with_image_inputs()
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
            .with_image_inputs()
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
    ]);
    presets
}

pub fn extra_pack_presets(pack: ExtraPackId) -> Vec<Preset> {
    match pack {
        ExtraPackId::DocumentsText => {
            let doc_inputs: Vec<String> = [
                "md", "txt", "html", "htm", "docx", "rtf", "odt", "epub", "rst", "tex",
            ]
            .into_iter()
            .map(String::from)
            .collect();
            vec![
                PresetBuilder::extra("extra-to-html", "To Html", OutputFormat::Html, pack, doc_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-docx", "To Docx", OutputFormat::Docx, pack, doc_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-md", "To Markdown", OutputFormat::Markdown, pack, doc_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-txt", "To Txt", OutputFormat::Txt, pack, doc_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-epub", "To Epub", OutputFormat::Epub, pack, doc_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-odt", "To Odt", OutputFormat::Odt, pack, doc_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-rtf", "To Rtf", OutputFormat::Rtf, pack, doc_inputs).build(),
            ]
        }
        ExtraPackId::DataStructured => {
            let data_inputs: Vec<String> = ["json", "yaml", "yml", "toml", "csv"]
                .into_iter()
                .map(String::from)
                .collect();
            vec![
                PresetBuilder::extra("extra-to-json", "To Json", OutputFormat::Json, pack, data_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-yaml", "To Yaml", OutputFormat::Yaml, pack, data_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-toml", "To Toml", OutputFormat::Toml, pack, data_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-csv", "To Csv", OutputFormat::Csv, pack, data_inputs).build(),
            ]
        }
        ExtraPackId::Archives => {
            let arch_inputs: Vec<String> = ["zip", "tar", "gz", "tgz", "7z"]
                .into_iter()
                .map(String::from)
                .collect();
            vec![
                PresetBuilder::extra("extra-to-zip", "To Zip", OutputFormat::Zip, pack, arch_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-targz", "To Tar.Gz", OutputFormat::TarGz, pack, arch_inputs.clone()).build(),
                PresetBuilder::extra("extra-to-7z", "To 7z", OutputFormat::SevenZ, pack, arch_inputs).build(),
            ]
        }
        ExtraPackId::OfficePdf => {
            let pdf_inputs: Vec<String> = [
                "docx", "doc", "xlsx", "xls", "pptx", "ppt", "odt", "ods", "odp", "rtf", "txt",
                "html", "arw", "avif", "bmp", "cr2", "dds", "dng", "dns", "exr", "gif", "heic",
                "ico", "jfif", "jpeg", "jpg", "nef", "png", "psd", "qoi", "raf", "svg", "tga",
                "tif", "tiff", "webp",
            ]
            .into_iter()
            .map(String::from)
            .collect();
            let doc_office_inputs: Vec<String> = ["doc", "odt", "rtf", "txt"]
                .into_iter()
                .map(String::from)
                .collect();
            let sheet_inputs: Vec<String> = ["ods", "csv", "xls"]
                .into_iter()
                .map(String::from)
                .collect();
            let slide_inputs: Vec<String> = ["odp", "ppt"]
                .into_iter()
                .map(String::from)
                .collect();

            vec![
                PresetBuilder::extra("extra-to-pdf", "To Pdf", OutputFormat::Pdf, pack, pdf_inputs).build(),
                PresetBuilder::extra("extra-office-docx", "To Docx (Office)", OutputFormat::Docx, pack, doc_office_inputs).build(),
                PresetBuilder::extra("extra-office-xlsx", "To Xlsx", OutputFormat::Xlsx, pack, sheet_inputs).build(),
                PresetBuilder::extra("extra-office-pptx", "To Pptx", OutputFormat::Pptx, pack, slide_inputs).build(),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_only_allows_image_and_gif_presets() {
        let cfg = AppConfig::default();
        let files = vec![PathBuf::from("photo.png")];
        let compat = cfg.analyze_batch_compatibility(&files);

        assert!(!compat.compatible.is_empty());
        assert!(!compat.mixed_incompatible);
        assert!(compat.unsupported_extensions.is_empty());
        for p in &compat.compatible {
            assert!(
                p.category == "Image" || p.output_format == OutputFormat::Gif,
                "Unexpected preset {} for PNG input",
                p.id
            );
            assert_ne!(p.output_format, OutputFormat::Mp3);
            assert_ne!(p.output_format, OutputFormat::Mp4);
            assert_ne!(p.output_format, OutputFormat::Wav);
        }
    }

    #[test]
    fn mp3_only_allows_audio_presets() {
        let cfg = AppConfig::default();
        let files = vec![PathBuf::from("track.mp3")];
        let compat = cfg.analyze_batch_compatibility(&files);

        assert!(!compat.compatible.is_empty());
        for p in &compat.compatible {
            assert_eq!(p.category, "Audio", "Unexpected preset {} for MP3", p.id);
        }
    }

    #[test]
    fn mp4_allows_video_and_audio_presets_only() {
        let cfg = AppConfig::default();
        let files = vec![PathBuf::from("clip.mp4")];
        let compat = cfg.analyze_batch_compatibility(&files);

        assert!(!compat.compatible.is_empty());
        assert!(compat.compatible.iter().any(|p| p.category == "Video"));
        assert!(compat.compatible.iter().any(|p| p.category == "Audio"));
        assert!(!compat.compatible.iter().any(|p| p.category == "Image"));
    }

    #[test]
    fn multiple_images_share_image_formats() {
        let cfg = AppConfig::default();
        let files = vec![PathBuf::from("a.png"), PathBuf::from("b.jpg")];
        let compat = cfg.analyze_batch_compatibility(&files);

        assert!(!compat.compatible.is_empty());
        assert_eq!(compat.input_extensions, vec!["jpg", "png"]);
        assert!(!compat.mixed_incompatible);
        assert!(compat.compatible.iter().any(|p| p.id == "to-webp"));
        assert!(!compat.compatible.iter().any(|p| p.id == "to-mp3"));
    }

    #[test]
    fn mixed_incompatible_batch_reports_flag() {
        let cfg = AppConfig::default();
        let files = vec![PathBuf::from("a.png"), PathBuf::from("b.mp3")];
        let compat = cfg.analyze_batch_compatibility(&files);

        assert!(compat.compatible.is_empty());
        assert!(compat.unsupported_extensions.is_empty());
        assert!(compat.mixed_incompatible);
    }

    #[test]
    fn unsupported_docx_suggests_extra_packs() {
        let cfg = AppConfig::default();
        let files = vec![PathBuf::from("doc.docx")];
        let compat = cfg.analyze_batch_compatibility(&files);

        assert!(compat.compatible.is_empty());
        assert_eq!(compat.unsupported_extensions, vec!["docx"]);
        assert!(!compat.mixed_incompatible);
        assert!(compat
            .suggested_extra_packs
            .contains(&ExtraPackId::DocumentsText));
        assert!(compat
            .suggested_extra_packs
            .contains(&ExtraPackId::OfficePdf));
    }

    #[test]
    fn recommended_preset_skips_same_extension_for_single_png() {
        let cfg = AppConfig::default();
        let files = vec![PathBuf::from("photo.png")];
        let rec = cfg.recommended_preset_for_batch(&files, "to-mp4");
        assert_eq!(rec.as_deref(), Some("to-webp"));
    }

    #[test]
    fn language_resolution_respects_system_and_override() {
        assert_eq!(
            AppLanguage::System.resolve_with_system(Some("pt-BR")),
            ResolvedLanguage::PtBr
        );
        assert_eq!(
            AppLanguage::System.resolve_with_system(Some("pt")),
            ResolvedLanguage::PtBr
        );
        assert_eq!(
            AppLanguage::System.resolve_with_system(Some("en-US")),
            ResolvedLanguage::En
        );
        assert_eq!(
            AppLanguage::System.resolve_with_system(None),
            ResolvedLanguage::En
        );
        assert_eq!(
            AppLanguage::PtBr.resolve_with_system(Some("en-US")),
            ResolvedLanguage::PtBr
        );
        assert_eq!(
            AppLanguage::En.resolve_with_system(Some("pt-BR")),
            ResolvedLanguage::En
        );
    }
}
