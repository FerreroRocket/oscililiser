//! Phase 13: the Colours tab's UI-independent logic: which preset is selected, built-in protection,
//! hex ↔ colour, gradient-stop editing, sound-rule lists, one-click examples and names.
//! Everything here is unit-tested (`tests` below and `crate::tests`).

use crate::backend::{Settings, SettingsExt};
use egui::Color32;
use egui::ecolor::HsvaGamma;
use osc_core::color::{
    Color, ColorCycle, ColorPreset, CycleStyle, CycleTarget, CycleTrigger, ElementColors,
    ElementSlot, GradientMode, GradientStop, MAX_CYCLE_COLORS, MAX_GRADIENT_STOPS, MAX_SOUND_RULES,
    RuleTarget, SoundClass, SoundColorRule,
};
use osc_core::scene::{Palette, PaletteColors, Rgb, SceneColors};

pub use osc_settings::{ACTIVE_PRESET, PRESETS};

/// The fewest stops a gradient may have.
pub const MIN_GRADIENT_STOPS: usize = 2;
/// The fewest colours in a "step through colours" cycle.
pub const MIN_CYCLE_COLORS: usize = 2;

// ------------------------------------------------------------------------------------- selection

/// What the preset dropdown shows: a read-only built-in palette or one of the user's presets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    Builtin(Palette),
    Custom(String),
}

impl Selection {
    /// Built-ins are read-only: edits to them need "Save as new preset".
    pub fn is_builtin(&self) -> bool {
        matches!(self, Selection::Builtin(_))
    }

    /// Dropdown text.
    pub fn label(&self) -> String {
        match self {
            Selection::Builtin(p) => format!("{} (built-in)", palette_label(*p)),
            Selection::Custom(n) => n.clone(),
        }
    }
}

/// The selection the settings describe: the active custom preset if it exists, else `director.palette`.
pub fn current(s: &dyn Settings) -> Selection {
    let name = s.str_at(ACTIVE_PRESET);
    if !name.is_empty() && s.presets().contains(&name) {
        Selection::Custom(name)
    } else {
        Selection::Builtin(active_palette(s))
    }
}

/// `director.palette`.
pub fn active_palette(s: &dyn Settings) -> Palette {
    palette_from_name(&s.str_at("director.palette")).unwrap_or_default()
}

/// Every dropdown entry: the built-ins, then the user's presets.
pub fn choices(s: &dyn Settings) -> Vec<Selection> {
    Palette::ALL
        .iter()
        .map(|p| Selection::Builtin(*p))
        .chain(s.presets().into_iter().map(Selection::Custom))
        .collect()
}

/// The `(key, value)` writes that activate `sel`: a built-in sets `director.palette` and clears
/// `color.preset`; a custom preset sets `color.preset`.
pub fn activation(sel: &Selection) -> Vec<(&'static str, toml::Value)> {
    match sel {
        Selection::Builtin(p) => vec![
            (ACTIVE_PRESET, toml::Value::String(String::new())),
            (
                "director.palette",
                toml::Value::String(palette_name(*p).into()),
            ),
        ],
        Selection::Custom(n) => vec![(ACTIVE_PRESET, toml::Value::String(n.clone()))],
    }
}

/// The working copy the editor starts from for `sel`.
pub fn load(s: &dyn Settings, sel: &Selection) -> ColorPreset {
    match sel {
        Selection::Builtin(p) => builtin_preset(*p),
        Selection::Custom(n) => s.preset(n).unwrap_or_default(),
    }
}

/// A built-in palette as a preset: nothing set, everything from its base.
pub fn builtin_preset(p: Palette) -> ColorPreset {
    ColorPreset {
        base: p,
        ..ColorPreset::default()
    }
}

/// What saving the editor's working copy does for `sel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Save {
    /// Written to the store under this name.
    Preset(String),
    /// A built-in: not written; the user is offered "Save as new preset".
    ReadOnly,
}

/// Where an edit goes: custom presets save, built-ins never do.
pub fn save_target(sel: &Selection) -> Save {
    match sel {
        Selection::Builtin(_) => Save::ReadOnly,
        Selection::Custom(n) => Save::Preset(n.clone()),
    }
}

/// Write an edited working copy for `sel`. Built-ins are refused (they are read-only). The panel's own
/// checks ([`problems`]) run first, then the store's validation.
pub fn commit(s: &mut dyn Settings, sel: &Selection, draft: &ColorPreset) -> Result<(), String> {
    match save_target(sel) {
        Save::ReadOnly => Err("built-in palettes are read-only: Save as new preset".into()),
        Save::Preset(name) => {
            if let Some(p) = problems(draft).into_iter().next() {
                return Err(p);
            }
            s.set_preset(&name, draft)
        }
    }
}

/// Create `name` from `draft` and make it the active preset.
pub fn create(s: &mut dyn Settings, name: &str, draft: &ColorPreset) -> Result<(), String> {
    if s.presets().iter().any(|n| n == name) {
        return Err(format!("a preset named {name} already exists"));
    }
    if let Some(p) = problems(draft).into_iter().next() {
        return Err(p);
    }
    s.set_preset(name, draft)?;
    if let Err(e) = s.set(ACTIVE_PRESET, toml::Value::String(name.into())) {
        let _ = s.delete_preset(name);
        return Err(e);
    }
    Ok(())
}

