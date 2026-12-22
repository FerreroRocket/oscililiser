//! Reactive environments: the land outside plays its own part, on the church's beat but not mirroring
//! it. It picks its own shapes, turns its own colours and sends rings of light outwards.
//!
//! It only reads the music: nothing else in the show depends on it.

use super::anim::{Ease, Env, Tween, approach, clean, hash, pick};
use super::ear::Ear;
use super::tune::*;
use osc_core::cathedral::{LAND_BANDS, LAND_SHOCKS, LandShape, LandShock, LandShow};
use osc_core::{EventKind, MusicState, NUM_BANDS, Section};

use LandShape::{Calm, Canyon, Peaks, Rings, Swell, Vortex};

/// A ring on its way out.
#[derive(Debug, Clone, Copy)]
struct Ring {
    born: f64,
    speed: f32,
    level: f32,
    hue: f32,
}

impl Ring {
    /// As seen at `t`; all zero once it is over.
    fn at(&self, t: f64) -> LandShock {
        let age = (t - self.born).max(0.0) as f32;
        let radius = LAND_SHOCK_FROM_M + self.speed * age;
        let x = (radius / LAND_SHOCK_END_M).min(1.0);
        let attack = (age / LAND_SHOCK_ATTACK_S).min(1.0);
        let level = self.level * attack * (1.0 - x).powi(2);
        if x >= 1.0 {
            return LandShock::default();
        }
        let (a, b) = LAND_SHOCK_WIDTH_M;
        LandShock {
            radius,
            level: level.clamp(0.0, 1.0),
            width: a + (b - a) * x,
            hue: self.hue,
        }
    }

    /// Still too bright to be replaced.
    fn busy(&self, t: f64) -> bool {
        let s = self.at(t);
        let rising = t - self.born < f64::from(LAND_SHOCK_ATTACK_S);
        s.radius > 0.0 && (rising || s.level >= LAND_SHOCK_FAINT)
    }
}

/// The land's mind.
#[derive(Debug, Clone)]
pub struct Land {
    /// 0 off .. 1 on, moving at a steady rate.
    on: f32,
    a: LandShape,
    b: LandShape,
    /// `a` to `b`.
    fade: Tween,
    /// Wanted after the running fade, over this many beats.
    next: Option<(LandShape, f64)>,
    /// Shapes chosen so far (seeds the hash).
    changes: u32,
    /// Downbeats since the last choice.
    bars: u32,
    section: Section,
    /// When the land answers a drop.
    drop_at: Option<f64>,
    height: f32,
    slam: f32,
    breath: Env,
    speed: f32,
    travel: f64,
    hue: f64,
    nudge: f32,
    glow: f32,
    /// The user's sliders, eased: `LandShow::waves` and `wobble`.
    share: [f32; 2],
    bands: [f32; LAND_BANDS],
    rings: [Option<Ring>; LAND_SHOCKS],
    launched: u32,
    last_launch: f64,
}

impl Default for Land {
    fn default() -> Self {
        Land {
            on: 0.0,
            a: Calm,
            b: Calm,
            fade: Tween::at(0.0),
            next: None,
            changes: 0,
            bars: 0,
            section: Section::Intro,
            drop_at: None,
            height: 0.1,
            slam: 0.0,
            breath: Env::default(),
            speed: 0.3,
            travel: 0.0,
            hue: 0.0,
            nudge: 0.0,
            glow: 0.0,
            share: [1.0; 2],
            bands: [0.0; LAND_BANDS],
            rings: [None; LAND_SHOCKS],
            launched: 0,
            last_launch: f64::NEG_INFINITY,
        }
    }
}

fn gentle(s: LandShape) -> bool {
    matches!(s, Calm | Swell)
}

/// The music's bands, low to high, spread over the land's.
fn spread(state: &MusicState) -> [f32; LAND_BANDS] {
    let band = |i: usize| clean(state.bands[i].fast, 0.0, 1.0);
    std::array::from_fn(|i| {
        let x = i as f32 * (NUM_BANDS - 1) as f32 / (LAND_BANDS - 1) as f32;
        let k = (x as usize).min(NUM_BANDS - 2);
        let f = x - k as f32;
        band(k) * (1.0 - f) + band(k + 1) * f
    })
}

impl Land {
    /// The shape it is heading for.
    fn target(&self) -> LandShape {
        self.next.map_or(self.b, |n| n.0)
    }

    fn fading(&self) -> bool {
        self.a != self.b
    }

    fn start(&mut self, to: LandShape, t: f64, dur: f64) {
        self.b = to;
        self.fade = Tween::at(0.0);
        self.fade.go(1.0, t, dur, Ease::Smooth);
    }

