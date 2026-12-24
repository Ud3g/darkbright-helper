use super::{
    ENGLISH, HotkeyStatusKey, Lang, LanguageSetting, SYSTEM_LANGUAGE, Strings, TextKey,
    every_field, hotkey_status_text, strings,
};

/// `Lang::index` panics on a variant missing from [`Lang::ALL`], and it
/// runs on the tray and settings language-push paths, so the list has to
/// stay complete. The `match` names every variant with no wildcard arm, so
/// a new one fails to compile here until it is added to both.
#[test]
fn every_language_variant_appears_in_all() {
    for lang in [
        Lang::English,
        Lang::German,
        Lang::French,
        Lang::Portuguese,
        Lang::Spanish,
        Lang::Indonesian,
        Lang::Russian,
        Lang::Turkish,
        Lang::Vietnamese,
        Lang::Italian,
        Lang::Dutch,
        Lang::Polish,
        Lang::Czech,
        Lang::Greek,
        Lang::Ukrainian,
        Lang::Japanese,
        Lang::Korean,
        Lang::SimplifiedChinese,
        Lang::TraditionalChinese,
    ] {
        let listed = match lang {
            Lang::English => Lang::ALL.contains(&Lang::English),
            Lang::German => Lang::ALL.contains(&Lang::German),
            Lang::French => Lang::ALL.contains(&Lang::French),
            Lang::Portuguese => Lang::ALL.contains(&Lang::Portuguese),
            Lang::Spanish => Lang::ALL.contains(&Lang::Spanish),
            Lang::Indonesian => Lang::ALL.contains(&Lang::Indonesian),
            Lang::Russian => Lang::ALL.contains(&Lang::Russian),
            Lang::Turkish => Lang::ALL.contains(&Lang::Turkish),
            Lang::Vietnamese => Lang::ALL.contains(&Lang::Vietnamese),
            Lang::Italian => Lang::ALL.contains(&Lang::Italian),
            Lang::Dutch => Lang::ALL.contains(&Lang::Dutch),
            Lang::Polish => Lang::ALL.contains(&Lang::Polish),
            Lang::Czech => Lang::ALL.contains(&Lang::Czech),
            Lang::Greek => Lang::ALL.contains(&Lang::Greek),
            Lang::Ukrainian => Lang::ALL.contains(&Lang::Ukrainian),
            Lang::Japanese => Lang::ALL.contains(&Lang::Japanese),
            Lang::Korean => Lang::ALL.contains(&Lang::Korean),
            Lang::SimplifiedChinese => Lang::ALL.contains(&Lang::SimplifiedChinese),
            Lang::TraditionalChinese => Lang::ALL.contains(&Lang::TraditionalChinese),
        };
        assert!(listed, "{lang:?} is missing from Lang::ALL");
    }
}

/// `tag` in BCP-47's canonical casing (RFC 5646 §2.1.1): the language
/// subtag lowercase, a four-letter script subtag in title case, a two-letter
/// region subtag uppercase.
fn canonically_cased(tag: &str) -> String {
    tag.split('-')
        .enumerate()
        .map(|(i, subtag)| match subtag.len() {
            4 if i > 0 => subtag[..1].to_ascii_uppercase() + &subtag[1..].to_ascii_lowercase(),
            2 if i > 0 => subtag.to_ascii_uppercase(),
            _ => subtag.to_ascii_lowercase(),
        })
        .collect::<Vec<_>>()
        .join("-")
}

#[test]
fn the_casing_rule_follows_bcp_47() {
    assert_eq!(canonically_cased("ZH-hans"), "zh-Hans");
    assert_eq!(canonically_cased("de-at"), "de-AT");
    assert_eq!(canonically_cased("DE"), "de");
}

#[test]
fn every_language_tag_is_unique_and_canonically_cased() {
    let mut seen = Vec::new();
    for lang in Lang::ALL {
        let tag = lang.tag();
        assert!(!tag.is_empty(), "{lang:?} has an empty tag");
        assert_eq!(
            tag,
            canonically_cased(tag),
            "{lang:?} tag is not canonically cased"
        );
        assert!(!seen.contains(&tag), "duplicate tag {tag}");
        seen.push(tag);
    }
}

