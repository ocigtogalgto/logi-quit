use crate::config::{self, Backup, Change};
use crate::device::ident;
use crate::hid::{err, Error, Hidpp, Res};
use crate::macros::{self, Macro, Support};
use std::collections::BTreeSet;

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
    // numpad, the extra key of european keyboards, menu (HID usage tables, keyboard page)
    for (n, c) in [("numlock", 0x53u8), ("numdiv", 0x54), ("nummult", 0x55), ("numminus", 0x56), ("numplus", 0x57),
                   ("numenter", 0x58), ("num0", 0x62), ("numdot", 0x63), ("iso", 0x64), ("menu", 0x65)] {
        v.push((n.to_string(), c));
    }
    for i in 1..=9u8 {
        v.push((format!("num{i}"), 0x59 + i - 1));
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
        } else if let Some(c) = keys.iter().find(|(n, _)| n == p).map(|(_, c)| *c)
            .or_else(|| u8::from_str_radix(p.strip_prefix("key")?, 16).ok().filter(|c| *c > 3))
        {
            if key != 0 {
                return Err("only one non-modifier key is allowed".into());
            }
            key = c;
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
    /// a macro in the mouse's memory: sector, offset
    Macro(u16, u16),
    Other([u8; 4]),
}

/// What to put on a button.
#[derive(Clone, Debug, PartialEq)]
pub enum Assign {
    Action(Action),
    NewMacro(Macro),
}

