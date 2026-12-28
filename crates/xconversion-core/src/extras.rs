use anyhow::{anyhow, Context, Result};
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tokio::process::Command;

use crate::config::{AppConfig, ExtraPackId};
use crate::engine::DownloadProgress;
use crate::integration::OsIntegration;
use crate::paths::AppPaths;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct ExtraPackStatus {
    pub id: ExtraPackId,
    pub installed: bool,
    pub dependency_ready: bool,
    pub detail: String,
}

pub struct ExtrasManager {
    paths: AppPaths,
}

impl ExtrasManager {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn resolve_pandoc(&self) -> Option<PathBuf> {
        let managed = self.paths.pandoc_bin();
        if managed.exists() {
            return Some(managed);
        }
        #[cfg(windows)]
        let sys_name = "pandoc.exe";
        #[cfg(not(windows))]
        let sys_name = "pandoc";

        find_in_path(sys_name)
    }

    pub fn resolve_libreoffice(&self) -> Option<PathBuf> {
        #[cfg(windows)]
        {
            for candidate in [
                r"C:\Program Files\LibreOffice\program\soffice.exe",
                r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
            ] {
                let p = PathBuf::from(candidate);
                if p.exists() {
                    return Some(p);
                }
            }
            find_in_path("soffice.exe")
        }
        #[cfg(not(windows))]
        {
            for candidate in ["/usr/bin/soffice", "/usr/bin/libreoffice", "/usr/local/bin/soffice"]
            {
                let p = PathBuf::from(candidate);
                if p.exists() {
                    return Some(p);
                }
            }
            find_in_path("soffice").or_else(|| find_in_path("libreoffice"))
        }
    }

    pub fn status_all(&self, config: &AppConfig) -> Vec<ExtraPackStatus> {
        ExtraPackId::ALL
            .iter()
            .map(|&id| {
                let installed = config.installed_extras.contains(&id);
                let (dependency_ready, detail) = match id {
                    ExtraPackId::DocumentsText => match self.resolve_pandoc() {
                        Some(p) => (true, format!("Pandoc pronto ({})", p.display())),
                        None => (false, "Sera baixado automaticamente (~40 MB)".into()),
                    },
                    ExtraPackId::DataStructured | ExtraPackId::Archives => {
                        (true, "Pronto — 100% nativo em Rust (0 MB extra)".into())
                    }
                    ExtraPackId::OfficePdf => match self.resolve_libreoffice() {
                        Some(p) => (true, format!("LibreOffice pronto ({})", p.display())),
                        None => (
                            false,
                            "Imagem -> PDF nativo pronto; Office usa LibreOffice (instala via winget/sistema)".into(),
                        ),
                    },
                };
                ExtraPackStatus {
                    id,
                    installed,
                    dependency_ready,
                    detail,
                }
            })
            .collect()
    }

    pub async fn download_and_install_pandoc<F>(&self, on_progress: F) -> Result<PathBuf>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        if let Some(existing) = self.resolve_pandoc() {
            return Ok(existing);
        }

        self.paths.ensure_dirs()?;
        let url = resolve_latest_pandoc_url().await?;

        on_progress(DownloadProgress {
            stage: "Conectando ao GitHub (Pandoc oficial)...".into(),
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bps: 0,
        });

        let client = reqwest::Client::builder()
            .user_agent("XConversion/0.3")
            .build()?;

        let resp = client
            .get(&url)
            .send()
            .await
            .with_context(|| format!("Falha ao baixar Pandoc de {url}"))?
            .error_for_status()
            .context("Servidor retornou erro ao baixar Pandoc")?;

        let total_bytes = resp.content_length();
        let is_targz = url.ends_with(".tar.gz");
        let tmp_archive = self.paths.cache_dir.join(if is_targz {
            "pandoc_download.tar.gz"
        } else {
            "pandoc_download.zip"
        });

