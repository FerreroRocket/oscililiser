//! `MusicState` + events → [`CathedralState`]: the show.
//!
//! - `ear`: cleans the input, keeps the beat grid and releases events at their time.
//! - `looks`: which look, skin, theme and world.
//! - `lamps`: the key lights and the alcoves.
//! - `veins`: pulses in the stone.
//! - `breakup`: the building coming apart and returning.
//! - `ground`: the floor sinking into the meadow, turning neon and dancing.
//! - `land`: reactive environments, the landscape's own show.
//! - `tune`: every tunable number.

mod anim;
mod arc;
mod breakup;
mod drift;
mod ear;
mod ground;
mod lamps;
mod land;
mod looks;
mod theme;
mod tune;
mod veins;

use crate::plan::{self, Alcove};
use anim::{Ease, Env, Tween, approach, clean, hash, mix, scale, wave};
use arc::Cue;
use breakup::Breakup;
use drift::{Drift, Gentle};
use ear::Ear;
use ground::{Above, Ground};
pub use lamps::CALM;
use lamps::{Keys, Organ, Stroke};
use land::Land;
use looks::{Look, Looks, Outside, calm};
use osc_core::cathedral::{
    AlcoveLight, CathedralCamera, CathedralState, LandShow, NUM_ALCOVES, Rgb, World, Zone,
};
use osc_core::color::Color;
use osc_core::config::{CathedralConfig, CathedralLook, CathedralTheme, FlashConfig};
use osc_core::{Config, Event, EventKind, MusicState, Section, VoiceFrame};
use osc_director::{FlashLimiter, FlashRequest};
use tune::*;
use veins::{ALL_ZONES, Launch, Veins, zones};

/// One frame's input.
pub struct Input<'a> {
    /// Frame time (stream seconds). Never goes backwards while playing live.
    pub time: f64,
    /// Seconds since the last frame, 0..0.25.
    pub dt: f32,
    /// The latest analysis.
    pub state: &'a MusicState,
    /// Events that arrived since the last frame. In sync-out mode they arrive early: act at `Event::time`.
    pub events: &'a [Event],
    /// The latest voices (`valid` may be false: fall back to bands and onsets).
    pub voices: &'a VoiceFrame,
    /// Eye position (epicentres and formations avoid it).
    pub eye: [f32; 3],
}

/// What the user can force with keys. `None` = the music decides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controls {
    /// Runtime strobe switch (ANDed with `flash.strobe_enabled`).
    pub strobe_enabled: bool,
    /// Hold this world.
    pub world: Option<World>,
    /// Hold the building whole (true) or broken open (false).
    pub whole: Option<bool>,
    /// Hold the neon skeleton on or off.
    pub skeleton: Option<bool>,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            strobe_enabled: true,
            world: None,
            whole: None,
            skeleton: None,
        }
    }
}

/// Where a drop's score has got to.
#[derive(Debug, Clone, Copy)]
struct Drop {
    /// The bar it landed on.
    bar: u32,
    /// How big: hit strength × destruction.
    amount: f32,
    /// This drop shows the neon skeleton.
    tron: bool,
}

/// Short hit envelopes shared by several parts of the picture.
#[derive(Default)]
struct Hits {
    kick: Env,
    snare: Env,
    lines: Env,
    skin: Env,
    shake: Env,
}

/// The show's brain. Pure and deterministic.
pub struct Conductor {
    cfg: CathedralConfig,
    flash: FlashConfig,
    custom: [Option<Rgb>; NUM_ALCOVES],
    plan: [Alcove; NUM_ALCOVES],
    controls: Controls,
    limiter: FlashLimiter,
    ear: Ear,
    looks: Looks,
    keys: Keys,
    organ: Organ,
    veins: Veins,
    breakup: Breakup,
    outside: Outside,
    hits: Hits,
    skeleton: Tween,
    ground: Ground,
    /// Reactive environments are on.
    reactive: bool,
    land: Land,
    /// Neon over the standing stone.
    overlay: Tween,
    /// The gentle openings of music that doesn't drop.
    drift: Drift,
    /// One of them shows the neon skeleton, since `drift_since`; `drift_bars` is its dissolve.
    drift_neon: bool,
    drift_since: f64,
    drift_bars: u32,
    /// When the music started (or resumed): the church stays whole for a while.
    born: Option<f64>,
    /// The running drop.
    score: Option<Drop>,
    drops: u32,
    /// The score wants the neon skeleton, since this time.
    tron: bool,
    tron_at: f64,
    /// Alcove colours, smoothed.
    tints: [Rgb; NUM_ALCOVES],
    bar: u32,
    section: Section,
    /// Bars since the current build-up or drop began.
    section_bar: u32,
    key_bar: u32,
    /// 0..1: how silent it is.
    hush: f32,
    build: f32,
    dark: f32,
    open: f32,
    /// 0..1: how much this is a drop, and how quiet the music is.
    drop_w: f32,
    quiet: f32,
    last_kick_pulse: f64,
    last_drop: f64,
    theme_set: bool,
    state: CathedralState,
}

