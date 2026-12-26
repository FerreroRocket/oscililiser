//! Phase 11 live settings: watch the settings file, and split a new config into what the running
//! visualiser applies now and what waits for a restart (`osc_settings::Setting::restart`).

use osc_core::Config;
use osc_settings::Store;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// Command-line overrides of a direct run (`--sync-out`, `--delay`, `--edge`, …). They win over the
/// settings file for this run, also after a live reload.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    pub sync_out: bool,
    pub output: Option<String>,
    pub capture: Option<String>,
    pub delay_ms: Option<f32>,
    pub mode: Option<osc_core::config::DisplayMode>,
}

impl Overrides {
    pub fn apply(&self, mut c: Config) -> Config {
        let so = &mut c.audio.sync_out;
        so.enabled |= self.sync_out;
        if let Some(o) = &self.output {
            so.output_device = o.clone();
        }
        if let Some(x) = &self.capture {
            so.capture_device = x.clone();
        }
        if let Some(d) = self.delay_ms {
            so.delay_ms = d.clamp(20.0, 1000.0);
        }
        if let Some(m) = self.mode {
            c.display.mode = m;
        }
        c
    }
}

/// What the running visualiser can actually use from `new`: `new` with every restart-only key kept at
/// its value in `running`. Must stay in step with `osc_settings::needs_restart` (tested below).
pub fn effective(running: &Config, new: &Config) -> Config {
    let mut e = new.clone();
    let (r, a) = (&running.analysis, &mut e.analysis);
    a.fft_size = r.fft_size;
    a.hop_size = r.hop_size;
    a.bass_fft_size = r.bass_fft_size;
    a.sweeps.bass_fft_size = r.sweeps.bass_fft_size;
    e.audio.device = running.audio.device.clone();
    e.audio.capture_buffer_ms = running.audio.capture_buffer_ms;
    let delay = e.audio.sync_out.delay_ms;
    e.audio.sync_out = running.audio.sync_out.clone();
    e.audio.sync_out.delay_ms = delay;
    let (r, d) = (&running.display, &mut e.display);
    d.mode = r.mode;
    d.monitor = r.monitor;
    d.present_mode = r.present_mode;
    d.frame_latency = r.frame_latency;
    d.max_fps = r.max_fps;
    e.render.bloom_levels = running.render.bloom_levels;
    e.render.hot_reload_shaders = running.render.hot_reload_shaders;
    e.hotkeys = running.hotkeys.clone();
    e.cathedral.fullscreen = running.cathedral.fullscreen;
    e
}

/// Whether a change between two configs needs the Analyzer rebuilt (analysis keys or the silence
/// detector's `audio.silence_*`).
pub fn analysis_changed(changed: &[&osc_settings::Setting]) -> bool {
    changed
        .iter()
        .any(|s| s.path.starts_with("analysis.") || s.path.starts_with("audio.silence_"))
}

