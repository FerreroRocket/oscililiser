//! Walking, flying and the automatic tour.

use crate::model::Collider;
use osc_core::cathedral::{CathedralCamera, CathedralState};
use osc_core::config::CathedralConfig;

/// How the eye moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WalkMode {
    /// On the floor, with collisions and jumping.
    #[default]
    Walk,
    /// Free flight.
    Fly,
    /// By itself, along slow cinematic paths that suit the moment.
    Tour,
}

/// One frame of input.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WalkInput {
    /// −1 back .. 1 forward.
    pub forward: f32,
    /// −1 left .. 1 right.
    pub right: f32,
    /// −1 down .. 1 up (flying); > 0 = jump (walking).
    pub up: f32,
    /// Mouse movement since the last frame, raw counts: right and down positive.
    pub look: [f32; 2],
    /// Move faster.
    pub run: bool,
}

/// The visitor.
pub struct Walker {
    camera: CathedralCamera,
    mode: WalkMode,
}

impl Walker {
    /// Just inside the west door, looking at the altar.
    pub fn new(_config: &CathedralConfig) -> Walker {
        Walker {
            camera: CathedralCamera::default(),
            mode: WalkMode::Walk,
        }
    }

    /// Apply changed settings.
    pub fn set_config(&mut self, _config: &CathedralConfig) {}

    /// Current mode.
    pub fn mode(&self) -> WalkMode {
        self.mode
    }

    /// Switch mode, continuing smoothly from the current view.
    pub fn set_mode(&mut self, mode: WalkMode) {
        self.mode = mode;
    }

    /// Eye position.
    pub fn eye(&self) -> [f32; 3] {
        self.camera.pos
    }

    /// Move for `dt` seconds. `show` is the last frame's state (the tour follows the music through it).
    pub fn step(
        &mut self,
        _input: &WalkInput,
        _colliders: &[Collider],
        _show: &CathedralState,
        _dt: f32,
    ) {
    }

    /// The view: the walker's eye plus the Conductor's offsets in `show.camera`.
    pub fn camera(&self, _show: &CathedralState) -> CathedralCamera {
        self.camera
    }
}