impl Conductor {
    /// A new show.
    pub fn new(config: &Config) -> Conductor {
        let mut c = Conductor {
            cfg: CathedralConfig::default(),
            flash: config.flash.clone(),
            custom: [None; NUM_ALCOVES],
            plan: plan::alcoves(),
            controls: Controls::default(),
            limiter: FlashLimiter::new(&config.flash, FLASH_DECAY_S),
            ear: Ear::default(),
            looks: Looks::default(),
            keys: Keys::default(),
            organ: Organ::default(),
            veins: Veins::default(),
            breakup: Breakup::default(),
            outside: Outside::default(),
            hits: Hits::default(),
            skeleton: Tween::at(0.0),
            ground: Ground::default(),
            reactive: false,
            land: Land::default(),
            overlay: Tween::at(0.0),
            drift: Drift::default(),
            drift_neon: false,
            drift_since: 0.0,
            drift_bars: 0,
            born: None,
            score: None,
            drops: 0,
            tron: false,
            tron_at: 0.0,
            tints: [[0.0; 3]; NUM_ALCOVES],
            bar: 0,
            section: Section::Intro,
            section_bar: 0,
            key_bar: 0,
            hush: 1.0,
            build: 0.0,
            dark: 0.0,
            open: 0.0,
            drop_w: 0.0,
            quiet: 1.0,
            last_kick_pulse: f64::NEG_INFINITY,
            last_drop: f64::NEG_INFINITY,
            theme_set: false,
            state: CathedralState::default(),
        };
        c.set_config(config);
        c
    }

    /// How the building comes apart: with weight in the new look, as in 0.5.0 in the classic one.
    pub fn set_look(&mut self, look: CathedralLook) {
        self.breakup.heavy = look == CathedralLook::New;
    }

    /// Reactive environments: the land outside plays its own part (`CathedralState::land`).
    pub fn set_reactive(&mut self, on: bool) {
        self.reactive = on;
    }

    /// Whether they are on.
    pub fn reactive(&self) -> bool {
        self.reactive
    }

    /// Apply changed settings without restarting the show.
    pub fn set_config(&mut self, config: &Config) {
        let k = &config.cathedral;
        // Only a changed theme setting picks new colours.
        if k.theme != self.cfg.theme {
            self.theme_set = false;
        }
        let fix = |x: f32, lo: f32, hi: f32, or: f32| {
            if x.is_finite() { x.clamp(lo, hi) } else { or }
        };
        self.cfg = k.clone();
        self.set_look(k.look);
        self.set_reactive(k.reactive_world);
        self.cfg.brightness = fix(k.brightness, 0.2, 1.5, 1.0);
        self.cfg.pulse = fix(k.pulse, 0.0, 1.5, 1.0);
        self.cfg.destruction = fix(k.destruction, 0.0, 1.5, 1.0);
        self.cfg.skeleton = fix(k.skeleton, 0.0, 1.5, 1.0);
        self.cfg.majesty = fix(k.majesty, 0.0, 1.5, 1.0);
        self.cfg.land_waves = fix(k.land_waves, 0.0, 2.0, 1.0);
        self.cfg.building_wobble = fix(k.building_wobble, 0.0, 2.0, 1.0);
        self.cfg.shake = fix(k.shake, 0.0, 1.5, 0.0);
        self.custom = std::array::from_fn(|i| {
            let hex = k.alcove_colors.get(i)?;
            if hex.is_empty() {
                return None;
            }
            Color::Hex(hex.clone()).to_linear().ok()
        });
        self.flash = config.flash.clone();
        self.limiter.set_config(&config.flash, FLASH_DECAY_S);
    }

    /// Current overrides.
    pub fn controls(&self) -> Controls {
        self.controls
    }

    /// Change the overrides.
    pub fn set_controls(&mut self, controls: Controls) {
        self.controls = controls;
    }

    /// The current look and colour theme (for logs and tests).
    pub fn playing(&self) -> (&'static str, CathedralTheme) {
        let look = if self.ear.silent {
            Look::Majesty
        } else {
            self.looks.look
        };
        (look.name(), self.looks.theme())
    }

    fn strobes_on(&self) -> bool {
        self.flash.strobe_enabled && self.controls.strobe_enabled
    }

    fn attack(&self) -> f32 {
        if self.strobes_on() {
            ATTACK_S
        } else {
            SOFT_ATTACK_S
        }
    }

    fn max_rise(&self) -> f32 {
        let f = &self.flash;
        if !self.strobes_on() {
            return 0.15;
        }
        if !f.limit_brightness && !f.limit_rate {
            return 100.0;
        }
        clean(0.1 * f.max_per_second, 0.05, 0.3)
    }

    fn stroke(&self, at: f64, strength: f32) -> Stroke {
        Stroke {
            at,
            strength,
            attack: self.attack(),
            period: self.ear.period,
        }
    }

    fn flash(&mut self, at: f64, level: f32) {
        self.limiter.request(FlashRequest { at, level });
    }

    /// Weight of a look in the picture, by the order of `looks::LOOKS`.
    fn blend(&self, per_look: [f32; 5]) -> f32 {
        self.looks
            .weights
            .iter()
            .zip(per_look)
            .map(|(w, x)| w * x)
            .sum()
    }

    /// A front of light up from the pier feet, in the crown on the next beat.
    fn kick_pulse(&mut self, at: f64, strength: f32) {
        if at - self.last_kick_pulse < PULSE_GAP_S {
            return;
        }
        self.last_kick_pulse = at;
        let period = f64::from(self.ear.period);
        let pos = self.ear.beat_pos - (self.ear.t - at) / period;
        let mut rest = if self.ear.locked {
            1.0 - pos.rem_euclid(1.0)
        } else {
            1.0
        };
        if rest < 0.6 {
            rest += 1.0;
        }
        let colors = self.looks.colors(at);
        let level = strength * self.blend([0.25, 0.45, 1.25, 0.4, 0.6]);
        let mut p = Launch::up(at, (rest * period) as f32, level, colors[0]);
        if self.looks.look != Look::Veins {
            p.zones = zones(&[Zone::Piers, Zone::NaveVault, Zone::Crossing, Zone::Apse]);
        }
        self.veins.launch(p);
    }

