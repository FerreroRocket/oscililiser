//! What the show is doing: the look, the projection skin, the colour theme and the world outside.

use super::anim::{Ease, Tween, approach, hash, mix, pick};
use super::ear::Ear;
use super::theme::{Colors, THEMES, mood};
use super::tune::PHRASE_BARS;
use osc_core::Section;
use osc_core::cathedral::{Skin, SkinMix, World, WorldState};
use osc_core::config::{CathedralConfig, CathedralTheme};

/// A way of lighting the church.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Majesty,
    Alcoves,
    Veins,
    Skins,
    Skeleton,
}

impl Look {
    pub fn name(self) -> &'static str {
        match self {
            Look::Majesty => "majesty",
            Look::Alcoves => "alcoves",
            Look::Veins => "veins",
            Look::Skins => "skins",
            Look::Skeleton => "skeleton",
        }
    }
}

/// Every look, in weight order.
pub const LOOKS: [Look; 5] = [
    Look::Majesty,
    Look::Alcoves,
    Look::Veins,
    Look::Skins,
    Look::Skeleton,
];

/// Quiet music: whole architecture.
pub fn calm(ear: &Ear) -> bool {
    ear.silent
        || matches!(
            ear.section,
            Section::Intro | Section::Breakdown | Section::Outro
        )
        || ear.energy < 0.2
}

#[derive(Debug, Clone)]
pub struct Looks {
    pub look: Look,
    previous: Look,
    /// How much of each look is in the picture (sums to about 1).
    pub weights: [f32; 5],
    /// Bar at which the look began.
    since: u32,
    /// Changes so far.
    pub n: u32,
    chosen_at: f64,
    before: (u32, Look, Look, Skin, Skin),
    skin_want: Skin,
    skin_past: Skin,
    skin: SkinMix,
    theme: usize,
    drop_theme: usize,
    colors_from: Colors,
    colors_to: Colors,
    color_mix: Tween,
}

impl Default for Looks {
    fn default() -> Self {
        Looks {
            look: Look::Majesty,
            previous: Look::Majesty,
            weights: [1.0, 0.0, 0.0, 0.0, 0.0],
            since: 0,
            n: 0,
            chosen_at: f64::NEG_INFINITY,
            before: (0, Look::Majesty, Look::Majesty, Skin::Caustics, Skin::None),
            skin_want: Skin::Caustics,
            skin_past: Skin::None,
            skin: SkinMix {
                a: Skin::Caustics,
                b: Skin::Caustics,
                ..SkinMix::default()
            },
            theme: 0,
            drop_theme: THEMES.len(),
            colors_from: THEMES[0].1,
            colors_to: THEMES[0].1,
            color_mix: Tween::at(1.0),
        }
    }
}

impl Looks {
    /// Pick the next look: weighted by the music, not one of the last two.
    pub fn choose(&mut self, ear: &Ear, cfg: &CathedralConfig, bar: u32) {
        // Choosing again within a beat (a section starting on a phrase) replaces the choice, so the
        // show doesn't depend on which the frame saw first.
        if ear.t - self.chosen_at < ear.beats_s(1.0) {
            (
                self.n,
                self.look,
                self.previous,
                self.skin_want,
                self.skin_past,
            ) = self.before;
        }
        self.before = (
            self.n,
            self.look,
            self.previous,
            self.skin_want,
            self.skin_past,
        );
        self.chosen_at = ear.t;
        self.n = self.n.wrapping_add(1);
        self.since = bar;
        let (maj, skel) = (cfg.majesty.max(0.0), cfg.skeleton.max(0.0));
        let quiet = calm(ear);
        // Majesty, alcoves, veins, skins, skeleton.
        let mut w = if quiet {
            [6.0 * maj, 0.0, 0.6, 1.5, 0.35 * skel]
        } else if ear.section == Section::Drop {
            [0.5 * maj, 3.0, 2.6, 2.0, 1.3 * skel]
        } else {
            [1.0 * maj, 3.0, 2.4, 2.4, 1.0 * skel]
        };
        w[self.look as usize] *= if quiet && self.look == Look::Majesty {
            0.6
        } else {
            0.0
        };
        w[self.previous as usize] *= if quiet && self.previous == Look::Majesty {
            1.0
        } else {
            0.25
        };
        let next = if quiet && ear.section == Section::Intro && self.n <= 1 && maj > 0.0 {
            Look::Majesty
        } else if w.iter().sum::<f32>() <= 0.0 {
            Look::Alcoves
        } else {
            LOOKS[pick(&w, hash(self.n, 41))]
        };
        self.previous = self.look;
        self.look = next;
        self.choose_skin(ear);
    }

