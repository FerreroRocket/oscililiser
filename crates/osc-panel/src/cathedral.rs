//! Phase 16: the Cathedral tab. Start / stop the second app, its `[cathedral]` settings, and a floor plan
//! of the church with every alcove lamp as a clickable light.
//!
//! Select lamps (click, shift/ctrl-click, drag a box, or the quick picks), then give them a colour.
//! `cathedral.alcove_colors` holds one `"#rrggbb"` per lamp (`""` = the theme's), or `[]` when all are
//! the theme's.

use crate::app::Panel;
use crate::backend::{Settings, SettingsExt};
use crate::theme::*;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use osc_cathedral::plan::{self, Alcove, AlcoveKind};
use osc_core::cathedral::NUM_ALCOVES;
use toml::Value;

/// Settings key of the lamps.
pub const COLORS: &str = "cathedral.alcove_colors";
/// Settings key of the worlds.
pub const WORLDS: &str = "cathedral.worlds";
/// Settings key of the reactive environments.
pub const REACTIVE: &str = "cathedral.reactive_world";
/// NVIDIA DLSS upscaling.
pub const DLSS: &str = "cathedral.dlss";

/// Stereoscopic 3D.
pub const STEREO: &str = "cathedral.stereo";

/// Text size of the compact rows.
const SZ: f32 = 17.0;

