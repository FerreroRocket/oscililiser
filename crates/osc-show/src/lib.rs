//! Phase 14: the lighting desk. It is pure and deterministic, like osc-director (CLAUDE.md rule 2): it
//! never reads the clock, and the same inputs always give the same `RigState`.
//!
//! The desk runs a persistent rig (see [`osc_core::rig`]):
//! - **Physics** ([`physics`]): moving heads pan and tilt on damped springs with a maximum speed and
//!   acceleration (they overshoot a touch and settle); lasers smooth their pattern like galvos; dimmers have
//!   a fast attack and a configurable release. Nothing teleports.
//! - **Modulators:** audio features drive fixture parameters every frame (band envelopes → dimmers per
//!   group, tempo → speeds and chases, harshness → spread / shake / saturation, jitter → twitches, flow →
//!   long arcs and soft edges, bass → tunnel radius, active onset streams → fan count, sub history → the
//!   `Wave` laser).
//! - **Choreography:** events *push* fixtures (never spawn them); section looks, group behaviours with
//!   phase offsets, and an anti-repetition memory ([`look::Memory`]) choreograph the rig.
//!
//! The Director owns one `Desk` and puts its output in `SceneParams::rig`.

#![forbid(unsafe_code)]

mod layout;
pub mod look;
pub mod physics;
mod tint;
mod util;

#[cfg(test)]
mod tests;

pub use layout::{Group, Reserve, Spec, build as build_layout};
pub use look::{DimPattern, HeadMove, LaserMove, Look, Memory, WashMove};
pub use tint::{SoundTints, event_color};

use osc_core::config::{DeskConfig, ShowConfig};
use osc_core::rig::{
    Fixture, FixtureKind, Haze, LASER_WAVE_LEN, LaserPattern, LaserShape, MAX_FIXTURES,
    MAX_LASER_RAYS,
};
use osc_core::scene::Rgb;
use osc_core::{
    Band, Config, Contour, ElementSlot, Event, EventKind, MusicState, RigState, SceneColors,
    Section,
};
use physics::{Axis, AxisParams, Galvo, decay, dimmer};
use std::f32::consts::TAU;
use util::{aim_at, dir_from, fin, fin_rgb, hash2, pingpong, saturate, unit, vnoise, wrap_pi};

/// Where beams converge on an impact (in the audience space, in front of the screen).
const CONVERGE_AT: [f32; 3] = [0.0, -0.6, -2.6];
/// Shape changes fade the laser out and back in over this long. Seconds.
const SHAPE_FADE_S: f32 = 0.08;
/// A sweep is let go after this long even without a `SweepEnd`. Seconds.
const SWEEP_TIMEOUT_S: f64 = 6.0;
/// The `Wave` laser's history is sampled at this rate (32 samples ≈ 0.5 s). Hz.
const WAVE_RATE: f32 = 64.0;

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
}

