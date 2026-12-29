use eframe::egui::{self, Color32, Margin, RichText, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

use xcompactor_core::{
    config_for_preset, detect_category, run_batch, types::*, BatchCallbacks, BatchCancelHandle,
};
use xconversion_core::converter::format_bytes;
#[cfg(not(target_os = "android"))]
use xconversion_core::EngineManager;
use xconversion_core::{
    extra_pack_presets, AppConfig, AppLanguage, AppPaths, ConversionEvent, ConversionJob,
    ConversionManager, ExtraPackId, Preset, ProgressMetrics, ResolvedLanguage,
};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MobileTab {
    Converter,
    Compactor,
    Settings,
}

#[derive(Debug, Clone)]
enum FfmpegState {
    Preparing,
    Ready { ffmpeg: PathBuf, ffprobe: PathBuf },
    Unavailable(String),
}

#[derive(Debug, Clone)]
enum ConvPhase {
    Queued,
    Running(ProgressMetrics),
    Completed {
        elapsed_secs: f64,
        input_size: u64,
        output_size: u64,
        output_count: usize,
        exported: Option<String>,
    },
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone)]
struct ConvJobCard {
    id: usize,
    input: PathBuf,
    output: PathBuf,
    preset_name: String,
    phase: ConvPhase,
}

#[derive(Debug, Clone)]
enum ConvSignal {
    Event(ConversionEvent),
    Done,
}

#[derive(Debug, Clone)]
enum CmpSignal {
    Progress(JobProgress),
    ItemDone(JobResult),
    BatchDone(BatchSummary),
}

struct CmpCallbacks {
    tx: mpsc::UnboundedSender<CmpSignal>,
}

impl BatchCallbacks for CmpCallbacks {
    fn on_progress(&self, progress: JobProgress) {
        let _ = self.tx.send(CmpSignal::Progress(progress));
    }

    fn on_item_done(&self, result: JobResult) {
        let _ = self.tx.send(CmpSignal::ItemDone(result));
    }
}

#[derive(Debug, Clone)]
struct CmpItem {
    id: String,
    path: PathBuf,
    name: String,
    category: FileCategory,
    size_bytes: u64,
    status: JobStatus,
    percent: f64,
    stage: String,
    output_path: Option<PathBuf>,
    output_size: Option<u64>,
    saved_percent: Option<f64>,
    exported: Option<String>,
    error: Option<String>,
}

const MODES: [(CompressionPreset, &str, &str, &str, &str); 6] = [
    (
        CompressionPreset::Lossless,
        "Sem perda",
        "Zero perda",
        "Lossless",
        "Zero loss",
    ),
    (
        CompressionPreset::VisuallyLossless,
        "Visual intacto",
        "Alta fidelidade",
        "Visually lossless",
        "High fidelity",
    ),
    (
        CompressionPreset::Balanced,
        "Equilibrado",
        "Uso geral",
        "Balanced",
        "General use",
    ),
    (
        CompressionPreset::HighCompression,
        "Alta",
        "Bem menor",
        "High",
        "Much smaller",
    ),
    (
        CompressionPreset::Extreme,
        "Agressivo",
        "Redução máxima",
        "Aggressive",
        "Max reduction",
    ),
    (
        CompressionPreset::Custom,
        "Manual",
        "Por parâmetro",
        "Custom",
        "By parameter",
    ),
];

const CATEGORIES: [(FileCategory, &str, &str); 6] = [
    (FileCategory::Video, "Vídeo", "Video"),
    (FileCategory::Image, "Imagem", "Image"),
    (FileCategory::Audio, "Áudio", "Audio"),
    (FileCategory::Pdf, "PDF", "PDF"),
    (FileCategory::Document, "Docs", "Docs"),
    (FileCategory::Archive, "Arquivos", "Archives"),
];

const SETTINGS_PRESET_CATEGORIES: [(&str, &str, &str); 5] = [
    ("Image", "Imagem", "Image"),
    ("Video", "Vídeo", "Video"),
    ("Audio", "Áudio", "Audio"),
    ("Data", "Dados", "Data"),
    ("Archive", "Arquivos", "Archives"),
];

const SIZE_PRESETS: [(f64, &str); 5] = [
    (8.0, "8 MB"),
    (10.0, "10 MB"),
    (16.0, "16 MB"),
    (25.0, "25 MB"),
    (50.0, "50 MB"),
];

pub struct XConversionMobileApp {
    rt: tokio::runtime::Runtime,
    paths: AppPaths,
    config: AppConfig,
    system_lang_tag: Option<String>,
    tab: MobileTab,
    picker_target: MobileTab,
    picker_waiting: bool,
    banner: Option<(String, Color32)>,

    ffmpeg_state: FfmpegState,
    ffmpeg_rx: mpsc::UnboundedReceiver<FfmpegState>,

    // Converter state
    conv_files: Vec<PathBuf>,
    conv_preset_id: String,
    conv_transforms_open: bool,
    conv_jobs: Vec<ConvJobCard>,
    conv_running: bool,
    conv_cancel: Arc<AtomicBool>,
    conv_tx: mpsc::UnboundedSender<ConvSignal>,
    conv_rx: mpsc::UnboundedReceiver<ConvSignal>,

    // Compactor state
    cmp_cfg: CompressionConfig,
    cmp_category: FileCategory,
    cmp_queue: Vec<CmpItem>,
    cmp_running: bool,
    cmp_cancel: Option<BatchCancelHandle>,
    cmp_summary: Option<BatchSummary>,
    cmp_max_size_text: String,
    cmp_video_adv_open: bool,
    cmp_image_adv_open: bool,
    cmp_tx: mpsc::UnboundedSender<CmpSignal>,
    cmp_rx: mpsc::UnboundedReceiver<CmpSignal>,

    // Settings state
    settings_presets_open: bool,
    settings_presets_category: String,
}

