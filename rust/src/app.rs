use crate::config::{self, Config};
use crate::device::{lod_name, Mouse, LODS, MODE_HOST, MODE_ONBOARD};
use crate::hid::Error;
use crate::onboard::{parse_keys, Action, Onboard, FUNCTIONS, MEDIA, MOUSE};
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const BLACK: Color32 = Color32::BLACK;
const WHITE: Color32 = Color32::WHITE;
const BLUE: Color32 = Color32::from_rgb(0, 184, 252);
const KEY_CHOICE: &str = "key combo...";

enum Job {
    SetDpi(u16),
    SaveStages(Vec<u16>, usize),
    SetLod(u8),
    SaveHits(Vec<(u8, u8, u8)>),
    SetRate(u32),
    SetMode(u8),
    SaveButtons(Vec<(usize, Action)>),
    Switch(String),
    Restore(std::path::PathBuf),
    SendReport { text: String, data: bool, log: Option<std::path::PathBuf> },
}

enum Msg {
    Device { name: String, link: String, fw: String, dmin: u16, dmax: u16, rates: Vec<u32>, lod: bool, hits: Option<(u8, u8, u8)> },
    Mice(Vec<String>, String),
    Stages { stages: Vec<u16>, from_mouse: bool, note: Option<String> },
    State { battery: Option<(u8, String)>, dpi: Option<u16>, rate: Option<u32>, mode: Option<u8>, lod: Option<u8> },
    Buttons(Result<(Vec<Action>, Vec<String>), String>),
    Hits(Vec<(u8, u8, u8)>),
    Toast(String),
    Backups(Vec<(std::path::PathBuf, String)>),
    ReportDone(Result<std::path::PathBuf, (String, Option<std::path::PathBuf>)>),
    Gone(String),
}

struct Worker {
    tx: Sender<Msg>,
    ctx: egui::Context,
    mouse: Option<Mouse>,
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

