//! The DMX tab: real stage lights, and which virtual light each one acts like.
//!
//! The lights are one setting, the array of tables `dmx.fixtures`. The pure part (reading and writing it,
//! channel layouts, free addresses, warnings) is at the top.

use crate::app::Panel;
use crate::backend::{Settings, SettingsExt};
use crate::theme::*;
use egui::{Rect, Sense, Ui, UiBuilder, pos2, vec2};
use osc_core::dmx::{Channel, DmxFixture, LightId, MAX_LIGHTS, UNIVERSE};
use toml::Value;

const LIGHTS: &str = "dmx.fixtures";
/// Holds one light at steady white.
pub const TEST: &str = "dmx.test";
/// Where that light points.
pub const TEST_AIM: &str = "dmx.test_aim";

/// `dmx.output` values and their labels.
const OUTPUTS: [(&str, &str); 4] = [
    ("usb", "USB adapter"),
    ("usb_pro", "USB adapter, ENTTEC Pro type"),
    ("artnet", "Network: Art-Net"),
    ("sacn", "Network: sACN"),
];

/// A usual channel layout.
struct Layout {
    label: &'static str,
    channels: &'static str,
    dimmer_range: [u8; 2],
    /// How far a moving head tilts, degrees.
    tilt_range: f32,
}

/// Off is 0, dimming runs from 8 to 134, above that the light strobes by itself.
const HEAD_DIMMER: [u8; 2] = [8, 134];

const LAYOUTS: [Layout; 9] = [
    Layout {
        label: "Dimmer only · 1 ch",
        channels: "dimmer",
        dimmer_range: [0, 255],
        tilt_range: 270.0,
    },
    Layout {
        label: "RGB · 3 ch",
        channels: "red green blue",
        dimmer_range: [0, 255],
        tilt_range: 270.0,
    },
    Layout {
        label: "RGBW · 4 ch",
        channels: "red green blue white",
        dimmer_range: [0, 255],
        tilt_range: 270.0,
    },
    Layout {
        label: "RGB par · 7 ch",
        channels: "dimmer red green blue 0 0 0",
        dimmer_range: [0, 255],
        tilt_range: 270.0,
    },
    Layout {
        label: "RGBW par · 8 ch",
        channels: "dimmer red green blue white 0 0 0",
        dimmer_range: [0, 255],
        tilt_range: 270.0,
    },
    Layout {
        label: "RGBW moving head, speed on 8 · 9 ch",
        channels: "pan tilt dimmer red green blue white 0 0",
        dimmer_range: HEAD_DIMMER,
        tilt_range: 270.0,
    },
    // Small 7 x LED wash heads whose manual has "Pan&Tilt Speed" third (fifth with 14 channels), then a dimmer
    // that only dims, the colours, and "Rest" (a reset) last. The speed runs from fast (0) to slow.
    Layout {
        label: "RGBW moving head, speed on 3 · 9 ch",
        channels: "pan tilt 0 dimmer red green blue white 0",
        dimmer_range: [0, 255],
        tilt_range: 210.0,
    },
    Layout {
        label: "RGBW moving head, plain dimmer · 14 ch",
        channels: "pan pan_fine tilt tilt_fine 0 dimmer red green blue white 0 0 0 0",
        dimmer_range: [0, 255],
        tilt_range: 210.0,
    },
    Layout {
        label: "RGBW moving head · 14 ch",
        channels: "pan pan_fine tilt tilt_fine 0 dimmer red green blue white 0 0 0 0",
        dimmer_range: HEAD_DIMMER,
        tilt_range: 270.0,
    },
];

/// The layout a light has. Some differ only in what their dimmer does.
fn layout_of(l: &DmxFixture) -> Option<usize> {
    let same = |x: &Layout| x.channels() == l.channels;
    let exact = LAYOUTS
        .iter()
        .position(|x| same(x) && x.dimmer_range == l.dimmer_range);
    exact.or_else(|| LAYOUTS.iter().position(same))
}

impl Layout {
    fn channels(&self) -> Vec<Channel> {
        self.channels
            .split(' ')
            .filter_map(|c| Channel::try_from(c.to_owned()).ok())
            .collect()
    }
}

