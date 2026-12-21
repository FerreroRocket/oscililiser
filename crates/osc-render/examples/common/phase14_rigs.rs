//! The Phase 14 hand-written test rigs and helpers, shared by the `phase14_stage` and `phase14_scope`
//! previews (included with `#[path]`, so each example uses what it needs).
#![allow(dead_code)]

use osc_core::rig::{Fixture, FixtureKind, LaserPattern, LaserShape, RigState, ShowStyle, Vec3};
use osc_core::{Band, Envelope, MusicState, Section};
use std::path::Path;

pub const FPS: f64 = 60.0;
pub const BPM: f64 = 174.0;

pub fn env(x: f32) -> Envelope {
    Envelope {
        value: x,
        fast: x,
        slow: x,
        delta: 0.0,
    }
}

pub fn state_at(t: f64) -> MusicState {
    let period = 60.0 / BPM;
    let beats = t / period;
    let mut s = MusicState {
        time: t,
        frame: (t * 187.5) as u64,
        tempo_bpm: BPM as f32,
        tempo_conf: 0.95,
        beat_phase: beats.fract() as f32,
        bar_phase: (beats / 4.0).fract() as f32,
        next_beat_at: (beats.floor() + 1.0) * period,
        section: Section::Groove,
        sub_pitch_hz: 55.0,
        sub_pitch_conf: 1.0,
        loudness: env(0.7),
        loudness_lufs: -9.0,
        flow: env(0.6),
        jitter: env(0.3),
        harshness: env(0.1),
        stereo_width: env(0.35),
        ..Default::default()
    };
    s.bands[Band::Sub as usize] = env(0.8);
    s.bands[Band::Bass as usize] = env(0.7);
    s.bands[Band::Mid as usize] = env(0.5);
    s.bands[Band::Presence as usize] = env(0.15);
    s
}

pub fn norm(v: Vec3) -> Vec3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / l, v[1] / l, v[2] / l]
}

pub fn head(id: u8, pos: Vec3, dir: Vec3, color: [f32; 3], angle: f32, soft: f32) -> Fixture {
    Fixture {
        kind: FixtureKind::MovingHead,
        id,
        position: pos,
        direction: norm(dir),
        color,
        intensity: 1.0,
        beam_angle: angle,
        softness: soft,
        ..Fixture::default()
    }
}

pub fn laser(id: u8, pos: Vec3, dir: Vec3, color: [f32; 3], pattern: LaserPattern) -> Fixture {
    Fixture {
        kind: FixtureKind::Laser,
        id,
        position: pos,
        direction: norm(dir),
        color,
        intensity: 1.0,
        laser: pattern,
        ..Fixture::default()
    }
}

pub fn rig_with(fixtures: &[Fixture], density: f32, puff: f32) -> RigState {
    let mut rig = RigState {
        style: ShowStyle::Stage,
        count: fixtures.len() as u8,
        ..RigState::default()
    };
    rig.fixtures[..fixtures.len()].copy_from_slice(fixtures);
    rig.haze.density = density;
    rig.haze.puff = puff;
    rig
}

