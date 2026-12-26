//! The Simple tab: safety, display, audio, feel and the visualiser controls, one click away.

use crate::app::Panel;
use crate::backend::SettingsExt;
use crate::model::{self, Feel};
use crate::theme::*;
use egui::{Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use toml::Value;

const MODES: [(&str, &str); 3] = [
    ("fullscreen", "Fullscreen"),
    ("edge", "Edge of screen"),
    ("windowed", "Window"),
];

/// Stereoscopic 3D of the visualiser.
const STEREO: &str = "render.stereo";

pub fn ui(panel: &mut Panel, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let controls_h = 40.0;
    let cols = Rect::from_min_max(
        area.min,
        pos2(area.right(), area.bottom() - controls_h - 6.0),
    );
    let gap = 10.0;
    let w = (cols.width() - gap) / 2.0;
    let left = Rect::from_min_size(cols.min, vec2(w, cols.height()));
    let right = Rect::from_min_size(
        pos2(cols.left() + w + gap, cols.top()),
        vec2(w, cols.height()),
    );

    let mut l = ui.new_child(
        UiBuilder::new()
            .max_rect(left)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    group_box(&mut l, "SAFETY / Photosensitivity", |ui| {
        crt_pane(ui, 0.0, |ui| safety(panel, ui))
    });
    l.add_space(2.0);
    group_box(&mut l, "DISPLAY", |ui| {
        let h = ui.available_height() - 10.0;
        crt_pane(ui, h, |ui| display(panel, ui))
    });

    let mut r = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    group_box(&mut r, "AUDIO", |ui| {
        crt_pane(ui, 0.0, |ui| audio(panel, ui))
    });
    r.add_space(2.0);
    group_box(&mut r, "FEEL", |ui| {
        let h = ui.available_height() - 10.0;
        crt_pane(ui, h, |ui| feel(panel, ui))
    });

    let ctl = Rect::from_min_max(pos2(area.left(), area.bottom() - controls_h), area.max);
    controls(panel, ui, ctl);
}

fn chars(ui: &Ui) -> usize {
    (ui.available_width() / char_width(ui, CRT_SIZE)).floor() as usize
}

fn err(panel: &mut Panel, r: Result<(), String>) {
    match r {
        Ok(()) => panel.simple_error = None,
        Err(e) => panel.simple_error = Some(e),
    }
}

/// A labelled meter over a numeric key: `> LABEL ..... value` then the bar.
#[allow(clippy::too_many_arguments)]
fn key_slider(
    panel: &mut Panel,
    ui: &mut Ui,
    label: &str,
    path: &str,
    (lo, hi, step): (f64, f64, f64),
    readout: impl Fn(f64) -> String,
    enabled: bool,
) {
    let cur = panel.settings.f64_at(path);
    let color = if enabled { GREEN } else { DIM };
    let marker = if panel.settings.is_overridden(path) {
        "*"
    } else {
        ""
    };
    let line = leader_line(&format!("{label}{marker}"), &readout(cur), chars(ui));
    crt_label(ui, &line, color).on_hover_text(format!("{path}\n{}", help(panel, path)));
    let mut frac = ((cur - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    let steps = ((hi - lo) / step).round() as usize;
    let w = ui.available_width();
    let resp = meter_slider(ui, &mut frac, w, 24, steps);
    if resp.changed() && enabled {
        let v = lo + f64::from(frac) * (hi - lo);
        let v = (v / step).round() * step;
        let value = match panel.settings.default_of(path) {
            Some(Value::Integer(_)) => Value::Integer(v.round() as i64),
            _ => Value::Float((v * 1e4).round() / 1e4),
        };
        let r = panel.apply(path, value);
        err(panel, r);
    }
}

fn help(panel: &Panel, path: &str) -> String {
    panel
        .settings
        .setting(path)
        .map(|s| s.help.clone())
        .unwrap_or_default()
}

fn safety(panel: &mut Panel, ui: &mut Ui) {
    let mut strobe = panel.settings.bool_at("flash.strobe_enabled");
    let r = crt_check(ui, &mut strobe, "Strobe & full-screen flashes")
        .on_hover_text("flash.strobe_enabled — off = no strobes or full-screen flashes anywhere");
    if r.changed() {
        let r = panel.apply("flash.strobe_enabled", Value::Boolean(strobe));
        err(panel, r);
    }
    // The opt-outs. Unticking opens the confirm dialog (Panel::apply); re-ticking applies at once.
    for key in model::FLASH_LIMIT_KEYS {
        let mut on = panel.settings.bool_at(key);
        let r = crt_check(ui, &mut on, model::limit_label(key)).on_hover_text(format!(
            "{key}\n{}\n\nTurning this off asks for confirmation.",
            help(panel, key)
        ));
        if r.changed() {
            let r = panel.apply(key, Value::Boolean(on));
            err(panel, r);
        }
    }
    ui.add_space(2.0);
    // Lower only: the slider's top is the shipped default. Greyed out while the rate limit is off.
    let rate_on = panel.settings.bool_at(model::LIMIT_RATE);
    let cap = panel.settings.default_f64(model::FLASH_RATE);
    let cur = panel.settings.f64_at(model::FLASH_RATE);
    let readout = if rate_on {
        format!("{cur:.1} /s")
    } else {
        "no limit".to_string()
    };
    let line = leader_line("MAX FLASHES PER SECOND", &readout, chars(ui));
    crt_label(ui, &line, if strobe && rate_on { GREEN } else { DIM }).on_hover_text(format!(
        "{}\nCan only be lowered here (max {cap}).{}",
        model::FLASH_RATE,
        if rate_on {
            ""
        } else {
            "\nNot applied: the flashes-per-second limit is off."
        }
    ));
    let lo = model::FLASH_MIN_RATE.min(cap);
    let mut frac = ((cur - lo) / (cap - lo).max(1e-6)).clamp(0.0, 1.0) as f32;
    let steps = ((cap - lo) / 0.5).round().max(1.0) as usize;
    let w = ui.available_width();
    let changed = ui
        .scope(|ui| {
            if !rate_on {
                ui.disable();
                ui.multiply_opacity(0.3);
            }
            meter_slider(ui, &mut frac, w, 24, steps).changed()
        })
        .inner;
    if changed && rate_on {
        let r = model::set_flash_rate(panel.settings.as_mut(), lo + f64::from(frac) * (cap - lo));
        if r.is_ok() {
            panel.changed(&[model::FLASH_RATE]);
        }
        err(panel, r);
    }
    ui.add_space(2.0);
    if model::flash_limits_off(panel.settings.as_ref()) {
        let r = ui
            .horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                warning_sign(ui.painter(), r.center(), 15.0);
                crt_label(ui, model::LIMIT_OFF_WARNING, RED)
            })
            .inner;
        r.on_hover_text(
            "A flash limit is switched off. Tick it again to restore the safe default.",
        );
    } else {
        crt_wrapped(
            ui,
            &format!(
                "! Photosensitive? Turn strobes off. The rate can only go down from {cap:.0}/s."
            ),
            AMBER,
            17.0,
        );
    }
}

fn display(panel: &mut Panel, ui: &mut Ui) {
    let mode = panel.settings.str_at("display.mode");
    ui.horizontal(|ui| {
        for (key, label) in MODES {
            if crt_radio(ui, mode == key, label)
                .on_hover_text("display.mode (restarts the visualiser)")
                .clicked()
                && mode != key
            {
                let r = panel.apply("display.mode", Value::String(key.into()));
                err(panel, r);
            }
            ui.add_space(4.0);
        }
    });
    // Phase 14E: the light-show style, one click away (the Show tab has the rest).
    ui.add_space(2.0);
    let style = panel.settings.str_at(crate::show::STYLE);
    // A drop-down: five radios don't fit on one line.
    ui.horizontal(|ui| {
        crt_label(ui, "> SHOW ", GREEN)
            .on_hover_text("show.style: how the light show is drawn\n(the Show tab has the rest: where the lights go, look, quality)");
        let name = |c: &crate::show::Choice| {
            if crate::show::experimental(c.value) {
                format!("{} (experimental)", c.label)
            } else {
                c.label.to_owned()
            }
        };
        let shown = crate::show::STYLES
            .iter()
            .find(|c| c.value == style)
            .map_or(style.clone(), name);
        let mut pick = None;
        egui::ComboBox::from_id_salt(crate::show::STYLE)
            .selected_text(shown)
            .width(210.0)
            .show_ui(ui, |ui| {
                for c in crate::show::STYLES {
                    if ui
                        .selectable_label(c.value == style, name(&c))
                        .on_hover_text(format!("show.style = \"{}\"\n{}", c.value, c.blurb))
                        .clicked()
                    {
                        pick = Some(c.value);
                    }
                }
            });
        if let Some(v) = pick.filter(|v| *v != style) {
            crate::show::choose(panel, crate::show::STYLE, v);
        }
    });
    if mode != "edge" {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            crt_label(ui, "> 3D (X)", GREEN).on_hover_text(
                "render.stereo: a picture for each eye\n(the Cathedral has its own, on its tab)",
            );
            crate::cathedral::drop_down(panel, ui, STEREO, &crate::cathedral::STEREO_MODES, 210.0);
        });
        if panel.settings.str_at(STEREO) != "off" {
            crate::cathedral::slider(panel, ui, crate::cathedral::VISUALISER_DEPTH);
        }
    }
    if mode == "edge" {
        ui.add_space(2.0);
        key_slider(
            panel,
            ui,
            "EDGE THICKNESS",
            "display.edge.thickness_px",
            (4.0, 96.0, 2.0),
            |v| format!("{v:.0} px"),
            true,
        );
        key_slider(
            panel,
            ui,
            "EDGE INTENSITY CAP",
            "display.edge.intensity_cap",
            (0.1, 1.0, 0.05),
            |v| format!("{:.0} %", v * 100.0),
            true,
        );
    }
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        let m = panel.settings.i64_at("display.monitor");
        crt_label(ui, "> MONITOR", GREEN).on_hover_text("display.monitor (0 = primary)");
        ui.add_space(8.0);
        if crt_button(ui, "<", GREEN).clicked() && m > 0 {
            let r = panel.apply("display.monitor", Value::Integer(m - 1));
            err(panel, r);
        }
        crt_label(ui, &format!(" {m} "), GREEN_HOT);
        if crt_button(ui, ">", GREEN).clicked() && m < 8 {
            let r = panel.apply("display.monitor", Value::Integer(m + 1));
            err(panel, r);
        }
        crt_label(ui, if m == 0 { "  primary" } else { "" }, DIM);
    });
    ui.add_space(4.0);
    crt_label(ui, "> PALETTE", GREEN).on_hover_text("director.palette");
    ui.add_space(2.0);
    let current = panel.settings.str_at("director.palette");
    let custom_active = !panel
        .settings
        .str_at(crate::presets::ACTIVE_PRESET)
        .is_empty();
    let pals = model::palettes(panel.settings.as_ref());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let n = pals.len().max(1) as f32;
        let sw = ((ui.available_width() - 8.0 * (n - 1.0)) / n).min(110.0);
        for (name, cols) in &pals {
            let (rect, resp) = ui.allocate_exact_size(vec2(sw, 46.0), Sense::click());
            let p = ui.painter();
            let sel = *name == current && !custom_active;
            let swatch = Rect::from_min_size(rect.min, vec2(sw, 26.0));
            p.rect_filled(swatch, 0.0, CRT_BG);
            let bw = (sw - 6.0) / cols.len() as f32;
            for (i, c) in cols.iter().enumerate() {
                let r = Rect::from_min_size(
                    pos2(swatch.left() + 3.0 + i as f32 * bw, swatch.top() + 3.0),
                    vec2(bw - 1.0, 20.0),
                );
                p.rect_filled(r, 0.0, linear_to_color(*c));
            }
            let border = if sel {
                GREEN_HOT
            } else if resp.hovered() {
                GREEN
            } else {
                FAINT
            };
            p.rect_stroke(
                swatch,
                0.0,
                Stroke::new(if sel { 2.0 } else { 1.0 }, border),
                egui::StrokeKind::Outside,
            );
            let label = name.replace('_', " ");
            let g = if sel { format!(">{label}") } else { label };
            ui.painter()
                .with_clip_rect(rect.expand2(vec2(4.0, 0.0)))
                .text(
                    pos2(rect.center().x, swatch.bottom() + 3.0),
                    egui::Align2::CENTER_TOP,
                    g,
                    crt(16.0),
                    if sel { GREEN_HOT } else { DIM },
                );
            if resp
                .on_hover_text(format!("director.palette = \"{name}\""))
                .clicked()
                && !sel
            {
                // A built-in palette replaces any active custom preset (Colours tab).
                let r = panel
                    .apply("director.palette", Value::String(name.clone()))
                    .and_then(|()| {
                        panel.apply(crate::presets::ACTIVE_PRESET, Value::String(String::new()))
                    });
                err(panel, r);
            }
        }
    });
    // Leftover space: a little scope previewing the palette's beam.
    let h = ui.available_height() - 4.0;
    if h > 60.0 {
        ui.add_space(4.0);
        let cols = pals
            .iter()
            .find(|(n, _)| *n == current)
            .map(|(_, c)| c.clone())
            .unwrap_or_default();
        let beam = cols.first().copied().map_or(GREEN, linear_to_color);
        let accent = cols.get(2).copied().map_or(GREEN_HOT, linear_to_color);
        let t = ui.input(|i| i.time) as f32;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h - 4.0), Sense::hover());
        scope_preview(ui.painter(), rect, beam, accent, t);
    }
}

