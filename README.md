# Open Logi

A small, open-source settings app for Logitech G mice. It talks to the mouse directly
and saves your settings into the mouse's own memory, so nothing needs to keep running
in the background, and you don't need G HUB.

Open Logi works with Logitech G mice. It is not affiliated with or endorsed by Logitech.

## Download and first run

1. Download **`OpenLogi.exe`** from the [latest release](../../releases/latest).
   It's one portable file: no installer, no Python.
2. Double-click it. Windows will probably say **"Windows protected your PC"**, because the
   file isn't signed with a paid certificate and will never be. Click **More info**, then **Run anyway**.
3. Close G HUB first, including its tray icon. If both run, G HUB overwrites your settings.

To check that your download is the real one, compare its SHA-256 checksum with the one
on the release page. In PowerShell: `Get-FileHash OpenLogi.exe`.

## What it does

- Battery percentage and charging state
- DPI: 5 stages, read from and saved to the mouse (100 up to your mouse's max DPI)
- Lift-off distance (low, medium, high) on mice that support it
- Polling rate, up to 8000 Hz on mice that support it
- Every button: mouse buttons, key combos, media keys, DPI and profile functions
- HITS on the PRO X2 SUPERSTRIKE: actuation point, rapid trigger (0 = off) and click haptics
- Onboard memory or software mode
- Several mice and receivers at once, with a mouse picker
- A backup of the mouse's profile before every save, and a "restore backup" list.
  A save that gets cut off is put back automatically.

## Mice

**Tested**

| Mouse | Notes |
|---|---|
| PRO X2 SUPERSTRIKE | everything above |
| PRO X Superlight 2 | |

**Should work.** These use the same profile formats as the tested ones, according to
[libratbag](https://github.com/libratbag/libratbag)'s device data. Reading settings
should work. Saving to the mouse hasn't been tested on them yet; a backup is made
first. Full list: [docs/devices.md](docs/devices.md).

G502 X / X PLUS / X Wireless, G502 Hero, G502 Proteus, G604, G Pro Wireless,
PRO X Superlight (first one), G Pro, G303, G302, G402, G403, G603, G703, G705, G900,
G903, G102 / G103 / G203, G305, MX518 (2019).

**Not possible:** mice on the basic "Wireless Receiver" (USB id c542), such as cheap
office mice. That receiver has no settings channel at all.

## Older PCs

Open Logi needs 64-bit Windows 10 or 11. It normally draws with OpenGL; if that isn't available it
switches to drawing without the graphics card by itself. To force that (it also uses less memory),
start it with `OpenLogi.exe --software`.

## Known issue

Clicking a DPI stage switches the mouse to **software mode**. In software mode the
settings saved on the mouse (buttons, polling rate, lift-off, HITS) pause until you
pick **onboard memory** again under "mode". To change DPI and keep everything else,
edit the stages and press **save stages to mouse**. This is fixed in the next version.

## Report a problem or ask for your mouse

- In the app: **send report** at the bottom. You describe the issue, check it, choose
  whether to include your mouse's read-only device data, and send it. No account needed.
- If the app won't start: run **`Report.bat`** from the release page. Same steps.
- Or open a [GitHub issue](../../issues).

Reports go to the developer's Discord channel. Don't include passwords or personal details.

If the app crashes, it offers to write a log file and shows exactly where it saved it.
You can attach that log to a report.

## Where things are kept

`%APPDATA%\OpenLogi\`:
- `backups\` holds a copy of the mouse's profile from before each save
- `logs\` holds crash logs
- `reports\` holds a copy of each report
- `settings-rs.json` holds the app's own settings

## Build it yourself

Windows, with Rust and Visual Studio's C++ tools installed:

```
cd rust
cargo build --release
```

The release `.exe` is built by GitHub Actions from the version tag
(`.github/workflows/release.yml`).

The `openlogi/` folder holds the original Python version, kept for development and
hardware tests. Run its tests with `python -m unittest discover tests`.

## How it works

Open Logi sends HID++ 2.0 messages to the receiver's vendor interface. It uses these features:

| Feature | ID | Used for |
|---|---|---|
| Device name, firmware | 0x0005, 0x0003 | name, version, model id |
| Battery | 0x1004, 0x1000 | battery |
| Adjustable DPI | 0x2201, 0x2202 | DPI, lift-off distance |
| Report rate | 0x8060, 0x8061 | polling rate |
| Onboard profiles | 0x8100 | buttons, DPI stages, polling rate, mode |
| Analog buttons (HITS) | 0x1B0C | actuation, rapid trigger, haptics |

Saving reads the profile, checks its checksum, backs it up, writes it, reads it back,
and puts the old one back if anything doesn't match.

Licence: MIT
