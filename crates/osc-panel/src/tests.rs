//! Panel tests against the real `osc_settings::Store` (the model tests in `model.rs` use the mock).

use crate::app::{Panel, SAVE_DEBOUNCE, Tab};
use crate::backend::{Settings, SettingsExt};
use crate::mock::{MockHost, MockStore};
use crate::model::{self, Feel};
use osc_settings::Store;
use std::path::PathBuf;
use toml::Value;

fn temp_store(name: &str) -> (Store, PathBuf) {
    let d = std::env::temp_dir().join(format!("osc-panel-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let path = d.join("settings.toml");
    (Store::open(&path).unwrap(), path)
}

/// Run a few frames of the whole UI without a GPU.
fn frames(panel: &mut Panel, n: usize) {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    for i in 0..n {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 640.0),
            )),
            time: Some(i as f64 / 60.0),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| panel.ui(ui));
        // Nothing uploads the textures here; epaint debug-asserts on dropping unapplied deltas.
        out.textures_delta.clear();
    }
}

#[test]
fn mock_schema_matches_the_real_one() {
    let real = osc_settings::schema();
    let mock = MockStore::new();
    let rp: Vec<&str> = real.iter().map(|s| s.path.as_str()).collect();
    let mp: Vec<&str> = mock.schema().iter().map(|s| s.path.as_str()).collect();
    assert_eq!(rp, mp);
    for (r, m) in real.iter().zip(mock.schema()) {
        assert_eq!(r.default, m.default, "{}", r.path);
        assert_eq!(r.section, m.section, "{}", r.path);
    }
}

#[test]
fn feel_and_flash_on_the_real_store() {
    let (mut s, _) = temp_store("feel");
    for f in Feel::ALL {
        assert!((f.read(&s) - 0.5).abs() < 1e-6, "{f:?}");
        for x in [0.0, 0.3, 1.0] {
            f.apply(&mut s, x).unwrap();
            assert!((f.read(&s) - x).abs() < 0.02, "{f:?} {x}");
        }
        f.apply(&mut s, 0.5).unwrap();
    }
    assert_eq!(
        s.to_toml().lines().filter(|l| l.contains('=')).count(),
        0,
        "{}",
        s.to_toml()
    );
    let cap = s.default_f64(model::FLASH_RATE);
    for w in [0.0, 2.0, 99.0] {
        model::set_flash_rate(&mut s, w).unwrap();
        assert!(s.f64_at(model::FLASH_RATE) <= cap);
    }
}

#[test]
fn advanced_editors_on_the_real_store() {
    let (s, _) = temp_store("adv");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    p.commit_text("analysis.impact.min_contrast_db", "9");
    assert_eq!(
        p.settings().get("analysis.impact.min_contrast_db"),
        Some(Value::Float(9.0))
    );
    assert!(
        p.settings()
            .is_overridden("analysis.impact.min_contrast_db")
    );
    // Parse error: inline, nothing stored, the text kept.
    p.commit_text("analysis.impact.min_void_db", "15 dB?");
    assert!(p.errors.contains_key("analysis.impact.min_void_db"));
    assert!(!p.settings().is_overridden("analysis.impact.min_void_db"));
    // Store::set validation error (flash rate must be > 0): inline too.
    p.commit_text("flash.max_per_second", "0");
    assert!(p.errors["flash.max_per_second"].contains("max_per_second"));
    p.commit_text("display.edge.edges", "[\"top\", \"bottom\"]");
    assert!(p.settings().is_overridden("display.edge.edges"));
    assert!(
        p.restart_keys.is_empty()
            || p.restart_keys
                .iter()
                .all(|k| osc_settings::setting(k).unwrap().restart)
    );
    p.reset_key("analysis.impact.min_contrast_db");
    assert!(
        !p.settings()
            .is_overridden("analysis.impact.min_contrast_db")
    );
}

#[test]
fn restart_keys_raise_the_restart_bar() {
    let (s, _) = temp_store("restart");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    p.apply("display.mode", Value::String("edge".into()))
        .unwrap();
    assert_eq!(p.restart_keys, ["display.mode"]);
    p.apply("analysis.impact.min_contrast_db", Value::Float(8.0))
        .unwrap();
    assert_eq!(p.restart_keys, ["display.mode"]);
}

