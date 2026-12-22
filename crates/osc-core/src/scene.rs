//! `SceneParams`: what the Director tells the renderer to do this frame (PLAN §3.1–3.3). FROZEN.
//!
//! Plain data, produced by the pure `osc_director::direct` once per rendered frame.
//! The renderer must not look at `MusicState` directly; everything it needs is here
//! (plus the raw [`crate::Waveform`] for the scope and XY traces).
//!
//! Conventions: "intensity"/"amount" fields are unitless 0..1 where 0 means the element is off,
//! unless documented otherwise. Colours are **linear** RGB, components ≥ 0 (HDR: may exceed 1).
//! Times are stream time in seconds (see `music` module docs).

use serde::{Deserialize, Serialize};

/// Linear RGB colour. Components ≥ 0; values above 1 are HDR emission.
pub type Rgb = [f32; 3];

/// Built-in palettes (PLAN §3.3). Their colours live in `config.palettes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    /// P31 phosphor green.
    #[default]
    PhosphorGreen,
    /// Amber monochrome monitor.
    Amber,
    /// Acid green, red and UV.
    Prodigy,
    /// White phosphor.
    MonoWhite,
}

impl Palette {
    /// All palettes in hotkey-cycle order.
    pub const ALL: [Palette; 4] = [
        Palette::PhosphorGreen,
        Palette::Amber,
        Palette::Prodigy,
        Palette::MonoWhite,
    ];

    /// The palette after this one, wrapping (the "palette next" hotkey).
    pub fn next(self) -> Palette {
        let i = Palette::ALL.iter().position(|&p| p == self).unwrap_or(0);
        Palette::ALL[(i + 1) % Palette::ALL.len()]
    }
}

/// Resolved colours of a palette (also the schema of `config.palettes.<name>`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaletteColors {
    /// Main beam colour (scope, Lissajous, zigzags). Linear RGB.
    pub beam: Rgb,
    /// Fast phosphor component colour (the blue flash of P7-style two-component decay). Linear RGB.
    pub flash_tint: Rgb,
    /// Accent colour (lasers, harsh-mode shift target). Linear RGB.
    pub accent: Rgb,
    /// Strobe colour. Linear RGB.
    pub strobe: Rgb,
    /// Background glass colour (faint, unlit phosphor). Linear RGB.
    pub background: Rgb,
}

/// How much each mood contributes this frame (PLAN §3.3). Each 0..1; they sum to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct MoodWeights {
    /// Long trails, scope and Lissajous dominant (high `flow`).
    pub flow_scope: f32,
    /// Zigzag bursts, short crisp trails (high `jitter`).
    pub jitter_zigzag: f32,
    /// Split noisy beams, acid colours (high `harshness`).
    pub harsh_acid: f32,
    /// Calm, dim, subtle shimmer (breakdowns and build-ups: dynamics budgeting).
    pub calm: f32,
    /// Full intensity, strobes allowed.
    pub drop: f32,
}

/// The beat clock as the renderer should use it (already confidence-gated by the Director).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct BeatClock {
    /// Position within the beat, 0..1 (0 = on the beat).
    pub beat_phase: f32,
    /// Position within the bar, 0..1 (0 = downbeat).
    pub bar_phase: f32,
    /// Seconds per beat (tactus). > 0; arbitrary but finite when the tempo is unknown.
    pub beat_period: f32,
    /// Predicted stream time of the next beat. Seconds.
    pub next_beat_at: f64,
    /// How much beat-locked behaviour to use, 0..1. 0 = purely reactive (low `tempo_conf`).
    pub lock: f32,
}

/// Phosphor persistence of the HDR accumulation buffer (PLAN §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Phosphor {
    /// Fast component decay time constant τ. Seconds, > 0 (≈0.01–0.1).
    pub tau_fast: f32,
    /// Slow component decay time constant τ. Seconds, > 0 (≈0.1–2; long when `flow` is high).
    pub tau_slow: f32,
    /// Share of emitted light that goes to the slow component. 0..1 (0 = single fast decay).
    pub slow_mix: f32,
}

