//! Desk tests: determinism, bounds, physics, hits and chases, preset moves, laser beam moves, memory, edge
//! mode, layouts, colours, fuzz.

use super::*;
use osc_core::config::RigLayout;
use osc_core::rig::MAX_LASER_RAYS;
use osc_core::{Contour, Envelope, PaletteColors};

const FPS: f64 = 60.0;
const BPM: f32 = 174.0;

fn cfg() -> Config {
    toml::from_str(osc_core::config::DEFAULT_TOML).expect("default config parses")
}

/// The default config with the density budget wide open (every fixture lit): for tests of pushes and
/// mappings that are not about density.
fn cfg_full() -> Config {
    let mut c = cfg();
    c.show.desk.budget_curve = vec![[0.0, 1.0], [1.0, 1.0]];
    c
}

/// A config with the rig filled from a layout preset (Phase 14G: the rig comes from `show.rig`).
fn with_layout(c: &mut Config, l: RigLayout) {
    c.show.layout = l;
    c.show.rig = osc_core::config::RigPlacement::preset(l);
}

/// Fixtures the desk lights by itself (blinders are lit only with a FlashLimiter permit).
fn desk_lit(c: &Config) -> usize {
    build_layout(&c.show.rig, 16.0 / 9.0)
        .iter()
        .filter(|s| s.kind != FixtureKind::Blinder)
        .count()
}

fn colors() -> SceneColors {
    SceneColors::from_palette(&PaletteColors::default())
}

fn e(x: f32) -> Envelope {
    Envelope {
        value: x,
        fast: x,
        slow: x,
        delta: 0.0,
    }
}

/// A locked 174 BPM state at time `t` with these band levels.
fn state(t: f64, mids: f32, bass: f32, section: Section) -> MusicState {
    let beat = t * f64::from(BPM) / 60.0;
    let mut s = MusicState {
        time: t,
        tempo_bpm: BPM,
        tempo_conf: 0.9,
        beat_phase: beat.fract() as f32,
        bar_phase: (beat / 4.0).fract() as f32,
        loudness: e(0.6),
        harshness: e(0.3),
        jitter: e(0.3),
        flow: e(0.3),
        novelty: e(0.2),
        section,
        ..MusicState::default()
    };
    for b in [Band::LowMid, Band::Mid, Band::HighMid] {
        s.bands[b as usize] = e(mids);
    }
    for b in [Band::Sub, Band::Bass] {
        s.bands[b as usize] = e(bass);
    }
    s
}

fn ev(kind: EventKind, t: f64) -> Event {
    Event {
        kind,
        strength: 0.8,
        time: t,
    }
}

/// A synthetic groove: kicks on 1 and 3, snares on 2 and 4, hats on 8ths, a sweep and an impact.
fn groove_events(frame: u64) -> Vec<Event> {
    let t = frame as f64 / FPS;
    let prev = (frame.max(1) - 1) as f64 / FPS;
    let spb = 60.0 / f64::from(BPM);
    let mut out = Vec::new();
    let k0 = (prev / (spb / 2.0)).floor() as i64;
    let k1 = (t / (spb / 2.0)).floor() as i64;
    if frame > 0 && k1 > k0 {
        let eighth = k1;
        out.push(ev(EventKind::Hat, t));
        if eighth % 4 == 0 {
            out.push(ev(EventKind::Kick, t));
        }
        if eighth % 4 == 2 {
            out.push(ev(EventKind::Snare, t));
        }
        if eighth % 64 == 30 {
            out.push(ev(EventKind::SweepStart { rising: true }, t));
        }
        if eighth % 64 == 34 {
            out.push(ev(EventKind::SweepEnd, t));
        }
        if eighth % 128 == 64 {
            out.push(ev(EventKind::SubReturn, t));
        }
    }
    out
}

fn run(desk: &mut Desk, frames: u64, edge: bool) -> Vec<RigState> {
    (0..frames)
        .map(|i| {
            let t = i as f64 / FPS;
            let m = 0.5 + 0.4 * (t * 0.7).sin() as f32;
            desk.update(
                t,
                &state(t, m, 0.6, Section::Groove),
                &groove_events(i),
                &colors(),
                edge,
            )
        })
        .collect()
}

fn len(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn angle(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2])
        .clamp(-1.0, 1.0)
        .acos()
}

fn check_bounds(r: &RigState) {
    assert!(usize::from(r.count) <= MAX_FIXTURES);
    assert!((0.0..=1.0).contains(&r.master));
    assert!((0.0..=1.0).contains(&r.haze.density) && (0.0..=1.0).contains(&r.haze.puff));
    for f in &r.fixtures[..usize::from(r.count)] {
        assert!((len(f.direction) - 1.0).abs() < 1e-3, "{:?}", f.direction);
        assert!((0.0..=1.0).contains(&f.intensity), "{}", f.intensity);
        assert!(f.color.iter().all(|c| c.is_finite() && *c >= 0.0));
        assert!(f.beam_angle.is_finite() && f.softness.is_finite());
        let l = &f.laser;
        assert!((1..=MAX_LASER_RAYS as u8).contains(&l.count));
        assert!(l.spread.is_finite() && l.rotation.is_finite() && l.phase.is_finite());
        assert!((0.0..=0.5).contains(&l.amplitude));
        assert!(l.wave.iter().all(|w| (-1.0..=1.0).contains(w)));
    }
}

#[test]
fn deterministic() {
    let mut a = Desk::new(&cfg(), 16.0 / 9.0);
    let mut b = Desk::new(&cfg(), 16.0 / 9.0);
    let ra = run(&mut a, 1200, false);
    let rb = run(&mut b, 1200, false);
    assert_eq!(ra, rb);
    assert_eq!(a.status(), b.status());
}

#[test]
fn outputs_stay_in_bounds() {
    for layout in [RigLayout::Minimal, RigLayout::Club, RigLayout::Arena] {
        let mut c = cfg();
        with_layout(&mut c, layout);
        let mut d = Desk::new(&c, 16.0 / 9.0);
        for r in run(&mut d, 1500, false) {
            check_bounds(&r);
        }
    }
}

#[test]
fn heads_never_exceed_max_speed() {
    let c = cfg();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let rigs = run(&mut d, 2400, false);
    let lim = c.show.desk.head_max_speed / FPS as f32 * 1.5 + 1e-4;
    let mut moved = 0.0f32;
    for w in rigs.windows(2) {
        for (a, b) in w[0].fixtures.iter().zip(&w[1].fixtures) {
            if a.kind == FixtureKind::MovingHead {
                let ang = angle(a.direction, b.direction);
                assert!(
                    ang <= lim,
                    "head jumped {ang} rad in one frame (limit {lim})"
                );
                moved += ang;
            }
        }
    }
    assert!(moved > 1.0, "heads should move: {moved}");
}

#[test]
fn pattern_hit_slot_lights_the_same_fixture() {
    let mut d = pinned(
        &cfg_full(),
        Look {
            lead: Lead::Heads,
            dim: DimPattern::Single,
            ..Look::default()
        },
    );
    let spb = 60.0 / f64::from(BPM);
    let bar = 4.0 * spb;
    let mut chosen = Vec::new();
    let mut prev = RigState::default();
    let mut i = 0u64;
    // Hit on the 6th 16th of bars 2, 5, 9, 17, 30 (different looks by then).
    let targets: Vec<f64> = [2.0, 5.0, 9.0, 17.0, 30.0]
        .iter()
        .map(|b| b * bar + 6.0 * spb / 4.0)
        .collect();
    let end = (31.0 * bar * FPS) as u64;
    let mut looks = Vec::new();
    while i < end {
        let t = i as f64 / FPS;
        let tp = (i.max(1) - 1) as f64 / FPS;
        let evs: Vec<Event> = targets
            .iter()
            .filter(|&&h| h > tp && h <= t)
            .map(|&h| Event {
                kind: EventKind::PatternHit { stream: 1 },
                strength: 0.5,
                time: h,
            })
            .collect();
        let r = d.update(
            t,
            &state(t, 0.0, 0.0, Section::Groove),
            &evs,
            &colors(),
            false,
        );
        if !evs.is_empty() {
            let (k, _) = r.fixtures[..usize::from(r.count)]
                .iter()
                .zip(&prev.fixtures)
                .map(|(a, b)| a.intensity - b.intensity)
                .enumerate()
                .fold((0, f32::MIN), |m, (k, x)| if x > m.1 { (k, x) } else { m });
            chosen.push(k);
            looks.push(d.status().look);
        }
        prev = r;
        i += 1;
    }
    assert_eq!(chosen.len(), 5);
    assert!(chosen.iter().all(|&k| k == chosen[0]), "{chosen:?}");
    assert_eq!(looks.len(), 5);
}

