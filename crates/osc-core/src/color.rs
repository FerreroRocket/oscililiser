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
    pub const COUNT: usize = 14;
    /// Every slot, in index order.
    pub const ALL: [ElementSlot; ElementSlot::COUNT] = [
        ElementSlot::Scope,
        ElementSlot::Lissajous,
        ElementSlot::Zigzag,
        ElementSlot::Lasers,
        ElementSlot::SplitLaser,
        ElementSlot::Spotlight,
        ElementSlot::SpotBeam,
        ElementSlot::Sweeps,
        ElementSlot::Flares,
        ElementSlot::Ghosts,
        ElementSlot::Accent,
        ElementSlot::FlashTint,
        ElementSlot::Strobe,
        ElementSlot::Background,
    ];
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
