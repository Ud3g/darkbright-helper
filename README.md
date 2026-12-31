# darkbright-helper

Brightness hotkeys for Windows monitors. Drives the hardware backlight over DDC/CI, and when
0 % is still too bright a black overlay keeps dimming. Multi-monitor aware: hotkeys hit the
monitor your mouse is on. One executable, no network access, written in Rust.

<p align="center">
  <img src="docs/media/demo.gif"
       alt="Filmed off-screen: the monitor's backlight dims to 0 %, then the overlay keeps dimming past it">
  <br>
  <em>Filmed off-screen with the exposure locked — a screen recording cannot show
  the first half, since DDC/CI dims the backlight, not the image.</em>
</p>

## What it does

- **Hardware dimming first.** For 1–100 % the brightness goes straight to the monitor over
  DDC/CI, so the panel itself gets darker.
- **Dims below the hardware minimum.** At 0 % DDC/CI brightness a black fullscreen overlay
  with variable opacity takes over. *Caveats:* not shown over exclusive-fullscreen games or
  some Windows system UI (taskbar, Start menu).
- **Multi-monitor, cursor-aware.** A hotkey affects the monitor under the mouse pointer.
  Monitors are identified by EDID, so configuration survives replugging and port changes.
- **Stays out of the way.** A volume-style OSD while you adjust; everything else — status,
  hotkeys, Settings — in the tray menu, which also warns with entries and an icon badge
  when DDC is unavailable.
- **19 interface languages:**
  - Chinese (Simplified) — 简体中文
  - Chinese (Traditional) — 繁體中文
  - Spanish — Español
  - English
  - Portuguese (Brazilian) — Português (Brasil)
  - Russian — Русский
  - Japanese — 日本語
  - Vietnamese — Tiếng Việt
  - Turkish — Türkçe
  - Korean — 한국어
  - Indonesian — Bahasa Indonesia
  - German — Deutsch
  - French — Français
  - Italian — Italiano
  - Polish — Polski
  - Ukrainian — Українська
  - Dutch — Nederlands
  - Greek — Ελληνικά
  - Czech — Čeština

## Install

### With winget

