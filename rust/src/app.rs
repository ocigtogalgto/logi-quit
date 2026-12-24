use crate::config::{self, Config};
use crate::device::{lod_name, Mouse, LODS, MODE_HOST, MODE_ONBOARD};
use crate::hid::Error;
use crate::macros::{self, Macro, Step as MacroStep, Support};
use crate::onboard::{parse_keys, Action, Assign, Onboard, FUNCTIONS, MEDIA, MOUSE};
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const BLACK: Color32 = Color32::BLACK;
const WHITE: Color32 = Color32::WHITE;
const BLUE: Color32 = Color32::from_rgb(0, 184, 252);
const KEY_CHOICE: &str = "key combo...";
const MACRO_CHOICE: &str = "macro...";

const SAVING: &str = "saving to the mouse... don't unplug it";

enum Job {
    /// dpi, and which stage it was typed in
    SetDpi(u16, usize),
    SaveStages(Vec<u16>, usize),
    SetLod(u8),
    SaveHits(Vec<(u8, u8, u8)>),
    SetRate(u32),
    SetMode(u8),
    SaveButtons(Vec<(usize, Assign)>),
    Restore(std::path::PathBuf),
    Switch(String),
    /// look for mice again
    Refresh,
    SendReport { text: String, data: bool, log: Option<std::path::PathBuf> },
}

impl Job {
    /// What to say when it fails; None for jobs that don't change the mouse.
    fn failed(&self) -> Option<&'static str> {
        match self {
            Job::SaveStages(..) | Job::SaveHits(_) | Job::SaveButtons(_) => Some("not saved"),
            Job::SetDpi(..) | Job::SetLod(_) | Job::SetRate(_) | Job::SetMode(_) => Some("not changed"),
            Job::Restore(_) => Some("not restored"),
            Job::Switch(_) | Job::Refresh | Job::SendReport { .. } => None,
        }
    }
}

/// A job and the mouse it was meant for.
struct Request {
    mouse: String,
    job: Job,
}

struct Buttons {
    actions: Vec<Action>,
    macros: Vec<Option<Macro>>,
    names: Vec<String>,
    support: Support,
    format: u8,
    room: usize,
}

/// `saved` in a message: this is what the mouse holds after a save, so it replaces unsaved edits.
enum Msg {
    Device { id: String, name: String, link: String, fw: String, dmin: u16, dmax: u16, rates: Vec<u32>, lod: bool, hits: Option<(u8, u8, u8)> },
    /// id and name of every mouse, id of the one in use
    Mice(Vec<(String, String)>, String),
    Stages { stages: Vec<u16>, from_mouse: bool, note: Option<String>, saved: bool },
    State { battery: Option<(u8, String)>, dpi: Option<u16>, rate: Option<u32>, mode: Option<u8>, lod: Option<u8> },
    /// the 4-second check
    Light { battery: Option<(u8, String)>, dpi: Option<u16>, mode: Option<u8> },
    Buttons(Result<Buttons, String>, bool),
    Hits(Vec<(u8, u8, u8)>, bool),
    Toast(String),
    /// stays until the user does something else
    Problem(String),
    Backups(Vec<(std::path::PathBuf, String)>),
    ReportDone(Result<Option<std::path::PathBuf>, (String, Option<std::path::PathBuf>)>, Option<String>),
    Gone(String),
}

struct Worker {
    tx: Sender<Msg>,
    ctx: egui::Context,
    mouse: Option<Mouse>,
    /// the mouse on screen, also while it is asleep
    last: Option<(String, String)>,
    cfg: Config,
}

impl Worker {
    fn post(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }

    fn toast(&self, s: impl Into<String>) {
        self.post(Msg::Toast(s.into()));
    }

