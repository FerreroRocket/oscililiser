//! Looks (what the operator has programmed right now), section templates and the anti-repetition memory.
//!
//! Phase 14F: a look is programmed the way a lighting operator builds a cue:
//! - **which group leads** (heads, floor lasers, truss lasers, all lasers) and which (if any) supports it;
//!   everything else stays dark;
//! - **which hits light what** ([`DimPattern`]): bumps on kicks / snares, chases over the 8th / 16th grid,
//!   or one sustained beam;
//! - **where the heads sit** (two named [`HeadPreset`]s and a [`Sym`]metry) and how they move between them
//!   on musical boundaries ([`HeadMove`]), every `every` beats;
//! - **what the laser beams do** ([`BeamMove`]): converge / separate, split, cross, scan ripple, beam chase,
//!   tunnel, liquid sky, bass wave, scissor, roll.

use crate::util::{hash2, unit};
use osc_core::Section;

/// The group a look is built on (it gets the hits).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lead {
    /// The moving heads.
    Heads,
    /// The floor lasers.
    FloorLasers,
    /// The truss lasers.
    TrussLasers,
    /// Every laser.
    Lasers,
}

/// A second, supporting group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Support {
    /// Nothing else is lit.
    None,
    /// The heads take the hits the lead doesn't (kicks, or downbeats).
    Heads,
    /// The lasers run their beam moves (with a bump on each move).
    Lasers,
    /// One wash pair as a dim static accent.
    Wash,
}

/// Named head positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadPreset {
    /// Every head aims at one point in the haze in front of the stage.
    Centre,
    /// Fanned out across the room.
    Fan,
    /// Aimed across to the other side: the beams cross in the middle.
    Cross,
    /// Straight down onto the floor.
    Down,
    /// Low, into the audience.
    Audience,
    /// Up, over the audience.
    Ceiling,
}

/// How a preset's pan offset is spread over the truss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sym {
    /// All heads the same way; the swing alternates sides on every move.
    Unison,
    /// Mirrored about the centre.
    Mirror,
    /// In proportion to the position on the truss (a fan).
    Fan,
    /// A fan whose moves ripple along the truss (an even delay per head).
    Ripple,
}

/// How the heads move between the look's two presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadMove {
    /// Hold the first preset (still).
    Hold,
    /// Snap between the two presets every `every` beats (fast eased moves, then hold).
    Swap,
    /// A slow, constant-speed group sweep between the presets, two bars each way.
    Sweep,
}

/// Which hits light which fixtures of the lead group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DimPattern {
    /// Kicks bump the centre pair, snares the outer pair.
    Bump,
    /// Snares (the backbeat) bump the whole group, kicks nothing.
    Backbeat,
    /// One fixture at a time along the truss on 8ths (16ths when building hard).
    Chase8,
    /// One fixture at a time on 16ths.
    Chase16,
    /// Mirrored pairs, outside in and back, on 8ths.
    PairChase,
    /// One fixture held on (a sustained beam), with a lift on each downbeat.
    Single,
}

/// What the laser beams do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BeamMove {
    /// All beams converge on one focus point, then separate on the next move.
    Converge,
    /// One beam splits into a fan, then collapses back.
    Split,
    /// Left and right projectors cross their beams, then swap sides.
    Cross,
    /// The beams sweep across in sequence (a ripple), a lag per beam.
    Scan,
    /// A static fan; the mask lights one beam (or a mirrored pair) at a time on 16ths.
    Chase,
    /// A cone that opens and closes with the bass.
    Tunnel,
    /// A static fan, lit by the hits.
    Fan,
    /// Liquid sky: a dense flat sheet with a ripple running through it, two beats a cycle, deeper with
    /// the bass.
    Liquid,
    /// The bass drawn in light: every swell leaves the middle of a wide fan and travels out to its ends.
    Wave,
    /// Every other beam lifts while its neighbours drop, and they swap on each move.
    Scissor,
    /// The whole fan rolls an eighth of a turn round its axis on each move.
    Roll,
}

