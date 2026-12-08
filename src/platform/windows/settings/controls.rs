//! Text and check-state helpers over a control's handle or id. They need no
//! window state, so every settings file can use them without importing
//! `window`.

use windows::Win32::Foundation::{HWND, WPARAM};
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, GetDlgItem, GetWindowTextLengthW, GetWindowTextW, SendMessageW,
    SetWindowTextW,
};
use windows::core::PCWSTR;

/// UTF-16, NUL-terminated encoding of `s` for a `PCWSTR` argument that only
/// needs to live for the duration of one FFI call.
pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Sets a child control's window text. No-op if `id` was never created.
pub(super) fn set_text(hwnd: HWND, id: u16, text: &str) {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return;
    };
    let wide_text = wide(text);
    unsafe {
        let _ = SetWindowTextW(child, PCWSTR(wide_text.as_ptr()));
    }
}

/// Sets a checkbox's checked state via `BM_SETCHECK`.
pub(super) fn set_checked(hwnd: HWND, id: u16, checked: bool) {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return;
    };
    let state = if checked {
        BST_CHECKED.0
    } else {
        BST_UNCHECKED.0
    };
    unsafe {
        SendMessageW(
            child,
            BM_SETCHECK,
            Some(WPARAM(usize::try_from(state).unwrap_or(0))),
            None,
        );
    }
}

/// Reads `id`'s current window text. Empty if the control has no text or
/// doesn't exist (best-effort, matching the rest of this module).
pub(super) fn get_text(hwnd: HWND, id: u16) -> String {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return String::new();
    };
    window_text(child)
}

/// Reads `hwnd`'s own window text directly — the other half of [`get_text`],
/// split out because the hotkey capture control (`capture`) reads its *own*
/// text from inside its wndproc, where there is no parent/id pair to resolve
/// through `GetDlgItem`.
pub(super) fn window_text(hwnd: HWND) -> String {
    let Ok(len) = usize::try_from(unsafe { GetWindowTextLengthW(hwnd) }) else {
        return String::new();
    };
    if len == 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len + 1];
    let copied = usize::try_from(unsafe { GetWindowTextW(hwnd, &mut buf) }).unwrap_or(0);
    String::from_utf16_lossy(&buf[..copied])
}

/// Reads a checkbox's checked state via `BM_GETCHECK`. `false` if `id`
/// doesn't exist.
pub(super) fn is_checked(hwnd: HWND, id: u16) -> bool {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return false;
    };
    let result = unsafe { SendMessageW(child, BM_GETCHECK, None, None) };
    u32::try_from(result.0).unwrap_or(0) == BST_CHECKED.0
}
