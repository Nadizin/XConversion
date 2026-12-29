use crate::error::{CompactorError, Result};
use crate::types::*;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{OnceLock, RwLock};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

static CUSTOM_FFMPEG_PATH: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
static CACHED_BINARIES: OnceLock<RwLock<Option<(Option<PathBuf>, Option<PathBuf>)>>> =
    OnceLock::new();

fn custom_path_store() -> &'static RwLock<Option<PathBuf>> {
    CUSTOM_FFMPEG_PATH.get_or_init(|| RwLock::new(None))
}

fn cache_store() -> &'static RwLock<Option<(Option<PathBuf>, Option<PathBuf>)>> {
    CACHED_BINARIES.get_or_init(|| RwLock::new(None))
}

pub fn set_custom_ffmpeg_path(path: Option<String>) {
    if let Ok(mut guard) = custom_path_store().write() {
        *guard = path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
    }
    if let Ok(mut cache) = cache_store().write() {
        *cache = None;
    }
}

fn score_ffmpeg_binary(path: &Path) -> u32 {
    let mut cmd = std::process::Command::new(path);
    cmd.arg("-hide_banner").arg("-encoders");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = match cmd.output() {
        Ok(o) if o.status.success() => o,
        _ => return 0,
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut score = 1u32;
    for enc in [
        "libx264",
        "libx265",
        "libsvtav1",
        "libaom-av1",
        "libvpx-vp9",
        "libwebp",
        "libopus",
        "libmp3lame",
        "h264_nvenc",
        "hevc_nvenc",
        "h264_amf",
        "h264_qsv",
    ] {
        if text.contains(enc) {
            score += 1;
        }
    }
    score
}

fn gather_candidates(name: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let exe_name = if cfg!(target_os = "windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    // 1. Custom path
    if let Ok(guard) = custom_path_store().read() {
        if let Some(custom) = guard.as_ref() {
            if custom.is_file() && name == "ffmpeg" {
                out.push(custom.clone());
            } else if let Some(parent) = custom.parent() {
                let candidate = parent.join(&exe_name);
                if candidate.is_file() {
                    out.push(candidate);
                }
                let so_candidate = parent.join(format!("lib{name}.so"));
                if so_candidate.is_file() {
                    out.push(so_candidate);
                }
            } else if custom.is_dir() {
                let candidate = custom.join(&exe_name);
                if candidate.is_file() {
                    out.push(candidate);
                }
                let so_candidate = custom.join(format!("lib{name}.so"));
                if so_candidate.is_file() {
                    out.push(so_candidate);
                }
            }
        }
    }

    // 2. Executable directory / sidecar folder
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for sub in [dir.to_path_buf(), dir.join("bin"), dir.join("ffmpeg")] {
                let candidate = sub.join(&exe_name);
                if candidate.is_file() {
                    out.push(candidate);
                }
            }
        }
    }

    // 3. PATH entries (collect all, do not stop at first so we pick full build)
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&exe_name);
            if candidate.is_file() {
                out.push(candidate);
            }
        }
    }

    // 4. Windows WinGet / common locations
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let winget = Path::new(&local)
                .join("Microsoft")
                .join("WinGet")
                .join("Packages");
            if winget.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&winget) {
                    for e in entries.flatten() {
                        let fname = e.file_name().to_string_lossy().to_ascii_lowercase();
                        if fname.contains("ffmpeg") {
                            for depth in walkdir::WalkDir::new(e.path())
                                .max_depth(3)
                                .into_iter()
                                .flatten()
                            {
                                if depth
                                    .file_name()
                                    .to_string_lossy()
                                    .eq_ignore_ascii_case(&exe_name)
                                    && depth.path().is_file()
                                {
                                    out.push(depth.path().to_path_buf());
                                }
                            }
                        }
                    }
                }
            }
        }
        for common in [
            r"C:\ffmpeg\bin",
            r"C:\Program Files\ffmpeg\bin",
            r"C:\Tools\ffmpeg\bin",
        ] {
            let candidate = Path::new(common).join(&exe_name);
            if candidate.is_file() {
                out.push(candidate);
            }
        }
    }

    // 5. Unix common locations
    #[cfg(not(target_os = "windows"))]
    {
        for common in ["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"] {
            let candidate = Path::new(common).join(&exe_name);
            if candidate.is_file() {
                out.push(candidate);
            }
        }
    }

    // Deduplicate while preserving order
    let mut unique = Vec::new();
    for p in out {
        if !unique.iter().any(|existing: &PathBuf| existing == &p) {
            unique.push(p);
        }
    }
    unique
}

pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(cache) = cache_store().read() {
        if let Some((ff, _)) = cache.as_ref() {
            return ff.clone();
        }
    }
    let candidates = gather_candidates("ffmpeg");
    let best = candidates
        .into_iter()
        .map(|p| {
            let score = score_ffmpeg_binary(&p);
            (score, p)
        })
        .filter(|(score, _)| *score > 0)
        .max_by_key(|(score, _)| *score)
        .map(|(_, p)| p);

    let fp = find_ffprobe_uncached(best.as_deref());
    if let Ok(mut cache) = cache_store().write() {
        *cache = Some((best.clone(), fp));
    }
    best
}

fn find_ffprobe_uncached(preferred_ffmpeg: Option<&Path>) -> Option<PathBuf> {
    if let Some(ff) = preferred_ffmpeg {
        if let Some(dir) = ff.parent() {
            let exe = if cfg!(target_os = "windows") {
                "ffprobe.exe"
            } else {
                "ffprobe"
            };
            let sibling = dir.join(exe);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    gather_candidates("ffprobe").into_iter().next()
}

pub fn find_ffprobe() -> Option<PathBuf> {
    if let Ok(cache) = cache_store().read() {
        if let Some((_, fp)) = cache.as_ref() {
            return fp.clone();
        }
    }
    let ff = find_ffmpeg();
    let fp = find_ffprobe_uncached(ff.as_deref());
    if let Ok(mut cache) = cache_store().write() {
        *cache = Some((ff, fp.clone()));
    }
    fp
}

pub fn detect_capabilities() -> SystemCapabilities {
    let ffmpeg = find_ffmpeg();
    let ffprobe = find_ffprobe();
    let mut encoder_flags = HashMap::new();
    let mut available_video_encoders = Vec::new();
    let mut available_audio_encoders = Vec::new();
    let mut available_hw_accels = vec!["cpu".to_string()];
    let mut ffmpeg_version = None;

    if let Some(ref ff) = ffmpeg {
        let mut ver_cmd = std::process::Command::new(ff);
        ver_cmd.arg("-version");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            ver_cmd.creation_flags(0x0800_0000);
        }
        if let Ok(out) = ver_cmd.output() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = text.lines().next() {
                ffmpeg_version = Some(first.trim().to_string());
            }
        }

        let mut enc_cmd = std::process::Command::new(ff);
        enc_cmd.arg("-hide_banner").arg("-encoders");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            enc_cmd.creation_flags(0x0800_0000);
        }
        if let Ok(out) = enc_cmd.output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for enc in [
                "libx264",
                "libx265",
                "libsvtav1",
                "libaom-av1",
                "libvpx-vp9",
                "libwebp",
                "h264_nvenc",
                "hevc_nvenc",
                "av1_nvenc",
                "h264_amf",
                "hevc_amf",
                "h264_qsv",
                "hevc_qsv",
                "h264_vaapi",
                "hevc_vaapi",
            ] {
                let present = text.contains(enc);
                encoder_flags.insert(enc.to_string(), present);
                if present {
                    available_video_encoders.push(enc.to_string());
                }
            }
            for enc in [
                "aac",
                "libopus",
                "libmp3lame",
                "flac",
                "libvorbis",
                "pcm_s16le",
            ] {
                let present = text.contains(enc);
                encoder_flags.insert(enc.to_string(), present);
                if present {
                    available_audio_encoders.push(enc.to_string());
                }
            }
            if encoder_flags.get("h264_nvenc").copied().unwrap_or(false)
                || encoder_flags.get("hevc_nvenc").copied().unwrap_or(false)
            {
                available_hw_accels.push("nvenc".to_string());
            }
            if encoder_flags.get("h264_amf").copied().unwrap_or(false)
                || encoder_flags.get("hevc_amf").copied().unwrap_or(false)
            {
                available_hw_accels.push("amf".to_string());
            }
            if encoder_flags.get("h264_qsv").copied().unwrap_or(false)
                || encoder_flags.get("hevc_qsv").copied().unwrap_or(false)
            {
                available_hw_accels.push("qsv".to_string());
            }
            if encoder_flags.get("h264_vaapi").copied().unwrap_or(false)
                || encoder_flags.get("hevc_vaapi").copied().unwrap_or(false)
            {
                available_hw_accels.push("vaapi".to_string());
            }
        }
    }

    let is_mobile = cfg!(any(target_os = "android", target_os = "ios"));

    SystemCapabilities {
        cpu_count: num_cpus::get().max(1),
        os: std::env::consts::OS.to_string(),
        is_mobile,
        ffmpeg_available: ffmpeg.is_some(),
        ffmpeg_path: ffmpeg.map(|p| p.to_string_lossy().to_string()),
        ffprobe_path: ffprobe.map(|p| p.to_string_lossy().to_string()),
        ffmpeg_version,
        available_video_encoders,
        available_audio_encoders,
        available_hw_accels,
        encoder_flags,
    }
}

