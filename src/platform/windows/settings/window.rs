//! Settings window creation, control wiring and the message loop. The
//! declarative layout data (control ids, styles, geometry) lives in
//! [`super::layout`]; the hotkey capture control is [`super::capture`].

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, COLOR_WINDOW, CreateFontIndirectW, DEFAULT_CHARSET,
    DEFAULT_QUALITY, DeleteObject, FF_SWISS, FONT_WEIGHT, FW_BOLD, FW_NORMAL, GetSysColorBrush,
    HFONT, InvalidateRect, LOGFONTW, OUT_DEFAULT_PRECIS, VARIABLE_PITCH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, ICC_LINK_CLASS, ICC_STANDARD_CLASSES, ICC_UPDOWN_CLASS,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, NM_CLICK, NM_CUSTOMDRAW, NM_RETURN, NMCUSTOMDRAW,
    NMHDR, NMLINK, NMUPDOWN, UDN_DELTAPOS, UPDOWN_CLASS, WC_BUTTON, WC_COMBOBOX, WC_EDIT, WC_LINK,
    WC_STATIC,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT,
    CB_SETCURSEL, CBN_SELCHANGE, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DC_HASDEFID, DM_GETDEFID,
    DefWindowProcW, DestroyWindow, DispatchMessageW, EN_KILLFOCUS, GetDlgItem, GetMessageW,
    GetNextDlgTabItem, GetWindowTextLengthW, GetWindowTextW, HICON, HMENU, HWND_TOPMOST, ICON_BIG,
    ICON_SMALL, IDC_ARROW, IDOK, IsChild, IsDialogMessageW, IsWindow, LoadCursorW, MB_ICONERROR,
    MB_ICONWARNING, MB_OK, MB_OKCANCEL, MSG, MessageBoxW, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SM_CXICON, SM_CXSMICON, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, SetWindowTextW,
    ShowWindow, TranslateMessage, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_APP,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_DESTROY, WM_DPICHANGED, WM_NOTIFY, WM_SETFOCUS, WM_SETFONT, WM_SETICON, WM_SETTINGCHANGE,
    WNDCLASSEXW, WS_CHILD, WS_VISIBLE,
};
use windows::core::{Owned, PCWSTR, w};

use crate::core::config::{DEFAULT_REFRESH_INACTIVITY_SECONDS, DEFAULT_REFRESH_PERIODIC_SECONDS};
use crate::core::controller::SettingsSink;
use crate::core::i18n::{
    HotkeyStatusKey, Lang, LanguageSetting, Strings, hotkey_status_text, strings,
};
use crate::core::state::{BrightnessMessage, SettingChange, SettingsSnapshot};
use crate::error::{BrightnessError, Result};

use super::super::font::{logfont_face, ui_face};
use super::super::{
    autostart, hwnd_from_isize, hwnd_to_isize, last_error_as_brightness_error, load_app_icon,
};
use super::capture::capture_wnd_proc;
use super::dark;
use super::guard;
use super::layout::{
    CONTROLS, ID_AUTOSTART, ID_CLOSE, ID_HK_DOWN, ID_HK_ERROR, ID_HK_UP, ID_INACT_CHECK,
    ID_INACT_EDIT, ID_INACT_UPDOWN, ID_INTERCEPT, ID_LANGUAGE, ID_LINK_CONFIG, ID_LOG_CHECK,
    ID_LOG_LEVEL, ID_OSD_OPACITY_EDIT, ID_OSD_TIMEOUT_EDIT, ID_RESTORE, ID_RESYNC_CHECK,
    ID_RESYNC_EDIT, ID_RESYNC_UPDOWN, ID_STEP_EDIT, ID_VERSION, RANGE_SPECS, RangeSpec,
    SETTINGS_EX_STYLE, SETTINGS_STYLE, apply, compute_placement, configure_combo_height,
    configure_updowns, dpi_from_wparam, font_height_for_dpi, is_section_header, relayout,
    target_monitor, version_label,
};
use super::measure::GdiMeasure;
use super::plan::plan_layout;

// ─────────────────────────────────────────────────────────────────────────────
// Posted Messages
// ─────────────────────────────────────────────────────────────────────────────

/// Re-populate every control from a fresh `Box<SettingsSnapshot>` carried in
/// `lparam`. See [`SettingsSinkImpl::post_boxed`] for the ownership contract.
pub(super) const WM_APP_SETTINGS_REFRESH: u32 = WM_APP + 1;
/// Bring the window to the foreground; no payload.
pub(super) const WM_APP_SETTINGS_FOCUS: u32 = WM_APP + 2;
/// Show a hotkey registration error, a `Box<String>` carried in `lparam`.
/// See [`SettingsSinkImpl::post_boxed`] for the ownership contract.
pub(super) const WM_APP_SETTINGS_HK_ERROR: u32 = WM_APP + 3;
/// Show a non-error hotkey notice, a `Box<String>` carried in `lparam`, same
/// ownership contract as [`WM_APP_SETTINGS_HK_ERROR`].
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
// Window Class Registration
// ─────────────────────────────────────────────────────────────────────────────

/// Window class of the settings window itself. Registered by this module
/// rather than taken from a dialog resource — the window is a plain
/// top-level, not a real dialog.
const SETTINGS_CLASS_NAME: PCWSTR = w!("DarkBrightSettings");

/// Ensures the settings window class is registered exactly once, and
/// remembers the outcome so a second attempt reports the original failure
/// rather than retrying.
static REGISTER_CLASS_ONCE: OnceLock<Result<()>> = OnceLock::new();

/// Registers the settings window class exactly once, including the
/// `InitCommonControlsEx` call the spinner/link controls need.
///
/// # Errors
///
/// Returns `BrightnessError::WindowsApi` if `GetModuleHandleW` or
/// `RegisterClassExW` fails.
fn ensure_settings_class_registered() -> Result<PCWSTR> {
    REGISTER_CLASS_ONCE
        .get_or_init(|| unsafe {
            let icce = INITCOMMONCONTROLSEX {
                dwSize: u32::try_from(std::mem::size_of::<INITCOMMONCONTROLSEX>()).unwrap_or(0),
                dwICC: ICC_UPDOWN_CLASS | ICC_LINK_CLASS | ICC_STANDARD_CLASSES,
            };
            let _ = InitCommonControlsEx(&raw const icce);

            let hinstance = GetModuleHandleW(None).map_err(|e| {
                BrightnessError::windows_api("GetModuleHandleW", e.code().0.cast_unsigned())
            })?;

            // Best-effort: an arrow cursor is a cosmetic nicety, not worth
            // failing class registration over.
            let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

            let wnd_class = WNDCLASSEXW {
                cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>()).unwrap_or(0),
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: cursor,
                hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
                lpszClassName: SETTINGS_CLASS_NAME,
                ..Default::default()
            };

            if RegisterClassExW(&raw const wnd_class) == 0 {
                return Err(last_error_as_brightness_error("RegisterClassExW"));
            }
            Ok(())
        })
        .as_ref()
        .map_err(|e| BrightnessError::windows_api(format!("class registration failed: {e}"), 0))?;

    Ok(SETTINGS_CLASS_NAME)
}

/// Window class of the two hotkey capture controls. A custom class rather
/// than an `EDIT`, because the control has to swallow every key it is given
/// instead of typing it.
const CAPTURE_CLASS_NAME: PCWSTR = w!("DarkBrightHotkeyCapture");

/// Same register-once-and-remember role as [`REGISTER_CLASS_ONCE`], for the
/// capture control's class.
static REGISTER_CAPTURE_CLASS_ONCE: OnceLock<Result<()>> = OnceLock::new();

/// Registers the hotkey capture control's window class exactly once.
/// `CS_HREDRAW | CS_VREDRAW` matches every other custom-draw window in this
/// crate ([`osd.rs`](super::super::osd)): the control's whole client area is text,
/// so any resize (a later DPI-change task) must repaint it fully rather than
/// keeping stale pixels in a corner GDI didn't think needed erasing. The
/// class background brush is `COLOR_WINDOW` (the same white/themed-window
/// colour a real `EDIT` control paints), so `WM_ERASEBKGND`'s default
/// handling alone gets the backdrop right; [`paint_capture`] only ever draws
/// text and the focus rectangle on top of it.
///
/// # Errors
///
/// Returns `BrightnessError::WindowsApi` if `GetModuleHandleW` or
/// `RegisterClassExW` fails.
fn ensure_capture_class_registered() -> Result<PCWSTR> {
    REGISTER_CAPTURE_CLASS_ONCE
        .get_or_init(|| unsafe {
            let hinstance = GetModuleHandleW(None).map_err(|e| {
                BrightnessError::windows_api("GetModuleHandleW", e.code().0.cast_unsigned())
            })?;

            // Best-effort, matching ensure_settings_class_registered: an
            // arrow cursor is cosmetic, not worth failing registration over.
            let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

            let wnd_class = WNDCLASSEXW {
                cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>()).unwrap_or(0),
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(capture_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: cursor,
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                lpszClassName: CAPTURE_CLASS_NAME,
                ..Default::default()
            };

            if RegisterClassExW(&raw const wnd_class) == 0 {
                return Err(last_error_as_brightness_error("RegisterClassExW"));
            }
            Ok(())
        })
        .as_ref()
        .map_err(|e| {
            BrightnessError::windows_api(format!("capture class registration failed: {e}"), 0)
        })?;

    Ok(CAPTURE_CLASS_NAME)
}

// ─────────────────────────────────────────────────────────────────────────────
// Fonts
// ─────────────────────────────────────────────────────────────────────────────

/// Base UI font point size at 96 DPI; see [`font_height_for_dpi`].
const BASE_FONT_POINT_SIZE: i32 = 9;

/// Builds a font in `face` at `dpi` with the given `weight` (`FW_NORMAL` for
/// every control, `FW_BOLD` for the four section-header labels — a plain
/// `WM_SETFONT` with the regular font would render "bold" labels as
/// ordinary text, defeating the group-box-caption substitute the module doc
/// comment describes). `face` is [`ui_face`]'s answer for the window's
/// language.
pub(super) fn build_font(dpi: u32, weight: FONT_WEIGHT, face: &str) -> HFONT {
    let logfont = LOGFONTW {
        lfHeight: font_height_for_dpi(BASE_FONT_POINT_SIZE, dpi),
        lfWeight: i32::try_from(weight.0).unwrap_or(400),
        lfCharSet: DEFAULT_CHARSET,
        lfOutPrecision: OUT_DEFAULT_PRECIS,
        lfClipPrecision: CLIP_DEFAULT_PRECIS,
        lfQuality: DEFAULT_QUALITY,
        lfPitchAndFamily: VARIABLE_PITCH.0 | FF_SWISS.0,
        lfFaceName: logfont_face(face),
        ..Default::default()
    };

    let font = unsafe { CreateFontIndirectW(&raw const logfont) };
    if font.is_invalid() {
        log::warn!("CreateFontIndirectW failed; settings controls fall back to the system font");
    }
    font
}

// ─────────────────────────────────────────────────────────────────────────────
// Control Creation
// ─────────────────────────────────────────────────────────────────────────────

/// Log level dropdown entries, in the order `CB_ADDSTRING` inserts them —
/// index into this array is the combo selection index. The stored config
/// values: never translated, since `log::LevelFilter` parses these and a
/// user editing `config.json` by hand needs to see them.
const LOG_LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// What the log level picker shows for the entry at `index`, falling back to
/// the first level for an index outside `LOG_LEVELS`.
fn log_level_display(s: &Strings, index: usize) -> &'static str {
    match index {
        1 => s.log_level_warn,
        2 => s.log_level_info,
        3 => s.log_level_debug,
        4 => s.log_level_trace,
        _ => s.log_level_error,
    }
}

/// The language picker's entries: "System default" in the current language,
/// then every language in its own name, in `Lang::ALL` order.
pub(super) fn language_combo_entries(s: &Strings) -> Vec<&'static str> {
    std::iter::once(s.language_system_default)
        .chain(Lang::ALL.iter().map(|lang| lang.native_name()))
        .collect()
}

/// Combo index of a language choice: 0 is "System default", then
/// `Lang::ALL` order shifted by one.
fn language_setting_index(setting: LanguageSetting) -> usize {
    match setting {
        LanguageSetting::System => 0,
        LanguageSetting::Fixed(lang) => lang.index() + 1,
    }
}

/// Inverse of [`language_setting_index`]; `None` outside the entries.
fn language_setting_from_index(index: usize) -> Option<LanguageSetting> {
    match index {
        0 => Some(LanguageSetting::System),
        n => Lang::from_index(n - 1).map(LanguageSetting::Fixed),
    }
}

/// The log-level picker's entries, in `LOG_LEVELS` order.
pub(super) fn log_level_combo_entries(s: &Strings) -> Vec<&'static str> {
    (0..LOG_LEVELS.len())
        .map(|index| log_level_display(s, index))
        .collect()
}

/// Empties the combo `id` and inserts `entries` in order.
fn fill_combo(hwnd: HWND, id: u16, entries: &[&str]) {
    let Ok(combo) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return;
    };
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, None, None);
    }
    for entry in entries {
        let wide_entry = wide(entry);
        // SAFETY: `CB_ADDSTRING` copies the NUL-terminated string `lparam`
        // points at into the combo's own storage; the message is sent, not
        // posted, so `wide_entry` still owns that buffer while it happens.
        unsafe {
            SendMessageW(
                combo,
                CB_ADDSTRING,
                None,
                Some(LPARAM(
                    wide_entry.as_ptr().expose_provenance().cast_signed(),
                )),
            );
        }
    }
}

/// Selects entry `index` of the combo `id`.
fn set_combo_index(hwnd: HWND, id: u16, index: usize) {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return;
    };
    unsafe {
        SendMessageW(child, CB_SETCURSEL, Some(WPARAM(index)), None);
    }
}

/// The combo's selected index, `None` when nothing is selected (`CB_ERR`).
fn combo_selected_index(hwnd: HWND, id: u16) -> Option<usize> {
    let child = unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }.ok()?;
    let index = unsafe { SendMessageW(child, CB_GETCURSEL, None, None) }.0;
    usize::try_from(index).ok()
}

