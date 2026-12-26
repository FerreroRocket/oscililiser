use osc_cathedral::crumble::Role;
use osc_cathedral::model::{Collider, Shape};
use osc_cathedral::plan;
use osc_cathedral::{Sticks, WalkInput, WalkMode, Walker};
use osc_core::cathedral::{CathedralState, Zone};
use osc_core::config::CathedralConfig;

const R: f32 = 0.35;

/// A stand-in for the model's colliders: piers, aisle walls, the west wall and the altar.
fn church() -> Vec<Collider> {
    let mut out = Vec::new();
    for x in [-plan::NAVE_HALF, plan::NAVE_HALF] {
        for bay in 0..=plan::NAVE_BAYS {
            let z = -(bay as f32) * plan::BAY;
            out.push(Shape::Circle { at: [x, z], r: 1.1 });
        }
        for z in [plan::CROSSING_Z1, -62.0, plan::APSE_Z] {
            out.push(Shape::Circle { at: [x, z], r: 1.1 });
        }
        let back = x.signum() * plan::CHAPEL_BACK;
        out.push(Shape::Box {
            min: [back.min(back + x.signum()), -42.0],
            max: [back.max(back + x.signum()), 0.0],
        });
    }
    out.push(Shape::Box {
        min: [-20.0, 0.0],
        max: [20.0, 1.0],
    });
    // A thin wall across an aisle, to be run into.
    out.push(Shape::Box {
        min: [8.0, -10.05],
        max: [13.0, -10.0],
    });
    out.push(Shape::Circle {
        at: [0.0, plan::ALTAR_Z],
        r: 1.8,
    });
    out.into_iter()
        .map(|shape| Collider {
            shape,
            zone: match shape {
                Shape::Circle { at: [0.0, _], .. } => Zone::Altar,
                Shape::Circle { .. } => Zone::Piers,
                Shape::Box { .. } => Zone::AisleR,
            },
            role: match shape {
                Shape::Circle { at: [0.0, _], .. } => Role::Loose,
                Shape::Circle { .. } => Role::Bone,
                Shape::Box { .. } => Role::Panel,
            },
        })
        .collect()
}

fn clear(p: [f32; 3], colliders: &[Collider], r: f32) -> bool {
    colliders.iter().all(|c| match c.shape {
        Shape::Circle { at, r: cr } => (p[0] - at[0]).hypot(p[2] - at[1]) >= cr + r - 1e-3,
        Shape::Box { min, max } => {
            let dx = p[0] - p[0].max(min[0]).min(max[0]);
            let dz = p[2] - p[2].max(min[1]).min(max[1]);
            dx.hypot(dz) >= r - 1e-3
        }
    })
}

fn walker() -> Walker {
    Walker::new(&CathedralConfig::default())
}

#[test]
fn walking_never_enters_stone() {
    let colliders = church();
    let show = CathedralState::default();
    let mut w = walker();
    let mut x = 7u32;
    let mut input = WalkInput::default();
    for i in 0..40_000 {
        if i % 90 == 0 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            input = WalkInput {
                forward: ((x >> 8) % 3) as f32 - 0.6,
                right: ((x >> 12) % 3) as f32 - 1.0,
                up: ((x >> 16) % 5 == 0) as u8 as f32,
                turn: [0.0; 2],
                drone: None,
                look: [((x >> 20) % 41) as f32 - 20.0, 0.0],
                run: x >> 30 > 0,
            };
        }
        // Long frames too: nothing may be tunnelled through.
        let dt = if i % 50 == 0 { 0.25 } else { 1.0 / 60.0 };
        w.step(&input, &colliders, &show, dt);
        let p = w.eye();
        assert!(clear(p, &colliders, R), "inside stone at {p:?}");
        assert!(p[0].abs() <= 20.0 && p[2] <= 0.0 && p[2] >= -78.0, "{p:?}");
        assert!((1.6..5.0).contains(&p[1]), "{p:?}");
    }
}

#[test]
fn runs_the_length_of_the_nave_and_up_the_altar_steps() {
    let colliders = church();
    let show = CathedralState::default();
    let mut w = walker();
    let go = WalkInput {
        forward: 1.0,
        run: true,
        ..WalkInput::default()
    };
    let mut high = 0.0f32;
    for _ in 0..60 * 12 {
        w.step(&go, &colliders, &show, 1.0 / 60.0);
        high = high.max(w.eye()[1]);
    }
    assert!(w.eye()[2] < -60.0, "{:?}", w.eye());
    assert!((high - 2.6).abs() < 0.1, "{high}");
}