    /// A projection that suits the sound.
    fn choose_skin(&mut self, ear: &Ear) {
        const SKINS: [Skin; 6] = [
            Skin::Caustics,
            Skin::Glass,
            Skin::Gold,
            Skin::Rings,
            Skin::Circuit,
            Skin::Scope,
        ];
        let voice = ear.vocal.max(ear.lead);
        let mut w = [
            0.3 + 2.0 * ear.flow,
            0.5 + 1.5 * ear.harmony + ear.mid,
            0.3 + 1.6 * ear.bass * (1.0 - ear.jitter),
            0.4 + 1.6 * ear.repetition,
            0.2 + 1.6 * ear.jitter + 1.6 * ear.harsh,
            0.2 + 2.5 * voice,
        ];
        for (w, s) in w.iter_mut().zip(SKINS) {
            if s == self.skin_want {
                *w = 0.0;
            } else if s == self.skin_past {
                *w *= 0.2;
            }
        }
        self.skin_past = self.skin_want;
        self.skin_want = SKINS[pick(&w, hash(self.n, 43))];
    }

    /// Count the phrase from `bar`.
    pub fn count_from(&mut self, bar: u32) {
        self.since = bar;
    }

    /// Change look at phrase boundaries.
    pub fn downbeat(&mut self, ear: &Ear, cfg: &CathedralConfig, bar: u32) -> bool {
        if bar.saturating_sub(self.since) >= PHRASE_BARS {
            self.choose(ear, cfg, bar);
            true
        } else {
            false
        }
    }

    /// New colours for a new section (or the user's theme).
    pub fn choose_theme(&mut self, ear: &Ear, cfg: &CathedralConfig, dur: f64) {
        let want = match cfg.theme {
            CathedralTheme::Auto => {
                let mut w = mood(ear.section, ear.harsh);
                w[self.theme] = 0.0;
                if ear.section == Section::Drop {
                    // Each drop its own colours.
                    if let Some(x) = w.get_mut(self.drop_theme) {
                        *x = 0.0;
                    }
                }
                let i = pick(&w, hash(self.n, 47));
                if ear.section == Section::Drop {
                    self.drop_theme = i;
                }
                i
            }
            t => THEMES.iter().position(|x| x.0 == t).unwrap_or(0),
        };
        if THEMES[want].1 != self.colors_to {
            self.colors_from = self.colors(ear.t);
            self.colors_to = THEMES[want].1;
            self.color_mix = Tween::at(0.0);
            self.color_mix.go(1.0, ear.t, dur, Ease::Smooth);
        }
        self.theme = want;
    }

    pub fn theme(&self) -> CathedralTheme {
        THEMES[self.theme].0
    }

    pub fn rainbow(&self) -> bool {
        THEMES[self.theme].0 == CathedralTheme::Prism
    }

    pub fn colors(&self, t: f64) -> Colors {
        let k = self.color_mix.value(t);
        std::array::from_fn(|i| mix(self.colors_from[i], self.colors_to[i], k))
    }

    pub fn rebase(&mut self, then: f64, now: f64) {
        self.chosen_at = f64::NEG_INFINITY;
        self.color_mix.rebase(then, now);
    }