    /// Snares run down from the keystones, or along the nave.
    fn snare_pulse(&mut self, at: f64, strength: f32) {
        let colors = self.looks.colors(at);
        let level = strength * self.blend([0.15, 0.3, 1.2, 0.25, 0.5]);
        let mut p = Launch::up(at, self.ear.period, level, colors[1]);
        p.down = true;
        p.width = 5.0;
        if self.bar % 4 >= 2 {
            p.lag = 0.45;
            p.origin_z = if self.bar % 8 >= 4 {
                0.0
            } else {
                plan::ALTAR_Z
            };
        }
        self.veins.launch(p);
    }

    /// Thin, quick pulses for the melody.
    fn melody(&mut self, at: f64, strength: f32) {
        let colors = self.looks.colors(at);
        let level = strength * self.blend([0.3, 0.3, 1.0, 0.45, 0.4]);
        let arrive = plan::FLOW_CROWN / MELODY_SPEED;
        let mut p = Launch::up(at, arrive, level, colors[3]);
        p.width = 1.4;
        let side = (at / f64::from(self.ear.period)) as i64 % 2 == 0;
        p.zones = zones(if side {
            &[Zone::NaveWallL, Zone::AisleL, Zone::NaveVault, Zone::Apse]
        } else {
            &[Zone::NaveWallR, Zone::AisleR, Zone::Crossing, Zone::Altar]
        });
        self.veins.launch(p);
        // Hovering stones move with the melody.
        if self.drift.active() {
            self.breakup.kick(at, strength, self.ear.period);
        }
        let note = self.stroke(at, strength * 0.7);
        self.organ.note(note);
    }

    fn kick(&mut self, at: f64, strength: f32) {
        let attack = self.attack();
        let period = self.ear.period;
        self.hits.kick.hit(at, strength, attack, 0.3 * period);
        self.hits.lines.hit(at, strength, attack, 0.5 * period);
        self.hits.skin.hit(at, strength, attack, 0.35 * period);
        let s = self.stroke(at, strength);
        self.organ.kick(s);
        self.kick_pulse(at, strength);
        self.breakup.kick(at, strength, period);
        if !calm(&self.ear) {
            self.breakup
                .flare(at, strength, period, self.cfg.destruction);
        }
        let heavy = self.section == Section::Drop && strength > 0.75;
        if heavy {
            self.hits.shake.hit(at, 0.45 * strength, 0.012, 0.16);
        }
    }

    fn snare(&mut self, at: f64, strength: f32) {
        let attack = self.attack();
        let period = self.ear.period;
        self.hits.snare.hit(at, strength, attack, 0.3 * period);
        self.hits
            .lines
            .hit(at, 0.7 * strength, attack, 0.4 * period);
        self.hits.skin.hit(at, strength, attack, 0.35 * period);
        self.outside.strike();
        let s = self.stroke(at, strength);
        self.organ.snare(s);
        self.snare_pulse(at, strength);
        // Now and then the light jumps on a snare.
        let busy = self.section == Section::Drop && self.looks.look != Look::Majesty;
        if busy && self.bar % 4 == 3 && self.ear.bar_phase() > 0.6 {
            self.keys.cut(at, KEY_CUT_S);
        }
    }

    fn hat(&mut self, at: f64, strength: f32) {
        let s = self.stroke(at, strength);
        self.organ.hat(s);
    }

    /// Start the score of a drop landing on the current bar.
    fn begin_score(&mut self) {
        self.drops = self.drops.wrapping_add(1);
        self.tron = false;
        let share = self.cfg.skeleton;
        self.score = Some(Drop {
            bar: self.section_bar,
            amount: self.cfg.destruction.min(1.0),
            tron: share >= 0.8 || hash(self.drops, 61) < share,
        });
    }

    /// May the score break the building?
    /// Too soon after the start to break the church for anything but a real drop.
    fn young(&self) -> bool {
        self.born.is_none_or(|b| self.ear.t - b < WHOLE_AT_FIRST_S)
    }

    /// The low end slams back, without being a drop: a jolt, the veins, the key lights and a lifting vault.
    fn slam(&mut self, at: f64, strength: f32) {
        let free = self.controls.whole != Some(true);
        let amount = if free { self.cfg.destruction } else { 0.0 };
        let young = self.young();
        self.breakup.lift(at, &self.ear, strength, amount, young);
        self.keys.cut(at, KEY_CUT_S);
        self.key_bar = self.bar;
        self.impact(at, strength);
    }

    fn may_burst(&self) -> Option<f32> {
        let amount = self.score.map_or(0.0, |d| d.amount);
        (amount > 0.0 && self.controls.whole != Some(true)).then_some(amount)
    }

