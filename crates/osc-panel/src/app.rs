//! Panel state and the top-level frame: title bar, tabs, the restart bar, the status bar and the
//! confirm dialogs (reset all; switching a flash limit off). The tab pages live in `simple.rs`, `show.rs`, `cathedral.rs`, `dmx.rs`,
//! `advanced.rs` and `about.rs`.

use crate::backend::{Settings, SettingsExt};
use crate::theme::{self, *};
use egui::{Rect, Ui, pos2, vec2};
use osc_settings::{Host, HostStatus};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long after the last successful edit the overrides are written.
pub const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
/// How often host status is polled while idle (also the cursor blink).
pub const IDLE_REPAINT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Simple,
    /// Phase 14E: the light show.
    Show,
    /// Phase 16: the walk-in church.
    Cathedral,
    Colours,
    /// Real stage lights.
    Dmx,
    Advanced,
    About,
}

/// Requests for the window, filled by the drawn title bar.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowRequests {
    pub close: bool,
    pub minimize: bool,
    pub maximize: bool,
    pub drag: bool,
}

pub struct Panel {
    pub(crate) settings: Box<dyn Settings>,
    pub(crate) host: Box<dyn Host>,
    pub tab: Tab,
    /// Selected tree section on the Advanced tab.
    pub section: String,
    pub search: String,
    /// Editor text that differs from the stored value (being typed, or rejected).
    pub(crate) drafts: HashMap<String, String>,
    /// Inline errors per key (parse errors and `Store::set` rejections).
    pub errors: HashMap<String, String>,
    /// Errors from the Simple tab, shown in its status line.
    pub(crate) simple_error: Option<String>,
    dirty_since: Option<Instant>,
    save_error: Option<String>,
    last_saved: Option<Instant>,
    /// Restart keys changed since the visualiser last (re)started.
    pub restart_keys: Vec<String>,
    pub confirm_reset: bool,
    /// A flash-limit key (`model::FLASH_LIMIT_KEYS`) waiting for the user to confirm switching it off.
    pub confirm_opt_out: Option<String>,
    pub(crate) devices: (Vec<String>, Vec<String>),
    pub(crate) status: HostStatus,
    /// Phase 16: the Cathedral's status, and its tab's state.
    pub(crate) cathedral_status: HostStatus,
    pub cathedral: crate::cathedral::CathedralUi,
    pub window: WindowRequests,
    /// Phase 13: the Colours tab's editor state.
    pub colors: crate::colours::ColorsState,
    /// Phase 14E: the stage-light tier the visualiser's `auto` quality last reported on its status line.
    pub(crate) stage_tier: Option<String>,
    /// Advanced tab: a sub-group heading to scroll to (`model::DESK_GROUPS` index).
    pub(crate) group_jump: Option<usize>,
    /// DMX tab: the light being edited.
    pub dmx_light: usize,
    pub(crate) serial_ports: Vec<String>,
}

impl Panel {
    pub fn new(settings: Box<dyn Settings>, mut host: Box<dyn Host>) -> Panel {
        let devices = host.devices();
        let status = host.status();
        let serial_ports = host.serial_ports();
        let cathedral_status = host.cathedral_status();
        let mut panel = Panel {
            settings,
            host,
            tab: Tab::Simple,
            section: "analysis.impact".into(),
            search: String::new(),
            drafts: HashMap::new(),
            errors: HashMap::new(),
            simple_error: None,
            dirty_since: None,
            save_error: None,
            last_saved: None,
            restart_keys: Vec::new(),
            confirm_reset: false,
            confirm_opt_out: None,
            devices,
            status,
            cathedral_status,
            cathedral: Default::default(),
            window: WindowRequests::default(),
            colors: Default::default(),
            stage_tier: None,
            group_jump: None,
            dmx_light: 0,
            serial_ports,
        };
        // A light test left on by a panel that was closed.
        panel.end_light_test();
        panel
    }

