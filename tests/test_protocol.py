"""Tests against a simulated PRO X SUPERLIGHT 2 behind a LIGHTSPEED receiver.
Run: python -m unittest discover tests
"""
import collections
import unittest

from logiquit.device import MODE_HOST, MODE_ONBOARD, Mouse, parse_dpi_list
from logiquit.hidpp import DeviceOffline, HidppError

FEATURES = [0x0000, 0x0001, 0x0003, 0x0005, 0x1004, 0x2201, 0x8061, 0x8100]


class FakeSuperlight:
    def __init__(self, devnum=1, online=True, features=None):
        self.features = features or FEATURES
        self.lod = 1
        self.devnum = devnum
        self.online = online
        self.out = collections.deque()
        self.dpi = 800
        self.rate_idx = 3
        self.mode = MODE_ONBOARD
        self.name = b"PRO X SUPERLIGHT 2"
        self.writes = []
        self.kind = 3

    def _reply(self, r, payload):
        self.out.append(bytes([0x11, r[1], r[2], r[3]]) + bytes(payload).ljust(16, b"\0"))

    def write(self, data):
        r = bytes(data)
        assert len(r) == 20 and r[0] == 0x11
        self.writes.append(r)
        # receiver noise that must be ignored
        self.out.append(bytes([0x20, 0x01, 0x02, 0, 0, 0, 0]))
        if r[1] != self.devnum or not self.online:
            self.out.append(bytes([0x10, r[1], 0x8F, r[2], r[3], 0x09, 0]))
            return
        idx, fn = r[2], r[3] >> 4
        if idx >= len(self.features):
            self.out.append(bytes([0x11, r[1], 0xFF, r[2], r[3], 6]).ljust(20, b"\0"))
            return
        feat, p = self.features[idx], r[4:]
        if feat == 0x0000:
            if fn == 0:
                fid = (p[0] << 8) | p[1]
                self._reply(r, [self.features.index(fid) if fid in self.features else 0, 0, 0])
            else:
                self._reply(r, [4, 2, p[2]])
        elif feat == 0x0001:
            if fn == 0:
                self._reply(r, [len(self.features) - 1])
            else:
                f = self.features[p[0]]
                self._reply(r, [f >> 8, f & 0xFF, 0])
        elif feat == 0x0003:
            if fn == 0:
                self._reply(r, [1])
            else:
                self._reply(r, [0, ord("M"), ord("P"), ord("M"), 0x27, 0x01, 0x00, 0x0A])
        elif feat == 0x0005:
            if fn == 0:
                self._reply(r, [len(self.name)])
            elif fn == 2:
                self._reply(r, [self.kind])
            else:
                self._reply(r, self.name[p[0]:p[0] + 16])
        elif feat == 0x1004:
            self._reply(r, [76, 4, 0, 0])
        elif feat == 0x2201:
            if fn == 1:
                # 100 .. 32000 step 50
                self._reply(r, [0, 0, 100, 0xE0, 50, 0x7D, 0x00, 0, 0])
            elif fn == 2:
                self._reply(r, [0, self.dpi >> 8, self.dpi & 0xFF, 0x03, 0x20])
            elif fn == 3:
                self.dpi = (p[1] << 8) | p[2]
                self._reply(r, p[:3])
        elif feat == 0x2202:
            if fn == 2:
                assert p[0] == 0 and p[1] == 0
                self._reply(r, [0, 0, p[2], 0, 100, 0xE0, 50, 0x7D, 0x00, 0, 0])
            elif fn == 5:
                d = self.dpi
                self._reply(r, [0, d >> 8, d & 0xFF, 3, 0x20, d >> 8, d & 0xFF, 3, 0x20, self.lod])
            elif fn == 6:
                self.dpi = (p[1] << 8) | p[2]
                self.y = (p[3] << 8) | p[4]
                self.lod_written = p[5]
                self._reply(r, p[:6])
        elif feat == 0x8061:
            if fn == 1:
                self._reply(r, [0x00, 0x7F])
            elif fn == 2:
                self._reply(r, [self.rate_idx])
            elif fn == 3:
                if self.mode != MODE_HOST:
                    self.out.append(bytes([0x11, r[1], 0xFF, r[2], r[3], 5]).ljust(20, b"\0"))
                    return
                self.rate_idx = p[0]
                self._reply(r, [])
        elif feat == 0x8100:
            if fn == 1:
                self.mode = p[0]
                self._reply(r, [])
            elif fn == 2:
                self._reply(r, [self.mode])

    def read(self, timeout_ms):
        return self.out.popleft() if self.out else b""

    def close(self):
        pass


