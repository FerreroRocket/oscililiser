//! The colour sets: main, accent, deep, spark (linear RGB).

use osc_core::Section;
use osc_core::cathedral::Rgb;
use osc_core::config::CathedralTheme;

pub type Colors = [Rgb; 4];

pub const THEMES: [(CathedralTheme, Colors); 6] = [
    (
        CathedralTheme::Glacier,
        [
            [0.03, 0.62, 0.85],
            [0.10, 0.95, 0.75],
            [0.015, 0.07, 0.65],
            [0.70, 0.95, 1.00],
        ],
    ),
    (
        CathedralTheme::Ember,
        [
            [1.00, 0.40, 0.04],
            [1.00, 0.66, 0.12],
            [0.60, 0.015, 0.01],
            [1.00, 0.88, 0.55],
        ],
    ),
    (
        CathedralTheme::Prism,
        [
            [0.85, 0.02, 0.10],
            [1.00, 0.55, 0.03],
            [0.02, 0.08, 0.90],
            [0.05, 0.90, 0.30],
        ],
    ),
    (
        CathedralTheme::Neon,
        [
            [1.00, 0.02, 0.55],
            [0.02, 0.85, 1.00],
            [0.22, 0.01, 0.75],
            [1.00, 0.75, 0.95],
        ],
    ),
    (
        CathedralTheme::Aurora,
        [
            [0.02, 0.85, 0.50],
            [1.00, 0.56, 0.10],
            [0.01, 0.20, 0.42],
            [0.80, 1.00, 0.70],
        ],
    ),
    (
        CathedralTheme::Acid,
        [
            [0.40, 1.00, 0.02],
            [0.55, 0.04, 1.00],
            [0.10, 0.01, 0.45],
            [0.90, 1.00, 0.30],
        ],
    ),
];

/// How well each theme of [`THEMES`] suits a section (`harsh` 0..1).
pub fn mood(section: Section, harsh: f32) -> [f32; 6] {
    // Glacier, Ember, Prism, Neon, Aurora, Acid
    let mut w = match section {
        Section::Intro | Section::Outro => [3.0, 0.6, 1.5, 0.0, 2.0, 0.0],
        Section::Breakdown => [2.0, 0.8, 2.5, 0.3, 2.0, 0.0],
        Section::Groove => [1.0, 2.0, 1.5, 2.0, 1.5, 0.7],
        Section::BuildUp => [1.5, 2.0, 0.5, 1.5, 0.3, 1.0],
        Section::Drop => [0.5, 2.0, 0.8, 3.0, 0.8, 1.8],
    };
    w[5] += 2.0 * (harsh - 0.5).max(0.0);
    w[3] += (harsh - 0.5).max(0.0);
    w
}