    /// The big moments of a drop, on their downbeats.
    fn cue(&mut self, cue: Cue, at: f64, eye: [f32; 3]) {
        match cue {
            // A burst into the neon skeleton gives way to real stone in the air.
            Cue::Gather if self.breakup.neon() => self.breakup.surge(at, &self.ear),
            Cue::Gather => self.breakup.form(&self.ear),
            Cue::Tron => {
                if self.score.is_some_and(|d| d.tron) {
                    self.tron = true;
                    self.tron_at = at;
                    self.breakup.fly_home(&self.ear, 2);
                }
            }
            Cue::Stone => {
                if self.tron {
                    self.tron = false;
                    self.tron_at = at;
                }
                self.outside.advance();
            }
            Cue::Slam => {
                self.breakup.fly_home(&self.ear, 1);
            }
            Cue::Burst | Cue::Peak => {
                if let Some(amount) = self.may_burst() {
                    if cue == Cue::Peak {
                        // Onto another world as it opens.
                        self.outside.advance();
                    }
                    if self.breakup.is_out() {
                        self.breakup.surge(at, &self.ear);
                    } else {
                        self.breakup.burst_as(
                            breakup::EXPLODE,
                            at,
                            &self.ear,
                            eye,
                            amount,
                            self.bar,
                        );
                    }
                }
                self.flash(at, FLASH_IMPACT);
                self.impact(at, 1.0);
            }
            Cue::Surge => {
                if self.may_burst().is_some() {
                    self.breakup.surge(at, &self.ear);
                }
                self.impact(at, 0.8);
            }
        }
    }

    fn drop(&mut self, at: f64, eye: [f32; 3]) {
        self.ear.align_downbeat(at);
        self.ear.beats.clear();
        self.bar += 1;
        // A second hit soon after only strikes and the score runs on; a phrase later it's the next drop.
        let fresh = self.section != Section::Drop
            || self
                .score
                .is_none_or(|s| self.bar.saturating_sub(s.bar) >= PHRASE_BARS);
        self.section = Section::Drop;
        self.ear.section = Section::Drop;
        self.section_bar = self.bar;
        if fresh {
            self.begin_score();
        }
        self.looks.choose(&self.ear, &self.cfg, self.bar);
        if matches!(self.looks.look, Look::Majesty | Look::Skeleton) {
            self.looks.look = Look::Alcoves;
        }
        let bar_s = self.ear.beats_s(1.0);
        self.looks.choose_theme(&self.ear, &self.cfg, bar_s);
        self.keys.cut(at, KEY_CUT_S);
        self.key_bar = self.bar;
        let amount = self.cfg.destruction.min(1.0);
        let free = self.controls.whole != Some(true);
        if amount > 0.0 && free && !self.breakup.just_exploded(at) {
            // Always the explosion, and already under way when the news of the hit comes late.
            let hit = self.ear.drop_hit.min(at);
            self.breakup
                .burst_as(breakup::EXPLODE, hit, &self.ear, eye, amount, self.bar);
        }
        self.flash(at, FLASH_DROP);
        self.impact(at, 1.0);
        self.last_drop = at;
    }

    /// Everything answers at once: alcoves, veins, shake.
    fn impact(&mut self, at: f64, strength: f32) {
        let s = self.stroke(at, strength);
        self.organ.all(s);
        let colors = self.looks.colors(at);
        let mut up = Launch::up(at, self.ear.period, 1.3 * strength, colors[3]);
        up.width = 10.0;
        up.zones = ALL_ZONES;
        self.veins.launch(up);
        let mut along = up;
        along.color = colors[0];
        along.lag = 0.6;
        along.origin_z = self.breakup.epicentre[2];
        self.veins.launch(along);
        let attack = self.attack();
        self.hits.shake.hit(at, strength, 0.012, 0.3);
        self.hits
            .lines
            .hit(at, strength, attack, 2.0 * self.ear.period);
        self.hits.kick.hit(at, strength, attack, self.ear.period);
    }

    fn downbeat(&mut self, at: f64, eye: [f32; 3]) {
        self.bar += 1;
        let changed = if self.ear.silent {
            false
        } else {
            self.looks.downbeat(&self.ear, &self.cfg, self.bar)
        };
        if changed {
            self.organ.pattern = self.looks.n;
        }
        if !self.ear.silent {
            let s = self.stroke(at, 0.8);
            self.organ.downbeat(s);
        }
        // Key lights: slow fades between the windows in Majesty, cuts otherwise.
        let busy = !calm(&self.ear);
        if self.looks.look == Look::Majesty || !busy {
            if f64::from(self.bar - self.key_bar) >= KEY_CALM_BARS {
                self.key_bar = self.bar;
                let dur = self.ear.beats_s(BAR * 3.0);
                self.keys.calm(at, dur);
            }
        } else {
            let every = if self.ear.energy > 0.6 || self.build > 0.6 {
                KEY_BARS_BUSY
            } else {
                KEY_BARS_CALM
            };
            if changed || self.bar - self.key_bar >= every {
                self.key_bar = self.bar;
                self.keys.cut(at, KEY_CUT_S);
            }
        }
        let held = self.controls.whole == Some(false);
        if let Some(score) = self.score {
            // Nothing new on the downbeat that already belongs to the next section.
            let on = self.ear.section == Section::Drop;
            if let Some(cue) = arc::cue(self.bar.saturating_sub(score.bar)).filter(|_| on) {
                self.cue(cue, at, eye);
            }
        } else {
            self.breakup.downbeat(
                &self.ear,
                self.bar,
                calm(&self.ear),
                self.cfg.skeleton,
                held,
            );
        }
        self.drift_downbeat(at, eye);
        // A few more flashes as the drop rides.
        let ride = self.bar.saturating_sub(self.section_bar);
        if self.section == Section::Drop && (1..4).contains(&ride) && !self.ear.silent {
            self.flash(at, FLASH_BAR);
        }
    }

