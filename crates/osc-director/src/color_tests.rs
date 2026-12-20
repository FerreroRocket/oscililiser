//! Phase 13: custom colour presets through the Director.

use super::*;
use osc_core::color::{ColorConfig, GradientMode, rotate_hue};
use osc_core::scene::Spawn;
use osc_core::{Color, ElementSlot, Envelope, SceneColors};

fn config_with(preset_toml: &str) -> Config {
    let mut cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
    // These tests look at the spawned accents, which only the Classic style emits (Phase 14D).
    cfg.show.style = ShowStyle::Classic;
    if !preset_toml.is_empty() {
        cfg.color = toml::from_str::<toml::Value>(preset_toml)
            .unwrap()
            .get("color")
            .unwrap()
            .clone()
            .try_into::<ColorConfig>()
            .unwrap();
    }
    cfg.validate().expect("test preset validates");
    cfg
}

fn env(x: f32) -> Envelope {
    Envelope {
        value: x,
        fast: x,
        slow: x,
        delta: 0.0,
    }
}

/// A locked 174 BPM state at `t`.
fn locked(t: f64, section: Section) -> MusicState {
    let period = 60.0 / 174.0;
    let beats = t / period;
    MusicState {
        time: t,
        frame: (t * 187.5) as u64,
        tempo_bpm: 174.0,
        tempo_conf: 0.95,
        beat_phase: beats.fract() as f32,
        bar_phase: (beats / 4.0).fract() as f32,
        next_beat_at: ((t / period).floor() + 1.0) * period,
        section,
        loudness: env(0.7),
        loudness_lufs: -10.0,
        flow: env(0.5),
        jitter: env(0.5),
        harshness: env(0.3),
        ..Default::default()
    }
}

fn ev(kind: EventKind, strength: f32, time: f64) -> Event {
    Event {
        kind,
        strength,
        time,
    }
}

fn hex(s: &str) -> [f32; 3] {
    Color::Hex(s.into()).to_linear().unwrap()
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
}

const FPS: f64 = 60.0;

/// Run frames `from..to` (frame indices at FPS), with `events` delivered at the frame that reaches them.
fn run(
    d: &mut Director,
    from: usize,
    to: usize,
    section: impl Fn(f64) -> Section,
    events: &[Event],
) -> Vec<SceneParams> {
    (from..to)
        .map(|i| {
            let t = i as f64 / FPS;
            let prev = (i as f64 - 1.0) / FPS;
            let due: Vec<Event> = events
                .iter()
                .filter(|e| e.time > prev && e.time <= t)
                .copied()
                .collect();
            d.direct(&locked(t, section(t)), &due, t, (1.0 / FPS) as f32)
        })
        .collect()
}

#[test]
fn no_preset_reproduces_the_palette_exactly() {
    let cfg = config_with("");
    let mut d = Director::new(&cfg);
    let mut evs = Vec::new();
    for i in 0..200 {
        let t = i as f64 * 0.1;
        evs.push(ev(EventKind::Snare, 0.9, t));
        evs.push(ev(EventKind::Hat, 0.7, t + 0.05));
        evs.push(ev(EventKind::Kick, 1.0, t + 0.02));
    }
    evs.push(ev(EventKind::DropStart, 1.0, 5.0));
    let frames = run(
        &mut d,
        0,
        1200,
        |t| {
            if t > 5.0 {
                Section::Drop
            } else {
                Section::Groove
            }
        },
        &evs,
    );
    for p in &frames {
        assert_eq!(p.scene_colors, SceneColors::from_palette(&p.colors));
        assert!(p.spawns.iter().all(|s| s.color.is_none()));
        assert_eq!(p.strobe.color, p.colors.strobe);
    }
    // and the mapping is the one the renderer drew before Phase 13
    let p = &frames[600];
    let sc = &p.scene_colors;
    assert_eq!(sc.get(ElementSlot::Scope), p.colors.beam);
    assert_eq!(sc.get(ElementSlot::Lasers), p.colors.accent);
    assert_eq!(sc.get(ElementSlot::Flares), p.colors.flash_tint);
    assert_eq!(sc.scope_mode, GradientMode::Solid);
    assert_eq!(sc.scope_tint_mix, 0.0);
    assert!(sc.is_varied(ElementSlot::Spotlight));
}

