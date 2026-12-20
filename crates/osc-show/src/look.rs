//! Looks (what the operator has programmed right now), section templates and the anti-repetition memory.

use crate::util::{hash2, unit};
use osc_core::Section;
use osc_core::rig::LaserShape;

/// How the moving heads move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadMove {
    /// Pan sweeps mirrored about the centre.
    Mirror,
    /// Pans fan open and closed from the centre.
    FanOut,
    /// Smooth random wandering, each head on its own.
    Ballyhoo,
    /// Circles, phase-offset along the truss.
    Circle,
    /// A tilt wave travelling along the truss.
    TiltWave,
    /// Heads aim across to the opposite side, beams crossing in the middle.
    Crossfire,
}

/// How the dimmers of a group are patterned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DimPattern {
    /// Everything up.
    All,
    /// A left↔right chase on 8th notes.
    Chase8,
    /// A left↔right chase on 16th notes.
    Chase16,
    /// Odd/even swap every beat.
    Alternate,
    /// Mirrored chase from the outside in.
    OutsideIn,
    /// A smooth dimmer wave along the truss (one cycle per bar).
    Wave,
}

/// How the lasers move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LaserMove {
    /// The aim sweeps across.
    Sweep,
    /// The pattern rolls around its axis.
    Rotate,
    /// Mirrored sweeps.
    Mirror,
    /// Tilt scanning, phase-offset across the stage.
    Scan,
}

/// How the washes behave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WashMove {
    /// Slow breathing.
    Breathe,
    /// A chase on beats.
    Chase,
    /// Steady, drifting slowly.
    Drift,
}

/// One look: a combination of behaviours (the anti-repetition memory compares these).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// Head motion.
    pub head: HeadMove,
    /// Head dimmer pattern.
    pub dim: DimPattern,
    /// Floor-laser shape.
    pub shape: LaserShape,
    /// Truss-laser shape.
    pub truss_shape: LaserShape,
    /// Laser motion.
    pub laser: LaserMove,
    /// Wash behaviour.
    pub wash: WashMove,
    /// Group rotation: which fixtures lead chases and which subset is lit (0..4).
    pub rotate: u8,
    /// Swap the heads' SpotBeam / Spotlight colours.
    pub color_swap: bool,
    /// Sweeps whip the lasers (else the heads).
    pub whip_lasers: bool,
    /// Lit share: 1 = one in three, 2 = two in three, 3 = all.
    pub density: u8,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            head: HeadMove::Ballyhoo,
            dim: DimPattern::Wave,
            shape: LaserShape::Single,
            truss_shape: LaserShape::Fan,
            laser: LaserMove::Sweep,
            wash: WashMove::Breathe,
            rotate: 0,
            color_swap: false,
            whip_lasers: false,
            density: 1,
        }
    }
}

const HEADS: [HeadMove; 6] = [
    HeadMove::Mirror,
    HeadMove::FanOut,
    HeadMove::Ballyhoo,
    HeadMove::Circle,
    HeadMove::TiltWave,
    HeadMove::Crossfire,
];
const DIMS: [DimPattern; 6] = [
    DimPattern::All,
    DimPattern::Chase8,
    DimPattern::Chase16,
    DimPattern::Alternate,
    DimPattern::OutsideIn,
    DimPattern::Wave,
];
const SHAPES: [LaserShape; 5] = [
    LaserShape::Fan,
    LaserShape::Tunnel,
    LaserShape::Sheet,
    LaserShape::Wave,
    LaserShape::Single,
];
const LASERS: [LaserMove; 4] = [
    LaserMove::Sweep,
    LaserMove::Rotate,
    LaserMove::Mirror,
    LaserMove::Scan,
];
const WASHES: [WashMove; 3] = [WashMove::Breathe, WashMove::Chase, WashMove::Drift];

/// What a section allows.
struct Allowed {
    heads: &'static [HeadMove],
    dims: &'static [DimPattern],
    shapes: &'static [LaserShape],
    lasers: &'static [LaserMove],
    washes: &'static [WashMove],
    density: &'static [u8],
}