impl Action {
    pub fn decode(r: &[u8]) -> Action {
        let v = ((r[2] as u16) << 8) | r[3] as u16;
        if r[..4] == [0xFF; 4] {
            return Action::Disabled;
        }
        if let Some((sector, at)) = macros::pointer(r) {
            return Action::Macro(sector, at as u16);
        }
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
            Action::Macro(s, at) => [(s >> 8) as u8, s as u8, (at >> 8) as u8, at as u8],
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
            Action::Macro(..) => "macro".into(),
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
                match u16::from_le_bytes([d[o], d[o + 1]]) {
                    0xFFFF => 0,
                    v => v,
                }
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

/// Erased or never written: nothing but FF before the checksum, or all 00 (seen on G502 HEROs).
pub fn is_empty(d: &[u8]) -> bool {
    d.iter().all(|b| *b == 0) || d[..d.len() - 2].iter().all(|b| *b == 0xFF)
}

/// What to write to undo a change. The mouse refuses a sector without a good checksum, so an empty
/// one becomes FF + checksum; one that was already damaged can't go back, so the change is finished.
fn undone(c: &Change) -> Vec<u8> {
    if crc_ok(&c.old) {
        c.old.clone()
    } else if is_empty(&c.old) {
        let mut d = vec![0xFF; c.old.len()];
        with_crc(&mut d);
        d
    } else {
        c.new.clone()
    }
}

pub struct Onboard<'a> {
    h: &'a Hidpp,
    pub memory: u8,
    pub format: u8,
    pub macro_format: u8,
    pub profiles: u16,
    pub buttons: usize,
    pub sectors: u16,
    pub sector_size: usize,
}

impl<'a> Onboard<'a> {
    pub fn new(h: &'a Hidpp) -> Res<Onboard<'a>> {
        let r = h.call(F_ONBOARD, 0, &[])?;
        Ok(Onboard {
            h, memory: r[0], format: r[1], macro_format: r[2], profiles: r[3] as u16, buttons: r[5] as usize,
            sectors: r[6] as u16, sector_size: ((r[7] as usize) << 8) | r[8] as usize,
        })
    }

    pub fn layout(&self) -> Res<(usize, usize)> {
        match (self.memory, self.format) {
            // 7 (PRO X 2 SUPERLIGHT): same places as 8, reverselogitech (MIT, a4d6ad9) README
            // "Profile layout", written and read back there on a real mouse
            (1, 7 | 8) if self.fits(48, 112) => Ok((48, 112)),
            (1, 1..=5) if self.fits(32, 96) => Ok((32, 96)),
            _ => err(9, format!("onboard profile format {} is not supported", self.format)),
        }
    }

    /// The button count and sector size come from the mouse; everything below indexes with them.
    fn fits(&self, main: usize, shift: usize) -> bool {
        self.buttons <= 16 && main + 4 * self.buttons <= shift && (208..=1024).contains(&self.sector_size)
    }

    pub fn macro_support(&self) -> Support {
        macros::support(self.memory, self.macro_format, self.format)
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
    fn one_based(&self) -> Res<Option<bool>> {
        let models = match ident(self.h)? { Some((m, _)) => m, None => return Ok(None) };
        if models.iter().any(|m| ONE_BASED_MODELS.contains(m)) {
            return Ok(Some(true));
        }
        if models.iter().any(|m| ZERO_BASED_MODELS.contains(m)) {
            return Ok(Some(false));
        }
        Ok(None)
    }

    pub fn active_sector(&self) -> Res<u16> {
        let d = self.directory()?;
        let raw = self.h.call(F_ONBOARD, 4, &[])?[1] as i32;
        let limit = self.sectors.min(0x100);
        let ok = |i: i32| i >= 0 && (i as usize) < d.len() && d[i as usize].1 != 0 && d[i as usize].0 >= 1 && d[i as usize].0 < limit;
        let one = self.one_based()?.unwrap_or(self.format >= 6);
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

    /// Every button must hold a record we know and at least one a click, key or function; otherwise
    /// the layout is a wrong guess for this mouse. 00/01 = play macro, 10/11 = stop it, 20 = stop all
    /// (Solaar ButtonBehavior), 8x = key or click, 9x = function, FF = off.
    fn known_buttons(&self, d: &[u8]) -> bool {
        let Ok((off, _)) = self.layout() else { return false };
        let recs: Vec<&[u8]> = (0..self.buttons).map(|i| &d[off + 4 * i..off + 4 * i + 4]).collect();
        recs.iter().all(|r| matches!(r[0], 0 | 1 | 0x10 | 0x11 | 0x20 | 0x80..=0x9F) || **r == [0xFF; 4]) && recs.iter().any(|r| matches!(r[0] >> 4, 8 | 9))
    }

    /// Read the active profile, change it, write it back with a backup, verify, roll back on failure.
    pub fn patch(&self, tag: &str, f: &mut dyn FnMut(&mut Vec<u8>) -> Result<(), String>) -> Res<u16> {
        let (sector, old) = self.read_active()?;
        let mut new = old.clone();
        f(&mut new).map_err(|e| Error::Hidpp(3, e))?;
        with_crc(&mut new);
        self.commit(tag, vec![Change { sector, old, new }])?;
        Ok(sector)
    }

    /// The active profile, only if it is safe to change.
    fn read_active(&self) -> Res<(u16, Vec<u8>)> {
        self.layout()?;
        let sector = self.active_sector()?;
        if sector < 1 || sector >= self.sectors.min(0x100) {
            return err(3, format!("refusing to write sector {sector:04x}"));
        }
        let old = self.read_sector(sector)?;
        if old.len() != self.sector_size || !crc_ok(&old) {
            return err(3, "the profile on the mouse is damaged (wrong checksum). use 'restore backup'");
        }
        if !self.known_buttons(&old) {
            return err(3, "profile layout not recognised, nothing written");
        }
        Ok((sector, old))
    }

    /// Write sectors in order (the profile last) as one step: backup first, then a note on disk
    /// so a cut-off save can be repaired, then write, verify, and put everything back on failure.
    fn commit(&self, tag: &str, changes: Vec<Change>) -> Res<()> {
        let profile = changes.last().expect("a save has a profile").clone();
        let todo: Vec<Change> = changes.into_iter().filter(|c| c.old != c.new).collect();
        let (model, unit) = self.key()?;
        if !todo.is_empty() {
            let mut extra = self.macro_sectors(&profile.old)?;
            extra.extend(todo.iter().filter(|c| c.sector != profile.sector).map(|c| (c.sector, c.old.clone())));
            let disk = |e: std::io::Error| Error::Hidpp(3, format!("couldn't write the backup file ({}), so the mouse wasn't touched", e.kind()));
            config::backup(&model, self.format, profile.sector, &profile.old, &extra, tag).map_err(disk)?;
            if let Some(u) = &unit {
                config::set_pending(u, &todo).map_err(disk)?;
            }
            for c in &todo {
                if let Err(e) = self.write_verified(c.sector, &c.new) {
                    return match self.put_back(&todo) {
                        Ok(()) => {
                            unit.iter().for_each(|u| config::clear_pending(u));
                            let _ = self.reload(profile.sector);
                            err(6, format!("{e}. your previous settings were put back"))
                        }
                        Err(_) => err(6, format!("{e}. your previous settings couldn't be put back yet: {}", if unit.is_some() {
                            "that happens when the mouse reconnects, or use 'restore backup'"
                        } else {
                            "use 'restore backup'"
                        })),
                    };
                }
            }
            unit.iter().for_each(|u| config::clear_pending(u));
        }
        match self.reload(profile.sector) {
            Err(e) if !todo.is_empty() => err(6, format!("it is stored, but the mouse didn't start using it ({e}). turn the mouse off and on")),
            r => r,
        }
    }

    /// Undo a save: the profile first, so it never points to a macro that is being replaced.
    fn put_back(&self, changes: &[Change]) -> Res<()> {
        for c in changes.iter().rev() {
            if self.read_sector(c.sector)? != c.old {
                self.write_verified(c.sector, &undone(c))?;
            }
        }
        Ok(())
    }

    /// Finish or undo a save that was cut off (mouse gone, app closed, power lost).
    /// Returns true if something had to be put back.
    pub fn repair(&self) -> Res<bool> {
        let Some(unit) = self.key()?.1 else { return Ok(false) };
        let Some(changes) = config::pending(&unit) else { return Ok(false) };
        if changes.is_empty() || changes.iter().any(|c| c.old.len() != self.sector_size || c.sector < 1 || c.sector >= self.sectors.min(0x100)) {
            config::clear_pending(&unit);
            return Ok(false);
        }
        let mut now = Vec::new();
        for c in &changes {
            now.push(self.read_sector(c.sector)?);
        }
        let all = |f: fn(&Change) -> &Vec<u8>| changes.iter().zip(&now).all(|(c, n)| n == f(c));
        let mut fixed = false;
        if !all(|c| &c.new) && !all(|c| &c.old) {
            // a sector with good data we didn't write means somebody saved again since: keep that
            let foreign = changes.iter().zip(&now).any(|(c, n)| crc_ok(n) && *n != c.old && *n != c.new);
            let undo: Vec<Change> = changes.iter().zip(&now).filter(|(_, n)| !foreign || !crc_ok(n)).map(|(c, _)| c.clone()).collect();
            self.put_back(&undo)?;
            self.reload(changes.last().unwrap().sector)?;
            fixed = !undo.is_empty();
        }
        config::clear_pending(&unit);
        Ok(fixed)
    }

    /// Write a sector and read it back; up to 3 attempts.
    pub fn write_verified(&self, sector: u16, data: &[u8]) -> Res<()> {
        let mut last = Error::NoReply;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            match self.write_raw(sector, data).and_then(|_| self.read_sector(sector)) {
                Ok(back) if back == data => return Ok(()),
                Ok(_) => last = Error::Hidpp(4, "write did not verify".into()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Names for the files on disk: the model for backups, this one mouse for an unfinished save
    /// (None if the mouse doesn't say which one it is).
    pub fn key(&self) -> Res<(String, Option<String>)> {
        Ok(match ident(self.h)? {
            Some((ids, unit)) if !ids.is_empty() => {
                let model = ids.iter().map(|m| format!("{m:04x}")).collect::<Vec<_>>().join("-");
                let one = (unit != 0).then(|| format!("{model}-{unit:08x}"));
                (model, one)
            }
            _ => ("unknown".into(), None),
        })
    }

    /// Button records of a profile, both layers.
    fn pointers(&self, d: &[u8]) -> Vec<(u16, usize)> {
        let Ok((main, shift)) = self.layout() else { return vec![] };
        let n = if self.format >= 6 { 12 } else { 16 };
        [main, shift].iter().flat_map(|o| (0..n).map(move |i| o + 4 * i)).filter_map(|o| macros::pointer(&d[o..o + 4])).collect()
    }

    /// The macro sectors a profile uses, with their contents.
    fn macro_sectors(&self, profile: &[u8]) -> Res<Vec<(u16, Vec<u8>)>> {
        let mut used = BTreeSet::new();
        for p in self.pointers(profile) {
            macros::sectors_used(&mut |s| self.read_sector(s), p, &mut used)?;
        }
        let mut out = Vec::new();
        for s in used {
            match self.read_sector(s) {
                Ok(d) => out.push((s, d)),
                Err(Error::Hidpp(..)) => {} // points outside the mouse's memory
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Sectors no macro may be written to: the directory, every profile, and every macro a profile
    /// uses. `skip`: a profile that is about to be replaced, its macros don't count.
    /// The bool is false if some macro couldn't be followed, so the list may be incomplete.
    fn used_sectors(&self, skip: Option<u16>) -> Res<(BTreeSet<u16>, bool)> {
        let dir = self.directory()?;
        let mut used: BTreeSet<u16> = (0..=self.profiles).chain(dir.iter().map(|(s, _)| *s)).collect();
        let mut sure = true;
        for (s, _) in dir {
            if Some(s) == skip {
                continue;
            }
            let d = match self.read_sector(s) {
                Ok(d) => d,
                Err(Error::Hidpp(2, _)) => continue, // never written (seen on the G305)
                Err(e) => return Err(e),
            };
            for p in self.pointers(&d) {
                sure &= macros::sectors_used(&mut |s| self.read_sector(s), p, &mut used)?;
            }
        }
        Ok((used, sure))
    }

    /// `need` sectors for new macros, with what is in them now: empty ones first, then ones that
    /// hold a macro no button uses any more.
    fn free_sectors(&self, need: usize) -> Res<Vec<(u16, Vec<u8>)>> {
        let (used, sure) = self.used_sectors(None)?;
        let (mut empty, mut old) = (Vec::new(), Vec::new());
        for s in (1..self.sectors.min(0x100)).filter(|s| !used.contains(s)) {
            if empty.len() == need {
                break;
            }
            let d = match self.read_sector(s) {
                Ok(d) => d,
                Err(Error::Hidpp(..)) => continue,
                Err(e) => return Err(e),
            };
            if is_empty(&d) {
                empty.push((s, d));
            } else if sure && crc_ok(&d) && macros::sectors_used(&mut |n| if n == s { Ok(d.clone()) } else { err(2, "") }, (s, 0), &mut BTreeSet::new())? {
                old.push((s, d));
            }
        }
        empty.extend(old);
        if empty.len() < need {
            return err(3, "there is no free place for a macro in the mouse's memory. remove a macro from another button or profile first");
        }
        empty.truncate(need);
        Ok(empty)
    }

    /// Write a backup back, with the macros it used, checking everything first.
    pub fn restore(&self, b: &Backup) -> Res<()> {
        self.layout()?;
        if b.data.len() != self.sector_size || !crc_ok(&b.data) {
            return err(3, "that backup is damaged, nothing written");
        }
        if b.format != 0 && b.format != self.format {
            return err(3, "that backup is from a different kind of mouse, nothing written");
        }
        if !self.directory()?.iter().any(|(s, _)| *s == b.sector) || b.sector < 1 || b.sector >= self.sectors.min(0x100) {
            return err(3, "that backup is for a profile slot this mouse doesn't have");
        }
        if !self.known_buttons(&b.data) {
            return err(3, "that backup doesn't look like a profile for this mouse");
        }
        let mut need = BTreeSet::new();
        for p in self.pointers(&b.data) {
            macros::sectors_used(&mut macros::from_list(&b.extra), p, &mut need)?;
        }
        let mut changes = Vec::new();
        let mut used = None;
        for (s, d) in b.extra.iter().filter(|(s, _)| need.contains(s)) {
            if d.len() != self.sector_size || !crc_ok(d) || *s < 1 || *s >= self.sectors.min(0x100) {
                return err(3, "a macro in that backup is damaged, nothing written");
            }
            let old = self.read_sector(*s)?;
            if old == *d {
                continue;
            }
            if used.is_none() {
                used = Some(self.used_sectors(Some(b.sector))?);
            }
            let (taken, sure) = used.as_ref().unwrap();
            if taken.contains(s) || !sure {
                return err(3, "another profile now uses the place of a macro in that backup, nothing written");
            }
            changes.push(Change { sector: *s, old, new: d.clone() });
        }
        changes.push(Change { sector: b.sector, old: self.read_sector(b.sector)?, new: b.data.clone() });
        self.commit("before-restore", changes)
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

    /// The macro behind each button; None where there is none or it can't be shown.
    pub fn read_macros(&self, buttons: &[Action]) -> Res<Vec<Option<Macro>>> {
        buttons.iter().map(|a| match a {
            Action::Macro(s, at) => macros::decode(&mut |s| self.read_sector(s), (*s, *at as usize)),
            _ => Ok(None),
        }).collect()
    }

    /// Change buttons. New macros go to free sectors and are checked there before the profile that
    /// points to them is written, so a cut-off save leaves the old buttons and macros working.
    pub fn set_buttons(&self, assign: &[(usize, Assign)]) -> Res<u16> {
        let (off, shift) = self.layout()?;
        if let Some((i, _)) = assign.iter().find(|(i, _)| *i >= self.buttons) {
            return err(3, format!("no button {}", i + 1));
        }
        let (sector, old) = self.read_active()?;
        let news: Vec<&Macro> = assign.iter().filter_map(|(_, a)| match a { Assign::NewMacro(m) => Some(m), _ => None }).collect();
        let data = news.iter().map(|m| m.sector(self.sector_size, self.macro_support())).collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::Hidpp(3, e))?;
        let free = if data.is_empty() { vec![] } else { self.free_sectors(data.len())? };
        let mut changes: Vec<Change> = free.into_iter().zip(data).map(|((sector, old), new)| Change { sector, old, new }).collect();
        let mut place = changes.iter().map(|c| c.sector).collect::<Vec<_>>().into_iter();
        let mut new = old.clone();
        for (i, a) in assign {
            let rec = match a {
                Assign::Action(a) => a.encode(),
                Assign::NewMacro(_) => Action::Macro(place.next().unwrap(), 0).encode(),
            };
            let (x, y) = (off + 4 * i, shift + 4 * i);
            if new[y..y + 4] == new[x..x + 4] {
                new[y..y + 4].copy_from_slice(&rec);
            }
            new[x..x + 4].copy_from_slice(&rec);
        }
        with_crc(&mut new);
        changes.push(Change { sector, old, new });
        self.commit("buttons", changes)?;
        Ok(sector)
    }

    /// Format 8 keeps the hits settings at 0x26, left then right, in the bytes feature 0x1B0C uses,
    /// and loads them when the mouse starts: G-Lite (MIT, 584433c) docs/superstrike.md line 33;
    /// matches our own dump of a PRO X2 SUPERSTRIKE (tests/superstrike_sectors.json).
    pub fn set_hits(&self, v: [u8; 6]) -> Res<u16> {
        self.patch("hits", &mut |b| {
            let now = &b[0x26..0x2C];
            if now.chunks(3).any(|c| !(1..=10).contains(&(c[0] >> 2)) || c[0] & 3 != 0 || c[1] & 2 != 0 || c[1] >> 2 > 5 || c[2] & 3 != 0 || c[2] >> 2 > 5) {
                return Err("the hits settings in the profile look odd, nothing written".into());
            }
            b[0x26..0x2C].copy_from_slice(&v);
            Ok(())
        })
    }

    /// Switch to a stage saved on the mouse without leaving onboard memory: function 12,
    /// libratbag (MIT, f77322f) src/hidpp20.c line 1804, used for every onboard mouse there.
    pub fn use_stage(&self, i: usize) -> Res<()> {
        self.h.call(F_ONBOARD, 12, &[i as u8]).map(|_| ())
    }

    /// Newer formats keep two polling rates: byte 0 for the receiver, byte 1 for the cable
    /// (OpenMouse docs/logitech-onboard-profiles.md, compared with what G HUB writes).
    fn rate_at(&self) -> usize {
        (self.format >= 6 && self.h.devnum == 0xFF) as usize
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
        Ok(self.rate_hz(d[self.rate_at()]))
    }

    pub fn set_rate(&self, hz: u32) -> Res<u16> {
        let byte = self.rate_byte(hz);
        let at = self.rate_at();
        self.patch("rate", &mut |b| {
            if b[at] > 8 {
                return Err(format!("unexpected rate byte {:#x}", b[at]));
            }
            b[at] = byte;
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
    /// `active`: which of `dpis` (0 = empty) the mouse should start with
    pub fn set_stages(&self, dpis: &[u16], active: usize, lod: Option<u8>) -> Res<u16> {
        let fmt8 = self.format >= 6;
        let mut list: Vec<u16> = dpis.iter().copied().filter(|d| *d > 0).take(5).collect();
        if list.is_empty() {
            return err(3, "enter at least one dpi stage");
        }
        // empty boxes are dropped, so count only the filled ones before it
        let mut start = match dpis.get(active) {
            Some(d) if *d > 0 => dpis[..active].iter().filter(|d| **d > 0).count(),
            _ => 0,
        };
        if fmt8 && start > 0 {
            let a = list.remove(start);
            list.insert(0, a);
            start = 0;
        }
        // stage used while the sniper button is held; libratbag calls it switched_dpi
        let shift_at = if fmt8 { 3 } else { 2 };
        let format = self.format;
        self.patch("dpi", &mut |b| {
            let sniper = parse_stages(format, b).get(b[shift_at] as usize).copied().filter(|d| *d > 0);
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
            b[if fmt8 { 2 } else { 1 }] = start as u8;
            // keep the sniper button on the same dpi, or at least on a stage that exists
            b[shift_at] = list.iter().position(|d| Some(*d) == sniper).unwrap_or((b[shift_at] as usize).min(list.len() - 1)) as u8;
            Ok(())
        })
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
