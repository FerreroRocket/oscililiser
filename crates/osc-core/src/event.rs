//! Discrete, timestamped musical events (PLAN §2.3 Events). FROZEN, see the crate docs.

use crate::music::Section;
use serde::{Deserialize, Serialize};

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Kick onset (sub + bass flux, sharp attack).
    Kick,
    /// Snare onset (low-mid body + high-mid noise).
    Snare,
    /// Hi-hat / shaker onset (presence + air).
    Hat,
    /// Broadband onset that is none of the above (stabs, chops, clicks).
    Onset,
    /// Crash / big broadband cymbal hit with a long tail.
    Crash,
    /// The drop lands. Usually coincides with `SubReturn` and a downbeat.
    DropStart,
    /// A breakdown begins (drums and/or sub stripped back).
    BreakdownStart,
    /// A build-up begins (tension starts rising).
    BuildUpStart,
    /// The section state machine changed state.
    SectionChange {
        /// Previous section.
        from: Section,
        /// New section.
        to: Section,
    },
    /// The sub comes back after being absent for at least 2 bars. Usually *the* moment.
    /// Phase 10E: also an *impact*: the low end jumps well above the recent bars after a short gap or stop
    /// (a bass drop after a stop, the beat resuming after a break). `strength` 0.5..1 from the contrast.
    SubReturn,
    /// Input fell silent (below the silence threshold for `config.audio.silence_hold_s`).
    Silence,
    /// Input resumed after `Silence`.
    Resume,
    /// Phase 8: a hit the beat-grid pattern memory expects here, because this 16th-note slot of the bar
    /// has carried a hit in this stream for several bars. Fires on the slot time even when this bar's
    /// hit is too quiet to be detected as an onset (never within ±40 ms of a detected onset of any stream).
    /// Reported ~35 ms after its `time` (= the slot time on the beat clock). `strength` = pattern
    /// confidence × learned slot energy, 0..1 (typically 0.2..0.6).
    /// Phase 10D: in a very regular groove (`analysis.patterns.lead_*`) a slot is instead *predicted*:
    /// reported `lead_ms` (≈30 ms) *before* its `time`, whether or not the real hit then comes, so it may
    /// lie next to a detected onset of the same stream. The Director holds it until `time` and merges a
    /// real onset of the same stream within `director.accents.merge_ms` into it (one visual).
    PatternHit {
        /// 0 kick, 1 snare, 2 hat, 3 other (same order as `OnsetStrengths`).
        stream: u8,
    },
    /// Phase 8: a recognised recurring sound (a cluster of similar spectral fingerprints that has come back
    /// at least three times; drum-loop sounds are excluded). The same sound keeps its `id`, so it can keep
    /// its own effect. Reported ~0.1–0.15 s after the hit, with `time` = the hit. `strength` 0.5..1.
    Motif {
        /// Stable id for this sound within the track, 0..16.
        id: u8,
    },
    /// Phase 9: a sweeping sound starts: a pitch glide or filter sweep (riser, dive, whip, scratch, "peow").
    /// `strength` = how clear and fast the sweep is. Reported up to ~0.1 s after it starts (time = start).
    SweepStart {
        /// The pitch / brightness is rising (false = falling).
        rising: bool,
    },
    /// Phase 9: the sweeping sound that the last `SweepStart` announced has ended.
    SweepEnd,
    /// Phase 10: a sound recognised by the *shape* of its spectrogram (its pitch/brightness contour and
    /// envelope), independent of its absolute pitch and of its speed: the same sound played higher, lower,
    /// faster or slower gets the same `id`. `time` = the sound's start; `strength` 0..1 = match confidence
    /// × loudness. Reported once enough of the sound has been heard to recognise it (a known shape: from
    /// its first ~60–100 ms; a new one: after it ends). With audio lookahead (sync-out mode) the director
    /// schedules it at `time`, so a late report still lands on time.
    Shape {
        /// Stable id of this shape within the track, 0..32 (a cluster of similar-looking sounds).
        id: u8,
        /// The broad contour, for choosing a fitting effect.
        contour: Contour,
    },
}

/// The broad pitch/brightness contour of a recognised sound (Phase 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Contour {
    /// Roughly level (a stab, a chord hit, a tone).
    Flat,
    /// Goes up (riser, "boing", upward scratch).
    Rising,
    /// Goes down (zap, "peow", dive, power-down).
    Falling,
    /// Up then down.
    Arch,
    /// Down then up ("wop", wah).
    Dip,
    /// Alternates up and down several times (scratch, wobble, zigzag tone).
    Zigzag,
}

impl Contour {
    /// Every contour's name, in a stable order.
    pub const NAMES: [&'static str; 6] = ["flat", "rising", "falling", "arch", "dip", "zigzag"];

    /// Stable snake_case name.
    pub fn name(self) -> &'static str {
        Contour::NAMES[self as usize]
    }

    /// Parse a name from [`Contour::NAMES`].
    pub fn from_name(s: &str) -> Option<Contour> {
        Some(match s {
            "flat" => Contour::Flat,
            "rising" => Contour::Rising,
            "falling" => Contour::Falling,
            "arch" => Contour::Arch,
            "dip" => Contour::Dip,
            "zigzag" => Contour::Zigzag,
            _ => return None,
        })
    }
}

impl EventKind {
    /// Every kind's name, in a stable order (for plot lanes and CSV parsing).
    pub const NAMES: [&'static str; 17] = [
        "kick",
        "snare",
        "hat",
        "onset",
        "crash",
        "drop_start",
        "breakdown_start",
        "build_up_start",
        "section_change",
        "sub_return",
        "silence",
        "resume",
        "pattern_hit",
        "motif",
        "sweep_start",
        "sweep_end",
        "shape",
    ];

