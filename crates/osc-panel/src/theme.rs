//! Windows 98 chrome × green-phosphor CRT: colours, fonts, egui visuals and the custom painters.

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter, Pos2,
    Rect, Response, Sense, Shadow, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};
use std::sync::Arc;

// Windows 98
pub const GREY: Color32 = Color32::from_rgb(0xc0, 0xc0, 0xc0);
pub const LIGHT: Color32 = Color32::from_rgb(0xdf, 0xdf, 0xdf);
pub const SHADOW: Color32 = Color32::from_rgb(0x80, 0x80, 0x80);
pub const DARK: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0a);
pub const WHITE: Color32 = Color32::WHITE;
pub const NAVY: Color32 = Color32::from_rgb(0x00, 0x00, 0x80);
pub const TITLE_BLUE: Color32 = Color32::from_rgb(0x10, 0x84, 0xd0);
pub const INFO_YELLOW: Color32 = Color32::from_rgb(0xff, 0xff, 0xe1);

// CRT phosphor
pub const CRT_BG: Color32 = Color32::from_rgb(0x02, 0x0a, 0x04);
pub const GREEN: Color32 = Color32::from_rgb(0x33, 0xff, 0x66);
pub const GREEN_HOT: Color32 = Color32::from_rgb(0xb8, 0xff, 0xc8);
pub const DIM: Color32 = Color32::from_rgb(0x1a, 0x8f, 0x3a);
pub const FAINT: Color32 = Color32::from_rgb(0x0b, 0x3d, 0x19);
pub const AMBER: Color32 = Color32::from_rgb(0xff, 0xb0, 0x00);
pub const RED: Color32 = Color32::from_rgb(0xff, 0x4a, 0x3d);

pub const CRT_FAMILY: &str = "crt";
pub const CRT_SIZE: f32 = 20.0;

/// The terminal font (VT323, OFL — see assets/VT323-OFL.txt), falling back to egui's monospace.
pub fn crt(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(CRT_FAMILY.into()))
}

/// Win98 chrome text.
pub fn chrome(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Fonts + visuals. Call once per context.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "vt323".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/VT323-Regular.ttf"
        ))),
    );
    let mut crt_list = vec!["vt323".to_string()];
    crt_list.extend(
        fonts
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default(),
    );
    fonts
        .families
        .insert(FontFamily::Name(CRT_FAMILY.into()), crt_list);
    ctx.set_fonts(fonts);

    ctx.global_style_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Heading, crt(26.0)),
            (Body, crt(CRT_SIZE)),
            (Button, crt(CRT_SIZE)),
            (Monospace, crt(CRT_SIZE)),
            (Small, crt(16.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(6.0, 3.0);
        s.spacing.interact_size.y = 20.0;
        s.spacing.button_padding = vec2(6.0, 1.0);
        s.spacing.combo_height = 220.0;
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating = false;
        s.interaction.tooltip_delay = 0.25;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = GREY;
        v.window_fill = CRT_BG;
        v.extreme_bg_color = CRT_BG;
        v.faint_bg_color = FAINT;
        v.window_stroke = Stroke::new(1.0, GREEN);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_shadow = Shadow::NONE;
        v.popup_shadow = Shadow::NONE;
        v.hyperlink_color = GREEN;
        v.warn_fg_color = AMBER;
        v.error_fg_color = RED;
        v.selection.bg_fill = DIM;
        v.selection.stroke = Stroke::new(1.0, GREEN_HOT);
        v.text_cursor = egui::style::TextCursorStyle {
            // A wide translucent stroke reads as a block cursor.
            stroke: Stroke::new(8.0, Color32::from_rgba_unmultiplied(0x33, 0xff, 0x66, 170)),
            preview: false,
            blink: true,
            on_duration: 0.5,
            off_duration: 0.5,
        };
        for (w, stroke, fg) in [
            (&mut v.widgets.noninteractive, DIM, GREEN),
            (&mut v.widgets.inactive, DIM, GREEN),
            (&mut v.widgets.hovered, GREEN, GREEN_HOT),
            (&mut v.widgets.active, GREEN_HOT, GREEN_HOT),
            (&mut v.widgets.open, GREEN, GREEN_HOT),
        ] {
            w.bg_fill = CRT_BG;
            w.weak_bg_fill = CRT_BG;
            w.bg_stroke = Stroke::new(1.0, stroke);
            w.fg_stroke = Stroke::new(1.0, fg);
            w.corner_radius = CornerRadius::ZERO;
            w.expansion = 0.0;
        }
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x05, 0x22, 0x0e);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x05, 0x22, 0x0e);
    });
}