/// The panel's own checks of a preset (the store validates again). Mirrors the contract in osc-core's
/// color.rs, so the inline error is specific even before the config's own preset validation.
pub fn problems(p: &ColorPreset) -> Vec<String> {
    let mut out = Vec::new();
    let mut colour = |what: &str, c: &Color| {
        if let Err(e) = c.to_linear() {
            out.push(format!("{what}: {e}"));
        }
    };
    for slot in ElementSlot::ALL {
        if let Some(c) = p.elements.get(slot) {
            colour(element_label(slot), c);
        }
    }
    for (i, st) in p.scope.stops.iter().enumerate() {
        colour(&format!("gradient stop {}", i + 1), &st.color);
    }
    for (i, c) in p.cycle.colors.iter().enumerate() {
        colour(&format!("cycle colour {}", i + 1), c);
    }
    for (i, r) in p.sounds.iter().enumerate() {
        colour(&format!("sound rule {}", i + 1), &r.color);
    }
    let n = p.scope.stops.len();
    if p.scope.mode != GradientMode::Solid
        && !(MIN_GRADIENT_STOPS..=MAX_GRADIENT_STOPS).contains(&n)
    {
        out.push(format!(
            "gradient: needs {MIN_GRADIENT_STOPS}–{MAX_GRADIENT_STOPS} stops (has {n})"
        ));
    }
    if p.scope.stops.windows(2).any(|w| w[1].at < w[0].at)
        || p.scope.stops.iter().any(|s| !(0.0..=1.0).contains(&s.at))
    {
        out.push("gradient: stops must be in order, within 0..1".into());
    }
    let c = &p.cycle;
    if c.trigger != CycleTrigger::None
        && c.style == CycleStyle::Stops
        && !(MIN_CYCLE_COLORS..=MAX_CYCLE_COLORS).contains(&c.colors.len())
    {
        out.push(format!(
            "colour cycle: step through {MIN_CYCLE_COLORS}–{MAX_CYCLE_COLORS} colours (has {})",
            c.colors.len()
        ));
    }
    if p.sounds.len() > MAX_SOUND_RULES {
        out.push(format!("at most {MAX_SOUND_RULES} sound rules"));
    }
    out
}

// ------------------------------------------------------------------------------------- names

/// `"phosphor_green"` etc., as in `director.palette`.
pub fn palette_name(p: Palette) -> &'static str {
    match p {
        Palette::PhosphorGreen => "phosphor_green",
        Palette::Amber => "amber",
        Palette::Prodigy => "prodigy",
        Palette::MonoWhite => "mono_white",
    }
}

pub fn palette_from_name(s: &str) -> Option<Palette> {
    Palette::ALL.into_iter().find(|p| palette_name(*p) == s)
}

pub fn palette_label(p: Palette) -> String {
    palette_name(p).replace('_', " ")
}

/// Make user text into a valid preset name: spaces → `-`, other characters dropped, ≤ 32 chars.
pub fn sanitize_name(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(32)
        .collect()
}

/// `base`, or `base-2`, `base-3`… whichever isn't taken.
pub fn unique_name(existing: &[String], base: &str) -> String {
    let base = sanitize_name(base);
    let base = if base.is_empty() {
        "preset".to_string()
    } else {
        base
    };
    if !existing.contains(&base) {
        return base;
    }
    (2..)
        .map(|i| {
            let suffix = format!("-{i}");
            let head: String = base.chars().take(32 - suffix.len()).collect();
            format!("{head}{suffix}")
        })
        .find(|n| !existing.contains(n))
        .expect("some name is free")
}

/// Why `name` can't be used for a new/renamed preset (`None` = fine). `except` is the preset being renamed.
pub fn name_problem(existing: &[String], name: &str, except: Option<&str>) -> Option<String> {
    if !osc_settings::valid_preset_name(name) {
        Some("Use 1–32 letters, digits, - or _.".into())
    } else if existing.iter().any(|n| n == name) && except != Some(name) {
        Some(format!("A preset named {name} already exists."))
    } else {
        None
    }
}

// ------------------------------------------------------------------------------------- colours

/// Parse `#rrggbb`, `#rgb` (the `#` optional, any case) as an sRGB colour.
pub fn parse_hex(text: &str) -> Option<Color32> {
    let t = text.trim();
    let h = t.strip_prefix('#').unwrap_or(t);
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d: Vec<u8> = match h.len() {
        3 => h
            .chars()
            .map(|c| c.to_digit(16).map(|d| (d * 17) as u8))
            .collect::<Option<_>>()?,
        6 => (0..3)
            .map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok())
            .collect::<Option<_>>()?,
        _ => return None,
    };
    Some(Color32::from_rgb(d[0], d[1], d[2]))
}

/// `#rrggbb`, lower case.
pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// A preset colour for display (HDR linear values are clipped).
pub fn display(c: &Color) -> Color32 {
    match c {
        Color::Hex(h) => parse_hex(h).unwrap_or(Color32::from_rgb(0xff, 0x00, 0xff)),
        Color::Linear(l) => crate::theme::linear_to_color(*l),
    }
}

