//! Panel state and the top-level frame: title bar, tabs, the restart bar, the status bar and the
//! reset-confirm dialog. The tab pages live in `simple.rs`, `advanced.rs` and `about.rs`.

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
    pub(crate) devices: (Vec<String>, Vec<String>),
    pub(crate) status: HostStatus,
    pub window: WindowRequests,
}

impl Panel {
    pub fn new(settings: Box<dyn Settings>, mut host: Box<dyn Host>) -> Panel {
        let devices = host.devices();
        let status = host.status();
        Panel {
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
            devices,
            status,
            window: WindowRequests::default(),
        }
    }

    pub fn settings(&self) -> &dyn Settings {
        self.settings.as_ref()
    }

    /// Set one key from any editor. Records the error inline on failure; schedules a save on success.
    pub fn apply(&mut self, path: &str, value: toml::Value) -> Result<(), String> {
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
        self.status = self.host.status();
    }

    pub(crate) fn host_stop(&mut self) {
        self.host.stop();
        self.status = self.host.status();
    }

    pub(crate) fn host_restart(&mut self) {
        self.flush(true);
        self.host.restart();
        self.restart_keys.clear();
        self.status = self.host.status();
    }

    pub(crate) fn refresh_devices(&mut self) {
        self.devices = self.host.devices();
    }

    /// Draw one frame into the root ui.
    pub fn ui(&mut self, ui: &mut Ui) {
        self.status = self.host.status();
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
        let labels = ["Simple", "Advanced", "About"];
        let sel = match self.tab {
            Tab::Simple => 0,
            Tab::Advanced => 1,
            Tab::About => 2,
        };
        // Page: a raised panel under the tabs.
        let mut page = Rect::from_min_max(
            pos2(tabs_rect.left(), tabs_rect.bottom()),
            pos2(tabs_rect.right(), status_rect.top() - 4.0),
        );
        let restart_visible = !self.restart_keys.is_empty() && self.status.running;
        if restart_visible {
            page.max.y -= 30.0;
        }
        bevel_raised(&p, page);
        if let Some(i) = tab_strip(ui, tabs_rect, &labels, sel) {
            self.tab = [Tab::Simple, Tab::Advanced, Tab::About][i];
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
        let run = if self.status.running {
            "     Running"
        } else {
            "     Stopped"
        };
        let mode = if self.status.mode.is_empty() {
            "—".to_string()
        } else {
            self.status.mode.clone()
        };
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
        status_bar(
            ui,
            status_rect,
            &[
                (run.into(), 90.0),
                (mode, 110.0),
                (self.status.message.clone(), 0.0),
                (format!("{overrides} changed · {saved}"), 150.0),
            ],
        );
        let led = pos2(status_rect.left() + 13.0, status_rect.center().y + 0.5);
        let (fill, ring) = if self.status.running {
            (GREEN, DIM)
        } else {
            (egui::Color32::from_rgb(0x30, 0x30, 0x30), SHADOW)
        };
        if self.status.running {
            p.circle_filled(
                led,
                6.0,
                egui::Color32::from_rgba_unmultiplied(0x33, 0xff, 0x66, 60),
            );
        }
        p.circle(led, 4.0, fill, egui::Stroke::new(1.0, ring));
        if self.confirm_reset {
            self.confirm_dialog(ui.ctx());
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
        let keys = self.restart_keys.join(", ");
        p.with_clip_rect(bar.shrink(2.0).with_max_x(bar.right() - 140.0))
            .text(
                pos2(bar.left() + 30.0, bar.center().y),
                egui::Align2::LEFT_CENTER,
                format!("Restart visualiser to apply: {keys}"),
                chrome(13.0),
                egui::Color32::BLACK,
            );
        let br = Rect::from_min_size(
            pos2(bar.right() - 126.0, bar.top() + 2.0),
            vec2(122.0, bar.height() - 4.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
        if win_button(&mut child, "Restart now", br.size(), true).clicked() {
            self.host_restart();
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let screen = ctx.content_rect();
        // Swallow clicks behind the dialog (it's modal), without dimming — Win98 didn't.
        egui::Area::new(egui::Id::unique("modal-block"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_rect(screen, egui::Sense::click());
            });
        let size = vec2(380.0, 138.0);
        let rect = Rect::from_center_size(screen.center(), size);
        egui::Area::new(egui::Id::unique("confirm-reset"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let p = ui.painter().clone();
                // drop shadow, frame
                p.rect_filled(r.translate(vec2(4.0, 4.0)), 0.0, egui::Color32::from_black_alpha(90));
                theme::face(&p, r);
                bevel_raised(&p, r);
                let tb = Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(r.width() - 6.0, 18.0));
                let act = title_bar(ui, tb, "Confirm Reset", true);
                if act.close {
                    self.confirm_reset = false;
                }
                // Question icon.
                let ic = pos2(r.left() + 34.0, tb.bottom() + 34.0);
                p.circle(ic, 15.0, egui::Color32::from_rgb(0x00, 0x00, 0xc0), egui::Stroke::new(1.0, DARK));
                p.text(ic, egui::Align2::CENTER_CENTER, "?", chrome(20.0), egui::Color32::WHITE);
                let n = self.settings.schema().iter().filter(|s| self.settings.is_overridden(&s.path)).count();
                p.text(
                    pos2(r.left() + 64.0, tb.bottom() + 22.0),
                    egui::Align2::LEFT_TOP,
                    format!("Are you sure you want to reset all {n} changed\nsettings to their defaults?"),
                    chrome(13.0),
                    egui::Color32::BLACK,
                );
                let bw = vec2(76.0, 23.0);
                let y = r.bottom() - 36.0;
                let yes = Rect::from_min_size(pos2(r.center().x - bw.x - 4.0, y), bw);
                let no = Rect::from_min_size(pos2(r.center().x + 4.0, y), bw);
                let mut cy = ui.new_child(egui::UiBuilder::new().max_rect(yes));
                if win_button(&mut cy, "Yes", bw, true).clicked() {
                    self.reset_all();
                    self.confirm_reset = false;
                }
                // Default button: extra black frame + focus dots.
                p.rect_stroke(yes.expand(1.0), 0.0, egui::Stroke::new(1.0, DARK), egui::StrokeKind::Inside);
                let mut cn = ui.new_child(egui::UiBuilder::new().max_rect(no));
                if win_button(&mut cn, "No", bw, true).clicked() {
                    self.confirm_reset = false;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.confirm_reset = false;
                }
            });
    }
}
