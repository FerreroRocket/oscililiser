//! The show's tunables, in one place. Seconds, beats, bars, metres.

/// Beats in a bar.
pub const BAR: f64 = 4.0;
/// Bars a look lasts inside one section.
pub const PHRASE_BARS: u32 = 8;
/// Tempo confidence below which the beat clock isn't trusted.
pub const MIN_TEMPO_CONF: f32 = 0.4;
/// Hits later than this are dropped. s.
pub const LATE_HIT_S: f64 = 0.3;
/// Structural events (drops, section changes) are still worth acting on this late. s.
pub const LATE_STRUCT_S: f64 = 1.5;
/// Events further ahead than this are nonsense. s.
pub const EARLY_S: f64 = 2.0;
/// Most events waiting for their time.
pub const MAX_PENDING: usize = 256;

/// Alcove and line attack; with strobes off. s.
pub const ATTACK_S: f32 = 0.012;
/// See [`ATTACK_S`].
pub const SOFT_ATTACK_S: f32 = 0.13;
/// Decays as a share of a beat.
pub const KICK_TAU_BEATS: f32 = 0.55;
/// See [`KICK_TAU_BEATS`].
pub const SNARE_TAU_BEATS: f32 = 0.45;
/// See [`KICK_TAU_BEATS`].
pub const HAT_TAU_BEATS: f32 = 0.2;

/// Cross-fade of a key light cut (never below 0.08). s.
pub const KEY_CUT_S: f64 = 0.16;
/// Shortest fade to or from moonlight, seconds.
pub const KEY_MOON_S: f64 = 0.7;
/// Bars between key light cuts when busy, and otherwise.
pub const KEY_BARS_BUSY: u32 = 2;
/// See [`KEY_BARS_BUSY`].
pub const KEY_BARS_CALM: u32 = 4;
/// Bars between two windows for the moonlight of quiet music.
pub const KEY_CALM_BARS: f64 = 8.0;

/// Least time between two kick pulses in the veins. s.
pub const PULSE_GAP_S: f64 = 0.14;
/// Speed of the thin melody pulses. m/s of flow.
pub const MELODY_SPEED: f32 = 55.0;
/// How long a pulse lingers after arriving. s.
pub const PULSE_FADE_S: f32 = 0.22;

/// Bars the building stays open (short, long).
pub const OPEN_BARS: (u32, u32) = (16, 24);
/// Bars without the whole church after which the stones are called home.
pub const HOME_BARS: u32 = 22;
/// Bars between changes of the loose stones' behaviour.
pub const OPEN_STEP_BARS: u32 = 4;
/// Time a new drop can't burst the building again. s.
pub const REBURST_GAP_S: f64 = 4.0;
/// Speed of the shock front. m/s.
pub const SHOCK_MPS: f32 = 75.0;
/// Shock radius that reaches every stone. m.
pub const SHOCK_ALL: f32 = 1000.0;
/// After a church's first burst the bare stone skeleton stands this long. Beats.
pub const BONES_WAIT_BEATS: f32 = 13.0;
/// Bars the meadow takes to come up over the floor, and beats it takes to let go.
pub const SINK_BARS: f64 = 2.0;
/// See [`SINK_BARS`].
pub const LIFT_BEATS: f64 = 3.0;
/// Stones flying home under a user override. s.
pub const OVERRIDE_HOME_S: f64 = 0.9;

/// Drop strobe, sub-return strobe, and the downbeats after a drop.
pub const FLASH_DROP: f32 = 1.0;
/// See [`FLASH_DROP`].
pub const FLASH_IMPACT: f32 = 0.6;
/// See [`FLASH_DROP`].
pub const FLASH_BAR: f32 = 0.45;
/// Decay of a flash. s.
pub const FLASH_DECAY_S: f32 = 0.14;

/// Largest shake: eye offset (m), roll (rad), fov (degrees).
pub const SHAKE_M: f32 = 0.07;
/// See [`SHAKE_M`].
pub const SHAKE_ROLL: f32 = 0.012;
/// See [`SHAKE_M`].
pub const SHAKE_FOV: f32 = 3.0;

/// Bars without a big event before the stone opens gently (least, most).
pub const DRIFT_GAP_BARS: (f32, f32) = (32.0, 48.0);
/// The same without a beat lock. s.
pub const DRIFT_GAP_S: f32 = 60.0;
/// Bars a gentle opening takes to close.
pub const DRIFT_FALL_BARS: u32 = 4;

/// After the start or a `Resume` only a real drop may open the church. s.
pub const WHOLE_AT_FIRST_S: f64 = 45.0;
