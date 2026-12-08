//! How the controller's thread talks to the settings thread: the
//! [`SettingsSinkImpl`] the controller holds, the handle slot the two threads
//! share, the `WM_APP_SETTINGS_*` messages posted to the window, and the
//! thread that runs it.
//!
//! **Who frees a posted payload.** `WM_APP_SETTINGS_REFRESH` carries a
//! `Box<SettingsSnapshot>` in `lparam`, `WM_APP_SETTINGS_HK_ERROR` and
//! `WM_APP_SETTINGS_HK_NOTICE` a `Box<String>`. `post_boxed` leaks the box
//! into the message, and exactly one of three mutually exclusive places takes
//! it back, each through `reclaim`:
//!
//! - the window procedure, for a message delivered to it
//!   ([`delivered_snapshot`], [`delivered_status_text`]);
//! - `post_boxed` itself, when the post fails — which every post to a window
//!   that is already gone does, there and then, rather than surfacing later
//!   as a dropped message;
//! - [`drain_pending_payload_messages`], for a message it removed from the
//!   queue, which is therefore never delivered. This one is depth on top of
//!   the other two, not a path they rely on.
//!
//! No payload is freed twice. One can be leaked, after a callback panicked:
//! the guard then answers every message with the default procedure, so a
//! payload message that a nested modal loop still dispatches before the
//! thread's own loop ends reaches none of the three.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetMessageW, IsDialogMessageW, MSG, PM_REMOVE, PeekMessageW,
    PostMessageW, TranslateMessage, WM_APP,
};

use crate::core::controller::SettingsSink;
use crate::core::i18n::Lang;
use crate::core::state::{BrightnessMessage, SettingsSnapshot};

use super::super::{hwnd_from_isize, hwnd_to_isize};
use super::guard;
use super::window::{create_settings_window, release_window_state};

// ─────────────────────────────────────────────────────────────────────────────
// Posted Messages
// ─────────────────────────────────────────────────────────────────────────────

/// Re-populate every control from a fresh `Box<SettingsSnapshot>` carried in
/// `lparam`.
pub(super) const WM_APP_SETTINGS_REFRESH: u32 = WM_APP + 1;
/// Bring the window to the foreground; no payload.
pub(super) const WM_APP_SETTINGS_FOCUS: u32 = WM_APP + 2;
/// Show a hotkey registration error, a `Box<String>` carried in `lparam`.
pub(super) const WM_APP_SETTINGS_HK_ERROR: u32 = WM_APP + 3;
/// Show a non-error hotkey notice, a `Box<String>` carried in `lparam`.
pub(super) const WM_APP_SETTINGS_HK_NOTICE: u32 = WM_APP + 4;
/// Re-assert `HWND_TOPMOST`; no payload.
pub(super) const WM_APP_SETTINGS_TOPMOST: u32 = WM_APP + 5;
/// UI language changed: relabel every control. `wparam` is the language's
/// index in `Lang::ALL`; no heap payload.
pub(super) const WM_APP_SETTINGS_LANG: u32 = WM_APP + 6;

// These six must stay one contiguous, ordered range with REFRESH lowest and
// LANG highest: `drain_pending_payload_messages` reclaims the leaked
// `Box` payloads by filtering `PeekMessageW` on exactly that span, so a
// constant added outside it would never be drained and its payload would
// leak. Adding a seventh message means extending the range here, deliberately.
const _: () = {
    assert!(WM_APP_SETTINGS_REFRESH < WM_APP_SETTINGS_FOCUS);
    assert!(WM_APP_SETTINGS_FOCUS < WM_APP_SETTINGS_HK_ERROR);
    assert!(WM_APP_SETTINGS_HK_ERROR < WM_APP_SETTINGS_HK_NOTICE);
    assert!(WM_APP_SETTINGS_HK_NOTICE < WM_APP_SETTINGS_TOPMOST);
    assert!(WM_APP_SETTINGS_TOPMOST < WM_APP_SETTINGS_LANG);
    assert!(WM_APP_SETTINGS_LANG - WM_APP_SETTINGS_REFRESH == 5);
};

