//! "send report": the user's description, optionally a read-only dump of their
//! Logitech devices and the newest crash log, saved locally and sent to the
//! project's Discord webhook (set at build time, never in the repo).
use crate::device::Mouse;
use crate::hid::{enumerate, Hidpp};
use crate::onboard::{crc_ok, Onboard};
use std::path::PathBuf;

pub const ISSUES_URL: &str = "https://github.com/ocigtogalgto/logi-quit/issues";
pub const MAX_TEXT: usize = 4000;

/// Webhook baked in by the release build from a GitHub secret; absent in local builds.
pub fn webhook() -> Option<&'static str> {
    option_env!("OPENLOGI_REPORT_WEBHOOK").filter(|s| s.starts_with("https://discord.com/api/webhooks/"))
}

pub struct Report {
    pub description: String,
    pub device_data: Option<String>,
    pub log: Option<(String, String)>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

/// Bytes 1-4 of the firmware info are the number of this one mouse.
fn without_serial(r: &[u8]) -> Vec<u8> {
    let mut r = r.to_vec();
    r[1..5].fill(0);
    r
}

/// The profile's name is text the user may have typed (bytes 160-207).
fn without_name(sector: u16, d: &[u8]) -> Vec<u8> {
    let mut d = d.to_vec();
    if sector != 0 && sector != 0x0100 && d.len() > 210 {
        d[160..208].fill(0);
    }
    d
}

fn raw(out: &mut String, h: &Hidpp, label: &str, feat: u16, func: u8, p: &[u8]) {
    let r = match h.call(feat, func, p) {
        Ok(r) => hex(&r),
        Err(e) => format!("ERR {e}"),
    };
    out.push_str(&format!("  {label:<34}{r}\n"));
}

/// Read-only dump of every Logitech device: ids, features, firmware, battery,
/// dpi, polling rate, controls, hits and the onboard profiles. Writes nothing.
pub fn device_dump() -> String {
    let mut s = format!("logi quit {} device report\n\n", env!("CARGO_PKG_VERSION"));
    match enumerate() {
        Ok(list) => {
            s.push_str(&format!("logitech hid++ interfaces: {}\n", list.len()));
            for i in &list {
                let u: Vec<String> = i.paths.iter().map(|(_, u)| format!("{u:04x}")).collect();
                s.push_str(&format!("  046d:{:04x} {:?} {} usages {}\n", i.pid, i.kind, i.name, u.join(",")));
            }
        }
        Err(e) => s.push_str(&format!("couldn't list devices: {e}\n")),
    }
    let mice = match Mouse::open_all() {
        Ok(m) => m,
        Err(e) => {
            s.push_str(&format!("\nno mouse answered: {e}\n"));
            return s;
        }
    };
    for m in &mice {
        let h = &m.h;
        s.push_str(&format!("\n---- {} (device {:02x}, {}) ----\n", m.name(), h.devnum, m.link));
        if let Ok((a, b)) = h.ping() {
            s.push_str(&format!("hid++ {a}.{b}\n"));
        }
        if let Ok(r) = h.call(0x0001, 0, &[]) {
            s.push_str(&format!("features: {}\n", r[0]));
            for i in 1..=r[0] {
                if let Ok(f) = h.call(0x0001, 1, &[i]) {
                    s.push_str(&format!("  {i:02x}  {:02x}{:02x}  flags {:02x} v{}\n", f[0], f[1], f[2], f[3]));
                }
            }
        }
        if let Ok(r) = h.call(0x0003, 0, &[]) {
            s.push_str(&format!("firmware info (without the serial number): {}\n", hex(&without_serial(&r))));
            for i in 0..r[0].min(8) {
                raw(&mut s, h, &format!("firmware entity {i}"), 0x0003, 1, &[i]);
            }
        }
        for (f, func, label) in [(0x1004u16, 0u8, "unified battery caps"), (0x1004, 1, "unified battery"), (0x1000, 0, "battery")] {
            if h.has(f) {
                raw(&mut s, h, label, f, func, &[]);
            }
        }
        if h.has(0x2201) {
            raw(&mut s, h, "dpi sensors", 0x2201, 0, &[]);
            for p in 0..3u8 {
                raw(&mut s, h, &format!("dpi list {p}"), 0x2201, 1, &[0, 0, p]);
            }
            raw(&mut s, h, "dpi now", 0x2201, 2, &[0]);
        }
        if h.has(0x2202) {
            raw(&mut s, h, "ext dpi caps", 0x2202, 1, &[0]);
            for p in 0..3u8 {
                raw(&mut s, h, &format!("ext dpi list {p}"), 0x2202, 2, &[0, 0, p]);
            }
            raw(&mut s, h, "ext dpi now", 0x2202, 5, &[0]);
        }
        if h.has(0x8060) {
            raw(&mut s, h, "rate list", 0x8060, 0, &[]);
            raw(&mut s, h, "rate now", 0x8060, 1, &[]);
        }
        if h.has(0x8061) {
            raw(&mut s, h, "ext rate mask", 0x8061, 1, &[]);
            raw(&mut s, h, "ext rate now", 0x8061, 2, &[]);
        }
        if h.has(0x1B04) {
            if let Ok(r) = h.call(0x1B04, 0, &[]) {
                for i in 0..r[0].min(40) {
                    raw(&mut s, h, &format!("control {i}"), 0x1B04, 1, &[i]);
                }
            }
        }
        if h.has(0x1B0C) {
            raw(&mut s, h, "hits caps", 0x1B0C, 0, &[]);
            for b in 0..3u8 {
                raw(&mut s, h, &format!("hits button {b}"), 0x1B0C, 2, &[b]);
            }
        }
        if let Ok(ob) = Onboard::new(h) {
            raw(&mut s, h, "onboard info", 0x8100, 0, &[]);
            raw(&mut s, h, "onboard mode", 0x8100, 2, &[]);
            raw(&mut s, h, "onboard active", 0x8100, 4, &[]);
            let mut sectors = vec![0u16];
            if let Ok(d) = ob.directory() {
                sectors.extend(d.iter().map(|(sec, _)| *sec).filter(|x| *x < 0x100));
            }
            sectors.extend([0x0100, 0x0101]);
            sectors.dedup();
            for sec in sectors {
                match ob.read_sector(sec) {
                    Ok(d) => {
                        s.push_str(&format!("  sector {sec:04x} crc {} (name left out)\n", if crc_ok(&d) { "ok" } else { "bad" }));
                        for (i, c) in without_name(sec, &d).chunks(16).enumerate() {
                            s.push_str(&format!("    {:03}: {}\n", i * 16, hex(c)));
                        }
                    }
                    Err(e) => s.push_str(&format!("  sector {sec:04x}: ERR {e}\n")),
                }
            }
        }
    }
    s
}

/// Everything in one text file, kept even when sending works.
pub fn save(r: &Report) -> std::io::Result<PathBuf> {
    let dir = crate::config::dir().join("reports");
    let mut s = format!("== description ==\n{}\n", r.description);
    if let Some(d) = &r.device_data {
        s.push_str(&format!("\n== device data ==\n{d}\n"));
    }
    if let Some((name, l)) = &r.log {
        s.push_str(&format!("\n== {name} ==\n{l}\n"));
    }
    crate::config::write_new(&dir, &format!("report-{}", crate::config::stamp()), "txt", &s)
}

/// Body for Discord: no ping can ever go out, user text only as a file.
pub fn payload_json() -> String {
    format!(
        "{{\"content\":\"report from logi quit {}\",\"allowed_mentions\":{{\"parse\":[]}}}}",
        env!("CARGO_PKG_VERSION")
    )
}

pub fn multipart(r: &Report, boundary: &str) -> Vec<u8> {
    let mut files: Vec<(String, String)> = vec![("description.txt".into(), r.description.clone())];
    if let Some(d) = &r.device_data {
        files.push(("device-data.txt".into(), d.clone()));
    }
    if let Some((name, l)) = &r.log {
        files.push((name.clone(), l.clone()));
    }
    let mut b = Vec::new();
    b.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{}\r\n", payload_json()).bytes());
    for (i, (name, body)) in files.iter().enumerate() {
        b.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"files[{i}]\"; filename=\"{name}\"\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n").bytes());
        b.extend(body.as_bytes());
        b.extend(b"\r\n");
    }
    b.extend(format!("--{boundary}--\r\n").bytes());
    b
}

