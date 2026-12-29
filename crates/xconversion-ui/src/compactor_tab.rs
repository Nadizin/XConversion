use iced::widget::{
    button, checkbox, column, container, horizontal_rule, lazy, pick_list, progress_bar, row,
    slider, text, text_input, toggler, Space,
};
use iced::{Alignment, Color, Element, Length, Task};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use xcompactor_core::{
    config_for_preset, detect_category, run_batch, types::*, BatchCallbacks, BatchCancelHandle,
};
use xconversion_core::converter::format_bytes;
use xconversion_core::ResolvedLanguage;

use crate::theme;

const PROGRESS_THROTTLE: Duration = Duration::from_millis(80);

const MODES: [(CompressionPreset, &str, &str, &str, &str); 6] = [
    (CompressionPreset::Lossless, "Sem perda", "Zero perda", "Lossless", "Zero loss"),
    (CompressionPreset::VisuallyLossless, "Visual intacto", "Alta fidelidade", "Visually lossless", "High fidelity"),
    (CompressionPreset::Balanced, "Equilibrado", "Uso geral", "Balanced", "General use"),
    (CompressionPreset::HighCompression, "Alta", "Bem menor", "High", "Much smaller"),
    (CompressionPreset::Extreme, "Agressivo", "Redução máxima", "Aggressive", "Max reduction"),
    (CompressionPreset::Custom, "Manual", "Por parâmetro", "Custom", "By parameter"),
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

fn localize_opts<T: Copy + PartialEq>(
    items: &[(T, &'static str, &'static str)],
    lang: ResolvedLanguage,
) -> Vec<Opt<T>> {
    items
        .iter()
        .map(|&(val, pt, en)| Opt {
            val,
            label: lang.pick(pt, en),
        })
        .collect()
}

const VIDEO_CONTAINERS: &[(VideoContainer, &str, &str)] = &[
    (VideoContainer::Same, "Mesmo", "Same"),
    (VideoContainer::Mp4, "MP4", "MP4"),
    (VideoContainer::Mkv, "MKV", "MKV"),
    (VideoContainer::Webm, "WebM", "WebM"),
    (VideoContainer::Mov, "MOV", "MOV"),
    (VideoContainer::Avi, "AVI", "AVI"),
    (VideoContainer::Gif, "GIF", "GIF"),
];

const VIDEO_CODECS: &[(VideoCodec, &str, &str)] = &[
    (VideoCodec::Auto, "Auto (H.264)", "Auto (H.264)"),
    (VideoCodec::H264, "H.264 (AVC)", "H.264 (AVC)"),
    (VideoCodec::H265, "H.265 (HEVC)", "H.265 (HEVC)"),
    (VideoCodec::Av1, "AV1 (SVT-AV1)", "AV1 (SVT-AV1)"),
    (VideoCodec::Vp9, "VP9", "VP9"),
    (VideoCodec::Copy, "Copiar (Remux)", "Copy (Remux)"),
    (VideoCodec::Gif, "GIF (palette)", "GIF (palette)"),
];

const VIDEO_RATE_MODES: &[(VideoRateMode, &str, &str)] = &[
    (VideoRateMode::Crf, "Qualidade (CRF)", "Quality (CRF)"),
    (VideoRateMode::BitrateKbps, "Bitrate (kbps)", "Bitrate (kbps)"),
    (VideoRateMode::Lossless, "Sem perda", "Lossless"),
];

const VIDEO_RESOLUTIONS: &[(VideoResolution, &str, &str)] = &[
    (VideoResolution::Original, "Original", "Original"),
    (VideoResolution::P2160, "4K (2160p)", "4K (2160p)"),
    (VideoResolution::P1440, "1440p", "1440p"),
    (VideoResolution::P1080, "1080p", "1080p"),
    (VideoResolution::P720, "720p", "720p"),
    (VideoResolution::P480, "480p", "480p"),
    (VideoResolution::P360, "360p", "360p"),
    (VideoResolution::Custom, "Personalizada", "Custom"),
];

const HW_ACCELS: &[(HwAccel, &str, &str)] = &[
    (HwAccel::Auto, "Auto", "Auto"),
    (HwAccel::Cpu, "CPU", "CPU"),
    (HwAccel::Nvenc, "NVIDIA NVENC", "NVIDIA NVENC"),
    (HwAccel::Amf, "AMD AMF", "AMD AMF"),
    (HwAccel::Qsv, "Intel QSV", "Intel QSV"),
    (HwAccel::Vaapi, "VAAPI (Linux)", "VAAPI (Linux)"),
];

const VIDEO_SPEEDS: &[(VideoSpeedPreset, &str, &str)] = &[
    (VideoSpeedPreset::Ultrafast, "ultrafast", "ultrafast"),
    (VideoSpeedPreset::Superfast, "superfast", "superfast"),
    (VideoSpeedPreset::Veryfast, "veryfast", "veryfast"),
    (VideoSpeedPreset::Faster, "faster", "faster"),
    (VideoSpeedPreset::Fast, "fast", "fast"),
    (VideoSpeedPreset::Medium, "medium", "medium"),
    (VideoSpeedPreset::Slow, "slow", "slow"),
    (VideoSpeedPreset::Slower, "slower", "slower"),
    (VideoSpeedPreset::Veryslow, "veryslow", "veryslow"),
];

const VIDEO_FPS: &[(VideoFps, &str, &str)] = &[
    (VideoFps::Original, "Original", "Original"),
    (VideoFps::Fps60, "60 fps", "60 fps"),
    (VideoFps::Fps30, "30 fps", "30 fps"),
    (VideoFps::Fps24, "24 fps", "24 fps"),
    (VideoFps::Fps15, "15 fps", "15 fps"),
];

const VIDEO_PIX_FMTS: &[(VideoPixelFormat, &str, &str)] = &[
    (VideoPixelFormat::Original, "Original", "Original"),
    (VideoPixelFormat::Yuv420p, "8-bit (yuv420p)", "8-bit (yuv420p)"),
    (VideoPixelFormat::Yuv420p10le, "10-bit (yuv420p10le)", "10-bit (yuv420p10le)"),
];

const VIDEO_AUDIO_CODECS: &[(VideoAudioCodec, &str, &str)] = &[
    (VideoAudioCodec::Copy, "Copiar", "Copy"),
    (VideoAudioCodec::Aac, "AAC", "AAC"),
    (VideoAudioCodec::Opus, "Opus", "Opus"),
    (VideoAudioCodec::Mp3, "MP3", "MP3"),
    (VideoAudioCodec::Flac, "FLAC", "FLAC"),
    (VideoAudioCodec::None, "Remover áudio", "Remove audio"),
];

const VIDEO_AUDIO_BITRATES: &[(u32, &str, &str)] = &[
    (64, "64k", "64k"),
    (96, "96k", "96k"),
    (128, "128k", "128k"),
    (160, "160k", "160k"),
    (192, "192k", "192k"),
    (256, "256k", "256k"),
    (320, "320k", "320k"),
];

const IMAGE_FORMATS: &[(ImageOutputFormat, &str, &str)] = &[
    (ImageOutputFormat::Same, "Mesmo", "Same"),
    (ImageOutputFormat::Webp, "WebP", "WebP"),
    (ImageOutputFormat::Avif, "AVIF", "AVIF"),
    (ImageOutputFormat::Jpeg, "JPEG", "JPEG"),
    (ImageOutputFormat::Png, "PNG", "PNG"),
    (ImageOutputFormat::Png8, "PNG-8 (quantizado)", "PNG-8 (quantized)"),
    (ImageOutputFormat::Qoi, "QOI", "QOI"),
    (ImageOutputFormat::Tiff, "TIFF", "TIFF"),
    (ImageOutputFormat::Bmp, "BMP", "BMP"),
    (ImageOutputFormat::Ico, "ICO", "ICO"),
];

const IMAGE_RESIZE_MODES: &[(ImageResizeMode, &str, &str)] = &[
    (ImageResizeMode::None, "Manter original", "Keep original"),
    (ImageResizeMode::Percentage, "Porcentagem", "Percentage"),
    (ImageResizeMode::MaxDimensions, "Dimensão máxima", "Max dimensions"),
];

const OXIPNG_LEVELS: &[(u8, &str, &str)] = &[
    (0, "0", "0"),
    (1, "1", "1"),
    (2, "2", "2"),
    (3, "3", "3"),
    (4, "4", "4"),
    (5, "5", "5"),
    (6, "6", "6"),
];

const AVIF_SPEEDS: &[(u8, &str, &str)] = &[
    (1, "1", "1"),
    (2, "2", "2"),
    (3, "3", "3"),
    (4, "4", "4"),
    (5, "5", "5"),
    (6, "6", "6"),
    (7, "7", "7"),
    (8, "8", "8"),
    (9, "9", "9"),
    (10, "10", "10"),
];

const AUDIO_FORMATS: &[(AudioOutputFormat, &str, &str)] = &[
    (AudioOutputFormat::Same, "Mesmo", "Same"),
    (AudioOutputFormat::Opus, "Opus", "Opus"),
    (AudioOutputFormat::Mp3, "MP3", "MP3"),
    (AudioOutputFormat::Aac, "AAC (M4A)", "AAC (M4A)"),
    (AudioOutputFormat::Flac, "FLAC (lossless)", "FLAC (lossless)"),
    (AudioOutputFormat::Ogg, "OGG Vorbis", "OGG Vorbis"),
    (AudioOutputFormat::Wav, "WAV", "WAV"),
];

const AUDIO_BITRATES: &[(u32, &str, &str)] = &[
    (32, "32 kbps", "32 kbps"),
    (48, "48 kbps", "48 kbps"),
    (64, "64 kbps", "64 kbps"),
    (96, "96 kbps", "96 kbps"),
    (128, "128 kbps", "128 kbps"),
    (160, "160 kbps", "160 kbps"),
    (192, "192 kbps", "192 kbps"),
    (256, "256 kbps", "256 kbps"),
    (320, "320 kbps", "320 kbps"),
];

const AUDIO_CHANNELS: &[(AudioChannels, &str, &str)] = &[
    (AudioChannels::Original, "Original", "Original"),
    (AudioChannels::Mono, "Mono", "Mono"),
    (AudioChannels::Stereo, "Stereo", "Stereo"),
];

const AUDIO_SAMPLE_RATES: &[(AudioSampleRate, &str, &str)] = &[
    (AudioSampleRate::Original, "Original", "Original"),
    (AudioSampleRate::Hz48000, "48 kHz", "48 kHz"),
    (AudioSampleRate::Hz44100, "44.1 kHz", "44.1 kHz"),
    (AudioSampleRate::Hz24000, "24 kHz", "24 kHz"),
];

const PDF_MODES: &[(PdfMode, &str, &str)] = &[
    (PdfMode::Lossless, "Sem perda (streams)", "Lossless (streams)"),
    (PdfMode::Balanced, "Equilibrado (72%)", "Balanced (72%)"),
    (PdfMode::High, "Alta (52%)", "High (52%)"),
    (PdfMode::Extreme, "Agressivo (30% P&B)", "Aggressive (30% B&W)"),
    (PdfMode::Custom, "Manual", "Custom"),
];

const ARCHIVE_FORMATS: &[(ArchiveFormat, &str, &str)] = &[
    (ArchiveFormat::Zst, "Zstandard (.zst)", "Zstandard (.zst)"),
    (ArchiveFormat::Sevenz, "7-Zip LZMA2 (.7z)", "7-Zip LZMA2 (.7z)"),
    (ArchiveFormat::Zip, "ZIP (.zip)", "ZIP (.zip)"),
    (ArchiveFormat::Xz, "XZ / LZMA (.xz)", "XZ / LZMA (.xz)"),
    (ArchiveFormat::Br, "Brotli (.br)", "Brotli (.br)"),
    (ArchiveFormat::Gz, "Gzip (.gz)", "Gzip (.gz)"),
    (ArchiveFormat::Bz2, "BZip2 (.bz2)", "BZip2 (.bz2)"),
    (ArchiveFormat::TarZst, "TAR + Zstd (.tar.zst)", "TAR + Zstd (.tar.zst)"),
    (ArchiveFormat::TarXz, "TAR + XZ (.tar.xz)", "TAR + XZ (.tar.xz)"),
    (ArchiveFormat::TarGz, "TAR + Gzip (.tar.gz)", "TAR + Gzip (.tar.gz)"),
];

const ZIP_METHODS: &[(ZipMethod, &str, &str)] = &[
    (ZipMethod::Zstd, "Zstd", "Zstd"),
    (ZipMethod::Deflate, "Deflate", "Deflate"),
    (ZipMethod::Bzip2, "BZip2", "BZip2"),
    (ZipMethod::Store, "Store", "Store"),
];

const ARCHIVE_BUNDLE_MODES: &[(ArchiveBundleMode, &str, &str)] = &[
    (ArchiveBundleMode::Individual, "Um por arquivo", "One per file"),
    (ArchiveBundleMode::SingleArchive, "Pacote único", "Single archive"),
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
    FilesLoaded(Vec<(PathBuf, u64, FileCategory)>),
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
    pub rev: u64,
}

pub struct CompactorState {
    pub config: CompressionConfig,
    pub active_category: FileCategory,
    pub queue: Vec<CompactorItem>,
    id_index: HashMap<String, usize>,
    total_bytes: u64,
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
            id_index: HashMap::new(),
            total_bytes: 0,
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
    fn rebuild_index(&mut self) {
        self.id_index.clear();
        self.id_index.reserve(self.queue.len());
        self.total_bytes = 0;
        for (idx, item) in self.queue.iter().enumerate() {
            self.id_index.insert(item.id.clone(), idx);
            self.total_bytes += item.size_bytes;
        }
    }

    pub fn add_entries(&mut self, entries: Vec<(PathBuf, u64, FileCategory)>) {
        let mut seen: HashSet<PathBuf> = self.queue.iter().map(|i| i.path.clone()).collect();
        for (p, size_bytes, category) in entries {
            if !seen.insert(p.clone()) {
                continue;
            }
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string());
            let id = uuid::Uuid::new_v4().to_string();
            let idx = self.queue.len();
            self.id_index.insert(id.clone(), idx);
            self.total_bytes += size_bytes;
            self.queue.push(CompactorItem {
                id,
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
                rev: 0,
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

    pub fn apply_signal(&mut self, sig: CompactorSignal, lang: ResolvedLanguage) -> Option<String> {
        match sig {
            CompactorSignal::Progress(prog) => {
                if let Some(&idx) = self.id_index.get(&prog.id) {
                    if let Some(item) = self.queue.get_mut(idx) {
                        item.status = prog.status;
                        item.percent = prog.percent;
                        item.stage = prog.stage;
                        item.speed = prog.speed;
                        item.rev = item.rev.wrapping_add(1);
                    }
                }
                None
            }
            CompactorSignal::ItemDone(res) => {
                if let Some(&idx) = self.id_index.get(&res.id) {
                    if let Some(item) = self.queue.get_mut(idx) {
                        item.status = res.status;
                        item.percent = 100.0;
                        item.output_path = res.output_path.map(PathBuf::from);
                        item.output_size = Some(res.compressed_size);
                        item.saved_percent = Some(res.saved_percent);
                        item.error = res.error;
                        item.stage = res
                            .message
                            .unwrap_or_else(|| lang.pick("Concluído", "Done").into());
                        item.speed = None;
                        item.rev = item.rev.wrapping_add(1);
                    }
                }
                None
            }
            CompactorSignal::BatchDone(summary) => {
                self.is_running = false;
                self.cancel_handle = None;
                let saved = if summary.total_saved_bytes >= 0 {
                    match lang {
                        ResolvedLanguage::PtBr => format!(
                            "economizou {} ({:.1}%)",
                            format_bytes(sum_bytes(&summary)),
                            summary.total_saved_percent
                        ),
                        ResolvedLanguage::En => format!(
                            "saved {} ({:.1}%)",
                            format_bytes(sum_bytes(&summary)),
                            summary.total_saved_percent
                        ),
                    }
                } else {
                    lang.pick("sem redução líquida", "no net reduction").into()
                };
                let banner = Some(match lang {
                    ResolvedLanguage::PtBr => format!(
                        "Compactação concluída: {} ok, {} mantidos, {} erros — {saved}.",
                        summary.succeeded, summary.skipped, summary.failed
                    ),
                    ResolvedLanguage::En => format!(
                        "Compression complete: {} ok, {} kept, {} errors — {saved}.",
                        summary.succeeded, summary.skipped, summary.failed
                    ),
                });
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
        lang: ResolvedLanguage,
    ) -> (Task<CompactorMsg>, Option<String>) {
        match msg {
            CompactorMsg::PickFiles => {
                let title = lang
                    .pick(
                        "Selecionar arquivos para compactar",
                        "Select files to compress",
                    )
                    .to_string();
                let task = Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title(&title)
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
                                    let cat = detect_category(&p);
                                    (p, size, cat)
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
                let title = lang
                    .pick("Selecionar pasta para compactar", "Select folder to compress")
                    .to_string();
                let task = Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title(&title)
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
                                let cat = detect_category(&path);
                                vec![(path, size, cat)]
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
                    self.rebuild_index();
                }
            }
            CompactorMsg::ClearQueue => {
                if !self.is_running {
                    self.queue.clear();
                    self.id_index.clear();
                    self.total_bytes = 0;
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
                let title = lang
                    .pick("Escolher pasta de saída", "Choose output folder")
                    .to_string();
                let task = Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title(&title)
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
                    item.stage = lang.pick("Na fila", "Queued").into();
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
                return (
                    Task::none(),
                    Some(lang.pick("Compactação iniciada...", "Compression started...").into()),
                );
            }
            CompactorMsg::Cancel => {
                if let Some(handle) = &self.cancel_handle {
                    handle.cancel_all();
                }
                return (
                    Task::none(),
                    Some(lang.pick("Cancelando compactação...", "Canceling compression...").into()),
                );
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

    #[allow(clippy::too_many_arguments)]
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

        let entries: Vec<(PathBuf, u64, FileCategory)> = files
            .into_iter()
            .filter(|p| p.is_file())
            .map(|p| {
                let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                let cat = detect_category(&p);
                (p, size, cat)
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
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let mut col = column![].spacing(8);
        let running = self.is_running;
        for item in &self.queue {
            let key = (item.id.clone(), item.rev, running, false, lang);
            col = col.push(lazy(key, move |_| {
                view_queue_item_owned(item, running, false, lang, wrap)
            }));
        }
        theme::vscroll(col).into()
    }

    pub fn view<M: 'static + Clone>(
        &self,
        ffmpeg_ready: bool,
        app_hw: HwAccel,
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let mode_bar = self.view_mode_bar(lang, wrap);
        let left = self.view_queue_column(lang, wrap);
        let right = self.view_config_column(ffmpeg_ready, app_hw, lang, wrap);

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
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let mut r = row![text(lang.pick("Modo", "Mode")).size(12).color(theme::TEXT_MUTED)]
            .spacing(8)
            .align_y(Alignment::Center);

        for (preset, pt_title, pt_sub, en_title, en_sub) in MODES {
            let active = self.config.preset == preset;
            let (title_c, sub_c) = if active {
                (theme::BG_PURE_BLACK, Color::from_rgb(0.28, 0.28, 0.28))
            } else {
                (theme::TEXT_PRIMARY, theme::TEXT_MUTED)
            };
            r = r.push(
                button(
                    column![
                        text(lang.pick(pt_title, en_title)).size(12).color(title_c),
                        text(lang.pick(pt_sub, en_sub)).size(10).color(sub_c),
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
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let top_bar = row![
            button(text(lang.pick("+ Arquivos", "+ Files")).size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(wrap(CompactorMsg::PickFiles)),
            button(text(lang.pick("+ Pasta", "+ Folder")).size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(wrap(CompactorMsg::PickFolder)),
            Space::with_width(Length::Fill),
            button(text(lang.pick("Limpar", "Clear")).size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(wrap(CompactorMsg::ClearQueue)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let total_size = self.total_bytes;
        let queue_header = row![
            text(format!(
                "{} ({})",
                lang.pick("Fila", "Queue"),
                self.queue.len()
            ))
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
                    text(lang.pick(
                        "Arraste arquivos aqui ou clique em + Arquivos",
                        "Drag files here or click + Files"
                    ))
                    .size(13)
                    .color(theme::TEXT_MUTED),
                    text(lang.pick(
                        "Suporta vídeo, imagem, áudio, PDF, documentos e arquivos compactados.",
                        "Supports video, image, audio, PDF, documents, and archives."
                    ))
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
            let running = self.is_running;
            for item in &self.queue {
                let key = (item.id.clone(), item.rev, running, true, lang);
                col = col.push(lazy(key, move |_| {
                    view_queue_item_owned(item, running, true, lang, wrap)
                }));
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
            let summary_label = match lang {
                ResolvedLanguage::PtBr => format!(
                    "Resumo: {} ok  •  {} mantidos  •  {} erro",
                    sum.succeeded, sum.skipped, sum.failed
                ),
                ResolvedLanguage::En => format!(
                    "Summary: {} ok  •  {} kept  •  {} failed",
                    sum.succeeded, sum.skipped, sum.failed
                ),
            };
            let mut sum_row = row![
                text(summary_label).size(11).color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                text(saved_txt).size(12).color(theme::ACCENT_OK),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            if let Some(first_out) = self.first_output_path() {
                sum_row = sum_row.push(
                    button(text(lang.pick("Abrir pasta", "Open folder")).size(11))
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
        let out_chevron = if self.output_options_open { "-" } else { "+" };
        footer = footer.push(
            button(
                row![
                    text(lang.pick("Opções de saída", "Output options"))
                        .size(12)
                        .color(theme::TEXT_MUTED),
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
                .unwrap_or_else(|| lang.pick("Mesma pasta do original", "Same folder as original"));

            footer = footer.push(
                container(
                    column![
                        checkbox(
                            lang.pick(
                                "Manter original se não diminuir",
                                "Keep original if not smaller"
                            ),
                            self.config.keep_smaller_only
                        )
                        .size(14)
                        .text_size(12)
                        .style(theme::amoled_checkbox)
                        .on_toggle(move |v| wrap(CompactorMsg::ToggleKeepSmaller(v))),
                        checkbox(
                            lang.pick("Sobrescrever existentes", "Overwrite existing"),
                            self.config.overwrite
                        )
                        .size(14)
                        .text_size(12)
                        .style(theme::amoled_checkbox)
                        .on_toggle(move |v| wrap(CompactorMsg::ToggleOverwrite(v))),
                        row![
                            text(lang.pick("Sufixo", "Suffix"))
                                .size(11)
                                .color(theme::TEXT_MUTED),
                            text_input("_xc", &self.config.output_suffix)
                                .size(12)
                                .padding(5)
                                .width(Length::Fixed(80.0))
                                .style(theme::amoled_text_input)
                                .on_input(move |s| wrap(CompactorMsg::SuffixChanged(s))),
                            Space::with_width(Length::Fill),
                            button(text(lang.pick("Escolher", "Choose")).size(11))
                                .padding([5, 10])
                                .style(theme::ghost_button)
                                .on_press(wrap(CompactorMsg::PickOutputDir)),
                            button(text(lang.pick("Padrão", "Default")).size(11))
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
            row![button(
                text(lang.pick("Cancelar compactação", "Cancel compression")).size(13)
            )
            .padding([9, 18])
            .width(Length::Fill)
            .style(theme::danger_button)
            .on_press(wrap(CompactorMsg::Cancel)),]
        } else {
            let mut btn = button(
                text(format!(
                    "{} ({})",
                    lang.pick("Compactar", "Compress"),
                    self.queue.len()
                ))
                .size(13),
            )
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

    fn view_config_column<M: 'static + Clone>(
        &self,
        ffmpeg_ready: bool,
        app_hw: HwAccel,
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        // Header: Active mode name + encoder badge + FFmpeg badge
        let mode_title = mode_name(self.config.preset, lang);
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
            cat_btn(lang.pick("Vídeo", "Video"), FileCategory::Video, self.active_category, wrap),
            cat_btn(lang.pick("Imagem", "Image"), FileCategory::Image, self.active_category, wrap),
            cat_btn(lang.pick("Áudio", "Audio"), FileCategory::Audio, self.active_category, wrap),
        ]
        .spacing(6);
        let cat_row2 = row![
            cat_btn("PDF", FileCategory::Pdf, self.active_category, wrap),
            cat_btn("Docs", FileCategory::Document, self.active_category, wrap),
            cat_btn(lang.pick("Arquivos", "Archives"), FileCategory::Archive, self.active_category, wrap),
        ]
        .spacing(6);

        // 2) Global max file size limit card
        let mut limit_inner = column![
            checkbox(
                lang.pick("Limite máximo de tamanho", "Maximum file size limit"),
                self.config.size_limit_enabled
            )
            .size(15)
            .text_size(12)
            .style(theme::amoled_checkbox)
            .on_toggle(move |v| wrap(CompactorMsg::ToggleSizeLimit(v))),
            text(lang.pick(
                "Se o arquivo passar do limite, o XCompactor reencoda automaticamente para caber.",
                "If the file exceeds the limit, XCompactor automatically re-encodes to fit."
            ))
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
            FileCategory::Video => self.view_video_controls(lang, wrap),
            FileCategory::Image => self.view_image_controls(lang, wrap),
            FileCategory::Audio => self.view_audio_controls(lang, wrap),
            FileCategory::Pdf => self.view_pdf_controls(lang, wrap),
            FileCategory::Document => self.view_doc_controls(lang, wrap),
            FileCategory::Archive | FileCategory::Other => self.view_archive_controls(lang, wrap),
        };

        // 4) Summary footer
        let summary_sec = self.view_summary(lang);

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
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let v = &self.config.video;
        let mut col = column![
            row![
                labelled_pick(
                    lang.pick("Formato", "Container"),
                    VIDEO_CONTAINERS,
                    v.container,
                    lang,
                    move |x| wrap(CompactorMsg::VideoContainer(x)),
                ),
                labelled_pick("Codec", VIDEO_CODECS, v.codec, lang, move |x| {
                    wrap(CompactorMsg::VideoCodec(x))
                }),
            ]
            .spacing(10),
            row![
                labelled_pick(
                    lang.pick("Controle de taxa", "Rate control"),
                    VIDEO_RATE_MODES,
                    v.rate_mode,
                    lang,
                    move |x| wrap(CompactorMsg::VideoRateMode(x)),
                ),
                labelled_pick(
                    lang.pick("Resolução", "Resolution"),
                    VIDEO_RESOLUTIONS,
                    v.resolution,
                    lang,
                    move |x| wrap(CompactorMsg::VideoResolution(x)),
                ),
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
                        text(lang.pick(
                            "0 sem perda / 51 menor arquivo",
                            "0 lossless / 51 smallest file"
                        ))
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
                        text(lang.pick("Largura máx. (px)", "Max width (px)"))
                            .size(11)
                            .color(theme::TEXT_MUTED),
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
                        text(lang.pick("Altura máx. (px)", "Max height (px)"))
                            .size(11)
                            .color(theme::TEXT_MUTED),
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
            lang.pick("Controles avançados", "Advanced controls"),
            self.video_advanced_open,
            wrap(CompactorMsg::ToggleVideoAdvanced),
        ));

        if self.video_advanced_open {
            col = col.push(
                column![
                    row![
                        labelled_pick(
                            lang.pick("Aceleração GPU", "GPU acceleration"),
                            HW_ACCELS,
                            v.hw_accel,
                            lang,
                            move |x| wrap(CompactorMsg::VideoHwAccel(x)),
                        ),
                        labelled_pick(
                            lang.pick("Velocidade", "Speed"),
                            VIDEO_SPEEDS,
                            v.speed_preset,
                            lang,
                            move |x| wrap(CompactorMsg::VideoSpeed(x)),
                        ),
                    ]
                    .spacing(10),
                    row![
                        labelled_pick("FPS", VIDEO_FPS, v.fps, lang, move |x| {
                            wrap(CompactorMsg::VideoFps(x))
                        }),
                        labelled_pick(
                            "Pixel format",
                            VIDEO_PIX_FMTS,
                            v.pixel_format,
                            lang,
                            move |x| wrap(CompactorMsg::VideoPixFmt(x)),
                        ),
                    ]
                    .spacing(10),
                    row![
                        labelled_pick(
                            lang.pick("Codec de áudio", "Audio codec"),
                            VIDEO_AUDIO_CODECS,
                            v.audio_codec,
                            lang,
                            move |x| wrap(CompactorMsg::VideoAudioCodec(x)),
                        ),
                        labelled_pick(
                            lang.pick("Áudio kbps", "Audio kbps"),
                            VIDEO_AUDIO_BITRATES,
                            v.audio_bitrate_kbps,
                            lang,
                            move |x| wrap(CompactorMsg::VideoAudioBitrate(x)),
                        ),
                    ]
                    .spacing(10),
                    toggle_line(
                        lang.pick("Encoding em 2 passagens (2-pass)", "2-pass encoding"),
                        v.two_pass,
                        move |x| wrap(CompactorMsg::VideoTwoPass(x)),
                    ),
                    toggle_line(
                        lang.pick("Faststart (streaming web MP4)", "Faststart (web MP4)"),
                        v.faststart,
                        move |x| wrap(CompactorMsg::VideoFaststart(x)),
                    ),
                    toggle_line(
                        lang.pick("Remover metadados", "Strip metadata"),
                        v.strip_metadata,
                        move |x| wrap(CompactorMsg::VideoStripMetadata(x)),
                    ),
                ]
                .spacing(10),
            );
        }

        col.into()
    }

    fn view_image_controls<M: 'static + Clone>(
        &self,
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let im = &self.config.image;
        let mut col = column![
            row![
                labelled_pick(
                    lang.pick("Formato de saída", "Output format"),
                    IMAGE_FORMATS,
                    im.format,
                    lang,
                    move |x| wrap(CompactorMsg::ImageFormat(x)),
                ),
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
                        text(lang.pick("Qualidade", "Quality"))
                            .size(11)
                            .color(theme::TEXT_MUTED),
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
            lang.pick("Controles avançados", "Advanced controls"),
            self.image_advanced_open,
            wrap(CompactorMsg::ToggleImageAdvanced),
        ));

        if self.image_advanced_open {
            let mut adv = column![
                row![
                    labelled_pick("Oxipng (0-6)", OXIPNG_LEVELS, im.oxipng_level, lang, move |x| {
                        wrap(CompactorMsg::ImageOxiLevel(x))
                    }),
                    labelled_pick(
                        "AVIF speed (1-10)",
                        AVIF_SPEEDS,
                        im.avif_speed,
                        lang,
                        move |x| wrap(CompactorMsg::ImageAvifSpeed(x)),
                    ),
                ]
                .spacing(10),
                labelled_pick(
                    lang.pick("Redimensionar", "Resize"),
                    IMAGE_RESIZE_MODES,
                    im.resize_mode,
                    lang,
                    move |x| wrap(CompactorMsg::ImageResizeMode(x)),
                ),
            ]
            .spacing(10);

            match im.resize_mode {
                ImageResizeMode::Percentage => {
                    adv = adv.push(
                        column![
                            row![
                                text(lang.pick("Escala", "Scale"))
                                    .size(11)
                                    .color(theme::TEXT_MUTED),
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
                                text(lang.pick("Largura máx. (px)", "Max width (px)"))
                                    .size(11)
                                    .color(theme::TEXT_MUTED),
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
                                text(lang.pick("Altura máx. (px)", "Max height (px)"))
                                    .size(11)
                                    .color(theme::TEXT_MUTED),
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
                    lang.pick("Zopfli (PNG extra, mais lento)", "Zopfli (extra PNG, slower)"),
                    im.zopfli,
                    move |x| wrap(CompactorMsg::ImageZopfli(x)),
                ))
                .push(toggle_line(
                    lang.pick("JPEG progressivo", "Progressive JPEG"),
                    im.progressive_jpeg,
                    move |x| wrap(CompactorMsg::ImageProgressive(x)),
                ))
                .push(toggle_line(
                    lang.pick("Escala de cinza", "Grayscale"),
                    im.grayscale,
                    move |x| wrap(CompactorMsg::ImageGrayscale(x)),
                ))
                .push(toggle_line(
                    lang.pick("Remover EXIF/metadados", "Strip EXIF/metadata"),
                    im.strip_metadata,
                    move |x| wrap(CompactorMsg::ImageStripMetadata(x)),
                ));

            col = col.push(adv);
        }

        col.into()
    }

    fn view_audio_controls<M: 'static + Clone>(
        &self,
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let a = &self.config.audio;
        column![
            row![
                labelled_pick(
                    lang.pick("Formato", "Format"),
                    AUDIO_FORMATS,
                    a.format,
                    lang,
                    move |x| wrap(CompactorMsg::AudioFormat(x)),
                ),
                labelled_pick("Bitrate", AUDIO_BITRATES, a.bitrate_kbps, lang, move |x| {
                    wrap(CompactorMsg::AudioBitrate(x))
                }),
            ]
            .spacing(10),
            row![
                labelled_pick(
                    lang.pick("Canais", "Channels"),
                    AUDIO_CHANNELS,
                    a.channels,
                    lang,
                    move |x| wrap(CompactorMsg::AudioChannels(x)),
                ),
                labelled_pick("Sample rate", AUDIO_SAMPLE_RATES, a.sample_rate, lang, move |x| {
                    wrap(CompactorMsg::AudioSampleRate(x))
                }),
            ]
            .spacing(10),
            toggle_line(
                lang.pick("Remover metadados", "Strip metadata"),
                a.strip_metadata,
                move |x| wrap(CompactorMsg::AudioStripMetadata(x)),
            ),
        ]
        .spacing(10)
        .into()
    }

    fn view_pdf_controls<M: 'static + Clone>(
        &self,
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let p = &self.config.pdf;
        let mut col = column![labelled_pick(
            lang.pick("Modo PDF", "PDF mode"),
            PDF_MODES,
            p.mode,
            lang,
            move |x| wrap(CompactorMsg::PdfMode(x)),
        )]
        .spacing(10);

        if p.mode != PdfMode::Lossless {
            col = col
                .push(
                    column![
                        row![
                            text(lang.pick("Qualidade das imagens", "Image quality"))
                                .size(11)
                                .color(theme::TEXT_MUTED),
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
                        text(lang.pick("Dimensão máx. imagem (px)", "Max image dimension (px)"))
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
                lang.pick("Converter imagens para P&B", "Convert images to B&W"),
                p.grayscale,
                move |x| wrap(CompactorMsg::PdfGrayscale(x)),
            ))
            .push(toggle_line(
                lang.pick("Remover metadados do PDF", "Strip PDF metadata"),
                p.strip_metadata,
                move |x| wrap(CompactorMsg::PdfStripMetadata(x)),
            ));

        col.into()
    }

    fn view_doc_controls<M: 'static + Clone>(
        &self,
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let d = &self.config.document;
        column![
            toggle_line(
                lang.pick(
                    "Recomprimir imagens internas (DOCX/PPTX/XLSX/EPUB)",
                    "Recompress embedded images (DOCX/PPTX/XLSX/EPUB)"
                ),
                d.recompress_office_media,
                move |x| wrap(CompactorMsg::DocRecompressMedia(x)),
            ),
            toggle_line(
                lang.pick("Minificar SVG e JSON", "Minify SVG and JSON"),
                d.minify_svg_json,
                move |x| wrap(CompactorMsg::DocMinify(x)),
            ),
            column![
                row![
                    text(lang.pick("Qualidade das imagens", "Image quality"))
                        .size(11)
                        .color(theme::TEXT_MUTED),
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
        lang: ResolvedLanguage,
        wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
    ) -> Element<'_, M> {
        let ar = &self.config.archive;
        let max_level = archive_max_level(ar.format);
        let level = ar.level.clamp(1, max_level);

        let mut col = column![row![
            labelled_pick(
                lang.pick("Algoritmo", "Algorithm"),
                ARCHIVE_FORMATS,
                ar.format,
                lang,
                move |x| wrap(CompactorMsg::ArchiveFormat(x)),
            ),
            column![
                text(format!("{} {level}", lang.pick("Nível", "Level")))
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
                lang.pick("Método ZIP", "ZIP method"),
                ZIP_METHODS,
                ar.zip_method,
                lang,
                move |x| wrap(CompactorMsg::ArchiveZipMethod(x)),
            ));
        }

        col = col
            .push(toggle_line(
                lang.pick("Empacotar tudo (.zst/.7z/.zip)", "Pack everything (.zst/.7z/.zip)"),
                self.config.force_archive_all,
                move |x| wrap(CompactorMsg::ToggleForceArchive(x)),
            ))
            .push(toggle_line(
                lang.pick("Extrair arquivos (descompactar)", "Extract archives (decompress)"),
                ar.extract_mode,
                move |x| wrap(CompactorMsg::ArchiveExtractMode(x)),
            ));

        if self.config.force_archive_all {
            col = col.push(labelled_pick(
                lang.pick("Saída", "Output"),
                ARCHIVE_BUNDLE_MODES,
                ar.bundle_mode,
                lang,
                move |x| wrap(CompactorMsg::ArchiveBundleMode(x)),
            ));
            if ar.bundle_mode == ArchiveBundleMode::SingleArchive {
                col = col.push(
                    column![
                        text(lang.pick("Nome do pacote", "Bundle name"))
                            .size(11)
                            .color(theme::TEXT_MUTED),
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

    fn view_summary<'a, M: 'static>(&self, lang: ResolvedLanguage) -> Element<'a, M> {
        let cfg = &self.config;
        let mut col = column![text(lang.pick("Resumo atual", "Current summary"))
            .size(12)
            .color(theme::TEXT_MUTED)]
        .spacing(4);

        match self.active_category {
            FileCategory::Video => {
                let container_str = match cfg.video.container {
                    VideoContainer::Same => lang.pick("MESMO", "SAME"),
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
                col = col.push(summary_row(
                    lang.pick("Saída", "Output"),
                    format!("{container_str} / {codec_str}"),
                    None,
                ));
                let rate = match cfg.video.rate_mode {
                    VideoRateMode::Crf => format!("CRF {}", cfg.video.crf),
                    VideoRateMode::TargetSizeMb => {
                        format!("{} MB", format_mb(cfg.video.target_size_mb))
                    }
                    VideoRateMode::BitrateKbps => format!("{} kbps", cfg.video.bitrate_kbps),
                    VideoRateMode::Lossless => "lossless".into(),
                };
                col = col.push(summary_row(lang.pick("Taxa", "Rate"), rate, None));
                let audio = match cfg.video.audio_codec {
                    VideoAudioCodec::None => lang.pick("mudo", "mute").into(),
                    VideoAudioCodec::Copy => "copy".into(),
                    VideoAudioCodec::Aac => format!("aac {}k", cfg.video.audio_bitrate_kbps),
                    VideoAudioCodec::Opus => format!("opus {}k", cfg.video.audio_bitrate_kbps),
                    VideoAudioCodec::Mp3 => format!("mp3 {}k", cfg.video.audio_bitrate_kbps),
                    VideoAudioCodec::Flac => format!("flac {}k", cfg.video.audio_bitrate_kbps),
                };
                col = col.push(summary_row(lang.pick("Áudio", "Audio"), audio, None));
            }
            FileCategory::Image => {
                col = col.push(summary_row(
                    lang.pick("Saída", "Output"),
                    format!("{:?}", cfg.image.format).to_uppercase(),
                    None,
                ));
                col = col.push(summary_row(
                    lang.pick("Qualidade", "Quality"),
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
                    lang.pick("Saída", "Output"),
                    format!("{:?} {}k", cfg.audio.format, cfg.audio.bitrate_kbps).to_lowercase(),
                    None,
                ));
            }
            FileCategory::Pdf => {
                col = col.push(summary_row(
                    lang.pick("Modo", "Mode"),
                    format!("{:?} ({}%)", cfg.pdf.mode, cfg.pdf.image_quality).to_lowercase(),
                    None,
                ));
            }
            FileCategory::Document => {
                col = col.push(summary_row(
                    lang.pick("Imagens", "Images"),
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
                    lang.pick("Formato", "Format"),
                    format!("{:?} (L{})", cfg.archive.format, cfg.archive.level).to_lowercase(),
                    None,
                ));
            }
        }

        col = col
            .push(summary_row(
                lang.pick("Limite", "Limit"),
                if cfg.size_limit_enabled {
                    format!("<= {} MB", format_mb(cfg.max_size_mb))
                } else {
                    lang.pick("Sem limite", "No limit").into()
                },
                if cfg.size_limit_enabled {
                    Some(theme::TEXT_PRIMARY)
                } else {
                    Some(theme::TEXT_MUTED)
                },
            ))
            .push(summary_row(
                lang.pick("Sufixo de saída", "Output suffix"),
                if cfg.overwrite {
                    lang.pick("sobrescrever", "overwrite").into()
                } else {
                    cfg.output_suffix.clone()
                },
                None,
            ))
            .push(summary_row(
                lang.pick("Proteção", "Safety"),
                if cfg.keep_smaller_only {
                    lang.pick("mantém menor", "keep smaller").into()
                } else {
                    lang.pick("sempre salvar", "always save").into()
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
    label: &'a str,
    open: bool,
    on_press: M,
) -> Element<'a, M> {
    let chevron = if open { "-" } else { "+" };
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
    label: &'a str,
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
    label: &'a str,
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
    title: &'a str,
    items: &[(T, &'static str, &'static str)],
    selected: T,
    lang: ResolvedLanguage,
    on_select: impl Fn(T) -> M + 'a,
) -> Element<'a, M>
where
    T: Copy + PartialEq + Eq + 'static,
    M: Clone + 'a,
{
    let options = localize_opts(items, lang);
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

fn mode_name(preset: CompressionPreset, lang: ResolvedLanguage) -> &'static str {
    match preset {
        CompressionPreset::Lossless => lang.pick("Sem perda", "Lossless"),
        CompressionPreset::VisuallyLossless => lang.pick("Visual intacto", "Visually lossless"),
        CompressionPreset::Balanced => lang.pick("Equilibrado", "Balanced"),
        CompressionPreset::HighCompression => lang.pick("Alta", "High"),
        CompressionPreset::Extreme => lang.pick("Agressivo", "Aggressive"),
        CompressionPreset::TargetSize => lang.pick("Tamanho alvo", "Target size"),
        CompressionPreset::Custom => lang.pick("Manual", "Custom"),
    }
}

fn category_short(cat: FileCategory, lang: ResolvedLanguage) -> &'static str {
    match cat {
        FileCategory::Video => lang.pick("VÍDEO", "VIDEO"),
        FileCategory::Image => "IMG",
        FileCategory::Audio => lang.pick("ÁUDIO", "AUDIO"),
        FileCategory::Pdf => "PDF",
        FileCategory::Document => "DOC",
        FileCategory::Archive => lang.pick("ARQ", "ARC"),
        FileCategory::Other => lang.pick("OUTRO", "OTHER"),
    }
}

fn sum_bytes(summary: &BatchSummary) -> u64 {
    summary.total_saved_bytes.max(0) as u64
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

        if std::path::Path::new(&clean).exists()
            && std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{clean}\""))
                .spawn()
                .is_ok()
        {
            return;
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

fn view_queue_item_owned<M: 'static + Clone>(
    item: &CompactorItem,
    is_running: bool,
    show_send_to_converter: bool,
    lang: ResolvedLanguage,
    wrap: impl Fn(CompactorMsg) -> M + Copy + 'static,
) -> Element<'static, M> {
    let cat_badge = category_short(item.category, lang);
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
            .unwrap_or_else(|| lang.pick("Erro ao compactar", "Compression error").into()),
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
        text(item.name.clone()).size(12).color(theme::TEXT_PRIMARY),
        Space::with_width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if !is_running {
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
            let mut actions = row![button(
                text(lang.pick("Abrir pasta", "Open folder")).size(11)
            )
            .padding([3, 9])
            .style(theme::ghost_button)
            .on_press(wrap(CompactorMsg::OpenOutputFolder(out.clone())))]
            .spacing(6);
            if show_send_to_converter {
                actions = actions.push(
                    button(text(lang.pick("Enviar p/ Converter", "Send to Converter")).size(11))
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

fn collect_files_recursive(dir: &PathBuf, out: &mut Vec<(PathBuf, u64, FileCategory)>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_files_recursive(&p, out);
            } else if p.is_file() {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let cat = detect_category(&p);
                out.push((p, size, cat));
            }
        }
    }
}
