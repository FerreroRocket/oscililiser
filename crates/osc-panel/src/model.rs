//! UI-independent logic: editor parsing/formatting, search, the section tree, the friendly "feel"
//! sliders and the photosensitivity clamps. Everything here is unit-tested.

use crate::backend::{Settings, SettingsExt};
use osc_settings::Setting;
use toml::Value;

// ------------------------------------------------------------------------------------- editors

/// Text shown in an editor for `v`. Strings are shown bare (no quotes); everything else as inline TOML.
pub fn format_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Float(f) => format_float(*f),
        Value::Integer(i) => i.to_string(),
        Value::Boolean(b) => b.to_string(),
        other => other.to_string(),
    }
}

/// A float with at least one decimal, without float noise (`0.1`, not `0.10000000149`).
pub fn format_float(f: f64) -> String {
    let s = format!("{}", (f * 1e6).round() / 1e6);
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

/// Parse editor text into a value of the same TOML type as `default`.
pub fn parse_value(default: &Value, text: &str) -> Result<Value, String> {
    let t = text.trim();
    match default {
        Value::Boolean(_) => match t {
            "true" | "on" | "yes" | "1" => Ok(Value::Boolean(true)),
            "false" | "off" | "no" | "0" => Ok(Value::Boolean(false)),
            _ => Err("expected true or false".into()),
        },
        Value::Integer(_) => t
            .replace('_', "")
            .parse::<i64>()
            .map(Value::Integer)
            .map_err(|_| "expected a whole number".into()),
        Value::Float(_) => match t.replace('_', "").parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(Value::Float(f)),
            Ok(_) => Err("expected a finite number".into()),
            Err(_) => Err("expected a number".into()),
        },
        Value::String(_) => Ok(Value::String(
            t.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(t)
                .to_string(),
        )),
        Value::Array(def) => {
            let doc: toml::Table = format!("v = {t}")
                .parse()
                .map_err(|e: toml::de::Error| format!("not a TOML array: {}", e.message()))?;
            match doc.get("v") {
                Some(Value::Array(a)) => Ok(Value::Array(coerce_array(def, a)?)),
                _ => Err("expected an array like [1.0, 2.0]".into()),
            }
        }
        Value::Table(_) | Value::Datetime(_) => {
            let doc: toml::Table = format!("v = {t}")
                .parse()
                .map_err(|e: toml::de::Error| e.message().to_string())?;
            let v = doc.get("v").cloned().ok_or("empty")?;
            if std::mem::discriminant(&v) == std::mem::discriminant(default) {
                Ok(v)
            } else {
                Err(format!("expected {}", default.type_str()))
            }
        }
    }
}

/// Make array elements match the default's element type (integers in a float array become floats).
fn coerce_array(def: &[Value], got: &[Value]) -> Result<Vec<Value>, String> {
    let Some(proto) = def.first() else {
        return Ok(got.to_vec());
    };
    got.iter()
        .map(|v| match (proto, v) {
            (Value::Float(_), Value::Integer(i)) => Ok(Value::Float(*i as f64)),
            (Value::Table(pt), Value::Table(t)) => {
                let mut out = t.clone();
                for (k, pv) in pt {
                    if let (Value::Float(_), Some(Value::Integer(i))) = (pv, t.get(k)) {
                        out.insert(k.clone(), Value::Float(*i as f64));
                    }
                }
                Ok(Value::Table(out))
            }
            (p, v) if std::mem::discriminant(p) == std::mem::discriminant(v) => Ok(v.clone()),
            (p, v) => Err(format!(
                "array items must be {}, found {}",
                p.type_str(),
                v.type_str()
            )),
        })
        .collect()
}

// ------------------------------------------------------------------------------------- search & tree

