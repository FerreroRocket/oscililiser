use super::*;
use toml::Value as V;

/// A fresh, empty folder under the system temp dir.
fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("osc-settings-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn default_config() -> Config {
    toml::from_str(osc_core::config::DEFAULT_TOML).unwrap()
}

/// Every leaf of a table (arrays of tables are leaves), as dotted paths.
fn leaves(t: &toml::Table, prefix: &str, out: &mut Vec<String>) {
    for (k, v) in t {
        let p = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            V::Table(sub) => leaves(sub, &p, out),
            _ => out.push(p),
        }
    }
}

#[test]
fn empty_user_file_is_the_defaults() {
    assert_eq!(layered("").unwrap(), default_config());
}

#[test]
fn partial_file_layers_over_defaults() {
    let c = layered(
        "[analysis.impact]\nmin_contrast_db = 8.5\n[director]\npalette = \"amber\"\n[flash]\nstrobe_enabled = false\n",
    )
    .unwrap();
    let d = default_config();
    assert_eq!(c.analysis.impact.min_contrast_db, 8.5);
    assert_eq!(c.director.palette, osc_core::scene::Palette::Amber);
    assert!(!c.flash.strobe_enabled);
    // Siblings in the same tables keep their defaults (deep merge, not table replacement).
    assert_eq!(c.analysis.impact.rise_db, d.analysis.impact.rise_db);
    assert_eq!(c.director.mood_crossfade_s, d.director.mood_crossfade_s);
    assert_eq!(c.flash.max_per_second, d.flash.max_per_second);
    assert_eq!(c.analysis.fft_size, d.analysis.fft_size);
}

#[test]
fn arrays_replace_whole() {
    let c = layered(
        "[[analysis.tempo.priors]]\nname = \"techno\"\nmin_bpm = 125.0\nmax_bpm = 135.0\nweight = 1.0\n",
    )
    .unwrap();
    assert_eq!(c.analysis.tempo.priors.len(), 1);
    assert_eq!(c.analysis.tempo.priors[0].name, "techno");
}

#[test]
fn bad_user_files_are_errors() {
    assert!(layered("[analysis]\nfft_size = \"big\"\n").is_err(), "type");
    assert!(
        layered("[analysis]\nfft_sise = 2048\n").is_err(),
        "unknown key"
    );
    assert!(
        layered("[analysis]\nfft_size = 3000\n").is_err(),
        "validate"
    );
    assert!(layered("[flash]\nmax_level = 2.0\n").is_err(), "validate");
    assert!(layered("[analysis\n").is_err(), "syntax");
}

#[test]
fn schema_covers_every_default_key_in_order() {
    let mut want = Vec::new();
    leaves(defaults(), "", &mut want);
    let got: Vec<&str> = schema().iter().map(|s| s.path.as_str()).collect();
    assert_eq!(got.len(), want.len(), "schema size");
    for w in &want {
        assert!(got.contains(&w.as_str()), "{w} missing from the schema");
    }
    assert_eq!(got.first(), Some(&"audio.device"));
    assert_eq!(got.last(), Some(&"hotkeys.tempo_half"));
    for s in schema() {
        assert_eq!(schema::lookup(defaults(), &s.path), Some(&s.default));
        let joined = if s.section.is_empty() {
            s.key.clone()
        } else {
            format!("{}.{}", s.section, s.key)
        };
        assert_eq!(joined, s.path);
    }
}