        let mut file = std::fs::File::create(&tmp_archive)?;
        let mut stream = resp.bytes_stream();
        let mut downloaded: u64 = 0;
        let started = std::time::Instant::now();
        let mut last_report = std::time::Instant::now();

        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk)?;
            downloaded += chunk.len() as u64;

            if last_report.elapsed() >= std::time::Duration::from_millis(80) {
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                on_progress(DownloadProgress {
                    stage: "Baixando Pandoc (Documentos & Texto)...".into(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    speed_bps: (downloaded as f64 / elapsed) as u64,
                });
                last_report = std::time::Instant::now();
            }
        }
        file.flush()?;
        drop(file);

        on_progress(DownloadProgress {
            stage: "Extraindo binario Pandoc...".into(),
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
            speed_bps: 0,
        });

        let dest_dir = self.paths.pandoc_dir();
        std::fs::create_dir_all(&dest_dir)?;

        let archive_clone = tmp_archive.clone();
        let dest_clone = dest_dir.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            if is_targz {
                extract_pandoc_targz(&archive_clone, &dest_clone)?;
            } else {
                extract_pandoc_zip(&archive_clone, &dest_clone)?;
            }
            Ok(())
        })
        .await??;

        let _ = std::fs::remove_file(&tmp_archive);

        on_progress(DownloadProgress {
            stage: "Pandoc instalado com sucesso!".into(),
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
            speed_bps: 0,
        });

        self.resolve_pandoc()
            .ok_or_else(|| anyhow!("Pandoc extraido, mas binario nao encontrado"))
    }

    pub async fn install_libreoffice<F>(&self, on_progress: F) -> Result<PathBuf>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        if let Some(p) = self.resolve_libreoffice() {
            return Ok(p);
        }

        #[cfg(windows)]
        {
            on_progress(DownloadProgress {
                stage: "Instalando LibreOffice via winget (pode levar alguns minutos)...".into(),
                downloaded_bytes: 0,
                total_bytes: None,
                speed_bps: 0,
            });

            let mut cmd = Command::new("winget");
            cmd.args([
                "install",
                "--id",
                "TheDocumentFoundation.LibreOffice",
                "-e",
                "--accept-source-agreements",
                "--accept-package-agreements",
                "--silent",
            ]);
            cmd.creation_flags(CREATE_NO_WINDOW);

            let out = cmd
                .output()
                .await
                .context("Falha ao executar winget. Instale o LibreOffice manualmente ou verifique o winget.")?;

            if let Some(p) = self.resolve_libreoffice() {
                return Ok(p);
            }

            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            Err(anyhow!(
                "Nao foi possivel concluir instalacao automatica do LibreOffice via winget.\n{}\n{}",
                stdout.trim(),
                stderr.trim()
            ))
        }

        #[cfg(not(windows))]
        {
            let _ = on_progress;
            Err(anyhow!(
                "LibreOffice nao encontrado no sistema. Instale com: sudo apt install libreoffice (ou pacman -S libreoffice-fresh / dnf install libreoffice)"
            ))
        }
    }

    pub async fn install_pack<F>(
        &self,
        pack: ExtraPackId,
        config: &mut AppConfig,
        app_exe: &Path,
        on_progress: F,
    ) -> Result<String>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        match pack {
            ExtraPackId::DocumentsText => {
                self.download_and_install_pandoc(on_progress).await?;
            }
            ExtraPackId::OfficePdf => {
                self.install_libreoffice(on_progress).await?;
            }
            ExtraPackId::DataStructured | ExtraPackId::Archives => {}
        }

        config.activate_extra_pack(pack);
        config.save(&self.paths)?;

        let menu_msg = OsIntegration::install(app_exe, config)
            .unwrap_or_else(|e| format!("Menu atualizado com aviso: {e}"));

        Ok(format!(
            "Pacote '{}' instalado e ativado! {menu_msg}",
            pack.title()
        ))
    }

    pub fn remove_pack(
        &self,
        pack: ExtraPackId,
        config: &mut AppConfig,
        app_exe: &Path,
    ) -> Result<String> {
        let was_installed = OsIntegration::status().installed;
        if was_installed {
            let _ = OsIntegration::uninstall(config);
        }

        config.deactivate_extra_pack(pack);

        if pack == ExtraPackId::DocumentsText {
            let dir = self.paths.pandoc_dir();
            if dir.exists() {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }

        config.save(&self.paths)?;

        if was_installed {
            let _ = OsIntegration::install(app_exe, config);
        }

        Ok(format!(
            "Pacote '{}' removido e menu de contexto atualizado.",
            pack.title()
        ))
    }
}

async fn resolve_latest_pandoc_url() -> Result<String> {
    #[cfg(not(any(
        target_os = "windows",
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64")
    )))]
    {
        return Err(anyhow!(
            "Download automatico de Pandoc nao suportado nesta plataforma"
        ));
    }

    #[cfg(any(
        target_os = "windows",
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64")
    ))]
    {
        let client = reqwest::Client::builder()
            .user_agent("XConversion/0.3")
            .timeout(std::time::Duration::from_secs(10))
            .build()?;

        #[cfg(target_os = "windows")]
        let suffix = "windows-x86_64.zip";
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let suffix = "linux-amd64.tar.gz";
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        let suffix = "linux-arm64.tar.gz";

        if let Ok(resp) = client
            .get("https://api.github.com/repos/jgm/pandoc/releases/latest")
            .send()
            .await
        {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                if let Some(assets) = json.get("assets").and_then(|a| a.as_array()) {
                    for asset in assets {
                        let name = asset.get("name").and_then(|n| n.as_str()).unwrap_or("");
                        let url = asset
                            .get("browser_download_url")
                            .and_then(|u| u.as_str())
                            .unwrap_or("");
                        if name.ends_with(suffix) && !url.is_empty() {
                            return Ok(url.to_string());
                        }
                    }
                }
            }
        }

        #[cfg(target_os = "windows")]
        {
            Ok("https://github.com/jgm/pandoc/releases/download/3.14/pandoc-3.14-windows-x86_64.zip".into())
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            Ok("https://github.com/jgm/pandoc/releases/download/3.14/pandoc-3.14-linux-amd64.tar.gz".into())
        }
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        {
            Ok("https://github.com/jgm/pandoc/releases/download/3.14/pandoc-3.14-linux-arm64.tar.gz".into())
        }
    }
}

fn extract_pandoc_zip(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = std::fs::File::open(archive_path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let file_name = name.rsplit('/').next().unwrap_or("");
        if file_name.eq_ignore_ascii_case("pandoc.exe") {
            let target = dest_dir.join("pandoc.exe");
            let mut out = std::fs::File::create(&target)?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = entry.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
            }
            return Ok(());
        }
    }
    Err(anyhow!("Arquivo ZIP do Pandoc nao continha pandoc.exe"))
}

fn extract_pandoc_targz(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = std::fs::File::open(archive_path)?;
    let dec = GzDecoder::new(file);
    let mut archive = tar::Archive::new(dec);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_path_buf();
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if file_name == "pandoc" {
            let target = dest_dir.join("pandoc");
            entry.unpack(&target)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))?;
            }
            return Ok(());
        }
    }
    Err(anyhow!("Arquivo tar.gz do Pandoc nao continha o binario pandoc"))
}

fn find_in_path(bin_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
