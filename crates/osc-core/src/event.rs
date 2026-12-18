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
    SubReturn,
    /// Input fell silent (below the silence threshold for `config.audio.silence_hold_s`).
    Silence,
    /// Input resumed after `Silence`.
    Resume,
}

impl EventKind {
    /// Every kind's name, in a stable order (for plot lanes and CSV parsing).
    pub const NAMES: [&'static str; 12] = [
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
            _ => return None,
        })
    }

    /// Extra data for the `detail` column of events.csv: `from->to` for `SectionChange`, else empty.
    pub fn detail(self) -> String {
        match self {
            EventKind::SectionChange { from, to } => format!("{}->{}", from.name(), to.name()),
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
    /// of the musical moment, so it can be a few ms *earlier* than the `MusicState::time` it is reported with.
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
        ];
        for (i, k) in all.into_iter().enumerate() {
            assert_eq!(k.lane(), i);
            assert_eq!(EventKind::parse(k.name(), &k.detail()), Some(k));
        }
        assert_eq!(EventKind::parse("nope", ""), None);
    }
}