/// A displayed colour as a preset colour (always `#rrggbb`).
pub fn from_display(c: Color32) -> Color {
    Color::Hex(to_hex(c))
}

/// Linear RGB of a preset colour (invalid → black).
pub fn linear(c: &Color) -> Rgb {
    c.to_linear().unwrap_or([0.0; 3])
}

/// The 16 classic Windows 98 basic colours.
pub const BASIC_COLORS: [Color32; 16] = [
    Color32::from_rgb(0x00, 0x00, 0x00),
    Color32::from_rgb(0x80, 0x00, 0x00),
    Color32::from_rgb(0x00, 0x80, 0x00),
    Color32::from_rgb(0x80, 0x80, 0x00),
    Color32::from_rgb(0x00, 0x00, 0x80),
    Color32::from_rgb(0x80, 0x00, 0x80),
    Color32::from_rgb(0x00, 0x80, 0x80),
    Color32::from_rgb(0xc0, 0xc0, 0xc0),
    Color32::from_rgb(0x80, 0x80, 0x80),
    Color32::from_rgb(0xff, 0x00, 0x00),
    Color32::from_rgb(0x00, 0xff, 0x00),
    Color32::from_rgb(0xff, 0xff, 0x00),
    Color32::from_rgb(0x00, 0x00, 0xff),
    Color32::from_rgb(0xff, 0x00, 0xff),
    Color32::from_rgb(0x00, 0xff, 0xff),
    Color32::from_rgb(0xff, 0xff, 0xff),
];

/// Rotate a colour's hue by `deg` (the rainbow cycle).
pub fn rotate_hue(c: Color32, deg: f32) -> Color32 {
    let mut h = HsvaGamma::from(c);
    h.h = (h.h + deg / 360.0).rem_euclid(1.0);
    Color32::from(h)
}

// ------------------------------------------------------------------------------------- elements

/// Friendly name of an element slot.
pub fn element_label(slot: ElementSlot) -> &'static str {
    match slot {
        ElementSlot::Scope => "Oscilloscope",
        ElementSlot::Lissajous => "Lissajous",
        ElementSlot::Zigzag => "Zigzags",
        ElementSlot::Lasers => "Lasers",
        ElementSlot::SplitLaser => "Split lasers",
        ElementSlot::Spotlight => "Spotlights",
        ElementSlot::SpotBeam => "Spot beams",
        ElementSlot::Blinders => "Blinders",
        ElementSlot::Sweeps => "Sweeping beams",
        ElementSlot::Flares => "Flares",
        ElementSlot::Ghosts => "Ghost traces",
        ElementSlot::Accent => "Accent",
        ElementSlot::FlashTint => "Flash tint",
        ElementSlot::Strobe => "Strobe colour",
        ElementSlot::Background => "Background",
    }
}

/// The settable colour of `slot` (osc-core only offers a getter).
pub fn element_mut(e: &mut ElementColors, slot: ElementSlot) -> &mut Option<Color> {
    match slot {
        ElementSlot::Scope => &mut e.scope,
        ElementSlot::Lissajous => &mut e.lissajous,
        ElementSlot::Zigzag => &mut e.zigzag,
        ElementSlot::Lasers => &mut e.lasers,
        ElementSlot::SplitLaser => &mut e.split_laser,
        ElementSlot::Spotlight => &mut e.spotlight,
        ElementSlot::SpotBeam => &mut e.spot_beam,
        ElementSlot::Blinders => &mut e.blinders,
        ElementSlot::Sweeps => &mut e.sweeps,
        ElementSlot::Flares => &mut e.flares,
        ElementSlot::Ghosts => &mut e.ghosts,
        ElementSlot::Accent => &mut e.accent,
        ElementSlot::FlashTint => &mut e.flash_tint,
        ElementSlot::Strobe => &mut e.strobe,
        ElementSlot::Background => &mut e.background,
    }
}

/// A built-in palette's colours from the settings (`palettes.<name>.*`).
pub fn palette_colors(s: &dyn Settings, p: Palette) -> PaletteColors {
    let get = |k: &str| -> Rgb {
        match s.get(&format!("palettes.{}.{k}", palette_name(p))) {
            Some(toml::Value::Array(a)) if a.len() == 3 => {
                let c = |v: &toml::Value| v.as_float().unwrap_or(0.0) as f32;
                [c(&a[0]), c(&a[1]), c(&a[2])]
            }
            _ => [0.0; 3],
        }
    };
    PaletteColors {
        beam: get("beam"),
        flash_tint: get("flash_tint"),
        accent: get("accent"),
        strobe: get("strobe"),
        background: get("background"),
    }
}

/// The colour `slot` has when it isn't set (the "from base" swatch): the preset's base palette, except
/// blinders, which follow the preset's Spotlight colour, else `show.desk.blinder_color` (as the desk does).
pub fn base_color(s: &dyn Settings, preset: &ColorPreset, slot: ElementSlot) -> Rgb {
    if slot == ElementSlot::Blinders {
        if let Some(c) = &preset.elements.spotlight {
            return linear(c);
        }
        if let Some(toml::Value::Array(a)) = s.get("show.desk.blinder_color") {
            if let [r, g, b] = a.as_slice() {
                let c = |v: &toml::Value| v.as_float().unwrap_or(0.0) as f32;
                return [c(r), c(g), c(b)];
            }
        }
    }
    SceneColors::from_palette(&palette_colors(s, preset.base)).elements[slot as usize]
}

