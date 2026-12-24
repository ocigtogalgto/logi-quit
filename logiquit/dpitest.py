import os
import time
from pathlib import Path

from .device import Mouse
from .onboard import Onboard

ROOT = Path(__file__).resolve().parent.parent
LOG = ROOT / "dpitest-log.txt"
BACKUP = Path(os.environ.get("APPDATA", str(ROOT))) / "LogiQuit" / "backups"
out = []


def log(*a):
    out.append(" ".join(str(x) for x in a))
    LOG.write_text("\n".join(out) + "\n", "utf-8")


def cur_dpi(m):
    r = m.h.call(0x2202, 5, bytes([0]))
    return (r[1] << 8) | r[2], r.hex()[:24]


def main():
    log("dpi test", time.strftime("%H:%M:%S"))
    m = Mouse.open()
    h = m.h
    for name, fid, fn, p in [("hits caps", 0x1B0C, 0, b""), ("hits left", 0x1B0C, 2, b"\x00"),
                             ("hits right", 0x1B0C, 2, b"\x01"), ("dpi caps", 0x2202, 1, b"\x00"),
                             ("dpi now", 0x2202, 5, b"\x00")]:
        try:
            log(name, h.call(fid, fn, p).hex())
        except Exception as e:
            log(name, "ERROR", e)
    ob = Onboard(h)
    log("mode", m.get_mode(), "format", ob.profile_format)
    sec = ob.active_sector()
    orig = ob.read_sector(sec)
    log("active", hex(sec), "header", orig[:4].hex(), "stages", ob.read_stages(sec))
    try:
        ob.set_stages([400, 800, 1600, 3200, 6400], backup_dir=BACKUP, log=log)
        time.sleep(0.5)
        log("stages written, dpi now", cur_dpi(m))
        for pos in (1, 2, 3):
            for v in range(5):
                def mut(b, pos=pos, v=v):
                    b[pos] = v
                ob.patch_profile(mut)
                time.sleep(0.4)
                log(f"byte{pos}={v} -> dpi", cur_dpi(m)[0])
            ob.patch_profile(lambda b, pos=pos: b.__setitem__(pos, orig[pos]))
    finally:
        ok = ob.read_sector(sec) == orig
        if not ok:
            ob._write_verified(sec, orig)
            ok = True
        ob.reload(sec)
        log("restored original profile:", ok, "dpi now", cur_dpi(m)[0])
        m.close()


if __name__ == "__main__":
    try:
        main()
    except Exception as e:
        log("ERROR", type(e).__name__, e)
