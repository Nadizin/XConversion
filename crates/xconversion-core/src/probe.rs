use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StreamInfo {
    pub codec_type: String,
    pub codec_name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub pix_fmt: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaInfo {
    pub duration_secs: f64,
    pub format_name: String,
    pub size_bytes: u64,
    pub video: Option<StreamInfo>,
    pub audio: Option<StreamInfo>,
}

#[derive(Deserialize)]
struct FfprobeOutput {
    streams: Option<Vec<RawStream>>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
}

#[derive(Deserialize)]
struct RawFormat {
    duration: Option<String>,
    format_name: Option<String>,
    size: Option<String>,
}

pub async fn probe_media(ffprobe_path: &Path, input: &Path) -> Result<MediaInfo> {
    let mut cmd = Command::new(ffprobe_path);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ])
    .arg(input);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .await
        .with_context(|| format!("Falha ao executar ffprobe em {}", input.display()))?;

    let parsed: FfprobeOutput = serde_json::from_slice(&out.stdout).unwrap_or(FfprobeOutput {
        streams: None,
        format: None,
    });

    let mut info = MediaInfo::default();
    if let Some(fmt) = parsed.format {
        info.duration_secs = fmt
            .duration
            .and_then(|d| d.parse::<f64>().ok())
            .unwrap_or(0.0);
        info.format_name = fmt.format_name.unwrap_or_default();
        info.size_bytes = fmt
            .size
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| std::fs::metadata(input).map(|m| m.len()).unwrap_or(0));
    }

    if let Some(streams) = parsed.streams {
        for s in streams {
            let ctype = s.codec_type.unwrap_or_default();
            let stream_info = StreamInfo {
                codec_type: ctype.clone(),
                codec_name: s.codec_name.unwrap_or_default(),
                width: s.width,
                height: s.height,
                pix_fmt: s.pix_fmt,
            };
            if ctype == "video" && info.video.is_none() {
                info.video = Some(stream_info);
            } else if ctype == "audio" && info.audio.is_none() {
                info.audio = Some(stream_info);
            }
        }
    }

    Ok(info)
}
