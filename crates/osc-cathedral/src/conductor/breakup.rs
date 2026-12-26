//! The building coming apart and finding its way home, one [`Tween`] per zone and movement.

use super::anim::{Ease, Env, Tween, approach, hash, pick};
use super::ear::Ear;
use super::tune::*;
use crate::plan::{APSE_Z, TRANSEPT_END};
use osc_core::cathedral::{Break, Formation, NUM_ZONES, Zone, ZoneBreak};

const OUT: usize = 0;
const FALL: usize = 1;
const FLOAT: usize = 2;
const GATHER: usize = 3;
const BONES: usize = 4;

/// Ways of bursting. The last one leaves the stones and shows the neon skeleton.
pub const EXPLODE: u32 = 0;
pub const WALLS_FALL: u32 = 1;
pub const VAULT_FIRST: u32 = 2;
pub const NEON: u32 = 3;

// Zone order: nave vault, walls L R, aisles L R, piers, crossing, apse, altar, west, floor, furniture.
type Amounts = [f32; NUM_ZONES];
const EXPLODE_OUT: Amounts = [
    0.95, 0.95, 0.95, 0.9, 0.9, 0.85, 0.85, 0.85, 0.0, 0.9, 0.0, 0.95,
];
const EXPLODE_FLOAT: Amounts = [0.4, 0.5, 0.5, 0.5, 0.5, 0.35, 0.5, 0.4, 0.0, 0.4, 0.0, 0.6];
const WALLS_OUT: Amounts = [
    0.9, 0.85, 0.85, 0.82, 0.82, 0.0, 0.5, 0.4, 0.0, 0.85, 0.0, 0.5,
];
const WALLS_FALLS: Amounts = [
    0.0, 0.8, 0.8, 0.9, 0.9, 0.0, 0.25, 0.35, 0.0, 0.85, 0.0, 0.4,
];
const WALLS_FLOAT: Amounts = [
    0.3, 0.25, 0.25, 0.2, 0.2, 0.0, 0.25, 0.15, 0.0, 0.2, 0.0, 0.5,
];
/// How much of the stone skeleton goes with an explosion. Broken piers stay as stumps.
const EXPLODE_BONES: Amounts = [
    1.0, 1.0, 1.0, 0.95, 0.95, 0.62, 0.8, 0.9, 0.0, 0.95, 0.0, 0.0,
];
// A gentle opening: the vault lifts, the walls part.
const GENTLE_OUT: Amounts = [
    0.45, 0.3, 0.3, 0.12, 0.12, 0.0, 0.3, 0.15, 0.0, 0.15, 0.0, 0.2,
];
const GENTLE_FLOAT: Amounts = [
    0.5, 0.3, 0.3, 0.2, 0.2, 0.0, 0.35, 0.25, 0.0, 0.25, 0.0, 0.6,
];
const VAULT_OUT: Amounts = [
    0.95, 0.9, 0.9, 0.85, 0.85, 0.0, 0.8, 0.65, 0.0, 0.85, 0.0, 0.85,
];
/// Beats after the burst at which each zone goes, when the vault goes first.
const VAULT_DELAY: Amounts = [
    0.0, 4.0, 6.0, 8.0, 10.0, 12.0, 4.0, 12.0, 14.0, 8.0, 0.0, 2.0,
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Closed,
    Open,
    /// Opened gently: hovering until called home.
    Gentle,
    /// The vault lifted by a hit, to settle again from `until`.
    Lift {
        until: f64,
    },
    /// Stones flying home, to land at `land`; `again` = burst once more a bar later.
    Returning {
        land: f64,
        again: bool,
        gentle: bool,
    },
    /// Whole for a bar between two bursts.
    Held {
        until: f64,
    },
}

#[derive(Debug, Clone)]
pub struct Breakup {
    zones: [[Tween; 5]; NUM_ZONES],
    phase: Phase,
    pub variant: u32,
    amount: f32,
    since_bar: u32,
    planned: u32,
    /// Last bar in which the church stood whole.
    pub home_bar: u32,
    burst_at: f64,
    shock_from: f64,
    pub epicentre: [f32; 3],
    formation: Formation,
    turn: f32,
    drift: f32,
    jolt: Env,
    /// Cracks flashing open on hits.
    flare: Env,
    build_float: f32,
    crack: f32,
    pub bursts: u32,
    low_bars: u32,
    /// Set for one frame when the stones land.
    pub landed: bool,
    /// Beats after an explosion at which the stone skeleton lets go too.
    bones_wait: f32,
    /// Stones have weight ([`Break::heavy`]).
    pub heavy: bool,
    /// See [`Break::blast`].
    blast: Tween,
}