#[test]
fn frame_rate_independent() {
    let colliders = church();
    let show = CathedralState::default();
    let run = |fps: f32, mode| {
        let mut w = walker();
        w.set_mode(mode);
        for i in 0..(6.0 * fps) as u32 {
            let t = i as f32 / fps;
            let input = WalkInput {
                forward: 1.0,
                right: if t > 2.0 { 0.5 } else { 0.0 },
                look: [if t > 3.0 { 60.0 / fps } else { 0.0 }, 0.0],
                ..WalkInput::default()
            };
            w.step(&input, &colliders, &show, 1.0 / fps);
        }
        w.eye()
    };
    for mode in [WalkMode::Walk, WalkMode::Fly, WalkMode::Tour] {
        let (a, b) = (run(30.0, mode), run(144.0, mode));
        let d: f32 = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
        assert!(d < 0.6, "{mode:?} {a:?} {b:?}");
    }
}

#[test]
fn looking_and_flying_have_limits() {
    let show = CathedralState::default();
    let mut w = walker();
    w.set_mode(WalkMode::Fly);
    let input = WalkInput {
        look: [3.0, -1e6],
        forward: 1.0,
        run: true,
        ..WalkInput::default()
    };
    for _ in 0..3000 {
        w.step(&input, &[], &show, 0.1);
    }
    let c = w.camera(&show);
    assert!(c.pitch <= 89.0f32.to_radians() + 1e-5 && c.roll == 0.0);
    let p = w.eye();
    let off = (p[0].powi(2) + (p[1] - 10.0).powi(2) + (p[2] + 35.0).powi(2)).sqrt();
    assert!(off <= 160.1, "{off}");
    let bad = WalkInput {
        forward: f32::NAN,
        look: [f32::INFINITY, f32::NAN],
        ..WalkInput::default()
    };
    w.step(&bad, &[], &show, f32::NAN);
    w.step(&bad, &[], &show, 0.1);
    assert!(w.eye().iter().all(|x| x.is_finite()));
}

/// The tour and every change of mode: no jumps, and clear of the piers while the church stands.
#[test]
fn tour_is_smooth_and_clear_of_stone() {
    let colliders = church();
    let mut show = CathedralState::default();
    let mut w = walker();
    let mut last = w.eye();
    let idle = WalkInput::default();
    w.set_mode(WalkMode::Tour);
    for i in 0..60 * 600 {
        // Open the building for a while, then close it.
        let open = (60 * 200..60 * 300).contains(&i);
        for z in &mut show.broken.zones[..10] {
            z.out = if open { 0.8 } else { 0.0 };
        }
        if i == 60 * 500 {
            w.set_mode(WalkMode::Walk);
        }
        w.step(&idle, &colliders, &show, 1.0 / 60.0);
        let p = w.eye();
        let step: f32 = (0..3).map(|k| (p[k] - last[k]).powi(2)).sum::<f32>().sqrt();
        // The one cut allowed: home from the roof once the church has closed.
        let home = !open && (last[1] > 26.0 || last[0].abs() > 13.0 || last[2] > 0.0);
        assert!(step < 1.5 || home, "jumped {step} at {i}: {last:?} {p:?}");
        last = p;
        let inside = p[0].abs() < 13.0 && p[1] < 20.0 && p[2] < 0.0;
        if !open && inside {
            assert!(clear(p, &colliders, 0.3), "through stone at {i}: {p:?}");
        }
        assert!(p[1] > 0.9, "{p:?}");
    }
}

fn wrecked(k: f32) -> CathedralState {
    let mut show = CathedralState::default();
    for z in &mut show.broken.zones[..10] {
        (z.out, z.bones) = (0.95 * k, k);
    }
    show.broken.zones[Zone::Furniture as usize].out = 0.95 * k;
    show
}

#[test]
fn what_is_gone_stops_nobody_and_eases_them_out_when_it_returns() {
    let m = osc_cathedral::build();
    let run = WalkInput {
        right: 1.0,
        run: true,
        ..WalkInput::default()
    };
    let idle = WalkInput::default();
    let (whole, gone) = (wrecked(0.0), wrecked(1.0));
    for bay in 0..12 {
        let mut w = walker();
        let along = WalkInput {
            forward: 1.0,
            ..WalkInput::default()
        };
        for _ in 0..30 * bay {
            w.step(&along, &m.colliders, &whole, 1.0 / 60.0);
        }
        let mut shut = walker();
        for _ in 0..30 * bay {
            shut.step(&along, &m.colliders, &whole, 1.0 / 60.0);
        }
        for _ in 0..60 * 6 {
            w.step(&run, &m.colliders, &gone, 1.0 / 60.0);
            shut.step(&run, &m.colliders, &whole, 1.0 / 60.0);
        }
        // Straight out through piers, pews and walls; the whole church holds them.
        assert!(w.eye()[0] > 18.0, "bay {bay}: stuck at {:?}", w.eye());
        assert!(shut.eye()[0] < 17.0, "bay {bay}: through {:?}", shut.eye());
        // The stone comes home over a second.
        for i in 0..60 * 8 {
            let last = w.eye();
            let show = wrecked((1.0 - i as f32 / 60.0).max(0.0));
            w.step(&idle, &m.colliders, &show, 1.0 / 60.0);
            let p = w.eye();
            let step = (p[0] - last[0]).hypot(p[2] - last[2]);
            assert!(step < 0.12, "bay {bay}: thrown {step} m");
        }
        let p = w.eye();
        assert!(
            clear(p, &m.colliders, R - 0.02),
            "bay {bay}: in stone {p:?}"
        );
        assert!(
            p[0].abs() < 17.0 || p[2] < -42.0,
            "bay {bay}: outside {p:?}"
        );
    }
}