impl XConversionMobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_amoled_theme(&cc.egui_ctx);

        let rt = tokio::runtime::Runtime::new().expect("Falha ao iniciar runtime Tokio");
        let paths = resolve_paths();
        let _ = paths.ensure_dirs();
        let mut config = AppConfig::load_or_create(&paths).unwrap_or_default();
        let system_lang_tag = resolve_system_lang_tag();

        // Enable 100% pure-Rust extra packs offline on mobile
        let mut changed = false;
        for pack in [ExtraPackId::DataStructured, ExtraPackId::Archives] {
            if !config.installed_extras.contains(&pack) {
                config.installed_extras.push(pack);
                for preset in extra_pack_presets(pack) {
                    if !config.presets.iter().any(|p| p.id == preset.id) {
                        config.presets.push(preset);
                    }
                }
                changed = true;
            }
        }
        if changed {
            let _ = config.save(&paths);
        }

        let cmp_cfg = config_for_preset(CompressionPreset::Balanced);
        let cmp_max_size_text = format_mb(cmp_cfg.max_size_mb);

        let (ffmpeg_tx, ffmpeg_rx) = mpsc::unbounded_channel();
        let (conv_tx, conv_rx) = mpsc::unbounded_channel();
        let (cmp_tx, cmp_rx) = mpsc::unbounded_channel();

        // Initialize bundled FFmpeg in the background so UI opens immediately
        let init_paths = paths.clone();
        rt.spawn(async move {
            #[cfg(target_os = "android")]
            {
                let _ = init_paths;
                let res = tokio::task::spawn_blocking(crate::platform_android::setup_bundled_ffmpeg)
                    .await
                    .unwrap_or_else(|e| Err(format!("Falha ao preparar FFmpeg: {e}")));
                let state = match res {
                    Ok((ffmpeg, ffprobe)) => FfmpegState::Ready { ffmpeg, ffprobe },
                    Err(err) => FfmpegState::Unavailable(err),
                };
                let _ = ffmpeg_tx.send(state);
            }
            #[cfg(not(target_os = "android"))]
            {
                let mgr = EngineManager::new(init_paths);
                let st = mgr.status(false).await;
                let state = match (st.ffmpeg_path, st.ffprobe_path) {
                    (Some(ffmpeg), Some(ffprobe)) => {
                        xcompactor_core::set_custom_ffmpeg_path(Some(
                            ffmpeg.to_string_lossy().into_owned(),
                        ));
                        FfmpegState::Ready { ffmpeg, ffprobe }
                    }
                    _ => FfmpegState::Unavailable("FFmpeg unavailable".into()),
                };
                let _ = ffmpeg_tx.send(state);
            }
        });

        Self {
            rt,
            paths,
            config,
            system_lang_tag,
            tab: MobileTab::Converter,
            picker_target: MobileTab::Converter,
            picker_waiting: false,
            banner: None,
            ffmpeg_state: FfmpegState::Preparing,
            ffmpeg_rx,
            conv_files: Vec::new(),
            conv_preset_id: String::new(),
            conv_transforms_open: false,
            conv_jobs: Vec::new(),
            conv_running: false,
            conv_cancel: Arc::new(AtomicBool::new(false)),
            conv_tx,
            conv_rx,
            cmp_cfg,
            cmp_category: FileCategory::Video,
            cmp_queue: Vec::new(),
            cmp_running: false,
            cmp_cancel: None,
            cmp_summary: None,
            cmp_max_size_text,
            cmp_video_adv_open: false,
            cmp_image_adv_open: false,
            cmp_tx,
            cmp_rx,
            settings_presets_open: false,
            settings_presets_category: "Image".into(),
        }
    }

    fn lang(&self) -> ResolvedLanguage {
        self.config
            .language
            .resolve_with_system(self.system_lang_tag.as_deref())
    }

    fn sync_conv_preset_to_files(&mut self) {
        self.conv_preset_id = self
            .config
            .recommended_preset_for_batch(&self.conv_files, &self.conv_preset_id)
            .unwrap_or_default();
    }

    fn has_compatible_conv_preset(&self) -> bool {
        if self.conv_files.is_empty() || self.conv_preset_id.is_empty() {
            return false;
        }
        self.config
            .analyze_batch_compatibility(&self.conv_files)
            .compatible
            .iter()
            .any(|p| p.id == self.conv_preset_id)
    }

    fn request_pick_files(&mut self, target: MobileTab) {
        self.picker_target = target;
        self.picker_waiting = true;
        #[cfg(target_os = "android")]
        crate::platform_android::pick_files();
        #[cfg(not(target_os = "android"))]
        {
            self.picker_waiting = false;
            let lang = self.lang();
            self.banner = Some((
                lang.pick(
                    "Seletor de arquivos nativo disponível apenas no Android.",
                    "Native file picker is only available on Android.",
                )
                .into(),
                theme::ACCENT_WARN,
            ));
        }
    }

    fn poll_picker(&mut self) {
        #[cfg(target_os = "android")]
        {
            let active = crate::platform_android::is_picker_active();
            let picked = crate::platform_android::take_picked_files();
            if !picked.is_empty() {
                match self.picker_target {
                    MobileTab::Converter => {
                        if !self.conv_running {
                            self.conv_jobs.clear();
                        }
                        for p in picked {
                            if !self.conv_files.contains(&p) {
                                self.conv_files.push(p);
                            }
                        }
                        self.sync_conv_preset_to_files();
                    }
                    MobileTab::Compactor | MobileTab::Settings => {
                        self.add_cmp_paths(picked);
                    }
                }
            }
            self.picker_waiting = active;
        }
    }

    fn add_cmp_paths(&mut self, paths: Vec<PathBuf>) {
        let lang = self.lang();
        for p in paths {
            if !p.is_file() || self.cmp_queue.iter().any(|i| i.path == p) {
                continue;
            }
            let size_bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string());
            let category = detect_category(&p);
            self.cmp_queue.push(CmpItem {
                id: uuid::Uuid::new_v4().to_string(),
                path: p,
                name,
                category,
                size_bytes,
                status: JobStatus::Queued,
                percent: 0.0,
                stage: lang.pick("Na fila", "Queued").into(),
                output_path: None,
                output_size: None,
                saved_percent: None,
                exported: None,
                error: None,
            });
        }
        if let Some(first) = self.cmp_queue.first() {
            if first.category != FileCategory::Other {
                self.cmp_category = first.category;
            }
        }
    }

    fn poll_channels(&mut self) {
        let lang = self.lang();
        while let Ok(state) = self.ffmpeg_rx.try_recv() {
            self.ffmpeg_state = state;
        }

        while let Ok(sig) = self.conv_rx.try_recv() {
            match sig {
                ConvSignal::Event(ev) => match ev {
                    ConversionEvent::Queued {
                        job_id,
                        input,
                        output,
                        preset_name,
                    } => {
                        self.conv_jobs.push(ConvJobCard {
                            id: job_id,
                            input,
                            output,
                            preset_name,
                            phase: ConvPhase::Queued,
                        });
                    }
                    ConversionEvent::Started { job_id, .. } => {
                        if let Some(j) = self.conv_jobs.iter_mut().find(|j| j.id == job_id) {
                            j.phase = ConvPhase::Running(ProgressMetrics::default());
                        }
                    }
                    ConversionEvent::Progress { job_id, metrics } => {
                        if let Some(j) = self.conv_jobs.iter_mut().find(|j| j.id == job_id) {
                            j.phase = ConvPhase::Running(metrics);
                        }
                    }
                    ConversionEvent::Completed { job_id, result } => {
                        let output_count = result.output_count();
                        let mut exported = export_file(&result.output);
                        for extra in &result.extra_outputs {
                            let _ = export_file(extra);
                        }
                        if output_count > 1 {
                            exported = Some(match lang {
                                ResolvedLanguage::PtBr => {
                                    format!("{output_count} arquivos em Downloads/XConversion/")
                                }
                                ResolvedLanguage::En => {
                                    format!("{output_count} files in Downloads/XConversion/")
                                }
                            });
                        }
                        if let Some(j) = self.conv_jobs.iter_mut().find(|j| j.id == job_id) {
                            j.output = result.output;
                            j.phase = ConvPhase::Completed {
                                elapsed_secs: result.elapsed_secs,
                                input_size: result.input_size_bytes,
                                output_size: result.output_size_bytes,
                                output_count,
                                exported,
                            };
                        }
                    }
                    ConversionEvent::Failed { job_id, error } => {
                        if let Some(j) = self.conv_jobs.iter_mut().find(|j| j.id == job_id) {
                            j.phase = ConvPhase::Failed(error);
                        }
                    }
                    ConversionEvent::Cancelled { job_id } => {
                        if let Some(j) = self.conv_jobs.iter_mut().find(|j| j.id == job_id) {
                            j.phase = ConvPhase::Cancelled;
                        }
                    }
                    ConversionEvent::FallbackToCpu { .. } => {}
                },
                ConvSignal::Done => {
                    self.conv_running = false;
                    let ok = self
                        .conv_jobs
                        .iter()
                        .filter(|j| matches!(j.phase, ConvPhase::Completed { .. }))
                        .count();
                    let err = self
                        .conv_jobs
                        .iter()
                        .filter(|j| matches!(j.phase, ConvPhase::Failed(_)))
                        .count();
                    let msg = match lang {
                        ResolvedLanguage::PtBr => {
                            format!("Conversão concluída: {ok} ok, {err} erro(s).")
                        }
                        ResolvedLanguage::En => {
                            format!("Conversion finished: {ok} ok, {err} error(s).")
                        }
                    };
                    self.banner = Some((
                        msg,
                        if err == 0 {
                            theme::ACCENT_OK
                        } else {
                            theme::ACCENT_WARN
                        },
                    ));
                }
            }
        }

        while let Ok(sig) = self.cmp_rx.try_recv() {
            match sig {
                CmpSignal::Progress(prog) => {
                    if let Some(item) = self.cmp_queue.iter_mut().find(|i| i.id == prog.id) {
                        item.status = prog.status;
                        item.percent = prog.percent;
                        item.stage = prog.stage;
                    }
                }
                CmpSignal::ItemDone(res) => {
                    let out_path = res.output_path.map(PathBuf::from);
                    let exported = out_path.as_ref().and_then(|p| export_file(p));
                    if let Some(item) = self.cmp_queue.iter_mut().find(|i| i.id == res.id) {
                        item.status = res.status;
                        item.percent = 100.0;
                        item.output_path = out_path;
                        item.output_size = Some(res.compressed_size);
                        item.saved_percent = Some(res.saved_percent);
                        item.exported = exported;
                        item.error = res.error;
                        item.stage = res
                            .message
                            .unwrap_or_else(|| lang.pick("Concluído", "Done").into());
                    }
                }
                CmpSignal::BatchDone(sum) => {
                    self.cmp_running = false;
                    self.cmp_cancel = None;
                    let saved = if sum.total_saved_bytes >= 0 {
                        match lang {
                            ResolvedLanguage::PtBr => format!(
                                "economizou {} ({:.1}%)",
                                format_bytes(sum.total_saved_bytes as u64),
                                sum.total_saved_percent
                            ),
                            ResolvedLanguage::En => format!(
                                "saved {} ({:.1}%)",
                                format_bytes(sum.total_saved_bytes as u64),
                                sum.total_saved_percent
                            ),
                        }
                    } else {
                        lang.pick("sem redução líquida", "no net reduction").into()
                    };
                    let msg = match lang {
                        ResolvedLanguage::PtBr => format!(
                            "Compactação: {} ok, {} mantidos, {} erro(s) — {saved}.",
                            sum.succeeded, sum.skipped, sum.failed
                        ),
                        ResolvedLanguage::En => format!(
                            "Compression: {} ok, {} kept, {} error(s) — {saved}.",
                            sum.succeeded, sum.skipped, sum.failed
                        ),
                    };
                    self.banner = Some((
                        msg,
                        if sum.failed == 0 {
                            theme::ACCENT_OK
                        } else {
                            theme::ACCENT_WARN
                        },
                    ));
                    self.cmp_summary = Some(sum);
                }
            }
        }
    }

    fn start_conversion(&mut self) {
        let lang = self.lang();
        if self.conv_running || self.conv_files.is_empty() {
            return;
        }
        if !self.has_compatible_conv_preset() {
            self.banner = Some((
                lang.pick(
                    "Selecione um formato compatível com todos os arquivos.",
                    "Select a format compatible with all selected files.",
                )
                .into(),
                theme::ACCENT_WARN,
            ));
            return;
        }
        let Some(preset) = self.config.find_preset(&self.conv_preset_id).cloned() else {
            self.banner = Some((
                lang.pick(
                    "Preset selecionado não encontrado.",
                    "Selected preset not found.",
                )
                .into(),
                theme::ACCENT_ERR,
            ));
            return;
        };

        let jobs: Vec<ConversionJob> = self
            .conv_files
            .iter()
            .cloned()
            .enumerate()
            .map(|(id, input)| ConversionJob {
                id,
                input,
                preset: preset.clone(),
            })
            .collect();

        let (ff, fp) = if ConversionManager::needs_ffmpeg(&jobs) {
            match &self.ffmpeg_state {
                FfmpegState::Ready { ffmpeg, ffprobe } => {
                    (Some(ffmpeg.clone()), Some(ffprobe.clone()))
                }
                FfmpegState::Preparing => {
                    self.banner = Some((
                        lang.pick(
                            "Preparando motor de vídeo e áudio, aguarde alguns segundos...",
                            "Preparing video/audio engine, please wait a few seconds...",
                        )
                        .into(),
                        theme::ACCENT_WARN,
                    ));
                    return;
                }
                FfmpegState::Unavailable(err) => {
                    let msg = match lang {
                        ResolvedLanguage::PtBr => {
                            format!("Motor de vídeo/áudio indisponível: {err}")
                        }
                        ResolvedLanguage::En => format!("Video/audio engine unavailable: {err}"),
                    };
                    self.banner = Some((msg, theme::ACCENT_ERR));
                    return;
                }
            }
        } else {
            (None, None)
        };

        self.conv_jobs.clear();
        self.conv_running = true;
        self.banner = None;
        self.conv_cancel = Arc::new(AtomicBool::new(false));

        let cancel = Arc::clone(&self.conv_cancel);
        let cfg = self.config.clone();
        let tx = self.conv_tx.clone();

        self.rt.spawn(async move {
            let mgr = ConversionManager::new(ff, fp, None, cfg);
            let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
            let tx_ev = tx.clone();
            let fwd = tokio::spawn(async move {
                while let Some(ev) = ev_rx.recv().await {
                    let _ = tx_ev.send(ConvSignal::Event(ev));
                }
            });
            mgr.run_batch(jobs, ev_tx, cancel).await;
            let _ = fwd.await;
            let _ = tx.send(ConvSignal::Done);
        });
    }

    fn start_compaction(&mut self) {
        let lang = self.lang();
        if self.cmp_running || self.cmp_queue.is_empty() {
            return;
        }
        let has_media = self
            .cmp_queue
            .iter()
            .any(|i| matches!(i.category, FileCategory::Video | FileCategory::Audio));
        if has_media {
            match &self.ffmpeg_state {
                FfmpegState::Preparing => {
                    self.banner = Some((
                        lang.pick(
                            "Preparando motor de vídeo e áudio, aguarde alguns segundos...",
                            "Preparing video/audio engine, please wait a few seconds...",
                        )
                        .into(),
                        theme::ACCENT_WARN,
                    ));
                    return;
                }
                FfmpegState::Unavailable(err) => {
                    let msg = match lang {
                        ResolvedLanguage::PtBr => {
                            format!("Motor de vídeo/áudio indisponível: {err}")
                        }
                        ResolvedLanguage::En => format!("Video/audio engine unavailable: {err}"),
                    };
                    self.banner = Some((msg, theme::ACCENT_ERR));
                    return;
                }
                FfmpegState::Ready { ffmpeg, .. } => {
                    xcompactor_core::set_custom_ffmpeg_path(Some(
                        ffmpeg.to_string_lossy().into_owned(),
                    ));
                }
            }
        }

        self.cmp_running = true;
        self.cmp_summary = None;
        self.banner = None;
        for item in &mut self.cmp_queue {
            item.status = JobStatus::Queued;
            item.percent = 0.0;
            item.stage = lang.pick("Na fila", "Queued").into();
            item.output_path = None;
            item.output_size = None;
            item.saved_percent = None;
            item.exported = None;
            item.error = None;
        }
        let items: Vec<BatchItemInput> = self
            .cmp_queue
            .iter()
            .map(|i| BatchItemInput {
                id: i.id.clone(),
                path: i.path.display().to_string(),
                override_config: None,
            })
            .collect();
        let cfg = self.cmp_cfg.clone();
        let cancel = BatchCancelHandle::new();
        self.cmp_cancel = Some(cancel.clone());
        let tx = self.cmp_tx.clone();
        let callbacks = Arc::new(CmpCallbacks { tx: tx.clone() });

        self.rt.spawn(async move {
            let summary = run_batch(items, cfg, cancel, callbacks).await;
            let _ = tx.send(CmpSignal::BatchDone(summary));
        });
    }

    fn view_header(&self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let (ff_label, ff_color) = match &self.ffmpeg_state {
            FfmpegState::Ready { .. } => ("FFmpeg", theme::ACCENT_OK),
            FfmpegState::Preparing => (lang.pick("Iniciando...", "Starting..."), theme::TEXT_MUTED),
            FfmpegState::Unavailable(_) => {
                (lang.pick("Sem FFmpeg", "No FFmpeg"), theme::ACCENT_WARN)
            }
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("XConversion")
                    .size(17.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            theme::pill(ui, ff_label, ff_color, ff_color);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::ghost_button(ui, "Downloads").clicked() {
                    open_downloads_dir();
                }
            });
        });
    }

    fn view_bottom_dock_and_nav(
        &mut self,
        ui: &mut egui::Ui,
        in_left: f32,
        in_right: f32,
        in_bottom: f32,
    ) {
        let lang = self.lang();
        let can_convert = self.has_compatible_conv_preset();
        egui::Frame::new()
            .fill(theme::BG_PURE_BLACK)
            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .inner_margin(Margin {
                left: (12.0 + in_left).round() as i8,
                right: (12.0 + in_right).round() as i8,
                top: 8,
                bottom: (8.0 + in_bottom).round() as i8,
            })
            .show(ui, |ui| {
                // Contextual primary action button within thumb reach
                match self.tab {
                    MobileTab::Converter => {
                        if self.conv_running {
                            if theme::danger_button(
                                ui,
                                lang.pick("Cancelar conversão", "Cancel conversion"),
                            )
                            .clicked()
                            {
                                self.conv_cancel.store(true, Ordering::Relaxed);
                            }
                            ui.add_space(6.0);
                        } else if !self.conv_files.is_empty() {
                            let label = format!(
                                "{} ({})",
                                lang.pick("Converter", "Convert"),
                                self.conv_files.len()
                            );
                            if theme::primary_button(ui, &label, can_convert).clicked() {
                                self.start_conversion();
                            }
                            ui.add_space(6.0);
                        }
                    }
                    MobileTab::Compactor => {
                        if self.cmp_running {
                            if theme::danger_button(
                                ui,
                                lang.pick("Cancelar compactação", "Cancel compression"),
                            )
                            .clicked()
                            {
                                if let Some(h) = &self.cmp_cancel {
                                    h.cancel_all();
                                }
                            }
                        } else {
                            let label = format!(
                                "{} ({})",
                                lang.pick("Compactar", "Compress"),
                                self.cmp_queue.len()
                            );
                            if theme::primary_button(ui, &label, !self.cmp_queue.is_empty())
                                .clicked()
                            {
                                self.start_compaction();
                            }
                        }
                        ui.add_space(6.0);
                    }
                    MobileTab::Settings => {}
                }

                // 3-tab bottom navigation bar (48dp touch targets)
                ui.horizontal(|ui| {
                    let gap = 8.0;
                    let w = ((ui.available_width() - gap * 2.0) / 3.0).max(56.0);
                    ui.spacing_mut().item_spacing.x = gap;
                    for (tab, label) in [
                        (MobileTab::Converter, lang.pick("Converter", "Convert")),
                        (MobileTab::Compactor, "Compactor"),
                        (MobileTab::Settings, lang.pick("Ajustes", "Settings")),
                    ] {
                        if theme::segment_button(ui, label, None, self.tab == tab, w, 48.0)
                            .clicked()
                        {
                            self.tab = tab;
                        }
                    }
                });
            });
    }

    fn view_converter(&mut self, ui: &mut egui::Ui, content_w: f32) {
        let lang = self.lang();
        let inner_w = (content_w - 24.0).max(180.0);

        // Empty state: show prominent file picker hero ONLY (no format list yet)
        if self.conv_files.is_empty() && self.conv_jobs.is_empty() {
            ui.add_space(28.0);
            theme::surface_frame().show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(lang.pick(
                            "Selecione arquivos para converter",
                            "Select files to convert",
                        ))
                        .size(16.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(lang.pick(
                            "Escolha um ou vários arquivos (conversão em lote). Os formatos de saída compatíveis aparecerão automaticamente.",
                            "Pick one or multiple files (batch conversion). Compatible output formats will appear automatically.",
                        ))
                        .size(12.5)
                        .color(theme::TEXT_MUTED),
                    );
                });
                ui.add_space(18.0);
                if theme::primary_button(
                    ui,
                    lang.pick("+ Selecionar arquivos", "+ Select files"),
                    true,
                )
                .clicked()
                {
                    self.request_pick_files(MobileTab::Converter);
                }
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(lang.pick(
                            "Suporta vídeos, áudios, imagens, PDFs, dados e arquivos compactados.",
                            "Supports videos, audio, images, PDFs, data, and compressed archives.",
                        ))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                    );
                });
                ui.add_space(12.0);
            });
            return;
        }

        // Top picker + clear bar once files exist
        ui.horizontal(|ui| {
            let gap = 8.0;
            let w_pick = (content_w - gap) * 0.68;
            let w_clear = (content_w - gap) * 0.32;
            if ui
                .add_sized(
                    Vec2::new(w_pick, 48.0),
                    egui::Button::new(
                        RichText::new(lang.pick("+ Adicionar arquivos", "+ Add files"))
                            .size(13.5)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .fill(theme::BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_STRONG)),
                )
                .clicked()
            {
                self.request_pick_files(MobileTab::Converter);
            }
            if ui
                .add_enabled(
                    !self.conv_running,
                    egui::Button::new(
                        RichText::new(lang.pick("Limpar", "Clear"))
                            .size(13.0)
                            .color(theme::TEXT_MUTED),
                    )
                    .fill(theme::BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .min_size(Vec2::new(w_clear.max(64.0), 48.0)),
                )
                .clicked()
            {
                self.conv_files.clear();
                self.conv_jobs.clear();
                self.conv_preset_id.clear();
                self.conv_transforms_open = false;
            }
        });

        // Dynamic compatibility-filtered format selector (only when files are present)
        if !self.conv_files.is_empty() && self.conv_jobs.is_empty() {
            let (input_exts, unsupported_exts, mixed_incompat, primary_items, transform_items, suggested_packs) = {
                let compat = self.config.analyze_batch_compatibility(&self.conv_files);
                let primary: Vec<(String, String, String)> = compat
                    .primary
                    .iter()
                    .map(|p| (p.id.clone(), short_preset_label(p), p.category.clone()))
                    .collect();
                let transforms: Vec<(String, String)> = compat
                    .transforms
                    .iter()
                    .map(|p| (p.id.clone(), p.display_sidebar_name()))
                    .collect();
                (
                    compat.input_extensions,
                    compat.unsupported_extensions,
                    compat.mixed_incompatible,
                    primary,
                    transforms,
                    compat.suggested_extra_packs,
                )
            };

            theme::surface_frame().show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang.pick("Formato de saída", "Output format"))
                            .size(12.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let badge = if input_exts.is_empty() {
                            "?".to_string()
                        } else {
                            input_exts
                                .iter()
                                .take(3)
                                .map(|e| e.to_ascii_uppercase())
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        theme::pill(ui, &badge, theme::BORDER_SUBTLE, theme::TEXT_MUTED);
                    });
                });

                ui.add_space(4.0);

                if primary_items.is_empty() && transform_items.is_empty() {
                    if mixed_incompat {
                        let ext_list = input_exts
                            .iter()
                            .map(|e| format!(".{}", e.to_ascii_uppercase()))
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.label(
                            RichText::new(lang.pick(
                                "Formatos incompatíveis no lote",
                                "Incompatible formats in batch",
                            ))
                            .size(13.0)
                            .strong()
                            .color(theme::ACCENT_WARN),
                        );
                        let desc = match lang {
                            ResolvedLanguage::PtBr => format!(
                                "Os arquivos ({ext_list}) são de categorias diferentes e não têm formato de saída em comum. Remova os arquivos incompatíveis abaixo."
                            ),
                            ResolvedLanguage::En => format!(
                                "These files ({ext_list}) belong to different categories and share no common output format. Remove mismatched files below."
                            ),
                        };
                        ui.label(RichText::new(desc).size(12.0).color(theme::TEXT_MUTED));
                    } else {
                        let ext_list = unsupported_exts
                            .iter()
                            .filter(|e| !e.is_empty())
                            .map(|e| format!(".{}", e.to_ascii_uppercase()))
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.label(
                            RichText::new(lang.pick(
                                "Nenhum formato compatível ativo",
                                "No compatible format enabled",
                            ))
                            .size(13.0)
                            .strong()
                            .color(theme::ACCENT_WARN),
                        );
                        let desc = if ext_list.is_empty() {
                            lang.pick(
                                "Um ou mais arquivos não têm extensão reconhecida.",
                                "One or more files lack a recognized extension.",
                            )
                            .to_string()
                        } else {
                            match lang {
                                ResolvedLanguage::PtBr => {
                                    format!("Nenhum preset ativo suporta arquivos {ext_list}.")
                                }
                                ResolvedLanguage::En => {
                                    format!("No enabled preset supports {ext_list} files.")
                                }
                            }
                        };
                        ui.label(RichText::new(desc).size(12.0).color(theme::TEXT_MUTED));
                        if !suggested_packs.is_empty() {
                            let names = suggested_packs
                                .iter()
                                .map(|id| id.title_localized(lang))
                                .collect::<Vec<_>>()
                                .join(", ");
                            ui.label(
                                RichText::new(match lang {
                                    ResolvedLanguage::PtBr => {
                                        format!("Formatos disponíveis no desktop: {names}")
                                    }
                                    ResolvedLanguage::En => {
                                        format!("Formats available on desktop: {names}")
                                    }
                                })
                                .size(11.0)
                                .color(theme::TEXT_MUTED),
                            );
                        }
                    }
                } else {
                    let cat_order = ["Image", "Video", "Audio", "Document", "Data", "Archive"];
                    let distinct_cats = cat_order
                        .iter()
                        .filter(|c| primary_items.iter().any(|(_, _, cat)| cat == **c))
                        .count();
                    let gap = 6.0;
                    let col_w = ((inner_w - gap * 2.0) / 3.0).max(60.0);

                    for cat in cat_order {
                        let cat_items: Vec<&(String, String, String)> = primary_items
                            .iter()
                            .filter(|(_, _, c)| c == cat)
                            .collect();
                        if cat_items.is_empty() {
                            continue;
                        }
                        if distinct_cats > 1 {
                            ui.label(
                                RichText::new(preset_category_label(cat, lang))
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                        for chunk in cat_items.chunks(3) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for (id, short_label, _) in chunk {
                                    let active = self.conv_preset_id == *id;
                                    if theme::segment_button(
                                        ui,
                                        short_label,
                                        None,
                                        active,
                                        col_w,
                                        44.0,
                                    )
                                    .clicked()
                                    {
                                        self.conv_preset_id = id.clone();
                                    }
                                }
                            });
                        }
                    }

                    if !transform_items.is_empty() {
                        ui.add_space(4.0);
                        if theme::accordion_button(
                            ui,
                            lang.pick(
                                "Mais opções (escala / rotação)",
                                "More options (scale / rotate)",
                            ),
                            self.conv_transforms_open,
                        )
                        .clicked()
                        {
                            self.conv_transforms_open = !self.conv_transforms_open;
                        }
                        if self.conv_transforms_open {
                            ui.add_space(2.0);
                            for (id, label) in &transform_items {
                                let active = self.conv_preset_id == *id;
                                if theme::segment_button(ui, label, None, active, inner_w, 40.0)
                                    .clicked()
                                {
                                    self.conv_preset_id = id.clone();
                                }
                            }
                        }
                    }

                    // Inline quality & scale controls for selected Video/Image preset
                    if let Some(p) = self
                        .config
                        .presets
                        .iter_mut()
                        .find(|p| p.id == self.conv_preset_id)
                    {
                        if p.category == "Image" || p.category == "Video" {
                            ui.add_space(4.0);
                            theme::divider(ui);
                            ui.add_space(4.0);
                            if p.output_format.supports_quality_slider() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(lang.pick("Qualidade", "Quality"))
                                            .size(12.0)
                                            .color(theme::TEXT_MUTED),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("{}%", p.quality_percent))
                                                    .size(12.0)
                                                    .color(theme::TEXT_PRIMARY),
                                            );
                                        },
                                    );
                                });
                                theme::slider_u8(ui, &mut p.quality_percent, 10..=100);
                            }
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(lang.pick("Escala", "Scale"))
                                        .size(12.0)
                                        .color(theme::TEXT_MUTED),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("{}%", p.scale_percent))
                                                .size(12.0)
                                                .color(theme::TEXT_PRIMARY),
                                        );
                                    },
                                );
                            });
                            theme::slider_u16(ui, &mut p.scale_percent, 10..=100);
                        }
                    }
                }
            });
        }

        // Queue / Jobs list
        if self.conv_jobs.is_empty() {
            let mut remove_idx: Option<usize> = None;
            for (idx, path) in self.conv_files.iter().enumerate() {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("arquivo");
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_else(|| lang.pick("ARQ", "FILE").into());
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                theme::surface_frame().show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        theme::pill(ui, &ext, theme::BORDER_SUBTLE, theme::TEXT_MUTED);
                        ui.vertical(|ui| {
                            ui.set_max_width((inner_w - 118.0).max(96.0));
                            ui.add(egui::Label::new(RichText::new(name).size(13.0)).truncate());
                            ui.label(
                                RichText::new(format_bytes(size))
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::ghost_button(ui, lang.pick("Remover", "Remove")).clicked() {
                                remove_idx = Some(idx);
                            }
                        });
                    });
                });
            }
            if let Some(i) = remove_idx {
                self.conv_files.remove(i);
                self.sync_conv_preset_to_files();
            }
        } else {
            let mut send_to_cmp: Option<PathBuf> = None;
            for job in &self.conv_jobs {
                let in_name = job
                    .input
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("arquivo");
                let out_name = job
                    .output
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("saida");
                theme::surface_frame().show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.add(egui::Label::new(RichText::new(in_name).size(13.0).strong()).truncate());
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("-> {out_name} ({})", job.preset_name))
                                .size(11.0)
                                .color(theme::TEXT_MUTED),
                        )
                        .truncate(),
                    );
                    match &job.phase {
                        ConvPhase::Queued => {
                            ui.label(
                                RichText::new(lang.pick("Aguardando...", "Waiting..."))
                                    .size(11.5)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                        ConvPhase::Running(m) => {
                            ui.add(
                                egui::ProgressBar::new((m.percent / 100.0).clamp(0.0, 1.0))
                                    .fill(theme::TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(format!("{:.0}%", m.percent))
                                    .size(11.0)
                                    .color(theme::TEXT_PRIMARY),
                            );
                        }
                        ConvPhase::Completed {
                            elapsed_secs,
                            input_size,
                            output_size,
                            output_count,
                            exported,
                        } => {
                            let info = if *output_count > 1 {
                                match lang {
                                    ResolvedLanguage::PtBr => format!(
                                        "Pronto em {:.2}s • {} páginas • {} -> {}",
                                        elapsed_secs,
                                        output_count,
                                        format_bytes(*input_size),
                                        format_bytes(*output_size)
                                    ),
                                    ResolvedLanguage::En => format!(
                                        "Done in {:.2}s • {} pages • {} -> {}",
                                        elapsed_secs,
                                        output_count,
                                        format_bytes(*input_size),
                                        format_bytes(*output_size)
                                    ),
                                }
                            } else {
                                match lang {
                                    ResolvedLanguage::PtBr => format!(
                                        "Pronto em {:.2}s • {} -> {}",
                                        elapsed_secs,
                                        format_bytes(*input_size),
                                        format_bytes(*output_size)
                                    ),
                                    ResolvedLanguage::En => format!(
                                        "Done in {:.2}s • {} -> {}",
                                        elapsed_secs,
                                        format_bytes(*input_size),
                                        format_bytes(*output_size)
                                    ),
                                }
                            };
                            ui.label(RichText::new(info).size(11.5).color(theme::ACCENT_OK));
                            if let Some(exp) = exported {
                                let saved_line = match lang {
                                    ResolvedLanguage::PtBr => format!("Salvo em {exp}"),
                                    ResolvedLanguage::En => format!("Saved to {exp}"),
                                };
                                ui.label(
                                    RichText::new(saved_line)
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                );
                            }
                            if theme::ghost_button(
                                ui,
                                lang.pick("Compactar este arquivo", "Compress this file"),
                            )
                            .clicked()
                            {
                                send_to_cmp = Some(job.output.clone());
                            }
                        }
                        ConvPhase::Failed(err) => {
                            let msg = match lang {
                                ResolvedLanguage::PtBr => format!("Erro: {err}"),
                                ResolvedLanguage::En => format!("Error: {err}"),
                            };
                            ui.label(RichText::new(msg).size(11.5).color(theme::ACCENT_ERR));
                        }
                        ConvPhase::Cancelled => {
                            ui.label(
                                RichText::new(lang.pick("Cancelado", "Canceled"))
                                    .size(11.5)
                                    .color(theme::ACCENT_WARN),
                            );
                        }
                    }
                });
            }
            if let Some(p) = send_to_cmp {
                self.add_cmp_paths(vec![p]);
                self.tab = MobileTab::Compactor;
            }
        }
    }

    fn view_compactor(&mut self, ui: &mut egui::Ui, content_w: f32) {
        let lang = self.lang();
        let inner_w = (content_w - 24.0).max(180.0);

        // File picker row
        ui.horizontal(|ui| {
            if !self.cmp_queue.is_empty() {
                let gap = 8.0;
                let w_pick = (content_w - gap) * 0.68;
                let w_clear = (content_w - gap) * 0.32;
                if ui
                    .add_sized(
                        Vec2::new(w_pick, 48.0),
                        egui::Button::new(
                            RichText::new(lang.pick("+ Selecionar arquivos", "+ Select files"))
                                .size(13.5)
                                .color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_STRONG)),
                    )
                    .clicked()
                {
                    self.request_pick_files(MobileTab::Compactor);
                }
                if ui
                    .add_enabled(
                        !self.cmp_running,
                        egui::Button::new(
                            RichText::new(lang.pick("Limpar", "Clear"))
                                .size(13.0)
                                .color(theme::TEXT_MUTED),
                        )
                        .fill(theme::BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .min_size(Vec2::new(w_clear.max(64.0), 48.0)),
                    )
                    .clicked()
                {
                    self.cmp_queue.clear();
                    self.cmp_summary = None;
                }
            } else if ui
                .add_sized(
                    Vec2::new(content_w, 48.0),
                    egui::Button::new(
                        RichText::new(lang.pick("+ Selecionar arquivos", "+ Select files"))
                            .size(14.0)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .fill(theme::BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_STRONG)),
                )
                .clicked()
            {
                self.request_pick_files(MobileTab::Compactor);
            }
        });

        // Show queue first when files are added so feedback is immediate
        if !self.cmp_queue.is_empty() {
            let mut remove_id: Option<String> = None;
            let mut send_to_conv: Option<PathBuf> = None;
            for item in &self.cmp_queue {
                theme::surface_frame().show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        theme::pill(
                            ui,
                            category_short(item.category, lang),
                            theme::BORDER_SUBTLE,
                            theme::TEXT_MUTED,
                        );
                        ui.add(
                            egui::Label::new(RichText::new(&item.name).size(12.5).strong())
                                .truncate(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !self.cmp_running
                                && theme::ghost_button(ui, lang.pick("Remover", "Remove")).clicked()
                            {
                                remove_id = Some(item.id.clone());
                            }
                        });
                    });

                    match item.status {
                        JobStatus::Done => {
                            let info = match (item.output_size, item.saved_percent) {
                                (Some(out), Some(pct)) => format!(
                                    "{} -> {} ({:.1}%)",
                                    format_bytes(item.size_bytes),
                                    format_bytes(out),
                                    pct
                                ),
                                _ => format_bytes(item.size_bytes),
                            };
                            ui.label(RichText::new(info).size(11.5).color(theme::ACCENT_OK));
                            if let Some(ref exp) = item.exported {
                                let saved_line = match lang {
                                    ResolvedLanguage::PtBr => format!("Salvo em {exp}"),
                                    ResolvedLanguage::En => format!("Saved to {exp}"),
                                };
                                ui.label(
                                    RichText::new(saved_line)
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                );
                            }
                            if let Some(ref out) = item.output_path {
                                if theme::ghost_button(
                                    ui,
                                    lang.pick("Converter este arquivo", "Convert this file"),
                                )
                                .clicked()
                                {
                                    send_to_conv = Some(out.clone());
                                }
                            }
                        }
                        JobStatus::Running => {
                            ui.add(
                                egui::ProgressBar::new((item.percent as f32 / 100.0).clamp(0.0, 1.0))
                                    .fill(theme::TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(format!("{} ({:.0}%)", item.stage, item.percent))
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                        JobStatus::Error => {
                            ui.label(
                                RichText::new(item.error.as_deref().unwrap_or_else(|| {
                                    lang.pick("Erro ao compactar", "Compression error")
                                }))
                                .size(11.5)
                                .color(theme::ACCENT_ERR),
                            );
                        }
                        _ => {
                            ui.label(
                                RichText::new(format!(
                                    "{} • {}",
                                    format_bytes(item.size_bytes),
                                    item.stage
                                ))
                                .size(11.0)
                                .color(theme::TEXT_MUTED),
                            );
                        }
                    }
                });
            }
            if let Some(id) = remove_id {
                self.cmp_queue.retain(|i| i.id != id);
            }
            if let Some(p) = send_to_conv {
                if !self.conv_running {
                    self.conv_jobs.clear();
                }
                if !self.conv_files.contains(&p) {
                    self.conv_files.push(p);
                }
                self.sync_conv_preset_to_files();
                self.tab = MobileTab::Converter;
            }
        }

        // Compactor config card
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);

            ui.label(
                RichText::new(lang.pick("Modo", "Mode"))
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
            );
            let mode_cols: usize = if inner_w < 380.0 { 2 } else { 3 };
            let gap = 6.0;
            let mode_w = ((inner_w - gap * (mode_cols as f32 - 1.0)) / mode_cols as f32).max(68.0);
            for chunk in MODES.chunks(mode_cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (preset, pt_title, pt_sub, en_title, en_sub) in chunk {
                        let active = self.cmp_cfg.preset == *preset;
                        if theme::segment_button(
                            ui,
                            lang.pick(pt_title, en_title),
                            Some(lang.pick(pt_sub, en_sub)),
                            active,
                            mode_w,
                            48.0,
                        )
                        .clicked()
                        {
                            if *preset == CompressionPreset::Custom {
                                self.cmp_cfg.preset = CompressionPreset::Custom;
                            } else {
                                let keep_smaller = self.cmp_cfg.keep_smaller_only;
                                let keep_suffix = self.cmp_cfg.output_suffix.clone();
                                let mut next = config_for_preset(*preset);
                                next.keep_smaller_only = keep_smaller;
                                next.output_suffix = keep_suffix;
                                self.cmp_cfg = next;
                                self.cmp_max_size_text = format_mb(self.cmp_cfg.max_size_mb);
                            }
                        }
                    }
                });
            }

            ui.add_space(4.0);
            theme::divider(ui);
            ui.add_space(4.0);

            ui.label(
                RichText::new(lang.pick("Categoria", "Category"))
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
            );
            let cat_w = ((inner_w - gap * 2.0) / 3.0).max(60.0);
            for chunk in CATEGORIES.chunks(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (cat, pt_label, en_label) in chunk {
                        let active = self.cmp_category == *cat;
                        if theme::segment_button(
                            ui,
                            lang.pick(pt_label, en_label),
                            None,
                            active,
                            cat_w,
                            44.0,
                        )
                        .clicked()
                        {
                            self.cmp_category = *cat;
                        }
                    }
                });
            }

            ui.add_space(4.0);
            theme::divider(ui);
            ui.add_space(4.0);

            if ui
                .checkbox(
                    &mut self.cmp_cfg.size_limit_enabled,
                    RichText::new(lang.pick(
                        "Limite máximo de tamanho",
                        "Maximum file size limit",
                    ))
                    .size(13.0)
                    .color(theme::TEXT_PRIMARY),
                )
                .changed()
            {
                self.cmp_cfg.preset = CompressionPreset::Custom;
            }
            ui.label(
                RichText::new(lang.pick(
                    "Reencoda automaticamente para caber no limite em MB.",
                    "Automatically re-encodes to fit within the MB limit.",
                ))
                .size(11.5)
                .color(theme::TEXT_MUTED),
            );
            if self.cmp_cfg.size_limit_enabled {
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.cmp_max_size_text)
                            .desired_width((inner_w - 50.0).clamp(80.0, 140.0)),
                    );
                    if resp.changed() {
                        if let Ok(v) =
                            self.cmp_max_size_text.trim().replace(',', ".").parse::<f64>()
                        {
                            if v.is_finite() && v > 0.05 {
                                self.cmp_cfg.max_size_mb = (v * 10.0).round() / 10.0;
                                self.cmp_cfg.preset = CompressionPreset::Custom;
                            }
                        }
                    }
                    ui.label(RichText::new("MB").color(theme::TEXT_MUTED));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for (mb, label) in SIZE_PRESETS {
                        let active = (self.cmp_cfg.max_size_mb - mb).abs() < 0.005;
                        if theme::segment_button(ui, label, None, active, 62.0, 38.0).clicked() {
                            self.cmp_cfg.max_size_mb = mb;
                            self.cmp_max_size_text = format_mb(mb);
                            self.cmp_cfg.preset = CompressionPreset::Custom;
                        }
                    }
                });
            }

            ui.add_space(4.0);
            theme::divider(ui);
            ui.add_space(4.0);

            self.view_cmp_category_controls(ui, inner_w);

            ui.add_space(4.0);
            theme::divider(ui);
            ui.add_space(2.0);

            let summary_out = match self.cmp_category {
                FileCategory::Video => format!(
                    "{} / {}",
                    video_container_label(self.cmp_cfg.video.container, lang),
                    video_codec_label(self.cmp_cfg.video.codec, lang)
                ),
                FileCategory::Image => {
                    if self.cmp_cfg.image.lossless {
                        format!(
                            "{} (lossless)",
                            image_format_label(self.cmp_cfg.image.format, lang)
                        )
                    } else {
                        format!(
                            "{} ({}%)",
                            image_format_label(self.cmp_cfg.image.format, lang),
                            self.cmp_cfg.image.quality
                        )
                    }
                }
                FileCategory::Audio => format!(
                    "{} {}k",
                    audio_format_label(self.cmp_cfg.audio.format, lang),
                    self.cmp_cfg.audio.bitrate_kbps
                ),
                FileCategory::Pdf => format!(
                    "{} ({}%)",
                    pdf_mode_label(self.cmp_cfg.pdf.mode, lang),
                    self.cmp_cfg.pdf.image_quality
                ),
                FileCategory::Document => format!("{}%", self.cmp_cfg.document.image_quality),
                FileCategory::Archive | FileCategory::Other => format!(
                    ".{} (L{})",
                    self.cmp_cfg.archive.format.extension(),
                    self.cmp_cfg.archive.level
                ),
            };
            summary_row(ui, lang.pick("Saída", "Output"), &summary_out);
            let limit_text = if self.cmp_cfg.size_limit_enabled {
                format!("<= {} MB", format_mb(self.cmp_cfg.max_size_mb))
            } else {
                lang.pick("Sem limite", "No limit").to_string()
            };
            summary_row(ui, lang.pick("Limite", "Limit"), &limit_text);
            summary_row(
                ui,
                lang.pick("Proteção", "Safety"),
                if self.cmp_cfg.keep_smaller_only {
                    lang.pick("mantém menor", "keep smaller")
                } else {
                    lang.pick("sempre salvar", "always save")
                },
            );
        });
    }

    fn view_cmp_category_controls(&mut self, ui: &mut egui::Ui, inner_w: f32) {
        let lang = self.lang();
        let mut changed = false;
        match self.cmp_category {
            FileCategory::Video => {
                ui.label(
                    RichText::new(lang.pick("Formato", "Container"))
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_vid_container")
                    .selected_text(video_container_label(self.cmp_cfg.video.container, lang))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for val in [
                            VideoContainer::Same,
                            VideoContainer::Mp4,
                            VideoContainer::Mkv,
                            VideoContainer::Webm,
                            VideoContainer::Mov,
                            VideoContainer::Gif,
                        ] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.video.container,
                                    val,
                                    video_container_label(val, lang),
                                )
                                .changed();
                        }
                    });

                ui.label(RichText::new("Codec").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_vid_codec")
                    .selected_text(video_codec_label(self.cmp_cfg.video.codec, lang))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for val in [
                            VideoCodec::Auto,
                            VideoCodec::H264,
                            VideoCodec::H265,
                            VideoCodec::Vp9,
                            VideoCodec::Copy,
                        ] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.video.codec,
                                    val,
                                    video_codec_label(val, lang),
                                )
                                .changed();
                        }
                    });

                ui.label(
                    RichText::new(lang.pick("Resolução", "Resolution"))
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_vid_res")
                    .selected_text(video_resolution_label(self.cmp_cfg.video.resolution, lang))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for val in [
                            VideoResolution::Original,
                            VideoResolution::P1080,
                            VideoResolution::P720,
                            VideoResolution::P480,
                            VideoResolution::P360,
                        ] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.video.resolution,
                                    val,
                                    video_resolution_label(val, lang),
                                )
                                .changed();
                        }
                    });

                if self.cmp_cfg.video.rate_mode == VideoRateMode::Crf
                    && self.cmp_cfg.video.codec != VideoCodec::Copy
                {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("CRF").size(12.0).color(theme::TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let hint = match lang {
                                ResolvedLanguage::PtBr => {
                                    format!("{} (0 melhor / 51 menor)", self.cmp_cfg.video.crf)
                                }
                                ResolvedLanguage::En => {
                                    format!("{} (0 best / 51 smallest)", self.cmp_cfg.video.crf)
                                }
                            };
                            ui.label(RichText::new(hint).size(11.5).color(theme::TEXT_PRIMARY));
                        });
                    });
                    changed |= theme::slider_u8(ui, &mut self.cmp_cfg.video.crf, 0..=51).changed();
                }

                ui.add_space(4.0);
                if theme::accordion_button(
                    ui,
                    lang.pick("Controles avançados", "Advanced controls"),
                    self.cmp_video_adv_open,
                )
                .clicked()
                {
                    self.cmp_video_adv_open = !self.cmp_video_adv_open;
                }
                if self.cmp_video_adv_open {
                    ui.label(
                        RichText::new(lang.pick("Velocidade", "Speed"))
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                    );
                    egui::ComboBox::from_id_salt("cmp_vid_spd")
                        .selected_text(video_speed_label(self.cmp_cfg.video.speed_preset))
                        .width(inner_w)
                        .show_ui(ui, |ui| {
                            for val in [
                                VideoSpeedPreset::Ultrafast,
                                VideoSpeedPreset::Veryfast,
                                VideoSpeedPreset::Fast,
                                VideoSpeedPreset::Medium,
                                VideoSpeedPreset::Slow,
                            ] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.cmp_cfg.video.speed_preset,
                                        val,
                                        video_speed_label(val),
                                    )
                                    .changed();
                            }
                        });

                    ui.label(RichText::new("FPS").size(11.5).color(theme::TEXT_MUTED));
                    egui::ComboBox::from_id_salt("cmp_vid_fps")
                        .selected_text(video_fps_label(self.cmp_cfg.video.fps))
                        .width(inner_w)
                        .show_ui(ui, |ui| {
                            for val in [
                                VideoFps::Original,
                                VideoFps::Fps60,
                                VideoFps::Fps30,
                                VideoFps::Fps24,
                            ] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.cmp_cfg.video.fps,
                                        val,
                                        video_fps_label(val),
                                    )
                                    .changed();
                            }
                        });

                    ui.label(
                        RichText::new(lang.pick("Áudio do vídeo", "Video audio"))
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                    );
                    egui::ComboBox::from_id_salt("cmp_vid_audio")
                        .selected_text(video_audio_label(self.cmp_cfg.video.audio_codec, lang))
                        .width(inner_w)
                        .show_ui(ui, |ui| {
                            for val in [
                                VideoAudioCodec::Copy,
                                VideoAudioCodec::Aac,
                                VideoAudioCodec::Opus,
                                VideoAudioCodec::Mp3,
                                VideoAudioCodec::None,
                            ] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.cmp_cfg.video.audio_codec,
                                        val,
                                        video_audio_label(val, lang),
                                    )
                                    .changed();
                            }
                        });

                    changed |= ui
                        .checkbox(&mut self.cmp_cfg.video.faststart, "Faststart (web MP4)")
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.cmp_cfg.video.strip_metadata,
                            lang.pick("Remover metadados", "Strip metadata"),
                        )
                        .changed();
                }
            }
            FileCategory::Audio => {
                ui.label(
                    RichText::new(lang.pick("Formato", "Format"))
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_aud_fmt")
                    .selected_text(audio_format_label(self.cmp_cfg.audio.format, lang))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for val in [
                            AudioOutputFormat::Same,
                            AudioOutputFormat::Opus,
                            AudioOutputFormat::Mp3,
                            AudioOutputFormat::Aac,
                            AudioOutputFormat::Flac,
                            AudioOutputFormat::Ogg,
                            AudioOutputFormat::Wav,
                        ] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.audio.format,
                                    val,
                                    audio_format_label(val, lang),
                                )
                                .changed();
                        }
                    });

                ui.label(RichText::new("Bitrate").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_aud_br")
                    .selected_text(format!("{} kbps", self.cmp_cfg.audio.bitrate_kbps))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for br in [64u32, 96, 128, 160, 192, 256, 320] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.audio.bitrate_kbps,
                                    br,
                                    format!("{br} kbps"),
                                )
                                .changed();
                        }
                    });

                ui.label(
                    RichText::new(lang.pick("Canais", "Channels"))
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_aud_ch")
                    .selected_text(audio_channels_label(self.cmp_cfg.audio.channels))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for val in [
                            AudioChannels::Original,
                            AudioChannels::Mono,
                            AudioChannels::Stereo,
                        ] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.audio.channels,
                                    val,
                                    audio_channels_label(val),
                                )
                                .changed();
                        }
                    });

                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.audio.strip_metadata,
                        lang.pick("Remover metadados", "Strip metadata"),
                    )
                    .changed();
            }
            FileCategory::Image => {
                ui.label(
                    RichText::new(lang.pick("Formato", "Format"))
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_img_fmt")
                    .selected_text(image_format_label(self.cmp_cfg.image.format, lang))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for val in [
                            ImageOutputFormat::Same,
                            ImageOutputFormat::Webp,
                            ImageOutputFormat::Avif,
                            ImageOutputFormat::Jpeg,
                            ImageOutputFormat::Png,
                            ImageOutputFormat::Png8,
                            ImageOutputFormat::Qoi,
                        ] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.image.format,
                                    val,
                                    image_format_label(val, lang),
                                )
                                .changed();
                        }
                    });
                changed |= ui
                    .checkbox(&mut self.cmp_cfg.image.lossless, "Lossless")
                    .changed();
                if !self.cmp_cfg.image.lossless {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(lang.pick("Qualidade", "Quality"))
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{}%", self.cmp_cfg.image.quality))
                                    .size(12.0)
                                    .color(theme::TEXT_PRIMARY),
                            );
                        });
                    });
                    changed |=
                        theme::slider_u8(ui, &mut self.cmp_cfg.image.quality, 5..=100).changed();
                }

                ui.add_space(4.0);
                if theme::accordion_button(
                    ui,
                    lang.pick("Controles avançados", "Advanced controls"),
                    self.cmp_image_adv_open,
                )
                .clicked()
                {
                    self.cmp_image_adv_open = !self.cmp_image_adv_open;
                }
                if self.cmp_image_adv_open {
                    changed |= ui
                        .checkbox(
                            &mut self.cmp_cfg.image.zopfli,
                            lang.pick("Zopfli (PNG extremo)", "Zopfli (extreme PNG)"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.cmp_cfg.image.grayscale,
                            lang.pick("Escala de cinza", "Grayscale"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.cmp_cfg.image.strip_metadata,
                            lang.pick("Remover metadados", "Strip metadata"),
                        )
                        .changed();
                }
            }
            FileCategory::Pdf => {
                ui.label(
                    RichText::new(lang.pick("Modo PDF", "PDF mode"))
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_pdf_mode")
                    .selected_text(pdf_mode_label(self.cmp_cfg.pdf.mode, lang))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for val in [
                            PdfMode::Lossless,
                            PdfMode::Balanced,
                            PdfMode::High,
                            PdfMode::Extreme,
                            PdfMode::Custom,
                        ] {
                            changed |= ui
                                .selectable_value(
                                    &mut self.cmp_cfg.pdf.mode,
                                    val,
                                    pdf_mode_label(val, lang),
                                )
                                .changed();
                        }
                    });
                if self.cmp_cfg.pdf.mode != PdfMode::Lossless {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(lang.pick("Qualidade das imagens", "Image quality"))
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{}%", self.cmp_cfg.pdf.image_quality))
                                    .size(12.0)
                                    .color(theme::TEXT_PRIMARY),
                            );
                        });
                    });
                    changed |=
                        theme::slider_u8(ui, &mut self.cmp_cfg.pdf.image_quality, 15..=95)
                            .changed();
                }
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.pdf.grayscale,
                        lang.pick("Imagens em P&B", "Images in B&W"),
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.pdf.strip_metadata,
                        lang.pick("Remover metadados", "Strip metadata"),
                    )
                    .changed();
            }
            FileCategory::Document => {
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.document.recompress_office_media,
                        lang.pick(
                            "Recomprimir imagens internas (DOCX/PPTX/XLSX/EPUB)",
                            "Recompress embedded images (DOCX/PPTX/XLSX/EPUB)",
                        ),
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.document.minify_svg_json,
                        lang.pick("Minificar SVG e JSON", "Minify SVG and JSON"),
                    )
                    .changed();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang.pick("Qualidade das imagens", "Image quality"))
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}%", self.cmp_cfg.document.image_quality))
                                .size(12.0)
                                .color(theme::TEXT_PRIMARY),
                            );
                    });
                });
                changed |=
                    theme::slider_u8(ui, &mut self.cmp_cfg.document.image_quality, 20..=95)
                        .changed();
            }
            FileCategory::Archive | FileCategory::Other => {
                ui.label(
                    RichText::new(lang.pick("Algoritmo", "Algorithm"))
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_arc_fmt")
                    .selected_text(format!(".{}", self.cmp_cfg.archive.format.extension()))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (ArchiveFormat::Zst, "Zstandard (.zst)"),
                            (ArchiveFormat::Sevenz, "7-Zip LZMA2 (.7z)"),
                            (ArchiveFormat::Zip, "ZIP (.zip)"),
                            (ArchiveFormat::Xz, "XZ (.xz)"),
                            (ArchiveFormat::Br, "Brotli (.br)"),
                            (ArchiveFormat::Gz, "Gzip (.gz)"),
                            (ArchiveFormat::TarZst, "TAR + Zstd (.tar.zst)"),
                        ] {
                            if ui
                                .selectable_value(&mut self.cmp_cfg.archive.format, val, label)
                                .changed()
                            {
                                let max_l = match val {
                                    ArchiveFormat::Zst | ArchiveFormat::TarZst => 22,
                                    ArchiveFormat::Br => 11,
                                    _ => 9,
                                };
                                self.cmp_cfg.archive.level =
                                    self.cmp_cfg.archive.level.clamp(1, max_l);
                                changed = true;
                            }
                        }
                    });
                let max_l = match self.cmp_cfg.archive.format {
                    ArchiveFormat::Zst | ArchiveFormat::TarZst => 22,
                    ArchiveFormat::Br => 11,
                    _ => 9,
                };
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang.pick("Nível", "Level"))
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}", self.cmp_cfg.archive.level))
                                .size(12.0)
                                .color(theme::TEXT_PRIMARY),
                        );
                    });
                });
                changed |=
                    theme::slider_u8(ui, &mut self.cmp_cfg.archive.level, 1..=max_l).changed();
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.force_archive_all,
                        lang.pick("Empacotar tudo", "Pack everything"),
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.archive.extract_mode,
                        lang.pick("Modo extração", "Extract mode"),
                    )
                    .changed();
            }
        }
        if changed {
            self.cmp_cfg.preset = CompressionPreset::Custom;
        }
    }

    fn view_settings(&mut self, ui: &mut egui::Ui, inner_w: f32) {
        let lang = self.lang();

        // 1. Idioma / Language
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            theme::section_header(
                ui,
                lang.pick("Idioma", "Language"),
                Some(lang.pick(
                    "Escolha o idioma do aplicativo.",
                    "Choose the app language.",
                )),
            );
            ui.add_space(4.0);
            let gap = 6.0;
            let btn_w = ((inner_w - gap * 2.0) / 3.0).max(60.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &opt in AppLanguage::ALL {
                    let active = self.config.language == opt;
                    if theme::segment_button(ui, opt.label(lang), None, active, btn_w, 44.0)
                        .clicked()
                    {
                        self.config.language = opt;
                        let _ = self.config.save(&self.paths);
                    }
                }
            });
        });

        // 2. Conversor & Arquivos / Converter & Files
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            theme::section_header(
                ui,
                lang.pick("Conversor & Arquivos", "Converter & Files"),
                None,
            );
            if ui
                .checkbox(
                    &mut self.config.overwrite_existing,
                    lang.pick("Sobrescrever arquivos existentes", "Overwrite existing files"),
                )
                .changed()
            {
                let _ = self.config.save(&self.paths);
            }
            ui.add_space(2.0);
            theme::divider(ui);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(lang.pick("Pasta de saída", "Output folder"))
                            .size(12.5)
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("Downloads/XConversion")
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::ghost_button(ui, lang.pick("Abrir", "Open")).clicked() {
                        open_downloads_dir();
                    }
                });
            });
        });

        // 3. Compactor
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            theme::section_header(ui, "Compactor", None);
            ui.checkbox(
                &mut self.cmp_cfg.keep_smaller_only,
                lang.pick(
                    "Manter original se não diminuir",
                    "Keep original if not smaller",
                ),
            );
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.pick("Sufixo de saída", "Output suffix"))
                        .size(12.5)
                        .color(theme::TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.cmp_cfg.output_suffix)
                            .desired_width(110.0),
                    );
                });
            });
        });

        // 4. Formatos do Conversor (collapsible + category-filtered + auto-save)
        let active_count = self.config.presets.iter().filter(|p| p.enabled).count();
        let total_count = self.config.presets.len();
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.pick("Formatos do Conversor", "Converter Formats"))
                        .size(13.5)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let count_txt = format!("{active_count}/{total_count}");
                    theme::pill(ui, &count_txt, theme::BORDER_SUBTLE, theme::TEXT_MUTED);
                });
            });
            ui.add_space(4.0);
            if theme::accordion_button(
                ui,
                lang.pick("Gerenciar formatos ativos", "Manage active formats"),
                self.settings_presets_open,
            )
            .clicked()
            {
                self.settings_presets_open = !self.settings_presets_open;
            }

            if self.settings_presets_open {
                ui.add_space(6.0);
                let gap = 6.0;
                let chip_w = ((inner_w - gap * 2.0) / 3.0).max(58.0);
                for chunk in SETTINGS_PRESET_CATEGORIES.chunks(3) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (key, pt_label, en_label) in chunk {
                            let active = self.settings_presets_category == *key;
                            if theme::segment_button(
                                ui,
                                lang.pick(pt_label, en_label),
                                None,
                                active,
                                chip_w,
                                38.0,
                            )
                            .clicked()
                            {
                                self.settings_presets_category = (*key).to_string();
                            }
                        }
                    });
                }

                ui.add_space(4.0);
                theme::divider(ui);
                ui.add_space(2.0);

                let mut any_changed = false;
                for p in &mut self.config.presets {
                    if p.category != self.settings_presets_category {
                        continue;
                    }
                    let label = p.display_sidebar_name();
                    if ui.checkbox(&mut p.enabled, label).changed() {
                        any_changed = true;
                    }
                }
                if any_changed {
                    let _ = self.config.save(&self.paths);
                    self.sync_conv_preset_to_files();
                }

                ui.add_space(6.0);
                if theme::ghost_button(ui, lang.pick("Restaurar padrões", "Reset defaults"))
                    .clicked()
                {
                    self.config.reset_presets();
                    for pack in [ExtraPackId::DataStructured, ExtraPackId::Archives] {
                        self.config.activate_extra_pack(pack);
                    }
                    let _ = self.config.save(&self.paths);
                    self.sync_conv_preset_to_files();
                    self.banner = Some((
                        lang.pick("Formatos restaurados ao padrão.", "Formats reset to defaults.")
                            .into(),
                        theme::ACCENT_OK,
                    ));
                }
            }
        });

        // 5. Motores & Sobre / Engines & About
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            theme::section_header(ui, lang.pick("Motores & Sobre", "Engines & About"), None);
            ui.add_space(2.0);

            let (ff_pill, ff_col) = match &self.ffmpeg_state {
                FfmpegState::Ready { .. } => (lang.pick("Pronto", "Ready"), theme::ACCENT_OK),
                FfmpegState::Preparing => {
                    (lang.pick("Preparando...", "Preparing..."), theme::TEXT_MUTED)
                }
                FfmpegState::Unavailable(_) => {
                    (lang.pick("Indisponível", "Unavailable"), theme::ACCENT_WARN)
                }
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.pick("FFmpeg embarcado", "Bundled FFmpeg"))
                        .size(12.5)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::pill(ui, ff_pill, ff_col, ff_col);
                });
            });
            if let FfmpegState::Unavailable(err) = &self.ffmpeg_state {
                ui.label(RichText::new(err).size(11.0).color(theme::ACCENT_WARN));
            } else {
                ui.label(
                    RichText::new(lang.pick(
                        "Processamento offline de vídeo e áudio.",
                        "Offline video and audio processing.",
                    ))
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
                );
            }

            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(lang.pick("Motor Rust nativo", "Native Rust engine"))
                        .size(12.5)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::pill(
                        ui,
                        lang.pick("Ativo", "Active"),
                        theme::ACCENT_OK,
                        theme::ACCENT_OK,
                    );
                });
            });
            ui.label(
                RichText::new(lang.pick(
                    "Imagem, RAW, SVG, PDF, dados (JSON/YAML/TOML/CSV) e arquivos (ZIP/7Z/ZST/XZ/GZ/BR).",
                    "Image, RAW, SVG, PDF, data (JSON/YAML/TOML/CSV), and archives (ZIP/7Z/ZST/XZ/GZ/BR).",
                ))
                .size(11.0)
                .color(theme::TEXT_MUTED),
            );

            ui.add_space(4.0);
            theme::divider(ui);
            ui.add_space(2.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(format!("XConversion v{}", env!("CARGO_PKG_VERSION")))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );
            });
        });
    }
}

