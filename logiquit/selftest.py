"""Hardware self-test: reads everything, changes DPI and polling rate, then puts
them back exactly as they were. Writes a report to selftest-log.txt."""
from __future__ import annotations

import platform
import sys
import time
import traceback
from pathlib import Path

LOG = Path(__file__).resolve().parent.parent / "selftest-log.txt"
lines: list[str] = []


def log(msg=""):
    print(msg)
    lines.append(str(msg))
    LOG.write_text("\n".join(lines) + "\n", "utf-8")


def step(name, fn):
    try:
        res = fn()
        log(f"PASS  {name}: {res}")
        return res
    except Exception as e:
        log(f"FAIL  {name}: {type(e).__name__}: {e}")
        return None


def main():
    log(f"Logi Quit self-test  {time.strftime('%Y-%m-%d %H:%M:%S')}")
    log(f"Python {sys.version.split()[0]} on {platform.platform()}")
    try:
        import hid
        log(f"hidapi module: {getattr(hid, '__file__', '?')}")
    except Exception as e:
        log(f"FAIL  import hidapi: {e}")
        return
    from .device import FEATURE_NAMES, Mouse
    from .hidpp import LOGITECH_VID, find_hidpp_interfaces

    log("\nAll Logitech HID interfaces:")
    for i in hid.enumerate(LOGITECH_VID, 0):
        log(f"  pid={i['product_id']:04X} up={i.get('usage_page', 0):04X} "
            f"u={i.get('usage', 0):04X} if={i.get('interface_number')} "
            f"{i.get('product_string')}")
    log("\nHID++ candidates:")
    for i in find_hidpp_interfaces():
        log(f"  {i['pid']:04X} {i['kind']} {i['name']}")

    log("")
    m = None
    for attempt in range(30):
        try:
            m = Mouse.open()
            break
        except Exception as e:
            if attempt == 0:
                log(f"Waiting for mouse: {type(e).__name__}: {e}")
            time.sleep(2)
    if not m:
        log("FAIL  could not open mouse within 60 s")
        return
    log(f"Opened device #{m.devnum:02X} ({m.link}) via {m.iface_name}")
    step("protocol", m.h.ping)
    step("name", m.name)
    step("firmware", m.firmware)
    feats = step("features", lambda: [f"0x{f:04X} {FEATURE_NAMES.get(f, '')}".strip()
                                      for _, f, _ in m.features()])
    step("battery", m.battery)
    caps = step("dpi caps", lambda: (lambda c: f"{c.min}-{c.max} step {c.step}")(m.dpi_caps()))
    mode0 = step("mode", m.get_mode)
    dpi0 = step("dpi", m.get_dpi)
    rate0 = step("rate", m.get_report_rate)
    step("rates", m.report_rates)

    log("\nWrite tests (restored afterwards):")
    if dpi0:
        test = 1600 if dpi0 != 1600 else 800
        step(f"set dpi {test}", lambda: m.apply(dpi=test))
        step("read back dpi", m.get_dpi)
        if m.h.has(0x2202):
            step("raw 0x2202 fn1 caps", lambda: m.h.call(0x2202, 1, bytes([0])).hex())
            step("raw 0x2202 fn5 params", lambda: m.h.call(0x2202, 5, bytes([0])).hex())
    if rate0:
        rates = m.report_rates()
        alt = 500 if rate0 != 500 and 500 in rates else rates[0]
        step(f"set rate {alt}", lambda: m.apply(rate=alt))
        step("mode after apply", m.get_mode)
        step("read back rate", m.get_report_rate)
        time.sleep(1)
        step("read back rate after 1 s", m.get_report_rate)
        step("raw 0x8061 fn2", lambda: m.h.call(0x8061, 2).hex())
        step("raw 0x8061 fn0", lambda: m.h.call(0x8061, 0).hex())
        log("Rate sweep:")
        for idx in range(7):
            def t(idx=idx):
                m.h.call(0x8061, 3, bytes([idx]))
                time.sleep(0.4)
                return f"wrote idx {idx} -> reads {m.h.call(0x8061, 2)[0]}"
            step(f"  idx {idx}", t)
        for fn in (1,):
            for arg in (0, 1, 2):
                step(f"  raw 0x8061 fn{fn}({arg})", lambda fn=fn, arg=arg: m.h.call(0x8061, fn, bytes([arg])).hex()[:8])
    log("\nRestoring:")
    if dpi0:
        step(f"restore dpi {dpi0}", lambda: m.set_dpi(dpi0))
    if rate0:
        step(f"restore rate {rate0}", lambda: m.set_report_rate(rate0))
    if mode0 is not None:
        step(f"restore mode {mode0}", lambda: m.set_mode(mode0))
        step("mode now", m.get_mode)
    m.close()
    log("\nDONE")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        log("CRASH\n" + traceback.format_exc())