    /// May the gentle score run? Only for music that stays on its feet, with nothing bigger going on.
    fn gentle_music(&self) -> bool {
        matches!(
            self.section,
            Section::Intro | Section::Groove | Section::Breakdown | Section::Outro
        ) && !self.ear.silent
            && self.score.is_none()
            && !self.breakup.is_blasted()
            && self.controls.whole.is_none()
            && self.controls.skeleton.is_none()
    }

    /// Something bigger takes over: the gentle opening gives way at once.
    fn check_drift(&mut self) {
        if self.gentle_music() {
            return;
        }
        let t = self.ear.t;
        if self.drift.interrupt(self.bar, t) {
            (self.drift_neon, self.drift_bars) = (false, 0);
            self.breakup.drift_home(t, t + self.ear.beats_s(BAR));
        }
    }

    fn drift_downbeat(&mut self, at: f64, eye: [f32; 3]) {
        if !self.gentle_music() {
            return;
        }
        let phrase = self.bar.saturating_sub(self.section_bar) % PHRASE_BARS == 0;
        let open = self.cfg.destruction.min(1.0);
        let cue = self.drift.downbeat(
            self.bar,
            self.ear.t,
            phrase,
            self.ear.locked,
            open,
            self.cfg.skeleton,
            self.cfg.majesty,
        );
        let bars = |ear: &Ear, n: u32| ear.beats_s(BAR * f64::from(n));
        match cue {
            Some(Gentle::Open { bars: n }) => {
                let secs = bars(&self.ear, n);
                self.breakup.hover(at, secs, open, eye);
            }
            Some(Gentle::Shape) => self.breakup.drift_shape(&self.ear, self.bar),
            Some(Gentle::Close { bars: n }) => {
                let t = self.ear.t;
                let land = t + self.ear.to_downbeat(3.0) + bars(&self.ear, n - 1);
                self.breakup.drift_home(t, land);
            }
            Some(Gentle::NeonOn { bars: n }) => {
                (self.drift_neon, self.drift_since, self.drift_bars) = (true, at, n);
            }
            Some(Gentle::NeonOff { bars: n }) => {
                (self.drift_neon, self.drift_since, self.drift_bars) = (false, at, n);
            }
            None => {}
        }
    }

    fn new_section(&mut self, eye: [f32; 3]) {
        let was = self.section;
        self.section = self.ear.section;
        // A section that starts just before its downbeat is counted belongs to the next bar.
        let bar = self.bar + u32::from(self.ear.bar_phase() > 0.75);
        self.section_bar = bar;
        // The drop event has already done all this for a drop.
        if self.section == Section::Drop && self.ear.t - self.last_drop < 2.0 {
            self.organ.pattern = self.looks.n;
            return;
        }
        if self.section == Section::Drop && self.young() {
            // Early on, an unannounced drop is only a hit.
            self.score = None;
            self.slam(self.ear.t, 0.8);
        } else if self.section == Section::Drop {
            // A drop the events didn't announce: the score starts all the same.
            self.begin_score();
            if let Some(amount) = self.may_burst() {
                let ear = &self.ear;
                self.breakup
                    .burst_as(breakup::EXPLODE, ear.t, ear, eye, amount, bar);
            }
        } else {
            self.score = None;
            self.tron = false;
        }
        self.looks.choose(&self.ear, &self.cfg, self.bar);
        self.looks.count_from(bar);
        if self.section == Section::Breakdown && self.cfg.majesty > 0.0 {
            self.looks.look = Look::Majesty;
        }
        self.organ.pattern = self.looks.n;
        let dur = self
            .ear
            .beats_s(if was == self.section { 1.0 } else { 6.0 });
        self.looks.choose_theme(&self.ear, &self.cfg, dur);
        if calm(&self.ear) {
            self.breakup.end(&self.ear, false);
            let dur = self.ear.beats_s(BAR * 2.0);
            self.keys.calm(self.ear.t, dur);
        } else {
            self.keys.cut(self.ear.t, KEY_CUT_S * 3.0);
        }
        self.key_bar = self.bar;
    }

    fn event(&mut self, e: Event, eye: [f32; 3]) {
        let (at, s) = (e.time, e.strength);
        match e.kind {
            EventKind::Kick => self.kick(at, 0.5 + 0.5 * s),
            EventKind::Snare => self.snare(at, 0.45 + 0.55 * s),
            EventKind::Hat => self.hat(at, 0.4 + 0.6 * s),
            EventKind::PatternHit { stream: 0 } => self.kick(at, 0.35 + 0.4 * s),
            EventKind::PatternHit { stream: 1 } => self.snare(at, 0.3 + 0.4 * s),
            EventKind::PatternHit { stream: 2 } => self.hat(at, 0.3 + 0.4 * s),
            EventKind::Onset
            | EventKind::Motif { .. }
            | EventKind::Shape { .. }
            | EventKind::PatternHit { .. } => {
                if !self.ear.voices_valid {
                    self.melody(at, 0.4 + 0.5 * s);
                }
            }
            EventKind::Crash => self.hits.shake.hit(at, 0.5 * s, 0.012, 0.25),
            EventKind::DropStart => self.drop(at, eye),
            EventKind::SubReturn => {
                // Unless the real drop is here or coming.
                if s > 0.7 && at - self.last_drop > REBURST_GAP_S && !self.ear.drop_within(0.5) {
                    self.slam(at, s);
                }
            }
            EventKind::Resume => {
                self.born = Some(at);
                self.looks.choose(&self.ear, &self.cfg, self.bar);
                self.section_bar = self.bar;
            }
            _ => {}
        }
    }