// ─────────────────────────────────────────────────────────────────────────────
// Sink
// ─────────────────────────────────────────────────────────────────────────────

/// Sentinel for [`SettingsSinkImpl::hwnd`] while a window is being created:
/// claimed (via `compare_exchange` from `0`) but not yet a real handle. A
/// second `open()` landing in that window must neither spawn a competing
/// thread (there would then be two windows and only one slot) nor try to
/// focus a window that does not exist yet — it sees this value and no-ops.
const OPENING: isize = -1;

/// One activation's hold on the sink's handle slot, from the [`OPENING`]
/// claim until its window is gone. Letting go frees the slot and reports
/// `SettingsClosed`, and `Drop` does it on every way out the settings thread
/// has — a spawn that failed, a creation that failed or panicked, a closed
/// window. Without both, Settings stays unopenable and the controller keeps
/// believing a window is open.
struct SlotClaim {
    tx: Sender<BrightnessMessage>,
    slot: Arc<AtomicIsize>,
    /// Set by the first [`Self::release`], so a claim taken after it is never
    /// cleared by this one.
    released: Cell<bool>,
}

impl SlotClaim {
    /// Claims an empty slot. `Err` carries what the slot holds instead:
    /// [`OPENING`], or the handle of the window that is already open.
    fn take(
        tx: &Sender<BrightnessMessage>,
        slot: &Arc<AtomicIsize>,
    ) -> std::result::Result<Self, isize> {
        slot.compare_exchange(0, OPENING, Ordering::SeqCst, Ordering::SeqCst)?;
        Ok(Self {
            tx: tx.clone(),
            slot: Arc::clone(slot),
            released: Cell::new(false),
        })
    }

    /// Replaces [`OPENING`] with the created window, which the sink can post
    /// to from here on.
    fn publish(&self, hwnd: HWND) {
        self.slot.store(hwnd_to_isize(hwnd), Ordering::SeqCst);
    }

    /// Frees the slot and reports the window closed; a second call does
    /// nothing.
    fn release(&self) {
        if self.released.replace(true) {
            return;
        }
        self.slot.store(0, Ordering::SeqCst);
        if let Err(e) = self.tx.send(BrightnessMessage::SettingsClosed) {
            log::warn!(error:% = e; "Failed to send SettingsClosed (controller channel closed?)");
        }
    }
}

impl Drop for SlotClaim {
    fn drop(&mut self) {
        self.release();
    }
}

/// [`SettingsSink`] backed by a real Win32 window on its own thread.
///
/// `hwnd` is `0` when no window is open, [`OPENING`] while one is being
/// created, otherwise the real `HWND`. It crosses the thread boundary as an
/// `AtomicIsize` rather than a raw `HWND` because `HWND` is a pointer type
/// and not `Send`/`Sync` — the same seam shape `TrayStatusHandle` uses for
/// the tray window's handle. The slot is claimed ([`SlotClaim`]) in `open()`
/// *before* spawning, not written after the window finishes
/// creating: creation is not instant (class registration, 45 child
/// `CreateWindowExW` calls, two fonts, layout, population), and a second
/// activation landing inside that window would otherwise see the slot still
/// at `0` and spawn a duplicate window/thread.
pub struct SettingsSinkImpl {
    tx: Sender<BrightnessMessage>,
    hwnd: Arc<AtomicIsize>,
}

impl SettingsSinkImpl {
    /// Creates a sink with no window open yet.
    #[must_use]
    pub fn new(tx: Sender<BrightnessMessage>) -> Self {
        Self {
            tx,
            hwnd: Arc::new(AtomicIsize::new(0)),
        }
    }

