from __future__ import annotations

import queue
import threading
import time
import tkinter as tk
from tkinter import ttk

from . import __version__, config
from .device import LOD_NAMES, MODE_HOST, MODE_ONBOARD, Mouse
from .hidpp import DeviceOffline, HidppError, NoReply
from .onboard import FUNCTIONS, MEDIA_LABELS, Onboard, describe, parse_keys


def lc(text) -> str:
    return str(text).lower()


KEY_CHOICE = "key combo..."
BUTTON_CHOICES = {
    "forward (default)": {"type": "mouse", "button": "forward"},
    "back (default)": {"type": "mouse", "button": "back"},
    "left click": {"type": "mouse", "button": "left"},
    "right click": {"type": "mouse", "button": "right"},
    "middle click": {"type": "mouse", "button": "middle"},
    KEY_CHOICE: {"type": "keys"},
    **{lc(label): {"type": "media", "key": k} for k, label in MEDIA_LABELS.items()},
    **{f: {"type": "function", "function": f} for f in FUNCTIONS},
    "disabled": {"type": "disabled"},
}
LOD_BY_NAME = {v: k for k, v in LOD_NAMES.items()}
HITS_FIELDS = (("actuation", "actuation", 1), ("rapid", "rapid trigger", 0), ("haptics", "haptics", 0))

BACKUP_DIR = config.config_path().parent / "backups"

BLACK = "#000000"
WHITE = "#ffffff"
BLUE = "#00b8fc"
FONT = "Segoe UI"
POLL_SECONDS = 4