    /// Advance one frame. The returned `camera` holds only the show's *offsets* (shake in `pos`, `yaw`,
    /// `pitch`, `roll`, and a `fov_deg` offset): the app adds the walker's eye with [`crate::Walker::camera`].
    pub fn update(&mut self, input: &Input) -> CathedralState {
        self.ear.hear(input);
        let (t, dt) = (self.ear.t, self.ear.dt);
        if let Some((then, now)) = self.ear.seek {
            self.keys.rebase(then, now);
            self.breakup.rebase(then, now);
            self.looks.rebase(then, now);
            self.skeleton.rebase(then, now);
            self.ground.rebase(then, now);
            self.land.rebase(then, now);
            self.overlay.rebase(then, now);
            self.organ.clear();
            self.veins.clear();
            self.hits = Hits::default();
            self.last_kick_pulse = f64::NEG_INFINITY;
            self.last_drop = f64::NEG_INFINITY;
            self.score = None;
            self.tron = false;
            self.born = self.born.map(|b| b + now - then);
            self.drift.interrupt(self.bar, t);
            (self.drift_neon, self.drift_bars) = (false, 0);
        }
        self.born.get_or_insert(t);
        if !self.theme_set {
            self.theme_set = true;
            self.looks.choose_theme(&self.ear, &self.cfg, 0.8);
        }
        approach(
            &mut self.hush,
            f32::from(u8::from(self.ear.silent)),
            0.5,
            dt,
        );

        for i in 0..self.ear.due.len() {
            let e = self.ear.due[i];
            self.event(e, input.eye);
        }
        let beats = std::mem::take(&mut self.ear.beats);
        for b in &beats {
            // Builds: the triforium chases on every beat, harder as the tension rises.
            if self.build > 0.4 && self.section == Section::BuildUp {
                let s = self.stroke(b.at, self.build);
                self.organ.hat(s);
            }
            if b.in_bar == 0 {
                self.downbeat(b.at, input.eye);
            }
        }
        self.ear.beats = beats;
        // Just after a drop the analyser's section may not have caught up.
        if self.ear.section != self.section && !self.ear.silent && t - self.last_drop > 0.5 {
            self.new_section(input.eye);
        }
        if self.ear.melody_hit > 0.0 {
            self.melody(t, self.ear.melody_hit);
        }
        if self.ear.bass_hit > 0.0 && self.looks.look == Look::Majesty {
            let color = self.looks.colors(t)[0];
            let mut p = Launch::up(t, 2.0 * self.ear.period, 0.55 * self.ear.bass_hit, color);
            p.width = 12.0;
            self.veins.launch(p);
        }

        match self.controls.whole {
            Some(true) => self.breakup.force_whole(t),
            Some(false) if !self.breakup.is_open() => {
                let amount = self.cfg.destruction.min(1.0);
                if amount > 0.0 {
                    self.breakup
                        .burst(t, &self.ear, input.eye, amount, 0.0, self.bar);
                }
            }
            _ => {}
        }
        if self.ear.silent {
            self.breakup.end(&self.ear, false);
        }
        self.check_drift();

        // ------------------------------------------------------------ build-up
        let building = self.section == Section::BuildUp && !self.ear.silent;
        let rise = if building { self.ear.tension } else { 0.0 };
        approach(&mut self.build, rise, 0.5, dt);
        // Darkness on the last beat before the drop.
        let ride = self.bar.saturating_sub(self.section_bar);
        let beat_of_bar = self.ear.bar_phase() * 4.0;
        let blackout = self.ear.drop_within(f64::from(self.ear.period))
            || (building && ride % 8 == 7 && beat_of_bar >= 3.0 && self.ear.tension > 0.6);
        // Light comes back more gently than it goes, and gentler still with strobes off.
        let back = if self.strobes_on() { 0.06 } else { 0.3 };
        approach(
            &mut self.dark,
            f32::from(u8::from(blackout)),
            if blackout { 0.06 } else { back },
            dt,
        );
        let drop = self.section == Section::Drop;
        approach(&mut self.drop_w, f32::from(u8::from(drop)), 0.15, dt);
        let quiet = calm(&self.ear);
        approach(&mut self.quiet, f32::from(u8::from(quiet)), 0.4, dt);
        // Every fourth bar of a build ends with the stones snapping home.
        let snap = blackout
            || self.controls.whole == Some(true)
            || (building && ride % 4 == 3 && beat_of_bar >= 3.0);
        let float = if snap { 0.0 } else { self.build };
        self.breakup
            .update(&self.ear, self.bar, float, self.cfg.destruction, input.eye);
        if self.breakup.landed {
            self.impact(t, 0.8);
        }
        approach(
            &mut self.open,
            f32::from(u8::from(self.breakup.is_open())),
            0.5,
            dt,
        );

        // ------------------------------------------------------------ looks and skeleton
        // The skeleton look is for a standing church: in the open the alcoves play instead.
        let look = if self.ear.silent {
            Look::Majesty
        } else if self.looks.look == Look::Skeleton
            && (self.breakup.is_open() || self.score.is_some() || self.young())
        {
            Look::Alcoves
        } else {
            self.looks.look
        };
        self.looks.update(&self.ear, look);
        // In a drop the score says when; elsewhere the skeleton is a look like any other.
        let (tron, since) = if self.score.is_some() {
            (self.tron && !self.ear.silent, self.tron_at)
        } else if self.drift_bars > 0 && (self.drift_neon || self.skeleton.to > 0.0) {
            (self.drift_neon, self.drift_since)
        } else {
            (look == Look::Skeleton && self.cfg.skeleton > 0.0, t)
        };
        let neon = self.breakup.neon();
        let want = match self.controls.skeleton {
            Some(on) => f32::from(u8::from(on)),
            None => f32::from(u8::from(tron || neon)),
        };
        if want != self.skeleton.to {
            let forced = self.controls.skeleton.is_some();
            let dur = if forced {
                0.6
            } else if neon {
                0.25
            } else if self.score.is_some() {
                // On in two beats, the stone back over a bar.
                self.ear.beats_s(if want > 0.0 { 2.0 } else { BAR })
            } else if self.drift_bars > 0 {
                // A gentle dissolve takes its bars, both ways.
                let dur = self.ear.beats_s(BAR * f64::from(self.drift_bars));
                if !self.drift_neon {
                    self.drift_bars = 0;
                }
                dur
            } else if want > 0.0 {
                // Quiet music dissolves slowly.
                let bars = if calm(&self.ear) {
                    4
                } else {
                    1 + self.looks.n % 3
                };
                self.ear.beats_s(BAR * f64::from(bars))
            } else if self.ear.silent {
                1.5
            } else {
                self.ear.beats_s(BAR)
            };
            // A burst starts at once; a dissolve eases.
            let ease = if neon { Ease::Out } else { Ease::Smooth };
            let start = if forced || neon { t } else { since };
            self.skeleton.go(want, start, dur, ease);
        }
        self.update_overlay(look, want > 0.0);

        let land = self.land.update(
            &self.ear,
            input.state,
            self.section,
            self.build,
            self.reactive,
            [self.cfg.land_waves, self.cfg.building_wobble],
        );
        self.compose(land)
    }

