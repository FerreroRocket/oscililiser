//! Which graphics the Cathedral starts with, after a graphics driver has crashed under it.
//!
//! A driver that crashes takes the process with it, so nothing can be caught. Instead a file beside the settings
//! (`cathedral.gpu`) says what is being tried until the church has been on screen for a moment. One that is
//! still there at the next start means that way crashed: it is left out from then on, until a new version of
//! the app. The panel starts the Cathedral again by itself after such a crash ([`crashed`]).
//!
//! `WGPU_BACKEND` in the environment overrules all this.

use std::path::{Path, PathBuf};

const FILE: &str = "cathedral.gpu";
/// Frames of the church that count as a good start.
const GOOD_FRAMES: u32 = 120;

/// A way to draw, in the order they are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// Vulkan with NVIDIA DLSS.
    Dlss,
    /// What wgpu picks: Vulkan where there is any.
    Usual,
    /// Windows' own.
    Dx12,
}

impl Way {
    const ALL: [Way; 3] = [Way::Dlss, Way::Usual, Way::Dx12];

    fn word(self) -> &'static str {
        match self {
            Way::Dlss => "dlss",
            Way::Usual => "usual",
            Way::Dx12 => "dx12",
        }
    }
}

/// What the file says.
#[derive(Debug, Clone, PartialEq, Default)]
struct Record {
    crashed: Vec<Way>,
    trying: Option<Way>,
}

impl Record {
    fn parse(text: &str, version: &str) -> Record {
        let mut r = Record::default();
        let mut lines = text.lines();
        if lines.next() != Some(version) {
            return r;
        }
        for line in lines {
            let Some((what, word)) = line.split_once(' ') else {
                continue;
            };
            let Some(way) = Way::ALL.into_iter().find(|w| w.word() == word) else {
                continue;
            };
            match what {
                "crashed" => r.crashed.push(way),
                "trying" => r.trying = Some(way),
                _ => {}
            }
        }
        r
    }

    fn text(&self, version: &str) -> String {
        let mut s = format!("{version}\n");
        for w in &self.crashed {
            s += &format!("crashed {}\n", w.word());
        }
        if let Some(w) = self.trying {
            s += &format!("trying {}\n", w.word());
        }
        s
    }

    /// What was being tried when the app went away crashed. `true` if there is nothing left to try: then all of
    /// it gets another chance.
    fn settle(&mut self) -> bool {
        if let Some(w) = self.trying.take()
            && !self.crashed.contains(&w)
        {
            self.crashed.push(w);
        }
        let hopeless = [Way::Usual, Way::Dx12]
            .iter()
            .all(|w| self.crashed.contains(w));
        if hopeless {
            self.crashed.clear();
        }
        hopeless
    }
}

/// The file, and how far this start has come.
pub(crate) struct Starts {
    path: PathBuf,
    record: Record,
    frames: u32,
    /// Off where there is no other way to draw, or the user chose one.
    on: bool,
}

impl Starts {
    pub fn open(settings: &Path) -> Starts {
        let on = cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none();
        Starts::read(crate::host::beside(settings, FILE), on)
    }

    fn read(path: PathBuf, on: bool) -> Starts {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut record = Record::parse(&text, osc_core::VERSION);
        if on && record.settle() {
            outln!(
                "the graphics driver crashed with Vulkan and with DirectX 12: please update it. Trying again"
            );
        }
        Starts {
            path,
            record,
            frames: 0,
            on,
        }
    }

    /// Did the driver crash with this before?
    pub fn crashed(&self, way: Way) -> bool {
        self.on && self.record.crashed.contains(&way)
    }

    /// The way without DLSS.
    pub fn plain(&self) -> Way {
        if self.crashed(Way::Usual) {
            Way::Dx12
        } else {
            Way::Usual
        }
    }

    /// About to touch the driver.
    pub fn trying(&mut self, way: Way) {
        self.record.trying = Some(way);
        self.frames = 0;
        self.save();
    }

    /// The church was drawn.
    pub fn frame(&mut self) {
        if self.record.trying.is_some() {
            self.frames += 1;
            if self.frames >= GOOD_FRAMES {
                self.ended();
            }
        }
    }

    /// The app works, or ends in order: no crash.
    pub fn ended(&mut self) {
        if self.record.trying.take().is_some() {
            self.save();
        }
    }

    fn save(&self) {
        if !self.on {
            return;
        }
        let r = if self.record == Record::default() {
            match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            std::fs::write(&self.path, self.record.text(osc_core::VERSION))
        };
        if let Err(e) = r {
            errln!("{}: {e}", self.path.display());
        }
    }
}

/// For the panel, once the Cathedral has ended with an error: did it crash while it started?
pub(crate) fn crashed(settings: &Path) -> bool {
    let text = std::fs::read_to_string(crate::host::beside(settings, FILE)).unwrap_or_default();
    Record::parse(&text, osc_core::VERSION).trying.is_some()
}

/// For the panel, which stops the Cathedral by killing it: that was no crash.
pub(crate) fn stopped(settings: &Path) {
    let path = crate::host::beside(settings, FILE);
    if path.exists() {
        Starts {
            record: Record::parse(
                &std::fs::read_to_string(&path).unwrap_or_default(),
                osc_core::VERSION,
            ),
            path,
            frames: 0,
            on: true,
        }
        .ended();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("osc-app-start-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("settings.toml")
    }

    fn open(settings: &Path) -> Starts {
        Starts::read(crate::host::beside(settings, FILE), true)
    }

    #[test]
    fn a_crash_moves_on_to_directx() {
        let s = settings("crash");
        let mut a = open(&s);
        assert_eq!(a.plain(), Way::Usual);
        a.trying(Way::Usual);
        assert!(crashed(&s));
        // It never got to the end.
        let mut b = open(&s);
        assert_eq!(b.plain(), Way::Dx12);
        b.trying(Way::Dx12);
        for _ in 0..GOOD_FRAMES {
            b.frame();
        }
        assert!(!crashed(&s));
        // And it stays that way.
        assert_eq!(open(&s).plain(), Way::Dx12);
    }

    #[test]
    fn dlss_crashing_says_nothing_about_the_rest() {
        let s = settings("dlss");
        open(&s).trying(Way::Dlss);
        let a = open(&s);
        assert!(a.crashed(Way::Dlss));
        assert_eq!(a.plain(), Way::Usual);
    }

    #[test]
    fn when_everything_crashed_all_get_another_chance() {
        let s = settings("all");
        open(&s).trying(Way::Usual);
        open(&s).trying(Way::Dx12);
        assert_eq!(open(&s).plain(), Way::Usual);
    }

    #[test]
    fn a_good_start_or_a_stop_leaves_nothing_behind() {
        let s = settings("good");
        let file = crate::host::beside(&s, FILE);
        let mut a = open(&s);
        a.trying(Way::Usual);
        a.ended();
        assert!(!file.exists());
        open(&s).trying(Way::Usual);
        stopped(&s);
        assert!(!file.exists());
        assert_eq!(open(&s).plain(), Way::Usual);
    }

    #[test]
    fn another_version_starts_afresh() {
        let r = Record {
            crashed: vec![Way::Usual],
            trying: Some(Way::Dx12),
        };
        assert_eq!(Record::parse(&r.text("1"), "1"), r);
        assert_eq!(Record::parse(&r.text("1"), "2"), Record::default());
    }
}
