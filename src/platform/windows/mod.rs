//! Windows-specific platform implementations.
//!
//! This module provides Windows implementations for:
//! - DDC/CI monitor communication
//! - Global hotkey registration
//! - Dimming overlay windows
//! - On-screen display (OSD)

use std::cell::RefCell;
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{HWND, LRESULT, POINT};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetCursorPos, HICON, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MESSAGEBOX_STYLE,
    MessageBoxW,
};
use windows::core::Owned;

use crate::core::state::BrightnessMessage;
use crate::error::{BrightnessError, Result};

// Only the modules the binary and `tests/` name by path are `pub`; the rest are
// crate-internal and reach the binary through the re-exports below. This is
// load-bearing, not tidiness: everything `pub` in a `pub mod` counts as
// externally reachable, so rustc reports no unused items inside one. Keeping
// the surface at its true width is what lets `dead_code` see this crate at all.
pub(crate) mod autostart;
pub(crate) mod config_store;
pub mod ddc;
pub(crate) mod ddc_worker;
mod font;
pub mod hotkey;
pub(crate) mod locale;
pub mod osd;
mod osd_render;
pub mod overlay;
pub(crate) mod power;
pub(crate) mod settings;
pub mod single_instance;
mod theme;
pub(crate) mod tray;

pub use config_store::WindowsConfigStore;
pub use ddc_worker::DdcSupervisor;
pub use locale::WindowsLanguageSource;
pub use power::PowerEventListener;
pub use settings::SettingsSinkImpl;
pub use single_instance::{InstanceLock, SingleInstance};
pub use tray::{TrayIcon, TrayStatusHandle};

// ─────────────────────────────────────────────────────────────────────────────
// Monitor Helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Returns the handle of the monitor under the current mouse cursor position.
///
/// Uses `GetCursorPos` and `MonitorFromPoint`. If the cursor position cannot
/// be determined, returns the primary monitor (or the nearest one).
///
/// # Errors
///
/// Returns an error if the Windows API call fails.
pub(crate) fn get_monitor_under_cursor() -> Result<HMONITOR> {
    let mut cursor_pos = POINT::default();
    unsafe {
        // SAFETY: We pass a valid raw pointer to a POINT struct.
        GetCursorPos(&raw mut cursor_pos).map_err(|e| {
            BrightnessError::windows_api("GetCursorPos", e.code().0.cast_unsigned())
        })?;

        // MONITOR_DEFAULTTONEAREST ensures we always get a handle,
        // even if the point is outside all monitors.
        let hmonitor = MonitorFromPoint(cursor_pos, MONITOR_DEFAULTTONEAREST);
        if hmonitor.is_invalid() {
            return Err(BrightnessError::windows_api("MonitorFromPoint", 0));
        }

        Ok(hmonitor)
    }
}

/// Resolves the monitor under the cursor via Win32 (`GetCursorPos`,
/// `MonitorFromPoint`) and identifies monitors from EDID.
#[derive(Debug, Clone, Copy)]
pub struct CursorLocator;