/// The lights in the settings.
pub fn lights(s: &dyn Settings) -> Vec<DmxFixture> {
    s.get(LIGHTS)
        .and_then(|v| v.try_into().ok())
        .unwrap_or_default()
}

fn to_value(lights: &[DmxFixture]) -> Value {
    fn clean(v: &mut Value) {
        match v {
            // 0.7, not 0.699999988079071.
            Value::Float(f) => *f = (*f * 1e4).round() / 1e4,
            Value::Array(a) => a.iter_mut().for_each(clean),
            Value::Table(t) => t.iter_mut().for_each(|(_, v)| clean(v)),
            _ => {}
        }
    }
    let mut v = Value::try_from(lights).unwrap_or_else(|_| Value::Array(vec![]));
    clean(&mut v);
    v
}

/// The first address with `n` free channels, else 1.
fn free_address(lights: &[DmxFixture], n: usize) -> u16 {
    let mut taken = [false; UNIVERSE + 1];
    for l in lights {
        for t in taken.iter_mut().take(l.end()).skip(l.address.into()) {
            *t = true;
        }
    }
    (1..=(UNIVERSE + 1).saturating_sub(n))
        .find(|&a| taken[a..a + n].iter().all(|t| !t))
        .map_or(1, |a| a as u16)
}

/// The light after `lights[i]`'s first overlap, if they share channels without being twins.
fn overlap(lights: &[DmxFixture], i: usize) -> Option<usize> {
    let a = &lights[i];
    lights.iter().enumerate().position(|(j, b)| {
        let twins = a.address == b.address && a.channels == b.channels;
        j != i && !twins && usize::from(a.address) < b.end() && usize::from(b.address) < a.end()
    })
}

/// What is wrong with light `i`, if anything.
fn warning(s: &dyn Settings, lights: &[DmxFixture], i: usize) -> Option<String> {
    let l = &lights[i];
    if !l.follow.exists(&crate::rig::placement(s)) {
        return Some(format!(
            "The rig has no {}, so this light stays dark. Pick another, or add it on the Show tab.",
            l.follow.label().to_lowercase()
        ));
    }
    overlap(lights, i).map(|j| {
        format!(
            "Shares channels with light {}. Give each light its own address.",
            j + 1
        )
    })
}

fn title(l: &DmxFixture, i: usize) -> String {
    if l.name.is_empty() {
        format!("Light {}", i + 1)
    } else {
        l.name.clone()
    }
}

/// Store the lights.
fn save(panel: &mut Panel, lights: &[DmxFixture]) {
    let r = panel.apply(LIGHTS, to_value(lights));
    panel.simple_error = r.err();
}

fn set(panel: &mut Panel, path: &str, v: Value) {
    let r = panel.apply(path, v);
    panel.simple_error = r.err();
}

/// Add a light after the others: a copy of the selected one, or a first RGB light.
pub(crate) fn add(panel: &mut Panel) {
    let mut all = lights(panel.settings());
    if all.len() >= MAX_LIGHTS {
        return;
    }
    let mut new = all.get(panel.dmx_light).cloned().unwrap_or_default();
    new.name.clear();
    // The next virtual light nothing follows yet.
    let rig = crate::rig::placement(panel.settings());
    let unused = |id: &LightId| all.iter().all(|l| l.follow != *id);
    let mut next = LightId::all(&rig).into_iter();
    if let Some(id) = next.find(|id| unused(id) && same_group(*id, new.follow)) {
        new.follow = id;
    }
    new.address = free_address(&all, new.channels.len());
    all.push(new);
    panel.end_light_test();
    panel.dmx_light = all.len() - 1;
    save(panel, &all);
}

fn same_group(a: LightId, b: LightId) -> bool {
    matches!((a, b), (LightId::Rig(p, k, _), LightId::Rig(q, l, _)) if p == q && k == l)
}

/// Remove the selected light.
pub(crate) fn remove(panel: &mut Panel) {
    let mut all = lights(panel.settings());
    if panel.dmx_light < all.len() {
        all.remove(panel.dmx_light);
        panel.end_light_test();
        panel.dmx_light = panel.dmx_light.min(all.len().saturating_sub(1));
        save(panel, &all);
    }
}

// ------------------------------------------------------------------------------------- UI

const SZ: f32 = 18.0;

