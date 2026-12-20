//! Phase 14D: photosensitivity guard for the stage light (CLAUDE.md rule 6).
//!
//! The light show is steady light, not a strobe, so it never writes `strobe.level`. But a beam aimed into
//! the camera can light a large share of the screen, and a head sweeping through the eye can do it
//! repeatedly. The renderer measures the stage light it drew (`osc_render::Renderer::stage_luminance`, a few
//! frames late); the app hands that report to [`crate::Director::set_stage_luminance`], and this guard caps
//! `rig.master` so the stage light keeps to the same rules as a flash:
//!
//! - **Brightness** (`[flash] limit_brightness`, on by default): the screen-mean luminance of the stage
//!   light may rise by at most `max_luminance_change` per frame, and while more than
//!   `large_area_fraction` of the screen is bright it may not exceed `max_luminance_change` (the rules of
//!   `osc_render::stage::cap_master`).
//! - **Rate** (always): a *large-area onset* is a report whose bright share crosses above
//!   `large_area_fraction`. At most `max_per_second` start in any rolling second (`limit_rate`), or the
//!   limiter's technical ceiling ([`crate::flash::MAX_TRACKED`] per second) when the user switched the rate
//!   limit off. An onset over the budget is refused: the stage light is held dim enough that it *can't*
//!   cover a large area (mean ≤ [`BRIGHT_LUMA`] × `large_area_fraction`, so by Markov's inequality the bright
//!   share stays below the threshold) until the window frees up.
//!
//! The report lags, so luminance is estimated per unit of `rig.master × scene.master` (the renderer's
//! exposure scales the stage light by the scene master too), using the *smallest* scene master of the
//! frames since the measured one. Both estimates err on the strict side. The guard only ever lowers
//! `master`, never raises it, and is pure: frame `dt`s are its only clock.

use crate::flash::MAX_TRACKED;
use osc_core::config::FlashConfig;

/// A stage-light pixel brighter than this (tone-mapped luminance) counts as "bright" in the report.
/// Must match `osc_render::stage::BRIGHT_LUMA`.
pub const BRIGHT_LUMA: f32 = 0.5;
/// Scene masters remembered (reports older than this are ignored).
const HISTORY: usize = 16;

/// The renderer's measurement of the stage light (mirrors `osc_render::stage::StageLuminance`; the Director
/// can't depend on the renderer).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StageReport {
    /// Screen-mean tone-mapped luminance of the stage light alone. 0..1.
    pub mean: f32,
    /// Share of the screen where the stage light alone is brighter than [`BRIGHT_LUMA`]. 0..1.
    pub bright_area: f32,
    /// `rig.master` of the measured frame.
    pub master: f32,
    /// Frames rendered since the measured one (0 = nothing measured yet).
    pub age: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct StageGuard {
    report: StageReport,
    /// The report changed since the guard last looked at it.
    fresh: bool,
    /// Scene master of the last [`HISTORY`] frames (ring, indexed by `frame`).
    masters: [f32; HISTORY],
    frame: u64,
    /// Luminance per unit of `rig.master × scene.master`, from the latest usable report.
    per_unit: f32,
    /// The largest recent `per_unit` (decays over ~1 s): a refused onset is held dim against it.
    per_unit_peak: f32,
    large_prev: bool,
    /// Monotonic clock (sum of frame dts) for the rolling onset window.
    mono: f64,
    onsets: [f64; MAX_TRACKED],
    onset_next: usize,
    /// Until this `mono` time the stage light is held below large-area brightness (a refused onset).
    dim_until: f64,
}

impl Default for StageGuard {
    fn default() -> Self {
        StageGuard {
            report: StageReport::default(),
            fresh: false,
            masters: [1.0; HISTORY],
            frame: 0,
            per_unit: 0.0,
            per_unit_peak: 0.0,
            large_prev: false,
            mono: 0.0,
            onsets: [f64::NEG_INFINITY; MAX_TRACKED],
            onset_next: 0,
            dim_until: f64::NEG_INFINITY,
        }
    }
}

fn unit(x: f32) -> Option<f32> {
    x.is_finite().then_some(x.clamp(0.0, 1.0))
}

