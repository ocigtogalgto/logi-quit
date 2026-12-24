//! The worker and the window against two simulated mice (fake.rs). Each test is a bug that
//! existed, or something a save must never do.
use super::*;
use crate::fake::{self, dev, devs, world, Dev};
use crate::macros::{Kind, Step as S};
use crate::onboard::{crc_ok, is_empty, parse_stages, with_crc};
use crate::software::Canvas;
use eframe::egui::*;

fn two() -> Vec<Dev> {
    vec![dev("ALPHA", 1, 2, &[800, 1600, 3200]), dev("BETA", 2, 5, &[400, 500, 600])]
}

fn stages(i: usize) -> Vec<u16> {
    let g = devs();
    parse_stages(g[i].format, &g[i].mem[&1]).into_iter().filter(|d| *d > 0).collect()
}

fn sector(i: usize, s: u16) -> Vec<u8> {
    devs()[i].mem[&s].clone()
}

fn dpi_and_mode() -> (u16, u8) {
    let g = devs();
    (g[0].dpi, g[0].mode)
}

fn wake(i: usize) {
    let mut g = devs();
    (g[i].on, g[i].die_after) = (true, None);
}

fn tap(k: &str) -> Macro {
    macros::compile(&[S { kind: Kind::Tap, text: k.into() }], false).unwrap()
}

// ---- without a window ----

/// A worker connected to the first mouse; jobs run one by one.
struct W(Worker, Receiver<Msg>);

impl W {
    fn new() -> W {
        let (tx, rx) = channel();
        let mut w = Worker { tx, ctx: Context::default(), mouse: None, last: None, cfg: config::load() };
        w.connect(None).unwrap();
        W(w, rx)
    }
    /// Run a job like the worker thread does; returns what the user reads.
    fn run(&mut self, job: Job) -> String {
        self.1.try_iter().for_each(drop);
        let mouse = self.0.last.clone().unwrap().0;
        self.0.handle(Request { mouse, job });
        self.said()
    }
    fn said(&self) -> String {
        self.1.try_iter().filter_map(|m| match m { Msg::Toast(t) | Msg::Problem(t) => Some(t), _ => None }).collect::<Vec<_>>().join(" | ")
    }
    fn reconnect(&mut self) -> String {
        self.0.mouse = None;
        self.1.try_iter().for_each(drop);
        self.0.connect(None).unwrap();
        self.said()
    }
    fn save(&mut self, s: &[u16]) -> String {
        self.run(Job::SaveStages(s.to_vec(), 0))
    }
    fn reset(&mut self) -> String {
        self.run(Job::Reset)
    }
    fn put_macro(&mut self, button: usize, m: Macro) -> String {
        self.run(Job::SaveButtons(vec![(button, Assign::NewMacro(m))]))
    }
}

#[test]
fn cut_off_save_never_undoes_a_later_one() {
    let _w = world(two());
    let mut w = W::new();
    devs()[0].die_after = Some(3);
    let said = w.save(&[400]);
    assert!(said.starts_with("not saved: mouse asleep") && said.contains("couldn't be put back yet"), "{said}");
    assert!(!crc_ok(&sector(0, 1)));
    // repaired on reconnect
    wake(0);
    assert!(w.reconnect().contains("previous settings were put back"));
    assert_eq!(stages(0), [800, 1600, 3200]);
    // a later save stays, whatever was left over
    devs()[0].die_after = Some(3);
    w.save(&[400]);
    wake(0);
    assert!(w.reset().contains("factory settings"));
    assert_eq!(w.save(&[3200, 6400]), "dpi stages saved to the mouse");
    assert_eq!(w.reconnect(), "");
    assert_eq!(stages(0), [3200, 6400]);
}

#[test]
fn cut_off_save_is_only_repaired_on_the_same_mouse() {
    let _w = world(vec![dev("ALPHA", 1, 2, &[800, 1600])]);
    let mut w = W::new();
    devs()[0].die_after = Some(3);
    w.save(&[400]);
    // another mouse of the same model
    let first = std::mem::replace(&mut devs()[0], dev("ALPHA", 9, 2, &[5000, 6000]));
    let mut other = W::new();
    assert_eq!(stages(0), [5000, 6000]);
    assert_eq!(other.save(&[5000, 7000]), "dpi stages saved to the mouse");
    devs()[0] = first;
    wake(0);
    assert!(w.reconnect().contains("put back"));
    assert_eq!(stages(0), [800, 1600]);
}

