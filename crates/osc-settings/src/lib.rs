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

mod schema;

pub use schema::needs_restart;

use osc_core::Config;
use osc_core::color::ColorPreset;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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

/// The shipped defaults as a TOML table.
fn defaults() -> &'static toml::Table {
    static D: OnceLock<toml::Table> = OnceLock::new();
    D.get_or_init(|| {
        osc_core::config::DEFAULT_TOML
            .parse::<toml::Table>()
            .expect("config/default.toml parses")
    })
}

/// Every key in `config/default.toml`, in file order. Arrays-of-tables such as `analysis.tempo.priors`
/// appear as one `Setting` whose value is the whole array.
pub fn schema() -> &'static [Setting] {
    static S: OnceLock<Vec<Setting>> = OnceLock::new();
    S.get_or_init(|| {
        schema::parse(osc_core::config::DEFAULT_TOML, defaults())
            .expect("config/default.toml comments parse")
    })
}

/// The schema entry for `path`, if any. (Additive to the Phase 11 contract.)
pub fn setting(path: &str) -> Option<&'static Setting> {
    schema().iter().find(|s| s.path == path)
}

/// The settings whose effective values differ between two configs, in schema order. The visualiser uses
/// this to decide what to apply live and what needs a restart. (Additive to the Phase 11 contract.)
pub fn changed(old: &Config, new: &Config) -> Vec<&'static Setting> {
    let (Ok(toml::Value::Table(a)), Ok(toml::Value::Table(b))) =
        (toml::Value::try_from(old), toml::Value::try_from(new))
    else {
        return Vec::new();
    };
    let mut out: Vec<&'static Setting> = schema()
        .iter()
        .filter(|s| schema::lookup(&a, &s.path) != schema::lookup(&b, &s.path))
        .collect();
    if old.color.presets != new.color.presets {
        out.push(presets_setting());
    }
    out
}

/// Phase 13: the pseudo-setting `color.presets` that [`changed`] reports when any custom colour preset
/// differs. Presets are dynamic keys (`color.presets.<name>`), so they aren't in [`schema`]; they apply live.
pub fn presets_setting() -> &'static Setting {
    static S: OnceLock<Setting> = OnceLock::new();
    S.get_or_init(|| Setting {
        path: PRESETS.to_owned(),
        section: "color".to_owned(),
        key: "presets".to_owned(),
        default: toml::Value::Table(toml::Table::new()),
        help: "Custom colour presets (made in the control panel's Colours tab).".to_owned(),
        section_help: String::new(),
        restart: false,
    })
}

/// Where custom presets live in the settings file.
pub const PRESETS: &str = "color.presets";
/// The active-preset key (a normal schema key).
pub const ACTIVE_PRESET: &str = "color.preset";

