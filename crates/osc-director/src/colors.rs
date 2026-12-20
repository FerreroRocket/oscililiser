//! Phase 13: resolve the frame's [`SceneColors`] from the built-in palette and the active custom preset
//! (element overrides, scope gradient, colour cycle, sound-colour rules). Pure and deterministic: it reads
//! only the frame time, the beat clock, the section and the events it is handed.

use osc_core::color::{
    ColorConfig, ColorCycle, CycleStyle, CycleTarget, CycleTrigger, ElementSlot, GradientMode,
    MAX_GRADIENT_STOPS, RuleTarget, SoundClass, mix_rgb, rotate_hue,
};
use osc_core::scene::{BeatClock, Rgb};
use osc_core::{Event, EventKind, Palette, PaletteColors, SceneColors, Section};

/// A scope tint fades back over this long after its hold. Seconds.
const TINT_FADE_S: f64 = 0.15;
/// A drop step within this long of the previous one is the same drop (DropStart and the section change
/// both announce it). Seconds.
const DROP_DEBOUNCE_S: f64 = 4.0;
/// Switching presets live crossfades the element colours over this long. Seconds.
const SWITCH_FADE_S: f64 = 0.4;
/// Harsh mode pulls the (solid) scope colour this far towards the accent at full shift (as the palette's
/// beam colour does).
const HARSH_PULL: f32 = 0.6;

/// A preset with every colour parsed to linear RGB (unparseable colours count as unset).
#[derive(Debug, Clone, PartialEq)]
struct Resolved {
    base: Palette,
    elements: [Option<Rgb>; ElementSlot::COUNT],
    mode: GradientMode,
    stops: Vec<(f32, Rgb)>,
    cycle: ColorCycle,
    cycle_colors: Vec<Rgb>,
    rules: Vec<Rule>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rule {
    sound: SoundClass,
    min_strength: f32,
    color: Rgb,
    target: RuleTarget,
    hold_s: f64,
    mix: f32,
}

impl Resolved {
    fn new(cfg: &ColorConfig) -> Option<Resolved> {
        let p = cfg.active()?;
        let lin = |c: &osc_core::Color| c.to_linear().ok();
        let mut elements = [None; ElementSlot::COUNT];
        for slot in ElementSlot::ALL {
            elements[slot as usize] = p.elements.get(slot).and_then(lin);
        }
        let mut stops: Vec<(f32, Rgb)> = p
            .scope
            .stops
            .iter()
            .filter_map(|s| Some((s.at.clamp(0.0, 1.0), lin(&s.color)?)))
            .filter(|s| s.0.is_finite())
            .take(MAX_GRADIENT_STOPS)
            .collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mode = if stops.len() >= 2 {
            p.scope.mode
        } else {
            GradientMode::Solid
        };
        let rules = p
            .sounds
            .iter()
            .take(osc_core::color::MAX_SOUND_RULES)
            .filter_map(|r| {
                Some(Rule {
                    sound: r.sound,
                    min_strength: finite_or(r.min_strength, 0.0),
                    color: lin(&r.color)?,
                    target: r.target,
                    hold_s: f64::from(finite_or(r.hold_ms, 0.0).clamp(0.0, 2000.0)) / 1000.0,
                    mix: finite_or(r.mix, 0.0).clamp(0.0, 1.0),
                })
            })
            .collect();
        Some(Resolved {
            base: p.base,
            elements,
            mode,
            stops,
            cycle: p.cycle.clone(),
            cycle_colors: p.cycle.colors.iter().filter_map(lin).collect(),
            rules,
        })
    }

    fn rule_for(&self, e: &Event) -> Option<Rule> {
        let strength = finite_or(e.strength, 0.0);
        self.rules
            .iter()
            .find(|r| r.sound.matches(e.kind) && strength >= r.min_strength)
            .copied()
    }
}

fn finite_or(x: f32, or: f32) -> f32 {
    if x.is_finite() { x } else { or }
}

/// The scope tint from the latest matching sound rule.
#[derive(Debug, Clone, Copy)]
struct Tint {
    color: Rgb,
    mix: f32,
    start: f64,
    hold_s: f64,
}

/// The colour state carried between frames.
#[derive(Debug, Clone)]
pub(crate) struct ColorState {
    /// Name of the active preset ("" = none).
    active: String,
    preset: Option<Resolved>,
    /// Cycle position in steps: glides from `from` to `to`, starting at `glide_start`.
    from: f64,
    to: f64,
    glide_start: f64,
    last_beat_phase: Option<f32>,
    last_bar_phase: Option<f32>,
    last_section: Section,
    last_drop_step: f64,
    tint: Option<Tint>,
    /// Colour of the current sweep beams from a Sweep rule.
    sweep: Option<Rgb>,
    /// The last frame's output; a live preset switch fades from `fade_from`.
    last: Option<SceneColors>,
    fade_from: Option<SceneColors>,
    fade_start: Option<f64>,
}

impl ColorState {
    pub(crate) fn new(cfg: &ColorConfig) -> ColorState {
        let preset = Resolved::new(cfg);
        ColorState {
            active: if preset.is_some() {
                cfg.preset.clone()
            } else {
                String::new()
            },
            preset,
            from: 0.0,
            to: 0.0,
            glide_start: f64::NEG_INFINITY,
            last_beat_phase: None,
            last_bar_phase: None,
            last_section: Section::Intro,
            last_drop_step: f64::NEG_INFINITY,
            tint: None,
            sweep: None,
            last: None,
            fade_from: None,
            fade_start: None,
        }
    }