#[derive(Debug, Clone)]
struct Unit {
    spec: Spec,
    pan: Axis,
    tilt: Axis,
    out_pan: f32,
    out_tilt: f32,
    level: f32,
    push: f32,
    nudge_pan: f32,
    nudge_tilt: f32,
    twinkle: f32,
    spread: Galvo,
    count: Galvo,
    amp: Galvo,
    rot_rate: Galvo,
    rot_offset: Galvo,
    rot_target: f32,
    beam: Galvo,
    soft: Galvo,
    rotation: f32,
    phase: f32,
    shape: LaserShape,
    fade: f32,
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
            pan: Axis::at(spec.home_pan),
            tilt: Axis::at(spec.home_tilt),
            out_pan: spec.home_pan,
            out_tilt: spec.home_tilt,
            level: 0.0,
            push: 0.0,
            nudge_pan: 0.0,
            nudge_tilt: 0.0,
            twinkle: 0.0,
            spread: Galvo::at(0.4),
            count: Galvo::at(3.0),
            amp: Galvo::at(0.0),
            rot_rate: Galvo::at(0.0),
            rot_offset: Galvo::at(0.0),
            rot_target: 0.0,
            beam: Galvo::at(beam),
            soft: Galvo::at(soft),
            rotation: 0.0,
            phase: 0.0,
            shape: LaserShape::Fan,
            fade: 1.0,
            color: [1.0; 3],
            tint: [1.0; 3],
            tint_age: f32::INFINITY,
        }
    }

    fn seed(&self) -> u64 {
        0x0F1C_7E00 + self.spec.position[0].to_bits() as u64 * 31 + self.spec.gi as u64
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

    fn hit(&mut self, amount: f32, tint: Option<Rgb>) {
        self.push = self.push.max(amount.clamp(0.0, 1.0));
        if let Some(c) = tint {
            self.tint = c;
            self.tint_age = 0.0;
        }
    }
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
    mids: f32,
    bass: f32,
    pad: f32,
    hats: f32,
    loud: f32,
    harsh: f32,
    jitter: f32,
    flow: f32,
    tension: f32,
    sub_fast: f32,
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
        let (_, lm, lms) = b(Band::LowMid);
        let (_, m, ms) = b(Band::Mid);
        let (_, hm, _) = b(Band::HighMid);
        let (_, sub, subs) = b(Band::Sub);
        let (_, bass, bs) = b(Band::Bass);
        let (_, pr, _) = b(Band::Presence);
        let (_, air, _) = b(Band::Air);
        let on = |x: f32| fin(x, 0.0, 1.0);
        let flow = env(&s.flow).2;
        Feat {
            mids: ((lm + m + hm) / 3.0 * 1.2 + 0.6 * on(s.onsets.snare)).min(1.0),
            bass: ((sub + bass) * 0.5 * 1.15 + 0.6 * on(s.onsets.kick)).min(1.0),
            pad: (((lms + ms) * 0.5) * (0.6 + 0.6 * flow) + 0.3 * env(&s.loudness).2).min(1.0),
            hats: ((pr + air) * 0.5 * 1.2 + 0.6 * on(s.onsets.hat)).min(1.0),
            loud: env(&s.loudness).2.min(1.0),
            harsh: env(&s.harshness).2.min(1.0),
            jitter: env(&s.jitter).2.min(1.0),
            flow: flow.min(1.0),
            tension: env(&s.tension).1.min(1.0),
            sub_fast: sub.min(1.0),
            bass_slow: ((subs + bs) * 0.5).min(1.0),
            silent: s.silent,
        }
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
    move_phase: f64,
    laser_phase: f64,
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
    // event state
    streams: [f32; 4],
    chase_extra: u64,
    hat_jit: f32,
    hat_count: u64,
    kick_imp: f32,
    sweep: Option<Sweep>,
    impact: Option<f64>,
    drop_pending: bool,
    puff: f32,
    // wave laser
    wave: [f32; LASER_WAVE_LEN],
    wave_acc: f32,
    ripple: f32,
}

