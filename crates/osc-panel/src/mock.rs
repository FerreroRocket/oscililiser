//! A stand-in settings store and host, for tests, screenshots and running the panel before
//! `osc-settings` is wired up. The schema is parsed from [`osc_core::config::DEFAULT_TOML`] with the same
//! rules the contract describes (trailing comment + comment lines above = help); `set` type-checks against the
//! default, merges, deserializes into [`osc_core::Config`] and validates, like the real store.

use crate::backend::Settings;
use osc_core::Config;
use osc_core::color::ColorPreset;
use osc_settings::{Host, HostStatus, Setting};
use std::collections::BTreeMap;

/// Parse a schema out of a `default.toml`-style document.
pub fn parse_schema(src: &str) -> Vec<Setting> {
    let root: toml::Table = src.parse().expect("default.toml parses");
    let mut out: Vec<Setting> = Vec::new();
    let mut section = String::new();
    let mut section_help = String::new();
    let mut pending: Vec<String> = Vec::new(); // comment lines directly above
    let mut in_array_table = false;
    let mut last_key: Option<usize> = None;

    for raw in src.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            pending.clear();
            last_key = None;
            continue;
        }
        if let Some(c) = trimmed.strip_prefix('#') {
            let c = c.trim();
            if line.starts_with(' ') {
                // Indented continuation of the previous key's comment.
                if let Some(i) = last_key {
                    out[i].help.push(' ');
                    out[i].help.push_str(c);
                }
            } else if !c.starts_with("----") {
                pending.push(c.to_string());
            }
            continue;
        }
        last_key = None;
        if trimmed.starts_with('[') {
            let array = trimmed.starts_with("[[");
            let close = if array { "]]" } else { "]" };
            let end = trimmed.find(close).unwrap_or(trimmed.len());
            let name = trimmed[if array { 2 } else { 1 }..end].trim().to_string();
            let trailing = comment_of(trimmed.get(end + close.len()..).unwrap_or(""));
            let help = join_help(&pending, &trailing);
            pending.clear();
            if array {
                in_array_table = true;
                if !out.iter().any(|s| s.path == name) {
                    let (sec, key) = split_path(&name);
                    out.push(Setting {
                        default: lookup(&root, &name).unwrap_or(toml::Value::Array(vec![])),
                        path: name.clone(),
                        section: sec,
                        key,
                        help,
                        section_help: section_help.clone(),
                        restart: is_restart(&name),
                    });
                }
            } else {
                in_array_table = false;
                section = name;
                section_help = help;
            }
            continue;
        }
        if in_array_table {
            continue;
        }
        let Some(eq) = trimmed.find('=') else {
            continue;
        };
        let key = trimmed[..eq].trim().to_string();
        let path = if section.is_empty() {
            key.clone()
        } else {
            format!("{section}.{key}")
        };
        let trailing = comment_of(value_tail(&trimmed[eq + 1..]));
        let help = join_help(&pending, &trailing);
        pending.clear();
        let Some(default) = lookup(&root, &path) else {
            continue;
        };
        out.push(Setting {
            restart: is_restart(&path),
            path,
            section: section.clone(),
            key,
            default,
            help,
            section_help: section_help.clone(),
        });
        last_key = Some(out.len() - 1);
    }
    out
}

/// The part of a `key = value  # comment` line after the value (quotes respected).
fn value_tail(s: &str) -> &str {
    let mut in_str = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_str = !in_str,
            '#' if !in_str => return &s[i..],
            _ => {}
        }
    }
    ""
}

fn comment_of(s: &str) -> String {
    s.trim()
        .strip_prefix('#')
        .map(|c| c.trim().to_string())
        .unwrap_or_default()
}

fn join_help(above: &[String], trailing: &str) -> String {
    let mut parts: Vec<&str> = above.iter().map(String::as_str).collect();
    if !trailing.is_empty() {
        parts.push(trailing);
    }
    parts.join(" ")
}

fn split_path(path: &str) -> (String, String) {
    match path.rsplit_once('.') {
        Some((s, k)) => (s.to_string(), k.to_string()),
        None => (String::new(), path.to_string()),
    }
}

/// Restart keys, per the contract: analysis sizes, devices, display mode, sync-out.
fn is_restart(path: &str) -> bool {
    path.starts_with("audio.sync_out.")
        || matches!(
            path,
            "audio.device"
                | "audio.capture_buffer_ms"
                | "analysis.fft_size"
                | "analysis.hop_size"
                | "analysis.bass_fft_size"
                | "analysis.bass_fft_every"
                | "analysis.band_edges_hz"
                | "display.mode"
                | "display.monitor"
                | "display.present_mode"
                | "display.frame_latency"
                | "display.edge.edges"
                | "cathedral.fullscreen"
        )
}

