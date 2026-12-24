# Logi Quit

A small, open-source settings app for Logitech G mice. It talks to the mouse directly
and saves your settings into the mouse's own memory, so nothing needs to keep running
in the background, and you don't need G HUB.

It was called Open Logi up to v0.1.2.

Logi Quit works with Logitech G mice. It is not affiliated with or endorsed by Logitech.

## Download and first run

1. Download **`LogiQuit.exe`** from the [latest release](../../releases/latest).
   It's one portable file: no installer, no Python. On 32-bit Windows 10, get **`LogiQuit_x86.exe`**
   instead (Settings > System > About shows which one you have).
2. Double-click it. Windows will probably say **"Windows protected your PC"**, because the
   file isn't signed with a paid certificate and will never be. Click **More info**, then **Run anyway**.
3. Close G HUB first, including its tray icon. If both run, G HUB overwrites your settings.

To check that your download is the real one, compare its SHA-256 checksum with the one
on the release page. In PowerShell: `Get-FileHash LogiQuit.exe`.

## What it does

- Battery percentage and charging state
- DPI: 5 stages, read from and saved to the mouse (100 up to your mouse's max DPI)
- Lift-off distance (low, medium, high) on mice that support it
- Polling rate, up to 8000 Hz on mice that support it
- Every button: mouse buttons, key combos, media keys, DPI and profile functions
- Macros stored in the mouse, on the mice where that is confirmed to work (see below)
- HITS on the PRO X2 SUPERSTRIKE: actuation point, rapid trigger (0 = off) and click haptics
- Onboard memory or software mode
- Several mice and receivers at once, with a mouse picker
- One button that puts the mouse back to its factory settings
- Keeps nothing on your PC: your settings are in the mouse, and every mouse carries its own copy of
  its factory settings. If the mouse drops out during a save, the old settings are put back when it
  reconnects, as long as the app stays open.

## Mice

**Tested**

| Mouse | Notes |
|---|---|
| PRO X2 SUPERSTRIKE | everything above |
| PRO X Superlight 2 | lift-off distance and macros not tried yet |

**Should work.** These use the same profile formats as the tested ones, according to
[libratbag](https://github.com/libratbag/libratbag)'s device data. Reading settings
should work. Saving to the mouse hasn't been tested on them yet.
Full list: [docs/devices.md](docs/devices.md).

G502 X / X PLUS / X Wireless, G502 Hero, G502 Proteus, G604, G Pro Wireless,
PRO X Superlight (first one), G Pro, G303, G302, G402, G403, G603, G703, G705, G900,
G903, G102 / G103 / G203, G305, MX518 (2019).

**Not possible:** mice on the basic "Wireless Receiver" (USB id c542), such as cheap
office mice. That receiver has no settings channel at all.

## Macros

Pick **macro...** for a button, then press **add steps**: tap, press or release a key, click, wait.
The mouse plays the macro itself, so it also works on another PC. Logi Quit only writes to an empty
place in the mouse's memory (or one holding a macro no button uses any more), never over a profile
or a macro in use. One macro can be up to 253 bytes, about 28 key taps.

Logi Quit hasn't tried this on a real mouse itself yet. It uses what other open-source projects
measured on real mice:

| Mice | Macros |
|---|---|
| G502 HERO, G502 LIGHTSPEED, G PRO Wireless and others with memory format 2 or 3 | keys, clicks and waits, played once or while the button is held ([PeriHub](https://github.com/hex-dump/perihub), [G-Lite](https://github.com/csmarvz/g-lite)) |
| PRO X Superlight 2 (format 7) | keys and waits, played once ([reverselogitech](https://github.com/jonanthann/reverselogitech)) |
| PRO X2 SUPERSTRIKE (format 8) and all others | can't be made yet, because it isn't confirmed that they play them |

A macro that G HUB put on the mouse is kept, on every mouse. It no longer stops other settings
from being saved.

## Older PCs

Logi Quit needs Windows 10 or 11. There is a separate file for 32-bit Windows 10, which hasn't been
tried on a 32-bit PC yet; Windows 11 is always 64-bit. It normally draws with OpenGL; if that isn't available it
switches to drawing without the graphics card by itself. To force that (it also uses less memory),
start it with `LogiQuit.exe --software`.

## Known issue

Clicking a DPI stage that is saved on the mouse just switches to that stage. Typing a DPI that
isn't saved and clicking it, or a mouse that doesn't allow the switch, still puts the mouse in
**software mode**. In software mode the settings saved on the mouse (buttons, polling rate,
lift-off, HITS) pause until you pick **onboard memory** again under "mode". To change DPI and
keep everything else, edit the stages and press **save stages to mouse**.

## Report a problem or ask for your mouse

- In the app: **send report** at the bottom. You describe the issue, check it, choose
  whether to include your mouse's read-only device data, and send it. No account needed.
- If the app won't start: run **`Report.bat`** from the release page. Same steps.
- Or open a [GitHub issue](../../issues).

Reports go to the developer's Discord channel. Don't include passwords or personal details.

If the app crashes, it offers to write a log file and shows exactly where it saved it.
You can attach that log to a report.

## Files

The app doesn't use AppData, the registry or any other place on your PC. The only files it can make
are next to the `.exe` (or in the temp folder if Windows blocks that): a crash log if you say yes to
one, and a report that couldn't be sent.
Older versions (Open Logi) kept backups in `%APPDATA%\OpenLogi\`; you can delete that folder.

## Build it yourself

Windows, with Rust and Visual Studio's C++ tools installed:

```
cd rust
cargo build --release
```

The release `.exe` is built by GitHub Actions from the version tag
(`.github/workflows/release.yml`).

To try the window without a mouse, on Linux: `cargo run --features fake` shows two simulated mice.

The `logiquit/` folder holds the original Python version, kept for development and
hardware tests. Run its tests with `python -m unittest discover tests`.

## How it works

Logi Quit sends HID++ 2.0 messages to the receiver's vendor interface. It uses these features:

| Feature | ID | Used for |
|---|---|---|
| Device name, firmware | 0x0005, 0x0003 | name, version, model id |
| Battery | 0x1004, 0x1000 | battery |
| Adjustable DPI | 0x2201, 0x2202 | DPI, lift-off distance |
| Report rate | 0x8060, 0x8061 | polling rate |
| Onboard profiles | 0x8100 | buttons, macros, DPI stages, polling rate, HITS, mode |
| Analog buttons (HITS) | 0x1B0C | actuation, rapid trigger, haptics |

Saving reads the profile, checks its checksum, backs it up, writes it, reads it back,
and puts the old one back if anything doesn't match.

Licence: MIT