// ------------------------------------------------------------------------------------- pixels

fn px(p: &Painter, r: Rect, c: Color32) {
    p.rect_filled(r, 0.0, c);
}

/// A 2-pixel bevel: `tl_outer`, `tl_inner` on top/left; `br_inner`, `br_outer` on bottom/right.
fn bevel(p: &Painter, r: Rect, tl_o: Color32, tl_i: Color32, br_i: Color32, br_o: Color32) {
    let (l, t, rr, b) = (r.left(), r.top(), r.right(), r.bottom());
    // outer
    px(
        p,
        Rect::from_min_max(pos2(l, t), pos2(rr - 1.0, t + 1.0)),
        tl_o,
    );
    px(
        p,
        Rect::from_min_max(pos2(l, t), pos2(l + 1.0, b - 1.0)),
        tl_o,
    );
    px(p, Rect::from_min_max(pos2(l, b - 1.0), pos2(rr, b)), br_o);
    px(p, Rect::from_min_max(pos2(rr - 1.0, t), pos2(rr, b)), br_o);
    // inner
    px(
        p,
        Rect::from_min_max(pos2(l + 1.0, t + 1.0), pos2(rr - 2.0, t + 2.0)),
        tl_i,
    );
    px(
        p,
        Rect::from_min_max(pos2(l + 1.0, t + 1.0), pos2(l + 2.0, b - 2.0)),
        tl_i,
    );
    px(
        p,
        Rect::from_min_max(pos2(l + 1.0, b - 2.0), pos2(rr - 1.0, b - 1.0)),
        br_i,
    );
    px(
        p,
        Rect::from_min_max(pos2(rr - 2.0, t + 1.0), pos2(rr - 1.0, b - 1.0)),
        br_i,
    );
}

/// Raised Win98 bevel (buttons, windows).
pub fn bevel_raised(p: &Painter, r: Rect) {
    bevel(p, r, WHITE, LIGHT, SHADOW, DARK);
}

/// A pressed button.
pub fn bevel_pressed(p: &Painter, r: Rect) {
    bevel(p, r, DARK, SHADOW, LIGHT, WHITE);
}

/// Sunken Win98 bevel (text fields, list boxes, the CRT bezel).
pub fn bevel_sunken(p: &Painter, r: Rect) {
    bevel(p, r, SHADOW, DARK, LIGHT, WHITE);
}

/// A thin sunken pane (status-bar panes).
pub fn bevel_thin(p: &Painter, r: Rect) {
    px(
        p,
        Rect::from_min_max(r.left_top(), pos2(r.right(), r.top() + 1.0)),
        SHADOW,
    );
    px(
        p,
        Rect::from_min_max(r.left_top(), pos2(r.left() + 1.0, r.bottom())),
        SHADOW,
    );
    px(
        p,
        Rect::from_min_max(pos2(r.left(), r.bottom() - 1.0), r.right_bottom()),
        WHITE,
    );
    px(
        p,
        Rect::from_min_max(pos2(r.right() - 1.0, r.top()), r.right_bottom()),
        WHITE,
    );
}

/// The etched (grey + white) line of group boxes.
fn etched_rect(p: &Painter, r: Rect) {
    let r1 = Rect::from_min_max(r.min, r.max - vec2(1.0, 1.0));
    let r2 = r1.translate(vec2(1.0, 1.0));
    p.rect_stroke(
        r2.shrink(0.5),
        0.0,
        Stroke::new(1.0, WHITE),
        egui::StrokeKind::Middle,
    );
    p.rect_stroke(
        r1.shrink(0.5),
        0.0,
        Stroke::new(1.0, SHADOW),
        egui::StrokeKind::Middle,
    );
}

/// Horizontal gradient rectangle.
pub fn gradient_h(p: &Painter, r: Rect, left: Color32, right: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), left);
    m.colored_vertex(r.right_top(), right);
    m.colored_vertex(r.right_bottom(), right);
    m.colored_vertex(r.left_bottom(), left);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(m);
}

