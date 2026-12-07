//! Configuration types and loading for the brightness control tool.
//!
//! Configuration is stored as JSON in `%APPDATA%\BrightnessControl\config.json`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

use crate::core::i18n::{LanguageSetting, SYSTEM_LANGUAGE};
use crate::error::{BrightnessError, Result};

// ─────────────────────────────────────────────────────────────────────────────
// Constants
// ─────────────────────────────────────────────────────────────────────────────

/// Current configuration file version.
pub(crate) const CONFIG_VERSION: u32 = 1;

/// Default hotkey for brightness up.
pub const DEFAULT_HOTKEY_UP: &str = "Ctrl+Shift+Up";
/// Default hotkey for brightness down.
pub const DEFAULT_HOTKEY_DOWN: &str = "Ctrl+Shift+Down";
/// Default OSD timeout in milliseconds.
pub(crate) const DEFAULT_OSD_TIMEOUT_MS: u32 = 1000;
/// Default OSD opacity (0.0-1.0).
pub(crate) const DEFAULT_OSD_OPACITY: f32 = 1.0;
/// Default brightness step percentage.
pub(crate) const DEFAULT_STEP_PERCENT: u8 = 5;
/// Default periodic refresh interval in seconds (0 = disabled).
pub(crate) const DEFAULT_REFRESH_PERIODIC_SECONDS: u32 = 60;
/// Default inactivity threshold in seconds before refresh (0 = disabled).
pub(crate) const DEFAULT_REFRESH_INACTIVITY_SECONDS: u32 = 30;
/// Default level filter for the rolling log file.
pub(crate) const DEFAULT_FILE_LOG_LEVEL: &str = "info";
/// Default UI language choice: follow the OS display language.
pub(crate) const DEFAULT_LANGUAGE: &str = SYSTEM_LANGUAGE;

const OSD_TIMEOUT_MIN: u32 = 100;
const OSD_TIMEOUT_MAX: u32 = 10000;
const OSD_OPACITY_MIN: f32 = 0.1;
const OSD_OPACITY_MAX: f32 = 1.0;
const STEP_PERCENT_MIN: u8 = 1;
const STEP_PERCENT_MAX: u8 = 50;
const REFRESH_PERIODIC_MAX: u32 = 3600;
const REFRESH_INACTIVITY_MAX: u32 = 600;

// ─────────────────────────────────────────────────────────────────────────────
// Settings Dialog Support
// ─────────────────────────────────────────────────────────────────────────────

/// Tracks which of the eleven user-facing settings a settings-dialog session
/// has changed.
///
/// Used to gate saves (nothing to write when [`SettingsDirty::any`] is
/// `false`) and to merge a session's edits onto a `config.json` that may have
/// been hand-edited while the dialog was open, via [`Config::overlay_dirty`]:
/// only the flagged fields overwrite the on-disk value, everything else is
/// left as found on disk.
// Each flag maps 1:1 to one of the eleven independently toggleable settings
// fields below; a state machine or paired enums would not fit a set of
// independent booleans that are OR'd and copied field-by-field.
#[expect(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SettingsDirty {
    /// `brightness.step_percent` was changed.
    pub step_percent: bool,
    /// `osd.timeout_ms` was changed.
    pub osd_timeout_ms: bool,
    /// `osd.opacity` was changed.
    pub osd_opacity: bool,
    /// `refresh.periodic_seconds` was changed.
    pub refresh_periodic: bool,
    /// `refresh.inactivity_seconds` was changed.
    pub refresh_inactivity: bool,
    /// `hotkeys.brightness_up` was changed.
    pub hotkey_up: bool,
    /// `hotkeys.brightness_down` was changed.
    pub hotkey_down: bool,
    /// `hotkeys.intercept_brightness_keys` was changed.
    pub intercept: bool,
    /// `logging.file_enabled` was changed.
    pub log_enabled: bool,
    /// `logging.file_level` was changed.
    pub log_level: bool,
    /// `language` was changed.
    pub language: bool,
}

impl SettingsDirty {
    /// Returns `true` if any tracked field was changed.
    #[must_use]
    pub fn any(&self) -> bool {
        self.step_percent
            || self.osd_timeout_ms
            || self.osd_opacity
            || self.refresh_periodic
            || self.refresh_inactivity
            || self.hotkey_up
            || self.hotkey_down
            || self.intercept
            || self.log_enabled
            || self.log_level
            || self.language
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Configuration Structures
// ─────────────────────────────────────────────────────────────────────────────

/// The members of a config object that this version has no field for,
/// flattened into every config struct so each write puts them back: see
/// "Unknown keys" in the configuration section of `docs/architecture.md`.
type UnknownKeys = serde_json::Map<String, serde_json::Value>;

/// Root configuration structure.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Configuration file version. There is no migration logic yet: a
    /// mismatch is logged as a warning, the fields are interpreted as the
    /// current schema, and the value is reset to [`CONFIG_VERSION`].
    #[serde(default = "default_version")]
    pub(crate) version: u32,
    /// UI language: `"system"` to follow the Windows display language, or a
    /// BCP-47 tag of a shipped language (`"en"`, `"de"`). A regional tag
    /// such as `"de-AT"` resolves to its language. Anything else is reported
    /// and replaced by `"system"`.
    #[serde(default = "default_language")]
    pub language: String,
    /// Hotkey bindings.
    #[serde(default)]
    pub hotkeys: HotkeyConfig,
    /// Per-monitor settings (reserved for future use).
    #[serde(default)]
    pub(crate) monitors: HashMap<String, MonitorConfig>,
    /// OSD appearance settings.
    #[serde(default)]
    pub osd: OsdConfig,
    /// Brightness adjustment settings.
    #[serde(default)]
    pub brightness: BrightnessConfig,
    /// Refresh/resync settings.
    #[serde(default)]
    pub(crate) refresh: RefreshConfig,
    /// File-logging settings.
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(flatten)]
    unknown: UnknownKeys,
}

/// Hotkey configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyConfig {
    /// Hotkey string for brightness up (e.g., "Ctrl+Shift+Up").
    #[serde(default = "default_hotkey_up")]
    pub brightness_up: String,
    /// Hotkey string for brightness down (e.g., "Ctrl+Shift+Down").
    #[serde(default = "default_hotkey_down")]
    pub brightness_down: String,
    /// Enable low-level keyboard hook to intercept dedicated brightness keys.
    ///
    /// When enabled, the application installs a `WH_KEYBOARD_LL` hook to capture
    /// `VK_BRIGHTNESS_UP` and `VK_BRIGHTNESS_DOWN` keys before the Windows Shell
    /// handles them, suppressing the native brightness OSD.
    ///
    /// **Note:** Some antivirus software may flag low-level keyboard hooks as
    /// suspicious behavior. Disabled by default to avoid false positives.
    #[serde(default)]
    pub intercept_brightness_keys: bool,
    #[serde(flatten)]
    unknown: UnknownKeys,
}

/// Per-monitor configuration (reserved for future use).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MonitorConfig {
    /// Minimum brightness limit for this monitor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) min_brightness: Option<u8>,
    /// Maximum brightness limit for this monitor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) max_brightness: Option<u8>,
    /// Disable DDC for this monitor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ddc_disabled: Option<bool>,
    #[serde(flatten)]
    unknown: UnknownKeys,
}

/// OSD appearance configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsdConfig {
    /// How long the OSD stays visible after the last keypress (ms).
    #[serde(default = "default_osd_timeout")]
    pub timeout_ms: u32,
    /// OSD window opacity (0.1-1.0).
    #[serde(default = "default_osd_opacity")]
    pub opacity: f32,
    #[serde(flatten)]
    unknown: UnknownKeys,
}

