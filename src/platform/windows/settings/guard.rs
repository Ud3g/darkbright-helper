//! Panic containment for the settings thread's `extern "system"` callbacks.
//!
//! A panic cannot unwind out of such a callback, so it would abort the
//! process — the policy everywhere else (see "Panic policy" in
//! `docs/architecture.md`). This thread is the one exception: it owns no
//! brightness or overlay state, so a panic here costs the window, not the app.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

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
/// and from then on without running any body on this thread again.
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
        inert()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