/// The colour `slot` is drawn with: set, else from base.
pub fn element_color(s: &dyn Settings, preset: &ColorPreset, slot: ElementSlot) -> Rgb {
    preset
        .elements
        .get(slot)
        .map(linear)
        .unwrap_or_else(|| base_color(s, preset, slot))
}

// ------------------------------------------------------------------------------------- gradient

pub const GRADIENT_MODES: [(GradientMode, &str); 5] = [
    (GradientMode::Solid, "Solid"),
    (GradientMode::Horizontal, "Left->right"),
    (GradientMode::Vertical, "Bottom->top"),
    (GradientMode::Radial, "Centre->edges"),
    (GradientMode::Amplitude, "By amplitude"),
];

fn stop(at: f32, hex: &str) -> GradientStop {
    GradientStop {
        at,
        color: Color::Hex(hex.into()),
    }
}

/// Quick-pick gradients: (label, mode or `None` to keep the current non-solid mode, stops).
pub fn gradient_presets() -> Vec<(&'static str, Option<GradientMode>, Vec<GradientStop>)> {
    vec![
        (
            "Blue->Purple (centre->edges)",
            Some(GradientMode::Radial),
            vec![stop(0.0, "#3060ff"), stop(1.0, "#9030ff")],
        ),
        (
            "Rainbow",
            None,
            vec![
                stop(0.0, "#ff2020"),
                stop(0.17, "#ff9a00"),
                stop(0.33, "#fff200"),
                stop(0.5, "#20ff40"),
                stop(0.67, "#20c0ff"),
                stop(0.83, "#3a40ff"),
                stop(1.0, "#c030ff"),
            ],
        ),
        (
            "Fire",
            None,
            vec![
                stop(0.0, "#c01000"),
                stop(0.45, "#ff6a00"),
                stop(0.8, "#ffd040"),
                stop(1.0, "#fff4d0"),
            ],
        ),
    ]
}

/// Apply quick-pick `i`: its stops, its mode (or Left→right if the scope was solid).
pub fn apply_gradient_preset(scope: &mut osc_core::color::ScopeColoring, i: usize) {
    if let Some((_, mode, stops)) = gradient_presets().into_iter().nth(i) {
        scope.stops = stops;
        scope.mode = match (mode, scope.mode) {
            (Some(m), _) => m,
            (None, GradientMode::Solid) => GradientMode::Horizontal,
            (None, m) => m,
        };
    }
}

/// Switching to a gradient mode with too few stops seeds them from the scope colour (so the preset
/// stays valid): the scope colour → its hue rotated by 60°.
pub fn set_mode(p: &mut ColorPreset, mode: GradientMode, scope_color: Color32) {
    p.scope.mode = mode;
    if mode != GradientMode::Solid && p.scope.stops.len() < MIN_GRADIENT_STOPS {
        p.scope.stops = vec![
            GradientStop {
                at: 0.0,
                color: from_display(scope_color),
            },
            GradientStop {
                at: 1.0,
                color: from_display(rotate_hue(scope_color, 60.0)),
            },
        ];
    }
}

/// The colour at `t` (0..1), interpolated in linear light like the renderer.
pub fn sample_linear(stops: &[GradientStop], t: f32) -> Rgb {
    let Some(first) = stops.first() else {
        return [0.0; 3];
    };
    if t <= first.at {
        return linear(&first.color);
    }
    for w in stops.windows(2) {
        if t <= w[1].at {
            let span = (w[1].at - w[0].at).max(1e-6);
            let u = ((t - w[0].at) / span).clamp(0.0, 1.0);
            let (a, b) = (linear(&w[0].color), linear(&w[1].color));
            return [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * u);
        }
    }
    linear(&stops[stops.len() - 1].color)
}

pub fn sample(stops: &[GradientStop], t: f32) -> Color32 {
    crate::theme::linear_to_color(sample_linear(stops, t))
}

/// Add a stop at `at` (clamped 0..1) with the gradient's colour there. Returns its index, or `None` if
/// the gradient already has [`MAX_GRADIENT_STOPS`].
pub fn add_stop(stops: &mut Vec<GradientStop>, at: f32) -> Option<usize> {
    if stops.len() >= MAX_GRADIENT_STOPS {
        return None;
    }
    let at = at.clamp(0.0, 1.0);
    let color = from_display(sample(stops, at));
    let i = stops.iter().position(|s| s.at > at).unwrap_or(stops.len());
    stops.insert(i, GradientStop { at, color });
    Some(i)
}

