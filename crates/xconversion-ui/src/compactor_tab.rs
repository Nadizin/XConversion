use iced::widget::{
    button, checkbox, column, container, horizontal_rule, pick_list, progress_bar, row, slider,
    text, text_input, toggler, Space,
};
use iced::{Alignment, Color, Element, Length, Task};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use xcompactor_core::{
    config_for_preset, detect_category, run_batch, types::*, BatchCallbacks, BatchCancelHandle,
};
use xconversion_core::converter::format_bytes;

use crate::theme;

const PROGRESS_THROTTLE: Duration = Duration::from_millis(80);

const MODES: [(CompressionPreset, &str, &str); 6] = [
    (CompressionPreset::Lossless, "Sem perda", "Zero perda"),
    (CompressionPreset::VisuallyLossless, "Visual intacto", "Alta fidelidade"),
    (CompressionPreset::Balanced, "Equilibrado", "Uso geral"),
    (CompressionPreset::HighCompression, "Alta", "Bem menor"),
    (CompressionPreset::Extreme, "Agressivo", "Redução máxima"),
    (CompressionPreset::Custom, "Manual", "Por parametro"),
];

const SIZE_LIMIT_ROW1: [(f64, &str); 3] = [
    (8.0, "8 MB Discord"),
    (10.0, "10 MB"),
    (16.0, "16 MB WhatsApp"),
];
const SIZE_LIMIT_ROW2: [(f64, &str); 2] = [(25.0, "25 MB Email"), (50.0, "50 MB")];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Opt<T: Copy + PartialEq> {
    val: T,
    label: &'static str,
}

impl<T: Copy + PartialEq> std::fmt::Display for Opt<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

const VIDEO_CONTAINERS: &[Opt<VideoContainer>] = &[
    Opt { val: VideoContainer::Same, label: "Mesmo" },
    Opt { val: VideoContainer::Mp4, label: "MP4" },
    Opt { val: VideoContainer::Mkv, label: "MKV" },
    Opt { val: VideoContainer::Webm, label: "WebM" },
    Opt { val: VideoContainer::Mov, label: "MOV" },
    Opt { val: VideoContainer::Avi, label: "AVI" },
    Opt { val: VideoContainer::Gif, label: "GIF" },
];

const VIDEO_CODECS: &[Opt<VideoCodec>] = &[
    Opt { val: VideoCodec::Auto, label: "Auto (H.264)" },
    Opt { val: VideoCodec::H264, label: "H.264 (AVC)" },
    Opt { val: VideoCodec::H265, label: "H.265 (HEVC)" },
    Opt { val: VideoCodec::Av1, label: "AV1 (SVT-AV1)" },
    Opt { val: VideoCodec::Vp9, label: "VP9" },
    Opt { val: VideoCodec::Copy, label: "Copiar (Remux)" },
    Opt { val: VideoCodec::Gif, label: "GIF (palette)" },
];

const VIDEO_RATE_MODES: &[Opt<VideoRateMode>] = &[
    Opt { val: VideoRateMode::Crf, label: "Qualidade (CRF)" },
    Opt { val: VideoRateMode::BitrateKbps, label: "Bitrate (kbps)" },
    Opt { val: VideoRateMode::Lossless, label: "Sem perda" },
];

const VIDEO_RESOLUTIONS: &[Opt<VideoResolution>] = &[
    Opt { val: VideoResolution::Original, label: "Original" },
    Opt { val: VideoResolution::P2160, label: "4K (2160p)" },
    Opt { val: VideoResolution::P1440, label: "1440p" },
    Opt { val: VideoResolution::P1080, label: "1080p" },
    Opt { val: VideoResolution::P720, label: "720p" },
    Opt { val: VideoResolution::P480, label: "480p" },
    Opt { val: VideoResolution::P360, label: "360p" },
    Opt { val: VideoResolution::Custom, label: "Personalizada" },
];

const HW_ACCELS: &[Opt<HwAccel>] = &[
    Opt { val: HwAccel::Auto, label: "Auto" },
    Opt { val: HwAccel::Cpu, label: "CPU" },
    Opt { val: HwAccel::Nvenc, label: "NVIDIA NVENC" },
    Opt { val: HwAccel::Amf, label: "AMD AMF" },
    Opt { val: HwAccel::Qsv, label: "Intel QSV" },
    Opt { val: HwAccel::Vaapi, label: "VAAPI (Linux)" },
];

const VIDEO_SPEEDS: &[Opt<VideoSpeedPreset>] = &[
    Opt { val: VideoSpeedPreset::Ultrafast, label: "ultrafast" },
    Opt { val: VideoSpeedPreset::Superfast, label: "superfast" },
    Opt { val: VideoSpeedPreset::Veryfast, label: "veryfast" },
    Opt { val: VideoSpeedPreset::Faster, label: "faster" },
    Opt { val: VideoSpeedPreset::Fast, label: "fast" },
    Opt { val: VideoSpeedPreset::Medium, label: "medium" },
    Opt { val: VideoSpeedPreset::Slow, label: "slow" },
    Opt { val: VideoSpeedPreset::Slower, label: "slower" },
    Opt { val: VideoSpeedPreset::Veryslow, label: "veryslow" },
];

const VIDEO_FPS: &[Opt<VideoFps>] = &[
    Opt { val: VideoFps::Original, label: "Original" },
    Opt { val: VideoFps::Fps60, label: "60 fps" },
    Opt { val: VideoFps::Fps30, label: "30 fps" },
    Opt { val: VideoFps::Fps24, label: "24 fps" },
    Opt { val: VideoFps::Fps15, label: "15 fps" },
];

const VIDEO_PIX_FMTS: &[Opt<VideoPixelFormat>] = &[
    Opt { val: VideoPixelFormat::Original, label: "Original" },
    Opt { val: VideoPixelFormat::Yuv420p, label: "8-bit (yuv420p)" },
    Opt { val: VideoPixelFormat::Yuv420p10le, label: "10-bit (yuv420p10le)" },
];

const VIDEO_AUDIO_CODECS: &[Opt<VideoAudioCodec>] = &[
    Opt { val: VideoAudioCodec::Copy, label: "Copiar" },
    Opt { val: VideoAudioCodec::Aac, label: "AAC" },
    Opt { val: VideoAudioCodec::Opus, label: "Opus" },
    Opt { val: VideoAudioCodec::Mp3, label: "MP3" },
    Opt { val: VideoAudioCodec::Flac, label: "FLAC" },
    Opt { val: VideoAudioCodec::None, label: "Remover áudio" },
];

const VIDEO_AUDIO_BITRATES: &[Opt<u32>] = &[
    Opt { val: 64, label: "64k" },
    Opt { val: 96, label: "96k" },
    Opt { val: 128, label: "128k" },
    Opt { val: 160, label: "160k" },
    Opt { val: 192, label: "192k" },
    Opt { val: 256, label: "256k" },
    Opt { val: 320, label: "320k" },
];

const IMAGE_FORMATS: &[Opt<ImageOutputFormat>] = &[
    Opt { val: ImageOutputFormat::Same, label: "Mesmo" },
    Opt { val: ImageOutputFormat::Webp, label: "WebP" },
    Opt { val: ImageOutputFormat::Avif, label: "AVIF" },
    Opt { val: ImageOutputFormat::Jpeg, label: "JPEG" },
    Opt { val: ImageOutputFormat::Png, label: "PNG" },
    Opt { val: ImageOutputFormat::Png8, label: "PNG-8 (quantizado)" },
    Opt { val: ImageOutputFormat::Qoi, label: "QOI" },
    Opt { val: ImageOutputFormat::Tiff, label: "TIFF" },
    Opt { val: ImageOutputFormat::Bmp, label: "BMP" },
    Opt { val: ImageOutputFormat::Ico, label: "ICO" },
];

const IMAGE_RESIZE_MODES: &[Opt<ImageResizeMode>] = &[
    Opt { val: ImageResizeMode::None, label: "Manter original" },
    Opt { val: ImageResizeMode::Percentage, label: "Porcentagem" },
    Opt { val: ImageResizeMode::MaxDimensions, label: "Dimensão máxima" },
];

const OXIPNG_LEVELS: &[Opt<u8>] = &[
    Opt { val: 0, label: "0" },
    Opt { val: 1, label: "1" },
    Opt { val: 2, label: "2" },
    Opt { val: 3, label: "3" },
    Opt { val: 4, label: "4" },
    Opt { val: 5, label: "5" },
    Opt { val: 6, label: "6" },
];

const AVIF_SPEEDS: &[Opt<u8>] = &[
    Opt { val: 1, label: "1" },
    Opt { val: 2, label: "2" },
    Opt { val: 3, label: "3" },
    Opt { val: 4, label: "4" },
    Opt { val: 5, label: "5" },
    Opt { val: 6, label: "6" },
    Opt { val: 7, label: "7" },
    Opt { val: 8, label: "8" },
    Opt { val: 9, label: "9" },
    Opt { val: 10, label: "10" },
];

const AUDIO_FORMATS: &[Opt<AudioOutputFormat>] = &[
    Opt { val: AudioOutputFormat::Same, label: "Mesmo" },
    Opt { val: AudioOutputFormat::Opus, label: "Opus" },
    Opt { val: AudioOutputFormat::Mp3, label: "MP3" },
    Opt { val: AudioOutputFormat::Aac, label: "AAC (M4A)" },
    Opt { val: AudioOutputFormat::Flac, label: "FLAC (lossless)" },
    Opt { val: AudioOutputFormat::Ogg, label: "OGG Vorbis" },
    Opt { val: AudioOutputFormat::Wav, label: "WAV" },
];

const AUDIO_BITRATES: &[Opt<u32>] = &[
    Opt { val: 32, label: "32 kbps" },
    Opt { val: 48, label: "48 kbps" },
    Opt { val: 64, label: "64 kbps" },
    Opt { val: 96, label: "96 kbps" },
    Opt { val: 128, label: "128 kbps" },
    Opt { val: 160, label: "160 kbps" },
    Opt { val: 192, label: "192 kbps" },
    Opt { val: 256, label: "256 kbps" },
    Opt { val: 320, label: "320 kbps" },
];

const AUDIO_CHANNELS: &[Opt<AudioChannels>] = &[
    Opt { val: AudioChannels::Original, label: "Original" },
    Opt { val: AudioChannels::Mono, label: "Mono" },
    Opt { val: AudioChannels::Stereo, label: "Stereo" },
];