/// UTF-16, NUL-terminated encoding of `s` for a `PCWSTR` argument that only
/// needs to live for the duration of one FFI call.
pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Creates every control in [`CONTROLS`] as a child of `hwnd`, at a
/// placeholder position — the layout plan positions them all afterward — and
/// applies the matching font. Best-effort per control: a single failed
/// `CreateWindowExW` is logged and skipped rather than aborting the whole
/// window, matching how the rest of this crate degrades a UI by one element
/// rather than failing outright.
fn create_controls(
    hwnd: HWND,
    hinstance: HINSTANCE,
    font_regular: HFONT,
    font_bold: HFONT,
    lang: Lang,
) {
    let s = strings(lang);
    for spec in CONTROLS {
        let class = match spec.class {
            "STATIC" => WC_STATIC,
            "BUTTON" => WC_BUTTON,
            "EDIT" => WC_EDIT,
            "COMBOBOX" => WC_COMBOBOX,
            "msctls_updown32" => UPDOWN_CLASS,
            "SysLink" => WC_LINK,
            "HOTKEY_CAPTURE" => match ensure_capture_class_registered() {
                Ok(name) => name,
                Err(e) => {
                    log::error!(error:% = e; "Failed to register hotkey capture control class");
                    continue;
                }
            },
            other => {
                log::error!(class = other; "Unknown settings control class in layout table");
                continue;
            }
        };

        // Every control's caption is a constant in the layout table except
        // the version line, whose text only exists once the build has run.
        let text = if spec.id == ID_VERSION {
            wide(&version_label())
        } else {
            let label = spec
                .text
                .map_or(String::new(), |key| s.get(key).to_string());
            wide(&label)
        };
        let id = HMENU(std::ptr::without_provenance_mut(usize::from(spec.id)));
        let style = WINDOW_STYLE(spec.style) | WS_CHILD | WS_VISIBLE;

        let child = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR(text.as_ptr()),
                style,
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(id),
                Some(hinstance),
                None,
            )
        };

        let Ok(child) = child else {
            log::warn!(id = spec.id, class = spec.class; "Failed to create settings control");
            continue;
        };

        let font = if is_section_header(spec.id) {
            font_bold
        } else {
            font_regular
        };
        unsafe {
            SendMessageW(
                child,
                WM_SETFONT,
                Some(WPARAM(font.0.expose_provenance())),
                Some(LPARAM(1)),
            );
        }

        match spec.id {
            ID_LOG_LEVEL => fill_combo(hwnd, spec.id, &log_level_combo_entries(s)),
            ID_LANGUAGE => fill_combo(hwnd, spec.id, &language_combo_entries(s)),
            _ => {}
        }

        // Dark-mode paint subclasses, installed once here regardless of the
        // window's current theme — each subclass proc reads the live dark
        // flag itself on every paint, so nothing needs reinstalling when
        // WM_SETTINGCHANGE flips it later. See dark.rs's module doc comment
        // for why these three classes are hand-painted instead of themed.
        match spec.class {
            "EDIT" => dark::install_edit_border_subclass(child),
            "COMBOBOX" => dark::install_combo_subclass(child),
            "msctls_updown32" => dark::install_updown_subclass(child),
            _ => {}
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Populating Controls
// ─────────────────────────────────────────────────────────────────────────────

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
fn set_checked(hwnd: HWND, id: u16, checked: bool) {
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

/// Index of `level` (case-insensitive) into [`LOG_LEVELS`], matching how
/// `core/config.rs` parses `file_level` via `log::LevelFilter`.
fn log_level_index(level: &str) -> Option<usize> {
    LOG_LEVELS
        .iter()
        .position(|candidate| candidate.eq_ignore_ascii_case(level))
}

/// Selects the combo entry matching `level`; leaves the current selection
/// untouched if `level` does not match one of [`LOG_LEVELS`].
fn set_combo_selection(hwnd: HWND, id: u16, level: &str) {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return;
    };
    let Some(index) = log_level_index(level) else {
        log::debug!(level; "Unknown file log level; leaving combo selection unchanged");
        return;
    };
    unsafe {
        SendMessageW(child, CB_SETCURSEL, Some(WPARAM(index)), None);
    }
}

/// Re-populates every value control from `snap`, plus the autostart
/// checkbox from the live registry state — not part of `SettingsSnapshot`,
/// since autostart's source of truth is the registry, not `config.json`.
///
/// Notifications are suppressed for the whole population, not per field, via
/// [`SUPPRESS_NOTIFICATIONS`] (kept out of `WindowState`/its `RefCell` on
/// purpose — see that thread-local's doc comment): a programmatic
/// re-display — creation's first values, or a later `WM_APP_SETTINGS_REFRESH`
/// (restore-defaults, a hotkey revert) — must never be mistaken for a value
/// the user is actively committing.
fn apply_snapshot(state: &WindowState, snap: &SettingsSnapshot) {
    SUPPRESS_NOTIFICATIONS.with(|s| s.set(true));

    set_text(state.hwnd, ID_STEP_EDIT, &snap.step_percent.to_string());
    set_text(
        state.hwnd,
        ID_OSD_TIMEOUT_EDIT,
        &snap.osd_timeout_ms.to_string(),
    );
    set_text(
        state.hwnd,
        ID_OSD_OPACITY_EDIT,
        &snap.osd_opacity_percent.to_string(),
    );

    // The field itself never shows 0 — only the checkbox does — so a
    // disabled field displays the remembered/default value, grayed out,
    // rather than a literal "0" a user could mistake for a real setting.
    let periodic_remembered = remembered_seconds(
        snap.refresh_periodic_seconds,
        DEFAULT_REFRESH_PERIODIC_SECONDS,
    );
    let inactivity_remembered = remembered_seconds(
        snap.refresh_inactivity_seconds,
        DEFAULT_REFRESH_INACTIVITY_SECONDS,
    );
    let periodic_checked = snap.refresh_periodic_seconds != 0;
    let inactivity_checked = snap.refresh_inactivity_seconds != 0;

    set_checked(state.hwnd, ID_RESYNC_CHECK, periodic_checked);
    set_text(state.hwnd, ID_RESYNC_EDIT, &periodic_remembered.to_string());
    // Enabled state is display, exactly like the checkbox and the text next
    // to it — it must come from the snapshot on every population, not only
    // from a click. Left out originally, this let a disabled field survive
    // a refresh (restore-defaults, a hotkey revert) as checked-but-dead
    // (from a stale enabled state a click had set before the refresh) or
    // unchecked-but-live (never disabled in the first place).
    enable_control(state.hwnd, ID_RESYNC_EDIT, periodic_checked);
    enable_control(state.hwnd, ID_RESYNC_UPDOWN, periodic_checked);

    set_checked(state.hwnd, ID_INACT_CHECK, inactivity_checked);
    set_text(
        state.hwnd,
        ID_INACT_EDIT,
        &inactivity_remembered.to_string(),
    );
    enable_control(state.hwnd, ID_INACT_EDIT, inactivity_checked);
    enable_control(state.hwnd, ID_INACT_UPDOWN, inactivity_checked);

    set_text(state.hwnd, ID_HK_UP, &snap.hotkey_up);
    set_text(state.hwnd, ID_HK_DOWN, &snap.hotkey_down);
    set_checked(state.hwnd, ID_INTERCEPT, snap.intercept_brightness_keys);

    set_checked(state.hwnd, ID_LOG_CHECK, snap.file_log_enabled);
    set_combo_selection(state.hwnd, ID_LOG_LEVEL, &snap.file_log_level);
    enable_control(state.hwnd, ID_LOG_LEVEL, snap.file_log_enabled);

    // `snap.lang` is deliberately not applied: the language cell has two
    // writers, creation and WM_APP_SETTINGS_LANG, so labels and
    // window_strings() can never disagree. A refresh only re-displays values.
    set_combo_index(
        state.hwnd,
        ID_LANGUAGE,
        language_setting_index(snap.language),
    );

    set_checked(state.hwnd, ID_AUTOSTART, autostart::is_enabled());

    // Re-derive session memory from what was just displayed, so a later
    // uncheck-then-recheck in this same session restores *this* value, not
    // one left over from before the refresh. Only overwrite when the
    // snapshot actually carries a nonzero value: a disabled field's
    // snapshot value is 0, and it must not clobber the value the user had
    // remembered from before it was unchecked.
    if periodic_checked {
        state.last_periodic.set(periodic_remembered);
    }
    if inactivity_checked {
        state.last_inactivity.set(inactivity_remembered);
    }

    // Seed "what was last posted" from what was just displayed, so a user
    // who tabs through the dialog right after it opens or refreshes,
    // without editing anything, is correctly seen as having changed
    // nothing — the same invariant commit_numeric_field relies on for
    // every later commit.
    state
        .last_posted_step
        .set(Some(u32::from(snap.step_percent)));
    state.last_posted_timeout.set(Some(snap.osd_timeout_ms));
    state
        .last_posted_opacity
        .set(Some(u32::from(snap.osd_opacity_percent)));
    state.last_posted_periodic.set(Some(periodic_remembered));
    state
        .last_posted_inactivity
        .set(Some(inactivity_remembered));

    SUPPRESS_NOTIFICATIONS.with(|s| s.set(false));
}

// ─────────────────────────────────────────────────────────────────────────────
// Window State & Message Loop
// ─────────────────────────────────────────────────────────────────────────────

/// Per-window state, set once creation finishes and cleared on `WM_DESTROY`.
/// Lives in a thread-local because the window's own dedicated thread is the
/// only thread that ever touches it, and a plain `extern "system"` wndproc
/// has no other way to reach it — the same pattern `tray.rs`/`osd.rs` use
/// for their thread-local render/sender state. Every field except the thirteen
/// `Cell`s is written once (at construction) and only ever read afterward,
/// which is what lets every reader below use `RefCell::borrow` (any number
/// of these can be held at once) instead of `borrow_mut` (which panics if a
/// second one is attempted while the first is still live); the `Cell`
/// fields are mutated through that same shared borrow via their own
/// interior mutability, so they don't need one either — see
/// [`with_window_state`] for the invariant that keeps this sound.
pub(super) struct WindowState {
    pub(super) hwnd: HWND,
    /// The language every label is currently rendered in. Written at
    /// creation from the snapshot and by the language message; nothing else.
    pub(super) lang: Cell<Lang>,
    sender: Sender<BrightnessMessage>,
    /// The current-DPI regular-weight font, read live by every paint path
    /// that draws text with it (the hotkey capture fields, the combo's
    /// custom paint, `dark.rs`'s checkbox custom-draw) — a `Cell` so
    /// [`handle_dpichanged`] can swap it in through the same shared borrow
    /// every other reader here uses, no `borrow_mut` required.
    pub(super) font_regular: Cell<HFONT>,
    /// Same rationale as [`WindowState::font_regular`], for the four
    /// section-header labels' bold font.
    font_bold: Cell<HFONT>,
    /// The DPI every control is currently laid out and sized for — the
    /// window's creation DPI until the first `WM_DPICHANGED`, updated by
    /// [`handle_dpichanged`] on every one after that.
    dpi: Cell<u32>,
    /// Whether the window is currently painting dark — recomputed on
    /// `WM_SETTINGCHANGE`'s `"ImmersiveColorSet"` broadcast (see
    /// [`dark::apply_theme`]) and read by every custom-draw path and
    /// `WM_CTLCOLOR*` handler this window has.
    pub(super) dark: Cell<bool>,
    /// The dark-mode background brushes, created once at window creation and
    /// freed on `WM_DESTROY` — see [`dark::Palette`].
    pub(super) palette: dark::Palette,
    /// The child control that held keyboard focus the last time this window
    /// was deactivated, as an `isize` handle (same convention as the sink's
    /// handle slot) — `0` for "none recorded yet". This window
    /// is a plain top-level, not a real dialog, so nothing else remembers
    /// which control the keyboard was in once activation moves away and
    /// back; see `restore_focus` for how it is used and
    /// `focusable_child` for why a stale or now-disabled handle here is
    /// never trusted blindly.
    last_focus: Cell<isize>,
    /// Last non-zero periodic-resync value the dialog has shown this
    /// session — what re-checking "Resync brightness every" restores.
    last_periodic: Cell<u32>,
    /// Same session memory for "Resync after ... of inactivity".
    last_inactivity: Cell<u32>,
    /// What `commit_numeric_field` last actually posted for each of the
    /// five numeric fields — `None` until the first real post this session.
    /// `apply_snapshot` seeds these from what it just displayed (so a
    /// tab-through right after opening isn't a "change" either), and
    /// `commit_numeric_field` compares its clamped value against the
    /// matching cell to skip a redundant `SettingChange`: tabbing through
    /// without editing, or the spurious `EN_KILLFOCUS` a spinner click
    /// fires when it steals focus from the edit right before its own
    /// `UDN_DELTAPOS`, would otherwise both post twice for one real change.
    last_posted_step: Cell<Option<u32>>,
    last_posted_timeout: Cell<Option<u32>>,
    last_posted_opacity: Cell<Option<u32>>,
    last_posted_periodic: Cell<Option<u32>>,
    last_posted_inactivity: Cell<Option<u32>>,
    /// Which fixed message (if any) the hotkey status line (`ID_HK_ERROR`)
    /// currently shows — set everywhere that line's text is set (here and in
    /// `capture.rs`), and read by [`handle_language_message`] to redraw the
    /// line in the new language rather than leave it in the old one. `None`
    /// covers both an empty line and a message [`HotkeyStatusKey`] cannot
    /// reproduce (it embeds runtime detail), which a switch clears instead.
    pub(super) hotkey_status_key: Cell<Option<HotkeyStatusKey>>,
    /// Whether that line's message is an error or a notice, stored next to
    /// its text wherever the text is set and read when the line is painted.
    /// A language switch leaves it alone: the redrawn message is the same
    /// one, only in other words.
    pub(super) hotkey_status_tone: Cell<HotkeyStatusTone>,
    /// The icons the title bar, taskbar button and Alt+Tab entry show, loaded
    /// for the window's DPI and replaced on `WM_DPICHANGED`. `None` only if
    /// the first load failed, which leaves Windows' generic icon in place.
    icons: Cell<Option<WindowIcons>>,
}

/// Whether the hotkey status line reports a failure or only informs. It
/// decides the line's colour, not its text: red for an error, the hint grey
/// for a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HotkeyStatusTone {
    /// A failed registration or a rejected capture.
    Error,
    /// Information only — the hotkeys still work, as when brightness keys
    /// cannot be intercepted.
    Notice,
}

thread_local! {
    /// The open window's [`WindowState`], or `None` before creation finishes
    /// and after `WM_DESTROY`. Reached through [`with_window_state`], never
    /// borrowed directly.
    static WINDOW_STATE: RefCell<Option<WindowState>> = const { RefCell::new(None) };

    /// Set for the duration of `apply_snapshot`, so an edit/checkbox/combo
    /// handler can tell a value it is being asked to *display* apart from
    /// one a person just committed. Deliberately not a `WindowState` field:
    /// `SetWindowTextW` on an `EDIT` control synchronously sends
    /// `EN_CHANGE` back through `WM_COMMAND` before it returns, re-entering
    /// `settings_wnd_proc` while `apply_snapshot` is still on the stack. If
    /// that live-edit handling lived behind `WINDOW_STATE`'s `RefCell` it
    /// would need a `borrow_mut` at exactly the moment a re-entrant
    /// `borrow` from the same re-entrant call is already outstanding —
    /// panicking on every single population. A separate `Cell` sidesteps
    /// the question entirely: no borrow to conflict with.
    static SUPPRESS_NOTIFICATIONS: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with the open window's state, if any. The single choke point
/// for reaching [`WINDOW_STATE`] from a control-wiring handler.
///
/// `RefCell::borrow` (used here) allows any number of live shared borrows
/// at once, so a Win32 call inside `f` that re-enters `settings_wnd_proc` —
/// `SetWindowTextW` on an edit is the one this module actually exercises,
/// via the `EN_CHANGE` it synchronously fires — is safe exactly because
/// that re-entry only ever takes another shared `borrow()` in turn
/// (`EN_CHANGE` is unwired, so the reentrant `WM_COMMAND` does nothing
/// further). What is *not* safe is a `borrow_mut()` taken while any borrow
/// — including one further up the very call stack a re-entrant path is
/// on — is still live: that panics immediately. [`release_window_state`] and
/// [`create_settings_window`]'s initial population are the only two places
/// in this module that take one, and each is safe for its own reason (see
/// their doc comments) — a third `borrow_mut` anywhere in this module's
/// call graph would need the same scrutiny, or today's harmless nesting
/// turns into a live panic the moment it executes. The panic would be
/// contained (see [`guard`](super::guard)) and cost the window rather than
/// the app, which is no reason to add one lightly: a test pins the count at
/// two.
///
/// `MessageBoxW`/`DestroyWindow` are still always called with no borrow
/// held (see `confirm_restore_defaults`, `show_owned_error_message_box`) —
/// not because a shared borrow across them would panic today, but because
/// they pump the *entire* message queue rather than firing one synchronous
/// notification, which is a much larger reentrant surface to keep
/// reasoning about; callers should keep doing that for anything beyond a
/// single synchronous control notification, even though it isn't the
/// invariant that actually has to hold.
pub(super) fn with_window_state(f: impl FnOnce(&WindowState)) {
    WINDOW_STATE.with(|s| {
        if let Some(state) = s.borrow().as_ref() {
            f(state);
        }
    });
}

/// The string table in the settings window's language, falling back to the
/// default language when the window state is not reachable.
pub(super) fn window_strings() -> &'static Strings {
    let mut lang = Lang::default();
    with_window_state(|state| lang = state.lang.get());
    strings(lang)
}

