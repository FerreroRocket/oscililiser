//! Phase 14G-3: the Show tab's rig placement editor. Which fixtures hang where (`[show.rig]`): a stage
//! diagram (front view) with an icon per fixture, a grid of −/+ steppers (position × kind), a running
//! "N / 24" total and the Minimal / Club / Arena quick-fill presets.
//!
//! Every stepper and preset writes `show.rig.<slot>.<kind>` keys through [`Panel::apply`] (layered
//! `settings.toml`, live reload), like every other setting. The pure part (keys, reading the placement,
//! the caps, preset matching, the write order, the symmetric interleave) is at the top and unit-tested.

use crate::app::Panel;
use crate::backend::{Settings, SettingsExt};
use crate::show::{self, CYAN_SOFT, WARM, add, cone};
use crate::theme::*;
use egui::{Color32, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use osc_core::config::{RigLayout, RigPlacement, RigSlot};
use osc_core::rig::MAX_FIXTURES;
use toml::Value;

// ------------------------------------------------------------------------------------- model

/// A rig position (`[show.rig.<key>]`), in grid-row order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub key: &'static str,
    pub label: &'static str,
    /// Where it hangs, for tooltips and the Advanced tab's group label.
    pub blurb: &'static str,
    /// How many fixtures one unit adds to the total (the side towers are mirrored: 2).
    pub weight: usize,
}

pub const SLOTS: [Slot; 4] = [
    Slot {
        key: "top",
        label: "top",
        blurb: "Top truss (above the screen)",
        weight: 1,
    },
    Slot {
        key: "front",
        label: "front",
        blurb: "Front truss (nearer you)",
        weight: 1,
    },
    Slot {
        key: "floor",
        label: "floor",
        blurb: "Floor (along the bottom, aimed up)",
        weight: 1,
    },
    Slot {
        key: "sides",
        label: "sides",
        blurb: "Side towers (per side, counts x2)",
        weight: 2,
    },
];

/// The note under the sides row.
pub const SIDES_NOTE: &str = "per side ×2";

/// A fixture kind (a `[show.rig.*]` key), in grid-column order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    pub key: &'static str,
    pub label: &'static str,
    pub blurb: &'static str,
}

pub const KINDS: [Kind; 4] = [
    Kind {
        key: "spotlights",
        label: "Spotlights",
        blurb: "moving-head spotlights: sharp beams that pan and tilt",
    },
    Kind {
        key: "lasers",
        label: "Lasers",
        blurb: "laser projectors",
    },
    Kind {
        key: "blinders",
        label: "Blinders",
        blurb: "flash lamps facing you (twinkly straight-on flashes)",
    },
    Kind {
        key: "washes",
        label: "Washes",
        blurb: "wide soft cones (on the floor they uplight the screen)",
    },
];

pub const PRESETS: [RigLayout; 3] = [RigLayout::Minimal, RigLayout::Club, RigLayout::Arena];

/// The `show.layout` value and button label of a preset.
pub fn preset_name(l: RigLayout) -> (&'static str, &'static str) {
    match l {
        RigLayout::Minimal => ("minimal", "Minimal"),
        RigLayout::Club => ("club", "Club"),
        RigLayout::Arena => ("arena", "Arena"),
    }
}

/// `show.rig.<slot>.<kind>`.
pub fn key(slot: usize, kind: usize) -> String {
    format!("show.rig.{}.{}", SLOTS[slot].key, KINDS[kind].key)
}

fn slot_of(p: &RigPlacement, slot: usize) -> &RigSlot {
    match slot {
        0 => &p.top,
        1 => &p.front,
        2 => &p.floor,
        _ => &p.sides,
    }
}

fn slot_mut(p: &mut RigPlacement, slot: usize) -> &mut RigSlot {
    match slot {
        0 => &mut p.top,
        1 => &mut p.front,
        2 => &mut p.floor,
        _ => &mut p.sides,
    }
}

/// The four counts of a slot, in [`KINDS`] order.
pub fn counts(s: &RigSlot) -> [u8; 4] {
    [s.spotlights, s.lasers, s.blinders, s.washes]
}

pub fn get(p: &RigPlacement, slot: usize, kind: usize) -> u8 {
    counts(slot_of(p, slot))[kind]
}

