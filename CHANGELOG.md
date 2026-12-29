# Changelog

Notable changes to darkbright-helper. Maintained from 0.8.0 onward; earlier
history lives in the git log.

## [Unreleased]

### Added

- F13–F24 can be used as hotkeys. The settings window accepts them without
  Ctrl, Alt or Win too, which suits programmable keyboards.
- The settings window also accepts F1–F11, Insert, Home, End, Page Up and Page
  Down as a hotkey without Ctrl, Alt or Win. A notice then says that other
  programs no longer receive the key.

### Fixed

- Saving settings no longer deletes keys in `config.json` that the app does not
  know: hand-written `monitors` settings, a newer version's fields after a
  downgrade, or a typo still waiting to be fixed. Monitor entries are also no
  longer filled up with `null` values.
- Settings edited by hand in `config.json` while the app runs are no longer
  lost when other settings are changed in the settings window. Before, the
  first save kept them and the next one removed them.
- "Resync brightness every" and "Resync after inactivity" can be switched on
  again in the settings window after they were saved as off. Before, ticking
  the box saved 0, which left the resync off.
- The screen no longer lags behind the OSD while a brightness key is held, which
  with a small step could go on for seconds after the release. If the monitor
  refuses the change, the OSD now shows the error for a held key too.
- "Restore defaults" now resets the opacity and display time of the running OSD
  too. Before, the OSD kept the old values until the app was restarted.
- If a monitor refuses the last step of a held brightness key, the app now
  carries on from the last value the monitor took. Before, it fell back to the
  value from before the key was pressed, so the next press could make a large
  jump or do nothing.
- If a monitor refuses the change to 0 %, the dimming overlay no longer stays on
  a screen whose backlight is still on. This also ends the dimming that a held
  key gave by accident on a monitor that refuses every change.
- On a monitor whose brightness range is not 0-100, changes are no longer sent
  on the wrong scale after its brightness could not be read once, for example
  while it was in standby. Before, they were wrong until the next successful
  read: on a 0-255 monitor, 80 % set 31 %.
- If Windows refuses a hotkey combination because another program owns it, the
  settings window now always reports it and goes back to a combination that
  works. Before, a refusal that arrived while another hotkey change was under
  way could be lost: the refused combination was saved without an error, and
  the app would not start the next time.
- The notice that brightness keys cannot be intercepted now appears only when
  interception is switched on. Before, it came back after every hotkey change
  and replaced the notice for a key bound on its own.
- An internal error in the settings window now closes only that window.
  Hotkeys, OSD and dimming keep working, and Settings can be opened again
  from the tray. Before, such an error ended the whole app.
- If the OSD window cannot be created at startup, a message box now says so.
  Before, the app ended without a word.
- If the log file is deleted or moved while the app runs, the next log line
  starts a new `darkbright.log`. Before, the app wrote on into the removed
  file, and no new log file appeared until a restart.

## [0.14.0] — 2026-12-04

### Added

- Four more interface languages: Japanese, Korean, Simplified and Traditional
  Chinese (LLM-translated).

### Changed

- The executable is a third of its former size, 1.0 MB instead of 3.0 MB,
  with no noticeable slowdown.

### Fixed

- "Open config file" and "Open log folder" in the settings window open on
  the first click.
- The keyboard focus rectangle on those two links sits on the link that
  Enter opens.
- At 150 % display scaling, section headers and the hotkey status line in
  the settings window are no longer cut off at the bottom.

## [0.13.0] — 2026-10-17

### Added

- Tray menu entry "Share monitor feedback on GitHub…": opens a prefilled
  hardware report on GitHub; posting it needs a GitHub account. The app itself
  sends nothing.

### Changed

- A left click on the tray icon opens the menu. This also makes Enter work on
  Windows 11.

### Fixed

- The tray icon survives an Explorer restart. It used to vanish for good,
  taking the menu with it.
- Quit removes the tray icon immediately.
- `taskkill` without `/f` ends the app cleanly, like Quit.
- The tray menu closes on a click outside it.
- The tray menu opens above the icon and follows Windows' left-/right-handed
  menu setting.
- Opened from the keyboard, the tray menu appears at the icon instead of at the
  mouse pointer; Escape returns focus to the notification area.

## [0.12.0] — 2026-09-22

### Added

- Six more interface languages: Italian, Dutch, Polish, Czech, Greek and
  Ukrainian. LLM-translated and -reviewed, not read by native speakers;
  corrections are welcome in GitHub Discussions.

### Fixed

- Starts without the Microsoft Visual C++ Redistributable: the C runtime is
  now linked statically. Up to 0.11.0 the program failed to start with
  `VCRUNTIME140.dll` missing. The executable grows by about 100 KiB.

