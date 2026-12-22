//! Phase 13 contract: custom colour presets.
//!
//! A preset lives in the user's settings file as `[color.presets.<name>]`, and is activated with
//! `color.preset = "<name>"`. An empty name means the built-in `director.palette`.
//!
//! A preset can set:
//! - **Elements:** the colour of each element. Anything left unset comes from its `base` built-in palette.
//! - **Scope:** a gradient on the oscilloscope trace, either across the screen, from the centre out, or by
//!   amplitude.
//! - **Cycle:** colour changes over time, e.g. a rainbow step on every drop or on every beat.
//! - **Sounds:** rules that colour sounds, e.g. strong kicks and bass hits turn their effects light blue.
//!
//! The Director resolves all of this each frame into [`crate::scene::SceneColors`], and colours individual
//! spawns through `Spawn::color`. The renderer only ever draws resolved linear RGB.
//!
//! Example (settings.toml):
//! ```toml
//! [color]
//! preset = "ice"
//!
//! [color.presets.ice]
//! base = "prodigy"
//! elements.lasers = "#ff40c0"
//! scope.mode = "radial"                    # centre -> edges
//! scope.stops = [{ at = 0.0, color = "#3060ff" }, { at = 1.0, color = "#9030ff" }]
//! cycle.trigger = "drop"                   # every drop...
//! cycle.style = "rainbow"                  # ...rotates the hue
//! cycle.step_degrees = 60
//! [[color.presets.ice.sounds]]
//! sound = "kick"
//! min_strength = 0.7
//! color = "#88ccff"                        # strong quick bass hits: light blue
//! target = "both"
//! hold_ms = 150
//! ```

use crate::event::EventKind;
use crate::scene::{Palette, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most gradient stops in one gradient (the renderer passes them in a fixed-size uniform).
pub const MAX_GRADIENT_STOPS: usize = 8;
/// The most sound-colour rules in one preset.
pub const MAX_SOUND_RULES: usize = 16;
/// The most colours in a `cycle.colors` list.
pub const MAX_CYCLE_COLORS: usize = 16;

/// `[color]`: which preset is active, and the user's presets.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorConfig {
    /// Active custom preset; `""` uses the built-in `director.palette`. Must name a key of `presets`.
    pub preset: String,
    /// User presets by name. Names: 1–32 characters of letters, digits, `_` and `-`.
    pub presets: BTreeMap<String, ColorPreset>,
}

/// One custom colour preset.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorPreset {
    /// The built-in palette that supplies every colour not set here.
    pub base: Palette,
    /// Per-element colours.
    pub elements: ElementColors,
    /// Oscilloscope trace colouring (gradient).
    pub scope: ScopeColoring,
    /// Colour changes over time.
    pub cycle: ColorCycle,
    /// Per-sound colour rules, checked in order. The first matching rule wins for a given event.
    pub sounds: Vec<SoundColorRule>,
}

/// A colour in a preset. Either `"#rrggbb"` (sRGB, as in any colour picker) or `[r, g, b]` linear RGB
/// (values above 1 are HDR emission).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Color {
    /// `"#rrggbb"` or `"#rgb"`, sRGB.
    Hex(String),
    /// Linear RGB, components ≥ 0.
    Linear([f32; 3]),
}