fn allowed(section: Section) -> Allowed {
    use DimPattern as D;
    use HeadMove as H;
    use LaserMove as L;
    use LaserShape as S;
    use WashMove as W;
    match section {
        Section::Intro => Allowed {
            heads: &[H::Ballyhoo, H::TiltWave, H::Mirror],
            dims: &[D::Wave, D::Alternate, D::OutsideIn],
            shapes: &[S::Single, S::Fan, S::Sheet],
            lasers: &[L::Sweep, L::Scan],
            washes: &[W::Breathe, W::Drift],
            density: &[1],
        },
        Section::Groove => Allowed {
            heads: &HEADS,
            dims: &[D::Chase8, D::Chase16, D::Alternate, D::Wave, D::OutsideIn],
            shapes: &SHAPES,
            lasers: &LASERS,
            washes: &WASHES,
            density: &[2, 3],
        },
        Section::BuildUp => Allowed {
            heads: &[H::TiltWave, H::Mirror, H::Circle, H::Crossfire],
            dims: &[D::Chase8, D::Chase16, D::OutsideIn],
            shapes: &[S::Fan, S::Tunnel, S::Single],
            lasers: &[L::Sweep, L::Scan, L::Rotate],
            washes: &[W::Chase, W::Breathe],
            density: &[2, 3],
        },
        Section::Drop => Allowed {
            heads: &[H::FanOut, H::Crossfire, H::Circle, H::Mirror, H::Ballyhoo],
            dims: &[D::All, D::Chase16, D::Alternate, D::Wave],
            shapes: &[S::Fan, S::Tunnel, S::Wave, S::Sheet],
            lasers: &LASERS,
            washes: &WASHES,
            density: &[3],
        },
        Section::Breakdown => Allowed {
            heads: &[H::Ballyhoo, H::TiltWave, H::Mirror],
            dims: &[D::Wave, D::OutsideIn],
            shapes: &[S::Sheet, S::Wave, S::Fan],
            lasers: &[L::Sweep, L::Scan],
            washes: &[W::Drift, W::Breathe],
            density: &[1, 2],
        },
        Section::Outro => Allowed {
            heads: &[H::Ballyhoo, H::Mirror, H::TiltWave],
            dims: &[D::Wave, D::Alternate],
            shapes: &[S::Single, S::Fan, S::Sheet],
            lasers: &[L::Sweep, L::Rotate],
            washes: &[W::Drift, W::Breathe],
            density: &[1, 2],
        },
    }
}

fn pick<T: Copy>(xs: &[T], h: u64) -> T {
    xs[(h % xs.len() as u64) as usize]
}

/// Per-section levels: (dimmer scale, motion speed scale, haze scale).
pub(crate) fn section_scales(section: Section) -> (f32, f32, f32) {
    match section {
        Section::Intro => (0.6, 0.6, 0.95),
        Section::Groove => (0.85, 1.0, 1.0),
        Section::Breakdown => (0.45, 0.35, 1.35),
        Section::BuildUp => (0.8, 1.0, 1.05),
        Section::Drop => (1.0, 1.2, 1.15),
        Section::Outro => (0.55, 0.6, 1.0),
    }
}

impl Look {
    /// Number of differing behaviour fields, weighted (the anti-repetition distance).
    pub fn distance(&self, o: &Look) -> f32 {
        let d = |b: bool, w: f32| if b { w } else { 0.0 };
        d(self.head != o.head, 2.0)
            + d(self.dim != o.dim, 1.5)
            + d(self.shape != o.shape, 1.5)
            + d(self.truss_shape != o.truss_shape, 1.0)
            + d(self.laser != o.laser, 1.0)
            + d(self.wash != o.wash, 0.5)
            + d(self.rotate != o.rotate, 0.5)
            + d(self.color_swap != o.color_swap, 0.5)
            + d(self.whip_lasers != o.whip_lasers, 0.25)
            + d(self.density != o.density, 0.5)
    }

