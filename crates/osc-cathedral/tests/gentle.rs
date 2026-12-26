//! Music that never drops still opens up, gently.
mod common;

use common::*;
use osc_cathedral::Conductor;
use osc_core::Section::{self, Breakdown, BuildUp, Drop, Groove, Intro, Outro};
use osc_core::cathedral::{CathedralState, World};
use osc_core::config::CathedralLook;

/// About four minutes at 128, like a flowing track that never drops.
const FLOWING: [(Section, u32); 5] = [
    (Intro, 8),
    (Groove, 48),
    (Breakdown, 16),
    (Groove, 40),
    (Outro, 16),
];

fn hovering(s: &CathedralState) -> bool {
    s.broken.zones.iter().any(|z| z.out > 0.2 || z.float > 0.2)
}

fn whole(s: &CathedralState) -> bool {
    s.broken
        .zones
        .iter()
        .all(|z| z.out == 0.0 && z.fall == 0.0 && z.float == 0.0 && z.gather == 0.0)
}

/// Runs of frames where `f` holds.
fn runs(frames: &[Frame], f: impl Fn(&CathedralState) -> bool) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut was = false;
    for x in frames {
        let is = f(&x.state);
        match (is, was) {
            (true, false) => out.push((x.t, x.t)),
            (true, true) => out.last_mut().unwrap().1 = x.t,
            _ => {}
        }
        was = is;
    }
    out
}

#[test]
fn a_song_without_drops_still_opens_up() {
    for bpm in [100.0, 128.0, 174.0] {
        let song = song(bpm, &FLOWING);
        let frames = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
        let bar = song.bar();
        let open = runs(&frames, hovering);
        let neon = runs(&frames, |s| s.skeleton > 0.95);
        assert!(
            !open.is_empty() && !neon.is_empty(),
            "{bpm}: {open:?} {neon:?}"
        );
        // Not before 32 bars.
        assert!(open[0].0 >= 32.0 * bar, "{bpm}: {}", open[0].0 / bar);
        for &(a, b) in open.iter().chain(&neon) {
            let bars = (b - a) / bar;
            assert!((6.0..=26.0).contains(&bars), "{bpm}: {bars} bars");
        }
        // Roughly a quarter of the time.
        let share = frames
            .iter()
            .filter(|f| hovering(&f.state) || f.state.skeleton > 0.5)
            .count() as f32
            / frames.len() as f32;
        assert!((0.15..=0.4).contains(&share), "{bpm}: {share}");
        // A world glows through each, never the same twice running.
        let mut seen: Vec<World> = Vec::new();
        for f in frames.iter().filter(|f| f.state.world.reveal > 0.4) {
            if seen.last() != Some(&f.state.world.kind) {
                seen.push(f.state.world.kind);
            }
        }
        assert!(seen.len() >= 2, "{bpm}: {seen:?}");
        // Gentle: no flash, no blast, nothing falls, no jumps.
        for w in frames.windows(2) {
            let (a, b) = (&w[0].state, &w[1].state);
            assert_eq!(b.strobe, 0.0, "{}", w[1].t);
            assert!(b.broken.zones.iter().all(|z| z.fall == 0.0));
            assert!((a.skeleton - b.skeleton).abs() < 0.03, "{}", w[1].t);
            for (x, y) in a.broken.zones.iter().zip(&b.broken.zones) {
                assert!((x.out - y.out).abs() < 0.02, "{}", w[1].t);
            }
        }
        // The stone lands on a downbeat.
        for &(_, end) in &runs(&frames, |s| !whole(s)) {
            if end + 1.0 < song.length {
                let off = (end / bar).fract().min(1.0 - (end / bar).fract()) * bar;
                assert!(off < 0.05, "{bpm}: landed {off} s off the bar");
            }
        }
    }
}

#[test]
fn a_drop_takes_over_at_once() {
    // The build-up and drop arrive while the stone is hovering, or the skeleton is showing.
    // With weight the blast starts as hard, but takes longer to clear the view.
    for (look, blast) in [(CathedralLook::Classic, 0.5), (CathedralLook::New, 0.25)] {
        for before in [44, 90] {
            let arrangement = [(Intro, 8), (Groove, before), (BuildUp, 4), (Drop, 32)];
            let song = song(128.0, &arrangement);
            let frames = play(
                &song,
                &mut Conductor::new(&config_in(look)),
                60.0,
                |_, _| {},
            );
            let drop = song.drops[0];
            let build = drop - 4.0 * song.bar();
            let at = |t: f64| &frames.iter().find(|f| f.t >= t).unwrap().state;
            // The stone is home (or nearly) once the build-up is a bar and a half old.
            assert!(!hovering(at(build + 2.5 * song.bar())), "{before}");
            assert!(at(drop - 0.3).skeleton < 0.1, "{before}");
            // The drop blasts as usual.
            assert!(at(drop + 1.0).broken.zones.iter().any(|z| z.out > blast));
            assert!(frames.iter().any(|f| f.t >= drop && f.state.strobe > 0.3));
            // Straight from the gentle opening, with no build-up.
            let arrangement = [(Intro, 8), (Groove, before), (Drop, 32)];
            let song = common::song(128.0, &arrangement);
            let frames = play(
                &song,
                &mut Conductor::new(&config_in(look)),
                60.0,
                |_, _| {},
            );
            let t = song.drops[0] + 1.0;
            let s = &frames.iter().find(|f| f.t >= t).unwrap().state;
            assert!(s.broken.zones.iter().any(|z| z.out > blast), "{before}");
        }
    }
}

#[test]
fn settings_turn_the_gentle_score_off() {
    let song = song(128.0, &FLOWING);
    let mut cfg = config();
    cfg.cathedral.destruction = 0.0;
    cfg.cathedral.skeleton = 0.0;
    let frames = play(&song, &mut Conductor::new(&cfg), 30.0, |_, _| {});
    assert!(
        frames
            .iter()
            .all(|f| whole(&f.state) && f.state.skeleton == 0.0)
    );
}