impl Color {
    /// The colour as linear RGB (sRGB hex is decoded with the standard sRGB transfer curve).
    pub fn to_linear(&self) -> Result<Rgb, String> {
        match self {
            Color::Linear(c) => {
                if c.iter().all(|x| x.is_finite() && *x >= 0.0) {
                    Ok(*c)
                } else {
                    Err(format!("colour {c:?}: components must be finite and ≥ 0"))
                }
            }
            Color::Hex(s) => {
                let h = s.strip_prefix('#').unwrap_or(s);
                if !h.is_ascii() {
                    // (byte slicing below needs ASCII)
                    return Err(format!("colour {s:?}: expected #rrggbb"));
                }
                let digits: Vec<u8> = match h.len() {
                    3 => h
                        .chars()
                        .map(|c| c.to_digit(16).map(|d| (d * 17) as u8))
                        .collect::<Option<_>>(),
                    6 => (0..3)
                        .map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok())
                        .collect::<Option<_>>(),
                    _ => None,
                }
                .ok_or_else(|| format!("colour {s:?}: expected #rrggbb"))?;
                let lin = |v: u8| {
                    let c = v as f32 / 255.0;
                    if c <= 0.04045 {
                        c / 12.92
                    } else {
                        ((c + 0.055) / 1.055).powf(2.4)
                    }
                };
                Ok([lin(digits[0]), lin(digits[1]), lin(digits[2])])
            }
        }
    }

    /// `"#rrggbb"` for a linear colour (clamped to 0..1; for the panel's colour pickers).
    pub fn hex_from_linear(c: Rgb) -> String {
        let enc = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            let s = if x <= 0.0031308 {
                x * 12.92
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0).round() as u8
        };
        format!("#{:02x}{:02x}{:02x}", enc(c[0]), enc(c[1]), enc(c[2]))
    }
}

/// Which drawn element a colour belongs to. Indexes [`crate::scene::SceneColors::elements`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementSlot {
    /// The oscilloscope trace (when no gradient is set).
    Scope = 0,
    /// The Lissajous / XY figure.
    Lissajous,
    /// Zigzag bursts.
    Zigzag,
    /// Lasers.
    Lasers,
    /// Split lasers (Phase 8).
    SplitLaser,
    /// Spotlights.
    Spotlight,
    /// Spot beams (Phase 9).
    SpotBeam,
    /// Blinders (flash lamps). Unset: the preset's Spotlight colour, else `show.desk.blinder_color`.
    Blinders,
    /// Sweeping beams.
    Sweeps,
    /// Flares.
    Flares,
    /// Ghost traces.
    Ghosts,
    /// The accent colour (harsh-mode shift target, misc. highlights).
    Accent,
    /// The fast-phosphor flash tint.
    FlashTint,
    /// The strobe / full-screen flash colour.
    Strobe,
    /// The unlit-phosphor background.
    Background,
}

impl ElementSlot {
    /// Number of slots.
    pub const COUNT: usize = 15;
    /// Every slot, in index order.
    pub const ALL: [ElementSlot; ElementSlot::COUNT] = [
        ElementSlot::Scope,
        ElementSlot::Lissajous,
        ElementSlot::Zigzag,
        ElementSlot::Lasers,
        ElementSlot::SplitLaser,
        ElementSlot::Spotlight,
        ElementSlot::SpotBeam,
        ElementSlot::Blinders,
        ElementSlot::Sweeps,
        ElementSlot::Flares,
        ElementSlot::Ghosts,
        ElementSlot::Accent,
        ElementSlot::FlashTint,
        ElementSlot::Strobe,
        ElementSlot::Background,
    ];
}

impl ElementSlot {
    /// The slot's key under `elements.` (snake_case, as in the settings file).
    pub fn name(self) -> &'static str {
        match self {
            ElementSlot::Scope => "scope",
            ElementSlot::Lissajous => "lissajous",
            ElementSlot::Zigzag => "zigzag",
            ElementSlot::Lasers => "lasers",
            ElementSlot::SplitLaser => "split_laser",
            ElementSlot::Spotlight => "spotlight",
            ElementSlot::SpotBeam => "spot_beam",
            ElementSlot::Blinders => "blinders",
            ElementSlot::Sweeps => "sweeps",
            ElementSlot::Flares => "flares",
            ElementSlot::Ghosts => "ghosts",
            ElementSlot::Accent => "accent",
            ElementSlot::FlashTint => "flash_tint",
            ElementSlot::Strobe => "strobe",
            ElementSlot::Background => "background",
        }
    }

    /// Bit of this slot in [`crate::scene::SceneColors::varied`].
    pub fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// `elements.*`: per-element colours. Unset (absent) means "from the base palette".
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ElementColors {
    /// Oscilloscope trace.
    pub scope: Option<Color>,
    /// Lissajous figure.
    pub lissajous: Option<Color>,
    /// Zigzags.
    pub zigzag: Option<Color>,
    /// Lasers.
    pub lasers: Option<Color>,
    /// Split lasers.
    pub split_laser: Option<Color>,
    /// Spotlights.
    pub spotlight: Option<Color>,
    /// Spot beams.
    pub spot_beam: Option<Color>,
    /// Blinders (flash lamps). Unset: the Spotlight colour if set, else `show.desk.blinder_color`.
    pub blinders: Option<Color>,
    /// Sweeping beams.
    pub sweeps: Option<Color>,
    /// Flares.
    pub flares: Option<Color>,
    /// Ghost traces.
    pub ghosts: Option<Color>,
    /// Accent.
    pub accent: Option<Color>,
    /// Fast-phosphor flash tint.
    pub flash_tint: Option<Color>,
    /// Strobe colour. Brightness is still set by the FlashLimiter.
    pub strobe: Option<Color>,
    /// Background glass (keep it very dark).
    pub background: Option<Color>,
}

