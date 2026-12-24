"""Onboard-profile tests against a simulated mouse loaded with a real
PRO X2 SUPERSTRIKE memory dump (tests/superstrike_sectors.json)."""
import collections
import json
import tempfile
import unittest
from pathlib import Path

from logiquit.hidpp import Hidpp20, HidppError
from logiquit.onboard import (Onboard, crc_ok, decode, describe, encode, keys_text,
                              parse_keys)

DUMP = json.loads((Path(__file__).parent / "superstrike_sectors.json").read_text())
INFO = bytes.fromhex("0108010501051000ff0a040000000000")
FEATURES = [0x0000, 0x8100]


class FakeMemoryMouse:
    def __init__(self, corrupt_writes=0):
        self.mem = {int(k, 16): bytearray.fromhex(v) for k, v in DUMP.items()}
        self.out = collections.deque()
        self.active = 1
        self.mode = 1
        self.pending = None
        self.corrupt_writes = corrupt_writes
        self.writes = 0
        self.die_after = None   # stop answering after this many pieces of a write...
        self.deaf = 10 ** 9     # ...for this many requests

    def _reply(self, r, payload=b""):
        self.out.append(bytes([0x11, r[1], r[2], r[3]]) + bytes(payload).ljust(16, b"\0"))

    def _err(self, r, code):
        self.out.append(bytes([0x11, r[1], 0xFF, r[2], r[3], code]).ljust(20, b"\0"))

    def write(self, data):
        r = bytes(data)
        idx, fn, p = r[2], r[3] >> 4, r[4:]
        if self.die_after == 0 and self.deaf > 0:
            self.deaf -= 1
            return self.out.append(bytes([0x10, r[1], 0x8F, r[2], r[3], 9, 0]))
        if fn == 7 and self.die_after:
            self.die_after -= 1
        feat = FEATURES[idx] if idx < len(FEATURES) else None
        if feat == 0x0000:
            fid = (p[0] << 8) | p[1]
            return self._reply(r, [FEATURES.index(fid) if fid in FEATURES else 0, 0, 0])
        if feat != 0x8100:
            return self._err(r, 6)
        if fn == 0:
            return self._reply(r, INFO)
        if fn == 1:
            self.mode = p[0]
            return self._reply(r)
        if fn == 3:
            self.active = (p[0] << 8) | p[1]
            return self._reply(r)
        if fn == 4:
            return self._reply(r, [self.active >> 8, self.active & 0xFF])
        if fn == 5:
            sec, off = (p[0] << 8) | p[1], (p[2] << 8) | p[3]
            if sec not in self.mem or off + 16 > 255:
                return self._err(r, 2)
            return self._reply(r, self.mem[sec][off:off + 16])
        if fn == 6:
            sec, off, n = (p[0] << 8) | p[1], (p[2] << 8) | p[3], (p[4] << 8) | p[5]
            self.pending = [sec, off, n, bytearray()]
            return self._reply(r)
        if fn == 7:
            sec, off, _n, buf = self.pending
            at = off + len(buf)
            buf += p[:16]
            self.mem[sec][at:min(at + 16, 255)] = p[:min(16, 255 - at)]  # worst case: changes at once
            return self._reply(r)
        if fn == 8:
            sec, off, n, buf = self.pending
            buf = buf[:n]
            if self.writes < self.corrupt_writes:
                buf[60] ^= 0xFF
            self.writes += 1
            self.mem[sec][off:off + n] = buf
            return self._reply(r)
        return self._err(r, 7)

    def read(self, timeout_ms):
        return self.out.popleft() if self.out else b""

    def close(self):
        pass


