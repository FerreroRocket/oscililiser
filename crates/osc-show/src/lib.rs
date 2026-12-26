//! Phase 14: the lighting desk. It is pure and deterministic, like osc-director (CLAUDE.md rule 2): it
//! never reads the clock, and the same inputs always give the same `RigState`.
//!
//! Phase 14F: the desk is programmed the way a lighting operator runs a show.
//! - **Dark by default.** A fixture is lit only when a hit bumps it (snap on, quick decay, back to
//!   black), a chase steps onto it, or the look holds it on for a deliberate sustained moment (a breakdown
//!   single beam, a dim wash accent, a laser move). Dark is intensity 0: there is no idle glow.
//! - **Which fixtures answer which hits** is the look's [`DimPattern`]: kick / snare bumps, chases over
//!   the 8th / 16th grid, a single held beam. A look uses one lead group and at most one support group;
//!   the rest stay dark. Drops get full-rig hits on downbeats and backbeats, not a full rig left on.
//! - **No wobble.** Fixtures sit still at named presets and move between them on beats and bars with
//!   fast, eased, monotone moves ([`physics::Glide`]: no overshoot), as a group: unison, mirrored, fanned
//!   or as an even ripple along the truss. The only slow moves are deliberate group sweeps.
//! - **Lasers aim every beam** ([`LaserShape::Beams`]): beams converge on a focus point and separate,
//!   split from one beam into a fan, cross and swap sides, scan in a ripple, and chase across the fan
//!   with the per-beam mask on 16ths; neighbours scissor, whole fans roll. The tunnel opens and closes with
//!   the bass; dense sheets ripple (liquid sky) or draw the bass travelling outwards.
//! - Section looks evolve every 8–16 bars, chosen by the anti-repetition [`look::Memory`].
//!
//!
//! Phase 14G: the rig comes from the user's `[show.rig]` placement (with floor heads shooting up and side
//! towers); head moves start on the 8th-note grid, land on the beat and then hold dead still (moves happen
//! in the dark); every dimmer change lands on a hit frame; blinders flash only with a permit from the
//! Director's FlashLimiter ([`Desk::blinder_request`], [`Desk::resolve_blinders`]).
//!
//! The Director owns one `Desk` and puts its output in `SceneParams::rig`.

#![forbid(unsafe_code)]

pub mod dmx;
mod layout;
pub mod look;
pub mod physics;
mod tint;
pub mod tree;
mod util;

#[cfg(test)]
mod tests;

pub use layout::{Group, Position, Reserve, Spec, build as build_layout, interleave};
pub use look::{BeamMove, DimPattern, HeadMove, HeadPreset, Lead, Look, Memory, Support, Sym};
pub use tint::{SoundTints, event_color};

use osc_core::config::{DeskConfig, ShowConfig};
use osc_core::rig::{
    Fixture, FixtureKind, Haze, LASER_WAVE_LEN, LaserPattern, LaserShape, MAX_BEAMS, MAX_FIXTURES,
    Vec3, basis,
};
use osc_core::scene::Palette;
use osc_core::scene::Rgb;
use osc_core::{
    Band, Config, ElementSlot, Event, EventKind, MusicState, RigState, SceneColors, Section,
};
use physics::{Galvo, Glide, decay, dimmer};
use std::f32::consts::TAU;
use util::{aim_at, dir_from, fin, fin_rgb, hash2, pingpong, saturate, wrap_pi};

/// Where beams converge on an impact (in the audience space, in front of the screen).
const CONVERGE_AT: [f32; 3] = [0.0, -0.6, -2.6];
/// The focus points a converge look can pick (haze centre, floor, high in the haze).
const FOCI: [[f32; 3]; 3] = [[0.0, 0.1, -2.8], [0.0, -1.25, -2.3], [0.0, 0.85, -3.0]];
/// Shape changes fade the laser out and back in over this long. Seconds.
const SHAPE_FADE_S: f32 = 0.08;
/// A sweep is let go after this long even without a `SweepEnd`. Seconds.
const SWEEP_TIMEOUT_S: f64 = 6.0;
/// An impact's all-lamp hit waits at most this long for room in the flash budget. Seconds.
const IMPACT_WAIT_S: f64 = 0.12;
/// Below this a fixture is fully dark (intensity 0).
const DARK: f32 = 0.004;
/// Index of each beam-move kind in [`DeskStatus::beam_moves`].
const BM_CONVERGE: usize = 0;
const BM_SEPARATE: usize = 1;
const BM_SPLIT: usize = 2;
const BM_CHASE: usize = 3;
const BM_CROSS: usize = 4;
const BM_SCAN: usize = 5;
const BM_TUNNEL: usize = 6;
const BM_LIQUID: usize = 7;
const BM_WAVE: usize = 8;
const BM_SCISSOR: usize = 9;
const BM_ROLL: usize = 10;
/// Beams in a liquid-sky or bass-wave sheet.
const SHEET_BEAMS: u8 = 28;
/// The bass wave moves out by one sample this often. Seconds.
const WAVE_STEP_S: f32 = 0.022;

/// What the desk is doing (for the lab and the debug overlay).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeskStatus {
    /// The current look.
    pub look: Look,
    /// How many looks have been programmed so far (the first one counts).
    pub looks_used: u32,
    /// Bar counter (the desk's own; it follows the beat clock when locked).
    pub bar: i64,
    /// The section the looks are programmed for.
    pub section: Section,
    /// Following the analyser's beat clock (else the internal clock at `free_bpm`).
    pub locked: bool,
    /// Onset streams active in the last seconds (0..4).
    pub active_streams: u32,
    /// Phase 14E: how hard the show is driven now (0..1, after calm), see `[show.desk] section_drive`.
    pub drive: f32,
    /// Phase 14E: how calm the music is (flow, low harshness, few streams, moderate tempo), 0..1.
    pub calm: f32,
    /// The most fixtures one hit may light now (Phase 14F; from the density budget).
    pub budget: f32,
    /// Phase 14E: the pre-drop dip now (0 = none, 1 = blackout).
    pub dip: f32,
    /// Phase 14E: drops and sub returns the rig has surged on so far.
    pub surges: u32,
    /// Phase 14F: laser beam moves so far, by kind: converge, separate, split, chase, cross, scan, tunnel,
    /// liquid, wave, scissor, roll.
    pub beam_moves: [u32; 11],
    /// Phase 14G: the desk's bar position (bars, with the fraction; its grid follows this).
    pub bar_pos: f64,
    /// Phase 14G-1b: scheduled head moves so far, and how many the desk lit.
    pub head_moves: (u32, u32),
}

/// How a group's show colours are spread over its fixtures (Phase 14E).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorMode {
    /// The whole group in one colour.
    Unison,
    /// Neighbours alternate.
    Alternate,
    /// Left and right halves differ.
    Split,
    /// The colours chase along the group, a step per bar.
    Chase,
}

/// A move waiting to start (ripples delay each fixture or beam by an even step).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pending {
    pan: f32,
    tilt: f32,
    at: f64,
    dur: f32,
    /// Phase 14G: a fresh eased move from rest (heads), not a glide that keeps its velocity.
    ease: bool,
}

/// A set of fixtures, by index into `RigState::fixtures`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LampSet([u64; 4]);

const _: () = assert!(MAX_FIXTURES <= 4 * 64);

impl LampSet {
    /// Add fixture `i` (< [`MAX_FIXTURES`]).
    pub fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    /// Whether fixture `i` is in the set.
    pub fn contains(&self, i: usize) -> bool {
        self.0.get(i / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
    }

    /// Only fixture `i`.
    fn one(i: usize) -> LampSet {
        let mut s = LampSet::default();
        s.insert(i);
        s
    }

    /// How many fixtures are in the set.
    pub fn len(&self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// Whether every fixture of the set is in `o` too.
    fn within(&self, o: &LampSet) -> bool {
        self.0.iter().zip(&o.0).all(|(a, b)| a & !b == 0)
    }

    /// Whether the set is empty.
    pub fn is_empty(&self) -> bool {
        self.0 == [0; 4]
    }
}

/// Phase 14G: a blinder flash onset the desk wants this frame. The Director asks its FlashLimiter rules
/// for a permit ([`Desk::blinder_request`], then [`Desk::resolve_blinders`]); a denied request leaves the
/// lamps dark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlinderRequest {
    /// Which fixtures (all of them blinders) flash.
    pub lamps: LampSet,
    /// Peak level, 0..1.
    pub level: f32,
    /// Phase 15B: every lamp on a drop or impact. Anything else is an accent or the start of a run, which
    /// must leave room in the flash budget for an impact.
    pub impact: bool,
}

/// Phase 14G: what the Director's FlashLimiter rules allow the blinders this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlinderGate {
    /// Strobes / flashes are enabled (the config switch and the runtime toggle). `false` darkens every
    /// blinder at once, whatever else is asked.
    pub enabled: bool,
    /// Whether this frame's [`BlinderRequest`] (if any) was granted a flash onset.
    pub granted: bool,
    /// The level ceiling (the FlashLimiter's `max_level`, or 1 with the brightness limit off). 0..1.
    pub ceiling: f32,
}

#[derive(Debug, Clone)]
struct Unit {
    spec: Spec,
    /// Aim (for a laser: the projector's axis).
    pan: Glide,
    tilt: Glide,
    want: (f32, f32),
    pend: Option<Pending>,
    /// Bump envelope (snaps up on a hit, decays to black).
    flash: f32,
    /// The last bump was a crash on a wash (it decays with the slow wash release).
    slow: bool,
    /// Sustained level (holds) and its target this frame.
    hold: f32,
    hold_t: f32,
    /// Phase 14G-1b: a lit move: the head glows from its move's start until the end of this window
    /// (landing + a held beat or two), at `glow_lvl`; `glow` is the envelope.
    glow: f32,
    glow_win: (f64, f64),
    glow_lvl: f32,
    /// Lasers: a move holds the laser on until then.
    lit_until: f64,
    /// Phase 14G: heads: the span (start, end) of the current or next scheduled move, seconds.
    span: (f64, f64),
    /// Phase 14G: blinders: the flash envelope (only [`Desk::resolve_blinders`] starts one).
    blink: f32,
    /// Lasers: each beam's offset from the axis (radians along the axis basis' right / up).
    bx: [Glide; MAX_BEAMS],
    by: [Glide; MAX_BEAMS],
    bwant: [(f32, f32); MAX_BEAMS],
    bpend: [Option<Pending>; MAX_BEAMS],
    nbeams: usize,
    mask: u32,
    spread: Galvo,
    rotation: f32,
    shape: LaserShape,
    fade: f32,
    beam: Galvo,
    soft: Galvo,
    color: Rgb,
    tint: Rgb,
    tint_age: f32,
}

impl Unit {
    fn new(spec: Spec) -> Unit {
        let (beam, soft) = match spec.kind {
            FixtureKind::Wash => (0.75, 0.85),
            _ => (0.09, 0.2),
        };
        Unit {
            spec,
            pan: Glide::at(spec.home_pan),
            tilt: Glide::at(spec.home_tilt),
            want: (spec.home_pan, spec.home_tilt),
            pend: None,
            flash: 0.0,
            slow: false,
            hold: 0.0,
            hold_t: 0.0,
            lit_until: f64::NEG_INFINITY,
            span: (f64::NEG_INFINITY, f64::NEG_INFINITY),
            blink: 0.0,
            glow: 0.0,
            glow_win: (f64::NEG_INFINITY, f64::NEG_INFINITY),
            glow_lvl: 0.0,
            bx: [Glide::at(0.0); MAX_BEAMS],
            by: [Glide::at(0.0); MAX_BEAMS],
            bwant: [(0.0, 0.0); MAX_BEAMS],
            bpend: [None; MAX_BEAMS],
            nbeams: 1,
            mask: u32::MAX,
            spread: Galvo::at(0.3),
            rotation: 0.0,
            shape: LaserShape::Beams,
            fade: 1.0,
            beam: Galvo::at(beam),
            soft: Galvo::at(soft),
            color: [1.0; 3],
            tint: [1.0; 3],
            tint_age: f32::INFINITY,
        }
    }

    fn is_laser(&self) -> bool {
        self.spec.kind == FixtureKind::Laser
    }

    fn is_head(&self) -> bool {
        self.spec.kind == FixtureKind::MovingHead
    }

    fn is_wash(&self) -> bool {
        self.spec.kind == FixtureKind::Wash
    }

    fn is_blinder(&self) -> bool {
        self.spec.kind == FixtureKind::Blinder
    }

    /// Phase 14G: a head inside a move now (moves happen in the dark: pattern hits skip it).
    fn in_move(&self, time: f64) -> bool {
        self.is_head() && time >= self.span.0 - 1e-6 && time < self.span.1 - 1e-6
    }

    /// Phase 14G: a head with a move running or still to come.
    fn busy(&self, time: f64) -> bool {
        self.is_head() && time < self.span.1 - 1e-6
    }

    /// Phase 14G: a pattern hit (drum bumps, chases): like [`Unit::bump`], but a head in the middle of a
    /// move stays dark (moves happen in the dark; the light lands with the head).
    fn hit(&mut self, amount: f32, tint: Option<Rgb>, time: f64) {
        if !self.dark_move(time) {
            self.bump(amount, tint);
        }
    }

    /// Phase 14G: a head's deliberate move: from rest at `at` (a grid point or a hit), eased, lasting `dur`,
    /// then dead still.
    fn move_to(&mut self, pan: f32, tilt: f32, at: f64, dur: f32) -> bool {
        if (pan - self.want.0).abs() < 1e-4 && (tilt - self.want.1).abs() < 1e-4 {
            return false;
        }
        self.want = (pan, tilt);
        self.pend = Some(Pending {
            pan,
            tilt,
            at,
            dur,
            ease: true,
        });
        self.span = (at, at + f64::from(dur));
        true
    }

    /// Phase 14G-1b: an *unlit* head in a move (a dark repositioning): pattern hits skip it.
    fn dark_move(&self, time: f64) -> bool {
        self.in_move(time) && !(time >= self.glow_win.0 - 1e-6 && time < self.glow_win.1)
    }

    /// Outward pan sign (towards this fixture's side of the stage, whichever way it faces).
    fn outward(&self) -> f32 {
        let face = if self.spec.home_pan.cos() < 0.0 {
            -1.0
        } else {
            1.0
        };
        let side = if self.spec.side.abs() < 1e-3 {
            if self.spec.gi % 2 == 0 { -1.0 } else { 1.0 }
        } else {
            self.spec.side.signum()
        };
        side * face
    }

    /// A hit: snap the bump envelope up.
    fn bump(&mut self, amount: f32, tint: Option<Rgb>) {
        if amount >= self.flash {
            self.slow = false;
        }
        self.flash = self.flash.max(amount.clamp(0.0, 1.0));
        if let Some(c) = tint {
            self.tint = c;
            self.tint_age = 0.0;
        }
    }