const OVERRIDE: &str = r##"
[color]
preset = "pink"
[color.presets.pink]
base = "prodigy"
elements.lasers = "#ff40c0"
elements.background = [0.0, 0.0, 0.004]
elements.spotlight = "#00ff00"
"##;

#[test]
fn element_overrides_on_top_of_the_base_palette() {
    let cfg = config_with(OVERRIDE);
    let mut d = Director::new(&cfg);
    let frames = run(&mut d, 0, 300, |_| Section::Groove, &[]);
    let p = frames.last().unwrap();
    // the base palette is the preset's, whatever director.palette says
    let prodigy = cfg.palettes.prodigy;
    assert!(close(p.colors.accent, prodigy.accent));
    let sc = &p.scene_colors;
    let base = SceneColors::from_palette(&p.colors);
    assert_eq!(sc.get(ElementSlot::Lasers), hex("#ff40c0"));
    assert_eq!(sc.get(ElementSlot::Background), [0.0, 0.0, 0.004]);
    assert_eq!(sc.get(ElementSlot::Spotlight), hex("#00ff00"));
    assert!(
        !sc.is_varied(ElementSlot::Spotlight),
        "a set colour is drawn as is"
    );
    assert!(sc.is_varied(ElementSlot::SpotBeam));
    for slot in ElementSlot::ALL {
        if !matches!(
            slot,
            ElementSlot::Lasers | ElementSlot::Background | ElementSlot::Spotlight
        ) {
            assert_eq!(
                sc.get(slot),
                base.get(slot),
                "{slot:?} from the base palette"
            );
        }
    }
}

const RADIAL: &str = r##"
[color]
preset = "ice"
[color.presets.ice]
scope.mode = "radial"
scope.stops = [{ at = 0.0, color = "#3060ff" }, { at = 0.4, color = [0.5, 0.0, 1.0] }, { at = 1.0, color = "#9030ff" }]
"##;

#[test]
fn gradient_passes_through_in_linear_rgb() {
    let mut d = Director::new(&config_with(RADIAL));
    let p = run(&mut d, 0, 10, |_| Section::Groove, &[]).pop().unwrap();
    let sc = &p.scene_colors;
    assert_eq!(sc.scope_mode, GradientMode::Radial);
    assert_eq!(sc.scope_stop_count, 3);
    assert_eq!(sc.scope_stops[0], (0.0, hex("#3060ff")));
    assert_eq!(sc.scope_stops[1], (0.4, [0.5, 0.0, 1.0]));
    assert_eq!(sc.scope_stops[2], (1.0, hex("#9030ff")));
    assert!(!sc.scope_is_solid());
    assert_eq!(sc.scope_at(0.0), hex("#3060ff"));
}

const DROP_RAINBOW: &str = r##"
[color]
preset = "rb"
[color.presets.rb]
scope.mode = "horizontal"
scope.stops = [{ at = 0.0, color = [1.0, 0.0, 0.0] }, { at = 1.0, color = [0.0, 0.0, 1.0] }]
cycle.trigger = "drop"
cycle.style = "rainbow"
cycle.step_degrees = 60
cycle.glide_ms = 0
"##;

