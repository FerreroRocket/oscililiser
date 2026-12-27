//! Real stage lights (`[dmx]`): [`SceneParams`] to a DMX universe. Each light copies a virtual one: its
//! colour, its brightness and, for moving heads, where it points.
//!
//! What the FlashLimiter did to the strobe and the blinders is already in the scene (CLAUDE.md rule 6).
//! But the desk also pulses lights that only cover a small part of a screen, while a real light fills the
//! room. So [`FlashMeter`]s limit how often each real light, and all of them together, may light up.

use crate::layout::{Position, build};
use osc_core::config::{FlashConfig, RigPlacement};
use osc_core::dmx::{
    Channel, DmxConfig, DmxFixture, LightId, LightKind, LightPlace, TestAim, UNIVERSE,
};
use osc_core::rig::{Fixture, FixtureKind, LaserShape, MAX_LASER_RAYS, Vec3, laser_rays};
use osc_core::scene::{Rgb, SceneParams};
use std::collections::VecDeque;

/// One DMX universe, channel 1 first.
pub type Universe = [u8; UNIVERSE];

/// A change in light smaller than this doesn't count as a flash (WCAG 2.3.1: 10 % of full).
const FLASH_STEP: f32 = 0.1;
/// Flashes per second with the rate limit off: the FlashLimiter's technical ceiling.
const MAX_RATE: f32 = 32.0;
/// A light that was refused a flash but stays on in the show comes back after this long, seconds.
const REFUSED_S: f64 = 0.5;

/// Counts one light's flashes and holds back the ones over the limit.
#[derive(Debug, Clone, Default)]
struct FlashMeter {
    /// The light went up last (else down).
    up: bool,
    /// The highest level since it went up, or the lowest since it went down.
    extreme: f32,
    /// When it went up.
    onsets: VecDeque<f64>,
    /// Since when a flash is being refused.
    refused: Option<f64>,
}

impl FlashMeter {
    /// The level it may show, at most `want`. `rate` = flashes per second.
    fn limit(&mut self, time: f64, want: f32, rate: f32) -> f32 {
        let hold = self.extreme + FLASH_STEP;
        if self.up || want <= hold {
            self.refused = None;
            return want;
        }
        let (most, window) = if rate >= 1.0 {
            (rate.floor() as usize, 1.0)
        } else {
            (1, 1.0 / f64::from(rate.max(1e-3)))
        };
        while self.onsets.front().is_some_and(|t| time - t > window) {
            self.onsets.pop_front();
        }
        let waiting = self.refused.is_some_and(|t| time - t < REFUSED_S);
        if waiting || self.onsets.len() >= most {
            // Skip this flash as a whole, rather than joining it late and off the beat.
            self.refused.get_or_insert(time);
            return hold;
        }
        self.refused = None;
        want
    }

    /// The level shown.
    fn shown(&mut self, time: f64, level: f32) {
        if self.up {
            self.extreme = self.extreme.max(level);
            if level < self.extreme - FLASH_STEP {
                self.up = false;
                self.extreme = level;
            }
        } else {
            self.extreme = self.extreme.min(level);
            if level > self.extreme + FLASH_STEP + 1e-4 {
                self.up = true;
                self.extreme = level;
                self.onsets.push_back(time);
            }
        }
    }
}

/// What one real light shows.
#[derive(Debug, Clone, Default)]
struct Lamp {
    meter: FlashMeter,
    /// Pan and tilt from the centre of its range, degrees.
    aim: [f32; 2],
    color: Rgb,
    level: f32,
}

/// Turns scenes into DMX. Pure: the caller passes the time.
#[derive(Debug, Clone, Default)]
pub struct DmxDesk {
    lamps: Vec<Lamp>,
    room: FlashMeter,
}