/// (a) a club truss in perspective: five heads on the back truss (z = −0.5, lenses just inside the top of
/// the frame) and two on a forward pipe (z = −1.5), aimed at varied depths: some down onto the glass, some
/// out over the floor towards the viewer (foreshortened, widening, brighter near you), crossing in depth.
/// All pan slowly with phase offsets.
pub fn truss(t: f64, sweep_eye: bool) -> RigState {
    let t = t as f32;
    let cool = [0.65, 0.82, 1.0];
    let blue = [0.25, 0.45, 1.0];
    let magenta = [1.0, 0.2, 0.85];
    let amber = [1.0, 0.6, 0.2];
    // (position, base aim, colour, beam angle, softness, pan depth, pan rate)
    #[allow(clippy::type_complexity)]
    let spec: [(Vec3, Vec3, [f32; 3], f32, f32, f32, f32); 7] = [
        // back truss, left to right
        (
            [-1.7, 0.9, -0.5],
            [0.45, -0.75, -1.0],
            cool,
            0.16,
            0.35,
            0.25,
            0.55,
        ),
        (
            [-0.85, 0.9, -0.5],
            [0.15, -1.0, 0.22],
            magenta,
            0.11,
            0.25,
            0.2,
            0.7,
        ),
        (
            [0.0, 0.9, -0.5],
            [0.0, -0.55, -1.0],
            cool,
            0.22,
            0.5,
            0.18,
            0.45,
        ),
        (
            [0.85, 0.9, -0.5],
            [-0.65, -1.0, -0.35],
            blue,
            0.08,
            0.15,
            0.3,
            0.8,
        ),
        (
            [1.7, 0.9, -0.5],
            [-0.45, -0.75, -1.0],
            cool,
            0.16,
            0.35,
            0.25,
            0.6,
        ),
        // forward pipe: cross back towards the screen, through the other beams
        (
            [-1.15, 0.72, -1.5],
            [0.75, -1.0, 0.45],
            amber,
            0.1,
            0.2,
            0.22,
            0.65,
        ),
        (
            [1.15, 0.72, -1.5],
            [-0.75, -1.0, 0.5],
            magenta,
            0.1,
            0.2,
            0.22,
            0.5,
        ),
    ];
    let mut f = Vec::new();
    for (i, (pos, aim, col, angle, soft, depth, rate)) in spec.into_iter().enumerate() {
        let ph = i as f32 * 1.3;
        let pan = depth * (t * rate + ph).sin();
        let tilt = 0.12 * (t * rate * 0.7 + ph * 0.6).cos();
        let (s, c) = pan.sin_cos();
        // Pan about the vertical axis, tilt by nudging y.
        let mut dir = [
            aim[0] * c - aim[2] * s,
            aim[1] + tilt,
            aim[0] * s + aim[2] * c,
        ];
        if sweep_eye && i == 2 {
            // The centre head tilts up through the viewer's eye and back (glare test).
            let k = ((t - 2.0) / 1.75).clamp(0.0, 1.0);
            dir = [0.0, -0.55 + 0.75 * (k * std::f32::consts::PI).sin(), -1.0];
        }
        // Beams aimed at the viewer forward-scatter hard: run the wide ones lower, as an LD would.
        let towards_viewer =
            (-dir[2] / (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt()).max(0.0);
        let mut fx = head(i as u8, pos, dir, col, angle, soft);
        fx.intensity = 1.0 - 0.6 * towards_viewer * (angle / 0.22).min(1.0);
        f.push(fx);
    }
    rig_with(&f, 0.4, 0.0)
}

/// (b) floor laser fans sweeping up over the audience.
pub fn fans(t: f64) -> RigState {
    let sweep = 0.38 + 0.12 * (t as f32 * 1.3).sin();
    let p = |rot: f32| LaserPattern {
        shape: LaserShape::Fan,
        count: 24,
        spread: 1.5,
        rotation: rot,
        ..LaserPattern::default()
    };
    let g = [0.05, 1.0, 0.12];
    let f = vec![
        laser(10, [-1.3, -0.95, -0.3], [0.25, sweep, -1.0], g, p(0.05)),
        laser(
            11,
            [1.3, -0.95, -0.3],
            [-0.25, sweep * 0.8, -1.0],
            g,
            p(-0.05),
        ),
        laser(12, [0.0, -1.0, -0.2], [0.0, sweep + 0.1, -1.0], g, p(0.0)),
    ];
    rig_with(&f, 0.45, 0.0)
}

/// (c) a tunnel aimed just off the camera.
pub fn tunnel(t: f64) -> RigState {
    let pat = LaserPattern {
        shape: LaserShape::Tunnel,
        count: 36,
        spread: 0.32,
        rotation: t as f32 * 0.8,
        ..LaserPattern::default()
    };
    let f = vec![laser(
        20,
        [0.0, 0.25, -0.2],
        [0.05, -0.07, -1.0],
        [0.1, 0.9, 1.0],
        pat,
    )];
    rig_with(&f, 0.5, 0.0)
}

/// (d) a wide colour wash, two hard beams and a fog puff.
pub fn wash(t: f64) -> RigState {
    let a = t as f32 * 0.5;
    let f = vec![
        Fixture {
            kind: FixtureKind::Wash,
            ..head(
                30,
                [-1.6, 1.0, -0.8],
                [0.6, -1.0, 0.25],
                [1.0, 0.1, 0.6],
                0.85,
                0.9,
            )
        },
        Fixture {
            kind: FixtureKind::Wash,
            ..head(
                31,
                [1.6, 1.0, -0.8],
                [-0.6, -1.0, 0.25],
                [1.0, 0.45, 0.05],
                0.85,
                0.9,
            )
        },
        head(
            32,
            [-0.7, 0.98, -0.5],
            [0.25 + 0.1 * a.sin(), -1.0, -0.45],
            [1.0, 1.0, 1.0],
            0.045,
            0.05,
        ),
        head(
            33,
            [0.7, 0.98, -0.5],
            [-0.3, -1.0, -0.4 - 0.1 * a.cos()],
            [1.0, 1.0, 1.0],
            0.045,
            0.05,
        ),
    ];
    rig_with(&f, 0.3, 0.8)
}

/// Phase 14G: a blinder (flash lamp) at `pos`, aimed at the default camera with a small per-lamp spread.
pub fn blinder(id: u8, pos: Vec3, level: f32) -> Fixture {
    let to_cam = [-pos[0], -pos[1], -4.5 - pos[2]];
    let s = (f32::from(id) * 1.7).sin() * 0.04;
    Fixture {
        kind: FixtureKind::Blinder,
        id,
        position: pos,
        direction: norm([to_cam[0] / 3.2 + s, to_cam[1] / 3.2 - s, to_cam[2] / 3.2]),
        color: [1.0, 0.8, 0.55],
        intensity: level,
        beam_angle: 0.6,
        softness: 0.5,
        ..Fixture::default()
    }
}

/// The front truss row of `n` blinders (y 0.8, z −1.3, the 14G-1 layout), with a twinkly mix of levels.
pub fn blinder_row(first_id: u8, n: usize, t: f64, levels: &[f32]) -> Vec<Fixture> {
    (0..n)
        .map(|i| {
            let x = if n > 1 {
                -1.25 + 2.5 * i as f32 / (n - 1) as f32
            } else {
                0.0
            };
            // The desk's twinkle: a small fast shimmer of the level (±15 %).
            let tw = 1.0 + 0.15 * ((t as f32 * 37.0 + i as f32 * 2.3).sin());
            blinder(
                first_id + i as u8,
                [x, 0.8, -1.3],
                levels[i % levels.len()] * tw,
            )
        })
        .collect()
}

/// Floor heads (y −0.9, z −1.1) shooting up through the haze in a mirrored fan.
pub fn floor_heads(first_id: u8, n: usize, t: f64, color: [f32; 3]) -> Vec<Fixture> {
    (0..n)
        .map(|i| {
            let u = if n > 1 {
                i as f32 / (n - 1) as f32 * 2.0 - 1.0
            } else {
                0.0
            };
            let sway = 0.12 * (t as f32 * 0.8).sin();
            head(
                first_id + i as u8,
                [u * 1.2, -0.9, -1.1],
                [-u * 0.35 + sway * u.signum(), 1.0, 0.25 - 0.2 * u.abs()],
                color,
                0.1,
                0.25,
            )
        })
        .collect()
}

/// Some dim back-truss heads for context.
pub fn back_heads(first_id: u8, color: [f32; 3], level: f32) -> Vec<Fixture> {
    [-1.4f32, -0.5, 0.5, 1.4]
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let mut f = head(
                first_id + i as u8,
                [x, 0.92, -0.5],
                [-x * 0.3, -1.0, -0.35],
                color,
                0.12,
                0.3,
            );
            f.intensity = level;
            f
        })
        .collect()
}

