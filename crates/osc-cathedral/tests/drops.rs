//! What a drop must deliver, over several songs: the neon skeleton, more than one world and a strong end.
mod common;

use common::*;
use osc_cathedral::Conductor;
use osc_core::Section::{self, Breakdown, BuildUp, Drop, Intro, Outro};
use osc_core::cathedral::{CathedralState, World};

/// Different lengths and orders: the show's choices run on counters, so each is its own "seed".
const SONGS: [&[(Section, u32)]; 4] = [
    &ARRANGEMENT,
    &[
        (Intro, 8),
        (BuildUp, 8),
        (Drop, 16),
        (Breakdown, 8),
        (BuildUp, 4),
        (Drop, 24),
        (Breakdown, 8),
        (BuildUp, 8),
        (Drop, 32),
        (Outro, 8),
    ],
    &[(Intro, 4), (Drop, 64), (Breakdown, 8), (Drop, 20)],
    &[
        (Intro, 6),
        (BuildUp, 7),
        (Drop, 32),
        (BuildUp, 8),
        (Drop, 32),
        (Breakdown, 5),
        (Drop, 32),
        (Outro, 8),
    ],
];

struct Bar {
    skeleton_min: f32,
    out_max: f32,
    gather_max: f32,
    whole_stone: bool,
    worlds: Vec<World>,
}

fn whole(s: &CathedralState) -> bool {
    s.skeleton == 0.0
        && s.broken
            .zones
            .iter()
            .all(|z| z.out == 0.0 && z.fall == 0.0 && z.float == 0.0 && z.gather == 0.0)
}

/// The bars of each drop, with the drop's length.
fn drops(song: &Song, arrangement: &[(Section, u32)], frames: &[Frame]) -> Vec<Vec<Bar>> {
    let mut start = 0;
    let mut out = Vec::new();
    for &(section, bars) in arrangement {
        if section == Drop {
            let bar = |k: u32| {
                let a = f64::from(start + k) * song.bar();
                // The first moments of a bar still carry the bar before.
                let fs = frames
                    .iter()
                    .filter(|f| f.t >= a + 0.05 && f.t < a + song.bar());
                let mut b = Bar {
                    skeleton_min: 1.0,
                    out_max: 0.0,
                    gather_max: 0.0,
                    whole_stone: true,
                    worlds: Vec::new(),
                };
                for f in fs {
                    let s = &f.state;
                    b.skeleton_min = b.skeleton_min.min(s.skeleton);
                    for z in &s.broken.zones {
                        b.out_max = b.out_max.max(z.out);
                        b.gather_max = b.gather_max.max(z.gather);
                    }
                    b.whole_stone &= whole(s);
                    let seen = s.world.reveal > 0.5 && s.world.mix == 0.0;
                    if seen && !b.worlds.contains(&s.world.kind) {
                        b.worlds.push(s.world.kind);
                    }
                }
                b
            };
            out.push((0..bars).map(bar).collect());
        }
        start += bars;
    }
    out
}

#[test]
fn every_drop_delivers() {
    for (i, arrangement) in SONGS.iter().enumerate() {
        for bpm in [128.0, 140.0, 174.0] {
            let song = song(bpm, arrangement);
            let frames = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
            for (d, bars) in drops(&song, arrangement, &frames).iter().enumerate() {
                let at = format!("song {i}, {bpm} BPM, drop {d} ({} bars)", bars.len());
                // The neon skeleton stands for four whole bars or more.
                let mut run = 0;
                let longest = bars.iter().fold(0, |best, b| {
                    run = if b.skeleton_min >= 0.95 { run + 1 } else { 0 };
                    best.max(run)
                });
                assert!(longest >= 4, "{at}: skeleton for {longest} bars");
                // It doesn't fade out: most of the last eight bars are still a spectacle.
                let big = bars[bars.len() - 8..]
                    .iter()
                    .filter(|b| b.out_max > 0.5 || b.gather_max > 0.5 || b.skeleton_min > 0.95)
                    .count();
                assert!(big >= 4, "{at}: {big} big bars at the end");
                if bars.len() >= 32 {
                    let mut worlds: Vec<World> = Vec::new();
                    for w in bars[..32].iter().flat_map(|b| &b.worlds) {
                        if !worlds.contains(w) {
                            worlds.push(*w);
                        }
                    }
                    assert!((2..=3).contains(&worlds.len()), "{at}: {worlds:?}");
                    assert!(
                        bars.iter().any(|b| b.whole_stone),
                        "{at}: never the whole church"
                    );
                }
            }
        }
    }
}

#[test]
fn no_skeleton_when_turned_off() {
    let mut cfg = config();
    cfg.cathedral.skeleton = 0.0;
    for arrangement in SONGS {
        let song = song(174.0, arrangement);
        let frames = play(&song, &mut Conductor::new(&cfg), 30.0, |_, _| {});
        assert!(frames.iter().all(|f| f.state.skeleton == 0.0));
    }
}
