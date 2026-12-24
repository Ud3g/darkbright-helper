//! Windows-backed persistence for the settings-dialog `ConfigStore` seam.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::core::config::{Config, SettingsDirty};
use crate::core::controller::{ConfigStore, SaveResult};

/// Saves the runtime config to `config.json` via [`Config::save_to`],
/// merging onto a file that was hand-edited (or edited by another instance)
/// since our last read or write.
///
/// Holds an `Option<PathBuf>` rather than a bare path: [`Config::default_path`]
/// itself returns `None` when `%APPDATA%` is unset, and a store built from that
/// must still exist and answer every save with [`SaveResult::Failed`] instead
/// of panicking or guessing a path.
///
/// Change detection is by file identity (length + modified time), not
/// content hashing: cheap to stat, and any edit that matters for merging
/// also changes at least one of the two.
pub struct WindowsConfigStore {
    path: Option<PathBuf>,
    /// (len, modified) of the file as of our last read or write.
    last_identity: Option<(u64, SystemTime)>,
    /// Set by a merge, cleared by a direct write: the file holds an edit the
    /// runtime config never took over, so a direct write would delete it.
    file_ahead: bool,
}

impl WindowsConfigStore {
    /// Creates a store that saves to `path`; `None` makes every save fail.
    ///
    /// Captures the current identity of the file at `path` (if any) so the
    /// first save can detect edits made after startup rather than treating
    /// the already-loaded-from file as "changed".
    #[must_use]
    pub fn new(path: Option<PathBuf>) -> Self {
        let last_identity = path.as_deref().and_then(Self::identity);
        Self {
            path,
            last_identity,
            file_ahead: false,
        }
    }

    /// Reads `(len, modified)` for `path`, or `None` if it can't be stat'd
    /// (missing, permissions, or a filesystem that doesn't report mtimes).
    /// Used to refresh the baseline after a write we just performed
    /// ourselves, where a stat failure just means "no baseline to compare
    /// against next time" rather than a change-detection decision.
    fn identity(path: &Path) -> Option<(u64, SystemTime)> {
        Self::identity_checked(path).ok().flatten()
    }