/// 14G-2 scenes: `blinders` (a lit row of 8 over dim heads), `floor` (floor heads aimed up), `rig24`
/// (the 24-fixture perf rig: 6 top heads, 2 washes, 2 top lasers, 8 blinders, 4 floor heads, 2 floor
/// lasers; `rig24_dark` with the blinders at 0) and `blinders_dark` (the row at level 0).
pub fn rig_14g(name: &str, t: f64) -> Option<RigState> {
    Some(match name {
        "blinders" => {
            let mut f = blinder_row(0, 8, t, &[1.0, 0.55, 0.85, 0.3, 0.3, 0.85, 0.55, 1.0]);
            f.extend(back_heads(8, [0.25, 0.45, 1.0], 0.6));
            rig_with(&f, 0.4, 0.0)
        }
        "blinders_dark" => {
            let mut f = blinder_row(0, 8, t, &[0.0]);
            f.extend(back_heads(8, [0.25, 0.45, 1.0], 0.6));
            rig_with(&f, 0.4, 0.0)
        }
        "floor" => {
            let mut f = floor_heads(0, 4, t, [0.2, 0.75, 1.0]);
            f.extend(back_heads(4, [1.0, 0.25, 0.8], 0.5));
            rig_with(&f, 0.4, 0.2)
        }
        "rig24" | "rig24_dark" => {
            let mut f = back_heads(0, [0.3, 0.55, 1.0], 1.0);
            f.push(head(
                4,
                [-2.0, 0.92, -0.5],
                [0.5, -1.0, -0.3],
                [1.0, 0.3, 0.8],
                0.1,
                0.3,
            ));
            f.push(head(
                5,
                [2.0, 0.92, -0.5],
                [-0.5, -1.0, -0.3],
                [1.0, 0.3, 0.8],
                0.1,
                0.3,
            ));
            let mut w1 = head(
                6,
                [-0.9, 0.92, -0.5],
                [0.2, -1.0, -0.2],
                [1.0, 0.5, 0.1],
                0.7,
                0.9,
            );
            w1.kind = FixtureKind::Wash;
            let mut w2 = head(
                7,
                [0.9, 0.92, -0.5],
                [-0.2, -1.0, -0.2],
                [1.0, 0.5, 0.1],
                0.7,
                0.9,
            );
            w2.kind = FixtureKind::Wash;
            f.extend([w1, w2]);
            let fan = LaserPattern {
                shape: LaserShape::Fan,
                count: 24,
                spread: 0.9,
                ..LaserPattern::default()
            };
            f.push(laser(
                8,
                [-0.3, 0.92, -0.5],
                [0.0, -0.3, -1.0],
                [0.1, 1.0, 0.2],
                fan,
            ));
            f.push(laser(
                9,
                [0.3, 0.92, -0.5],
                [0.0, -0.3, -1.0],
                [0.1, 1.0, 0.2],
                fan,
            ));
            let levels: &[f32] = if name == "rig24" {
                &[1.0, 0.5, 0.8, 0.3]
            } else {
                &[0.0]
            };
            f.extend(blinder_row(10, 8, t, levels));
            f.extend(floor_heads(18, 4, t, [0.2, 0.75, 1.0]));
            f.push(laser(
                22,
                [-0.6, -0.9, -1.0],
                [0.0, 0.4, -1.0],
                [1.0, 0.1, 0.1],
                fan,
            ));
            f.push(laser(
                23,
                [0.6, -0.9, -1.0],
                [0.0, 0.4, -1.0],
                [1.0, 0.1, 0.1],
                fan,
            ));
            rig_with(&f, 0.4, 0.1)
        }
        // No fixtures: the stage pass doesn't run (the perf baseline).
        "none" => rig_with(&[], 0.4, 0.0),
        _ => return None,
    })
}

