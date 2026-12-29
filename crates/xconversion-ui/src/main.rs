#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod compactor_tab;
mod theme;

use compactor_tab::{CompactorMsg, CompactorState};

use clap::{Parser, Subcommand};
use iced::widget::{
    button, checkbox, column, container, horizontal_rule, lazy, pick_list, progress_bar, row,
    slider, text, text_input, toggler, Space,
};
use iced::{Alignment, Element, Length, Subscription, Task, Theme};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use xconversion_core::converter::{
    format_bytes, format_duration, render_template_base, validate_input_file,
};
use xconversion_core::{
    all_known_input_groups, detect_system_language_tag, AppConfig, AppLanguage, AppPaths,
    ConversionBackend, ConversionEvent, ConversionJob, ConversionManager, DownloadProgress,
    EncodingSpeed, EngineKind, EngineManager, EngineStatus, ExtraPackId, ExtraPackStatus,
    ExtrasManager, GpuCapabilities, IntegrationStatus, OsIntegration, OutputFormat,
    PostConversionAction, PreferredGpuVendor, Preset, ProgressMetrics, ResolvedLanguage, Rotation,
};

#[derive(Parser, Debug, Clone)]
#[command(name = "xconversion", version, about = "XConversion AMOLED UI")]
struct CliArgs {
    #[command(subcommand)]
    command: Option<UiCommand>,
}

#[derive(Subcommand, Debug, Clone)]
enum UiCommand {
    /// Abre a janelinha compacta de conversao (usado pelo menu de contexto)
    Convert {
        #[arg(short, long)]
        preset: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Abre a janelinha compacta de compactacao (usado pelo menu de contexto)
    Compact {
        #[arg(short, long, default_value = "balanced")]
        preset: String,
        #[arg(long)]
        max_mb: Option<f64>,
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Abre a janela de configuracoes e presets
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMode {
    PopupConvert,
    PopupCompact,
    Dashboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DashTab {
    ConversionPresets,
    Converter,
    Compactor,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    General,
    Extras,
}

#[derive(Debug, Clone)]
enum JobPhase {
    Queued,
    Running(ProgressMetrics),
    Completed {
        elapsed_secs: f64,
        input_size: u64,
        output_size: u64,
        output_count: usize,
    },
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone)]
struct JobCard {
    id: usize,
    input: PathBuf,
    output: PathBuf,
    preset_name: String,
    backend: Option<ConversionBackend>,
    phase: JobPhase,
    rev: u64,
}

#[derive(Debug, Clone)]
enum WorkerSignal {
    EngineDownload(DownloadProgress),
    EngineReady {
        gpu: GpuCapabilities,
    },
    EngineError(String),
    Conversion(ConversionEvent),
    BatchFinished,
    StatusRefreshed {
        engine: EngineStatus,
        gpu: Option<GpuCapabilities>,
        integration: IntegrationStatus,
        extras: Vec<ExtraPackStatus>,
    },
    ExtrasUpdated {
        config: AppConfig,
        statuses: Vec<ExtraPackStatus>,
        integration: IntegrationStatus,
        message: String,
    },
    InfoBanner(String),
}

#[derive(Debug, Clone)]
struct PendingFile {
    path: PathBuf,
    name: String,
    ext_badge: String,
    size_bytes: u64,
    size_label: String,
}

#[derive(Debug, Clone, Default)]
struct CachedBatchCompat {
    compatible_ids: Vec<String>,
    primary: Vec<(String, String, String)>,
    transforms: Vec<(String, String)>,
    input_extensions: Vec<String>,
    unsupported_extensions: Vec<String>,
    mixed_incompatible: bool,
    suggested_extra_packs: Vec<ExtraPackId>,
}

#[derive(Debug, Clone)]
enum Message {
    WorkerBatch(Vec<WorkerSignal>),
    CompactorBatch(Vec<compactor_tab::CompactorSignal>),
    AutoCloseTick,
    FileDropped(PathBuf),
    SwitchTab(DashTab),
    SelectSettingsSection(SettingsSection),
    OpenExtrasSettings,
    Compactor(CompactorMsg),
    // Quick converter tab
    DismissBanner,
    SelectQuickPresetId(String),
    ToggleQuickTransforms,
    ChangeQuickQuality(u8),
    ChangeQuickScale(u16),
    PickFiles,
    PickFolderConvert,
    FilesLoaded(Vec<PendingFile>),
    RemovePendingFile(usize),
    EditSelectedQuickPreset,
    ClearPendingFiles,
    StartDashboardConversion,
    CancelConversion,
    KeepOpen,
    OpenOutputFolder(PathBuf),
    SendToCompactor(PathBuf),
    CloseApp,
    // 3-Column Presets Editor
    SelectPresetIndex(usize),
    NewPreset,
    DuplicatePreset,
    MovePresetUp,
    MovePresetDown,
    DeletePreset,
    EditPresetName(String),
    EditPresetFolder(String),
    TogglePresetEnabled(bool),
    ChangeOutputFormat(OutputFormat),
    ChangeQuality(u8),
    ChangeEncodingSpeed(EncodingSpeed),
    ChangeScalePercent(u16),
    SetMaxHeight(Option<u32>),
    SetMaxSizePreset(Option<f32>),
    EditMaxSizeInput(String),
    SetRotation(Rotation),
    TogglePresetRemux(bool),
    TogglePresetAudio(bool),
    ChangeAudioBitrate(u32),
    EditFilenameTemplate(String),
    ChangePostAction(PostConversionAction),
    ToggleInputExtension(String, bool),
    ToggleInputGroup(String, bool),
    ResetPresets,
    SavePresets,
    // Settings tab (General + Extras & Codecs)
    ChangeLanguage(AppLanguage),
    TogglePreferGpu(bool),
    ChangePreferredGpu(PreferredGpuVendor),
    ToggleAutoClose(bool),
    ToggleOverwrite(bool),
    DownloadOrUpdateEngine,
    ReprobeGpu,
    RemoveEngine,
    InstallMenu,
    UninstallMenu,
    InstallExtraPack(ExtraPackId),
    RemoveExtraPack(ExtraPackId),
    DismissExtrasNotice,
}

struct XConversionApp {
    mode: AppMode,
    tab: DashTab,
    paths: AppPaths,
    config: AppConfig,
    system_lang_tag: Option<String>,
    selected_preset_idx: usize,
    max_size_input: String,
    presets_dirty: bool,
    // Async worker communication
    rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<WorkerSignal>>>,
    tx: mpsc::UnboundedSender<WorkerSignal>,
    cancel_flag: Arc<AtomicBool>,
    refresh_in_flight: Arc<AtomicBool>,
    // Runtime state
    is_busy: bool,
    download_progress: Option<DownloadProgress>,
    jobs: Vec<JobCard>,
    auto_close_ticks: Option<u32>,
    keep_open: bool,
    banner: Option<String>,
    // Quick converter state
    pending_files: Vec<PendingFile>,
    pending_total_bytes: u64,
    pending_compat: CachedBatchCompat,
    quick_preset_id: String,
    quick_transforms_open: bool,
    // Settings tab state
    settings_section: SettingsSection,
    engine_status: Option<EngineStatus>,
    gpu_caps: Option<GpuCapabilities>,
    integration_status: IntegrationStatus,
    extras_statuses: Vec<ExtraPackStatus>,
    dismiss_extras_notice: bool,
    compactor: CompactorState,
}

impl XConversionApp {
    fn boot(args: CliArgs) -> (Self, Task<Message>) {
        let paths = AppPaths::resolve().expect("Falha ao resolver caminhos do app");
        let config = AppConfig::load_or_create(&paths).unwrap_or_default();
        let system_lang_tag = detect_system_language_tag();
        let lang = config
            .language
            .resolve_with_system(system_lang_tag.as_deref());
        let (tx, rx) = mpsc::unbounded_channel();
        let integration_status = IntegrationStatus {
            installed: false,
            details: lang.pick("Verificando...", "Checking...").into(),
        };
        let extras_statuses = Vec::new();

        let (mode, tab, auto_convert, auto_compact) = match args.command {
            Some(UiCommand::Convert { preset, files }) => (
                AppMode::PopupConvert,
                DashTab::Converter,
                Some((preset, files)),
                None,
            ),
            Some(UiCommand::Compact {
                preset,
                max_mb,
                files,
            }) => (
                AppMode::PopupCompact,
                DashTab::Compactor,
                None,
                Some((preset, max_mb, files)),
            ),
            Some(UiCommand::Settings) | None => {
                (AppMode::Dashboard, DashTab::ConversionPresets, None, None)
            }
        };

        let initial_max_size = config
            .presets
            .first()
            .and_then(|p| p.max_size_mb)
            .map(format_size_mb)
            .unwrap_or_default();

        let mut app = Self {
            mode,
            tab,
            paths,
            config,
            system_lang_tag,
            selected_preset_idx: 0,
            max_size_input: initial_max_size,
            presets_dirty: false,
            rx: Arc::new(tokio::sync::Mutex::new(rx)),
            tx,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            refresh_in_flight: Arc::new(AtomicBool::new(false)),
            is_busy: false,
            download_progress: None,
            jobs: Vec::new(),
            auto_close_ticks: None,
            keep_open: false,
            banner: None,
            pending_files: Vec::new(),
            pending_total_bytes: 0,
            pending_compat: CachedBatchCompat::default(),
            quick_preset_id: String::new(),
            quick_transforms_open: false,
            settings_section: SettingsSection::General,
            engine_status: None,
            gpu_caps: None,
            integration_status,
            extras_statuses,
            dismiss_extras_notice: false,
            compactor: CompactorState::default(),
        };

        if let Some((preset_id, files)) = auto_convert {
            app.launch_conversion(preset_id, files);
        } else if let Some((preset_slug, max_mb, files)) = auto_compact {
            let paths = app.paths.clone();
            let prefer_managed = app.config.prefer_managed_ffmpeg;
            let prefer_gpu = app.config.prefer_gpu;
            let preferred_vendor = app.config.preferred_gpu_vendor;
            app.compactor.start_popup_compact(
                &preset_slug,
                max_mb,
                files,
                paths,
                prefer_managed,
                prefer_gpu,
                preferred_vendor,
            );
        } else {
            app.spawn_refresh_status(false);
        }

        (app, Task::none())
    }

    fn lang(&self) -> ResolvedLanguage {
        self.config
            .language
            .resolve_with_system(self.system_lang_tag.as_deref())
    }

    fn refresh_pending_cache(&mut self) {
        self.pending_total_bytes = self.pending_files.iter().map(|f| f.size_bytes).sum();
        let paths: Vec<PathBuf> = self.pending_files.iter().map(|f| f.path.clone()).collect();
        let compat = self.config.analyze_batch_compatibility(&paths);
        self.pending_compat = CachedBatchCompat {
            compatible_ids: compat.compatible.iter().map(|p| p.id.clone()).collect(),
            primary: compat
                .primary
                .iter()
                .map(|p| (p.id.clone(), short_preset_label(p), p.category.clone()))
                .collect(),
            transforms: compat
                .transforms
                .iter()
                .map(|p| (p.id.clone(), p.display_sidebar_name()))
                .collect(),
            input_extensions: compat.input_extensions,
            unsupported_extensions: compat.unsupported_extensions,
            mixed_incompatible: compat.mixed_incompatible,
            suggested_extra_packs: compat.suggested_extra_packs,
        };
        self.quick_preset_id = self
            .config
            .recommended_preset_for_batch(&paths, &self.quick_preset_id)
            .unwrap_or_default();
    }

    fn title(&self) -> String {
        let lang = self.lang();
        match self.mode {
            AppMode::PopupConvert => "XConversion".into(),
            AppMode::PopupCompact => {
                format!("XConversion — {}", lang.pick("Compactar", "Compress"))
            }
            AppMode::Dashboard => {
                format!(
                    "XConversion — {}",
                    lang.pick("Configurações & Conversor", "Settings & Converter")
                )
            }
        }
    }

    fn theme(&self) -> Theme {
        theme::amoled_theme()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            receiver_subscription(
                "worker-signals",
                Arc::clone(&self.rx),
                Message::WorkerBatch,
            ),
            receiver_subscription(
                "compactor-signals",
                Arc::clone(&self.compactor.rx),
                Message::CompactorBatch,
            ),
        ];

        if self.auto_close_ticks.is_some() {
            subs.push(
                iced::time::every(Duration::from_millis(200)).map(|_| Message::AutoCloseTick),
            );
        }

        if self.mode == AppMode::Dashboard {
            subs.push(iced::event::listen_with(|event, _status, _id| match event {
                iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                    Some(Message::FileDropped(path))
                }
                _ => None,
            }));
        }

        Subscription::batch(subs)
    }

    fn spawn_refresh_status(&self, force_reprobe: bool) {
        if !force_reprobe && self.refresh_in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        if force_reprobe {
            self.refresh_in_flight.store(true, Ordering::Release);
        }
        let paths = self.paths.clone();
        let prefer_managed = self.config.prefer_managed_ffmpeg;
        let config_snap = self.config.clone();
        let tx = self.tx.clone();
        let in_flight = Arc::clone(&self.refresh_in_flight);
        tokio::spawn(async move {
            let mgr = EngineManager::new(paths.clone());
            let paths_bg = paths.clone();
            let (engine, blocking) = tokio::join!(
                mgr.status(prefer_managed),
                tokio::task::spawn_blocking(move || {
                    let integration = OsIntegration::status();
                    let extras = ExtrasManager::new(paths_bg).status_all(&config_snap);
                    (integration, extras)
                })
            );
            let gpu = if let Some(ref ff) = engine.ffmpeg_path {
                let sig = engine.version_line.as_deref().unwrap_or("ffmpeg");
                if !force_reprobe {
                    match GpuCapabilities::load_cached(&paths, sig) {
                        Some(c) => Some(c),
                        None => {
                            let c = GpuCapabilities::probe(ff, sig).await;
                            let _ = c.save_cache(&paths);
                            Some(c)
                        }
                    }
                } else {
                    let c = GpuCapabilities::probe(ff, sig).await;
                    let _ = c.save_cache(&paths);
                    Some(c)
                }
            } else {
                None
            };
            if let Ok((integration, extras)) = blocking {
                let _ = tx.send(WorkerSignal::StatusRefreshed {
                    engine,
                    gpu,
                    integration,
                    extras,
                });
            }
            in_flight.store(false, Ordering::Release);
        });
    }

    fn launch_conversion(&mut self, preset_id: String, files: Vec<PathBuf>) {
        let lang = self.lang();
        let Some(preset) = self.config.find_preset(&preset_id).cloned() else {
            self.banner = Some(match lang {
                ResolvedLanguage::PtBr => format!("Preset '{preset_id}' não encontrado."),
                ResolvedLanguage::En => format!("Preset '{preset_id}' not found."),
            });
            return;
        };

        let valid_files: Vec<PathBuf> = files
            .into_iter()
            .filter(|f| validate_input_file(f).is_ok())
            .collect();

        if valid_files.is_empty() {
            self.banner = Some(
                lang.pick(
                    "Nenhum arquivo válido selecionado.",
                    "No valid files selected.",
                )
                .into(),
            );
            return;
        }

        self.is_busy = true;
        self.jobs.clear();
        self.download_progress = None;
        self.auto_close_ticks = None;
        self.banner = None;
        self.cancel_flag = Arc::new(AtomicBool::new(false));

        let paths = self.paths.clone();
        let config = self.config.clone();
        let tx = self.tx.clone();
        let cancel = Arc::clone(&self.cancel_flag);
        let cached_engine = self.engine_status.as_ref().and_then(|st| {
            match (&st.ffmpeg_path, &st.ffprobe_path) {
                (Some(ff), Some(fp)) if ff.exists() && fp.exists() => {
                    Some((ff.clone(), fp.clone(), st.version_line.clone().unwrap_or_else(|| "ffmpeg".into())))
                }
                _ => None,
            }
        });
        let cached_gpu = self.gpu_caps.clone();

        let jobs: Vec<ConversionJob> = valid_files
            .into_iter()
            .enumerate()
            .map(|(id, input)| ConversionJob {
                id,
                input,
                preset: preset.clone(),
            })
            .collect();

        tokio::spawn(async move {
            let (ff, fp, gpu) = if ConversionManager::needs_ffmpeg(&jobs) {
                let (ff, fp, sig) = if let Some(cached) = cached_engine {
                    cached
                } else {
                    let engine = EngineManager::new(paths.clone());
                    let tx_dl = tx.clone();
                    let ensured = engine
                        .ensure_ffmpeg(config.prefer_managed_ffmpeg, move |prog| {
                            let _ = tx_dl.send(WorkerSignal::EngineDownload(prog));
                        })
                        .await;

                    match ensured {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = tx.send(WorkerSignal::EngineError(format!(
                                "Falha ao preparar FFmpeg: {e}"
                            )));
                            let _ = tx.send(WorkerSignal::BatchFinished);
                            return;
                        }
                    }
                };

                let gpu = if let Some(c) = cached_gpu.filter(|c| c.ffmpeg_signature == sig) {
                    c
                } else {
                    match GpuCapabilities::load_cached(&paths, &sig) {
                        Some(c) => c,
                        None => {
                            let _ = tx.send(WorkerSignal::EngineDownload(DownloadProgress {
                                stage: "Detectando aceleracao de hardware da GPU...".into(),
                                downloaded_bytes: 0,
                                total_bytes: None,
                                speed_bps: 0,
                            }));
                            let c = GpuCapabilities::probe(&ff, &sig).await;
                            let _ = c.save_cache(&paths);
                            c
                        }
                    }
                };

                let _ = tx.send(WorkerSignal::EngineReady { gpu: gpu.clone() });
                (Some(ff), Some(fp), Some(gpu))
            } else {
                (None, None, None)
            };

            let manager = ConversionManager::new(ff, fp, gpu, config);
            let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
            let tx_ev = tx.clone();
            let forwarder = tokio::spawn(async move {
                let mut last_progress: HashMap<usize, Instant> = HashMap::new();
                while let Some(ev) = ev_rx.recv().await {
                    if let ConversionEvent::Progress { job_id, ref metrics } = ev {
                        let now = Instant::now();
                        let allow = metrics.percent >= 99.9
                            || last_progress
                                .get(&job_id)
                                .is_none_or(|t| now.duration_since(*t) >= Duration::from_millis(60));
                        if !allow {
                            continue;
                        }
                        last_progress.insert(job_id, now);
                    }
                    let _ = tx_ev.send(WorkerSignal::Conversion(ev));
                }
            });

            manager.run_batch(jobs, ev_tx, cancel).await;
            let _ = forwarder.await;
            let _ = tx.send(WorkerSignal::BatchFinished);
        });
    }