/// Indices of the settings matching `query` (case-insensitive, all words must match the path or help).
/// An empty query matches everything.
pub fn filter(schema: &[Setting], query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    schema
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            let group = key_group(&s.section, &s.key).map_or("", |(_, g)| g);
            let hay = format!("{} {} {group}", s.path, s.help).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Sub-groups of long sections, in display order: `[show.desk]` (Phase 14E).
pub const DESK_SECTION: &str = "show.desk";
pub const DESK_GROUPS: [&str; 8] = [
    "Motion physics",
    "Dimmers",
    "Modulators",
    "Event pushes",
    "Choreography",
    "Edge & colour",
    "Density & dynamics",
    "Other",
];

/// Phase 14G: `[show.rig.<slot>]`. Each slot's keys are grouped under the slot's place on the stage
/// ("Top truss (above the screen)", …), which is also what the search matches.
pub const RIG_SECTION_PREFIX: &str = "show.rig.";

/// Help for a `show.rig.*` key that has none in `default.toml` (only the first slot's keys are
/// commented there): "Washes: wide soft cones (…). Position: floor (along the bottom, aimed up). 0..12, …".
pub fn fallback_help(s: &Setting) -> Option<String> {
    let slot = s.section.strip_prefix(RIG_SECTION_PREFIX)?;
    let slot = crate::rig::SLOTS.iter().find(|x| x.key == slot)?;
    let kind = crate::rig::KINDS.iter().find(|k| k.key == s.key)?;
    Some(format!(
        "{}: {}. Position: {}. 0..{}, {} fixtures in all is the recommended maximum (the Show tab has an editor).",
        kind.label,
        kind.blurb,
        slot.blurb.to_lowercase(),
        osc_core::config::RigPlacement::MAX_PER_KIND,
        osc_core::rig::RECOMMENDED_FIXTURES
    ))
}

/// The sub-group of a key in a long section: (index into [`DESK_GROUPS`], label). `None` for sections
/// that aren't split. Matched on the key name, so keys added later land in a sensible group (or "Other").
pub fn key_group(section: &str, key: &str) -> Option<(usize, &'static str)> {
    if let Some(slot) = section.strip_prefix(RIG_SECTION_PREFIX) {
        return crate::rig::SLOTS
            .iter()
            .position(|s| s.key == slot)
            .map(|i| (i, crate::rig::SLOTS[i].blurb));
    }
    if section != DESK_SECTION {
        return None;
    }
    let has = |pats: &[&str]| pats.iter().any(|p| key.contains(p));
    // Match order matters (e.g. `tint_hold_ms` is colour, not choreography's `*_hold_bars`).
    let i = if has(&["blinder"]) {
        // Phase 14G: blinder flashes are hit-driven accents.
        3
    } else if has(&["_drive", "calm_", "budget", "surge", "dip_"]) {
        6
    } else if has(&["head_", "galvo", "pan", "tilt", "inertia", "overshoot"]) {
        0
    } else if has(&[
        "edge",
        "colour",
        "color",
        "tint",
        "background",
        "palette",
        "hue",
    ]) {
        5
    } else if has(&["dimmer", "_release", "_attack", "idle_level", "level"]) {
        1
    } else if has(&[
        "push", "kick", "snare", "hat_", "twinkle", "converge", "fanout", "puff",
    ]) {
        3
    } else if has(&[
        "shake",
        "twitch",
        "rays",
        "idle_motion",
        "spread",
        "speed",
        "jitter",
    ]) {
        2
    } else if has(&[
        "look_", "memory", "hold", "bpm", "bars", "chase", "beats", "sheet",
    ]) {
        4
    } else {
        7
    };
    Some((i, DESK_GROUPS[i]))
}

/// A node of the section tree: a dotted section name and its depth (`analysis.impact` → depth 1).
#[derive(Debug, Clone, PartialEq)]
pub struct TreeNode {
    pub section: String,
    pub label: String,
    pub depth: usize,
}

/// Every section and its parents, in schema order, as a flat pre-order tree.
/// Array-of-tables keys (`analysis.tempo.priors`) stay keys of their parent section.
pub fn section_tree(schema: &[Setting]) -> Vec<TreeNode> {
    let mut out: Vec<TreeNode> = Vec::new();
    for s in schema {
        if s.section.is_empty() {
            continue;
        }
        let parts: Vec<&str> = s.section.split('.').collect();
        for d in 0..parts.len() {
            let sec = parts[..=d].join(".");
            if !out.iter().any(|n| n.section == sec) {
                // Insert after the last node under the same parent to keep children together.
                let parent = parts[..d].join(".");
                let pos = if d == 0 {
                    out.len()
                } else {
                    out.iter()
                        .rposition(|n| {
                            n.section == parent || n.section.starts_with(&format!("{parent}."))
                        })
                        .map_or(out.len(), |p| p + 1)
                };
                out.insert(
                    pos,
                    TreeNode {
                        section: sec,
                        label: parts[d].to_string(),
                        depth: d,
                    },
                );
            }
        }
    }
    out
}

/// Whether `setting` belongs under tree node `section` (itself or a sub-section).
pub fn in_section(setting: &Setting, section: &str) -> bool {
    setting.section == section || setting.section.starts_with(&format!("{section}."))
}

// ------------------------------------------------------------------------------------- feel sliders

/// A friendly 0..1 slider on the Simple tab that drives one or more advanced keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feel {
    /// More sensitive = lower `analysis.impact.min_contrast_db`.
    ImpactSensitivity,
    /// More effects = lower `director.accents.gate_percentile`, higher `max_active_dense`.
    EffectDensity,
    /// `render.post.exposure`.
    Intensity,
}

