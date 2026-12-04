//! The Korean string table.
//!
//! Variant: Standard Korean (`ko-KR`) as Korean Windows 11 writes it; 세요/니다 in messages.
//! Style reference: Microsoft style guide at <https://aka.ms/korean-styleguide>.
//!
//! Glossary (English → Korean):
//! - brightness → 밝기
//! - hotkey → 바로 가기 키
//! - on-screen display → 화면 표시
//! - monitor → 모니터
//! - log → 로그
//! - log file → 로그 파일
//! - log folder → 로그 폴더
//! - settings → 설정
//! - resync → 다시 동기화
//! - inactivity → 비활성
//! - restore defaults → 기본값 복원
//! - intercept (keys) → 가로채기
//! - start with Windows → Windows 시작 시 실행
//! - config file → 구성 파일
//! - hotkey thread → 바로 가기 키 스레드
//! - DDC → DDC
//!
//! Key names: the guide's "Keys", "Arrow keys" and "Shortcut keys" sections: English names
//! (`Home`, `End`, `Enter`, `Esc`, `Tab`) with no "키" inside a combination; the arrows as
//! 위쪽/아래쪽/왼쪽/오른쪽 화살표 (its `Alt+아래쪽 화살표`); 스페이스바 and 백스페이스 as its
//! shortcut table writes them. `Page Up`, `Page Down`, `Insert` and `Delete`, which the guide
//! does not list, keep the English names as Korean Microsoft support pages and key caps show them.
//! Typography: 세요 (not 십시오) for instructions and ~니다 for messages, both ending in a period
//! even where English has none or a colon, except the action half of a tray warning row, which
//! is a menu item and takes none; noun or ~기 forms without a period in labels, commands,
//! headers and status fragments (~음/~됨/실패); half-width punctuation; a parenthesis attaches
//! to the preceding Korean word without a space; spaces between words per standard
//! 띄어쓰기 and around half-width alphanumerics as in Microsoft UI (`Windows 시작 시 실행`);
//! no particle after a placeholder; U+2026 ellipsis kept from the source. The degraded tooltip
//! keeps English's " – " and ", ": Korean writes a comma and space between list items.

use super::Strings;