/// `(value, label, tooltip)`.
type Choice = (&'static str, &'static str, &'static str);

pub const THEMES: [Choice; 7] = [
    ("auto", "Auto", "changes with the music's sections"),
    ("glacier", "Glacier", "teal and deep blue"),
    ("ember", "Ember", "molten gold and red"),
    ("prism", "Prism", "every colour of stained glass"),
    ("neon", "Neon", "magenta and cyan"),
    ("aurora", "Aurora", "teal aurora over warm gold"),
    ("acid", "Acid", "acid green and violet"),
];

pub const LOOKS: [Choice; 2] = [
    ("new", "New", "the new materials and lighting"),
    ("classic", "Classic", "the church as it looked in 0.5"),
];

pub const QUALITIES: [Choice; 4] = [
    ("auto", "Auto", "picked from the graphics card"),
    ("low", "Low", "integrated graphics"),
    ("medium", "Medium", "laptop graphics"),
    ("high", "High", "desktop graphics (RTX 4060 Ti)"),
];

pub const STEREO_MODES: [Choice; 5] = [
    ("off", "Off", "one picture"),
    (
        "cross_eye",
        "Cross-eye",
        "side by side, not squeezed: cross your eyes until the two pictures become one",
    ),
    (
        "parallel",
        "Parallel view",
        "side by side, not squeezed: relax your eyes as if looking far away, or use a viewer",
    ),
    (
        "side_by_side",
        "Projector: side by side",
        "squeezed to half the width: set the 3D projector or TV to side by side",
    ),
    (
        "top_bottom",
        "Projector: top-bottom",
        "squeezed to half the height: set the 3D projector or TV to top and bottom",
    ),
];

/// The worlds that can be ticked (the night sky is what's left without any).
pub const WORLD_CHOICES: [Choice; 5] = [
    ("nebula", "Nebula", "a vast nebula with dancing scope orbs"),
    ("koi", "Koi", "a giant cyber koi under a crimson moon"),
    ("aurora", "Aurora", "golden plains under teal aurora"),
    (
        "undercity",
        "Undercity",
        "a smugglers' town inside a giant skull",
    ),
    ("armada", "Armada", "dawn clouds crossed by streaking ships"),
];

/// Colours offered for lamps.
pub const SWATCHES: [(&str, [u8; 3]); 9] = [
    ("red", [0xff, 0x2a, 0x2a]),
    ("orange", [0xff, 0x8a, 0x1e]),
    ("gold", [0xff, 0xc8, 0x3c]),
    ("green", [0x2d, 0xff, 0x6e]),
    ("cyan", [0x22, 0xe6, 0xff]),
    ("blue", [0x2a, 0x5c, 0xff]),
    ("violet", [0x8a, 0x3c, 0xff]),
    ("magenta", [0xff, 0x2f, 0xd0]),
    ("white", [0xff, 0xff, 0xff]),
];

/// The tab's own state (not saved).
pub struct CathedralUi {
    /// Selected lamps.
    pub selected: [bool; NUM_ALCOVES],
    /// The custom colour being mixed (sRGB).
    pub custom: [u8; 3],
    /// Where a drag over the plan began.
    drag: Option<Pos2>,
}

impl Default for CathedralUi {
    fn default() -> Self {
        CathedralUi {
            selected: [false; NUM_ALCOVES],
            custom: [0x40, 0x80, 0xff],
            drag: None,
        }
    }
}

// ------------------------------------------------------------------------------------- model

/// `"#rrggbb"` → sRGB.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn strings(s: &dyn Settings, key: &str) -> Vec<String> {
    match s.get(key) {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn array(v: Vec<String>) -> Value {
    Value::Array(v.into_iter().map(Value::String).collect())
}

/// One entry per lamp (`""` = the theme's).
pub fn lamp_colors(s: &dyn Settings) -> Vec<String> {
    let mut v = strings(s, COLORS);
    v.resize(NUM_ALCOVES, String::new());
    v
}

/// The value to store after giving the `selected` lamps `color` (`None` = the theme's): 36 strings, or
/// none at all when every lamp is the theme's.
pub fn painted(
    mut lamps: Vec<String>,
    selected: &[bool; NUM_ALCOVES],
    color: Option<[u8; 3]>,
) -> Vec<String> {
    lamps.resize(NUM_ALCOVES, String::new());
    for (l, _) in lamps.iter_mut().zip(selected).filter(|(_, s)| **s) {
        *l = color.map(hex).unwrap_or_default();
    }
    if lamps.iter().all(String::is_empty) {
        lamps.clear();
    }
    lamps
}

/// Give the selected lamps a colour and save.
pub fn paint(panel: &mut Panel, color: Option<[u8; 3]>) {
    if !panel.cathedral.selected.contains(&true) {
        panel.simple_error = Some("pick lamps on the plan first".into());
        return;
    }
    let v = painted(
        lamp_colors(panel.settings.as_ref()),
        &panel.cathedral.selected,
        color,
    );
    let r = panel.apply(COLORS, array(v));
    err(panel, r);
}

/// The quick picks over the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    All,
    Left,
    Right,
    Chapels,
    Triforium,
    Apse,
    /// Every other lamp of what is selected (or of all), along the church.
    Alternate,
    None,
}

pub const PICKS: [(Pick, &str, &str); 8] = [
    (Pick::All, "All", "every lamp"),
    (Pick::Left, "Left", "the left-hand side"),
    (Pick::Right, "Right", "the right-hand side"),
    (Pick::Chapels, "Chapels", "side chapels and transept ends"),
    (Pick::Triforium, "Trif.", "the upper gallery (triforium)"),
    (Pick::Apse, "Apse", "choir, apse and altar"),
    (
        Pick::Alternate,
        "Alt.",
        "every other lamp of the selection (or of all): colour them, pick the rest, colour those",
    ),
    (Pick::None, "None", "clear the selection"),
];

pub fn pick(selected: &mut [bool; NUM_ALCOVES], what: Pick) {
    let alcoves = plan::alcoves();
    let any = selected.contains(&true);
    if what == Pick::Alternate {
        let mut n = [0u32; 3];
        for a in &alcoves {
            if any && !selected[a.index] {
                continue;
            }
            // Count along each side (and each storey) separately, so both sides alternate alike.
            let row = match (a.kind, a.side) {
                (AlcoveKind::Triforium, _) => 2,
                (_, s) => usize::from(s > 0),
            };
            selected[a.index] = n[row] % 2 == 0;
            n[row] += 1;
        }
        return;
    }
    for a in &alcoves {
        selected[a.index] = match what {
            Pick::All => true,
            Pick::Left => a.side < 0,
            Pick::Right => a.side > 0,
            Pick::Chapels => matches!(a.kind, AlcoveKind::Chapel | AlcoveKind::Transept),
            Pick::Triforium => a.kind == AlcoveKind::Triforium,
            Pick::Apse => matches!(
                a.kind,
                AlcoveKind::Choir | AlcoveKind::Apse | AlcoveKind::Altar
            ),
            Pick::None | Pick::Alternate => false,
        };
    }
}

/// How a theme lamp is drawn on the plan (the show picks its own shades as the music goes).
pub fn theme_color(theme: &str, index: usize) -> Color32 {
    let pair = |a: [u8; 3], b: [u8; 3]| if index % 2 == 0 { a } else { b };
    let [r, g, b] = match theme {
        "ember" => pair([0xff, 0x9a, 0x28], [0xd8, 0x2c, 0x18]),
        "prism" => SWATCHES[(index * 5) % 8].1,
        "neon" => pair([0xff, 0x2f, 0xd0], [0x22, 0xe6, 0xff]),
        "aurora" => pair([0x20, 0xd0, 0xa8], [0xff, 0xb8, 0x40]),
        "acid" => pair([0x9c, 0xff, 0x20], [0x8a, 0x3c, 0xff]),
        "glacier" => pair([0x20, 0xc8, 0xe0], [0x20, 0x60, 0xd0]),
        _ => [0x30, 0x90, 0xe8],
    };
    Color32::from_rgb(r, g, b)
}

fn lamp_name(a: &Alcove) -> String {
    let side = match a.side {
        -1 => "left ",
        1 => "right ",
        _ => "",
    };
    let kind = match a.kind {
        AlcoveKind::Chapel => "chapel",
        AlcoveKind::Choir => "choir chapel",
        AlcoveKind::Apse => "apse niche",
        AlcoveKind::Transept => "transept end",
        AlcoveKind::Triforium => "triforium",
        AlcoveKind::Altar => "altar",
    };
    format!("lamp {} · {side}{kind}", a.index + 1)
}

fn err(panel: &mut Panel, r: Result<(), String>) {
    match r {
        Ok(()) => panel.simple_error = None,
        Err(e) => panel.simple_error = Some(e),
    }
}

// ------------------------------------------------------------------------------------- layout

pub fn ui(panel: &mut Panel, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let head = Rect::from_min_size(area.min, vec2(area.width(), 36.0));
    let help = Rect::from_min_max(pos2(area.left(), area.bottom() - 36.0), area.max);
    let body = Rect::from_min_max(
        pos2(area.left(), head.bottom() + 2.0),
        pos2(area.right(), help.top() - 1.0),
    );
    header(panel, ui, head);

    let gap = 10.0;
    let right_w = (body.width() * 0.39).max(300.0).floor();
    let left = Rect::from_min_max(body.min, pos2(body.right() - right_w - gap, body.bottom()));
    let right = Rect::from_min_max(pos2(left.right() + gap, body.top()), body.max);
    let worlds_h = 156.0;

    let mut a = column(ui, left.with_max_y(left.bottom() - worlds_h));
    group_box(
        &mut a,
        "ALCOVE LAMPS  (click or drag, then pick a colour)",
        |ui| {
            crt_pane(ui, 0.0, |ui| lamps(panel, ui));
            palette(panel, ui);
        },
    );
    let mut w = column(ui, left.with_min_y(left.bottom() - worlds_h));
    group_box(
        &mut w,
        "WORLDS OUTSIDE  (in the order they come round)",
        |ui| crt_pane(ui, 0.0, |ui| worlds(panel, ui)),
    );

    let mut r = column(ui, right);
    group_box(&mut r, "THE SHOW", |ui| {
        crt_pane(ui, 0.0, |ui| show_settings(panel, ui))
    });
    group_box(&mut r, "VIEW & PICTURE", |ui| {
        let h = ui.available_height() - 10.0;
        crt_pane(ui, h, |ui| {
            // All of it fits the usual window; a smaller one scrolls.
            egui::ScrollArea::vertical()
                .id_salt("view")
                .auto_shrink([false, false])
                .show(ui, |ui| view_settings(panel, ui));
        })
    });
    keys(ui, help);
}

fn column(ui: &mut Ui, rect: Rect) -> Ui {
    ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    )
}