/// Brightness adjustment configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrightnessConfig {
    /// Brightness change per keypress (1-50%).
    #[serde(default = "default_step_percent")]
    pub step_percent: u8,
    #[serde(flatten)]
    unknown: UnknownKeys,
}

/// File-logging configuration.
///
/// Release builds hide the console, so `env_logger`'s stderr output is
/// unreachable there; an opt-in rolling log file in the config directory is
/// the diagnostic artifact users can actually retrieve and attach to reports.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Write log output to a rolling file in the config directory.
    #[serde(default)]
    pub file_enabled: bool,
    /// Level filter for the file: "error", "warn", "info", "debug" or "trace"
    /// (case-insensitive). Note: at "debug" and below, monitor serial numbers
    /// and absolute paths are included — acceptable for a deliberately created
    /// diagnostic artifact, not a default.
    #[serde(default = "default_file_log_level")]
    pub file_level: String,
    #[serde(flatten)]
    unknown: UnknownKeys,
}

/// Refresh/resync configuration.
///
/// Controls how the application stays in sync with external brightness changes
/// (e.g., physical monitor buttons, other apps).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RefreshConfig {
    /// Interval in seconds for periodic background refresh (0 = disabled).
    /// Range: 0-3600 (1 hour max).
    #[serde(default = "default_refresh_periodic")]
    pub(crate) periodic_seconds: u32,
    /// Inactivity threshold in seconds before triggering a refresh on next adjustment.
    /// When the user adjusts brightness after being inactive for this duration,
    /// a refresh is triggered first. (0 = disabled). Range: 0-600 (10 min max).
    #[serde(default = "default_refresh_inactivity")]
    pub(crate) inactivity_seconds: u32,
    #[serde(flatten)]
    unknown: UnknownKeys,
}

// ─────────────────────────────────────────────────────────────────────────────
// Default Value Functions (for serde)
// ─────────────────────────────────────────────────────────────────────────────

fn default_version() -> u32 {
    CONFIG_VERSION
}
fn default_hotkey_up() -> String {
    DEFAULT_HOTKEY_UP.to_string()
}
fn default_hotkey_down() -> String {
    DEFAULT_HOTKEY_DOWN.to_string()
}
fn default_osd_timeout() -> u32 {
    DEFAULT_OSD_TIMEOUT_MS
}
fn default_osd_opacity() -> f32 {
    DEFAULT_OSD_OPACITY
}
fn default_step_percent() -> u8 {
    DEFAULT_STEP_PERCENT
}
fn default_refresh_periodic() -> u32 {
    DEFAULT_REFRESH_PERIODIC_SECONDS
}
fn default_refresh_inactivity() -> u32 {
    DEFAULT_REFRESH_INACTIVITY_SECONDS
}
fn default_file_log_level() -> String {
    DEFAULT_FILE_LOG_LEVEL.to_string()
}
fn default_language() -> String {
    DEFAULT_LANGUAGE.to_string()
}

// ─────────────────────────────────────────────────────────────────────────────
// Trait Implementations
// ─────────────────────────────────────────────────────────────────────────────

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            language: default_language(),
            hotkeys: HotkeyConfig::default(),
            monitors: HashMap::new(),
            osd: OsdConfig::default(),
            brightness: BrightnessConfig::default(),
            refresh: RefreshConfig::default(),
            logging: LoggingConfig::default(),
            unknown: UnknownKeys::new(),
        }
    }
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            brightness_up: default_hotkey_up(),
            brightness_down: default_hotkey_down(),
            intercept_brightness_keys: false,
            unknown: UnknownKeys::new(),
        }
    }
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self {
            timeout_ms: default_osd_timeout(),
            opacity: default_osd_opacity(),
            unknown: UnknownKeys::new(),
        }
    }
}

impl Default for BrightnessConfig {
    fn default() -> Self {
        Self {
            step_percent: default_step_percent(),
            unknown: UnknownKeys::new(),
        }
    }
}