#[test]
fn rainbow_on_drop_advances_exactly_once_per_drop() {
    let mut d = Director::new(&config_with(DROP_RAINBOW));
    let red = [1.0, 0.0, 0.0];
    // drop 1 at 5 s: DropStart *and* the section change; drop 2 at 20 s: the section change only
    let section = |t: f64| {
        if (5.0..12.0).contains(&t) || t >= 20.0 {
            Section::Drop
        } else {
            Section::Breakdown
        }
    };
    let evs = [
        ev(EventKind::DropStart, 1.0, 5.0),
        ev(
            EventKind::SectionChange {
                from: Section::BuildUp,
                to: Section::Drop,
            },
            1.0,
            5.0,
        ),
        // a late re-announcement of the same drop
        ev(EventKind::DropStart, 0.8, 6.0),
    ];
    let frames = run(&mut d, 0, 1800, section, &evs);
    let hue_at = |t: f64| frames[(t * FPS) as usize].scene_colors.scope_stops[0].1;
    assert!(close(hue_at(4.9), red));
    assert!(
        close(hue_at(5.1), rotate_hue(red, 60.0)),
        "{:?}",
        hue_at(5.1)
    );
    assert!(close(hue_at(11.0), rotate_hue(red, 60.0)), "still one step");
    assert!(close(hue_at(19.9), rotate_hue(red, 60.0)));
    assert!(close(hue_at(20.1), rotate_hue(red, 120.0)), "second drop");
    assert!(close(hue_at(29.9), rotate_hue(red, 120.0)));
    // the other stop rotates with it; the scope element too (target = scope)
    let sc = &frames[1500].scene_colors;
    assert!(close(
        sc.scope_stops[1].1,
        rotate_hue([0.0, 0.0, 1.0], 120.0)
    ));
}

#[test]
fn cycle_glides() {
    let cfg = config_with(&DROP_RAINBOW.replace("glide_ms = 0", "glide_ms = 500"));
    let mut d = Director::new(&cfg);
    let evs = [ev(EventKind::DropStart, 1.0, 1.0)];
    let frames = run(&mut d, 0, 180, |_| Section::Groove, &evs);
    let c = |i: usize| frames[i].scene_colors.scope_stops[0].1;
    let red = [1.0, 0.0, 0.0];
    assert!(close(c(60), red));
    assert!(
        !close(c(75), red) && !close(c(75), rotate_hue(red, 60.0)),
        "mid-glide"
    );
    assert!(close(c(95), rotate_hue(red, 60.0)));
}

#[test]
fn continuous_cycle_follows_the_clock() {
    let cfg = config_with(&DROP_RAINBOW.replace("\"drop\"", "\"continuous\"").replace(
        "cycle.glide_ms = 0",
        "cycle.period_s = 2.0\ncycle.target = \"all\"\nelements.lasers = [1.0, 0.0, 0.0]",
    ));
    let mut d = Director::new(&cfg);
    let frames = run(&mut d, 0, 240, |_| Section::Groove, &[]);
    let red = [1.0, 0.0, 0.0];
    for (i, deg) in [(30usize, 90.0f32), (60, 180.0), (90, 270.0), (150, 90.0)] {
        let sc = &frames[i].scene_colors;
        assert!(close(sc.scope_stops[0].1, rotate_hue(red, deg)), "{i}");
        // target "all": the lasers rotate too, background and strobe never
        assert!(
            close(sc.get(ElementSlot::Lasers), rotate_hue(red, deg)),
            "{i}"
        );
        let base = SceneColors::from_palette(&frames[i].colors);
        assert_eq!(sc.get(ElementSlot::Strobe), base.get(ElementSlot::Strobe));
        assert_eq!(
            sc.get(ElementSlot::Background),
            base.get(ElementSlot::Background)
        );
    }
}