    /// The standing church as neon: every stone's lines lit, before a dissolve into the bare skeleton,
    /// for a phrase now and then, and at the height of a build-up.
    fn update_overlay(&mut self, look: Look, dissolving: bool) {
        let whole = !self.breakup.is_open() && !self.ear.silent;
        let turn = !matches!(look, Look::Majesty | Look::Skeleton) && self.looks.n % 3 == 0;
        let peak = self.section == Section::BuildUp && self.build > 0.6;
        let on = self.cfg.skeleton > 0.0
            && self.controls.skeleton != Some(false)
            && whole
            && !dissolving
            && (turn || peak);
        let to = if on { self.cfg.skeleton.min(1.0) } else { 0.0 };
        if to != self.overlay.to {
            let beats = if on { BAR } else { 2.0 };
            let dur = self.ear.beats_s(beats).max(0.8);
            self.overlay.go(to, self.ear.t, dur, Ease::Smooth);
        }
    }

    fn compose(&mut self, land: LandShow) -> CathedralState {
        let (t, dt) = (self.ear.t, self.ear.dt);
        let colors = self.looks.colors(t);
        let skeleton = self.skeleton.value(t).clamp(0.0, 1.0);
        let broken = self.breakup.state(t);
        let reveal = broken
            .zones
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != Zone::Floor as usize)
            .map(|(_, z)| z.out.max(z.fall).max(z.gather))
            .fold(0.0, f32::max);
        self.outside.update(
            &self.ear,
            &self.cfg.worlds,
            self.controls.world,
            (reveal * 1.4).min(1.0),
            skeleton,
            self.breakup.is_open() || self.score.is_some(),
        );

        let above = Above {
            open: self.breakup.open_since(),
            gentle: self.breakup.is_gentle(),
            bursts: self.breakup.bursts,
            skeleton,
        };
        self.ground
            .update(&self.ear, &above, &self.outside.state(0.0, 0.0));
        let overlay = self.overlay.value(t).clamp(0.0, 1.0);

        let kick = self.hits.kick.value(t);
        let snare = self.hits.snare.value(t);
        let (hush, build, open, pulse) = (self.hush, self.build, self.open, self.cfg.pulse);
        let loud = 1.0 - hush;
        let breath = wave((t % 1000.0) as f32 * 0.11);
        let white = [1.0; 3];

        // ------------------------------------------------------------ keys
        let warm = mix([1.0, 0.82, 0.62], colors[0], 0.3);
        let tint = mix(
            warm,
            mix(colors[1], colors[0], 0.5),
            1.0 - self.looks.weights[0],
        );
        let tint = mix(tint, warm, 0.45 * open);
        let level = self.blend([1.3, 0.55, 0.45, 0.55, 0.3]) * (1.0 - open) + 0.85 * open;
        let level = level * (1.0 + 0.12 * kick * pulse) * (1.0 - 0.55 * hush);
        // The neon lights the church by itself.
        let level = level * (1.0 - 0.75 * overlay);
        let keys = self.keys.state(t, tint, level, build);

