//! Phase 14E: the Show tab. The light show's style (illustrated cards), the rig (Phase 14G: the placement
//! editor in [`crate::rig`]), the look sliders and the stage quality. Every control writes `show.*` keys
//! through [`Panel::apply`]; the visualiser applies `show.*` live.
//!
//! The pure part (keys, options, ranges, clamps, which style uses which control, the status-line tier)
//! is at the top and unit-tested; the drawing is below it.

use crate::app::Panel;
use crate::backend::{Settings, SettingsExt};
use crate::theme::*;
use egui::{Color32, Mesh, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use toml::Value;

// ------------------------------------------------------------------------------------- model

pub const STYLE: &str = "show.style";
pub const LAYOUT: &str = "show.layout";
pub const QUALITY: &str = "show.quality";
pub const MOVEMENT: &str = "show.movement";
pub const ENERGY: &str = "show.energy";
pub const FOG: &str = "show.fog";
pub const EDGE_INTENSITY: &str = "show.edge_intensity";
pub const BRIGHTNESS: &str = "show.scape.brightness";
pub const ORB_SIZE: &str = "show.scape.orb_size";
pub const MOTION: &str = "show.scape.motion";
pub const LIGHTNING: &str = "show.scape.lightning";
pub const SOFTNESS: &str = "show.scape.softness";
pub const LANDSCAPE: &str = "show.scape.landscape";

/// One option of a `show.*` string key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    /// The value written to the key.
    pub value: &'static str,
    pub label: &'static str,
    pub blurb: &'static str,
}

/// `show.style`, in card order (the first is the default).
pub const STYLES: [Choice; 5] = [
    Choice {
        value: "stage",
        label: "Stage",
        blurb: "Lights through fog",
    },
    Choice {
        value: "hybrid",
        label: "Hybrid",
        blurb: "Fog + vector lasers",
    },
    Choice {
        value: "scope",
        label: "Scope",
        blurb: "All phosphor vectors",
    },
    Choice {
        value: "classic",
        label: "Classic",
        blurb: "Pre-v0.3 effects",
    },
    Choice {
        value: "oscilliscape",
        label: "Oscilliscape",
        blurb: "Orbs for each sound",
    },
];

/// Styles still being worked on: the panel marks them EXPERIMENTAL.
pub fn experimental(style: &str) -> bool {
    style == "oscilliscape"
}

/// `show.layout`.
pub const LAYOUTS: [Choice; 3] = [
    Choice {
        value: "minimal",
        label: "Minimal",
        blurb: "A few heads and floor lasers",
    },
    Choice {
        value: "club",
        label: "Club",
        blurb: "One truss, lasers, washes",
    },
    Choice {
        value: "arena",
        label: "Arena",
        blurb: "Two trusses, more of everything",
    },
];

/// `show.quality`.
pub const QUALITIES: [Choice; 4] = [
    Choice {
        value: "auto",
        label: "Auto",
        blurb: "Picks from the GPU, adjusts by frame time",
    },
    Choice {
        value: "low",
        label: "Low",
        blurb: "Integrated GPUs",
    },
    Choice {
        value: "medium",
        label: "Medium",
        blurb: "MX450 at 1080p60",
    },
    Choice {
        value: "high",
        label: "High",
        blurb: "Desktop GPUs",
    },
];

pub const QUALITY_HINT: &str = "Medium targets an MX450 at 1080p60; Auto adjusts to your GPU.";
pub const EDGE_NOTE: &str = "Only applies in edge mode (Display: Edge of screen).";

/// A look slider over one numeric `show.*` key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub key: &'static str,
    pub label: &'static str,
    /// The key's valid range (`Config::validate`).
    pub range: (f64, f64),
    pub step: f64,
    pub hint: &'static str,
}

pub const LOOKS: [Look; 4] = [
    Look {
        key: MOVEMENT,
        label: "MOVEMENT",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "How far and fast the heads and lasers move. 100% = as designed.",
    },
    Look {
        key: ENERGY,
        label: "ENERGY",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "Overall light level of the rig.",
    },
    Look {
        key: FOG,
        label: "FOG DENSITY",
        range: (0.0, 1.0),
        step: 0.05,
        hint: "Haze the beams shine through. More = thicker beams, less scope.",
    },
    Look {
        key: EDGE_INTENSITY,
        label: "EDGE-MODE INTENSITY",
        range: (0.0, 1.0),
        step: 0.05,
        hint: EDGE_NOTE,
    },
];

/// The `[show.scape]` sliders, shown instead of [`LOOKS`] with the Oscilliscape style.
pub const SCAPE_LOOKS: [Look; 6] = [
    Look {
        key: BRIGHTNESS,
        label: "BRIGHTNESS",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "Overall brightness of the orbs and links. 100% = as designed.",
    },
    Look {
        key: ORB_SIZE,
        label: "ORB SIZE",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "How big the orbs are.",
    },
    Look {
        key: MOTION,
        label: "MOVEMENT",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "How much the orbs travel and dance.",
    },
    Look {
        key: LIGHTNING,
        label: "LIGHTNING",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "Lightning between orbs on harsh and heavy moments. 0% = none.",
    },
    Look {
        key: SOFTNESS,
        label: "SOFTNESS",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "Soft links, motes and floating on gentle moments. 0% = none.",
    },
    Look {
        key: LANDSCAPE,
        label: "LANDSCAPE",
        range: (0.0, 1.5),
        step: 0.05,
        hint: "The phosphor ground the orbs float over. 0% = none.",
    },
];

