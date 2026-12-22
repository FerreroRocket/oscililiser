//! The one `FlashLimiter` (CLAUDE.md rule 6): every strobe and full-screen flash passes through here.
//!
//! Guarantees, for any sequence of requests, frame times and frame rates:
//! 1. **Off means off.** With strobes disabled (config or runtime toggle) the output is exactly 0.
//! 2. **Rate.** In any rolling 1 s window (of real frame time, so seeking or a clock stepping backwards
//!    can't reopen it) at most `floor(max_per_second)` flashes start. A flash "starts" whenever its
//!    *luminance contribution* `level × area × luma` starts rising, so retriggering a decaying flash, or
//!    a change of area or colour, counts too.
//! 3. **Level.** The output never exceeds `max_level`.
//! 4. **Large-area luminance.** When the flash covers more than `large_area_fraction` of the screen, the
//!    mean-luminance contribution `level × area × luma(colour)` never exceeds `max_luminance_change`.
//! 5. **Frame-to-frame change.** The mean-luminance contribution changes by at most
//!    `max_luminance_change` between consecutive frames, in either direction (except an immediate 0
//!    when strobes are switched off).
//!
//! **Opt-outs** (`[flash] limit_brightness` / `limit_rate`, both on by default, off is not recommended):
//! the user may switch off guarantees 3–5 (`limit_brightness = false`: the ceiling becomes 1.0) or
//! guarantee 2 (`limit_rate = false`). Requests still go through here either way, guarantee 1 always
//! holds, and a hard technical ceiling stays: at most one flash onset per rendered frame and at most
//! [`MAX_TRACKED`] onsets in any rolling second.
//!
//! Config values are sanitised on the way in (NaN counts as the strictest setting), so a broken
//! hot-reloaded file can't panic the limiter or switch a limit off.
//!
//! **Blinders** (Phase 14G, 15B) are flash lamps, so their light passes through here too, every frame
//! ([`FlashLimiter::limit_lamps`] is the last word on it). For any proposed lamp levels:
//! 6. **Total light.** `Σ level × luma` never rises more than [`HANDOVER_TOL`] above its lowest value since
//!    the last granted blinder onset, unless this frame has a granted onset
//!    ([`FlashLimiter::permit_blinder`], the window shared with the strobe). So slow creeping, twinkle,
//!    colour changes and chains of small rises can't add up to a flash either.
//! 7. **Hand-over.** Without an onset a lamp may only come up if the total stays within ±[`HANDOVER_TOL`]
//!    of the frame before, with everything counted (lamps still decaying too): the light moves, it
//!    doesn't flash. Otherwise the rise is refused.
//! 8. **Per spot.** A lamp coming up is an onset *at that spot*, steady total or not. A lamp and all lamps
//!    within [`SPOT_DEG`] of it as seen by the camera count as one spot, and strobe onsets count at every
//!    spot. No spot gets more than `max_per_second` onsets in a rolling second; everything but an impact stops
//!    one short of that, which leaves room for a drop. (A strobe and a lamp onset within [`SPOT_MERGE_S`] are one
//!    flash at the spot; the shared window of guarantee 2 still counts both.)
//!
//! The spot history is kept by direction, not by lamp number, so rebuilding the rig can't reopen it.
//! Not covered: lamps further apart than [`SPOT_DEG`] whose *glare* overlaps on screen.
//!
//! Requests can only *ask* for a flash; the limiter decides. Nothing else in the Director writes
//! `SceneParams::strobe.level`.

use osc_core::config::FlashConfig;
use std::collections::VecDeque;

/// Most flash onsets remembered for the rolling-window check. Caps `max_per_second` at this value, and
/// is the technical ceiling (onsets per rolling second) when the rate limit is switched off.
pub const MAX_TRACKED: usize = 32;
/// Most pending (scheduled, not yet due) requests. Extra requests are dropped.
const MAX_PENDING: usize = 8;
/// Below this the output level is treated as dark.
const DARK: f32 = 1e-3;
/// A luminance-contribution rise smaller than this isn't a new flash (a ramp, not a flash).
const DARK_LUM: f32 = 1e-3;

/// How far the blinders' total light may move in a hand-over without counting as a flash (share).
pub const HANDOVER_TOL: f32 = 0.10;
/// Lamps closer together than this, seen from the camera, are one spot. Degrees.
pub const SPOT_DEG: f32 = 8.0;
/// A strobe onset and a lamp onset this close together are one flash at the lamp's spot. Seconds.
pub const SPOT_MERGE_S: f64 = 0.05;

/// One blinder as the limiter sees it: what the desk proposes, and on return what may be shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lamp {
    /// Intensity, 0..1. Lowered by [`FlashLimiter::limit_lamps`] if needed, never raised.
    pub level: f32,
    /// Relative luminance of its colour at full level ([`lamp_luma`]).
    pub luma: f32,
    /// Unit vector from the camera to the lamp.
    pub dir: [f32; 3],
}

/// Phase 15B: what was shown last frame, and each spot's recent onsets.
#[derive(Debug, Clone, Default)]
struct LampHistory {
    dirs: Vec<[f32; 3]>,
    /// Lowest level of each lamp since its last onset.
    trough: Vec<f32>,
    /// Last frame's total light, and its lowest value since the last granted onset.
    total: f32,
    total_trough: f32,
    /// Lamp onsets of the last second: (`mono`, direction).
    onsets: VecDeque<(f64, [f32; 3])>,
}

/// A request for a flash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlashRequest {
    /// Stream time at which the flash should start. Seconds; may be in the future (a predicted beat).
    pub at: f64,
    /// Requested peak level. 0..1 (clamped).
    pub level: f32,
}

/// Why the Director asked for a flash (diagnostics only; every source goes through the limiter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashSource {
    /// `DropStart` from the section state machine.
    DropStart,
    /// `SubReturn` (the sub back after an absence).
    SubReturn,
    /// A beat-locked downbeat inside the drop-flash window.
    DropDownbeat,
    /// A strong kick inside the drop-flash window, with the beat clock unlocked.
    DropKick,
    /// Phase 10E: an impact (a big jump in low-end level over the recent bars).
    Impact,
}

impl FlashSource {
    /// Short name for logs.
    pub fn name(self) -> &'static str {
        match self {
            FlashSource::DropStart => "drop_start",
            FlashSource::SubReturn => "sub_return",
            FlashSource::DropDownbeat => "drop_downbeat",
            FlashSource::DropKick => "drop_kick",
            FlashSource::Impact => "impact",
        }
    }
}

