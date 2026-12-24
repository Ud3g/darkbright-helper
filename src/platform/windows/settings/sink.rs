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
//!   queue, which is therefore never delivered. Its doc says when that
//!   happens.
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
use super::window::{create_settings_window, present_settings_window, release_window_state};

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

/// Makes the window procedure panic. No real message does, so this is how a
/// test stands in for a handler bug. It carries no payload, which is what
/// lets it sit outside the drained range above.
#[cfg(test)]
pub(super) const WM_APP_SETTINGS_TEST_PANIC: u32 = WM_APP_SETTINGS_LANG + 1;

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
/// the tray window's handle. The docs of `OPENING` and `SlotClaim` say how
/// the slot is claimed.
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

/// Reclaims the `Box` of every `WM_APP_SETTINGS_*` payload message still
/// queued for `hwnd`, walked after the message loop has ended.
///
/// After a callback panic the teardown relies on it: [`abandon_window`] runs
/// it before the window is destroyed, with payload messages possibly still
/// queued. After an orderly close it finds nothing to reclaim: `PostQuitMessage`
/// only yields `WM_QUIT` once the rest of the thread's queue is otherwise
/// empty, so every message posted to `hwnd` — payload messages included —
/// is always retrieved and dispatched by the loop's own `GetMessageW`/
/// `DispatchMessageW` cycling *before* `WM_QUIT` can ever surface. A post
/// attempted after the window is already gone fails at `PostMessageW`
/// itself and is reclaimed immediately in [`SettingsSinkImpl::post_boxed`],
/// not here. After an orderly close the walk exists as depth against that
/// queue-ordering guarantee, not because it is known to run against a live
/// message.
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

