"""Onboard profile memory (HID++ feature 0x8100): read, decode and safely
rewrite the button assignments stored inside the mouse.

Profile sector layout, profile format 8 (PRO X2 SUPERSTRIKE, verified by dump):
  0       report rate code            4..28  five DPI records (X, Y, LOD)
  48..67  buttons 1-5, 4 bytes each   112..  same buttons while G-shift is held
  160..   profile name (UTF-16LE)     208..  lighting
  last 2  CRC-16/CCITT (init 0xFFFF, poly 0x1021), big endian
Older formats (1-5) keep the buttons at 32 and G-shift at 96.
"""
from __future__ import annotations

import json
import re
import time
from pathlib import Path

from .hidpp import NoReply, HidppError

F_ONBOARD = 0x8100

# Models whose "get active profile" answer counts from 1, from libratbag's device
# files (quirk INDEX_OFFSET; libratbag is MIT licensed). Others count from 0.
ONE_BASED_MODELS = {0xC08B, 0x407F, 0xC08D, 0xC332, 0x4099, 0xC095, 0xC098, 0x409F,
                    0xC099, 0x4085}
ZERO_BASED_MODELS = {0x4079, 0xC088, 0x4093, 0xC094, 0xC097, 0xC07E, 0xC08F, 0x405D,
                     0xC082, 0xC083, 0xC07D, 0x406C, 0xC096, 0x409D, 0x4086, 0xC090,
                     0xC087, 0x4070, 0xC081, 0x4053, 0xC091, 0x4087, 0xC086, 0x4067,
                     0xC085, 0xC08C, 0xC084, 0xC092, 0xC09D, 0xC07F, 0xC080, 0x4074}

# profile format -> (buttons offset, G-shift buttons offset)
LAYOUTS = {7: (48, 112), 8: (48, 112)}
for _f in range(1, 6):
    LAYOUTS[_f] = (32, 96)

# ---------------------------------------------------------------- CRC ------

def crc16(data: bytes) -> int:
    crc = 0xFFFF
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) if crc & 0x8000 else (crc << 1)
            crc &= 0xFFFF
    return crc


def crc_ok(sector: bytes) -> bool:
    return crc16(sector[:-2]) == int.from_bytes(sector[-2:], "big")


def with_crc(sector: bytes) -> bytes:
    body = bytes(sector[:-2])
    return body + crc16(body).to_bytes(2, "big")

# ------------------------------------------------------ button codes -------

# 0x90 records: built-in mouse functions (numbering as in Solaar)
FUNCTIONS = {"wheel tilt left": 0x01, "wheel tilt right": 0x02, "dpi up": 0x03,
             "dpi down": 0x04, "dpi cycle": 0x05, "default dpi": 0x06,
             "sniper (dpi shift)": 0x07, "next profile": 0x08, "previous profile": 0x09,
             "cycle profile": 0x0A, "g-shift": 0x0B, "battery status": 0x0C,
             "scroll down": 0x10, "scroll up": 0x11}
FUNCTION_NAMES = {v: k for k, v in FUNCTIONS.items()}
BUTTON_NAMES = {"left": "left click", "right": "right click", "middle": "middle click",
                "back": "back button", "forward": "forward button",
                "wheel tilt left": "wheel tilt left", "wheel tilt right": "wheel tilt right",
                "dpi up": "dpi up button", "dpi down": "dpi down button",
                "dpi cycle": "dpi button", "sniper (dpi shift)": "sniper button",
                "cycle profile": "profile button", "next profile": "profile button",
                "g-shift": "g-shift button"}

MOUSE_BUTTONS = {"left": 0x01, "right": 0x02, "middle": 0x04, "back": 0x08, "forward": 0x10}
MEDIA = {
    "play_pause": 0x00CD, "next_track": 0x00B5, "prev_track": 0x00B6,
    "mute": 0x00E2, "volume_up": 0x00E9, "volume_down": 0x00EA,
}
MEDIA_LABELS = {
    "play_pause": "Play / pause", "next_track": "Next track", "prev_track": "Previous track",
    "mute": "Mute", "volume_up": "Volume up", "volume_down": "Volume down",
}
MODIFIERS = {"ctrl": 0x01, "shift": 0x02, "alt": 0x04, "win": 0x08,
             "rctrl": 0x10, "rshift": 0x20, "ralt": 0x40, "rwin": 0x80}