class Worker(threading.Thread):
    def __init__(self, post):
        super().__init__(daemon=True)
        self.post = post
        self.jobs: queue.Queue = queue.Queue()
        self.mouse: Mouse | None = None
        self.cfg = config.load()
        self.stop = False
        self.last = None  # name of the mouse on screen, also while it sleeps

    def submit(self, fn, *a):
        self.jobs.put((fn, a))

    def run(self):
        last_poll = 0.0
        while not (self.stop and self.jobs.empty()):
            try:
                fn, a = self.jobs.get(timeout=0.25)
                self._safe(fn, *a)
            except queue.Empty:
                pass
            if time.monotonic() - last_poll > POLL_SECONDS:
                last_poll = time.monotonic()
                self._safe(self._poll)

    def _safe(self, fn, *a):
        try:
            fn(*a)
        except DeviceOffline:
            self._drop("mouse asleep or off - move it to wake it")
        except (HidppError, NoReply, OSError) as e:
            self._drop(f"lost contact with the mouse: {e}")
        except RuntimeError as e:
            self._drop(str(e))
        except Exception as e:  # a bug must not stop the worker, or every later click does nothing
            self.post("toast", f"that didn't work: {type(e).__name__}: {e}")

    def _drop(self, msg):
        if self.mouse:
            self.mouse.close()
        self.mouse = None
        self.post("status", {"connected": False, "message": msg})

    def _connect(self):
        mice = Mouse.open_all()
        names = []
        for x in mice:
            try:
                names.append(x.name())
            except (HidppError, NoReply):
                names.append("unknown mouse")
        want = self.cfg.get("mouse")
        if self.last and self.last not in names and want not in names:
            for x in mice:
                x.close()
            raise DeviceOffline(8, "asleep")  # wait for it, don't silently show another mouse
        pick = names.index(want) if want in names else names.index(self.last) if self.last else 0
        self.last = names[pick]
        self.mouse = mice[pick]
        for i, x in enumerate(mice):
            if i != pick and x.t is not self.mouse.t:
                x.t.close()
        self.post("mice", {"names": names, "current": names[pick]})
        self.cfg["mouse"] = names[pick]
        m = self.mouse
        if self.cfg["software_mode"] and self.cfg["reapply_on_reconnect"]:
            self._apply_saved()
        caps = m.dpi_caps()
        self.post("device", {
            "name": m.name(), "link": m.link, "iface": m.iface_name,
            "firmware": m.firmware(), "dpi_min": caps.min, "dpi_max": caps.max,
            "dpi_step": caps.step, "rates": m.report_rates(),
            "has_onboard": m.has_onboard(), "lod": m.lod_supported(),
            "hits": m.hits_caps() if m.has_hits() else None,
        })
        self._read_buttons()
        self._read_hits()
        self._refresh()

    def _read_hits(self):
        m = self.mouse
        if not m.has_hits():
            return
        caps = m.hits_caps()
        self.post("hits", [m.get_hits(b) for b in range(caps["buttons"])])

    def _read_buttons(self):
        try:
            ob = Onboard(self.mouse.h)
            self.post("buttons", {"buttons": ob.read_buttons(), "names": ob.button_names(),
                                  "error": None})
        except (HidppError, NoReply) as e:
            if isinstance(e, DeviceOffline):
                raise
            self.post("buttons", {"buttons": None, "names": None, "error": str(e)})

    def _poll(self):
        if self.mouse is None:
            self._connect()
        elif not self.mouse.alive():
            self._drop("mouse went to sleep - move it to wake it")
        else:
            self._refresh(light=True)

    def _refresh(self, light=False):
        m = self.mouse
        b = m.battery()
        data = {"battery": (b.percent, b.status) if b else None, "connected": True}
        if not light:
            data.update(dpi=m.get_dpi(), rate=m.get_report_rate(), mode=m.get_mode(),
                        lod=m.get_lod())
        self.post("state", data)

    def _apply_saved(self):
        stages = self.cfg["dpi_stages"]
        rate = self.cfg["rate"] if self.mouse.report_rates() else None
        if rate and self.mouse.rate_is_saved_on_mouse():
            rate = None
        self.mouse.apply(dpi=stages[self.cfg["active_stage"]], rate=rate)

    def job_set_dpi(self, dpi):
        if not self.mouse:
            return
        got = self.mouse.apply(dpi=dpi)["dpi"]
        self.cfg["software_mode"] = True
        config.save(self.cfg)
        self.post("state", {"dpi": got, "mode": MODE_HOST, "connected": True,
                            "toast": f"dpi set to {got}"})

    def job_set_rate(self, hz):
        if not self.mouse:
            return
        try:
            got = self.mouse.set_report_rate(hz)
            mode = self.mouse.get_mode()
        except HidppError as e:
            if isinstance(e, DeviceOffline):
                raise
            self.post("state", {"rate": self.mouse.get_report_rate(), "connected": True})
            self.post("toast", f"polling rate not changed: {e}")
            return
        self.cfg["rate"] = got
        if mode == MODE_ONBOARD:
            self.cfg["software_mode"] = False
        config.save(self.cfg)
        self.post("state", {"rate": got, "mode": mode, "connected": True,
                            "toast": f"polling rate set to {got} hz (saved to mouse)"})

    def job_set_mode(self, mode):
        if not self.mouse:
            return
        self.mouse.set_mode(mode)
        self.cfg["software_mode"] = mode == MODE_HOST
        if mode == MODE_HOST:
            self._apply_saved()
        config.save(self.cfg)
        self._refresh()
        self.post("toast", "using onboard memory" if mode == MODE_ONBOARD
                  else "software mode: logi quit settings applied")

    def job_flash_buttons(self, changes):
        if not self.mouse:
            return
        self.post("toast", "saving to the mouse... don't unplug it")
        try:
            ob = Onboard(self.mouse.h)
            ob.set_buttons(changes, BACKUP_DIR)
        except (HidppError, ValueError) as e:
            if isinstance(e, DeviceOffline):
                raise
            self.post("toast", f"not saved: {e}")
            self._read_buttons()
            return
        self.cfg["software_mode"] = False
        config.save(self.cfg)
        self._read_buttons()
        self._refresh()
        self.post("toast", "saved to the mouse's onboard memory")

    def job_save_stages(self, stages, active):
        if not self.mouse:
            return
        m = self.mouse
        caps = m.dpi_caps()
        # empty stages are dropped, so count only the filled ones before the active one
        active = sum(1 for x in stages[:active] if x > 0) if stages[active] > 0 else 0
        stages = [caps.snap(x) for x in stages if x > 0]
        if not stages:
            self.post("toast", "no dpi stages to save")
            return
        self.post("toast", "saving dpi stages... don't unplug it")
        try:
            ob = Onboard(m.h)
            if ob.profile_format >= 6:
                order = [stages[active]] + [x for i, x in enumerate(stages) if i != active]
                ob.set_stages(order, backup_dir=BACKUP_DIR)
            else:
                ob.set_stages(stages, default=active, backup_dir=BACKUP_DIR)
        except (HidppError, ValueError) as e:
            if isinstance(e, DeviceOffline):
                raise
            self.post("toast", f"not saved: {e}")
            return
        self.cfg["software_mode"] = False
        config.save(self.cfg)
        self._refresh()
        self.post("toast", f"dpi stages saved to the mouse, starts at {stages[active]} dpi")

    def job_set_lod(self, lod):
        if not self.mouse:
            return
        try:
            self.mouse.set_lod(lod)
            self.cfg["software_mode"] = self.mouse.get_mode() == MODE_HOST
            config.save(self.cfg)
        except HidppError as e:
            if isinstance(e, DeviceOffline):
                raise
            self.post("toast", f"lift-off not changed: {e}")
            self._refresh()
            return
        self._refresh()
        self.post("toast", f"lift-off distance set to {LOD_NAMES[lod]}")

    def job_save_hits(self, values):
        if not self.mouse:
            return
        try:
            saved = self.mouse.save_hits(values)
        except (HidppError, ValueError) as e:
            if isinstance(e, DeviceOffline):
                raise
            self.post("toast", f"hits not saved: {e}")
            self._read_hits()
            return
        self._read_hits()
        self.post("toast", "hits settings saved to the mouse" if saved
                  else "hits settings changed, until the mouse is turned off")

    def job_switch(self, name):
        self.cfg["mouse"] = name
        config.save(self.cfg)
        if self.mouse:
            self.mouse.close()
        self.mouse = None
        self._connect()
        if self.last != name:
            self.post("toast", f"{name} didn't answer. move it to wake it, then pick it again")

    def job_save_cfg(self, cfg):
        self.cfg.update(cfg)
        config.save(self.cfg)


