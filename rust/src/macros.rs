//! Macros kept in the mouse itself (HID++ 0x8100, macro format 1).
//!
//! Where the bytes come from:
//! - button record `00 <sector> <offset be16>`, opcodes 00, 40-44, 60, FF: libratbag (MIT, f77322f),
//!   src/hidpp20.h lines 657-661 and 827-876
//! - `02` = repeat while held, the 5-byte jump `60 00 <sector> <offset be16>` and the length of
//!   unknown opcodes: PeriHub (MIT, b1e940c), crates/perihub-core/src/hidpp/macros.rs lines 30-44,
//!   checked there on a real G502 HERO. libratbag's 3-byte jump is wrong for real mice.
//! - a macro sector needs the same checksum as a profile (the mouse refuses it otherwise):
//!   reverselogitech (MIT, a4d6ad9), README "Macros", tried on a real PRO X 2 SUPERLIGHT (profile format 7)
use crate::hid::{err, Error, Res};
use crate::onboard::{keys_text, parse_keys, with_crc, MOUSE};
use std::collections::BTreeSet;

const REPEAT_WHILE_HELD: u8 = 0x02;
const DELAY: u8 = 0x40;
const MOUSE_DOWN: u8 = 0x41;
const MOUSE_UP: u8 = 0x42;
const KEY_DOWN: u8 = 0x43;
const KEY_UP: u8 = 0x44;
const JUMP: u8 = 0x60;
const END: u8 = 0xFF;
/// How long "tap" and "click" hold down; G HUB uses 50 ms too.
const TAP_MS: u16 = 50;
/// The mouse's keyboard report holds this many keys at once besides modifiers (PeriHub).
const MAX_HELD: usize = 6;

/// What this app will write for a mouse. Only what somebody has seen working on a real mouse
/// with that profile format.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Support {
    /// formats 2 and 3 (G502 HERO, G502 LIGHTSPEED, G PRO Wireless)
    Full,
    /// format 7 (PRO X 2 SUPERLIGHT): keys and waits, played once
    KeysOnly,
    /// everything else, the SUPERSTRIKE's format 8 included
    No,
}

