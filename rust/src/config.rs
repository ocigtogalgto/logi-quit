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

/// The app was called Open Logi up to v0.1.2. Copy its settings and backups that aren't here yet,
/// so "restore backup" still lists them. The old folder is left as it is.
pub fn copy_from_old_name() {
    let new = dir();
    copy_missing(&new.with_file_name("OpenLogi"), &new);
}

fn copy_missing(old: &std::path::Path, new: &std::path::Path) {
    let mut files = vec![PathBuf::from("settings-rs.json")];
    if let Ok(rd) = std::fs::read_dir(old.join("backups")) {
        files.extend(rd.flatten().map(|e| PathBuf::from("backups").join(e.file_name())));
    }
    for f in files {
        let to = new.join(&f);
        if to.exists() {
            continue;
        }
        if let Ok(body) = std::fs::read_to_string(old.join(&f)) {
            let _ = write_whole(&to, &body);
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

#[derive(Serialize, Deserialize)]
struct Saved {
    model: String,
    sector: u16,
    data: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    time: u64,
    /// onboard profile format, 0 in files from before v0.1.3
    #[serde(default)]
    format: u8,
    /// other sectors that belong to the profile (its macros)
    #[serde(default)]
    extra: Vec<(u16, String)>,
}

/// Copy of a profile, and the macros it uses, taken before it is overwritten.
pub fn backup(model: &str, format: u8, sector: u16, data: &[u8], extra: &[(u16, Vec<u8>)], tag: &str) -> std::io::Result<()> {
    let t = now();
    let extra = extra.iter().map(|(s, d)| (*s, hex(d))).collect();
    let s = Saved { model: model.into(), sector, data: hex(data), tag: tag.into(), time: t, format, extra };
    write_new(&dir().join("backups"), &format!("profile-{model}-{sector:04X}-{t}-{tag}"), "json", &serde_json::to_string(&s)?)?;
    Ok(())
}

pub struct Backup {
    pub path: PathBuf,
    pub label: String,
    pub sector: u16,
    pub data: Vec<u8>,
    pub format: u8,
    pub extra: Vec<(u16, Vec<u8>)>,
}

/// Backups of this mouse model, newest first.
pub fn backups(model: &str) -> Vec<Backup> {
    let mut out: Vec<(u64, Backup)> = Vec::new();
    let rd = match std::fs::read_dir(dir().join("backups")) {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    for e in rd.flatten() {
        let path = e.path();
        let s: Saved = match std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
            Some(s) => s,
            None => continue,
        };
        if s.model != model {
            continue;
        }
        let extra: Option<Vec<(u16, Vec<u8>)>> = s.extra.iter().map(|(n, d)| Some((*n, unhex(d)?))).collect();
        if let (Some(data), Some(extra)) = (unhex(&s.data), extra) {
            let label = format!("{}  ({})", fmt_time(s.time), if s.tag.is_empty() { "save" } else { &s.tag });
            out.push((s.time, Backup { path, label, sector: s.sector, data, format: s.format, extra }));
        }
    }
    // same second: by when the file was written
    let written = |b: &Backup| b.path.metadata().and_then(|m| m.modified()).ok();
    out.sort_by_cached_key(|(t, b)| std::cmp::Reverse((*t, written(b))));
    out.into_iter().map(|(_, b)| b).collect()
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
    fn files_from_the_old_name() {
        let d = std::env::temp_dir().join(format!("logiquit-rename-{}", std::process::id()));
        let (old, new) = (d.join("OpenLogi"), d.join("LogiQuit"));
        copy_missing(&old, &new);
        assert!(!new.exists(), "nothing to copy, nothing made");
        std::fs::create_dir_all(old.join("backups")).unwrap();
        std::fs::write(old.join("settings-rs.json"), "old").unwrap();
        std::fs::write(old.join("backups/a.json"), "a").unwrap();
        std::fs::write(old.join("backups/b.json"), "b").unwrap();
        std::fs::create_dir_all(new.join("backups")).unwrap();
        std::fs::write(new.join("backups/b.json"), "newer").unwrap();
        copy_missing(&old, &new);
        let read = |p: &str| std::fs::read_to_string(new.join(p)).unwrap();
        assert_eq!((read("settings-rs.json"), read("backups/a.json"), read("backups/b.json")), ("old".into(), "a".into(), "newer".into()));
        assert!(old.join("backups/a.json").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn time_and_hex() {
        assert_eq!(fmt_time(0), "1970-01-01 00:00 utc");
        assert_eq!(fmt_time(1797379200), "2026-12-16 00:00 utc");
        assert_eq!(unhex(&hex(&[0, 0xab, 0xff])), Some(vec![0, 0xab, 0xff]));
        assert_eq!(unhex("aé1"), None); // used to crash the app
    }
}