fn lookup(root: &toml::Table, path: &str) -> Option<toml::Value> {
    let mut parts = path.split('.');
    let mut cur = root.get(parts.next()?)?;
    for p in parts {
        cur = cur.as_table()?.get(p)?;
    }
    Some(cur.clone())
}

fn insert(root: &mut toml::Table, path: &str, value: toml::Value) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut cur = root;
    for p in &parts[..parts.len() - 1] {
        let entry = cur
            .entry((*p).to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        cur = entry.as_table_mut().expect("table along path");
    }
    cur.insert(parts[parts.len() - 1].to_string(), value);
}

fn same_type(a: &toml::Value, b: &toml::Value) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// In-memory store with the contract's semantics. Counts saves so tests can check the debounce.
#[derive(Debug, Clone)]
pub struct MockStore {
    schema: Vec<Setting>,
    user: BTreeMap<String, toml::Value>,
    defaults: toml::Table,
    presets: BTreeMap<String, ColorPreset>,
    /// How many times [`Settings::save`] was called.
    pub saves: std::cell::Cell<usize>,
}

impl Default for MockStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MockStore {
    pub fn new() -> Self {
        MockStore {
            schema: parse_schema(osc_core::config::DEFAULT_TOML),
            user: BTreeMap::new(),
            defaults: osc_core::config::DEFAULT_TOML
                .parse()
                .expect("default.toml parses"),
            presets: BTreeMap::new(),
            saves: std::cell::Cell::new(0),
        }
    }

    /// The overrides, as a flat map.
    pub fn overrides(&self) -> &BTreeMap<String, toml::Value> {
        &self.user
    }

    fn layered(&self, user: &BTreeMap<String, toml::Value>) -> Result<Config, String> {
        self.layered_with(user, &self.presets)
    }

    fn layered_with(
        &self,
        user: &BTreeMap<String, toml::Value>,
        presets: &BTreeMap<String, ColorPreset>,
    ) -> Result<Config, String> {
        let mut t = self.defaults.clone();
        for (p, v) in user {
            insert(&mut t, p, v.clone());
        }
        for (name, p) in presets {
            let v = toml::Value::try_from(p).map_err(|e| e.to_string())?;
            insert(&mut t, &format!("color.presets.{name}"), v);
        }
        let cfg: Config = toml::Value::Table(t)
            .try_into()
            .map_err(|e: toml::de::Error| e.message().to_string())?;
        cfg.validate()?;
        Ok(cfg)
    }
}

impl Settings for MockStore {
    fn schema(&self) -> &[Setting] {
        &self.schema
    }
    fn get(&self, path: &str) -> Option<toml::Value> {
        self.user.get(path).cloned().or_else(|| {
            self.schema
                .iter()
                .find(|s| s.path == path)
                .map(|s| s.default.clone())
        })
    }
    fn is_overridden(&self, path: &str) -> bool {
        self.user.contains_key(path)
    }
    fn set(&mut self, path: &str, value: toml::Value) -> Result<(), String> {
        let s = self
            .schema
            .iter()
            .find(|s| s.path == path)
            .ok_or_else(|| format!("unknown key {path}"))?;
        if !same_type(&s.default, &value) {
            return Err(format!(
                "{path}: expected {}, got {}",
                s.default.type_str(),
                value.type_str()
            ));
        }
        let mut next = self.user.clone();
        if s.default == value {
            next.remove(path);
        } else {
            next.insert(path.to_string(), value);
        }
        self.layered(&next)?;
        self.user = next;
        Ok(())
    }
    fn reset(&mut self, path: &str) {
        self.user.remove(path);
    }
    fn reset_all(&mut self) {
        // Like the real store: presets are kept.
        self.user.clear();
    }
    fn save(&self) -> Result<(), String> {
        self.saves.set(self.saves.get() + 1);
        Ok(())
    }
    fn location(&self) -> String {
        "%APPDATA%\\oscililiser\\settings.toml".into()
    }
    fn presets(&self) -> Vec<String> {
        self.presets.keys().cloned().collect()
    }
    fn preset(&self, name: &str) -> Option<ColorPreset> {
        self.presets.get(name).cloned()
    }
    fn set_preset(&mut self, name: &str, preset: &ColorPreset) -> Result<(), String> {
        if !osc_settings::valid_preset_name(name) {
            return Err(format!(
                "preset name {name:?}: use 1–32 letters, digits, _ or -"
            ));
        }
        let mut next = self.presets.clone();
        next.insert(name.to_string(), preset.clone());
        self.layered_with(&self.user, &next)
            .map_err(|e| format!("preset {name}: {e}"))?;
        self.presets = next;
        Ok(())
    }
    fn rename_preset(&mut self, from: &str, to: &str) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        let p = self.preset(from).ok_or(format!("no preset named {from}"))?;
        if self.presets.contains_key(to) {
            return Err(format!("a preset named {to} already exists"));
        }
        self.set_preset(to, &p)?;
        self.presets.remove(from);
        if self.get(osc_settings::ACTIVE_PRESET) == Some(toml::Value::String(from.into())) {
            self.user.insert(
                osc_settings::ACTIVE_PRESET.into(),
                toml::Value::String(to.into()),
            );
        }
        Ok(())
    }
    fn duplicate_preset(&mut self, from: &str, to: &str) -> Result<(), String> {
        let p = self.preset(from).ok_or(format!("no preset named {from}"))?;
        if self.presets.contains_key(to) {
            return Err(format!("a preset named {to} already exists"));
        }
        self.set_preset(to, &p)
    }
    fn delete_preset(&mut self, name: &str) -> Result<(), String> {
        if self.presets.remove(name).is_none() {
            return Err(format!("no preset named {name}"));
        }
        if self.get(osc_settings::ACTIVE_PRESET) == Some(toml::Value::String(name.into())) {
            self.user.remove(osc_settings::ACTIVE_PRESET);
        }
        Ok(())
    }
}

