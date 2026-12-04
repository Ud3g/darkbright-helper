//! GDI drawing primitives for the OSD window.
//!
//! This module owns the pure rendering layer: it draws into a device context
//! it is handed and knows nothing about window lifecycle or thread-local state.
//! GDI resource cleanup is handled by RAII guards (`SelectedFont`, `BackBuffer`)
//! and the `fill_rect` helper, so callers never balance `DeleteObject` by hand.

use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DEFAULT_QUALITY, DeleteDC, DeleteObject,
    FF_DONTCARE, FW_NORMAL, FillRect, GetTextExtentPoint32W, HBITMAP, HDC, HFONT, HGDIOBJ,
    OUT_DEFAULT_PRECIS, SRCCOPY, SelectObject, SetBkMode, SetTextAlign, SetTextColor, TA_LEFT,
    TA_RIGHT, TRANSPARENT, TextOutW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::core::i18n::{Lang, strings};

use super::font::ui_face;
use super::osd::{OsdMetrics, OsdRenderState};

/// Hardware brightness bar fill color (golden/orange).
const BAR_FILL_COLOR: u32 = 0x00D0_A030; // BGR: 48, 160, 208
/// Overlay dimming bar fill color (purple/violet).
const OVERLAY_FILL_COLOR: u32 = 0x00CC_6699; // BGR: 153, 102, 204
/// Progress bar background color (dark gray).
const BAR_BACKGROUND_COLOR: u32 = 0x0050_5050; // BGR: 80, 80, 80
/// Text color (white).
const TEXT_COLOR: u32 = 0x00FF_FFFF; // BGR: 255, 255, 255
/// Error bar color (red).
const BAR_ERROR_COLOR: u32 = 0x0000_00CC; // BGR: 204, 0, 0
/// Error text color (light red for visibility on dark background).
const ERROR_TEXT_COLOR: u32 = 0x0050_50FF; // BGR: 255, 80, 80

/// Icon for hardware brightness (sun symbol).
const ICON_HARDWARE: &str = "🔆";
/// Icon for overlay/dimming (sunglasses symbol).
const ICON_OVERLAY: &str = "🕶";

/// Fills `rect` with a solid `color` (BGR). The brush never escapes this call,
/// so no RAII wrapper is needed.
fn fill_rect(hdc: HDC, rect: &RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        FillRect(hdc, &raw const *rect, brush);
        let _ = DeleteObject(brush.into());
    }
}

/// Selects which font face the OSD draws with.
#[derive(Clone, Copy)]
enum FontFace {
    /// The percentage figures ("Segoe UI"). They are never translated, and
    /// their metrics feed the OSD's fixed geometry, so they keep one face
    /// whatever the language.
    Text,
    /// Emoji glyphs ("Segoe UI Emoji").
    Emoji,
    /// Text from the string table, in the face of the language it is
    /// written in.
    Translated(Lang),
}

/// Creates an OSD font of the given pixel height and face.
fn create_font(font_size: i32, face: FontFace) -> HFONT {
    // Owns the one face name that is not a literal; declared out here so it
    // outlives the `CreateFontW` call that reads through the pointer.
    let translated;
    let face_name = match face {
        FontFace::Text => w!("Segoe UI"),
        FontFace::Emoji => w!("Segoe UI Emoji"),
        FontFace::Translated(lang) => {
            translated = HSTRING::from(ui_face(lang));
            PCWSTR(translated.as_ptr())
        }
    };
    unsafe {
        CreateFontW(
            font_size,
            0,
            0,
            0,
            FW_NORMAL.0.cast_signed(),
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            u32::from(DEFAULT_PITCH.0 | FF_DONTCARE.0),
            face_name,
        )
    }
}

/// RAII guard that selects a font into a device context and, on drop, restores
/// the previously selected object and deletes the font.
struct SelectedFont {
    hdc: HDC,
    font: HFONT,
    old: HGDIOBJ,
}

impl SelectedFont {
    /// Creates a font of the given size/face and selects it into `hdc`.
    fn new(hdc: HDC, font_size: i32, face: FontFace) -> Self {
        let font = create_font(font_size, face);
        let old = unsafe { SelectObject(hdc, font.into()) };
        Self { hdc, font, old }
    }
}

impl Drop for SelectedFont {
    fn drop(&mut self) {
        // SAFETY: `self.hdc` is the DC this font was selected into and it
        // outlives the wrapper (the wrapper lives inside one paint call). The
        // order matters and is the reason this is a `Drop` at all: the font
        // must be deselected before it is deleted, because GDI refuses to
        // delete an object that is still selected into a DC.
        unsafe {
            SelectObject(self.hdc, self.old);
            let _ = DeleteObject(self.font.into());
        }
    }
}

