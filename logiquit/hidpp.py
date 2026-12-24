"""HID++ 2.0 transport for Logitech devices.

Talks to the vendor-specific HID collection (usage page 0xFF00) of a
LIGHTSPEED receiver or a wired mouse, using HID++ "long" reports (20 bytes).
"""
from __future__ import annotations
import re

import threading
import time

LOGITECH_VID = 0x046D

REPORT_SHORT = 0x10
REPORT_LONG = 0x11
LONG_LEN = 20

# Known PIDs. Anything else from Logitech with a HID++ collection is still tried.
RECEIVER_PIDS = {
    0xC54D: "LIGHTSPEED receiver (PRO X SUPERLIGHT 2)",
    0xC547: "LIGHTSPEED receiver (PRO X SUPERLIGHT)",
    0xC539: "LIGHTSPEED receiver",
    0xC53A: "LIGHTSPEED receiver",
    0xC53F: "LIGHTSPEED receiver",
    0xC545: "LIGHTSPEED receiver",
    0xC54C: "LIGHTSPEED receiver",
    0xC54E: "LIGHTSPEED receiver",
}
WIRED_PIDS = {
    0xC09B: "PRO X SUPERLIGHT 2 (wired)",
    0xC094: "PRO X SUPERLIGHT (wired)",
}

HIDPP20_ERRORS = {
    0: "no error", 1: "unknown", 2: "invalid argument", 3: "out of range",
    4: "hardware error", 5: "logitech internal", 6: "invalid feature index",
    7: "invalid function", 8: "busy", 9: "unsupported",
}
HIDPP10_ERRORS = {
    1: "invalid sub-id", 2: "invalid address", 3: "invalid value",
    4: "connection failed", 5: "too many devices", 6: "already exists",
    7: "busy", 8: "unknown device", 9: "resource error",
    10: "request unavailable", 11: "invalid param value", 12: "wrong PIN code",
}


class HidppError(Exception):
    def __init__(self, code: int, msg: str, v10: bool = False):
        super().__init__(msg)
        self.code = code
        self.v10 = v10


class DeviceOffline(HidppError):
    """The receiver answered, but the mouse behind it is asleep or switched off."""


class NoReply(Exception):
    pass


def _import_hid():
    try:
        import hid  # provided by the "hidapi" pip package
    except ImportError as e:  # pragma: no cover
        raise RuntimeError(
            "The 'hidapi' Python package is missing. Run: pip install hidapi"
        ) from e
    return hid


def device_key(path, pid):
    """Group the HID collections of one physical receiver/mouse together.
    Windows gives every collection its own path, e.g.
    HID#VID_046D&PID_C54D&MI_02&Col01#7&1a2b3c&0&0000#{guid}; two identical
    receivers share the PID, so the PID alone is not enough."""
    p = path.decode("utf-8", "replace") if isinstance(path, bytes) else str(path)
    p = p.lower()
    m = re.search(r"#([^#]*)#([^#]*)#", p)
    if not m:
        return (pid, p)
    hw = re.sub(r"&col[0-9a-f]+", "", m.group(1))
    inst = re.sub(r"&[0-9a-f]{4}$", "", m.group(2))
    return (pid, hw, inst)


def find_hidpp_interfaces():
    """Return candidate HID++ interfaces (one per physical receiver or wired mouse)."""
    hid = _import_hid()
    seen = {}
    for info in hid.enumerate(LOGITECH_VID, 0):
        if info.get("usage_page") not in (0xFF00, 0xFF43):
            continue
        pid = info["product_id"]
        key = device_key(info["path"], pid)
        usage = info.get("usage", 0)
        # On Windows each report has its own collection; long HID++ is usage 0x0002 on page
        # 0xFF00 and 0x0602 on page 0xFF43.
        score = 2 if usage & 0xFF == 0x02 else 1
        prev = seen.get(key)
        if prev is not None and info["path"] not in prev["paths"]:
            prev["paths"].append(info["path"])
        if pid in RECEIVER_PIDS:
            kind, name = "receiver", RECEIVER_PIDS[pid]
        elif pid in WIRED_PIDS:
            kind, name = "wired", WIRED_PIDS[pid]
        else:
            prod = (info.get("product_string") or "").lower()
            kind = "receiver" if "receiver" in prod else "wired"
            name = info.get("product_string") or f"Logitech device {pid:04X}"
        if prev is None:
            seen[key] = {
                "path": info["path"], "paths": [info["path"]], "pid": pid,
                "kind": kind, "name": name, "score": score,
                "known": pid in RECEIVER_PIDS or pid in WIRED_PIDS,
            }
        elif score > prev["score"]:
            prev["path"], prev["score"] = info["path"], score
    return sorted(seen.values(), key=lambda d: (not d["known"], d["pid"]))


