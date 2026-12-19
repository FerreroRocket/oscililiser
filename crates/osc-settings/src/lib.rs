//! Phase 11 contract: layered user settings and the visualiser-host interface.
//!
//! **Layering.**
//! - The shipped `config/default.toml` ([`osc_core::config::DEFAULT_TOML`]) holds every key.
//! - The user's settings file holds *only the keys they changed* and is merged on top at the TOML-value level.
//!   The merge is a deep merge of tables; arrays and scalars are replaced whole.
//! - The result must deserialize into [`Config`] and pass [`Config::validate`]. A user file that fails is
//!   reported, never silently ignored.
//!
//! **Where the user file lives.**
//! - Windows: `%APPDATA%\oscililiser\settings.toml`.
//! - Elsewhere: `$XDG_CONFIG_HOME/oscililiser/settings.toml`, or `~/.config/...`.
//! - A legacy `oscililiser.toml` beside the exe or in the working directory is imported once if the settings file doesn't exist.
//!
//! **Flow.**
//! - The control panel ([`osc-panel`]) edits a [`Store`] and saves it.
//! - The running visualiser watches the file (notify) and applies changes live.
//! - Keys whose [`Setting::restart`] is true (FFT sizes, devices, display mode, sync-out) restart the visualiser through [`Host`].
//!
//! **Safety (CLAUDE.md rule 6).**
//! - Every value goes through [`Config::validate`].
//! - The flash limiter's sanitising still applies at runtime.
//! - Settings can make flashes *safer* (strobe off, fewer per second) but can never lift the hard caps.

#![forbid(unsafe_code)]

use osc_core::Config;
use std::path::{Path, PathBuf};

/// One tunable key from `config/default.toml`, for the advanced panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    /// Dotted path, e.g. `"analysis.impact.min_contrast_db"`.
    pub path: String,
    /// The table it lives in, e.g. `"analysis.impact"` (`""` for top level).
    pub section: String,
    /// The key name, e.g. `"min_contrast_db"`.
    pub key: String,
    /// Its shipped default.
    pub default: toml::Value,
    /// Help text: the key's trailing `#` comment, plus comment lines directly above it, in `default.toml`.
    pub help: String,
    /// The section's own comment (the text after `#` on its `[header]` line, or lines above it).
    pub section_help: String,
    /// True if a change needs the visualiser restarted (analysis sizes, devices, display mode, sync-out).
    /// Everything else applies live.
    pub restart: bool,
}

/// Every key in `config/default.toml`, in file order. Arrays-of-tables such as `analysis.tempo.priors`
/// appear as one `Setting` whose value is the whole array.
pub fn schema() -> &'static [Setting] {
    todo!("Phase 11 settings agent")
}

/// Merge `user_toml` over the defaults, deserialize and validate.
pub fn layered(user_toml: &str) -> Result<Config, String> {
    let _ = user_toml;
    todo!("Phase 11 settings agent")
}

/// The user's settings: only the overridden keys, plus where they are saved.
#[derive(Debug, Clone)]
pub struct Store {
    user: toml::Table,
    path: PathBuf,
}

impl Store {
    /// Open the settings file at its standard location (see the module docs), importing a legacy
    /// `oscililiser.toml` the first time. A missing file is an empty store; a broken one is an error.
    pub fn open_default() -> Result<Store, String> {
        todo!("Phase 11 settings agent")
    }

    /// Open (or start empty at) a given path. For tests and `--settings <file>`.
    pub fn open(path: &Path) -> Result<Store, String> {
        let _ = path;
        todo!("Phase 11 settings agent")
    }

    /// Where this store saves.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The effective value at `path`: the user's if overridden, else the default. `None` if no such key.
    pub fn get(&self, path: &str) -> Option<toml::Value> {
        let _ = (path, &self.user);
        todo!("Phase 11 settings agent")
    }

    /// Whether the user has overridden `path`.
    pub fn is_overridden(&self, path: &str) -> bool {
        let _ = path;
        todo!("Phase 11 settings agent")
    }

    /// Set `path` to `value`, after checking that the type matches the default's and that the whole layered
    /// config still validates. On error nothing changes. Setting a key back to its default removes the override.
    pub fn set(&mut self, path: &str, value: toml::Value) -> Result<(), String> {
        let _ = (path, value);
        todo!("Phase 11 settings agent")
    }

    /// Remove the override at `path` (back to default).
    pub fn reset(&mut self, path: &str) {
        let _ = path;
        todo!("Phase 11 settings agent")
    }

    /// Remove every override.
    pub fn reset_all(&mut self) {
        todo!("Phase 11 settings agent")
    }

    /// The effective, validated config.
    pub fn config(&self) -> Config {
        todo!("Phase 11 settings agent")
    }

    /// Write the overrides to [`Store::path`] atomically (temp file + rename), creating the folder.
    pub fn save(&self) -> Result<(), String> {
        todo!("Phase 11 settings agent")
    }

    /// Re-read the file if it changed on disk. Returns whether anything changed. A broken file is an error,
    /// and the store keeps its previous contents.
    pub fn reload(&mut self) -> Result<bool, String> {
        todo!("Phase 11 settings agent")
    }
}

/// What the visualiser is doing, as shown in the panel's status bar.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostStatus {
    /// A visualiser process is running.
    pub running: bool,
    /// The mode it runs in, e.g. `"fullscreen"`, `"edge"`, `"windowed"`, plus `" + sync-out"`.
    pub mode: String,
    /// The latest one-line message from it, e.g. `"capturing CABLE Output @ 48 kHz"` or an error.
    pub message: String,
}

/// The panel's handle on the visualiser. Implemented by osc-app, which spawns the visualiser as a child
/// process (`osc-app --visualise`) that reads the same settings file and applies live changes itself.
pub trait Host {
    /// Start the visualiser with the current saved settings (no-op if running).
    fn start(&mut self);
    /// Stop it.
    fn stop(&mut self);
    /// Stop and start, e.g. after a `restart` setting changed.
    fn restart(&mut self) {
        self.stop();
        self.start();
    }
    /// Current status (cheap; called every panel frame).
    fn status(&mut self) -> HostStatus;
    /// Audio device names: (outputs, inputs), for the device pickers.
    fn devices(&mut self) -> (Vec<String>, Vec<String>);
}