pub fn support(memory: u8, macro_format: u8, profile_format: u8) -> Support {
    match (memory, macro_format, profile_format) {
        (1, 1, 2 | 3) => Support::Full,
        (1, 1, 7) => Support::KeysOnly,
        _ => Support::No,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Key { down: bool, mods: u8, key: u8 },
    Mouse { down: bool, buttons: u16 },
    Wait(u16),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Macro {
    pub ops: Vec<Op>,
    /// start again as long as the button is held
    pub repeat: bool,
}

impl Macro {
    /// Bytes used in the mouse, without the checksum.
    pub fn len(&self) -> usize {
        self.ops.len() * 3 + self.repeat as usize + 1
    }

    /// The whole sector, checksum included.
    pub fn sector(&self, size: usize, support: Support) -> Result<Vec<u8>, String> {
        self.check(support)?;
        if self.len() > size - 2 {
            return Err(format!("the macro is too long: {} bytes, {} fit", self.len(), size - 2));
        }
        let mut out = Vec::with_capacity(size);
        for op in &self.ops {
            out.extend(match *op {
                Op::Key { down, mods, key } => [if down { KEY_DOWN } else { KEY_UP }, mods, key],
                Op::Mouse { down, buttons } => [if down { MOUSE_DOWN } else { MOUSE_UP }, (buttons >> 8) as u8, buttons as u8],
                Op::Wait(ms) => [DELAY, (ms >> 8) as u8, ms as u8],
            });
        }
        if self.repeat {
            out.push(REPEAT_WHILE_HELD);
        }
        out.resize(size, END);
        with_crc(&mut out);
        Ok(out)
    }

    /// Nothing may stay held down, and only what this mouse is known to play.
    fn check(&self, support: Support) -> Result<(), String> {
        if support == Support::No {
            return Err("making macros is off for this mouse, it isn't confirmed yet that it can play them".into());
        }
        if support == Support::KeysOnly && (self.repeat || self.ops.iter().any(|o| matches!(o, Op::Mouse { .. }))) {
            return Err("on this mouse only keys and waits, played once, are confirmed to work".into());
        }
        if !self.ops.iter().any(|o| !matches!(o, Op::Wait(_))) {
            return Err("add at least one key or mouse button".into());
        }
        if self.repeat && !self.ops.iter().any(|o| matches!(o, Op::Wait(ms) if *ms > 0)) {
            return Err("a repeating macro needs a wait".into());
        }
        let mut held: Vec<&Op> = Vec::new();
        for op in &self.ops {
            let up_of = |h: &Op| match (h, op) {
                (Op::Key { mods: a, key: b, .. }, Op::Key { mods, key, .. }) => a == mods && b == key,
                (Op::Mouse { buttons: a, .. }, Op::Mouse { buttons, .. }) => a == buttons,
                _ => false,
            };
            match op {
                Op::Wait(_) => continue,
                Op::Key { mods: 0, key: 0, .. } | Op::Mouse { buttons: 0, .. } => return Err("a step has no key".into()),
                Op::Key { down: true, .. } | Op::Mouse { down: true, .. } => {
                    if held.iter().any(|h| up_of(h)) {
                        return Err(format!("{} is pressed twice without a release", name(op)));
                    }
                    held.push(op);
                }
                _ => match held.iter().position(|h| up_of(h)) {
                    Some(i) => { held.remove(i); }
                    None => return Err(format!("{} is released but wasn't pressed before", name(op))),
                },
            }
            if held.iter().filter(|h| matches!(h, Op::Key { .. })).count() > MAX_HELD {
                return Err(format!("no more than {MAX_HELD} keys can be held at once"));
            }
        }
        match held.first() {
            Some(op) => Err(format!("{} is never released, it would stay held down", name(op))),
            None => Ok(()),
        }
    }

    /// Short text for the button row.
    pub fn summary(&self) -> String {
        let mut names: Vec<String> = self.ops.iter()
            .filter(|o| matches!(o, Op::Key { down: true, .. } | Op::Mouse { down: true, .. }))
            .map(name).collect();
        if names.len() > 4 {
            names.truncate(4);
            names.push("...".into());
        }
        let s = names.join(", ");
        if self.repeat { format!("{s} (repeats)") } else { s }
    }
}

fn name(op: &Op) -> String {
    match op {
        Op::Key { mods, key, .. } => keys_text(*mods, *key),
        Op::Mouse { buttons, .. } => mouse_name(*buttons).map(|n| n.to_string()).unwrap_or(format!("mouse button {buttons:04x}")),
        Op::Wait(ms) => format!("wait {ms} ms"),
    }
}

fn mouse_name(buttons: u16) -> Option<&'static str> {
    MOUSE.iter().find(|(_, b)| *b == buttons).map(|(n, _)| *n)
}

/// The sector and offset a button record points to, if it is a macro.
pub fn pointer(rec: &[u8]) -> Option<(u16, usize)> {
    let sector = u16::from_be_bytes([rec[0], rec[1]]);
    (rec[0] >> 4 == 0 && sector != 0).then(|| (sector, u16::from_be_bytes([rec[2], rec[3]]) as usize))
}

/// Go through a macro's commands, following jumps. `used` gets every sector it touches, also when
/// the macro turns out to be broken. Ok(false) = broken or not understood.
fn walk(
    read: &mut dyn FnMut(u16) -> Res<Vec<u8>>, start: (u16, usize), used: &mut BTreeSet<u16>, visit: &mut dyn FnMut(&[u8]) -> bool,
) -> Res<bool> {
    let (mut sector, mut at) = start;
    used.insert(sector);
    let mut data = read(sector)?;
    let mut jumps = 0;
    for _ in 0..4096 {
        let end = data.len().saturating_sub(2);
        if at >= end {
            return Ok(false);
        }
        let op = data[at];
        let len = match op {
            END => return Ok(true),
            0x00..=0x1F => 1,
            0x20..=0x3F => 2,
            0x40..=0x5F => 3,
            0x60..=0x7F => 5,
            _ => return Ok(false),
        };
        if at + len > end {
            return Ok(false);
        }
        if op == JUMP {
            jumps += 1;
            if data[at + 1] != 0 || jumps > 64 {
                return Ok(false);
            }
            (sector, at) = (data[at + 2] as u16, u16::from_be_bytes([data[at + 3], data[at + 4]]) as usize);
            used.insert(sector);
            data = read(sector)?;
            continue;
        }
        if !visit(&data[at..at + len]) {
            return Ok(false);
        }
        at += len;
    }
    Ok(false)
}

/// Every sector a macro uses. Ok(false) = it couldn't be followed to its end.
pub fn sectors_used(read: &mut dyn FnMut(u16) -> Res<Vec<u8>>, start: (u16, usize), used: &mut BTreeSet<u16>) -> Res<bool> {
    match walk(read, start, used, &mut |_| true) {
        Err(Error::Hidpp(..)) => Ok(false), // it points to a place this mouse doesn't have
        r => r,
    }
}

/// The macro at `start`, or None if it uses something this app doesn't know.
pub fn decode(read: &mut dyn FnMut(u16) -> Res<Vec<u8>>, start: (u16, usize)) -> Res<Option<Macro>> {
    let mut m = Macro::default();
    let whole = walk(read, start, &mut BTreeSet::new(), &mut |c| {
        if m.repeat {
            return false; // commands after a repeat never run
        }
        let v = || u16::from_be_bytes([c[1], c[2]]);
        match c[0] {
            REPEAT_WHILE_HELD => m.repeat = true,
            DELAY => m.ops.push(Op::Wait(v())),
            MOUSE_DOWN | MOUSE_UP => m.ops.push(Op::Mouse { down: c[0] == MOUSE_DOWN, buttons: v() }),
            KEY_DOWN | KEY_UP => m.ops.push(Op::Key { down: c[0] == KEY_DOWN, mods: c[1], key: c[2] }),
            _ => return false,
        }
        true
    });
    match whole {
        Ok(true) => Ok(Some(m)),
        Ok(false) | Err(Error::Hidpp(..)) => Ok(None),
        Err(e) => Err(e),
    }
}

// ---- the editor's steps ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Tap,
    Press,
    Release,
    Click,
    MouseDown,
    MouseUp,
    Wait,
}

