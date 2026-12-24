**Open Logi is now called Logi Quit.**

**Backups are gone, there is one "reset to factory settings" button instead.** It uses the copy of the factory settings
that is built into the mouse. The app no longer keeps anything on your PC, so you can delete `%APPDATA%\OpenLogi`
(that also deletes the old backups).

**New: macros stored in the mouse.** Pick "macro..." for a button. For now on mice where other projects have confirmed
it: G502 HERO, G502 LIGHTSPEED, G PRO Wireless (keys, clicks, waits, once or while held) and PRO X Superlight 2 (keys and
waits, once). Not on the PRO X2 SUPERSTRIKE yet. Not tested on a real mouse with Logi Quit yet, so please report how it goes.

**Many fixes:**

- Readable when Windows is set to light mode
- After a save that was cut off, an old profile can't replace newer settings any more, or land on another mouse
- With two mice, a save can't go to the wrong one; two mice of the same model can both be picked
- Closing the window waits until a save is finished
- A macro or an unusual key on one button no longer stops everything else from being saved
- HITS settings are stored in the mouse's profile, so they should stay after turning the mouse off
- An empty DPI box no longer makes the wrong stage the first one
- Failed saves say so, long messages aren't cut off, and unsaved changes survive the mouse going to sleep
- Reports no longer include the mouse's serial number or the profile's name
- Drawing without the graphics card uses much less CPU and fits small screens

One portable file, no installer, no Python.

Logi Quit works with Logitech G mice. It is not affiliated with or endorsed by Logitech.

## Download

- **LogiQuit.exe**: the app
- **LogiQuit_x86.exe**: the app for 32-bit Windows 10 (not tried on a 32-bit PC yet)
- **Report.bat**: send a problem report if the app won't start (the app has its own "send report" button)

Windows will probably say **"Windows protected your PC"**, because the file isn't signed.
Click **More info**, then **Run anyway**. Close G HUB before using Logi Quit.

## What's in it

- Battery, DPI stages (read from and saved to the mouse), lift-off distance, polling rate up to 8000 Hz
- Every button: mouse buttons, key combos, media keys, DPI and profile functions, macros
- HITS on the PRO X2 SUPERSTRIKE: actuation, rapid trigger (0 = off), haptics
- Several mice and receivers at once
- Reset to factory settings, and automatic rollback if a save gets cut off
- A crash message that can write a log file and tells you where it is

Earlier versions were tested on the PRO X2 SUPERSTRIKE and PRO X Superlight 2. Other Logitech G mice should work;
saving to them hasn't been tested yet. See the README for the list.

## Known issue

Clicking a DPI that isn't saved on the mouse switches it to software mode, which pauses the settings
saved on the mouse (buttons, polling rate, lift-off, HITS) until you pick "onboard memory" under "mode".
To change DPI and keep everything else, edit the stages and press "save stages to mouse".

## Checksums (SHA-256)

```
__SHA_EXE__  LogiQuit.exe
__SHA_EXE32__  LogiQuit_x86.exe
__SHA_BAT__  Report.bat
```

In PowerShell: `Get-FileHash LogiQuit.exe`