#[test]
fn memory_never_repeats_a_look_over_a_128_bar_groove() {
    let c = cfg();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let bars = 128.0;
    let frames = (bars * 4.0 * 60.0 / f64::from(BPM) * FPS) as u64;
    let mut seq = vec![d.status().look];
    for i in 0..frames {
        let t = i as f64 / FPS;
        d.update(
            t,
            &state(t, 0.5, 0.5, Section::Groove),
            &groove_events(i),
            &colors(),
            false,
        );
        let l = d.status().look;
        if *seq.last().unwrap() != l {
            seq.push(l);
        }
    }
    let s = d.status();
    assert!(s.bar >= 126, "bars {}", s.bar);
    // Every 8–16 bars: 128 bars → 8..=17 looks (incl. the first and the intro → groove change).
    assert!((8..=18).contains(&seq.len()), "{} looks", seq.len());
    for w in seq.windows(2) {
        assert_ne!(w[0], w[1]);
    }
    // Two-back repeats are avoided too (the memory).
    for w in seq.windows(3) {
        assert_ne!(w[0], w[2], "A-B-A");
    }
}

#[test]
fn edge_mode_scales_and_steers_out() {
    let c = cfg();
    let mut a = Desk::new(&c, 16.0 / 9.0);
    let mut b = Desk::new(&c, 16.0 / 9.0);
    let ra = run(&mut a, 600, false);
    let rb = run(&mut b, 600, true);
    assert_eq!(rb[10].master, c.show.edge_intensity);
    assert_eq!(ra[10].master, 1.0);
    let spread = |rs: &[RigState]| {
        let mut s = 0.0;
        for r in &rs[300..] {
            for f in &r.fixtures[..usize::from(r.count)] {
                if f.kind == FixtureKind::MovingHead {
                    // Signed outward pan: towards this head's own side of the stage.
                    s += f.direction[0].atan2(-f.direction[2]) * f.position[0].signum();
                }
            }
        }
        s
    };
    assert!(
        (spread(&rb) - spread(&ra)) / (300.0 * 6.0) > 0.25,
        "edge beams aim outwards by > 0.25 rad: {} vs {}",
        spread(&rb),
        spread(&ra)
    );
}

#[test]
fn layout_switches_live() {
    let mut c = cfg();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let col = colors();
    let n_club = d
        .update(
            0.0,
            &state(0.0, 0.5, 0.5, Section::Groove),
            &[],
            &col,
            false,
        )
        .count;
    with_layout(&mut c, RigLayout::Arena);
    d.set_config(&c);
    let n_arena = d
        .update(
            0.02,
            &state(0.02, 0.5, 0.5, Section::Groove),
            &[],
            &col,
            false,
        )
        .count;
    with_layout(&mut c, RigLayout::Minimal);
    d.set_config(&c);
    let r = d.update(
        0.04,
        &state(0.04, 0.5, 0.5, Section::Groove),
        &[],
        &col,
        false,
    );
    assert!(n_arena > n_club && n_club > r.count);
    check_bounds(&r);
    let mv = d.status();
    c.show.movement = 0.5;
    d.set_config(&c);
    assert_eq!(d.status().look, mv.look, "non-layout changes keep the look");
}

