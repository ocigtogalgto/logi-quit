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
import time
from pathlib import Path

from .hidpp import HidppError

F_ONBOARD = 0x8100

# profile format -> (buttons offset, G-shift buttons offset)
LAYOUTS = {8: (48, 112)}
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
        if p in MODIFIERS:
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
        names.append(KEY_NAMES.get(key, f"key 0x{key:02X}"))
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
    raise ValueError(f"unknown action type {t}")


def decode(rec: bytes) -> dict:
    """4-byte record -> action dict (type 'other' if not understood)."""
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

    def active_sector(self) -> int:
        r = self.h.call(F_ONBOARD, 4)
        sec = (r[0] << 8) | r[1]
        if not 1 <= sec < self.sector_count:
            # running from ROM defaults: use the first enabled flash profile
            enabled = [s for s, e in self.directory() if e]
            if not enabled:
                raise HidppError(3, "no enabled onboard profile")
            sec = enabled[0]
        return sec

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
        sector = self.active_sector()
        if not 1 <= sector < min(self.sector_count, 0x100):
            raise HidppError(3, f"refusing to write sector 0x{sector:04X}")
        old = self.read_sector(sector)
        if len(old) != self.sector_size or not crc_ok(old):
            raise HidppError(3, "current profile checksum is wrong; not touching it")
        # Sanity check: every button slot must hold a record we recognise,
        # otherwise the layout guess is wrong for this device.
        for i in range(self.button_count):
            rec = old[off + 4 * i: off + 4 * i + 4]
            if rec[0] >> 4 not in (0x8, 0x9) and rec != b"\xff\xff\xff\xff":
                raise HidppError(3, f"unexpected data in button slot {i + 1} ({rec.hex()}); "
                                    "layout not recognised, nothing written")
        if backup_dir:
            backup_dir.mkdir(parents=True, exist_ok=True)
            name = f"profile-{sector:04X}-{time.strftime('%Y%m%d-%H%M%S')}.json"
            (backup_dir / name).write_text(json.dumps({
                "sector": sector, "info": self.raw_info.hex(), "data": old.hex()}), "utf-8")
            log(f"backup saved: {name}")
        new = bytearray(old)
        for idx, action in changes.items():
            if not 0 <= idx < self.button_count:
                raise ValueError(f"no button {idx + 1}")
            rec = encode(action)
            a = off + 4 * idx
            b = shift_off + 4 * idx
            # keep the G-shift layer in step if it mirrored the normal layer
            if new[b:b + 4] == new[a:a + 4]:
                new[b:b + 4] = rec
            new[a:a + 4] = rec
        new = with_crc(bytes(new))
        if new == old:
            log("nothing to change")
            return sector
        self._write_raw(sector, new)
        back = self.read_sector(sector)
        if back != new:
            log("read-back mismatch, restoring backup")
            self._write_raw(sector, old)
            if self.read_sector(sector) != old:
                raise HidppError(4, "write failed AND restore failed; the mouse will use its "
                                    "built-in default profile. Re-run to restore from backup.")
            raise HidppError(4, "write did not verify; original profile restored")
        self.reload(sector)
        return sector

    def rate_index(self, sector: int | None = None) -> int:
        return self.read_sector(sector or self.active_sector())[0]

    def set_rate_index(self, idx: int, backup_dir: Path | None = None,
                       log=lambda *_: None) -> int:
        if not 0 <= idx <= 6:
            raise ValueError("rate index must be 0-6")
        off, _ = self.layout
        sector = self.active_sector()
        if not 1 <= sector < min(self.sector_count, 0x100):
            raise HidppError(3, f"refusing to write sector 0x{sector:04X}")
        old = self.read_sector(sector)
        if len(old) != self.sector_size or not crc_ok(old):
            raise HidppError(3, "current profile checksum is wrong; not touching it")
        if old[0] > 6:
            raise HidppError(3, f"unexpected rate byte {old[0]:#x}; nothing written")
        for i in range(self.button_count):
            rec = old[off + 4 * i: off + 4 * i + 4]
            if rec[0] >> 4 not in (0x8, 0x9) and rec != b"\xff\xff\xff\xff":
                raise HidppError(3, "layout not recognised, nothing written")
        if backup_dir:
            backup_dir.mkdir(parents=True, exist_ok=True)
            name = f"profile-{sector:04X}-{time.strftime('%Y%m%d-%H%M%S')}-rate.json"
            (backup_dir / name).write_text(json.dumps({
                "sector": sector, "info": self.raw_info.hex(), "data": old.hex()}), "utf-8")
            log(f"backup saved: {name}")
        new = bytearray(old)
        new[0] = idx
        new = with_crc(bytes(new))
        if new == old:
            self.reload(sector)
            return sector
        self._write_raw(sector, new)
        if self.read_sector(sector) != new:
            self._write_raw(sector, old)
            raise HidppError(4, "write did not verify; original profile restored")
        self.reload(sector)
        return sector

    def restore(self, backup_file: Path):
        d = json.loads(Path(backup_file).read_text("utf-8"))
        sector, data = d["sector"], bytes.fromhex(d["data"])
        if len(data) != self.sector_size or not crc_ok(data) or not 1 <= sector < 0x100:
            raise HidppError(3, "backup file is not valid")
        self._write_raw(sector, data)
        if self.read_sector(sector) != data:
            raise HidppError(4, "restore did not verify")
        self.reload(sector)

    def reload(self, sector: int):
        """Make the mouse use the freshly written profile."""
        self.h.call(F_ONBOARD, 1, bytes([1]))                       # onboard mode
        self.h.call(F_ONBOARD, 3, bytes([sector >> 8, sector & 0xFF]))  # activate profile