/// The photosensitivity limiter. Deterministic; owns no clock.
#[derive(Debug, Clone)]
pub struct FlashLimiter {
    cfg: FlashConfig,
    decay_s: f32,
    /// Unlimited envelope (what was asked for, decaying).
    env: f32,
    /// Last output level.
    out: f32,
    /// Last output luminance contribution (`out × area × luma`).
    lum_out: f32,
    /// Internal monotonic clock: the sum of frame `dt`s. The rate window runs on this, not on stream time.
    mono: f64,
    /// The output rose last frame (a flash still ramping up under the slew limit).
    rising: bool,
    onsets: [f64; MAX_TRACKED],
    onset_count: usize,
    onset_next: usize,
    pending: [Option<FlashRequest>; MAX_PENDING],
    last_time: Option<f64>,
    /// `mono` of the last recorded onset (strobe or blinder): at most one onset per frame.
    last_onset: f64,
    /// This frame's blinder onset, granted and not used yet: how many onsets it must leave free at each
    /// lamp's spot (0 for an impact).
    blinder_grant: Option<usize>,
    /// `mono` of recent strobe onsets (for the per-spot windows).
    strobe_onsets: VecDeque<f64>,
    lamps: LampHistory,
}

impl FlashLimiter {
    /// A limiter with the given safety config. `decay_s` is the flash's exponential decay time constant.
    pub fn new(cfg: &FlashConfig, decay_s: f32) -> FlashLimiter {
        FlashLimiter {
            cfg: sanitise(cfg),
            decay_s: sane_decay(decay_s),
            env: 0.0,
            out: 0.0,
            lum_out: 0.0,
            mono: 0.0,
            rising: false,
            onsets: [f64::NEG_INFINITY; MAX_TRACKED],
            onset_count: 0,
            onset_next: 0,
            pending: [None; MAX_PENDING],
            last_time: None,
            last_onset: f64::NEG_INFINITY,
            blinder_grant: None,
            strobe_onsets: VecDeque::new(),
            lamps: LampHistory::default(),
        }
    }

    /// Replace the config (hot reload). Keeps the onset history, so a reload can't reset the rate window.
    pub fn set_config(&mut self, cfg: &FlashConfig, decay_s: f32) {
        self.cfg = sanitise(cfg);
        self.decay_s = sane_decay(decay_s);
    }

    /// Ask for a flash. Silently dropped if too many are pending.
    pub fn request(&mut self, req: FlashRequest) {
        if !(req.at.is_finite() && req.level.is_finite()) || req.level <= 0.0 {
            return;
        }
        let req = FlashRequest {
            at: req.at,
            level: req.level.min(1.0),
        };
        if let Some(slot) = self.pending.iter_mut().find(|p| p.is_none()) {
            *slot = Some(req);
        }
    }

    /// Flashes allowed per rolling second.
    fn max_onsets(&self) -> usize {
        if !self.cfg.limit_rate {
            return MAX_TRACKED;
        }
        let m = self.cfg.max_per_second;
        if m.is_finite() && m > 0.0 {
            (m.floor() as usize).min(MAX_TRACKED)
        } else {
            0
        }
    }

    /// Onsets in the closed window [mono − 1 s, mono].
    fn onsets_in_window(&self, mono: f64) -> usize {
        self.onsets[..self.onset_count]
            .iter()
            .filter(|&&t| t >= mono - 1.0)
            .count()
    }

    fn record_onset(&mut self, time: f64) {
        self.last_onset = time;
        self.onsets[self.onset_next] = time;
        self.onset_next = (self.onset_next + 1) % MAX_TRACKED;
        self.onset_count = (self.onset_count + 1).min(MAX_TRACKED);
    }