    /// Head for a shape. A running fade is finished first (hurried if this one is urgent).
    fn change(&mut self, to: LandShape, ear: &Ear, beats: f64) {
        self.bars = 0;
        if to == self.target() {
            return;
        }
        self.nudge += LAND_HUE_NUDGE;
        if !self.fading() {
            self.start(to, ear.t, ear.beats_s(beats));
            return;
        }
        self.next = (to != self.b).then_some((to, beats));
        let hurry = ear.beats_s(LAND_FADE_BEATS.2);
        if beats <= LAND_FADE_BEATS.2 && self.fade.start + self.fade.dur > ear.t + hurry {
            self.fade.go(1.0, ear.t, hurry, Ease::Smooth);
        }
    }

    /// One of `from`, never the one it is already heading for.
    fn choose(&mut self, from: &[LandShape]) -> LandShape {
        self.changes = self.changes.wrapping_add(1);
        let now = self.target();
        let weights: [f32; 6] =
            std::array::from_fn(|i| f32::from(u8::from(i < from.len() && from[i] != now)));
        from[pick(&weights, hash(self.changes, 131)).min(from.len() - 1)]
    }

    fn launch(&mut self, at: f64, strength: f32, drop: bool) {
        let t = at;
        // The last slot is kept free for drops.
        let open = if drop { LAND_SHOCKS } else { LAND_SHOCKS - 1 };
        let level_at = |r: &Option<Ring>| r.map_or(0.0, |r| r.at(t).level);
        let slot = self.rings[..open]
            .iter()
            .position(|r| r.is_none_or(|r| !r.busy(t)))
            .or_else(|| {
                // A drop may not be lost: it takes the faintest.
                drop.then(|| {
                    (0..open)
                        .min_by(|&i, &j| {
                            level_at(&self.rings[i]).total_cmp(&level_at(&self.rings[j]))
                        })
                        .unwrap_or(0)
                })
            });
        let Some(slot) = slot else {
            return;
        };
        self.launched = self.launched.wrapping_add(1);
        self.last_launch = at;
        let (slow, fast) = LAND_SHOCK_MPS;
        self.rings[slot] = Some(Ring {
            born: at,
            speed: slow + (fast - slow) * strength,
            level: strength,
            hue: hash(self.launched, 137) * 0.6 - 0.3,
        });
    }

    pub fn rebase(&mut self, then: f64, now: f64) {
        self.fade.rebase(then, now);
        for r in self.rings.iter_mut().flatten() {
            r.born += now - then;
        }
        self.drop_at = self.drop_at.map(|d| d + now - then);
        self.breath = Env::default();
        self.last_launch = f64::NEG_INFINITY;
    }

