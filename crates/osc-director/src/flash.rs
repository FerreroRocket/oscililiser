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
//! Requests can only *ask* for a flash; the limiter decides. Nothing else in the Director writes
//! `SceneParams::strobe.level`.

use osc_core::config::FlashConfig;

/// Most flash onsets remembered for the rolling-window check. Caps `max_per_second` at this value, and
/// is the technical ceiling (onsets per rolling second) when the rate limit is switched off.
pub const MAX_TRACKED: usize = 32;
/// Most pending (scheduled, not yet due) requests. Extra requests are dropped.
const MAX_PENDING: usize = 8;
/// Below this the output level is treated as dark.
const DARK: f32 = 1e-3;
/// A luminance-contribution rise smaller than this isn't a new flash (a ramp, not a flash).
const DARK_LUM: f32 = 1e-3;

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
            } else if self.onsets_in_window(self.mono) < self.max_onsets() {
                self.record_onset(self.mono);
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
            true
        } else {
            false
        }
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
}