## [0.11.0] — 2026-09-11

### Added

- The interface is available in German, and it follows the Windows display
  language: on a German Windows the tray menu, its tooltip, the settings window
  and the on-screen display come up in German with no configuration. A new
  Language picker at the top of the settings window pins one language instead
  and switches everything at once, without a restart; `config.json` keeps the
  choice in a new `language` field (`"system"` or a language tag). The settings
  window sizes itself to the text of the chosen language, so no caption is cut
  off.
- The interface is available in French, Spanish, Brazilian Portuguese,
  Russian, Indonesian, Turkish and Vietnamese. These translations were produced
  and reviewed with LLMs, not by native speakers; corrections are welcome in
  GitHub Discussions.

### Changed

- The tray menu, its tooltip and the app's message boxes now call the program
  `darkbright-helper`, the name it is downloaded and installed under. They were
  the last places still showing "Brightness Control"; the settings window,
  the autostart entry and the single-instance guard already used the real name.
  The configuration directory `%APPDATA%\BrightnessControl` is deliberately
  unchanged, since renaming it would orphan every existing config file.
- The settings window shows the app's icon in its title bar, on its taskbar
  button and in Alt+Tab, where it used to show Windows' generic window icon.
  The icon is loaded at the size the window's display scaling calls for.

### Fixed

- Config repairs (an invalid value replaced by its default), recovery from
  `config.json.bak`, and a failed single-instance check are now written to
  `darkbright.log`. Before, everything logged before the file log started went
  only to the console, which release builds hide, so a log attached to a bug
  report never mentioned a broken config.
- Shift+Tab from "Restore defaults" in the settings window reaches the footer
  links again. After tabbing forward past them once, it used to skip them.
- The error dialog shown when Windows refuses to start one of the app's
  threads no longer has stray indentation and gaps in the middle of its
  sentence.
- The settings window's hotkey status line no longer truncates its fixed
  messages, such as the notice that brightness keys cannot be intercepted.
- That notice is no longer shown in red like a hotkey error. The hotkeys keep
  working when the brightness keys cannot be intercepted, so it now appears in
  the grey the window uses for its other hints.

## [0.10.0] — 2026-09-05

### Added

- The tray menu's "Settings" item now opens a settings window instead of
  `config.json` in a text editor. It exposes every option the file has —
  hotkeys, brightness step, OSD timeout and opacity, the refresh intervals and
  the file log — and applies each change as you make it, where before every
  edit meant saving the file and restarting the app. Hotkeys are set by
  pressing the combination rather than typing its name, and are rebound live;
  the brightness keys stop adjusting brightness while the field is waiting for
  input. The two logging options are the exception and still need a restart, as
  a label in the window says. A "Restore defaults" button resets everything at
  once, and the file itself stays one click away through the footer's "Open
  config file" link. The window follows the Windows light/dark setting like the
  tray menu, and lays itself out again when moved to a monitor with a different
  display scaling. Saves are written only for the fields a session actually changed, so
  hand-edits to the rest of the file survive a save made in the window.
- The settings window can turn on "Start with Windows", which registers the app
  under the current user's `Run` key. There had been no way to start it
  automatically short of placing a shortcut in the Startup folder by hand.
- Builds that are not a released version now say so. The tray menu's version
  row shows `Brightness Control v0.10.0+55.gc4687e5 (dev)` — the release it
  followed, the number of commits since, and the commit it was built from —
  instead of the bare release number, and the same string opens the log file so
  a bug report identifies the exact build whichever way it is written. A
  release binary is unaffected and still reads `Brightness Control v0.10.0`.
- The settings window footer now shows the version, greyed, left of the
  buttons. It had shown none before.
- The tray context menu now follows the Windows light/dark setting instead of
  always being drawn light, and picks up a changed setting the next time it is
  opened. Requires Windows 10 1903 or newer; on anything older, or if the
  theming entry points are unavailable, the menu stays light exactly as before.

### Changed

- The hotkey instructions are now stated directly in the tray context menu, as
  three non-clickable rows showing the configured keys, and the "Usage" menu
  item and the window it opened are gone. The instructions are one click
  earlier than before and follow the light/dark setting like the rest of the
  menu; what is no longer possible is leaving them on screen while trying the
  keys.
- The executable now carries an application manifest declaring version 6 of the
  common controls, so system-drawn controls use the current Windows renderer
  instead of the pre-XP one. Visible only in the app's two message boxes (the
  single-instance notice and the hotkey-registration error), whose buttons are
  drawn in the modern style; they stay light, as message boxes have no dark
  rendering to follow.