pub fn set(p: &mut RigPlacement, slot: usize, kind: usize, n: u8) {
    let s = slot_mut(p, slot);
    *match kind {
        0 => &mut s.spotlights,
        1 => &mut s.lasers,
        2 => &mut s.blinders,
        _ => &mut s.washes,
    } = n;
}

/// The placement the store holds.
pub fn placement(s: &dyn Settings) -> RigPlacement {
    let mut p = RigPlacement {
        top: RigSlot::default(),
        front: RigSlot::default(),
        floor: RigSlot::default(),
        sides: RigSlot::default(),
    };
    for si in 0..SLOTS.len() {
        for ki in 0..KINDS.len() {
            set(&mut p, si, ki, s.i64_at(&key(si, ki)).clamp(0, 255) as u8);
        }
    }
    p
}

/// The preset `p` matches, if any (`None` = "Custom").
pub fn matching_preset(p: &RigPlacement) -> Option<RigLayout> {
    PRESETS.into_iter().find(|l| RigPlacement::preset(*l) == *p)
}

/// Whether + is allowed: under the per-kind cap and the total stays within [`MAX_FIXTURES`].
pub fn can_add(p: &RigPlacement, slot: usize, kind: usize) -> bool {
    get(p, slot, kind) < RigPlacement::MAX_PER_KIND
        && p.total() + SLOTS[slot].weight <= MAX_FIXTURES
}

pub fn can_remove(p: &RigPlacement, slot: usize, kind: usize) -> bool {
    get(p, slot, kind) > 0
}

/// Whether the rig is full (the total turns red, every + is blocked).
pub fn full(p: &RigPlacement) -> bool {
    p.total() >= MAX_FIXTURES
}

/// The key writes that turn `from` into `to`, decreases first, so every step in between stays valid
/// (the store validates the whole config on each write).
pub fn writes(from: &RigPlacement, to: &RigPlacement) -> Vec<(String, Value)> {
    let mut down = Vec::new();
    let mut up = Vec::new();
    for si in 0..SLOTS.len() {
        for ki in 0..KINDS.len() {
            let (a, b) = (get(from, si, ki), get(to, si, ki));
            let w = (key(si, ki), Value::Integer(i64::from(b)));
            if b < a {
                down.push(w);
            } else if b > a {
                up.push(w);
            }
        }
    }
    down.extend(up);
    down
}

/// Kinds (indices into [`KINDS`]) across one position, as the desk lays them out: interleaved and
/// mirrored, so 4 spotlights + 2 lasers give S L S S L S. Half of each kind goes on each side, spread
/// by share; odd ones out sit in the middle.
pub fn interleave(c: [u8; 4]) -> Vec<usize> {
    let half = c.map(|n| usize::from(n) / 2);
    let h: usize = half.iter().sum();
    let mut placed = [0usize; 4];
    let mut left = Vec::with_capacity(h);
    for i in 0..h {
        let deficit = |k: usize| half[k] as f32 * (i + 1) as f32 / h as f32 - placed[k] as f32;
        let mut best: Option<usize> = None;
        for k in (0..4).filter(|&k| placed[k] < half[k]) {
            if best.is_none_or(|b| deficit(k) > deficit(b) + 1e-6) {
                best = Some(k);
            }
        }
        let k = best.expect("a kind with room");
        placed[k] += 1;
        left.push(k);
    }
    let mut out = left.clone();
    out.extend((0..4).filter(|&k| c[k] % 2 == 1));
    out.extend(left.iter().rev());
    out
}

/// Change one cell by `delta` (±1) through the panel. Blocked steps change nothing.
pub(crate) fn step(panel: &mut Panel, slot: usize, kind: usize, delta: i32) {
    let p = placement(panel.settings());
    let ok = if delta > 0 {
        can_add(&p, slot, kind)
    } else {
        can_remove(&p, slot, kind)
    };
    if !ok {
        return;
    }
    let n = i64::from(get(&p, slot, kind)) + i64::from(delta.signum());
    let r = panel.apply(&key(slot, kind), Value::Integer(n));
    report(panel, r);
}

/// Fill the grid from a preset and set `show.layout`.
pub(crate) fn apply_preset(panel: &mut Panel, layout: RigLayout) {
    let from = placement(panel.settings());
    let to = RigPlacement::preset(layout);
    for (k, v) in writes(&from, &to) {
        let r = panel.apply(&k, v);
        if r.is_err() {
            report(panel, r);
            return;
        }
    }
    show::choose(panel, show::LAYOUT, preset_name(layout).0);
}

