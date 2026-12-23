mod common;

use common::*;
use osc_cathedral::Conductor;
use osc_core::cathedral::{CathedralState, Zone};
use osc_core::config::CathedralLook;

fn most(s: &CathedralState, f: impl Fn(&osc_core::cathedral::ZoneBreak) -> f32) -> f32 {
    s.broken.zones.iter().map(f).fold(0.0, f32::max)
}

/// `cargo test --release -p osc-cathedral --test show -- --ignored --nocapture`
#[test]
#[ignore = "prints the per-bar timeline"]
fn show_plot() {
    for bpm in [174.0, 140.0] {
        let song = song(bpm, &ARRANGEMENT);
        let frames = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
        println!("== {bpm} BPM");
        println!(
            "bar section   look     theme   skin     out  fall flt  gat  skel skmax world     keys        alc  veins str (out..world: at bar start; max over the bar)"
        );
        let mut bar = 0;
        while (bar as f64 + 1.0) * song.bar() < song.length {
            let (a, b) = (bar as f64 * song.bar(), (bar + 1) as f64 * song.bar());
            let fs: Vec<&Frame> = frames.iter().filter(|f| f.t >= a && f.t < b).collect();
            let mid = &fs[fs.len() / 2];
            let s = &fs[0].state;
            let peak = |g: &dyn Fn(&CathedralState) -> f32| {
                fs.iter().map(|f| g(&f.state)).fold(0.0, f32::max)
            };
            let alc = peak(&|s| s.alcoves.iter().map(|a| a.level).sum::<f32>() / 36.0);
            let key = s
                .keys
                .iter()
                .max_by(|a, b| a.color[0].total_cmp(&b.color[0]))
                .unwrap();
            println!(
                "{bar:3} {:9} {:8} {:7} {:8} {:4.2} {:4.2} {:4.2} {:4.2} {:4.2} {:5.2} {:9} {:3.0},{:3.0},{:3.0} {:4.2} {:4.2} {:4.2}",
                song.section_at(&ARRANGEMENT, a + 0.01).0.name(),
                mid.look,
                mid.theme,
                format!("{:?}", s.skin.a),
                most(s, |z| z.out),
                most(s, |z| z.fall),
                most(s, |z| z.float),
                most(s, |z| z.gather),
                s.skeleton,
                peak(&|s| s.skeleton),
                format!("{:?}", s.world.kind),
                key.pos[0],
                key.pos[1],
                key.pos[2],
                alc,
                peak(&|s| s.veins),
                peak(&|s| s.strobe),
            );
            bar += 1;
        }
        let _ = Zone::ALL;
    }
}

fn whole(s: &CathedralState) -> bool {
    s.broken
        .zones
        .iter()
        .all(|z| z.out == 0.0 && z.fall == 0.0 && z.float == 0.0 && z.gather == 0.0)
}

fn all_values(s: &CathedralState) -> Vec<f32> {
    let mut v = vec![
        s.time,
        s.beat_phase,
        s.bar_phase,
        s.windows,
        s.veins,
        s.skeleton,
        s.lines,
        s.haze,
        s.exposure,
        s.strobe,
        s.max_rise,
        s.skin.level,
        s.skin.mix,
        s.skin.phase,
        s.skin.hit,
    ];
    v.extend(s.camera.pos);
    v.extend([
        s.camera.yaw,
        s.camera.pitch,
        s.camera.roll,
        s.camera.fov_deg,
    ]);
    v.extend(s.colors.iter().flatten());
    v.extend(s.ambient);
    v.extend(s.strobe_color);
    for k in &s.keys {
        v.extend(k.pos);
        v.extend(k.target);
        v.extend(k.color);
        v.push(k.cone);
    }
    for a in &s.alcoves {
        v.extend(a.color);
        v.push(a.level);
    }
    for p in &s.pulses {
        v.extend([p.head, p.width, p.level, p.lag, p.origin_z]);
        v.extend(p.color);
    }
    let b = &s.broken;
    v.extend(b.epicentre);
    v.extend([b.shock, b.drift, b.jolt, b.crack, b.turn]);
    for z in &b.zones {
        v.extend([z.out, z.fall, z.float, z.gather, z.bones]);
    }
    let f = &s.floor;
    v.extend([f.sink, f.neon, f.dance, f.beat, s.overlay]);
    let w = &s.world;
    v.extend([w.mix, w.level, w.reveal, w.phase, w.energy, w.bass]);
    v.extend([w.treble, w.kick, w.snare]);
    v
}