#[test]
fn a_finished_save_is_not_undone_after_a_crash() {
    let _w = world(two());
    let mut w = W::new();
    w.save(&[400, 900]);
    // the note on disk is still there because the app was killed right after writing
    let old = fake::profile(2, &[800, 1600, 3200]);
    config::set_pending("4f02-00000001", &[config::Change { sector: 1, old: old.clone(), new: sector(0, 1) }]).unwrap();
    assert_eq!(w.reconnect(), "");
    assert_eq!(stages(0), [400, 900]);
    assert!(config::pending("4f02-00000001").is_none());
    // somebody else (G HUB) saved good data since: keep it
    config::set_pending("4f02-00000001", &[config::Change { sector: 1, old, new: fake::profile(2, &[123]) }]).unwrap();
    assert_eq!(w.reconnect(), "");
    assert_eq!(stages(0), [400, 900]);
}

#[test]
fn cut_off_save_is_repaired_after_a_restart() {
    let _w = world(two());
    let mut w = W::new();
    devs()[0].die_after = Some(3);
    w.save(&[400]);
    drop(w);
    wake(0);
    W::new();
    assert_eq!(stages(0), [800, 1600, 3200]);
    assert!(crc_ok(&sector(0, 1)));
}

#[test]
fn remembers_the_picked_mouse() {
    let _w = world(two());
    let mut w = W::new();
    let beta = Worker::find().unwrap().1[1].0.clone();
    w.run(Job::Switch(beta));
    assert_eq!(W::new().0.last.unwrap().1, "BETA");
}

#[test]
fn no_note_no_save() {
    let _w = world(two());
    let mut w = W::new();
    std::fs::write(config::dir(), "a file where the folder should be").unwrap();
    let said = w.save(&[400]);
    assert!(said.contains("couldn't write to the app's folder"), "{said}");
    assert_eq!(stages(0), [800, 1600, 3200]);
    assert!(devs()[0].writes.is_empty());
}

#[test]
fn factory_reset() {
    for format in [2u8, 5, 7, 8] {
        let _w = world(vec![dev("ALPHA", 1, format, &[400, 900])]);
        let mut factory = fake::profile(format, &[800, 1600]);
        with_crc(&mut factory);
        let mut w = W::new();
        w.run(Job::SaveButtons(vec![(3, Assign::Action(Action::Disabled))]));
        if format == 8 {
            w.run(Job::SaveHits(vec![(3, 0, 1), (4, 1, 2)]));
        }
        w.run(Job::SetMode(MODE_HOST));
        let others: Vec<_> = (2..16).map(|s| sector(0, s)).collect();
        assert_eq!(w.reset(), "the mouse is back to its factory settings");
        assert_eq!(sector(0, 1), factory, "format {format}");
        assert_eq!((2..16).map(|s| sector(0, s)).collect::<Vec<_>>(), others); // other slots are left alone
        assert_eq!(devs()[0].mode, MODE_ONBOARD);
        if format == 8 {
            assert_eq!(devs()[0].hits, Some([[0x14, 0x08, 0x0C]; 2]));
        }
        // a damaged profile is what it is there for
        devs()[0].mem.get_mut(&1).unwrap()[100] ^= 1;
        assert!(w.save(&[500]).contains("use 'reset to factory settings'"));
        assert_eq!(w.reset(), "the mouse is back to its factory settings");
        assert_eq!(sector(0, 1), factory);
        // no usable factory copy: nothing is written
        w.save(&[500]);
        devs()[0].mem.insert(0x101, vec![0xFF; fake::SIZE]);
        let (before, n) = (sector(0, 1), devs()[0].writes.len());
        assert!(w.reset().contains("couldn't be read, nothing written"));
        devs()[0].mem.remove(&0x101);
        assert!(w.reset().starts_with("not reset:"));
        assert_eq!((sector(0, 1), devs()[0].writes.len()), (before, n));
    }
}

