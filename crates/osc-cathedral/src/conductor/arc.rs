//! The shape of a drop: a fixed score of big moments, in bars from the downbeat it lands on.
//! It repeats every [`CYCLE`] bars for as long as the drop lasts, so no drop fades out early.

/// Length of the score. Bars.
pub const CYCLE: u32 = 32;

/// What happens on a downbeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// The loose stones form a shape.
    Gather,
    /// Stones fly home as neon lines, landing two bars on.
    Tron,
    /// The stone flows back in, onto the next world.
    Stone,
    /// Burst again.
    Burst,
    /// Slam shut, landing on the next downbeat.
    Slam,
    /// Burst again onto the next world, everything from a point: the peak.
    Peak,
    /// A second shock through what is already open.
    Surge,
}

/// The cue for bar `k` of a drop (bar 0 is the drop itself and has none).
pub fn cue(k: u32) -> Option<Cue> {
    if k == 0 {
        return None;
    }
    match k % CYCLE {
        4 | 25 => Some(Cue::Gather),
        8 => Some(Cue::Tron),
        14 => Some(Cue::Stone),
        15 => Some(Cue::Burst),
        19 => Some(Cue::Slam),
        21 => Some(Cue::Peak),
        28 => Some(Cue::Surge),
        _ => None,
    }
}