impl eframe::App for XConversionMobileApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_picker();
        self.poll_channels();

        if matches!(self.ffmpeg_state, FfmpegState::Preparing)
            || self.picker_waiting
            || self.conv_running
            || self.cmp_running
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        let [in_left, in_top, in_right, in_bottom] = safe_insets();

        egui::TopBottomPanel::top("mobile_top")
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PURE_BLACK)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .inner_margin(Margin {
                        left: (12.0 + in_left).round() as i8,
                        right: (12.0 + in_right).round() as i8,
                        top: (8.0 + in_top).round() as i8,
                        bottom: 8,
                    }),
            )
            .show(ctx, |ui| {
                self.view_header(ui);
            });

        egui::TopBottomPanel::bottom("mobile_bottom")
            .frame(egui::Frame::new().fill(theme::BG_PURE_BLACK))
            .show(ctx, |ui| {
                self.view_bottom_dock_and_nav(ui, in_left, in_right, in_bottom);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PURE_BLACK)
                    .inner_margin(Margin {
                        left: (12.0 + in_left).round() as i8,
                        right: (12.0 + in_right).round() as i8,
                        top: 10,
                        bottom: 10,
                    }),
            )
            .show(ctx, |ui| {
                let content_w = ui.available_width().max(240.0);
                let inner_w = (content_w - 24.0).max(180.0);
                let lang = self.lang();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(content_w);
                        ui.set_max_width(content_w);

                        if let Some((msg, color)) = self.banner.clone() {
                            theme::banner_frame(color).show(ui, |ui| {
                                ui.set_min_width(inner_w);
                                ui.set_max_width(inner_w);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(msg).size(12.0).color(color),
                                        )
                                        .wrap(),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if theme::ghost_button(
                                                ui,
                                                lang.pick("Fechar", "Close"),
                                            )
                                            .clicked()
                                            {
                                                self.banner = None;
                                            }
                                        },
                                    );
                                });
                            });
                            ui.add_space(4.0);
                        }

                        match self.tab {
                            MobileTab::Converter => self.view_converter(ui, content_w),
                            MobileTab::Compactor => self.view_compactor(ui, content_w),
                            MobileTab::Settings => self.view_settings(ui, inner_w),
                        }
                    });
            });
    }
}

