import os
import subprocess
import sys
import time
from pathlib import Path

from .device import Mouse, EXT_RATES_HZ
from .onboard import Onboard

ROOT = Path(__file__).resolve().parent.parent
LOG = ROOT / "ratetest-log.txt"
BACKUP = Path(os.environ.get("APPDATA", str(ROOT))) / "OpenLogi" / "backups"
out = []


def log(*a):
    line = " ".join(str(x) for x in a)
    out.append(line)
    print(line, flush=True)
    LOG.write_text("\n".join(out) + "\n", "utf-8")


def measure(label):
    r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                        str(ROOT / "ratemeter.ps1")], capture_output=True, text=True, timeout=120)
    log(f"[{label}] measured: {(r.stdout + r.stderr).strip()}")


def main():
    log(f"rate test {time.strftime('%H:%M:%S')}  keep moving the mouse in circles")
    m = Mouse.open()
    ob = Onboard(m.h)
    log("mode:", m.get_mode(), " active sector:", hex(ob.active_sector()))
    orig = ob.rate_index()
    log("profile rate byte:", orig, f"({EXT_RATES_HZ.get(orig)} hz if index)",
        " 0x8061 says:", m.get_report_rate())
    m.close()
    measure("start")
    plan = [2, 6, orig] if orig != 2 else [3, 6, orig]
    try:
        for idx in plan:
            m = Mouse.open()
            ob = Onboard(m.h)
            ob.set_rate_index(idx, BACKUP if idx == plan[0] else None, log)
            log(f"wrote rate byte {idx}; 0x8061 says:", m.get_report_rate())
            m.close()
            time.sleep(1)
            measure(f"byte {idx}")
    finally:
        m = Mouse.open()
        ob = Onboard(m.h)
        if ob.rate_index() != orig:
            ob.set_rate_index(orig)
            log("restored original rate byte", orig)
        m.close()
    log("done")


if __name__ == "__main__":
    try:
        main()
    except Exception as e:
        log(f"ERROR {type(e).__name__}: {e}")
        sys.exit(1)