fn report(panel: &mut Panel, r: Result<(), String>) {
    panel.simple_error = r.err();
}

// ------------------------------------------------------------------------------------- UI

/// Grid geometry.
const LABEL_W: f32 = 54.0;
const CELL_W: f32 = 58.0;
const HEAD_H: f32 = 38.0;
const ROW_H: f32 = 24.0;
const SIDES_H: f32 = 36.0;

/// Width of the stepper grid.
pub const GRID_W: f32 = LABEL_W + CELL_W * 4.0;
/// Height of the stepper grid.
pub const GRID_H: f32 = HEAD_H + ROW_H * 3.0 + SIDES_H;

/// The editor: preset row, diagram beside the grid, a status line. `on` = the style uses the rig.
pub(crate) fn editor(panel: &mut Panel, ui: &mut Ui, on: bool, note: &str, diagram_h: f32) {
    let p = placement(panel.settings());
    let matched = matching_preset(&p);
    let total = p.total();

    // Presets, "Custom", the running total.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for l in PRESETS {
            let (value, label) = preset_name(l);
            let t = RigPlacement::preset(l);
            let tip = format!("Fill the grid: {}\nshow.layout = \"{value}\"", summary(&t));
            if crt_radio(ui, matched == Some(l), label)
                .on_hover_text(tip)
                .clicked()
                && matched != Some(l)
            {
                apply_preset(panel, l);
            }
            ui.add_space(8.0);
        }
        let custom = matched.is_none();
        let _ = crt_radio(ui, custom, "Custom").on_hover_text(
            "Selected when the grid matches no preset. Edit the grid to make your own rig.",
        );
        let txt = format!("{total} / {MAX_FIXTURES}");
        let col = if full(&p) { RED } else { GREEN_HOT };
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        glow_text(
            ui.painter(),
            r.right_center(),
            egui::Align2::RIGHT_CENTER,
            &txt,
            crt(20.0),
            col,
        );
        resp.on_hover_text(format!(
            "Fixtures in the rig (side towers count twice). At most {MAX_FIXTURES}."
        ));
    });
    ui.add_space(4.0);

    let gap = 8.0;
    let dw = (ui.available_width() - GRID_W - gap).max(80.0);
    let h = diagram_h.max(GRID_H);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let (rect, _) = ui.allocate_exact_size(vec2(dw, h), Sense::hover());
        diagram(ui.painter(), rect, &p, on);
        ui.vertical(|ui| grid(panel, ui, &p));
    });
    ui.add_space(2.0);
    let line = if !on {
        note.to_string()
    } else if full(&p) {
        format!("Rig full ({MAX_FIXTURES} max): remove one to add another.")
    } else {
        "Side towers are mirrored, so they count twice.".to_string()
    };
    crt_label_sized(ui, &line, if on && !full(&p) { DIM } else { AMBER }, 16.0);
}

/// "6 spotlights, 4 lasers, 4 blinders, 4 washes".
pub fn summary(p: &RigPlacement) -> String {
    let mut t = [0usize; 4];
    for (si, s) in SLOTS.iter().enumerate() {
        for (ki, n) in counts(slot_of(p, si)).iter().enumerate() {
            t[ki] += usize::from(*n) * s.weight;
        }
    }
    KINDS
        .iter()
        .zip(t)
        .map(|(k, n)| format!("{n} {}", k.key))
        .collect::<Vec<_>>()
        .join(", ")
}

fn kind_colour(kind: usize) -> Color32 {
    match kind {
        0 => GREEN_HOT,
        1 => GREEN,
        2 => WARM,
        _ => CYAN_SOFT,
    }
}

