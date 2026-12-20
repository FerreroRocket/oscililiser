//! WGSL sources. Release builds embed them; debug builds with `render.hot_reload_shaders = true`
//! read them from `crates/osc-render/shaders/` and notice when they change on disk (CLAUDE.md rule 5).
//!
//! `common.wgsl` (frame uniform + fullscreen vertex shader) is prepended to every other file.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

/// The shader files, by name.
pub const FILES: [&str; 5] = [
    "beam.wgsl",
    "phosphor.wgsl",
    "bloom.wgsl",
    "crt.wgsl",
    "stage.wgsl",
];
const COMMON: &str = "common.wgsl";

fn embedded(name: &str) -> &'static str {
    match name {
        "common.wgsl" => include_str!("../shaders/common.wgsl"),
        "beam.wgsl" => include_str!("../shaders/beam.wgsl"),
        "phosphor.wgsl" => include_str!("../shaders/phosphor.wgsl"),
        "bloom.wgsl" => include_str!("../shaders/bloom.wgsl"),
        "crt.wgsl" => include_str!("../shaders/crt.wgsl"),
        "stage.wgsl" => include_str!("../shaders/stage.wgsl"),
        _ => panic!("unknown shader {name}"),
    }
}

/// Where shader sources come from.
pub struct ShaderSource {
    dir: Option<PathBuf>,
    stamps: Vec<Option<SystemTime>>,
    last_check: Option<Instant>,
}

/// How often the files are checked for changes.
const CHECK_EVERY: Duration = Duration::from_millis(250);

impl ShaderSource {
    /// Hot reload only in debug builds, and only if asked for.
    pub fn new(hot_reload: bool) -> ShaderSource {
        let dir = (cfg!(debug_assertions) && hot_reload)
            .then(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders")))
            .filter(|d| d.is_dir());
        let mut s = ShaderSource {
            dir,
            stamps: Vec::new(),
            last_check: None,
        };
        s.stamps = s.read_stamps();
        s
    }

    /// True if sources are read from disk.
    pub fn is_hot(&self) -> bool {
        self.dir.is_some()
    }

    fn read_stamps(&self) -> Vec<Option<SystemTime>> {
        let Some(dir) = &self.dir else {
            return Vec::new();
        };
        std::iter::once(COMMON)
            .chain(FILES)
            .map(|f| {
                std::fs::metadata(dir.join(f))
                    .and_then(|m| m.modified())
                    .ok()
            })
            .collect()
    }

    /// Full source of `name` (with common.wgsl prepended).
    pub fn load(&self, name: &str) -> String {
        let read = |f: &str| match &self.dir {
            Some(dir) => std::fs::read_to_string(dir.join(f)).unwrap_or_else(|e| {
                eprintln!("osc-render: can't read {f} ({e}); using the embedded copy");
                embedded(f).to_string()
            }),
            None => embedded(f).to_string(),
        };
        format!("{}\n{}", read(COMMON), read(name))
    }

    /// True (at most every 250 ms) when any file changed on disk since the last call that returned true.
    pub fn changed(&mut self) -> bool {
        if self.dir.is_none() {
            return false;
        }
        let now = Instant::now();
        if self.last_check.is_some_and(|t| now - t < CHECK_EVERY) {
            return false;
        }
        self.last_check = Some(now);
        let stamps = self.read_stamps();
        if stamps != self.stamps {
            self.stamps = stamps;
            true
        } else {
            false
        }
    }
}