impl Look {
    /// `v` clamped into the key's range and rounded to the slider step. Non-finite → the bottom.
    pub fn clamp(&self, v: f64) -> f64 {
        let (lo, hi) = self.range;
        if !v.is_finite() {
            return if v == f64::INFINITY { hi } else { lo };
        }
        let v = lo + ((v.clamp(lo, hi) - lo) / self.step).round() * self.step;
        (v.clamp(lo, hi) * 1e4).round() / 1e4
    }

    /// The value for slider position `frac` (0..1).
    pub fn value_at(&self, frac: f32) -> Value {
        let (lo, hi) = self.range;
        let f = f64::from(if frac.is_finite() { frac } else { 0.0 }).clamp(0.0, 1.0);
        Value::Float(self.clamp(lo + f * (hi - lo)))
    }

    /// Slider position 0..1 of the store's current value.
    pub fn frac(&self, s: &dyn Settings) -> f32 {
        let (lo, hi) = self.range;
        ((s.f64_at(self.key) - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
    }

    /// Slider steps across the range.
    pub fn steps(&self) -> usize {
        ((self.range.1 - self.range.0) / self.step).round() as usize
    }
}

/// Set a `show.*` choice key; refuses values that aren't one of its options.
pub fn set_choice(s: &mut dyn Settings, key: &str, value: &str) -> Result<(), String> {
    let options: &[Choice] = match key {
        STYLE => &STYLES,
        LAYOUT => &LAYOUTS,
        QUALITY => &QUALITIES,
        _ => return Err(format!("{key} is not a Show choice")),
    };
    if !options.iter().any(|c| c.value == value) {
        return Err(format!("{key}: unknown option \"{value}\""));
    }
    s.set(key, Value::String(value.into()))
}

/// Whether `key` changes anything with style `style` (the control is dimmed or hidden otherwise).
/// Classic has no rig; fog and the stage quality are the volumetric pass (Stage and Hybrid only).
/// Oscilliscape has neither: it uses its own `show.scape.*` keys, and `show.edge_intensity` in edge mode.
pub fn applies(style: &str, key: &str) -> bool {
    if key.starts_with("show.scape.") {
        return style == "oscilliscape";
    }
    match key {
        STYLE => true,
        EDGE_INTENSITY => style != "classic",
        FOG | QUALITY => matches!(style, "stage" | "hybrid"),
        _ => !matches!(style, "classic" | "oscilliscape"),
    }
}

/// Why a dimmed control does nothing with `style`.
pub fn unused_note(style: &str, key: &str) -> &'static str {
    if applies(style, key) {
        ""
    } else if key.starts_with("show.scape.") {
        "only used by Oscilliscape"
    } else {
        match style {
            "classic" => "not used by Classic (no rig)",
            "oscilliscape" => "not used by Oscilliscape (no rig)",
            _ => "not used by Scope (no fog)",
        }
    }
}

/// The stage tier from a visualiser status line (`"stage light: Medium quality"`), as `auto` reports it.
pub fn reported_tier(message: &str) -> Option<String> {
    let rest = &message[message.find("stage light: ")? + "stage light: ".len()..];
    let tier = rest.strip_suffix(" quality").unwrap_or(rest).trim();
    ["Low", "Medium", "High"]
        .iter()
        .find(|t| t.eq_ignore_ascii_case(tier))
        .map(|t| (*t).to_string())
}

// ------------------------------------------------------------------------------------- UI

/// Text size inside the Show tab's CRT panes.
const SZ: f32 = 18.0;

fn err(panel: &mut Panel, r: Result<(), String>) {
    match r {
        Ok(()) => panel.simple_error = None,
        Err(e) => panel.simple_error = Some(e),
    }
}

/// Apply a choice through the panel (save, bookkeeping). Unknown values are refused.
pub(crate) fn choose(panel: &mut Panel, key: &str, value: &str) {
    let r = if [STYLE, LAYOUT, QUALITY].contains(&key)
        && [&STYLES[..], &LAYOUTS[..], &QUALITIES[..]]
            .iter()
            .any(|o| o.iter().any(|c| c.value == value))
    {
        panel.apply(key, Value::String(value.into()))
    } else {
        Err(format!("{key}: unknown option \"{value}\""))
    };
    if key == QUALITY && r.is_ok() {
        panel.stage_tier = None;
    }
    err(panel, r);
}

pub fn ui(panel: &mut Panel, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let style = panel.settings.str_at(STYLE);

    let mut top = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    group_box(&mut top, "STYLE  (how the light show is drawn)", |ui| {
        style_cards(panel, ui, &style)
    });
    let y = top.min_rect().bottom() + 2.0;

    let gap = 10.0;
    let lw = ((area.width() - gap) * 0.62).floor();
    let left = Rect::from_min_max(pos2(area.left(), y), pos2(area.left() + lw, area.bottom()));
    let right = Rect::from_min_max(pos2(left.right() + gap, y), area.max);

    let mut l = ui.new_child(
        UiBuilder::new()
            .max_rect(left)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    // The stage diagram takes what the QUALITY box leaves (the restart bar can shrink the page).
    let plan_h = (left.height() - 205.0).clamp(crate::rig::GRID_H, 190.0);
    group_box(&mut l, "RIG  (where the lights go)", |ui| {
        crt_pane(ui, 0.0, |ui| rig(panel, ui, &style, plan_h))
    });
    l.add_space(2.0);
    group_box(&mut l, "QUALITY  (stage rendering)", |ui| {
        let h = ui.available_height() - 10.0;
        crt_pane(ui, h, |ui| quality(panel, ui, &style))
    });

    let mut r = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    group_box(&mut r, "LOOK", |ui| {
        let h = ui.available_height() - 10.0;
        crt_pane(ui, h, |ui| look(panel, ui, &style))
    });
}

fn style_cards(panel: &mut Panel, ui: &mut Ui, current: &str) {
    let gap = 8.0;
    let n = STYLES.len() as f32;
    let w = ((ui.available_width() - gap * (n - 1.0)) / n).floor();
    let h = 142.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, c) in STYLES.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let sel = c.value == current;
            let p = ui.painter();
            // A black CRT card in a sunken bezel; the selected one gets a hot phosphor frame.
            p.rect_filled(rect.shrink(2.0), 0.0, CRT_BG);
            let thumb =
                Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(rect.width() - 16.0, 82.0));
            let tp = p.with_clip_rect(thumb);
            match c.value {
                "stage" => thumb_stage(&tp, thumb),
                "hybrid" => thumb_hybrid(&tp, thumb),
                "scope" => thumb_scope(&tp, thumb),
                "classic" => thumb_classic(&tp, thumb),
                _ => thumb_oscilliscape(&tp, thumb),
            }
            p.rect_stroke(
                thumb,
                0.0,
                Stroke::new(1.0, if sel { DIM } else { FAINT }),
                egui::StrokeKind::Outside,
            );
            if experimental(c.value) {
                let g = p.layout_no_wrap(
                    "EXPERIMENTAL".into(),
                    fit_font(p, "EXPERIMENTAL", 16.0, thumb.width() - 8.0),
                    AMBER,
                );
                let r = Rect::from_min_size(thumb.min, g.size() + vec2(8.0, 2.0));
                p.rect_filled(r, 0.0, CRT_BG);
                p.rect_stroke(r, 0.0, Stroke::new(1.0, AMBER), egui::StrokeKind::Inside);
                p.galley(r.min + vec2(4.0, 1.0), g, AMBER);
            }
            // (•) LABEL
            let ry = thumb.bottom() + 17.0;
            let rc = pos2(rect.left() + 15.0, ry);
            p.circle(
                rc,
                5.5,
                CRT_BG,
                Stroke::new(1.0, if resp.hovered() || sel { GREEN } else { DIM }),
            );
            if sel {
                p.circle_filled(rc, 2.5, GREEN_HOT);
            }
            let label = card_label(i, c);
            glow_text(
                p,
                pos2(rc.x + 12.0, ry),
                egui::Align2::LEFT_CENTER,
                &label,
                fit_font(p, &label, 20.0, rect.right() - 6.0 - (rc.x + 12.0)),
                if sel { GREEN_HOT } else { GREEN },
            );
            glow_text(
                p,
                pos2(rect.left() + 9.0, ry + 13.0),
                egui::Align2::LEFT_TOP,
                c.blurb,
                fit_font(p, c.blurb, 17.0, rect.width() - 14.0),
                if sel { GREEN } else { DIM },
            );
            crt_overlay(p, rect.shrink(2.0));
            bevel_sunken(p, rect);
            if sel {
                p.rect_stroke(
                    rect.shrink(3.0),
                    0.0,
                    Stroke::new(2.0, GREEN),
                    egui::StrokeKind::Inside,
                );
            } else if resp.hovered() {
                p.rect_stroke(
                    rect.shrink(3.0),
                    0.0,
                    Stroke::new(1.0, DIM),
                    egui::StrokeKind::Inside,
                );
            }
            let tip = format!("show.style = \"{}\"\n{}", c.value, style_tooltip(c.value));
            if resp.on_hover_text(tip).clicked() && !sel {
                choose(panel, STYLE, c.value);
            }
        }
    });
}