    /// Aim at `(pan, tilt)`, starting `delay` seconds from `time`, travelling for `dur`.
    fn aim(&mut self, pan: f32, tilt: f32, time: f64, delay: f32, dur: f32) {
        if (pan - self.want.0).abs() < 1e-4 && (tilt - self.want.1).abs() < 1e-4 {
            return;
        }
        self.want = (pan, tilt);
        self.pend = Some(Pending {
            pan,
            tilt,
            at: time + f64::from(delay.max(0.0)),
            dur,
            ease: false,
        });
    }

    /// Set beam `i`'s offset, starting `delay` seconds from `time`.
    fn aim_beam(&mut self, i: usize, x: f32, y: f32, time: f64, delay: f32, dur: f32) {
        if (x - self.bwant[i].0).abs() < 1e-4 && (y - self.bwant[i].1).abs() < 1e-4 {
            return;
        }
        self.bwant[i] = (x, y);
        self.bpend[i] = Some(Pending {
            pan: x,
            tilt: y,
            at: time + f64::from(delay.max(0.0)),
            dur,
            ease: false,
        });
    }

    /// Start due moves and advance every glide by `dt`. A move that started between frames (on a grid
    /// point) is advanced by the time since its start, so it runs exactly on the grid.
    fn advance(&mut self, time: f64, dt: f32) {
        let mut step = dt;
        if let Some(p) = self.pend.filter(|p| p.at <= time) {
            self.pend = None;
            if p.ease {
                self.pan.ease(p.pan, p.dur);
                self.tilt.ease(p.tilt, p.dur);
            } else {
                self.pan.go(p.pan, p.dur, 0.0);
                self.tilt.go(p.tilt, p.dur, 0.0);
            }
            step = ((time - p.at) as f32).clamp(0.0, dt.max(0.0));
        }
        self.pan.step(step);
        self.tilt.step(step);
        if self.is_laser() {
            let beams = self.bx.iter_mut().zip(self.by.iter_mut());
            for ((bx, by), pend) in beams.zip(self.bpend.iter_mut()) {
                if let Some(p) = pend.filter(|p| p.at <= time) {
                    *pend = None;
                    bx.go(p.pan, p.dur, 0.0);
                    by.go(p.tilt, p.dur, 0.0);
                }
                bx.step(dt);
                by.step(dt);
            }
        }
    }
}

/// Phase 14G-1b: how this frame's head moves are lit.
#[derive(Debug, Clone, Copy)]
struct LitMove {
    /// Lit moves allowed now (music playing in a groove, build or drop).
    ok: bool,
    /// Held lit this long after landing. Seconds.
    hold_s: f64,
    level: f32,
    /// Most heads one move lights.
    cap: usize,
}

/// A sweeping sound in progress.
#[derive(Debug, Clone, Copy)]
struct Sweep {
    sign: f32,
    start: f64,
}

/// Smoothed features the modulators read.
#[derive(Debug, Clone, Copy, Default)]
struct Feat {
    pad: f32,
    loud: f32,
    harsh: f32,
    jitter: f32,
    flow: f32,
    tension: f32,
    bass_slow: f32,
    silent: bool,
}

fn env(e: &osc_core::Envelope) -> (f32, f32, f32) {
    (
        fin(e.value, 0.0, 1.5),
        fin(e.fast, 0.0, 1.5),
        fin(e.slow, 0.0, 1.5),
    )
}

impl Feat {
    fn from(s: &MusicState) -> Feat {
        let b = |band: Band| env(&s.bands[band as usize]);
        let (_, _, lms) = b(Band::LowMid);
        let (_, _, ms) = b(Band::Mid);
        let (_, _, subs) = b(Band::Sub);
        let (_, _, bs) = b(Band::Bass);
        let flow = env(&s.flow).2;
        Feat {
            pad: (((lms + ms) * 0.5) * (0.6 + 0.6 * flow) + 0.3 * env(&s.loudness).2).min(1.0),
            loud: env(&s.loudness).2.min(1.0),
            harsh: env(&s.harshness).2.min(1.0),
            jitter: env(&s.jitter).2.min(1.0),
            flow: flow.min(1.0),
            tension: env(&s.tension).1.min(1.0),
            bass_slow: ((subs + bs) * 0.5).min(1.0),
            silent: s.silent,
        }
    }
}

/// The hits of one frame.
#[derive(Debug, Clone, Copy, Default)]
struct Hits {
    kick: Option<f32>,
    snare: Option<f32>,
    /// Phase 14G: any drum hit or onset (kick, snare, hat, onset, pattern hit) is due this frame.
    any: bool,
}

/// Phase 14G: what asked for a blinder flash this frame (strongest wins).
#[derive(Debug, Clone, Copy, PartialEq)]
enum BlinderCue {
    /// One lamp (a ghost snare, an accented hat, an onset), picked by `seed`.
    Single { seed: u64, level: f32 },
    /// A mirrored pair (an accented snare, a motif).
    Pair { seed: u64, level: f32 },
    /// Every lamp as one hit (an impact).
    All,
}

impl BlinderCue {
    fn rank(&self) -> u8 {
        match self {
            BlinderCue::Single { .. } => 0,
            BlinderCue::Pair { .. } => 1,
            BlinderCue::All => 2,
        }
    }
}

/// Phase 15B: what the blinders are playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlinderPlay {
    /// Nothing but accents and impacts.
    #[default]
    Rest,
    /// Quick hits: the light runs from lamp to lamp.
    Run,
    /// A bassy groove: half the lamps, then the other half, with the drums.
    Beat,
}

/// Phase 15B: the lamps a run or beat pattern holds lit. A step hands their light over to other lamps at
/// the same total; the Director's FlashLimiter checks every one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Chase {
    lamps: LampSet,
    /// Each lamp's level.
    level: f32,
    /// The last step.
    at: f64,
    /// The last step, or hit that would have been one if a lamp had had room: the lamps hold for the next.
    kept: f64,
}

/// Phase 15B: how fast the hits come. `fast` is the weighted hit rate now (hits/s), `slow` the usual one.
#[derive(Debug, Clone, Copy, Default)]
struct Rush {
    fast: f32,
    slow: f32,
    /// The last hit and its weight: hits within `MERGE_S` count as one.
    last: Option<(f64, f32)>,
    /// Seconds of music heard (the usual rate means nothing at first).
    heard: f32,
}

impl Rush {
    const FAST_S: f32 = 0.6;
    const SLOW_S: f32 = 12.0;
    const MERGE_S: f64 = 0.04;

    /// Weights: a snare roll is what a run is for; steady hats and kicks count half.
    fn weight(kind: &EventKind, strength: f32) -> f32 {
        let w = match kind {
            EventKind::Snare => 1.0,
            EventKind::Onset => 0.6,
            EventKind::Kick | EventKind::Hat | EventKind::PatternHit { .. } => 0.5,
            _ => return 0.0,
        };
        w * (0.5 + 0.5 * strength)
    }

    fn hit(&mut self, w: f32, time: f64) {
        match &mut self.last {
            Some((t, prev)) if time - *t <= Self::MERGE_S => {
                self.fast += (w - *prev).max(0.0) / Self::FAST_S;
                *prev = prev.max(w);
            }
            _ => {
                self.fast += w / Self::FAST_S;
                self.last = Some((time, w));
            }
        }
    }

    fn step(&mut self, dt: f32) {
        self.fast *= decay(Self::FAST_S, dt);
        self.slow += (self.fast - self.slow) * (1.0 - decay(Self::SLOW_S, dt));
        self.heard += dt;
    }

    /// The usual rate, from the first seconds on (a running mean starts too low).
    fn usual(&self) -> f32 {
        self.slow / (1.0 - decay(Self::SLOW_S, self.heard)).max(1e-3)
    }

    /// Busier than usual and at least `density` hits/s: worth a run.
    fn starts(&self, density: f32) -> bool {
        self.heard > 4.0 && self.fast > density.max(1.35 * self.usual())
    }

    fn goes_on(&self, density: f32) -> bool {
        self.fast > (0.6 * density).max(0.8 * self.usual())
    }
}

/// The lighting desk.
#[derive(Debug, Clone)]
pub struct Desk {
    show: ShowConfig,
    cfg: DeskConfig,
    aspect: f32,
    tints: SoundTints,
    units: Vec<Unit>,
    snap_colors: bool,
    last_time: Option<f64>,
    // clocks
    bar_pos: f64,
    locked: bool,
    // glides
    movement: f32,
    energy: f32,
    nov_mean: f32,
    // choreography
    section: Section,
    pending_section: Option<Section>,
    look: Look,
    memory: Memory,
    look_len: u32,
    look_bars: u32,
    looks_used: u32,
    /// Head and laser move counters (which preset / which beam state).
    head_k: u64,
    beam_k: u64,
    /// The beat (index) the last move boundary fell on.
    last_move_beat: i64,
    hit_k: u64,
    beam_moves: [u32; 11],
    /// The bass level over the last moments, newest first (the bass-wave lasers), and the time into the
    /// current sample.
    bass_trail: [f32; LASER_WAVE_LEN / 2],
    trail_t: f32,
    backbeat_done: bool,
    /// When a fixture was last lit, and when the last onset came (for the ambient fallback).
    last_lit: f64,
    last_hit: f64,
    // event state
    streams: [f32; 4],
    kick_imp: f32,
    sweep: Option<Sweep>,
    impact: Option<f64>,
    impact_counted: u8,
    drop_pending: bool,
    puff: f32,
    // Phase 14E: density budget, dynamics and show colours
    palette: Palette,
    overrides: u16,
    calm: f32,
    drive: f32,
    budget: f32,
    dip: f32,
    surge_until: f64,
    surges: u32,
    color_step: u32,
    color_mode: ColorMode,
    color_phrase: i64,
    music_section: Section,
    // Phase 14G: deliberate grid moves, hit-locked dimmers, blinders
    /// The beat the last scheduled head move landed on, and when the last head move started.
    last_head_land: i64,
    last_head_move: f64,
    /// The impact phase the heads last moved for.
    impact_moved: u8,
    /// Hit-driven chases: steps so far and the grid slot of the last step (one step per slot).
    chase_k: u64,
    chase_slot: i64,
    beam_chase_k: u64,
    beam_chase_slot: i64,
    /// Armed until then: the next hit fires the laser move's bump / the single's lift / the surge hit.
    laser_arm: f64,
    single_arm: f64,
    surge_arm: f64,
    /// This frame's blinder request, and the blinder state.
    blinder_req: Option<BlinderRequest>,
    blinder_arm: f64,
    blinder_last: f64,
    blinder_scale: f32,
    /// Phase 15B: runs and beat patterns. `chase_room`: the lamps the FlashLimiter lets a step land on
    /// (`None` without a limiter: then there are no hand-overs, only single flashes).
    chase_room: Option<LampSet>,
    impact_ready: bool,
    chase: Option<Chase>,
    chase_next: Option<LampSet>,
    play: BlinderPlay,
    /// Start and latest end of what is playing, and when the next run / beat pattern may start. Bars.
    play_span: (f64, f64),
    run_after: f64,
    beat_after: f64,
    /// Patterns played so far (each picks the next variation) and steps in this one.
    play_k: u64,
    step_k: usize,
    rush: Rush,
    /// How much the blinders have been playing over the last ~16 s, 0..1.
    played: f32,
    /// Whether the music allows runs and beat patterns now (lively, not calm or quiet).
    patterns_on: bool,
    bass_ref: f32,
    /// An impact still waiting for its permit, and the last one granted. Seconds.
    all_until: f64,
    all_at: f64,
    all_denied: u32,
    blinder_time: f64,
    /// Phase 14G-1b: head moves so far, and how many of them were lit.
    head_moves: u32,
    lit_head_moves: u32,
}

