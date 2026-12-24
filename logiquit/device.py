"""High-level control of a Logitech G mouse (built for the PRO X SUPERLIGHT 2)."""
from __future__ import annotations

import os
import time
from dataclasses import dataclass
from pathlib import Path

from .hidpp import (DeviceOffline, Hidpp20, HidppError, HidTransport, NoReply,
                    find_hidpp_interfaces)

# HID++ 2.0 feature ids
F_ROOT = 0x0000
F_FEATURE_SET = 0x0001
F_FW_VERSION = 0x0003
F_NAME = 0x0005
F_BATTERY_STATUS = 0x1000
F_UNIFIED_BATTERY = 0x1004
F_ADJUSTABLE_DPI = 0x2201
F_EXT_DPI = 0x2202
F_REPORT_RATE = 0x8060
F_EXT_REPORT_RATE = 0x8061
F_ONBOARD_PROFILES = 0x8100
F_ANALOG_BUTTONS = 0x1B0C
# 0 = not set, the mouse then falls back to medium (seen on the PRO X2 SUPERSTRIKE)
LOD_NAMES = {1: "low", 2: "medium", 3: "high"}

FEATURE_NAMES = {
    0x0000: "Root", 0x0001: "Feature set", 0x0003: "Firmware info",
    0x0005: "Device name", 0x0007: "Friendly name", 0x0020: "Config change",
    0x1000: "Battery status", 0x1001: "Battery voltage", 0x1004: "Unified battery",
    0x1D4B: "Wireless status", 0x1B04: "Reprogrammable controls v4",
    0x18A1: "LED sw control", 0x1802: "Device reset", 0x1803: "GPIO",
    0x1805: "OOB state", 0x1806: "Config device props", 0x1811: "?",
    0x2201: "Adjustable DPI", 0x2202: "Extended DPI", 0x8060: "Report rate",
    0x8061: "Extended report rate", 0x8100: "Onboard profiles",
    0x8110: "Mouse button spy", 0x8090: "Mode status",
}

# 0x8061 rate index -> Hz
EXT_RATES_HZ = {0: 125, 1: 250, 2: 500, 3: 1000, 4: 2000, 5: 4000, 6: 8000}

CHARGING = {0: "discharging", 1: "charging", 2: "charging (slow)",
            3: "fully charged", 4: "charging error"}

# Models that list 0x8061 but ignore it (rate is set inside the onboard profile).
RATE_IGNORED_MODELS = ()

MODE_ONBOARD = 1
MODE_HOST = 2


def _backup_dir() -> Path:
    return Path(os.environ.get("APPDATA", ".")) / "LogiQuit" / "backups"


@dataclass
class Battery:
    percent: int | None
    status: str
    charging: bool


@dataclass
class DpiCaps:
    min: int
    max: int
    step: int          # 0 when only discrete values are allowed
    values: list[int]  # every allowed value

    def snap(self, dpi: int) -> int:
        dpi = max(self.min, min(self.max, int(dpi)))
        return min(self.values, key=lambda v: abs(v - dpi))


def parse_dpi_list(words: list[int]) -> DpiCaps:
    """Decode a 0x2201 DPI list: plain values, or 0xE000|step markers meaning
    'every <step> from the previous value up to the next value'."""
    values: list[int] = []
    step = 0
    i = 0
    while i < len(words):
        w = words[i]
        if w == 0:
            break
        if w >> 13 == 0b111:
            step = w & 0x1FFF
            end = words[i + 1]
            values.extend(range(values[-1] + step, end + 1, step))
            i += 2
            continue
        values.append(w)
        i += 1
    values = sorted(set(values))
    if not values:
        raise HidppError(3, "empty DPI list")
    return DpiCaps(values[0], values[-1], step, values)