/// The big start / stop button and the Cathedral's status line.
fn header(panel: &mut Panel, ui: &mut Ui, rect: Rect) {
    let mut c = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let running = panel.cathedral_status.running;
    let size = vec2(230.0, 36.0);
    let (icon, label, tip) = if running {
        (Icon::Stop, "STOP THE CATHEDRAL", "Close the Cathedral")
    } else {
        (
            Icon::Play,
            "ENTER THE CATHEDRAL",
            "Start it in its own window (stops the visualiser).\n\
             It flashes: the SAFETY settings on the Simple tab apply here too.",
        )
    };
    if win_icon_button(&mut c, icon, label, size, true)
        .on_hover_text(tip)
        .clicked()
    {
        if running {
            panel.cathedral_stop();
        } else {
            panel.cathedral_start();
        }
    }
    c.add_space(6.0);
    let line = Rect::from_min_max(
        pos2(c.cursor().left(), rect.top() + 3.0),
        pos2(rect.right() - 1.0, rect.bottom() - 3.0),
    );
    let p = c.painter().clone();
    p.rect_filled(line, 0.0, CRT_BG);
    let msg = &panel.cathedral_status.message;
    let (text, color) = match &panel.simple_error {
        Some(e) => (format!("ERR {e}"), RED),
        None if running => (format!("RUN> {msg}"), GREEN),
        None if msg.is_empty() => ("IDLE> walk in, and let the music light it".into(), AMBER),
        None => (format!("IDLE> {msg}"), AMBER),
    };
    let clipped = p.with_clip_rect(line.shrink(3.0));
    glow_text(
        &clipped,
        pos2(line.left() + 8.0, line.center().y),
        egui::Align2::LEFT_CENTER,
        &text,
        crt(CRT_SIZE),
        color,
    );
    crt_overlay(&p, line);
    bevel_sunken(&p, line);
}

/// A short key help along the bottom.
fn keys(ui: &mut Ui, rect: Rect) {
    let p = ui.painter();
    p.rect_filled(rect.shrink(2.0), 0.0, CRT_BG);
    let clip = p.with_clip_rect(rect.shrink(3.0));
    for (i, line) in KEY_HELP.iter().enumerate() {
        glow_text(
            &clip,
            pos2(rect.left() + 10.0, rect.top() + 3.0 + i as f32 * 15.0),
            egui::Align2::LEFT_TOP,
            line,
            crt(16.0),
            DIM,
        );
    }
    crt_overlay(p, rect.shrink(2.0));
    bevel_sunken(p, rect);
}

pub const KEY_HELP: [&str; 2] = [
    "CLICK look · ESC release/quit · WASD walk · SPACE up · CTRL/C down · SHIFT run · V fly · G look · U DLSS",
    "T tour · 1-6 world · B break · N skeleton · L strobe · R reactive · X 3D · F11 full screen · F1 panel · F3 fps · H help",
];

// ------------------------------------------------------------------------------------- lamps

