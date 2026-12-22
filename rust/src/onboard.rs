use crate::hid::{err, Hidpp, Res};

pub const F_ONBOARD: u16 = 0x8100;

/// Models whose "get active profile" answer counts from 1, from libratbag's device files
/// (quirk INDEX_OFFSET; libratbag is MIT licensed). The ones listed after count from 0.
const ONE_BASED_MODELS: &[u16] = &[0xC08B, 0x407F, 0xC08D, 0xC332, 0x4099, 0xC095, 0xC098, 0x409F, 0xC099, 0x4085];
const ZERO_BASED_MODELS: &[u16] = &[
    0x4079, 0xC088, 0x4093, 0xC094, 0xC097, 0xC07E, 0xC08F, 0x405D, 0xC082, 0xC083, 0xC07D, 0x406C,
    0xC096, 0x409D, 0x4086, 0xC090, 0xC087, 0x4070, 0xC081, 0x4053, 0xC091, 0x4087, 0xC086, 0x4067,
    0xC085, 0xC08C, 0xC084, 0xC092, 0xC09D, 0xC07F, 0xC080, 0x4074,
];

pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for b in data {
        crc ^= (*b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

pub fn crc_ok(s: &[u8]) -> bool {
    s.len() > 2 && crc16(&s[..s.len() - 2]) == u16::from_be_bytes([s[s.len() - 2], s[s.len() - 1]])
}

pub fn with_crc(s: &mut [u8]) {
    let n = s.len();
    let c = crc16(&s[..n - 2]).to_be_bytes();
    s[n - 2] = c[0];
    s[n - 1] = c[1];
}

pub const FUNCTIONS: &[(&str, u8)] = &[
    ("wheel tilt left", 0x01), ("wheel tilt right", 0x02), ("dpi up", 0x03), ("dpi down", 0x04),
    ("dpi cycle", 0x05), ("default dpi", 0x06), ("sniper (dpi shift)", 0x07),
    ("next profile", 0x08), ("previous profile", 0x09), ("cycle profile", 0x0A),
    ("g-shift", 0x0B), ("battery status", 0x0C), ("scroll down", 0x10), ("scroll up", 0x11),
];
pub const MOUSE: &[(&str, u16)] =
    &[("left click", 1), ("right click", 2), ("middle click", 4), ("back", 8), ("forward", 0x10)];
pub const MEDIA: &[(&str, u16)] = &[
    ("play / pause", 0xCD), ("next track", 0xB5), ("previous track", 0xB6), ("mute", 0xE2),
    ("volume up", 0xE9), ("volume down", 0xEA),
];
const MODS: &[(&str, u8)] = &[
    ("ctrl", 1), ("shift", 2), ("alt", 4), ("win", 8), ("rctrl", 0x10), ("rshift", 0x20),
    ("ralt", 0x40), ("rwin", 0x80),
];

fn key_table() -> Vec<(String, u8)> {
    let mut v: Vec<(String, u8)> = (0..26u8).map(|i| (((b'a' + i) as char).to_string(), 4 + i)).collect();
    for i in 1..10u8 {
        v.push((i.to_string(), 0x1E + i - 1));
    }
    for (n, c) in [
        ("0", 0x27u8), ("enter", 0x28), ("esc", 0x29), ("backspace", 0x2A), ("tab", 0x2B),
        ("space", 0x2C), ("-", 0x2D), ("=", 0x2E), ("[", 0x2F), ("]", 0x30), ("\\", 0x31),
        (";", 0x33), ("'", 0x34), ("`", 0x35), (",", 0x36), (".", 0x37), ("/", 0x38),
        ("capslock", 0x39), ("printscreen", 0x46), ("scrolllock", 0x47), ("pause", 0x48),
        ("insert", 0x49), ("home", 0x4A), ("pageup", 0x4B), ("delete", 0x4C), ("end", 0x4D),
        ("pagedown", 0x4E), ("right", 0x4F), ("left", 0x50), ("down", 0x51), ("up", 0x52),
    ] {
        v.push((n.to_string(), c));
    }
    for i in 1..=12u8 {
        v.push((format!("f{i}"), 0x3A + i - 1));
    }
    for i in 13..=24u8 {
        v.push((format!("f{i}"), 0x68 + i - 13));
    }
    v
}

pub fn parse_keys(text: &str) -> Result<(u8, u8), String> {
    let keys = key_table();
    let (mut mods, mut key) = (0u8, 0u8);
    let t = text.to_lowercase().replace(' ', "");
    let parts: Vec<&str> = t.split('+').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("no key given".into());
    }
    for p in parts {
        let p = match p {
            "control" => "ctrl", "escape" => "esc", "return" => "enter", "del" => "delete",
            "pgup" => "pageup", "pgdn" => "pagedown", "windows" | "cmd" | "super" => "win",
            "prtsc" => "printscreen", x => x,
        };
        if let Some((_, b)) = MODS.iter().find(|(n, _)| *n == p) {
            mods |= b;
        } else if let Some((_, c)) = keys.iter().find(|(n, _)| n == p) {
            if key != 0 {
                return Err("only one non-modifier key is allowed".into());
            }
            key = *c;
        } else {
            return Err(format!("unknown key '{p}'"));
        }
    }
    Ok((mods, key))
}

pub fn keys_text(mods: u8, key: u8) -> String {
    let mut v: Vec<String> = MODS.iter().filter(|(_, b)| mods & b != 0).map(|(n, _)| n.to_string()).collect();
    if key != 0 {
        v.push(key_table().into_iter().find(|(_, c)| *c == key).map(|(n, _)| n).unwrap_or(format!("key {key:02x}")));
    }
    if v.is_empty() { "nothing".into() } else { v.join("+") }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Mouse(u16),
    Keys(u8, u8),
    Media(u16),
    Function(u8),
    Disabled,
    Other([u8; 4]),
}

impl Action {
    pub fn decode(r: &[u8]) -> Action {
        let v = ((r[2] as u16) << 8) | r[3] as u16;
        if r[0] >> 4 == 8 {
            match r[1] {
                1 => return Action::Mouse(v),
                2 => return Action::Keys(r[2], r[3]),
                3 => return Action::Media(v),
                0 => return Action::Disabled,
                _ => {}
            }
        }
        if r[0] == 0x90 {
            return Action::Function(r[1]);
        }
        Action::Other([r[0], r[1], r[2], r[3]])
    }

    pub fn encode(&self) -> [u8; 4] {
        match *self {
            Action::Mouse(v) => [0x80, 1, (v >> 8) as u8, v as u8],
            Action::Keys(m, k) => [0x80, 2, m, k],
            Action::Media(v) => [0x80, 3, (v >> 8) as u8, v as u8],
            Action::Function(f) => [0x90, f, 0, 0],
            Action::Disabled => [0x80, 0, 0xFF, 0xFF],
            Action::Other(r) => r,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Action::Mouse(v) => MOUSE.iter().find(|(_, c)| c == v).map(|(n, _)| n.to_string())
                .unwrap_or(format!("mouse button {v}")),
            Action::Keys(m, k) => format!("keys: {}", keys_text(*m, *k)),
            Action::Media(v) => MEDIA.iter().find(|(_, c)| c == v).map(|(n, _)| n.to_string())
                .unwrap_or(format!("media {v:04x}")),
            Action::Function(f) => FUNCTIONS.iter().find(|(_, c)| c == f).map(|(n, _)| n.to_string())
                .unwrap_or(format!("function {f:02x}")),
            Action::Disabled => "disabled".into(),
            Action::Other(r) => format!("other ({:02x}{:02x}{:02x}{:02x})", r[0], r[1], r[2], r[3]),
        }
    }

    pub fn button_name(&self, i: usize) -> String {
        match self {
            Action::Mouse(1) => "left click".into(),
            Action::Mouse(2) => "right click".into(),
            Action::Mouse(4) => "middle click".into(),
            Action::Mouse(8) => "back button".into(),
            Action::Mouse(0x10) => "forward button".into(),
            Action::Function(1) => "wheel tilt left".into(),
            Action::Function(2) => "wheel tilt right".into(),
            Action::Function(3) => "dpi up button".into(),
            Action::Function(4) => "dpi down button".into(),
            Action::Function(5) => "dpi button".into(),
            Action::Function(7) => "sniper button".into(),
            Action::Function(8) | Action::Function(0x0A) => "profile button".into(),
            Action::Function(0x0B) => "g-shift button".into(),
            _ => format!("button {}", i + 1),
        }
    }
}

/// DPI stages from a profile sector, 0 = empty slot
pub fn parse_stages(format: u8, d: &[u8]) -> Vec<u16> {
    (0..5)
        .map(|i| {
            if format >= 6 {
                let o = 4 + 5 * i;
                u16::from_le_bytes([d[o], d[o + 1]])
            } else {
                let o = 3 + 2 * i;
                match u16::from_le_bytes([d[o], d[o + 1]]) {
                    0xFFFF => 0,
                    v => v,
                }
            }
        })
        .collect()
}

pub struct Onboard<'a> {
    h: &'a Hidpp,
    pub memory: u8,
    pub format: u8,
    pub buttons: usize,
    pub sectors: u16,
    pub sector_size: usize,
}