    /// Switch the DMX light test off, if it is on.
    pub(crate) fn end_light_test(&mut self) {
        if self.settings.i64_at(crate::dmx::TEST) != 0 {
            self.reset_key(crate::dmx::TEST);
        }
        if self.settings.str_at(crate::dmx::TEST_AIM) != "up" {
            self.reset_key(crate::dmx::TEST_AIM);
        }
    }

    pub fn settings(&self) -> &dyn Settings {
        self.settings.as_ref()
    }

    /// Direct access to the store (screenshots, tests). Bypasses the panel's bookkeeping.
    pub fn settings_mut(&mut self) -> &mut dyn Settings {
        self.settings.as_mut()
    }

    /// Set one key from any editor. Records the error inline on failure; schedules a save on success.
    ///
    /// Switching a flash limit off (from any tab) isn't applied here: it opens the photosensitivity
    /// confirm dialog instead, and only [`Panel::confirm_opt_out`] applies it.
    pub fn apply(&mut self, path: &str, value: toml::Value) -> Result<(), String> {
        if crate::model::needs_opt_out_confirm(self.settings.as_ref(), path, &value) {
            self.drafts.remove(path);
            self.confirm_opt_out = Some(path.to_string());
            return Ok(());
        }
        self.apply_now(path, value)
    }

    /// The user confirmed switching the pending flash limit off.
    pub fn confirm_opt_out(&mut self) {
        if let Some(path) = self.confirm_opt_out.take() {
            let r = self.apply_now(&path, toml::Value::Boolean(false));
            self.simple_error = r.err();
        }
    }

    /// The user cancelled: the limit stays on.
    pub fn cancel_opt_out(&mut self) {
        self.confirm_opt_out = None;
    }

    fn apply_now(&mut self, path: &str, value: toml::Value) -> Result<(), String> {
        let before = self.settings.get(path);
        match self.settings.set(path, value) {
            Ok(()) => {
                self.errors.remove(path);
                if self.settings.get(path) != before {
                    self.changed(&[path]);
                }
                Ok(())
            }
            Err(e) => {
                self.errors.insert(path.to_string(), e.clone());
                Err(e)
            }
        }
    }

    /// Parse editor text for `path` and apply it. The draft is kept on error so the user can fix it.
    pub fn commit_text(&mut self, path: &str, text: &str) {
        let Some(default) = self.settings.default_of(path) else {
            return;
        };
        match crate::model::parse_value(&default, text) {
            Ok(v) => {
                if self.apply(path, v).is_ok() {
                    self.drafts.remove(path);
                } else {
                    self.drafts.insert(path.to_string(), text.to_string());
                }
            }
            Err(e) => {
                self.errors.insert(path.to_string(), e);
                self.drafts.insert(path.to_string(), text.to_string());
            }
        }
    }

    pub fn reset_key(&mut self, path: &str) {
        let was = self.settings.is_overridden(path);
        self.settings.reset(path);
        self.drafts.remove(path);
        self.errors.remove(path);
        if self.settings.is_overridden(path) {
            // The store keeps itself valid: e.g. hop_size can't go back above an overridden fft_size.
            self.errors.insert(
                path.to_string(),
                "can't reset alone: another changed key depends on it".into(),
            );
        } else if was {
            self.changed(&[path]);
        }
    }

    pub fn reset_all(&mut self) {
        let overridden: Vec<String> = self
            .settings
            .schema()
            .iter()
            .filter(|s| self.settings.is_overridden(&s.path))
            .map(|s| s.path.clone())
            .collect();
        self.settings.reset_all();
        self.drafts.clear();
        self.errors.clear();
        let refs: Vec<&str> = overridden.iter().map(String::as_str).collect();
        self.changed(&refs);
    }

    /// Bookkeeping after successful changes: debounce a save, note restart keys.
    pub(crate) fn changed(&mut self, paths: &[&str]) {
        if paths.is_empty() {
            return;
        }
        self.dirty_since = Some(Instant::now());
        for p in paths {
            let restart = self.settings.setting(p).is_some_and(|s| s.restart);
            if restart && !self.restart_keys.iter().any(|k| k == p) {
                self.restart_keys.push((*p).to_string());
            }
        }
    }

