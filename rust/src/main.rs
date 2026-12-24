#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod config;
mod crash;
mod device;
#[cfg(any(test, feature = "fake"))]
mod fake;
mod hid;
mod macros;
mod onboard;
mod report;
mod software;

const TITLE: &str = "logi quit";
const SIZE: [f32; 2] = [600.0, 780.0];
const MIN_SIZE: [f32; 2] = [540.0, 560.0];
/// Draw without the graphics card. Used automatically when OpenGL doesn't work.
const SOFTWARE: &str = "--software";
/// Passes the OpenGL error on to the second try, for the log if that fails too.
const GL_ERROR: &str = "LOGIQUIT_GL_ERROR";

fn main() {
    crash::install_panic_hook();
    config::copy_from_old_name();
    if std::env::args().any(|a| a == SOFTWARE) {
        if let Err(e) = software::run() {
            let gl = std::env::var(GL_ERROR).map(|g| format!("\n\nwith the graphics card: {g}")).unwrap_or_default();
            crash::report(&format!("{e}{gl}"));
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
        let again = std::env::current_exe().and_then(|p| std::process::Command::new(p).arg(SOFTWARE).env(GL_ERROR, e.to_string()).spawn());
        if let Err(s) = again {
            crash::report(&format!("the window couldn't be opened: {e}\n\nstarting without the graphics card failed too: {s}"));
        }
    }
}