/// Small inline button for the quick picks.
fn chip(ui: &mut Ui, label: &str) -> egui::Response {
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), crt(SZ), GREEN);
    let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(8.0, 2.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 0.0, GREEN);
        p.galley_with_override_text_color(rect.min + vec2(4.0, 1.0), g, CRT_BG);
    } else {
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, FAINT.gamma_multiply(2.0)),
            egui::StrokeKind::Inside,
        );
        p.galley(rect.min + vec2(4.0, 1.0), g, GREEN);
    }
    resp
}

fn lamps(panel: &mut Panel, ui: &mut Ui) {
    // What's left of the column after the quick picks and the palette under the screen.
    let h = (ui.available_height() - 58.0).clamp(150.0, 330.0);
    floor_plan(panel, ui, h);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (what, label, tip) in PICKS {
            if chip(ui, label).on_hover_text(tip).clicked() {
                pick(&mut panel.cathedral.selected, what);
                panel.simple_error = None;
            }
        }
    });
}

/// The colours, like a paint program's: on the grey chrome, so they show true.
fn palette(panel: &mut Panel, ui: &mut Ui) {
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (name, rgb) in SWATCHES {
            let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(rect, 0.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            bevel_sunken(p, rect);
            if resp.on_hover_text(name).clicked() {
                paint(panel, Some(rgb));
            }
        }
        ui.add_space(5.0);
        let r = ui.color_edit_button_srgb(&mut panel.cathedral.custom);
        if r.on_hover_text("mix your own colour").changed() {
            paint(panel, Some(panel.cathedral.custom));
        }
        ui.add_space(5.0);
        if win_button(ui, "Theme colour", vec2(96.0, 22.0), true)
            .on_hover_text("give the selected lamps back to the theme")
            .clicked()
        {
            paint(panel, None);
        }
    });
}

/// Metres shown around the church.
const PLAN_WEST: f32 = 3.0;
const PLAN_LENGTH: f32 = 84.0;
const PLAN_WIDTH: f32 = 42.0;

/// Plan metres (x, z) → screen: the west door on the left, the altar on the right, −X (left) at the top.
struct PlanView {
    origin: Pos2,
    scale: f32,
}

impl PlanView {
    fn new(rect: Rect) -> PlanView {
        let scale = (rect.width() / PLAN_LENGTH).min(rect.height() / PLAN_WIDTH);
        PlanView {
            origin: pos2(
                rect.center().x - PLAN_LENGTH * scale / 2.0 + PLAN_WEST * scale,
                rect.center().y,
            ),
            scale,
        }
    }

    fn at(&self, x: f32, z: f32) -> Pos2 {
        self.origin + vec2(-z, x) * self.scale
    }
}

/// The walls, as polylines in (x, z).
fn walls() -> Vec<Vec<(f32, f32)>> {
    let mut lines = Vec::new();
    for s in [-1.0f32, 1.0] {
        let mut l = vec![(0.0, 0.0), (s * plan::AISLE_WALL, 0.0)];
        for b in 0..plan::NAVE_BAYS {
            let z0 = -(b as f32) * plan::BAY;
            let z1 = z0 - plan::BAY;
            l.extend([
                (s * plan::AISLE_WALL, z0 - 0.8),
                (s * plan::CHAPEL_BACK, z0 - 1.8),
                (s * plan::CHAPEL_BACK, z1 + 1.8),
                (s * plan::AISLE_WALL, z1 + 0.8),
            ]);
        }
        l.extend([
            (s * plan::AISLE_WALL, plan::CROSSING_Z0),
            (s * plan::TRANSEPT_END, plan::CROSSING_Z0),
            (s * plan::TRANSEPT_END, plan::CROSSING_Z1),
            (s * 12.5, plan::CROSSING_Z1),
            (s * 12.5, plan::APSE_Z + 1.0),
        ]);
        // The apse: five sides round its centre.
        for i in 0..=2 {
            let a = (90.0 - 36.0 * i as f32).to_radians();
            let r = plan::APSE_R + 3.0;
            l.push((s * r * a.sin(), plan::APSE_Z - r * a.cos()));
        }
        l.push((
            0.0,
            plan::APSE_Z - (plan::APSE_R + 3.0) * 18f32.to_radians().cos(),
        ));
        lines.push(l);
    }
    lines
}

fn draw_church(p: &egui::Painter, v: &PlanView) {
    let wall = Stroke::new(1.0, DIM.gamma_multiply(0.8));
    for l in walls() {
        p.add(egui::Shape::line(
            l.iter().map(|&(x, z)| v.at(x, z)).collect(),
            wall,
        ));
    }
    let pier = |x: f32, z: f32| {
        p.rect_filled(
            Rect::from_center_size(v.at(x, z), vec2(1.1, 1.1) * v.scale),
            0.0,
            DIM.gamma_multiply(0.8),
        );
    };
    for s in [-1.0f32, 1.0] {
        for b in 0..=plan::NAVE_BAYS {
            pier(s * plan::NAVE_HALF, -(b as f32) * plan::BAY);
        }
        for b in 0..=plan::CHOIR_BAYS {
            pier(
                s * plan::NAVE_HALF,
                plan::CROSSING_Z1 - b as f32 * plan::BAY,
            );
        }
    }
    // The altar's canopy.
    let c = v.at(0.0, plan::ALTAR_Z);
    let r = 2.6 * v.scale;
    p.add(egui::Shape::closed_line(
        vec![
            c + vec2(-r, 0.0),
            c + vec2(0.0, -r),
            c + vec2(r, 0.0),
            c + vec2(0.0, r),
        ],
        wall,
    ));
    let text = |x: f32, z: f32, a: egui::Align2, s: &str| {
        p.text(v.at(x, z), a, s, crt(16.0), DIM);
    };
    text(0.0, -1.0, egui::Align2::LEFT_CENTER, "DOOR");
    text(0.0, -49.0, egui::Align2::CENTER_CENTER, "ALTAR >");
}