impl Default for Breakup {
    fn default() -> Self {
        Breakup {
            zones: [[Tween::at(0.0); 5]; NUM_ZONES],
            phase: Phase::Closed,
            variant: EXPLODE,
            amount: 0.0,
            since_bar: 0,
            planned: OPEN_BARS.0,
            home_bar: 0,
            burst_at: f64::NEG_INFINITY,
            shock_from: f64::NEG_INFINITY,
            epicentre: [0.0, 6.0, -30.0],
            formation: Formation::Rings,
            turn: 0.0,
            drift: 0.0,
            jolt: Env::default(),
            flare: Env::default(),
            build_float: 0.0,
            crack: 0.0,
            bursts: 0,
            low_bars: 0,
            landed: false,
            bones_wait: BONES_WAIT_BEATS,
            heavy: false,
            blast: Tween::at(0.0),
        }
    }
}

impl Breakup {
    pub fn is_open(&self) -> bool {
        self.phase != Phase::Closed
    }

    /// Broken open by a blast (not merely opened gently).
    pub fn is_blasted(&self) -> bool {
        !matches!(
            self.phase,
            Phase::Closed
                | Phase::Gentle
                | Phase::Lift { .. }
                | Phase::Returning { gentle: true, .. }
        )
    }

    /// Lift and part the stone over `secs`, without a shock.
    pub fn hover(&mut self, at: f64, secs: f64, amount: f32, eye: [f32; 3]) {
        if self.phase != Phase::Closed {
            return;
        }
        self.aim(eye);
        self.blast = Tween::at(0.0);
        self.amount = amount.clamp(0.0, 1.0);
        let a = self.amount;
        for (i, z) in self.zones.iter_mut().enumerate() {
            z[OUT].go(GENTLE_OUT[i] * a, at, secs, Ease::Smooth);
            z[FLOAT].go(GENTLE_FLOAT[i] * a, at, secs, Ease::Smooth);
        }
        self.phase = Phase::Gentle;
    }

    /// The hovering stones take a calm shape, or let go of it.
    pub fn drift_shape(&mut self, ear: &Ear, n: u32) {
        if self.phase != Phase::Gentle {
            return;
        }
        let dur = ear.beats_s(2.0 * BAR);
        let gathered = self.zones[0][GATHER].to > 0.0;
        if !gathered && self.loose_gather(ear.t) == 0.0 {
            const SHAPES: [Formation; 3] = [Formation::Rings, Formation::Helix, Formation::Sphere];
            self.formation = SHAPES[(hash(n, 83) * 3.0) as usize % 3];
        }
        let to = if gathered { 0.0 } else { 0.6 * self.amount };
        for zone in [Zone::NaveVault, Zone::NaveWallL, Zone::NaveWallR] {
            self.zones[zone as usize][GATHER].go(to, ear.t, dur, Ease::Smooth);
        }
    }

    /// Close a gentle opening, landing at `land`.
    pub fn drift_home(&mut self, now: f64, land: f64) {
        if self.phase == Phase::Gentle {
            self.call_home(now, land, false, Ease::Smooth);
            self.phase = Phase::Returning {
                land,
                again: false,
                gentle: true,
            };
        }
    }

    /// A hit: the stones jolt and the vault lifts for a few bars. `slight` = only loosen it.
    pub fn lift(&mut self, at: f64, ear: &Ear, strength: f32, amount: f32, slight: bool) {
        let amount = amount.clamp(0.0, 1.0);
        self.jolt.hit(at, strength, 0.012, ear.beats_s(1.0) as f32);
        if !matches!(self.phase, Phase::Closed | Phase::Lift { .. }) || amount <= 0.0 {
            return;
        }
        self.blast = Tween::at(0.0);
        let secs = ear.beats_s(if self.heavy { 4.0 } else { 1.0 });
        let ease = if self.heavy { Ease::Smooth } else { Ease::Out };
        let vault = &mut self.zones[Zone::NaveVault as usize];
        let (out, float) = if slight { (0.0, 0.15) } else { (0.2, 0.4) };
        vault[OUT].go(out * amount, at, secs, ease);
        vault[FLOAT].go(float * amount, at, secs, ease);
        let bars = if slight { 1.0 } else { 3.0 };
        self.phase = Phase::Lift {
            until: at + ear.beats_s(BAR * bars),
        };
    }

