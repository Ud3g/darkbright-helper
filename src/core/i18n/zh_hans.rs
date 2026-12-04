//! The Simplified Chinese string table.
//!
//! Variant: Simplified Chinese (`zh-CN`) as mainland Windows 11 writes it; 请 in instructions.
//! Style reference: Microsoft style guide at <https://aka.ms/chinese-simplified-styleguide>.
//!
//! Glossary (English → Simplified Chinese):
//! - brightness → 亮度
//! - hotkey → 热键
//! - on-screen display → 屏幕显示
//! - monitor → 显示器
//! - log → 日志
//! - log file → 日志文件
//! - log folder → 日志文件夹
//! - settings → 设置
//! - resync → 重新同步
//! - inactivity → 无操作
//! - restore defaults → 还原默认值
//! - intercept (keys) → 拦截
//! - start with Windows → 随 Windows 启动
//! - config file → 配置文件
//! - hotkey thread → 热键线程
//! - DDC → DDC
//!
//! Key names: the guide's "Key names" table: English names (`Home`, `End`, `Page Up`,
//! `Delete`, `Esc`, `Backspace`) with no 键 added; arrows as 向上键 … 向右键, and 空格键 as
//! the table and its `Alt+空格键` shortcut write them. `Ctrl` stays, not the table's `Control`.
//! Typography: the guide's software set: full-width ，。、；, half-width : ? ( ) - and U+2026;
//! a space after : and ? when text follows; a half-width space between Chinese and Latin
//! letters, digits or placeholders, none between ( ) and Chinese. The em dash, which the
//! guide discourages, is kept only in the tray warnings' "state — action" shape. The degraded
//! tooltip joins its warnings, which are whole clauses, with ， and follows the product name
//! with ": " instead of the dash English uses there.

use super::Strings;

/// The Simplified Chinese strings.
pub(crate) static SIMPLIFIED_CHINESE: Strings = Strings {
    osd_ddc_error: "DDC 错误 - 调整失败",

    tray_tip_ddc_unavailable: "DDC 不可用",
    tray_tip_monitor_unresponsive: "显示器未响应",
    tray_tip_hotkeys_stopped: "热键已停止",
    tray_tip_hotkey_change_failed: "热键更改失败",
    tray_tip_file_logging_off: "无法写入日志文件",
    tray_tip_lead: ": ",
    tray_tip_separator: "，",

    tray_warn_ddc_unavailable: "⚠ DDC 不可用 — 请按亮度热键重试",
    tray_warn_monitor_unresponsive: "⚠ 显示器未响应 — 如果问题仍然存在，请重启应用",
    tray_warn_hotkeys_stopped: "⚠ 热键已停止工作 — 请重启应用",
    tray_warn_hotkey_change_failed: "⚠ 热键更改失败 — 请尝试其他组合键",
    tray_warn_file_logging_failed: "⚠ 无法开始写入日志文件 — 请检查日志文件夹是否可写入",

    tray_usage_heading: "将鼠标指向显示器，然后:",
    tray_usage_brighter: "提高亮度",
    tray_usage_dimmer: "降低亮度",
    tray_menu_settings: "设置",
    tray_menu_share_feedback: "在 GitHub 上分享显示器反馈…",
    tray_menu_open_log_folder: "打开日志文件夹",
    tray_menu_quit_fmt: "退出 {name}",

    key_mod_ctrl: "Ctrl",
    key_mod_alt: "Alt",
    key_mod_shift: "Shift",
    key_mod_win: "Win",
    key_separator: "+",

    key_up: "向上键",
    key_down: "向下键",
    key_left: "向左键",
    key_right: "向右键",
    key_page_up: "Page Up",
    key_page_down: "Page Down",
    key_home: "Home",
    key_end: "End",
    key_insert: "Insert",
    key_delete: "Delete",
    key_space: "空格键",
    key_tab: "Tab",
    key_enter: "Enter",
    key_escape: "Esc",
    key_backspace: "Backspace",

    header_general: "常规",
    label_language: "语言",
    language_system_default: "系统默认",
    autostart: "随 Windows 启动",
    label_step: "每次按键的亮度调整幅度",
    unit_percent_step: "%",
    header_hotkeys: "热键",
    label_hotkey_up: "提高亮度",
    label_hotkey_down: "降低亮度",
    intercept: "尝试拦截专用亮度键",
    hint_intercept: "(并非所有键盘都支持；部分防病毒软件会将低级挂钩标记为可疑)",
    header_osd: "屏幕显示",
    label_timeout: "显示时长",
    unit_milliseconds: "毫秒",
    label_opacity: "不透明度",
    unit_percent_opacity: "%",
    header_advanced: "高级",
    resync_check: "定期重新同步亮度，间隔:",
    unit_seconds_resync: "秒",
    inactivity_check: "无操作超过以下时间后重新同步:",
    unit_seconds_inactivity: "秒",
    log_check: "写入日志文件",
    label_log_level: "级别:",
    log_level_error: "error",
    log_level_warn: "warn",
    log_level_info: "info",
    log_level_debug: "debug",
    log_level_trace: "trace",
    hint_logging: "(日志设置的更改在重启应用后生效；debug 和 trace 级别会记录显示器序列号和路径)",
    footer_links: "<a>打开配置文件</a> \u{b7} <a>打开日志文件夹</a>",
    button_restore_defaults: "还原默认值",
    button_close: "关闭",
    window_title: "darkbright-helper 设置",

    capture_prompt: "按下组合键… (按 Esc 取消)",
    capture_reject_no_modifier: "请添加 Ctrl、Alt 或 Win (仅 Shift 不够)",
    capture_reject_unnameable_key: "此键不能用作热键",
    capture_reject_duplicate: "已分配给另一个亮度热键",

    hotkey_status_unreachable: "无法连接到热键线程",
    hotkey_status_no_response: "热键线程未响应",
    hotkey_status_unknown_error: "未知错误",
    hotkey_status_restore_also_failed_fmt: "{error}；还原原有热键也失败: {restore_error}",
    hotkey_notice_interception_unavailable: "按键拦截不可用；热键仍可正常使用",

    msgbox_already_running: "darkbright-helper 已在运行。",
    msgbox_title_startup_error: "启动错误",
    msgbox_title_hotkey_error: "热键错误",
    msgbox_title_autostart: "随 Windows 启动",
    msgbox_title_restore_defaults: "还原默认值",
    msgbox_startup_failed_lead: "darkbright-helper 无法启动:",
    msgbox_thread_spawn_advice: "系统未能启动线程，这通常表示系统资源不足。请关闭一些应用程序或重启计算机，然后重试。",
    msgbox_hotkey_failed_lead: "无法注册热键:",
    msgbox_hotkey_advice_fmt: "可能的解决方法:\n• 关闭可能正在使用这些热键的其他应用程序\n• 在以下文件中更改热键配置:\n  {path}\n• 更改后重启应用程序",
    msgbox_autostart_failed_fmt: "无法更新 Windows 启动项:\n{error}",
    msgbox_restore_defaults_question: "是否将所有设置还原为默认值? 热键会立即生效。",
    msgbox_config_file_fallback: "配置文件",
};