class Mouse:
    def __init__(self, transport, devnum: int, link: str, iface_name: str):
        self.t = transport
        self.h = Hidpp20(transport, devnum)
        self.devnum = devnum
        self.link = link            # "wireless" | "wired"
        self.iface_name = iface_name
        self._dpi_caps: DpiCaps | None = None
        self._rates: list[int] | None = None

    # -- discovery ---------------------------------------------------------
    @classmethod
    def open_all(cls) -> list["Mouse"]:
        """Open every reachable HID++ 2.0 mouse (several receivers may be plugged in)."""
        ifaces = find_hidpp_interfaces()
        if not ifaces:
            raise RuntimeError(
                "No Logitech receiver or wired mouse found. Plug in the "
                "LIGHTSPEED receiver or the USB cable.")
        found, asleep = [], []
        for iface in ifaces:
            try:
                t = HidTransport(iface["path"], iface.get("paths", ()))
            except OSError:
                continue
            mine = []
            nums = range(1, 7) if iface["kind"] == "receiver" else (0xFF,)
            for n in nums:
                m = cls(t, n, "wireless" if n != 0xFF else "wired", iface["name"])
                try:
                    major, _ = m.h.ping()
                except DeviceOffline as e:
                    asleep.append(f"#{n}:err{e.code}")
                    continue
                except HidppError as e:
                    asleep.append(f"#{n}:hidpp-err{e.code}")
                    continue
                except NoReply:
                    asleep.append(f"#{n}:no-reply")
                    continue
                if major >= 2 and m.is_mouse():
                    mine.append(m)
            if mine:
                found += mine
            else:
                t.close()
        if found:
            return found
        if asleep:
            raise DeviceOffline(
                8, "Receiver found, but the mouse is asleep or off. "
                   "Switch it on or move it, then try again. [" + " ".join(asleep) + "]")
        raise RuntimeError("Found a Logitech interface but no HID++ 2.0 mouse answered.")

    @classmethod
    def open(cls, prefer: str | None = None) -> "Mouse":
        """Open one mouse: the one named `prefer` if it is there, else the first."""
        mice = cls.open_all()
        pick = mice[0]
        if prefer:
            for m in mice:
                try:
                    if m.name() == prefer:
                        pick = m
                        break
                except (HidppError, NoReply):
                    pass
        for m in mice:
            if m is not pick and m.t is not pick.t:
                m.t.close()
        return pick

    def close(self):
        self.t.close()

    def alive(self) -> bool:
        for _ in range(2):  # one lost answer is not a mouse that went away
            try:
                self.h.ping()
                return True
            except NoReply:
                continue
            except (HidppError, OSError):
                return False
        return False

    # -- info --------------------------------------------------------------
    def is_mouse(self) -> bool:
        """0x0005 function 2 = device type: 3 mouse, 5 trackball; keyboards are not for this app."""
        try:
            return not self.h.has(F_NAME) or self.h.call(F_NAME, 2)[0] in (3, 5)
        except (HidppError, NoReply):
            return True

    def name(self) -> str:
        if not self.h.has(F_NAME):
            return self.iface_name
        length = self.h.call(F_NAME, 0)[0]
        out = b""
        while len(out) < length:
            out += self.h.call(F_NAME, 1, bytes([len(out)]))
        return out[:length].split(b"\x00")[0].decode("utf-8", "replace")

    def firmware(self) -> list[str]:
        if not self.h.has(F_FW_VERSION):
            return []
        count = self.h.call(F_FW_VERSION, 0)[0]
        kinds = {0: "firmware", 1: "bootloader", 2: "hardware", 3: "radio"}
        out = []
        for i in range(count):
            r = self.h.call(F_FW_VERSION, 1, bytes([i]))
            prefix = r[1:4].decode("ascii", "replace").strip("\x00 ")
            ver = f"{prefix} {r[4]:02X}.{r[5]:02X}.B{(r[6] << 8) | r[7]:04X}"
            out.append(f"{kinds.get(r[0], 'entity')}: {ver.strip()}")
        return out

    def features(self) -> list[tuple[int, int, int]]:
        return self.h.list_features()

    # -- battery -----------------------------------------------------------
    def battery(self) -> Battery | None:
        if self.h.has(F_UNIFIED_BATTERY):
            r = self.h.call(F_UNIFIED_BATTERY, 1)
            pct, _level, chg, _ext = r[0], r[1], r[2], r[3]
            return Battery(pct, CHARGING.get(chg, "unknown"), chg in (1, 2, 3))
        if self.h.has(F_BATTERY_STATUS):
            r = self.h.call(F_BATTERY_STATUS, 0)
            status = {0: "discharging", 1: "charging", 2: "almost full",
                      3: "fully charged", 4: "charging (slow)"}.get(r[2], "unknown")
            return Battery(r[0] or None, status, r[2] in (1, 2, 3, 4))
        return None

    # -- DPI ---------------------------------------------------------------
    # Older mice use Adjustable DPI (0x2201); newer ones (SUPERLIGHT 2 DEX,
    # SUPERSTRIKE, recent firmware) use Extended Adjustable DPI (0x2202).
    def _dpi_feature(self) -> int:
        if self.h.has(F_EXT_DPI):
            return F_EXT_DPI
        if self.h.has(F_ADJUSTABLE_DPI):
            return F_ADJUSTABLE_DPI
        raise HidppError(9, "DPI can't be changed on this device")

    def dpi_caps(self) -> DpiCaps:
        if self._dpi_caps is None:
            feat = self._dpi_feature()
            # 0x2201: fn1(sensor, 0, page), reply skips 1 byte (sensor)
            # 0x2202: fn2(sensor, direction=X, page), reply skips 3 bytes
            fn, skip = (1, 1) if feat == F_ADJUSTABLE_DPI else (2, 3)
            raw = b""
            for page in range(16):
                raw += self.h.call(feat, fn, bytes([0, 0, page]))[skip:]
                words = [(raw[i] << 8) | raw[i + 1] for i in range(0, len(raw) - 1, 2)]
                if 0 in words:
                    break
            self._dpi_caps = parse_dpi_list(words)
        return self._dpi_caps

    def _ext_dpi_params(self) -> bytes:
        # [sensor, X(2), defaultX(2), Y(2), defaultY(2), LOD]
        return self.h.call(F_EXT_DPI, 5, bytes([0]))

    def get_dpi(self) -> int:
        if self._dpi_feature() == F_EXT_DPI:
            r = self._ext_dpi_params()
        else:
            r = self.h.call(F_ADJUSTABLE_DPI, 2, bytes([0]))
        return (r[1] << 8) | r[2]

    def set_dpi(self, dpi: int) -> int:
        dpi = self.dpi_caps().snap(dpi)
        hi, lo = dpi >> 8, dpi & 0xFF
        if self._dpi_feature() == F_EXT_DPI:
            cur = self._ext_dpi_params()
            lod = cur[9] if len(cur) > 9 else 0
            has_y = ((cur[5] << 8) | cur[6]) != 0
            y = bytes([hi, lo]) if has_y else b"\x00\x00"
            self.h.call(F_EXT_DPI, 6, bytes([0, hi, lo]) + y + bytes([lod]))
        else:
            self.h.call(F_ADJUSTABLE_DPI, 3, bytes([0, hi, lo]))
        return dpi

    # -- lift-off distance (0x2202 only) ----------------------------------
    def lod_supported(self) -> bool:
        if not self.h.has(F_EXT_DPI):
            return False
        return bool(self.h.call(F_EXT_DPI, 1, bytes([0]))[2] & 0x02)

    def get_lod(self) -> int | None:
        if not self.lod_supported():
            return None
        return self._ext_dpi_params()[9]

    def set_lod(self, lod: int) -> int:
        if lod not in LOD_NAMES or not self.lod_supported():
            raise HidppError(9, "lift-off distance can't be changed on this device")
        from .onboard import Onboard
        ob = Onboard(self.h) if self.h.has(F_ONBOARD_PROFILES) else None
        if ob and ob.profile_format >= 6:
            backup = _backup_dir()

            def m(b):
                for i in range(5):
                    b[4 + 5 * i + 4] = lod
            ob.patch_profile(m, backup, tag="lod")
        else:
            cur = self._ext_dpi_params()
            self.h.call(F_EXT_DPI, 6, bytes([0, cur[1], cur[2], cur[5], cur[6], lod]))
        for _ in range(5):  # the sensor can need a moment
            now = self.get_lod()
            if now == lod:
                break
            time.sleep(0.15)
        if now != lod:
            raise HidppError(5, f"wrote lift-off {LOD_NAMES[lod]} but the mouse reports "
                                f"{LOD_NAMES.get(now, now)}")
        return lod

    # -- HITS: analog buttons with actuation / rapid trigger / haptics (0x1B0C) --
    def has_hits(self) -> bool:
        return self.h.has(F_ANALOG_BUTTONS)

    def hits_caps(self) -> dict:
        r = self.h.call(F_ANALOG_BUTTONS, 0)
        return {"buttons": min(r[1], 2) or 2, "actuation": (r[2] >> 2) or 10,
                "rapid": (r[3] >> 2) or 5, "haptics": (r[4] >> 2) or 5}

    def get_hits(self, button: int) -> dict:
        r = self.h.call(F_ANALOG_BUTTONS, 2, bytes([button]))
        # byte 2: bit 0 = rapid trigger on, bits 7..2 = level (seen from G HUB);
        # G HUB turns it off by writing level 1 with bit 0 clear. 0 here means off.
        return {"actuation": r[1] >> 2, "rapid": (r[2] >> 2) if r[2] & 1 else 0,
                "haptics": r[3] >> 2}

    def save_hits(self, values: list[dict]) -> bool:
        """Save both buttons in the profile and use them now. False: this mouse's profile has
        no place for them, so they last until the mouse is turned off."""
        from .onboard import Onboard
        saved = False
        if self.h.has(F_ONBOARD_PROFILES):
            ob = Onboard(self.h)
            if ob.profile_format == 8:
                caps = self.hits_caps()
                b = b"".join(self._hits_bytes(caps, v["actuation"], v["rapid"], v["haptics"])
                             for v in values[:2])
                ob.set_hits(b, _backup_dir())
                saved = True
        for i, v in enumerate(values):
            self.set_hits(i, v["actuation"], v["rapid"], v["haptics"])
        return saved

    @staticmethod
    def _hits_bytes(caps: dict, actuation: int, rapid: int, haptics: int) -> bytes:
        if not (1 <= actuation <= caps["actuation"] and 0 <= rapid <= caps["rapid"]
                and 0 <= haptics <= caps["haptics"]):
            raise ValueError("value out of range")
        return bytes([actuation << 2, (rapid << 2) | 1 if rapid else 1 << 2, haptics << 2])

    def set_hits(self, button: int, actuation: int, rapid: int, haptics: int) -> dict:
        b = self._hits_bytes(self.hits_caps(), actuation, rapid, haptics)
        self.h.call(F_ANALOG_BUTTONS, 1, bytes([button]) + b)
        now = self.get_hits(button)
        want = {"actuation": actuation, "rapid": rapid, "haptics": haptics}
        if now != want:
            raise HidppError(5, f"mouse reports {now} after writing {want}")
        return now

    # -- polling rate ------------------------------------------------------
    def report_rates(self) -> list[int]:
        """Supported polling rates in Hz, ascending."""
        if self._rates is None:
            name = self.name().upper()
            if any(m in name for m in RATE_IGNORED_MODELS):
                self._rates = []
            elif self.h.has(F_EXT_REPORT_RATE):
                r = self.h.call(F_EXT_REPORT_RATE, 1)
                mask = (r[0] << 8) | r[1]
                self._rates = [hz for i, hz in EXT_RATES_HZ.items() if mask & (1 << i)]
            elif self.h.has(F_REPORT_RATE):
                mask = self.h.call(F_REPORT_RATE, 0)[0]
                self._rates = sorted(1000 // (i + 1) for i in range(8) if mask & (1 << i))
            else:
                self._rates = []
        return self._rates

    def _profile_rate(self):
        """Onboard-profile mice (e.g. PRO X2 SUPERSTRIKE) take the polling rate from
        byte 0 of the active profile (0=125 ... 6=8000 Hz). Measured on hardware."""
        if not self.h.has(F_ONBOARD_PROFILES):
            return None
        try:
            from .onboard import Onboard
            ob = Onboard(self.h)
            ob.layout
            hz = ob.rate_hz(ob.rate_index())
        except DeviceOffline:
            raise
        except (HidppError, NoReply):
            return None
        return (ob, hz) if hz else None

    def rate_is_saved_on_mouse(self) -> bool:
        return self._profile_rate() is not None

    def get_report_rate(self) -> int | None:
        pr = self._profile_rate()
        if pr:
            return pr[1]
        if self.h.has(F_EXT_REPORT_RATE):
            return EXT_RATES_HZ.get(self.h.call(F_EXT_REPORT_RATE, 2)[0])
        if self.h.has(F_REPORT_RATE):
            ms = self.h.call(F_REPORT_RATE, 1)[0]
            return 1000 // ms if ms else None
        return None

    def set_report_rate(self, hz: int) -> int:
        rates = self.report_rates()
        if not rates:
            raise HidppError(9, "polling rate can't be changed on this device")
        hz = min(rates, key=lambda r: abs(r - hz))
        pr = self._profile_rate()
        if pr:
            ob, _ = pr
            ob.set_rate_hz(hz, _backup_dir())
            now = self.get_report_rate()
            if now != hz:
                raise HidppError(5, f"wrote {hz} Hz but the profile reads back {now} Hz")
            return hz
        if self.h.has(F_EXT_REPORT_RATE):
            idx = {v: k for k, v in EXT_RATES_HZ.items()}[hz]
            self.h.call(F_EXT_REPORT_RATE, 3, bytes([idx]))
        else:
            self.h.call(F_REPORT_RATE, 2, bytes([1000 // hz]))
        now = self.get_report_rate()
        if now != hz:
            raise HidppError(
                5, f"the mouse accepted {hz} Hz but is still at {now} Hz")
        return hz

    # -- onboard memory vs software mode ----------------------------------
    def has_onboard(self) -> bool:
        return self.h.has(F_ONBOARD_PROFILES)

    def get_mode(self) -> int | None:
        if not self.has_onboard():
            return None
        return self.h.call(F_ONBOARD_PROFILES, 2)[0]

    def set_mode(self, mode: int):
        if self.has_onboard():
            self.h.call(F_ONBOARD_PROFILES, 1, bytes([mode]))

    def ensure_host_mode(self):
        """Settings written by software only stick while onboard memory is off."""
        if self.has_onboard() and self.get_mode() != MODE_HOST:
            self.set_mode(MODE_HOST)

    def apply(self, dpi: int | None = None, rate: int | None = None) -> dict:
        if dpi is not None and dpi <= 0:
            raise ValueError("dpi must be more than 0")
        self.ensure_host_mode()
        out = {}
        if dpi is not None:
            out["dpi"] = self.set_dpi(dpi)
        if rate:
            out["rate"] = self.set_report_rate(rate)
        return out