pub fn rig_for(name: &str, t: f64) -> RigState {
    if let Some(r) = rig_14g(name, t) {
        return r;
    }
    match name {
        "fans" => fans(t),
        "tunnel" => tunnel(t),
        "wash" => wash(t),
        "debug" => rig_with(
            &[
                head(
                    1,
                    [-2.5, 0.6, -1.0],
                    [1.0, -0.15, 0.0],
                    [1.0, 1.0, 1.0],
                    0.07,
                    0.15,
                ),
                head(
                    2,
                    [0.0, 1.4, -0.5],
                    [0.0, -1.0, -0.6],
                    [0.3, 0.6, 1.0],
                    0.07,
                    0.15,
                ),
                head(
                    3,
                    [1.0, 1.4, -0.5],
                    [0.3, -1.0, 0.0],
                    [1.0, 0.3, 0.6],
                    0.07,
                    0.15,
                ),
            ],
            0.4,
            0.0,
        ),
        "motion" => truss(t, true),
        _ => truss(t, false),
    }
}

pub fn save(path: &Path, px: &[u8], w: u32, h: u32) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

/// Premultiplied overlay over a fake desktop (dark blue wallpaper, a white window, a taskbar), for viewing
/// edge mode: any veil over the desktop shows at once on the white window.
pub fn over_desktop(px: &[u8], w: u32, h: u32) -> Vec<u8> {
    px.chunks(4)
        .enumerate()
        .flat_map(|(i, p)| {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let window = x > w / 5 && x < w * 3 / 5 && y > h / 6 && y < h * 2 / 3;
            let title = window && y < h / 6 + 22;
            let taskbar = y > h - 26;
            let bg: [u8; 3] = if title {
                [60, 90, 160]
            } else if window {
                [235, 235, 232]
            } else if taskbar {
                [30, 30, 34]
            } else {
                [18, 40, 78]
            };
            let a = 1.0 - f32::from(p[3]) / 255.0;
            let c = |v: u8, b: u8| (f32::from(v) + f32::from(b) * a).min(255.0) as u8;
            [c(p[0], bg[0]), c(p[1], bg[1]), c(p[2], bg[2]), 255]
        })
        .collect()
}