#[test]
fn standing_ribs_still_stop_you() {
    let m = osc_cathedral::build();
    // Panels gone, skeleton standing: the piers are still there.
    let mut show = CathedralState::default();
    for z in &mut show.broken.zones[..10] {
        z.out = 0.6;
    }
    let piers = m
        .colliders
        .iter()
        .filter(|c| c.role == Role::Bone && c.zone == Zone::Piers);
    let mut n = 0;
    for c in piers {
        let Shape::Circle { at, r } = c.shape else {
            continue;
        };
        n += 1;
        let _ = r;
        assert!(osc_cathedral::crumble::stands(
            &show.broken.zones[c.zone as usize],
            c.zone,
            c.role,
            at[0],
            at[1]
        ));
    }
    assert!(n >= 12);
}

#[test]
fn a_controller_turns_by_angle() {
    // Whatever the mouse's speed is.
    for speed in [0.1, 5.0] {
        let config = CathedralConfig {
            mouse_sensitivity: speed,
            ..Default::default()
        };
        let mut w = Walker::new(&config);
        let show = CathedralState::default();
        let before = w.camera(&show);
        let input = WalkInput {
            turn: [0.3, -0.2],
            ..Default::default()
        };
        w.step(&input, &[], &show, 1.0 / 60.0);
        let after = w.camera(&show);
        assert!((before.yaw - after.yaw - 0.3).abs() < 1e-4, "right");
        assert!((after.pitch - before.pitch - 0.2).abs() < 1e-4, "up");
    }
}

const FPS: f32 = 60.0;

const ZERO: Sticks = Sticks {
    throttle: 0.0,
    yaw: 0.0,
    pitch: 0.0,
    roll: 0.0,
    boost: false,
    awake: true,
};

/// The throttle that carries its weight.
const HOVER: Sticks = Sticks {
    throttle: 650.0 / 2300.0,
    ..ZERO
};

fn drone(w: &mut Walker, secs: f32, fps: f32, sticks: impl Fn(f32) -> Option<Sticks>) {
    let show = CathedralState::default();
    for i in 0..(secs * fps).round() as u32 {
        let input = WalkInput {
            drone: sticks(i as f32 / fps),
            ..Default::default()
        };
        w.step(&input, &[], &show, 1.0 / fps);
    }
}

/// Up over the nave and standing still.
fn in_the_air() -> Walker {
    let mut w = walker();
    w.set_mode(WalkMode::Fly);
    for i in 0..240 {
        let input = WalkInput {
            up: if i < 120 { 1.0 } else { 0.0 },
            ..Default::default()
        };
        w.step(&input, &[], &CathedralState::default(), 1.0 / FPS);
    }
    w
}

fn moved(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

#[test]
fn a_drone_waits_for_its_sticks_and_starts_without_a_jump() {
    let show = CathedralState::default();
    let mut w = in_the_air();
    let (at, saw) = (w.eye(), w.camera(&show));
    drone(&mut w, 2.0, FPS, |_| {
        Some(Sticks {
            awake: false,
            ..HOVER
        })
    });
    assert!(moved(at, w.eye()) < 0.01);
    drone(&mut w, 1.0 / FPS, FPS, |_| {
        Some(Sticks { yaw: 0.2, ..HOVER })
    });
    let c = w.camera(&show);
    assert!(moved(at, w.eye()) < 0.05);
    assert!((c.yaw - saw.yaw).abs() + (c.pitch - saw.pitch).abs() + c.roll.abs() < 0.03);
}

#[test]
fn a_drone_flies_like_one() {
    let show = CathedralState::default();
    let fly = |s: Sticks, secs| {
        let mut w = in_the_air();
        let a = w.eye();
        drone(&mut w, secs, FPS, |_| Some(s));
        let (b, c) = (w.eye(), w.camera(&show));
        ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], c)
    };
    // Full throttle climbs, none drops.
    assert!(
        fly(
            Sticks {
                throttle: 1.0,
                ..HOVER
            },
            0.8
        )
        .0[1]
            > 3.0
    );
    assert!(
        fly(
            Sticks {
                throttle: 0.0,
                ..HOVER
            },
            0.8
        )
        .0[1]
            < -1.5
    );
    // Leaning right goes right (+x, facing the altar) and the view leans right with it.
    let (d, c) = fly(Sticks { roll: 0.5, ..HOVER }, 0.8);
    assert!(d[0] > 0.3 && c.roll < -0.3, "{d:?} {c:?}");
    // Nose down goes ahead and looks down; turning right turns right.
    let (d, c) = fly(
        Sticks {
            pitch: 0.5,
            ..HOVER
        },
        0.6,
    );
    assert!(d[2] < -0.5 && c.pitch < -0.3, "{d:?} {c:?}");
    assert!(fly(Sticks { yaw: 0.5, ..HOVER }, 0.5).1.yaw < -0.2);
    // Nothing rights it: it keeps the bank it was left in.
    let mut w = in_the_air();
    drone(&mut w, 0.4, FPS, |_| Some(Sticks { roll: 0.6, ..HOVER }));
    drone(&mut w, 0.3, FPS, |_| Some(HOVER));
    let was = w.camera(&show).roll;
    drone(&mut w, 0.5, FPS, |_| Some(HOVER));
    assert!(was < -0.3 && (w.camera(&show).roll - was).abs() < 0.02);
    // Nobody there: it stops where it is, as it is.
    let at = w.eye();
    drone(&mut w, 2.0, FPS, |_| None);
    assert!(moved(at, w.eye()) < 0.01 && (w.camera(&show).roll - was).abs() < 0.02);
}

