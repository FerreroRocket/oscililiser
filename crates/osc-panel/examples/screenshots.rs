//! Render the control panel offscreen with the mock store/host and write PNGs.
//!
//! ```text
//! WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless \
//!   cargo run --release -p osc-panel --example screenshots [-- out_dir [colours]]
//! ```
//! With `show`, only the Phase 14E Show-tab shots are written (`-- docs/img/phase14 show`).
//! With `rig`, only the Phase 14G rig-editor shots are written (`-- docs/img/phase14/14g rig`).
//! With `dmx`, only the DMX-tab shots are written (`-- docs/img/dmx dmx`).
//! With `cathedral`, only the Phase 16 Cathedral-tab shots are written (default and minimum window size).
//! With `colours`, only the Phase 13 Colours-tab shots are written (e.g. `-- docs/img/phase13 colours`).

use osc_core::color::{
    Color, ColorPreset, CycleStyle, CycleTrigger, ElementSlot, GradientMode, GradientStop,
};
use osc_panel::colours::PickTarget;
use osc_panel::mock::{MockHost, MockStore};
use osc_panel::offscreen::Offscreen;
use osc_panel::presets;
use osc_panel::{Panel, Tab};
use std::path::Path;
use toml::Value;

const SIZE: [u32; 2] = [900, 700];

fn panel() -> Panel {
    Panel::new(Box::new(MockStore::new()), Box::new(MockHost::default()))
}

const TALL: [u32; 2] = [900, 800];
/// The window's minimum size.
const MIN: [u32; 2] = [820, 600];

fn save(path: &Path, rgba: &[u8]) {
    save_sized(path, rgba, SIZE);
}

