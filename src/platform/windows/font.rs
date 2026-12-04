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
    GetFontData, HDC, LOGFONTW, SelectObject,
};

use crate::core::i18n::Lang;

/// The face of every language whose script Segoe UI covers itself, and the
/// one a language falls back to when its own face is not installed: Segoe UI
/// carries the system's font-link chain, so text it has no glyphs for is
/// still drawn, in whatever font Windows links for it.
const SEGOE_UI: &str = "Segoe UI";

/// The face Japanese Windows draws its own interface in.
const YU_GOTHIC_UI: &str = "Yu Gothic UI";

/// The face Korean Windows draws its own interface in.
const MALGUN_GOTHIC: &str = "Malgun Gothic";

/// The face Simplified Chinese Windows draws its own interface in.
const MICROSOFT_YAHEI_UI: &str = "Microsoft YaHei UI";

/// The face Traditional Chinese Windows draws its own interface in.
const MICROSOFT_JHENGHEI_UI: &str = "Microsoft JhengHei UI";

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
        Lang::Japanese => YU_GOTHIC_UI,
        Lang::Korean => MALGUN_GOTHIC,
        Lang::SimplifiedChinese => MICROSOFT_YAHEI_UI,
        Lang::TraditionalChinese => MICROSOFT_JHENGHEI_UI,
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

    with_realised_font(face, |dc| {
        // SAFETY: `dc` holds a selected font for the whole closure.
        // `GetFontData` is first asked for the table's size and then given a
        // buffer of exactly that many bytes together with that length, so it
        // writes nothing past `table`.
        unsafe {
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
            table
        }
    })
}

