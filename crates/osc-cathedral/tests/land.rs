//! Reactive environments: the land's own show over a whole simulated song.
mod common;

use common::*;
use osc_cathedral::{Conductor, Input};
use osc_core::cathedral::{CathedralState, LandShape, LandShow};
use osc_core::{MusicState, VoiceFrame};
use std::collections::HashSet;

fn run(on: bool) -> (Song, Vec<Frame>) {
    let song = song(174.0, &ARRANGEMENT);
    let mut c = Conductor::new(&config());
    c.set_reactive(on);
    let frames = play(&song, &mut c, 60.0, |_, _| {});
    (song, frames)
}

fn check_ranges(l: &LandShow) {
    let unit = |x: f32| assert!((0.0..=1.0).contains(&x), "{x}");
    unit(l.amount);
    unit(l.mix);
    unit(l.glow);
    l.bands.into_iter().for_each(unit);
    assert!((0.0..=1.5).contains(&l.height));
    assert!((0.0..4096.0).contains(&l.travel));
    assert!((0.0..=64.0).contains(&l.hue));
    for s in l.shocks {
        unit(s.level);
        assert!((0.0..700.0).contains(&s.radius));
        assert!((0.0..=40.0).contains(&s.width));
        assert!((-0.5..=0.5).contains(&s.hue));
    }
}

/// How much of each shape is in the picture.
fn weights(l: &LandShow) -> [f32; 6] {
    let mut w = [0.0; 6];
    w[l.a as usize] += 1.0 - l.mix;
    w[l.b as usize] += l.mix;
    w
}

#[test]
fn off_is_exactly_nothing() {
    let (_, frames) = run(false);
    assert!(frames.iter().all(|f| f.state.land == LandShow::default()));
}

#[test]
fn in_range_and_without_jumps() {
    let (_, frames) = run(true);
    for w in frames.windows(2) {
        let (p, l, t) = (w[0].state.land, w[1].state.land, w[1].t);
        check_ranges(&l);
        assert!((l.height - p.height).abs() < 0.12, "height at {t}");
        let hue = (l.hue - p.hue).rem_euclid(64.0);
        assert!(hue < 0.01, "hue {hue} at {t}");
        for (a, b) in l.bands.iter().zip(p.bands) {
            assert!((a - b).abs() < 0.5, "band at {t}");
        }
        for (a, b) in weights(&l).iter().zip(weights(&p)) {
            assert!((a - b).abs() < 0.17, "shape at {t}: {p:?} {l:?}");
        }
        assert!(
            (l.travel - p.travel).rem_euclid(4096.0) < 0.1,
            "travel at {t}"
        );
    }
}

#[test]
fn shapes_change_and_drops_hit() {
    let (song, frames) = run(true);
    let mut order = vec![LandShape::Calm];
    for f in &frames {
        let l = f.state.land;
        if l.mix == 0.0 && order.last() != Some(&l.a) {
            order.push(l.a);
        }
    }
    let seen: HashSet<_> = order.iter().collect();
    assert!(seen.len() >= 4 && order.len() >= 8, "{order:?}");
    let beat = song.bar() / 4.0;
    for &d in &song.drops {
        let at = |t: f64| frames.iter().find(|f| f.t >= t).unwrap().state.land;
        let l = at(d + 4.0 * beat);
        assert!(
            matches!(
                l.a,
                LandShape::Peaks | LandShape::Canyon | LandShape::Vortex
            ),
            "{:?}",
            l.a
        );
        assert!(l.height > 0.9, "height {} at {d}", l.height);
        assert!(l.shocks.iter().any(|s| s.level > 0.4 && s.radius < 200.0));
    }
    // The kick is seen in the height.
    let drop = song.drops[0];
    let part: Vec<f32> = frames
        .iter()
        .filter(|f| f.t > drop + 8.0 * beat && f.t < drop + 16.0 * beat)
        .map(|f| f.state.land.height)
        .collect();
    let (lo, hi) = part
        .iter()
        .fold((f32::MAX, 0.0f32), |(a, b), &h| (a.min(h), b.max(h)));
    assert!(hi - lo > 0.12, "{lo} {hi}");
}