    /// Advance one frame. `section` and `build` are the Conductor's; `on` is the user's toggle,
    /// `share` their sliders for the hills and the buildings.
    pub fn update(
        &mut self,
        ear: &Ear,
        state: &MusicState,
        section: Section,
        build: f32,
        on: bool,
        share: [f32; 2],
    ) -> LandShow {
        let (t, dt) = (ear.t, ear.dt);
        let step = dt / LAND_TOGGLE_S;
        self.on = if on {
            (self.on + step).min(1.0)
        } else {
            (self.on - step).max(0.0)
        };

        for (now, to) in self.share.iter_mut().zip(share) {
            if self.on <= 0.0 || (*now - to).abs() < 1e-3 {
                *now = to;
            }
            approach(now, to, LAND_SHARE_TAU_S, dt);
        }

        let silent = ear.silent;
        let quiet = super::looks::calm(ear);
        let energy = clean(ear.energy, 0.0, 1.0);
        let bass = clean(ear.bass, 0.0, 1.0);
        let build = clean(build, 0.0, 1.0);
        let changed = section != self.section;
        self.section = section;
        let drop = section == Section::Drop && !silent;

        // -------------------------------------------------------- shapes
        if self.fading() && self.fade.value(t) >= 1.0 {
            self.a = self.b;
            self.fade = Tween::at(0.0);
            if let Some((to, beats)) = self.next.take() {
                self.start(to, t, ear.beats_s(beats));
            }
        }
        if changed && drop {
            self.drop_at = Some(t + ear.beats_s(LAND_DROP_LAG_BEATS));
            self.bars = 0;
        }
        if silent {
            self.drop_at = None;
            self.change(Calm, ear, LAND_FADE_BEATS.0);
        } else if changed {
            if matches!(section, Section::Breakdown | Section::Outro) {
                self.drop_at = None;
                if !gentle(self.target()) {
                    let to = self.choose(&[Calm, Swell]);
                    self.change(to, ear, LAND_FADE_BEATS.0);
                }
            } else if matches!(section, Section::Groove | Section::BuildUp) && self.target() == Calm
            {
                self.change(Swell, ear, LAND_FADE_BEATS.0);
            }
        }
        if self.drop_at.is_some_and(|at| t >= at) {
            self.drop_at = None;
            let to = self.choose(&[Peaks, Canyon, Vortex]);
            self.change(to, ear, LAND_FADE_BEATS.1);
            self.slam = LAND_SLAM;
            self.launch(t, 1.0, true);
        }

        // -------------------------------------------------------- beat
        for b in &ear.beats {
            if b.in_bar != 0 || silent {
                continue;
            }
            self.bars += 1;
            let every = if quiet { LAND_BARS.1 } else { LAND_BARS.0 };
            let restless = quiet && !gentle(self.target());
            if self.drop_at.is_none() && (self.bars >= every || restless) {
                let to = if quiet {
                    self.choose(&[Calm, Swell])
                } else {
                    self.choose(&[Swell, Peaks, Canyon, Rings, Vortex])
                };
                self.change(to, ear, LAND_FADE_BEATS.0);
            }
            if energy >= LAND_SHOCK_ENERGY && !quiet && b.at - self.last_launch >= ear.beats_s(1.0)
            {
                self.launch(b.at, 0.4 + 0.4 * energy, false);
            }
        }
        for e in &ear.due {
            if e.kind != EventKind::Kick || silent {
                continue;
            }
            let s = clean(e.strength, 0.0, 1.0);
            let tau = LAND_KICK_TAU_BEATS * ear.period;
            self.breath
                .hit(e.time, 0.5 + 0.5 * s, LAND_KICK_ATTACK_S, tau);
            let (least, beats) = LAND_SHOCK_KICK;
            if s >= least && !quiet && e.time - self.last_launch >= ear.beats_s(beats) - 0.05 {
                self.launch(e.time, 0.35 + 0.45 * s * energy.max(0.5), false);
            }
        }

        // -------------------------------------------------------- continuous
        approach(&mut self.slam, 0.0, LAND_SLAM_TAU_S, dt);
        let rest = if silent {
            0.1
        } else {
            let base = 0.2 + 0.45 * energy + 0.2 * bass;
            let base = if quiet { base * 0.7 } else { base };
            let base = base + 0.5 * build + if drop { 0.2 + self.slam } else { 0.0 };
            // Room above for the breathing: the top is 1.5.
            base.min(1.12)
        };
        // The slam hits fast; everything else swells.
        let tau = if rest > self.height + 0.25 {
            0.15
        } else {
            LAND_HEIGHT_TAU_S
        };
        approach(&mut self.height, rest, tau, dt);
        let kick = clean(self.breath.value(t), 0.0, 1.0);
        let beat = (ear.beat_pos.rem_euclid(1.0) * std::f64::consts::TAU).cos() as f32;
        let beat = (0.5 + 0.5 * beat).powi(2) * if quiet { 0.0 } else { energy };
        let height = self.height * (1.0 + LAND_KICK * kick + LAND_BEAT * beat) + 0.05 * kick;

        let speed = if silent {
            0.15
        } else {
            0.35 + 1.5 * energy + 1.2 * build + if drop { 0.6 } else { 0.0 }
        };
        approach(&mut self.speed, speed, 0.7, dt);
        self.travel += f64::from(self.speed * dt);
        // Shapes jump when it wraps: only while nobody sees them.
        if self.on <= 0.0 {
            self.travel = self.travel.rem_euclid(4096.0);
        }

        let turn = ear.beats_s(BAR * LAND_HUE_BARS);
        let turn = f64::from(dt) / turn * f64::from(0.5 + energy);
        let mut left = self.nudge;
        approach(&mut left, 0.0, LAND_HUE_NUDGE_TAU_S, dt);
        self.hue = (self.hue + turn + f64::from(self.nudge - left)).rem_euclid(64.0);
        self.nudge = left;

        let glow = if silent {
            0.05
        } else {
            0.12 + 0.55 * bass + 0.35 * clean(ear.lead, 0.0, 1.0)
        };
        approach(&mut self.glow, glow.min(1.0), 0.15, dt);
        let heard = spread(state);
        for (now, heard) in self.bands.iter_mut().zip(heard) {
            let to = if silent { 0.0 } else { heard };
            let tau = if to > *now {
                LAND_BAND_TAU_S.0
            } else {
                LAND_BAND_TAU_S.1
            };
            approach(now, to, tau, dt);
        }

        if self.on <= 0.0 {
            return LandShow::default();
        }
        LandShow {
            amount: Ease::Smooth.at(self.on),
            a: self.a,
            b: self.b,
            mix: if self.fading() {
                clean(self.fade.value(t), 0.0, 1.0)
            } else {
                0.0
            },
            height: clean(height, 0.0, 1.5),
            waves: self.share[0],
            wobble: self.share[1],
            travel: self.travel as f32,
            hue: self.hue as f32,
            glow: clean(self.glow, 0.0, 1.0),
            bands: self.bands.map(|b| clean(b, 0.0, 1.0)),
            shocks: self
                .rings
                .map(|r| r.map_or(LandShock::default(), |r| r.at(t))),
        }
    }
}
