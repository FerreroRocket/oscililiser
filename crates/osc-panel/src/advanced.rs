//! The Advanced tab: every key from the schema, a Win98 tree of sections, search, typed editors,
//! per-key reset, changed markers, restart badges and inline validation errors.

use crate::app::Panel;
use crate::model::{self, format_value};
use crate::theme::*;
use egui::{Color32, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use osc_settings::Setting;
use toml::Value;

pub fn ui(panel: &mut Panel, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let search_h = 30.0;
    let bottom_h = 34.0;
    let tree_w = 220.0;
    let search = Rect::from_min_size(area.min, vec2(area.width(), search_h));
    let tree = Rect::from_min_max(
        pos2(area.left(), search.bottom() + 6.0),
        pos2(area.left() + tree_w, area.bottom() - bottom_h),
    );
    let pane = Rect::from_min_max(
        pos2(tree.right() + 8.0, tree.top()),
        pos2(area.right(), tree.bottom()),
    );
    let bottom = Rect::from_min_max(pos2(area.left(), area.bottom() - bottom_h + 6.0), area.max);

    search_row(panel, ui, search);
    let schema: Vec<Setting> = panel.settings.schema().to_vec();
    let hits = model::filter(&schema, &panel.search);
    tree_view(panel, ui, tree, &schema, &hits);
    key_pane(panel, ui, pane, &schema, &hits);
    bottom_row(panel, ui, bottom);
}

fn search_row(panel: &mut Panel, ui: &mut Ui, rect: Rect) {
    let p = ui.painter().clone();
    p.text(
        pos2(rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        "Find key or help text:",
        chrome(13.0),
        Color32::BLACK,
    );
    let field = Rect::from_min_max(
        pos2(rect.left() + 150.0, rect.top() + 2.0),
        pos2(rect.right() - 200.0, rect.bottom() - 2.0),
    );
    p.rect_filled(field, 0.0, CRT_BG);
    let mut c = ui.new_child(UiBuilder::new().max_rect(field.shrink2(vec2(6.0, 3.0))));
    c.horizontal(|ui| {
        crt_label(ui, "SEARCH>", DIM);
        ui.add(
            egui::TextEdit::singleline(&mut panel.search)
                .id(egui::Id::unique("adv-search"))
                .font(crt(CRT_SIZE))
                .text_color(GREEN_HOT)
                .frame(egui::Frame::NONE)
                .desired_width(ui.available_width())
                .hint_text(
                    egui::RichText::new("e.g. contrast, strobe, delay")
                        .color(FAINT.gamma_multiply(2.0)),
                ),
        );
    });
    crt_overlay(&p, field);
    bevel_sunken(&p, field);
    let n = if panel.search.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{} matches",
            model::filter(panel.settings.schema(), &panel.search).len()
        )
    };
    p.text(
        pos2(field.right() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        n,
        chrome(13.0),
        Color32::BLACK,
    );
    let clear = Rect::from_min_size(
        pos2(rect.right() - 80.0, rect.top() + 3.0),
        vec2(80.0, rect.height() - 6.0),
    );
    let mut cc = ui.new_child(UiBuilder::new().max_rect(clear));
    if win_button(&mut cc, "Clear", clear.size(), !panel.search.is_empty()).clicked() {
        panel.search.clear();
    }
}

fn tree_view(panel: &mut Panel, ui: &mut Ui, rect: Rect, schema: &[Setting], hits: &[usize]) {
    let p = ui.painter().clone();
    white_field(&p, rect);
    let nodes = model::section_tree(schema);
    let searching = !panel.search.trim().is_empty();
    let inner = rect.shrink(3.0);
    let mut c = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    c.set_clip_rect(inner);
    {
        let v = c.visuals_mut();
        v.extreme_bg_color = LIGHT;
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.bg_fill = GREY;
            w.fg_stroke = Stroke::new(1.0, SHADOW);
        }
    }
    egui::ScrollArea::vertical()
        .id_salt("tree")
        .auto_shrink([false, false])
        .show(&mut c, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let row_h = 18.0;
            for (i, n) in nodes.iter().enumerate() {
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let p = ui.painter();
                let x0 = r.left() + 6.0 + n.depth as f32 * 16.0;
                let cy = r.center().y;
                // Dotted connectors: elbow into this node, and the trunk down to the next sibling.
                if n.depth > 0 {
                    let px_ = x0 - 10.0;
                    dotted(p, pos2(px_, r.top()), pos2(px_, cy), SHADOW);
                    dotted(p, pos2(px_, cy), pos2(x0 - 2.0, cy), SHADOW);
                    let more_siblings = nodes[i + 1..]
                        .iter()
                        .take_while(|m| m.depth >= n.depth)
                        .any(|m| m.depth == n.depth);
                    if more_siblings {
                        dotted(p, pos2(px_, cy), pos2(px_, r.bottom()), SHADOW);
                    }
                }
                // Ancestor trunks.
                for d in 1..n.depth {
                    let anc_x = r.left() + 6.0 + d as f32 * 16.0 - 10.0;
                    let continues = nodes[i + 1..]
                        .iter()
                        .take_while(|m| m.depth >= d)
                        .any(|m| m.depth == d);
                    if continues {
                        dotted(p, pos2(anc_x, r.top()), pos2(anc_x, r.bottom()), SHADOW);
                    }
                }
                let has_children = nodes.get(i + 1).is_some_and(|m| m.depth > n.depth);
                // Folder icon.
                let icon = Rect::from_min_size(pos2(x0, cy - 5.0), vec2(14.0, 10.0));
                let folder = if has_children || n.depth == 0 {
                    Color32::from_rgb(0xff, 0xe0, 0x7a)
                } else {
                    Color32::from_rgb(0xe8, 0xe8, 0xe8)
                };
                p.rect_filled(icon, 0.0, folder);
                p.rect_filled(
                    Rect::from_min_size(icon.min - vec2(0.0, 2.0), vec2(6.0, 2.0)),
                    0.0,
                    folder,
                );
                p.rect_stroke(
                    icon,
                    0.0,
                    Stroke::new(1.0, Color32::from_rgb(0x80, 0x80, 0x00)),
                    egui::StrokeKind::Inside,
                );
                let count = if searching {
                    hits.iter()
                        .filter(|&&h| model::in_section(&schema[h], &n.section))
                        .count()
                } else {
                    0
                };
                let label = if searching {
                    format!("{} ({count})", n.label)
                } else {
                    n.label.clone()
                };
                let g = p.layout_no_wrap(label, chrome(13.0), Color32::BLACK);
                let tr = Rect::from_min_size(pos2(x0 + 18.0, cy - g.size().y / 2.0), g.size())
                    .expand2(vec2(2.0, 0.0));
                let selected = !searching && panel.section == n.section;
                let dim = searching && count == 0;
                if selected {
                    p.rect_filled(tr, 0.0, NAVY);
                    p.galley_with_override_text_color(tr.min + vec2(2.0, 0.0), g, Color32::WHITE);
                } else {
                    p.galley_with_override_text_color(
                        tr.min + vec2(2.0, 0.0),
                        g,
                        if dim { SHADOW } else { Color32::BLACK },
                    );
                }
                if resp.clicked() {
                    panel.section = n.section.clone();
                    panel.search.clear();
                }
            }
        });
}