pub const KINDS: [(Kind, &str); 7] = [
    (Kind::Tap, "tap key"), (Kind::Press, "press key"), (Kind::Release, "release key"),
    (Kind::Click, "click"), (Kind::MouseDown, "mouse press"), (Kind::MouseUp, "mouse release"),
    (Kind::Wait, "wait"),
];

impl Kind {
    pub fn is_mouse(self) -> bool {
        matches!(self, Kind::Click | Kind::MouseDown | Kind::MouseUp)
    }
    pub fn label(self) -> &'static str {
        KINDS.iter().find(|(k, _)| *k == self).unwrap().1
    }
}

/// One line of the editor: a key combo, a mouse button's name or milliseconds as text.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub kind: Kind,
    pub text: String,
}

pub fn compile(steps: &[Step], repeat: bool) -> Result<Macro, String> {
    let mut ops = Vec::new();
    for (i, s) in steps.iter().enumerate() {
        let at = |e: String| format!("step {}: {e}", i + 1);
        match s.kind {
            Kind::Wait => match s.text.trim().parse::<u16>() {
                Ok(ms) if ms > 0 => ops.push(Op::Wait(ms)),
                _ => return Err(at("a wait is 1 to 65535 ms".into())),
            },
            Kind::Tap | Kind::Press | Kind::Release => {
                let (mods, key) = parse_keys(&s.text).map_err(at)?;
                if s.kind != Kind::Release { ops.push(Op::Key { down: true, mods, key }); }
                if s.kind == Kind::Tap { ops.push(Op::Wait(TAP_MS)); }
                if s.kind != Kind::Press { ops.push(Op::Key { down: false, mods, key }); }
            }
            _ => {
                let buttons = MOUSE.iter().find(|(n, _)| *n == s.text).map(|(_, b)| *b).ok_or_else(|| at("pick a mouse button".into()))?;
                if s.kind != Kind::MouseUp { ops.push(Op::Mouse { down: true, buttons }); }
                if s.kind == Kind::Click { ops.push(Op::Wait(TAP_MS)); }
                if s.kind != Kind::MouseDown { ops.push(Op::Mouse { down: false, buttons }); }
            }
        }
    }
    Ok(Macro { ops, repeat })
}

