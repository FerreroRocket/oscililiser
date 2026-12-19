//! The one `FlashLimiter` (CLAUDE.md rule 6): every strobe and full-screen flash passes through here.
//!
//! Guarantees, for any sequence of requests, frame times and frame rates:
//! 1. **Off means off.** With strobes disabled (config or runtime toggle) the output is exactly 0.
//! 2. **Rate.** In any rolling 1 s window at most `floor(max_per_second)` flashes start. A flash "starts"
//!    whenever the output level rises; every rise is counted, so retriggering a decaying flash counts too.
//! 3. **Level.** The output never exceeds `max_level`.
//! 4. **Large-area luminance.** When the flash covers more than `large_area_fraction` of the screen, the
//!    mean-luminance contribution `level × area × luma(colour)` never exceeds `max_luminance_change`.
//! 5. **Frame-to-frame change.** The mean-luminance contribution changes by at most
//!    `max_luminance_change` between consecutive frames, in either direction (except an immediate 0
//!    when strobes are switched off).
//!
//! Requests can only *ask* for a flash; the limiter decides. Nothing else in the Director writes
//! `SceneParams::strobe.level`.

use osc_core::config::FlashConfig;

/// Most flash onsets remembered for the rolling-window check. Caps `max_per_second` at this value.
const MAX_TRACKED: usize = 32;
/// Most pending (scheduled, not yet due) requests. Extra requests are dropped.
const MAX_PENDING: usize = 8;
/// Below this the output is treated as dark.
const DARK: f32 = 1e-3;

/// A request for a flash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlashRequest {
    /// Stream time at which the flash should start. Seconds; may be in the future (a predicted beat).
    pub at: f64,
    /// Requested peak level. 0..1 (clamped).
    pub level: f32,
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
    /// The output rose last frame (a flash still ramping up under the slew limit).
    rising: bool,
    onsets: [f64; MAX_TRACKED],
    onset_count: usize,
    onset_next: usize,
    pending: [Option<FlashRequest>; MAX_PENDING],
    last_time: Option<f64>,
}

impl FlashLimiter {
    /// A limiter with the given safety config. `decay_s` is the flash's exponential decay time constant.
    pub fn new(cfg: &FlashConfig, decay_s: f32) -> FlashLimiter {
        FlashLimiter {
            cfg: cfg.clone(),
            decay_s: decay_s.max(0.005),
            env: 0.0,
            out: 0.0,
            rising: false,
            onsets: [f64::NEG_INFINITY; MAX_TRACKED],
            onset_count: 0,
            onset_next: 0,
            pending: [None; MAX_PENDING],
            last_time: None,
        }
    }

    /// Replace the config (hot reload). Keeps the onset history, so a reload can't reset the rate window.
    pub fn set_config(&mut self, cfg: &FlashConfig, decay_s: f32) {
        self.cfg = cfg.clone();
        self.decay_s = decay_s.max(0.005);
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
        let m = self.cfg.max_per_second;
        if m.is_finite() && m > 0.0 {
            (m.floor() as usize).min(MAX_TRACKED)
        } else {
            0
        }
    }

    fn onsets_in_window(&self, time: f64) -> usize {
        self.onsets[..self.onset_count]
            .iter()
            .filter(|&&t| t > time - 1.0 && t <= time)
            .count()
    }

    fn record_onset(&mut self, time: f64) {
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
        // Time went backwards (seek / restart): forget everything, including the rate window,
        // but never let that produce a flash this frame (output starts from 0 again).
        if self.last_time.is_some_and(|t| time < t) || !time.is_finite() {
            *self = FlashLimiter::new(&self.cfg, self.decay_s);
        }
        self.last_time = Some(time);

        let enabled = enabled && self.cfg.strobe_enabled;
        if !enabled {
            self.env = 0.0;
            self.out = 0.0;
            self.rising = false;
            self.pending = [None; MAX_PENDING];
            return 0.0;
        }

        let dt = if dt.is_finite() {
            dt.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.env *= (-dt / self.decay_s).exp();

        // Due requests: the strongest one may raise the envelope, if the rate window allows.
        let mut due = 0.0f32;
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

        // Limits on what may be shown.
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
        let max_change = self.cfg.max_luminance_change.clamp(0.0, 1.0);
        let mut cap = self.cfg.max_level.clamp(0.0, 1.0);
        if area > self.cfg.large_area_fraction {
            cap = cap.min(max_change / lum_per_level);
        }
        let max_step = max_change / lum_per_level;

        // A new rise of the output is a flash onset. Allow it only with room in the rolling window.
        // A rise already in progress (slew-limited over a few frames) is the same flash.
        let wanted = self.env.max(due).min(cap);
        let mut next = wanted;
        if wanted > self.out + DARK {
            if self.rising {
                self.env = self.env.max(due);
            } else if self.onsets_in_window(time) < self.max_onsets() {
                self.record_onset(time);
                self.env = self.env.max(due);
            } else {
                // No room: no rise. Keep decaying from where we are.
                next = self.env.min(self.out).min(cap);
            }
        }
        // Frame-to-frame luminance slew, both directions.
        next = next
            .clamp(self.out - max_step, self.out + max_step)
            .clamp(0.0, cap);
        if next < DARK {
            next = 0.0;
        }
        self.rising = next > self.out + DARK;
        self.out = next;
        self.out
    }

    /// Last output level.
    pub fn level(&self) -> f32 {
        self.out
    }
}

/// Relative luminance of a linear RGB colour (Rec. 709 weights).
pub fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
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
        let max_onsets = cfg.max_per_second.floor() as usize;
        for i in 0..n {
            let t = i as f64 * dt as f64;
            if rng.f() < p {
                lim.request(FlashRequest {
                    at: t + (rng.f() as f64) * 0.05,
                    level: rng.f() * 1.5,
                });
            }
            let out = lim.step(t, dt, true, area, luma);
            assert!(out >= 0.0 && out <= cfg.max_level + 1e-6, "level {out}");
            if area > cfg.large_area_fraction {
                assert!(out * area * luma.max(0.05) <= cfg.max_luminance_change + 1e-5);
            }
            assert!(
                (out - prev).abs() * area * luma.max(0.05) <= cfg.max_luminance_change + 1e-5,
                "frame-to-frame jump {prev} -> {out}"
            );
            // count only the start of each rising run
            let rising = out > prev + DARK;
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
    fn seeking_backwards_does_not_flash() {
        let mut lim = FlashLimiter::new(&cfg(), 0.08);
        lim.request(FlashRequest {
            at: 5.0,
            level: 1.0,
        });
        assert!(lim.step(5.0, 0.01, true, 0.1, 1.0) > 0.0);
        assert_eq!(lim.step(1.0, 0.01, true, 0.1, 1.0), 0.0);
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
}