fn check_ranges(s: &CathedralState) {
    assert!(all_values(s).iter().all(|x| x.is_finite()), "{s:?}");
    let unit = |x: f32| (0.0..=1.0).contains(&x);
    assert!(unit(s.beat_phase) && unit(s.bar_phase) && unit(s.veins) && unit(s.skeleton));
    assert!((0.0..=1.5).contains(&s.windows) && (0.0..=1.5).contains(&s.lines));
    assert!(unit(s.haze) && unit(s.strobe) && (0.0..=1.6).contains(&s.exposure));
    assert!(s.alcoves.iter().all(|a| (0.0..=1.5).contains(&a.level)));
    assert!(s.alcoves.iter().all(|a| a.color.iter().all(|&c| unit(c))));
    assert!(s.keys.iter().all(|k| (0.2..=1.2).contains(&k.cone)));
    let b = &s.broken;
    assert!(unit(b.jolt) && unit(b.crack));
    assert!(b.zones.iter().all(|z| unit(z.out)
        && unit(z.fall)
        && unit(z.float)
        && unit(z.gather)
        && unit(z.bones)));
    assert!(unit(s.floor.sink) && unit(s.floor.neon) && unit(s.floor.dance) && unit(s.overlay));
    let floor = b.zones[Zone::Floor as usize];
    assert!(floor.out <= 0.15 && floor.fall == 0.0 && floor.gather == 0.0);
    let w = &s.world;
    assert!(unit(w.mix) && unit(w.level) && unit(w.reveal) && unit(w.energy));
    assert!(unit(w.bass) && unit(w.treble) && unit(w.kick) && unit(w.snare));
    assert!(s.camera.fov_deg.abs() <= 4.0 && s.camera.pos.iter().all(|x| x.abs() <= 0.1));
}

