use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::mpsc;

use xconversion_core::converter::{format_bytes, format_duration, validate_input_file};
use xconversion_core::{
    AppConfig, AppPaths, ConversionEvent, ConversionJob, ConversionManager, EngineManager,
    ExtraPackId, ExtrasManager, GpuCapabilities, OsIntegration,
};

#[derive(Parser)]
#[command(
    name = "xconversion-cli",
    version,
    about = "XConversion CLI — Conversor universal acelerado por GPU em Rust"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Lista presets disponiveis
    Presets,
    /// Verifica status do FFmpeg e faz probe real da GPU (NVENC/AMF/QSV/VAAPI)
    Doctor {
        /// Forca novo teste real de encoders na GPU
        #[arg(long)]
        reprobe: bool,
    },
    /// Baixa ou atualiza o motor FFmpeg gerenciado sob demanda
    InstallEngine,
    /// Converte um ou mais arquivos usando um preset
    Convert {
        #[arg(short, long)]
        preset: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Registra o menu de contexto do sistema apontando para um executavel
    InstallMenu {
        #[arg(long)]
        exe: Option<PathBuf>,
    },
    /// Remove o menu de contexto do sistema
    UninstallMenu,
    /// Gerencia pacotes opcionais de conversao (documents, data, archives, office)
    Extras {
        #[command(subcommand)]
        action: ExtrasCmd,
    },
}

#[derive(Subcommand)]
enum ExtrasCmd {
    /// Lista pacotes opcionais e status das dependencias
    List,
    /// Instala dependencias (se necessario) e ativa presets extras
    Install { pack: String },
    /// Remove presets extras e desfaz menu para esses formatos
    Remove { pack: String },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();

    let cli = Cli::parse();
    let paths = AppPaths::resolve()?;
    let mut config = AppConfig::load_or_create(&paths)?;
    let engine = EngineManager::new(paths.clone());