#[test]
fn sound_rule_tints_the_pushed_fixtures() {
    let mut c = cfg();
    let preset = osc_core::ColorPreset {
        sounds: vec![osc_core::color::SoundColorRule {
            sound: osc_core::color::SoundClass::Snare,
            color: osc_core::Color::Hex("#ff0000".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    c.color.presets.insert("red_snare".into(), preset);
    c.color.preset = "red_snare".into();
    assert!(c.color.active().is_some());
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::Heads,
            dim: DimPattern::Backbeat,
            ..Look::default()
        },
    );
    for i in 0..60u64 {
        let t = i as f64 / FPS;
        d.update(
            t,
            &state(t, 0.3, 0.3, Section::Groove),
            &[],
            &colors(),
            false,
        );
    }
    let t = 1.0;
    let r = d.update(
        t,
        &state(t, 0.3, 0.3, Section::Groove),
        &[ev(EventKind::Snare, t)],
        &colors(),
        false,
    );
    let head = r
        .fixtures
        .iter()
        .find(|f| f.kind == FixtureKind::MovingHead)
        .unwrap();
    assert!(head.color[0] > head.color[1] * 2.0, "{:?}", head.color);
    let laser = r
        .fixtures
        .iter()
        .find(|f| f.kind == FixtureKind::Laser)
        .unwrap();
    assert!(
        laser.color[0] < laser.color[1] * 2.0 + 0.1,
        "lasers not pushed, not tinted"
    );
}

#[test]
fn drop_puffs_and_switches_on_the_downbeat() {
    let mut d = Desk::new(&cfg(), 16.0 / 9.0);
    let spb = 60.0 / f64::from(BPM);
    let mut puff = 0.0f32;
    let mut drop_at = None;
    for i in 0..(12.0 * spb * FPS) as u64 {
        let t = i as f64 / FPS;
        let evs = if i == (1.3 * 4.0 * spb * FPS) as u64 {
            vec![ev(EventKind::DropStart, t)]
        } else {
            vec![]
        };
        let r = d.update(
            t,
            &state(t, 0.5, 0.5, Section::BuildUp),
            &evs,
            &colors(),
            false,
        );
        puff = puff.max(r.haze.puff);
        if drop_at.is_none() && d.status().section == Section::Drop {
            drop_at = Some(t);
        }
    }
    assert!(puff > 0.9);
    let at = drop_at.expect("drop look");
    let bars = at / (4.0 * spb);
    assert!(
        (bars - bars.round()).abs() < 0.03,
        "drop look lands on a downbeat: bar {bars}"
    );
}

#[test]
fn fuzz_never_nan() {
    let seed = std::cell::Cell::new(0x1234_5678u64);
    let rnd = || {
        seed.set(util::hash(seed.get()));
        util::unit(seed.get())
    };
    let odd = [f32::NAN, f32::INFINITY, -f32::INFINITY, -5.0, 7.0, 1e30];
    for layout in [RigLayout::Minimal, RigLayout::Club, RigLayout::Arena] {
        let mut c = cfg();
        with_layout(&mut c, layout);
        let mut d = Desk::new(
            &c,
            if rnd() < 0.2 {
                f32::NAN
            } else {
                0.5 + rnd() * 3.0
            },
        );
        let mut t = 0.0f64;
        for _ in 0..3000 {
            t += f64::from(rnd()) * 0.2 - 0.02;
            let pick = |x: f32| {
                if rnd() < 0.03 {
                    odd[(rnd() * 6.0) as usize % 6]
                } else {
                    x
                }
            };
            let mut s = state(
                t,
                pick(rnd()),
                pick(rnd()),
                Section::ALL[(rnd() * 6.0) as usize % 6],
            );
            s.tempo_bpm = pick(rnd() * 250.0);
            s.tempo_conf = pick(rnd());
            s.bar_phase = pick(rnd());
            s.harshness = e(pick(rnd()));
            s.jitter = e(pick(rnd()));
            s.flow = e(pick(rnd()));
            s.novelty = e(pick(rnd()));
            s.sub_pitch_hz = pick(rnd() * 100.0);
            s.sub_pitch_conf = pick(rnd());
            s.silent = rnd() < 0.1;
            let kinds = [
                EventKind::Kick,
                EventKind::Snare,
                EventKind::Hat,
                EventKind::Onset,
                EventKind::Crash,
                EventKind::DropStart,
                EventKind::BreakdownStart,
                EventKind::BuildUpStart,
                EventKind::SubReturn,
                EventKind::PatternHit {
                    stream: (rnd() * 6.0) as u8,
                },
                EventKind::Motif {
                    id: (rnd() * 40.0) as u8,
                },
                EventKind::SweepStart {
                    rising: rnd() < 0.5,
                },
                EventKind::SweepEnd,
                EventKind::Shape {
                    id: (rnd() * 40.0) as u8,
                    contour: Contour::Zigzag,
                },
                EventKind::SectionChange {
                    from: Section::Groove,
                    to: Section::Drop,
                },
            ];
            let evs: Vec<Event> = (0..(rnd() * 4.0) as usize)
                .map(|_| Event {
                    kind: kinds[(rnd() * kinds.len() as f32) as usize % kinds.len()],
                    strength: pick(rnd()),
                    time: if rnd() < 0.02 {
                        f64::NAN
                    } else {
                        t - f64::from(rnd()) * 0.1
                    },
                })
                .collect();
            let tt = if rnd() < 0.01 { f64::NAN } else { t };
            let mut r = d.update(tt, &s, &evs, &colors(), rnd() < 0.3);
            d.resolve_blinders(
                &mut r,
                BlinderGate {
                    enabled: rnd() < 0.8,
                    granted: rnd() < 0.5,
                    ceiling: pick(rnd()),
                },
            );
            check_bounds(&r);
            if rnd() < 0.01 {
                let mut c2 = c.clone();
                with_layout(
                    &mut c2,
                    [RigLayout::Minimal, RigLayout::Club, RigLayout::Arena]
                        [(rnd() * 3.0) as usize % 3],
                );
                d.set_config(&c2);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------ Phase 14E

fn lit(r: &RigState) -> Vec<&Fixture> {
    r.fixtures[..usize::from(r.count)]
        .iter()
        .filter(|f| f.intensity >= 0.05)
        .collect()
}

/// HSV hue (degrees) and saturation.
fn hue_sat(c: [f32; 3]) -> (f32, f32) {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    if mx <= 1e-6 || mx - mn <= 1e-6 {
        return (0.0, 0.0);
    }
    let d = mx - mn;
    let h = if mx == c[0] {
        60.0 * ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if mx == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    (h, d / mx)
}

/// A state with the character knobs set (flow, harshness, jitter, tension) at this tempo.
fn character(
    t: f64,
    bpm: f32,
    section: Section,
    flow: f32,
    harsh: f32,
    jitter: f32,
    tension: f32,
) -> MusicState {
    let beat = t * f64::from(bpm) / 60.0;
    let mut s = state(t, 0.6, 0.6, section);
    s.tempo_bpm = bpm;
    s.beat_phase = beat.fract() as f32;
    s.bar_phase = (beat / 4.0).fract() as f32;
    s.flow = e(flow);
    s.harshness = e(harsh);
    s.jitter = e(jitter);
    s.tension = e(tension);
    s
}

/// Mean lit count over `secs` (after a 4 s settle) for a desk driven by this state and the groove events
/// (or none).
fn mean_lit(c: &Config, secs: f64, events: bool, mk: impl Fn(f64) -> MusicState) -> f32 {
    let mut d = Desk::new(c, 16.0 / 9.0);
    let n = ((4.0 + secs) * FPS) as u64;
    let mut sum = 0.0;
    let mut k = 0.0;
    for i in 0..n {
        let t = i as f64 / FPS;
        let evs = if events { groove_events(i) } else { vec![] };
        let r = d.update(t, &mk(t), &evs, &colors(), false);
        if t >= 4.0 {
            sum += lit(&r).len() as f32;
            k += 1.0;
        }
    }
    sum / k
}

#[test]
fn a_synthetic_drop_is_colourful_and_saturated() {
    // 16 bars of drop with the default (phosphor green) palette: the old show was one pale yellow-green.
    let c = cfg();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let spb = 60.0 / f64::from(BPM);
    let n = (16.0 * 4.0 * spb * FPS) as u64;
    let mut bins = [false; 12];
    let (mut sat, mut w) = (0.0, 0.0);
    for i in 0..n {
        let t = i as f64 / FPS;
        let mut evs = groove_events(i);
        if i == 30 {
            evs.push(ev(EventKind::DropStart, t));
        }
        let r = d.update(
            t,
            &state(t, 0.7, 0.8, Section::Drop),
            &evs,
            &colors(),
            false,
        );
        for f in lit(&r) {
            let (h, s) = hue_sat(f.color);
            sat += s * f.intensity;
            w += f.intensity;
            if s >= 0.25 {
                bins[((h / 30.0) as usize).min(11)] = true;
            }
        }
    }
    let hues = bins.iter().filter(|b| **b).count();
    assert!(hues >= 4, "distinct hues lit in a 16-bar drop: {hues}");
    assert!(
        sat / w >= 0.6,
        "mean saturation of lit fixtures {}",
        sat / w
    );
}

#[test]
fn custom_preset_slots_override_the_show_colours() {
    let mut c = cfg();
    let preset = osc_core::ColorPreset {
        elements: osc_core::color::ElementColors {
            lasers: Some(osc_core::Color::Linear([1.0, 0.0, 0.0])),
            spot_beam: Some(osc_core::Color::Linear([0.0, 0.0, 1.0])),
            ..Default::default()
        },
        ..Default::default()
    };
    c.color.presets.insert("red_lasers".into(), preset);
    c.color.preset = "red_lasers".into();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let mut sc = colors();
    sc.elements[ElementSlot::Lasers as usize] = [1.0, 0.0, 0.0];
    sc.elements[ElementSlot::SpotBeam as usize] = [0.0, 0.0, 1.0];
    let mut r = RigState::default();
    for i in 0..120u64 {
        let t = i as f64 / FPS;
        r = d.update(t, &state(t, 0.5, 0.5, Section::Groove), &[], &sc, false);
    }
    for f in &r.fixtures[..usize::from(r.count)] {
        match f.kind {
            // Both laser groups take the one overridden laser slot.
            FixtureKind::Laser => assert!(
                f.color[0] > 0.5 && f.color[1] < 0.05 && f.color[2] < 0.05,
                "{:?}",
                f.color
            ),
            // Heads take the overridden SpotBeam (Spotlight isn't set, so all heads).
            FixtureKind::MovingHead => {
                assert!(f.color[2] > 0.5 && f.color[0] < 0.05, "{:?}", f.color)
            }
            _ => {}
        }
    }
}

#[test]
fn blinders_take_their_own_colour_then_the_spotlights() {
    let seen = |blinders: Option<[f32; 3]>, spotlight: Option<[f32; 3]>| {
        let mut c = cfg();
        let preset = osc_core::ColorPreset {
            elements: osc_core::color::ElementColors {
                blinders: blinders.map(osc_core::Color::Linear),
                spotlight: spotlight.map(osc_core::Color::Linear),
                ..Default::default()
            },
            ..Default::default()
        };
        c.color.presets.insert("p".into(), preset);
        c.color.preset = "p".into();
        let mut d = Desk::new(&c, 16.0 / 9.0);
        let mut sc = colors();
        for (slot, v) in [
            (ElementSlot::Blinders, blinders),
            (ElementSlot::Spotlight, spotlight),
        ] {
            if let Some(v) = v {
                sc.elements[slot as usize] = v;
            }
        }
        let mut r = RigState::default();
        for i in 0..60u64 {
            let t = i as f64 / FPS;
            r = d.update(t, &state(t, 0.5, 0.5, Section::Groove), &[], &sc, false);
        }
        let f = r.fixtures[..usize::from(r.count)]
            .iter()
            .find(|f| f.kind == FixtureKind::Blinder)
            .expect("a blinder");
        f.color
    };
    let (red, blue) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let both = seen(Some(red), Some(blue));
    assert!(both[0] > 0.5 && both[2] < 0.05, "{both:?}");
    let spot = seen(None, Some(blue));
    assert!(spot[2] > 0.5 && spot[0] < 0.05, "{spot:?}");
    let none = seen(None, None);
    assert!(none[0] > none[2] && none[2] > 0.2, "tungsten: {none:?}");
}

#[test]
fn calm_music_gets_fewer_and_slower_lights_than_busy_music() {
    let c = cfg();
    // Halcyon-like: high flow, low harshness, little jitter, 130 BPM, no onset streams.
    let calm = |t| character(t, 130.0, Section::Groove, 0.9, 0.05, 0.05, 0.0);
    // DnB-like: low flow, harsh, jittery, 174 BPM, a full groove of events.
    let busy = |t| character(t, 174.0, Section::Groove, 0.2, 0.7, 0.7, 0.0);
    let lc = mean_lit(&c, 10.0, false, calm);
    let lb = mean_lit(&c, 10.0, true, busy);
    assert!(lc + 2.0 <= lb, "calm {lc} vs busy {lb} lit");
    // And slower: mean head angular speed.
    let speed = |mk: &dyn Fn(f64) -> MusicState, events: bool| {
        let mut d = Desk::new(&c, 16.0 / 9.0);
        let mut prev: Option<RigState> = None;
        let mut sum = 0.0;
        for i in 0..(12.0 * FPS) as u64 {
            let t = i as f64 / FPS;
            let evs = if events { groove_events(i) } else { vec![] };
            let r = d.update(t, &mk(t), &evs, &colors(), false);
            if let (Some(p), true) = (&prev, t > 2.0) {
                for (a, b) in p
                    .fixtures
                    .iter()
                    .zip(&r.fixtures)
                    .take(usize::from(r.count))
                {
                    if a.kind == FixtureKind::MovingHead {
                        sum += angle(a.direction, b.direction);
                    }
                }
            }
            prev = Some(r);
        }
        sum
    };
    let (sc, sb) = (speed(&calm, false), speed(&busy, true));
    assert!(sc < 0.8 * sb, "head motion calm {sc} vs busy {sb}");
}

#[test]
fn the_rig_dips_before_the_drop_and_explodes_on_it() {
    let c = cfg();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let spb = 60.0 / f64::from(BPM);
    let bar = 4.0 * spb;
    let total = |r: &RigState| -> f32 {
        r.fixtures[..usize::from(r.count)]
            .iter()
            .map(|f| f.intensity)
            .sum()
    };
    // 8 bars of build-up with rising tension, then a drop on the downbeat of bar 8.
    let drop_t = 8.0 * bar;
    let (mut mid, mut nm) = (0.0, 0.0);
    let (mut pre, mut np) = (0.0, 0.0);
    let mut post_peak = 0.0f32;
    for i in 0..((drop_t + 2.0 * bar) * FPS) as u64 {
        let t = i as f64 / FPS;
        let tension = (0.3 + 0.6 * t / drop_t).min(0.95) as f32;
        let (sec, evs) = if t < drop_t {
            (Section::BuildUp, groove_events(i))
        } else {
            let mut v = groove_events(i);
            if t - 1.0 / FPS < drop_t {
                v.push(ev(EventKind::DropStart, t));
            }
            (Section::Drop, v)
        };
        let s = character(t, BPM, sec, 0.3, 0.4, 0.3, tension);
        let r = d.update(t, &s, &evs, &colors(), false);
        let x = total(&r);
        let to_drop = drop_t - t;
        if (6.0 * bar..6.5 * bar).contains(&t) {
            mid += x;
            nm += 1.0;
        }
        if to_drop > 0.0 && to_drop < spb * 0.5 {
            pre += x;
            np += 1.0;
        }
        if (drop_t..drop_t + bar).contains(&t) {
            post_peak = post_peak.max(x);
        }
    }
    let (mid, pre) = (mid / nm, pre / np);
    assert!(
        pre < 0.25 * mid,
        "the rig pulls down before the drop: {pre} vs {mid}"
    );
    // Phase 14F: the drop is a full-rig hit on its downbeat (not a rig left on).
    assert!(
        post_peak > 2.0 * mid,
        "and explodes on it: {post_peak} vs {mid}"
    );
    // Phase 14G: blinders are lit only with a FlashLimiter permit (the Director's), not by the desk alone.
    let n = desk_lit(&c) as f32;
    assert!(
        post_peak > 0.7 * n,
        "the whole rig hits: {post_peak} of {n}"
    );
}

#[test]
fn budget_curve_interpolates() {
    let c = [[0.0, 0.1], [0.5, 0.3], [1.0, 1.0]];
    assert!((budget_share(&c, 0.0) - 0.1).abs() < 1e-6);
    assert!((budget_share(&c, 0.25) - 0.2).abs() < 1e-6);
    assert!((budget_share(&c, 0.75) - 0.65).abs() < 1e-6);
    assert!((budget_share(&c, 1.0) - 1.0).abs() < 1e-6);
    assert!((budget_share(&c, f32::NAN) - 0.1).abs() < 1e-6);
    assert!((budget_share(&[], 0.4) - 0.4).abs() < 1e-6);
}

// ------------------------------------------------------------------------------------------ Phase 14F

/// A desk in a groove with `look` pinned (it never evolves).
fn pinned(c: &Config, look: Look) -> Desk {
    let mut d = Desk::new(c, 16.0 / 9.0);
    d.look = look;
    d.section = Section::Groove;
    d.look_len = u32::MAX;
    d
}

/// The synthetic groove's drum hits only (no sweeps or sub returns).
fn drums(frame: u64) -> Vec<Event> {
    groove_events(frame)
        .into_iter()
        .filter(|e| matches!(e.kind, EventKind::Kick | EventKind::Snare | EventKind::Hat))
        .collect()
}

/// Run `d` from frame `from` for `n` frames in a groove; `evs` gives each frame's events.
fn drive(
    d: &mut Desk,
    from: u64,
    n: u64,
    mids: f32,
    evs: impl Fn(u64) -> Vec<Event>,
) -> Vec<RigState> {
    (from..from + n)
        .map(|i| {
            let t = i as f64 / FPS;
            d.update(
                t,
                &state(t, mids, 0.5, Section::Groove),
                &evs(i),
                &colors(),
                false,
            )
        })
        .collect()
}

fn lit_f(r: &RigState) -> usize {
    r.fixtures[..usize::from(r.count)]
        .iter()
        .filter(|f| f.intensity > 0.1)
        .count()
}

fn kind_of(d: &Desk, g: &[Group]) -> Vec<usize> {
    d.sorted(g)
}

#[test]
fn dark_by_default_without_hits() {
    // A groove with no onsets and no pads, and silence: after the release, every fixture is at exactly 0.
    for silent in [false, true] {
        let mut d = Desk::new(&cfg(), 16.0 / 9.0);
        let rigs: Vec<RigState> = (0..(4.0 * FPS) as u64)
            .map(|i| {
                let t = i as f64 / FPS;
                let mut s = state(t, 0.0, 0.0, Section::Groove);
                s.silent = silent;
                d.update(t, &s, &[], &colors(), false)
            })
            .collect();
        for r in &rigs[(1.0 * FPS) as usize..] {
            for f in &r.fixtures[..usize::from(r.count)] {
                assert_eq!(f.intensity, 0.0, "silent {silent}: {:?} glows", f.kind);
            }
        }
    }
}

#[test]
fn a_hit_lights_the_right_fixtures_and_they_return_to_zero() {
    let mut c = cfg();
    // Phase 14G-1b: this is about hit bumps; lit head moves (which hold a beat or two) are off here.
    c.show.desk.head_glow = 0.0;
    // Backbeat: a snare lights the whole lead group (the heads), nothing else.
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::Heads,
            support: Support::None,
            dim: DimPattern::Backbeat,
            ..Look::default()
        },
    );
    drive(&mut d, 0, 120, 0.0, |_| vec![]);
    let heads = kind_of(&d, &[Group::Heads]);
    let t = 120.0 / FPS;
    let r = drive(&mut d, 120, 1, 0.0, |_| vec![ev(EventKind::Snare, t)]).remove(0);
    for (i, f) in r.fixtures[..usize::from(r.count)].iter().enumerate() {
        if heads.contains(&i) {
            assert!(f.intensity > 0.5, "head {i} snaps on: {}", f.intensity);
        } else {
            assert_eq!(f.intensity, 0.0, "{:?} {i} stays dark", f.kind);
        }
    }
    let after = drive(&mut d, 121, (0.6 * FPS) as u64, 0.0, |_| vec![]);
    let last = after.last().unwrap();
    assert!(
        last.fixtures.iter().all(|f| f.intensity == 0.0),
        "back to black"
    );
    // A quick decay: under half within 80 ms.
    assert!(after[4].fixtures[heads[0]].intensity < 0.5 * r.fixtures[heads[0]].intensity);

    // Bump: a kick lights only the centre pair of heads.
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::Heads,
            dim: DimPattern::Bump,
            ..Look::default()
        },
    );
    drive(&mut d, 0, 120, 0.0, |_| vec![]);
    let r = drive(&mut d, 120, 1, 0.0, |_| vec![ev(EventKind::Kick, t)]).remove(0);
    let on: Vec<usize> = (0..usize::from(r.count))
        .filter(|&i| r.fixtures[i].intensity > 0.1)
        .collect();
    assert_eq!(on, vec![heads[2], heads[3]], "the centre pair");
}

#[test]
fn moves_have_no_overshoot() {
    // Step every head from one preset to another and watch the pan: it must settle without overshooting
    // by more than 2 % of the step (an eased move overshoots by 0).
    let c = cfg();
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::Heads,
            head: HeadMove::Hold,
            presets: [HeadPreset::Down, HeadPreset::Fan],
            sym: Sym::Mirror,
            ..Look::default()
        },
    );
    let pan = |r: &RigState, i: usize| {
        let v = r.fixtures[i].direction;
        v[0].atan2(-v[2])
    };
    let before = drive(&mut d, 0, 120, 0.0, |_| vec![]);
    d.look.presets = [HeadPreset::Fan, HeadPreset::Down];
    // Phase 14G: heads move only on the grid, with the music playing (the next 4-beat landing).
    let spb = 60.0 / f64::from(BPM);
    let after = drive(&mut d, 120, (8.0 * spb * FPS) as u64, 0.3, drums);
    for i in kind_of(&d, &[Group::Heads, Group::FloorHeads]) {
        let (a, b) = (
            pan(before.last().unwrap(), i),
            pan(after.last().unwrap(), i),
        );
        let step = b - a;
        assert!(step.abs() > 0.3, "head {i} moved {step}");
        let over = after
            .iter()
            .map(|r| (pan(r, i) - b) * step.signum())
            .fold(f32::MIN, f32::max);
        assert!(
            over <= 0.02 * step.abs(),
            "head {i} overshoots {over} of {step}"
        );
        // Monotone: never moves backwards.
        for w in after.windows(2) {
            assert!((pan(&w[1], i) - pan(&w[0], i)) * step.signum() >= -1e-5);
        }
        // And still between moves.
        let tail = &after[after.len() - 30..];
        assert!(
            tail.windows(2)
                .all(|w| w[0].fixtures[i].direction == w[1].fixtures[i].direction)
        );
    }
}

#[test]
fn heads_move_as_a_group_on_the_grid() {
    // Phase 14G (replaces "on the beat"): every head move starts on an 8th-note grid point and lands on a
    // beat, each group (truss, floor) moves together, and between moves the heads hold still.
    // Phase 14G-1b: moves are lit, and the truss and the floor heads take turns (call and response): a
    // re-aim every bar, each group every other bar.
    let c = cfg();
    let spb = 60.0 / f64::from(BPM);
    let eighth = spb / 2.0;
    for sym in [Sym::Mirror, Sym::Unison, Sym::Fan, Sym::Ripple] {
        let mut d = pinned(
            &c,
            Look {
                lead: Lead::Heads,
                head: HeadMove::Swap,
                presets: [HeadPreset::Fan, HeadPreset::Cross],
                sym,
                every: 1,
                ..Look::default()
            },
        );
        let rigs = drive(&mut d, 0, (16.0 * 4.0 * spb * FPS) as u64, 0.3, drums);
        let truss = kind_of(&d, &[Group::Heads]);
        let floor = kind_of(&d, &[Group::FloorHeads]);
        // The frame each head starts each move (the first moving frame) and stops (the first still one).
        let spans = |i: usize| -> Vec<(usize, usize)> {
            let mut v = Vec::new();
            let mut start = None;
            for (k, w) in rigs.windows(2).enumerate() {
                let m = w[0].fixtures[i].direction != w[1].fixtures[i].direction;
                match (m, start) {
                    (true, None) => start = Some(k + 1),
                    (false, Some(s0)) => {
                        v.push((s0, k + 1));
                        start = None;
                    }
                    _ => {}
                }
            }
            v
        };
        let (st, sf) = (spans(truss[0]), spans(floor[0]));
        // 16 bars: each group re-aims every other bar (a phrase change can make one turn a no-op).
        for (g, v) in [("truss", &st), ("floor", &sf)] {
            assert!((5..=8).contains(&v.len()), "{sym:?}: {g} moves {}", v.len());
        }
        // They take turns: no truss move overlaps a floor move.
        for a in &st {
            for b in &sf {
                assert!(
                    a.1 <= b.0 || b.1 <= a.0,
                    "{sym:?}: truss {a:?} and floor {b:?} overlap"
                );
            }
        }
        // Every move is lit while it runs.
        for &(a, b) in &st {
            let mid = (a + b) / 2;
            assert!(
                rigs[mid].fixtures[truss[0]].intensity > 0.3,
                "{sym:?}: a dark move"
            );
        }
        for (heads, s0) in [(&truss, &st), (&floor, &sf)] {
            for (n, &i) in heads.iter().enumerate() {
                let si = spans(i);
                assert_eq!(si.len(), s0.len(), "{sym:?}: head {n} makes the same moves");
                for (a, b) in si.iter().zip(s0.iter()) {
                    let lag = a.0.abs_diff(b.0) as f64 / FPS;
                    // Alternate halves: every other head one 8th later.
                    let max = if sym == Sym::Ripple {
                        eighth + 1.0 / FPS
                    } else {
                        1.0 / FPS
                    };
                    assert!(lag <= max, "{sym:?}: head {n} starts {lag} s apart");
                }
                for &(a, b) in &si {
                    // The move began between frames a − 1 and a: an 8th grid point lies there.
                    let (t0, t1) = ((a - 1) as f64 / FPS, a as f64 / FPS);
                    let g = (t1 / eighth).floor() * eighth;
                    assert!(
                        g >= t0 - 1e-6,
                        "{sym:?}: head {n} starts off the grid at {t1}"
                    );
                    // Frame b − 1 is the first one at rest: it landed between frames b − 2 and b − 1, on a
                    // grid point (a beat for the first half).
                    let (l0, l1) = ((b - 2) as f64 / FPS, (b - 1) as f64 / FPS);
                    let gl = (l1 / eighth).floor() * eighth;
                    assert!(
                        gl >= l0 - 1e-6,
                        "{sym:?}: head {n} lands off the grid at {l1}"
                    );
                    if sym != Sym::Ripple {
                        let beat = (l1 / spb).floor() * spb;
                        assert!(beat >= l0 - 1e-6, "{sym:?}: lands off the beat at {l1}");
                    }
                }
            }
        }
        if sym == Sym::Mirror {
            // Mirror pairs: equal and opposite pans about the centre.
            let r = rigs.last().unwrap();
            let pan = |i: usize| {
                let v = r.fixtures[i].direction;
                v[0].atan2(-v[2])
            };
            let truss = kind_of(&d, &[Group::Heads]);
            for (k, (&l, &r)) in truss.iter().zip(truss.iter().rev()).enumerate().take(3) {
                let (a, b) = (pan(l), pan(r));
                assert!((a + b).abs() < 1e-3, "pair {k}: {a} vs {b}");
            }
        }
    }
}

/// The closest distance from point `p` to the ray from `o` along unit `d`.
fn ray_dist(o: [f32; 3], d: [f32; 3], p: [f32; 3]) -> f32 {
    let v = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
    let t = (v[0] * d[0] + v[1] * d[1] + v[2] * d[2]).max(0.0);
    let q = [v[0] - d[0] * t, v[1] - d[1] * t, v[2] - d[2] * t];
    len(q)
}

fn rays(f: &Fixture) -> Vec<[f32; 3]> {
    let mut out = [[0.0; 3]; osc_core::rig::MAX_LASER_RAYS];
    let n = osc_core::rig::laser_rays(f, &mut out);
    out[..n].to_vec()
}

#[test]
fn lasers_converge_on_the_focus_then_separate() {
    let c = cfg();
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::Lasers,
            beam: BeamMove::Converge,
            beams: 2,
            every: 1,
            ..Look::default()
        },
    );
    let spb = 60.0 / f64::from(BPM);
    let lasers = kind_of(&d, &[Group::FloorLasers, Group::TrussLasers]);
    let (mut converged, mut separated) = (0, 0);
    let mut i = 0u64;
    while i < (12.0 * 4.0 * spb * FPS) as u64 {
        let r = drive(&mut d, i, 1, 0.3, drums).remove(0);
        i += 1;
        // Check once each move has landed (a quarter beat after the move boundary).
        let beat = i as f64 / FPS / spb;
        if (beat.fract() - 0.5).abs() > 0.5 / (spb * FPS) || beat < 1.0 {
            continue;
        }
        let focus = FOCI[(usize::from(d.look.rotate) + (d.look_bars / 4) as usize) % FOCI.len()];
        if d.beam_k % 2 == 0 {
            for &k in &lasers {
                let f = &r.fixtures[k];
                for b in rays(f) {
                    let dist = ray_dist(f.position, b, focus);
                    assert!(dist < 0.03, "laser {k} beam misses the focus by {dist} m");
                }
            }
            converged += 1;
        } else {
            for &k in &lasers {
                let rs = rays(&r.fixtures[k]);
                let spread = angle(rs[0], *rs.last().unwrap());
                assert!(spread > 0.5, "laser {k} separates: {spread}");
            }
            separated += 1;
        }
    }
    assert!(converged >= 3 && separated >= 3, "{converged} {separated}");
    assert!(d.status().beam_moves[BM_CONVERGE] >= 3);
    assert!(d.status().beam_moves[BM_SEPARATE] >= 3);
}

