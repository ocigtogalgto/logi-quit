"""Read-only snapshot of the mouse state (changes nothing). Writes probe-log.txt."""
import time
from pathlib import Path

from .device import Mouse

LOG = Path(__file__).resolve().parent.parent / "probe-log.txt"


def main():
    out = [f"probe {time.strftime('%H:%M:%S')}"]

    def rec(name, fn):
        try:
            out.append(f"{name}: {fn()}")
        except Exception as e:
            out.append(f"{name}: ERROR {type(e).__name__}: {e}")

    m = Mouse.open()
    rec("rate (Hz)", m.get_report_rate)
    rec("raw 0x8061 fn0", lambda: m.h.call(0x8061, 0).hex()[:12])
    rec("raw 0x8061 fn1", lambda: m.h.call(0x8061, 1).hex()[:12])
    rec("raw 0x8061 fn2", lambda: m.h.call(0x8061, 2).hex()[:12])
    rec("mode (1 onboard, 2 software)", m.get_mode)
    rec("raw 0x8100 fn0 info", lambda: m.h.call(0x8100, 0).hex()[:32])
    rec("raw 0x8100 fn4 active profile", lambda: m.h.call(0x8100, 4).hex()[:8])
    rec("dpi", m.get_dpi)
    rec("battery", m.battery)
    m.close()
    LOG.write_text("\n".join(out) + "\n", "utf-8")


if __name__ == "__main__":
    main()
