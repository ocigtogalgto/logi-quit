use crate::hid::{err, enumerate, Error, Hidpp, Kind, Res, Transport};
use crate::onboard::{Onboard, F_ONBOARD};
use std::sync::Arc;

const F_FW: u16 = 0x0003;
const F_NAME: u16 = 0x0005;
const F_BATT: u16 = 0x1000;
const F_UBATT: u16 = 0x1004;
const F_DPI: u16 = 0x2201;
const F_EXT_DPI: u16 = 0x2202;
const F_RATE: u16 = 0x8060;
const F_EXT_RATE: u16 = 0x8061;
const F_HITS: u16 = 0x1B0C;

pub const MODE_ONBOARD: u8 = 1;
pub const MODE_HOST: u8 = 2;
/// lift-off levels of feature 0x2202; 0 means "not set" and the mouse falls back to medium
pub const LODS: [(u8, &str); 3] = [(1, "low"), (2, "medium"), (3, "high")];

pub fn lod_name(l: u8) -> &'static str {
    LODS.iter().find(|(v, _)| *v == l).map(|(_, n)| *n).unwrap_or("not set")
}
const EXT_RATES: [u32; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

#[derive(Clone, Debug)]
pub struct DpiCaps {
    pub min: u16,
    pub max: u16,
    pub values: Vec<u16>,
}

impl DpiCaps {
    pub fn snap(&self, d: u16) -> u16 {
        let d = d.clamp(self.min, self.max);
        *self.values.iter().min_by_key(|v| (**v as i32 - d as i32).abs()).unwrap_or(&d)
    }
}

pub fn parse_dpi_list(words: &[u16]) -> Res<DpiCaps> {
    let mut v: Vec<u16> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if w == 0 {
            break;
        }
        if w >> 13 == 0b111 {
            let step = w & 0x1FFF;
            let end = *words.get(i + 1).unwrap_or(&0);
            if let (Some(&last), true) = (v.last(), step > 0) {
                let mut x = last as u32 + step as u32;
                while x <= end as u32 {
                    v.push(x as u16);
                    x += step as u32;
                }
            }
            i += 2;
            continue;
        }
        v.push(w);
        i += 1;
    }
    v.sort();
    v.dedup();
    if v.is_empty() {
        return err(3, "empty DPI list");
    }
    Ok(DpiCaps { min: v[0], max: *v.last().unwrap(), values: v })
}

/// Model ids and the number of this one mouse, from feature 0x0003. None if it doesn't say.
/// (reply: count, unit id x4, transports x2, model ids 3x2)
pub fn ident(h: &Hidpp) -> Res<Option<(Vec<u16>, u32)>> {
    match h.call(F_FW, 0, &[]) {
        Ok(r) => {
            let models = [7usize, 9, 11].iter().map(|i| ((r[*i] as u16) << 8) | r[i + 1] as u16).filter(|m| *m != 0).collect();
            Ok(Some((models, u32::from_be_bytes([r[1], r[2], r[3], r[4]]))))
        }
        Err(Error::Hidpp(..)) => Ok(None),
        Err(e) => Err(e),
    }
}

pub struct Mouse {
    pub h: Hidpp,
    /// tells two mice apart, also two of the same model
    pub id: String,
    pub link: &'static str,
    caps: Option<DpiCaps>,
}

fn hits_bytes(actuation: u8, rapid: u8, haptics: u8) -> [u8; 3] {
    [actuation << 2, if rapid == 0 { 1 << 2 } else { (rapid << 2) | 1 }, haptics << 2]
}

pub struct Hits {
    pub actuation: u8,
    pub rapid: u8,
    pub haptics: u8,
}