/// Runs `query` on a memory device context with the font GDI realises for a
/// request of `face` at the default size selected into it. `None` if the
/// device context or the font could not be created.
fn with_realised_font<T>(face: &str, query: impl FnOnce(HDC) -> T) -> Option<T> {
    let logfont = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        lfFaceName: logfont_face(face),
        ..Default::default()
    };
    // SAFETY: the DC and the font are created here, lent to `query` only for
    // the duration of the call, and released on every return path (a panic in
    // `query` leaks them, which is safe);
    // the font is deselected before it is deleted, which GDI requires.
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
        let answer = query(dc);
        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        Some(answer)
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
    use windows::Win32::Globalization::{WC_NO_BEST_FIT_CHARS, WideCharToMultiByte};
    use windows::Win32::Graphics::Gdi::{GGI_MARK_NONEXISTING_GLYPHS, GetGlyphIndicesW};
    use windows::core::{BOOL, PCSTR, PCWSTR};

    use super::*;
    use crate::core::i18n::{every_field, strings};

    #[test]
    fn each_language_is_drawn_in_the_face_windows_uses_for_it() {
        for &lang in Lang::ALL {
            let expected = match lang {
                Lang::Japanese => "Yu Gothic UI",
                Lang::Korean => "Malgun Gothic",
                Lang::SimplifiedChinese => "Microsoft YaHei UI",
                Lang::TraditionalChinese => "Microsoft JhengHei UI",
                _ => "Segoe UI",
            };
            assert_eq!(ui_face(lang), expected, "{}", lang.tag());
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

    /// Characters of `text` the font GDI realises for `face` has no glyph
    /// for, in order of first appearance. Control characters (the line
    /// breaks of a message box) are never drawn, so they are not asked about.
    fn characters_without_a_glyph(face: &str, text: &str) -> Vec<char> {
        let mut distinct: Vec<char> = Vec::new();
        for c in text.chars().filter(|c| !c.is_control()) {
            if !distinct.contains(&c) {
                distinct.push(c);
            }
        }
        with_realised_font(face, |dc| {
            distinct
                .into_iter()
                .filter(|&c| {
                    let mut units = [0u16; 2];
                    let units = c.encode_utf16(&mut units);
                    let mut glyphs = [0u16; 2];
                    // SAFETY: `glyphs` holds as many entries as `units` has
                    // UTF-16 units, which is the count `GetGlyphIndicesW`
                    // is given and fills.
                    let written = unsafe {
                        GetGlyphIndicesW(
                            dc,
                            PCWSTR(units.as_ptr()),
                            i32::try_from(units.len()).expect("one character"),
                            glyphs.as_mut_ptr(),
                            GGI_MARK_NONEXISTING_GLYPHS,
                        )
                    };
                    written == GDI_ERROR.cast_unsigned()
                        || glyphs[..units.len()].contains(&MISSING_GLYPH)
                })
                .collect()
        })
        .expect("a memory DC and a font can be created")
    }

    /// The glyph index `GGI_MARK_NONEXISTING_GLYPHS` reports for a missing one.
    const MISSING_GLYPH: u16 = 0xFFFF;

    #[test]
    fn the_glyph_probe_tells_a_present_glyph_from_a_missing_one() {
        assert_eq!(characters_without_a_glyph("Segoe UI", "Abc"), []);
        assert_eq!(
            characters_without_a_glyph("Segoe UI", "A日本"),
            ['日', '本']
        );
    }

    /// The strings of `lang`'s table whose field name `keep` accepts, one
    /// after the other.
    fn table_text(lang: Lang, keep: impl Fn(&str) -> bool) -> String {
        every_field(strings(lang))
            .into_iter()
            .filter(|&(name, _)| keep(name))
            .map(|(_, value)| value)
            .collect()
    }

    fn every_field_name(_: &str) -> bool {
        true
    }

    /// Whether the app draws the field itself, in its language's face. The
    /// tray menu and tooltip (`tray_*`), message boxes (`msgbox_*`) and the
    /// title bar (`window_title`) are drawn by Windows in the system's font,
    /// whatever face the language has.
    fn drawn_in_its_own_face(name: &str) -> bool {
        !(name.starts_with("tray_") || name.starts_with("msgbox_") || name == "window_title")
    }

    /// A language drawn in a face of its own gets none of its text from
    /// font linking: a character that face lacks would be drawn in whatever
    /// font Windows links for it, in another weight and design, which is the
    /// mixed-font line the face was chosen to avoid. Every language whose
    /// face is not Segoe UI is checked, so a new one is covered by its entry
    /// in `preferred_face`.
    #[test]
    fn every_character_a_table_draws_in_its_own_face_has_a_glyph_there() {
        let mut failures = Vec::new();
        for &lang in Lang::ALL {
            let face = preferred_face(lang);
            if face == SEGOE_UI {
                continue;
            }
            let missing =
                characters_without_a_glyph(face, &table_text(lang, drawn_in_its_own_face));
            if !missing.is_empty() {
                failures.push(format!("{} in {face}: {missing:?}", lang.tag()));
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }

    /// Characters of `text` the Windows code page `code_page` cannot encode,
    /// in order of first appearance; a best-fit substitute counts as not
    /// encodable.
    fn characters_outside_code_page(code_page: u32, text: &str) -> Vec<char> {
        let mut outside: Vec<char> = Vec::new();
        for c in text.chars() {
            if outside.contains(&c) {
                continue;
            }
            let mut units = [0u16; 2];
            let units = c.encode_utf16(&mut units);
            let mut bytes = [0u8; 8];
            let mut used_default = BOOL(0);
            // SAFETY: `used_default` outlives the call, which writes one
            // `BOOL` through the pointer and nothing else.
            let written = unsafe {
                WideCharToMultiByte(
                    code_page,
                    WC_NO_BEST_FIT_CHARS,
                    units,
                    Some(&mut bytes),
                    PCSTR::null(),
                    Some(&raw mut used_default),
                )
            };
            if written == 0 || used_default.as_bool() {
                outside.push(c);
            }
        }
        outside
    }

    /// A Windows code page and the name a failure message gives it.
    struct CodePage {
        id: u32,
        name: &'static str,
    }

    /// The legacy code page that sets `lang`'s script apart from the scripts
    /// it shares code points with, if it has one. Japanese and Chinese share
    /// most code points, so a character from the wrong script still renders
    /// and reads plausibly to someone who knows neither; but a Chinese-only
    /// character form has no place in Shift-JIS, and the reverse holds for
    /// the Chinese code pages. Korean's UHC holds Hangul and only the Hanja
    /// forms Korean uses, so it flags a Chinese-only form as well. The
    /// `match` has no wildcard arm, so a new language fails to compile here
    /// until it is given an answer.
    fn legacy_code_page(lang: Lang) -> Option<CodePage> {
        match lang {
            Lang::Japanese => Some(CodePage {
                id: 932,
                name: "Shift-JIS",
            }),
            Lang::Korean => Some(CodePage {
                id: 949,
                name: "UHC",
            }),
            Lang::SimplifiedChinese => Some(CodePage {
                id: 20936,
                name: "GB2312",
            }),
            Lang::TraditionalChinese => Some(CodePage {
                id: 950,
                name: "Big5",
            }),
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
            | Lang::Ukrainian => None,
        }
    }

    /// A language gets a face of its own because Segoe UI does not cover its
    /// script, which is exactly the case in which a character from a
    /// neighbouring script can slip in unseen.
    #[test]
    fn every_language_drawn_in_its_own_face_has_a_legacy_code_page() {
        for &lang in Lang::ALL {
            if preferred_face(lang) != SEGOE_UI {
                assert!(legacy_code_page(lang).is_some(), "{}", lang.tag());
            }
        }
    }

    #[test]
    fn the_code_page_probe_flags_characters_from_another_script() {
        // Kanji, kana and full-width punctuation are Shift-JIS.
        assert_eq!(
            characters_outside_code_page(932, "明るさの設定、キー。"),
            []
        );
        // The same word in Simplified Chinese: 设 has no Shift-JIS encoding.
        assert_eq!(characters_outside_code_page(932, "设定"), ['设']);
        // Hangul has none either.
        assert_eq!(characters_outside_code_page(932, "설정"), ['설', '정']);
        // Hangul syllables, Korean spacing and punctuation are UHC; the
        // Simplified 设 is not.
        assert_eq!(characters_outside_code_page(949, "밝기 설정, 키."), []);
        assert_eq!(characters_outside_code_page(949, "设定"), ['设']);
        // Simplified characters and full-width punctuation are GB2312; the
        // Traditional 設 and the Japanese form 駅 (Chinese 驿) are not.
        // GB2312 does hold kana, so kana in Chinese text is not caught here.
        assert_eq!(characters_outside_code_page(20936, "亮度设置，键。"), []);
        assert_eq!(characters_outside_code_page(20936, "設定"), ['設']);
        assert_eq!(characters_outside_code_page(20936, "车站駅"), ['駅']);
        // Traditional characters and full-width punctuation are Big5; the
        // Simplified 设 is not.
        assert_eq!(characters_outside_code_page(950, "亮度設定，鍵。"), []);
        assert_eq!(characters_outside_code_page(950, "设定"), ['设']);
    }

    /// Every character a table adds to the English one belongs to its own
    /// script: a test the maintainer cannot replace by reading the text. The
    /// characters English already uses (Latin letters, `⚠`, `•`, `·`, `—`,
    /// `…`) are shared by every table by contract, and several of them have
    /// no legacy encoding, so they are not asked about.
    #[test]
    fn every_character_a_table_adds_to_english_is_in_its_languages_code_page() {
        let english = table_text(Lang::English, every_field_name);
        let mut failures = Vec::new();
        for (lang, code_page) in Lang::ALL
            .iter()
            .filter_map(|&lang| legacy_code_page(lang).map(|page| (lang, page)))
        {
            let CodePage { id, name } = code_page;
            let own: String = table_text(lang, every_field_name)
                .chars()
                .filter(|&c| !english.contains(c))
                .collect();
            let outside = characters_outside_code_page(id, &own);
            if !outside.is_empty() {
                failures.push(format!("{} outside {name}: {outside:?}", lang.tag()));
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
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