pub const IMPACT_DB: (f64, f64) = (2.0, 10.0); // most sensitive .. least
pub const GATE_PCT: (f64, f64) = (0.9, 0.3); // fewest effects .. most
pub const DENSE_MAX: (i64, i64) = (1, 4);
pub const EXPOSURE: (f64, f64) = (0.3, 1.7);

impl Feel {
    pub const ALL: [Feel; 3] = [
        Feel::ImpactSensitivity,
        Feel::EffectDensity,
        Feel::Intensity,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Feel::ImpactSensitivity => "Impact flash sensitivity",
            Feel::EffectDensity => "Effect density",
            Feel::Intensity => "Overall intensity",
        }
    }

    /// The keys this slider writes.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Feel::ImpactSensitivity => &["analysis.impact.min_contrast_db"],
            Feel::EffectDensity => &[
                "director.accents.gate_percentile",
                "director.accents.max_active_dense",
            ],
            Feel::Intensity => &["render.post.exposure"],
        }
    }

    pub fn tooltip(self) -> String {
        let how = match self {
            Feel::ImpactSensitivity => {
                "Higher = impacts (drops, sub returns) flash on smaller level jumps.\nmin_contrast_db: 10 dB … 2 dB"
            }
            Feel::EffectDensity => {
                "Higher = busy music keeps more spotlights and lasers.\ngate_percentile: 0.9 … 0.3, max_active_dense: 1 … 4"
            }
            Feel::Intensity => "Overall brightness of the picture.\nexposure: 0.3 … 1.7",
        };
        format!("{how}\n\nDrives: {}", self.keys().join(", "))
    }

    /// Slider position 0..1 from the store's current values.
    pub fn read(self, s: &dyn Settings) -> f32 {
        let x = match self {
            Feel::ImpactSensitivity => {
                let db = s.f64_at(self.keys()[0]);
                (IMPACT_DB.1 - db) / (IMPACT_DB.1 - IMPACT_DB.0)
            }
            Feel::EffectDensity => {
                let g = s.f64_at(self.keys()[0]);
                (GATE_PCT.0 - g) / (GATE_PCT.0 - GATE_PCT.1)
            }
            Feel::Intensity => {
                let e = s.f64_at(self.keys()[0]);
                (e - EXPOSURE.0) / (EXPOSURE.1 - EXPOSURE.0)
            }
        };
        x.clamp(0.0, 1.0) as f32
    }

    /// The (key, value) pairs for slider position `x` (0..1).
    pub fn values(self, x: f32) -> Vec<(&'static str, Value)> {
        let x = f64::from(x.clamp(0.0, 1.0));
        let keys = self.keys();
        match self {
            Feel::ImpactSensitivity => vec![(
                keys[0],
                Value::Float(round_to(IMPACT_DB.1 - x * (IMPACT_DB.1 - IMPACT_DB.0), 0.1)),
            )],
            Feel::EffectDensity => vec![
                (
                    keys[0],
                    Value::Float(round_to(GATE_PCT.0 - x * (GATE_PCT.0 - GATE_PCT.1), 0.01)),
                ),
                (
                    keys[1],
                    Value::Integer((x * DENSE_MAX.1 as f64).round().max(DENSE_MAX.0 as f64) as i64),
                ),
            ],
            Feel::Intensity => vec![(
                keys[0],
                Value::Float(round_to(EXPOSURE.0 + x * (EXPOSURE.1 - EXPOSURE.0), 0.01)),
            )],
        }
    }

    /// Short readout, e.g. `6.0 dB`.
    pub fn readout(self, s: &dyn Settings) -> String {
        match self {
            Feel::ImpactSensitivity => format!("{:.1} dB", s.f64_at(self.keys()[0])),
            Feel::EffectDensity => format!(
                "p{:.0} ×{}",
                s.f64_at(self.keys()[0]) * 100.0,
                s.i64_at(self.keys()[1])
            ),
            Feel::Intensity => format!("{:.0} %", s.f64_at(self.keys()[0]) * 100.0),
        }
    }

    /// Write slider position `x`. Stops at the first rejected key and reports it.
    pub fn apply(self, s: &mut dyn Settings, x: f32) -> Result<Vec<&'static str>, String> {
        let mut changed = Vec::new();
        for (k, v) in self.values(x) {
            if s.get(k).as_ref() != Some(&v) {
                s.set(k, v)?;
                changed.push(k);
            }
        }
        Ok(changed)
    }
}

