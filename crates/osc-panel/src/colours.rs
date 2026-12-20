//! Phase 13: the Colours tab. Custom colour presets: per-element colours, an oscilloscope gradient with
//! a live preview, colour cycling and sound-colour rules, plus the Win98 colour picker dialog.
//!
//! The editor works on a copy (`ColorsState::draft`) of the selected preset. Every edit of a custom
//! preset is written through `Settings::set_preset` at once (validated; errors inline in red) and saved
//! to the file debounced, like the other tabs; the visualiser picks it up live. Built-in palettes are
//! read-only: editing one offers "Save as new preset".

use crate::app::{Dialog, DialogIcon, Panel, WARN_RED, dialog};
use crate::presets::{self as m, Selection};
use crate::theme::*;
use egui::ecolor::HsvaGamma;
use egui::{Color32, Mesh, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use osc_core::color::{
    ColorPreset, CycleStyle, CycleTrigger, ElementSlot, GradientMode, MAX_SOUND_RULES,
};

/// Text size inside the Colours tab's CRT panes (a little smaller than the Simple tab: there's more on it).
const SZ: f32 = 18.0;

/// What a colour picker dialog edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickTarget {
    Element(ElementSlot),
    Stop(usize),
    Cycle(usize),
    Rule(usize),
}

/// The open colour picker dialog.
#[derive(Debug, Clone)]
pub struct Picker {
    pub target: PickTarget,
    pub hsv: HsvaGamma,
    /// The hex field's text (may be mid-edit / invalid).
    pub hex: String,
    /// The colour when the dialog opened ("Color|Solid" box, Cancel).
    pub original: Color32,
    /// For elements: the base palette's colour ("Use base colour").
    pub base: Option<Color32>,
}

impl Picker {
    pub fn new(target: PickTarget, c: Color32, base: Option<Color32>) -> Picker {
        Picker {
            target,
            hsv: HsvaGamma::from(c),
            hex: m::to_hex(c),
            original: c,
            base,
        }
    }
    pub fn color(&self) -> Color32 {
        Color32::from(HsvaGamma { a: 1.0, ..self.hsv })
    }
    /// Set from the hex field. Returns whether it parsed.
    pub fn set_hex(&mut self, text: &str) -> bool {
        self.hex = text.to_string();
        match m::parse_hex(text) {
            Some(c) => {
                self.hsv = HsvaGamma::from(c);
                true
            }
            None => false,
        }
    }
    /// Set from the square / slider / basic colours (the hex field follows).
    pub fn set(&mut self, c: Color32) {
        self.hsv = HsvaGamma::from(c);
        self.hex = m::to_hex(c);
    }
}

/// Which name prompt is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// [New…]: a fresh preset based on the current built-in palette.
    New,
    /// "Save as new preset" from an edited built-in (keeps the edits).
    SaveAs,
    Duplicate,
    Rename,
}

#[derive(Debug, Clone)]
pub struct Prompt {
    pub kind: PromptKind,
    pub text: String,
}

/// The Colours tab's state.
#[derive(Debug, Clone, Default)]
pub struct ColorsState {
    /// The selection `draft` was loaded from.
    pub loaded: Option<Selection>,
    /// The working copy being edited.
    pub draft: ColorPreset,
    /// A built-in was edited (not saved: offer "Save as new preset").
    pub edited_builtin: bool,
    /// The latest validation error (shown in red).
    pub error: Option<String>,
    pub picker: Option<Picker>,
    pub prompt: Option<Prompt>,
    pub confirm_delete: bool,
    /// Selected gradient stop.
    pub stop_sel: Option<usize>,
    /// Gradient stop being dragged.
    pub stop_drag: Option<usize>,
    /// Left column's height last frame (the right pane matches it).
    left_h: f32,
}

// ------------------------------------------------------------------------------------- Panel actions

impl Panel {
    /// Reload the working copy if the selection changed (or was never loaded).
    pub fn colors_sync(&mut self) {
        let sel = m::current(self.settings.as_ref());
        if self.colors.loaded.as_ref() != Some(&sel) {
            self.colors.draft = m::load(self.settings.as_ref(), &sel);
            self.colors.loaded = Some(sel);
            self.colors.edited_builtin = false;
            self.colors.error = None;
            self.colors.stop_sel = None;
            self.colors.stop_drag = None;
            self.colors.picker = None;
        }
    }

    /// The current selection (after syncing).
    pub fn colors_selection(&mut self) -> Selection {
        self.colors_sync();
        self.colors.loaded.clone().expect("synced")
    }

    /// Activate a dropdown entry.
    pub fn colors_select(&mut self, sel: &Selection) {
        let mut err = None;
        for (k, v) in m::activation(sel) {
            if let Err(e) = self.apply(k, v) {
                err = Some(e);
            }
        }
        self.colors_sync();
        self.colors.error = err;
    }

    /// After any edit of the working copy: save a custom preset, or mark a built-in as edited.
    pub fn colors_commit(&mut self) {
        let sel = self.colors_selection();
        if sel.is_builtin() {
            self.colors.edited_builtin = true;
            return;
        }
        match m::commit(self.settings.as_mut(), &sel, &self.colors.draft) {
            Ok(()) => {
                self.colors.error = None;
                self.changed(&[m::PRESETS]);
            }
            Err(e) => self.colors.error = Some(e),
        }
    }

    /// Open a name prompt with a sensible default name.
    pub fn colors_prompt(&mut self, kind: PromptKind) {
        let sel = self.colors_selection();
        let existing = self.settings.presets();
        let text = match (&kind, &sel) {
            (PromptKind::Rename, Selection::Custom(n)) => n.clone(),
            (_, Selection::Custom(n)) => m::unique_name(&existing, &format!("{n}-copy")),
            (_, Selection::Builtin(p)) => {
                m::unique_name(&existing, &format!("{}-custom", m::palette_name(*p)))
            }
        };
        self.colors.prompt = Some(Prompt { kind, text });
    }

    /// The name prompt's OK. Returns an error to show in the prompt (it stays open), or closes it.
    pub fn colors_prompt_ok(&mut self) -> Result<(), String> {
        let Some(prompt) = self.colors.prompt.clone() else {
            return Ok(());
        };
        let name = prompt.text.trim().to_string();
        let sel = self.colors_selection();
        let existing = self.settings.presets();
        let except = match (&prompt.kind, &sel) {
            (PromptKind::Rename, Selection::Custom(n)) => Some(n.as_str()),
            _ => None,
        };
        if let Some(e) = m::name_problem(&existing, &name, except) {
            return Err(e);
        }
        let r = match (prompt.kind, &sel) {
            (PromptKind::Rename, Selection::Custom(old)) => self.settings.rename_preset(old, &name),
            (PromptKind::Rename, Selection::Builtin(_)) => Err("built-ins can't be renamed".into()),
            (kind, _) => {
                let preset = match kind {
                    PromptKind::New => m::builtin_preset(m::active_palette(self.settings.as_ref())),
                    _ => self.colors.draft.clone(),
                };
                m::create(self.settings.as_mut(), &name, &preset).map(|()| {
                    self.colors.draft = preset;
                })
            }
        };
        r?;
        self.changed(&[m::PRESETS, m::ACTIVE_PRESET]);
        // The draft already holds the new preset's content: keep it (and the editor state).
        self.colors.loaded = Some(Selection::Custom(name));
        self.colors.edited_builtin = false;
        self.colors.error = None;
        self.colors.prompt = None;
        Ok(())
    }

    /// Delete the selected custom preset (after the confirm dialog).
    pub fn colors_delete(&mut self) {
        self.colors.confirm_delete = false;
        if let Selection::Custom(n) = self.colors_selection() {
            match self.settings.delete_preset(&n) {
                Ok(()) => {
                    self.changed(&[m::PRESETS, m::ACTIVE_PRESET]);
                    self.colors_sync();
                }
                Err(e) => self.colors.error = Some(e),
            }
        }
    }