pub fn probe_media(path: &Path) -> Result<MediaProbeInfo> {
    let ffprobe = find_ffprobe()
        .ok_or_else(|| CompactorError::FfmpegUnavailable("ffprobe not found".to_string()))?;

    let mut cmd = std::process::Command::new(ffprobe);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ])
    .arg(path);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let output = cmd.output()?;
    if !output.status.success() {
        return Err(CompactorError::FfmpegFailed("ffprobe failed".to_string()));
    }

    let val: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| CompactorError::FfmpegFailed(format!("Invalid ffprobe JSON: {e}")))?;

    let mut info = MediaProbeInfo::default();
    if let Some(fmt) = val.get("format") {
        info.duration_secs = fmt
            .get("duration")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok());
        info.bitrate_bps = fmt
            .get("bit_rate")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok());
        info.format_name = fmt
            .get("format_name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
    }

    if let Some(streams) = val.get("streams").and_then(|v| v.as_array()) {
        for s in streams {
            let stype = s.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
            if stype == "video" && info.video_codec.is_none() {
                info.video_codec = s
                    .get("codec_name")
                    .and_then(|v| v.as_str())
                    .map(|c| c.to_string());
                info.width = s.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
                info.height = s.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
                if let Some(fps_str) = s.get("avg_frame_rate").and_then(|v| v.as_str()) {
                    if let Some((num, den)) = fps_str.split_once('/') {
                        if let (Ok(n), Ok(d)) = (num.parse::<f64>(), den.parse::<f64>()) {
                            if d > 0.0 {
                                info.fps = Some((n / d * 100.0).round() / 100.0);
                            }
                        }
                    }
                }
            } else if stype == "audio" && info.audio_codec.is_none() {
                info.audio_codec = s
                    .get("codec_name")
                    .and_then(|v| v.as_str())
                    .map(|c| c.to_string());
            }
        }
    }

    Ok(info)
}

fn pick_video_encoder(
    codec: VideoCodec,
    hw: HwAccel,
    flags: &HashMap<String, bool>,
) -> (&'static str, HwAccel) {
    let has = |k: &str| flags.get(k).copied().unwrap_or(false);

    match codec {
        VideoCodec::Copy => ("copy", HwAccel::Cpu),
        VideoCodec::Gif => ("gif", HwAccel::Cpu),
        VideoCodec::H264 | VideoCodec::Auto => {
            if matches!(hw, HwAccel::Nvenc | HwAccel::Auto)
                && has("h264_nvenc")
                && hw != HwAccel::Cpu
            {
                if hw == HwAccel::Nvenc {
                    return ("h264_nvenc", HwAccel::Nvenc);
                }
            }
            if hw == HwAccel::Amf && has("h264_amf") {
                return ("h264_amf", HwAccel::Amf);
            }
            if hw == HwAccel::Qsv && has("h264_qsv") {
                return ("h264_qsv", HwAccel::Qsv);
            }
            if hw == HwAccel::Vaapi && has("h264_vaapi") {
                return ("h264_vaapi", HwAccel::Vaapi);
            }
            ("libx264", HwAccel::Cpu)
        }
        VideoCodec::H265 => {
            if hw == HwAccel::Nvenc && has("hevc_nvenc") {
                return ("hevc_nvenc", HwAccel::Nvenc);
            }
            if hw == HwAccel::Amf && has("hevc_amf") {
                return ("hevc_amf", HwAccel::Amf);
            }
            if hw == HwAccel::Qsv && has("hevc_qsv") {
                return ("hevc_qsv", HwAccel::Qsv);
            }
            if hw == HwAccel::Vaapi && has("hevc_vaapi") {
                return ("hevc_vaapi", HwAccel::Vaapi);
            }
            if has("libx265") {
                ("libx265", HwAccel::Cpu)
            } else {
                ("libx264", HwAccel::Cpu)
            }
        }
        VideoCodec::Av1 => {
            if hw == HwAccel::Nvenc && has("av1_nvenc") {
                return ("av1_nvenc", HwAccel::Nvenc);
            }
            if has("libsvtav1") {
                ("libsvtav1", HwAccel::Cpu)
            } else if has("libaom-av1") {
                ("libaom-av1", HwAccel::Cpu)
            } else if has("libx265") {
                ("libx265", HwAccel::Cpu)
            } else {
                ("libx264", HwAccel::Cpu)
            }
        }
        VideoCodec::Vp9 => {
            if has("libvpx-vp9") {
                ("libvpx-vp9", HwAccel::Cpu)
            } else if has("libx265") {
                ("libx265", HwAccel::Cpu)
            } else {
                ("libx264", HwAccel::Cpu)
            }
        }
    }
}

