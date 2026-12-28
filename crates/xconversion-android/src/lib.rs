mod app;
#[cfg(target_os = "android")]
mod platform_android;
mod theme;

pub use app::XConversionMobileApp;

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    platform_android::set_app(app.clone());
    platform_android::set_light_system_bars(false);

    let options = eframe::NativeOptions {
        android_app: Some(app),
        viewport: eframe::egui::ViewportBuilder::default().with_title("XConversion"),
        ..Default::default()
    };

    let _ = eframe::run_native(
        "XConversion",
        options,
        Box::new(|cc| Ok(Box::new(XConversionMobileApp::new(cc)))),
    );
}