fn round_to(x: f64, step: f64) -> f64 {
    (x / step).round() * step
}

// ------------------------------------------------------------------------------------- safety

pub const FLASH_RATE: &str = "flash.max_per_second";
pub const FLASH_MIN_RATE: f64 = 0.5;

/// The Simple tab's flash-rate slider can only go *down* from the shipped default.
pub fn clamp_flash_rate(s: &dyn Settings, wanted: f64) -> f64 {
    let cap = s.default_f64(FLASH_RATE);
    let v = (wanted * 2.0).round() / 2.0;
    v.clamp(FLASH_MIN_RATE.min(cap), cap)
}

/// Set the flash rate from the Simple tab (clamped).
pub fn set_flash_rate(s: &mut dyn Settings, wanted: f64) -> Result<(), String> {
    let v = clamp_flash_rate(s, wanted);
    s.set(FLASH_RATE, Value::Float(v))
}

/// The photosensitivity opt-outs (`[flash]`). Turning either off needs an explicit confirmation, from
/// the Simple tab and the Advanced tab alike (`Panel::apply` routes them through the confirm dialog).
pub const LIMIT_BRIGHTNESS: &str = "flash.limit_brightness";
pub const LIMIT_RATE: &str = "flash.limit_rate";
pub const FLASH_LIMIT_KEYS: [&str; 2] = [LIMIT_BRIGHTNESS, LIMIT_RATE];

/// Shown while either limit is off (Safety group and status bar), after a drawn ⚠ sign
/// ([`crate::theme::warning_sign`]: the fonts have no ⚠ glyph).
pub const LIMIT_OFF_WARNING: &str = "FLASH LIMIT OFF (not recommended)";
/// The confirm dialog's body.
pub const LIMIT_OFF_TEXT: &str = "Not recommended. Without this limit, flashes can trigger seizures in \
people with photosensitive epilepsy. Only turn it off if nobody watching is photosensitive.";