/// Move stop `i` to `at` (clamped 0..1), keeping the list sorted. Returns the stop's new index.
pub fn move_stop(stops: &mut Vec<GradientStop>, i: usize, at: f32) -> usize {
    if i >= stops.len() {
        return i;
    }
    let mut s = stops.remove(i);
    s.at = (at.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
    let j = stops
        .iter()
        .position(|o| o.at > s.at)
        .unwrap_or(stops.len());
    stops.insert(j, s);
    j
}

/// Remove stop `i`, unless only [`MIN_GRADIENT_STOPS`] remain. Returns whether it was removed.
pub fn remove_stop(stops: &mut Vec<GradientStop>, i: usize) -> bool {
    if stops.len() <= MIN_GRADIENT_STOPS || i >= stops.len() {
        return false;
    }
    stops.remove(i);
    true
}

/// The stop whose handle is nearest `at` within `tol` (both as fractions of the bar), if any.
pub fn hit_stop(stops: &[GradientStop], at: f32, tol: f32) -> Option<usize> {
    stops
        .iter()
        .enumerate()
        .map(|(i, s)| (i, (s.at - at).abs()))
        .filter(|(_, d)| *d <= tol)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Where a point of the preview screen (`x`, `y` in -1..1, y up) falls on the gradient for `mode`.
/// `amp` is the trace's distance from its centre line, 0..1.
pub fn gradient_t(mode: GradientMode, x: f32, y: f32, amp: f32) -> f32 {
    let t = match mode {
        GradientMode::Solid => 0.0,
        GradientMode::Horizontal => (x + 1.0) / 2.0,
        GradientMode::Vertical => (y + 1.0) / 2.0,
        GradientMode::Radial => (x * x + y * y).sqrt() / std::f32::consts::SQRT_2,
        GradientMode::Amplitude => amp,
    };
    t.clamp(0.0, 1.0)
}

// ------------------------------------------------------------------------------------- cycle

pub const CYCLE_TRIGGERS: [(CycleTrigger, &str); 6] = [
    (CycleTrigger::None, "Off"),
    (CycleTrigger::Beat, "Every beat"),
    (CycleTrigger::Bar, "Every bar"),
    (CycleTrigger::Drop, "Every drop"),
    (CycleTrigger::Impact, "Every impact"),
    (CycleTrigger::Continuous, "Continuous"),
];

pub const CYCLE_TARGETS: [(CycleTarget, &str); 2] = [
    (CycleTarget::Scope, "Oscilloscope"),
    (CycleTarget::All, "Everything"),
];

pub fn trigger_label(t: CycleTrigger) -> &'static str {
    CYCLE_TRIGGERS
        .iter()
        .find(|(x, _)| *x == t)
        .map_or("?", |(_, l)| l)
}

/// Switching to "step through colours" with too few colours seeds a list (keeps the preset valid).
pub fn set_cycle_style(c: &mut ColorCycle, style: CycleStyle, seed: Color32) {
    c.style = style;
    if style == CycleStyle::Stops && c.colors.len() < MIN_CYCLE_COLORS {
        c.colors = (0..4)
            .map(|k| from_display(rotate_hue(seed, k as f32 * 90.0)))
            .collect();
    }
}

/// Append a colour to the cycle list (≤ 16). Returns whether it was added.
pub fn add_cycle_color(c: &mut ColorCycle) -> bool {
    if c.colors.len() >= MAX_CYCLE_COLORS {
        return false;
    }
    let last = c
        .colors
        .last()
        .map_or(Color32::from_rgb(0x30, 0x60, 0xff), display);
    c.colors.push(from_display(rotate_hue(last, 45.0)));
    true
}

/// Remove cycle colour `i`, keeping at least 2.
pub fn remove_cycle_color(c: &mut ColorCycle, i: usize) -> bool {
    if c.colors.len() <= MIN_CYCLE_COLORS || i >= c.colors.len() {
        return false;
    }
    c.colors.remove(i);
    true
}

// ------------------------------------------------------------------------------------- sound rules

pub const SOUNDS: [(SoundClass, &str); 8] = [
    (SoundClass::Kick, "Kick"),
    (SoundClass::Snare, "Snare"),
    (SoundClass::Hat, "Hat"),
    (SoundClass::Bass, "Bass"),
    (SoundClass::Impact, "Impact"),
    (SoundClass::Drop, "Drop"),
    (SoundClass::Sweep, "Sweep"),
    (SoundClass::Any, "Any hit"),
];

pub fn sound_label(s: SoundClass) -> &'static str {
    SOUNDS.iter().find(|(x, _)| *x == s).map_or("?", |(_, l)| l)
}

/// Tooltip for each sound class.
pub fn sound_help(s: SoundClass) -> &'static str {
    match s {
        SoundClass::Kick => "Kick drums: short, strong low hits",
        SoundClass::Snare => "Snares and claps",
        SoundClass::Hat => "Hi-hats and cymbals",
        SoundClass::Bass => "Bass hits and bass onsets",
        SoundClass::Impact => "Impact: a big bass hit after a gap (sub return)",
        SoundClass::Drop => "The drop itself",
        SoundClass::Sweep => "Sweeping sounds: risers, dives, zaps",
        SoundClass::Any => "Any percussive hit",
    }
}

pub const RULE_TARGETS: [(RuleTarget, &str); 3] = [
    (RuleTarget::Effects, "Effects"),
    (RuleTarget::Scope, "Scope"),
    (RuleTarget::Both, "Both"),
];

