//! Phase 15: the **Oscilliscape** (pure, deterministic): a landscape of small XY-oscilloscope orbs, one
//! per part of the music, that dance and link up. See `docs/history/PHASE15.md` for the design.
//!
//! The Director owns one [`Scape`]. Each frame it calls [`Scape::update`], asks its FlashLimiter for the
//! flash (a strike, or the orbs flashing on the beat) in [`Scape::strike_request`] (rule 6), then calls [`Scape::resolve`].
//!
//! - [`synth`]: stand-in voices from `MusicState` when there are no separated ones.
//! - [`figure`]: the XY figures and the voice's wave on them.
//! - [`dance`]: formations, beat steps, spacing, the camera.
//! - [`links`]: lightning, harmony strands, ribbons, motes, comets.
//! - [`ground`]: the phosphor landscape.
//! - [`edge`]: all of it on a track around the screen, for edge mode.

mod dance;
mod edge;
mod figure;
mod ground;
mod light;
mod links;
mod math;
mod palette;
mod synth;

use dance::{CENTRE, Formation, RADIUS};
use edge::Rim;
use figure::{Figure, Shape};
use ground::{Ground, Pool};
use light::Light;
use links::{Body, Bolt, Comet};
use math::*;
use osc_core::config::ScapeConfig;
use osc_core::music::{Band, Section};
use osc_core::rig::{Camera, Vec3};
use osc_core::scape::{ScapeGate, ScapeState};
use osc_core::{Event, EventKind, MusicState, NUM_VOICES, SceneColors, VoiceFrame, VoiceKind};
use palette::Colors;

/// One frame's input.
pub struct ScapeInput<'a> {
    /// Frame time (stream seconds) and time since the last frame (seconds, clamped by the Director).
    pub time: f64,
    /// See `time`.
    pub dt: f32,
    /// The latest MusicState (sanitised: every number is finite).
    pub state: &'a MusicState,
    /// Events due this frame, already scheduled by the Director.
    pub events: &'a [Event],
    /// The latest voices. `valid` is false in old recordings and just after a switch: fall back to
    /// `state`'s bands and onsets.
    pub voices: &'a VoiceFrame,
    /// This frame's resolved colours.
    pub colors: &'a SceneColors,
    /// The Director's overall brightness (dynamics budgeting). 0..1.
    pub master: f32,
}

const BASS: usize = VoiceKind::Bass as usize;
const KICK: usize = VoiceKind::Kick as usize;
const SNARE: usize = VoiceKind::Snare as usize;
const HATS: usize = VoiceKind::Hats as usize;
const VOCAL: usize = VoiceKind::Vocal as usize;
const LEAD: usize = VoiceKind::Lead as usize;
const PAD: usize = VoiceKind::Pad as usize;
/// The voices that carry a pitch, for harmony strands.
const SINGERS: [usize; 4] = [BASS, VOCAL, LEAD, PAD];
/// Crawling arcs alive at once.
const ARCS: usize = 3;
const MAX_COMETS: usize = 5;
/// A crawling arc takes at least this long to reach its level (rule 6: no sudden light without a permit).
const CRAWL_RISE_S: f32 = 0.35;
/// Edge mode's orbs are small and sit over a desktop: brighter.
const EDGE_GAIN: f32 = 3.4;
/// Light of a crawling arc's core at full level, and of a full strike's.
const CRAWL_LIGHT: f32 = 0.55;
const STRIKE_LIGHT: f32 = 1.5;
/// Points kept for the orbs and the lightning when a frame is full.
const RESERVE: usize = 5400;
/// A strike that gets no permit within this time is dropped.
const STRIKE_WAIT_S: f32 = 0.12;
/// A drop's strike is worth waiting for: the FlashLimiter may still be counting the beats before it. The
/// orbs' beat flash stands back meanwhile. Seconds, and the level from which a strike counts as a drop's.
const DROP_WAIT_S: f32 = 1.0;
const DROP_STRIKE: f32 = 0.75;

/// One orb.
#[derive(Debug, Clone)]
struct Orb {
    figure: Figure,
    shape: Shape,
    /// Smoothed voice.
    level: f32,
    presence: f32,
    /// Attack: up in ~10 ms, down in ~140 ms.
    punch: f32,
    hit: f32,
    /// Bloomed open 0..1 (slow).
    open: f32,
    pitch: f32,
    pitch_conf: f32,
    place: Spring3,
    /// Edge mode: turns round the frame from the bass, and across the band.
    track: Spring3,
    /// Beat step and hit offsets, on a stiffer spring.
    step: Spring3,
    /// Yaw, pitch, roll (turns).
    spin: [f64; 3],
    slide: f64,
    radius: f32,
    /// Since the figure last changed. Seconds.
    settled: f32,
    /// Throw a new figure: a hit came, or the beat.
    due: bool,
    /// Figures thrown so far by a drum (they come round again, like the pattern).
    throws: u32,
    /// Size of this throw, × radius.
    size: f32,
}

impl Orb {
    fn new(k: VoiceKind) -> Orb {
        let i = k as usize;
        Orb {
            figure: Figure::new(k),
            shape: Shape::default(),
            level: 0.0,
            presence: 0.0,
            punch: 0.0,
            hit: 0.0,
            open: 0.0,
            pitch: 0.0,
            pitch_conf: 0.0,
            place: Spring3 {
                x: Formation::Stage.slot(i, 0.0, 0.0, false),
                v: [0.0; 3],
            },
            track: Spring3 {
                x: [
                    edge::spacing(Formation::Stage, edge::RANK[i], 0.0),
                    0.0,
                    0.0,
                ],
                v: [0.0; 3],
            },
            step: Spring3::default(),
            spin: [f64::from(h01(i as u32, 61)), 0.0, 0.0],
            slide: 0.0,
            radius: 0.1,
            settled: 9.0,
            due: false,
            throws: 0,
            size: 1.0,
        }
    }

    fn at(&self) -> Vec3 {
        add(self.place.x, self.step.x)
    }

    /// Light of the figure without the beat's flash (that needs a permit): a dim ember when silent, bright on the note.
    fn light(&self) -> f32 {
        0.15 + 0.20 * self.open + 0.55 * self.level * (0.4 + 0.6 * self.open) + 0.35 * self.punch
    }
}

