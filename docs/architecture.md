# Architecture & Technical Decisions

> **Keeping this file true.** This document is the source of truth for behaviour, which only
> works if a behaviour change and its description land in the same commit. Two rules follow
> from that, both learned from breakage:
>
> - **Supersede in place, never by addition.** When a later section describes new behaviour,
>   go back and fix every earlier passage it contradicts. A reader — human or LLM — takes the
>   first statement it finds as authoritative and has no way to know that something 800 lines
>   further down overrides it. The settings window (§14) invalidated three claims in §4 this
>   way, and they stood uncorrected until a documentation review went looking.
> - **Section numbers are a stable contract; do not renumber.** Cross-references use `§N`,
>   including from `CLAUDE.md`, from dated design and review documents that must not be
>   rewritten after the fact, and from other sections here. Add new sections at the end,
>   keep a retired section's number retired, and resolve a numbering mistake by merging or
>   retitling rather than by shifting everything after it.
>
> Passages that go stale quietly, worth a glance whenever the shape of the code changes: the
> module tree and seam list under [Platform Abstraction](#platform-abstraction), the config
> field table in §4, the constants in §12, and the manual checklists under
> [Integration Testing (Manual)](#integration-testing-manual).

## Tech Stack

### Language & Toolchain
- Rust 2024 edition
- MSRV: 1.88+ (let chains)

### Dependencies

| Purpose | Crate | Rationale |
|---------|-------|-----------|
| Windows API | `windows` | Official Microsoft crate, modern API, better ergonomics than `winapi` |
| Error handling | `thiserror` | Derive macros for custom error types, zero runtime cost |
| Serialization | `serde` + `serde_json` | De facto standard, config file handling |
| Logging | `log` + `env_logger` | Standard facade pattern, runtime-configurable |

Two mechanisms keep this set current, because they fail differently. CI's daily
`cargo audit` job answers "is anything here *known bad*"; Dependabot
(`.github/dependabot.yml`, weekly) answers "is anything here *quietly stale*",
which is this repo's actual failure mode — every drift so far was found by human
review, never by tooling. Minor and patch updates arrive as one grouped PR;
majors arrive individually so a breaking one cannot hold up the safe batch.

`windows` is deliberately excluded from that group. A minor bump rewrites FFI
signatures across `platform/windows/` and is only mergeable after the manual
hardware pass noted in `Cargo.toml`, so it stands alone rather than blocking
everything grouped with it. A bump that raises the minimum toolchain is caught
by CI's separate MSRV job, not by the update PR itself.

### Build-Time Resources

`build.rs` embeds two resources through `winres`, both Windows-only:

- **The application icon** (`res/icon.ico`), used by the shell, by the tray, and
  by the settings window's title bar, taskbar button and Alt+Tab entry.
- **An application manifest** declaring a dependency on version 6 of the common
  controls (`Microsoft.Windows.Common-Controls`, resource type `RT_MANIFEST`,
  ID 1). This is what enables visual styles for system-drawn controls.

Without that declaration Windows draws system controls with the pre-XP
renderer, and a themed control cannot follow the light/dark setting at all — a
control asked to theme itself dark would simply stay grey. The app's two
message boxes are the only surface this reaches today: their buttons are drawn
in the current Windows style rather than the grey 3D one. Message boxes have no
dark rendering to follow, so they stay light either way; the manifest changes
how they are painted, not which colours they use.

The manifest declares nothing else on purpose. DPI awareness, long path support
and the requested execution level are all things a manifest can set, and each
changes how the app *behaves* rather than how a control is *painted* — they are
separate changes with separate testing, not riders on this one.

### C Runtime

The C runtime is linked statically (`-C target-feature=+crt-static`, set for
MSVC targets in `.cargo/config.toml`), so the binary imports only DLLs that ship
with Windows. Rust's default for the MSVC target links it dynamically, and the
executable then imports `VCRUNTIME140.dll`, which comes with the Visual C++
Redistributable rather than with Windows. On a machine without it the program
does not start: the loader fails before `main`, so no log line and no message
box of the app's own can report it. Releases up to 0.11.0 were built that way.

Static linking adds about 98 KiB to the executable. The hybrid
variant — `vcruntime` static, the UCRT that Windows 10 ships left dynamic —
adds about 21 KiB, but gets there by dropping a default library from the link
and substituting another. That saving did not justify a mechanism a toolchain
change could break without any build error.

The check is `dumpbin /dependents` on a release build: the list must contain
neither `VCRUNTIME140.dll` nor any `api-ms-win-crt-*` entry.

---

## Core Architecture

### Platform Abstraction

Feature-gated compilation with shared core logic:

```
src/
├── main.rs
├── lib.rs
├── error.rs              # Centralized error types
├── core/                 # Platform-agnostic logic
│   ├── mod.rs            # Declares the core submodules; `edid` stays crate-internal
│   ├── brightness.rs     # Brightness calculations, value mapping
│   ├── config.rs         # Configuration types and loading
│   ├── controller.rs     # Controller<Osd,Ovl,Ddc,Loc,Set,Hk,Store>: message-driven orchestration behind the seams below, unit-tested with fakes; binary injects Windows impls + explicit now: Instant
│   ├── controller/tests.rs # the controller's test module (fakes for all seven seams + scenarios), split out for size
│   ├── edid.rs           # EDID → MonitorId parsing
│   ├── logfile.rs        # Size-capped rolling file log sink
│   ├── panic_hook.rs     # Logs panic payload/location/thread, flushes sinks before exit
│   ├── reconcile.rs      # Refresh generations, respawn backoff, watchdog policies
│   ├── report.rs         # Hardware report a user can post, and the GitHub link built from it
│   ├── state.rs          # Application state, messages, DDC commands
│   └── version.rs        # Build/version string shown in the tray and settings footer
└── platform/
    ├── mod.rs            # Gates the platform submodule (Windows-only today)
    └── windows/          # #[cfg(windows)]
        ├── mod.rs        # RAII handle wrappers, cursor locator, error helpers, message boxes, Windows build number, close-request routing
        ├── autostart.rs  # "Start with Windows" via HKCU\Run
        ├── config_store.rs # ConfigStore seam: atomic save with merge-on-external-edit
        ├── ddc.rs        # DDC/CI communication (monitor handles)
        ├── ddc_worker.rs # DDC worker thread (non-blocking I/O)
        ├── font.rs       # The face each language's text is drawn in, confirmed against what GDI realises
        ├── hotkey.rs     # RegisterHotKey API + optional low-level keyboard hook
        ├── osd.rs        # On-screen display window
        ├── osd_render.rs # OSD GDI rendering (RAII resource wrappers)
        ├── overlay.rs    # Dimming overlay windows (implements the OverlaySink seam)
        ├── power.rs      # Power event listener (sleep/resume)
        ├── settings/     # Settings window, on its own thread (§14)
        │   ├── mod.rs    # Directory module gate
        │   ├── apply.rs  # Puts a layout plan onto the live controls and frame
        │   ├── capture.rs # Hotkey-capture control
        │   ├── controls.rs # Text and check-state helpers that need no window state
        │   ├── dark.rs   # Dark-mode painting
        │   ├── guard.rs  # Panic containment for the thread's callbacks ("Panic policy")
        │   ├── layout.rs # Declarative CONTROLS/RANGE_SPECS tables, dialog font, DPI scaling
        │   ├── measure.rs # TextMeasure port and its GDI implementation
        │   ├── plan.rs   # Layout planner: table + measurements → rectangles; the CI layout gate
        │   ├── sink.rs   # SettingsSinkImpl, the posted messages and their payloads, the settings thread
        │   └── window.rs # Window creation, wiring, window procedure
        ├── single_instance.rs # Per-session named-mutex single-instance guard
        ├── theme.rs      # Dark-mode opt-in (tray menu, settings window); Windows build number
        └── tray.rs       # System tray icon and menu
```

The portability boundary is the set of controller seams in `core/controller.rs`
(`OsdSink`, `OverlaySink`, `DdcPort`, `MonitorLocator`, `SettingsSink`, `HotkeyPort`,
`ConfigStore`): core logic is generic over them and unit-tested against fakes;
`platform/windows/` provides the real implementations. A port to another OS implements those
seams plus its own hotkey/power/tray equivalents and binary wiring.

**Adding a seam**

The seam count went from four to seven in a single feature, so this is a path that gets
walked. A new seam is one trait and five other edits; the compiler catches every one of
them but the last, and the last is the one that rots:

In `core/controller.rs`:

1. The trait, with a doc comment saying which side of the boundary owns the work and whether
   a result comes back later as a `BrightnessMessage`.
2. A type parameter on `Controller<…>` and on its `impl` block's bounds.
3. A field on the struct and a parameter on `Controller::new`.
4. A `Fake…` in the test module, plus its line in the `TestController` alias and its argument
   in `test_controller()`. See section 8 of `docs/code-conventions.md` for what a fake in
   this codebase may and may not do — the short version is a plain struct with `Vec` fields
   and no interior mutability.

In `platform/windows/` and `main.rs`:

5. The real implementation, and the wiring that injects it.

In the docs:

6. Six places name this set, and they are one edit: the seam list in the paragraph above,
   the `controller.rs` line of the module tree, the seam enumeration under §Testing, the
   seam table in §14, the module doc comment at the top of `src/platform/mod.rs`, and the
   module map in `CLAUDE.md`. Two of them have already rotted once: the §Testing copy still
   said "four" long after the settings window shipped, and `platform/mod.rs` named only the
   original four seams. Neither is reachable from the compiler, which is why they are
   listed by name here.

Note what is deliberately absent: no rule about how many tests a seam needs, and no coverage
claim here — §Testing owns the unit-vs-manual boundary.

### Threading Model

Dedicated threads for I/O, main thread owns state and UI:

```
┌───────────────────────────────────────────────────────────────────────────┐
│                               Main Thread                                 │
│  ┌───────────────────────────────────────────────────────┐                │
│  │        Controller (owner, in core/controller.rs)      │                │
│  │    - processes messages from all threads              │                │
│  │    - owns MonitorState map                            │                │
│  │    - updates overlay/OSD (UI always responsive)       │                │
│  │    - sends DdcCommand to worker                       │                │
│  │    - checks periodic/inactivity refresh triggers      │                │
│  └───────────────────────────────────────────────────────┘                │
│             ▲                                             │               │
│      recv() │                                             │ send()        │
│             │                                             ▼               │
└─────────────┼─────────────────────────────────────────────┼───────────────┘
              │                                             │
     BrightnessMessage                                 DdcCommand
              │                                             │
   ┌──────────┴──┬─────────────┬─────────────┐              │
   │             │             │             │              │
┌───────────┐ ┌───────────┐ ┌───────────┐ ┌───────────┐ ┌───┴───────────────────────────┐
│  Hotkey   │ │  Power    │ │   Tray    │ │ Settings  │ │       DDC Worker Thread       │
│  Thread   │ │  Thread   │ │  Thread   │ │  Thread   │ │  ┌────────────────────────┐   │
│           │ │           │ │           │ │(per open) │ │  │  - owns monitor HashMap│   │
│ send()    │ │ send()    │ │ send()    │ │ send()    │ │  │  - executes DDC I/O    │   │
│  │        │ │  │        │ │  │        │ │  │        │ │  │  - sends results back  │   │
└──┼────────┘ └──┼────────┘ └──┼────────┘ └──┼────────┘ │  └────────────────────────┘   │
   │             │             │             │          └───────────────────────────────┘
   │             │             │             │                        │
   └─────────────┴─────────────┴─────────────┴────────────────────────┘
              (all send BrightnessMessage)
```

**Rationale:**
- No async runtime needed (simpler, smaller binary)
- DDC/CI operations are inherently blocking (~40-120ms per operation)
- DDC worker thread keeps main thread responsive for OSD/overlay updates
- Power thread listens for system resume events (sleep/hibernate wake)
- Tray thread handles system tray icon and context menu
- Settings thread hosts the settings window and its own `GetMessageW` loop, so a modal
  dialog blocks only itself; it is spawned per open and exits with the window (§14)
- Single owner of state eliminates data races at compile time
- MPSC channels provide natural backpressure

#### Main-Loop Cadence

The main loop blocks in `rx.recv_timeout(16ms)` and pumps the Win32 message queue on
every iteration, so it wakes ~62×/s for the life of the process. That number is chosen,
not accreted, and this is the reasoning.

**Why poll at all.** Two windows live on the main thread — the OSD and the dimming
overlay — and neither has a message loop of its own; they are serviced only by
`pump_windows_messages()`. A thread cannot block on an MPSC channel and the Win32 message
queue at the same time, so one of the two has to be polled. The channel carries a rich
enum and the queue does not, so the queue is the one that gets polled.

**The timeout is not input latency.** Any `send()` wakes `recv_timeout` immediately, so
hotkey presses, DDC results and the tray's menu-data request are served without waiting
out the interval. The first OSD paint is not delayed either: after a message is handled
the loop continues to the top and pumps before blocking again. The interval governs one
thing only — how quickly *unsolicited* window messages are noticed.

**What that leaves.** Only the OSD's auto-hide `WM_TIMER`. The overlay needs no pumping at
all: it is a layered `LWA_ALPHA` window with no `WM_PAINT` handler, composited by the DWM,
and it is click-through like the OSD, so neither receives input. (A modeless "usage" window
once lived on this thread too and would have belonged in this paragraph; it was removed in
favour of tray menu rows — see §13. The settings window added later needs no pumping either,
for the opposite reason: it runs on its own dedicated thread with its own `GetMessageW` loop,
see §14, so it never reaches this one at all.)

**The bounds are fixed by two other decisions.** Below, `osd.timeout_ms` may be configured
as low as 100 ms, and an auto-hide must not visibly overshoot it. Above, Windows treats a
top-level window whose thread has not pumped for 5 s as unresponsive and ghosts it. Any
interval from roughly 25 ms to 1 s satisfies both; 16 ms sits at the responsive end.

**Measured cost** (2026-07-26, release build, 11.9 h uptime): 0.72 s of CPU total, i.e.
**0.0017 % of one core**, or ~60 ms per hour — and that figure includes startup, EDID
parsing, window creation and every DDC refresh in the window. Sampled over 30 s of idle,
the accumulated CPU time did not advance at all: ~0.27 µs of work per wake is below the
scheduler's accounting granularity. The process does not call `timeBeginPeriod`, so it
never raises the global timer resolution and its waits stay coalescable by the OS. Not
covered by that measurement: the energy cost of denying the core deeper idle states, which
is real but small next to any GUI process on the same machine.

**An adaptive interval was considered and declined** — 16 ms while the OSD or overlay
is up, ~250 ms otherwise. It works, it is about ten lines, and it would cut idle wakes 15×.
It was not worth it: the saving is ~1.2 s of CPU per day, paid for with a predicate that
can silently rot. A window added to the main thread later would have to be remembered in
it, and forgetting is not something a test would catch — the symptom is a sluggish UI, not
a failure. The overlay would also have to be deliberately *excluded* from such a predicate,
since sub-zero dimming can be active for hours; including it out of caution would keep the
fast path running through exactly the scenario the app exists for. A fully event-driven
loop (`MsgWaitForMultipleObjects` plus a wake-post from every sender) was rejected further:
`std::sync::mpsc` exposes no waitable handle, a forgotten post would delay a message
silently, and supervision would still need a ~250 ms timer — so it lands at the same wake
rate as the adaptive variant, for a transport rewrite.

Revisit if a main-thread window ever becomes long-lived and interactive, or if battery
profiling on a mobile machine says otherwise.

#### Thread Conventions

Four rules that were each decided three different ways before being written down.

**Every thread this process starts is named.** Threads are started through
`thread::Builder::new().name("ddc" | "hotkey" | "power" | "settings" | "tray")`, never
`thread::spawn`. The panic hook (`core/panic_hook.rs`) logs the thread name, and in a release
build the log file is the only diagnostic that survives a crash — a report saying
`thread = <unnamed>` names the one thing the reader needed. The rule cannot reach threads
Windows creates to call into us, notably the console control handler: a panic there aborts
inside an `extern "system"` callback and does report `<unnamed>`.

A spawn that fails is handled where the subsystem's other failures are handled: the tray and
power threads log and carry on without that subsystem; the hotkey thread reports
`ThreadSpawn`, fatal at startup and a degraded `set_hotkeys_lost()` on a respawn; the DDC
worker reports a refused respawn as `RespawnOutcome::BackoffExceeded`, the same degraded
state a worker that died repeatedly produces, and only its *initial* spawn is fatal. Two
subsystems have extra cleanup: the settings thread must release its `OPENING` slot **and**
send `SettingsClosed`, or the window stays unopenable and the controller's `settings_open`
latches true for the rest of the run. One value owns both duties (`SlotClaim` in
`settings/sink.rs`) and performs them when it is dropped, so a failed spawn takes the same
way out as a closed window or a panicking thread.

**A failed `send` is logged at the level its message deserves.** `error!` when the message
carries user intent or state the receiver must reconcile — a brightness adjustment, a DDC
result, a menu command the user clicked; `warn!` when nobody is harmed by the loss, typically
a reply whose requester may already be gone (the tray's menu data, sent after the menu may
have closed) or a notification that only fails because the app is shutting down.
`let _ = tx.send(...)` is reserved for sends whose failure is the normal
shutdown case, and the reason then goes in a comment or doc comment at the site. A dropped
keypress that leaves no trace anywhere is the failure this rule exists to prevent.

**A poisoned mutex is recovered, not avoided.** Every shared mutex in this process guards
plain data — a command queue, a sender — that a panicking thread cannot leave half-written in
a way a second thread would misread, so the policy is
`unwrap_or_else(PoisonError::into_inner)`. Silently skipping the critical section
(`if let Ok(guard)`) hides the failure and can turn Ctrl+C into a no-op; converting poison to
an error reports a condition the caller cannot act on. If a mutex ever guards a multi-field
invariant, that one gets its own documented policy rather than changing this one.

**Worker threads are never joined.** There is no `.join()` in `src/`, deliberately: process
exit is the join. Only the DDC worker is asked to stop (`Controller::shutdown_worker`, so a
DDC transaction in flight is not cut mid-write), and the tray thread is asked to take its icon
down first (`TrayStatusHandle::shutdown`, a bounded synchronous send — "Removing the Icon
at Exit"); the hotkey, power and settings threads are simply left to die with the process, and
the tray thread too once its window is gone. A thread blocked in `GetMessageW` would make a join
a deadlock, and one hotkey spawn is already abandoned on purpose when it fails to report in
time — see `start_hotkey_thread` in `main.rs` for that case. That abandoned spawn is a live
writer, not a dead one: the hotkey thread id and command queue are shared cells (the id is
0 until a thread signals ready and reset to 0 by a scope guard when it exits — on a panic
unwinding out of the loop too — so a rebind against a missing thread ordinarily fails
cleanly), and a spawn that finishes registering after its deadline
still publishes into those same cells. The clean-failure property is therefore a strong
default, not an absolute guarantee. A thread that genuinely needs joining needs a design
discussion first.

**A hotkey command whose wake failed is rolled back only if it is still queued.** Each
entry in the command queue carries the sequence number its post assigned. When the
`PostThreadMessageW` wake fails, the port checks under the queue lock whether the tail still
carries its own number: if so the entry is removed and the post reports `Err`, and the
controller reverts. If an earlier wake still in flight had already drained the entry, the
hotkey thread owns it — it is applying the command or died trying — and the post reports
`Ok`, so the outcome is settled by the thread's ack or by `REBIND_TIMEOUT` exactly as for a
wake that succeeded. Popping blind, the earlier design, reverted the config in that drained
case while the thread applied the command: the silent config/bindings divergence the
rollback exists to prevent. The thread cannot discard a "rolled-back" command on its side
instead, because it applies commands outside the lock — only the producer can tell, under
the lock, which of the two cases it is in.

**`WM_APP` messages are allocated per receiving window class, and the one
thread-addressed message is the exception that needs a guard.** Three modules define custom
messages, and the values live in three files today:

| Constant | Value | Owning thread | Receiving class | Delivery |
|---|---|---|---|---|
| `WM_APP_SETTINGS_REFRESH` … `_LANG` | `WM_APP + 1` … `+ 6` | settings | `DarkBrightSettings` | `PostMessageW` to the window |
| `WM_APP_HOTKEY_WAKE` | `WM_APP + 10` | hotkey | none — see below | **`PostThreadMessageW` to the thread** |
| `WM_TRAY_CALLBACK` / `WM_TRAY_STATUS` | `WM_APP + 100` / `+ 101` | tray | `BrightnessControlTrayWindow` | `PostMessageW` to the window |
| `WM_TRAY_LANG` | `WM_APP + 102` | tray | `BrightnessControlTrayWindow` | `PostMessageW` to the window |
| `WM_TRAY_SHUTDOWN` | `WM_APP + 103` | tray | `BrightnessControlTrayWindow` | **`SendMessageTimeoutW`** to the window, at exit ("Removing the Icon at Exit") |

The tray window also handles one message outside the `WM_APP` range: the shell's registered
`"TaskbarCreated"` (`RegisterWindowMessageW`, so its value is assigned at runtime), see
"Surviving an Explorer Restart".

For a window-addressed message, `WM_APP + n` only has to be unique among the messages that
one *class* handles; two classes may reuse a value without interfering, which is why the
settings thread can host both `DarkBrightSettings` and `DarkBrightHotkeyCapture` without a
shared numbering scheme. The disjoint bases above are therefore convenience, not a
requirement.

A thread-addressed message is different, and `WM_APP_HOTKEY_WAKE` is the only one in the
process. The hotkey thread does host a class of its own (`DarkBrightHotkeyWindow`, a
message-only window used for `RegisterHotKey`), but the wake is deliberately not addressed to
it: it arrives with a null `hwnd`, so `DispatchMessageW` can deliver it nowhere and it is
handled in the loop body or dropped. That is what keeps it from being confused with a
window message. The `msg.hwnd.is_invalid()` test in `run_message_loop` guards the converse
case — a window message that happens to carry the same value being mistaken for a wake — and
is the reason the wake value must be unique across *every* class on that thread, not merely
within one. Introducing a second thread-addressed message means repeating that check and
re-checking every class hosted on the receiving thread.

One allocation carries a further constraint that is not obvious from the values: the six
settings messages are a contiguous, ordered range because `drain_pending_payload_messages`
reclaims their heap payloads with a `PeekMessageW` range filter over `[REFRESH, LANG]`. A
constant added outside that span would be skipped and its `Box` leaked, so a compile-time
assertion beside the constants pins the ordering and the width.

### State Management

Message-passing with single ownership:

```rust
// Messages TO main thread (from the hotkey, DDC worker, power, tray, or settings thread)
enum BrightnessMessage {
    // Brightness and cache
    Adjust { monitor_id: Option<MonitorId>, delta: i8 },       // None = monitor under cursor
    AdjustStep { direction: i8 },                              // One configured step, cursor monitor
    DdcSetResult { monitor_id, value, seq, success, error },    // DDC worker → main
    DdcRefreshResult { generation, monitors, enumerated, unidentified }, // DDC worker → main
    Refresh,
    SystemResumed,                                             // Power thread → main

    // Tray thread → main
    TrayOpenSettings,
    TrayShareMonitorFeedback,                                  // Starts a pass, then a hardware report (§13)
    TrayOpenLogFolder,
    TrayRequestQuit,
    TrayMenuOpening { reply_tx: Sender<TrayMenuData> },         // request/response

    // Settings window
    SettingChanged(SettingChange),                             // Settings thread → main
    HotkeyRebindResult { id, success, fallback_active, error }, // Hotkey thread → main (ack)
    SettingsClosed,                                            // Flush pending save, end capture
    HotkeyCaptureStarted,                                      // Suspend interception while capturing
    HotkeyCaptureEnded,                                        // Capture ended with no new binding
    OpenConfigFile,                                            // Shell side effect, like TrayOpenLogFolder

    Shutdown,
}

// Commands TO DDC worker (from main thread)
enum DdcCommand {
    SetBrightness { monitor_id: MonitorId, value: u8, seq: u64 },
    RefreshAll { generation: u64 },
    Shutdown,
}
```

---

## Key Design Decisions

### 1. Brightness Control Strategy: Hybrid

| Brightness Range | Method | Rationale |
|------------------|--------|-----------|
| 1-100% | DDC/CI (VCP 0x10) | Native, power-efficient |
| 0% | Black overlay with opacity | Full dimming when hardware minimum is insufficient |

**Crossover Threshold: 0%**
The overlay is only used at 0% brightness. For all values > 0%, DDC/CI is used exclusively. This maximizes hardware control and minimizes GPU usage. Monitors with a high minimum brightness (e.g., DDC only goes down to 20%) will remain at that minimum level when set to 1-20%.

**Mapping Algorithm: Linear**
Logical brightness (0-100%) maps linearly onto whatever luminance range the monitor exposes. While human perception is logarithmic, a linear mapping is chosen for simplicity and predictability: 50% means 50% of that range.

**The DDC scale is per-monitor and must not be assumed to be 0-100.**
VCP 0x10 is a *continuous* control: the value is 16-bit on the wire and MCCS does not require the maximum to be 100. `GetVCPFeatureAndVCPFeatureReply` returns the monitor's declared maximum alongside the current value; `DdcMonitor` converts with it in both directions via `core::brightness::percent_from_vcp` / `vcp_from_percent`. Every refresh rebuilds the `DdcMonitor`s, so the DDC worker keeps the last usable maximum each monitor declared (`core::brightness::DeclaredMaxima`, by `MonitorId`) and hands it to the rebuilt one. Percentages are therefore the only currency above the platform seam, and no raw value leaves `platform/windows/ddc.rs`.

Consequences worth knowing:
- The common 0-100 scale is assumed only until the first successful read since the DDC worker started (a respawned worker starts over), which makes the conversion a pass-through — an unreadable monitor is no worse off than before scaling existed.
- A known scale survives a refresh whose read fails and one the monitor is missing from; it is never dropped while the worker lives. A declared maximum of 0 is not a scale: it never replaces a known one, and with none known the 0-100 scale stays assumed.
- On a monitor whose range is narrower than 100 steps, distinct percentages necessarily collapse onto the same raw value. Both ends stay reachable; the resolution is the hardware's.
- The maximum in use is logged with each refresh read at `debug`, and with the warning for a failed refresh read (there it is the one writes will use), because a maximum other than 100 is the one condition that makes every brightness number in a log suspect, and it is not otherwise observable.

### 2. Monitor Identification: EDID-Based

Monitors are identified by their EDID data (Manufacturer Name, Model Name, and Serial Number) for cross-platform compatibility:

```rust
pub struct MonitorId {
    pub manufacturer: String,  // 3-character PnP ID
    pub model_name: String,
    pub serial_number: Option<String>,
}
```

**Rationale:**
- Both Windows and Linux expose identical EDID data, allowing shared parsing logic
- Config files are portable across platforms
- For identical monitors without serials, position (topology) is used as a secondary disambiguator

### 3. Hotkeys: Targeting and Hybrid Registration

**Which monitor a hotkey affects: the one under the mouse cursor.**
- `GetCursorPos()` → `MonitorFromPoint()`
- Intuitive, matches user expectations from volume controls
- No configuration required

**Primary Default:** `Ctrl+Shift+Up` / `Ctrl+Shift+Down`
- Reliable across all keyboard types
- Unlikely to conflict with common applications
- Two-modifier combo signals "system-level" action

**Secondary (Opportunistic):** Dedicated brightness keys
- `VK_BRIGHTNESS_UP` (`0xE8`) / `VK_BRIGHTNESS_DOWN` (`0xE9`)
- Attempted at startup; silently ignored if registration fails
- Provides native feel on keyboards that emit these codes

**Why not brightness keys as primary?**

| Challenge | Impact |
|-----------|--------|
| Laptop firmware interception | ACPI/EC handles keys before Windows; no event reaches us |
| Desktop keyboard support | Most lack dedicated brightness keys |
| Inconsistent HID translation | Some keyboards send Consumer Control codes Windows doesn't map to VK codes |
| `RegisterHotKey` compatibility | Uncertain support for special VK codes |

**Important Limitation:** On most laptops, brightness keys are handled by the Embedded Controller (EC) or ACPI firmware *before* they reach the Windows input system. The low-level keyboard hook (`WH_KEYBOARD_LL`) is the lowest interception point available in user-mode Windows, but it cannot capture keys that never enter the keyboard input pipeline. For these keyboards, the native Windows brightness OSD will appear regardless of hook installation, and the `intercept_brightness_keys` option will have no effect.

**Implementation:**

Primary hotkey *registration* failures (e.g. the combination is already taken by another application) are fatal. The application displays an error message box explaining the failure and suggesting solutions, then exits.

An *invalid hotkey string* in the config is **not** fatal: it is repaired to the default with an error log at load time (`Config::repair_hotkeys`, fed by the platform parser), per the "Invalid Config Handling" contract in section 4. The parse step before registration remains only as a defensive guard.

```rust
// In `apply_bindings`, used for the initial registration and every rebind.
// A primary that will not register is fatal: the app cannot do its job.
self.register_hotkey(BRIGHTNESS_UP_ID, up.modifiers, up.vk_code)
    .map_err(|e| BrightnessError::hotkey_registration(up.to_string(), e.to_string()))?;

// The dedicated brightness keys are best-effort: another app or the shell may
// already own them, or the low-level hook may be handling them instead.
fn register_secondary_brightness_hotkeys(&mut self) {
    if let Err(e) =
        self.register_hotkey(BRIGHTNESS_UP_ALT_ID, HOT_KEY_MODIFIERS(0), VK_BRIGHTNESS_UP)
    {
        log::debug!(error:% = e; "Secondary brightness up hotkey not registered");
    }
    // … the same for BRIGHTNESS_DOWN_ALT_ID / VK_BRIGHTNESS_DOWN
}
```

**Technical Details:**
- Dedicated listener thread calls `RegisterHotKey()` API
- Receives `WM_HOTKEY` messages in thread message loop
- Secondary brightness keys (`VK_BRIGHTNESS_UP`/`DOWN`) are, by default, registered through
  the same plain `RegisterHotKey` path as the primaries
  (`register_secondary_brightness_hotkeys`), so the Shell sees them first and the app only
  gets what the Shell leaves over
- Intercepting them *ahead of* the Shell instead requires the low-level keyboard hook
  (`SetWindowsHookExW(WH_KEYBOARD_LL)` — a user-mode hook, not kernel-mode), which is
  **opt-in** via `hotkeys.intercept_brightness_keys` (default: `false`). When the hook is
  requested but cannot be installed, the dedicated keys fall back to plain registration and
  the failure is reported as a notice rather than an error
- Rationale for opt-in: Some antivirus software may flag low-level keyboard hooks;
  disabled by default to avoid false positives for users who don't need the feature

### 4. Configuration: JSON in AppData

Location: `%APPDATA%\BrightnessControl\config.json`

```json
{
  "version": 1,
  "hotkeys": {
    "brightness_up": "Ctrl+Shift+Up",
    "brightness_down": "Ctrl+Shift+Down",
    "intercept_brightness_keys": false
  },
  "monitors": {},
  "osd": {
    "timeout_ms": 1000,
    "opacity": 1.0
  },
  "brightness": {
    "step_percent": 5
  },
  "refresh": {
    "periodic_seconds": 60,
    "inactivity_seconds": 30
  },
  "logging": {
    "file_enabled": false,
    "file_level": "info"
  }
}
```

JSON rather than a binary or bespoke format for two reasons that both outlive the MVP: the
file is human-readable, so a user chasing a problem can inspect and hand-edit it without a
tool, and it is portable to Linux, where a future port would read the very same file.

**`version` Field:** No migration logic exists yet. A value other than the current schema version logs a warning at load; the fields are interpreted as the current schema and the value is reset to the current version, so later writes say how the known fields were read. After a downgrade the newer version's fields stay in the file as unknown keys (see "Unknown keys" below) but under the older version number; what `version` should do on a mismatch is left open until a second schema version exists.

**`monitors` Field:** Reserved for future per-monitor settings (e.g., min/max limits, custom step sizes, DDC disable). Empty `{}` for MVP. Schema will be defined based on real-world user feedback after v1.0. A non-empty map logs a warning at load ("not yet implemented"); entries are preserved and round-trip through saves so hand-written settings survive until the feature exists. That covers every key in an entry, known to this version or not, and an entry is written back with the keys it had: one that sets `min_brightness` alone does not come back with `null` members for the other two (an explicit `null` there means "unset" and is not written back either). The three keys the code already names (`min_brightness`, `max_brightness`, `ddc_disabled`) are typed, so a value of the wrong type in one of them makes the file unparseable like any other type error. Note that neither the key format (how a monitor is addressed in this map) nor the value shape is a contract yet — surviving hand-written entries may not match the eventual schema and may need manual migration when the feature lands.

**When changes take effect:** it depends on *how* the change is made, and the split is a
design decision rather than an accident.

Changes made in the settings window (§14) apply immediately — including hotkey rebinds,
which happen in place on the live hotkey thread. The controller is the sole owner of the
runtime `Config`; the dialog never mutates it directly but posts
`BrightnessMessage::SettingChanged(SettingChange)` down the existing channel, so the single
owner keeps the invariant that only the main thread mutates state. The startup `Config` that
`main` loads is a snapshot used to build the log sink and to seed the threads it spawns; the
hotkey thread is given the two hotkey strings and the intercept flag, not a `Config`, which
is why a rebind does not have to reach a second copy. Only the **logging** options are
exempt: the rolling file sink is attached once during startup, so `logging.file_enabled` and
`logging.file_level` take effect at the next start (a static label in the dialog says so).

Changes made by hand-editing `config.json` take effect at the next start. There is no file
watcher and no reload path — the file is read at startup, and thereafter only re-read when a
save needs to merge onto it (§14, "Merge-on-external-change"). A hand-edit therefore
survives on disk but does not apply while the app is running.

**Hotkey String Format:**

Hotkeys are specified as `+`-delimited strings, parsed case-insensitively.

| Component | Examples |
|-----------|----------|
| **Modifiers** | `Ctrl`, `Alt`, `Shift`, `Win` |
| **Arrows** | `Up`, `Down`, `Left`, `Right` |
| **Function keys** | `F1` - `F24` |
| **Navigation** | `PageUp`, `PageDown`, `Home`, `End`, `Insert`, `Delete` |
| **Common** | `Space`, `Tab`, `Enter`, `Escape`, `Backspace` |
| **Symbols** | `Plus` (for `+`), `Minus` (for `-`) |

Examples:
- `Ctrl+Shift+Up` — primary brightness up
- `alt+f1` — case doesn't matter
- `Ctrl+Plus` — Ctrl and the `+` key
- `F13` — a key on its own

The format does not require a modifier. The settings window is stricter, because a registered
hotkey is taken away from every other program. A hotkey with `Ctrl`, `Alt` or `Win` passes.
Without one of the three, where `Shift` alone does not count, the key decides:

| Key | Settings window |
|-----|-----------------|
| `F13` - `F24` | Accepted. Hardly any keyboard has them as physical keys, so no other program loses a key it needs. |
| `F1` - `F11`, `Insert`, `Home`, `End`, `PageUp`, `PageDown` | Accepted, with a notice that other programs no longer receive the key. Many keyboards print brightness symbols on the F keys, so they are a fair choice, but other programs do use these keys. |
| Letters, digits, `Plus`, `Minus`, `Space`, `Enter`, `Tab`, `Backspace`, `Delete`, the arrows, `F12` | Rejected. They are needed for typing, editing and moving around, and Windows reserves `F12` for debuggers. |

The notice appears on the hotkey status line, in the hint grey, once the key is accepted. It is
a notice and not a confirmation dialog because the binding is as easily undone as it was set,
and because a message box would take the focus from the capture field, which cancels the
capture. A refused registration replaces the notice with the error. A successful one leaves it
standing: the notice that brightness keys cannot be intercepted goes out only for the rebind
that switched interception on, never for a key change. The next capture clears the line. "Restore defaults" removes the notice too, since it would
describe a binding that is gone, but leaves an error where it is: bindings that were the
defaults already are not registered again, so nothing would bring a still-true error back. A
hotkey written into `config.json` by hand gets no notice.

**Merge Strategy: Per-Field Defaults**

Every field of the config schema carries a serde default — a named function where the
default is a real value (`#[serde(default = "default_osd_timeout")]`), the bare
`#[serde(default)]` where `Default` already gives the right answer, as it does for the
nested sections and for the `false` booleans. The reserved `monitors`
map is defaulted as a whole, its inner shape being no contract yet — so the merge happens per
field rather than per section: a key the file does not contain takes its default, and the
rest of the file is still honoured. Adding a field to the schema therefore does not
invalidate existing configs and needs no manual edit by the user — the key reappears in the
file the next time a save rewrites it. This is what makes step 1 of the checklist below load-bearing: a field without
a serde default fails the whole parse for every user whose file predates it, which the
`.bak` recovery path would then mask as a corrupt config.

**Invalid Config Handling: Error and Use Default**

When a config value is invalid (e.g., `step_percent: 200`, `timeout_ms: 50`):
- Log an error describing the invalid value and which default is being used
- Use the default value for that field
- Continue startup normally

**Unknown keys** (typos, misplaced settings, a newer version's fields) are logged as
warnings at load with their full path (e.g. `hotkeys.brightnes_up`) — never fatal. They have
no effect, and they stay in the file: every config struct ends in a flattened catch-all map
(`UnknownKeys` in `core/config.rs`) for the members it has no field for, so what was loaded
is what gets written, with its value, by all three writers — the settings window's direct
save, its merge onto an externally edited file, and the `.bak` refresh. Only a kept key's
position inside its object is not preserved. The warning is read off those maps, so there is
no hand-maintained key list — only the list of sections in `Config::unknown_keys`, which a
test checks against the default config's own shape. The contents of the `monitors` map are
exempt from the warning (its key format is not yet a contract) and kept the same way.

| Field | Valid Range | Default |
|-------|-------------|---------|
| `hotkeys.brightness_up` | Valid hotkey string (see format above) | `Ctrl+Shift+Up` |
| `hotkeys.brightness_down` | Valid hotkey string (see format above) | `Ctrl+Shift+Down` |
| `hotkeys.intercept_brightness_keys` | `true` / `false` | `false` |
| `osd.timeout_ms` | 100 - 10000 | 1000 |
| `osd.opacity` | 0.1 - 1.0 | 1.0 |
| `brightness.step_percent` | 1 - 50 | 5 |
| `refresh.periodic_seconds` | 0 - 3600 | 60 |
| `refresh.inactivity_seconds` | 0 - 600 | 30 |
| `logging.file_enabled` | `true` / `false` | `false` |
| `logging.file_level` | `error` / `warn` / `info` / `debug` / `trace` (case-insensitive) | `info` |
| `language` | `system` or a shipped BCP-47 tag (`cs`, `de`, `el`, `en`, `es`, `fr`, `id`, `it`, `ja`, `ko`, `nl`, `pl`, `pt`, `ru`, `tr`, `uk`, `vi`, `zh-Hans`, `zh-Hant`; a regional tag such as `de-AT`, `ja-JP` or `pt-BR` resolves to its language, `zh-CN`, `zh-SG` or a bare `zh` to `zh-Hans`, and `zh-TW`, `zh-HK` or `zh-MO` to `zh-Hant`; case-insensitive, written back in the casing shown) | `system` |

These ranges are shared with, but enforced differently by, the settings window (§14): the
loader above *substitutes the default* for an out-of-range value (a repair policy for
unattended startup), while the dialog *clamps to the nearest bound* on focus loss (a guidance
policy for a user mid-edit). Same never-fatal spirit, deliberately different mechanism — don't
"fix" one to match the other.

`language` is validated strictly: a well-formed but unshipped tag (`th`) is reported like a
typo and replaced by `system`, never silently shown in English.

Two spinner ranges deliberately do *not* match the table, and the mismatch is the point: in
`settings/layout.rs` the periodic-resync spinner is bounded 1–3600 and the inactivity-resync
spinner 1–600, while the config accepts 0 for both. Zero means "disabled" there, and in the
dialog that state is expressed by clearing the field's checkbox rather than by typing a `0`
into it — so the spinner never has to produce a value whose meaning is not a duration. Every
other range appears identically in all three places.

Example log output for an invalid value, as the structured `key=value` sink renders it
(emitted after the file sink attaches, so it reaches `darkbright.log` too — see §8, "Startup
ordering"):
```
[ERROR] Invalid config value, using default field=brightness.step_percent value=200 min=1 max=50 default=5
[ERROR] Invalid config value exceeds maximum, using default field=refresh.periodic_seconds value=99999 max=3600 default=60
```

A *type* error never reaches this path. `osd.timeout_ms` is a `u32`, so a hand-written `-5`
fails in serde before `validate_and_fix` ever runs — as does `999` for `step_percent`, a
`u8`; the file is then treated as unparseable and goes down the backup-recovery route
described below, not the repair route described here.
Only a value that parses and then falls outside its range is repaired against the table.

**Atomic Writes & Backup Recovery**

Config writes are atomic: the file is written to `config.json.tmp` and then renamed over `config.json` (atomic on a single volume), so a crash, power loss, or full disk mid-write can never leave a truncated file — the previous content survives.

After every *successful* parse at startup, the validated settings are mirrored to `config.json.bak` (also written atomically, best-effort — a backup failure never blocks startup). The backup therefore always holds the last-known-good configuration, including hand-edits that parsed successfully.

When `config.json` is unreadable or corrupt (typically a broken hand-edit, reached through the settings window's "Open config file" footer link or the file itself):
1. Settings are recovered from `config.json.bak` and a warning is logged — user settings are **not** silently replaced by defaults.
2. Only when the backup is also missing or corrupt do defaults substitute (logged as error).
3. The corrupt `config.json` is left untouched in both cases, so the user can inspect and fix their edit; it is not overwritten until the next successful save.

**Adding or changing a field**

A field is not one edit but a dozen, spread across core, the settings window and the docs,
and nothing but this list makes them findable. Two of them are silent when forgotten: a field
with no arm in `validate_and_fix` accepts garbage instead of repairing it, breaking the
never-fatal contract above; a field missing from `Config::overlay_dirty` is dropped whenever
a save merges onto an externally edited file (§14), so it appears to save and then vanishes.

In `core/config.rs`:

1. The struct field with a serde default, so an older config file without the key still
   loads: `#[serde(default = "default_…")]` plus the function, or the bare
   `#[serde(default)]` when `Default::default()` is already the value you want. A new
   *section* struct also ends in the flattened `unknown: UnknownKeys` member and gets a row
   in `Config::unknown_keys`; a test built from the default config's own shape fails if
   either is missing. Both that test and the report walk one level: an object nested
   *inside* a section would need them extended.
2. An arm in `validate_and_fix` that substitutes the default for an out-of-range value and
   logs an error — never fatal.
3. A line in `Config::restore_defaults`, unless the field is deliberately preserved across a
   reset (as `monitors` and `version` are).
4. A flag on `SettingsDirty` and a guarded copy in `Config::overlay_dirty`, if the settings
   window can change the field.

In the controller and the settings window, if the field is user-editable:

5. A `SettingChange` variant and its arm in `Controller::handle_setting_changed`, applying
   the change live where that is possible and marking the dirty flag. A change pushed to a
   running component there (the OSD, the hotkey thread) needs the same push in
   `Controller::handle_restore_defaults`.
6. A `ControlSpec` row in `settings/layout.rs`'s `CONTROLS` table — creation order is also
   tab order.
7. For a numeric field, a `RangeSpec` in the same file's `RANGE_SPECS`. This is the third
   place the range appears, after the validator and the table above; all three must agree —
   apart from a documented "0 means disabled" spinner exception — and they enforce it
   differently on purpose (see the notes under the table).

In the docs:

8. The range/default row in the table above, and the key in this section's JSON sample.
9. The README's configuration section — the sample block and the per-field description.
10. A `[Unreleased]` entry in `CHANGELOG.md`, written from the user's point of view.

**When `version` has to be bumped:** only when an existing field is removed, renamed, or
changes meaning — a reader of an older file would otherwise misinterpret it. Adding an
optional field with a default does not qualify, because the loader already tolerates its
absence, and neither does widening a valid range. There is still no migration logic (see the
`version` note above), so a bump is a decision to write some.

### 5. Brightness Step Size

| Aspect | Decision | Rationale |
|--------|----------|-----------|
| **Default** | 5% per keypress | Fine-grained control; 20 steps across full range |
| **Configurable** | `brightness.step_percent` in config | Users can increase for faster adjustment (e.g., 10%) |
| **Valid range** | 1-50% | Prevents unusable extremes |

**Behavior:**
- Each hotkey press adjusts brightness by `step_percent`
- Clamped to 0-100% bounds
- Repeated rapid presses accumulate (no debouncing — user intent is clear)

### 6. OSD Design

| Aspect | Decision | Rationale |
|--------|----------|-----------|
| **Position** | Bottom-center | Familiar (matches Windows volume OSD); users expect system feedback here |
| **Style** | Semi-transparent minimal | Clean, unobtrusive; visibility on any background |
| **Opacity** | Configurable (`osd.opacity`, default 1.0) | User preference; avoids hardcoded magic numbers |
| **Timeout** | 1000ms after last keystroke | Short enough to not obstruct; resets on repeated adjustments |
| **Animation** | None (MVP) | Simplicity; animations deferred to future release |
| **Error state** | Red-tinted bar + message | Clear feedback when DDC fails; see below |

**Bidirectional Bar Layout (F.6):**

The OSD displays a single compact bar with two halves separated by a small gap:

| Section | Position | Fills | Shows |
|---------|----------|-------|-------|
| Overlay (🕶) | Left half | Right-to-left | Dimming level (0-100%) |
| Hardware (🔆) | Right half | Left-to-right | DDC brightness (0-100%) |

```
Layout: |pad| pct 🕶 ░░░░██████ | gap | ██████░░░░ 🔆 pct |pad|

Hardware at 100%, overlay inactive:
┌──────────────────────────────────────────────────────────┐
│  0% 🕶 ░░░░░░░░░░░░░░░░░░░░ ████████████████████ 🔆 100% │
└──────────────────────────────────────────────────────────┘

Hardware at 50%, overlay inactive:
┌──────────────────────────────────────────────────────────┐
│  0% 🕶 ░░░░░░░░░░░░░░░░░░░░ ██████████░░░░░░░░░░ 🔆  50% │
└──────────────────────────────────────────────────────────┘

Hardware at 0%, overlay inactive:
┌──────────────────────────────────────────────────────────┐
│  0% 🕶 ░░░░░░░░░░░░░░░░░░░░ ░░░░░░░░░░░░░░░░░░░░ 🔆   0% │
└──────────────────────────────────────────────────────────┘

Hardware at 0%, overlay at 30%:
┌──────────────────────────────────────────────────────────┐
│ 30% 🕶 ░░░░░░░░░░░░░░██████ ░░░░░░░░░░░░░░░░░░░░ 🔆   0% │
└──────────────────────────────────────────────────────────┘

Hardware at 0%, overlay at 100%:
┌──────────────────────────────────────────────────────────┐
│100% 🕶 ████████████████████ ░░░░░░░░░░░░░░░░░░░░ 🔆   0% │
└──────────────────────────────────────────────────────────┘
```

**Symbols:**
- 🔆 (U+1F506 High Brightness) — hardware/DDC brightness (right side, gold fill)
- 🕶 (U+1F576 Sunglasses) — dimming overlay (left side, purple fill)

**Behavior:**
1. Brightness down: hardware decreases until 0% (right bar shrinks)
2. At hardware 0%, continued presses increase overlay opacity (left bar fills toward center)
3. Brightness up: overlay decreases until 0% (left bar empties), then hardware increases
4. Both values always visible—no mode switching or bar appearance/disappearance
5. Pressing brightness-down always moves the "active" region leftward; brightness-up moves it rightward

**Dynamic Height:**
- Normal state: Compact 50px height (single bar row)
- Error state: Expands to 75px to show error message row below the bar

**Error Indicator:**

When DDC communication fails after all retries:
- Hardware (right) progress bar changes to red/error tint
- OSD expands to show error message row: "DDC Error - Adjustment failed"
- The message is centred by its measured width; a test keeps it inside the OSD in every language at 100–200 % scaling
- Percentage reverts to last confirmed value
- OSD timeout remains unchanged (1000ms)
- On next successful adjustment, OSD shrinks back to compact height

### 7. Dimming Overlay Implementation

**Method:** GDI window with `SetLayeredWindowAttributes`

| Aspect | Decision | Rationale |
|--------|----------|-----------|
| **Rendering** | GDI (`SetLayeredWindowAttributes`) | Simplest implementation for solid black rectangle; sufficient for MVP |
| **Window flags** | `WS_EX_LAYERED \| WS_EX_TRANSPARENT \| WS_EX_TOOLWINDOW` | Click-through, no taskbar entry |
| **Z-order** | `HWND_TOPMOST` | Stays above all normal windows |
| **Multi-monitor** | One overlay window per monitor | Independent opacity control per display |
| **Opacity range** | 0-100% (gradual) | Full range adjustable via continued hotkey presses below hardware 0% |

**Portability seam:**

The overlay is driven by the core `Controller` exclusively through the
`OverlaySink` seam defined in `core/controller.rs` (opacity 0–100 per monitor);
`OverlayManager` in `platform/windows/overlay.rs` is the Windows implementation.
The overlay opacity's single source of truth is `MonitorState.overlay_opacity`
in core — the platform side only drives windows. A port to another OS implements
the same seam against its compositor (e.g. Wayland layer-shell) without changing
core logic.

**Brightness ↔ Overlay Mapping:**

Hardware brightness and overlay are separate, controlled sequentially:

```
User presses "brightness down" repeatedly:
  100% hw → 95% hw → ... → 5% hw → 0% hw → 0% hw + 5% overlay → ... → 0% hw + 100% overlay

User presses "brightness up" repeatedly:
  0% hw + 100% overlay → 0% hw + 95% overlay → ... → 0% hw + 0% overlay → 5% hw → ... → 100% hw
```

This preserves full 0-100% hardware resolution while allowing additional dimming via overlay.

**Coverage by Scenario:**

| Scenario | Overlay Works? | Notes |
|----------|----------------|-------|
| Desktop / taskbar | ⚠️ Partial | `HWND_TOPMOST` covers normal windows; Shell UI (Taskbar, Start Menu) may render on top |
| Borderless windowed games | ✅ Yes | Rendered through compositor |
| Fullscreen exclusive games | ❌ No | Game bypasses DWM; writes directly to framebuffer |

**Known Limitations:**
1. **Fullscreen exclusive mode games** bypass the Windows compositor entirely. The overlay cannot dim these applications.
2. **Windows Shell UI** (Taskbar, Start Menu, Action Center) resides in higher Z-order bands. The overlay will not cover these elements when they are active or focused.

Users must either:
- Use the monitor's DDC minimum brightness (1%)
- Switch the game to borderless windowed mode

This is acceptable because:
- DDC/CI hardware brightness (1-100%) works in all scenarios including fullscreen exclusive
- Overlay is only used for the "bonus" sub-0% dimming feature
- Most modern games default to borderless windowed mode

### 8. Logging Strategy

**Console Window Behavior:**

The application uses conditional compilation to control console visibility:

```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```

| Build | Console | Rationale |
|-------|---------|-----------|
| Debug (`cargo build`) | Visible | Developers can see log output directly |
| Release (`cargo build --release`) | Hidden | Clean GUI experience for end users |

This means log output in release builds won't be visible in a console; for release diagnostics there is an opt-in rolling log file (below). Panics are recorded through the same logger: a process-wide hook installed at startup (`core/panic_hook.rs`) logs payload, source location, and thread at error level and flushes the sinks before the default handler continues — so even a crash that aborts the process (e.g. a panic unwinding into an `extern "system"` callback) leaves a trace in the file log.

**Level:** Configurable via `RUST_LOG` environment variable (standard `env_logger` behavior; console only). A message filter after a slash (`RUST_LOG=debug/DDC`) is a plain substring match, not a regular expression (`env_logger`'s `regex` feature is off, see `Cargo.toml`).

> **Note:** For guidelines on *how* to write log statements (level selection heuristics, structured fields, avoiding PII), see `code-conventions.md` section 7.

| Level | Events Logged |
|-------|---------------|
| **Error** | All failures including recoverable (DDC errors, config parse failures, overlay creation failed) |
| **Warn** | Fallback triggers, performance issues, deprecated config fields, monitor disconnected |
| **Info** | Startup/shutdown, config loaded, monitors detected, hotkeys registered |
| **Debug** | Each brightness change, hotkey received, OSD show/hide, DDC command sent |
| **Trace** | DDC raw I²C bytes, window messages, config file contents |

**Default Level:** `Info` for release builds, `Debug` for debug builds.

**Rolling File Log (opt-in):**

Because the release console is hidden, `logging.file_enabled = true` additionally
tees every log record into `%APPDATA%\BrightnessControl\darkbright.log` — the
retrievable artifact for field reports. Mechanics:

- **Rotation:** size-capped two-file scheme. When the active file would exceed
  1 MB it is renamed over `darkbright.log.old` (replacing it) and a fresh file
  starts — worst-case ~2 MB disk, always ≥1 MB of recent history. A failed
  rotation (e.g. transient file lock) degrades to a temporarily oversized file
  and is retried on the next over-cap write; logging never stops. The writer
  holds one open handle, which follows a deleted or moved file, so it looks at
  the path before every write: if no file is there, the record starts a new one
  (if that cannot be created, it goes where the handle points and the next write
  tries again). A file replaced by another at the same path, or emptied in
  place, is not noticed.
- **Level:** `logging.file_level` filters the file independently of the
  console (`RUST_LOG` does not affect the file). At `debug` and below the file
  will contain monitor serial numbers and absolute paths (debug-only under the
  PII rule) — acceptable for a deliberately created diagnostic artifact.
- **Startup ordering:** the logger is installed console-only, and the file
  sink attaches immediately after the config is loaded (the setting lives in
  the config). So that the load itself is not invisible to the file, the
  loader does not log what it finds: `Config::load_or_recover` returns the
  recovery outcome and a list of `ConfigNotice`s (unknown keys, repaired
  values, version mismatch, a failed backup refresh) as data, and `main`
  logs them — together with a fail-open single-instance guard failure and the
  resolved UI language — right after the attach. The file therefore starts with a version-stamped
  "File logging enabled" line followed by the config outcome and any
  repairs; only the startup banner and the debug-level path lines are
  console-only. This is the same "log at the point of handling" rule the
  rest of the code follows, applied to a case where the handling point is
  after the sink exists. The one thing that precedes even the single-instance guard is the
  read of the OS's UI-language list (`GetUserPreferredUILanguages`), a kernel32 query with no
  side effects, so that the "already running" box a second instance shows has a language
  without reading the config file. A failure of that read is the one startup line the file
  cannot carry: the error is only in hand at the call itself, well before the config that
  decides whether a file sink exists at all.
- **Access:** the tray menu's "Open Log Folder" entry opens the directory in
  Explorer.
- **Attach failure:** if the sink cannot be built (no `APPDATA`, an unwritable
  directory, a locked file, a full disk), the app runs on without it — but the
  failure is reported through the **tray**, not only the log. Announcing the
  loss of a diagnostic channel on that same channel would reach nobody: the
  file is by definition absent, and release builds hide the console, so a user
  who set `file_enabled = true` to chase a problem would find an empty folder
  and no explanation. The warning line points at the log folder because "Open
  Log Folder" sits in the same menu, which is where that user is heading. It is
  deliberately the one warning that does **not** raise the icon's amber badge —
  see §13. Unlike a failed rotation, the attach is attempted exactly once, so
  the condition is latched for the process.

Formatting (timestamps, level, target, `key=value` pairs) comes from a second
`env_logger` instance writing into the rotating file via `Target::Pipe`, so
file and console lines look alike. The `unstable-kv` feature is enabled so
structured fields are actually rendered on both sinks.

**Examples:**
```
[INFO ] BrightnessControl started, version 1.0.0
[INFO ] Loaded config from C:\Users\...\AppData\Roaming\BrightnessControl\config.json
[INFO ] Detected 2 monitors: ["DELL U2722D (SN:ABC123)", "LG 27UK850 (SN:XYZ789)"]
[INFO ] Registered hotkeys: Ctrl+Shift+Up, Ctrl+Shift+Down
[DEBUG] Hotkey received: brightness_up on monitor DELL U2722D
[DEBUG] DDC write: VCP 0x10 = 55 (was 50)
[WARN ] DDC retry 1/3 failed: I2C timeout
[DEBUG] DDC retry 2/3 succeeded
[ERROR] DDC failed after 3 attempts: monitor LG 27UK850 not responding
```

### 9. Refresh Strategy (Cache Synchronization)

The application maintains cached brightness values for instant OSD response. These caches can become stale if brightness is changed externally (physical monitor buttons, other apps, or system events).

**Multi-Trigger Refresh Approach:**

| Trigger | Default | Config Key | Rationale |
|---------|---------|------------|-----------|
| **Periodic** | 60s | `refresh.periodic_seconds` | Catches gradual drift from external changes |
| **Inactivity** | 30s | `refresh.inactivity_seconds` | Resyncs before first adjustment after idle period |
| **System Resume** | Always | (not configurable) | Monitors may reset brightness after sleep/hibernate |
| **Display Change** | Always | (not configurable) | Topology changed: monitors added/removed, and handles may be reused for a different display |
| **Feedback Request** | Always | (not configurable) | A hardware report describes the monitors as they are at the click, so the click starts a pass of its own |

**Behavior:**

1. **Periodic Refresh**: Background poll every N seconds (0 = disabled). Conservative default balances freshness with DDC overhead. Gated on whether the last refresh *enumerated* any monitor (identification succeeded, whether or not the brightness read that followed did), not merely whether one was *readable* — so the cadence keeps running while monitors are enumerable but unreadable (e.g. undocked), which is what lets ghost pruning below complete without any user activity. An aborted refresh (a failed send to the worker, or a watchdog timeout) freezes the cadence the same way an empty enumerated set does — `RefreshTracker::abort()` closes the same gate — until a refresh completes with something enumerated again. The main loop checks this gate on every pass, so the debug-level "Skipping periodic refresh" line is written once per entry into the frozen state, not once per pass.

2. **Inactivity Refresh**: When user adjusts brightness after being inactive for N seconds, a refresh is triggered first. Uses non-blocking approach: refresh is initiated but adjustment proceeds optimistically. Values reconcile when DDC results arrive.

3. **System Resume**: The system event listener detects `PBT_APMRESUMEAUTOMATIC` and `PBT_APMRESUMESUSPEND` (`WM_POWERBROADCAST`, handled in the window procedure — it is a sent message, never queued). The window is explicitly subscribed via `RegisterSuspendResumeNotification`, the documented delivery guarantee for this message. Triggers immediate refresh since monitors often reset to default brightness after sleep.

4. **Display Change**: The same listener handles `WM_DISPLAYCHANGE` and sends a plain `Refresh`. This is the only trigger that cannot be disabled or delayed by configuration, and it is the one that keeps handle→identity mapping honest: Windows may reuse a monitor handle for a different display across a topology change, so a stale `id_cache` entry could otherwise send an adjustment to the wrong monitor. Absence evidence is deliberately *not* reset — a monitor genuinely unplugged here should still age out and be pruned.

   The listener's window is therefore a hidden **top-level** window, not a message-only one: message-only windows are excluded from broadcast messages, and `WM_DISPLAYCHANGE` is broadcast. (This is the same trap that once cost this module its resume detection; a unit test now pins the window's parent to the desktop so the property cannot silently regress.)

5. **Feedback Request**: The tray's "Share monitor feedback…" entry starts a refresh even while one is in flight — only a pass that began after the click is known to show the monitors as they are now. The superseded pass's result is discarded by the generation counter like any other stale one. Further clicks while that report is still waiting start nothing, so impatient clicking cannot queue passes in the worker. See §13, "Hardware Report".

**Overlap Protection:**

A `RefreshTracker` correlates each refresh to its result by a generation
counter, so a late result from a superseded refresh cannot clear the
in-progress state of a newer one. The cadence triggers (periodic, inactivity,
the activity retry and the unknown-monitor recovery) start nothing while a
refresh is in flight, which avoids DDC bus congestion when several of them
fire at once. Resume, display change, a worker respawn and a feedback request
start a pass of their own regardless, and the pass they supersede is discarded
as stale, or never run if it was still waiting in the worker. If a refresh result never returns (hung or dead worker), a watchdog
aborts it after `REFRESH_TIMEOUT` so refreshes are never permanently
suppressed.

**Enumerated vs. Readable Monitors:**

Each `DdcRefreshResult` reports two sets: `monitors`, the brightness values
that were successfully read, and `enumerated`, every monitor whose EDID
identification succeeded this pass, regardless of whether the brightness
read that followed it did. The ids in `enumerated` are always a superset of
the ids in `monitors`, and the set is empty when nothing could be identified: either
the top-level enumeration call failed outright, or it succeeded but every
discovered monitor's individual identity read failed. The distinction
matters because "unreadable" is common and often transient — standby, an
EDID-emulating KVM, a DDC hiccup surviving all 3 retries — while
"unenumerated" is a much closer proxy for "not physically present."

A third value travels with the two sets: `unidentified`, the number of displays the pass
enumerated but could not identify because the EDID lookup failed. It is counted at that one
failure and nowhere else, so a display is either in `enumerated` or in this count, never in
both. Brightness control does not read it; it exists for the hardware report (§13).

Unreadable-but-enumerated monitors stay *set-capable*: the worker keeps
their freshly opened DDC handle even when the initial brightness read fails,
so a later `SetBrightness` is attempted against hardware (confirming or
reverting through the normal optimistic protocol) instead of failing with
"monitor not found" until the next refresh. Only the reported brightness
value is missing — the main thread retains its cached value meanwhile.

Set-capable requires *state*, so the main thread creates it for every
enumerated monitor, not only the readable ones. A monitor that has never been
read has no cached value to retain, so it is seeded at `UNREAD_BRIGHTNESS_SEED`
(50, the midpoint — it bounds how far the first adjustment can jump from a value
nobody knows) and marked `brightness_known: false`. Seeding is insert-only: a
monitor that was readable before keeps its real last-known value, which always
outranks a seed.

The marker matters because the seed is a guess the user should not mistake for a
measurement. It is cleared by the first evidence either way — a successful read
or a write the hardware accepted — and until then the tray menu prefixes the
value with `~`. The sharp case this covers is a panel that persistently NAKs the
VCP *read* while honouring the *write*: previously permanently and silently
uncontrollable, since every keypress returned "monitor not found" before
reaching the OSD, so nothing moved and nothing was shown.

The OSD deliberately shows the seeded value without a distinct visual state:
after the first adjustment the value is authoritative anyway (the write
established it), so a warning styling would flash once and never return. The
standing signal lives in the tray, where it can persist.

**Overlay Reconcile on External Change:**

A refresh read above the hardware floor (`> 0`) for a monitor whose sub-zero
overlay is active clears that overlay: the brightness was raised externally
(physical monitor buttons, another tool, or a monitor resetting itself after
sleep), and a software veil silently fighting that change would leave the
monitor murky — bright backlight behind a half-opaque black window. The
trade-off is deliberate: a monitor that self-resets after sleep loses its
sub-zero dim and comes back bright. An in-flight optimistic set suppresses
the reconcile — the set is newer intent than the refresh read (same
precedence rule as `update_from_ddc` leaving pending sets intact). A read
of exactly 0 never clears the overlay: hardware at the floor is consistent
with sub-zero dimming.

**Ghost Pruning:**

A monitor's absence from a current-generation, non-empty `enumerated` set is
tracked in its `missing_since` field: the first miss stamps the timestamp,
and a later miss showing the absence has been continuous for at least
`PRUNE_ABSENCE_WINDOW` (90s) prunes the monitor — its state, its overlay
window, and its `id_cache` entries are all removed. A stale or aborted
refresh generation, or an empty `enumerated` set, carries no evidence and
leaves `missing_since` untouched: the absence of information is not
evidence of absence.

All accumulated absence evidence is discarded on `SystemResumed` and on a
DDC worker respawn, because a refresh burst around either event can observe
a monitor missing for a few seconds while, for example, a dock's DP link is
still training — absence evidence must span an undisturbed window, not
survive a burst.

Pruning forgets deliberately: cached brightness and overlay dim level do not
survive a > 90s absence. A monitor that reappears after being pruned starts
from a fresh state read from hardware, with its overlay back at 0%. Because
a hotkey press on a pruned (now-unknown) monitor would otherwise stay dead
until the next periodic or inactivity refresh, the unknown-monitor path in
the adjust handler also triggers a refresh (at most one in flight), so
recovery works regardless of which other monitors are still readable.

**Configuration:**

```json
{
  "refresh": {
    "periodic_seconds": 60,
    "inactivity_seconds": 30
  }
}
```

Set either to `0` to disable that trigger. System resume, display change and feedback-request refreshes cannot be disabled.

### 10. DDC/CI Retry Strategy

**Approach:** Optimistic update with cached values and fixed retry

**Flow:**
```
[0ms]   Keypress received (hotkey thread)
        → Send BrightnessMessage::Adjust to main thread

[<1ms]  Main thread processes adjustment
        → Calculate new value: cached_brightness ± step_percent
        → Set pending brightness (optimistic update)
        → Update overlay immediately (if changed)
        → Show OSD immediately with new value
        → Send DdcCommand::SetBrightness to DDC worker
        → Return immediately (non-blocking)

[~40ms] DDC worker: attempt 1
        → Success: send DdcSetResult(success) to main
        → Failure: wait 40ms, retry

[~80ms] DDC worker: attempt 2 (if needed)
        → Success: send DdcSetResult(success) to main
        → Failure: wait 40ms, retry

[~120ms] DDC worker: attempt 3 (if needed)
        → Success: send DdcSetResult(success) to main
        → Failure: send DdcSetResult(failure) to main

[async] Main thread receives DdcSetResult (correlated by seq)
        → Matching seq, success: promote pending → cached, update OSD
        → Matching seq, failure: revert pending, show OSD error state
        → Older seq (a newer set is in flight), success: update cached, leave pending and OSD alone
        → Older seq, failure: ignore
        → No pending (already reverted by the watchdog), success: apply as ground truth
```

**Replaced commands are skipped.** A held key repeats about 30 times a second, several times
faster than a monitor takes writes. So before each command the worker takes everything waiting
in its channel and drops what a newer command has replaced (`skip_replaced` in
`core/state.rs`):

- Of several writes to one monitor, only the newest runs. The screen follows a held key in
  larger steps and settles right after the release, and a refused write is reported while
  the OSD is still up (at the default OSD timeout; a very short one can still hide it first).
- Of several refreshes, only the newest runs, in the place of the oldest. A write waiting
  between them may need the monitor handles that refresh collects, so it must not end up in
  front of it.
- The rest runs in order, `Shutdown` included.

A dropped command sends no result. The controller needs none: it waits only for the newest write
per monitor and the newest refresh.

| Aspect | Decision | Rationale |
|--------|----------|-----------|
| **Update style** | Optimistic | Instant perceived responsiveness; smooth rapid adjustments |
| **DDC execution** | Dedicated worker thread | Main thread stays responsive; OSD updates without blocking |
| **Retry count** | Up to 3 attempts | Covers most transient I²C bus hiccups |
| **Retry delay** | 40ms between retries | Safe default for slower monitor controllers |
| **Cache** | Last confirmed DDC value per monitor | Enables instant OSD; refreshed on startup |
| **Failure feedback** | Brief error indicator in OSD | User knows something went wrong without modal popups |
| **Failure recovery** | Revert displayed value to last confirmed | OSD shows accurate state after error |

**Why optimistic over conservative:**
- 30ms delay per keypress feels sluggish when adjusting
- Holding key down for rapid adjustment would be painfully slow waiting for DDC round-trips
- "Jump back" on failure is rare and accompanied by clear error indicator

**Cache Management:**
```rust
struct MonitorState {
    cached_brightness: u8,          // Last confirmed DDC value
    brightness_known: bool,         // False while the value is a seed, not an observation
    brightness_read: bool,          // True once a read has succeeded; a confirmed write does not set it
    pending: Option<PendingSet>,    // Optimistic value + seq + sent-at, awaiting confirmation
    overlay_opacity: u8,            // Current overlay dimming level
    missing_since: Option<Instant>, // First observed miss from the enumerated set; None while present
}
```

`brightness_known` and `brightness_read` differ on purpose. A confirmed write makes the value
known — the tray drops its `~` — but it is not a read: a monitor that refuses reads and
honours writes ends up known without ever having been read. The hardware report (§13) states
`brightness_read`, because that difference is exactly what such a report is for.

- Cache populated on startup via `DdcCommand::RefreshAll`
- DDC worker owns all `DdcMonitor` instances
- On a seq-matching `DdcSetResult(success)`: the pending value is promoted to cached
- On a seq-matching `DdcSetResult(failure)`: the optimistic value is reverted
- A success for a set older than the pending one updates the cached value, which then counts as known, and leaves the pending set and the OSD alone. The monitor took that write, so it is where a held key's burst stands if the newest set then fails; without it the app would fall back to the value from before the burst
- A success arriving with nothing pending (already reverted by the watchdog) is applied as ground truth
- Any other failure is ignored as stale

### 11. Error Handling: Strict

If DDC communication fails after retries, the application does **not** fall back to software overlay dimming for values > 0%.

**Rationale:**
- Prevents loss of contrast ratio (software dimming washes out blacks)
- Avoids state desynchronization (user thinks brightness is 50%, backlight is actually 100%)
- Ensures the user is aware of hardware communication failures via the OSD error indicator

**An undone write takes its overlay along.** A press that crosses 0% raises the overlay while
the write to 0 is still pending. If that write is undone, for whatever reason (refused, timed
out, lost with the worker, never sent), and the monitor is left above 0%, its backlight is
still on, so the overlay is removed with the write. The same happens when a late success shows
the monitor above 0%. With no write pending, an overlay exists only at 0% hardware; a refresh
read holds to the same rule ("Overlay Reconcile on External Change"). A monitor above 0% that
refuses every write can therefore not be dimmed: an overlay raised by a held key is gone again
once the refusal arrives, and the OSD shows the error.

### 12. Worker Supervision & State Watchdog

The DDC worker is supervised so its death or a lost result cannot silently and
permanently degrade the app. Two decoupled mechanisms:

- **Death detection (fast path).** The main loop polls `JoinHandle::is_finished()`
  (~every 250 ms) and treats a command-channel `send` error as a hard failure. A
  dead worker is respawned within ~250 ms, its stuck optimistic values reverted,
  and a fresh refresh issued. Respawns are rate-limited: more than `RESPAWN_MAX`
  within `RESPAWN_WINDOW` disables DDC until recovery.
- **State watchdog (backstop).** Wall-clock deadlines reconcile state a dead-worker
  check cannot see. A pending set outstanding past `SET_TIMEOUT` is reverted with a
  red OSD; an in-flight refresh past `REFRESH_TIMEOUT` is aborted. `SET_TIMEOUT` is
  deliberately generous (larger than `REFRESH_TIMEOUT` plus a set's budget) because a
  set can queue behind an in-flight refresh; it exists to catch a worker that is
  alive but hung inside a blocking DDC call, not a merely-queued set.

A worker that is hung (not dead) is never respawned — that would run two threads
against the same physical-monitor handles. After `HUNG_TIMEOUT_LIMIT` consecutive
set timeouts it is diagnosed as unresponsive.

**The two degraded DDC states are distinct, because they differ in what ends
them** (`DdcHealth` in `core/state.rs`). Conflating them is how a tray line
comes to advertise a recovery that cannot work:

| State | Cause | What ends it |
|---|---|---|
| `WorkerDead` | Respawn backoff exhausted; the thread is gone | A hotkey press (clears the backoff, so the next supervision pass respawns), or system resume |
| `WorkerHung` | Thread alive but blocked inside a DDC call | **Any result the worker sends** — a result is proof it is not blocked. Also system resume, or the worker dying (below) |

A keypress deliberately does **not** clear `WorkerHung`: it cannot unstick a
blocked call, so clearing would only retract a warning that is still true and
let it reappear seconds later when the next set times out — a flickering badge
instead of a standing one.

Proof-of-life is taken from *every* worker result, including failures and
results the reconciler discards as stale: a worker reporting a NAK is answering,
and answering is the whole of what the diagnosis denied. This is the only exit
from `WorkerHung` that needs neither a resume nor a restart, and it costs
nothing — the results already arrive.

An unresponsive worker that subsequently *dies* is treated as a plain death and
respawned. The reason not to respawn a hung worker went with the thread, and
since no user action clears that state, leaving it standing would strand the app
with no worker at all.

Dispatch is deliberately **not** gated while degraded. A false hang diagnosis
would otherwise turn a merely slow worker into a dead one, and the queue is
harmless: only the newest set per monitor stays in it, and sets are correlated by
sequence id, so one delivered late still reconciles to the correct final value.

| Constant | Value | Purpose |
|---|---|---|
| `SET_TIMEOUT` | 8000 ms | Backstop revert for a pending set (hung worker) |
| `REFRESH_TIMEOUT` | 5000 ms | Abort an in-flight refresh |
| `RESPAWN_MAX` / `RESPAWN_WINDOW` | 3 / 60 s | Respawn backoff before disabling DDC |
| `HUNG_TIMEOUT_LIMIT` | 3 | Consecutive set timeouts before diagnosing a hang |

**One restart policy, two supervised threads.** `RespawnGate`
(`core/reconcile.rs`) holds the whole rule — deaths spaced apart restart
indefinitely, a rapid crash loop within `RESPAWN_WINDOW` latches into a
give-up state — and both the DDC worker and the hotkey thread are gated by it.
One policy, two *separate* instances of it: `DdcSupervisor` owns its own gate as
a field, `main.rs` builds a second one (`hotkey_gate`) for the hotkey thread.
Nothing is shared between them, so one subsystem's crash loop can never spend
the other's respawn budget. What differs is not the policy but the way back out:

- The **DDC worker** has external recovery triggers, so `DdcSupervisor` calls
  `RespawnGate::reset()` when one fires (a brightness keypress or a system
  resume) and the gate reopens. The supervisor itself only translates a
  decision into an action — spawn a replacement, or report that none was
  spawned — because `RespawnOutcome` is what the controller needs to know.
  Deliberately, a failed restart *attempt* does **not** latch here, unlike the
  hotkey case below: the next keypress or resume would lift the latch moments
  later anyway, and the attempt has already been charged against the respawn
  budget, so the retries stay bounded without it.
- The **hotkey thread** has no such trigger and never resets: once its restarts
  are exhausted the tray says "restart the app" and means it. A failed restart
  *attempt* latches immediately (`record_spawn_failure`) — a second attempt
  would fail the same way.

**Hotkey thread liveness.** The hotkey thread — the app's primary input — gets
the same treatment: its message loop logs both exit paths (`WM_QUIT` and a
`GetMessageW` error), and the main loop polls its `JoinHandle::is_finished()`.
A dead hotkey thread is restarted with a fresh message window and hotkeys
re-registered. The tray and power threads remain unsupervised by design — both are
non-fatal conveniences. One release-build consequence is worth knowing: with
the console hidden there is no Ctrl+C, so the *graceful* shutdown paths are the
tray menu's Quit and a polite close request (`taskkill` without `/f`). If the
tray thread dies, Quit goes with it; an Explorer restart is not such a death —
the tray thread keeps running and re-adds its icon ("Surviving an Explorer
Restart"). Accepted: a hard kill loses nothing (settings live in the config
file, brightness in the hardware, overlay windows die with the process).

**Close requests.** `taskkill` without `/f` posts `WM_CLOSE` to **one** top-level
window of the process per call — observed: the topmost, which here is the OSD
(`WS_EX_TOPMOST`); a second call reached the next window, the tray's. (Wine's
and ReactOS's reimplementations post to every window; the real one does not.)
`DefWindowProcW` answers `WM_CLOSE` by destroying the window, so before this was
handled each call silently destroyed one window and the process ran on without
it — no OSD, or no icon, or no resume detection. Every top-level window the app
owns — OSD, overlays, tray, power listener — therefore handles `WM_CLOSE` the
same way, through `handle_close_request` in `platform/windows/mod.rs`: it sends
the `Shutdown` Ctrl+C sends and keeps the window. Each owning thread installs
its route with `route_close_requests_to` (the main thread for OSD and overlays,
the tray and power threads for their own). The settings window keeps its own
`WM_CLOSE` — there it is the title bar's ✕ — and the hotkey window is
message-only, which `taskkill` cannot see.

Both degraded states — DDC disabled and hotkeys given up — are surfaced to the
user through the tray icon, tooltip, and menu (see §13, "Degraded-State
Indicator"), not just the log. A third condition rides the same channel without
being a supervision state at all: a file log that failed to attach (§8).

**Panic policy (deliberate).** Supervision covers *environmental* failures —
hung hardware, dead threads. Panics are bugs and are handled fail-fast: a panic
in plain Rust code unwinds its thread (worker threads then hit the respawn
machinery above), while a panic inside one of the `extern "system"` callbacks
(the wnd_procs, the low-level keyboard hook, the monitor-enum callback) cannot
unwind across the ABI and aborts the whole process. That abort is accepted
deliberately rather than guarded with `catch_unwind`: running on past a broken
invariant risks worse outcomes than a restart — most concretely a sub-zero
overlay stuck black over a monitor while the app keeps "working" — whereas
process death destroys all overlay windows (hardware brightness simply stays at
its last value), and the panic hook (§8) has already logged payload + location
and flushed the file log by the time the abort happens. The callback bodies are
kept deliberately thin (mostly channel forwarding) to keep this panic surface
minimal.

**The one exception: the settings thread.** Its five callbacks — the window
procedure, the hotkey-capture control's, and the three dark-mode subclass
procedures — are not thin: the whole settings window runs inside them. They
catch a panic instead (`settings/guard.rs`), and the window closes while the
app keeps running. Neither argument for aborting applies there. The thread
owns no brightness or overlay state, so nothing can be left stuck on screen,
and all of its state goes away with the window; an abort, on the other hand,
would take hotkeys, OSD and overlays down over a window that is optional and
rarely open. After the first caught panic every callback on that thread
answers with the default procedure and the window is not used again — only a
handler that was already on the stack, with the panic in a callback nested
under it, still runs to its end. The guard posts a quit message, so the
message loop ends (and a message box or title-bar drag the panic struck under
ends first), the thread frees what the window owned, and `SettingsClosed`
reaches the controller as on any other close — hotkeys an open capture field
had suspended resume, a pending save is flushed, and Settings can be opened
again from the tray. A panic outside a callback, during window creation, simply
unwinds the thread, with the same report to the controller. Both rest on
`panic = "unwind"` (see
[Release profile: size over speed](#release-profile-size-over-speed)).

### 13. System Tray

The application runs as a background process with a system tray icon for user interaction.

**Tray Icon Behavior:**

| Action | Result |
|--------|--------|
| Right-click or left-click | Opens context menu |
| Keyboard: Win+B, arrow keys to the icon, then Shift+F10, the menu key, Enter or Space | Opens context menu |

Every way of reaching the icon opens the same menu: the app has no main
window, and the menu — monitor rows, warnings, the hotkeys — is its only view
of its own state. Left-click used to do nothing on purpose; it opens the menu
now because Windows 11 reports Enter and Space on the focused icon as the very
same event as a left click (below), and leaving Enter dead for keyboard users
was the worse trade.

**Callback Protocol:**

The icon speaks `NOTIFYICON_VERSION_4`, selected with `NIM_SETVERSION`. Without
that call the shell falls back to the Windows 95 protocol, in which a keyboard
request arrives disguised as a right-button click and `NIF_SHOWTIP` means
nothing. Under version 4 every request names itself: the menu comes as
`WM_CONTEXTMENU` — from the right mouse button and the keyboard alike — and an
activation as `NIN_SELECT`; the button messages that still arrive alongside
are ignored, so one click opens the menu exactly once. The reference has the
keyboard's Enter and Space arrive as `NIN_KEYSELECT`, but Windows 11 (build
26200) was measured sending `NIN_SELECT` for them, indistinguishable from a
left click; both open the menu, and `NIN_KEYSELECT` is handled for shells
that do send it.

The callback's `wparam` carries an anchor as two *signed* words; a monitor
left of or above the primary has negative coordinates, which an unsigned read
— the one Microsoft's own sample uses — would throw across the desktop. The
reference leaves `wparam` undefined for `WM_CONTEXTMENU`, but Microsoft's
sample, Windows Terminal and Qt all position the menu from it. For the mouse
the anchor is the click point; for the keyboard the reference promises the
icon's top-left corner, but Windows 11 was measured sending the icon's exact
centre. Either way it lies on the icon, so a menu that simply ended at the
anchor would cover part of it — by half for the keyboard. The menu therefore
goes through `TrackPopupMenuEx` with the icon's rectangle
(`Shell_NotifyIconGetRect`) as the excluded area and `TPM_VERTICAL`, and
Windows lifts it clear above the icon; should the rectangle be unavailable,
the menu ends at the anchor instead. Horizontally it drops to the left or
right of the anchor as the user's handedness setting
(`SM_MENUDROPALIGNMENT`) says.

Three details are easy to break:

- **The version is owed after every add.** The shell forgets it together with
  the icon, and `NIM_MODIFY` neither needs nor restores it. `push_icon_state`
  therefore sends it after whichever of its two operations turned out to be
  the add — the startup add, the re-add after `"TaskbarCreated"`, and a status
  update whose modify fell back to an add ("Surviving an Explorer Restart"
  below). Should the shell refuse it, the icon still shows but would never
  receive a menu request; that is logged as a warning.
- **`NIF_SHOWTIP` is load-bearing.** Version 4 suppresses the plain tooltip
  unless the flag is set, expecting an app-drawn popup instead. Every write
  carries it; the `NIN_POPUPOPEN`/`NIN_POPUPCLOSE` hover notifications are
  ignored.
- **Focus after Escape.** A menu cancelled with Escape leaves the keyboard
  focus on the hidden tray window, where it reaches nothing, so the tray hands
  it back to the notification area with `NIM_SETFOCUS`, as Microsoft asks.
  `TrackPopupMenu` reports Escape and a click elsewhere identically, so the
  call is made only while the tray window is still the foreground window —
  after a click elsewhere the clicked window has the focus and keeps it.

**Context Menu Structure:**

```
┌─────────────────────────────────────────────────┐
│ ⚠ DDC unavailable — press a brightness hotkey…  │  ← Warnings (only while degraded)
│─────────────────────────────────────────────────│
│ DEL U2722D: 🕶 0% 🔆 50%                        │  ← Monitor status (disabled/info only)
│ LG 27UK850: 🕶 0% 🔆 75%                        │
│─────────────────────────────────────────────────│
│ Point mouse at a monitor, then:                 │  ← Usage rows (disabled/info only)
│ Brighter                        Ctrl+Shift+Up   │
│ Dimmer                        Ctrl+Shift+Down   │
│─────────────────────────────────────────────────│
│ Settings                                        │  → Opens the settings window (§14)
│ Share monitor feedback on GitHub…               │  → Opens a prefilled hardware report in the browser
│ Open Log Folder                                 │  → Opens %APPDATA%\BrightnessControl in Explorer
│ Quit darkbright-helper                          │  → Graceful shutdown
│─────────────────────────────────────────────────│
│ darkbright-helper v0.9.0+55.gc4687e5 (dev)      │  ← Version (disabled/info only)
└─────────────────────────────────────────────────┘
```

**Version Row:**

The row names the build, not just the release. `core::version` combines the
package version with `git describe` output that `build.rs` passes in at
compile time, and appends a `+<metadata> (dev)` suffix **only** when the build
is not a clean checkout of the tag matching the package version — so a
released binary shows a bare `darkbright-helper v0.9.0` and anything built
further along the cycle identifies its commit. A build with no git available
at all (an unpacked source archive) also shows the bare version, which is the
right answer for it. The same string opens the log and appears in the settings
window footer (§14), so a bug report carries it whichever way it is written.
The release workflow checks out with full history for this reason: a shallow
checkout without the tag would stamp a release binary as a dev build.

**Monitor Status Rows:**
- Displayed at the top of the menu as disabled (non-clickable) items. Windows'
  keyboard menu navigation still stops on grayed items — only separators are
  skipped — so a monitor row can carry the highlight from the keyboard as well as
  from the mouse; a live text update leaves it in place (Live Tray Menu Rows Test)
- Show current overlay opacity (🕶) and hardware brightness (🔆) for each monitor
- Built when the menu opens via `TrayMenuOpening` request/response, then refreshed
  every 250 ms for as long as it stays open — a `SetTimer` started immediately
  before `TrackPopupMenu` and killed immediately after, so an idle process does no
  periodic work. Each tick re-runs the same pull and rewrites only the rows whose
  text changed, addressed by command ID via `SetMenuItemInfoW`.
- Three measured Win32 behaviours carry that design, none of them documented by
  Microsoft: `WM_TIMER` is delivered inside the modal `TrackPopupMenu` loop (and is
  not starved by mouse motion over the popup); a visible popup repaints itself after
  `SetMenuItemInfoW`, with no `InvalidateRect` on the `#32768` window; and a row that
  outgrows the popup widens it rather than being clipped — at the right work-area
  edge it grows leftward, so the popup only ever gains area. Verified light and dark
  on Windows 11 build 22621. If a future build stops repainting, the row simply keeps
  its old text, which is the behaviour this replaced — no error path is needed.
- A refresh may only rewrite row `i` while row `i` still means the same monitor, so
  each tick compares the display-name list against the one drawn. Any difference —
  hot-plug, pruning, reordering — stops refreshing for that menu and leaves the rows
  standing. Warning lines and the usage rows are likewise fixed at open: they change
  the menu's height, which an in-place text update cannot do.
- Each tick's round trip to the main thread waits at most `MENU_POLL_TIMEOUT` (50 ms):
  the tray thread pumps nothing else inside the modal loop, so the wait itself is a
  frozen menu, and it must stay short. Two consecutive unanswered polls
  (`MENU_POLL_MISS_LIMIT`) end refreshing for that menu session, logged as "Main
  thread did not answer; tray menu rows stay as they are". Every giving-up condition —
  a missed poll limit, a display-name mismatch, a failed `SetMenuItemInfoW` — leaves
  the rows exactly as last written rather than retrying or clearing them.

**Menu Theming:**

The context menu is a plain `TrackPopupMenu` popup, which Windows draws light
unless the process has opted into dark mode. `platform/windows/theme.rs` makes
that opt-in once, before the tray window exists: `SetPreferredAppMode(AllowDark)`,
`RefreshImmersiveColorPolicyState`, `FlushMenuThemes`, plus
`AllowDarkModeForWindow` for the hidden tray window that owns the menu.
`AllowDark` rather than `ForceDark` is the point — the system light/dark
setting decides the colour, the app never overrides it.

Keeping up with a *changed* setting deliberately ignores the notification
Windows sends for it. The decision dates from when the tray's window was
message-only: the `WM_SETTINGCHANGE` broadcast carrying `"ImmersiveColorSet"`
never reached it, because message-only windows are excluded from broadcasts —
measured, not assumed, after a first attempt to handle that message logged
nothing across half an hour of theme switching. The window has since become
top-level so that `"TaskbarCreated"` reaches it ("Surviving an Explorer
Restart" below), and the broadcast now arrives — but it is still left to
`DefWindowProcW`. Instead, `show_context_menu` refreshes the theme itself
immediately before it builds the popup. The menu is rebuilt every time it
opens anyway, so it always reflects the setting as it stands at that
moment, and no delivery path is left that could silently fail.

That refresh is `RefreshImmersiveColorPolicyState` **followed by**
`FlushMenuThemes`, and the order matters: `FlushMenuThemes` alone leaves the
menu in whichever colour it had at process start — the first version of this
did exactly that and did not follow a live theme change. The same pairing
appears in the reference implementations of this API (wxWidgets `darkmode.cpp`,
`ysc3839/win32-darkmode`).

All four switches are exported by `uxtheme.dll` by ordinal only and appear in
no public header, so they are resolved at runtime and gated on Windows build
18362 (see [Maintenance Decisions](#maintenance-decisions)). Every failure path
— build too old, library absent, export gone — leaves the menu precisely as it
was before: light, fully functional, and named in the log (`debug` for the
build gate, `warn` for a library or export that should have been there).

`AllowDarkModeForWindow` is called for the tray's window and for no other; the
OSD and overlay paint their own colours regardless. `SetPreferredAppMode` is
process-wide, so other system-drawn surfaces follow the setting as well, but
the only ones this app raises are its two message boxes (the single-instance
notice and the hotkey-registration error) — and a message box has no dark
rendering to follow. Both were checked and stay light on a dark system.

**Degraded-State Indicator:**

Three conditions are visible in the tray: the two supervision give-up states
(§12) — DDC disabled and hotkeys lost — plus a file log that failed to attach
(§8). They reach the user through two complementary paths:

- **Pull (menu):** `TrayMenuData` carries a `HealthWarnings` snapshot; while a
  warning is active the menu opens with grayed warning lines at the very top.
  The DDC line is chosen by cause, because each names the recovery that
  actually applies: "⚠ DDC unavailable — press a brightness hotkey to retry"
  for a dead worker, "⚠ Monitor not responding — restart the app if this
  persists" for an unresponsive one (hedged, since it often frees itself).
  Alongside them, "⚠ Hotkeys stopped working — restart the app" and "⚠ File
  logging failed to start — check the log folder is writable". Always current
  because the menu is populated on open.
- **Push (icon + tooltip):** the main loop compares the controller's
  `HealthWarnings` each tick and, on a transition, posts a custom window
  message to the tray thread via `TrayStatusHandle` (`PostMessageW`, safe
  cross-thread, fire-and-forget). The tray thread then swaps icon and tooltip
  via `NIM_MODIFY`: while degraded the icon carries an amber corner badge
  (generated at startup by drawing the base icon into a DIB and painting the
  badge — no second icon asset), and the tooltip appends the active warnings
  (e.g. "darkbright-helper – DDC unavailable"). The joining text, `" – "` and
  `", "` in English, comes from the string table too: Japanese and Chinese do
  not join clauses with a Latin comma. The
  `HealthWarnings` snapshot crosses to the tray thread packed into the
  message's `wparam`, so the cause has to survive that hop — a round-trip test
  pins the encoding. The badge
  itself is raised only by the two supervision states: it means the app cannot
  do its job, and a missing diagnostic log does not stop a single adjustment,
  so letting it light the badge would weaken the signal for the conditions that
  do. A failed file log therefore shows in the menu and the tooltip, never on
  the icon. The tooltip's `NOTIFYICONDATAW.szTip` field holds 128 UTF-16 units
  and only 127 are copied in; against that bound the worst case measures 99
  units in English and 113 in German (all four warnings active at once), and a
  test walks every warning combination in every shipped language so a
  translation that grows past the limit fails the build instead of silently
  truncating on a user's screen.

Recovery follows §12 and differs per cause: a dead worker's warning clears on
user activity or resume, an unresponsive worker's clears when the worker answers
again or on resume (the icon reverts automatically in both cases); the hotkey
warning is latched until the app restarts.

**Surviving an Explorer Restart:**

When Explorer restarts — after a crash, some Windows updates, or a restart from
Task Manager — the notification area forgets every icon, then broadcasts the
registered message `"TaskbarCreated"` to all top-level windows so that each
application can add its icon again. For this app that is not cosmetic: apart
from the two hotkeys, the icon *is* the interface — settings, Quit, the log
folder, the monitor rows and every health warning hang off it.

- **The window must be top-level.** The tray window is a hidden `WS_POPUP`
  with `WS_EX_TOOLWINDOW` (never shown, kept out of the taskbar and Alt-Tab),
  not a message-only window: broadcasts skip message-only windows, and an
  earlier message-only version lost its icon for good on the first Explorer
  restart. A unit test pins the window's `GA_PARENT` to the desktop, the same
  pin the power listener carries ("Display Change") — the property, not the module, is what
  needs protecting. The hotkey thread's window, by contrast, is message-only on
  purpose: nothing it needs is broadcast.
- **One write path.** Startup, a status or language change and a recreated
  taskbar all go through `push_icon_state`, which builds icon and tooltip from
  the tray thread's own record of the last warnings and language. A standing
  warning therefore comes back with its badge and in the current language, and
  nothing has to be asked of the main thread. The same function re-selects
  the callback protocol after every add ("Callback Protocol" above), so the
  re-added icon answers the keyboard and the right mouse button as before.
- **Add, then modify — and the reverse.** Microsoft documents that Windows 10
  also broadcasts `"TaskbarCreated"` when the primary display's DPI changes,
  while the icon still exists; an add then fails and a modify succeeds.
  (Windows 11 build 26200 was observed *not* to send it on a scale change —
  the taskbar is not rebuilt, the icon is untouched, and this fallback simply
  does not run there.) Conversely a status
  update whose modify fails (the shell no longer knows the icon) falls back to
  an add, a second chance should the broadcast ever be missed. The same
  add-then-modify order is what wxWidgets settled on for the same message.
- **Elevated runs.** Started "as administrator", the process sits above
  Explorer's integrity level and UIPI would drop the broadcast; the window lets
  it through with `ChangeWindowMessageFilterEx(MSGFLT_ALLOW)`. Unelevated the
  call changes nothing, and its failure is only logged at `debug`.
- **Not ready at startup.** If the shell refuses the very first add — at logon
  the notification area can still be coming up — the tray logs a warning and
  keeps its window; the icon follows with the shell's `"TaskbarCreated"`.
- **An open menu** is unaffected: `TrackPopupMenu`'s modal loop dispatches the
  broadcast like any other message, the icon is re-added underneath, and the
  popup, owned by the tray window rather than by Explorer, stays usable.
- **Side effects of being top-level.** The window now also receives other
  broadcasts (`WM_SETTINGCHANGE`, `WM_DISPLAYCHANGE`, session-end queries);
  all of them go to `DefWindowProcW`. It also becomes a target for `WM_CLOSE`
  from `taskkill` without `/f`. Left to `DefWindowProcW`, that would destroy
  the window and end the tray thread while the rest of the app ran on without
  an icon, so the tray — like every other top-level window of the app — turns
  it into the same `Shutdown` request Ctrl+C sends ("Close requests"). And
  the `SetForegroundWindow` call before `TrackPopupMenu`, which is what makes
  the menu close on a click outside it, is documented not to work for a
  message-only window — it now takes effect.

**Removing the Icon at Exit:**

The tray thread spends its life blocked in `GetMessageW`, and process exit does
not unwind it, so no destructor of the tray's could ever remove the icon — it
lingered as a dead entry until the mouse next passed over it. Instead, on every
exit path through the main loop (Quit, Ctrl+C, `WM_CLOSE`) `main` calls
`TrayStatusHandle::shutdown` first, before stopping the DDC worker: a
`SendMessageTimeoutW(WM_TRAY_SHUTDOWN)` on which the tray thread deletes the
icon (`NIM_DELETE`) and destroys its window, which ends its loop. The send is
synchronous, so the icon is gone before the process exits. It is bounded by one
second because the tray thread can be inside a menu-data wait of up to 500 ms
that the exiting main thread will never answer; past the bound the process
exits anyway and the shell clears the icon on the next hover, which is exactly
the earlier behaviour.

**Usage Rows:**

The menu states the core interaction instead of hiding it behind a click, so a
first-time user meets the instructions while looking for them rather than after
finding the right item:

```
Point mouse at a monitor, then:
Brighter                           Ctrl+Shift+Up
Dimmer                           Ctrl+Shift+Down
```

Three disabled rows, sourced live from the same `TrayMenuOpening` reply as the
monitor status rows above — a user who rebound the hotkeys in the settings
window (§14) is taught the keys that actually work, not the ones the process
started with. Everything after a `	` is drawn right-aligned in the menu's
shortcut column, which is where a reader already scans for a key combination
and what keeps the rows no wider than the monitor status lines above them.

**Implementation Notes:**
- The rows carry no dark-mode handling of their own: they are part of the menu, which already follows the system setting (see Menu Theming above)
- The bindings arrive with each `TrayMenuOpening` reply, so a rebind shows up the next time the menu opens; if the request times out, the tray thread keeps a thread-local copy of the last pair it did receive and shows that rather than nothing
- Disabled (`MF_GRAYED`) throughout — informational, never clickable
- The live refresh of the monitor rows above decides whether a row still means the same
  monitor by comparing the display-name vector between polls, and gives up (silently, at
  `debug`) if the vector differs. That rests on a contract in `core/state.rs`: display-name
  generation sorts by (manufacturer, model, serial) before assigning `#N` suffixes, so the
  numbering is independent of the caller's `HashMap` iteration order and two identical
  panels cannot swap numbers between one reading and the next. Both that sort and the one
  ordering the menu rows have to stay stable together.

A modeless window held these two lines before, opened from a "Usage" menu item.
It was removed with the move: a window class, centring, focus handling and a
theming path of its own — dark mode included — is a large apparatus for one
sentence the menu can simply hold. The rows cost none of that and cannot fall
out of step with the menu around them. What went with the window is the option
to leave the instructions on screen while trying the keys.

**Hardware Report:**

"Share monitor feedback on GitHub…" opens the repository's "Hardware reports" discussion category
in the default browser with a report already written: the app version, the Windows build number, one
block per identified monitor, and the number of displays the app could not identify. The user
ticks boxes, adds what they like and submits — or closes the tab.

*The app sends nothing.* It hands a link to the shell; the browser does the rest, visibly, and
only if the user submits. The link carries the app version, the Windows build number, each
monitor's manufacturer code and model name, whether the app has read that monitor's
brightness, and the number of displays it could not identify. It never carries a serial
number: the report type in `core/report.rs` holds no `MonitorId`, only the display name, which
is built from manufacturer and model alone. Nor does it carry a path, a user name or any
configuration value.

*One pass per report.* The report lists identified monitors and counts unidentified displays,
and one display must not appear in both. Three things would put it there: counting a failure
that happens after identification, when the monitor is already reported as identified; listing
from state a monitor the latest pass failed to identify, since state outlives a miss by
`PRUNE_ABSENCE_WINDOW`; and a pass that identifies nothing, which leaves all state in place.
Summing counts across passes would be a fourth. So a report is built from exactly one
enumeration pass: the list is what that pass identified, and the count is what the same pass
could not identify. Windows hands out each display once per pass, and each lands in one of the
two. The unit is a display as Windows sees it, not a device: a virtual display without an EDID
is counted, and clone mode or two identical monitors without serial numbers still collapse
into one entry, as they do everywhere else in the app. Names are generated from the monitors
of that pass, so while a pruned-to-be twin is still in state the tray may show `#1` where the
report shows no suffix.

*Flow.* The click sends `TrayShareMonitorFeedback`. The controller starts a refresh — even
with one in flight — and marks a report as waiting; a further click while it waits starts
nothing. The next current-generation result fulfils the mark: the report is built from that
pass and placed in an outbox, which the main loop empties once per iteration, building the
link with `core::report::discussion_url` and opening it. The mark waits for the next valid
result, not for one generation: any later refresh supersedes the requested one and began after
the click just the same. When no refresh is left to wait for — the command could not be sent,
or the watchdog aborted the pass after `REFRESH_TIMEOUT` — the next supervision pass builds
the report from the last pass that carried information; if there has been none, it lists no
monitors. That check runs after worker supervision, so a worker that had merely died is
respawned and measured afresh rather than answered from the old pass. Either way the browser
opens at the latest `REFRESH_TIMEOUT` plus one watchdog interval (250 ms) after
the most recent refresh began; a pass started meanwhile, for example after a
worker respawn, restarts that clock.

"Has read" in the report is `brightness_read`, not `brightness_known`: at least one successful
read since the monitor was detected. A monitor that happened to be in standby during the pass
is therefore not reported as unreadable, and one whose value is known only from a confirmed
write is not reported as read.

*The link is a contract with shipped versions.* The category slug `hardware-reports` and the
`category`, `title` and `body` query parameters are compiled into every release. GitHub
answers an unknown slug with its category chooser rather than an error, so a renamed category
degrades old versions to an empty editor instead of breaking them. The link is held to 2000
characters (`MAX_URL_LEN`). When the full text does not fit, as many of the first monitors in
menu order as fit keep their block and the rest are named in one line; if the names do not fit
either, blocks give way to names and names to a count.

### 14. Settings Window

The tray menu's "Settings" item opens a native settings window instead of
`config.json` in a text editor — the file stays reachable through the
dialog's own "Open config file" footer link (see "Message flow" below). The
window exposes every existing config option plus a "Start with Windows"
toggle, applies changes live, and follows the system light/dark theme like
the tray menu already does. The Language picker is the first row of the
General section, 129px wide.

The window's geometry is measured, not authored as one fixed table. Every
control's baseline position and size at 96 DPI still lives in a declarative
table (`settings::layout::CONTROLS`), but the planner (`settings::plan::plan_layout`)
turns that table plus live text measurements into the rectangles actually
used. Rows fall into two label columns (A and B); each column's width is the
larger of an authored floor (140px and 220px) and the widest caption actually
measured for the running language and DPI, so English and German both sit at
the floor while a wider translation pushes just its own column out. The
control column that follows each label column derives its left edge from
that width. Rows anchored to "stretch" (section headers, separators, the
footer's config-file link) keep their authored right margin as the window
widens instead of a fixed width. The footer's two buttons pack into a
right-aligned chain sized to their own captions, and the version line takes
whatever space is left before that chain. The two hotkey capture fields
stretch to the right margin too, and the window is at least wide enough for
the widest text either can show in the running language — all four modifiers
plus the widest named key — so a long translated key name widens the window
instead of ending in an ellipsis. The client width is the largest of
everything those rows need and a 400px floor (`BASE_WINDOW_WIDTH`); the base
height is 654 logical px before DPI scaling, growing only when one of the
window's two wrapping hints needs more lines than its authored height
allows.

The two hints are static controls that wrap with GDI's word break, and in
Korean the planner breaks them into lines itself. GDI may end a line between
any two Hangul syllables, which cuts a word in half, while Korean separates
words with spaces and keeps each word whole. So in Korean the planner breaks a
hint at spaces only: each line takes as many words as fit the width the row
got. It measures the height of that text, and the window shows the same text
in place of the table's caption, with the line breaks written into it. GDI
then finds every line fitting and adds no break of its own. A gate checks
this at the four DPIs the layout gates use: GDI's height for the
pre-wrapped text must be exactly one line per line. Chinese and Japanese break
between characters by convention, and the other languages already break at
spaces in GDI, so they keep GDI's breaking.

One row is checked by a test rather than placed by measurement: the hotkey status line under
the capture fields is one line tall, its `SS_LEFTNOWORDWRAP` style clips at the right edge
rather than wrapping (its slot is taller than one line, so a wrapped second line would show its
top few pixel rows), and its text is set only at run time. A gate in `settings::plan` measures
each of its fixed messages in every language at every planned DPI against the line's width, and
the fix for a failure is a shorter message. Two paths stay uncovered, because their length
depends on detail no fixed budget can size for: the restore-also-failed format
(`hotkey_status_restore_also_failed_fmt`), which embeds two error strings, and the hotkey
thread's own error text shown on its own — an English `BrightnessError` message with no length
bound.

The window remembers which fixed message (if any) the status line is currently showing, next to
every place that sets it, so a live language switch can redraw it instead of leaving it in the
language it was first shown in. A message the switch cannot reproduce — one that embeds runtime
detail, such as the restore-also-failed message or the hotkey thread's own error text — is
cleared instead of guessed at.

Apart from the two wrapping hints, row heights are authored, not measured, so a further gate
holds them to the font: every control that draws one line of text straight into its slot —
labels, section headers, checkboxes, the hotkey status line, the footer link row and the version
line — must be at least as tall as the line its font draws (the regular or the bold font's
`tmHeight`, as the planner's text-measurement port reports it), in every language, measured in
that language's own face, at 96, 120, 144 and 192 DPI. The gate is `every_one_line_slot_holds_its_fonts_line_height_in_any_language_at_any_dpi`
in `settings::plan`; which rows count as one-line is `settings::layout::draws_one_line`. A slot
that fails gets a taller authored height, never a smaller font. Section headers and the status
line are 18 px high for this reason: at 16 px they lost the bottom pixel row of Segoe UI at
150 %, whose line is 25 px against a 24 px slot. Edits, spinners, combos, capture fields and
pushbuttons draw inside chrome of their own and are not part of this check.

**Own thread — load-bearing, not stylistic.** The window is spawned on a
dedicated thread with its own `GetMessageW` loop, the same pattern the tray
and power threads use. Ordinary interactions with a titled window — dragging
it by the title bar, an Edit control's built-in right-click menu — enter
OS-internal *modal* message loops that block the calling thread until the
interaction ends. Run on the main thread, that block would stall controller
ticks and the channel drain long enough to trip the refresh watchdog
(`REFRESH_TIMEOUT`, §12) if it outlasted an in-flight refresh. On its own
thread, a modal loop blocks only the dialog. The thread is spawned per open
and exits when the window closes — no supervision needed; if it dies, the
user reopens Settings. A second "Settings" click while the window already
exists focuses it instead of spawning a duplicate.

**Message flow.** The controller stays the sole owner of the runtime
`Config`. Three new host-fakeable seams join `OsdSink`/`OverlaySink`/`DdcPort`/
`MonitorLocator` in `core/controller.rs`, bringing the total to seven:

| Seam | Responsibility | Windows implementation |
|---|---|---|
| `SettingsSink` | open/focus the window with a config snapshot, refresh displayed values (restore defaults, reverts), show inline hotkey errors/notices, re-assert `HWND_TOPMOST`, relabel the window in a new language | `settings::SettingsSinkImpl` |
| `HotkeyPort` | `rebind`/`suspend`/`resume` — posts an in-place operation to the live hotkey thread and returns its id; the result arrives async as a `BrightnessMessage::HotkeyRebindResult` carrying that id | posts to the hotkey thread |
| `ConfigStore` | `save(&Config, &SettingsDirty, force) -> SaveResult` | `config_store::WindowsConfigStore` |

`TrayOpenSettings` is handled in the controller, not intercepted in
`main.rs`, matching the project's orchestration-lives-in-the-controller rule.
Control edits in the dialog post `BrightnessMessage::SettingChanged(SettingChange)`
into the existing MPSC channel — the same path the tray uses — one enum
variant per setting, values pre-parsed (opacity as the UI's integer percent,
converted to the config's `0.1–1.0` float in core). The settings thread posts
`SettingsClosed` once its window is gone so the controller can flush a pending save,
and `OpenConfigFile` for its "Open config file" footer link (handled like
`TrayOpenLogFolder`, a shell side effect outside the controller).

**Instant apply, debounced saves.** Every change applies immediately —
including hotkey rebinds, live on the hotkey thread — except the logging
options, which only take effect after a restart (a static label in the
dialog says so). Brightness step became controller-owned as part of this:
hotkey events now carry a direction only (`AdjustStep`), and the controller
multiplies by its live `config.brightness.step_percent`, so a changed step
applies without the hotkey thread knowing about it. Saves are debounced
(`SAVE_DEBOUNCE`, 500 ms, `core/reconcile.rs`) and dirty-gated: only fields a
dialog session actually touched are marked dirty, and a run that never opens
the dialog never rewrites `config.json`. Close and quit flush a pending save
immediately regardless of the debounce window — the flush itself is still
dirty-gated, so a session with nothing to save still writes nothing. When a
hotkey rebind fails and the controller reverts the hotkey fields, the dirty
flags the dialog just set are deliberately left set: the reverted config is
what belongs on disk, so saving it is a no-op if nothing else was pending and
correct if an earlier, still-unsaved change sits in the same fields — clearing
the flags would silently drop that earlier change.

**Merge-on-external-change.** `WindowsConfigStore` tracks the config file's
identity (length + modified time — cheap to stat, and any edit that matters
also changes one of the two) as of its last read or write. A save that finds
the file unchanged since then writes straight through. A save that finds it
changed re-reads the file with a *raw* `serde_json` parse — deliberately
**not** the loader's `validate_and_fix`/default-substitution repair path,
because a file that only parses after repair counts as unparseable here and
must not be silently discarded — then calls `Config::overlay_dirty` to copy
only the fields this dialog session actually changed onto the disk config,
and writes the merge. An external hand-edit of an untouched field therefore
survives on disk, and so do the file's unknown keys: the raw parse carries
the disk file's own, not the ones the app loaded at startup. The runtime config
does not take the edit over (it applies at the next start), so after one merge
the store merges on every later save too, whether or not the file changed again,
until a direct write makes the two equal. If the changed file no longer parses
at all, the save result is `SaveResult::Deferred` (stays dirty, retried on the next change) —
except with `force: true` (close/quit), which overwrites rather than losing
the session's changes; an unparseable file would be default-substituted at
next start anyway, and the `.bak` recovery path (§4) still applies. A failed stat on a
file the store has a baseline for counts as "possibly changed", not "unchanged": a
transient permissions error or momentary lock must not fall through to a full overwrite of
a file that may have just been hand-edited. A genuine not-found (the file was deleted)
is not a stat failure in that sense and keeps the direct write.

**Capture suspension protocol.** While `RegisterHotKey` owns a combination,
pressing it delivers `WM_HOTKEY` to the hotkey thread instead of a keystroke
to the focused control — so typing the default `Ctrl+Shift+Up` into the
capture field would adjust brightness instead of being captured. Entering
capture mode posts a suspend to the hotkey thread; every exit path
(capture completes, Esc, focus loss, window destroyed) posts `Resume` or a
`Rebind`. Window destruction is the safety net under all of them: the
controller ends capture on `SettingsClosed` unconditionally, so even a missed
explicit post cannot leave interception suspended once the window is gone.
Suspension covers everything that intercepts keys: the primary
combinations, the secondary plain `VK_BRIGHTNESS_UP/DOWN` registrations, and
the low-level hook. `REBIND_TIMEOUT` (3 s, `core/reconcile.rs`) is an ack
deadline **per posted round-trip** — each `Suspend`/`Resume`/`Rebind` gets its
own ack — never a bound on capture itself, which is user-paced and
unbounded: a user may sit in "Press a key combination…" for a minute without
the controller silently re-registering hotkeys underneath the field or
declaring hotkeys degraded. While capturing, the control also swallows
`WM_KEYUP`/`WM_SYSKEYUP` itself instead of passing them to `DefWindowProcW`:
releasing Alt mid-capture would otherwise raise `SC_KEYMENU`, pop the
window's system menu, steal focus and thereby fire `WM_KILLFOCUS` — silently
cancelling a capture the user was still in the middle of. The controller
reconciles the races: hotkey thread respawned while suspended → immediately
re-post suspend to the new thread; settings window gone while suspended →
post resume. Known
unverified: killing the hotkey thread while a capture is suspended, to
confirm the respawn-then-re-suspend race above end to end, is not something
that can be staged safely against a live thread — `RespawnGate` itself is
unit-tested instead.

**Acks are matched to their operation.** Every posted `Rebind`, `Suspend` and
`Resume` has an id (`HotkeyOpId`, the command queue's sequence number). The
hotkey thread returns it in `HotkeyRebindResult`, and the controller keeps every
operation whose ack is still due, each with its own `REBIND_TIMEOUT`. Matching
by kind against a single pending slot, the earlier design, went wrong whenever an
ack was handled after a newer post. That takes no fast user: the main thread
works off queued dialog messages back to back, faster than the hotkey thread's
round trip, for example after `ShellExecuteW` held it up for a footer link. A
refusal then met a different operation in the slot and was dropped or credited
to it, the refused combination stayed in the config and was saved, and a
combination Windows refuses is fatal at the next start ("Hotkeys: Targeting and
Hybrid Registration").

The controller also keeps the **confirmed bindings**: what the thread last
reported as registered, beginning with the startup registration. A successful
rebind's values become the confirmed ones. A failed rebind (refused, no ack by
its deadline, or not postable) takes its values out of the config, which then
holds what the newest rebind still in flight asked for, or else the confirmed
bindings. Every refusal reaches the dialog, also while a newer change is in
flight. An ack that no operation waits for is ignored. For one that arrives
after its deadline this is a decision, not an oversight: the revert is already
on screen, so a late success adopted as truth would contradict it and a late
failure would report the same operation twice. A stall longer than the deadline
can therefore still leave config and thread apart, with "did not respond"
shown; the next rebind re-posts both bindings and settles it. Quitting is the
other gap: it flushes the config at once, so a rebind still in flight at that
moment is saved unconfirmed.

A respawn settles everything at once. The replacement thread registers the
controller's current bindings, so those become the confirmed ones; the waiting
operations end without an error, because their acks will not come and a timeout
would take the very bindings out of the config that the replacement holds; and
the new thread empties the command queue before it publishes its id, so a
command its predecessor never ran cannot put older bindings back on a later
wake.

The "interception unavailable" notice goes out only for the rebind that switched
interception on. The thread reports the missing hook with every successful
rebind and resume; passed on each time, it replaced whatever the status line
showed after every capture, such as the notice for a key bound on its own.

**Two degraded hotkey states, now genuinely distinct.** `HealthWarnings`
carries both `hotkeys_lost` (§12's permanent supervision give-up, ends only
at restart) and the new `hotkeys_degraded` — set by a failed rebind, a failed
suspend/resume, or a missed ack, and cleared by the next successful hotkey
operation. A failed rebind is fixable by trying another combination in the
still-open dialog, so it must never route through `set_hotkeys_lost()`: doing
so would mean a recoverable dialog-level hiccup permanently disables hotkeys
in the tray's eyes. Rebind itself stays optimistic with revert, mirroring the
brightness pipeline's `apply_set_result`/`force_revert`: the controller
applies a new binding to its config immediately and takes it back (notifying
`SettingsSink`, which shows the binding the config fell back to in the capture
field) if the ack reports failure or never arrives.

**Sticky topmost, above the overlay.** The dimming overlay and the OSD are
both `WS_EX_TOPMOST`, and re-assert `HWND_TOPMOST` on every update — that
re-assertion, not the style alone, is what keeps them visible over each
other. "My screen is dark, let me open Settings" is this app's headline
scenario, so the settings window is `WS_EX_TOPMOST` too, and the controller
calls `SettingsSink::assert_topmost()` after every overlay update while the
window is open — otherwise one dim keypress after opening Settings would
bury a one-shot-topmost dialog beneath the click-through black overlay,
receiving input the user cannot see.

**Dark mode.** Extends `theme.rs`'s existing uxtheme opt-in (§13) with a new
`theme::system_prefers_dark()` (reads the `AppsUseLightTheme` registry value)
and paints dark only when `theme::dark_ui_available() && system_prefers_dark()`
both hold — where the uxtheme opt-in itself is unavailable (pre-18362, or a
missing ordinal), the window paints light, full stop, because dark brushes
under un-themed light controls would be dark-on-dark and unreadable. Within
that gate: `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)` for the
title bar; `SetWindowTheme` plus `WM_CTLCOLOR*` handlers for buttons, edits
and the combo's popup list; checkbox labels are custom-drawn via
`NM_CUSTOMDRAW` — a themed `BUTTON`-class control paints its own text via
`DrawThemeText` and ignores `WM_CTLCOLORSTATIC`'s colour entirely; in the
dark-mode spike its labels measured 1.27:1 contrast against the dark
background while plain `STATIC` labels in the same window measured 14.3:1.
`NM_CUSTOMDRAW` on buttons is a Microsoft-documented surface since Windows
Vista, not part of the undocumented-ordinal surface `theme.rs` isolates; the
combo face (arrow + selected text) is drawn through
`DrawThemeBackground`/`DrawThemeTextEx` against the `DarkMode_CFD::COMBOBOX`
theme class, with a hand-drawn GDI fallback whenever `OpenThemeData` or the
theme draw call fails — that fallback path has been exercised on real
hardware during development, not just as a theoretical branch. The
five numeric edits are stripped of their visual-styles theme association
entirely (empty sub-app/sub-id name) — not to disable painting, but because
a themed edit ignores `WM_CTLCOLOREDIT`'s colours outright, so detachment is
what lets that handler's interior colours apply at all; their border is then
hand-painted on a direct, per-child `WM_NCPAINT` message the window sends
itself (neither `RDW_FRAME` nor `RDW_ALLCHILDREN` reaches a child's
non-client area, so nothing shorter actually triggers one), correct
immediately after every theme application but overwritten by comctl32 v6's
own direct-painted `COLOR_WINDOWFRAME` border on every focus transition and
at first show regardless of the detachment — measured on hardware as a 1px
colour delta and accepted rather than chased further. The updown spinner is
a different case: hand-painted from its own `WM_PAINT`/`WM_ERASEBKGND`
subclass as ordinary client-area content, covered by the general
`RDW_ALLCHILDREN` client-area invalidation rather than needing the edits'
direct-message treatment. Group boxes were dropped from the design entirely:
a spike found `BS_GROUPBOX`'s frame and caption unreadable in dark mode, so
each group is a bold `STATIC` label plus an `SS_ETCHEDHORZ` separator
instead — which also removes any z-order dependency between a frame and the
controls inside it. The window handles live `WM_SETTINGCHANGE`
(`"ImmersiveColorSet"`) and re-themes immediately; unlike the tray's popup
menu (§13), this is a genuine top-level window and does receive the
broadcast, so no per-open refresh trick is needed here. One ordering
constraint at creation: the window state is published to its thread-local
*before* the first theme application, because `apply_theme`'s `RedrawWindow`
synchronously re-enters every child's paint path, and each of those reads the
live dark flag through that thread-local — while it is still empty the very
first repaint would fall back to light regardless of the actual setting.

The footer's merged SysLink carries no subclass, and that is deliberate:
Tab between its two embedded links, Enter, the focus mark (`LIS_FOCUSED`)
and the focus rectangle are all the control's own. A click arrives as
`NM_CLICK` and Enter as `NM_RETURN`, each naming the embedded link in
`NMLINK`'s `iLink`, and one handler opens the target for both.
`IsDialogMessageW` needs no help either: through `WM_GETDLGCODE` the
control claims Enter, so the key never reaches the default button, and
claims Tab for as long as another link follows in that direction. One thing
about it looks like a bug and is not: keyboard focus always arrives on the
first link, also with Shift+Tab from the control after the pair. An
earlier version did subclass the control, to track link focus and dispatch
Enter itself, on the belief that `NM_RETURN` failed to arrive past the
first link. That belief did not hold up when it was checked against the
real window (#90), and the subclass itself caused the defects it then had
to work around: the control lost `WS_TABSTOP` while the subclass moved the
focus mark on Tab, which dropped the links out of the Shift+Tab order, and
a focus mark moved at the wrong moment swallowed the first click on a link,
because the control reports a click only if the link under the button-up
is the one it marks focused. Do not reintroduce it. The footer-link tests
in `settings/window.rs` hold the native behaviour in place.

**Font.** Both dialog fonts (regular, and bold for the section headers) are built in the face
`platform::windows::font::ui_face` answers for the language the window shows; "The face of
translated text" under User-Visible Strings describes that function. The text measurer behind
the planner (`GdiMeasure`) is built for a DPI *and* a language and asks the same function, so a
plan is always measured in the face the window then draws, and the layout gates measure each
language in its own face. Two events rebuild the fonts, through one routine
(`rebuild_fonts`): a DPI change, and a live switch to a language drawn in another face than
the one it replaces. A switch between two languages of one face rebuilds nothing. The routine's
order is load-bearing: the new handles are swapped into the window's state before
`WM_SETFONT` goes to any control (so a paint reentered synchronously from that already sees the
new font handle — the checkbox custom-draw, the combo and the capture fields read the state's
font, not a control's own), and the old handles are freed only after the last control has
moved. Either event then re-measures and relayouts, and re-applies the combo's closed-face
height, which is derived from the font.

**DPI.** The window is created at the DPI of the monitor under the cursor
(`MonitorFromPoint` + `GetDpiForMonitor`, computed before `CreateWindowExW`),
reusing the scale-factor arithmetic `osd.rs` already has. `WM_DPICHANGED`
resizes to Windows' suggested rect, rebuilds both fonts at the new size (see
**Font** above), and relayouts every control from the same baseline table
`create_settings_window` used initially. The window's small and large icons
(title bar, taskbar button, Alt+Tab) are loaded from the embedded application
icon at the system icon sizes for the window's DPI, once at creation and again
on every `WM_DPICHANGED`; a replaced pair is freed only after `WM_SETICON` has
handed the window the new one. A resize inside the handler can move the
window's majority across a monitor boundary and send a nested
`WM_DPICHANGED`. The handler sets it aside and, once its own pass is done,
catches up with the latest one set aside, using that message's DPI and
suggested rect, unless it leads back to the DPI just laid out. It catches up
once at most, so a window resting on the boundary cannot flip between two
DPIs for good; a change still pending after that is logged as a warning and
waits for the next `WM_DPICHANGED`. Known unverified: dragging the window
across two monitors at different DPIs, and with it that catch-up, has not
been exercised on real hardware; `WM_DPICHANGED` has instead been confirmed
through a live per-monitor scale-factor change on a single monitor, which
drives the same handler. Placement centres the window on the *work area*
(`rcWork`, taskbar excluded — the area shell dialogs centre on) of the monitor under the cursor,
clamped so the top-left corner always stays inside it; the clamp's upper
bound is itself floored at the work area's origin, because this window is
tall enough that on a short work area at high DPI (150% on 1920×1080) it can
exceed the work area, and it must then start at the top-left corner rather
than be pushed above or left of the screen.

**Focus save/restore.** A programmatic (non-template) `CreateWindowExW`
window gets none of a real dialog's automatic keyboard-focus bookkeeping: a
modal `MessageBoxW` closing, or Alt+Tab deactivation/reactivation, has
nowhere to hand focus back to except the top-level window itself — which
`IsDialogMessageW`'s Tab handling can then never move focus out of, because
there is no dialog-manager state recording which control had it. This was
found the hard way (focus stranding on the window after a message box
closed) and is now handled by hand: `WM_ACTIVATE` saves the focused child on
deactivate and restores it on reactivate, and `WM_SETFOCUS` self-heals
whenever focus lands on the top level through some other path. Initial focus
goes to the "Start with Windows" checkbox rather than to the Language combo
above it: a drop-down list commits a new selection on a single arrow key or
wheel notch, so focusing it would let one stray keypress pin the UI language
in the config.

**Uncommitted edits on Close.** A value typed into a numeric edit but not yet
committed (no `EN_KILLFOCUS` yet) still survives Close or Esc without an
explicit commit step: `DestroyWindow` moves focus off the focused edit before
tearing the window down, so that edit's `EN_KILLFOCUS` — and the commit it
triggers — is processed before `WM_DESTROY` clears the window state, and so
before `SettingsClosed`. Verified on hardware, but it is a dependency on Windows'
message ordering; should a future build ever deliver `WM_DESTROY` first, the
Close handler would need an explicit commit before posting `WM_CLOSE`.

**Autostart** (`platform/windows/autostart.rs`) is registry-backed, not a
config field: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value
name `darkbright-helper`, is the single source of truth. The checkbox reads
the actual registry state when the dialog opens and writes it directly on
toggle; nothing is mirrored into `config.json`, so there is no second store
to drift. Because the app ships as a portable zip that can be moved or
re-extracted, enabling always rewrites the value with the *current* exe path
(self-healing a stale entry) and clears any `StartupApproved\Run` veto that
Task Manager's Startup tab may have set — Task Manager disables an entry by
writing that separate, undocumented key while leaving `Run` itself in place,
so a Task-Manager-disabled entry reads as enabled here; toggling off and back
on heals it. "Restore defaults" leaves autostart untouched — it is system
integration, not a preference, and silently removing it would surprise. A
failed registry write reverts the checkbox and shows an inline notice.

**Version line.** The footer carries the same build string as the tray's
version row (§13), greyed, in the space left of the buttons. It is the one
control whose caption is not a constant in the layout table — the string only
exists once the build has run — so control creation substitutes it for that
single id, and the planner measures that same string to size its slot. Its
width is no longer a fixed allotment: it is whatever the footer's other
elements (the margins, the two buttons, the gaps between them) leave, and
because the footer's total requirement is one of the inputs to the window's
own width, a long development build string widens the window instead of
being clipped. Re-measured NUL-free at 96 DPI in the dialog font: `v0.10.0`
is 36px, `Close` 35px, `Restore defaults` 84px, and its German translation
`Auf Standard zurücksetzen` 140px. An English release footer needs 264px and
its German counterpart 320px, both under the 400px floor, so the floor
decides the window's width in a released build; a
development build's longer string (`v0.10.0+64.gc4687e5.dirty (dev)`, 165px)
needs 393px, still under the floor. In German, the equivalent development
footer needs 449px, and the window grows to that width — a released build's
shorter string does not, so the two languages need different real widths only
in a development build. For the same reason the layout gate plans every
language twice, with the longest development string and with the shortest
release string (`v1.0.0`): a gate that planned only the development string
would check a wider window than the one users receive, and a translation that
fits only there would pass it.

**A pre-existing overrun, not a new one.** The layout gate that runs in CI
(`settings::plan`'s tests) holds the planned client size under 560×700
logical px across every shipped language and DPI it plans for — a
do-not-get-worse bound, not proof the window fits any given screen. At
today's 654-logical-px baseline, converting a 654px-tall client through
`AdjustWindowRectExForDpi` at 144 DPI (150% scaling) already yields roughly a
1037px-tall outer window against roughly 1008px of usable height on a
1920×1080 monitor's work area at that scaling. That overrun predates this
measured layout and is mitigated, not fixed, by the placement clamp described
above: the window's top-left corner stays pinned inside the work area rather
than being centred off it.

**Module placement.** `src/platform/windows/settings/` is a directory
module: `mod.rs` (module wiring, `pub use` re-exports), `layout.rs`
(declarative control table, the dialog font + DPI geometry, no window logic),
`measure.rs` (the `TextMeasure` port and its GDI implementation — the only
code that touches a device context), `plan.rs` (the planner that turns table
plus measurements into rectangles, and the layout gate), `apply.rs` (puts a
plan onto the live controls and resizes the frame), `window.rs`
(window creation, control wiring, the window procedure), `sink.rs`
(`SettingsSinkImpl`, the messages it posts and who frees their payloads, and
the per-open named `settings` thread with its message loop — a
`thread::Builder`, per the naming rule under Thread Conventions),
`controls.rs` (text and check-state helpers that need no window state),
`capture.rs` (the hotkey-capture control,
its own subclassed window class), `dark.rs` (all dark-mode painting: custom
draw, subclassing, the `WM_CTLCOLOR*` colour table), `guard.rs` (the panic
guard every callback on the thread runs under — see "Panic policy" under
Worker Supervision & State Watchdog). `layout.rs`, `measure.rs`, `plan.rs` and
`apply.rs` import one another in that order (`apply.rs` also `controls.rs`) and
never the window code; the module header in `mod.rs` states the rule. Two
supporting pieces
live outside the directory, alongside the platform module's other
single-file seams: `platform/windows/autostart.rs` and
`platform/windows/config_store.rs` (`WindowsConfigStore`, the `ConfigStore`
implementation above).

### 15. Single-Instance Guard

At most one instance runs per logon session. Startup creates a named mutex **before** spawning any worker thread, window, or hotkey registration; a second launch detects the existing name, shows an informational message box, and exits without side effects (no duplicate tray icon, overlay, or failed hotkey registration). The one thing that precedes even this guard is the read of the OS's UI-language list (`GetUserPreferredUILanguages`), a kernel32 query with no side effects, so that the "already running" box a second instance shows has a language without reading the config file.

**Reserved mutex name (stable contract):**

```
Local\darkbright-helper-single-instance
```

This name is load-bearing for external integrations — e.g. a future autostart/installer feature that needs to ask "is it already running?". Do not rename it.

**Mechanics:**
- The `Local\` prefix scopes the object to the current logon session, so each user (and each RDP session) can run its own instance.
- Detection is existence-based: the mutex is never acquired via a wait. `CreateMutexW` succeeding with last-error `ERROR_ALREADY_EXISTS` signals a second instance.
- The guard holds only a handle; the kernel deletes the named object when the last handle closes, so the name is freed on any exit path — including a crash. There is no stale-lock state to recover from.
- `ERROR_ACCESS_DENIED` (the name exists but is owned by a higher-integrity instance, e.g. one running elevated) is treated as already-running, not as an error.

**Fail-open policy:** any *other* `CreateMutexW` failure logs an error and startup continues **without** the guard. An unexpected guard failure must never block the user's only instance; the worst case is a duplicate instance, not a lockout.

Implementation: `src/platform/windows/single_instance.rs` (RAII `SingleInstance` guard held for the process lifetime), checked at the top of `main()`.

### 16. User-Visible Strings

Every string a user can read lives in one table per language: a `Strings` struct in
`src/core/i18n.rs` with one `&'static str` field per string, one `static` per language in
`src/core/i18n/<tag>.rs` that fills it in, and `strings(Lang)` to pick a table. It sits in
`core/` because the OSD, the tray, the settings window, the controller and
`BrightnessError::user_message` all draw from it, and none of them should own it.

**Why a struct and not a catalog file.** Completeness becomes a compile-time property: adding a
field breaks every language's initializer until it is filled in, and removing one breaks every
reference. A JSON/`.po` catalog would move both failures to runtime. The cost is that a
translation is a Rust file, which is the right trade for a table this size. A unit test
destructures the whole table with no rest pattern and asserts no field is empty, so a field added
without a test entry is a compile error rather than something a reviewer has to notice.

**`TextKey`.** The settings window's control table (`settings/layout.rs`) is a `const`, so it
cannot hold text that depends on the current language. It holds a `TextKey` instead, resolved by
`Strings::get` when a control is created or re-labelled. There is one variant per row of that
table and no others: a new variant fails to compile until it is given a field, so the two cannot
drift apart. The reverse does not hold — a new `Strings` field needs no variant, and breaks only
the language tables that must now fill it in. `TextKey` has no other purpose; everything outside
that `const`, the window title included, reads the field directly.

**What deliberately stays untranslated.** Log messages, so a pasted log is readable by whoever is
diagnosing it, and `Display` on `BrightnessError`, which is the logging representation. Text that
*embeds* such a detail is still the table's job: the rebind failure that reports a registration
error and a failed restore together takes its connective wording from
`hotkey_status_restore_also_failed_fmt`, and only the two embedded details stay English. The
canonical hotkey format (§3) and the log-level tokens (§8), because both round-trip through
`config.json` — the picker's entries and `ParsedHotkey::display_text` are display-only, and the
stored value is resolved from the combo's selected index, never from its text. The rule would
permit a translation in parentheses alongside the token, but the picker shows the bare token in
every language instead: the longest gloss needs roughly twice the combo's width, and widening the
combo would cost the window more room than a diagnostic picker is worth. Config field names,
the product name, and the EDID fallback model name (`"Generic Monitor"`), which is part of a
monitor's identity rather than a caption.

Every `pub` item in `i18n.rs` now has a caller in the binary or the platform layer.

**Choosing the language.** The controller owns the resolved `Lang`, like every other piece of runtime state. At construction it resolves `config.language` (`"system"` or a tag) against the OS preference list that `main.rs` read once through the `LanguageSource` seam (`platform/windows/locale.rs`, `GetUserPreferredUILanguages` with `MUI_LANGUAGE_NAME`; read once because Windows applies a display-language change to running processes only after a sign-out). `Lang::lookup` is RFC 4647 lookup with truncation (`de-AT` → `de`, singleton subtags dropped with their following subtag), English the fallback. Chinese is resolved by script first: a `zh` tag that names no script is given the one its region implies, Traditional (`Hant`) for `TW`, `HK` and `MO` and Simplified (`Hans`) for every other region and for none, so that truncation does not reduce `zh-CN` and `zh-TW` to the same `zh`.

A `SettingChange::Language` re-resolves and, **only if the resolved language changed**, pushes it: `OsdSink::set_language` writes `OsdRenderState.lang` (the OSD's one writer besides `OsdWindow::new`); `SettingsSink::set_language` posts `WM_APP_SETTINGS_LANG`, whose handler relabels every `CONTROLS` entry with a `TextKey`, the title and both pickers, invalidates the capture fields, and rebuilds the window's fonts if the new language is drawn in another face; the tray is not a seam, so `main.rs` diffs `Controller::lang()` each tick like the health warnings and posts `WM_TRAY_LANG` through `TrayStatusHandle::set_language`, which rebuilds the tooltip from the last warnings the tray thread remembers. The menu rebuilds on every open. `WindowState.lang` has exactly two writers, creation (from `SettingsSnapshot.lang`) and that message; a refresh never touches it, so `window_strings()` and the labels cannot disagree. The hotkey thread composes no user-facing text: a failed rebind reports `error` and `restore_error` raw and the controller joins them in its language.

The "already running" box precedes config loading and uses the OS language directly; a fixed choice that differs from the OS does not reach that one box, by design, because a second instance must not read a file the first may be saving.

**The face of translated text.** Which font a language's text is drawn in is decided by one function, `ui_face` in `platform/windows/font.rs`: a language in, a face name out. Three consumers ask it instead of naming a font themselves — the settings window's two fonts, the text measurer behind its layout planner, and the OSD error row — so the layout gates and the OSD width test measure every language in the face it is drawn in. Japanese answers Yu Gothic UI, Korean Malgun Gothic, Simplified Chinese Microsoft YaHei UI, Traditional Chinese Microsoft JhengHei UI and every other shipped language Segoe UI; the function is the one place where a language whose script Segoe UI does not cover names the font Windows uses for its own interface in that language. It sits in the platform layer, not in `core/i18n`, because a face name is a Windows fact and the answer depends on what the machine has installed.

GDI never reports a missing face: it draws the request in a substitute (Arial, measured on a Windows 11 without the face asked for), and a layout measured for one face would then be drawn in another. A language's face is therefore confirmed before it is handed out, and replaced by Segoe UI with a logged warning when the confirmation fails; Segoe UI is the fallback because it carries the system's font-link chain, so text it has no glyphs for is still drawn. The confirmation reads the family names in the realised font's own OpenType `name` table and looks for the requested name among them. It deliberately does not compare `GetTextFaceW`'s answer: on a Windows whose locale matches the font, that call returns the font's localised name (Malgun Gothic's table also names it 맑은 고딕), which a string comparison would take for a substitute on exactly the machines the face is meant for. The answer is resolved once per language and process; only a check GDI could not run at all (no device context, no font) is not kept, so that a passing shortage is not recorded as a missing font. A test asserts that every shipped language's face is realised as requested on the machine running the tests, so a CI runner without a font fails loudly instead of letting the gates measure a substitute.

Two further tests guard a language drawn in a face of its own, whose script the maintainer may not read. Every character of the text the app draws in that face must have a glyph there, so none of it is drawn by font linking in a second font; the tray menu and tooltip, message boxes and the title bar are drawn by Windows in the system's font and are not asked about (Malgun Gothic has no `⚠`, which only the tray menu shows). The Language picker is the deliberate exception among the controls the app draws: every entry is drawn in the face of the language the window is showing, so another language's native name may be completed by font linking (#110). One font per line therefore holds for the app's own text and not for the other languages' names in the picker. Drawing each entry in its own face would take an owner-drawn list with its own dark-mode painting, keyboard handling and accessibility, a cost out of proportion for a list most users open once, and font linking draws real glyphs, never hollow boxes. And every character its table adds to the English one must be encodable in the language's legacy Windows code page (Shift-JIS for Japanese, UHC for Korean, GB2312 for Simplified Chinese, Big5 for Traditional Chinese): Chinese and Japanese share most code points, and a character in its Chinese-only form renders and reads plausibly to anyone who knows neither script, but has no encoding in Shift-JIS. The test catches what a language's code page leaves out, and no more: GB2312 holds kana, for one, so kana in Simplified Chinese text passes it. The characters the English table already uses (`⚠`, `•`, `·`, `—`, `…`) are shared by every table and are not asked about. The first test covers every language whose face is not Segoe UI by itself; the second takes each language's code page from `legacy_code_page` in `platform/windows/font.rs`, and a test requires one for every language with a face of its own.

The OSD's percentage figures and emoji icons keep fixed faces (Segoe UI, Segoe UI Emoji): they are never translated, and their metrics feed the OSD's fixed geometry. The tray menu, the tooltip, the title bar and message boxes are drawn by Windows in the system's own font and are not affected.

**Hotkey display text.** `ParsedHotkey::display_text` renders the settings capture fields (whose window text stays the wire string) and the tray usage rows. Modifiers and the named keys (`Up`, `PageUp`, `Home`, `Delete`, …) come from the table; function keys, `Plus`, `Minus`, letters and digits keep their wire name. German follows the wording Windows uses in accelerator labels and on the German key cap (`Strg+Umschalt+Nach-Oben`). A hand-edited `ctrl+shift+up` therefore displays as `Ctrl+Shift+Up` in English; the stored text is untouched.

**Adding a language.** Add the `Lang` variant with its `tag()` (generic, in BCP-47's canonical
casing: `de`, `zh-Hans`; a test enforces it) and `native_name()`, insert it into `Lang::ALL` in
native-name order (a test enforces the order),
give it an arm in `strings()` and a face in `platform/windows/font.rs` (the match there has no
catch-all, so the compiler asks for one), and put its table in `src/core/i18n/<tag>.rs`. The
face is Segoe UI for any language whose script Segoe UI covers. For one it does not, it is the
font Windows draws its own interface in for that language; the language then also gets its
legacy code page in `legacy_code_page` in the same file's tests (a test asks for one), and CI has to have the font
(the realised-face test fails on a runner without it; install it in the workflow if so). The
compiler lists every field until the table is complete. The file's header records the variant, a glossary of
the core terms, the key-name convention and its source, typography rules and the style
reference, so a later correction can see why a word was chosen. A field that deliberately equals
English is declared for that language in the i18n test module; any other identical field fails
the build as a probable untranslated string. Some slots cannot grow — one-line captions, unit
suffixes, most combo entries, the one-line hotkey status line, the OSD error row and the tray
tooltip — and tests fail when a translation overflows one; the fix there is shorter wording, not
wider geometry. The Language picker is the exception: it carries an authored budget (138px
before the English window widens), and a translation may widen it up to that budget — this
branch moved it from 120px to 129px for exactly that reason.

The shipped tables other than English and German were produced with LLMs and have not been read
by a native speaker. Each went through the same passes: a translation from the English and
German tables and the field doc comments; a blind back-translation into English from the
strings alone, which exposes shifted meaning; an independent review from a native localizer's
point of view, which is the only pass that catches a wrong term or register because a wrong
term can translate back to the right English word; one tie-break where review and translator
disagreed; and a further review of any string shortened to fit a slot. A correction from a
native speaker outranks all of them.

---

## Maintenance Decisions

Deliberate technical positions with no user-visible effect. They are recorded here so they
do not silently drift into something nobody chose.

### `windows` crate version policy

The crate tracks the current minor; patch releases drift freely. Minor and major bumps are
routine maintenance, but a **breaking** release gets its own branch and a full manual
hardware pass — DDC, OSD, overlay, tray, hotkeys, power events — and is never folded in as a
side effect of another change. The mechanics of why this crate sits outside the grouped
Dependabot PR are covered under [Dependencies](#dependencies).

There is no standing revisit interval: re-evaluate whenever upstream ships a breaking
release that touches the API surface this project actually uses.

### Dark menus through undocumented `uxtheme` ordinals

`SetPreferredAppMode`, `AllowDarkModeForWindow`, `FlushMenuThemes` and
`RefreshImmersiveColorPolicyState` are the only way to get a system-drawn Win32
popup menu to follow the light/dark setting. Microsoft exports them from
`uxtheme.dll` by ordinal (135, 133, 136, 104), without names, and documents
none of them. The alternatives were weighed and
rejected: owner-drawing the menu means several hundred lines of GDI that still
misses the rounded corners and backdrop of a system menu, and a custom popup
window means owning keyboard navigation, dismissal and accessibility for six
menu rows.

The exposure is bounded but not eliminated. The ordinals are resolved once,
behind a Windows-build gate (≥ 18362), and every failure — gate,
`LoadLibraryW`, any one `GetProcAddress` — returns the same nothing: the menu
is drawn light, as it was before this existed. No `Result` propagates, no
`HealthWarnings` entry is raised, and no other code path depends on the call
having worked, so an ordinal that is *removed* costs a light menu and a `warn`
line, nothing more.

The residual risk is an ordinal that is *reassigned* rather than removed. The
lookup then succeeds and the process calls a function with the wrong signature,
and no gate can see that coming — the build check has a floor, not a ceiling.
This is not hypothetical: ordinal 135 was `AllowDarkModeForApp(bool)` on
builds 17763–18361 and became `SetPreferredAppMode(PreferredAppMode)` at 18362,
which is why the gate sits at 18362 rather than at the ordinals' first
appearance. That risk is accepted, not engineered away: it is bounded to a
menu that no longer themes correctly in the likely case, and it is the price of
the only mechanism Windows offers.

Revisit when a Windows release changes the ordinals or when a documented API
for menu theming appears. There is no interval to check on — a removed export
now announces itself in the log, and a wrong theme is visible on sight.

### `Owned<T>` for handles the `windows` crate knows how to free

A handle whose type has a `windows::core::Free` impl is held as `windows::core::Owned<T>`
rather than in a hand-rolled `Drop` wrapper: the single-instance mutex (`HANDLE`), the
`SetupAPI` device list and registry key in `src/platform/windows/ddc.rs` (`HDEVINFO`,
`HKEY`) and the settings window's icons (`HICON`, from `load_app_icon`) all do. The ownership claim then lives at the one `unsafe { Owned::new(..) }` call,
which carries the `// SAFETY:` comment a wrapper's `Drop` would otherwise carry.

`SafeHwnd` stays hand-rolled on purpose: `DestroyWindow` is not the `Free` pattern (it is
thread-affine and has a validity check first). See `docs/code-conventions.md` § 3 for the
rule this illustrates.

### Tracking tooltips via `tooltips_class32` do not work

Kept as a negative result: the app has no menu tooltips today, and this is the record of why
a future attempt should not start with the obvious API.

The Win32 tooltip control is unreliable for *tracking tooltips* — manually positioned
tooltips near a popup menu. `TTM_ADDTOOLW` can fail silently, returning 0 with
`GetLastError()` also 0, even with correct parameters. Configurations tried, all failing the
same way: `hwnd` as `HWND_MESSAGE`, as `GetDesktopWindow()`, as the tooltip's own handle, and
as a dedicated invisible `STATIC` window; various combinations of `TTF_TRACK`, `TTF_ABSOLUTE`
and `TTF_IDISHWND`; and a verified-correct `cbSize` (72 bytes on 64-bit).

What works instead is a plain custom popup: a `STATIC`-class window with
`WS_POPUP | WS_BORDER | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`, shown with `ShowWindow` and placed
with `SetWindowPos`. More reliable, and it gives full control over appearance — which a
themed tooltip would not.

### Release profile: size over speed

`[profile.release]` in `Cargo.toml` sets `opt-level = "z"`, `lto = "fat"` and
`codegen-units = 1`. Cargo's defaults — `opt-level = 3`, 16 codegen units, no
LTO — favour raw speed and compile time. The app has almost no CPU-bound code
of its own: GDI draws the OSD, and a DDC write blocks for 40–120 ms in the
hardware. The defaults therefore spent executable size on speed nobody could
observe.

**Size** (rustc 1.99.1, `x86_64-pc-windows-msvc`, C runtime static, the tree
at `12d0197`):

| Profile | Executable | Zipped |
|---------|-----------:|-------:|
| Cargo's defaults | 1,513,984 B | 646,726 B |
| `opt-level = "s"`, fat LTO, 1 codegen unit | 1,110,528 B | 513,640 B |
| `opt-level = "z"`, fat LTO, 1 codegen unit | 1,008,640 B | 477,882 B |

That takes 33 % off, and no single key gets there: on an earlier tree, thin
LTO at `opt-level = 3` saved nothing, fat LTO with one codegen unit about
10 %, and `"s"` without LTO 14 % (the full table is in issue #80). A clean
release build stays near 30 s either way. For scale: the 0.13.0 release
shipped at 2,994,688 B. The step from there to the first row is not the
profile's — it came from storing the interface texts once instead of seven
times and from dropping `env_logger`'s `regex` feature.

**Latency.** `"z"` gets its last 100 KB by switching off loop vectorisation
and inlining far more reluctantly, so it was adopted only after measuring that
it costs nothing a user can feel. Three builds were compared — Cargo's
defaults, `"s"` and `"z"` — over 12 rounds with the build order rotated
(2026-11-28, Windows 11 build 26300, one DDC monitor), timed from the
millisecond timestamps of the file log at `debug` level:

| Measured span | Defaults | `"s"` | `"z"` |
|---------------|---------:|------:|------:|
| Process start → tray icon added (median of 36) | 27.5 ms | 27.6 ms | 27.7 ms |
| Hotkey → OSD updated, first press of a run (mean of 12) | 15.2 ms | 14.6 ms | 14.2 ms |
| Hotkey → OSD updated, later presses (mean of 84) | 2.4 ms | 2.4 ms | 2.4 ms |
| "Settings…" clicked → window shown, first open of a run (mean of 12) | 40.2 ms | 39.9 ms | 40.2 ms |
| "Settings…" clicked → window shown, later opens (mean of 24) | 39.4 ms | 39.2 ms | 39.4 ms |

No difference between two builds exceeds the standard error of that difference
(about 1.0 ms for the first press, 0.1 ms for later presses, 0.3–0.5 ms for
the settings window), and the largest one — 1.0 ms on the first press — has
`"z"` ahead of the defaults.

The start-up row is a median because a few launches of every build stalled,
taking 87–233 ms: two of the default build's 36, one of `"s"`, three of `"z"`.
The time went either before the first line of the file log or into a gap of
105–135 ms right after the first refresh is requested, in which every thread
of the process is silent at once. Computation in the app's own code would hold
up one thread, not all of them, so both point at the loader or the system
rather than at the optimisation level — and three stalls against one or two is
no difference at these counts. Without those launches the means are 27.7, 27.7
and 27.9 ms; with them 33.8, 32.0 and 38.2 ms, each with a standard error of
4–7 ms.

What the spans cover, so the numbers are not read for more than they are:

- *Process start*: a timestamp taken immediately before the process is
  created, until "Tray icon added to notification area".
- *Hotkey*: "Received WM_HOTKEY" on the hotkey thread until the controller has
  finished the adjustment on the main thread, with the OSD's state updated and
  its window shown. The GDI paint that follows is not included. The monitor
  stood at 0 % hardware brightness, so every press took the overlay branch —
  the one with more work on the main thread; the other branch only hands the
  write to the DDC worker.
- *Settings*: "Settings menu item clicked" on the tray thread until "Settings
  window created", which is logged after the window is shown.

**What stays at its default, and why.**

- `panic` stays `unwind`. `panic = "abort"` would take off another 200 KB
  (805,888 B measured), but the panic policy under
  [Worker Supervision & State Watchdog](#12-worker-supervision--state-watchdog)
  depends on a panicking worker thread unwinding: that is how its death is
  noticed and the thread respawned. The settings thread's panic guard depends
  on it too — `catch_unwind` has nothing to catch otherwise. With `abort`, any
  panic anywhere would end the process.
- `strip` is not set. An MSVC release executable carries no symbol table to
  strip — the debug information lives in the `.pdb` beside it — and setting it
  saved 512 bytes.

**Changing it.** A different optimisation level changes all generated code,
including the FFI paths CI cannot exercise. Like a breaking `windows` release,
a profile change therefore takes the full manual pass under
[Integration Testing (Manual)](#integration-testing-manual) on the release
build, plus the import check from [C Runtime](#c-runtime): link-time
optimisation must not change which DLLs the executable imports.

Revisit when the app gains CPU-bound code of its own, such as rendering it does
itself instead of leaving to GDI. Repeat the latency comparison then; `"s"` is
the fallback if `"z"` shows up in it.

---

## Testing

### Unit Tests

`cargo test --locked` runs them; `.github/workflows/ci.yml` is the authority on the full
check set, and `docs/code-conventions.md` §8 covers how the tests themselves are built.

Key test areas:
- **Config validation**: Ensures invalid values are clamped to defaults
- **Brightness calculations**: Tests adjustment logic in `core/brightness.rs`
- **State management**: Tests `MonitorState` transitions
- **Controller orchestration**: `core/controller.rs` drives the optimistic-update, supervision, watchdog, refresh, and ghost-pruning sequences against fakes for all seven seams (`OsdSink`, `OverlaySink`, `DdcPort`, `MonitorLocator`, `SettingsSink`, `HotkeyPort`, `ConfigStore`) — the message-driven control flow is unit-tested on any host, no Windows target or physical monitor required
- **Hardware report**: `core/report.rs` tests the link (encoding, wording, the length budget for any number of monitors); the controller tests cover the request flow — a result fulfils it, a stale one does not, an abort or a failed start falls back to the last pass, a confirmed write does not count as a read, and no serial number reaches the link

### Integration Testing (Manual)

Controller orchestration is unit-tested (see above); what remains hardware-dependent and must be tested manually is DDC/CI I/O against real monitors, the DDC worker's EDID enumeration (including the `enumerated` set and the `unidentified` count it reports), and topology changes:

**Keeping these procedures true.** For DDC, the OSD, the overlay, the tray and power events
these procedures are the whole verification story, because CI cannot run any of them. So
a change to one of those paths updates its procedure in the same PR. In practice that means
the **Expected** line rather than the steps: the steps age slowly — a monitor is still
unplugged by unplugging it — while the expected observation goes stale the moment a log
message or a visible behaviour changes. A procedure whose Expected line no longer matches is
worse than no procedure at all, because it fails on a correct build and teaches whoever runs
it to wave the failure through.

There is deliberately **no record of which procedure last ran against which version**. Such a
note is only ever as good as its upkeep, and a stale one claiming a verification that never
happened would be worse than the silence it replaced — the same failure this document's
freshness rule exists to prevent. The verification history therefore lives in the commit and
release history, not in a table here.

#### Periodic Refresh Test
1. Set `refresh.periodic_seconds` to a low value (e.g., 10) in config
2. Start the application with `RUST_LOG=debug`
3. Change monitor brightness using physical buttons or another app
4. Wait for the periodic interval to elapse
5. **Expected**: Log shows "Periodic refresh triggered" and OSD reflects actual brightness on next adjustment

#### Inactivity Refresh Test
1. Set `refresh.inactivity_seconds` to a low value (e.g., 5) in config
2. Start the application with `RUST_LOG=debug`
3. Adjust brightness, then wait longer than the inactivity threshold
4. Change monitor brightness externally
5. Press hotkey to adjust brightness
6. **Expected**: Log shows "Inactivity refresh triggered" before the adjustment

#### System Resume Test
1. Start the application with `RUST_LOG=debug`
2. Put system to sleep (`Win+X` → Sleep)
3. Wake system
4. **Expected**: Log shows "System resumed from sleep" followed by refresh

#### Overlap Protection Test
1. Set both `periodic_seconds` and `inactivity_seconds` to low values
2. Trigger conditions where multiple refresh triggers fire simultaneously
3. **Expected**: Only one refresh executes (log shows single "Requesting monitor refresh")

#### Held Key Test
1. Set `brightness.step_percent` to 1 in config and start the application with `RUST_LOG=debug`
2. With the monitor at 100 %, hold the brightness-down hotkey until the OSD shows about 10 %, then release it
3. **Expected**: the screen darkens along with the OSD and settles within about half a second of the release, at the value the OSD shows. The log shows "Skipped replaced DDC commands" and neither "DDC set timed out" nor "DDC refresh timed out"
4. If a monitor that refuses DDC/CI writes is at hand, hold the hotkey on it with `osd.timeout_ms` at its default
5. **Expected**: the OSD shows the red error state before it hides, and once the key is released no dimming overlay stays on the screen, however long it was held

#### Live Tray Menu Rows Test
1. Start the application with `RUST_LOG=debug`
2. Open the tray menu and, with it still open, press a brightness hotkey
3. **Expected**: the row follows within ~250 ms and matches the OSD
4. Hold the hotkey through key-repeat
5. **Expected**: the row counts along without flicker; the menu may widen once and
   must not shrink back or jitter
6. Hover a monitor row itself, then press the hotkey while the cursor stays there
7. **Expected**: that row updates and keeps the mouse highlight
8. Hover "Settings" instead, then press the hotkey
9. **Expected**: the highlight stays on "Settings", undisturbed
10. Arrow-key down from the top of the menu — the keyboard selection lands on the
    grayed rows too, only separators are skipped — until it rests on the row of the
    monitor the mouse cursor is on, then press the hotkey
11. **Expected**: the keyboard highlight stays on that row while its text updates
12. Repeat on a dark system theme
13. **Expected**: the updated row keeps the system menu colours
14. With two identical monitors connected, keep the menu open for a minute
15. **Expected**: the `#1` and `#2` rows keep their monitors for the whole session
16. Unplug a monitor while the menu is open
17. **Expected**: rows freeze, "Monitor set changed while the tray menu was open"
    appears in the log, nothing crashes, and the next open is correct
18. With the menu still open, right-click the tray icon a second time
19. **Expected**: nothing breaks; the menu either stays up or reopens. Whichever
    happens is timing-dependent — if the re-entrancy guard fired, the log carries
    "Tray menu already open; ignoring the second open"
20. Close the menu
21. Restart the application with `RUST_LOG=trace`
22. Open the tray menu again and leave it open for a few seconds
23. **Expected**: per-tick `TrayMenuOpening` lines appear in the log, about four
    times a second
24. Close the menu
25. **Expected**: no further `TrayMenuOpening` traffic, and the idle main-loop
    cadence is unchanged

#### Unplug/Replug (Ghost Pruning) Test
1. Set `refresh.periodic_seconds` to a low value (e.g., 10) in config so the 90s absence window is reached quickly
2. Start the application with `RUST_LOG=debug` and **at least two monitors connected** — unplugging the only monitor would empty `enumerated` entirely, which freezes the periodic cadence (see above) before 90 seconds of absence evidence can accumulate; a second monitor must stay enumerable for the whole wait
3. Unplug one monitor (or switch it away on a non-EDID-emulating KVM), leaving the other connected
4. Wait for periodic refreshes to observe the absence continuously for at least 90 seconds
5. **Expected**: Log shows "Pruned monitor absent from topology"; the tray menu no longer lists the monitor; a dimming overlay left active on it, if any, is removed
6. Replug the monitor
7. **Expected**: The monitor reappears with brightness read fresh from hardware and overlay back at 0% — the prior dim level is not restored

#### Monitor Standby Cycle Test
1. Start the application with `RUST_LOG=debug`
2. Put one monitor into standby via its own power button (not system sleep) while others stay awake
3. **Expected**: The monitor's tray row persists — it is still enumerable, just momentarily unreadable — and no ghost pruning occurs
4. Wake the monitor
5. **Expected**: DDC reads resume on the next refresh with no special recovery needed

#### Hardware Report Test
1. Start the application with `RUST_LOG=debug`
2. Tray → "Share monitor feedback on GitHub…"
3. **Expected**: the browser comes to the front with the "Hardware reports" discussion category; the title names the connected monitors and the text has one block per monitor. The log shows "Hardware report requested from tray menu", then "Requesting monitor refresh from DDC worker", then "Hardware report ready"
4. Click the entry, then reopen the menu and click it again before the browser appears (easiest with a monitor whose DDC read retries, so the pass takes longer)
5. **Expected**: a click that lands while a report is still waiting opens no extra tab, and the log shows "Hardware report already waiting; request ignored" for it; a click after the browser opened starts a new report, as intended
6. With at least two monitors connected, unplug one and click the entry again right away
7. **Expected**: the unplugged monitor is not in the report, although its row may stay in the tray menu until it is pruned
8. With as many monitors connected as available, click the entry
9. **Expected**: the browser opens the full prefilled text, and the log line "Opening hardware report in the browser" shows a `length` of at most 2000
10. Switch the language in the settings window and reopen the tray menu
11. **Expected**: the entry is shown in that language
12. Where the hardware allows — a display whose EDID cannot be read, such as some virtual displays — click the entry
13. **Expected**: that display is counted under "more display(s) Windows reports that the app could not identify" and is not listed by name; the log shows "Could not identify display"
14. Do not submit a report from a test run unless it is meant to be posted

#### File Logging Test
1. Set `logging.file_enabled` to `true` in config
2. Start the application (release build — no console needed)
3. **Expected**: `%APPDATA%\BrightnessControl\darkbright.log` starts with a version-stamped "File logging enabled" line, followed by the config-load outcome ("Configuration loaded from file") and, with a deliberately out-of-range value such as `"step_percent": 200` in `config.json`, the corresponding "Invalid config value, using default" line with its `key=value` fields — the value must still fit the field's integer type, see "Invalid Config Handling: Error and Use Default"; a brightness adjustment adds nothing at the default `info` level, its lines are all `debug`; `RUST_LOG` has no effect on the file
4. Tray → "Open Log Folder"
5. **Expected**: Explorer opens the folder containing `config.json` and `darkbright.log`
6. Set `logging.file_level` to `"verbose"` (invalid) and restart
7. **Expected**: An error line reports the invalid value; the file logs at the default `info` level
8. With `file_enabled` still `true`, make the sink unbuildable — e.g. deny your user write access to `%APPDATA%\BrightnessControl`, or hold `darkbright.log` open exclusively from another process — and start a **release** build (no console)
9. **Expected**: The app runs normally and the tray menu opens with a grayed "⚠ File logging failed to start — check the log folder is writable" line; the tray icon stays unbadged (this condition does not mean brightness control is broken); the tooltip reads "darkbright-helper – file logging off"
10. Start normally again with file logging on, delete `darkbright.log` in Explorer while the app runs, then pick another language in the settings window
11. **Expected**: `darkbright.log` is back in the folder and starts with the "UI language changed" line (a recreated file has no version-stamped first line, like a rotated one)

#### Degraded-State Tray Indicator Test
1. Start the application with `RUST_LOG=debug`
2. Force a degraded DDC state (e.g. temporarily lower `HUNG_TIMEOUT_LIMIT`/`SET_TIMEOUT` in a test build and use a monitor/cable that drops DDC, or unplug all DDC-capable monitors and adjust repeatedly until "disabling DDC" is logged)
3. **Expected**: The tray icon gains an amber corner badge; the menu's bottom line shows the running version. The wording depends on which state was reached — check the log line to know which one you provoked:
   - respawn backoff exhausted (`respawn backoff exceeded`): tooltip "darkbright-helper – DDC unavailable", menu line "⚠ DDC unavailable — press a brightness hotkey to retry"
   - unresponsive worker (`DDC worker unresponsive`): tooltip "darkbright-helper – monitor not responding", menu line "⚠ Monitor not responding — restart the app if this persists"
4. Press a brightness hotkey
5. **Expected**: after the *backoff* state, the log shows "Recovering from degraded DDC state" and the icon, tooltip and menu revert. After the *unresponsive* state, the warning deliberately stays — a keypress cannot unstick a blocked call. It clears on its own once the worker answers again ("DDC worker answered again"), on system resume, or if the stuck thread exits ("Unresponsive DDC worker has exited")

#### Tray Icon Interaction Test
1. Start the application with `RUST_LOG=debug`
2. **Expected**: the log shows "Tray icon switched to callback version 4" right after startup
3. Hover the icon
4. **Expected**: the plain tooltip appears ("darkbright-helper", plus any active warnings)
5. Right-click the icon
6. **Expected**: the menu opens once, its bottom edge just above the icon rather than over it; the log shows exactly one "Tray menu requested" for the click, with the pointer's screen coordinates, followed by "Tray icon rectangle" with the icon's bounds. If a monitor sits left of the primary and the taskbar is extended onto it, repeat there: the coordinates are negative and the menu still opens above that icon
7. Left-click the icon
8. **Expected**: the same menu opens once, above the icon; the log shows "Tray icon activated"
9. Press Win+B, move to the icon with the arrow keys (it may sit behind the overflow chevron: Enter on the chevron, then the arrows), press Shift+F10
10. **Expected**: the menu opens entirely above the icon, not at wherever the mouse pointer happens to be, and the arrow keys move through its items; the logged anchor is the centre of the logged icon rectangle. Repeat with the menu key, and with Enter, then Space, on the focused icon: each opens the menu exactly once ("Tray icon activated" for Enter and Space)
11. With a keyboard-opened menu, press Escape
12. **Expected**: the menu closes, the log shows "Keyboard focus returned to the notification area", and the arrow keys move between notification-area icons again
13. Open the menu by right-click and dismiss it by clicking into another application's window
14. **Expected**: the menu closes and the clicked window keeps the keyboard focus — typing goes there; the log shows no "Keyboard focus returned to the notification area"

#### Explorer Restart Test
1. Start the application with `RUST_LOG=debug`
2. Restart Explorer: Task Manager → "Windows Explorer" → Restart
3. **Expected**: within a few seconds the tray icon is back, and the log shows "Tray icon switched to callback version 4" followed by "Taskbar recreated; tray icon restored". Right-click: the menu opens and every entry works. Then Win+B, arrow keys to the icon, Shift+F10: the menu opens there too. Both prove the re-added icon got its protocol version back — without it neither request would arrive
4. Bring a warning about: a badged one as in the Degraded-State Tray Indicator Test, step 2, or a tooltip-only one as in the File Logging Test, step 8. Then restart Explorer again
5. **Expected**: the icon comes back as it was — badged if it was badged — with the same tooltip text, in the UI language currently set
6. Restart Explorer on a delay — Win+R, `cmd /c "timeout /t 8 >nul & taskkill /f /im explorer.exe & start explorer.exe"` — and open the tray menu while the countdown runs. (Task Manager's Restart does not work here: clicking it closes the menu, step 11.)
7. **Expected**: the menu stays open through the restart and stays usable — "Settings" from that same menu opens the window, and the log shows "Taskbar recreated; tray icon restored" between the right-click and the menu item, with no "Tray menu dismissed" in between
8. Change the primary display's scale (Settings → Display → Scale) and back
9. **Expected**: the icon is still there afterwards — exactly one icon, never two. The log shows "Triggering refresh reason=display_change"; on Windows 10 it may also show "Taskbar recreated; tray icon restored" and "Tray icon written by the fallback operation", the case where the icon survived the broadcast. Windows 11 (build 26200) sends no `"TaskbarCreated"` here at all
10. Open the tray menu and click on the desktop beside it
11. **Expected**: the menu closes
12. Quit from the tray menu
13. **Expected**: the icon disappears at once — not only when the mouse next passes over the notification area
14. Start the app again, then run `taskkill /im darkbright-helper.exe` (without `/f`) from a console
15. **Expected**: one call is enough. `taskkill` reports that a termination signal was sent; the log shows "Close request received; shutting down" with `window=osd` (the topmost window, so the one `taskkill` picks), then "Tray icon removed from notification area" before "Sending shutdown command to DDC worker", and the app exits like a Quit, icon gone at once

#### Settings Window Test

The controller's own logic (every `SettingChanged` variant, debounced save timing, rebind success/failure/revert, the capture-suspension reconciliation rules, restore-defaults, the merge-on-external-change save path) is covered by controller unit tests against fake seams, the footer links' click, keyboard and focus behaviour by tests in `settings/window.rs` that drive a real `SysLink` in a window that is never shown, its keys routed through `IsDialogMessageW`, and how the settings thread opens, publishes, refreshes and closes its window by tests in `settings/sink.rs` that run the real window, never shown either: a second `open` leaves one window, a `refresh`, a hotkey error and a notice arrive in its controls, the two resync checkboxes show and post the right seconds when they are switched off and on, and a key bound on its own leaves its notice on the status line, in a notice's colour, until the next capture or "Restore defaults", which leaves an error alone. What remains — real window behaviour, real theming, real hardware timing — is manual, carried over from the settings-window design spec's Testing section:

- Live light/dark switch with the dialog open
- Dragging across monitors with different DPI
- Hotkey capture, including a conflicting global hotkey, and `F13` on its own (simulate the key press if the keyboard has no such key)
- `F5` on its own in a hotkey field: it is accepted, and the status line says in grey that other programs no longer receive the key. Press F5 in a program that uses it (a browser reloads the page): the brightness changes and the program does nothing. Click the same hotkey field: the notice is gone. Press `F5` again, then click Restore defaults and answer OK: the notice goes with the binding. An error on that line (bind a combination another program owns) stays through Restore defaults
- Rebinding repeatedly within a minute (the crash-loop gate must stay untouched)
- Rebinding one action while the other keeps its combination
- Rebind → kill the hotkey thread → verify the *new* binding survives the respawn
- Open Settings on a monitor at 0% with the full black overlay (window must be visible above it) and then dim further (window must stay on top — the overlay re-asserts `HWND_TOPMOST` on every update)
- Leave capture mode by every path (complete, Esc, click elsewhere, close the window) and verify hotkeys work again each time
- Dragging the settings title bar during a refresh (main loop must be unaffected — own thread)
- Autostart registry entry appears/disappears
- Logging restart hint
- Both footer links: open the window fresh from the tray menu and click one link once — the first click must open its target. Close the window and repeat for the other link (a click on either link gives the pair keyboard focus, which would hide a swallowed first click on the other). Then, by keyboard: Tab from the control above lands on "Open config file" and a second Tab on "Open log folder"; Shift+Tab goes back from the second link to the first, and Shift+Tab from "Restore defaults" lands on the first link, not the second. Exactly one link shows a focus rectangle while the keyboard is on the pair — the first one too, and never both — and Enter opens the link that has it, also right after a mouse click moved it to the other one

#### Settings Window Panic Test

The tests in `settings/sink.rs` run the real settings window on a thread of its own, hidden, and make its window procedure panic: during a hotkey capture, and during creation both inside a callback and outside one. Each time the thread ends, the controller is sent `SettingsClosed` exactly once — with no `HotkeyCaptureEnded` before it after the capture — and the handle slot can be claimed again; what the controller does with that report while a capture is open, resuming the hotkeys, is covered by its own tests. That leaves this procedure with what a hidden window in a test build cannot show: the window closing in front of the user, a panic in the capture control's own procedure, the app's real hotkeys answering afterwards, Settings reopening from the tray menu, and the release profile still unwinding (run it once with `cargo run --release` and file logging at `debug` after a change to `[profile.release]`). It is due after a change to `settings/guard.rs`, to the thread's teardown in `settings/sink.rs` or to that profile, not on every pass.

1. In a throwaway build, make a settings handler panic: add `panic!("deliberate");` as the first statement of `handle_capture_keydown` in `settings/capture.rs`. Start it with `RUST_LOG=debug`
2. Open Settings from the tray, click the "Brightness up" hotkey field so that it shows the capture prompt (the hotkeys are suspended from here on), and press a letter key
3. **Expected**: the settings window closes at once and the app keeps running — the tray icon stays. The log shows "Thread panicked" with `payload=deliberate`, `thread=settings` and a location in `capture.rs`, then "Closing the settings window: one of its handlers panicked" and "Settings window message loop ended"
4. Press a brightness hotkey
5. **Expected**: the OSD appears — the hotkeys work again, although the capture never ended on its own
6. Open Settings from the tray again
7. **Expected**: a new window opens and works normally until the panic is provoked again

#### Language Switching Test

- On a German Windows with no `language` in the config: first start shows the German tray tooltip/menu, settings window, and OSD error row (unplug a monitor's DDC or set an impossible value to provoke one).
- Settings → Language: pick "English": every label, the title, both pickers and both hotkey fields relabel without the window moving; pick "Systemstandard" again: back to German; pick "Deutsch" on a German OS: nothing relabels, `config.json` still gains `"language": "de"`.
- With the window open in German, hover the tray icon: tooltip German; open the menu: German rows with `Strg+Umschalt+Nach-Oben`.
- Restore Defaults with a fixed English choice on a German OS: the window relabels to German after the values reset.
- Start a second instance: the "already running" box is in the OS language regardless of the config's choice.
- Hand-edit `"language": "th"`, restart: the log shows the `Unparseable` repair, the UI follows the OS.
- Cycle Settings → Language through every language. For each: no label shows a hollow box for a missing glyph, and no diacritic is clipped at the top of its control (Vietnamese has the tallest stacks); click a hotkey field, press Shift+A, and read the rejection on the status line in full; press Esc; open the tray menu; click Restore defaults and answer Cancel. Where the OSD error row can be provoked (a monitor that refuses DDC/CI), check it too in each language for clipped diacritics (Vietnamese) and complete Cyrillic and Greek text (Russian, Ukrainian, Greek). Note any text that ends in an ellipsis or is cut.
- Japanese, Simplified Chinese, Traditional Chinese and Korean are drawn in a face of their own (Yu Gothic UI, Microsoft YaHei UI, Microsoft JhengHei UI, Malgun Gothic; see "The face of translated text"). Switch the open window between each of them and English, and between Simplified Chinese and Japanese: the font changes together with the text in every control, and the window re-measures without moving. Check each of them in the light and the dark theme at 100 % and every further scale the display offers, Simplified Chinese at 100 % most closely (its line is the tallest there): no hollow box, no line clipped at the top or bottom, every line in one font, neither hint starting a line with a closing punctuation mark (such as `、` `。` `，` `)`), no Korean hint line ending inside a word (they break at spaces only), and the version line shown in full through its `(dev)` suffix after each switch (a control widened by the new face once kept its old pixels there).
- Open the Language picker in each of the five faces (Segoe UI and the four above): all names render as real characters and none is cut. A name with characters the running face lacks (for example the Vietnamese diacritics in every CJK face, all Cyrillic in Microsoft JhengHei UI, Hangul outside Malgun Gothic) is completed by Windows' font linking in a second font; that mix is known (#110), a hollow box is not.
- In Traditional Chinese the underline of the two links (開啟設定檔 · 開啟記錄資料夾) runs through the bottom strokes of characters such as 檔, 錄 and 夾 rather than below them. The link control puts it where Microsoft JhengHei UI's metrics say; that is accepted (#112), not a finding.
- The tray menu, the tooltip, the title bar and message boxes are drawn by Windows in the system's font, not in the language's face. On a Windows whose display language is the chosen one they look like the rest of Windows. With a fixed choice that differs from the OS language (Korean on a German Windows, say) their CJK text comes from the system's font-link chain and may differ in weight from the settings window; that is expected, not a bug. Check that they are translated and that the tray rows show the language's key names.
- For these four languages, most of the checks above are run as an agent-driven screenshot pass against a development build under an isolated config (#100 for Japanese, #104 for Korean and both Chinese variants): the settings window per language, theme and scale; the picker; the font on a live switch; a Shift+A rejection on the status line; a long binding such as `Ctrl+Alt+Shift+Backspace` in a capture field; the tray menu. Left to a human eye: the OSD error row and a degraded tooltip, which need a monitor that refuses DDC/CI or a failing subsystem; the surfaces Windows draws on a Windows whose display language is one of the four; and whether the text reads naturally to a native speaker.
- Click a hotkey field, press Shift+A to show its rejection, then switch Settings → Language before it clears: the rejection reappears in the new language — never left showing the language it was first shown in. Then click the hotkey field again, press F5 for the notice of a key bound on its own, and switch once more: the notice follows too, and stays grey.
- Note any German label that still truncates: with the measured layout described in §14 in place, truncation here points at a bug in the planner or in one of `CONTROLS`' authored floors, not at a width that needs enlarging by hand.

#### Measured Layout at High DPI (German) Test

Uses the same installed-instance swap the other manual procedures in this section rely on: stop any installed copy first (the single-instance guard, §15, would otherwise reject the dev build) and restore it afterward.

1. Set Windows to German, then open the settings window at each of 100%, 150% and 200% display scaling in turn (Settings → System → Display → Scale).
2. **Expected** at every scaling: the version line renders in full in a development build, without being cut off; "Auf Standard zurücksetzen" is fully legible; the log-writing checkbox ("Protokolldatei schreiben") and its level label ("Stufe:") do not overlap.
3. With the window open, switch Settings → Language between "Deutsch" and "English" repeatedly.
   **Expected**: the window resizes to fit each language without moving from its current screen position, and no stale pixels from the previous layout remain visible.
4. Drag the settings window across two monitors set to different DPI scalings, and trigger a further scaling change on one of them while the window straddles the boundary.
   **Expected** (known, accepted): the new layout applies only on the DPI-change event that follows, not continuously while the window straddles both monitors. Once the window is still, its layout matches the DPI of the monitor holding most of it, also when that monitor changed during the handler's own resize (#107; with `RUST_LOG=debug` the log shows "Settings window missed a DPI change" when it catches up). Only after the warning "Settings window DPI still changing" may the layout lag until the next DPI change.
5. Repeat step 1 in German with a release-shaped version string: a build made from a clean checkout of a release tag — no commits ahead of it and no uncommitted changes, so `git describe` reports exactly the tag and `core::version::version_string()` (`src/core/version.rs`, fed by `build.rs`) returns the bare package version rather than the longer `+N.gHASH[.dirty] (dev)` form a development tree produces.
   **Expected**: this is the geometry users actually receive. A development build's longer version string needs more width in German (449px, per §14) than a release string does — wide enough on its own to move the window off its 400px floor — so a pass that only ever exercises a development build would miss that most users see the narrower, floor-width window.

---