#[test]
fn one_beam_splits_into_an_even_fan() {
    let c = cfg();
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::FloorLasers,
            beam: BeamMove::Split,
            beams: 1,
            every: 1,
            ..Look::default()
        },
    );
    let spb = 60.0 / f64::from(BPM);
    let laser = kind_of(&d, &[Group::FloorLasers])[0];
    let rigs = drive(
        &mut d,
        0,
        (4.0 * 4.0 * spb * FPS) as u64,
        0.3,
        groove_events,
    );
    let (mut one, mut fan) = (false, false);
    let mut prev_state = u64::MAX;
    let mut states = Vec::new();
    for (k, r) in rigs.iter().enumerate() {
        let beat = (k + 1) as f64 / FPS / spb;
        if (beat.fract() - 0.5).abs() > 0.5 / (spb * FPS) {
            continue;
        }
        let rs = rays(&r.fixtures[laser]);
        assert_eq!(rs.len(), 5);
        let gaps: Vec<f32> = rs.windows(2).map(|w| angle(w[0], w[1])).collect();
        let total: f32 = gaps.iter().sum();
        if total < 1e-3 {
            one = true;
        } else {
            // Evenly spread.
            let m = total / gaps.len() as f32;
            assert!(gaps.iter().all(|g| (g - m).abs() < 0.08 * m), "{gaps:?}");
            assert!(total > 0.4, "{total}");
            fan = true;
        }
        let st = u64::from(total >= 1e-3);
        if st != prev_state {
            states.push(st);
            prev_state = st;
        }
    }
    assert!(one && fan, "collapsed {one}, fanned {fan}");
    assert!(
        states.len() >= 4,
        "it splits and collapses again and again: {states:?}"
    );
    // The move between is eased, not a jump: the fan opens over several frames.
    let spreads: Vec<f32> = rigs
        .iter()
        .map(|r| {
            let rs = rays(&r.fixtures[laser]);
            angle(rs[0], *rs.last().unwrap())
        })
        .collect();
    let max_step = spreads
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    let full = spreads.iter().copied().fold(0.0f32, f32::max);
    assert!(max_step < 0.6 * full, "{max_step} of {full} in one frame");
}