#[test]
fn no_field_in_any_language_is_empty() {
    for &lang in Lang::ALL {
        for (name, value) in every_field(strings(lang)) {
            assert!(!value.is_empty(), "{lang:?} has an empty {name}");
        }
    }
}

#[test]
fn english_is_the_table_returned_for_english() {
    assert_eq!(strings(Lang::English).osd_ddc_error, ENGLISH.osd_ddc_error);
}

#[test]
fn the_quit_command_keeps_its_product_name_placeholder() {
    for &lang in Lang::ALL {
        assert!(
            strings(lang).tray_menu_quit_fmt.contains("{name}"),
            "{lang:?} dropped the {{name}} placeholder from the quit command"
        );
    }
}

/// The command opens a page where the user still has to act, which a
/// Windows menu marks with an ellipsis. A translation that drops it also
/// drops the hint that nothing is submitted by the click alone.
#[test]
fn the_feedback_command_ends_in_an_ellipsis_in_every_language() {
    for &lang in Lang::ALL {
        let text = strings(lang).tray_menu_share_feedback;
        assert!(text.ends_with('…'), "{}: {text:?}", lang.tag());
    }
}

#[test]
fn every_key_resolves_to_a_non_empty_string_in_every_language() {
    const KEYS: &[TextKey] = &[
        TextKey::HeaderGeneral,
        TextKey::LabelLanguage,
        TextKey::Autostart,
        TextKey::LabelStep,
        TextKey::UnitPercentStep,
        TextKey::HeaderHotkeys,
        TextKey::LabelHotkeyUp,
        TextKey::LabelHotkeyDown,
        TextKey::Intercept,
        TextKey::HintIntercept,
        TextKey::HeaderOsd,
        TextKey::LabelTimeout,
        TextKey::UnitMilliseconds,
        TextKey::LabelOpacity,
        TextKey::UnitPercentOpacity,
        TextKey::HeaderAdvanced,
        TextKey::ResyncCheck,
        TextKey::UnitSecondsResync,
        TextKey::InactivityCheck,
        TextKey::UnitSecondsInactivity,
        TextKey::LogCheck,
        TextKey::LabelLogLevel,
        TextKey::HintLogging,
        TextKey::FooterLinks,
        TextKey::ButtonRestoreDefaults,
        TextKey::ButtonClose,
    ];
    for &lang in Lang::ALL {
        let s = strings(lang);
        for &key in KEYS {
            assert!(!s.get(key).is_empty(), "{lang:?} has no text for {key:?}");
        }
    }
}

#[test]
fn english_key_names_equal_the_wire_names() {
    // In English the display name of every named key is its wire name,
    // which is what keeps `english_display_text_matches_the_stored_format`
    // in hotkey.rs true after key names are routed through this table.
    let s = strings(Lang::English);
    assert_eq!(s.key_up, "Up");
    assert_eq!(s.key_down, "Down");
    assert_eq!(s.key_left, "Left");
    assert_eq!(s.key_right, "Right");
    assert_eq!(s.key_page_up, "PageUp");
    assert_eq!(s.key_page_down, "PageDown");
    assert_eq!(s.key_home, "Home");
    assert_eq!(s.key_end, "End");
    assert_eq!(s.key_insert, "Insert");
    assert_eq!(s.key_delete, "Delete");
    assert_eq!(s.key_space, "Space");
    assert_eq!(s.key_tab, "Tab");
    assert_eq!(s.key_enter, "Enter");
    assert_eq!(s.key_escape, "Escape");
    assert_eq!(s.key_backspace, "Backspace");
    assert_eq!(s.label_language, "Language");
    assert_eq!(s.language_system_default, "System default");
}

#[test]
fn the_footer_link_row_keeps_both_link_spans() {
    for &lang in Lang::ALL {
        let text = strings(lang).get(TextKey::FooterLinks);
        assert_eq!(
            text.matches("<a>").count(),
            2,
            "{lang:?} footer must keep exactly two <a> spans, or SysLink indices shift"
        );
        assert_eq!(text.matches("</a>").count(), 2);
    }
}

#[test]
fn message_box_formats_keep_their_placeholders() {
    for &lang in Lang::ALL {
        let s = strings(lang);
        assert!(s.msgbox_hotkey_advice_fmt.contains("{path}"), "{lang:?}");
        assert!(
            s.msgbox_autostart_failed_fmt.contains("{error}"),
            "{lang:?}"
        );
    }
}