    /// Forget the frame-to-frame memory (a seek), keeping the active preset.
    pub(crate) fn fresh(&self) -> ColorState {
        ColorState {
            active: self.active.clone(),
            preset: self.preset.clone(),
            ..ColorState::new(&ColorConfig::default())
        }
    }

    /// Hot reload (the panel saves, the visualiser calls `Director::set_config`). Takes effect on the
    /// next frame: switching to another preset crossfades the element colours over `SWITCH_FADE_S`;
    /// edits to the active preset (colours, gradient, cycle, rules) apply at once.
    pub(crate) fn set_config(&mut self, cfg: &ColorConfig) {
        let next = Resolved::new(cfg);
        let name = if next.is_some() {
            cfg.preset.clone()
        } else {
            String::new()
        };
        if name != self.active {
            self.active = name;
            self.preset = next;
            self.tint = None;
            self.sweep = None;
            if let Some(last) = self.last {
                self.fade_from = Some(last);
                self.fade_start = None;
            }
        } else if next != self.preset {
            self.preset = next;
        }
    }

    /// The palette whose colours are the base this frame: the preset's `base`, or the built-in one.
    pub(crate) fn base_palette(&self, builtin: Palette) -> Palette {
        self.preset.as_ref().map_or(builtin, |p| p.base)
    }

    /// One due event. Returns the colour for the spawns this event creates, if a rule colours them.
    /// `at` is when the event shows (its spawns' start time), `time` the frame time.
    pub(crate) fn event(&mut self, e: &Event, at: f64, time: f64) -> Option<Rgb> {
        let p = self.preset.as_ref()?;
        let rule = p.rule_for(e);
        // cycle triggers
        let trig = p.cycle.trigger;
        if (trig == CycleTrigger::Drop && e.kind == EventKind::DropStart)
            || (trig == CycleTrigger::Impact && e.kind == EventKind::SubReturn)
        {
            if trig == CycleTrigger::Drop {
                self.drop_step(time);
            } else {
                self.step(time);
            }
        }
        if matches!(e.kind, EventKind::SweepStart { .. }) {
            self.sweep = rule
                .filter(|r| r.target != RuleTarget::Scope)
                .map(|r| r.color);
        }
        let rule = rule?;
        if rule.target != RuleTarget::Effects {
            // A newer rule replaces an older one.
            self.tint = Some(Tint {
                color: rule.color,
                mix: rule.mix,
                start: at,
                hold_s: rule.hold_s,
            });
        }
        (rule.target != RuleTarget::Scope).then_some(rule.color)
    }

    fn step(&mut self, time: f64) {
        self.from = self.position(time);
        self.to += 1.0;
        self.glide_start = time;
    }

    fn drop_step(&mut self, time: f64) {
        if time - self.last_drop_step >= DROP_DEBOUNCE_S {
            self.last_drop_step = time;
            self.step(time);
        }
    }

    /// The cycle position (steps) shown at `time`, gliding.
    fn position(&self, time: f64) -> f64 {
        let glide = self.preset.as_ref().map_or(0.0, |p| {
            f64::from(finite_or(p.cycle.glide_ms, 0.0).max(0.0)) / 1000.0
        });
        let u = if glide <= 0.0 {
            1.0
        } else {
            ((time - self.glide_start) / glide).clamp(0.0, 1.0)
        };
        let u = u * u * (3.0 - 2.0 * u);
        self.from + (self.to - self.from) * u
    }