#[test]
fn the_beam_chase_steps_on_the_hits() {
    let c = cfg();
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::TrussLasers,
            beam: BeamMove::Chase,
            beams: 2,
            rotate: 0,
            ..Look::default()
        },
    );
    let spb = 60.0 / f64::from(BPM);
    let lasers = kind_of(&d, &[Group::TrussLasers]);
    let nb = d.look.beam_count();
    let n = (2.0 * 4.0 * spb * FPS) as u64;
    let rigs = drive(&mut d, 0, n, 0.3, groove_events);
    // Phase 14G: the chase steps on the hits (here hats on 8ths), at most once per 16th slot.
    let hit_frames: Vec<bool> = (0..n).map(|i| !groove_events(i).is_empty()).collect();
    // The chase position across the rig: projector (left to right) × beam.
    let pos = |r: &RigState| -> (usize, usize) {
        let lit: Vec<usize> = lasers
            .iter()
            .enumerate()
            .filter(|&(_, &k)| r.fixtures[k].laser.mask != 0)
            .map(|(p, &k)| p * nb + r.fixtures[k].laser.mask.trailing_zeros() as usize)
            .collect();
        let beams: u32 = lasers
            .iter()
            .map(|&k| r.fixtures[k].laser.mask.count_ones())
            .sum();
        (lit.first().copied().unwrap_or(usize::MAX), beams as usize)
    };
    let mut changes = 0;
    for (k, w) in rigs.windows(2).enumerate().skip(30) {
        let ((a, _), (b, nbeams)) = (pos(&w[0]), pos(&w[1]));
        assert_eq!(nbeams, 1, "one beam at a time across the rig");
        // Only the projector with the beam is lit.
        let on = lasers
            .iter()
            .filter(|&&i| w[1].fixtures[i].intensity > 0.0)
            .count();
        assert_eq!(on, 1, "frame {k}: one projector lit");
        if a != b {
            changes += 1;
            assert!(
                hit_frames[k + 1],
                "frame {}: a chase step without a hit",
                k + 1
            );
            assert_eq!(a.abs_diff(b), 1, "neighbours: {a} -> {b}");
        }
    }
    assert!(changes >= 12, "{changes}");
    // The fans themselves hold still.
    let (r, p) = (rigs.last().unwrap(), &rigs[rigs.len() - 10]);
    for &k in &lasers {
        assert_eq!(r.fixtures[k].laser.beams, p.fixtures[k].laser.beams);
    }
}