    /// Open the colour picker for `target`.
    pub fn colors_pick(&mut self, target: PickTarget) {
        let d = &self.colors.draft;
        let s = self.settings.as_ref();
        let (c, base) = match target {
            PickTarget::Element(slot) => (
                linear_to_color(m::element_color(s, d, slot)),
                Some(linear_to_color(m::base_color(s, d, slot))),
            ),
            PickTarget::Stop(i) => (
                d.scope
                    .stops
                    .get(i)
                    .map_or(Color32::WHITE, |x| m::display(&x.color)),
                None,
            ),
            PickTarget::Cycle(i) => (
                d.cycle.colors.get(i).map_or(Color32::WHITE, m::display),
                None,
            ),
            PickTarget::Rule(i) => (
                d.sounds
                    .get(i)
                    .map_or(Color32::WHITE, |r| m::display(&r.color)),
                None,
            ),
        };
        self.colors.picker = Some(Picker::new(target, c, base));
    }

    /// The picker's OK (`Some(colour)`) or "Use base colour" (`None`).
    pub fn colors_pick_done(&mut self, chosen: Option<Color32>) {
        let Some(p) = self.colors.picker.take() else {
            return;
        };
        let d = &mut self.colors.draft;
        let c = chosen.map(m::from_display);
        match (p.target, c) {
            (PickTarget::Element(slot), c) => *m::element_mut(&mut d.elements, slot) = c,
            (PickTarget::Stop(i), Some(c)) => {
                if let Some(s) = d.scope.stops.get_mut(i) {
                    s.color = c;
                }
            }
            (PickTarget::Cycle(i), Some(c)) => {
                if let Some(x) = d.cycle.colors.get_mut(i) {
                    *x = c;
                }
            }
            (PickTarget::Rule(i), Some(c)) => {
                if let Some(r) = d.sounds.get_mut(i) {
                    r.color = c;
                }
            }
            _ => return,
        }
        self.colors_commit();
    }
}

// ------------------------------------------------------------------------------------- page

pub fn ui(panel: &mut Panel, ui: &mut Ui) {
    let sel = panel.colors_selection();
    let area = ui.available_rect_before_wrap();
    let bar = Rect::from_min_size(area.min, vec2(area.width(), 26.0));
    preset_bar(panel, ui, bar, &sel);
    let mut top = bar.bottom() + 6.0;
    // Second row: read-only notice / save-as offer / validation error.
    let notice = notice_text(panel, &sel);
    if let Some((text, warn)) = notice {
        let r = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), 24.0));
        notice_bar(
            panel,
            ui,
            r,
            &text,
            warn,
            sel.is_builtin() && panel.colors.edited_builtin,
        );
        top = r.bottom() + 4.0;
    }
    let body = Rect::from_min_max(pos2(area.left(), top), area.max);
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let mut changed = false;
    egui::ScrollArea::vertical()
        .id_salt("colours-scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.set_width(ui.available_width() - 14.0);
            changed |= columns(panel, ui);
            ui.add_space(2.0);
            changed |= group_box(ui, "SOUND COLOURS — what you hear sets the colour", |ui| {
                crt_pane(ui, 0.0, |ui| sound_rules(panel, ui))
            });
        });
    if changed {
        panel.colors_commit();
    }
    // Delete removes the selected gradient stop (when no text field has the keyboard).
    if panel.colors.picker.is_none()
        && panel.colors.prompt.is_none()
        && let Some(i) = panel.colors.stop_sel
        && !ui.ctx().egui_wants_keyboard_input()
        && ui.input(|i| i.key_pressed(egui::Key::Delete))
        && m::remove_stop(&mut panel.colors.draft.scope.stops, i)
    {
        panel.colors.stop_sel = None;
        panel.colors_commit();
    }
    dialogs(panel, ui.ctx());
}

fn notice_text(panel: &Panel, sel: &Selection) -> Option<(String, bool)> {
    if let Some(e) = &panel.colors.error {
        return Some((e.clone(), true));
    }
    match sel {
        Selection::Builtin(p) if panel.colors.edited_builtin => Some((
            format!(
                "You edited the built-in {} palette. Built-ins are read-only: save your changes as a new preset.",
                m::palette_label(*p)
            ),
            false,
        )),
        _ => None,
    }
}

fn notice_bar(panel: &mut Panel, ui: &mut Ui, r: Rect, text: &str, warn: bool, save_as: bool) {
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, INFO_YELLOW);
    bevel_thin(&p, r);
    let btn_w = if save_as { 150.0 } else { 0.0 };
    let mut x = r.left() + 8.0;
    if warn {
        warning_sign(&p, pos2(x + 7.0, r.center().y), 13.0);
        x += 20.0;
    }
    let c = if warn { WARN_RED } else { Color32::BLACK };
    let pc = p.with_clip_rect(r.shrink(2.0).with_max_x(r.right() - btn_w - 8.0));
    pc.text(
        pos2(x, r.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        chrome(13.0),
        c,
    );
    if warn {
        pc.text(
            pos2(x + 0.6, r.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            chrome(13.0),
            c,
        );
    }
    if save_as {
        let br = Rect::from_min_size(
            pos2(r.right() - btn_w - 3.0, r.top() + 2.0),
            vec2(btn_w, r.height() - 4.0),
        );
        let mut cu = ui.new_child(UiBuilder::new().max_rect(br));
        if win_button(&mut cu, "Save as new preset…", br.size(), true).clicked() {
            panel.colors_prompt(PromptKind::SaveAs);
        }
    }
}

fn preset_bar(panel: &mut Panel, ui: &mut Ui, bar: Rect, sel: &Selection) {
    let p = ui.painter().clone();
    p.text(
        pos2(bar.left(), bar.center().y),
        egui::Align2::LEFT_CENTER,
        "Colour preset:",
        chrome(13.0),
        Color32::BLACK,
    );
    let combo = Rect::from_min_max(
        pos2(bar.left() + 96.0, bar.top() + 1.0),
        pos2(bar.left() + 360.0, bar.bottom() - 1.0),
    );
    p.rect_filled(combo, 0.0, CRT_BG);
    bevel_sunken(&p, combo);
    let mut c = ui.new_child(UiBuilder::new().max_rect(combo.shrink2(vec2(3.0, 2.0))));
    let mut pick: Option<Selection> = None;
    let choices = m::choices(panel.settings.as_ref());
    egui::ComboBox::from_id_salt("colour-preset")
        .selected_text(egui::RichText::new(sel.label()).color(GREEN_HOT))
        .width(combo.width() - 6.0)
        .truncate()
        .show_ui(&mut c, |ui| {
            let mut first_custom = true;
            for ch in &choices {
                if !ch.is_builtin() && first_custom {
                    first_custom = false;
                    ui.separator();
                }
                if ui.selectable_label(ch == sel, ch.label()).clicked() {
                    pick = Some(ch.clone());
                }
            }
        })
        .response
        .on_hover_text(
            "Built-in palettes (read-only) and your own presets.\ncolor.preset / director.palette",
        );
    if let Some(s) = pick
        && s != *sel
    {
        panel.colors_select(&s);
    }
    let custom = !sel.is_builtin();
    let mut x = combo.right() + 10.0;
    let buttons: [(&str, f32, bool, PromptKind); 3] = [
        ("New…", 64.0, true, PromptKind::New),
        ("Duplicate", 74.0, true, PromptKind::Duplicate),
        ("Rename…", 70.0, custom, PromptKind::Rename),
    ];
    for (label, w, enabled, kind) in buttons {
        let r = Rect::from_min_size(pos2(x, bar.top()), vec2(w, bar.height()));
        let mut cu = ui.new_child(UiBuilder::new().max_rect(r));
        let tip = match kind {
            PromptKind::New => "A new preset based on the current built-in palette",
            PromptKind::Duplicate => "Copy this preset (with any edits) under a new name",
            _ => "Rename this preset",
        };
        if win_button(&mut cu, label, r.size(), enabled)
            .on_hover_text(tip)
            .clicked()
        {
            let kind = if kind == PromptKind::Duplicate && !custom {
                PromptKind::SaveAs
            } else {
                kind
            };
            panel.colors_prompt(kind);
        }
        x += w + 4.0;
    }
    let r = Rect::from_min_size(pos2(x, bar.top()), vec2(64.0, bar.height()));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(r));
    if win_button(&mut cu, "Delete", r.size(), custom).clicked() {
        panel.colors.confirm_delete = true;
    }
    x += 72.0;
    let status = if custom {
        "Edits save automatically"
    } else {
        "Built-in: read-only"
    };
    p.with_clip_rect(Rect::from_min_max(pos2(x, bar.top()), bar.max))
        .text(
            pos2(bar.right(), bar.center().y),
            egui::Align2::RIGHT_CENTER,
            status,
            chrome(12.5),
            SHADOW,
        );
}