pub fn video_output_extension(input_path: &Path, settings: &VideoSettings) -> String {
    if matches!(settings.codec, VideoCodec::Gif)
        || matches!(settings.container, VideoContainer::Gif)
    {
        return "gif".to_string();
    }
    match settings.container {
        VideoContainer::Same => input_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_else(|| "mp4".to_string()),
        VideoContainer::Mp4 => "mp4".to_string(),
        VideoContainer::Mkv => "mkv".to_string(),
        VideoContainer::Webm => "webm".to_string(),
        VideoContainer::Mov => "mov".to_string(),
        VideoContainer::Gif => "gif".to_string(),
        VideoContainer::Avi => "avi".to_string(),
    }
}

pub fn audio_output_extension(input_path: &Path, settings: &AudioSettings) -> String {
    match settings.format {
        AudioOutputFormat::Same => input_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_else(|| "opus".to_string()),
        AudioOutputFormat::Opus => "opus".to_string(),
        AudioOutputFormat::Mp3 => "mp3".to_string(),
        AudioOutputFormat::Aac => "m4a".to_string(),
        AudioOutputFormat::Flac => "flac".to_string(),
        AudioOutputFormat::Ogg => "ogg".to_string(),
        AudioOutputFormat::Wav => "wav".to_string(),
    }
}