### Fixed

- If the system refused to start the app's monitor-communication thread at
  startup, the app died without saying anything — in a release build, with no
  console, it simply never appeared. It now explains what happened and suggests
  closing some applications or restarting, the same way a refused hotkey thread
  already did.
- If the system refused to start the settings window's thread, the window
  stayed unopenable for the rest of the session: the click had been recorded as
  "opening" and nothing ever cleared it. The failure is now logged and the next
  click tries again.
- The `THIRD-PARTY-NOTICES.html` shipped in release archives attributed the
  twelve `windows-*` crates to `Copyright (c) <year> <copyright holders>` — the
  unfilled SPDX placeholder — instead of Microsoft. Those crates ship their
  licence as `license-mit`, a name cargo-about's automatic discovery misses, so
  it fell back to the canonical template text. `about.toml` now points it at the
  real file. Affects 0.9.0's archive, which cannot be corrected in place.

## [0.9.0] — 2026-08-16

First public release: the repository was open-sourced under `MIT OR Apache-2.0`
on this date, and this is the first version built by the packaging workflow
described below.

### Added

- Panics are now logged (payload, source location, thread) and the log sinks
  flushed before the process dies, so a crash in a release build — where the
  console is hidden — leaves a trace in the opt-in file log.
- Releases now ship a `darkbright-helper-<version>-windows-x64.zip` on GitHub
  Releases, built by a tag-triggered workflow: the executable together with both
  licence files and a generated `THIRD-PARTY-NOTICES.html` covering every crate
  compiled into it. Build provenance is attested, so `gh attestation verify`
  ties the binary to the commit and workflow run that produced it, and the
  release notes carry the zip's SHA-256. `RELEASING.md` documents the procedure.
- Unknown config keys (typos, misplaced settings) are now warned about at
  load with their full path instead of being silently ignored.
- A display change (monitor plugged, unplugged, or resolution switched) now
  triggers an immediate refresh. Previously the new topology was picked up
  only by the periodic refresh — up to a minute later, or never if that
  refresh was disabled — during which an adjustment could land on the wrong
  monitor, because Windows may reuse a monitor handle for a different display.

### Changed

- Narrowed the library's public surface to what the binary and integration tests
  actually name (116 items, down from 259). The lib exists only so `core/` is
  host-testable and three integration tests can reach the platform layer, but
  everything `pub` in a `pub mod` counts as externally reachable — so rustc had
  been reporting no unused items anywhere in the crate. Restoring that check
  found ~15 dead items, now deleted: a retired OSD error-state method, a
  redundant tray sender and its accessors, `DdcMonitor`'s unread cache, an
  unused hotkey unregistration path, `SafeHwnd`'s borrowed variant (leaving it
  owning-by-construction), a superseded `Config::load`, and an unconstructed
  error variant. No behaviour change; net 158 lines removed.
- Upgraded the `windows` crate from 0.52 to 0.62. No intended behavior change;
  debug-log output now shows window/monitor handles as pointers instead of
  integers.
- MSRV corrected to 1.88: the code already used let chains (stable since
  1.88), so 1.87 never actually built — caught by the new MSRV CI job on its
  first run.
- Quieter, more useful logs: the periodic-refresh heartbeat (two lines per
  minute) moved from info to debug so the size-capped file log covers a longer
  window; newly detected monitors and the registered hotkey combos are now
  logged at info instead. DDC set failures are logged once (at the handling
  site) rather than twice, and DDC retry warnings now name the affected
  monitor.

### Fixed

- A hotkey thread that hung during startup — inside window creation or hotkey
  registration — froze the main loop indefinitely, because the wait for its
  result was untimed. The wait is now bounded to 5 s; on timeout the thread is
  abandoned and the start reported as failed, which shows the error box at
  startup and goes through the respawn gate on a supervised restart.
- Enabling `logging.file_enabled` and getting no log file gave no clue why. If
  the sink could not be built (unwritable `%APPDATA%`, a locked file, a full
  disk), the warning went to the log — which is exactly what had failed — and
  to a console that release builds hide, so the feature just appeared not to
  work. The tray menu now says so, and points at the log folder, which is where
  "Open Log Folder" already leads. It deliberately does not badge the tray
  icon: brightness control is unaffected.
- The tray told users to "press a brightness hotkey to retry" for a DDC worker
  that had stopped responding — advice that cannot work, since no keypress
  unsticks a thread blocked inside a DDC call. Worse, the press cleared the
  warning it could not fix, so the badge flickered off and returned ~24 s later,
  indefinitely. The two degraded states are now distinguished: a dead worker
  keeps the (correct) hotkey advice, an unresponsive one says so and suggests a
  restart only if it persists. It usually will not: any result the worker sends
  is proof it is no longer blocked, so the state now clears itself the moment
  the hardware answers — as does a stuck worker that later exits, which is now
  respawned like any other dead one.
