#![cfg(target_os = "android")]

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use jni::objects::{JIntArray, JObject, JObjectArray, JString, JValue};
use jni::sys::jobject;
use jni::JavaVM;
use winit::platform::android::activity::AndroidApp;

static ANDROID_APP: OnceLock<Mutex<Option<AndroidApp>>> = OnceLock::new();

fn app_slot() -> &'static Mutex<Option<AndroidApp>> {
    ANDROID_APP.get_or_init(|| Mutex::new(None))
}

pub fn set_app(app: AndroidApp) {
    if let Ok(mut guard) = app_slot().lock() {
        *guard = Some(app);
    }
}

fn with_app<R>(f: impl FnOnce(&AndroidApp) -> R) -> Option<R> {
    let guard = app_slot().lock().ok()?;
    guard.as_ref().map(f)
}

fn with_activity<R>(
    app: &AndroidApp,
    f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<R>,
) -> Option<R> {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let raw = app.activity_as_ptr() as jobject;
    let activity = unsafe { JObject::from_raw(raw) };
    f(&mut env, &activity).ok()
}

pub fn internal_data_dir() -> Option<PathBuf> {
    with_app(|app| app.internal_data_path()).flatten()
}

pub fn native_lib_dir() -> Option<PathBuf> {
    with_app(|app| {
        with_activity(app, |env, activity| -> jni::errors::Result<Option<PathBuf>> {
            let value = env.call_method(activity, "getNativeLibDir", "()Ljava/lang/String;", &[])?;
            let obj = value.l()?;
            if obj.as_raw().is_null() {
                return Ok(None);
            }
            let s = JString::from(obj);
            let text: String = env.get_string(&s)?.into();
            if text.is_empty() {
                Ok(None)
            } else {
                Ok(Some(PathBuf::from(text)))
            }
        })
    })
    .flatten()
    .flatten()
}

/// Extracts bundled Termux FFmpeg shared libraries (preserving Unix symlinks),
/// sets `LD_LIBRARY_PATH`, and registers `libffmpeg.so` with `xcompactor-core`.
pub fn setup_bundled_ffmpeg() -> Result<(PathBuf, PathBuf), String> {
    let native_dir = native_lib_dir().ok_or_else(|| "nativeLibraryDir indisponivel".to_string())?;
    let ffmpeg = native_dir.join("libffmpeg.so");
    let ffprobe = native_dir.join("libffprobe.so");
    if !ffmpeg.is_file() || !ffprobe.is_file() {
        return Err("FFmpeg embarcado ausente no APK".into());
    }

    let lib_zip = native_dir.join("libffmpeg.zip.so");
    let base = internal_data_dir().unwrap_or_else(|| std::env::temp_dir().join("xconversion"));
    let libs_root = base.join("ffmpeg_libs");

    if lib_zip.is_file() {
        let zip_len = std::fs::metadata(&lib_zip).map(|m| m.len()).unwrap_or(0);
        let version_str = zip_len.to_string();
        let marker = libs_root.join(".version");
        let up_to_date = std::fs::read_to_string(&marker)
            .ok()
            .as_deref()
            == Some(version_str.as_str());

        if !up_to_date {
            let _ = std::fs::remove_dir_all(&libs_root);
            std::fs::create_dir_all(&libs_root)
                .map_err(|e| format!("Falha ao criar pasta de libs FFmpeg: {e}"))?;

            let file = std::fs::File::open(&lib_zip)
                .map_err(|e| format!("Falha ao abrir libffmpeg.zip.so: {e}"))?;
            let mut archive = zip::ZipArchive::new(file)
                .map_err(|e| format!("Falha ao ler libffmpeg.zip.so: {e}"))?;

            for i in 0..archive.len() {
                let mut entry = archive
                    .by_index(i)
                    .map_err(|e| format!("Falha ao ler entrada #{i} do FFmpeg: {e}"))?;
                let raw_name = entry.name().to_string();
                if raw_name.is_empty() || raw_name.contains("..") {
                    continue;
                }
                let rel = raw_name.trim_start_matches('/');
                if rel.is_empty() {
                    continue;
                }
                let dest = libs_root.join(rel);

                if entry.is_dir() {
                    std::fs::create_dir_all(&dest)
                        .map_err(|e| format!("Falha ao criar diretorio {}: {e}", dest.display()))?;
                    continue;
                }

                let is_symlink = entry
                    .unix_mode()
                    .is_some_and(|m| (m & 0o170000) == 0o120000);
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| {
                        format!("Falha ao criar diretorio {}: {e}", parent.display())
                    })?;
                }
                if is_symlink {
                    use std::io::Read;
                    let mut target = String::new();
                    entry
                        .read_to_string(&mut target)
                        .map_err(|e| format!("Falha ao ler symlink {rel}: {e}"))?;
                    let _ = std::fs::remove_file(&dest);
                    std::os::unix::fs::symlink(target.trim(), &dest).map_err(|e| {
                        format!("Falha ao criar symlink {}: {e}", dest.display())
                    })?;
                } else {
                    let mut out = std::fs::File::create(&dest)
                        .map_err(|e| format!("Falha ao criar {}: {e}", dest.display()))?;
                    std::io::copy(&mut entry, &mut out)
                        .map_err(|e| format!("Falha ao extrair {}: {e}", dest.display()))?;
                }
            }

            std::fs::write(&marker, version_str)
                .map_err(|e| format!("Falha ao gravar marcador FFmpeg: {e}"))?;
        }
    }

    let mut ld_parts: Vec<String> = Vec::new();
    let usr_lib = libs_root.join("usr").join("lib");
    if usr_lib.is_dir() {
        ld_parts.push(usr_lib.to_string_lossy().into_owned());
    }
    ld_parts.push(native_dir.to_string_lossy().into_owned());
    if let Ok(existing) = std::env::var("LD_LIBRARY_PATH") {
        if !existing.is_empty() {
            ld_parts.push(existing);
        }
    }
    std::env::set_var("LD_LIBRARY_PATH", ld_parts.join(":"));
    xcompactor_core::set_custom_ffmpeg_path(Some(ffmpeg.to_string_lossy().into_owned()));

    Ok((ffmpeg, ffprobe))
}