fn grid(panel: &mut Panel, ui: &mut Ui, p: &RigPlacement) {
    let (area, _) = ui.allocate_exact_size(vec2(GRID_W, GRID_H), Sense::hover());
    let painter = ui.painter().clone();
    // Column heads: icon over label.
    for (ki, k) in KINDS.iter().enumerate() {
        let x = area.left() + LABEL_W + CELL_W * (ki as f32 + 0.5);
        icon(
            &painter,
            ki,
            pos2(x, area.top() + 6.0),
            4.0,
            vec2(0.0, 1.0),
            1.0,
        );
        glow_text(
            &painter,
            pos2(x, area.top() + HEAD_H - 1.0),
            egui::Align2::CENTER_BOTTOM,
            k.label,
            crt(14.0),
            DIM,
        );
        let head = Rect::from_center_size(pos2(x, area.top() + HEAD_H / 2.0), vec2(CELL_W, HEAD_H));
        ui.interact(head, ui.scope_id().with(("rig-head", ki)), Sense::hover())
            .on_hover_text(format!("{}: {}", k.label, k.blurb));
    }
    let mut y = area.top() + HEAD_H;
    for (si, s) in SLOTS.iter().enumerate() {
        let rh = if s.weight == 2 { SIDES_H } else { ROW_H };
        let row = Rect::from_min_size(pos2(area.left(), y), vec2(GRID_W, rh));
        painter.line_segment([row.left_top(), row.right_top()], Stroke::new(1.0, FAINT));
        let ly = y + ROW_H / 2.0;
        let lr = glow_text(
            &painter,
            pos2(area.left() + 2.0, ly),
            egui::Align2::LEFT_CENTER,
            s.label,
            crt(18.0),
            GREEN,
        );
        if s.weight == 2 {
            glow_text(
                &painter,
                pos2(area.left() + 2.0, lr.bottom() - 1.0),
                egui::Align2::LEFT_TOP,
                SIDES_NOTE,
                crt(14.0),
                DIM,
            );
        }
        ui.interact(
            Rect::from_min_size(row.min, vec2(LABEL_W, rh)),
            ui.scope_id().with(("rig-row", si)),
            Sense::hover(),
        )
        .on_hover_text(format!("[show.rig.{}] {}", s.key, s.blurb));
        for ki in 0..KINDS.len() {
            let cx = area.left() + LABEL_W + CELL_W * ki as f32;
            let cell = Rect::from_min_size(pos2(cx, y), vec2(CELL_W, ROW_H));
            stepper(panel, ui, p, cell, si, ki);
        }
        y += rh;
    }
}

/// `[-] n [+]` in one cell.
fn stepper(panel: &mut Panel, ui: &mut Ui, p: &RigPlacement, cell: Rect, si: usize, ki: usize) {
    let n = get(p, si, ki);
    let c = cell.center();
    let bs = vec2(15.0, 17.0);
    let minus = Rect::from_center_size(pos2(cell.left() + 11.0, c.y), bs);
    let plus = Rect::from_center_size(pos2(cell.right() - 11.0, c.y), bs);
    let k = key(si, ki);
    let add_ok = can_add(p, si, ki);
    let tip = format!(
        "{k} = {n}  (0..{})\n{} on the {}",
        RigPlacement::MAX_PER_KIND,
        KINDS[ki].label,
        SLOTS[si].blurb.to_lowercase()
    );
    let overridden = panel.settings().is_overridden(&k);
    let col = if n == 0 {
        DIM
    } else if overridden {
        GREEN_HOT
    } else {
        GREEN
    };
    glow_text(
        ui.painter(),
        c,
        egui::Align2::CENTER_CENTER,
        &n.to_string(),
        crt(19.0),
        col,
    );
    ui.interact(
        Rect::from_min_max(
            pos2(minus.right(), cell.top()),
            pos2(plus.left(), cell.bottom()),
        ),
        ui.scope_id().with(("rig-n", si, ki)),
        Sense::hover(),
    )
    .on_hover_text(&tip);
    if small_button(ui, minus, "-", can_remove(p, si, ki), ("rig-", si, ki))
        .on_hover_text(format!("{tip}\nOne fewer"))
        .clicked()
    {
        step(panel, si, ki, -1);
    }
    let why = if get(p, si, ki) >= RigPlacement::MAX_PER_KIND {
        format!(
            "At most {} of a kind per position",
            RigPlacement::MAX_PER_KIND
        )
    } else if !add_ok {
        format!("The rig is full ({MAX_FIXTURES} max; side towers count twice)")
    } else {
        "One more".to_string()
    };
    if small_button(ui, plus, "+", add_ok, ("rig+", si, ki))
        .on_hover_text(format!("{tip}\n{why}"))
        .clicked()
    {
        step(panel, si, ki, 1);
    }
}