#[test]
fn saves_are_debounced_and_land_on_disk() {
    let (s, path) = temp_store("save");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    p.apply("director.palette", Value::String("amber".into()))
        .unwrap();
    assert!(!p.flush(false), "saved before the debounce elapsed");
    assert!(!path.exists());
    std::thread::sleep(SAVE_DEBOUNCE + std::time::Duration::from_millis(20));
    assert!(p.flush(false));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("amber"), "{text}");
    assert!(!p.flush(false), "nothing left to save");
}

#[test]
fn every_tab_draws_with_the_real_store() {
    let (s, _) = temp_store("ui");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    for tab in [Tab::Simple, Tab::Advanced, Tab::About] {
        p.tab = tab;
        frames(&mut p, 2);
    }
    p.apply("display.mode", Value::String("edge".into()))
        .unwrap();
    p.tab = Tab::Simple;
    frames(&mut p, 2);
    p.tab = Tab::Advanced;
    p.search = "contrast".into();
    p.confirm_reset = true;
    frames(&mut p, 2);
    // Every tree section draws.
    p.search.clear();
    for n in model::section_tree(osc_settings::schema()) {
        p.section = n.section;
        frames(&mut p, 1);
    }
}

#[test]
fn reset_all_clears_overrides() {
    let (s, _) = temp_store("resetall");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    p.apply("director.palette", Value::String("amber".into()))
        .unwrap();
    p.apply("audio.sync_out.enabled", Value::Boolean(true))
        .unwrap();
    p.reset_all();
    assert!(
        osc_settings::schema()
            .iter()
            .all(|s| !p.settings().is_overridden(&s.path))
    );
    assert!(
        p.restart_keys
            .contains(&"audio.sync_out.enabled".to_string())
    );
}

#[test]
fn turning_a_flash_limit_off_needs_confirmation_on_every_tab() {
    let (s, _) = temp_store("optout");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    for k in model::FLASH_LIMIT_KEYS {
        // Simple-tab checkbox path: nothing changes until confirmed.
        p.apply(k, Value::Boolean(false)).unwrap();
        assert_eq!(p.confirm_opt_out.as_deref(), Some(k));
        assert!(
            p.settings().bool_at(k),
            "{k} switched off without confirmation"
        );
        p.tab = Tab::Simple;
        frames(&mut p, 2); // the dialog draws
        p.cancel_opt_out();
        assert!(p.settings().bool_at(k));
        assert!(!p.settings().is_overridden(k));
        // Advanced-tab editor path (typed text): same gate.
        p.commit_text(k, "off");
        assert_eq!(p.confirm_opt_out.as_deref(), Some(k));
        assert!(p.settings().bool_at(k));
        assert!(!p.drafts.contains_key(k));
        // Confirm: off.
        p.confirm_opt_out();
        assert!(p.confirm_opt_out.is_none());
        assert!(!p.settings().bool_at(k));
        assert!(model::flash_limits_off(p.settings()));
        // Re-ticking needs no confirmation.
        p.apply(k, Value::Boolean(true)).unwrap();
        assert!(p.confirm_opt_out.is_none());
        assert!(p.settings().bool_at(k));
    }
    // Both off: every tab draws with the warnings; the store's config has the limits off.
    for k in model::FLASH_LIMIT_KEYS {
        p.apply(k, Value::Boolean(false)).unwrap();
        p.confirm_opt_out();
    }
    for tab in [Tab::Simple, Tab::Advanced] {
        p.tab = tab;
        frames(&mut p, 2);
    }
    // The numeric caps still validate as before.
    assert!(p.apply(model::FLASH_RATE, Value::Float(10.0)).is_err());
    // Reset all restores the safe defaults without asking.
    p.reset_all();
    assert!(!model::flash_limits_off(p.settings()));
}

#[test]
fn opt_outs_reach_the_real_config() {
    let (mut s, _) = temp_store("optout-cfg");
    assert!(s.config().flash.limit_brightness && s.config().flash.limit_rate);
    s.set(model::LIMIT_BRIGHTNESS, Value::Boolean(false))
        .unwrap();
    assert!(!s.config().flash.limit_brightness);
    assert!(s.config().flash.limit_rate);
}