/// Whether setting `path` to `value` switches a flash limit off, given the current settings, and so
/// needs the user's confirmation first. Re-enabling (or a no-op) never does.
pub fn needs_opt_out_confirm(s: &dyn Settings, path: &str, value: &Value) -> bool {
    FLASH_LIMIT_KEYS.contains(&path)
        && *value == Value::Boolean(false)
        && s.get(path) != Some(Value::Boolean(false))
}

/// Checkbox label for a limit key.
pub fn limit_label(path: &str) -> &'static str {
    match path {
        LIMIT_BRIGHTNESS => "Limit flash brightness (recommended)",
        _ => "Limit flashes per second (recommended)",
    }
}

/// Confirm-dialog question for a limit key.
pub fn limit_question(path: &str) -> &'static str {
    match path {
        LIMIT_BRIGHTNESS => "Turn off the flash brightness limit?",
        _ => "Turn off the flashes-per-second limit?",
    }
}

/// Whether any flash limit is switched off.
pub fn flash_limits_off(s: &dyn Settings) -> bool {
    FLASH_LIMIT_KEYS
        .iter()
        .any(|k| s.get(k) == Some(Value::Boolean(false)))
}

/// Edge thickness slider range (px).
pub const EDGE_THICKNESS: (i64, i64) = (4, 96);

// ------------------------------------------------------------------------------------- palettes

