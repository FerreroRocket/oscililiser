//! PURE director: a stream of `MusicState` in, `SceneParams` out (what the visuals should do). PLAN §3.3.
//!
//! Call [`Director::direct`] (or the free function [`direct`]) once per rendered frame with the latest
//! analyser state, the events that arrived since the previous frame, the frame's stream time and `dt`.
//! The Director is deterministic: it reads no clock and uses no randomness beyond seeds derived from
//! its inputs, so identical input sequences give identical `SceneParams` (CLAUDE.md rule 2).
//!
//! What it does:
//! - **Moods** ([`MoodWeights`]): FlowScope, JitterZigzag, HarshAcid, Calm and Drop, crossfaded from
//!   `flow`, `jitter`, `harshness` and `section` over `director.mood_crossfade_s`. A drop snaps in at once.
//! - **Dynamics budgeting**: breakdowns and build-ups run at `director.calm_master` brightness with a
//!   tension shimmer, grooves at `groove_master`, drops at full, so the drop has contrast to hit against.
//! - **Confidence gating**: when `tempo_conf` is low the beat clock's `lock` fades to 0 and beat-locked
//!   flashes give way to purely reactive ones.
//! - **Springs**: every continuous visual parameter is smoothed by a critically damped spring whose
//!   stiffness comes from `[director.springs]`.
//! - **Strobe**: all flashes are requested from the one [`FlashLimiter`] (CLAUDE.md rule 6); its output is
//!   the only thing ever written to `SceneParams::strobe.level`.
//! - **Light show** (Phase 14D): the Director owns the lighting desk ([`osc_show::Desk`]). Each frame it
//!   gets the state, the events the queue releases this frame (at their `time`), the resolved colours and
//!   the edge mode, and its rig goes in `SceneParams::rig`. In the Stage, Hybrid and Scope styles the rig
//!   replaces the spawned accents (lasers, split lasers, spotlights, spot beams, sweeps, flares); Classic
//!   keeps them and has an empty rig. `rig.master` is capped from the renderer's stage-luminance report
//!   ([`Director::set_stage_luminance`], see `stage_guard.rs`) so a beam in the eye obeys rule 6 too.

mod accents;
pub mod beat;
mod colors;
pub mod flash;
mod gate;
pub mod spring;
mod stage_guard;
mod sweeps;

use osc_core::VoiceFrame;
use osc_core::config::{DirectorConfig, FlashConfig, Palettes, RenderConfig};
use osc_core::rig::{FixtureKind, RigState, ShowStyle};
use osc_core::scape::{ScapeGate, ScapeState};
use osc_core::scene::{
    BassBody, Beam, Echo, Harsh, Lasers, Lissajous, MoodWeights, Phosphor, Post, Scope, Spawn,
    SpawnKind, Spotlights, Strobe, Zigzag,
};
use osc_core::{
    Band, Config, Event, EventKind, MusicState, Palette, PaletteColors, SceneParams, Section,
};
use osc_scape::Scape;

use accents::{Accents, SeedTag, gap_s, pattern_seed};
pub use flash::{FlashLimiter, FlashRequest, FlashSource};
use gate::Gate;
use osc_show::Desk;
use spring::SpringBank;
use stage_guard::StageGuard;
pub use stage_guard::StageReport;
use sweeps::SweepState;

/// Runtime switches the app changes without touching the config (hotkeys, tray, display mode).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controls {
    /// Active palette.
    pub palette: Palette,
    /// Runtime strobe toggle. ANDed with `config.flash.strobe_enabled`; either one off means no flashes.
    pub strobe_enabled: bool,
    /// Edge mode: flashes only the frame strips, and `display.edge.intensity_cap` caps the master.
    pub edge_mode: bool,
    /// Fraction of the screen the edge strips cover (for the FlashLimiter's large-area rule). 0..1.
    pub edge_area: f32,
}

/// The Director's memory between frames.
#[derive(Debug, Clone)]
pub struct Director {
    cfg: DirectorConfig,
    flash_cfg: FlashConfig,
    palettes: Palettes,
    render: RenderConfig,
    beats_per_bar: u32,
    sub_min_conf: f32,
    edge_cap: f32,
    /// `show.edge_intensity`, for the Oscilliscape (the desk has its own copy).
    edge_level: f32,
    controls: Controls,
    limiter: FlashLimiter,
    /// Current mood weights: flow, jitter, harsh, calm, drop.
    moods: [f32; 5],
    springs: SpringBank,
    drop_impulse: f32,
    kick_impulse: f32,
    snare_impulse: f32,
    hat_impulse: f32,
    /// Seconds since the ghosts were told to shatter; negative = not shattering.
    shatter_age: f32,
    novelty_armed: bool,
    last_time: Option<f64>,
    last_bar_phase: f32,
    master_last: f32,
    /// Tempo at the last confident lock, and until when it may be trusted (beat hold).
    held_tempo: f32,
    held_until: f64,
    /// Downbeat flashes left in the current drop (counts down per bar).
    drop_bars_left: u32,
    /// Seconds of reactive kick flashing left in the current drop (unlocked beat clock).
    drop_secs_left: f32,
    last_section: Section,
    started: bool,
    /// Phase 8: busyness, spotlight / split-laser rate limits.
    accents: Accents,
    /// Phase 9: the sweeping sound currently driving the sweep beams.
    sweeps: SweepState,
    /// Phase 10A: events that arrived but whose `time` the frame clock has not reached yet.
    queue: Vec<Event>,
    /// Scratch: this frame's due events, in time order.
    due: Vec<Event>,
    /// Phase 10D: density gate for accents.
    gate: Gate,
    /// Phase 10D: time of the latest pattern hit / real onset per stream (kick, snare, hat, other), for
    /// merging a predicted hit with its real onset.
    last_pattern: [f64; 4],
    last_real: [f64; 4],
    /// This frame's flash requests and why (diagnostics; cleared each frame).
    flash_log: Vec<(FlashRequest, FlashSource)>,
    /// Phase 10E: time of the last impact flash request, and when the current silence began.
    last_impact: f64,
    silence_at: Option<f64>,
    /// The drop-flash window was armed by an impact (flashes downbeats outside a drop mood too).
    impact_window: bool,
    /// Phase 13: custom colour preset state (cycle, sound tints).
    color_state: colors::ColorState,
    /// Phase 14D: the lighting desk, and a fresh one for `reset` (kept in step with config and aspect).
    desk: Desk,
    desk_fresh: Desk,
    /// Phase 15: the Oscilliscape, and the latest voices for it.
    scape: Scape,
    voices: Box<VoiceFrame>,
    /// `show.style`.
    style: ShowStyle,
    /// Output width / height.
    aspect: f32,
    /// Photosensitivity cap of `rig.master` from the renderer's luminance report (rule 6).
    stage_guard: StageGuard,
}

/// Aspect ratio the Director assumes until [`Director::set_view`] says otherwise.
const DEFAULT_ASPECT: f32 = 16.0 / 9.0;

/// The onset kind of each pattern stream.
const STREAM_KINDS: [EventKind; 4] = [
    EventKind::Kick,
    EventKind::Snare,
    EventKind::Hat,
    EventKind::Onset,
];

/// Most events kept waiting in the queue; beyond this the furthest-future ones are dropped.
const MAX_QUEUED: usize = 512;
/// Events scheduled further ahead than this are nonsense (a bad timestamp) and are dropped. Seconds.
const MAX_LOOKAHEAD_S: f64 = 2.0;

/// Free-function form of [`Director::direct`] (the `osc_director::direct` the core docs refer to).
pub fn direct(
    director: &mut Director,
    state: &MusicState,
    events: &[Event],
    time: f64,
    dt: f32,
) -> SceneParams {
    director.direct(state, events, time, dt)
}

