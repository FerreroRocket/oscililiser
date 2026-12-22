//! The two key lights (cuts, and slow fades between moonlit windows) and the alcoves played as an instrument.

use super::anim::{Ease, Env, Tween, hash};
use super::tune::*;
use crate::plan::{AlcoveKind, NAVE_BAYS};
use osc_core::cathedral::{KeyLight, NUM_ALCOVES, NUM_KEYS, Rgb};

/// A curated place for a key light: position, aim, cone (rad), intensity.
pub type Place = ([f32; 3], [f32; 3], f32, f32);

/// Each throws a completely different set of shadows.
pub const PLACES: [Place; 10] = [
    // Raking low from the west.
    ([-4.0, 2.5, -1.0], [4.0, 8.0, -38.0], 0.7, 1.5),
    // Up from the floor behind the left piers.
    ([-10.0, 0.4, -18.0], [-5.0, 15.0, -30.0], 0.95, 1.1),
    // Down from the crossing.
    ([0.0, 26.0, -48.5], [0.0, 0.0, -28.0], 0.8, 1.8),
    // Through the clerestory.
    ([5.8, 21.0, -9.0], [-6.0, 5.0, -30.0], 0.8, 1.6),
    // From the left aisle.
    ([-12.0, 4.0, -5.0], [1.0, 9.0, -30.0], 0.75, 1.5),
    // From behind the altar.
    ([0.0, 9.0, -74.0], [0.0, 7.0, -42.0], 0.8, 1.7),
    // Low from the choir, right.
    ([5.0, 1.0, -61.0], [-5.0, 13.0, -30.0], 0.85, 1.6),
    // High from the west gallery.
    ([1.0, 18.0, -2.0], [0.0, 6.0, -52.0], 0.55, 2.0),
    // Across from the right transept.
    ([18.0, 8.0, -49.0], [-5.0, 7.0, -40.0], 0.7, 1.6),
    // Grazing up a right-hand pier line.
    ([4.6, 0.6, -10.0], [6.6, 14.0, -30.0], 0.9, 1.2),
];

/// Quiet music: moonlight from outside, through the windows. A light among the pillars would show as a
/// drifting lamp, so these stand still and take turns.
pub const CALM: [Place; 5] = [
    // Through the clerestory on the right ...
    ([26.0, 38.0, -20.0], [-5.0, 8.0, -28.0], 0.7, 13.0),
    // ... and on the left.
    ([-26.0, 38.0, -34.0], [5.0, 8.0, -26.0], 0.7, 13.0),
    // Through the apse, over the altar.
    ([5.0, 30.0, -96.0], [0.0, 5.0, -46.0], 0.5, 14.5),
    // Through the rose window in the west.
    ([0.0, 27.0, 26.0], [0.0, 8.0, -30.0], 0.5, 11.5),
    // Through the left clerestory, towards the altar.
    ([-24.0, 40.0, -8.0], [4.0, 9.0, -44.0], 0.7, 13.0),
];

#[derive(Debug, Clone, Copy)]
struct Slot {
    place: Place,
    gain: Tween,
}