async fn run_ffmpeg_with_progress<F>(
    ffmpeg_path: &Path,
    args: &[String],
    duration_secs: Option<f64>,
    pass_offset: f64,
    pass_weight: f64,
    stage: &str,
    mut cancel_rx: watch::Receiver<bool>,
    on_progress: &mut F,
) -> Result<()>
where
    F: FnMut(f64, String, Option<String>, Option<f64>),
{
    let mut cmd = Command::new(ffmpeg_path);
    cmd.arg("-y")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-progress")
        .arg("pipe:1")
        .arg("-nostats")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stderr_handle = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                if !buf.is_empty() {
                    buf.push('\n');
                }
                buf.push_str(&line);
                if buf.len() > 4096 {
                    break;
                }
            }
        }
        buf
    });

    if let Some(out) = stdout {
        let mut reader = BufReader::new(out).lines();
        let mut cur_speed: Option<String> = None;
        let mut cur_out_secs = 0.0f64;

        loop {
            tokio::select! {
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        let _ = child.kill().await;
                        let _ = stderr_handle.abort();
                        return Err(CompactorError::Cancelled);
                    }
                }
                res = reader.next_line() => {
                    match res {
                        Ok(Some(line)) => {
                            if let Some((k, v)) = line.split_once('=') {
                                match k.trim() {
                                    "out_time_us" | "out_time_ms" => {
                                        if let Ok(us) = v.trim().parse::<f64>() {
                                            // Both out_time_us and out_time_ms in ffmpeg progress are actually microseconds
                                            cur_out_secs = (us / 1_000_000.0).max(0.0);
                                        }
                                    }
                                    "speed" => {
                                        let sp = v.trim();
                                        if sp != "N/A" && !sp.is_empty() {
                                            cur_speed = Some(sp.to_string());
                                        }
                                    }
                                    "progress" => {
                                        let raw_pct = if v.trim() == "end" {
                                            100.0
                                        } else if let Some(dur) = duration_secs {
                                            if dur > 0.0 {
                                                (cur_out_secs / dur * 100.0).clamp(0.0, 99.5)
                                            } else {
                                                0.0
                                            }
                                        } else {
                                            0.0
                                        };
                                        let eta = if let (Some(dur), Some(sp_str)) = (duration_secs, cur_speed.as_deref()) {
                                            let sp_val = sp_str.trim_end_matches('x').parse::<f64>().unwrap_or(0.0);
                                            if sp_val > 0.01 && dur > cur_out_secs {
                                                Some((dur - cur_out_secs) / sp_val)
                                            } else {
                                                None
                                            }
                                        } else {
                                            None
                                        };
                                        let total_pct = (pass_offset + raw_pct * pass_weight).clamp(0.0, 100.0);
                                        on_progress(total_pct, stage.to_string(), cur_speed.clone(), eta);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Ok(None) => break,
                        Err(_) => break,
                    }
                }
            }
        }
    }

    let status = child.wait().await?;
    let err_text = stderr_handle.await.unwrap_or_default();

    if *cancel_rx.borrow() {
        return Err(CompactorError::Cancelled);
    }
    if !status.success() {
        return Err(CompactorError::FfmpegFailed(if err_text.is_empty() {
            format!("ffmpeg exited with status {status}")
        } else {
            err_text
        }));
    }
    Ok(())
}

fn build_video_filter(settings: &VideoSettings) -> Option<String> {
    let mut filters = Vec::new();
    match settings.resolution {
        VideoResolution::Original => {}
        VideoResolution::Custom => {
            if let (Some(w), Some(h)) = (settings.custom_width, settings.custom_height) {
                filters.push(format!(
                    "scale=trunc(min(iw\\,{w})/2)*2:trunc(min(ih\\,{h})/2)*2"
                ));
            } else if let Some(w) = settings.custom_width {
                filters.push(format!("scale=trunc(min(iw\\,{w})/2)*2:-2"));
            } else if let Some(h) = settings.custom_height {
                filters.push(format!("scale=-2:trunc(min(ih\\,{h})/2)*2"));
            }
        }
        other => {
            if let Some(max_h) = other.max_height() {
                filters.push(format!("scale=-2:'min({max_h},ih)'"));
            }
        }
    }
    if let Some(fps) = settings.fps.value() {
        filters.push(format!("fps={fps}"));
    }
    if filters.is_empty() {
        None
    } else {
        Some(filters.join(","))
    }
}

fn push_audio_args(args: &mut Vec<String>, codec: VideoAudioCodec, bitrate_kbps: u32, ext: &str) {
    match codec {
        VideoAudioCodec::None => {
            args.push("-an".to_string());
        }
        VideoAudioCodec::Copy => {
            args.push("-c:a".to_string());
            args.push("copy".to_string());
        }
        VideoAudioCodec::Aac => {
            let chosen = if ext == "webm" { "libopus" } else { "aac" };
            args.push("-c:a".to_string());
            args.push(chosen.to_string());
            args.push("-b:a".to_string());
            args.push(format!("{}k", bitrate_kbps.max(32)));
        }
        VideoAudioCodec::Opus => {
            args.push("-c:a".to_string());
            args.push("libopus".to_string());
            args.push("-b:a".to_string());
            args.push(format!("{}k", bitrate_kbps.max(24)));
        }
        VideoAudioCodec::Mp3 => {
            let chosen = if ext == "webm" {
                "libopus"
            } else {
                "libmp3lame"
            };
            args.push("-c:a".to_string());
            args.push(chosen.to_string());
            args.push("-b:a".to_string());
            args.push(format!("{}k", bitrate_kbps.max(32)));
        }
        VideoAudioCodec::Flac => {
            let chosen = if ext == "mp4" || ext == "webm" {
                "aac"
            } else {
                "flac"
            };
            args.push("-c:a".to_string());
            args.push(chosen.to_string());
        }
    }
}

pub async fn compress_video<F>(
    input_path: &Path,
    output_path: &Path,
    settings: &VideoSettings,
    cancel_rx: watch::Receiver<bool>,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(f64, String, Option<String>, Option<f64>),
{
    let caps = detect_capabilities();
    let ffmpeg = caps
        .ffmpeg_path
        .as_deref()
        .map(PathBuf::from)
        .ok_or_else(|| {
            CompactorError::FfmpegUnavailable(
                "FFmpeg não encontrado no sistema. Instale o FFmpeg ou defina o caminho nas configurações.".to_string(),
            )
        })?;

    let probe = probe_media(input_path).ok();
    let duration = probe.as_ref().and_then(|p| p.duration_secs);
    let out_ext = output_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "mp4".to_string());

    // Special path: GIF output with optimized palette
    if matches!(settings.codec, VideoCodec::Gif)
        || matches!(settings.container, VideoContainer::Gif)
        || out_ext == "gif"
    {
        let fps = settings.fps.value().unwrap_or(12).min(24);
        let max_w = match settings.resolution {
            VideoResolution::P1080 => 1080,
            VideoResolution::P720 => 720,
            VideoResolution::P480 => 480,
            VideoResolution::P360 => 360,
            VideoResolution::Custom => settings.custom_width.unwrap_or(480),
            _ => 480,
        };
        let vf = format!(
            "fps={fps},scale={max_w}:-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3"
        );
        let args = vec![
            "-i".to_string(),
            input_path.to_string_lossy().to_string(),
            "-vf".to_string(),
            vf,
            output_path.to_string_lossy().to_string(),
        ];
        return run_ffmpeg_with_progress(
            &ffmpeg,
            &args,
            duration,
            0.0,
            1.0,
            "GIF palette",
            cancel_rx,
            &mut on_progress,
        )
        .await;
    }

    let (encoder, chosen_hw) =
        pick_video_encoder(settings.codec, settings.hw_accel, &caps.encoder_flags);

    // Pure remux / stream copy
    if encoder == "copy" {
        let mut args = vec![
            "-i".to_string(),
            input_path.to_string_lossy().to_string(),
            "-c:v".to_string(),
            "copy".to_string(),
        ];
        push_audio_args(
            &mut args,
            settings.audio_codec,
            settings.audio_bitrate_kbps,
            &out_ext,
        );
        if settings.strip_metadata {
            args.push("-map_metadata".to_string());
            args.push("-1".to_string());
        }
        if settings.faststart && (out_ext == "mp4" || out_ext == "mov") {
            args.push("-movflags".to_string());
            args.push("+faststart".to_string());
        }
        args.push(output_path.to_string_lossy().to_string());
        return run_ffmpeg_with_progress(
            &ffmpeg,
            &args,
            duration,
            0.0,
            1.0,
            "Remux (lossless copy)",
            cancel_rx,
            &mut on_progress,
        )
        .await;
    }

    let effective_bitrate_kbps: Option<u32> = match settings.rate_mode {
        VideoRateMode::TargetSizeMb => {
            let dur = duration.unwrap_or(0.0);
            if dur <= 0.1 {
                return Err(CompactorError::InvalidConfig(
                    "Não foi possível detectar a duração do vídeo para o modo Tamanho Alvo."
                        .to_string(),
                ));
            }
            let target_bits = settings.target_size_mb.max(0.2) * 8.0 * 1024.0 * 1024.0 * 0.94;
            let total_kbps = target_bits / dur / 1000.0;
            let audio_kbps = match settings.audio_codec {
                VideoAudioCodec::None => 0.0,
                VideoAudioCodec::Copy => 128.0,
                _ => settings.audio_bitrate_kbps.max(32) as f64,
            };
            let video_kbps = (total_kbps - audio_kbps).max(60.0).round() as u32;
            Some(video_kbps)
        }
        VideoRateMode::BitrateKbps => Some(settings.bitrate_kbps.max(60)),
        _ => None,
    };

    let vf = build_video_filter(settings);
    let can_two_pass = settings.two_pass
        && effective_bitrate_kbps.is_some()
        && matches!(encoder, "libx264" | "libx265" | "libvpx-vp9")
        && chosen_hw == HwAccel::Cpu;

    let build_common_video_args = |args: &mut Vec<String>| {
        if let Some(ref f) = vf {
            args.push("-vf".to_string());
            args.push(f.clone());
        }
        args.push("-c:v".to_string());
        args.push(encoder.to_string());

        match settings.pixel_format {
            VideoPixelFormat::Original => {}
            VideoPixelFormat::Yuv420p => {
                args.push("-pix_fmt".to_string());
                args.push("yuv420p".to_string());
            }
            VideoPixelFormat::Yuv420p10le => {
                if !encoder.contains("amf") && encoder != "libx264" {
                    args.push("-pix_fmt".to_string());
                    args.push("yuv420p10le".to_string());
                } else {
                    args.push("-pix_fmt".to_string());
                    args.push("yuv420p".to_string());
                }
            }
        }

        // Encoder speed preset
        match encoder {
            "libx264" | "libx265" => {
                args.push("-preset".to_string());
                args.push(settings.speed_preset.as_x264_str().to_string());
            }
            "libsvtav1" => {
                args.push("-preset".to_string());
                args.push(settings.speed_preset.as_svtav1_preset().to_string());
            }
            "libvpx-vp9" => {
                args.push("-cpu-used".to_string());
                args.push(settings.speed_preset.as_vpx_cpu_used().to_string());
                args.push("-row-mt".to_string());
                args.push("1".to_string());
            }
            "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => {
                args.push("-preset".to_string());
                args.push("p5".to_string());
            }
            _ => {}
        }

        // Rate control
        if let Some(kbps) = effective_bitrate_kbps {
            args.push("-b:v".to_string());
            args.push(format!("{kbps}k"));
            if chosen_hw != HwAccel::Cpu {
                args.push("-maxrate".to_string());
                args.push(format!("{}k", (kbps as f64 * 1.35) as u32));
                args.push("-bufsize".to_string());
                args.push(format!("{}k", kbps * 2));
            }
        } else if matches!(settings.rate_mode, VideoRateMode::Lossless) {
            match encoder {
                "libx264" => {
                    args.push("-crf".to_string());
                    args.push("0".to_string());
                }
                "libx265" => {
                    args.push("-x265-params".to_string());
                    args.push("lossless=1".to_string());
                }
                "libvpx-vp9" => {
                    args.push("-lossless".to_string());
                    args.push("1".to_string());
                }
                "libsvtav1" => {
                    args.push("-crf".to_string());
                    args.push("0".to_string());
                }
                _ => {
                    args.push("-cq".to_string());
                    args.push("0".to_string());
                }
            }
        } else {
            let crf = settings.crf.min(51);
            match encoder {
                "libx264" | "libx265" | "libsvtav1" => {
                    args.push("-crf".to_string());
                    args.push(crf.to_string());
                }
                "libvpx-vp9" => {
                    args.push("-crf".to_string());
                    args.push(crf.to_string());
                    args.push("-b:v".to_string());
                    args.push("0".to_string());
                }
                "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => {
                    args.push("-rc".to_string());
                    args.push("vbr".to_string());
                    args.push("-cq".to_string());
                    args.push(crf.to_string());
                }
                "h264_qsv" | "hevc_qsv" => {
                    args.push("-global_quality".to_string());
                    args.push(crf.to_string());
                }
                "h264_amf" | "hevc_amf" => {
                    args.push("-rc".to_string());
                    args.push("cqp".to_string());
                    args.push("-qp_i".to_string());
                    args.push(crf.to_string());
                    args.push("-qp_p".to_string());
                    args.push(crf.to_string());
                }
                _ => {
                    args.push("-crf".to_string());
                    args.push(crf.to_string());
                }
            }
        }

        if encoder == "libx265" && (out_ext == "mp4" || out_ext == "mov") {
            args.push("-tag:v".to_string());
            args.push("hvc1".to_string());
        }
    };

    if can_two_pass {
        let passlog = output_path.with_extension("xcompactor_passlog");
        let passlog_str = passlog.to_string_lossy().to_string();
        let null_sink = if cfg!(target_os = "windows") {
            "NUL"
        } else {
            "/dev/null"
        };

        let mut p1 = vec!["-i".to_string(), input_path.to_string_lossy().to_string()];
        build_common_video_args(&mut p1);
        p1.extend([
            "-pass".to_string(),
            "1".to_string(),
            "-passlogfile".to_string(),
            passlog_str.clone(),
            "-an".to_string(),
            "-f".to_string(),
            "null".to_string(),
            null_sink.to_string(),
        ]);

        let p1_res = run_ffmpeg_with_progress(
            &ffmpeg,
            &p1,
            duration,
            0.0,
            0.45,
            "Pass 1/2",
            cancel_rx.clone(),
            &mut on_progress,
        )
        .await;

        if p1_res.is_ok() {
            let mut p2 = vec!["-i".to_string(), input_path.to_string_lossy().to_string()];
            build_common_video_args(&mut p2);
            p2.extend([
                "-pass".to_string(),
                "2".to_string(),
                "-passlogfile".to_string(),
                passlog_str.clone(),
            ]);
            push_audio_args(
                &mut p2,
                settings.audio_codec,
                settings.audio_bitrate_kbps,
                &out_ext,
            );
            if settings.strip_metadata {
                p2.push("-map_metadata".to_string());
                p2.push("-1".to_string());
            }
            if settings.faststart && (out_ext == "mp4" || out_ext == "mov") {
                p2.push("-movflags".to_string());
                p2.push("+faststart".to_string());
            }
            p2.push(output_path.to_string_lossy().to_string());

            let p2_res = run_ffmpeg_with_progress(
                &ffmpeg,
                &p2,
                duration,
                45.0,
                0.55,
                "Pass 2/2",
                cancel_rx,
                &mut on_progress,
            )
            .await;

            // Cleanup passlog files
            for suffix in ["-0.log", "-0.log.mbtree", "-0.log.temp", "-0.log.cutree"] {
                let _ = std::fs::remove_file(format!("{passlog_str}{suffix}"));
            }
            return p2_res;
        }
        for suffix in ["-0.log", "-0.log.mbtree", "-0.log.temp", "-0.log.cutree"] {
            let _ = std::fs::remove_file(format!("{passlog_str}{suffix}"));
        }
        return p1_res;
    }

    let mut args = vec!["-i".to_string(), input_path.to_string_lossy().to_string()];
    build_common_video_args(&mut args);
    push_audio_args(
        &mut args,
        settings.audio_codec,
        settings.audio_bitrate_kbps,
        &out_ext,
    );
    if settings.strip_metadata {
        args.push("-map_metadata".to_string());
        args.push("-1".to_string());
    }
    if settings.faststart && (out_ext == "mp4" || out_ext == "mov") {
        args.push("-movflags".to_string());
        args.push("+faststart".to_string());
    }
    args.push(output_path.to_string_lossy().to_string());

    run_ffmpeg_with_progress(
        &ffmpeg,
        &args,
        duration,
        0.0,
        1.0,
        encoder,
        cancel_rx,
        &mut on_progress,
    )
    .await
}