/// A graticule and a phosphor trace (a jungle-ish wobble with a zigzag), in the palette's colours.
fn scope_preview(p: &egui::Painter, r: Rect, beam: egui::Color32, accent: egui::Color32, t: f32) {
    let grid = FAINT;
    for i in 0..=10 {
        let x = r.left() + r.width() * i as f32 / 10.0;
        p.line_segment(
            [pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(1.0, grid),
        );
    }
    for i in 0..=4 {
        let y = r.top() + r.height() * i as f32 / 4.0;
        p.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, grid),
        );
    }
    p.text(
        r.left_top() + vec2(4.0, 2.0),
        egui::Align2::LEFT_TOP,
        "PREVIEW  CH1 2V/DIV",
        crt(16.0),
        DIM,
    );
    let n = 220;
    let wave: Vec<egui::Pos2> = (0..=n)
        .map(|i| {
            let u = i as f32 / n as f32;
            let ph = u * std::f32::consts::TAU;
            let y = 0.55 * (ph * 2.0 + t).sin() * (0.6 + 0.4 * (ph * 0.5).cos())
                + 0.18 * (ph * 11.0 - t * 3.0).sin()
                + 0.12 * ((u * 24.0 + t).fract() * 2.0 - 1.0);
            pos2(
                r.left() + u * r.width(),
                r.center().y - y * r.height() * 0.38,
            )
        })
        .collect();
    let a =
        |c: egui::Color32, al: u8| egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), al);
    p.add(egui::Shape::line(
        wave.clone(),
        Stroke::new(7.0, a(beam, 18)),
    ));
    p.add(egui::Shape::line(
        wave.clone(),
        Stroke::new(3.5, a(beam, 60)),
    ));
    p.add(egui::Shape::line(wave, Stroke::new(1.4, beam)));
    // a delicate laser
    let l0 = pos2(r.left() + r.width() * 0.62, r.bottom());
    p.line_segment(
        [l0, pos2(r.right() - 6.0, r.top() + 6.0)],
        Stroke::new(3.0, a(accent, 40)),
    );
    p.line_segment(
        [l0, pos2(r.right() - 6.0, r.top() + 6.0)],
        Stroke::new(1.0, accent),
    );
}

