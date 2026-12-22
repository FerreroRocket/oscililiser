//! What joins the orbs: lightning (harsh), standing-wave strands (harmony), ribbons and motes (soft),
//! comets (sound effects).

use crate::light::Light;
use crate::math::*;
use osc_core::rig::Vec3;
use osc_core::scene::Rgb;

/// An orb as the links see it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Body {
    pub at: Vec3,
    pub r: f32,
    pub color: Rgb,
}

impl Body {
    /// The surface point facing `to`, `off` picks a spot a little around it.
    fn port(&self, to: Vec3, off: Vec3) -> Vec3 {
        let d = unit(sub(to, self.at), [0.0, 1.0, 0.0]);
        mad(self.at, unit(mad(d, off, 0.45), d), self.r * 0.97)
    }
}

// ------------------------------------------------------------------------------------------ lightning

/// Fractal path from `a` to `b`: 2^levels segments by midpoint displacement. The coarse shape comes from
/// `slow` (it glides from one seed to the next: the crawl), the fine kinks from `quick` (the re-strikes).
fn bolt_path(a: Vec3, b: Vec3, levels: u32, slow: (u32, f32), quick: u32, rough: f32) -> Vec<Vec3> {
    let n = 1usize << levels;
    let mut p = vec![[0.0; 3]; n + 1];
    p[0] = a;
    p[n] = b;
    let span = len(sub(b, a));
    let (s, u) = frame(unit(sub(b, a), [1.0, 0.0, 0.0]));
    let mut step = n;
    let mut size = span * rough;
    let mut level = 0u32;
    while step > 1 {
        let half = step / 2;
        let mut i = half;
        while i < n {
            let key = i as u32 * 31 + level;
            let (x, y) = if level < 2 {
                let (h0, h1) = (hash(slow.0, key), hash(slow.0.wrapping_add(1), key));
                (
                    mix(h11(h0, 1), h11(h1, 1), slow.1),
                    mix(h11(h0, 2), h11(h1, 2), slow.1),
                )
            } else {
                let h = hash(quick, key);
                (h11(h, 1), h11(h, 2))
            };
            let mid = mul(add(p[i - half], p[i + half]), 0.5);
            p[i] = mad(mad(mid, s, x * size), u, y * size * 0.8);
            i += step;
        }
        size *= 0.54;
        step = half;
        level += 1;
    }
    p
}

/// How bright and forked a bolt is.
#[derive(Debug, Clone, Copy)]
pub struct Bolt {
    pub seed: u32,
    /// Crawl time, seconds since the arc was born.
    pub age: f64,
    /// Light of the channel.
    pub level: f32,
    /// 0 thin crawl .. 1 full strike: width, forks.
    pub power: f32,
}

