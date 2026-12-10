#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod theme;

use clap::{Parser, Subcommand};
use iced::widget::{
    button, column, container, horizontal_rule, pick_list, progress_bar, row, scrollable, text,
    toggler, Space,
};
use iced::{Alignment, Element, Length, Subscription, Task, Theme};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

use xconversion_core::converter::{format_bytes, format_duration, validate_input_file};
use xconversion_core::{
    AppConfig, AppPaths, ConversionBackend, ConversionEvent, ConversionJob, ConversionManager,
    DownloadProgress, EngineManager, EngineStatus, GpuCapabilities, IntegrationStatus,
    OsIntegration, ProgressMetrics, VideoCodec,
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
    /// Abre a janela de configuracoes e presets
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMode {
    PopupConvert,
    Dashboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DashTab {
    Convert,
    Presets,
    Engines,
    System,
}

#[derive(Debug, Clone)]
enum JobPhase {
    Queued,
    Running(ProgressMetrics),
    Completed {
        elapsed_secs: f64,
        input_size: u64,
        output_size: u64,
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
    },
    InfoBanner(String),
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    FileDropped(PathBuf),
    SwitchTab(DashTab),
    SelectPresetName(String),
    PickFiles,
    FilesPicked(Vec<PathBuf>),
    ClearPendingFiles,
    StartDashboardConversion,
    CancelConversion,
    KeepOpen,
    OpenOutputFolder(PathBuf),
    CloseApp,
    // Config actions
    TogglePreferGpu(bool),
    ToggleAutoClose(bool),
    ToggleOverwrite(bool),
    TogglePresetEnabled(String, bool),
    CyclePresetQuality(String),
    CyclePresetResolution(String),
    TogglePresetRemux(String, bool),
    ResetPresets,
    // Engine & System actions
    DownloadOrUpdateEngine,
    ReprobeGpu,
    RemoveEngine,
    InstallMenu,
    UninstallMenu,
}

struct XConversionApp {
    mode: AppMode,
    tab: DashTab,
    paths: AppPaths,
    config: AppConfig,
    // Async worker communication
    rx: Arc<Mutex<mpsc::UnboundedReceiver<WorkerSignal>>>,
    tx: mpsc::UnboundedSender<WorkerSignal>,
    cancel_flag: Arc<AtomicBool>,
    // Runtime state
    is_busy: bool,
    download_progress: Option<DownloadProgress>,
    jobs: Vec<JobCard>,
    auto_close_ticks: Option<u32>,
    keep_open: bool,
    banner: Option<String>,
    // Dashboard state
    pending_files: Vec<PathBuf>,
    selected_preset_id: String,
    engine_status: Option<EngineStatus>,
    gpu_caps: Option<GpuCapabilities>,
    integration_status: IntegrationStatus,
}

impl XConversionApp {
    fn boot(args: CliArgs) -> (Self, Task<Message>) {
        let paths = AppPaths::resolve().expect("Falha ao resolver caminhos do app");
        let config = AppConfig::load_or_create(&paths).unwrap_or_default();
        let (tx, rx) = mpsc::unbounded_channel();
        let integration_status = OsIntegration::status();

        let first_preset_id = config
            .presets
            .iter()
            .find(|p| p.enabled)
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "mp4-h264".into());

        let (mode, auto_start) = match args.command {
            Some(UiCommand::Convert { preset, files }) => {
                (AppMode::PopupConvert, Some((preset, files)))
            }
            _ => (AppMode::Dashboard, None),
        };

        let mut app = Self {
            mode,
            tab: DashTab::Convert,
            paths,
            config,
            rx: Arc::new(Mutex::new(rx)),
            tx,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            is_busy: false,
            download_progress: None,
            jobs: Vec::new(),
            auto_close_ticks: None,
            keep_open: false,
            banner: None,
            pending_files: Vec::new(),
            selected_preset_id: first_preset_id,
            engine_status: None,
            gpu_caps: None,
            integration_status,
        };

        if let Some((preset_id, files)) = auto_start {
            app.launch_conversion(preset_id, files);
        } else {
            app.spawn_refresh_status(false);
        }

        (app, Task::none())
    }

    fn title(&self) -> String {
        match self.mode {
            AppMode::PopupConvert => "XConversion".into(),
            AppMode::Dashboard => "XConversion — Conversor Universal".into(),
        }
    }

    fn theme(&self) -> Theme {
        theme::amoled_theme()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = Vec::new();

        // Poll async events smoothly at ~25 FPS while busy or counting down; 4 FPS idle to catch status refreshes
        let interval = if self.is_busy || self.auto_close_ticks.is_some() {
            std::time::Duration::from_millis(40)
        } else {
            std::time::Duration::from_millis(250)
        };
        subs.push(iced::time::every(interval).map(|_| Message::Tick));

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
        let paths = self.paths.clone();
        let prefer_managed = self.config.prefer_managed_ffmpeg;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let mgr = EngineManager::new(paths.clone());
            let engine = mgr.status(prefer_managed).await;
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
            let integration = OsIntegration::status();
            let _ = tx.send(WorkerSignal::StatusRefreshed {
                engine,
                gpu,
                integration,
            });
        });
    }

    fn launch_conversion(&mut self, preset_id: String, files: Vec<PathBuf>) {
        let Some(preset) = self.config.find_preset(&preset_id).cloned() else {
            self.banner = Some(format!("Preset '{preset_id}' nao encontrado."));
            return;
        };

        let valid_files: Vec<PathBuf> = files
            .into_iter()
            .filter(|f| validate_input_file(f).is_ok())
            .collect();

        if valid_files.is_empty() {
            self.banner = Some("Nenhum arquivo valido selecionado.".into());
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

        tokio::spawn(async move {
            let engine = EngineManager::new(paths.clone());
            let tx_dl = tx.clone();
            let ensured = engine
                .ensure_ffmpeg(config.prefer_managed_ffmpeg, move |prog| {
                    let _ = tx_dl.send(WorkerSignal::EngineDownload(prog));
                })
                .await;

            let (ff, fp, sig) = match ensured {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(WorkerSignal::EngineError(format!(
                        "Falha ao preparar FFmpeg: {e}"
                    )));
                    let _ = tx.send(WorkerSignal::BatchFinished);
                    return;
                }
            };

            let gpu = match GpuCapabilities::load_cached(&paths, &sig) {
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
            };

            let _ = tx.send(WorkerSignal::EngineReady { gpu: gpu.clone() });

            let jobs: Vec<ConversionJob> = valid_files
                .into_iter()
                .enumerate()
                .map(|(id, input)| ConversionJob {
                    id,
                    input,
                    preset: preset.clone(),
                })
                .collect();

            let manager = ConversionManager::new(ff, fp, gpu, config);
            let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
            let tx_ev = tx.clone();
            let forwarder = tokio::spawn(async move {
                while let Some(ev) = ev_rx.recv().await {
                    let _ = tx_ev.send(WorkerSignal::Conversion(ev));
                }
            });

            manager.run_batch(jobs, ev_tx, cancel).await;
            let _ = forwarder.await;
            let _ = tx.send(WorkerSignal::BatchFinished);
        });
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                // Drain pending signals from async worker
                let mut drained = Vec::new();
                if let Ok(mut rx) = self.rx.lock() {
                    while let Ok(sig) = rx.try_recv() {
                        drained.push(sig);
                    }
                }
                for sig in drained {
                    self.apply_signal(sig);
                }

                // Auto-close countdown in popup mode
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
                if path.is_file() && !self.pending_files.contains(&path) {
                    self.pending_files.push(path);
                }
            }
            Message::SwitchTab(tab) => {
                self.tab = tab;
                if matches!(tab, DashTab::Engines | DashTab::System) {
                    self.spawn_refresh_status(false);
                }
            }
            Message::SelectPresetName(name) => {
                if let Some(p) = self.config.presets.iter().find(|p| p.name == name) {
                    self.selected_preset_id = p.id.clone();
                }
            }
            Message::PickFiles => {
                return Task::perform(
                    async {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Selecionar arquivos para converter")
                            .pick_files()
                            .await;
                        picked
                            .map(|list| list.into_iter().map(|h| h.path().to_path_buf()).collect())
                            .unwrap_or_default()
                    },
                    Message::FilesPicked,
                );
            }
            Message::FilesPicked(files) => {
                for f in files {
                    if !self.pending_files.contains(&f) {
                        self.pending_files.push(f);
                    }
                }
            }
            Message::ClearPendingFiles => {
                self.pending_files.clear();
            }
            Message::StartDashboardConversion => {
                let files = self.pending_files.clone();
                let preset = self.selected_preset_id.clone();
                self.launch_conversion(preset, files);
            }
            Message::CancelConversion => {
                self.cancel_flag.store(true, Ordering::Relaxed);
                self.banner = Some("Cancelando conversao...".into());
            }
            Message::KeepOpen => {
                self.keep_open = true;
                self.auto_close_ticks = None;
            }
            Message::OpenOutputFolder(path) => {
                let folder = path.parent().unwrap_or(&path);
                let _ = open::that(folder);
            }
            Message::CloseApp => {
                return iced::exit();
            }
            Message::TogglePreferGpu(val) => {
                self.config.prefer_gpu = val;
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
            Message::TogglePresetEnabled(id, val) => {
                if let Some(p) = self.config.presets.iter_mut().find(|p| p.id == id) {
                    p.enabled = val;
                }
                let _ = self.config.save(&self.paths);
            }
            Message::CyclePresetQuality(id) => {
                if let Some(p) = self.config.presets.iter_mut().find(|p| p.id == id) {
                    p.quality = p.quality.next();
                }
                let _ = self.config.save(&self.paths);
            }
            Message::CyclePresetResolution(id) => {
                if let Some(p) = self.config.presets.iter_mut().find(|p| p.id == id) {
                    p.max_height = match p.max_height {
                        None => Some(1080),
                        Some(1080) => Some(720),
                        Some(720) => Some(480),
                        Some(_) => None,
                    };
                    if p.max_height.is_some() {
                        p.allow_remux = false;
                    }
                }
                let _ = self.config.save(&self.paths);
            }
            Message::TogglePresetRemux(id, val) => {
                if let Some(p) = self.config.presets.iter_mut().find(|p| p.id == id) {
                    p.allow_remux = val;
                }
                let _ = self.config.save(&self.paths);
            }
            Message::ResetPresets => {
                self.config.reset_presets();
                let _ = self.config.save(&self.paths);
                self.banner = Some(
                    "Presets padrao restaurados (H.264 compativel, Comprimido, Baixa Qualidade, 720p, 480p)."
                        .into(),
                );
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
                            let _ = tx.send(WorkerSignal::StatusRefreshed {
                                engine,
                                gpu,
                                integration: OsIntegration::status(),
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
                    });
                }
                ConversionEvent::Started {
                    job_id, backend, ..
                } => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job_id) {
                        j.backend = Some(backend);
                        j.phase = JobPhase::Running(ProgressMetrics::default());
                    }
                }
                ConversionEvent::Progress { job_id, metrics } => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job_id) {
                        j.phase = JobPhase::Running(metrics);
                    }
                }
                ConversionEvent::FallbackToCpu { job_id, reason } => {
                    self.banner = Some(format!(
                        "Job #{job_id}: GPU indisponivel ({reason}), alternando para CPU..."
                    ));
                }
                ConversionEvent::Completed { job_id, result } => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job_id) {
                        j.backend = Some(result.backend);
                        j.phase = JobPhase::Completed {
                            elapsed_secs: result.elapsed_secs,
                            input_size: result.input_size_bytes,
                            output_size: result.output_size_bytes,
                        };
                    }
                }
                ConversionEvent::Failed { job_id, error } => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job_id) {
                        j.phase = JobPhase::Failed(error);
                    }
                }
                ConversionEvent::Cancelled { job_id } => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job_id) {
                        j.phase = JobPhase::Cancelled;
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
                    let ticks = (self.config.auto_close_delay_ms / 40).max(20) as u32;
                    self.auto_close_ticks = Some(ticks);
                }
            }
            WorkerSignal::StatusRefreshed {
                engine,
                gpu,
                integration,
            } => {
                self.engine_status = Some(engine);
                self.gpu_caps = gpu;
                self.integration_status = integration;
            }
            WorkerSignal::InfoBanner(msg) => {
                self.banner = Some(msg);
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let content = match self.mode {
            AppMode::PopupConvert => self.view_popup(),
            AppMode::Dashboard => self.view_dashboard(),
        };

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(18)
            .style(theme::root_container)
            .into()
    }

    fn view_popup(&self) -> Element<'_, Message> {
        let gpu_badge = self
            .gpu_caps
            .as_ref()
            .and_then(|g| g.gpu_name.clone())
            .unwrap_or_else(|| "Motor Universal".into());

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
        body = body.push(scrollable(list).height(Length::Fill));

        let footer = if self.is_busy {
            row![
                text("Processando em hardware local...")
                    .size(12)
                    .color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                button(text("Cancelar").size(12))
                    .padding([6, 14])
                    .style(theme::danger_button)
                    .on_press(Message::CancelConversion),
            ]
            .align_y(Alignment::Center)
        } else {
            let mut r = row![].spacing(8).align_y(Alignment::Center);
            if let Some(ticks) = self.auto_close_ticks {
                let secs = (ticks as f32 * 0.04).ceil() as u32;
                r = r.push(
                    text(format!("Fechando em {secs}s..."))
                        .size(12)
                        .color(theme::TEXT_MUTED),
                );
                r = r.push(
                    button(text("Manter aberta").size(12))
                        .padding([6, 12])
                        .style(theme::ghost_button)
                        .on_press(Message::KeepOpen),
                );
            }
            r = r.push(Space::with_width(Length::Fill));
            if let Some(first) = self.jobs.first() {
                r = r.push(
                    button(text("Abrir pasta").size(12))
                        .padding([6, 12])
                        .style(theme::ghost_button)
                        .on_press(Message::OpenOutputFolder(first.output.clone())),
                );
            }
            r = r.push(
                button(text("Fechar").size(12))
                    .padding([6, 16])
                    .style(theme::primary_button)
                    .on_press(Message::CloseApp),
            );
            r
        };

        body.push(footer).into()
    }

    fn view_dashboard(&self) -> Element<'_, Message> {
        let gpu_label = self
            .gpu_caps
            .as_ref()
            .map(|g| {
                g.gpu_name
                    .clone()
                    .unwrap_or_else(|| g.primary_vendor.label().to_string())
            })
            .unwrap_or_else(|| "Verificando GPU...".into());

        let header = row![
            column![
                text("XCONVERSION").size(20).color(theme::TEXT_PRIMARY),
                text("Conversor universal • 0 MB em segundo plano")
                    .size(12)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(2),
            Space::with_width(Length::Fill),
            container(text(gpu_label).size(11).color(theme::TEXT_PRIMARY))
                .padding([5, 12])
                .style(theme::pill_style(theme::BORDER_STRONG, theme::TEXT_PRIMARY)),
        ]
        .align_y(Alignment::Center);

        let tabs = row![
            button(text("Converter").size(13))
                .padding([7, 16])
                .style(theme::tab_button(self.tab == DashTab::Convert))
                .on_press(Message::SwitchTab(DashTab::Convert)),
            button(text("Presets").size(13))
                .padding([7, 16])
                .style(theme::tab_button(self.tab == DashTab::Presets))
                .on_press(Message::SwitchTab(DashTab::Presets)),
            button(text("GPU & Motores").size(13))
                .padding([7, 16])
                .style(theme::tab_button(self.tab == DashTab::Engines))
                .on_press(Message::SwitchTab(DashTab::Engines)),
            button(text("Menu Direito").size(13))
                .padding([7, 16])
                .style(theme::tab_button(self.tab == DashTab::System))
                .on_press(Message::SwitchTab(DashTab::System)),
        ]
        .spacing(8);

        let mut root = column![header, tabs, horizontal_rule(1)].spacing(14);

        if let Some(ref dl) = self.download_progress {
            root = root.push(self.view_download_card(dl));
        }

        if let Some(ref msg) = self.banner {
            root = root.push(
                container(text(msg).size(12).color(theme::TEXT_PRIMARY))
                    .padding(10)
                    .width(Length::Fill)
                    .style(theme::card_style),
            );
        }

        let page: Element<'_, Message> = match self.tab {
            DashTab::Convert => self.view_tab_convert(),
            DashTab::Presets => self.view_tab_presets(),
            DashTab::Engines => self.view_tab_engines(),
            DashTab::System => self.view_tab_system(),
        };

        root.push(page).into()
    }

    fn view_tab_convert(&self) -> Element<'_, Message> {
        let preset_names: Vec<String> = self
            .config
            .presets
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.name.clone())
            .collect();
        let selected_name = self
            .config
            .find_preset(&self.selected_preset_id)
            .map(|p| p.name.clone());

        let picker_row = row![
            button(text("+ Selecionar arquivos").size(13))
                .padding([8, 16])
                .style(theme::ghost_button)
                .on_press(Message::PickFiles),
            pick_list(preset_names, selected_name, Message::SelectPresetName)
                .placeholder("Escolha o formato")
                .padding(8),
            Space::with_width(Length::Fill),
            if !self.pending_files.is_empty() && !self.is_busy {
                button(text("Limpar").size(12))
                    .padding([8, 12])
                    .style(theme::ghost_button)
                    .on_press(Message::ClearPendingFiles)
            } else {
                button(text("Limpar").size(12))
                    .padding([8, 12])
                    .style(theme::ghost_button)
            },
            if !self.pending_files.is_empty() && !self.is_busy {
                button(text("Converter Agora").size(13))
                    .padding([8, 18])
                    .style(theme::primary_button)
                    .on_press(Message::StartDashboardConversion)
            } else if self.is_busy {
                button(text("Cancelar").size(13))
                    .padding([8, 18])
                    .style(theme::danger_button)
                    .on_press(Message::CancelConversion)
            } else {
                button(text("Converter Agora").size(13))
                    .padding([8, 18])
                    .style(theme::primary_button)
            }
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let mut content = column![picker_row].spacing(12);

        if self.jobs.is_empty() {
            if self.pending_files.is_empty() {
                content = content.push(
                    container(
                        column![
                            text("Arraste videos ou audios aqui").size(16).color(theme::TEXT_PRIMARY),
                            text("Ou clique com o botao direito em qualquer arquivo no Windows Explorer / Linux.")
                                .size(12)
                                .color(theme::TEXT_MUTED),
                        ]
                        .spacing(6)
                        .align_x(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .style(theme::card_style),
                );
            } else {
                let mut files_col = column![text(format!(
                    "{} arquivo(s) prontos para conversao:",
                    self.pending_files.len()
                ))
                .size(12)
                .color(theme::TEXT_MUTED)]
                .spacing(6);

                for f in &self.pending_files {
                    let name = f
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("arquivo");
                    files_col = files_col.push(
                        container(text(name).size(13))
                            .padding([8, 12])
                            .width(Length::Fill)
                            .style(theme::card_style),
                    );
                }
                content = content.push(scrollable(files_col).height(Length::Fill));
            }
        } else {
            let mut list = column![].spacing(10);
            for job in &self.jobs {
                list = list.push(self.view_job_card(job));
            }
            content = content.push(scrollable(list).height(Length::Fill));
        }

        content.height(Length::Fill).into()
    }

    fn view_tab_presets(&self) -> Element<'_, Message> {
        let header_row = row![
            text("Ative ou personalize os formatos exibidos no menu de contexto (H.264 universal por padrao):")
                .size(12)
                .color(theme::TEXT_MUTED),
            Space::with_width(Length::Fill),
            button(text("Restaurar Padroes").size(11))
                .padding([5, 10])
                .style(theme::ghost_button)
                .on_press(Message::ResetPresets),
        ]
        .align_y(Alignment::Center);

        let mut col = column![header_row].spacing(8);

        for p in &self.config.presets {
            let id_toggle = p.id.clone();
            let id_qual = p.id.clone();
            let id_res = p.id.clone();
            let id_remux = p.id.clone();
            let is_video = p.video_codec != VideoCodec::None && p.video_codec != VideoCodec::Gif;

            let mut controls = row![
                toggler(p.enabled)
                    .on_toggle(move |v| Message::TogglePresetEnabled(id_toggle.clone(), v)),
                column![
                    text(&p.name).size(14).color(theme::TEXT_PRIMARY),
                    text(format!(
                        "{} • .{} • Qualidade: {} • Res: {}",
                        p.category,
                        p.output_extension,
                        p.quality.label(),
                        p.resolution_label()
                    ))
                    .size(11)
                    .color(theme::TEXT_MUTED),
                ]
                .spacing(2),
                Space::with_width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Alignment::Center);

            if is_video {
                controls = controls.push(
                    button(text(p.resolution_label()).size(11))
                        .padding([4, 10])
                        .style(theme::ghost_button)
                        .on_press(Message::CyclePresetResolution(id_res)),
                );
            }

            controls = controls
                .push(
                    button(text(p.quality.label()).size(11))
                        .padding([4, 10])
                        .style(theme::ghost_button)
                        .on_press(Message::CyclePresetQuality(id_qual)),
                )
                .push(
                    toggler(p.allow_remux)
                        .label("Remux")
                        .text_size(11)
                        .on_toggle(move |v| Message::TogglePresetRemux(id_remux.clone(), v)),
                );

            let card = container(controls)
                .padding([10, 14])
                .width(Length::Fill)
                .style(theme::card_style);

            col = col.push(card);
        }

        scrollable(col).height(Length::Fill).into()
    }

    fn view_tab_engines(&self) -> Element<'_, Message> {
        let ff_text = match &self.engine_status {
            Some(st) if st.installed => format!(
                "Instalado ({})\n{}",
                if st.managed {
                    "Gerenciado sob demanda"
                } else {
                    "PATH do sistema"
                },
                st.version_line.as_deref().unwrap_or("ffmpeg")
            ),
            Some(_) => {
                "Nao instalado ainda — sera baixado automaticamente na primeira conversao.".into()
            }
            None => "Verificando...".into(),
        };

        let gpu_text = match &self.gpu_caps {
            Some(g) => {
                let encs: Vec<String> = g
                    .encoders
                    .iter()
                    .map(|e| format!("{} ({})", e.ffmpeg_name, e.badge))
                    .collect();
                format!(
                    "GPU: {} (Driver {})\nEncoders verificados: {}",
                    g.gpu_name.as_deref().unwrap_or("Deteccao generica"),
                    g.driver_version.as_deref().unwrap_or("-"),
                    if encs.is_empty() {
                        "Apenas CPU".into()
                    } else {
                        encs.join(", ")
                    }
                )
            }
            None => "Instale ou baixe o motor FFmpeg para detectar encoders de GPU.".into(),
        };

        let engine_card = container(
            column![
                text("Motor FFmpeg (Video & Audio)").size(15),
                text(ff_text).size(12).color(theme::TEXT_MUTED),
                row![
                    button(text("Baixar / Atualizar FFmpeg").size(12))
                        .padding([7, 14])
                        .style(theme::primary_button)
                        .on_press(Message::DownloadOrUpdateEngine),
                    button(text("Re-testar GPU").size(12))
                        .padding([7, 14])
                        .style(theme::ghost_button)
                        .on_press(Message::ReprobeGpu),
                    button(text("Remover Motor").size(12))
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

        let gpu_card = container(
            column![
                text("Aceleracao de Hardware").size(15),
                text(gpu_text).size(12).color(theme::TEXT_MUTED),
                toggler(self.config.prefer_gpu)
                    .label("Usar aceleracao por GPU (NVENC / VAAPI / QSV / AMF) com fallback automatico para CPU")
                    .text_size(12)
                    .on_toggle(Message::TogglePreferGpu),
                toggler(self.config.auto_close_on_success)
                    .label("Fechar janela popup automaticamente ao concluir conversoes")
                    .text_size(12)
                    .on_toggle(Message::ToggleAutoClose),
                toggler(self.config.overwrite_existing)
                    .label("Sobrescrever arquivo se ja existir (desativado cria 'arquivo (1).ext')")
                    .text_size(12)
                    .on_toggle(Message::ToggleOverwrite),
            ]
            .spacing(10),
        )
        .padding(14)
        .width(Length::Fill)
        .style(theme::card_style);

        scrollable(column![engine_card, gpu_card].spacing(12))
            .height(Length::Fill)
            .into()
    }

    fn view_tab_system(&self) -> Element<'_, Message> {
        let status_color = if self.integration_status.installed {
            theme::ACCENT_OK
        } else {
            theme::TEXT_MUTED
        };

        let card = container(
            column![
                row![
                    text("Integracao com Botao Direito").size(15),
                    Space::with_width(Length::Fill),
                    container(
                        text(if self.integration_status.installed {
                            "ATIVO"
                        } else {
                            "INATIVO"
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
                text(if cfg!(windows) {
                    "Windows: registra o submenu XConversion por extensao no Registro (sem admin) + registra a DLL COM nativa (xconversion_shell.dll) para o menu moderno do Windows 11. Zero processo rodando em segundo plano."
                } else {
                    "Linux: instala ServiceMenus (KDE Dolphin), Scripts (GNOME Nautilus) e Actions (Nemo) direto em ~/.local/share. Zero daemon em segundo plano."
                })
                .size(12)
                .color(theme::TEXT_MUTED),
                row![
                    button(text("Registrar / Atualizar Menu").size(12))
                        .padding([8, 16])
                        .style(theme::primary_button)
                        .on_press(Message::InstallMenu),
                    button(text("Remover Integracao").size(12))
                        .padding([8, 16])
                        .style(theme::danger_button)
                        .on_press(Message::UninstallMenu),
                ]
                .spacing(10),
            ]
            .spacing(12),
        )
        .padding(16)
        .width(Length::Fill)
        .style(theme::card_style);

        column![card].into()
    }

    fn view_download_card<'a>(&self, dl: &'a DownloadProgress) -> Element<'a, Message> {
        let pct = dl.fraction() * 100.0;
        let sub = match dl.total_bytes {
            Some(total) => format!(
                "{:.1}% • {} / {} • {}/s",
                pct,
                format_bytes(dl.downloaded_bytes),
                format_bytes(total),
                format_bytes(dl.speed_bps)
            ),
            None => "Preparando...".into(),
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
        let in_name = job
            .input
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("arquivo");
        let out_name = job
            .output
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("saida");

        let badge_text = job
            .backend
            .as_ref()
            .map(|b| b.badge())
            .unwrap_or_else(|| "FILA".into());

        let (pct, meta, status_color, is_done) = match &job.phase {
            JobPhase::Queued => (0.0, "Aguardando na fila...".into(), theme::TEXT_MUTED, false),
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
                (m.percent, info, theme::TEXT_PRIMARY, false)
            }
            JobPhase::Completed {
                elapsed_secs,
                input_size,
                output_size,
            } => (
                100.0,
                format!(
                    "Concluido em {:.2}s • {} -> {}",
                    elapsed_secs,
                    format_bytes(*input_size),
                    format_bytes(*output_size)
                ),
                theme::ACCENT_OK,
                true,
            ),
            JobPhase::Failed(err) => (0.0, format!("Erro: {err}"), theme::ACCENT_ERR, false),
            JobPhase::Cancelled => (0.0, "Cancelado".into(), theme::ACCENT_WARN, false),
        };

        let bar_style = if is_done {
            theme::ok_progress
        } else {
            theme::white_progress
        };

        container(
            column![
                row![
                    column![
                        text(in_name).size(13).color(theme::TEXT_PRIMARY),
                        text(format!("-> {out_name} ({})", job.preset_name))
                            .size(11)
                            .color(theme::TEXT_MUTED),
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
            .spacing(7),
        )
        .padding(12)
        .width(Length::Fill)
        .style(theme::card_style)
        .into()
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
    let is_popup = matches!(args.command, Some(UiCommand::Convert { .. }));

    let win_size = if is_popup {
        iced::Size::new(500.0, 310.0)
    } else {
        iced::Size::new(820.0, 580.0)
    };

    iced::application(XConversionApp::title, XConversionApp::update, XConversionApp::view)
        .theme(XConversionApp::theme)
        .subscription(XConversionApp::subscription)
        .window(iced::window::Settings {
            size: win_size,
            min_size: Some(iced::Size::new(420.0, 240.0)),
            position: iced::window::Position::Centered,
            ..Default::default()
        })
        .run_with(move || XConversionApp::boot(args))
}