pub async fn compress_audio<F>(
    input_path: &Path,
    output_path: &Path,
    settings: &AudioSettings,
    cancel_rx: watch::Receiver<bool>,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(f64, String, Option<String>, Option<f64>),
{
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        CompactorError::FfmpegUnavailable(
            "FFmpeg não encontrado para compressão de áudio.".to_string(),
        )
    })?;
    let duration = probe_media(input_path).ok().and_then(|p| p.duration_secs);
    let out_ext = output_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "opus".to_string());

    let mut args = vec![
        "-i".to_string(),
        input_path.to_string_lossy().to_string(),
        "-vn".to_string(),
    ];

    match out_ext.as_str() {
        "opus" => {
            args.extend([
                "-c:a".to_string(),
                "libopus".to_string(),
                "-b:a".to_string(),
                format!("{}k", settings.bitrate_kbps.max(16)),
                "-vbr".to_string(),
                "on".to_string(),
            ]);
        }
        "mp3" => {
            args.extend([
                "-c:a".to_string(),
                "libmp3lame".to_string(),
                "-b:a".to_string(),
                format!("{}k", settings.bitrate_kbps.max(32)),
            ]);
        }
        "m4a" | "aac" => {
            args.extend([
                "-c:a".to_string(),
                "aac".to_string(),
                "-b:a".to_string(),
                format!("{}k", settings.bitrate_kbps.max(32)),
            ]);
        }
        "flac" => {
            args.extend([
                "-c:a".to_string(),
                "flac".to_string(),
                "-compression_level".to_string(),
                settings.flac_level.min(12).to_string(),
            ]);
        }
        "ogg" => {
            args.extend([
                "-c:a".to_string(),
                "libvorbis".to_string(),
                "-b:a".to_string(),
                format!("{}k", settings.bitrate_kbps.max(32)),
            ]);
        }
        "wav" => {
            args.extend(["-c:a".to_string(), "pcm_s16le".to_string()]);
        }
        _ => {
            args.extend([
                "-c:a".to_string(),
                "libopus".to_string(),
                "-b:a".to_string(),
                format!("{}k", settings.bitrate_kbps.max(16)),
            ]);
        }
    }

    match settings.channels {
        AudioChannels::Mono => args.extend(["-ac".to_string(), "1".to_string()]),
        AudioChannels::Stereo => args.extend(["-ac".to_string(), "2".to_string()]),
        AudioChannels::Original => {}
    }

    if let Some(sr) = settings.sample_rate.value() {
        args.extend(["-ar".to_string(), sr.to_string()]);
    }

    if settings.strip_metadata {
        args.extend(["-map_metadata".to_string(), "-1".to_string()]);
    }

    args.push(output_path.to_string_lossy().to_string());

    run_ffmpeg_with_progress(
        &ffmpeg,
        &args,
        duration,
        0.0,
        1.0,
        &format!("Audio ({out_ext})"),
        cancel_rx,
        &mut on_progress,
    )
    .await
}

pub fn encode_webp_lossy_ffmpeg(
    input_png_bytes: &[u8],
    output_path: &Path,
    quality: u8,
) -> Result<()> {
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        CompactorError::FfmpegUnavailable("FFmpeg not available for lossy WebP".to_string())
    })?;
    let tmp_in = output_path.with_extension("xcompactor_in.png");
    std::fs::write(&tmp_in, input_png_bytes)?;

    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&tmp_in)
        .args([
            "-c:v",
            "libwebp",
            "-quality",
            &quality.clamp(1, 100).to_string(),
            "-compression_level",
            "6",
        ])
        .arg(output_path);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let status = cmd.status();
    let _ = std::fs::remove_file(&tmp_in);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(CompactorError::WebP(format!("FFmpeg libwebp failed ({s})"))),
        Err(e) => Err(CompactorError::Io(e)),
    }
}