impl ElementColors {
    /// The colour set for `slot`, if any.
    pub fn get(&self, slot: ElementSlot) -> Option<&Color> {
        match slot {
            ElementSlot::Scope => self.scope.as_ref(),
            ElementSlot::Lissajous => self.lissajous.as_ref(),
            ElementSlot::Zigzag => self.zigzag.as_ref(),
            ElementSlot::Lasers => self.lasers.as_ref(),
            ElementSlot::SplitLaser => self.split_laser.as_ref(),
            ElementSlot::Spotlight => self.spotlight.as_ref(),
            ElementSlot::SpotBeam => self.spot_beam.as_ref(),
            ElementSlot::Blinders => self.blinders.as_ref(),
            ElementSlot::Sweeps => self.sweeps.as_ref(),
            ElementSlot::Flares => self.flares.as_ref(),
            ElementSlot::Ghosts => self.ghosts.as_ref(),
            ElementSlot::Accent => self.accent.as_ref(),
            ElementSlot::FlashTint => self.flash_tint.as_ref(),
            ElementSlot::Strobe => self.strobe.as_ref(),
            ElementSlot::Background => self.background.as_ref(),
        }
    }
}

/// How a gradient maps onto the oscilloscope trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientMode {
    /// One colour (the element colour; `stops` ignored).
    #[default]
    Solid,
    /// Left (0) to right (1) across the screen.
    Horizontal,
    /// Bottom (0) to top (1).
    Vertical,
    /// Screen centre (0) to the edges/corners (1), e.g. blue in the centre fading to purple at the edges.
    Radial,
    /// By the trace's distance from its centre line: quiet parts (0) vs peaks (1).
    Amplitude,
}

/// One gradient stop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradientStop {
    /// Position 0..1 along the gradient. Stops must be in ascending order.
    pub at: f32,
    /// Colour at this position.
    pub color: Color,
}

/// `scope.*`: oscilloscope trace colouring.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScopeColoring {
    /// Gradient mapping.
    pub mode: GradientMode,
    /// 2..=8 stops for a gradient mode (ignored for `solid`).
    pub stops: Vec<GradientStop>,
}

/// What advances a colour cycle by one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CycleTrigger {
    /// No cycling.
    #[default]
    None,
    /// Every beat.
    Beat,
    /// Every bar (downbeat).
    Bar,
    /// Every drop (section drop / DropStart).
    Drop,
    /// Every impact (big bass hit after a gap, `SubReturn`).
    Impact,
    /// Continuously, one full cycle every `period_s` seconds.
    Continuous,
}

/// How a cycle step changes colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CycleStyle {
    /// Rotate the hue of the affected colours by `step_degrees` per step (continuous: 360° per period).
    #[default]
    Rainbow,
    /// Step through `colors` in order (the affected colours are replaced by the current one).
    Stops,
}

/// Which colours a cycle affects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CycleTarget {
    /// The oscilloscope trace (its colour or all its gradient stops).
    #[default]
    Scope,
    /// Every element colour except background and strobe.
    All,
}