#[test]
fn schema_help_text() {
    let s = setting("analysis.impact.min_contrast_db").unwrap();
    assert!(s.help.contains("hit over the loudest"), "{:?}", s.help);
    assert!(s.section_help.contains("Phase 10E"), "{:?}", s.section_help);
    assert!(!s.restart);
    assert_eq!(s.default, V::Float(6.0));
    assert_eq!(s.section, "analysis.impact");
    assert_eq!(s.key, "min_contrast_db");

    // Comment lines above a key.
    let b = setting("analysis.band_edges_hz").unwrap();
    assert!(b.help.contains("7 bands"), "{:?}", b.help);
    // Indented continuation of a trailing comment.
    let p = setting("analysis.onset.priority_weights").unwrap();
    assert!(p.help.contains("[kick, snare, hat, other]"), "{:?}", p.help);
    assert!(
        !setting("analysis.onset.early_hops")
            .unwrap()
            .help
            .contains("owned by")
    );
    // Section help from lines above the header; separators are not help.
    let f = setting("flash.max_per_second").unwrap();
    assert!(
        f.section_help.contains("Photosensitivity"),
        "{:?}",
        f.section_help
    );
    assert!(!f.section_help.contains("---"));
    assert!(
        setting("palettes.amber.beam")
            .unwrap()
            .section_help
            .is_empty()
    );
    assert!(
        setting("palettes.phosphor_green.beam")
            .unwrap()
            .section_help
            .contains("Linear RGB")
    );
    // Header trailing comment.
    assert!(
        setting("render.post.bloom")
            .unwrap()
            .section_help
            .contains("base strengths")
    );
    // Most keys have help.
    let with_help = schema().iter().filter(|s| !s.help.is_empty()).count();
    assert!(
        with_help * 2 > schema().len(),
        "{with_help} of {}",
        schema().len()
    );
}

#[test]
fn schema_arrays_of_tables_are_one_setting() {
    let p: Vec<&Setting> = schema()
        .iter()
        .filter(|s| s.path.starts_with("analysis.tempo.priors"))
        .collect();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].path, "analysis.tempo.priors");
    assert_eq!(p[0].section, "analysis.tempo");
    let arr = p[0].default.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["name"].as_str(), Some("dnb_jungle"));
    // Keys after the array-of-tables block continue in the next section, not inside the array.
    assert!(setting("analysis.pll.phase_gain").is_some());
}

#[test]
fn restart_classification() {
    for k in [
        "analysis.fft_size",
        "analysis.hop_size",
        "analysis.bass_fft_size",
        "audio.device",
        "audio.capture_buffer_ms",
        "audio.sync_out.enabled",
        "audio.sync_out.capture_device",
        "audio.sync_out.output_device",
        "display.mode",
        "display.monitor",
        "display.present_mode",
        "display.frame_latency",
        "hotkeys.cycle_mode",
    ] {
        assert!(setting(k).unwrap().restart, "{k} should need a restart");
    }
    for k in [
        "audio.sync_out.delay_ms",
        "audio.latency_offset_ms",
        "analysis.impact.min_contrast_db",
        "analysis.bass_fft_every",
        "director.palette",
        "flash.strobe_enabled",
        "flash.max_per_second",
        "render.post.bloom",
        "palettes.amber.beam",
        "display.edge.intensity_cap",
    ] {
        assert!(!setting(k).unwrap().restart, "{k} should apply live");
    }
}

#[test]
fn changed_lists_differing_keys() {
    let a = default_config();
    let mut b = a.clone();
    b.analysis.fft_size = 4096;
    b.director.palette = osc_core::scene::Palette::Prodigy;
    let c: Vec<&str> = changed(&a, &b).iter().map(|s| s.path.as_str()).collect();
    assert_eq!(c, ["analysis.fft_size", "director.palette"]);
    assert!(changed(&a, &a).is_empty());
}