fn card_label(i: usize, c: &Choice) -> String {
    if i == 0 {
        format!("{} (default)", c.label.to_uppercase())
    } else {
        c.label.to_uppercase()
    }
}

/// The CRT font at `size`, or smaller if `text` would be wider than `width` (narrow windows).
fn fit_font(p: &egui::Painter, text: &str, size: f32, width: f32) -> egui::FontId {
    let w = p
        .layout_no_wrap(text.to_string(), crt(size), GREEN)
        .size()
        .x;
    crt(if w > width {
        (size * width / w * 2.0).floor() / 2.0
    } else {
        size
    })
}

fn style_tooltip(v: &str) -> &'static str {
    match v {
        "stage" => {
            "Real 3D lights on a truss, shining through animated haze in front of the scope."
        }
        "hybrid" => "Stage haze and light spill, with the lasers drawn as sharp phosphor vectors.",
        "scope" => "The whole rig drawn as phosphor vectors on the scope. No haze.",
        "oscilliscape" => {
            "EXPERIMENTAL: still being worked on, so its look and settings may change.\n\
             A landscape of XY-scope orbs, one for each part of the music (bass, drums, vocals, lead, \
             pads), linked by lightning on harsh parts and soft ribbons on gentle ones."
        }
        _ => "The pre-v0.3 spawned effects (spotlights, flares, sweeps). No rig.",
    }
}

