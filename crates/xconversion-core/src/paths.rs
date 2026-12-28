use anyhow::Result;
use directories::ProjectDirs;
use std::path::PathBuf;

/// Platform-standard paths for XConversion.
/// - Windows: `%LOCALAPPDATA%\XConversion` (data/engines/cache) and `%APPDATA%\XConversion` (config)
/// - Linux:   `~/.local/share/xconversion` (data/engines) and `~/.config/xconversion` (config)
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub engines_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    pub fn from_base_dir(base: PathBuf) -> Self {
        let config_dir = base.join("config");
        let data_dir = base.join("data");
        let engines_dir = data_dir.join("engines");
        let cache_dir = base.join("cache");
        Self {
            config_dir,
            data_dir,
            engines_dir,
            cache_dir,
        }
    }

    pub fn resolve() -> Result<Self> {
        let Some(dirs) = ProjectDirs::from("io", "XConversion", "XConversion") else {
            return Ok(Self::from_base_dir(
                std::env::temp_dir().join("xconversion"),
            ));
        };

        let config_dir = dirs.config_dir().to_path_buf();
        let data_dir = dirs.data_local_dir().to_path_buf();
        let engines_dir = data_dir.join("engines");
        let cache_dir = dirs.cache_dir().to_path_buf();

        Ok(Self {
            config_dir,
            data_dir,
            engines_dir,
            cache_dir,
        })
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.engines_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        Ok(())
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    pub fn gpu_cache_file(&self) -> PathBuf {
        self.cache_dir.join("gpu_capabilities.json")
    }

    pub fn ffmpeg_dir(&self) -> PathBuf {
        self.engines_dir.join("ffmpeg")
    }

    pub fn ffmpeg_bin(&self) -> PathBuf {
        #[cfg(windows)]
        {
            self.ffmpeg_dir().join("ffmpeg.exe")
        }
        #[cfg(not(windows))]
        {
            self.ffmpeg_dir().join("ffmpeg")
        }
    }

    pub fn ffprobe_bin(&self) -> PathBuf {
        #[cfg(windows)]
        {
            self.ffmpeg_dir().join("ffprobe.exe")
        }
        #[cfg(not(windows))]
        {
            self.ffmpeg_dir().join("ffprobe")
        }
    }

    pub fn pandoc_dir(&self) -> PathBuf {
        self.engines_dir.join("pandoc")
    }

    pub fn pandoc_bin(&self) -> PathBuf {
        #[cfg(windows)]
        {
            self.pandoc_dir().join("pandoc.exe")
        }
        #[cfg(not(windows))]
        {
            self.pandoc_dir().join("pandoc")
        }
    }
}