fn summary_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.5).color(theme::TEXT_MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).size(11.5).color(theme::TEXT_PRIMARY));
        });
    });
}

fn resolve_paths() -> AppPaths {
    #[cfg(target_os = "android")]
    if let Some(base) = crate::platform_android::internal_data_dir() {
        return AppPaths::from_base_dir(base);
    }
    AppPaths::resolve()
        .unwrap_or_else(|_| AppPaths::from_base_dir(std::env::temp_dir().join("xconversion")))
}

fn resolve_system_lang_tag() -> Option<String> {
    #[cfg(target_os = "android")]
    {
        crate::platform_android::system_language()
    }
    #[cfg(not(target_os = "android"))]
    {
        xconversion_core::detect_system_language_tag()
    }
}

fn safe_insets() -> [f32; 4] {
    #[cfg(target_os = "android")]
    {
        crate::platform_android::insets_dp()
    }
    #[cfg(not(target_os = "android"))]
    {
        [0.0; 4]
    }
}

fn export_file(path: &std::path::Path) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        let name = path.file_name()?.to_str()?;
        crate::platform_android::export_to_downloads(&path.to_string_lossy(), name)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        None
    }
}

fn open_downloads_dir() {
    #[cfg(target_os = "android")]
    crate::platform_android::open_downloads();
}

