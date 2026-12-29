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
use xconversion_core::{
    extra_pack_presets, AppConfig, AppPaths, ConversionEvent, ConversionJob, ConversionManager,
    ExtraPackId, ProgressMetrics,
};
#[cfg(not(target_os = "android"))]
use xconversion_core::EngineManager;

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

const MODES: [(CompressionPreset, &str, &str); 6] = [
    (CompressionPreset::Lossless, "Sem perda", "Zero perda"),
    (CompressionPreset::VisuallyLossless, "Visual intacto", "Alta fidelidade"),
    (CompressionPreset::Balanced, "Equilibrado", "Uso geral"),
    (CompressionPreset::HighCompression, "Alta", "Bem menor"),
    (CompressionPreset::Extreme, "Agressivo", "Reducao maxima"),
    (CompressionPreset::Custom, "Manual", "Por parametro"),
];

const CATEGORIES: [(FileCategory, &str); 6] = [
    (FileCategory::Video, "Video"),
    (FileCategory::Image, "Imagem"),
    (FileCategory::Audio, "Audio"),
    (FileCategory::Pdf, "PDF"),
    (FileCategory::Document, "Docs"),
    (FileCategory::Archive, "Arquivos"),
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
    presets_dirty: bool,
    tab: MobileTab,
    picker_target: MobileTab,
    picker_waiting: bool,
    banner: Option<(String, Color32)>,

    ffmpeg_state: FfmpegState,
    ffmpeg_rx: mpsc::UnboundedReceiver<FfmpegState>,

    // Converter state
    conv_files: Vec<PathBuf>,
    conv_preset_id: String,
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
}