#[test]
fn a_drone_stays_in_the_world_at_any_frame_rate() {
    let show = CathedralState::default();
    let wild = |t: f32| {
        Some(Sticks {
            throttle: (t * 0.7).sin(),
            yaw: (t * 1.3).cos() * 0.5,
            pitch: (t * 0.9).sin() * 0.4,
            roll: (t * 0.4).sin() * 0.3,
            boost: t > 5.0,
            awake: true,
        })
    };
    let end = |fps| {
        let mut w = in_the_air();
        drone(&mut w, 3.0, fps, wild);
        w.eye()
    };
    let d = moved(end(60.0), end(180.0));
    assert!(d < 0.8, "{d}");
    let mut w = in_the_air();
    let mut last = w.eye();
    for i in 0..6000 {
        drone(&mut w, 1.0 / 30.0, 30.0, |_| wild(i as f32 / 30.0));
        let p = w.eye();
        assert!(moved(p, last) < 3.0 && p[1] >= 0.29);
        assert!(moved(p, [0.0, 10.0, -35.0]) <= 160.1);
        last = p;
    }
    let bad = Sticks {
        throttle: f32::NAN,
        roll: f32::INFINITY,
        ..ZERO
    };
    drone(&mut w, 0.5, FPS, |_| Some(bad));
    let c = w.camera(&show);
    let all = [c.yaw, c.pitch, c.roll, c.pos[0], c.pos[1], c.pos[2]];
    assert!(all.iter().all(|x| x.is_finite()));
}

#[test]
fn keys_take_over_and_walking_stands_up_again() {
    let show = CathedralState::default();
    for keys in [true, false] {
        let mut w = in_the_air();
        drone(&mut w, 0.4, FPS, |_| Some(Sticks { roll: 0.9, ..ZERO }));
        let mut last = w.camera(&show).roll;
        assert!(last.abs() > 0.5);
        if !keys {
            w.set_mode(WalkMode::Walk);
        }
        let go = WalkInput {
            forward: 1.0,
            ..Default::default()
        };
        for _ in 0..240 {
            w.step(&go, &[], &show, 1.0 / FPS);
            let roll = w.camera(&show).roll;
            assert!((roll - last).abs() < 0.25, "no jolt");
            last = roll;
        }
        assert_eq!(last, 0.0);
    }
}

#[test]
fn thrust_lifts_and_mass_weighs() {
    let climb = |thrust, mass| {
        let mut w = in_the_air();
        w.set_config(&CathedralConfig {
            drone_thrust_g: thrust,
            drone_mass_g: mass,
            ..Default::default()
        });
        let from = w.eye()[1];
        let up = Sticks {
            throttle: 1.0,
            ..ZERO
        };
        drone(&mut w, 0.6, FPS, |_| Some(up));
        w.eye()[1] - from
    };
    let usual = climb(2300.0, 650.0);
    assert!(climb(4000.0, 650.0) > usual * 1.5);
    assert!(climb(2300.0, 500.0) > usual * 1.2);
    // Too heavy to lift.
    assert!(climb(400.0, 650.0) < 0.0);
    // A tiny whoop lifts itself, and not at the speed of sound with a 5"'s motors.
    let whoop = climb(100.0, 25.0);
    assert!(whoop > 1.0 && whoop < 10.0, "{whoop}");
    assert!(climb(5000.0, 25.0) < 25.0);
}