/// Runs the settings window on the calling thread: creates and shows it,
/// publishes its `HWND` through `claim`, then pumps messages until the window
/// closes or a callback panics. Spawned fresh by [`SettingsSinkImpl::open`] per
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

    present_settings_window(hwnd);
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
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, GetTextColor};
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_B, VK_F5};
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_CLICK, CreateWindowExW, FindWindowExW, GUITHREADINFO, GetDlgItem, GetForegroundWindow,
        GetGUIThreadInfo, GetWindowThreadProcessId, HWND_MESSAGE, IsWindow, IsWindowVisible,
        PM_NOREMOVE, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SendMessageW, WINDOW_EX_STYLE,
        WINDOW_STYLE, WM_CLOSE, WM_CTLCOLORSTATIC, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN,
        WM_NULL, WM_SETFOCUS,
    };
    use windows::core::{PCWSTR, w};

    use crate::core::i18n::{LanguageSetting, strings};
    use crate::core::state::SettingChange;

    use super::super::controls::{get_text, set_text};
    use super::super::layout::{
        ID_HK_DOWN, ID_HK_ERROR, ID_HK_UP, ID_INACT_CHECK, ID_INACT_EDIT, ID_RESTORE,
        ID_RESYNC_CHECK, ID_RESYNC_EDIT, ID_STEP_EDIT,
    };
    use super::super::window::{INTERRUPT_CREATION, SETTINGS_CLASS_NAME};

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

    // ── A real window ───────────────────────────────────────────────────
    // The real settings window on a thread of its own, watched from the
    // test's thread through what the controller has: the channel, the slot
    // and the window handle. A test run never shows it.

    /// Held by every test that runs a real settings window. They count the
    /// process's settings windows, so only one may exist at a time.
    static ONE_REAL_WINDOW: Mutex<()> = Mutex::new(());

    fn one_real_window() -> MutexGuard<'static, ()> {
        ONE_REAL_WINDOW
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// How long a test waits for the settings thread before it fails. Sized
    /// for a loaded CI runner; a healthy run needs a fraction of it.
    const PATIENCE: Duration = Duration::from_secs(10);

    fn wait_for<T>(probe: impl FnMut() -> Option<T>) -> Option<T> {
        wait_within(PATIENCE, probe)
    }

    fn wait_within<T>(limit: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
        let deadline = Instant::now() + limit;
        loop {
            let found = probe();
            if found.is_some() || Instant::now() >= deadline {
                return found;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn snapshot() -> SettingsSnapshot {
        SettingsSnapshot {
            step_percent: 10,
            osd_timeout_ms: 1500,
            osd_opacity_percent: 90,
            refresh_periodic_seconds: 300,
            refresh_inactivity_seconds: 60,
            hotkey_up: "Ctrl+Shift+Up".to_string(),
            hotkey_down: "Ctrl+Shift+Down".to_string(),
            intercept_brightness_keys: false,
            file_log_enabled: false,
            file_log_level: "info".to_string(),
            language: LanguageSetting::System,
            lang: Lang::default(),
        }
    }

    impl Slot {
        /// Runs a real settings window for this slot, as `open` does once it
        /// holds the claim.
        fn run_window(&self) -> JoinHandle<()> {
            self.run_window_interrupted_by(|_| ())
        }

        /// [`Self::run_window`], with `interrupt` run at the end of the
        /// window's creation.
        fn run_window_interrupted_by(&self, interrupt: fn(HWND)) -> JoinHandle<()> {
            let claim = self.claim().expect("an empty slot can be claimed");
            std::thread::spawn(move || {
                INTERRUPT_CREATION.set(Some(interrupt));
                run_settings_window(&claim, &snapshot());
            })
        }

        /// The window, once its thread has published it.
        fn window(&self) -> HWND {
            wait_for(|| {
                let raw = self.value();
                (raw != 0 && raw != OPENING).then(|| hwnd_from_isize(raw))
            })
            .expect("the settings thread publishes its window")
        }

        /// Everything the controller was sent since the last call, oldest
        /// first, by variant name.
        fn received(&self) -> Vec<String> {
            self.messages
                .try_iter()
                .map(|message| format!("{message:?}"))
                .collect()
        }

        /// The next message to the controller, by variant name, waiting for
        /// it if need be.
        fn next_received(&self) -> String {
            let message = self.messages.recv_timeout(PATIENCE);
            format!("{:?}", message.expect("the controller is sent a message"))
        }
    }

    fn post(hwnd: HWND, msg: u32) {
        // SAFETY: cross-thread `PostMessageW`, as in `post_simple`.
        unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0)) }
            .expect("the window takes a posted message");
    }

    /// Sends `msg` and waits until it is handled. A settings thread that
    /// no longer answers fails the test here instead of blocking it for
    /// good.
    #[track_caller]
    fn send(target: HWND, msg: u32) {
        send_with(target, msg, WPARAM(0), LPARAM(0));
    }

    /// [`send`], for a message that carries something.
    #[track_caller]
    fn send_with(target: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
        let patience = u32::try_from(PATIENCE.as_millis()).unwrap();
        // SAFETY: a handle in `wparam` or `lparam` is the caller's to keep
        // valid; the message is handled, or given up on, before this returns.
        let answered = unsafe {
            SendMessageTimeoutW(
                target,
                msg,
                wparam,
                lparam,
                SMTO_ABORTIFHUNG,
                patience,
                None,
            )
        };
        assert_ne!(answered.0, 0, "the settings thread no longer answers");
    }

    fn exists(hwnd: HWND) -> bool {
        unsafe { IsWindow(Some(hwnd)) }.as_bool()
    }

    /// How many settings windows this process has, shown or not.
    fn settings_windows() -> usize {
        let mut count = 0;
        let mut after = None;
        while let Ok(found) =
            unsafe { FindWindowExW(None, after, SETTINGS_CLASS_NAME, PCWSTR::null()) }
        {
            let mut process = 0;
            // SAFETY: writes the one `u32` it is pointed at, a live local.
            unsafe { GetWindowThreadProcessId(found, Some(&raw mut process)) };
            if process == std::process::id() {
                count += 1;
            }
            after = Some(found);
        }
        count
    }

    /// What a test run must leave alone: the screen and the foreground. The
    /// window may not even be its own thread's active window. From there it
    /// is Windows that decides whether it gets the foreground, by rules that
    /// depend on what the desktop is doing at that moment.
    #[track_caller]
    fn assert_off_screen(hwnd: HWND) {
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        let mut gui = GUITHREADINFO {
            cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap(),
            ..Default::default()
        };
        // SAFETY: fills the `GUITHREADINFO` it is pointed at, a live local
        // whose `cbSize` says how large it is.
        unsafe {
            let thread = GetWindowThreadProcessId(hwnd, None);
            GetGUIThreadInfo(thread, &raw mut gui).expect("the window's thread can be queried");
        }
        assert_ne!(gui.hwndActive, hwnd, "the hidden window was activated");
        assert_ne!(unsafe { GetForegroundWindow() }, hwnd);
    }

    /// Joins the settings thread. A thread that never ends fails the test
    /// instead of hanging the suite.
    fn join_in_time(thread: JoinHandle<()>) -> std::thread::Result<()> {
        wait_for(|| thread.is_finished().then_some(())).expect("the settings thread ends");
        thread.join()
    }

    #[test]
    fn closing_the_window_ends_its_thread_and_leaves_the_slot_free_for_the_next_one() {
        let _one = one_real_window();
        let slot = Slot::empty();
        let thread = slot.run_window();
        let hwnd = slot.window();
        assert_off_screen(hwnd);

        post(hwnd, WM_CLOSE);
        join_in_time(thread).expect("the settings thread ends in order");

        assert_eq!(slot.received(), ["SettingsClosed"]);
        assert_eq!(slot.value(), 0);
        assert!(!exists(hwnd));
        assert!(slot.claim().is_ok());
    }

    #[test]
    fn a_handler_panic_during_a_hotkey_capture_closes_the_window_without_the_capture_ending() {
        let _one = one_real_window();
        let slot = Slot::empty();
        let thread = slot.run_window();
        let hwnd = slot.window();
        let field = unsafe { GetDlgItem(Some(hwnd), i32::from(ID_HK_UP)) }
            .expect("the window has the hotkey field");

        // A click starts the capture, which suspends the hotkeys and asks
        // for the keyboard focus.
        post(field, WM_LBUTTONDOWN);
        assert_eq!(slot.next_received(), "HotkeyCaptureStarted");
        assert_off_screen(hwnd);

        post(hwnd, WM_APP_SETTINGS_TEST_PANIC);
        join_in_time(thread).expect("the panic stays inside the window procedure");

        // Next, with no `HotkeyCaptureEnded` before it: this report is all
        // that gives the hotkeys back.
        assert_eq!(slot.next_received(), "SettingsClosed");
        assert_eq!(slot.value(), 0);
        assert!(!exists(hwnd));
        assert!(slot.claim().is_ok());
    }

    #[test]
    fn a_panic_while_the_window_is_created_unwinds_the_thread_and_frees_the_slot() {
        let _one = one_real_window();
        let slot = Slot::empty();
        let thread = slot.run_window_interrupted_by(|_| panic!("creation bug"));

        assert!(join_in_time(thread).is_err());

        assert_eq!(slot.received(), ["SettingsClosed"]);
        assert_eq!(slot.value(), 0);
        // Nothing destroyed the window; it went with its thread.
        assert_eq!(settings_windows(), 0);
        assert!(slot.claim().is_ok());
    }

    #[test]
    fn a_handler_panic_while_the_window_is_created_ends_the_thread_and_frees_the_slot() {
        let _one = one_real_window();
        let slot = Slot::empty();
        let thread = slot.run_window_interrupted_by(|hwnd| unsafe {
            SendMessageW(hwnd, WM_APP_SETTINGS_TEST_PANIC, None, None);
        });

        join_in_time(thread).expect("the panic stays inside the window procedure");

        assert_eq!(slot.received(), ["SettingsClosed"]);
        assert_eq!(slot.value(), 0);
        assert_eq!(settings_windows(), 0);
        assert!(slot.claim().is_ok());
    }

    // ── Through the sink ────────────────────────────────────────────────

    /// A real sink with its window open. Dropping it closes the window and
    /// waits for the thread, so the next test starts with none.
    struct OpenWindow {
        sink: SettingsSinkImpl,
        controller: Receiver<BrightnessMessage>,
        hwnd: HWND,
        /// From `open` to the handle in the slot.
        opening_took: Duration,
    }

    impl OpenWindow {
        fn new() -> Self {
            Self::showing(&snapshot())
        }

        fn showing(snapshot: &SettingsSnapshot) -> Self {
            let (tx, controller) = channel();
            let mut sink = SettingsSinkImpl::new(tx);
            let started = Instant::now();
            sink.open(snapshot);
            let hwnd = wait_for(|| sink.target_hwnd()).expect("`open` publishes a window");
            Self {
                sink,
                controller,
                hwnd,
                opening_took: started.elapsed(),
            }
        }

        #[track_caller]
        fn control(&self, id: u16) -> HWND {
            unsafe { GetDlgItem(Some(self.hwnd), i32::from(id)) }.expect("the window has it")
        }

        /// Control `id`'s text, read only once the settings thread answers.
        #[track_caller]
        fn text_of(&self, id: u16) -> String {
            send(self.hwnd, WM_NULL);
            get_text(self.hwnd, id)
        }

        #[track_caller]
        fn click(&self, id: u16) {
            send(self.control(id), BM_CLICK);
        }

        /// Moves through edit `id` as Tab does. The edit is told so directly:
        /// the hidden window never gets the real keyboard focus.
        #[track_caller]
        fn tab_through(&self, id: u16) {
            let edit = self.control(id);
            send(edit, WM_SETFOCUS);
            send(edit, WM_KILLFOCUS);
        }

        /// Presses `key` in hotkey field `id`. No modifier comes with it:
        /// the field reads them from its thread's keyboard state, which a
        /// test run empties (`present_settings_window`).
        #[track_caller]
        fn press(&self, id: u16, key: VIRTUAL_KEY) {
            let key = WPARAM(usize::from(key.0));
            send_with(self.control(id), WM_KEYDOWN, key, LPARAM(0));
        }

        /// Clicks hotkey field `id`, which starts a capture there, and
        /// presses `key`.
        #[track_caller]
        fn capture(&self, id: u16, key: VIRTUAL_KEY) {
            send(self.control(id), WM_LBUTTONDOWN);
            self.press(id, key);
        }

        /// The colour the hotkey status line's text is drawn in, asked of the
        /// window the way the line asks when it paints.
        #[track_caller]
        fn status_colour(&self) -> COLORREF {
            let line = self.control(ID_HK_ERROR);
            // SAFETY: the window sets the colour on the device context it is
            // handed, which lives until `DeleteDC` here.
            unsafe {
                let dc = CreateCompatibleDC(None);
                send_with(
                    self.hwnd,
                    WM_CTLCOLORSTATIC,
                    WPARAM(dc.0.expose_provenance()),
                    LPARAM(hwnd_to_isize(line)),
                );
                let colour = GetTextColor(dc);
                let _ = DeleteDC(dc);
                colour
            }
        }

        #[track_caller]
        fn type_into(&self, id: u16, value: u32) {
            set_text(self.hwnd, id, &value.to_string());
            self.tab_through(id);
        }

        /// The setting changes the controller was sent since the last call.
        fn changes(&self) -> Vec<SettingChange> {
            self.controller
                .try_iter()
                .filter_map(|message| match message {
                    BrightnessMessage::SettingChanged(change) => Some(change),
                    _ => None,
                })
                .collect()
        }

        /// Waits for control `id` to show `text`: what the sink posts takes
        /// effect whenever the settings thread gets to it.
        #[track_caller]
        fn assert_shows(&self, id: u16, text: &str) {
            let shown = wait_for(|| Some(self.text_of(id)).filter(|shown| shown == text));
            assert!(
                shown.is_some(),
                "control {id} shows {:?}, not {text:?}",
                self.text_of(id)
            );
        }
    }

    impl Drop for OpenWindow {
        fn drop(&mut self) {
            // SAFETY: cross-thread `PostMessageW`, as in `post_simple`.
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            while let Ok(message) = self.controller.recv_timeout(PATIENCE) {
                if matches!(message, BrightnessMessage::SettingsClosed) {
                    break;
                }
            }
        }
    }

    #[test]
    fn opening_again_while_the_window_exists_keeps_that_one_window() {
        let _one = one_real_window();
        let mut open = OpenWindow::new();

        open.sink.open(&snapshot());

        assert_eq!(open.sink.target_hwnd(), Some(open.hwnd));
        // A second window would take about as long to appear as the first;
        // the floor covers a first one that was unusually quick.
        let long_enough = (3 * open.opening_took).max(Duration::from_millis(200));
        let second = wait_within(long_enough, || (settings_windows() > 1).then_some(()));
        assert!(second.is_none(), "a second settings window appeared");
        assert_eq!(settings_windows(), 1);
        // The second `open` asked the window to come to the front. Posted
        // messages arrive in order, so once this notice shows, that request
        // has been handled.
        open.sink.hotkey_notice("after the focus request");
        open.assert_shows(ID_HK_ERROR, "after the focus request");
        assert_off_screen(open.hwnd);
    }

    #[test]
    fn a_refresh_shows_the_new_snapshot_in_the_windows_controls() {
        let _one = one_real_window();
        let mut open = OpenWindow::new();
        assert_eq!(open.text_of(ID_STEP_EDIT), "10");

        open.sink.refresh(&SettingsSnapshot {
            step_percent: 25,
            ..snapshot()
        });

        open.assert_shows(ID_STEP_EDIT, "25");
    }

    #[test]
    fn a_hotkey_error_and_a_notice_each_reach_the_status_line() {
        let _one = one_real_window();
        let mut open = OpenWindow::new();

        open.sink.hotkey_error("Ctrl+Shift+Up is taken");
        open.assert_shows(ID_HK_ERROR, "Ctrl+Shift+Up is taken");

        open.sink.hotkey_notice("brightness keys stay with Windows");
        open.assert_shows(ID_HK_ERROR, "brightness keys stay with Windows");
    }

    #[test]
    fn a_key_bound_on_its_own_leaves_a_notice_until_the_next_capture() {
        let _one = one_real_window();
        let open = OpenWindow::new();

        open.capture(ID_HK_UP, VK_F5);

        assert_eq!(open.text_of(ID_HK_UP), "F5");
        assert_eq!(
            open.text_of(ID_HK_ERROR),
            strings(Lang::default()).capture_notice_key_taken
        );
        assert_eq!(open.changes(), [SettingChange::HotkeyUp("F5".to_string())]);

        send(open.control(ID_HK_DOWN), WM_LBUTTONDOWN);

        assert_eq!(open.text_of(ID_HK_ERROR), "");
        assert_off_screen(open.hwnd);
    }

    #[test]
    fn the_notice_of_a_key_bound_on_its_own_is_drawn_as_a_notice_also_after_a_rejection() {
        let _one = one_real_window();
        let mut open = OpenWindow::new();
        open.capture(ID_HK_UP, VK_B);
        let rejection = open.status_colour();

        // Still capturing: a rejection leaves the field waiting for a key.
        open.press(ID_HK_UP, VK_F5);

        assert_eq!(
            open.text_of(ID_HK_ERROR),
            strings(Lang::default()).capture_notice_key_taken
        );
        let notice = open.status_colour();
        assert_ne!(notice, rejection);
        open.sink.hotkey_notice("a notice from the controller");
        open.assert_shows(ID_HK_ERROR, "a notice from the controller");
        assert_eq!(open.status_colour(), notice);
    }

    #[test]
    fn restore_defaults_leaves_an_error_on_the_status_line() {
        let _one = one_real_window();
        let mut open = OpenWindow::new();
        open.sink.hotkey_error("Ctrl+Shift+Up is taken");
        open.assert_shows(ID_HK_ERROR, "Ctrl+Shift+Up is taken");

        open.click(ID_RESTORE);

        assert_eq!(open.text_of(ID_HK_ERROR), "Ctrl+Shift+Up is taken");
        assert_eq!(open.changes(), [SettingChange::RestoreDefaults]);
    }

    #[test]
    fn restore_defaults_clears_the_notice_of_a_key_bound_on_its_own() {
        let _one = one_real_window();
        let open = OpenWindow::new();
        open.capture(ID_HK_UP, VK_F5);
        assert_eq!(
            open.text_of(ID_HK_ERROR),
            strings(Lang::default()).capture_notice_key_taken
        );
        open.changes();

        open.click(ID_RESTORE);

        assert_eq!(open.text_of(ID_HK_ERROR), "");
        assert_eq!(open.changes(), [SettingChange::RestoreDefaults]);
        assert_off_screen(open.hwnd);
    }

    /// A resync that a checkbox switches off, which stores 0 for its seconds.
    struct ResyncOption {
        check: u16,
        edit: u16,
        default: u32,
        change: fn(u32) -> SettingChange,
    }

    const RESYNC_OPTIONS: [ResyncOption; 2] = [
        ResyncOption {
            check: ID_RESYNC_CHECK,
            edit: ID_RESYNC_EDIT,
            default: 60,
            change: SettingChange::RefreshPeriodicSeconds,
        },
        ResyncOption {
            check: ID_INACT_CHECK,
            edit: ID_INACT_EDIT,
            default: 30,
            change: SettingChange::RefreshInactivitySeconds,
        },
    ];

    /// [`snapshot`] with both resync options at `seconds`.
    fn resync_every(seconds: u32) -> SettingsSnapshot {
        SettingsSnapshot {
            refresh_periodic_seconds: seconds,
            refresh_inactivity_seconds: seconds,
            ..snapshot()
        }
    }

    #[test]
    fn ticking_a_resync_that_was_off_at_opening_switches_it_on_with_the_default() {
        let _one = one_real_window();
        for option in RESYNC_OPTIONS {
            let open = OpenWindow::showing(&resync_every(0));

            open.click(option.check);

            assert_eq!(open.text_of(option.edit), option.default.to_string());
            assert_eq!(open.changes(), [(option.change)(option.default)]);
            assert_off_screen(open.hwnd);
        }
    }

    #[test]
    fn tabbing_through_a_resync_field_that_was_just_switched_on_posts_nothing() {
        let _one = one_real_window();
        for option in RESYNC_OPTIONS {
            let open = OpenWindow::showing(&resync_every(0));
            open.click(option.check);
            open.changes();

            open.tab_through(option.edit);
            assert_eq!(open.changes(), []);

            // The same way out of the field does post an edited value.
            open.type_into(option.edit, 45);
            assert_eq!(open.changes(), [(option.change)(45)]);
        }
    }

    #[test]
    fn switching_a_resync_off_and_on_again_restores_the_value_it_had() {
        let _one = one_real_window();
        for option in RESYNC_OPTIONS {
            let open = OpenWindow::showing(&resync_every(45));

            open.click(option.check);
            assert_eq!(open.changes(), [(option.change)(0)]);

            open.click(option.check);
            assert_eq!(open.text_of(option.edit), "45");
            assert_eq!(open.changes(), [(option.change)(45)]);
        }
    }

    #[test]
    fn the_default_typed_into_a_resync_refreshed_while_it_was_off_is_posted() {
        let _one = one_real_window();
        for option in RESYNC_OPTIONS {
            let mut open = OpenWindow::showing(&resync_every(45));
            open.click(option.check);
            open.sink.refresh(&resync_every(0));
            open.assert_shows(option.edit, &option.default.to_string());
            open.click(option.check);
            assert_eq!(open.text_of(option.edit), "45");
            open.changes();

            open.type_into(option.edit, option.default);

            assert_eq!(open.changes(), [(option.change)(option.default)]);
        }
    }
}