    /// Save if the debounce elapsed (or `force`). Returns whether a save happened.
    pub fn flush(&mut self, force: bool) -> bool {
        let Some(t) = self.dirty_since else {
            return false;
        };
        if !force && t.elapsed() < SAVE_DEBOUNCE {
            return false;
        }
        self.dirty_since = None;
        match self.settings.save() {
            Ok(()) => {
                self.save_error = None;
                self.last_saved = Some(Instant::now());
            }
            Err(e) => self.save_error = Some(e),
        }
        true
    }

    /// When the window should next wake up on its own.
    pub fn next_wake(&self) -> Duration {
        match self.dirty_since {
            Some(t) => SAVE_DEBOUNCE.saturating_sub(t.elapsed()).min(IDLE_REPAINT),
            None => IDLE_REPAINT,
        }
    }

    pub(crate) fn host_start(&mut self) {
        self.flush(true);
        self.host.start();
        self.restart_keys.clear();
        self.stage_tier = None;
        self.poll_host();
    }

    pub(crate) fn host_stop(&mut self) {
        self.host.stop();
        self.poll_host();
    }

    pub(crate) fn host_restart(&mut self) {
        self.flush(true);
        self.host.restart();
        self.restart_keys.clear();
        self.stage_tier = None;
        self.poll_host();
    }

    /// Start the Cathedral (the host stops the visualiser).
    pub(crate) fn cathedral_start(&mut self) {
        self.flush(true);
        self.host.start_cathedral();
        self.restart_keys.clear();
        self.poll_host();
    }

    pub(crate) fn cathedral_stop(&mut self) {
        self.host.stop_cathedral();
        self.poll_host();
    }

    pub(crate) fn cathedral_restart(&mut self) {
        self.flush(true);
        self.host.restart_cathedral();
        self.restart_keys.clear();
        self.poll_host();
    }

    fn poll_host(&mut self) {
        self.status = self.host.status();
        self.cathedral_status = self.host.cathedral_status();
    }

    /// The changed keys that need whichever app is running to restart.
    fn pending_restart(&self) -> Vec<&str> {
        let cathedral = self.cathedral_status.running;
        if !cathedral && !self.status.running {
            return Vec::new();
        }
        self.restart_keys
            .iter()
            .map(String::as_str)
            .filter(|k| restarts(k, cathedral))
            .collect()
    }

    pub(crate) fn refresh_devices(&mut self) {
        self.devices = self.host.devices();
        self.serial_ports = self.host.serial_ports();
    }

    /// Remember the stage tier when the status line reports it (it's only the latest log line, so it
    /// scrolls away); forget it when the visualiser stops.
    fn track_stage_tier(&mut self) {
        if !self.status.running {
            self.stage_tier = None;
        } else if let Some(t) = crate::show::reported_tier(&self.status.message) {
            self.stage_tier = Some(t);
        }
    }