fn gradient_quad(p: &Painter, pts: [Pos2; 4], cols: [Color32; 4]) {
    let mut m = Mesh::default();
    for (pt, c) in pts.into_iter().zip(cols) {
        m.colored_vertex(pt, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(m);
}

// ------------------------------------------------------------------------------------- chrome widgets

/// A Win98 push button. Draws pressed while held; a dotted focus ring when `default`.
pub fn win_button(ui: &mut Ui, label: &str, size: Vec2, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    px(p, rect, GREY);
    let down = enabled && resp.is_pointer_button_down_on();
    if down {
        bevel_pressed(p, rect);
    } else {
        bevel_raised(p, rect);
    }
    let off = if down { vec2(1.0, 1.0) } else { Vec2::ZERO };
    let c = rect.center() + off;
    if enabled {
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            label,
            chrome(13.0),
            Color32::BLACK,
        );
    } else {
        // Win98 embossed disabled text.
        p.text(
            c + vec2(1.0, 1.0),
            egui::Align2::CENTER_CENTER,
            label,
            chrome(13.0),
            WHITE,
        );
        p.text(c, egui::Align2::CENTER_CENTER, label, chrome(13.0), SHADOW);
    }
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Icons painted on Win98 buttons (the chrome font has no ▶ ■ ↻ glyphs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Stop,
    Restart,
}

/// A Win98 push button with a painted icon before its label.
pub fn win_icon_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    size: Vec2,
    enabled: bool,
) -> Response {
    let resp = win_button(ui, "", size, enabled);
    let p = ui.painter();
    let down = enabled && resp.is_pointer_button_down_on();
    let g = p.layout_no_wrap(label.to_string(), chrome(13.0), Color32::BLACK);
    let total = 14.0 + 7.0 + g.size().x;
    let off = if down { vec2(1.0, 1.0) } else { Vec2::ZERO };
    let c = pos2(
        resp.rect.center().x - total / 2.0 + 6.0,
        resp.rect.center().y,
    ) + off;
    let tpos = pos2(c.x + 8.0 + 7.0, resp.rect.center().y + off.y);
    if enabled {
        p.text(
            tpos,
            egui::Align2::LEFT_CENTER,
            label,
            chrome(13.0),
            Color32::BLACK,
        );
    } else {
        p.text(
            tpos + vec2(1.0, 1.0),
            egui::Align2::LEFT_CENTER,
            label,
            chrome(13.0),
            WHITE,
        );
        p.text(tpos, egui::Align2::LEFT_CENTER, label, chrome(13.0), SHADOW);
    }
    let draw = |off: Vec2, col: Color32| {
        let c = c + off;
        match icon {
            Icon::Play => {
                p.add(egui::Shape::convex_polygon(
                    vec![
                        c + vec2(-4.0, -6.0),
                        c + vec2(6.0, 0.0),
                        c + vec2(-4.0, 6.0),
                    ],
                    col,
                    Stroke::NONE,
                ));
            }
            Icon::Stop => {
                p.rect_filled(Rect::from_center_size(c, vec2(10.0, 10.0)), 0.0, col);
            }
            Icon::Restart => {
                let pts: Vec<Pos2> = (0..=20)
                    .map(|i| {
                        let a = -0.6 + i as f32 / 20.0 * 4.9;
                        c + vec2(a.cos(), a.sin()) * 5.5
                    })
                    .collect();
                let end = pts[0];
                p.add(egui::Shape::line(pts, Stroke::new(2.0, col)));
                p.add(egui::Shape::convex_polygon(
                    vec![
                        end + vec2(-3.5, -3.0),
                        end + vec2(3.5, -3.0),
                        end + vec2(1.0, 3.0),
                    ],
                    col,
                    Stroke::NONE,
                ));
            }
        }
    };
    if enabled {
        draw(Vec2::ZERO, Color32::BLACK);
    } else {
        draw(vec2(1.0, 1.0), WHITE);
        draw(Vec2::ZERO, SHADOW);
    }
    resp
}

/// What the drawn title bar asks the window to do.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TitleAction {
    pub drag: bool,
    pub minimize: bool,
    pub maximize: bool,
    pub close: bool,
}