/// Elements + cycle (left), gradient (right). Returns whether anything changed.
fn columns(panel: &mut Panel, ui: &mut Ui) -> bool {
    let top = ui.cursor().top();
    let full = ui.available_width();
    let gap = 10.0;
    let lw = ((full - gap) * 0.46).floor();
    let left = Rect::from_min_size(pos2(ui.cursor().left(), top), vec2(lw, 4000.0));
    let right = Rect::from_min_size(pos2(left.right() + gap, top), vec2(full - lw - gap, 4000.0));
    let mut changed = false;
    let mut l = ui.new_child(
        UiBuilder::new()
            .max_rect(left)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    changed |= group_box(&mut l, "ELEMENTS", |ui| {
        crt_pane(ui, 0.0, |ui| elements(panel, ui))
    });
    l.add_space(2.0);
    changed |= group_box(&mut l, "COLOUR CYCLE", |ui| {
        crt_pane(ui, 0.0, |ui| cycle(panel, ui))
    });
    let lb = l.min_rect().bottom();
    panel.colors.left_h = lb - top;
    let mut r = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let want = (panel.colors.left_h - 31.0).max(0.0);
    changed |= group_box(&mut r, "OSCILLOSCOPE GRADIENT", |ui| {
        crt_pane(ui, want, |ui| gradient(panel, ui))
    });
    let bottom = lb.max(r.min_rect().bottom());
    ui.allocate_rect(
        Rect::from_min_max(pos2(left.left(), top), pos2(right.right(), bottom)),
        Sense::hover(),
    );
    changed
}

fn label(ui: &mut Ui, text: &str, color: Color32) -> egui::Response {
    crt_label_sized(ui, text, color, SZ)
}

fn hint(ui: &mut Ui, text: &str) {
    crt_wrapped(ui, text, DIM, 16.0);
}

/// A colour swatch: set = solid with a bright frame; from base = the base colour dimmed and hatched.
fn swatch(ui: &mut Ui, size: egui::Vec2, c: Color32, set: bool, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    paint_swatch(ui.painter(), rect, c, set);
    let border = if selected {
        GREEN_HOT
    } else if resp.hovered() {
        GREEN
    } else {
        DIM
    };
    ui.painter().rect_stroke(
        rect,
        0.0,
        Stroke::new(if selected { 2.0 } else { 1.0 }, border),
        egui::StrokeKind::Outside,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn paint_swatch(p: &egui::Painter, rect: Rect, c: Color32, set: bool) {
    if set {
        p.rect_filled(rect, 0.0, c);
    } else {
        p.rect_filled(rect, 0.0, CRT_BG);
        p.rect_filled(rect.shrink(1.0), 0.0, c.gamma_multiply(0.45));
        // Diagonal hatch = "from base".
        let pc = p.with_clip_rect(rect.shrink(1.0));
        let mut x = rect.left() - rect.height();
        while x < rect.right() {
            pc.line_segment(
                [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
                Stroke::new(1.5, Color32::from_black_alpha(150)),
            );
            x += 5.0;
        }
    }
}

// ------------------------------------------------------------------------------------- elements

fn elements(panel: &mut Panel, ui: &mut Ui) -> bool {
    let changed = false;
    let base = m::palette_label(panel.colors.draft.base);
    label(
        ui,
        &format!("> BASE PALETTE: {}", base.to_uppercase()),
        GREEN,
    )
    .on_hover_text("Every element you don't set takes its colour from this built-in palette.");
    ui.add_space(3.0);
    let w = ui.available_width();
    let col_w = (w - 8.0) / 2.0;
    let rows = ElementSlot::COUNT.div_ceil(2);
    let row_h = 20.0;
    let (grid, _) = ui.allocate_exact_size(vec2(w, rows as f32 * row_h), Sense::hover());
    let mut open = None;
    let mut reset = None;
    for (k, slot) in ElementSlot::ALL.into_iter().enumerate() {
        let (col, row) = (k / rows, k % rows);
        let cell = Rect::from_min_size(
            pos2(
                grid.left() + col as f32 * (col_w + 8.0),
                grid.top() + row as f32 * row_h,
            ),
            vec2(col_w, row_h),
        );
        let mut cu = ui.new_child(
            UiBuilder::new()
                .max_rect(cell)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let d = &panel.colors.draft;
        let set = d.elements.get(slot).is_some();
        let c = linear_to_color(m::element_color(panel.settings.as_ref(), d, slot));
        let resp = swatch(&mut cu, vec2(34.0, 14.0), c, set, false);
        cu.add_space(4.0);
        let name = m::element_label(slot);
        let lr = label(&mut cu, name, if set { GREEN_HOT } else { DIM });
        let tip = if set {
            format!(
                "{name}: {} (set)\nClick to change · right-click: back to base colour",
                m::to_hex(c)
            )
        } else {
            format!(
                "{name}: from base ({base}) {}\nClick to set your own colour",
                m::to_hex(c)
            )
        };
        let resp = resp.union(lr.interact(Sense::click())).on_hover_text(tip);
        if resp.clicked() {
            open = Some(slot);
        }
        if resp.secondary_clicked() && set {
            reset = Some(slot);
        }
    }
    ui.add_space(2.0);
    hint(ui, "Hatched = from base. Click a swatch to set it.");
    if let Some(slot) = open {
        panel.colors_pick(PickTarget::Element(slot));
    }
    if let Some(slot) = reset {
        *m::element_mut(&mut panel.colors.draft.elements, slot) = None;
        return true;
    }
    changed
}

// ------------------------------------------------------------------------------------- gradient

fn gradient(panel: &mut Panel, ui: &mut Ui) -> bool {
    let mut changed = false;
    let width = ui.available_width();
    ui.set_max_width(width);
    let scope_c = linear_to_color(m::element_color(
        panel.settings.as_ref(),
        &panel.colors.draft,
        ElementSlot::Scope,
    ));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 2.0);
        for (mode, name) in m::GRADIENT_MODES {
            let selected = panel.colors.draft.scope.mode == mode;
            if crt_radio(ui, selected, name).clicked() && !selected {
                m::set_mode(&mut panel.colors.draft, mode, scope_c);
                changed = true;
            }
        }
    });
    ui.add_space(4.0);
    let solid = panel.colors.draft.scope.mode == GradientMode::Solid;
    changed |= ui
        .scope(|ui| {
            if solid {
                ui.multiply_opacity(0.45);
            }
            gradient_bar(panel, ui)
        })
        .inner;
    ui.add_space(2.0);
    // Readout of the selected stop / how to use it.
    let stops = &panel.colors.draft.scope.stops;
    let text = match panel
        .colors
        .stop_sel
        .and_then(|i| stops.get(i).map(|s| (i, s)))
    {
        Some((i, s)) if !solid => format!(
            "> STOP {}/{} @ {:.2} {}  Del: remove",
            i + 1,
            stops.len(),
            s.at,
            m::to_hex(m::display(&s.color))
        ),
        _ if solid => "Solid: whole trace = Oscilloscope colour".into(),
        _ => "Click bar: add stop · drag: move · click: edit".into(),
    };
    label(
        ui,
        &text,
        if panel.colors.stop_sel.is_some() {
            GREEN
        } else {
            DIM
        },
    );
    ui.add_space(4.0);
    let h = (ui.available_height() - 40.0).clamp(110.0, 220.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    preview(ui.painter(), rect, &panel.colors.draft, scope_c, t);
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        label(ui, "QUICK:", DIM);
        for (i, (name, _, _)) in m::gradient_presets().iter().enumerate() {
            if small_button(ui, name).clicked() {
                m::apply_gradient_preset(&mut panel.colors.draft.scope, i);
                panel.colors.stop_sel = None;
                changed = true;
            }
        }
    });
    changed
}

/// A compact phosphor button.
fn small_button(ui: &mut Ui, text: &str) -> egui::Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), crt(17.0), GREEN);
    let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(12.0, 3.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 0.0, GREEN);
        p.galley_with_override_text_color(rect.min + vec2(6.0, 1.5), g, CRT_BG);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else {
        p.rect_stroke(rect, 0.0, Stroke::new(1.0, DIM), egui::StrokeKind::Inside);
        p.galley(rect.min + vec2(6.0, 1.5), g, GREEN);
    }
    resp
}