[winget](https://learn.microsoft.com/windows/package-manager/winget/) is the Windows package
manager, preinstalled on Windows 11 and current Windows 10. In a terminal:

```powershell
winget install darkbright-helper
```

winget verifies the download against the SHA-256 in the package manifest. `winget upgrade
darkbright-helper` updates it (quit from the tray first — Windows cannot replace a running
exe); `winget uninstall darkbright-helper` removes it.

*Portable* package: no Start menu entry — winget only adds a `darkbright-helper` command.
Start it with Win+R → `darkbright-helper`, then turn on "Start with Windows" in Settings so
you never have to again.

### From GitHub Releases

Prebuilt Windows binaries are on
[GitHub Releases](https://github.com/Ud3g/darkbright-helper/releases) (releases after 0.8.0):
unzip and run `darkbright-helper.exe`; license files and third-party notices are included.

The binaries are not code-signed. Your browser warns on download, and Windows shows
**"Windows protected your PC"** the first time you run each new version — proceed with
**More info → Run anyway**. You need not take the file on trust: every release carries a
SHA-256 and a signed build-provenance attestation. How to verify them, and what to do about
Defender or Smart App Control: [Running an unsigned binary](docs/unsigned-binary.md).

### From source

The way to go if you would rather not click past a warning for an unsigned binary. Needs
Rust 1.88+ and Windows 10 or 11:

```bash
git clone https://github.com/Ud3g/darkbright-helper.git
cd darkbright-helper
cargo build --release --locked
```

The executable lands at `target/release/darkbright-helper.exe`. Tests, lints and the rest of
the development setup: [CONTRIBUTING.md](CONTRIBUTING.md).

## Quick start

1. Start the program: Win+R → `darkbright-helper` after a winget install, otherwise
   `darkbright-helper.exe` from wherever you unpacked it.
2. `Ctrl+Shift+Up` increases the brightness of the monitor under your mouse pointer.
3. `Ctrl+Shift+Down` decreases it.
4. Once brightness reaches 0 %, continuing to decrease activates the dimming overlay.
5. Click the tray icon for per-monitor status, a reminder of your hotkeys, Settings,
   "Share monitor feedback on GitHub…", the log folder, or Quit.

![Tray menu: per-monitor status, hotkeys, Settings, GitHub feedback, log folder, Quit](docs/media/tray-menu.png)

Hotkeys:

- **Primary**: `Ctrl+Shift+Up` / `Ctrl+Shift+Down` (reliable cross-keyboard default)
- **Secondary**: dedicated brightness keys (`VK_BRIGHTNESS_UP`/`VK_BRIGHTNESS_DOWN`),
  registered opportunistically. Many keyboards never pass them to Windows — most laptop
  keyboards handle them in firmware — so use the primary hotkeys if yours do nothing.
- Fully configurable, see [Configuration](#configuration)

## Scope

A deliberately narrow hobby project: adjust monitor brightness from the keyboard, on
Windows, including below the hardware minimum.

**Non-goals** — settled, not open questions:

- Colour temperature, night light, or monitor gamma control
- Per-application or scheduled brightness profiles
- Telemetry, auto-update, or any network feature

**Not planned, but not ruled out** — none is promised, has a timeline, or is worth waiting
for:

- A Linux port. The core logic in `src/core/` is kept platform-agnostic, so it is
  structurally feasible.
- Some form of contrast handling to improve text readability at very low overlay levels
- Laptop internal panels, which do not speak DDC/CI and would need a separate Windows
  backend

If you need something this tool does not do, forking is genuinely encouraged — the licence
permits it, and I would rather you have the tool you want than wait on me.

## Configuration

Every option is editable from the tray's Settings window (right-click the tray icon →
Settings). Changes apply at once, except the logging options, which take effect at the next
start.

![Settings: language, Start with Windows, brightness step, hotkeys, OSD timing, refresh, logging](docs/media/settings-window.png)

The interface follows the Windows display language unless you pin one of the
[19 languages](#what-it-does) there.

The same values can be edited by hand in `%APPDATA%\BrightnessControl\config.json`, created
on first run with every field at its default. A bad value never stops the app from
starting: it is logged and replaced with the default. Valid ranges and defaults are
tabulated in [`docs/architecture.md`](docs/architecture.md) §4.

**Start with Windows** is the one setting not in that file: the toggle writes to the
`HKCU\Run` registry key.

## Privacy

No network I/O at all: no telemetry, no update checks, no crash reporting. The tool opens no
sockets, and nothing in its dependency tree can. It touches only its own files in
`%APPDATA%\BrightnessControl\`: `config.json`, a `config.json.bak` mirror and, when enabled,
`darkbright.log`.

- **Feedback link.** "Share monitor feedback on GitHub…" opens a prefilled GitHub page in
  your browser: tool version, Windows build number, each monitor's manufacturer code and
  model name, whether its brightness could be read, and how many displays could not be
  identified. No serial numbers, paths or user name, and nothing is sent unless you submit
  the page.
- **File log.** Off by default and capped at about 2 MB. At `info` it records monitor
  manufacturer and model names; at `debug` or `trace` also serial numbers and absolute paths
  containing your Windows user name, so skim it before sharing.
- **What Windows may do.** The folder is *Roaming* AppData, which roaming profiles or folder
  redirection can sync to a network share. After a crash, Windows Error Reporting may offer
  to send a report to Microsoft, as for any program.

## Support and cadence

This is a spare-time project by one person with a full-time job and children. If you run
into trouble I will generally take a look, but there is no response-time target of any
kind: an issue may sit for a very long time, and long quiet periods do not mean the project
is abandoned. Hardware-specific DDC/CI problems that I cannot reproduce on my own monitors
may be closed without a fix.

[SUPPORT.md](SUPPORT.md) says how to report a problem so that I can investigate it — in
short, with a debug log.

If the tool works for you, that is worth knowing too: tray menu → "Share monitor feedback on
GitHub…" opens a prefilled report for the
[Hardware reports](https://github.com/Ud3g/darkbright-helper/discussions/categories/hardware-reports)
category (posting it needs a GitHub account). Reports on working setups are as welcome as
reports on broken ones.

## How this project was built

The code in this repository is LLM-generated. I directed the work — requirements,
architecture decisions, design review, and testing against real hardware — but I did not
hand-write the Rust, and I am not a Rust programmer. What that means in practice:

- **It is reviewed, not dumped.** The architecture reviews are documented in `docs/`, and
  DDC/CI behaviour is verified by hand against real monitors.
- **The translations are LLM-generated too.** I checked the German one myself; no native
  speaker has read the other seventeen. If a wording is wrong or clumsy in your language,
  please say so in
  [Discussions](https://github.com/Ud3g/darkbright-helper/discussions/categories/general).
- **My support depth is limited by this.** I can reason about the design and behaviour, but
  I may be slow to judge a subtle Rust patch. Factor that in before depending on this tool.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

The application icon (`res/icon.ico`, `res/icon.png`) is AI-generated; no copyright is
claimed over it.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