impl Desk {
    /// A desk for this config. `aspect` is the output width / height (it sets the screen width in world space).
    pub fn new(config: &Config, aspect: f32) -> Desk {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            16.0 / 9.0
        };
        let units = build_layout(config.show.layout, aspect)
            .into_iter()
            .map(Unit::new)
            .collect();
        let memory = Memory::default();
        let look = memory.choose(&Look::default(), Section::Intro, true, 0.3, 0x14B);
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
            move_phase: 0.0,
            laser_phase: 0.0,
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
            streams: [0.0; 4],
            chase_extra: 0,
            hat_jit: 0.0,
            hat_count: 0,
            kick_imp: 0.0,
            sweep: None,
            impact: None,
            drop_pending: false,
            puff: 0.0,
            wave: [0.0; LASER_WAVE_LEN],
            wave_acc: 0.0,
            ripple: 0.0,
        }
    }

    /// Apply a changed config live (layout changes rebuild the rig; everything else glides).
    pub fn set_config(&mut self, config: &Config) {
        if config.show.layout != self.show.layout {
            self.units = build_layout(config.show.layout, self.aspect)
                .into_iter()
                .map(Unit::new)
                .collect();
            self.snap_colors = true;
        }
        self.show = config.show.clone();
        self.cfg = config.show.desk.clone();
        self.tints = SoundTints::new(&config.color);
    }

    /// Phase 14D: the output's aspect ratio changed (a resize, edge/fullscreen mode). The screen width in
    /// world space follows it, so the rig is rebuilt for the new width; the look, clocks and memory carry on.
    pub fn set_aspect(&mut self, aspect: f32) {
        if !(aspect.is_finite() && aspect > 0.0) || (aspect - self.aspect).abs() < 1e-4 {
            return;
        }
        self.aspect = aspect;
        self.units = build_layout(self.show.layout, aspect)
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
        }
    }

    fn active_streams(&self) -> u32 {
        self.streams.iter().filter(|a| **a > 1.0).count() as u32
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
        let bar_before = self.bar_pos.floor();
        if self.locked {
            let bp = f64::from(fin(state.bar_phase, 0.0, 0.999_999));
            let frac = self.bar_pos - bar_before;
            let mut nb = bar_before + bp;
            if bp + 0.5 < frac {
                nb += 1.0;
            }
            self.bar_pos = nb.max(self.bar_pos);
        } else {
            self.bar_pos += f64::from(dt * tactus_bps / 4.0);
        }
        let downbeat = self.bar_pos.floor() > bar_before;
        let beat_pos = self.bar_pos * 4.0;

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
        self.hat_jit *= decay(0.1, dt);
        self.kick_imp *= decay(0.15, dt);
        self.puff *= decay(c.puff_decay_s.max(0.05), dt);
        let push_k = decay(c.push_decay_ms.max(1.0) / 1000.0, dt);
        let nudge_k = decay(0.25, dt);
        for u in &mut self.units {
            u.push *= push_k;
            u.twinkle *= decay(0.06, dt);
            u.nudge_pan *= nudge_k;
            u.nudge_tilt *= nudge_k;
            u.tint_age += dt;
        }

        // ---- section tracking
        // The analyser's section is the authority; a return to the current section cancels a pending change.
        if state.section == self.section {
            self.pending_section = None;
        } else if state.section == Section::Drop {
            self.drop_pending = true;
        } else {
            self.pending_section = Some(state.section);
        }

        // ---- events push fixtures
        for e in events {
            self.event(e, time, tactus_bps);
        }

        // ---- choreography
        let in_drop_hold = self.section == Section::Drop && self.look_bars < c.drop_hold_bars;
        if self.drop_pending && in_drop_hold {
            // The same drop announced again (DropStart and the section change, or a flapping detector).
            self.drop_pending = false;
            if self.pending_section == Some(Section::Drop) {
                self.pending_section = None;
            }
        }
        if self.drop_pending {
            let ph = self.bar_pos.fract();
            if downbeat || !self.locked || ph < 0.08 {
                self.drop_pending = false;
                self.pending_section = None;
                self.section = Section::Drop;
                self.new_look(true, novelty);
                // Everything to the drop look on the downbeat: fan out from the centre and hit.
                self.impact = Some(time - f64::from(c.converge_beats.max(0.0) / felt_bps));
                for u in &mut self.units {
                    u.hit(0.95, None);
                }
            }
        }
        if downbeat {
            self.look_bars += 1;
            // A section change programs a fresh look, but only once the current look has held
            // `section_hold_bars` (`drop_hold_bars` for a drop look): section detectors can flap.
            // Entering a drop never waits (see above).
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

        // ---- behaviour phases (tempo → speed; flow → long arcs; build → acceleration)
        let (sec_level, sec_speed, sec_haze) = look::section_scales(self.section);
        let build = if self.section == Section::BuildUp {
            f.tension
        } else {
            0.0
        };
        let speed = sec_speed * (1.0 + build) * (1.0 + 0.3 * f.jitter) / (1.0 + 0.8 * f.flow);
        let mv = self.movement;
        self.move_phase += f64::from(dt * felt_bps / 8.0 * speed * (0.25 + 0.75 * mv));
        self.laser_phase += f64::from(dt * felt_bps / 4.0 * speed * (0.25 + 0.75 * mv));

        // ---- wave laser: the recent sub/bass shape (derived from the envelope history; MusicState
        // carries no raw samples), with a ripple at the sub pitch.
        self.wave_acc += dt * WAVE_RATE;
        let sub_now = fin(state.bands[Band::Sub as usize].value, 0.0, 1.5)
            + 0.5 * fin(state.bands[Band::Bass as usize].value, 0.0, 1.5);
        while self.wave_acc >= 1.0 {
            self.wave_acc -= 1.0;
            self.wave.rotate_left(1);
            self.wave[LASER_WAVE_LEN - 1] = sub_now;
        }
        let pitch = if fin(state.sub_pitch_conf, 0.0, 1.0) > 0.3 {
            fin(state.sub_pitch_hz, 20.0, 200.0)
        } else {
            40.0
        };
        self.ripple = (self.ripple + dt * pitch / 40.0 * 1.5).rem_euclid(1.0);

        // ---- shared modulators
        let act = (0.4 + f.loud).clamp(0.0, 1.0);
        let idle = c.idle_motion.clamp(0.0, 1.0);
        let amp = mv * (idle + (1.0 - idle) * act) * (1.0 + 0.5 * f.flow);
        let quiet = if f.silent { 0.25 } else { 1.0 };
        let edge = if edge_mode {
            c.edge_bias.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let head_p = AxisParams {
            omega: TAU * c.head_freq_hz.max(0.01),
            zeta: c.head_damping.max(0.05),
            vmax: c.head_max_speed.max(0.01),
            amax: c.head_max_accel.max(0.01),
        };
        let wash_p = AxisParams {
            omega: head_p.omega * 0.6,
            ..head_p
        };
        let laser_p = AxisParams {
            omega: TAU * (c.galvo_hz * 0.5).max(0.05),
            zeta: 0.9,
            vmax: head_p.vmax * 3.0,
            amax: head_p.amax * 4.0,
        };
        let galvo_w = TAU * c.galvo_hz.max(0.05);
        let streams = self.active_streams() as f32;
        let impact = self.impact.map(|t0| {
            let t = (time - t0).max(0.0) as f32;
            let conv = c.converge_beats.max(0.0) / felt_bps;
            let fan = c.fanout_beats.max(0.01) / felt_bps;
            if t < conv {
                (1.0, 0.0)
            } else {
                (0.0, (1.0 - (t - conv) / fan).max(0.0))
            }
        });
        if impact.is_some_and(|(w, fo)| w == 0.0 && fo == 0.0) {
            self.impact = None;
        }
        let (conv_w, fan_f) = impact.unwrap_or((0.0, 0.0));
        let look = self.look;
        let step8 = (beat_pos * 2.0).floor().max(0.0) as u64 + self.chase_extra;
        let step16 = (beat_pos * 4.0).floor().max(0.0) as u64 + self.chase_extra;
        let sat = 0.8 + 0.5 * f.harsh;
        let wave_shape = self.wave_shape(f.sub_fast);
        let snap = std::mem::take(&mut self.snap_colors);
        let tint_hold = c.tint_hold_ms.max(0.0) / 1000.0;

        for u in &mut self.units {
            let s = u.spec;
            let seed = u.seed();
            let gn = s.gn.max(1);
            let gi_rot = (s.gi + usize::from(look.rotate)) % gn;
            let lit = if (gi_rot % 3) < usize::from(look.density) {
                1.0
            } else {
                0.0
            };

            // -- aim targets
            let (mut bp, mut bt) = match s.group {
                Group::Heads | Group::NearHeads => {
                    let near = s.group == Group::NearHeads;
                    let ph = self.move_phase + if near { 0.25 } else { 0.0 };
                    let (p, t) = head_move(look.head, s.side, s.gi, gn, ph, seed);
                    if near { (-p, t) } else { (p, t) }
                }
                Group::FloorLasers | Group::TrussLasers => {
                    laser_move(look.laser, s.side, s.gi, self.laser_phase)
                }
                Group::Washes | Group::Uplights => (
                    0.15 * vnoise(seed, self.move_phase * 0.7),
                    0.08 * vnoise(seed ^ 0x77, self.move_phase * 0.5),
                ),
            };
            bp *= amp;
            bt *= amp;
            // Idle wander (time-based, never stops).
            bp += idle * 0.25 * vnoise(seed ^ 0x1D1E, time * 0.11);
            bt += idle * 0.12 * vnoise(seed ^ 0x2D2E, time * 0.09);
            if u.is_head() {
                // Build-ups tilt the heads up as the tension rises.
                bt += 0.5 * build;
            }
            // Sweep whips.
            if let Some(sw) = self.sweep {
                let whips = if look.whip_lasers {
                    u.is_laser()
                } else {
                    u.is_head()
                };
                if whips {
                    let a = (time - sw.start) as f32;
                    bp += if a < 0.12 { -0.45 } else { 0.8 } * sw.sign;
                    bt += 0.25 * sw.sign;
                }
            }
            // Edge mode: steer out towards the screen edges.
            bp += edge * 0.7 * u.outward();
            if u.is_head() {
                bt += 0.2 * edge;
            }
            let mut pan_t = s.home_pan + bp + u.nudge_pan;
            let mut tilt_t = s.home_tilt + bt + u.nudge_tilt;
            // Impact: converge, then fan out.
            if conv_w > 0.0 && !u.is_wash() {
                let (cp, ct) = aim_at(s.position, CONVERGE_AT);
                pan_t += wrap_pi(cp - pan_t) * 0.85 * conv_w;
                tilt_t += (ct - tilt_t) * 0.85 * conv_w;
            }
            if fan_f > 0.0 {
                pan_t += 0.6 * fan_f * u.outward();
                tilt_t += 0.25 * fan_f;
            }
            pan_t = s.home_pan + (pan_t - s.home_pan).clamp(-2.0, 2.0);
            tilt_t = tilt_t.clamp(-1.55, 1.2);

            let p = match u.spec.kind {
                FixtureKind::Laser => laser_p,
                FixtureKind::Wash => wash_p,
                _ => head_p,
            };
            u.pan.step(pan_t, &p, dt);
            u.tilt.step(tilt_t, &p, dt);
            // Micro motion: harshness shakes, jitter twitches (16th-note-rate noise).
            let shake = c.shake_rad * f.harsh * mv;
            let twitch = c.twitch_rad * f.jitter * mv;
            let mp = shake * vnoise(seed ^ 0x5A, time * 9.0)
                + twitch * vnoise(seed ^ 0x7A, beat_pos * 4.0);
            let mt = shake * vnoise(seed ^ 0x5B, time * 8.3)
                + twitch * vnoise(seed ^ 0x7B, beat_pos * 4.0 + 0.5);
            let lim = p.vmax * dt;
            u.out_pan += (u.pan.x + mp - u.out_pan).clamp(-lim, lim);
            u.out_tilt += (u.tilt.x + mt - u.out_tilt).clamp(-lim, lim);

            // -- dimmer targets: each group follows its band
            let (env_v, mask) = match s.group {
                Group::Heads | Group::NearHeads => (
                    f.mids,
                    lit * dim_mask(look.dim, gi_rot, gn, beat_pos, step8, step16, build),
                ),
                Group::FloorLasers => (f.bass, lit.max(0.35)),
                Group::TrussLasers => (f.hats.max(f.loud * 0.6), lit.max(0.3)),
                Group::Washes | Group::Uplights => (f.pad, wash_mask(look.wash, s.gi, beat_pos)),
            };
            let lvl = c.idle_level + (1.0 - c.idle_level) * (env_v * 1.2).min(1.0);
            let target = (sec_level * mask * lvl * quiet).clamp(0.0, 1.0);
            let rel = if u.is_wash() {
                c.wash_release_ms
            } else {
                c.dimmer_release_ms
            };
            u.level = dimmer(
                u.level,
                target,
                c.dimmer_attack_ms / 1000.0,
                rel.max(1.0) / 1000.0,
                dt,
            );

            // -- laser pattern
            if u.is_laser() {
                let want = if s.group == Group::TrussLasers {
                    look.truss_shape
                } else {
                    look.shape
                };
                if want != u.shape {
                    u.fade -= dt / SHAPE_FADE_S;
                    if u.fade <= 0.0 {
                        u.fade = 0.0;
                        u.shape = want;
                    }
                } else {
                    u.fade = (u.fade + dt / SHAPE_FADE_S).min(1.0);
                }
                let truss = s.group == Group::TrussLasers;
                let mut n = c.min_rays + c.rays_per_stream * streams + 2.0 * self.hat_jit;
                if truss {
                    n *= 0.75;
                }
                n *= 0.6 + 0.4 * f32::from(look.density) / 3.0;
                n += 6.0 * fan_f;
                u.count
                    .step(n.clamp(1.0, MAX_LASER_RAYS as f32), galvo_w, dt);
                let spread = match u.shape {
                    LaserShape::Fan => 0.35 + 0.35 * f.harsh + 0.25 * f.loud,
                    LaserShape::Tunnel => 0.18 + 0.5 * f.bass_slow + self.kick_imp,
                    LaserShape::Sheet => 0.9 + 0.2 * f.harsh,
                    LaserShape::Wave => 0.7 + 0.2 * f.harsh,
                    LaserShape::Single => 0.0,
                } + 0.4 * fan_f;
                u.spread.step(spread.clamp(0.0, 2.6), galvo_w, dt);
                let amp_t = match u.shape {
                    LaserShape::Sheet => 0.05 + 0.1 * f.flow,
                    LaserShape::Wave => 0.06 + 0.2 * f.sub_fast,
                    _ => 0.0,
                };
                u.amp.step(amp_t, galvo_w, dt);
                let dir = if s.gi % 2 == 0 { 1.0 } else { -1.0 };
                let rr = if look.laser == LaserMove::Rotate {
                    (0.8 + 1.2 * f.loud) * felt_bps * 0.5 * dir
                } else {
                    0.12 * dir
                } * (0.3 + 0.7 * mv);
                u.rot_rate.step(rr, galvo_w * 0.5, dt);
                u.rotation = (u.rotation + u.rot_rate.x * dt).rem_euclid(TAU);
                if u.shape == LaserShape::Sheet {
                    u.phase =
                        (u.phase + dt * (0.15 + 0.35 * f.flow) * (0.3 + 0.7 * mv)).rem_euclid(1.0);
                }
            }
            u.rot_offset.step(u.rot_target, galvo_w, dt);

            // -- beam shape: flow → soft and wide, harshness → tight
            let (bt_, st_) = if u.is_wash() {
                (0.7 + 0.15 * f.flow, 0.85)
            } else {
                (0.08 + 0.1 * f.flow - 0.03 * f.harsh, 0.15 + 0.5 * f.flow)
            };
            u.beam.step(bt_, galvo_w * 0.3, dt);
            u.soft.step(st_, galvo_w * 0.3, dt);

            // -- colour
            let slot_color = |slot: ElementSlot| colors.elements[slot as usize];
            let mut base = match s.group {
                Group::Heads | Group::NearHeads => {
                    let flip = (s.group == Group::NearHeads) ^ look.color_swap;
                    if (s.gi % 2 == 0) ^ flip {
                        slot_color(ElementSlot::SpotBeam)
                    } else {
                        slot_color(ElementSlot::Spotlight)
                    }
                }
                Group::FloorLasers => slot_color(ElementSlot::Lasers),
                Group::TrussLasers => slot_color(ElementSlot::SplitLaser),
                Group::Washes | Group::Uplights => osc_core::color::mix_rgb(
                    slot_color(ElementSlot::Accent),
                    slot_color(ElementSlot::Background),
                    c.wash_background_mix.clamp(0.0, 1.0),
                ),
            };
            if self.sweep.is_some()
                && (if look.whip_lasers {
                    u.is_laser()
                } else {
                    u.is_head()
                })
            {
                base = osc_core::color::mix_rgb(base, slot_color(ElementSlot::Sweeps), 0.7);
            }
            let base = fin_rgb(base);
            if snap {
                u.color = base;
            } else {
                u.color = osc_core::color::mix_rgb(u.color, base, 1.0 - decay(0.3, dt));
            }
        }

        // ---- output
        let mut rig = RigState {
            style: self.show.style,
            count: self.units.len().min(MAX_FIXTURES) as u8,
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
        for (i, (u, fx)) in self.units.iter().zip(rig.fixtures.iter_mut()).enumerate() {
            let s = u.spec;
            let twinkle = if u.is_laser() {
                1.0 - c.hat_twinkle.clamp(0.0, 1.0)
                    * u.twinkle
                    * (0.5 + 0.5 * vnoise(u.seed() ^ 0x7111, time * 40.0))
            } else {
                1.0
            };
            let centre = 1.0 - 0.4 * edge * (1.0 - s.side.abs());
            let intensity =
                (u.level.max(u.push) * twinkle * u.fade * energy * centre).clamp(0.0, 1.0);
            let tint_mix = if u.tint_age <= tint_hold {
                0.85
            } else {
                0.85 * (1.0 - (u.tint_age - tint_hold) / 0.3).max(0.0)
            };
            let color = osc_core::color::mix_rgb(u.color, u.tint, tint_mix);
            let mut laser = LaserPattern::default();
            if u.is_laser() {
                laser = LaserPattern {
                    shape: u.shape,
                    count: u.count.x.round().clamp(1.0, MAX_LASER_RAYS as f32) as u8,
                    spread: fin(u.spread.x, 0.0, 2.9),
                    rotation: wrap_pi(u.rotation + u.rot_offset.x),
                    phase: fin(u.phase, 0.0, 1.0),
                    amplitude: fin(u.amp.x, 0.0, 0.5),
                    wave: if u.shape == LaserShape::Wave {
                        wave_shape
                    } else {
                        [0.0; LASER_WAVE_LEN]
                    },
                };
            }
            *fx = Fixture {
                kind: s.kind,
                id: i as u8,
                position: s.position,
                direction: dir_from(fin(u.out_pan, -10.0, 10.0), fin(u.out_tilt, -1.6, 1.6)),
                color: fin_rgb(saturate(fin_rgb(color), sat)),
                intensity: fin(intensity, 0.0, 1.0),
                beam_angle: fin(u.beam.x, 0.02, 1.2),
                softness: fin(u.soft.x, 0.0, 1.0),
                laser,
            };
        }
        rig
    }

    fn wave_shape(&self, sub_fast: f32) -> [f32; LASER_WAVE_LEN] {
        let mean = self.wave.iter().sum::<f32>() / LASER_WAVE_LEN as f32;
        let peak = self
            .wave
            .iter()
            .map(|x| (x - mean).abs())
            .fold(0.05f32, f32::max);
        let mut out = [0.0; LASER_WAVE_LEN];
        for (i, (o, w)) in out.iter_mut().zip(self.wave.iter()).enumerate() {
            let ripple =
                (TAU * (i as f32 / LASER_WAVE_LEN as f32 * 3.0 + self.ripple)).sin() * sub_fast;
            *o = fin(0.7 * (w - mean) / peak + 0.3 * ripple, -1.0, 1.0);
        }
        out
    }

    fn new_look(&mut self, fresh: bool, novelty: f32) {
        let seed = hash2(0x14B0_0000, u64::from(self.looks_used));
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
    }

    /// The fixtures (indices) of these groups, or all fixtures if the rig has none of them.
    fn members(&self, groups: &[Group]) -> Vec<usize> {
        let v: Vec<usize> = (0..self.units.len())
            .filter(|&i| groups.contains(&self.units[i].spec.group))
            .collect();
        if v.is_empty() {
            (0..self.units.len()).collect()
        } else {
            v
        }
    }

    fn hit_groups(&mut self, groups: &[Group], amount: f32, tint: Option<Rgb>) {
        for i in self.members(groups) {
            self.units[i].hit(amount, tint);
        }
    }

    fn event(&mut self, e: &Event, time: f64, tactus_bps: f32) {
        let s = fin(e.strength, 0.0, 1.0);
        let tint = self.tints.color_for(e);
        let (kick, snare, twinkle, tunnel_kick) = (
            self.cfg.kick_push,
            self.cfg.snare_push,
            self.cfg.hat_twinkle,
            self.cfg.tunnel_kick,
        );
        const HEADS: &[Group] = &[Group::Heads, Group::NearHeads];
        const FLOOR: &[Group] = &[Group::FloorLasers];
        const LASERS: &[Group] = &[Group::FloorLasers, Group::TrussLasers];
        const WASH: &[Group] = &[Group::Washes, Group::Uplights];
        match e.kind {
            EventKind::Kick => {
                self.streams[0] += 1.0;
                self.hit_groups(FLOOR, kick * (0.6 + 0.4 * s), tint);
                self.kick_imp = self.kick_imp.max(tunnel_kick * (0.5 + 0.5 * s));
            }
            EventKind::Snare => {
                self.streams[1] += 1.0;
                self.hit_groups(HEADS, snare * (0.6 + 0.4 * s), tint);
                self.chase_extra += 1;
            }
            EventKind::Hat => {
                self.streams[2] += 1.0;
                self.hat_count += 1;
                self.hat_jit = if hash2(0x4A7, self.hat_count) & 1 == 0 {
                    1.0
                } else {
                    -1.0
                };
                for i in self.members(LASERS) {
                    let u = &mut self.units[i];
                    u.twinkle = 1.0;
                    if tint.is_some() {
                        u.hit(twinkle * 0.5 * s, tint);
                    }
                }
            }
            EventKind::Onset => {
                self.streams[3] += 1.0;
                self.hit_groups(&[Group::TrussLasers], 0.35 + 0.3 * s, tint);
            }
            EventKind::Crash => self.hit_groups(WASH, 0.6 + 0.4 * s, tint),
            EventKind::PatternHit { stream } => {
                let k = usize::from(stream.min(3));
                self.streams[k] += 1.0;
                // The groove slot this hit sits on decides the fixture: the same slot lights the same
                // fixture the same way, every bar, whatever the look.
                let bar_len = 4.0 / f64::from(tactus_bps.max(0.1));
                let at = if e.time.is_finite() { e.time } else { time };
                let ph = (self.bar_pos.fract() - (time - at) / bar_len).rem_euclid(1.0);
                let slot = ((ph * 16.0).round() as u64) % 16;
                let groups: &[Group] = match k {
                    0 => &[Group::FloorLasers, Group::Uplights],
                    1 => HEADS,
                    2 => &[Group::TrussLasers, Group::FloorLasers],
                    _ => HEADS,
                };
                let m = self.members(groups);
                let h = hash2(0x5107 + k as u64, slot);
                let i = m[(h % m.len() as u64) as usize];
                let u = &mut self.units[i];
                u.hit(0.55 + 0.4 * s, tint);
                u.nudge_tilt += (unit(hash2(h, 1)) - 0.5) * 0.2;
                u.nudge_pan += (unit(hash2(h, 2)) - 0.5) * 0.2;
            }
            EventKind::SweepStart { rising } => {
                self.sweep = Some(Sweep {
                    sign: if rising { 1.0 } else { -1.0 },
                    start: time,
                });
                let g: &[Group] = if self.look.whip_lasers { LASERS } else { HEADS };
                self.hit_groups(g, 0.5 + 0.4 * s, tint);
            }
            EventKind::SweepEnd => self.sweep = None,
            EventKind::SubReturn => {
                self.impact = Some(time);
                for u in &mut self.units {
                    u.hit(0.6 + 0.4 * s, tint);
                }
            }
            EventKind::DropStart => {
                self.puff = 1.0;
                self.drop_pending = true;
                if tint.is_some() {
                    for u in &mut self.units {
                        u.hit(0.0, tint);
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
            EventKind::Shape { id, contour } => {
                let m: Vec<usize> = (0..self.units.len())
                    .filter(|&i| self.units[i].spec.reserve == Reserve::Shape)
                    .collect();
                if let Some(&i) = m.get(usize::from(id) % m.len().max(1)) {
                    let u = &mut self.units[i];
                    u.hit(0.6 + 0.4 * s, tint);
                    let zig = if id % 2 == 0 { 0.25 } else { -0.25 };
                    match contour {
                        Contour::Rising => u.nudge_tilt += 0.35,
                        Contour::Falling => u.nudge_tilt -= 0.35,
                        Contour::Arch => u.nudge_pan += 0.3,
                        Contour::Dip => u.nudge_pan -= 0.3,
                        Contour::Zigzag => u.nudge_pan += zig,
                        Contour::Flat => {}
                    }
                }
            }
            EventKind::Motif { id } => {
                let m: Vec<usize> = (0..self.units.len())
                    .filter(|&i| self.units[i].spec.reserve == Reserve::Motif)
                    .collect();
                if let Some(&i) = m.get(usize::from(id) % m.len().max(1)) {
                    let u = &mut self.units[i];
                    u.hit(0.6 + 0.4 * s, tint);
                    // Each motif rolls its laser to its own angle (galvo-smoothed), the same every time.
                    u.rot_target = (f32::from(id) * 0.9).rem_euclid(TAU) - TAU * 0.5;
                }
            }
            EventKind::Silence | EventKind::Resume => {}
        }
    }
}

/// Head motion offsets (pan, tilt) in radians, before the amplitude scale.
fn head_move(m: HeadMove, side: f32, gi: usize, gn: usize, ph: f64, seed: u64) -> (f32, f32) {
    let p = (ph.rem_euclid(1.0)) as f32;
    let sgn = if side < 0.0 { -1.0 } else { 1.0 };
    let w = |k: f32, off: f32| (TAU * (k * p + off)).sin();
    match m {
        HeadMove::Mirror => (0.55 * w(1.0, 0.0) * sgn, 0.25 * w(2.0, 0.0)),
        HeadMove::FanOut => {
            let open = 0.5 + 0.5 * w(1.0, 0.0);
            (side * 0.75 * open, 0.3 * (open - 0.5))
        }
        HeadMove::Ballyhoo => (
            0.6 * vnoise(seed ^ 0xBA11, ph * 1.7),
            0.35 * vnoise(seed ^ 0xBA12, ph * 1.3),
        ),
        HeadMove::Circle => {
            let a = gi as f32 / gn as f32;
            (0.4 * w(1.0, a + 0.25), 0.25 * w(1.0, a))
        }
        HeadMove::TiltWave => (0.15 * side + 0.1 * w(1.0, 0.0), 0.4 * w(1.0, -side * 0.5)),
        HeadMove::Crossfire => (-side * 0.7 * (0.5 + 0.5 * w(1.0, 0.0)), 0.15 * w(2.0, 0.0)),
    }
}

/// Laser aim offsets (pan, tilt).
fn laser_move(m: LaserMove, side: f32, gi: usize, ph: f64) -> (f32, f32) {
    let p = (ph.rem_euclid(1.0)) as f32;
    let sgn = if side < 0.0 { -1.0 } else { 1.0 };
    let w = |k: f32, off: f32| (TAU * (k * p + off)).sin();
    match m {
        LaserMove::Sweep => (0.35 * w(1.0, gi as f32 * 0.13), 0.08 * w(2.0, 0.0)),
        LaserMove::Rotate => (0.1 * w(1.0, 0.0), 0.05 * w(1.0, 0.25)),
        LaserMove::Mirror => (0.35 * w(1.0, 0.0) * sgn, 0.1 * w(2.0, 0.0)),
        LaserMove::Scan => (0.08 * side, 0.25 * w(1.0, -side * 0.25)),
    }
}

/// Head dimmer pattern for fixture `gi` (rotated) of `gn`.
fn dim_mask(
    d: DimPattern,
    gi: usize,
    gn: usize,
    beat_pos: f64,
    step8: u64,
    step16: u64,
    build: f32,
) -> f32 {
    let chase = |step: u64, n: usize, i: usize| match pingpong(step, n).abs_diff(i) {
        0 => 1.0,
        1 => 0.3,
        _ => 0.08,
    };
    match d {
        DimPattern::All => 1.0,
        // Build-ups speed the 8th chase up to 16ths as the tension rises.
        DimPattern::Chase8 => chase(if build > 0.5 { step16 } else { step8 }, gn, gi),
        DimPattern::Chase16 => chase(step16, gn, gi),
        DimPattern::Alternate => {
            if (beat_pos.floor().max(0.0) as usize + gi) % 2 == 0 {
                1.0
            } else {
                0.25
            }
        }
        DimPattern::OutsideIn => {
            let half = gn.div_ceil(2);
            let k = gi.min(gn - 1 - gi);
            chase(step8, half, k)
        }
        DimPattern::Wave => {
            0.55 + 0.45 * (TAU * ((beat_pos / 4.0).fract() as f32 - gi as f32 / gn as f32)).sin()
        }
    }
}

/// Wash dimmer pattern.
fn wash_mask(m: WashMove, gi: usize, beat_pos: f64) -> f32 {
    match m {
        WashMove::Breathe => {
            0.6 + 0.4 * (TAU * ((beat_pos / 8.0).fract() as f32 + gi as f32 * 0.25)).sin()
        }
        WashMove::Chase => {
            if (beat_pos.floor().max(0.0) as usize + gi) % 2 == 0 {
                1.0
            } else {
                0.35
            }
        }
        WashMove::Drift => 0.8,
    }
}