- A monitor that identifies itself but refuses the brightness read got no state
  at all, so every hotkey press on it failed with "monitor not found" before
  reaching the OSD — nothing moved and nothing was shown. Such monitors are now
  seeded at 50% and stay adjustable, which is what the documented "unreadable
  monitors stay set-capable" behaviour always intended; the seed is corrected by
  the first successful read or write, and the tray marks it `~` until then.
- Brightness was silently wrong on any monitor whose DDC luminance range is not
  0-100. The maximum the monitor reports was read and discarded, so raw values
  were treated as percentages: a monitor reporting 500 of 1000 (50%) displayed
  as 100%, and setting "100%" on a 0-255 monitor asked for ≈39% backlight. Both
  directions are now scaled by the reported maximum, which is also logged with
  each refresh read at `debug`. Monitors reporting a maximum of 100 — the common
  case, including the maintainer's — are unaffected.
- With `intercept_brightness_keys` enabled, a failed low-level hook
  installation left the dedicated brightness keys silently dead; they now fall
  back to plain hotkey registration.
- System-resume detection never fired: `WM_POWERBROADCAST` is a sent message
  (invisible to the `GetMessageW` queue check) and message-only windows are
  excluded from broadcasts, so post-sleep resync silently fell back to the
  periodic refresh. The power window now subscribes via
  `RegisterSuspendResumeNotification` and handles the message in its window
  procedure.
- A blocked log rotation (e.g. `darkbright.log.old` transiently locked by a
  scanner) silently dropped every file-log record until rotation succeeded
  again. The file log now degrades to a temporarily oversized file as
  documented — records keep flowing, and the next over-cap write retries the
  rotation.
- An OSD failure during a brightness adjustment aborted the adjustment after
  the optimistic value was recorded but before the DDC command went out; the
  watchdog then miscounted the orphaned pending as a DDC set timeout —
  repeated OSD failures could falsely latch the degraded-DDC state on healthy
  hardware. OSD failures are now logged and skipped: the adjustment always
  reaches the hardware.

## [0.8.0] — 2026-07-24

Rollup of everything landed since 0.7.1.

### Added

- Usage window with hotkey instructions (tray → Usage).
- Single-instance guard: a second launch shows an info box and exits.
- DDC worker supervision: sequence-correlated set results, refresh
  generations, respawn with crash-loop backoff, a hang watchdog, and a
  degraded-DDC state that recovers on user activity or system resume.
- Hotkey thread supervision with restart and crash-loop backoff.
- Monitor hot-unplug pruning (absence evidence over ~90 s) — no more ghost
  rows in the tray menu after undocking.
- Config resilience: atomic writes, a `.bak` mirror with automatic recovery
  from a corrupt `config.json`, and invalid hotkey strings repairing to
  defaults instead of aborting startup.
- Tray visibility: degraded-state warnings (menu lines, tooltip, amber-badged
  icon) for lost DDC or hotkeys, plus a version line in the menu; the version
  is also logged at startup.
- Opt-in rolling file log (`logging.file_enabled`, level via
  `logging.file_level`) under `%APPDATA%\BrightnessControl\`, size-capped at
  2 × 1 MB, plus a tray "Open Log Folder" entry — release builds hide the
  console, so this is the retrievable diagnostic artifact. Structured
  key-value log fields are now rendered on console and file (`unstable-kv`).
- Load-time warnings for a config `version` mismatch (no migration yet;
  fields read as current schema) and for a non-empty `monitors` section
  (reserved, not yet implemented — entries are preserved).
- CI workflow (fmt, clippy, tests, cargo audit); MSRV pinned to 1.87.

### Changed

- Brightness orchestration extracted into a platform-agnostic, unit-tested
  core `Controller` behind OSD/overlay/DDC/locator seams.
- OSD GDI drawing moved into a render layer with RAII resource wrappers.
- Monitor serial numbers appear only in `debug`-level logs; absolute config
  paths are logged at debug only.
- A monitor whose brightness read fails during a refresh stays set-capable
  (its DDC handle is kept), instead of failing with "monitor not found"
  until the next refresh.
- An externally raised hardware brightness (physical buttons, monitor
  self-reset) now clears an active sub-zero dimming overlay on the next
  refresh, instead of leaving a black veil over a bright backlight.

### Removed

- `dirs-next`/`dirs-sys-next`/`winapi` dependency chain and unused
  `parking_lot`.