    /// Like [`Self::identity`], but distinguishes a missing file (`Ok(None)`)
    /// from a stat that failed for some other reason (`Err`) — permissions,
    /// a locked file, or any other I/O error. Change detection needs that
    /// distinction: a transient stat failure on a file that does exist must
    /// not be read the same as "the file is gone, nothing to conflict with".
    fn identity_checked(path: &Path) -> std::io::Result<Option<(u64, SystemTime)>> {
        match std::fs::metadata(path) {
            Ok(meta) => Ok(Some((meta.len(), meta.modified()?))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Writes `config` in full and refreshes the identity baseline.
    fn write_direct(&mut self, path: &Path, config: &Config) -> SaveResult {
        match config.save_to(path) {
            Ok(()) => {
                // The baseline is re-stat'ed after the rename, not taken from
                // the written data: an external edit landing in that window
                // would be recorded as our own write and
                // silently overwritten by the next save. Accepted — closing
                // it needs the renamed file's own handle, which `save_to`'s
                // tmp+rename path does not expose.
                self.last_identity = Self::identity(path);
                self.file_ahead = false;
                SaveResult::Saved
            }
            Err(e) => {
                // The controller is the handling point and logs `Failed`
                // results at error level; this line only keeps the
                // store-side timeline visible.
                log::debug!(error:% = e; "Failed to save config");
                SaveResult::Failed(e.to_string())
            }
        }
    }
}

impl ConfigStore for WindowsConfigStore {
    fn save(&mut self, config: &Config, dirty: &SettingsDirty, force: bool) -> SaveResult {
        let Some(path) = self.path.clone() else {
            // The controller is the handling point and logs `Failed`
            // results at error level; this line only keeps the
            // store-side timeline visible.
            log::debug!("No config path available (APPDATA unset?); cannot save settings");
            return SaveResult::Failed("no config path available".to_string());
        };

        // A stat failure on a file we have a baseline for is treated as a
        // possible external change rather than "unchanged": collapsing it
        // to "unchanged" would let a transient stat error (permissions, a
        // momentary lock) fall through to a full overwrite of a file that
        // may have just been hand-edited. A genuine NotFound (the file was
        // deleted) is not a stat failure in that sense and keeps the direct
        // write behavior below.
        let must_merge = match (self.last_identity, Self::identity_checked(&path)) {
            (Some(_), Err(e)) => {
                log::warn!(error:% = e; "Failed to stat config file for change detection; treating as possibly externally changed");
                true
            }
            (_, Ok(None)) => false,
            (Some(last), Ok(Some(current))) => last != current || self.file_ahead,
            (None, _) => self.file_ahead,
        };

        if !must_merge {
            return self.write_direct(&path, config);
        }

        // The file may hold something the runtime config does not. Re-read it
        // with a raw parse (not the loader's default-substitution/repair path
        // — a file that only parses after repair counts as unparseable here,
        // since we must not silently discard whatever made it need repair) and
        // merge only our dirty fields onto it, so a concurrent hand-edit of an
        // untouched field survives.
        match std::fs::read_to_string(&path) {
            Ok(contents) => match serde_json::from_str::<Config>(&contents) {
                Ok(mut disk_config) => {
                    config.overlay_dirty(&mut disk_config, dirty);
                    match disk_config.save_to(&path) {
                        Ok(()) => {
                            self.last_identity = Self::identity(&path);
                            self.file_ahead = true;
                            log::debug!("Merged settings save onto externally edited config");
                            SaveResult::Saved
                        }
                        Err(e) => {
                            // The controller is the handling point and logs
                            // `Failed` results at error level; this line only
                            // keeps the store-side timeline visible.
                            log::debug!(error:% = e; "Failed to save merged config");
                            SaveResult::Failed(e.to_string())
                        }
                    }
                }
                Err(_) if force => {
                    log::debug!(
                        "Externally edited config no longer parses; forcing overwrite on close"
                    );
                    self.write_direct(&path, config)
                }
                Err(_) => {
                    log::debug!("Externally edited config no longer parses; deferring save");
                    SaveResult::Deferred(
                        "config.json changed on disk and does not parse".to_string(),
                    )
                }
            },
            Err(e) => {
                // The controller is the handling point and logs `Failed`
                // results at error level; this line only keeps the
                // store-side timeline visible.
                log::debug!(error:% = e; "Failed to read config for merge");
                SaveResult::Failed(e.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::FILE_WITH_UNKNOWN_KEYS;
    use std::fs;

    /// A unique temp path per test (and per process), so parallel test runs
    /// never collide on the same file.
    fn unique_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("dbh-store-{}-{label}.json", std::process::id()))
    }

    #[test]
    fn merge_preserves_external_edit_of_untouched_field() {
        let path = unique_path("merge-preserve");
        let _ = fs::remove_file(&path);

        let default_config = Config::default();
        fs::write(
            &path,
            serde_json::to_string_pretty(&default_config).expect("serialize default"),
        )
        .expect("write initial config");

        let mut store = WindowsConfigStore::new(Some(path.clone()));
        assert_eq!(
            store.save(&default_config, &SettingsDirty::default(), false),
            SaveResult::Saved,
            "baseline save should write through unchanged"
        );

        // Externally rewrite the file: default config but with a changed
        // field we never touch ourselves.
        let mut external_config = Config::default();
        external_config.refresh.periodic_seconds = 300;
        fs::write(
            &path,
            serde_json::to_string_pretty(&external_config).expect("serialize external"),
        )
        .expect("write external edit");

        let mut ours = Config::default();
        ours.brightness.step_percent = 9;
        let dirty = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };

        let result = store.save(&ours, &dirty, false);
        assert_eq!(result, SaveResult::Saved);

        let contents = fs::read_to_string(&path).expect("read merged config");
        let saved: Config = serde_json::from_str(&contents).expect("parse merged config");
        assert_eq!(saved.brightness.step_percent, 9, "our dirty field applied");
        assert_eq!(
            saved.refresh.periodic_seconds, 300,
            "external edit of an untouched field preserved"
        );

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn unparseable_external_file_defers_then_forces() {
        let path = unique_path("unparseable");
        let _ = fs::remove_file(&path);

        let default_config = Config::default();
        fs::write(
            &path,
            serde_json::to_string_pretty(&default_config).expect("serialize default"),
        )
        .expect("write initial config");

        let mut store = WindowsConfigStore::new(Some(path.clone()));
        assert_eq!(
            store.save(&default_config, &SettingsDirty::default(), false),
            SaveResult::Saved,
            "baseline save should write through unchanged"
        );

        fs::write(&path, "{ not json").expect("write unparseable external edit");

        let mut ours = Config::default();
        ours.brightness.step_percent = 12;
        let dirty = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };

        match store.save(&ours, &dirty, false) {
            SaveResult::Deferred(_) => {}
            other => panic!("expected Deferred, got {other:?}"),
        }
        let contents = fs::read_to_string(&path).expect("read after deferred save");
        assert_eq!(
            contents, "{ not json",
            "deferred save must leave the unparseable file untouched"
        );

        let result = store.save(&ours, &dirty, true);
        assert_eq!(result, SaveResult::Saved, "forced save must overwrite");
        let contents = fs::read_to_string(&path).expect("read after forced save");
        let saved: Config = serde_json::from_str(&contents).expect("forced save must parse");
        assert_eq!(saved.brightness.step_percent, 12);

        let _ = fs::remove_file(&path);
    }

    /// [`FILE_WITH_UNKNOWN_KEYS`] with the step changed to 9 and nothing
    /// else touched: what a save of that one setting has to leave on disk.
    fn fixture_with_step_9() -> serde_json::Value {
        let mut expected: serde_json::Value =
            serde_json::from_str(FILE_WITH_UNKNOWN_KEYS).expect("parse fixture");
        expected["brightness"]["step_percent"] = 9.into();
        expected
    }

    /// A store over a file holding the default config, as after a start.
    fn store_over_defaults(label: &str) -> (PathBuf, WindowsConfigStore) {
        let path = unique_path(label);
        fs::write(
            &path,
            serde_json::to_string_pretty(&Config::default()).expect("serialize default"),
        )
        .expect("write initial config");
        let store = WindowsConfigStore::new(Some(path.clone()));
        (path, store)
    }

    fn read_value(path: &Path) -> serde_json::Value {
        let contents = fs::read_to_string(path).expect("read saved config");
        serde_json::from_str(&contents).expect("parse saved config")
    }

    #[test]
    fn a_direct_save_keeps_every_unknown_key_and_adds_no_nulls() {
        let path = unique_path("unknown-direct");
        fs::write(&path, FILE_WITH_UNKNOWN_KEYS).expect("write config");
        let (mut ours, _) = Config::load_from(&path).expect("load config");
        let mut store = WindowsConfigStore::new(Some(path.clone()));

        ours.brightness.step_percent = 9;
        let dirty = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };
        assert_eq!(store.save(&ours, &dirty, false), SaveResult::Saved);

        assert_eq!(read_value(&path), fixture_with_step_9());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_merge_save_keeps_every_unknown_key_of_the_edited_file() {
        let path = unique_path("unknown-merge");
        fs::write(
            &path,
            serde_json::to_string_pretty(&Config::default()).expect("serialize default"),
        )
        .expect("write initial config");
        let mut store = WindowsConfigStore::new(Some(path.clone()));

        // The hand edit lands while the app runs with a config that has none
        // of these keys; a direct write would lose all of them.
        fs::write(&path, FILE_WITH_UNKNOWN_KEYS).expect("write external edit");

        let mut ours = Config::default();
        ours.brightness.step_percent = 9;
        let dirty = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };
        assert_eq!(store.save(&ours, &dirty, false), SaveResult::Saved);

        assert_eq!(read_value(&path), fixture_with_step_9());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_hand_edit_survives_every_later_save_not_only_the_first() {
        let (path, mut store) = store_over_defaults("merge-twice");

        // Beside its unknown keys and `monitors` entry, the edit moves one
        // known field.
        let mut on_disk: serde_json::Value =
            serde_json::from_str(FILE_WITH_UNKNOWN_KEYS).expect("parse fixture");
        on_disk["refresh"]["periodic_seconds"] = 300.into();
        fs::write(&path, on_disk.to_string()).expect("write external edit");

        let mut ours = Config::default();
        ours.brightness.step_percent = 9;
        let step = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };
        assert_eq!(store.save(&ours, &step, false), SaveResult::Saved);
        on_disk["brightness"]["step_percent"] = 9.into();
        assert_eq!(read_value(&path), on_disk, "after the first save");

        ours.osd.timeout_ms = 2000;
        let timeout = SettingsDirty {
            osd_timeout_ms: true,
            ..Default::default()
        };
        assert_eq!(store.save(&ours, &timeout, false), SaveResult::Saved);
        on_disk["osd"]["timeout_ms"] = 2000.into();
        assert_eq!(read_value(&path), on_disk, "after the second save");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_file_deleted_after_a_merge_is_written_afresh() {
        let (path, mut store) = store_over_defaults("deleted-after-merge");
        fs::write(&path, FILE_WITH_UNKNOWN_KEYS).expect("write external edit");

        let mut ours = Config::default();
        ours.brightness.step_percent = 9;
        let dirty = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };
        assert_eq!(store.save(&ours, &dirty, false), SaveResult::Saved);
        assert_eq!(read_value(&path), fixture_with_step_9(), "merged");

        fs::remove_file(&path).expect("delete the merged file");
        ours.brightness.step_percent = 12;
        assert_eq!(store.save(&ours, &dirty, false), SaveResult::Saved);
        let mut expected = serde_json::to_value(Config::default()).expect("serialize default");
        expected["brightness"]["step_percent"] = 12.into();
        assert_eq!(read_value(&path), expected, "written in full");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_backup_restored_with_its_old_timestamp_counts_as_an_edit() {
        let (path, mut store) = store_over_defaults("restored-backup");
        let backup = fs::read_to_string(&path).expect("read backup");
        let backup_time = fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .expect("stat backup");
        fs::write(&path, FILE_WITH_UNKNOWN_KEYS).expect("write external edit");

        let mut ours = Config::default();
        ours.brightness.step_percent = 9;
        let step = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };
        assert_eq!(store.save(&ours, &step, false), SaveResult::Saved);

        // Same length and time as when the store first saw the file.
        fs::write(&path, &backup).expect("restore backup");
        fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(backup_time))
            .expect("restore the backup's timestamp");

        ours.osd.timeout_ms = 2000;
        let timeout = SettingsDirty {
            osd_timeout_ms: true,
            ..Default::default()
        };
        assert_eq!(store.save(&ours, &timeout, false), SaveResult::Saved);
        let mut expected: serde_json::Value = serde_json::from_str(&backup).expect("parse backup");
        expected["osd"]["timeout_ms"] = 2000.into();
        assert_eq!(read_value(&path), expected);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn unchanged_file_saves_directly() {
        let path = unique_path("unchanged");
        let _ = fs::remove_file(&path);

        let default_config = Config::default();
        fs::write(
            &path,
            serde_json::to_string_pretty(&default_config).expect("serialize default"),
        )
        .expect("write initial config");

        let mut store = WindowsConfigStore::new(Some(path.clone()));

        let mut ours = Config::default();
        ours.brightness.step_percent = 7;
        let dirty = SettingsDirty {
            step_percent: true,
            ..Default::default()
        };

        let result = store.save(&ours, &dirty, false);
        assert_eq!(result, SaveResult::Saved);

        let contents = fs::read_to_string(&path).expect("read after save");
        let expected =
            serde_json::to_string_pretty(&ours).expect("serialize expected direct write");
        assert_eq!(contents, expected);

        let _ = fs::remove_file(&path);
    }
}