// ---------------------------------------------------------------- thumbnails

/// An additive colour (premultiplied, alpha 0) at brightness `k`.
pub(crate) fn add(c: Color32, k: f32) -> Color32 {
    let k = k.clamp(0.0, 1.0);
    Color32::from_rgba_premultiplied(
        (f32::from(c.r()) * k) as u8,
        (f32::from(c.g()) * k) as u8,
        (f32::from(c.b()) * k) as u8,
        0,
    )
}

fn at(r: Rect, x: f32, y: f32) -> Pos2 {
    pos2(r.left() + x * r.width(), r.top() + y * r.height())
}

/// A light cone from `apex` to the segment `a`–`b`, bright at the lens, fading out.
pub(crate) fn cone(p: &egui::Painter, apex: Pos2, a: Pos2, b: Pos2, c: Color32, k: f32) {
    let mut m = Mesh::default();
    let mid = pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let core = apex.lerp(mid, 0.55);
    m.colored_vertex(apex, add(c, k));
    m.colored_vertex(a, add(c, k * 0.08));
    m.colored_vertex(b, add(c, k * 0.08));
    m.colored_vertex(core, add(c, k * 0.45));
    m.add_triangle(0, 1, 3);
    m.add_triangle(0, 3, 2);
    m.add_triangle(1, 2, 3);
    p.add(m);
}

/// A soft horizontal band (haze layer) centred at `y`.
fn haze(p: &egui::Painter, r: Rect, y: f32, h: f32, k: f32) {
    let c = Color32::from_rgb(0x9a, 0xa8, 0xb8);
    let mut m = Mesh::default();
    let (t, mid, b) = (y - h / 2.0, y, y + h / 2.0);
    for (yy, kk) in [(t, 0.0), (mid, k), (b, 0.0)] {
        m.colored_vertex(pos2(r.left(), yy), add(c, kk * 0.7));
        m.colored_vertex(pos2(r.right(), yy), add(c, kk));
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 3, 2);
    m.add_triangle(2, 3, 4);
    m.add_triangle(3, 5, 4);
    p.add(m);
}

/// A phosphor line: a wide faint glow under a thin bright core.
fn beam(p: &egui::Painter, a: Pos2, b: Pos2, c: Color32, w: f32) {
    p.line_segment([a, b], Stroke::new(w * 4.0, add(c, 0.12)));
    p.line_segment([a, b], Stroke::new(w * 2.0, add(c, 0.3)));
    p.line_segment([a, b], Stroke::new(w, c));
}

const MAGENTA: Color32 = Color32::from_rgb(0xff, 0x40, 0xc8);
const CYAN: Color32 = Color32::from_rgb(0x40, 0xc8, 0xff);
pub(crate) const WARM: Color32 = Color32::from_rgb(0xff, 0xb8, 0x50);
const LASER: Color32 = Color32::from_rgb(0x50, 0xff, 0x70);
const VIOLET: Color32 = Color32::from_rgb(0xa0, 0x70, 0xff);
pub(crate) const CYAN_SOFT: Color32 = Color32::from_rgb(0x60, 0xd8, 0xff);

fn truss(p: &egui::Painter, r: Rect, y: f32) {
    let a = at(r, 0.06, y);
    let b = at(r, 0.94, y);
    p.line_segment(
        [a, b],
        Stroke::new(2.0, Color32::from_rgb(0x48, 0x50, 0x58)),
    );
    let mut x = a.x + 3.0;
    while x < b.x {
        p.line_segment(
            [pos2(x, a.y - 2.0), pos2(x + 3.0, a.y + 2.0)],
            Stroke::new(1.0, Color32::from_rgb(0x30, 0x36, 0x3c)),
        );
        x += 6.0;
    }
}

fn thumb_stage(p: &egui::Painter, r: Rect) {
    // floor glow
    let mut m = Mesh::default();
    let floor = Color32::from_rgb(0x30, 0x20, 0x40);
    m.colored_vertex(at(r, 0.0, 0.78), add(floor, 0.0));
    m.colored_vertex(at(r, 1.0, 0.78), add(floor, 0.0));
    m.colored_vertex(at(r, 0.0, 1.0), add(floor, 0.8));
    m.colored_vertex(at(r, 1.0, 1.0), add(floor, 0.8));
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 3, 2);
    p.add(m);
    haze(p, r, r.top() + r.height() * 0.45, r.height() * 0.5, 0.10);
    haze(p, r, r.top() + r.height() * 0.8, r.height() * 0.35, 0.12);
    truss(p, r, 0.1);
    let xs = [0.16, 0.33, 0.5, 0.67, 0.84];
    let aims = [-0.14, 0.1, 0.0, -0.1, 0.14];
    let cols = [MAGENTA, CYAN, WARM, CYAN, MAGENTA];
    for i in 0..xs.len() {
        let apex = at(r, xs[i], 0.13);
        let cx = xs[i] + aims[i];
        let spread = 0.07;
        cone(
            p,
            apex,
            at(r, cx - spread, 1.02),
            at(r, cx + spread, 1.02),
            cols[i],
            0.85,
        );
        // pool on the floor
        p.circle_filled(at(r, cx, 0.95), r.height() * 0.06, add(cols[i], 0.25));
    }
    for (x, c) in xs.iter().zip(cols) {
        p.circle_filled(at(r, *x, 0.13), 2.2, Color32::from_rgb(0xe0, 0xe0, 0xe0));
        p.circle_filled(at(r, *x, 0.13), 5.0, add(c, 0.35));
    }
    // glare from the centre head, aimed at the viewer
    let g = at(r, 0.5, 0.13);
    for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (0.7, 0.7), (0.7, -0.7)] {
        let d = vec2(dx, dy) * 9.0;
        p.line_segment([g - d, g + d], Stroke::new(1.0, add(WARM, 0.6)));
    }
}

