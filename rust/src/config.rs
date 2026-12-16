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
    base.join("OpenLogi")
}

pub fn load() -> Config {
    let p = dir().join("settings-rs.json");
    let mut c: Config = std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    for v in c.stages.values_mut() {
        v.resize(5, 0);
    }
    c
}

pub fn save(c: &Config) {
    let _ = std::fs::create_dir_all(dir());
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = std::fs::write(dir().join("settings-rs.json"), s);
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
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
}

/// Copy of a profile sector taken before it is overwritten.
pub fn backup(model: &str, sector: u16, data: &[u8], tag: &str) {
    let d = dir().join("backups");
    let _ = std::fs::create_dir_all(&d);
    let t = now();
    let s = Saved { model: model.into(), sector, data: hex(data), tag: tag.into(), time: t };
    if let Ok(body) = serde_json::to_string(&s) {
        let _ = std::fs::write(d.join(format!("profile-{model}-{sector:04X}-{t}-{tag}.json")), body);
    }
}

pub struct Backup {
    pub path: PathBuf,
    pub label: String,
    pub sector: u16,
    pub data: Vec<u8>,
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
        if let Some(data) = unhex(&s.data) {
            let label = format!("{}  ({})", fmt_time(s.time), if s.tag.is_empty() { "save" } else { &s.tag });
            out.push((s.time, Backup { path, label, sector: s.sector, data }));
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().map(|(_, b)| b).collect()
}

fn pending_path(model: &str) -> PathBuf {
    dir().join(format!("pending-restore-{model}.json"))
}

/// Remember a profile that still has to be written back after an interrupted save.
pub fn set_pending(model: &str, sector: u16, data: &[u8]) {
    let _ = std::fs::create_dir_all(dir());
    let s = Saved { model: model.into(), sector, data: hex(data), tag: "pending".into(), time: now() };
    if let Ok(body) = serde_json::to_string(&s) {
        let _ = std::fs::write(pending_path(model), body);
    }
}

pub fn pending(model: &str) -> Option<(u16, Vec<u8>)> {
    let s: Saved = serde_json::from_str(&std::fs::read_to_string(pending_path(model)).ok()?).ok()?;
    Some((s.sector, unhex(&s.data)?))
}

pub fn clear_pending(model: &str) {
    let _ = std::fs::remove_file(pending_path(model));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_and_hex() {
        assert_eq!(fmt_time(0), "1970-01-01 00:00 utc");
        assert_eq!(fmt_time(1797379200), "2026-12-16 00:00 utc");
        assert_eq!(unhex(&hex(&[0, 0xab, 0xff])), Some(vec![0, 0xab, 0xff]));
    }
}