/// The navy→blue title bar with [_][□][X].
pub fn title_bar(ui: &mut Ui, rect: Rect, title: &str, close_only: bool) -> TitleAction {
    let active = true;
    let mut act = TitleAction::default();
    let p = ui.painter().clone();
    let (l, r) = if active {
        (NAVY, TITLE_BLUE)
    } else {
        (SHADOW, Color32::from_rgb(0xb5, 0xb5, 0xb5))
    };
    gradient_h(&p, rect, l, r);
    // Icon: a tiny CRT.
    let icon = Rect::from_min_size(rect.left_top() + vec2(4.0, 3.0), vec2(16.0, 14.0));
    px(&p, icon, GREY);
    px(&p, icon.shrink(2.0), CRT_BG);
    p.line_segment(
        [
            icon.left_center() + vec2(3.0, 1.0),
            icon.right_center() - vec2(3.0, -1.0),
        ],
        Stroke::new(1.0, GREEN),
    );
    p.text(
        rect.left_center() + vec2(26.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.5),
        WHITE,
    );
    let drag = ui.interact(
        rect,
        ui.scope_id().with("title-drag"),
        Sense::click_and_drag(),
    );
    act.drag = drag.drag_started();
    act.maximize |= drag.double_clicked();
    let bs = vec2(16.0, 14.0);
    let y = rect.center().y - bs.y / 2.0;
    let xs = [
        rect.right() - 4.0 - bs.x,
        rect.right() - 6.0 - 2.0 * bs.x,
        rect.right() - 6.0 - 3.0 * bs.x,
    ];
    for (i, x) in xs
        .into_iter()
        .enumerate()
        .take(if close_only { 1 } else { 3 })
    {
        let br = Rect::from_min_size(pos2(x, y), bs);
        let resp = ui.interact(br, ui.scope_id().with(("tb", i)), Sense::click());
        px(&p, br, GREY);
        let down = resp.is_pointer_button_down_on();
        if down {
            bevel_pressed(&p, br);
        } else {
            bevel_raised(&p, br);
        }
        let c = br.center() + if down { vec2(1.0, 1.0) } else { Vec2::ZERO };
        let s = Stroke::new(1.6, Color32::BLACK);
        match i {
            // rightmost first: [X], [□], [_]
            0 => {
                p.line_segment([c + vec2(-3.5, -3.5), c + vec2(3.5, 3.5)], s);
                p.line_segment([c + vec2(-3.5, 3.5), c + vec2(3.5, -3.5)], s);
                act.close |= resp.clicked();
            }
            1 => {
                let r = Rect::from_center_size(c, vec2(9.0, 8.0));
                p.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(1.0, Color32::BLACK),
                    egui::StrokeKind::Inside,
                );
                px(
                    &p,
                    Rect::from_min_max(r.min, pos2(r.right(), r.top() + 2.0)),
                    Color32::BLACK,
                );
                act.maximize |= resp.clicked();
            }
            _ => {
                p.line_segment(
                    [c + vec2(-3.5, 3.0), c + vec2(3.0, 3.0)],
                    Stroke::new(2.0, Color32::BLACK),
                );
                act.minimize |= resp.clicked();
            }
        }
    }
    act
}

