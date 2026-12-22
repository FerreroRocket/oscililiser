//! The tour: a handful of slow camera shots, chosen to suit the moment.

use osc_core::cathedral::{CathedralState, Zone};

type V3 = [f32; 3];

/// Eye and aim points, and how long the shot takes (s).
struct Shot {
    path: &'static [(V3, V3)],
    secs: f32,
}

const NAVE: usize = 0;
const CRANE: usize = 1;
const WIDE: usize = 5;

const SHOTS: [Shot; 7] = [
    // A slow walk down the nave.
    Shot {
        path: &[
            ([0.0, 1.7, -3.0], [0.0, 10.0, -60.0]),
            ([1.2, 1.9, -15.0], [-3.0, 15.0, -62.0]),
            ([-1.2, 2.2, -27.0], [3.0, 11.0, -66.0]),
            ([0.0, 2.8, -38.0], [0.0, 7.0, -68.0]),
        ],
        secs: 32.0,
    },
    // Craning up into the vault, beside the chandelier.
    Shot {
        path: &[
            ([2.6, 1.8, -26.0], [0.0, 7.0, -60.0]),
            ([3.0, 7.0, -29.0], [0.0, 18.0, -55.0]),
            ([2.9, 15.0, -33.0], [0.0, 26.0, -54.0]),
            ([2.0, 22.0, -36.0], [0.0, 23.0, -66.0]),
        ],
        secs: 26.0,
    },
    // Along the triforium.
    Shot {
        path: &[
            ([-4.5, 13.4, -6.0], [6.0, 12.0, -22.0]),
            ([-4.6, 13.6, -17.0], [7.0, 13.0, -32.0]),
            ([-4.3, 13.2, -28.0], [6.0, 11.0, -45.0]),
            ([-3.0, 12.4, -38.0], [2.0, 8.0, -66.0]),
        ],
        secs: 28.0,
    },
    // Around the crossing.
    Shot {
        path: &[
            ([0.0, 5.0, -43.0], [-6.0, 11.0, -56.0]),
            ([-5.0, 7.0, -48.5], [8.0, 13.0, -49.0]),
            ([0.0, 9.0, -53.5], [3.0, 14.0, -35.0]),
            ([5.0, 11.0, -48.5], [-10.0, 10.0, -44.0]),
            ([0.0, 12.0, -43.0], [0.0, 9.0, -66.0]),
        ],
        secs: 34.0,
    },
    // Low past the altar.
    Shot {
        path: &[
            ([-3.8, 1.9, -51.0], [0.5, 5.0, -66.0]),
            ([-4.2, 2.1, -59.0], [0.0, 7.0, -67.0]),
            ([-4.4, 3.0, -65.5], [1.0, 9.0, -70.0]),
            ([-3.4, 4.5, -71.0], [1.0, 8.0, -55.0]),
        ],
        secs: 26.0,
    },
    // Out through the vault and round: only when the building is open.
    Shot {
        path: &[
            ([0.0, 6.0, -18.0], [0.0, 14.0, -50.0]),
            // Between the ribs, should they still stand.
            ([3.2, 24.0, -24.5], [0.0, 14.0, -55.0]),
            ([14.0, 46.0, -4.0], [0.0, 12.0, -45.0]),
            ([-12.0, 52.0, 14.0], [0.0, 10.0, -42.0]),
            ([-26.0, 38.0, -18.0], [0.0, 10.0, -44.0]),
            ([-3.2, 26.0, -31.5], [0.0, 10.0, -60.0]),
        ],
        secs: 40.0,
    },
    // Looking back at the rose window.
    Shot {
        path: &[
            ([0.0, 2.0, -41.0], [0.0, 15.0, 0.0]),
            ([1.8, 3.5, -33.0], [-1.0, 18.0, 0.0]),
            ([-1.8, 5.5, -25.0], [1.0, 19.0, 0.0]),
            ([0.0, 8.0, -18.0], [0.0, 17.0, 0.0]),
        ],
        secs: 24.0,
    },
];

fn spline(p: [V3; 4], t: f32) -> V3 {
    let (t2, t3) = (t * t, t * t * t);
    std::array::from_fn(|i| {
        let [a, b, c, d] = p.map(|v| v[i]);
        0.5 * (2.0 * b
            + (c - a) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
            + (3.0 * b - a - 3.0 * c + d) * t3)
    })
}

