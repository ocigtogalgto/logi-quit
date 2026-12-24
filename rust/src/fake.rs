//! Two simulated mice on one receiver, for the tests and for trying the window without hardware
//! (`cargo run --features fake`). Never part of a release.
use crate::hid::{Iface, Kind, Res, Transport};
use crate::onboard::{crc_ok, with_crc};
use std::collections::HashMap;
use std::sync::{mpsc::channel, Mutex, MutexGuard};
use std::time::Duration;

pub struct Dev {
    pub name: &'static str,
    pub on: bool,
    /// 0x0005 device type, 3 = mouse
    pub kind: u8,
    pub unit: u8,
    pub model: u16,
    pub format: u8,
    pub mem: HashMap<u16, Vec<u8>>,
    pub active: u8,
    pub mode: u8,
    pub dpi: u16,
    pub battery: bool,
    /// live hits values, left and right; None = no such feature
    pub hits: Option<[[u8; 3]; 2]>,
    /// refuse this feature and function with error 5
    pub fail: Option<(u16, u8)>,
    /// go to sleep after this many more pieces of a memory write
    pub die_after: Option<u32>,
    /// don't answer this many pings
    pub deaf: u32,
    /// also send another program's error for every request
    pub noise: bool,
    pub writes: Vec<u16>,
    buf: (u16, usize, Vec<u8>),
}

pub static DEVS: Mutex<Vec<Dev>> = Mutex::new(vec![]);

pub fn devs() -> MutexGuard<'static, Vec<Dev>> {
    let mut g = DEVS.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_empty() {
        reset(&mut g);
    }
    g
}

const F: [u16; 9] = [0, 1, 3, 5, 0x1004, 0x2201, 0x8060, 0x8100, 0x1B0C];
pub const SIZE: usize = 255;

/// A profile with five mouse buttons and the given stages.
pub fn profile(format: u8, dpis: &[u16]) -> Vec<u8> {
    let mut s = vec![0xFFu8; SIZE];
    let wide = format >= 6;
    s[..4].copy_from_slice(if wide { &[3, 3, 0, 0] } else { &[1, 0, 0, 0] });
    for i in 0..5 {
        let v = dpis.get(i).copied().unwrap_or(0);
        if wide {
            let [a, b] = v.to_le_bytes();
            s[4 + 5 * i..9 + 5 * i].copy_from_slice(&[a, b, a, b, 2]);
        } else {
            s[3 + 2 * i..5 + 2 * i].copy_from_slice(&(if v == 0 { 0xFFFF } else { v }).to_le_bytes());
        }
    }
    if format == 8 {
        s[0x26..0x2C].copy_from_slice(&[0x14, 0x08, 0x0C, 0x14, 0x08, 0x0C]);
    }
    for o in if wide { [48, 112] } else { [32, 96] } {
        for (i, m) in [1u8, 2, 4, 8, 16].iter().enumerate() {
            s[o + 4 * i..o + 4 * i + 4].copy_from_slice(&[0x80, 1, 0, *m]);
        }
    }
    with_crc(&mut s);
    s
}

pub fn dev(name: &'static str, unit: u8, format: u8, dpis: &[u16]) -> Dev {
    let mut dir = vec![0xFFu8; SIZE];
    dir[..8].copy_from_slice(&[0, 1, 1, 0xFF, 0, 2, 0, 0xFF]);
    with_crc(&mut dir);
    let mut mem: HashMap<u16, Vec<u8>> = (3..16).map(|s| (s, vec![if format == 2 { 0 } else { 0xFF }; SIZE])).collect();
    mem.extend([(0, dir), (1, profile(format, dpis)), (2, profile(format, &[800])), (0x101, profile(format, &[800, 1600]))]);
    Dev {
        name, on: true, kind: 3, unit, model: 0x4F00 + format as u16, format, mem, active: 1, mode: 1, dpi: dpis[0], battery: true,
        hits: (format == 8).then_some([[0x14, 0x08, 0x0C]; 2]), fail: None, die_after: None, deaf: 0, noise: false, writes: vec![], buf: (0, 0, vec![]),
    }
}

fn reset(g: &mut Vec<Dev>) {
    let f = std::env::var("FAKE_FORMAT").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    let mut b = dev("BETA", 2, 5, &[400, 500, 600]);
    b.battery = false;
    *g = vec![dev("ALPHA", 1, f, &[800, 1600, 3200]), b];
}

/// One test at a time, each with fresh mice and an empty appdata folder.
#[cfg(test)]
pub fn world(mice: Vec<Dev>) -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("logiquit-test-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::env::set_var("APPDATA", &d);
    crate::onboard::UNFINISHED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *DEVS.lock().unwrap_or_else(|e| e.into_inner()) = mice;
    g
}

