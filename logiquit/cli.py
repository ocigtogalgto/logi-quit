"""Command line: python -m logiquit <command>"""
from __future__ import annotations

import argparse
import sys
import time

from .device import FEATURE_NAMES, MODE_HOST, MODE_ONBOARD, Mouse
from .hidpp import DeviceOffline, HidppError, NoReply, find_hidpp_interfaces


def _open() -> Mouse:
    try:
        return Mouse.open()
    except DeviceOffline as e:
        sys.exit(f"Mouse asleep: {e}")
    except RuntimeError as e:
        sys.exit(str(e))


def cmd_list(_):
    ifaces = find_hidpp_interfaces()
    if not ifaces:
        print("No Logitech HID++ interfaces found.")
    for i in ifaces:
        print(f"{i['pid']:04X}  {i['kind']:8}  {i['name']}")


def cmd_info(args):
    m = _open()
    print(f"Device:      {m.name()}  ({m.link}, via {m.iface_name})")
    for fw in m.firmware():
        print(f"             {fw}")
    b = m.battery()
    if b:
        print(f"Battery:     {b.percent}%  {b.status}")
    caps = m.dpi_caps()
    print(f"DPI:         {m.get_dpi()}  (range {caps.min}-{caps.max}, step {caps.step or 'list'})")
    print(f"Polling:     {m.get_report_rate()} Hz  (supported: {', '.join(map(str, m.report_rates()))})")
    mode = m.get_mode()
    if mode is not None:
        print(f"Mode:        {'onboard memory' if mode == MODE_ONBOARD else 'software (host)'}")
    if args.features:
        print("Features:")
        for idx, fid, flags in m.features():
            print(f"  [{idx:2}] 0x{fid:04X}  {FEATURE_NAMES.get(fid, '')}"
                  f"{'  (hidden)' if flags & 0x40 else ''}")
    m.close()


def cmd_dpi(args):
    m = _open()
    if args.value is None:
        print(m.get_dpi())
    else:
        print(f"DPI set to {m.apply(dpi=args.value)['dpi']} (software mode)")
    m.close()


def cmd_rate(args):
    m = _open()
    if args.value is None:
        print(f"{m.get_report_rate()} Hz")
    else:
        print(f"Polling rate set to {m.apply(rate=args.value)['rate']} Hz (software mode)")
    m.close()


def cmd_restore(args):
    from . import config
    from .onboard import Onboard
    folder = config.config_path().parent / "backups"
    m = _open()
    ob = Onboard(m.h)
    if args.file:
        ob.restore(args.file, folder)
        print("Restored. The profile from before is in the backups folder.")
    else:
        files = sorted(folder.glob("profile-*.json"), key=lambda p: p.stat().st_mtime, reverse=True)
        print(f"Backups in {folder}, newest first:" if files else f"No backups in {folder}")
        for f in files[:20]:
            print(f"  {time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(f.stat().st_mtime))}  {f.name}")
        print("To put one back: logiquit-cli.bat restore \"<full path of the file>\"")
    m.close()


def cmd_battery(_):
    m = _open()
    b = m.battery()
    print(f"{b.percent}% {b.status}" if b else "Battery info not available")
    m.close()


def cmd_mode(args):
    m = _open()
    if args.value is None:
        print({MODE_ONBOARD: "onboard", MODE_HOST: "software"}.get(m.get_mode(), "n/a"))
    else:
        m.set_mode(MODE_ONBOARD if args.value == "onboard" else MODE_HOST)
        print(f"Mode set to {args.value}")
    m.close()


def main(argv=None):
    p = argparse.ArgumentParser(prog="logiquit",
                                description="Logi Quit: control a Logitech PRO X SUPERLIGHT 2")
    sub = p.add_subparsers(dest="cmd")
    sub.add_parser("gui", help="open the window (default)")
    sub.add_parser("list", help="list Logitech receivers/mice").set_defaults(fn=cmd_list)
    s = sub.add_parser("info", help="show device details")
    s.add_argument("--features", action="store_true", help="also list HID++ features")
    s.set_defaults(fn=cmd_info)
    s = sub.add_parser("dpi", help="get or set DPI")
    s.add_argument("value", type=int, nargs="?")
    s.set_defaults(fn=cmd_dpi)
    s = sub.add_parser("rate", help="get or set polling rate in Hz")
    s.add_argument("value", type=int, nargs="?")
    s.set_defaults(fn=cmd_rate)
    s = sub.add_parser("restore", help="list the profile backups, or put one back")
    s.add_argument("file", nargs="?")
    s.set_defaults(fn=cmd_restore)
    sub.add_parser("battery", help="show battery").set_defaults(fn=cmd_battery)
    s = sub.add_parser("mode", help="onboard memory or software mode")
    s.add_argument("value", choices=["onboard", "software"], nargs="?")
    s.set_defaults(fn=cmd_mode)
    args = p.parse_args(argv)
    if not getattr(args, "fn", None):
        from .gui import main as gui_main
        return gui_main()
    try:
        args.fn(args)
    except (HidppError, NoReply, ValueError, OSError) as e:
        sys.exit(f"Device error: {e}")


if __name__ == "__main__":
    main()
