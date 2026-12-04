//! The face translated text is drawn in.
//!
//! [`ui_face`] is the one place that names it: the settings window's fonts,
//! the text measurer behind its layout planner and the OSD error row all ask
//! here, so the layout is measured in the face the window then draws.
//!
//! GDI never reports a missing face. It draws the request in a substitute
//! (Arial, measured on a Windows 11 without the face asked for), and a
//! layout measured for one face would then be drawn in another. A language's
//! face is therefore confirmed before it is handed out, and replaced by
//! [`SEGOE_UI`] when the confirmation fails.

use std::sync::OnceLock;

use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontIndirectW, DEFAULT_CHARSET, DeleteDC, DeleteObject, GDI_ERROR,
    GetFontData, LOGFONTW, SelectObject,
};

use crate::core::i18n::Lang;

/// The face of every language whose script Segoe UI covers itself, and the
/// one a language falls back to when its own face is not installed: Segoe UI
/// carries the system's font-link chain, so text it has no glyphs for is
/// still drawn, in whatever font Windows links for it.
const SEGOE_UI: &str = "Segoe UI";

/// The face `lang`'s text is drawn in: its own if this machine draws a
/// request for it in that face, [`SEGOE_UI`] otherwise.
///
/// Resolved once per language and process. The answer feeds every paint of
/// the OSD error row, and a missing face should be reported once, not on
/// each of them. An answer GDI could not give is not kept: this call falls
/// back and the next one asks again.
#[must_use]
pub(super) fn ui_face(lang: Lang) -> &'static str {
    static RESOLVED: [OnceLock<&'static str>; Lang::ALL.len()] =
        [const { OnceLock::new() }; Lang::ALL.len()];
    let resolved = &RESOLVED[lang.index()];
    if let Some(face) = resolved.get() {
        return face;
    }
    match available_face(preferred_face(lang)) {
        Some(face) => resolved.get_or_init(|| face),
        None => SEGOE_UI,
    }
}

/// The face `lang`'s text is requested in: the font Windows uses for its own
/// interface in that language.
const fn preferred_face(lang: Lang) -> &'static str {
    match lang {
        Lang::English
        | Lang::German
        | Lang::French
        | Lang::Portuguese
        | Lang::Spanish
        | Lang::Indonesian
        | Lang::Russian
        | Lang::Turkish
        | Lang::Vietnamese
        | Lang::Italian
        | Lang::Dutch
        | Lang::Polish
        | Lang::Czech
        | Lang::Greek
        | Lang::Ukrainian => SEGOE_UI,
    }
}

/// `face` if GDI draws a request for it in that face, [`SEGOE_UI`] if it
/// substitutes another, `None` if GDI could not be asked.
fn available_face(face: &'static str) -> Option<&'static str> {
    // Nothing stands behind the fallback, so asking about it could only end
    // in the same answer.
    if face == SEGOE_UI {
        return Some(face);
    }
    let Some(realised) = is_realised(face) else {
        log::warn!(face; "UI font face could not be checked; drawing its language in Segoe UI");
        return None;
    };
    if realised {
        return Some(face);
    }
    log::warn!(face; "UI font face is not installed; drawing its language in Segoe UI");
    Some(SEGOE_UI)
}

/// Whether GDI draws a request for `face` in that face rather than in a
/// substitute; `None` if GDI could not be asked.
///
/// Decided from the family names in the realised font's own `name` table,
/// not from `GetTextFaceW`: that call answers with the font's localised name
/// on a Windows whose locale matches the font (Malgun Gothic comes back as
/// 맑은 고딕 on a Korean system), which a comparison with the requested name
/// would take for a substitute on exactly the machines the face is meant
/// for. The table lists every name the family goes by, in every language.
fn is_realised(face: &str) -> Option<bool> {
    let table = realised_name_table(face)?;
    Some(
        family_names(&table)
            .iter()
            .any(|name| name.eq_ignore_ascii_case(face)),
    )
}

/// The raw OpenType `name` table of the font GDI realises for a request of
/// `face` at the default size. Empty if the realised font has no such table:
/// a bitmap font, which is what a request without a family hint falls back
/// to for a face that is not installed. `None` if the device context or the
/// font could not be created, which says nothing about the face.
fn realised_name_table(face: &str) -> Option<Vec<u8>> {
    /// `GetFontData` takes a table tag as the four bytes in file order.
    const NAME_TABLE: u32 = u32::from_le_bytes(*b"name");

    let logfont = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        lfFaceName: logfont_face(face),
        ..Default::default()
    };
    // SAFETY: the DC and the font are created here, used only here, and
    // released on every path out of the block; the font is deselected before
    // it is deleted, which GDI requires. `GetFontData` is first asked for the
    // table's size and then given a buffer of exactly that many bytes
    // together with that length, so it writes nothing past `table`.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let font = CreateFontIndirectW(&raw const logfont);
        if font.is_invalid() {
            let _ = DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, font.into());

        let size = GetFontData(dc, NAME_TABLE, 0, None, 0);
        let mut table = match usize::try_from(size) {
            Ok(len) if size != GDI_ERROR.cast_unsigned() => vec![0u8; len],
            _ => Vec::new(),
        };
        if !table.is_empty() {
            let read = GetFontData(dc, NAME_TABLE, 0, Some(table.as_mut_ptr().cast()), size);
            if read != size {
                table.clear();
            }
        }

        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        Some(table)
    }
}

