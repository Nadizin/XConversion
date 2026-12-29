use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tokio::process::Command;

use crate::paths::AppPaths;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
}

impl DownloadProgress {
    pub fn fraction(&self) -> f32 {
        match self.total_bytes {
            Some(total) if total > 0 => (self.downloaded_bytes as f64 / total as f64) as f32,
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EngineStatus {
    pub installed: bool,
    pub managed: bool,
    pub ffmpeg_path: Option<PathBuf>,
    pub ffprobe_path: Option<PathBuf>,
    pub version_line: Option<String>,
}

pub struct EngineManager {
    paths: AppPaths,
}

impl EngineManager {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    /// Resolves the active FFmpeg + FFprobe paths.
    /// When `prefer_managed` is true, prioritizes the modern engine downloaded in `%LOCALAPPDATA%\XConversion\engines\ffmpeg`
    /// so outdated system PATH FFmpeg builds (e.g. 2023 FFmpeg 6.x) never break modern GPUs like RTX 5060.
    pub async fn status(&self, prefer_managed: bool) -> EngineStatus {
        let managed_ffmpeg = self.paths.ffmpeg_bin();
        let managed_ffprobe = self.paths.ffprobe_bin();

        if managed_ffmpeg.exists() && managed_ffprobe.exists() {
            let ver = read_ffmpeg_version_cached(&self.paths, &managed_ffmpeg).await;
            return EngineStatus {
                installed: true,
                managed: true,
                ffmpeg_path: Some(managed_ffmpeg),
                ffprobe_path: Some(managed_ffprobe),
                version_line: ver,
            };
        }

        if !prefer_managed {
            if let Some((sys_ff, sys_fp)) = find_system_ffmpeg().await {
                let ver = read_ffmpeg_version_cached(&self.paths, &sys_ff).await;
                return EngineStatus {
                    installed: true,
                    managed: false,
                    ffmpeg_path: Some(sys_ff),
                    ffprobe_path: Some(sys_fp),
                    version_line: ver,
                };
            }
        }

        EngineStatus {
            installed: false,
            managed: false,
            ffmpeg_path: None,
            ffprobe_path: None,
            version_line: None,
        }
    }

    /// Ensures a working modern FFmpeg is installed, downloading on-demand if needed.
    pub async fn ensure_ffmpeg<F>(
        &self,
        prefer_managed: bool,
        on_progress: F,
    ) -> Result<(PathBuf, PathBuf, String)>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        let st = self.status(prefer_managed).await;
        if let (true, Some(ff), Some(fp)) = (st.installed, st.ffmpeg_path, st.ffprobe_path) {
            let ver = st.version_line.unwrap_or_else(|| "ffmpeg".into());
            return Ok((ff, fp, ver));
        }

        self.download_and_install_ffmpeg(on_progress).await?;
        let st = self.status(true).await;
        match (st.ffmpeg_path, st.ffprobe_path) {
            (Some(ff), Some(fp)) => Ok((ff, fp, st.version_line.unwrap_or_else(|| "ffmpeg".into()))),
            _ => Err(anyhow!(
                "Download concluido, mas os binarios ffmpeg/ffprobe nao foram encontrados"
            )),
        }
    }

    pub async fn download_and_install_ffmpeg<F>(&self, on_progress: F) -> Result<()>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        self.paths.ensure_dirs()?;
        let url = resolve_latest_ffmpeg_url().await?;

        on_progress(DownloadProgress {
            stage: "Conectando ao servidor de motores...".into(),
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bps: 0,
        });

        let client = reqwest::Client::builder()
            .user_agent("XConversion/0.1")
            .build()?;

        let resp = client
            .get(&url)
            .send()
            .await
            .with_context(|| format!("Falha ao baixar FFmpeg de {url}"))?
            .error_for_status()
            .context("Servidor retornou erro ao baixar FFmpeg")?;

        let total_bytes = resp.content_length();
        let archive_ext = if url.ends_with(".tar.xz") {
            "tar.xz"
        } else {
            "zip"
        };
        let tmp_archive = self.paths.cache_dir.join(format!("ffmpeg_download.{archive_ext}"));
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
                    stage: "Baixando FFmpeg atualizado (suporte NVENC / AV1)...".into(),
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
            stage: "Extraindo ffmpeg e ffprobe...".into(),
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
            speed_bps: 0,
        });

        let dest_dir = self.paths.ffmpeg_dir();
        std::fs::create_dir_all(&dest_dir)?;

        let archive_clone = tmp_archive.clone();
        let dest_clone = dest_dir.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            if archive_ext == "zip" {
                extract_ffmpeg_zip(&archive_clone, &dest_clone)?;
            } else {
                extract_ffmpeg_tar_xz(&archive_clone, &dest_clone)?;
            }
            Ok(())
        })
        .await??;

        let _ = std::fs::remove_file(&tmp_archive);
        let _ = std::fs::remove_file(version_cache_file(&self.paths));

        on_progress(DownloadProgress {
            stage: "Motor FFmpeg pronto!".into(),
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
            speed_bps: 0,
        });

        Ok(())
    }

    pub fn remove_managed_ffmpeg(&self) -> Result<()> {
        let dir = self.paths.ffmpeg_dir();
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        let cache = self.paths.gpu_cache_file();
        if cache.exists() {
            let _ = std::fs::remove_file(&cache);
        }
        let ver_cache = version_cache_file(&self.paths);
        if ver_cache.exists() {
            let _ = std::fs::remove_file(&ver_cache);
        }
        Ok(())
    }
}