    fn run(mut self, rx: Receiver<Job>) {
        let mut last = Instant::now() - Duration::from_secs(10);
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(job) => {
                    let r = self.job(job);
                    self.check(r);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                Err(_) => {}
            }
            if last.elapsed() > Duration::from_secs(4) {
                last = Instant::now();
                let r = self.poll();
                self.check(r);
            }
        }
    }

    fn check(&mut self, r: Result<(), Error>) {
        if let Err(e) = r {
            match e {
                Error::Offline(_) | Error::NoReply | Error::Io(_) => {
                    self.mouse = None;
                    self.post(Msg::Gone(e.to_string()));
                }
                e => self.toast(e.to_string()),
            }
        }
    }

    fn poll(&mut self) -> Result<(), Error> {
        match &self.mouse {
            None => self.connect(),
            Some(m) if !m.alive() => Err(Error::Offline(8)),
            Some(_) => self.refresh(true),
        }
    }

    fn connect(&mut self) -> Result<(), Error> {
        let mice = Mouse::open_all()?;
        let names: Vec<String> = mice.iter().map(|m| m.name()).collect();
        let pick = self.cfg.mouse.as_ref().and_then(|w| names.iter().position(|n| n == w)).unwrap_or(0);
        let mut m = mice.into_iter().nth(pick).unwrap();
        self.post(Msg::Mice(names.clone(), names[pick].clone()));
        let caps = m.dpi_caps().ok();
        self.post(Msg::Device {
            name: names[pick].clone(),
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
        self.read_stages();
        self.list_backups();
        self.read_buttons();
        self.read_hits();
        self.refresh(false)
    }

    fn key(&self) -> String {
        self.mouse.as_ref().map(|m| m.name()).unwrap_or_default()
    }

    fn read_stages(&self) {
        let m = match &self.mouse { Some(m) => m, None => return };
        match Onboard::new(&m.h).and_then(|ob| ob.read_stages()) {
            Ok(v) => self.post(Msg::Stages { stages: v, from_mouse: true, note: None }),
            Err(e) => {
                let v = self.cfg.stages.get(&self.key()).cloned().unwrap_or_default();
                self.post(Msg::Stages {
                    stages: v,
                    from_mouse: false,
                    note: Some(format!("can't read the stages saved on this mouse ({e}), so they can't be saved to it")),
                });
            }
        }
    }

    fn finish_interrupted_save(&self) {
        let m = match &self.mouse { Some(m) => m, None => return };
        let ob = match Onboard::new(&m.h) { Ok(o) => o, Err(_) => return };
        let model = ob.model_key();
        if let Some((sector, data)) = config::pending(&model) {
            match ob.restore(sector, &data) {
                Ok(()) => {
                    config::clear_pending(&model);
                    self.toast("a save was interrupted earlier; your previous settings were put back");
                }
                Err(e) => self.toast(format!("couldn't finish restoring after an interrupted save: {e}. try 'restore backup'")),
            }
        }
    }

    fn list_backups(&self) {
        let m = match &self.mouse { Some(m) => m, None => return };
        let model = match Onboard::new(&m.h) { Ok(o) => o.model_key(), Err(_) => return };
        let v = config::backups(&model).into_iter().map(|b| (b.path, b.label)).collect();
        self.post(Msg::Backups(v));
    }

    fn read_buttons(&self) {
        let m = match &self.mouse { Some(m) => m, None => return };
        let r = Onboard::new(&m.h).and_then(|ob| Ok((ob.read_buttons()?, ob.button_names())));
        self.post(Msg::Buttons(r.map_err(|e| e.to_string())));
    }

    fn read_hits(&self) {
        let m = match &self.mouse { Some(m) => m, None => return };
        if !m.has_hits() {
            return;
        }
        let v: Vec<(u8, u8, u8)> = (0..2u8)
            .filter_map(|b| m.get_hits(b).ok().map(|h| (h.actuation, h.rapid, h.haptics)))
            .collect();
        self.post(Msg::Hits(v));
    }

    fn refresh(&self, light: bool) -> Result<(), Error> {
        let m = match &self.mouse { Some(m) => m, None => return Ok(()) };
        let battery = m.battery();
        if light {
            self.post(Msg::State { battery, dpi: None, rate: None, mode: None, lod: None });
        } else {
            self.post(Msg::State { battery, dpi: m.get_dpi().ok(), rate: m.get_rate(), mode: m.get_mode(), lod: m.get_lod() });
        }
        Ok(())
    }

    fn job(&mut self, job: Job) -> Result<(), Error> {
        if let Job::SendReport { text, data, log } = job {
            let r = crate::report::Report {
                description: text,
                device_data: if data { Some(crate::report::device_dump()) } else { None },
                log: log.and_then(|p| {
                    let name = p.file_name()?.to_string_lossy().to_string();
                    Some((name, std::fs::read_to_string(&p).ok()?))
                }),
            };
            let saved = crate::report::save(&r).ok();
            let res = match crate::report::send(&r) {
                Ok(()) => Ok(saved.unwrap_or_default()),
                Err(e) => Err((e, saved)),
            };
            self.post(Msg::ReportDone(res));
            return Ok(());
        }
        if let Job::Restore(path) = job {
            let m = match &self.mouse { Some(m) => m, None => { self.toast("mouse not connected"); return Ok(()) } };
            let ob = Onboard::new(&m.h)?;
            let b = config::backups(&ob.model_key()).into_iter().find(|b| b.path == path);
            match b {
                Some(b) => {
                    ob.restore(b.sector, &b.data)?;
                    self.toast(format!("restored the backup from {}", b.label));
                }
                None => self.toast("that backup is gone"),
            }
            self.read_stages();
            self.read_buttons();
            self.list_backups();
            return self.refresh(false);
        }
        if let Job::Switch(name) = job {
            self.cfg.mouse = Some(name);
            config::save(&self.cfg);
            self.mouse = None;
            return self.connect();
        }
        let m = match self.mouse.as_mut() { Some(m) => m, None => { self.toast("mouse not connected"); return Ok(()) } };
        match job {
            Job::SetDpi(d) => {
                m.set_mode(MODE_HOST)?;
                let got = m.set_dpi(d)?;
                self.refresh(false)?;
                self.toast(format!("dpi set to {got} (not saved to the mouse)"));
            }
            Job::SaveStages(stages, active) => {
                let caps = m.dpi_caps()?;
                let s: Vec<u16> = stages.iter().map(|d| if *d == 0 { 0 } else { caps.snap(*d) }).collect();
                Onboard::new(&m.h)?.set_stages(&s, active, None)?;
                let k = self.key();
                self.cfg.stages.insert(k, stages);
                config::save(&self.cfg);
                self.read_stages();
                self.refresh(false)?;
                self.toast("dpi stages saved to the mouse");
                self.list_backups();
            }
            Job::SetLod(l) => {
                m.set_lod(l)?;
                self.refresh(false)?;
                self.toast(format!("lift-off distance set to {}", lod_name(l)));
                self.list_backups();
            }
            Job::SaveHits(v) => {
                for (b, (a, r, h)) in v.iter().enumerate() {
                    m.set_hits(b as u8, *a, *r, *h)?;
                }
                self.read_hits();
                self.toast("hits settings saved to the mouse");
            }
            Job::SetRate(hz) => {
                let got = m.set_rate(hz)?;
                self.refresh(false)?;
                self.toast(format!("polling rate set to {got} hz"));
                self.list_backups();
            }
            Job::SetMode(mode) => {
                m.set_mode(mode)?;
                self.refresh(false)?;
                self.toast(if mode == MODE_ONBOARD { "using onboard memory" } else { "software mode" });
            }
            Job::SaveButtons(changes) => {
                Onboard::new(&m.h)?.set_buttons(&changes)?;
                self.read_buttons();
                self.refresh(false)?;
                self.toast("buttons saved to the mouse");
                self.list_backups();
            }
            Job::Switch(_) | Job::Restore(_) | Job::SendReport { .. } => {}
        }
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
    choice: String,
    keys: String,
}

pub struct App {
    jobs: Sender<Job>,
    rx: Receiver<Msg>,
    cfg: Config,
    connected: bool,
    title: String,
    sub: String,
    mice: Vec<String>,
    current: String,
    battery: Option<(u8, String)>,
    dpi_now: Option<u16>,
    stages: Vec<String>,
    stages_from_mouse: bool,
    stages_note: Option<String>,
    active: usize,
    rates: Vec<u32>,
    rate: Option<u32>,
    lod_ok: bool,
    lod: Option<u8>,
    hits_caps: Option<(u8, u8, u8)>,
    hits: Vec<(u8, u8, u8)>,
    buttons: Vec<BtnRow>,
    buttons_err: Option<String>,
    mode: Option<u8>,
    toast: String,
    backups: Vec<(std::path::PathBuf, String)>,
    backup_pick: usize,
    report: Option<ReportUi>,
}

fn choices() -> Vec<String> {
    let mut v: Vec<String> = MOUSE.iter().map(|(n, _)| n.to_string()).collect();
    v.push(KEY_CHOICE.into());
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

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        let ctx = ctx.clone();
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
        ctx.set_visuals(v);
        let cfg = config::load();
        let (jtx, jrx) = channel();
        let (mtx, mrx) = channel();
        let w = Worker { tx: mtx, ctx: ctx.clone(), mouse: None, cfg: cfg.clone() };
        std::thread::spawn(move || w.run(jrx));
        App {
            jobs: jtx, rx: mrx,
            stages: vec![String::new(); 5],
            stages_from_mouse: false,
            stages_note: Some("waiting for the mouse".into()),
            active: 0, cfg,
            connected: false, title: "looking for your mouse...".into(), sub: String::new(),
            mice: vec![], current: String::new(), battery: None, dpi_now: None,
            rates: vec![], rate: None, lod_ok: false, lod: None, hits_caps: None, hits: vec![],
            buttons: vec![], buttons_err: None, mode: None, toast: String::new(),
            backups: vec![], backup_pick: 0, report: None,
        }
    }

    fn send(&mut self, j: Job) {
        if !self.connected {
            self.toast = "mouse not connected".into();
            return;
        }
        let _ = self.jobs.send(j);
    }

    fn pump(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Device { name, link, fw, dmin, dmax, rates, lod, hits } => {
                    self.connected = true;
                    self.title = name.to_lowercase();
                    self.sub = format!("{link}   firmware: {fw}   dpi {dmin}-{dmax}").to_lowercase();
                    self.rates = rates;
                    self.lod_ok = lod;
                    self.hits_caps = hits;
                    self.toast = "connected".into();
                }
                Msg::Stages { stages, from_mouse, note } => {
                    self.stages = (0..5).map(|i| match stages.get(i) {
                        Some(d) if *d > 0 => d.to_string(),
                        _ => String::new(),
                    }).collect();
                    self.stages_from_mouse = from_mouse;
                    self.stages_note = note;
                    if let Some(d) = self.dpi_now {
                        if let Some(i) = self.stages.iter().position(|s| s.trim() == d.to_string()) {
                            self.active = i;
                        }
                    }
                }
                Msg::Mice(n, c) => {
                    self.mice = n;
                    self.current = c;
                }
                Msg::State { battery, dpi, rate, mode, lod } => {
                    if battery.is_some() {
                        self.battery = battery;
                    }
                    if let Some(d) = dpi {
                        self.dpi_now = Some(d);
                        if let Some(i) = self.stages.iter().position(|s| s.trim() == d.to_string()) {
                            self.active = i;
                        }
                    }
                    if rate.is_some() {
                        self.rate = rate;
                    }
                    if mode.is_some() {
                        self.mode = mode;
                    }
                    if lod.is_some() {
                        self.lod = lod;
                    }
                }
                Msg::Buttons(Ok((acts, names))) => {
                    self.buttons_err = None;
                    let mut idx: Vec<usize> = (3..acts.len()).collect();
                    idx.sort_by_key(|i| (match names[*i].as_str() { "forward button" => 0, "back button" => 1, _ => 2 }, *i));
                    self.buttons = idx.into_iter().map(|i| {
                        let (choice, keys) = match &acts[i] {
                            Action::Keys(m, k) => (KEY_CHOICE.to_string(), crate::onboard::keys_text(*m, *k)),
                            a => (a.label(), String::new()),
                        };
                        BtnRow { idx: i, name: names[i].clone(), choice, keys }
                    }).collect();
                }
                Msg::Buttons(Err(e)) => {
                    self.buttons.clear();
                    self.buttons_err = Some(e);
                }
                Msg::Hits(v) => self.hits = v,
                Msg::ReportDone(r) => {
                    if let Some(ui) = &mut self.report {
                        ui.step = Step::Done(match r {
                            Ok(p) => format!("sent. thank you!\n\na copy is saved at:\n{}", p.display()),
                            Err((e, Some(p))) => format!(
                                "couldn't send: {e}.\n\nyour report is saved at:\n{}\n\nyou can try again later, or post it at:\n{}",
                                p.display(), crate::report::ISSUES_URL),
                            Err((e, None)) => format!("couldn't send or save the report: {e}.\n\nyou can describe the problem at:\n{}", crate::report::ISSUES_URL),
                        });
                    }
                }
                Msg::Backups(v) => {
                    self.backups = v;
                    self.backup_pick = 0;
                }
                Msg::Toast(t) => self.toast = t.to_lowercase(),
                Msg::Gone(t) => {
                    self.connected = false;
                    self.title = "mouse not connected".into();
                    self.sub = t.to_lowercase();
                    self.battery = None;
                }
            }
        }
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
}