/// Global beam model parameters (PLAN §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Beam {
    /// Gaussian beam width (1σ) at 1080p. Pixels, > 0; the renderer scales with resolution.
    pub width_px: f32,
    /// Brightness constant `k` in `intensity = k / max(seg_len, ε)`. Unitless, ≥ 0.
    pub k: f32,
    /// The `ε` above, as a fraction of the screen height. > 0.
    pub min_seg_len: f32,
    /// Amount of jitter added to beam positions (instant-scale transients). 0..1.
    pub jitter: f32,
}

/// Scope trace: time-domain waveform triggered on the sub's zero crossings.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Scope {
    /// Brightness. 0..1.
    pub intensity: f32,
    /// Vertical gain applied to the raw waveform. Fraction of half the screen height per unit amplitude, ≥ 0.
    pub gain: f32,
    /// Extra beam thickness from `bands.sub`. Multiplier of `Beam::width_px`, ≥ 1.
    pub thickness: f32,
    /// Trigger frequency: the scope's time window is a whole number of periods of this. Hz; 0 = free-running.
    pub trigger_hz: f32,
    /// Number of trigger periods shown across the screen. ≥ 1.
    pub periods: f32,
}

/// Lissajous / XY trace from the left and right channels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Lissajous {
    /// Brightness. 0..1.
    pub intensity: f32,
    /// Size. Fraction of half the screen height per unit amplitude, ≥ 0.
    pub scale: f32,
    /// Rotation of the figure. Radians (π/4 gives the classic mid/side "goniometer" view).
    pub rotation: f32,
}

/// Zigzag bursts that spawn on snare/hat hits and ride the beam (see [`Spawn`]).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Zigzag {
    /// Brightness of all live zigzags. 0..1.
    pub intensity: f32,
    /// Peak amplitude. Fraction of the screen height, ≥ 0.
    pub amplitude: f32,
    /// Teeth per burst. Count, ≥ 1.
    pub density: f32,
    /// 0 = rounded (sine-like), 1 = razor sawtooth/square edges (from `harshness`).
    pub sharpness: f32,
    /// Lifetime of a burst. Seconds, > 0.
    pub decay: f32,
}

/// Thin bright lasers fanning from the edges.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Lasers {
    /// Brightness. 0..1 (HDR scaling happens in the renderer).
    pub intensity: f32,
    /// Fan opening angle. Radians, ≥ 0.
    pub fan: f32,
    /// Beams per fan. Count, ≥ 0.
    pub count: f32,
    /// Fake volumetric haze around beams. 0..1.
    pub haze: f32,
    /// Lifetime of a spawned laser flick. Seconds, > 0.
    pub decay: f32,
}

/// Full-screen strobe / flash. Already limited by the Director's `FlashLimiter` (CLAUDE.md rule 6).
/// The renderer draws exactly this and never adds flashes of its own.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Strobe {
    /// Flash level this frame, after the `FlashLimiter`. 0..1 (0 when strobe is off).
    pub level: f32,
    /// Flash colour. Linear RGB.
    pub color: Rgb,
    /// In edge mode: flash only the frame strips, never the whole screen.
    pub edge_only: bool,
}

/// Whole-scene "breathing" from sub/bass and kicks.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct BassBody {
    /// Uniform scene scale offset. Fraction, ≈0..0.1 (0 = no pulse).
    pub scale_pulse: f32,
    /// Camera micro-shake amplitude. Fraction of the screen height, ≈0..0.02.
    pub shake: f32,
    /// Extra CRT barrel bulge, added to `Post::curvature`. ≈0..0.2.
    pub bulge: f32,
    /// Extra chromatic aberration, added to `Post::chroma_aberration`. Pixels at 1080p, ≥ 0.
    pub chroma_kick: f32,
}

/// Harsh mode: beam splitting and acid colour shift.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Harsh {
    /// Overall amount. 0..1.
    pub amount: f32,
    /// Number of noisy parallel traces the beam splits into. Count, ≥ 1 (1 = no split).
    pub split: f32,
    /// Spread of the split traces. Fraction of the screen height, ≥ 0.
    pub spread: f32,
    /// Colour shift from the beam colour towards the palette accent. 0..1.
    pub hue_shift: f32,
}

