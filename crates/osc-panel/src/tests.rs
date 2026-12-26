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
    for tab in [
        Tab::Simple,
        Tab::Show,
        Tab::Cathedral,
        Tab::Colours,
        Tab::Dmx,
        Tab::Advanced,
        Tab::About,
    ] {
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
    // The DMX tab with lights: one that moves, one that is missing from the rig, over the network.
    let lights: Value = "fixtures = [{ channels = [\"pan\", \"tilt\", \"dimmer\", \"7\"] }, { follow = \"front.wash.9\" }]"
        .parse::<toml::Table>()
        .unwrap()["fixtures"]
        .clone();
    p.apply("dmx.fixtures", lights).unwrap();
    p.tab = Tab::Dmx;
    for output in ["usb", "artnet"] {
        p.apply("dmx.output", Value::String(output.into())).unwrap();
        for i in 0..2 {
            p.dmx_light = i;
            frames(&mut p, 2);
        }
    }
    p.tab = Tab::Advanced;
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

// ------------------------------------------------------------------------------ Phase 13: Colours tab

mod colours {
    use super::*;
    use crate::colours::{PickTarget, PromptKind};
    use crate::presets::{self as pm, Selection};
    use egui::Color32;
    use osc_core::color::{Color, CycleTrigger, ElementSlot, GradientMode, SoundClass};
    use osc_core::scene::Palette;

    fn colours_panel(name: &str) -> (Panel, PathBuf) {
        let (s, path) = temp_store(name);
        let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
        p.tab = Tab::Colours;
        (p, path)
    }

    #[test]
    fn new_preset_edit_save_and_reload() {
        let (mut p, path) = colours_panel("colours-flow");
        p.apply("director.palette", Value::String("prodigy".into()))
            .unwrap();
        assert_eq!(p.colors_selection(), Selection::Builtin(Palette::Prodigy));
        // [New…] proposes a free name from the built-in and activates the new preset.
        p.colors_prompt(PromptKind::New);
        assert_eq!(p.colors.prompt.as_ref().unwrap().text, "prodigy-custom");
        p.colors.prompt.as_mut().unwrap().text = "ice".into();
        p.colors_prompt_ok().unwrap();
        assert_eq!(p.colors_selection(), Selection::Custom("ice".into()));
        assert_eq!(p.settings().preset("ice").unwrap().base, Palette::Prodigy);
        // The user's example, through the editor's own operations.
        pm::apply_gradient_preset(&mut p.colors.draft.scope, 0);
        p.colors.draft.cycle.trigger = CycleTrigger::Drop;
        pm::add_rule(&mut p.colors.draft.sounds, pm::rule_examples()[0].1.clone());
        p.colors_commit();
        assert_eq!(p.colors.error, None);
        // Picker: OK sets the colour; "Use base colour" unsets it.
        p.colors_pick(PickTarget::Element(ElementSlot::Lasers));
        assert!(p.colors.picker.as_ref().unwrap().base.is_some());
        p.colors_pick_done(Some(Color32::from_rgb(0xff, 0x40, 0xc0)));
        let saved = p.settings().preset("ice").unwrap();
        assert_eq!(saved.elements.lasers, Some(Color::Hex("#ff40c0".into())));
        assert_eq!(saved.scope.mode, GradientMode::Radial);
        assert_eq!(saved.sounds[0].sound, SoundClass::Kick);
        p.colors_pick(PickTarget::Element(ElementSlot::Lasers));
        p.colors_pick_done(None);
        assert_eq!(p.settings().preset("ice").unwrap().elements.lasers, None);
        // Debounced save lands on disk with the preset and the activation.
        p.flush(true);
        let r = Store::open(&path).unwrap();
        assert_eq!(r.preset("ice"), p.settings().preset("ice"));
        assert_eq!(r.config().color.preset, "ice");
        // An invalid edit is refused inline and not stored.
        p.colors.draft.scope.stops.truncate(1);
        p.colors_commit();
        assert!(p.colors.error.as_deref().unwrap().contains("stops"));
        assert_eq!(p.settings().preset("ice").unwrap().scope.stops.len(), 2);
        frames(&mut p, 2);
    }

    #[test]
    fn builtins_offer_save_as_and_presets_rename_duplicate_delete() {
        let (mut p, _) = colours_panel("colours-ops");
        // Editing a built-in marks it edited and writes nothing.
        pm::set_mode(&mut p.colors.draft, GradientMode::Vertical, Color32::GREEN);
        p.colors_sync();
        pm::set_mode(&mut p.colors.draft, GradientMode::Vertical, Color32::GREEN);
        p.colors_commit();
        assert!(p.colors.edited_builtin);
        assert!(p.settings().presets().is_empty());
        frames(&mut p, 1);
        // Save as new keeps the edits.
        p.colors_prompt(PromptKind::SaveAs);
        p.colors_prompt_ok().unwrap();
        let name = "phosphor_green-custom".to_string();
        assert_eq!(p.colors_selection(), Selection::Custom(name.clone()));
        assert_eq!(
            p.settings().preset(&name).unwrap().scope.mode,
            GradientMode::Vertical
        );
        // Duplicate, rename (taken names refused, prompt stays open), delete with confirm.
        p.colors_prompt(PromptKind::Duplicate);
        p.colors_prompt_ok().unwrap();
        let dup = format!("{name}-copy");
        assert_eq!(p.colors_selection(), Selection::Custom(dup.clone()));
        p.colors_prompt(PromptKind::Rename);
        p.colors.prompt.as_mut().unwrap().text = name.clone();
        assert!(p.colors_prompt_ok().is_err());
        assert!(p.colors.prompt.is_some());
        p.colors.prompt.as_mut().unwrap().text = "glacier".into();
        p.colors_prompt_ok().unwrap();
        assert_eq!(p.settings().presets(), ["glacier", name.as_str()]);
        assert_eq!(p.settings().str_at(pm::ACTIVE_PRESET), "glacier");
        p.colors.confirm_delete = true;
        frames(&mut p, 2);
        p.colors_delete();
        assert_eq!(p.settings().presets(), [name.as_str()]);
        assert_eq!(
            p.colors_selection(),
            Selection::Builtin(Palette::PhosphorGreen),
            "deleting the active preset goes back to the built-in"
        );
        // Every dialog draws.
        p.colors_select(&Selection::Custom(name));
        for t in [
            PickTarget::Element(ElementSlot::Scope),
            PickTarget::Stop(0),
            PickTarget::Cycle(0),
            PickTarget::Rule(0),
        ] {
            p.colors_pick(t);
            frames(&mut p, 1);
            p.colors.picker = None;
        }
        p.colors_prompt(PromptKind::Rename);
        frames(&mut p, 1);
    }
}

#[test]
fn show_tab_on_the_real_store() {
    use crate::show;
    let (s, path) = temp_store("show");
    let host = MockHost {
        message: "stage light: High quality".into(),
        ..Default::default()
    };
    let mut p = Panel::new(Box::new(s), Box::new(host));
    p.tab = Tab::Show;
    frames(&mut p, 2);
    // The tier from the status line is shown while running on auto.
    assert_eq!(p.stage_tier.as_deref(), Some("High"));
    // Every style, layout and quality draws and lands in the real config.
    for st in show::STYLES {
        show::choose(&mut p, show::STYLE, st.value);
        for l in show::LAYOUTS {
            show::choose(&mut p, show::LAYOUT, l.value);
            frames(&mut p, 1);
        }
    }
    show::choose(&mut p, show::QUALITY, "medium");
    assert_eq!(p.stage_tier, None);
    show::choose(&mut p, show::STYLE, "hybrid");
    p.apply(show::FOG, show::LOOKS[2].value_at(0.8)).unwrap();
    p.apply("display.mode", Value::String("edge".into()))
        .unwrap();
    frames(&mut p, 2);
    p.flush(true);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("style = \"hybrid\""), "{saved}");
    assert!(saved.contains("layout = \"arena\""), "{saved}");
    assert!(saved.contains("quality = \"medium\""), "{saved}");
    assert!(saved.contains("fog = 0.8"), "{saved}");
    let cfg = Store::open(&path).unwrap().config();
    assert_eq!(cfg.show.style, osc_core::rig::ShowStyle::Hybrid);
    assert_eq!(cfg.show.layout, osc_core::config::RigLayout::Arena);
    assert_eq!(cfg.show.quality, osc_core::config::ShowQuality::Medium);
    assert!((cfg.show.fog - 0.8).abs() < 1e-6);
    // The Simple tab's style line draws too.
    p.tab = Tab::Simple;
    frames(&mut p, 1);
}