#[test]
fn stops_style_steps_through_its_colours_on_beats() {
    let cfg = config_with(
        r##"
[color]
preset = "st"
[color.presets.st]
cycle.trigger = "beat"
cycle.style = "stops"
cycle.colors = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
cycle.glide_ms = 0
"##,
    );
    let mut d = Director::new(&cfg);
    let frames = run(&mut d, 0, 600, |_| Section::Groove, &[]);
    let cols = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut beats = 0usize;
    for (i, p) in frames.iter().enumerate().skip(1) {
        if p.beat.beat_phase < frames[i - 1].beat.beat_phase - 0.5 {
            beats += 1;
        }
        let want = cols[beats % 3];
        assert_eq!(p.scene_colors.get(ElementSlot::Scope), want, "frame {i}");
        // only the scope (target = scope)
        assert_eq!(
            p.scene_colors.get(ElementSlot::Lasers),
            SceneColors::from_palette(&p.colors).get(ElementSlot::Lasers)
        );
    }
    assert!(beats >= 15, "{beats}");
}

const KICK_RULES: &str = r##"
[color]
preset = "k"
[color.presets.k]
[[color.presets.k.sounds]]
sound = "snare"
min_strength = 0.7
color = "#88ccff"
target = "effects"
[[color.presets.k.sounds]]
sound = "kick"
min_strength = 0.7
color = "#88ccff"
target = "scope"
hold_ms = 150
mix = 0.8
[[color.presets.k.sounds]]
sound = "hat"
min_strength = 0.9
color = "#ff0000"
target = "both"
hold_ms = 0
mix = 1.0
"##;

fn spawns(frames: &[SceneParams]) -> Vec<Spawn> {
    frames.iter().flat_map(|p| p.spawns.clone()).collect()
}

#[test]
fn sound_rules_colour_the_spawns_of_their_event_only() {
    let mut d = Director::new(&config_with(KICK_RULES));
    let blue = hex("#88ccff");
    let evs = [
        ev(EventKind::Snare, 0.9, 1.0), // strong: coloured zigzag
        ev(EventKind::Hat, 0.6, 1.0),   // no rule matches: palette laser
        ev(EventKind::Snare, 0.5, 2.0), // too weak for the rule
        ev(EventKind::Onset, 0.8, 2.5), // other sound
    ];
    let frames = run(&mut d, 0, 200, |_| Section::Groove, &evs);
    let at = |t: f64| {
        let i = (t * FPS).round() as usize;
        frames[i].spawns.clone()
    };
    let s1 = at(1.0);
    let zig: Vec<_> = s1.iter().filter(|s| s.kind == SpawnKind::Zigzag).collect();
    let las: Vec<_> = s1.iter().filter(|s| s.kind == SpawnKind::Laser).collect();
    assert!(!zig.is_empty() && !las.is_empty(), "{s1:?}");
    assert!(zig.iter().all(|s| s.color == Some(blue)));
    assert!(las.iter().all(|s| s.color.is_none()));
    assert!(at(2.0).iter().all(|s| s.color.is_none()));
    assert!(at(2.5).iter().all(|s| s.color.is_none()));
    // a scope-only rule colours no spawns
    let mut d = Director::new(&config_with(KICK_RULES));
    let frames = run(
        &mut d,
        0,
        100,
        |_| Section::Groove,
        &[ev(EventKind::Kick, 1.0, 1.0)],
    );
    assert!(spawns(&frames).iter().all(|s| s.color.is_none()));
}