    /// Advance to stream time `time` (frame duration `dt`) and return this frame's flash level.
    ///
    /// - `enabled`: the runtime strobe toggle (ANDed with `config.flash.strobe_enabled`).
    /// - `area`: fraction of the screen the flash covers (1 = full screen; edge strips are smaller). 0..1.
    /// - `luma`: relative luminance of the flash colour (linear Rec. 709). ≥ 0.
    pub fn step(&mut self, time: f64, dt: f32, enabled: bool, area: f32, luma: f32) -> f32 {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // The rate window runs on real frame time, which only moves forward.
        self.mono += dt as f64;
        self.blinder_grant = None;
        let old = self.mono - 1.0;
        self.strobe_onsets.retain(|&t| t >= old);
        self.lamps.onsets.retain(|&(t, _)| t >= old);
        // Stream time went backwards (seek / restart) or is invalid: scheduled requests are
        // meaningless now. The rate window, envelope and output carry on untouched.
        let backwards = self.last_time.is_some_and(|t| time < t);
        if backwards || !time.is_finite() {
            self.pending = [None; MAX_PENDING];
        }
        if time.is_finite() {
            self.last_time = Some(time);
        }

        let enabled = enabled && self.cfg.strobe_enabled;
        if !enabled {
            self.env = 0.0;
            self.out = 0.0;
            self.lum_out = 0.0;
            self.rising = false;
            self.pending = [None; MAX_PENDING];
            return 0.0;
        }

        self.env *= (-dt / self.decay_s).exp();

        // Due requests: the strongest one may raise the envelope, if the rate window allows.
        let mut due = 0.0f32;
        if time.is_finite() {
            for slot in self.pending.iter_mut() {
                if let Some(r) = *slot {
                    if r.at <= time {
                        due = due.max(r.level);
                        *slot = None;
                    } else if r.at > time + 2.0 {
                        *slot = None; // stale / nonsense schedule
                    }
                }
            }
        }

        // Limits on what may be shown, in luminance-contribution units.
        let area = if area.is_finite() {
            area.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let luma = if luma.is_finite() {
            luma.max(0.05)
        } else {
            1.0
        };
        let lum_per_level = (area * luma).max(1e-3);
        let (max_change, mut cap) = if self.cfg.limit_brightness {
            (self.cfg.max_luminance_change, self.cfg.max_level)
        } else {
            (f32::INFINITY, 1.0)
        };
        if self.cfg.limit_brightness && area > self.cfg.large_area_fraction {
            cap = cap.min(max_change / lum_per_level);
        }
        let cap_lum = cap * lum_per_level;

        // A new rise of the luminance contribution is a flash onset; allow it only with room in the
        // rolling window. A rise already in progress (slew-limited over a few frames) is the same flash.
        // At most one onset is recorded per call, i.e. per rendered frame.
        let wanted_lum = self.env.max(due).min(cap) * lum_per_level;
        let mut next_lum = wanted_lum;
        if wanted_lum > self.lum_out + DARK_LUM {
            if self.rising {
                self.env = self.env.max(due);
            } else if self.onsets_in_window(self.mono) < self.max_onsets() && self.spots_open() {
                self.record_onset(self.mono);
                self.strobe_onsets.push_back(self.mono);
                self.env = self.env.max(due);
            } else {
                // No room: no rise. Keep decaying from where we are.
                next_lum = (self.env * lum_per_level).min(self.lum_out);
            }
        }
        // Frame-to-frame luminance slew, both directions, and the cap.
        next_lum = next_lum
            .clamp(self.lum_out - max_change, self.lum_out + max_change)
            .clamp(0.0, cap_lum);
        let mut next = next_lum / lum_per_level;
        if next < DARK {
            next = 0.0;
            next_lum = 0.0;
        }
        self.rising = next_lum > self.lum_out + DARK_LUM;
        self.lum_out = next_lum;
        self.out = next;
        self.out
    }

    /// Last output level.
    pub fn level(&self) -> f32 {
        self.out
    }

    /// Are flashes allowed at all (the config switch AND the runtime toggle)?
    pub fn enabled(&self, runtime: bool) -> bool {
        runtime && self.cfg.strobe_enabled
    }

    /// Phase 14G: a permit for one blinder flash onset this frame (call after [`FlashLimiter::step`] for
    /// the frame). A blinder flash is a flash, so it obeys the same rules and *shares the strobe's rolling
    /// rate window*:
    /// - never with flashes disabled (`runtime` toggle or `strobe_enabled = false`);
    /// - never in a frame that already had an onset (strobe or blinder): one onset per frame;
    /// - only with room in the rolling 1 s window, and blinders always leave one onset of the budget free
    ///   for the strobe (so with `max_per_second = 1` they never flash).
    ///
    /// A granted permit is recorded as an onset, so the strobe sees it too.
    pub fn permit_blinder(&mut self, runtime: bool) -> bool {
        if !self.enabled(runtime) || self.last_onset == self.mono {
            return false;
        }
        let room = self.max_onsets().saturating_sub(1);
        if self.onsets_in_window(self.mono) < room {
            self.record_onset(self.mono);
            self.blinder_grant = Some(0);
            true
        } else {
            false
        }
    }

    /// Phase 15B: like [`FlashLimiter::permit_blinder`], but for flashes that can wait (accents, the start
    /// of a run): granted only if another blinder flash would still fit after it, so a drop's all-lamp hit
    /// finds room. With `max_per_second` below 3 there is nothing to reserve and the plain rule applies.
    pub fn permit_blinder_spare(&mut self, runtime: bool) -> bool {
        let room = self.max_onsets().saturating_sub(1);
        if room >= 2 && self.onsets_in_window(self.mono) + 1 >= room {
            return false;
        }
        let ok = self.permit_blinder(runtime);
        if ok {
            self.blinder_grant = Some(1);
        }
        ok
    }

    /// Onsets at the spot of `dir` in the last second: distinct frames with a lamp onset within
    /// [`SPOT_DEG`] (and one more now, if `now`), plus the strobe onsets that don't merge with one of them.
    fn spot_onsets(&self, dir: [f32; 3], now: bool) -> usize {
        let near = SPOT_DEG.to_radians().cos();
        let mut n = 0;
        let mut last = f64::NEG_INFINITY;
        let mut merged = [false; MAX_TRACKED];
        let new = now.then_some(self.mono);
        let old = self.lamps.onsets.iter();
        for t in old
            .filter(|(_, d)| dot(dir, *d) >= near)
            .map(|(t, _)| *t)
            .chain(new)
        {
            if t != last {
                n += 1;
                last = t;
                for (m, s) in merged.iter_mut().zip(&self.strobe_onsets) {
                    *m |= (t - s).abs() <= SPOT_MERGE_S;
                }
            }
        }
        let strobes = self.strobe_onsets.len().min(MAX_TRACKED);
        n + merged[..strobes].iter().filter(|&&m| !m).count()
    }

    /// Room for one more strobe onset at every spot that had a lamp onset lately. (Always true without
    /// hand-overs, because then every lamp onset is in the shared window too.)
    fn spots_open(&self) -> bool {
        let near = SPOT_DEG.to_radians().cos();
        let max = self.max_onsets();
        self.lamps.onsets.iter().all(|&(_, d)| {
            self.spot_onsets(d, false) < max
                || self
                    .lamps
                    .onsets
                    .iter()
                    .any(|(t, o)| self.mono - t <= SPOT_MERGE_S && dot(d, *o) >= near)
        })
    }

    /// For each of `dirs`: may the lamp there have an onset now, keeping `reserve` onsets free? Looks at
    /// its neighbours' spots as well, because its onset counts at each of them.
    fn spot_room(&self, dirs: &[[f32; 3]], reserve: usize) -> Vec<bool> {
        let near = SPOT_DEG.to_radians().cos();
        let max = self.max_onsets().saturating_sub(reserve);
        let open: Vec<bool> = dirs
            .iter()
            .map(|&d| self.spot_onsets(d, true) <= max)
            .collect();
        dirs.iter()
            .map(|&d| {
                dirs.iter()
                    .zip(&open)
                    .all(|(&o, &ok)| ok || dot(d, o) < near)
            })
            .collect()
    }

    /// Phase 15B: which lamps a hand-over may step onto now (call after [`FlashLimiter::step`]).
    pub fn chase_room(&self, runtime: bool, dirs: &[[f32; 3]]) -> Vec<bool> {
        if !self.enabled(runtime) {
            return vec![false; dirs.len()];
        }
        self.spot_room(dirs, 1)
    }

    /// Phase 15B: whether an all-lamp hit may land now without using the last onset at a lamp's spot. If
    /// not, it is better to wait a moment: the strobe of the same drop may still be coming (it would be
    /// refused), and once it has flashed the two count as one.
    pub fn impact_ready(&self, runtime: bool, dirs: &[[f32; 3]]) -> bool {
        let with_strobe = self
            .strobe_onsets
            .iter()
            .any(|s| self.mono - s <= SPOT_MERGE_S);
        self.enabled(runtime)
            && self
                .spot_room(dirs, usize::from(!with_strobe))
                .iter()
                .all(|r| *r)
    }

    /// Phase 15B: the last word on the blinders' light, every frame, after [`FlashLimiter::step`] and any
    /// permit. Lowers whatever breaks guarantees 1, 3 and 6–8 (module docs). Returns `false` if a lamp
    /// that wanted to come up was refused.
    pub fn limit_lamps(&mut self, runtime: bool, lamps: &mut [Lamp]) -> bool {
        let grant = self.blinder_grant.take();
        let granted = grant.is_some();
        if !self.enabled(runtime) {
            lamps.iter_mut().for_each(|l| l.level = 0.0);
            self.lamps.trough.iter_mut().for_each(|t| *t = 0.0);
            self.lamps.total = 0.0;
            self.lamps.total_trough = 0.0;
            return true;
        }
        let ceiling = self.blinder_ceiling();
        for l in lamps.iter_mut() {
            l.level = if l.level.is_finite() {
                l.level.clamp(0.0, ceiling)
            } else {
                0.0
            };
            // Unknown colour: count it as white.
            l.luma = if l.luma.is_finite() {
                l.luma.max(0.05)
            } else {
                1.0
            };
        }
        // A lamp that moved (the rig was rebuilt) is a new, dark lamp.
        let h = &mut self.lamps;
        h.trough.resize(lamps.len(), 0.0);
        h.dirs.resize(lamps.len(), [0.0; 3]);
        for ((d, t), l) in h.dirs.iter_mut().zip(&mut h.trough).zip(lamps.iter()) {
            if *d != l.dir {
                (*d, *t) = (l.dir, 0.0);
            }
        }
        let rise = |level: f32, trough: f32| level > trough * (1.0 + HANDOVER_TOL) + DARK;
        let sum = |lamps: &[Lamp]| lamps.iter().map(|l| l.level * l.luma).sum::<f32>();

        // Lamps coming up: an onset at their spot, with a permit or as a hand-over.
        let up: Vec<bool> = lamps
            .iter()
            .zip(&self.lamps.trough)
            .map(|(l, &t)| rise(l.level, t))
            .collect();
        let mut ok = true;
        let mut started = false;
        if up.contains(&true) {
            // A hand-over a touch too bright for guarantee 6 is dimmed to fit; more needs an onset.
            let cap = self.lamps.total_trough * (1.0 + HANDOVER_TOL);
            let mut wanted = sum(lamps);
            if !granted && wanted > cap && wanted <= cap * (1.0 + HANDOVER_TOL) {
                let k = cap / wanted;
                lamps.iter_mut().for_each(|l| l.level *= k);
                wanted = sum(lamps);
            }
            let steady = (wanted - self.lamps.total).abs() <= HANDOVER_TOL * self.lamps.total
                && wanted <= cap * (1.0 + 1e-5);
            let room = self.spot_room(&self.lamps.dirs, grant.unwrap_or(1));
            // At most one step per frame time (a repeated frame has the same time).
            let fresh = self.lamps.onsets.back().is_none_or(|o| o.0 < self.mono);
            // A hand-over is all or nothing: half of one would change the total.
            let handover = steady && fresh && up.iter().zip(&room).all(|(&u, &r)| !u || r);
            for (i, l) in lamps.iter_mut().enumerate().filter(|(i, _)| up[*i]) {
                if (granted && room[i]) || (!granted && handover) {
                    self.lamps.onsets.push_back((self.mono, l.dir));
                    self.lamps.trough[i] = l.level;
                    started = true;
                } else {
                    l.level = self.lamps.trough[i];
                    ok = false;
                }
            }
        }
        // The total, whatever the reason (hand-over, twinkle, colour).
        for l in lamps.iter_mut().filter(|l| l.level < DARK) {
            l.level = 0.0;
        }
        let mut total = sum(lamps);
        let cap = self.lamps.total_trough * (1.0 + HANDOVER_TOL);
        if !(granted && started) && total > cap {
            let k = cap / total;
            lamps.iter_mut().for_each(|l| l.level *= k);
            total = sum(lamps);
        }
        for (l, t) in lamps.iter_mut().zip(&mut self.lamps.trough) {
            *t = t.min(l.level);
        }
        self.lamps.total_trough = if granted && started {
            total
        } else {
            self.lamps.total_trough.min(total)
        };
        self.lamps.total = total;
        ok
    }

    /// Phase 14G: the level ceiling for blinder flashes: `max_level` with the brightness limit on, else 1.
    pub fn blinder_ceiling(&self) -> f32 {
        if self.cfg.limit_brightness {
            self.cfg.max_level
        } else {
            1.0
        }
    }
}

/// Relative luminance of a linear RGB colour (Rec. 709 weights), on the colour clamped to 0..1
/// (the CRT pass clamps the strobe colour the same way).
pub fn luma(c: [f32; 3]) -> f32 {
    let c = c.map(|x| {
        if x.is_finite() {
            x.clamp(0.0, 1.0)
        } else {
            1.0
        }
    });
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Relative luminance of a blinder's colour (linear, not clamped: a lamp may be brighter than white).
pub fn lamp_luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Strictest reading of each safety value: NaN or out-of-range never weakens a limit.
fn sanitise(cfg: &FlashConfig) -> FlashConfig {
    let unit = |x: f32| {
        if x.is_finite() {
            x.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    FlashConfig {
        strobe_enabled: cfg.strobe_enabled,
        max_per_second: if cfg.max_per_second.is_finite() {
            cfg.max_per_second.max(0.0)
        } else {
            0.0
        },
        max_luminance_change: unit(cfg.max_luminance_change),
        // NaN: every flash counts as large-area.
        large_area_fraction: unit(cfg.large_area_fraction),
        max_level: unit(cfg.max_level),
        limit_brightness: cfg.limit_brightness,
        limit_rate: cfg.limit_rate,
    }
}

fn sane_decay(decay_s: f32) -> f32 {
    if decay_s.is_finite() {
        decay_s.max(0.005)
    } else {
        0.09
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> FlashConfig {
        FlashConfig {
            strobe_enabled: true,
            max_per_second: 3.0,
            max_luminance_change: 0.5,
            large_area_fraction: 0.25,
            max_level: 0.85,
            limit_brightness: true,
            limit_rate: true,
        }
    }

    /// Deterministic xorshift for adversarial request streams.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn f(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    /// Run a limiter over `seconds` at `fps` with a request every frame with probability `p`,
    /// checking every guarantee on every frame. Returns the number of onsets seen.
    fn check(
        cfg: &FlashConfig,
        fps: f32,
        seconds: f32,
        p: f32,
        area: f32,
        luma: f32,
        seed: u64,
    ) -> usize {
        let mut lim = FlashLimiter::new(cfg, 0.08);
        let mut rng = Rng(seed);
        let dt = 1.0 / fps;
        let n = (fps * seconds) as usize;
        let mut prev = 0.0f32;
        let mut prev_rising = false;
        let mut rises: Vec<f64> = Vec::new();
        // The limits this config promises (the opt-outs leave only the technical ceiling).
        let max_onsets = if cfg.limit_rate {
            cfg.max_per_second.floor() as usize
        } else {
            MAX_TRACKED
        };
        let (max_level, max_change) = if cfg.limit_brightness {
            (cfg.max_level, cfg.max_luminance_change)
        } else {
            (1.0, f32::INFINITY)
        };
        for i in 0..n {
            let t = i as f64 * dt as f64;
            if rng.f() < p {
                lim.request(FlashRequest {
                    at: t + (rng.f() as f64) * 0.05,
                    level: rng.f() * 1.5,
                });
            }
            let out = lim.step(t, dt, true, area, luma);
            assert!(out >= 0.0 && out <= max_level + 1e-6, "level {out}");
            if cfg.limit_brightness && area > cfg.large_area_fraction {
                assert!(out * area * luma.max(0.05) <= max_change + 1e-5);
            }
            assert!(
                (out - prev).abs() * area * luma.max(0.05) <= max_change + 1e-5,
                "frame-to-frame jump {prev} -> {out}"
            );
            // count only the start of each rising run of the luminance contribution
            let k = area * luma.max(0.05);
            let rising = out * k > prev * k + DARK_LUM;
            if rising && !prev_rising {
                rises.push(t);
            }
            prev_rising = rising;
            let in_window = rises.iter().filter(|&&r| r > t - 1.0).count();
            assert!(
                in_window <= max_onsets,
                "{in_window} flashes within 1 s at t={t}"
            );
            prev = out;
        }
        rises.len()
    }

    #[test]
    fn adversarial_streams_never_break_limits() {
        for (fps, p, area, luma, seed) in [
            (60.0, 1.0, 1.0, 1.0, 1),
            (144.0, 0.5, 1.0, 0.9, 2),
            (360.0, 0.2, 0.1, 1.0, 3),
            (30.0, 1.0, 0.3, 1.5, 4),
            (240.0, 0.05, 1.0, 0.2, 5),
            (75.0, 0.9, 0.05, 0.6, 6),
        ] {
            let n = check(&cfg(), fps, 20.0, p, area, luma, seed);
            assert!(n > 0, "limiter never flashed (fps {fps})");
        }
    }

    /// Every combination of the opt-outs keeps the limits it still promises, plus the technical ceiling.
    #[test]
    fn adversarial_streams_with_opt_outs() {
        for (lb, lr) in [(false, true), (true, false), (false, false)] {
            let mut c = cfg();
            c.limit_brightness = lb;
            c.limit_rate = lr;
            for (fps, p, area, luma, seed) in [
                (60.0, 1.0, 1.0, 1.0, 11),
                (144.0, 0.5, 1.0, 0.9, 12),
                (360.0, 0.2, 0.1, 1.0, 13),
                (30.0, 1.0, 0.3, 1.5, 14),
                (240.0, 1.0, 1.0, 0.2, 15),
            ] {
                let n = check(&c, fps, 10.0, p, area, luma, seed);
                assert!(n > 0, "limiter never flashed ({lb} {lr} fps {fps})");
            }
        }
    }

    fn flash_full_white(c: &FlashConfig) -> f32 {
        let mut lim = FlashLimiter::new(c, 0.08);
        lim.request(FlashRequest {
            at: 0.0,
            level: 1.0,
        });
        lim.step(0.0, 1.0 / 60.0, true, 1.0, 1.0)
    }

    /// Flashes started in `seconds` with a request every frame at 60 fps.
    fn onsets_per_frame_spam(c: &FlashConfig, seconds: f32) -> usize {
        check(c, 60.0, seconds, 1.0, 0.1, 1.0, 21)
    }

    #[test]
    fn defaults_keep_every_limit() {
        let c: osc_core::Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        assert!(c.flash.limit_brightness && c.flash.limit_rate);
        assert_eq!(c.flash, cfg());
        assert!((flash_full_white(&c.flash) - 0.5).abs() < 1e-6);
        let n = onsets_per_frame_spam(&c.flash, 10.0);
        assert!((20..=33).contains(&n), "{n} flashes in 10 s");
    }

    #[test]
    fn brightness_opt_out_removes_only_the_brightness_limits() {
        let mut c = cfg();
        c.limit_brightness = false;
        // Full level, full screen, at once.
        assert_eq!(flash_full_white(&c), 1.0);
        // The rate limit still holds (check() asserts ≤ 3 in every window).
        let n = check(&c, 240.0, 10.0, 1.0, 1.0, 1.0, 9);
        assert!(n <= 33, "{n} flashes in 10 s");
    }

    #[test]
    fn rate_opt_out_removes_only_the_rate_limit() {
        let mut c = cfg();
        c.limit_rate = false;
        // Brightness caps unchanged.
        assert!((flash_full_white(&c) - 0.5).abs() < 1e-6);
        // More than 3 per second now, but never above the technical ceiling (asserted per window by
        // check()): at 60 fps with a short decay that's well above 3/s.
        let n = onsets_per_frame_spam(&c, 5.0);
        assert!(n > 5 * 3, "rate still limited: {n} flashes in 5 s");
        assert!(n <= 5 * MAX_TRACKED, "{n}");
    }

    #[test]
    fn technical_ceiling_holds_with_both_limits_off() {
        let mut c = cfg();
        c.limit_brightness = false;
        c.limit_rate = false;
        // 1000 fps with a request every other frame (500/s asked) and a tiny decay: at most
        // MAX_TRACKED per second, and at most one onset per frame.
        let mut lim = FlashLimiter::new(&c, 0.0005);
        let dt = 1.0f32 / 1000.0;
        let mut prev = 0.0f32;
        let mut rises: Vec<f64> = Vec::new();
        for i in 0..5000 {
            let t = i as f64 * dt as f64;
            if i % 2 == 0 {
                lim.request(FlashRequest { at: t, level: 1.0 });
            }
            let out = lim.step(t, dt, true, 1.0, 1.0);
            assert!(out <= 1.0);
            if out > prev + DARK_LUM {
                rises.push(t);
            }
            prev = out;
            let n = rises.iter().filter(|&&r| r >= t - 1.0 + 1e-9).count();
            assert!(n <= MAX_TRACKED, "{n} flashes within 1 s");
        }
        assert!(rises.len() >= 4 * MAX_TRACKED, "{}", rises.len());
    }

    #[test]
    fn strobe_off_still_means_zero_with_the_limits_off() {
        let mut c = cfg();
        c.limit_brightness = false;
        c.limit_rate = false;
        // Runtime toggle.
        let mut lim = FlashLimiter::new(&c, 0.08);
        for i in 0..600 {
            let t = i as f64 / 120.0;
            lim.request(FlashRequest { at: t, level: 1.0 });
            assert_eq!(lim.step(t, 1.0 / 120.0, false, 1.0, 1.0), 0.0);
        }
        // Config switch.
        c.strobe_enabled = false;
        let mut lim = FlashLimiter::new(&c, 0.08);
        for i in 0..600 {
            let t = i as f64 / 120.0;
            lim.request(FlashRequest { at: t, level: 1.0 });
            assert_eq!(lim.step(t, 1.0 / 120.0, true, 1.0, 1.0), 0.0);
        }
        // And switching off mid-flash is immediate.
        let mut c = cfg();
        c.limit_brightness = false;
        c.limit_rate = false;
        let mut lim = FlashLimiter::new(&c, 0.2);
        lim.request(FlashRequest {
            at: 0.0,
            level: 1.0,
        });
        assert_eq!(lim.step(0.0, 0.016, true, 1.0, 1.0), 1.0);
        c.strobe_enabled = false;
        lim.set_config(&c, 0.2);
        assert_eq!(lim.step(0.016, 0.016, true, 1.0, 1.0), 0.0);
    }

    #[test]
    fn rate_is_capped_even_with_a_request_every_frame() {
        let n = check(&cfg(), 240.0, 10.0, 1.0, 1.0, 1.0, 9);
        assert!(n <= 30 + 3, "{n} flashes in 10 s");
        assert!(n >= 20, "limiter is too stingy: {n} flashes in 10 s");
    }

    #[test]
    fn strobe_off_means_zero() {
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        for i in 0..1000 {
            let t = i as f64 / 120.0;
            lim.request(FlashRequest { at: t, level: 1.0 });
            assert_eq!(lim.step(t, 1.0 / 120.0, false, 1.0, 1.0), 0.0);
        }
        let mut c = cfg();
        c.strobe_enabled = false;
        let mut lim = FlashLimiter::new(&c, 0.08);
        for i in 0..1000 {
            let t = i as f64 / 120.0;
            lim.request(FlashRequest { at: t, level: 1.0 });
            assert_eq!(lim.step(t, 1.0 / 120.0, true, 1.0, 1.0), 0.0);
        }
    }

    #[test]
    fn switching_off_mid_flash_is_immediate() {
        let mut lim = FlashLimiter::new(&cfg(), 0.2);
        lim.request(FlashRequest {
            at: 0.0,
            level: 1.0,
        });
        assert!(lim.step(0.0, 0.016, true, 0.1, 1.0) > 0.5);
        assert_eq!(lim.step(0.016, 0.016, false, 0.1, 1.0), 0.0);
    }

    #[test]
    fn full_screen_white_is_capped_by_luminance() {
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        lim.request(FlashRequest {
            at: 0.0,
            level: 1.0,
        });
        let out = lim.step(0.0, 1.0 / 60.0, true, 1.0, 1.0);
        assert!((out - 0.5).abs() < 1e-6, "{out}");
        // A small-area flash may go up to max_level.
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        lim.request(FlashRequest {
            at: 0.0,
            level: 1.0,
        });
        let out = lim.step(0.0, 1.0 / 60.0, true, 0.1, 1.0);
        assert!((out - 0.85).abs() < 1e-6, "{out}");
    }

    #[test]
    fn future_requests_wait_for_their_time() {
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        lim.request(FlashRequest {
            at: 0.5,
            level: 1.0,
        });
        let dt = 1.0 / 100.0;
        let mut first = None;
        for i in 0..100 {
            let t = i as f64 * dt as f64;
            if lim.step(t, dt, true, 0.1, 1.0) > 0.0 && first.is_none() {
                first = Some(t);
            }
        }
        let first = first.expect("flash fired");
        assert!((first - 0.5).abs() <= dt as f64 + 1e-9, "fired at {first}");
    }

    #[test]
    fn seeking_backwards_drops_scheduled_requests() {
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        lim.request(FlashRequest {
            at: 5.2,
            level: 1.0,
        });
        lim.step(5.0, 0.01, true, 0.1, 1.0);
        lim.step(1.0, 0.01, true, 0.1, 1.0); // seek back: the 5.2 s request must not fire later
        let mut any = false;
        for i in 1..300 {
            any |= lim.step(1.0 + i as f64 * 0.01, 0.01, true, 0.1, 1.0) > 0.0;
        }
        assert!(!any);
    }

    /// Reviewer's case: a clock that steps back 1.5 frames every 4 frames must not reopen the window.
    #[test]
    fn backwards_time_cannot_reopen_the_rate_window() {
        let c = cfg();
        let mut lim = FlashLimiter::new(&c, 0.02);
        let dt = 1.0f32 / 60.0;
        let (mut t, mut real) = (0.0f64, 0.0f64);
        let (mut prev, mut prev_rising) = (0.0f32, false);
        let mut rises: Vec<f64> = Vec::new();
        for i in 0..1200 {
            t += if i % 4 == 3 {
                -1.5 * dt as f64
            } else {
                dt as f64
            };
            real += dt as f64;
            lim.request(FlashRequest { at: t, level: 1.0 });
            let lum = lim.step(t, dt, true, 1.0, 1.0);
            assert!((lum - prev).abs() <= c.max_luminance_change + 1e-5);
            let rising = lum > prev + DARK_LUM;
            if rising && !prev_rising {
                rises.push(real);
            }
            prev_rising = rising;
            prev = lum;
            let n = rises.iter().filter(|&&r| r >= real - 1.0).count();
            assert!(n <= 3, "{n} flashes in 1 s of real time");
        }
        assert!(!rises.is_empty());
    }

    /// Reviewer's case: luminance changing through colour/area at a flat level is still counted.
    #[test]
    fn luma_or_area_flicker_is_counted() {
        let c = cfg();
        let mut lim = FlashLimiter::new(&c, 5.0);
        let dt = 1.0f32 / 60.0;
        let (mut prev, mut prev_rising) = (0.0f32, false);
        let mut rises: Vec<f64> = Vec::new();
        for i in 0..600 {
            let t = i as f64 * dt as f64;
            lim.request(FlashRequest { at: t, level: 1.0 });
            let luma = if i % 2 == 0 { 0.05 } else { 1.0 };
            let area = if i % 6 < 3 { 1.0 } else { 0.05 };
            let lum = lim.step(t, dt, true, area, luma) * area * luma;
            assert!((lum - prev).abs() <= c.max_luminance_change + 1e-5);
            let rising = lum > prev + DARK_LUM;
            if rising && !prev_rising {
                rises.push(t);
            }
            prev_rising = rising;
            prev = lum;
            let n = rises.iter().filter(|&&r| r >= t - 1.0).count();
            assert!(n <= 3, "{n} luminance flashes in 1 s");
        }
    }

    #[test]
    fn broken_config_is_strict_not_a_panic() {
        let bad = FlashConfig {
            strobe_enabled: true,
            max_per_second: f32::NAN,
            max_luminance_change: f32::NAN,
            large_area_fraction: f32::NAN,
            max_level: f32::NAN,
            limit_brightness: true,
            limit_rate: true,
        };
        let mut lim = FlashLimiter::new(&bad, f32::NAN);
        for i in 0..120 {
            let t = i as f64 / 60.0;
            lim.request(FlashRequest { at: t, level: 1.0 });
            assert_eq!(lim.step(t, 1.0 / 60.0, true, 1.0, 1.0), 0.0);
        }
    }

    #[test]
    fn hot_reload_keeps_rate_window() {
        let mut lim = FlashLimiter::new(&cfg(), 0.01);
        let dt = 0.02;
        let mut onsets = 0;
        let mut prev = 0.0;
        for i in 0..50 {
            let t = i as f64 * dt as f64;
            lim.request(FlashRequest { at: t, level: 1.0 });
            if i == 25 {
                lim.set_config(&cfg(), 0.01);
            }
            let out = lim.step(t, dt, true, 0.1, 1.0);
            if out > prev + DARK {
                onsets += 1;
            }
            prev = out;
        }
        assert!(onsets <= 3, "{onsets} onsets in 1 s across a reload");
    }
    /// Phase 14G: blinder permits share the strobe's rolling window, leave one onset a second for the
    /// strobe, allow one onset per frame and none with flashes off.
    #[test]
    fn blinder_permits_share_the_strobe_budget() {
        for (limit_rate, fps) in [(true, 60.0f32), (true, 144.0), (false, 60.0)] {
            let c = FlashConfig {
                limit_rate,
                ..cfg()
            };
            let mut lim = FlashLimiter::new(&c, 0.08);
            let dt = 1.0 / fps;
            let mut onsets: Vec<f64> = Vec::new();
            let mut prev = 0.0f32;
            let mut prev_rising = false;
            for i in 0..(fps * 10.0) as usize {
                let t = f64::from(i as f32 * dt);
                // A strobe request every half second, a blinder request every frame.
                if i % (fps as usize / 2) == 0 {
                    lim.request(FlashRequest { at: t, level: 0.8 });
                }
                let level = lim.step(t, dt, true, 1.0, 1.0);
                let rising = level > prev + 1e-3;
                let strobe_onset = rising && !prev_rising;
                prev_rising = rising;
                prev = level;
                let blinder = lim.permit_blinder(true);
                assert!(!(blinder && strobe_onset), "two onsets in one frame");
                if strobe_onset {
                    onsets.push(t);
                }
                if blinder {
                    onsets.push(t);
                }
                let window = onsets.iter().filter(|&&o| o > t - 1.0 + 1e-9).count();
                let max = if limit_rate { 3 } else { MAX_TRACKED };
                assert!(
                    window <= max,
                    "{window} onsets in a second (rate {limit_rate})"
                );
            }
            assert!(onsets.len() >= 10);
        }
        // Blinders leave room for the strobe: with nothing else, two a second, not three.
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        let mut granted = 0;
        for i in 0..60 {
            lim.step(f64::from(i) / 60.0, 1.0 / 60.0, true, 1.0, 1.0);
            granted += usize::from(lim.permit_blinder(true));
        }
        assert_eq!(granted, 2);
        // max_per_second = 1: the one onset is the strobe's.
        let mut lim = FlashLimiter::new(
            &FlashConfig {
                max_per_second: 1.0,
                ..cfg()
            },
            0.08,
        );
        lim.step(0.0, 1.0 / 60.0, true, 1.0, 1.0);
        assert!(!lim.permit_blinder(true));
        // Off means off: the runtime toggle or the config switch.
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        lim.step(0.0, 1.0 / 60.0, false, 1.0, 1.0);
        assert!(!lim.permit_blinder(false));
        let mut lim = FlashLimiter::new(
            &FlashConfig {
                strobe_enabled: false,
                ..cfg()
            },
            0.08,
        );
        lim.step(0.0, 1.0 / 60.0, true, 1.0, 1.0);
        assert!(!lim.permit_blinder(true));
        assert!(!lim.enabled(true));
        assert_eq!(FlashLimiter::new(&cfg(), 0.08).blinder_ceiling(), 0.85);
    }

    // ------------------------------------------------------------------ Phase 15B: runs and hand-overs

    /// Rises above 1.1 × the lowest value since the last rise (written apart from the limiter's own code).
    #[derive(Clone, Copy, Default)]
    struct Riser(f32);
    impl Riser {
        fn up(&mut self, x: f32) -> bool {
            let up = x > self.0 * 1.1001 + 2e-3;
            self.0 = if up { x } else { self.0.min(x) };
            up
        }
    }

    /// Unit vectors to `n` lamps in a row, `deg` apart.
    fn row(n: usize, deg: f32) -> Vec<[f32; 3]> {
        (0..n)
            .map(|k| {
                let a = ((k as f32 - (n as f32 - 1.0) / 2.0) * deg).to_radians();
                [a.sin(), 0.0, a.cos()]
            })
            .collect()
    }

    /// What the lamps ask for.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Foe {
        /// Every lamp at full, every frame.
        Full,
        /// Random levels.
        Noise,
        /// A perfect hand-over to the next lamp every frame, asking the limiter for nothing.
        Chase,
        /// The same, but only onto lamps the limiter says have room (what the desk does).
        PoliteChase,
        /// Every lamp 3 % brighter than it was, forever.
        Creep,
        /// Steady levels while the colours change at random.
        Colour,
        /// One of the others, changing every now and then.
        Mixed,
    }

    /// Run an adversary against the limiter and check the drawn light on every frame. Returns the number
    /// of lamp onsets and of flash onsets.
    fn attack(c: &FlashConfig, foe: Foe, n: usize, deg: f32, seed: u64) -> (usize, usize) {
        let mut rng = Rng(seed);
        let mut lim = FlashLimiter::new(c, 0.09);
        let max = c.max_per_second as usize;
        let mut dirs = row(n, deg);
        let mut prev = vec![0.0f32; n];
        let (mut now, mut total, mut strobe) = (0.0f64, Riser::default(), Riser::default());
        let mut each = vec![Riser::default(); n];
        let mut flashes: Vec<f64> = Vec::new();
        let mut ups: Vec<(f64, [f32; 3])> = Vec::new();
        let mut at = 0usize;
        let mut mode = foe;
        let mut dt = 1.0 / 60.0;
        for i in 0..6000 {
            if i % 97 == 0 {
                dt = 1.0 / (30.0 + 210.0 * rng.f());
                if foe == Foe::Mixed {
                    let all = [
                        Foe::Full,
                        Foe::Noise,
                        Foe::Chase,
                        Foe::PoliteChase,
                        Foe::Creep,
                        Foe::Colour,
                    ];
                    mode = all[(rng.next() % 6) as usize];
                }
            }
            // Sometimes the same frame time again.
            let step = if rng.f() < 0.01 { 0.0 } else { dt };
            now += f64::from(step);
            // Stream time jumps about (seeks); the config is reloaded and the rig rebuilt.
            let t = if rng.f() < 0.02 {
                f64::from(rng.f()) * 100.0
            } else {
                now
            };
            if rng.f() < 0.05 {
                lim.set_config(c, 0.09);
            }
            if n > 1 && rng.f() < 0.003 {
                dirs = row(n, deg * (0.9 + 0.2 * rng.f()));
                each.fill(Riser::default());
            }
            if rng.f() < 0.1 {
                lim.request(FlashRequest { at: t, level: 1.0 });
            }
            let level = lim.step(t, step, true, 1.0, 1.0);
            // Permits asked for whether or not they are used.
            match rng.next() % 4 {
                0 => _ = lim.permit_blinder(true),
                1 => _ = lim.permit_blinder_spare(true),
                _ => {}
            }
            let room = lim.chase_room(true, &dirs);
            let mut luma = 0.8;
            let mut want: Vec<f32> = match mode {
                Foe::Full => vec![1.0; n],
                Foe::Noise => (0..n).map(|_| rng.f()).collect(),
                Foe::Chase | Foe::PoliteChase => {
                    let sum: f32 = prev.iter().sum();
                    let next = (1..=n).map(|k| (at + k) % n);
                    let next = next.clone().find(|&k| mode == Foe::Chase || room[k]);
                    match next {
                        // Dark: a flash to start from (if a permit happens to be there).
                        _ if sum < 0.05 => (0..n).map(|k| f32::from(u8::from(k == at))).collect(),
                        Some(k) => {
                            at = k;
                            (0..n).map(|j| if j == k { sum } else { 0.0 }).collect()
                        }
                        None => prev.clone(),
                    }
                }
                Foe::Creep => prev.iter().map(|p| p * 1.03 + 1e-3).collect(),
                Foe::Colour => {
                    luma = 0.2 + rng.f();
                    prev.iter().map(|p| p.max(0.5)).collect()
                }
                Foe::Mixed => unreachable!(),
            };
            if rng.f() < 0.01 {
                want[0] = f32::NAN;
            }
            let mut lamps: Vec<Lamp> = want
                .iter()
                .zip(&dirs)
                .map(|(&level, &dir)| Lamp { level, luma, dir })
                .collect();
            lim.limit_lamps(true, &mut lamps);
            prev = lamps.iter().map(|l| l.level).collect();

            // ---- the drawn light
            let what = format!("{foe:?} ({mode:?}) seed {seed} frame {i}");
            assert!(
                prev.iter()
                    .all(|p| (0.0..=lim.blinder_ceiling()).contains(p))
            );
            if total.up(prev.iter().map(|p| p * luma).sum()) {
                flashes.push(now);
            }
            if strobe.up(level) {
                flashes.push(now);
            }
            let recent = flashes.iter().rev().take_while(|&&f| f > now - 1.0 + 1e-9);
            assert!(recent.count() <= max, "{what}: too many flashes");
            for k in 0..n {
                if each[k].up(prev[k]) {
                    ups.push((now, dirs[k]));
                }
            }
            // Counted when a lamp comes up, at every spot it touches. (Moving the lamps about can put a new
            // lamp between two old ones that each had their share; it then has to wait.)
            let near = |a: [f32; 3], b: [f32; 3]| dot(a, b) > 7.99f32.to_radians().cos();
            for d in &dirs {
                if !ups
                    .iter()
                    .rev()
                    .take_while(|u| u.0 == now)
                    .any(|u| near(u.1, *d))
                {
                    continue;
                }
                let mut mine: Vec<f64> = ups
                    .iter()
                    .rev()
                    .take_while(|u| u.0 > now - 1.0 + 1e-9)
                    .filter(|u| near(u.1, *d))
                    .map(|u| u.0)
                    .collect();
                mine.dedup();
                assert!(
                    mine.len() <= max,
                    "{what} n {n} max {max}: a spot flashes {} times: {mine:?} {now}",
                    mine.len()
                );
            }
            if rng.f() < 0.002 {
                // Strobe off: dark on this very frame.
                lim.step(t, 0.0, false, 1.0, 1.0);
                lamps.iter_mut().for_each(|l| l.level = 1.0);
                lim.limit_lamps(false, &mut lamps);
                assert!(
                    lamps.iter().all(|l| l.level == 0.0),
                    "{what}: lit with strobe off"
                );
                prev.fill(0.0);
                total = Riser::default();
                strobe = Riser::default();
                each.fill(Riser::default());
            }
        }
        (ups.len(), flashes.len())
    }

    #[test]
    fn no_lamp_request_can_break_the_flash_limits() {
        for foe in [
            Foe::Full,
            Foe::Noise,
            Foe::Chase,
            Foe::PoliteChase,
            Foe::Creep,
            Foe::Colour,
            Foe::Mixed,
        ] {
            for seed in 1..=6 {
                for (n, deg) in [(1, 0.0), (4, 17.0), (12, 6.0)] {
                    for max in [1.0, 2.0, 3.0] {
                        let c = FlashConfig {
                            max_per_second: max,
                            ..cfg()
                        };
                        attack(&c, foe, n, deg, seed * 7919);
                    }
                }
            }
        }
        // And the attack is not empty.
        let (ups, flashes) = attack(&cfg(), Foe::PoliteChase, 4, 17.0, 5);
        assert!(ups > 100 && flashes > 100, "{ups} steps, {flashes} flashes");
    }

    /// One frame of a limiter with lamps at `levels`.
    fn frame(lim: &mut FlashLimiter, dt: f32, ask: bool, levels: &[f32]) -> (bool, Vec<f32>) {
        let t = lim.mono + f64::from(dt);
        lim.step(t, dt, true, 1.0, 1.0);
        if ask {
            assert!(lim.permit_blinder(true));
        }
        let mut lamps: Vec<Lamp> = levels
            .iter()
            .zip(row(levels.len(), 17.0))
            .map(|(&level, dir)| Lamp {
                level,
                luma: 0.8,
                dir,
            })
            .collect();
        let ok = lim.limit_lamps(true, &mut lamps);
        (ok, lamps.iter().map(|l| l.level).collect())
    }

    #[test]
    fn a_hand_over_needs_a_steady_total() {
        let dt = 1.0 / 60.0;
        let start = || {
            let mut lim = FlashLimiter::new(&cfg(), 0.09);
            // No permit, no light.
            assert_eq!(
                frame(&mut lim, dt, false, &[0.8, 0.0, 0.0, 0.0]).1,
                [0.0; 4]
            );
            let (ok, l) = frame(&mut lim, dt, true, &[0.8, 0.0, 0.0, 0.0]);
            assert!(ok && l == [0.8, 0.0, 0.0, 0.0]);
            lim
        };
        // The same light on the next lamp: fine, and no onset is spent.
        let mut lim = start();
        let (ok, l) = frame(&mut lim, dt, false, &[0.0, 0.8, 0.0, 0.0]);
        assert!(ok && l == [0.0, 0.8, 0.0, 0.0]);
        assert_eq!(lim.onsets_in_window(lim.mono), 1);
        // 30 % brighter, or 30 % darker: not a hand-over.
        for to in [[0.0, 0.8, 0.24, 0.0], [0.0, 0.56, 0.0, 0.0]] {
            let (ok, l) = frame(&mut start(), dt, false, &to);
            assert!(!ok && l == [0.0; 4], "{to:?}: {l:?}");
        }
        // The old lamp still decaying counts: up on the next while it is at 60 % is too much light.
        let (ok, l) = frame(&mut start(), dt, false, &[0.48, 0.8, 0.0, 0.0]);
        assert!(!ok && l == [0.48, 0.0, 0.0, 0.0]);
        // Each lamp has its own window: back and forth between two lamps runs dry.
        let mut lim = start();
        let mut steps = 0;
        for i in 0..50 {
            let to = if i % 2 == 0 {
                [0.0, 0.8, 0.0, 0.0]
            } else {
                [0.8, 0.0, 0.0, 0.0]
            };
            if !frame(&mut lim, dt, false, &to).0 {
                break;
            }
            steps += 1;
        }
        // Two onsets each (the first lamp's first is the start): the third is kept for a drop.
        assert_eq!(steps, 3);
    }

    #[test]
    fn a_rebuilt_rig_keeps_each_spots_history_and_a_drop_finds_room() {
        let dt = 1.0 / 60.0;
        let mut lim = FlashLimiter::new(&cfg(), 0.09);
        frame(&mut lim, dt, true, &[0.8, 0.0]);
        for to in [[0.0, 0.8], [0.8, 0.0], [0.0, 0.8]] {
            assert!(frame(&mut lim, dt, false, &to).0);
        }
        let dirs = row(2, 17.0);
        lim.step(lim.mono + 0.01, 0.01, true, 1.0, 1.0);
        assert_eq!(lim.chase_room(true, &dirs), [false, false]);
        // Other lamps, a reload, back to the same places: still no room.
        let mut other = [Lamp {
            level: 0.0,
            luma: 1.0,
            dir: [0.0, 1.0, 0.0],
        }];
        lim.limit_lamps(true, &mut other);
        lim.set_config(&cfg(), 0.09);
        assert_eq!(lim.chase_room(true, &dirs), [false, false]);
        // After all that one onset is left in the shared window and at each lamp: the drop's.
        assert!(!lim.permit_blinder_spare(true));
        let (ok, l) = frame(&mut lim, dt, true, &[0.85, 0.85]);
        assert!(ok && l == [0.85, 0.85]);
    }
}
