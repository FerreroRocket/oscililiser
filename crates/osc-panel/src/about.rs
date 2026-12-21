//! The About tab: logo, version, hotkeys and where the docs are.

use crate::app::Panel;
use crate::backend::SettingsExt;
use crate::theme::*;
use egui::Ui;

const LOGO: &str = include_str!("../assets/logo.txt");

pub fn ui(panel: &mut Panel, ui: &mut Ui) {
    let h = ui.available_height();
    crt_pane(ui, h, |ui| {
        ui.add_space(6.0);
        for line in LOGO.lines() {
            crt_label_sized(ui, line, GREEN_HOT, 22.0);
        }
        ui.add_space(4.0);
        crt_label(
            ui,
            &format!(
                "  v{}  ::  analog oscilloscope x 90s rave lightshow  ::  (c) the oscililiser authors, GPL-3.0",
                env!("CARGO_PKG_VERSION")
            ),
            GREEN,
        );
        crt_label(ui, &"-".repeat(96), FAINT.gamma_multiply(2.5));
        ui.add_space(2.0);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            crt_label(ui, "[ HOTKEYS ]", GREEN_HOT);
            let keys = [
                ("cycle_mode", "cycle display mode"),
                ("toggle_strobe", "strobe on/off"),
                ("next_palette", "next palette"),
                ("tempo_double", "tempo x2"),
                ("tempo_half", "tempo /2"),
                ("toggle_debug", "debug overlay"),
            ];
            for (k, what) in keys {
                let combo = panel.settings.str_at(&format!("hotkeys.{k}"));
                crt_label(ui, &format!("  {combo:<16} {what}"), GREEN);
            }
            crt_label(ui, "  [ / ]            sync-out delay -/+ 10 ms", GREEN);
            let ui = &mut cols[1];
            crt_label(ui, "[ DOCS ]", GREEN_HOT);
            for (f, what) in [
                ("docs/PLAN.md", "the plan & contracts"),
                ("docs/SYNC_OUT.md", "sync-out + VB-Cable"),
                ("docs/history/PHASE10E.md", "impact flashes"),
                ("docs/history/PHASE10D.md", "effect density gate"),
                ("config/default.toml", "every key, documented"),
            ] {
                crt_label(ui, &format!("  {f:<20} {what}"), GREEN);
            }
            crt_label(ui, "  github.com/FerreroRocket/oscililiser", DIM);
        });
        ui.add_space(8.0);
        crt_label(ui, "[ SAFETY ]", GREEN_HOT);
        crt_wrapped(
            ui,
            "  Every strobe and full-screen flash goes through one flash limiter (max 3/s, large-area luminance cap). \
             Settings can make it safer, never looser. If you are photosensitive, switch strobes off on the Simple tab.",
            AMBER,
            19.0,
        );
        ui.add_space(6.0);
        crt_label(
            ui,
            &format!("  settings file: {}", panel.settings.location()),
            DIM,
        );
        let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
        crt_label(
            ui,
            if blink {
                "C:\\OSCILILISER> █"
            } else {
                "C:\\OSCILILISER> "
            },
            GREEN,
        );
    });
}