impl BeamMove {
    /// Scanned as one sheet of light rather than as beams: it stays lit for longer.
    pub fn is_sheet(self) -> bool {
        matches!(self, BeamMove::Liquid | BeamMove::Wave)
    }
}

/// One look: a combination of behaviours (the anti-repetition memory compares these).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// The group that gets the hits.
    pub lead: Lead,
    /// A second group, or none.
    pub support: Support,
    /// The two head presets it moves between.
    pub presets: [HeadPreset; 2],
    /// How the pan offsets spread over the truss.
    pub sym: Sym,
    /// How the heads move.
    pub head: HeadMove,
    /// Which hits light what.
    pub dim: DimPattern,
    /// What the laser beams do.
    pub beam: BeamMove,
    /// Beams per projector (index into [`BEAMS`]).
    pub beams: u8,
    /// Beats between moves (index into [`EVERY`]).
    pub every: u8,
    /// Group rotation: which fixtures lead chases and singles (0..4).
    pub rotate: u8,
    /// Swap the heads' SpotBeam / Spotlight colours.
    pub color_swap: bool,
}

/// Beams per laser projector, by `Look::beams`.
pub const BEAMS: [u8; 4] = [3, 5, 7, 9];
/// Beats between moves, by `Look::every`.
pub const EVERY: [u8; 3] = [1, 2, 4];

impl Default for Look {
    fn default() -> Look {
        Look {
            lead: Lead::Heads,
            support: Support::None,
            presets: [HeadPreset::Down, HeadPreset::Fan],
            sym: Sym::Mirror,
            head: HeadMove::Hold,
            dim: DimPattern::Single,
            beam: BeamMove::Fan,
            beams: 0,
            every: 2,
            rotate: 0,
            color_swap: false,
        }
    }
}

const LEADS: [Lead; 4] = [
    Lead::Heads,
    Lead::FloorLasers,
    Lead::TrussLasers,
    Lead::Lasers,
];
const SUPPORTS: [Support; 4] = [
    Support::None,
    Support::Heads,
    Support::Lasers,
    Support::Wash,
];
const PRESETS: [HeadPreset; 6] = [
    HeadPreset::Centre,
    HeadPreset::Fan,
    HeadPreset::Cross,
    HeadPreset::Down,
    HeadPreset::Audience,
    HeadPreset::Ceiling,
];
const SYMS: [Sym; 4] = [Sym::Unison, Sym::Mirror, Sym::Fan, Sym::Ripple];
const HEADS: [HeadMove; 3] = [HeadMove::Hold, HeadMove::Swap, HeadMove::Sweep];
const DIMS: [DimPattern; 6] = [
    DimPattern::Bump,
    DimPattern::Backbeat,
    DimPattern::Chase8,
    DimPattern::Chase16,
    DimPattern::PairChase,
    DimPattern::Single,
];
const BEAM_MOVES: [BeamMove; 11] = [
    BeamMove::Converge,
    BeamMove::Split,
    BeamMove::Cross,
    BeamMove::Scan,
    BeamMove::Chase,
    BeamMove::Tunnel,
    BeamMove::Fan,
    BeamMove::Liquid,
    BeamMove::Wave,
    BeamMove::Scissor,
    BeamMove::Roll,
];

/// Sizes of the fields of [`Look::code`] (for one-hot descriptors).
pub const CODE_SIZES: [usize; 12] = [4, 4, 6, 6, 4, 3, 6, 11, 4, 3, 4, 2];

/// What a section allows. An option listed twice is picked twice as often.
struct Allowed {
    leads: &'static [Lead],
    supports: &'static [Support],
    presets: &'static [HeadPreset],
    syms: &'static [Sym],
    heads: &'static [HeadMove],
    dims: &'static [DimPattern],
    beams: &'static [BeamMove],
    counts: &'static [u8],
    every: &'static [u8],
}