/// Palette names (`palettes.<name>`) in schema order, with their beam/accent/flash/strobe colours (linear RGB).
pub fn palettes(s: &dyn Settings) -> Vec<(String, Vec<[f32; 3]>)> {
    let mut out: Vec<(String, Vec<[f32; 3]>)> = Vec::new();
    for st in s.schema() {
        let Some(name) = st.section.strip_prefix("palettes.") else {
            continue;
        };
        if st.key == "background" {
            continue;
        }
        let rgb = match s.get(&st.path) {
            Some(Value::Array(a)) if a.len() == 3 => {
                let c = |v: &Value| v.as_float().unwrap_or(0.0) as f32;
                [c(&a[0]), c(&a[1]), c(&a[2])]
            }
            _ => continue,
        };
        match out.iter_mut().find(|(n, _)| n == name) {
            Some((_, cols)) => cols.push(rgb),
            None => out.push((name.to_string(), vec![rgb])),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockStore;

    fn def(path: &str) -> Value {
        MockStore::new().default_of(path).unwrap()
    }

    #[test]
    fn editors_parse_type_correct_values() {
        let f = def("analysis.impact.min_contrast_db");
        assert_eq!(parse_value(&f, " 9 "), Ok(Value::Float(9.0)));
        assert_eq!(parse_value(&f, "9.5"), Ok(Value::Float(9.5)));
        assert!(parse_value(&f, "abc").is_err());
        assert!(parse_value(&f, "inf").is_err());
        let i = def("analysis.fft_size");
        assert_eq!(parse_value(&i, "4096"), Ok(Value::Integer(4096)));
        assert!(parse_value(&i, "4096.5").is_err());
        let b = def("flash.strobe_enabled");
        assert_eq!(parse_value(&b, "false"), Ok(Value::Boolean(false)));
        assert!(parse_value(&b, "maybe").is_err());
        let s = def("audio.device");
        assert_eq!(
            parse_value(&s, "\"CABLE\""),
            Ok(Value::String("CABLE".into()))
        );
        assert_eq!(
            parse_value(&s, "Speakers"),
            Ok(Value::String("Speakers".into()))
        );
        let a = def("analysis.onset.priority_weights");
        assert_eq!(
            parse_value(&a, "[2, 1.5, 1, 0.5]"),
            Ok(Value::Array(vec![
                Value::Float(2.0),
                Value::Float(1.5),
                Value::Float(1.0),
                Value::Float(0.5)
            ]))
        );
        assert!(parse_value(&a, "[\"x\"]").is_err());
        assert!(parse_value(&a, "[1.0,").is_err());
        let e = def("display.edge.edges");
        assert!(parse_value(&e, "[\"top\"]").is_ok());
        assert!(parse_value(&e, "[1]").is_err());
        // Arrays of tables round-trip through their inline form.
        let p = def("analysis.tempo.priors");
        let txt = format_value(&p);
        assert_eq!(parse_value(&p, &txt), Ok(p.clone()));
        let edited = txt.replace("160.0", "158");
        let Value::Array(v) = parse_value(&p, &edited).unwrap() else {
            panic!()
        };
        assert_eq!(v[0].get("min_bpm"), Some(&Value::Float(158.0)));
        // Everything round-trips.
        let m = MockStore::new();
        for st in m.schema() {
            assert_eq!(
                parse_value(&st.default, &format_value(&st.default)).as_ref(),
                Ok(&st.default),
                "{}",
                st.path
            );
        }
    }

    #[test]
    fn floats_format_cleanly() {
        assert_eq!(format_float(9.0), "9.0");
        assert_eq!(format_float(f64::from(0.1f32)), "0.1");
        assert_eq!(format_float(0.0012), "0.0012");
    }

    #[test]
    fn search_filters_keys_and_help() {
        let m = MockStore::new();
        let sc = m.schema();
        assert_eq!(filter(sc, "").len(), sc.len());
        let hits = filter(sc, "MIN_CONTRAST");
        assert!(
            hits.iter()
                .any(|&i| sc[i].path == "analysis.impact.min_contrast_db")
        );
        assert!(hits.iter().all(|&i| sc[i].path.contains("min_contrast")));
        // Help text matches too; all words must match.
        let hits = filter(sc, "bluetooth");
        assert!(
            hits.iter()
                .any(|&i| sc[i].path == "audio.latency_offset_ms")
        );
        let hits = filter(sc, "impact loudest");
        assert_eq!(
            hits.iter()
                .map(|&i| sc[i].path.as_str())
                .collect::<Vec<_>>(),
            ["analysis.impact.min_contrast_db"]
        );
        assert!(filter(sc, "zzzz-no-such-key").is_empty());
    }

    #[test]
    fn section_tree_keeps_children_under_parents() {
        let m = MockStore::new();
        let t = section_tree(m.schema());
        let pos = |s: &str| t.iter().position(|n| n.section == s).unwrap();
        assert!(pos("analysis") < pos("analysis.impact"));
        assert!(pos("analysis.impact") < pos("director"));
        assert!(pos("audio") < pos("audio.sync_out"));
        assert_eq!(t[pos("analysis.patterns.motif")].depth, 2);
        assert!(!t.iter().any(|n| n.section == "analysis.tempo.priors"));
        let mut secs: Vec<_> = t.iter().map(|n| &n.section).collect();
        secs.dedup();
        assert_eq!(secs.len(), t.len());
    }

    #[test]
    fn feel_sliders_map_to_keys_and_back() {
        let mut m = MockStore::new();
        // Shipped defaults sit in the middle of the impact and density sliders.
        assert!((Feel::ImpactSensitivity.read(&m) - 0.5).abs() < 1e-6);
        assert!((Feel::EffectDensity.read(&m) - 0.5).abs() < 1e-6);
        assert!((Feel::Intensity.read(&m) - 0.5).abs() < 1e-6);
        // Applying the default position changes nothing.
        for f in Feel::ALL {
            let x = f.read(&m);
            assert_eq!(f.apply(&mut m, x), Ok(vec![]), "{f:?}");
        }
        assert!(m.overrides().is_empty());

        // More sensitive = lower dB.
        Feel::ImpactSensitivity.apply(&mut m, 1.0).unwrap();
        assert_eq!(
            m.get("analysis.impact.min_contrast_db"),
            Some(Value::Float(2.0))
        );
        Feel::ImpactSensitivity.apply(&mut m, 0.0).unwrap();
        assert_eq!(
            m.get("analysis.impact.min_contrast_db"),
            Some(Value::Float(10.0))
        );
        Feel::EffectDensity.apply(&mut m, 1.0).unwrap();
        assert_eq!(
            m.get("director.accents.gate_percentile"),
            Some(Value::Float(0.3))
        );
        assert_eq!(
            m.get("director.accents.max_active_dense"),
            Some(Value::Integer(4))
        );
        Feel::EffectDensity.apply(&mut m, 0.0).unwrap();
        assert_eq!(
            m.get("director.accents.max_active_dense"),
            Some(Value::Integer(1))
        );
        // Round trip at several positions.
        for f in Feel::ALL {
            for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
                f.apply(&mut m, x).unwrap();
                assert!((f.read(&m) - x).abs() < 0.02, "{f:?} {x} -> {}", f.read(&m));
            }
        }
        // Back to the middle removes the overrides again.
        for f in Feel::ALL {
            f.apply(&mut m, 0.5).unwrap();
        }
        assert!(m.overrides().is_empty(), "{:?}", m.overrides());
    }

    #[test]
    fn simple_flash_controls_never_exceed_defaults() {
        let mut m = MockStore::new();
        let cap = m.default_f64(FLASH_RATE);
        for wanted in [-5.0, 0.0, 0.1, 1.0, 2.5, 3.0, 3.2, 10.0, 1e9, f64::INFINITY] {
            set_flash_rate(&mut m, wanted).unwrap();
            let v = m.f64_at(FLASH_RATE);
            assert!(v <= cap && v > 0.0, "{wanted} -> {v}");
        }
        set_flash_rate(&mut m, 1e9).unwrap();
        assert_eq!(m.f64_at(FLASH_RATE), cap);
        assert!(!m.is_overridden(FLASH_RATE));
        // The Feel sliders never touch flash keys.
        for f in Feel::ALL {
            for x in [0.0f32, 1.0] {
                assert!(f.values(x).iter().all(|(k, _)| !k.starts_with("flash.")));
            }
        }
    }

    #[test]
    fn flash_limits_default_on_and_only_turning_off_needs_confirm() {
        let mut m = MockStore::new();
        for k in FLASH_LIMIT_KEYS {
            assert_eq!(def(k), Value::Boolean(true), "{k}");
            assert!(m.bool_at(k));
        }
        assert!(!flash_limits_off(&m));
        let off = Value::Boolean(false);
        let on = Value::Boolean(true);
        for k in FLASH_LIMIT_KEYS {
            assert!(needs_opt_out_confirm(&m, k, &off), "{k}");
            assert!(!needs_opt_out_confirm(&m, k, &on), "{k}");
        }
        // Other keys never do, even flash ones.
        assert!(!needs_opt_out_confirm(&m, "flash.strobe_enabled", &off));
        assert!(!needs_opt_out_confirm(&m, FLASH_RATE, &Value::Float(1.0)));
        // Once off: re-ticking or setting off again needs no confirmation.
        m.set(LIMIT_RATE, off.clone()).unwrap();
        assert!(flash_limits_off(&m));
        assert!(!needs_opt_out_confirm(&m, LIMIT_RATE, &on));
        assert!(!needs_opt_out_confirm(&m, LIMIT_RATE, &off));
        assert!(needs_opt_out_confirm(&m, LIMIT_BRIGHTNESS, &off));
        m.set(LIMIT_RATE, on).unwrap();
        assert!(!flash_limits_off(&m));
        assert!(m.overrides().is_empty());
    }

    #[test]
    fn flash_limit_texts() {
        assert!(limit_label(LIMIT_BRIGHTNESS).contains("brightness"));
        assert!(limit_label(LIMIT_RATE).contains("per second"));
        assert!(LIMIT_OFF_TEXT.starts_with("Not recommended."));
        assert!(LIMIT_OFF_WARNING.contains("not recommended"));
    }

    #[test]
    fn desk_keys_are_grouped_and_searchable() {
        let m = MockStore::new();
        let desk: Vec<&Setting> = m
            .schema()
            .iter()
            .filter(|s| s.section == DESK_SECTION)
            .collect();
        assert!(desk.len() > 20);
        let g = |k: &str| key_group(DESK_SECTION, k).unwrap().1;
        assert_eq!(g("head_freq_hz"), "Motion physics");
        assert_eq!(g("galvo_hz"), "Motion physics");
        assert_eq!(g("dimmer_release_ms"), "Dimmers");
        assert_eq!(g("wash_release_ms"), "Dimmers");
        assert_eq!(g("kick_push"), "Event pushes");
        assert_eq!(g("tunnel_kick"), "Event pushes");
        assert_eq!(g("blinder_gap_ms"), "Event pushes");
        assert_eq!(g("shake_rad"), "Modulators");
        assert_eq!(g("look_min_bars"), "Choreography");
        assert_eq!(g("drop_hold_bars"), "Choreography");
        assert_eq!(g("tint_hold_ms"), "Edge & colour");
        assert_eq!(g("edge_bias"), "Edge & colour");
        assert_eq!(g("zzz_new_key"), "Other");
        assert_eq!(key_group("show", "fog"), None);
        // Every shipped desk key has a real group, and every group but "Other" is used.
        for s in &desk {
            assert_ne!(g(&s.key), "Other", "{}", s.path);
        }
        for name in &DESK_GROUPS[..7] {
            assert!(desk.iter().any(|s| g(&s.key) == *name), "{name}");
        }
        // The group names are searchable.
        let sc = m.schema();
        let hits = filter(sc, "physics");
        assert!(
            hits.iter()
                .any(|&i| sc[i].path == "show.desk.head_max_speed")
        );
        assert!(hits.iter().all(|&i| sc[i].section == DESK_SECTION));
        let hits = filter(sc, "choreography");
        assert!(hits.iter().any(|&i| sc[i].path == "show.desk.memory"));
    }

    #[test]
    fn rig_keys_are_grouped_labelled_and_searchable() {
        let m = MockStore::new();
        let rig: Vec<&Setting> = m
            .schema()
            .iter()
            .filter(|s| s.section.starts_with(RIG_SECTION_PREFIX))
            .collect();
        assert_eq!(rig.len(), 16);
        for s in &rig {
            let (i, g) = key_group(&s.section, &s.key).expect("grouped");
            assert_eq!(g, crate::rig::SLOTS[i].blurb, "{}", s.path);
            assert!(s.section.ends_with(crate::rig::SLOTS[i].key), "{}", s.path);
            let h = fallback_help(s).unwrap();
            assert!(h.contains("0..12"), "{h}");
        }
        assert_eq!(key_group("show.rig.sides", "washes").unwrap().0, 3);
        assert_eq!(key_group("show.rig.attic", "washes"), None);
        assert_eq!(key_group("show", "rig"), None);
        assert!(fallback_help(m.setting("show.fog").unwrap()).is_none());
        // Group names are searchable: "tower" finds the side-tower keys, only those.
        let sc = m.schema();
        let hits = filter(sc, "tower");
        assert_eq!(hits.len(), 4);
        assert!(hits.iter().all(|&i| sc[i].section == "show.rig.sides"));
    }

    #[test]
    fn four_palettes() {
        let m = MockStore::new();
        let p = palettes(&m);
        assert_eq!(
            p.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            ["phosphor_green", "amber", "prodigy", "mono_white"]
        );
        assert!(p.iter().all(|(_, c)| c.len() == 4));
    }
}