/// Whole-show invariants on both tempi and three frame rates.
#[test]
fn the_show_holds_together() {
    let (old, new) = (CathedralLook::Classic, CathedralLook::New);
    for (bpm, fps, look) in [
        (174.0, 60.0, old),
        (140.0, 30.0, old),
        (140.0, 144.0, old),
        (174.0, 60.0, new),
        (140.0, 30.0, new),
        (140.0, 144.0, new),
    ] {
        let song = song(bpm, &ARRANGEMENT);
        let frames = play(&song, &mut Conductor::new(&config_in(look)), fps, |_, _| {});
        let mut last_whole = 0.0;
        let mut flashes = Vec::new();
        let mut lit = false;
        let mut prev: Option<&Frame> = None;
        for f in &frames {
            let s = &f.state;
            check_ranges(s);
            if whole(s) {
                last_whole = f.t;
            }
            assert!(
                f.t - last_whole <= 32.0 * song.bar(),
                "open too long at {}",
                f.t
            );
            let (sec, start, _) = song.section_at(&ARRANGEMENT, f.t);
            if matches!(sec, osc_core::Section::Breakdown | osc_core::Section::Intro)
                && f.t - start > 3.0 * song.bar()
            {
                assert!(whole(s), "calm but broken at {}", f.t);
            }
            if s.strobe > 0.0 && !lit {
                flashes.push(f.t);
            }
            lit = s.strobe > 0.0;
            // No pops in the slow values.
            if let Some(p) = prev {
                let (a, b) = (&p.state, s);
                let dt = (f.t - p.t) as f32;
                let max = 9.0 * dt;
                assert!((a.skeleton - b.skeleton).abs() <= max, "skeleton {}", f.t);
                assert!((a.haze - b.haze).abs() <= max, "haze {}", f.t);
                assert!((a.world.reveal - b.world.reveal).abs() <= max, "{}", f.t);
                assert!((a.world.level - b.world.level).abs() <= max, "{}", f.t);
                assert!((a.exposure - b.exposure).abs() <= 12.0 * dt, "{}", f.t);
                for (x, y) in a.colors.iter().flatten().zip(b.colors.iter().flatten()) {
                    assert!((x - y).abs() <= max, "colour {}", f.t);
                }
                for (x, y) in a.broken.zones.iter().zip(&b.broken.zones) {
                    for (x, y) in [(x.out, y.out), (x.fall, y.fall), (x.gather, y.gather)] {
                        assert!((x - y).abs() <= max, "zone {x} {y} {}", f.t);
                    }
                }
                // Keys move or cross-fade, never jump while lit.
                for (x, y) in a.keys.iter().zip(&b.keys) {
                    let step: f32 = (0..3).map(|i| (x.pos[i] - y.pos[i]).abs()).sum();
                    assert!(
                        step < 40.0 * dt || x.color[0] < 0.05 || y.color[0] < 0.05,
                        "key jumped {step} at {}",
                        f.t
                    );
                }
                // A cut is a cross-fade: the light as a whole doesn't jump.
                // Counted where it falls: the moon stands far outside.
                let sum = |s: &CathedralState| -> f32 {
                    let at = |k: &osc_core::cathedral::KeyLight| {
                        let d: f32 = (0..3).map(|i| (k.pos[i] - k.target[i]).powi(2)).sum();
                        k.color[1] / (0.25 + 0.75 * (d.sqrt() * 0.1).powf(1.5))
                    };
                    s.keys.iter().map(at).sum()
                };
                let step = (sum(a) - sum(b)).abs() / dt;
                // (With weight, the stones may land on a kick, which adds its own accent.)
                let most = if look == new { 12.0 } else { 8.0 };
                assert!(step < most, "key light {} {step}", f.t);
                // The world changes only through its cross-fade.
                if a.world.kind != b.world.kind {
                    assert_eq!(b.world.kind, a.world.next, "{}", f.t);
                    assert!(a.world.mix > 0.5, "{} {}", a.world.mix, f.t);
                }
            }
            prev = Some(f);
        }
        assert!(!flashes.is_empty());
        for w in flashes.windows(4) {
            assert!(w[3] - w[0] > 1.0 - 1.5 / fps, "too many flashes: {w:?}");
        }
        // Every drop bursts the building at once, and nearly all of it within a sixteenth.
        for &d in &song.drops {
            let f = frames.iter().find(|f| f.t >= d + 0.030).unwrap();
            assert!(
                f.state.broken.zones[Zone::NaveVault as usize].out > 0.0,
                "{d}"
            );
        }
        for &d in &song.drops {
            let f = frames.iter().find(|f| f.t >= d + 0.130).unwrap();
            let vault = f.state.broken.zones[Zone::NaveVault as usize].out;
            assert!(vault > 0.15, "{d}: {vault}");
            assert!(f.state.broken.shock > 60.0, "{d}: {}", f.state.broken.shock);
        }
        // The show is not one thing.
        let mut looks: Vec<&str> = frames.iter().map(|f| f.look).collect();
        looks.sort_unstable();
        looks.dedup();
        assert!(looks.len() >= 4, "{looks:?}");
    }
}

#[test]
fn deterministic() {
    let song = song(174.0, &ARRANGEMENT[..3]);
    let a = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
    let b = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
    assert!(a.iter().zip(&b).all(|(a, b)| a.state == b.state));
}