#[test]
fn cut_off_reset_is_repaired_too() {
    let _w = world(two());
    let mut w = W::new();
    w.save(&[400]);
    devs()[0].die_after = Some(3);
    assert!(w.reset().starts_with("not reset:"));
    assert!(!crc_ok(&sector(0, 1)));
    wake(0);
    assert!(w.reconnect().contains("put back"));
    assert_eq!(stages(0), [400]);
    // also when the profile was already damaged before: then the reset is finished
    devs()[0].mem.get_mut(&1).unwrap()[100] ^= 1;
    devs()[0].die_after = Some(3);
    w.reset();
    wake(0);
    w.reconnect();
    assert_eq!(stages(0), [800, 1600]);
}

#[test]
fn start_stage_and_sniper_stage() {
    for format in [2u8, 5, 7, 8] {
        let wide = format >= 6;
        let (start, sniper) = if wide { (2, 3) } else { (1, 2) };
        let mut d = dev("ALPHA", 1, format, &[800, 1200, 1600, 2400, 400]);
        let p = d.mem.get_mut(&1).unwrap();
        p[sniper] = 4;
        with_crc(p);
        let _w = world(vec![d]);
        let mut w = W::new();
        // an empty box before the picked stage must not shift it
        w.run(Job::SaveStages(vec![0, 800, 400, 2400, 0], 1));
        let p = sector(0, 1);
        assert_eq!(parse_stages(format, &p)[p[start] as usize], 800, "format {format}");
        assert_eq!(parse_stages(format, &p)[p[sniper] as usize], 400, "format {format}");
        // the sniper's dpi is gone: any stage that exists
        w.run(Job::SaveStages(vec![800, 1600, 0, 0, 0], 1));
        let p = sector(0, 1);
        assert_eq!(parse_stages(format, &p)[p[start] as usize], 1600, "format {format}");
        assert!(p[sniper] < 2, "format {format}");
        // picked box is empty, and nothing at all
        w.run(Job::SaveStages(vec![800, 0, 1600, 0, 0], 1));
        let p = sector(0, 1);
        assert_eq!(parse_stages(format, &p)[p[start] as usize], 800);
        assert!(w.save(&[0, 0, 0, 0, 0]).contains("at least one"));
    }
}

#[test]
fn keyboards_are_not_mice() {
    let mut k = dev("KEYBOARD", 7, 4, &[800]);
    k.kind = 0;
    let _w = world(vec![k, dev("BETA", 2, 5, &[400])]);
    let w = W::new();
    assert_eq!(w.0.last.as_ref().unwrap().1, "BETA");
}

#[test]
fn a_save_only_goes_to_the_mouse_it_was_made_for() {
    let _w = world(two());
    let mut w = W::new();
    let alpha = w.0.last.clone().unwrap().0;
    let beta = Worker::find().unwrap().1[1].0.clone();
    w.run(Job::Switch(beta));
    w.0.handle(Request { mouse: alpha, job: Job::SaveStages(vec![800, 1600], 0) });
    assert!(w.said().contains("another mouse"));
    assert_eq!(stages(1), [400, 500, 600]);
    assert!(devs()[1].writes.is_empty());
}

#[test]
fn never_switches_mouse_by_itself() {
    let _w = world(two());
    let mut w = W::new();
    devs()[0].on = false;
    w.0.mouse = None;
    assert!(w.0.connect(None).unwrap_err().to_string().contains("ALPHA is asleep"));
    wake(0);
    w.0.connect(None).unwrap();
    // picking one that doesn't answer keeps the old one and says so
    devs()[1].on = false;
    assert!(w.run(Job::Switch("00000002".into())).contains("didn't answer"));
    assert_eq!(w.0.mouse.as_ref().unwrap().id, "00000001");
}

#[test]
fn two_mice_with_the_same_name() {
    let _w = world(vec![dev("ALPHA", 1, 2, &[800]), dev("ALPHA", 2, 2, &[900])]);
    let mut w = W::new();
    let list = Worker::find().unwrap().1;
    assert_eq!(list.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["ALPHA", "ALPHA (2)"]);
    w.run(Job::Switch(list[1].0.clone()));
    w.save(&[1000]);
    assert_eq!((stages(0), stages(1)), (vec![800], vec![1000]));
}