/// Repetition echo: ghost copies of previous bars' traces.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Echo {
    /// Brightness of the ghosts. 0..1.
    pub intensity: f32,
    /// Number of ghost bars to overlay. Count, 0..4.
    pub ghosts: f32,
    /// Shatter progress after a novelty spike. 0..1 (0 = intact, 1 = fully dispersed).
    pub shatter: f32,
}

/// Bloom, CRT and post-processing strengths (PLAN §3.1). Each 0..1 unless noted.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Post {
    /// Overall exposure multiplier before tone mapping. ≥ 0 (1 = neutral). Carries dynamics budgeting.
    pub exposure: f32,
    /// Bloom mix. ≥ 0.
    pub bloom: f32,
    /// Bloom radius: 0 = tight, 1 = widest mip level.
    pub bloom_radius: f32,
    /// Barrel curvature. ≈0..0.3.
    pub curvature: f32,
    /// Scanline darkness.
    pub scanlines: f32,
    /// Shadow mask / aperture grille strength.
    pub mask: f32,
    /// Glass halation (wide scattered glow).
    pub halation: f32,
    /// Vignette strength.
    pub vignette: f32,
    /// Temporal film/CRT grain.
    pub grain: f32,
    /// Chromatic aberration. Pixels at 1080p, ≥ 0.
    pub chroma_aberration: f32,
    /// Screen-space haze/fog lit by bright beams (laser volumetrics).
    pub haze: f32,
}

/// Sweeping beams. Phase 9: driven by sweeping *sounds* (`SweepStart` / `SweepEnd`): they flash on when one
/// starts, whip across fast in the sound's direction while it lasts, and snap off when it ends. The
/// renderer must not fade or smooth `intensity` beyond a few ms.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Sweeps {
    /// Brightness. 0..1 (0 = off). Switches on/off sharply (a flash), not a fade.
    pub intensity: f32,
    /// Number of beams. ≥ 0 (fractional fades the last one).
    pub count: f32,
    /// Sweep rate in cycles per bar (locked to `beat.bar_phase`). Signed: > 0 swings one way (rising
    /// sound: up / outward), < 0 the other (falling sound: down / inward).
    pub speed: f32,
    /// Angular range each beam sweeps through. Radians, ≥ 0.
    pub spread: f32,
}

/// Phase 8: look of [`SpawnKind::Spotlight`] pools.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Spotlights {
    /// Brightness multiplier. 0..1.
    pub intensity: f32,
    /// Pool radius as a fraction of screen height. ≈0.03..0.2.
    pub size: f32,
    /// Fade time constant. Seconds, > 0.
    pub decay: f32,
}

/// What a one-shot [`Spawn`] creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpawnKind {
    /// A zigzag burst on the beam.
    Zigzag,
    /// A laser flick / fan.
    Laser,
    /// A light streak / flare on a high-intensity hit.
    Flare,
    /// Shatter the repetition ghosts (novelty spike).
    ShatterGhosts,
    /// Phase 8: a small spotlight flash: a soft round pool of light for small drums (ghost snares, rims,
    /// pattern hits). Small-area, so it is not a strobe and doesn't go through the FlashLimiter.
    /// Position and colour come from `seed` (a motif keeps its seed, so it keeps its spot).
    Spotlight,
    /// Phase 8: a single laser beam that forks into a fan as it lives (more forks for stronger hits).
    SplitLaser,
    /// Phase 9: a wide, stationary stage spot beam (follow-spot / par can through haze): a soft cone of
    /// light from the top or a side edge, brightest near its source with a glint at the origin. It flashes
    /// on with the hit, holds ≈0.15–0.4 s (longer for stronger hits), then fades fast, panning only
    /// slightly. Small-area relative to a strobe (no FlashLimiter). Origin, angle, width and colour come
    /// from `seed`, so the same seed (groove slot, motif) always gets the same beam.
    SpotBeam,
}