    /// A compact code (for metrics): every field's index.
    pub fn code(&self) -> [u8; 10] {
        let ix = |v: usize| v as u8;
        [
            ix(HEADS.iter().position(|x| *x == self.head).unwrap_or(0)),
            ix(DIMS.iter().position(|x| *x == self.dim).unwrap_or(0)),
            ix(SHAPES.iter().position(|x| *x == self.shape).unwrap_or(0)),
            ix(SHAPES
                .iter()
                .position(|x| *x == self.truss_shape)
                .unwrap_or(0)),
            ix(LASERS.iter().position(|x| *x == self.laser).unwrap_or(0)),
            ix(WASHES.iter().position(|x| *x == self.wash).unwrap_or(0)),
            self.rotate,
            u8::from(self.color_swap),
            u8::from(self.whip_lasers),
            self.density,
        ]
    }

    /// One-hot style descriptor (for the lab's repetition score).
    pub fn descriptor(&self) -> Vec<f32> {
        let mut v = Vec::new();
        let c = self.code();
        for (field, n) in c.iter().zip([6usize, 6, 5, 5, 4, 3, 4, 2, 2, 4]) {
            for k in 0..n {
                v.push(if usize::from(*field) == k { 1.0 } else { 0.0 });
            }
        }
        v
    }

    /// A short name, e.g. `circle/chase16/tunnel`.
    pub fn name(&self) -> String {
        format!(
            "{:?}/{:?}/{:?}+{:?}/{:?}/{:?}/r{}{}{}d{}",
            self.head,
            self.dim,
            self.shape,
            self.truss_shape,
            self.laser,
            self.wash,
            self.rotate,
            if self.color_swap { "s" } else { "" },
            if self.whip_lasers { "w" } else { "" },
            self.density
        )
        .to_lowercase()
    }

    fn fresh(a: &Allowed, h: u64) -> Look {
        let g = |k: u64| hash2(h, k);
        Look {
            head: pick(a.heads, g(1)),
            dim: pick(a.dims, g(2)),
            shape: pick(a.shapes, g(3)),
            truss_shape: pick(a.shapes, g(4)),
            laser: pick(a.lasers, g(5)),
            wash: pick(a.washes, g(6)),
            rotate: (g(7) % 4) as u8,
            color_swap: g(8) & 1 == 1,
            whip_lasers: g(9) & 1 == 1,
            density: pick(a.density, g(10)),
        }
    }

    /// Replace anything the section doesn't allow.
    fn conform(mut self, a: &Allowed, h: u64) -> Look {
        let g = |k: u64| hash2(h, k ^ 0xC0);
        if !a.heads.contains(&self.head) {
            self.head = pick(a.heads, g(1));
        }
        if !a.dims.contains(&self.dim) {
            self.dim = pick(a.dims, g(2));
        }
        if !a.shapes.contains(&self.shape) {
            self.shape = pick(a.shapes, g(3));
        }
        if !a.shapes.contains(&self.truss_shape) {
            self.truss_shape = pick(a.shapes, g(4));
        }
        if !a.lasers.contains(&self.laser) {
            self.laser = pick(a.lasers, g(5));
        }
        if !a.washes.contains(&self.wash) {
            self.wash = pick(a.washes, g(6));
        }
        if !a.density.contains(&self.density) {
            self.density = pick(a.density, g(7));
        }
        self
    }

    /// Mutate `n` fields (an evolution of this look).
    fn mutate(mut self, a: &Allowed, n: usize, h: u64) -> Look {
        for k in 0..n as u64 {
            let g = hash2(h, 100 + k);
            let v = hash2(g, 7);
            match g % 9 {
                0 => self.head = pick(a.heads, v),
                1 => self.dim = pick(a.dims, v),
                2 => self.shape = pick(a.shapes, v),
                3 => self.truss_shape = pick(a.shapes, v),
                4 => self.laser = pick(a.lasers, v),
                5 => self.wash = pick(a.washes, v),
                6 => self.rotate = (self.rotate + 1 + (v % 3) as u8) % 4,
                7 => self.color_swap = !self.color_swap,
                _ => self.whip_lasers = !self.whip_lasers,
            }
        }
        // Every evolution rotates the fixture groups a step too.
        self.rotate = (self.rotate + 1) % 4;
        self
    }
}