    /// The open window's `HWND`, if one exists and isn't still [`OPENING`].
    fn target_hwnd(&self) -> Option<HWND> {
        let raw = self.hwnd.load(Ordering::SeqCst);
        (raw != 0 && raw != OPENING).then(|| hwnd_from_isize(raw))
    }

    /// Posts a payload-free message. Fails harmlessly (logged at debug) once
    /// the window is gone, matching `TrayStatusHandle::notify`.
    fn post_simple(&self, msg: u32, wparam: WPARAM) {
        let Some(hwnd) = self.target_hwnd() else {
            return;
        };
        // SAFETY: `hwnd` was reconstituted from the `AtomicIsize` the
        // settings thread stored, so this posts to another thread's window.
        // `PostMessageW` is one of the few window APIs documented as callable
        // from any thread, and it fails cleanly rather than misbehaving if
        // that window has since been destroyed — which is the whole reason
        // the handle may cross the boundary as a bare `isize` at all.
        unsafe {
            if let Err(e) = PostMessageW(Some(hwnd), msg, wparam, LPARAM(0)) {
                log::debug!(error:% = e; "Settings window post failed (window gone?)");
            }
        }
    }

    /// Posts a message whose `lparam` hands ownership of a heap value to the
    /// settings window thread; the module doc says who frees it.
    ///
    /// `T` must be the type the receiver reclaims for `msg`, which the
    /// per-message-id call sites are responsible for.
    fn post_boxed<T>(&self, msg: u32, value: T) {
        let Some(hwnd) = self.target_hwnd() else {
            return;
        };
        let ptr = Box::into_raw(Box::new(value));
        let lparam = LPARAM(ptr.expose_provenance().cast_signed());
        // SAFETY: cross-thread `PostMessageW` as in [`Self::post_simple`].
        let posted = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), lparam) };
        if let Err(e) = posted {
            log::debug!(error:% = e; "Settings window post failed (window gone?)");
            // SAFETY: the failed-post reclaim. The message never entered the
            // queue, so nothing else will ever see this pointer.
            drop(unsafe { reclaim::<T>(lparam) });
        }
    }
}

impl SettingsSink for SettingsSinkImpl {
    fn open(&mut self, snapshot: &SettingsSnapshot) {
        match SlotClaim::take(&self.tx, &self.hwnd) {
            Ok(claim) => {
                let snapshot = snapshot.clone();
                let spawned = std::thread::Builder::new()
                    .name("settings".to_string())
                    .spawn(move || run_settings_window(&claim, &snapshot));
                if let Err(e) = spawned {
                    // Nothing to release here: the closure was dropped with
                    // the failed spawn, and the claim inside it with it.
                    log::error!(error:% = e; "Failed to spawn settings window thread");
                }
            }
            Err(OPENING) => {
                log::debug!(
                    "Settings window is already being created; ignoring a duplicate activation"
                );
            }
            Err(raw) => {
                let hwnd = hwnd_from_isize(raw);
                unsafe {
                    if let Err(e) =
                        PostMessageW(Some(hwnd), WM_APP_SETTINGS_FOCUS, WPARAM(0), LPARAM(0))
                    {
                        log::debug!(error:% = e; "Focus post failed (settings window gone?)");
                    }
                }
            }
        }
    }

    fn refresh(&mut self, snapshot: &SettingsSnapshot) {
        self.post_boxed(WM_APP_SETTINGS_REFRESH, snapshot.clone());
    }

    fn hotkey_error(&mut self, message: &str) {
        self.post_boxed(WM_APP_SETTINGS_HK_ERROR, message.to_string());
    }

    fn hotkey_notice(&mut self, message: &str) {
        self.post_boxed(WM_APP_SETTINGS_HK_NOTICE, message.to_string());
    }

    fn assert_topmost(&mut self) {
        self.post_simple(WM_APP_SETTINGS_TOPMOST, WPARAM(0));
    }