/// A crawling arc's place.
#[derive(Debug, Clone, Copy, Default)]
struct Arc {
    a: usize,
    b: usize,
    seed: u32,
    age: f64,
    /// When to look for another pair. Seconds.
    until: f64,
    level: f32,
}

/// A granted strike.
#[derive(Debug, Clone, Default)]
struct Strike {
    pairs: Vec<(usize, usize)>,
    seed: u32,
    age: f64,
    level: f32,
    tau: f32,
}

/// A strike waiting for its permit.
#[derive(Debug, Clone)]
struct Wanted {
    level: f32,
    pairs: Vec<(usize, usize)>,
    age: f32,
    seed: u32,
    tau: f32,
}

/// A harmony strand between two singers.
#[derive(Debug, Clone, Copy, Default)]
struct Strand {
    nodes: u32,
    level: f32,
}

/// The tunables in use, gliding towards the config.
#[derive(Debug, Clone, Copy)]
struct Knobs([f32; 6]);

impl Knobs {
    fn of(c: &ScapeConfig) -> Knobs {
        Knobs(
            [
                c.brightness,
                c.orb_size,
                c.motion,
                c.lightning,
                c.softness,
                c.landscape,
            ]
            .map(|x| {
                if x.is_finite() {
                    x.clamp(0.0, 1.5)
                } else {
                    1.0
                }
            }),
        )
    }
}

/// The Oscilliscape's memory between frames.
#[derive(Debug, Clone)]
pub struct Scape {
    cfg: ScapeConfig,
    aspect: f32,
    /// Edge mode: everything runs round the frame.
    edge: bool,
    /// Turns the orbs have gone round it.
    edge_turn: f64,
    knobs: Knobs,
    synth: Box<VoiceFrame>,
    orbs: Vec<Orb>,
    ground: Ground,
    /// Running clocks: beats and bars (locked to the music when it has a tempo).
    beats: f64,
    bars: f64,
    time: f64,
    /// Character, slow: 0..1 each.
    soft: f32,
    hard: f32,
    energy: f32,
    /// Pulled together before a drop. 0..1.
    gather: f32,
    /// After a drop: faster springs. Decays.
    burst: f32,
    formation: Formation,
    formation_age: f32,
    /// The scatter is mirrored.
    flip: bool,
    /// Seconds until the formation after a drop (0 = none due).
    reform_in: f32,
    changes: u32,
    turn: f64,
    last_step: f64,
    solo: f32,
    strands: [Strand; 6],
    strand_phase: f64,
    arcs: [Arc; ARCS],
    arc_count: u32,
    comets: Vec<Comet>,
    comet_quiet: f32,
    wanted: Option<Wanted>,
    strike_quiet: f32,
    strike: Strike,
    /// The orbs' flash on the beat: wanted (level, age), and lit (granted by the FlashLimiter, then fading).
    beat_flash: Option<(f32, f32)>,
    flash: f32,
    /// The last beat seen, and the beat of the last flash asked for.
    beat: i64,
    flash_beat: i64,
    /// Low end heard lately, 0..1: gone in the cut before a drop.
    low: f32,
    /// For drawing the lightning again in `resolve`.
    bodies: [Body; NUM_VOICES],
    colors: Colors,
    /// Where the lightning starts in the last state.
    mark: (usize, usize),
}

impl Scape {
    /// A fresh scape for an output `aspect` (width / height).
    pub fn new(cfg: &ScapeConfig, aspect: f32) -> Scape {
        let mut s = Scape {
            cfg: cfg.clone(),
            aspect: 16.0 / 9.0,
            edge: false,
            edge_turn: 0.0,
            knobs: Knobs::of(cfg),
            synth: Box::default(),
            orbs: VoiceKind::ALL.into_iter().map(Orb::new).collect(),
            ground: Ground::new(),
            beats: 0.0,
            bars: 0.0,
            time: 0.0,
            soft: 0.5,
            hard: 0.0,
            energy: 0.0,
            gather: 0.0,
            burst: 0.0,
            formation: Formation::Stage,
            formation_age: 0.0,
            flip: false,
            reform_in: 0.0,
            changes: 0,
            turn: 0.0,
            last_step: 0.0,
            solo: 0.0,
            strands: [Strand::default(); 6],
            strand_phase: 0.0,
            arcs: [Arc::default(); ARCS],
            arc_count: 0,
            comets: Vec::new(),
            comet_quiet: 0.0,
            wanted: None,
            strike_quiet: 0.0,
            strike: Strike::default(),
            beat_flash: None,
            flash: 0.0,
            beat: 0,
            flash_beat: 0,
            low: 0.0,
            bodies: [Body::default(); NUM_VOICES],
            colors: Colors::new(&SceneColors::default()),
            mark: (0, 0),
        };
        s.set_aspect(aspect);
        s
    }

    /// New tunables, applied live (glide, don't jump).
    pub fn set_config(&mut self, cfg: &ScapeConfig) {
        self.cfg = cfg.clone();
    }

    /// The output's shape changed.
    pub fn set_aspect(&mut self, aspect: f32) {
        if aspect.is_finite() && aspect > 0.0 {
            self.aspect = aspect.clamp(0.3, 6.0);
        }
    }

    /// Back to the start (seek, new song).
    pub fn reset(&mut self) {
        let edge = self.edge;
        *self = Scape::new(&self.cfg, self.aspect);
        self.edge = edge;
    }

    /// Edge mode: only a band around the screen shows, so play in there.
    pub fn set_edge(&mut self, on: bool) {
        if self.edge != on {
            self.edge = on;
            // Their pulses belong to the other layout.
            self.ground.clear();
        }
    }

    /// Where orb `i` is: in the scene, or (edge mode) metres along the unrolled band.
    fn spot(&self, i: usize) -> Vec3 {
        let o = &self.orbs[i];
        if self.edge {
            let turns = fract(self.edge_turn + f64::from(o.track.x[0]));
            [turns * Rim::new(self.aspect).len, o.track.x[1], 0.0]
        } else {
            o.at()
        }
    }

    /// Distance between two orbs, along the band in edge mode.
    fn apart(&self, a: usize, b: usize) -> f32 {
        let d = sub(self.spot(a), self.spot(b));
        if self.edge {
            let round = Rim::new(self.aspect).len;
            let d = d[0].rem_euclid(round);
            d.min(round - d)
        } else {
            len(d)
        }
    }

