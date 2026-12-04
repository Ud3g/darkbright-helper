//! The Traditional Chinese string table.
//!
//! Variant: Traditional Chinese with Taiwan's vocabulary (`zh-TW`), as Windows 11 writes it;
//! 請 in instructions.
//! Style reference: Microsoft style guide at <https://aka.ms/chinese-traditional-styleguide>.
//!
//! Glossary (English → Traditional Chinese):
//! - brightness → 亮度
//! - hotkey → 快速鍵
//! - on-screen display → 螢幕顯示
//! - monitor → 螢幕
//! - log → 記錄
//! - log file → 記錄檔
//! - log folder → 記錄資料夾
//! - settings → 設定
//! - resync → 重新同步
//! - inactivity → 閒置
//! - restore defaults → 還原預設值
//! - intercept (keys) → 攔截
//! - start with Windows → 隨 Windows 啟動
//! - config file → 設定檔
//! - hotkey thread → 快速鍵執行緒
//! - DDC → DDC
//!
//! Key names: the guide's key-name and shortcut-key tables: 向上鍵 向下鍵 向左鍵 向右鍵, 空格鍵,
//! 退格鍵 (as in `Alt+空格鍵`, `Ctrl+退格鍵`); `Page Up`, `Page Down`, `Home`, `End`, `Insert`,
//! `Delete`, `Tab`, `Enter`, `Esc` stay English as listed there. Modifiers stay `Ctrl` `Alt`
//! `Shift` `Win` (the guide writes Control).
//! Typography: the guide's software set: full-width ，。、 and half-width ( ) : ; ? ! with a
//! half-width space after them; a half-width space between Chinese and half-width alphanumerics
//! and outside ( ); none inside ( ) or around full-width marks. The guide rules out the em dash;
//! the tray rows keep it for their shared "state — action" shape. U+2026 kept from the source.
//! The degraded tooltip joins its warnings, which are whole clauses, with ， and follows the
//! product name with ": " instead of the dash English uses there.

use super::Strings;