#[test]
fn a_mouse_without_a_number() {
    let mut d = dev("ALPHA", 0, 2, &[800]);
    d.model = 0;
    let _w = world(vec![d]);
    let mut w = W::new();
    assert_eq!(w.save(&[400]), "dpi stages saved to the mouse");
    // no automatic repair, it couldn't be told which mouse it belongs to
    devs()[0].die_after = Some(3);
    assert!(w.save(&[500]).ends_with("use 'reset to factory settings' when the mouse is back"));
    wake(0);
    w.0.last.as_mut().unwrap().0 = "c547-9-1".into(); // plugged in somewhere else
    w.reconnect();
    assert!(w.reset().contains("factory settings"));
    assert_eq!(stages(0), [800, 1600]);
}

#[test]
fn other_programs_and_lost_answers() {
    let _w = world(two());
    let mut w = W::new();
    devs()[0].noise = true;
    assert_eq!(w.save(&[400]), "dpi stages saved to the mouse");
    devs()[0].deaf = 1;
    assert!(w.0.mouse.as_ref().unwrap().alive());
    devs()[0].on = false;
    assert!(!w.0.mouse.as_ref().unwrap().alive());
}

#[test]
fn saved_stage_keeps_onboard_memory() {
    let _w = world(two());
    let mut w = W::new();
    assert_eq!(w.run(Job::SetDpi(1600, 1)), "using stage 2, 1600 dpi");
    assert_eq!(dpi_and_mode(), (1600, 1));
    // a dpi that isn't saved, or a mouse that refuses: software mode, as before
    assert!(w.run(Job::SetDpi(1000, 1)).contains("software mode"));
    assert_eq!(dpi_and_mode(), (1000, 2));
    w.run(Job::SetMode(1));
    devs()[0].fail = Some((0x8100, 12));
    assert!(w.run(Job::SetDpi(3200, 2)).contains("software mode"));
    assert_eq!(dpi_and_mode(), (3200, 2));
}

#[test]
fn hits_are_stored_in_the_profile() {
    let _w = world(vec![dev("ALPHA", 1, 8, &[800])]);
    let mut w = W::new();
    assert_eq!(w.run(Job::SaveHits(vec![(1, 0, 0), (10, 5, 5)])), "hits settings saved to the mouse");
    assert_eq!(sector(0, 1)[0x26..0x2C], [4, 4, 0, 40, 21, 20]);
    // a later save makes the mouse load the profile again
    w.save(&[400]);
    assert_eq!(devs()[0].hits.unwrap(), [[4, 4, 0], [40, 21, 20]]);
    // unexpected bytes there: leave them alone
    let mut p = sector(0, 1);
    p[0x26] = 0xFF;
    with_crc(&mut p);
    devs()[0].mem.insert(1, p.clone());
    assert!(w.run(Job::SaveHits(vec![(1, 0, 0), (1, 0, 0)])).contains("look odd"));
    assert_eq!(sector(0, 1), p);
}

#[test]
fn a_macro_or_unknown_key_blocks_nothing() {
    for (format, off) in [(2u8, 32usize), (5, 32), (7, 48), (8, 48)] {
        let mut d = dev("ALPHA", 1, format, &[800, 1600]);
        let mut m = vec![0xFFu8; fake::SIZE];
        m[..3].copy_from_slice(&[0x20, 1, 0xFF]); // the wheel, which the editor doesn't know
        with_crc(&mut m);
        d.mem.insert(6, m.clone());
        let p = d.mem.get_mut(&1).unwrap();
        p[off + 12..off + 16].copy_from_slice(&[0, 6, 0, 0]);
        p[off + 16..off + 20].copy_from_slice(&[0x80, 2, 0, 0xA3]);
        with_crc(p);
        let _w = world(vec![d]);
        let mut w = W::new();
        assert!(w.save(&[400]).contains("saved"), "format {format}");
        assert!(w.run(Job::SetRate(500)).contains("500") || format >= 6);
        assert!(w.run(Job::SaveButtons(vec![(2, Assign::Action(Action::Mouse(8)))])).contains("saved"));
        assert_eq!(sector(0, 1)[off + 8..off + 20], [0x80, 1, 0, 8, 0, 6, 0, 0, 0x80, 2, 0, 0xA3]);
        assert_eq!(sector(0, 6), m);
    }
}