/// The anti-repetition memory: the recently used looks.
#[derive(Debug, Clone, Default)]
pub struct Memory {
    recent: Vec<Look>,
}

impl Memory {
    /// Remember `look`, keeping at most `cap`.
    pub fn remember(&mut self, look: Look, cap: usize) {
        self.recent.push(look);
        let cap = cap.max(1);
        if self.recent.len() > cap {
            let extra = self.recent.len() - cap;
            self.recent.drain(..extra);
        }
    }

    /// The remembered looks, oldest first.
    pub fn recent(&self) -> &[Look] {
        &self.recent
    }

    /// Choose the next look.
    /// - `fresh`: a section change (a new look from the section's template), else an evolution of `cur`.
    /// - `novelty` 0..1: how much the track itself changes; more novelty → bigger mutations and a
    ///   stronger preference for looks far from everything remembered.
    ///
    /// Never returns `cur`.
    pub fn choose(
        &self,
        cur: &Look,
        section: Section,
        fresh: bool,
        novelty: f32,
        seed: u64,
    ) -> Look {
        let a = allowed(section);
        let nov = if novelty.is_finite() {
            novelty.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let n_mut = 1 + (nov * 3.0).round() as usize;
        let mut best: Option<(f32, Look)> = None;
        for k in 0..24u64 {
            let h = hash2(seed, k);
            let cand = if fresh {
                Look::fresh(&a, h)
            } else {
                cur.mutate(&a, n_mut, h)
            }
            .conform(&a, h);
            if cand == *cur {
                continue;
            }
            let mind = self
                .recent
                .iter()
                .map(|m| m.distance(&cand))
                .fold(f32::INFINITY, f32::min)
                .min(6.0);
            let score = mind * (0.5 + nov)
                - if fresh {
                    0.0
                } else {
                    cur.distance(&cand) * (1.0 - nov) * 0.3
                }
                + unit(hash2(h, 99)) * 0.4
                - if mind == 0.0 { 10.0 } else { 0.0 };
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, cand));
            }
        }
        best.map(|b| b.1).unwrap_or(Look {
            rotate: (cur.rotate + 1) % 4,
            ..*cur
        })
    }
}

/// How many bars the next look lasts: a multiple of 4 within `min..=max` (shorter for more novel tracks).
pub(crate) fn look_bars(min: u32, max: u32, novelty: f32, seed: u64) -> u32 {
    let (min, max) = (min.max(1), max.max(min.max(1)));
    let opts: Vec<u32> = (min..=max).filter(|b| b % 4 == 0).collect();
    if opts.is_empty() {
        return min;
    }
    let nov = if novelty.is_finite() {
        novelty.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // Low novelty prefers the longest; a random nudge of one option either way.
    let base = ((1.0 - nov) * (opts.len() - 1) as f32).round() as i64;
    let nudge = (hash2(seed, 0xBA25) % 3) as i64 - 1;
    opts[(base + nudge).clamp(0, opts.len() as i64 - 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_never_repeats_and_respects_sections() {
        let mut mem = Memory::default();
        let mut cur = Look::default();
        for i in 0..200u64 {
            let sec = Section::ALL[(i / 10) as usize % 6];
            let next = mem.choose(&cur, sec, i % 10 == 0, (i % 7) as f32 / 6.0, i);
            assert_ne!(next, cur);
            let a = allowed(sec);
            assert!(a.heads.contains(&next.head) && a.density.contains(&next.density));
            mem.remember(cur, 6);
            cur = next;
        }
    }

    #[test]
    fn look_bars_in_range() {
        for s in 0..50 {
            let b = look_bars(8, 16, (s % 5) as f32 / 4.0, s);
            assert!((8..=16).contains(&b) && b % 4 == 0);
        }
    }
}