/// Win98 tab strip; returns the clicked index.
pub fn tab_strip(ui: &mut Ui, rect: Rect, labels: &[&str], selected: usize) -> Option<usize> {
    let p = ui.painter().clone();
    let mut x = rect.left() + 2.0;
    let mut clicked = None;
    let mut sel_rect = None;
    let mut rects = Vec::new();
    for (i, l) in labels.iter().enumerate() {
        let w = ui.fonts_mut(|f| {
            f.layout_no_wrap((*l).to_string(), chrome(13.0), Color32::BLACK)
                .size()
                .x
        }) + 28.0;
        let r = Rect::from_min_max(pos2(x, rect.top() + 2.0), pos2(x + w, rect.bottom()));
        rects.push(r);
        x += w;
        if i == selected {
            sel_rect = Some(r);
        }
        if ui
            .interact(r, ui.scope_id().with(("tab", i)), Sense::click())
            .clicked()
        {
            clicked = Some(i);
        }
    }
    // the page's top edge
    px(
        &p,
        Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - 1.0),
            pos2(rect.right(), rect.bottom()),
        ),
        WHITE,
    );
    for (i, (r, l)) in rects.iter().zip(labels).enumerate() {
        let r = if i == selected {
            r.expand2(vec2(2.0, 0.0))
                .with_min_y(rect.top())
                .with_max_y(rect.bottom() + 1.0)
        } else {
            *r
        };
        px(&p, r, GREY);
        px(
            &p,
            Rect::from_min_max(
                pos2(r.left() + 2.0, r.top()),
                pos2(r.right() - 2.0, r.top() + 1.0),
            ),
            WHITE,
        );
        px(
            &p,
            Rect::from_min_max(
                pos2(r.left(), r.top() + 2.0),
                pos2(r.left() + 1.0, r.bottom()),
            ),
            WHITE,
        );
        px(
            &p,
            Rect::from_min_max(
                pos2(r.left() + 1.0, r.top() + 1.0),
                pos2(r.left() + 2.0, r.top() + 2.0),
            ),
            WHITE,
        );
        px(
            &p,
            Rect::from_min_max(
                pos2(r.right() - 1.0, r.top() + 2.0),
                pos2(
                    r.right(),
                    r.bottom() - if i == selected { 1.0 } else { 0.0 },
                ),
            ),
            DARK,
        );
        px(
            &p,
            Rect::from_min_max(
                pos2(r.right() - 2.0, r.top() + 1.0),
                pos2(r.right() - 1.0, r.bottom()),
            ),
            SHADOW,
        );
        let bold = i == selected;
        let c = r.center() + vec2(0.0, if bold { -1.0 } else { 1.0 });
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            *l,
            chrome(13.0),
            Color32::BLACK,
        );
        if bold {
            p.text(
                c + vec2(0.6, 0.0),
                egui::Align2::CENTER_CENTER,
                *l,
                chrome(13.0),
                Color32::BLACK,
            );
        }
    }
    let _ = sel_rect;
    clicked
}

/// A sunken-etched group box with its title notched into the top border. Content gets the inner area.
pub fn group_box<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let avail = ui.available_rect_before_wrap();
    let top = avail.top() + 8.0;
    let inner_max = Rect::from_min_max(
        pos2(avail.left() + 8.0, top + 12.0),
        pos2(avail.right() - 8.0, avail.bottom()),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner_max)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_width(inner_max.width());
    let r = add(&mut child);
    let used = child.min_rect();
    let frame = Rect::from_min_max(
        pos2(avail.left(), top),
        pos2(avail.right(), used.bottom() + 9.0),
    );
    let p = ui.painter();
    etched_rect(p, frame);
    let g = p.layout_no_wrap(title.to_string(), chrome(13.0), Color32::BLACK);
    let tr = Rect::from_min_size(
        pos2(frame.left() + 9.0, frame.top() - g.size().y / 2.0),
        g.size() + vec2(6.0, 0.0),
    );
    px(p, tr, GREY);
    p.galley(tr.min + vec2(3.0, 0.0), g.clone(), Color32::BLACK);
    p.galley(tr.min + vec2(3.6, 0.0), g, Color32::BLACK); // faux bold
    ui.allocate_rect(
        Rect::from_min_max(avail.min, frame.max + vec2(0.0, 2.0)),
        Sense::hover(),
    );
    r
}

// ------------------------------------------------------------------------------------- CRT

/// A black CRT screen in a sunken bezel: content, then scanlines and a vignette over it.
/// `min_height` lets panes fill a column.
pub fn crt_pane<R>(ui: &mut Ui, min_height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let avail = ui.available_rect_before_wrap();
    let bg = ui.painter().add(egui::Shape::Noop);
    let margin = vec2(10.0, 7.0);
    let inner_max = Rect::from_min_max(
        avail.min + vec2(2.0, 2.0) + margin,
        avail.max - vec2(2.0, 2.0) - margin,
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner_max)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_width(inner_max.width());
    let r = add(&mut child);
    let bottom = (child.min_rect().bottom() + margin.y + 2.0).max(avail.top() + min_height);
    let rect = Rect::from_min_max(avail.min, pos2(avail.right(), bottom));
    ui.painter()
        .set(bg, egui::Shape::rect_filled(rect.shrink(2.0), 0.0, CRT_BG));
    crt_overlay(ui.painter(), rect.shrink(2.0));
    bevel_sunken(ui.painter(), rect);
    ui.allocate_rect(rect, Sense::hover());
    r
}