/// The gradient bar with draggable stop handles underneath.
fn gradient_bar(panel: &mut Panel, ui: &mut Ui) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click_and_drag());
    let bar = Rect::from_min_size(rect.min + vec2(7.0, 1.0), vec2(w - 14.0, 20.0));
    let handles_y = bar.bottom() + 1.0;
    let st = &mut panel.colors;
    let frac = |x: f32| ((x - bar.left()) / bar.width()).clamp(0.0, 1.0);
    let tol = 7.0 / bar.width();
    let near = |stops: &[osc_core::color::GradientStop], pos: egui::Pos2| {
        (pos.y >= bar.top() - 2.0).then(|| m::hit_stop(stops, frac(pos.x), tol))?
    };
    let mut changed = false;
    let stops = &mut st.draft.scope.stops;
    if resp.drag_started()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        st.stop_drag = near(stops, pos);
        if st.stop_drag.is_some() {
            st.stop_sel = st.stop_drag;
        }
    }
    if resp.dragged()
        && let (Some(i), Some(pos)) = (st.stop_drag, resp.interact_pointer_pos())
    {
        let j = m::move_stop(stops, i, frac(pos.x));
        st.stop_drag = Some(j);
        st.stop_sel = Some(j);
        changed = true;
    }
    if resp.drag_stopped() {
        st.stop_drag = None;
    }
    let mut pick = None;
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        match near(stops, pos) {
            Some(i) => {
                st.stop_sel = Some(i);
                pick = Some(i);
            }
            None if pos.y <= bar.bottom() => {
                if let Some(i) = m::add_stop(stops, frac(pos.x)) {
                    st.stop_sel = Some(i);
                    changed = true;
                }
            }
            None => st.stop_sel = None,
        }
    }
    if resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some(i) = near(stops, pos)
        && m::remove_stop(stops, i)
    {
        st.stop_sel = None;
        changed = true;
    }
    let hover_stop = resp.hover_pos().and_then(|pos| near(stops, pos));
    resp.on_hover_text(format!(
        "Click the bar to add a stop (max {}), drag a stop to move it,\nclick a stop to edit its colour, right-click or Delete removes it (min 2).",
        osc_core::color::MAX_GRADIENT_STOPS
    ));
    if hover_stop.is_some() || st.stop_drag.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }

    // Paint: sunken frame, gradient in 96 slices, handles.
    let p = ui.painter();
    p.rect_filled(bar, 0.0, CRT_BG);
    let n = 96;
    let mut mesh = Mesh::default();
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let c = if stops.is_empty() {
            GREEN
        } else {
            m::sample(stops, t)
        };
        let x = bar.left() + t * bar.width();
        mesh.colored_vertex(pos2(x, bar.top()), c);
        mesh.colored_vertex(pos2(x, bar.bottom()), c);
        if k > 0 {
            let i = (k * 2) as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    p.add(mesh);
    bevel_sunken(p, bar.expand(2.0));
    for (i, s) in stops.iter().enumerate() {
        let x = bar.left() + s.at * bar.width();
        let sel = st.stop_sel == Some(i);
        let hot = sel || hover_stop == Some(i);
        // A pointer handle: ▲ then a square of the stop's colour.
        let tip = pos2(x, handles_y);
        let body = Rect::from_center_size(pos2(x, handles_y + 9.0), vec2(11.0, 9.0));
        let edge = if hot { GREEN_HOT } else { GREEN };
        p.add(egui::Shape::convex_polygon(
            vec![
                tip,
                pos2(body.right() + 0.5, body.top()),
                pos2(body.right() + 0.5, body.bottom()),
                pos2(body.left() - 0.5, body.bottom()),
                pos2(body.left() - 0.5, body.top()),
            ],
            if sel { GREEN_HOT } else { CRT_BG },
            Stroke::new(1.0, edge),
        ));
        p.rect_filled(body.shrink(2.0), 0.0, m::display(&s.color));
        if sel {
            // Mark the stop on the bar too.
            p.line_segment(
                [pos2(x, bar.top()), pos2(x, bar.bottom())],
                Stroke::new(1.0, Color32::from_white_alpha(200)),
            );
            if st.stop_drag == Some(i) {
                let txt = format!("{:.2}", s.at);
                let g = p.layout_no_wrap(txt.clone(), crt(16.0), GREEN_HOT);
                let lx = (x + 4.0).min(bar.right() - g.size().x - 6.0);
                let br = Rect::from_min_size(pos2(lx, bar.top() + 2.0), g.size() + vec2(4.0, 0.0))
                    .intersect(bar);
                p.rect_filled(br, 0.0, CRT_BG);
                p.galley(br.min + vec2(2.0, 0.0), g, GREEN_HOT);
            }
        }
    }
    if let Some(i) = pick {
        panel.colors_pick(PickTarget::Stop(i));
    }
    changed
}

/// A fake scope screen: graticule, a faint haze of the gradient field, and a trace coloured point by point
/// like the renderer would (so radial really is centre → edges).
fn preview(p: &egui::Painter, r: Rect, preset: &ColorPreset, scope_c: Color32, t: f32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    p.rect_filled(r, 0.0, Color32::from_rgb(0x01, 0x05, 0x02));
    let mode = preset.scope.mode;
    let stops = &preset.scope.stops;
    let at = |x: f32, y: f32, amp: f32| -> Color32 {
        if mode == GradientMode::Solid || stops.len() < 2 {
            scope_c
        } else {
            m::sample(stops, m::gradient_t(mode, x, y, amp))
        }
    };
    // Haze: the gradient over the whole screen, very faint.
    let (nx, ny) = (32, 12);
    let mut mesh = Mesh::default();
    for j in 0..=ny {
        for i in 0..=nx {
            let (u, v) = (i as f32 / nx as f32, j as f32 / ny as f32);
            let (x, y) = (u * 2.0 - 1.0, 1.0 - v * 2.0);
            let c = at(x, y, y.abs());
            mesh.colored_vertex(
                pos2(r.left() + u * r.width(), r.top() + v * r.height()),
                Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 85),
            );
            if i > 0 && j > 0 {
                let k = (j * (nx + 1) + i) as u32;
                let w = (nx + 1) as u32;
                mesh.add_triangle(k - w - 1, k - w, k);
                mesh.add_triangle(k - w - 1, k - 1, k);
            }
        }
    }
    p.add(mesh);
    for i in 0..=10 {
        let x = r.left() + r.width() * i as f32 / 10.0;
        p.line_segment(
            [pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(1.0, FAINT),
        );
    }
    for i in 0..=6 {
        let y = r.top() + r.height() * i as f32 / 6.0;
        p.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, FAINT),
        );
    }
    // The trace: a big jungle wobble so it reaches the corners.
    let n = 260;
    let pts: Vec<(egui::Pos2, f32, f32)> = (0..=n)
        .map(|i| {
            let u = i as f32 / n as f32;
            let ph = u * std::f32::consts::TAU;
            let env = 0.35 + 0.65 * (1.0 - (u * 2.0 - 1.0).abs()).powf(0.6);
            let y = (0.62 * (ph * 2.0 + t).sin()
                + 0.22 * (ph * 9.0 - t * 3.0).sin()
                + 0.1 * ((u * 20.0 + t).fract() * 2.0 - 1.0))
                * env;
            let x = u * 2.0 - 1.0;
            let y = y.clamp(-0.95, 0.95);
            (
                pos2(
                    r.left() + u * r.width(),
                    r.center().y - y * r.height() * 0.5,
                ),
                x,
                y,
            )
        })
        .collect();
    let a = |c: Color32, al: u8| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), al);
    for (w, al) in [(7.0, 22u8), (3.5, 70), (1.5, 255)] {
        for s in pts.windows(2) {
            let (x, y) = ((s[0].1 + s[1].1) / 2.0, (s[0].2 + s[1].2) / 2.0);
            let c = at(x, y, (y.abs() / 0.95).min(1.0));
            let c = if al == 255 {
                // The core runs hot, like the beam.
                c.lerp_to_gamma(Color32::WHITE, 0.15)
            } else {
                a(c, al)
            };
            p.line_segment([s[0].0, s[1].0], Stroke::new(w, c));
        }
    }
    let name = m::GRADIENT_MODES
        .iter()
        .find(|(x, _)| *x == mode)
        .map_or("", |(_, n)| n);
    glow_text(
        &p,
        r.left_top() + vec2(5.0, 3.0),
        egui::Align2::LEFT_TOP,
        &format!("PREVIEW  CH1  {}", name.to_uppercase()),
        crt(16.0),
        DIM,
    );
    crt_overlay(&p, r);
}