    fn set_language(&mut self, lang: Lang) {
        self.post_simple(WM_APP_SETTINGS_LANG, WPARAM(lang.index()));
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Receiving Side
// ─────────────────────────────────────────────────────────────────────────────

/// Takes back the value `post_boxed` leaked into `lparam`.
///
/// # Safety
///
/// `lparam` must be one `post_boxed::<T>` built, `T` being the type its
/// message id carries, and the caller must be the one place of the three in
/// the module doc that owns the payload now, so that this runs once for it.
unsafe fn reclaim<T>(lparam: LPARAM) -> T {
    let ptr: *mut T = std::ptr::with_exposed_provenance_mut(lparam.0.cast_unsigned());
    // SAFETY: the contract above.
    *unsafe { Box::from_raw(ptr) }
}

/// The snapshot a `WM_APP_SETTINGS_REFRESH` carries, for the window procedure
/// that was handed the message.
///
/// # Safety
///
/// `lparam` must be that of a delivered `WM_APP_SETTINGS_REFRESH`, and this
/// the only call for it.
pub(super) unsafe fn delivered_snapshot(lparam: LPARAM) -> SettingsSnapshot {
    // SAFETY: the delivery reclaim, under the contract above.
    unsafe { reclaim(lparam) }
}

/// The text a `WM_APP_SETTINGS_HK_ERROR` or `WM_APP_SETTINGS_HK_NOTICE`
/// carries, for the window procedure that was handed the message.
///
/// # Safety
///
/// `lparam` must be that of a delivered message of one of those two ids, and
/// this the only call for it.
pub(super) unsafe fn delivered_status_text(lparam: LPARAM) -> String {
    // SAFETY: the delivery reclaim, as in `delivered_snapshot`.
    unsafe { reclaim(lparam) }
}

/// Defensive backstop for `WM_APP_SETTINGS_*` payload messages still
/// carrying a `Box` for `hwnd`, walked after the message loop has ended.
///
/// In practice this never finds anything to reclaim: `PostQuitMessage`
/// only yields `WM_QUIT` once the rest of the thread's queue is otherwise
/// empty, so every message posted to `hwnd` — payload messages included —
/// is always retrieved and dispatched by the loop's own `GetMessageW`/
/// `DispatchMessageW` cycling *before* `WM_QUIT` can ever surface. A post
/// attempted after the window is already gone fails at `PostMessageW`
/// itself and is reclaimed immediately in [`SettingsSinkImpl::post_boxed`],
/// not here. This walk exists as depth against that queue-ordering
/// guarantee, not because it is known to run against a live message.
fn drain_pending_payload_messages(hwnd: HWND) {
    let mut msg = MSG::default();
    while unsafe {
        PeekMessageW(
            &raw mut msg,
            Some(hwnd),
            WM_APP_SETTINGS_REFRESH,
            WM_APP_SETTINGS_LANG,
            PM_REMOVE,
        )
    }
    .as_bool()
    {
        match msg.message {
            // SAFETY (both arms): the drain reclaim. `PeekMessageW` removed
            // these messages from the queue, so their wndproc arms will never
            // run, and the message id fixes each payload's type.
            WM_APP_SETTINGS_REFRESH => {
                drop(unsafe { reclaim::<SettingsSnapshot>(msg.lParam) });
            }
            WM_APP_SETTINGS_HK_ERROR | WM_APP_SETTINGS_HK_NOTICE => {
                drop(unsafe { reclaim::<String>(msg.lParam) });
            }
            // WM_APP_SETTINGS_FOCUS / _TOPMOST / _LANG carry no payload;
            // PeekMessageW's range just happens to include them.
            _ => {}
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Settings Thread
// ─────────────────────────────────────────────────────────────────────────────

/// Takes down a window after one of its callbacks panicked. Every callback
/// has answered with the default procedure since then, so `WM_DESTROY` no
/// longer reaches `window::handle_destroy` and this does that work in its
/// place.
fn abandon_window(hwnd: HWND, claim: &SlotClaim) {
    log::error!("Closing the settings window: one of its handlers panicked");
    // First, so nothing more is posted to a window on its way out — and so
    // hotkeys an open capture field had suspended come back without waiting.
    claim.release();
    // Before `DestroyWindow`, which discards what is still queued for the
    // window without freeing a payload.
    drain_pending_payload_messages(hwnd);
    // Before `DestroyWindow` as well: the class background can only be put
    // back through a live window.
    release_window_state();
    // SAFETY: this thread created `hwnd`, and only the creating thread may
    // destroy a window. If a close was already under way when the panic
    // struck, the handle is stale by now and the call fails without harm.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// Runs the settings window on the calling thread: creates it, publishes its
/// `HWND` through `claim`, then pumps messages until the window closes or a
/// callback panics. Spawned fresh by [`SettingsSinkImpl::open`] per
/// activation; the thread ends when this returns or unwinds, and dropping
/// `claim` then tells the controller.
fn run_settings_window(claim: &SlotClaim, snapshot: &SettingsSnapshot) {
    let hwnd = match create_settings_window(&claim.tx, snapshot) {
        Ok(hwnd) => hwnd,
        Err(e) => {
            log::error!(error:% = e; "Failed to create settings window");
            return;
        }
    };

    claim.publish(hwnd);
    log::debug!("Settings window created");

    let mut msg = MSG::default();
    // The guard is checked before the first message too: creation runs the
    // controls' callbacks, and one of those may already have panicked.
    while !guard::tripped() && unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        if unsafe { IsDialogMessageW(hwnd, &raw const msg) }.as_bool() {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }

    if guard::tripped() {
        abandon_window(hwnd, claim);
    } else {
        drain_pending_payload_messages(hwnd);
    }
    log::debug!("Settings window message loop ended");
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Receiver, channel};

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, HWND_MESSAGE, PM_NOREMOVE, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    use windows::core::{PCWSTR, w};

    use super::*;

    struct Slot {
        tx: Sender<BrightnessMessage>,
        messages: Receiver<BrightnessMessage>,
        value: Arc<AtomicIsize>,
    }

    impl Slot {
        fn empty() -> Self {
            let (tx, messages) = channel();
            Self {
                tx,
                messages,
                value: Arc::new(AtomicIsize::new(0)),
            }
        }

        fn claim(&self) -> std::result::Result<SlotClaim, isize> {
            SlotClaim::take(&self.tx, &self.value)
        }

        fn value(&self) -> isize {
            self.value.load(Ordering::SeqCst)
        }

        fn closed_reports(&self) -> usize {
            self.messages
                .try_iter()
                .filter(|message| matches!(message, BrightnessMessage::SettingsClosed))
                .count()
        }
    }

    #[test]
    fn a_claim_marks_the_slot_as_opening_and_refuses_a_second_one() {
        let slot = Slot::empty();
        let _claim = slot.claim().expect("an empty slot can be claimed");

        assert_eq!(slot.value(), OPENING);
        assert_eq!(slot.claim().err(), Some(OPENING));
        assert_eq!(slot.closed_reports(), 0);
    }

    #[test]
    fn a_second_activation_finds_the_window_a_claim_published() {
        let slot = Slot::empty();
        let claim = slot.claim().expect("an empty slot can be claimed");

        claim.publish(hwnd_from_isize(0x1234));

        assert_eq!(slot.claim().err(), Some(0x1234));
    }

    #[test]
    fn dropping_a_claim_frees_the_slot_and_reports_the_window_closed() {
        let slot = Slot::empty();
        let claim = slot.claim().expect("an empty slot can be claimed");
        claim.publish(hwnd_from_isize(0x1234));

        drop(claim);

        assert_eq!(slot.value(), 0);
        assert_eq!(slot.closed_reports(), 1);
    }

    #[test]
    fn a_panic_unwinding_past_a_claim_frees_the_slot_and_reports_the_window_closed() {
        let slot = Slot::empty();
        let claim = slot.claim().expect("an empty slot can be claimed");

        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _claim = claim;
            panic!("window creation bug");
        }));

        assert!(unwound.is_err());
        assert_eq!(slot.value(), 0);
        assert_eq!(slot.closed_reports(), 1);
    }

    #[test]
    fn a_claim_released_early_does_not_report_or_free_again_when_dropped() {
        let slot = Slot::empty();
        let claim = slot.claim().expect("an empty slot can be claimed");
        claim.publish(hwnd_from_isize(0x1234));
        claim.release();
        let _newer = slot.claim().expect("a released slot can be claimed again");

        drop(claim);

        assert_eq!(slot.value(), OPENING);
        assert_eq!(slot.closed_reports(), 1);
    }

    #[test]
    fn the_settings_message_range_is_contiguous_through_the_language_message() {
        assert_eq!(WM_APP_SETTINGS_LANG, WM_APP_SETTINGS_TOPMOST + 1);
    }

    // ── Posted payloads ─────────────────────────────────────────────────
    // Against a message-only window on the test's own thread: it queues what
    // is posted to it and is never shown.

    fn message_only_window() -> HWND {
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .expect("a message-only window can be created")
    }

    /// A sink whose slot holds `hwnd`, as after [`SlotClaim::publish`].
    fn sink_for(hwnd: HWND) -> SettingsSinkImpl {
        let (tx, _controller) = channel();
        let sink = SettingsSinkImpl::new(tx);
        sink.hwnd.store(hwnd_to_isize(hwnd), Ordering::SeqCst);
        sink
    }

    fn payload_message_is_queued(hwnd: HWND) -> bool {
        let mut msg = MSG::default();
        unsafe {
            PeekMessageW(
                &raw mut msg,
                Some(hwnd),
                WM_APP_SETTINGS_REFRESH,
                WM_APP_SETTINGS_LANG,
                PM_NOREMOVE,
            )
        }
        .as_bool()
    }

    struct CountsDrops(Arc<AtomicUsize>);

    impl Drop for CountsDrops {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_status_text_posted_to_the_window_arrives_as_the_text_sent() {
        let hwnd = message_only_window();
        let mut sink = sink_for(hwnd);

        sink.hotkey_notice("brightness keys stay with Windows");

        let mut msg = MSG::default();
        let queued = unsafe {
            PeekMessageW(
                &raw mut msg,
                Some(hwnd),
                WM_APP_SETTINGS_HK_NOTICE,
                WM_APP_SETTINGS_HK_NOTICE,
                PM_REMOVE,
            )
        };
        assert!(queued.as_bool());
        // SAFETY: the notice was just taken off the queue, so this stands in
        // for its delivery and is its only reclaim.
        let text = unsafe { delivered_status_text(msg.lParam) };
        assert_eq!(text, "brightness keys stay with Windows");

        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn a_payload_posted_to_a_window_that_is_gone_is_freed_exactly_once() {
        let hwnd = message_only_window();
        let sink = sink_for(hwnd);
        unsafe { DestroyWindow(hwnd) }.expect("the window can be destroyed");
        let drops = Arc::new(AtomicUsize::new(0));

        // The id only picks the receiver's type, and nothing receives this.
        sink.post_boxed(WM_APP_SETTINGS_REFRESH, CountsDrops(Arc::clone(&drops)));

        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn draining_takes_every_message_still_queued_for_the_window() {
        let hwnd = message_only_window();
        let mut sink = sink_for(hwnd);
        sink.hotkey_error("Ctrl+Alt+Up is taken");
        sink.hotkey_notice("brightness keys stay with Windows");
        sink.assert_topmost();
        assert!(payload_message_is_queued(hwnd));

        drain_pending_payload_messages(hwnd);

        assert!(!payload_message_is_queued(hwnd));
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
