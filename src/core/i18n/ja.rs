//! The Japanese string table.
//!
//! Variant: Standard Japanese (`ja-JP`) as Japanese Windows 11 writes it; です/ます in messages.
//! Style reference: Microsoft style guide at <https://aka.ms/japanese-styleguide>.
//!
//! Glossary (English → Japanese):
//! - brightness → 明るさ
//! - hotkey → ホット キー
//! - on-screen display → オンスクリーン表示
//! - monitor → モニター
//! - log → ログ
//! - log file → ログ ファイル
//! - log folder → ログ フォルダー
//! - settings → 設定
//! - resync → 再同期
//! - inactivity → 無操作
//! - restore defaults → 既定値に戻す
//! - intercept (keys) → インターセプト
//! - start with Windows → Windows の起動時に実行する
//! - config file → 構成ファイル
//! - hotkey thread → ホット キー スレッド
//! - DDC → DDC
//!
//! Key names: the guide's "Keys" and "Arrow keys" sections: English names, each word
//! capitalized, no inner space (`PageUp`, `BackSpace`), "キー" dropped as in shortcut labels;
//! Esc and Space as its shortcut-key table writes them; the arrow keys as its arrows (↑ ↓ ← →).
//! Typography: full-width 、 and 。; half-width ( ) : ? as the guide prescribes; a half-width
//! space between Japanese text and half-width alphanumerics and inside katakana compounds of
//! spaced English terms (ログ ファイル); long vowel for -er/-or/-ar and for words under four
//! characters (モニター, フォルダー, キー, but エントリ); U+2026 ellipsis kept from the source.
//! Polite です/ます in messages and hints; dictionary or noun forms in labels and commands.
//! The degraded tooltip joins its warnings with 、 and follows the product name with a
//! half-width colon and space, not the dash and Latin comma English uses there.

use super::Strings;