#[cfg(windows)]
pub fn send(r: &Report) -> Result<(), String> {
    let url = webhook().ok_or("sending isn't set up in this copy of logi quit")?;
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(std::sync::Arc::new(tls))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!("LogiQuit/", env!("CARGO_PKG_VERSION")))
        .build();
    let boundary = format!("logiquit{}", crate::config::stamp().replace('-', ""));
    let body = multipart(r, &boundary);
    for attempt in 0..2 {
        let res = agent
            .post(url)
            .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .send_bytes(&body);
        match res {
            Ok(_) => return Ok(()),
            Err(ureq::Error::Status(429, resp)) if attempt == 0 => {
                let wait = resp.header("Retry-After").and_then(|v| v.parse::<f64>().ok()).unwrap_or(2.0).clamp(0.5, 10.0);
                std::thread::sleep(std::time::Duration::from_millis((wait * 1000.0) as u64));
            }
            Err(ureq::Error::Status(code, _)) => {
                return Err(if code == 404 || code == 401 {
                    "the report address has changed (this copy is out of date)".into()
                } else if code == 429 {
                    "too many reports are being sent right now".into()
                } else {
                    format!("the server answered {code}")
                })
            }
            // not the whole error: its text has the address in it, which is a secret
            Err(e) => return Err(format!("no connection ({})", e.kind())),
        }
    }
    Err("too many reports are being sent right now".into())
}

#[cfg(not(windows))]
pub fn send(_r: &Report) -> Result<(), String> {
    Err("sending only works on windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_serial_and_no_name() {
        assert_eq!(without_serial(&[1, 0xAA, 0xBB, 0xCC, 0xDD, 0, 6, 0x40]), [1, 0, 0, 0, 0, 0, 6, 0x40]);
        let d = without_name(1, &[7; 255]);
        assert!(d[160..208].iter().all(|b| *b == 0) && d[..160].iter().chain(&d[208..]).all(|b| *b == 7));
        assert_eq!(without_name(0, &[7; 255]), [7; 255]);
        let _w = crate::fake::world(vec![crate::fake::dev("ALPHA", 0xAB, 8, &[800])]);
        let dump = device_dump();
        assert!(dump.contains("ALPHA") && dump.contains("sector 0001 crc ok"));
        let line = dump.lines().find(|l| l.starts_with("firmware info")).unwrap();
        assert!(!line.contains("ab"), "{line}");
    }

    #[test]
    fn no_pings_and_text_only_in_files() {
        let r = Report { description: "@everyone hi".into(), device_data: None, log: None };
        let p = payload_json();
        assert!(p.contains("\"allowed_mentions\":{\"parse\":[]}"));
        assert!(!p.contains("everyone"));
        let body = String::from_utf8(multipart(&r, "b")).unwrap();
        assert!(body.contains("filename=\"description.txt\""));
        assert!(body.ends_with("--b--\r\n"));
    }
}