/// Whether `name` is a valid preset name: 1–32 letters, digits, `_` and `-`.
pub fn valid_preset_name(name: &str) -> bool {
    (1..=32).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A preset as a TOML value, with `f32` noise removed (`0.7`, not `0.699999988079071`).
fn preset_value(p: &ColorPreset) -> Result<toml::Value, String> {
    fn clean(v: &mut toml::Value) {
        match v {
            toml::Value::Float(f) => {
                let short = (*f as f32).to_string();
                if let Ok(x) = short.parse::<f64>() {
                    *f = x;
                }
            }
            toml::Value::Array(a) => a.iter_mut().for_each(clean),
            toml::Value::Table(t) => t.iter_mut().for_each(|(_, v)| clean(v)),
            _ => {}
        }
    }
    let mut v = toml::Value::try_from(p).map_err(|e| format!("preset: {e}"))?;
    clean(&mut v);
    Ok(v)
}

/// Deep-merge `over` into `base`: tables merge key by key, everything else is replaced whole.
fn merge(base: &mut toml::Table, over: &toml::Table) {
    for (k, v) in over {
        match (base.get_mut(k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

/// Defaults + `user`, deserialized and validated.
fn layer_table(user: &toml::Table) -> Result<Config, String> {
    let mut merged = defaults().clone();
    merge(&mut merged, user);
    let config: Config = toml::Value::Table(merged)
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string().trim().to_owned())?;
    config.validate()?;
    Ok(config)
}

/// Merge `user_toml` over the defaults, deserialize and validate.
pub fn layered(user_toml: &str) -> Result<Config, String> {
    let user: toml::Table = user_toml.parse().map_err(|e| format!("{e}"))?;
    layer_table(&user)
}

/// `value` converted to the default's type (integers are accepted for floats, also inside arrays),
/// or an error naming both types.
fn coerce(path: &str, default: &toml::Value, value: toml::Value) -> Result<toml::Value, String> {
    use toml::Value as V;
    let mismatch = |v: &V| {
        format!(
            "{path}: expected {}, got {}",
            default.type_str(),
            v.type_str()
        )
    };
    match (default, value) {
        (V::Float(_), V::Integer(i)) => Ok(V::Float(i as f64)),
        (V::Array(d), V::Array(items)) => match d.first() {
            // Arrays of tables are type-checked by deserialization.
            None | Some(V::Table(_)) => {
                if items.iter().all(|x| x.is_table()) || d.is_empty() {
                    Ok(V::Array(items))
                } else {
                    Err(format!("{path}: expected an array of tables"))
                }
            }
            Some(first) => items
                .into_iter()
                .map(|x| coerce(path, first, x))
                .collect::<Result<Vec<_>, _>>()
                .map(V::Array),
        },
        (d, v) if d.same_type(&v) => Ok(v),
        (_, v) => Err(mismatch(&v)),
    }
}

/// Insert `value` at a dotted path, creating tables.
fn insert_path(table: &mut toml::Table, path: &str, value: toml::Value) {
    match path.split_once('.') {
        None => {
            table.insert(path.to_owned(), value);
        }
        Some((head, rest)) => {
            let entry = table
                .entry(head.to_owned())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if !entry.is_table() {
                *entry = toml::Value::Table(toml::Table::new());
            }
            if let toml::Value::Table(t) = entry {
                insert_path(t, rest, value);
            }
        }
    }
}

/// Remove a dotted path and prune tables left empty. Returns whether something was removed.
fn remove_path(table: &mut toml::Table, path: &str) -> bool {
    match path.split_once('.') {
        None => table.remove(path).is_some(),
        Some((head, rest)) => {
            let Some(toml::Value::Table(t)) = table.get_mut(head) else {
                return false;
            };
            let removed = remove_path(t, rest);
            if t.is_empty() {
                table.remove(head);
            }
            removed
        }
    }
}

/// The keys of `full` that differ from the defaults (for importing a whole legacy config file).
fn diff_from(base: &toml::Table, full: &toml::Table) -> toml::Table {
    let mut out = toml::Table::new();
    for (k, v) in full {
        match (base.get(k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(f)) => {
                let d = diff_from(b, f);
                if !d.is_empty() {
                    out.insert(k.clone(), toml::Value::Table(d));
                }
            }
            (Some(b), _) if values_equal(b, v) => {}
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    out
}

/// Equality that treats `1` and `1.0` alike.
fn values_equal(a: &toml::Value, b: &toml::Value) -> bool {
    use toml::Value as V;
    match (a, b) {
        (V::Float(x), V::Integer(i)) | (V::Integer(i), V::Float(x)) => *x == *i as f64,
        (V::Array(x), V::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| values_equal(a, b))
        }
        (V::Table(x), V::Table(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, a)| y.get(k).is_some_and(|b| values_equal(a, b)))
        }
        _ => a == b,
    }
}

/// The standard settings file: `%APPDATA%\oscililiser\settings.toml` on Windows,
/// `$XDG_CONFIG_HOME/oscililiser/settings.toml` or `~/.config/oscililiser/settings.toml` elsewhere.
/// (Additive to the Phase 11 contract.)
pub fn default_path() -> Result<PathBuf, String> {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("APPDATA").ok_or("APPDATA is not set")?
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| var("HOME").map(|h| h.join(".config")))
            .ok_or("neither XDG_CONFIG_HOME nor HOME is set")?
    };
    Ok(base.join("oscililiser").join("settings.toml"))
}

/// Where a legacy `oscililiser.toml` may be: beside the exe, then the working directory.
fn legacy_candidates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("oscililiser.toml")))
        .into_iter()
        .collect();
    v.push(PathBuf::from("oscililiser.toml"));
    v
}

/// Settings that have since changed their name.
fn upgrade(user: &mut toml::Table) {
    let Some(toml::Value::Table(c)) = user.get_mut("cathedral") else {
        return;
    };
    // Full thrust over weight, when the mass couldn't be chosen.
    let power = c.remove("drone_power");
    if let Some(power) = power.and_then(|p| p.as_float().or(p.as_integer().map(|i| i as f64)))
        && !c.contains_key("drone_thrust_g")
    {
        let thrust = (power * 650.0).clamp(50.0, 5000.0);
        c.insert("drone_thrust_g".into(), thrust.into());
    }
}

/// Read and validate a settings file. Missing = empty.
fn read_user(path: &Path) -> Result<toml::Table, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(toml::Table::new()),
        Err(e) => return Err(format!("reading {}: {e}", path.display())),
    };
    let mut user: toml::Table = text
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    upgrade(&mut user);
    layer_table(&user).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(user)
}

