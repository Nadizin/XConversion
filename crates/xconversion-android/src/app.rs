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

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MobileTab {
    Converter,
    Compactor,
    Config,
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
    (CompressionPreset::VisuallyLossless, "Visual", "Alta fidel."),
    (CompressionPreset::Balanced, "Equilibrado", "Uso geral"),
    (CompressionPreset::HighCompression, "Alta", "Bem menor"),
    (CompressionPreset::Extreme, "Agressivo", "Reducao max."),
    (CompressionPreset::Custom, "Manual", "Parametros"),
];

const CATEGORIES: [(FileCategory, &str); 6] = [
    (FileCategory::Image, "Imagem"),
    (FileCategory::Pdf, "PDF"),
    (FileCategory::Document, "Docs"),
    (FileCategory::Archive, "Arquivos"),
    (FileCategory::Video, "Video"),
    (FileCategory::Audio, "Audio"),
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
    tab: MobileTab,
    picker_target: MobileTab,
    picker_waiting: bool,
    banner: Option<(String, Color32)>,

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
    cmp_advanced_open: bool,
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
            .find(|p| p.enabled && p.category == "Image")
            .or_else(|| config.presets.iter().find(|p| p.enabled))
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "to-png".into());

        let cmp_cfg = config_for_preset(CompressionPreset::Balanced);
        let cmp_max_size_text = format_mb(cmp_cfg.max_size_mb);

        let (conv_tx, conv_rx) = mpsc::unbounded_channel();
        let (cmp_tx, cmp_rx) = mpsc::unbounded_channel();

        Self {
            rt,
            paths,
            config,
            tab: MobileTab::Converter,
            picker_target: MobileTab::Converter,
            picker_waiting: false,
            banner: None,
            conv_files: Vec::new(),
            conv_preset_id: default_preset,
            conv_jobs: Vec::new(),
            conv_running: false,
            conv_cancel: Arc::new(AtomicBool::new(false)),
            conv_tx,
            conv_rx,
            cmp_cfg,
            cmp_category: FileCategory::Image,
            cmp_queue: Vec::new(),
            cmp_running: false,
            cmp_cancel: None,
            cmp_summary: None,
            cmp_max_size_text,
            cmp_advanced_open: false,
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
                    MobileTab::Compactor | MobileTab::Config => {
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
                        format!("Conversao finalizada: {ok} ok, {err} erro(s)."),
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
                        "sem reducao".into()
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

        if ConversionManager::needs_ffmpeg(&jobs) {
            self.banner = Some((
                "Este formato usa FFmpeg (video/audio). No Android, os motores nativos (imagem, PDF, dados e arquivos compactados) funcionam offline.".into(),
                theme::ACCENT_WARN,
            ));
            return;
        }

        self.conv_jobs.clear();
        self.conv_running = true;
        self.banner = Some(("Convertendo arquivos...".into(), theme::TEXT_PRIMARY));
        self.conv_cancel = Arc::new(AtomicBool::new(false));

        let cancel = Arc::clone(&self.conv_cancel);
        let cfg = self.config.clone();
        let tx = self.conv_tx.clone();

        self.rt.spawn(async move {
            let mgr = ConversionManager::new(None, None, None, cfg);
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
            self.banner = Some((
                "Nota: video/audio precisa de FFmpeg; imagens, PDF, docs e arquivos funcionam 100% nativo no Android.".into(),
                theme::ACCENT_WARN,
            ));
        } else {
            self.banner = Some(("Compactando arquivos...".into(), theme::TEXT_PRIMARY));
        }

        self.cmp_running = true;
        self.cmp_summary = None;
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
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    RichText::new("XCONVERSION")
                        .size(18.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new("Conversor & Compactador • AMOLED")
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::ghost_button(ui, "Downloads").clicked() {
                    open_downloads_dir();
                }
            });
        });
    }

    fn view_bottom_nav(&mut self, ui: &mut egui::Ui, bottom_inset: f32) {
        egui::Frame::new()
            .fill(theme::BG_SURFACE)
            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .inner_margin(Margin {
                left: 10,
                right: 10,
                top: 8,
                bottom: (8.0 + bottom_inset).round() as i8,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let gap = 8.0;
                    let w = ((ui.available_width() - gap * 2.0) / 3.0).max(60.0);
                    ui.spacing_mut().item_spacing.x = gap;
                    for (tab, label) in [
                        (MobileTab::Converter, "Converter"),
                        (MobileTab::Compactor, "Compactor"),
                        (MobileTab::Config, "Config"),
                    ] {
                        if theme::segment_button(ui, label, None, self.tab == tab, w, 44.0)
                            .clicked()
                        {
                            self.tab = tab;
                        }
                    }
                });
            });
    }

    fn view_converter(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let gap = 8.0;
            let w_pick = (ui.available_width() - gap) * 0.65;
            let w_clear = (ui.available_width() - gap) * 0.35;
            if ui
                .add_sized(
                    Vec2::new(w_pick, 42.0),
                    egui::Button::new(
                        RichText::new("+ Arquivos")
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
                    !self.conv_running && (!self.conv_files.is_empty() || !self.conv_jobs.is_empty()),
                    egui::Button::new(
                        RichText::new("Limpar")
                            .size(13.0)
                            .color(theme::TEXT_MUTED),
                    )
                    .fill(theme::BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .min_size(Vec2::new(w_clear.max(60.0), 42.0)),
                )
                .clicked()
            {
                self.conv_files.clear();
                self.conv_jobs.clear();
            }
        });

        // Preset selector card
        theme::card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("FORMATO DE SAIDA")
                    .size(10.5)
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
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (id, label, compat) in enabled {
                        let text = if compat {
                            label
                        } else {
                            format!("{label} (outro tipo)")
                        };
                        if ui
                            .selectable_value(&mut self.conv_preset_id, id, text)
                            .changed()
                        {}
                    }
                });

            if let Some(p) = self
                .config
                .presets
                .iter_mut()
                .find(|p| p.id == self.conv_preset_id)
            {
                if p.category == "Image" {
                    ui.add_space(4.0);
                    if p.output_format.supports_quality_slider() {
                        ui.label(
                            RichText::new(format!("Qualidade: {}%", p.quality_percent))
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.add(egui::Slider::new(&mut p.quality_percent, 10..=100).show_value(false));
                    }
                    ui.label(
                        RichText::new(format!("Escala: {}%", p.scale_percent))
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add(egui::Slider::new(&mut p.scale_percent, 10..=100).show_value(false));
                } else if p.category == "Video" || p.category == "Audio" {
                    ui.label(
                        RichText::new("Requer FFmpeg (no Android, use Imagem, PDF, Dados ou Arquivos offline).")
                            .size(11.0)
                            .color(theme::ACCENT_WARN),
                    );
                }
            }
        });

        // Main action button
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

        // Queue / Job cards
        if self.conv_jobs.is_empty() {
            if self.conv_files.is_empty() {
                theme::card_frame().show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("Nenhum arquivo selecionado")
                                .size(14.0)
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new("Toque em + Arquivos para converter imagens, PDF, JSON/YAML/TOML/CSV ou ZIP/7Z.")
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.add_space(16.0);
                    });
                });
            } else {
                let mut remove_idx: Option<usize> = None;
                for (idx, path) in self.conv_files.iter().enumerate() {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("arquivo");
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(name).size(13.0));
                                ui.label(
                                    RichText::new(format_bytes(size))
                                        .size(11.0)
                                        .color(theme::TEXT_MUTED),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if theme::ghost_button(ui, "×").clicked() {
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
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new(in_name).size(13.0).strong());
                    ui.label(
                        RichText::new(format!("-> {out_name} ({})", job.preset_name))
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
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
                                    "Concluido em {:.2}s • {} paginas • {} -> {}",
                                    elapsed_secs,
                                    output_count,
                                    format_bytes(*input_size),
                                    format_bytes(*output_size)
                                )
                            } else {
                                format!(
                                    "Concluido em {:.2}s • {} -> {}",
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

    fn view_compactor(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let gap = 8.0;
            let w_pick = (ui.available_width() - gap) * 0.65;
            let w_clear = (ui.available_width() - gap) * 0.35;
            if ui
                .add_sized(
                    Vec2::new(w_pick, 42.0),
                    egui::Button::new(
                        RichText::new("+ Arquivos")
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
                    !self.cmp_running && !self.cmp_queue.is_empty(),
                    egui::Button::new(
                        RichText::new("Limpar")
                            .size(13.0)
                            .color(theme::TEXT_MUTED),
                    )
                    .fill(theme::BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .min_size(Vec2::new(w_clear.max(60.0), 42.0)),
                )
                .clicked()
            {
                self.cmp_queue.clear();
                self.cmp_summary = None;
            }
        });

        // Modes 3x2
        theme::card_frame().show(ui, |ui| {
            ui.label(RichText::new("MODO").size(10.5).color(theme::TEXT_MUTED));
            let gap = 6.0;
            let w = ((ui.available_width() - gap * 2.0) / 3.0).max(70.0);
            for chunk in MODES.chunks(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (preset, title, sub) in chunk {
                        let active = self.cmp_cfg.preset == *preset;
                        if theme::segment_button(ui, title, Some(sub), active, w, 46.0).clicked() {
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

            ui.separator();
            ui.label(RichText::new("CATEGORIA").size(10.5).color(theme::TEXT_MUTED));
            for chunk in CATEGORIES.chunks(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (cat, label) in chunk {
                        let active = self.cmp_category == *cat;
                        if theme::segment_button(ui, label, None, active, w, 38.0).clicked() {
                            self.cmp_category = *cat;
                        }
                    }
                });
            }

            ui.add_space(4.0);
            theme::subcard_frame(self.cmp_cfg.size_limit_enabled).show(ui, |ui| {
                if ui
                    .checkbox(
                        &mut self.cmp_cfg.size_limit_enabled,
                        RichText::new("Limite maximo de tamanho")
                            .size(12.5)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .changed()
                {
                    self.cmp_cfg.preset = CompressionPreset::Custom;
                }
                ui.label(
                    RichText::new("Reencoda automaticamente para caber no limite em MB.")
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );
                if self.cmp_cfg.size_limit_enabled {
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.cmp_max_size_text)
                                .desired_width(100.0),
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
                        for (mb, label) in SIZE_PRESETS {
                            let active = (self.cmp_cfg.max_size_mb - mb).abs() < 0.005;
                            if theme::segment_button(ui, label, None, active, 58.0, 32.0).clicked()
                            {
                                self.cmp_cfg.max_size_mb = mb;
                                self.cmp_max_size_text = format_mb(mb);
                                self.cmp_cfg.preset = CompressionPreset::Custom;
                            }
                        }
                    });
                }
            });

            ui.add_space(4.0);
            self.view_cmp_category_controls(ui);

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Limite").size(11.0).color(theme::TEXT_MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lim = if self.cmp_cfg.size_limit_enabled {
                        format!("<= {} MB", format_mb(self.cmp_cfg.max_size_mb))
                    } else {
                        "Sem limite".into()
                    };
                    ui.label(RichText::new(lim).size(11.0).color(theme::TEXT_PRIMARY));
                });
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Protecao").size(11.0).color(theme::TEXT_MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let guard = if self.cmp_cfg.keep_smaller_only {
                        "mantem menor"
                    } else {
                        "sempre salvar"
                    };
                    ui.label(RichText::new(guard).size(11.0).color(theme::TEXT_PRIMARY));
                });
            });
        });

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

        // Queue
        if self.cmp_queue.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("Fila vazia")
                            .size(14.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("Adicione imagens, PDFs, docs ou arquivos para compactar.")
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(12.0);
                });
            });
        } else {
            let mut remove_id: Option<String> = None;
            let mut send_to_conv: Option<PathBuf> = None;
            for item in &self.cmp_queue {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::pill(
                            ui,
                            category_short(item.category),
                            theme::BORDER_SUBTLE,
                            theme::TEXT_MUTED,
                        );
                        ui.label(RichText::new(&item.name).size(12.5).strong());
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if !self.cmp_running && theme::ghost_button(ui, "×").clicked() {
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
    }

    fn view_cmp_category_controls(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        match self.cmp_category {
            FileCategory::Image => {
                egui::ComboBox::from_id_salt("cmp_img_fmt")
                    .selected_text(format!("Formato: {:?}", self.cmp_cfg.image.format))
                    .width(ui.available_width())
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
                    ui.label(
                        RichText::new(format!("Qualidade: {}%", self.cmp_cfg.image.quality))
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.cmp_cfg.image.quality, 5..=100)
                                .show_value(false),
                        )
                        .changed();
                }
                let adv_label = if self.cmp_advanced_open {
                    "Controles avancados ▴"
                } else {
                    "Controles avancados ▾"
                };
                if theme::ghost_button(ui, adv_label).clicked() {
                    self.cmp_advanced_open = !self.cmp_advanced_open;
                }
                if self.cmp_advanced_open {
                    changed |= ui
                        .checkbox(&mut self.cmp_cfg.image.zopfli, "Zopfli (PNG extremo)")
                        .changed();
                    changed |= ui
                        .checkbox(&mut self.cmp_cfg.image.grayscale, "Escala de cinza")
                        .changed();
                    changed |= ui
                        .checkbox(&mut self.cmp_cfg.image.strip_metadata, "Remover metadados")
                        .changed();
                }
            }
            FileCategory::Pdf => {
                egui::ComboBox::from_id_salt("cmp_pdf_mode")
                    .selected_text(format!("Modo PDF: {:?}", self.cmp_cfg.pdf.mode))
                    .width(ui.available_width())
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
                    ui.label(
                        RichText::new(format!(
                            "Qualidade imagens: {}%",
                            self.cmp_cfg.pdf.image_quality
                        ))
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                    );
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
                ui.label(
                    RichText::new(format!(
                        "Qualidade imagens: {}%",
                        self.cmp_cfg.document.image_quality
                    ))
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
                );
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.cmp_cfg.document.image_quality, 20..=95)
                            .show_value(false),
                    )
                    .changed();
            }
            FileCategory::Archive | FileCategory::Other => {
                egui::ComboBox::from_id_salt("cmp_arc_fmt")
                    .selected_text(format!(
                        "Algoritmo: .{}",
                        self.cmp_cfg.archive.format.extension()
                    ))
                    .width(ui.available_width())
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
                                self.cmp_cfg.archive.level = self.cmp_cfg.archive.level.clamp(1, max_l);
                                changed = true;
                            }
                        }
                    });
                let max_l = match self.cmp_cfg.archive.format {
                    ArchiveFormat::Zst | ArchiveFormat::TarZst => 22,
                    ArchiveFormat::Br => 11,
                    _ => 9,
                };
                ui.label(
                    RichText::new(format!("Nivel: {}", self.cmp_cfg.archive.level))
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                );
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
            FileCategory::Video | FileCategory::Audio => {
                ui.label(
                    RichText::new("Video/audio no Android requer FFmpeg instalado. Imagens, PDF, Docs e Arquivos rodam 100% nativos.")
                        .size(11.5)
                        .color(theme::ACCENT_WARN),
                );
            }
        }
        if changed {
            self.cmp_cfg.preset = CompressionPreset::Custom;
        }
    }

    fn view_config(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("MOTORES OFFLINE (RUST NATIVO)")
                    .size(10.5)
                    .color(theme::TEXT_MUTED),
            );
            ui.label(
                RichText::new("• Imagens: PNG, JPG, WebP, GIF, BMP, ICO, TIFF, TGA, QOI, RAW, SVG")
                    .size(12.0)
                    .color(theme::ACCENT_OK),
            );
            ui.label(
                RichText::new("• Documentos & PDF: PDF -> imagens, PDF compress, Office, SVG/JSON")
                    .size(12.0)
                    .color(theme::ACCENT_OK),
            );
            ui.label(
                RichText::new("• Dados & Arquivos: JSON, YAML, TOML, CSV, ZIP, 7Z, ZST, XZ, GZ, BR")
                    .size(12.0)
                    .color(theme::ACCENT_OK),
            );
            ui.add_space(6.0);
            if theme::primary_button(ui, "Abrir pasta Downloads", true).clicked() {
                open_downloads_dir();
            }
        });

        theme::card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("SAIDA DO COMPACTOR")
                    .size(10.5)
                    .color(theme::TEXT_MUTED),
            );
            ui.checkbox(
                &mut self.cmp_cfg.keep_smaller_only,
                "Manter original se nao diminuir",
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("Sufixo:").size(12.5).color(theme::TEXT_MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut self.cmp_cfg.output_suffix)
                        .desired_width(110.0),
                );
            });
        });

        theme::card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("PRESETS DO CONVERSOR")
                    .size(10.5)
                    .color(theme::TEXT_MUTED),
            );
            let mut save_now = false;
            for p in &mut self.config.presets {
                let label = p.display_sidebar_name();
                ui.checkbox(&mut p.enabled, label);
            }
            if theme::primary_button(ui, "Salvar presets", true).clicked() {
                save_now = true;
            }
            if save_now {
                let res = self.config.save(&self.paths);
                self.banner = Some(match res {
                    Ok(()) => ("Presets salvos!".into(), theme::ACCENT_OK),
                    Err(e) => (format!("Erro ao salvar: {e}"), theme::ACCENT_ERR),
                });
            }
        });
    }
}

