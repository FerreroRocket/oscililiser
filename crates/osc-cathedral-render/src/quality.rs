//! Quality tiers and the resolution that adapts to the frame rate.

use osc_core::config::{CathedralLook, ShowQuality};

/// What a tier costs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tier {
    /// 0 low, 1 medium, 2 high.
    pub detail: u32,
    /// Samples per pixel of the main view.
    pub samples: u32,
    /// Shadow map edge. Pixels.
    pub shadow: u32,
    /// Real reflections in the floor.
    pub mirror: bool,
    /// Steps through the haze.
    pub haze_steps: u32,
    /// Farther stones are simplified. Metres.
    pub lod_dist: f32,
    /// Rays per light probe and frame (new look only).
    pub rays: u32,
    /// Chunks of stone and puffs of dust in the air at most (new look only).
    pub bits: [usize; 2],
    /// Bounced light, soft shadows, scanned materials (`cathedral.look`).
    pub new_look: bool,
}

const LOW: Tier = Tier {
    detail: 0,
    samples: 1,
    shadow: 1024,
    mirror: false,
    haze_steps: 10,
    lod_dist: 9.0,
    rays: 4,
    bits: [1500, 120],
    new_look: false,
};
const MEDIUM: Tier = Tier {
    detail: 1,
    samples: 4,
    shadow: 1536,
    mirror: true,
    haze_steps: 14,
    lod_dist: 18.0,
    rays: 8,
    bits: [3500, 220],
    new_look: false,
};
const HIGH: Tier = Tier {
    detail: 2,
    samples: 4,
    shadow: 2048,
    mirror: true,
    haze_steps: 20,
    lod_dist: 34.0,
    rays: 12,
    bits: [6000, 340],
    new_look: false,
};

impl Tier {
    /// Its name as in the settings.
    pub fn name(&self) -> &'static str {
        ["low", "medium", "high"][self.detail.min(2) as usize]
    }

    /// The same tier for a look. The new one has finer shadow maps and haze.
    pub fn with_look(self, look: CathedralLook) -> Tier {
        if look == CathedralLook::Classic {
            return self;
        }
        Tier {
            shadow: self.shadow * 3 / 2,
            haze_steps: self.haze_steps * 3 / 2,
            new_look: true,
            ..self
        }
    }

    /// The tier for a setting; `Auto` looks at the adapter.
    pub fn pick(q: ShowQuality, adapter: &wgpu::AdapterInfo) -> Tier {
        match q {
            ShowQuality::Low => LOW,
            ShowQuality::Medium => MEDIUM,
            ShowQuality::High => HIGH,
            ShowQuality::Auto => {
                let name = adapter.name.to_lowercase();
                let entry = ["mx1", "mx2", "mx3", "mx4", "gtx 10", "gtx 9", "arc a3"];
                match adapter.device_type {
                    wgpu::DeviceType::DiscreteGpu if entry.iter().any(|e| name.contains(e)) => {
                        MEDIUM
                    }
                    wgpu::DeviceType::DiscreteGpu => HIGH,
                    // GL and some virtual adapters don't say what they are.
                    _ if name.contains("rtx") || name.contains("radeon rx") => HIGH,
                    _ if name.contains("iris xe")
                        || name.contains("80m")
                        || name.contains("90m") =>
                    {
                        MEDIUM
                    }
                    _ => LOW,
                }
            }
        }
    }
}

/// Chooses the internal resolution so that frames arrive in time.
///
/// Frame times under vsync are quantised, so a fast GPU never *looks* faster than the display. Going up is
/// therefore a trial: if the frame rate breaks within a few seconds, step back and wait twice as long
/// before the next trial.
#[derive(Debug, Clone)]
pub struct Governor {
    step: usize,
    sum: f32,
    slow: u32,
    n: u32,
    good: f32,
    wait: f32,
    trial: Option<f32>,
}

const SCALES: [f32; 6] = [1.0, 0.9, 0.8, 0.7, 0.6, 0.5];
/// Frames per decision.
const WINDOW: u32 = 45;
const FIRST_WAIT: f32 = 8.0;

