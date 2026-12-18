//! Shared types for oscililiser: `MusicState`, `Event`, `SceneParams` and the config schema.
//!
//! Phase 0 skeleton. The contracts are defined in Phase 1 (see `docs/PLAN.md` §2.3) and frozen after that.

/// Crate version, so binaries can report which contract they were built against.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::VERSION.is_empty());
    }
}
