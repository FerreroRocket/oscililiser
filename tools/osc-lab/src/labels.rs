//! `osc-lab import-labels`: Audacity label export (+ a BPM) → annotation TOML.
//!
//! An Audacity label export is one label per line: `start<TAB>end<TAB>text` (seconds). Spectral
//! selection lines (starting with `\`) are skipped. Point and region labels are both accepted; a label's
//! start is what counts.
//!
//! Each label either starts a section or is kept only as a note. The section kind comes from the
//! label text:
//! - an explicit tag at the start wins: `drop: …`, `[breakdown] …`, `build_up …` (any of `intro`,
//!   `groove`, `breakdown`, `build_up`/`buildup`/`build`, `drop`, `outro`);
//! - otherwise keywords: *drop* → drop, *breakdown/stripped* → breakdown (outro if in the last 10 % of the track),
//!   *build/tension/riser/rising/louder* → build-up, *resumes/comes in/kicks in/main beat* → drop,
//!   *outro/fade out* → outro, *intro* → intro (only before the first other section; a mid-track
//!   "drum intro" is a lead-in and stays a note). Words match whole, and *drop* is checked first;
//! - anything else is a note on the section it falls in.
//!
//! A drop by definition lands after a breakdown or build-up, so a *keyword* drop that follows
//! anything else (typically "main beat comes in" after the intro) becomes a groove; a `drop:` tag is
//! always a drop.
//!
//! Consecutive sections of the same kind merge. The first section starts at 0 (intro unless a label
//! near 0 says otherwise); the last ends at the audio's end. `drops` are the starts of drop sections and
//! `breakdowns` the breakdown spans. Character ratings (jitter/flow/harshness) and `first_downbeat_s`
//! need a human and are left out. The original labels are appended as comments.

use crate::annotation::{Annotation, SectionAnnotation, Span};
use anyhow::{Context, Result, bail};
use osc_core::Section;
use std::fmt::Write as _;
use std::path::Path;

/// One Audacity label.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    /// Seconds.
    pub start: f64,
    /// Seconds (equal to `start` for point labels).
    pub end: f64,
    pub text: String,
}

/// Parse an Audacity label export.
pub fn parse(text: &str) -> Result<Vec<Label>> {
    let mut labels = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('\\') {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let (Some(a), Some(b)) = (parts.next(), parts.next()) else {
            bail!("line {}: expected start<TAB>end<TAB>text", n + 1);
        };
        let start: f64 = a
            .trim()
            .parse()
            .with_context(|| format!("line {}: start", n + 1))?;
        let end: f64 = b
            .trim()
            .parse()
            .with_context(|| format!("line {}: end", n + 1))?;
        labels.push(Label {
            start,
            end: end.max(start),
            text: parts.next().unwrap_or("").trim().to_string(),
        });
    }
    labels.sort_by(|x, y| x.start.total_cmp(&y.start));
    Ok(labels)
}

/// How a label names a section.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Named {
    /// An explicit tag at the start of the label.
    Tag(Section),
    /// A keyword somewhere in the label.
    Keyword(Section),
}

/// The section a label starts, if any (see the module docs).
pub fn kind_of(text: &str, start: f64, duration: f64) -> Option<Named> {
    let lower = text.to_lowercase();
    let first: String = lower
        .trim_start_matches(['[', '(', ' '])
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let tagged = match first.replace('-', "_").as_str() {
        "intro" => Some(Section::Intro),
        "groove" => Some(Section::Groove),
        "breakdown" => Some(Section::Breakdown),
        "build_up" | "buildup" | "build" => Some(Section::BuildUp),
        "drop" => Some(Section::Drop),
        "outro" => Some(Section::Outro),
        _ => None,
    };
    if let Some(k) = tagged {
        return Some(Named::Tag(k));
    }
    keyword_kind(&lower, start, duration).map(Named::Keyword)
}

fn keyword_kind(lower: &str, start: f64, duration: f64) -> Option<Section> {
    // Whole words and phrases only: "fades in" is not a fade-out, "introduced" is not an intro.
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let spaced = format!(" {} ", words.join(" "));
    let has = |keys: &[&str]| keys.iter().any(|k| spaced.contains(&format!(" {k} ")));
    let near_end = start > 0.9 * duration;
    // "bass drop … with all else stripped away" is a drop: check it first.
    if has(&["drop"]) {
        return Some(Section::Drop);
    }
    if has(&["breakdown", "stripped"]) {
        return Some(if near_end {
            Section::Outro
        } else {
            Section::Breakdown
        });
    }
    if has(&[
        "build", "buildup", "building", "tension", "riser", "rising", "louder",
    ]) {
        return Some(Section::BuildUp);
    }
    if has(&["resumes", "comes in", "kicks in", "main beat"]) {
        return Some(Section::Drop);
    }
    if has(&["outro", "fade out", "fades out", "fading out"]) {
        return Some(Section::Outro);
    }
    if has(&["intro"]) {
        return Some(Section::Intro);
    }
    None
}

/// What the caller knows besides the labels.
pub struct Meta<'a> {
    pub file: &'a str,
    pub title: &'a str,
    pub genre: &'a str,
    pub bpm: f32,
    pub half_time: bool,
    /// Length of the audio. Seconds.
    pub duration: f64,
}

