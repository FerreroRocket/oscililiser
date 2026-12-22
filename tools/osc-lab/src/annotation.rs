//! Hand annotations for reference tracks (`testdata/annotations/<name>.toml`, PLAN §2.5).
//! The format is documented by example in `testdata/annotations/example.toml`.
//! `gen-fixtures` writes the same format for synthetic fixtures (with the optional `[truth]` table filled in).

use anyhow::{Context, Result};
use osc_analysis::fixtures::Fixture;
use osc_core::{EventKind, Section};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One annotated track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    /// Audio file name, relative to `testdata/tracks/` (or to the annotation's own folder for fixtures).
    pub file: String,
    /// Free text: artist – title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// `dnb`, `jungle`, `rave`, `hardcore`, `breakbeat`, `techno`, `other` or `synthetic`.
    pub genre: String,
    /// Tempo of the beat the PLL should lock to. BPM. Omit for beatless material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f32>,
    /// The groove is *felt* at half of `bpm` (jungle/DnB half-time).
    #[serde(default)]
    pub half_time: bool,
    /// Time of one downbeat (beat 1 of a bar). Seconds. With `bpm` this gives the beat grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_downbeat_s: Option<f64>,
    /// When each drop lands. Seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drops: Vec<f64>,
    /// Breakdown time ranges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breakdowns: Vec<Span>,
    /// Sections with subjective character ratings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionAnnotation>,
    /// Phase 15: moments the blinders should play (the user's labels).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blinders: Vec<BlinderAnnotation>,
    /// Exact ground truth (synthetic fixtures; optional and usually absent for real tracks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truth: Option<TruthAnnotation>,
}

/// How the blinders should play at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlinderCueKind {
    /// Every blinder together, once.
    All,
    /// Quick individual flashes in succession, on the beats.
    Run,
    /// Blinders playing along with a bassy beat.
    Beat,
}

/// Phase 15: a moment (or range) where the user wants blinders.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlinderAnnotation {
    /// Start. Seconds.
    pub start_s: f64,
    /// End, for `run` and `beat`. Seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_s: Option<f64>,
    /// What they should do.
    pub kind: BlinderCueKind,
}

/// A time range. Seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    /// Start. Seconds.
    pub start_s: f64,
    /// End. Seconds.
    pub end_s: f64,
}

/// One section with how it *feels*, rated 1 (not at all) to 5 (extremely).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionAnnotation {
    /// Start. Seconds.
    pub start_s: f64,
    /// End. Seconds.
    pub end_s: f64,
    /// `intro`, `groove`, `breakdown`, `build_up`, `drop` or `outro`.
    pub kind: Section,
    /// Jitter 1–5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jitter: Option<u8>,
    /// Flow 1–5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<u8>,
    /// Harshness 1–5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harshness: Option<u8>,
    /// Free-text note.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// Exact expected values (fixtures).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TruthAnnotation {
    /// Kick onset times. Seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kicks: Vec<f64>,
    /// Snare onset times. Seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snares: Vec<f64>,
    /// Hat onset times. Seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hats: Vec<f64>,
    /// Other onset times (clicks, stabs). Seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub onsets: Vec<f64>,
    /// Structural events.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<TruthEventAnnotation>,
    /// Sub fundamental keypoints `[time s, Hz]`, linearly interpolated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub_pitch: Vec<[f64; 2]>,
}

/// A structural event in `[truth]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TruthEventAnnotation {
    /// Seconds.
    pub time_s: f64,
    /// An `EventKind` name: `silence`, `resume`, `drop_start`, `sub_return`, `build_up_start`, ….
    pub kind: String,
}

impl Annotation {
    /// Read and parse an annotation file.
    pub fn load(path: &Path) -> Result<Annotation> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let a: Annotation =
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        if let Some(t) = &a.truth {
            for e in &t.events {
                EventKind::parse(&e.kind, "").with_context(|| {
                    format!("{}: unknown event kind `{}`", path.display(), e.kind)
                })?;
            }
        }
        Ok(a)
    }

    /// Find the annotation for an audio file: `<stem>.toml` beside it, then
    /// `testdata/annotations/<stem>.toml`.
    pub fn find_for(audio: &Path) -> Option<PathBuf> {
        let stem = audio.file_stem()?;
        let beside = audio.with_extension("toml");
        let shared = Path::new("testdata/annotations")
            .join(stem)
            .with_extension("toml");
        [beside, shared].into_iter().find(|p| p.is_file())
    }

    /// Build the annotation for a synthetic fixture.
    pub fn from_fixture(fx: &Fixture) -> Annotation {
        let t = &fx.truth;
        let times = |k| t.onset_times(k);
        Annotation {
            file: format!("{}.wav", fx.name),
            title: fx.description.to_string(),
            genre: "synthetic".into(),
            bpm: t.bpm,
            half_time: false,
            first_downbeat_s: t.first_downbeat,
            drops: t
                .events
                .iter()
                .filter(|e| e.kind == EventKind::DropStart)
                .map(|e| e.time)
                .collect(),
            breakdowns: t
                .sections
                .iter()
                .filter(|s| s.section == Section::Breakdown)
                .map(|s| Span {
                    start_s: s.start,
                    end_s: s.end,
                })
                .collect(),
            blinders: Vec::new(),
            sections: t
                .sections
                .iter()
                .map(|s| SectionAnnotation {
                    start_s: s.start,
                    end_s: s.end,
                    kind: s.section,
                    jitter: None,
                    flow: None,
                    harshness: None,
                    note: String::new(),
                })
                .collect(),
            truth: Some(TruthAnnotation {
                kicks: times(EventKind::Kick),
                snares: times(EventKind::Snare),
                hats: times(EventKind::Hat),
                onsets: times(EventKind::Onset),
                events: t
                    .events
                    .iter()
                    .map(|e| TruthEventAnnotation {
                        time_s: e.time,
                        kind: e.kind.name().to_string(),
                    })
                    .collect(),
                sub_pitch: t
                    .sub_pitch
                    .iter()
                    .map(|&(s, hz)| [s, f64::from(hz)])
                    .collect(),
            }),
        }
    }

    /// Every annotated point event as `(time s, kind)`, for plotting against detected events.
    pub fn point_events(&self) -> Vec<(f64, EventKind)> {
        let mut out: Vec<(f64, EventKind)> = self
            .drops
            .iter()
            .map(|&t| (t, EventKind::DropStart))
            .collect();
        out.extend(
            self.breakdowns
                .iter()
                .map(|b| (b.start_s, EventKind::BreakdownStart)),
        );
        if let Some(t) = &self.truth {
            for (times, kind) in [
                (&t.kicks, EventKind::Kick),
                (&t.snares, EventKind::Snare),
                (&t.hats, EventKind::Hat),
                (&t.onsets, EventKind::Onset),
            ] {
                out.extend(times.iter().map(|&s| (s, kind)));
            }
            for e in &t.events {
                if let Some(k) = EventKind::parse(&e.kind, "") {
                    out.push((e.time_s, k));
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_annotation_parses() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/annotations/example.toml");
        let a = Annotation::load(&path).unwrap();
        assert_eq!(a.bpm, Some(174.0));
        assert!(!a.sections.is_empty());
        assert!(a.sections.iter().all(|s| s.start_s < s.end_s));
    }

    #[test]
    fn fixture_annotations_round_trip() {
        for fx in osc_analysis::fixtures::all(48_000) {
            let a = Annotation::from_fixture(&fx);
            let text = toml::to_string(&a).unwrap();
            let back: Annotation = toml::from_str(&text).unwrap();
            assert_eq!(back, a, "{}", fx.name);
        }
    }
}