fn floor_plan(panel: &mut Panel, ui: &mut Ui, height: f32) {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(rect);
    let view = PlanView::new(rect);
    draw_church(&p, &view);

    let alcoves = plan::alcoves();
    let at: Vec<Pos2> = alcoves
        .iter()
        .map(|a| view.at(a.lamp[0], a.lamp[2]))
        .collect();
    let radius = |a: &Alcove| {
        let r = (view.scale * 1.7).clamp(5.0, 11.0);
        if a.kind == AlcoveKind::Triforium {
            r * 0.68
        } else {
            r
        }
    };
    let under = |q: Pos2| {
        alcoves
            .iter()
            .map(|a| (a.index, at[a.index].distance(q) - radius(a)))
            .filter(|(_, d)| *d <= 4.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    let extend = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl);

    // Click: one lamp (shift/ctrl adds or removes). Drag: everything in the box.
    if resp.drag_started() {
        panel.cathedral.drag = ui.input(|i| i.pointer.press_origin());
    }
    let band = panel
        .cathedral
        .drag
        .zip(resp.interact_pointer_pos())
        .map(|(a, b)| Rect::from_two_pos(a, b));
    if resp.drag_stopped() {
        if let Some(band) = band {
            for (s, &c) in panel.cathedral.selected.iter_mut().zip(&at) {
                *s = band.contains(c) || (extend && *s);
            }
        }
        panel.cathedral.drag = None;
        panel.simple_error = None;
    } else if resp.clicked()
        && let Some(q) = resp.interact_pointer_pos()
    {
        let hit = under(q);
        let sel = &mut panel.cathedral.selected;
        match hit {
            Some(i) if extend => sel[i] = !sel[i],
            Some(i) => {
                *sel = [false; NUM_ALCOVES];
                sel[i] = true;
            }
            None => *sel = [false; NUM_ALCOVES],
        }
        panel.simple_error = None;
    }

    let colors = lamp_colors(panel.settings.as_ref());
    let theme = panel.settings.str_at("cathedral.theme");
    let hover = resp.hover_pos().and_then(under);
    for a in &alcoves {
        let (i, c, r) = (a.index, at[a.index], radius(a));
        match parse_hex(&colors[i]) {
            Some([red, g, b]) => {
                let col = Color32::from_rgb(red, g, b);
                p.circle_filled(c, r + 3.0, col.gamma_multiply(0.22));
                p.circle_filled(c, r, col);
            }
            // A theme lamp: a ring with a dim heart.
            None => {
                let col = theme_color(&theme, i);
                p.circle_filled(c, r, col.gamma_multiply(0.3));
                p.circle_stroke(c, r - 0.5, Stroke::new(1.5, col));
            }
        }
        let picked = panel.cathedral.selected[i] || band.is_some_and(|b| b.contains(c));
        if picked {
            p.circle_stroke(c, r + 2.5, Stroke::new(2.0, Color32::WHITE));
        } else if hover == Some(i) {
            p.circle_stroke(c, r + 2.0, Stroke::new(1.0, GREEN_HOT));
        }
    }
    if let Some(b) = band {
        p.rect_stroke(
            b,
            0.0,
            Stroke::new(1.0, GREEN_HOT),
            egui::StrokeKind::Inside,
        );
    }
    let n = panel.cathedral.selected.iter().filter(|s| **s).count();
    if n > 0 {
        p.text(
            rect.right_top() + vec2(-2.0, 0.0),
            egui::Align2::RIGHT_TOP,
            format!("{n} picked"),
            crt(16.0),
            GREEN_HOT,
        );
    }
    if let Some(i) = hover {
        let colour = if colors[i].is_empty() {
            "theme colour"
        } else {
            &colors[i]
        };
        resp.on_hover_text_at_pointer(format!("{}\n{colour}", lamp_name(&alcoves[i])));
    }
}

// ------------------------------------------------------------------------------------- settings

fn worlds(panel: &mut Panel, ui: &mut Ui) {
    let list = strings(panel.settings.as_ref(), WORLDS);
    for row in WORLD_CHOICES.chunks(3) {
        ui.horizontal(|ui| {
            let w = ui.available_width() / 3.0;
            for &(value, label, blurb) in row {
                let order = list.iter().position(|x| x == value);
                let mut on = order.is_some();
                let text = match order {
                    Some(i) => format!("{label} #{}", i + 1),
                    None => label.to_owned(),
                };
                let left = ui.cursor().left();
                let r = crt_check(ui, &mut on, &text).on_hover_text(format!(
                    "{blurb}\n{WORLDS}: ticking adds it at the end of the round"
                ));
                if r.changed() {
                    let mut next = list.clone();
                    if on {
                        next.push(value.to_owned());
                    } else {
                        next.retain(|x| x != value);
                    }
                    let r = panel.apply(WORLDS, array(next));
                    err(panel, r);
                }
                let used = ui.cursor().left() - left;
                ui.add_space((w - used).max(0.0));
            }
        });
    }
    let mut on = panel.settings.bool_at(REACTIVE);
    if crt_check(ui, &mut on, "REACTIVE WORLDS")
        .on_hover_text(format!(
            "The landscape outside changes shape and colour and dances with the music.\n{REACTIVE}"
        ))
        .changed()
    {
        let r = panel.apply(REACTIVE, Value::Boolean(on));
        err(panel, r);
    }
    for s in LAND_SLIDERS {
        slider(panel, ui, s);
    }
}

/// How a slider shows its value.
#[derive(Clone, Copy)]
pub(crate) enum Unit {
    Percent,
    Degrees,
    Times,
    Speed,
    /// Seconds; 0 = never.
    Seconds,
    /// Frames per second; 0 = off.
    Fps,
    Grams,
}

impl Unit {
    fn text(self, v: f64) -> String {
        match self {
            Unit::Percent => format!("{:.0} %", v * 100.0),
            Unit::Degrees => format!("{v:.0} deg"),
            Unit::Times => format!("{v:.1} x"),
            Unit::Speed => format!("{v:.1} m/s"),
            Unit::Seconds if v <= 0.0 => "never".into(),
            Unit::Seconds => format!("{v:.0} s"),
            Unit::Fps if v <= 0.0 => "off".into(),
            Unit::Fps => format!("{v:.0} fps"),
            Unit::Grams => format!("{v:.0} g"),
        }
    }
}

/// `(label, key, low, high, step, unit)`.
pub(crate) type Slider = (&'static str, &'static str, f64, f64, f64, Unit);

#[rustfmt::skip]
const SHOW_SLIDERS: [Slider; 6] = [
    ("BRIGHTNESS", "cathedral.brightness", 0.2, 1.5, 0.05, Unit::Percent),
    ("PULSE", "cathedral.pulse", 0.0, 1.5, 0.05, Unit::Percent),
    ("DESTRUCTION", "cathedral.destruction", 0.0, 1.5, 0.05, Unit::Percent),
    ("SKELETON", "cathedral.skeleton", 0.0, 1.5, 0.05, Unit::Percent),
    ("MAJESTY", "cathedral.majesty", 0.0, 1.5, 0.05, Unit::Percent),
    ("SHAKE", "cathedral.shake", 0.0, 1.5, 0.05, Unit::Percent),
];

#[rustfmt::skip]
const LAND_SLIDERS: [Slider; 2] = [
    ("LAND WAVES", "cathedral.land_waves", 0.0, 2.0, 0.05, Unit::Percent),
    ("BLDG WOBBLE", "cathedral.building_wobble", 0.0, 2.0, 0.05, Unit::Percent),
];

#[rustfmt::skip]
const VIEW_SLIDERS: [Slider; 5] = [
    ("FIELD OF VIEW", "cathedral.fov_deg", 50.0, 100.0, 1.0, Unit::Degrees),
    ("MOUSE SPEED", "cathedral.mouse_sensitivity", 0.1, 5.0, 0.1, Unit::Times),
    ("WALK SPEED", "cathedral.walk_speed", 1.0, 12.0, 0.5, Unit::Speed),
    ("TOUR AFTER", "cathedral.tour_after_s", 0.0, 300.0, 5.0, Unit::Seconds),
    ("AUTO-SCALE TO", "cathedral.target_fps", 0.0, 240.0, 10.0, Unit::Fps),
];

const PAD_FPV: &str = "cathedral.controller_fpv";
const PAD_SPEED: Slider = (
    "PAD SPEED",
    "cathedral.controller_sensitivity",
    0.1,
    5.0,
    0.1,
    Unit::Times,
);
#[rustfmt::skip]
const DRONE: [Slider; 3] = [
    ("DRONE THRUST", "cathedral.drone_thrust_g", 50.0, 5000.0, 50.0, Unit::Grams),
    ("DRONE MASS", "cathedral.drone_mass_g", 25.0, 700.0, 25.0, Unit::Grams),
    ("CAMERA ANGLE", "cathedral.drone_camera_tilt_deg", 0.0, 60.0, 5.0, Unit::Degrees),
];
const DEPTH: Slider = strength("cathedral.stereo_strength");
/// The visualiser's, for the Simple tab.
pub(crate) const VISUALISER_DEPTH: Slider = strength("render.stereo_strength");

const fn strength(key: &'static str) -> Slider {
    ("3D STRENGTH", key, 0.05, 5.0, 0.05, Unit::Percent)
}

/// Width of the label and value columns of a slider row.
const LABEL_W: f32 = 100.0;
const VALUE_W: f32 = 56.0;

fn cell(ui: &mut Ui, width: f32, text: &str, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
    glow_text(
        ui.painter(),
        pos2(rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        crt(SZ),
        color,
    );
    resp
}

/// One line: label, meter, value.
pub(crate) fn slider(panel: &mut Panel, ui: &mut Ui, (label, key, lo, hi, step, unit): Slider) {
    let cur = panel.settings.f64_at(key);
    let mark = if panel.settings.is_overridden(key) {
        "*"
    } else {
        ""
    };
    let help = panel
        .settings
        .setting(key)
        .map(|s| s.help.clone())
        .unwrap_or_default();
    let tip = format!("{key}\n{help}");
    let steps = ((hi - lo) / step).round() as usize;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        cell(ui, LABEL_W, &format!("{label}{mark}"), GREEN).on_hover_text(&tip);
        let w = (ui.available_width() - VALUE_W - 6.0).max(60.0);
        // Snapped beforehand, so an off-step value from the Advanced tab isn't rewritten by looking.
        let mut frac = ((cur - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
        frac = (frac * steps as f32).round() / steps as f32;
        if meter_slider(ui, &mut frac, w, 16, steps)
            .on_hover_text(&tip)
            .changed()
        {
            let v = lo + f64::from(frac) * (hi - lo);
            let v = (v / step).round() * step;
            let r = panel.apply(key, Value::Float((v * 1e4).round() / 1e4));
            err(panel, r);
        }
        cell(ui, VALUE_W, &unit.text(cur), GREEN_HOT);
    });
}

fn combo(panel: &mut Panel, ui: &mut Ui, label: &str, key: &str, choices: &[Choice]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        cell(ui, LABEL_W, label, GREEN).on_hover_text(key);
        let width = ui.available_width() - 4.0;
        drop_down(panel, ui, key, choices, width);
    });
}