        // ------------------------------------------------------------ alcoves
        let (drop, quiet) = (self.drop_w, self.quiet);
        // In a drop the alcoves play hard whatever the look.
        let gain = self.blend([0.35, 1.4, 0.55, 0.55, 0.65]).max(0.8 * drop) * pulse;
        let rainbow = self.looks.rainbow();
        let slow = (t % 1000.0) as f32;
        let mut alcoves = [AlcoveLight::default(); NUM_ALCOVES];
        for (i, out) in alcoves.iter_mut().enumerate() {
            let a = &self.plan[i];
            let role = lamps::role(i, a.kind, self.organ.pattern, rainbow);
            let want = self.custom[i].unwrap_or_else(|| {
                let c = colors[role];
                let peak = c[0].max(c[1]).max(c[2]).max(1e-3);
                scale(c, 1.0 / peak)
            });
            for (now, to) in self.tints[i].iter_mut().zip(want) {
                approach(now, to, 0.15, dt);
            }
            // Slow waves from the west door to the altar.
            let swell = wave(slow * 0.09 - a.along * 0.9);
            let majesty = 0.45 + 0.6 * swell * swell + 0.2 * self.ear.bass;
            let rest = self.blend([majesty, 0.08, 0.08, 0.12, 0.08]);
            // Quiet music never leaves the alcoves black.
            let rest = rest.max(0.6 * majesty * quiet);
            let rest = rest + 0.12 * build * wave(slow * 2.0 - a.along);
            let rest = rest * loud + hush * (0.06 + 0.16 * swell);
            // Every lamp thumps with the kick; the pattern plays on top.
            let size = if self.strobes_on() { 0.45 } else { 0.25 };
            let thump = size * kick * pulse * (1.0 - quiet) * loud;
            let level = rest + thump + self.organ.hit_level(i, t) * gain;
            *out = AlcoveLight {
                color: self.tints[i],
                level: (level * (1.0 - 0.85 * self.dark)).clamp(0.0, 1.5),
            };
        }

        // ------------------------------------------------------------ veins
        let glow = self.blend([0.12, 0.08, 0.3, 0.1, 0.15]) * (0.35 + 0.9 * self.ear.bass) * pulse;
        let beat = 1.0 + 1.2 * kick * pulse * (1.0 - self.quiet);
        let veins = (glow.max(0.3 * drop * pulse) * beat * loud + hush * (0.05 + 0.05 * breath))
            * (1.0 - 0.8 * self.dark);
        let pulses = self.veins.state(t, !self.strobes_on(), pulse);

        // ------------------------------------------------------------ air
        let ambient_level = self.blend([0.30, 0.035, 0.03, 0.045, 0.03]) * loud + 0.016 * hush;
        let ambient = scale(mix(colors[2], white, 0.25), ambient_level * (1.0 + open));
        let windows = self.blend([0.75, 0.22, 0.18, 0.4, 0.3]) * loud
            + hush * (0.35 + 0.15 * breath)
            + 0.22 * snare * pulse;
        let haze = self.blend([0.38, 0.35, 0.25, 0.3, 0.55]) + 0.12 * open;

        // ------------------------------------------------------------ lines
        let hit = self.hits.lines.value(t);
        let mut lines = skeleton * (0.6 + 0.6 * hit * pulse);
        lines += overlay * (0.55 + 0.45 * hit * pulse);
        lines += build * (0.12 + 0.3 * wave((self.ear.beat_pos * 2.0 % 64.0) as f32));
        lines += (0.15 * open + 0.3 * (1.0 - self.quiet)) * hit * pulse;
        let lines = (lines * (1.0 - 0.7 * self.dark)).clamp(0.0, 1.5);

        let exposure = self.cfg.brightness
            * (0.95 + 0.1 * drop * loud)
            * (1.0 - 0.3 * hush)
            * (1.0 - 0.6 * self.dark);
        approach(
            &mut self.state.exposure,
            exposure.clamp(0.05, 1.6),
            0.08,
            dt,
        );

        // ------------------------------------------------------------ flash and shake
        let strobe_color = mix(white, colors[3], 0.4);
        let luma = 0.2126 * strobe_color[0] + 0.7152 * strobe_color[1] + 0.0722 * strobe_color[2];
        let strobe = self
            .limiter
            .step(t, dt, self.controls.strobe_enabled, 1.0, luma);
        let shake = (self.hits.shake.value(t) * self.cfg.shake).clamp(0.0, 1.0);
        let w = (t % 100.0) as f32;
        let camera = CathedralCamera {
            pos: [
                shake * SHAKE_M * (w * 71.0).sin(),
                shake * SHAKE_M * (w * 89.0 + 1.0).sin(),
                0.0,
            ],
            yaw: 0.0,
            pitch: shake * SHAKE_ROLL * 0.6 * (w * 97.0).sin(),
            roll: shake * SHAKE_ROLL * (w * 53.0).sin(),
            fov_deg: (shake * SHAKE_FOV).min(4.0),
        };

        self.state = CathedralState {
            time: t as f32,
            beat_phase: self.ear.beat_pos.rem_euclid(1.0) as f32,
            bar_phase: self.ear.bar_phase(),
            camera,
            colors,
            ambient,
            keys,
            alcoves,
            windows: windows.clamp(0.0, 1.5),
            veins: veins.clamp(0.0, 1.0),
            pulses,
            skin: self.looks.skin(self.hits.skin.value(t).clamp(0.0, 1.0)),
            skeleton,
            lines,
            overlay: overlay * (0.7 + 0.3 * kick) * (1.0 - 0.7 * self.dark),
            broken,
            floor: self.ground.state(&self.ear),
            world: self.outside.state(kick, snare),
            land,
            haze: haze.clamp(0.0, 1.0),
            exposure: self.state.exposure,
            strobe,
            strobe_color,
            max_rise: self.max_rise(),
        };
        self.state
    }
}