/// `cycle.*`: colour changes over time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorCycle {
    /// What advances the cycle.
    pub trigger: CycleTrigger,
    /// Rainbow hue rotation, or stepping through `colors`.
    pub style: CycleStyle,
    /// Rainbow: hue degrees per step (1..=360).
    pub step_degrees: f32,
    /// Continuous: seconds per full cycle (≥ 0.5).
    pub period_s: f32,
    /// Stops: the colours to step through (2..=16).
    pub colors: Vec<Color>,
    /// What it affects.
    pub target: CycleTarget,
    /// Each step glides to its new colour over this long (0 = snap). Milliseconds, 0..=2000.
    pub glide_ms: f32,
}

impl Default for ColorCycle {
    fn default() -> Self {
        ColorCycle {
            trigger: CycleTrigger::None,
            style: CycleStyle::Rainbow,
            step_degrees: 60.0,
            period_s: 8.0,
            colors: Vec::new(),
            target: CycleTarget::Scope,
            glide_ms: 120.0,
        }
    }
}

/// Which sounds a [`SoundColorRule`] matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundClass {
    /// Kick drums (short, strong low hits).
    Kick,
    /// Snares and claps.
    Snare,
    /// Hi-hats and cymbals.
    Hat,
    /// Bass hits / bass onsets (including pattern-memory bass hits).
    Bass,
    /// Impacts: big bass hits after a gap (`SubReturn`).
    Impact,
    /// Drops (`DropStart`).
    Drop,
    /// Sweeping sounds (`SweepStart`; risers, dives, zaps).
    Sweep,
    /// Any percussive onset.
    Any,
}

/// What a sound rule colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleTarget {
    /// The effects that sound spawns (flares, spotlights, spot beams, lasers, sweeps...).
    #[default]
    Effects,
    /// The oscilloscope trace, briefly tinted.
    Scope,
    /// Both.
    Both,
}

/// One "this sound is this colour" rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundColorRule {
    /// Which sounds.
    pub sound: SoundClass,
    /// Only events at least this strong (0..1); e.g. 0.7 for "strong" hits.
    pub min_strength: f32,
    /// The colour.
    pub color: Color,
    /// What it colours.
    pub target: RuleTarget,
    /// Scope tint: how long it holds before fading back. Milliseconds, 0..=2000.
    pub hold_ms: f32,
    /// Scope tint strength 0..1 (1 = fully this colour).
    pub mix: f32,
}

impl Default for SoundColorRule {
    fn default() -> Self {
        SoundColorRule {
            sound: SoundClass::Kick,
            min_strength: 0.0,
            color: Color::Hex("#88ccff".into()),
            target: RuleTarget::Effects,
            hold_ms: 150.0,
            mix: 0.8,
        }
    }
}

// ------------------------------------------------------------------------------------------ helpers

/// Longest preset name.
pub const MAX_PRESET_NAME: usize = 32;
/// Gradient-free limits checked by [`ColorConfig::validate_into`].
const MAX_HOLD_MS: f32 = 2000.0;