/// A host that pretends to run the visualiser.
#[derive(Debug, Clone)]
pub struct MockHost {
    pub running: bool,
    /// The Cathedral is running.
    pub cathedral: bool,
    pub starts: usize,
    pub mode: String,
    /// The status line while running (empty = a capturing message).
    pub message: String,
}

impl Default for MockHost {
    fn default() -> Self {
        MockHost {
            running: true,
            cathedral: false,
            starts: 0,
            mode: "windowed".into(),
            message: String::new(),
        }
    }
}

impl Host for MockHost {
    fn start(&mut self) {
        self.cathedral = false;
        self.running = true;
        self.starts += 1;
    }
    fn start_cathedral(&mut self) {
        self.running = false;
        self.cathedral = true;
    }
    fn stop_cathedral(&mut self) {
        self.cathedral = false;
    }
    fn cathedral_status(&mut self) -> HostStatus {
        HostStatus {
            running: self.cathedral,
            mode: if self.cathedral {
                "cathedral".into()
            } else {
                String::new()
            },
            message: if self.cathedral {
                "church built: 5214 stones, 2.31 M triangles".into()
            } else {
                String::new()
            },
        }
    }
    fn stop(&mut self) {
        self.running = false;
    }
    fn status(&mut self) -> HostStatus {
        HostStatus {
            running: self.running,
            mode: if self.running {
                self.mode.clone()
            } else {
                String::new()
            },
            message: if self.running && !self.message.is_empty() {
                self.message.clone()
            } else if self.running {
                "capturing Speakers (Realtek HD Audio) @ 48 kHz · 174.0 BPM locked".into()
            } else {
                "stopped".into()
            },
        }
    }
    fn serial_ports(&mut self) -> Vec<String> {
        vec!["COM3".into(), "COM5".into()]
    }
    fn devices(&mut self) -> (Vec<String>, Vec<String>) {
        (
            vec![
                "Speakers (Realtek(R) Audio)".into(),
                "Headphones (WH-1000XM4)".into(),
                "CABLE Input (VB-Audio Virtual Cable)".into(),
            ],
            vec![
                "Microphone (Realtek(R) Audio)".into(),
                "CABLE Output (VB-Audio Virtual Cable)".into(),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_has_help_and_sections() {
        let s = parse_schema(osc_core::config::DEFAULT_TOML);
        let k = s
            .iter()
            .find(|s| s.path == "analysis.impact.min_contrast_db")
            .unwrap();
        assert_eq!(k.section, "analysis.impact");
        assert!(k.help.contains("loudest"), "{}", k.help);
        assert!(k.section_help.contains("impacts"), "{}", k.section_help);
        let p = s
            .iter()
            .find(|s| s.path == "analysis.tempo.priors")
            .unwrap();
        assert!(matches!(&p.default, toml::Value::Array(a) if a.len() == 2));
        assert!(!s.iter().any(|s| s.path.contains("priors.")));
        let w = s
            .iter()
            .find(|s| s.path == "analysis.onset.priority_weights")
            .unwrap();
        assert!(w.help.contains("kick, snare"), "{}", w.help);
    }

    #[test]
    fn mock_store_validates_and_drops_defaults() {
        let mut m = MockStore::new();
        assert!(
            m.set("flash.max_per_second", toml::Value::Float(0.0))
                .is_err()
        );
        assert!(!m.is_overridden("flash.max_per_second"));
        assert!(
            m.set("flash.max_per_second", toml::Value::Integer(2))
                .is_err()
        );
        m.set("flash.max_per_second", toml::Value::Float(2.0))
            .unwrap();
        assert!(m.is_overridden("flash.max_per_second"));
        m.set("flash.max_per_second", toml::Value::Float(3.0))
            .unwrap();
        assert!(!m.is_overridden("flash.max_per_second"));
    }
}
