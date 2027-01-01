#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod app;
mod overlay;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("RustFPS — Frame Monitor")
            .with_inner_size([1080.0, 820.0])
            .with_min_inner_size([880.0, 680.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RustFPS",
        options,
        Box::new(|_| Ok(Box::<app::RustFpsApp>::default())),
    )
}