#[test]
fn frame_rate_hardly_matters() {
    let song = song(174.0, &ARRANGEMENT[..4]);
    let slow = play(&song, &mut Conductor::new(&config()), 30.0, |_, _| {});
    let fast = play(&song, &mut Conductor::new(&config()), 144.0, |_, _| {});
    let (mut diff, mut n) = (0.0, 0);
    for a in slow.iter().step_by(5) {
        // The first fast frame at or after this time.
        let Some(b) = fast.iter().find(|b| b.t >= a.t - 1e-9) else {
            break;
        };
        assert_eq!(a.look, b.look, "{}", a.t);
        for (x, y) in a.state.broken.zones.iter().zip(&b.state.broken.zones) {
            assert!((x.out - y.out).abs() < 0.12, "{} {} {}", x.out, y.out, a.t);
        }
        assert!(
            (a.state.skeleton - b.state.skeleton).abs() < 0.12,
            "{}",
            a.t
        );
        let level = |s: &CathedralState| s.alcoves.iter().map(|a| a.level).sum::<f32>() / 36.0;
        diff += (level(&a.state) - level(&b.state)).abs();
        n += 1;
    }
    assert!(diff / (n as f32) < 0.05, "{}", diff / n as f32);
}

#[test]
fn pulses_reach_the_crown_on_the_next_beat() {
    let song = song(174.0, &[(osc_core::Section::Drop, 8)]);
    let frames = play(&song, &mut Conductor::new(&config()), 240.0, |_, _| {});
    let beat = 60.0 / 174.0;
    // The kick on beat 4 of the song (step 16).
    let kick = 4.0 * beat;
    let at = |t: f64| frames.iter().find(|f| f.t >= t).unwrap();
    // The slot whose front has just left the floor, followed until the next beat.
    let slot = at(kick + 0.01)
        .state
        .pulses
        .iter()
        .position(|p| p.level > 0.0 && !p.down && (0.0..5.0).contains(&p.head))
        .expect("a pulse starts on the kick");
    let top = at(kick + beat - 0.003).state.pulses[slot].head;
    assert!((top - osc_cathedral::plan::FLOW_CROWN).abs() < 2.0, "{top}");
}

#[test]
fn no_strobe_when_off_and_soft_attacks() {
    let song = song(174.0, &ARRANGEMENT[..3]);
    let off = |_: f64, c: &mut osc_cathedral::Controls| c.strobe_enabled = false;
    let frames = play(&song, &mut Conductor::new(&config()), 60.0, off);
    assert!(frames.iter().all(|f| f.state.strobe == 0.0));
    assert!(frames.iter().all(|f| f.state.max_rise == 0.15));
    let mut cfg = config();
    cfg.flash.strobe_enabled = false;
    let frames = play(&song, &mut Conductor::new(&cfg), 60.0, |_, _| {});
    assert!(frames.iter().all(|f| f.state.strobe == 0.0));
    // An alcove can't come up in one frame.
    for w in frames.windows(2) {
        for (a, b) in w[0].state.alcoves.iter().zip(&w[1].state.alcoves) {
            assert!(b.level - a.level < 0.3, "{} {}", b.level - a.level, w[1].t);
        }
    }
}

#[test]
fn max_rise_follows_the_flash_settings() {
    let song = song(174.0, &ARRANGEMENT[..1]);
    let rise = |cfg: &osc_core::Config| {
        play(&song, &mut Conductor::new(cfg), 10.0, |_, _| {})[0]
            .state
            .max_rise
    };
    let mut cfg = config();
    assert_eq!(rise(&cfg), 0.3);
    cfg.flash.max_per_second = 1.0;
    assert_eq!(rise(&cfg), 0.1);
    cfg.flash.limit_brightness = false;
    assert_eq!(rise(&cfg), 0.1);
    cfg.flash.limit_rate = false;
    assert_eq!(rise(&cfg), 100.0);
}