const MOOD_JITTER: usize = 1;
const MOOD_CALM: usize = 3;
const MOOD_DROP: usize = 4;

/// How long a shatter takes to complete, and when the ghosts re-form. Seconds.
const SHATTER_RISE_S: f32 = 0.6;
const SHATTER_HOLD_S: f32 = 1.6;

impl Director {
    /// A Director for this config, with controls taken from it (palette, strobe on, not edge mode).
    pub fn new(config: &Config) -> Director {
        let controls = Controls {
            palette: config.director.palette,
            strobe_enabled: true,
            edge_mode: false,
            // Must match the CRT shader's edge-strobe mask (crt.wgsl): it lights ≈0.243 of the screen.
            edge_area: 0.25,
        };
        Director {
            cfg: config.director.clone(),
            flash_cfg: config.flash.clone(),
            palettes: config.palettes.clone(),
            render: config.render.clone(),
            beats_per_bar: config.analysis.pll.beats_per_bar.max(1),
            sub_min_conf: config.analysis.sub_pitch.min_conf,
            edge_cap: config.display.edge.intensity_cap,
            edge_level: config.show.edge_intensity,
            controls,
            limiter: FlashLimiter::new(&config.flash, config.director.flash_decay_s),
            moods: [1.0, 0.0, 0.0, 0.0, 0.0],
            springs: SpringBank::default(),
            drop_impulse: 0.0,
            kick_impulse: 0.0,
            snare_impulse: 0.0,
            hat_impulse: 0.0,
            shatter_age: -1.0,
            novelty_armed: true,
            last_time: None,
            last_bar_phase: 0.0,
            master_last: 0.0,
            held_tempo: 0.0,
            held_until: f64::NEG_INFINITY,
            drop_bars_left: 0,
            drop_secs_left: 0.0,
            last_section: Section::Intro,
            started: false,
            accents: Accents::default(),
            sweeps: SweepState::default(),
            queue: Vec::with_capacity(64),
            due: Vec::with_capacity(64),
            gate: Gate::default(),
            last_pattern: [f64::NEG_INFINITY; 4],
            last_real: [f64::NEG_INFINITY; 4],
            flash_log: Vec::with_capacity(8),
            last_impact: f64::NEG_INFINITY,
            silence_at: None,
            impact_window: false,
            color_state: colors::ColorState::new(&config.color),
            desk: Desk::new(config, DEFAULT_ASPECT),
            desk_fresh: Desk::new(config, DEFAULT_ASPECT),
            scape: Scape::new(&config.show.scape, DEFAULT_ASPECT),
            voices: Box::default(),
            style: config.show.style,
            aspect: DEFAULT_ASPECT,
            stage_guard: StageGuard::default(),
        }
    }

    /// Apply a new config (hot reload). Keeps smoothing state and the FlashLimiter's rate window.
    pub fn set_config(&mut self, config: &Config) {
        self.cfg = config.director.clone();
        self.flash_cfg = config.flash.clone();
        self.palettes = config.palettes.clone();
        self.render = config.render.clone();
        self.beats_per_bar = config.analysis.pll.beats_per_bar.max(1);
        self.sub_min_conf = config.analysis.sub_pitch.min_conf;
        self.edge_cap = config.display.edge.intensity_cap;
        self.edge_level = config.show.edge_intensity;
        self.limiter
            .set_config(&config.flash, config.director.flash_decay_s);
        self.color_state.set_config(&config.color);
        self.desk.set_config(config);
        self.desk_fresh = Desk::new(config, self.aspect);
        self.scape.set_config(&config.show.scape);
        self.style = config.show.style;
    }

    /// Phase 14D: the output's shape and display mode. `aspect` is width / height (the rig is laid out
    /// for the screen's width in world space); `edge_mode` sets [`Controls::edge_mode`] (the light show
    /// runs at `show.edge_intensity` and steers out to the edges). Call it at start-up, on a resize and
    /// when the display mode changes.
    pub fn set_view(&mut self, aspect: f32, edge_mode: bool) {
        if aspect.is_finite() && aspect > 0.0 {
            self.aspect = aspect;
            self.desk.set_aspect(aspect);
            self.desk_fresh.set_aspect(aspect);
            self.scape.set_aspect(aspect);
        }
        self.controls.edge_mode = edge_mode;
    }

    /// Phase 14D: the renderer's latest stage-light luminance report (`Renderer::stage_luminance()`,
    /// 1–3 frames old). Call it before each [`Director::direct`]; it caps `rig.master` (rule 6).
    pub fn set_stage_luminance(&mut self, report: StageReport) {
        self.stage_guard.set_report(report);
    }

    /// Phase 15: the latest voices (`Analyzer::voices()`), for the Oscilliscape. Call it before each
    /// [`Director::direct`] in that style; other styles ignore it.
    pub fn set_voices(&mut self, voices: &VoiceFrame) {
        if self.style == ShowStyle::Oscilliscape {
            *self.voices = voices.clone();
        }
    }

    /// Phase 14D: what the lighting desk is doing (diagnostics, `osc-lab show`).
    pub fn desk_status(&self) -> osc_show::DeskStatus {
        self.desk.status()
    }

    /// Start the drop-flash window: `drop_flash_bars` downbeats, or as many seconds' worth of kicks.
    fn arm_drop_flashes(&mut self, beat: &osc_core::scene::BeatClock) {
        self.impact_window = false;
        let bars = self.cfg.drop_flash_bars;
        self.drop_bars_left = bars;
        self.drop_secs_left = bars as f32 * self.beats_per_bar as f32 * beat.beat_period;
    }

    /// Phase 10E: a new song after a long silence. The density gate, busyness, drop window and beat hold
    /// go back to their start-up state (not the previous song's extremes); the moods, springs, queue and
    /// the FlashLimiter (its rate window must never reopen) carry on.
    fn new_song(&mut self) {
        self.gate = Gate::default();
        self.accents = Accents::default();
        self.drop_bars_left = 0;
        self.drop_secs_left = 0.0;
        self.held_tempo = 0.0;
        self.held_until = f64::NEG_INFINITY;
        self.last_pattern = [f64::NEG_INFINITY; 4];
        self.last_real = [f64::NEG_INFINITY; 4];
        self.last_impact = f64::NEG_INFINITY;
        self.impact_window = false;
    }

    /// Ask the one [`FlashLimiter`] for a flash (the only way the Director asks for one; rule 6).
    fn request_flash(&mut self, req: FlashRequest, source: FlashSource) {
        self.flash_log.push((req, source));
        self.limiter.request(req);
    }

    /// This frame's flash requests and their sources (what was *asked*; the limiter decides what shows).
    pub fn flash_requests(&self) -> &[(FlashRequest, FlashSource)] {
        &self.flash_log
    }

    /// Phase 10D: the accent gate's current density, 0 (sparse, ungated) ..1 (dense), from busyness.
    pub fn accent_density(&self) -> f32 {
        self.gate.density
    }

    /// Phase 10D: share of recent real hits off the groove's regular slots (clutter), 0..1.
    pub fn accent_scatter(&self) -> f32 {
        self.gate.scatter
    }

    /// Current runtime controls.
    pub fn controls(&self) -> Controls {
        self.controls
    }

    /// Change runtime controls (palette hotkey, strobe toggle, display mode).
    pub fn set_controls(&mut self, controls: Controls) {
        self.controls = controls;
    }