    fn run(mut self, rx: Receiver<Request>) {
        let mut last: Option<Instant> = None;
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(r) => self.handle(r),
                // the window was closed; everything that was asked for before is done by now
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                Err(_) => {}
            }
            if last.map_or(true, |t| t.elapsed() > Duration::from_secs(4)) {
                last = Some(Instant::now());
                let r = self.poll();
                self.check(r);
            }
        }
    }

    fn handle(&mut self, r: Request) {
        let failed = r.job.failed();
        if let Some(f) = failed {
            match &self.mouse {
                None => return self.post(Msg::Problem(format!("{f}: the mouse is not connected"))),
                Some(m) if m.id != r.mouse => return self.post(Msg::Problem(format!("{f}: that was for another mouse"))),
                _ => {}
            }
        }
        let res = self.job(r.job);
        if let (Err(e), Some(f)) = (&res, failed) {
            self.post(Msg::Problem(format!("{f}: {e}")));
            if let Error::Hidpp(..) = e {
                // show what the mouse really has, not what was asked for
                self.read_hits(false);
                let now = self.refresh();
                return self.check(now);
            }
        }
        self.check(res);
    }

    fn check(&mut self, r: Result<(), Error>) {
        if let Err(e) = r {
            match e {
                Error::Offline(_) | Error::NoReply | Error::Io(_) => {
                    self.mouse = None;
                    self.post(Msg::Gone(e.to_string()));
                }
                e => self.post(Msg::Problem(e.to_string())),
            }
        }
    }

    fn poll(&mut self) -> Result<(), Error> {
        match &self.mouse {
            None => self.connect(None),
            Some(m) if !m.alive() => Err(Error::Offline(8)),
            Some(m) => {
                self.post(Msg::Light { battery: m.battery(), dpi: m.get_dpi().ok(), mode: m.get_mode() });
                Ok(())
            }
        }
    }

    /// Every mouse that answers, with names that can be told apart.
    fn find() -> Result<(Vec<Mouse>, Vec<(String, String)>), Error> {
        let mice = Mouse::open_all()?;
        let mut list: Vec<(String, String)> = Vec::new();
        for m in &mice {
            let name = m.name();
            let same = mice[..list.len()].iter().zip(&list).filter(|(_, (_, n))| *n == name || n.starts_with(&format!("{name} ("))).count();
            list.push((m.id.clone(), if same > 0 { format!("{name} ({})", same + 1) } else { name }));
        }
        Ok((mice, list))
    }

    /// `pick`: the mouse the user just chose.
    fn connect(&mut self, pick: Option<String>) -> Result<(), Error> {
        let (mice, list) = Self::find()?;
        let at = |id: &str| list.iter().position(|(i, _)| i == id);
        let mut i = None;
        if let Some(p) = &pick {
            i = at(p);
            if i.is_none() {
                self.post(Msg::Problem("that mouse didn't answer. move it to wake it, then pick it again".into()));
            }
        }
        if let (None, Some((id, name))) = (i, &self.last) {
            // the mouse on screen went away: wait for it instead of silently showing another one
            // a mouse that doesn't say its number has an id that can change when it is plugged in again
            i = at(id).or_else(|| list.iter().position(|(_, n)| id.contains('-') && n == name));
            if i.is_none() {
                self.post(Msg::Mice(list, id.clone()));
                return Err(Error::Io(format!("{name} is asleep or off - move it to wake it, or pick another mouse")));
            }
        }
        // files from before v0.1.3 have the name instead of the id
        let saved = self.cfg.mouse.as_ref().and_then(|w| at(w).or_else(|| list.iter().position(|(_, n)| n == w)));
        let i = i.or(saved).unwrap_or(0);
        let (id, name) = list[i].clone();
        self.post(Msg::Mice(list, id.clone()));
        let mut m = mice.into_iter().nth(i).unwrap();
        if pick.as_ref() == Some(&id) {
            self.cfg.mouse = Some(id.clone());
            config::save(&self.cfg);
        }
        self.last = Some((id.clone(), name.clone()));
        let caps = m.dpi_caps().ok();
        self.post(Msg::Device {
            id, name,
            link: m.link.to_string(),
            fw: m.firmware(),
            dmin: caps.as_ref().map(|c| c.min).unwrap_or(0),
            dmax: caps.as_ref().map(|c| c.max).unwrap_or(0),
            rates: m.report_rates(),
            lod: m.lod_supported(),
            hits: if m.has_hits() { m.hits_caps().ok() } else { None },
        });
        self.mouse = Some(m);
        self.finish_interrupted_save();
        self.read_stages(false)?;
        self.list_backups();
        self.read_buttons(false)?;
        self.read_hits(false);
        self.refresh()
    }

    fn key(&self) -> String {
        self.mouse.as_ref().map(|m| m.name()).unwrap_or_default()
    }

    fn read_stages(&self, saved: bool) -> Result<(), Error> {
        let m = match &self.mouse { Some(m) => m, None => return Ok(()) };
        match Onboard::new(&m.h).and_then(|ob| ob.read_stages()) {
            Ok(v) => self.post(Msg::Stages { stages: v, from_mouse: true, note: None, saved }),
            Err(e) if !matches!(e, Error::Hidpp(..)) => return Err(e), // gone again; what is on screen stays
            Err(e) => {
                let v = self.cfg.stages.get(&self.key()).cloned().unwrap_or_default();
                self.post(Msg::Stages {
                    stages: v,
                    from_mouse: false,
                    note: Some(format!("can't read the stages saved on this mouse ({e}), so they can't be saved to it")),
                    saved,
                });
            }
        }
        Ok(())
    }

    fn finish_interrupted_save(&self) {
        let m = match &self.mouse { Some(m) => m, None => return };
        match Onboard::new(&m.h).and_then(|ob| ob.repair()) {
            Ok(true) => self.post(Msg::Problem("a save was cut off earlier; your previous settings were put back".into())),
            Ok(false) => {}
            Err(Error::Hidpp(9, _)) => {} // no onboard memory
            Err(e) => self.post(Msg::Problem(format!("couldn't repair a save that was cut off: {e}. try 'restore backup'"))),
        }
    }

    fn list_backups(&self) {
        let m = match &self.mouse { Some(m) => m, None => return };
        let model = match Onboard::new(&m.h).and_then(|o| o.key()) { Ok((model, _)) => model, Err(_) => return };
        let v = config::backups(&model).into_iter().map(|b| (b.path, b.label)).collect();
        self.post(Msg::Backups(v));
    }

    fn read_buttons(&self, saved: bool) -> Result<(), Error> {
        let m = match &self.mouse { Some(m) => m, None => return Ok(()) };
        let r = Onboard::new(&m.h).and_then(|ob| {
            let actions = ob.read_buttons()?;
            Ok(Buttons {
                macros: ob.read_macros(&actions)?, actions, names: ob.button_names(),
                support: ob.macro_support(), format: ob.format, room: ob.sector_size - 2,
            })
        });
        match r {
            Err(e) if !matches!(e, Error::Hidpp(..)) => return Err(e),
            r => self.post(Msg::Buttons(r.map_err(|e| e.to_string()), saved)),
        }
        Ok(())
    }

    fn read_hits(&self, saved: bool) {
        let m = match &self.mouse { Some(m) => m, None => return };
        if !m.has_hits() {
            return;
        }
        // both or nothing, so the right button's values can't end up in the left row
        let v: Result<Vec<(u8, u8, u8)>, Error> = (0..2u8).map(|b| m.get_hits(b).map(|h| (h.actuation, h.rapid, h.haptics))).collect();
        self.post(Msg::Hits(v.unwrap_or_default(), saved));
    }

    fn refresh(&self) -> Result<(), Error> {
        let m = match &self.mouse { Some(m) => m, None => return Ok(()) };
        self.post(Msg::State { battery: m.battery(), dpi: m.get_dpi().ok(), rate: m.get_rate(), mode: m.get_mode(), lod: m.get_lod() });
        Ok(())
    }

    /// Use a stage that is already saved on the mouse, staying in onboard memory.
    /// Ok(false) if that isn't possible, so the dpi has to be set in software mode.
    fn use_saved_stage(m: &Mouse, dpi: u16, i: usize) -> Result<bool, Error> {
        if m.get_mode() != Some(MODE_ONBOARD) {
            return Ok(false);
        }
        let go = || -> Result<bool, Error> {
            let ob = Onboard::new(&m.h)?;
            if ob.read_stages()?.get(i) != Some(&dpi) {
                return Ok(false);
            }
            ob.use_stage(i)?;
            for _ in 0..5 {
                if m.get_dpi()? == dpi {
                    return Ok(true);
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            Ok(false)
        };
        match go() {
            Err(Error::Hidpp(..)) => Ok(false),
            r => r,
        }
    }

    fn send_report(&self, text: String, data: bool, log: Option<std::path::PathBuf>) {
        let mut missing = None;
        let log = log.and_then(|p| {
            let name = p.file_name()?.to_string_lossy().to_string();
            match std::fs::read(&p) {
                Ok(b) => Some((name, String::from_utf8_lossy(&b).into_owned())),
                Err(_) => {
                    missing = Some("the crash log couldn't be read, so it isn't in the report".to_string());
                    None
                }
            }
        });
        let r = crate::report::Report { description: text, device_data: if data { Some(crate::report::device_dump()) } else { None }, log };
        // sending can take a minute; saving to the mouse shouldn't have to wait for it
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let saved = crate::report::save(&r).ok();
            let res = match crate::report::send(&r) {
                Ok(()) => Ok(saved),
                Err(e) => Err((e, saved)),
            };
            let _ = tx.send(Msg::ReportDone(res, missing));
            ctx.request_repaint();
        });
    }

    fn job(&mut self, job: Job) -> Result<(), Error> {
        match job {
            Job::SendReport { text, data, log } => {
                self.send_report(text, data, log);
                return Ok(());
            }
            Job::Switch(id) => {
                self.mouse = None;
                return self.connect(Some(id));
            }
            Job::Refresh => {
                match &self.mouse {
                    None => return self.connect(None),
                    Some(m) => {
                        let (_, list) = Self::find()?;
                        let n = list.len();
                        self.post(Msg::Mice(list, m.id.clone()));
                        self.toast(if n == 1 { "found 1 mouse".to_string() } else { format!("found {n} mice") });
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        let m = match self.mouse.as_mut() { Some(m) => m, None => return Ok(()) };
        match job {
            Job::SetDpi(d, i) => {
                let d = m.dpi_caps()?.snap(d);
                let text = if Self::use_saved_stage(m, d, i)? {
                    format!("using stage {}, {d} dpi", i + 1)
                } else {
                    m.set_mode(MODE_HOST)?;
                    let got = m.set_dpi(d)?;
                    format!("dpi set to {got}{} (not saved to the mouse)", if m.get_mode() == Some(MODE_HOST) { " in software mode" } else { "" })
                };
                self.refresh()?;
                self.toast(text);
            }
            Job::SaveStages(stages, active) => {
                let caps = m.dpi_caps()?;
                let s: Vec<u16> = stages.iter().map(|d| if *d == 0 { 0 } else { caps.snap(*d) }).collect();
                Onboard::new(&m.h)?.set_stages(&s, active, None)?;
                let k = self.key();
                self.cfg.stages.insert(k, stages);
                config::save(&self.cfg);
                let _ = self.read_stages(true);
                self.refresh()?;
                self.toast("dpi stages saved to the mouse");
            }
            Job::SetLod(l) => {
                m.set_lod(l)?;
                self.refresh()?;
                self.toast(format!("lift-off distance set to {}", lod_name(l)));
            }
            Job::SaveHits(v) => {
                let saved = m.save_hits(&v)?;
                self.read_hits(true);
                self.refresh()?;
                self.toast(if saved { "hits settings saved to the mouse" } else { "hits settings changed, until the mouse is turned off" });
            }
            Job::SetRate(hz) => {
                let got = m.set_rate(hz)?;
                self.refresh()?;
                self.toast(format!("polling rate set to {got} hz"));
            }
            Job::SetMode(mode) => {
                m.set_mode(mode)?;
                self.refresh()?;
                self.toast(if mode == MODE_ONBOARD { "using onboard memory" } else { "software mode" });
                return Ok(());
            }
            Job::SaveButtons(changes) => {
                Onboard::new(&m.h)?.set_buttons(&changes)?;
                let _ = self.read_buttons(true);
                self.refresh()?;
                self.toast("buttons saved to the mouse");
            }
            Job::Restore(path) => {
                let ob = Onboard::new(&m.h)?;
                let b = config::backups(&ob.key()?.0).into_iter().find(|b| b.path == path);
                let text = match b {
                    Some(b) => {
                        ob.restore(&b)?;
                        format!("restored the backup from {}", b.label)
                    }
                    None => "that backup is gone".into(),
                };
                let _ = self.read_stages(true);
                let _ = self.read_buttons(true);
                self.read_hits(true);
                self.refresh()?;
                self.toast(text);
            }
            Job::Switch(_) | Job::Refresh | Job::SendReport { .. } => {}
        }
        self.list_backups();
        Ok(())
    }
}

#[derive(PartialEq)]
enum Step {
    Describe,
    Preview,
    Data,
    Confirm,
    Sending,
    Done(String),
}

struct ReportUi {
    step: Step,
    text: String,
    data: bool,
    log: Option<std::path::PathBuf>,
    use_log: bool,
}

struct BtnRow {
    idx: usize,
    name: String,
    /// what the mouse holds
    saved: (String, String),
    saved_macro: Option<Macro>,
    choice: String,
    keys: String,
    /// a macro made or changed here, not on the mouse yet
    new_macro: Option<Macro>,
}

impl BtnRow {
    fn changed(&self) -> bool {
        self.choice != self.saved.0 || (self.choice == KEY_CHOICE && self.keys != self.saved.1) || (self.choice == MACRO_CHOICE && self.new_macro.is_some())
    }
}

/// The open macro editor.
struct MacroUi {
    row: usize,
    title: String,
    steps: Vec<MacroStep>,
    repeat: bool,
    error: String,
}

pub struct App {
    jobs: Option<Sender<Request>>,
    worker: Option<std::thread::JoinHandle<()>>,
    rx: Receiver<Msg>,
    connected: bool,
    /// the mouse whose settings are on screen
    id: String,
    title: String,
    sub: String,
    mice: Vec<(String, String)>,
    current: String,
    battery: Option<(u8, String)>,
    dpi_now: Option<u16>,
    stages: Vec<String>,
    stages_edited: bool,
    stages_from_mouse: bool,
    stages_note: Option<String>,
    active: usize,
    rates: Vec<u32>,
    rate: Option<u32>,
    lod_ok: bool,
    lod: Option<u8>,
    hits_caps: Option<(u8, u8, u8)>,
    hits: Vec<(u8, u8, u8)>,
    hits_edited: bool,
    buttons: Vec<BtnRow>,
    buttons_err: Option<String>,
    macro_support: Support,
    macro_room: usize,
    macro_note: Option<String>,
    macro_ui: Option<MacroUi>,
    mode: Option<u8>,
    toast: String,
    /// the message is about something that went wrong; "connected" must not replace it
    problem: bool,
    backups: Vec<(std::path::PathBuf, String)>,
    backup_pick: usize,
    report: Option<ReportUi>,
}

fn choices(macros: bool) -> Vec<String> {
    let mut v: Vec<String> = MOUSE.iter().map(|(n, _)| n.to_string()).collect();
    v.push(KEY_CHOICE.into());
    if macros {
        v.push(MACRO_CHOICE.into());
    }
    v.extend(MEDIA.iter().map(|(n, _)| n.to_string()));
    v.extend(FUNCTIONS.iter().map(|(n, _)| n.to_string()));
    v.push("disabled".into());
    v
}

fn choice_action(c: &str, keys: &str) -> Result<Option<Action>, String> {
    if c == KEY_CHOICE {
        let (m, k) = parse_keys(keys)?;
        return Ok(Some(Action::Keys(m, k)));
    }
    if c == "disabled" {
        return Ok(Some(Action::Disabled));
    }
    if let Some((_, v)) = MOUSE.iter().find(|(n, _)| *n == c) {
        return Ok(Some(Action::Mouse(*v)));
    }
    if let Some((_, v)) = MEDIA.iter().find(|(n, _)| *n == c) {
        return Ok(Some(Action::Media(*v)));
    }
    if let Some((_, v)) = FUNCTIONS.iter().find(|(n, _)| *n == c) {
        return Ok(Some(Action::Function(*v)));
    }
    Ok(None)
}

impl Drop for App {
    fn drop(&mut self) {
        self.finish();
    }
}

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        let ctx = ctx.clone();
        // egui follows the windows setting otherwise, and the light theme isn't styled
        ctx.set_theme(egui::Theme::Dark);
        let mut v = egui::Visuals::dark();
        v.panel_fill = BLACK;
        v.window_fill = BLACK;
        v.extreme_bg_color = BLACK;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
            w.rounding = egui::Rounding::ZERO;
            w.bg_fill = BLACK;
            w.weak_bg_fill = BLACK;
            w.bg_stroke = egui::Stroke::new(1.0_f32, WHITE);
            w.fg_stroke = egui::Stroke::new(1.0_f32, WHITE);
        }
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(0.0_f32, BLACK);
        v.selection.bg_fill = WHITE;
        v.selection.stroke = egui::Stroke::new(1.0_f32, BLACK);
        v.window_rounding = egui::Rounding::ZERO;
        v.menu_rounding = egui::Rounding::ZERO;
        ctx.set_visuals_of(egui::Theme::Dark, v);
        let (jtx, jrx) = channel();
        let (mtx, mrx) = channel();
        let w = Worker { tx: mtx, ctx: ctx.clone(), mouse: None, last: None, cfg: config::load() };
        let worker = std::thread::spawn(move || w.run(jrx));
        let mut app = App {
            jobs: Some(jtx), worker: Some(worker), rx: mrx,
            stages: vec![], stages_edited: false, stages_from_mouse: false, stages_note: None, active: 0,
            connected: false, id: String::new(), title: "looking for your mouse...".into(), sub: String::new(),
            mice: vec![], current: String::new(), battery: None, dpi_now: None,
            rates: vec![], rate: None, lod_ok: false, lod: None, hits_caps: None, hits: vec![], hits_edited: false,
            buttons: vec![], buttons_err: None, macro_support: Support::No, macro_room: 0, macro_note: None, macro_ui: None,
            mode: None, toast: String::new(), problem: false,
            backups: vec![], backup_pick: 0, report: None,
        };
        app.clear();
        app
    }

    /// Let a running save finish before the program ends; a save cut in half can damage the profile.
    pub fn finish(&mut self) {
        self.jobs = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }

    /// Forget everything that belongs to one mouse.
    fn clear(&mut self) {
        self.stages = vec![String::new(); 5];
        self.stages_edited = false;
        self.stages_from_mouse = false;
        self.stages_note = Some("waiting for the mouse".into());
        self.active = 0;
        (self.battery, self.dpi_now, self.rate, self.lod, self.mode) = (None, None, None, None, None);
        self.rates.clear();
        self.lod_ok = false;
        self.hits_caps = None;
        self.hits.clear();
        self.hits_edited = false;
        self.buttons.clear();
        self.buttons_err = None;
        self.macro_ui = None;
        self.macro_note = None;
        self.backups.clear();
        self.backup_pick = 0;
    }

    fn say(&mut self, text: impl Into<String>, problem: bool) {
        self.toast = text.into();
        self.problem = problem;
    }

    fn send(&mut self, job: Job) -> bool {
        if !self.connected && job.failed().is_some() {
            self.say("mouse not connected", true);
            return false;
        }
        if let Some(j) = &self.jobs {
            let _ = j.send(Request { mouse: self.id.clone(), job });
        }
        self.problem = false;
        true
    }

    fn show_dpi(&mut self, d: u16) {
        if self.dpi_now != Some(d) {
            self.dpi_now = Some(d);
            self.mark_stage();
        }
    }

    fn mark_stage(&mut self) {
        if let Some(d) = self.dpi_now {
            if let Some(i) = self.stages.iter().position(|s| s.trim() == d.to_string()) {
                self.active = i;
            }
        }
    }

    fn pump(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Device { id, name, link, fw, dmin, dmax, rates, lod, hits } => {
                    if id != self.id {
                        self.clear();
                        self.id = id;
                    }
                    self.connected = true;
                    self.title = name.to_lowercase();
                    self.sub = format!("{link}   firmware: {fw}   dpi {dmin}-{dmax}").to_lowercase();
                    self.rates = rates;
                    self.lod_ok = lod;
                    self.hits_caps = hits;
                    if !self.problem {
                        self.toast = "connected".into();
                    }
                }
                Msg::Stages { stages, from_mouse, note, saved } => {
                    self.stages_from_mouse = from_mouse;
                    self.stages_note = note;
                    if saved || !self.stages_edited {
                        self.stages_edited = false;
                        self.stages = (0..5).map(|i| match stages.get(i) {
                            Some(d) if *d > 0 => d.to_string(),
                            _ => String::new(),
                        }).collect();
                        self.mark_stage();
                    }
                }
                Msg::Mice(n, c) => {
                    self.mice = n;
                    self.current = c;
                }
                Msg::State { battery, dpi, rate, mode, lod } => {
                    (self.battery, self.rate, self.mode, self.lod) = (battery, rate, mode, lod);
                    if let Some(d) = dpi {
                        self.show_dpi(d);
                    }
                }
                Msg::Light { battery, dpi, mode } => {
                    if battery.is_some() {
                        self.battery = battery;
                    }
                    if mode.is_some() {
                        self.mode = mode;
                    }
                    if let Some(d) = dpi {
                        self.show_dpi(d);
                    }
                }
                Msg::Buttons(Ok(b), saved) => self.show_buttons(b, saved),
                Msg::Buttons(Err(e), _) => {
                    self.buttons.clear();
                    self.macro_ui = None;
                    self.buttons_err = Some(e);
                }
                Msg::Hits(v, saved) => {
                    if saved || !self.hits_edited || self.hits.len() != v.len() {
                        self.hits = v;
                        self.hits_edited = false;
                    }
                }
                Msg::ReportDone(r, missing) => {
                    if let Some(ui) = &mut self.report {
                        let mut text = match r {
                            Ok(Some(p)) => format!("sent. thank you!\n\na copy is saved at:\n{}", p.display()),
                            Ok(None) => "sent. thank you!\n\na copy couldn't be saved on this pc.".into(),
                            Err((e, Some(p))) => format!(
                                "couldn't send: {e}.\n\nyour report is saved at:\n{}\n\nyou can try again later, or post it at:\n{}",
                                p.display(), crate::report::ISSUES_URL),
                            Err((e, None)) => format!("couldn't send or save the report: {e}.\n\nyou can describe the problem at:\n{}", crate::report::ISSUES_URL),
                        };
                        if let Some(m) = missing {
                            text.push_str(&format!("\n\n{m}."));
                        }
                        ui.step = Step::Done(text);
                    }
                }
                Msg::Backups(v) => {
                    self.backups = v;
                    self.backup_pick = 0;
                }
                Msg::Toast(t) => self.say(t.to_lowercase(), false),
                Msg::Problem(t) => self.say(t.to_lowercase(), true),
                Msg::Gone(t) => {
                    self.connected = false;
                    self.title = "mouse not connected".into();
                    self.sub = t.to_lowercase();
                    self.battery = None;
                    if !self.problem {
                        self.toast.clear();
                    }
                }
            }
        }
    }

    fn show_buttons(&mut self, b: Buttons, saved: bool) {
        self.buttons_err = None;
        self.macro_support = b.support;
        self.macro_room = b.room;
        self.macro_note = match b.support {
            Support::Full => None,
            Support::KeysOnly => Some("macros on this mouse: keys and waits, played once. clicks and repeating aren't confirmed here".into()),
            Support::No => Some(format!("making macros is off for this mouse: not confirmed yet for its kind of memory (format {})", b.format)),
        };
        let mut idx: Vec<usize> = (3..b.actions.len()).collect();
        idx.sort_by_key(|i| (match b.names[*i].as_str() { "forward button" => 0, "back button" => 1, _ => 2 }, *i));
        let mut old = std::mem::take(&mut self.buttons);
        self.buttons = idx.into_iter().map(|i| {
            let now = match &b.actions[i] {
                Action::Keys(m, k) => (KEY_CHOICE.to_string(), crate::onboard::keys_text(*m, *k)),
                Action::Macro(..) => (MACRO_CHOICE.to_string(), String::new()),
                a => (a.label(), String::new()),
            };
            let mut row = BtnRow {
                idx: i, name: b.names[i].clone(), choice: now.0.clone(), keys: now.1.clone(), saved: now,
                saved_macro: b.macros[i].clone(), new_macro: None,
            };
            // keep what the user typed but didn't save, when the same mouse comes back
            if let Some(o) = old.iter_mut().find(|o| o.idx == i && !saved && o.changed()) {
                (row.choice, row.keys, row.new_macro) = (std::mem::take(&mut o.choice), std::mem::take(&mut o.keys), o.new_macro.take());
            }
            row
        }).collect();
    }
}