// ─────────────────────────────────────────────────────────────────────────────
// Focus Bookkeeping (WM_ACTIVATE / WM_SETFOCUS)
// ─────────────────────────────────────────────────────────────────────────────
// A plain CreateWindowExW top-level gets none of a dialog manager's focus
// bookkeeping, so the functions below do it by hand: save the focused child
// on deactivate, restore it (or fall back to the first tab stop) on
// reactivate, and self-heal on WM_SETFOCUS. See docs/architecture.md §14,
// "Focus save/restore", for why focus would otherwise get stuck.

/// Whether `hwnd` is a live, focusable child of `state.hwnd` — still a real
/// window, still a descendant, and not disabled. A handle saved earlier in
/// the session can fail any of the three (the control was destroyed, or has
/// since been disabled by a checkbox toggle), in which case restoring focus
/// to it would either no-op or land on the wrong control.
fn focusable_child(state: &WindowState, hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && unsafe { IsChild(state.hwnd, hwnd) }.as_bool()
        && unsafe { IsWindowEnabled(hwnd) }.as_bool()
}

/// Restores keyboard focus to whichever child last had it, falling back to
/// the first tab stop when there is none recorded or it is no longer a live,
/// enabled child (see [`focusable_child`]). Used both when the window
/// regains activation and, as a backstop, whenever focus lands on the
/// top-level window itself.
fn restore_focus(state: &WindowState) {
    let saved = hwnd_from_isize(state.last_focus.get());
    let target = if focusable_child(state, saved) {
        Some(saved)
    } else {
        unsafe { GetNextDlgTabItem(state.hwnd, None, false) }.ok()
    };
    if let Some(target) = target {
        unsafe {
            let _ = SetFocus(Some(target));
        }
    }
}

/// `WM_ACTIVATE`: on deactivate, remember whichever child currently holds
/// focus (nothing to remember if focus was already on the top level or
/// outside this window entirely); on (re)activate, hand focus back via
/// [`restore_focus`]. This is the canonical Win32 recipe for a non-dialog
/// top-level window and covers both a modal `MessageBoxW` returning control
/// to its owner and plain Alt+Tab reactivation — both are, from this
/// window's point of view, just activation changing away and back.
fn handle_activate(state: &WindowState, wparam: WPARAM) {
    let state_word = u32::try_from(wparam.0 & 0xFFFF).unwrap_or(WA_INACTIVE);
    if state_word == WA_INACTIVE {
        let focused = unsafe { GetFocus() };
        if focusable_child(state, focused) {
            state.last_focus.set(hwnd_to_isize(focused));
        }
    } else {
        restore_focus(state);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// DPI Change (WM_DPICHANGED)
// ─────────────────────────────────────────────────────────────────────────────

/// `WM_DPICHANGED`: the window moved to a monitor with a different DPI (or,
/// on a single monitor, its scale factor changed live). `wparam`'s low word
/// is the new DPI; `lparam` points at Windows' suggested new window rect,
/// already sized and positioned for that DPI on the target monitor.
///
/// A change caught up with after the handler's own resizes is applied with
/// the rect Windows suggested for it, so the window lands on that monitor.
fn handle_dpichanged(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    let suggested_ptr: *const RECT = std::ptr::with_exposed_provenance(lparam.0.cast_unsigned());
    let change = DpiChange {
        dpi: dpi_from_wparam(wparam.0),
        // SAFETY: `WM_DPICHANGED` documents `lParam` as a `RECT` with the
        // suggested new window rect; the sender owns it for the duration of
        // the message and it is copied out here. `as_ref` guards against null.
        suggested: unsafe { suggested_ptr.as_ref() }.copied(),
    };
    let Some(guard) = DpiChangeGuard::try_enter(change) else {
        return;
    };
    apply_dpi_change(hwnd, change);
    // One catch-up at most: a window resting on a monitor boundary could
    // otherwise flip between the two DPIs for good.
    if let Some(missed) = guard.take_missed(change.dpi) {
        log::debug!(dpi = change.dpi, missed_dpi = missed.dpi; "Settings window missed a DPI change; laying out again");
        apply_dpi_change(hwnd, missed);
        if let Some(still) = guard.take_missed(missed.dpi) {
            log::warn!(dpi = missed.dpi, missed_dpi = still.dpi; "Settings window DPI still changing; keeping the last layout");
        }
    }
}

/// Moves the window to the rect Windows suggested for `change` and lays it
/// out for its DPI: fonts ([`rebuild_fonts`]), icons, every control
/// ([`relayout`]) and the combo's item height.
fn apply_dpi_change(hwnd: HWND, change: DpiChange) {
    if let Some(suggested) = change.suggested {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    let dpi = change.dpi;
    let mut lang = Lang::default();
    with_window_state(|state| {
        state.dpi.set(dpi);
        lang = state.lang.get();

        rebuild_fonts(state, dpi, ui_face(lang));
        // `set_window_icons` has already handed the window the new pair, so
        // the pair it replaces can be freed here.
        if let Some(icons) = set_window_icons(state.hwnd, dpi) {
            drop(state.icons.replace(Some(icons)));
        }
    });

    relayout(hwnd, dpi, lang);
    // After the fonts and the reflow: the combo's item height is
    // font-driven.
    configure_combo_height(hwnd);
}

/// Rebuilds both fonts in `face` at `dpi` and moves every control onto them:
/// what a DPI change does for the new size and a language switch for a
/// language drawn in another face.
///
/// The new handles are swapped into [`WindowState`] before `WM_SETFONT` goes
/// to any control, so a paint reentered synchronously from that message —
/// the checkbox custom-draw, the combo, the capture fields, all of which
/// read the `WindowState` font directly rather than a control's own stored
/// one — already sees the new handle, never a stale one. The old handles are
/// freed last.
///
/// If either font cannot be created the window keeps the pair it has: fonts
/// of the old size or face still draw, a null handle would not.
///
/// Every measurement taken in the old fonts is stale afterwards; the caller
/// follows up with [`relayout`] and [`configure_combo_height`].
fn rebuild_fonts(state: &WindowState, dpi: u32, face: &str) {
    let new_regular = build_font(dpi, FW_NORMAL, face);
    let new_bold = build_font(dpi, FW_BOLD, face);
    if new_regular.is_invalid() || new_bold.is_invalid() {
        // SAFETY: both handles were created just above and nothing has been
        // told about them yet; whichever one exists is released once.
        unsafe {
            if !new_regular.is_invalid() {
                let _ = DeleteObject(new_regular.into());
            }
            if !new_bold.is_invalid() {
                let _ = DeleteObject(new_bold.into());
            }
        }
        return;
    }
    let old_regular = state.font_regular.replace(new_regular);
    let old_bold = state.font_bold.replace(new_bold);

    for spec in CONTROLS {
        let Ok(child) = (unsafe { GetDlgItem(Some(state.hwnd), i32::from(spec.id)) }) else {
            continue;
        };
        let font = if is_section_header(spec.id) {
            new_bold
        } else {
            new_regular
        };
        unsafe {
            SendMessageW(
                child,
                WM_SETFONT,
                Some(WPARAM(font.0.expose_provenance())),
                Some(LPARAM(1)),
            );
        }
    }

    // SAFETY: freeing the fonts the window owned until a moment ago. The
    // position of this block is the invariant: GDI requires a font outlive
    // the last `WM_SETFONT` that points at it, and the loop above has just
    // moved every control onto the new handles.
    unsafe {
        let _ = DeleteObject(old_regular.into());
        let _ = DeleteObject(old_bold.into());
    }
}

/// One `WM_DPICHANGED`: the new DPI and the window rect Windows suggested.
#[derive(Debug, Clone, Copy, PartialEq)]
struct DpiChange {
    dpi: u32,
    suggested: Option<RECT>,
}

thread_local! {
    static IN_DPI_CHANGE: Cell<bool> = const { Cell::new(false) };
    static DROPPED_DPI_CHANGE: Cell<Option<DpiChange>> = const { Cell::new(None) };
}

/// Marks a `WM_DPICHANGED` as being handled; one nested inside it is set aside
/// for [`take_missed`] ("Settings Window" in `docs/architecture.md`). A guard
/// because a flag left set would swallow every later DPI change.
///
/// [`take_missed`]: DpiChangeGuard::take_missed
struct DpiChangeGuard;

impl DpiChangeGuard {
    /// The guard for `change`, or `None` if another change is being handled,
    /// in which case `change` is kept as the latest one dropped.
    fn try_enter(change: DpiChange) -> Option<Self> {
        if IN_DPI_CHANGE.with(Cell::get) {
            DROPPED_DPI_CHANGE.with(|dropped| dropped.set(Some(change)));
            return None;
        }
        IN_DPI_CHANGE.with(|flag| flag.set(true));
        DROPPED_DPI_CHANGE.with(|dropped| dropped.set(None));
        Some(Self)
    }

    /// The latest change dropped since the last call, unless it leads back to
    /// `laid_out`, the DPI the window was just laid out for.
    #[expect(
        clippy::unused_self,
        reason = "only the pass holding the guard may catch up; the state is thread-local"
    )]
    fn take_missed(&self, laid_out: u32) -> Option<DpiChange> {
        DROPPED_DPI_CHANGE
            .with(Cell::take)
            .filter(|change| change.dpi != laid_out)
    }
}

impl Drop for DpiChangeGuard {
    fn drop(&mut self) {
        IN_DPI_CHANGE.with(|flag| flag.set(false));
    }
}

/// Reclaims ownership of `lparam`'s `Box<SettingsSnapshot>` and applies it.
/// Other half of the contract documented on [`SettingsSinkImpl::post_boxed`].
fn handle_refresh_message(lparam: LPARAM) {
    let ptr: *mut SettingsSnapshot =
        std::ptr::with_exposed_provenance_mut(lparam.0.cast_unsigned());
    // SAFETY: `lparam` is the pointer `post_boxed` produced with
    // `Box::into_raw` for exactly this message id. Exactly one of three
    // mutually exclusive reclaims runs: this one on delivery, `post_boxed`'s
    // own on a failed post, or `drain_pending_payload_messages`' — and that
    // last one only for a message it removed from the queue, which is
    // therefore never delivered here.
    let snapshot = unsafe { Box::from_raw(ptr) };
    with_window_state(|state| apply_snapshot(state, &snapshot));
}

/// Relabels the whole window in the language `wparam` names: every control
/// with a `TextKey`, the title, both pickers (re-filled under the
/// notification guard so the re-fill is never taken for a selection), and
/// the two capture fields, which repaint their wire text through
/// `display_text`. A language drawn in another face than the one it replaces
/// also gets both fonts rebuilt ([`rebuild_fonts`]); between two languages
/// of one face the fonts stay as they are. Every caption having changed,
/// the window then re-measures and resizes to fit the new one — keeping its
/// position, since the user may have dragged it and a caption change is no
/// reason to move it. The hotkey status line redraws too, from whatever
/// [`WindowState::hotkey_status_key`] remembers: a fixed message reappears
/// in the new language, and anything else (an empty line, or a message that
/// embeds runtime detail no key can rebuild) is cleared rather than left in
/// the language it was shown in.
fn handle_language_message(hwnd: HWND, wparam: WPARAM) {
    let Some(lang) = Lang::from_index(wparam.0) else {
        log::warn!(index = wparam.0; "Ignoring settings language update with an unknown index");
        return;
    };
    let mut dpi = 96;
    let mut face_changed = false;
    with_window_state(|state| {
        let previous = state.lang.replace(lang);
        dpi = state.dpi.get();
        let s = strings(lang);

        for spec in CONTROLS {
            if let Some(key) = spec.text {
                set_text(hwnd, spec.id, s.get(key));
            }
        }
        let title = wide(s.window_title);
        // SAFETY: `SetWindowTextW` copies the NUL-terminated string `PCWSTR`
        // points at before it returns, and `title` still owns that buffer for
        // the whole call.
        unsafe {
            let _ = SetWindowTextW(hwnd, PCWSTR(title.as_ptr()));
        }

        SUPPRESS_NOTIFICATIONS.with(|guard| guard.set(true));
        for (id, entries) in [
            (ID_LOG_LEVEL, log_level_combo_entries(s)),
            (ID_LANGUAGE, language_combo_entries(s)),
        ] {
            let selected = combo_selected_index(hwnd, id);
            fill_combo(hwnd, id, &entries);
            if let Some(index) = selected {
                set_combo_index(hwnd, id, index);
            }
        }
        SUPPRESS_NOTIFICATIONS.with(|guard| guard.set(false));

        for id in [ID_HK_UP, ID_HK_DOWN] {
            if let Ok(child) = unsafe { GetDlgItem(Some(hwnd), i32::from(id)) } {
                unsafe {
                    let _ = InvalidateRect(Some(child), None, true);
                }
            }
        }

        set_text(
            hwnd,
            ID_HK_ERROR,
            hotkey_status_text(state.hotkey_status_key.get(), s),
        );

        // After the captions, so a control that redraws on `WM_SETFONT`
        // already draws the new text in the new face.
        let face = ui_face(lang);
        face_changed = face != ui_face(previous);
        if face_changed {
            rebuild_fonts(state, dpi, face);
        }
    });
    // Outside the borrow above: resizing re-enters this window's message
    // handling, and those handlers read the same window state.
    relayout(hwnd, dpi, lang);
    if face_changed {
        configure_combo_height(hwnd);
    }
}

/// Reclaims ownership of `lparam`'s `Box<String>` and shows it on the
/// hotkey status line. A registration error and a non-error notice share
/// the single `ID_HK_ERROR` control — it is one inline status line, not
/// two — so both go through this same function. `tone` is stored before the
/// text is set, because setting the text repaints the line and the
/// control-colour handler reads the stored tone to choose red for an error or
/// the hint grey for a notice. Same reclaim contract as
/// [`handle_refresh_message`].
///
/// The controller composes `message` already resolved to text, with no key
/// travelling alongside it, so whether it can be redrawn after a later
/// language switch is recovered here by matching it back against the
/// current language's fixed table (`HotkeyStatusKey::matching`) — the
/// controller resolved it from that same table in that same language, so
/// the match is exact whenever the message is one of the fixed ones, and
/// `None` otherwise (a hotkey-thread error string, or the formatted
/// restore-also-failed message).
fn handle_hotkey_message_text(lparam: LPARAM, tone: HotkeyStatusTone) {
    let ptr: *mut String = std::ptr::with_exposed_provenance_mut(lparam.0.cast_unsigned());
    // SAFETY: one delivery, one reclaim, as in [`handle_refresh_message`].
    let message = unsafe { Box::from_raw(ptr) };
    with_window_state(|state| {
        let key = HotkeyStatusKey::matching(&message, strings(state.lang.get()));
        state.hotkey_status_key.set(key);
        state.hotkey_status_tone.set(tone);
        set_text(state.hwnd, ID_HK_ERROR, &message);
    });
}

/// The tone of a status message the controller sent, read from which of the
/// two messages carried it.
fn hotkey_status_tone(msg: u32) -> HotkeyStatusTone {
    if msg == WM_APP_SETTINGS_HK_NOTICE {
        HotkeyStatusTone::Notice
    } else {
        HotkeyStatusTone::Error
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Control Wiring (Instant Apply)
// ─────────────────────────────────────────────────────────────────────────────
// Instant apply, debounce-persisted by the controller — see
// docs/architecture.md §14, "Instant apply, debounced saves". The hotkey
// capture fields (`ID_HK_UP`/`ID_HK_DOWN`) are wired separately, in the
// "Hotkey Capture Control" section below (their own custom-drawn window
// class, not one of the controls this section applies to). The two explainer
// statics below are created with just their text; their colour (grayed, or
// red for an error) comes from `dark.rs`'s `WM_CTLCOLORSTATIC` handling, in
// both light and dark mode.

/// One spinner+edit control pair wired to instant apply: its edit id, valid
/// range (a [`RangeSpec`] from the layout table, keyed by the matching
/// up-down control's id), the checkbox that must be checked before it
/// applies (`None` for the three unconditional fields), how a clamped value
/// becomes the change to post, and — for the two checkbox-gated fields —
/// where to remember it for the session. Both the `EN_KILLFOCUS` and
/// `UDN_DELTAPOS` commit paths dispatch through this one table instead of
/// five hand-written near-copies of the same five steps.
pub(super) struct NumericField {
    edit_id: u16,
    range: &'static RangeSpec,
    checkbox_id: Option<u16>,
    to_change: fn(u32) -> SettingChange,
    remember: Option<fn(&WindowState, u32)>,
    /// Selects this field's slot in `WindowState` for the "what did we last
    /// actually post" comparison `commit_numeric_field` makes before
    /// posting again — see that `Cell` group's doc comment on `WindowState`.
    last_posted: fn(&WindowState) -> &Cell<Option<u32>>,
}

/// The five numeric fields, in tab order. Table-driven so the edit, its
/// spinner, its optional enabling checkbox and the message it produces stay
/// declared in one place; both commit paths (`EN_KILLFOCUS` and
/// `UDN_DELTAPOS`) look their field up here instead of matching on control
/// ids, though the display and checkbox paths still address controls by id.
pub(super) const NUMERIC_FIELDS: &[NumericField] = &[
    NumericField {
        edit_id: ID_STEP_EDIT,
        range: &RANGE_SPECS[0],
        checkbox_id: None,
        to_change: |v| SettingChange::StepPercent(to_u8(v)),
        remember: None,
        last_posted: |state| &state.last_posted_step,
    },
    NumericField {
        edit_id: ID_OSD_TIMEOUT_EDIT,
        range: &RANGE_SPECS[1],
        checkbox_id: None,
        to_change: SettingChange::OsdTimeoutMs,
        remember: None,
        last_posted: |state| &state.last_posted_timeout,
    },
    NumericField {
        edit_id: ID_OSD_OPACITY_EDIT,
        range: &RANGE_SPECS[2],
        checkbox_id: None,
        to_change: |v| SettingChange::OsdOpacityPercent(to_u8(v)),
        remember: None,
        last_posted: |state| &state.last_posted_opacity,
    },
    NumericField {
        edit_id: ID_RESYNC_EDIT,
        range: &RANGE_SPECS[3],
        checkbox_id: Some(ID_RESYNC_CHECK),
        to_change: SettingChange::RefreshPeriodicSeconds,
        remember: Some(|state, v| state.last_periodic.set(v)),
        last_posted: |state| &state.last_posted_periodic,
    },
    NumericField {
        edit_id: ID_INACT_EDIT,
        range: &RANGE_SPECS[4],
        checkbox_id: Some(ID_INACT_CHECK),
        to_change: SettingChange::RefreshInactivitySeconds,
        remember: Some(|state, v| state.last_inactivity.set(v)),
        last_posted: |state| &state.last_posted_inactivity,
    },
];

/// Narrows a clamped value to `u8`, matching the payload
/// `StepPercent`/`OsdOpacityPercent` carry. Every [`NumericField`] range
/// that feeds this stays within `u8`, so the fallback never actually
/// triggers; it exists so a future range change fails safe instead of
/// silently wrapping.
#[must_use]
fn to_u8(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

/// Parses `text` as a decimal integer and clamps it into `[min, max]`.
/// Empty or non-numeric text clamps to `min`; text that parses but
/// overflows `u32` (while still fitting `u64`) clamps to `max` instead of
/// being lumped in with genuinely malformed input — the `u64` intermediate
/// is what tells those two cases apart. The edit controls are
/// `ES_NUMBER`-restricted to digits, so in practice only the empty-field
/// case is reachable; the rest is defensive.
#[must_use]
fn parse_clamped(text: &str, min: u32, max: u32) -> u32 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return min;
    }
    match trimmed.parse::<u64>() {
        Ok(value) => u32::try_from(value.clamp(u64::from(min), u64::from(max))).unwrap_or(max),
        Err(_) => min,
    }
}

/// `pos + delta`, clamped into `[min, max]`. `i64` arithmetic sidesteps
/// `u32` underflow when `delta` is negative (the down arrow) and `pos` is
/// already at `min`.
#[must_use]
fn clamp_after_delta(pos: u32, delta: i32, min: u32, max: u32) -> u32 {
    let next = i64::from(pos) + i64::from(delta);
    u32::try_from(next.clamp(i64::from(min), i64::from(max))).unwrap_or(min)
}

/// What session memory should hold for a checkbox-gated 0-or-value field:
/// `snapshot_value` unchanged if it is nonzero, otherwise `default`. This is
/// the "re-checking after the dialog opened at 0 falls back to the default"
/// rule, applied both at population time and after every later refresh.
#[must_use]
fn remembered_seconds(snapshot_value: u32, default: u32) -> u32 {
    if snapshot_value == 0 {
        default
    } else {
        snapshot_value
    }
}

/// Whether a numeric commit should actually post: yes unless `value` is
/// exactly what was last posted for this field. `None` (nothing posted this
/// session yet, right after population) always counts as a change — there
/// is no prior post to compare against — so this only ever suppresses a
/// genuine repeat: tabbing through a field without editing it, or the
/// `EN_KILLFOCUS` a spinner click fires on its way to its own
/// `UDN_DELTAPOS` (see `WindowState::last_posted_step` and friends).
#[must_use]
fn should_post_numeric(last_posted: Option<u32>, value: u32) -> bool {
    last_posted != Some(value)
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
/// split out because the hotkey capture control (see "Hotkey Capture
/// Control" below) reads its *own* text from inside its wndproc, where there
/// is no parent/id pair to resolve through `GetDlgItem`.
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
fn is_checked(hwnd: HWND, id: u16) -> bool {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return false;
    };
    let result = unsafe { SendMessageW(child, BM_GETCHECK, None, None) };
    u32::try_from(result.0).unwrap_or(0) == BST_CHECKED.0
}

/// Enables or disables a child control via `EnableWindow`. No-op if `id`
/// doesn't exist.
fn enable_control(hwnd: HWND, id: u16, enabled: bool) {
    let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), i32::from(id)) }) else {
        return;
    };
    unsafe {
        let _ = EnableWindow(child, enabled);
    }
}