    /// Forget all memory (e.g. on a seek). Config and controls are kept.
    pub fn reset(&mut self) {
        let controls = self.controls;
        let mut fresh = Director {
            cfg: self.cfg.clone(),
            flash_cfg: self.flash_cfg.clone(),
            palettes: self.palettes.clone(),
            render: self.render.clone(),
            beats_per_bar: self.beats_per_bar,
            sub_min_conf: self.sub_min_conf,
            edge_cap: self.edge_cap,
            edge_level: self.edge_level,
            controls,
            // The limiter survives a reset: a seek must never reopen its rate window.
            limiter: self.limiter.clone(),
            moods: [1.0, 0.0, 0.0, 0.0, 0.0],
            springs: SpringBank::default(),
            drop_impulse: 0.0,
            kick_impulse: 0.0,
            snare_impulse: 0.0,
            hat_impulse: 0.0,
            shatter_age: -1.0,
            novelty_armed: true,
            last_time: None,
            last_bar_phase: 0.0,
            master_last: 0.0,
            held_tempo: 0.0,
            held_until: f64::NEG_INFINITY,
            drop_bars_left: 0,
            drop_secs_left: 0.0,
            last_section: Section::Intro,
            started: false,
            accents: Accents::default(),
            sweeps: SweepState::default(),
            queue: Vec::with_capacity(64),
            due: Vec::with_capacity(64),
            gate: Gate::default(),
            last_pattern: [f64::NEG_INFINITY; 4],
            last_real: [f64::NEG_INFINITY; 4],
            flash_log: Vec::with_capacity(8),
            last_impact: f64::NEG_INFINITY,
            silence_at: None,
            impact_window: false,
            color_state: self.color_state.fresh(),
            desk: self.desk_fresh.clone(),
            desk_fresh: self.desk_fresh.clone(),
            scape: {
                self.scape.reset();
                self.scape.clone()
            },
            voices: self.voices.clone(),
            style: self.style,
            aspect: self.aspect,
            // Like the limiter, the guard's onset window survives a reset.
            stage_guard: self.stage_guard.clone(),
        };
        std::mem::swap(self, &mut fresh);
    }

