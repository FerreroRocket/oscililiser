//! Fronts of light in the stone's veins: closed-form from the moment each was launched.

use super::tune::PULSE_FADE_S;
use crate::plan::FLOW_CROWN;
use osc_core::cathedral::{NUM_PULSES, NUM_ZONES, Pulse, Rgb, Zone};

/// Bit mask of every zone.
pub const ALL_ZONES: u32 = (1 << NUM_ZONES) - 1;

/// Bit mask of some zones.
pub fn zones(list: &[Zone]) -> u32 {
    list.iter().fold(0, |m, &z| m | 1 << (z as u32))
}

/// A pulse to launch.
#[derive(Debug, Clone, Copy)]
pub struct Launch {
    pub born: f64,
    /// Seconds until the front arrives (the crown going up, the floor coming down).
    pub arrive: f32,
    pub down: bool,
    pub width: f32,
    pub level: f32,
    pub color: Rgb,
    pub lag: f32,
    pub origin_z: f32,
    pub zones: u32,
}

impl Launch {
    pub fn up(born: f64, arrive: f32, level: f32, color: Rgb) -> Launch {
        Launch {
            born,
            arrive,
            down: false,
            width: 6.0,
            level,
            color,
            lag: 0.0,
            origin_z: 0.0,
            zones: ALL_ZONES,
        }
    }

    fn head(&self, age: f32) -> f32 {
        if self.down {
            // From just above the keystones to the floor.
            let top = FLOW_CROWN + 2.0;
            top - top / self.arrive.max(0.05) * age
        } else {
            FLOW_CROWN / self.arrive.max(0.05) * age
        }
    }

    fn brightness(&self, age: f32, soft: bool) -> f32 {
        let attack = if soft { 0.13 } else { 0.012 };
        // Lagging parts of the building see the front later.
        let late = self.lag * 60.0 * self.arrive / FLOW_CROWN;
        let after = (age - self.arrive - late).max(0.0);
        let v = self.level * (age / attack).min(1.0) * (-after / PULSE_FADE_S).exp();
        if age > 0.05 && v < 0.01 { 0.0 } else { v }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Veins {
    slots: [Option<Launch>; NUM_PULSES],
}

impl Veins {
    pub fn clear(&mut self) {
        self.slots = Default::default();
    }

    /// Into a free slot, else in place of the oldest.
    pub fn launch(&mut self, p: Launch) {
        if p.level <= 0.01 {
            return;
        }
        let spent = |q: &Launch| p.born > q.born && q.brightness((p.born - q.born) as f32, false) == 0.0;
        let free = self
            .slots
            .iter()
            .position(|s| s.as_ref().is_none_or(spent));
        let i = free.unwrap_or_else(|| {
            let born = |i: usize| self.slots[i].map_or(f64::MIN, |q| q.born);
            (1..NUM_PULSES).fold(0, |a, b| if born(b) < born(a) { b } else { a })
        });
        self.slots[i] = Some(p);
    }

    pub fn state(&mut self, t: f64, soft: bool, gain: f32) -> [Pulse; NUM_PULSES] {
        std::array::from_fn(|i| {
            let Some(p) = self.slots[i] else {
                return Pulse::default();
            };
            let age = (t - p.born) as f32;
            if age < 0.0 {
                return Pulse::default();
            }
            let level = p.brightness(age, soft);
            if level == 0.0 && age > 0.05 {
                self.slots[i] = None;
                return Pulse::default();
            }
            Pulse {
                head: p.head(age),
                width: p.width,
                level: (level * gain).clamp(0.0, 2.0),
                color: p.color,
                down: p.down,
                lag: p.lag,
                origin_z: p.origin_z,
                zones: p.zones,
            }
        })
    }
}