#[test]
fn macros_are_only_made_where_confirmed() {
    for format in [1u8, 4, 5, 8] {
        let _w = world(vec![dev("ALPHA", 1, format, &[800])]);
        let mut w = W::new();
        assert!(w.put_macro(3, tap("a")).contains("off for this mouse"), "format {format}");
        assert!(devs()[0].writes.is_empty());
    }
    let _w = world(vec![dev("ALPHA", 1, 7, &[800])]);
    let mut w = W::new();
    let click = macros::compile(&[S { kind: Kind::Click, text: "left click".into() }], false).unwrap();
    assert!(w.put_macro(3, click).contains("played once"));
    assert!(w.put_macro(3, tap("a")).contains("saved"));
    assert_eq!(sector(0, 1)[60..64], [0, 3, 0, 0]);
    assert_eq!(sector(0, 1)[124..128], [0, 3, 0, 0]); // the g-shift layer follows, it was the same
    assert_eq!(devs()[0].writes, [3, 1]); // macro first, then the profile that points to it
}

#[test]
fn macros_never_overwrite_anything_in_use() {
    let mut d = dev("ALPHA", 1, 2, &[800]);
    // profile 2 uses 6 and, through a jump, 7; 8 has data nobody understands
    let mut six = vec![0xFFu8; fake::SIZE];
    six[..8].copy_from_slice(&[0x43, 0, 4, 0x60, 0, 7, 0, 0]);
    with_crc(&mut six);
    let mut seven = vec![0xFFu8; fake::SIZE];
    seven[..4].copy_from_slice(&[0x44, 0, 4, 0xFF]);
    with_crc(&mut seven);
    let odd = vec![0x5A; fake::SIZE];
    let p = d.mem.get_mut(&2).unwrap();
    p[96..100].copy_from_slice(&[0, 6, 0, 0]);
    with_crc(p);
    d.mem.extend([(6, six.clone()), (7, seven.clone()), (8, odd.clone())]);
    let _w = world(vec![d]);
    let mut w = W::new();
    // nine macros on one button, one after the other: 9-15 are empty, then the unused old ones are
    // taken again, but never the one the button still points to
    let mut places = Vec::new();
    for i in 0..12u16 {
        let before = sector(0, 1)[45];
        let said = w.put_macro(3, macros::compile(&[S { kind: Kind::Wait, text: format!("{}", i + 1) }, S { kind: Kind::Tap, text: "a".into() }], false).unwrap());
        assert!(said.contains("saved"), "{said}");
        let now = sector(0, 1)[45];
        assert!(now != before && now >= 3, "{before} {now}");
        places.push(now);
    }
    assert!(places.iter().all(|p| ![1, 2, 6, 7, 8].contains(p)), "{places:?}");
    assert_eq!((sector(0, 6), sector(0, 7), sector(0, 8)), (six, seven, odd));
    // all taken: refuse and write nothing
    {
        let mut g = devs();
        let junk = vec![0x5A; fake::SIZE];
        let used = g[0].mem[&1][45] as u16;
        for s in (3..16).filter(|s| *s != used) {
            g[0].mem.insert(s, junk.clone());
        }
        g[0].writes.clear();
    }
    assert!(w.put_macro(4, tap("b")).contains("no free place"));
    assert!(devs()[0].writes.is_empty());
}

#[test]
fn cut_off_macro_save_leaves_the_old_macro_working() {
    // stop at every single piece of the two writes (16 per sector)
    for at in 0..32 {
        let _w = world(vec![dev("ALPHA", 1, 2, &[800])]);
        let mut w = W::new();
        w.put_macro(3, tap("a"));
        let (profile, first) = (sector(0, 1), sector(0, 3));
        devs()[0].die_after = Some(at);
        let said = w.put_macro(3, tap("b"));
        assert!(said.starts_with("not saved:"), "{at}: {said}");
        // never a profile that points to a broken macro
        let p = sector(0, 1);
        if crc_ok(&p) {
            assert!(crc_ok(&sector(0, p[45] as u16)), "{at}");
        }
        wake(0);
        w.reconnect();
        assert_eq!((sector(0, 1), sector(0, 3)), (profile, first), "{at}");
        assert!(is_empty(&sector(0, 4)), "{at}");
        assert_eq!(w.put_macro(3, tap("b")), "buttons saved to the mouse", "{at}");
    }
}

// ---- with the window ----

struct H {
    ctx: Context,
    app: App,
    t0: Instant,
    texts: Vec<(String, Rect, Color32)>,
    canvas: Canvas,
    theme: Option<Theme>,
}