pub fn ui(panel: &mut Panel, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let w = 316.0;
    let column = |ui: &mut Ui, r: Rect| {
        ui.new_child(
            UiBuilder::new()
                .max_rect(r)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        )
    };
    let mut l = column(ui, Rect::from_min_size(area.min, vec2(w, area.height())));
    group_box(&mut l, "OUTPUT", |ui| {
        crt_pane(ui, 0.0, |ui| output(panel, ui))
    });
    l.add_space(2.0);
    group_box(&mut l, "YOUR LIGHTS", |ui| {
        let h = ui.available_height() - 10.0;
        crt_pane(ui, h, |ui| list(panel, ui))
    });
    let right = Rect::from_min_max(pos2(area.left() + w + 10.0, area.top()), area.max);
    let mut r = column(ui, right);
    let all = lights(panel.settings());
    let name = all.get(panel.dmx_light).map(|l| title(l, panel.dmx_light));
    group_box(&mut r, name.as_deref().unwrap_or("LIGHT"), |ui| {
        let h = ui.available_height() - 10.0;
        crt_pane(ui, h, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("dmx-light")
                .auto_shrink([false, false])
                .show(ui, |ui| match name {
                    Some(_) => editor(panel, ui, all),
                    None => intro(ui),
                })
        })
    });
}

/// `> LABEL` in a fixed-width column, then the editors.
fn row<R>(ui: &mut Ui, label: &str, tip: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(92.0, 20.0), Sense::hover());
        glow_text(
            ui.painter(),
            r.left_center(),
            egui::Align2::LEFT_CENTER,
            &if label.is_empty() {
                String::new()
            } else {
                format!("> {label}")
            },
            crt(SZ),
            GREEN,
        );
        resp.on_hover_text(tip);
        add(ui)
    })
    .inner
}

fn combo<T: PartialEq + Clone>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    shown: &str,
    options: impl IntoIterator<Item = (T, String)>,
    current: Option<&T>,
) -> Option<T> {
    let mut pick = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for (v, label) in options {
                let on = current == Some(&v);
                if ui.selectable_label(on, label).clicked() && !on {
                    pick = Some(v);
                }
            }
        });
    pick
}

fn text(ui: &mut Ui, id: &str, value: &mut String, hint: &str) -> bool {
    ui.add(
        egui::TextEdit::singleline(value)
            .id(egui::Id::unique(("dmx", id)))
            .font(crt(SZ))
            .text_color(GREEN_HOT)
            .hint_text(hint)
            .desired_width(ui.available_width() - 6.0)
            .margin(vec2(4.0, 1.0)),
    )
    .changed()
}

fn output(panel: &mut Panel, ui: &mut Ui) {
    let mut on = panel.settings.bool_at("dmx.enabled");
    if crt_check(ui, &mut on, "Send the show to my lights").changed() {
        set(panel, "dmx.enabled", Value::Boolean(on));
    }
    let cur = panel.settings.str_at("dmx.output");
    let label = OUTPUTS.iter().find(|(v, _)| *v == cur).map_or("", |o| o.1);
    let options = OUTPUTS.map(|(v, l)| (v.to_owned(), l.to_owned()));
    let w = ui.available_width() - 4.0;
    if let Some(v) = combo(ui, "dmx-output", w, label, options, Some(&cur)) {
        set(panel, "dmx.output", Value::String(v));
    }
    if cur.starts_with("usb") {
        let port = panel.settings.str_at("dmx.port");
        let mut options = vec![(String::new(), "Find it automatically".to_owned())];
        options.extend(panel.serial_ports.iter().map(|p| (p.clone(), p.clone())));
        let shown = if port.is_empty() {
            &options[0].1
        } else {
            &port
        }
        .clone();
        ui.horizontal(|ui| {
            let w = ui.available_width() - 40.0;
            if let Some(v) = combo(ui, "dmx-port", w, &shown, options, Some(&port)) {
                set(panel, "dmx.port", Value::String(v));
            }
            if crt_button(ui, "↻", GREEN)
                .on_hover_text("Look for adapters again")
                .clicked()
            {
                panel.refresh_devices();
            }
        });
    } else {
        let mut host = panel.settings.str_at("dmx.host");
        row(ui, "ADDRESS", "The node's IP address", |ui| {
            if text(ui, "host", &mut host, "everyone") {
                set(panel, "dmx.host", Value::String(host));
            }
        });
        let mut u = panel.settings.i64_at("dmx.universe");
        row(ui, "UNIVERSE", "Art-Net counts from 0, sACN from 1", |ui| {
            if ui
                .add(egui::DragValue::new(&mut u).range(0..=32767))
                .changed()
            {
                set(panel, "dmx.universe", Value::Integer(u));
            }
        });
    }
    let mut b = panel.settings.f64_at("dmx.brightness") as f32;
    row(ui, "LEVEL", "Brightness of all lights", |ui| {
        let w = ui.available_width() - 4.0;
        if meter_slider(ui, &mut b, w, 16, 20).changed() {
            set(
                panel,
                "dmx.brightness",
                Value::Float((f64::from(b) * 1e4).round() / 1e4),
            );
        }
    });
}

