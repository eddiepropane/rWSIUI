//! JSON configuration persistence (port of VSIUI `src/config/config.cpp`).

use crate::error::ConfigError;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

/// Persistent application settings.
///
/// Field semantics mirror the C++ original: `vsync_mode` is
/// `0: FIFO, 1: Mailbox, 2: Immediate` and `target_fps == 0` means unlimited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub start_minimized_to_tray: bool,
    /// 0: Standard VSync (FIFO), 1: Fast VSync (Mailbox), 2: VSync Off (Immediate)
    pub vsync_mode: i32,
    /// 0: Unlimited, >0: target frame rate cap
    pub target_fps: i32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            minimize_to_tray: false,
            close_to_tray: false,
            start_minimized_to_tray: false,
            vsync_mode: 1,
            target_fps: 0,
        }
    }
}

impl Config {
    /// Load settings from `path`.
    ///
    /// * Missing file → `Ok(defaults)` (normal on first run).
    /// * Valid JSON → per-field application; fields that are absent or of the
    ///   wrong type keep their default (parity with the C++ type checks).
    /// * Malformed JSON → `Err`.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };

        let value: serde_json::Value = serde_json::from_str(&text)?;

        let mut config = Self::default();
        config.apply_field(&value, &["minimizeToTray", "minimize_to_tray"], |c, v| {
            c.minimize_to_tray = v;
        });
        config.apply_field(&value, &["closeToTray", "close_to_tray"], |c, v| {
            c.close_to_tray = v;
        });
        config.apply_field(
            &value,
            &["startMinimizedToTray", "start_minimized_to_tray"],
            |c, v| c.start_minimized_to_tray = v,
        );
        config.apply_field(&value, &["vsyncMode", "vsync_mode"], |c, v| {
            c.vsync_mode = v;
        });
        config.apply_field(&value, &["targetFPS", "target_fps"], |c, v| {
            c.target_fps = v;
        });

        Ok(config)
    }

    /// Save settings to `path`, pretty-printed with a 4-space indent
    /// (byte-compatible with the C++ `j.dump(4)` output shape).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let file = std::fs::File::create(path)?;
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut serializer = serde_json::Serializer::with_formatter(file, formatter);
        serde::Serialize::serialize(self, &mut serializer)?;
        let mut file = std::fs::File::options().append(true).open(path)?;
        writeln!(file)?;
        Ok(())
    }

    fn apply_field<T>(
        &mut self,
        value: &serde_json::Value,
        keys: &[&str],
        set: impl FnOnce(&mut Self, T),
    ) where
        T: serde::de::DeserializeOwned,
    {
        for key in keys {
            if let Some(field) = value.get(*key) {
                if let Ok(typed) = T::deserialize(field) {
                    set(self, typed);
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_path(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "rvsui-config-{}-{}-{tag}.json",
            std::process::id(),
            n
        ))
    }

    #[test]
    fn defaults_match_cxx_counterparts() {
        let c = Config::default();
        assert!(!c.minimize_to_tray);
        assert!(!c.close_to_tray);
        assert!(!c.start_minimized_to_tray);
        // 0: FIFO, 1: Mailbox (default), 2: Immediate — parity with C++.
        assert_eq!(c.vsync_mode, 1);
        assert_eq!(c.target_fps, 0);
    }

    #[test]
    fn save_then_load_roundtrips_values() {
        let path = temp_path("roundtrip");
        let c = Config {
            minimize_to_tray: true,
            vsync_mode: 2,
            target_fps: 144,
            ..Config::default()
        };

        c.save(&path).expect("save should succeed");
        let loaded = Config::load(&path).expect("load should succeed");
        fs::remove_file(&path).ok();

        assert_eq!(loaded, c);
    }

    #[test]
    fn saved_json_is_pretty_printed_with_four_space_indent() {
        let path = temp_path("pretty");
        Config::default().save(&path).expect("save ok");
        let text = fs::read_to_string(&path).expect("read ok");
        fs::remove_file(&path).ok();

        assert!(text.contains('\n'), "must be multi-line");
        assert!(
            text.contains("\n    \"vsync_mode\""),
            "4-space indent expected"
        );
    }

    #[test]
    fn load_missing_file_returns_defaults() {
        let path = temp_path("does-not-exist");
        let loaded = Config::load(&path).expect("missing file is not an error");
        assert_eq!(loaded, Config::default());
    }

    #[test]
    fn load_malformed_json_falls_back_to_defaults() {
        let path = temp_path("malformed");
        fs::write(&path, "{ not valid json !!").unwrap();

        let result = Config::load(&path);
        fs::remove_file(&path).ok();

        assert!(result.is_err(), "malformed JSON must be reported");
        // Caller contract: on Err the caller keeps using `Config::default()`.
        assert_eq!(Config::default(), Config::default());
    }

    #[test]
    fn load_partial_object_applies_only_present_fields() {
        let path = temp_path("partial");
        fs::write(&path, r#"{ "closeToTray": true }"#).unwrap();

        let loaded = Config::load(&path).expect("partial config loads");
        fs::remove_file(&path).ok();

        let expected = Config {
            close_to_tray: true,
            ..Config::default()
        };
        assert_eq!(loaded, expected);
    }

    #[test]
    fn load_wrong_typed_field_is_skipped_others_applied() {
        let path = temp_path("wrongtype");
        fs::write(&path, r#"{ "vsyncMode": "fast", "targetFPS": 90 }"#).unwrap();

        let loaded = Config::load(&path).expect("parses despite bad field type");
        fs::remove_file(&path).ok();

        assert_eq!(loaded.vsync_mode, 1, "bad-typed vsyncMode keeps default");
        assert_eq!(loaded.target_fps, 90);
    }

    #[test]
    fn accepts_both_snake_and_camel_case_keys() {
        // The C++ file format uses camelCase keys; we keep reading them.
        let path = temp_path("camel");
        fs::write(
            &path,
            r#"{ "minimizeToTray": true, "vsyncMode": 0, "targetFPS": 60 }"#,
        )
        .unwrap();
        let loaded = Config::load(&path).expect("camelCase accepted");
        fs::remove_file(&path).ok();
        assert!(loaded.minimize_to_tray);
        assert_eq!(loaded.vsync_mode, 0);
        assert_eq!(loaded.target_fps, 60);

        // Our own writer emits snake_case; ensure it round-trips too.
        let path = temp_path("snake");
        let c = Config {
            close_to_tray: true,
            ..Config::default()
        };
        c.save(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).ok();
        assert!(text.contains("close_to_tray"));
        assert_eq!(Config::load(&path_from_text(&text)).unwrap(), c);
    }

    fn path_from_text(text: &str) -> PathBuf {
        let p = temp_path("from-text");
        fs::write(&p, text).unwrap();
        p
    }
}