impl DmxDesk {
    /// The universe for this scene. `strobes` = strobes are allowed (setting and hotkey). `time` in
    /// seconds, never going back.
    pub fn show(
        &mut self,
        time: f64,
        scene: &SceneParams,
        rig: &RigPlacement,
        flash: &FlashConfig,
        strobes: bool,
        cfg: &DmxConfig,
    ) -> Universe {
        self.lamps.resize_with(cfg.fixtures.len(), Lamp::default);
        let rate = if flash.limit_rate || !strobes {
            flash.max_per_second
        } else {
            MAX_RATE
        };
        let places = build(rig, 16.0 / 9.0);
        let mut total = 0.0;
        for (i, (lamp, f)) in self.lamps.iter_mut().zip(&cfg.fixtures).enumerate() {
            let mut want = 0.0;
            if cfg.test != 0 {
                let to = match cfg.test_aim {
                    TestAim::Up => [0.0, 1.0, 0.0],
                    TestAim::Front => [0.0, 0.0, -1.0],
                    TestAim::Left => [-1.0, 0.0, 0.0],
                    TestAim::Right => [1.0, 0.0, 0.0],
                };
                lamp.aim = aim(f, to, false, [0.0; 2]);
                lamp.color = [1.0; 3];
                want = f32::from(u8::from(i + 1 == usize::from(cfg.test)));
            } else if f.follow == LightId::Strobe {
                if strobes {
                    want = scene.strobe.level;
                    lamp.color = colour(scene.strobe.color, cfg.saturation);
                }
            } else if let Some((v, hung)) = find(f.follow, &places, scene) {
                want = v.intensity;
                lamp.color = colour(v.color, cfg.saturation);
                lamp.aim = aim(f, direction(v), hung, lamp.aim);
            }
            let want = if want.is_finite() { want } else { 0.0 };
            let want = want.clamp(0.0, 1.0) * f.brightness * cfg.brightness;
            lamp.level = lamp.meter.limit(time, want, rate);
            total += lamp.level;
        }
        // The room: lights taking turns may add up to more flashes than any one of them makes.
        let mean = total / self.lamps.len().max(1) as f32;
        let shown = self.room.limit(time, mean, rate);
        self.room.shown(time, shown);
        let k = if mean > 0.0 { shown / mean } else { 1.0 };
        for lamp in &mut self.lamps {
            lamp.level *= k;
            lamp.meter.shown(time, lamp.level);
        }
        self.write(cfg)
    }

    /// Everything dark, the heads staying where they are.
    pub fn dark(&mut self, time: f64, cfg: &DmxConfig) -> Universe {
        self.lamps.resize_with(cfg.fixtures.len(), Lamp::default);
        self.room.shown(time, 0.0);
        for lamp in &mut self.lamps {
            lamp.level = 0.0;
            lamp.meter.shown(time, 0.0);
        }
        self.write(cfg)
    }

    fn write(&self, cfg: &DmxConfig) -> Universe {
        let mut out = [0; UNIVERSE];
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        // Off stays 0 when the dimming part starts higher up.
        let dim = |v: f32, [lo, hi]: [u8; 2]| match byte(v) {
            0 => 0,
            _ => (f32::from(lo) + v.min(1.0) * f32::from(hi.saturating_sub(lo))).round() as u8,
        };
        for (lamp, f) in self.lamps.iter().zip(&cfg.fixtures) {
            let dimmer = f.channels.contains(&Channel::Dimmer);
            let k = if dimmer { 1.0 } else { lamp.level };
            let [r, g, b] = lamp.color;
            // White LEDs carry the white part; the colours still help towards full white.
            let white = r.min(g).min(b);
            let rest = if f.channels.contains(&Channel::White) {
                white * (1.0 - white)
            } else {
                0.0
            };
            let word = |aim: f32, range: f32| {
                ((aim / range + 0.5).clamp(0.0, 1.0) * 65535.0).round() as u16
            };
            let pan = word(lamp.aim[0], f.pan_range).to_be_bytes();
            let tilt = word(lamp.aim[1], f.tilt_range).to_be_bytes();
            let first = usize::from(f.address.max(1)) - 1;
            for (slot, c) in out.iter_mut().skip(first).zip(&f.channels) {
                *slot = match *c {
                    Channel::Pan => pan[0],
                    Channel::PanFine => pan[1],
                    Channel::Tilt => tilt[0],
                    Channel::TiltFine => tilt[1],
                    Channel::Dimmer => dim(lamp.level, f.dimmer_range),
                    Channel::Red => byte((r - rest) * k),
                    Channel::Green => byte((g - rest) * k),
                    Channel::Blue => byte((b - rest) * k),
                    Channel::White => byte(white * k),
                    Channel::Amber => byte((r.min(2.0 * g) - b) * k),
                    Channel::Fixed(v) => v,
                };
            }
        }
        out
    }
}