/// Scanlines, a faint phosphor bloom at the top and a vignette, drawn over the CRT content.
pub fn crt_overlay(p: &Painter, r: Rect) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let line = Color32::from_rgba_unmultiplied(0, 0, 0, 70);
    let mut y = r.top() + 1.0;
    while y < r.bottom() {
        px(
            &p,
            Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), y + 1.0)),
            line,
        );
        y += 3.0;
    }
    let v = (r.width().min(r.height()) * 0.18).clamp(10.0, 60.0);
    let dark = Color32::from_rgba_unmultiplied(0, 0, 0, 120);
    let clear = Color32::TRANSPARENT;
    // top, bottom, left, right
    gradient_quad(
        &p,
        [
            r.left_top(),
            r.right_top(),
            r.right_top() + vec2(0.0, v),
            r.left_top() + vec2(0.0, v),
        ],
        [dark, dark, clear, clear],
    );
    gradient_quad(
        &p,
        [
            r.left_bottom() - vec2(0.0, v),
            r.right_bottom() - vec2(0.0, v),
            r.right_bottom(),
            r.left_bottom(),
        ],
        [clear, clear, dark, dark],
    );
    gradient_quad(
        &p,
        [
            r.left_top(),
            r.left_top() + vec2(v, 0.0),
            r.left_bottom() + vec2(v, 0.0),
            r.left_bottom(),
        ],
        [dark, clear, clear, dark],
    );
    gradient_quad(
        &p,
        [
            r.right_top() - vec2(v, 0.0),
            r.right_top(),
            r.right_bottom(),
            r.right_bottom() - vec2(v, 0.0),
        ],
        [clear, dark, dark, clear],
    );
}

/// Phosphor text with a soft glow: a few dim, offset copies under the bright one. Returns its rect.
pub fn glow_text(
    p: &Painter,
    pos: Pos2,
    align: egui::Align2,
    text: &str,
    font: FontId,
    color: Color32,
) -> Rect {
    let g = p.layout_no_wrap(text.to_string(), font, color);
    let rect = align.anchor_size(pos, g.size());
    let wide = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 14);
    let halo = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 40);
    for d in [
        vec2(-2.0, 0.0),
        vec2(2.0, 0.0),
        vec2(0.0, -2.0),
        vec2(0.0, 2.0),
    ] {
        p.galley_with_override_text_color(rect.min + d, g.clone(), wide);
    }
    for d in [
        vec2(-1.0, 0.0),
        vec2(1.0, 0.0),
        vec2(0.0, -1.0),
        vec2(0.0, 1.0),
    ] {
        p.galley_with_override_text_color(rect.min + d, g.clone(), halo);
    }
    p.galley(rect.min, g, color);
    rect
}

/// A line of phosphor text as a widget.
pub fn crt_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    crt_label_sized(ui, text, color, CRT_SIZE)
}

pub fn crt_label_sized(ui: &mut Ui, text: &str, color: Color32, size: f32) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), crt(size), color);
    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    glow_text(
        ui.painter(),
        rect.min,
        egui::Align2::LEFT_TOP,
        text,
        crt(size),
        color,
    );
    resp
}

/// Wrapped dim help text.
pub fn crt_wrapped(ui: &mut Ui, text: &str, color: Color32, size: f32) {
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_string(), crt(size), color, w);
    let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(rect.min, g, color);
}

/// `> LABEL ......... VALUE` with dot leaders across `width`.
pub fn leader_line(label: &str, value: &str, chars: usize) -> String {
    let head = format!("> {label} ");
    let tail = format!(" {value}");
    let n = chars
        .saturating_sub(head.chars().count() + tail.chars().count())
        .max(2);
    format!("{head}{}{tail}", ".".repeat(n))
}

/// Width of one CRT character at `size`.
pub fn char_width(ui: &Ui, size: f32) -> f32 {
    ui.fonts_mut(|f| f.glyph_width(&crt(size), '0'))
}

