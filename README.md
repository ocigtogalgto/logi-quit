# Open Logi

An open-source, lightweight replacement for G HUB for the **Logitech G PRO X SUPERLIGHT 2**.
It talks to the mouse directly over Logitech's HID++ 2.0 protocol, so it needs no
Logitech software or background services.

Not affiliated with or endorsed by Logitech.

## What it does

- Battery percentage and charging state
- DPI (100 to (your max dpi) in steps of 50) with 5 editable DPI stages
- Polling rate: 125, 250, 500, 1000, 2000, 4000 and 8000 Hz (whatever the mouse reports)
- Switch between the mouse's **onboard memory** and **software mode**
- Re-applies your settings automatically when the mouse wakes up or reconnects
- Works over the LIGHTSPEED receiver or the USB cable
- Command line for scripts and hotkeys

## Install (Windows)

1. Install Python 3.10+ from python.org (tick "Add python.exe to PATH").
2. Double-click `Setup.bat`.
3. Double-click `OpenLogi.bat`.

**Close G HUB first** (including its tray icon). If both run, G HUB will overwrite
Open Logi's settings.

## Command line

```
openlogi-cli list              list Logitech receivers/mice
openlogi-cli info --features   device, firmware, battery, DPI, polling, HID++ features
openlogi-cli dpi 1600          set DPI
openlogi-cli rate 2000         set polling rate (Hz)
openlogi-cli battery
openlogi-cli mode onboard      go back to the mouse's own profile
```

## Onboard memory vs software mode

The mouse stores profiles in its own memory. While that "onboard" mode is on,
software changes don't stick, so changing DPI or polling rate switches the mouse into
software mode. In software mode the mouse forgets settings when it powers off, so keep
Open Logi running (or run `openlogi-cli dpi ...` at login). Choosing **Onboard memory**
puts the mouse back on its saved profile.

## Not yet supported

- Writing onboard profiles (permanent DPI/polling saved in the mouse)
- Button remapping and macros
- Firmware updates (use Logitech's tool for these)

## How it works

`openlogi/hidpp.py` sends 20-byte HID++ long reports to the receiver's vendor
interface (usage page 0xFF00) and matches replies by feature index and software id.
`openlogi/device.py` uses these features:

| Feature | ID | Used for |
|---|---|---|
| Root | 0x0000 | ping, feature lookup |
| Device name | 0x0005 | name |
| Firmware info | 0x0003 | version |
| Unified battery | 0x1004 | battery |
| Adjustable DPI | 0x2201 | DPI |
| Extended report rate | 0x8061 | polling up to 8 kHz |
| Onboard profiles | 0x8100 | onboard/software mode |

Run the tests (simulated mouse, no hardware needed): `python -m unittest discover tests`

Licence: MIT