fn list(panel: &mut Panel, ui: &mut Ui) {
    let all = lights(panel.settings());
    ui.horizontal(|ui| {
        if crt_button(ui, "+ ADD", GREEN_HOT)
            .on_hover_text("Add a light: a copy of the selected one, at the next free address")
            .clicked()
        {
            add(panel);
        }
        if !all.is_empty() && crt_button(ui, "REMOVE", AMBER).clicked() {
            remove(panel);
        }
    });
    ui.add_space(4.0);
    let notice = if let Some(e) = &panel.simple_error {
        Some((e.clone(), RED))
    } else if matches!(
        panel.settings.str_at("show.style").as_str(),
        "classic" | "oscilliscape"
    ) {
        Some((
            "This show style has no stage lights to follow: only the strobe will work.".into(),
            AMBER,
        ))
    } else {
        None
    };
    if let Some((text, color)) = notice {
        crt_wrapped(ui, &text, color, 16.0);
    }
    egui::ScrollArea::vertical()
        .id_salt("dmx-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, l) in all.iter().enumerate() {
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
                let on = i == panel.dmx_light;
                let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                if on {
                    p.rect_filled(r, 0.0, FAINT);
                } else if resp.hovered() {
                    p.rect_filled(r, 0.0, FAINT.gamma_multiply(0.5));
                }
                let warn = warning(panel.settings(), &all, i);
                let color = match (&warn, on) {
                    (Some(_), _) => AMBER,
                    (None, true) => GREEN_HOT,
                    (None, false) => GREEN,
                };
                let ch = format!("ch {}-{}", l.address, l.end() - 1);
                let at = pos2(r.right() - 4.0, r.top() + 11.0);
                let ch = glow_text(&p, at, egui::Align2::RIGHT_CENTER, &ch, crt(SZ), color);
                let name_p = p.with_clip_rect(p.clip_rect().with_max_x(ch.left() - 8.0));
                let at = pos2(r.left() + 6.0, r.top() + 11.0);
                let name = title(l, i);
                glow_text(
                    &name_p,
                    at,
                    egui::Align2::LEFT_CENTER,
                    &name,
                    crt(SZ),
                    color,
                );
                let at = pos2(r.left() + 22.0, r.top() + 28.0);
                let like = format!("= {}", l.follow.label());
                glow_text(&p, at, egui::Align2::LEFT_CENTER, &like, crt(16.0), DIM);
                let resp = match warn {
                    Some(w) => resp.on_hover_text(w),
                    None => resp,
                };
                if resp.clicked() && !on {
                    panel.end_light_test();
                    panel.dmx_light = i;
                }
            }
        });
}

fn intro(ui: &mut Ui) {
    for line in [
        "Real DMX lights can play the show.",
        "1. Plug in the adapter and tick \"Send the show to my lights\".",
        "2. Press + ADD for each light.",
        "3. Pick its channel layout (see its manual) and type the address set on the light.",
        "4. Choose which virtual light it acts like.",
    ] {
        crt_wrapped(ui, line, GREEN, SZ);
        ui.add_space(4.0);
    }
}

fn degrees(ui: &mut Ui, v: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    ui.add_sized(
        vec2(64.0, 18.0),
        egui::DragValue::new(v)
            .range(range)
            .speed(1.0)
            .suffix("°")
            .fixed_decimals(0),
    )
    .changed()
}