impl eframe::App for XConversionMobileApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_picker();
        self.poll_channels();

        if self.picker_waiting || self.conv_running || self.cmp_running {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        let [in_left, in_top, in_right, in_bottom] = safe_insets();

        egui::TopBottomPanel::top("mobile_top")
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PURE_BLACK)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .inner_margin(Margin {
                        left: (14.0 + in_left).round() as i8,
                        right: (14.0 + in_right).round() as i8,
                        top: (10.0 + in_top).round() as i8,
                        bottom: 10,
                    }),
            )
            .show(ctx, |ui| {
                self.view_header(ui);
            });

        egui::TopBottomPanel::bottom("mobile_bottom")
            .frame(egui::Frame::new().fill(theme::BG_PURE_BLACK))
            .show(ctx, |ui| {
                self.view_bottom_nav(ui, in_bottom);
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
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some((msg, color)) = self.banner.clone() {
                            theme::subcard_frame(false).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(msg).size(12.0).color(color));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if theme::ghost_button(ui, "×").clicked() {
                                                self.banner = None;
                                            }
                                        },
                                    );
                                });
                            });
                            ui.add_space(6.0);
                        }

                        match self.tab {
                            MobileTab::Converter => self.view_converter(ui),
                            MobileTab::Compactor => self.view_compactor(ui),
                            MobileTab::Config => self.view_config(ui),
                        }
                    });
            });
    }
}

fn resolve_paths() -> AppPaths {
    #[cfg(target_os = "android")]
    if let Some(base) = crate::platform_android::internal_data_dir() {
        return AppPaths::from_base_dir(base);
    }
    AppPaths::resolve().unwrap_or_else(|_| AppPaths::from_base_dir(std::env::temp_dir().join("xconversion")))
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