/// True for a valid preset name: 1–32 characters of `[A-Za-z0-9_-]`.
pub fn valid_preset_name(name: &str) -> bool {
    (1..=MAX_PRESET_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl SoundClass {
    /// Every class, in a stable order (for UIs).
    pub const ALL: [SoundClass; 8] = [
        SoundClass::Kick,
        SoundClass::Snare,
        SoundClass::Hat,
        SoundClass::Bass,
        SoundClass::Impact,
        SoundClass::Drop,
        SoundClass::Sweep,
        SoundClass::Any,
    ];

    /// Does an event of this kind belong to this class?
    ///
    /// Kick/Snare/Hat: that percussive onset, or a pattern-memory hit of that stream. Bass: kick (sub + bass
    /// flux) onsets, pattern kick hits and impacts (`SubReturn`). Any: every percussive onset and pattern hit.
    /// Impact: `SubReturn`. Drop: `DropStart`. Sweep: `SweepStart`.
    pub fn matches(self, kind: EventKind) -> bool {
        match self {
            SoundClass::Kick => {
                matches!(kind, EventKind::Kick | EventKind::PatternHit { stream: 0 })
            }
            SoundClass::Snare => {
                matches!(kind, EventKind::Snare | EventKind::PatternHit { stream: 1 })
            }
            SoundClass::Hat => matches!(kind, EventKind::Hat | EventKind::PatternHit { stream: 2 }),
            SoundClass::Bass => matches!(
                kind,
                EventKind::Kick | EventKind::PatternHit { stream: 0 } | EventKind::SubReturn
            ),
            SoundClass::Impact => kind == EventKind::SubReturn,
            SoundClass::Drop => kind == EventKind::DropStart,
            SoundClass::Sweep => matches!(kind, EventKind::SweepStart { .. }),
            SoundClass::Any => kind.is_percussive() || matches!(kind, EventKind::PatternHit { .. }),
        }
    }
}

/// Linear interpolation between two colours.
pub fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// The colour of a gradient at `t` (clamped to the end stops), interpolated in linear RGB. `stops` must be
/// in ascending order; empty gives black.
pub fn gradient_at(stops: &[(f32, Rgb)], t: f32) -> Rgb {
    let Some(first) = stops.first() else {
        return [0.0; 3];
    };
    let t = if t.is_finite() { t } else { 0.0 };
    if t <= first.0 {
        return first.1;
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            let f = if b > a { (t - a) / (b - a) } else { 1.0 };
            return mix_rgb(ca, cb, f.clamp(0.0, 1.0));
        }
    }
    stops[stops.len() - 1].1
}

/// Rotate the hue of a linear colour by `degrees`, keeping its brightness (HSV value) and saturation.
/// The rotation is done on the sRGB-encoded colour (so the rainbow steps look even); HDR colours (> 1)
/// keep their level.
pub fn rotate_hue(c: Rgb, degrees: f32) -> Rgb {
    let peak = c[0].max(c[1]).max(c[2]);
    if !peak.is_finite() || peak <= 0.0 || !degrees.is_finite() {
        return c;
    }
    let scale = peak.max(1.0);
    let enc = |x: f32| {
        let x = (x / scale).clamp(0.0, 1.0);
        if x <= 0.003_130_8 {
            x * 12.92
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        }
    };
    let dec = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        let l = if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        };
        l * scale
    };
    let (r, g, b) = (enc(c[0]), enc(c[1]), enc(c[2]));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if d <= 1e-6 {
        return c; // grey: no hue to rotate
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    let h = (h + degrees).rem_euclid(360.0) / 60.0;
    let x = d * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (d, x, 0.0),
        1 => (x, d, 0.0),
        2 => (0.0, d, x),
        3 => (0.0, x, d),
        4 => (x, 0.0, d),
        _ => (d, 0.0, x),
    };
    [dec(r1 + min), dec(g1 + min), dec(b1 + min)]
}

impl ColorConfig {
    /// The active preset, if `preset` names one.
    pub fn active(&self) -> Option<&ColorPreset> {
        if self.preset.is_empty() {
            None
        } else {
            self.presets.get(&self.preset)
        }
    }

    /// Check `[color]`; each problem is pushed to `errs` with its exact settings path.
    pub fn validate_into(&self, errs: &mut Vec<String>) {
        if !self.preset.is_empty() && !self.presets.contains_key(&self.preset) {
            errs.push(format!(
                "color.preset: no preset named {:?} (define [color.presets.{}] or use \"\")",
                self.preset, self.preset
            ));
        }
        for (name, p) in &self.presets {
            let at = format!("color.presets.{name}");
            if !valid_preset_name(name) {
                errs.push(format!(
                    "{at}: preset names are 1–{MAX_PRESET_NAME} characters of letters, digits, _ and -"
                ));
            }
            p.validate_into(&at, errs);
        }
    }
}

fn check_color(c: &Color, path: &str, errs: &mut Vec<String>) {
    if let Err(e) = c.to_linear() {
        errs.push(format!("{path}: {e}"));
    }
}

fn check_range(x: f32, lo: f32, hi: f32, path: &str, errs: &mut Vec<String>) {
    if !(lo..=hi).contains(&x) {
        errs.push(format!("{path} must be in {lo}..{hi}, is {x}"));
    }
}