/// Editor lines for a macro read from the mouse; None if a step can't be shown exactly.
pub fn steps(m: &Macro) -> Option<Vec<Step>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < m.ops.len() {
        let next = (m.ops.get(i + 1), m.ops.get(i + 2));
        let (kind, text, n) = match (&m.ops[i], next) {
            (Op::Wait(ms), _) => (Kind::Wait, ms.to_string(), 1),
            (Op::Key { down: true, mods, key }, (Some(Op::Wait(TAP_MS)), Some(Op::Key { down: false, mods: a, key: b })))
                if a == mods && b == key => (Kind::Tap, keys_text(*mods, *key), 3),
            (Op::Key { down, mods, key }, _) => (if *down { Kind::Press } else { Kind::Release }, keys_text(*mods, *key), 1),
            (Op::Mouse { down: true, buttons }, (Some(Op::Wait(TAP_MS)), Some(Op::Mouse { down: false, buttons: b }))) if b == buttons =>
                (Kind::Click, mouse_name(*buttons)?.to_string(), 3),
            (Op::Mouse { down, buttons }, _) => (if *down { Kind::MouseDown } else { Kind::MouseUp }, mouse_name(*buttons)?.to_string(), 1),
        };
        out.push(Step { kind, text });
        i += n;
    }
    (compile(&out, m.repeat).as_ref() == Ok(m)).then_some(out)
}