    fn resolved_compactor_hw(&self) -> xcompactor_core::HwAccel {
        compactor_tab::resolve_app_hw_accel(
            self.config.prefer_gpu,
            self.config.preferred_gpu_vendor,
            self.gpu_caps.as_ref(),
        )
    }

    fn selected_preset_mut(&mut self) -> Option<&mut Preset> {
        self.config.presets.get_mut(self.selected_preset_idx)
    }

    fn sync_preset_inputs(&mut self) {
        self.max_size_input = self
            .config
            .presets
            .get(self.selected_preset_idx)
            .and_then(|p| p.max_size_mb)
            .map(format_size_mb)
            .unwrap_or_default();
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let lang = self.lang();
        match message {
            Message::WorkerBatch(signals) => {
                for sig in signals {
                    self.apply_signal(sig);
                }
            }
            Message::CompactorBatch(signals) => {
                let mut should_autoclose = false;
                for sig in signals {
                    if matches!(
                        &sig,
                        compactor_tab::CompactorSignal::BatchDone(s)
                            if self.mode == AppMode::PopupCompact
                                && self.config.auto_close_on_success
                                && !self.keep_open
                                && s.failed == 0
                                && s.cancelled == 0
                    ) {
                        should_autoclose = true;
                    }
                    if let Some(msg) = self.compactor.apply_signal(sig, lang) {
                        self.banner = Some(msg);
                    }
                }
                if should_autoclose {
                    let ticks = (self.config.auto_close_delay_ms / 200).max(5) as u32;
                    self.auto_close_ticks = Some(ticks);
                }
            }
            Message::AutoCloseTick => {
                if let Some(rem) = self.auto_close_ticks {
                    if self.keep_open {
                        self.auto_close_ticks = None;
                    } else if rem <= 1 {
                        return iced::exit();
                    } else {
                        self.auto_close_ticks = Some(rem - 1);
                    }
                }
            }
            Message::FileDropped(path) => {
                if self.tab == DashTab::Compactor {
                    let app_hw = self.resolved_compactor_hw();
                    let (task, banner) =
                        self.compactor
                            .update(CompactorMsg::PathDropped(path), None, app_hw, lang);
                    if let Some(msg) = banner {
                        self.banner = Some(msg);
                    }
                    return task.map(Message::Compactor);
                } else {
                    self.tab = DashTab::Converter;
                    let fallback = lang.pick("ARQ", "FILE").to_string();
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let mut raw = Vec::new();
                                if path.is_file() {
                                    raw.push(path);
                                } else if path.is_dir() {
                                    collect_paths_recursive(&path, &mut raw);
                                }
                                build_pending_files(raw, &fallback)
                            })
                            .await
                            .unwrap_or_default()
                        },
                        Message::FilesLoaded,
                    );
                }
            }
            Message::Compactor(cmsg) => {
                if let CompactorMsg::SendToConverter(path) = cmsg {
                    self.tab = DashTab::Converter;
                    let fallback = lang.pick("ARQ", "FILE").to_string();
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                if path.is_file() {
                                    build_pending_files(vec![path], &fallback)
                                } else {
                                    Vec::new()
                                }
                            })
                            .await
                            .unwrap_or_default()
                        },
                        Message::FilesLoaded,
                    );
                }
                let ff = self
                    .engine_status
                    .as_ref()
                    .and_then(|e| e.ffmpeg_path.clone());
                let app_hw = self.resolved_compactor_hw();
                let (task, banner) = self.compactor.update(cmsg, ff, app_hw, lang);
                if let Some(msg) = banner {
                    self.banner = Some(msg);
                }
                return task.map(Message::Compactor);
            }
            Message::SwitchTab(tab) => {
                self.tab = tab;
                if tab == DashTab::Settings && self.engine_status.is_none() {
                    self.spawn_refresh_status(false);
                }
            }
            Message::SelectSettingsSection(section) => {
                self.settings_section = section;
                if self.engine_status.is_none() {
                    self.spawn_refresh_status(false);
                }
            }
            Message::OpenExtrasSettings => {
                self.tab = DashTab::Settings;
                self.settings_section = SettingsSection::Extras;
                if self.engine_status.is_none() {
                    self.spawn_refresh_status(false);
                }
            }
            Message::DismissBanner => {
                self.banner = None;
            }
            Message::SelectQuickPresetId(id) => {
                if self.config.find_preset(&id).is_some() {
                    self.quick_preset_id = id;
                }
            }
            Message::ToggleQuickTransforms => {
                self.quick_transforms_open = !self.quick_transforms_open;
            }
            Message::ChangeQuickQuality(q) => {
                if let Some(p) = self
                    .config
                    .presets
                    .iter_mut()
                    .find(|p| p.id == self.quick_preset_id)
                {
                    p.quality_percent = q;
                    if q < 70 {
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
            }
            Message::ChangeQuickScale(pct) => {
                if let Some(p) = self
                    .config
                    .presets
                    .iter_mut()
                    .find(|p| p.id == self.quick_preset_id)
                {
                    p.scale_percent = pct;
                    p.max_height = None;
                    if pct < 100 {
                        p.max_width = None;
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
            }
            Message::PickFiles => {
                let title = lang
                    .pick("Selecionar arquivos para converter", "Select files to convert")
                    .to_string();
                let fallback = lang.pick("ARQ", "FILE").to_string();
                return Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title(&title)
                            .pick_files()
                            .await;
                        let Some(list) = picked else {
                            return Vec::new();
                        };
                        let paths: Vec<PathBuf> =
                            list.into_iter().map(|h| h.path().to_path_buf()).collect();
                        tokio::task::spawn_blocking(move || build_pending_files(paths, &fallback))
                            .await
                            .unwrap_or_default()
                    },
                    Message::FilesLoaded,
                );
            }
            Message::PickFolderConvert => {
                let title = lang
                    .pick("Selecionar pasta para converter", "Select folder to convert")
                    .to_string();
                let fallback = lang.pick("ARQ", "FILE").to_string();
                return Task::perform(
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
                            let mut out = Vec::new();
                            collect_paths_recursive(&folder, &mut out);
                            build_pending_files(out, &fallback)
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::FilesLoaded,
                );
            }
            Message::FilesLoaded(files) => {
                if files.is_empty() {
                    return Task::none();
                }
                if !self.is_busy {
                    self.jobs.clear();
                }
                let mut seen: HashSet<PathBuf> =
                    self.pending_files.iter().map(|f| f.path.clone()).collect();
                for f in files {
                    if seen.insert(f.path.clone()) {
                        self.pending_files.push(f);
                    }
                }
                self.refresh_pending_cache();
            }
            Message::RemovePendingFile(idx) => {
                if !self.is_busy && idx < self.pending_files.len() {
                    self.pending_files.remove(idx);
                    self.refresh_pending_cache();
                }
            }
            Message::EditSelectedQuickPreset => {
                if let Some(idx) = self
                    .config
                    .presets
                    .iter()
                    .position(|p| p.id == self.quick_preset_id)
                {
                    self.selected_preset_idx = idx;
                    self.sync_preset_inputs();
                    self.tab = DashTab::ConversionPresets;
                }
            }
            Message::ClearPendingFiles => {
                self.pending_files.clear();
                self.pending_total_bytes = 0;
                self.pending_compat = CachedBatchCompat::default();
                self.jobs.clear();
                self.quick_preset_id.clear();
                self.quick_transforms_open = false;
            }
            Message::StartDashboardConversion => {
                if !self
                    .pending_compat
                    .compatible_ids
                    .iter()
                    .any(|id| id == &self.quick_preset_id)
                {
                    self.banner = Some(
                        lang.pick(
                            "Selecione um formato compatível com todos os arquivos da fila.",
                            "Select a format compatible with all files in the queue.",
                        )
                        .into(),
                    );
                    return Task::none();
                }
                let files: Vec<PathBuf> = self.pending_files.iter().map(|f| f.path.clone()).collect();
                let preset = self.quick_preset_id.clone();
                self.launch_conversion(preset, files);
            }
            Message::CancelConversion => {
                self.cancel_flag.store(true, Ordering::Relaxed);
                self.banner = Some(
                    lang.pick("Cancelando conversão...", "Canceling conversion...")
                        .into(),
                );
            }
            Message::KeepOpen => {
                self.keep_open = true;
                self.auto_close_ticks = None;
            }
            Message::OpenOutputFolder(path) => {
                compactor_tab::open_in_file_manager(&path);
            }
            Message::SendToCompactor(path) => {
                self.tab = DashTab::Compactor;
                let app_hw = self.resolved_compactor_hw();
                let (task, banner) =
                    self.compactor
                        .update(CompactorMsg::PathDropped(path), None, app_hw, lang);
                if let Some(msg) = banner {
                    self.banner = Some(msg);
                }
                return task.map(Message::Compactor);
            }
            Message::CloseApp => {
                return iced::exit();
            }

            // === 3-Column Presets Editor ===
            Message::SelectPresetIndex(idx) => {
                if idx < self.config.presets.len() {
                    self.selected_preset_idx = idx;
                    self.sync_preset_inputs();
                }
            }
            Message::NewPreset => {
                let n = self.config.presets.len() + 1;
                let mut preset = Preset {
                    id: format!("custom-{n}"),
                    name: format!("Custom Preset {n}"),
                    folder_path: Vec::new(),
                    category: "Video".into(),
                    engine: EngineKind::Ffmpeg,
                    enabled: true,
                    input_extensions: vec!["mp4".into(), "mkv".into(), "mov".into(), "avi".into()],
                    output_extension: "mp4".into(),
                    output_format: OutputFormat::Mp4,
                    video_codec: xconversion_core::VideoCodec::H264,
                    audio_enabled: true,
                    audio_codec: xconversion_core::AudioCodec::Aac,
                    quality_percent: 75,
                    encoding_speed: EncodingSpeed::Medium,
                    scale_percent: 100,
                    rotation: Rotation::None,
                    allow_remux: false,
                    audio_bitrate_kbps: Some(192),
                    target_fps: None,
                    max_width: None,
                    max_height: None,
                    max_size_mb: None,
                    filename_template: "(p)(f)_custom".into(),
                    post_action: PostConversionAction::None,
                    output_suffix: None,
                    extra_pack: None,
                };
                preset.sync_from_output_format(OutputFormat::Mp4);
                self.config.presets.push(preset);
                self.selected_preset_idx = self.config.presets.len() - 1;
                self.sync_preset_inputs();
                self.presets_dirty = true;
            }
            Message::DuplicatePreset => {
                if let Some(curr) = self.config.presets.get(self.selected_preset_idx).cloned() {
                    let mut copy = curr;
                    let n = self.config.presets.len() + 1;
                    copy.id = format!("{}-copy-{n}", copy.id);
                    copy.name = format!("{} (Copy)", copy.name);
                    copy.extra_pack = None;
                    let insert_at = self.selected_preset_idx + 1;
                    self.config.presets.insert(insert_at, copy);
                    self.selected_preset_idx = insert_at;
                    self.sync_preset_inputs();
                    self.presets_dirty = true;
                }
            }
            Message::MovePresetUp => {
                if self.selected_preset_idx > 0
                    && self.selected_preset_idx < self.config.presets.len()
                {
                    self.config
                        .presets
                        .swap(self.selected_preset_idx, self.selected_preset_idx - 1);
                    self.selected_preset_idx -= 1;
                    self.sync_preset_inputs();
                    self.presets_dirty = true;
                }
            }
            Message::MovePresetDown => {
                if self.selected_preset_idx + 1 < self.config.presets.len() {
                    self.config
                        .presets
                        .swap(self.selected_preset_idx, self.selected_preset_idx + 1);
                    self.selected_preset_idx += 1;
                    self.sync_preset_inputs();
                    self.presets_dirty = true;
                }
            }
            Message::DeletePreset => {
                if self.config.presets.len() > 1
                    && self.selected_preset_idx < self.config.presets.len()
                {
                    self.config.presets.remove(self.selected_preset_idx);
                    if self.selected_preset_idx >= self.config.presets.len() {
                        self.selected_preset_idx = self.config.presets.len() - 1;
                    }
                    self.sync_preset_inputs();
                    if !self.pending_files.is_empty() {
                        self.refresh_pending_cache();
                    }
                    self.presets_dirty = true;
                }
            }
            Message::EditPresetName(val) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.name = val;
                    self.presets_dirty = true;
                }
            }
            Message::EditPresetFolder(val) => {
                if let Some(p) = self.selected_preset_mut() {
                    let trimmed = val.trim();
                    p.folder_path = if trimmed.is_empty() {
                        Vec::new()
                    } else {
                        trimmed
                            .split('/')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect()
                    };
                    self.presets_dirty = true;
                }
            }
            Message::TogglePresetEnabled(val) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.enabled = val;
                    self.presets_dirty = true;
                }
                if !self.pending_files.is_empty() {
                    self.refresh_pending_cache();
                }
            }
            Message::ChangeOutputFormat(fmt) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.sync_from_output_format(fmt);
                    self.presets_dirty = true;
                }
                if !self.pending_files.is_empty() {
                    self.refresh_pending_cache();
                }
            }
            Message::ChangeQuality(q) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.quality_percent = q;
                    if q < 70 {
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
            }
            Message::ChangeEncodingSpeed(speed) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.encoding_speed = speed;
                    self.presets_dirty = true;
                }
            }
            Message::ChangeScalePercent(pct) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.scale_percent = pct;
                    p.max_height = None;
                    if pct < 100 {
                        p.max_width = None;
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
            }
            Message::SetMaxHeight(h) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.max_height = h;
                    if h.is_some() {
                        p.scale_percent = 100;
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
            }
            Message::SetMaxSizePreset(limit) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.max_size_mb = limit;
                    if limit.is_some() {
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
                self.sync_preset_inputs();
            }
            Message::EditMaxSizeInput(raw) => {
                let normalized = raw.replace(',', ".");
                let trimmed = normalized.trim();
                self.max_size_input = raw;
                if let Some(p) = self.selected_preset_mut() {
                    if trimmed.is_empty() {
                        p.max_size_mb = None;
                    } else if let Ok(val) = trimmed.parse::<f32>() {
                        if val.is_finite() && val > 0.0 {
                            p.max_size_mb = Some(val.clamp(0.1, 50_000.0));
                            p.allow_remux = false;
                        }
                    }
                    self.presets_dirty = true;
                }
            }
            Message::SetRotation(rot) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.rotation = rot;
                    if rot != Rotation::None {
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
            }
            Message::TogglePresetRemux(val) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.allow_remux = val;
                    self.presets_dirty = true;
                }
            }
            Message::TogglePresetAudio(val) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.audio_enabled = val;
                    if !val {
                        p.allow_remux = false;
                    }
                    self.presets_dirty = true;
                }
            }
            Message::ChangeAudioBitrate(kbps) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.audio_bitrate_kbps = Some(kbps);
                    self.presets_dirty = true;
                }
            }
            Message::EditFilenameTemplate(tpl) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.filename_template = tpl;
                    p.output_suffix = None;
                    self.presets_dirty = true;
                }
            }
            Message::ChangePostAction(act) => {
                if let Some(p) = self.selected_preset_mut() {
                    p.post_action = act;
                    self.presets_dirty = true;
                }
            }
            Message::ToggleInputExtension(ext, checked) => {
                if let Some(p) = self.selected_preset_mut() {
                    if checked {
                        if !p.input_extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)) {
                            p.input_extensions.push(ext);
                        }
                    } else {
                        p.input_extensions.retain(|e| !e.eq_ignore_ascii_case(&ext));
                    }
                    self.presets_dirty = true;
                }
                if !self.pending_files.is_empty() {
                    self.refresh_pending_cache();
                }
            }
            Message::ToggleInputGroup(group_name, checked) => {
                let groups = all_known_input_groups();
                if let Some((_, exts)) = groups.into_iter().find(|(g, _)| *g == group_name) {
                    if let Some(p) = self.selected_preset_mut() {
                        for &ext in exts {
                            if checked {
                                if !p.input_extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                                    p.input_extensions.push(ext.to_string());
                                }
                            } else {
                                p.input_extensions.retain(|e| !e.eq_ignore_ascii_case(ext));
                            }
                        }
                        self.presets_dirty = true;
                    }
                    if !self.pending_files.is_empty() {
                        self.refresh_pending_cache();
                    }
                }
            }
            Message::ResetPresets => {
                self.config.reset_presets();
                self.selected_preset_idx = 0;
                self.sync_preset_inputs();
                self.refresh_pending_cache();
                self.presets_dirty = true;
                self.banner = Some(
                    lang.pick(
                        "Presets restaurados ao padrão (Vídeo + Áudio + Imagem). Clique em Salvar para aplicar no menu.",
                        "Presets reset to defaults (Video + Audio + Image). Click Save to apply to the context menu.",
                    )
                    .into(),
                );
            }
            Message::SavePresets => {
                if let Err(e) = self.config.save(&self.paths) {
                    self.banner = Some(match lang {
                        ResolvedLanguage::PtBr => format!("Erro ao salvar configuração: {e}"),
                        ResolvedLanguage::En => format!("Failed to save config: {e}"),
                    });
                    return Task::none();
                }
                self.presets_dirty = false;
                let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("xconversion"));
                match OsIntegration::install(&exe, &self.config) {
                    Ok(_) => {
                        self.integration_status = OsIntegration::status();
                        self.banner = Some(
                            lang.pick(
                                "Presets salvos e submenu do botão direito atualizado!",
                                "Presets saved and context menu updated!",
                            )
                            .into(),
                        );
                    }
                    Err(e) => {
                        self.banner = Some(match lang {
                            ResolvedLanguage::PtBr => {
                                format!("Presets salvos, mas falha ao atualizar menu: {e}")
                            }
                            ResolvedLanguage::En => {
                                format!("Presets saved, but failed to update menu: {e}")
                            }
                        });
                    }
                }
            }

            // === Application Tab ===
            Message::ChangeLanguage(new_lang) => {
                self.config.language = new_lang;
                let _ = self.config.save(&self.paths);
            }
            Message::TogglePreferGpu(val) => {
                self.config.prefer_gpu = val;
                let _ = self.config.save(&self.paths);
            }
            Message::ChangePreferredGpu(vendor) => {
                self.config.preferred_gpu_vendor = vendor;
                let _ = self.config.save(&self.paths);
            }
            Message::ToggleAutoClose(val) => {
                self.config.auto_close_on_success = val;
                let _ = self.config.save(&self.paths);
            }
            Message::ToggleOverwrite(val) => {
                self.config.overwrite_existing = val;
                let _ = self.config.save(&self.paths);
            }
            Message::DownloadOrUpdateEngine => {
                if self.is_busy {
                    return Task::none();
                }
                self.is_busy = true;
                self.banner = None;
                let paths = self.paths.clone();
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let mgr = EngineManager::new(paths.clone());
                    let tx_dl = tx.clone();
                    match mgr
                        .download_and_install_ffmpeg(move |prog| {
                            let _ = tx_dl.send(WorkerSignal::EngineDownload(prog));
                        })
                        .await
                    {
                        Ok(()) => {
                            let engine = mgr.status(true).await;
                            let gpu = if let Some(ref ff) = engine.ffmpeg_path {
                                let sig = engine.version_line.as_deref().unwrap_or("ffmpeg");
                                let c = GpuCapabilities::probe(ff, sig).await;
                                let _ = c.save_cache(&paths);
                                Some(c)
                            } else {
                                None
                            };
                            let extras = ExtrasManager::new(paths.clone()).status_all(&AppConfig::load_or_create(&paths).unwrap_or_default());
                            let _ = tx.send(WorkerSignal::StatusRefreshed {
                                engine,
                                gpu,
                                integration: OsIntegration::status(),
                                extras,
                            });
                            let _ = tx.send(WorkerSignal::InfoBanner(
                                "FFmpeg atualizado e GPU verificada com sucesso!".into(),
                            ));
                        }
                        Err(e) => {
                            let _ = tx.send(WorkerSignal::EngineError(format!(
                                "Erro ao baixar FFmpeg: {e}"
                            )));
                        }
                    }
                    let _ = tx.send(WorkerSignal::BatchFinished);
                });
            }
            Message::ReprobeGpu => {
                self.banner = Some("Testando encoders reais na GPU...".into());
                self.spawn_refresh_status(true);
            }
            Message::RemoveEngine => {
                let mgr = EngineManager::new(self.paths.clone());
                match mgr.remove_managed_ffmpeg() {
                    Ok(()) => {
                        self.banner = Some("Motor FFmpeg gerenciado removido.".into());
                        self.spawn_refresh_status(false);
                    }
                    Err(e) => {
                        self.banner = Some(format!("Erro ao remover motor: {e}"));
                    }
                }
            }
            Message::InstallMenu => {
                let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("xconversion"));
                match OsIntegration::install(&exe, &self.config) {
                    Ok(msg) => {
                        self.banner = Some(msg);
                        self.integration_status = OsIntegration::status();
                    }
                    Err(e) => {
                        self.banner = Some(format!("Falha ao registrar menu: {e}"));
                    }
                }
            }
            Message::UninstallMenu => match OsIntegration::uninstall(&self.config) {
                Ok(msg) => {
                    self.banner = Some(msg);
                    self.integration_status = OsIntegration::status();
                }
                Err(e) => {
                    self.banner = Some(format!("Falha ao remover menu: {e}"));
                }
            },
            Message::DismissExtrasNotice => {
                self.dismiss_extras_notice = true;
            }
            Message::InstallExtraPack(pack) => {
                if self.is_busy {
                    return Task::none();
                }
                self.is_busy = true;
                self.banner = None;
                let paths = self.paths.clone();
                let mut cfg = self.config.clone();
                let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("xconversion"));
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let mgr = ExtrasManager::new(paths);
                    let tx_dl = tx.clone();
                    match mgr
                        .install_pack(pack, &mut cfg, &exe, move |prog| {
                            let _ = tx_dl.send(WorkerSignal::EngineDownload(prog));
                        })
                        .await
                    {
                        Ok(msg) => {
                            let statuses = mgr.status_all(&cfg);
                            let _ = tx.send(WorkerSignal::ExtrasUpdated {
                                config: cfg,
                                statuses,
                                integration: OsIntegration::status(),
                                message: msg,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(WorkerSignal::EngineError(format!(
                                "Falha ao instalar extra: {e:#}"
                            )));
                        }
                    }
                    let _ = tx.send(WorkerSignal::BatchFinished);
                });
            }
            Message::RemoveExtraPack(pack) => {
                if self.is_busy {
                    return Task::none();
                }
                let mgr = ExtrasManager::new(self.paths.clone());
                let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("xconversion"));
                let mut cfg = self.config.clone();
                match mgr.remove_pack(pack, &mut cfg, &exe) {
                    Ok(msg) => {
                        self.config = cfg;
                        if self.selected_preset_idx >= self.config.presets.len() {
                            self.selected_preset_idx = self.config.presets.len().saturating_sub(1);
                        }
                        if !self.pending_files.is_empty() {
                            self.refresh_pending_cache();
                        }
                        self.extras_statuses = mgr.status_all(&self.config);
                        self.integration_status = OsIntegration::status();
                        self.banner = Some(msg);
                    }
                    Err(e) => {
                        self.banner = Some(format!("Falha ao remover pacote: {e:#}"));
                    }
                }
            }
        }
        Task::none()
    }

    fn apply_signal(&mut self, sig: WorkerSignal) {
        match sig {
            WorkerSignal::EngineDownload(prog) => {
                self.download_progress = Some(prog);
            }
            WorkerSignal::EngineReady { gpu } => {
                self.download_progress = None;
                self.gpu_caps = Some(gpu);
            }
            WorkerSignal::EngineError(err) => {
                self.download_progress = None;
                self.banner = Some(err);
            }
            WorkerSignal::Conversion(ev) => match ev {
                ConversionEvent::Queued {
                    job_id,
                    input,
                    output,
                    preset_name,
                } => {
                    self.jobs.push(JobCard {
                        id: job_id,
                        input,
                        output,
                        preset_name,
                        backend: None,
                        phase: JobPhase::Queued,
                        rev: 0,
                    });
                }
                ConversionEvent::Started {
                    job_id, backend, ..
                } => {
                    if let Some(j) = find_job_mut(&mut self.jobs, job_id) {
                        j.backend = Some(backend);
                        j.phase = JobPhase::Running(ProgressMetrics::default());
                        j.rev = j.rev.wrapping_add(1);
                    }
                }
                ConversionEvent::Progress { job_id, metrics } => {
                    if let Some(j) = find_job_mut(&mut self.jobs, job_id) {
                        j.phase = JobPhase::Running(metrics);
                        j.rev = j.rev.wrapping_add(1);
                    }
                }
                ConversionEvent::FallbackToCpu { job_id, reason } => {
                    self.banner = Some(format!(
                        "Job #{job_id}: GPU indisponivel ({reason}), alternando para CPU..."
                    ));
                }
                ConversionEvent::Completed { job_id, result } => {
                    let output_count = result.output_count();
                    if let Some(j) = find_job_mut(&mut self.jobs, job_id) {
                        j.output = result.output;
                        j.backend = Some(result.backend);
                        j.phase = JobPhase::Completed {
                            elapsed_secs: result.elapsed_secs,
                            input_size: result.input_size_bytes,
                            output_size: result.output_size_bytes,
                            output_count,
                        };
                        j.rev = j.rev.wrapping_add(1);
                    }
                }
                ConversionEvent::Failed { job_id, error } => {
                    if let Some(j) = find_job_mut(&mut self.jobs, job_id) {
                        j.phase = JobPhase::Failed(error);
                        j.rev = j.rev.wrapping_add(1);
                    }
                }
                ConversionEvent::Cancelled { job_id } => {
                    if let Some(j) = find_job_mut(&mut self.jobs, job_id) {
                        j.phase = JobPhase::Cancelled;
                        j.rev = j.rev.wrapping_add(1);
                    }
                }
            },
            WorkerSignal::BatchFinished => {
                self.is_busy = false;
                self.download_progress = None;
                if self.mode == AppMode::PopupConvert
                    && self.config.auto_close_on_success
                    && !self.keep_open
                    && !self.jobs.is_empty()
                    && self
                        .jobs
                        .iter()
                        .all(|j| matches!(j.phase, JobPhase::Completed { .. }))
                {
                    let ticks = (self.config.auto_close_delay_ms / 200).max(5) as u32;
                    self.auto_close_ticks = Some(ticks);
                }
            }
            WorkerSignal::StatusRefreshed {
                engine,
                gpu,
                integration,
                extras,
            } => {
                self.engine_status = Some(engine);
                self.gpu_caps = gpu;
                self.integration_status = integration;
                self.extras_statuses = extras;
            }
            WorkerSignal::ExtrasUpdated {
                config,
                statuses,
                integration,
                message,
            } => {
                self.config = config;
                if self.selected_preset_idx >= self.config.presets.len() {
                    self.selected_preset_idx = self.config.presets.len().saturating_sub(1);
                }
                if !self.pending_files.is_empty() {
                    self.refresh_pending_cache();
                }
                self.presets_dirty = false;
                self.extras_statuses = statuses;
                self.integration_status = integration;
                self.banner = Some(message);
            }
            WorkerSignal::InfoBanner(msg) => {
                self.banner = Some(msg);
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let content = match self.mode {
            AppMode::PopupConvert => self.view_popup(),
            AppMode::PopupCompact => self.view_popup_compact(),
            AppMode::Dashboard => self.view_dashboard(),
        };

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(16)
            .style(theme::root_container)
            .into()
    }

    fn view_popup(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let gpu_badge = self
            .gpu_caps
            .as_ref()
            .and_then(|g| g.gpu_name.clone())
            .unwrap_or_else(|| lang.pick("Motor Local", "Local Engine").into());

        let header = row![
            text("XCONVERSION").size(16).color(theme::TEXT_PRIMARY),
            Space::with_width(Length::Fill),
            container(text(gpu_badge).size(11).color(theme::TEXT_MUTED))
                .padding([3, 10])
                .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
        ]
        .align_y(Alignment::Center);

        let mut body = column![header, horizontal_rule(1)].spacing(12);

        if let Some(ref dl) = self.download_progress {
            body = body.push(self.view_download_card(dl));
        }

        if let Some(ref msg) = self.banner {
            body = body.push(
                container(text(msg).size(12).color(theme::ACCENT_WARN))
                    .padding(10)
                    .width(Length::Fill)
                    .style(theme::card_style),
            );
        }

        let mut list = column![].spacing(10);
        for job in &self.jobs {
            list = list.push(self.view_job_card(job));
        }
        body = body.push(theme::vscroll(list));

        let footer = if self.is_busy {
            row![
                text(lang.pick("Convertendo localmente...", "Converting locally..."))
                    .size(12)
                    .color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                button(text(lang.pick("Cancelar", "Cancel")).size(12))
                    .padding([6, 14])
                    .style(theme::danger_button)
                    .on_press(Message::CancelConversion),
            ]
            .align_y(Alignment::Center)
        } else {
            let mut r = row![].spacing(8).align_y(Alignment::Center);
            if let Some(ticks) = self.auto_close_ticks {
                let secs = (ticks as f32 * 0.2).ceil() as u32;
                let closing_txt = match lang {
                    ResolvedLanguage::PtBr => format!("Fechando em {secs}s..."),
                    ResolvedLanguage::En => format!("Closing in {secs}s..."),
                };
                r = r.push(text(closing_txt).size(12).color(theme::TEXT_MUTED));
                r = r.push(
                    button(text(lang.pick("Manter aberta", "Keep open")).size(12))
                        .padding([6, 12])
                        .style(theme::ghost_button)
                        .on_press(Message::KeepOpen),
                );
            }
            r = r.push(Space::with_width(Length::Fill));
            if let Some(first) = self.jobs.first() {
                r = r.push(
                    button(text(lang.pick("Abrir pasta", "Open folder")).size(12))
                        .padding([6, 12])
                        .style(theme::ghost_button)
                        .on_press(Message::OpenOutputFolder(first.output.clone())),
                );
            }
            r = r.push(
                button(text(lang.pick("Fechar", "Close")).size(12))
                    .padding([6, 16])
                    .style(theme::primary_button)
                    .on_press(Message::CloseApp),
            );
            r
        };

        body.push(footer).into()
    }

    fn view_popup_compact(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let header = row![
            text("XCONVERSION").size(16).color(theme::TEXT_PRIMARY),
            Space::with_width(Length::Fill),
            container(text("Compactor").size(11).color(theme::TEXT_MUTED))
                .padding([3, 10])
                .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
        ]
        .align_y(Alignment::Center);

        let mut body = column![header, horizontal_rule(1)].spacing(12);

        if let Some(ref msg) = self.banner {
            body = body.push(
                container(text(msg).size(12).color(theme::TEXT_PRIMARY))
                    .padding(10)
                    .width(Length::Fill)
                    .style(theme::card_style),
            );
        }

        body = body.push(self.compactor.view_popup_items(lang, Message::Compactor));

        let footer = if self.compactor.is_running {
            row![
                text(lang.pick("Compactando localmente...", "Compressing locally..."))
                    .size(12)
                    .color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                button(text(lang.pick("Cancelar", "Cancel")).size(12))
                    .padding([6, 14])
                    .style(theme::danger_button)
                    .on_press(Message::Compactor(CompactorMsg::Cancel)),
            ]
            .align_y(Alignment::Center)
        } else {
            let mut r = row![].spacing(8).align_y(Alignment::Center);
            if let Some(ticks) = self.auto_close_ticks {
                let secs = (ticks as f32 * 0.2).ceil() as u32;
                let closing_txt = match lang {
                    ResolvedLanguage::PtBr => format!("Fechando em {secs}s..."),
                    ResolvedLanguage::En => format!("Closing in {secs}s..."),
                };
                r = r.push(text(closing_txt).size(12).color(theme::TEXT_MUTED));
                r = r.push(
                    button(text(lang.pick("Manter aberta", "Keep open")).size(12))
                        .padding([6, 12])
                        .style(theme::ghost_button)
                        .on_press(Message::KeepOpen),
                );
            }
            r = r.push(Space::with_width(Length::Fill));
            if let Some(path) = self.compactor.first_output_path() {
                r = r.push(
                    button(text(lang.pick("Abrir pasta", "Open folder")).size(12))
                        .padding([6, 12])
                        .style(theme::ghost_button)
                        .on_press(Message::OpenOutputFolder(path)),
                );
            }
            r = r.push(
                button(text(lang.pick("Fechar", "Close")).size(12))
                    .padding([6, 16])
                    .style(theme::primary_button)
                    .on_press(Message::CloseApp),
            );
            r
        };

        body.push(footer).into()
    }

    fn view_dashboard(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let gpu_label = self
            .gpu_caps
            .as_ref()
            .map(|g| {
                g.gpu_name
                    .clone()
                    .unwrap_or_else(|| g.primary_vendor.label().to_string())
            })
            .unwrap_or_else(|| "0 MB Background".into());

        let header = row![
            column![
                text("XCONVERSION").size(18).color(theme::TEXT_PRIMARY),
                text(lang.pick(
                    "Conversor & Compactador Universal",
                    "Universal File Converter & Compressor"
                ))
                .size(11)
                .color(theme::TEXT_MUTED),
            ]
            .spacing(1),
            Space::with_width(Length::Fill),
            container(text(gpu_label).size(11).color(theme::TEXT_PRIMARY))
                .padding([4, 12])
                .style(theme::pill_style(theme::BORDER_STRONG, theme::TEXT_PRIMARY)),
        ]
        .align_y(Alignment::Center);

        let presets_tab_label = if self.presets_dirty {
            lang.pick("Presets de Conversão •", "Conversion Presets •")
        } else {
            lang.pick("Presets de Conversão", "Conversion Presets")
        };

        let tabs = row![
            button(text(presets_tab_label).size(12))
                .padding([6, 14])
                .style(theme::tab_button(self.tab == DashTab::ConversionPresets))
                .on_press(Message::SwitchTab(DashTab::ConversionPresets)),
            button(text(lang.pick("Converter", "Convert")).size(12))
                .padding([6, 14])
                .style(theme::tab_button(self.tab == DashTab::Converter))
                .on_press(Message::SwitchTab(DashTab::Converter)),
            button(text("Compactor").size(12))
                .padding([6, 14])
                .style(theme::tab_button(self.tab == DashTab::Compactor))
                .on_press(Message::SwitchTab(DashTab::Compactor)),
            button(text(lang.pick("Configurações", "Settings")).size(12))
                .padding([6, 14])
                .style(theme::tab_button(self.tab == DashTab::Settings))
                .on_press(Message::SwitchTab(DashTab::Settings)),
        ]
        .spacing(8);

        let mut root = column![header, tabs, horizontal_rule(1)].spacing(10);

        if let Some(ref dl) = self.download_progress {
            root = root.push(self.view_download_card(dl));
        }

        if let Some(ref msg) = self.banner {
            root = root.push(
                container(
                    row![
                        text(msg).size(12).color(theme::TEXT_PRIMARY),
                        Space::with_width(Length::Fill),
                        button(text("×").size(13))
                            .padding([1, 7])
                            .style(theme::ghost_button)
                            .on_press(Message::DismissBanner),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(theme::card_style),
            );
        }

        let page: Element<'_, Message> = match self.tab {
            DashTab::ConversionPresets => self.view_tab_presets_3col(),
            DashTab::Converter => self.view_tab_convert(),
            DashTab::Compactor => {
                let ffmpeg_ready = self.engine_status.as_ref().is_some_and(|e| e.installed);
                self.compactor
                    .view(ffmpeg_ready, self.resolved_compactor_hw(), lang, Message::Compactor)
            }
            DashTab::Settings => self.view_tab_settings(),
        };

        root.push(page).into()
    }

    /// Exact File Converter 3-column Settings layout in pure AMOLED Black & White:
    /// [ Left: Preset List ] | [ Center: Output Format + Quality/Scale/Rotate/Audio/Template ] | [ Right: Input Formats ]
    fn view_tab_presets_3col(&self) -> Element<'_, Message> {
        let lang = self.lang();
        // === LEFT COLUMN: Preset list + management buttons ===
        let mut list_col = column![].spacing(3);
        for (idx, p) in self.config.presets.iter().enumerate() {
            let selected = idx == self.selected_preset_idx;
            let prefix = if p.enabled { "" } else { "[OFF] " };
            let label = format!("{prefix}{}", p.display_sidebar_name());
            list_col = list_col.push(
                button(text(label).size(12))
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(theme::sidebar_item_button(selected, p.enabled))
                    .on_press(Message::SelectPresetIndex(idx)),
            );
        }

        let sidebar_actions = row![
            button(text(lang.pick("+ Novo", "+ New")).size(11))
                .padding([4, 8])
                .style(theme::ghost_button)
                .on_press(Message::NewPreset),
            button(text("Dup").size(11))
                .padding([4, 8])
                .style(theme::ghost_button)
                .on_press(Message::DuplicatePreset),
            button(text("↑").size(11))
                .padding([4, 7])
                .style(theme::ghost_button)
                .on_press(Message::MovePresetUp),
            button(text("↓").size(11))
                .padding([4, 7])
                .style(theme::ghost_button)
                .on_press(Message::MovePresetDown),
            button(text("Del").size(11))
                .padding([4, 8])
                .style(theme::danger_button)
                .on_press(Message::DeletePreset),
        ]
        .spacing(4);

        let left_col = container(
            column![
                theme::vscroll(list_col),
                horizontal_rule(1),
                sidebar_actions,
            ]
            .spacing(8),
        )
        .width(Length::Fixed(230.0))
        .height(Length::Fill)
        .padding(10)
        .style(theme::card_style);

        let Some(p) = self.config.presets.get(self.selected_preset_idx) else {
            return left_col.into();
        };

        // === CENTER COLUMN: Preset Editor ===
        let folder_str = p.folder_path.join(" / ");
        let name_row = row![
            column![
                text(lang.pick("Nome do Preset", "Preset Name"))
                    .size(11)
                    .color(theme::TEXT_MUTED),
                text_input("To Mp4", &p.name)
                    .size(13)
                    .padding(7)
                    .style(theme::amoled_text_input)
                    .on_input(Message::EditPresetName),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
            column![
                text(lang.pick("Subpasta do menu", "Submenu Folder"))
                    .size(11)
                    .color(theme::TEXT_MUTED),
                text_input(
                    lang.pick("Raiz (ex: Scale 75%)", "Root (e.g. Scale 75%)"),
                    &folder_str
                )
                .size(13)
                .padding(7)
                .style(theme::amoled_text_input)
                .on_input(Message::EditPresetFolder),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                text(lang.pick("Ativo", "Enabled"))
                    .size(11)
                    .color(theme::TEXT_MUTED),
                toggler(p.enabled).on_toggle(Message::TogglePresetEnabled),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        ]
        .spacing(10)
        .align_y(Alignment::End);

        let format_picker = row![
            text(lang.pick("Formato de saída", "Output format"))
                .size(12)
                .color(theme::TEXT_MUTED),
            Space::with_width(Length::Fixed(12.0)),
            pick_list(
                OutputFormat::ALL,
                Some(p.output_format),
                Message::ChangeOutputFormat
            )
            .text_size(13)
            .padding([6, 12])
            .style(theme::amoled_pick_list),
            Space::with_width(Length::Fill),
            container(
                text(category_label_localized(&p.category, lang).to_uppercase())
                    .size(10)
                    .color(theme::TEXT_MUTED)
            )
            .padding([3, 8])
            .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
        ]
        .align_y(Alignment::Center);

        let mut center_col = column![name_row, format_picker, horizontal_rule(1)].spacing(12);

        // Video or Image visual parameters
        if p.category == "Video" || p.category == "Image" {
            let mut visual_sec = column![].spacing(10);

            if p.output_format.supports_quality_slider() {
                let q = p.quality_percent;
                let hint = if p.category == "Video" {
                    format!("{q}%  (NVENC CQ {} / CRF {})", p.nvenc_cq(), p.cpu_crf())
                } else {
                    format!("{q}%")
                };
                visual_sec = visual_sec.push(
                    row![
                        text(lang.pick("Qualidade", "Quality"))
                            .size(12)
                            .color(theme::TEXT_MUTED)
                            .width(Length::Fixed(110.0)),
                        slider(10..=100, q, Message::ChangeQuality)
                            .step(1u8)
                            .style(theme::amoled_slider)
                            .width(Length::Fill),
                        text(hint).size(11).color(theme::TEXT_PRIMARY),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            }

            if p.category == "Video" {
                let speed_opts: Vec<LocalPick<EncodingSpeed>> = EncodingSpeed::ALL
                    .iter()
                    .map(|&s| LocalPick(s, s.label_localized(lang)))
                    .collect();
                let selected_speed = speed_opts
                    .iter()
                    .find(|o| o.0 == p.encoding_speed)
                    .copied();
                visual_sec = visual_sec.push(
                    row![
                        text(lang.pick("Velocidade", "Encoding speed"))
                            .size(12)
                            .color(theme::TEXT_MUTED)
                            .width(Length::Fixed(110.0)),
                        pick_list(speed_opts, selected_speed, |o| {
                            Message::ChangeEncodingSpeed(o.0)
                        })
                        .text_size(12)
                        .padding([5, 10])
                        .style(theme::amoled_pick_list),
                        Space::with_width(Length::Fill),
                        toggler(p.allow_remux)
                            .label("Smart Remux (H.264)")
                            .text_size(11)
                            .on_toggle(Message::TogglePresetRemux),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            }

            // Scale slider + quick Max Height buttons
            visual_sec = visual_sec.push(
                row![
                    text(lang.pick("Escala", "Scale"))
                        .size(12)
                        .color(theme::TEXT_MUTED)
                        .width(Length::Fixed(110.0)),
                    slider(10..=100, p.scale_percent, Message::ChangeScalePercent)
                        .step(5u16)
                        .style(theme::amoled_slider)
                        .width(Length::Fill),
                    text(p.resolution_label()).size(11).color(theme::TEXT_PRIMARY),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );

            visual_sec = visual_sec.push(
                row![
                    text(lang.pick("Altura máx.", "Max Height"))
                        .size(12)
                        .color(theme::TEXT_MUTED)
                        .width(Length::Fixed(110.0)),
                    button(text("Original").size(11))
                        .padding([4, 9])
                        .style(theme::segment_button(p.max_height.is_none()))
                        .on_press(Message::SetMaxHeight(None)),
                    button(text("1080p").size(11))
                        .padding([4, 9])
                        .style(theme::segment_button(p.max_height == Some(1080)))
                        .on_press(Message::SetMaxHeight(Some(1080))),
                    button(text("720p").size(11))
                        .padding([4, 9])
                        .style(theme::segment_button(p.max_height == Some(720)))
                        .on_press(Message::SetMaxHeight(Some(720))),
                    button(text("480p").size(11))
                        .padding([4, 9])
                        .style(theme::segment_button(p.max_height == Some(480)))
                        .on_press(Message::SetMaxHeight(Some(480))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );

            // Rotation segmented buttons
            let mut rot_row = row![text(lang.pick("Rotação", "Rotate"))
                .size(12)
                .color(theme::TEXT_MUTED)
                .width(Length::Fixed(110.0)),]
            .spacing(6)
            .align_y(Alignment::Center);
            for &rot in Rotation::ALL {
                rot_row = rot_row.push(
                    button(text(rot.label_localized(lang)).size(11))
                        .padding([4, 10])
                        .style(theme::segment_button(p.rotation == rot))
                        .on_press(Message::SetRotation(rot)),
                );
            }
            visual_sec = visual_sec.push(rot_row);

            if p.category == "Video" {
                let active_mb = p.max_size_mb;
                let is_limit = |target: Option<f32>| match (active_mb, target) {
                    (None, None) => true,
                    (Some(a), Some(b)) => (a - b).abs() < 0.05,
                    _ => false,
                };
                visual_sec = visual_sec.push(
                    row![
                        text(lang.pick("Tam. máx. (MB)", "Max Size (MB)"))
                            .size(12)
                            .color(theme::TEXT_MUTED)
                            .width(Length::Fixed(110.0)),
                        button(text(lang.pick("Sem limite", "No limit")).size(11))
                            .padding([4, 8])
                            .style(theme::segment_button(is_limit(None)))
                            .on_press(Message::SetMaxSizePreset(None)),
                        button(text("2 MB").size(11))
                            .padding([4, 8])
                            .style(theme::segment_button(is_limit(Some(2.0))))
                            .on_press(Message::SetMaxSizePreset(Some(2.0))),
                        button(text("5 MB").size(11))
                            .padding([4, 8])
                            .style(theme::segment_button(is_limit(Some(5.0))))
                            .on_press(Message::SetMaxSizePreset(Some(5.0))),
                        button(text("10 MB").size(11))
                            .padding([4, 8])
                            .style(theme::segment_button(is_limit(Some(10.0))))
                            .on_press(Message::SetMaxSizePreset(Some(10.0))),
                        text_input(
                            lang.pick("Ex: 2 ou 8.5", "e.g. 2 or 8.5"),
                            &self.max_size_input
                        )
                        .size(12)
                        .padding([4, 8])
                        .width(Length::Fixed(84.0))
                        .style(theme::amoled_text_input)
                        .on_input(Message::EditMaxSizeInput),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                );
            }

            center_col = center_col.push(
                container(visual_sec)
                    .padding(12)
                    .width(Length::Fill)
                    .style(theme::card_style),
            );
        }

        // Audio controls (for Video with audio OR Audio presets)
        if p.category == "Audio" || (p.category == "Video" && p.output_format != OutputFormat::Gif)
        {
            let mut audio_sec = column![].spacing(8);
            if p.category == "Video" {
                audio_sec = audio_sec.push(
                    checkbox(
                        lang.pick("Áudio habilitado", "Audio enabled"),
                        p.audio_enabled
                    )
                    .size(14)
                    .text_size(12)
                    .style(theme::amoled_checkbox)
                    .on_toggle(Message::TogglePresetAudio),
                );
            }
            if p.audio_enabled && p.output_format.has_lossy_audio_bitrate() {
                let kbps = p.audio_bitrate_kbps.unwrap_or(192);
                audio_sec = audio_sec.push(
                    row![
                        text(lang.pick("Qualidade de áudio", "Audio Quality"))
                            .size(12)
                            .color(theme::TEXT_MUTED)
                            .width(Length::Fixed(110.0)),
                        slider(64..=320, kbps, Message::ChangeAudioBitrate)
                            .step(16u32)
                            .style(theme::amoled_slider)
                            .width(Length::Fill),
                        text(format!("{kbps} kbit/s")).size(11).color(theme::TEXT_PRIMARY),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            } else if p.audio_enabled && p.category == "Audio" {
                audio_sec = audio_sec.push(
                    text(lang.pick("Lossless / PCM sem perda", "Lossless / PCM"))
                        .size(12)
                        .color(theme::TEXT_MUTED),
                );
            }
            center_col = center_col.push(
                container(audio_sec)
                    .padding(12)
                    .width(Length::Fill)
                    .style(theme::card_style),
            );
        }

        // File name template + live preview + Post-conversion action
        let sample_in = Path::new(r"C:\Media\Sample.mkv");
        let rendered = render_template_base(sample_in, p);
        let preview_out = format!("{}.{}", rendered.display(), p.output_extension);

        let post_opts: Vec<LocalPick<PostConversionAction>> = PostConversionAction::ALL
            .iter()
            .map(|&a| LocalPick(a, a.label_localized(lang)))
            .collect();
        let selected_post = post_opts.iter().find(|o| o.0 == p.post_action).copied();

        let template_sec = container(
            column![
                row![
                    text(lang.pick("Modelo do nome", "File name template"))
                        .size(12)
                        .color(theme::TEXT_MUTED)
                        .width(Length::Fixed(125.0)),
                    text_input("(p)(f)", &p.filename_template)
                        .size(12)
                        .padding(6)
                        .style(theme::amoled_text_input)
                        .on_input(Message::EditFilenameTemplate),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text(format!(
                    "{}: {}\n{}: {}",
                    lang.pick("Entrada", "Input"),
                    sample_in.display(),
                    lang.pick("Saída", "Output"),
                    preview_out
                ))
                .size(11)
                .color(theme::TEXT_MUTED),
                row![
                    text(lang.pick("Ação ao concluir", "Action on succeed"))
                        .size(12)
                        .color(theme::TEXT_MUTED)
                        .width(Length::Fixed(125.0)),
                    pick_list(post_opts, selected_post, |o| {
                        Message::ChangePostAction(o.0)
                    })
                    .text_size(12)
                    .padding([5, 10])
                    .style(theme::amoled_pick_list),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(8),
        )
        .padding(12)
        .width(Length::Fill)
        .style(theme::card_style);

        center_col = center_col.push(template_sec);

        let middle_pane = container(theme::vscroll(center_col))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([0, 6]);

        // === RIGHT COLUMN: Input Formats Checklist ===
        let mut inputs_col = column![
            text(lang.pick("Formatos de entrada", "Input formats"))
                .size(12)
                .color(theme::TEXT_PRIMARY),
            horizontal_rule(1),
        ]
        .spacing(6);

        for (group_name, exts) in all_known_input_groups() {
            let all_checked = exts.iter().all(|ext| p.matches_extension(ext));
            let g_name = group_name.to_string();
            inputs_col = inputs_col.push(
                checkbox(group_name, all_checked)
                    .size(14)
                    .text_size(12)
                    .style(theme::amoled_checkbox)
                    .on_toggle(move |v| Message::ToggleInputGroup(g_name.clone(), v)),
            );

            for &ext in exts {
                let checked = p.matches_extension(ext);
                let ext_str = ext.to_string();
                inputs_col = inputs_col.push(
                    row![
                        Space::with_width(Length::Fixed(14.0)),
                        checkbox(ext, checked)
                            .size(13)
                            .text_size(11)
                            .style(theme::amoled_checkbox)
                            .on_toggle(move |v| Message::ToggleInputExtension(ext_str.clone(), v)),
                    ]
                    .align_y(Alignment::Center),
                );
            }
            inputs_col = inputs_col.push(Space::with_height(Length::Fixed(4.0)));
        }

        let right_col = container(theme::vscroll(inputs_col))
            .width(Length::Fixed(205.0))
            .height(Length::Fill)
            .padding(10)
            .style(theme::card_style);

        // === BOTTOM ACTION BAR ===
        let dirty_text = if self.presets_dirty {
            lang.pick(
                "Alterações pendentes — clique em Salvar para aplicar no menu de contexto",
                "Unsaved changes — click Save to apply to the context menu",
            )
        } else {
            lang.pick(
                "Tudo salvo e sincronizado com o menu de contexto",
                "All saved and synced with the context menu",
            )
        };

        let bottom_bar = row![
            button(text(lang.pick("Restaurar Padrões", "Reset Defaults")).size(12))
                .padding([7, 14])
                .style(theme::ghost_button)
                .on_press(Message::ResetPresets),
            Space::with_width(Length::Fixed(10.0)),
            text(dirty_text)
                .size(11)
                .color(if self.presets_dirty {
                    theme::ACCENT_WARN
                } else {
                    theme::TEXT_MUTED
                }),
            Space::with_width(Length::Fill),
            button(text(lang.pick("Salvar", "Save")).size(13))
                .padding([7, 24])
                .style(theme::primary_button)
                .on_press(Message::SavePresets),
        ]
        .align_y(Alignment::Center);

        let mut wrapper = column![].spacing(8).height(Length::Fill);

        if self.config.installed_extras.is_empty() && !self.dismiss_extras_notice {
            let notice = container(
                row![
                    column![
                        text(lang.pick(
                            "Quer converter arquivos de texto, documentos, PDF, JSON/YAML ou ZIP/7Z?",
                            "Want to convert text, documents, PDF, JSON/YAML, or ZIP/7Z?"
                        ))
                        .size(12)
                        .color(theme::TEXT_PRIMARY),
                        text(lang.pick(
                            "Por padrão o XConversion mantém o menu limpo com Vídeo, Áudio e Imagem. Baixe codecs e pacotes extras sob demanda quando precisar.",
                            "By default XConversion keeps the menu clean with Video, Audio, and Image. Download extra codecs and packs on demand whenever you need."
                        ))
                        .size(11)
                        .color(theme::TEXT_MUTED),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(
                        text(lang.pick("Baixar Extras & Codecs", "Get Extras & Codecs")).size(11)
                    )
                    .padding([6, 12])
                    .style(theme::primary_button)
                    .on_press(Message::OpenExtrasSettings),
                    button(text(lang.pick("Dispensar", "Dismiss")).size(11))
                        .padding([6, 10])
                        .style(theme::ghost_button)
                        .on_press(Message::DismissExtrasNotice),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([10, 14])
            .width(Length::Fill)
            .style(theme::card_style);
            wrapper = wrapper.push(notice);
        }

        wrapper
            .push(
                row![left_col, middle_pane, right_col]
                    .spacing(10)
                    .height(Length::Fill),
            )
            .push(bottom_bar)
            .into()
    }

    fn view_tab_extras(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let intro = container(
            column![
                text(lang.pick(
                    "Pacotes Extras & Codecs Sob Demanda",
                    "Extra Packs & Codecs On Demand"
                ))
                .size(15)
                .color(theme::TEXT_PRIMARY),
                text(lang.pick(
                    "Por padrão, o XConversion trabalha apenas com Vídeo, Áudio e Imagem para manter seu menu de contexto limpo e instantâneo. Instale abaixo os pacotes adicionais que desejar: as dependências são baixadas automaticamente e os novos formatos aparecem na hora.",
                    "By default, XConversion ships with Video, Audio, and Image to keep your context menu fast and clean. Install any additional packs below: dependencies download automatically and new formats appear right away."
                ))
                .size(12)
                .color(theme::TEXT_MUTED),
            ]
            .spacing(4),
        )
        .padding(14)
        .width(Length::Fill)
        .style(theme::card_style);

        let mut list = column![intro].spacing(10);

        for st in &self.extras_statuses {
            let pill_color = if st.installed {
                theme::ACCENT_OK
            } else {
                theme::TEXT_MUTED
            };
            let pill_label = if st.installed {
                lang.pick("INSTALADO", "INSTALLED")
            } else {
                lang.pick("OPCIONAL", "OPTIONAL")
            };

            let action_btn = if st.installed {
                if self.is_busy {
                    button(text(lang.pick("Remover", "Remove")).size(12))
                        .padding([7, 16])
                        .style(theme::danger_button)
                } else {
                    button(text(lang.pick("Remover", "Remove")).size(12))
                        .padding([7, 16])
                        .style(theme::danger_button)
                        .on_press(Message::RemoveExtraPack(st.id))
                }
            } else if self.is_busy {
                button(text(lang.pick("Aguarde...", "Please wait...")).size(12))
                    .padding([7, 16])
                    .style(theme::primary_button)
            } else {
                button(text(lang.pick("Baixar e Ativar", "Download & Enable")).size(12))
                    .padding([7, 16])
                    .style(theme::primary_button)
                    .on_press(Message::InstallExtraPack(st.id))
            };

            let meta_line = match lang {
                ResolvedLanguage::PtBr => format!(
                    "Formatos: {}  •  Dependência: {}",
                    st.id.formats_summary_localized(lang),
                    st.id.dependency_label_localized(lang)
                ),
                ResolvedLanguage::En => format!(
                    "Formats: {}  •  Dependency: {}",
                    st.id.formats_summary_localized(lang),
                    st.id.dependency_label_localized(lang)
                ),
            };

            let card = container(
                row![
                    column![
                        row![
                            text(st.id.title_localized(lang))
                                .size(14)
                                .color(theme::TEXT_PRIMARY),
                            container(text(pill_label).size(10).color(pill_color))
                                .padding([2, 8])
                                .style(theme::pill_style(pill_color, pill_color)),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        text(st.id.subtitle_localized(lang))
                            .size(12)
                            .color(theme::TEXT_MUTED),
                        text(meta_line).size(11).color(theme::TEXT_PRIMARY),
                        text(&st.detail).size(11).color(theme::TEXT_MUTED),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    action_btn,
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(14)
            .width(Length::Fill)
            .style(theme::card_style);

            list = list.push(card);
        }

        theme::vscroll(list).into()
    }

    fn view_tab_convert(&self) -> Element<'_, Message> {
        let lang = self.lang();

        // Case A: Empty state — show prominent file picker hero, NO format options yet
        if self.pending_files.is_empty() && self.jobs.is_empty() {
            return container(
                column![
                    text(lang.pick(
                        "Selecione ou arraste arquivos para converter",
                        "Select or drag files to convert"
                    ))
                    .size(18)
                    .color(theme::TEXT_PRIMARY),
                    text(lang.pick(
                        "Converta um ou vários arquivos em lote (vídeos, áudios, imagens, PDFs, dados e arquivos compactados).",
                        "Convert one or multiple files in batch (videos, audio, images, PDFs, data, and archives)."
                    ))
                    .size(13)
                    .color(theme::TEXT_MUTED),
                    Space::with_height(Length::Fixed(8.0)),
                    row![
                        button(
                            text(lang.pick("+ Selecionar arquivos", "+ Select files")).size(13)
                        )
                        .padding([10, 22])
                        .style(theme::primary_button)
                        .on_press(Message::PickFiles),
                        button(text(lang.pick("+ Selecionar pasta", "+ Select folder")).size(13))
                            .padding([10, 18])
                            .style(theme::ghost_button)
                            .on_press(Message::PickFolderConvert),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                    Space::with_height(Length::Fixed(6.0)),
                    text(lang.pick(
                        "Os formatos de saída compatíveis aparecem automaticamente após escolher os arquivos.",
                        "Compatible output formats appear automatically after choosing files."
                    ))
                    .size(11)
                    .color(theme::TEXT_MUTED),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(32)
            .style(theme::card_style)
            .into();
        }

        // Case B: Active state — 2-column layout (Left: queue/jobs | Right: dynamic compatible formats)
        let compat = &self.pending_compat;
        let selected_preset = compat
            .compatible_ids
            .iter()
            .any(|id| id == &self.quick_preset_id)
            .then(|| self.config.find_preset(&self.quick_preset_id))
            .flatten();

        // === LEFT COLUMN: Queue / Jobs ===
        let clear_btn = if !self.is_busy {
            button(text(lang.pick("Limpar", "Clear")).size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(Message::ClearPendingFiles)
        } else {
            button(text(lang.pick("Limpar", "Clear")).size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
        };

        let left_top = row![
            button(text(lang.pick("+ Arquivos", "+ Files")).size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(Message::PickFiles),
            button(text(lang.pick("+ Pasta", "+ Folder")).size(12))
                .padding([6, 12])
                .style(theme::ghost_button)
                .on_press(Message::PickFolderConvert),
            Space::with_width(Length::Fill),
            clear_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let total_bytes = self.pending_total_bytes;

        let mut ext_pills = row![].spacing(4).align_y(Alignment::Center);
        for ext in compat.input_extensions.iter().take(4) {
            ext_pills = ext_pills.push(
                container(text(ext.to_ascii_uppercase()).size(9).color(theme::TEXT_MUTED))
                    .padding([2, 6])
                    .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
            );
        }

        let count_label = match lang {
            ResolvedLanguage::PtBr => format!("{} arquivo(s)", self.pending_files.len()),
            ResolvedLanguage::En => format!("{} file(s)", self.pending_files.len()),
        };

        let queue_header = row![
            text(count_label).size(13).color(theme::TEXT_PRIMARY),
            ext_pills,
            Space::with_width(Length::Fill),
            text(format_bytes(total_bytes))
                .size(11)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let list_area: Element<'_, Message> = if self.jobs.is_empty() {
            let mut files_col = column![].spacing(6);
            let is_busy = self.is_busy;
            for (idx, f) in self.pending_files.iter().enumerate() {
                let key = (idx, f.path.clone(), is_busy);
                files_col = files_col.push(lazy(key, move |_| {
                    let mut item_row = row![
                        container(text(f.ext_badge.clone()).size(10).color(theme::TEXT_MUTED))
                            .padding([2, 6])
                            .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
                        text(f.name.clone()).size(13).color(theme::TEXT_PRIMARY),
                        Space::with_width(Length::Fill),
                        text(f.size_label.clone()).size(11).color(theme::TEXT_MUTED),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center);

                    if !is_busy {
                        item_row = item_row.push(
                            button(text("×").size(12))
                                .padding([1, 6])
                                .style(theme::ghost_button)
                                .on_press(Message::RemovePendingFile(idx)),
                        );
                    }

                    container(item_row)
                        .padding([8, 12])
                        .width(Length::Fill)
                        .style(theme::card_style)
                }));
            }
            theme::vscroll(files_col).into()
        } else {
            let mut list = column![].spacing(8);
            let show_send = self.mode == AppMode::Dashboard;
            for job in &self.jobs {
                let key = (job.id, job.rev, lang, show_send);
                list = list.push(lazy(key, move |_| view_job_card_owned(job, lang, show_send)));
            }
            theme::vscroll(list).into()
        };

        let mut left_footer = column![].spacing(8);
        if !self.jobs.is_empty() && !self.is_busy {
            let (mut ok_count, mut in_total, mut out_total) = (0usize, 0u64, 0u64);
            for job in &self.jobs {
                if let JobPhase::Completed {
                    input_size,
                    output_size,
                    ..
                } = job.phase
                {
                    ok_count += 1;
                    in_total += input_size;
                    out_total += output_size;
                }
            }
            if ok_count > 0 {
                let done_txt = match lang {
                    ResolvedLanguage::PtBr => format!("{ok_count} concluído(s)"),
                    ResolvedLanguage::En => format!("{ok_count} completed"),
                };
                left_footer = left_footer.push(
                    container(
                        row![
                            text(done_txt).size(12).color(theme::ACCENT_OK),
                            Space::with_width(Length::Fill),
                            text(format!(
                                "{} → {}",
                                format_bytes(in_total),
                                format_bytes(out_total)
                            ))
                            .size(11)
                            .color(theme::TEXT_MUTED),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .padding([7, 12])
                    .width(Length::Fill)
                    .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_PRIMARY)),
                );
            }
        }

        let action_btn = if self.is_busy {
            button(text(lang.pick("Cancelar", "Cancel")).size(13))
                .padding([9, 18])
                .width(Length::Fill)
                .style(theme::danger_button)
                .on_press(Message::CancelConversion)
        } else {
            let cta_text = format!(
                "{} ({})",
                lang.pick("Converter", "Convert"),
                self.pending_files.len()
            );
            let mut btn = button(text(cta_text).size(13))
                .padding([9, 18])
                .width(Length::Fill)
                .style(theme::primary_button);
            if !self.pending_files.is_empty() && selected_preset.is_some() {
                btn = btn.on_press(Message::StartDashboardConversion);
            }
            btn
        };
        left_footer = left_footer.push(action_btn);

        let left_col = container(
            column![
                left_top,
                horizontal_rule(1),
                queue_header,
                list_area,
                horizontal_rule(1),
                left_footer
            ]
            .spacing(10),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(theme::card_style);

        // === RIGHT COLUMN: Dynamic Compatible Output Format Panel ===
        let avail_label = match lang {
            ResolvedLanguage::PtBr => format!("{} disponíveis", compat.compatible_ids.len()),
            ResolvedLanguage::En => format!("{} available", compat.compatible_ids.len()),
        };
        let right_header = row![
            text(lang.pick("Formato de saída", "Output format"))
                .size(14)
                .color(theme::TEXT_PRIMARY),
            Space::with_width(Length::Fill),
            container(text(avail_label).size(10).color(theme::TEXT_MUTED))
                .padding([3, 9])
                .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
        ]
        .align_y(Alignment::Center);

        let mut right_body = column![].spacing(12);

        if compat.compatible_ids.is_empty() {
            if compat.mixed_incompatible {
                let exts_list = compat
                    .input_extensions
                    .iter()
                    .map(|e| format!(".{}", e.to_ascii_uppercase()))
                    .collect::<Vec<_>>()
                    .join(", ");
                let desc = match lang {
                    ResolvedLanguage::PtBr => format!(
                        "Os arquivos selecionados ({exts_list}) pertencem a categorias diferentes e não possuem um formato de saída em comum. Remova os arquivos incompatíveis para continuar."
                    ),
                    ResolvedLanguage::En => format!(
                        "The selected files ({exts_list}) belong to different categories and share no common output format. Remove mismatched files to continue."
                    ),
                };
                right_body = right_body.push(
                    container(
                        column![
                            text(lang.pick(
                                "Formatos incompatíveis no lote",
                                "Incompatible formats in batch"
                            ))
                            .size(13)
                            .color(theme::ACCENT_WARN),
                            text(desc).size(12).color(theme::TEXT_MUTED),
                        ]
                        .spacing(6),
                    )
                    .padding(12)
                    .width(Length::Fill)
                    .style(theme::subcard_style(false)),
                );
            } else {
                let exts_list = compat
                    .unsupported_extensions
                    .iter()
                    .filter(|e| !e.is_empty())
                    .map(|e| format!(".{}", e.to_ascii_uppercase()))
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut warn_col = column![
                    text(lang.pick(
                        "Nenhum formato compatível ativo",
                        "No compatible format enabled"
                    ))
                    .size(13)
                    .color(theme::ACCENT_WARN),
                    text(if exts_list.is_empty() {
                        lang.pick(
                            "Um ou mais arquivos não possuem extensão reconhecida.",
                            "One or more files do not have a recognized extension.",
                        )
                        .to_string()
                    } else {
                        match lang {
                            ResolvedLanguage::PtBr => format!(
                                "Nenhum preset ativo aceita arquivos {exts_list}."
                            ),
                            ResolvedLanguage::En => format!(
                                "No enabled preset accepts {exts_list} files."
                            ),
                        }
                    })
                    .size(12)
                    .color(theme::TEXT_MUTED),
                ]
                .spacing(6);

                if !compat.suggested_extra_packs.is_empty() {
                    let pack_names = compat
                        .suggested_extra_packs
                        .iter()
                        .map(|id| id.title_localized(lang))
                        .collect::<Vec<_>>()
                        .join(", ");
                    warn_col = warn_col.push(
                        text(match lang {
                            ResolvedLanguage::PtBr => {
                                format!("Pacotes extras sugeridos: {pack_names}")
                            }
                            ResolvedLanguage::En => {
                                format!("Suggested extra packs: {pack_names}")
                            }
                        })
                        .size(11)
                        .color(theme::TEXT_PRIMARY),
                    );
                    warn_col = warn_col.push(
                        button(
                            text(lang.pick(
                                "Abrir Extras & Codecs",
                                "Open Extras & Codecs"
                            ))
                            .size(12),
                        )
                        .padding([7, 14])
                        .style(theme::primary_button)
                        .on_press(Message::OpenExtrasSettings),
                    );
                }

                right_body = right_body.push(
                    container(warn_col)
                        .padding(12)
                        .width(Length::Fill)
                        .style(theme::subcard_style(false)),
                );
            }
        } else {
            // Group primary compatible presets by category
            let cat_order = ["Image", "Video", "Audio", "Document", "Data", "Archive"];
            let distinct_cats = cat_order
                .iter()
                .filter(|c| compat.primary.iter().any(|(_, _, cat)| cat == **c))
                .count();
            let has_any_cat_header = distinct_cats > 1;

            for cat in cat_order {
                let items: Vec<&(String, String, String)> = compat
                    .primary
                    .iter()
                    .filter(|(_, _, c)| c == cat)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                if has_any_cat_header {
                    right_body = right_body.push(
                        text(category_label_localized(cat, lang))
                            .size(11)
                            .color(theme::TEXT_MUTED),
                    );
                }
                let mut grid = column![].spacing(6);
                for chunk in items.chunks(3) {
                    let mut r = row![].spacing(6);
                    for (id, short, _) in chunk {
                        let active = *id == self.quick_preset_id;
                        let pid = id.clone();
                        r = r.push(
                            button(
                                container(text(short).size(11))
                                    .width(Length::Fill)
                                    .center_x(Length::Fill),
                            )
                            .padding([8, 6])
                            .width(Length::Fill)
                            .style(theme::segment_button(active))
                            .on_press(Message::SelectQuickPresetId(pid)),
                        );
                    }
                    for _ in chunk.len()..3 {
                        r = r.push(Space::with_width(Length::Fill));
                    }
                    grid = grid.push(r);
                }
                right_body = right_body.push(grid);
            }

            // Collapsible transforms (Scale / Rotate / Low quality subfolders)
            if !compat.transforms.is_empty() {
                let chevron = if self.quick_transforms_open {
                    "-"
                } else {
                    "+"
                };
                right_body = right_body.push(
                    button(
                        row![
                            text(lang.pick(
                                "Mais opções (escala, rotação, qualidade)",
                                "More options (scale, rotate, quality)"
                            ))
                            .size(12)
                            .color(theme::TEXT_PRIMARY),
                            Space::with_width(Length::Fill),
                            text(chevron).size(12).color(theme::TEXT_MUTED),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 12])
                    .width(Length::Fill)
                    .style(theme::accordion_button)
                    .on_press(Message::ToggleQuickTransforms),
                );

                if self.quick_transforms_open {
                    let mut tcol = column![].spacing(4);
                    for (id, label) in &compat.transforms {
                        let active = *id == self.quick_preset_id;
                        let pid = id.clone();
                        tcol = tcol.push(
                            button(text(label).size(11))
                                .padding([6, 10])
                                .width(Length::Fill)
                                .style(theme::segment_button(active))
                                .on_press(Message::SelectQuickPresetId(pid)),
                        );
                    }
                    right_body = right_body.push(tcol);
                }
            }

            // Selected preset quick sliders & edit button
            if let Some(p) = selected_preset {
                right_body = right_body.push(horizontal_rule(1));
                let mut opts = column![row![
                    text(p.display_sidebar_name())
                        .size(12)
                        .color(theme::TEXT_PRIMARY),
                    Space::with_width(Length::Fill),
                    container(
                        text(p.output_extension.to_ascii_uppercase())
                            .size(10)
                            .color(theme::TEXT_MUTED)
                    )
                    .padding([2, 7])
                    .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
                ]
                .align_y(Alignment::Center)]
                .spacing(8);

                if p.category == "Video" || p.category == "Image" {
                    if p.output_format.supports_quality_slider() {
                        opts = opts.push(
                            column![
                                row![
                                    text(lang.pick("Qualidade", "Quality"))
                                        .size(11)
                                        .color(theme::TEXT_MUTED),
                                    Space::with_width(Length::Fill),
                                    text(format!("{}%", p.quality_percent))
                                        .size(11)
                                        .color(theme::TEXT_PRIMARY),
                                ],
                                slider(10..=100, p.quality_percent, Message::ChangeQuickQuality)
                                    .step(1u8)
                                    .style(theme::amoled_slider),
                            ]
                            .spacing(4),
                        );
                    }
                    opts = opts.push(
                        column![
                            row![
                                text(lang.pick("Escala", "Scale"))
                                    .size(11)
                                    .color(theme::TEXT_MUTED),
                                Space::with_width(Length::Fill),
                                text(format!("{}%", p.scale_percent))
                                    .size(11)
                                    .color(theme::TEXT_PRIMARY),
                            ],
                            slider(10..=100, p.scale_percent, Message::ChangeQuickScale)
                                .step(5u16)
                                .style(theme::amoled_slider),
                        ]
                        .spacing(4),
                    );
                }

                opts = opts.push(
                    button(
                        text(lang.pick("Editar preset completo", "Edit full preset")).size(11),
                    )
                    .padding([6, 12])
                    .width(Length::Fill)
                    .style(theme::ghost_button)
                    .on_press(Message::EditSelectedQuickPreset),
                );
                right_body = right_body.push(opts);
            }
        }

        let right_col = container(
            column![
                right_header,
                horizontal_rule(1),
                theme::vscroll(right_body),
            ]
            .spacing(10),
        )
        .width(Length::Fixed(390.0))
        .height(Length::Fill)
        .padding(12)
        .style(theme::card_style);

        row![left_col, right_col]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_tab_settings(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let installed_count = self.config.installed_extras.len();
        let total_count = ExtraPackId::ALL.len();
        let extras_label = format!("Extras & Codecs ({installed_count}/{total_count})");

        let subnav = row![
            button(text(lang.pick("Geral", "General")).size(12))
                .padding([6, 16])
                .style(theme::segment_button(
                    self.settings_section == SettingsSection::General
                ))
                .on_press(Message::SelectSettingsSection(SettingsSection::General)),
            button(text(extras_label).size(12))
                .padding([6, 16])
                .style(theme::segment_button(
                    self.settings_section == SettingsSection::Extras
                ))
                .on_press(Message::SelectSettingsSection(SettingsSection::Extras)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let body: Element<'_, Message> = match self.settings_section {
            SettingsSection::General => self.view_settings_general(),
            SettingsSection::Extras => self.view_tab_extras(),
        };

        column![subnav, horizontal_rule(1), body]
            .spacing(10)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_settings_general(&self) -> Element<'_, Message> {
        let lang = self.lang();

        // === Language Selector Card ===
        let mut lang_btns = row![].spacing(8).align_y(Alignment::Center);
        for &opt in AppLanguage::ALL {
            let active = self.config.language == opt;
            lang_btns = lang_btns.push(
                button(text(opt.label(lang)).size(12))
                    .padding([7, 16])
                    .style(theme::segment_button(active))
                    .on_press(Message::ChangeLanguage(opt)),
            );
        }

        let lang_card = container(
            column![
                row![
                    text(lang.pick("Idioma", "Language")).size(15),
                    Space::with_width(Length::Fill),
                    container(text(lang.display_name()).size(10).color(theme::TEXT_MUTED))
                        .padding([3, 10])
                        .style(theme::pill_style(theme::BORDER_SUBTLE, theme::TEXT_MUTED)),
                ]
                .align_y(Alignment::Center),
                text(lang.pick(
                    "Escolha o idioma da interface. No modo Sistema, acompanha o idioma do sistema operacional.",
                    "Choose the interface language. System mode follows your operating system language."
                ))
                .size(12)
                .color(theme::TEXT_MUTED),
                lang_btns,
            ]
            .spacing(10),
        )
        .padding(14)
        .width(Length::Fill)
        .style(theme::card_style);

        let ff_text = match &self.engine_status {
            Some(st) if st.installed => match lang {
                ResolvedLanguage::PtBr => format!(
                    "Instalado ({})\n{}",
                    if st.managed {
                        "Gerenciado sob demanda"
                    } else {
                        "PATH do sistema"
                    },
                    st.version_line.as_deref().unwrap_or("ffmpeg")
                ),
                ResolvedLanguage::En => format!(
                    "Installed ({})\n{}",
                    if st.managed {
                        "Managed on demand"
                    } else {
                        "System PATH"
                    },
                    st.version_line.as_deref().unwrap_or("ffmpeg")
                ),
            },
            Some(_) => lang
                .pick(
                    "Não instalado ainda — imagens rodam nativas em Rust; vídeo e áudio baixam o FFmpeg automaticamente na primeira vez.",
                    "Not installed yet — images run natively in Rust; video and audio download FFmpeg automatically on first use.",
                )
                .into(),
            None => lang.pick("Verificando...", "Checking...").into(),
        };

        let gpu_text = match &self.gpu_caps {
            Some(g) => {
                let gpus_list = if g.detected_gpus.is_empty() {
                    g.gpu_name
                        .clone()
                        .unwrap_or_else(|| lang.pick("Detecção genérica", "Generic detection").into())
                } else {
                    g.detected_gpus
                        .iter()
                        .map(|d| match &d.driver_version {
                            Some(drv) => format!("{} (Driver {})", d.name, drv),
                            None => d.name.clone(),
                        })
                        .collect::<Vec<_>>()
                        .join("  |  ")
                };
                let encs: Vec<String> = g
                    .encoders
                    .iter()
                    .map(|e| format!("{} [{}]", e.ffmpeg_name, e.badge))
                    .collect();
                match lang {
                    ResolvedLanguage::PtBr => format!(
                        "GPUs detectadas: {}\nEncoders HW verificados: {}",
                        gpus_list,
                        if encs.is_empty() {
                            "Apenas CPU".into()
                        } else {
                            encs.join(", ")
                        }
                    ),
                    ResolvedLanguage::En => format!(
                        "Detected GPUs: {}\nVerified HW encoders: {}",
                        gpus_list,
                        if encs.is_empty() {
                            "CPU only".into()
                        } else {
                            encs.join(", ")
                        }
                    ),
                }
            }
            None => lang
                .pick(
                    "Instale ou baixe o motor FFmpeg para detectar encoders de GPU.",
                    "Install or download FFmpeg to detect GPU encoders.",
                )
                .into(),
        };

        let status_color = if self.integration_status.installed {
            theme::ACCENT_OK
        } else {
            theme::TEXT_MUTED
        };

        let menu_card = container(
            column![
                row![
                    text(lang.pick("Menu de Contexto", "Context Menu")).size(15),
                    Space::with_width(Length::Fill),
                    container(
                        text(if self.integration_status.installed {
                            lang.pick("ATIVO", "ACTIVE")
                        } else {
                            lang.pick("INATIVO", "INACTIVE")
                        })
                        .size(11)
                    )
                    .padding([3, 10])
                    .style(theme::pill_style(status_color, status_color)),
                ]
                .align_y(Alignment::Center),
                text(&self.integration_status.details)
                    .size(12)
                    .color(theme::TEXT_MUTED),
                row![
                    button(text(lang.pick("Atualizar Menu", "Update Menu")).size(12))
                        .padding([8, 16])
                        .style(theme::primary_button)
                        .on_press(Message::InstallMenu),
                    button(text(lang.pick("Remover", "Remove")).size(12))
                        .padding([8, 16])
                        .style(theme::danger_button)
                        .on_press(Message::UninstallMenu),
                ]
                .spacing(10),
            ]
            .spacing(10),
        )
        .padding(14)
        .width(Length::Fill)
        .style(theme::card_style);

        let engine_card = container(
            column![
                text(lang.pick("Motores", "Engines")).size(15),
                text(ff_text).size(12).color(theme::TEXT_MUTED),
                row![
                    button(
                        text(lang.pick("Baixar / Atualizar FFmpeg", "Download / Update FFmpeg"))
                            .size(12)
                    )
                    .padding([7, 14])
                    .style(theme::primary_button)
                    .on_press(Message::DownloadOrUpdateEngine),
                    button(text(lang.pick("Re-testar GPU", "Re-test GPU")).size(12))
                        .padding([7, 14])
                        .style(theme::ghost_button)
                        .on_press(Message::ReprobeGpu),
                    button(text(lang.pick("Remover Motor", "Remove Engine")).size(12))
                        .padding([7, 14])
                        .style(theme::danger_button)
                        .on_press(Message::RemoveEngine),
                ]
                .spacing(8),
            ]
            .spacing(10),
        )
        .padding(14)
        .width(Length::Fill)
        .style(theme::card_style);

        let gpu_opts: Vec<LocalPick<PreferredGpuVendor>> = PreferredGpuVendor::ALL
            .iter()
            .map(|&v| LocalPick(v, v.label_localized(lang)))
            .collect();
        let selected_gpu = gpu_opts
            .iter()
            .find(|o| o.0 == self.config.preferred_gpu_vendor)
            .copied();

        let gpu_card = container(
            column![
                text(lang.pick("Hardware & Comportamento", "Hardware & Behavior")).size(15),
                text(gpu_text).size(12).color(theme::TEXT_MUTED),
                toggler(self.config.prefer_gpu)
                    .label(lang.pick(
                        "Aceleração por GPU com fallback automático para CPU",
                        "GPU acceleration with automatic CPU fallback"
                    ))
                    .text_size(12)
                    .on_toggle(Message::TogglePreferGpu),
                row![
                    text(lang.pick("GPU preferida:", "Preferred GPU:"))
                        .size(12)
                        .color(theme::TEXT_MUTED),
                    pick_list(gpu_opts, selected_gpu, |o| Message::ChangePreferredGpu(o.0))
                        .text_size(12)
                        .padding([5, 10])
                        .style(theme::amoled_pick_list),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                toggler(self.config.auto_close_on_success)
                    .label(lang.pick(
                        "Fechar janela popup ao concluir",
                        "Close popup window when done"
                    ))
                    .text_size(12)
                    .on_toggle(Message::ToggleAutoClose),
                toggler(self.config.overwrite_existing)
                    .label(lang.pick(
                        "Sobrescrever arquivos existentes",
                        "Overwrite existing files"
                    ))
                    .text_size(12)
                    .on_toggle(Message::ToggleOverwrite),
            ]
            .spacing(10),
        )
        .padding(14)
        .width(Length::Fill)
        .style(theme::card_style);

        theme::vscroll(column![lang_card, menu_card, engine_card, gpu_card].spacing(12)).into()
    }

    fn view_download_card<'a>(&self, dl: &'a DownloadProgress) -> Element<'a, Message> {
        let lang = self.lang();
        let pct = dl.fraction() * 100.0;
        let sub = match dl.total_bytes {
            Some(total) => format!(
                "{:.1}% • {} / {} • {}/s",
                pct,
                format_bytes(dl.downloaded_bytes),
                format_bytes(total),
                format_bytes(dl.speed_bps)
            ),
            None => lang.pick("Preparando...", "Preparing...").into(),
        };

        container(
            column![
                row![
                    text(&dl.stage).size(13).color(theme::TEXT_PRIMARY),
                    Space::with_width(Length::Fill),
                    text(sub).size(11).color(theme::TEXT_MUTED),
                ]
                .align_y(Alignment::Center),
                progress_bar(0.0..=100.0, pct)
                    .height(5)
                    .style(theme::white_progress),
            ]
            .spacing(8),
        )
        .padding(12)
        .width(Length::Fill)
        .style(theme::card_style)
        .into()
    }

    fn view_job_card<'a>(&self, job: &'a JobCard) -> Element<'a, Message> {
        view_job_card_owned(job, self.lang(), self.mode == AppMode::Dashboard)
    }
}

fn view_job_card_owned(
    job: &JobCard,
    lang: ResolvedLanguage,
    show_send: bool,
) -> Element<'static, Message> {
    let in_name = job
        .input
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("arquivo")
        .to_string();
    let out_name = job
        .output
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("saida")
        .to_string();

    let badge_text = job
        .backend
        .as_ref()
        .map(|b| b.badge())
        .unwrap_or_else(|| lang.pick("FILA", "QUEUE").into());

    let (pct, meta, status_color, is_done, extra_pages_label) = match &job.phase {
        JobPhase::Queued => (
            0.0,
            lang.pick("Aguardando na fila...", "Waiting in queue...")
                .into(),
            theme::TEXT_MUTED,
            false,
            None,
        ),
        JobPhase::Running(m) => {
            let eta = m
                .eta_secs
                .map(format_duration)
                .unwrap_or_else(|| "--:--".into());
            let info = if m.fps > 0.1 {
                format!(
                    "{:.1}% • {:.0} fps • {:.1}x • ETA {}",
                    m.percent, m.fps, m.speed_x, eta
                )
            } else {
                format!("{:.1}% • {:.1}x • ETA {}", m.percent, m.speed_x, eta)
            };
            (m.percent, info, theme::TEXT_PRIMARY, false, None)
        }
        JobPhase::Completed {
            elapsed_secs,
            input_size,
            output_size,
            output_count,
        } => {
            let meta_str = if *output_count > 1 {
                match lang {
                    ResolvedLanguage::PtBr => format!(
                        "Concluído em {:.2}s • {} páginas • {} → {}",
                        elapsed_secs,
                        output_count,
                        format_bytes(*input_size),
                        format_bytes(*output_size)
                    ),
                    ResolvedLanguage::En => format!(
                        "Done in {:.2}s • {} pages • {} → {}",
                        elapsed_secs,
                        output_count,
                        format_bytes(*input_size),
                        format_bytes(*output_size)
                    ),
                }
            } else {
                match lang {
                    ResolvedLanguage::PtBr => format!(
                        "Concluído em {:.2}s • {} → {}",
                        elapsed_secs,
                        format_bytes(*input_size),
                        format_bytes(*output_size)
                    ),
                    ResolvedLanguage::En => format!(
                        "Done in {:.2}s • {} → {}",
                        elapsed_secs,
                        format_bytes(*input_size),
                        format_bytes(*output_size)
                    ),
                }
            };
            let extra = (*output_count > 1).then_some(*output_count - 1);
            (100.0, meta_str, theme::ACCENT_OK, true, extra)
        }
        JobPhase::Failed(err) => {
            let msg = match lang {
                ResolvedLanguage::PtBr => format!("Erro: {err}"),
                ResolvedLanguage::En => format!("Error: {err}"),
            };
            (0.0, msg, theme::ACCENT_ERR, false, None)
        }
        JobPhase::Cancelled => (
            0.0,
            lang.pick("Cancelado", "Canceled").into(),
            theme::ACCENT_WARN,
            false,
            None,
        ),
    };

    let out_subtitle = match extra_pages_label {
        Some(extra) => match lang {
            ResolvedLanguage::PtBr => {
                format!("→ {out_name} (+{extra} páginas) ({})", job.preset_name)
            }
            ResolvedLanguage::En => {
                format!("→ {out_name} (+{extra} pages) ({})", job.preset_name)
            }
        },
        None => format!("→ {out_name} ({})", job.preset_name),
    };

    let bar_style = if is_done {
        theme::ok_progress
    } else {
        theme::white_progress
    };

    let mut card_col = column![
        row![
            column![
                text(in_name).size(13).color(theme::TEXT_PRIMARY),
                text(out_subtitle).size(11).color(theme::TEXT_MUTED),
            ]
            .spacing(2),
            Space::with_width(Length::Fill),
            container(text(badge_text).size(10).color(status_color))
                .padding([3, 9])
                .style(theme::pill_style(status_color, status_color)),
        ]
        .align_y(Alignment::Center),
        progress_bar(0.0..=100.0, pct).height(4).style(bar_style),
        text(meta).size(11).color(status_color),
    ]
    .spacing(7);

    if is_done {
        let mut actions = row![button(
            text(lang.pick("Abrir pasta", "Open folder")).size(11)
        )
        .padding([3, 9])
        .style(theme::ghost_button)
        .on_press(Message::OpenOutputFolder(job.output.clone()))]
        .spacing(6);
        if show_send {
            actions = actions.push(
                button(text(lang.pick("Enviar p/ Compactor", "Send to Compactor")).size(11))
                    .padding([3, 9])
                    .style(theme::ghost_button)
                    .on_press(Message::SendToCompactor(job.output.clone())),
            );
        }
        card_col = card_col.push(actions);
    }

    container(card_col)
        .padding(12)
        .width(Length::Fill)
        .style(theme::card_style)
        .into()
}

fn receiver_subscription<T, M>(
    id: &'static str,
    rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<T>>>,
    map: fn(Vec<T>) -> M,
) -> Subscription<M>
where
    T: Send + 'static,
    M: Send + 'static,
{
    Subscription::run_with_id(
        id,
        iced::futures::stream::unfold(rx, move |rx| async move {
            let batch = {
                let mut guard = rx.lock().await;
                let first = guard.recv().await?;
                let mut items = Vec::with_capacity(8);
                items.push(first);
                while items.len() < 64 {
                    match guard.try_recv() {
                        Ok(v) => items.push(v),
                        Err(_) => break,
                    }
                }
                items
            };
            Some((map(batch), rx))
        }),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LocalPick<T: Copy + PartialEq>(T, &'static str);

impl<T: Copy + PartialEq> std::fmt::Display for LocalPick<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.1)
    }
}

fn category_label_localized(category: &str, lang: ResolvedLanguage) -> &'static str {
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

fn short_preset_label(preset: &Preset) -> String {
    let stripped = preset
        .name
        .strip_prefix("To ")
        .or_else(|| preset.name.strip_prefix("to "))
        .unwrap_or(&preset.name);
    stripped.to_uppercase()
}

fn format_size_mb(mb: f32) -> String {
    if (mb - mb.round()).abs() < 0.05 {
        format!("{}", mb.round() as u32)
    } else {
        format!("{mb:.1}")
    }
}

fn find_job_mut(jobs: &mut [JobCard], job_id: usize) -> Option<&mut JobCard> {
    if jobs.get(job_id).is_some_and(|j| j.id == job_id) {
        return jobs.get_mut(job_id);
    }
    jobs.iter_mut().find(|j| j.id == job_id)
}

fn build_pending_files(paths: Vec<PathBuf>, ext_fallback: &str) -> Vec<PendingFile> {
    paths
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            if !meta.is_file() {
                return None;
            }
            let size_bytes = meta.len();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("arquivo")
                .to_string();
            let ext_badge = path
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| !e.is_empty())
                .map(|e| e.to_ascii_uppercase())
                .unwrap_or_else(|| ext_fallback.to_string());
            let size_label = format_bytes(size_bytes);
            Some(PendingFile {
                path,
                name,
                ext_badge,
                size_bytes,
                size_label,
            })
        })
        .collect()
}

fn collect_paths_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_paths_recursive(&p, out);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
}

fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();

    let args = CliArgs::parse();
    let is_popup = matches!(
        args.command,
        Some(UiCommand::Convert { .. } | UiCommand::Compact { .. })
    );

    let (win_size, min_size) = if is_popup {
        (iced::Size::new(500.0, 320.0), iced::Size::new(420.0, 240.0))
    } else {
        (iced::Size::new(980.0, 650.0), iced::Size::new(840.0, 560.0))
    };

    iced::application(XConversionApp::title, XConversionApp::update, XConversionApp::view)
        .theme(XConversionApp::theme)
        .subscription(XConversionApp::subscription)
        .window(iced::window::Settings {
            size: win_size,
            min_size: Some(min_size),
            position: iced::window::Position::Centered,
            ..Default::default()
        })
        .run_with(move || XConversionApp::boot(args))
}