fn short_preset_label(preset: &Preset) -> String {
    let stripped = preset
        .name
        .strip_prefix("To ")
        .or_else(|| preset.name.strip_prefix("to "))
        .unwrap_or(&preset.name);
    stripped.to_uppercase()
}

fn preset_category_label(category: &str, lang: ResolvedLanguage) -> &'static str {
    match category {
        "Image" => lang.pick("Imagem", "Image"),
        "Video" => lang.pick("Vídeo", "Video"),
        "Audio" => lang.pick("Áudio", "Audio"),
        "Document" => lang.pick("Documentos", "Documents"),
        "Data" => lang.pick("Dados", "Data"),
        "Archive" => lang.pick("Arquivos", "Archives"),
        _ => lang.pick("Outros", "Other"),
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

fn video_container_label(v: VideoContainer, lang: ResolvedLanguage) -> &'static str {
    match v {
        VideoContainer::Same => lang.pick("Mesmo", "Same"),
        VideoContainer::Mp4 => "MP4",
        VideoContainer::Mkv => "MKV",
        VideoContainer::Webm => "WebM",
        VideoContainer::Mov => "MOV",
        VideoContainer::Avi => "AVI",
        VideoContainer::Gif => "GIF",
    }
}

fn video_codec_label(v: VideoCodec, lang: ResolvedLanguage) -> &'static str {
    match v {
        VideoCodec::Auto => "Auto (H.264)",
        VideoCodec::H264 => "H.264 (AVC)",
        VideoCodec::H265 => "H.265 (HEVC)",
        VideoCodec::Av1 => "AV1",
        VideoCodec::Vp9 => "VP9",
        VideoCodec::Copy => lang.pick("Copiar (Remux)", "Copy (Remux)"),
        VideoCodec::Gif => "GIF",
    }
}