    /// Cross-fade the looks and skins.
    pub fn update(&mut self, ear: &Ear, look: Look) {
        let tau = if look == Look::Majesty { 0.9 } else { 0.25 };
        for (w, l) in self.weights.iter_mut().zip(LOOKS) {
            approach(w, f32::from(u8::from(l == look)), tau, ear.dt);
        }
        let k = &mut self.skin;
        if k.mix == 0.0 {
            k.b = self.skin_want;
        }
        if k.b != k.a {
            let bar = (ear.period * 4.0).max(1.0);
            k.mix += ear.dt / bar;
            if k.mix >= 1.0 {
                k.a = k.b;
                k.mix = 0.0;
            }
        }
        let w = &self.weights;
        let level = 0.12 * w[0] + 0.12 * w[1] + 0.22 * w[2] + 1.05 * w[3] + 0.18 * w[4];
        approach(
            &mut k.level,
            if ear.silent { 0.08 } else { level },
            0.3,
            ear.dt,
        );
        k.phase = (ear.beat_pos % 65536.0) as f32;
    }

    pub fn skin(&self, hit: f32) -> SkinMix {
        SkinMix {
            hit,
            level: self.skin.level.clamp(0.0, 1.5),
            ..self.skin
        }
    }
}

/// The world outside, turning over while nobody can see it.
#[derive(Debug, Clone, Default)]
pub struct Outside {
    state: WorldState,
    index: usize,
    seen: bool,
    started: bool,
    /// Move to the next world even though it may be in view (by cross-fade).
    due: bool,
    quick: bool,
}

impl Outside {
    pub fn advance(&mut self) {
        self.due = true;
    }

    pub fn update(
        &mut self,
        ear: &Ear,
        list: &[World],
        forced: Option<World>,
        reveal: f32,
        skeleton: f32,
        open: bool,
    ) {
        let listed = |i: usize| list.get(i % list.len().max(1)).copied().unwrap_or_default();
        let s = &mut self.state;
        if !self.started {
            self.started = true;
            s.kind = forced.unwrap_or_else(|| listed(0));
            s.next = s.kind;
        }
        // One world per episode: a slam shut inside it doesn't count as hidden.
        let hidden = reveal < 0.01 && skeleton < 0.01 && !open;
        if reveal > 0.3 || skeleton > 0.5 {
            self.seen = true;
        }
        if s.mix == 0.0 {
            let want = match forced {
                Some(w) => Some(w),
                None if self.due || hidden && self.seen => {
                    self.quick = self.due;
                    self.due = false;
                    self.seen = false;
                    self.index = self.index.wrapping_add(1);
                    Some(listed(self.index))
                }
                None if hidden && !list.contains(&s.kind) => Some(listed(self.index)),
                None => None,
            };
            if let Some(w) = want {
                s.next = w;
            }
        }
        if s.next != s.kind {
            let dur = if forced.is_some() || self.quick {
                0.45
            } else {
                1.5
            };
            s.mix += ear.dt / dur;
            if s.mix >= 1.0 {
                s.kind = s.next;
                s.mix = 0.0;
            }
        }
        approach(&mut s.reveal, reveal.max(skeleton), 0.15, ear.dt);
        let energy = if ear.silent { 0.0 } else { ear.energy };
        approach(&mut s.energy, energy, 0.6, ear.dt);
        let level = (0.45 + 0.25 * s.energy + 0.35 * s.reveal).min(1.0);
        approach(&mut s.level, level, 0.3, ear.dt);
        s.phase += ear.dt * (0.35 + 1.4 * s.energy);
        if hidden && s.phase > 3600.0 {
            s.phase %= 3600.0; // keeps f32 precise; the jump isn't seen
        }
        s.bass = ear.bass;
        s.treble = ear.treble;
    }

    pub fn strike(&mut self) {
        self.state.strike = self.state.strike.wrapping_add(1);
    }

    pub fn state(&self, kick: f32, snare: f32) -> WorldState {
        WorldState {
            kick: kick.clamp(0.0, 1.0),
            snare: snare.clamp(0.0, 1.0),
            ..self.state
        }
    }
}