pub(crate) fn drop_down(panel: &mut Panel, ui: &mut Ui, key: &str, choices: &[Choice], width: f32) {
    let cur = panel.settings.str_at(key);
    let shown = choices
        .iter()
        .find(|c| c.0 == cur)
        .map_or(cur.clone(), |c| c.1.to_owned());
    let mut picked = None;
    egui::ComboBox::from_id_salt(key)
        .selected_text(shown)
        .width(width)
        .show_ui(ui, |ui| {
            for &(value, name, blurb) in choices {
                if ui
                    .selectable_label(value == cur, name)
                    .on_hover_text(format!("{key} = \"{value}\"\n{blurb}"))
                    .clicked()
                {
                    picked = Some(value);
                }
            }
        });
    if let Some(v) = picked.filter(|v| *v != cur) {
        let r = panel.apply(key, Value::String(v.into()));
        err(panel, r);
    }
}

fn show_settings(panel: &mut Panel, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 1.0;
    combo(panel, ui, "THEME", "cathedral.theme", &THEMES);
    for s in SHOW_SLIDERS {
        slider(panel, ui, s);
    }
}

fn view_settings(panel: &mut Panel, ui: &mut Ui) {
    // No gap between rows, to have as many as possible in sight.
    ui.spacing_mut().item_spacing.y = 0.0;
    for s in VIEW_SLIDERS {
        slider(panel, ui, s);
    }
    // Right under AUTO-SCALE TO, the last slider: the two work together. Full screen shares the row, so
    // that the box still fits the smallest window.
    ui.horizontal(|ui| {
        let mut dlss = panel.settings.bool_at(DLSS);
        if crt_check(ui, &mut dlss, "DLSS")
            .on_hover_text(format!(
                "Needs an NVIDIA RTX card. Draws fewer pixels and rebuilds the full size; AUTO-SCALE TO picks how many.\n{DLSS}"
            ))
            .changed()
        {
            let r = panel.apply(DLSS, Value::Boolean(dlss));
            err(panel, r);
        }
        ui.add_space(16.0);
        let mut full = panel.settings.bool_at("cathedral.fullscreen");
        if crt_check(ui, &mut full, "Start in full screen")
            .on_hover_text("cathedral.fullscreen (F11 toggles it while running)")
            .changed()
        {
            let r = panel.apply("cathedral.fullscreen", Value::Boolean(full));
            err(panel, r);
        }
    });
    combo(panel, ui, "3D (X)", STEREO, &STEREO_MODES);
    slider(panel, ui, DEPTH);
    // These two share a row for the same reason.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        cell(ui, LABEL_W, "LOOK, QUALITY", GREEN)
            .on_hover_text("cathedral.look, cathedral.quality");
        let width = ui.available_width() - 4.0;
        drop_down(panel, ui, "cathedral.look", &LOOKS, width * 0.5 - 6.0);
        let rest = ui.available_width() - 4.0;
        drop_down(panel, ui, "cathedral.quality", &QUALITIES, rest);
    });
    slider(panel, ui, PAD_SPEED);
    let mut fpv = panel.settings.bool_at(PAD_FPV);
    let ticked = crt_check(ui, &mut fpv, "Pad flies like an FPV drone")
        .on_hover_text(format!(
            "Off: like walking in the air. An RC radio always flies a drone.\nIts rates and the radio's channels are on the Advanced tab.\n{PAD_FPV}"
        ))
        .changed();
    if ticked {
        let r = panel.apply(PAD_FPV, Value::Boolean(fpv));
        err(panel, r);
    }
    if fpv {
        for s in DRONE {
            slider(panel, ui, s);
        }
        if ticked {
            // They have just appeared, perhaps below the edge.
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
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
    fn hex_round_trips() {
        assert_eq!(parse_hex("#ff8a1e"), Some([0xff, 0x8a, 0x1e]));
        assert_eq!(hex([0xff, 0x8a, 0x1e]), "#ff8a1e");
        for bad in ["", "ff8a1e", "#ff8a1", "#gg0000", "#+f0000"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn painting_writes_36_or_none() {
        let mut p = panel();
        // Nothing picked: nothing written, and a hint.
        paint(&mut p, Some([255, 0, 0]));
        assert!(!p.settings.is_overridden(COLORS));
        assert!(p.simple_error.is_some());
        p.cathedral.selected[3] = true;
        paint(&mut p, Some([255, 0, 0]));
        assert!(p.simple_error.is_none());
        let v = strings(p.settings.as_ref(), COLORS);
        assert_eq!(v.len(), NUM_ALCOVES);
        assert_eq!(v[3], "#ff0000");
        assert!(v.iter().enumerate().all(|(i, c)| i == 3 || c.is_empty()));
        // Back to the theme everywhere: the empty default again.
        paint(&mut p, None);
        assert!(!p.settings.is_overridden(COLORS));
        assert!(strings(p.settings.as_ref(), COLORS).is_empty());
    }

    #[test]
    fn quick_picks() {
        let mut s = [false; NUM_ALCOVES];
        let n = |s: &[bool; NUM_ALCOVES]| s.iter().filter(|x| **x).count();
        pick(&mut s, Pick::All);
        assert_eq!(n(&s), 36);
        pick(&mut s, Pick::Left);
        let left = n(&s);
        pick(&mut s, Pick::Right);
        assert_eq!(n(&s), left);
        pick(&mut s, Pick::Triforium);
        assert_eq!(n(&s), 12);
        // Every other one of the gallery: three a side.
        pick(&mut s, Pick::Alternate);
        assert_eq!(n(&s), 6);
        pick(&mut s, Pick::Chapels);
        assert_eq!(n(&s), 14);
        pick(&mut s, Pick::Apse);
        assert_eq!(n(&s), 10);
        pick(&mut s, Pick::None);
        assert_eq!(n(&s), 0);
        pick(&mut s, Pick::Alternate);
        assert!(n(&s) > 12 && n(&s) < 24, "{}", n(&s));
    }

    #[test]
    fn choices_and_sliders_match_the_config() {
        let p = panel();
        let base: osc_core::Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        for (key, choices) in [
            ("cathedral.theme", &THEMES[..]),
            ("cathedral.look", &LOOKS[..]),
            ("cathedral.quality", &QUALITIES[..]),
            (STEREO, &STEREO_MODES[..]),
            ("render.stereo", &STEREO_MODES[..]),
        ] {
            let mut p = panel();
            for c in choices {
                p.apply(key, Value::String(c.0.into()))
                    .unwrap_or_else(|e| panic!("{key} {}: {e}", c.0));
            }
        }
        assert!(p.settings.bool_at(PAD_FPV));
        // Both ends of every slider are valid settings.
        for (_, key, lo, hi, ..) in SHOW_SLIDERS
            .into_iter()
            .chain(LAND_SLIDERS)
            .chain(VIEW_SLIDERS)
            .chain([DEPTH, VISUALISER_DEPTH, PAD_SPEED])
            .chain(DRONE)
        {
            let mut p = panel();
            for v in [lo, hi] {
                p.apply(key, Value::Float(v))
                    .unwrap_or_else(|e| panic!("{key} {v}: {e}"));
            }
        }
        // The ticked worlds are real ones.
        let mut q = panel();
        q.apply(
            WORLDS,
            array(WORLD_CHOICES.iter().map(|c| c.0.to_owned()).collect()),
        )
        .unwrap();
        assert_eq!(base.cathedral.worlds.len(), WORLD_CHOICES.len());
        assert!(p.settings.setting(COLORS).is_some());
        q.apply(REACTIVE, Value::Boolean(true)).unwrap();
        assert!(q.settings.bool_at(REACTIVE));
        assert!(!q.settings.bool_at(DLSS), "off by default");
        q.apply(DLSS, Value::Boolean(true)).unwrap();
        assert!(q.settings.bool_at(DLSS));
    }

    #[test]
    fn fullscreen_is_the_only_restart_key() {
        let restart: Vec<String> = osc_settings::schema()
            .iter()
            .filter(|s| s.path.starts_with("cathedral.") && s.restart)
            .map(|s| s.path.clone())
            .collect();
        assert_eq!(restart, ["cathedral.fullscreen"]);
    }
}