#[test]
fn the_rebind_restore_failure_keeps_both_error_placeholders() {
    for &lang in Lang::ALL {
        let text = strings(lang).hotkey_status_restore_also_failed_fmt;
        assert!(text.contains("{error}"), "{lang:?}");
        assert!(text.contains("{restore_error}"), "{lang:?}");
    }
}

#[test]
fn each_language_has_its_tag_and_native_name() {
    for (lang, tag, name) in [
        (Lang::German, "de", "Deutsch"),
        (Lang::English, "en", "English"),
        (Lang::French, "fr", "Français"),
        (Lang::Portuguese, "pt", "Português (Brasil)"),
        (Lang::Spanish, "es", "Español"),
        (Lang::Indonesian, "id", "Bahasa Indonesia"),
        (Lang::Russian, "ru", "Русский"),
        (Lang::Turkish, "tr", "Türkçe"),
        (Lang::Vietnamese, "vi", "Tiếng Việt"),
        (Lang::Italian, "it", "Italiano"),
        (Lang::Dutch, "nl", "Nederlands"),
        (Lang::Polish, "pl", "Polski"),
        (Lang::Czech, "cs", "Čeština"),
        (Lang::Greek, "el", "Ελληνικά"),
        (Lang::Ukrainian, "uk", "Українська"),
        (Lang::Japanese, "ja", "日本語"),
        (Lang::Korean, "ko", "한국어"),
        (Lang::SimplifiedChinese, "zh-Hans", "简体中文"),
        (Lang::TraditionalChinese, "zh-Hant", "繁體中文"),
    ] {
        assert_eq!(lang.tag(), tag);
        assert_eq!(lang.native_name(), name);
    }
    assert_eq!(strings(Lang::German).button_close, "Schließen");
}

#[test]
fn all_is_sorted_by_native_name() {
    let names: Vec<String> = Lang::ALL
        .iter()
        .map(|lang| lang.native_name().to_lowercase())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "Lang::ALL must stay in native-name order");
}

// Every list but the Japanese and Chinese ones starts with the tooltip's lead and
// separator: Korean and the Latin, Cyrillic and Greek scripts write them as English does.
const GERMAN_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "header_hotkeys",
    "key_mod_alt",
    "key_mod_win",
    "key_separator",
    "key_tab",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
    "msgbox_title_autostart",
];

const FRENCH_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_win",
    "key_separator",
    "key_tab",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

const PORTUGUESE_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

// Matches Portuguese's list today; a coincidence, not a shared rule, so it
// stays a separate const rather than a shared reference that would make a
// future correction to either list silently change both.
const VIETNAMESE_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

const SPANISH_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "header_general",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_win",
    "key_separator",
    "key_tab",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

const INDONESIAN_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_page_up",
    "key_page_down",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "label_log_level",
];

const RUSSIAN_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_backspace",
    "unit_percent_step",
    "unit_percent_opacity",
];

const TURKISH_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_enter",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
];

const ITALIAN_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_tab",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

const DUTCH_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

const POLISH_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
    "msgbox_title_autostart",
];

const CZECH_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

const GREEK_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
    "unit_seconds_resync",
    "unit_seconds_inactivity",
];

const UKRAINIAN_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_percent_opacity",
];

// Japanese keeps the English key names in the spelling Microsoft's Japanese
// style guide gives them in shortcut labels. The arrows (arrow symbols),
// `Esc` and `BackSpace` are spelled differently from English and so are not
// listed.
const JAPANESE_SAME_AS_ENGLISH: &[&str] = &[
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_page_up",
    "key_page_down",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_space",
    "key_tab",
    "key_enter",
    "unit_percent_step",
    "unit_percent_opacity",
];

// Korean keeps the English key names Microsoft's Korean style guide uses in
// shortcuts, and for Insert and Delete, which it does not list, the names Korean
// key caps show. The arrows, Space and Backspace are written in Hangul, and
// Page Up / Page Down with a space, so they are not listed. The millisecond unit
// is the symbol because the spelled-out unit does not fit its slot.
const KOREAN_SAME_AS_ENGLISH: &[&str] = &[
    "tray_tip_lead",
    "tray_tip_separator",
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "unit_percent_step",
    "unit_milliseconds",
    "unit_percent_opacity",
];