#[test]
fn store_set_get_reset() {
    let dir = temp_dir("set");
    let mut s = Store::open(&dir.join("settings.toml")).unwrap();
    assert_eq!(s.config(), default_config());
    assert_eq!(s.get("analysis.fft_size"), Some(V::Integer(2048)));
    assert_eq!(s.get("analysis.nope"), None);

    s.set("analysis.impact.min_contrast_db", V::Float(9.0))
        .unwrap();
    assert!(s.is_overridden("analysis.impact.min_contrast_db"));
    assert_eq!(
        s.get("analysis.impact.min_contrast_db"),
        Some(V::Float(9.0))
    );
    assert_eq!(s.config().analysis.impact.min_contrast_db, 9.0);

    // Integers are accepted for floats.
    s.set("audio.latency_offset_ms", V::Integer(40)).unwrap();
    assert_eq!(s.get("audio.latency_offset_ms"), Some(V::Float(40.0)));

    // Type mismatch: rejected, nothing changes.
    let before = s.config();
    assert!(s.set("analysis.fft_size", V::String("big".into())).is_err());
    assert!(s.set("flash.strobe_enabled", V::Integer(1)).is_err());
    assert!(
        s.set(
            "analysis.band_edges_hz",
            V::Array(vec![V::String("x".into())])
        )
        .is_err()
    );
    // Invalid value (validate): rejected.
    assert!(s.set("analysis.fft_size", V::Integer(3000)).is_err());
    assert!(s.set("flash.max_level", V::Float(1.5)).is_err());
    assert!(
        s.set("director.palette", V::String("rainbow".into()))
            .is_err()
    );
    // Unknown key / section.
    assert!(s.set("analysis.fft_sise", V::Integer(2048)).is_err());
    assert!(s.set("analysis.impact", V::Integer(1)).is_err());
    assert_eq!(s.config(), before);

    // Back to the default value removes the override (and the empty table).
    s.set("analysis.impact.min_contrast_db", V::Float(6.0))
        .unwrap();
    assert!(!s.is_overridden("analysis.impact.min_contrast_db"));
    assert!(!s.to_toml().contains("[analysis"), "{}", s.to_toml());

    s.reset("audio.latency_offset_ms");
    assert!(!s.is_overridden("audio.latency_offset_ms"));
    s.set("director.palette", V::String("amber".into()))
        .unwrap();
    s.set("flash.strobe_enabled", V::Boolean(false)).unwrap();
    s.reset_all();
    assert_eq!(s.config(), default_config());
}

#[test]
fn a_drones_old_power_becomes_thrust() {
    let path = temp_dir("power").join("settings.toml");
    std::fs::write(&path, "[cathedral]\ndrone_power = 5.0\nfov_deg = 80.0\n").unwrap();
    let c = Store::open(&path).unwrap().config().cathedral;
    assert!(c.drone_thrust_g == 3250.0 && c.fov_deg == 80.0);
}

#[test]
fn store_set_array_of_tables() {
    let dir = temp_dir("aot");
    let mut s = Store::open(&dir.join("settings.toml")).unwrap();
    let mut prior = toml::Table::new();
    prior.insert("name".into(), V::String("techno".into()));
    prior.insert("min_bpm".into(), V::Float(125.0));
    prior.insert("max_bpm".into(), V::Integer(135));
    prior.insert("weight".into(), V::Float(1.0));
    s.set(
        "analysis.tempo.priors",
        V::Array(vec![V::Table(prior.clone())]),
    )
    .unwrap();
    assert_eq!(s.config().analysis.tempo.priors.len(), 1);
    prior.insert("bogus".into(), V::Float(1.0));
    assert!(
        s.set("analysis.tempo.priors", V::Array(vec![V::Table(prior)]))
            .is_err()
    );
    assert!(
        s.set("analysis.tempo.priors", V::Array(vec![V::Integer(1)]))
            .is_err()
    );
    s.save().unwrap();
    let r = Store::open(s.path()).unwrap();
    assert_eq!(r.config().analysis.tempo.priors[0].name, "techno");
}