fn walk(s: &Shape, out: &mut Vec<(String, Rect, Color32)>) {
    match s {
        Shape::Text(t) => {
            let own = t.galley.job.sections.first().map(|s| s.format.color).filter(|c| *c != Color32::PLACEHOLDER);
            out.push((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()), t.override_text_color.or(own).unwrap_or(t.fallback_color)));
        }
        Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
        _ => {}
    }
}

const VIEW: Vec2 = vec2(600.0, 780.0);

impl H {
    fn new(theme: Option<Theme>) -> H {
        let ctx = Context::default();
        let app = App::new(&ctx);
        let mut h = H { ctx, app, t0: Instant::now(), texts: vec![], canvas: Default::default(), theme };
        h.ready();
        h
    }
    fn frame(&mut self, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, VIEW)), time: Some(self.t0.elapsed().as_secs_f64()),
            events, system_theme: self.theme, focused: true, ..Default::default()
        };
        let app = &mut self.app;
        let o = self.ctx.run(raw, |c| app.show(c));
        self.texts.clear();
        for s in &o.shapes {
            walk(&s.shape, &mut self.texts);
        }
        let m = self.ctx.tessellate(o.shapes, 1.0);
        self.canvas.paint(VIEW.x as usize, VIEW.y as usize, 1.0, &m, &o.textures_delta);
    }
    fn wait(&mut self, what: &str, f: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.frame(vec![]);
            if f(&self.app) {
                break;
            }
            assert!(Instant::now() < end, "waiting for {what}: toast {:?}, title {:?}, sub {:?}", self.app.toast, self.app.title, self.app.sub);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frame(vec![]);
    }
    fn ready(&mut self) {
        self.wait("the mouse", |a| a.connected && a.mode.is_some() && !a.buttons.is_empty() && a.stages_from_mouse);
    }
    fn pos(&self, t: &str, n: usize) -> Pos2 {
        self.texts.iter().filter(|x| x.0 == t).nth(n).unwrap_or_else(|| panic!("no text {t:?} in {:?}", self.texts)).1.center()
    }
    fn click(&mut self, t: &str, n: usize) {
        let pos = self.pos(t, n);
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        (0..3).for_each(|_| self.frame(vec![])); // a new window shows up a frame later
    }
    fn sees(&self, t: &str) -> bool {
        self.texts.iter().any(|x| x.0.contains(t))
    }
    /// Set LOGIQUIT_SHOTS to a folder to look at the window.
    fn shot(&self, name: &str) {
        if let Ok(d) = std::env::var("LOGIQUIT_SHOTS") {
            let mut b = format!("P6 {} {} 255\n", VIEW.x, VIEW.y).into_bytes();
            self.canvas.px.iter().for_each(|p| b.extend(&p.to_array()[..3]));
            std::fs::write(format!("{d}/{name}.ppm"), b).unwrap();
        }
    }
}

#[test]
fn readable_in_windows_light_mode() {
    let _w = world(two());
    for (t, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        let h = H::new(Some(t));
        for (text, _, c) in h.texts.iter().filter(|x| !x.0.is_empty() && x.0 != "stage 1" && !x.0.starts_with("e.g.") && x.0 != "not affiliated with logitech") {
            assert!(*c == WHITE || *c == BLUE, "{text:?} is {c:?}");
        }
        h.shot(name);
    }
}

#[test]
fn save_right_after_switching_does_nothing() {
    let _w = world(two());
    let mut h = H::new(None);
    h.click("alpha", 1);
    h.click("beta", 0);
    assert!(!h.app.connected || h.app.title == "beta");
    if !h.app.connected {
        assert!(h.app.stages.iter().all(|s| s.is_empty()) && h.app.buttons.is_empty() && h.app.battery.is_none());
        h.app.stages[0] = "9000".into();
        h.app.stages_from_mouse = true; // even if the button could be pressed
        h.click("save stages to mouse", 0);
    }
    h.wait("beta", |a| a.title == "beta" && a.stages[0] == "400" && a.mode.is_some());
    assert_eq!((stages(0), stages(1)), (vec![800, 1600, 3200], vec![400, 500, 600]));
    assert!(devs().iter().all(|d| d.writes.is_empty()));
}