#[test]
fn deterministic_and_the_rest_untouched() {
    let (_, on) = run(true);
    let (_, again) = run(true);
    let (_, off) = run(false);
    for ((a, b), c) in on.iter().zip(&again).zip(&off) {
        assert_eq!(a.state, b.state);
        let rest = CathedralState {
            land: LandShow::default(),
            ..a.state
        };
        assert_eq!(rest, c.state, "at {}", a.t);
    }
}

#[test]
fn the_toggle_glides() {
    let song = song(174.0, &ARRANGEMENT);
    let mut c = Conductor::new(&config());
    let voices = VoiceFrame::default();
    let mut last = 0.0;
    let mut full_at = None;
    for i in 1..1200u32 {
        let t = f64::from(i) / 60.0;
        c.set_reactive((2.0..10.0).contains(&t));
        let hop = ((t / HOP) as usize - 1).min(song.states.len() - 1);
        let s = c.update(&Input {
            time: t,
            dt: 1.0 / 60.0,
            state: &song.states[hop],
            events: &[],
            voices: &voices,
            eye: [0.0, 1.7, -8.0],
        });
        let a = s.land.amount;
        assert!((a - last).abs() < 0.02, "{last} to {a} at {t}");
        last = a;
        if a == 1.0 {
            full_at.get_or_insert(t);
        }
        if !(2.0..11.6).contains(&t) {
            assert_eq!(s.land, LandShow::default(), "at {t}");
        }
    }
    assert!((full_at.unwrap() - 3.5).abs() < 0.1);
}

#[test]
fn survives_nonsense_and_seeks() {
    let mut c = Conductor::new(&config());
    c.set_reactive(true);
    let voices = VoiceFrame::default();
    let mut m = MusicState {
        tempo_bpm: f32::NAN,
        next_beat_at: f64::INFINITY,
        ..Default::default()
    };
    m.loudness.slow = f32::INFINITY;
    for b in &mut m.bands {
        b.fast = f32::NAN;
    }
    for i in 0..600u32 {
        let time = match i {
            200 => f64::NAN,
            300.. => 500.0 + f64::from(i) / 60.0,
            _ => f64::from(i) / 60.0,
        };
        let dt = if i % 7 == 0 { f32::NAN } else { 1.0 / 60.0 };
        let s = c.update(&Input {
            time,
            dt,
            state: &m,
            events: &[],
            voices: &voices,
            eye: [0.0; 3],
        });
        check_ranges(&s.land);
    }
}

#[test]
fn the_sliders_glide_and_touch_nothing_else() {
    let song = song(174.0, &ARRANGEMENT);
    let voices = VoiceFrame::default();
    let mut k = config();
    k.cathedral.reactive_world = true;
    let (mut plain, mut moved) = (Conductor::new(&k), Conductor::new(&k));
    let mut last = (1.0, 1.0);
    for i in 1..1200u32 {
        let t = f64::from(i) / 60.0;
        if i == 600 {
            k.cathedral.land_waves = 2.0;
            k.cathedral.building_wobble = 0.0;
            moved.set_config(&k);
        }
        let hop = ((t / HOP) as usize - 1).min(song.states.len() - 1);
        let input = Input {
            time: t,
            dt: 1.0 / 60.0,
            state: &song.states[hop],
            events: &[],
            voices: &voices,
            eye: [0.0, 1.7, -8.0],
        };
        let a = plain.update(&input);
        let mut b = moved.update(&input);
        let now = (b.land.waves, b.land.wobble);
        assert!((now.0 - last.0).abs() < 0.2 && (now.1 - last.1).abs() < 0.2);
        last = now;
        assert_eq!((a.land.waves, a.land.wobble), (1.0, 1.0));
        (b.land.waves, b.land.wobble) = (a.land.waves, a.land.wobble);
        assert_eq!(a, b, "at {t}");
    }
    assert_eq!(last, (2.0, 0.0));
}