#[test]
fn scope_tint_holds_then_fades_and_newer_rules_replace_older() {
    let mut d = Director::new(&config_with(KICK_RULES));
    let blue = hex("#88ccff");
    let evs = [ev(EventKind::Kick, 0.9, 1.0), ev(EventKind::Hat, 0.95, 3.0)];
    let fps = 240.0;
    let frames: Vec<SceneParams> = (0..1000)
        .map(|i| {
            let t = i as f64 / fps;
            let due: Vec<Event> = evs
                .iter()
                .filter(|e| e.time > t - 1.0 / fps && e.time <= t)
                .copied()
                .collect();
            d.direct(&locked(t, Section::Groove), &due, t, (1.0 / fps) as f32)
        })
        .collect();
    let at = |t: f64| frames[(t * fps).round() as usize].scene_colors;
    assert_eq!(at(0.99).scope_tint_mix, 0.0);
    for t in [1.0, 1.05, 1.14] {
        assert_eq!(at(t).scope_tint_mix, 0.8, "{t}");
        assert_eq!(at(t).scope_tint, blue);
    }
    let mid = at(1.225).scope_tint_mix;
    assert!((mid - 0.4).abs() < 0.03, "half-way through the fade: {mid}");
    assert!(at(1.26).scope_tint_mix > at(1.28).scope_tint_mix);
    assert_eq!(at(1.31).scope_tint_mix, 0.0);
    // hat rule (target both, hold 0): replaces it and fades at once
    let p = at(3.0);
    assert_eq!(p.scope_tint, hex("#ff0000"));
    assert!(p.scope_tint_mix > 0.9);
    assert_eq!(at(3.2).scope_tint_mix, 0.0);
    // replaced mid-hold
    let mut d = Director::new(&config_with(KICK_RULES));
    let evs = [
        ev(EventKind::Kick, 0.9, 1.0),
        ev(EventKind::Hat, 0.95, 1.05),
    ];
    let frames = run(&mut d, 0, 70, |_| Section::Groove, &evs);
    assert_eq!(frames[64].scene_colors.scope_tint, hex("#ff0000"));
}

#[test]
fn presets_switch_live() {
    let mut cfg = config_with("");
    let mut d = Director::new(&cfg);
    run(&mut d, 0, 120, |_| Section::Groove, &[]);
    cfg.color = config_with(OVERRIDE).color;
    d.set_config(&cfg);
    let frames = run(&mut d, 120, 240, |_| Section::Groove, &[]);
    let pink = hex("#ff40c0");
    let mid = frames[10].scene_colors.get(ElementSlot::Lasers);
    assert!(!close(mid, pink), "crossfades");
    assert_eq!(frames[100].scene_colors.get(ElementSlot::Lasers), pink);
    // a changed gradient applies too
    cfg.color = config_with(RADIAL).color;
    d.set_config(&cfg);
    let frames = run(&mut d, 240, 300, |_| Section::Groove, &[]);
    assert_eq!(frames[0].scene_colors.scope_mode, GradientMode::Radial);
    // and back to the built-in palette
    cfg.color = ColorConfig::default();
    d.set_config(&cfg);
    let frames = run(&mut d, 300, 600, |_| Section::Groove, &[]);
    let p = frames.last().unwrap();
    assert_eq!(p.scene_colors, SceneColors::from_palette(&p.colors));
}

const EVERYTHING: &str = r##"
[color]
preset = "all"
[color.presets.all]
base = "amber"
elements.lasers = "#ff40c0"
elements.strobe = "#4080ff"
scope.mode = "amplitude"
scope.stops = [{ at = 0.0, color = "#3060ff" }, { at = 0.5, color = [3.0, 0.0, 0.0] }, { at = 1.0, color = "#9030ff" }]
cycle.trigger = "impact"
cycle.style = "rainbow"
cycle.step_degrees = 37
cycle.target = "all"
[[color.presets.all.sounds]]
sound = "any"
min_strength = 0.3
color = "#88ccff"
target = "both"
[[color.presets.all.sounds]]
sound = "sweep"
color = [0.0, 2.0, 0.0]
[[color.presets.all.sounds]]
sound = "bass"
color = "#ffffff"
target = "scope"
hold_ms = 2000
mix = 1.0
"##;