// ------------------------------------------------------------------------------------- cycle

fn cycle(panel: &mut Panel, ui: &mut Ui) -> bool {
    let mut changed = false;
    let scope_c = linear_to_color(m::element_color(
        panel.settings.as_ref(),
        &panel.colors.draft,
        ElementSlot::Scope,
    ));
    let c = &mut panel.colors.draft.cycle;
    ui.horizontal(|ui| {
        label(ui, "> TRIGGER", GREEN)
            .on_hover_text("What advances the colour one step (cycle.trigger)");
        let mut pick = None;
        egui::ComboBox::from_id_salt("cycle-trigger")
            .selected_text(m::trigger_label(c.trigger))
            .width(150.0)
            .show_ui(ui, |ui| {
                for (t, name) in m::CYCLE_TRIGGERS {
                    if ui.selectable_label(c.trigger == t, name).clicked() {
                        pick = Some(t);
                    }
                }
            });
        if let Some(t) = pick
            && t != c.trigger
        {
            c.trigger = t;
            changed = true;
        }
    });
    let off = c.trigger == CycleTrigger::None;
    let inner = ui
        .scope(|ui| {
            if off {
                ui.multiply_opacity(0.4);
            }
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (style, name) in [
                    (CycleStyle::Rainbow, "Rainbow"),
                    (CycleStyle::Stops, "Step through colours"),
                ] {
                    if crt_radio(ui, c.style == style, name).clicked() && c.style != style {
                        let seed = c.colors.first().map_or(scope_c, m::display);
                        m::set_cycle_style(c, style, seed);
                        changed = true;
                    }
                }
            });
            match c.style {
                CycleStyle::Rainbow => {
                    let mut f = c.step_degrees / 360.0;
                    changed |= slider_row(
                        ui,
                        "HUE STEP",
                        &format!("{:.0}°", c.step_degrees),
                        &mut f,
                        72,
                    );
                    c.step_degrees = (f * 360.0).round().max(5.0);
                }
                CycleStyle::Stops => {
                    let mut pick = None;
                    let mut remove = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        label(ui, "> COLOURS", GREEN);
                        for (i, col) in c.colors.iter().enumerate() {
                            let r = swatch(ui, vec2(18.0, 14.0), m::display(col), true, false)
                                .on_hover_text(format!(
                                    "{} · click: edit · right-click: remove",
                                    m::to_hex(m::display(col))
                                ));
                            if r.clicked() {
                                pick = Some(i);
                            }
                            if r.secondary_clicked() {
                                remove = Some(i);
                            }
                        }
                        if crt_button(ui, "+", GREEN)
                            .on_hover_text("Add a colour (max 16)")
                            .clicked()
                        {
                            changed |= m::add_cycle_color(c);
                        }
                    });
                    if let Some(i) = remove {
                        changed |= m::remove_cycle_color(c, i);
                    }
                    if let Some(i) = pick {
                        // Deferred: the picker needs `panel`.
                        ui.memory_mut(|mem| {
                            mem.data.insert_temp(egui::Id::unique("cycle-pick"), i)
                        });
                    }
                }
            }
            if c.trigger == CycleTrigger::Continuous {
                let mut f = (c.period_s - 0.5) / 29.5;
                changed |= slider_row(
                    ui,
                    "PERIOD",
                    &format!("{:.1} s / cycle", c.period_s),
                    &mut f,
                    59,
                );
                c.period_s = 0.5 + f * 29.5;
            }
            let mut f = c.glide_ms / 2000.0;
            changed |= slider_row(
                ui,
                "GLIDE",
                &if c.glide_ms < 1.0 {
                    "snap".to_string()
                } else {
                    format!("{:.0} ms", c.glide_ms)
                },
                &mut f,
                100,
            );
            c.glide_ms = (f * 2000.0).round();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                label(ui, "> AFFECTS", GREEN);
                for (t, name) in m::CYCLE_TARGETS {
                    if crt_radio(ui, c.target == t, name).clicked() && c.target != t {
                        c.target = t;
                        changed = true;
                    }
                }
            });
            // What the next few steps look like.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let what = match c.trigger {
                    CycleTrigger::Drop => "DROP",
                    CycleTrigger::Beat => "BEAT",
                    CycleTrigger::Bar => "BAR",
                    CycleTrigger::Impact => "HIT",
                    _ => "STEP",
                };
                label(ui, &format!("> {what} 1..6"), DIM);
                for k in 0..6 {
                    let col = match c.style {
                        CycleStyle::Rainbow => m::rotate_hue(scope_c, c.step_degrees * k as f32),
                        CycleStyle::Stops if !c.colors.is_empty() => {
                            m::display(&c.colors[k % c.colors.len()])
                        }
                        CycleStyle::Stops => scope_c,
                    };
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(r, 0.0, col);
                }
            });
            changed
        })
        .inner;
    let pick: Option<usize> =
        ui.memory_mut(|mem| mem.data.remove_temp(egui::Id::unique("cycle-pick")));
    if let Some(i) = pick {
        panel.colors_pick(PickTarget::Cycle(i));
    }
    changed | inner
}

/// `> LABEL ..... value` then a meter. `f` is 0..1; `steps` quantises.
fn slider_row(ui: &mut Ui, name: &str, value: &str, f: &mut f32, steps: usize) -> bool {
    let cw = ui.fonts_mut(|fo| fo.glyph_width(&crt(SZ), '0'));
    let chars = (ui.available_width() / cw).floor() as usize;
    label(ui, &leader_line(name, value, chars), GREEN);
    let w = ui.available_width();
    meter_slider(ui, f, w, 24, steps).changed()
}

// ------------------------------------------------------------------------------------- sound rules

/// Column x offsets of the rule table (relative to the pane's left).
const COLS: [f32; 8] = [0.0, 26.0, 136.0, 300.0, 350.0, 452.0, 560.0, 660.0];