const FILE_HEADER: &str = "\
# oscililiser settings: only the keys you changed. Everything else comes from the built-in defaults
# (config/default.toml). Edited by the control panel; the visualiser picks up changes live.

";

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
        Store::open_importing(&default_path()?, &legacy_candidates())
    }

    /// [`Store::open`], but if `path` doesn't exist, import the first valid file of `legacy` (a full or
    /// partial old-style config): its differences from the defaults become the overrides and are saved.
    /// (Additive to the Phase 11 contract; `open_default` uses it.)
    pub fn open_importing(path: &Path, legacy: &[PathBuf]) -> Result<Store, String> {
        if !path.exists() {
            for old in legacy.iter().filter(|p| p.is_file()) {
                match read_user(old) {
                    Ok(full) => {
                        let store = Store {
                            user: diff_from(defaults(), &full),
                            path: path.to_owned(),
                        };
                        store.save()?;
                        eprintln!(
                            "settings: imported {} into {}",
                            old.display(),
                            path.display()
                        );
                        return Ok(store);
                    }
                    Err(e) => eprintln!("settings: not importing {e}"),
                }
            }
        }
        Store::open(path)
    }

    /// Open (or start empty at) a given path. For tests and `--settings <file>`.
    pub fn open(path: &Path) -> Result<Store, String> {
        Ok(Store {
            user: read_user(path)?,
            path: path.to_owned(),
        })
    }

    /// Where this store saves.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The effective value at `path`: the user's if overridden, else the default. `None` if no such key.
    pub fn get(&self, path: &str) -> Option<toml::Value> {
        let default = schema::lookup(defaults(), path)?;
        Some(schema::lookup(&self.user, path).unwrap_or(default).clone())
    }

    /// Whether the user has overridden `path`.
    pub fn is_overridden(&self, path: &str) -> bool {
        schema::lookup(&self.user, path).is_some()
    }

    /// Set `path` to `value`, after checking that the type matches the default's and that the whole layered
    /// config still validates. On error nothing changes. Setting a key back to its default removes the override.
    pub fn set(&mut self, path: &str, value: toml::Value) -> Result<(), String> {
        let default =
            schema::lookup(defaults(), path).ok_or_else(|| format!("unknown key {path}"))?;
        if default.is_table() {
            return Err(format!("{path} is a section, not a key"));
        }
        let value = coerce(path, default, value)?;
        let mut user = self.user.clone();
        remove_path(&mut user, path);
        if !values_equal(default, &value) {
            insert_path(&mut user, path, value);
        }
        layer_table(&user)?;
        self.user = user;
        Ok(())
    }

    /// Remove the override at `path` (back to default).
    pub fn reset(&mut self, path: &str) {
        let mut user = self.user.clone();
        remove_path(&mut user, path);
        // Removing one override can't break validation unless keys depend on each other
        // (e.g. hop_size ≤ fft_size); then keep the store valid and leave it as it was.
        if layer_table(&user).is_ok() {
            self.user = user;
        }
    }

    // ------------------------------------------------------------------ Phase 13: colour presets
    // (Additive to the Phase 11 contract.) Presets are dynamic keys `color.presets.<name>`, outside the
    // schema, so `Store::set` doesn't take them; these do, with the same validate-or-nothing-changes rule.

    /// The user's custom preset names, sorted.
    pub fn presets(&self) -> Vec<String> {
        let mut v: Vec<String> = match schema::lookup(&self.user, PRESETS) {
            Some(toml::Value::Table(t)) => t.keys().cloned().collect(),
            _ => Vec::new(),
        };
        v.sort();
        v
    }

    /// One custom preset, if it exists.
    pub fn preset(&self, name: &str) -> Option<ColorPreset> {
        self.config().color.presets.get(name).cloned()
    }

    /// Create or replace preset `name`. The whole layered config must still deserialise and validate;
    /// on error nothing changes.
    pub fn set_preset(&mut self, name: &str, preset: &ColorPreset) -> Result<(), String> {
        if !valid_preset_name(name) {
            return Err(format!(
                "preset name {name:?}: use 1–32 letters, digits, _ or -"
            ));
        }
        let value = preset_value(preset)?;
        let mut user = self.user.clone();
        insert_path(&mut user, &format!("{PRESETS}.{name}"), value);
        layer_table(&user).map_err(|e| format!("preset {name}: {e}"))?;
        self.user = user;
        Ok(())
    }

    /// Rename a preset (and the active-preset key if it pointed at it).
    pub fn rename_preset(&mut self, from: &str, to: &str) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        let p = self
            .preset(from)
            .ok_or_else(|| format!("no preset named {from}"))?;
        if self.presets().iter().any(|n| n == to) {
            return Err(format!("a preset named {to} already exists"));
        }
        let before = self.user.clone();
        let r = (|| {
            self.set_preset(to, &p)?;
            if self.active_preset() == from {
                self.set(ACTIVE_PRESET, toml::Value::String(to.to_owned()))?;
            }
            self.remove_preset_raw(from)
        })();
        if r.is_err() {
            self.user = before;
        }
        r
    }

    /// Copy preset `from` to a new name `to`.
    pub fn duplicate_preset(&mut self, from: &str, to: &str) -> Result<(), String> {
        let p = self
            .preset(from)
            .ok_or_else(|| format!("no preset named {from}"))?;
        if self.presets().iter().any(|n| n == to) {
            return Err(format!("a preset named {to} already exists"));
        }
        self.set_preset(to, &p)
    }

    /// Delete a preset. Deleting the active one switches back to the built-in palette (`color.preset = ""`).
    pub fn delete_preset(&mut self, name: &str) -> Result<(), String> {
        if !self.presets().iter().any(|n| n == name) {
            return Err(format!("no preset named {name}"));
        }
        let before = self.user.clone();
        if self.active_preset() == name {
            remove_path(&mut self.user, ACTIVE_PRESET);
        }
        let r = self.remove_preset_raw(name);
        if r.is_err() {
            self.user = before;
        }
        r
    }

    /// The active preset name (`""` = built-in palette).
    pub fn active_preset(&self) -> String {
        match self.get(ACTIVE_PRESET) {
            Some(toml::Value::String(s)) => s,
            _ => String::new(),
        }
    }

    fn remove_preset_raw(&mut self, name: &str) -> Result<(), String> {
        let mut user = self.user.clone();
        if let Some(toml::Value::Table(t)) = user
            .get_mut("color")
            .and_then(|c| c.as_table_mut())
            .and_then(|c| c.get_mut("presets"))
        {
            t.remove(name);
        }
        // Prune `color.presets` / `color` if now empty.
        if let Some(toml::Value::Table(c)) = user.get_mut("color") {
            if c.get("presets")
                .and_then(|p| p.as_table())
                .is_some_and(|p| p.is_empty())
            {
                c.remove("presets");
            }
            if c.is_empty() {
                user.remove("color");
            }
        }
        layer_table(&user)?;
        self.user = user;
        Ok(())
    }

    /// Remove every override. Custom colour presets are the user's own work, not overrides of a default,
    /// so they are kept (the active preset goes back to the built-in palette).
    pub fn reset_all(&mut self) {
        let presets = schema::lookup(&self.user, PRESETS).cloned();
        self.user.clear();
        if let Some(p) = presets {
            insert_path(&mut self.user, PRESETS, p);
        }
    }

    /// The effective, validated config.
    pub fn config(&self) -> Config {
        layer_table(&self.user).expect("Store only holds validated overrides")
    }

    /// The overrides as TOML text (what [`Store::save`] writes). (Additive to the Phase 11 contract.)
    pub fn to_toml(&self) -> String {
        format!(
            "{FILE_HEADER}{}",
            toml::to_string(&self.user).unwrap_or_default()
        )
    }

    /// Write the overrides to [`Store::path`] atomically (temp file + rename), creating the folder.
    pub fn save(&self) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        let name = self
            .path
            .file_name()
            .ok_or_else(|| format!("{}: not a file path", self.path.display()))?;
        let mut tmp_name = name.to_owned();
        tmp_name.push(format!(".{}.tmp", std::process::id()));
        let tmp = dir.join(tmp_name);
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(self.to_toml().as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &self.path)
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("saving {}: {e}", self.path.display())
        })
    }

    /// Re-read the file if it changed on disk. Returns whether anything changed. A broken file is an error,
    /// and the store keeps its previous contents.
    pub fn reload(&mut self) -> Result<bool, String> {
        let user = read_user(&self.path)?;
        if values_equal(
            &toml::Value::Table(user.clone()),
            &toml::Value::Table(self.user.clone()),
        ) {
            return Ok(false);
        }
        self.user = user;
        Ok(true)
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
    /// Serial port names, for the DMX adapter picker.
    fn serial_ports(&mut self) -> Vec<String> {
        Vec::new()
    }

    // Phase 16: the Cathedral, the panel's second app (`osc-app --cathedral`), handled like the
    // visualiser. The two don't run together: starting one stops the other.

    /// Start the Cathedral (no-op if running).
    fn start_cathedral(&mut self) {}
    /// Stop it.
    fn stop_cathedral(&mut self) {}
    /// Stop and start it.
    fn restart_cathedral(&mut self) {
        self.stop_cathedral();
        self.start_cathedral();
    }
    /// The Cathedral's status (cheap; called every panel frame).
    fn cathedral_status(&mut self) -> HostStatus {
        HostStatus::default()
    }
}

#[cfg(test)]
mod tests;
