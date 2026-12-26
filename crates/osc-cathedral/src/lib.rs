//! Phase 16: the **Cathedral**, pure parts (no GPU, no clock, deterministic).
//!
//! - [`plan`]: the ground plan: dimensions and alcove positions, shared by everything.
//! - [`model`]: the contract between the builder and the renderer: meshes, stones, neon lines, colliders.
//! - [`build`]: makes the model (procedural Gothic).
//! - [`conductor`]: `MusicState` + events → `CathedralState`.
//! - [`walk`]: walking, flying and the automatic tour.

pub mod build;
pub mod conductor;
pub mod crumble;
pub mod model;
pub mod plan;
pub mod walk;

pub use build::build;
pub use conductor::{Conductor, Controls, Input};
pub use model::Model;
pub use walk::{Sticks, WalkInput, WalkMode, Walker};
