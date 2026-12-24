use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// last stages typed for each mouse, used only when its profile can't be read
    pub stages: std::collections::HashMap<String, Vec<u16>>,
    pub mouse: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config { stages: Default::default(), mouse: None }
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("LogiQuit")
}

/// The app was called Open Logi up to v0.1.2. Take over its settings the first time.
pub fn copy_from_old_name() {
    let (new, old) = (dir().join("settings-rs.json"), dir().with_file_name("OpenLogi").join("settings-rs.json"));
    if !new.exists() {
        if let Ok(body) = std::fs::read_to_string(old) {
            let _ = write_whole(&new, &body);
        }
    }
}

pub fn load() -> Config {
    let p = dir().join("settings-rs.json");
    let mut c: Config = std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    for v in c.stages.values_mut() {
        v.resize(5, 0);
    }
    c
}

/// Write a file so that a crash halfway can't leave a damaged one.
fn write_whole(path: &std::path::Path, body: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)
}

pub fn save(c: &Config) {
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = write_whole(&dir().join("settings-rs.json"), &s);
    }
}

/// Create a new file, never replacing one: "name.ext", then "name-2.ext", "name-3.ext"...
pub fn write_new(dir: &std::path::Path, name: &str, ext: &str, body: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    let mut n = 1;
    loop {
        let path = dir.join(if n == 1 { format!("{name}.{ext}") } else { format!("{name}-{n}.{ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                return match f.write_all(body.as_bytes()).and_then(|_| f.sync_all()) {
                    Ok(()) => Ok(path),
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        Err(e)
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// "2026-12-16-093005" for file names
pub fn stamp() -> String {
    let t = now();
    format!("{}{:02}", fmt_time(t).replace(' ', "-").replace(':', "").replace("-utc", ""), t % 60)
}

/// "2026-12-16 09:30 utc"
pub fn fmt_time(t: u64) -> String {
    let days = (t / 86400) as i64;
    let (h, m) = ((t % 86400) / 3600, (t % 3600) / 60);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if mo <= 2 { 1 } else { 0 };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02} utc")
}

/// One sector a save is about to change.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub sector: u16,
    pub old: Vec<u8>,
    pub new: Vec<u8>,
}

fn pending_path(unit: &str) -> PathBuf {
    dir().join(format!("unfinished-save-{unit}.json"))
}

/// Written before a save touches the mouse and removed when it is done, so a save that was cut
/// off can be repaired. `unit` is one physical mouse, not just its model.
pub fn set_pending(unit: &str, changes: &[Change]) -> std::io::Result<()> {
    let list: Vec<(u16, String, String)> = changes.iter().map(|c| (c.sector, hex(&c.old), hex(&c.new))).collect();
    write_whole(&pending_path(unit), &serde_json::to_string(&list)?)
}

pub fn pending(unit: &str) -> Option<Vec<Change>> {
    let list: Vec<(u16, String, String)> = serde_json::from_str(&std::fs::read_to_string(pending_path(unit)).ok()?).ok()?;
    list.iter().map(|(sector, o, n)| Some(Change { sector: *sector, old: unhex(o)?, new: unhex(n)? })).collect()
}

pub fn clear_pending(unit: &str) {
    let _ = std::fs::remove_file(pending_path(unit));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_and_hex() {
        assert_eq!(fmt_time(0), "1970-01-01 00:00 utc");
        assert_eq!(fmt_time(1797379200), "2026-12-16 00:00 utc");
        assert_eq!(unhex(&hex(&[0, 0xab, 0xff])), Some(vec![0, 0xab, 0xff]));
        assert_eq!(unhex("aé1"), None); // used to crash the app
    }
}