impl crate::core::controller::MonitorLocator for CursorLocator {
    fn monitor_under_cursor(&self) -> Result<crate::core::controller::MonitorHandle> {
        get_monitor_under_cursor()
            .map(|h| crate::core::controller::MonitorHandle(hmonitor_to_isize(h)))
    }
    fn resolve_id(
        &self,
        handle: crate::core::controller::MonitorHandle,
    ) -> Result<crate::core::state::MonitorId> {
        ddc::get_monitor_id(hmonitor_from_isize(handle.0))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Handle ↔ isize Seam
// ─────────────────────────────────────────────────────────────────────────────
// `core/` carries monitor/window handles as plain `isize` (`MonitorHandle`,
// `TrayStatusHandle`) to stay platform-free and `Send`. Win32 handles are
// pointers, so every crossing of that seam converts here — keeping the
// seam's int↔pointer casts in one place. (Other int↔pointer casts exist
// elsewhere for unrelated reasons — LPARAM callback plumbing in ddc.rs —
// and aren't part of this seam.)

/// Rebuilds an `HMONITOR` from the `isize` form that crosses the `core` seam.
#[must_use]
pub(crate) fn hmonitor_from_isize(value: isize) -> HMONITOR {
    HMONITOR(std::ptr::with_exposed_provenance_mut(value.cast_unsigned()))
}

/// Flattens an `HMONITOR` into the `isize` form that crosses the `core` seam.
#[must_use]
pub(crate) fn hmonitor_to_isize(handle: HMONITOR) -> isize {
    handle.0.expose_provenance().cast_signed()
}

/// Rebuilds an `HWND` from the `isize` form stored in `TrayStatusHandle`.
#[must_use]
pub(crate) fn hwnd_from_isize(value: isize) -> HWND {
    HWND(std::ptr::with_exposed_provenance_mut(value.cast_unsigned()))
}

/// Flattens an `HWND` into the `isize` form stored in `TrayStatusHandle`.
#[must_use]
pub(crate) fn hwnd_to_isize(handle: HWND) -> isize {
    handle.0.expose_provenance().cast_signed()
}

// ─────────────────────────────────────────────────────────────────────────────
// Error Helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Returns the last Windows error code as a `u32`.
///
/// This uses `std::io::Error::last_os_error()` which internally calls
/// the Windows `GetLastError()` API.
#[inline]
#[must_use]
pub(crate) fn get_last_error_code() -> u32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(0)
        .cast_unsigned()
}

/// Converts the last Windows error into a `BrightnessError::WindowsApi`.
///
/// # Arguments
///
/// * `function` - Name of the Windows API function that failed
///
/// # Returns
///
/// A `BrightnessError` initialized with the function name and last error code.
#[must_use]
pub(crate) fn last_error_as_brightness_error(function: impl Into<String>) -> BrightnessError {
    BrightnessError::windows_api(function, get_last_error_code())
}

// ─────────────────────────────────────────────────────────────────────────────
// RAII Handle Wrapper
// ─────────────────────────────────────────────────────────────────────────────

/// RAII wrapper for a Windows `HWND` (window handle).
///
/// Owning by construction: every window this crate wraps is one it created and
/// must destroy, so there is no borrowed variant and no ownership flag to check
/// on drop.
#[derive(Debug)]
pub(crate) struct SafeHwnd {
    hwnd: HWND,
}

impl SafeHwnd {
    /// Creates a new owned `SafeHwnd` that will be destroyed on drop.
    ///
    /// # Safety
    ///
    /// The caller must ensure that `hwnd` is a valid window handle
    /// that should be destroyed when this wrapper is dropped.
    #[must_use]
    pub(crate) const unsafe fn new_owned(hwnd: HWND) -> Self {
        Self { hwnd }
    }

    /// Returns the raw `HWND`.
    #[inline]
    #[must_use]
    pub(crate) const fn as_raw(&self) -> HWND {
        self.hwnd
    }