// Simplified Chinese keeps the English key names its Microsoft style guide gives
// in shortcuts. The arrows and Space are written in Chinese, and Page Up /
// Page Down with a space, so they are not listed.
const SIMPLIFIED_CHINESE_SAME_AS_ENGLISH: &[&str] = &[
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "key_backspace",
    "unit_percent_step",
    "unit_percent_opacity",
];

// Traditional Chinese keeps the English key names its Microsoft style guide
// gives in shortcuts. The arrows, Space and Backspace are written in Chinese,
// and Page Up / Page Down with a space, so they are not listed.
const TRADITIONAL_CHINESE_SAME_AS_ENGLISH: &[&str] = &[
    "key_mod_ctrl",
    "key_mod_alt",
    "key_mod_shift",
    "key_mod_win",
    "key_separator",
    "key_home",
    "key_end",
    "key_insert",
    "key_delete",
    "key_tab",
    "key_enter",
    "unit_percent_step",
    "unit_percent_opacity",
];

/// Fields a language deliberately leaves identical to English. A field that
/// matches English without being listed here is most likely one nobody
/// translated. The `match` has no wildcard arm, so a new language fails to
/// compile here until its list is written.
fn same_as_english(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::English => &[],
        Lang::German => GERMAN_SAME_AS_ENGLISH,
        Lang::French => FRENCH_SAME_AS_ENGLISH,
        Lang::Portuguese => PORTUGUESE_SAME_AS_ENGLISH,
        Lang::Vietnamese => VIETNAMESE_SAME_AS_ENGLISH,
        Lang::Spanish => SPANISH_SAME_AS_ENGLISH,
        Lang::Indonesian => INDONESIAN_SAME_AS_ENGLISH,
        Lang::Russian => RUSSIAN_SAME_AS_ENGLISH,
        Lang::Turkish => TURKISH_SAME_AS_ENGLISH,
        Lang::Italian => ITALIAN_SAME_AS_ENGLISH,
        Lang::Dutch => DUTCH_SAME_AS_ENGLISH,
        Lang::Polish => POLISH_SAME_AS_ENGLISH,
        Lang::Czech => CZECH_SAME_AS_ENGLISH,
        Lang::Greek => GREEK_SAME_AS_ENGLISH,
        Lang::Ukrainian => UKRAINIAN_SAME_AS_ENGLISH,
        Lang::Japanese => JAPANESE_SAME_AS_ENGLISH,
        Lang::Korean => KOREAN_SAME_AS_ENGLISH,
        Lang::SimplifiedChinese => SIMPLIFIED_CHINESE_SAME_AS_ENGLISH,
        Lang::TraditionalChinese => TRADITIONAL_CHINESE_SAME_AS_ENGLISH,
    }
}