fn thumb_hybrid(p: &egui::Painter, r: Rect) {
    haze(p, r, r.top() + r.height() * 0.5, r.height() * 0.7, 0.13);
    truss(p, r, 0.1);
    // soft washes in the fog
    for (x, aim, c) in [(0.25, 0.08, MAGENTA), (0.75, -0.08, CYAN)] {
        cone(
            p,
            at(r, x, 0.13),
            at(r, x + aim - 0.12, 1.02),
            at(r, x + aim + 0.12, 1.02),
            c,
            0.45,
        );
        p.circle_filled(at(r, x, 0.13), 2.0, Color32::from_rgb(0xd0, 0xd0, 0xd0));
    }
    // vector laser fans from the floor
    for (x, dir) in [(0.3, 1.0), (0.7, -1.0)] {
        let o = at(r, x, 0.97);
        for k in 0..5 {
            let t = k as f32 / 4.0;
            let tx = x + dir * (-0.25 + t * 0.6);
            beam(p, o, at(r, tx, -0.02), LASER, 1.0);
        }
        p.circle_filled(o, 2.5, GREEN_HOT);
    }
}

fn thumb_scope(p: &egui::Painter, r: Rect) {
    for i in 0..=8 {
        let x = r.left() + r.width() * i as f32 / 8.0;
        p.line_segment(
            [pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(1.0, FAINT),
        );
    }
    for i in 0..=4 {
        let y = r.top() + r.height() * i as f32 / 4.0;
        p.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, FAINT),
        );
    }
    // heads as vector cone outlines
    for (x, aim) in [(0.2, 0.08), (0.5, 0.0), (0.8, -0.08)] {
        let apex = at(r, x, 0.1);
        beam(p, apex, at(r, x + aim - 0.09, 0.85), GREEN, 1.0);
        beam(p, apex, at(r, x + aim + 0.09, 0.85), GREEN, 1.0);
        let e = at(r, x + aim, 0.85);
        p.add(egui::Shape::ellipse_stroke(
            e,
            vec2(r.width() * 0.09, 3.0),
            Stroke::new(1.0, GREEN),
        ));
    }
    // a laser fan and the scope trace
    let o = at(r, 0.5, 0.98);
    for k in 0..7 {
        let t = k as f32 / 6.0;
        beam(p, o, at(r, 0.1 + t * 0.8, 0.35), GREEN_HOT, 0.8);
    }
    let n = 80;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let u = i as f32 / n as f32;
            let y = 0.55 + 0.08 * (u * 19.0).sin() + 0.04 * ((u * 7.0).fract() * 2.0 - 1.0);
            at(r, u, y)
        })
        .collect();
    p.add(egui::Shape::line(
        pts.clone(),
        Stroke::new(4.0, add(GREEN, 0.2)),
    ));
    p.add(egui::Shape::line(pts, Stroke::new(1.3, GREEN)));
}

fn thumb_classic(p: &egui::Painter, r: Rect) {
    // the scope trace
    let n = 90;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let u = i as f32 / n as f32;
            let y = 0.5 + 0.2 * (u * 12.0).sin() * (0.5 + 0.5 * (u * 3.0).cos());
            at(r, u, y)
        })
        .collect();
    p.add(egui::Shape::line(
        pts.clone(),
        Stroke::new(5.0, add(GREEN, 0.15)),
    ));
    p.add(egui::Shape::line(pts, Stroke::new(1.4, GREEN)));
    // a spawned spotlight disc
    let c = at(r, 0.24, 0.32);
    for (rad, k) in [(22.0, 0.08), (15.0, 0.15), (9.0, 0.35), (4.0, 0.8)] {
        p.circle_filled(c, rad, add(MAGENTA, k));
    }
    // a flare star
    let f = at(r, 0.76, 0.28);
    for (dx, dy, l) in [
        (1.0, 0.0, 20.0),
        (0.0, 1.0, 14.0),
        (0.7, 0.7, 8.0),
        (0.7, -0.7, 8.0),
    ] {
        let d = vec2(dx, dy) * l;
        p.line_segment([f - d, f + d], Stroke::new(1.0, add(WARM, 0.9)));
    }
    p.circle_filled(f, 6.0, add(WARM, 0.4));
    // a split laser
    beam(p, at(r, 0.0, 0.95), at(r, 0.62, 0.0), CYAN, 1.0);
    beam(p, at(r, 0.04, 1.0), at(r, 0.68, 0.05), CYAN, 0.8);
}