fn key_pane(panel: &mut Panel, ui: &mut Ui, rect: Rect, schema: &[Setting], hits: &[usize]) {
    let p = ui.painter().clone();
    let screen = rect.shrink(2.0);
    p.rect_filled(screen, 0.0, CRT_BG);
    let searching = !panel.search.trim().is_empty();
    let mut rows: Vec<&Setting> = if searching {
        hits.iter().map(|&i| &schema[i]).collect()
    } else {
        schema
            .iter()
            .filter(|s| model::in_section(s, &panel.section))
            .collect()
    };
    // Long sections (`[show.desk]`) are shown by sub-group; sections stay in schema order.
    let first: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for s in &rows {
            if !v.contains(&s.section) {
                v.push(s.section.clone());
            }
        }
        v
    };
    rows.sort_by_key(|s| {
        (
            first.iter().position(|x| *x == s.section),
            model::key_group(&s.section, &s.key).map_or(0, |(i, _)| i),
        )
    });
    let jump = panel.group_jump.take();
    let inner = screen.shrink2(vec2(10.0, 6.0));
    let mut c = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    c.set_clip_rect(screen);
    egui::ScrollArea::vertical()
        .id_salt(("keys", searching, panel.section.clone()))
        .auto_shrink([false, false])
        .show(&mut c, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if rows.is_empty() {
                crt_label(ui, "> NO MATCHES_", AMBER);
            }
            let mut last_section: Option<&str> = None;
            let mut last_group: Option<usize> = None;
            for s in rows {
                if last_section != Some(s.section.as_str()) {
                    if last_section.is_some() {
                        ui.add_space(8.0);
                    }
                    last_section = Some(&s.section);
                    let title = if s.section.is_empty() {
                        "(top level)".to_string()
                    } else {
                        s.section.to_uppercase()
                    };
                    crt_label_sized(ui, &format!("══ [{title}] ══"), GREEN_HOT, 22.0);
                    if !s.section_help.is_empty() {
                        crt_wrapped(ui, &s.section_help, DIM, 17.0);
                    }
                    last_group = None;
                    if s.section == model::DESK_SECTION && !searching {
                        group_chips(panel, ui, schema);
                    }
                    if s.section.starts_with(model::RIG_SECTION_PREFIX)
                        && first.first() == Some(&s.section)
                        && crt_button(ui, "Rig editor on the Show tab >", GREEN)
                            .on_hover_text("The stage diagram, the grid and the presets")
                            .clicked()
                    {
                        panel.tab = crate::app::Tab::Show;
                    }
                    ui.add_space(4.0);
                }
                if let Some((gi, g)) = model::key_group(&s.section, &s.key)
                    && last_group != Some(gi)
                {
                    last_group = Some(gi);
                    ui.add_space(4.0);
                    let r =
                        crt_label_sized(ui, &format!("── {} ──", g.to_uppercase()), AMBER, 19.0);
                    if jump == Some(gi) {
                        ui.scroll_to_rect(r.rect.expand(4.0), Some(egui::Align::TOP));
                    }
                    ui.add_space(2.0);
                }
                key_row(panel, ui, s);
            }
            ui.add_space(8.0);
        });
    crt_overlay(&p, screen);
    bevel_sunken(&p, rect);
}