/// A one-shot visual created this frame. The renderer owns its lifetime and animation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spawn {
    /// What to create.
    pub kind: SpawnKind,
    /// Size/brightness. 0..1.
    pub strength: f32,
    /// Stream time at which it should appear. Seconds; may be slightly in the future (predicted beat).
    pub at: f64,
    /// Deterministic per-spawn random seed (position, angle, shape variation).
    pub seed: u32,
    /// Phase 13: colour override from a matching sound-colour rule (linear RGB). `None` = the element's
    /// colour from [`SceneColors::elements`].
    #[serde(default)]
    pub color: Option<Rgb>,
}

/// Phase 13: the resolved colours to draw this frame (custom preset or built-in palette, after colour
/// cycling and sound tints). Linear RGB throughout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SceneColors {
    /// Colour of each element, indexed by [`crate::color::ElementSlot`] as usize.
    pub elements: [Rgb; crate::color::ElementSlot::COUNT],
    /// How the scope gradient maps onto the trace. `Solid` = `elements[Scope]` (plus the tint below).
    pub scope_mode: crate::color::GradientMode,
    /// Gradient stops `(position 0..1, colour)`, ascending; only the first `scope_stop_count` are used.
    pub scope_stops: [(f32, Rgb); crate::color::MAX_GRADIENT_STOPS],
    /// Number of valid `scope_stops` (0 for `Solid`, else 2..=8).
    pub scope_stop_count: u8,
    /// Sound-rule tint over the whole scope trace (gradient included).
    pub scope_tint: Rgb,
    /// How much of `scope_tint` to mix in. 0..1 (0 = none).
    pub scope_tint_mix: f32,
    /// Additive (Phase 13): elements that keep the built-in per-spawn colour variety, one bit per
    /// [`crate::color::ElementSlot`] ([`crate::color::ElementSlot::bit`]). Spotlights and spot beams then
    /// pick their slot colour, the flash tint or the scope colour by seed; sweep beams alternate with a
    /// touch of the flash tint. A cleared bit draws the element in exactly its slot colour (a preset
    /// that sets the element's colour clears it).
    #[serde(default)]
    pub varied: u16,
}

impl SceneColors {
    /// Plain built-in palette colours with no gradient, cycle or tint: exactly what the renderer drew
    /// from [`PaletteColors`] before Phase 13. Beam: scope, Lissajous, zigzags. Accent: lasers, split
    /// lasers, sweeps, spotlights and spot beams (the last three keep their per-spawn variety, see
    /// [`SceneColors::varied`]). Flash tint: flares. Ghosts: 30 % of the way from the beam to the flash tint.
    pub fn from_palette(p: &PaletteColors) -> SceneColors {
        use crate::color::ElementSlot as E;
        let mut elements = [p.beam; E::COUNT];
        for s in [
            E::Lasers,
            E::SplitLaser,
            E::Spotlight,
            E::SpotBeam,
            E::Blinders,
            E::Sweeps,
            E::Accent,
        ] {
            elements[s as usize] = p.accent;
        }
        elements[E::Flares as usize] = p.flash_tint;
        elements[E::Ghosts as usize] = crate::color::mix_rgb(p.beam, p.flash_tint, 0.3);
        elements[E::FlashTint as usize] = p.flash_tint;
        elements[E::Strobe as usize] = p.strobe;
        elements[E::Background as usize] = p.background;
        SceneColors {
            elements,
            varied: E::Spotlight.bit() | E::SpotBeam.bit() | E::Sweeps.bit(),
            ..SceneColors::default()
        }
    }

    /// The colour of one element.
    pub fn get(&self, slot: crate::color::ElementSlot) -> Rgb {
        self.elements[slot as usize]
    }

    /// True when `slot` keeps the built-in per-spawn colour variety (see [`SceneColors::varied`]).
    pub fn is_varied(&self, slot: crate::color::ElementSlot) -> bool {
        self.varied & slot.bit() != 0
    }