/// RAII double-buffer: a memory DC with a compatible bitmap selected into it.
/// On drop it restores the old bitmap, deletes the bitmap, then deletes the DC.
struct BackBuffer {
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    width: i32,
    height: i32,
}

impl BackBuffer {
    /// Allocates a memory DC + compatible bitmap sized `width` x `height`,
    /// compatible with `target`. Returns `None` if any GDI allocation fails.
    fn new(target: HDC, width: i32, height: i32) -> Option<Self> {
        unsafe {
            let mem_dc = CreateCompatibleDC(Some(target));
            if mem_dc.is_invalid() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(target, width, height);
            if bitmap.is_invalid() {
                let _ = DeleteDC(mem_dc);
                return None;
            }
            let old_bitmap = SelectObject(mem_dc, bitmap.into());
            Some(Self {
                mem_dc,
                bitmap,
                old_bitmap,
                width,
                height,
            })
        }
    }

    /// The memory device context to draw into.
    fn dc(&self) -> HDC {
        self.mem_dc
    }

    /// Copies the back buffer onto `target` at the origin.
    fn blit_to(&self, target: HDC) {
        unsafe {
            let _ = BitBlt(
                target,
                0,
                0,
                self.width,
                self.height,
                Some(self.mem_dc),
                0,
                0,
                SRCCOPY,
            );
        }
    }
}