impl Mouse {
    pub fn open_all() -> Res<Vec<Mouse>> {
        let ifaces = enumerate()?;
        if ifaces.is_empty() {
            return Err(Error::Io("no Logitech receiver or wired mouse found".into()));
        }
        let mut found = Vec::new();
        let mut asleep = false;
        for (at, i) in ifaces.iter().enumerate() {
            let t = match Transport::open(i) {
                Ok(t) => Arc::new(t),
                Err(_) => continue,
            };
            let nums: Vec<u8> = if i.kind == Kind::Receiver { (1..=6).collect() } else { vec![0xFF] };
            for n in nums {
                let h = Hidpp::new(t.clone(), n);
                match h.ping() {
                    Ok((major, _)) if major >= 2 => {}
                    Err(Error::Offline(_)) => {
                        asleep = true;
                        continue;
                    }
                    _ => continue,
                }
                // 0x0005 function 2 = device type: 3 mouse, 5 trackball (Solaar DEVICE_KIND)
                match h.call(F_NAME, 2, &[]) {
                    Ok(r) if !matches!(r[0], 3 | 5) => continue, // keyboard, headset...
                    Err(Error::Offline(_)) => {
                        asleep = true;
                        continue;
                    }
                    _ => {}
                }
                let id = match ident(&h) {
                    Ok(Some((_, unit))) if unit != 0 => format!("{unit:08x}"),
                    _ => format!("{:04x}-{at}-{n}", i.pid),
                };
                if found.iter().any(|m: &Mouse| m.id == id) {
                    continue; // the same mouse, by cable and by receiver
                }
                found.push(Mouse { h, id, link: if n == 0xFF { "usb cable" } else { "wireless (lightspeed)" }, caps: None });
            }
        }
        if found.is_empty() {
            return Err(if asleep { Error::Offline(8) } else { Error::Io("no HID++ 2.0 mouse answered".into()) });
        }
        Ok(found)
    }

    pub fn alive(&self) -> bool {
        // one lost answer is not a mouse that went away
        match self.h.ping() {
            Err(Error::NoReply) => self.h.ping().is_ok(),
            r => r.is_ok(),
        }
    }

    pub fn name(&self) -> String {
        let go = || -> Res<String> {
            let len = self.h.call(F_NAME, 0, &[])?[0] as usize;
            let mut out = Vec::new();
            while out.len() < len {
                let r = self.h.call(F_NAME, 1, &[out.len() as u8])?;
                out.extend_from_slice(&r);
            }
            out.truncate(len);
            let s = String::from_utf8_lossy(&out).to_string();
            Ok(s.split('\0').next().unwrap_or("").to_string())
        };
        go().unwrap_or_else(|_| "logitech mouse".into())
    }

    pub fn firmware(&self) -> String {
        let go = || -> Res<String> {
            let n = self.h.call(F_FW, 0, &[])?[0];
            for i in 0..n {
                let r = self.h.call(F_FW, 1, &[i])?;
                if r[0] == 0 {
                    let pre = String::from_utf8_lossy(&r[1..4]).trim_matches(|c| c == '\0' || c == ' ').to_string();
                    return Ok(format!("{pre} {:02x}.{:02x}.b{:04x}", r[4], r[5], ((r[6] as u16) << 8) | r[7] as u16));
                }
            }
            Ok(String::new())
        };
        go().unwrap_or_default()
    }

    pub fn battery(&self) -> Option<(u8, String)> {
        if self.h.has(F_UBATT) {
            let r = self.h.call(F_UBATT, 1, &[]).ok()?;
            let s = ["discharging", "charging", "charging (slow)", "fully charged", "charging error"]
                .get(r[2] as usize).unwrap_or(&"unknown");
            return Some((r[0], s.to_string()));
        }
        if self.h.has(F_BATT) {
            let r = self.h.call(F_BATT, 0, &[]).ok()?;
            let s = ["discharging", "charging", "almost full", "fully charged", "charging (slow)"]
                .get(r[2] as usize).unwrap_or(&"unknown");
            return Some((r[0], s.to_string()));
        }
        None
    }

    fn dpi_feature(&self) -> Res<u16> {
        if self.h.has(F_EXT_DPI) {
            Ok(F_EXT_DPI)
        } else if self.h.has(F_DPI) {
            Ok(F_DPI)
        } else {
            err(9, "DPI can't be changed on this device")
        }
    }

    pub fn dpi_caps(&mut self) -> Res<DpiCaps> {
        if let Some(c) = &self.caps {
            return Ok(c.clone());
        }
        let f = self.dpi_feature()?;
        let (func, skip) = if f == F_DPI { (1, 1) } else { (2, 3) };
        let mut raw = Vec::new();
        let mut words = Vec::new();
        for page in 0..16u8 {
            let r = self.h.call(f, func, &[0, 0, page])?;
            raw.extend_from_slice(&r[skip..]);
            words = raw.chunks(2).filter(|c| c.len() == 2).map(|c| ((c[0] as u16) << 8) | c[1] as u16).collect();
            if words.contains(&0) {
                break;
            }
        }
        let c = parse_dpi_list(&words)?;
        self.caps = Some(c.clone());
        Ok(c)
    }