/// Pan or tilt: range, offset, direction and limits.
#[allow(clippy::too_many_arguments)]
fn axis(
    ui: &mut Ui,
    label: &str,
    range: &mut f32,
    max: f32,
    offset: &mut f32,
    turn: f32,
    invert: &mut bool,
    limit: &mut [f32; 2],
) -> bool {
    let mut changed = false;
    let small = |ui: &mut Ui, t: &str| {
        crt_label_sized(ui, t, DIM, 16.0);
    };
    row(ui, label, "How the head moves", |ui| {
        small(ui, "range");
        changed |= degrees(ui, range, 1.0..=max);
        small(ui, "turn by");
        changed |= degrees(ui, offset, -turn..=turn);
        changed |= crt_check(ui, invert, "reverse").changed();
    });
    row(
        ui,
        "",
        "Keep the head inside this part of its range",
        |ui| {
            small(ui, "only from");
            for i in 0..2 {
                let (lo, hi) = if i == 0 {
                    (0.0, limit[1])
                } else {
                    (limit[0], 1.0)
                };
                let mut pct = limit[i] * 100.0;
                let drag = egui::DragValue::new(&mut pct)
                    .range(lo * 100.0..=hi * 100.0)
                    .speed(0.5)
                    .suffix(" %")
                    .fixed_decimals(0);
                if ui.add_sized(vec2(56.0, 18.0), drag).changed() {
                    limit[i] = (pct / 100.0).clamp(lo, hi);
                    changed = true;
                }
                small(ui, if i == 0 { "to" } else { "of the range" });
            }
        },
    );
    changed
}

fn editor(panel: &mut Panel, ui: &mut Ui, mut all: Vec<DmxFixture>) {
    let i = panel.dmx_light;
    let rig = crate::rig::placement(panel.settings());
    let warn = warning(panel.settings(), &all, i);
    let l = &mut all[i];
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = 5.0;

    row(ui, "NAME", "Any name you like", |ui| {
        changed |= text(
            ui,
            &format!("name{i}"),
            &mut l.name,
            &format!("Light {}", i + 1),
        );
    });
    row(ui, "ACTS LIKE", "The virtual light it copies", |ui| {
        let options = LightId::all(&rig).into_iter().map(|id| (id, id.label()));
        let w = ui.available_width() - 6.0;
        if let Some(id) = combo(
            ui,
            "dmx-follow",
            w,
            &l.follow.label(),
            options,
            Some(&l.follow),
        ) {
            l.follow = id;
            changed = true;
        }
    });
    if let Some(w) = warn {
        crt_wrapped(ui, &format!("! {w}"), AMBER, 16.0);
    }
    row(ui, "CHANNEL", "The DMX address set on the light", |ui| {
        let last = (UNIVERSE + 1 - l.channels.len().min(UNIVERSE)) as u16;
        let drag = egui::DragValue::new(&mut l.address)
            .range(1..=last)
            .speed(0.2);
        changed |= ui.add_sized(vec2(56.0, 18.0), drag).changed();
        crt_label_sized(ui, &format!("to {}", l.end() - 1), DIM, 16.0);
        let on = panel.settings.i64_at(TEST) == i as i64 + 1;
        let (label, color) = if on {
            ("STOP TEST", AMBER)
        } else {
            ("TEST", GREEN)
        };
        if crt_button(ui, label, color)
            .on_hover_text(
                "Hold this light at steady white, the others dark (while the visualiser runs)",
            )
            .clicked()
        {
            if on {
                panel.end_light_test();
            } else {
                set(panel, TEST, Value::Integer(i as i64 + 1));
            }
        }
        if on && !panel.status.running {
            crt_label_sized(ui, "start the visualiser", AMBER, 16.0);
        }
    });
    row(ui, "LEVEL", "Brightness of this light", |ui| {
        let w = ui.available_width() - 6.0;
        changed |= meter_slider(ui, &mut l.brightness, w, 20, 20).changed();
    });

    ui.add_space(2.0);
    row(ui, "LAYOUT", "What each of its channels does", |ui| {
        let current = layout_of(l);
        let shown = current.map_or("Custom", |k| LAYOUTS[k].label);
        let options = LAYOUTS
            .iter()
            .enumerate()
            .map(|(k, x)| (k, x.label.to_owned()));
        let w = ui.available_width() - 6.0;
        if let Some(k) = combo(ui, "dmx-layout", w, shown, options, current.as_ref()) {
            l.channels = LAYOUTS[k].channels();
            l.dimmer_range = LAYOUTS[k].dimmer_range;
            l.tilt_range = LAYOUTS[k].tilt_range;
            l.address = l.address.min((UNIVERSE + 1 - l.channels.len()) as u16);
            changed = true;
        }
    });
    crt_wrapped(
        ui,
        "These are common layouts. Check yours against the light's manual.",
        DIM,
        16.0,
    );
    changed |= channels(ui, l);
    if l.channels.contains(&Channel::Dimmer) {
        row(
            ui,
            "DIMMER",
            "The part of the channel that dims. Above it, many lights strobe by themselves",
            |ui| {
                let [lo, hi] = l.dimmer_range;
                for (k, range) in [(0, 0..=hi), (1, lo..=255)] {
                    crt_label_sized(ui, ["dims from", "to"][k], DIM, 16.0);
                    let drag = egui::DragValue::new(&mut l.dimmer_range[k])
                        .range(range)
                        .speed(0.5);
                    changed |= ui.add_sized(vec2(48.0, 18.0), drag).changed();
                }
            },
        );
    }
    if l.moves() {
        ui.add_space(2.0);
        if panel.settings.i64_at(TEST) == i as i64 + 1 {
            aim_test(panel, ui);
        }
        changed |= axis(
            ui,
            "PAN",
            &mut l.pan_range,
            1080.0,
            &mut l.pan_offset,
            360.0,
            &mut l.invert_pan,
            &mut l.pan_limit,
        );
        changed |= axis(
            ui,
            "TILT",
            &mut l.tilt_range,
            720.0,
            &mut l.tilt_offset,
            180.0,
            &mut l.invert_tilt,
            &mut l.tilt_limit,
        );
    }
    if changed {
        save(panel, &all);
    }
}