    /// Resolve this frame's colours. `colors` are the crossfaded, harsh-shifted palette colours of
    /// [`ColorState::base_palette`]; `harsh_shift` 0..1 is the Director's harsh-mode colour shift.
    pub(crate) fn frame(
        &mut self,
        time: f64,
        beat: &BeatClock,
        section: Section,
        colors: &PaletteColors,
        harsh_shift: f32,
    ) -> SceneColors {
        // beat-clock and section triggers
        let wrapped = |last: Option<f32>, now: f32| last.is_some_and(|l| now < l - 0.5);
        let beat_wrap = wrapped(self.last_beat_phase, beat.beat_phase);
        let bar_wrap = wrapped(self.last_bar_phase, beat.bar_phase);
        let to_drop = section == Section::Drop && self.last_section != Section::Drop;
        self.last_beat_phase = beat.beat_phase.is_finite().then_some(beat.beat_phase);
        self.last_bar_phase = beat.bar_phase.is_finite().then_some(beat.bar_phase);
        self.last_section = section;
        if let Some(trig) = self.preset.as_ref().map(|p| p.cycle.trigger) {
            match trig {
                CycleTrigger::Beat if beat_wrap => self.step(time),
                CycleTrigger::Bar if bar_wrap => self.step(time),
                CycleTrigger::Drop if to_drop => self.drop_step(time),
                _ => {}
            }
        }

        let mut out = SceneColors::from_palette(colors);
        if let Some(p) = &self.preset {
            for slot in ElementSlot::ALL {
                if let Some(c) = p.elements[slot as usize] {
                    out.elements[slot as usize] = c;
                    out.varied &= !slot.bit();
                }
            }
            // Harsh mode still pulls a custom scope colour towards the accent, like the palette's beam.
            if p.elements[ElementSlot::Scope as usize].is_some() {
                let s = ElementSlot::Scope as usize;
                out.elements[s] = mix_rgb(
                    out.elements[s],
                    out.elements[ElementSlot::Accent as usize],
                    HARSH_PULL * harsh_shift.clamp(0.0, 1.0),
                );
            }
            if p.mode != GradientMode::Solid {
                out.scope_mode = p.mode;
                out.scope_stop_count = p.stops.len() as u8;
                for (dst, src) in out.scope_stops.iter_mut().zip(&p.stops) {
                    *dst = *src;
                }
            }
            if let Some(c) = self.sweep {
                out.elements[ElementSlot::Sweeps as usize] = c;
                out.varied &= !ElementSlot::Sweeps.bit();
            }
            self.apply_cycle(p, time, &mut out);
            if let Some(t) = self.tint {
                let age = time - t.start;
                let m = if age < t.hold_s {
                    1.0
                } else {
                    (1.0 - (age - t.hold_s) / TINT_FADE_S).max(0.0)
                };
                if m <= 0.0 {
                    self.tint = None;
                } else if age >= 0.0 {
                    out.scope_tint = t.color;
                    out.scope_tint_mix = t.mix * m as f32;
                }
            }
        }

        // live preset switch: crossfade the element colours (gradient and tint switch at once)
        if let Some(from) = self.fade_from {
            let start = *self.fade_start.get_or_insert(time);
            let u = ((time - start) / SWITCH_FADE_S).clamp(0.0, 1.0) as f32;
            if u >= 1.0 {
                self.fade_from = None;
            } else {
                for (o, f) in out.elements.iter_mut().zip(from.elements) {
                    *o = mix_rgb(f, *o, u);
                }
            }
        }
        self.last = Some(out);
        out
    }

    fn apply_cycle(&self, p: &Resolved, time: f64, out: &mut SceneColors) {
        let cy = &p.cycle;
        if cy.trigger == CycleTrigger::None {
            return;
        }
        let pos = if cy.trigger == CycleTrigger::Continuous {
            let period = f64::from(finite_or(cy.period_s, 8.0).max(0.5));
            let per_cycle = match cy.style {
                CycleStyle::Rainbow => 360.0 / f64::from(finite_or(cy.step_degrees, 60.0).max(1.0)),
                CycleStyle::Stops => p.cycle_colors.len() as f64,
            };
            (time / period).rem_euclid(1.0) * per_cycle
        } else {
            self.position(time)
        };
        let change: Box<dyn Fn(Rgb) -> Rgb> = match cy.style {
            CycleStyle::Rainbow => {
                let deg = (pos * f64::from(finite_or(cy.step_degrees, 60.0))).rem_euclid(360.0);
                if deg == 0.0 {
                    return;
                }
                Box::new(move |c| rotate_hue(c, deg as f32))
            }
            CycleStyle::Stops => {
                let n = p.cycle_colors.len();
                if n == 0 {
                    return;
                }
                let i = pos.floor();
                let f = (pos - i) as f32;
                let i = i.rem_euclid(n as f64) as usize;
                let c = mix_rgb(p.cycle_colors[i], p.cycle_colors[(i + 1) % n], f);
                Box::new(move |_| c)
            }
        };
        let n = usize::from(out.scope_stop_count).min(MAX_GRADIENT_STOPS);
        for st in out.scope_stops.iter_mut().take(n) {
            st.1 = change(st.1);
        }
        match cy.target {
            CycleTarget::Scope => {
                let s = ElementSlot::Scope as usize;
                out.elements[s] = change(out.elements[s]);
            }
            CycleTarget::All => {
                for slot in ElementSlot::ALL {
                    if !matches!(slot, ElementSlot::Background | ElementSlot::Strobe) {
                        out.elements[slot as usize] = change(out.elements[slot as usize]);
                    }
                }
            }
        }
    }
}

/// Colour the spawns `spawns[from..]` (created by one event) with a sound rule's colour.
pub(crate) fn color_spawns(spawns: &mut [osc_core::scene::Spawn], from: usize, color: Rgb) {
    for s in spawns.iter_mut().skip(from) {
        s.color = Some(color);
    }
}