/// Watch `store`'s file (its folder, since saves replace the file by rename) and send each new layered
/// config, with `overrides` applied, debounced by 150 ms. A broken file is reported and skipped; the
/// receiver keeps its previous config. Returns `None` (after printing why) if watching isn't possible.
pub fn watch(mut store: Store, overrides: Overrides) -> Option<mpsc::Receiver<Config>> {
    let path = store.path().to_owned();
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_owned();
    let _ = std::fs::create_dir_all(&dir);
    let name = path.file_name()?.to_owned();
    let (fs_tx, fs_rx) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = match notify::recommended_watcher(fs_tx) {
        Ok(w) => w,
        Err(e) => {
            outln!("settings: can't watch for changes ({e}); restart to apply edits");
            return None;
        }
    };
    use notify::Watcher;
    if let Err(e) = watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
        outln!(
            "settings: can't watch {} ({e}); restart to apply edits",
            dir.display()
        );
        return None;
    }
    outln!("settings: {} (changes apply live)", path.display());
    let (tx, rx) = mpsc::channel();
    let ours = move |r: &notify::Result<notify::Event>| {
        r.as_ref().is_ok_and(|e| {
            e.paths
                .iter()
                .any(|p| p.file_name() == Some(name.as_os_str()))
        })
    };
    let spawned = std::thread::Builder::new()
        .name("settings-watch".into())
        .spawn(move || {
            let _watcher = watcher; // keep it alive with the thread
            while let Ok(ev) = fs_rx.recv() {
                if !ours(&ev) {
                    continue;
                }
                // Debounce: wait until 150 ms pass without another event for the file.
                loop {
                    match fs_rx.recv_timeout(Duration::from_millis(150)) {
                        Ok(_) => continue,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                match store.reload() {
                    Ok(true) => {
                        if tx.send(overrides.apply(store.config())).is_err() {
                            return;
                        }
                    }
                    Ok(false) => {}
                    Err(e) => outln!("settings: {e}\nsettings: keeping the previous settings"),
                }
            }
        });
    spawned.ok().map(|_| rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_settings::{Setting, changed, schema};

    fn base() -> Config {
        toml::from_str(osc_core::config::DEFAULT_TOML).unwrap()
    }

    /// A different but valid value of the same type for a setting.
    fn tweak(s: &Setting) -> toml::Value {
        use toml::Value as V;
        match (&s.path[..], &s.default) {
            ("display.mode", _) => V::String("edge".into()),
            ("display.present_mode", _) => V::String("vsync".into()),
            ("analysis.fft_size", _) => V::Integer(4096),
            ("analysis.bass_fft_size", _) | ("analysis.sweeps.bass_fft_size", _) => {
                V::Integer(16384)
            }
            ("analysis.hop_size", _) => V::Integer(512),
            (_, V::String(x)) => V::String(format!("{x}x")),
            (_, V::Integer(i)) => V::Integer(i + 1),
            (_, V::Float(f)) => V::Float(f + 1.0),
            (_, V::Boolean(b)) => V::Boolean(!b),
            (_, d) => d.clone(),
        }
    }

    #[test]
    fn effective_keeps_exactly_the_restart_keys() {
        let running = base();
        let mut store_dir = std::env::temp_dir();
        store_dir.push(format!("osc-app-reload-{}", std::process::id()));
        let mut store = Store::open(&store_dir.join("settings.toml")).unwrap();
        let mut restart_count = 0;
        for s in schema().iter().filter(|s| s.restart) {
            store
                .set(&s.path, tweak(s))
                .unwrap_or_else(|e| panic!("{e}"));
            restart_count += 1;
        }
        let new = store.config();
        assert_eq!(changed(&running, &new).len(), restart_count, "all tweaked");
        assert!(
            changed(&running, &effective(&running, &new)).is_empty(),
            "every restart key is held at its running value: {:?}",
            changed(&running, &effective(&running, &new))
                .iter()
                .map(|s| &s.path)
                .collect::<Vec<_>>()
        );

        // Live keys pass through.
        let mut live = running.clone();
        live.audio.sync_out.delay_ms = 200.0;
        live.audio.latency_offset_ms = 30.0;
        live.analysis.impact.min_contrast_db = 9.0;
        live.director.palette = osc_core::scene::Palette::Amber;
        assert_eq!(effective(&running, &live), live);
        let c = changed(&running, &live);
        assert!(analysis_changed(&c));
        assert!(c.iter().all(|s| !s.restart));
    }

    #[test]
    fn overrides_win() {
        let o = Overrides {
            sync_out: true,
            delay_ms: Some(5000.0),
            mode: Some(osc_core::config::DisplayMode::Edge),
            ..Default::default()
        };
        let c = o.apply(base());
        assert!(c.audio.sync_out.enabled);
        assert_eq!(c.audio.sync_out.delay_ms, 1000.0);
        assert_eq!(c.display.mode, osc_core::config::DisplayMode::Edge);
    }

    #[test]
    fn watcher_sends_new_configs_and_skips_broken_files() {
        let dir = std::env::temp_dir().join(format!("osc-app-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        let mut writer = Store::open(&path).unwrap();
        let overrides = Overrides {
            delay_ms: Some(300.0),
            ..Default::default()
        };
        let rx = watch(Store::open(&path).unwrap(), overrides).expect("watching works here");
        std::thread::sleep(Duration::from_millis(100));
        writer
            .set("analysis.impact.min_contrast_db", toml::Value::Float(9.0))
            .unwrap();
        writer.save().unwrap();
        let c = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a new config");
        assert_eq!(c.analysis.impact.min_contrast_db, 9.0);
        assert_eq!(c.audio.sync_out.delay_ms, 300.0, "overrides still win");
        // Broken: nothing is sent. Then a good file again.
        std::fs::write(&path, "[flash]\nmax_level = 9.0\n").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(600)).is_err());
        writer
            .set("director.palette", toml::Value::String("amber".into()))
            .unwrap();
        writer.save().unwrap();
        let c = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a new config");
        assert_eq!(c.director.palette, osc_core::scene::Palette::Amber);
    }
}