    /// Where a burst starts: ahead of the eye, inside the church.
    fn aim(&mut self, eye: [f32; 3]) {
        let finite = |x: f32, or: f32| if x.is_finite() { x } else { or };
        let x = finite(eye[0], 0.0).clamp(-TRANSEPT_END, TRANSEPT_END) * 0.3;
        let z = (finite(eye[2], -10.0) - 16.0).clamp(APSE_Z, -14.0);
        self.epicentre = [x, 6.0, z];
    }

    /// Hits make the joints flash open: `scale` is `destruction`.
    pub fn flare(&mut self, at: f64, strength: f32, period: f32, scale: f32) {
        let s = 0.6 * strength * scale.clamp(0.0, 1.0);
        self.flare.hit(at, s, 0.012, 0.5 * period);
    }

    /// Open and staying so (not yet on the way home), and since when.
    pub fn open_since(&self) -> Option<f64> {
        (self.phase == Phase::Open && self.variant != NEON).then_some(self.burst_at)
    }

    /// Opened gently.
    pub fn is_gentle(&self) -> bool {
        self.phase == Phase::Gentle
    }

    /// The neon-skeleton burst is showing.
    pub fn neon(&self) -> bool {
        self.phase == Phase::Open && self.variant == NEON
    }

    /// Blown apart a moment ago and still flying: another drop has nothing to add. (A slow way of breaking
    /// doesn't count.)
    pub fn just_exploded(&self, t: f64) -> bool {
        self.is_out() && self.variant == EXPLODE && t - self.burst_at <= REBURST_GAP_S
    }

    /// The stones are out, and not on their way home.
    pub fn is_out(&self) -> bool {
        self.phase == Phase::Open
    }

    fn whole(&self, t: f64) -> bool {
        self.zones
            .iter()
            .all(|z| z.iter().all(|tw| tw.value(t) == 0.0))
    }

    /// Choose a way of bursting, never the same twice running.
    fn next_variant(&self, neon: f32) -> u32 {
        let mut w = [1.3, 1.0, 0.9, 0.45 * neon];
        if self.heavy && self.bursts > 0 {
            // A drop blows it apart; later in the bar count it rather comes down under its own weight.
            w[EXPLODE as usize] = if self.phase == Phase::Open { 0.5 } else { 4.5 };
            if self.variant != EXPLODE {
                w[self.variant as usize] = 0.0;
            }
        } else if self.bursts > 0 {
            w[self.variant as usize] = 0.0;
        } else {
            return EXPLODE;
        }
        pick(&w, hash(self.bursts, 23)) as u32
    }

    /// The drop: burst at `at` with `amount` (strength × destruction, > 0).
    pub fn burst(&mut self, at: f64, ear: &Ear, eye: [f32; 3], amount: f32, neon: f32, bar: u32) {
        let variant = self.next_variant(neon);
        self.burst_as(variant, at, ear, eye, amount, bar);
    }

    /// [`Breakup::burst`] in a chosen way.
    pub fn burst_as(
        &mut self,
        variant: u32,
        at: f64,
        ear: &Ear,
        eye: [f32; 3],
        amount: f32,
        bar: u32,
    ) {
        let fresh = !self.is_blasted();
        self.variant = variant;
        self.bursts = self.bursts.wrapping_add(1);
        self.amount = amount;
        self.burst_at = at;
        if fresh {
            self.since_bar = bar;
            self.planned = if hash(self.bursts, 29) < 0.5 {
                OPEN_BARS.0
            } else {
                OPEN_BARS.1
            };
        }
        self.phase = Phase::Open;
        self.low_bars = 0;
        self.jolt.hit(at, 1.0, 0.0, ear.beats_s(1.0) as f32);
        // A shock front only from a whole church: stones already loose must not snap home.
        let loose = self
            .zones
            .iter()
            .any(|z| z.iter().any(|tw| tw.value(at) > 0.05));
        if !loose {
            self.shock_from = at;
            self.aim(eye);
        }
        self.bones_wait = if self.bursts > 1 && variant == EXPLODE {
            0.0
        } else {
            BONES_WAIT_BEATS
        };
        self.settle_to(at, ear, self.variant);
    }