impl Drop for BackBuffer {
    fn drop(&mut self) {
        // SAFETY: this type owns the memory DC and the bitmap it created, and
        // releases each exactly once. The order is load-bearing: the original
        // bitmap goes back into the DC first (GDI will not delete a selected
        // object), then the bitmap, then the DC that held it.
        unsafe {
            SelectObject(self.mem_dc, self.old_bitmap);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

/// Paints the OSD content into `hdc` using double-buffering.
///
/// `client_rect` is the window's client rectangle; `state` and `metrics` are
/// snapshots taken by the caller — this function reads no thread-local state.
///
/// # Safety
///
/// `hdc` must be a valid device context (e.g. from `BeginPaint`).
pub(super) unsafe fn paint(
    hdc: HDC,
    client_rect: &RECT,
    state: &OsdRenderState,
    metrics: &OsdMetrics,
) {
    let width = client_rect.right - client_rect.left;
    let height = client_rect.bottom - client_rect.top;

    // Double-buffer to avoid flicker; the guard cleans up on drop.
    let Some(buffer) = BackBuffer::new(hdc, width, height) else {
        return;
    };
    let mem_dc = buffer.dc();

    fill_rect(mem_dc, client_rect, super::osd::OSD_BACKGROUND_COLOR);

    draw_brightness_bars(mem_dc, client_rect, state, metrics);

    if state.is_error {
        draw_error_message(mem_dc, client_rect, state.lang, metrics);
    }

    buffer.blit_to(hdc);
}

/// Draws the bidirectional brightness bar.
///
/// Layout: `|pad|pct 🕶 ░░░░██████|gap|██████░░░░ 🔆 pct|pad|`
///
/// - Left half: overlay dimming (fills right-to-left)
/// - Right half: hardware brightness (fills left-to-right)
/// - Small gap separates the two halves
fn draw_brightness_bars(
    hdc: HDC,
    client_rect: &RECT,
    state: &OsdRenderState,
    metrics: &OsdMetrics,
) {
    log::trace!(
        hardware_brightness = state.hardware_brightness,
        overlay_opacity = state.overlay_opacity,
        is_error = state.is_error;
        "Drawing bidirectional brightness bar"
    );

    // Use fixed bar position based on compact height (OSD_HEIGHT).
    // This keeps the bar in the same position whether or not the error row is visible.
    // When expanded for errors, the extra space is at the bottom for the error message.
    let bar_top = (metrics.height - metrics.bar_height) / 2;

    draw_overlay_section(hdc, client_rect, bar_top, state.overlay_opacity, metrics);

    draw_hardware_section(
        hdc,
        client_rect,
        bar_top,
        state.hardware_brightness,
        state.is_error,
        metrics,
    );
}

/// Draws the hardware brightness section (right half of the bidirectional bar).
///
/// Layout: `|...|gap|████████░░░░░░░░░░ 🔆 100%|pad|`
///
/// The bar fills from left to right based on hardware brightness percentage.
fn draw_hardware_section(
    hdc: HDC,
    client_rect: &RECT,
    bar_top: i32,
    hardware_brightness: u8,
    is_error: bool,
    metrics: &OsdMetrics,
) {
    let width = client_rect.right - client_rect.left;

    let padding = metrics.padding;
    let percent_text_width = metrics.percent_text_width;
    let icon_width = metrics.icon_width;
    let bar_gap = metrics.bar_gap;
    let bar_height = metrics.bar_height;

    // Full layout: |pad|pct|ico|left_bar|gap|right_bar|ico|pct|pad|
    let content_width = width - (padding * 2);
    let total_bar_width = content_width - (percent_text_width * 2) - (icon_width * 2) - bar_gap;
    let single_bar_width = total_bar_width / 2;

    let bar_left = padding + percent_text_width + icon_width + single_bar_width + bar_gap;

    draw_single_bar(
        hdc,
        bar_left,
        bar_top,
        single_bar_width,
        bar_height,
        hardware_brightness,
        is_error,
    );

    // Icon position: right of bar with small padding
    let icon_x = bar_left + single_bar_width + 2;
    draw_icon(hdc, icon_x, bar_top, ICON_HARDWARE, metrics);

    // Percentage text position: right of icon (left-aligned)
    let percent_x = icon_x + icon_width;
    draw_percentage_text(hdc, percent_x, bar_top, hardware_brightness, false, metrics);
}

/// Draws the overlay dimming section (left half of the bidirectional bar).
///
/// Layout: `|pad|30% 🕶 ░░░░░░░░░░░░░░██████|gap|...|`
///
/// The bar fills from right to left based on overlay opacity percentage.
fn draw_overlay_section(
    hdc: HDC,
    client_rect: &RECT,
    bar_top: i32,
    overlay_opacity: u8,
    metrics: &OsdMetrics,
) {
    let width = client_rect.right - client_rect.left;

    let padding = metrics.padding;
    let percent_text_width = metrics.percent_text_width;
    let icon_width = metrics.icon_width;
    let bar_gap = metrics.bar_gap;
    let bar_height = metrics.bar_height;

    // Full layout: |pad|pct|ico|left_bar|gap|right_bar|ico|pct|pad|
    let content_width = width - (padding * 2);
    let total_bar_width = content_width - (percent_text_width * 2) - (icon_width * 2) - bar_gap;
    let single_bar_width = total_bar_width / 2;

    let bar_left = padding + percent_text_width + icon_width;

    let bg_rect = RECT {
        left: bar_left,
        top: bar_top,
        right: bar_left + single_bar_width,
        bottom: bar_top + bar_height,
    };
    fill_rect(hdc, &bg_rect, BAR_BACKGROUND_COLOR);

    // Draw filled portion (fills from right to left)
    let fill_width =
        i32::try_from(i64::from(single_bar_width) * i64::from(overlay_opacity) / 100).unwrap_or(0);
    if fill_width > 0 {
        let filled = RECT {
            left: bar_left + single_bar_width - fill_width, // Start from right side
            top: bar_top,
            right: bar_left + single_bar_width,
            bottom: bar_top + bar_height,
        };
        fill_rect(hdc, &filled, OVERLAY_FILL_COLOR);
    }

    // Percentage text position: right-aligned so "%" stays at fixed position
    let percent_right_x = padding + percent_text_width;
    draw_percentage_text(
        hdc,
        percent_right_x,
        bar_top,
        overlay_opacity,
        true,
        metrics,
    );

    // Icon position: left of bar with small padding
    let icon_x = padding + percent_text_width;
    draw_icon(hdc, icon_x, bar_top, ICON_OVERLAY, metrics);
}

/// Draws an icon (emoji) at the specified position.
fn draw_icon(hdc: HDC, x: i32, y: i32, icon: &str, metrics: &OsdMetrics) {
    let font_size = metrics.font_size;
    let bar_height = metrics.bar_height;

    // Select an emoji font; the guard restores + deletes on drop.
    let _font = SelectedFont::new(hdc, font_size, FontFace::Emoji);

    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(TEXT_COLOR));
    }

    let wide_text: Vec<u16> = icon.encode_utf16().collect();
    let text_y = y + (bar_height - font_size) / 2;
    unsafe {
        let _ = TextOutW(hdc, x, text_y, &wide_text);
    }
}

/// Draws a single progress bar.
fn draw_single_bar(hdc: HDC, x: i32, y: i32, width: i32, height: i32, percent: u8, is_error: bool) {
    let bg_rect = RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    };
    fill_rect(hdc, &bg_rect, BAR_BACKGROUND_COLOR);

    let fill_width = i32::try_from(i64::from(width) * i64::from(percent) / 100).unwrap_or(0);
    if fill_width > 0 {
        let filled = RECT {
            left: x,
            top: y,
            right: x + fill_width,
            bottom: y + height,
        };
        let fill_color = if is_error {
            BAR_ERROR_COLOR
        } else {
            BAR_FILL_COLOR
        };
        fill_rect(hdc, &filled, fill_color);
    }
}

