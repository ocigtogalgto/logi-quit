//! What happens when the app can't start or crashes: a message box that offers to
//! write a log file, and tells the user exactly where it was saved.
use std::path::PathBuf;

const TITLE: &str = "open logi";

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!(" ({}:{})", l.file(), l.line())).unwrap_or_default();
        let p = info.payload();
        let msg = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".into());
        report(&format!("crash: {msg}{loc}"));
    }));
}

/// Tell the user what went wrong and offer a log file.
pub fn report(what: &str) {
    let q = format!(
        "open logi ran into a problem and has to close.\n\n{what}\n\n\
         do you want to create a log file you can attach to a report?"
    );
    if ask(&q) {
        match write_log(what) {
            Ok(p) => tell(&format!(
                "the log file was saved here:\n\n{}\n\nattach it when you send a report \
                 (the report button in the app, or Report.bat).",
                p.display()
            )),
            Err(e) => tell(&format!("the log file couldn't be written: {e}")),
        }
    }
}

pub fn logs_dir() -> PathBuf {
    crate::config::dir().join("logs")
}

/// Newest log file, for the report tool to offer.
pub fn newest_log() -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(logs_dir()).ok()?.flatten().map(|e| e.path()).collect();
    v.sort();
    v.pop()
}

fn write_log(what: &str) -> std::io::Result<PathBuf> {
    let dir = logs_dir();
    std::fs::create_dir_all(&dir)?;
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let stamp = crate::config::fmt_time(t).replace(' ', "-").replace(':', "").replace("-utc", "");
    let path = dir.join(format!("openlogi-{stamp}.log"));
    let mut s = String::new();
    s.push_str(&format!("open logi {}\n", env!("CARGO_PKG_VERSION")));
    s.push_str(&format!("time: {}\n", crate::config::fmt_time(t)));
    s.push_str(&format!("windows: {}\n", windows_version()));
    s.push_str(&format!("problem: {what}\n\nlogitech devices (usb ids only):\n"));
    match crate::hid::enumerate() {
        Ok(list) if !list.is_empty() => {
            for i in list {
                let usages: Vec<String> = i.paths.iter().map(|(_, u)| format!("{u:04x}")).collect();
                s.push_str(&format!("  046d:{:04x} {:?} usages {}\n", i.pid, i.kind, usages.join(",")));
            }
        }
        Ok(_) => s.push_str("  none found\n"),
        Err(e) => s.push_str(&format!("  couldn't list: {e}\n")),
    }
    std::fs::write(&path, s)?;
    Ok(path)
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    #[repr(C)]
    pub struct OsVer {
        pub size: u32,
        pub major: u32,
        pub minor: u32,
        pub build: u32,
        pub platform: u32,
        pub csd: [u16; 128],
    }
    #[link(name = "user32")]
    extern "system" {
        pub fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    #[link(name = "ntdll")]
    extern "system" {
        pub fn RtlGetVersion(v: *mut OsVer) -> i32;
    }
    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(windows)]
fn ask(text: &str) -> bool {
    // MB_YESNO | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST
    let r = unsafe {
        win::MessageBoxW(std::ptr::null_mut(), win::wide(text).as_ptr(), win::wide(TITLE).as_ptr(), 0x4 | 0x10 | 0x10000 | 0x40000)
    };
    r == 6
}

#[cfg(windows)]
fn tell(text: &str) {
    unsafe {
        win::MessageBoxW(std::ptr::null_mut(), win::wide(text).as_ptr(), win::wide(TITLE).as_ptr(), 0x40 | 0x10000 | 0x40000);
    }
}

#[cfg(windows)]
fn windows_version() -> String {
    let mut v = win::OsVer { size: std::mem::size_of::<win::OsVer>() as u32, major: 0, minor: 0, build: 0, platform: 0, csd: [0; 128] };
    if unsafe { win::RtlGetVersion(&mut v) } == 0 {
        format!("{}.{}.{}", v.major, v.minor, v.build)
    } else {
        "unknown".into()
    }
}

#[cfg(not(windows))]
fn ask(text: &str) -> bool {
    eprintln!("{TITLE}: {text}");
    false
}

#[cfg(not(windows))]
fn tell(text: &str) {
    eprintln!("{TITLE}: {text}");
}

#[cfg(not(windows))]
fn windows_version() -> String {
    std::env::consts::OS.into()
}