/// Points the light under test somewhere known, to set up its pan and tilt.
fn aim_test(panel: &mut Panel, ui: &mut Ui) {
    let now = panel.settings.str_at(TEST_AIM);
    row(ui, "POINT IT", "Where the light should point now", |ui| {
        for (value, label) in [
            ("up", "UP"),
            ("front", "TO VIEWERS"),
            ("left", "LEFT"),
            ("right", "RIGHT"),
        ] {
            let color = if now == value { AMBER } else { GREEN };
            if crt_button(ui, label, color).clicked() {
                set(panel, TEST_AIM, Value::String(value.into()));
            }
        }
    });
    crt_wrapped(
        ui,
        "Left and right as you look at the screen. TO VIEWERS points elsewhere? Change pan's TURN BY. Left and \
         right swapped? Reverse pan. Not level? Change tilt's RANGE.",
        DIM,
        16.0,
    );
}

fn channel_label(c: Channel) -> String {
    match c {
        Channel::Fixed(_) => "always".into(),
        c => c.to_string().replace('_', " "),
    }
}

/// One picker per channel, three to a row, and + / − at the end.
fn channels(ui: &mut Ui, l: &mut DmxFixture) -> bool {
    let mut changed = false;
    let n = l.channels.len();
    // The width of a picker, after its number.
    let cell = ((ui.available_width() - 12.0) / 3.0 - 34.0).min(130.0);
    for (r, three) in l.channels.chunks_mut(3).enumerate() {
        ui.horizontal(|ui| {
            for (i, c) in three.iter_mut().enumerate() {
                let k = 3 * r + i;
                crt_label_sized(ui, &format!("{:>2}", k + 1), DIM, SZ);
                let options = Channel::NAMES
                    .iter()
                    .map(|(c, _)| *c)
                    .chain([match *c {
                        Channel::Fixed(v) => Channel::Fixed(v),
                        _ => Channel::Fixed(0),
                    }])
                    .map(|c| (c, channel_label(c)));
                let fixed = matches!(c, Channel::Fixed(_));
                let w = if fixed { cell - 44.0 } else { cell };
                if let Some(v) = combo(ui, ("dmx-ch", k), w, &channel_label(*c), options, Some(&*c))
                {
                    *c = v;
                    changed = true;
                }
                if let Channel::Fixed(v) = c {
                    let drag = egui::DragValue::new(v).speed(0.5);
                    changed |= ui
                        .add_sized(vec2(38.0, 18.0), drag)
                        .on_hover_text(
                            "0 = unused. A shutter channel may need a fixed value to stay open",
                        )
                        .changed();
                }
            }
        });
    }
    ui.horizontal(|ui| {
        if l.end() <= UNIVERSE && crt_button(ui, "+ CHANNEL", GREEN).clicked() {
            l.channels.push(Channel::Fixed(0));
            changed = true;
        }
        if n > 1 && crt_button(ui, "- CHANNEL", GREEN).clicked() {
            l.channels.pop();
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{MockHost, MockStore};

    fn panel() -> Panel {
        let mut p = Panel::new(Box::new(MockStore::new()), Box::new(MockHost::default()));
        p.tab = crate::app::Tab::Dmx;
        p
    }

    #[test]
    fn lights_are_added_beside_each_other_and_removed() {
        let mut p = panel();
        for _ in 0..3 {
            add(&mut p);
        }
        let all = lights(p.settings());
        let at: Vec<u16> = all.iter().map(|l| l.address).collect();
        assert_eq!(at, [1, 4, 7]);
        let follow: Vec<String> = all.iter().map(|l| l.follow.to_string()).collect();
        assert_eq!(
            follow,
            [
                "floor.spotlight.1",
                "floor.spotlight.2",
                "floor.spotlight.3"
            ]
        );
        assert!((0..3).all(|i| warning(p.settings(), &all, i).is_none()));
        p.dmx_light = 1;
        remove(&mut p);
        // The gap is used again.
        add(&mut p);
        let at: Vec<u16> = lights(p.settings()).iter().map(|l| l.address).collect();
        assert_eq!(at, [1, 7, 4]);
        for _ in 0..3 {
            p.dmx_light = 0;
            remove(&mut p);
        }
        assert!(lights(p.settings()).is_empty());
        remove(&mut p);
    }

    #[test]
    fn warns_about_missing_lights_and_shared_channels() {
        let mut p = panel();
        add(&mut p);
        add(&mut p);
        let mut all = lights(p.settings());
        all[1].address = 3;
        assert!(warning(p.settings(), &all, 0).unwrap().contains("light 2"));
        // Two of the same light at one address are fine.
        all[1].address = 1;
        assert_eq!(warning(p.settings(), &all, 0), None);
        all[0].follow = LightId::try_from("front.wash.9".to_owned()).unwrap();
        assert!(
            warning(p.settings(), &all, 0)
                .unwrap()
                .contains("front wash 9")
        );
    }

    #[test]
    fn layouts_are_complete_and_settings_stay_tidy() {
        for l in &LAYOUTS {
            let n: usize = l.label.split(' ').rev().nth(1).unwrap().parse().unwrap();
            assert_eq!(l.channels().len(), n, "{}", l.label);
        }
        // Each one is recognised again, also after its dimmer was changed.
        for (k, x) in LAYOUTS.iter().enumerate() {
            let mut l = DmxFixture {
                channels: x.channels(),
                dimmer_range: x.dimmer_range,
                ..DmxFixture::default()
            };
            assert_eq!(layout_of(&l), Some(k), "{}", x.label);
            l.dimmer_range = [1, 99];
            assert!(layout_of(&l).is_some());
        }
        let l = DmxFixture {
            brightness: 0.7,
            ..DmxFixture::default()
        };
        assert!(to_value(&[l]).to_string().contains("brightness = 0.7,"));
    }

    #[test]
    fn a_light_test_ends_with_its_tab_or_panel() {
        let mut s = MockStore::new();
        s.set(TEST, Value::Integer(2)).unwrap();
        let mut p = Panel::new(Box::new(s), Box::new(MockHost::default()));
        assert_eq!(p.settings().i64_at(TEST), 0);
        add(&mut p);
        set(&mut p, TEST, Value::Integer(1));
        set(&mut p, TEST_AIM, Value::String("left".into()));
        remove(&mut p);
        assert_eq!(p.settings().i64_at(TEST), 0);
        assert_eq!(p.settings().str_at(TEST_AIM), "up");
    }
}