    pub fn get_dpi(&self) -> Res<u16> {
        let r = if self.dpi_feature()? == F_EXT_DPI {
            self.h.call(F_EXT_DPI, 5, &[0])?
        } else {
            self.h.call(F_DPI, 2, &[0])?
        };
        Ok(((r[1] as u16) << 8) | r[2] as u16)
    }

    pub fn set_dpi(&mut self, dpi: u16) -> Res<u16> {
        let dpi = self.dpi_caps()?.snap(dpi);
        let (hi, lo) = ((dpi >> 8) as u8, dpi as u8);
        if self.dpi_feature()? == F_EXT_DPI {
            let c = self.h.call(F_EXT_DPI, 5, &[0])?;
            let has_y = c[5] != 0 || c[6] != 0;
            let y = if has_y { [hi, lo] } else { [0, 0] };
            self.h.call(F_EXT_DPI, 6, &[0, hi, lo, y[0], y[1], c[9]])?;
        } else {
            self.h.call(F_DPI, 3, &[0, hi, lo])?;
        }
        Ok(dpi)
    }

    pub fn lod_supported(&self) -> bool {
        self.h.has(F_EXT_DPI) && self.h.call(F_EXT_DPI, 1, &[0]).map(|r| r[2] & 2 != 0).unwrap_or(false)
    }

    /// The level the sensor is using now (1 low, 2 medium, 3 high).
    pub fn get_lod(&self) -> Option<u8> {
        if !self.lod_supported() {
            return None;
        }
        self.h.call(F_EXT_DPI, 5, &[0]).ok().map(|r| r[9])
    }