/// How far the building is open: 0 whole .. 1.
fn openness(show: &CathedralState) -> f32 {
    let walls = show
        .broken
        .zones
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != Zone::Floor as usize)
        .map(|(_, z)| z.out.max(z.fall))
        .fold(0.0, f32::max);
    walls.max(show.skeleton)
}

#[derive(Debug, Clone, Default)]
pub struct Tour {
    shot: usize,
    last: usize,
    /// 0..1 along the shot.
    u: f32,
    age: f32,
    n: u32,
    was_open: bool,
}

impl Tour {
    pub fn restart(&mut self) {
        (self.shot, self.u, self.age) = (NAVE, 0.0, 0.0);
    }

    /// Move on. True when a new shot has begun.
    pub fn advance(&mut self, show: &CathedralState, dt: f32) -> bool {
        let energy = show.world.energy.clamp(0.0, 1.0);
        let energy = if energy.is_finite() { energy } else { 0.0 };
        self.u += dt * (0.85 + 0.35 * energy) / SHOTS[self.shot].secs;
        self.age += dt;
        let open = openness(show) > 0.35;
        let opened = open && !self.was_open && self.age > 5.0;
        // The church is closing: don't stay out on its roof.
        let shut_out = self.shot == WIDE && !open;
        if open || openness(show) < 0.1 {
            self.was_open = open;
        }
        if self.u < 1.0 && !opened && !shut_out {
            return false;
        }
        // Weights: nave, crane, triforium, crossing, altar, wide, rose.
        let mut w: [f32; 7] = if open {
            [0.5, 1.5, 0.0, 1.5, 0.0, 4.0, 0.0]
        } else {
            [2.0, 1.5, 1.5, 1.5, 1.5, 0.0, 1.0]
        };
        // Out through the roof only when the stone is really gone, not merely lifted.
        if openness(show) <= 0.6 {
            w[WIDE] = 0.0;
        }
        w[self.shot] = 0.0;
        w[self.last] *= 0.3;
        self.n = self.n.wrapping_add(1);
        let h = self
            .n
            .wrapping_mul(0x9E37_79B1)
            .rotate_left(13)
            .wrapping_mul(0x85EB_CA6B);
        let mut left = (h >> 8) as f32 / (1u32 << 24) as f32 * w.iter().sum::<f32>();
        let mut next = CRANE;
        for (i, &x) in w.iter().enumerate() {
            if x > 0.0 {
                next = i;
                left -= x;
                if left <= 0.0 {
                    break;
                }
            }
        }
        (self.last, self.shot, self.u, self.age) = (self.shot, next, 0.0, 0.0);
        true
    }

    /// Eye and aim now.
    pub fn pose(&self) -> (V3, V3) {
        let path = SHOTS[self.shot].path;
        let n = path.len() - 1;
        let x = self.u.clamp(0.0, 1.0) * n as f32;
        let i = (x as usize).min(n - 1);
        let at = |k: usize| path[k.min(n)];
        let p = [at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2)];
        let t = x - i as f32;
        (spline(p.map(|v| v.0), t), spline(p.map(|v| v.1), t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan;

    #[test]
    fn indoor_shots_stay_between_the_piers() {
        for shot in (0..SHOTS.len()).filter(|&s| s != WIDE) {
            let mut tour = Tour {
                shot,
                ..Tour::default()
            };
            for i in 0..=400 {
                tour.u = i as f32 / 400.0;
                let (p, look) = tour.pose();
                // Inside the nave, choir or apse, a metre or more clear of the pier line.
                assert!(p[0].abs() < plan::NAVE_HALF - 1.4, "{shot}: {p:?}");
                assert!(p[1] > 1.4 && p[1] < plan::CROWN - 4.0, "{shot}: {p:?}");
                assert!(p[2] < -1.0, "{shot}: {p:?}");
                if p[2] < plan::APSE_Z {
                    let r = p[0].hypot(p[2] - plan::APSE_Z);
                    assert!(r < plan::APSE_R - 1.2, "{shot}: {p:?}");
                }
                // Clear of the altar's canopy.
                assert!(p[0].hypot(p[2] - plan::ALTAR_Z) > 2.5, "{shot}: {p:?}");
                let d: f32 = (0..3).map(|k| (look[k] - p[k]).powi(2)).sum();
                assert!(d > 16.0, "{shot} has nothing to look at: {p:?}");
            }
        }
    }
}