/// The virtual light `id` in the scene, and whether it hangs (from a truss) rather than stands.
fn find<'a>(
    id: LightId,
    places: &[crate::layout::Spec],
    scene: &'a SceneParams,
) -> Option<(&'a Fixture, bool)> {
    let LightId::Rig(place, kind, n) = id else {
        return None;
    };
    let kind = match kind {
        LightKind::Spotlight => FixtureKind::MovingHead,
        LightKind::Laser => FixtureKind::Laser,
        LightKind::Blinder => FixtureKind::Blinder,
        LightKind::Wash => FixtureKind::Wash,
    };
    let here = |s: &crate::layout::Spec| match place {
        LightPlace::Top => s.place == Position::Top,
        LightPlace::Front => s.place == Position::Front,
        LightPlace::Floor => s.place == Position::Floor,
        LightPlace::Left => s.place == Position::Side && s.position[0] < 0.0,
        LightPlace::Right => s.place == Position::Side && s.position[0] > 0.0,
    };
    // The rig's fixtures are in layout order: left to right, towers from the top.
    let (i, _) = places
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == kind && here(s))
        .nth(usize::from(n).checked_sub(1)?)?;
    let f = scene.rig.fixtures[..usize::from(scene.rig.count).min(scene.rig.fixtures.len())]
        .get(i)
        .filter(|f| f.kind == kind)?;
    Some((f, matches!(place, LightPlace::Top | LightPlace::Front)))
}

/// Where the light `f` follows points, as a standing head should show it (hanging lights are mirrored), with
/// length 1. `None` = it isn't in the scene.
pub fn virtual_aim(f: &DmxFixture, scene: &SceneParams, rig: &RigPlacement) -> Option<Vec3> {
    let places = build(rig, 16.0 / 9.0);
    let (v, hung) = find(f.follow, &places, scene)?;
    let mut d = direction(v);
    if hung {
        d[1] = -d[1];
    }
    let len = d.iter().map(|v| v * v).sum::<f32>().sqrt();
    (len > 1e-6).then(|| d.map(|v| v / len))
}

/// Where a virtual light points: for a laser with separate beams, the middle of the lit ones.
fn direction(f: &Fixture) -> Vec3 {
    if f.kind != FixtureKind::Laser || f.laser.shape != LaserShape::Beams {
        return f.direction;
    }
    let mut rays = [[0.0; 3]; MAX_LASER_RAYS];
    let n = laser_rays(f, &mut rays);
    let mut sum = [0.0; 3];
    for r in &rays[..n] {
        for (s, v) in sum.iter_mut().zip(r) {
            *s += v;
        }
    }
    if sum.iter().map(|v| v * v).sum::<f32>() > 1e-3 {
        sum
    } else {
        f.direction
    }
}