impl<'a> Onboard<'a> {
    pub fn new(h: &'a Hidpp) -> Res<Onboard<'a>> {
        let r = h.call(F_ONBOARD, 0, &[])?;
        Ok(Onboard {
            h, memory: r[0], format: r[1], buttons: r[5] as usize, sectors: r[6] as u16,
            sector_size: ((r[7] as usize) << 8) | r[8] as usize,
        })
    }

    pub fn layout(&self) -> Res<(usize, usize)> {
        match (self.memory, self.format) {
            (1, 8) => Ok((48, 112)),
            (1, 1..=5) => Ok((32, 96)),
            _ => err(9, format!("onboard profile format {} is not supported", self.format)),
        }
    }

    pub fn read_sector(&self, sector: u16) -> Res<Vec<u8>> {
        let size = self.sector_size;
        if !(32..=1024).contains(&size) {
            return err(3, "odd sector size");
        }
        let mut out = Vec::with_capacity(size);
        let mut off = 0usize;
        while off + 16 <= size {
            let r = self.h.call(F_ONBOARD, 5, &[(sector >> 8) as u8, sector as u8, (off >> 8) as u8, off as u8])?;
            out.extend_from_slice(&r[..16]);
            off += 16;
        }
        if off < size {
            let at = size - 16;
            let r = self.h.call(F_ONBOARD, 5, &[(sector >> 8) as u8, sector as u8, (at >> 8) as u8, at as u8])?;
            out.extend_from_slice(&r[16 - (size - off)..16]);
        }
        Ok(out)
    }

    pub fn directory(&self) -> Res<Vec<(u16, u8)>> {
        let d = self.read_sector(0)?;
        if !crc_ok(&d) {
            return err(3, "profile directory checksum is wrong");
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i + 4 <= d.len() - 2 {
            let sec = ((d[i] as u16) << 8) | d[i + 1] as u16;
            if sec == 0xFFFF {
                break;
            }
            out.push((sec, d[i + 2]));
            i += 4;
        }
        Ok(out)
    }

    /// Whether "get active profile" counts from 1 on this model (libratbag INDEX_OFFSET list).
    fn one_based(&self) -> Option<bool> {
        let r = self.h.call(0x0003, 0, &[]).ok()?;
        let models: Vec<u16> = [7usize, 9, 11].iter().map(|i| ((r[*i] as u16) << 8) | r[i + 1] as u16).filter(|m| *m != 0).collect();
        if models.iter().any(|m| ONE_BASED_MODELS.contains(m)) {
            return Some(true);
        }
        if models.iter().any(|m| ZERO_BASED_MODELS.contains(m)) {
            return Some(false);
        }
        None
    }

    pub fn active_sector(&self) -> Res<u16> {
        let d = self.directory()?;
        let raw = self.h.call(F_ONBOARD, 4, &[])?[1] as i32;
        let limit = self.sectors.min(0x100);
        let ok = |i: i32| i >= 0 && (i as usize) < d.len() && d[i as usize].1 != 0 && d[i as usize].0 >= 1 && d[i as usize].0 < limit;
        let one = self.one_based().unwrap_or(self.format >= 6);
        let order = if one { [raw - 1, raw] } else { [raw, raw - 1] };
        for i in order {
            if ok(i) {
                return Ok(d[i as usize].0);
            }
        }
        for i in 0..d.len() as i32 {
            if ok(i) {
                return Ok(d[i as usize].0);
            }
        }
        err(3, "no enabled onboard profile")
    }

    fn write_raw(&self, sector: u16, data: &[u8]) -> Res<()> {
        let n = data.len();
        self.h.call(F_ONBOARD, 6, &[(sector >> 8) as u8, sector as u8, 0, 0, (n >> 8) as u8, n as u8])?;
        for chunk in data.chunks(16) {
            let mut c = [0u8; 16];
            c[..chunk.len()].copy_from_slice(chunk);
            self.h.call(F_ONBOARD, 7, &c)?;
        }
        self.h.call(F_ONBOARD, 8, &[])?;
        Ok(())
    }

    pub fn reload(&self, sector: u16) -> Res<()> {
        self.h.call(F_ONBOARD, 1, &[1])?;
        let pos = self.directory()?.iter().position(|(s, _)| *s == sector);
        let pos = match pos {
            Some(p) => p,
            None => return err(3, format!("sector {sector:04x} is not in the profile directory")),
        };
        self.h.call(F_ONBOARD, 3, &[0, (pos + 1) as u8])?;
        Ok(())
    }

    /// Read the active profile, change it, write it back with a backup, verify, roll back on failure.
    pub fn patch(&self, tag: &str, f: &mut dyn FnMut(&mut Vec<u8>) -> Result<(), String>) -> Res<u16> {
        let (off, _) = self.layout()?;
        let sector = self.active_sector()?;
        if sector < 1 || sector >= self.sectors.min(0x100) {
            return err(3, format!("refusing to write sector {sector:04x}"));
        }
        let old = self.read_sector(sector)?;
        if old.len() != self.sector_size || !crc_ok(&old) {
            return err(3, "current profile checksum is wrong; not touching it");
        }
        for i in 0..self.buttons {
            let r = &old[off + 4 * i..off + 4 * i + 4];
            if !(r[0] >> 4 == 8 || r[0] >> 4 == 9 || r == [0xFF; 4]) {
                return err(3, "profile layout not recognised, nothing written");
            }
        }
        let mut new = old.clone();
        f(&mut new).map_err(|e| crate::hid::Error::Hidpp(3, e))?;
        with_crc(&mut new);
        if new == old {
            self.reload(sector)?;
            return Ok(sector);
        }
        let model = self.model_key();
        crate::config::backup(&model, sector, &old, tag);
        if let Err(e) = self.write_verified(sector, &new) {
            return match self.write_verified(sector, &old) {
                Ok(()) => {
                    let _ = self.reload(sector);
                    err(6, format!("save failed ({e}); your previous settings were put back"))
                }
                Err(_) => {
                    crate::config::set_pending(&model, sector, &old);
                    err(6, format!("save failed ({e}) and your previous settings couldn't be put back yet. \
                                   they will be restored when the mouse reconnects, or use 'restore backup'"))
                }
            };
        }
        self.reload(sector)?;
        Ok(sector)
    }

    /// Write a sector and read it back; up to 3 attempts.
    pub fn write_verified(&self, sector: u16, data: &[u8]) -> Res<()> {
        let mut last = crate::hid::Error::NoReply;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            match self.write_raw(sector, data).and_then(|_| self.read_sector(sector)) {
                Ok(back) if back == data => return Ok(()),
                Ok(_) => last = crate::hid::Error::Hidpp(4, "write did not verify".into()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Identifies the mouse model for backups: its model ids from feature 0x0003.
    pub fn model_key(&self) -> String {
        match self.h.call(0x0003, 0, &[]) {
            Ok(r) => {
                let ids: Vec<String> = [7usize, 9, 11]
                    .iter()
                    .map(|i| ((r[*i] as u16) << 8) | r[i + 1] as u16)
                    .filter(|m| *m != 0)
                    .map(|m| format!("{m:04x}"))
                    .collect();
                if ids.is_empty() { "unknown".into() } else { ids.join("-") }
            }
            Err(_) => "unknown".into(),
        }
    }

    /// Write a saved copy of a profile back, checking it first.
    pub fn restore(&self, sector: u16, data: &[u8]) -> Res<()> {
        let (off, _) = self.layout()?;
        if data.len() != self.sector_size || !crc_ok(data) {
            return err(3, "that backup is damaged, nothing written");
        }
        if !self.directory()?.iter().any(|(s, _)| *s == sector) || sector < 1 || sector >= self.sectors.min(0x100) {
            return err(3, "that backup is for a profile slot this mouse doesn't have");
        }
        for i in 0..self.buttons {
            let r = &data[off + 4 * i..off + 4 * i + 4];
            if !(r[0] >> 4 == 8 || r[0] >> 4 == 9 || r == [0xFF; 4]) {
                return err(3, "that backup doesn't look like a profile for this mouse");
            }
        }
        let cur = self.read_sector(sector)?;
        let model = self.model_key();
        crate::config::backup(&model, sector, &cur, "before-restore");
        self.write_verified(sector, data)?;
        self.reload(sector)
    }

    pub fn read_buttons(&self) -> Res<Vec<Action>> {
        let (off, _) = self.layout()?;
        let d = self.read_sector(self.active_sector()?)?;
        Ok((0..self.buttons).map(|i| Action::decode(&d[off + 4 * i..off + 4 * i + 4])).collect())
    }

    pub fn button_names(&self) -> Vec<String> {
        let off = self.layout().map(|l| l.0).unwrap_or(32);
        let rom = self.read_sector(0x0101).unwrap_or_default();
        (0..self.buttons)
            .map(|i| {
                if rom.len() >= off + 4 * i + 4 {
                    Action::decode(&rom[off + 4 * i..off + 4 * i + 4]).button_name(i)
                } else {
                    format!("button {}", i + 1)
                }
            })
            .collect()
    }

    pub fn set_buttons(&self, changes: &[(usize, Action)]) -> Res<u16> {
        let (off, shift) = self.layout()?;
        let n = self.buttons;
        self.patch("buttons", &mut |b| {
            for (i, a) in changes {
                if *i >= n {
                    return Err(format!("no button {}", i + 1));
                }
                let rec = a.encode();
                let (x, y) = (off + 4 * i, shift + 4 * i);
                if b[y..y + 4] == b[x..x + 4] {
                    b[y..y + 4].copy_from_slice(&rec);
                }
                b[x..x + 4].copy_from_slice(&rec);
            }
            Ok(())
        })
    }

    pub fn rate_hz(&self, byte: u8) -> Option<u32> {
        if self.format >= 6 {
            [125, 250, 500, 1000, 2000, 4000, 8000].get(byte as usize).copied()
        } else if (1..=8).contains(&byte) {
            Some(1000 / byte as u32)
        } else {
            None
        }
    }

    pub fn rate_byte(&self, hz: u32) -> u8 {
        if self.format >= 6 {
            [125, 250, 500, 1000, 2000, 4000, 8000].iter().position(|r| *r == hz).unwrap_or(3) as u8
        } else {
            ((1000 + hz / 2) / hz).clamp(1, 8) as u8
        }
    }

    pub fn profile_rate(&self) -> Res<Option<u32>> {
        self.layout()?;
        let d = self.read_sector(self.active_sector()?)?;
        Ok(self.rate_hz(d[0]))
    }

    pub fn set_rate(&self, hz: u32) -> Res<u16> {
        let byte = self.rate_byte(hz);
        self.patch("rate", &mut |b| {
            if b[0] > 8 {
                return Err(format!("unexpected rate byte {:#x}", b[0]));
            }
            b[0] = byte;
            Ok(())
        })
    }

    /// DPI stages of the active profile, 0 = empty slot
    pub fn read_stages(&self) -> Res<Vec<u16>> {
        self.layout()?;
        let d = self.read_sector(self.active_sector()?)?;
        if !crc_ok(&d) {
            return err(3, "profile checksum is wrong");
        }
        Ok(parse_stages(self.format, &d))
    }

    /// format 8: 5 x (X le16, Y le16, LOD) at 4 (mouse always starts on stage 1);
    /// formats 1-5: 5 x le16 at 3, start stage in byte 1
    pub fn set_stages(&self, dpis: &[u16], active: usize, lod: Option<u8>) -> Res<u16> {
        let fmt8 = self.format >= 6;
        let mut list: Vec<u16> = dpis.iter().copied().filter(|d| *d > 0).take(5).collect();
        let mut start = active.min(list.len().saturating_sub(1));
        if fmt8 && start > 0 {
            let a = list.remove(start);
            list.insert(0, a);
            start = 0;
        }
        self.patch("dpi", &mut |b| {
            for i in 0..5 {
                let v = list.get(i).copied().unwrap_or(0);
                if fmt8 {
                    let o = 4 + 5 * i;
                    b[o..o + 4].copy_from_slice(&[v as u8, (v >> 8) as u8, v as u8, (v >> 8) as u8]);
                    if let Some(l) = lod {
                        b[o + 4] = l;
                    }
                } else {
                    let o = 3 + 2 * i;
                    let w = if v == 0 { [0xFF, 0xFF] } else { [v as u8, (v >> 8) as u8] };
                    b[o..o + 2].copy_from_slice(&w);
                }
            }
            if !fmt8 {
                b[1] = start as u8;
            }
            Ok(())
        })
    }

    /// Lift-off distance stored in the active profile (format 8 only).
    pub fn profile_lod(&self) -> Res<Option<u8>> {
        if self.format < 6 {
            return Ok(None);
        }
        self.layout()?;
        let d = self.read_sector(self.active_sector()?)?;
        Ok(d.get(8).copied())
    }

    pub fn set_lod(&self, lod: u8) -> Res<u16> {
        self.patch("lod", &mut |b| {
            for i in 0..5 {
                b[4 + 5 * i + 4] = lod;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stages() {
        // Superstrike factory profile (format 8) and G502 X PLUS profile (format 5), from real dumps
        let f8 = [3u8, 3, 0, 0, 0x20, 3, 0x20, 3, 2, 0xb0, 4, 0xb0, 4, 2, 0x40, 6, 0x40, 6, 2, 0x60, 9, 0x60, 9, 2, 0x80, 0x0c, 0x80, 0x0c, 2, 0, 0, 0];
        assert_eq!(parse_stages(8, &f8), vec![800, 1200, 1600, 2400, 3200]);
        let f5 = [1u8, 2, 0, 0x20, 3, 0xb0, 4, 0x40, 6, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(parse_stages(5, &f5), vec![800, 1200, 1600, 0, 0]);
    }

    #[test]
    fn crc_and_codes() {
        assert_eq!(parse_keys("ctrl+shift+m"), Ok((3, 0x10)));
        assert_eq!(Action::decode(&[0x90, 7, 0, 0]).label(), "sniper (dpi shift)");
        assert_eq!(Action::Keys(3, 0x10).encode(), [0x80, 2, 3, 0x10]);
        let mut s = vec![1u8; 255];
        with_crc(&mut s);
        assert!(crc_ok(&s));
    }
}