fn default_text(k: macros::Kind) -> &'static str {
    match k {
        macros::Kind::Wait => "50",
        k if k.is_mouse() => MOUSE[0].0,
        _ => "",
    }
}

fn head(ui: &mut egui::Ui, t: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(t).color(BLUE).size(15.0).strong());
    ui.add_space(4.0);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        self.show(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.finish();
    }
}

impl App {
    /// Draw one frame; used by both the OpenGL and the software window.
    pub fn show(&mut self, ctx: &egui::Context) {
        self.pump();
        egui::TopBottomPanel::bottom("bar").frame(egui::Frame::none().fill(BLACK).inner_margin(12.0)).show(ctx, |ui| {
            if !self.toast.is_empty() {
                ui.label(&self.toast); // its own lines, so a long message is never cut off
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if ui.button("send report").clicked() && self.report.is_none() {
                    let log = crate::crash::newest_log();
                    self.report = Some(ReportUi { step: Step::Describe, text: String::new(), data: true, use_log: false, log });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(concat!("v", env!("CARGO_PKG_VERSION")));
                    ui.label(RichText::new("not affiliated with logitech").weak());
                });
            });
        });
        self.report_window(ctx);
        self.macro_window(ctx);
        egui::CentralPanel::default().frame(egui::Frame::none().fill(BLACK).inner_margin(18.0)).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.body(ui));
        });
    }
}

