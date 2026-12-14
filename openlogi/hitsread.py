import time
from pathlib import Path

from .device import Mouse

LOG = Path(__file__).resolve().parent.parent / "hitsread-log.txt"


def main():
    lines = [f"hits read {time.strftime('%H:%M:%S')}"]
    try:
        for m in Mouse.open_all():
            name = m.name()
            if not m.h.has(0x1B0C):
                lines.append(f"{name}: no hits feature")
                continue
            lines.append(f"{name}: caps {m.h.call(0x1B0C, 0).hex()}")
            for b, label in ((0, "left"), (1, "right")):
                r = m.h.call(0x1B0C, 2, bytes([b]))
                lines.append(f"  {label}: raw {r[:4].hex()}  actuation {r[1] >> 2}  "
                             f"rapid {r[2] >> 2}  flag {r[2] & 3}  haptics {r[3] >> 2}")
    except Exception as e:
        lines.append(f"ERROR {type(e).__name__}: {e}")
    LOG.open("a", encoding="utf-8").write("\n".join(lines) + "\n\n")


if __name__ == "__main__":
    main()