#[test]
fn overrides_act_within_a_second() {
    use osc_core::cathedral::World;
    let song = song(174.0, &ARRANGEMENT[..3]);
    // Calm intro: force it open, a world and the skeleton; then whole during the drop.
    let frames = play(&song, &mut Conductor::new(&config()), 60.0, |t, c| {
        let drop = 24.0 * 4.0 * 60.0 / 174.0;
        c.whole = if t > drop + 4.0 {
            Some(true)
        } else {
            (t > 5.0 && t < 12.0).then_some(false)
        };
        c.world = (t > 5.0).then_some(World::Koi);
        c.skeleton = (t > 8.0 && t < 12.0).then_some(true);
    });
    let at = |t: f64| &frames.iter().find(|f| f.t >= t).unwrap().state;
    assert!(!whole(at(6.0)));
    assert_eq!(at(6.0).world.kind, World::Koi);
    assert_eq!(at(9.0).skeleton, 1.0);
    assert_eq!(at(13.5).skeleton, 0.0);
    let drop = 24.0 * 4.0 * 60.0 / 174.0;
    assert!(!whole(at(drop + 2.0)));
    assert!(whole(at(drop + 5.0)));
}

#[test]
fn destruction_zero_keeps_it_standing() {
    let mut cfg = config();
    cfg.cathedral.destruction = 0.0;
    cfg.cathedral.skeleton = 0.0;
    let song = song(174.0, &ARRANGEMENT);
    let frames = play(&song, &mut Conductor::new(&cfg), 30.0, |_, _| {});
    assert!(
        frames
            .iter()
            .all(|f| whole(&f.state) && f.state.skeleton == 0.0)
    );
}

#[test]
fn settles_in_silence() {
    let mut song = song(174.0, &ARRANGEMENT[..3]);
    let cut = 30.0 * song.bar();
    let quiet = cut.min(song.length - 8.0);
    for s in song.states.iter_mut().filter(|s| s.time >= quiet) {
        *s = osc_core::MusicState {
            time: s.time,
            silent: true,
            ..Default::default()
        };
    }
    song.events.retain(|e| e.time < quiet);
    let frames = play(&song, &mut Conductor::new(&config()), 60.0, |_, _| {});
    let end = &frames.last().unwrap().state;
    let soon = &frames.iter().find(|f| f.t > quiet + 2.5).unwrap().state;
    for s in [soon, end] {
        assert!(whole(s) && s.skeleton == 0.0 && s.strobe == 0.0);
        let level = s.alcoves.iter().map(|a| a.level).sum::<f32>() / 36.0;
        assert!((0.02..0.4).contains(&level), "{level}");
        assert!(s.keys.iter().any(|k| k.color[0] > 0.1));
    }
}

/// Music that drops again sixteen bars on: the church stands again by then, and blows again.
#[test]
fn a_drop_a_phrase_later_bursts_again() {
    use osc_core::Section::{BuildUp, Drop};
    let parts = [(BuildUp, 32), (Drop, 16), (Drop, 16), (Drop, 16)];
    let song = song(174.0, &parts);
    let frames = play(&song, &mut Conductor::new(&config()), 90.0, |_, _| {});
    let bar = 4.0 * 60.0 / 174.0;
    let vault = |t: f64| {
        let f = frames.iter().find(|f| f.t >= t).unwrap();
        f.state.broken.zones[Zone::NaveVault as usize].out
    };
    for d in [32.0, 48.0, 64.0].map(|b| b * bar) {
        assert!(vault(d - 0.05) < 0.05, "{d}: open before the drop");
        assert!(vault(d + 0.15) > 0.25, "{d}: {}", vault(d + 0.15));
    }
}

/// The analysis reports a drop some 70 ms after the hit: the burst catches up with the music.
#[test]
fn a_late_report_costs_no_time() {
    let burst = |late: f64| {
        let mut song = song(
            174.0,
            &[
                (osc_core::Section::BuildUp, 8),
                (osc_core::Section::Drop, 4),
            ],
        );
        let hit = song.drops[0];
        song.drop_lag = late;
        let frames = play(&song, &mut Conductor::new(&config()), 100.0, |_, _| {});
        let f = frames.iter().find(|f| f.t >= hit + 0.15).unwrap();
        f.state.broken.zones[Zone::NaveVault as usize].out
    };
    let (prompt, late) = (burst(0.0), burst(0.07));
    assert!(
        prompt > 0.2 && (prompt - late).abs() < 0.03,
        "{prompt} {late}"
    );
}