#[test]
fn a_field_equal_to_english_is_a_declared_decision() {
    let english: Vec<(&str, &str)> = every_field(&ENGLISH).into_iter().collect();
    let mut failures = Vec::new();
    for &lang in Lang::ALL {
        if lang == Lang::English {
            continue;
        }
        let declared = same_as_english(lang);
        for ((name, value), &(_, source)) in every_field(strings(lang)).into_iter().zip(&english) {
            // Config tokens, pinned to English by their own test.
            if name.starts_with("log_level_") {
                continue;
            }
            let identical = value == source;
            if identical != declared.contains(&name) {
                let relation = if identical {
                    "equals"
                } else {
                    "no longer equals"
                };
                failures.push(format!(
                    "{}: {name} {relation} English ({value:?})",
                    lang.tag()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn native_names_are_non_empty_and_unique() {
    let mut seen = Vec::new();
    for lang in Lang::ALL {
        let name = lang.native_name();
        assert!(!name.is_empty(), "{lang:?} has an empty native name");
        assert!(!seen.contains(&name), "duplicate native name {name}");
        seen.push(name);
    }
}

#[test]
fn index_round_trips_through_all() {
    for (i, &lang) in Lang::ALL.iter().enumerate() {
        assert_eq!(lang.index(), i);
        assert_eq!(Lang::from_index(i), Some(lang));
    }
    assert_eq!(Lang::from_index(Lang::ALL.len()), None);
}

#[test]
fn every_format_field_keeps_the_english_placeholders() {
    // Each `_fmt` field and the placeholders it must carry. A translation
    // that drops or misspells one would leave `{path}` literal on screen.
    type FormatCase = (
        &'static str,
        fn(&Strings) -> &'static str,
        &'static [&'static str],
    );
    let formats: &[FormatCase] = &[
        ("tray_menu_quit_fmt", |s| s.tray_menu_quit_fmt, &["{name}"]),
        (
            "hotkey_status_restore_also_failed_fmt",
            |s| s.hotkey_status_restore_also_failed_fmt,
            &["{error}", "{restore_error}"],
        ),
        (
            "msgbox_hotkey_advice_fmt",
            |s| s.msgbox_hotkey_advice_fmt,
            &["{path}"],
        ),
        (
            "msgbox_autostart_failed_fmt",
            |s| s.msgbox_autostart_failed_fmt,
            &["{error}"],
        ),
    ];
    for &lang in Lang::ALL {
        let s = strings(lang);
        for (name, get, placeholders) in formats {
            for placeholder in *placeholders {
                assert!(
                    get(s).contains(placeholder),
                    "{lang:?}: {name} lost {placeholder}"
                );
            }
        }
    }
}

#[test]
fn lookup_matches_whole_tags_case_insensitively() {
    assert_eq!(Lang::lookup("de"), Some(Lang::German));
    assert_eq!(Lang::lookup("DE"), Some(Lang::German));
    assert_eq!(Lang::lookup("en"), Some(Lang::English));
    assert_eq!(Lang::lookup("ja"), Some(Lang::Japanese));
    assert_eq!(Lang::lookup("JA"), Some(Lang::Japanese));
    assert_eq!(Lang::lookup("ko"), Some(Lang::Korean));
    assert_eq!(Lang::lookup("KO"), Some(Lang::Korean));
    assert_eq!(Lang::lookup("th"), None);
    assert_eq!(Lang::lookup(""), None);
}

#[test]
fn lookup_truncates_subtags_from_the_right() {
    assert_eq!(Lang::lookup("de-AT"), Some(Lang::German));
    assert_eq!(Lang::lookup("de-AT-1901"), Some(Lang::German));
    assert_eq!(Lang::lookup("en-GB"), Some(Lang::English));
    assert_eq!(Lang::lookup("ja-JP"), Some(Lang::Japanese));
    assert_eq!(Lang::lookup("ko-KR"), Some(Lang::Korean));
    assert_eq!(Lang::lookup("th-TH"), None);
    // Every pt-* tag resolves to the one shipped Portuguese table (Brazilian
    // Portuguese), pt-PT included — see `Lang::Portuguese`'s doc comment.
    assert_eq!(Lang::lookup("pt-PT"), Some(Lang::Portuguese));
    assert_eq!(Lang::lookup("pt-BR"), Some(Lang::Portuguese));
}

#[test]
fn lookup_resolves_chinese_by_script() {
    for tag in [
        "zh",
        "zh-CN",
        "zh-SG",
        "zh-Hans",
        "zh-Hans-CN",
        "ZH-HANS",
        "zh-cn",
        "zh-Hans-HK",
    ] {
        assert_eq!(Lang::lookup(tag), Some(Lang::SimplifiedChinese), "{tag}");
    }
    for tag in [
        "zh-TW",
        "zh-HK",
        "zh-MO",
        "zh-Hant",
        "zh-Hant-HK",
        "ZH-HANT",
        "zh-hk",
        "zh-Hant-CN",
    ] {
        assert_eq!(Lang::lookup(tag), Some(Lang::TraditionalChinese), "{tag}");
    }
}

#[test]
fn lookup_drops_a_singleton_left_trailing_by_truncation() {
    // RFC 4647 §3.4: after removing the last subtag, a now-trailing
    // single-character subtag (an extension or private-use singleton)
    // is removed as well before the next comparison.
    assert_eq!(Lang::lookup("de-x-foo"), Some(Lang::German));
    assert_eq!(Lang::lookup("x-private"), None);
}

#[test]
fn from_preferences_takes_the_first_shipped_language() {
    let prefs = |tags: &[&str]| tags.iter().map(|t| (*t).to_string()).collect::<Vec<_>>();
    assert_eq!(Lang::from_preferences(&prefs(&["th", "de"])), Lang::German);
    assert_eq!(
        Lang::from_preferences(&prefs(&["ja-JP", "en-US"])),
        Lang::Japanese
    );
    assert_eq!(
        Lang::from_preferences(&prefs(&["ko-KR", "en-US"])),
        Lang::Korean
    );
    for traditional in ["zh-TW", "zh-HK", "zh-MO"] {
        assert_eq!(
            Lang::from_preferences(&prefs(&[traditional, "zh-CN"])),
            Lang::TraditionalChinese,
            "{traditional}"
        );
    }
    assert_eq!(
        Lang::from_preferences(&prefs(&["de-CH", "en"])),
        Lang::German
    );
    assert_eq!(Lang::from_preferences(&prefs(&["th"])), Lang::English);
    assert_eq!(Lang::from_preferences(&[]), Lang::English);
}

#[test]
fn language_setting_parses_system_and_shipped_tags_only() {
    assert_eq!(
        LanguageSetting::parse("system"),
        Some(LanguageSetting::System)
    );
    assert_eq!(
        LanguageSetting::parse("SYSTEM"),
        Some(LanguageSetting::System)
    );
    assert_eq!(
        LanguageSetting::parse("de"),
        Some(LanguageSetting::Fixed(Lang::German))
    );
    assert_eq!(
        LanguageSetting::parse("de-CH"),
        Some(LanguageSetting::Fixed(Lang::German))
    );
    assert_eq!(
        LanguageSetting::parse("ja-JP"),
        Some(LanguageSetting::Fixed(Lang::Japanese))
    );
    assert_eq!(
        LanguageSetting::parse("ko-KR"),
        Some(LanguageSetting::Fixed(Lang::Korean))
    );
    assert_eq!(LanguageSetting::parse("th"), None);
    assert_eq!(LanguageSetting::parse("Deutsch"), None);
    assert_eq!(LanguageSetting::parse("de_DE"), None);
    assert_eq!(LanguageSetting::parse(""), None);
}

#[test]
fn language_setting_wire_round_trips() {
    assert_eq!(LanguageSetting::System.wire(), SYSTEM_LANGUAGE);
    assert_eq!(LanguageSetting::Fixed(Lang::German).wire(), "de");
    for written in ["zh-CN", "ZH-HANS", "zh-hans"] {
        assert_eq!(
            LanguageSetting::parse(written).map(LanguageSetting::wire),
            Some("zh-Hans"),
            "{written}"
        );
    }
    for written in ["zh-TW", "ZH-HANT", "zh-Hant-HK"] {
        assert_eq!(
            LanguageSetting::parse(written).map(LanguageSetting::wire),
            Some("zh-Hant"),
            "{written}"
        );
    }
    for &lang in Lang::ALL {
        let setting = LanguageSetting::Fixed(lang);
        assert_eq!(LanguageSetting::parse(setting.wire()), Some(setting));
    }
    assert_eq!(LanguageSetting::default(), LanguageSetting::System);
}

#[test]
fn language_setting_resolves_system_through_the_preferences() {
    let de = vec!["de-DE".to_string()];
    assert_eq!(LanguageSetting::System.resolve(&de), Lang::German);
    assert_eq!(
        LanguageSetting::Fixed(Lang::English).resolve(&de),
        Lang::English
    );
    assert_eq!(LanguageSetting::System.resolve(&[]), Lang::English);
}

#[test]
fn french_punctuation_keeps_its_no_break_space() {
    // French sets a no-break space before : ; ! ? so the mark never starts a
    // line on its own.
    let mut failures = Vec::new();
    for (name, value) in every_field(strings(Lang::French)) {
        let chars: Vec<char> = value.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            if matches!(c, ':' | ';' | '!' | '?')
                && !matches!(
                    i.checked_sub(1).map(|j| chars[j]),
                    Some('\u{a0}' | '\u{202f}')
                )
            {
                failures.push(format!("{name}: {c:?} at {i} in {value:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn log_level_entries_are_exactly_the_stored_tokens_in_every_language() {
    for &lang in Lang::ALL {
        let s = strings(lang);
        for (token, entry) in [
            ("error", s.log_level_error),
            ("warn", s.log_level_warn),
            ("info", s.log_level_info),
            ("debug", s.log_level_debug),
            ("trace", s.log_level_trace),
        ] {
            assert_eq!(
                entry,
                token,
                "{}'s log level entry must be the token that goes into config.json",
                lang.tag()
            );
        }
    }
}

/// Regression test for the settings window's hotkey status line keeping a
/// message in the language it was shown in after a live language switch: a
/// key resolved from what a language showed must resolve back to the exact
/// same message in that language, and to the equivalent message — never the
/// original language's words — in every other one.
#[test]
fn every_hotkey_status_key_round_trips_and_translates_across_every_language() {
    for &shown_in in Lang::ALL {
        let shown = strings(shown_in);
        for key in HotkeyStatusKey::ALL {
            let message = key.text(shown);
            assert_eq!(
                HotkeyStatusKey::matching(message, shown),
                Some(key),
                "{shown_in:?}'s {key:?} text does not match itself back"
            );
            for &switch_to in Lang::ALL {
                let target = strings(switch_to);
                // The round trip above only proves the key survives a
                // switch; this proves the redraw actually uses switch_to's
                // words instead of carrying shown_in's over unchanged.
                if switch_to != shown_in && key.text(target) != message {
                    assert_ne!(
                        hotkey_status_text(Some(key), target),
                        message,
                        "{key:?} shown in {shown_in:?} kept its {shown_in:?} words after switching to {switch_to:?}"
                    );
                }
            }
        }
    }
}

/// [`HotkeyStatusKey::text`] has a match with no wildcard arm, so a variant
/// missing from [`HotkeyStatusKey::ALL`] fails to compile here — the same
/// idiom as `every_language_variant_appears_in_all` above.
#[test]
fn every_hotkey_status_key_variant_appears_in_all() {
    for key in [
        HotkeyStatusKey::Unreachable,
        HotkeyStatusKey::NoResponse,
        HotkeyStatusKey::UnknownError,
        HotkeyStatusKey::InterceptionUnavailable,
        HotkeyStatusKey::RejectNoModifier,
        HotkeyStatusKey::RejectUnnameableKey,
        HotkeyStatusKey::RejectDuplicate,
        HotkeyStatusKey::NoticeKeyTaken,
    ] {
        let listed = match key {
            HotkeyStatusKey::Unreachable => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::Unreachable)
            }
            HotkeyStatusKey::NoResponse => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::NoResponse)
            }
            HotkeyStatusKey::UnknownError => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::UnknownError)
            }
            HotkeyStatusKey::InterceptionUnavailable => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::InterceptionUnavailable)
            }
            HotkeyStatusKey::RejectNoModifier => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::RejectNoModifier)
            }
            HotkeyStatusKey::RejectUnnameableKey => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::RejectUnnameableKey)
            }
            HotkeyStatusKey::RejectDuplicate => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::RejectDuplicate)
            }
            HotkeyStatusKey::NoticeKeyTaken => {
                HotkeyStatusKey::ALL.contains(&HotkeyStatusKey::NoticeKeyTaken)
            }
        };
        assert!(listed, "{key:?} is missing from HotkeyStatusKey::ALL");
    }
}

/// A message that embeds runtime detail (the hotkey thread's own error
/// text, or the formatted restore-also-failed message) has no key, and an
/// empty line's key is `None` too — both must clear rather than guess.
#[test]
fn a_message_outside_the_fixed_table_has_no_hotkey_status_key() {
    for &lang in Lang::ALL {
        let s = strings(lang);
        assert_eq!(HotkeyStatusKey::matching("", s), None);
        assert_eq!(
            HotkeyStatusKey::matching("DDC/CI error 0x80070005", s),
            None
        );
        let formatted = s
            .hotkey_status_restore_also_failed_fmt
            .replace("{error}", "DDC/CI error 0x80070005")
            .replace("{restore_error}", "timed out");
        assert_eq!(HotkeyStatusKey::matching(&formatted, s), None);
        assert_eq!(hotkey_status_text(None, s), "");
    }
}