#[test]
fn fuzzed_presets_stay_sane_and_deterministic() {
    let cfg = config_with(EVERYTHING);
    let go = || {
        let mut d = Director::new(&cfg);
        let mut x: u64 = 0x5EED_C010;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 40) as f32 / (1u64 << 24) as f32
        };
        let kinds = [
            EventKind::Kick,
            EventKind::Snare,
            EventKind::Hat,
            EventKind::Onset,
            EventKind::Crash,
            EventKind::DropStart,
            EventKind::SubReturn,
            EventKind::SweepStart { rising: true },
            EventKind::SweepEnd,
            EventKind::PatternHit { stream: 0 },
            EventKind::PatternHit { stream: 2 },
            EventKind::Motif { id: 3 },
        ];
        let mut t = 0.0f64;
        let mut out = Vec::new();
        for i in 0..6000 {
            let dt = 1.0 / (30.0 + rnd() * 300.0);
            t += f64::from(dt);
            let mut s = locked(t, Section::ALL[(i / 400) % Section::ALL.len()]);
            s.harshness = env(rnd());
            let mut evs = Vec::new();
            for &k in &kinds {
                if rnd() < 0.08 {
                    evs.push(ev(k, rnd() * 1.4 - 0.1, t - f64::from(rnd()) * 0.03));
                }
            }
            if i == 3000 {
                // a seek
                t -= 5.0;
            }
            let p = d.direct(&s, &evs, t, dt);
            let sc = &p.scene_colors;
            let ok = |c: [f32; 3]| c.iter().all(|x| x.is_finite() && *x >= 0.0);
            assert!(sc.elements.iter().all(|&c| ok(c)), "{sc:?}");
            assert!(
                sc.scope_stops
                    .iter()
                    .all(|s| ok(s.1) && (0.0..=1.0).contains(&s.0))
            );
            assert!(ok(sc.scope_tint) && (0.0..=1.0).contains(&sc.scope_tint_mix));
            assert!(p.spawns.iter().all(|s| s.color.is_none_or(ok)));
            assert!((0.0..=1.0).contains(&p.strobe.level));
            assert_eq!(p.strobe.color, sc.get(ElementSlot::Strobe));
            out.push(p);
        }
        out
    };
    let a = go();
    assert!(a.iter().any(|p| p.spawns.iter().any(|s| s.color.is_some())));
    assert!(a.iter().any(|p| p.scene_colors.scope_tint_mix > 0.0));
    assert_eq!(a, go());
}

#[test]
fn edits_to_the_active_preset_apply_on_the_next_frame() {
    let mut cfg = config_with(OVERRIDE);
    let mut d = Director::new(&cfg);
    run(&mut d, 0, 60, |_| Section::Groove, &[]);
    let p = cfg.color.presets.get_mut("pink").unwrap();
    p.elements.lasers = Some(Color::Hex("#00ff00".into()));
    p.scope.mode = GradientMode::Vertical;
    p.scope.stops = config_with(RADIAL).color.presets["ice"].scope.stops.clone();
    p.sounds = config_with(KICK_RULES).color.presets["k"].sounds.clone();
    d.set_config(&cfg);
    let frames = run(
        &mut d,
        60,
        62,
        |_| Section::Groove,
        &[ev(EventKind::Kick, 0.9, 61.0 / FPS)],
    );
    let sc = &frames[0].scene_colors;
    assert_eq!(
        sc.get(ElementSlot::Lasers),
        hex("#00ff00"),
        "no fade for an edit"
    );
    assert_eq!(sc.scope_mode, GradientMode::Vertical);
    assert_eq!(sc.scope_stop_count, 3);
    assert_eq!(
        frames[1].scene_colors.scope_tint_mix, 0.8,
        "the new kick rule"
    );
    // the cycle too
    let p = cfg.color.presets.get_mut("pink").unwrap();
    p.cycle.trigger = osc_core::color::CycleTrigger::Continuous;
    p.cycle.period_s = 2.0;
    d.set_config(&cfg);
    let f = run(&mut d, 62, 63, |_| Section::Groove, &[]);
    let want = rotate_hue(
        frames[0].scene_colors.scope_stops[0].1,
        360.0 * ((62.0 / FPS) / 2.0) as f32,
    );
    assert!(close(f[0].scene_colors.scope_stops[0].1, want));
}