fn device_combo(
    panel: &mut Panel,
    ui: &mut Ui,
    label: &str,
    path: &str,
    options: &[String],
    default_label: &str,
    refresh: bool,
) {
    let cur = panel.settings.str_at(path);
    ui.horizontal(|ui| {
        crt_label(ui, &format!("> {label}"), GREEN)
            .on_hover_text(format!("{path}\n{}", help(panel, path)));
        let shown = if cur.is_empty() {
            default_label.to_string()
        } else {
            cur.clone()
        };
        let mut pick: Option<String> = None;
        egui::ComboBox::from_id_salt(path)
            .selected_text(shown)
            .width(ui.available_width() - if refresh { 40.0 } else { 4.0 })
            .truncate()
            .show_ui(ui, |ui| {
                if ui.selectable_label(cur.is_empty(), default_label).clicked() {
                    pick = Some(String::new());
                }
                for d in options {
                    if ui.selectable_label(*d == cur, d).clicked() {
                        pick = Some(d.clone());
                    }
                }
                if !cur.is_empty() && !options.contains(&cur) {
                    let _ = ui.selectable_label(true, format!("{cur} (not found)"));
                }
            });
        if refresh
            && crt_button(ui, "↻", GREEN)
                .on_hover_text("Rescan audio devices")
                .clicked()
        {
            panel.refresh_devices();
        }
        if let Some(v) = pick
            && v != cur
        {
            let r = panel.apply(path, Value::String(v));
            err(panel, r);
        }
    });
}