/// The Japanese strings.
pub(crate) static JAPANESE: Strings = Strings {
    osd_ddc_error: "DDC エラー - 調整できません",

    tray_tip_ddc_unavailable: "DDC を使用できません",
    tray_tip_monitor_unresponsive: "モニターが応答しません",
    tray_tip_hotkeys_stopped: "ホット キーが停止しました",
    tray_tip_hotkey_change_failed: "ホット キーを変更できませんでした",
    tray_tip_file_logging_off: "ログ ファイルに記録できません",
    tray_tip_lead: ": ",
    tray_tip_separator: "、",

    tray_warn_ddc_unavailable: "⚠ DDC を使用できません — 明るさのホット キーを押して再試行してください",
    tray_warn_monitor_unresponsive: "⚠ モニターが応答しません — この状態が続く場合はアプリを再起動してください",
    tray_warn_hotkeys_stopped: "⚠ ホット キーが機能しなくなりました — アプリを再起動してください",
    tray_warn_hotkey_change_failed: "⚠ ホット キーを変更できませんでした — 別の組み合わせを試してください",
    tray_warn_file_logging_failed: "⚠ ログ ファイルへの記録を開始できませんでした — ログ フォルダーに書き込めるか確認してください",

    tray_usage_heading: "モニターにマウスを合わせてから:",
    tray_usage_brighter: "明るさを上げる",
    tray_usage_dimmer: "明るさを下げる",
    tray_menu_settings: "設定",
    tray_menu_share_feedback: "GitHub でモニターのフィードバックを共有…",
    tray_menu_open_log_folder: "ログ フォルダーを開く",
    tray_menu_quit_fmt: "{name} を終了",

    key_mod_ctrl: "Ctrl",
    key_mod_alt: "Alt",
    key_mod_shift: "Shift",
    key_mod_win: "Win",
    key_separator: "+",

    key_up: "↑",
    key_down: "↓",
    key_left: "←",
    key_right: "→",
    key_page_up: "PageUp",
    key_page_down: "PageDown",
    key_home: "Home",
    key_end: "End",
    key_insert: "Insert",
    key_delete: "Delete",
    key_space: "Space",
    key_tab: "Tab",
    key_enter: "Enter",
    key_escape: "Esc",
    key_backspace: "BackSpace",

    header_general: "全般",
    label_language: "言語",
    language_system_default: "システムの既定",
    autostart: "Windows の起動時に実行する",
    label_step: "キー操作ごとの明るさの変化量",
    unit_percent_step: "%",
    header_hotkeys: "ホット キー",
    label_hotkey_up: "明るさを上げる",
    label_hotkey_down: "明るさを下げる",
    intercept: "専用の明るさキーのインターセプトを試す",
    hint_intercept: "(キーボードによっては動作しない場合があります。低レベル フックを警告するウイルス対策ソフトウェアもあります)",
    header_osd: "オンスクリーン表示",
    label_timeout: "表示時間",
    unit_milliseconds: "ミリ秒",
    label_opacity: "不透明度",
    unit_percent_opacity: "%",
    header_advanced: "詳細設定",
    resync_check: "次の間隔で明るさを再同期する:",
    unit_seconds_resync: "秒",
    inactivity_check: "無操作が次の時間続いたら再同期する:",
    unit_seconds_inactivity: "秒",
    log_check: "ログ ファイルに記録する",
    label_log_level: "レベル:",
    log_level_error: "error",
    log_level_warn: "warn",
    log_level_info: "info",
    log_level_debug: "debug",
    log_level_trace: "trace",
    hint_logging: "(ログ設定の変更はアプリの再起動後に有効になります。debug と trace では、モニターのシリアル番号とパスが記録されます)",
    footer_links: "<a>構成ファイルを開く</a> \u{b7} <a>ログ フォルダーを開く</a>",
    button_restore_defaults: "既定値に戻す",
    button_close: "閉じる",
    window_title: "darkbright-helper の設定",

    capture_prompt: "キーの組み合わせを押す… (Esc: キャンセル)",
    capture_reject_no_modifier: "Ctrl、Alt、Win のいずれかが必要です (Shift のみは不可)",
    capture_reject_unnameable_key: "このキーはホット キーに使用できません",
    capture_reject_duplicate: "もう一方の明るさのホット キーで使用中です",

    hotkey_status_unreachable: "ホット キー スレッドと通信できませんでした",
    hotkey_status_no_response: "ホット キー スレッドが応答しませんでした",
    hotkey_status_unknown_error: "不明なエラー",
    hotkey_status_restore_also_failed_fmt: "{error} (元に戻すこともできませんでした: {restore_error})",
    hotkey_notice_interception_unavailable: "インターセプトは使用できません (ホット キーは有効です)",

    msgbox_already_running: "darkbright-helper は既に実行されています。",
    msgbox_title_startup_error: "起動エラー",
    msgbox_title_hotkey_error: "ホット キー エラー",
    msgbox_title_autostart: "スタートアップ",
    msgbox_title_restore_defaults: "既定値に戻す",
    msgbox_startup_failed_lead: "darkbright-helper を起動できませんでした:",
    msgbox_thread_spawn_advice: "システムがスレッドを開始できませんでした。多くの場合、リソースの不足が原因です。いくつかのアプリを閉じるか、コンピューターを再起動してから、もう一度お試しください。",
    msgbox_hotkey_failed_lead: "ホット キーを登録できませんでした:",
    msgbox_hotkey_advice_fmt: "考えられる解決方法:\n• これらのホット キーを使用している可能性のある他のアプリを閉じてください\n• 次の場所でホット キーの構成を変更してください:\n  {path}\n• 変更後にアプリを再起動してください",
    msgbox_autostart_failed_fmt: "Windows のスタートアップ エントリを更新できませんでした:\n{error}",
    msgbox_restore_defaults_question: "すべての設定を既定値に戻しますか? ホット キーはすぐに適用されます。",
    msgbox_config_file_fallback: "構成ファイル",
};