#[test]
fn the_tunnel_opens_with_the_bass() {
    let c = cfg();
    let mut d = pinned(
        &c,
        Look {
            lead: Lead::FloorLasers,
            beam: BeamMove::Tunnel,
            ..Look::default()
        },
    );
    let laser = kind_of(&d, &[Group::FloorLasers])[0];
    let spread = |d: &mut Desk, from: u64, bass: f32| {
        let mut r = RigState::default();
        for i in from..from + 120 {
            let t = i as f64 / FPS;
            r = d.update(
                t,
                &state(t, 0.3, bass, Section::Groove),
                &[],
                &colors(),
                false,
            );
        }
        assert_eq!(r.fixtures[laser].laser.shape, LaserShape::Tunnel);
        r.fixtures[laser].laser.spread
    };
    let lo = spread(&mut d, 0, 0.05);
    let hi = spread(&mut d, 120, 0.9);
    let lo2 = spread(&mut d, 240, 0.05);
    assert!(hi > lo + 0.3 && hi > lo2 + 0.3, "{lo} {hi} {lo2}");
}

/// Phase 16: a pinned laser look over `bars` bars of the groove.
fn laser_look(beam: BeamMove, bars: f64) -> (Vec<RigState>, usize, DeskStatus) {
    let mut d = pinned(
        &cfg(),
        Look {
            lead: Lead::FloorLasers,
            beam,
            beams: 1,
            every: 1,
            ..Look::default()
        },
    );
    let laser = kind_of(&d, &[Group::FloorLasers])[0];
    let n = (bars * 240.0 / f64::from(BPM) * FPS) as u64;
    let rigs = drive(&mut d, 0, n, 0.3, drums);
    (rigs, laser, d.status())
}