#[test]
fn edits_survive_sleep_but_not_another_mouse() {
    let _w = world(two());
    let mut h = H::new(None);
    h.app.stages[1] = "2400".into();
    h.app.stages_edited = true;
    h.app.buttons[0].choice = "volume up".into();
    devs()[0].on = false;
    h.wait("sleep", |a| !a.connected);
    assert!(h.app.sub.contains("alpha is asleep") || h.app.sub.contains("asleep or off"), "{}", h.app.sub);
    wake(0);
    h.ready();
    assert_eq!((h.app.stages[1].as_str(), h.app.buttons[0].choice.as_str()), ("2400", "volume up"));
    h.click("save to mouse", 0);
    h.wait("the save", |a| a.toast == "buttons saved to the mouse");
    assert_eq!(sector(0, 1)[32 + 16..32 + 20], [0x80, 3, 0, 0xE9]);
    assert_eq!(h.app.stages[1], "2400"); // still not saved, still there
    h.click("alpha", 1);
    h.click("beta", 0);
    h.wait("beta", |a| a.connected && a.stages[0] == "400");
    assert_eq!(h.app.stages[1], "500");
}

#[test]
fn a_failed_save_says_so() {
    let _w = world(two());
    let mut h = H::new(None);
    h.app.buttons[0].choice = "volume up".into();
    devs()[0].on = false;
    h.click("save to mouse", 0);
    h.wait("the message", |a| a.toast.starts_with("not saved:"));
    wake(0);
    h.wait("the mouse", |a| a.connected && a.mode.is_some());
    assert!(h.app.toast.starts_with("not saved:"), "{}", h.app.toast); // not replaced by "connected"
    // a refused change: the window goes back to what the mouse has
    devs()[0].fail = Some((0x8100, 1));
    h.click("software mode", 0);
    h.wait("the refusal", |a| a.toast.starts_with("not changed:") && a.mode == Some(1));
    // long messages wrap
    h.app.toast = "x y ".repeat(100);
    h.frame(vec![]);
    h.frame(vec![]);
    let t = h.app.toast.clone();
    assert!(h.texts.iter().find(|x| x.0 == t).unwrap().1.right() <= 600.0);
    h.shot("long");
}

#[test]
fn sees_what_happens_on_the_mouse() {
    let _w = world(two());
    let mut h = H::new(None);
    devs()[0].dpi = 1600; // its dpi button
    h.wait("the new dpi", |a| a.dpi_now == Some(1600) && a.active == 1);
    // a mouse turned on later
    devs().push(dev("GAMMA", 3, 2, &[800]));
    h.click("refresh", 0);
    h.wait("gamma", |a| a.mice.len() == 3);
    // no battery on the next one: nothing left over from the first
    devs()[1].battery = false;
    h.click("alpha", 1);
    h.click("beta", 0);
    h.wait("beta", |a| a.title == "beta" && a.mode.is_some());
    assert!(h.app.battery.is_none());
}

#[test]
fn bad_stage_numbers() {
    let _w = world(two());
    let mut h = H::new(None);
    for bad in ["", "70000", "abc", "0"] {
        h.app.stages[2] = bad.into();
        h.click("stage 3", 0);
        assert!(h.app.toast.contains("type a dpi in stage 3") && h.app.active == 0, "{bad}");
    }
}

#[test]
fn closing_the_window_finishes_the_save() {
    let _w = world(two());
    let mut h = H::new(None);
    h.app.stages[0] = "4000".into();
    h.click("save stages to mouse", 0);
    drop(h);
    assert_eq!(stages(0), [4000, 1600, 3200]);
    assert!(crc_ok(&sector(0, 1)));
    assert!(config::pending("4f02-00000001").is_none());
}

#[test]
fn reset_asks_first() {
    let _w = world(two());
    let mut h = H::new(None);
    h.click("reset to factory settings", 0);
    h.shot("reset");
    assert!(h.sees("can't be undone"));
    h.click("cancel", 0);
    assert!(!h.sees("yes, reset") && devs()[0].writes.is_empty());
    h.click("reset to factory settings", 0);
    h.app.stages[0] = "9000".into(); // typed but not saved: replaced too
    h.app.stages_edited = true;
    h.click("yes, reset", 0);
    h.wait("the reset", |a| a.toast == "the mouse is back to its factory settings");
    assert_eq!(stages(0), [800, 1600]);
    assert_eq!(h.app.stages[..3], ["800", "1600", ""]);
}

