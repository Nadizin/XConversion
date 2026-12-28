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