/// Build the annotation from labels.
pub fn to_annotation(labels: &[Label], meta: &Meta<'_>) -> Annotation {
    let dur = meta.duration;
    // Section starts: (time, kind, notes).
    let mut sections: Vec<(f64, Section, Vec<String>)> = vec![(0.0, Section::Intro, Vec::new())];
    for l in labels.iter().filter(|l| l.start < dur) {
        let prev = sections.last().unwrap().1;
        let kind = kind_of(&l.text, l.start, dur).and_then(|named| match named {
            Named::Tag(k) => Some(k),
            Named::Keyword(Section::Drop)
                if !matches!(prev, Section::Breakdown | Section::BuildUp) =>
            {
                Some(Section::Groove)
            }
            // "drum intro" mid-track is a lead-in, not a section: keep it as a note.
            Named::Keyword(Section::Intro) if sections.len() > 1 => None,
            Named::Keyword(k) => Some(k),
        });
        match kind {
            // A label within the first second re-labels the opening section.
            Some(k) if l.start < 1.0 => {
                sections[0].1 = k;
                sections[0].2.push(l.text.clone());
            }
            Some(k) if k != sections.last().unwrap().1 => {
                sections.push((l.start, k, vec![l.text.clone()]));
            }
            _ => sections.last_mut().unwrap().2.push(l.text.clone()),
        }
    }
    let mut out = Vec::with_capacity(sections.len());
    for (i, (start, kind, notes)) in sections.iter().enumerate() {
        let end = sections.get(i + 1).map_or(dur, |s| s.0);
        let mut note = notes.join("; ");
        if note.chars().count() > 160 {
            note = note.chars().take(157).collect::<String>() + "…";
        }
        out.push(SectionAnnotation {
            start_s: round2(*start),
            end_s: round2(end),
            kind: *kind,
            jitter: None,
            flow: None,
            harshness: None,
            note,
        });
    }
    Annotation {
        file: meta.file.to_string(),
        title: meta.title.to_string(),
        genre: meta.genre.to_string(),
        bpm: Some(meta.bpm),
        half_time: meta.half_time,
        first_downbeat_s: None,
        drops: out
            .iter()
            .filter(|s| s.kind == Section::Drop)
            .map(|s| s.start_s)
            .collect(),
        breakdowns: out
            .iter()
            .filter(|s| s.kind == Section::Breakdown)
            .map(|s| Span {
                start_s: s.start_s,
                end_s: s.end_s,
            })
            .collect(),
        blinders: Vec::new(),
        sections: out,
        truth: None,
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The full TOML text: header, annotation, original labels as comments.
pub fn render(ann: &Annotation, labels: &[Label], source: &Path) -> Result<String> {
    let mut s = String::new();
    writeln!(
        s,
        "# {}",
        if ann.title.is_empty() {
            &ann.file
        } else {
            &ann.title
        }
    )?;
    writeln!(
        s,
        "# Imported by `osc-lab import-labels` from {}.",
        source
            .file_name()
            .map_or_else(|| "?".into(), |n| n.to_string_lossy())
    )?;
    writeln!(
        s,
        "# Section kinds come from keywords in the labels: check them. Add jitter/flow/harshness ratings\n\
         # and first_downbeat_s by hand (see example.toml).\n"
    )?;
    s.push_str(&toml::to_string(ann)?);
    writeln!(s, "\n# ---- Original labels (time s | note) ----")?;
    for l in labels {
        writeln!(s, "# {:8.2} | {}", l.start, l.text)?;
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPORT: &str = "0.666667\t0.666667\tkicks off with iconic beat\n\
                          15.291667\t15.291667\tmain beat comes in\n\
                          26.2\t26.2\tdistant wail\n\
                          92.865873\t92.865873\tmost of song stripped away, breakdown\n\
                          \\\t200.0\t4000.0\n\
                          100.0\t104.5\tsnare roll building up\n\
                          107.6\t107.6\tdrop: main beat resumes\n\
                          190.0\t190.0\telements stripped away\n";

    fn meta() -> Meta<'static> {
        Meta {
            file: "x.flac",
            title: "X",
            genre: "breakbeat",
            bpm: 130.0,
            half_time: false,
            duration: 200.0,
        }
    }

    #[test]
    fn parses_points_regions_and_skips_spectral_lines() {
        let l = parse(EXPORT).unwrap();
        assert_eq!(l.len(), 7);
        assert_eq!((l[4].start, l[4].end), (100.0, 104.5));
        assert_eq!(l[0].text, "kicks off with iconic beat");
    }

    #[test]
    fn sections_from_keywords_and_tags() {
        let ann = to_annotation(&parse(EXPORT).unwrap(), &meta());
        let kinds: Vec<_> = ann.sections.iter().map(|s| (s.start_s, s.kind)).collect();
        assert_eq!(
            kinds,
            [
                (0.0, Section::Intro),
                (15.29, Section::Groove),
                (92.87, Section::Breakdown),
                (100.0, Section::BuildUp),
                (107.6, Section::Drop),
                (190.0, Section::Outro),
            ]
        );
        assert_eq!(ann.sections.last().unwrap().end_s, 200.0);
        assert_eq!(ann.drops, [107.6]);
        assert_eq!(
            ann.breakdowns,
            [Span {
                start_s: 92.87,
                end_s: 100.0
            }]
        );
        // Unmatched labels become notes of the section they fall in.
        assert!(ann.sections[1].note.contains("distant wail"));
    }

    #[test]
    fn rendered_toml_round_trips() {
        let labels = parse(EXPORT).unwrap();
        let ann = to_annotation(&labels, &meta());
        let text = render(&ann, &labels, Path::new("x.txt")).unwrap();
        let back: Annotation = toml::from_str(&text).unwrap();
        assert_eq!(back, ann);
    }

    #[test]
    fn rejects_malformed_lines() {
        assert!(parse("12.5 no tabs here").is_err());
    }
}