fn video_resolution_label(v: VideoResolution, lang: ResolvedLanguage) -> &'static str {
    match v {
        VideoResolution::Original => "Original",
        VideoResolution::P2160 => "4K (2160p)",
        VideoResolution::P1440 => "1440p",
        VideoResolution::P1080 => "1080p",
        VideoResolution::P720 => "720p",
        VideoResolution::P480 => "480p",
        VideoResolution::P360 => "360p",
        VideoResolution::Custom => lang.pick("Personalizada", "Custom"),
    }
}

fn video_speed_label(v: VideoSpeedPreset) -> &'static str {
    match v {
        VideoSpeedPreset::Ultrafast => "ultrafast",
        VideoSpeedPreset::Superfast => "superfast",
        VideoSpeedPreset::Veryfast => "veryfast",
        VideoSpeedPreset::Faster => "faster",
        VideoSpeedPreset::Fast => "fast",
        VideoSpeedPreset::Medium => "medium",
        VideoSpeedPreset::Slow => "slow",
        VideoSpeedPreset::Slower => "slower",
        VideoSpeedPreset::Veryslow => "veryslow",
    }
}

fn video_fps_label(v: VideoFps) -> &'static str {
    match v {
        VideoFps::Original => "Original",
        VideoFps::Fps60 => "60 fps",
        VideoFps::Fps30 => "30 fps",
        VideoFps::Fps24 => "24 fps",
        VideoFps::Fps15 => "15 fps",
    }
}