#[test]
fn unknown_key_and_macro_in_the_window() {
    let mut d = two();
    let p = d[0].mem.get_mut(&1).unwrap();
    p[44..48].copy_from_slice(&[0x80, 2, 0, 0xA3]);
    with_crc(p);
    let _w = world(d);
    let mut h = H::new(None);
    let i = h.app.buttons.iter().position(|b| b.keys == "key a3").unwrap();
    h.app.buttons[1 - i].choice = "mute".into();
    h.click("save to mouse", 0);
    h.wait("the save", |a| a.toast == "buttons saved to the mouse");
    h.click("save to mouse", 0);
    assert_eq!(h.app.toast, "no button was changed");
    assert_eq!(parse_keys("key a3"), Ok((0, 0xA3)));
    assert_eq!(parse_keys("ctrl+num5"), Ok((1, 0x5D)));
}

#[test]
fn making_a_macro_in_the_window() {
    let _w = world(two());
    let mut h = H::new(None);
    h.app.buttons[1].choice = MACRO_CHOICE.into();
    h.click("save to mouse", 0);
    assert!(h.app.toast.contains("add steps"));
    h.click("add steps", 0);
    h.click("done", 0);
    assert!(h.sees("add at least one key"));
    h.click("+ key", 0);
    h.app.macro_ui.as_mut().unwrap().steps[0].text = "ctrl+c".into();
    h.click("+ wait", 0);
    h.app.macro_ui.as_mut().unwrap().steps[1].text = "300".into();
    h.click("+ click", 0);
    h.click("again and again while the button is held", 0);
    h.shot("macro");
    h.click("done", 0);
    assert!(h.app.macro_ui.is_none() && h.sees("ctrl+c, left click (repeats)"));
    h.shot("macro-row");
    assert!(devs()[0].writes.is_empty()); // nothing happens before "save to mouse"
    h.click("save to mouse", 0);
    h.wait("the save", |a| a.toast == "buttons saved to the mouse");
    let p = sector(0, 1);
    let i = h.app.buttons[1].idx;
    assert_eq!(p[32 + 4 * i..36 + 4 * i], [0, 3, 0, 0]);
    let want = [0x43, 1, 6, 0x40, 0, 50, 0x44, 1, 6, 0x40, 1, 0x2C, 0x41, 0, 1, 0x40, 0, 50, 0x42, 0, 1, 0x02, 0xFF];
    assert_eq!(sector(0, 3)[..want.len()], want);
    // read back, unchanged: nothing to save; editing starts from what the mouse has
    assert_eq!(h.app.buttons[1].saved_macro, macros::decode(&mut |s| Ok(sector(0, s)), (3, 0)).unwrap());
    h.click("ctrl+c, left click (repeats)", 0);
    assert_eq!(h.app.macro_ui.as_ref().unwrap().steps.len(), 3);
    h.click("done", 0);
    h.click("save to mouse", 0);
    assert_eq!(h.app.toast, "no button was changed");
    // back to a normal button
    h.app.buttons[1].choice = "back".into();
    h.click("save to mouse", 0);
    h.wait("the save", |a| a.toast == "buttons saved to the mouse");
    assert_eq!(sector(0, 1)[32 + 4 * i..36 + 4 * i], [0x80, 1, 0, 8]);
}

#[test]
fn macro_editor_on_other_mice() {
    for (format, note, make) in [(7u8, "played once", true), (8, "making macros is off", false)] {
        let mut d = dev("ALPHA", 1, format, &[800]);
        d.mem.insert(9, tap("f").sector(fake::SIZE, Support::Full).unwrap());
        let p = d.mem.get_mut(&1).unwrap();
        p[60..64].copy_from_slice(&[0, 9, 0, 0]);
        with_crc(p);
        let _w = world(vec![d]);
        let mut h = H::new(None);
        assert!(h.sees(note), "format {format}");
        h.shot(&format!("format{format}"));
        // the macro that is there is shown in both cases, but can only be changed where it's confirmed
        h.click("f", 0);
        assert_eq!(h.app.macro_ui.is_some(), make);
        if make {
            assert!(!h.sees("+ click") && !h.sees("again and again"));
            h.shot("macro7");
        }
    }
}
