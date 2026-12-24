# Which mice work

Logi Quit asks each mouse which HID++ 2.0 features it has, so most settings don't need a
per-model list. The parts that differ per model are the **onboard profile format** (used for
buttons, DPI stages, polling rate and lift-off) and a few model quirks.

The status below comes from [libratbag](https://github.com/libratbag/libratbag)'s device files
(MIT licensed), compared with what Logi Quit supports. Only the mice marked *tested* have been
used with Logi Quit on real hardware.

## Tested

| Mouse | USB ids | Status |
|---|---|---|
| PRO X2 SUPERSTRIKE | receiver c54d | everything: battery, dpi stages, lift-off, hits, polling rate up to 8000 hz, buttons (profile format 8) |
| PRO X Superlight 2 | receiver c54d | works (tested by the owner). Other projects report profile format 7 for it, which Logi Quit can now save to; those saves haven't been tried on a real mouse yet |

## Should work (profile formats 1-5, same as libratbag)

Battery, DPI, polling rate and every button should work. **Reading works, but saving to the
mouse hasn't been tested on any of these yet.** Logi Quit backs up the profile before every
save, and you can put it back with "restore backup".

| Mouse | USB ids | Notes |
|---|---|---|
| G502 X PLUS | 4099, c095 | read from a report: format 5, 11 buttons; active profile counted from 1 |
| G502 X Wireless | c098, 409f | active profile counted from 1 |
| G502 X (wired) | c099 | active profile counted from 1 |
| G502 Hero / Hero Wireless | c08b / 407f, c08d | active profile counted from 1 |
| G502 Proteus Spectrum | c332 | active profile counted from 1 |
| G502 Proteus Core | c07d | |
| G604 | 4085 | active profile counted from 1 |
| G Pro Wireless | 4079, c088 | |
| G Pro X Superlight (first one) | 4093, c094 | |
| G Pro (wired) | c085, c08c | |
| G303 / G303 Shroud Edition | c080 / c097 | |
| G302 | c07f | |
| G402 | c07e | |
| G403 / Hero / Wireless | c083 / c08f / 405d, c082 | |
| G603 | 406c | |
| G703 / Hero | c087, 4070 / 4086, c090 | |
| G705 | c096, 409d | |
| G900 | c081, 4053 | |
| G903 / Hero | c086, 4067 / c091, 4087 | |
| G102 / G103 / G203 | c084, c092, c09d | |
| G305 | 4074 | needs G HUB to have saved a profile to it once (libratbag notes its user profile can't be read until then) |
| MX518 (2019) | c08e | |

## Macros

A macro is a list of commands in a spare part of the mouse's memory. Logi Quit only makes them for
profile formats where another project saw them play on a real mouse:

| Format | Where it was seen | What Logi Quit writes |
|---|---|---|
| 2 | G502 HERO, by PeriHub | keys, clicks, waits; once or while held |
| 3 | G PRO Wireless and G502 LIGHTSPEED, by G-Lite | the same |
| 7 | PRO X 2 SUPERLIGHT, by reverselogitech | keys and waits, once |
| 1, 4, 5, 8 | not confirmed | nothing; macros already there are kept |

## Partly

| Mouse | Why |
|---|---|
| G602 | libratbag needs a special case for its profile layout; Logi Quit doesn't have it yet |
| MX Master / Anywhere / Vertical / Ergo, M-series | no onboard profiles: battery and DPI only, buttons need a different feature (0x1B04) that isn't added yet |
| other new mice | not in libratbag yet; needs a report |

## Not possible

| Receiver | Why |
|---|---|
| c542 "Wireless Receiver" (cheap office mice) | no HID++ channel at all |
| G-series keyboards and headsets | not mice; out of scope |