/// The Korean strings.
pub(crate) static KOREAN: Strings = Strings {
    osd_ddc_error: "DDC 오류 - 조정 실패",

    tray_tip_ddc_unavailable: "DDC를 사용할 수 없음",
    tray_tip_monitor_unresponsive: "모니터 응답 없음",
    tray_tip_hotkeys_stopped: "바로 가기 키 중지됨",
    tray_tip_hotkey_change_failed: "바로 가기 키 변경 실패",
    tray_tip_file_logging_off: "로그 파일 기록 꺼짐",
    tray_tip_lead: " – ",
    tray_tip_separator: ", ",

    tray_warn_ddc_unavailable: "⚠ DDC를 사용할 수 없음 — 밝기 바로 가기 키를 눌러 다시 시도하세요",
    tray_warn_monitor_unresponsive: "⚠ 모니터 응답 없음 — 문제가 계속되면 앱을 다시 시작하세요",
    tray_warn_hotkeys_stopped: "⚠ 바로 가기 키 작동이 중지됨 — 앱을 다시 시작하세요",
    tray_warn_hotkey_change_failed: "⚠ 바로 가기 키 변경 실패 — 다른 키 조합을 사용해 보세요",
    tray_warn_file_logging_failed: "⚠ 로그 파일 기록을 시작하지 못함 — 로그 폴더에 쓸 수 있는지 확인하세요",

    tray_usage_heading: "마우스로 모니터를 가리킨 다음:",
    tray_usage_brighter: "밝기 높이기",
    tray_usage_dimmer: "밝기 낮추기",
    tray_menu_settings: "설정",
    tray_menu_share_feedback: "GitHub에서 모니터 피드백 공유…",
    tray_menu_open_log_folder: "로그 폴더 열기",
    tray_menu_quit_fmt: "{name} 끝내기",

    key_mod_ctrl: "Ctrl",
    key_mod_alt: "Alt",
    key_mod_shift: "Shift",
    key_mod_win: "Win",
    key_separator: "+",

    key_up: "위쪽 화살표",
    key_down: "아래쪽 화살표",
    key_left: "왼쪽 화살표",
    key_right: "오른쪽 화살표",
    key_page_up: "Page Up",
    key_page_down: "Page Down",
    key_home: "Home",
    key_end: "End",
    key_insert: "Insert",
    key_delete: "Delete",
    key_space: "스페이스바",
    key_tab: "Tab",
    key_enter: "Enter",
    key_escape: "Esc",
    key_backspace: "백스페이스",

    header_general: "일반",
    label_language: "언어",
    language_system_default: "시스템 기본값",
    autostart: "Windows 시작 시 실행",
    label_step: "키 입력당 밝기 변화량",
    unit_percent_step: "%",
    header_hotkeys: "바로 가기 키",
    label_hotkey_up: "밝기 높이기",
    label_hotkey_down: "밝기 낮추기",
    intercept: "전용 밝기 키 가로채기 시도",
    hint_intercept: "(키보드에 따라 작동하지 않을 수 있습니다. 일부 바이러스 백신 소프트웨어는 하위 수준 후크에 대해 경고합니다.)",
    header_osd: "화면 표시",
    label_timeout: "표시 시간",
    unit_milliseconds: "ms",
    label_opacity: "불투명도",
    unit_percent_opacity: "%",
    header_advanced: "고급",
    resync_check: "밝기 다시 동기화 간격:",
    unit_seconds_resync: "초",
    inactivity_check: "다음 비활성 시간 후 다시 동기화:",
    unit_seconds_inactivity: "초",
    log_check: "로그 파일에 기록",
    label_log_level: "수준:",
    log_level_error: "error",
    log_level_warn: "warn",
    log_level_info: "info",
    log_level_debug: "debug",
    log_level_trace: "trace",
    hint_logging: "(로그 설정 변경 내용은 앱을 다시 시작한 후에 적용됩니다. debug 및 trace 수준에서는 모니터 일련 번호와 경로가 기록됩니다.)",
    footer_links: "<a>구성 파일 열기</a> \u{b7} <a>로그 폴더 열기</a>",
    button_restore_defaults: "기본값 복원",
    button_close: "닫기",
    window_title: "darkbright-helper 설정",

    capture_prompt: "키 조합을 누르세요… (Esc: 취소)",
    capture_reject_no_modifier: "Ctrl, Alt 또는 Win을 추가하세요(Shift만으로는 불가).",
    capture_reject_unnameable_key: "이 키는 바로 가기 키로 사용할 수 없습니다.",
    capture_reject_duplicate: "다른 밝기 바로 가기 키에 이미 할당되어 있습니다.",

    hotkey_status_unreachable: "바로 가기 키 스레드에 연결할 수 없습니다.",
    hotkey_status_no_response: "바로 가기 키 스레드가 응답하지 않았습니다.",
    hotkey_status_unknown_error: "알 수 없는 오류",
    hotkey_status_restore_also_failed_fmt: "{error} (이전 설정 복원도 실패: {restore_error})",
    hotkey_notice_interception_unavailable: "가로채기를 사용할 수 없지만 바로 가기 키는 작동합니다.",

    msgbox_already_running: "darkbright-helper가 이미 실행 중입니다.",
    msgbox_title_startup_error: "시작 오류",
    msgbox_title_hotkey_error: "바로 가기 키 오류",
    msgbox_title_autostart: "시작 프로그램",
    msgbox_title_restore_defaults: "기본값 복원",
    msgbox_startup_failed_lead: "darkbright-helper를 시작할 수 없습니다.",
    msgbox_thread_spawn_advice: "시스템에서 스레드를 시작하지 못했습니다. 대개 리소스가 부족하다는 뜻입니다. 일부 앱을 닫거나 컴퓨터를 다시 시작한 후 다시 시도하세요.",
    msgbox_hotkey_failed_lead: "바로 가기 키를 등록하지 못했습니다.",
    msgbox_hotkey_advice_fmt: "가능한 해결 방법:\n• 이 바로 가기 키를 사용 중일 수 있는 다른 앱을 닫으세요.\n• 다음 파일에서 바로 가기 키 구성을 변경하세요.\n  {path}\n• 변경한 후 앱을 다시 시작하세요.",
    msgbox_autostart_failed_fmt: "Windows 시작 프로그램 항목을 업데이트할 수 없습니다.\n{error}",
    msgbox_restore_defaults_question: "모든 설정을 기본값으로 복원하시겠습니까? 바로 가기 키는 즉시 적용됩니다.",
    msgbox_config_file_fallback: "구성 파일",
};
