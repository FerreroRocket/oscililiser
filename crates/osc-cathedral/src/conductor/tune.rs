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
/// Speed of the shock front: the far end of the nave must still go on the hit. m/s.
pub const SHOCK_MPS: f32 = 500.0;
/// A drop reported late bursts as if it had started on the hit, up to this long ago. s.
pub const DROP_CATCH_UP_S: f64 = 0.12;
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

// ------------------------------------------------------------------ reactive environments (land.rs)
/// Time the land's show takes to come or go when toggled. s.
pub const LAND_TOGGLE_S: f32 = 1.5;
/// How fast the land follows its sliders. Seconds.
pub const LAND_SHARE_TAU_S: f32 = 0.15;
/// Bars a land shape lasts, in busy and in calm music.
pub const LAND_BARS: (u32, u32) = (8, 16);
/// Cross-fade to the next shape, beats: on a phrase, on a drop, and to hurry a running one out of the way.
pub const LAND_FADE_BEATS: (f64, f64, f64) = (2.0 * BAR, 1.0, 1.0);
/// The land answers a drop this many beats after the church.
pub const LAND_DROP_LAG_BEATS: f64 = 2.0;
/// Extra height slammed on by a drop, and the time it takes to die away. s.
pub const LAND_SLAM: f32 = 0.45;
/// See [`LAND_SLAM`].
pub const LAND_SLAM_TAU_S: f32 = 6.0;
/// Share the height breathes with each kick, and with each beat of loud music without one.
pub const LAND_KICK: f32 = 0.22;
/// See [`LAND_KICK`].
pub const LAND_BEAT: f32 = 0.08;
/// Kick breathing: attack (s) and decay (beats).
pub const LAND_KICK_ATTACK_S: f32 = 0.05;
/// See [`LAND_KICK_ATTACK_S`].
pub const LAND_KICK_TAU_BEATS: f32 = 0.35;
/// Smoothing of the height, and of the bands up and down. s.
pub const LAND_HEIGHT_TAU_S: f32 = 0.3;
/// See [`LAND_HEIGHT_TAU_S`].
pub const LAND_BAND_TAU_S: (f32, f32) = (0.03, 0.35);
/// Bars the colour cycle takes for one turn at a middling energy.
pub const LAND_HUE_BARS: f64 = 32.0;
/// Turns the colour is nudged on by a new shape, and how fast. s.
pub const LAND_HUE_NUDGE: f32 = 0.09;
/// See [`LAND_HUE_NUDGE`].
pub const LAND_HUE_NUDGE_TAU_S: f32 = 0.8;
/// Shocks start at this radius and have faded out at the second. m.
pub const LAND_SHOCK_FROM_M: f32 = 25.0;
/// See [`LAND_SHOCK_FROM_M`].
pub const LAND_SHOCK_END_M: f32 = 680.0;
/// Slowest and fastest shock. m/s.
pub const LAND_SHOCK_MPS: (f32, f32) = (90.0, 160.0);
/// Half width of a shock at its start and end. m.
pub const LAND_SHOCK_WIDTH_M: (f32, f32) = (6.0, 18.0);
/// Time a shock takes to light up. s.
pub const LAND_SHOCK_ATTACK_S: f32 = 0.08;
/// Kicks at least this strong send a shock, at most every so many beats.
pub const LAND_SHOCK_KICK: (f32, f64) = (0.6, 2.0);
/// Downbeats send one from this energy.
pub const LAND_SHOCK_ENERGY: f32 = 0.45;
/// A busy slot is only taken over once its shock is this faint.
pub const LAND_SHOCK_FAINT: f32 = 0.05;