impl Default for Governor {
    fn default() -> Self {
        Governor {
            step: 0,
            sum: 0.0,
            slow: 0,
            n: 0,
            good: 0.0,
            wait: FIRST_WAIT,
            trial: None,
        }
    }
}

impl Governor {
    /// Internal resolution / output resolution.
    pub fn scale(&self) -> f32 {
        SCALES[self.step]
    }

    /// Feed one frame's duration. Returns the new scale when it changes.
    pub fn report(&mut self, seconds: f32, target_fps: f32) -> Option<f32> {
        if target_fps <= 0.0 {
            let changed = self.step != 0;
            *self = Governor::default();
            return changed.then_some(1.0);
        }
        // Hitches (loading, dragging the window) say nothing about the GPU.
        if !seconds.is_finite() || seconds <= 0.0 || seconds > 0.25 {
            return None;
        }
        let budget = 1.0 / target_fps;
        self.sum += seconds;
        self.slow += u32::from(seconds > budget * 1.25);
        self.n += 1;
        if self.n < WINDOW {
            return None;
        }
        let mean = self.sum / self.n as f32;
        let late = self.slow * 5 > self.n;
        let elapsed = self.sum;
        (self.sum, self.slow, self.n) = (0.0, 0, 0);
        if (mean > budget * 1.08 || late) && self.step + 1 < SCALES.len() {
            if self.trial.take().is_some() {
                self.wait = (self.wait * 2.0).min(240.0);
                self.step += 1;
            } else {
                // Cost goes with the area: jump straight to a scale that should fit.
                let want = self.scale() * (budget / mean).sqrt().clamp(0.6, 0.97);
                while self.step + 1 < SCALES.len() && self.scale() > want {
                    self.step += 1;
                }
            }
            self.good = 0.0;
            return Some(self.scale());
        }
        if mean > budget * 1.08 {
            return None; // already at the bottom
        }
        self.good += elapsed;
        if let Some(t) = &mut self.trial {
            *t += elapsed;
            if *t > 4.0 {
                self.trial = None;
            }
            return None;
        }
        if self.step > 0 && self.good > self.wait {
            self.step -= 1;
            self.good = 0.0;
            self.trial = Some(0.0);
            return Some(self.scale());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simulate a GPU that needs `full` seconds at full resolution behind a 60 Hz vsync.
    fn run(full: f32, seconds: f32, vsync: bool) -> (f32, u32, f32) {
        let mut g = Governor::default();
        let (mut t, mut changes, mut late) = (0.0, 0, 0.0);
        while t < seconds {
            let gpu = full * (0.25 + 0.75 * g.scale() * g.scale());
            let frame = if vsync {
                (gpu * 60.0).ceil().max(1.0) / 60.0
            } else {
                gpu
            };
            t += frame;
            if t > 10.0 && frame > 1.05 / 60.0 {
                late += frame;
            }
            changes += u32::from(g.report(frame, 60.0).is_some());
        }
        (g.scale(), changes, late / seconds)
    }

    #[test]
    fn a_fast_gpu_stays_at_full_resolution() {
        assert_eq!(run(0.010, 60.0, true), (1.0, 0, 0.0));
    }

    #[test]
    fn a_slow_gpu_settles_without_hunting() {
        for vsync in [true, false] {
            let (scale, changes, late) = run(0.022, 600.0, vsync);
            assert!((0.5..0.9).contains(&scale), "{scale}");
            assert!(changes < 20, "{changes} changes in ten minutes");
            assert!(late < 0.03, "{late} of the time too slow");
        }
    }

    #[test]
    fn it_recovers_after_a_heavy_passage() {
        let mut g = Governor::default();
        for _ in 0..200 {
            g.report(0.03, 60.0);
        }
        assert!(g.scale() < 0.8);
        for _ in 0..60 * 120 {
            g.report(1.0 / 60.0, 60.0);
        }
        assert_eq!(g.scale(), 1.0);
        g.report(0.2, 0.0);
        assert_eq!(g.scale(), 1.0);
    }
}