fn audio(panel: &mut Panel, ui: &mut Ui) {
    let outputs = panel.devices.0.clone();
    device_combo(
        panel,
        ui,
        "CAPTURE ",
        "audio.device",
        &outputs,
        "System default output",
        true,
    );
    ui.add_space(3.0);
    let mut sync = panel.settings.bool_at("audio.sync_out.enabled");
    let r = crt_check(ui, &mut sync, "Sync-out (delay audio to match visuals)")
        .on_hover_text("audio.sync_out.enabled (restarts the visualiser)");
    if r.changed() {
        let r = panel.apply("audio.sync_out.enabled", Value::Boolean(sync));
        err(panel, r);
    }
    if sync {
        let speakers: Vec<String> = outputs
            .iter()
            .filter(|d| !d.contains("CABLE"))
            .cloned()
            .collect();
        device_combo(
            panel,
            ui,
            "PLAY ON ",
            "audio.sync_out.output_device",
            &speakers,
            "Windows default",
            false,
        );
        key_slider(
            panel,
            ui,
            "SYNC DELAY",
            "audio.sync_out.delay_ms",
            (20.0, 1000.0, 10.0),
            |v| format!("{v:.0} ms"),
            true,
        );
    }
    crt_label_sized(
        ui,
        "  needs VB-Cable: Windows output -> \"CABLE Input\"",
        DIM,
        17.0,
    );
    ui.add_space(2.0);
    key_slider(
        panel,
        ui,
        "LATENCY OFFSET",
        "audio.latency_offset_ms",
        (0.0, 500.0, 5.0),
        |v| format!("{v:.0} ms"),
        true,
    );
}

