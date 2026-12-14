use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub dpi_stages: Vec<u16>,
    pub active_stage: usize,
    pub mouse: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config { dpi_stages: vec![400, 800, 1600, 3200, 6400], active_stage: 1, mouse: None }
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("OpenLogi")
}

pub fn load() -> Config {
    let p = dir().join("settings-rs.json");
    let mut c: Config = std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    c.dpi_stages.resize(5, 800);
    c.active_stage = c.active_stage.min(4);
    c
}

pub fn save(c: &Config) {
    let _ = std::fs::create_dir_all(dir());
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = std::fs::write(dir().join("settings-rs.json"), s);
    }
}

pub fn backup(sector: u16, data: &[u8], tag: &str) {
    let d = dir().join("backups");
    let _ = std::fs::create_dir_all(&d);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let hex: String = data.iter().map(|b| format!("{b:02x}")).collect();
    let body = format!("{{\"sector\": {sector}, \"data\": \"{hex}\"}}");
    let _ = std::fs::write(d.join(format!("profile-{sector:04X}-{t}-{tag}.json")), body);
}