async fn resolve_latest_ffmpeg_url() -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        // Query latest GyanD/codexffmpeg essentials release (stable FFmpeg 9.1+ with Blackwell NVENC)
        let client = reqwest::Client::builder()
            .user_agent("XConversion/0.1")
            .timeout(std::time::Duration::from_secs(10))
            .build()?;

        if let Ok(resp) = client
            .get("https://api.github.com/repos/GyanD/codexffmpeg/releases/latest")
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
                        if name.contains("essentials_build") && name.ends_with(".zip") && !url.is_empty() {
                            return Ok(url.to_string());
                        }
                    }
                }
            }
        }
        // Fallback direct URL
        Ok("https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip".into())
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Ok("https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz".into())
    }

    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Ok("https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linuxarm64-gpl.tar.xz".into())
    }

    #[cfg(not(any(
        target_os = "windows",
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64")
    )))]
    {
        Err(anyhow!("Download automatico de FFmpeg ainda nao suportado nesta arquitetura"))
    }
}

fn extract_ffmpeg_zip(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = std::fs::File::open(archive_path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut extracted = 0usize;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let file_name = name.rsplit('/').next().unwrap_or("");
        if file_name.eq_ignore_ascii_case("ffmpeg.exe")
            || file_name.eq_ignore_ascii_case("ffprobe.exe")
        {
            let target = dest_dir.join(file_name.to_ascii_lowercase());
            let mut out = std::fs::File::create(&target)?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = entry.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
            }
            extracted += 1;
        }
    }

    if extracted < 2 {
        return Err(anyhow!(
            "Arquivo ZIP do FFmpeg nao continha ffmpeg.exe e ffprobe.exe"
        ));
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "android")))]
fn extract_ffmpeg_tar_xz(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let file = std::fs::File::open(archive_path)?;
    let dec = xz2::read::XzDecoder::new(file);
    let mut archive = tar::Archive::new(dec);
    let mut extracted = 0usize;

    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_path_buf();
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if file_name == "ffmpeg" || file_name == "ffprobe" {
            let target = dest_dir.join(file_name);
            entry.unpack(&target)?;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))?;
            extracted += 1;
        }
    }

    if extracted < 2 {
        return Err(anyhow!(
            "Arquivo tar.xz do FFmpeg nao continha ffmpeg e ffprobe"
        ));
    }
    Ok(())
}

#[cfg(not(all(unix, not(target_os = "android"))))]
fn extract_ffmpeg_tar_xz(_archive_path: &Path, _dest_dir: &Path) -> Result<()> {
    Err(anyhow!("tar.xz nao esperado no Windows"))
}

#[derive(Debug, Serialize, Deserialize)]
struct FfmpegVersionCache {
    path: String,
    len: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
    version_line: String,
}

fn version_cache_file(paths: &AppPaths) -> PathBuf {
    paths.cache_dir.join("ffmpeg_version_cache.json")
}

fn ffmpeg_meta_key(ffmpeg_path: &Path) -> Option<(String, u64, u64, u32)> {
    let meta = std::fs::metadata(ffmpeg_path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let path_str = ffmpeg_path
        .canonicalize()
        .unwrap_or_else(|_| ffmpeg_path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    Some((path_str, meta.len(), mtime.as_secs(), mtime.subsec_nanos()))
}

async fn read_ffmpeg_version_cached(paths: &AppPaths, ffmpeg_path: &Path) -> Option<String> {
    let cache_path = version_cache_file(paths);
    let key = ffmpeg_meta_key(ffmpeg_path);
    if let Some((ref path_str, len, mtime_secs, mtime_nanos)) = key {
        if let Ok(raw) = std::fs::read_to_string(&cache_path) {
            if let Ok(cached) = serde_json::from_str::<FfmpegVersionCache>(&raw) {
                if cached.path == *path_str
                    && cached.len == len
                    && cached.mtime_secs == mtime_secs
                    && cached.mtime_nanos == mtime_nanos
                {
                    return Some(cached.version_line);
                }
            }
        }
    }

    let version_line = read_ffmpeg_version(ffmpeg_path).await.ok()?;
    if let Some((path, len, mtime_secs, mtime_nanos)) = key {
        let _ = paths.ensure_dirs();
        let entry = FfmpegVersionCache {
            path,
            len,
            mtime_secs,
            mtime_nanos,
            version_line: version_line.clone(),
        };
        if let Ok(json) = serde_json::to_string(&entry) {
            let _ = std::fs::write(&cache_path, json);
        }
    }
    Some(version_line)
}

pub async fn read_ffmpeg_version(ffmpeg_path: &Path) -> Result<String> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.arg("-version");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().await?;
    let first_line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .trim()
        .to_string();
    Ok(first_line)
}

async fn find_system_ffmpeg() -> Option<(PathBuf, PathBuf)> {
    #[cfg(windows)]
    let (ff, fp) = ("ffmpeg.exe", "ffprobe.exe");
    #[cfg(not(windows))]
    let (ff, fp) = ("ffmpeg", "ffprobe");

    let mut cmd = Command::new(ff);
    cmd.arg("-version");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if cmd.output().await.map(|o| o.status.success()).unwrap_or(false) {
        Some((PathBuf::from(ff), PathBuf::from(fp)))
    } else {
        None
    }
}