    /// Set every zone moving to the shape of `variant`.
    fn settle_to(&mut self, at: f64, ear: &Ear, variant: u32) {
        let beat = f64::from(ear.period);
        let a = self.amount.clamp(0.0, 1.0);
        if self.heavy {
            self.blast = Tween::at(f32::from(u8::from(variant == EXPLODE)));
        }
        for i in 0..NUM_ZONES {
            let (out, fall, float, delay) = match variant {
                EXPLODE => (EXPLODE_OUT[i], 0.0, EXPLODE_FLOAT[i], 0.0),
                WALLS_FALL => (WALLS_OUT[i], WALLS_FALLS[i], WALLS_FLOAT[i], 0.0),
                VAULT_FIRST => (VAULT_OUT[i], 0.0, EXPLODE_FLOAT[i], VAULT_DELAY[i]),
                _ => (0.0, 0.0, 0.3 * EXPLODE_FLOAT[i], 0.0),
            };
            let start = at + f64::from(delay) * beat;
            let dur = match variant {
                VAULT_FIRST => 2.0 * beat,
                _ => 5.0 * beat,
            }
            .max(0.8);
            let ease = if variant == WALLS_FALL {
                Ease::Smooth
            } else {
                Ease::Out
            };
            let z = &mut self.zones[i];
            if self.heavy {
                let wait = f64::from(self.bones_wait) * beat;
                let bones = if variant == EXPLODE {
                    EXPLODE_BONES[i] * a
                } else {
                    0.0
                };
                // Out of the way early, a long glide after; or slowly down, faster and faster.
                let (long, ease) = match variant {
                    EXPLODE => ((24.0 * beat).clamp(7.0, 9.0), Ease::Blast),
                    VAULT_FIRST => ((14.0 * beat).max(5.0), Ease::Smooth),
                    _ => ((20.0 * beat).max(7.0), Ease::Smooth),
                };
                z[OUT].go(out * a, start, long, ease);
                z[FALL].go(fall * a, start, (24.0 * beat).max(9.0), Ease::Smooth);
                z[FLOAT].go(float * a, start, dur.max(2.0), Ease::Smooth);
                if variant == EXPLODE {
                    // Out of any shape at once.
                    z[GATHER].go(0.0, start, 0.5, Ease::Out);
                } else {
                    z[GATHER].go(0.0, start, dur, Ease::Smooth);
                }
                z[BONES].go(bones, start + wait, 12.0 * beat, Ease::Smooth);
                continue;
            }
            z[OUT].go(out * a, start, dur, Ease::Out);
            z[FALL].go(fall * a, start, dur * 1.5, ease);
            z[FLOAT].go(float * a, start, dur.min(1.2), Ease::Out);
            z[GATHER].go(0.0, start, dur, Ease::Smooth);
            // The panels burst first, and for a while the skeleton stands alone against the world.
            let wait = f64::from(self.bones_wait) * beat;
            let bones = if variant == EXPLODE {
                EXPLODE_BONES[i] * a
            } else {
                0.0
            };
            z[BONES].go(bones, start + wait, 4.0 * beat, Ease::Smooth);
        }
    }

    /// Everything flies home, landing at `land`.
    fn call_home(&mut self, now: f64, land: f64, again: bool, ease: Ease) {
        for z in &mut self.zones {
            for tw in z {
                tw.go(0.0, now, land - now, ease);
            }
        }
        self.phase = Phase::Returning {
            land,
            again,
            gentle: false,
        };
    }

    /// Start home on the next downbeat that leaves time to fly.
    pub fn end(&mut self, ear: &Ear, again: bool) {
        match self.phase {
            Phase::Open => {
                // Weight takes its time, except when the music has stopped.
                let slow = self.heavy && !ear.silent;
                let land = ear.t + ear.to_downbeat(if slow { 7.0 } else { 3.0 });
                self.call_home(ear.t, land, again, Ease::In);
            }
            Phase::Returning {
                land,
                again: true,
                gentle,
            } if !again => {
                self.phase = Phase::Returning {
                    land,
                    again: false,
                    gentle,
                };
            }
            Phase::Held { .. } if !again => self.phase = Phase::Closed,
            _ => {}
        }
    }

