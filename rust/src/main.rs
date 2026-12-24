#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod config;
mod crash;
mod device;
mod hid;
mod onboard;
mod report;
mod software;

const TITLE: &str = "open logi";
const SIZE: [f32; 2] = [600.0, 780.0];
const MIN_SIZE: [f32; 2] = [540.0, 560.0];
/// Draw without the graphics card. Used automatically when OpenGL doesn't work.
const SOFTWARE: &str = "--software";

fn main() {
    crash::install_panic_hook();
    if std::env::args().any(|a| a == SOFTWARE) {
        if let Err(e) = software::run() {
            crash::report(&format!("the window couldn't be opened, even without the graphics card: {e}"));
        }
        return;
    }
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size(SIZE)
            .with_min_inner_size(MIN_SIZE),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(TITLE, opts, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx))))) {
        // no usable OpenGL (old or missing graphics driver, remote desktop, virtual machine).
        // only one event loop is allowed per process, so start again in software mode
        let again = std::env::current_exe().and_then(|p| std::process::Command::new(p).arg(SOFTWARE).spawn());
        if let Err(s) = again {
            crash::report(&format!("the window couldn't be opened: {e}\n\nstarting without the graphics card failed too: {s}"));
        }
    }
}
