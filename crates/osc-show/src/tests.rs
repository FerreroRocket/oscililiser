//! Desk tests: determinism, bounds, physics, modulators, event pushes, memory, edge mode, layouts, fuzz.

use super::*;
use osc_core::config::RigLayout;
use osc_core::{Envelope, PaletteColors};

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
        c.show.layout = layout;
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
fn head_dimmers_follow_the_mids() {
    let mut d = Desk::new(&cfg(), 16.0 / 9.0);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for i in 0..3600u64 {
        let t = i as f64 / FPS;
        let m = 0.5 + 0.45 * (t * 1.3).sin() as f32;
        let r = d.update(t, &state(t, m, 0.3, Section::Drop), &[], &colors(), false);
        let heads: Vec<f32> = r.fixtures[..usize::from(r.count)]
            .iter()
            .filter(|f| f.kind == FixtureKind::MovingHead)
            .map(|f| f.intensity)
            .collect();
        if i > 120 {
            xs.push(m);
            ys.push(heads.iter().sum::<f32>() / heads.len() as f32);
        }
    }
    let r = corr(&xs, &ys);
    assert!(r > 0.6, "head dimmer vs mids correlation {r}");
}

#[test]
fn floor_lasers_follow_the_bass_and_tunnel_follows_bass() {
    let mut d = Desk::new(&cfg(), 16.0 / 9.0);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for i in 0..3600u64 {
        let t = i as f64 / FPS;
        let b = 0.5 + 0.45 * (t * 0.9).sin() as f32;
        let r = d.update(t, &state(t, 0.3, b, Section::Groove), &[], &colors(), false);
        let fl: Vec<f32> = r.fixtures[..usize::from(r.count)]
            .iter()
            .filter(|f| f.kind == FixtureKind::Laser && f.position[1] < 0.0)
            .map(|f| f.intensity)
            .collect();
        if i > 120 {
            xs.push(b);
            ys.push(fl.iter().sum::<f32>() / fl.len() as f32);
        }
    }
    assert!(corr(&xs, &ys) > 0.6, "{}", corr(&xs, &ys));
}

fn corr(x: &[f32], y: &[f32]) -> f32 {
    let n = x.len() as f32;
    let (mx, my) = (x.iter().sum::<f32>() / n, y.iter().sum::<f32>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx) * (a - mx);
        syy += (b - my) * (b - my);
    }
    sxy / (sxx * syy).sqrt().max(1e-9)
}

#[test]
fn snare_hits_head_dimmers_within_one_frame() {
    let c = cfg_full();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let quiet = |t| state(t, 0.0, 0.0, Section::Groove);
    let mut last = RigState::default();
    for i in 0..300u64 {
        let t = i as f64 / FPS;
        last = d.update(t, &quiet(t), &[], &colors(), false);
    }
    let head_max = |r: &RigState| {
        r.fixtures[..usize::from(r.count)]
            .iter()
            .filter(|f| f.kind == FixtureKind::MovingHead)
            .map(|f| f.intensity)
            .fold(0.0f32, f32::max)
    };
    let before = head_max(&last);
    let t = 300.0 / FPS;
    let hit = d.update(t, &quiet(t), &[ev(EventKind::Snare, t)], &colors(), false);
    let t2 = 301.0 / FPS;
    let after = d.update(t2, &quiet(t2), &[], &colors(), false);
    let peak = head_max(&hit);
    // (Phase 14E: pushes are softened by up to 40 % in calm music.)
    let soft = 1.0 - 0.4 * d.status().calm;
    assert!(
        peak >= c.show.desk.snare_push * 0.85 * soft,
        "{before} -> {peak}"
    );
    assert!(peak > before + 0.3);
    assert!(head_max(&after) <= peak, "the peak is on the hit frame");
}

#[test]
fn pattern_hit_slot_lights_the_same_fixture() {
    let mut d = Desk::new(&cfg_full(), 16.0 / 9.0);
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
    assert!(
        looks.windows(2).any(|w| w[0] != w[1]),
        "looks changed meanwhile"
    );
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
    c.show.layout = RigLayout::Arena;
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
    c.show.layout = RigLayout::Minimal;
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
fn never_static_even_in_silence() {
    let mut d = Desk::new(&cfg(), 16.0 / 9.0);
    let mut prev: Option<RigState> = None;
    for i in 0..600u64 {
        let t = i as f64 / FPS;
        let s = MusicState {
            time: t,
            silent: true,
            ..MusicState::default()
        };
        let r = d.update(t, &s, &[], &colors(), false);
        if let Some(p) = prev {
            let moved = r.fixtures[..usize::from(r.count)]
                .iter()
                .zip(&p.fixtures)
                .any(|(a, b)| angle(a.direction, b.direction) > 1e-5);
            assert!(moved, "frame {i} is static");
        }
        prev = Some(r);
    }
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
    let mut d = Desk::new(&c, 16.0 / 9.0);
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
        c.show.layout = layout;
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
            let r = d.update(tt, &s, &evs, &colors(), rnd() < 0.3);
            check_bounds(&r);
            if rnd() < 0.01 {
                let mut c2 = c.clone();
                c2.show.layout = [RigLayout::Minimal, RigLayout::Club, RigLayout::Arena]
                    [(rnd() * 3.0) as usize % 3];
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
fn the_budget_lights_fewer_fixtures_in_a_breakdown_than_in_a_drop() {
    let c = cfg();
    let n = build_layout(c.show.layout, 16.0 / 9.0).len() as f32;
    let bd = mean_lit(&c, 8.0, true, |t| state(t, 0.5, 0.2, Section::Breakdown));
    let intro = mean_lit(&c, 8.0, false, |t| state(t, 0.4, 0.2, Section::Intro));
    let mut drop = 0.0;
    {
        let mut d = Desk::new(&c, 16.0 / 9.0);
        let mut k = 0.0;
        for i in 0..(6.0 * FPS) as u64 {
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
            if t > 1.0 && t < 4.0 {
                drop += lit(&r).len() as f32;
                k += 1.0;
            }
        }
        drop /= k;
    }
    assert!((1.0..=4.0).contains(&bd), "breakdown lit {bd}");
    assert!((1.0..=4.0).contains(&intro), "intro lit {intro}");
    assert!(drop >= 0.9 * n, "the drop is the full rig: {drop} of {n}");
}

#[test]
fn dark_fixtures_are_off_not_idling() {
    let c = cfg();
    let mut d = Desk::new(&c, 16.0 / 9.0);
    let mut r = RigState::default();
    for i in 0..(6.0 * FPS) as u64 {
        let t = i as f64 / FPS;
        r = d.update(
            t,
            &state(t, 0.4, 0.2, Section::Intro),
            &groove_events(i),
            &colors(),
            false,
        );
    }
    let on = r.fixtures[..usize::from(r.count)]
        .iter()
        .filter(|f| f.intensity > 0.0)
        .count();
    assert!(on <= 4, "{on} fixtures glowing in an intro");
    assert!(on >= 1, "an ambient fixture stays on");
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
    let (mut post, mut nq) = (0.0, 0.0);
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
        if (drop_t + 0.05..drop_t + bar).contains(&t) {
            post += x;
            nq += 1.0;
        }
    }
    let (mid, pre, post) = (mid / nm, pre / np, post / nq);
    assert!(
        pre < 0.25 * mid,
        "the rig pulls down before the drop: {pre} vs {mid}"
    );
    assert!(post > 1.3 * mid, "and explodes on it: {post} vs {mid}");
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