KEYS: dict[str, int] = {chr(ord("a") + i): 0x04 + i for i in range(26)}
KEYS.update({str(i): 0x1E + i - 1 for i in range(1, 10)})
KEYS.update({"0": 0x27, "enter": 0x28, "esc": 0x29, "backspace": 0x2A, "tab": 0x2B,
             "space": 0x2C, "-": 0x2D, "=": 0x2E, "[": 0x2F, "]": 0x30, "\\": 0x31,
             ";": 0x33, "'": 0x34, "`": 0x35, ",": 0x36, ".": 0x37, "/": 0x38,
             "capslock": 0x39, "printscreen": 0x46, "scrolllock": 0x47, "pause": 0x48,
             "insert": 0x49, "home": 0x4A, "pageup": 0x4B, "delete": 0x4C, "end": 0x4D,
             "pagedown": 0x4E, "right": 0x4F, "left": 0x50, "down": 0x51, "up": 0x52})
KEYS.update({f"f{i}": 0x3A + i - 1 for i in range(1, 13)})
KEYS.update({f"f{i}": 0x68 + i - 13 for i in range(13, 25)})
KEYS.update({"numlock": 0x53, "numdiv": 0x54, "nummult": 0x55, "numminus": 0x56, "numplus": 0x57,
             "numenter": 0x58, "num0": 0x62, "numdot": 0x63, "iso": 0x64, "menu": 0x65})
KEYS.update({f"num{i}": 0x59 + i - 1 for i in range(1, 10)})
KEY_NAMES = {v: k for k, v in KEYS.items()}
ALIASES = {"control": "ctrl", "escape": "esc", "return": "enter", "del": "delete",
           "pgup": "pageup", "pgdn": "pagedown", "windows": "win", "cmd": "win",
           "super": "win", "prtsc": "printscreen"}


def parse_keys(text: str) -> tuple[int, int]:
    """'ctrl+shift+c' -> (modifier bits, HID key code). Key may be 0 for modifier-only."""
    mods, key = 0, 0
    parts = [p.strip().lower() for p in text.replace(" ", "").split("+") if p.strip()]
    if not parts:
        raise ValueError("no key given")
    for p in parts:
        p = ALIASES.get(p, p)
        raw = re.fullmatch(r"key(?:0x)?([0-9a-f]{2})", p)  # what keys_text shows for other keys
        if raw:
            if key:
                raise ValueError("only one non-modifier key is allowed")
            key = int(raw.group(1), 16)
        elif p in MODIFIERS:
            mods |= MODIFIERS[p]
        elif p in KEYS:
            if key:
                raise ValueError("only one non-modifier key is allowed")
            key = KEYS[p]
        else:
            raise ValueError(f"unknown key '{p}'")
    return mods, key


def keys_text(mods: int, key: int) -> str:
    names = [n for n, bit in MODIFIERS.items() if mods & bit]
    if key:
        names.append(KEY_NAMES.get(key, f"key {key:02x}"))
    return "+".join(names) or "nothing"


def encode(action: dict) -> bytes:
    """Action dict -> 4-byte onboard button record."""
    t = action["type"]
    if t == "mouse":
        code = MOUSE_BUTTONS[action["button"]]
        return bytes([0x80, 0x01, code >> 8, code & 0xFF])
    if t == "keys":
        mods, key = parse_keys(action["keys"])
        return bytes([0x80, 0x02, mods, key])
    if t == "media":
        code = MEDIA[action["key"]]
        return bytes([0x80, 0x03, code >> 8, code & 0xFF])
    if t == "disabled":
        return bytes([0x80, 0x00, 0xFF, 0xFF])
    if t == "function":
        return bytes([0x90, FUNCTIONS[action["function"]], 0x00, 0x00])
    raise ValueError(f"unknown action type {t}")