fn sound_rules(panel: &mut Panel, ui: &mut Ui) -> bool {
    let mut changed = false;
    let x0 = ui.cursor().left();
    let w = ui.available_width();
    // Header.
    let (hr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    for (i, h) in [
        "#",
        "SOUND",
        "MIN STRENGTH",
        "COLOUR",
        "TARGET",
        "HOLD",
        "MIX",
        "ORDER",
    ]
    .iter()
    .enumerate()
    {
        glow_text(
            ui.painter(),
            pos2(x0 + COLS[i], hr.center().y),
            egui::Align2::LEFT_CENTER,
            h,
            crt(16.0),
            DIM,
        );
    }
    ui.painter().line_segment(
        [pos2(x0, hr.bottom()), pos2(x0 + w, hr.bottom())],
        Stroke::new(1.0, FAINT),
    );
    ui.add_space(3.0);
    let n = panel.colors.draft.sounds.len();
    if n == 0 {
        label(
            ui,
            "  No rules yet: every sound uses its element colour.",
            DIM,
        );
    }
    let mut action: Option<(usize, i32)> = None; // -1 up, +1 down, 0 delete
    let mut pick = None;
    for (i, rule) in panel.colors.draft.sounds.iter_mut().enumerate().take(n) {
        let (row, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
        let at = |ui: &mut Ui, k: usize, wd: f32| {
            ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(
                        pos2(x0 + COLS[k], row.top()),
                        vec2(wd, row.height()),
                    ))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            )
        };
        glow_text(
            ui.painter(),
            pos2(x0 + COLS[0], row.center().y),
            egui::Align2::LEFT_CENTER,
            &format!("{:>2}", i + 1),
            crt(SZ),
            GREEN,
        );
        // Sound.
        let mut c = at(ui, 1, 102.0);
        let mut snd = None;
        egui::ComboBox::from_id_salt(("rule-sound", i))
            .selected_text(m::sound_label(rule.sound))
            .width(100.0)
            .show_ui(&mut c, |ui| {
                for (s, name) in m::SOUNDS {
                    if ui
                        .selectable_label(rule.sound == s, name)
                        .on_hover_text(m::sound_help(s))
                        .clicked()
                    {
                        snd = Some(s);
                    }
                }
            })
            .response
            .on_hover_text(m::sound_help(rule.sound));
        if let Some(s) = snd
            && s != rule.sound
        {
            rule.sound = s;
            changed = true;
        }
        // Strength meter + readout.
        let mut c = at(ui, 2, 158.0);
        let mut f = rule.min_strength;
        let r = meter_slider(&mut c, &mut f, 112.0, 10, 20).on_hover_text(format!(
            "Only sounds at least this strong.\n{}",
            m::STRENGTH_HINT
        ));
        if r.changed() {
            rule.min_strength = f;
            changed = true;
        }
        c.add_space(4.0);
        crt_label_sized(
            &mut c,
            &format!("{:.2}", rule.min_strength),
            if rule.min_strength >= 0.7 {
                GREEN_HOT
            } else {
                GREEN
            },
            SZ,
        );
        // Colour.
        let mut c = at(ui, 3, 40.0);
        let col = m::display(&rule.color);
        if swatch(&mut c, vec2(36.0, 15.0), col, true, false)
            .on_hover_text(format!("{} · click to change", m::to_hex(col)))
            .clicked()
        {
            pick = Some(i);
        }
        // Target.
        let mut c = at(ui, 4, 92.0);
        let mut tg = None;
        egui::ComboBox::from_id_salt(("rule-target", i))
            .selected_text(m::rule_target_label(rule.target))
            .width(88.0)
            .show_ui(&mut c, |ui| {
                for (t, name) in m::RULE_TARGETS {
                    if ui.selectable_label(rule.target == t, name).clicked() {
                        tg = Some(t);
                    }
                }
            })
            .response
            .on_hover_text("Effects: what the sound spawns. Scope: tints the trace. Both.");
        if let Some(t) = tg
            && t != rule.target
        {
            rule.target = t;
            changed = true;
        }
        // Hold, mix.
        let mut c = at(ui, 5, 100.0);
        changed |= c
            .add_sized(
                vec2(90.0, 18.0),
                egui::DragValue::new(&mut rule.hold_ms)
                    .range(0.0..=2000.0)
                    .speed(5.0)
                    .suffix(" ms")
                    .fixed_decimals(0),
            )
            .on_hover_text("Scope tint: how long it holds before fading back (0–2000 ms)")
            .changed();
        let mut c = at(ui, 6, 92.0);
        changed |= c
            .add_sized(
                vec2(70.0, 18.0),
                egui::DragValue::new(&mut rule.mix)
                    .range(0.0..=1.0)
                    .speed(0.01)
                    .fixed_decimals(2),
            )
            .on_hover_text("Scope tint strength: 1 = fully this colour")
            .changed();
        // Order / delete.
        let mut c = at(ui, 7, 80.0);
        c.spacing_mut().item_spacing.x = 3.0;
        if icon_button(&mut c, Glyph::Up, i > 0)
            .on_hover_text("Move up (rules are checked in order; the first match wins)")
            .clicked()
        {
            action = Some((i, -1));
        }
        if icon_button(&mut c, Glyph::Down, i + 1 < n)
            .on_hover_text("Move down")
            .clicked()
        {
            action = Some((i, 1));
        }
        if icon_button(&mut c, Glyph::Cross, true)
            .on_hover_text("Delete rule")
            .clicked()
        {
            action = Some((i, 0));
        }
    }
    let rules = &mut panel.colors.draft.sounds;
    match action {
        Some((i, 0)) => changed |= m::remove_rule(rules, i),
        Some((i, d)) => changed |= m::move_rule(rules, i, d < 0),
        None => {}
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        let full = rules.len() >= MAX_SOUND_RULES;
        if small_button(ui, "+ Add rule")
            .on_hover_text(format!("Max {MAX_SOUND_RULES} rules"))
            .clicked()
            && !full
        {
            changed |= m::add_rule(rules, Default::default()).is_some();
        }
        label(ui, " EXAMPLES:", DIM);
        for (name, rule) in m::rule_examples() {
            if small_button(ui, &format!("+ {name}")).clicked() && !full {
                changed |= m::add_rule(rules, rule).is_some();
            }
        }
    });
    ui.add_space(2.0);
    hint(
        ui,
        &format!(
            "MIN STRENGTH: {}. Rules are checked top to bottom; the first match wins.",
            m::STRENGTH_HINT
        ),
    );
    if let Some(i) = pick {
        panel.colors_pick(PickTarget::Rule(i));
    }
    changed
}

#[derive(Clone, Copy)]
enum Glyph {
    Up,
    Down,
    Cross,
}

/// A small phosphor button with a painted ▲ ▼ ✕.
fn icon_button(ui: &mut Ui, g: Glyph, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(20.0, 18.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    let hot = enabled && resp.hovered();
    let (fg, bg) = match (enabled, hot) {
        (false, _) => (FAINT.gamma_multiply(1.8), CRT_BG),
        (true, true) => (CRT_BG, GREEN),
        (true, false) => (GREEN, CRT_BG),
    };
    p.rect_filled(rect, 0.0, bg);
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, if enabled { DIM } else { FAINT }),
        egui::StrokeKind::Inside,
    );
    let c = rect.center();
    match g {
        Glyph::Up | Glyph::Down => {
            let s = if matches!(g, Glyph::Up) { -1.0 } else { 1.0 };
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + vec2(0.0, 4.0 * s),
                    c + vec2(5.0, -3.0 * s),
                    c + vec2(-5.0, -3.0 * s),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        Glyph::Cross => {
            for (a, b) in [
                (vec2(-4.0, -4.0), vec2(4.0, 4.0)),
                (vec2(-4.0, 4.0), vec2(4.0, -4.0)),
            ] {
                p.line_segment([c + a, c + b], Stroke::new(2.0, fg));
            }
        }
    }
    resp
}

// ------------------------------------------------------------------------------------- dialogs

