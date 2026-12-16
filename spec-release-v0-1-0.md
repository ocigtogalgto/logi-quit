# Open Logi v0.1.0: first public release

Status: approved plan, not started · Captured at commit `795041b` · 2026-12-16

## At a glance

| | |
|---|---|
| **What ships** | `OpenLogi.exe` (Rust, portable, unsigned) and `Report.bat` |
| **Who for** | The public, via a public GitHub repo |
| **Built by** | GitHub Actions from the `v0.1.0` tag, published the moment the tag is pushed |
| **Who goes live** | The owner: makes the repo public, then pushes the tag |
| **Must be fixed first** | DPI stages not read from the mouse; unsafe interrupted saves; silent crashes |
| **Accepted risks** | Webhook link extractable from downloads (D10); no multi-profile test (D16); unsigned exe (D8); DPI clicks switch to software mode (D26, known issue) |

## Problem

Open Logi works on the owner's two mice, but it isn't ready for strangers:

- the `.exe` is built by hand, has no tag, and says v0.2.0 inside
- the README describes an older, Python-only, single-mouse version
- several bugs only hurt people who don't know the app's internals (below)
- people without a GitHub account have no way to ask for their mouse to be supported

## Goals

1. Ship v0.1.0 as one portable `OpenLogi.exe` plus a `Report.bat`, from a public repo.
2. Fix the bugs that can silently change or lose someone's mouse settings.
3. Let anyone send a report from inside the app or with the `.bat`, without a GitHub account.
4. Build and publish from the tagged code automatically, so the download matches the source.

## Non-goals

- Code signing (D8). Later, through a free open-source signing program once the repo is public.
- Testing with two or more onboard profiles (D16).
- Android, macros, RGB, tray icon, profile switching. These are later releases.
- Shipping the Python app as a download (D2). It stays in the repo for developers.

## Changes to the app (Rust `OpenLogi.exe`)

### 1. DPI stages come from the mouse (D12)

- **On connect,** read the five stages from the active onboard profile (format 8: X at offset 4 + 5·i; formats 1-5: offset 3 + 2·i) and show those.
- **Settings are kept per mouse,** keyed by the mouse's name plus model id from `0x0003`, not one global list.
- **If the profile can't be read or the layout isn't supported,** show the live DPI, grey out "save stages", and explain why. Never fall back to defaults that could then be written.

### 2. Clicking a DPI stage: deferred (D26)

Left as it is for v0.1.0. Clicking a stage still switches the mouse to software mode, which pauses its saved buttons, polling rate, lift-off and HITS until you pick "onboard memory" again in "mode". This goes in the release notes as a known issue. The plan from D4/D13 (test live change, else select-only) moves to the next version.

### 3. Safe saves and restore (D14)

- **Every profile write gets up to 3 attempts.** Any error mid-write triggers a rollback that writes the original bytes back and verifies them, retrying the rollback too.
- **If the mouse drops out completely,** the app remembers that a rollback is pending and runs it on the next connect.
- **A "restore last backup" button** lists the backups in `%APPDATA%\OpenLogi\backups` for the connected mouse and sector, and writes the chosen one through the same safe path.
- **After a failed save,** show "settings were restored" or "settings could not be restored, use restore", never just "mouse not connected".

### 4. Crashes and startup failures (D15)

- **Catch the problems:** a panic hook plus handling of the `run_native` error, for example when no OpenGL is available.
- **Show a native Windows message box** saying what went wrong, with a **"generate log"** option. It writes `%APPDATA%\OpenLogi\logs\openlogi-<date>.log` and shows that exact path in the box.
- **The log contains:** version, Windows version, the error and the HID device list (ids only).
- **The log leaves out:** user name, PC name and serial numbers.

### 5. Report flow (D9, D19, D21)

The same steps in the app's "send report" button and in `Report.bat`:

1. **Describe the issue.** A text box ("describe the issue in as much detail as you can"), with a length limit.
2. **Preview** the text, with options to edit or confirm.
3. **Include mouse data? y/n** (read-only dump, same content as today's report).
4. **Final confirm.** Shows exactly what will be sent, with a privacy line: it goes to the Open Logi developer's Discord channel, so don't include personal info.
5. **Send** the text and data as file attachments.

**If sending fails:**
- **Discord is busy (429):** retry once.
- **Still failing:** "couldn't send. your report is saved at `<path>`. you can retry later or post it at `<github issues link>`".

**`Report.bat` specifics:**
- **Built from a clean copy,** never from the friends' version.
- **No hidden switches.** The `/test` and `/testsend` options are removed.
- **Attaches the newest crash log** if one exists, after asking.

## Security considerations

| Item | Handling |
|---|---|
| Public webhook link (D10) | **Accepted risk.** A new webhook in its own channel, not the friends' one. Every message sends `allowed_mentions: {"parse": []}`, so no @everyone or @here. Length limit. Text sent as a file. Privacy line. If abused, the owner deletes the webhook and replaces the link. |
| Friends' webhook (D20) | Must never be committed. Checked with `git log -p -S webhooks` before going public. |
| Personal email in history (D18) | Commit `3661ce1` is rewritten to the no-reply address before the repo goes public. The owner turns on "Keep my email addresses private". |
| Antivirus flags on `Report.bat` (D19) | Checked on VirusTotal before release. The README explains what it does and that the in-app button is the alternative. |
| Unsigned exe (D8) | The README and release notes explain the SmartScreen "More info → Run anyway" step and give the SHA-256 checksum. |
| Report contents | Read-only device data plus the user's own text. No user name, PC name, serial numbers or file paths. |

**Implementation note:** store the new webhook as a GitHub Actions secret and insert it at build time. It still ends up in the downloads, but it stays out of the git history, and replacing it is a secret update plus a new release instead of a code change.

## Docs

- **README rewrite** (D11, D17, D25):
  - what it does
  - download and first run, including the SmartScreen step
  - a "tested" list (PRO X2 SUPERSTRIKE, PRO X Superlight 2)
  - a "should work" list, noting that reading works but saving is untested on those mice and a backup is made first
  - how to report
  - "works with Logitech G mice" wording
  - the "not affiliated with or endorsed by Logitech" line, which also goes in the app's window and the release notes
- **`docs/devices.md`:** the same saving note on the "should work" table.

## Build and release (D22, D23, D24)

- **`.github/workflows/release.yml`,** triggered by `v*` tags and by manual run (`workflow_dispatch`).
  - Steps: Windows runner, `cargo test`, `cargo build --release` with static CRT, check that the exe's version equals the tag, SHA-256, build `Report.bat` with the webhook secret, create the GitHub release with notes and both files.
  - **On a tag push, the release goes live immediately** (D23).
  - **A manual run only uploads a test build**, with no release. That's what the pre-release check uses.
  - **If any step fails, nothing is published.**
- **Caveat:** GitHub may refuse a workflow file pushed through the assistant's git access. If so, the owner adds that one file through the GitHub website.
- **Version:** `rust/Cargo.toml` → `0.1.0` (D5).

## Testing strategy

- **Unit tests** (CI, on every build):
  - reading stages for format 8 and formats 1-5
  - rollback when a fake write fails partway
  - backup and restore round trip
  - report text limits and that pings are blocked
- **On the owner's PC** (shell access to the "open logi" folder):
  - a manual-run CI build of the `.exe`
  - D3 quick check, Superstrike: rapid trigger 0 saves and shows off; stages shown match G HUB
  - Superlight 2: connects and stages read correctly
  - send one report with data and one without
- **Not tested** (D16): two or more onboard profiles; saving on any "should work" mouse.
- **Dropped with D26:** the live-DPI test and the "DPI click keeps the side buttons" check.

## Edge cases

- **The Superlight 2's profile format was never captured in a report.** If it isn't format 1-5 or 8, saving is greyed out and the app says why. Reading still works.
- **Mouse asleep at "save":** the save is refused with "wake the mouse", never half-started.
- **Two mice connected:** stages and settings are per mouse (D12). The picker switches between them.
- **Webhook replaced:** old downloads show the saved path and the GitHub link (D21).

## Decisions Log

| ID | Topic | Decision | Rationale | Source | Date |
|---|---|---|---|---|---|
| D1 | Audience | Public release | Owner wants it public | Interview | 2026-12-15 |
| D2 | Release download | Only `OpenLogi.exe`; Python stays in the repo (amended by D19: `Report.bat` also ships) | One portable file is simplest for users | Interview | 2026-12-15 |
| D3 | Quality gate | Owner tested an earlier `.exe`; after the rebuild, a quick check that rapid trigger 0 saves and shows off | Later fixes send the same bytes on the Superstrike | Interview | 2026-12-15 |
| D4 | DPI-click bug | Fix before release; test live change in onboard mode first (fallback replaced by D13) | Clicking a stage silently disabled saved buttons | Interview | 2026-12-15 |
| D5 | Version | v0.1.0 | Owner's choice: first, early release | Interview | 2026-12-15 |
| D6 | Publishing | Assistant tags, owner uploads by hand (replaced by D22-D24) | Assistant can't create GitHub releases | Interview | 2026-12-15 |
| D7 | Visibility | Repo goes public right before the release | A release on a private repo is invisible | Interview | 2026-12-15 |
| D8 | Signing | Unsigned; README and notes explain SmartScreen; SHA-256 given | No cost; signing later | Interview | 2026-12-16 |
| D9 | Public reports | No-account flow: describe, preview, edit/confirm, y/n device data, confirm, send to a new webhook | Many mouse users have no GitHub account | Interview | 2026-12-16 |
| D10 | Webhook risk | Accepted with fixes: dedicated channel, pings blocked, length limit, sent as file, privacy line, rotate if abused | No server; owner accepts spam risk | Interview | 2026-12-16 |
| D11 | Supported-mice claim | Two lists: tested and should work | Honest about what was tested | Interview | 2026-12-16 |
| D12 | DPI stage source | Read from the mouse, kept per mouse | App defaults could overwrite G HUB stages | Red Team | 2026-12-16 |
| D13 | Click fallback | If live change fails: click selects only, save button writes | Saving on every click reorders stages and wears flash | Red Team | 2026-12-16 |
| D14 | Interrupted saves | Auto retry and verified rollback, pending rollback on reconnect, restore button in the `.exe` | A cut-off save left a broken profile | Red Team | 2026-12-16 |
| D15 | Crashes | Message box with a "generate log" option that shows the exact log path | The app closed silently | Red Team | 2026-12-16 |
| D16 | Multi-profile test | Skipped (owner). Reviewer recommended testing; risk accepted | Owner's call to ship | Red Team | 2026-12-16 |
| D17 | Should-work label | Note that saving is untested on those mice and a backup is made first | Free way to set expectations given D16 | Red Team | 2026-12-16 |
| D18 | Personal email | Rewrite commit `3661ce1` to the no-reply address before public; owner enables email privacy | Address would be public forever | Red Team | 2026-12-16 |
| D19 | Report tool home | Both: in-app button and `Report.bat` (VirusTotal-checked) | `.bat` still works when the app won't start | Red Team | 2026-12-16 |
| D20 | Old tool hygiene | Friends' webhook and `/testsend` never go into public files or history | Leak and consent bypass | Red Team | 2026-12-16 |
| D21 | Send failure | Show saved path and GitHub issues link; retry once on 429 | Rotated links would leave users stuck | Red Team | 2026-12-16 |
| D22 | Build source | GitHub Actions builds the `.exe` from the tag | Download provably matches tagged code | Red Team | 2026-12-16 |
| D23 | Auto release | Publish immediately on tag (owner's choice over a draft); tests first, nothing published on failure | Owner prefers one step | Red Team | 2026-12-16 |
| D24 | Go-live trigger | Owner pushes the `v0.1.0` tag himself | With D23 the tag push is the release | Red Team | 2026-12-16 |
| D25 | Trademarks | Keep "Open Logi"; "works with Logitech G mice" wording; disclaimer in README, notes and app | Lowers trademark risk without a rename | Red Team | 2026-12-16 |
| D26 | DPI-click bug | Not fixed in v0.1.0; known-issue note in the release notes; replaces D4 and D13 for this release | Owner chose to ship sooner | Interview | 2026-12-16 |
| D27 | DPI stage source | Keep D12 (stages read from the mouse, per mouse) despite D26 | Saving default stages over G HUB ones loses data; the click bug can be undone | Interview | 2026-12-16 |

## Dependency Graph & Implementation Order

```
version bump (D5) ───────────────────────────────────────────────┐
DPI stages from mouse (D12, D27) ────────────────────────────────┤
safe saves + restore (D14) ──────────────────────────────────────┤
crash popup + log (D15) ──> report flow in app + Report.bat (D19-D21) ─┤
README + devices.md (D11, D17, D25, D8) ─────────────────────────┤
release workflow (D22, D23) ──────────────────────────────────────┤
                                                                  v
                     manual CI build ──> owner's PC checks (D3) ──> VirusTotal (D19)
                                                                  v
                  email rewrite (D18) ──> history check (D20) ──> owner: email privacy on
                                                                  v
                                owner: repo public (D7) ──> owner: push v0.1.0 tag (D24)
                                                                  v
                                       workflow publishes ──> check release page + SHA-256
```

1. Bump the version to 0.1.0.
2. ~~Live-DPI hardware test~~ dropped (D26).
3. DPI stages read from the mouse, per mouse (D12, D27). Click behaviour unchanged (D26).
4. Safe saves, rollback and the restore button (D14).
5. Crash message box and log (D15).
6. Report flow in the app, then the clean public `Report.bat` (D19-D21).
7. README and `docs/devices.md` (D11, D17, D25, D8).
8. Release workflow with manual-run test builds (D22, D23).
9. Manual CI build, owner's PC checks (D3), VirusTotal check of `Report.bat`.
10. Rewrite commit `3661ce1` (D18), then check history for webhooks and personal data (D20).
11. Owner: turn on email privacy, make the repo public (D7), push `v0.1.0` (D24).
12. Check the published release page and checksum.