impl Slot {
    fn at(p: Place, gain: f32) -> Slot {
        Slot {
            place: p,
            gain: Tween::at(gain),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Keys {
    slots: [Slot; NUM_KEYS],
    active: usize,
    place: usize,
    n: u32,
    dusk: u32,
    /// Latest start of a move: a hit reported late must not rewind the lights.
    moved: f64,
}

impl Default for Keys {
    fn default() -> Self {
        Keys {
            slots: [Slot::at(CALM[0], 1.0), Slot::at(PLACES[2], 0.0)],
            active: 0,
            place: 0,
            n: 0,
            dusk: 0,
            moved: f64::NEG_INFINITY,
        }
    }
}

impl Keys {
    fn next_place(&mut self) -> usize {
        self.n = self.n.wrapping_add(1);
        // Any place but the current one and its neighbour in the list.
        let step = 2 + (hash(self.n, 11) * (PLACES.len() - 3) as f32) as usize;
        self.place = (self.place + step) % PLACES.len();
        self.place
    }

    /// Cross-fade to a new place over `dur` seconds (at least 80 ms, longer from moonlight).
    pub fn cut(&mut self, at: f64, dur: f64) {
        let p = PLACES[self.next_place()];
        self.fade(at, dur, p);
    }

    /// Slowly to the next moonlight.
    pub fn calm(&mut self, at: f64, dur: f64) {
        self.dusk = self.dusk.wrapping_add(1);
        self.fade(at, dur, CALM[self.dusk as usize % CALM.len()]);
    }

    fn fade(&mut self, at: f64, dur: f64, p: Place) {
        let t = at.max(self.moved);
        let other = 1 - self.active;
        if self.slots[other].gain.value(t) > 0.01 {
            return;
        }
        self.moved = t;
        // Moonlight fills the church: it never snaps on or off.
        let moon = |p: &Place| CALM.contains(p);
        let least = if moon(&p) || moon(&self.slots[self.active].place) {
            KEY_MOON_S
        } else {
            0.08
        };
        let dur = dur.max(least);
        self.slots[other] = Slot::at(p, 0.0);
        self.slots[other].gain.go(1.0, t, dur, Ease::Smooth);
        self.slots[self.active].gain.go(0.0, t, dur, Ease::Smooth);
        self.active = other;
    }

    pub fn rebase(&mut self, then: f64, now: f64) {
        self.moved = now;
        for s in &mut self.slots {
            s.gain.rebase(then, now);
        }
    }

    /// `level` scales the light, `close` 0..1 narrows the beams (build-ups).
    pub fn state(&self, t: f64, color: Rgb, level: f32, close: f32) -> [KeyLight; NUM_KEYS] {
        std::array::from_fn(|i| {
            let s = &self.slots[i];
            let (pos, target, cone, power) = s.place;
            let k = s.gain.value(t) * power * level;
            KeyLight {
                pos,
                target,
                color: color.map(|c| c * k),
                cone: (cone * (1.0 - 0.4 * close)).clamp(0.2, 1.2),
            }
        })
    }
}

/// Ways of playing the alcoves; a new one each phrase.
pub const PATTERNS: u32 = 4;

/// The alcoves as an instrument.
#[derive(Debug, Clone)]
pub struct Organ {
    envs: [Env; NUM_ALCOVES],
    pub pattern: u32,
    kicks: u32,
    snares: u32,
    hats: u32,
    notes: u32,
}

impl Default for Organ {
    fn default() -> Self {
        Organ {
            envs: [Env::default(); NUM_ALCOVES],
            pattern: 0,
            kicks: 0,
            snares: 0,
            hats: 0,
            notes: 0,
        }
    }
}

/// Timing of one hit.
#[derive(Debug, Clone, Copy)]
pub struct Stroke {
    pub at: f64,
    pub strength: f32,
    pub attack: f32,
    pub period: f32,
}

const BAYS: usize = NAVE_BAYS;
const ALTAR: usize = NUM_ALCOVES - 1;

fn nave(side: usize, bay: usize) -> usize {
    side * BAYS + bay
}
fn triforium(side: usize, bay: usize) -> usize {
    23 + side * BAYS + bay
}

impl Organ {
    pub fn clear(&mut self) {
        self.envs = [Env::default(); NUM_ALCOVES];
    }

    fn play(
        &mut self,
        s: Stroke,
        tau_beats: f32,
        gain: f32,
        list: impl IntoIterator<Item = usize>,
    ) {
        for i in list {
            self.envs[i].hit(s.at, s.strength * gain, s.attack, tau_beats * s.period);
        }
    }

    pub fn kick(&mut self, s: Stroke) {
        let n = self.kicks as usize;
        self.kicks = self.kicks.wrapping_add(1);
        let list: Vec<usize> = match self.pattern % PATTERNS {
            // A chase from the west door to the altar.
            0 => {
                let k = n % (BAYS + 2);
                if k < BAYS {
                    vec![nave(0, k), nave(1, k)]
                } else {
                    let c = k - BAYS;
                    vec![12 + c, 14 + c]
                }
            }
            // Call (left) ...
            1 => (0..BAYS).map(|k| nave(0, k)).chain([12, 13, 21]).collect(),
            // Even bays.
            2 => (0..BAYS)
                .step_by(2)
                .flat_map(|k| [nave(0, k), nave(1, k)])
                .chain([16, 18, 20])
                .collect(),
            // From both ends towards the crossing.
            _ => match n % 4 {
                0 => vec![nave(0, 0), nave(1, 0), 16, 20],
                1 => vec![nave(0, 2), nave(1, 2), 17, 19],
                2 => vec![nave(0, 4), nave(1, 4), 13, 15],
                _ => vec![nave(0, 5), nave(1, 5), 21, 22],
            },
        };
        self.play(s, KICK_TAU_BEATS, 1.2, list);
    }

    pub fn snare(&mut self, s: Stroke) {
        let n = self.snares as usize;
        self.snares = self.snares.wrapping_add(1);
        let list: Vec<usize> = match self.pattern % PATTERNS {
            0 => (16..23).collect(),
            // ... and response (right).
            1 => (0..BAYS).map(|k| nave(1, k)).chain([14, 15, 22]).collect(),
            2 => (1..BAYS)
                .step_by(2)
                .flat_map(|k| [nave(0, k), nave(1, k)])
                .chain([17, 19, 21, 22])
                .collect(),
            _ => {
                let side = n % 2;
                (16..21)
                    .chain([21 + side, triforium(side, 0), triforium(side, BAYS - 1)])
                    .collect()
            }
        };
        self.play(s, SNARE_TAU_BEATS, 1.15, list);
    }

    /// Runs along the triforium.
    pub fn hat(&mut self, s: Stroke) {
        let n = self.hats as usize;
        self.hats = self.hats.wrapping_add(1);
        let k = n % BAYS;
        let list = match self.pattern % PATTERNS {
            0 => vec![triforium(0, k), triforium(1, k)],
            1 => vec![triforium(n / BAYS % 2, k)],
            2 => vec![triforium(n % 2, k), triforium(1 - n % 2, BAYS - 1 - k)],
            _ => {
                let k = n % 3;
                [0, 1]
                    .iter()
                    .flat_map(|&side| [triforium(side, k), triforium(side, BAYS - 1 - k)])
                    .collect()
            }
        };
        self.play(s, HAT_TAU_BEATS, 0.95, list);
    }

    /// A note of the melody: one niche of the apse or a transept.
    pub fn note(&mut self, s: Stroke) {
        let i = 16 + (hash(self.notes, 5) * 7.0) as usize;
        self.notes = self.notes.wrapping_add(1);
        self.play(s, SNARE_TAU_BEATS, 0.8, [i.min(22)]);
    }

    pub fn downbeat(&mut self, s: Stroke) {
        self.play(s, 1.2, 1.0, [ALTAR]);
    }

    /// Everything at once (drops, stones landing).
    pub fn all(&mut self, s: Stroke) {
        self.play(s, 1.6, 1.4, 0..NUM_ALCOVES);
    }

    pub fn hit_level(&self, i: usize, t: f64) -> f32 {
        self.envs[i].value(t)
    }
}

/// Which theme colour alcove `i` takes.
pub fn role(i: usize, kind: AlcoveKind, pattern: u32, rainbow: bool) -> usize {
    if rainbow && !matches!(kind, AlcoveKind::Altar) {
        return (i % BAYS + i / BAYS) % 3;
    }
    match kind {
        AlcoveKind::Chapel => usize::from(pattern % PATTERNS == 1 && i >= BAYS),
        AlcoveKind::Triforium => 1,
        AlcoveKind::Choir | AlcoveKind::Apse => 2,
        AlcoveKind::Transept => 1,
        AlcoveKind::Altar => 3,
    }
}
