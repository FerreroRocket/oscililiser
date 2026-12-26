//! The visitor gets to know the church before it breaks; a lone `SubReturn` is a modest thing.
mod common;

use common::*;
use osc_cathedral::Conductor;
use osc_core::Section::{Drop, Groove, Intro};
use osc_core::cathedral::{CathedralState, Zone};
use osc_core::config::CathedralLook;
use osc_core::{Event, EventKind};

fn add(song: &mut Song, kind: EventKind, time: f64) {
    song.events.push(Event {
        kind,
        strength: 1.0,
        time,
    });
    song.events.sort_by(|a, b| a.time.total_cmp(&b.time));
}

/// The biggest opening: (out, fall, float) over all zones.
fn open(s: &CathedralState) -> (f32, f32, f32) {
    s.broken.zones.iter().fold((0.0, 0.0, 0.0), |m, z| {
        (m.0.max(z.out), m.1.max(z.fall), m.2.max(z.float))
    })
}

fn barely(s: &CathedralState) -> bool {
    let (out, fall, float) = open(s);
    out <= 0.05 && fall == 0.0 && float <= 0.2 && s.skeleton == 0.0
}

#[test]
fn whole_at_first_whatever_the_music_says() {
    for bpm in [100.0, 128.0, 174.0] {
        // A drop section nothing announced, hits and a resume.
        let mut song = song(bpm, &[(Intro, 2), (Groove, 2), (Drop, 4), (Groove, 40)]);
        song.events.retain(|e| e.kind != EventKind::DropStart);
        for t in [3.0, 9.0, 20.0, 35.0] {
            add(&mut song, EventKind::SubReturn, t);
        }
        add(&mut song, EventKind::Resume, 30.0);
        let frames = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
        // 45 s after the resume.
        for f in frames.iter().filter(|f| f.t < 74.0) {
            assert!(barely(&f.state), "{bpm} {}: {:?}", f.t, open(&f.state));
        }
    }
}

#[test]
fn a_real_drop_is_never_held_back() {
    let (old, new) = ((CathedralLook::Classic, 0.8), (CathedralLook::New, 0.6));
    for (bpm, (look, far)) in [(128.0, old), (174.0, old), (128.0, new), (174.0, new)] {
        let mut song = song(bpm, &[(Intro, 4), (Drop, 16)]);
        let at = song.drops[0];
        add(&mut song, EventKind::SubReturn, at);
        let frames = play(
            &song,
            &mut Conductor::new(&config_in(look)),
            60.0,
            |_, _| {},
        );
        let soon = |f: &&Frame| f.t > at && f.t < at + 4.0;
        assert!(frames.iter().filter(soon).any(|f| open(&f.state).0 > far));
        assert!(frames.iter().filter(soon).any(|f| f.state.strobe > 0.3));
    }
}

#[test]
fn a_lone_sub_return_is_modest() {
    let mut song = song(128.0, &[(Intro, 4), (Groove, 36)]);
    add(&mut song, EventKind::SubReturn, 50.0);
    let frames = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
    let near: Vec<&Frame> = frames.iter().filter(|f| f.t > 49.0 && f.t < 62.0).collect();
    let vault = |f: &Frame| f.state.broken.zones[Zone::NaveVault as usize];
    assert!(
        near.iter()
            .any(|f| vault(f).float > 0.3 && vault(f).out > 0.15)
    );
    for f in &near {
        let (out, fall, _) = open(&f.state);
        assert!(
            out <= 0.25 && fall == 0.0 && f.state.strobe == 0.0,
            "{}",
            f.t
        );
        for z in &f.state.broken.zones[1..] {
            assert!(z.out == 0.0 && z.float <= 0.0, "{}", f.t);
        }
    }
    assert!(near.iter().any(|f| f.state.broken.jolt > 0.3));
    // Settled again within five bars or so.
    let after = frames
        .iter()
        .find(|f| f.t > 50.0 + 6.0 * song.bar())
        .unwrap();
    assert_eq!(open(&after.state), (0.0, 0.0, 0.0));
}