fn dialogs(panel: &mut Panel, ctx: &egui::Context) {
    if panel.colors.picker.is_some() {
        picker_dialog(panel, ctx);
    } else if panel.colors.prompt.is_some() {
        prompt_dialog(panel, ctx);
    } else if panel.colors.confirm_delete {
        let name = match &panel.colors.loaded {
            Some(Selection::Custom(n)) => n.clone(),
            _ => {
                panel.colors.confirm_delete = false;
                return;
            }
        };
        let text = format!("Are you sure you want to delete the colour preset\n'{name}'?");
        let spec = Dialog {
            id: "confirm-delete-preset",
            title: "Confirm Preset Delete",
            icon: DialogIcon::Question,
            heading: None,
            text: &text,
            ok: "Yes",
            cancel: "No",
            default_ok: false,
            size: vec2(400.0, 138.0),
        };
        match dialog(ctx, &spec) {
            Some(true) => panel.colors_delete(),
            Some(false) => panel.colors.confirm_delete = false,
            None => {}
        }
    }
}

/// A modal Win98 window frame; `add` draws the client area. Returns true if the [X] was clicked.
fn modal(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    size: egui::Vec2,
    add: impl FnOnce(&mut Ui, Rect),
) -> bool {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique(("modal-block", id)))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, Sense::click());
        });
    let rect = Rect::from_center_size(screen.center(), size);
    let mut close = false;
    egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(
                r.translate(vec2(4.0, 4.0)),
                0.0,
                Color32::from_black_alpha(90),
            );
            face(&p, r);
            bevel_raised(&p, r);
            let tb = Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(r.width() - 6.0, 18.0));
            close = title_bar(ui, tb, title, true).close;
            let client = Rect::from_min_max(
                pos2(r.left() + 10.0, tb.bottom() + 8.0),
                r.max - vec2(10.0, 10.0),
            );
            add(ui, client);
        });
    close
}

fn chrome_text(p: &egui::Painter, pos: egui::Pos2, text: &str) {
    p.text(
        pos,
        egui::Align2::LEFT_TOP,
        text,
        chrome(13.0),
        Color32::BLACK,
    );
}

/// A Win98 white text field over `r`.
fn text_field(ui: &mut Ui, r: Rect, text: &mut String, id: &str, focus: bool) -> egui::Response {
    white_field(ui.painter(), r);
    let mut c = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(4.0, 2.0))));
    c.visuals_mut().selection.bg_fill = NAVY;
    c.visuals_mut().selection.stroke = Stroke::new(1.0, WHITE);
    c.visuals_mut().text_cursor.stroke = Stroke::new(1.0, Color32::BLACK);
    let resp = c.add(
        egui::TextEdit::singleline(text)
            .id(egui::Id::unique(id))
            .font(chrome(13.0))
            .text_color(Color32::BLACK)
            .frame(egui::Frame::NONE)
            .desired_width(r.width() - 8.0),
    );
    if focus && !resp.has_focus() && ui.memory(|m| m.focused().is_none()) {
        resp.request_focus();
    }
    resp
}

fn picker_dialog(panel: &mut Panel, ctx: &egui::Context) {
    let Some(mut pk) = panel.colors.picker.clone() else {
        return;
    };
    let what = match pk.target {
        PickTarget::Element(s) => m::element_label(s).to_string(),
        PickTarget::Stop(i) => format!("Gradient stop {}", i + 1),
        PickTarget::Cycle(i) => format!("Cycle colour {}", i + 1),
        PickTarget::Rule(i) => format!("Sound rule {}", i + 1),
    };
    // Some(Some(c)) = OK, Some(None) = "Use base colour", None = still open.
    let mut result: Option<Option<Color32>> = None;
    let mut cancel = false;
    let closed = modal(
        ctx,
        "colour-picker",
        &format!("Color — {what}"),
        vec2(470.0, 318.0),
        |ui, cl| {
            let p = ui.painter().clone();
            // Basic colours.
            chrome_text(&p, cl.min, "Basic colors:");
            let sw = vec2(22.0, 18.0);
            for (k, c) in m::BASIC_COLORS.iter().enumerate() {
                let (col, row) = (k % 8, k / 8);
                let r = Rect::from_min_size(
                    cl.min + vec2(col as f32 * 27.0, 20.0 + row as f32 * 25.0),
                    sw,
                );
                let resp = ui.interact(r, egui::Id::unique(("basic", k)), Sense::click());
                p.rect_filled(r, 0.0, *c);
                bevel_sunken(&p, r.expand(2.0));
                if pk.color() == *c {
                    p.rect_stroke(
                        r.expand(3.0),
                        0.0,
                        Stroke::new(1.0, Color32::BLACK),
                        egui::StrokeKind::Outside,
                    );
                }
                if resp.clicked() {
                    pk.set(*c);
                }
            }
            // Hex field + Color|Solid preview.
            let y = cl.top() + 84.0;
            chrome_text(&p, pos2(cl.left(), y + 4.0), "Hex:");
            let hf = Rect::from_min_size(pos2(cl.left() + 36.0, y), vec2(90.0, 22.0));
            let mut hex = pk.hex.clone();
            let ok_hex = m::parse_hex(&hex).is_some();
            let r = text_field(ui, hf, &mut hex, "picker-hex", false);
            if r.changed() {
                pk.set_hex(&hex);
            }
            if !ok_hex {
                p.text(
                    pos2(hf.right() + 6.0, hf.center().y),
                    egui::Align2::LEFT_CENTER,
                    "#rrggbb",
                    chrome(12.0),
                    WARN_RED,
                );
            }
            let pv = Rect::from_min_size(pos2(cl.left(), y + 34.0), vec2(126.0, 48.0));
            p.rect_filled(pv.with_max_x(pv.center().x), 0.0, pk.original);
            p.rect_filled(pv.with_min_x(pv.center().x), 0.0, pk.color());
            bevel_sunken(&p, pv.expand(2.0));
            p.text(
                pos2(pv.left(), pv.bottom() + 5.0),
                egui::Align2::LEFT_TOP,
                "Before | New",
                chrome(12.0),
                Color32::BLACK,
            );
            if let Some(b) = pk.base {
                let sw = Rect::from_min_size(pos2(cl.left(), pv.bottom() + 25.0), vec2(14.0, 12.0));
                p.rect_filled(sw, 0.0, b);
                bevel_sunken(&p, sw.expand(1.0));
                p.text(
                    pos2(cl.left() + 20.0, pv.bottom() + 24.0),
                    egui::Align2::LEFT_TOP,
                    format!("Base colour: {}", m::to_hex(b)),
                    chrome(12.0),
                    SHADOW,
                );
            }
            // Hue/saturation square + value slider.
            let sq =
                Rect::from_min_size(pos2(cl.left() + 232.0, cl.top() + 2.0), vec2(180.0, 160.0));
            let sresp = ui.interact(sq, egui::Id::unique("hs-square"), Sense::click_and_drag());
            if let Some(pos) = sresp.interact_pointer_pos()
                && (sresp.dragged() || sresp.clicked() || sresp.is_pointer_button_down_on())
            {
                pk.hsv.h = ((pos.x - sq.left()) / sq.width()).clamp(0.0, 0.999);
                pk.hsv.s = 1.0 - ((pos.y - sq.top()) / sq.height()).clamp(0.0, 1.0);
                if pk.hsv.v < 0.05 {
                    pk.hsv.v = 1.0;
                }
                pk.set(pk.color());
            }
            let (nx, ny) = (36, 8);
            let mut mesh = Mesh::default();
            for j in 0..=ny {
                for i in 0..=nx {
                    let (u, v) = (i as f32 / nx as f32, j as f32 / ny as f32);
                    let c = Color32::from(HsvaGamma {
                        h: u.min(0.999),
                        s: 1.0 - v,
                        v: 1.0,
                        a: 1.0,
                    });
                    mesh.colored_vertex(
                        pos2(sq.left() + u * sq.width(), sq.top() + v * sq.height()),
                        c,
                    );
                    if i > 0 && j > 0 {
                        let k = (j * (nx + 1) + i) as u32;
                        let w = (nx + 1) as u32;
                        mesh.add_triangle(k - w - 1, k - w, k);
                        mesh.add_triangle(k - w - 1, k - 1, k);
                    }
                }
            }
            p.add(mesh);
            bevel_sunken(&p, sq.expand(2.0));
            // Crosshair (Win98 draws a little black cross).
            let cx = pos2(
                sq.left() + pk.hsv.h * sq.width(),
                sq.top() + (1.0 - pk.hsv.s) * sq.height(),
            );
            for (a, b) in [
                (vec2(-9.0, 0.0), vec2(-3.0, 0.0)),
                (vec2(3.0, 0.0), vec2(9.0, 0.0)),
                (vec2(0.0, -9.0), vec2(0.0, -3.0)),
                (vec2(0.0, 3.0), vec2(0.0, 9.0)),
            ] {
                p.with_clip_rect(sq)
                    .line_segment([cx + a, cx + b], Stroke::new(2.0, Color32::BLACK));
            }
            let vs =
                Rect::from_min_size(pos2(sq.right() + 10.0, sq.top()), vec2(14.0, sq.height()));
            let vresp = ui.interact(
                vs.expand2(vec2(0.0, 4.0)).with_max_x(vs.right() + 12.0),
                egui::Id::unique("v-slider"),
                Sense::click_and_drag(),
            );
            if let Some(pos) = vresp.interact_pointer_pos()
                && (vresp.dragged() || vresp.clicked() || vresp.is_pointer_button_down_on())
            {
                pk.hsv.v = 1.0 - ((pos.y - vs.top()) / vs.height()).clamp(0.0, 1.0);
                pk.set(pk.color());
            }
            let mut mesh = Mesh::default();
            let n = 16;
            for k in 0..=n {
                let t = k as f32 / n as f32;
                let c = Color32::from(HsvaGamma {
                    v: 1.0 - t,
                    a: 1.0,
                    ..pk.hsv
                });
                mesh.colored_vertex(pos2(vs.left(), vs.top() + t * vs.height()), c);
                mesh.colored_vertex(pos2(vs.right(), vs.top() + t * vs.height()), c);
                if k > 0 {
                    let i = (k * 2) as u32;
                    mesh.add_triangle(i - 2, i - 1, i);
                    mesh.add_triangle(i - 1, i, i + 1);
                }
            }
            p.add(mesh);
            bevel_sunken(&p, vs.expand(2.0));
            let ay = vs.top() + (1.0 - pk.hsv.v) * vs.height();
            p.add(egui::Shape::convex_polygon(
                vec![
                    pos2(vs.right() + 3.0, ay),
                    pos2(vs.right() + 10.0, ay - 5.0),
                    pos2(vs.right() + 10.0, ay + 5.0),
                ],
                Color32::BLACK,
                Stroke::NONE,
            ));
            // Readouts, Win98 style.
            let rgb = pk.color();
            let ry = sq.bottom() + 10.0;
            for (k, (a, b)) in [
                (
                    format!("Hue: {:.0}", pk.hsv.h * 239.0),
                    format!("Red: {}", rgb.r()),
                ),
                (
                    format!("Sat: {:.0}", pk.hsv.s * 240.0),
                    format!("Green: {}", rgb.g()),
                ),
                (
                    format!("Val: {:.0}", pk.hsv.v * 240.0),
                    format!("Blue: {}", rgb.b()),
                ),
            ]
            .iter()
            .enumerate()
            {
                let yy = ry + k as f32 * 17.0;
                chrome_text(&p, pos2(sq.left(), yy), a);
                chrome_text(&p, pos2(sq.left() + 96.0, yy), b);
            }
            // Buttons.
            let by = cl.bottom() - 24.0;
            let bw = vec2(76.0, 23.0);
            let mut x = cl.left();
            let btn = |ui: &mut Ui, x: &mut f32, label: &str, w: f32, enabled: bool| {
                let r = Rect::from_min_size(pos2(*x, by), vec2(w, bw.y));
                *x += w + 8.0;
                let mut cu = ui.new_child(UiBuilder::new().max_rect(r));
                win_button(&mut cu, label, r.size(), enabled).clicked()
            };
            if btn(
                ui,
                &mut x,
                "OK",
                bw.x,
                ok_hex || m::parse_hex(&pk.hex).is_some(),
            ) {
                result = Some(Some(pk.color()));
            }
            let ok_rect = Rect::from_min_size(pos2(cl.left(), by), bw);
            p.rect_stroke(
                ok_rect.expand(1.0),
                0.0,
                Stroke::new(1.0, DARK),
                egui::StrokeKind::Inside,
            );
            if btn(ui, &mut x, "Cancel", bw.x, true) {
                cancel = true;
            }
            if pk.base.is_some() && btn(ui, &mut x, "Use base colour", 120.0, true) {
                result = Some(None);
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                cancel = true;
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) && m::parse_hex(&pk.hex).is_some() {
                result = Some(Some(pk.color()));
            }
        },
    );
    if closed || cancel {
        panel.colors.picker = None;
        return;
    }
    panel.colors.picker = Some(pk);
    if let Some(c) = result {
        panel.colors_pick_done(c);
    }
}

