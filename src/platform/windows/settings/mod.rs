//! Windows settings dialog window.
//!
//! The window runs on its own thread with its own `GetMessageW` loop —
//! load-bearing, not stylistic. Dragging the title bar or opening an edit's
//! context menu enters an OS-internal modal loop that does not return until
//! the interaction ends; on the main thread that would stall controller
//! ticks and watchdogs long enough to trip the refresh watchdog. The thread
//! is spawned per open and exits when the window closes — there is no
//! long-lived idle thread and no supervision, matching how rarely this
//! window is used.
//!
//! Every group box the design mockup shows was replaced with a bold
//! `STATIC` label plus an `SS_ETCHEDHORZ` separator: a dark-mode spike
//! (see the module history) measured `BS_GROUPBOX`'s frame and caption as
//! unreadable in dark mode, while a plain `STATIC` takes the light text
//! colour correctly. That also removes any z-order constraint between
//! frames and their contents — creation order here is simply visual and
//! tab order.
//!
//! Control wiring is instant-apply (see [`window`]'s "Control Wiring"
//! section) including hotkey capture (see [`capture`]). Declarative layout
//! data and geometry (control ids, styles, the [`layout::CONTROLS`] table,
//! the dialog font, DPI scaling, window placement) lives in [`layout`]; every
//! text and system-metric measurement the layout needs — the only code here
//! that touches a device context — lives in [`measure`]; [`plan`] turns the
//! table plus those measurements into positioned rectangles, and [`apply`]
//! puts a plan onto the live controls; the hotkey capture control is its own
//! self-contained window class in [`capture`]; every control's dark-mode
//! painting (custom draw, window subclassing, the `WM_CTLCOLOR*` colour
//! table) lives in [`dark`]; the panic guard all five callbacks run under —
//! a panic in one closes the window instead of aborting the app — lives in
//! [`guard`]; how the controller's thread reaches the window — the
//! `SettingsSink` seam, the messages posted across, who frees their payloads,
//! and the thread with its message loop — lives in [`sink`]; text and
//! check-state helpers that need no window state live in [`controls`];
//! everything else — window creation, control wiring and the window
//! procedure — lives in [`window`].
//!
//! Imports run one way through the layout files: [`layout`] names none of its
//! siblings, [`measure`] only [`layout`], [`plan`] only those two, and
//! [`apply`] those three plus [`controls`]. The planner can therefore be
//! read, and its CI layout gate changed, without the window code; a new
//! import from [`window`], [`dark`] or [`capture`] into one of them gives
//! that up. [`sink`] and [`window`] import each other on purpose: the thread
//! in one creates the window in the other, whose procedure takes its
//! payloads back from the first.

mod apply;
mod capture;
mod controls;
mod dark;
mod guard;
mod layout;
mod measure;
mod plan;
mod sink;
mod window;

pub use sink::SettingsSinkImpl;