const AUDIO_SAMPLE_RATES: &[Opt<AudioSampleRate>] = &[
    Opt { val: AudioSampleRate::Original, label: "Original" },
    Opt { val: AudioSampleRate::Hz48000, label: "48 kHz" },
    Opt { val: AudioSampleRate::Hz44100, label: "44.1 kHz" },
    Opt { val: AudioSampleRate::Hz24000, label: "24 kHz" },
];

const PDF_MODES: &[Opt<PdfMode>] = &[
    Opt { val: PdfMode::Lossless, label: "Sem perda (streams)" },
    Opt { val: PdfMode::Balanced, label: "Equilibrado (72%)" },
    Opt { val: PdfMode::High, label: "Alta (52%)" },
    Opt { val: PdfMode::Extreme, label: "Agressivo (30% P&B)" },
    Opt { val: PdfMode::Custom, label: "Manual" },
];

const ARCHIVE_FORMATS: &[Opt<ArchiveFormat>] = &[
    Opt { val: ArchiveFormat::Zst, label: "Zstandard (.zst)" },
    Opt { val: ArchiveFormat::Sevenz, label: "7-Zip LZMA2 (.7z)" },
    Opt { val: ArchiveFormat::Zip, label: "ZIP (.zip)" },
    Opt { val: ArchiveFormat::Xz, label: "XZ / LZMA (.xz)" },
    Opt { val: ArchiveFormat::Br, label: "Brotli (.br)" },
    Opt { val: ArchiveFormat::Gz, label: "Gzip (.gz)" },
    Opt { val: ArchiveFormat::Bz2, label: "BZip2 (.bz2)" },
    Opt { val: ArchiveFormat::TarZst, label: "TAR + Zstd (.tar.zst)" },
    Opt { val: ArchiveFormat::TarXz, label: "TAR + XZ (.tar.xz)" },
    Opt { val: ArchiveFormat::TarGz, label: "TAR + Gzip (.tar.gz)" },
];

const ZIP_METHODS: &[Opt<ZipMethod>] = &[
    Opt { val: ZipMethod::Zstd, label: "Zstd" },
    Opt { val: ZipMethod::Deflate, label: "Deflate" },
    Opt { val: ZipMethod::Bzip2, label: "BZip2" },
    Opt { val: ZipMethod::Store, label: "Store" },
];

const ARCHIVE_BUNDLE_MODES: &[Opt<ArchiveBundleMode>] = &[
    Opt { val: ArchiveBundleMode::Individual, label: "Um por arquivo" },
    Opt { val: ArchiveBundleMode::SingleArchive, label: "Pacote único" },
];

#[derive(Debug, Clone)]
pub enum CompactorSignal {
    Progress(JobProgress),
    ItemDone(JobResult),
    BatchDone(BatchSummary),
}

fn job_status_discriminant(status: &JobStatus) -> u8 {
    match status {
        JobStatus::Queued => 0,
        JobStatus::Running => 1,
        JobStatus::Done => 2,
        JobStatus::SkippedKeptOriginal => 3,
        JobStatus::Cancelled => 4,
        JobStatus::Error => 5,
    }
}

struct ChannelCallbacks {
    tx: mpsc::UnboundedSender<CompactorSignal>,
    last_sent: Mutex<HashMap<String, (Instant, u8)>>,
}

impl ChannelCallbacks {
    fn new(tx: mpsc::UnboundedSender<CompactorSignal>) -> Self {
        Self {
            tx,
            last_sent: Mutex::new(HashMap::new()),
        }
    }
}

impl BatchCallbacks for ChannelCallbacks {
    fn on_progress(&self, progress: JobProgress) {
        let status_code = job_status_discriminant(&progress.status);
        let force = progress.percent >= 100.0;
        let should_send = if force {
            if let Ok(mut guard) = self.last_sent.lock() {
                guard.insert(progress.id.clone(), (Instant::now(), status_code));
            }
            true
        } else if let Ok(mut guard) = self.last_sent.lock() {
            let now = Instant::now();
            match guard.get_mut(&progress.id) {
                Some((prev_time, prev_status)) => {
                    if *prev_status != status_code
                        || now.duration_since(*prev_time) >= PROGRESS_THROTTLE
                    {
                        *prev_time = now;
                        *prev_status = status_code;
                        true
                    } else {
                        false
                    }
                }
                None => {
                    guard.insert(progress.id.clone(), (now, status_code));
                    true
                }
            }
        } else {
            true
        };

        if should_send {
            let _ = self.tx.send(CompactorSignal::Progress(progress));
        }
    }

    fn on_item_done(&self, result: JobResult) {
        if let Ok(mut guard) = self.last_sent.lock() {
            guard.remove(&result.id);
        }
        let _ = self.tx.send(CompactorSignal::ItemDone(result));
    }
}

#[derive(Debug, Clone)]
pub enum CompactorMsg {
    PickFiles,
    PickFolder,
    PathDropped(PathBuf),
    FilesLoaded(Vec<(PathBuf, u64)>),
    RemoveItem(String),
    ClearQueue,
    SelectCategory(FileCategory),
    SelectPreset(CompressionPreset),
    ToggleSizeLimit(bool),
    SetMaxSizeMb(f64),
    MaxSizeInput(String),
    // Accordions
    ToggleVideoAdvanced,
    ToggleImageAdvanced,
    ToggleOutputOptions,
    // Video
    VideoContainer(VideoContainer),
    VideoCodec(VideoCodec),
    VideoRateMode(VideoRateMode),
    VideoResolution(VideoResolution),
    VideoCustomWidth(String),
    VideoCustomHeight(String),
    VideoCrf(u8),
    VideoBitrate(String),
    VideoHwAccel(HwAccel),
    VideoSpeed(VideoSpeedPreset),
    VideoFps(VideoFps),
    VideoPixFmt(VideoPixelFormat),
    VideoAudioCodec(VideoAudioCodec),
    VideoAudioBitrate(u32),
    VideoTwoPass(bool),
    VideoFaststart(bool),
    VideoStripMetadata(bool),
    // Image
    ImageFormat(ImageOutputFormat),
    ImageLossless(bool),
    ImageQuality(u8),
    ImageOxiLevel(u8),
    ImageAvifSpeed(u8),
    ImageResizeMode(ImageResizeMode),
    ImageScalePercent(u8),
    ImageMaxWidth(String),
    ImageMaxHeight(String),
    ImageZopfli(bool),
    ImageProgressive(bool),
    ImageGrayscale(bool),
    ImageStripMetadata(bool),
    // Audio
    AudioFormat(AudioOutputFormat),
    AudioBitrate(u32),
    AudioChannels(AudioChannels),
    AudioSampleRate(AudioSampleRate),
    AudioStripMetadata(bool),
    // PDF
    PdfMode(PdfMode),
    PdfQuality(u8),
    PdfMaxDim(String),
    PdfGrayscale(bool),
    PdfStripMetadata(bool),
    // Document
    DocRecompressMedia(bool),
    DocMinify(bool),
    DocQuality(u8),
    // Archive
    ArchiveFormat(ArchiveFormat),
    ArchiveLevel(u8),
    ArchiveZipMethod(ZipMethod),
    ToggleForceArchive(bool),
    ArchiveExtractMode(bool),
    ArchiveBundleMode(ArchiveBundleMode),
    ArchiveBundleName(String),
    // Output
    ToggleKeepSmaller(bool),
    ToggleOverwrite(bool),
    SuffixChanged(String),
    PickOutputDir,
    OutputDirPicked(Option<PathBuf>),
    ClearOutputDir,
    // Actions
    OpenOutputFolder(PathBuf),
    SendToConverter(PathBuf),
    // Run
    Start,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct CompactorItem {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub category: FileCategory,
    pub size_bytes: u64,
    pub status: JobStatus,
    pub percent: f64,
    pub stage: String,
    pub speed: Option<String>,
    pub output_path: Option<PathBuf>,
    pub output_size: Option<u64>,
    pub saved_percent: Option<f64>,
    pub error: Option<String>,
}

pub struct CompactorState {
    pub config: CompressionConfig,
    pub active_category: FileCategory,
    pub queue: Vec<CompactorItem>,
    pub is_running: bool,
    pub cancel_handle: Option<BatchCancelHandle>,
    pub last_summary: Option<BatchSummary>,
    pub video_advanced_open: bool,
    pub image_advanced_open: bool,
    pub output_options_open: bool,
    pub max_size_text: String,
    pub video_bitrate_text: String,
    pub video_custom_w_text: String,
    pub video_custom_h_text: String,
    pub img_max_w_text: String,
    pub img_max_h_text: String,
    pub pdf_max_dim_text: String,
    pub tx: mpsc::UnboundedSender<CompactorSignal>,
    pub rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<CompactorSignal>>>,
}

impl Default for CompactorState {
    fn default() -> Self {
        let config = config_for_preset(CompressionPreset::Balanced);
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            max_size_text: format_mb(config.max_size_mb),
            video_bitrate_text: config.video.bitrate_kbps.to_string(),
            video_custom_w_text: config.video.custom_width.unwrap_or(1280).to_string(),
            video_custom_h_text: config.video.custom_height.unwrap_or(720).to_string(),
            img_max_w_text: config.image.max_width.to_string(),
            img_max_h_text: config.image.max_height.to_string(),
            pdf_max_dim_text: config.pdf.max_image_dimension.to_string(),
            config,
            active_category: FileCategory::Video,
            queue: Vec::new(),
            is_running: false,
            cancel_handle: None,
            last_summary: None,
            video_advanced_open: false,
            image_advanced_open: false,
            output_options_open: false,
            tx,
            rx: Arc::new(tokio::sync::Mutex::new(rx)),
        }
    }
}