/// The Traditional Chinese strings.
pub(crate) static TRADITIONAL_CHINESE: Strings = Strings {
    osd_ddc_error: "DDC 錯誤 - 無法調整",

    tray_tip_ddc_unavailable: "無法使用 DDC",
    tray_tip_monitor_unresponsive: "螢幕沒有回應",
    tray_tip_hotkeys_stopped: "快速鍵已停止",
    tray_tip_hotkey_change_failed: "無法變更快速鍵",
    tray_tip_file_logging_off: "無法寫入記錄檔",
    tray_tip_lead: ": ",
    tray_tip_separator: "，",

    tray_warn_ddc_unavailable: "⚠ 無法使用 DDC — 請按亮度快速鍵重試",
    tray_warn_monitor_unresponsive: "⚠ 螢幕沒有回應 — 如果持續發生，請重新啟動應用程式",
    tray_warn_hotkeys_stopped: "⚠ 快速鍵已停止運作 — 請重新啟動應用程式",
    tray_warn_hotkey_change_failed: "⚠ 無法變更快速鍵 — 請嘗試其他組合鍵",
    tray_warn_file_logging_failed: "⚠ 無法開始寫入記錄檔 — 請確認記錄資料夾可供寫入",

    tray_usage_heading: "將滑鼠指向螢幕，然後按:",
    tray_usage_brighter: "調高亮度",
    tray_usage_dimmer: "調低亮度",
    tray_menu_settings: "設定",
    tray_menu_share_feedback: "在 GitHub 上提供螢幕意見反應…",
    tray_menu_open_log_folder: "開啟記錄資料夾",
    tray_menu_quit_fmt: "結束 {name}",

    key_mod_ctrl: "Ctrl",
    key_mod_alt: "Alt",
    key_mod_shift: "Shift",
    key_mod_win: "Win",
    key_separator: "+",

    key_up: "向上鍵",
    key_down: "向下鍵",
    key_left: "向左鍵",
    key_right: "向右鍵",
    key_page_up: "Page Up",
    key_page_down: "Page Down",
    key_home: "Home",
    key_end: "End",
    key_insert: "Insert",
    key_delete: "Delete",
    key_space: "空格鍵",
    key_tab: "Tab",
    key_enter: "Enter",
    key_escape: "Esc",
    key_backspace: "退格鍵",

    header_general: "一般",
    label_language: "語言",
    language_system_default: "系統預設值",
    autostart: "隨 Windows 啟動",
    label_step: "每次按鍵的亮度調整幅度",
    unit_percent_step: "%",
    header_hotkeys: "快速鍵",
    label_hotkey_up: "調高亮度",
    label_hotkey_down: "調低亮度",
    intercept: "嘗試攔截專用亮度鍵",
    hint_intercept: "(不一定適用於所有鍵盤，部分防毒軟體會將低階攔截程序視為可疑)",
    header_osd: "螢幕顯示",
    label_timeout: "顯示持續時間",
    unit_milliseconds: "毫秒",
    label_opacity: "不透明度",
    unit_percent_opacity: "%",
    header_advanced: "進階",
    resync_check: "定期重新同步亮度，每隔",
    unit_seconds_resync: "秒",
    inactivity_check: "閒置後重新同步亮度，閒置達",
    unit_seconds_inactivity: "秒",
    log_check: "寫入記錄檔",
    label_log_level: "層級:",
    log_level_error: "error",
    log_level_warn: "warn",
    log_level_info: "info",
    log_level_debug: "debug",
    log_level_trace: "trace",
    hint_logging: "(記錄設定的變更會在應用程式重新啟動後生效，debug 和 trace 層級會記錄螢幕序號和路徑)",
    footer_links: "<a>開啟設定檔</a> \u{b7} <a>開啟記錄資料夾</a>",
    button_restore_defaults: "還原預設值",
    button_close: "關閉",
    window_title: "darkbright-helper 設定",

    capture_prompt: "請按下組合鍵… (按 Esc 取消)",
    capture_reject_no_modifier: "請加上 Ctrl, Alt 或 Win (只有 Shift 不夠)",
    capture_reject_unnameable_key: "無法將此按鍵設為快速鍵",
    capture_reject_duplicate: "已指派給另一個亮度快速鍵",

    hotkey_status_unreachable: "無法與快速鍵執行緒通訊",
    hotkey_status_no_response: "快速鍵執行緒沒有回應",
    hotkey_status_unknown_error: "未知的錯誤",
    hotkey_status_restore_also_failed_fmt: "{error}; 也無法還原先前的快速鍵: {restore_error}",
    hotkey_notice_interception_unavailable: "無法使用按鍵攔截，快速鍵仍可正常運作",

    msgbox_already_running: "darkbright-helper 已在執行中。",
    msgbox_title_startup_error: "啟動錯誤",
    msgbox_title_hotkey_error: "快速鍵錯誤",
    msgbox_title_autostart: "隨 Windows 啟動",
    msgbox_title_restore_defaults: "還原預設值",
    msgbox_startup_failed_lead: "darkbright-helper 無法啟動:",
    msgbox_thread_spawn_advice: "系統無法啟動執行緒，這通常表示系統資源不足。請關閉部分應用程式或重新啟動電腦，然後再試一次。",
    msgbox_hotkey_failed_lead: "無法註冊快速鍵:",
    msgbox_hotkey_advice_fmt: "可能的解決方法:\n• 關閉可能正在使用這些快速鍵的其他應用程式\n• 在下列位置變更快速鍵設定:\n  {path}\n• 變更後請重新啟動應用程式",
    msgbox_autostart_failed_fmt: "無法更新 Windows 啟動項目:\n{error}",
    msgbox_restore_defaults_question: "是否要將所有設定還原為預設值? 快速鍵會立即套用。",
    msgbox_config_file_fallback: "設定檔",
};