fn answer(d: &mut Dev, f: u16, func: u8, p: &[u8]) -> Result<[u8; 16], u8> {
    if d.fail == Some((f, func)) {
        return Err(5);
    }
    let mut o = [0u8; 16];
    let sector = u16::from_be_bytes([p[0], p[1]]);
    match (f, func) {
        (0, 0) => {
            let missing = (sector == 0x1004 && !d.battery) || (sector == 0x1B0C && d.hits.is_none());
            o[0] = if missing { 0 } else { F.iter().position(|x| *x == sector).unwrap_or(0) as u8 };
        }
        (0, 1) => (o[0], o[2]) = (4, p[2]),
        (3, 0) => {
            o[4] = d.unit;
            o[7..9].copy_from_slice(&d.model.to_be_bytes());
        }
        (5, 0) => o[0] = d.name.len() as u8,
        (5, 1) => o[..d.name.len()].copy_from_slice(d.name.as_bytes()),
        (5, 2) => o[0] = d.kind,
        (0x1004, 1) => o[0] = 77,
        (0x2201, 1) => o[1..7].copy_from_slice(&[0, 100, 0xE0, 50, 0x64, 0]),
        (0x2201, 2) => o[1..3].copy_from_slice(&d.dpi.to_be_bytes()),
        (0x2201, 3) => d.dpi = u16::from_be_bytes([p[1], p[2]]),
        (0x8060, 0) => o[0] = 0b1000_1011,
        (0x8100, 0) => o[..9].copy_from_slice(&[1, d.format, 1, 2, 1, 5, 16, 0, SIZE as u8]),
        (0x8100, 1) => d.mode = p[0],
        (0x8100, 2) => o[0] = d.mode,
        (0x8100, 3) => {
            d.active = p[1];
            // the mouse loads the profile: its hits settings replace the live ones
            if let (Some(h), Some(m)) = (&mut d.hits, d.mem.get(&(p[1] as u16))) {
                for i in 0..2 {
                    h[i].copy_from_slice(&m[0x26 + 3 * i..0x29 + 3 * i]);
                }
            }
        }
        (0x8100, 4) => o[1] = d.active,
        (0x8100, 5) => {
            let at = u16::from_be_bytes([p[2], p[3]]) as usize;
            o.copy_from_slice(d.mem.get(&sector).and_then(|m| m.get(at..at + 16)).ok_or(2u8)?);
        }
        (0x8100, 6) => {
            if !d.mem.contains_key(&sector) || sector >= 0x100 {
                return Err(2);
            }
            d.buf = (sector, u16::from_be_bytes([p[4], p[5]]) as usize, vec![]);
        }
        (0x8100, 7) => {
            // worst case: the memory changes right away, not only at the end
            let at = d.buf.2.len();
            d.buf.2.extend_from_slice(&p[..16]);
            let m = d.mem.get_mut(&d.buf.0).unwrap();
            for (i, b) in p[..16].iter().enumerate().filter(|(i, _)| at + i < SIZE) {
                m[at + i] = *b;
            }
        }
        (0x8100, 8) => {
            let (s, n, data) = (d.buf.0, d.buf.1, &d.buf.2);
            if n != SIZE || data.len() < n || !crc_ok(&data[..n]) {
                return Err(4);
            }
            d.writes.push(s);
        }
        (0x8100, 12) => {
            let st = crate::onboard::parse_stages(d.format, &d.mem[&1]);
            d.dpi = st.get(p[0] as usize).copied().filter(|v| *v > 0 && d.mode == 1).ok_or(2u8)?;
        }
        (0x1B0C, 0) => o[..5].copy_from_slice(&[0, 3, 0x28, 0x14, 0x14]),
        (0x1B0C, 1) => d.hits.as_mut().unwrap()[p[0] as usize].copy_from_slice(&p[1..4]),
        (0x1B0C, 2) => o[1..4].copy_from_slice(d.hits.unwrap().get(p[0] as usize).ok_or(2u8)?),
        _ => return Err(7),
    }
    Ok(o)
}

pub fn enumerate() -> Res<Vec<Iface>> {
    Ok(vec![Iface { pid: 0xC547, kind: Kind::Receiver, name: "fake".into(), paths: vec![] }])
}

pub fn open() -> Transport {
    let (wtx, wrx) = channel::<Vec<u8>>();
    let (tx, rx) = channel();
    let slow = std::env::var("FAKE_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    std::thread::spawn(move || {
        while let Ok(m) = wrx.recv() {
            std::thread::sleep(Duration::from_millis(slow));
            let mut g = devs();
            let (n, idx, func) = (m[1], m[2], m[3] >> 4);
            let f = F.get(idx as usize).copied().unwrap_or(0xFFFF);
            let mut r = vec![0x11, n, idx, m[3]];
            match g.get_mut((n as usize).wrapping_sub(1)) {
                Some(d) if d.on => {
                    if d.noise {
                        let _ = tx.send(vec![0x10, n, 0x8F, idx, (func << 4) | 1, 9, 0]);
                    }
                    if (f, func) == (0, 1) && d.deaf > 0 {
                        d.deaf -= 1;
                        continue;
                    }
                    if (f, func) == (0x8100, 7) {
                        if let Some(left) = &mut d.die_after {
                            if *left == 0 {
                                d.on = false;
                                let _ = tx.send(vec![0x10, n, 0x8F, idx, m[3], 9, 0]);
                                continue;
                            }
                            *left -= 1;
                        }
                    }
                    match answer(d, f, func, &m[4..]) {
                        Ok(o) => r.extend(o),
                        Err(c) => {
                            r = vec![0x11, n, 0xFF, idx, m[3], c];
                            r.resize(20, 0);
                        }
                    }
                }
                _ => r = vec![0x10, n, 0x8F, idx, m[3], 8, 0],
            }
            drop(g);
            if tx.send(r).is_err() {
                return;
            }
        }
    });
    Transport::from_channels(wtx, rx)
}
