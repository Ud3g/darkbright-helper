//! Applies a layout plan to the live settings window: positions every
//! control, sets the captions the planner pre-wrapped, and resizes the frame
//! to the planned client area.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, GetDlgItem, SET_WINDOW_POS_FLAGS,
    SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
};

use crate::core::i18n::Lang;

use super::controls::set_text;
use super::layout::{SETTINGS_EX_STYLE, SETTINGS_STYLE, version_label};
use super::measure::GdiMeasure;
use super::plan::{Plan, plan_layout};

/// How [`apply`] places each control, in the batch and in the fallback alike.
///
/// `SWP_NOCOPYBITS` makes every moved or resized control repaint whole.
/// Without it Windows keeps a widened control's old pixels and repaints only
/// the strip it gained, and a control may have redrawn in a new font before
/// it gets its new size: a label that wrapped in the old width (the version
/// line, whose Latin text runs wider in the Chinese and Korean faces) then
/// shows a gap where the wrapped part should be.
const PLACE_FLAGS: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_NOCOPYBITS.0);

/// Positions every control from `plan`, in one batch.
///
/// `SWP_NOZORDER` on every call is load-bearing rather than a default:
/// z-order is tab order in this window (creation order, see
/// `layout::CONTROLS`), so a reordering here would silently change which
/// control Tab reaches next, with nothing to catch it.
///
/// A lost `HDWP` from either `BeginDeferWindowPos` or `DeferWindowPos`
/// discards the whole batch, and at creation — where every control is still
/// at (0,0,0,0) — that would be a blank window. The per-control fallback
/// degrades one control at a time instead, matching how the rest of this
/// module fails.
///
/// Also sets the captions the planner pre-wrapped.
pub(super) fn apply(hwnd: HWND, plan: &Plan) {
    if !apply_batched(hwnd, plan) {
        apply_individually(hwnd, plan);
    }
    for (id, text) in &plan.prewrapped {
        set_text(hwnd, *id, text);
    }
}

/// Queues every move into one `HDWP`. Returns `false` if the batch was lost
/// at any point, in which case nothing has moved and the caller falls back.
fn apply_batched(hwnd: HWND, plan: &Plan) -> bool {
    let count = i32::try_from(plan.controls.len()).unwrap_or(0);
    let Ok(mut hdwp) = (unsafe { BeginDeferWindowPos(count) }) else {
        log::warn!("BeginDeferWindowPos failed; positioning settings controls individually");
        return false;
    };
    for placed in &plan.controls {
        let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(placed.id)) }) else {
            continue;
        };
        match unsafe {
            DeferWindowPos(
                hdwp,
                child,
                None,
                placed.x,
                placed.y,
                placed.w,
                placed.h,
                PLACE_FLAGS,
            )
        } {
            Ok(next) => hdwp = next,
            Err(e) => {
                log::warn!(error:% = e; "DeferWindowPos failed; positioning settings controls individually");
                return false;
            }
        }
    }
    if let Err(e) = unsafe { EndDeferWindowPos(hdwp) } {
        log::warn!(error:% = e; "EndDeferWindowPos failed; positioning settings controls individually");
        return false;
    }
    true
}

/// One `SetWindowPos` per control, for when the batched pass lost its
/// `HDWP`.
fn apply_individually(hwnd: HWND, plan: &Plan) {
    for placed in &plan.controls {
        let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(placed.id)) }) else {
            continue;
        };
        unsafe {
            let _ = SetWindowPos(
                child,
                None,
                placed.x,
                placed.y,
                placed.w,
                placed.h,
                PLACE_FLAGS,
            );
        }
    }
}

/// Measures `lang`'s captions, plans the layout for `dpi`, applies it, and
/// resizes the window's client area to match.
///
/// Creation does not call this — it plans before `CreateWindowExW` so the
/// window is never the wrong size, not even for a frame. `WM_DPICHANGED`
/// and a language change do, because both invalidate every measurement.
pub(super) fn relayout(hwnd: HWND, dpi: u32, lang: Lang) {
    let Some(mut measure) = GdiMeasure::new(dpi, lang) else {
        log::warn!(dpi; "No measurement context; leaving the settings layout as it is");
        return;
    };
    let plan = plan_layout(lang, dpi, &version_label(), &mut measure);
    apply(hwnd, &plan);
    resize_client(hwnd, &plan);
}

/// Grows or shrinks the window's frame to hold `plan`'s client area, without
/// moving it.
///
/// Never moving is deliberate and covers both callers: a DPI change arrives
/// with a position Windows suggested and the handler has already applied,
/// and a language change must leave a window the user dragged exactly where
/// they put it. The one place that chooses a position is the initial
/// placement, which runs before the window exists.
fn resize_client(hwnd: HWND, plan: &Plan) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: plan.client_w,
        bottom: plan.client_h,
    };
    if let Err(e) = unsafe {
        AdjustWindowRectExForDpi(
            &raw mut rect,
            SETTINGS_STYLE,
            false,
            SETTINGS_EX_STYLE,
            plan.dpi,
        )
    } {
        log::warn!(error:% = e; "AdjustWindowRectExForDpi failed; leaving the settings frame size alone");
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