    /// How soft the scene is now, 0 (harsh) .. 1 (floating). The Director sets the phosphor by it.
    pub fn softness(&self) -> f32 {
        unit01(self.soft)
    }

    /// Advance to this frame. Lightning in the result is at crawling level until [`Scape::resolve`].
    pub fn update(&mut self, input: &ScapeInput) -> ScapeState {
        let dt = if input.dt.is_finite() {
            input.dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        self.time += f64::from(dt);
        let s = input.state;
        let to = Knobs::of(&self.cfg);
        for (k, t) in self.knobs.0.iter_mut().zip(to.0) {
            *k += (t - *k) * ease(dt, 0.2);
        }
        self.colors = Colors::new(input.colors);
        self.clocks(s, dt);
        self.on_beat(s, dt);
        self.character(s, dt);
        self.voices(input, dt);
        self.events(input.events, dt);
        self.dance(dt);
        self.links(dt);
        self.ground.update(s.bands.map(|b| unit01(b.fast)), dt);
        self.draw()
    }

    /// The flash onset wanted this frame (a strike, the orbs' flash on the beat, or both), as a level 0..1.
    pub fn strike_request(&self) -> Option<f32> {
        let strike = self.wanted.as_ref().map(|w| w.level);
        let beat = self.beat_flash.map(|b| b.0);
        match (strike, beat) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    /// Finish the frame returned by the last [`Scape::update`] with the FlashLimiter's decision.
    pub fn resolve(&mut self, state: &mut ScapeState, gate: ScapeGate) {
        // The orbs' flash: up only with a grant (it shows from the next frame), gone with strobe off.
        if !gate.enabled {
            (self.flash, self.beat_flash) = (0.0, None);
        } else if gate.granted {
            let beat = self.beat_flash.take().map_or(0.0, |b| b.0);
            let strike = self.wanted.as_ref().map_or(0.0, |w| w.level);
            self.flash = self.flash.max(beat.max(strike) * unit01(gate.ceiling));
        }
        let wanted = if gate.enabled && !gate.granted {
            None
        } else {
            self.wanted.take()
        };
        if !gate.enabled {
            self.strike.level = 0.0;
        } else if let (true, Some(w)) = (gate.granted, wanted) {
            self.strike = Strike {
                pairs: w.pairs,
                seed: w.seed,
                age: 0.0,
                level: (w.level * unit01(gate.ceiling)).max(self.strike.level),
                tau: w.tau,
            };
            self.strike_quiet = 0.0;
        } else {
            return;
        }
        state.strokes.truncate(self.mark.0);
        state.glows.truncate(self.mark.1);
        self.draw_lightning(state);
    }

    // ------------------------------------------------------------------------------------ listening

    /// Beat and bar counters that only run forwards.
    fn clocks(&mut self, s: &MusicState, dt: f32) {
        let locked = s.tempo_conf > 0.25 && s.tempo_bpm > 30.0;
        let bpm = if locked {
            s.tempo_bpm.min(400.0)
        } else {
            120.0
        };
        let run = f64::from(dt * bpm / 60.0);
        for (clock, phase, rate) in [
            (&mut self.beats, s.beat_phase, 1.0),
            (&mut self.bars, s.bar_phase, 0.25),
        ] {
            let mut next = *clock + run * rate;
            if locked {
                // Lean onto the music's phase, without ever stepping back.
                let off = f64::from((unit01(phase) - fract(next) + 0.5).rem_euclid(1.0) - 0.5);
                next += off * f64::from(ease(dt, 0.06));
            }
            *clock = next.max(*clock);
        }
    }

    /// The beat: new figures all round, and a flash every beat or two.
    fn on_beat(&mut self, s: &MusicState, dt: f32) {
        self.flash *= (-dt / 0.11).exp();
        follow(
            &mut self.low,
            unit01(s.bands[Band::Sub as usize].fast),
            dt,
            0.01,
            0.12,
        );
        self.beat_flash = self
            .beat_flash
            .map(|(level, age)| (level, age + dt))
            .filter(|b| b.1 < 0.05);
        let beat = self.beats.floor() as i64;
        if beat == self.beat {
            return;
        }
        self.beat = beat;
        if s.silent {
            return;
        }
        // Floating music changes once a bar, and gently.
        if self.soft < 0.55 || beat % 4 == 0 {
            for (i, o) in self.orbs.iter_mut().enumerate() {
                o.due |= !VoiceKind::ALL[i].is_drum() && o.presence > 0.1;
            }
        }
        // Far enough apart to leave the FlashLimiter room for a drop's strike; none while a build pulls in
        // or the low end is cut, as it is just before a drop.
        let bpm = if s.tempo_conf > 0.25 {
            s.tempo_bpm
        } else {
            0.0
        };
        let every = if bpm > 100.0 { 2 } else { 1 };
        let free = self.gather < 0.2 && self.low > 0.15 && self.wanted.is_none();
        if bpm > 30.0 && beat - self.flash_beat >= every && self.soft < 0.6 && free {
            self.flash_beat = beat;
            let level = (0.45 + 0.55 * self.energy) * (1.0 - self.soft);
            self.beat_flash = Some((level, 0.0));
        }
    }

    fn character(&mut self, s: &MusicState, dt: f32) {
        let band = |b: Band| unit01(s.bands[b as usize].slow);
        let dense = smooth(-11.0, -5.0, s.loudness_lufs);
        let calm = match s.section {
            Section::Breakdown => 0.45,
            Section::Intro | Section::Outro => 0.2,
            Section::BuildUp | Section::Groove => 0.0,
            Section::Drop => -0.1,
        };
        let x = 0.5 + 2.2 * (unit01(s.flow.slow) - 0.42)
            - 0.5 * (unit01(s.harshness.slow) / 0.65 - 0.6)
            - 0.25 * (unit01(s.jitter.slow) - 0.4)
            - 0.35 * dense
            + calm;
        let soft = if s.silent { 1.0 } else { smooth(0.12, 0.72, x) };
        let bite = smooth(
            0.25,
            0.65,
            0.5 * (band(Band::HighMid) + band(Band::Presence)),
        );
        let hard = if s.silent {
            0.0
        } else {
            (1.0 - smooth(0.05, 0.6, x)) * (0.35 + 0.65 * bite)
        };
        follow(&mut self.soft, soft, dt, 1.4, 0.7);
        follow(&mut self.hard, hard, dt, 0.7, 1.4);
        let energy = if s.silent {
            0.0
        } else {
            unit01(s.loudness.fast)
        };
        follow(&mut self.energy, energy, dt, 0.05, 0.35);
        let build = if s.section == Section::BuildUp {
            0.45
        } else {
            0.0
        };
        let tension = smooth(0.22, 0.6, s.tension.slow) * 0.6
            + build * smooth(0.0, 6.0, s.section_time) * 1.4;
        let pull = if s.section == Section::Breakdown {
            0.6
        } else {
            1.0
        };
        follow(&mut self.gather, unit01(tension) * pull, dt, 1.0, 0.25);
    }

    fn voices(&mut self, input: &ScapeInput, dt: f32) {
        // The one switch between separated voices and the stand-in.
        let mut synth = std::mem::take(&mut self.synth);
        let f: &VoiceFrame = if input.voices.valid {
            input.voices
        } else {
            synth::frame(input.state, &mut synth);
            &synth
        };
        for (i, o) in self.orbs.iter_mut().enumerate() {
            let v = f.voices[i];
            let drum = VoiceKind::ALL[i].is_drum();
            follow(&mut o.presence, unit01(v.presence), dt, 0.15, 0.4);
            follow(&mut o.level, unit01(v.level), dt, 0.012, 0.09);
            follow(&mut o.hit, 0.0, dt, 1.0, 0.13);
            let hit = o.hit.max(unit01(v.onset) * if drum { 1.0 } else { 0.55 });
            follow(&mut o.punch, hit, dt, 0.010, 0.10);
            let open = if drum {
                unit01(0.55 * o.presence + 0.9 * o.punch)
            } else {
                unit01(o.presence * (0.35 + 0.85 * o.level))
            };
            follow(&mut o.open, open, dt, 0.09, 0.45);
            let pitch = if v.pitch_hz.is_finite() {
                v.pitch_hz.clamp(0.0, 20_000.0)
            } else {
                0.0
            };
            o.pitch_conf += (unit01(v.pitch_conf) - o.pitch_conf) * ease(dt, 0.15);
            if pitch > 1.0 && v.pitch_conf > 0.2 {
                o.pitch = pitch;
            }
            o.shape
                .update(f, i, if v.pitch_conf > 0.2 { pitch } else { 0.0 }, dt);
            // A new figure: a drum's on its hit, the others' on the beat or on their own attack. The same
            // note on the same beat of the bar draws the same one, so a riff has its own dance.
            o.settled += dt;
            let attack = !drum && self.soft < 0.55 && unit01(v.onset) > 0.6;
            if (o.due && o.settled > 0.09) || (attack && o.settled > 0.2) {
                let seed = if drum {
                    o.throws += 1;
                    hash(o.throws % 8, i as u32 + 40)
                } else {
                    let note = if o.pitch > 1.0 {
                        (12.0 * (o.pitch / 55.0).log2()).round() as i32
                    } else {
                        0
                    };
                    let step = (self.beats * 2.0).rem_euclid(8.0) as u32;
                    hash(hash(note.rem_euclid(12) as u32, i as u32 + 11), step)
                };
                o.figure.throw(seed, self.soft, mix(0.07, 1.1, self.soft));
                o.size = 1.0 + (0.22 - 0.16 * self.soft) * h11(seed, 21);
                o.settled = 0.0;
            }
            o.due = false;
            o.figure.update(dt);
        }
        // Harmony: which singers are in a simple interval.
        let harmony = unit01(f.harmony);
        let mut n = 0;
        #[allow(clippy::needless_range_loop)] // pairs by index
        for a in 0..SINGERS.len() {
            for b in a + 1..SINGERS.len() {
                let (oa, ob) = (&self.orbs[SINGERS[a]], &self.orbs[SINGERS[b]]);
                let (nodes, close) = links::interval(oa.pitch, ob.pitch);
                let sure = oa.pitch_conf.min(ob.pitch_conf);
                let both = oa.presence.min(ob.presence);
                let st = &mut self.strands[n];
                let mut to = close
                    * smooth(0.15, 0.6, harmony)
                    * smooth(0.15, 0.55, sure)
                    * smooth(0.15, 0.5, both)
                    * (0.2 + 0.8 * self.soft);
                // A new interval: let the string settle before it takes the new shape.
                if nodes != st.nodes && close > 0.2 {
                    if st.level < 0.06 {
                        st.nodes = nodes;
                    } else {
                        to = 0.0;
                    }
                }
                follow(&mut st.level, to, dt, 0.5, 0.35);
                n += 1;
            }
        }
        self.strand_phase += f64::from(dt) * 0.55;
        self.synth = synth;
    }

    // --------------------------------------------------------------------------------------- events

    fn events(&mut self, events: &[Event], dt: f32) {
        self.comet_quiet += dt;
        self.strike_quiet += dt;
        self.burst *= (-dt / 0.6).exp();
        self.formation_age += dt;
        if let Some(w) = &mut self.wanted {
            w.age += dt;
            let wait = if w.level >= DROP_STRIKE {
                DROP_WAIT_S
            } else {
                STRIKE_WAIT_S
            };
            if w.age > wait {
                self.wanted = None;
            }
        }
        let (mut change, mut floating) = (false, false);
        for e in events {
            let k = unit01(e.strength);
            match e.kind {
                EventKind::Kick => self.drum(KICK, k),
                EventKind::Snare => self.drum(SNARE, k),
                EventKind::Hat => self.drum(HATS, k),
                EventKind::PatternHit { stream } if stream < 3 => {
                    self.drum(KICK + stream as usize, k * 0.8);
                }
                EventKind::Crash => {
                    self.drum(HATS, 1.0);
                    self.want_strike(0.6 * k, LEAD, 3, 0.14);
                }
                EventKind::Onset if k > 0.3 && self.comet_quiet > 0.4 => {
                    let seed = seed_of(e);
                    self.throw(seed, k * 0.7, 0.45, 0.35, false);
                }
                EventKind::Motif { id } => self.throw(4000 + u32::from(id), k, 0.55, 0.7, false),
                EventKind::Shape { id, .. } => {
                    self.throw(4100 + u32::from(id), k, 0.6, -0.8, false);
                }
                EventKind::SweepStart { rising } => {
                    let coil = if rising { 1.3 } else { -1.3 };
                    self.throw(seed_of(e), 0.5 + 0.5 * k, 0.95, coil, true);
                }
                EventKind::SweepEnd => {
                    for c in &mut self.comets {
                        c.held = false;
                    }
                }
                EventKind::DropStart => {
                    self.drop(1.0);
                    change = false;
                }
                EventKind::SubReturn => self.drop(0.35 + 0.45 * k),
                EventKind::SectionChange { to, .. } if to != Section::Drop => change = true,
                EventKind::BreakdownStart => (change, floating) = (true, true),
                _ => {}
            }
        }
        if self.reform_in > 0.0 {
            self.reform_in -= dt;
            if self.reform_in <= 0.0 {
                self.reform_in = 0.0;
                let next = [Formation::Stage, Formation::Ring, Formation::Wedge]
                    [self.changes as usize % 3];
                self.form(if next == self.formation {
                    Formation::Constellation
                } else {
                    next
                });
            }
        }
        // A new formation every eight bars (four when it is hard), or with a new section.
        let phrase = if self.hard > 0.55 { 4.0 } else { 8.0 };
        let bars = (self.bars / phrase).floor();
        let before = ((self.bars - f64::from(dt) * 0.5) / phrase).floor();
        let soft = if floating { 1.0 } else { self.soft };
        if change || (bars != before && self.formation_age > 6.0) {
            self.form(
                self.formation
                    .next(self.changes.wrapping_mul(31), soft, self.hard),
            );
        }
    }

    fn form(&mut self, f: Formation) {
        self.formation = f;
        self.formation_age = 0.0;
        self.changes += 1;
        // Changing sides crosses the whole picture: only when there is time for it.
        self.flip = self.soft > 0.6 && self.changes % 2 == 1;
    }

    fn drum(&mut self, i: usize, k: f32) {
        let o = &mut self.orbs[i];
        o.hit = o.hit.max(0.35 + 0.65 * k);
        o.due = true;
        let (at, c) = (self.spot(i), self.colors.voice[i]);
        if i != HATS && k > 0.15 {
            let calm = 1.0 - 0.45 * self.soft;
            self.ground.ring(at, (0.45 + 0.5 * k) * calm, c);
        }
        // On a hard passage the big hits throw lightning, at most about one a second.
        if i != HATS && k > 0.55 && self.hard > 0.5 && self.strike_quiet > 0.9 {
            let n = if i == KICK { 2 } else { 3 };
            self.want_strike(0.35 + 0.35 * self.hard * k, i, n, 0.12);
        }
    }

    /// Ask for a strike from orb `i` to the `n` liveliest others.
    fn want_strike(&mut self, level: f32, i: usize, n: usize, tau: f32) {
        if self.wanted.as_ref().is_some_and(|w| w.level >= level) {
            return;
        }
        let mut to: Vec<usize> = (0..NUM_VOICES).filter(|&j| j != i).collect();
        let score = |j: usize| {
            self.orbs[j].open + 0.6 * self.orbs[j].level + 0.4 * h01(self.arc_count, j as u32)
        };
        to.sort_by(|&a, &b| score(b).total_cmp(&score(a)));
        to.truncate(n);
        self.arc_count += 1;
        self.wanted = Some(Wanted {
            level,
            pairs: to.into_iter().map(|j| (i, j)).collect(),
            age: 0.0,
            seed: hash(self.arc_count, 911),
            tau,
        });
    }

    /// The drop: everything is struck from the bass orb, then flies apart.
    fn drop(&mut self, k: f32) {
        // DropStart, SubReturn and their echoes arrive together: one drop.
        if self.burst > 0.55 && k <= 1.0 {
            return;
        }
        self.burst = self.burst.max(k);
        self.gather *= 1.0 - k;
        for (i, o) in self.orbs.iter_mut().enumerate() {
            o.hit = o.hit.max(k);
            o.due = true;
            let away = sub(o.place.x, CENTRE);
            let dir = unit(away, hvec(i as u32, 5));
            let push = if i == BASS { 0.8 } else { 5.0 };
            o.place.v = mad(
                o.place.v,
                [dir[0], dir[1] * 0.7, dir[2] * 0.6],
                push * k * self.knobs.0[2],
            );
        }
        if k > 0.7 {
            // Out first, on the strike; then on to the drop's own formation.
            self.reform_in = 0.8;
            self.formation_age = 0.0;
        }
        let bass = self.spot(BASS);
        self.ground.ring(bass, 1.0, self.colors.voice[BASS]);
        self.want_strike(
            0.55 + 0.45 * k,
            BASS,
            if k > 0.6 { 6 } else { 3 },
            // A big one outlasts the white flash that comes with it.
            0.14 + 0.42 * k * k,
        );
    }

    /// Throw a comet; the same `seed` always takes the same path between the same orbs.
    fn throw(&mut self, seed: u32, strength: f32, time: f32, coil: f32, held: bool) {
        if self.comet_quiet < 0.12 {
            return;
        }
        self.comet_quiet = 0.0;
        // From one side of the scene to the other, so that it crosses the picture.
        const PATHS: [(usize, usize); 8] = [
            (LEAD, PAD),
            (PAD, LEAD),
            (HATS, VOCAL),
            (VOCAL, KICK),
            (PAD, HATS),
            (KICK, LEAD),
            (LEAD, SNARE),
            (VOCAL, HATS),
        ];
        let (from, to) = PATHS[hash(seed, 3) as usize % PATHS.len()];
        if self.comets.len() >= MAX_COMETS {
            self.comets.remove(0);
        }
        self.orbs[from].hit = self.orbs[from].hit.max(0.5 * strength);
        self.comets.push(Comet {
            from,
            to,
            seed,
            s: 0.0,
            time,
            strength,
            coil,
            held,
        });
    }

    // ---------------------------------------------------------------------------------------- dance

    fn dance(&mut self, dt: f32) {
        let motion = self.knobs.0[2];
        let (soft, gather) = (self.soft, self.gather * motion.min(1.0));
        // A step per beat: a quick move, then hold.
        let snap = |x: f64| x.floor() + f64::from(smooth(0.0, 0.32, fract(x)));
        let step = snap(self.beats);
        self.turn += ((step - self.last_step) * f64::from((1.0 - soft) / 36.0)
            + f64::from(dt * (0.012 + 0.02 * soft)))
            * f64::from(motion);
        let before = std::mem::replace(&mut self.last_step, step);
        let side = |x: f64| {
            if x.floor() as i64 % 2 == 0 {
                1.0f32
            } else {
                -1.0
            }
        };
        // −1..1, changing over on each beat.
        let sway = mix(
            -side(self.beats),
            side(self.beats),
            smooth(0.0, 0.32, fract(self.beats)),
        );
        // Call and response: the louder of voice and lead steps forward.
        let lead = self.orbs[VOCAL].level * self.orbs[VOCAL].presence
            - self.orbs[LEAD].level * self.orbs[LEAD].presence;
        follow(
            &mut self.solo,
            (lead * 3.0).clamp(-1.0, 1.0),
            dt,
            0.25,
            0.25,
        );

        let ax = (self.aspect / (16.0 / 9.0)).clamp(0.45, 1.5);
        let size = (0.25 + 0.75 * self.knobs.0[1]) * ax.sqrt().min(1.0);
        let turn = fract(self.turn);
        let drift = fract(self.time * 0.045) * TAU;
        let mut target = [[0.0; 3]; NUM_VOICES];
        let mut radii = [0.0; NUM_VOICES];
        for (i, o) in self.orbs.iter_mut().enumerate() {
            let home = Formation::Stage.slot(i, 0.0, 0.0, false);
            let place = self.formation.slot(i, turn, sway * motion, self.flip);
            let mut p = mix3(home, place, motion.min(1.0));
            // Soft: each orb floats on its own slow loop.
            let ph = drift + i as f32 * 1.7;
            let float = 0.16 * soft * motion;
            p = add(
                p,
                [
                    float * ph.cos(),
                    0.7 * float * (ph * 2.0).sin(),
                    float * ph.sin(),
                ],
            );
            let solo = match i {
                VOCAL => self.solo.max(0.0),
                LEAD => (-self.solo).max(0.0),
                _ => 0.0,
            };
            p = add(
                p,
                mul(
                    [-0.25 * p[0].signum() * (i == LEAD) as i32 as f32, 0.0, -1.0],
                    0.8 * solo * motion,
                ),
            );
            p[0] *= ax;
            // Before a drop everything closes in on the bass and swirls.
            let near = sub(p, CENTRE);
            let (sn, cs) = (gather * 1.3).sin_cos();
            let pulled = [
                (near[0] * cs - near[2] * sn) * 0.42,
                near[1] * 0.55,
                (near[2] * cs + near[0] * sn) * 0.42,
            ];
            p = mix3(p, add(CENTRE, pulled), gather);
            // The burst flings them wide, and eases back.
            let fling = 0.32 * self.burst * motion.min(1.0);
            p = mad(p, sub(p, CENTRE), if i == BASS { 0.0 } else { fling });
            target[i] = p;
            let grow = mix(mix(0.50, 0.70, soft), 0.92, o.open)
                * o.size
                * (1.0 + (0.42 - 0.24 * soft) * o.punch + 0.12 * solo)
                * (1.0 - 0.18 * gather);
            // The biggest swells stop short of the neighbours.
            let want = RADIUS[i] * size * grow.min(1.24 + 0.12 * solo);
            follow(&mut o.radius, want, dt, 0.018, 0.10);
            // Settled, each keeps the room it needs at its largest, so nothing moves aside for a note.
            let room = 1.14 + 0.12 * solo;
            radii[i] = RADIUS[i] * size * mix(room, mix(0.75, 1.0, o.open), gather);
        }
        if self.edge {
            self.run_round(step - before, sway, dt);
        }
        let cam = dance::camera(fract(self.time * 0.02), motion.min(1.0), self.aspect);
        dance::settle(
            &mut target,
            &radii,
            &cam,
            self.aspect,
            mix(1.12, 0.72, gather),
        );
        let omega =
            mix(4.6, 2.2, soft) * (1.0 + 0.5 * self.burst) * (0.35 + 0.65 * motion.min(1.0));
        let groove = 1.0 - 0.8 * soft;
        for (i, o) in self.orbs.iter_mut().enumerate() {
            o.place.step(target[i], omega, dt);
            for k in 0..3 {
                // A burst never throws an orb out of the picture.
                o.place.x[k] = o.place.x[k].clamp([-5.0, -1.0, -2.5][k], [5.0, 2.2, 6.0][k]);
            }
            let parity = if i % 2 == 0 { 1.0 } else { -1.0 };
            let mut step = [0.085 * sway * parity * groove, 0.0, 0.0];
            match i {
                KICK => step[1] = -0.16 * o.punch,
                SNARE => step[1] = 0.18 * o.punch,
                HATS => step[0] += 0.10 * parity * o.punch,
                _ => step[1] = 0.10 * o.punch * groove,
            }
            o.step.step(mul(step, motion), 26.0, dt);
            // Turning: a slow roll at rest, faster with the voice, a kick of spin on the beat.
            let fast = (0.035 + 0.11 * o.level * o.open + 0.16 * o.punch * (1.0 - soft))
                * (0.3 + 0.7 * motion);
            let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
            o.spin[0] += f64::from(dt * fast * dir * mix(1.0, 0.7, soft) * (1.0 + 2.0 * gather));
            o.spin[1] = f64::from(0.045 * (drift + i as f32).sin() + 0.04);
            o.spin[2] += f64::from(dt * fast * 0.23);
            o.slide += f64::from(dt * (0.02 + 0.10 * o.level) * dir);
        }
    }

    /// Edge mode's dance: round the frame, a step per beat; a drop sets them racing.
    fn run_round(&mut self, step: f64, sway: f32, dt: f32) {
        let motion = self.knobs.0[2];
        let (soft, gather) = (self.soft, self.gather * motion.min(1.0));
        self.edge_turn += (step * f64::from((1.0 - soft) / 30.0)
            + f64::from(dt * (0.008 + 0.012 * soft + 0.30 * self.burst)))
            * f64::from(motion);
        let band = Rim::new(self.aspect);
        let size = 0.25 + 0.75 * self.knobs.0[1].min(1.2);
        let omega = mix(4.0, 2.0, soft) * (0.35 + 0.65 * motion.min(1.0));
        for (i, o) in self.orbs.iter_mut().enumerate() {
            let rank = edge::RANK[i];
            let place = edge::spacing(self.formation, rank, sway * motion);
            let home = edge::spacing(Formation::Stage, rank, 0.0);
            // Before a drop they bunch up behind the bass.
            let turns = mix(
                mix(home, place, motion.min(1.0)),
                0.04 * rank as f32,
                gather,
            );
            o.track.step([turns, 0.0, 0.0], omega, dt);
            let turns = fract(self.edge_turn + f64::from(o.track.x[0]));
            let thick = band.at(turns * band.len).2;
            let hop = if i == KICK { -0.3 } else { 0.3 } * o.punch * motion;
            o.track.x[1] = thick * hop;
            let grow = mix(mix(0.60, 0.75, soft), 1.0, o.open) * (1.0 + 0.15 * o.punch);
            o.radius = thick * edge::SIZE[i] * size * grow;
        }
    }

    // ---------------------------------------------------------------------------------------- links

    fn links(&mut self, dt: f32) {
        let mut landed = Vec::new();
        for c in &mut self.comets {
            let before = c.s;
            if c.held && c.s > 0.72 {
                // Still sounding: hover on, slower and slower.
                c.s += (0.97 - c.s) * ease(dt, 0.9);
            } else {
                c.s += dt / c.time.max(0.1);
            }
            if before < 1.0 && c.s >= 1.0 {
                landed.push((c.to, c.strength));
            }
        }
        self.comets.retain(|c| c.s < 1.0 + links::TAIL);
        for (i, k) in landed {
            self.orbs[i].hit = self.orbs[i].hit.max(0.7 * k);
            let (at, c) = (self.spot(i), self.colors.voice[i]);
            self.ground.ring(at, 0.35 * k, c);
        }

        // Crawling arcs: slow light between loud neighbours, only as hard as the music is.
        let want = smooth(0.35, 0.8, self.hard) * (0.45 + 0.55 * self.energy);
        let mut used: Vec<(usize, usize)> = self
            .arcs
            .iter()
            .filter(|a| a.level > 0.02)
            .map(|a| (a.a, a.b))
            .collect();
        for n in 0..ARCS {
            let mut arc = self.arcs[n];
            arc.age += f64::from(dt);
            let over = arc.age > arc.until;
            let gate = smooth(n as f32 * 0.28, n as f32 * 0.28 + 0.3, want);
            let to = if over { 0.0 } else { want * gate };
            let rise = dt / CRAWL_RISE_S;
            arc.level = if to > arc.level {
                (arc.level + rise).min(to)
            } else {
                arc.level + (to - arc.level) * ease(dt, 0.16)
            };
            if over && arc.level < 0.03 && gate > 0.0 {
                self.arc_count += 1;
                let seed = hash(self.arc_count, 17);
                let mut best = (0, 1, -1.0f32);
                for a in 0..NUM_VOICES {
                    for b in a + 1..NUM_VOICES {
                        let (oa, ob) = (&self.orbs[a], &self.orbs[b]);
                        let d = self.apart(a, b);
                        let k = (0.2 + oa.open * oa.presence)
                            * (0.2 + ob.open * ob.presence)
                            * (0.4 + h01(seed, (a * 8 + b) as u32))
                            / (1.2 + d);
                        if k > best.2 && !used.contains(&(a, b)) {
                            best = (a, b, k);
                        }
                    }
                }
                arc = Arc {
                    a: best.0,
                    b: best.1,
                    seed,
                    age: 0.0,
                    until: f64::from(mix(0.9, 1.9, h01(seed, 4))),
                    level: 0.0,
                };
                used.push((arc.a, arc.b));
            }
            self.arcs[n] = arc;
        }
        self.strike.age += f64::from(dt);
        self.strike.level *= (-dt / self.strike.tau.max(0.05)).exp();
        if self.strike.level < 0.01 {
            self.strike.level = 0.0;
        }
    }

    // -------------------------------------------------------------------------------------- drawing

    fn draw(&mut self) -> ScapeState {
        let [bright, _, motion, _, softness, landscape] = self.knobs.0;
        let mut state = ScapeState {
            active: true,
            // The renderer's exposure already carries the Director's master.
            master: 1.0,
            camera: if self.edge {
                // Frames the screen plane exactly.
                Camera::default()
            } else {
                dance::camera(fract(self.time * 0.02), motion.min(1.0), self.aspect)
            },
            ..ScapeState::default()
        };
        let band = self.edge.then(|| Rim::new(self.aspect));
        let mut pools = [Pool::default(); NUM_VOICES];
        for (i, o) in self.orbs.iter().enumerate() {
            let at = self.spot(i);
            self.bodies[i] = Body {
                at,
                r: o.radius,
                color: self.colors.voice[i],
            };
            pools[i] = Pool {
                at,
                color: self.colors.voice[i],
                level: o.light() * (o.radius / 0.5).min(1.6),
            };
        }
        let b = &self.bodies;
        let mut light = Light::new(&mut state);
        light.reserve = RESERVE;
        let ground = landscape * bright;
        if let Some(band) = &band {
            let color = self.colors.ground;
            edge::rail(&mut light, band, &self.ground, &pools, color, ground);
        } else {
            let color = self.colors.ground;
            (self.ground).draw(&mut light, &pools, color, self.aspect, ground);
        }

        let float = self.soft * softness;
        let mut n = 0;
        for x in 0..SINGERS.len() {
            for y in x + 1..SINGERS.len() {
                let st = self.strands[n];
                let phase = fract(self.strand_phase + n as f64 * 0.37);
                let sway = fract(self.time * 0.11 + n as f64 * 0.21);
                let level = st.level * softness * bright;
                joined(
                    &mut light,
                    &band,
                    &b[SINGERS[x]],
                    &b[SINGERS[y]],
                    0.35,
                    |l, a, b| {
                        links::strand(l, a, b, st.nodes, level, phase, sway);
                    },
                );
                n += 1;
            }
        }
        let ribbons = smooth(0.35, 0.85, self.soft) * softness * bright;
        for (n, i) in [PAD, VOCAL, LEAD, PAD, BASS].into_iter().enumerate() {
            let k = ribbons * (0.35 + 0.65 * self.orbs[i].open);
            if let Some(band) = &band {
                edge::ribbon(&mut light, band, &b[i], n as u32, self.time, k);
            } else {
                links::ribbon(&mut light, &b[i], n as u32 * 7 + 1, self.time, k);
            }
        }
        let specks = (0.15 + 0.85 * float) * softness.min(1.0) * bright;
        let voices = &self.colors.voice;
        if let Some(band) = &band {
            edge::motes(&mut light, band, voices, self.time, specks);
        } else {
            links::motes(&mut light, voices, self.time, specks, self.aspect);
        }
        for c in &self.comets {
            joined(&mut light, &band, &b[c.from], &b[c.to], 0.12, |l, a, b| {
                c.draw(l, a, b, bright);
            });
        }

        light.reserve = 0;
        let mut points = Vec::new();
        for (i, o) in self.orbs.iter().enumerate() {
            let mut body = b[i];
            if let Some(band) = &band {
                body.at = band.bend(body.at, 1.0);
            }
            let e = (o.light() + 0.10 * self.soft + 2.0 * self.flash * (0.25 + 0.75 * o.open))
                * bright
                * if self.edge { EDGE_GAIN } else { 1.0 };
            let amp =
                0.12 + (0.55 + 0.45 * self.hard) * o.level * (0.3 + 0.7 * o.open) + 0.6 * o.punch;
            o.figure
                .points(&o.shape, amp, fract(o.slide), o.punch, &mut points);
            let rot = Rot::new(
                // Rocking, never edge-on: the figure faces the viewer like a scope's screen.
                0.6 * (fract(o.spin[2]) * TAU).sin(),
                (o.spin[1] as f32) * TAU,
                fract(o.spin[0]) * TAU,
            );
            for p in &mut points {
                *p = rot.apply(*p);
            }
            // The newest pass burns, the older ones are ghosts; hot where the wave throws it outward.
            let hot = mix3(body.color, [1.0; 3], 0.35);
            let last = (points.len() - 1) as f32;
            let shade = |(k, p): (usize, &Vec3)| {
                let age = 1.0 - k as f32 / last;
                let lit = (0.28 + 0.72 * (1.0 - age) * (1.0 - age)) * (0.8 - 0.6 * p[2]);
                let out = smooth(0.85, 1.25, len(*p));
                let heat = unit01(0.5 * out + 0.35 * o.punch + 0.5 * self.flash);
                mul(mix3(body.color, hot, heat), lit)
            };
            let cols: Vec<_> = points.iter().enumerate().map(shade).collect();
            for p in &mut points {
                *p = mad(body.at, *p, body.r);
            }
            let width = [1.35, 1.05, 0.95, 0.85, 1.05, 1.05, 0.85][i];
            light.shaded(&points, 0.95 * e, width, |j| cols[j]);
            // The glow behind it.
            light.glow(
                body.at,
                body.r * 0.62,
                body.color,
                0.045 * e * (0.3 + 0.7 * o.open),
            );
            light.glow(
                body.at,
                body.r * 0.10,
                hot,
                0.5 * e * (0.15 + 0.85 * o.punch.max(0.5 * o.level)),
            );
        }
        self.mark = (state.strokes.len(), state.glows.len());
        self.draw_lightning(&mut state);
        state
    }

    fn draw_lightning(&self, state: &mut ScapeState) {
        let k = self.knobs.0[3].min(1.5) * self.knobs.0[0];
        let mut light = Light::new(state);
        let band = self.edge.then(|| Rim::new(self.aspect));
        let (b, spark) = (&self.bodies, self.colors.spark);
        let flare = |light: &mut Light, i: usize, r: f32, c, level| {
            let body = &b[i];
            let at = band.map_or(body.at, |band| band.bend(body.at, 1.0));
            light.glow(at, body.r * r, c, level);
        };
        let hit = self.strike.level;
        if hit > 0.0 && k > 0.0 {
            let n = self.strike.pairs.len();
            for (m, &(x, y)) in self.strike.pairs.iter().enumerate() {
                // Round the frame it runs from neighbour to neighbour, with the struck orb in the middle.
                let (x, y) = if self.edge {
                    let from = edge::RANK[x] + NUM_VOICES + m - n / 2;
                    let order = |k: usize| edge::ORDER[k % NUM_VOICES];
                    (order(from), order(from + 1))
                } else {
                    (x, y)
                };
                let bolt = Bolt {
                    seed: self.strike.seed.wrapping_add(m as u32 * 101),
                    age: self.strike.age,
                    level: STRIKE_LIGHT * hit * k,
                    power: hit.sqrt(),
                };
                joined(&mut light, &band, &b[x], &b[y], 0.45, |l, a, b| {
                    links::lightning(l, a, b, spark, bolt);
                });
                flare(&mut light, y, 0.9, b[y].color, 0.30 * hit * k);
            }
            if let Some(&(x, _)) = self.strike.pairs.first() {
                let c = mix3(b[x].color, spark, 0.4);
                flare(&mut light, x, 1.1, c, 0.45 * hit * k);
            }
        }
        for a in &self.arcs {
            let bolt = Bolt {
                seed: a.seed,
                age: a.age,
                level: CRAWL_LIGHT * a.level * k,
                power: 0.25 * a.level,
            };
            joined(&mut light, &band, &b[a.a], &b[a.b], 0.45, |l, a, b| {
                links::lightning(l, a, b, spark, bolt);
            });
        }
    }
}

/// Draw a link between two orbs: straight through the scene, or bent along the band in edge mode.
fn joined(
    light: &mut Light,
    band: &Option<Rim>,
    a: &Body,
    b: &Body,
    flat: f32,
    draw: impl FnOnce(&mut Light, &Body, &Body),
) {
    let Some(band) = band else {
        draw(light, a, b);
        return;
    };
    let mark = light.mark();
    draw(light, a, &band.beside(a, b));
    light.bend(mark, |p| band.bend(p, flat));
}

/// Deterministic per-event seed.
fn seed_of(e: &Event) -> u32 {
    let b = e.time.to_bits();
    hash(b as u32, (b >> 32) as u32)
}

#[cfg(test)]
mod tests;