/// Pan and tilt (degrees from the centre of the range) that point the head along `dir`.
///
/// Mid-range, a head points straight away from its base: up if it stands, down if it hangs. Following a
/// hanging light, a standing head mirrors it, so it never needs to point through its own base. Of the ways
/// to aim at the same spot, take the one closest to `last`, so the head doesn't swing round while lit.
fn aim(f: &DmxFixture, dir: Vec3, hung: bool, last: [f32; 2]) -> [f32; 2] {
    let flat = (dir[0] * dir[0] + dir[2] * dir[2]).sqrt();
    let away = if hung { -dir[1] } else { dir[1] };
    if !(flat + away.abs()).is_finite() || flat + away.abs() < 1e-6 {
        return last;
    }
    let tilt = flat.atan2(away).to_degrees();
    let pan = dir[0].atan2(-dir[2]).to_degrees();
    let window = |[lo, hi]: [f32; 2], range: f32| ((lo - 0.5) * range, (hi - 0.5) * range);
    let (pan_lo, pan_hi) = window(f.pan_limit, f.pan_range);
    let (tilt_lo, tilt_hi) = window(f.tilt_limit, f.tilt_range);
    let sign = |invert: bool| if invert { -1.0 } else { 1.0 };
    let mut best = (f32::MAX, last);
    for (p, t) in [(pan, tilt), (pan + 180.0, -tilt)] {
        for turn in -3i8..=3 {
            // Straight up or down, any pan will do.
            let p = if tilt < 1.0 {
                last[0]
            } else {
                sign(f.invert_pan) * (p + 360.0 * f32::from(turn)) + f.pan_offset
            };
            let t = sign(f.invert_tilt) * t + f.tilt_offset;
            let to = [p.clamp(pan_lo, pan_hi), t.clamp(tilt_lo, tilt_hi)];
            // Being out of reach costs far more than travelling.
            let miss = (p - to[0]).abs() + (t - to[1]).abs();
            let cost = 100.0 * miss + (to[0] - last[0]).abs() + (to[1] - last[1]).abs();
            if cost < best.0 {
                best = (cost, to);
            }
        }
    }
    best.1
}

