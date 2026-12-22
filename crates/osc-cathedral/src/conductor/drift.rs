//! Music that never drops still opens up: now and then, gently, on a phrase. A slow opening of the stone
//! and a slow neon dissolve take turns. No blast, no flash.

use super::anim::hash;
use super::tune::*;

/// What the gentle score asks for on a downbeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gentle {
    /// The vault lifts and the walls part, over this many bars.
    Open { bars: u32 },
    /// The hovering stones take or leave a calm shape.
    Shape,
    /// Home again, landing on a downbeat this many bars on.
    Close { bars: u32 },
    /// The neon skeleton dissolves in over this many bars.
    NeonOn { bars: u32 },
    /// The stone flows back.
    NeonOff { bars: u32 },
}

#[derive(Debug, Clone, Copy)]
struct Act {
    neon: bool,
    from: u32,
    rise: u32,
    stay: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Drift {
    /// Bar and time of the last big event.
    bar: u32,
    time: f64,
    /// Gentle events so far.
    n: u32,
    act: Option<Act>,
}

impl Drift {
    pub fn active(&self) -> bool {
        self.act.is_some()
    }

    /// Something big happened (or is happening): wait again. True if an event of our own was cut short.
    pub fn interrupt(&mut self, bar: u32, time: f64) -> bool {
        (self.bar, self.time) = (bar, time);
        self.act.take().is_some()
    }

    /// Each downbeat of eligible music. `phrase` = a phrase starts here; `open` and `neon` are the shares
    /// the settings allow (0 = never).
    #[allow(clippy::too_many_arguments)]
    pub fn downbeat(
        &mut self,
        bar: u32,
        time: f64,
        phrase: bool,
        locked: bool,
        open: f32,
        neon: f32,
        majesty: f32,
    ) -> Option<Gentle> {
        if let Some(a) = self.act {
            let k = bar.saturating_sub(a.from);
            return if k >= a.rise + a.stay {
                self.act = None;
                // The wait is counted from where the stone is whole again.
                self.bar = bar + DRIFT_FALL_BARS;
                self.time = time;
                Some(if a.neon {
                    Gentle::NeonOff {
                        bars: DRIFT_FALL_BARS,
                    }
                } else {
                    Gentle::Close {
                        bars: DRIFT_FALL_BARS,
                    }
                })
            } else {
                (!a.neon && k >= a.rise && (k - a.rise) % 4 == 0).then_some(Gentle::Shape)
            };
        }
        let gap = DRIFT_GAP_BARS.0 + hash(self.n, 71) * (DRIFT_GAP_BARS.1 - DRIFT_GAP_BARS.0);
        let stretch = 0.5 + 0.5 * majesty;
        let due = if locked {
            bar.saturating_sub(self.bar) as f32 >= gap * stretch
        } else {
            time - self.time >= f64::from(DRIFT_GAP_S * stretch)
        };
        if !(due && phrase && (open > 0.0 || neon > 0.0)) {
            return None;
        }
        // They take turns, when both are allowed.
        let use_neon = neon > 0.0 && (open <= 0.0 || self.n % 2 == 1);
        let rise = if use_neon || hash(self.n, 73) < 0.5 {
            4
        } else {
            8
        };
        let stay = 8 + 4 * (hash(self.n, 79) * 2.0) as u32;
        self.n = self.n.wrapping_add(1);
        self.act = Some(Act {
            neon: use_neon,
            from: bar,
            rise,
            stay,
        });
        Some(if use_neon {
            Gentle::NeonOn { bars: rise }
        } else {
            Gentle::Open { bars: rise }
        })
    }
}