#[test]
fn store_save_reload_round_trip() {
    let dir = temp_dir("roundtrip");
    let path = dir.join("sub").join("settings.toml");
    let mut s = Store::open(&path).unwrap();
    s.set("analysis.impact.min_contrast_db", V::Float(7.5))
        .unwrap();
    s.set("display.mode", V::String("edge".into())).unwrap();
    s.set("audio.sync_out.delay_ms", V::Float(150.0)).unwrap();
    s.save().unwrap();
    assert!(path.is_file(), "folder created");
    // No temp files left behind.
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");

    let mut other = Store::open(&path).unwrap();
    assert_eq!(other.config(), s.config());
    assert!(!other.reload().unwrap(), "unchanged on disk");

    // Another writer changes it.
    s.set("flash.strobe_enabled", V::Boolean(false)).unwrap();
    s.save().unwrap();
    assert!(other.reload().unwrap());
    assert!(!other.config().flash.strobe_enabled);

    // A broken file: error, previous contents kept.
    std::fs::write(&path, "[flash]\nmax_level = 7.0\n").unwrap();
    assert!(other.reload().is_err());
    assert!(!other.config().flash.strobe_enabled);
    std::fs::write(&path, "[flash\n").unwrap();
    assert!(other.reload().is_err());
    assert!(
        Store::open(&path).is_err(),
        "opening a broken file is an error"
    );

    // Deleting the file = all defaults.
    std::fs::remove_file(&path).unwrap();
    assert!(other.reload().unwrap());
    assert_eq!(other.config(), default_config());
}

#[test]
fn legacy_import() {
    let dir = temp_dir("legacy");
    let legacy = dir.join("oscililiser.toml");
    // A full old-style file with two changes.
    let text = osc_core::config::DEFAULT_TOML
        .replace("min_contrast_db = 6.0", "min_contrast_db = 8.0")
        .replace("strobe_enabled = true", "strobe_enabled = false");
    std::fs::write(&legacy, text).unwrap();
    let path = dir.join("new").join("settings.toml");
    let s = Store::open_importing(&path, &[dir.join("missing.toml"), legacy.clone()]).unwrap();
    assert!(path.is_file(), "imported and saved");
    assert!(s.is_overridden("analysis.impact.min_contrast_db"));
    assert!(s.is_overridden("flash.strobe_enabled"));
    assert!(!s.is_overridden("analysis.fft_size"));
    assert_eq!(s.config().analysis.impact.min_contrast_db, 8.0);

    // Only once: an existing settings file wins.
    std::fs::write(&legacy, "[flash]\nmax_level = 0.5\n").unwrap();
    let s2 = Store::open_importing(&path, std::slice::from_ref(&legacy)).unwrap();
    assert!(!s2.is_overridden("flash.max_level"));

    // A broken legacy file is skipped.
    let path3 = dir.join("third.toml");
    std::fs::write(&legacy, "[flash\n").unwrap();
    let s3 = Store::open_importing(&path3, &[legacy]).unwrap();
    assert_eq!(s3.config(), default_config());
}

#[test]
fn default_path_shape() {
    if let Ok(p) = default_path() {
        assert!(
            p.ends_with("oscililiser/settings.toml") || p.ends_with("oscililiser\\settings.toml")
        );
    }
}

// ------------------------------------------------------------------------------ Phase 13: presets

/// The doc example in osc-core's color.rs, as a settings file.
const ICE: &str = r##"
[color]
preset = "ice"

[color.presets.ice]
base = "prodigy"
elements.lasers = "#ff40c0"
scope.mode = "radial"
scope.stops = [{ at = 0.0, color = "#3060ff" }, { at = 1.0, color = "#9030ff" }]
cycle.trigger = "drop"
cycle.style = "rainbow"
cycle.step_degrees = 60
[[color.presets.ice.sounds]]
sound = "kick"
min_strength = 0.7
color = "#88ccff"
target = "both"
hold_ms = 150
"##;

fn ice() -> osc_core::color::ColorPreset {
    layered(ICE).unwrap().color.presets["ice"].clone()
}