fn save_sized(path: &Path, rgba: &[u8], size: [u32; 2]) {
    let f = std::fs::File::create(path).expect("create png");
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), size[0], size[1]);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()
        .and_then(|mut w| w.write_image_data(rgba))
        .expect("write png");
    println!("wrote {}", path.display());
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "docs/img/phase12".into());
    let out = Path::new(&out);
    std::fs::create_dir_all(out).expect("out dir");
    let mut off = Offscreen::new().expect("offscreen GPU");
    let t = Some(0.1); // cursor-blink phase: on
    if std::env::args().nth(2).as_deref() == Some("show") {
        show(&mut off, out, t);
        return;
    }
    if std::env::args().nth(2).as_deref() == Some("rig") {
        rig(&mut off, out, t);
        return;
    }
    if std::env::args().nth(2).as_deref() == Some("dmx") {
        dmx(&mut off, out, t);
        return;
    }
    if std::env::args().nth(2).as_deref() == Some("cathedral") {
        cathedral(&mut off, out, t);
        return;
    }
    if std::env::args().nth(2).as_deref() == Some("colours") {
        colours(&mut off, out, t);
        return;
    }

    // 1. Simple tab, defaults.
    let mut p = panel();
    save(
        &out.join("simple.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 1b. Simple tab in 3D, default and minimum window size.
    let mut p = panel();
    p.apply("render.stereo", Value::String("side_by_side".into()))
        .unwrap();
    for (name, size) in [("simple_3d", SIZE), ("simple_3d_min", MIN)] {
        save_sized(
            &out.join(format!("{name}.png")),
            &off.render(&mut p, size, 3, vec![], t),
            size,
        );
    }

    // 2. Simple tab, edge mode, a lowered flash rate and a nudged feel slider.
    let mut p = panel();
    p.apply("display.mode", Value::String("edge".into()))
        .unwrap();
    p.apply("flash.max_per_second", Value::Float(2.0)).unwrap();
    p.apply("audio.sync_out.enabled", Value::Boolean(true))
        .unwrap();
    p.apply("analysis.impact.min_contrast_db", Value::Float(4.4))
        .unwrap();
    p.apply("director.palette", Value::String("prodigy".into()))
        .unwrap();
    save(
        &out.join("simple_edge.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 3. Advanced: analysis.impact with one overridden key and one validation error.
    let mut p = panel();
    p.tab = Tab::Advanced;
    p.section = "analysis.impact".into();
    p.commit_text("analysis.impact.min_contrast_db", "9");
    p.commit_text("analysis.impact.min_void_db", "15 dB?");
    save(
        &out.join("advanced_impact.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 3b. Advanced search.
    let mut p = panel();
    p.tab = Tab::Advanced;
    p.search = "delay".into();
    p.apply("display.mode", Value::String("fullscreen".into()))
        .unwrap();
    save(
        &out.join("advanced_search.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 4. Reset-confirm dialog.
    let mut p = panel();
    p.tab = Tab::Advanced;
    p.section = "flash".into();
    p.commit_text("flash.max_per_second", "2");
    p.commit_text("flash.strobe_enabled", "false");
    p.commit_text("director.accents.gate_percentile", "0.45");
    p.confirm_reset = true;
    save(
        &out.join("reset_confirm.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 4b. Turning a flash limit off: the photosensitivity confirm dialog (unticked on the Simple tab).
    let mut p = panel();
    p.apply("flash.limit_rate", Value::Boolean(false)).unwrap();
    assert_eq!(p.confirm_opt_out.as_deref(), Some("flash.limit_rate"));
    save(
        &out.join("flash_limit_confirm.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 4c. Simple tab with both flash limits off (confirmed): warnings and the greyed rate slider.
    let mut p = panel();
    for k in ["flash.limit_brightness", "flash.limit_rate"] {
        p.apply(k, Value::Boolean(false)).unwrap();
        p.confirm_opt_out();
    }
    save(
        &out.join("simple_limits_off.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 5. About.
    let mut p = panel();
    p.tab = Tab::About;
    save(
        &out.join("about.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );
}

/// Phase 14E: the Show tab (defaults: Stage), with Scope selected, the Simple tab's style line, and the
/// Advanced tab's grouped `[show.desk]`.
fn show(off: &mut Offscreen, out: &Path, t: Option<f64>) {
    use osc_panel::mock::MockHost;
    let host = MockHost {
        message: "stage light: Medium quality".into(),
        ..MockHost::default()
    };
    let mut p = Panel::new(Box::new(MockStore::new()), Box::new(host));
    p.tab = Tab::Show;
    save(
        &out.join("panel_show.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    let mut p = panel();
    p.tab = Tab::Show;
    for (k, v) in [
        ("show.style", Value::String("scope".into())),
        ("show.layout", Value::String("arena".into())),
        ("show.movement", Value::Float(1.25)),
        ("display.mode", Value::String("edge".into())),
    ] {
        p.apply(k, v).unwrap();
    }
    p.restart_keys.clear(); // as if the visualiser was restarted into edge mode
    save(
        &out.join("panel_show_scope.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    let mut p = panel();
    p.tab = Tab::Show;
    p.apply("show.style", Value::String("oscilliscape".into()))
        .unwrap();
    save(
        &out.join("panel_show_oscilliscape.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );
    save_sized(
        &out.join("panel_show_oscilliscape_min.png"),
        &off.render(&mut p, MIN, 3, vec![], t),
        MIN,
    );
    p.tab = Tab::Simple;
    save_sized(
        &out.join("panel_show_oscilliscape_simple_min.png"),
        &off.render(&mut p, MIN, 3, vec![], t),
        MIN,
    );

    let mut p = panel();
    p.apply("show.style", Value::String("hybrid".into()))
        .unwrap();
    save(
        &out.join("panel_show_simple.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    let mut p = panel();
    p.tab = Tab::Advanced;
    p.section = "show.desk".into();
    save(
        &out.join("panel_show_desk.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );
}

/// Phase 14G: the Show tab's rig placement editor (default Club, a full custom rig, Arena under
/// Classic) and the Advanced tab's `[show.rig]`.
fn rig(off: &mut Offscreen, out: &Path, t: Option<f64>) {
    let mut p = panel();
    p.tab = Tab::Show;
    save(
        &out.join("panel_rig_club.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // Custom and full: floor blinders instead of top washes, a head on each side tower (24 = the recommended maximum).
    let mut p = panel();
    p.tab = Tab::Show;
    for (k, v) in [
        ("show.rig.top.washes", 0),
        ("show.rig.floor.blinders", 2),
        ("show.rig.sides.spotlights", 1),
    ] {
        p.apply(k, Value::Integer(v)).unwrap();
    }
    save(
        &out.join("panel_rig_custom_full.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // Over the recommended maximum: amber total and note, + still works.
    for (k, v) in [
        ("show.rig.top.spotlights", 12),
        ("show.rig.floor.lasers", 6),
    ] {
        p.apply(k, Value::Integer(v)).unwrap();
    }
    save(
        &out.join("panel_rig_over_recommended.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    let mut p = panel();
    p.tab = Tab::Show;
    for (k, v) in [
        ("show.rig.top.spotlights", 6),
        ("show.rig.top.lasers", 2),
        ("show.rig.top.washes", 0),
        ("show.rig.front.spotlights", 2),
        ("show.rig.sides.spotlights", 1),
        ("show.layout", -1),
    ] {
        if v >= 0 {
            p.apply(k, Value::Integer(v)).unwrap();
        } else {
            p.apply(k, Value::String("arena".into())).unwrap();
        }
    }
    p.apply("show.style", Value::String("classic".into()))
        .unwrap();
    save(
        &out.join("panel_rig_arena_classic.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    let mut p = panel();
    p.tab = Tab::Advanced;
    p.section = "show.rig".into();
    save(
        &out.join("panel_rig_advanced.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );
}

/// The user's example: radial blue → purple, a rainbow step on every drop, strong kicks light blue.
fn ice() -> ColorPreset {
    let mut p = presets::builtin_preset(osc_core::scene::Palette::Prodigy);
    *presets::element_mut(&mut p.elements, ElementSlot::Lasers) =
        Some(Color::Hex("#ff40c0".into()));
    *presets::element_mut(&mut p.elements, ElementSlot::Flares) =
        Some(Color::Hex("#88ccff".into()));
    presets::apply_gradient_preset(&mut p.scope, 0);
    p.cycle.trigger = CycleTrigger::Drop;
    p.cycle.style = CycleStyle::Rainbow;
    p.cycle.step_degrees = 60.0;
    p.sounds.push(presets::rule_examples()[0].1.clone());
    p
}

fn colours_panel() -> Panel {
    let mut p = panel();
    p.tab = Tab::Colours;
    p.apply("director.palette", Value::String("prodigy".into()))
        .unwrap();
    let s = p.settings_mut();
    s.set_preset("ice", &ice()).unwrap();
    s.set_preset(
        "acid-house",
        &presets::builtin_preset(osc_core::scene::Palette::PhosphorGreen),
    )
    .unwrap();
    p.apply(presets::ACTIVE_PRESET, Value::String("ice".into()))
        .unwrap();
    p
}

fn colours(off: &mut Offscreen, out: &Path, t: Option<f64>) {
    // 1. The Colours tab with the custom preset.
    // Taller than the default window so the sound rules show too (the tab scrolls at 900×640).
    let mut p = colours_panel();
    save_sized(
        &out.join("colours.png"),
        &off.render(&mut p, TALL, 3, vec![], t),
        TALL,
    );

    // 2. The colour picker dialog, on Lasers.
    let mut p = colours_panel();
    p.colors_sync();
    p.colors_pick(PickTarget::Element(ElementSlot::Lasers));
    save(
        &out.join("colour_picker.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 3. The gradient editor mid-edit: a third stop added, selected and being dragged.
    let mut p = colours_panel();
    p.colors_sync();
    {
        let d = &mut p.colors.draft;
        d.scope.mode = GradientMode::Horizontal;
        d.scope.stops = vec![
            GradientStop {
                at: 0.0,
                color: Color::Hex("#3060ff".into()),
            },
            GradientStop {
                at: 0.42,
                color: Color::Hex("#20e0c0".into()),
            },
            GradientStop {
                at: 1.0,
                color: Color::Hex("#9030ff".into()),
            },
        ];
    }
    p.colors_commit();
    p.colors.stop_sel = Some(1);
    p.colors.stop_drag = Some(1);
    save(
        &out.join("gradient_edit.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 4. An edited built-in: read-only, offers Save as new preset.
    let mut p = panel();
    p.tab = Tab::Colours;
    p.colors_sync();
    presets::set_mode(
        &mut p.colors.draft,
        GradientMode::Vertical,
        egui::Color32::from_rgb(0x40, 0xff, 0x60),
    );
    p.colors_commit();
    save(
        &out.join("colours_builtin.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );
}

/// Phase 16: the Cathedral tab, idle with defaults, and running with coloured and picked lamps.
fn cathedral(off: &mut Offscreen, out: &Path, t: Option<f64>) {
    use osc_panel::cathedral::{Pick, paint, pick};
    for (name, size) in [("default", SIZE), ("min", MIN)] {
        let mut p = panel();
        p.tab = Tab::Cathedral;
        save_sized(
            &out.join(format!("cathedral_{name}.png")),
            &off.render(&mut p, size, 3, vec![], t),
            size,
        );
        let mut host = MockHost {
            running: false,
            ..MockHost::default()
        };
        host.cathedral = true;
        let mut p = Panel::new(Box::new(MockStore::new()), Box::new(host));
        p.tab = Tab::Cathedral;
        for (what, rgb) in [
            (Pick::Left, [0xff, 0x2f, 0xd0]),
            (Pick::Triforium, [0xff, 0x8a, 0x1e]),
            (Pick::Apse, [0x2d, 0xff, 0x6e]),
        ] {
            pick(&mut p.cathedral.selected, what);
            paint(&mut p, Some(rgb));
        }
        pick(&mut p.cathedral.selected, Pick::Chapels);
        pick(&mut p.cathedral.selected, Pick::Alternate);
        p.apply("cathedral.theme", Value::String("ember".into()))
            .unwrap();
        // A restart key while running: the restart bar takes some height.
        p.apply("cathedral.fullscreen", Value::Boolean(true))
            .unwrap();
        save_sized(
            &out.join(format!("cathedral_running_{name}.png")),
            &off.render(&mut p, size, 3, vec![], t),
            size,
        );
    }
}

fn dmx(off: &mut Offscreen, out: &Path, t: Option<f64>) {
    let mut p = panel();
    p.tab = Tab::Dmx;
    save(
        &out.join("panel_dmx_empty.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );
    let lights = r#"
        [[l]]
        name = "Head left"
        follow = "floor.spotlight.1"
        channels = ["pan", "tilt", "dimmer", "red", "green", "blue", "white", "0", "0"]
        dimmer_range = [8, 134]
        [[l]]
        name = "Head right"
        follow = "floor.spotlight.4"
        address = 10
        channels = ["pan", "tilt", "dimmer", "red", "green", "blue", "white", "0", "0"]
        dimmer_range = [8, 134]
        [[l]]
        name = "Par behind the big sofa"
        follow = "left.blinder.1"
        address = 19
        channels = ["dimmer", "red", "green", "blue", "0", "0", "0"]
    "#;
    let lights = lights.parse::<toml::Table>().expect("lights")["l"].clone();
    p.apply("dmx.fixtures", lights).unwrap();
    p.apply("dmx.enabled", Value::Boolean(true)).unwrap();
    for (name, i, size) in [
        ("panel_dmx_head.png", 0, SIZE),
        ("panel_dmx_par.png", 2, SIZE),
        ("panel_dmx_min.png", 0, MIN),
        ("panel_dmx_aim.png", 0, [SIZE[0], 1100]),
    ] {
        p.dmx_light = i;
        let test = i64::from(name.contains("aim"));
        p.apply("dmx.test", Value::Integer(test)).unwrap();
        save_sized(
            &out.join(name),
            &off.render(&mut p, size, 3, vec![], t),
            size,
        );
    }
}