fn thumb_oscilliscape(p: &egui::Painter, r: Rect) {
    // faint horizon lines, closer together with distance, and a few rays to the vanishing point
    for (y, k) in [(0.6, 0.25), (0.68, 0.35), (0.79, 0.45), (0.94, 0.6)] {
        p.line_segment(
            [at(r, 0.0, y), at(r, 1.0, y)],
            Stroke::new(1.0, add(CYAN, k * 0.7)),
        );
    }
    for x in [-0.3, 0.1, 0.5, 0.9, 1.3] {
        p.line_segment(
            [at(r, 0.5 + (x - 0.5) * 0.25, 0.6), at(r, x, 1.0)],
            Stroke::new(1.0, add(CYAN, 0.14)),
        );
    }
    // (x, y, radius as a fraction of the height, colour)
    let orbs = [
        (0.15, 0.55, 0.17, MAGENTA),
        (0.33, 0.27, 0.12, CYAN),
        (0.53, 0.56, 0.23, WARM),
        (0.73, 0.26, 0.14, LASER),
        (0.87, 0.6, 0.11, VIOLET),
    ];
    // a soft ribbon between two gentle orbs
    let (a, b) = (at(r, 0.73, 0.26), at(r, 0.87, 0.6));
    let c = at(r, 0.93, 0.3);
    p.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
        [a, c, b],
        false,
        Color32::TRANSPARENT,
        Stroke::new(3.0, add(VIOLET, 0.35)),
    ));
    // a jagged bolt between two orbs
    let bolt = [
        (0.18, 0.5),
        (0.24, 0.53),
        (0.27, 0.4),
        (0.35, 0.49),
        (0.4, 0.44),
        (0.45, 0.57),
        (0.5, 0.52),
    ];
    for s in bolt.windows(2) {
        beam(
            p,
            at(r, s[0].0, s[0].1),
            at(r, s[1].0, s[1].1),
            Color32::from_rgb(0xd8, 0xf0, 0xff),
            1.0,
        );
    }
    for (x, y, rad, col) in orbs {
        let o = at(r, x, y);
        let rad = rad * r.height();
        p.circle_filled(o, rad * 1.25, add(col, 0.08));
        p.circle_stroke(o, rad, Stroke::new(3.5, add(col, 0.2)));
        p.circle_stroke(o, rad, Stroke::new(1.2, col));
        for radii in [vec2(rad, rad * 0.34), vec2(rad * 0.4, rad)] {
            p.add(egui::Shape::ellipse_stroke(
                o,
                radii,
                Stroke::new(1.0, add(col, 0.75)),
            ));
        }
        p.circle_filled(o, 1.6, add(col, 0.9));
        // its reflection on the ground
        p.add(egui::Shape::ellipse_filled(
            at(r, x, 0.88),
            vec2(rad * 0.9, 2.5),
            add(col, 0.18),
        ));
    }
}

// ---------------------------------------------------------------- rig

fn rig(panel: &mut Panel, ui: &mut Ui, style: &str, diagram_h: f32) {
    let on = applies(style, LAYOUT);
    crate::rig::editor(panel, ui, on, unused_note(style, LAYOUT), diagram_h);
}

// ---------------------------------------------------------------- quality

fn quality(panel: &mut Panel, ui: &mut Ui, style: &str) {
    let cur = panel.settings.str_at(QUALITY);
    let on = applies(style, QUALITY);
    ui.horizontal(|ui| {
        for c in QUALITIES {
            if crt_radio(ui, c.value == cur, c.label)
                .on_hover_text(format!("show.quality = \"{}\"\n{}", c.value, c.blurb))
                .clicked()
                && c.value != cur
            {
                choose(panel, QUALITY, c.value);
            }
            ui.add_space(4.0);
        }
    });
    ui.add_space(2.0);
    crt_wrapped(
        ui,
        QUALITY_HINT,
        if on { DIM } else { FAINT.gamma_multiply(2.0) },
        16.0,
    );
    if !on {
        crt_label_sized(ui, unused_note(style, QUALITY), AMBER, 16.0);
    } else if cur == "auto"
        && panel.status.running
        && let Some(t) = panel.stage_tier.clone()
    {
        let line = leader_line("NOW RUNNING", &t.to_uppercase(), chars(ui, SZ));
        crt_label_sized(ui, &line, GREEN, SZ)
            .on_hover_text("The tier the visualiser's auto quality picked (from its status line)");
    }
}

// ---------------------------------------------------------------- look

fn chars(ui: &Ui, size: f32) -> usize {
    (ui.available_width() / char_width(ui, size)).floor() as usize
}

/// A look slider's `> LABEL ... 100 %` line and meter. Dimmed when not `used`.
fn slider(panel: &mut Panel, ui: &mut Ui, lk: Look, used: bool, tip_extra: &str) {
    let cur = panel.settings.f64_at(lk.key);
    let marker = if panel.settings.is_overridden(lk.key) {
        "*"
    } else {
        ""
    };
    let line = leader_line(
        &format!("{}{marker}", lk.label),
        &format!("{:.0} %", cur * 100.0),
        chars(ui, SZ),
    );
    let help = panel
        .settings
        .setting(lk.key)
        .map(|s| s.help.clone())
        .unwrap_or_default();
    let tip = format!("{}\n{help}{tip_extra}", lk.key);
    crt_label_sized(ui, &line, if used { GREEN } else { DIM }, SZ).on_hover_text(&tip);
    let mut frac = lk.frac(panel.settings.as_ref());
    let w = ui.available_width();
    let changed = ui
        .scope(|ui| {
            if !used {
                ui.multiply_opacity(0.45);
            }
            meter_slider(ui, &mut frac, w, 24, lk.steps())
                .on_hover_text(&tip)
                .changed()
        })
        .inner;
    if changed {
        let r = panel.apply(lk.key, lk.value_at(frac));
        err(panel, r);
    }
}

