//! A Twinkly Christmas tree as an extra light: [`SceneParams`] and LED positions to LED colours.
//!
//! The tree is seen from the front and stretched to fill the stage, so the rig's beams cross it the way
//! they cross the screen. Everything here follows what the Director already decided: the only full-tree
//! flash is `strobe.level`, which the FlashLimiter wrote (CLAUDE.md rule 6).

use osc_core::color::{ElementSlot, gradient_at};
use osc_core::config::TreeConfig;
use osc_core::rig::{FixtureKind, MAX_LASER_RAYS, SCREEN_HEIGHT, laser_rays};
use osc_core::scene::{Rgb, SceneParams};

/// Half the stage width the tree is stretched over, world metres.
const HALF_WIDTH: f32 = 1.8;
/// How far a beam reaches, world metres.
const REACH: f32 = 3.5;
/// `BassBody::scale_pulse` of a full kick.
const FULL_PULSE: f32 = 0.01;

/// LED positions scaled to the unit tree: x and z in -1..1 around the trunk, y from 0 (base) to 1 (tip).
pub fn normalise(raw: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in raw {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let half = ((hi[0] - lo[0]).max(hi[2] - lo[2]) * 0.5).max(1e-6);
    let height = (hi[1] - lo[1]).max(1e-6);
    raw.iter()
        .map(|p| {
            [
                (p[0] - (lo[0] + hi[0]) * 0.5) / half,
                (p[1] - lo[1]) / height,
                (p[2] - (lo[2] + hi[2]) * 0.5) / half,
            ]
        })
        .collect()
}

/// Positions for an unmapped tree: a string wound evenly up a cone from the base.
pub fn spiral(n: usize) -> Vec<[f32; 3]> {
    (0..n)
        .map(|i| {
            let y = 1.0 - (1.0 - (i as f32 + 0.5) / n as f32).sqrt();
            let (s, c) = (y * 12.0 * std::f32::consts::TAU).sin_cos();
            [(1.0 - y) * c, y, (1.0 - y) * s]
        })
        .collect()
}

/// A lit streak in the stage's front view.
struct Streak {
    from: [f32; 2],
    dir: [f32; 2],
    width: f32,
    /// Widening per metre along the beam.
    widen: f32,
    color: Rgb,
}

impl Streak {
    fn level(&self, p: [f32; 2]) -> f32 {
        let r = [p[0] - self.from[0], p[1] - self.from[1]];
        let len2 = self.dir[0] * self.dir[0] + self.dir[1] * self.dir[1];
        // Metres along the beam (`dir` is the front-view part of a unit vector, so |dir| ≤ 1).
        let t = ((r[0] * self.dir[0] + r[1] * self.dir[1]) / len2.max(1e-6)).clamp(0.0, REACH);
        let (dx, dy) = (r[0] - self.dir[0] * t, r[1] - self.dir[1] * t);
        let sigma = self.width + self.widen * t;
        let q = (dx * dx + dy * dy) / (2.0 * sigma * sigma);
        if q > 6.0 { 0.0 } else { (-q).exp() }
    }
}

/// Lights falling on one LED. The strongest dominates the colour: plain adding turns crossing beams white.
#[derive(Default)]
struct Mix {
    sum: Rgb,
    weight: f32,
    level: f32,
}

impl Mix {
    fn add(&mut self, c: Rgb, k: f32) {
        let level = k * c[0].max(c[1]).max(c[2]);
        let w = level * level * level;
        if w > 0.0 {
            // The colour at full level, weighted.
            for (s, v) in self.sum.iter_mut().zip(c) {
                *s += v * k / level * w;
            }
            self.weight += w;
            self.level = self.level.max(level);
        }
    }

    /// The mixed colour, its white part reduced by `saturation` (pure white stays white).
    fn colour(&self, saturation: f32) -> Rgb {
        if self.weight <= 0.0 {
            return [0.0; 3];
        }
        let white = saturation * self.sum[0].min(self.sum[1]).min(self.sum[2]);
        let c = self.sum.map(|v| v - white);
        let peak = c[0].max(c[1]).max(c[2]);
        if peak <= 0.0 {
            return [self.level; 3];
        }
        c.map(|v| v * self.level / peak)
    }
}

/// A stable pseudo-random number in 0..1 for an LED and a lamp.
fn hash(i: usize, id: u8) -> f32 {
    let mut h =
        (i as u32 + 1).wrapping_mul(0x9E37_79B9) ^ (u32::from(id) + 1).wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// The colour of every LED this frame, 0..255 linear RGB. `leds` are unit-tree positions.
pub fn colours(scene: &SceneParams, leds: &[[f32; 3]], cfg: &TreeConfig) -> Vec<[u8; 3]> {
    let mut streaks = Vec::new();
    let mut lamps = Vec::new();
    for f in scene.rig.active() {
        let from = [f.position[0], f.position[1]];
        let k = f.intensity * cfg.beams;
        let mut push = |d: [f32; 3], width: f32, widen: f32, k: f32| {
            streaks.push(Streak {
                from,
                dir: [d[0], d[1]],
                width,
                widen,
                color: f.color.map(|c| c * k),
            });
        };
        let widen = (f.beam_angle * 0.5).tan();
        match f.kind {
            FixtureKind::Off => {}
            FixtureKind::MovingHead => push(f.direction, 0.12, widen, k),
            FixtureKind::Wash => push(f.direction, 0.2, widen, 0.3 * k),
            FixtureKind::Laser => {
                let mut rays = [[0.0; 3]; MAX_LASER_RAYS];
                let n = laser_rays(f, &mut rays);
                for (i, d) in rays[..n].iter().enumerate() {
                    if i >= 32 || f.laser.mask & (1 << i) != 0 {
                        push(*d, 0.06, 0.0, 0.7 * k);
                    }
                }
            }
            FixtureKind::Blinder => lamps.push((f.id, f.color, f.intensity * cfg.sparkle)),
        }
    }

    let sc = &scene.scene_colors;
    let stops = &sc.scope_stops[..usize::from(sc.scope_stop_count).min(sc.scope_stops.len())];
    let pulse = (scene.bass_body.scale_pulse / FULL_PULSE).clamp(0.0, 1.0);
    let phase = scene.beat.beat_phase.clamp(0.0, 1.0);
    let burst = cfg.burst * scene.moods.drop * scene.beat.lock * (1.0 - phase) * (1.0 - phase);
    let accent = sc.elements[ElementSlot::Accent as usize];

    leds.iter()
        .enumerate()
        .map(|(i, &[x, y, z])| {
            let mut mix = Mix::default();
            // The scope colour: a faint glow, and bass swelling up from the base.
            let base = if stops.is_empty() {
                sc.elements[ElementSlot::Scope as usize]
            } else {
                gradient_at(stops, y)
            };
            let swell = ((pulse - y) * 5.0 + 0.5).clamp(0.0, 1.0) * pulse;
            mix.add(base, cfg.glow + cfg.bass * swell);
            // Drops: a ring running out from the middle on every beat.
            if burst > 0.0 {
                let r = (x * x + z * z + 4.0 * (y - 0.4) * (y - 0.4)).sqrt();
                let d = (r - 1.3 * phase) / 0.18;
                mix.add(accent, burst * (-0.5 * d * d).exp());
            }
            let p = [x * HALF_WIDTH, (y - 0.5) * SCREEN_HEIGHT];
            for s in &streaks {
                mix.add(s.color, s.level(p));
            }
            for &(id, color, k) in &lamps {
                if hash(i, id) < 0.12 {
                    mix.add(color, k);
                }
            }
            let mut c = mix.colour(cfg.saturation).map(|v| v * scene.master);
            for (v, s) in c.iter_mut().zip(scene.strobe.color) {
                *v += s * scene.strobe.level;
            }
            // Too bright: scale down, keeping the hue.
            let k = 255.0 * cfg.brightness / c[0].max(c[1]).max(c[2]).max(1.0);
            c.map(|v| (v * k).round() as u8)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::rig::Fixture;

    #[test]
    fn layouts_fill_the_unit_tree() {
        let raw: Vec<_> = spiral(400)
            .iter()
            .map(|p| [p[0] * 3.0 + 7.0, p[1] * 0.5 - 2.0, p[2] * 3.0])
            .collect();
        let n = normalise(&raw);
        assert_eq!(n.len(), 400);
        for p in &n {
            assert!(p[0].abs() <= 1.001 && p[2].abs() <= 1.001);
            assert!((-0.001..=1.001).contains(&p[1]));
        }
        // Degenerate layouts stay finite.
        assert!(
            normalise(&[[1.0; 3]; 3])
                .iter()
                .flatten()
                .all(|v| v.is_finite())
        );
    }

    #[test]
    fn beams_bass_and_strobe_light_the_right_leds() {
        let cfg = TreeConfig {
            glow: 0.0,
            ..TreeConfig::default()
        };
        let leds = [[0.0, 0.05, 0.0], [0.0, 0.9, 0.0], [0.9, 0.05, 0.0]];
        let mut s = SceneParams {
            master: 1.0,
            ..SceneParams::default()
        };
        s.scene_colors.elements[ElementSlot::Scope as usize] = [0.0, 1.0, 0.0];
        assert!(colours(&s, &leds, &cfg).iter().flatten().all(|&v| v == 0));

        s.bass_body.scale_pulse = 0.005;
        let c = colours(&s, &leds, &cfg);
        assert!(c[0][1] > 50 && c[1][1] == 0, "{c:?}");

        // A head straight down the middle lights the trunk, not the edge.
        s.bass_body.scale_pulse = 0.0;
        s.rig.count = 1;
        s.rig.fixtures[0] = Fixture {
            kind: FixtureKind::MovingHead,
            position: [0.0, 1.4, -0.5],
            direction: [0.0, -1.0, 0.0],
            color: [1.0, 0.0, 0.0],
            intensity: 1.0,
            beam_angle: 0.1,
            ..Fixture::default()
        };
        let c = colours(&s, &leds, &cfg);
        assert!(c[0][0] > 200 && c[1][0] > 200 && c[2][0] == 0, "{c:?}");

        s.strobe.level = 1.0;
        s.strobe.color = [1.0; 3];
        assert!(colours(&s, &leds, &cfg).iter().all(|c| c[2] > 100));
    }
}