/// One-click jumps to the sub-groups of `[show.desk]`.
fn group_chips(panel: &mut Panel, ui: &mut Ui, schema: &[Setting]) {
    let used: Vec<usize> = (0..model::DESK_GROUPS.len())
        .filter(|&i| {
            schema
                .iter()
                .filter(|s| s.section == model::DESK_SECTION)
                .any(|s| model::key_group(&s.section, &s.key).is_some_and(|(g, _)| g == i))
        })
        .collect();
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        crt_label_sized(ui, "JUMP>", DIM, 17.0);
        for i in used {
            if crt_button(ui, model::DESK_GROUPS[i], GREEN)
                .on_hover_text("Scroll to this group (the search box matches group names too)")
                .clicked()
            {
                panel.group_jump = Some(i);
            }
        }
    });
}

fn key_row(panel: &mut Panel, ui: &mut Ui, s: &Setting) {
    let value = panel
        .settings
        .get(&s.path)
        .unwrap_or_else(|| s.default.clone());
    let overridden = panel.settings.is_overridden(&s.path);
    let has_error = panel.errors.contains_key(&s.path);
    let key_w = 250.0;
    let stored = format_value(&value);
    let long = matches!(value, Value::Array(_)) && stored.len() > 34;
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(key_w, 20.0), Sense::hover());
        let name = format!("> {}", s.key.to_uppercase());
        let color = if has_error {
            RED
        } else if overridden {
            GREEN_HOT
        } else {
            GREEN
        };
        let tr = glow_text(
            &ui.painter().with_clip_rect(r),
            r.left_center(),
            egui::Align2::LEFT_CENTER,
            &name,
            crt(CRT_SIZE),
            color,
        );
        if overridden {
            glow_text(
                ui.painter(),
                pos2(tr.right() + 3.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                "*",
                crt(CRT_SIZE),
                AMBER,
            );
        } else if tr.right() + 12.0 < r.right() {
            // dot leaders to the editor
            let dots_x = tr.right() + 8.0;
            let mut x = dots_x;
            while x < r.right() - 6.0 {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(x, r.center().y + 4.0), vec2(2.0, 2.0)),
                    0.0,
                    FAINT.gamma_multiply(2.0),
                );
                x += 6.0;
            }
        }
        resp.on_hover_text(format!("{}\ndefault: {}", s.path, format_value(&s.default)));
        if !long {
            editor(panel, ui, s, &value, &stored, 170.0);
        }
        if overridden
            && crt_button(ui, "↺", AMBER)
                .on_hover_text(format!("Reset to default ({})", format_value(&s.default)))
                .clicked()
        {
            panel.reset_key(&s.path);
        }
        if s.restart {
            let g = ui
                .painter()
                .layout_no_wrap("⟳ restart".into(), crt(16.0), AMBER);
            let (r, resp) = ui.allocate_exact_size(g.size() + vec2(8.0, 2.0), Sense::hover());
            ui.painter().rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, AMBER.gamma_multiply(0.7)),
                egui::StrokeKind::Inside,
            );
            ui.painter().galley(r.min + vec2(4.0, 1.0), g, AMBER);
            resp.on_hover_text("Changing this restarts the visualiser");
        }
    });
    if long {
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            let w = ui.available_width() - 10.0;
            editor(panel, ui, s, &value, &stored, w);
        });
    }
    let help = if s.help.is_empty() {
        model::fallback_help(s).unwrap_or_default()
    } else {
        s.help.clone()
    };
    if !help.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            crt_wrapped(ui, &help, DIM, 17.0);
        });
    }
    if let Some(e) = panel.errors.get(&s.path).cloned() {
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            crt_wrapped(ui, &format!("!! {e}"), RED, 18.0);
        });
    }
    ui.add_space(4.0);
}