/// Draws the percentage text next to a bar.
///
/// # Arguments
///
/// * `hdc` - Device context to draw on.
/// * `x` - X coordinate (left edge if `right_align` is false, right edge if true).
/// * `y` - Y coordinate (top of bar area, text is centered vertically).
/// * `percent` - Percentage value to display.
/// * `right_align` - If true, text is right-aligned (x is the right edge).
fn draw_percentage_text(
    hdc: HDC,
    x: i32,
    y: i32,
    percent: u8,
    right_align: bool,
    metrics: &OsdMetrics,
) {
    let font_size = metrics.font_size;
    let bar_height = metrics.bar_height;

    // Select the text font; the guard restores + deletes on drop.
    let _font = SelectedFont::new(hdc, font_size, FontFace::Text);

    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(TEXT_COLOR));

        let align = if right_align { TA_RIGHT } else { TA_LEFT };
        SetTextAlign(hdc, align);
    }

    let text = format!("{percent}%");
    let wide_text: Vec<u16> = text.encode_utf16().collect();

    // Center text vertically with the bar
    let text_y = y + (bar_height - font_size).saturating_div(2);
    unsafe {
        let _ = TextOutW(hdc, x, text_y, &wide_text);

        // Restore default alignment (draw state, not a resource).
        SetTextAlign(hdc, TA_LEFT);
    }
}

/// Width of `text` drawn with the font currently selected into `hdc`, or
/// `None` if GDI cannot measure it. `TextOutW` draws one unformatted line,
/// which is exactly the extent `GetTextExtentPoint32W` reports.
fn text_width(hdc: HDC, text: &[u16]) -> Option<i32> {
    let mut size = SIZE::default();
    // SAFETY: `size` is a live local the call writes through, and the binding
    // passes `text`'s own length, so nothing is read past the slice.
    unsafe { GetTextExtentPoint32W(hdc, text, &raw mut size) }
        .as_bool()
        .then_some(size.cx)
}

/// Draws the error message centered in the error row at the bottom of the
/// OSD, in `lang` and in that language's face.
///
/// The error row occupies the bottom `error_row_height` pixels of the expanded window.
/// This function should only be called when the window is in expanded (error) mode.
fn draw_error_message(hdc: HDC, client_rect: &RECT, lang: Lang, metrics: &OsdMetrics) {
    let font_size = metrics.font_size;
    let error_row_height = metrics.error_row_height;

    // Select the text font; the guard restores + deletes on drop.
    let _font = SelectedFont::new(hdc, font_size, FontFace::Translated(lang));

    let wide_text: Vec<u16> = strings(lang).osd_ddc_error.encode_utf16().collect();

    // Calculate position - centered horizontally, in footer area at bottom
    let width = client_rect.right - client_rect.left;
    // A text that cannot be measured starts at the padding rather than at a
    // guessed centre.
    let x = text_width(hdc, &wide_text).map_or(metrics.padding, |text_w| (width - text_w) / 2);
    let y = client_rect.bottom - error_row_height + (error_row_height - font_size) / 2;

    unsafe {
        // Red so the error row reads as an error.
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(ERROR_TEXT_COLOR));
        let _ = TextOutW(hdc, x, y, &wide_text);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_error_message_fits_the_osd_in_every_language_at_every_dpi() {
        use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};

        use super::super::osd::OsdMetrics;
        use super::{FontFace, SelectedFont, text_width};
        use crate::core::i18n::{Lang, strings};

        let dc = unsafe { CreateCompatibleDC(None) };
        assert!(
            !dc.is_invalid(),
            "no memory DC — the test would measure nothing"
        );
        let mut failures: Vec<String> = Vec::new();
        for dpi in [96, 120, 144, 192] {
            let metrics = OsdMetrics::for_dpi(dpi);
            let available = metrics.width - 2 * metrics.padding;
            for &lang in Lang::ALL {
                let _font = SelectedFont::new(dc, metrics.font_size, FontFace::Translated(lang));
                let text = strings(lang).osd_ddc_error;
                let wide: Vec<u16> = text.encode_utf16().collect();
                let needed = text_width(dc, &wide).expect("GDI measured the error text");
                if needed > available {
                    failures.push(format!(
                        "| {} | {dpi} | {text} | {available} | {needed} |",
                        lang.tag()
                    ));
                }
            }
        }
        unsafe {
            let _ = DeleteDC(dc);
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }

    #[test]
    fn the_error_row_text_comes_from_the_string_table() {
        use crate::core::i18n::{Lang, strings};

        // The renderer must not carry its own copy of this text; a translation
        // would then only change one of the two.
        assert_eq!(
            strings(Lang::English).osd_ddc_error,
            "DDC Error - Adjustment failed"
        );
    }
}