fn look(panel: &mut Panel, ui: &mut Ui, style: &str) {
    let edge_mode = panel.settings.str_at("display.mode") == "edge";
    if style == "oscilliscape" {
        // Six sliders: the hints go in the tooltips so they all fit.
        for lk in SCAPE_LOOKS {
            slider(panel, ui, lk, true, &format!("\n{}", lk.hint));
        }
        ui.add_space(2.0);
        if edge_mode {
            slider(panel, ui, LOOKS[3], true, "");
        } else {
            crt_wrapped(
                ui,
                "The light show's energy and fog settings are not used by Oscilliscape.",
                AMBER,
                16.0,
            );
        }
        tuning_link(panel, ui, "Scape tuning >", "show.scape");
        return;
    }
    for lk in LOOKS {
        let used = applies(style, lk.key) && (lk.key != EDGE_INTENSITY || edge_mode);
        slider(panel, ui, lk, used, "");
        let note = unused_note(style, lk.key);
        if lk.key == EDGE_INTENSITY {
            let txt = if edge_mode {
                format!("! {EDGE_NOTE} Edge mode is on.")
            } else {
                format!("! {EDGE_NOTE} Not in edge mode now.")
            };
            crt_wrapped(ui, &txt, AMBER, 16.0);
        } else if !note.is_empty() {
            crt_label_sized(ui, note, AMBER, 16.0);
        } else {
            crt_wrapped(ui, lk.hint, DIM, 16.0);
        }
        ui.add_space(4.0);
    }
    tuning_link(panel, ui, "Desk tuning >", "show.desk");
}