impl Desk {
    /// A desk for this config. `aspect` is the output width / height (it sets the screen width in world space).
    pub fn new(config: &Config, aspect: f32) -> Desk {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            16.0 / 9.0
        };
        let units = build_layout(&config.show.rig, aspect)
            .into_iter()
            .map(Unit::new)
            .collect();
        let memory = Memory::default();
        let look = memory.choose(&Look::default(), Section::Intro, true, 0.3, 0x14F);
        Desk {
            show: config.show.clone(),
            cfg: config.show.desk.clone(),
            aspect,
            tints: SoundTints::new(&config.color),
            units,
            snap_colors: true,
            last_time: None,
            bar_pos: 0.0,
            locked: false,
            movement: config.show.movement,
            energy: config.show.energy,
            nov_mean: 0.3,
            section: Section::Intro,
            pending_section: None,
            look,
            memory,
            look_len: config.show.desk.look_max_bars.max(1),
            look_bars: 0,
            looks_used: 1,
            head_k: 0,
            beam_k: 0,
            last_move_beat: i64::MIN,
            hit_k: 0,
            beam_moves: [0; 11],
            bass_trail: [0.0; LASER_WAVE_LEN / 2],
            trail_t: 0.0,
            backbeat_done: false,
            last_lit: f64::NEG_INFINITY,
            last_hit: f64::NEG_INFINITY,
            streams: [0.0; 4],
            kick_imp: 0.0,
            sweep: None,
            impact: None,
            impact_counted: 0,
            drop_pending: false,
            puff: 0.0,
            palette: config.director.palette,
            overrides: preset_overrides(&config.color),
            calm: 0.0,
            drive: 0.0,
            budget: 1.0,
            dip: 0.0,
            surge_until: f64::NEG_INFINITY,
            surges: 0,
            color_step: 0,
            color_mode: ColorMode::Unison,
            color_phrase: 0,
            music_section: Section::Intro,
            last_head_land: i64::MIN,
            last_head_move: f64::NEG_INFINITY,
            impact_moved: 0,
            chase_k: 0,
            chase_slot: i64::MIN,
            beam_chase_k: 0,
            beam_chase_slot: i64::MIN,
            laser_arm: f64::NEG_INFINITY,
            single_arm: f64::NEG_INFINITY,
            surge_arm: f64::NEG_INFINITY,
            blinder_req: None,
            blinder_arm: f64::NEG_INFINITY,
            blinder_last: f64::NEG_INFINITY,
            blinder_scale: 0.0,
            chase_room: None,
            impact_ready: true,
            chase: None,
            chase_next: None,
            play: BlinderPlay::Rest,
            play_span: (0.0, 0.0),
            run_after: 0.0,
            beat_after: 0.0,
            play_k: 0,
            step_k: 0,
            rush: Rush::default(),
            played: 0.0,
            patterns_on: false,
            bass_ref: 0.0,
            all_until: f64::NEG_INFINITY,
            all_at: f64::NEG_INFINITY,
            all_denied: 0,
            blinder_time: 0.0,
            head_moves: 0,
            lit_head_moves: 0,
        }
    }

    /// Phase 14E: the built-in palette the show colours come from (the Director's active palette, or the
    /// active preset's base). Call before `update` when it changes; it is cheap.
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// Apply a changed config live (rig placement changes rebuild the rig; everything else glides).
    pub fn set_config(&mut self, config: &Config) {
        if config.show.rig != self.show.rig {
            self.units = build_layout(&config.show.rig, self.aspect)
                .into_iter()
                .map(Unit::new)
                .collect();
            self.chase = None;
            self.snap_colors = true;
        }
        self.show = config.show.clone();
        self.cfg = config.show.desk.clone();
        self.tints = SoundTints::new(&config.color);
        self.overrides = preset_overrides(&config.color);
        if let Some(p) = config.color.active() {
            self.palette = p.base;
        }
    }

    /// Phase 14D: the output's aspect ratio changed (a resize, edge/fullscreen mode). The screen width in
    /// world space follows it, so the rig is rebuilt for the new width; the look, clocks and memory carry on.
    pub fn set_aspect(&mut self, aspect: f32) {
        if !(aspect.is_finite() && aspect > 0.0) || (aspect - self.aspect).abs() < 1e-4 {
            return;
        }
        self.aspect = aspect;
        self.chase = None;
        self.units = build_layout(&self.show.rig, aspect)
            .into_iter()
            .map(Unit::new)
            .collect();
        self.snap_colors = true;
    }

    /// The aspect ratio the rig is laid out for.
    pub fn aspect(&self) -> f32 {
        self.aspect
    }

    /// What the desk is doing.
    pub fn status(&self) -> DeskStatus {
        DeskStatus {
            look: self.look,
            looks_used: self.looks_used,
            bar: self.bar_pos.floor() as i64,
            section: self.section,
            locked: self.locked,
            active_streams: self.active_streams(),
            drive: self.drive,
            calm: self.calm,
            budget: self.budget,
            dip: self.dip,
            surges: self.surges,
            beam_moves: self.beam_moves,
            bar_pos: self.bar_pos,
            head_moves: (self.head_moves, self.lit_head_moves),
        }
    }

    fn active_streams(&self) -> u32 {
        self.streams.iter().filter(|a| **a > 1.0).count() as u32
    }

    /// The fixtures of the look's lead group, left to right.
    fn lead_members(&self) -> Vec<usize> {
        let groups: &[Group] = match self.look.lead {
            Lead::Heads => &[Group::Heads, Group::NearHeads, Group::SideHeads],
            Lead::FloorLasers => &[Group::FloorLasers],
            Lead::TrussLasers => &[Group::TrussLasers],
            Lead::Lasers => &[Group::FloorLasers, Group::TrussLasers],
        };
        self.sorted(groups)
    }

    fn sorted(&self, groups: &[Group]) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.units.len())
            .filter(|&i| groups.contains(&self.units[i].spec.group))
            .collect();
        v.sort_by(|&a, &b| {
            let (pa, pb) = (self.units[a].spec.position, self.units[b].spec.position);
            pa[0].total_cmp(&pb[0]).then(pa[2].total_cmp(&pb[2]))
        });
        v
    }

    /// Hit `members` (capped at the budget, kept centred so mirror pairs stay together; heads in a move
    /// stay dark).
    fn bump_some(&mut self, members: &[usize], amount: f32, tint: Option<Rgb>) {
        let n = members.len();
        let cap = (self.budget.ceil() as usize).clamp(1, n.max(1));
        let skip = (n - cap.min(n)) / 2;
        let time = self.last_time.unwrap_or(0.0);
        for &i in members.iter().skip(skip).take(cap) {
            self.units[i].hit(amount, tint, time);
        }
    }

    /// Phase 14G: this frame's blinder flash onset request (from the last [`Desk::update`]), if any. The
    /// Director asks the FlashLimiter rules for a permit and passes the answer to
    /// [`Desk::resolve_blinders`].
    pub fn blinder_request(&self) -> Option<BlinderRequest> {
        self.blinder_req
    }

    /// Phase 14G: finish this frame's blinders in `rig` (the [`RigState`] the last [`Desk::update`]
    /// returned). [`Desk::update`] leaves every blinder dark; only this writes their intensity:
    /// - `gate.enabled == false` (strobe off): every blinder goes dark at once;
    /// - a granted request snaps its lamps on (instant on, on the hit frame); a denied one leaves them dark;
    /// - Phase 15B: a run's lamps hold steady until its next step hands the light over at the same total;
    ///   the caller must then pass the result through its FlashLimiter and report back with
    ///   [`Desk::blinders_shown`];
    /// - lit lamps decay over `blinder_decay_ms` with a small twinkle (± `blinder_twinkle`), never above
    ///   `gate.ceiling`.
    pub fn resolve_blinders(&mut self, rig: &mut RigState, gate: BlinderGate) {
        let req = self.blinder_req.take();
        let mut step = self.chase_next.take();
        // An impact with no flash left in the budget: after a second try, a running pattern spreads its
        // light over every lamp instead (the same total, so it is a hand-over).
        let mut spread = false;
        if let Some(r) = req.filter(|r| r.impact && !gate.granted) {
            self.all_denied += 1;
            spread = self.chase.is_some() && self.all_denied >= 2;
            if spread {
                step = Some(r.lamps);
                self.all_until = f64::NEG_INFINITY;
                self.all_at = self.blinder_time;
            }
        } else if req.is_some() {
            self.all_denied = 0;
        }
        let n = usize::from(rig.count).min(self.units.len());
        if !gate.enabled {
            for u in &mut self.units {
                u.blink = 0.0;
            }
            self.chase = None;
            self.all_until = f64::NEG_INFINITY;
        } else if let (true, Some(r)) = (gate.granted, req) {
            for (i, u) in self.units.iter_mut().enumerate().take(n) {
                if u.is_blinder() && r.lamps.contains(i) {
                    u.blink = u.blink.max(r.level.clamp(0.0, 1.0));
                }
            }
            if r.impact {
                self.all_until = f64::NEG_INFINITY;
                self.all_at = self.blinder_time;
            }
            // The light a pattern goes on with: after an impact, half the lamps stay up.
            self.chase =
                (self.chase_room.is_some() && self.play != BlinderPlay::Rest).then(|| Chase {
                    lamps: if r.impact {
                        self.beat_sets().0
                    } else {
                        r.lamps
                    },
                    level: r.level.min(gate.ceiling).clamp(0.0, 1.0),
                    at: self.blinder_time,
                    kept: self.blinder_time,
                });
        } else if let (Some(c), Some(next)) = (&mut self.chase, step) {
            // The light moves: same total, other lamps.
            let level = c.level * c.lamps.len() as f32 / next.len().max(1) as f32;
            let level = level.min(gate.ceiling).clamp(0.0, 1.0);
            for (i, u) in self.units.iter_mut().enumerate().take(n) {
                if next.contains(i) {
                    u.blink = level;
                } else if c.lamps.contains(i) {
                    u.blink = 0.0;
                }
            }
            *c = Chase {
                lamps: next,
                level,
                at: self.blinder_time,
                // Like any impact, the spread fades from the next frame on.
                kept: if spread {
                    f64::NEG_INFINITY
                } else {
                    self.blinder_time
                },
            };
            self.step_k += 1;
        }
        let ceiling = fin(gate.ceiling, 0.0, 1.0);
        let tw = self.cfg.blinder_twinkle.clamp(0.0, 0.15);
        // The shimmer steps at 40 Hz (fast, but not a flicker: ± a few percent of a small lamp).
        let q = (self.blinder_time * 40.0).floor().max(0.0) as u64;
        for (i, (u, fx)) in self
            .units
            .iter()
            .zip(rig.fixtures.iter_mut())
            .enumerate()
            .take(n)
        {
            if !u.is_blinder() {
                continue;
            }
            let shimmer = 1.0 + tw * (2.0 * util::unit(hash2(0xB11D + i as u64, q)) - 1.0);
            let level = match self.chase.filter(|c| c.lamps.contains(i)) {
                // Held lamps don't twinkle, and a run goes straight through the pre-drop dip.
                Some(c) => c.level * self.chase_scale(),
                None => u.blink * shimmer * self.blinder_scale,
            }
            .min(ceiling);
            fx.intensity = if gate.enabled && level >= DARK {
                fin(level, 0.0, 1.0)
            } else {
                0.0
            };
        }
    }

    fn chase_scale(&self) -> f32 {
        self.energy.clamp(0.0, 1.0)
    }

    /// Phase 15B: the unit vectors from the default camera to each blinder, in fixture order (how close
    /// two lamps look decides whether the FlashLimiter counts them as one spot).
    pub fn blinder_dirs(&self) -> Vec<Vec3> {
        let cam = osc_core::rig::Camera::default().position;
        let to = |p: Vec3| unit3([p[0] - cam[0], p[1] - cam[1], p[2] - cam[2]]);
        let lamps = self.units.iter().filter(|u| u.is_blinder());
        lamps.map(|u| to(u.spec.position)).collect()
    }

    /// Phase 15B: call before every [`Desk::update`] with the FlashLimiter's answer for each blinder (in
    /// [`Desk::blinder_dirs`] order): may a run step onto it now? Without this call the desk never runs
    /// the lamps in succession, because nothing would check the steps. `impact_ready`: every lamp has room
    /// for an impact now (if not, the desk waits up to `IMPACT_WAIT_S` for it).
    pub fn set_chase_room(&mut self, room: &[bool], impact_ready: bool) {
        self.impact_ready = impact_ready;
        let mut set = LampSet::default();
        let lamps = (0..self.units.len()).filter(|&i| self.units[i].is_blinder());
        for (i, _) in lamps.zip(room).filter(|(_, r)| **r) {
            set.insert(i);
        }
        self.chase_room = Some(set);
    }

    /// Phase 15B: what the FlashLimiter let through this frame. `ok` is false if it refused a lamp: then
    /// the run stops (its lamps fade) instead of asking again.
    pub fn blinders_shown(&mut self, rig: &RigState, ok: bool) {
        for (i, (u, fx)) in self.units.iter_mut().zip(&rig.fixtures).enumerate() {
            if !u.is_blinder() {
                continue;
            }
            if fx.intensity == 0.0 {
                u.blink = 0.0;
            }
            if let Some(c) = self.chase.as_mut().filter(|c| c.lamps.contains(i)) {
                c.level = c.level.min(fx.intensity / self.energy.clamp(1e-3, 1.0));
                u.blink = c.level;
            }
        }
        if !ok || self.chase.is_some_and(|c| c.level < 0.1) {
            self.chase = None;
        }
    }

    /// Phase 15B: what the blinders are playing (for the lab).
    pub fn blinder_play(&self) -> BlinderPlay {
        self.play
    }

    /// The two halves a beat pattern swings between (the smaller first): outer and inner pairs, left and
    /// right, or every other lamp, in turn from pattern to pattern.
    fn beat_sets(&self) -> (LampSet, LampSet) {
        let l = self.sorted(&[Group::Blinders]);
        let n = l.len();
        let (mut a, mut b) = (LampSet::default(), LampSet::default());
        for (k, &i) in l.iter().enumerate() {
            let left = match self.play_k % 3 {
                0 if n >= 4 => k.min(n - 1 - k) % 2 == 0,
                1 => k % 2 == 0,
                _ => k < n / 2,
            };
            if left { a.insert(i) } else { b.insert(i) }
        }
        if a.len() <= b.len() { (a, b) } else { (b, a) }
    }

    /// The order a run visits the lamps in: left to right, there and back, outside in, half to half,
    /// right to left, in turn from run to run.
    fn run_order(&self) -> Vec<usize> {
        let l = self.sorted(&[Group::Blinders]);
        let n = l.len();
        let mut o: Vec<usize> = (0..n).collect();
        match self.play_k % 5 {
            0 => {}
            1 => o.extend((1..n.saturating_sub(1)).rev()),
            2 => o.sort_by_key(|&k| (k.min(n - 1 - k), k)),
            3 => o.sort_by_key(|&k| (k % n.div_ceil(2), k)),
            _ => o.reverse(),
        }
        o.into_iter().map(|k| l[k]).collect()
    }

    /// Phase 15B: the lamps the pattern lights next, or `None` if no lamp has room (it holds).
    /// `slot`: the 8th of the bar this step falls on.
    fn next_lamps(&self, slot: usize) -> Option<LampSet> {
        let room = self.chase_room?;
        let now = self.chase.map(|c| c.lamps).unwrap_or_default();
        match self.play {
            BlinderPlay::Rest => None,
            BlinderPlay::Run => {
                let order = self.run_order();
                if now.len() > 1 {
                    // Coming from half the lamps: one of them stays.
                    return order
                        .iter()
                        .find(|&&i| now.contains(i))
                        .map(|&i| LampSet::one(i));
                }
                (0..order.len())
                    .map(|k| order[(self.step_k + k) % order.len()])
                    .find(|&i| room.contains(i) && !now.contains(i))
                    .map(LampSet::one)
            }
            BlinderPlay::Beat => {
                // The same slot of the bar lights the same half, so the bar repeats. The usual kick and
                // snare places (1, 2, the "and" of 3, 4) swing back and forth.
                const SWING: [bool; 8] = [true, false, false, true, true, true, false, false];
                let (a, b) = self.beat_sets();
                let (want, other) = if SWING[slot % 8] { (a, b) } else { (b, a) };
                let next = if want == now { other } else { want };
                (!next.is_empty() && next.within(&room)).then_some(next)
            }
        }
    }

    /// Phase 15B: whether a beat pattern steps on the grid here, with no hit: on the usual drum places of
    /// the bar (two-step in fast breakbeat music, else every beat), when nothing has stepped for a while but
    /// the drums are still going. It keeps the bar's shape when a kick or snare is buried in the mix.
    fn beat_fill(&self, beat_pos: f64, bpm: f32, eighth: bool, beat_s: f32, time: f64) -> bool {
        let slot = ((beat_pos * 2.0).floor() as i64).rem_euclid(8);
        let place = if bpm >= 150.0 {
            matches!(slot, 0 | 2 | 5 | 6)
        } else {
            slot % 2 == 0
        };
        self.locked
            && eighth
            && place
            && time - self.last_hit < f64::from(2.0 * beat_s)
            && self
                .chase
                .is_some_and(|c| time - c.at > f64::from(0.6 * beat_s))
    }

    /// Phase 15B: start and stop runs and beat patterns.
    fn blinder_phrase(
        &mut self,
        time: f64,
        beat_s: f32,
        f: &Feat,
        bass: f32,
        on: bool,
        quiet: bool,
    ) {
        let c = &self.cfg;
        let bar = self.bar_pos;
        let after_drop = time - self.all_at < f64::from(4.0 * 4.0 * beat_s);
        // The bass came back: worth playing along with at once.
        let bass_back = f.bass_slow > 1.25 * self.bass_ref;
        let playing = self.play == BlinderPlay::Beat;
        let bassy = bass >= c.blinder_beat_bass * if playing { 0.6 } else { 1.0 };
        // (Once on, a moment's calm doesn't cut a pattern short.)
        let calm_max = c.blinder_calm_max + if self.patterns_on { 0.15 } else { 0.0 };
        let on = on && self.calm < calm_max && (!quiet || after_drop);
        self.patterns_on = on;
        // The more they have played lately, the more it takes: a run has to stay special.
        let density = c.blinder_run_density * (0.9 + 0.4 * self.played);
        let (from, to) = self.play_span;
        match self.play {
            BlinderPlay::Run => {
                let hits = time - self.last_hit < f64::from(1.5 * beat_s);
                let busy = self.rush.goes_on(c.blinder_run_density) || bar < from + 1.5;
                if !(on && hits && busy && bar < to) {
                    self.play = BlinderPlay::Rest;
                    self.run_after = bar + 1.0;
                    // A run closes the phrase: a short rest before the groove's pattern comes back.
                    let rest = f64::from(c.blinder_rest_bars) * 0.5;
                    self.beat_after = self.beat_after.max(bar + rest);
                }
            }
            BlinderPlay::Beat if !(on && bar < to && (bassy || bar < from + 1.0)) => {
                self.play = BlinderPlay::Rest;
                self.beat_after = bar + f64::from(c.blinder_rest_bars);
            }
            _ => {}
        }
        if !on || self.play == BlinderPlay::Run {
            return;
        }
        if c.blinder_run_bars > 0 && bar >= self.run_after && self.rush.starts(density) {
            self.play = BlinderPlay::Run;
            self.play_span = (bar, bar + f64::from(c.blinder_run_bars));
        } else if self.play == BlinderPlay::Rest
            && c.blinder_beat_bars > 0
            && bassy
            && (after_drop || bar >= self.beat_after || bass_back)
        {
            self.play = BlinderPlay::Beat;
            self.play_span = (bar, bar + f64::from(c.blinder_beat_bars));
            // A run's single lamp can't become half the lamps without a new flash.
            self.chase = self.chase.filter(|c| c.lamps.len() > 1);
        } else {
            return;
        }
        self.play_k += 1;
        self.step_k = 0;
    }

    /// Advance to frame time `time` (stream seconds, monotonic) and return the rig to draw.
    /// - `state`: the latest MusicState.
    /// - `events`: the events due this frame (already scheduled by the Director).
    /// - `colors`: this frame's resolved colours (fixture colours come from these slots).
    /// - `edge_mode`: scale the show by `show.edge_intensity`.
    pub fn update(
        &mut self,
        time: f64,
        state: &MusicState,
        events: &[Event],
        colors: &SceneColors,
        edge_mode: bool,
    ) -> RigState {
        let time = if time.is_finite() {
            time
        } else {
            self.last_time.unwrap_or(0.0)
        };
        let first = self.last_time.is_none();
        let dt = match self.last_time {
            Some(t) => (time - t).clamp(0.0, 0.1) as f32,
            None => 1.0 / 60.0,
        };
        self.last_time = Some(self.last_time.map_or(time, |t| t.max(time)));
        let f = Feat::from(state);
        let c = self.cfg.clone();

        // ---- clocks
        let bpm = fin(state.tempo_bpm, 0.0, 400.0);
        self.locked = bpm > 30.0 && fin(state.tempo_conf, 0.0, 1.0) >= 0.35;
        let tactus_bps = if self.locked {
            bpm / 60.0
        } else {
            c.free_bpm.clamp(30.0, 300.0) / 60.0
        };
        let felt_bps = if self.locked && state.half_time {
            tactus_bps * 0.5
        } else {
            tactus_bps
        };
        let beat_s = 1.0 / tactus_bps;
        let bar_before = self.bar_pos;
        if self.locked {
            let bf = bar_before.floor();
            let bp = f64::from(fin(state.bar_phase, 0.0, 0.999_999));
            let frac = self.bar_pos - bf;
            let mut nb = bf + bp;
            if bp + 0.5 < frac {
                nb += 1.0;
            }
            self.bar_pos = nb.max(self.bar_pos);
        } else {
            self.bar_pos += f64::from(dt * tactus_bps / 4.0);
        }
        let downbeat = self.bar_pos.floor() > bar_before.floor();
        let beat_pos = self.bar_pos * 4.0;
        let crossed = |div: f64| (beat_pos * div).floor() > (bar_before * 4.0 * div).floor();
        let (beat_x, step8_x) = (crossed(1.0), crossed(2.0));
        let beat_i = beat_pos.floor() as i64;

        // ---- glides and slow memories
        let g = 1.0 - decay(0.5, dt);
        self.movement += (fin(self.show.movement, 0.0, 1.5) - self.movement) * g;
        self.energy += (fin(self.show.energy, 0.0, 1.5) - self.energy) * g;
        self.nov_mean +=
            (fin(state.novelty.value, 0.0, 1.0) - self.nov_mean) * (1.0 - decay(20.0, dt));
        let novelty = (self.nov_mean * 2.5).clamp(0.0, 1.0);
        for s in &mut self.streams {
            *s *= decay(2.0, dt);
        }
        self.kick_imp *= decay(0.15, dt);
        self.puff *= decay(c.puff_decay_s.max(0.05), dt);
        for u in &mut self.units {
            u.tint_age += dt;
            u.hold_t = 0.0;
        }

        // ---- section tracking
        if state.section == self.section {
            self.pending_section = None;
        } else if state.section == Section::Drop {
            self.drop_pending = true;
        } else {
            self.pending_section = Some(state.section);
        }

        // ---- events
        self.music_section = state.section;
        let mut hits = Hits::default();
        let mut tints: [Option<Rgb>; 2] = [None; 2];
        // Phase 14G: blinder cues from this frame's hits (the strongest wins), and fills.
        let mut cue: Option<BlinderCue> = None;
        let mut offer = |c: BlinderCue| {
            if cue.is_none_or(|o| c.rank() > o.rank()) {
                cue = Some(c);
            }
        };
        self.rush.step(dt);
        // Phase 15B: a hit a beat pattern answers.
        let mut beat_hit = false;
        let busy_prev =
            (0.5 * (self.active_streams() as f32 / 3.0).min(1.0) + 0.5 * f.jitter).clamp(0.0, 1.0);
        for e in events {
            let s = fin(e.strength, 0.0, 1.0);
            if matches!(
                e.kind,
                EventKind::Kick
                    | EventKind::Snare
                    | EventKind::Hat
                    | EventKind::Onset
                    | EventKind::PatternHit { .. }
            ) {
                self.last_hit = time;
                hits.any = true;
            }
            let w = Rush::weight(&e.kind, s);
            if w > 0.0 {
                self.rush.hit(w, time);
            }
            beat_hit |= match e.kind {
                EventKind::Kick | EventKind::Snare | EventKind::Onset => s >= 0.3,
                EventKind::PatternHit { stream } => stream < 2,
                _ => false,
            };
            let seed = hash2(e.time.to_bits(), u64::from(s.to_bits()));
            match e.kind {
                EventKind::Kick => {
                    hits.kick = Some(hits.kick.unwrap_or(0.0).max(s));
                    tints[0] = self.tints.color_for(e).or(tints[0]);
                }
                EventKind::Snare => {
                    hits.snare = Some(hits.snare.unwrap_or(0.0).max(s));
                    tints[1] = self.tints.color_for(e).or(tints[1]);
                    if s >= c.blinder_accent {
                        offer(BlinderCue::Pair {
                            seed,
                            level: c.blinder_level,
                        });
                    } else if s < 0.35 && busy_prev >= 0.5 {
                        // A ghost snare in a busy passage.
                        offer(BlinderCue::Single {
                            seed,
                            level: c.blinder_level * (0.55 + 0.45 * s),
                        });
                    }
                }
                EventKind::Hat | EventKind::Onset if s >= c.blinder_accent && busy_prev >= 0.5 => {
                    offer(BlinderCue::Single {
                        seed,
                        level: c.blinder_level * (0.6 + 0.4 * s),
                    });
                }
                EventKind::PatternHit { stream } if stream != 0 && s >= c.blinder_accent => {
                    offer(BlinderCue::Single {
                        seed,
                        level: c.blinder_level * (0.6 + 0.4 * s),
                    });
                }
                EventKind::Motif { id } => offer(BlinderCue::Pair {
                    seed: hash2(0x3071F, u64::from(id)),
                    level: c.blinder_level,
                }),
                EventKind::SubReturn | EventKind::DropStart
                    if !e.time.is_finite() || time - e.time < 1.0 =>
                {
                    offer(BlinderCue::All);
                }
                _ => {}
            }
            self.event(e, time, tactus_bps);
        }

        // ---- choreography
        let in_drop_hold = self.section == Section::Drop && self.look_bars < c.drop_hold_bars;
        if self.drop_pending && in_drop_hold {
            self.drop_pending = false;
            if self.pending_section == Some(Section::Drop) {
                self.pending_section = None;
            }
        }
        let mut drop_now = false;
        if self.drop_pending {
            let ph = self.bar_pos.fract();
            if downbeat || !self.locked || ph < 0.08 {
                self.drop_pending = false;
                self.pending_section = None;
                self.section = Section::Drop;
                self.new_look(true, novelty);
                // The drop lands: everything converges on the downbeat, then fans out.
                self.impact = Some(time);
                self.impact_counted = 0;
                self.surge();
                drop_now = true;
            }
        }
        if downbeat {
            self.look_bars += 1;
            let hold = if self.section == Section::Drop {
                c.drop_hold_bars
            } else {
                c.section_hold_bars
            };
            if self.pending_section == Some(self.section) {
                self.pending_section = None;
            }
            if self.pending_section.is_some() && self.look_bars >= hold {
                self.section = self.pending_section.take().unwrap_or(self.section);
                self.new_look(true, novelty);
            } else if self.look_bars >= self.look_len {
                self.new_look(false, novelty);
            }
        }
        if self.sweep.is_some_and(|s| time - s.start > SWEEP_TIMEOUT_S) {
            self.sweep = None;
        }

        // ---- Phase 14E: calm, drive, density budget, pre-drop dip, colour phrase
        let streams_now = self.active_streams() as f32;
        let busy = (0.5 * (streams_now / 3.0).min(1.0) + 0.5 * f.jitter).clamp(0.0, 1.0);
        let fast = ((felt_bps * 60.0 - 110.0) / 50.0).clamp(0.0, 1.0);
        let raw = f.flow * (1.0 - f.harsh) * (1.0 - 0.5 * busy) * (1.0 - 0.5 * fast);
        let calm_t = ((raw - 0.06) / 0.15).clamp(0.0, 1.0);
        if first {
            self.calm = calm_t;
        }
        self.calm += (calm_t - self.calm) * (1.0 - decay(3.0, dt));
        let calm = self.calm;
        let surging = self.bar_pos < self.surge_until;
        let building = self.section != Section::Drop
            && state.section != Section::Drop
            && !surging
            && (self.section == Section::BuildUp
                || state.section == Section::BuildUp
                || f.tension >= c.dip_tension);
        let sd = |k: Section| fin(c.section_drive[k as usize], 0.0, 1.0);
        let quiet = |k: Section| matches!(k, Section::Intro | Section::Breakdown | Section::Outro);
        let drive_section = if quiet(state.section) && !surging {
            state.section
        } else {
            self.section
        };
        let mut drive = sd(drive_section);
        if matches!(
            drive_section,
            Section::Intro | Section::Groove | Section::Breakdown | Section::Outro
        ) {
            drive += c.loud_drive * f.loud;
        }
        if building {
            drive = drive.max(sd(Section::BuildUp)) + c.tension_drive * f.tension;
        }
        drive = drive.clamp(0.0, 1.0) * (1.0 - c.calm_cut.clamp(0.0, 1.0) * calm);
        if surging {
            drive = drive.max(1.0 - 0.35 * calm);
        }
        let tc = if drive > self.drive { 0.4 } else { 1.2 };
        self.drive += (drive - self.drive) * (1.0 - decay(tc, dt));
        if first {
            self.drive = drive.max(1e-3);
        }
        let n_units = self.units.len() as f32;
        // Phase 14F: the budget caps how many fixtures one hit may light.
        self.budget = (budget_share(&c.budget_curve, self.drive) * n_units)
            .max(c.budget_min.clamp(0.0, 4.0).max(1.0))
            .min(n_units);
        let dip_t = if building && c.dip_beats > 0.0 {
            let beats_left = (1.0 - self.bar_pos.fract()) as f32 * 4.0;
            let x = 1.0 - beats_left / c.dip_beats;
            let w = smooth01((f.tension - c.dip_tension) / 0.1);
            if x >= 0.0 {
                c.dip_depth.clamp(0.0, 1.0) * w * smooth01(x * 4.0)
            } else {
                0.0
            }
        } else {
            0.0
        };
        self.dip = if dip_t > self.dip {
            self.dip + (dip_t - self.dip) * (1.0 - decay(0.06, dt))
        } else {
            dip_t
        };
        let phrase = (self.bar_pos / f64::from(c.color_phrase_bars.max(1))).floor() as i64;
        if phrase != self.color_phrase {
            self.color_phrase = phrase;
            self.color_step = self.color_step.wrapping_add(1);
        }

        // ---- Phase 14F: the music is "on" when onsets are coming in; grid chases and moves need it.
        let music_on = !f.silent && self.streams.iter().any(|s| *s > 0.5);
        let pad_on = !f.silent && f.pad > 0.25;
        let (sec_level, sec_speed, sec_haze) = look::section_scales(self.section);
        let build = if building { f.tension } else { 0.0 };
        let look = self.look;
        let mv = self.movement.clamp(0.0, 1.5);

        // ---- laser move boundaries (beam moves on the beat grid)
        let mut every = i64::from(look.every_beats());
        if calm > 0.6 {
            every *= 2;
        }
        if build > 0.6 {
            every = (every / 2).max(1);
        }
        let boundary = beat_x && beat_i.rem_euclid(every) == 0 && beat_i != self.last_move_beat;
        // Lasers move at most every `laser_beats` (`laser_support_beats` when they only support the
        // heads), so a laser look still has dark between its moves.
        let laser_every = if look.lead == Lead::Heads {
            every.max(i64::from(c.laser_support_beats.max(1)))
        } else {
            every.max(i64::from(c.laser_beats.max(1)))
        };
        // A sheet takes a bar at least: it needs time to be seen, and to go dark again.
        let laser_every = if look.beam.is_sheet() {
            laser_every.max(4)
        } else {
            laser_every
        };
        let laser_boundary = boundary && beat_i.rem_euclid(laser_every) == 0;
        // Sheets of laser light belong to the breaks: they play as long as anything can be heard.
        let sheet_on = look.beam.is_sheet() && !f.silent && f.loud > 0.05;
        if boundary && (music_on || pad_on || sheet_on) {
            self.last_move_beat = beat_i;
            if laser_boundary {
                self.beam_k += 1;
                if self.look.lasers_active() && (music_on || sheet_on) {
                    self.count_beam_move();
                }
            }
        }
        // Phrases evolve the look: every 4 bars the focus point, the preset order and the mirror flip.
        let phrase4 = (self.look_bars / 4) as usize;
        let galvo_s = (c.galvo_move_beats.max(0.01) * beat_s).max(0.035);
        let ripple_s = c.ripple_beats.max(0.0) * beat_s;

        // ---- impact (sub return / drop): converge, then fan out
        let impact = self.impact.map(|t0| {
            let t = (time - t0).max(0.0) as f32;
            let conv = c.converge_beats.max(0.0) / felt_bps;
            let fan = c.fanout_beats.max(0.01) / felt_bps;
            if t < conv {
                1
            } else if t < conv + fan {
                2
            } else {
                0
            }
        });
        if impact == Some(0) {
            self.impact = None;
        }
        let impact = impact.unwrap_or(0);
        if impact > self.impact_counted {
            self.impact_counted = impact;
            self.beam_moves[if impact == 1 {
                BM_CONVERGE
            } else {
                BM_SEPARATE
            }] += 1;
        }

        // ---- Phase 14G: deliberate head moves, locked to the grid.
        // A move starts on an 8th-note grid point, lasts a whole number of 8ths (an eased move from rest),
        // and lands on the beat (`head_every` beats apart: every beat at most in drops, a bar or more in
        // grooves). Then the heads hold dead still until the next move. With no beat lock the moves follow
        // the hits instead. Impacts snap the heads at the hit.
        let edge = if edge_mode {
            c.edge_bias.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let build_tilt = 0.5 * (build * 4.0).floor() / 4.0;
        let step_s = 0.5 * beat_s;
        // Phase 14G-1b: a lit move every bar at most (the truss and the floor heads take turns, so each
        // group moves every other bar and holds lit in between).
        let section_min = 4;
        let head_every = if look.head == HeadMove::Sweep {
            8
        } else {
            every.max(section_min)
        };
        let base_steps = ((c.move_beats.max(0.02) * (1.0 + calm)) / 0.5)
            .ceil()
            .max(1.0) as i64;
        let vmax =
            c.head_max_speed.max(0.1) * (0.5 + 0.5 * sec_speed.min(1.0) + 0.5 * mv.min(1.0)) / 1.5;
        let steps_for = |targets: &[(usize, f32, f32, u8)], units: &[Unit]| -> i64 {
            let longest = targets
                .iter()
                .map(|m| {
                    let w = units[m.0].want;
                    (m.1 - w.0).abs().max((m.2 - w.1).abs())
                })
                .fold(0.0f32, f32::max);
            (1.5 * longest / (vmax.max(0.01) * step_s)).ceil() as i64
        };
        let heads_busy = self.units.iter().any(|u| u.busy(time));
        // Phase 14G-1b: moves in a groove, build or drop are *lit*: the moving group glows from the move's
        // start, through the landing, and holds lit for `head_hold_beats`, then fades.
        let lit_sections =
            |k: Section| matches!(k, Section::Groove | Section::Drop | Section::BuildUp);
        let lit_ok = music_on && lit_sections(self.section) && lit_sections(state.section);
        let lit = LitMove {
            ok: lit_ok,
            hold_s: f64::from(c.head_hold_beats.max(0.0) * beat_s),
            level: c.head_glow * sec_level,
            // A group of up to 6 always moves and lights whole (coordinated); bigger ones by mirrored pairs.
            cap: ((self.budget * c.head_lit_share.clamp(0.0, 1.0)).round() as usize).max(6),
        };
        // The converge snaps at the hit; the fan-out waits for the next grid point (or hit).
        let impact_due = impact != 2 || hits.any || (self.locked && step8_x);
        if impact != self.impact_moved && impact_due {
            self.impact_moved = impact;
            if impact > 0 {
                let targets = self.head_targets(self.head_k, impact, edge, build_tilt, phrase4);
                let n = if impact == 1 { 1 } else { base_steps };
                let n = n.max(steps_for(&targets, &self.units));
                // On a hit: now. On a grid point: exactly when it was (between frames).
                let at = if hits.any || !(self.locked && step8_x) {
                    time
                } else {
                    time - ((beat_pos * 2.0).fract()) * f64::from(step_s)
                };
                let mut moved = Vec::new();
                for (ui, p, t, _) in targets {
                    if self.units[ui].move_to(p, t, at, n as f32 * step_s) {
                        moved.push(ui);
                    }
                }
                // An impact is a featured hit: in a groove, build or drop its moves are lit too (for the
                // move only, no hold, so the rig doesn't stay up).
                let featured = LitMove { hold_s: 0.0, ..lit };
                self.light_move(self.head_k, &moved, &featured);
            }
        } else if impact == 0 && (music_on || pad_on) && !heads_busy {
            if self.locked {
                if step8_x {
                    // The 8th just crossed, and exactly when it was.
                    let j = (beat_pos * 2.0).floor() as i64;
                    let at = time - (beat_pos * 2.0 - j as f64) * f64::from(step_s);
                    let b0 = j.div_euclid(2).div_euclid(head_every) * head_every;
                    let land = if 2 * b0 > j { b0 } else { b0 + head_every };
                    if land != self.last_head_land {
                        let k = self.head_k + 1;
                        let targets = self.head_targets(k, 0, edge, build_tilt, phrase4);
                        let n = if look.head == HeadMove::Sweep {
                            head_every
                        } else {
                            base_steps.max(steps_for(&targets, &self.units))
                        }
                        .min(2 * head_every);
                        if j == 2 * land - n {
                            self.head_k = k;
                            self.last_head_land = land;
                            self.last_head_move = at;
                            let set = self.lit_set(k, &lit);
                            let mut moved = Vec::new();
                            for (ui, p, t, d) in targets {
                                if set.contains(&ui)
                                    && self.units[ui].move_to(
                                        p,
                                        t,
                                        at + f64::from(f32::from(d) * step_s),
                                        n as f32 * step_s,
                                    )
                                {
                                    moved.push(ui);
                                }
                            }
                            self.light_move(k, &moved, &lit);
                        }
                    }
                }
            } else if (hits.kick.is_some() || hits.snare.is_some())
                && time - self.last_head_move >= f64::from(head_every as f32 * beat_s) - 1e-3
            {
                // Free-running: the move starts on the hit.
                let k = self.head_k + 1;
                let targets = self.head_targets(k, 0, edge, build_tilt, phrase4);
                let n = base_steps
                    .max(steps_for(&targets, &self.units))
                    .min(2 * head_every);
                self.head_k = k;
                self.last_head_move = time;
                let set = self.lit_set(k, &lit);
                let mut moved = Vec::new();
                for (ui, p, t, d) in targets {
                    if set.contains(&ui)
                        && self.units[ui].move_to(
                            p,
                            t,
                            time + f64::from(f32::from(d) * step_s),
                            n as f32 * step_s,
                        )
                    {
                        moved.push(ui);
                    }
                }
                self.light_move(k, &moved, &lit);
            }
        }
        // Washes don't move (edge mode steers them out once); blinders face the camera.
        for u in &mut self.units {
            if u.is_wash() || u.is_blinder() {
                let s = u.spec;
                let p = if u.is_wash() {
                    s.home_pan + edge * 0.5 * u.outward()
                } else {
                    s.home_pan
                };
                u.aim(p, s.home_tilt, time, 0.0, 0.5);
            }
        }

        // ---- laser targets: projector axis + every beam
        let bass_now = {
            let low = |b: Band| fin(state.bands[b as usize].fast, 0.0, 1.0);
            low(Band::Sub).max(low(Band::Bass))
        };
        let beam_state = self.beam_k % 2;
        let n_beams = look.beam_count();
        let focus = FOCI[(usize::from(look.rotate) + phrase4) % FOCI.len()];
        let fan_spread = (0.45 + 0.05 * n_beams as f32) * (0.4 + 0.6 * mv.min(1.0));
        // The bass wave: the newest level enters in the middle and the older ones move outwards.
        self.trail_t += dt;
        while self.trail_t >= WAVE_STEP_S {
            self.trail_t -= WAVE_STEP_S;
            self.bass_trail.rotate_right(1);
            self.bass_trail[0] = bass_now;
        }
        for u in &mut self.units {
            if !u.is_laser() {
                continue;
            }
            let s = u.spec;
            let move_kind = if impact > 0 {
                BeamMove::Converge
            } else {
                look.beam
            };
            let (r0, _) = basis(dir_from(s.home_pan, s.home_tilt));
            let rx = if r0[0] < 0.0 { -1.0 } else { 1.0 };
            let truss = s.group == Group::TrussLasers;
            let home_t = s.home_tilt;
            let n = n_beams.min(MAX_BEAMS);
            if n != u.nbeams {
                // New beams start on the axis (they split out of it).
                for i in u.nbeams.min(n)..n {
                    let (x, y) = (u.bx[0].value(), u.by[0].value());
                    u.bx[i].snap(x);
                    u.by[i].snap(y);
                    u.bwant[i] = (x, y);
                    u.bpend[i] = None;
                }
                u.nbeams = n;
            }
            let fan = |i: usize| -> f32 {
                if n > 1 {
                    (i as f32 / (n - 1) as f32 - 0.5) * fan_spread * rx
                } else {
                    0.0
                }
            };
            let mut axis = (s.home_pan, home_t);
            let mut beams = [(0.0f32, 0.0f32); MAX_BEAMS];
            let mut delays = [0.0f32; MAX_BEAMS];
            let mut shape = LaserShape::Beams;
            let mut dur = galvo_s;
            match move_kind {
                BeamMove::Converge => {
                    let separate = if impact > 0 {
                        impact == 2
                    } else {
                        beam_state == 1
                    };
                    if separate {
                        for (i, b) in beams.iter_mut().enumerate().take(n) {
                            *b = (fan(i) * 1.2, 0.0);
                        }
                    } else {
                        let at = if impact > 0 { CONVERGE_AT } else { focus };
                        let (p, t) = aim_at(s.position, at);
                        axis = (s.home_pan + wrap_pi(p - s.home_pan), t);
                    }
                }
                BeamMove::Split => {
                    if beam_state == 1 {
                        for (i, b) in beams.iter_mut().enumerate().take(n) {
                            *b = (fan(i), 0.0);
                        }
                        dur = galvo_s * 1.5;
                    }
                }
                BeamMove::Cross => {
                    let w = if s.side < 0.0 { -1.0 } else { 1.0 };
                    let k = if beam_state == 0 { -0.45 } else { 0.4 };
                    axis = (
                        s.home_pan + k * w,
                        home_t + if truss { -0.15 } else { -0.1 },
                    );
                    for (i, b) in beams.iter_mut().enumerate().take(n) {
                        *b = (fan(i) * 0.35, 0.0);
                    }
                }
                BeamMove::Scan => {
                    let dir = if beam_state == 0 { 1.0 } else { -1.0 };
                    for (i, b) in beams.iter_mut().enumerate().take(n) {
                        *b = (0.45 * dir * rx + fan(i) * 0.4, 0.0);
                        // The leading beam goes first, the rest follow a lag each.
                        let order = if dir * rx > 0.0 { n - 1 - i } else { i };
                        delays[i] = order as f32 * ripple_s;
                    }
                    dur = galvo_s * 2.0;
                }
                BeamMove::Chase | BeamMove::Fan => {
                    let k = if move_kind == BeamMove::Chase {
                        1.6
                    } else {
                        1.0
                    };
                    for (i, b) in beams.iter_mut().enumerate().take(n) {
                        *b = (fan(i) * k, 0.0);
                    }
                }
                BeamMove::Scissor => {
                    let flip = if beam_state == 0 { 1.0 } else { -1.0 };
                    for (i, b) in beams.iter_mut().enumerate().take(n) {
                        let up = if i % 2 == 0 { flip } else { -flip };
                        *b = (fan(i) * 1.2, 0.2 * up * (0.4 + 0.6 * mv.min(1.0)));
                    }
                    dur = galvo_s * 2.0;
                }
                BeamMove::Roll => {
                    // Mirrored left and right; eight steps make a full turn.
                    let dir = if s.side < 0.0 { -1.0 } else { 1.0 };
                    let a = dir * (self.beam_k % 8) as f32 * TAU / 8.0;
                    for (i, b) in beams.iter_mut().enumerate().take(n) {
                        *b = (fan(i) * a.cos(), fan(i) * a.sin());
                    }
                    dur = galvo_s * 2.0;
                }
                BeamMove::Liquid | BeamMove::Wave => {
                    shape = if move_kind == BeamMove::Wave {
                        LaserShape::Wave
                    } else {
                        LaserShape::Sheet
                    };
                    // Tilted off the eye line, so the sheet is seen from below (truss) or above (floor).
                    axis = (s.home_pan, home_t + if truss { -0.1 } else { 0.12 });
                }
                BeamMove::Tunnel => {
                    // Aimed across the stage and up into the haze, so the cone is seen from the side
                    // (end-on it would read as a flat starburst).
                    shape = LaserShape::Tunnel;
                    let w = if s.side < 0.0 { 1.0 } else { -1.0 };
                    let (p, t) = aim_at(s.position, [w * 1.6, 0.9, -1.4]);
                    axis = (s.home_pan + wrap_pi(p - s.home_pan), t);
                }
            }
            if edge > 0.0 {
                axis.0 += edge * 0.5 * u.outward();
            }
            u.aim(axis.0, axis.1, time, 0.0, galvo_s);
            for (i, (b, delay)) in beams.iter().zip(&delays).enumerate().take(n) {
                u.aim_beam(i, b.0, b.1, time, *delay, dur);
            }
            if shape != u.shape {
                u.fade -= dt / SHAPE_FADE_S;
                if u.fade <= 0.0 {
                    u.fade = 0.0;
                    u.shape = shape;
                }
            } else {
                u.fade = (u.fade + dt / SHAPE_FADE_S).min(1.0);
            }
            // Tunnel: the cone opens and closes with the bass (and a kick), and rolls slowly one way.
            let tunnel = 0.08 + c.tunnel_spread * f.bass_slow + self.kick_imp;
            u.spread
                .step(tunnel.clamp(0.05, 1.4), TAU * c.galvo_hz.max(0.1), dt);
            if u.shape == LaserShape::Tunnel {
                let dir = if s.gi % 2 == 0 { 1.0 } else { -1.0 };
                u.rotation = (u.rotation + 0.5 * dir * mv * dt).rem_euclid(TAU);
            }
            u.mask = u32::MAX;
        }

        // ---- dimmers: which hits light what. Phase 14G: every change lands on a hit frame (like Classic),
        // so the light is on the frame of the sound: chases step on hits (one step per grid slot), laser
        // moves and downbeat lifts are armed on the grid and fire on the next hit. Lasers in a laser look
        // are lit by their own beam moves (and the tunnel by the kicks), not by the drum pattern.
        let lead = if look.lead == Lead::Heads {
            self.lead_members()
        } else {
            Vec::new()
        };
        let laser_lead = self.lead_members();
        let nl = lead.len();
        let pairs = nl.div_ceil(2);
        let pair = |k: usize| -> Vec<usize> {
            // Mirror pair k counted from the centre.
            let k = k % pairs.max(1);
            let (a, b) = (pairs - 1 - k, nl - pairs + k);
            if a == b {
                vec![lead[a]]
            } else {
                vec![lead[a], lead[b]]
            }
        };
        let floor_heads = self.sorted(&[Group::FloorHeads]);
        let floor_pair = |k: usize| -> Vec<usize> {
            let n = floor_heads.len();
            let np = n.div_ceil(2);
            if np == 0 {
                return Vec::new();
            }
            let k = k % np;
            let (a, b) = (np - 1 - k, n - np + k);
            if a == b {
                vec![floor_heads[a]]
            } else {
                vec![floor_heads[a], floor_heads[b]]
            }
        };
        let kick_amt = |s: f32| c.kick_push * (0.6 + 0.4 * s) * sec_level;
        let snare_amt = |s: f32| c.snare_push * (0.6 + 0.4 * s) * sec_level;
        if let Some(s) = hits.kick {
            self.hit_k += 1;
            if look.dim == DimPattern::Bump && nl > 0 {
                let m = pair(0);
                self.bump_some(&m, kick_amt(s), tints[0]);
            }
            // Backbeat looks: the snare lights the truss, the kick answers from the floor heads.
            if look.lead == Lead::Heads && look.dim == DimPattern::Backbeat {
                let m = floor_pair(self.hit_k as usize + usize::from(look.rotate));
                self.bump_some(&m, kick_amt(s), tints[0]);
            }
            match look.support {
                Support::Heads if !floor_heads.is_empty() => {
                    let m = floor_pair(self.hit_k as usize + usize::from(look.rotate));
                    self.bump_some(&m, kick_amt(s), tints[0]);
                }
                Support::Heads => {
                    let heads = self.sorted(&[Group::Heads, Group::NearHeads, Group::SideHeads]);
                    let np = heads.len().div_ceil(2);
                    if np > 0 {
                        let k = (self.hit_k as usize + usize::from(look.rotate)) % np;
                        let m = [heads[np - 1 - k], heads[heads.len() - np + k]];
                        self.bump_some(&m, kick_amt(s), tints[0]);
                    }
                }
                Support::Lasers if look.beam == BeamMove::Tunnel => {
                    let m = self.sorted(&[Group::FloorLasers, Group::TrussLasers]);
                    self.bump_some(&m, kick_amt(s), tints[0]);
                }
                _ => {}
            }
            if look.lead != Lead::Heads && look.beam == BeamMove::Tunnel {
                self.bump_some(&laser_lead, kick_amt(s), tints[0]);
            }
        }
        if let Some(s) = hits.snare {
            match look.dim {
                DimPattern::Bump if nl > 0 => {
                    let m = pair(pairs.saturating_sub(1) + (self.hit_k as usize % 2));
                    self.bump_some(&m, snare_amt(s), tints[1]);
                }
                DimPattern::Backbeat => self.bump_some(&lead, snare_amt(s), tints[1]),
                _ => {}
            }
        }
        // Chases step on the hits (only while the music plays), one step per 8th / 16th slot.
        if music_on && nl > 0 && hits.any {
            let fast16 = look.dim == DimPattern::Chase16 || (build > 0.5 && self.drive > 0.3);
            let per_beat = if self.drive < 0.15 {
                1.0
            } else if fast16 {
                4.0
            } else {
                2.0
            };
            let slot = (beat_pos * per_beat).round() as i64;
            let chase = matches!(
                look.dim,
                DimPattern::Chase8 | DimPattern::Chase16 | DimPattern::PairChase
            );
            if chase && slot != self.chase_slot {
                self.chase_slot = slot;
                self.chase_k += 1;
                let step = self.chase_k;
                let amt = 0.9 * sec_level;
                if look.dim == DimPattern::PairChase {
                    // Outside in, and back.
                    let k = pingpong(step, pairs);
                    let m = pair(pairs - 1 - k);
                    for i in m {
                        self.units[i].hit(amt, None, time);
                    }
                } else {
                    let k = pingpong(step + u64::from(look.rotate), nl);
                    let i = if look.rotate % 2 == 1 { nl - 1 - k } else { k };
                    self.units[lead[i]].hit(amt, None, time);
                }
            }
        }
        // A single sustained beam (breakdowns, intros): one fixture held, lifted on the first hit of each bar.
        // (Not a laser sheet: those rest between their moves.)
        let (ll, nll) = (&laser_lead, laser_lead.len());
        if downbeat {
            self.single_arm = time + f64::from(0.5 * beat_s);
        }
        let sheets_lead = look.lead != Lead::Heads && look.beam.is_sheet();
        if look.dim == DimPattern::Single
            && !sheets_lead
            && nll > 0
            && (music_on || pad_on)
            && impact == 0
        {
            let i = ll[(nll / 2 + usize::from(look.rotate % 2)).min(nll - 1)];
            let lift = hits.any && time <= self.single_arm;
            let u = &mut self.units[i];
            u.hold_t = u.hold_t.max((0.45 + 0.45 * f.pad) * sec_level);
            if lift {
                self.single_arm = f64::NEG_INFINITY;
                u.hit(0.95 * sec_level, None, time);
            }
        }
        // A quiet break inside the music (no onset for a bar, but some within the last 16, still audible)
        // never leaves a dead stage: after a bar with nothing lit, one lead fixture holds a low beam.
        let since_hit = time - self.last_hit;
        let in_break = since_hit > f64::from(4.0 * beat_s) && since_hit < f64::from(64.0 * beat_s);
        if nll > 0
            && in_break
            && !f.silent
            && f.loud > 0.05
            && time - self.last_lit > f64::from(4.0 * beat_s)
        {
            let i = ll[(nll / 2).min(nll - 1)];
            self.units[i].hold_t = self.units[i].hold_t.max(0.35 * sec_level);
        }
        // Laser moves: a move boundary arms the lasers; the next hit snaps them on; they hold through
        // the move, then decay.
        if laser_boundary && (music_on || sheet_on) {
            self.laser_arm = time + f64::from(0.5 * beat_s);
        }
        if look.lasers_active() {
            let lasers: Vec<usize> = match (look.lead, look.support) {
                (Lead::Heads, _) | (_, Support::Lasers) => {
                    self.sorted(&[Group::FloorLasers, Group::TrussLasers])
                }
                _ => laser_lead.clone(),
            };
            // With every laser leading, the floor and the truss lasers take turns every two moves.
            let turn = (self.beam_k / 2) % 2;
            // (In builds and drops they fire together.)
            let together = matches!(self.section, Section::BuildUp | Section::Drop);
            let takes_turn = |g: Group| {
                look.lead != Lead::Lasers || together || (g == Group::FloorLasers) == (turn == 0)
            };
            let sheet = look.beam.is_sheet() && impact == 0;
            let hold_s = if sheet {
                // A sheet of light holds for its share of the time between moves, then rests.
                c.laser_sheet_share.clamp(0.0, 1.0) * laser_every as f32 * beat_s
            } else {
                galvo_s * 2.0 + c.hold_beats.max(0.0) * beat_s
            };
            // In a break with no drums the sheets come up by themselves.
            let swell =
                sheet && laser_boundary && sheet_on && time - self.last_hit > f64::from(beat_s);
            let chase = look.beam == BeamMove::Chase && impact == 0;
            let fire = hits.any && time <= self.laser_arm && (music_on || sheet_on);
            if fire {
                self.laser_arm = f64::NEG_INFINITY;
            }
            // The beam chase runs across every beam of the projectors, left to right, one beam (or a
            // mirrored pair) per hit, at most one step per 16th: only the projector holding the current
            // beam is lit.
            if chase && hits.any {
                let slot = (beat_pos * 4.0).round() as i64;
                if slot != self.beam_chase_slot {
                    self.beam_chase_slot = slot;
                    self.beam_chase_k += 1;
                }
            }
            let total = lasers.len() * n_beams;
            let (ca, cb) = if total > 0 {
                let a = pingpong(self.beam_chase_k, total);
                (
                    a,
                    if look.rotate % 2 == 1 {
                        total - 1 - a
                    } else {
                        a
                    },
                )
            } else {
                (0, 0)
            };
            for (k, &i) in lasers.iter().enumerate() {
                let u = &mut self.units[i];
                if chase {
                    let bit = |x: usize| {
                        if x / n_beams == k {
                            1u32 << (x % n_beams)
                        } else {
                            0
                        }
                    };
                    u.mask = bit(ca) | bit(cb);
                    if music_on && u.mask != 0 {
                        u.hold_t = u.hold_t.max(0.9 * sec_level);
                    }
                    continue;
                }
                if fire && look.beam != BeamMove::Tunnel && takes_turn(u.spec.group) {
                    u.bump(0.95 * sec_level, None);
                    u.lit_until = time + f64::from(hold_s);
                }
                if swell && takes_turn(u.spec.group) {
                    u.lit_until = time + f64::from(hold_s);
                }
                if time < u.lit_until {
                    let level = if sheet { 0.65 } else { 0.8 };
                    u.hold_t = u.hold_t.max(level * sec_level);
                }
            }
        }
        // A dim static wash accent.
        if look.support == Support::Wash && (music_on || pad_on) {
            let w = self.sorted(&[Group::Washes]);
            if let Some(&i) = w.get(usize::from(look.rotate) % w.len().max(1)) {
                self.units[i].hold_t = self.units[i].hold_t.max(0.3);
            }
        }
        // Drops: short full-rig hits on the first hit of each bar and on the backbeat.
        if surging && !drop_now {
            // The downbeat, and the first snare in the second half of the bar (the backbeat).
            let half = self.bar_pos.fract() >= 0.45;
            if downbeat {
                self.backbeat_done = false;
                if music_on {
                    self.surge_arm = time + f64::from(0.5 * beat_s);
                }
            }
            let down = hits.any && time <= self.surge_arm;
            if down {
                self.surge_arm = f64::NEG_INFINITY;
            }
            let back = hits.snare.is_some() && half && !self.backbeat_done;
            if back {
                self.backbeat_done = true;
            }
            if down || back {
                for u in &mut self.units {
                    u.bump(1.0, None);
                }
            }
        }
        if drop_now {
            for u in &mut self.units {
                u.bump(1.0, None);
            }
        }

        // ---- Phase 14G: blinders (the old twinkly straight-on spotlights). The desk only *asks*: the
        // Director grants each flash onset from the FlashLimiter's rules (`resolve_blinders`).
        self.blinder_req = None;
        self.chase_next = None;
        self.blinder_time = time;
        let blinders = self.sorted(&[Group::Blinders]);
        let nb = blinders.len();
        if nb > 0 {
            // The drop: every lamp on its first hit, unless its event already flashed them.
            let limited = self.chase_room.is_some();
            let since_all = time - self.all_at;
            if drop_now && (!limited || since_all > f64::from(4.5 * beat_s)) {
                self.blinder_arm = time + f64::from(0.5 * beat_s);
            }
            if hits.any && time <= self.blinder_arm {
                self.blinder_arm = f64::NEG_INFINITY;
                cue = Some(BlinderCue::All);
            }
            // An impact is one flash, however many events report it. If its frame has no permit left (the
            // strobe just took one), it asks again for a moment.
            if limited {
                if cue == Some(BlinderCue::All) && since_all > 0.5 {
                    self.all_denied = 0;
                    self.all_until = time + IMPACT_WAIT_S;
                }
                if time <= self.all_until {
                    cue = Some(BlinderCue::All);
                } else if cue == Some(BlinderCue::All) {
                    cue = None;
                }
            }
            // Calm music and quiet sections flash rarely; dnb drops stay lively.
            let slow = c.blinder_calm_slow.max(0.0);
            let quiet_sec = matches!(
                state.section,
                Section::Intro | Section::Breakdown | Section::Outro
            );
            let gap = c.blinder_gap_ms.max(0.0) / 1000.0
                * (1.0 + slow * calm)
                * (1.0 + slow * (0.7 - self.drive).max(0.0))
                * if quiet_sec { 1.0 + slow } else { 1.0 };
            let gap_ok = time - self.blinder_last >= f64::from(gap);
            let lively = self.drive >= c.blinder_min_drive && music_on;

            // Phase 15B: runs and beat patterns.
            let low = |b: Band| fin(state.bands[b as usize].fast, 0.0, 1.5);
            let bass = f.bass_slow.max(0.5 * (low(Band::Sub) + low(Band::Bass)));
            let impact = cue == Some(BlinderCue::All);
            if limited && nb >= 2 {
                self.blinder_phrase(time, beat_s, &f, bass, lively || impact, quiet_sec);
                if impact && self.play == BlinderPlay::Run {
                    // The drop ends the run; the bassline's pattern takes over.
                    self.play = BlinderPlay::Rest;
                    self.run_after = self.bar_pos + 1.0;
                }
                if impact
                    && self.play == BlinderPlay::Rest
                    && bass >= c.blinder_beat_bass
                    && calm < c.blinder_calm_max
                    && c.blinder_beat_bars > 0
                {
                    self.play = BlinderPlay::Beat;
                    self.play_span = (self.bar_pos, self.bar_pos + f64::from(c.blinder_beat_bars));
                    self.play_k += 1;
                }
            }
            if std::env::var("BDBG").is_ok()
                && ((time * 4.0).floor() != ((time - f64::from(dt)) * 4.0).floor())
            {
                eprintln!(
                    "{time:.2} {:?} fast {:.1} usual {:.1} calm {:.2} drive {:.2} bass {:.2}/{:.2} ref {:.2} bar {:.1} run_after {:.1} beat_after {:.1} sec {:?} ev {}",
                    self.play,
                    self.rush.fast,
                    self.rush.usual(),
                    calm,
                    self.drive,
                    bass,
                    f.bass_slow,
                    self.bass_ref,
                    self.bar_pos,
                    self.run_after,
                    self.beat_after,
                    state.section,
                    music_on
                );
            }
            let playing = f32::from(u8::from(self.play != BlinderPlay::Rest));
            self.played += (playing - self.played) * (1.0 - decay(16.0, dt));
            self.bass_ref += (f.bass_slow - self.bass_ref) * (1.0 - decay(6.0, dt));
            let hold = f64::from(c.blinder_hold_ms.max(0.0) / 1000.0);
            if (self.play == BlinderPlay::Rest && !impact)
                || self.chase.is_some_and(|c| time - c.kept > hold)
            {
                self.chase = None;
            }
            // Runs step on every hit and, while the hits keep coming, on the 8ths (16ths in slow music).
            let div = if tactus_bps * 2.0 >= 3.6 { 2.0 } else { 4.0 };
            let (due, min_gap) = match self.play {
                BlinderPlay::Rest => (false, 0.0),
                BlinderPlay::Run => (
                    hits.any || (self.locked && crossed(div)),
                    0.45 * beat_s / div as f32,
                ),
                BlinderPlay::Beat => (
                    beat_hit || self.beat_fill(beat_pos, bpm, crossed(2.0), beat_s, time),
                    0.4 * beat_s,
                ),
            };
            let due = due && self.chase.is_none_or(|c| time - c.at >= f64::from(min_gap));
            let slot = (self.bar_pos.fract() * 8.0).round() as usize % 8;

            let mut lamps = LampSet::default();
            let mut level = 0.0f32;
            if impact && limited && !self.impact_ready && time + 0.02 < self.all_until {
                // Wait for the strobe of this drop, or for a lamp's window to clear.
            } else if impact {
                blinders.iter().for_each(|&i| lamps.insert(i));
                level = 1.0;
            } else if self.chase.is_some() {
                if due {
                    self.chase_next = self.next_lamps(slot);
                    if let Some(c) = &mut self.chase {
                        c.kept = time;
                    }
                }
            } else if self.play != BlinderPlay::Rest {
                if let (true, Some(next)) = (due && hits.any, self.next_lamps(slot)) {
                    lamps = next;
                    level = c.blinder_level;
                    if self.play == BlinderPlay::Beat {
                        // Halves of an odd row: level them so both give the same light.
                        level *= self.beat_sets().0.len() as f32 / next.len() as f32;
                    }
                }
            } else if gap_ok && lively && !(limited && self.patterns_on) {
                // Single accents, where no patterns play (they would use up the flash a run starts with).
                match cue {
                    Some(BlinderCue::Pair { seed, level: l }) => {
                        let np = nb.div_ceil(2);
                        let k = (seed % np as u64) as usize;
                        lamps.insert(blinders[np - 1 - k]);
                        lamps.insert(blinders[nb - np + k]);
                        level = l;
                    }
                    Some(BlinderCue::Single { seed, level: l }) => {
                        lamps.insert(blinders[(seed % nb as u64) as usize]);
                        level = l;
                    }
                    _ => {}
                }
            }
            // Don't spend a flash on lamps that had their share of onsets.
            let room = impact || self.chase_room.is_none_or(|r| lamps.within(&r));
            if !lamps.is_empty() && level > DARK && room {
                self.blinder_last = time;
                self.blinder_req = Some(BlinderRequest {
                    lamps,
                    level: level.clamp(0.0, 1.0),
                    impact,
                });
            }
        }

        // ---- physics and dimmer integration
        let bump_tau = c.push_decay_ms.max(1.0) / 1000.0 * (1.0 + calm);
        let wash_tau = c.wash_release_ms.max(1.0) / 1000.0;
        let galvo_w = TAU * c.galvo_hz.max(0.05);
        // Phase 14G: a sustained hold only *starts* on a hit (or after a beat with none: breaks, pads).
        let quiet = time - self.last_hit > f64::from(beat_s);
        let blink_tau = c.blinder_decay_ms.max(1.0) / 1000.0 / 3.0;
        let held = self.chase.map(|c| c.lamps).unwrap_or_default();
        for (i, u) in self.units.iter_mut().enumerate() {
            u.advance(time, dt);
            if u.hold < DARK && u.hold_t > 0.0 && !hits.any && !quiet {
                u.hold_t = 0.0;
            }
            // Lit moves: the glow fades up over ~70 ms (snaps on with a hit), and releases like a hold.
            let glow_t = if time >= u.glow_win.0 - 1e-6 && time < u.glow_win.1 {
                u.glow_lvl
            } else {
                0.0
            };
            u.glow = if glow_t > u.glow && hits.any {
                glow_t
            } else {
                dimmer(
                    u.glow,
                    glow_t,
                    0.07,
                    c.dimmer_release_ms.max(1.0) / 1000.0 * (1.0 + calm),
                    dt,
                )
            };
            if u.glow < DARK && glow_t == 0.0 {
                u.glow = 0.0;
            }
            if !held.contains(i) {
                u.blink *= decay(blink_tau, dt);
            }
            if u.blink < DARK {
                u.blink = 0.0;
            }
            let tau = if u.is_wash() && u.slow {
                wash_tau
            } else if u.is_laser() && look.beam == BeamMove::Tunnel {
                bump_tau * 1.6
            } else if u.is_laser() {
                // Lasers blank fast: even a faint laser draws a crisp line.
                bump_tau * 0.6
            } else {
                bump_tau
            };
            u.flash *= decay(tau, dt);
            if u.flash < DARK {
                u.flash = 0.0;
            }
            u.hold = dimmer(
                u.hold,
                u.hold_t,
                c.dimmer_attack_ms / 1000.0,
                c.dimmer_release_ms.max(1.0) / 1000.0 * (1.0 + calm),
                dt,
            );
            if u.hold < DARK && u.hold_t == 0.0 {
                u.hold = 0.0;
            }
            // Beam shape: flow → soft and wide, harshness → tight (only the cone, never the aim).
            let (bt_, st_) = if u.is_wash() {
                (0.7 + 0.15 * f.flow, 0.85)
            } else {
                (0.08 + 0.1 * f.flow - 0.03 * f.harsh, 0.15 + 0.5 * f.flow)
            };
            u.beam.step(bt_, galvo_w * 0.3, dt);
            u.soft.step(st_, galvo_w * 0.3, dt);
        }

        // ---- colour: the palette's show colours (Phase 14E), unless a custom preset sets the slots.
        let sat = 1.0 + 0.3 * f.harsh;
        let snap = std::mem::take(&mut self.snap_colors);
        let tint_hold = c.tint_hold_ms.max(0.0) / 1000.0;
        for u in &mut self.units {
            let s = u.spec;
            let slot_color = |slot: ElementSlot| colors.elements[slot as usize];
            let set = self.show.colors.get(self.palette);
            let ov = |slot: ElementSlot| self.overrides & slot.bit() != 0;
            let k = u64::from(self.color_step)
                + match self.color_mode {
                    ColorMode::Unison => 0,
                    ColorMode::Alternate => s.gi as u64,
                    ColorMode::Split => u64::from(s.side > 0.0),
                    ColorMode::Chase => s.gi as u64 + self.bar_pos.max(0.0) as u64,
                }
                + u64::from(
                    self.color_mode != ColorMode::Unison
                        && matches!(
                            s.group,
                            Group::TrussLasers
                                | Group::NearHeads
                                | Group::FloorHeads
                                | Group::Uplights
                        ),
                );
            let show_color = |v: &[[f32; 3]]| -> Option<Rgb> {
                (!v.is_empty()).then(|| v[(k % v.len() as u64) as usize])
            };
            let mut base = match s.group {
                Group::Blinders => {
                    if ov(ElementSlot::Blinders) {
                        slot_color(ElementSlot::Blinders)
                    } else if ov(ElementSlot::Spotlight) {
                        slot_color(ElementSlot::Spotlight)
                    } else {
                        c.blinder_color
                    }
                }
                Group::Heads | Group::NearHeads | Group::FloorHeads | Group::SideHeads => {
                    let flip =
                        matches!(s.group, Group::NearHeads | Group::FloorHeads) ^ look.color_swap;
                    let (a, b) = if (s.gi % 2 == 0) ^ flip {
                        (ElementSlot::SpotBeam, ElementSlot::Spotlight)
                    } else {
                        (ElementSlot::Spotlight, ElementSlot::SpotBeam)
                    };
                    if ov(a) {
                        slot_color(a)
                    } else if ov(b) {
                        slot_color(b)
                    } else {
                        show_color(&set.heads).unwrap_or_else(|| slot_color(a))
                    }
                }
                Group::FloorLasers | Group::TrussLasers => {
                    let (a, b) = if s.group == Group::FloorLasers {
                        (ElementSlot::Lasers, ElementSlot::SplitLaser)
                    } else {
                        (ElementSlot::SplitLaser, ElementSlot::Lasers)
                    };
                    if ov(a) {
                        slot_color(a)
                    } else if ov(b) {
                        slot_color(b)
                    } else {
                        show_color(&set.lasers).unwrap_or_else(|| slot_color(a))
                    }
                }
                Group::Washes | Group::Uplights => {
                    if ov(ElementSlot::Accent) {
                        osc_core::color::mix_rgb(
                            slot_color(ElementSlot::Accent),
                            slot_color(ElementSlot::Background),
                            c.wash_background_mix.clamp(0.0, 1.0),
                        )
                    } else {
                        show_color(&set.washes).unwrap_or_else(|| slot_color(ElementSlot::Accent))
                    }
                }
            };
            if self.sweep.is_some() && ov(ElementSlot::Sweeps) && u.is_head() {
                base = osc_core::color::mix_rgb(base, slot_color(ElementSlot::Sweeps), 0.7);
            }
            let base = fin_rgb(base);
            if snap {
                u.color = base;
            } else {
                u.color = osc_core::color::mix_rgb(u.color, base, 1.0 - decay(0.12, dt));
            }
        }

        // ---- output
        let mut rig = RigState {
            style: self.show.style,
            fixtures: vec![Fixture::default(); self.units.len()],
            count: self.units.len() as u8, // `layout::build` keeps it within MAX_FIXTURES
            master: if edge_mode {
                fin(self.show.edge_intensity, 0.0, 1.0)
            } else {
                1.0
            },
            haze: Haze {
                density: (fin(self.show.fog, 0.0, 1.0) * sec_haze * (0.9 + 0.2 * f.flow))
                    .clamp(0.0, 1.0),
                drift: [
                    0.05 + 0.03 * (time as f32 * 0.05).sin(),
                    0.02 + 0.03 * f.flow,
                    0.01 * (time as f32 * 0.031).cos(),
                ],
                puff: self.puff.clamp(0.0, 1.0),
                seed: 0x14B,
            },
            ..RigState::default()
        };
        let energy = self.energy;
        self.blinder_scale = ((1.0 - self.dip) * energy).clamp(0.0, 1.0);
        let mut lit_any = false;
        let sheet_spread = 1.0 * (0.4 + 0.6 * mv.min(1.0));
        // One ripple every two beats, on the desk's own clock.
        let sheet_phase = (self.bar_pos * 2.0).fract() as f32;
        // Mirrored about the middle, gliding between samples. The bass lifts the sheet off its rest line.
        let glide = (self.trail_t / WAVE_STEP_S).clamp(0.0, 1.0);
        let wave: [f32; LASER_WAVE_LEN] = std::array::from_fn(|i| {
            let half = LASER_WAVE_LEN / 2;
            let k = if i < half { half - 1 - i } else { i - half };
            let newer = if k == 0 {
                bass_now
            } else {
                self.bass_trail[k - 1]
            };
            let v = self.bass_trail[k] + (newer - self.bass_trail[k]) * glide;
            (v * 1.6 - 0.6).clamp(-1.0, 1.0)
        });
        for (i, (u, fx)) in self.units.iter().zip(rig.fixtures.iter_mut()).enumerate() {
            let s = u.spec;
            let centre = 1.0 - 0.4 * edge * (1.0 - s.side.abs());
            let wash = if u.is_wash() {
                c.wash_level.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let mut intensity = (u.flash.max(u.hold).max(u.glow)
                * (1.0 - self.dip)
                * wash
                * u.fade
                * energy
                * centre)
                .clamp(0.0, 1.0);
            // Blinders stay dark here: only `resolve_blinders` lights them (with a FlashLimiter permit).
            if intensity < DARK || (u.is_laser() && u.mask == 0) || u.is_blinder() {
                intensity = 0.0;
            }
            let tint_mix = if u.tint_age <= tint_hold {
                0.85
            } else {
                0.85 * (1.0 - (u.tint_age - tint_hold) / 0.3).max(0.0)
            };
            let color = osc_core::color::mix_rgb(u.color, u.tint, tint_mix);
            let direction = dir_from(
                fin(u.pan.value(), -10.0, 10.0),
                fin(u.tilt.value(), -1.6, 1.6),
            );
            let mut laser = LaserPattern::default();
            if u.is_laser() {
                let n = u.nbeams.clamp(1, MAX_BEAMS);
                laser = LaserPattern {
                    shape: u.shape,
                    count: match u.shape {
                        LaserShape::Tunnel => (2 * n).clamp(8, 24) as u8,
                        LaserShape::Sheet | LaserShape::Wave => SHEET_BEAMS,
                        _ => n as u8,
                    },
                    spread: match u.shape {
                        LaserShape::Tunnel => fin(u.spread.x, 0.0, 2.9),
                        LaserShape::Sheet | LaserShape::Wave => sheet_spread,
                        _ => 0.0,
                    },
                    rotation: if u.shape == LaserShape::Tunnel {
                        wrap_pi(u.rotation)
                    } else {
                        0.0
                    },
                    phase: if u.shape == LaserShape::Sheet {
                        sheet_phase
                    } else {
                        0.0
                    },
                    amplitude: match u.shape {
                        LaserShape::Sheet => 0.06 + 0.12 * f.bass_slow.min(1.0),
                        LaserShape::Wave => 0.3,
                        _ => 0.0,
                    },
                    wave: if u.shape == LaserShape::Wave {
                        wave
                    } else {
                        [0.0; LASER_WAVE_LEN]
                    },
                    mask: u.mask,
                    ..LaserPattern::default()
                };
                let (r, up) = basis(direction);
                for (k, b) in laser.beams.iter_mut().enumerate().take(n) {
                    let (tx, ty) = (
                        fin(u.bx[k].value(), -1.4, 1.4).tan(),
                        fin(u.by[k].value(), -1.4, 1.4).tan(),
                    );
                    *b = unit3([
                        direction[0] + r[0] * tx + up[0] * ty,
                        direction[1] + r[1] * tx + up[1] * ty,
                        direction[2] + r[2] * tx + up[2] * ty,
                    ]);
                }
            }
            if intensity > 0.1 {
                lit_any = true;
            }
            *fx = Fixture {
                kind: s.kind,
                id: i as u8,
                position: s.position,
                direction,
                color: fin_rgb(saturate(fin_rgb(color), sat)),
                intensity: fin(intensity, 0.0, 1.0),
                beam_angle: fin(u.beam.x, 0.02, 1.2),
                softness: fin(u.soft.x, 0.0, 1.0),
                laser,
            };
        }
        if lit_any {
            self.last_lit = time;
        }
        rig
    }

    /// Phase 14G-1b: which heads take move `k`. Head moves are *seen*: only the group that will be lit
    /// moves (the rest hold still, dark). The truss heads (top, front, sides) and the floor heads take turns
    /// (call and response); a look led by the lasers moves only the floor heads, every other turn. A group
    /// larger than the cap lights mirrored pairs, rotating from the centre out. Outside grooves, builds
    /// and drops (or with no music) nothing moves.
    fn lit_set(&self, k: u64, lit: &LitMove) -> Vec<usize> {
        if !lit.ok {
            return Vec::new();
        }
        let truss = self.sorted(&[Group::Heads, Group::NearHeads, Group::SideHeads]);
        let floor = self.sorted(&[Group::FloorHeads]);
        #[allow(clippy::if_same_then_else)]
        let members = if !self.look.heads_active() {
            // Supporting a laser look: the floor heads every other turn, the truss every fourth.
            match k % 4 {
                1 | 3 if !floor.is_empty() => floor,
                0 => truss,
                _ => Vec::new(),
            }
        } else if floor.is_empty() || (!truss.is_empty() && k % 2 == 0) {
            truss
        } else {
            floor
        };
        let n = members.len();
        if n <= lit.cap {
            return members;
        }
        let np = n.div_ceil(2);
        let m = lit.cap.div_ceil(2).min(np);
        let o = ((k / 2) as usize) % np;
        let mut v = Vec::new();
        for j in 0..m {
            let p = (o + j) % np;
            v.push(members[np - 1 - p]);
            v.push(members[n - np + p]);
        }
        v.dedup();
        v
    }

    /// Phase 14G-1b: light the heads that took move `k`: each glows from its move's start, through the
    /// landing, for `head_hold_beats` more, then fades.
    fn light_move(&mut self, _k: u64, moved: &[usize], lit: &LitMove) {
        if moved.is_empty() {
            return;
        }
        self.head_moves += 1;
        if !lit.ok {
            return;
        }
        self.lit_head_moves += 1;
        for &i in moved {
            let u = &mut self.units[i];
            u.glow_win = (u.span.0, u.span.1 + lit.hold_s);
            u.glow_lvl = lit.level.clamp(0.0, 1.0);
        }
    }

    /// Phase 14G: where every moving head goes on move `k`: `(unit, pan, tilt, delay in 8ths)`. The look's
    /// preset and symmetry place the truss heads; floor heads shoot up through the haze and counter-move
    /// (their pan offsets are mirrored against the truss); a sweeping sound swings every head to its
    /// side; `Ripple` moves alternate halves (every other head one 8th later).
    fn head_targets(
        &self,
        k: u64,
        impact: u8,
        edge: f32,
        build_tilt: f32,
        phrase4: usize,
    ) -> Vec<(usize, f32, f32, u8)> {
        let look = self.look;
        let mv = self.movement.clamp(0.0, 1.5);
        let preset = match impact {
            1 => HeadPreset::Centre,
            2 => HeadPreset::Fan,
            _ => match look.head {
                // Phase 14G-1b: the truss and floor heads take turns, so each group's own move count is
                // k / 2; a "hold" look re-aims at half that rate.
                HeadMove::Hold => look.presets[((k / 4 + phrase4 as u64) % 2) as usize],
                // (A phrase change would cancel every other turn here, so only "hold" uses it.)
                HeadMove::Swap | HeadMove::Sweep => look.presets[((k / 2) % 2) as usize],
            },
        };
        // Unison looks swing the whole truss one way, then the other.
        let swing = if (k / 2) % 4 < 2 { 1.0 } else { -1.0 };
        let mut out = Vec::new();
        for (ui, u) in self.units.iter().enumerate() {
            if !u.is_head() {
                continue;
            }
            let s = u.spec;
            let floor = s.group == Group::FloorHeads;
            let mut w = match look.sym {
                Sym::Unison => swing,
                Sym::Mirror => {
                    if s.side < 0.0 {
                        -1.0
                    } else {
                        1.0
                    }
                }
                Sym::Fan | Sym::Ripple => s.side,
            };
            if floor {
                w = -w;
            }
            let mut delay = if look.sym == Sym::Ripple && impact == 0 {
                ((s.gi as u64 + k / 2) % 2) as u8
            } else {
                0
            };
            let centre = |at: [f32; 3]| {
                let (p, t) = aim_at(s.position, at);
                (s.home_pan + wrap_pi(p - s.home_pan), t)
            };
            let (mut p, mut t) = if floor {
                match preset {
                    HeadPreset::Centre => centre(if impact > 0 {
                        [0.0, 0.5, -2.6]
                    } else {
                        [0.0, 0.75, -2.3]
                    }),
                    HeadPreset::Fan => (s.home_pan + 0.6 * w, 0.95),
                    HeadPreset::Cross => (s.home_pan - 0.55 * w, 0.85),
                    HeadPreset::Down => (s.home_pan + 0.12 * w, 1.2),
                    HeadPreset::Audience => (s.home_pan + 0.3 * w, 0.45),
                    HeadPreset::Ceiling => (s.home_pan + 0.4 * w, 1.15),
                }
            } else {
                match preset {
                    HeadPreset::Centre => centre(if impact > 0 {
                        CONVERGE_AT
                    } else {
                        [0.0, -0.5, -2.0]
                    }),
                    HeadPreset::Fan => (s.home_pan + 0.75 * w, -0.6),
                    HeadPreset::Cross => (s.home_pan - 0.65 * w, -0.75),
                    HeadPreset::Down => (s.home_pan + 0.08 * w, -1.45),
                    HeadPreset::Audience => (s.home_pan + 0.3 * w, -0.45),
                    HeadPreset::Ceiling => (s.home_pan + 0.4 * w, 0.3),
                }
            };
            // Sweeps: the whole rig swings to the sound's side in unison.
            if let Some(sw) = self.sweep.filter(|_| impact == 0) {
                p = s.home_pan + 0.55 * sw.sign * if floor { -1.0 } else { 1.0 };
                delay = 0;
            }
            // A build lifts the truss heads and stands the floor heads up.
            t += if floor { 0.5 * build_tilt } else { build_tilt };
            p += edge * 0.7 * u.outward();
            t += if floor { -0.2 * edge } else { 0.2 * edge };
            let p = s.home_pan + (p - s.home_pan) * mv.min(1.0);
            let t = if floor {
                t.clamp(0.2, 1.5)
            } else {
                t.clamp(-1.55, 1.2)
            };
            out.push((ui, p, t, delay));
        }
        out
    }

    fn count_beam_move(&mut self) {
        let k = match self.look.beam {
            BeamMove::Converge => {
                if self.beam_k % 2 == 0 {
                    BM_CONVERGE
                } else {
                    BM_SEPARATE
                }
            }
            BeamMove::Split => BM_SPLIT,
            BeamMove::Chase => BM_CHASE,
            BeamMove::Cross => BM_CROSS,
            BeamMove::Scan => BM_SCAN,
            BeamMove::Tunnel => BM_TUNNEL,
            BeamMove::Liquid => BM_LIQUID,
            BeamMove::Wave => BM_WAVE,
            BeamMove::Scissor => BM_SCISSOR,
            BeamMove::Roll => BM_ROLL,
            BeamMove::Fan => return,
        };
        self.beam_moves[k] += 1;
    }

    fn new_look(&mut self, fresh: bool, novelty: f32) {
        let seed = hash2(0x14F0_0000, u64::from(self.looks_used));
        let next = self
            .memory
            .choose(&self.look, self.section, fresh, novelty, seed);
        self.memory.remember(self.look, self.cfg.memory as usize);
        self.look = next;
        self.look_len = look::look_bars(
            self.cfg.look_min_bars,
            self.cfg.look_max_bars,
            novelty,
            seed,
        );
        self.look_bars = 0;
        self.looks_used += 1;
        self.head_k = 0;
        self.beam_k = 0;
        // Phase 14E: a new look brings the next colours and a new colour spread.
        self.color_step = self.color_step.wrapping_add(1);
        let h = hash2(seed, 0xC0105);
        self.color_mode = match h % 4 {
            0 => ColorMode::Unison,
            1 => ColorMode::Alternate,
            2 => ColorMode::Split,
            _ if matches!(
                self.section,
                Section::Drop | Section::BuildUp | Section::Groove
            ) =>
            {
                ColorMode::Chase
            }
            _ => ColorMode::Alternate,
        };
    }

    /// Phase 14E: a drop or sub return: full-rig hits on the downbeats and backbeats for `surge_bars`.
    fn surge(&mut self) {
        self.surge_until = self.bar_pos.floor() + f64::from(self.cfg.surge_bars.max(0.0)) + 1e-3;
        self.surges += 1;
        self.dip = 0.0;
        self.drive = 1.0 - 0.35 * self.calm;
    }

    fn event(&mut self, e: &Event, time: f64, tactus_bps: f32) {
        let s = fin(e.strength, 0.0, 1.0);
        let tint = self.tints.color_for(e);
        match e.kind {
            EventKind::Kick => {
                self.streams[0] += 1.0;
                self.kick_imp = self.kick_imp.max(self.cfg.tunnel_kick * (0.5 + 0.5 * s));
            }
            EventKind::Snare => self.streams[1] += 1.0,
            EventKind::Hat => self.streams[2] += 1.0,
            EventKind::Onset => self.streams[3] += 1.0,
            EventKind::Crash => {
                for i in self.sorted(&[Group::Washes, Group::Uplights]) {
                    self.units[i].bump(0.6 + 0.4 * s, tint);
                    self.units[i].slow = true;
                }
            }
            EventKind::PatternHit { stream } => {
                let k = usize::from(stream.min(3));
                self.streams[k] += 1.0;
                // The groove slot this hit sits on decides the fixture of the lead group: the same slot
                // lights the same fixture, every bar.
                let bar_len = 4.0 / f64::from(tactus_bps.max(0.1));
                let at = if e.time.is_finite() { e.time } else { time };
                let ph = (self.bar_pos.fract() - (time - at) / bar_len).rem_euclid(1.0);
                let slot = ((ph * 16.0).round() as u64) % 16;
                let m = self.lead_members();
                if !m.is_empty() {
                    let h = hash2(0x5107 + k as u64, slot);
                    let i = m[(h % m.len() as u64) as usize];
                    self.units[i].hit(0.55 + 0.4 * s, tint, time);
                }
            }
            EventKind::SweepStart { rising } => {
                self.sweep = Some(Sweep {
                    sign: if rising { 1.0 } else { -1.0 },
                    start: time,
                });
                if self.look.heads_active() {
                    let m = self.sorted(&[
                        Group::Heads,
                        Group::NearHeads,
                        Group::SideHeads,
                        Group::FloorHeads,
                    ]);
                    self.bump_some(&m, 0.5 + 0.4 * s, tint);
                }
            }
            EventKind::SweepEnd => self.sweep = None,
            EventKind::SubReturn => {
                // A sub return is a drop moment unless the music is in a quiet section (a sub coming and
                // going in a breakdown is not a drop): only then does the full rig surge.
                // Stale events (a start or seek delivers older ones at once) don't surge either.
                // Nor does one inside a drop (it is already up): only a return *into* the energy is.
                let fresh = !e.time.is_finite() || time - e.time < 1.0;
                if !fresh {
                    return;
                }
                self.impact = Some(time);
                self.impact_counted = 0;
                if !matches!(
                    self.music_section,
                    Section::Breakdown | Section::Intro | Section::Outro | Section::Drop
                ) && self.section != Section::Drop
                {
                    self.surge();
                }
                let m = self.sorted(&[
                    Group::Heads,
                    Group::NearHeads,
                    Group::FloorHeads,
                    Group::SideHeads,
                    Group::FloorLasers,
                    Group::TrussLasers,
                ]);
                for i in m {
                    self.units[i].bump(0.6 + 0.4 * s, tint);
                }
            }
            EventKind::DropStart => {
                if e.time.is_finite() && time - e.time >= 1.0 {
                    return;
                }
                self.puff = 1.0;
                self.drop_pending = true;
                if tint.is_some() {
                    for u in &mut self.units {
                        u.bump(0.0, tint);
                    }
                }
            }
            EventKind::BuildUpStart => self.pending_section = Some(Section::BuildUp),
            EventKind::BreakdownStart => self.pending_section = Some(Section::Breakdown),
            EventKind::SectionChange { to, .. } => {
                if to == Section::Drop {
                    self.drop_pending = true;
                } else {
                    self.pending_section = Some(to);
                }
            }
            EventKind::Shape { id, .. } => {
                let m: Vec<usize> = (0..self.units.len())
                    .filter(|&i| self.units[i].spec.reserve == Reserve::Shape)
                    .collect();
                if let Some(&i) = m.get(usize::from(id) % m.len().max(1)) {
                    self.units[i].hit(0.6 + 0.4 * s, tint, time);
                }
            }
            EventKind::Motif { id } => {
                let m: Vec<usize> = (0..self.units.len())
                    .filter(|&i| self.units[i].spec.reserve == Reserve::Motif)
                    .collect();
                if let Some(&i) = m.get(usize::from(id) % m.len().max(1)) {
                    self.units[i].hit(0.6 + 0.4 * s, tint, time);
                }
            }
            EventKind::Silence | EventKind::Resume => {}
        }
    }
}

fn unit3(v: Vec3) -> Vec3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-9 && l.is_finite() {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Phase 14E: which element slots the active custom preset sets (those override the show colours).
fn preset_overrides(cfg: &osc_core::color::ColorConfig) -> u16 {
    cfg.active().map_or(0, |p| {
        ElementSlot::ALL
            .iter()
            .filter(|&&slot| p.elements.get(slot).is_some_and(|c| c.to_linear().is_ok()))
            .fold(0, |acc, slot| acc | slot.bit())
    })
}

/// Phase 14E: the share of the rig the budget curve allows at `drive` (piecewise linear).
fn budget_share(curve: &[[f32; 2]], drive: f32) -> f32 {
    let d = fin(drive, 0.0, 1.0);
    let Some(first) = curve.first() else {
        return d;
    };
    if d <= first[0] {
        return fin(first[1], 0.0, 1.0);
    }
    for w in curve.windows(2) {
        let (a, b) = (w[0], w[1]);
        if d <= b[0] {
            let t = if b[0] > a[0] {
                (d - a[0]) / (b[0] - a[0])
            } else {
                1.0
            };
            return fin(a[1] + (b[1] - a[1]) * t, 0.0, 1.0);
        }
    }
    fin(curve[curve.len() - 1][1], 0.0, 1.0)
}

fn smooth01(x: f32) -> f32 {
    let x = fin(x, 0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
