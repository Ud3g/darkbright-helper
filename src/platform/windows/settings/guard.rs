//! Panic containment for the settings thread's `extern "system"` callbacks.
//!
//! A panic cannot unwind out of such a callback, so it would abort the
//! process — the policy everywhere else (see "Panic policy" in
//! `docs/architecture.md`). This thread is the one exception: it owns no
//! brightness or overlay state, so a panic here costs the window, not the app.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

thread_local! {
    /// Whether a callback on this thread has panicked. Never reset: the
    /// thread lives exactly as long as its one window.
    static TRIPPED: Cell<bool> = const { Cell::new(false) };
}

/// Whether a callback on this thread has panicked, which leaves its window
/// inert and due to be taken down.
pub(super) fn tripped() -> bool {
    TRIPPED.with(Cell::get)
}

/// Runs a callback's `body`, answering with `inert` instead if it panics —
/// and from then on without running any body on this thread again. The first
/// panic also ends the thread's message loop.
///
/// Needs `panic = "unwind"`, which the release profile keeps on purpose (see
/// `Cargo.toml`); under `abort` there is nothing to catch. The panic hook has
/// logged payload and location before the unwind arrives here.
pub(super) fn contain<R>(body: impl FnOnce() -> R, inert: impl FnOnce() -> R) -> R {
    if tripped() {
        return inert();
    }
    // `AssertUnwindSafe`: whatever the panic left half-updated is not read
    // again — every later callback is answered by `inert`, and the teardown
    // only frees what the window owned.
    if let Ok(reply) = catch_unwind(AssertUnwindSafe(body)) {
        reply
    } else {
        TRIPPED.with(|tripped| tripped.set(true));
        // The message loop only looks at the flag between two messages, and a
        // message sent from another thread is handled without the loop ever
        // seeing one. This wakes it, and ends a modal loop (a message box, a
        // title-bar drag) the panic may have struck under.
        unsafe { PostQuitMessage(0) };
        inert()
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_REMOVE, PeekMessageW, WM_QUIT};

    use super::*;

    /// Whether this thread's message loop has been told to end.
    fn quit_is_pending() -> bool {
        let mut msg = MSG::default();
        unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool()
            && msg.message == WM_QUIT
    }

    #[test]
    fn a_panicking_body_ends_the_threads_message_loop() {
        contain(|| panic!("handler bug"), || ());

        assert!(quit_is_pending());
    }

    #[test]
    fn a_body_that_returns_leaves_the_message_loop_running() {
        contain(|| (), || ());

        assert!(!quit_is_pending());
    }

    #[test]
    fn a_panicking_body_is_answered_by_the_inert_reply_and_trips_the_guard() {
        let reply = contain(|| panic!("handler bug"), || "inert");

        assert_eq!(reply, "inert");
        assert!(tripped());
    }

    #[test]
    fn a_body_that_returns_keeps_its_own_reply_and_leaves_the_guard_alone() {
        let reply = contain(|| "handled", || "inert");

        assert_eq!(reply, "handled");
        assert!(!tripped());
    }

    #[test]
    fn once_tripped_no_body_runs_again() {
        contain(|| panic!("handler bug"), || ());
        let mut ran = false;

        let reply = contain(
            || {
                ran = true;
                "handled"
            },
            || "inert",
        );

        assert_eq!(reply, "inert");
        assert!(!ran);
    }
}