fn video_audio_label(v: VideoAudioCodec, lang: ResolvedLanguage) -> &'static str {
    match v {
        VideoAudioCodec::Copy => lang.pick("Copiar", "Copy"),
        VideoAudioCodec::Aac => "AAC",
        VideoAudioCodec::Opus => "Opus",
        VideoAudioCodec::Mp3 => "MP3",
        VideoAudioCodec::Flac => "FLAC",
        VideoAudioCodec::None => lang.pick("Sem áudio", "No audio"),
    }
}

fn audio_format_label(v: AudioOutputFormat, lang: ResolvedLanguage) -> &'static str {
    match v {
        AudioOutputFormat::Same => lang.pick("Mesmo", "Same"),
        AudioOutputFormat::Opus => "Opus",
        AudioOutputFormat::Mp3 => "MP3",
        AudioOutputFormat::Aac => "AAC (M4A)",
        AudioOutputFormat::Flac => "FLAC",
        AudioOutputFormat::Ogg => "OGG",
        AudioOutputFormat::Wav => "WAV",
    }
}

fn audio_channels_label(v: AudioChannels) -> &'static str {
    match v {
        AudioChannels::Original => "Original",
        AudioChannels::Mono => "Mono",
        AudioChannels::Stereo => "Stereo",
    }
}

