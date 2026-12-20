//! The panel's view of the settings: a small trait over [`osc_settings::Store`] so the UI can be
//! driven by the real store in the app and by [`crate::mock::MockStore`] in tests and screenshots.

use osc_settings::{Setting, Store};

/// Everything the panel needs from a settings store.
pub trait Settings {
    /// Every key, in `default.toml` order.
    fn schema(&self) -> &[Setting];
    /// The effective value (override or default).
    fn get(&self, path: &str) -> Option<toml::Value>;
    /// Whether the user overrode `path`.
    fn is_overridden(&self, path: &str) -> bool;
    /// Type-check, validate and apply. On error nothing changes.
    fn set(&mut self, path: &str, value: toml::Value) -> Result<(), String>;
    /// Back to the default.
    fn reset(&mut self, path: &str);
    /// Every key back to its default.
    fn reset_all(&mut self);
    /// Persist the overrides.
    fn save(&self) -> Result<(), String>;
    /// Where the overrides are saved, for the status bar.
    fn location(&self) -> String;
}

impl Settings for Store {
    fn schema(&self) -> &[Setting] {
        osc_settings::schema()
    }
    fn get(&self, path: &str) -> Option<toml::Value> {
        Store::get(self, path)
    }
    fn is_overridden(&self, path: &str) -> bool {
        Store::is_overridden(self, path)
    }
    fn set(&mut self, path: &str, value: toml::Value) -> Result<(), String> {
        Store::set(self, path, value)
    }
    fn reset(&mut self, path: &str) {
        Store::reset(self, path)
    }
    fn reset_all(&mut self) {
        Store::reset_all(self)
    }
    fn save(&self) -> Result<(), String> {
        Store::save(self)
    }
    fn location(&self) -> String {
        self.path().display().to_string()
    }
}

/// Convenience getters with defaults for the Simple tab.
pub trait SettingsExt: Settings {
    fn f64_at(&self, path: &str) -> f64 {
        match self.get(path) {
            Some(toml::Value::Float(f)) => f,
            Some(toml::Value::Integer(i)) => i as f64,
            _ => 0.0,
        }
    }
    fn i64_at(&self, path: &str) -> i64 {
        match self.get(path) {
            Some(toml::Value::Integer(i)) => i,
            Some(toml::Value::Float(f)) => f.round() as i64,
            _ => 0,
        }
    }
    fn bool_at(&self, path: &str) -> bool {
        matches!(self.get(path), Some(toml::Value::Boolean(true)))
    }
    fn str_at(&self, path: &str) -> String {
        match self.get(path) {
            Some(toml::Value::String(s)) => s,
            _ => String::new(),
        }
    }
    /// The shipped default at `path`.
    fn default_of(&self, path: &str) -> Option<toml::Value> {
        self.schema()
            .iter()
            .find(|s| s.path == path)
            .map(|s| s.default.clone())
    }
    fn default_f64(&self, path: &str) -> f64 {
        match self.default_of(path) {
            Some(toml::Value::Float(f)) => f,
            Some(toml::Value::Integer(i)) => i as f64,
            _ => 0.0,
        }
    }
    fn setting(&self, path: &str) -> Option<&Setting> {
        self.schema().iter().find(|s| s.path == path)
    }
}

impl<T: Settings + ?Sized> SettingsExt for T {}