/// A light's colour at full level, its white part reduced by `saturation` (pure white stays white).
fn colour(c: Rgb, saturation: f32) -> Rgb {
    let c = c.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
    let peak = |c: Rgb| c[0].max(c[1]).max(c[2]);
    let top = peak(c);
    if top <= 0.0 {
        return [0.0; 3];
    }
    let white = saturation * c[0].min(c[1]).min(c[2]);
    let pure = c.map(|v| v - white);
    let p = peak(pure);
    // Nearly white has hardly any colour to bring out.
    if p <= 0.02 * top {
        return [1.0; 3];
    }
    pure.map(|v| v / p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::Config;
    use osc_core::config::DEFAULT_TOML;

    fn config(fixtures: Vec<DmxFixture>) -> Config {
        let mut c: Config = toml::from_str(DEFAULT_TOML).unwrap();
        c.dmx.saturation = 0.0;
        c.dmx.fixtures = fixtures;
        c.validate().unwrap();
        c
    }

    fn light(follow: &str, address: u16, channels: &str) -> DmxFixture {
        DmxFixture {
            follow: LightId::try_from(follow.to_owned()).unwrap(),
            address,
            channels: channels
                .split(' ')
                .map(|c| Channel::try_from(c.to_owned()).unwrap())
                .collect(),
            ..DmxFixture::default()
        }
    }

    /// The default rig, dark; every fixture red and pointing straight up.
    fn scene(c: &Config) -> SceneParams {
        let mut s = SceneParams::default();
        let specs = build(&c.show.rig, 16.0 / 9.0);
        s.rig.count = specs.len() as u8;
        s.rig.fixtures = specs
            .iter()
            .map(|sp| Fixture {
                kind: sp.kind,
                position: sp.position,
                direction: [0.0, 1.0, 0.0],
                color: [1.0, 0.0, 0.0],
                ..Fixture::default()
            })
            .collect();
        s
    }

    fn show(d: &mut DmxDesk, t: f64, s: &SceneParams, c: &Config) -> Universe {
        d.show(t, s, &c.show.rig, &c.flash, true, &c.dmx)
    }

    /// Index of a virtual light in the rig, found by where it hangs.
    fn nth(c: &Config, place: Position, kind: FixtureKind, n: usize) -> usize {
        let specs = build(&c.show.rig, 16.0 / 9.0);
        let mut at: Vec<usize> = (0..specs.len())
            .filter(|&i| specs[i].place == place && specs[i].kind == kind)
            .collect();
        at.sort_by(|&a, &b| specs[a].position[0].total_cmp(&specs[b].position[0]));
        at[n]
    }

    #[test]
    fn every_light_copies_its_own_virtual_one() {
        let c = config(vec![
            light("floor.spotlight.2", 1, "dimmer red green blue"),
            light("top.spotlight.1", 10, "red green blue 255"),
            light("floor.spotlight.2", 20, "0 red dimmer"),
            light("floor.spotlight.12", 30, "dimmer red"),
        ]);
        let mut s = scene(&c);
        let a = nth(&c, Position::Floor, FixtureKind::MovingHead, 1);
        let b = nth(&c, Position::Top, FixtureKind::MovingHead, 0);
        s.rig.fixtures[a].intensity = 0.8;
        s.rig.fixtures[b].intensity = 0.4;
        s.rig.fixtures[b].color = [0.0, 0.5, 1.0];
        let u = show(&mut DmxDesk::default(), 0.0, &s, &c);
        assert_eq!(u[..4], [204, 255, 0, 0], "dimmer and full colour");
        assert_eq!(u[9..13], [0, 51, 102, 255], "no dimmer: dimmed colour");
        assert_eq!(
            u[19..22],
            [0, 255, 204],
            "two lights may follow the same one"
        );
        assert_eq!(u[29..31], [0, 0], "not in the rig: dark");
        assert!(u[40..].iter().all(|&v| v == 0));
    }

    #[test]
    fn every_name_in_the_rig_finds_a_different_light() {
        for l in [
            osc_core::config::RigLayout::Minimal,
            osc_core::config::RigLayout::Club,
            osc_core::config::RigLayout::Arena,
        ] {
            let mut c = config(vec![]);
            c.show.rig = RigPlacement::preset(l);
            let s = scene(&c);
            let specs = build(&c.show.rig, 16.0 / 9.0);
            let mut seen: Vec<*const Fixture> = LightId::all(&c.show.rig)
                .into_iter()
                .filter(|id| *id != LightId::Strobe)
                .map(|id| std::ptr::from_ref(find(id, &specs, &s).unwrap().0))
                .collect();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), specs.len());
        }
    }

    #[test]
    fn heads_point_where_the_virtual_light_points() {
        let mut f = light("floor.spotlight.1", 1, "pan pan_fine tilt tilt_fine dimmer");
        // Straight up: centred. Towards the viewer, level: 90° of tilt.
        assert_eq!(aim(&f, [0.0, 1.0, 0.0], false, [0.0; 2]), [0.0, 0.0]);
        let near = |a: [f32; 2], b: [f32; 2]| {
            assert!(
                (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01,
                "{a:?} {b:?}"
            );
        };
        near(aim(&f, [0.0, 0.0, -1.0], false, [0.0; 2]), [0.0, 90.0]);
        near(aim(&f, [1.0, 1.0, 0.0], false, [80.0, 40.0]), [90.0, 45.0]);
        // A hanging light is mirrored: straight down is centred.
        near(aim(&f, [0.0, -1.0, 0.0], true, [0.0; 2]), [0.0, 0.0]);
        near(aim(&f, [1.0, -1.0, 0.0], true, [80.0, 40.0]), [90.0, 45.0]);
        // Sweeping over the top tips the head over instead of spinning it round.
        let mut last = aim(&f, [0.0, 1.0, -0.5], false, [0.0; 2]);
        for i in 0..=100 {
            let z = -0.5 + i as f32 * 0.01;
            let next = aim(&f, [0.0, 1.0, z], false, last);
            assert!((next[0] - last[0]).abs() < 0.01, "{last:?} {next:?}");
            assert!((next[1] - last[1]).abs() < 2.0, "{last:?} {next:?}");
            last = next;
        }
        // Inverted, turned, and kept inside its limits.
        f.invert_pan = true;
        f.pan_offset = 10.0;
        near(
            aim(&f, [1.0, 1.0, 0.0], false, [-80.0, 40.0]),
            [-80.0, 45.0],
        );
        f.pan_limit = [0.4, 0.6];
        f.tilt_limit = [0.5, 0.6];
        for i in 0..200 {
            let (s, c) = (i as f32 * 0.37).sin_cos();
            let a = aim(&f, [s, 0.3 * c, c], false, [0.0; 2]);
            assert!(
                a[0].abs() <= 54.01 && (-0.01..=27.01).contains(&a[1]),
                "{a:?}"
            );
        }
        // The bytes: 45° of 270° above the middle.
        let c = config(vec![light(
            "floor.spotlight.1",
            1,
            "pan pan_fine tilt tilt_fine",
        )]);
        let mut s = scene(&c);
        let k = nth(&c, Position::Floor, FixtureKind::MovingHead, 0);
        s.rig.fixtures[k].direction = [0.0, 1.0, -1.0];
        let u = show(&mut DmxDesk::default(), 0.0, &s, &c);
        assert_eq!(u16::from_be_bytes([u[0], u[1]]), 32768);
        let tilt = f32::from(u16::from_be_bytes([u[2], u[3]])) / 65535.0;
        assert!((tilt - (0.5 + 45.0 / 270.0)).abs() < 1e-3);
    }

    /// Flashes per second, the most in any second: rises of more than a tenth after a fall as big.
    fn worst(levels: &[f32], fps: usize) -> usize {
        let (mut up, mut extreme, mut at) = (false, 0.0f32, vec![]);
        for (i, &l) in levels.iter().enumerate() {
            let turn = if up {
                l < extreme - 0.11
            } else {
                l > extreme + 0.11
            };
            if turn {
                up = !up;
                extreme = l;
                if up {
                    at.push(i);
                }
            } else {
                extreme = if up { extreme.max(l) } else { extreme.min(l) };
            }
        }
        at.iter()
            .map(|&a| at.iter().filter(|&&b| (a..a + fps).contains(&b)).count())
            .max()
            .unwrap_or(0)
    }

    /// Eight lights following eight virtual ones that all flash `hz` times a second, `spread` apart.
    /// Returns each light's level and the mean of all.
    fn flashing(c: &Config, hz: f64, spread: f64, strobes: bool) -> (Vec<Vec<f32>>, Vec<f32>) {
        let fps = 40;
        let mut d = DmxDesk::default();
        let mut s = scene(c);
        let specs = build(&c.show.rig, 16.0 / 9.0);
        let ids: Vec<LightId> = c.dmx.fixtures.iter().map(|f| f.follow).collect();
        let n = ids.len();
        let mut lamps = vec![vec![]; n];
        let mut mean = vec![];
        for i in 0..fps * 8 {
            let t = i as f64 / fps as f64;
            for (k, id) in ids.iter().enumerate() {
                let on = (t * hz + k as f64 * spread).rem_euclid(1.0) < 0.5;
                let from = std::ptr::from_ref(find(*id, &specs, &s).unwrap().0);
                let j = s.rig.fixtures.iter().position(|f| std::ptr::eq(f, from));
                s.rig.fixtures[j.unwrap()].intensity = f32::from(u8::from(on));
            }
            let u = d.show(t, &s, &c.show.rig, &c.flash, strobes, &c.dmx);
            for (k, l) in lamps.iter_mut().enumerate() {
                l.push(f32::from(u[k]) / 255.0);
            }
            mean.push(u[..n].iter().map(|&v| f32::from(v) / 255.0).sum::<f32>() / n as f32);
        }
        (lamps, mean)
    }

    fn eight(c: &mut Config) {
        c.dmx.fixtures = LightId::all(&c.show.rig)
            .into_iter()
            .filter(|id| *id != LightId::Strobe)
            .take(8)
            .enumerate()
            .map(|(i, id)| light(&id.to_string(), i as u16 + 1, "dimmer"))
            .collect();
        assert_eq!(c.dmx.fixtures.len(), 8);
    }

    #[test]
    fn real_lights_never_flash_faster_than_the_limit() {
        let mut c = config(vec![]);
        eight(&mut c);
        for hz in [2.0, 4.0, 7.3, 13.0, 19.0] {
            for spread in [0.0, 0.1, 0.125, 0.3, 0.5] {
                let (lamps, mean) = flashing(&c, hz, spread, true);
                for l in &lamps {
                    assert!(worst(l, 40) <= 3, "{hz} Hz, {spread}: a light");
                    assert!(l.iter().any(|&v| v > 0.9), "it still works");
                }
                assert!(worst(&mean, 40) <= 3, "{hz} Hz, {spread}: the room");
            }
        }
        // Slow enough: untouched.
        let (lamps, _) = flashing(&c, 2.0, 0.0, true);
        assert_eq!(worst(&lamps[0], 40), 2);
        // The limit can be lowered, or switched off; strobes off keeps it whatever the switch says.
        c.flash.max_per_second = 1.0;
        assert_eq!(worst(&flashing(&c, 9.0, 0.0, true).0[0], 40), 1);
        c.flash.max_per_second = 3.0;
        c.flash.limit_rate = false;
        assert!(worst(&flashing(&c, 9.0, 0.0, true).0[0], 40) >= 8);
        assert!(worst(&flashing(&c, 9.0, 0.0, false).0[0], 40) <= 3);
    }

    #[test]
    fn strobe_test_light_and_dark() {
        let mut c = config(vec![
            light("strobe", 1, "dimmer red green blue"),
            light("top.spotlight.1", 11, "pan dimmer red"),
        ]);
        let mut s = scene(&c);
        s.strobe.level = 0.6;
        s.strobe.color = [1.0; 3];
        let mut d = DmxDesk::default();
        assert_eq!(show(&mut d, 0.0, &s, &c)[..4], [153, 255, 255, 255]);
        // Strobes off: dark at once.
        let u = d.show(0.1, &s, &c.show.rig, &c.flash, false, &c.dmx);
        assert_eq!(u[0], 0);
        // Test: only light 2, white and centred.
        c.dmx.test = 2;
        let u = show(&mut d, 2.0, &s, &c);
        assert_eq!((u[0], &u[10..13]), (0, &[128, 255, 255][..]));
        // Pointed at the viewers' right: a quarter turn, and level.
        c.dmx.test_aim = TestAim::Right;
        let u = show(&mut d, 2.5, &s, &c);
        assert_eq!(u[10], 170, "(90 of 540 degrees above the middle)");
        c.dmx.fixtures[1].invert_pan = true;
        assert_eq!(show(&mut d, 2.6, &s, &c)[10], 85);
        c.dmx.fixtures[1].invert_pan = false;
        c.dmx.test_aim = TestAim::Up;
        show(&mut d, 2.7, &s, &c);
        // Dark: the head stays put.
        let u = d.dark(3.0, &c.dmx);
        assert_eq!((u[0], &u[10..12]), (0, &[128, 0][..]));
    }

    #[test]
    fn colours_suit_leds() {
        assert_eq!(colour([0.5, 0.5, 0.5], 0.8), [1.0; 3]);
        let c = colour([1.0, 0.5, 0.5], 0.8);
        assert!(c[0] == 1.0 && c[1] < 0.2);
        // White LEDs take the white part, and full white uses everything.
        let mut cfg = config(vec![light("strobe", 1, "red green blue white amber")]);
        let mut s = scene(&cfg);
        s.strobe.level = 1.0;
        s.strobe.color = [1.0; 3];
        let u = show(&mut DmxDesk::default(), 0.0, &s, &cfg);
        assert_eq!(u[..5], [255, 255, 255, 255, 0]);
        s.strobe.color = [1.0, 0.5, 0.0];
        cfg.dmx.brightness = 0.5;
        let u = show(&mut DmxDesk::default(), 0.0, &s, &cfg);
        assert_eq!(u[..5], [128, 64, 0, 0, 128]);
    }

    #[test]
    fn the_dimmer_stays_out_of_the_lights_own_strobe() {
        let mut c = config(vec![light("strobe", 1, "dimmer")]);
        c.dmx.fixtures[0].dimmer_range = [8, 134];
        let mut s = scene(&c);
        s.strobe.color = [1.0; 3];
        for (level, value) in [(0.0, 0), (0.5, 71), (1.0, 134)] {
            s.strobe.level = level;
            assert_eq!(show(&mut DmxDesk::default(), 0.0, &s, &c)[0], value);
        }
    }
}