class OnboardTests(unittest.TestCase):
    def setUp(self):
        self.fake = FakeMemoryMouse()
        self.ob = Onboard(Hidpp20(self.fake, 1))

    def test_dump_is_consistent(self):
        for k in ("0000", "0001", "0002"):
            self.assertTrue(crc_ok(bytes.fromhex(DUMP[k])), k)
        self.assertEqual((self.ob.profile_format, self.ob.button_count, self.ob.sector_size),
                         (8, 5, 255))

    def test_read_buttons(self):
        btns = self.ob.read_buttons()
        self.assertEqual([describe(b) for b in btns],
                         ["Left click", "Right click", "Middle click", "Keys: q", "Keys: v"])
        rom = self.ob.read_buttons(2)
        self.assertEqual(rom[3], {"type": "mouse", "button": "back"})
        self.assertEqual(rom[4], {"type": "mouse", "button": "forward"})

    def test_flash_buttons(self):
        with tempfile.TemporaryDirectory() as d:
            sec = self.ob.set_buttons({3: {"type": "keys", "keys": "ctrl+shift+m"},
                                       4: {"type": "media", "key": "play_pause"}}, Path(d))
            self.assertEqual(len(list(Path(d).iterdir())), 1)
        self.assertEqual(sec, 1)
        data = bytes(self.fake.mem[1])
        self.assertTrue(crc_ok(data))
        self.assertEqual(data[60:64].hex(), "80020310")
        self.assertEqual(data[64:68].hex(), "800300cd")
        self.assertEqual(data[124:132], data[60:68])     # G-shift layer mirrored
        old = bytes.fromhex(DUMP["0001"])
        changed = [i for i in range(253) if data[i] != old[i]]
        allowed = set(range(60, 68)) | set(range(124, 132))
        self.assertTrue(changed and set(changed) <= allowed, changed)
        self.assertEqual((self.fake.mode, self.fake.active), (1, 1))
        self.assertEqual(describe(self.ob.read_buttons()[3]), "Keys: ctrl+shift+m")

    def test_set_rate_index(self):
        self.assertEqual(self.ob.rate_index(), 3)
        self.ob.set_rate_index(6)
        data = bytes(self.fake.mem[1])
        self.assertTrue(crc_ok(data))
        self.assertEqual(data[0], 6)
        old = bytes.fromhex(DUMP["0001"])
        self.assertEqual([i for i in range(253) if data[i] != old[i]], [0])
        self.assertEqual((self.fake.mode, self.fake.active), (1, 1))
        with self.assertRaises(ValueError):
            self.ob.set_rate_index(7)

    def test_save_stages_format8(self):
        self.ob.set_stages([800, 400, 1600])
        st = self.ob.read_stages()
        self.assertEqual([x["dpi"] for x in st], [800, 400, 1600, 0, 0])
        self.assertTrue(all(x["lod"] == 2 for x in st))
        self.assertTrue(crc_ok(bytes(self.fake.mem[1])))
        self.assertEqual(bytes(self.fake.mem[1])[48:68], bytes.fromhex(DUMP["0001"])[48:68])

    def test_rate_bytes(self):
        self.assertEqual(self.ob.rate_hz(6), 8000)
        self.assertEqual(self.ob.rate_byte(1000), 3)
        self.ob.profile_format = 5
        self.assertEqual(self.ob.rate_hz(1), 1000)
        self.assertEqual(self.ob.rate_byte(500), 2)

    def test_function_buttons(self):
        from logiquit.onboard import decode, encode
        rec = bytes.fromhex("90070000")
        a = decode(rec)
        self.assertEqual(a, {"type": "function", "function": "sniper (dpi shift)"})
        self.assertEqual(encode(a), rec)
        self.assertEqual(describe(decode(bytes.fromhex("90030000"))), "dpi up")

    def test_button_names(self):
        names = self.ob.button_names()
        self.assertEqual(len(names), 5)

    def test_restore_to_default(self):
        self.ob.set_buttons({3: {"type": "mouse", "button": "back"},
                             4: {"type": "mouse", "button": "forward"}})
        b = self.ob.read_buttons()
        self.assertEqual((b[3]["button"], b[4]["button"]), ("back", "forward"))

    def test_failed_write_is_rolled_back(self):
        fake = FakeMemoryMouse(corrupt_writes=3)
        ob = Onboard(Hidpp20(fake, 1))
        with self.assertRaises(HidppError) as e:
            ob.set_buttons({3: {"type": "disabled"}})
        self.assertIn("put back", str(e.exception))
        self.assertEqual(bytes(fake.mem[1]), bytes.fromhex(DUMP["0001"]))
        # one bad write is just repeated
        fake = FakeMemoryMouse(corrupt_writes=1)
        Onboard(Hidpp20(fake, 1)).set_buttons({3: {"type": "disabled"}})
        self.assertTrue(crc_ok(bytes(fake.mem[1])))

    def test_mouse_gone_in_the_middle(self):
        self.fake.die_after = 5
        with self.assertRaises(HidppError) as e:
            self.ob.set_buttons({3: {"type": "disabled"}})
        self.assertIn("couldn't be put back", str(e.exception))
        # it only slept for a moment: old settings come back
        fake = FakeMemoryMouse()
        fake.die_after, fake.deaf = 5, 3
        with self.assertRaises(HidppError) as e:
            Onboard(Hidpp20(fake, 1)).set_buttons({3: {"type": "disabled"}})
        self.assertIn("were put back", str(e.exception))
        self.assertEqual(bytes(fake.mem[1]), bytes.fromhex(DUMP["0001"]))

    def test_backup_file(self):
        with tempfile.TemporaryDirectory() as d:
            for dpi in (400, 500):
                self.ob.set_stages([dpi], backup_dir=Path(d))
            files = sorted(Path(d).iterdir())
            self.assertEqual(len(files), 2)     # also within one second
            saved = [json.loads(f.read_text()) for f in files]
            # the fields rust/src/config.rs needs to list it
            self.assertTrue(all({"model", "sector", "data", "tag", "time", "format"} <= set(x) for x in saved))
            first = next(f for f, x in zip(files, saved) if x["data"] == DUMP["0001"])
            self.ob.restore(first, Path(d))
            self.assertEqual(bytes(self.fake.mem[1]), bytes.fromhex(DUMP["0001"]))
            blocked = Path(d) / "file"
            blocked.write_text("")
            before = self.fake.writes
            with self.assertRaises(HidppError):
                self.ob.set_stages([900], backup_dir=blocked)
            self.assertEqual(self.fake.writes, before)

    def test_macro_is_kept(self):
        from logiquit.onboard import with_crc
        self.fake.mem[1][60:64] = bytes([0, 6, 0, 0])
        self.fake.mem[1][:] = with_crc(bytes(self.fake.mem[1]))
        self.assertEqual(describe(self.ob.read_buttons()[3]), "Macro (kept)")
        self.ob.set_stages([800])
        self.ob.set_buttons({4: {"type": "disabled"}})
        self.assertEqual(self.fake.mem[1][60:64], bytes([0, 6, 0, 0]))

    def test_start_and_sniper_stage(self):
        self.ob.set_stages([800, 400, 1600])
        self.fake.mem[1][3] = 1
        from logiquit.onboard import with_crc
        self.fake.mem[1][:] = with_crc(bytes(self.fake.mem[1]))
        self.ob.set_stages([1600, 0, 400])
        self.assertEqual([x["dpi"] for x in self.ob.read_stages()], [1600, 400, 0, 0, 0])
        self.assertEqual(self.fake.mem[1][2:4], bytes([0, 1]))
        self.ob.set_stages([1600])
        self.assertEqual(self.fake.mem[1][2:4], bytes([0, 0]))
        with self.assertRaises(ValueError):
            self.ob.set_stages([0, 0])

    def test_hits_in_the_profile(self):
        self.ob.set_hits(bytes([4, 4, 0, 40, 21, 20]))
        self.assertEqual(self.fake.mem[1][0x26:0x2C], bytes([4, 4, 0, 40, 21, 20]))
        self.assertTrue(crc_ok(bytes(self.fake.mem[1])))

    def test_refuses_unknown_layout(self):
        self.fake.mem[1][48:52] = b"\x12\x34\x56\x78"
        from logiquit.onboard import with_crc
        self.fake.mem[1][:] = with_crc(bytes(self.fake.mem[1]))
        before = bytes(self.fake.mem[1])
        with self.assertRaises(HidppError):
            self.ob.set_buttons({3: {"type": "disabled"}})
        self.assertEqual(bytes(self.fake.mem[1]), before)

    def test_key_parsing(self):
        self.assertEqual(parse_keys("Ctrl + Shift + M"), (0x03, 0x10))
        self.assertEqual(parse_keys("f13"), (0, 0x68))
        self.assertEqual(parse_keys("shift"), (0x02, 0))
        self.assertEqual(keys_text(0x05, 0x06), "ctrl+alt+c")
        with self.assertRaises(ValueError):
            parse_keys("ctrl+banana")
        for k in (0x59, 0x32, 0xA3):
            self.assertEqual(parse_keys(keys_text(1, k)), (1, k))
        for a in ({"type": "mouse", "button": "middle"}, {"type": "media", "key": "mute"},
                  {"type": "keys", "keys": "alt+tab"}, {"type": "disabled"}):
            self.assertEqual(decode(encode(a)), a)


if __name__ == "__main__":
    unittest.main()