fn small_button(
    ui: &mut Ui,
    r: Rect,
    label: &str,
    enabled: bool,
    id: (&str, usize, usize),
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(r, ui.scope_id().with(id), sense);
    let p = ui.painter();
    let col = if enabled {
        GREEN
    } else {
        FAINT.gamma_multiply(1.8)
    };
    if enabled && resp.hovered() {
        p.rect_filled(r, 0.0, col);
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            label,
            crt(18.0),
            CRT_BG,
        );
    } else {
        p.rect_stroke(
            r,
            0.0,
            Stroke::new(1.0, col.gamma_multiply(0.7)),
            egui::StrokeKind::Inside,
        );
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            label,
            crt(18.0),
            col,
        );
    }
    resp
}

// ---------------------------------------------------------------- diagram

/// One fixture's icon at `c`, `s` px "radius", aimed along `dir` (unit), brightness `k`.
fn icon(p: &egui::Painter, kind: usize, c: Pos2, s: f32, dir: Vec2, k: f32) {
    let col = kind_colour(kind).gamma_multiply(k);
    let side = vec2(-dir.y, dir.x);
    match kind {
        // Spotlight: a lamp with a short beam.
        0 => {
            let tip = c + dir * s * 3.4;
            cone(
                p,
                c,
                tip - side * s * 0.6,
                tip + side * s * 0.6,
                kind_colour(0),
                0.55 * k,
            );
            p.circle(c, s, CRT_BG, Stroke::new(1.2, col));
            p.circle_filled(c, s * 0.45, col);
        }
        // Laser: a small diamond with a thin line.
        1 => {
            p.line_segment([c, c + dir * s * 4.2], Stroke::new(1.0, col));
            p.line_segment(
                [c, c + dir * s * 4.2],
                Stroke::new(3.0, add(GREEN, 0.18 * k)),
            );
            let d = s * 1.05;
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + vec2(0.0, -d),
                    c + vec2(d, 0.0),
                    c + vec2(0.0, d),
                    c + vec2(-d, 0.0),
                ],
                col,
                Stroke::NONE,
            ));
        }
        // Blinder: a lamp with a starburst (it faces you).
        2 => {
            p.circle_filled(c, s * 1.9, add(WARM, 0.18 * k));
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let l = if i % 2 == 0 { 2.1 } else { 1.5 } * s;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * s * 0.6, c + d * l], Stroke::new(1.0, col));
            }
            p.circle(c, s * 0.75, col, Stroke::new(1.0, CRT_BG));
        }
        // Wash: a wide soft wedge.
        _ => {
            let tip = c + dir * s * 2.8;
            cone(
                p,
                c,
                tip - side * s * 2.2,
                tip + side * s * 2.2,
                kind_colour(3),
                0.7 * k,
            );
            let body = Rect::from_center_size(c, vec2(s * 1.8, s * 1.8));
            p.rect_filled(body, 1.0, CRT_BG);
            p.rect_stroke(body, 1.0, Stroke::new(1.2, col), egui::StrokeKind::Inside);
        }
    }
}

/// A truss: a lattice bar from `a` to `b`, `h` px deep.
fn truss_bar(p: &egui::Painter, a: Pos2, b: Pos2, h: f32, col: Color32) {
    let dir = (b - a).normalized();
    let n = vec2(-dir.y, dir.x) * h * 0.5;
    p.line_segment([a - n, b - n], Stroke::new(1.0, col));
    p.line_segment([a + n, b + n], Stroke::new(1.0, col));
    let len = (b - a).length();
    let step = h.max(4.0);
    let mut t = 0.0;
    let mut up = true;
    while t + step <= len + 0.1 {
        let p0 = a + dir * t + if up { -n } else { n };
        let p1 = a + dir * (t + step) + if up { n } else { -n };
        p.line_segment([p0, p1], Stroke::new(1.0, col.gamma_multiply(0.7)));
        t += step;
        up = !up;
    }
}

/// Points spread evenly along `a`–`b` (centred in equal cells).
fn spread(a: Pos2, b: Pos2, n: usize) -> impl Iterator<Item = Pos2> {
    (0..n).map(move |i| a.lerp(b, (i as f32 + 0.5) / n as f32))
}