class HidTransport:
    """Writes long reports to the main handle and reads from every HID++
    collection of the device. On Windows, short (0x10) and long (0x11) reports
    arrive on separate handles, so both are read by background threads."""

    def __init__(self, path: bytes, extra_paths=()):
        import queue
        hid = _import_hid()
        self.q: "queue.Queue[bytes]" = queue.Queue()
        self.devs = []
        self.closed = False
        for p in [path] + [x for x in extra_paths if x != path]:
            try:
                d = hid.device()
                d.open_path(p)
                d.set_nonblocking(0)
            except (OSError, IOError):
                if p == path:
                    raise
                continue
            self.devs.append(d)
            threading.Thread(target=self._reader, args=(d,), daemon=True).start()
        self.dev = self.devs[0]

    def _reader(self, d):
        while not self.closed:
            try:
                r = d.read(64, 200)
            except (OSError, IOError, ValueError):
                break
            if r:
                self.q.put(bytes(r))

    def write(self, data: bytes):
        self.dev.write(list(data))

    def read(self, timeout_ms: int) -> bytes:
        import queue
        try:
            return self.q.get(timeout=timeout_ms / 1000)
        except queue.Empty:
            return b""

    def drain(self):
        while not self.q.empty():
            self.q.get_nowait()

    def close(self):
        self.closed = True
        time.sleep(0.25)  # let readers leave hid.read before closing
        for d in self.devs:
            try:
                d.close()
            except Exception:
                pass


class Hidpp20:
    """HID++ 2.0 feature-request channel to one device index."""

    def __init__(self, transport, devnum: int, timeout: float = 1.0):
        self.t = transport
        self.devnum = devnum
        self.timeout = timeout
        self.lock = threading.Lock()
        self._sw_id = 0
        self._features: dict[int, int | None] = {0x0000: 0}

    # -- low level ---------------------------------------------------------
    def request(self, feat_index: int, function: int, params: bytes = b"") -> bytes:
        with self.lock:
            # a different software id each time (8-15), so a late answer isn't taken for this one
            self._sw_id = (self._sw_id + 1) & 7
            fn = ((function & 0x0F) << 4) | 8 | self._sw_id
            msg = bytes([REPORT_LONG, self.devnum, feat_index, fn]) + params
            msg = msg[:LONG_LEN].ljust(LONG_LEN, b"\x00")
            self.t.write(msg)
            deadline = time.monotonic() + self.timeout
            while True:
                left = deadline - time.monotonic()
                if left <= 0:
                    raise NoReply(f"no reply to feature {feat_index} fn {function}")
                r = self.t.read(max(1, int(left * 1000)))
                if len(r) < 4 or r[0] not in (REPORT_SHORT, REPORT_LONG):
                    continue
                if r[1] != self.devnum:
                    continue
                # HID++ 1.0 error from the receiver (device not reachable etc.)
                if r[0] == REPORT_SHORT and r[2] == 0x8F and r[3] == feat_index and len(r) > 5 and r[4] == fn:
                    code = r[5] if len(r) > 5 else 0
                    text = HIDPP10_ERRORS.get(code, f"error {code}")
                    if code in (4, 8, 9):
                        raise DeviceOffline(code, f"mouse not reachable ({text})", True)
                    raise HidppError(code, text, True)
                # HID++ 2.0 error
                if r[2] == 0xFF and r[3] == feat_index and r[4] == fn:
                    code = r[5] if len(r) > 5 else 0
                    raise HidppError(code, HIDPP20_ERRORS.get(code, f"error {code}"))
                if r[2] == feat_index and r[3] == fn:
                    return r[4:]

    # -- features ----------------------------------------------------------
    def ping(self) -> tuple[int, int]:
        """Returns HID++ protocol version (major, minor)."""
        r = self.request(0, 1, bytes([0, 0, 0x5A]))
        return r[0], r[1]

    def feature_index(self, feature_id: int) -> int | None:
        if feature_id not in self._features:
            r = self.request(0, 0, bytes([feature_id >> 8, feature_id & 0xFF]))
            self._features[feature_id] = r[0] or None
        return self._features[feature_id]

    def has(self, feature_id: int) -> bool:
        return self.feature_index(feature_id) is not None

    def call(self, feature_id: int, function: int, params: bytes = b"") -> bytes:
        idx = self.feature_index(feature_id)
        if idx is None:
            raise HidppError(9, f"feature 0x{feature_id:04X} not supported")
        return self.request(idx, function, params)

    def list_features(self) -> list[tuple[int, int, int]]:
        """[(index, feature_id, flags)] via IFeatureSet (0x0001)."""
        count = self.call(0x0001, 0)[0]
        out = []
        for i in range(1, count + 1):
            r = self.call(0x0001, 1, bytes([i]))
            out.append((i, (r[0] << 8) | r[1], r[2]))
        return out