fn allowed(section: Section) -> Allowed {
    use BeamMove as B;
    use DimPattern as D;
    use HeadMove as M;
    use HeadPreset as P;
    use Lead as L;
    use Support as S;
    use Sym as Y;
    match section {
        Section::Intro | Section::Outro => Allowed {
            leads: &[L::Heads, L::TrussLasers],
            supports: &[S::None, S::Wash, S::Lasers],
            presets: &[P::Down, P::Centre, P::Audience, P::Fan],
            syms: &[Y::Mirror, Y::Fan],
            heads: &[M::Hold, M::Sweep],
            dims: &[D::Single, D::Bump],
            beams: &[B::Fan, B::Scan, B::Split, B::Liquid],
            counts: &[0, 1],
            every: &[1, 2],
        },
        Section::Groove => Allowed {
            leads: &LEADS,
            supports: &[S::None, S::Heads, S::Lasers, S::Lasers, S::Wash],
            presets: &[P::Centre, P::Fan, P::Cross, P::Down, P::Audience],
            syms: &SYMS,
            heads: &[M::Swap, M::Hold],
            dims: &[D::Bump, D::Backbeat, D::Chase8, D::PairChase],
            beams: &[
                B::Converge,
                B::Split,
                B::Cross,
                B::Scan,
                B::Chase,
                B::Fan,
                B::Wave,
                B::Scissor,
                B::Roll,
            ],
            counts: &[0, 1, 2],
            every: &[0, 1],
        },
        Section::BuildUp => Allowed {
            leads: &[L::Heads, L::Lasers, L::TrussLasers],
            supports: &[S::Lasers, S::Lasers, S::Heads],
            presets: &[P::Ceiling, P::Fan, P::Cross, P::Centre],
            syms: &[Y::Ripple, Y::Mirror, Y::Fan],
            heads: &[M::Swap],
            dims: &[D::Chase8, D::PairChase, D::Chase16],
            beams: &[B::Scan, B::Chase, B::Split, B::Scissor, B::Roll],
            counts: &[1, 2],
            every: &[0, 1],
        },
        Section::Drop => Allowed {
            leads: &[L::Heads, L::Lasers],
            supports: &[S::Heads, S::Lasers, S::Lasers],
            presets: &[P::Fan, P::Cross, P::Centre, P::Down, P::Audience],
            syms: &SYMS,
            heads: &[M::Swap],
            dims: &[D::Backbeat, D::Bump, D::Chase16, D::PairChase],
            beams: &[
                B::Converge,
                B::Split,
                B::Cross,
                B::Tunnel,
                B::Chase,
                B::Wave,
                B::Scissor,
                B::Roll,
            ],
            counts: &[1, 2, 3],
            every: &[0, 1],
        },
        Section::Breakdown => Allowed {
            leads: &[L::Heads, L::TrussLasers],
            supports: &[S::None, S::Wash, S::Lasers],
            presets: &[P::Down, P::Fan, P::Centre, P::Ceiling],
            syms: &[Y::Mirror, Y::Fan],
            heads: &[M::Sweep, M::Hold],
            dims: &[D::Single],
            beams: &[B::Fan, B::Scan, B::Split, B::Liquid, B::Liquid],
            counts: &[0, 1],
            every: &[2],
        },
    }
}

fn pick<T: Copy>(xs: &[T], h: u64) -> T {
    xs[(h % xs.len() as u64) as usize]
}

/// Per-section levels: (dimmer scale, motion speed scale, haze scale).
pub(crate) fn section_scales(section: Section) -> (f32, f32, f32) {
    match section {
        Section::Intro => (0.7, 0.6, 0.95),
        Section::Groove => (0.9, 1.0, 1.0),
        Section::Breakdown => (0.6, 0.35, 1.35),
        Section::BuildUp => (0.9, 1.0, 1.05),
        Section::Drop => (1.0, 1.2, 1.15),
        Section::Outro => (0.65, 0.6, 1.0),
    }
}