/// Draw a forked arc between two orbs.
pub fn lightning(light: &mut Light, a: &Body, b: &Body, spark: Rgb, bolt: Bolt) {
    let Bolt {
        seed,
        age,
        level,
        power,
    } = bolt;
    if level <= 0.004 {
        return;
    }
    // Crawl: the coarse path drifts between shapes; the fine kinks jump about 14 times a second.
    let crawl = age * 1.7;
    // Consecutive shapes share a seed so that the glide joins up.
    let k = crawl.floor() as i64 as u32;
    let slow = (
        seed.wrapping_mul(977).wrapping_add(k),
        smooth(0.0, 1.0, fract(crawl)),
    );
    let quick = hash(seed, (age * 14.0) as i64 as u32 ^ 0x5A5A);
    let spot = |n: u32| {
        mix3(
            hvec(seed.wrapping_add(k), n),
            hvec(seed.wrapping_add(k + 1), n),
            slow.1,
        )
    };
    let (pa, pb) = (a.port(b.at, spot(1)), b.port(a.at, spot(2)));
    let path = bolt_path(pa, pb, 6, slow, quick, 0.17);
    let span = len(sub(pb, pa));
    let hot = |c: Rgb, w: f32| mix3(c, spark, w);
    let (ca, cb) = (a.color, b.color);

    // Forks: leave the channel at an angle, thinner and fainter, some fork again.
    let forks = 2 + (power * 4.0) as u32;
    for f in 0..forks {
        let h = hash(seed.wrapping_add(k / 2), 300 + f);
        let at = 6 + (h01(h, 1) * 46.0) as usize;
        let t = at as f32 / 64.0;
        let dir = unit(sub(path[at + 4], path[at - 4]), [1.0, 0.0, 0.0]);
        let (s, u) = frame(dir);
        let ang = h01(h, 2) * TAU;
        let away = mad(mul(s, ang.cos()), u, ang.sin());
        let forward = if f % 3 == 2 { -0.7 } else { 0.8 };
        let reach = span * mix(0.12, 0.34, h01(h, 3)) * (0.7 + 0.5 * power);
        let end = mad(
            path[at],
            unit(mad(mul(dir, forward), away, 0.85), away),
            reach,
        );
        let limb = bolt_path(path[at], end, 4, (hash(h, k), slow.1), hash(quick, f), 0.16);
        let c = mix3(ca, cb, t);
        if h01(h, 4) < 0.35 + 0.4 * power {
            let tip = mad(
                limb[9],
                unit(add(sub(end, path[at]), mul(hvec(h, 9), reach * 0.9)), dir),
                reach * 0.45,
            );
            let twig = bolt_path(
                limb[9],
                tip,
                3,
                (hash(h, k + 9), slow.1),
                hash(quick, f + 50),
                0.16,
            );
            light.line(
                twig,
                [mul(hot(c, 0.4), 0.7), [0.0; 3]],
                0.42 * level,
                0.6,
                false,
            );
        }
        light.line(
            limb,
            [hot(c, 0.45), mul(c, 0.12)],
            0.55 * level,
            0.75,
            false,
        );
    }

    // Crawlers: where it lands, sparks run over the orb's surface.
    for (body, port, n) in [(a, pa, 0u32), (b, pb, 1)] {
        for m in 0..2 {
            let out = unit(sub(port, body.at), [0.0, 1.0, 0.0]);
            let (s, u) = frame(out);
            let ang = mix(
                h01(seed.wrapping_add(k), 70 + n * 4 + m),
                h01(seed.wrapping_add(k + 1), 70 + n * 4 + m),
                slow.1,
            ) * TAU;
            let along = mad(mul(s, ang.cos()), u, ang.sin());
            let points = (0..11)
                .map(|j| {
                    let w = j as f32 / 10.0;
                    let kink = mul(hvec(quick, 400 + n * 40 + m * 20 + j), 0.13 * w);
                    let d = add(
                        add(mul(out, (w * 1.5).cos()), mul(along, (w * 1.5).sin())),
                        kink,
                    );
                    mad(body.at, unit(d, out), body.r * 1.04)
                })
                .collect();
            light.line(
                points,
                [hot(body.color, 0.5), mul(body.color, 0.1)],
                0.6 * level,
                0.7,
                false,
            );
        }
    }

    // The channel: a wide coloured sheath, and a thin hot core.
    let core = 0.35 + 0.4 * power;
    light.line(
        path.clone(),
        [ca, cb],
        0.22 * level,
        3.6 + 2.0 * power,
        false,
    );
    light.line(
        path,
        [hot(ca, core), hot(cb, core)],
        level,
        0.9 + 0.7 * power,
        false,
    );
}

// ------------------------------------------------------------------------------------------ harmony

/// Simple intervals: ratio within the octave, nodes of the standing wave, how consonant it is.
const INTERVALS: [(f32, u32, f32); 7] = [
    (1.0, 2, 1.0),
    (1.2, 6, 0.75),
    (1.25, 5, 0.85),
    (1.333_333, 4, 0.9),
    (1.5, 3, 1.0),
    (1.666_667, 5, 0.75),
    (2.0, 2, 1.0),
];

/// The interval between two pitches: (nodes, consonance 0..1).
pub fn interval(a: f32, b: f32) -> (u32, f32) {
    if !(a > 1.0 && b > 1.0 && a.is_finite() && b.is_finite()) {
        return (3, 0.0);
    }
    let octaves = (b / a).log2();
    let r = (octaves - octaves.floor()).exp2();
    INTERVALS
        .iter()
        .map(|&(x, n, w)| {
            let cents = 1200.0 * (r / x).log2();
            (n, w * (-(cents / 38.0).powi(2)).exp())
        })
        .fold((3, 0.0), |m, x| if x.1 > m.1 { x } else { m })
}