#[test]
fn laser_sheets_ripple_and_carry_the_bass_outwards() {
    for (beam, shape, count) in [
        (BeamMove::Liquid, LaserShape::Sheet, BM_LIQUID),
        (BeamMove::Wave, LaserShape::Wave, BM_WAVE),
    ] {
        let (rigs, k, status) = laser_look(beam, 8.0);
        assert!(status.beam_moves[count] >= 4, "{beam:?}");
        rigs.iter().for_each(check_bounds);
        let tail = &rigs[60..];
        assert!(tail.iter().all(|r| r.fixtures[k].laser.shape == shape));
        // Lit for a good share of the time, but it rests too.
        let lit = tail.iter().filter(|r| r.fixtures[k].intensity > 0.1);
        let duty = lit.count() as f32 / tail.len() as f32;
        assert!((0.3..0.85).contains(&duty), "{beam:?} duty {duty}");
    }
    // Liquid: the ripple runs steadily, two beats a cycle, with no jumps.
    let (rigs, k, _) = laser_look(BeamMove::Liquid, 8.0);
    let step = f64::from(BPM) / 60.0 / 2.0 / FPS;
    for w in rigs[60..].windows(2) {
        let d = w[1].fixtures[k].laser.phase - w[0].fixtures[k].laser.phase;
        assert!((f64::from(d).rem_euclid(1.0) - step).abs() < 1e-3, "{d}");
    }

    // Wave: a burst of bass starts in the middle and reaches the ends later.
    let mut d = pinned(
        &cfg(),
        Look {
            lead: Lead::FloorLasers,
            beam: BeamMove::Wave,
            ..Look::default()
        },
    );
    let peak = |i: usize, rigs: &[RigState]| {
        (0..rigs.len())
            .max_by(|&a, &b| {
                let v = |r: usize| rigs[r].fixtures[k].laser.wave[i];
                v(a).total_cmp(&v(b))
            })
            .unwrap()
    };
    let rigs: Vec<RigState> = (0..90)
        .map(|i| {
            let t = i as f64 / FPS;
            let bass = if (30..34).contains(&i) { 1.0 } else { 0.1 };
            let s = state(t, 0.3, bass, Section::Groove);
            d.update(t, &s, &[], &colors(), false)
        })
        .collect();
    let (mid, end) = (peak(LASER_WAVE_LEN / 2, &rigs), peak(0, &rigs));
    assert!((30..36).contains(&mid) && end > mid + 10, "{mid} {end}");
}

#[test]
fn scissor_swaps_neighbours_and_roll_turns_the_fan() {
    let spb = 60.0 / f64::from(BPM);
    // One frame per beat, half a beat after it (every move has landed).
    let landed = |rigs: &[RigState]| -> Vec<RigState> {
        (4..rigs.len())
            .map(|b| ((b as f64 + 0.5) * spb * FPS) as usize)
            .take_while(|&i| i < rigs.len())
            .map(|i| rigs[i].clone())
            .collect()
    };
    let (rigs, k, status) = laser_look(BeamMove::Scissor, 8.0);
    assert!(status.beam_moves[BM_SCISSOR] >= 6);
    let mut ups = [0; 2];
    for r in landed(&rigs) {
        let b = rays(&r.fixtures[k]);
        let up = b[0][1] > b[1][1];
        assert_eq!(up, b[2][1] > b[1][1], "neighbours are opposed");
        assert_eq!(up, b[2][1] > b[3][1], "neighbours are opposed");
        ups[usize::from(up)] += 1;
    }
    assert!(ups[0] >= 8 && ups[1] >= 8, "they swap: {ups:?}");

    let (rigs, k, status) = laser_look(BeamMove::Roll, 8.0);
    assert!(status.beam_moves[BM_ROLL] >= 6);
    let (mut flat, mut upright) = (0, 0);
    for r in landed(&rigs) {
        let b = rays(&r.fixtures[k]);
        let d = [b[4][0] - b[0][0], b[4][1] - b[0][1]];
        flat += usize::from(d[1].abs() < 0.05 * d[0].abs());
        // (The projector is panned and tilted, so its "up" leans.)
        upright += usize::from(d[0].abs() < 0.3 * d[1].abs());
    }
    assert!(flat >= 4 && upright >= 4, "flat {flat} upright {upright}");
}

#[test]
fn a_groove_is_mostly_dark_and_never_frozen() {
    let c = cfg();
    let spb = 60.0 / f64::from(BPM);
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let n = (32.0 * 4.0 * spb * FPS) as u64;
    let rigs = drive(&mut d, 0, n, 0.5, groove_events);
    let mut counts: Vec<usize> = rigs[(8.0 * FPS) as usize..].iter().map(lit_f).collect();
    let mean = counts.iter().sum::<usize>() as f32 / counts.len() as f32;
    counts.sort_unstable();
    let median = counts[counts.len() / 2];
    // Phase 14G-1b: lit head moves (a group lit through its move and a beat or two after) raise this from
    // ≤ 3.5: a groove lights a group at a time, about a third of the 22-fixture rig at most.
    assert!(
        mean <= 7.0 && median <= 7,
        "lit mean {mean}, median {median}"
    );
    // Something changes in every 2-bar window.
    let w = (2.0 * 4.0 * spb * FPS) as usize;
    for (k, win) in rigs.chunks(w).enumerate() {
        let changed = win.windows(2).any(|p| p[0] != p[1]);
        assert!(changed, "2-bar window {k} is frozen");
    }
}

#[test]
fn drops_hit_the_full_rig_on_downbeats_and_backbeats_not_continuously() {
    let c = cfg();
    // Phase 14G: blinders are lit only with a FlashLimiter permit (the Director's), not by the desk alone.
    let n_fix = desk_lit(&c);
    let spb = 60.0 / f64::from(BPM);
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let mut lits = Vec::new();
    for i in 0..(5.0 * 4.0 * spb * FPS) as u64 {
        let t = i as f64 / FPS;
        let mut evs = groove_events(i);
        if i == 10 {
            evs.push(ev(EventKind::DropStart, t));
        }
        let r = d.update(
            t,
            &state(t, 0.7, 0.8, Section::Drop),
            &evs,
            &colors(),
            false,
        );
        if t > 4.0 * spb && t < 4.0 * 4.0 * spb {
            lits.push(lit_f(&r));
        }
    }
    let full = lits.iter().filter(|&&k| k == n_fix).count();
    let mean = lits.iter().sum::<usize>() as f32 / lits.len() as f32;
    assert!(full > 0, "full-rig hits");
    assert!(
        mean < 0.5 * n_fix as f32,
        "but not left on: mean {mean} of {n_fix}"
    );
}

// ------------------------------------------------------------------------------------------ Phase 14G

/// A busy synthetic groove: kicks on 1 and 3, accented snares on 2 and 4, ghost snares, hats on 16ths
/// (accented 8ths), and a snare fill in the last beat of every 4th bar.
fn busy_events(frame: u64) -> Vec<Event> {
    let t = frame as f64 / FPS;
    let prev = (frame.max(1) - 1) as f64 / FPS;
    let sixteenth = 60.0 / f64::from(BPM) / 4.0;
    let mut out = Vec::new();
    let (k0, k1) = (
        (prev / sixteenth).floor() as i64,
        (t / sixteenth).floor() as i64,
    );
    if frame == 0 || k1 <= k0 {
        return out;
    }
    let slot = k1 % 64;
    let s = slot % 16;
    let hit = |kind, strength| Event {
        kind,
        strength,
        time: t,
    };
    out.push(hit(EventKind::Hat, if s % 2 == 0 { 0.8 } else { 0.4 }));
    if s == 0 || s == 8 {
        out.push(hit(EventKind::Kick, 0.9));
    }
    if s == 4 || s == 12 || (slot >= 60) {
        out.push(hit(EventKind::Snare, 0.9));
    }
    if s == 7 || s == 15 {
        out.push(hit(EventKind::Snare, 0.25));
    }
    out
}