fn ix<T: PartialEq>(xs: &[T], x: &T) -> u8 {
    xs.iter().position(|v| v == x).unwrap_or(0) as u8
}

impl Look {
    /// Beams per laser projector.
    pub fn beam_count(&self) -> usize {
        usize::from(BEAMS[usize::from(self.beams).min(BEAMS.len() - 1)])
    }

    /// Beats between moves.
    pub fn every_beats(&self) -> u32 {
        u32::from(EVERY[usize::from(self.every).min(EVERY.len() - 1)])
    }

    /// Does this look light the lasers (as lead or support)?
    pub fn lasers_active(&self) -> bool {
        self.lead != Lead::Heads || self.support == Support::Lasers
    }

    /// Does this look light the heads (as lead or support)?
    pub fn heads_active(&self) -> bool {
        self.lead == Lead::Heads || self.support == Support::Heads
    }

    /// Weighted number of differing behaviour fields (the anti-repetition distance).
    pub fn distance(&self, o: &Look) -> f32 {
        let d = |b: bool, w: f32| if b { w } else { 0.0 };
        d(self.lead != o.lead, 2.0)
            + d(self.support != o.support, 1.0)
            + d(self.presets[0] != o.presets[0], 1.0)
            + d(self.presets[1] != o.presets[1], 0.75)
            + d(self.sym != o.sym, 1.0)
            + d(self.head != o.head, 1.0)
            + d(self.dim != o.dim, 1.5)
            + d(self.beam != o.beam, 1.5)
            + d(self.beams != o.beams, 0.25)
            + d(self.every != o.every, 0.5)
            + d(self.rotate != o.rotate, 0.5)
            + d(self.color_swap != o.color_swap, 0.25)
    }

    /// A compact code (for metrics): every field's index (sizes in [`CODE_SIZES`]).
    pub fn code(&self) -> [u8; 12] {
        [
            ix(&LEADS, &self.lead),
            ix(&SUPPORTS, &self.support),
            ix(&PRESETS, &self.presets[0]),
            ix(&PRESETS, &self.presets[1]),
            ix(&SYMS, &self.sym),
            ix(&HEADS, &self.head),
            ix(&DIMS, &self.dim),
            ix(&BEAM_MOVES, &self.beam),
            self.beams,
            self.every,
            self.rotate,
            u8::from(self.color_swap),
        ]
    }

    /// One-hot descriptor (for the lab's repetition score).
    pub fn descriptor(&self) -> Vec<f32> {
        let mut v = Vec::new();
        for (field, n) in self.code().iter().zip(CODE_SIZES) {
            for k in 0..n {
                v.push(if usize::from(*field) == k { 1.0 } else { 0.0 });
            }
        }
        v
    }

    /// A short name, e.g. `heads+lasers/fan>cross/mirror/swap/backbeat/converge/b8/e1/r0`.
    pub fn name(&self) -> String {
        format!(
            "{:?}+{:?}/{:?}>{:?}/{:?}/{:?}/{:?}/{:?}/b{}/e{}/r{}{}",
            self.lead,
            self.support,
            self.presets[0],
            self.presets[1],
            self.sym,
            self.head,
            self.dim,
            self.beam,
            self.beam_count(),
            self.every_beats(),
            self.rotate,
            if self.color_swap { "s" } else { "" },
        )
        .to_lowercase()
    }

    fn fresh(a: &Allowed, h: u64) -> Look {
        let g = |k: u64| hash2(h, k);
        Look {
            lead: pick(a.leads, g(1)),
            support: pick(a.supports, g(2)),
            presets: [pick(a.presets, g(3)), pick(a.presets, g(4))],
            sym: pick(a.syms, g(5)),
            head: pick(a.heads, g(6)),
            dim: pick(a.dims, g(7)),
            beam: pick(a.beams, g(8)),
            beams: pick(a.counts, g(9)),
            every: pick(a.every, g(10)),
            rotate: (g(11) % 4) as u8,
            color_swap: g(12) & 1 == 1,
        }
    }

