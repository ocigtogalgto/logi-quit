**Works on older PCs now.** If a PC has no usable OpenGL (old graphics driver, remote desktop, virtual machine),
the app used to stop with "the window couldn't be opened". It now draws without the graphics card instead, automatically.
Also fixed: the selected item in a dropdown was white text on white.

One portable file, no installer, no Python.

Open Logi works with Logitech G mice. It is not affiliated with or endorsed by Logitech.

## Download

- **OpenLogi.exe**: the app
- **Report.bat**: send a problem report if the app won't start (the app has its own "send report" button)

Windows will probably say **"Windows protected your PC"**, because the file isn't signed yet.
Click **More info**, then **Run anyway**. Close G HUB before using Open Logi.

## What's in it

- Battery, DPI stages (read from and saved to the mouse), lift-off distance, polling rate up to 8000 Hz
- Every button: mouse buttons, key combos, media keys, DPI and profile functions
- HITS on the PRO X2 SUPERSTRIKE: actuation, rapid trigger (0 = off), haptics
- Several mice and receivers at once
- A backup before every save, automatic rollback if a save gets cut off, and a "restore backup" list
- A crash message that can write a log file and tells you where it is

Tested on the PRO X2 SUPERSTRIKE and PRO X Superlight 2. Other Logitech G mice should work;
saving to them hasn't been tested yet. See the README for the list.

## Known issue

Clicking a DPI stage switches the mouse to software mode, which pauses the settings saved on
the mouse (buttons, polling rate, lift-off, HITS) until you pick "onboard memory" under "mode".
To change DPI and keep everything else, edit the stages and press "save stages to mouse".

## Checksums (SHA-256)

```
__SHA_EXE__  OpenLogi.exe
__SHA_BAT__  Report.bat
```

In PowerShell: `Get-FileHash OpenLogi.exe`