def decode(rec: bytes) -> dict:
    """4-byte record -> action dict (type 'other' if not understood)."""
    if rec == b"\xff\xff\xff\xff":
        return {"type": "disabled"}
    if rec[0] >> 4 == 0 and rec[1]:
        return {"type": "macro", "raw": rec.hex()}
    if rec[0] >> 4 == 0x8:
        kind, val = rec[1], (rec[2] << 8) | rec[3]
        if kind == 0x01:
            for name, code in MOUSE_BUTTONS.items():
                if code == val:
                    return {"type": "mouse", "button": name}
        elif kind == 0x02:
            return {"type": "keys", "keys": keys_text(rec[2], rec[3])}
        elif kind == 0x03:
            for name, code in MEDIA.items():
                if code == val:
                    return {"type": "media", "key": name}
        elif kind == 0x00:
            return {"type": "disabled"}
    if rec[0] == 0x90 and rec[1] in FUNCTION_NAMES:
        return {"type": "function", "function": FUNCTION_NAMES[rec[1]]}
    return {"type": "other", "raw": rec.hex()}


def describe(action: dict) -> str:
    t = action["type"]
    if t == "mouse":
        return {"left": "Left click", "right": "Right click", "middle": "Middle click",
                "back": "Back (default)", "forward": "Forward (default)"}[action["button"]]
    if t == "keys":
        return f"Keys: {action['keys']}"
    if t == "media":
        return MEDIA_LABELS[action["key"]]
    if t == "disabled":
        return "Disabled"
    if t == "function":
        return action["function"]
    if t == "macro":
        return "Macro (kept)"
    return f"Other ({action.get('raw', '?')})"

# ------------------------------------------------------------ memory -------


