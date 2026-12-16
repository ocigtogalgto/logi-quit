#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod config;
mod crash;
mod device;
mod hid;
mod onboard;
mod report;

fn main() {
    crash::install_panic_hook();
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("open logi")
            .with_inner_size([600.0, 780.0])
            .with_min_inner_size([540.0, 560.0]),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("open logi", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc))))) {
        crash::report(&format!(
            "the window couldn't be opened: {e}\n\nthis can happen over remote desktop, in a virtual machine, \
             or with an old or missing graphics driver."
        ));
    }
}