/// The combo's currently selected log level, if any (`CB_ERR`, when nothing
/// is selected, fails the `usize` conversion and reads as `None`).
fn combo_selected_level(hwnd: HWND, id: u16) -> Option<&'static str> {
    combo_selected_index(hwnd, id)
        .and_then(|i| LOG_LEVELS.get(i))
        .copied()
}

/// Reads `edit_id`'s current text, clamps it into `[min, max]`, writes the
/// normalized text back — so typing `999` becomes `50` on focus loss, not
/// just in the posted value — and returns the clamped value.
fn commit_edit_text(hwnd: HWND, edit_id: u16, min: u32, max: u32) -> u32 {
    let value = parse_clamped(&get_text(hwnd, edit_id), min, max);
    set_text(hwnd, edit_id, &value.to_string());
    value
}

/// Applies a spinner click's `delta` to whatever `edit_id` currently shows,
/// clamps, writes the result back, and returns it. The spinner and edit
/// have no buddy relationship (this window always writes control text
/// itself, including on restore-defaults), so the edit's own displayed
/// text — not the spinner's internal position — is the only value the two
/// controls agree on.
fn commit_spinner_delta(hwnd: HWND, edit_id: u16, min: u32, max: u32, delta: i32) -> u32 {
    let current = parse_clamped(&get_text(hwnd, edit_id), min, max);
    let value = clamp_after_delta(current, delta, min, max);
    set_text(hwnd, edit_id, &value.to_string());
    value
}

/// Whether `field` currently applies: unconditional fields always do;
/// checkbox-gated fields only while their checkbox is checked (matching
/// the disabled edit+updown a user could not have committed through).
fn field_enabled(hwnd: HWND, field: &NumericField) -> bool {
    field.checkbox_id.is_none_or(|cb| is_checked(hwnd, cb))
}

/// Records `value` in session memory (if `field` has any) and posts the
/// change it maps to — unless `value` is exactly what this field last
/// posted, in which case this is a no-op: a "post only if changed" rule for
/// `EN_KILLFOCUS`, which is what keeps a spinner click's `EN_KILLFOCUS`
/// (fired when the click steals focus away from the edit) from applying
/// alongside its own `UDN_DELTAPOS` for the same click.
fn commit_numeric_field(field: &NumericField, value: u32) {
    with_window_state(|state| {
        let last_posted = (field.last_posted)(state);
        if !should_post_numeric(last_posted.get(), value) {
            return;
        }
        last_posted.set(Some(value));
        if let Some(remember) = field.remember {
            remember(state, value);
        }
        post_change(state, (field.to_change)(value));
    });
}

/// `EN_KILLFOCUS` on one of the five numeric edits: commit its text and
/// post the change, unless its checkbox (if any) is unchecked — the field
/// is disabled then, so nothing should have been editable to commit.
fn handle_numeric_commit(hwnd: HWND, edit_id: u16) {
    let Some(field) = NUMERIC_FIELDS.iter().find(|f| f.edit_id == edit_id) else {
        return;
    };
    if !field_enabled(hwnd, field) {
        return;
    }
    let value = commit_edit_text(hwnd, field.edit_id, field.range.min, field.range.max);
    commit_numeric_field(field, value);
}

/// `UDN_DELTAPOS` on one of the five spinners: same commit as
/// [`handle_numeric_commit`], from a click instead of a focus change.
fn handle_spinner_delta(hwnd: HWND, updown_id: u16, delta: i32) {
    let Some(field) = NUMERIC_FIELDS
        .iter()
        .find(|f| f.range.updown_id == updown_id)
    else {
        return;
    };
    if !field_enabled(hwnd, field) {
        return;
    }
    let value = commit_spinner_delta(hwnd, field.edit_id, field.range.min, field.range.max, delta);
    commit_numeric_field(field, value);
}

/// Posts `change` to the controller, no-op while [`SUPPRESS_NOTIFICATIONS`]
/// is set — the one choke point every control-change handler posts
/// through, so a programmatic re-display never sends a message the user
/// never asked for.
pub(super) fn post_change(state: &WindowState, change: SettingChange) {
    if SUPPRESS_NOTIFICATIONS.with(Cell::get) {
        return;
    }
    send_message(state, BrightnessMessage::SettingChanged(change));
}

/// Sends a plain, non-`SettingChange` message to the controller — the
/// footer links, which only ever fire from a real click, never from
/// programmatic repopulation, so they bypass [`post_change`]'s suppression
/// gate entirely rather than needing it.
pub(super) fn send_message(state: &WindowState, message: BrightnessMessage) {
    if let Err(e) = state.sender.send(message) {
        log::warn!(error:% = e; "Failed to send settings message (controller channel closed?)");
    }
}

/// `ID_INTERCEPT` (`BN_CLICKED`): post the low-level-hook toggle.
fn handle_intercept_click(hwnd: HWND) {
    let checked = is_checked(hwnd, ID_INTERCEPT);
    with_window_state(|state| post_change(state, SettingChange::InterceptBrightnessKeys(checked)));
}

/// `ID_LOG_CHECK` (`BN_CLICKED`): enable/disable the level combo to match,
/// and post the toggle.
fn handle_log_check_click(hwnd: HWND) {
    let checked = is_checked(hwnd, ID_LOG_CHECK);
    enable_control(hwnd, ID_LOG_LEVEL, checked);
    with_window_state(|state| post_change(state, SettingChange::FileLogEnabled(checked)));
}

/// `ID_LANGUAGE` (`CBN_SELCHANGE`): post the chosen language setting,
/// resolved from the index, never from the entry's text.
fn handle_language_selection(hwnd: HWND) {
    let Some(setting) =
        combo_selected_index(hwnd, ID_LANGUAGE).and_then(language_setting_from_index)
    else {
        return;
    };
    with_window_state(|state| post_change(state, SettingChange::Language(setting)));
}

/// `ID_LOG_LEVEL` (`CBN_SELCHANGE`): post the newly selected level string.
fn handle_log_level_selection(hwnd: HWND) {
    let Some(level) = combo_selected_level(hwnd, ID_LOG_LEVEL) else {
        return;
    };
    with_window_state(|state| post_change(state, SettingChange::FileLogLevel(level.to_string())));
}

/// `ID_RESYNC_CHECK` (`BN_CLICKED`): enable/disable its edit+updown; when
/// re-checked, restore the remembered value into the field before posting
/// it, so the display and the posted value never disagree.
fn handle_resync_checkbox_click(hwnd: HWND) {
    let checked = is_checked(hwnd, ID_RESYNC_CHECK);
    enable_control(hwnd, ID_RESYNC_EDIT, checked);
    enable_control(hwnd, ID_RESYNC_UPDOWN, checked);
    let value = if checked {
        let mut remembered = 0;
        with_window_state(|state| remembered = state.last_periodic.get());
        set_text(hwnd, ID_RESYNC_EDIT, &remembered.to_string());
        remembered
    } else {
        0
    };
    with_window_state(|state| post_change(state, SettingChange::RefreshPeriodicSeconds(value)));
}

