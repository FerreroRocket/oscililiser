//! Phase 15: draws an Oscilliscape ([`ScapeState`]) through the phosphor beam pipeline.

use crate::trace::Segment;
use osc_core::ScapeState;

/// Project the scape's strokes and glows and append them as beam segments. `k` is `beam.k`.
pub fn build(_scape: &ScapeState, _k: f32, _width: f32, _height: f32, _out: &mut Vec<Segment>) {}