pub fn rule_target_label(t: RuleTarget) -> &'static str {
    RULE_TARGETS
        .iter()
        .find(|(x, _)| *x == t)
        .map_or("?", |(_, l)| l)
}

/// The hint next to "min strength".
pub const STRENGTH_HINT: &str = "0.7+ = strong hits, 0 = every hit";

/// One-click example rules: (button label, rule).
pub fn rule_examples() -> Vec<(&'static str, SoundColorRule)> {
    let r = |sound, min_strength, hex: &str, target, hold_ms, mix| SoundColorRule {
        sound,
        min_strength,
        color: Color::Hex(hex.into()),
        target,
        hold_ms,
        mix,
    };
    vec![
        (
            "Strong kicks -> light blue",
            r(
                SoundClass::Kick,
                0.7,
                "#88ccff",
                RuleTarget::Both,
                150.0,
                0.8,
            ),
        ),
        (
            "Impacts -> white-hot",
            r(
                SoundClass::Impact,
                0.5,
                "#fff4e0",
                RuleTarget::Both,
                300.0,
                1.0,
            ),
        ),
        (
            "Snares -> hot pink",
            r(
                SoundClass::Snare,
                0.5,
                "#ff40b0",
                RuleTarget::Effects,
                120.0,
                0.8,
            ),
        ),
        (
            "Drops -> red",
            r(
                SoundClass::Drop,
                0.0,
                "#ff2020",
                RuleTarget::Both,
                600.0,
                0.9,
            ),
        ),
    ]
}

/// Append a rule (≤ 16). Returns its index.
pub fn add_rule(rules: &mut Vec<SoundColorRule>, rule: SoundColorRule) -> Option<usize> {
    if rules.len() >= MAX_SOUND_RULES {
        return None;
    }
    rules.push(rule);
    Some(rules.len() - 1)
}

/// Move rule `i` up (earlier = checked first) or down. Returns whether it moved.
pub fn move_rule(rules: &mut [SoundColorRule], i: usize, up: bool) -> bool {
    match (up, i) {
        (true, 1..) if i < rules.len() => {
            rules.swap(i, i - 1);
            true
        }
        (false, _) if i + 1 < rules.len() => {
            rules.swap(i, i + 1);
            true
        }
        _ => false,
    }
}