impl Default for RefreshConfig {
    fn default() -> Self {
        Self {
            periodic_seconds: default_refresh_periodic(),
            inactivity_seconds: default_refresh_inactivity(),
            unknown: UnknownKeys::new(),
        }
    }
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            file_enabled: false,
            file_level: default_file_log_level(),
            unknown: UnknownKeys::new(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Configuration Loading and Saving
// ─────────────────────────────────────────────────────────────────────────────

/// Returns just the file name of `path` for embedding in errors.
///
/// Config errors end up in warn/error logs; parent directories are omitted
/// because absolute config paths contain the Windows user name (PII). The
/// config location is fixed and documented, so the file name alone is enough
/// to identify the file.
fn log_safe_file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// One thing the loader had to say about the file: a repaired value, a
/// version mismatch, an unknown key.
///
/// Returned as data instead of logged where it is found. Whether the file
/// log is wanted, and at which level, is itself a config setting, so that
/// sink can only attach *after* loading finishes — anything logged during
/// the load would reach the console alone, which release builds hide. The
/// binary logs these through [`ConfigNotice::log`] once its sinks are up,
/// so a user-submitted log shows the repairs that shaped the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigNotice {
    /// A key this version has no field for. It has no effect and stays in
    /// the file.
    UnknownKey {
        /// Dotted path of the key, e.g. `hotkeys.brightnes_up`.
        key: String,
    },
    /// `version` differed from the current schema; no migration exists, so
    /// the fields were interpreted as the current schema.
    VersionMismatch {
        /// The version the file declared.
        found: u32,
    },
    /// The reserved `monitors` map is non-empty but nothing reads it yet.
    MonitorsIgnored {
        /// Number of entries the file carries.
        entries: usize,
    },
    /// A value outside its `min..=max` range, replaced by its default.
    OutOfRange {
        /// Dotted field path.
        field: &'static str,
        /// The rejected value, rendered.
        value: String,
        /// Lower bound, rendered.
        min: String,
        /// Upper bound, rendered.
        max: String,
        /// The default that replaced it, rendered.
        default: String,
    },
    /// A value above its maximum (zero is legal and means "off"), replaced
    /// by its default.
    AboveMaximum {
        /// Dotted field path.
        field: &'static str,
        /// The rejected value, rendered.
        value: String,
        /// Upper bound, rendered.
        max: String,
        /// The default that replaced it, rendered.
        default: String,
    },
    /// A value that does not parse as what the field expects, replaced by
    /// its default.
    Unparseable {
        /// Dotted field path.
        field: &'static str,
        /// The rejected value.
        value: String,
        /// The default that replaced it.
        default: String,
    },
    /// A hotkey string the platform parser rejects, replaced by its default.
    InvalidHotkey {
        /// Dotted field path.
        field: &'static str,
        /// The rejected value.
        value: String,
        /// The default that replaced it.
        default: &'static str,
    },
    /// The `.bak` mirror could not be refreshed after a successful parse.
    BackupRefreshFailed {
        /// The I/O error, rendered.
        error: String,
    },
}

impl ConfigNotice {
    /// Logs this notice: `error` for a value the app refused and replaced,
    /// `warn` for everything else. The lines are the ones the loader used to
    /// emit at the point of occurrence, so log readers and the examples in
    /// `docs/architecture.md` still match.
    pub fn log(&self) {
        match self {
            Self::UnknownKey { key } => {
                log::warn!(key:% = key; "Unknown config key has no effect and is kept in the file — check for typos");
            }
            Self::VersionMismatch { found } => {
                log::warn!(
                    found = *found,
                    expected = CONFIG_VERSION;
                    "Config version mismatch; no migration performed, fields interpreted as current schema"
                );
            }
            Self::MonitorsIgnored { entries } => {
                log::warn!(
                    entries = *entries;
                    "Per-monitor settings ('monitors') are not yet implemented and have no effect"
                );
            }
            Self::OutOfRange {
                field,
                value,
                min,
                max,
                default,
            } => {
                log::error!(
                    field = *field,
                    value:% = value,
                    min:% = min,
                    max:% = max,
                    default:% = default;
                    "Invalid config value, using default"
                );
            }
            Self::AboveMaximum {
                field,
                value,
                max,
                default,
            } => {
                log::error!(
                    field = *field,
                    value:% = value,
                    max:% = max,
                    default:% = default;
                    "Invalid config value exceeds maximum, using default"
                );
            }
            Self::Unparseable {
                field,
                value,
                default,
            } => {
                log::error!(
                    field = *field,
                    value:% = value,
                    default:% = default;
                    "Invalid config value, using default"
                );
            }
            Self::InvalidHotkey {
                field,
                value,
                default,
            } => {
                log::error!(
                    field = *field,
                    value:% = value,
                    default = *default;
                    "Invalid hotkey string, using default"
                );
            }
            Self::BackupRefreshFailed { error } => {
                log::warn!(error:% = error; "Failed to refresh config backup");
            }
        }
    }
}

/// What [`Config::load_or_recover`] produced: the config to run with, how it
/// was obtained, and every notice the load raised — kept apart so the caller
/// can log the latter two once its log sinks are attached.
#[derive(Debug)]
pub struct ConfigLoad {
    /// The config to run with.
    pub config: Config,
    /// Which file (or defaults) it came from.
    pub outcome: ConfigLoadOutcome,
    /// Repairs and warnings raised while loading it, in the order found.
    pub notices: Vec<ConfigNotice>,
}

/// How [`Config::load_or_recover`] obtained its result.
///
/// Returned alongside the config so the caller can log or surface the
/// outcome; the recovery decision itself stays in testable core code.
#[derive(Debug)]
pub enum ConfigLoadOutcome {
    /// The primary config file parsed successfully.
    Loaded,
    /// The primary file was unreadable or corrupt; settings were recovered
    /// from the `.bak` sibling written after the last successful load.
    RecoveredFromBackup {
        /// Why the primary file could not be used.
        primary_error: BrightnessError,
    },
    /// Neither the primary file nor a backup was usable; defaults were
    /// substituted.
    DefaultsSubstituted {
        /// Why the primary file could not be used.
        primary_error: BrightnessError,
        /// Why the backup could not be used, or `None` if none existed.
        backup_error: Option<BrightnessError>,
    },
}

impl Config {
    /// Returns the application data directory.
    ///
    /// Location: `%APPDATA%\BrightnessControl`, resolved via the `APPDATA`
    /// environment variable (always set in a normal Windows logon session).
    /// Returns `None` when the variable is absent — e.g. on non-Windows hosts
    /// running the platform-agnostic tests. Holds the config file and, when
    /// file logging is enabled, the rolling log files.
    #[must_use]
    pub fn default_dir() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("BrightnessControl"))
    }

    /// Returns the default configuration file path
    /// (`config.json` inside [`Config::default_dir`]).
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        Self::default_dir().map(|dir| dir.join("config.json"))
    }

    /// Dotted paths of the keys this version has no field for: the top
    /// level first, then each section. A `monitors` entry's are left out —
    /// that map's shape is no contract yet, and a non-empty one raises
    /// [`ConfigNotice::MonitorsIgnored`] anyway.
    fn unknown_keys(&self) -> Vec<String> {
        let sections = [
            ("hotkeys", &self.hotkeys.unknown),
            ("osd", &self.osd.unknown),
            ("brightness", &self.brightness.unknown),
            ("refresh", &self.refresh.unknown),
            ("logging", &self.logging.unknown),
        ];
        self.unknown
            .keys()
            .cloned()
            .chain(sections.into_iter().flat_map(|(section, unknown)| {
                unknown.keys().map(move |key| format!("{section}.{key}"))
            }))
            .collect()
    }

    /// Loads configuration from a specific path, returning it together with
    /// the notices the load raised (unknown keys, repaired values).
    ///
    /// # Errors
    ///
    /// Returns `ConfigRead` if the file cannot be read, or `ConfigParse` if
    /// the JSON is invalid.
    pub(crate) fn load_from(path: &std::path::Path) -> Result<(Self, Vec<ConfigNotice>)> {
        let path_str = log_safe_file_name(path);

        let contents = std::fs::read_to_string(path)
            .map_err(|e| BrightnessError::config_read(&path_str, e))?;

        let mut config: Self = serde_json::from_str(&contents)
            .map_err(|e| BrightnessError::config_parse(&path_str, e))?;

        // Every field has a default, so a typo is a setting that silently
        // does nothing unless it is reported.
        let mut notices: Vec<_> = config
            .unknown_keys()
            .into_iter()
            .map(|key| ConfigNotice::UnknownKey { key })
            .collect();

        notices.extend(config.validate_and_fix());
        Ok((config, notices))
    }

    /// Loads configuration from `path`, recovering from the `.bak` sibling
    /// when the primary file is unreadable or corrupt.
    ///
    /// On a successful load the backup is refreshed (best-effort) so it
    /// always holds the last settings that parsed successfully — regardless
    /// of whether the primary file was last written by the app or edited by
    /// hand. On failure the corrupt primary file is left untouched for
    /// inspection. Never fails: when neither file is usable, defaults are
    /// returned, per the "invalid config is never fatal" contract.
    ///
    /// # Panics
    ///
    /// Panics if JSON serialization fails while refreshing the backup.
    #[must_use]
    pub fn load_or_recover(path: &std::path::Path) -> ConfigLoad {
        match Self::load_from(path) {
            Ok((config, mut notices)) => {
                notices.extend(config.refresh_backup(path));
                ConfigLoad {
                    config,
                    outcome: ConfigLoadOutcome::Loaded,
                    notices,
                }
            }
            Err(primary_error) => {
                let backup = Self::backup_path(path);
                if backup.exists() {
                    match Self::load_from(&backup) {
                        Ok((config, notices)) => ConfigLoad {
                            config,
                            outcome: ConfigLoadOutcome::RecoveredFromBackup { primary_error },
                            notices,
                        },
                        Err(backup_error) => ConfigLoad {
                            config: Self::default(),
                            outcome: ConfigLoadOutcome::DefaultsSubstituted {
                                primary_error,
                                backup_error: Some(backup_error),
                            },
                            notices: Vec::new(),
                        },
                    }
                } else {
                    ConfigLoad {
                        config: Self::default(),
                        outcome: ConfigLoadOutcome::DefaultsSubstituted {
                            primary_error,
                            backup_error: None,
                        },
                        notices: Vec::new(),
                    }
                }
            }
        }
    }

    /// Returns the backup sibling of `path` (`config.json` → `config.json.bak`).
    fn backup_path(path: &std::path::Path) -> PathBuf {
        Self::sibling_with_suffix(path, ".bak")
    }

    /// Returns `path` with `suffix` appended to its file name
    /// (`config.json` + `.tmp` → `config.json.tmp`).
    fn sibling_with_suffix(path: &std::path::Path, suffix: &str) -> PathBuf {
        let mut name = path.file_name().map_or_else(
            || std::ffi::OsString::from("config.json"),
            std::ffi::OsStr::to_os_string,
        );
        name.push(suffix);
        path.with_file_name(name)
    }

    /// Atomically replaces `path` with `contents`: writes a `.tmp` sibling,
    /// then renames it over the target. The rename is atomic on a single
    /// volume, so a crash, power loss, or full disk mid-write can never leave
    /// a truncated file at `path` — the old content survives instead.
    fn write_atomically(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
        let tmp = Self::sibling_with_suffix(path, ".tmp");
        std::fs::write(&tmp, contents)?;
        std::fs::rename(&tmp, path).inspect_err(|_| {
            // Don't leave an orphaned temp file behind on a failed rename.
            let _ = std::fs::remove_file(&tmp);
        })
    }

    /// Best-effort refresh of the backup file with this config's contents.
    /// A failure is reported as a notice and otherwise swallowed — backup
    /// maintenance must never break startup.
    fn refresh_backup(&self, path: &std::path::Path) -> Option<ConfigNotice> {
        let backup = Self::backup_path(path);
        let contents =
            serde_json::to_string_pretty(self).expect("Config serialization should never fail");
        Self::write_atomically(&backup, &contents).err().map(|e| {
            ConfigNotice::BackupRefreshFailed {
                error: e.to_string(),
            }
        })
    }

    /// Saves configuration to a specific path.
    ///
    /// The write is atomic (temp file + rename), so an interrupted save
    /// leaves the previous file intact rather than a truncated one.
    ///
    /// # Errors
    ///
    /// Returns `ConfigWrite` if the file cannot be written.
    ///
    /// # Panics
    ///
    /// Panics if JSON serialization fails.
    pub fn save_to(&self, path: &std::path::Path) -> Result<()> {
        let path_str = log_safe_file_name(path);

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| BrightnessError::config_write(&path_str, e))?;
        }

        let contents =
            serde_json::to_string_pretty(self).expect("Config serialization should never fail");

        Self::write_atomically(path, &contents)
            .map_err(|e| BrightnessError::config_write(&path_str, e))
    }

    /// Validates configuration values and replaces invalid ones with
    /// defaults, returning one notice per repair or warning.
    fn validate_and_fix(&mut self) -> Vec<ConfigNotice> {
        let mut notices = Vec::new();

        // Version check: no migration logic exists, so all that can be done
        // honestly is warn and interpret the fields as the current schema.
        // Resetting the value keeps later writes (backup mirror, save)
        // truthful about how the known fields were read.
        if self.version != CONFIG_VERSION {
            notices.push(ConfigNotice::VersionMismatch {
                found: self.version,
            });
            self.version = CONFIG_VERSION;
        }

        // Per-monitor settings deserialize but are not wired up anywhere yet;
        // warn so a user who sets them learns why nothing changes. The
        // entries are preserved (they round-trip through saves).
        if !self.monitors.is_empty() {
            notices.push(ConfigNotice::MonitorsIgnored {
                entries: self.monitors.len(),
            });
        }

        if self.osd.timeout_ms < OSD_TIMEOUT_MIN || self.osd.timeout_ms > OSD_TIMEOUT_MAX {
            notices.push(ConfigNotice::OutOfRange {
                field: "osd.timeout_ms",
                value: self.osd.timeout_ms.to_string(),
                min: OSD_TIMEOUT_MIN.to_string(),
                max: OSD_TIMEOUT_MAX.to_string(),
                default: DEFAULT_OSD_TIMEOUT_MS.to_string(),
            });
            self.osd.timeout_ms = DEFAULT_OSD_TIMEOUT_MS;
        }

        if self.osd.opacity < OSD_OPACITY_MIN || self.osd.opacity > OSD_OPACITY_MAX {
            notices.push(ConfigNotice::OutOfRange {
                field: "osd.opacity",
                value: self.osd.opacity.to_string(),
                min: OSD_OPACITY_MIN.to_string(),
                max: OSD_OPACITY_MAX.to_string(),
                default: DEFAULT_OSD_OPACITY.to_string(),
            });
            self.osd.opacity = DEFAULT_OSD_OPACITY;
        }

        if self.brightness.step_percent < STEP_PERCENT_MIN
            || self.brightness.step_percent > STEP_PERCENT_MAX
        {
            notices.push(ConfigNotice::OutOfRange {
                field: "brightness.step_percent",
                value: self.brightness.step_percent.to_string(),
                min: STEP_PERCENT_MIN.to_string(),
                max: STEP_PERCENT_MAX.to_string(),
                default: DEFAULT_STEP_PERCENT.to_string(),
            });
            self.brightness.step_percent = DEFAULT_STEP_PERCENT;
        }

        // 0 is a legal value meaning "off", so only the upper bound is checked.
        if self.refresh.periodic_seconds > REFRESH_PERIODIC_MAX {
            notices.push(ConfigNotice::AboveMaximum {
                field: "refresh.periodic_seconds",
                value: self.refresh.periodic_seconds.to_string(),
                max: REFRESH_PERIODIC_MAX.to_string(),
                default: DEFAULT_REFRESH_PERIODIC_SECONDS.to_string(),
            });
            self.refresh.periodic_seconds = DEFAULT_REFRESH_PERIODIC_SECONDS;
        }

        // 0 is a legal value meaning "off", so only the upper bound is checked.
        if self.refresh.inactivity_seconds > REFRESH_INACTIVITY_MAX {
            notices.push(ConfigNotice::AboveMaximum {
                field: "refresh.inactivity_seconds",
                value: self.refresh.inactivity_seconds.to_string(),
                max: REFRESH_INACTIVITY_MAX.to_string(),
                default: DEFAULT_REFRESH_INACTIVITY_SECONDS.to_string(),
            });
            self.refresh.inactivity_seconds = DEFAULT_REFRESH_INACTIVITY_SECONDS;
        }

        // Any casing is accepted: the `LevelFilter` parser is case-insensitive.
        if self.logging.file_level.parse::<log::LevelFilter>().is_err() {
            notices.push(ConfigNotice::Unparseable {
                field: "logging.file_level",
                value: self.logging.file_level.clone(),
                default: DEFAULT_FILE_LOG_LEVEL.to_string(),
            });
            self.logging.file_level = DEFAULT_FILE_LOG_LEVEL.to_string();
        }

        // Strict on purpose: a well-formed but unshipped tag is reported
        // rather than silently shown in English, so a typo never hides.
        if LanguageSetting::parse(&self.language).is_none() {
            notices.push(ConfigNotice::Unparseable {
                field: "language",
                value: self.language.clone(),
                default: DEFAULT_LANGUAGE.to_string(),
            });
            self.language = DEFAULT_LANGUAGE.to_string();
        }

        notices
    }

    /// Replaces hotkey strings that `is_valid` rejects with the defaults,
    /// returning a notice for each — the "invalid config is never fatal"
    /// contract applies to hotkey strings just like to numeric fields.
    ///
    /// Hotkey validity is platform knowledge (the parser and its key-name
    /// table live in the platform layer), so it is injected as a predicate
    /// instead of being implemented here. Callers pass e.g.
    /// `|s| parse_hotkey(s).is_ok()`.
    pub fn repair_hotkeys(&mut self, is_valid: impl Fn(&str) -> bool) -> Vec<ConfigNotice> {
        let mut notices = Vec::new();
        if !is_valid(&self.hotkeys.brightness_up) {
            notices.push(ConfigNotice::InvalidHotkey {
                field: "hotkeys.brightness_up",
                value: std::mem::replace(
                    &mut self.hotkeys.brightness_up,
                    DEFAULT_HOTKEY_UP.to_string(),
                ),
                default: DEFAULT_HOTKEY_UP,
            });
        }

        if !is_valid(&self.hotkeys.brightness_down) {
            notices.push(ConfigNotice::InvalidHotkey {
                field: "hotkeys.brightness_down",
                value: std::mem::replace(
                    &mut self.hotkeys.brightness_down,
                    DEFAULT_HOTKEY_DOWN.to_string(),
                ),
                default: DEFAULT_HOTKEY_DOWN,
            });
        }
        notices
    }

    /// The parsed `language` value. After validation this always parses; a
    /// value that somehow does not falls back to following the OS.
    #[must_use]
    pub fn language_setting(&self) -> LanguageSetting {
        LanguageSetting::parse(&self.language).unwrap_or_default()
    }

    /// Resets the eleven user-facing settings to their defaults, field by
    /// field.
    ///
    /// Never swaps in [`Config::default()`] wholesale: `monitors` entries and
    /// unknown keys are hand-written parts of `config.json` and must survive
    /// a restore, and `version` is preserved rather than reset.
    pub(crate) fn restore_defaults(&mut self) {
        self.language = default_language();
        self.hotkeys.brightness_up = default_hotkey_up();
        self.hotkeys.brightness_down = default_hotkey_down();
        self.hotkeys.intercept_brightness_keys = false;
        self.osd.timeout_ms = default_osd_timeout();
        self.osd.opacity = default_osd_opacity();
        self.brightness.step_percent = default_step_percent();
        self.refresh.periodic_seconds = default_refresh_periodic();
        self.refresh.inactivity_seconds = default_refresh_inactivity();
        self.logging.file_enabled = false;
        self.logging.file_level = default_file_log_level();
    }

    /// Copies exactly the dirty-flagged fields from `self` onto `disk`,
    /// leaving every other field of `disk` untouched.
    ///
    /// Lets a settings-dialog session apply only the fields it actually
    /// changed onto whatever is currently on disk (which may have been
    /// hand-edited concurrently), instead of overwriting the whole file with
    /// a possibly stale in-memory snapshot.
    pub(crate) fn overlay_dirty(&self, disk: &mut Config, dirty: &SettingsDirty) {
        if dirty.step_percent {
            disk.brightness.step_percent = self.brightness.step_percent;
        }
        if dirty.osd_timeout_ms {
            disk.osd.timeout_ms = self.osd.timeout_ms;
        }
        if dirty.osd_opacity {
            disk.osd.opacity = self.osd.opacity;
        }
        if dirty.refresh_periodic {
            disk.refresh.periodic_seconds = self.refresh.periodic_seconds;
        }
        if dirty.refresh_inactivity {
            disk.refresh.inactivity_seconds = self.refresh.inactivity_seconds;
        }
        if dirty.hotkey_up {
            disk.hotkeys
                .brightness_up
                .clone_from(&self.hotkeys.brightness_up);
        }
        if dirty.hotkey_down {
            disk.hotkeys
                .brightness_down
                .clone_from(&self.hotkeys.brightness_down);
        }
        if dirty.intercept {
            disk.hotkeys.intercept_brightness_keys = self.hotkeys.intercept_brightness_keys;
        }
        if dirty.log_enabled {
            disk.logging.file_enabled = self.logging.file_enabled;
        }
        if dirty.log_level {
            disk.logging.file_level.clone_from(&self.logging.file_level);
        }
        if dirty.language {
            disk.language.clone_from(&self.language);
        }
    }
}