/// A green bar meter (▮▮▮▯▯) that acts as a slider over 0..1. Click/drag to set; ←/→ when hovered.
/// `steps` quantises the value (0 = continuous).
pub fn meter_slider(
    ui: &mut Ui,
    frac: &mut f32,
    width: f32,
    blocks: usize,
    steps: usize,
) -> Response {
    let h = 14.0;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, h + 4.0), Sense::click_and_drag());
    let bar = Rect::from_center_size(rect.center(), vec2(width, h));
    let old = *frac;
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
            *frac = ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        }
    }
    if resp.hovered() {
        let step = if steps > 0 {
            1.0 / steps as f32
        } else {
            1.0 / blocks as f32
        };
        ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowRight) {
                *frac = (*frac + step).min(1.0);
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                *frac = (*frac - step).max(0.0);
            }
        });
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if steps > 0 {
        *frac = (*frac * steps as f32).round() / steps as f32;
    }
    if (*frac - old).abs() > 1e-6 {
        resp.mark_changed();
    }
    let p = ui.painter();
    let gap = 2.0;
    let bw = (bar.width() - gap * (blocks as f32 - 1.0)) / blocks as f32;
    let lit = *frac * blocks as f32;
    let hot = resp.hovered() || resp.dragged();
    for i in 0..blocks {
        let x = bar.left() + i as f32 * (bw + gap);
        let b = Rect::from_min_size(pos2(x, bar.top()), vec2(bw, h));
        let fill = (lit - i as f32).clamp(0.0, 1.0);
        if fill > 0.0 {
            let lit_r = Rect::from_min_size(b.min, vec2(bw * fill, h));
            p.rect_filled(
                lit_r.expand(1.0),
                0.0,
                Color32::from_rgba_unmultiplied(0x33, 0xff, 0x66, 40),
            );
            p.rect_filled(lit_r, 0.0, if hot { GREEN_HOT } else { GREEN });
        }
        if fill < 1.0 {
            p.rect_stroke(
                b.shrink(0.5),
                0.0,
                Stroke::new(1.0, FAINT.gamma_multiply(1.6)),
                egui::StrokeKind::Inside,
            );
        }
    }
    resp
}

/// A Win98-shaped square checkbox, in phosphor: sunken black box, green ✓ (drawn, not a glyph).
pub fn crt_check(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), crt(CRT_SIZE), GREEN);
    let size = vec2(13.0 + 8.0 + g.size().x, g.size().y.max(16.0));
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let b = Rect::from_min_size(pos2(rect.left(), rect.center().y - 6.5), vec2(13.0, 13.0));
    let p = ui.painter();
    px(p, b, CRT_BG);
    p.rect_stroke(
        b,
        0.0,
        Stroke::new(1.0, if resp.hovered() { GREEN } else { DIM }),
        egui::StrokeKind::Inside,
    );
    if *on {
        let c = b.center();
        let pts = vec![
            c + vec2(-3.5, 0.0),
            c + vec2(-1.0, 2.5),
            c + vec2(3.5, -2.5),
        ];
        p.add(egui::Shape::line(pts, Stroke::new(2.0, GREEN_HOT)));
    }
    glow_text(
        p,
        pos2(b.right() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        crt(CRT_SIZE),
        if *on { GREEN } else { DIM },
    );
    resp
}

/// A radio button `(•) label`.
pub fn crt_radio(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), crt(CRT_SIZE), GREEN);
    let size = vec2(12.0 + 6.0 + g.size().x, g.size().y.max(16.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let c = pos2(rect.left() + 6.0, rect.center().y);
    let p = ui.painter();
    p.circle(
        c,
        5.5,
        CRT_BG,
        Stroke::new(1.0, if resp.hovered() { GREEN } else { DIM }),
    );
    if selected {
        p.circle_filled(c, 2.5, GREEN_HOT);
    }
    glow_text(
        p,
        pos2(c.x + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        crt(CRT_SIZE),
        if selected { GREEN } else { DIM },
    );
    resp
}

/// A small inline phosphor button, e.g. `[↺]`.
pub fn crt_button(ui: &mut Ui, label: &str, color: Color32) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), crt(CRT_SIZE), color);
    let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(10.0, 2.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 0.0, color);
        p.galley_with_override_text_color(rect.min + vec2(5.0, 1.0), g, CRT_BG);
    } else {
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, color.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        p.galley(rect.min + vec2(5.0, 1.0), g, color);
    }
    resp
}