impl App {
    /// Draw one frame; used by both the OpenGL and the software window.
    pub fn show(&mut self, ctx: &egui::Context) {
        self.pump();
        egui::TopBottomPanel::bottom("bar").frame(egui::Frame::none().fill(BLACK).inner_margin(12.0)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("send report").clicked() && self.report.is_none() {
                    let log = crate::crash::newest_log();
                    self.report = Some(ReportUi { step: Step::Describe, text: String::new(), data: true, use_log: false, log });
                }
                ui.label(&self.toast);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(concat!("v", env!("CARGO_PKG_VERSION")));
                    ui.label(RichText::new("not affiliated with logitech").weak());
                });
            });
        });
        self.report_window(ctx);
        egui::CentralPanel::default().frame(egui::Frame::none().fill(BLACK).inner_margin(18.0)).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.body(ui));
        });
        ctx.request_repaint_after(Duration::from_millis(500));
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
                        ui.label("it's read-only: usb ids, model name, firmware, supported features, battery, dpi and the settings saved on the mouse. no names, serial numbers or files.");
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
                        ui.label("it goes to the open logi developer's discord channel. don't include passwords or personal details.");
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
            let _ = self.jobs.send(j);
        }
        if close {
            self.report = None;
        }
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(&self.title).color(BLUE).size(22.0).strong());
        ui.label(RichText::new(&self.sub).color(BLUE));
        if self.mice.len() > 1 {
            ui.horizontal(|ui| {
                ui.label("mouse");
                let mut pick = self.current.clone();
                egui::ComboBox::from_id_salt("mouse").selected_text(pick.to_lowercase()).show_ui(ui, |ui| {
                    for n in &self.mice {
                        ui.selectable_value(&mut pick, n.clone(), n.to_lowercase());
                    }
                });
                if pick != self.current {
                    self.current = pick.clone();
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
                    if ui.add(b).clicked() || enter {
                        self.active = i;
                        if let Ok(d) = self.stages[i].trim().parse::<u16>() {
                            self.send(Job::SetDpi(d));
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
                    Ok(v) if v.iter().any(|d| *d > 0) => { let a = self.active; self.send(Job::SaveStages(v, a)); }
                    Ok(_) => self.toast = "enter at least one dpi stage".into(),
                    Err(_) => self.toast = "dpi stages must be numbers".into(),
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
                    self.lod = Some(l);
                    self.send(Job::SetLod(l));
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
                    ui.add(egui::DragValue::new(&mut h.0).range(1..=ma));
                    ui.add(egui::DragValue::new(&mut h.1).range(0..=mr));
                    ui.add(egui::DragValue::new(&mut h.2).range(0..=mh));
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                if ui.button("save to mouse").clicked() && !self.hits.is_empty() {
                    let v = self.hits.clone();
                    self.send(Job::SaveHits(v));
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
                        self.rate = Some(hz);
                        self.send(Job::SetRate(hz));
                    }
                }
            });
        }

        head(ui, "buttons");
        if let Some(e) = &self.buttons_err {
            ui.label(format!("not available: {e}").to_lowercase());
        } else {
            let all = choices();
            egui::Grid::new("btns").spacing([10.0, 6.0]).show(ui, |ui| {
                for row in self.buttons.iter_mut() {
                    ui.label(&row.name);
                    egui::ComboBox::from_id_salt(("btn", row.idx)).width(190.0).selected_text(row.choice.clone()).show_ui(ui, |ui| {
                        for c in &all {
                            ui.selectable_value(&mut row.choice, c.clone(), c);
                        }
                    });
                    ui.add_enabled(row.choice == KEY_CHOICE, egui::TextEdit::singleline(&mut row.keys).desired_width(130.0).hint_text("e.g. ctrl+c"));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            if ui.button("save to mouse").clicked() {
                let mut changes = Vec::new();
                for r in &self.buttons {
                    match choice_action(&r.choice, &r.keys) {
                        Ok(Some(a)) => changes.push((r.idx, a)),
                        Ok(None) => {}
                        Err(e) => { self.toast = format!("{}: {e}", r.name); return; }
                    }
                }
                if !changes.is_empty() {
                    self.toast = "saving to the mouse... don't unplug it".into();
                    self.send(Job::SaveButtons(changes));
                }
            }
        }

        head(ui, "mode");
        let mut mode = self.mode.unwrap_or(MODE_ONBOARD);
        let before = mode;
        ui.radio_value(&mut mode, MODE_ONBOARD, "onboard memory");
        ui.radio_value(&mut mode, MODE_HOST, "software mode");
        if mode != before {
            self.mode = Some(mode);
            self.send(Job::SetMode(mode));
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
                    self.toast = "restoring... don't unplug it".into();
                    self.send(Job::Restore(p));
                }
            });
        }
    }
}