fn editor(panel: &mut Panel, ui: &mut Ui, s: &Setting, value: &Value, stored: &str, width: f32) {
    if let Value::Boolean(b) = value {
        let mut on = *b;
        let label = if on { "ON " } else { "OFF" };
        if crt_check(ui, &mut on, label).changed() {
            let _ = panel.apply(&s.path, Value::Boolean(on));
        }
        ui.add_space(width - 60.0);
        return;
    }
    let mut text = panel
        .drafts
        .get(&s.path)
        .cloned()
        .unwrap_or_else(|| stored.to_string());
    let multiline = width > 200.0;
    let te = if multiline {
        egui::TextEdit::multiline(&mut text).desired_rows(1)
    } else {
        egui::TextEdit::singleline(&mut text)
    };
    let err = panel.errors.contains_key(&s.path);
    let resp = ui.add(
        te.id(egui::Id::unique(("edit", &s.path)))
            .font(crt(CRT_SIZE))
            .text_color(if err { RED } else { GREEN_HOT })
            .desired_width(width)
            .margin(vec2(4.0, 1.0)),
    );
    if err {
        ui.painter().rect_stroke(
            resp.rect,
            0.0,
            Stroke::new(1.0, RED),
            egui::StrokeKind::Inside,
        );
    }
    if resp.changed() {
        panel.drafts.insert(s.path.clone(), text.clone());
    }
    let enter = !multiline && resp.lost_focus();
    if (enter || (multiline && resp.lost_focus()))
        && let Some(t) = panel.drafts.get(&s.path).cloned()
    {
        if t.trim() == stored {
            panel.drafts.remove(&s.path);
            panel.errors.remove(&s.path);
        } else {
            panel.commit_text(&s.path, &t);
        }
    }
}

fn bottom_row(panel: &mut Panel, ui: &mut Ui, rect: Rect) {
    let mut c = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let n = panel
        .settings
        .schema()
        .iter()
        .filter(|s| panel.settings.is_overridden(&s.path))
        .count();
    if win_button(&mut c, "Reset all to defaults…", vec2(170.0, 26.0), n > 0).clicked() {
        panel.confirm_reset = true;
    }
    c.add_space(10.0);
    let loc = panel.settings.location();
    let txt = format!(
        "{n} key(s) changed  ·  * changed  ·  amber arrow resets  ·  restart badge = restarts visualiser  ·  {loc}"
    );
    c.label(
        egui::RichText::new(txt)
            .font(chrome(12.5))
            .color(Color32::BLACK),
    );
}