    match cli.command {
        Commands::Presets => {
            println!("Presets disponiveis em {}:\n", paths.config_file().display());
            for p in &config.presets {
                let status = if p.enabled { "ON " } else { "OFF" };
                let max_sz = p
                    .max_size_mb
                    .map(|mb| format!(" | max={mb:.1}MB"))
                    .unwrap_or_default();
                println!(
                    "  [{status}] {:<18} | {:<36} | .{} | {}% | {}{} (remux={})",
                    p.id,
                    p.display_sidebar_name(),
                    p.output_extension,
                    p.quality_percent,
                    p.resolution_label(),
                    max_sz,
                    p.allow_remux
                );
            }
        }
        Commands::InstallEngine => {
            println!("Baixando motor FFmpeg atualizado em {}...", paths.ffmpeg_dir().display());
            engine
                .download_and_install_ffmpeg(|prog| {
                    if let Some(total) = prog.total_bytes {
                        let pct = prog.fraction() * 100.0;
                        print!(
                            "\r  {} {:.1}% ({} / {}) [{}/s]    ",
                            prog.stage,
                            pct,
                            format_bytes(prog.downloaded_bytes),
                            format_bytes(total),
                            format_bytes(prog.speed_bps)
                        );
                    } else {
                        print!("\r  {}    ", prog.stage);
                    }
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                })
                .await?;
            println!("\nConcluido!");
        }
        Commands::Doctor { reprobe } => {
            let st = engine.status(config.prefer_managed_ffmpeg).await;
            println!("Config : {}", paths.config_file().display());
            println!("Engines: {}", paths.engines_dir.display());
            if let Some(ref ff) = st.ffmpeg_path {
                println!(
                    "FFmpeg : {} ({})",
                    ff.display(),
                    if st.managed { "gerenciado" } else { "sistema" }
                );
                if let Some(ref ver) = st.version_line {
                    println!("Versao : {ver}");
                }
                let sig = st.version_line.as_deref().unwrap_or("ffmpeg");
                let caps = if !reprobe {
                    GpuCapabilities::load_cached(&paths, sig)
                } else {
                    None
                };
                let caps = match caps {
                    Some(c) => c,
                    None => {
                        println!("Testando encoders de hardware reais na GPU...");
                        let c = GpuCapabilities::probe(ff, sig).await;
                        let _ = c.save_cache(&paths);
                        c
                    }
                };
                println!(
                    "GPU    : {} (Driver: {})",
                    caps.gpu_name.as_deref().unwrap_or("Deteccao generica / Sem GPU dedicada"),
                    caps.driver_version.as_deref().unwrap_or("-")
                );
                println!("Vendor : {} (Preferencia: {})", caps.primary_vendor.label(), config.preferred_gpu_vendor);
                if !caps.detected_gpus.is_empty() {
                    println!("GPUs detectadas no sistema:");
                    for g in &caps.detected_gpus {
                        println!(
                            "  - {} [{}] (Driver: {})",
                            g.name,
                            g.vendor.label(),
                            g.driver_version.as_deref().unwrap_or("-")
                        );
                    }
                }
                if caps.encoders.is_empty() {
                    println!("Encoders HW: nenhum detectado (usara CPU)");
                } else {
                    println!("Encoders HW verificados (2 frames):");
                    for e in &caps.encoders {
                        if let Some(ref dev) = e.device_path {
                            println!("  - {:?} -> {} [{} @ {}]", e.codec, e.ffmpeg_name, e.badge, dev);
                        } else {
                            println!("  - {:?} -> {} [{}]", e.codec, e.ffmpeg_name, e.badge);
                        }
                    }
                }
            } else {
                println!("FFmpeg : NAO INSTALADO (sera baixado automaticamente sob demanda ou rode `install-engine`)");
            }
            let menu = OsIntegration::status();
            println!("Menu SO: {}", menu.details);
        }
        Commands::Convert { preset, files } => {
            let preset_cfg = config
                .find_preset(&preset)
                .ok_or_else(|| anyhow!("Preset '{preset}' nao encontrado"))?
                .clone();

            for f in &files {
                validate_input_file(f)?;
            }

            let jobs: Vec<ConversionJob> = files
                .into_iter()
                .enumerate()
                .map(|(id, input)| ConversionJob {
                    id,
                    input,
                    preset: preset_cfg.clone(),
                })
                .collect();

            let (ff, fp, gpu) = if ConversionManager::needs_ffmpeg(&jobs) {
                let (ff, fp, sig) = engine
                    .ensure_ffmpeg(config.prefer_managed_ffmpeg, |prog| {
                        if prog.total_bytes.is_some() {
                            eprint!(
                                "\r[Engine] {} {:.1}% ({}/s)   ",
                                prog.stage,
                                prog.fraction() * 100.0,
                                format_bytes(prog.speed_bps)
                            );
                        } else {
                            eprint!("\r[Engine] {}   ", prog.stage);
                        }
                    })
                    .await?;
                eprintln!();

                let gpu = match GpuCapabilities::load_cached(&paths, &sig) {
                    Some(c) => c,
                    None => {
                        let c = GpuCapabilities::probe(&ff, &sig).await;
                        let _ = c.save_cache(&paths);
                        c
                    }
                };
                (Some(ff), Some(fp), Some(gpu))
            } else {
                (None, None, None)
            };

            let manager = ConversionManager::new(ff, fp, gpu, config);
            let (tx, mut rx) = mpsc::unbounded_channel();
            let cancel = Arc::new(AtomicBool::new(false));

            let handle = tokio::spawn(async move {
                manager.run_batch(jobs, tx, cancel).await;
            });

            while let Some(ev) = rx.recv().await {
                match ev {
                    ConversionEvent::Queued {
                        job_id,
                        input,
                        output,
                        preset_name,
                    } => {
                        println!(
                            "[#{job_id}] Fila: {} -> {} ({preset_name})",
                            input.display(),
                            output.display()
                        );
                    }
                    ConversionEvent::Started {
                        job_id, backend, ..
                    } => {
                        println!("[#{job_id}] Iniciando com backend [{}]", backend.badge());
                    }
                    ConversionEvent::Progress { job_id, metrics } => {
                        let eta = metrics
                            .eta_secs
                            .map(format_duration)
                            .unwrap_or_else(|| "--:--".into());
                        print!(
                            "\r[#{job_id}] {:5.1}% | {:5.0} fps | {:4.1}x | ETA {}   ",
                            metrics.percent, metrics.fps, metrics.speed_x, eta
                        );
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                    }
                    ConversionEvent::FallbackToCpu { job_id, reason } => {
                        println!("\n[#{job_id}] GPU falhou ({reason}) -> alternando para CPU...");
                    }
                    ConversionEvent::Completed { job_id, result } => {
                        let count = result.output_count();
                        if count > 1 {
                            println!(
                                "\n[#{job_id}] OK em {:.2}s [{}] -> {} paginas ({} -> {})",
                                result.elapsed_secs,
                                result.backend.badge(),
                                count,
                                format_bytes(result.input_size_bytes),
                                format_bytes(result.output_size_bytes)
                            );
                            let all_outputs = std::iter::once(&result.output)
                                .chain(result.extra_outputs.iter());
                            for (idx, p) in all_outputs.take(10).enumerate() {
                                println!("  [{}/{}] {}", idx + 1, count, p.display());
                            }
                            if count > 10 {
                                println!(
                                    "  ... e mais {} paginas (ultima: {})",
                                    count - 10,
                                    result
                                        .extra_outputs
                                        .last()
                                        .unwrap_or(&result.output)
                                        .display()
                                );
                            }
                        } else {
                            println!(
                                "\n[#{job_id}] OK em {:.2}s [{}] -> {} ({} -> {})",
                                result.elapsed_secs,
                                result.backend.badge(),
                                result.output.display(),
                                format_bytes(result.input_size_bytes),
                                format_bytes(result.output_size_bytes)
                            );
                        }
                    }
                    ConversionEvent::Failed { job_id, error } => {
                        eprintln!("\n[#{job_id}] ERRO: {error}");
                    }
                    ConversionEvent::Cancelled { job_id } => {
                        println!("\n[#{job_id}] Cancelado.");
                    }
                }
            }
            let _ = handle.await;
        }
        Commands::InstallMenu { exe } => {
            let target = exe.unwrap_or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join(if cfg!(windows) { "xconversion.exe" } else { "xconversion" })))
                    .unwrap_or_else(|| PathBuf::from("xconversion"))
            });
            let msg = OsIntegration::install(&target, &config)?;
            println!("{msg}");
        }
        Commands::UninstallMenu => {
            let msg = OsIntegration::uninstall(&config)?;
            println!("{msg}");
        }
        Commands::Extras { action } => {
            let mgr = ExtrasManager::new(paths.clone());
            let app_exe = std::env::current_exe()
                .ok()
                .and_then(|p| {
                    p.parent().map(|d| {
                        d.join(if cfg!(windows) {
                            "xconversion.exe"
                        } else {
                            "xconversion"
                        })
                    })
                })
                .unwrap_or_else(|| PathBuf::from("xconversion"));

            match action {
                ExtrasCmd::List => {
                    for st in mgr.status_all(&config) {
                        let flag = if st.installed { "ATIVO" } else { "OFF  " };
                        println!(
                            "  [{flag}] {:<10} | {} ({}) -> {}",
                            st.id.slug(),
                            st.id.title(),
                            st.id.formats_summary(),
                            st.detail
                        );
                    }
                }
                ExtrasCmd::Install { pack } => {
                    let pack_id = ExtraPackId::from_slug(&pack).ok_or_else(|| {
                        anyhow!("Pacote desconhecido '{pack}'. Use: documents, data, archives, office")
                    })?;
                    let msg = mgr
                        .install_pack(pack_id, &mut config, &app_exe, |prog| {
                            if let Some(total) = prog.total_bytes {
                                let pct = prog.fraction() * 100.0;
                                print!(
                                    "\r  {} {:.1}% ({} / {}) [{}/s]    ",
                                    prog.stage,
                                    pct,
                                    format_bytes(prog.downloaded_bytes),
                                    format_bytes(total),
                                    format_bytes(prog.speed_bps)
                                );
                            } else {
                                print!("\r  {}    ", prog.stage);
                            }
                            use std::io::Write;
                            let _ = std::io::stdout().flush();
                        })
                        .await?;
                    println!("\n{msg}");
                }
                ExtrasCmd::Remove { pack } => {
                    let pack_id = ExtraPackId::from_slug(&pack).ok_or_else(|| {
                        anyhow!("Pacote desconhecido '{pack}'. Use: documents, data, archives, office")
                    })?;
                    let msg = mgr.remove_pack(pack_id, &mut config, &app_exe)?;
                    println!("{msg}");
                }
            }
        }
    }

    Ok(())
}