    /// Home over `bars` bars, landing on a downbeat (a drop's score calls this).
    pub fn fly_home(&mut self, ear: &Ear, bars: u32) {
        if self.phase == Phase::Open {
            let land = ear.t + ear.to_downbeat(3.0) + ear.beats_s(BAR * f64::from(bars - 1));
            self.call_home(ear.t, land, false, Ease::In);
        }
    }

    /// A second shock through stones that are already loose.
    pub fn surge(&mut self, at: f64, ear: &Ear) {
        if self.phase == Phase::Open {
            self.variant = EXPLODE;
            self.bursts = self.bursts.wrapping_add(1);
            self.jolt.hit(at, 1.0, 0.012, ear.beats_s(1.0) as f32);
            self.bones_wait = 0.0;
            self.settle_to(at, ear, EXPLODE);
        }
    }

    /// Let the loose stones form a shape.
    pub fn form(&mut self, ear: &Ear) {
        if self.phase == Phase::Open && self.loose_gather(ear.t) == 0.0 {
            self.gather(ear, hash(self.bursts, 53));
        }
    }

    /// The user wants it whole now.
    pub fn force_whole(&mut self, t: f64) {
        if self.is_open() {
            let soon = match self.phase {
                Phase::Returning { land, .. } => land <= t + OVERRIDE_HOME_S,
                _ => false,
            };
            if !soon {
                self.call_home(t, t + OVERRIDE_HOME_S, false, Ease::Smooth);
            } else if let Phase::Returning { land, gentle, .. } = self.phase {
                self.phase = Phase::Returning {
                    land,
                    again: false,
                    gentle,
                };
            }
        }
    }

    /// Each downbeat while open: change what the loose stones do, and call them home in time.
    pub fn downbeat(&mut self, ear: &Ear, bar: u32, calm: bool, neon: f32, held_open: bool) {
        if self.phase != Phase::Open {
            return;
        }
        self.low_bars = if calm { self.low_bars + 1 } else { 0 };
        if held_open {
            self.since_bar = bar;
            self.home_bar = bar;
            self.low_bars = 0;
        }
        let open = bar.saturating_sub(self.since_bar);
        let away = bar.saturating_sub(self.home_bar);
        if open + 2 >= self.planned && !held_open || self.low_bars >= 2 {
            self.end(ear, false);
        } else if away >= HOME_BARS && !held_open {
            self.end(ear, true);
        } else if open > 0 && open % OPEN_STEP_BARS == 0 {
            let step = open / OPEN_STEP_BARS;
            let r = hash(self.bursts.wrapping_mul(31).wrapping_add(step), 37);
            if self.variant == NEON {
                // The skeleton gives way to real stone in the air.
                self.variant = EXPLODE;
                self.bones_wait = 0.0;
                self.settle_to(ear.t, ear, EXPLODE);
            } else if away >= 8 && r < 0.3 && !held_open && open + 4 < self.planned {
                self.end(ear, true);
            } else if r < 0.65 && self.loose_gather(ear.t) == 0.0 {
                self.gather(ear, r);
            } else {
                self.variant = self.next_variant(neon).min(VAULT_FIRST);
                self.bursts = self.bursts.wrapping_add(1);
                self.settle_to(ear.t, ear, self.variant);
            }
        }
    }

    fn loose_gather(&self, t: f64) -> f32 {
        self.zones
            .iter()
            .map(|z| z[GATHER].value(t))
            .fold(0.0, f32::max)
    }

    /// The loose stones form a shape around the nave.
    fn gather(&mut self, ear: &Ear, r: f32) {
        const SHAPES: [Formation; 4] = [
            Formation::Rings,
            Formation::Helix,
            Formation::Tunnel,
            Formation::Sphere,
        ];
        self.formation = SHAPES[(r * 97.0) as usize % 4];
        let dur = ear.beats_s(4.0);
        for (i, z) in self.zones.iter_mut().enumerate() {
            let stays = [Zone::Floor, Zone::Piers, Zone::Altar].contains(&Zone::ALL[i]);
            if !stays {
                z[OUT].go(z[OUT].to * 0.3, ear.t, dur, Ease::Smooth);
                z[FALL].go(0.0, ear.t, dur, Ease::Smooth);
                z[GATHER].go(1.0, ear.t, dur, Ease::Smooth);
            }
        }
    }