    /// Stable snake_case name (the `kind` column of events.csv). Index into [`EventKind::NAMES`] via
    /// [`EventKind::lane`].
    pub fn name(self) -> &'static str {
        EventKind::NAMES[self.lane()]
    }

    /// Stable index of this kind in [`EventKind::NAMES`].
    pub const fn lane(self) -> usize {
        match self {
            EventKind::Kick => 0,
            EventKind::Snare => 1,
            EventKind::Hat => 2,
            EventKind::Onset => 3,
            EventKind::Crash => 4,
            EventKind::DropStart => 5,
            EventKind::BreakdownStart => 6,
            EventKind::BuildUpStart => 7,
            EventKind::SectionChange { .. } => 8,
            EventKind::SubReturn => 9,
            EventKind::Silence => 10,
            EventKind::Resume => 11,
            EventKind::PatternHit { .. } => 12,
            EventKind::Motif { .. } => 13,
            EventKind::SweepStart { .. } => 14,
            EventKind::SweepEnd => 15,
            EventKind::Shape { .. } => 16,
        }
    }

    /// True for the per-hit percussive kinds (`Kick`, `Snare`, `Hat`, `Onset`, `Crash`);
    /// false for structural events.
    pub const fn is_percussive(self) -> bool {
        self.lane() <= 4
    }

    /// Parse a name from [`EventKind::NAMES`]. `section_change` needs its sections, so pass them
    /// as `detail` in the `from->to` form written by [`EventKind::detail`].
    pub fn parse(name: &str, detail: &str) -> Option<EventKind> {
        Some(match name {
            "kick" => EventKind::Kick,
            "snare" => EventKind::Snare,
            "hat" => EventKind::Hat,
            "onset" => EventKind::Onset,
            "crash" => EventKind::Crash,
            "drop_start" => EventKind::DropStart,
            "breakdown_start" => EventKind::BreakdownStart,
            "build_up_start" => EventKind::BuildUpStart,
            "section_change" => {
                let (from, to) = detail.split_once("->")?;
                EventKind::SectionChange {
                    from: Section::from_name(from)?,
                    to: Section::from_name(to)?,
                }
            }
            "sub_return" => EventKind::SubReturn,
            "silence" => EventKind::Silence,
            "resume" => EventKind::Resume,
            "pattern_hit" => EventKind::PatternHit {
                stream: detail.strip_prefix("stream=")?.parse().ok()?,
            },
            "sweep_start" => EventKind::SweepStart {
                rising: match detail {
                    "up" => true,
                    "down" => false,
                    _ => return None,
                },
            },
            "sweep_end" => EventKind::SweepEnd,
            "shape" => {
                let (id, contour) = detail.split_once(' ')?;
                EventKind::Shape {
                    id: id.strip_prefix("id=")?.parse().ok()?,
                    contour: Contour::from_name(contour)?,
                }
            }
            "motif" => EventKind::Motif {
                id: detail.strip_prefix("id=")?.parse().ok()?,
            },
            _ => return None,
        })
    }

    /// Extra data for the `detail` column of events.csv: `from->to` for `SectionChange`, else empty.
    pub fn detail(self) -> String {
        match self {
            EventKind::SectionChange { from, to } => format!("{}->{}", from.name(), to.name()),
            EventKind::PatternHit { stream } => format!("stream={stream}"),
            EventKind::Motif { id } => format!("id={id}"),
            EventKind::SweepStart { rising } => (if rising { "up" } else { "down" }).to_string(),
            EventKind::Shape { id, contour } => format!("id={id} {}", contour.name()),
            _ => String::new(),
        }
    }
}

/// One discrete event.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// What happened.
    pub kind: EventKind,
    /// How strongly. Unitless, 0..1 (normalised onset strength or detector confidence).
    pub strength: f32,
    /// When it happened, in stream time (seconds; see `music` module docs). This is the best estimate
    /// of the musical moment, so it can be *earlier* than the `MusicState::time` it is reported with
    /// (detection lag), and, for predicted events (pattern / beat-grid predictions, Phase 10), *later*.
    /// Phase 10: the Director acts on an event at its `time` on the frame clock, never earlier: events
    /// reported ahead of the frame (audio lookahead, predictions) wait until the frame reaches them; late
    /// ones act at once, with their attack intact rather than skipped.
    pub time: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        let all = [
            EventKind::Kick,
            EventKind::Snare,
            EventKind::Hat,
            EventKind::Onset,
            EventKind::Crash,
            EventKind::DropStart,
            EventKind::BreakdownStart,
            EventKind::BuildUpStart,
            EventKind::SectionChange {
                from: Section::BuildUp,
                to: Section::Drop,
            },
            EventKind::SubReturn,
            EventKind::Silence,
            EventKind::Resume,
            EventKind::PatternHit { stream: 2 },
            EventKind::Motif { id: 11 },
            EventKind::SweepStart { rising: true },
            EventKind::SweepEnd,
            EventKind::Shape {
                id: 7,
                contour: Contour::Zigzag,
            },
        ];
        for (i, k) in all.into_iter().enumerate() {
            assert_eq!(k.lane(), i);
            assert_eq!(EventKind::parse(k.name(), &k.detail()), Some(k));
        }
        assert_eq!(
            EventKind::parse("sweep_start", "down"),
            Some(EventKind::SweepStart { rising: false })
        );
        assert_eq!(EventKind::parse("nope", ""), None);
    }
}