#[test]
fn rig_editor_writes_valid_toml_to_the_real_store() {
    use crate::rig;
    use osc_core::config::{RigLayout, RigPlacement};
    let (s, path) = temp_store("rig");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    p.tab = Tab::Show;
    frames(&mut p, 2);
    for l in [RigLayout::Arena, RigLayout::Minimal, RigLayout::Arena] {
        rig::apply_preset(&mut p, l);
        assert_eq!(p.simple_error, None, "{l:?}");
        frames(&mut p, 1);
    }
    // Arena is the recommended 24: more can still be added, and the grid still draws.
    let arena = rig::placement(p.settings());
    assert!(!rig::over_recommended(&arena));
    for si in 0..4 {
        for ki in 0..4 {
            rig::step(&mut p, si, ki, 1);
        }
    }
    let over = rig::placement(p.settings());
    assert_eq!(over.total(), arena.total() + 20);
    assert!(rig::over_recommended(&over));
    frames(&mut p, 1);
    rig::apply_preset(&mut p, RigLayout::Minimal);
    rig::apply_preset(&mut p, RigLayout::Arena);
    // A custom edit: one fewer front spotlight, one more floor blinder.
    rig::step(&mut p, 1, 0, -1);
    rig::step(&mut p, 2, 2, 1);
    assert_eq!(rig::matching_preset(&rig::placement(p.settings())), None);
    frames(&mut p, 1);
    p.flush(true);
    let saved = std::fs::read_to_string(&path).unwrap();
    let doc: toml::Table = saved.parse().expect("saved settings parse as TOML");
    assert_eq!(
        doc["show"]["rig"]["floor"]["blinders"].as_integer(),
        Some(1),
        "{saved}"
    );
    assert!(saved.contains("layout = \"arena\""), "{saved}");
    // The layered file loads and validates.
    let cfg = Store::open(&path).unwrap().config();
    cfg.validate().unwrap();
    let mut want = RigPlacement::preset(RigLayout::Arena);
    want.front.spotlights -= 1;
    want.floor.blinders += 1;
    assert_eq!(cfg.show.rig, want);
    assert_eq!(cfg.show.layout, RigLayout::Arena);
    // Back to Club: back to the shipped rig, nothing about it left in the file.
    rig::apply_preset(&mut p, RigLayout::Club);
    p.flush(true);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("[show.rig"), "{saved}");
    assert_eq!(
        Store::open(&path).unwrap().config().show.rig,
        RigPlacement::default()
    );
}

#[test]
fn the_cathedral_and_the_visualiser_take_turns() {
    let (s, path) = temp_store("cathedral");
    let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
    p.tab = Tab::Cathedral;
    // A restart key of the Cathedral's doesn't concern the running visualiser.
    p.apply("cathedral.fullscreen", Value::Boolean(true))
        .unwrap();
    p.apply("cathedral.brightness", Value::Float(1.2)).unwrap();
    assert_eq!(p.restart_keys, ["cathedral.fullscreen"]);
    frames(&mut p, 2);
    p.cathedral_start();
    assert!(p.cathedral_status.running && !p.status.running);
    assert!(path.exists(), "saved before starting");
    frames(&mut p, 2);
    p.apply("cathedral.fullscreen", Value::Boolean(false))
        .unwrap();
    frames(&mut p, 2);
    p.cathedral_restart();
    assert!(p.restart_keys.is_empty());
    p.host_start();
    assert!(!p.cathedral_status.running && p.status.running);
    let c = Store::open(&path).unwrap().config();
    assert_eq!(c.cathedral.brightness, 1.2);
}