fn image_format_label(v: ImageOutputFormat, lang: ResolvedLanguage) -> &'static str {
    match v {
        ImageOutputFormat::Same => lang.pick("Mesmo", "Same"),
        ImageOutputFormat::Webp => "WebP",
        ImageOutputFormat::Avif => "AVIF",
        ImageOutputFormat::Jpeg => "JPEG",
        ImageOutputFormat::Png => "PNG",
        ImageOutputFormat::Png8 => "PNG-8",
        ImageOutputFormat::Qoi => "QOI",
        ImageOutputFormat::Tiff => "TIFF",
        ImageOutputFormat::Bmp => "BMP",
        ImageOutputFormat::Ico => "ICO",
    }
}

fn pdf_mode_label(v: PdfMode, lang: ResolvedLanguage) -> &'static str {
    match v {
        PdfMode::Lossless => lang.pick("Sem perda (streams)", "Lossless (streams)"),
        PdfMode::Balanced => lang.pick("Equilibrado (72%)", "Balanced (72%)"),
        PdfMode::High => lang.pick("Alta (52%)", "High (52%)"),
        PdfMode::Extreme => lang.pick("Agressivo (30% P&B)", "Aggressive (30% B&W)"),
        PdfMode::Custom => lang.pick("Manual", "Custom"),
    }
}

fn format_mb(mb: f64) -> String {
    if (mb - mb.round()).abs() < 0.005 {
        format!("{mb:.0}")
    } else {
        format!("{mb:.1}")
    }
}