fn prompt_dialog(panel: &mut Panel, ctx: &egui::Context) {
    let Some(mut pr) = panel.colors.prompt.clone() else {
        return;
    };
    let title = match pr.kind {
        PromptKind::New => "New Colour Preset",
        PromptKind::SaveAs => "Save As New Preset",
        PromptKind::Duplicate => "Duplicate Preset",
        PromptKind::Rename => "Rename Preset",
    };
    let existing = panel.settings.presets();
    let except = match (&pr.kind, &panel.colors.loaded) {
        (PromptKind::Rename, Some(Selection::Custom(n))) => Some(n.clone()),
        _ => None,
    };
    let problem = m::name_problem(&existing, pr.text.trim(), except.as_deref());
    let mut ok = false;
    let mut cancel = false;
    let closed = modal(ctx, "name-prompt", title, vec2(380.0, 150.0), |ui, cl| {
        let p = ui.painter().clone();
        let what = match pr.kind {
            PromptKind::New => format!(
                "Name for a new preset based on {}:",
                m::palette_label(m::active_palette(panel.settings.as_ref()))
            ),
            PromptKind::Rename => "New name:".to_string(),
            _ => "Name for the new preset:".to_string(),
        };
        chrome_text(&p, cl.min, &what);
        let f = Rect::from_min_size(cl.min + vec2(0.0, 22.0), vec2(cl.width(), 22.0));
        let r = text_field(ui, f, &mut pr.text, "preset-name", true);
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && problem.is_none() {
            ok = true;
        }
        if let Some(e) = &problem {
            p.text(
                pos2(cl.left(), f.bottom() + 5.0),
                egui::Align2::LEFT_TOP,
                e,
                chrome(12.5),
                WARN_RED,
            );
        }
        let bw = vec2(76.0, 23.0);
        let by = cl.bottom() - bw.y;
        let okr = Rect::from_min_size(pos2(cl.right() - 2.0 * bw.x - 8.0, by), bw);
        let cr = Rect::from_min_size(pos2(cl.right() - bw.x, by), bw);
        let mut cu = ui.new_child(UiBuilder::new().max_rect(okr));
        if win_button(&mut cu, "OK", bw, problem.is_none()).clicked() {
            ok = true;
        }
        p.rect_stroke(
            okr.expand(1.0),
            0.0,
            Stroke::new(1.0, DARK),
            egui::StrokeKind::Inside,
        );
        let mut cu = ui.new_child(UiBuilder::new().max_rect(cr));
        if win_button(&mut cu, "Cancel", bw, true).clicked() {
            cancel = true;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
    });
    if closed || cancel {
        panel.colors.prompt = None;
        return;
    }
    let text = pr.text.clone();
    if let Some(p) = panel.colors.prompt.as_mut() {
        p.text = text;
    }
    if ok && let Err(e) = panel.colors_prompt_ok() {
        panel.colors.error = Some(e);
        panel.colors.prompt = None;
    }
}