/// The family names an OpenType `name` table records for the Windows
/// platform: the names GDI knows the font by, one per language the font
/// names itself in. Anything malformed or out of bounds is skipped.
fn family_names(table: &[u8]) -> Vec<String> {
    /// Platform id of the records Windows reads; their strings are UTF-16BE.
    const WINDOWS_PLATFORM: u16 = 3;
    /// Name id of the family name, the one a `LOGFONTW` face name matches.
    const FAMILY_NAME: u16 = 1;
    /// Table header: version, record count, offset of the string storage.
    const HEADER_LEN: usize = 6;
    /// One name record: platform, encoding, language, name id, length, offset.
    const RECORD_LEN: usize = 12;

    let u16_at = |offset: usize| {
        let bytes = table.get(offset..)?.first_chunk::<2>()?;
        Some(u16::from_be_bytes(*bytes))
    };
    let (Some(count), Some(storage)) = (u16_at(2), u16_at(4)) else {
        return Vec::new();
    };
    (0..usize::from(count))
        .filter_map(|index| {
            let record = HEADER_LEN + RECORD_LEN * index;
            if u16_at(record)? != WINDOWS_PLATFORM || u16_at(record + 6)? != FAMILY_NAME {
                return None;
            }
            let start = usize::from(storage) + usize::from(u16_at(record + 10)?);
            let bytes = table.get(start..start + usize::from(u16_at(record + 8)?))?;
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            String::from_utf16(&units).ok()
        })
        .collect()
}

/// `face` as a `LOGFONTW` face name: NUL-terminated, cut to the 31 UTF-16
/// units the field holds beside its terminator.
#[must_use]
pub(super) fn logfont_face(face: &str) -> [u16; 32] {
    let mut name = [0u16; 32];
    for (slot, unit) in name.iter_mut().take(31).zip(face.encode_utf16()) {
        *slot = unit;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_language_is_drawn_in_segoe_ui() {
        for &lang in Lang::ALL {
            assert_eq!(ui_face(lang), "Segoe UI", "{}", lang.tag());
        }
    }

    #[test]
    fn a_face_that_is_not_installed_resolves_to_segoe_ui() {
        assert_eq!(available_face("No Such Face 7f3a91"), Some("Segoe UI"));
    }

    #[test]
    fn an_installed_face_other_than_segoe_ui_is_kept() {
        // Tahoma ships with every Windows edition, so this fails for a broken
        // check, not for a missing font.
        assert_eq!(available_face("Tahoma"), Some("Tahoma"));
    }

    /// The layout gates and the OSD width test measure each language in the
    /// face this module answers. If a face were missing here they would
    /// measure the fallback and pass for a font the user never sees, so a
    /// machine without one of the faces has to fail loudly instead.
    #[test]
    fn every_shipped_languages_face_is_realised_as_requested_on_this_machine() {
        let missing: Vec<String> = Lang::ALL
            .iter()
            .filter(|&&lang| is_realised(preferred_face(lang)) != Some(true))
            .map(|&lang| format!("{} ({})", preferred_face(lang), lang.tag()))
            .collect();
        assert!(
            missing.is_empty(),
            "not installed on this machine, so the layout gates would measure a substitute: {}",
            missing.join(", ")
        );
    }

    #[test]
    fn a_substitute_is_not_taken_for_the_face_that_was_asked_for() {
        assert_eq!(is_realised("Tahoma"), Some(true));
        assert_eq!(is_realised("No Such Face 7f3a91"), Some(false));
    }

    #[test]
    fn a_logfont_face_name_is_nul_terminated_and_cut_to_the_field() {
        let short = logfont_face("Segoe UI");
        assert_eq!(String::from_utf16_lossy(&short[..8]), "Segoe UI");
        assert!(short[8..].iter().all(|&unit| unit == 0));

        let long = logfont_face(&"x".repeat(40));
        assert!(long[..31].iter().all(|&unit| unit == u16::from(b'x')));
        assert_eq!(long[31], 0);
    }
}
