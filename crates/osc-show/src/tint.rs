//! Sound-rule colours for the fixtures an event pushes (the Phase 13 `Spawn.color` logic, for the rig).

use osc_core::Event;
use osc_core::color::{ColorConfig, MAX_SOUND_RULES, RuleTarget, SoundClass};
use osc_core::scene::Rgb;

/// The active preset's sound-colour rules that colour effects (`target` = effects or both), parsed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundTints {
    rules: Vec<(SoundClass, f32, Rgb)>,
}

impl SoundTints {
    /// From the colour config (no active preset → no rules).
    pub fn new(cfg: &ColorConfig) -> SoundTints {
        let rules = cfg
            .active()
            .map(|p| {
                p.sounds
                    .iter()
                    .take(MAX_SOUND_RULES)
                    .filter_map(|r| {
                        let c = r.color.to_linear().ok()?;
                        let min = if r.min_strength.is_finite() {
                            r.min_strength
                        } else {
                            0.0
                        };
                        Some((r.sound, min, c, r.target))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // First-match-wins is decided over *all* rules (as the Director does), so keep scope-only rules in
        // the list as blockers by colouring them `None` below.
        SoundTints {
            rules: rules
                .into_iter()
                .map(|(s, m, c, t)| {
                    (
                        s,
                        m,
                        if t == RuleTarget::Scope {
                            [f32::NAN; 3]
                        } else {
                            c
                        },
                    )
                })
                .collect(),
        }
    }

    /// The colour of the fixtures `e` pushes, if a rule colours them.
    pub fn color_for(&self, e: &Event) -> Option<Rgb> {
        let s = if e.strength.is_finite() {
            e.strength
        } else {
            0.0
        };
        let (_, _, c) = self
            .rules
            .iter()
            .find(|(class, min, _)| class.matches(e.kind) && s >= *min)?;
        c[0].is_finite().then_some(*c)
    }
}

/// One-off lookup: the colour a sound rule of the active preset gives the fixtures `e` pushes.
/// (The Director can call this, or hold a [`SoundTints`].)
pub fn event_color(cfg: &ColorConfig, e: &Event) -> Option<Rgb> {
    SoundTints::new(cfg).color_for(e)
}