    /// Replace anything the section doesn't allow, and keep the look coherent (a support group is never
    /// the lead's own kind; two presets differ).
    fn conform(mut self, a: &Allowed, h: u64) -> Look {
        let g = |k: u64| hash2(h, k ^ 0xC0);
        if !a.leads.contains(&self.lead) {
            self.lead = pick(a.leads, g(1));
        }
        if !a.supports.contains(&self.support) {
            self.support = pick(a.supports, g(2));
        }
        for (k, p) in self.presets.iter_mut().enumerate() {
            if !a.presets.contains(p) {
                *p = pick(a.presets, g(3 + k as u64));
            }
        }
        if self.presets[0] == self.presets[1] {
            let i = a
                .presets
                .iter()
                .position(|p| *p == self.presets[0])
                .unwrap_or(0);
            self.presets[1] = a.presets[(i + 1) % a.presets.len()];
        }
        if !a.syms.contains(&self.sym) {
            self.sym = pick(a.syms, g(5));
        }
        if !a.heads.contains(&self.head) {
            self.head = pick(a.heads, g(6));
        }
        if !a.dims.contains(&self.dim) {
            self.dim = pick(a.dims, g(7));
        }
        if !a.beams.contains(&self.beam) {
            self.beam = pick(a.beams, g(8));
        }
        if !a.counts.contains(&self.beams) {
            self.beams = pick(a.counts, g(9));
        }
        if !a.every.contains(&self.every) {
            self.every = pick(a.every, g(10));
        }
        let clash = match self.lead {
            Lead::Heads => self.support == Support::Heads,
            _ => self.support == Support::Lasers,
        };
        if clash {
            self.support = Support::None;
        }
        self
    }

    /// Mutate `n` fields (an evolution of this look).
    fn mutate(mut self, a: &Allowed, n: usize, h: u64) -> Look {
        for k in 0..n as u64 {
            let g = hash2(h, 100 + k);
            let v = hash2(g, 7);
            match g % 11 {
                0 => self.lead = pick(a.leads, v),
                1 => self.support = pick(a.supports, v),
                2 => self.presets[0] = pick(a.presets, v),
                3 => self.presets[1] = pick(a.presets, v),
                4 => self.sym = pick(a.syms, v),
                5 => self.head = pick(a.heads, v),
                6 => self.dim = pick(a.dims, v),
                7 => self.beam = pick(a.beams, v),
                8 => self.beams = pick(a.counts, v),
                9 => self.every = pick(a.every, v),
                _ => self.color_swap = !self.color_swap,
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
        let n_mut = 2 + (nov * 3.0).round() as usize;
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
            // Variety comes from switching which groups and moves are active: reward a change of lead,
            // dimmer pattern or beam move from the current look.
            let fresh_groups = if cand.lead != cur.lead { 1.2 } else { 0.0 }
                + if cand.beam != cur.beam { 0.6 } else { 0.0 }
                + if cand.dim != cur.dim { 0.4 } else { 0.0 };
            let score = mind * (0.5 + nov)
                + fresh_groups
                + 0.15 * cur.distance(&cand)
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
            assert!(a.leads.contains(&next.lead) && a.dims.contains(&next.dim));
            assert!(a.beams.contains(&next.beam));
            assert_ne!(next.presets[0], next.presets[1]);
            assert!(!(next.lead == Lead::Heads && next.support == Support::Heads));
            mem.remember(cur, 6);
            cur = next;
        }
    }

    #[test]
    fn descriptor_matches_code_sizes() {
        let l = Look::default();
        assert_eq!(l.descriptor().len(), CODE_SIZES.iter().sum::<usize>());
        for (c, n) in l.code().iter().zip(CODE_SIZES) {
            assert!(usize::from(*c) < n);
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