    pub fn kick(&mut self, at: f64, strength: f32, period: f32) {
        if self.is_open() {
            // Barely a nudge when it was opened gently.
            let strength = if self.is_blasted() {
                strength
            } else {
                0.25 * strength
            };
            self.jolt.hit(at, strength, 0.012, 0.35 * period);
        }
    }

    pub fn rebase(&mut self, then: f64, now: f64) {
        for z in &mut self.zones {
            z.iter_mut().for_each(|tw| tw.rebase(then, now));
        }
        self.jolt = Env::default();
        self.flare = Env::default();
        self.burst_at = f64::NEG_INFINITY;
        self.shock_from = f64::NEG_INFINITY;
        if self.is_open() {
            self.call_home(now, now + 1.5, false, Ease::Smooth);
        }
    }

    /// Advance. `tension` and `building` drive cracks and loosened stones; `scale` is `destruction`.
    pub fn update(&mut self, ear: &Ear, bar: u32, building: f32, scale: f32, eye: [f32; 3]) {
        let t = ear.t;
        self.landed = false;
        match self.phase {
            Phase::Returning {
                land,
                again,
                gentle,
            } if t >= land => {
                // A gentle closing lands softly.
                self.landed = !gentle;
                self.home_bar = bar;
                self.phase = if again {
                    Phase::Held {
                        until: land + ear.beats_s(4.0),
                    }
                } else {
                    Phase::Closed
                };
            }
            Phase::Lift { until } if t >= until => {
                let land = t + ear.beats_s(BAR);
                self.call_home(t, land, false, Ease::Smooth);
                self.phase = Phase::Returning {
                    land,
                    again: false,
                    gentle: true,
                };
            }
            Phase::Held { until } if t >= until => {
                self.burst(until.max(t - 0.02), ear, eye, self.amount, 1.0, bar);
            }
            _ => {}
        }
        if self.whole(t) && self.build_float == 0.0 {
            self.home_bar = bar;
        }

        // Stones work loose in a build-up and drop back in the dark just before the drop.
        let s = scale.clamp(0.0, 1.0);
        let float = if self.phase == Phase::Closed {
            0.2 * building * s
        } else {
            0.0
        };
        let tau = if float < self.build_float { 0.08 } else { 0.6 };
        approach(&mut self.build_float, float, tau, ear.dt);
        let crack = match self.phase {
            Phase::Open => 0.08,
            _ => 0.9 * building,
        };
        approach(&mut self.crack, crack * s, 0.4, ear.dt);

        let rate = 0.3 + 1.6 * ear.energy;
        self.drift += ear.dt * rate;
        self.turn += ear.dt * 0.03 / ear.period * (0.5 + ear.energy);
        // Start over now and then to stay precise, but only while nothing hovers (it is a jump), and
        // rather in a pause than during the music: the light in the cracks follows this clock too.
        if self.whole(t) && self.build_float < 1e-3 {
            if self.drift > if ear.silent { 1000.0 } else { 16384.0 } {
                self.drift = 0.0;
            }
            if self.turn > 1000.0 {
                self.turn = 0.0;
            }
        }
    }

    pub fn state(&self, t: f64) -> Break {
        let zones = std::array::from_fn(|i| {
            let v = |k: usize| self.zones[i][k].value(t).clamp(0.0, 1.0);
            let floor = i == Zone::Floor as usize;
            let loose = matches!(
                Zone::ALL[i],
                Zone::NaveVault | Zone::NaveWallL | Zone::NaveWallR | Zone::Furniture | Zone::West
            );
            let extra = if loose { self.build_float } else { 0.0 };
            ZoneBreak {
                out: if floor { v(OUT).min(0.15) } else { v(OUT) },
                fall: if floor { 0.0 } else { v(FALL) },
                float: (v(FLOAT) + extra).min(1.0),
                gather: if floor { 0.0 } else { v(GATHER) },
                bones: v(BONES),
            }
        });
        let since = (t - self.shock_from) as f32;
        let shock = if (0.0..1.8).contains(&since) {
            3.0 + SHOCK_MPS * since
        } else {
            SHOCK_ALL
        };
        Break {
            zones,
            epicentre: self.epicentre,
            shock,
            drift: self.drift,
            jolt: self.jolt.value(t).clamp(0.0, 1.0),
            crack: (self.crack + self.flare.value(t)).clamp(0.0, 1.0),
            formation: self.formation,
            turn: self.turn,
            heavy: self.heavy,
            blast: self.blast.value(t),
        }
    }
}