impl XConversionMobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_amoled_theme(&cc.egui_ctx);

        let rt = tokio::runtime::Runtime::new().expect("Falha ao iniciar runtime Tokio");
        let paths = resolve_paths();
        let _ = paths.ensure_dirs();
        let mut config = AppConfig::load_or_create(&paths).unwrap_or_default();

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

        let default_preset = config
            .presets
            .iter()
            .find(|p| p.enabled && p.category == "Video")
            .or_else(|| config.presets.iter().find(|p| p.enabled && p.category == "Image"))
            .or_else(|| config.presets.iter().find(|p| p.enabled))
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "to-mp4".into());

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
                    _ => FfmpegState::Unavailable("FFmpeg nao encontrado neste sistema.".into()),
                };
                let _ = ffmpeg_tx.send(state);
            }
        });

        Self {
            rt,
            paths,
            config,
            presets_dirty: false,
            tab: MobileTab::Converter,
            picker_target: MobileTab::Converter,
            picker_waiting: false,
            banner: None,
            ffmpeg_state: FfmpegState::Preparing,
            ffmpeg_rx,
            conv_files: Vec::new(),
            conv_preset_id: default_preset,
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
        }
    }

    fn request_pick_files(&mut self, target: MobileTab) {
        self.picker_target = target;
        self.picker_waiting = true;
        #[cfg(target_os = "android")]
        crate::platform_android::pick_files();
        #[cfg(not(target_os = "android"))]
        {
            self.picker_waiting = false;
            self.banner = Some((
                "Seletor de arquivos nativo disponivel apenas no Android.".into(),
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
                        for p in picked {
                            if !self.conv_files.contains(&p) {
                                self.conv_files.push(p);
                            }
                        }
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
                stage: "Na fila".into(),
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
                            exported = Some(format!(
                                "{output_count} arquivos em Downloads/XConversion/"
                            ));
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
                    self.banner = Some((
                        format!("Conversao concluida: {ok} ok, {err} erro(s)."),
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
                        item.stage = res.message.unwrap_or_else(|| "Concluido".into());
                    }
                }
                CmpSignal::BatchDone(sum) => {
                    self.cmp_running = false;
                    self.cmp_cancel = None;
                    let saved = if sum.total_saved_bytes >= 0 {
                        format!(
                            "economizou {} ({:.1}%)",
                            format_bytes(sum.total_saved_bytes as u64),
                            sum.total_saved_percent
                        )
                    } else {
                        "sem reducao liquida".into()
                    };
                    self.banner = Some((
                        format!(
                            "Compactacao: {} ok, {} mantidos, {} erro(s) — {saved}.",
                            sum.succeeded, sum.skipped, sum.failed
                        ),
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
        if self.conv_running || self.conv_files.is_empty() {
            return;
        }
        let Some(preset) = self.config.find_preset(&self.conv_preset_id).cloned() else {
            self.banner = Some(("Preset selecionado nao encontrado.".into(), theme::ACCENT_ERR));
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
                        "Preparando motor de video/audio, aguarde alguns segundos...".into(),
                        theme::ACCENT_WARN,
                    ));
                    return;
                }
                FfmpegState::Unavailable(err) => {
                    self.banner = Some((
                        format!("Motor de video/audio indisponivel: {err}"),
                        theme::ACCENT_ERR,
                    ));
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
                        "Preparando motor de video/audio, aguarde alguns segundos...".into(),
                        theme::ACCENT_WARN,
                    ));
                    return;
                }
                FfmpegState::Unavailable(err) => {
                    self.banner = Some((
                        format!("Motor de video/audio indisponivel: {err}"),
                        theme::ACCENT_ERR,
                    ));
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
            item.stage = "Na fila".into();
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
        let (ff_label, ff_color) = match &self.ffmpeg_state {
            FfmpegState::Ready { .. } => ("FFmpeg", theme::ACCENT_OK),
            FfmpegState::Preparing => ("Iniciando...", theme::TEXT_MUTED),
            FfmpegState::Unavailable(_) => ("Sem FFmpeg", theme::ACCENT_WARN),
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

    fn view_bottom_dock_and_nav(&mut self, ui: &mut egui::Ui, in_left: f32, in_right: f32, in_bottom: f32) {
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
                // Fixed primary action button within thumb reach
                match self.tab {
                    MobileTab::Converter => {
                        if self.conv_running {
                            if theme::danger_button(ui, "Cancelar conversao").clicked() {
                                self.conv_cancel.store(true, Ordering::Relaxed);
                            }
                        } else if theme::primary_button(
                            ui,
                            &format!("Converter ({})", self.conv_files.len()),
                            !self.conv_files.is_empty(),
                        )
                        .clicked()
                        {
                            self.start_conversion();
                        }
                        ui.add_space(6.0);
                    }
                    MobileTab::Compactor => {
                        if self.cmp_running {
                            if theme::danger_button(ui, "Cancelar compactacao").clicked() {
                                if let Some(h) = &self.cmp_cancel {
                                    h.cancel_all();
                                }
                            }
                        } else if theme::primary_button(
                            ui,
                            &format!("Compactar ({})", self.cmp_queue.len()),
                            !self.cmp_queue.is_empty(),
                        )
                        .clicked()
                        {
                            self.start_compaction();
                        }
                        ui.add_space(6.0);
                    }
                    MobileTab::Settings => {
                        if self.presets_dirty {
                            if theme::primary_button(ui, "Salvar presets", true).clicked() {
                                let res = self.config.save(&self.paths);
                                match res {
                                    Ok(()) => {
                                        self.presets_dirty = false;
                                        self.banner = Some((
                                            "Presets salvos.".into(),
                                            theme::ACCENT_OK,
                                        ));
                                    }
                                    Err(e) => {
                                        self.banner = Some((
                                            format!("Erro ao salvar presets: {e}"),
                                            theme::ACCENT_ERR,
                                        ));
                                    }
                                }
                            }
                            ui.add_space(6.0);
                        }
                    }
                }

                // 3-tab bottom navigation bar (48dp touch targets)
                ui.horizontal(|ui| {
                    let gap = 8.0;
                    let w = ((ui.available_width() - gap * 2.0) / 3.0).max(56.0);
                    ui.spacing_mut().item_spacing.x = gap;
                    for (tab, label) in [
                        (MobileTab::Converter, "Converter"),
                        (MobileTab::Compactor, "Compactor"),
                        (MobileTab::Settings, "Ajustes"),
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
        let inner_w = (content_w - 24.0).max(180.0);

        // File picker row
        ui.horizontal(|ui| {
            let has_items = !self.conv_files.is_empty() || !self.conv_jobs.is_empty();
            if has_items {
                let gap = 8.0;
                let w_pick = (content_w - gap) * 0.68;
                let w_clear = (content_w - gap) * 0.32;
                if ui
                    .add_sized(
                        Vec2::new(w_pick, 48.0),
                        egui::Button::new(
                            RichText::new("+ Selecionar arquivos")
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
                            RichText::new("Limpar")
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
                }
            } else if ui
                .add_sized(
                    Vec2::new(content_w, 48.0),
                    egui::Button::new(
                        RichText::new("+ Selecionar arquivos")
                            .size(14.0)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .fill(theme::BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_STRONG)),
                )
                .clicked()
            {
                self.request_pick_files(MobileTab::Converter);
            }
        });

        // Format selector surface
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);

            ui.label(
                RichText::new("Formato de saida")
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
            );
            let current_label = self
                .config
                .find_preset(&self.conv_preset_id)
                .map(|p| p.display_sidebar_name())
                .unwrap_or_else(|| "Escolha o formato".into());

            let first_ext = self
                .conv_files
                .first()
                .and_then(|p| p.extension())
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase());

            let mut enabled: Vec<(String, String, bool)> = self
                .config
                .presets
                .iter()
                .filter(|p| p.enabled)
                .map(|p| {
                    let compat = first_ext
                        .as_deref()
                        .map(|ext| p.input_extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
                        .unwrap_or(true);
                    (p.id.clone(), p.display_sidebar_name(), compat)
                })
                .collect();
            enabled.sort_by_key(|(_, _, compat)| !*compat);

            egui::ComboBox::from_id_salt("mobile_conv_preset")
                .selected_text(RichText::new(current_label).size(14.0))
                .width(inner_w)
                .show_ui(ui, |ui| {
                    for (id, label, compat) in enabled {
                        let text = if compat {
                            label
                        } else {
                            format!("{label} (outro tipo)")
                        };
                        ui.selectable_value(&mut self.conv_preset_id, id, text);
                    }
                });

            if let Some(p) = self
                .config
                .presets
                .iter_mut()
                .find(|p| p.id == self.conv_preset_id)
            {
                if p.category == "Image" || p.category == "Video" {
                    ui.add_space(4.0);
                    ui.spacing_mut().slider_width = (inner_w - 8.0).max(140.0);
                    if p.output_format.supports_quality_slider() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Qualidade").size(12.0).color(theme::TEXT_MUTED));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{}%", p.quality_percent))
                                        .size(12.0)
                                        .color(theme::TEXT_PRIMARY),
                                );
                            });
                        });
                        ui.add(
                            egui::Slider::new(&mut p.quality_percent, 10..=100).show_value(false),
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Escala").size(12.0).color(theme::TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{}%", p.scale_percent))
                                    .size(12.0)
                                    .color(theme::TEXT_PRIMARY),
                            );
                        });
                    });
                    ui.add(egui::Slider::new(&mut p.scale_percent, 10..=100).show_value(false));
                }
            }
        });

        // Queue / Jobs
        if self.conv_jobs.is_empty() {
            if self.conv_files.is_empty() {
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Nenhum arquivo na fila")
                            .size(14.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(
                            "Converta videos, audios, imagens, PDFs, dados ou arquivos compactados direto no celular.",
                        )
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                    );
                });
            } else {
                let mut remove_idx: Option<usize> = None;
                for (idx, path) in self.conv_files.iter().enumerate() {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("arquivo");
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    theme::surface_frame().show(ui, |ui| {
                        ui.set_min_width(inner_w);
                        ui.set_max_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((inner_w - 52.0).max(120.0));
                                ui.add(egui::Label::new(RichText::new(name).size(13.0)).truncate());
                                ui.label(
                                    RichText::new(format_bytes(size))
                                        .size(11.0)
                                        .color(theme::TEXT_MUTED),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if theme::ghost_button(ui, "Remover").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                },
                            );
                        });
                    });
                }
                if let Some(i) = remove_idx {
                    self.conv_files.remove(i);
                }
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
                                RichText::new("Aguardando...")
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
                                format!(
                                    "Pronto em {:.2}s • {} paginas • {} -> {}",
                                    elapsed_secs,
                                    output_count,
                                    format_bytes(*input_size),
                                    format_bytes(*output_size)
                                )
                            } else {
                                format!(
                                    "Pronto em {:.2}s • {} -> {}",
                                    elapsed_secs,
                                    format_bytes(*input_size),
                                    format_bytes(*output_size)
                                )
                            };
                            ui.label(RichText::new(info).size(11.5).color(theme::ACCENT_OK));
                            if let Some(exp) = exported {
                                ui.label(
                                    RichText::new(format!("Salvo em {exp}"))
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                );
                            }
                            if theme::ghost_button(ui, "Compactar este arquivo").clicked() {
                                send_to_cmp = Some(job.output.clone());
                            }
                        }
                        ConvPhase::Failed(err) => {
                            ui.label(
                                RichText::new(format!("Erro: {err}"))
                                    .size(11.5)
                                    .color(theme::ACCENT_ERR),
                            );
                        }
                        ConvPhase::Cancelled => {
                            ui.label(
                                RichText::new("Cancelado")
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
                            RichText::new("+ Selecionar arquivos")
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
                            RichText::new("Limpar")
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
                        RichText::new("+ Selecionar arquivos")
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
                            category_short(item.category),
                            theme::BORDER_SUBTLE,
                            theme::TEXT_MUTED,
                        );
                        ui.add(
                            egui::Label::new(RichText::new(&item.name).size(12.5).strong())
                                .truncate(),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if !self.cmp_running && theme::ghost_button(ui, "Remover").clicked()
                                {
                                    remove_id = Some(item.id.clone());
                                }
                            },
                        );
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
                                ui.label(
                                    RichText::new(format!("Salvo em {exp}"))
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                );
                            }
                            if let Some(ref out) = item.output_path {
                                if theme::ghost_button(ui, "Converter este arquivo").clicked() {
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
                                RichText::new(
                                    item.error.as_deref().unwrap_or("Erro ao compactar"),
                                )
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
                if !self.conv_files.contains(&p) {
                    self.conv_files.push(p);
                }
                self.tab = MobileTab::Converter;
            }
        }

        // Compactor config card (single clean surface, zero nested boxes)
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().slider_width = (inner_w - 8.0).max(140.0);

            ui.label(RichText::new("Modo").size(12.0).color(theme::TEXT_MUTED));
            let mode_cols: usize = if inner_w < 380.0 { 2 } else { 3 };
            let gap = 6.0;
            let mode_w = ((inner_w - gap * (mode_cols as f32 - 1.0)) / mode_cols as f32).max(68.0);
            for chunk in MODES.chunks(mode_cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (preset, title, sub) in chunk {
                        let active = self.cmp_cfg.preset == *preset;
                        if theme::segment_button(ui, title, Some(sub), active, mode_w, 48.0)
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
                RichText::new("Categoria")
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
            );
            let cat_w = ((inner_w - gap * 2.0) / 3.0).max(60.0);
            for chunk in CATEGORIES.chunks(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (cat, label) in chunk {
                        let active = self.cmp_category == *cat;
                        if theme::segment_button(ui, label, None, active, cat_w, 44.0).clicked() {
                            self.cmp_category = *cat;
                        }
                    }
                });
            }

            ui.add_space(4.0);
            theme::divider(ui);
            ui.add_space(4.0);

            // Max size limit (flat, no nested box)
            if ui
                .checkbox(
                    &mut self.cmp_cfg.size_limit_enabled,
                    RichText::new("Limite maximo de tamanho")
                        .size(13.0)
                        .color(theme::TEXT_PRIMARY),
                )
                .changed()
            {
                self.cmp_cfg.preset = CompressionPreset::Custom;
            }
            ui.label(
                RichText::new("Reencoda automaticamente para caber no limite em MB.")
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

            // Compact 3-line summary
            let summary_out = match self.cmp_category {
                FileCategory::Video => {
                    format!("{:?} / {:?}", self.cmp_cfg.video.container, self.cmp_cfg.video.codec)
                }
                FileCategory::Image => {
                    if self.cmp_cfg.image.lossless {
                        format!("{:?} (lossless)", self.cmp_cfg.image.format)
                    } else {
                        format!(
                            "{:?} ({}%)",
                            self.cmp_cfg.image.format, self.cmp_cfg.image.quality
                        )
                    }
                }
                FileCategory::Audio => {
                    format!(
                        "{:?} {}k",
                        self.cmp_cfg.audio.format, self.cmp_cfg.audio.bitrate_kbps
                    )
                }
                FileCategory::Pdf => {
                    format!("{:?} ({}%)", self.cmp_cfg.pdf.mode, self.cmp_cfg.pdf.image_quality)
                }
                FileCategory::Document => format!("{}%", self.cmp_cfg.document.image_quality),
                FileCategory::Archive | FileCategory::Other => {
                    format!(
                        ".{} (L{})",
                        self.cmp_cfg.archive.format.extension(),
                        self.cmp_cfg.archive.level
                    )
                }
            };
            summary_row(ui, "Saida", &summary_out);
            let limit_text = if self.cmp_cfg.size_limit_enabled {
                format!("<= {} MB", format_mb(self.cmp_cfg.max_size_mb))
            } else {
                "Sem limite".to_string()
            };
            summary_row(ui, "Limite", &limit_text);
            summary_row(
                ui,
                "Protecao",
                if self.cmp_cfg.keep_smaller_only {
                    "mantem menor"
                } else {
                    "sempre salvar"
                },
            );
        });
    }

    fn view_cmp_category_controls(&mut self, ui: &mut egui::Ui, inner_w: f32) {
        let mut changed = false;
        match self.cmp_category {
            FileCategory::Video => {
                ui.label(RichText::new("Formato").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_vid_container")
                    .selected_text(format!("{:?}", self.cmp_cfg.video.container))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (VideoContainer::Same, "Mesmo"),
                            (VideoContainer::Mp4, "MP4"),
                            (VideoContainer::Mkv, "MKV"),
                            (VideoContainer::Webm, "WebM"),
                            (VideoContainer::Mov, "MOV"),
                            (VideoContainer::Gif, "GIF"),
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.cmp_cfg.video.container, val, label)
                                .changed();
                        }
                    });

                ui.label(RichText::new("Codec").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_vid_codec")
                    .selected_text(format!("{:?}", self.cmp_cfg.video.codec))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (VideoCodec::Auto, "Auto (H.264)"),
                            (VideoCodec::H264, "H.264 (AVC)"),
                            (VideoCodec::H265, "H.265 (HEVC)"),
                            (VideoCodec::Vp9, "VP9"),
                            (VideoCodec::Copy, "Copiar (Remux)"),
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.cmp_cfg.video.codec, val, label)
                                .changed();
                        }
                    });

                ui.label(
                    RichText::new("Resolucao")
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                );
                egui::ComboBox::from_id_salt("cmp_vid_res")
                    .selected_text(format!("{:?}", self.cmp_cfg.video.resolution))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (VideoResolution::Original, "Original"),
                            (VideoResolution::P1080, "1080p"),
                            (VideoResolution::P720, "720p"),
                            (VideoResolution::P480, "480p"),
                            (VideoResolution::P360, "360p"),
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.cmp_cfg.video.resolution, val, label)
                                .changed();
                        }
                    });

                if self.cmp_cfg.video.rate_mode == VideoRateMode::Crf
                    && self.cmp_cfg.video.codec != VideoCodec::Copy
                {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("CRF").size(12.0).color(theme::TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} (0 melhor / 51 menor)",
                                    self.cmp_cfg.video.crf
                                ))
                                .size(11.5)
                                .color(theme::TEXT_PRIMARY),
                            );
                        });
                    });
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.cmp_cfg.video.crf, 0..=51)
                                .show_value(false),
                        )
                        .changed();
                }

                let adv_label = if self.cmp_video_adv_open {
                    "Controles avancados ▴"
                } else {
                    "Controles avancados ▾"
                };
                if theme::ghost_button(ui, adv_label).clicked() {
                    self.cmp_video_adv_open = !self.cmp_video_adv_open;
                }
                if self.cmp_video_adv_open {
                    ui.label(
                        RichText::new("Velocidade")
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                    );
                    egui::ComboBox::from_id_salt("cmp_vid_spd")
                        .selected_text(format!("{:?}", self.cmp_cfg.video.speed_preset))
                        .width(inner_w)
                        .show_ui(ui, |ui| {
                            for (val, label) in [
                                (VideoSpeedPreset::Ultrafast, "ultrafast"),
                                (VideoSpeedPreset::Veryfast, "veryfast"),
                                (VideoSpeedPreset::Fast, "fast"),
                                (VideoSpeedPreset::Medium, "medium"),
                                (VideoSpeedPreset::Slow, "slow"),
                            ] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.cmp_cfg.video.speed_preset,
                                        val,
                                        label,
                                    )
                                    .changed();
                            }
                        });

                    ui.label(RichText::new("FPS").size(11.5).color(theme::TEXT_MUTED));
                    egui::ComboBox::from_id_salt("cmp_vid_fps")
                        .selected_text(format!("{:?}", self.cmp_cfg.video.fps))
                        .width(inner_w)
                        .show_ui(ui, |ui| {
                            for (val, label) in [
                                (VideoFps::Original, "Original"),
                                (VideoFps::Fps60, "60 fps"),
                                (VideoFps::Fps30, "30 fps"),
                                (VideoFps::Fps24, "24 fps"),
                            ] {
                                changed |= ui
                                    .selectable_value(&mut self.cmp_cfg.video.fps, val, label)
                                    .changed();
                            }
                        });

                    ui.label(
                        RichText::new("Audio do video")
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                    );
                    egui::ComboBox::from_id_salt("cmp_vid_audio")
                        .selected_text(format!("{:?}", self.cmp_cfg.video.audio_codec))
                        .width(inner_w)
                        .show_ui(ui, |ui| {
                            for (val, label) in [
                                (VideoAudioCodec::Copy, "Copiar"),
                                (VideoAudioCodec::Aac, "AAC"),
                                (VideoAudioCodec::Opus, "Opus"),
                                (VideoAudioCodec::Mp3, "MP3"),
                                (VideoAudioCodec::None, "Sem audio"),
                            ] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.cmp_cfg.video.audio_codec,
                                        val,
                                        label,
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
                            "Remover metadados",
                        )
                        .changed();
                }
            }
            FileCategory::Audio => {
                ui.label(RichText::new("Formato").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_aud_fmt")
                    .selected_text(format!("{:?}", self.cmp_cfg.audio.format))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (AudioOutputFormat::Same, "Mesmo"),
                            (AudioOutputFormat::Opus, "Opus"),
                            (AudioOutputFormat::Mp3, "MP3"),
                            (AudioOutputFormat::Aac, "AAC (M4A)"),
                            (AudioOutputFormat::Flac, "FLAC"),
                            (AudioOutputFormat::Ogg, "OGG"),
                            (AudioOutputFormat::Wav, "WAV"),
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.cmp_cfg.audio.format, val, label)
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

                ui.label(RichText::new("Canais").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_aud_ch")
                    .selected_text(format!("{:?}", self.cmp_cfg.audio.channels))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (AudioChannels::Original, "Original"),
                            (AudioChannels::Mono, "Mono"),
                            (AudioChannels::Stereo, "Stereo"),
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.cmp_cfg.audio.channels, val, label)
                                .changed();
                        }
                    });

                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.audio.strip_metadata,
                        "Remover metadados",
                    )
                    .changed();
            }
            FileCategory::Image => {
                ui.label(RichText::new("Formato").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_img_fmt")
                    .selected_text(format!("{:?}", self.cmp_cfg.image.format))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (ImageOutputFormat::Same, "Mesmo"),
                            (ImageOutputFormat::Webp, "WebP"),
                            (ImageOutputFormat::Avif, "AVIF"),
                            (ImageOutputFormat::Jpeg, "JPEG"),
                            (ImageOutputFormat::Png, "PNG"),
                            (ImageOutputFormat::Png8, "PNG-8"),
                            (ImageOutputFormat::Qoi, "QOI"),
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.cmp_cfg.image.format, val, label)
                                .changed();
                        }
                    });
                changed |= ui
                    .checkbox(&mut self.cmp_cfg.image.lossless, "Lossless")
                    .changed();
                if !self.cmp_cfg.image.lossless {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Qualidade").size(12.0).color(theme::TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{}%", self.cmp_cfg.image.quality))
                                    .size(12.0)
                                    .color(theme::TEXT_PRIMARY),
                            );
                        });
                    });
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.cmp_cfg.image.quality, 5..=100)
                                .show_value(false),
                        )
                        .changed();
                }
                let adv_label = if self.cmp_image_adv_open {
                    "Controles avancados ▴"
                } else {
                    "Controles avancados ▾"
                };
                if theme::ghost_button(ui, adv_label).clicked() {
                    self.cmp_image_adv_open = !self.cmp_image_adv_open;
                }
                if self.cmp_image_adv_open {
                    changed |= ui
                        .checkbox(&mut self.cmp_cfg.image.zopfli, "Zopfli (PNG extremo)")
                        .changed();
                    changed |= ui
                        .checkbox(&mut self.cmp_cfg.image.grayscale, "Escala de cinza")
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.cmp_cfg.image.strip_metadata,
                            "Remover metadados",
                        )
                        .changed();
                }
            }
            FileCategory::Pdf => {
                ui.label(RichText::new("Modo PDF").size(11.5).color(theme::TEXT_MUTED));
                egui::ComboBox::from_id_salt("cmp_pdf_mode")
                    .selected_text(format!("{:?}", self.cmp_cfg.pdf.mode))
                    .width(inner_w)
                    .show_ui(ui, |ui| {
                        for (val, label) in [
                            (PdfMode::Lossless, "Sem perda (streams)"),
                            (PdfMode::Balanced, "Equilibrado (72%)"),
                            (PdfMode::High, "Alta (52%)"),
                            (PdfMode::Extreme, "Agressivo (30% P&B)"),
                            (PdfMode::Custom, "Manual"),
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.cmp_cfg.pdf.mode, val, label)
                                .changed();
                        }
                    });
                if self.cmp_cfg.pdf.mode != PdfMode::Lossless {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Qualidade das imagens")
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
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.cmp_cfg.pdf.image_quality, 15..=95)
                                .show_value(false),
                        )
                        .changed();
                }
                changed |= ui
                    .checkbox(&mut self.cmp_cfg.pdf.grayscale, "Imagens em P&B")
                    .changed();
                changed |= ui
                    .checkbox(&mut self.cmp_cfg.pdf.strip_metadata, "Remover metadados")
                    .changed();
            }
            FileCategory::Document => {
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.document.recompress_office_media,
                        "Recomprimir imagens internas (DOCX/PPTX/XLSX/EPUB)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut self.cmp_cfg.document.minify_svg_json,
                        "Minificar SVG e JSON",
                    )
                    .changed();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Qualidade das imagens")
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
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.cmp_cfg.document.image_quality, 20..=95)
                            .show_value(false),
                    )
                    .changed();
            }
            FileCategory::Archive | FileCategory::Other => {
                ui.label(
                    RichText::new("Algoritmo")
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
                    ui.label(RichText::new("Nivel").size(12.0).color(theme::TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}", self.cmp_cfg.archive.level))
                                .size(12.0)
                                .color(theme::TEXT_PRIMARY),
                        );
                    });
                });
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.cmp_cfg.archive.level, 1..=max_l)
                            .show_value(false),
                    )
                    .changed();
                changed |= ui
                    .checkbox(&mut self.cmp_cfg.force_archive_all, "Empacotar tudo")
                    .changed();
                changed |= ui
                    .checkbox(&mut self.cmp_cfg.archive.extract_mode, "Modo extracao")
                    .changed();
            }
        }
        if changed {
            self.cmp_cfg.preset = CompressionPreset::Custom;
        }
    }

    fn view_settings(&mut self, ui: &mut egui::Ui, inner_w: f32) {
        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.label(
                RichText::new("Motores locais")
                    .size(13.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            let (ff_msg, ff_col) = match &self.ffmpeg_state {
                FfmpegState::Ready { .. } => {
                    ("FFmpeg embarcado: pronto (video e audio offline)", theme::ACCENT_OK)
                }
                FfmpegState::Preparing => ("FFmpeg embarcado: preparando...", theme::TEXT_MUTED),
                FfmpegState::Unavailable(err) => (err.as_str(), theme::ACCENT_WARN),
            };
            ui.label(RichText::new(ff_msg).size(12.0).color(ff_col));
            ui.label(
                RichText::new(
                    "Rust nativo: imagem, RAW, SVG, PDF, dados (JSON/YAML/TOML/CSV) e arquivos (ZIP/7Z/ZST/XZ/GZ/BR).",
                )
                .size(12.0)
                .color(theme::TEXT_MUTED),
            );
            ui.add_space(4.0);
            if theme::ghost_button(ui, "Abrir pasta Downloads").clicked() {
                open_downloads_dir();
            }
        });

        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.label(
                RichText::new("Saida do Compactor")
                    .size(13.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            ui.checkbox(
                &mut self.cmp_cfg.keep_smaller_only,
                "Manter original se nao diminuir",
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("Sufixo").size(12.5).color(theme::TEXT_MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut self.cmp_cfg.output_suffix)
                        .desired_width(110.0),
                );
            });
        });

        theme::surface_frame().show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.label(
                RichText::new("Presets do Conversor")
                    .size(13.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            for p in &mut self.config.presets {
                let label = p.display_sidebar_name();
                if ui.checkbox(&mut p.enabled, label).changed() {
                    self.presets_dirty = true;
                }
            }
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
                                            if theme::ghost_button(ui, "Fechar").clicked() {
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