impl CompactorState {
    pub fn add_entries(&mut self, entries: Vec<(PathBuf, u64)>) {
        for (p, size_bytes) in entries {
            if self.queue.iter().any(|item| item.path == p) {
                continue;
            }
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string());
            let category = detect_category(&p);
            self.queue.push(CompactorItem {
                id: uuid::Uuid::new_v4().to_string(),
                path: p,
                name,
                category,
                size_bytes,
                status: JobStatus::Queued,
                percent: 0.0,
                stage: "Na fila".into(),
                speed: None,
                output_path: None,
                output_size: None,
                saved_percent: None,
                error: None,
            });
        }
        if let Some(first) = self.queue.first() {
            if first.category != FileCategory::Other {
                self.active_category = first.category;
            }
        }
    }

    pub fn sync_texts_from_config(&mut self) {
        self.max_size_text = format_mb(self.config.max_size_mb);
        self.video_bitrate_text = self.config.video.bitrate_kbps.to_string();
        self.video_custom_w_text = self.config.video.custom_width.unwrap_or(1280).to_string();
        self.video_custom_h_text = self.config.video.custom_height.unwrap_or(720).to_string();
        self.img_max_w_text = self.config.image.max_width.to_string();
        self.img_max_h_text = self.config.image.max_height.to_string();
        self.pdf_max_dim_text = self.config.pdf.max_image_dimension.to_string();
    }

    pub fn apply_signal(&mut self, sig: CompactorSignal) -> Option<String> {
        match sig {
            CompactorSignal::Progress(prog) => {
                if let Some(item) = self.queue.iter_mut().find(|i| i.id == prog.id) {
                    item.status = prog.status;
                    item.percent = prog.percent;
                    item.stage = prog.stage;
                    item.speed = prog.speed;
                }
                None
            }
            CompactorSignal::ItemDone(res) => {
                if let Some(item) = self.queue.iter_mut().find(|i| i.id == res.id) {
                    item.status = res.status;
                    item.percent = 100.0;
                    item.output_path = res.output_path.map(PathBuf::from);
                    item.output_size = Some(res.compressed_size);
                    item.saved_percent = Some(res.saved_percent);
                    item.error = res.error;
                    item.stage = res.message.unwrap_or_else(|| "Concluído".into());
                    item.speed = None;
                }
                None
            }
            CompactorSignal::BatchDone(summary) => {
                self.is_running = false;
                self.cancel_handle = None;
                let saved = if summary.total_saved_bytes >= 0 {
                    format!(
                        "economizou {} ({:.1}%)",
                        format_bytes(summary.total_saved_bytes as u64),
                        summary.total_saved_percent
                    )
                } else {
                    "sem reducao liquida".into()
                };
                let banner = Some(format!(
                    "Compactação concluída: {} ok, {} mantidos, {} erros — {saved}.",
                    summary.succeeded, summary.skipped, summary.failed
                ));
                self.last_summary = Some(summary);
                banner
            }
        }
    }

    fn mark_custom(&mut self) {
        if self.config.preset != CompressionPreset::Custom {
            self.config.preset = CompressionPreset::Custom;
        }
    }

    pub fn update(
        &mut self,
        msg: CompactorMsg,
        ffmpeg_path: Option<PathBuf>,
        app_hw: HwAccel,
    ) -> (Task<CompactorMsg>, Option<String>) {
        match msg {
            CompactorMsg::PickFiles => {
                let task = Task::perform(
                    async {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Selecionar arquivos para compactar")
                            .pick_files()
                            .await;
                        let Some(handles) = picked else {
                            return Vec::new();
                        };
                        let paths: Vec<PathBuf> =
                            handles.into_iter().map(|h| h.path().to_path_buf()).collect();
                        tokio::task::spawn_blocking(move || {
                            paths
                                .into_iter()
                                .filter(|p| p.is_file())
                                .map(|p| {
                                    let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                                    (p, size)
                                })
                                .collect()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    CompactorMsg::FilesLoaded,
                );
                return (task, None);
            }
            CompactorMsg::PickFolder => {
                let task = Task::perform(
                    async {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Selecionar pasta para compactar")
                            .pick_folder()
                            .await;
                        let Some(handle) = picked else {
                            return Vec::new();
                        };
                        let folder = handle.path().to_path_buf();
                        tokio::task::spawn_blocking(move || {
                            let mut collected = Vec::new();
                            collect_files_recursive(&folder, &mut collected);
                            collected
                        })
                        .await
                        .unwrap_or_default()
                    },
                    CompactorMsg::FilesLoaded,
                );
                return (task, None);
            }
            CompactorMsg::PathDropped(path) => {
                let task = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if path.is_file() {
                                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                                vec![(path, size)]
                            } else if path.is_dir() {
                                let mut collected = Vec::new();
                                collect_files_recursive(&path, &mut collected);
                                collected
                            } else {
                                Vec::new()
                            }
                        })
                        .await
                        .unwrap_or_default()
                    },
                    CompactorMsg::FilesLoaded,
                );
                return (task, None);
            }
            CompactorMsg::FilesLoaded(entries) => self.add_entries(entries),
            CompactorMsg::RemoveItem(id) => {
                if !self.is_running {
                    self.queue.retain(|i| i.id != id);
                }
            }
            CompactorMsg::ClearQueue => {
                if !self.is_running {
                    self.queue.clear();
                    self.last_summary = None;
                }
            }
            CompactorMsg::SelectCategory(cat) => self.active_category = cat,
            CompactorMsg::SelectPreset(preset) => {
                if preset == CompressionPreset::Custom {
                    self.config.preset = CompressionPreset::Custom;
                } else {
                    let keep_dir = self.config.output_dir.clone();
                    let keep_suffix = self.config.output_suffix.clone();
                    let keep_overwrite = self.config.overwrite;
                    let keep_smaller = self.config.keep_smaller_only;
                    let keep_force = self.config.force_archive_all;
                    let mut next = config_for_preset(preset);
                    next.output_dir = keep_dir;
                    next.output_suffix = keep_suffix;
                    next.overwrite = keep_overwrite;
                    next.keep_smaller_only = keep_smaller;
                    next.force_archive_all = keep_force;
                    self.config = next;
                    self.sync_texts_from_config();
                }
            }
            CompactorMsg::ToggleSizeLimit(v) => {
                self.config.size_limit_enabled = v;
                if v {
                    self.max_size_text = format_mb(self.config.max_size_mb);
                }
                self.mark_custom();
            }
            CompactorMsg::SetMaxSizeMb(mb) => {
                self.config.size_limit_enabled = true;
                self.config.max_size_mb = mb;
                self.max_size_text = format_mb(mb);
                self.mark_custom();
            }
            CompactorMsg::MaxSizeInput(s) => {
                self.max_size_text = s.clone();
                if let Ok(v) = s.trim().replace(',', ".").parse::<f64>() {
                    if v.is_finite() && v > 0.05 && v <= 100_000.0 {
                        self.config.max_size_mb = (v * 10.0).round() / 10.0;
                        self.mark_custom();
                    }
                }
            }
            // Accordions
            CompactorMsg::ToggleVideoAdvanced => {
                self.video_advanced_open = !self.video_advanced_open;
            }
            CompactorMsg::ToggleImageAdvanced => {
                self.image_advanced_open = !self.image_advanced_open;
            }
            CompactorMsg::ToggleOutputOptions => {
                self.output_options_open = !self.output_options_open;
            }
            // Video
            CompactorMsg::VideoContainer(v) => {
                self.config.video.container = v;
                self.mark_custom();
            }
            CompactorMsg::VideoCodec(v) => {
                self.config.video.codec = v;
                self.mark_custom();
            }
            CompactorMsg::VideoRateMode(v) => {
                self.config.video.rate_mode = v;
                self.mark_custom();
            }
            CompactorMsg::VideoResolution(v) => {
                self.config.video.resolution = v;
                self.mark_custom();
            }
            CompactorMsg::VideoCustomWidth(s) => {
                self.video_custom_w_text = s.clone();
                if let Ok(v) = s.trim().parse::<u32>() {
                    if (16..=16384).contains(&v) {
                        self.config.video.custom_width = Some(v);
                        self.mark_custom();
                    }
                }
            }
            CompactorMsg::VideoCustomHeight(s) => {
                self.video_custom_h_text = s.clone();
                if let Ok(v) = s.trim().parse::<u32>() {
                    if (16..=16384).contains(&v) {
                        self.config.video.custom_height = Some(v);
                        self.mark_custom();
                    }
                }
            }
            CompactorMsg::VideoCrf(v) => {
                self.config.video.crf = v;
                self.mark_custom();
            }
            CompactorMsg::VideoBitrate(s) => {
                self.video_bitrate_text = s.clone();
                if let Ok(v) = s.trim().parse::<u32>() {
                    if (100..=50_000).contains(&v) {
                        self.config.video.bitrate_kbps = v;
                        self.mark_custom();
                    }
                }
            }
            CompactorMsg::VideoHwAccel(v) => {
                self.config.video.hw_accel = v;
                self.mark_custom();
            }
            CompactorMsg::VideoSpeed(v) => {
                self.config.video.speed_preset = v;
                self.mark_custom();
            }
            CompactorMsg::VideoFps(v) => {
                self.config.video.fps = v;
                self.mark_custom();
            }
            CompactorMsg::VideoPixFmt(v) => {
                self.config.video.pixel_format = v;
                self.mark_custom();
            }
            CompactorMsg::VideoAudioCodec(v) => {
                self.config.video.audio_codec = v;
                self.mark_custom();
            }
            CompactorMsg::VideoAudioBitrate(v) => {
                self.config.video.audio_bitrate_kbps = v;
                self.mark_custom();
            }
            CompactorMsg::VideoTwoPass(v) => {
                self.config.video.two_pass = v;
                self.mark_custom();
            }
            CompactorMsg::VideoFaststart(v) => {
                self.config.video.faststart = v;
                self.mark_custom();
            }
            CompactorMsg::VideoStripMetadata(v) => {
                self.config.video.strip_metadata = v;
                self.mark_custom();
            }
            // Image
            CompactorMsg::ImageFormat(v) => {
                self.config.image.format = v;
                self.mark_custom();
            }
            CompactorMsg::ImageLossless(v) => {
                self.config.image.lossless = v;
                self.mark_custom();
            }
            CompactorMsg::ImageQuality(v) => {
                self.config.image.quality = v;
                self.mark_custom();
            }
            CompactorMsg::ImageOxiLevel(v) => {
                self.config.image.oxipng_level = v;
                self.mark_custom();
            }
            CompactorMsg::ImageAvifSpeed(v) => {
                self.config.image.avif_speed = v;
                self.mark_custom();
            }
            CompactorMsg::ImageResizeMode(v) => {
                self.config.image.resize_mode = v;
                self.mark_custom();
            }
            CompactorMsg::ImageScalePercent(v) => {
                self.config.image.scale_percent = v;
                self.mark_custom();
            }
            CompactorMsg::ImageMaxWidth(s) => {
                self.img_max_w_text = s.clone();
                if let Ok(v) = s.trim().parse::<u32>() {
                    if (16..=16384).contains(&v) {
                        self.config.image.max_width = v;
                        self.mark_custom();
                    }
                }
            }
            CompactorMsg::ImageMaxHeight(s) => {
                self.img_max_h_text = s.clone();
                if let Ok(v) = s.trim().parse::<u32>() {
                    if (16..=16384).contains(&v) {
                        self.config.image.max_height = v;
                        self.mark_custom();
                    }
                }
            }
            CompactorMsg::ImageZopfli(v) => {
                self.config.image.zopfli = v;
                self.mark_custom();
            }
            CompactorMsg::ImageProgressive(v) => {
                self.config.image.progressive_jpeg = v;
                self.mark_custom();
            }
            CompactorMsg::ImageGrayscale(v) => {
                self.config.image.grayscale = v;
                self.mark_custom();
            }
            CompactorMsg::ImageStripMetadata(v) => {
                self.config.image.strip_metadata = v;
                self.mark_custom();
            }
            // Audio
            CompactorMsg::AudioFormat(v) => {
                self.config.audio.format = v;
                self.mark_custom();
            }
            CompactorMsg::AudioBitrate(v) => {
                self.config.audio.bitrate_kbps = v;
                self.mark_custom();
            }
            CompactorMsg::AudioChannels(v) => {
                self.config.audio.channels = v;
                self.mark_custom();
            }
            CompactorMsg::AudioSampleRate(v) => {
                self.config.audio.sample_rate = v;
                self.mark_custom();
            }
            CompactorMsg::AudioStripMetadata(v) => {
                self.config.audio.strip_metadata = v;
                self.mark_custom();
            }
            // PDF
            CompactorMsg::PdfMode(v) => {
                self.config.pdf.mode = v;
                match v {
                    PdfMode::Lossless => {
                        self.config.pdf.recompress_streams = true;
                        self.config.pdf.strip_metadata = true;
                    }
                    PdfMode::Balanced => {
                        self.config.pdf.image_quality = 72;
                        self.config.pdf.max_image_dimension = 1600;
                        self.config.pdf.grayscale = false;
                    }
                    PdfMode::High => {
                        self.config.pdf.image_quality = 52;
                        self.config.pdf.max_image_dimension = 1280;
                    }
                    PdfMode::Extreme => {
                        self.config.pdf.image_quality = 30;
                        self.config.pdf.max_image_dimension = 960;
                        self.config.pdf.grayscale = true;
                    }
                    PdfMode::Custom => {}
                }
                self.pdf_max_dim_text = self.config.pdf.max_image_dimension.to_string();
                self.mark_custom();
            }
            CompactorMsg::PdfQuality(v) => {
                self.config.pdf.mode = PdfMode::Custom;
                self.config.pdf.image_quality = v;
                self.mark_custom();
            }
            CompactorMsg::PdfMaxDim(s) => {
                self.pdf_max_dim_text = s.clone();
                if let Ok(v) = s.trim().parse::<u32>() {
                    if (400..=3600).contains(&v) {
                        self.config.pdf.mode = PdfMode::Custom;
                        self.config.pdf.max_image_dimension = v;
                        self.mark_custom();
                    }
                }
            }
            CompactorMsg::PdfGrayscale(v) => {
                self.config.pdf.grayscale = v;
                self.mark_custom();
            }
            CompactorMsg::PdfStripMetadata(v) => {
                self.config.pdf.strip_metadata = v;
                self.mark_custom();
            }
            // Document
            CompactorMsg::DocRecompressMedia(v) => {
                self.config.document.recompress_office_media = v;
                self.mark_custom();
            }
            CompactorMsg::DocMinify(v) => {
                self.config.document.minify_svg_json = v;
                self.mark_custom();
            }
            CompactorMsg::DocQuality(v) => {
                self.config.document.image_quality = v;
                self.mark_custom();
            }
            // Archive
            CompactorMsg::ArchiveFormat(v) => {
                self.config.archive.format = v;
                let max = archive_max_level(v);
                self.config.archive.level = self.config.archive.level.clamp(1, max);
                self.mark_custom();
            }
            CompactorMsg::ArchiveLevel(v) => {
                let max = archive_max_level(self.config.archive.format);
                self.config.archive.level = v.clamp(1, max);
                self.mark_custom();
            }
            CompactorMsg::ArchiveZipMethod(v) => {
                self.config.archive.zip_method = v;
                self.mark_custom();
            }
            CompactorMsg::ToggleForceArchive(v) => {
                self.config.force_archive_all = v;
                self.mark_custom();
            }
            CompactorMsg::ArchiveExtractMode(v) => {
                self.config.archive.extract_mode = v;
                self.mark_custom();
            }
            CompactorMsg::ArchiveBundleMode(v) => {
                self.config.archive.bundle_mode = v;
                self.mark_custom();
            }
            CompactorMsg::ArchiveBundleName(s) => {
                self.config.archive.bundle_name = s;
                self.mark_custom();
            }
            // Output
            CompactorMsg::ToggleKeepSmaller(v) => self.config.keep_smaller_only = v,
            CompactorMsg::ToggleOverwrite(v) => self.config.overwrite = v,
            CompactorMsg::SuffixChanged(s) => self.config.output_suffix = s,
            CompactorMsg::PickOutputDir => {
                let task = Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Escolher pasta de saida")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    CompactorMsg::OutputDirPicked,
                );
                return (task, None);
            }
            CompactorMsg::OutputDirPicked(opt) => {
                self.config.output_dir = opt.map(|p| p.display().to_string());
            }
            CompactorMsg::ClearOutputDir => self.config.output_dir = None,
            // Actions
            CompactorMsg::OpenOutputFolder(path) => {
                open_in_file_manager(&path);
            }
            CompactorMsg::SendToConverter(_) => {}
            // Run
            CompactorMsg::Start => {
                if self.is_running || self.queue.is_empty() {
                    return (Task::none(), None);
                }
                if let Some(ff) = ffmpeg_path {
                    xcompactor_core::set_custom_ffmpeg_path(Some(ff.display().to_string()));
                }
                self.is_running = true;
                self.last_summary = None;
                for item in &mut self.queue {
                    item.status = JobStatus::Queued;
                    item.percent = 0.0;
                    item.stage = "Na fila".into();
                    item.speed = None;
                    item.output_path = None;
                    item.output_size = None;
                    item.saved_percent = None;
                    item.error = None;
                }
                let items: Vec<BatchItemInput> = self
                    .queue
                    .iter()
                    .map(|i| BatchItemInput {
                        id: i.id.clone(),
                        path: i.path.display().to_string(),
                        override_config: None,
                    })
                    .collect();
                let mut cfg = self.config.clone();
                if cfg.video.hw_accel == HwAccel::Auto {
                    cfg.video.hw_accel = app_hw;
                }
                let cancel = BatchCancelHandle::new();
                self.cancel_handle = Some(cancel.clone());
                let tx = self.tx.clone();
                let callbacks = Arc::new(ChannelCallbacks::new(tx.clone()));
                tokio::spawn(async move {
                    let summary = run_batch(items, cfg, cancel, callbacks).await;
                    let _ = tx.send(CompactorSignal::BatchDone(summary));
                });
                return (Task::none(), Some("Compactação iniciada...".into()));
            }
            CompactorMsg::Cancel => {
                if let Some(handle) = &self.cancel_handle {
                    handle.cancel_all();
                }
                return (Task::none(), Some("Cancelando compactação...".into()));
            }
        }
        (Task::none(), None)
    }

    pub fn first_output_path(&self) -> Option<PathBuf> {
        self.queue
            .iter()
            .find_map(|i| i.output_path.clone())
            .or_else(|| self.queue.first().map(|i| i.path.clone()))
    }

    pub fn start_popup_compact(
        &mut self,
        preset_slug: &str,
        max_mb: Option<f64>,
        files: Vec<PathBuf>,
        paths: xconversion_core::AppPaths,
        prefer_managed_ffmpeg: bool,
        prefer_gpu: bool,
        preferred_gpu_vendor: xconversion_core::PreferredGpuVendor,
    ) {
        let preset = match preset_slug.to_ascii_lowercase().as_str() {
            "lossless" | "sem-perda" => CompressionPreset::Lossless,
            "visual" | "visually_lossless" => CompressionPreset::VisuallyLossless,
            "high" | "alta" => CompressionPreset::HighCompression,
            "extreme" | "agressivo" => CompressionPreset::Extreme,
            _ => CompressionPreset::Balanced,
        };
        let mut cfg = config_for_preset(preset);
        if let Some(mb) = max_mb {
            if mb.is_finite() && mb > 0.05 {
                cfg.size_limit_enabled = true;
                cfg.max_size_mb = mb;
            }
        }
        self.config = cfg.clone();
        self.sync_texts_from_config();

        let entries: Vec<(PathBuf, u64)> = files
            .into_iter()
            .filter(|p| p.is_file())
            .map(|p| {
                let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                (p, size)
            })
            .collect();
        self.add_entries(entries);
        if self.queue.is_empty() {
            return;
        }

        self.is_running = true;
        self.last_summary = None;
        let items: Vec<BatchItemInput> = self
            .queue
            .iter()
            .map(|i| BatchItemInput {
                id: i.id.clone(),
                path: i.path.display().to_string(),
                override_config: None,
            })
            .collect();
        let cancel = BatchCancelHandle::new();
        self.cancel_handle = Some(cancel.clone());
        let tx = self.tx.clone();
        let callbacks = Arc::new(ChannelCallbacks::new(tx.clone()));
        tokio::spawn(async move {
            let mgr = xconversion_core::EngineManager::new(paths.clone());
            let st = mgr.status(prefer_managed_ffmpeg).await;
            let mut cfg = cfg;
            if let Some(ref ff) = st.ffmpeg_path {
                xcompactor_core::set_custom_ffmpeg_path(Some(ff.display().to_string()));
                let sig = st.version_line.as_deref().unwrap_or("ffmpeg");
                let cached_gpu = xconversion_core::GpuCapabilities::load_cached(&paths, sig);
                if cfg.video.hw_accel == HwAccel::Auto {
                    cfg.video.hw_accel = resolve_app_hw_accel(
                        prefer_gpu,
                        preferred_gpu_vendor,
                        cached_gpu.as_ref(),
                    );
                }
            } else if cfg.video.hw_accel == HwAccel::Auto {
                cfg.video.hw_accel =
                    resolve_app_hw_accel(prefer_gpu, preferred_gpu_vendor, None);
            }
            let summary = run_batch(items, cfg, cancel, callbacks).await;
            let _ = tx.send(CompactorSignal::BatchDone(summary));
        });
    }

    pub fn view_popup_items<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let mut col = column![].spacing(8);
        for item in &self.queue {
            col = col.push(self.view_queue_item(item, false, wrap));
        }
        theme::vscroll(col).into()
    }

    pub fn view<M: 'static + Clone>(
        &self,
        ffmpeg_ready: bool,
        app_hw: HwAccel,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let mode_bar = self.view_mode_bar(wrap);
        let left = self.view_queue_column(wrap);
        let right = self.view_config_column(ffmpeg_ready, app_hw, wrap);

        column![
            mode_bar,
            row![left, right].spacing(12).height(Length::Fill),
        ]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn view_mode_bar<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let mut r = row![text("Modo").size(12).color(theme::TEXT_MUTED)]
            .spacing(8)
            .align_y(Alignment::Center);

        for (preset, title, sub) in MODES {
            let active = self.config.preset == preset;
            let (title_c, sub_c) = if active {
                (theme::BG_PURE_BLACK, Color::from_rgb(0.28, 0.28, 0.28))
            } else {
                (theme::TEXT_PRIMARY, theme::TEXT_MUTED)
            };
            r = r.push(
                button(
                    column![
                        text(title).size(12).color(title_c),
                        text(sub).size(10).color(sub_c),
                    ]
                    .spacing(1),
                )
                .padding([6, 10])
                .width(Length::Fill)
                .style(theme::mode_button(active))
                .on_press(wrap(CompactorMsg::SelectPreset(preset))),
            );
        }

        container(r)
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::card_style)
            .into()
    }

    fn view_queue_column<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let top_bar = row![
            button(text("+ Arquivos").size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(wrap(CompactorMsg::PickFiles)),
            button(text("+ Pasta").size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(wrap(CompactorMsg::PickFolder)),
            Space::with_width(Length::Fill),
            button(text("Limpar").size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(wrap(CompactorMsg::ClearQueue)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let total_size: u64 = self.queue.iter().map(|i| i.size_bytes).sum();
        let queue_header = row![
            text(format!("Fila ({})", self.queue.len()))
                .size(13)
                .color(theme::TEXT_PRIMARY),
            Space::with_width(Length::Fill),
            text(format_bytes(total_size))
                .size(11)
                .color(theme::TEXT_MUTED),
        ]
        .align_y(Alignment::Center);

        let list: Element<'_, M> = if self.queue.is_empty() {
            container(
                column![
                    text("Arraste arquivos aqui ou clique em + Arquivos")
                        .size(13)
                        .color(theme::TEXT_MUTED),
                    text("Suporta vídeo, imagem, áudio, PDF, documentos e arquivos compactados")
                        .size(11)
                        .color(theme::TEXT_MUTED),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else {
            let mut col = column![].spacing(6);
            for item in &self.queue {
                col = col.push(self.view_queue_item(item, true, wrap));
            }
            theme::vscroll(col).into()
        };

        let mut footer = column![].spacing(8);
        if let Some(ref sum) = self.last_summary {
            let saved_txt = if sum.total_saved_bytes >= 0 {
                format!(
                    "-{} ({:.1}%)",
                    format_bytes(sum.total_saved_bytes as u64),
                    sum.total_saved_percent
                )
            } else {
                format!("+{}", format_bytes(sum.total_saved_bytes.unsigned_abs()))
            };
            let mut sum_row = row![
                text(format!(
                    "Resumo: {} ok  •  {} mantidos  •  {} erro",
                    sum.succeeded, sum.skipped, sum.failed
                ))
                .size(11)
                .color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                text(saved_txt).size(12).color(theme::ACCENT_OK),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            if let Some(first_out) = self.first_output_path() {
                sum_row = sum_row.push(
                    button(text("Abrir pasta").size(11))
                        .padding([3, 9])
                        .style(theme::ghost_button)
                        .on_press(wrap(CompactorMsg::OpenOutputFolder(first_out))),
                );
            }

            footer = footer.push(
                container(sum_row)
                    .padding([6, 10])
                    .width(Length::Fill)
                    .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_PRIMARY)),
            );
        }

        // Compact collapsible output options above primary action button
        let out_chevron = if self.output_options_open { "▴" } else { "▾" };
        footer = footer.push(
            button(
                row![
                    text("Opções de saída").size(12).color(theme::TEXT_MUTED),
                    Space::with_width(Length::Fill),
                    text(out_chevron).size(12).color(theme::TEXT_MUTED),
                ]
                .align_y(Alignment::Center),
            )
            .padding([7, 10])
            .width(Length::Fill)
            .style(theme::accordion_button)
            .on_press(wrap(CompactorMsg::ToggleOutputOptions)),
        );

        if self.output_options_open {
            let out_dir_label = self
                .config
                .output_dir
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Mesma pasta do original");

            footer = footer.push(
                container(
                    column![
                        checkbox("Manter original se não diminuir", self.config.keep_smaller_only)
                            .size(14)
                            .text_size(12)
                            .style(theme::amoled_checkbox)
                            .on_toggle(move |v| wrap(CompactorMsg::ToggleKeepSmaller(v))),
                        checkbox("Sobrescrever existentes", self.config.overwrite)
                            .size(14)
                            .text_size(12)
                            .style(theme::amoled_checkbox)
                            .on_toggle(move |v| wrap(CompactorMsg::ToggleOverwrite(v))),
                        row![
                            text("Sufixo").size(11).color(theme::TEXT_MUTED),
                            text_input("_xc", &self.config.output_suffix)
                                .size(12)
                                .padding(5)
                                .width(Length::Fixed(80.0))
                                .style(theme::amoled_text_input)
                                .on_input(move |s| wrap(CompactorMsg::SuffixChanged(s))),
                            Space::with_width(Length::Fill),
                            button(text("Escolher").size(11))
                                .padding([5, 10])
                                .style(theme::ghost_button)
                                .on_press(wrap(CompactorMsg::PickOutputDir)),
                            button(text("Padrão").size(11))
                                .padding([5, 8])
                                .style(theme::ghost_button)
                                .on_press(wrap(CompactorMsg::ClearOutputDir)),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        text(out_dir_label).size(10).color(theme::TEXT_MUTED),
                    ]
                    .spacing(7),
                )
                .padding(10)
                .width(Length::Fill)
                .style(theme::subcard_style(false)),
            );
        }

        let action_row = if self.is_running {
            row![button(text("Cancelar compactação").size(13))
                .padding([9, 18])
                .width(Length::Fill)
                .style(theme::danger_button)
                .on_press(wrap(CompactorMsg::Cancel)),]
        } else {
            let mut btn = button(text(format!("Compactar ({})", self.queue.len())).size(13))
                .padding([9, 18])
                .width(Length::Fill)
                .style(theme::primary_button);
            if !self.queue.is_empty() {
                btn = btn.on_press(wrap(CompactorMsg::Start));
            }
            row![btn]
        };
        footer = footer.push(action_row);

        container(
            column![
                top_bar,
                horizontal_rule(1),
                queue_header,
                list,
                horizontal_rule(1),
                footer
            ]
            .spacing(10),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(theme::card_style)
        .into()
    }

    fn view_queue_item<'a, M: 'static + Clone>(
        &self,
        item: &'a CompactorItem,
        show_send_to_converter: bool,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'a, M> {
        let cat_badge = category_short(item.category);
        let status_color = match item.status {
            JobStatus::Done => theme::ACCENT_OK,
            JobStatus::Error => theme::ACCENT_ERR,
            JobStatus::SkippedKeptOriginal | JobStatus::Cancelled => theme::ACCENT_WARN,
            _ => theme::TEXT_MUTED,
        };
        let detail = match item.status {
            JobStatus::Done => {
                if let (Some(out), Some(pct)) = (item.output_size, item.saved_percent) {
                    format!(
                        "{} -> {} ({:.1}%)",
                        format_bytes(item.size_bytes),
                        format_bytes(out),
                        pct
                    )
                } else {
                    format_bytes(item.size_bytes)
                }
            }
            JobStatus::Error => item
                .error
                .clone()
                .unwrap_or_else(|| "Erro ao compactar".into()),
            JobStatus::Running => {
                let spd = item
                    .speed
                    .as_deref()
                    .map(|s| format!(" • {s}"))
                    .unwrap_or_default();
                format!("{} ({:.0}%){spd}", item.stage, item.percent)
            }
            _ => format!("{} • {}", format_bytes(item.size_bytes), item.stage),
        };

        let mut header = row![
            container(text(cat_badge).size(10).color(theme::TEXT_MUTED))
                .padding([2, 6])
                .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
            text(&item.name).size(12).color(theme::TEXT_PRIMARY),
            Space::with_width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if !self.is_running {
            header = header.push(
                button(text("×").size(12))
                    .padding([1, 6])
                    .style(theme::ghost_button)
                    .on_press(wrap(CompactorMsg::RemoveItem(item.id.clone()))),
            );
        }

        let bar_style = if matches!(item.status, JobStatus::Done) {
            theme::ok_progress
        } else {
            theme::white_progress
        };

        let mut body = column![header, text(detail).size(11).color(status_color)].spacing(4);
        if matches!(item.status, JobStatus::Running | JobStatus::Done) {
            body = body.push(
                progress_bar(0.0..=100.0, item.percent as f32)
                    .height(4)
                    .style(bar_style),
            );
        }
        if matches!(item.status, JobStatus::Done) {
            if let Some(ref out) = item.output_path {
                let mut actions = row![button(text("Abrir pasta").size(11))
                    .padding([3, 9])
                    .style(theme::ghost_button)
                    .on_press(wrap(CompactorMsg::OpenOutputFolder(out.clone())))]
                .spacing(6);
                if show_send_to_converter {
                    actions = actions.push(
                        button(text("Enviar p/ Converter").size(11))
                            .padding([3, 9])
                            .style(theme::ghost_button)
                            .on_press(wrap(CompactorMsg::SendToConverter(out.clone()))),
                    );
                }
                body = body.push(actions);
            }
        }

        container(body)
            .padding([8, 10])
            .width(Length::Fill)
            .style(theme::card_style)
            .into()
    }

    fn view_config_column<M: 'static + Clone>(
        &self,
        ffmpeg_ready: bool,
        app_hw: HwAccel,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        // Header: Active mode name + encoder badge + FFmpeg badge
        let mode_title = mode_name(self.config.preset);
        let effective_hw = if self.config.video.hw_accel == HwAccel::Auto {
            app_hw
        } else {
            self.config.video.hw_accel
        };
        let (enc_label, is_gpu) = hw_accel_badge(effective_hw);
        let (enc_border, enc_txt) = if is_gpu {
            (theme::BORDER_STRONG, theme::TEXT_PRIMARY)
        } else {
            (theme::BORDER_SUBTLE, theme::TEXT_MUTED)
        };
        let (badge_border, badge_txt) = if ffmpeg_ready {
            (theme::ACCENT_OK, theme::ACCENT_OK)
        } else {
            (theme::BORDER_SUBTLE, theme::TEXT_MUTED)
        };
        let header = row![
            text(mode_title).size(14).color(theme::TEXT_PRIMARY),
            Space::with_width(Length::Fill),
            container(text(enc_label).size(10).color(enc_txt))
                .padding([3, 9])
                .style(theme::pill_style(enc_border, enc_txt)),
            container(text("FFmpeg").size(10).color(badge_txt))
                .padding([3, 9])
                .style(theme::pill_style(badge_border, badge_txt)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        // 1) Category grid (3x2)
        let cat_row1 = row![
            cat_btn("Vídeo", FileCategory::Video, self.active_category, wrap),
            cat_btn("Imagem", FileCategory::Image, self.active_category, wrap),
            cat_btn("Áudio", FileCategory::Audio, self.active_category, wrap),
        ]
        .spacing(6);
        let cat_row2 = row![
            cat_btn("PDF", FileCategory::Pdf, self.active_category, wrap),
            cat_btn("Docs", FileCategory::Document, self.active_category, wrap),
            cat_btn("Arquivos", FileCategory::Archive, self.active_category, wrap),
        ]
        .spacing(6);

        // 2) Global max file size limit card
        let mut limit_inner = column![
            checkbox("Limite máximo de tamanho", self.config.size_limit_enabled)
                .size(15)
                .text_size(12)
                .style(theme::amoled_checkbox)
                .on_toggle(move |v| wrap(CompactorMsg::ToggleSizeLimit(v))),
            text(
                "Se o arquivo passar do limite, o XCompactor reencoda automaticamente para caber."
            )
            .size(11)
            .color(theme::TEXT_MUTED),
        ]
        .spacing(5);

        if self.config.size_limit_enabled {
            let mut row1 = row![].spacing(5);
            for (mb, label) in SIZE_LIMIT_ROW1 {
                let active = (self.config.max_size_mb - mb).abs() < 0.005;
                row1 = row1.push(
                    button(text(label).size(10))
                        .padding([4, 8])
                        .style(theme::segment_button(active))
                        .on_press(wrap(CompactorMsg::SetMaxSizeMb(mb))),
                );
            }
            let mut row2 = row![].spacing(5);
            for (mb, label) in SIZE_LIMIT_ROW2 {
                let active = (self.config.max_size_mb - mb).abs() < 0.005;
                row2 = row2.push(
                    button(text(label).size(10))
                        .padding([4, 8])
                        .style(theme::segment_button(active))
                        .on_press(wrap(CompactorMsg::SetMaxSizeMb(mb))),
                );
            }
            limit_inner = limit_inner
                .push(
                    row![
                        text_input("10", &self.max_size_text)
                            .size(13)
                            .padding([6, 10])
                            .width(Length::Fill)
                            .style(theme::amoled_text_input)
                            .on_input(move |s| wrap(CompactorMsg::MaxSizeInput(s))),
                        text("MB").size(12).color(theme::TEXT_MUTED),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .push(row1)
                .push(row2);
        }

        let limit_card = container(limit_inner)
            .padding(11)
            .width(Length::Fill)
            .style(theme::subcard_style(self.config.size_limit_enabled));

        // 3) Category controls
        let cat_controls: Element<'_, M> = match self.active_category {
            FileCategory::Video => self.view_video_controls(wrap),
            FileCategory::Image => self.view_image_controls(wrap),
            FileCategory::Audio => self.view_audio_controls(wrap),
            FileCategory::Pdf => self.view_pdf_controls(wrap),
            FileCategory::Document => self.view_doc_controls(wrap),
            FileCategory::Archive | FileCategory::Other => self.view_archive_controls(wrap),
        };

        // 4) Resumo atual footer
        let summary_sec = self.view_summary();

        let body = theme::vscroll(
            column![
                cat_row1,
                cat_row2,
                limit_card,
                cat_controls,
                horizontal_rule(1),
                summary_sec,
            ]
            .spacing(12),
        );

        container(column![header, horizontal_rule(1), body].spacing(10))
            .width(Length::Fixed(390.0))
            .height(Length::Fill)
            .padding(12)
            .style(theme::card_style)
            .into()
    }

    fn view_video_controls<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let v = &self.config.video;
        let mut col = column![
            row![
                labelled_pick("Formato", VIDEO_CONTAINERS, v.container, move |x| {
                    wrap(CompactorMsg::VideoContainer(x))
                }),
                labelled_pick("Codec", VIDEO_CODECS, v.codec, move |x| {
                    wrap(CompactorMsg::VideoCodec(x))
                }),
            ]
            .spacing(10),
            row![
                labelled_pick("Controle de taxa", VIDEO_RATE_MODES, v.rate_mode, move |x| {
                    wrap(CompactorMsg::VideoRateMode(x))
                }),
                labelled_pick("Resolução", VIDEO_RESOLUTIONS, v.resolution, move |x| {
                    wrap(CompactorMsg::VideoResolution(x))
                }),
            ]
            .spacing(10),
        ]
        .spacing(10);

        if v.rate_mode == VideoRateMode::Crf && v.codec != VideoCodec::Copy {
            col = col.push(
                column![
                    row![
                        text("CRF").size(11).color(theme::TEXT_MUTED),
                        Space::with_width(Length::Fixed(6.0)),
                        text(format!("{}", v.crf))
                            .size(12)
                            .color(theme::TEXT_PRIMARY),
                        Space::with_width(Length::Fill),
                        text("0 sem perda / 51 menor arquivo")
                            .size(11)
                            .color(theme::TEXT_MUTED),
                    ]
                    .align_y(Alignment::Center),
                    slider(0..=51, v.crf, move |x| wrap(CompactorMsg::VideoCrf(x)))
                        .style(theme::amoled_slider),
                ]
                .spacing(5),
            );
        }

        if v.rate_mode == VideoRateMode::BitrateKbps {
            col = col.push(
                column![
                    text("Bitrate (kbps)").size(11).color(theme::TEXT_MUTED),
                    text_input("2500", &self.video_bitrate_text)
                        .size(12)
                        .padding([6, 10])
                        .width(Length::Fill)
                        .style(theme::amoled_text_input)
                        .on_input(move |s| wrap(CompactorMsg::VideoBitrate(s))),
                ]
                .spacing(4),
            );
        }

        if v.resolution == VideoResolution::Custom {
            col = col.push(
                row![
                    column![
                        text("Largura max. (px)").size(11).color(theme::TEXT_MUTED),
                        text_input("1280", &self.video_custom_w_text)
                            .size(12)
                            .padding([6, 10])
                            .width(Length::Fill)
                            .style(theme::amoled_text_input)
                            .on_input(move |s| wrap(CompactorMsg::VideoCustomWidth(s))),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    column![
                        text("Altura max. (px)").size(11).color(theme::TEXT_MUTED),
                        text_input("720", &self.video_custom_h_text)
                            .size(12)
                            .padding([6, 10])
                            .width(Length::Fill)
                            .style(theme::amoled_text_input)
                            .on_input(move |s| wrap(CompactorMsg::VideoCustomHeight(s))),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                ]
                .spacing(10),
            );
        }

        col = col.push(accordion_header(
            "Controles avançados",
            self.video_advanced_open,
            wrap(CompactorMsg::ToggleVideoAdvanced),
        ));

        if self.video_advanced_open {
            col = col.push(
                column![
                    row![
                        labelled_pick("Aceleração GPU", HW_ACCELS, v.hw_accel, move |x| {
                            wrap(CompactorMsg::VideoHwAccel(x))
                        }),
                        labelled_pick("Velocidade", VIDEO_SPEEDS, v.speed_preset, move |x| {
                            wrap(CompactorMsg::VideoSpeed(x))
                        }),
                    ]
                    .spacing(10),
                    row![
                        labelled_pick("FPS", VIDEO_FPS, v.fps, move |x| {
                            wrap(CompactorMsg::VideoFps(x))
                        }),
                        labelled_pick("Pixel format", VIDEO_PIX_FMTS, v.pixel_format, move |x| {
                            wrap(CompactorMsg::VideoPixFmt(x))
                        }),
                    ]
                    .spacing(10),
                    row![
                        labelled_pick(
                            "Codec de áudio",
                            VIDEO_AUDIO_CODECS,
                            v.audio_codec,
                            move |x| wrap(CompactorMsg::VideoAudioCodec(x)),
                        ),
                        labelled_pick(
                            "Áudio kbps",
                            VIDEO_AUDIO_BITRATES,
                            v.audio_bitrate_kbps,
                            move |x| wrap(CompactorMsg::VideoAudioBitrate(x)),
                        ),
                    ]
                    .spacing(10),
                    toggle_line(
                        "Encoding em 2 passagens (2-pass)",
                        v.two_pass,
                        move |x| wrap(CompactorMsg::VideoTwoPass(x)),
                    ),
                    toggle_line("Faststart (streaming web MP4)", v.faststart, move |x| {
                        wrap(CompactorMsg::VideoFaststart(x))
                    }),
                    toggle_line("Remover metadados", v.strip_metadata, move |x| {
                        wrap(CompactorMsg::VideoStripMetadata(x))
                    }),
                ]
                .spacing(10),
            );
        }

        col.into()
    }

    fn view_image_controls<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let im = &self.config.image;
        let mut col = column![
            row![
                labelled_pick("Formato de saída", IMAGE_FORMATS, im.format, move |x| {
                    wrap(CompactorMsg::ImageFormat(x))
                }),
                column![
                    text("Lossless").size(10).color(theme::TEXT_MUTED),
                    container(
                        toggler(im.lossless)
                            .on_toggle(move |x| wrap(CompactorMsg::ImageLossless(x))),
                    )
                    .padding([5, 0]),
                ]
                .spacing(3)
                .width(Length::Fill),
            ]
            .spacing(10),
        ]
        .spacing(10);

        if !im.lossless {
            col = col.push(
                column![
                    row![
                        text("Qualidade").size(11).color(theme::TEXT_MUTED),
                        Space::with_width(Length::Fill),
                        text(format!("{}%", im.quality))
                            .size(12)
                            .color(theme::TEXT_PRIMARY),
                    ],
                    slider(5..=100, im.quality, move |x| {
                        wrap(CompactorMsg::ImageQuality(x))
                    })
                    .style(theme::amoled_slider),
                ]
                .spacing(5),
            );
        }

        col = col.push(accordion_header(
            "Controles avançados",
            self.image_advanced_open,
            wrap(CompactorMsg::ToggleImageAdvanced),
        ));

        if self.image_advanced_open {
            let mut adv = column![
                row![
                    labelled_pick("Oxipng (0-6)", OXIPNG_LEVELS, im.oxipng_level, move |x| {
                        wrap(CompactorMsg::ImageOxiLevel(x))
                    }),
                    labelled_pick("AVIF speed (1-10)", AVIF_SPEEDS, im.avif_speed, move |x| {
                        wrap(CompactorMsg::ImageAvifSpeed(x))
                    }),
                ]
                .spacing(10),
                labelled_pick("Redimensionar", IMAGE_RESIZE_MODES, im.resize_mode, move |x| {
                    wrap(CompactorMsg::ImageResizeMode(x))
                }),
            ]
            .spacing(10);

            match im.resize_mode {
                ImageResizeMode::Percentage => {
                    adv = adv.push(
                        column![
                            row![
                                text("Escala").size(11).color(theme::TEXT_MUTED),
                                Space::with_width(Length::Fill),
                                text(format!("{}%", im.scale_percent))
                                    .size(12)
                                    .color(theme::TEXT_PRIMARY),
                            ],
                            slider(10..=100, im.scale_percent, move |x| {
                                wrap(CompactorMsg::ImageScalePercent(x))
                            })
                            .style(theme::amoled_slider),
                        ]
                        .spacing(5),
                    );
                }
                ImageResizeMode::MaxDimensions => {
                    adv = adv.push(
                        row![
                            column![
                                text("Largura max. (px)").size(11).color(theme::TEXT_MUTED),
                                text_input("1920", &self.img_max_w_text)
                                    .size(12)
                                    .padding([6, 10])
                                    .width(Length::Fill)
                                    .style(theme::amoled_text_input)
                                    .on_input(move |s| wrap(CompactorMsg::ImageMaxWidth(s))),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                            column![
                                text("Altura max. (px)").size(11).color(theme::TEXT_MUTED),
                                text_input("1080", &self.img_max_h_text)
                                    .size(12)
                                    .padding([6, 10])
                                    .width(Length::Fill)
                                    .style(theme::amoled_text_input)
                                    .on_input(move |s| wrap(CompactorMsg::ImageMaxHeight(s))),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                        ]
                        .spacing(10),
                    );
                }
                ImageResizeMode::None => {}
            }

            adv = adv
                .push(toggle_line(
                    "Zopfli (PNG extra, mais lento)",
                    im.zopfli,
                    move |x| wrap(CompactorMsg::ImageZopfli(x)),
                ))
                .push(toggle_line(
                    "JPEG progressivo",
                    im.progressive_jpeg,
                    move |x| wrap(CompactorMsg::ImageProgressive(x)),
                ))
                .push(toggle_line("Escala de cinza", im.grayscale, move |x| {
                    wrap(CompactorMsg::ImageGrayscale(x))
                }))
                .push(toggle_line(
                    "Remover EXIF/metadados",
                    im.strip_metadata,
                    move |x| wrap(CompactorMsg::ImageStripMetadata(x)),
                ));

            col = col.push(adv);
        }

        col.into()
    }

    fn view_audio_controls<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let a = &self.config.audio;
        column![
            row![
                labelled_pick("Formato", AUDIO_FORMATS, a.format, move |x| {
                    wrap(CompactorMsg::AudioFormat(x))
                }),
                labelled_pick("Bitrate", AUDIO_BITRATES, a.bitrate_kbps, move |x| {
                    wrap(CompactorMsg::AudioBitrate(x))
                }),
            ]
            .spacing(10),
            row![
                labelled_pick("Canais", AUDIO_CHANNELS, a.channels, move |x| {
                    wrap(CompactorMsg::AudioChannels(x))
                }),
                labelled_pick("Sample rate", AUDIO_SAMPLE_RATES, a.sample_rate, move |x| {
                    wrap(CompactorMsg::AudioSampleRate(x))
                }),
            ]
            .spacing(10),
            toggle_line("Remover metadados", a.strip_metadata, move |x| {
                wrap(CompactorMsg::AudioStripMetadata(x))
            }),
        ]
        .spacing(10)
        .into()
    }

    fn view_pdf_controls<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let p = &self.config.pdf;
        let mut col = column![labelled_pick("Modo PDF", PDF_MODES, p.mode, move |x| {
            wrap(CompactorMsg::PdfMode(x))
        })]
        .spacing(10);

        if p.mode != PdfMode::Lossless {
            col = col
                .push(
                    column![
                        row![
                            text("Qualidade das imagens").size(11).color(theme::TEXT_MUTED),
                            Space::with_width(Length::Fill),
                            text(format!("{}%", p.image_quality))
                                .size(12)
                                .color(theme::TEXT_PRIMARY),
                        ],
                        slider(15..=95, p.image_quality, move |x| {
                            wrap(CompactorMsg::PdfQuality(x))
                        })
                        .style(theme::amoled_slider),
                    ]
                    .spacing(5),
                )
                .push(
                    column![
                        text("Dimensão max. imagem (px)")
                            .size(11)
                            .color(theme::TEXT_MUTED),
                        text_input("1600", &self.pdf_max_dim_text)
                            .size(12)
                            .padding([6, 10])
                            .width(Length::Fill)
                            .style(theme::amoled_text_input)
                            .on_input(move |s| wrap(CompactorMsg::PdfMaxDim(s))),
                    ]
                    .spacing(4),
                );
        }

        col = col
            .push(toggle_line(
                "Converter imagens para P&B",
                p.grayscale,
                move |x| wrap(CompactorMsg::PdfGrayscale(x)),
            ))
            .push(toggle_line(
                "Remover metadados do PDF",
                p.strip_metadata,
                move |x| wrap(CompactorMsg::PdfStripMetadata(x)),
            ));

        col.into()
    }

    fn view_doc_controls<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let d = &self.config.document;
        column![
            toggle_line(
                "Recomprimir imagens internas (DOCX/PPTX/XLSX/EPUB)",
                d.recompress_office_media,
                move |x| wrap(CompactorMsg::DocRecompressMedia(x)),
            ),
            toggle_line("Minificar SVG e JSON", d.minify_svg_json, move |x| {
                wrap(CompactorMsg::DocMinify(x))
            }),
            column![
                row![
                    text("Qualidade das imagens").size(11).color(theme::TEXT_MUTED),
                    Space::with_width(Length::Fill),
                    text(format!("{}%", d.image_quality))
                        .size(12)
                        .color(theme::TEXT_PRIMARY),
                ],
                slider(20..=95, d.image_quality, move |x| {
                    wrap(CompactorMsg::DocQuality(x))
                })
                .style(theme::amoled_slider),
            ]
            .spacing(5),
        ]
        .spacing(10)
        .into()
    }

    fn view_archive_controls<M: 'static + Clone>(
        &self,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let ar = &self.config.archive;
        let max_level = archive_max_level(ar.format);
        let level = ar.level.clamp(1, max_level);

        let mut col = column![row![
            labelled_pick("Algoritmo", ARCHIVE_FORMATS, ar.format, move |x| {
                wrap(CompactorMsg::ArchiveFormat(x))
            }),
            column![
                text(format!("Nível {level}"))
                    .size(10)
                    .color(theme::TEXT_MUTED),
                slider(1..=max_level, level, move |x| {
                    wrap(CompactorMsg::ArchiveLevel(x))
                })
                .style(theme::amoled_slider),
            ]
            .spacing(10)
            .width(Length::Fill),
        ]
        .spacing(10)]
        .spacing(10);

        if ar.format == ArchiveFormat::Zip {
            col = col.push(labelled_pick(
                "Método ZIP",
                ZIP_METHODS,
                ar.zip_method,
                move |x| wrap(CompactorMsg::ArchiveZipMethod(x)),
            ));
        }

        col = col
            .push(toggle_line(
                "Empacotar tudo (.zst/.7z/.zip)",
                self.config.force_archive_all,
                move |x| wrap(CompactorMsg::ToggleForceArchive(x)),
            ))
            .push(toggle_line(
                "Extrair arquivos (descompactar)",
                ar.extract_mode,
                move |x| wrap(CompactorMsg::ArchiveExtractMode(x)),
            ));

        if self.config.force_archive_all {
            col = col.push(labelled_pick(
                "Saída",
                ARCHIVE_BUNDLE_MODES,
                ar.bundle_mode,
                move |x| wrap(CompactorMsg::ArchiveBundleMode(x)),
            ));
            if ar.bundle_mode == ArchiveBundleMode::SingleArchive {
                col = col.push(
                    column![
                        text("Nome do pacote").size(11).color(theme::TEXT_MUTED),
                        text_input("xcompactor-bundle", &ar.bundle_name)
                            .size(12)
                            .padding([6, 10])
                            .width(Length::Fill)
                            .style(theme::amoled_text_input)
                            .on_input(move |s| wrap(CompactorMsg::ArchiveBundleName(s))),
                    ]
                    .spacing(4),
                );
            }
        }

        col.into()
    }

    fn view_summary<'a, M: 'static>(&self) -> Element<'a, M> {
        let cfg = &self.config;
        let mut col = column![text("Resumo atual").size(12).color(theme::TEXT_MUTED)].spacing(4);

        match self.active_category {
            FileCategory::Video => {
                let container_str = match cfg.video.container {
                    VideoContainer::Same => "SAME",
                    VideoContainer::Mp4 => "MP4",
                    VideoContainer::Mkv => "MKV",
                    VideoContainer::Webm => "WEBM",
                    VideoContainer::Mov => "MOV",
                    VideoContainer::Avi => "AVI",
                    VideoContainer::Gif => "GIF",
                };
                let codec_str = match cfg.video.codec {
                    VideoCodec::Auto => "auto",
                    VideoCodec::H264 => "h264",
                    VideoCodec::H265 => "h265",
                    VideoCodec::Av1 => "av1",
                    VideoCodec::Vp9 => "vp9",
                    VideoCodec::Copy => "copy",
                    VideoCodec::Gif => "gif",
                };
                col = col.push(summary_row("Saída", format!("{container_str} / {codec_str}"), None));
                let rate = match cfg.video.rate_mode {
                    VideoRateMode::Crf => format!("CRF {}", cfg.video.crf),
                    VideoRateMode::TargetSizeMb => format!("{} MB", format_mb(cfg.video.target_size_mb)),
                    VideoRateMode::BitrateKbps => format!("{} kbps", cfg.video.bitrate_kbps),
                    VideoRateMode::Lossless => "lossless".into(),
                };
                col = col.push(summary_row("Taxa", rate, None));
                let audio = match cfg.video.audio_codec {
                    VideoAudioCodec::None => "mudo".into(),
                    VideoAudioCodec::Copy => "copy".into(),
                    VideoAudioCodec::Aac => format!("aac {}k", cfg.video.audio_bitrate_kbps),
                    VideoAudioCodec::Opus => format!("opus {}k", cfg.video.audio_bitrate_kbps),
                    VideoAudioCodec::Mp3 => format!("mp3 {}k", cfg.video.audio_bitrate_kbps),
                    VideoAudioCodec::Flac => format!("flac {}k", cfg.video.audio_bitrate_kbps),
                };
                col = col.push(summary_row("Áudio", audio, None));
            }
            FileCategory::Image => {
                col = col.push(summary_row(
                    "Saída",
                    format!("{:?}", cfg.image.format).to_uppercase(),
                    None,
                ));
                col = col.push(summary_row(
                    "Qualidade",
                    if cfg.image.lossless {
                        "lossless".into()
                    } else {
                        format!("{}%", cfg.image.quality)
                    },
                    None,
                ));
            }
            FileCategory::Audio => {
                col = col.push(summary_row(
                    "Saída",
                    format!("{:?} {}k", cfg.audio.format, cfg.audio.bitrate_kbps).to_lowercase(),
                    None,
                ));
            }
            FileCategory::Pdf => {
                col = col.push(summary_row(
                    "Modo",
                    format!("{:?} ({}%)", cfg.pdf.mode, cfg.pdf.image_quality).to_lowercase(),
                    None,
                ));
            }
            FileCategory::Document => {
                col = col.push(summary_row(
                    "Imagens",
                    if cfg.document.recompress_office_media {
                        format!("{}%", cfg.document.image_quality)
                    } else {
                        "off".into()
                    },
                    None,
                ));
            }
            FileCategory::Archive | FileCategory::Other => {
                col = col.push(summary_row(
                    "Formato",
                    format!("{:?} (L{})", cfg.archive.format, cfg.archive.level).to_lowercase(),
                    None,
                ));
            }
        }

        col = col
            .push(summary_row(
                "Limite",
                if cfg.size_limit_enabled {
                    format!("<= {} MB", format_mb(cfg.max_size_mb))
                } else {
                    "Sem limite".into()
                },
                if cfg.size_limit_enabled {
                    Some(theme::TEXT_PRIMARY)
                } else {
                    Some(theme::TEXT_MUTED)
                },
            ))
            .push(summary_row(
                "Sufixo de saída",
                if cfg.overwrite {
                    "sobrescrever".into()
                } else {
                    cfg.output_suffix.clone()
                },
                None,
            ))
            .push(summary_row(
                "Proteção",
                if cfg.keep_smaller_only {
                    "mantém menor".into()
                } else {
                    "sempre salvar".into()
                },
                None,
            ));

        col.into()
    }
}

fn cat_btn<'a, M: 'static + Clone>(
    label: &'static str,
    cat: FileCategory,
    active: FileCategory,
    wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
) -> Element<'a, M> {
    button(
        container(text(label).size(12))
            .width(Length::Fill)
            .center_x(Length::Fill),
    )
    .padding([9, 8])
    .width(Length::Fill)
    .style(theme::segment_button(cat == active))
    .on_press(wrap(CompactorMsg::SelectCategory(cat)))
    .into()
}

fn accordion_header<'a, M: 'static + Clone>(
    label: &'static str,
    open: bool,
    on_press: M,
) -> Element<'a, M> {
    let chevron = if open { "▴" } else { "▾" };
    button(
        row![
            text(label).size(12).color(theme::TEXT_PRIMARY),
            Space::with_width(Length::Fill),
            text(chevron).size(12).color(theme::TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
    )
    .padding([9, 12])
    .width(Length::Fill)
    .style(theme::accordion_button)
    .on_press(on_press)
    .into()
}

fn toggle_line<'a, M: 'static>(
    label: &'static str,
    value: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    checkbox(label, value)
        .size(15)
        .text_size(12)
        .style(theme::amoled_checkbox)
        .on_toggle(on_toggle)
        .into()
}

fn summary_row<'a, M: 'static>(
    label: &'static str,
    value: String,
    value_color: Option<Color>,
) -> Element<'a, M> {
    row![
        text(label).size(11).color(theme::TEXT_MUTED),
        Space::with_width(Length::Fill),
        text(value)
            .size(11)
            .color(value_color.unwrap_or(theme::TEXT_PRIMARY)),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn labelled_pick<'a, T, M>(
    title: &'static str,
    options: &'static [Opt<T>],
    selected: T,
    on_select: impl Fn(T) -> M + 'a,
) -> Element<'a, M>
where
    T: Copy + PartialEq + Eq + 'static,
    M: Clone + 'a,
{
    let sel = options.iter().find(|o| o.val == selected).copied();
    column![
        text(title).size(11).color(theme::TEXT_MUTED),
        pick_list(options, sel, move |opt| on_select(opt.val))
            .text_size(12)
            .padding([7, 10])
            .width(Length::Fill)
            .style(theme::amoled_pick_list),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

fn archive_max_level(fmt: ArchiveFormat) -> u8 {
    match fmt {
        ArchiveFormat::Zst | ArchiveFormat::TarZst => 22,
        ArchiveFormat::Br => 11,
        _ => 9,
    }
}

fn mode_name(preset: CompressionPreset) -> &'static str {
    match preset {
        CompressionPreset::Lossless => "Sem perda",
        CompressionPreset::VisuallyLossless => "Visual intacto",
        CompressionPreset::Balanced => "Equilibrado",
        CompressionPreset::HighCompression => "Alta",
        CompressionPreset::Extreme => "Agressivo",
        CompressionPreset::TargetSize => "Tamanho alvo",
        CompressionPreset::Custom => "Manual",
    }
}

fn category_short(cat: FileCategory) -> &'static str {
    match cat {
        FileCategory::Video => "VIDEO",
        FileCategory::Image => "IMG",
        FileCategory::Audio => "AUDIO",
        FileCategory::Pdf => "PDF",
        FileCategory::Document => "DOC",
        FileCategory::Archive => "ARQ",
        FileCategory::Other => "OUTRO",
    }
}

fn format_mb(mb: f64) -> String {
    if (mb - mb.round()).abs() < 0.005 {
        format!("{mb:.0}")
    } else {
        format!("{mb:.1}")
    }
}

pub fn resolve_app_hw_accel(
    prefer_gpu: bool,
    preferred: xconversion_core::PreferredGpuVendor,
    gpu_caps: Option<&xconversion_core::GpuCapabilities>,
) -> HwAccel {
    if !prefer_gpu {
        return HwAccel::Cpu;
    }
    let amd_hw = if cfg!(target_os = "linux") {
        HwAccel::Vaapi
    } else {
        HwAccel::Amf
    };
    match preferred {
        xconversion_core::PreferredGpuVendor::Nvidia => HwAccel::Nvenc,
        xconversion_core::PreferredGpuVendor::Amd => amd_hw,
        xconversion_core::PreferredGpuVendor::Intel => HwAccel::Qsv,
        xconversion_core::PreferredGpuVendor::Auto => match gpu_caps.map(|g| g.primary_vendor) {
            Some(xconversion_core::GpuVendor::Nvidia) => HwAccel::Nvenc,
            Some(xconversion_core::GpuVendor::Amd) => amd_hw,
            Some(xconversion_core::GpuVendor::Intel) => HwAccel::Qsv,
            Some(xconversion_core::GpuVendor::CpuOnly) => HwAccel::Cpu,
            Some(xconversion_core::GpuVendor::MediaFoundation) | None => HwAccel::Auto,
        },
    }
}

fn hw_accel_badge(hw: HwAccel) -> (&'static str, bool) {
    match hw {
        HwAccel::Nvenc => ("NVENC", true),
        HwAccel::Amf => ("AMF", true),
        HwAccel::Qsv => ("QSV", true),
        HwAccel::Vaapi => ("VAAPI", true),
        HwAccel::Cpu => ("CPU", false),
        HwAccel::Auto => ("GPU Auto", false),
    }
}

pub fn open_in_file_manager(path: &std::path::Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|d| d.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        };
        let normalized = abs
            .canonicalize()
            .unwrap_or(abs)
            .to_string_lossy()
            .to_string();
        let clean = normalized
            .strip_prefix(r"\\?\UNC\")
            .map(|rest| format!(r"\\{rest}"))
            .or_else(|| normalized.strip_prefix(r"\\?\").map(str::to_string))
            .unwrap_or(normalized)
            .replace('/', "\\");

        if std::path::Path::new(&clean).exists() {
            if std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{clean}\""))
                .spawn()
                .is_ok()
            {
                return;
            }
        }
        let folder = std::path::Path::new(&clean)
            .parent()
            .unwrap_or_else(|| std::path::Path::new(&clean));
        let _ = std::process::Command::new("explorer.exe")
            .arg(folder)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let folder = path.parent().unwrap_or(path);
        let _ = open::that(folder);
    }
}

fn collect_files_recursive(dir: &PathBuf, out: &mut Vec<(PathBuf, u64)>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_files_recursive(&p, out);
            } else if p.is_file() {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                out.push((p, size));
            }
        }
    }
}