/// The status bar: sunken panes with chrome text. `panes` are (text, width; ≤0 = fill).
/// A ⚠ sign (yellow triangle, black "!") centred at `c`, `h` px tall. Drawn: the fonts lack the glyph.
pub fn warning_sign(p: &Painter, c: Pos2, h: f32) {
    let w = h * 0.58;
    p.add(egui::Shape::convex_polygon(
        vec![
            c + vec2(0.0, -h / 2.0),
            c + vec2(w, h / 2.0),
            c + vec2(-w, h / 2.0),
        ],
        Color32::from_rgb(0xff, 0xd4, 0x00),
        Stroke::new(1.0, Color32::BLACK),
    ));
    p.text(
        c + vec2(0.0, h * 0.12),
        egui::Align2::CENTER_CENTER,
        "!",
        chrome(h * 0.62),
        Color32::BLACK,
    );
}

/// Panes are `(text, width, colour)`: width ≤ 0 fills the rest; colour `Some` = a highlighted warning pane.
pub fn status_bar(ui: &mut Ui, rect: Rect, panes: &[(String, f32, Option<Color32>)]) {
    let p = ui.painter();
    px(p, rect, GREY);
    px(
        p,
        Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + 1.0)),
        WHITE,
    );
    let fixed: f32 = panes.iter().map(|(_, w, _)| w.max(0.0)).sum();
    let fill = (rect.width() - 4.0 - fixed - 3.0 * panes.len() as f32).max(40.0);
    let mut x = rect.left() + 2.0;
    for (text, w, color) in panes {
        let w = if *w <= 0.0 { fill } else { *w };
        let r = Rect::from_min_max(pos2(x, rect.top() + 3.0), pos2(x + w, rect.bottom() - 2.0));
        if color.is_some() {
            px(p, r, INFO_YELLOW);
        }
        bevel_thin(p, r);
        let pc = p.with_clip_rect(r.shrink(2.0));
        let c = color.unwrap_or(Color32::BLACK);
        let mut at = pos2(r.left() + 4.0, r.center().y);
        if color.is_some() {
            warning_sign(&pc, pos2(at.x + 7.0, at.y), 12.0);
            at.x += 18.0;
        }
        pc.text(at, egui::Align2::LEFT_CENTER, text, chrome(12.5), c);
        if color.is_some() {
            // Faux bold.
            pc.text(
                at + vec2(0.6, 0.0),
                egui::Align2::LEFT_CENTER,
                text,
                chrome(12.5),
                c,
            );
        }
        x += w + 3.0;
    }
    // size grip
    for i in 0..3 {
        let o = 3.0 + i as f32 * 4.0;
        let br = rect.right_bottom() - vec2(2.0, 2.0);
        p.line_segment(
            [br - vec2(o, 0.0), br - vec2(0.0, o)],
            Stroke::new(1.0, SHADOW),
        );
        p.line_segment(
            [br - vec2(o - 1.0, 0.0), br - vec2(0.0, o - 1.0)],
            Stroke::new(1.0, WHITE),
        );
    }
}

/// Fill a rect with the Win98 face colour.
pub fn face(p: &Painter, r: Rect) {
    px(p, r, GREY);
}

/// A white sunken field (Win98 list/tree box).
pub fn white_field(p: &Painter, r: Rect) {
    px(p, r, WHITE);
    bevel_sunken(p, r);
}

/// Dotted line (tree views).
pub fn dotted(p: &Painter, a: Pos2, b: Pos2, c: Color32) {
    let len = a.distance(b);
    let dir = (b - a) / len.max(1.0);
    // A mesh is not feathered, so 1-px dots stay crisp.
    let mut m = Mesh::default();
    let mut t = 0.0;
    while t <= len {
        let q = a + dir * t;
        m.add_colored_rect(
            Rect::from_min_size(pos2(q.x.floor(), q.y.floor()), vec2(1.0, 1.0)),
            c,
        );
        t += 2.0;
    }
    p.add(m);
}

/// Linear RGB (palette values, may exceed 1) → display colour.
pub fn linear_to_color(rgb: [f32; 3]) -> Color32 {
    let enc = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        let s = if x <= 0.003_130_8 {
            12.92 * x
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    Color32::from_rgb(enc(rgb[0]), enc(rgb[1]), enc(rgb[2]))
}