/// Remove rule `i`.
pub fn remove_rule(rules: &mut Vec<SoundColorRule>, i: usize) -> bool {
    if i < rules.len() {
        rules.remove(i);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockStore;

    fn grad() -> Vec<GradientStop> {
        vec![stop(0.0, "#000000"), stop(1.0, "#ffffff")]
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(
            parse_hex("#88ccff"),
            Some(Color32::from_rgb(0x88, 0xcc, 0xff))
        );
        assert_eq!(
            parse_hex("88CCFF"),
            Some(Color32::from_rgb(0x88, 0xcc, 0xff))
        );
        assert_eq!(
            parse_hex(" #8cf "),
            Some(Color32::from_rgb(0x88, 0xcc, 0xff))
        );
        for bad in ["", "#12345", "#gg0000", "#1234567", "red", "#+12"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        for c in BASIC_COLORS {
            assert_eq!(parse_hex(&to_hex(c)), Some(c));
            assert_eq!(display(&from_display(c)), c);
        }
        assert_eq!(to_hex(Color32::from_rgb(0x88, 0xcc, 0xff)), "#88ccff");
        // Linear colours display through the sRGB curve, consistent with osc-core.
        let lin = Color::Hex("#3060ff".into()).to_linear().unwrap();
        assert_eq!(display(&Color::Linear(lin)), parse_hex("#3060ff").unwrap());
        assert_eq!(Color::hex_from_linear(lin), "#3060ff");
        // Rainbow rotation: 360° is the identity, 120° moves red to green.
        let red = Color32::from_rgb(255, 0, 0);
        assert_eq!(rotate_hue(red, 360.0), red);
        let g = rotate_hue(red, 120.0);
        assert!(g.g() > 250 && g.r() < 5 && g.b() < 5, "{g:?}");
    }

    #[test]
    fn stop_add_move_remove_bounds() {
        let mut s = grad();
        // Add keeps order and takes the gradient's colour at that point.
        assert_eq!(add_stop(&mut s, 0.5), Some(1));
        assert_eq!(s.len(), 3);
        assert!((s[1].at - 0.5).abs() < 1e-6);
        let mid = display(&s[1].color);
        assert!(
            mid.r() > 150 && mid.r() < 210,
            "linear-light midpoint {mid:?}"
        );
        // Clamped to 0..1.
        assert_eq!(
            add_stop(&mut s, -3.0),
            Some(1),
            "after the existing stop at 0"
        );
        assert_eq!(s[1].at, 0.0);
        while s.len() < MAX_GRADIENT_STOPS {
            assert!(add_stop(&mut s, 0.3).is_some());
        }
        assert_eq!(add_stop(&mut s, 0.6), None, "max 8 stops");
        assert_eq!(s.len(), MAX_GRADIENT_STOPS);
        assert!(
            problems(&ColorPreset {
                scope: osc_core::color::ScopeColoring {
                    mode: GradientMode::Radial,
                    stops: s.clone()
                },
                ..Default::default()
            })
            .is_empty()
        );

        // Move: re-sorts, clamps and follows the stop.
        let mut s = grad();
        add_stop(&mut s, 0.5);
        let white = s[2].color.clone();
        let j = move_stop(&mut s, 2, 0.25);
        assert_eq!(j, 1);
        assert_eq!(s[1].color, white);
        assert!(s.windows(2).all(|w| w[0].at <= w[1].at));
        let j = move_stop(&mut s, 1, 7.0);
        assert_eq!((j, s[j].at), (2, 1.0));
        let j = move_stop(&mut s, 0, -1.0);
        assert_eq!((j, s[j].at), (0, 0.0));
        assert_eq!(move_stop(&mut s, 9, 0.5), 9, "out of range: no-op");
        assert_eq!(s.len(), 3);

        // Remove: never below 2.
        assert!(remove_stop(&mut s, 1));
        assert!(!remove_stop(&mut s, 0));
        assert!(!remove_stop(&mut s, 5));
        assert_eq!(s.len(), MIN_GRADIENT_STOPS);

        // Hit testing picks the nearest handle within tolerance.
        let s = vec![stop(0.0, "#000"), stop(0.5, "#fff"), stop(0.52, "#f00")];
        assert_eq!(hit_stop(&s, 0.515, 0.02), Some(2));
        assert_eq!(hit_stop(&s, 0.49, 0.02), Some(1));
        assert_eq!(hit_stop(&s, 0.3, 0.02), None);
    }

    #[test]
    fn gradient_modes_and_quick_picks() {
        let mut p = ColorPreset::default();
        set_mode(
            &mut p,
            GradientMode::Radial,
            Color32::from_rgb(0x30, 0x60, 0xff),
        );
        assert_eq!(p.scope.stops.len(), 2, "seeded so it stays valid");
        assert!(problems(&p).is_empty());
        apply_gradient_preset(&mut p.scope, 1);
        assert_eq!(p.scope.mode, GradientMode::Radial, "rainbow keeps the mode");
        assert_eq!(p.scope.stops.len(), 7);
        p.scope.mode = GradientMode::Solid;
        apply_gradient_preset(&mut p.scope, 2);
        assert_eq!(
            p.scope.mode,
            GradientMode::Horizontal,
            "fire on a solid scope"
        );
        apply_gradient_preset(&mut p.scope, 0);
        assert_eq!(p.scope.mode, GradientMode::Radial);
        assert_eq!(
            display(&p.scope.stops[0].color),
            parse_hex("#3060ff").unwrap()
        );
        assert_eq!(
            display(&p.scope.stops[1].color),
            parse_hex("#9030ff").unwrap()
        );
        for (_, _, stops) in gradient_presets() {
            assert!((2..=MAX_GRADIENT_STOPS).contains(&stops.len()));
            assert!(stops.windows(2).all(|w| w[0].at < w[1].at));
        }
        // Radial: centre 0, corners 1; amplitude follows the trace.
        assert_eq!(gradient_t(GradientMode::Radial, 0.0, 0.0, 0.9), 0.0);
        assert!((gradient_t(GradientMode::Radial, 1.0, -1.0, 0.0) - 1.0).abs() < 1e-6);
        assert_eq!(gradient_t(GradientMode::Horizontal, -1.0, 0.3, 0.0), 0.0);
        assert_eq!(gradient_t(GradientMode::Vertical, 0.0, 1.0, 0.0), 1.0);
        assert_eq!(gradient_t(GradientMode::Amplitude, 0.0, 0.0, 0.4), 0.4);
    }

    #[test]
    fn rule_reorder_and_bounds() {
        let ex = rule_examples();
        let mut rules = Vec::new();
        for (_, r) in &ex[..3] {
            add_rule(&mut rules, r.clone()).unwrap();
        }
        let sounds = |r: &[SoundColorRule]| r.iter().map(|x| x.sound).collect::<Vec<_>>();
        use SoundClass::*;
        assert_eq!(sounds(&rules), [Kick, Impact, Snare]);
        assert!(move_rule(&mut rules, 2, true));
        assert_eq!(sounds(&rules), [Kick, Snare, Impact]);
        assert!(move_rule(&mut rules, 0, false));
        assert_eq!(sounds(&rules), [Snare, Kick, Impact]);
        assert!(!move_rule(&mut rules, 0, true), "top can't go up");
        assert!(!move_rule(&mut rules, 2, false), "bottom can't go down");
        assert!(!move_rule(&mut rules, 7, true));
        assert!(remove_rule(&mut rules, 1));
        assert_eq!(sounds(&rules), [Snare, Impact]);
        assert!(!remove_rule(&mut rules, 2));
        while rules.len() < MAX_SOUND_RULES {
            add_rule(&mut rules, SoundColorRule::default()).unwrap();
        }
        assert_eq!(
            add_rule(&mut rules, SoundColorRule::default()),
            None,
            "max 16"
        );
    }

    #[test]
    fn examples_fill_the_right_values() {
        let (label, kick) = &rule_examples()[0];
        assert_eq!(*label, "Strong kicks -> light blue");
        assert_eq!(kick.sound, SoundClass::Kick);
        assert!((kick.min_strength - 0.7).abs() < 1e-6);
        assert_eq!(kick.color, Color::Hex("#88ccff".into()));
        assert_eq!(kick.target, RuleTarget::Both);
        for (l, r) in rule_examples() {
            assert!((0.0..=1.0).contains(&r.min_strength), "{l}");
            assert!((0.0..=2000.0).contains(&r.hold_ms), "{l}");
            assert!((0.0..=1.0).contains(&r.mix), "{l}");
            assert!(r.color.to_linear().is_ok(), "{l}");
        }
    }

    #[test]
    fn cycle_lists() {
        let mut c = ColorCycle::default();
        set_cycle_style(&mut c, CycleStyle::Stops, Color32::RED);
        assert_eq!(c.colors.len(), 4);
        while add_cycle_color(&mut c) {}
        assert_eq!(c.colors.len(), MAX_CYCLE_COLORS);
        while remove_cycle_color(&mut c, 0) {}
        assert_eq!(c.colors.len(), MIN_CYCLE_COLORS);
        // Back to rainbow keeps the list (nothing lost if the user switches back).
        set_cycle_style(&mut c, CycleStyle::Rainbow, Color32::RED);
        assert_eq!(c.colors.len(), MIN_CYCLE_COLORS);
    }

    #[test]
    fn builtins_are_read_only() {
        let mut s = MockStore::new();
        assert_eq!(current(&s), Selection::Builtin(Palette::PhosphorGreen));
        let sel = current(&s);
        let mut draft = load(&s, &sel);
        assert_eq!(draft, builtin_preset(Palette::PhosphorGreen));
        *element_mut(&mut draft.elements, ElementSlot::Lasers) = Some(Color::Hex("#ff0000".into()));
        assert_eq!(save_target(&sel), Save::ReadOnly);
        assert!(commit(&mut s, &sel, &draft).is_err());
        assert!(s.presets().is_empty(), "nothing written for a built-in");
        // Save as new: created and activated, with the edit.
        let name = unique_name(&s.presets(), "phosphor_green-custom");
        create(&mut s, &name, &draft).unwrap();
        assert_eq!(current(&s), Selection::Custom(name.clone()));
        assert_eq!(s.preset(&name), Some(draft.clone()));
        assert!(create(&mut s, &name, &draft).is_err(), "taken");
        // Custom presets save.
        draft.scope.mode = GradientMode::Radial;
        let cur = current(&s);
        assert!(
            commit(&mut s, &cur, &draft).is_err(),
            "radial with no stops"
        );
        set_mode(&mut draft, GradientMode::Radial, Color32::BLUE);
        commit(&mut s, &cur, &draft).unwrap();
        assert_eq!(s.preset(&name).unwrap().scope.mode, GradientMode::Radial);
        // Choosing a built-in clears the active preset.
        for (k, v) in activation(&Selection::Builtin(Palette::Amber)) {
            s.set(k, v).unwrap();
        }
        assert_eq!(current(&s), Selection::Builtin(Palette::Amber));
        assert_eq!(choices(&s).len(), Palette::ALL.len() + 1);
    }

    #[test]
    fn names() {
        let taken = vec!["ice".to_string(), "ice-2".to_string()];
        assert_eq!(unique_name(&taken, "ice"), "ice-3");
        assert_eq!(unique_name(&taken, "my ice!"), "my-ice");
        assert_eq!(unique_name(&taken, "  "), "preset");
        assert_eq!(unique_name(&[], &"x".repeat(40)).len(), 32);
        assert!(name_problem(&taken, "ice", None).is_some());
        assert!(
            name_problem(&taken, "ice", Some("ice")).is_none(),
            "renaming to itself"
        );
        assert!(name_problem(&taken, "a b", None).is_some());
        assert!(name_problem(&taken, "glacier", None).is_none());
    }

    #[test]
    fn element_base_colours() {
        let s = MockStore::new();
        let mut p = builtin_preset(Palette::Prodigy);
        let pc = palette_colors(&s, Palette::Prodigy);
        assert_eq!(base_color(&s, &p, ElementSlot::Scope), pc.beam);
        assert_eq!(base_color(&s, &p, ElementSlot::Lasers), pc.accent);
        assert_eq!(base_color(&s, &p, ElementSlot::Background), pc.background);
        // Blinders: the desk's lamp colour, or the preset's spotlights when those are set.
        let lamp = osc_core::config::DeskConfig::default().blinder_color;
        assert_eq!(base_color(&s, &p, ElementSlot::Blinders), lamp);
        let mut q = p.clone();
        q.elements.spotlight = Some(Color::Hex("#00ff00".into()));
        assert_eq!(base_color(&s, &q, ElementSlot::Blinders), [0.0, 1.0, 0.0]);
        *element_mut(&mut p.elements, ElementSlot::Lasers) = Some(Color::Hex("#ff40c0".into()));
        assert_eq!(
            element_color(&s, &p, ElementSlot::Lasers),
            Color::Hex("#ff40c0".into()).to_linear().unwrap()
        );
        for slot in ElementSlot::ALL {
            assert!(p.elements.get(slot).is_some() == (slot == ElementSlot::Lasers));
            assert!(!element_label(slot).is_empty());
        }
    }
}
