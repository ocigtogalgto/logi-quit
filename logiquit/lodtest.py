"""Does lift-off distance really work? Saves low/medium/high, checks what the mouse
stores and what it uses, then asks you to try it by hand. Puts your setting back."""
import os
import time
from pathlib import Path

from .device import LOD_NAMES, Mouse
from .onboard import Onboard

ROOT = Path(__file__).resolve().parent.parent
LOG = ROOT / "lodtest-log.txt"
BACKUP = Path(os.environ.get("APPDATA", str(ROOT))) / "LogiQuit" / "backups"
out = []


def log(*a, show=False):
    line = " ".join(str(x) for x in a)
    out.append(line)
    LOG.write_text("\n".join(out) + "\n", "utf-8")
    if show:
        print(line)


def live(m):
    r = m.h.call(0x2202, 5, bytes([0]))
    return r[9], r.hex()[:20]


def stored(ob, sec):
    return [x["lod"] for x in ob.read_stages(sec)]


def save(ob, lod):
    def mut(b):
        for i in range(5):
            b[4 + 5 * i + 4] = lod
    ob.patch_profile(mut, BACKUP, tag="lodtest")


def ask(q):
    try:
        return input(q).strip()
    except EOFError:
        return "(no answer)"


def test(m):
    log("mouse", m.name(), "mode", m.get_mode(), show=True)
    if not m.lod_supported():
        log("this mouse has no adjustable lift-off distance", show=True)
        return
    ob = Onboard(m.h)
    log("format", ob.profile_format)
    if ob.profile_format < 6:
        log("lift-off is not stored in this mouse's profile, test not possible", show=True)
        return
    sec = ob.active_sector()
    orig = ob.read_sector(sec)
    log("sector", hex(sec), "stored", stored(ob, sec), "live", live(m))
    try:
        for lod in (1, 2, 3):
            save(ob, lod)
            t0 = time.time()
            seen = []
            for wait in (0.05, 0.3, 1.0, 2.5):
                time.sleep(max(0, t0 + wait - time.time()))
                seen.append(live(m)[0])
            log(f"saved {LOD_NAMES[lod]} ({lod}): stored {stored(ob, sec)}, in use {seen}, raw {live(m)[1]}", show=True)
        print("\nNow by hand. You need a stack of thin paper (post-its or printer paper).")
        print("Put the same number of sheets under the front and the back of the mouse,")
        print("NOT under the sensor in the middle. Wiggle the mouse and add sheets")
        print("until the cursor stops moving.\n")
        for lod in (1, 3):
            save(ob, lod)
            log(f"by hand, {LOD_NAMES[lod]}: sheets =",
                ask(f"set to {LOD_NAMES[lod].upper()}. How many sheets until the cursor stops? "))
    finally:
        ok = ob.read_sector(sec) == orig
        if not ok:
            ob._write_verified(sec, orig)
            ok = True
        ob.reload(sec)
        time.sleep(0.3)
        log("your setting is back:", ok, "stored", stored(ob, sec), "live", live(m), show=True)


def main():
    log("lift-off test", time.strftime("%Y-%m-%d %H:%M:%S"), show=True)
    mice = Mouse.open_all()
    try:
        for m in mice:
            test(m)
    finally:
        for m in mice:
            m.close()
    print("\nDone. You can close this window.")


if __name__ == "__main__":
    try:
        main()
    except BaseException as e:
        log("ERROR", type(e).__name__, e, show=True)