/// `ID_INACT_CHECK` (`BN_CLICKED`): same behaviour as
/// [`handle_resync_checkbox_click`] for the inactivity field.
fn handle_inactivity_checkbox_click(hwnd: HWND) {
    let checked = is_checked(hwnd, ID_INACT_CHECK);
    enable_control(hwnd, ID_INACT_EDIT, checked);
    enable_control(hwnd, ID_INACT_UPDOWN, checked);
    let value = if checked {
        let mut remembered = 0;
        with_window_state(|state| remembered = state.last_inactivity.get());
        set_text(hwnd, ID_INACT_EDIT, &remembered.to_string());
        remembered
    } else {
        0
    };
    with_window_state(|state| post_change(state, SettingChange::RefreshInactivitySeconds(value)));
}

/// `ID_AUTOSTART` (`BN_CLICKED`): toggle Windows autostart directly against
/// the registry — this setting never goes through the settings channel,
/// since its source of truth is the registry, not `config.json` (see the
/// `autostart` module docs). On failure, revert the checkbox to what the
/// registry actually holds and tell the user why, so it never lies about
/// what was written.
fn handle_autostart_click(hwnd: HWND) {
    let checked = is_checked(hwnd, ID_AUTOSTART);
    let result = if checked {
        autostart::enable()
    } else {
        autostart::disable()
    };
    if let Err(e) = result {
        log::warn!(error:% = e; "Failed to update the Windows startup entry");
        // What the registry actually holds, not `!checked`: enable() can
        // fail after partially succeeding (the Run value write can succeed
        // while clearing the StartupApproved veto fails), and `!checked`
        // would then show unchecked despite Run actually being set.
        set_checked(hwnd, ID_AUTOSTART, autostart::is_enabled());
        let s = window_strings();
        show_owned_error_message_box(
            hwnd,
            &format!("darkbright-helper - {}", s.msgbox_title_autostart),
            &s.msgbox_autostart_failed_fmt
                .replace("{error}", &e.to_string()),
        );
    }
}

/// `ID_RESTORE` (`BN_CLICKED`): confirm before applying `RestoreDefaults` —
/// under instant apply this resets ten settings, both hotkeys included, in
/// one click with no undo.
fn handle_restore_click(hwnd: HWND) {
    if !confirm_restore_defaults(hwnd) {
        return;
    }
    with_window_state(|state| post_change(state, SettingChange::RestoreDefaults));
}

/// Blocking OK/Cancel confirmation with a warning icon, owned by `hwnd` so
/// it stays in front of this topmost window; `true` iff the user chose OK.
/// A bare `MessageBoxW` call rather than `platform/windows/mod.rs`'s
/// helpers, which are OK-only and have no result to report.
///
/// No explicit focus save/restore wraps this call: a modal `MessageBoxW`
/// owned by `hwnd` is a separate top-level window taking activation away
/// from and back to its owner, so opening and closing it round-trips
/// through `WM_ACTIVATE` like any other activation change — `handle_activate`
/// already saves and restores focus for that. Even on the off chance
/// activation alone left focus stranded on `hwnd`, `WM_SETFOCUS`'s own
/// `restore_focus` call catches it immediately.
fn confirm_restore_defaults(hwnd: HWND) -> bool {
    let s = window_strings();
    let message = wide(s.msgbox_restore_defaults_question);
    let title = wide(&format!(
        "darkbright-helper - {}",
        s.msgbox_title_restore_defaults
    ));
    let result = unsafe {
        MessageBoxW(
            Some(hwnd),
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OKCANCEL | MB_ICONWARNING,
        )
    };
    result == IDOK
}

/// Blocking OK message box with an error icon, owned by `hwnd` so it stays
/// in front of this `WS_EX_TOPMOST` window and disables it for the
/// duration — a plain `MessageBoxW` call rather than
/// `platform/windows/mod.rs`'s `show_error_message_box`, which is
/// owner-less and would otherwise render in the normal window band
/// (potentially behind this window) without disabling it, leaving room to
/// click the same control again and stack a second modal box on top.
///
/// Same reasoning as [`confirm_restore_defaults`] for not wrapping this call
/// in an explicit focus save/restore: `WM_ACTIVATE` already covers a modal
/// child's open/close, and `WM_SETFOCUS` backstops the case where it
/// doesn't.
fn show_owned_error_message_box(hwnd: HWND, title: &str, message: &str) {
    let message_wide = wide(message);
    let title_wide = wide(title);
    unsafe {
        MessageBoxW(
            Some(hwnd),
            PCWSTR(message_wide.as_ptr()),
            PCWSTR(title_wide.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// `IDCANCEL`, the id `IsDialogMessageW` reports via `WM_COMMAND` on Esc.
/// Defined locally because the crate types the constant of that value as
/// `MESSAGEBOX_RESULT` (a message-box return code), not a dialog control id;
/// the numeric value is the same either way.
const IDCANCEL_ID: u16 = 2;

/// Routes a `WM_COMMAND`: a genuine click (`BN_CLICKED`) on Close, or
/// `IsDialogMessageW`'s simulated default-button click on Enter, or Esc's
/// `IDCANCEL`, close the window. `BN_CLICKED` on any other control,
/// `EN_KILLFOCUS` on a numeric edit, and `CBN_SELCHANGE` on the log-level
/// combo dispatch to their handler above; anything else (`EN_CHANGE`
/// included — deliberately never wired, so retyping a value can't
/// transiently apply a half-typed one) is ignored.
fn handle_command(hwnd: HWND, wparam: WPARAM) {
    let Ok(id) = u16::try_from(wparam.0 & 0xFFFF) else {
        return;
    };
    let notify_code = u32::try_from((wparam.0 >> 16) & 0xFFFF).unwrap_or(u32::MAX);
    let is_close_click = id == ID_CLOSE && notify_code == BN_CLICKED;
    let is_cancel = id == IDCANCEL_ID;
    if is_close_click || is_cancel {
        // A value typed into a numeric edit but not yet committed (no
        // EN_KILLFOCUS fired) still survives closing this way: DestroyWindow
        // moves focus off the still-focused edit before it tears the window
        // down, so that edit's EN_KILLFOCUS — and the commit it triggers —
        // reaches this thread's queue and is processed before WM_DESTROY
        // clears window state, ahead of SettingsClosed. Verified on
        // hardware. This depends on that message ordering; if a future
        // Windows build ever delivered WM_DESTROY first, an explicit commit
        // before posting WM_CLOSE below would become necessary.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        return;
    }

    match notify_code {
        BN_CLICKED => match id {
            ID_AUTOSTART => handle_autostart_click(hwnd),
            ID_INTERCEPT => handle_intercept_click(hwnd),
            ID_LOG_CHECK => handle_log_check_click(hwnd),
            ID_RESYNC_CHECK => handle_resync_checkbox_click(hwnd),
            ID_INACT_CHECK => handle_inactivity_checkbox_click(hwnd),
            ID_RESTORE => handle_restore_click(hwnd),
            _ => {}
        },
        EN_KILLFOCUS => handle_numeric_commit(hwnd, id),
        CBN_SELCHANGE if id == ID_LOG_LEVEL => handle_log_level_selection(hwnd),
        CBN_SELCHANGE if id == ID_LANGUAGE => handle_language_selection(hwnd),
        _ => {}
    }
}

/// Routes a `WM_NOTIFY`: a spinner's `UDN_DELTAPOS` commits its delta,
/// `NM_CLICK` (mouse) or `NM_RETURN` (Enter) from the footer `SysLink` posts
/// the shell side effect matching whichever of its two embedded links was
/// activated, and `NM_CUSTOMDRAW` on one of the five checkboxes hand-paints
/// its label (see [`dark::checkbox_custom_draw`]) —
/// the one notification code here whose return value the caller must
/// actually use, since it tells the checkbox whether to skip its own
/// default paint. Every other notification code is ignored and answers `0`
/// (`CDRF_DODEFAULT`, though it is only ever inspected for
/// `NM_CUSTOMDRAW`).
fn handle_notify(hwnd: HWND, lparam: LPARAM) -> u32 {
    let hdr_ptr: *const NMHDR = std::ptr::with_exposed_provenance(lparam.0.cast_unsigned());
    // SAFETY: `WM_NOTIFY`'s `lParam` points at an `NMHDR` the notifying
    // control owns and keeps alive for the duration of the message; nothing
    // here holds a reference past it. Each arm below widens that pointer to a
    // larger struct, and what guarantees the sender really allocated one
    // differs by arm: for `UDN_DELTAPOS`/`NM_CUSTOMDRAW` the notification code
    // alone does it, but `NM_CLICK` and `NM_RETURN` are generic and carry a
    // bare `NMHDR` from most controls — the `NMLINK` widening is sound only
    // because the guard also pins the sender to the `SysLink` by control id.
    // Do not drop that id test on the grounds that the notification code is
    // enough.
    let Some(hdr) = (unsafe { hdr_ptr.as_ref() }) else {
        return 0;
    };
    let id = u16::try_from(hdr.idFrom).unwrap_or(u16::MAX);

    match hdr.code {
        UDN_DELTAPOS => {
            let nmud_ptr: *const NMUPDOWN = hdr_ptr.cast();
            if let Some(nmud) = unsafe { nmud_ptr.as_ref() } {
                handle_spinner_delta(hwnd, id, nmud.iDelta);
            }
            0
        }
        NM_CLICK | NM_RETURN if id == ID_LINK_CONFIG => {
            let nmlink_ptr: *const NMLINK = hdr_ptr.cast();
            let message = unsafe { nmlink_ptr.as_ref() }
                .and_then(|nmlink| footer_link_message(nmlink.item.iLink));
            if let Some(message) = message {
                with_window_state(|state| send_message(state, message));
            }
            0
        }
        NM_CUSTOMDRAW if dark::is_checkbox_id(id) => {
            let cd_ptr: *const NMCUSTOMDRAW = hdr_ptr.cast();
            unsafe { cd_ptr.as_ref() }.map_or(0, dark::checkbox_custom_draw)
        }
        _ => 0,
    }
}

/// What embedded link `link` of the footer `SysLink` asks the controller
/// for, in the order of its markup; `None` for an index it does not have.
/// A click and Enter both go through here.
///
/// The control is deliberately left without a subclass: Tab order, Enter,
/// the focus mark and its rectangle are its own. See the footer link note in
/// `docs/architecture.md`, "Settings Window", before adding one.
fn footer_link_message(link: i32) -> Option<BrightnessMessage> {
    match link {
        0 => Some(BrightnessMessage::OpenConfigFile),
        1 => Some(BrightnessMessage::TrayOpenLogFolder),
        _ => None,
    }
}

/// Shared shape for every `WM_CTLCOLOR*` handler: runs `f` against the open
/// window's state, and falls back to `DefWindowProcW`'s own answer whenever
/// `f` returns `None` — no open window, or (see each `dark::ctlcolor_*`
/// function) light mode leaving a particular control's colour untouched.
fn ctlcolor_reply(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    f: impl FnOnce(&WindowState) -> Option<LRESULT>,
) -> LRESULT {
    let mut result = None;
    with_window_state(|state| result = f(state));
    result.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

/// Empties [`WINDOW_STATE`] and frees the fonts and brushes the window owns.
/// The window must be on its way out: nothing may paint with these handles
/// afterwards.
///
/// This and [`create_settings_window`]'s initial population are the only
/// two `WINDOW_STATE.borrow_mut()` call sites in this module — see
/// [`with_window_state`]'s doc comment for why every other reader gets away
/// with a plain `borrow()`, nested or not. Both callers run with no borrow
/// live: `WM_DESTROY` only ever arrives via the top-level
/// `GetMessageW`/`DispatchMessageW` loop, never synchronously nested under a
/// Win32 call this module makes while a `borrow()` from further up the stack
/// is still live, and [`abandon_window`] runs after that loop has ended
/// (`create_settings_window`'s is safe for a different reason — see that
/// function's doc comment).
fn release_window_state() {
    WINDOW_STATE.with(|s| {
        if let Some(state) = s.borrow_mut().take() {
            // SAFETY: the window owns both fonts and frees each exactly once.
            // The controls that have them selected are being destroyed with
            // the window and do not paint again.
            unsafe {
                let _ = DeleteObject(state.font_regular.get().into());
                let _ = DeleteObject(state.font_bold.get().into());
            }
            // Puts the window class's background brush back on the system
            // default before freeing the brushes it might currently point
            // at — GCLP_HBRBACKGROUND is class-wide state that survives
            // this window, so a later window of the same class must never
            // find it pointed at a handle this call is about to delete.
            // That takes a live window. Without one — a panic struck while
            // the window was already being destroyed — the brushes are left
            // allocated rather than freed under the class.
            if unsafe { IsWindow(Some(state.hwnd)) }.as_bool() {
                dark::set_class_background(state.hwnd, false, &state.palette);
                state.palette.destroy();
            }
        }
    });
}

/// `WM_DESTROY`, where every exit path (Esc, Enter-to-Close, the Close
/// button, Alt+F4, the system-menu Close item) converges via `WM_CLOSE` ->
/// `DestroyWindow`. Ending the message loop is what reports the window
/// closed: the thread's [`SlotClaim`] is dropped right after it.
fn handle_destroy() {
    release_window_state();
    unsafe {
        PostQuitMessage(0);
    }
}

/// The window's answer to `DM_GETDEFID`: names `ID_CLOSE` as the default
/// button, which is where `IsDialogMessageW` sends an Enter that the focused
/// control does not claim. High word `DC_HASDEFID`, low word the id.
#[must_use]
fn default_button_reply() -> LRESULT {
    let packed = (DC_HASDEFID << 16) | u32::from(ID_CLOSE);
    LRESULT(isize::try_from(packed.cast_signed()).unwrap_or(0))
}

/// Window procedure for the settings window.
///
/// # Safety
///
/// This is a Windows callback. The caller (Windows) ensures `hwnd` is valid.
unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard::contain(
        // SAFETY: Windows is the caller, so `hwnd` is a live window of this
        // class and `wparam`/`lparam` carry whatever `msg` documents them to.
        // Matching on `msg` first is what makes that reading correct, and it is
        // the guarantee the per-message handlers below are written against —
        // they take a bare `LPARAM` and cannot re-establish it themselves.
        || unsafe {
            match msg {
                DM_GETDEFID => default_button_reply(),
                WM_COMMAND => {
                    handle_command(hwnd, wparam);
                    LRESULT(0)
                }
                WM_ACTIVATE => {
                    with_window_state(|state| handle_activate(state, wparam));
                    LRESULT(0)
                }
                WM_SETFOCUS => {
                    with_window_state(restore_focus);
                    LRESULT(0)
                }
                WM_NOTIFY => LRESULT(isize::try_from(handle_notify(hwnd, lparam)).unwrap_or(0)),
                WM_CTLCOLORSTATIC => ctlcolor_reply(hwnd, msg, wparam, lparam, |s| {
                    dark::ctlcolor_static(s, wparam, lparam)
                }),
                WM_CTLCOLOREDIT => ctlcolor_reply(hwnd, msg, wparam, lparam, |s| {
                    dark::ctlcolor_edit(s, wparam)
                }),
                WM_CTLCOLORBTN => {
                    ctlcolor_reply(hwnd, msg, wparam, lparam, |s| dark::ctlcolor_btn(s, wparam))
                }
                WM_CTLCOLORLISTBOX => ctlcolor_reply(hwnd, msg, wparam, lparam, |s| {
                    dark::ctlcolor_listbox(s, wparam)
                }),
                WM_DPICHANGED => {
                    handle_dpichanged(hwnd, wparam, lparam);
                    LRESULT(0)
                }
                WM_SETTINGCHANGE => {
                    if dark::is_immersive_color_set_change(lparam) {
                        with_window_state(|state| {
                            state.dark.set(dark::initial_dark_flag());
                            dark::apply_theme(state);
                        });
                    }
                    LRESULT(0)
                }
                WM_APP_SETTINGS_REFRESH => {
                    handle_refresh_message(lparam);
                    LRESULT(0)
                }
                WM_APP_SETTINGS_FOCUS => {
                    let _ = SetForegroundWindow(hwnd);
                    LRESULT(0)
                }
                WM_APP_SETTINGS_HK_ERROR | WM_APP_SETTINGS_HK_NOTICE => {
                    handle_hotkey_message_text(lparam, hotkey_status_tone(msg));
                    LRESULT(0)
                }
                WM_APP_SETTINGS_LANG => {
                    handle_language_message(hwnd, wparam);
                    LRESULT(0)
                }
                WM_APP_SETTINGS_TOPMOST => {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    LRESULT(0)
                }
                WM_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    handle_destroy();
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        },
        || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    )
}

/// The settings window's small and large icon, kept alive for as long as the
/// window shows them. Dropped with [`WindowState`] on `WM_DESTROY`, once the
/// window no longer paints its caption.
struct WindowIcons {
    small: Owned<HICON>,
    big: Owned<HICON>,
}

/// System icon sizes at `dpi`, in pixels: the small icon (title bar) and the
/// large one (Alt+Tab, taskbar).
fn window_icon_sizes(dpi: u32) -> (i32, i32) {
    unsafe {
        (
            GetSystemMetricsForDpi(SM_CXSMICON, dpi),
            GetSystemMetricsForDpi(SM_CXICON, dpi),
        )
    }
}

/// Loads the application icon at `dpi`'s sizes and hands both to `hwnd` with
/// `WM_SETICON`. `None` leaves the window's current icons in place: an icon
/// that fails to load costs looks, not function, so it is logged and skipped.
fn set_window_icons(hwnd: HWND, dpi: u32) -> Option<WindowIcons> {
    let (small_size, big_size) = window_icon_sizes(dpi);
    let icons = match (load_app_icon(small_size), load_app_icon(big_size)) {
        (Ok(small), Ok(big)) => WindowIcons { small, big },
        (Err(e), _) | (_, Err(e)) => {
            log::warn!(error:% = e, dpi; "Could not load the settings window icon");
            return None;
        }
    };
    for (kind, icon) in [(ICON_SMALL, *icons.small), (ICON_BIG, *icons.big)] {
        // SAFETY: `WM_SETICON` keeps the handle rather than a copy of the
        // icon, so it must stay valid while the window shows it: `icons` owns
        // both and goes back to the caller, which keeps it in the window state.
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(usize::try_from(kind).unwrap_or_default())),
                Some(LPARAM(icon.0.expose_provenance().cast_signed())),
            );
        }
    }
    Some(icons)
}

/// Creates the window, its controls and fonts, positions everything, and
/// populates it from `snapshot`. Returns the window's `HWND` once it is
/// ready to pump messages.
///
/// Its `WINDOW_STATE.with(|s| *s.borrow_mut() = Some(state))` below is one
/// of the two `borrow_mut()` call sites in this module (see
/// [`with_window_state`]'s doc comment) — safe because it runs before
/// `WINDOW_STATE` is reachable at all: every `with_window_state`/
/// `release_window_state` reader goes through that same thread-local, and nothing
/// can call in through it before this line has run for the first time.
///
/// # Errors
///
/// Returns `BrightnessError::WindowsApi` if class registration, text
/// measurement, placement, or `CreateWindowExW` fails. A failure here means no window and no thread
/// state was left behind — nothing to unwind.
fn create_settings_window(
    tx: &Sender<BrightnessMessage>,
    snapshot: &SettingsSnapshot,
) -> Result<HWND> {
    let class_name = ensure_settings_class_registered()?;
    let lang = snapshot.lang;

    // Measure and plan before the window exists, so it opens at its final
    // size instead of being resized into it in front of the user. Without a
    // measurement context there is no plan and no fallback measurer, so
    // creation fails here rather than opening a window of unknown size.
    let target = target_monitor()?;
    let dpi = target.dpi;
    let Some(mut measure) = GdiMeasure::new(dpi, lang) else {
        // No last-error read: `GdiMeasure::new` logs and frees on its own way
        // out, so whatever code it left behind is not the one that failed.
        return Err(BrightnessError::windows_api(
            "GdiMeasure::new (settings layout measurement)",
            0,
        ));
    };
    let plan = plan_layout(lang, dpi, &version_label(), &mut measure);
    drop(measure);
    let placement = compute_placement(&target, plan.client_w, plan.client_h)?;

    let hinstance = unsafe { GetModuleHandleW(None) }.map_err(|e| {
        BrightnessError::windows_api("GetModuleHandleW", e.code().0.cast_unsigned())
    })?;

    // No WS_VISIBLE here: control creation, layout and snapshot population
    // all happen before the window is ever shown, so the open does not
    // visibly assemble itself on screen.
    let title = wide(strings(lang).window_title);
    // SAFETY: `CreateWindowExW` copies the NUL-terminated title `PCWSTR` points
    // at while it builds the window, and `title` still owns that buffer for the
    // whole call.
    let hwnd = unsafe {
        CreateWindowExW(
            SETTINGS_EX_STYLE,
            class_name,
            PCWSTR(title.as_ptr()),
            SETTINGS_STYLE,
            placement.x,
            placement.y,
            placement.w,
            placement.h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }
    .map_err(|e| BrightnessError::windows_api("CreateWindowExW", e.code().0.cast_unsigned()))?;

    // Before the window is first shown, so its caption never starts out with
    // the generic icon.
    let icons = set_window_icons(hwnd, dpi);
    let face = ui_face(lang);
    let font_regular = build_font(dpi, FW_NORMAL, face);
    let font_bold = build_font(dpi, FW_BOLD, face);

    let state = WindowState {
        hwnd,
        lang: Cell::new(lang),
        sender: tx.clone(),
        font_regular: Cell::new(font_regular),
        font_bold: Cell::new(font_bold),
        dpi: Cell::new(dpi),
        dark: Cell::new(dark::initial_dark_flag()),
        palette: dark::Palette::new(),
        // No control has ever had focus yet, so there is nothing to
        // restore to until the first WM_ACTIVATE deactivate records one.
        last_focus: Cell::new(0),
        // apply_snapshot (right below) overwrites every one of these before
        // the window is ever shown or focusable, so the placeholder values
        // here never reach a user-visible codepath.
        last_periodic: Cell::new(0),
        last_inactivity: Cell::new(0),
        last_posted_step: Cell::new(None),
        last_posted_timeout: Cell::new(None),
        last_posted_opacity: Cell::new(None),
        last_posted_periodic: Cell::new(None),
        last_posted_inactivity: Cell::new(None),
        hotkey_status_key: Cell::new(None),
        hotkey_status_tone: Cell::new(HotkeyStatusTone::Error),
        icons: Cell::new(icons),
    };

    create_controls(
        hwnd,
        hinstance.into(),
        font_regular,
        font_bold,
        state.lang.get(),
    );
    apply(hwnd, &plan);
    configure_updowns(hwnd);
    configure_combo_height(hwnd);
    apply_snapshot(&state, snapshot);
    // Store state before applying the theme, not after: apply_theme's
    // RedrawWindow call synchronously re-enters every child's paint path,
    // and each of those reads the live dark flag through
    // with_window_state — which sees nothing at all while WINDOW_STATE is
    // still empty, so the very first repaint would silently fall back to
    // light regardless of what dark actually holds.
    WINDOW_STATE.with(|s| *s.borrow_mut() = Some(state));
    with_window_state(dark::apply_theme);

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        // Focus lands on the autostart checkbox, not on the language combo
        // that precedes it in tab order: a drop-down list changes its
        // selection on a single arrow key or wheel notch, which here would
        // pin the UI language in the config before the user touched
        // anything. The combo stays one Shift+Tab away.
        if let Ok(initial_focus) = GetDlgItem(Some(hwnd), i32::from(ID_AUTOSTART)) {
            let _ = SetFocus(Some(initial_focus));
        }
    }

    Ok(hwnd)
}

/// Defensive backstop for `WM_APP_SETTINGS_*` payload messages still
/// carrying a `Box` for `hwnd`, walked after the message loop above has
/// ended.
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
            // SAFETY (both arms): these messages were removed from the queue
            // by `PeekMessageW` above, so their wndproc arms will never run
            // and no other reclaim of these pointers exists. Each `lparam` is
            // the `Box::into_raw` pointer `post_boxed` produced for that
            // message id, which is what makes the type of each cast correct.
            WM_APP_SETTINGS_REFRESH => {
                let ptr: *mut SettingsSnapshot =
                    std::ptr::with_exposed_provenance_mut(msg.lParam.0.cast_unsigned());
                drop(unsafe { Box::from_raw(ptr) });
            }
            WM_APP_SETTINGS_HK_ERROR | WM_APP_SETTINGS_HK_NOTICE => {
                let ptr: *mut String =
                    std::ptr::with_exposed_provenance_mut(msg.lParam.0.cast_unsigned());
                drop(unsafe { Box::from_raw(ptr) });
            }
            // WM_APP_SETTINGS_FOCUS / _TOPMOST / _LANG carry no payload;
            // PeekMessageW's range just happens to include them.
            _ => {}
        }
    }
}