class Tests(unittest.TestCase):
    def setUp(self):
        self.fake = FakeSuperlight()
        self.m = Mouse(self.fake, 1, "wireless", "receiver")

    def test_info(self):
        self.assertEqual(self.m.h.ping(), (4, 2))
        self.assertEqual(self.m.name(), "PRO X SUPERLIGHT 2")
        self.assertEqual(self.m.firmware(), ["firmware: MPM 27.01.B000A"])
        b = self.m.battery()
        self.assertEqual((b.percent, b.status), (76, "discharging"))
        self.assertEqual(len(self.m.features()), 7)

    def test_dpi(self):
        caps = self.m.dpi_caps()
        self.assertEqual((caps.min, caps.max, caps.step), (100, 32000, 50))
        self.assertEqual(self.m.get_dpi(), 800)
        self.assertEqual(self.m.apply(dpi=1623)["dpi"], 1600)
        self.assertEqual(self.fake.dpi, 1600)
        self.assertEqual(self.m.apply(dpi=99999)["dpi"], 32000)
        self.assertEqual(self.fake.mode, MODE_HOST)

    def test_rates(self):
        self.assertEqual(self.m.report_rates(), [125, 250, 500, 1000, 2000, 4000, 8000])
        self.assertEqual(self.m.get_report_rate(), 1000)
        with self.assertRaises(HidppError):
            self.m.set_report_rate(8000)  # refused while on onboard memory
        self.assertEqual(self.m.apply(rate=8000)["rate"], 8000)
        self.assertEqual(self.fake.rate_idx, 6)

    def test_dpi_zero(self):
        with self.assertRaises(ValueError):
            self.m.apply(dpi=0)
        self.assertEqual(self.fake.mode, MODE_ONBOARD)

    def test_only_mice(self):
        self.assertTrue(self.m.is_mouse())
        self.fake.kind = 0
        self.assertFalse(self.m.is_mouse())

    def test_late_answer_is_not_taken(self):
        self.m.get_dpi()
        old = bytes([0x11, 1, FEATURES.index(0x2201), (2 << 4) | 0x0B, 0, 0xFF, 0xFF]).ljust(20, b"\0")
        self.fake.out.append(old)
        self.assertEqual(self.m.get_dpi(), 800)

    def test_mode_switch(self):
        self.m.set_mode(MODE_HOST)
        self.assertEqual(self.m.get_mode(), MODE_HOST)
        self.m.set_mode(MODE_ONBOARD)
        self.assertEqual(self.m.get_mode(), MODE_ONBOARD)

    def test_offline(self):
        self.fake.online = False
        with self.assertRaises(DeviceOffline):
            self.m.h.ping()
        self.assertFalse(self.m.alive())

    def test_extended_dpi(self):
        feats = [f if f != 0x2201 else 0x2202 for f in FEATURES]
        fake = FakeSuperlight(features=feats)
        m = Mouse(fake, 1, "wireless", "receiver")
        caps = m.dpi_caps()
        self.assertEqual((caps.min, caps.max, caps.step), (100, 32000, 50))
        self.assertEqual(m.get_dpi(), 800)
        self.assertEqual(m.apply(dpi=2400)["dpi"], 2400)
        self.assertEqual((fake.dpi, fake.y, fake.lod_written), (2400, 2400, 1))
        self.assertEqual(m.get_dpi(), 2400)

    def test_dpi_list_discrete(self):
        caps = parse_dpi_list([400, 800, 1600, 0])
        self.assertEqual(caps.values, [400, 800, 1600])
        self.assertEqual(caps.snap(1000), 800)


if __name__ == "__main__":
    unittest.main()