impl StageGuard {
    pub fn set_report(&mut self, r: StageReport) {
        let clean = StageReport {
            mean: unit(r.mean).unwrap_or(1.0),
            bright_area: unit(r.bright_area).unwrap_or(1.0),
            master: if r.master.is_finite() {
                r.master.max(0.0)
            } else {
                0.0
            },
            age: r.age,
        };
        // A new measurement: its values differ, or its age went down.
        if clean.age > 0
            && (clean.age < self.report.age
                || clean.mean != self.report.mean
                || clean.bright_area != self.report.bright_area
                || clean.master != self.report.master
                || self.report.age == 0)
        {
            self.fresh = true;
        }
        self.report = clean;
    }

    /// The largest `rig.master` allowed this frame (≤ `requested`). `scene_master` is this frame's
    /// `SceneParams::master`; `drawn` is whether the stage pass draws this rig at all.
    pub fn cap(
        &mut self,
        requested: f32,
        scene_master: f32,
        cfg: &FlashConfig,
        dt: f32,
        drawn: bool,
    ) -> f32 {
        let requested = if requested.is_finite() {
            requested.max(0.0)
        } else {
            0.0
        };
        self.mono += f64::from(dt.max(0.0));
        let scene_now = if scene_master.is_finite() {
            scene_master.max(0.0)
        } else {
            1.0
        };
        self.per_unit_peak *= (-dt.max(0.0)).exp();
        let out = if drawn {
            self.limit(requested, scene_now, cfg)
        } else {
            self.fresh = false;
            self.large_prev = false;
            requested
        };
        self.masters[(self.frame % HISTORY as u64) as usize] = scene_now;
        self.frame += 1;
        out
    }

    fn limit(&mut self, requested: f32, scene_now: f32, cfg: &FlashConfig) -> f32 {
        // Sanitised like the FlashLimiter: NaN means the strictest value.
        let large_frac = unit(cfg.large_area_fraction).unwrap_or(0.0);
        let step = unit(cfg.max_luminance_change).unwrap_or(0.0);
        let r = self.report;
        let usable = r.age > 0 && (r.age as usize) < HISTORY && r.master > 1e-4;
        if usable {
            // The smallest scene master since the measured frame: the largest luminance per unit.
            // (No history yet on the first frame: this frame's master stands in.)
            let back = u64::from(r.age).min(self.frame);
            let scene_then = (1..=back)
                .map(|k| self.masters[((self.frame - k) % HISTORY as u64) as usize])
                .fold(scene_now, f32::min)
                .max(1e-3);
            self.per_unit = r.mean / (r.master * scene_then);
            self.per_unit_peak = self.per_unit_peak.max(self.per_unit);
        }
        if usable && self.fresh {
            self.fresh = false;
            let large = r.bright_area > large_frac;
            if large && !self.large_prev {
                let allowed = if cfg.limit_rate && cfg.max_per_second.is_finite() {
                    (cfg.max_per_second.max(0.0).floor() as usize).min(MAX_TRACKED)
                } else {
                    MAX_TRACKED
                };
                let since = self.mono - 1.0;
                let recent = self.onsets.iter().filter(|&&t| t > since).count();
                if recent < allowed {
                    self.onsets[self.onset_next] = self.mono;
                    self.onset_next = (self.onset_next + 1) % MAX_TRACKED;
                } else {
                    // Refused: hold it dim until the oldest onset in the window expires.
                    let oldest = self
                        .onsets
                        .iter()
                        .copied()
                        .filter(|&t| t > since)
                        .fold(f64::INFINITY, f64::min);
                    let until = if oldest.is_finite() {
                        oldest + 1.0
                    } else {
                        self.mono + 1.0
                    };
                    self.dim_until = self.dim_until.max(until);
                }
            }
            self.large_prev = large;
        }
        // Luminance per unit of rig.master this frame.
        let k = self.per_unit * scene_now;
        let mut lim = f32::INFINITY;
        if cfg.limit_brightness && usable && k > 1e-6 {
            let mut lim_mean = r.mean + step;
            if r.bright_area > large_frac {
                lim_mean = lim_mean.min(step);
            }
            lim = lim_mean / k;
        }
        let k_peak = self.per_unit_peak * scene_now;
        if self.mono < self.dim_until && k_peak > 1e-6 {
            lim = lim.min(0.9 * BRIGHT_LUMA * large_frac / k_peak);
        }
        requested.min(lim)
    }
}