/// A button to the style's section of the Advanced tab, if there is room for it.
fn tuning_link(panel: &mut Panel, ui: &mut Ui, label: &str, section: &str) {
    if ui.available_height() > 30.0 {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            if crt_button(ui, label, GREEN)
                .on_hover_text(format!("Advanced tab: [{section}]"))
                .clicked()
            {
                panel.tab = crate::app::Tab::Advanced;
                panel.section = section.into();
                panel.search.clear();
            }
            ui.add_space(6.0);
            crt_label_sized(ui, "more: Advanced > show", FAINT.gamma_multiply(2.6), 16.0);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{MockHost, MockStore};

    fn panel() -> Panel {
        Panel::new(Box::new(MockStore::new()), Box::new(MockHost::default()))
    }

    #[test]
    fn options_match_the_shipped_defaults_and_the_schema() {
        let m = MockStore::new();
        assert_eq!(m.str_at(STYLE), STYLES[0].value);
        assert_eq!(m.str_at(LAYOUT), "club");
        assert_eq!(m.str_at(QUALITY), QUALITIES[0].value);
        for lk in LOOKS.into_iter().chain(SCAPE_LOOKS) {
            assert!(m.setting(lk.key).is_some(), "{}", lk.key);
            let d = m.f64_at(lk.key);
            assert!((lk.range.0..=lk.range.1).contains(&d), "{}", lk.key);
            // The default sits exactly on a slider step.
            assert_eq!(lk.clamp(d), d, "{}", lk.key);
        }
    }

    #[test]
    fn style_radio_round_trips() {
        let mut p = panel();
        for c in STYLES {
            choose(&mut p, STYLE, c.value);
            assert_eq!(p.settings().str_at(STYLE), c.value);
            assert_eq!(p.simple_error, None);
            // And through the real config: the store accepted it, so it deserialises.
            assert_eq!(p.settings().get(STYLE), Some(Value::String(c.value.into())));
        }
        choose(&mut p, STYLE, "stage");
        assert!(!p.settings().is_overridden(STYLE));
        // Unknown values are refused and change nothing.
        choose(&mut p, STYLE, "lasers");
        assert!(p.simple_error.is_some());
        assert_eq!(p.settings().str_at(STYLE), "stage");
        let mut m = MockStore::new();
        assert!(set_choice(&mut m, STYLE, "hybrid").is_ok());
        assert!(set_choice(&mut m, STYLE, "Hybrid").is_err());
        assert!(set_choice(&mut m, "show.fog", "stage").is_err());
    }

    #[test]
    fn choices_map_to_their_keys() {
        let mut p = panel();
        for (key, opts) in [(LAYOUT, &LAYOUTS[..]), (QUALITY, &QUALITIES[..])] {
            for c in opts {
                choose(&mut p, key, c.value);
                assert_eq!(p.settings().get(key), Some(Value::String(c.value.into())));
            }
        }
        // Each choice touches only its own key.
        let mut p = panel();
        choose(&mut p, LAYOUT, "arena");
        choose(&mut p, QUALITY, "medium");
        choose(&mut p, STYLE, "scope");
        let m = p.settings();
        let changed: Vec<&str> = m
            .schema()
            .iter()
            .filter(|s| m.is_overridden(&s.path))
            .map(|s| s.path.as_str())
            .collect();
        assert_eq!(changed, [STYLE, LAYOUT, QUALITY]);
    }

    #[test]
    fn look_sliders_map_to_keys_and_clamp() {
        let mut p = panel();
        for lk in LOOKS.into_iter().chain(SCAPE_LOOKS) {
            p.apply(lk.key, lk.value_at(0.0)).unwrap();
            assert_eq!(p.settings().f64_at(lk.key), lk.range.0, "{}", lk.key);
            p.apply(lk.key, lk.value_at(1.0)).unwrap();
            assert_eq!(p.settings().f64_at(lk.key), lk.range.1, "{}", lk.key);
            // Out-of-range and garbage positions clamp.
            assert_eq!(lk.value_at(7.0), Value::Float(lk.range.1));
            assert_eq!(lk.value_at(-3.0), Value::Float(lk.range.0));
            assert_eq!(lk.value_at(f32::NAN), Value::Float(lk.range.0));
            assert_eq!(lk.clamp(99.0), lk.range.1);
            assert_eq!(lk.clamp(-1.0), lk.range.0);
            assert_eq!(lk.clamp(f64::INFINITY), lk.range.1);
            assert_eq!(lk.clamp(f64::NAN), lk.range.0);
            // Round trip at every step.
            for i in 0..=lk.steps() {
                let x = i as f32 / lk.steps() as f32;
                p.apply(lk.key, lk.value_at(x)).unwrap();
                assert!((lk.frac(p.settings()) - x).abs() < 1e-4, "{} {x}", lk.key);
            }
        }
        // Specific values.
        let mv = LOOKS[0];
        assert_eq!(mv.value_at(0.5), Value::Float(0.75));
        let fog = LOOKS[2];
        assert_eq!(fog.key, FOG);
        assert_eq!(fog.clamp(0.33), 0.35);
        // The store refuses what the slider never writes.
        assert!(p.apply(FOG, Value::Float(1.5)).is_err());
        assert!(p.apply(MOVEMENT, Value::Float(-0.1)).is_err());
    }

    #[test]
    fn which_controls_each_style_uses() {
        for k in [LAYOUT, MOVEMENT, ENERGY, FOG, QUALITY, EDGE_INTENSITY] {
            assert!(applies("stage", k), "{k}");
            assert!(applies("hybrid", k), "{k}");
            assert!(!applies("classic", k), "{k}");
        }
        assert!(!applies("scope", FOG));
        assert!(!applies("scope", QUALITY));
        assert!(applies("scope", MOVEMENT));
        assert!(unused_note("classic", FOG).contains("Classic"));
        assert!(unused_note("scope", FOG).contains("Scope"));
        assert_eq!(unused_note("stage", FOG), "");
        assert_eq!(LOOKS[3].key, EDGE_INTENSITY);
        assert!(applies("oscilliscape", EDGE_INTENSITY));
        for k in [LAYOUT, MOVEMENT, ENERGY, FOG, QUALITY] {
            assert!(!applies("oscilliscape", k), "{k}");
            assert!(
                unused_note("oscilliscape", k).contains("Oscilliscape"),
                "{k}"
            );
        }
        assert!(applies("oscilliscape", STYLE));
        for lk in SCAPE_LOOKS {
            assert!(applies("oscilliscape", lk.key), "{}", lk.key);
            assert_eq!(unused_note("oscilliscape", lk.key), "");
            for st in &STYLES[..4] {
                assert!(!applies(st.value, lk.key), "{} {}", st.value, lk.key);
            }
        }
    }

    #[test]
    fn style_cards_fit_the_narrowest_window() {
        // The card width at the 820 px minimum window width, rounded down.
        const CARD: f32 = 148.0;
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for (i, c) in STYLES.iter().enumerate() {
                for (text, size, width) in [
                    (card_label(i, c), 20.0, CARD - 33.0),
                    (c.blurb.to_string(), 17.0, CARD - 14.0),
                ] {
                    let font = fit_font(ui.painter(), &text, size, width);
                    // Shrunk at most a little, so it stays readable.
                    assert!(font.size >= size * 0.75, "{text} {}", font.size);
                    let g = ui.painter().layout_no_wrap(text.clone(), font, GREEN);
                    assert!(g.size().x <= width, "{text}");
                }
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn tier_from_the_status_line() {
        assert_eq!(
            reported_tier("stage light: Medium quality").as_deref(),
            Some("Medium")
        );
        assert_eq!(
            reported_tier("[visualiser] stage light: High quality").as_deref(),
            Some("High")
        );
        assert_eq!(reported_tier("capturing Speakers @ 48 kHz"), None);
        assert_eq!(reported_tier("stage light: Ultra quality"), None);
    }

    #[test]
    fn layouts_have_fixtures() {
        // Each layout choice is a rig preset with lights, growing Minimal < Club < Arena.
        let totals: Vec<usize> = LAYOUTS
            .iter()
            .map(|c| {
                let l = crate::rig::PRESETS
                    .into_iter()
                    .find(|l| crate::rig::preset_name(*l).0 == c.value)
                    .unwrap();
                osc_core::config::RigPlacement::preset(l).total()
            })
            .collect();
        assert!(totals[0] > 0);
        assert!(totals[0] < totals[1] && totals[1] < totals[2]);
    }
}