/// A complete, valid `config.json` carrying keys this version has no field
/// for at every level: top level, each section, and a `monitors` entry that
/// sets one of its three known keys.
/// Shared with the config store's tests, which cover the other write paths.
#[cfg(test)]
pub(crate) const FILE_WITH_UNKNOWN_KEYS: &str = r#"{
  "version": 1,
  "language": "system",
  "hotkeys": {
    "brightness_up": "Ctrl+Shift+Up",
    "brightness_down": "Ctrl+Shift+Down",
    "intercept_brightness_keys": false,
    "future_hotkey": "Alt+F9"
  },
  "monitors": {
    "DEL U2722D": {
      "min_brightness": 10,
      "custom_step": 2,
      "curve": { "points": [0, 40, 100] }
    }
  },
  "osd": {
    "timeout_ms": 1000,
    "opacity": 0.5,
    "future_osd": { "corner": "top-left", "margin": [8, 16] }
  },
  "brightness": { "step_percent": 5, "future_brightness": 1.5 },
  "refresh": {
    "periodic_seconds": 60,
    "inactivity_seconds": 30,
    "future_refresh": true
  },
  "logging": {
    "file_enabled": false,
    "file_level": "info",
    "future_logging": "verbose"
  },
  "future_top_level": true,
  "future_section": { "nested": { "deep": [1, "two", { "three": 3 }] } }
}"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_refresh_config_defaults() {
        let config = RefreshConfig::default();
        assert_eq!(config.periodic_seconds, DEFAULT_REFRESH_PERIODIC_SECONDS);
        assert_eq!(
            config.inactivity_seconds,
            DEFAULT_REFRESH_INACTIVITY_SECONDS
        );
    }

    #[test]
    fn test_logging_config_defaults() {
        let config = LoggingConfig::default();
        assert!(!config.file_enabled, "file logging is opt-in");
        assert_eq!(config.file_level, DEFAULT_FILE_LOG_LEVEL);
    }

    #[test]
    fn test_logging_section_absent_uses_defaults() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert!(!config.logging.file_enabled);
        assert_eq!(config.logging.file_level, DEFAULT_FILE_LOG_LEVEL);
    }

    #[test]
    fn test_invalid_file_level_repaired_to_default() {
        let json = r#"{ "logging": { "file_enabled": true, "file_level": "verbose" } }"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        let notices = config.validate_and_fix();

        assert_eq!(config.logging.file_level, DEFAULT_FILE_LOG_LEVEL);
        assert!(config.logging.file_enabled, "the enable flag is untouched");
        assert_eq!(
            notices,
            vec![ConfigNotice::Unparseable {
                field: "logging.file_level",
                value: "verbose".to_string(),
                default: DEFAULT_FILE_LOG_LEVEL.to_string(),
            }]
        );
    }

    #[test]
    fn out_of_range_and_above_maximum_repairs_are_reported_as_notices() {
        // 99 rather than 999: step_percent is a u8, and a value that does
        // not fit the type fails in serde before validation ever runs.
        let json = r#"{ "brightness": { "step_percent": 99 },
                        "refresh": { "periodic_seconds": 99999 } }"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        let notices = config.validate_and_fix();

        assert_eq!(
            notices,
            vec![
                ConfigNotice::OutOfRange {
                    field: "brightness.step_percent",
                    value: "99".to_string(),
                    min: STEP_PERCENT_MIN.to_string(),
                    max: STEP_PERCENT_MAX.to_string(),
                    default: DEFAULT_STEP_PERCENT.to_string(),
                },
                ConfigNotice::AboveMaximum {
                    field: "refresh.periodic_seconds",
                    value: "99999".to_string(),
                    max: REFRESH_PERIODIC_MAX.to_string(),
                    default: DEFAULT_REFRESH_PERIODIC_SECONDS.to_string(),
                },
            ]
        );
    }

    #[test]
    fn language_defaults_to_system() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.language, "system");
        assert_eq!(Config::default().language, DEFAULT_LANGUAGE);
        assert_eq!(config.language_setting(), LanguageSetting::System);
    }

    #[test]
    fn a_shipped_language_tag_passes_validation_unchanged() {
        let json = r#"{ "language": "de-AT" }"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.validate_and_fix(), []);
        assert_eq!(
            config.language, "de-AT",
            "the loader never rewrites the value"
        );
        assert_eq!(
            config.language_setting(),
            LanguageSetting::Fixed(crate::core::i18n::Lang::German)
        );
    }

    #[test]
    fn an_unshipped_or_malformed_language_is_repaired_to_system() {
        for bad in ["th", "Deutsch", "de_DE", ""] {
            let json = format!(r#"{{ "language": "{bad}" }}"#);
            let mut config: Config = serde_json::from_str(&json).unwrap();
            let notices = config.validate_and_fix();
            assert_eq!(config.language, DEFAULT_LANGUAGE, "{bad}");
            assert_eq!(
                notices,
                vec![ConfigNotice::Unparseable {
                    field: "language",
                    value: bad.to_string(),
                    default: DEFAULT_LANGUAGE.to_string(),
                }],
                "{bad}"
            );
        }
    }

    #[test]
    fn a_language_only_change_counts_as_dirty() {
        let dirty = SettingsDirty {
            language: true,
            ..Default::default()
        };
        assert!(dirty.any());
        assert!(!SettingsDirty::default().any());
    }

    #[test]
    fn a_valid_config_raises_no_notices() {
        let mut config = Config::default();
        assert_eq!(config.validate_and_fix(), []);
        assert_eq!(config.repair_hotkeys(|_| true), []);
    }

    #[test]
    fn test_valid_file_level_passes_validation() {
        // Case-insensitive, as parsed by the `log` crate.
        let json = r#"{ "logging": { "file_level": "Debug" } }"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        config.validate_and_fix();

        assert_eq!(config.logging.file_level, "Debug");
    }

    #[test]
    fn test_version_mismatch_repaired_to_current() {
        let json = r#"{ "version": 999 }"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        let notices = config.validate_and_fix();

        assert_eq!(config.version, CONFIG_VERSION);
        assert_eq!(notices, vec![ConfigNotice::VersionMismatch { found: 999 }]);
    }

    #[test]
    fn test_version_current_passes_validation() {
        let json = format!(r#"{{ "version": {CONFIG_VERSION} }}"#);
        let mut config: Config = serde_json::from_str(&json).unwrap();
        config.validate_and_fix();

        assert_eq!(config.version, CONFIG_VERSION);
    }

    #[test]
    fn test_nonempty_monitors_map_survives_validation() {
        // The field is reserved; entries must round-trip untouched so a
        // user's hand-written settings survive until the feature exists.
        let json = r#"{ "monitors": { "DELL U2722D": { "min_brightness": 10,
            "max_brightness": null, "ddc_disabled": null } } }"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        let notices = config.validate_and_fix();

        assert_eq!(config.monitors.len(), 1);
        assert_eq!(config.monitors["DELL U2722D"].min_brightness, Some(10));
        assert_eq!(notices, vec![ConfigNotice::MonitorsIgnored { entries: 1 }]);
    }

    // ── Unknown keys: kept and reported ──────────────────────────────────

    fn fixture_value() -> serde_json::Value {
        serde_json::from_str(FILE_WITH_UNKNOWN_KEYS).unwrap()
    }

    /// Loads [`FILE_WITH_UNKNOWN_KEYS`] from a directory of its own, which
    /// the caller removes.
    fn load_fixture(label: &str) -> (ConfigLoad, PathBuf) {
        let test_dir = std::env::temp_dir().join(format!(
            "darkbright_test_unknown_keys_{label}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).expect("create test dir");
        let config_path = test_dir.join("config.json");
        fs::write(&config_path, FILE_WITH_UNKNOWN_KEYS).expect("write primary");
        (Config::load_or_recover(&config_path), test_dir)
    }

    #[test]
    fn the_backup_refresh_keeps_every_unknown_key_and_adds_no_nulls() {
        let (_, test_dir) = load_fixture("bak");

        let backup = fs::read_to_string(test_dir.join("config.json.bak")).expect("read backup");
        let backup: serde_json::Value = serde_json::from_str(&backup).expect("parse backup");
        assert_eq!(backup, fixture_value());

        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn unknown_keys_are_reported_at_load_except_inside_monitors() {
        let (load, test_dir) = load_fixture("report");
        let _ = fs::remove_dir_all(test_dir);

        // An unknown object is one report, not one per member; the monitor
        // entry's `custom_step` and `curve` raise none.
        let unknown = [
            "future_section",
            "future_top_level",
            "hotkeys.future_hotkey",
            "osd.future_osd",
            "brightness.future_brightness",
            "refresh.future_refresh",
            "logging.future_logging",
        ];
        let mut expected: Vec<ConfigNotice> = unknown
            .iter()
            .map(|key| ConfigNotice::UnknownKey {
                key: (*key).to_string(),
            })
            .collect();
        expected.push(ConfigNotice::MonitorsIgnored { entries: 1 });
        assert_eq!(load.notices, expected);
    }

    #[test]
    fn every_section_keeps_and_reports_a_key_it_does_not_know() {
        // Built from the default config's own shape rather than a list of
        // sections, so one added without the catch-all, or without its row
        // in `unknown_keys`, fails here.
        let mut file = serde_json::to_value(Config::default()).unwrap();
        let root = file.as_object_mut().unwrap();
        root.insert("typo".to_string(), 1.into());
        let mut expected = vec!["typo".to_string()];
        for (name, section) in root.iter_mut() {
            // A member of `monitors` is a monitor entry, not a setting.
            if name == "monitors" {
                continue;
            }
            if let Some(section) = section.as_object_mut() {
                section.insert("typo".to_string(), 1.into());
                expected.push(format!("{name}.typo"));
            }
        }

        let config: Config = serde_json::from_value(file.clone()).unwrap();

        assert_eq!(serde_json::to_value(&config).unwrap(), file);
        let mut reported = config.unknown_keys();
        reported.sort();
        expected.sort();
        assert_eq!(reported, expected);
    }

    #[test]
    fn a_type_error_in_a_known_key_still_fails_the_parse() {
        // Only members without a field are buffered as loose JSON; a known
        // key is still read as its own type.
        for json in [
            r#"{ "osd": { "timeout_ms": -5 } }"#,
            r#"{ "brightness": { "step_percent": 999 } }"#,
            r#"{ "monitors": { "M1": { "min_brightness": "10%" } } }"#,
        ] {
            assert!(serde_json::from_str::<Config>(json).is_err(), "{json}");
        }
    }

    #[test]
    fn restore_defaults_leaves_unknown_keys_alone() {
        let mut config: Config = serde_json::from_str(FILE_WITH_UNKNOWN_KEYS).unwrap();

        config.restore_defaults();

        // The opacity is the fixture's one setting off its default.
        let mut expected = fixture_value();
        expected["osd"]["opacity"] = 1.0.into();
        assert_eq!(serde_json::to_value(&config).unwrap(), expected);
    }

    #[test]
    fn test_refresh_config_zero_is_valid() {
        // 0 means disabled, should not be changed by validation
        let json = r#"{
            "refresh": {
                "periodic_seconds": 0,
                "inactivity_seconds": 0
            }
        }"#;

        let mut config: Config = serde_json::from_str(json).unwrap();
        config.validate_and_fix();

        assert_eq!(config.refresh.periodic_seconds, 0);
        assert_eq!(config.refresh.inactivity_seconds, 0);
    }

    #[test]
    fn test_refresh_config_valid_values() {
        let json = r#"{
            "refresh": {
                "periodic_seconds": 120,
                "inactivity_seconds": 60
            }
        }"#;

        let mut config: Config = serde_json::from_str(json).unwrap();
        config.validate_and_fix();

        assert_eq!(config.refresh.periodic_seconds, 120);
        assert_eq!(config.refresh.inactivity_seconds, 60);
    }

    #[test]
    fn test_refresh_config_periodic_exceeds_max() {
        let json = r#"{
            "refresh": {
                "periodic_seconds": 9999
            }
        }"#;

        let mut config: Config = serde_json::from_str(json).unwrap();
        config.validate_and_fix();

        // Should be reset to default when exceeding max (3600)
        assert_eq!(
            config.refresh.periodic_seconds,
            DEFAULT_REFRESH_PERIODIC_SECONDS
        );
    }

    #[test]
    fn test_refresh_config_inactivity_exceeds_max() {
        let json = r#"{
            "refresh": {
                "inactivity_seconds": 9999
            }
        }"#;

        let mut config: Config = serde_json::from_str(json).unwrap();
        config.validate_and_fix();

        // Should be reset to default when exceeding max (600)
        assert_eq!(
            config.refresh.inactivity_seconds,
            DEFAULT_REFRESH_INACTIVITY_SECONDS
        );
    }

    #[test]
    fn test_refresh_config_at_max_boundary() {
        let json = r#"{
            "refresh": {
                "periodic_seconds": 3600,
                "inactivity_seconds": 600
            }
        }"#;

        let mut config: Config = serde_json::from_str(json).unwrap();
        config.validate_and_fix();

        // Max values should be accepted
        assert_eq!(config.refresh.periodic_seconds, 3600);
        assert_eq!(config.refresh.inactivity_seconds, 600);
    }

    #[test]
    fn test_refresh_config_missing_uses_defaults() {
        // Config without refresh section should use defaults
        let json = r#"{
            "version": 1
        }"#;

        let config: Config = serde_json::from_str(json).unwrap();

        assert_eq!(
            config.refresh.periodic_seconds,
            DEFAULT_REFRESH_PERIODIC_SECONDS
        );
        assert_eq!(
            config.refresh.inactivity_seconds,
            DEFAULT_REFRESH_INACTIVITY_SECONDS
        );
    }

    #[test]
    fn test_save_and_load_config() {
        // Use a subdirectory to verify that save_to() creates missing directories
        let test_dir = std::env::temp_dir().join("darkbright_test_dir");
        let file_path = test_dir.join("config.json");

        // Ensure cleanup from previous runs
        if test_dir.exists() {
            let _ = fs::remove_dir_all(&test_dir);
        }

        let mut config = Config::default();
        config.osd.opacity = 0.5;
        config.hotkeys.brightness_up = "Alt+Up".to_string();
        config.brightness.step_percent = 10;

        // Test saving
        assert!(config.save_to(&file_path).is_ok());
        assert!(file_path.exists());

        // Test loading
        let (loaded_config, _) = Config::load_from(&file_path).expect("Failed to load config");

        assert!((loaded_config.osd.opacity - 0.5).abs() < f32::EPSILON);
        assert_eq!(loaded_config.hotkeys.brightness_up, "Alt+Up");
        assert_eq!(loaded_config.brightness.step_percent, 10);

        // Cleanup
        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn test_save_to_replaces_existing_file_and_leaves_no_tmp_residue() {
        let test_dir = std::env::temp_dir().join("darkbright_test_atomic_save");
        let _ = fs::remove_dir_all(&test_dir);
        let config_path = test_dir.join("config.json");

        let mut config = Config::default();
        config.brightness.step_percent = 7;
        config.save_to(&config_path).expect("first save");
        config.brightness.step_percent = 13;
        config.save_to(&config_path).expect("second save");

        let (loaded, _) = Config::load_from(&config_path).expect("load after overwrite");
        assert_eq!(loaded.brightness.step_percent, 13);
        assert!(
            !test_dir.join("config.json.tmp").exists(),
            "temp file must be consumed by the rename"
        );

        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn test_save_to_failed_rename_cleans_up_tmp() {
        let test_dir = std::env::temp_dir().join("darkbright_test_atomic_save_fail");
        let _ = fs::remove_dir_all(&test_dir);
        // A non-empty directory at the target path makes the final rename
        // fail, exercising the error path after the temp file was written.
        let config_path = test_dir.join("config.json");
        fs::create_dir_all(config_path.join("occupied")).expect("create blocking dir");

        let result = Config::default().save_to(&config_path);

        assert!(result.is_err());
        assert!(
            !test_dir.join("config.json.tmp").exists(),
            "failed save must not leave an orphaned temp file"
        );

        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn test_repair_hotkeys_replaces_invalid_with_default() {
        let mut config = Config::default();
        config.hotkeys.brightness_up = "Ctrl+Shift+Banana".to_string();
        config.hotkeys.brightness_down = "Alt+Down".to_string();

        // Stand-in for the platform parser: rejects the unknown key name.
        let notices = config.repair_hotkeys(|s| !s.contains("Banana"));

        assert_eq!(config.hotkeys.brightness_up, DEFAULT_HOTKEY_UP);
        assert_eq!(config.hotkeys.brightness_down, "Alt+Down");
        assert_eq!(
            notices,
            vec![ConfigNotice::InvalidHotkey {
                field: "hotkeys.brightness_up",
                value: "Ctrl+Shift+Banana".to_string(),
                default: DEFAULT_HOTKEY_UP,
            }]
        );
    }

    #[test]
    fn test_repair_hotkeys_keeps_valid_values() {
        let mut config = Config::default();
        config.hotkeys.brightness_up = "Alt+F1".to_string();
        config.hotkeys.brightness_down = "Alt+F2".to_string();

        config.repair_hotkeys(|_| true);

        assert_eq!(config.hotkeys.brightness_up, "Alt+F1");
        assert_eq!(config.hotkeys.brightness_down, "Alt+F2");
    }

    #[test]
    fn test_config_errors_omit_parent_directories() {
        let test_dir = std::env::temp_dir().join("darkbright_test_err_no_path");
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).expect("create test dir");
        let config_path = test_dir.join("config.json");
        fs::write(&config_path, "{ not json").expect("write corrupt");

        let err = Config::load_from(&config_path).expect_err("parse must fail");
        let msg = err.to_string();

        assert!(
            msg.contains("config.json"),
            "error should name the file: {msg}"
        );
        assert!(
            !msg.contains("darkbright_test_err_no_path"),
            "error must not embed parent directories (they can contain the user name): {msg}"
        );

        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn test_load_or_recover_prefers_backup_when_primary_corrupt() {
        let test_dir = std::env::temp_dir().join("darkbright_test_recover_from_backup");
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).expect("create test dir");
        let config_path = test_dir.join("config.json");

        let mut backup = Config::default();
        backup.brightness.step_percent = 17;
        fs::write(
            test_dir.join("config.json.bak"),
            serde_json::to_string_pretty(&backup).expect("serialize"),
        )
        .expect("write backup");
        fs::write(&config_path, "{ this is not json").expect("write corrupt primary");

        let ConfigLoad {
            config: loaded,
            outcome,
            ..
        } = Config::load_or_recover(&config_path);

        assert_eq!(loaded.brightness.step_percent, 17);
        assert!(matches!(
            outcome,
            ConfigLoadOutcome::RecoveredFromBackup { .. }
        ));

        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn test_load_or_recover_defaults_when_primary_corrupt_and_no_backup() {
        let test_dir = std::env::temp_dir().join("darkbright_test_recover_no_backup");
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).expect("create test dir");
        let config_path = test_dir.join("config.json");

        fs::write(&config_path, "{ this is not json").expect("write corrupt primary");

        let ConfigLoad {
            config: loaded,
            outcome,
            ..
        } = Config::load_or_recover(&config_path);

        assert_eq!(
            loaded.brightness.step_percent,
            Config::default().brightness.step_percent
        );
        assert!(matches!(
            outcome,
            ConfigLoadOutcome::DefaultsSubstituted {
                backup_error: None,
                ..
            }
        ));

        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn test_load_or_recover_defaults_when_both_corrupt() {
        let test_dir = std::env::temp_dir().join("darkbright_test_recover_both_corrupt");
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).expect("create test dir");
        let config_path = test_dir.join("config.json");

        fs::write(&config_path, "{ this is not json").expect("write corrupt primary");
        fs::write(test_dir.join("config.json.bak"), "also garbage").expect("write corrupt backup");

        let ConfigLoad {
            config: loaded,
            outcome,
            ..
        } = Config::load_or_recover(&config_path);

        assert_eq!(
            loaded.brightness.step_percent,
            Config::default().brightness.step_percent
        );
        assert!(matches!(
            outcome,
            ConfigLoadOutcome::DefaultsSubstituted {
                backup_error: Some(_),
                ..
            }
        ));

        let _ = fs::remove_dir_all(test_dir);
    }

    #[test]
    fn test_load_or_recover_refreshes_backup_after_successful_load() {
        let test_dir = std::env::temp_dir().join("darkbright_test_backup_refresh");
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).expect("create test dir");
        let config_path = test_dir.join("config.json");

        let mut config = Config::default();
        config.brightness.step_percent = 9;
        fs::write(
            &config_path,
            serde_json::to_string_pretty(&config).expect("serialize"),
        )
        .expect("write primary");

        let ConfigLoad {
            config: loaded,
            outcome,
            notices,
        } = Config::load_or_recover(&config_path);

        assert_eq!(loaded.brightness.step_percent, 9);
        assert!(matches!(outcome, ConfigLoadOutcome::Loaded));
        assert!(
            notices.is_empty(),
            "a clean file and a writable backup raise nothing"
        );

        // The backup must now hold the successfully parsed settings, so a
        // later corruption of the primary file can be recovered from it.
        let (backup, _) = Config::load_from(&test_dir.join("config.json.bak"))
            .expect("backup should exist and parse after a successful load");
        assert_eq!(backup.brightness.step_percent, 9);

        let _ = fs::remove_dir_all(test_dir);
    }

    /// One row per user-facing setting: its name, the setter for its
    /// `SettingsDirty` flag, and a getter for its current value. Values are
    /// stringified so one table covers every field type and an assertion
    /// failure names the field that drifted.
    #[allow(clippy::type_complexity)]
    const USER_FIELDS: &[(&str, fn(&mut SettingsDirty), fn(&Config) -> String)] = &[
        (
            "hotkeys.brightness_up",
            |d| d.hotkey_up = true,
            |c| c.hotkeys.brightness_up.clone(),
        ),
        (
            "hotkeys.brightness_down",
            |d| d.hotkey_down = true,
            |c| c.hotkeys.brightness_down.clone(),
        ),
        (
            "hotkeys.intercept_brightness_keys",
            |d| d.intercept = true,
            |c| c.hotkeys.intercept_brightness_keys.to_string(),
        ),
        (
            "osd.timeout_ms",
            |d| d.osd_timeout_ms = true,
            |c| c.osd.timeout_ms.to_string(),
        ),
        (
            "osd.opacity",
            |d| d.osd_opacity = true,
            |c| c.osd.opacity.to_string(),
        ),
        (
            "brightness.step_percent",
            |d| d.step_percent = true,
            |c| c.brightness.step_percent.to_string(),
        ),
        (
            "refresh.periodic_seconds",
            |d| d.refresh_periodic = true,
            |c| c.refresh.periodic_seconds.to_string(),
        ),
        (
            "refresh.inactivity_seconds",
            |d| d.refresh_inactivity = true,
            |c| c.refresh.inactivity_seconds.to_string(),
        ),
        (
            "logging.file_enabled",
            |d| d.log_enabled = true,
            |c| c.logging.file_enabled.to_string(),
        ),
        (
            "logging.file_level",
            |d| d.log_level = true,
            |c| c.logging.file_level.clone(),
        ),
        ("language", |d| d.language = true, |c| c.language.clone()),
    ];

    /// The eleven user-facing settings as `(field, value)` rows, in
    /// [`USER_FIELDS`] order.
    fn user_field_values(c: &Config) -> Vec<(&'static str, String)> {
        USER_FIELDS
            .iter()
            .map(|(name, _, get)| (*name, get(c)))
            .collect()
    }

    /// A config with every user-facing setting moved off its default.
    fn all_fields_changed() -> Config {
        let mut cfg = Config::default();
        cfg.hotkeys.brightness_up = "Alt+F1".to_string();
        cfg.hotkeys.brightness_down = "Alt+F2".to_string();
        cfg.hotkeys.intercept_brightness_keys = true;
        cfg.osd.timeout_ms = 4321;
        cfg.osd.opacity = 0.42;
        cfg.brightness.step_percent = 7;
        cfg.refresh.periodic_seconds = 333;
        cfg.refresh.inactivity_seconds = 44;
        cfg.logging.file_enabled = true;
        cfg.logging.file_level = "trace".to_string();
        cfg.language = "de".to_string();
        cfg
    }

    #[test]
    fn user_field_table_covers_every_dirty_flag_once_and_every_value_differs() {
        // Every row sets one flag nobody else set. The exhaustive literal
        // (no `..Default::default()`) fails to compile when a flag is added
        // without a table row.
        let mut all = SettingsDirty::default();
        for (name, set, _) in USER_FIELDS {
            let before = all;
            set(&mut all);
            assert_ne!(before, all, "{name}: sets no flag, or one already set");
        }
        assert_eq!(
            all,
            SettingsDirty {
                step_percent: true,
                osd_timeout_ms: true,
                osd_opacity: true,
                refresh_periodic: true,
                refresh_inactivity: true,
                hotkey_up: true,
                hotkey_down: true,
                intercept: true,
                log_enabled: true,
                log_level: true,
                language: true,
            }
        );

        // `all_fields_changed` must differ in every row, otherwise the
        // restore/overlay tests below would pass vacuously for that field.
        for ((name, changed), (_, default)) in user_field_values(&all_fields_changed())
            .into_iter()
            .zip(user_field_values(&Config::default()))
        {
            assert_ne!(changed, default, "{name} is not moved off its default");
        }
    }

    #[test]
    fn restore_defaults_resets_every_user_field_and_preserves_monitors_and_version() {
        let mut cfg = all_fields_changed();
        cfg.monitors.insert(
            "M1".to_string(),
            MonitorConfig {
                min_brightness: Some(10),
                max_brightness: None,
                ddc_disabled: None,
                unknown: UnknownKeys::new(),
            },
        );

        cfg.restore_defaults();

        assert_eq!(
            user_field_values(&cfg),
            user_field_values(&Config::default())
        );
        assert_eq!(cfg.monitors.len(), 1);
        assert_eq!(cfg.version, CONFIG_VERSION);
    }

    #[test]
    fn overlay_dirty_copies_exactly_the_one_flagged_field() {
        let ours = all_fields_changed();
        for (i, (name, set, _)) in USER_FIELDS.iter().enumerate() {
            let mut dirty = SettingsDirty::default();
            set(&mut dirty);
            let mut disk = Config::default();

            ours.overlay_dirty(&mut disk, &dirty);

            let mut expected = user_field_values(&Config::default());
            expected[i] = user_field_values(&ours)[i].clone();
            assert_eq!(user_field_values(&disk), expected, "flag: {name}");
        }
    }

    #[test]
    fn overlay_dirty_leaves_external_edits_of_unflagged_fields_alone() {
        let mut ours = Config::default();
        ours.brightness.step_percent = 9;
        ours.osd.timeout_ms = 3000;
        let mut disk = Config::default();
        disk.osd.timeout_ms = 7000; // external edit, NOT dirty
        disk.refresh.periodic_seconds = 300; // external edit, NOT dirty

        let dirty = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };
        ours.overlay_dirty(&mut disk, &dirty);

        assert_eq!(disk.brightness.step_percent, 9); // ours won (dirty)
        assert_eq!(disk.osd.timeout_ms, 7000); // external edit survived
        assert_eq!(disk.refresh.periodic_seconds, 300);
    }
}