/// A silky band of threads between two orbs, vibrating as a standing wave with `nodes` loops.
pub fn strand(
    light: &mut Light,
    a: &Body,
    b: &Body,
    nodes: u32,
    level: f32,
    phase: f32,
    sway: f32,
) {
    if level <= 0.004 {
        return;
    }
    const N: usize = 49;
    const THREADS: usize = 7;
    let (pa, pb) = (a.port(b.at, [0.0; 3]), b.port(a.at, [0.0; 3]));
    let d = sub(pb, pa);
    let span = len(d);
    // Vibrate in the picture's plane, with a slight roll for depth.
    let side = unit(cross(d, [0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]);
    // The resting curve and the standing wave, shared by every thread.
    let lift = 0.10 * span * (0.4 + 0.25 * (sway * TAU).sin());
    let string: Vec<(Vec3, f32, f32)> = (0..N)
        .map(|j| {
            let s = j as f32 / (N - 1) as f32;
            let env = (s * std::f32::consts::PI).sin().max(0.0);
            let wave = (s * nodes as f32 * std::f32::consts::PI).sin() * (0.10 + 0.05 * span);
            let p = mad(pa, d, s);
            ([p[0], p[1] + lift * env, p[2]], env, wave * env.sqrt())
        })
        .collect();
    for t in 0..THREADS {
        let w = t as f32 / (THREADS - 1) as f32 * 2.0 - 1.0;
        // Each thread is the same string at another moment of its swing.
        let swing = ((phase + 0.23 * w) * TAU).sin() * 0.35 + 0.75 * w;
        let points = string
            .iter()
            .map(|&(p, env, wave)| mad(mad(p, side, wave * swing), [0.0, 0.0, 0.12], w * env))
            .collect();
        let glow = 0.55 + 0.45 * w.abs();
        light.line(points, [a.color, b.color], 0.26 * level * glow, 0.75, false);
    }
}

// ------------------------------------------------------------------------------------------ softness

/// Filaments that flow out of an orb along a slow swirl, `n`th of them.
pub fn ribbon(light: &mut Light, body: &Body, n: u32, time: f64, level: f32) {
    if level <= 0.004 {
        return;
    }
    const N: usize = 60;
    const STEP: f32 = 0.085;
    let spin = fract(time * 0.017 + f64::from(h01(n, 5))) * TAU;
    let tilt = h11(n, 6);
    let out = unit([spin.cos(), 0.35 + 0.5 * tilt, spin.sin()], [0.0, 1.0, 0.0]);
    let mut p = mad(body.at, out, body.r * 1.02);
    let mut dir = out;
    let mut spine = Vec::with_capacity(N);
    for _ in 0..N {
        spine.push(p);
        let mut v = curl(p, time + f64::from(n) * 3.0);
        // Stay over the ground and inside the scene.
        v[1] += 1.6 * smooth(-0.3, -1.0, p[1]) - 1.2 * smooth(1.2, 2.0, p[1]);
        v[2] += 1.5 * smooth(0.0, -1.5, p[2]);
        dir = unit(mad(dir, unit(v, dir), 0.17), dir);
        p = mad(p, dir, STEP);
    }
    for t in 0..4 {
        let w = t as f32 / 3.0 - 0.5;
        let points: Vec<Vec3> = (0..N)
            .map(|j| {
                let s = j as f32 / (N - 1) as f32;
                let twist = s * 5.0 + spin * 2.0 + tilt * 3.0;
                let wide = 0.20 * (s * std::f32::consts::PI).sin() * w;
                let q = spine[j];
                [
                    q[0] + wide * twist.sin() * 0.6,
                    q[1] + wide * twist.cos(),
                    q[2] + wide * twist.sin(),
                ]
            })
            .collect();
        light.line(
            points,
            [body.color, mul(body.color, 0.25)],
            level * (0.34 - 0.16 * w.abs()),
            0.7,
            true,
        );
    }
}

/// Drifting specks of light.
pub fn motes(light: &mut Light, colors: &[Rgb], time: f64, level: f32, aspect: f32) {
    if level <= 0.004 {
        return;
    }
    const COUNT: u32 = 64;
    for n in 0..COUNT {
        let r = |k: u32| h01(n + 500, k);
        // A slow climb that wraps; each mote fades in at the bottom and out at the top.
        let rise = fract(time * f64::from(mix(0.012, 0.03, r(1))) + f64::from(r(2)));
        let sway = fract(time * f64::from(mix(0.02, 0.05, r(3))) + f64::from(r(4))) * TAU;
        let z = mix(-1.5, 7.0, r(5));
        let half = (z + 5.4) * 0.33 * aspect.clamp(0.4, 3.6);
        let p = [
            (r(6) * 2.0 - 1.0) * half + 0.22 * sway.sin(),
            mix(-1.1, 2.3, rise),
            z + 0.2 * sway.cos(),
        ];
        let fade = smooth(0.0, 0.2, rise) * smooth(1.0, 0.75, rise);
        let twinkle = 0.65 + 0.35 * (sway * 2.0 + r(7) * TAU).sin();
        let c = colors[n as usize % colors.len()];
        light.glow(
            p,
            mix(0.012, 0.030, r(8) * r(8)),
            c,
            0.75 * level * fade * twinkle,
        );
    }
}

// ------------------------------------------------------------------------------------------ comets

/// A spark thrown from one orb to another by a sound effect.
#[derive(Debug, Clone, Copy)]
pub struct Comet {
    pub from: usize,
    pub to: usize,
    pub seed: u32,
    /// 0..1 on the way, up to 1 + TAIL while the trail runs in.
    pub s: f32,
    /// Seconds for the trip.
    pub time: f32,
    pub strength: f32,
    /// Coils: > 0 widening (rising sounds), < 0 narrowing.
    pub coil: f32,
    /// A held sweep: it hovers near the end until the sound stops.
    pub held: bool,
}

/// Length of the trail, as a share of the trip.
pub const TAIL: f32 = 0.42;

impl Comet {
    /// The place on the path at `s` 0..1.
    fn at(&self, a: &Body, b: &Body, s: f32) -> Vec3 {
        let span = len(sub(b.at, a.at));
        let mut ctrl = mul(add(a.at, b.at), 0.5);
        ctrl[1] += (0.35 + 0.45 * h01(self.seed, 1)) * span.max(1.0);
        ctrl[0] += 0.35 * h11(self.seed, 2) * span;
        ctrl[2] -= 0.9 * h01(self.seed, 3);
        let i = 1.0 - s;
        let p = add(
            add(mul(a.at, i * i), mul(ctrl, 2.0 * i * s)),
            mul(b.at, s * s),
        );
        // Keep the top of the arc in the picture.
        [
            p[0],
            if p[1] > 1.45 {
                1.45 + (p[1] - 1.45) * 0.35
            } else {
                p[1]
            },
            p[2],
        ]
    }

    pub fn draw(&self, light: &mut Light, a: &Body, b: &Body, level: f32) {
        const N: usize = 49;
        let head = self.s.min(1.0);
        let tail = (self.s - TAIL).max(0.0);
        if tail >= head {
            return;
        }
        let e = level * self.strength * smooth(0.0, 0.08, self.s);
        let point = |s: f32| self.at(a, b, s);
        let core: Vec<Vec3> = (0..N)
            .map(|k| point(mix(tail, head, k as f32 / (N - 1) as f32)))
            .collect();
        let dir = unit(sub(core[N - 1], core[N - 4]), [1.0, 0.0, 0.0]);
        let (u, v) = frame(dir);
        let color = mix3(a.color, b.color, head);
        // Two coils wind around the trail: wide where the sound is going.
        for side in [0.0, 0.5] {
            let points = (0..N)
                .map(|k| {
                    let s = mix(tail, head, k as f32 / (N - 1) as f32);
                    let w = k as f32 / (N - 1) as f32;
                    let grow = if self.coil >= 0.0 { 1.0 - w } else { w };
                    let r =
                        0.12 * self.coil.abs() * (0.25 + grow) * (w * std::f32::consts::PI).sin();
                    let (sn, cs) = ((s * 9.0 + side) * TAU).sin_cos();
                    mad(mad(core[k], u, r * cs), v, r * sn)
                })
                .collect();
            light.line(points, [mul(a.color, 0.08), color], 0.5 * e, 0.7, false);
        }
        let nose = core[N - 1];
        light.line(
            core,
            [mul(a.color, 0.1), mix3(color, [1.0; 3], 0.35)],
            0.9 * e,
            1.3,
            false,
        );
        if self.s < 1.0 {
            light.glow(nose, 0.05, mix3(color, [1.0; 3], 0.4), 1.6 * e);
            light.glow(nose, 0.16, color, 0.3 * e);
        }
    }
}