/// Takes down a window after one of its callbacks panicked. Every callback
/// has answered with the default procedure since then, so `WM_DESTROY` no
/// longer reaches [`handle_destroy`] and this does that work in its place.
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
    /// settings window thread.
    ///
    /// `Box::into_raw` here transfers ownership into the posted message; the
    /// wndproc's matching arm (`handle_refresh_message` /
    /// `handle_hotkey_message_text`) reclaims it with exactly one
    /// `Box::from_raw`. If the post itself fails — including a post
    /// attempted after the window is already gone, which fails right here
    /// at `PostMessageW` rather than surfacing later as a dropped message —
    /// the box is reconstituted and dropped right here instead of leaking.
    /// Between the window being alive when a post is made (reclaimed by the
    /// wndproc) and a post failing outright once it is not (reclaimed
    /// above), every `Box` this function hands off is accounted for;
    /// `drain_pending_payload_messages` is defensive depth on top, not a
    /// third path this relies on.
    fn post_boxed<T>(&self, msg: u32, value: T) {
        let Some(hwnd) = self.target_hwnd() else {
            return;
        };
        let ptr = Box::into_raw(Box::new(value));
        let lparam = LPARAM(ptr.expose_provenance().cast_signed());
        // SAFETY: cross-thread `PostMessageW` as in [`Self::post_simple`].
        // Additionally, ownership of the box travels in `lparam`: on success
        // the receiving arm's single `Box::from_raw` frees it, and on failure
        // the branch below does, so the value is freed exactly once either
        // way. `T` must match what the receiver casts `lparam` back to, which
        // the per-message-id call sites are responsible for.
        unsafe {
            if let Err(e) = PostMessageW(Some(hwnd), msg, WPARAM(0), lparam) {
                log::debug!(error:% = e; "Settings window post failed (window gone?)");
                drop(Box::from_raw(ptr));
            }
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::GetObjectW;
    use windows::Win32::UI::Controls::{
        LHITTESTINFO, LIF_ITEMINDEX, LIF_STATE, LIS_FOCUSED, LITEM, LM_GETITEM, LM_HITTEST,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardState, SetKeyboardState, VIRTUAL_KEY, VK_RETURN, VK_SHIFT, VK_TAB,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, GWL_STYLE, GetWindowLongPtrW, WM_GETFONT, WM_KEYDOWN,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WS_POPUP, WS_TABSTOP,
    };

    use super::super::layout::{ID_OSD_OPACITY_UPDOWN, ID_OSD_TIMEOUT_UPDOWN, ID_STEP_UPDOWN};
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

    /// How often `needle` occurs in the settings module's shipped code:
    /// every file's lines up to its test module, comments left out. The whole
    /// module, not this file alone, because its callbacks re-enter one
    /// another.
    fn occurrences_in_shipped_settings_code(needle: &str) -> usize {
        const SOURCES: [&str; 8] = [
            include_str!("capture.rs"),
            include_str!("dark.rs"),
            include_str!("guard.rs"),
            include_str!("layout.rs"),
            include_str!("measure.rs"),
            include_str!("mod.rs"),
            include_str!("plan.rs"),
            include_str!("window.rs"),
        ];
        SOURCES
            .iter()
            .flat_map(|source| {
                source
                    .lines()
                    .take_while(|line| line.trim_end() != "mod tests {")
            })
            .filter(|line| !line.trim_start().starts_with("//"))
            .map(|line| line.matches(needle).count())
            .sum()
    }

    #[test]
    fn the_settings_module_takes_a_mutable_refcell_borrow_in_exactly_two_places() {
        assert_eq!(
            occurrences_in_shipped_settings_code(".borrow_mut()"),
            2,
            "a third `borrow_mut()` panics the first time a callback further up \
             the stack still holds a shared borrow; read `with_window_state` \
             before raising this number"
        );
    }

    #[test]
    fn the_window_state_is_reached_directly_in_exactly_three_places() {
        // What the `borrow_mut()` count cannot see: `take`, `replace` or a
        // `try_borrow_mut` on the cell borrow it mutably as well.
        assert_eq!(
            occurrences_in_shipped_settings_code("WINDOW_STATE.with("),
            3,
            "everything but `with_window_state`, `release_window_state` and the \
             initial population goes through `with_window_state`; read its doc \
             comment before adding a fourth direct use"
        );
    }

    fn dpi_change(dpi: u32, left: i32) -> DpiChange {
        DpiChange {
            dpi,
            suggested: Some(RECT {
                left,
                top: 0,
                right: left + 400,
                bottom: 600,
            }),
        }
    }

    #[test]
    fn a_dpi_change_arriving_during_another_is_caught_up_once_with_its_own_rect() {
        let guard = DpiChangeGuard::try_enter(dpi_change(144, 0)).expect("first change enters");
        assert!(DpiChangeGuard::try_enter(dpi_change(96, -500)).is_none());
        assert!(DpiChangeGuard::try_enter(dpi_change(120, -900)).is_none());
        // The last one dropped is the window's current state.
        assert_eq!(guard.take_missed(144), Some(dpi_change(120, -900)));
        assert_eq!(guard.take_missed(120), None);
    }

    #[test]
    fn a_dropped_change_back_to_the_laid_out_dpi_needs_no_pass() {
        let guard = DpiChangeGuard::try_enter(dpi_change(144, 0)).expect("first change enters");
        assert!(DpiChangeGuard::try_enter(dpi_change(144, 50)).is_none());
        assert_eq!(guard.take_missed(144), None);
    }

    #[test]
    fn a_finished_dpi_change_lets_the_next_one_in_with_nothing_missed() {
        let guard = DpiChangeGuard::try_enter(dpi_change(144, 0)).expect("first change enters");
        assert!(DpiChangeGuard::try_enter(dpi_change(96, 0)).is_none());
        drop(guard);
        let next = DpiChangeGuard::try_enter(dpi_change(120, 0)).expect("next change enters");
        assert_eq!(next.take_missed(120), None);
    }

    #[test]
    fn window_icons_take_the_system_icon_sizes_for_the_windows_dpi() {
        // The test process is not per-monitor DPI aware, so a size read from
        // the process-wide metrics would come back unscaled at 192 DPI.
        assert_eq!(window_icon_sizes(96), (16, 32));
        assert_eq!(window_icon_sizes(192), (32, 64));
    }

    #[test]
    fn a_controller_notice_keeps_its_tone_apart_from_an_error() {
        assert_eq!(
            hotkey_status_tone(WM_APP_SETTINGS_HK_NOTICE),
            HotkeyStatusTone::Notice
        );
        assert_eq!(
            hotkey_status_tone(WM_APP_SETTINGS_HK_ERROR),
            HotkeyStatusTone::Error
        );
    }

    #[test]
    fn log_level_index_matches_insertion_order_case_insensitively() {
        assert_eq!(log_level_index("error"), Some(0));
        assert_eq!(log_level_index("WARN"), Some(1));
        assert_eq!(log_level_index("Info"), Some(2));
        assert_eq!(log_level_index("debug"), Some(3));
        assert_eq!(log_level_index("trace"), Some(4));
        assert_eq!(log_level_index("bogus"), None);
    }

    #[test]
    fn the_stored_log_level_values_are_never_taken_from_the_display_text() {
        use crate::core::i18n::ENGLISH;

        // config.json holds these exact tokens; log::LevelFilter parses them.
        assert_eq!(LOG_LEVELS, ["error", "warn", "info", "debug", "trace"]);

        for (index, stored) in LOG_LEVELS.iter().enumerate() {
            let shown = log_level_display(&ENGLISH, index);
            assert!(
                shown.starts_with(stored),
                "the display text must lead with the stored token so a hand-edited \
                 config stays readable; got {shown} for {stored}"
            );
        }
    }

    #[test]
    fn an_unknown_index_falls_back_to_the_first_level() {
        use crate::core::i18n::ENGLISH;
        assert_eq!(log_level_display(&ENGLISH, 99), ENGLISH.log_level_error);
    }

    #[test]
    fn language_combo_index_maps_system_first_then_every_language() {
        assert_eq!(language_setting_index(LanguageSetting::System), 0);
        for &lang in Lang::ALL {
            let setting = LanguageSetting::Fixed(lang);
            let index = language_setting_index(setting);
            assert_eq!(index, lang.index() + 1);
            assert_eq!(language_setting_from_index(index), Some(setting));
        }
        assert_eq!(
            language_setting_from_index(0),
            Some(LanguageSetting::System)
        );
        assert_eq!(language_setting_from_index(Lang::ALL.len() + 1), None);
    }

    #[test]
    fn language_combo_entries_lead_with_system_default_then_native_names() {
        use crate::core::i18n::GERMAN;
        let entries = language_combo_entries(&GERMAN);
        assert_eq!(entries[0], "Systemstandard");
        assert_eq!(
            &entries[1..],
            &[
                "Bahasa Indonesia",
                "Deutsch",
                "English",
                "Español",
                "Français",
                "Italiano",
                "Nederlands",
                "Polski",
                "Português (Brasil)",
                "Tiếng Việt",
                "Türkçe",
                "Čeština",
                "Ελληνικά",
                "Русский",
                "Українська",
                "日本語",
                "简体中文",
                "繁體中文",
                "한국어",
            ]
        );
    }

    #[test]
    fn the_settings_message_range_is_contiguous_through_the_language_message() {
        assert_eq!(WM_APP_SETTINGS_LANG, WM_APP_SETTINGS_TOPMOST + 1);
    }

    #[test]
    fn parse_clamped_accepts_an_in_range_value() {
        assert_eq!(parse_clamped("30", 1, 50), 30);
        assert_eq!(parse_clamped("  30  ", 1, 50), 30);
    }

    #[test]
    fn parse_clamped_clamps_a_too_large_value_to_the_max() {
        // Typing 999 into the step field (range 1-50) clamps to 50 on
        // focus loss, rather than rejecting the edit outright.
        assert_eq!(parse_clamped("999", 1, 50), 50);
    }

    #[test]
    fn parse_clamped_clamps_a_too_small_value_to_the_min() {
        assert_eq!(parse_clamped("0", 1, 50), 1);
    }

    #[test]
    fn parse_clamped_treats_empty_text_as_below_range() {
        assert_eq!(parse_clamped("", 1, 50), 1);
        assert_eq!(parse_clamped("   ", 100, 10_000), 100);
    }

    #[test]
    fn parse_clamped_treats_unparseable_text_as_below_range() {
        assert_eq!(parse_clamped("abc", 1, 50), 1);
    }

    #[test]
    fn parse_clamped_clamps_a_u64_scale_overflow_to_the_max_not_the_min() {
        // Too big to fit u32 but not u64: a real "too large" value, not
        // malformed text, so it clamps to max rather than falling back to
        // min like a parse failure would.
        assert_eq!(parse_clamped("99999999999", 1, 3600), 3600);
    }

    #[test]
    fn clamp_after_delta_adds_a_normal_step() {
        assert_eq!(clamp_after_delta(5000, 100, 100, 10_000), 5100);
        assert_eq!(clamp_after_delta(30, -1, 1, 50), 29);
    }

    #[test]
    fn clamp_after_delta_stops_at_the_top_of_the_range() {
        assert_eq!(clamp_after_delta(50, 1, 1, 50), 50);
    }

    #[test]
    fn clamp_after_delta_stops_at_the_bottom_without_underflowing() {
        assert_eq!(clamp_after_delta(1, -1, 1, 50), 1);
    }

    #[test]
    fn remembered_seconds_keeps_a_nonzero_snapshot_value() {
        assert_eq!(remembered_seconds(45, DEFAULT_REFRESH_PERIODIC_SECONDS), 45);
    }

    #[test]
    fn remembered_seconds_falls_back_to_the_default_when_the_snapshot_was_zero() {
        assert_eq!(
            remembered_seconds(0, DEFAULT_REFRESH_PERIODIC_SECONDS),
            DEFAULT_REFRESH_PERIODIC_SECONDS
        );
        assert_eq!(
            remembered_seconds(0, DEFAULT_REFRESH_INACTIVITY_SECONDS),
            DEFAULT_REFRESH_INACTIVITY_SECONDS
        );
    }

    #[test]
    fn should_post_numeric_is_true_the_first_time_a_field_ever_commits() {
        // No prior post to compare against (None) always counts as changed,
        // regardless of the value — there is nothing to be "unchanged" from.
        assert!(should_post_numeric(None, 0));
        assert!(should_post_numeric(None, 30));
    }

    #[test]
    fn should_post_numeric_is_false_when_the_value_matches_the_last_post() {
        assert!(!should_post_numeric(Some(30), 30));
    }

    #[test]
    fn should_post_numeric_is_true_when_the_value_differs_from_the_last_post() {
        assert!(should_post_numeric(Some(30), 31));
    }

    #[test]
    fn to_u8_narrows_values_within_its_callers_ranges() {
        assert_eq!(to_u8(1), 1u8);
        assert_eq!(to_u8(50), 50u8);
        assert_eq!(to_u8(100), 100u8);
    }

    #[test]
    fn every_numeric_field_id_matches_a_real_control_in_the_layout_table() {
        let ids: std::collections::HashSet<u16> = CONTROLS.iter().map(|c| c.id).collect();
        for field in NUMERIC_FIELDS {
            assert!(
                ids.contains(&field.edit_id),
                "NumericField.edit_id {} has no CONTROLS entry",
                field.edit_id
            );
            assert!(
                ids.contains(&field.range.updown_id),
                "NumericField.range.updown_id {} has no CONTROLS entry",
                field.range.updown_id
            );
            if let Some(checkbox_id) = field.checkbox_id {
                assert!(
                    ids.contains(&checkbox_id),
                    "NumericField.checkbox_id {checkbox_id} has no CONTROLS entry"
                );
            }
            assert!(
                field.range.min <= field.range.max,
                "NumericField for edit {} has min > max",
                field.edit_id
            );
        }
    }

    #[test]
    fn every_numeric_field_range_matches_the_spinner_range_it_names() {
        // configure_updowns and every NumericField both read RANGE_SPECS
        // directly now, so there is no second copy left for this table to
        // drift from — this pins the layout table against a checked-in
        // expectation instead, so an accidental edit to one of those values
        // shows up as a failing test rather than silently reaching every
        // spinner and every EN_KILLFOCUS/UDN_DELTAPOS clamp.
        let expected: &[(u16, u32, u32)] = &[
            (ID_STEP_UPDOWN, 1, 50),
            (ID_OSD_TIMEOUT_UPDOWN, 100, 10_000),
            (ID_OSD_OPACITY_UPDOWN, 10, 100),
            (ID_RESYNC_UPDOWN, 1, 3600),
            (ID_INACT_UPDOWN, 1, 600),
        ];
        for &(updown_id, min, max) in expected {
            let field = NUMERIC_FIELDS
                .iter()
                .find(|f| f.range.updown_id == updown_id)
                .unwrap_or_else(|| panic!("no NumericField for updown {updown_id}"));
            assert_eq!(field.range.min, min, "min mismatch for updown {updown_id}");
            assert_eq!(field.range.max, max, "max mismatch for updown {updown_id}");
        }
    }

    #[test]
    fn every_range_spec_is_referenced_by_exactly_one_numeric_field() {
        // The layout table (RANGE_SPECS) and this module's control table
        // (NUMERIC_FIELDS) must stay in a strict one-to-one correspondence:
        // pointer identity, not value equality, so a NumericField that
        // accidentally carried its own inline RangeSpec copy (reintroducing
        // the drift this refactor removes) would fail this too.
        for spec in RANGE_SPECS {
            let referencing = NUMERIC_FIELDS
                .iter()
                .filter(|field| std::ptr::eq(field.range, spec))
                .count();
            assert_eq!(
                referencing, 1,
                "RangeSpec for updown {} is referenced by {referencing} NumericFields, expected exactly 1",
                spec.updown_id
            );
        }
    }

    // ── Footer link ──────────────────────────────────────────────────────
    // These tests drive a real `SysLink`, created with the footer link's own
    // style and text, inside a host window that is never shown. Mouse
    // messages go straight to the control; keys go through `IsDialogMessageW`
    // on the host, as the settings window's message loop sends them, so the
    // dialog-key routing between the link and the default button is under
    // test too.

    /// Id of the host's first tab stop, the checkbox the keyboard is on before
    /// it reaches the link. Outside the layout table's id range, so nothing
    /// in [`handle_notify`] takes it for one of the window's own checkboxes.
    const ID_ABOVE: u16 = 900;

    thread_local! {
        /// How often the host's default button was pressed, which is where
        /// `IsDialogMessageW` sends an Enter the focused control did not claim.
        static DEFAULT_BUTTON_PRESSES: Cell<u32> = const { Cell::new(0) };
    }

    /// Window procedure of the host: routes the link's notifications through
    /// the real [`handle_notify`], names the default button with the settings
    /// window's own [`default_button_reply`], and counts that button's presses.
    unsafe extern "system" fn footer_host_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NOTIFY => LRESULT(isize::try_from(handle_notify(hwnd, lparam)).unwrap_or(0)),
            DM_GETDEFID => default_button_reply(),
            WM_COMMAND if wparam.0 & 0xFFFF == usize::from(ID_CLOSE) => {
                DEFAULT_BUTTON_PRESSES.with(|presses| presses.set(presses.get() + 1));
                LRESULT(0)
            }
            // SAFETY: called by Windows as this class's window procedure, so
            // the arguments are the ones `DefWindowProcW` expects for `msg`.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    #[derive(Debug, PartialEq)]
    enum Opened {
        ConfigFile,
        LogFolder,
    }

    /// A footer link in a hidden host window, wired to a channel the way the
    /// settings window wires it to the controller, between two more tab
    /// stops: a checkbox above it and the default button below it. A checkbox
    /// because it leaves Enter to the dialog; a push button would take the
    /// key for itself, and the dialog would never be asked for its default
    /// button. Nothing has the keyboard focus when the host is created.
    struct FooterLinkHost {
        host: HWND,
        above: HWND,
        link: HWND,
        default_button: HWND,
        messages: Receiver<BrightnessMessage>,
    }

    impl FooterLinkHost {
        const WIDTH: i32 = 450;
        /// Height of each of the host's three rows.
        const HEIGHT: i32 = 24;

        fn new() -> Self {
            let class_name = w!("DarkBrightFooterLinkTestHost");
            let text = wide(strings(Lang::default()).footer_links);
            let link_style = CONTROLS
                .iter()
                .find(|spec| spec.id == ID_LINK_CONFIG)
                .expect("the layout table has the footer link")
                .style;
            // SAFETY: every pointer handed over here is read before its call
            // returns — `icc` and `class` are locals, the class name is a
            // `'static` literal, and `text` is NUL-terminated and declared
            // above so it outlives the block. `RegisterClassExW` and
            // `CreateWindowExW` copy what they keep.
            let (host, above, link, default_button) = unsafe {
                let icc = INITCOMMONCONTROLSEX {
                    dwSize: u32::try_from(size_of::<INITCOMMONCONTROLSEX>()).unwrap(),
                    dwICC: ICC_LINK_CLASS,
                };
                assert!(InitCommonControlsEx(&raw const icc).as_bool());
                let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
                let class = WNDCLASSEXW {
                    cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap(),
                    lpfnWndProc: Some(footer_host_proc),
                    hInstance: hinstance,
                    lpszClassName: class_name,
                    ..Default::default()
                };
                // Fails with "class already exists" for every host after the
                // first in this process, which is fine.
                RegisterClassExW(&raw const class);
                let host = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class_name,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    Self::WIDTH,
                    3 * Self::HEIGHT,
                    None,
                    None,
                    Some(hinstance),
                    None,
                )
                .unwrap();
                // Creation order is tab order, whatever the rows say.
                let child = |class, text, style, id: u16, row: i32| {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        class,
                        text,
                        WS_CHILD | WS_VISIBLE | style,
                        0,
                        row * Self::HEIGHT,
                        Self::WIDTH,
                        Self::HEIGHT,
                        Some(host),
                        Some(HMENU(std::ptr::without_provenance_mut(usize::from(id)))),
                        Some(hinstance),
                        None,
                    )
                    .unwrap()
                };
                let button = |style: i32| WS_TABSTOP | WINDOW_STYLE(style.cast_unsigned());
                let above = child(WC_BUTTON, w!(""), button(BS_AUTOCHECKBOX), ID_ABOVE, 0);
                let link = child(
                    WC_LINK,
                    PCWSTR(text.as_ptr()),
                    WINDOW_STYLE(link_style),
                    ID_LINK_CONFIG,
                    1,
                );
                let default_button =
                    child(WC_BUTTON, w!(""), button(BS_DEFPUSHBUTTON), ID_CLOSE, 2);
                (host, above, link, default_button)
            };
            DEFAULT_BUTTON_PRESSES.with(|presses| presses.set(0));

            // The link reaches the controller through the window state's
            // `sender`; nothing on the paths these tests take reads another
            // field, so the rest are placeholders.
            let (sender, messages) = channel();
            let state = WindowState {
                hwnd: host,
                lang: Cell::new(Lang::default()),
                sender,
                font_regular: Cell::new(HFONT::default()),
                font_bold: Cell::new(HFONT::default()),
                dpi: Cell::new(96),
                dark: Cell::new(false),
                palette: dark::Palette::new(),
                last_focus: Cell::new(0),
                last_periodic: Cell::new(0),
                last_inactivity: Cell::new(0),
                last_posted_step: Cell::new(None),
                last_posted_timeout: Cell::new(None),
                last_posted_opacity: Cell::new(None),
                last_posted_periodic: Cell::new(None),
                last_posted_inactivity: Cell::new(None),
                hotkey_status_key: Cell::new(None),
                hotkey_status_tone: Cell::new(HotkeyStatusTone::Error),
                icons: Cell::new(None),
            };
            WINDOW_STATE.with(|s| *s.borrow_mut() = Some(state));

            Self {
                host,
                above,
                link,
                default_button,
                messages,
            }
        }

        /// Which embedded link, if any, the control reports at client
        /// x-coordinate `x` of its text row.
        fn link_at(&self, x: i32) -> Option<i32> {
            let mut info = LHITTESTINFO {
                pt: POINT {
                    x,
                    y: Self::HEIGHT / 2,
                },
                ..Default::default()
            };
            // SAFETY: `LM_HITTEST` reads and fills the `LHITTESTINFO` its
            // `lParam` points at, which outlives this synchronous call.
            let hit = unsafe {
                SendMessageW(
                    self.link,
                    LM_HITTEST,
                    None,
                    Some(LPARAM((&raw mut info).expose_provenance().cast_signed())),
                )
            };
            (hit.0 != 0).then_some(info.item.iLink)
        }

        fn click(&self, link: i32) {
            const MK_LBUTTON: usize = 1;
            let left_edge = (0..Self::WIDTH)
                .find(|&x| self.link_at(x) == Some(link))
                .expect("the footer text has this link");
            let x = left_edge + 2;
            let position = LPARAM(isize::try_from(x | ((Self::HEIGHT / 2) << 16)).unwrap());
            unsafe {
                SendMessageW(
                    self.link,
                    WM_LBUTTONDOWN,
                    Some(WPARAM(MK_LBUTTON)),
                    Some(position),
                );
                SendMessageW(self.link, WM_LBUTTONUP, Some(WPARAM(0)), Some(position));
            }
        }

        /// One key press, routed as the settings window's message loop routes
        /// it: through `IsDialogMessageW` on the host, addressed to whichever
        /// control has the keyboard focus. The key-down is the whole press: it
        /// is what dialog navigation and the link act on.
        fn press(&self, key: VIRTUAL_KEY) {
            // SAFETY: `IsDialogMessageW` reads `msg` only while it runs.
            unsafe {
                let msg = MSG {
                    hwnd: GetFocus(),
                    message: WM_KEYDOWN,
                    wParam: WPARAM(usize::from(key.0)),
                    ..Default::default()
                };
                assert!(
                    IsDialogMessageW(self.host, &raw const msg).as_bool(),
                    "a key press on a control of the host is a dialog message"
                );
            }
        }

        /// Puts the keyboard on the control above the link, from where one
        /// Tab reaches the first link.
        fn focus_the_control_above(&self) {
            unsafe {
                let _ = SetFocus(Some(self.above));
            }
        }

        /// Runs `keys` with Shift held down, as far as this thread can tell.
        /// `IsDialogMessageW` and the control read the key from the thread's
        /// own keyboard state, where the high bit of a key's entry means
        /// "down". That table is all this writes: no input is synthesised and
        /// no other thread sees it.
        fn with_shift_held(keys: impl FnOnce()) {
            let set_shift = |held: bool| {
                let mut state = [0u8; 256];
                // SAFETY: both calls access the 256-byte table only while
                // they run, and `state` is exactly that long.
                unsafe {
                    GetKeyboardState(&mut state).unwrap();
                    state[usize::from(VK_SHIFT.0)] = if held { 0x80 } else { 0 };
                    SetKeyboardState(&state).unwrap();
                }
            };
            set_shift(true);
            keys();
            set_shift(false);
        }

        fn default_button_presses() -> u32 {
            DEFAULT_BUTTON_PRESSES.with(Cell::get)
        }

        /// Sends the host a notification `code` that names embedded link
        /// `link` and claims to come from the control with id `from`. Only the
        /// id varies: the sending window it names is always the link.
        fn notify(&self, code: u32, from: u16, link: i32) {
            let mut notification = NMLINK::default();
            notification.hdr.hwndFrom = self.link;
            notification.hdr.idFrom = usize::from(from);
            notification.hdr.code = code;
            notification.item.iLink = link;
            // SAFETY: the host reads the notification its `lParam` points at
            // only while this synchronous call runs. It is a full `NMLINK`
            // whatever `from` says, so a handler that widens the header
            // without checking the sender still reads initialised memory.
            unsafe {
                SendMessageW(
                    self.host,
                    WM_NOTIFY,
                    Some(WPARAM(usize::from(from))),
                    Some(LPARAM(
                        (&raw const notification).expose_provenance().cast_signed(),
                    )),
                );
            }
        }

        /// Which of its two embedded links the control marks `LIS_FOCUSED` —
        /// the one its focus rectangle is drawn on — or `None` while it marks
        /// neither.
        fn marked_link(&self) -> Option<i32> {
            (0..2).find(|&link| {
                let mut item = LITEM {
                    mask: LIF_ITEMINDEX | LIF_STATE,
                    iLink: link,
                    stateMask: LIS_FOCUSED,
                    ..Default::default()
                };
                // SAFETY: `LM_GETITEM` fills the `LITEM` its `lParam` points
                // at, which outlives this synchronous call.
                unsafe {
                    SendMessageW(
                        self.link,
                        LM_GETITEM,
                        None,
                        Some(LPARAM((&raw mut item).expose_provenance().cast_signed())),
                    );
                }
                item.state.contains(LIS_FOCUSED)
            })
        }

        /// Everything the link has asked the controller to open since the
        /// last call, oldest first.
        fn opened(&self) -> Vec<Opened> {
            self.messages
                .try_iter()
                .map(|message| match message {
                    BrightnessMessage::OpenConfigFile => Opened::ConfigFile,
                    BrightnessMessage::TrayOpenLogFolder => Opened::LogFolder,
                    other => panic!("a footer link sent {other:?}"),
                })
                .collect()
        }
    }

    impl Drop for FooterLinkHost {
        fn drop(&mut self) {
            // SAFETY: this value created `host` on the thread now dropping
            // it and is its only owner, so the window is destroyed exactly
            // once and by the thread that may destroy it; the link goes
            // with it as its child.
            unsafe {
                let _ = DestroyWindow(self.host);
            }
            if let Some(state) = WINDOW_STATE.with(|s| s.borrow_mut().take()) {
                state.palette.destroy();
                // SAFETY: the window that used these fonts was destroyed just
                // above, so no control has them selected any more. The
                // placeholder handles of a host that never built fonts are
                // null, which `DeleteObject` refuses without harm.
                unsafe {
                    let _ = DeleteObject(state.font_regular.get().into());
                    let _ = DeleteObject(state.font_bold.get().into());
                }
            }
        }
    }

    #[test]
    fn a_first_click_on_a_footer_link_that_lacks_focus_opens_its_target() {
        for (link, target) in [(0, Opened::ConfigFile), (1, Opened::LogFolder)] {
            let host = FooterLinkHost::new();
            host.click(link);
            assert_eq!(host.opened(), [target]);
        }
    }

    #[test]
    fn enter_on_the_first_footer_link_opens_the_config_file() {
        let host = FooterLinkHost::new();
        host.focus_the_control_above();
        host.press(VK_TAB);
        host.press(VK_RETURN);
        assert_eq!(host.opened(), [Opened::ConfigFile]);
        assert_eq!(FooterLinkHost::default_button_presses(), 0);
    }

    #[test]
    fn tab_then_enter_opens_the_log_folder() {
        let host = FooterLinkHost::new();
        host.focus_the_control_above();
        host.press(VK_TAB);
        host.press(VK_TAB);
        host.press(VK_RETURN);
        assert_eq!(host.opened(), [Opened::LogFolder]);
        assert_eq!(FooterLinkHost::default_button_presses(), 0);
    }

    #[test]
    fn tab_from_the_second_footer_link_moves_on_and_leaves_the_links_a_tab_stop() {
        let host = FooterLinkHost::new();
        host.focus_the_control_above();
        host.press(VK_TAB);
        host.press(VK_TAB);
        host.press(VK_TAB);
        assert_eq!(unsafe { GetFocus() }, host.default_button);
        // An earlier subclass of the control made it lose this style at this
        // point; see the footer link note in docs/architecture.md, "Settings
        // Window".
        let style = unsafe { GetWindowLongPtrW(host.link, GWL_STYLE) };
        assert_ne!(
            style & isize::try_from(WS_TABSTOP.0).unwrap(),
            0,
            "the link dropped out of the tab order, style {style:#x}"
        );
    }

    // The counterpart to every `default_button_presses() == 0` in this
    // section: without it, a host whose default button never counts a press
    // would let those assertions pass for a link that drops Enter.
    #[test]
    fn enter_on_a_control_that_does_not_claim_it_goes_to_the_default_button() {
        let host = FooterLinkHost::new();
        host.focus_the_control_above();
        host.press(VK_RETURN);
        assert_eq!(host.opened(), []);
        assert_eq!(FooterLinkHost::default_button_presses(), 1);
    }

    #[test]
    fn shift_tab_from_the_next_control_comes_back_onto_the_footer_links() {
        let host = FooterLinkHost::new();
        host.focus_the_control_above();
        host.press(VK_TAB);
        host.press(VK_TAB);
        host.press(VK_TAB);
        FooterLinkHost::with_shift_held(|| host.press(VK_TAB));
        assert_eq!(unsafe { GetFocus() }, host.link);
        assert_eq!(host.marked_link(), Some(0));
    }

    #[test]
    fn shift_tab_walks_back_from_the_second_footer_link_to_the_control_above() {
        let host = FooterLinkHost::new();
        host.focus_the_control_above();
        host.press(VK_TAB);
        host.press(VK_TAB);
        FooterLinkHost::with_shift_held(|| {
            host.press(VK_TAB);
            assert_eq!(unsafe { GetFocus() }, host.link);
            assert_eq!(host.marked_link(), Some(0));
            host.press(VK_TAB);
            assert_eq!(unsafe { GetFocus() }, host.above);
        });
    }

    #[test]
    fn the_control_marks_the_footer_link_the_keyboard_is_on() {
        let host = FooterLinkHost::new();
        host.focus_the_control_above();
        assert_eq!(host.marked_link(), None);
        host.press(VK_TAB);
        assert_eq!(host.marked_link(), Some(0));
        host.press(VK_TAB);
        assert_eq!(host.marked_link(), Some(1));
    }

    #[test]
    fn enter_opens_the_footer_link_that_was_clicked_last() {
        let host = FooterLinkHost::new();
        // The first click also gives the control focus, the second finds it
        // focused: the control handles the two differently.
        host.click(1);
        host.press(VK_RETURN);
        host.click(0);
        host.press(VK_RETURN);
        assert_eq!(
            host.opened(),
            [
                Opened::LogFolder,
                Opened::LogFolder,
                Opened::ConfigFile,
                Opened::ConfigFile
            ]
        );
        assert_eq!(FooterLinkHost::default_button_presses(), 0);
    }

    #[test]
    fn tabbing_onto_the_footer_links_starts_on_the_first_even_after_a_click_on_the_second() {
        let host = FooterLinkHost::new();
        host.click(1);
        host.focus_the_control_above();
        host.press(VK_TAB);
        assert_eq!(host.marked_link(), Some(0));
        host.press(VK_RETURN);
        assert_eq!(host.opened(), [Opened::LogFolder, Opened::ConfigFile]);
    }

    #[test]
    fn a_footer_link_notification_for_a_link_the_control_does_not_have_opens_nothing() {
        let host = FooterLinkHost::new();
        for code in [NM_CLICK, NM_RETURN] {
            host.notify(code, ID_LINK_CONFIG, 2);
        }
        assert_eq!(host.opened(), []);
    }

    #[test]
    fn a_click_or_enter_notification_from_another_control_opens_nothing() {
        let host = FooterLinkHost::new();
        for code in [NM_CLICK, NM_RETURN] {
            host.notify(code, ID_ABOVE, 0);
        }
        assert_eq!(host.opened(), []);
    }

    // ── Font rebuild ─────────────────────────────────────────────────────

    /// The face of `font`, as the font itself records it.
    fn face_of(font: HFONT) -> String {
        let mut logfont = LOGFONTW::default();
        // SAFETY: `GetObjectW` writes at most the byte count it is given,
        // which is the size of the `LOGFONTW` local it is pointed at.
        let written = unsafe {
            GetObjectW(
                font.into(),
                i32::try_from(size_of::<LOGFONTW>()).unwrap(),
                Some((&raw mut logfont).cast()),
            )
        };
        assert_ne!(written, 0, "not a font: {font:?}");
        let name = logfont.lfFaceName;
        let len = name
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(name.len());
        String::from_utf16_lossy(&name[..len])
    }

    /// The face `control` draws its text in.
    fn control_face(control: HWND) -> String {
        let font = unsafe { SendMessageW(control, WM_GETFONT, None, None) };
        face_of(HFONT(std::ptr::with_exposed_provenance_mut(
            font.0.cast_unsigned(),
        )))
    }

    #[test]
    fn a_font_rebuild_moves_the_controls_and_the_window_state_onto_the_new_face() {
        let host = FooterLinkHost::new();
        // Twice, so the second pass replaces real fonts and not the host's
        // placeholders: the controls must not be left on a freed handle.
        for face in ["Tahoma", "Segoe UI"] {
            with_window_state(|state| rebuild_fonts(state, 96, face));

            assert_eq!(control_face(host.link), face);
            assert_eq!(control_face(host.default_button), face);
            with_window_state(|state| {
                // What the custom-painted controls draw with.
                assert_eq!(face_of(state.font_regular.get()), face);
                assert_eq!(face_of(state.font_bold.get()), face);
            });
        }
    }
}