class Onboard:
    def __init__(self, hidpp):
        self.h = hidpp
        r = self.h.call(F_ONBOARD, 0)
        self.memory, self.profile_format, self.macro_format = r[0], r[1], r[2]
        self.profile_count, self.oob_count, self.button_count = r[3], r[4], r[5]
        self.sector_count = r[6]
        self.sector_size = (r[7] << 8) | r[8]
        self.raw_info = bytes(r[:16])

    @property
    def layout(self):
        if self.memory != 1 or self.profile_format not in LAYOUTS:
            raise HidppError(9, f"onboard profile format {self.profile_format} is not supported")
        return LAYOUTS[self.profile_format]

    def read_sector(self, sector: int) -> bytes:
        size = self.sector_size
        out = bytearray()
        off = 0
        while off + 16 <= size:
            out += self.h.call(F_ONBOARD, 5, bytes([sector >> 8, sector & 0xFF,
                                                    off >> 8, off & 0xFF]))[:16]
            off += 16
        if off < size:  # final partial chunk: read the last 16 bytes, keep the tail
            tail = self.h.call(F_ONBOARD, 5, bytes([sector >> 8, sector & 0xFF,
                                                    (size - 16) >> 8, (size - 16) & 0xFF]))[:16]
            out += tail[16 - (size - off):]
        return bytes(out)

    def directory(self) -> list[tuple[int, int]]:
        data = self.read_sector(0x0000)
        if not crc_ok(data):
            raise HidppError(3, "profile directory checksum is wrong")
        entries = []
        for i in range(0, len(data) - 4, 4):
            sec = (data[i] << 8) | data[i + 1]
            if sec == 0xFFFF:
                break
            entries.append((sec, data[i + 2]))
        return entries

    def _one_based(self) -> bool | None:
        """Whether 'get active profile' counts from 1 on this model (libratbag's
        INDEX_OFFSET list). None = unknown model."""
        try:
            r = self.h.call(0x0003, 0)
            models = {(r[i] << 8) | r[i + 1] for i in (7, 9, 11)} - {0}
        except (HidppError, NoReply):
            return None
        if models & ONE_BASED_MODELS:
            return True
        if models & ZERO_BASED_MODELS:
            return False
        return None

    def active_profile(self) -> tuple[int, int]:
        """(position in the profile directory, sector) of the profile in use."""
        d = self.directory()
        if not d:
            raise HidppError(3, "no onboard profiles")
        raw = self.h.call(F_ONBOARD, 4)[1]
        ok = lambda i: 0 <= i < len(d) and d[i][1] and 1 <= d[i][0] < min(self.sector_count, 0x100)
        one = self._one_based()
        if one is None:
            # unknown model: newer profile formats (SUPERSTRIKE) count from 1
            one = self.profile_format >= 6
        order = [raw - 1, raw] if one else [raw, raw - 1]
        for i in order:
            if ok(i):
                return i, d[i][0]
        for i, (sec, en) in enumerate(d):
            if ok(i):
                return i, sec
        raise HidppError(3, "no enabled onboard profile")

    def active_sector(self) -> int:
        return self.active_profile()[1]

    def _write_raw(self, sector: int, data: bytes):
        self.h.call(F_ONBOARD, 6, bytes([sector >> 8, sector & 0xFF, 0, 0,
                                         len(data) >> 8, len(data) & 0xFF]))
        for off in range(0, len(data), 16):
            self.h.call(F_ONBOARD, 7, data[off:off + 16].ljust(16, b"\x00"))
        self.h.call(F_ONBOARD, 8)

    # -- high level ----------------------------------------------------------
    def read_buttons(self, sector: int | None = None) -> list[dict]:
        sector = sector or self.active_sector()
        data = self.read_sector(sector)
        off, _ = self.layout
        return [decode(data[off + 4 * i: off + 4 * i + 4]) for i in range(self.button_count)]

    def set_buttons(self, changes: dict[int, dict], backup_dir: Path | None = None,
                    log=lambda *_: None) -> int:
        """changes: {button index (0-based): action}. Returns the sector written."""
        off, shift_off = self.layout

        def m(b):
            for idx, action in changes.items():
                if not 0 <= idx < self.button_count:
                    raise ValueError(f"no button {idx + 1}")
                rec = encode(action)
                x, y = off + 4 * idx, shift_off + 4 * idx
                # keep the G-shift layer in step if it mirrored the normal layer
                if b[y:y + 4] == b[x:x + 4]:
                    b[y:y + 4] = rec
                b[x:x + 4] = rec
        return self.patch_profile(m, backup_dir, log, "buttons")

    def _write_verified(self, sector: int, data: bytes):
        """Write a sector and read it back; up to 3 attempts, also when the mouse stops answering."""
        last: Exception = NoReply("no reply from the mouse")
        for attempt in range(3):
            if attempt:
                time.sleep(0.3)
            try:
                self._write_raw(sector, data)
                if self.read_sector(sector) == data:
                    return
                last = HidppError(4, "write did not verify")
            except (HidppError, NoReply, OSError) as e:
                last = e
        raise last

    def _check_buttons(self, data: bytes):
        """Every button must hold a record we know (macro, 8x key/click, 9x function, FF off),
        otherwise the layout is a wrong guess for this mouse."""
        off, _ = self.layout
        recs = [data[off + 4 * i: off + 4 * i + 4] for i in range(self.button_count)]
        # 00 xx = play macro (01: from ROM), 10 = stop it, 20 = stop all (Solaar, ButtonBehavior)
        ok = all(r[0] in (0, 1, 0x10, 0x11, 0x20) or r[0] >> 4 in (8, 9) or r == b"\xff" * 4
                 for r in recs)
        if not ok or not any(r[0] >> 4 in (8, 9) for r in recs):
            raise HidppError(3, "layout not recognised, nothing written")

    def model_key(self) -> str:
        """Same name as the exe uses, so its 'restore backup' list shows these backups too."""
        try:
            r = self.h.call(0x0003, 0)
        except (HidppError, NoReply):
            return "unknown"
        ids = [(r[i] << 8) | r[i + 1] for i in (7, 9, 11)]
        return "-".join(f"{m:04x}" for m in ids if m) or "unknown"

    def _backup(self, backup_dir: Path, sector: int, data: bytes, tag: str) -> str:
        model, now = self.model_key(), int(time.time())
        body = json.dumps({"model": model, "sector": sector, "data": data.hex(), "tag": tag,
                           "time": now, "format": self.profile_format})
        try:
            backup_dir.mkdir(parents=True, exist_ok=True)
            n = 1
            while True:
                name = f"profile-{model}-{sector:04X}-{now}-{tag}" + (f"-{n}" if n > 1 else "") + ".json"
                try:
                    with open(backup_dir / name, "x", encoding="utf-8") as f:
                        f.write(body)
                    return name
                except FileExistsError:
                    n += 1
        except OSError as e:
            raise HidppError(3, f"couldn't write the backup file ({e.strerror}), so the mouse "
                                "wasn't touched") from e

    def _save(self, sector: int, old: bytes, new: bytes, backup_dir: Path | None, tag: str, log):
        if backup_dir:
            log(f"backup saved: {self._backup(backup_dir, sector, old, tag)}")
        try:
            self._write_verified(sector, new)
        except (HidppError, NoReply, OSError) as e:
            try:
                self._write_verified(sector, old)
            except (HidppError, NoReply, OSError):
                raise HidppError(6, f"{e}. your previous settings couldn't be put back either. wake "
                                    "the mouse and run: logiquit-cli.bat restore") from e
            self.reload(sector)
            raise HidppError(6, f"{e}. your previous settings were put back") from e
        self.reload(sector)

    def button_names(self) -> list[str]:
        """Name each button after what it does in the factory profile."""
        off, _ = self.layout
        names = []
        try:
            rom = self.read_sector(0x0101)
        except HidppError:
            rom = b""
        for i in range(self.button_count):
            rec = rom[off + 4 * i: off + 4 * i + 4] if len(rom) >= off + 4 * i + 4 else b""
            a = decode(rec) if rec else {"type": "other"}
            key = a.get("button") or a.get("function")
            names.append(BUTTON_NAMES.get(key, f"button {i + 1}"))
        return names

    def rate_index(self, sector: int | None = None) -> int:
        return self.read_sector(sector or self.active_sector())[self.rate_at]

    # polling rate byte: format 8 stores an index (0=125 .. 6=8000 Hz, measured on the
    # PRO X2 SUPERSTRIKE); older formats store the interval in ms (1 = 1000 Hz)
    def rate_hz(self, byte: int) -> int | None:
        if self.profile_format >= 6:
            return {0: 125, 1: 250, 2: 500, 3: 1000, 4: 2000, 5: 4000, 6: 8000}.get(byte)
        return 1000 // byte if 1 <= byte <= 8 else None

    def rate_byte(self, hz: int) -> int:
        if self.profile_format >= 6:
            return {125: 0, 250: 1, 500: 2, 1000: 3, 2000: 4, 4000: 5, 8000: 6}[hz]
        return max(1, min(8, round(1000 / hz)))

    def patch_profile(self, mutate, backup_dir: Path | None = None, log=lambda *_: None,
                      tag: str = "edit") -> int:
        """Read the active profile, let mutate(bytearray) change it, write it back safely."""
        self.layout
        sector = self.active_sector()
        if not 1 <= sector < min(self.sector_count, 0x100):
            raise HidppError(3, f"refusing to write sector 0x{sector:04X}")
        old = self.read_sector(sector)
        if len(old) != self.sector_size or not crc_ok(old):
            raise HidppError(3, "current profile checksum is wrong; not touching it")
        self._check_buttons(old)
        new = bytearray(old)
        mutate(new)
        new = with_crc(bytes(new))
        if new == old:
            log("nothing to change")
            self.reload(sector)
            return sector
        self._save(sector, old, new, backup_dir, tag, log)
        return sector

    @property
    def rate_at(self) -> int:
        """Newer formats keep two polling rates: byte 0 for the receiver, byte 1 for the cable."""
        return 1 if self.profile_format >= 6 and self.h.devnum == 0xFF else 0

    def set_rate_index(self, idx: int, backup_dir: Path | None = None,
                       log=lambda *_: None) -> int:
        if not 0 <= idx <= 6:
            raise ValueError("rate index must be 0-6")

        def m(b):
            if b[self.rate_at] > 8:
                raise HidppError(3, f"unexpected rate byte {b[self.rate_at]:#x}; nothing written")
            b[self.rate_at] = idx
        return self.patch_profile(m, backup_dir, log, "rate")

    def set_rate_hz(self, hz: int, backup_dir: Path | None = None, log=lambda *_: None) -> int:
        byte = self.rate_byte(hz)

        def m(b):
            if b[self.rate_at] > 8:
                raise HidppError(3, f"unexpected rate byte {b[self.rate_at]:#x}; nothing written")
            b[self.rate_at] = byte
        return self.patch_profile(m, backup_dir, log, "rate")

    # DPI stages: format 8 = 5 x (X le16, Y le16, LOD) at offset 4;
    # formats 1-5 = 5 x le16 at offset 3
    def read_stages(self, sector: int | None = None) -> list[dict]:
        d = self.read_sector(sector or self.active_sector())
        out = []
        for i in range(5):
            if self.profile_format >= 6:
                o = 4 + 5 * i
                x = d[o] | (d[o + 1] << 8)
                out.append({"dpi": 0 if x == 0xFFFF else x, "lod": d[o + 4]})
            else:
                o = 3 + 2 * i
                x = d[o] | (d[o + 1] << 8)
                out.append({"dpi": 0 if x == 0xFFFF else x, "lod": None})
        return out

    def set_stages(self, dpis: list[int], lod: int | None = None, default: int | None = None,
                   backup_dir: Path | None = None, log=lambda *_: None) -> int:
        dpis = [int(x) for x in dpis if int(x) > 0][:5]
        if not dpis:
            raise ValueError("enter at least one dpi stage")
        wide = self.profile_format >= 6
        start_at, sniper_at = (2, 3) if wide else (1, 2)

        def stage(b, i):
            o = 4 + 5 * i if wide else 3 + 2 * i
            return b[o] | (b[o + 1] << 8)

        def m(b):
            sniper = stage(b, b[sniper_at]) if b[sniper_at] < 5 else 0
            for i in range(5):
                v = dpis[i] if i < len(dpis) else 0
                if wide:
                    o = 4 + 5 * i
                    b[o:o + 4] = bytes([v & 0xFF, v >> 8, v & 0xFF, v >> 8])
                    if lod is not None:
                        b[o + 4] = lod
                else:
                    o = 3 + 2 * i
                    b[o:o + 2] = (bytes([v & 0xFF, v >> 8]) if v else b"\xff\xff")
            if default is not None or wide:
                b[start_at] = min(default or 0, len(dpis) - 1)
            # keep the sniper button on the same dpi, or at least on a stage that exists
            b[sniper_at] = dpis.index(sniper) if sniper in dpis else min(b[sniper_at], len(dpis) - 1)
        return self.patch_profile(m, backup_dir, log, "dpi")

    def set_hits(self, values: bytes, backup_dir: Path | None = None) -> int:
        """Format 8 keeps the hits settings at 0x26 (left, right) and loads them at power-on."""
        def m(b):
            for a, r, h in (b[0x26:0x29], b[0x29:0x2C]):
                if not 1 <= a >> 2 <= 10 or r >> 2 > 5 or h >> 2 > 5 or a & 3 or r & 2 or h & 3:
                    raise HidppError(3, "the hits settings in the profile look odd, nothing written")
            b[0x26:0x2C] = values
        return self.patch_profile(m, backup_dir, tag="hits")

    def restore(self, backup_file: Path, backup_dir: Path | None = None):
        try:
            d = json.loads(Path(backup_file).read_text("utf-8"))
            sector, data = d["sector"], bytes.fromhex(d["data"])
        except (OSError, ValueError, KeyError, TypeError) as e:
            raise HidppError(3, f"backup file can't be read ({e})") from e
        if len(data) != self.sector_size or not crc_ok(data) or not 1 <= sector < min(self.sector_count, 0x100):
            raise HidppError(3, "backup file is not valid for this mouse")
        if d.get("format") not in (None, 0, self.profile_format) or d.get("model") not in (None, self.model_key()):
            raise HidppError(3, "that backup is from a different kind of mouse")
        if d.get("extra"):
            raise HidppError(3, "that backup has macros in it, restore it with the LogiQuit.exe app")
        if sector not in [s for s, _ in self.directory()]:
            raise HidppError(3, "that backup is for a profile slot this mouse doesn't have")
        self._check_buttons(data)
        now = self.read_sector(sector)
        if now == data:
            self.reload(sector)
        elif crc_ok(now):
            self._save(sector, now, data, backup_dir, "before-restore", lambda *_: None)
        else:  # damaged: nothing worth putting back
            self._write_verified(sector, data)
            self.reload(sector)

    def reload(self, sector: int):
        """Make the mouse use the freshly written profile."""
        self.h.call(F_ONBOARD, 1, bytes([1]))                       # onboard mode
        pos = next((i for i, (sec, _e) in enumerate(self.directory()) if sec == sector), None)
        if pos is None:
            raise HidppError(3, f"sector 0x{sector:04X} is not in the profile directory")
        self.h.call(F_ONBOARD, 3, bytes([0, pos + 1]))  # activate profile (counted from 1)