#[test]
fn preset_round_trip() {
    use osc_core::color::*;
    let dir = temp_dir("preset-rt");
    let mut s = Store::open(&dir.join("settings.toml")).unwrap();
    assert!(s.presets().is_empty());
    let p = ice();
    assert_eq!(p.scope.mode, GradientMode::Radial);
    assert_eq!(p.sounds[0].sound, SoundClass::Kick);
    s.set_preset("ice", &p).unwrap();
    assert_eq!(s.presets(), ["ice"]);
    assert_eq!(s.preset("ice"), Some(p.clone()));
    assert_eq!(s.config().color.presets["ice"], p);
    // Clean floats in the file, and only set elements written.
    let text = s.to_toml();
    assert!(text.contains("min_strength = 0.7\n"), "{text}");
    assert!(!text.contains("zigzag"), "{text}");
    // A normal schema key activates it.
    s.set(ACTIVE_PRESET, V::String("ice".into())).unwrap();
    assert_eq!(s.active_preset(), "ice");
    // Bad names are refused; nothing changes.
    for bad in ["", "has space", "a.b", &"x".repeat(33)] {
        assert!(s.set_preset(bad, &p).is_err(), "{bad:?}");
    }
    assert_eq!(s.presets(), ["ice"]);
    // Unknown key path through Store::set is still refused.
    assert!(
        s.set("color.presets.ice.base", V::String("amber".into()))
            .is_err()
    );
}

#[test]
fn preset_rename_duplicate_delete() {
    let dir = temp_dir("preset-ops");
    let mut s = Store::open(&dir.join("settings.toml")).unwrap();
    let p = ice();
    s.set_preset("ice", &p).unwrap();
    s.set(ACTIVE_PRESET, V::String("ice".into())).unwrap();

    s.duplicate_preset("ice", "ice-2").unwrap();
    assert_eq!(s.presets(), ["ice", "ice-2"]);
    assert_eq!(s.preset("ice-2"), Some(p.clone()));
    assert!(s.duplicate_preset("ice", "ice-2").is_err(), "exists");
    assert!(s.duplicate_preset("nope", "x").is_err());

    // Renaming the active preset follows it.
    s.rename_preset("ice", "glacier").unwrap();
    assert_eq!(s.presets(), ["glacier", "ice-2"]);
    assert_eq!(s.active_preset(), "glacier");
    assert!(s.rename_preset("glacier", "ice-2").is_err(), "taken");
    assert!(s.rename_preset("glacier", "bad name").is_err());
    assert_eq!(s.presets(), ["glacier", "ice-2"], "unchanged on error");
    assert_eq!(s.active_preset(), "glacier");

    // Deleting an inactive one leaves the active one alone.
    s.delete_preset("ice-2").unwrap();
    assert_eq!(s.active_preset(), "glacier");
    // Deleting the active one resets color.preset.
    s.delete_preset("glacier").unwrap();
    assert!(s.presets().is_empty());
    assert_eq!(s.active_preset(), "");
    assert!(!s.is_overridden(ACTIVE_PRESET));
    assert!(s.delete_preset("glacier").is_err());
    assert_eq!(s.config(), default_config(), "nothing left behind");
}

#[test]
fn presets_survive_save_reload_and_reset_all() {
    let dir = temp_dir("preset-save");
    let path = dir.join("settings.toml");
    let mut s = Store::open(&path).unwrap();
    s.set_preset("ice", &ice()).unwrap();
    s.set_preset("plain", &Default::default()).unwrap();
    s.set(ACTIVE_PRESET, V::String("ice".into())).unwrap();
    s.set("flash.max_per_second", V::Float(2.0)).unwrap();
    s.save().unwrap();
    let mut r = Store::open(&path).unwrap();
    assert_eq!(r.presets(), ["ice", "plain"]);
    assert_eq!(r.preset("ice"), Some(ice()));
    assert_eq!(r.config(), s.config());
    // An edit by another writer reloads, and `changed` reports it (so the visualiser applies it live).
    let mut p = ice();
    p.cycle.step_degrees = 90.0;
    s.set_preset("ice", &p).unwrap();
    s.save().unwrap();
    let old = r.config();
    assert!(r.reload().unwrap());
    let c = changed(&old, &r.config());
    assert_eq!(
        c.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(),
        [PRESETS]
    );
    assert!(!c[0].restart);
    // Reset all keeps the user's presets but goes back to the built-in palette.
    r.reset_all();
    assert_eq!(r.presets(), ["ice", "plain"]);
    assert_eq!(r.active_preset(), "");
    assert_eq!(
        r.config().flash.max_per_second,
        default_config().flash.max_per_second
    );
}