    /// One frame.
    ///
    /// - `state`: the latest `MusicState` (may be the same as last frame's).
    /// - `events`: events that arrived since the previous call (each delivered once). Each acts at its
    ///   `time` on the frame clock (the `Event::time` contract): one ahead of `time` waits in a queue
    ///   until a frame reaches it; a late one acts now, and its spawns start at
    ///   `max(event.time, time − director.late_grace_ms)`, so their attack is shown, not skipped.
    ///   Grid decisions (16th slot, seeds, rate-limit gaps) still use the event's true `time`.
    /// - `time`: the stream time this frame shows, after latency compensation. Seconds.
    /// - `dt`: time since the previous frame. Seconds.
    pub fn direct(
        &mut self,
        state: &MusicState,
        events: &[Event],
        time: f64,
        dt: f32,
    ) -> SceneParams {
        if self.last_time.is_some_and(|t| time < t) {
            self.reset();
        }
        self.last_time = Some(time);
        self.flash_log.clear();
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.5)
        } else {
            0.0
        };
        let c = self.cfg.clone();
        let s = sanitize(state);

        // ------------------------------------------------------------------ event schedule (Phase 10A)
        // Queue what arrived; take out what is due at this frame, oldest first.
        for e in events {
            if !e.time.is_finite() {
                // No usable time: act now.
                self.queue.push(Event { time, ..*e });
            } else if e.time <= time + MAX_LOOKAHEAD_S {
                self.queue.push(*e);
            }
        }
        if self.queue.len() > MAX_QUEUED {
            self.queue.sort_by(|a, b| a.time.total_cmp(&b.time));
            self.queue.truncate(MAX_QUEUED);
        }
        let mut due = std::mem::take(&mut self.due);
        due.clear();
        let mut i = 0;
        while i < self.queue.len() {
            if self.queue[i].time <= time {
                due.push(self.queue.remove(i));
            } else {
                i += 1;
            }
        }
        due.sort_by(|a, b| a.time.total_cmp(&b.time));
        let events = &due[..];
        // Where a spawn's attack starts: never further back than the grace before this frame.
        let earliest = time - f64::from(c.late_grace_ms.max(0.0)) / 1000.0;
        let vis = |at: f64| at.max(earliest);

        // Impulses decay *before* this frame's hits raise them, so a hit shows at full strength in
        // the frame that delivers it.
        self.drop_impulse *= decay(dt, 2.0);
        self.kick_impulse = (self.kick_impulse * decay(dt, 0.12)).max(s.onsets.kick);
        self.snare_impulse = (self.snare_impulse * decay(dt, 0.15)).max(s.onsets.snare);
        self.hat_impulse = (self.hat_impulse * decay(dt, 0.08)).max(s.onsets.hat);

        // ------------------------------------------------------------------ beat clock
        let mut beat = beat::clock(&s, time, c.beat_lock_min_conf, self.beats_per_bar);
        // Beat hold: trust a recent confident lock through a sag in confidence while the tempo is unchanged.
        if beat.lock >= 0.9 {
            self.held_tempo = s.tempo_bpm;
            self.held_until =
                time + (c.beat_hold_bars * self.beats_per_bar as f32 * beat.beat_period) as f64;
        } else if !s.silent
            && time < self.held_until
            && s.next_beat_at > 0.0
            && self.held_tempo > 0.0
            && ((s.tempo_bpm - self.held_tempo) / self.held_tempo).abs() < 0.02
        {
            beat.lock = beat.lock.max(0.8);
        }

        // Entering a drop (from the section state machine) also arms the drop flashes.
        if s.section == Section::Drop && self.last_section != Section::Drop && !s.silent {
            self.arm_drop_flashes(&beat);
        }
        self.last_section = s.section;
        self.drop_secs_left = (self.drop_secs_left - dt).max(0.0);

        // ------------------------------------------------------------------ events
        let mut spawns = Vec::new();
        let drop_now = self.moods[MOOD_DROP];

        // Phase 8 accents: busyness from this frame's hits, then per-kind gaps that shrink as it gets busier
        // and stretch in calm sections (dynamics budgeting: breakdowns stay calmer than drops).
        let a = &c.accents;
        let hits = events
            .iter()
            .filter(|e| e.kind.is_percussive() || matches!(e.kind, EventKind::PatternHit { .. }))
            .count();
        let busy = self.accents.update(a, dt, hits, beat.beat_period);
        let calm_now = self.moods[MOOD_CALM];
        // Calm sections (breakdowns ≈ 0.8) space accents out up to 2.6× (fewer, as well as dimmer).
        let stretch = 1.0 + 2.0 * calm_now;
        // Brightness budget of the new spawns: last frame's master (calm ≈ 0.45, drop 1) and busyness.
        let accent_gain = (0.6 + 0.4 * busy) * self.master_last.clamp(0.2, 1.0);
        let spot_gap = gap_s(
            a.spot_gap_beats_idle,
            a.spot_gap_beats_busy,
            busy,
            stretch,
            beat.beat_period,
            a.spot_max_per_s,
        );
        let split_busy =
            ((busy - a.split_busy_min) / (1.0 - a.split_busy_min).max(1e-3)).clamp(0.0, 1.0);
        let split_gap = gap_s(
            a.split_gap_beats_idle,
            a.split_gap_beats_busy,
            split_busy,
            stretch,
            beat.beat_period,
            a.split_max_per_s,
        );
        let split_cap = 1.0 / a.split_max_per_s.max(1e-3) as f64;
        let motif_gap = (a.motif_gap_beats.max(0.0) * beat.beat_period) as f64;
        let can_split = busy >= a.split_busy_min;
        // Phase 9 spot beams: bigger than spotlights, so fewer (gaps of 2 → 1 beats as it gets busy).
        let beam_gap = gap_s(
            a.beam_gap_beats_idle,
            a.beam_gap_beats_busy,
            busy,
            stretch,
            beat.beat_period,
            a.beam_max_per_s,
        );
        let beam_ok = calm_now <= a.beam_calm_max;
        let beam_strength = |strength: f32| (0.4 + 0.6 * strength) * accent_gain.max(0.3);
        // A backbeat (odd beat) of the bar, from the 16th slot (only with a locked clock).
        let bpb_beam = self.beats_per_bar;
        let backbeat = |e: &Event| {
            accents::slot(e.time, time, &beat, bpb_beam)
                .is_some_and(|k| k % 4 == 0 && (k / 4) % 2 == 1)
        };
        let bpb = self.beats_per_bar;
        // Pattern seeds: stream + 16th slot of the bar, so the same groove lights the same spots every bar.
        let slot_seed =
            |tag: SeedTag, stream: u32, e: &Event| match accents::slot(e.time, time, &beat, bpb) {
                Some(k) => pattern_seed(tag, stream, k),
                None => seed_for(e) ^ (tag as u32).wrapping_mul(0x0101_0101),
            };
        let spot_strength = |strength: f32| (0.3 + 0.7 * strength) * accent_gain;
        let split_strength = |strength: f32| (0.4 + 0.6 * strength) * accent_gain;

        // Phase 10D density gate and prediction merging.
        self.gate
            .frame(a, busy, dt, beat.beat_period * self.beats_per_bar as f32);
        let tol = f64::from(a.grid_tol_ms.max(0.0)) / 1000.0;
        let merge = f64::from(a.merge_ms.max(0.0)) / 1000.0;
        let on_beat =
            |e: &Event| accents::slot(e.time, time, &beat, bpb).is_some_and(|k| k % 4 == 0);
        let allows = |g: &Gate, stream: usize, strength: f32, e: &Event, anchor: bool| {
            g.allows(
                a,
                stream,
                strength,
                gate::grid(e.time, &beat, tol),
                anchor,
                time,
            )
        };
        // Phase 13: a sound-colour rule colours the spawns its event creates (`spawns[from..]`).
        let mut tinted: Option<(usize, [f32; 3])> = None;
        for e in events {
            if let Some((from, col)) = tinted.take() {
                colors::color_spawns(&mut spawns, from, col);
            }
            if let Some(col) = self.color_state.event(e, vis(e.time), time) {
                tinted = Some((spawns.len(), col));
            }
            let strength = if e.strength.is_finite() {
                e.strength.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let stream = match e.kind {
                EventKind::PatternHit { stream } => Some(usize::from(stream.min(3))),
                k if k.is_percussive() && k != EventKind::Crash => Some(onset_stream(k)),
                _ => None,
            };
            if let Some(st) = stream {
                self.gate.record(a, st, strength);
                if !matches!(e.kind, EventKind::PatternHit { .. })
                    && let Some(k) = accents::slot(e.time, time, &beat, bpb)
                {
                    self.gate.groove_hit(st, k);
                }
            }
            // A predicted hit (a PatternHit reported ahead) and its real onset (same stream, within
            // merge_ms) are one visual: whichever fires first spawns the accents; the other only raises
            // the impulse (a real onset still gets its small zigzag / laser flick).
            if let Some(st) = stream {
                let is_pattern = matches!(e.kind, EventKind::PatternHit { .. });
                let other = if is_pattern {
                    self.last_real[st]
                } else {
                    self.last_pattern[st]
                };
                if is_pattern {
                    self.last_pattern[st] = e.time;
                } else {
                    self.last_real[st] = e.time;
                }
                if (e.time - other).abs() <= merge {
                    let seed = seed_for(e);
                    match st {
                        0 => self.kick_impulse = self.kick_impulse.max(strength),
                        1 => {
                            self.snare_impulse = self.snare_impulse.max(strength);
                            if !is_pattern {
                                let j = self.moods[MOOD_JITTER];
                                spawns.push(spawn(
                                    SpawnKind::Zigzag,
                                    strength * (0.4 + 0.6 * j),
                                    vis(e.time),
                                    seed,
                                ));
                            }
                        }
                        2 => {
                            self.hat_impulse = self.hat_impulse.max(strength);
                            if !is_pattern && strength > 0.25 {
                                spawns.push(spawn(
                                    SpawnKind::Laser,
                                    strength * (0.35 + 0.65 * (1.0 - self.moods[MOOD_CALM])),
                                    vis(e.time),
                                    seed,
                                ));
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
            }
            let seed = seed_for(e);
            match e.kind {
                EventKind::Kick => {
                    self.kick_impulse = self.kick_impulse.max(strength);
                    if drop_now > 0.5
                        && beat.lock < 0.5
                        && self.drop_secs_left > 0.0
                        && strength >= c.kick_flash_min_strength
                    {
                        self.request_flash(
                            FlashRequest {
                                at: e.time,
                                level: c.beat_flash_level * strength,
                            },
                            FlashSource::DropKick,
                        );
                    }
                    // Kick flares only in the first bars of a drop, like the strobe, so they don't wash out the glass.
                    if drop_now > 0.5
                        && strength > 0.85
                        && self.drop_secs_left > 0.0
                        && allows(&self.gate, 0, strength, e, on_beat(e))
                    {
                        self.gate.commit(e.time);
                        spawns.push(spawn(
                            SpawnKind::Flare,
                            strength * drop_now,
                            vis(e.time),
                            seed,
                        ));
                    }
                }
                EventKind::Snare => {
                    self.snare_impulse = self.snare_impulse.max(strength);
                    let j = self.moods[MOOD_JITTER];
                    spawns.push(spawn(
                        SpawnKind::Zigzag,
                        strength * (0.4 + 0.6 * j),
                        vis(e.time),
                        seed,
                    ));
                    // Strong snares (outside calm sections) get a spot beam; so does the groove's
                    // backbeat snare (an anchor), every bar, with a little slack in its rate limit.
                    let anchor = backbeat(e);
                    let beamed = beam_ok
                        && (strength >= a.beam_snare_strength
                            || (anchor && strength >= a.anchor_beam_strength))
                        && allows(&self.gate, 1, strength, e, anchor)
                        && if anchor {
                            self.accents.take_anchor_beam(e.time, 0.85 * beam_gap)
                        } else {
                            self.accents.take_beam(e.time, beam_gap)
                        };
                    if beamed {
                        self.gate.commit(e.time);
                        spawns.push(spawn(
                            SpawnKind::SpotBeam,
                            beam_strength(strength),
                            vis(e.time),
                            slot_seed(SeedTag::Beam, 1, e),
                        ));
                    }
                    // Ghost snares also get a small spotlight.
                    if !beamed
                        && strength > 0.02
                        && strength < a.ghost_snare_max_strength
                        && allows(&self.gate, 1, strength, e, false)
                        && self.accents.take_spot(e.time, spot_gap)
                    {
                        self.gate.commit(e.time);
                        spawns.push(spawn(
                            SpawnKind::Spotlight,
                            spot_strength(strength),
                            vis(e.time),
                            slot_seed(SeedTag::Spot, 1, e),
                        ));
                    }
                }
                EventKind::Hat => {
                    self.hat_impulse = self.hat_impulse.max(strength);
                    if can_split
                        && strength >= a.split_hat_strength
                        && allows(&self.gate, 2, strength, e, false)
                        && self.accents.take_split(e.time, split_gap)
                    {
                        self.gate.commit(e.time);
                        // Accented hat in a busy passage: one beam that forks.
                        spawns.push(spawn(
                            SpawnKind::SplitLaser,
                            split_strength(strength),
                            vis(e.time),
                            slot_seed(SeedTag::Split, 2, e),
                        ));
                    } else {
                        if strength > 0.25 {
                            spawns.push(spawn(
                                SpawnKind::Laser,
                                strength * (0.35 + 0.65 * (1.0 - self.moods[MOOD_CALM])),
                                vis(e.time),
                                seed,
                            ));
                        }
                        // Busy: some hats light spots too, but only where no smaller drum did recently
                        // (double gap), so hats never crowd out ghost snares and rims.
                        if busy >= a.hat_spot_busy
                            && strength > 0.02
                            && allows(&self.gate, 2, strength, e, false)
                            && self.accents.take_spot(e.time, 2.0 * spot_gap)
                        {
                            self.gate.commit(e.time);
                            spawns.push(spawn(
                                SpawnKind::Spotlight,
                                0.8 * spot_strength(strength),
                                vis(e.time),
                                slot_seed(SeedTag::Spot, 2, e),
                            ));
                        }
                    }
                }
                EventKind::Onset => {
                    spawns.push(spawn(SpawnKind::Zigzag, 0.5 * strength, vis(e.time), seed));
                    if strength > 0.02
                        && allows(&self.gate, 3, strength, e, false)
                        && self.accents.take_spot(e.time, spot_gap)
                    {
                        self.gate.commit(e.time);
                        spawns.push(spawn(
                            SpawnKind::Spotlight,
                            spot_strength(strength),
                            vis(e.time),
                            slot_seed(SeedTag::Spot, 3, e),
                        ));
                    }
                }
                EventKind::PatternHit { stream } => match stream {
                    // A kick the onset detector missed still breathes the bass body (no flash, no flare).
                    0 => self.kick_impulse = self.kick_impulse.max(strength),
                    2 => {
                        self.hat_impulse = self.hat_impulse.max(strength);
                        if can_split
                            && allows(&self.gate, 2, strength, e, false)
                            && self.accents.take_split(e.time, split_gap)
                        {
                            self.gate.commit(e.time);
                            spawns.push(spawn(
                                SpawnKind::SplitLaser,
                                split_strength(strength),
                                vis(e.time),
                                slot_seed(SeedTag::Split, 2, e),
                            ));
                        } else if strength > 0.25 {
                            spawns.push(spawn(
                                SpawnKind::Laser,
                                0.7 * strength * (0.35 + 0.65 * (1.0 - self.moods[MOOD_CALM])),
                                vis(e.time),
                                seed,
                            ));
                        }
                    }
                    // Snare (1) and other (3+): small drums the detector missed → spotlight.
                    _ => {
                        if stream == 1 {
                            self.snare_impulse = self.snare_impulse.max(0.6 * strength);
                        }
                        // An accented snare hit on a backbeat: a spot beam instead of a spotlight.
                        let anchor = stream == 1 && backbeat(e);
                        if anchor
                            && beam_ok
                            && strength >= a.beam_pattern_strength.min(a.anchor_beam_strength)
                            && self.accents.take_anchor_beam(e.time, 0.85 * beam_gap)
                        {
                            self.gate.commit(e.time);
                            spawns.push(spawn(
                                SpawnKind::SpotBeam,
                                beam_strength(strength),
                                vis(e.time),
                                slot_seed(SeedTag::Beam, 1, e),
                            ));
                        } else if strength > 0.02
                            && allows(&self.gate, usize::from(stream.min(3)), strength, e, false)
                            && self.accents.take_spot(e.time, spot_gap)
                        {
                            self.gate.commit(e.time);
                            spawns.push(spawn(
                                SpawnKind::Spotlight,
                                spot_strength(strength),
                                vis(e.time),
                                slot_seed(SeedTag::Spot, stream.min(3) as u32, e),
                            ));
                        }
                    }
                },
                EventKind::Motif { id } => {
                    // The same sound always gets the same split laser and the same spot.
                    if allows(&self.gate, 3, strength, e, false)
                        && self.accents.take_motif(id, e.time, motif_gap, split_cap)
                    {
                        self.gate.commit(e.time);
                        spawns.push(spawn(
                            SpawnKind::SplitLaser,
                            (0.5 + 0.5 * strength) * accent_gain.max(0.3),
                            vis(e.time),
                            pattern_seed(SeedTag::Motif, id as u32, 0),
                        ));
                        // Its own spot beam (same id → same beam), else its spot.
                        if self.accents.take_beam(e.time, beam_gap) {
                            spawns.push(spawn(
                                SpawnKind::SpotBeam,
                                beam_strength(strength),
                                vis(e.time),
                                pattern_seed(SeedTag::Beam, id as u32, 0),
                            ));
                        } else if self.accents.take_spot(e.time, spot_gap) {
                            spawns.push(spawn(
                                SpawnKind::Spotlight,
                                spot_strength(strength),
                                vis(e.time),
                                pattern_seed(SeedTag::Spot, 0x100 + id as u32, 0),
                            ));
                        }
                    }
                }
                EventKind::Crash => {
                    if allows(&self.gate, 3, strength, e, false) {
                        self.gate.commit(e.time);
                        spawns.push(spawn(SpawnKind::Flare, strength, vis(e.time), seed));
                    }
                }
                EventKind::DropStart => {
                    self.drop_impulse = 1.0;
                    self.arm_drop_flashes(&beat);
                    let at = snap_to_beat(e.time, &beat);
                    self.request_flash(
                        FlashRequest {
                            at,
                            level: c.drop_flash_level * strength.max(0.6),
                        },
                        FlashSource::DropStart,
                    );
                    spawns.push(spawn(SpawnKind::Flare, 1.0, vis(at), seed));
                }
                EventKind::SubReturn => {
                    // Phase 10E: an impact (or the structural sub return). Rate-limited so it stays
                    // special; a section-scale one re-arms a short drop-flash window.
                    let im = &c.impact;
                    let bar = f64::from(beat.beat_period * self.beats_per_bar as f32);
                    let gap = f64::from(im.min_gap_bars.max(0.0)) * bar;
                    self.drop_impulse = self.drop_impulse.max(0.8 * strength);
                    if e.time - self.last_impact >= gap || strength >= im.extreme_strength {
                        self.last_impact = e.time;
                        self.request_flash(
                            FlashRequest {
                                at: e.time,
                                level: im.flash_level * strength,
                            },
                            FlashSource::Impact,
                        );
                        if strength >= im.section_strength && im.window_bars > 0 {
                            let bars = im.window_bars;
                            if self.drop_bars_left < bars {
                                self.drop_bars_left = bars;
                                self.impact_window = true;
                            }
                            self.drop_secs_left = self
                                .drop_secs_left
                                .max(bars as f32 * self.beats_per_bar as f32 * beat.beat_period);
                        }
                    }
                }
                EventKind::SectionChange { .. } => {
                    // Predictions made for the old section's groove are void.
                    self.queue
                        .retain(|q| !matches!(q.kind, EventKind::PatternHit { .. }));
                    if self.shatter_age < 0.0 || self.shatter_age > SHATTER_RISE_S {
                        self.shatter_age = 0.0;
                        spawns.push(spawn(SpawnKind::ShatterGhosts, 1.0, vis(e.time), seed));
                    }
                }
                EventKind::BreakdownStart | EventKind::BuildUpStart => {}
                EventKind::Silence => self.silence_at = Some(e.time),
                EventKind::Resume => {
                    // Phase 10E: after a long silence, a new song: forget the old one's density and drop state.
                    let gap = self.silence_at.take().map_or(0.0, |s| e.time - s);
                    let limit = f64::from(c.impact.song_change_silence_s);
                    if limit > 0.0 && gap >= limit {
                        self.new_song();
                    }
                }
                // Phase 9: sweeping sounds switch the sweep beams on and off (no spring).
                EventKind::SweepStart { rising } => {
                    self.sweeps.start(e.time, time, strength, rising);
                }
                EventKind::SweepEnd => self.sweeps.end(a, time),
                // Phase 10: shape-recognised sounds (director agent).
                EventKind::Shape { .. } => {}
            }
        }

        if let Some((from, col)) = tinted.take() {
            colors::color_spawns(&mut spawns, from, col);
        }
        self.due = due; // keep the scratch buffer's capacity

        // Novelty spikes shatter the ghosts too (with hysteresis).
        if self.novelty_armed && s.novelty.delta > c.shatter_novelty {
            self.novelty_armed = false;
            if self.shatter_age < 0.0 || self.shatter_age > SHATTER_RISE_S {
                self.shatter_age = 0.0;
                spawns.push(spawn(
                    SpawnKind::ShatterGhosts,
                    s.novelty.delta.clamp(0.0, 1.0),
                    time,
                    (s.frame as u32) ^ 0x5eed,
                ));
            }
        } else if s.novelty.delta < 0.5 * c.shatter_novelty {
            self.novelty_armed = true;
        }

        // ------------------------------------------------------------------ shatter
        let shatter = if self.shatter_age >= 0.0 {
            self.shatter_age += dt;
            if self.shatter_age > SHATTER_HOLD_S {
                self.shatter_age = -1.0;
                0.0
            } else {
                (self.shatter_age / SHATTER_RISE_S).min(1.0)
            }
        } else {
            0.0
        };

        // ------------------------------------------------------------------ moods
        let target = mood_targets(&s, self.drop_impulse);
        let snap = target[MOOD_DROP] > self.moods[MOOD_DROP] + 0.2;
        let tau = if snap {
            0.05
        } else {
            (c.mood_crossfade_s / 2.5).max(1e-3)
        };
        let k = if self.started {
            1.0 - decay(dt, tau)
        } else {
            1.0
        };
        for (m, t) in self.moods.iter_mut().zip(target) {
            *m += (t - *m) * k;
        }
        normalise(&mut self.moods);
        let [flow_w, jitter_w, harsh_w, calm_w, drop_w] = self.moods;
        let moods = MoodWeights {
            flow_scope: flow_w,
            jitter_zigzag: jitter_w,
            harsh_acid: harsh_w,
            calm: calm_w,
            drop: drop_w,
        };
        let shimmer = calm_w * s.tension.fast.clamp(0.0, 1.0);

        // ------------------------------------------------------------------ master (dynamics budget)
        let mut master_t = calm_w * c.calm_master
            + drop_w
            + (flow_w + jitter_w + harsh_w) * c.groove_master
            + 0.08 * self.drop_impulse;
        if s.silent {
            master_t = c.silence_master;
        }
        master_t = master_t.clamp(0.0, 1.0);
        let sp = &c.springs;
        let mut b = self.springs.frame(dt);
        let ia = c.instant_attack;
        // Rise fast, fall slowly; a drop hits at once.
        let master_omega = if snap {
            0.0
        } else if master_t > self.master_last {
            sp.lasers
        } else {
            sp.glow
        };
        let mut master = b.go(master_t, master_omega).clamp(0.0, 1.0);
        self.master_last = master;
        if self.controls.edge_mode {
            master = master.min(self.edge_cap.clamp(0.0, 1.0));
        }

        // ------------------------------------------------------------------ colours
        let base = *self
            .palettes
            .get(self.color_state.base_palette(self.controls.palette));
        let hue_shift_t = (0.8 * (harsh_w + 0.3 * s.harshness.fast)).clamp(0.0, 1.0);
        let hue_shift = b.go(hue_shift_t, sp.color);
        let colors = PaletteColors {
            beam: b.go3(lerp3(base.beam, base.accent, 0.6 * hue_shift), sp.color),
            flash_tint: b.go3(base.flash_tint, sp.color),
            accent: b.go3(base.accent, sp.color),
            strobe: b.go3(base.strobe, sp.color),
            background: b.go3(base.background, sp.color),
        };
        let scene_colors = self
            .color_state
            .frame(time, &beat, s.section, &colors, hue_shift);

        // ------------------------------------------------------------------ elements
        let r = &self.render;
        let flow_slow = s.flow.slow.clamp(0.0, 1.0);
        let jitter_slow = s.jitter.slow.clamp(0.0, 1.0);
        let harsh_slow = s.harshness.slow.clamp(0.0, 1.0);

        let tau_slow_t = (lerp(
            r.phosphor_tau_slow_min,
            r.phosphor_tau_slow_max,
            0.7 * flow_slow + 0.3 * flow_w,
        ) * (1.0 - 0.5 * jitter_w))
            .max(r.phosphor_tau_fast);
        let phosphor = Phosphor {
            tau_fast: r.phosphor_tau_fast.max(1e-3),
            tau_slow: b.go(tau_slow_t, sp.glow).max(r.phosphor_tau_fast.max(1e-3)),
            slow_mix: b
                .go(r.phosphor_slow_mix * (0.6 + 0.8 * flow_w), sp.glow)
                .clamp(0.0, 1.0),
        };

        let kick_drop = self.kick_impulse * drop_w;
        let beam = Beam {
            width_px: b
                .hit(
                    r.beam_width_px * (1.0 + 0.4 * drop_w + 0.6 * kick_drop),
                    sp.bass_body,
                    ia,
                )
                .max(0.1),
            k: r.beam_k.max(0.0),
            min_seg_len: r.beam_min_seg_len.max(1e-5),
            jitter: b
                .hit(
                    0.5 * jitter_w * s.onsets.broadband.max(self.snare_impulse) + 0.3 * shimmer,
                    sp.zigzag,
                    ia,
                )
                .clamp(0.0, 1.0),
        };

        let gain = if s.loudness_lufs > -60.0 {
            10f32.powf((-14.0 - s.loudness_lufs) / 20.0).clamp(0.5, 4.0)
        } else {
            1.0
        };
        let sub_fast = s.band(Band::Sub).fast.max(0.7 * s.band(Band::Bass).fast);
        let trigger_hz = if s.sub_pitch_conf >= self.sub_min_conf && s.sub_pitch_hz > 0.0 {
            s.sub_pitch_hz
        } else {
            0.0
        };
        let mut scope = Scope {
            intensity: b
                .go(
                    (0.55 + 0.3 * flow_w + 0.15 * drop_w - 0.15 * jitter_w).clamp(0.2, 1.0),
                    sp.trace,
                )
                .clamp(0.0, 1.0),
            gain: b.go(0.8 * gain, sp.trace).max(0.0),
            thickness: b
                .hit(
                    1.0 + 1.5 * sub_fast + 1.0 * self.kick_impulse,
                    sp.bass_body,
                    ia,
                )
                .max(1.0),
            trigger_hz,
            periods: if trigger_hz > 0.0 {
                (2.0 + 2.0 * flow_slow).round()
            } else {
                1.0
            },
        };

        let mut lissajous = Lissajous {
            intensity: b
                .go(0.15 + 0.6 * flow_w + 0.3 * calm_w, sp.trace)
                .clamp(0.0, 1.0),
            scale: b.go(0.55 * gain.min(2.0), sp.trace).max(0.0),
            rotation: std::f32::consts::FRAC_PI_4
                + b.go(0.15 * (s.stereo_width.slow - 0.5), sp.glow),
        };

        let mut zigzag = Zigzag {
            intensity: b
                .hit(
                    0.2 + jitter_w + 0.3 * drop_w + 0.3 * self.snare_impulse,
                    sp.zigzag,
                    ia,
                )
                .clamp(0.0, 1.0),
            amplitude: b
                .go(0.04 + 0.16 * jitter_slow + 0.05 * drop_w, sp.zigzag)
                .max(0.0),
            density: b.go(3.0 + 9.0 * jitter_slow, sp.zigzag).max(1.0),
            sharpness: b.go(0.2 + 0.8 * harsh_slow, sp.zigzag).clamp(0.0, 1.0),
            decay: b.go(0.35 - 0.2 * jitter_slow, sp.zigzag).max(0.02),
        };

        let presence = s.band(Band::Presence).fast.max(s.band(Band::Air).fast);
        let presence_slow = s.band(Band::Presence).slow.clamp(0.0, 1.0);
        let mut lasers = Lasers {
            intensity: b
                .hit(
                    0.15 + 0.5 * presence + 0.4 * self.hat_impulse + 0.3 * drop_w + 0.4 * shimmer,
                    sp.lasers,
                    ia,
                )
                .clamp(0.0, 1.0),
            fan: b
                .go(0.15 + 1.1 * presence_slow + 0.4 * drop_w, sp.lasers)
                .max(0.0),
            count: b
                .go(
                    1.0 + 7.0 * (0.6 * presence_slow + 0.4 * drop_w) + 3.0 * busy * (1.0 - calm_w),
                    sp.lasers,
                )
                .max(0.0),
            haze: b
                .go(0.25 + 0.4 * drop_w + 0.2 * calm_w, sp.glow)
                .clamp(0.0, 1.0),
            decay: b.go(0.08 + 0.12 * flow_w, sp.lasers).max(0.01),
        };

        let bass_body = BassBody {
            scale_pulse: b
                .hit(
                    // Kept subtle: a big whole-screen pump reads as goofy (user feedback).
                    0.008 * self.kick_impulse * (0.4 + 0.6 * drop_w) + 0.003 * sub_fast,
                    sp.bass_body,
                    ia,
                )
                .clamp(0.0, 0.02),
            shake: b.hit(0.008 * kick_drop, sp.bass_body, ia).clamp(0.0, 0.02),
            bulge: b
                .hit(0.012 * sub_fast + 0.01 * kick_drop, sp.bass_body, ia)
                .clamp(0.0, 0.03),
            chroma_kick: b
                .hit(
                    3.0 * self.kick_impulse * (0.3 + 0.7 * drop_w),
                    sp.bass_body,
                    ia,
                )
                .max(0.0),
        };

        let harsh_amount = b.go(harsh_w, sp.zigzag).clamp(0.0, 1.0);
        let harsh = Harsh {
            amount: harsh_amount,
            split: 1.0 + 3.0 * harsh_amount,
            spread: 0.012 * harsh_amount,
            hue_shift,
        };

        let rep = s.repetition.slow.clamp(0.0, 1.0);
        let mut echo = Echo {
            intensity: b
                .go(0.5 * rep * (1.0 - 0.6 * calm_w), sp.glow)
                .clamp(0.0, 1.0),
            ghosts: b.go(4.0 * rep, sp.glow).clamp(0.0, 4.0),
            shatter,
        };

        let p = r.post;
        let post = Post {
            // The renderer multiplies exposure by `master` itself (once); don't fold it in here too.
            exposure: p.exposure.max(0.0),
            bloom: b
                .hit(
                    p.bloom * (0.8 + 0.5 * drop_w + 0.3 * flow_w + 0.4 * kick_drop),
                    sp.glow.max(sp.bass_body * 0.5),
                    ia,
                )
                .max(0.0),
            bloom_radius: b
                .go(p.bloom_radius + 0.25 * flow_w - 0.15 * jitter_w, sp.glow)
                .clamp(0.0, 1.0),
            curvature: p.curvature,
            scanlines: p.scanlines,
            mask: p.mask,
            halation: b
                .go(p.halation * (1.0 + 0.6 * drop_w + 0.3 * flow_w), sp.glow)
                .max(0.0),
            vignette: b
                .go(p.vignette * (1.0 + 0.6 * calm_w), sp.glow)
                .clamp(0.0, 1.0),
            grain: b
                .go(p.grain * (1.0 + 2.0 * harsh_w + 1.5 * shimmer), sp.glow)
                .max(0.0),
            chroma_aberration: b
                .go(p.chroma_aberration * (1.0 + 1.5 * harsh_w), sp.glow)
                .max(0.0),
            haze: b
                .go(p.haze * (1.0 + 0.6 * lasers.intensity * drop_w), sp.glow)
                .clamp(0.0, 1.0),
        };

        // ------------------------------------------------------------------ sweeps (Phase 9) + spotlights (Phase 8)
        // Sweeps follow sweeping sounds only: on at SweepStart, off at SweepEnd (see sweeps.rs).
        if s.silent {
            self.sweeps.stop();
        }
        let mut sweeps = self.sweeps.frame(&c.accents, time, calm_w);
        let spotlights = Spotlights {
            intensity: b
                .go(
                    ((0.35 + 0.4 * busy + 0.25 * drop_w) * (1.0 - 0.5 * calm_w)).clamp(0.0, 1.0),
                    sp.trace,
                )
                .clamp(0.0, 1.0),
            size: b
                .go(0.05 + 0.07 * (0.6 * drop_w + 0.4 * busy), sp.glow)
                .clamp(0.05, 0.12),
            decay: b
                .go(
                    0.25 - 0.13 * (0.6 * busy + 0.4 * jitter_w).clamp(0.0, 1.0),
                    sp.zigzag,
                )
                .clamp(0.12, 0.25),
        };

        // ------------------------------------------------------------------ strobe (FlashLimiter only)
        // Beat-locked: in a drop, flash on each predicted downbeat (the bar phase wrapped this frame).
        // Only for the first `drop_flash_bars` bars, so the drop keeps its contrast.
        let wrapped = self.started && self.last_bar_phase > 0.75 && beat.bar_phase < 0.25;
        if wrapped && self.drop_bars_left > 0 {
            self.drop_bars_left -= 1;
            // An impact's window flashes its downbeats whatever the section mood says.
            let impact_w = if self.impact_window { 0.8 } else { 0.0 };
            let drop_w = drop_w.max(impact_w);
            if self.drop_bars_left == 0 {
                self.impact_window = false;
            }
            if beat.lock > 0.5 && drop_w > 0.5 {
                self.request_flash(
                    FlashRequest {
                        at: time,
                        level: c.beat_flash_level * drop_w,
                    },
                    FlashSource::DropDownbeat,
                );
            }
        }
        self.last_bar_phase = beat.bar_phase;
        let area = if self.controls.edge_mode {
            self.controls.edge_area
        } else {
            1.0
        };
        let level = self.limiter.step(
            time,
            dt,
            self.controls.strobe_enabled,
            area,
            flash::luma(scene_colors.get(osc_core::ElementSlot::Strobe)),
        );
        let strobe = Strobe {
            level,
            color: scene_colors.get(osc_core::ElementSlot::Strobe),
            edge_only: self.controls.edge_mode,
        };

        // ------------------------------------------------------------------ light show (Phase 14D)
        let rig = if matches!(self.style, ShowStyle::Classic | ShowStyle::Oscilliscape) {
            RigState {
                style: self.style,
                count: 0,
                ..RigState::default()
            }
        } else {
            // The rig replaces the spawned accents; the scope, zigzags, ghosts, bass body and strobe stay.
            spawns.retain(|sp| matches!(sp.kind, SpawnKind::Zigzag | SpawnKind::ShatterGhosts));
            let sweeps_off = osc_core::scene::Sweeps {
                intensity: 0.0,
                ..sweeps
            };
            sweeps = sweeps_off;
            // Phase 15B: which lamps a run may step onto this frame.
            let runtime = self.controls.strobe_enabled;
            let dirs: Vec<[f32; 3]> = self.desk.blinder_dirs();
            let room = self.limiter.chase_room(runtime, &dirs);
            let ready = self.limiter.impact_ready(runtime, &dirs);
            self.desk.set_chase_room(&room, ready);
            // Phase 14E: the show colours follow the active palette (or the preset's base).
            self.desk
                .set_palette(self.color_state.base_palette(self.controls.palette));
            let mut rig =
                self.desk
                    .update(time, &s, &self.due, &scene_colors, self.controls.edge_mode);
            // Phase 14G: a blinder flash is a flash (rule 6): each onset needs a permit from the
            // FlashLimiter, sharing the strobe's rate budget; strobe off darkens every blinder.
            // Phase 15B: accents and run starts leave room for an all-lamp hit.
            let granted = self.desk.blinder_request().is_some_and(|r| {
                if r.impact {
                    self.limiter.permit_blinder(runtime)
                } else {
                    self.limiter.permit_blinder_spare(runtime)
                }
            });
            self.desk.resolve_blinders(
                &mut rig,
                osc_show::BlinderGate {
                    enabled: self.limiter.enabled(self.controls.strobe_enabled),
                    granted,
                    ceiling: self.limiter.blinder_ceiling(),
                },
            );
            // Phase 15B: the limiter has the last word on every lamp, every frame.
            let lit = |f: &&mut osc_core::rig::Fixture| f.kind == FixtureKind::Blinder;
            let mut lamps: Vec<flash::Lamp> = rig
                .fixtures
                .iter_mut()
                .filter(lit)
                .zip(&dirs)
                .map(|(f, &dir)| flash::Lamp {
                    level: f.intensity,
                    luma: flash::lamp_luma(f.color),
                    dir,
                })
                .collect();
            let ok = self.limiter.limit_lamps(runtime, &mut lamps);
            // A lamp the limiter didn't see (there should be none) stays dark.
            let shown = lamps.iter().map(|l| l.level).chain(std::iter::repeat(0.0));
            for (f, level) in rig.fixtures.iter_mut().filter(lit).zip(shown) {
                f.intensity = level;
            }
            self.desk.blinders_shown(&rig, ok);
            rig.style = self.style;
            rig
        };
        let drawn = matches!(rig.style, ShowStyle::Stage | ShowStyle::Hybrid) && rig.count > 0;
        let rig = RigState {
            master: self
                .stage_guard
                .cap(rig.master, master, &self.flash_cfg, dt, drawn),
            ..rig
        };

        // ------------------------------------------------------------------ Oscilliscape (Phase 15)
        let mut scape = ScapeState::default();
        let (mut phosphor, mut beam, mut post) = (phosphor, beam, post);
        if self.style == ShowStyle::Oscilliscape {
            // The orbs replace every other element. The strobe stays (through the FlashLimiter).
            spawns.clear();
            scope.intensity = 0.0;
            lissajous.intensity = 0.0;
            zigzag.intensity = 0.0;
            lasers.intensity = 0.0;
            sweeps.intensity = 0.0;
            echo.intensity = 0.0;
            self.scape.set_edge(self.controls.edge_mode);
            scape = self.scape.update(&osc_scape::ScapeInput {
                time,
                dt,
                state: &s,
                events: &self.due,
                voices: &self.voices,
                colors: &scene_colors,
                master,
            });
            // A lightning strike or the orbs flashing on the beat is a flash (rule 6): its onset needs a
            // permit, like a blinder's.
            let granted = self.scape.strike_request().is_some()
                && self.limiter.permit_blinder(self.controls.strobe_enabled);
            self.scape.resolve(
                &mut scape,
                ScapeGate {
                    enabled: self.limiter.enabled(self.controls.strobe_enabled),
                    granted,
                    ceiling: self.limiter.blinder_ceiling(),
                },
            );
            if self.controls.edge_mode {
                scape.master *= self.edge_level.clamp(0.0, 1.0);
            }
            // Crisp lines with a short afterglow when it is harsh, long trails when it floats. The beam and
            // the bloom hold still: a kick moves its orb, it does not pump the picture.
            let soft = self.scape.softness();
            phosphor.tau_slow = lerp(0.08, 0.60, soft).max(phosphor.tau_fast);
            phosphor.slow_mix = lerp(0.32, 0.55, soft);
            beam.width_px = (self.render.beam_width_px * 0.85).max(0.1);
            beam.jitter = 0.0;
            post.bloom = (self.render.post.bloom * lerp(0.75, 1.05, soft)).max(0.0);
            post.haze = 0.0;
            post.halation = self.render.post.halation.max(0.0) * 0.4;
        }

        self.started = true;
        SceneParams {
            time,
            dt,
            master,
            moods,
            palette: self.controls.palette,
            colors,
            scene_colors,
            rig,
            scape,
            beat,
            phosphor,
            beam,
            scope,
            lissajous,
            zigzag,
            lasers,
            strobe,
            bass_body,
            harsh,
            echo,
            post,
            sweeps,
            spotlights,
            spawns,
        }
    }
}

/// Mood targets `[flow, jitter, harsh, calm, drop]`, summing to 1.
fn mood_targets(s: &MusicState, drop_impulse: f32) -> [f32; 5] {
    let mut calm: f32 = if s.silent {
        1.0
    } else {
        match s.section {
            Section::Breakdown => 0.8,
            Section::BuildUp => 0.6,
            Section::Intro => 0.45,
            Section::Outro => 0.5,
            Section::Groove | Section::Drop => 0.0,
        }
    };
    let drop_t = if s.section == Section::Drop && !s.silent {
        1.0f32
    } else {
        0.0
    }
    .max(drop_impulse)
    .clamp(0.0, 1.0);
    calm *= 1.0 - drop_t;
    let drop = 0.6 * drop_t;
    let share = (1.0 - drop - calm).max(0.0);
    let f = s.flow.slow.clamp(0.0, 1.0) + 0.15; // with no analysis, the scope leads
    let j = s.jitter.slow.clamp(0.0, 1.0);
    let h = s.harshness.slow.clamp(0.0, 1.0);
    let sum = f + j + h;
    let mut t = [
        share * f / sum,
        share * j / sum,
        share * h / sum,
        calm,
        drop,
    ];
    normalise(&mut t);
    t
}

fn normalise(w: &mut [f32; 5]) {
    for x in w.iter_mut() {
        if !x.is_finite() || *x < 0.0 {
            *x = 0.0;
        }
    }
    let sum: f32 = w.iter().sum();
    if sum > 1e-6 {
        for x in w.iter_mut() {
            *x /= sum;
        }
    } else {
        *w = [1.0, 0.0, 0.0, 0.0, 0.0];
    }
}

/// Replace non-finite numbers so nothing downstream can go NaN.
fn sanitize(s: &MusicState) -> MusicState {
    let mut row = Vec::with_capacity(96);
    s.write_row(&mut row);
    for x in row.iter_mut() {
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    MusicState::from_row(&row).unwrap_or_default()
}

/// Snap an event to the nearest predicted beat when the clock is locked and the beat is close.
fn snap_to_beat(t: f64, beat: &osc_core::scene::BeatClock) -> f64 {
    if beat.lock < 0.5 || beat.next_beat_at <= 0.0 {
        return t;
    }
    let p = beat.beat_period as f64;
    let k = ((t - beat.next_beat_at) / p).round();
    let nearest = beat.next_beat_at + k * p;
    if (nearest - t).abs() <= 0.25 * p {
        nearest
    } else {
        t
    }
}

fn decay(dt: f32, tau: f32) -> f32 {
    (-dt / tau.max(1e-4)).exp()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ]
}

fn spawn(kind: SpawnKind, strength: f32, at: f64, seed: u32) -> Spawn {
    Spawn {
        kind,
        strength: strength.clamp(0.0, 1.0),
        at,
        seed,
        color: None,
    }
}

/// Stream index (kick, snare, hat, other) of a percussive onset kind.
fn onset_stream(kind: EventKind) -> usize {
    STREAM_KINDS.iter().position(|&k| k == kind).unwrap_or(3)
}

/// Deterministic per-event seed (splitmix64 of kind and time).
fn seed_for(e: &Event) -> u32 {
    let mut z = e.time.to_bits() ^ ((e.kind.lane() as u64) << 56);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u32
}

#[cfg(test)]
mod color_tests;
#[cfg(test)]
mod tests;