/// The stage, front view (as you see it): the screen, the top truss above it, the front truss above
/// that (nearer, so bigger), the floor along the bottom and a side tower each side. Each fixture is an
/// icon where the desk hangs it.
pub(crate) fn diagram(p: &egui::Painter, r: Rect, rig: &RigPlacement, on: bool) {
    let k = if on { 1.0 } else { 0.4 };
    let p = &p.with_clip_rect(r.expand(1.0));
    let frame = DIM.gamma_multiply(0.8 * k);
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());

    // Screen: 16:9 if it fits the middle, centred a little low.
    let sw = (r.width() * 0.56).min(r.height() * 0.5 * 16.0 / 9.0);
    let sh = sw * 9.0 / 16.0;
    let screen = Rect::from_center_size(at(0.5, 0.52), vec2(sw, sh));
    p.rect_filled(screen, 0.0, FAINT.gamma_multiply(0.6 * k));
    p.rect_stroke(
        screen,
        0.0,
        Stroke::new(1.0, frame),
        egui::StrokeKind::Inside,
    );
    // A faint scope trace on it.
    let pts: Vec<Pos2> = (0..=40)
        .map(|i| {
            let u = i as f32 / 40.0;
            let y = 0.5 + 0.18 * (u * 17.0).sin() * (0.6 + 0.4 * (u * 5.0).cos());
            pos2(
                screen.left() + u * screen.width(),
                screen.top() + y * screen.height(),
            )
        })
        .collect();
    p.add(egui::Shape::line(
        pts,
        Stroke::new(1.0, GREEN.gamma_multiply(0.35 * k)),
    ));
    p.text(
        screen.center_bottom() - vec2(0.0, 2.0),
        egui::Align2::CENTER_BOTTOM,
        "SCREEN",
        crt(13.0),
        DIM.gamma_multiply(k),
    );

    let steel = Color32::from_rgb(0x2c, 0x6a, 0x3e).gamma_multiply(k);
    let s_base = (r.height() / 34.0).clamp(3.0, 5.5);
    let fit = |len: f32, n: usize, s: f32| {
        if n == 0 {
            s
        } else {
            s.min(len / n as f32 * 0.36)
        }
    };

    // Top truss: just above the screen, a bit wider.
    let ty = screen.top() - (r.height() * 0.09).max(10.0);
    let ta = pos2(screen.left() - sw * 0.06, ty);
    let tb = pos2(screen.right() + sw * 0.06, ty);
    truss_bar(p, ta, tb, 5.0, steel);
    // Front truss: nearer you, so higher in the frame, wider and deeper.
    let fy = r.top() + (r.height() * 0.07).max(8.0);
    let fa = at(0.08, 0.0);
    let fa = pos2(fa.x, fy);
    let fb = pos2(r.right() - (fa.x - r.left()), fy);
    truss_bar(p, fa, fb, 8.0, steel.gamma_multiply(1.3));
    // Floor.
    let gy = r.bottom() - 6.0;
    p.line_segment(
        [pos2(r.left() + 2.0, gy), pos2(r.right() - 2.0, gy)],
        Stroke::new(1.5, steel),
    );
    for i in 0..14 {
        let x = r.left() + 4.0 + (r.width() - 8.0) * i as f32 / 13.0;
        p.line_segment(
            [pos2(x, gy), pos2(x - 4.0, gy + 5.0)],
            Stroke::new(1.0, steel.gamma_multiply(0.6)),
        );
    }
    // Side towers.
    let tx = (screen.left() - r.left()) * 0.32 + r.left();
    let towers = [tx, r.right() - (tx - r.left())];
    let (tt, tbm) = (screen.top() - sh * 0.05, gy);
    for x in towers {
        truss_bar(p, pos2(x, tt), pos2(x, tbm), 6.0, steel);
    }

    let row = |slot: &RigSlot, a: Pos2, b: Pos2, s: f32, dir: Vec2| {
        let kinds = interleave(counts(slot));
        let s = fit((b - a).length(), kinds.len(), s);
        for (kind, c) in kinds.iter().zip(spread(a, b, kinds.len())) {
            icon(p, *kind, c, s, dir, k);
        }
    };
    // Back to front: towers, floor, top truss, front truss (nearest, biggest).
    for (i, x) in towers.iter().enumerate() {
        let inward = if i == 0 { 1.0 } else { -1.0 };
        row(
            &rig.sides,
            pos2(*x, tt + 4.0),
            pos2(*x, tbm - 10.0),
            s_base * 0.95,
            vec2(inward, 0.25).normalized(),
        );
    }
    row(
        &rig.floor,
        pos2(screen.left() - sw * 0.04, gy - s_base - 2.0),
        pos2(screen.right() + sw * 0.04, gy - s_base - 2.0),
        s_base,
        vec2(0.0, -1.0),
    );
    row(
        &rig.top,
        pos2(ta.x, ty + 3.0),
        pos2(tb.x, ty + 3.0),
        s_base,
        vec2(0.0, 1.0),
    );
    row(
        &rig.front,
        pos2(fa.x, fy + 5.0),
        pos2(fb.x, fy + 5.0),
        s_base * 1.35,
        vec2(0.0, 1.0),
    );
    if rig.total() == 0 {
        p.text(
            screen.center(),
            egui::Align2::CENTER_CENTER,
            "NO LIGHTS",
            crt(16.0),
            AMBER.gamma_multiply(k),
        );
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
    fn keys_match_the_schema_and_the_default_is_club() {
        let m = MockStore::new();
        for si in 0..SLOTS.len() {
            for ki in 0..KINDS.len() {
                assert!(m.setting(&key(si, ki)).is_some(), "{}", key(si, ki));
            }
        }
        let p = placement(&m);
        assert_eq!(p, RigPlacement::default());
        assert_eq!(matching_preset(&p), Some(RigLayout::Club));
        assert_eq!(m.str_at(show::LAYOUT), "club");
    }

    #[test]
    fn presets_round_trip() {
        let mut pn = panel();
        for from in PRESETS {
            for to in PRESETS {
                apply_preset(&mut pn, from);
                apply_preset(&mut pn, to);
                assert_eq!(pn.simple_error, None, "{from:?} -> {to:?}");
                let p = placement(pn.settings());
                assert_eq!(p, RigPlacement::preset(to));
                assert_eq!(matching_preset(&p), Some(to));
                assert_eq!(pn.settings().str_at(show::LAYOUT), preset_name(to).0);
            }
        }
        // Back to Club = back to the shipped defaults: no overrides left.
        apply_preset(&mut pn, RigLayout::Club);
        assert!(
            pn.settings()
                .schema()
                .iter()
                .all(|s| !pn.settings().is_overridden(&s.path)),
        );
    }

    #[test]
    fn writes_go_down_before_up() {
        let a = RigPlacement::preset(RigLayout::Arena);
        let m = RigPlacement::preset(RigLayout::Minimal);
        let w = writes(&m, &a);
        // Replaying the writes in order never exceeds the cap.
        let mut cur = m;
        for (k, v) in &w {
            let (si, ki) = (0..4)
                .flat_map(|s| (0..4).map(move |k| (s, k)))
                .find(|(s, kk)| key(*s, *kk) == *k)
                .unwrap();
            set(&mut cur, si, ki, v.as_integer().unwrap() as u8);
            assert!(cur.total() <= MAX_FIXTURES);
        }
        assert_eq!(cur, a);
        assert!(writes(&a, &a).is_empty());
    }

    #[test]
    fn the_total_cap_blocks_plus() {
        let mut pn = panel();
        // Fill from Club with top washes until full.
        let mut guard = 0;
        while !full(&placement(pn.settings())) && guard < 40 {
            let p = placement(pn.settings());
            let (si, ki) = (0..3)
                .flat_map(|s| (0..4).map(move |k| (s, k)))
                .find(|(s, k)| can_add(&p, *s, *k))
                .unwrap();
            step(&mut pn, si, ki, 1);
            guard += 1;
        }
        let p = placement(pn.settings());
        assert_eq!(p.total(), MAX_FIXTURES);
        assert_eq!(pn.simple_error, None);
        for si in 0..4 {
            for ki in 0..4 {
                assert!(!can_add(&p, si, ki), "{si} {ki}");
                step(&mut pn, si, ki, 1);
            }
        }
        assert_eq!(placement(pn.settings()), p, "a blocked + changes nothing");
        // At 23 a side-tower + (counts twice) is still blocked; a single one isn't.
        step(&mut pn, 0, 0, -1);
        let p = placement(pn.settings());
        assert_eq!(p.total(), MAX_FIXTURES - 1);
        assert!(!can_add(&p, 3, 0));
        assert!(can_add(&p, 2, 2));
        // Per-kind cap: 12.
        let mut q = RigPlacement::preset(RigLayout::Minimal);
        set(&mut q, 0, 1, RigPlacement::MAX_PER_KIND);
        assert!(!can_add(&q, 0, 1));
        assert!(can_add(&q, 0, 3));
        // Minus stops at 0.
        let mut pn = panel();
        step(&mut pn, 3, 0, -1);
        assert_eq!(get(&placement(pn.settings()), 3, 0), 0);
        assert_eq!(pn.simple_error, None);
    }

    #[test]
    fn custom_detection() {
        let mut pn = panel();
        assert_eq!(
            matching_preset(&placement(pn.settings())),
            Some(RigLayout::Club)
        );
        step(&mut pn, 3, 2, 1);
        let p = placement(pn.settings());
        assert_eq!(matching_preset(&p), None);
        assert_eq!(p.total(), RigPlacement::default().total() + 2);
        // The legacy layout key is left alone by grid edits.
        assert_eq!(pn.settings().str_at(show::LAYOUT), "club");
        step(&mut pn, 3, 2, -1);
        assert_eq!(
            matching_preset(&placement(pn.settings())),
            Some(RigLayout::Club)
        );
        // Matching is on the counts: reaching Minimal by hand shows Minimal.
        let mut pn = panel();
        let target = RigPlacement::preset(RigLayout::Minimal);
        for (k, v) in writes(&placement(pn.settings()), &target) {
            pn.apply(&k, v).unwrap();
        }
        assert_eq!(
            matching_preset(&placement(pn.settings())),
            Some(RigLayout::Minimal)
        );
    }

    #[test]
    fn interleave_is_symmetric() {
        let s = |v: &[usize]| {
            v.iter()
                .map(|k| ["S", "L", "B", "W"][*k])
                .collect::<String>()
        };
        assert_eq!(s(&interleave([4, 2, 0, 0])), "SLSSLS");
        assert_eq!(s(&interleave([6, 2, 0, 2])), "SLSWSSWSLS");
        assert_eq!(s(&interleave([0, 0, 4, 0])), "BBBB");
        assert_eq!(s(&interleave([1, 0, 1, 0])), "SB");
        assert_eq!(s(&interleave([3, 0, 0, 0])), "SSS");
        assert!(interleave([0; 4]).is_empty());
        for c in [[2, 2, 2, 2], [12, 0, 4, 6], [8, 2, 0, 2], [5, 3, 1, 0]] {
            let v = interleave(c);
            assert_eq!(v.len(), c.iter().map(|n| usize::from(*n)).sum::<usize>());
            for (k, n) in c.iter().enumerate() {
                assert_eq!(v.iter().filter(|x| **x == k).count(), usize::from(*n));
            }
            if c.iter().all(|n| n % 2 == 0) {
                let r: Vec<usize> = v.iter().rev().copied().collect();
                assert_eq!(v, r, "{c:?} mirrored");
            }
        }
    }

    #[test]
    fn summaries_count_sides_twice() {
        let a = RigPlacement::preset(RigLayout::Arena);
        assert_eq!(summary(&a), "14 spotlights, 4 lasers, 4 blinders, 2 washes");
        assert_eq!(a.total(), MAX_FIXTURES);
        assert!(full(&a));
    }

    /// The diagram draws fixtures in the same order the desk hangs them.
    #[test]
    fn interleave_matches_the_desk() {
        use osc_core::rig::FixtureKind;
        let idx = |k: FixtureKind| match k {
            FixtureKind::MovingHead => 0,
            FixtureKind::Laser => 1,
            FixtureKind::Blinder => 2,
            _ => 3,
        };
        for a in 0..=6u8 {
            for b in 0..=6u8 {
                for c in 0..=6u8 {
                    for d in 0..=6u8 {
                        let desk: Vec<usize> = osc_show::interleave([a, b, c, d].map(usize::from))
                            .into_iter()
                            .map(idx)
                            .collect();
                        assert_eq!(interleave([a, b, c, d]), desk, "{a} {b} {c} {d}");
                    }
                }
            }
        }
    }
}
