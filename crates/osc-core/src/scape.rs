//! Phase 15 contract: **Oscilliscape**, a landscape of small XY-oscilloscope orbs, one per voice.
//!
//! `osc-scape` (pure) owns all the choreography and geometry and emits plain light: 3D polylines
//! ([`Stroke`]) and soft pools ([`Glow`]). `osc-render` only projects them with `camera` and draws them
//! through the phosphor beam pipeline (persistence, bloom, halation, CRT), so they look like an electron
//! beam drew them.
//!
//! World space is the rig's (see [`crate::rig`]): metres, y up, the screen plane at z = 0 is
//! [`crate::rig::SCREEN_HEIGHT`] tall, the viewer looks along +z.
//!
//! Safety (CLAUDE.md rule 6): lightning strikes are flashes. A strike's bright onset needs a FlashLimiter
//! permit ([`ScapeGate`]); without one the arc still crawls, but it never jumps in brightness.

use crate::rig::{Camera, Vec3};
use crate::scene::Rgb;
use serde::{Deserialize, Serialize};

/// Most stroke points the renderer draws per frame, over all strokes. The scape must stay under it.
pub const MAX_SCAPE_POINTS: usize = 12_288;

/// A glowing polyline, drawn as equal-time beam segments (fast stretches are fainter).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Stroke {
    /// World points in drawing order (repeat the first at the end to close it).
    pub points: Vec<Vec3>,
    /// Linear RGB at the start and the end (interpolated along the points).
    pub color: [Rgb; 2],
    /// Brightness, shared by the whole stroke. ≥ 0 (≈1 = as bright as the scope trace).
    pub energy: f32,
    /// Width, × the scope beam's. > 0.
    pub width: f32,
    /// Fade in and out at the two ends (soft filaments) instead of stopping dead.
    pub taper: bool,
}

/// A soft round pool of light: an orb's core or halo, a node, a floating mote.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Glow {
    /// Centre, world space.
    pub position: Vec3,
    /// Radius. Metres, > 0.
    pub radius: f32,
    /// Peak light, linear RGB (already scaled).
    pub color: Rgb,
}

/// Everything the renderer needs to draw one Oscilliscape frame.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ScapeState {
    /// Draw it (the Oscilliscape style). When false everything else is ignored.
    pub active: bool,
    /// Overall level. 0..1.
    pub master: f32,
    /// The view.
    pub camera: Camera,
    /// Orbs, links, ripples, terrain: all of it light.
    pub strokes: Vec<Stroke>,
    /// Cores, halos, motes.
    pub glows: Vec<Glow>,
}

/// What the Director's FlashLimiter allows the scape this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ScapeGate {
    /// Flashes are allowed at all. False (strobe off): strikes stay at crawling-arc level at once.
    pub enabled: bool,
    /// This frame's strike request was granted a flash onset.
    pub granted: bool,
    /// Highest strike level. 0..1.
    pub ceiling: f32,
}