#[test]
fn blinders_flash_only_with_a_permit_and_twinkle_gently() {
    let c = cfg();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let lamps: Vec<usize> = kind_of(&d, &[Group::Blinders]);
    assert_eq!(lamps.len(), 4);
    let ceiling = 0.85;
    let (mut requests, mut granted_n) = (0, 0);
    let mut last_grant: Option<u64> = None;
    let mut prev = RigState::default();
    for i in 0..(30.0 * FPS) as u64 {
        let t = i as f64 / FPS;
        let evs = busy_events(i);
        let mut r = d.update(
            t,
            &state(t, 0.7, 0.8, Section::Drop),
            &evs,
            &colors(),
            false,
        );
        for &k in &lamps {
            assert_eq!(
                r.fixtures[k].intensity, 0.0,
                "update alone never lights a blinder"
            );
        }
        let req = d.blinder_request();
        let mut granted = false;
        if let Some(q) = req {
            requests += 1;
            assert!(!evs.is_empty(), "a blinder request comes on a hit frame");
            assert!(lamps.iter().any(|&k| q.lamps.contains(k)));
            // Grant every other request.
            granted = requests % 2 == 0;
        }
        d.resolve_blinders(
            &mut r,
            BlinderGate {
                enabled: true,
                granted,
                ceiling,
            },
        );
        for &k in &lamps {
            let (a, b) = (prev.fixtures[k].intensity, r.fixtures[k].intensity);
            assert!(b <= ceiling + 1e-6, "{b}");
            if b > 0.0 && (a == 0.0 || b > a * 1.4) {
                // Snaps on only with a granted request that names it.
                assert!(
                    granted && req.is_some_and(|q| q.lamps.contains(k)),
                    "frame {i}"
                );
                assert!(b > 0.3, "instant on: {b}");
            }
            // Twinkle is small: between frames a lit lamp only decays, with at most ± 15 % shimmer.
            if a > 0.0 && b > 0.0 && !granted {
                assert!(b <= a * (1.15 / 0.85) + 1e-6, "{a} -> {b}");
            }
        }
        if granted {
            granted_n += 1;
            last_grant = Some(i);
        }
        // Back to black within ~0.3 s of the last flash.
        if last_grant.is_some_and(|g| i >= g + (0.3 * FPS) as u64) && !granted {
            let lit = lamps.iter().any(|&k| r.fixtures[k].intensity > 0.0);
            assert!(!lit, "frame {i}: a lamp still lit long after its flash");
        }
        prev = r;
    }
    assert!(requests >= 20, "blinders ask on the hits: {requests}");
    assert!(granted_n >= 10);
    // The desk paces its asks (`blinder_gap_ms`): never more than ~2.2 a second.
    assert!(f64::from(requests) / 30.0 <= 1000.0 / f64::from(c.show.desk.blinder_gap_ms) + 0.5);

    // Strobe off: dark at once, whatever was granted.
    let mut r = d.update(
        30.0,
        &state(30.0, 0.7, 0.8, Section::Drop),
        &[ev(EventKind::SubReturn, 30.0)],
        &colors(),
        false,
    );
    assert!(
        d.blinder_request().is_some(),
        "an impact asks for every lamp"
    );
    d.resolve_blinders(
        &mut r,
        BlinderGate {
            enabled: false,
            granted: true,
            ceiling: 1.0,
        },
    );
    assert!(lamps.iter().all(|&k| r.fixtures[k].intensity == 0.0));
}

/// Far over the recommended 24 fixtures, the desk drives every light: an impact lights all 60 flash
/// lamps, wherever they sit in the fixture list, and nothing but lamps.
#[test]
fn a_full_capacity_rig_flashes_every_lamp() {
    let mut c = cfg();
    let full = osc_core::config::RigSlot {
        spotlights: 12,
        lasers: 12,
        blinders: 12,
        washes: 12,
    };
    c.show.rig = osc_core::config::RigPlacement {
        top: full,
        front: full,
        floor: full,
        sides: full,
    };
    assert!(c.validate().is_ok(), "no limit on the total");
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let lamps: Vec<usize> = kind_of(&d, &[Group::Blinders]);
    assert_eq!(lamps.len(), 60);
    let st = state(1.0, 0.7, 0.8, Section::Drop);
    let mut r = d.update(1.0, &st, &[ev(EventKind::SubReturn, 1.0)], &colors(), false);
    assert_eq!(usize::from(r.count), MAX_FIXTURES);
    let req = d.blinder_request().expect("an impact asks for the lamps");
    for k in 0..MAX_FIXTURES {
        assert_eq!(req.lamps.contains(k), lamps.contains(&k), "fixture {k}");
    }
    d.resolve_blinders(
        &mut r,
        BlinderGate {
            enabled: true,
            granted: true,
            ceiling: 0.85,
        },
    );
    assert!(lamps.iter().all(|&k| r.fixtures[k].intensity > 0.3));
}

/// Phase 14G: the osc-lab desk metrics on synthetic music: head moves start on the 8th grid
/// (`on_grid` ≥ 0.9), lit heads hold still (`hold_still` ≥ 0.6) and dimmer rises land on hit frames
/// (`hit_sync` ≥ 0.9).
#[test]
fn synthetic_music_moves_on_the_grid_holds_still_and_hits_in_sync() {
    let c = cfg();
    let spb = 60.0 / f64::from(BPM);
    let eighth = spb / 2.0;
    for (busy, section) in [(false, Section::Groove), (true, Section::Drop)] {
        let mut d = Desk::new(&c, 16.0 / 9.0);
        let n = (48.0 * 4.0 * spb * FPS) as u64;
        let mut rigs = Vec::new();
        let mut hit = Vec::new();
        for i in 0..n {
            let t = i as f64 / FPS;
            let mut evs = if busy {
                busy_events(i)
            } else {
                groove_events(i)
            };
            if busy && i == 30 {
                evs.push(ev(EventKind::DropStart, t));
            }
            hit.push(!evs.is_empty());
            rigs.push(d.update(t, &state(t, 0.6, 0.7, section), &evs, &colors(), false));
        }
        let heads = kind_of(
            &d,
            &[
                Group::Heads,
                Group::NearHeads,
                Group::FloorHeads,
                Group::SideHeads,
            ],
        );
        let (mut starts, mut on) = (0, 0);
        let (mut lit, mut still) = (0, 0);
        let (mut rises, mut synced) = (0, 0);
        for k in 0..usize::from(rigs[0].count) {
            let mut was = true;
            for (i, w) in rigs.windows(2).enumerate() {
                let (a, b) = (&w[0].fixtures[k], &w[1].fixtures[k]);
                if b.intensity - a.intensity >= 0.2 {
                    rises += 1;
                    synced += usize::from(hit[i] || hit[i + 1]);
                }
                if !heads.contains(&k) {
                    continue;
                }
                let ang = angle(a.direction, b.direction);
                if b.intensity > 0.1 {
                    lit += 1;
                    still += usize::from(ang * (FPS as f32) < 0.05);
                }
                let moving = a.direction != b.direction;
                if moving && !was {
                    starts += 1;
                    let (t0, t1) = (i as f64 / FPS - 0.015, (i + 1) as f64 / FPS + 0.015);
                    let g = (t1 / eighth).floor() * eighth;
                    // An impact snaps the heads on its hit: the first movement shows a frame later.
                    on += usize::from(g >= t0 || hit[i] || hit[i + 1]);
                }
                was = moving;
            }
        }
        let r = |a: usize, b: usize| a as f64 / b.max(1) as f64;
        assert!(starts > 20, "busy {busy}: head moves {starts}");
        assert!(
            r(on, starts) >= 0.9,
            "busy {busy}: on_grid {}",
            r(on, starts)
        );
        assert!(
            r(still, lit) >= 0.6,
            "busy {busy}: hold_still {}",
            r(still, lit)
        );
        // Phase 14G-1b: the moves are seen: most are lit, and the heads are lit a fair share of the time
        // (not dark, not always on).
        let (moves, lit_moves) = d.status().head_moves;
        assert!(
            r(lit_moves as usize, moves as usize) >= 0.7,
            "busy {busy}: lit moves {lit_moves} of {moves}"
        );
        let head_frames = heads.len() * (rigs.len() - 1);
        let duty = r(lit, head_frames);
        assert!(
            (0.15..=0.5).contains(&duty),
            "busy {busy}: head duty {duty}"
        );
        assert!(
            r(synced, rises) >= 0.9,
            "busy {busy}: hit_sync {}",
            r(synced, rises)
        );
    }
}