/// Read a sector out of a list; anything else is "not there".
pub fn from_list(list: &[(u16, Vec<u8>)]) -> impl FnMut(u16) -> Res<Vec<u8>> + '_ {
    move |s| match list.iter().find(|(n, _)| *n == s) {
        Some((_, d)) => Ok(d.clone()),
        None => err(2, "not in this backup"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onboard::crc_ok;

    fn step(kind: Kind, text: &str) -> Step {
        Step { kind, text: text.into() }
    }

    #[test]
    fn known_bytes() {
        // what G HUB wrote on a G PRO Wireless for "tap a" (G-Lite, MIT, docs/macros-plan.md):
        // 43 00 04, 40 00 32, 44 00 04, FF
        let m = compile(&[step(Kind::Tap, "a")], false).unwrap();
        let s = m.sector(255, Support::KeysOnly).unwrap();
        assert_eq!(s[..10], [0x43, 0, 4, 0x40, 0, 0x32, 0x44, 0, 4, 0xFF]);
        assert!(s[10..253].iter().all(|b| *b == 0xFF) && crc_ok(&s) && s.len() == 255);
        let m = compile(&[step(Kind::Click, "left click"), step(Kind::Wait, "300")], true).unwrap();
        let s = m.sector(256, Support::Full).unwrap();
        assert_eq!(s[..14], [0x41, 0, 1, 0x40, 0, 0x32, 0x42, 0, 1, 0x40, 1, 0x2C, 0x02, 0xFF]);
    }

    #[test]
    fn round_trip() {
        let list = [step(Kind::Tap, "ctrl+c"), step(Kind::Wait, "1000"), step(Kind::Press, "shift"), step(Kind::Tap, "numplus"),
                    step(Kind::Release, "shift"), step(Kind::Click, "back"), step(Kind::MouseDown, "left click"), step(Kind::MouseUp, "left click")];
        for repeat in [false, true] {
            let m = compile(&list, repeat).unwrap();
            let s = m.sector(255, Support::Full).unwrap();
            let got = decode(&mut |n| { assert_eq!(n, 6); Ok(s.clone()) }, (6, 0)).unwrap().unwrap();
            assert_eq!(got, m);
            assert_eq!(steps(&got).unwrap(), list);
        }
    }

    #[test]
    fn refuses_what_could_go_wrong() {
        let bad = |l: &[Step], repeat, s| compile(l, repeat).and_then(|m| m.sector(255, s)).unwrap_err();
        assert!(bad(&[step(Kind::Press, "a")], false, Support::Full).contains("never released"));
        assert!(bad(&[step(Kind::Release, "a")], false, Support::Full).contains("wasn't pressed"));
        assert!(bad(&[step(Kind::Wait, "5")], false, Support::Full).contains("at least one"));
        assert!(bad(&[], false, Support::Full).contains("at least one"));
        assert!(bad(&[step(Kind::Wait, "0")], false, Support::Full).contains("1 to 65535"));
        assert!(bad(&[step(Kind::Wait, "70000")], false, Support::Full).contains("1 to 65535"));
        assert!(bad(&[step(Kind::Tap, "banana")], false, Support::Full).contains("step 1"));
        assert!(bad(&[step(Kind::Tap, "a")], false, Support::No).contains("off for this mouse"));
        assert!(bad(&[step(Kind::Tap, "a")], true, Support::KeysOnly).contains("played once"));
        assert!(bad(&[step(Kind::Click, "left click")], false, Support::KeysOnly).contains("played once"));
        let seven: Vec<Step> = ["a", "b", "c", "d", "e", "f", "g"].iter().map(|k| step(Kind::Press, k)).collect();
        assert!(bad(&seven, false, Support::Full).contains("held at once"));
        // 28 taps = 252 bytes + end = 253 fit, one more doesn't
        assert!(compile(&vec![step(Kind::Tap, "a"); 28], false).unwrap().sector(255, Support::Full).is_ok());
        assert!(bad(&vec![step(Kind::Tap, "a"); 29], false, Support::Full).contains("too long"));
    }

    #[test]
    fn follows_jumps_and_survives_junk() {
        let mut a = vec![0xFFu8; 255];
        a[250..253].copy_from_slice(&[0x43, 0, 4]); // runs into the checksum
        let mut b = vec![0xFFu8; 255];
        b[..8].copy_from_slice(&[0x43, 0, 4, 0x60, 0, 7, 0, 16]);
        let mut c = vec![0xFFu8; 255];
        c[16..20].copy_from_slice(&[0x44, 0, 4, 0xFF]);
        let mut looped = vec![0xFFu8; 255];
        looped[..5].copy_from_slice(&[0x60, 0, 9, 0, 0]);
        let mut unknown = vec![0xFFu8; 255];
        unknown[..3].copy_from_slice(&[0x20, 1, 0xFF]); // the wheel: understood as a length, not shown
        let list = vec![(5, a), (6, b), (7, c), (9, looped), (10, unknown), (11, vec![0; 255])];
        let mut read = from_list(&list);
        let mut used = BTreeSet::new();
        assert!(sectors_used(&mut read, (6, 0), &mut used).unwrap());
        assert_eq!(used.into_iter().collect::<Vec<_>>(), [6, 7]);
        assert_eq!(decode(&mut read, (6, 0)).unwrap().unwrap().ops.len(), 2);
        for start in [(5, 250), (5, 400), (9, 0), (10, 0), (11, 0), (12, 0)] {
            assert_eq!(decode(&mut read, start).unwrap(), None, "{start:?}");
        }
        assert!(sectors_used(&mut read, (10, 0), &mut BTreeSet::new()).unwrap());
        assert!(!sectors_used(&mut read, (12, 0), &mut BTreeSet::new()).unwrap());
    }
}