impl ColorPreset {
    /// Check one preset; `at` is its path (`color.presets.<name>`).
    pub fn validate_into(&self, at: &str, errs: &mut Vec<String>) {
        for slot in ElementSlot::ALL {
            if let Some(c) = self.elements.get(slot) {
                check_color(c, &format!("{at}.elements.{}", slot.name()), errs);
            }
        }
        let sc = &self.scope;
        for (i, st) in sc.stops.iter().enumerate() {
            check_color(&st.color, &format!("{at}.scope.stops[{i}].color"), errs);
            check_range(st.at, 0.0, 1.0, &format!("{at}.scope.stops[{i}].at"), errs);
            if i > 0 && st.at < sc.stops[i - 1].at {
                errs.push(format!(
                    "{at}.scope.stops[{i}].at: stops must be in ascending order ({} after {})",
                    st.at,
                    sc.stops[i - 1].at
                ));
            }
        }
        if sc.mode != GradientMode::Solid && !(2..=MAX_GRADIENT_STOPS).contains(&sc.stops.len()) {
            errs.push(format!(
                "{at}.scope.stops: a gradient needs 2..={MAX_GRADIENT_STOPS} stops, has {}",
                sc.stops.len()
            ));
        }
        let cy = &self.cycle;
        check_range(
            cy.step_degrees,
            1.0,
            360.0,
            &format!("{at}.cycle.step_degrees"),
            errs,
        );
        if !(cy.period_s >= 0.5 && cy.period_s.is_finite()) {
            errs.push(format!(
                "{at}.cycle.period_s must be ≥ 0.5, is {}",
                cy.period_s
            ));
        }
        check_range(
            cy.glide_ms,
            0.0,
            MAX_HOLD_MS,
            &format!("{at}.cycle.glide_ms"),
            errs,
        );
        for (i, c) in cy.colors.iter().enumerate() {
            check_color(c, &format!("{at}.cycle.colors[{i}]"), errs);
        }
        let n = cy.colors.len();
        if n > MAX_CYCLE_COLORS
            || (cy.style == CycleStyle::Stops && cy.trigger != CycleTrigger::None && n < 2)
        {
            errs.push(format!(
                "{at}.cycle.colors: the stops style needs 2..={MAX_CYCLE_COLORS} colours, has {n}"
            ));
        }
        if self.sounds.len() > MAX_SOUND_RULES {
            errs.push(format!(
                "{at}.sounds: at most {MAX_SOUND_RULES} rules, has {}",
                self.sounds.len()
            ));
        }
        for (i, r) in self.sounds.iter().enumerate() {
            let rp = format!("{at}.sounds[{i}]");
            check_color(&r.color, &format!("{rp}.color"), errs);
            check_range(
                r.min_strength,
                0.0,
                1.0,
                &format!("{rp}.min_strength"),
                errs,
            );
            check_range(r.mix, 0.0, 1.0, &format!("{rp}.mix"), errs);
            check_range(r.hold_ms, 0.0, MAX_HOLD_MS, &format!("{rp}.hold_ms"), errs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    /// The example in this module's docs, as a full settings file.
    const DOC_EXAMPLE: &str = r##"
[color]
preset = "ice"

[color.presets.ice]
base = "prodigy"
elements.lasers = "#ff40c0"
scope.mode = "radial"
scope.stops = [{ at = 0.0, color = "#3060ff" }, { at = 1.0, color = "#9030ff" }]
cycle.trigger = "drop"
cycle.style = "rainbow"
cycle.step_degrees = 60
[[color.presets.ice.sounds]]
sound = "kick"
min_strength = 0.7
color = "#88ccff"
target = "both"
hold_ms = 150
"##;

    fn with_doc_example() -> Config {
        let base: toml::Value = toml::from_str(crate::config::DEFAULT_TOML).unwrap();
        let extra: toml::Value = toml::from_str(DOC_EXAMPLE).unwrap();
        let mut base = base;
        base.as_table_mut()
            .unwrap()
            .insert("color".into(), extra.get("color").unwrap().clone());
        base.try_into().expect("doc example parses")
    }

    fn errors(c: &Config) -> String {
        c.validate().err().unwrap_or_default()
    }

    #[test]
    fn doc_example_is_a_valid_preset() {
        let c = with_doc_example();
        c.validate().expect("doc example validates");
        let p = c.color.active().expect("ice is active");
        assert_eq!(p.base, Palette::Prodigy);
        assert_eq!(p.scope.mode, GradientMode::Radial);
        assert_eq!(p.scope.stops.len(), 2);
        assert_eq!(p.cycle.trigger, CycleTrigger::Drop);
        assert_eq!(p.sounds[0].target, RuleTarget::Both);
        assert!(p.elements.get(ElementSlot::Lasers).is_some());
        // round trip
        let s = toml::to_string(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
    }

    /// Mutate the doc example's preset and expect an error naming `path`.
    fn expect_err(path: &str, f: impl FnOnce(&mut ColorConfig)) {
        let mut c = with_doc_example();
        f(&mut c.color);
        let e = errors(&c);
        assert!(e.contains(path), "expected an error at {path}, got: {e:?}");
    }

    fn ice(c: &mut ColorConfig) -> &mut ColorPreset {
        c.presets.get_mut("ice").unwrap()
    }

    #[test]
    fn each_failure_names_its_path() {
        expect_err("color.preset", |c| c.preset = "nope".into());
        expect_err("color.presets.bad name", |c| {
            c.presets.insert("bad name".into(), ColorPreset::default());
        });
        expect_err(&format!("color.presets.{}", "x".repeat(33)), |c| {
            c.presets.insert("x".repeat(33), ColorPreset::default());
        });
        expect_err("color.presets.ice.elements.lasers", |c| {
            ice(c).elements.lasers = Some(Color::Hex("#ff40c".into()))
        });
        expect_err("color.presets.ice.elements.background", |c| {
            ice(c).elements.background = Some(Color::Linear([0.1, -1.0, 0.0]))
        });
        expect_err("color.presets.ice.elements.flares", |c| {
            ice(c).elements.flares = Some(Color::Hex("#ééé".into()))
        });
        expect_err("color.presets.ice.scope.stops[1].at", |c| {
            ice(c).scope.stops[1].at = 1.5
        });
        expect_err("color.presets.ice.scope.stops[1].at", |c| {
            ice(c).scope.stops[0].at = 0.8;
            ice(c).scope.stops[1].at = 0.2;
        });
        expect_err("color.presets.ice.scope.stops[0].color", |c| {
            ice(c).scope.stops[0].color = Color::Hex("blue".into())
        });
        expect_err("color.presets.ice.scope.stops", |c| {
            ice(c).scope.stops.truncate(1)
        });
        expect_err("color.presets.ice.scope.stops", |c| {
            let s = ice(c).scope.stops[0].clone();
            ice(c).scope.stops = vec![s; 9];
        });
        expect_err("color.presets.ice.cycle.step_degrees", |c| {
            ice(c).cycle.step_degrees = 0.0
        });
        expect_err("color.presets.ice.cycle.step_degrees", |c| {
            ice(c).cycle.step_degrees = f32::NAN
        });
        expect_err("color.presets.ice.cycle.period_s", |c| {
            ice(c).cycle.period_s = 0.4
        });
        expect_err("color.presets.ice.cycle.glide_ms", |c| {
            ice(c).cycle.glide_ms = 2500.0
        });
        expect_err("color.presets.ice.cycle.colors", |c| {
            ice(c).cycle.style = CycleStyle::Stops;
            ice(c).cycle.colors = vec![Color::Hex("#fff".into())];
        });
        expect_err("color.presets.ice.cycle.colors", |c| {
            ice(c).cycle.colors = vec![Color::Hex("#fff".into()); 17];
        });
        expect_err("color.presets.ice.cycle.colors[1]", |c| {
            ice(c).cycle.colors = vec![Color::Hex("#fff".into()), Color::Hex("#ggg".into())];
        });
        expect_err("color.presets.ice.sounds", |c| {
            let r = ice(c).sounds[0].clone();
            ice(c).sounds = vec![r; 17];
        });
        expect_err("color.presets.ice.sounds[0].min_strength", |c| {
            ice(c).sounds[0].min_strength = 1.2
        });
        expect_err("color.presets.ice.sounds[0].mix", |c| {
            ice(c).sounds[0].mix = -0.1
        });
        expect_err("color.presets.ice.sounds[0].hold_ms", |c| {
            ice(c).sounds[0].hold_ms = 2001.0
        });
        expect_err("color.presets.ice.sounds[0].color", |c| {
            ice(c).sounds[0].color = Color::Linear([f32::INFINITY, 0.0, 0.0])
        });
    }

    #[test]
    fn lenient_where_it_does_not_matter() {
        // A solid scope ignores its stops; stops style without a trigger may have no colours yet.
        let mut c = with_doc_example();
        let p = ice(&mut c.color);
        p.scope.mode = GradientMode::Solid;
        p.scope.stops.clear();
        p.cycle.trigger = CycleTrigger::None;
        p.cycle.style = CycleStyle::Stops;
        c.validate().expect("valid");
        // equal positions make a hard edge
        let mut c = with_doc_example();
        ice(&mut c.color).scope.stops[1].at = 0.0;
        c.validate().expect("valid");
        assert!(valid_preset_name("Ice_Blue-2"));
        assert!(!valid_preset_name(""));
        assert!(!valid_preset_name("a.b"));
    }

    #[test]
    fn hex_round_trips() {
        for v in 0..=255u32 {
            for h in [
                format!("#{v:02x}{v:02x}{v:02x}"),
                format!("#{v:02x}{:02x}{:02x}", 255 - v, (v * 7) % 256),
            ] {
                let lin = Color::Hex(h.clone()).to_linear().unwrap();
                assert_eq!(Color::hex_from_linear(lin), h);
            }
        }
        assert_eq!(
            Color::Hex("#fA0".into()).to_linear().unwrap(),
            Color::Hex("#ffaa00".into()).to_linear().unwrap()
        );
        assert_eq!(Color::hex_from_linear([2.0, -1.0, f32::NAN]), "#ff0000");
    }

    #[test]
    fn gradient_and_hue_helpers() {
        let stops = [
            (0.0, [0.0, 0.0, 1.0]),
            (0.5, [1.0, 0.0, 0.0]),
            (1.0, [0.0, 1.0, 0.0]),
        ];
        assert_eq!(gradient_at(&stops, -1.0), [0.0, 0.0, 1.0]);
        assert_eq!(gradient_at(&stops, 0.25), [0.5, 0.0, 0.5]);
        assert_eq!(gradient_at(&stops, 2.0), [0.0, 1.0, 0.0]);
        assert_eq!(gradient_at(&[], 0.5), [0.0; 3]);
        let red = [1.0, 0.0, 0.0];
        let g = rotate_hue(red, 120.0);
        assert!(
            (g[1] - 1.0).abs() < 1e-5 && g[0] < 1e-5 && g[2] < 1e-5,
            "{g:?}"
        );
        let back = rotate_hue(rotate_hue(red, 200.0), 160.0);
        assert!(
            back.iter().zip(red).all(|(a, b)| (a - b).abs() < 1e-4),
            "{back:?}"
        );
        // brightness kept, HDR too; grey unchanged
        let hdr = rotate_hue([2.0, 0.5, 0.1], 90.0);
        assert!((hdr.iter().cloned().fold(0.0, f32::max) - 2.0).abs() < 1e-3);
        assert_eq!(rotate_hue([0.3; 3], 45.0), [0.3; 3]);
    }

    #[test]
    fn sound_classes_match_their_events() {
        assert!(SoundClass::Kick.matches(EventKind::Kick));
        assert!(SoundClass::Kick.matches(EventKind::PatternHit { stream: 0 }));
        assert!(!SoundClass::Kick.matches(EventKind::Snare));
        assert!(SoundClass::Bass.matches(EventKind::SubReturn));
        assert!(SoundClass::Any.matches(EventKind::Hat));
        assert!(!SoundClass::Any.matches(EventKind::DropStart));
        assert!(SoundClass::Sweep.matches(EventKind::SweepStart { rising: true }));
        assert!(SoundClass::Drop.matches(EventKind::DropStart));
    }
}
