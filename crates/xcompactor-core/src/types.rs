use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileCategory {
    Video,
    Image,
    Audio,
    Pdf,
    Document,
    Archive,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionPreset {
    Lossless,
    VisuallyLossless,
    Balanced,
    HighCompression,
    Extreme,
    TargetSize,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoContainer {
    Same,
    Mp4,
    Mkv,
    Webm,
    Mov,
    Gif,
    Avi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    Auto,
    H264,
    H265,
    Av1,
    Vp9,
    Copy,
    Gif,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HwAccel {
    Auto,
    Cpu,
    Nvenc,
    Amf,
    Qsv,
    Vaapi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoRateMode {
    Crf,
    TargetSizeMb,
    BitrateKbps,
    Lossless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoSpeedPreset {
    Ultrafast,
    Superfast,
    Veryfast,
    Faster,
    Fast,
    Medium,
    Slow,
    Slower,
    Veryslow,
}

impl VideoSpeedPreset {
    pub fn as_x264_str(&self) -> &'static str {
        match self {
            Self::Ultrafast => "ultrafast",
            Self::Superfast => "superfast",
            Self::Veryfast => "veryfast",
            Self::Faster => "faster",
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
            Self::Slower => "slower",
            Self::Veryslow => "veryslow",
        }
    }

    pub fn as_svtav1_preset(&self) -> u8 {
        match self {
            Self::Ultrafast => 12,
            Self::Superfast => 11,
            Self::Veryfast => 10,
            Self::Faster => 9,
            Self::Fast => 8,
            Self::Medium => 6,
            Self::Slow => 5,
            Self::Slower => 4,
            Self::Veryslow => 3,
        }
    }

    pub fn as_vpx_cpu_used(&self) -> i8 {
        match self {
            Self::Ultrafast => 5,
            Self::Superfast => 4,
            Self::Veryfast => 4,
            Self::Faster => 3,
            Self::Fast => 3,
            Self::Medium => 2,
            Self::Slow => 1,
            Self::Slower => 1,
            Self::Veryslow => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoPixelFormat {
    Original,
    Yuv420p,
    Yuv420p10le,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoResolution {
    Original,
    #[serde(rename = "2160p")]
    P2160,
    #[serde(rename = "1440p")]
    P1440,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "480p")]
    P480,
    #[serde(rename = "360p")]
    P360,
    Custom,
}

impl VideoResolution {
    pub fn max_height(&self) -> Option<u32> {
        match self {
            Self::P2160 => Some(2160),
            Self::P1440 => Some(1440),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
            Self::P360 => Some(360),
            Self::Original | Self::Custom => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFps {
    Original,
    #[serde(rename = "60")]
    Fps60,
    #[serde(rename = "30")]
    Fps30,
    #[serde(rename = "24")]
    Fps24,
    #[serde(rename = "15")]
    Fps15,
}

impl VideoFps {
    pub fn value(&self) -> Option<u32> {
        match self {
            Self::Fps60 => Some(60),
            Self::Fps30 => Some(30),
            Self::Fps24 => Some(24),
            Self::Fps15 => Some(15),
            Self::Original => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoAudioCodec {
    Copy,
    Aac,
    Opus,
    Mp3,
    Flac,
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    pub container: VideoContainer,
    pub codec: VideoCodec,
    pub hw_accel: HwAccel,
    pub rate_mode: VideoRateMode,
    pub crf: u8,
    pub target_size_mb: f64,
    pub bitrate_kbps: u32,
    pub speed_preset: VideoSpeedPreset,
    pub pixel_format: VideoPixelFormat,
    pub resolution: VideoResolution,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub fps: VideoFps,
    pub audio_codec: VideoAudioCodec,
    pub audio_bitrate_kbps: u32,
    pub strip_metadata: bool,
    pub faststart: bool,
    pub two_pass: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            container: VideoContainer::Mp4,
            codec: VideoCodec::H265,
            hw_accel: HwAccel::Auto,
            rate_mode: VideoRateMode::Crf,
            crf: 26,
            target_size_mb: 10.0,
            bitrate_kbps: 2500,
            speed_preset: VideoSpeedPreset::Medium,
            pixel_format: VideoPixelFormat::Yuv420p,
            resolution: VideoResolution::Original,
            custom_width: None,
            custom_height: None,
            fps: VideoFps::Original,
            audio_codec: VideoAudioCodec::Aac,
            audio_bitrate_kbps: 128,
            strip_metadata: true,
            faststart: true,
            two_pass: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageOutputFormat {
    Same,
    Png,
    Png8,
    Jpeg,
    Webp,
    Avif,
    Bmp,
    Tiff,
    Ico,
    Qoi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromaSubsampling {
    #[serde(rename = "444")]
    S444,
    #[serde(rename = "422")]
    S422,
    #[serde(rename = "420")]
    S420,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageResizeMode {
    None,
    Percentage,
    MaxDimensions,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageSettings {
    pub format: ImageOutputFormat,
    pub lossless: bool,
    pub quality: u8,
    pub oxipng_level: u8,
    pub zopfli: bool,
    pub progressive_jpeg: bool,
    pub chroma_subsampling: ChromaSubsampling,
    pub avif_speed: u8,
    pub resize_mode: ImageResizeMode,
    pub scale_percent: u8,
    pub max_width: u32,
    pub max_height: u32,
    pub grayscale: bool,
    pub strip_metadata: bool,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            format: ImageOutputFormat::Webp,
            lossless: false,
            quality: 80,
            oxipng_level: 3,
            zopfli: false,
            progressive_jpeg: true,
            chroma_subsampling: ChromaSubsampling::S420,
            avif_speed: 6,
            resize_mode: ImageResizeMode::None,
            scale_percent: 100,
            max_width: 1920,
            max_height: 1080,
            grayscale: false,
            strip_metadata: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioOutputFormat {
    Same,
    Opus,
    Mp3,
    Aac,
    Flac,
    Ogg,
    Wav,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioChannels {
    Original,
    Mono,
    Stereo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioSampleRate {
    Original,
    #[serde(rename = "48000")]
    Hz48000,
    #[serde(rename = "44100")]
    Hz44100,
    #[serde(rename = "24000")]
    Hz24000,
}

impl AudioSampleRate {
    pub fn value(&self) -> Option<u32> {
        match self {
            Self::Hz48000 => Some(48000),
            Self::Hz44100 => Some(44100),
            Self::Hz24000 => Some(24000),
            Self::Original => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub format: AudioOutputFormat,
    pub bitrate_kbps: u32,
    pub flac_level: u8,
    pub channels: AudioChannels,
    pub sample_rate: AudioSampleRate,
    pub strip_metadata: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            format: AudioOutputFormat::Opus,
            bitrate_kbps: 128,
            flac_level: 8,
            channels: AudioChannels::Original,
            sample_rate: AudioSampleRate::Original,
            strip_metadata: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfMode {
    Lossless,
    Balanced,
    High,
    Extreme,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PdfSettings {
    pub mode: PdfMode,
    pub image_quality: u8,
    pub max_image_dimension: u32,
    pub grayscale: bool,
    pub strip_metadata: bool,
    pub recompress_streams: bool,
}

impl Default for PdfSettings {
    fn default() -> Self {
        Self {
            mode: PdfMode::Balanced,
            image_quality: 70,
            max_image_dimension: 1600,
            grayscale: false,
            strip_metadata: true,
            recompress_streams: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocumentSettings {
    pub recompress_office_media: bool,
    pub image_quality: u8,
    pub max_image_dimension: u32,
    pub minify_svg_json: bool,
    pub zip_level: u8,
}

impl Default for DocumentSettings {
    fn default() -> Self {
        Self {
            recompress_office_media: true,
            image_quality: 75,
            max_image_dimension: 1600,
            minify_svg_json: true,
            zip_level: 9,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    Zst,
    Sevenz,
    Zip,
    Xz,
    Br,
    Gz,
    Bz2,
    TarZst,
    TarXz,
    TarGz,
}

impl ArchiveFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            Self::Zst => "zst",
            Self::Sevenz => "7z",
            Self::Zip => "zip",
            Self::Xz => "xz",
            Self::Br => "br",
            Self::Gz => "gz",
            Self::Bz2 => "bz2",
            Self::TarZst => "tar.zst",
            Self::TarXz => "tar.xz",
            Self::TarGz => "tar.gz",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZipMethod {
    Deflate,
    Bzip2,
    Zstd,
    Store,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveBundleMode {
    Individual,
    SingleArchive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchiveSettings {
    pub format: ArchiveFormat,
    pub level: u8,
    pub zip_method: ZipMethod,
    pub bundle_mode: ArchiveBundleMode,
    pub bundle_name: String,
    pub extract_mode: bool,
}

impl Default for ArchiveSettings {
    fn default() -> Self {
        Self {
            format: ArchiveFormat::Zst,
            level: 9,
            zip_method: ZipMethod::Zstd,
            bundle_mode: ArchiveBundleMode::Individual,
            bundle_name: "xcompactor-bundle".to_string(),
            extract_mode: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompressionConfig {
    pub preset: CompressionPreset,
    pub video: VideoSettings,
    pub image: ImageSettings,
    pub audio: AudioSettings,
    pub pdf: PdfSettings,
    pub document: DocumentSettings,
    pub archive: ArchiveSettings,
    pub keep_smaller_only: bool,
    pub preserve_structure: bool,
    pub overwrite: bool,
    pub output_suffix: String,
    pub output_dir: Option<String>,
    pub concurrency: usize,
    pub force_archive_all: bool,
    pub size_limit_enabled: bool,
    pub max_size_mb: f64,
}

impl Default for CompressionConfig {
    fn default() -> Self {
        Self {
            preset: CompressionPreset::Balanced,
            video: VideoSettings::default(),
            image: ImageSettings::default(),
            audio: AudioSettings::default(),
            pdf: PdfSettings::default(),
            document: DocumentSettings::default(),
            archive: ArchiveSettings::default(),
            keep_smaller_only: true,
            preserve_structure: false,
            overwrite: false,
            output_suffix: "_xc".to_string(),
            output_dir: None,
            concurrency: 0,
            force_archive_all: false,
            size_limit_enabled: false,
            max_size_mb: 10.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MediaProbeInfo {
    pub duration_secs: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub bitrate_bps: Option<u64>,
    pub format_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: String,
    pub path: String,
    pub name: String,
    pub extension: String,
    pub size_bytes: u64,
    pub category: FileCategory,
    pub probe: Option<MediaProbeInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchItemInput {
    pub id: String,
    pub path: String,
    pub override_config: Option<CompressionConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Done,
    SkippedKeptOriginal,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobProgress {
    pub id: String,
    pub status: JobStatus,
    pub percent: f64,
    pub stage: String,
    pub speed: Option<String>,
    pub eta_secs: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResult {
    pub id: String,
    pub input_path: String,
    pub output_path: Option<String>,
    pub status: JobStatus,
    pub original_size: u64,
    pub compressed_size: u64,
    pub saved_bytes: i64,
    pub saved_percent: f64,
    pub elapsed_ms: u64,
    pub message: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchSummary {
    pub total_files: usize,
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub total_original_size: u64,
    pub total_compressed_size: u64,
    pub total_saved_bytes: i64,
    pub total_saved_percent: f64,
    pub elapsed_ms: u64,
    pub results: Vec<JobResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemCapabilities {
    pub cpu_count: usize,
    pub os: String,
    pub is_mobile: bool,
    pub ffmpeg_available: bool,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub available_video_encoders: Vec<String>,
    pub available_audio_encoders: Vec<String>,
    pub available_hw_accels: Vec<String>,
    pub encoder_flags: HashMap<String, bool>,
}
