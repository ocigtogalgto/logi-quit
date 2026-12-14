#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod config;
mod device;
mod hid;
mod onboard;

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("open logi")
            .with_inner_size([600.0, 780.0])
            .with_min_inner_size([540.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("open logi", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