    /// Returns true if this handle is valid (non-zero).
    #[inline]
    #[must_use]
    pub(crate) fn is_valid(&self) -> bool {
        !self.hwnd.is_invalid()
    }
}

impl Drop for SafeHwnd {
    fn drop(&mut self) {
        if self.is_valid() {
            // SAFETY: We own this handle and it's valid.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Application Icon
// ─────────────────────────────────────────────────────────────────────────────

/// Resource ID under which `build.rs` embeds `res/icon.ico`: `winres` gives
/// the icon it adds the ID 1.
pub(crate) const APP_ICON_RESOURCE_ID: u16 = 1;

/// Loads the embedded application icon at `size` × `size` pixels.
///
/// # Errors
///
/// Returns `BrightnessError::WindowsApi` if the module handle or the icon
/// cannot be loaded.
pub(crate) fn load_app_icon(size: i32) -> Result<Owned<HICON>> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Controls::LoadIconWithScaleDown;
    use windows::core::PCWSTR;

    let hinstance = unsafe { GetModuleHandleW(None) }.map_err(|e| {
        BrightnessError::windows_api("GetModuleHandleW", e.code().0.cast_unsigned())
    })?;
    // A resource ID travels in the name pointer's low word.
    let name = PCWSTR(std::ptr::without_provenance(usize::from(
        APP_ICON_RESOURCE_ID,
    )));
    // Unlike `LoadImageW`, this scales a larger image down to `size` rather
    // than a smaller one up, so a caption icon stays sharp at any scaling.
    let icon = unsafe { LoadIconWithScaleDown(Some(hinstance.into()), name, size, size) }.map_err(
        |e| BrightnessError::windows_api("LoadIconWithScaleDown", e.code().0.cast_unsigned()),
    )?;
    // SAFETY: an icon from `LoadIconWithScaleDown` belongs to the caller and
    // must be freed with `DestroyIcon`, which is what `Owned` calls on drop.
    Ok(unsafe { Owned::new(icon) })
}

// ─────────────────────────────────────────────────────────────────────────────
// Message Box Helper
// ─────────────────────────────────────────────────────────────────────────────

/// Shows a message box with the given caption, text, and style.
///
/// Blocks until the user dismisses the dialog.
fn show_message_box(title: &str, message: &str, style: MESSAGEBOX_STYLE) {
    let title_wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let message_wide: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();

    // SAFETY: We pass valid null-terminated wide strings.
    unsafe {
        MessageBoxW(
            None,
            windows::core::PCWSTR(message_wide.as_ptr()),
            windows::core::PCWSTR(title_wide.as_ptr()),
            style,
        );
    }
}

/// Shows an error message box (red error icon) to the user.
///
/// This is a blocking call that waits for the user to dismiss the dialog.
///
/// # Arguments
///
/// * `title` - The message box title.
/// * `message` - The error message to display.
pub fn show_error_message_box(title: &str, message: &str) {
    show_message_box(title, message, MB_OK | MB_ICONERROR);
}

/// Shows an informational message box (info icon) to the user.
///
/// Use this for normal notices — situations that are expected, not errors.
/// This is a blocking call that waits for the user to dismiss the dialog.
///
/// # Arguments
///
/// * `title` - The message box title.
/// * `message` - The message to display.
pub fn show_info_message_box(title: &str, message: &str) {
    show_message_box(title, message, MB_OK | MB_ICONINFORMATION);
}

/// The running Windows build number (for example `26200`), or `None` when
/// the registry does not yield one.
#[must_use]
pub fn windows_build_number() -> Option<u32> {
    theme::current_build_number()
}

// ─────────────────────────────────────────────────────────────────────────────
// Close Requests
// ─────────────────────────────────────────────────────────────────────────────

thread_local! {
    /// Where `WM_CLOSE` on this thread's hidden windows is forwarded; set by
    /// [`route_close_requests_to`].
    static CLOSE_REQUEST_SENDER: RefCell<Option<Sender<BrightnessMessage>>> =
        const { RefCell::new(None) };
}

/// Routes a `WM_CLOSE` arriving at any hidden window owned by the calling
/// thread to `sender`, as [`BrightnessMessage::Shutdown`].
///
/// Call it on every thread that owns one of the app's top-level windows: the
/// main thread (OSD, overlays), the tray thread and the power thread. A polite
/// close request — `taskkill` without `/f` — reaches only one top-level window
/// of the process per call, the topmost, which is usually the OSD; whichever
/// window it lands on has to treat it as the quit it is (`architecture.md`,
/// "Close requests").
pub fn route_close_requests_to(sender: Sender<BrightnessMessage>) {
    CLOSE_REQUEST_SENDER.with(|cell| *cell.borrow_mut() = Some(sender));
}

/// Handles `WM_CLOSE` for one of the app's hidden windows by asking the main
/// thread for a graceful shutdown. Left to `DefWindowProcW`, the request would
/// destroy just this window and leave the process running without it.
/// `window` names the window in the log.
pub(crate) fn handle_close_request(window: &'static str) -> LRESULT {
    log::info!(window; "Close request received; shutting down");
    CLOSE_REQUEST_SENDER.with(|cell| match cell.borrow().as_ref() {
        Some(sender) => {
            if let Err(e) = sender.send(BrightnessMessage::Shutdown) {
                log::error!(error:% = e; "Failed to send Shutdown");
            }
        }
        None => log::warn!(window; "No shutdown route on this thread; close request ignored"),
    });
    LRESULT(0)
}

/// Asserts that `wnd_proc` answers `WM_CLOSE` with a `Shutdown` request and
/// keeps its window — the contract every top-level window of the app shares.
#[cfg(test)]
pub(crate) fn assert_close_request_shuts_down(
    wnd_proc: unsafe extern "system" fn(
        HWND,
        u32,
        windows::Win32::Foundation::WPARAM,
        windows::Win32::Foundation::LPARAM,
    ) -> LRESULT,
) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::WM_CLOSE;

    let (tx, rx) = std::sync::mpsc::channel();
    route_close_requests_to(tx);

    let result = unsafe { wnd_proc(HWND::default(), WM_CLOSE, WPARAM(0), LPARAM(0)) };

    assert!(
        matches!(rx.try_recv(), Ok(BrightnessMessage::Shutdown)),
        "WM_CLOSE should start the same graceful shutdown as Ctrl+C"
    );
    assert_eq!(result, LRESULT(0), "WM_CLOSE must not reach DefWindowProcW");
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_close_request_without_a_route_is_ignored_not_fatal() {
        // A fresh test thread has no route installed.
        assert_eq!(handle_close_request("test"), LRESULT(0));
    }

    #[test]
    fn last_error_code_survives_the_signed_to_unsigned_conversion() {
        use windows::Win32::Foundation::{SetLastError, WIN32_ERROR};

        // Windows reports error codes to Rust as i32, so any code with the high
        // bit set — the HRESULT-shaped ones an FFI failure often carries — comes
        // back negative. Reinterpreting the bits is the only correct reading;
        // a range-checking conversion would quietly report 0 and turn a real
        // failure code into "no error". This pins that round trip.
        unsafe { SetLastError(WIN32_ERROR(0x8007_0005)) };
        assert_eq!(get_last_error_code(), 0x8007_0005);
    }

    #[test]
    fn test_safe_hwnd_null_is_invalid() {
        // A null handle must read as invalid — that is what stops `Drop` from
        // calling `DestroyWindow` on a window that was never created.
        // SAFETY: a null handle is never destroyed, so wrapping it is inert.
        let hwnd = unsafe { SafeHwnd::new_owned(HWND::default()) };
        assert!(!hwnd.is_valid());
    }

    // Round-trips the handle seam conversions. Guards against a future
    // cast_signed/cast_unsigned swap silently corrupting handles whose bit
    // pattern sits above isize::MAX/2.
    #[test]
    fn test_handle_seam_round_trip() {
        assert_eq!(hmonitor_to_isize(hmonitor_from_isize(0x1234)), 0x1234);
        assert_eq!(hwnd_to_isize(hwnd_from_isize(0x1234)), 0x1234);
    }

    /// Width of `icon`'s colour bitmap, in pixels.
    fn icon_width(icon: HICON) -> i32 {
        use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW};
        use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

        let mut info = ICONINFO::default();
        unsafe { GetIconInfo(icon, &raw mut info) }.expect("GetIconInfo");
        let mut bitmap = BITMAP::default();
        let bitmap_size = i32::try_from(std::mem::size_of::<BITMAP>()).expect("BITMAP size");
        // SAFETY: `GetObjectW` writes at most `bitmap_size` bytes, the size of
        // the `BITMAP` it points at. `GetIconInfo` hands the caller copies of
        // both bitmaps, so each is deleted exactly once here.
        unsafe {
            GetObjectW(
                info.hbmColor.into(),
                bitmap_size,
                Some((&raw mut bitmap).cast()),
            );
            let _ = DeleteObject(info.hbmColor.into());
            let _ = DeleteObject(info.hbmMask.into());
        }
        bitmap.bmWidth
    }

    #[test]
    fn the_embedded_app_icon_loads_at_every_size_a_window_asks_for() {
        // Small and large window icons from 100 % to 200 % scaling.
        for size in [16, 20, 24, 32, 40, 48, 64] {
            let icon = load_app_icon(size).expect("the application icon is embedded");
            assert_eq!(icon_width(*icon), size, "icon loaded for {size} px");
        }
    }
}