pub fn pick_files() {
    with_app(|app| {
        with_activity(app, |env, activity| {
            env.call_method(activity, "pickFiles", "()V", &[])?;
            Ok(())
        });
    });
}

pub fn take_picked_files() -> Vec<PathBuf> {
    with_app(|app| {
        with_activity(app, |env, activity| -> jni::errors::Result<Vec<PathBuf>> {
            let value =
                env.call_method(activity, "takePickedFiles", "()[Ljava/lang/String;", &[])?;
            let obj = value.l()?;
            if obj.as_raw().is_null() {
                return Ok(Vec::new());
            }
            let arr = JObjectArray::from(obj);
            let len = env.get_array_length(&arr)?;
            let mut out = Vec::new();
            for i in 0..len {
                let elem = env.get_object_array_element(&arr, i)?;
                if elem.as_raw().is_null() {
                    continue;
                }
                let s = JString::from(elem);
                let text: String = env.get_string(&s)?.into();
                if !text.is_empty() {
                    out.push(PathBuf::from(text));
                }
            }
            Ok(out)
        })
    })
    .flatten()
    .unwrap_or_default()
}

pub fn is_picker_active() -> bool {
    with_app(|app| {
        with_activity(app, |env, activity| {
            let value = env.call_method(activity, "isPickerActive", "()Z", &[])?;
            Ok(value.z()?)
        })
    })
    .flatten()
    .unwrap_or(false)
}

/// Safe-area insets as `[left, top, right, bottom]` in dp.
pub fn insets_dp() -> [f32; 4] {
    with_app(|app| {
        with_activity(app, |env, activity| -> jni::errors::Result<[f32; 4]> {
            let value = env.call_method(activity, "getInsetsDp", "()[I", &[])?;
            let obj = value.l()?;
            if obj.as_raw().is_null() {
                return Ok([0.0; 4]);
            }
            let arr = JIntArray::from(obj);
            let mut buf = [0i32; 4];
            env.get_int_array_region(&arr, 0, &mut buf)?;
            Ok([buf[0] as f32, buf[1] as f32, buf[2] as f32, buf[3] as f32])
        })
    })
    .flatten()
    .unwrap_or([0.0; 4])
}

pub fn set_light_system_bars(light: bool) {
    with_app(|app| {
        with_activity(app, |env, activity| {
            env.call_method(
                activity,
                "setLightSystemBars",
                "(Z)V",
                &[JValue::Bool(light as u8)],
            )?;
            Ok(())
        });
    });
}

pub fn export_to_downloads(src: &str, display_name: &str) -> Option<String> {
    with_app(|app| {
        with_activity(
            app,
            |env, activity| -> jni::errors::Result<Option<String>> {
                let src_obj: JObject = env.new_string(src)?.into();
                let name_obj: JObject = env.new_string(display_name)?.into();
                let value = env.call_method(
                    activity,
                    "exportToDownloads",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(&src_obj), JValue::Object(&name_obj)],
                )?;
                let obj = value.l()?;
                if obj.as_raw().is_null() {
                    return Ok(None);
                }
                let s = JString::from(obj);
                let text: String = env.get_string(&s)?.into();
                if text.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(text))
                }
            },
        )
    })
    .flatten()
    .flatten()
}

pub fn open_downloads() {
    with_app(|app| {
        with_activity(app, |env, activity| {
            env.call_method(activity, "openDownloads", "()V", &[])?;
            Ok(())
        });
    });
}

pub fn system_language() -> Option<String> {
    with_app(|app| {
        with_activity(app, |env, activity| -> jni::errors::Result<Option<String>> {
            let value =
                env.call_method(activity, "getSystemLanguage", "()Ljava/lang/String;", &[])?;
            let obj = value.l()?;
            if obj.as_raw().is_null() {
                return Ok(None);
            }
            let s = JString::from(obj);
            let text: String = env.get_string(&s)?.into();
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        })
    })
    .flatten()
    .flatten()
}