    /// Draw one frame into the root ui.
    pub fn ui(&mut self, ui: &mut Ui) {
        self.poll_host();
        self.track_stage_tier();
        self.flush(false);
        let full = ui.max_rect();
        let p = ui.painter().clone();
        theme::face(&p, full);
        // Outer window bevel, title bar, tabs.
        bevel_raised(&p, full);
        let inner = full.shrink(3.0);
        let title = Rect::from_min_size(inner.min, vec2(inner.width(), 20.0));
        let act = title_bar(ui, title, "oscililiser.exe — Control Panel", false);
        self.window.close |= act.close;
        self.window.minimize |= act.minimize;
        self.window.maximize |= act.maximize;
        self.window.drag |= act.drag;

        let status_h = 22.0;
        let status_rect =
            Rect::from_min_max(pos2(inner.left(), inner.bottom() - status_h), inner.max);
        let tabs_rect = Rect::from_min_max(
            pos2(inner.left() + 6.0, title.bottom() + 6.0),
            pos2(inner.right() - 6.0, title.bottom() + 28.0),
        );
        let labels = [
            "Simple",
            "Show",
            "Cathedral",
            "Colours",
            "DMX",
            "Advanced",
            "About",
        ];
        const TABS: [Tab; 7] = [
            Tab::Simple,
            Tab::Show,
            Tab::Cathedral,
            Tab::Colours,
            Tab::Dmx,
            Tab::Advanced,
            Tab::About,
        ];
        let sel = TABS.iter().position(|t| *t == self.tab).unwrap_or(0);
        // Page: a raised panel under the tabs.
        let mut page = Rect::from_min_max(
            pos2(tabs_rect.left(), tabs_rect.bottom()),
            pos2(tabs_rect.right(), status_rect.top() - 4.0),
        );
        let restart_visible = !self.pending_restart().is_empty();
        if restart_visible {
            page.max.y -= 30.0;
        }
        bevel_raised(&p, page);
        if let Some(i) = tab_strip(ui, tabs_rect, &labels, sel) {
            if TABS[i] != Tab::Dmx {
                self.end_light_test();
            }
            self.tab = TABS[i];
        }
        // Fix the selected tab's join with the page (no white line under it).
        let content = page.shrink2(vec2(10.0, 10.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(content.expand(2.0));
        match self.tab {
            Tab::Simple => crate::simple::ui(self, &mut child),
            Tab::Show => crate::show::ui(self, &mut child),
            Tab::Cathedral => crate::cathedral::ui(self, &mut child),
            Tab::Colours => crate::colours::ui(self, &mut child),
            Tab::Dmx => crate::dmx::ui(self, &mut child),
            Tab::Advanced => crate::advanced::ui(self, &mut child),
            Tab::About => crate::about::ui(self, &mut child),
        }
        if restart_visible {
            let bar = Rect::from_min_max(
                pos2(page.left(), page.bottom() + 4.0),
                pos2(page.right(), page.bottom() + 28.0),
            );
            self.restart_bar(ui, bar);
        }
        // The bar follows whichever app is running.
        let status = if self.cathedral_status.running {
            &self.cathedral_status
        } else {
            &self.status
        };
        let running = status.running;
        let run = if running {
            "     Running"
        } else {
            "     Stopped"
        };
        let mode = if status.mode.is_empty() {
            "—".to_string()
        } else {
            status.mode.clone()
        };
        let message = status.message.clone();
        let saved = match (&self.save_error, self.dirty_since, self.last_saved) {
            (Some(e), _, _) => format!("Save failed: {e}"),
            (None, Some(_), _) => "Saving…".into(),
            (None, None, Some(_)) => "Saved".into(),
            _ => "Ready".into(),
        };
        let overrides = self
            .settings
            .schema()
            .iter()
            .filter(|s| self.settings.is_overridden(&s.path))
            .count();
        let limits_off = crate::model::flash_limits_off(self.settings.as_ref());
        let mut panes = vec![
            (run.to_string(), 90.0, None),
            (mode, 110.0, None),
            (message, 0.0, None),
        ];
        if limits_off {
            panes.push((
                crate::model::LIMIT_OFF_WARNING.to_string(),
                250.0,
                Some(WARN_RED),
            ));
        }
        panes.push((format!("{overrides} changed · {saved}"), 150.0, None));
        status_bar(ui, status_rect, &panes);
        let led = pos2(status_rect.left() + 13.0, status_rect.center().y + 0.5);
        let (fill, ring) = if running {
            (GREEN, DIM)
        } else {
            (egui::Color32::from_rgb(0x30, 0x30, 0x30), SHADOW)
        };
        if running {
            p.circle_filled(
                led,
                6.0,
                egui::Color32::from_rgba_unmultiplied(0x33, 0xff, 0x66, 60),
            );
        }
        p.circle(led, 4.0, fill, egui::Stroke::new(1.0, ring));
        if self.confirm_reset {
            self.confirm_dialog(ui.ctx());
        } else if self.confirm_opt_out.is_some() {
            self.opt_out_dialog(ui.ctx());
        }
    }

    fn restart_bar(&mut self, ui: &mut Ui, bar: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(bar, 0.0, INFO_YELLOW);
        bevel_thin(&p, bar);
        // warning sign
        let c = pos2(bar.left() + 14.0, bar.center().y);
        p.add(egui::Shape::convex_polygon(
            vec![c + vec2(0.0, -7.0), c + vec2(8.0, 7.0), c + vec2(-8.0, 7.0)],
            egui::Color32::from_rgb(0xff, 0xd4, 0x00),
            egui::Stroke::new(1.0, egui::Color32::BLACK),
        ));
        p.text(
            c + vec2(0.0, 2.0),
            egui::Align2::CENTER_CENTER,
            "!",
            chrome(11.0),
            egui::Color32::BLACK,
        );
        let keys = self.pending_restart().join(", ");
        let cathedral = self.cathedral_status.running;
        let what = if cathedral { "Cathedral" } else { "visualiser" };
        p.with_clip_rect(bar.shrink(2.0).with_max_x(bar.right() - 140.0))
            .text(
                pos2(bar.left() + 30.0, bar.center().y),
                egui::Align2::LEFT_CENTER,
                format!("Restart {what} to apply: {keys}"),
                chrome(13.0),
                egui::Color32::BLACK,
            );
        let br = Rect::from_min_size(
            pos2(bar.right() - 126.0, bar.top() + 2.0),
            vec2(122.0, bar.height() - 4.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
        if win_button(&mut child, "Restart now", br.size(), true).clicked() {
            if cathedral {
                self.cathedral_restart();
            } else {
                self.host_restart();
            }
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let n = self
            .settings
            .schema()
            .iter()
            .filter(|s| self.settings.is_overridden(&s.path))
            .count();
        let text =
            format!("Are you sure you want to reset all {n} changed\nsettings to their defaults?");
        let spec = Dialog {
            id: "confirm-reset",
            title: "Confirm Reset",
            icon: DialogIcon::Question,
            heading: None,
            text: &text,
            ok: "Yes",
            cancel: "No",
            default_ok: true,
            size: vec2(380.0, 138.0),
        };
        match dialog(ctx, &spec) {
            Some(true) => {
                self.reset_all();
                self.confirm_reset = false;
            }
            Some(false) => self.confirm_reset = false,
            None => {}
        }
    }

    fn opt_out_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = self.confirm_opt_out.clone() else {
            return;
        };
        let spec = Dialog {
            id: "confirm-opt-out",
            title: "Photosensitivity Warning",
            icon: DialogIcon::Warning,
            heading: Some(crate::model::limit_question(&path)),
            text: crate::model::LIMIT_OFF_TEXT,
            ok: "Turn off",
            cancel: "Cancel",
            // The safe choice is the default (Enter / focus frame).
            default_ok: false,
            size: vec2(440.0, 168.0),
        };
        match dialog(ctx, &spec) {
            Some(true) => self.confirm_opt_out(),
            Some(false) => self.cancel_opt_out(),
            None => {}
        }
    }
}

/// Whether changing restart-key `key` needs the Cathedral (`cathedral`) or the visualiser restarted.
/// Audio and analysis keys restart either; the display and render keys are mostly the visualiser's.
fn restarts(key: &str, cathedral: bool) -> bool {
    if !cathedral {
        return !key.starts_with("cathedral.");
    }
    key.starts_with("cathedral.")
        || key.starts_with("audio.")
        || key.starts_with("analysis.")
        || matches!(
            key,
            "display.monitor"
                | "display.present_mode"
                | "display.frame_latency"
                | "display.max_fps"
        )
}

/// Red for warnings on the grey Win98 chrome (readable, unlike the CRT amber).
pub const WARN_RED: egui::Color32 = egui::Color32::from_rgb(0xb0, 0x00, 0x00);

#[derive(Clone, Copy)]
pub(crate) enum DialogIcon {
    Question,
    Warning,
}

pub(crate) struct Dialog<'a> {
    pub id: &'static str,
    pub title: &'a str,
    pub icon: DialogIcon,
    pub heading: Option<&'a str>,
    pub text: &'a str,
    pub ok: &'a str,
    pub cancel: &'a str,
    pub default_ok: bool,
    pub size: egui::Vec2,
}

/// A modal Win98 message box. `Some(true)` = OK, `Some(false)` = cancel / close / Esc, `None` = still open.
pub(crate) fn dialog(ctx: &egui::Context, d: &Dialog) -> Option<bool> {
    let screen = ctx.content_rect();
    // Swallow clicks behind the dialog (it's modal), without dimming — Win98 didn't.
    egui::Area::new(egui::Id::unique(("modal-block", d.id)))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click());
        });
    let size = d.size;
    let rect = Rect::from_center_size(screen.center(), size);
    let mut result = None;
    egui::Area::new(egui::Id::unique(d.id))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let p = ui.painter().clone();
            // drop shadow, frame
            p.rect_filled(
                r.translate(vec2(4.0, 4.0)),
                0.0,
                egui::Color32::from_black_alpha(90),
            );
            theme::face(&p, r);
            bevel_raised(&p, r);
            let tb = Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(r.width() - 6.0, 18.0));
            let act = title_bar(ui, tb, d.title, true);
            if act.close {
                result = Some(false);
            }
            let ic = pos2(r.left() + 34.0, tb.bottom() + 34.0);
            match d.icon {
                DialogIcon::Question => {
                    p.circle(
                        ic,
                        15.0,
                        egui::Color32::from_rgb(0x00, 0x00, 0xc0),
                        egui::Stroke::new(1.0, DARK),
                    );
                    p.text(
                        ic,
                        egui::Align2::CENTER_CENTER,
                        "?",
                        chrome(20.0),
                        egui::Color32::WHITE,
                    );
                }
                DialogIcon::Warning => {
                    p.add(egui::Shape::convex_polygon(
                        vec![
                            ic + vec2(0.0, -15.0),
                            ic + vec2(16.0, 13.0),
                            ic + vec2(-16.0, 13.0),
                        ],
                        egui::Color32::from_rgb(0xff, 0xd4, 0x00),
                        egui::Stroke::new(1.0, egui::Color32::BLACK),
                    ));
                    p.text(
                        ic + vec2(0.0, 3.0),
                        egui::Align2::CENTER_CENTER,
                        "!",
                        chrome(18.0),
                        egui::Color32::BLACK,
                    );
                }
            }
            let tx = r.left() + 64.0;
            let wrap = r.right() - 16.0 - tx;
            let mut y = tb.bottom() + 18.0;
            if let Some(h) = d.heading {
                let g = p.layout(h.to_string(), chrome(14.0), egui::Color32::BLACK, wrap);
                let gh = g.size().y;
                p.galley(pos2(tx, y), g.clone(), egui::Color32::BLACK);
                // Faux bold.
                p.galley(pos2(tx + 0.6, y), g, egui::Color32::BLACK);
                y += gh + 6.0;
            }
            let g = p.layout(d.text.to_string(), chrome(13.0), egui::Color32::BLACK, wrap);
            p.galley(pos2(tx, y), g, egui::Color32::BLACK);
            let bw = vec2(76.0, 23.0);
            let by = r.bottom() - 36.0;
            let ok = Rect::from_min_size(pos2(r.center().x - bw.x - 4.0, by), bw);
            let cancel = Rect::from_min_size(pos2(r.center().x + 4.0, by), bw);
            let mut co = ui.new_child(egui::UiBuilder::new().max_rect(ok));
            if win_button(&mut co, d.ok, bw, true).clicked() {
                result = Some(true);
            }
            let mut cc = ui.new_child(egui::UiBuilder::new().max_rect(cancel));
            if win_button(&mut cc, d.cancel, bw, true).clicked() {
                result = Some(false);
            }
            // Default button: extra black frame.
            let def = if d.default_ok { ok } else { cancel };
            p.rect_stroke(
                def.expand(1.0),
                0.0,
                egui::Stroke::new(1.0, DARK),
                egui::StrokeKind::Inside,
            );
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                result = Some(false);
            }
        });
    result
}