    /// True when the scope trace is one colour everywhere (no gradient, no tint).
    pub fn scope_is_solid(&self) -> bool {
        (self.scope_mode == crate::color::GradientMode::Solid || self.scope_stop_count < 2)
            && self.scope_tint_mix <= 0.0
    }

    /// The scope trace colour at gradient position `t` (0..1 along the gradient's mode), tint included.
    pub fn scope_at(&self, t: f32) -> Rgb {
        use crate::color::{GradientMode, MAX_GRADIENT_STOPS, gradient_at, mix_rgb};
        let n = usize::from(self.scope_stop_count).min(MAX_GRADIENT_STOPS);
        let c = if self.scope_mode == GradientMode::Solid || n < 2 {
            self.elements[crate::color::ElementSlot::Scope as usize]
        } else {
            gradient_at(&self.scope_stops[..n], t)
        };
        let m = if self.scope_tint_mix.is_finite() {
            self.scope_tint_mix.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if m > 0.0 {
            mix_rgb(c, self.scope_tint, m)
        } else {
            c
        }
    }
}

impl Default for SceneColors {
    fn default() -> Self {
        SceneColors {
            elements: [[0.0; 3]; crate::color::ElementSlot::COUNT],
            scope_mode: crate::color::GradientMode::Solid,
            scope_stops: [(0.0, [0.0; 3]); crate::color::MAX_GRADIENT_STOPS],
            scope_stop_count: 0,
            scope_tint: [0.0; 3],
            scope_tint_mix: 0.0,
            varied: 0,
        }
    }
}

/// Everything the renderer needs for one frame.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SceneParams {
    /// Stream time this frame shows (after latency compensation). Seconds.
    pub time: f64,
    /// Time since the previous frame. Seconds, ≥ 0.
    pub dt: f32,
    /// Overall brightness after dynamics budgeting and the edge-mode intensity cap. 0..1.
    pub master: f32,
    /// Mood mix, for debug display and for element styling.
    pub moods: MoodWeights,
    /// Active palette (for UI) and its crossfaded colours (what to draw with).
    pub palette: Palette,
    /// Crossfaded palette colours, with harsh-mode shifts already applied.
    pub colors: PaletteColors,
    /// Phase 13: the per-element colours to draw with. The Director always fills this (from the built-in
    /// palette when no custom preset is active), and the renderer draws from it, not from `colors`.
    #[serde(default)]
    pub scene_colors: SceneColors,
    /// Phase 14: the light rig (fixtures, haze, camera, style). Filled by the desk (`osc-show`).
    #[serde(default)]
    pub rig: crate::rig::RigState,
    /// Phase 15: the Oscilliscape (inactive in every other style). Filled by `osc-scape`.
    #[serde(default)]
    pub scape: crate::scape::ScapeState,
    /// Confidence-gated beat clock.
    pub beat: BeatClock,
    /// Phosphor persistence.
    pub phosphor: Phosphor,
    /// Beam model.
    pub beam: Beam,
    /// Scope trace element.
    pub scope: Scope,
    /// Lissajous / XY element.
    pub lissajous: Lissajous,
    /// Zigzag element.
    pub zigzag: Zigzag,
    /// Laser element.
    pub lasers: Lasers,
    /// Strobe element (FlashLimiter already applied).
    pub strobe: Strobe,
    /// Bass body element.
    pub bass_body: BassBody,
    /// Harsh mode.
    pub harsh: Harsh,
    /// Repetition echo element.
    pub echo: Echo,
    /// Bloom / CRT / post.
    pub post: Post,
    /// Phase 8: waving beams.
    pub sweeps: Sweeps,
    /// Phase 8: spotlight pool look.
    pub spotlights: Spotlights,
    /// One-shot visuals created this frame (zigzag bursts, laser flicks, flares, ghost shatter).
    pub spawns: Vec<Spawn>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_cycles_through_all() {
        let mut p = Palette::default();
        for _ in 0..Palette::ALL.len() {
            p = p.next();
        }
        assert_eq!(p, Palette::default());
    }
}