fn feel(panel: &mut Panel, ui: &mut Ui) {
    for f in Feel::ALL {
        let x = f.read(panel.settings.as_ref());
        let changed = f.keys().iter().any(|k| panel.settings.is_overridden(k));
        let label = format!(
            "{}{}",
            f.label().to_uppercase(),
            if changed { "*" } else { "" }
        );
        let line = leader_line(&label, &f.readout(panel.settings.as_ref()), chars(ui));
        crt_label(ui, &line, GREEN).on_hover_text(f.tooltip());
        let mut frac = x;
        let keys = f.keys();
        let first = keys[0].rsplit('.').next().unwrap_or(keys[0]);
        let drives = if keys.len() > 1 {
            format!("{first} +{}", keys.len() - 1)
        } else {
            first.to_string()
        };
        let resp = ui
            .horizontal(|ui| {
                let w = (ui.available_width() * 0.58).floor();
                let resp = meter_slider(ui, &mut frac, w, 14, 48).on_hover_text(f.tooltip());
                ui.add_space(4.0);
                crt_label_sized(ui, &format!("-> {drives}"), DIM, 16.0).on_hover_text(f.tooltip());
                resp
            })
            .inner;
        if resp.changed() {
            match f.apply(panel.settings.as_mut(), frac) {
                Ok(keys) => {
                    for k in &keys {
                        panel.errors.remove(*k);
                    }
                    panel.changed(&keys);
                    panel.simple_error = None;
                }
                Err(e) => panel.simple_error = Some(e),
            }
        }
        ui.add_space(3.0);
    }
    if ui.available_height() > 40.0 {
        ui.add_space(2.0);
        crt_wrapped(
            ui,
            "Friendly knobs over Advanced keys; the middle is the shipped default. Hover for details.",
            FAINT.gamma_multiply(2.6),
            16.0,
        );
    }
}

fn controls(panel: &mut Panel, ui: &mut Ui, rect: Rect) {
    let mut c = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let running = panel.status.running;
    let bs = vec2(96.0, 28.0);
    if win_icon_button(&mut c, Icon::Play, "START", bs, !running).clicked() {
        panel.host_start();
    }
    if win_icon_button(&mut c, Icon::Stop, "STOP", bs, running).clicked() {
        panel.host_stop();
    }
    if win_icon_button(&mut c, Icon::Restart, "RESTART", bs, true).clicked() {
        panel.host_restart();
    }
    c.add_space(6.0);
    let line_rect = Rect::from_min_max(
        pos2(c.cursor().left(), rect.top() + 4.0),
        pos2(rect.right() - 1.0, rect.bottom() - 4.0),
    );
    let p = c.painter().clone();
    p.rect_filled(line_rect, 0.0, CRT_BG);
    let (text, color) = match &panel.simple_error {
        Some(e) => (format!("ERR {e}"), RED),
        None if running => (format!("RUN> {}", panel.status.message), GREEN),
        None => (format!("IDLE> {}", panel.status.message), AMBER),
    };
    let pc = p.with_clip_rect(line_rect.shrink(3.0).with_max_x(line_rect.right() - 24.0));
    glow_text(
        &pc,
        pos2(line_rect.left() + 8.0, line_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &text,
        crt(CRT_SIZE),
        color,
    );
    // blinking prompt cursor
    let t = c.input(|i| i.time);
    if (t * 2.0) as i64 % 2 == 0 {
        let x = line_rect.right() - 16.0;
        p.rect_filled(
            Rect::from_min_size(pos2(x, line_rect.center().y - 7.0), vec2(8.0, 14.0)),
            0.0,
            GREEN,
        );
    }
    crt_overlay(&p, line_rect);
    bevel_sunken(&p, line_rect);
}