impl App {
    fn report_window(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let mut send: Option<Job> = None;
        if let Some(r) = &mut self.report {
            egui::Window::new("send a report")
                .collapsible(false)
                .resizable(false)
                .default_width(460.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(egui::Frame::window(&ctx.style()).fill(BLACK).stroke(egui::Stroke::new(1.0_f32, WHITE)))
                .show(ctx, |ui| match &r.step {
                    Step::Describe => {
                        ui.label("describe the issue in as much detail as you can: which mouse, what you did, what happened.");
                        ui.add(egui::TextEdit::multiline(&mut r.text).desired_rows(8).desired_width(440.0).char_limit(crate::report::MAX_TEXT));
                        ui.label(format!("{} / {}", r.text.chars().count(), crate::report::MAX_TEXT));
                        ui.horizontal(|ui| {
                            if ui.button("cancel").clicked() { close = true; }
                            if ui.add_enabled(!r.text.trim().is_empty(), egui::Button::new("next")).clicked() { r.step = Step::Preview; }
                        });
                    }
                    Step::Preview => {
                        ui.label("this is what you wrote:");
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| { ui.label(r.text.trim()); });
                        ui.horizontal(|ui| {
                            if ui.button("edit").clicked() { r.step = Step::Describe; }
                            if ui.button("looks good").clicked() { r.step = Step::Data; }
                        });
                    }
                    Step::Data => {
                        ui.label("include your mouse's device data? it helps add support for your mouse.");
                        ui.label("it's read-only: usb ids, model name, firmware, supported features, battery, dpi and the settings saved on the mouse (buttons, dpi, polling rate). no serial numbers, no profile names, no files.");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut r.data, true, "yes, include it");
                            ui.radio_value(&mut r.data, false, "no");
                        });
                        if r.log.is_some() {
                            ui.checkbox(&mut r.use_log, "also attach the newest crash log");
                        }
                        ui.horizontal(|ui| {
                            if ui.button("back").clicked() { r.step = Step::Preview; }
                            if ui.button("next").clicked() { r.step = Step::Confirm; }
                        });
                    }
                    Step::Confirm => {
                        ui.label("ready to send:");
                        ui.label(format!("  - your description ({} characters)", r.text.trim().chars().count()));
                        ui.label(if r.data { "  - device data" } else { "  - no device data" });
                        if r.use_log && r.log.is_some() { ui.label("  - the newest crash log"); }
                        ui.add_space(6.0);
                        ui.label("it goes to the logi quit developer's discord channel. don't include passwords or personal details.");
                        ui.horizontal(|ui| {
                            if ui.button("back").clicked() { r.step = Step::Data; }
                            if ui.button("send report").clicked() {
                                send = Some(Job::SendReport {
                                    text: r.text.trim().to_string(),
                                    data: r.data,
                                    log: if r.use_log { r.log.clone() } else { None },
                                });
                                r.step = Step::Sending;
                            }
                        });
                    }
                    Step::Sending => {
                        ui.label("sending... (reading device data can take a few seconds)");
                    }
                    Step::Done(msg) => {
                        ui.label(msg.as_str());
                        if ui.button("close").clicked() { close = true; }
                    }
                });
        }
        if let Some(j) = send {
            self.send(j);
        }
        if close {
            self.report = None;
        }
    }

    fn macro_window(&mut self, ctx: &egui::Context) {
        let Some(m) = &mut self.macro_ui else { return };
        let full = self.macro_support == Support::Full;
        let before = (m.steps.clone(), m.repeat);
        let (mut close, mut keep) = (false, None);
        egui::Window::new(m.title.as_str())
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(egui::Frame::window(&ctx.style()).fill(BLACK).stroke(egui::Stroke::new(1.0_f32, WHITE)))
            .show(ctx, |ui| {
                ui.set_min_width(440.0);
                ui.label("the mouse plays these steps when you press the button.");
                head(ui, "steps");
                let (mut remove, mut up) = (None, None);
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    egui::Grid::new("macro steps").spacing([8.0, 6.0]).min_col_width(20.0).show(ui, |ui| {
                        for (i, s) in m.steps.iter_mut().enumerate() {
                            ui.label(format!("{}", i + 1));
                            let before = s.kind;
                            egui::ComboBox::from_id_salt(("kind", i)).width(120.0).selected_text(s.kind.label()).show_ui(ui, |ui| {
                                for (k, n) in macros::KINDS.iter().filter(|(k, _)| full || !k.is_mouse()) {
                                    ui.selectable_value(&mut s.kind, *k, *n);
                                }
                            });
                            if s.kind != before && (s.kind.is_mouse() != before.is_mouse() || (s.kind == macros::Kind::Wait) != (before == macros::Kind::Wait)) {
                                s.text = default_text(s.kind).into();
                            }
                            if s.kind.is_mouse() {
                                egui::ComboBox::from_id_salt(("mouse", i)).width(140.0).selected_text(s.text.clone()).show_ui(ui, |ui| {
                                    for (n, _) in MOUSE {
                                        ui.selectable_value(&mut s.text, n.to_string(), *n);
                                    }
                                });
                            } else {
                                let hint = if s.kind == macros::Kind::Wait { "ms" } else { "e.g. ctrl+c" };
                                ui.add_sized([140.0, 18.0], egui::TextEdit::singleline(&mut s.text).hint_text(hint));
                            }
                            ui.label(if s.kind == macros::Kind::Wait { "ms" } else { "" });
                            if ui.add_enabled(i > 0, egui::Button::new("up")).clicked() { up = Some(i); }
                            if ui.button("remove").clicked() { remove = Some(i); }
                            ui.end_row();
                        }
                    });
                });
                if let Some(i) = up { m.steps.swap(i, i - 1); }
                if let Some(i) = remove { m.steps.remove(i); }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let mut add = |ui: &mut egui::Ui, text: &str, kind| {
                        if ui.button(text).clicked() {
                            m.steps.push(MacroStep { kind, text: default_text(kind).into() });
                        }
                    };
                    add(ui, "+ key", macros::Kind::Tap);
                    if full {
                        add(ui, "+ click", macros::Kind::Click);
                    }
                    add(ui, "+ wait", macros::Kind::Wait);
                });
                if full {
                    head(ui, "play");
                    ui.radio_value(&mut m.repeat, false, "once");
                    ui.radio_value(&mut m.repeat, true, "again and again while the button is held");
                }
                if before != (m.steps.clone(), m.repeat) {
                    m.error.clear();
                }
                ui.add_space(6.0);
                let made = macros::compile(&m.steps, m.repeat);
                if let Ok(x) = &made {
                    ui.label(format!("{} of {} bytes used", x.len(), self.macro_room));
                }
                if !m.error.is_empty() {
                    ui.label(&m.error);
                }
                ui.horizontal(|ui| {
                    if ui.button("cancel").clicked() { close = true; }
                    if ui.button("done").clicked() {
                        match made.and_then(|x| x.sector(self.macro_room + 2, self.macro_support).map(|_| x)) {
                            Ok(x) => keep = Some(x),
                            Err(e) => m.error = e,
                        }
                    }
                    ui.label("then press 'save to mouse' under buttons");
                });
            });
        if let Some(x) = keep {
            if let Some(r) = self.buttons.iter_mut().find(|r| r.idx == m.row) {
                r.new_macro = (Some(&x) != r.saved_macro.as_ref()).then_some(x);
            }
            close = true;
        }
        if close {
            self.macro_ui = None;
        }
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.title).color(BLUE).size(22.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("refresh").on_hover_text("look for mice again").clicked() {
                    self.send(Job::Refresh);
                }
            });
        });
        ui.label(RichText::new(&self.sub).color(BLUE));
        if self.mice.len() > 1 || (!self.connected && !self.mice.is_empty()) {
            ui.horizontal(|ui| {
                ui.label("mouse");
                let mut pick = self.current.clone();
                let name = |id: &str| self.mice.iter().find(|(i, _)| i == id).map(|(_, n)| n.to_lowercase()).unwrap_or("pick a mouse".into());
                egui::ComboBox::from_id_salt("mouse").width(190.0).selected_text(name(&pick)).show_ui(ui, |ui| {
                    for (id, n) in &self.mice {
                        ui.selectable_value(&mut pick, id.clone(), n.to_lowercase());
                    }
                });
                if pick != self.current {
                    self.current = pick.clone();
                    // nothing on screen belongs to the new mouse, so nothing can be saved until it answers
                    self.connected = false;
                    self.clear();
                    self.title = "connecting...".into();
                    self.sub.clear();
                    self.say("", false);
                    self.send(Job::Switch(pick));
                }
            });
        }

        head(ui, "battery");
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(176.0, 18.0), egui::Sense::hover());
            let p = ui.painter();
            p.rect_stroke(egui::Rect::from_min_size(rect.min, egui::vec2(170.0, 18.0)), 0.0, egui::Stroke::new(1.0_f32, WHITE));
            p.rect_filled(egui::Rect::from_min_size(rect.min + egui::vec2(170.0, 5.0), egui::vec2(4.0, 8.0)), 0.0, WHITE);
            if let Some((pct, _)) = &self.battery {
                let w = 166.0 * (*pct as f32 / 100.0);
                p.rect_filled(egui::Rect::from_min_size(rect.min + egui::vec2(2.0, 2.0), egui::vec2(w, 14.0)), 0.0, WHITE);
            }
            ui.label(match &self.battery { Some((p, s)) => format!("{p}%   {s}"), None => "-".into() });
        });

        head(ui, "dpi");
        ui.label(match self.dpi_now { Some(d) => format!("current: {d} dpi"), None => "current: -".into() });
        if let Some(n) = &self.stages_note {
            ui.label(n);
        }
        ui.horizontal(|ui| {
            for i in 0..5 {
                ui.vertical(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.stages[i]).desired_width(60.0).horizontal_align(egui::Align::Center));
                    let on = i == self.active;
                    let b = egui::Button::new(RichText::new(format!("stage {}", i + 1)).color(if on { BLACK } else { WHITE }))
                        .fill(if on { WHITE } else { BLACK }).min_size(egui::vec2(60.0, 0.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    self.stages_edited |= r.changed();
                    if ui.add(b).clicked() || enter {
                        match self.stages[i].trim().parse::<u16>() {
                            Ok(d) if d > 0 => {
                                if self.send(Job::SetDpi(d, i)) {
                                    self.active = i;
                                }
                            }
                            _ => self.say(format!("type a dpi in stage {} first, up to 65535", i + 1), true),
                        }
                    }
                });
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let save = ui.add_enabled(self.stages_from_mouse, egui::Button::new("save stages to mouse"));
            if save.clicked() {
                let parsed: Result<Vec<u16>, _> = self.stages.iter()
                    .map(|s| if s.trim().is_empty() { Ok(0) } else { s.trim().parse::<u16>() })
                    .collect();
                match parsed {
                    Ok(v) if v.iter().any(|d| *d > 0) => {
                        let a = self.active;
                        if self.send(Job::SaveStages(v, a)) {
                            self.say(SAVING, false);
                        }
                    }
                    Ok(_) => self.say("enter at least one dpi stage", true),
                    Err(_) => self.say("dpi stages must be numbers up to 65535", true),
                }
            }
            if self.lod_ok {
                ui.add_space(12.0);
                ui.label("lift-off distance");
                let old = self.lod.unwrap_or(0);
                let mut l = old;
                egui::ComboBox::from_id_salt("lod").selected_text(lod_name(l)).show_ui(ui, |ui| {
                    for (v, n) in LODS {
                        ui.selectable_value(&mut l, v, n);
                    }
                });
                if l != old {
                    if self.send(Job::SetLod(l)) {
                        self.lod = Some(l);
                    }
                }
            }
        });

        if let Some((ma, mr, mh)) = self.hits_caps {
            head(ui, "hits");
            egui::Grid::new("hits").spacing([16.0, 6.0]).show(ui, |ui| {
                ui.label("");
                ui.label("actuation");
                ui.label("rapid trigger");
                ui.label("haptics");
                ui.end_row();
                for (b, name) in ["left click", "right click"].iter().enumerate() {
                    if b >= self.hits.len() {
                        break;
                    }
                    ui.label(*name);
                    let h = &mut self.hits[b];
                    self.hits_edited |= ui.add(egui::DragValue::new(&mut h.0).range(1..=ma)).changed();
                    self.hits_edited |= ui.add(egui::DragValue::new(&mut h.1).range(0..=mr)).changed();
                    self.hits_edited |= ui.add(egui::DragValue::new(&mut h.2).range(0..=mh)).changed();
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                if ui.button("save to mouse").clicked() && !self.hits.is_empty() {
                    let v = self.hits.clone();
                    if self.send(Job::SaveHits(v)) {
                        self.say(SAVING, false);
                    }
                }
                ui.label("actuation 1 = shallowest, rapid trigger 0 = off, haptics 0 = off");
            });
        }

        if !self.rates.is_empty() {
            head(ui, "polling rate");
            ui.horizontal_wrapped(|ui| {
                let rates = self.rates.clone();
                for hz in rates {
                    if ui.radio(self.rate == Some(hz), format!("{hz} hz")).clicked() && self.rate != Some(hz) {
                        if self.send(Job::SetRate(hz)) {
                            self.rate = Some(hz);
                        }
                    }
                }
            });
        }

        head(ui, "buttons");
        if let Some(e) = &self.buttons_err {
            ui.label(format!("not available: {e}").to_lowercase());
        } else {
            let all = choices(self.macro_support != Support::No);
            let mut edit = None;
            egui::Grid::new("btns").spacing([10.0, 6.0]).show(ui, |ui| {
                for row in self.buttons.iter_mut() {
                    ui.label(&row.name);
                    egui::ComboBox::from_id_salt(("btn", row.idx)).width(190.0).selected_text(row.choice.clone()).show_ui(ui, |ui| {
                        for c in &all {
                            ui.selectable_value(&mut row.choice, c.clone(), c);
                        }
                        if !all.contains(&row.saved.0) {
                            ui.selectable_value(&mut row.choice, row.saved.0.clone(), row.saved.0.clone());
                        }
                    });
                    if row.choice == MACRO_CHOICE {
                        let m = row.new_macro.as_ref().or(row.saved_macro.as_ref());
                        let from_mouse = row.new_macro.is_none() && row.saved.0 == MACRO_CHOICE;
                        let text = m.map(|m| m.summary()).unwrap_or(if from_mouse { "can't be shown, stays as it is".into() } else { "add steps".into() });
                        let editable = self.macro_support != Support::No && match m { Some(m) => macros::steps(m).is_some(), None => !from_mouse };
                        if !editable {
                            ui.label(text);
                        } else if ui.button(text).clicked() {
                            edit = Some((row.idx, row.name.clone(), m.cloned()));
                        }
                    } else {
                        ui.add_enabled_ui(row.choice == KEY_CHOICE, |ui| {
                            ui.add_sized([150.0, 18.0], egui::TextEdit::singleline(&mut row.keys).hint_text("e.g. ctrl+c"));
                        });
                    }
                    ui.end_row();
                }
            });
            if let Some((row, name, m)) = edit {
                self.say("", false);
                let m = m.unwrap_or_default();
                self.macro_ui = Some(MacroUi {
                    row, title: format!("macro for the {name}"), steps: macros::steps(&m).unwrap_or_default(), repeat: m.repeat, error: String::new(),
                });
            }
            if let Some(n) = &self.macro_note {
                ui.label(RichText::new(n).weak());
            }
            ui.add_space(6.0);
            if ui.button("save to mouse").clicked() {
                self.save_buttons();
            }
        }

        head(ui, "mode");
        let mut mode = self.mode.unwrap_or(MODE_ONBOARD);
        let before = mode;
        ui.radio_value(&mut mode, MODE_ONBOARD, "onboard memory");
        ui.radio_value(&mut mode, MODE_HOST, "software mode");
        if mode != before {
            if self.send(Job::SetMode(mode)) {
                self.mode = Some(mode);
            }
        }

        head(ui, "backups");
        if self.backups.is_empty() {
            ui.label("no backups yet. one is made automatically before every save to the mouse");
        } else {
            ui.horizontal(|ui| {
                let pick = self.backup_pick.min(self.backups.len() - 1);
                let mut sel = pick;
                egui::ComboBox::from_id_salt("backups").width(260.0).selected_text(self.backups[pick].1.clone()).show_ui(ui, |ui| {
                    for (i, (_, label)) in self.backups.iter().enumerate() {
                        ui.selectable_value(&mut sel, i, label);
                    }
                });
                self.backup_pick = sel;
                if ui.button("restore backup").clicked() {
                    let p = self.backups[sel].0.clone();
                    if self.send(Job::Restore(p)) {
                        self.say("restoring... don't unplug the mouse", false);
                    }
                }
            });
        }
    }

    /// Only the buttons that were changed, so one the app can't show never blocks the others.
    fn save_buttons(&mut self) {
        let mut changes = Vec::new();
        for r in self.buttons.iter().filter(|r| r.changed()) {
            if r.choice == MACRO_CHOICE {
                match &r.new_macro {
                    Some(m) => changes.push((r.idx, Assign::NewMacro(m.clone()))),
                    None => return self.say(format!("{}: add steps to the macro first", r.name), true),
                }
                continue;
            }
            match choice_action(&r.choice, &r.keys) {
                Ok(Some(a)) => changes.push((r.idx, Assign::Action(a))),
                Ok(None) => {}
                Err(e) => return self.say(format!("{}: {e}", r.name), true),
            }
        }
        if changes.is_empty() {
            self.say("no button was changed", false);
        } else if self.send(Job::SaveButtons(changes)) {
            self.say(SAVING, false);
        }
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