class App:
    def __init__(self, root: tk.Tk):
        self.root = root
        self.ui_q: queue.Queue = queue.Queue()
        self.worker = Worker(lambda kind, data: self.ui_q.put((kind, data)))
        self.cfg = self.worker.cfg
        self.dev = None
        self.rate_var = tk.IntVar(value=self.cfg["rate"])
        self.mode_var = tk.IntVar(value=MODE_HOST if self.cfg["software_mode"] else MODE_ONBOARD)
        self.reapply_var = tk.BooleanVar(value=self.cfg["reapply_on_reconnect"])
        self.stage_vars = [tk.StringVar(value=str(v)) for v in self.cfg["dpi_stages"]]
        self.active_stage = self.cfg["active_stage"]
        self._build()
        self.worker.start()
        self.root.after(100, self._pump)
        self.root.protocol("WM_DELETE_WINDOW", self._quit)

    def _style(self):
        r = self.root
        st = ttk.Style(r)
        st.theme_use("clam")
        st.configure(".", background=BLACK, foreground=WHITE, fieldbackground=BLACK,
                     bordercolor=WHITE, lightcolor=BLACK, darkcolor=BLACK,
                     troughcolor=BLACK, selectbackground=WHITE, selectforeground=BLACK,
                     insertcolor=WHITE, font=(FONT, 10))
        st.configure("Panel.TFrame", background=BLACK)
        st.configure("Panel.TLabel", background=BLACK, foreground=WHITE)
        st.configure("Head.TLabel", background=BLACK, foreground=WHITE,
                     font=(FONT + " Semibold", 11))
        st.configure("Title.TLabel", background=BLACK, foreground=BLUE,
                     font=(FONT + " Semibold", 16))
        st.configure("Sub.TLabel", background=BLACK, foreground=WHITE)
        st.configure("Info.TLabel", background=BLACK, foreground=BLUE)
        st.configure("BlueHead.TLabel", background=BLACK, foreground=BLUE,
                     font=(FONT + " Semibold", 11))
        for w in ("TRadiobutton", "TCheckbutton"):
            st.configure(w, background=BLACK, foreground=WHITE,
                         indicatorbackground=BLACK, indicatorforeground=WHITE,
                         indicatorcolor=BLACK, upperbordercolor=WHITE, lowerbordercolor=WHITE)
            st.map(w, background=[("active", BLACK)],
                   indicatorcolor=[("selected", WHITE), ("!selected", BLACK)])
        st.configure("TButton", background=WHITE, foreground=BLACK, borderwidth=0,
                     padding=(12, 6), focuscolor=WHITE)
        st.map("TButton", background=[("disabled", BLACK), ("active", WHITE)],
               foreground=[("disabled", WHITE), ("active", BLACK)])
        st.configure("TEntry", fieldbackground=BLACK, foreground=WHITE, bordercolor=WHITE)
        st.map("TEntry", fieldbackground=[("disabled", BLACK)],
               foreground=[("disabled", WHITE)])
        st.configure("TCombobox", fieldbackground=BLACK, background=BLACK, foreground=WHITE,
                     arrowcolor=WHITE, bordercolor=WHITE)
        st.map("TCombobox", fieldbackground=[("readonly", BLACK)],
               foreground=[("readonly", WHITE)], background=[("readonly", BLACK)],
               selectbackground=[("readonly", BLACK)], selectforeground=[("readonly", WHITE)])
        st.configure("TSpinbox", fieldbackground=BLACK, background=BLACK, foreground=WHITE,
                     arrowcolor=WHITE, bordercolor=WHITE)
        r.option_add("*TCombobox*Listbox.background", BLACK)
        r.option_add("*TCombobox*Listbox.foreground", WHITE)
        r.option_add("*TCombobox*Listbox.selectBackground", WHITE)
        r.option_add("*TCombobox*Listbox.selectForeground", BLACK)

    def _build(self):
        r = self.root
        r.title("logi quit")
        r.configure(bg=BLACK)
        r.minsize(540, 560)
        self._style()

        top = ttk.Frame(r, padding=(18, 16, 18, 8))
        top.pack(fill="x")
        self.title_lbl = ttk.Label(top, text="looking for your mouse...", style="Title.TLabel")
        self.title_lbl.pack(anchor="w")
        self.sub_lbl = ttk.Label(top, text="", style="Info.TLabel")
        self.sub_lbl.pack(anchor="w")
        self._mouse_names = {}
        self.pick_frame = ttk.Frame(top)
        ttk.Label(self.pick_frame, text="mouse", style="Sub.TLabel").pack(side="left")
        self.pick_var = tk.StringVar()
        self.pick_cb = ttk.Combobox(self.pick_frame, textvariable=self.pick_var,
                                    state="readonly", width=28)
        self.pick_cb.pack(side="left", padx=(8, 0))
        self.pick_cb.bind("<<ComboboxSelected>>",
                          lambda _e: self._switch())

        body = ttk.Frame(r, padding=(18, 4, 18, 8))
        body.pack(fill="both", expand=True)

        p = self._panel(body, "battery")
        row = ttk.Frame(p, style="Panel.TFrame")
        row.pack(fill="x")
        self.batt_canvas = tk.Canvas(row, width=180, height=18, bg=BLACK,
                                     highlightthickness=0)
        self.batt_canvas.pack(side="left")
        self.batt_lbl = ttk.Label(row, text="-", style="Panel.TLabel")
        self.batt_lbl.pack(side="left", padx=10)

        p = self._panel(body, "dpi")
        self.dpi_now = ttk.Label(p, text="current: -", style="Panel.TLabel")
        self.dpi_now.pack(anchor="w")
        stages = ttk.Frame(p, style="Panel.TFrame")
        stages.pack(fill="x", pady=(8, 0))
        self.stage_btns = []
        for i, var in enumerate(self.stage_vars):
            col = ttk.Frame(stages, style="Panel.TFrame")
            col.pack(side="left", padx=(0, 8))
            e = ttk.Entry(col, textvariable=var, width=7, justify="center")
            e.pack()
            e.bind("<Return>", lambda _e, i=i: self._use_stage(i))
            b = tk.Button(col, text=f"stage {i + 1}", relief="flat", bd=1,
                          highlightthickness=0, bg=BLACK, fg=WHITE,
                          activebackground=WHITE, activeforeground=BLACK,
                          padx=6, pady=2, command=lambda i=i: self._use_stage(i))
            b.pack(fill="x", pady=(4, 0))
            self.stage_btns.append(b)
        self._paint_stages()
        drow = ttk.Frame(p, style="Panel.TFrame")
        drow.pack(fill="x", pady=(8, 0))
        ttk.Button(drow, text="save stages to mouse", command=self._save_stages).pack(side="left")
        self.lod_frame = ttk.Frame(drow, style="Panel.TFrame")
        ttk.Label(self.lod_frame, text="lift-off distance", style="Panel.TLabel"
                  ).pack(side="left", padx=(16, 6))
        self.lod_var = tk.StringVar()
        lcb = ttk.Combobox(self.lod_frame, textvariable=self.lod_var, state="readonly",
                           values=list(LOD_BY_NAME), width=8)
        lcb.pack(side="left")
        lcb.bind("<<ComboboxSelected>>",
                 lambda _e: self._send(self.worker.job_set_lod, LOD_BY_NAME[self.lod_var.get()]))

        p = self._panel(body, "hits")
        self.hits_panel = p
        grid = ttk.Frame(p, style="Panel.TFrame")
        grid.pack(fill="x")
        for c, (_k, label, _lo) in enumerate(HITS_FIELDS):
            ttk.Label(grid, text=label, style="Panel.TLabel").grid(row=0, column=c + 1, padx=6)
        self.hits_vars = []
        for b, name in enumerate(("left click", "right click")):
            ttk.Label(grid, text=name, width=12, style="Panel.TLabel").grid(row=b + 1, column=0,
                                                                             sticky="w")
            vs = {}
            for c, (k, _label, lo) in enumerate(HITS_FIELDS):
                v = tk.StringVar(value="-")
                sp = ttk.Spinbox(grid, from_=lo, to=10, textvariable=v, width=5,
                                 state="readonly", justify="center")
                sp.grid(row=b + 1, column=c + 1, padx=6, pady=2)
                vs[k] = (v, sp)
            self.hits_vars.append(vs)
        hrow = ttk.Frame(p, style="Panel.TFrame")
        hrow.pack(fill="x", pady=(8, 0))
        ttk.Button(hrow, text="save to mouse", command=self._save_hits).pack(side="left")
        ttk.Label(hrow, text="actuation 1 = shallowest, rapid trigger 0 = off, "
                  "haptics 0 = off", style="Panel.TLabel").pack(side="left", padx=10)

        p = self._panel(body, "buttons")
        self.btn_box = ttk.Frame(p, style="Panel.TFrame")
        self.btn_box.pack(fill="x")
        self.btn_rows = []
        self.btn_saved = {}
        brow = ttk.Frame(p, style="Panel.TFrame")
        brow.pack(fill="x", pady=(8, 0))
        self.flash_btn = ttk.Button(brow, text="save to mouse", command=self._flash_buttons)
        self.flash_btn.pack(side="left")
        self.btn_note = ttk.Label(brow, text="", style="Panel.TLabel")
        self.btn_note.pack(side="left", padx=10)
        self._sync_key_entries()

        p = self._panel(body, "polling rate")
        self.rate_panel = p
        self.rate_frame = ttk.Frame(p, style="Panel.TFrame")
        self.rate_frame.pack(fill="x")

        p = self._panel(body, "mode")
        self.mode_panel = p
        self.hits_panel.pack_forget()
        ttk.Radiobutton(p, text="onboard memory", variable=self.mode_var, value=MODE_ONBOARD,
                        command=lambda: self._send(self.worker.job_set_mode, MODE_ONBOARD)
                        ).pack(anchor="w")
        ttk.Radiobutton(p, text="software mode", variable=self.mode_var, value=MODE_HOST,
                        command=lambda: self._send(self.worker.job_set_mode, MODE_HOST)
                        ).pack(anchor="w")
        ttk.Checkbutton(p, text="re-apply my settings when the mouse wakes or reconnects",
                        variable=self.reapply_var, command=self._save_cfg
                        ).pack(anchor="w", pady=(6, 0))

        bar = ttk.Frame(r, padding=(18, 0, 18, 12))
        bar.pack(fill="x")
        self.toast = ttk.Label(bar, text="", style="Sub.TLabel")
        self.toast.pack(side="left")
        ttk.Label(bar, text=f"v{__version__}", style="Sub.TLabel").pack(side="right")

    def _panel(self, parent, title, blue=True):
        outer = ttk.Frame(parent, style="Panel.TFrame", padding=(0, 10))
        outer.pack(fill="x", pady=4)
        ttk.Label(outer, text=title, style="BlueHead.TLabel" if blue else "Head.TLabel").pack(anchor="w", pady=(0, 6))
        return outer

    def _paint_stages(self):
        for i, b in enumerate(self.stage_btns):
            on = i == self.active_stage
            b.configure(bg=WHITE if on else BLACK, fg=BLACK if on else WHITE)

    def _build_rates(self, rates):
        for w in self.rate_frame.winfo_children():
            w.destroy()
        if not rates:
            self.rate_panel.pack_forget()
            return
        for hz in rates:
            ttk.Radiobutton(self.rate_frame, text=f"{hz} hz", value=hz,
                            variable=self.rate_var,
                            command=lambda hz=hz: self._send(self.worker.job_set_rate, hz)
                            ).pack(side="left", padx=(0, 12))

    def _draw_battery(self, pct, charging):
        c = self.batt_canvas
        c.delete("all")
        c.create_rectangle(1, 1, 170, 17, outline=WHITE)
        c.create_rectangle(171, 6, 175, 12, fill=WHITE, outline=WHITE)
        if pct is not None:
            c.create_rectangle(3, 3, 3 + int(165 * pct / 100), 15, fill=WHITE, outline="")

    def _send(self, fn, *a):
        if not self.dev:
            self._toast("mouse not connected")
            return
        self.worker.submit(fn, *a)

    def _switch(self):
        self._send(self.worker.job_switch, self._mouse_names.get(self.pick_var.get()))
        self.dev = None  # nothing can be saved until the new mouse is on screen

    def _use_stage(self, i):
        try:
            dpi = int(self.stage_vars[i].get())
        except ValueError:
            dpi = 0
        if dpi <= 0:
            self._toast("dpi must be a number above 0")
            return
        self.active_stage = i
        self._paint_stages()
        self._save_cfg()
        self.mode_var.set(MODE_HOST)
        self._send(self.worker.job_set_dpi, dpi)

    def _sync_key_entries(self):
        for _idx, choice, _keys, ent in self.btn_rows:
            ent.configure(state="normal" if choice.get() == KEY_CHOICE else "disabled")

    def _flash_buttons(self):
        changes = {}
        for idx, choice, keys, _ent in self.btn_rows:
            label = choice.get()
            # only changed buttons, so one this app can't show never blocks the others
            if label not in BUTTON_CHOICES or (label, keys.get()) == self.btn_saved.get(idx):
                continue
            action = dict(BUTTON_CHOICES[label])
            if action["type"] == "keys":
                try:
                    parse_keys(keys.get())
                except ValueError as e:
                    self._toast(f"key combo: {e}")
                    return
                action["keys"] = keys.get().lower()
            changes[idx] = action
        if not changes:
            self._toast("no button was changed")
            return
        self.mode_var.set(MODE_ONBOARD)
        self._send(self.worker.job_flash_buttons, changes)

    def _on_buttons(self, d):
        for w in self.btn_box.winfo_children():
            w.destroy()
        self.btn_rows = []
        self.btn_saved = {}
        if d["buttons"] is None:
            self.flash_btn.state(["disabled"])
            self.btn_note.configure(text=lc(f"not available: {d['error']}"))
            return
        self.flash_btn.state(["!disabled"])
        self.btn_note.configure(text="")
        names = d["names"] or [f"button {i + 1}" for i in range(len(d["buttons"]))]
        order = sorted(range(3, len(d["buttons"])),
                       key=lambda i: ({"forward button": 0, "back button": 1}.get(names[i], 2), i))
        for idx in order:
            row = ttk.Frame(self.btn_box, style="Panel.TFrame")
            row.pack(fill="x", pady=2)
            ttk.Label(row, text=names[idx], width=16, style="Panel.TLabel").pack(side="left")
            choice = tk.StringVar()
            keys = tk.StringVar()
            cb = ttk.Combobox(row, textvariable=choice, values=list(BUTTON_CHOICES),
                              state="readonly", width=20)
            cb.pack(side="left")
            ent = ttk.Entry(row, textvariable=keys, width=16)
            ent.pack(side="left", padx=(8, 0))
            cb.bind("<<ComboboxSelected>>", lambda _e: self._sync_key_entries())
            a = d["buttons"][idx]
            if a["type"] == "keys":
                choice.set(KEY_CHOICE)
                keys.set(lc(a["keys"]))
            else:
                choice.set(lc(describe(a)))
            self.btn_rows.append((idx, choice, keys, ent))
            self.btn_saved[idx] = (choice.get(), keys.get())
        self._sync_key_entries()

    def _on_mice(self, d):
        self.pick_cb.configure(values=[lc(n) for n in d["names"]])
        self._mouse_names = {lc(n): n for n in d["names"]}
        self.pick_var.set(lc(d["current"]))
        if len(d["names"]) > 1:
            self.pick_frame.pack(anchor="w", pady=(6, 0))
        else:
            self.pick_frame.pack_forget()

    def _on_hits(self, values):
        for vs, v in zip(self.hits_vars, values):
            for k, (var, _sp) in vs.items():
                var.set(str(v[k]))

    def _save_hits(self):
        out = []
        try:
            for vs in self.hits_vars:
                out.append({k: int(var.get()) for k, (var, _sp) in vs.items()})
        except ValueError:
            self._toast("hits values not loaded yet")
            return
        self._send(self.worker.job_save_hits, out)

    def _save_stages(self):
        stages = []
        for v in self.stage_vars:
            try:
                stages.append(int(v.get().strip() or 0))
            except ValueError:
                self._toast("dpi stages must be numbers")
                return
        self._save_cfg()
        self.mode_var.set(MODE_ONBOARD)
        self._send(self.worker.job_save_stages, stages, self.active_stage)

    def _show(self, panel, on):
        if on:
            panel.pack(fill="x", pady=4, before=self.mode_panel)
        else:
            panel.pack_forget()

    def _save_cfg(self):
        stages = []
        for v in self.stage_vars:
            try:
                stages.append(int(v.get().strip() or 0))
            except ValueError:
                stages.append(800)
        self.worker.submit(self.worker.job_save_cfg, {
            "dpi_stages": stages, "active_stage": self.active_stage,
            "reapply_on_reconnect": self.reapply_var.get(),
        })

    def _toast(self, text):
        self.toast.configure(text=lc(text))

    def _pump(self):
        try:
            while True:
                kind, data = self.ui_q.get_nowait()
                getattr(self, f"_on_{kind}")(data)
        except queue.Empty:
            pass
        self.root.after(100, self._pump)

    def _on_device(self, d):
        self.dev = d
        self.title_lbl.configure(text=lc(d["name"]))
        link = "wireless (lightspeed)" if d["link"] == "wireless" else "usb cable"
        fw = next((f for f in d["firmware"] if f.startswith("firmware")),
                  d["firmware"][0] if d["firmware"] else "")
        self.sub_lbl.configure(text=lc(f"{link}   {fw}   dpi {d['dpi_min']}-{d['dpi_max']}"))
        self._build_rates(d["rates"])
        self._show(self.hits_panel, bool(d["hits"]))
        if d["hits"]:
            for vs in self.hits_vars:
                for k, (_var, sp) in vs.items():
                    sp.configure(to=d["hits"][k])
        if d["lod"]:
            self.lod_frame.pack(side="left")
        else:
            self.lod_frame.pack_forget()
        self._toast("connected")

    def _on_state(self, s):
        if "battery" in s:
            if s["battery"]:
                pct, status = s["battery"]
                self._draw_battery(pct, "charg" in status)
                self.batt_lbl.configure(text=lc(f"{pct}%   {status}"))
            else:
                self.batt_lbl.configure(text="not reported")
        if "dpi" in s:
            self.dpi_now.configure(text=f"current: {s['dpi']} dpi")
            if "toast" in s:
                self.stage_vars[self.active_stage].set(str(s["dpi"]))
                self._save_cfg()
            else:
                for i, v in enumerate(self.stage_vars):
                    if v.get().strip() == str(s["dpi"]):
                        self.active_stage = i
                        self._paint_stages()
                        break
        if s.get("lod") in LOD_NAMES:
            self.lod_var.set(LOD_NAMES[s["lod"]])
        if s.get("rate"):
            self.rate_var.set(s["rate"])
        if s.get("mode") in (MODE_HOST, MODE_ONBOARD):
            self.mode_var.set(s["mode"])
        if "toast" in s:
            self._toast(s["toast"])

    def _on_status(self, s):
        if not s["connected"]:
            self.dev = None
            self.title_lbl.configure(text="mouse not connected")
            self.sub_lbl.configure(text=lc(s["message"]))
            self.batt_lbl.configure(text="-")
            self._draw_battery(None, False)

    def _on_toast(self, text):
        self._toast(text)

    def _quit(self):
        self.root.withdraw()
        self.worker.stop = True
        self.worker.join(60)  # let a running save finish, half a save can damage the profile
        self.root.destroy()


def main():
    root = tk.Tk()
    App(root)
    root.mainloop()