    pub fn set_lod(&self, lod: u8) -> Res<()> {
        if !(1..=3).contains(&lod) || !self.lod_supported() {
            return err(9, "lift-off distance can't be changed on this device");
        }
        let ob = if self.h.has(F_ONBOARD) { Some(Onboard::new(&self.h)?) } else { None };
        match ob {
            Some(ob) if ob.format >= 6 => {
                ob.set_lod(lod)?;
            }
            _ => {
                let c = self.h.call(F_EXT_DPI, 5, &[0])?;
                self.h.call(F_EXT_DPI, 6, &[0, c[1], c[2], c[5], c[6], lod])?;
            }
        }
        // the sensor has to report the new level, not just the saved profile
        let mut now = None;
        for _ in 0..5 {
            now = self.get_lod();
            if now == Some(lod) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        err(5, format!("asked for {} lift-off, but the mouse is using {}", lod_name(lod), now.map(lod_name).unwrap_or("an unknown level")))
    }

    pub fn has_hits(&self) -> bool {
        self.h.has(F_HITS)
    }

    pub fn hits_caps(&self) -> Res<(u8, u8, u8)> {
        let r = self.h.call(F_HITS, 0, &[])?;
        let f = |b: u8, d: u8| if b >> 2 > 0 { b >> 2 } else { d };
        Ok((f(r[2], 10), f(r[3], 5), f(r[4], 5)))
    }

    pub fn get_hits(&self, button: u8) -> Res<Hits> {
        let r = self.h.call(F_HITS, 2, &[button])?;
        // byte 2: bit 0 = rapid trigger on, bits 7..2 = level (seen from G HUB); 0 = off
        Ok(Hits { actuation: r[1] >> 2, rapid: if r[2] & 1 != 0 { r[2] >> 2 } else { 0 }, haptics: r[3] >> 2 })
    }

    /// Save the hits settings of both buttons in the profile and use them right away.
    /// Returns false if this mouse's profile has no place for them.
    pub fn save_hits(&self, v: &[(u8, u8, u8)]) -> Res<bool> {
        let (ma, mr, mh) = self.hits_caps()?;
        if v.len() != 2 || v.iter().any(|(a, r, h)| !(1..=ma).contains(a) || *r > mr || *h > mh) {
            return err(3, "hits value out of range");
        }
        let mut saved = false;
        if self.h.has(F_ONBOARD) {
            let ob = Onboard::new(&self.h)?;
            if ob.format == 8 {
                let mut b = [0u8; 6];
                for (i, (a, r, h)) in v.iter().enumerate() {
                    b[3 * i..3 * i + 3].copy_from_slice(&hits_bytes(*a, *r, *h));
                }
                ob.set_hits(b)?;
                saved = true;
            }
        }
        for (b, (a, r, h)) in v.iter().enumerate() {
            self.set_hits(b as u8, *a, *r, *h)?;
        }
        Ok(saved)
    }

    /// Everything saved on the mouse back to how it left the factory, and used right away.
    pub fn factory_reset(&self) -> Res<()> {
        let ob = Onboard::new(&self.h)?;
        let p = ob.factory_reset()?;
        if ob.format == 8 && self.has_hits() {
            for (b, v) in p[0x26..0x2C].chunks(3).enumerate() {
                self.h.call(F_HITS, 1, &[b as u8, v[0], v[1], v[2]])?;
            }
        }
        Ok(())
    }

    fn set_hits(&self, button: u8, a: u8, rt: u8, hp: u8) -> Res<()> {
        let b = hits_bytes(a, rt, hp);
        self.h.call(F_HITS, 1, &[button, b[0], b[1], b[2]])?;
        let now = self.get_hits(button)?;
        if (now.actuation, now.rapid, now.haptics) != (a, rt, hp) {
            return err(5, "the mouse did not take the new hits settings");
        }
        Ok(())
    }

    pub fn report_rates(&self) -> Vec<u32> {
        if self.h.has(F_EXT_RATE) {
            if let Ok(r) = self.h.call(F_EXT_RATE, 1, &[]) {
                let mask = ((r[0] as u16) << 8) | r[1] as u16;
                return (0..7).filter(|i| mask & (1 << i) != 0).map(|i| EXT_RATES[i]).collect();
            }
        }
        if self.h.has(F_RATE) {
            if let Ok(r) = self.h.call(F_RATE, 0, &[]) {
                let mut v: Vec<u32> = (0..8).filter(|i| r[0] & (1 << i) != 0).map(|i| 1000 / (i + 1)).collect();
                v.sort();
                return v;
            }
        }
        Vec::new()
    }

    fn onboard_rate(&self) -> Option<u32> {
        if !self.h.has(F_ONBOARD) {
            return None;
        }
        Onboard::new(&self.h).ok()?.profile_rate().ok()?
    }

    pub fn get_rate(&self) -> Option<u32> {
        if let Some(r) = self.onboard_rate() {
            return Some(r);
        }
        if self.h.has(F_EXT_RATE) {
            return self.h.call(F_EXT_RATE, 2, &[]).ok().and_then(|r| EXT_RATES.get(r[0] as usize).copied());
        }
        if self.h.has(F_RATE) {
            return self.h.call(F_RATE, 1, &[]).ok().and_then(|r| if r[0] > 0 { Some(1000 / r[0] as u32) } else { None });
        }
        None
    }

    pub fn set_rate(&self, hz: u32) -> Res<u32> {
        if self.onboard_rate().is_some() {
            Onboard::new(&self.h)?.set_rate(hz)?;
        } else if self.h.has(F_EXT_RATE) {
            let i = EXT_RATES.iter().position(|r| *r == hz).unwrap_or(3) as u8;
            self.h.call(F_EXT_RATE, 3, &[i])?;
        } else {
            self.h.call(F_RATE, 2, &[(1000 / hz.max(1)) as u8])?;
        }
        match self.get_rate() {
            Some(r) if r == hz => Ok(hz),
            r => err(5, format!("wrote {hz} hz but the mouse reports {} hz", r.unwrap_or(0))),
        }
    }

    pub fn get_mode(&self) -> Option<u8> {
        if !self.h.has(F_ONBOARD) {
            return None;
        }
        self.h.call(F_ONBOARD, 2, &[]).ok().map(|r| r[0])
    }

    pub fn set_mode(&self, mode: u8) -> Res<()> {
        if self.h.has(F_ONBOARD) {
            self.h.call(F_ONBOARD, 1, &[mode])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpi_list() {
        let c = parse_dpi_list(&[100, 0xE000 | 200, 44000, 0]).unwrap();
        assert_eq!((c.min, c.max), (100, 43900));
        assert_eq!(c.snap(850), 900);
        let g = parse_dpi_list(&[100, 0xE032, 25600, 0]).unwrap();
        assert_eq!(g.max, 25600);
    }
}
