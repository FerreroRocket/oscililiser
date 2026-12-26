//! Config schema. The values live in `config/default.toml` (CLAUDE.md rule 5), never in code:
//! these structs deliberately have no `Default` impls with numbers in them.
//!
//! The schema is **additive** after Phase 1: new keys may be added (and must be added to
//! `config/default.toml` in the same change), but existing keys keep their name, units and meaning.
//! Every table uses `deny_unknown_fields`, so a typo in a hot-reloaded file is an error, not a silent no-op.
//!
//! User overrides (Phase 7) are merged on top of [`DEFAULT_TOML`] at the TOML-value level, so a user file
//! may be partial even though every field here is required.

use crate::scene::{Palette, PaletteColors};
use serde::{Deserialize, Serialize};

/// The shipped `config/default.toml`, embedded at compile time.
/// Parse with `toml::from_str::<Config>(DEFAULT_TOML)`.
pub const DEFAULT_TOML: &str = include_str!("../../../config/default.toml");

/// Root of `config/default.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Capture.
    pub audio: AudioConfig,
    /// Analysis (osc-analysis).
    pub analysis: AnalysisConfig,
    /// Director (osc-director).
    pub director: DirectorConfig,
    /// Photosensitivity safety. Read by the one `FlashLimiter`.
    pub flash: FlashConfig,
    /// Palette colours.
    pub palettes: Palettes,
    /// Phase 13: custom colour presets (`[color]`, `[color.presets.<name>]`). See [`crate::color`].
    #[serde(default)]
    pub color: crate::color::ColorConfig,
    /// Phase 14: the light show (`[show]`).
    #[serde(default)]
    pub show: ShowConfig,
    /// Renderer base settings (osc-render).
    pub render: RenderConfig,
    /// Windows and display modes (osc-app).
    pub display: DisplayConfig,
    /// Global hotkeys (osc-app).
    pub hotkeys: HotkeyConfig,
    /// A Twinkly Christmas tree that plays along (osc-app).
    #[serde(default)]
    pub tree: TreeConfig,
    /// Real stage lights that follow the virtual ones (osc-app). See [`crate::dmx`].
    #[serde(default)]
    pub dmx: crate::dmx::DmxConfig,
    /// Phase 16: the Cathedral, its own app started from the panel (osc-app `--cathedral`).
    #[serde(default)]
    pub cathedral: CathedralConfig,
}

// ------------------------------------------------------------------------------------------ cathedral

/// The Cathedral's colour themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CathedralTheme {
    /// Changes with the music's sections.
    #[default]
    Auto,
    /// Teal and deep blue.
    Glacier,
    /// Molten gold and red.
    Ember,
    /// Every colour of stained glass.
    Prism,
    /// Magenta and cyan.
    Neon,
    /// Teal aurora over warm gold.
    Aurora,
    /// Acid green and violet.
    Acid,
}

/// How the Cathedral is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CathedralLook {
    /// Bounced light, soft shadows, scanned materials.
    #[default]
    New,
    /// As in release 0.5.0.
    Classic,
}

/// The Cathedral in 3D: a picture for each eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StereoMode {
    /// One picture.
    #[default]
    Off,
    /// Side by side, not squeezed, swapped: look at it cross-eyed.
    CrossEye,
    /// Side by side, not squeezed: let the eyes drift apart (or use a viewer).
    Parallel,
    /// Side by side, each squeezed to half its width, for 3D projectors and televisions.
    SideBySide,
    /// One over the other, each squeezed to half its height, for the same.
    TopBottom,
}

impl StereoMode {
    /// The next one, round and round.
    pub fn next(self) -> StereoMode {
        use StereoMode::*;
        match self {
            Off => CrossEye,
            CrossEye => Parallel,
            Parallel => SideBySide,
            SideBySide => TopBottom,
            TopBottom => Off,
        }
    }
}

/// Is the controller an RC radio?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RadioMode {
    /// Go by what it calls itself.
    #[default]
    Auto,
    Yes,
    No,
}

/// `[cathedral]`: Phase 16, the Cathedral.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CathedralConfig {
    /// New or classic picture.
    pub look: CathedralLook,
    /// Colour theme.
    pub theme: CathedralTheme,
    /// Overall brightness. 0.2..1.5.
    pub brightness: f32,
    /// How hard alcoves and veins pulse with the music. 0..1.5.
    pub pulse: f32,
    /// How readily the building breaks apart (0 = it always stands). 0..1.5.
    pub destruction: f32,
    /// How often it turns into its neon skeleton (0 = never). 0..1.5.
    pub skeleton: f32,
    /// How much of the show is quiet, whole architecture. 0..1.5.
    pub majesty: f32,
    /// The worlds outside, in the order they come round. Empty = only the night sky.
    pub worlds: Vec<crate::cathedral::World>,
    /// Reactive environments: the landscape outside changes shape and colour and dances.
    pub reactive_world: bool,
    /// With it: how high the mountains, hills and waves rise (0 = the land lies still). 0..2.
    pub land_waves: f32,
    /// With it: how far the Undercity's buildings pump, lean and shift (0 = they stand still). 0..2.
    pub building_wobble: f32,
    /// Colour per alcove lamp as "#rrggbb"; "" or missing = the theme's.
    pub alcove_colors: Vec<String>,
    /// Render quality.
    pub quality: ShowQuality,
    /// Lower the resolution by itself to hold this frame rate. 0 = never: always the window's own.
    /// With `dlss` on it picks how small the picture is drawn; 0 = two thirds of the size.
    pub target_fps: f32,
    /// NVIDIA DLSS: draw fewer pixels and rebuild the full size (needs an RTX card).
    pub dlss: bool,
    /// Start fullscreen.
    pub fullscreen: bool,
    /// Stereoscopic 3D.
    pub stereo: StereoMode,
    /// How deep the 3D is: 1 = comfortable, 5 = far too much. 0.05..5.
    pub stereo_strength: f32,
    /// What is this far away appears at the screen, nearer things in front of it. m, 1..30.
    pub stereo_screen_m: f32,
    /// Vertical field of view. Degrees, 50..100.
    pub fov_deg: f32,
    /// Mouse look speed. 0.1..5.
    pub mouse_sensitivity: f32,
    /// How fast a controller's right stick looks around. 0.1..5.
    pub controller_sensitivity: f32,
    /// Controller: pushing the right stick up looks down.
    pub controller_invert_y: bool,
    /// A controller flies an FPV drone; off: like walking in the air.
    pub controller_fpv: bool,
    /// The drone's camera looks up by this much from its nose. Degrees, 0..60.
    pub drone_camera_tilt_deg: f32,
    /// The drone's full thrust. Grams, as motors are sold; 50..5000. Past 12 times its mass it counts no more.
    pub drone_thrust_g: f32,
    /// Its mass with the battery, from a tiny whoop to a 5". Grams, 25..700.
    pub drone_mass_g: f32,
    /// The drone's rates, as in Betaflight. 0.01..2.55.
    pub drone_rc_rate: f32,
    /// 0..0.99.
    pub drone_super_rate: f32,
    /// 0..1.
    pub drone_expo: f32,
    /// Is the controller an RC radio?
    pub radio: RadioMode,
    /// What a radio's first four channels are: A roll, E pitch, T throttle, R yaw; a small letter
    /// reverses one.
    pub radio_channels: String,
    /// Walking speed. m/s, 1..12.
    pub walk_speed: f32,
    /// Camera shake on heavy hits (0 = none). 0..1.5.
    pub shake: f32,
    /// After this long without touching the controls the camera tours by itself. Seconds; 0 = never.
    pub tour_after_s: f32,
}

impl Default for CathedralConfig {
    fn default() -> Self {
        use crate::cathedral::World;
        CathedralConfig {
            look: CathedralLook::New,
            theme: CathedralTheme::Auto,
            brightness: 1.0,
            pulse: 1.0,
            destruction: 1.0,
            skeleton: 1.0,
            majesty: 1.0,
            worlds: vec![
                World::Nebula,
                World::Koi,
                World::Aurora,
                World::Undercity,
                World::Armada,
            ],
            reactive_world: false,
            land_waves: 1.0,
            building_wobble: 1.0,
            alcove_colors: Vec::new(),
            quality: ShowQuality::Auto,
            target_fps: 0.0,
            dlss: false,
            fullscreen: false,
            stereo: StereoMode::Off,
            stereo_strength: 1.0,
            stereo_screen_m: 4.0,
            fov_deg: 72.0,
            mouse_sensitivity: 1.0,
            controller_sensitivity: 1.0,
            controller_invert_y: false,
            controller_fpv: true,
            drone_camera_tilt_deg: 20.0,
            drone_thrust_g: 2300.0,
            drone_mass_g: 650.0,
            drone_rc_rate: 1.2,
            drone_super_rate: 0.75,
            drone_expo: 0.3,
            radio: RadioMode::Auto,
            radio_channels: "AETR".into(),
            walk_speed: 4.0,
            shake: 0.6,
            tour_after_s: 45.0,
        }
    }
}

// ------------------------------------------------------------------------------------------ tree

/// `[tree]`: Twinkly lights on the local network, following the light show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeConfig {
    /// Send the show to the tree.
    pub enabled: bool,
    /// The tree's IP address. Empty = find it on the network.
    pub host: String,
    /// Overall brightness. 0..1.
    pub brightness: f32,
    /// How much of the colours' white part to remove (LEDs look paler than a screen). 0..1.
    pub saturation: f32,
    /// Frames per second to send. 1..60.
    pub fps: f32,
    /// Faint always-on glow in the scope colour. 0..1.
    pub glow: f32,
    /// Bass swelling up from the base. 0..2.
    pub bass: f32,
    /// Spotlights and lasers crossing the tree. 0..2.
    pub beams: f32,
    /// Sparkles from the blinders. 0..2.
    pub sparkle: f32,
    /// Rings bursting out on the beat during drops. 0..2.
    pub burst: f32,
}

impl Default for TreeConfig {
    fn default() -> Self {
        TreeConfig {
            enabled: false,
            host: String::new(),
            brightness: 1.0,
            saturation: 0.8,
            fps: 30.0,
            glow: 0.03,
            bass: 0.7,
            beams: 1.0,
            sparkle: 1.0,
            burst: 0.8,
        }
    }
}

// ------------------------------------------------------------------------------------------ audio

/// `[audio]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioConfig {
    /// Output device to loop back, by name. Empty = the system default output device.
    pub device: String,
    /// Extra delay added to visuals to match the speakers (e.g. Bluetooth). Milliseconds, may be negative.
    pub latency_offset_ms: f32,
    /// RMS level below which input counts as silent. dBFS.
    pub silence_threshold_db: f32,
    /// How long input must stay below the threshold before `Silence` fires. Seconds.
    pub silence_hold_s: f32,
    /// Phase 10A: capture buffer to ask WASAPI for (shared-mode loopback), clamped to what the device
    /// supports; the default buffer is used if the request fails. Milliseconds; 0 = driver default.
    pub capture_buffer_ms: f32,
    /// Phase 10B: sync-out mode (delayed audio through a virtual cable). See docs/SYNC_OUT.md.
    pub sync_out: SyncOutConfig,
}

/// `[audio.sync_out]`: Windows plays to a virtual cable; the app captures the cable, analyses it at once
/// and plays it on to the real speakers `delay_ms` later, so the visuals can land exactly on the sound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncOutConfig {
    /// Start in sync-out mode (also `--sync-out` on the command line).
    pub enabled: bool,
    /// Device to capture, by case-insensitive name substring. A recording endpoint ("CABLE Output")
    /// is captured directly; a playback endpoint ("CABLE Input") through its loopback. If both match,
    /// the recording endpoint wins.
    pub capture_device: String,
    /// Real speakers / headphones to play to, by case-insensitive name substring. Empty = the system
    /// default output, unless that is the cable.
    pub output_device: String,
    /// Audio delay `D` (the analysis runs this far ahead of what you hear). Milliseconds, 20..1000.
    pub delay_ms: f32,
    /// Output-device latency to assume when the driver doesn't report one. Milliseconds.
    pub output_latency_ms: f32,
    /// Playback buffer to request. Milliseconds; 0 = driver default.
    pub output_buffer_ms: f32,
    /// A delay error larger than this (smoothed) resyncs at once (crossfaded skip, or a short silence)
    /// rather than being slewed by the drift correction. Milliseconds.
    pub resync_ms: f32,
    /// Largest resampling-ratio change the clock-drift correction may use. Parts per million.
    pub max_correction_ppm: f32,
}

// ------------------------------------------------------------------------------------------ analysis

/// `[analysis]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisConfig {
    /// Main FFT size. Samples (power of two).
    pub fft_size: usize,
    /// Hop between analysis frames. Samples. One `MusicState` per hop.
    pub hop_size: usize,
    /// Bass FFT size for sub-pitch resolution. Samples (power of two).
    pub bass_fft_size: usize,
    /// Run the bass FFT every this many hops.
    pub bass_fft_every: usize,
    /// Integration window of short-term loudness (BS.1770 K-weighted mean square). Seconds.
    pub loudness_window_s: f32,
    /// Band edges, low to high: `NUM_BANDS + 1` values. Hz.
    pub band_edges_hz: Vec<f32>,
    /// Fast/slow envelopes.
    pub envelope: EnvelopeConfig,
    /// Adaptive running-percentile normalisation.
    pub normalisation: NormalisationConfig,
    /// Onset streams.
    pub onset: OnsetConfig,
    /// Sub-pitch tracker.
    pub sub_pitch: SubPitchConfig,
    /// Tempo estimation.
    pub tempo: TempoConfig,
    /// Beat-phase PLL.
    pub pll: PllConfig,
    /// Character features.
    pub character: CharacterConfig,
    /// Section state machine.
    pub sections: SectionConfig,
    /// Beat-grid pattern memory (`PatternHit`) and recurring-sound recognition (`Motif`), Phase 8.
    pub patterns: PatternConfig,
    /// Pitch glides and filter sweeps (`SweepStart`/`SweepEnd`), Phase 9.
    pub sweeps: SweepConfig,
    /// Sounds recognised by the shape of their spectrogram (`Shape { id, contour }`), Phase 10.
    pub shapes: ShapeConfig,
    /// Phase 10E: impacts (a big jump in low-end level after a gap; reported as `SubReturn`) and
    /// song-change handling. Optional in user configs (defaults apply).
    #[serde(default)]
    pub impact: ImpactConfig,
    /// Phase 15: the split into voices for the Oscilliscape. Optional in user configs.
    #[serde(default)]
    pub voices: VoicesConfig,
}

/// `[analysis.voices]` (Phase 15). Only used while the Oscilliscape style is showing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct VoicesConfig {
    /// Frames of the median that finds steady (harmonic) content; 3..31.
    pub median_time_frames: usize,
    /// Bins of the median that finds broadband (percussive) content; 3..63.
    pub median_freq_bins: usize,
    /// Below this the low end is kick or bass. Hz.
    pub kick_top_hz: f32,
    /// Above this nothing is treated as low end. Hz.
    pub bass_top_hz: f32,
    /// Lowest steady content that can be vocal, lead or pad. Hz.
    pub vocal_low_hz: f32,
    /// Highest vocal content. Hz.
    pub vocal_high_hz: f32,
    /// Where hats and cymbals begin. Hz.
    pub hats_low_hz: f32,
    /// How long a kick or snare onset keeps its mask open. Milliseconds.
    pub drum_gate_ms: f32,
    /// How quickly a voice's presence comes and goes. Seconds.
    pub presence_s: f32,
    /// Added to every voice's presence threshold (higher = voices count as present less often). dB.
    pub presence_offset_db: f32,
    /// Release of a voice's level. Milliseconds.
    pub level_release_ms: f32,
    /// Decay of a voice's onset. Milliseconds.
    pub onset_decay_ms: f32,
    /// Weight of the vocal in the split of steady mid content.
    pub vocal_bias: f32,
    /// Weight of the lead in the same split.
    pub lead_bias: f32,
    /// Weight of the pad in the same split.
    pub pad_bias: f32,
}

impl Default for VoicesConfig {
    fn default() -> Self {
        VoicesConfig {
            median_time_frames: 11,
            median_freq_bins: 21,
            kick_top_hz: 150.0,
            bass_top_hz: 250.0,
            vocal_low_hz: 180.0,
            vocal_high_hz: 5000.0,
            hats_low_hz: 6000.0,
            drum_gate_ms: 90.0,
            presence_s: 1.0,
            presence_offset_db: 0.0,
            level_release_ms: 80.0,
            onset_decay_ms: 100.0,
            vocal_bias: 1.0,
            lead_bias: 1.0,
            pad_bias: 1.0,
        }
    }
}

/// `[analysis.impact]` (Phase 10E). All contrasts are relative dB of the raw (gain-compensated) band
/// levels, never the 30 s-normalised ones, so they don't drift with the adaptive normalisers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ImpactConfig {
    /// Detect impacts at all.
    pub enabled: bool,
    /// A hop whose low-end (sub + bass) level rises this far above the power mean of the previous
    /// `pre_ms` is a candidate. dB.
    pub rise_db: f32,
    /// The "gap" window before a candidate. Milliseconds.
    pub pre_ms: f32,
    /// The low-end level is averaged over this long after the candidate. Milliseconds (adds this much
    /// report lag; sync-out hides it).
    pub post_ms: f32,
    /// Bars of history the hit is compared with (its 90th percentile); 2–4.
    pub baseline_bars: f32,
    /// Post level over the pre-gap level needed. dB.
    pub min_void_db: f32,
    /// Post level over the baseline's 90th percentile needed (louder than anything in the last bars). dB.
    pub min_contrast_db: f32,
    /// Or: the broadband level dropped this far below the baseline's 90th percentile in the gap (the
    /// whole mix stopped) and the hit is about as loud as the recent bars. dB.
    pub min_stop_db: f32,
    /// Contrast at which strength reaches 1 and the rate limit is skipped. dB.
    pub extreme_db: f32,
    /// At most one impact per this many bars (unless extreme).
    pub min_gap_bars: f32,
    /// A `Resume` after at least this much silence is treated as a new song: the adaptive normalisers,
    /// the section state and the impact history start afresh. Seconds (0 = never).
    pub song_change_silence_s: f32,
    /// Phase 15A: drops and hits from the raw low end.
    pub drops: DropConfig,
}

impl Default for ImpactConfig {
    fn default() -> Self {
        ImpactConfig {
            enabled: true,
            rise_db: 12.0,
            pre_ms: 350.0,
            post_ms: 60.0,
            baseline_bars: 2.0,
            min_void_db: 15.0,
            min_contrast_db: 6.0,
            min_stop_db: 10.0,
            extreme_db: 15.0,
            min_gap_bars: 2.0,
            song_change_silence_s: 1.5,
            drops: DropConfig::default(),
        }
    }
}

/// `[analysis.impact.drops]` (Phase 15A): the low end slamming back in, on raw relative levels, so that drops
/// are found in dense mixes whose loudness never moves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DropConfig {
    /// Detect drops and hits from the raw low end at all (off: only a long sub absence makes a drop).
    pub enabled: bool,
    /// Span over which the usual loud end (90th percentile) of the low end and of the top is taken. Seconds.
    pub window_s: f32,
    /// A hit must reach the usual loud end of the low end minus this. dB.
    pub full_level_db: f32,
    /// Bars of music needed before anything counts as a drop (a groove's first entrance is not one).
    pub history_bars: f32,
    /// Least distance between two drops. Bars.
    pub min_gap_bars: f32,
    /// Cut: the low end is averaged over this long before the hit. Milliseconds.
    pub void_ms: f32,
    /// Cut: that average must be this far below the hit. dB.
    pub void_db: f32,
    /// Cut: the low end must have been gone this long. Beats.
    pub min_void_beats: f32,
    /// Cut: the top (mid and up) stayed within this of its usual loud end over the last bar. dB.
    pub rest_db: f32,
    /// Evidence needed for a cut to be a drop: octaves of centroid rise + void / `void_scale_db` + contrast / `contrast_scale_db`.
    pub min_score: f32,
    /// Void depth worth one point of evidence. dB.
    pub void_scale_db: f32,
    /// Hit over the last 2 bars worth one point of evidence. dB.
    pub contrast_scale_db: f32,
    /// Lift: the stretch of thin low end before the hit. Bars.
    pub lift_bars: f32,
    /// Lift: share of that stretch in which the low end was well below the hit. 0..1.
    pub lift_absent: f32,
    /// Lift: the hit over the loud end of that stretch. dB.
    pub lift_db: f32,
    /// A cut that isn't a drop is reported as `SubReturn` unless the last 4 bars had one deeper by this. dB.
    pub unusual_db: f32,
    /// Least distance between such hits (and after a drop). Bars.
    pub hit_gap_bars: f32,
    /// Sections: the low end counts as gone while this far below its usual loud end. dB.
    pub out_db: f32,
}

impl Default for DropConfig {
    fn default() -> Self {
        DropConfig {
            enabled: true,
            window_s: 30.0,
            full_level_db: 5.0,
            history_bars: 20.0,
            min_gap_bars: 8.0,
            void_ms: 500.0,
            void_db: 18.0,
            min_void_beats: 1.5,
            rest_db: 7.5,
            min_score: 1.9,
            void_scale_db: 40.0,
            contrast_scale_db: 20.0,
            lift_bars: 8.0,
            lift_absent: 0.78,
            lift_db: 7.0,
            unusual_db: 3.0,
            hit_gap_bars: 4.0,
            out_db: 12.0,
        }
    }
}

/// `[analysis.envelope]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvelopeConfig {
    /// Fast envelope attack time constant. Milliseconds.
    pub fast_attack_ms: f32,
    /// Fast envelope release time constant. Milliseconds.
    pub fast_release_ms: f32,
    /// Slow envelope time constant (attack = release). Milliseconds.
    pub slow_ms: f32,
}

/// `[analysis.normalisation]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NormalisationConfig {
    /// Length of the running window. Seconds.
    pub window_s: f32,
    /// Percentile mapped to 0. Fraction 0..1.
    pub low_percentile: f32,
    /// Percentile mapped to 1. Fraction 0..1.
    pub high_percentile: f32,
    /// Recompute the percentiles every this many hops (the value mapping is applied every hop).
    pub update_every_hops: usize,
    /// Levels below this map to 0 and are not learned (digital silence in a band). dB (band power re
    /// full-scale sine RMS).
    pub floor_db: f32,
    /// Levels more than this far below a feature's learned top also map to 0 and are not learned (an
    /// "empty" band relative to the music, so the result doesn't depend on mastering level). dB.
    pub span_db: f32,
    /// Smallest mapped range for dB features (bands, loudness), so steady signals aren't amplified to noise. dB.
    pub min_range_db: f32,
    /// Smallest mapped range for frequency features (centroid, rolloff). Octaves.
    pub min_range_octaves: f32,
    /// Smallest mapped range for ratio features (flatness, stereo width), which keep 0 as their zero. Ratio 0..1.
    pub min_range_ratio: f32,
}

/// `[analysis.onset]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnsetConfig {
    /// Window of the median + k·MAD adaptive threshold. Seconds.
    pub threshold_window_s: f32,
    /// The k in median + k·MAD.
    pub threshold_k: f32,
    /// The threshold is at least `median · (1 + threshold_rel)`: steady noise, whose averaged flux barely
    /// varies, must jump this far above its own level to count. Fraction ≥ 0.
    pub threshold_rel: f32,
    /// The threshold is also at least this many times the window's mean detection value (dense
    /// mixes, where median and MAD of the rectified flux are ≈0). Ratio.
    pub threshold_mean_ratio: f32,
    /// Minimum time between two onsets of the same stream. Milliseconds.
    pub min_interval_ms: f32,
    /// λ in the log-magnitude compression `ln(1 + λ·|X|)` (|X| = 1 for a full-scale sine peak).
    pub compression: f32,
    /// Before compression, |X| is scaled so that music whose loudness sits at its adaptive top
    /// (the loudness normaliser's high percentile) reads as if it were at this loudness, which makes
    /// onset detection independent of mastering level. LUFS.
    pub reference_lufs: f32,
    /// Most that gain normalisation may boost or cut. dB.
    pub max_gain_db: f32,
    /// Absolute minimum threshold for the flux of every stream (stops noise triggering in near-silence).
    /// Units of mean log-magnitude increase per bin.
    pub flux_floor: f32,
    /// Percentile of the flux history that maps to strength 1. Fraction 0..1.
    pub strength_percentile: f32,
    /// The threshold is at least this fraction of that percentile: flickers far weaker than the stream's
    /// typical hits don't count. Fraction 0..1.
    pub min_peak_ratio: f32,
    /// After a peak, a stream's threshold is at least `mask_ratio ×` that peak, decaying with `mask_decay_ms`,
    /// so a hit's ringing tail can't retrigger. Fraction 0..1.
    pub mask_ratio: f32,
    /// Time constant of that masking decay. Milliseconds.
    pub mask_decay_ms: f32,
    /// Onsets of different streams within this time are one hit. Milliseconds.
    pub coincidence_ms: f32,
    /// Weights `[kick, snare, hat, other]` for deciding which stream owns a hit: each stream's flux relative
    /// to its own typical peak is multiplied by its weight and the highest score wins.
    pub priority_weights: [f32; 4],
    /// Phase 10D: a candidate of each stream `[kick, snare, hat, other]` may be decided this many hops
    /// after its peak frame (≥ 1; ≥ the `coincidence_ms` window in hops = always wait the whole window,
    /// the pre-10D behaviour), if it already wins clearly (see `early_margin`). Higher streams wait longer
    /// because a kick's low body arrives a few hops after a coinciding snare's or hat's attack. Hops.
    pub early_hops: [u32; 4],
    /// Phase 10D: decide early only when the candidate's dominance is at least this many times every
    /// rival stream's seen so far in its window (and a kick's broadband attack has been seen). Ratio ≥ 1.
    pub early_margin: f32,
}

/// `[analysis.sub_pitch]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubPitchConfig {
    /// Lowest fundamental searched. Hz.
    pub min_hz: f32,
    /// Highest fundamental searched. Hz.
    pub max_hz: f32,
    /// Harmonics summed by the harmonic-sum detector.
    pub harmonics: usize,
    /// Below this confidence `sub_pitch_hz` reports 0. 0..1.
    pub min_conf: f32,
    /// Low-pass applied (in the spectrum) before the autocorrelation. Hz.
    pub lowpass_hz: f32,
}

/// One genre prior: a BPM range that gets a weight boost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempoPrior {
    /// Label for debugging ("dnb", "rave").
    pub name: String,
    /// Range start. BPM.
    pub min_bpm: f32,
    /// Range end. BPM.
    pub max_bpm: f32,
    /// Multiplicative weight for hypotheses in range. ≥ 0.
    pub weight: f32,
}

/// `[analysis.tempo]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempoConfig {
    /// Lowest tempo considered. BPM.
    pub min_bpm: f32,
    /// Highest tempo considered. BPM.
    pub max_bpm: f32,
    /// Onset-envelope history for autocorrelation. Seconds.
    pub window_s: f32,
    /// Genre priors (`[[analysis.tempo.priors]]`).
    pub priors: Vec<TempoPrior>,
    /// How much better a ×2/÷2 hypothesis must score before the tempo switches octave. Ratio ≥ 1.
    pub octave_switch_ratio: f32,
    /// Double-tempo preference: when twice the best tempo is in range and scores at least this fraction
    /// of the best, the double wins. A half-time groove is reported at its tactus (with `half_time`),
    /// not at half tempo. 0..1 (1 = off).
    pub double_preference: f32,
    /// A challenger must win this many consecutive estimates before the tempo switches to it.
    pub octave_hold_updates: u32,
    /// How often the tempo is re-estimated. Seconds.
    pub update_every_s: f32,
    /// Tempo memory: each estimate's scores are averaged over this time constant (weighted by the
    /// estimate's confidence) before the best tempo is picked. Seconds.
    pub memory_s: f32,
    /// A prior's weight fades to zero over this distance outside its range. BPM.
    pub prior_margin_bpm: f32,
    /// Below this estimator confidence (0..1) the tempo holds instead of updating.
    pub min_conf: f32,
    /// Onset-envelope autocorrelation (comb average at the best tempo, −1..1) that counts as fully
    /// periodic. Below it the estimator's confidence scales down, so a sparse intro or a build-up's
    /// noise counts for little in the tempo memory.
    pub full_periodicity: f32,
    /// Onset-envelope weight of the kick, snare, hat and broadband detection functions.
    pub envelope_weights: [f32; 4],
    /// Delay of the onset envelope behind the music (detection lag). Seconds.
    pub envelope_lag_s: f32,
}

/// `[analysis.pll]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PllConfig {
    /// Phase correction gain per matched onset. 0..1.
    pub phase_gain: f32,
    /// Frequency correction gain per matched onset. 0..1.
    pub freq_gain: f32,
    /// Onsets further than this from a predicted beat are ignored. Fraction of a beat, 0..0.5.
    pub capture_window: f32,
    /// Confidence decay time constant while flywheeling without onsets. Seconds.
    pub flywheel_decay_s: f32,
    /// Beats per bar.
    pub beats_per_bar: u32,
    /// Envelope history folded to find the beat phase when the tempo is first found or changes octave. Seconds.
    pub acquire_s: f32,
    /// Weight of hat and broadband onsets in the PLL, relative to kicks and snares (1). 0..1.
    pub hat_weight: f32,
    /// Memory of the downbeat templates' kick/snare evidence. Bars.
    pub downbeat_memory_bars: f32,
    /// Weight of a snare (relative to a kick, 1) as evidence of where the beat is: the backbeat is
    /// the most reliable beat marker, while off-beat basslines read as kicks. ≥ 0.
    pub snare_beat_weight: f32,
    /// The clock shifts by half a beat when kick/snare evidence on the half-beat beats the evidence
    /// on the beat by this ratio. Ratio > 1.
    pub offbeat_switch_ratio: f32,
}

/// `[analysis.character]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterConfig {
    /// Window over which jitter/flow statistics are computed. Seconds.
    pub window_s: f32,
    /// Bars kept for repetition / novelty.
    pub repetition_bars: usize,
    /// Phrase length for tension slopes. Bars.
    pub phrase_bars: usize,
}

/// `[analysis.patterns]`: beat-grid pattern memory, which emits `PatternHit` on the 16th-note slots
/// of the bar that have carried a hit in a stream for several bars, where no onset was detected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternConfig {
    /// Emit `PatternHit` events at all.
    pub enabled: bool,
    /// The beat clock must be at least this confident to learn or predict. 0..1.
    pub min_tempo_conf: f32,
    /// Time constant of a slot's pattern weight (exponential forgetting). Bars.
    pub learn_bars: f32,
    /// A slot is predicted when its pattern weight is at least this. 0..1.
    pub predict_threshold: f32,
    /// A slot counts as a hit when its peak detection value is at least this × the stream's local
    /// floor (median over the last beat)… Ratio.
    pub hit_ratio_lo: f32,
    /// …and fully a hit from this ratio up (linear in between). Ratio.
    pub hit_ratio_hi: f32,
    /// The local floor is at least this × the median of the last bar's 16 slot peaks (so only slots
    /// that stand out from the rest of the bar count). Ratio.
    pub bar_median_ratio: f32,
    /// A slot peak below this × the stream's recent peak is never a hit. Ratio.
    pub hit_min_rel: f32,
    /// Lower bound of the local floor, in onset detection-function units (mean log rise).
    pub floor_odf: f32,
    /// Predictions stop when less than this share of the pattern's expected hits arrived over the last bar. 0..1.
    pub min_match: f32,
    /// Predictions stop when the stream's recent detection level falls below this × its long-term level. Ratio.
    pub collapse_ratio: f32,
    /// Time constant of the recent detection level. Beats.
    pub fast_beats: f32,
    /// Time constant of the long-term detection level. Bars.
    pub slow_bars: f32,
    /// No `PatternHit` when an onset of the same stream lies this close to the slot. Milliseconds.
    pub dedupe_ms: f32,
    /// Onsets of every stream (not only the slot's own) suppress a `PatternHit`.
    pub dedupe_any_stream: bool,
    /// The slot is decided this long after its time (so an on-time onset has shown up). Milliseconds.
    pub decide_ms: f32,
    /// Phase 10D predictive firing: a slot of a very regular groove is reported this long *before* its
    /// time (a `PatternHit` with `time` = the slot time; the Director waits for it), whether or not the
    /// real hit will be detected. 0 = off. Milliseconds.
    pub lead_ms: f32,
    /// …only for slots whose pattern weight is at least this (≈ the last 6 bars all hit at 3 learn bars). 0..1.
    pub lead_threshold: f32,
    /// …only while at least this share of the stream's expected hits arrived over the last bar. 0..1.
    pub lead_min_match: f32,
    /// …only while the beat clock is at least this confident. 0..1.
    pub lead_min_tempo_conf: f32,
    /// …only for these streams `[kick, snare, hat, other]`.
    pub lead_streams: [bool; 4],
    /// A stream's predictions stop after this many predicted slots in a row got no real hit…
    pub lead_max_misses: u32,
    /// …and after a section change, for this many bars. Bars.
    pub lead_cooldown_bars: f32,
    /// Recurring-sound recognition.
    pub motif: MotifConfig,
}

/// `[analysis.patterns.motif]`: spectral fingerprints of onsets, clustered online; a cluster that
/// recurs becomes a `Motif` with a stable id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotifConfig {
    /// Emit `Motif` events at all.
    pub enabled: bool,
    /// Fingerprint band range (24 log-spaced bands). Hz.
    pub min_hz: f32,
    /// Hz.
    pub max_hz: f32,
    /// Spacing of the fingerprint's 4 time slices after the onset (the last one ends the capture). Milliseconds.
    pub slice_ms: f32,
    /// Level changes smaller than this (vs the frame before the onset) are ignored. dB.
    pub dead_zone_db: f32,
    /// Rises are clipped to this. dB.
    pub max_rise_db: f32,
    /// Falls are clipped to this. dB.
    pub max_fall_db: f32,
    /// Onsets whose largest band rise is below this are not fingerprinted. dB.
    pub min_attack_db: f32,
    /// Cosine similarity needed to join a cluster. 0..1.
    pub similarity: f32,
    /// Centroid update rate once a cluster has more than 1/rate members. 0..1.
    pub centroid_rate: f32,
    /// A cluster becomes a motif after this many occurrences within `memory_bars`.
    pub min_occurrences: u32,
    /// Bars.
    pub memory_bars: f32,
    /// A cluster with at least `loop_per_bar` occurrences per bar over the last `loop_bars` bars is part
    /// of the drum loop and never fires `Motif`. Bars.
    pub loop_bars: f32,
    /// Occurrences per bar.
    pub loop_per_bar: f32,
    /// A cluster this similar (cosine) to a drum-loop cluster is a drum variant and never fires. 0..1.
    pub drum_similarity: f32,
    /// Onsets closer than this to the previous fingerprinted one are skipped. Milliseconds.
    pub min_gap_ms: f32,
    /// No motif fires within this of the previous one. Milliseconds.
    pub holdoff_ms: f32,
    /// Candidate clusters kept (only 16 of them can hold a motif id).
    pub candidates: usize,
}

/// `[analysis.sweeps]` (Phase 9): tonal peaks are tracked across hops in log frequency; a track that moves
/// steadily and far enough is a pitch sweep. A second path tracks the frequency of the spectral bump that
/// stands out above the running average spectrum, for noise/filter sweeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SweepConfig {
    /// Emit `SweepStart`/`SweepEnd` at all.
    pub enabled: bool,
    /// Tonal peaks are searched in this range. Hz.
    pub min_hz: f32,
    /// Hz.
    pub max_hz: f32,
    /// At most this many peaks per frame (most prominent first).
    pub max_peaks: usize,
    /// A peak must stand this far above the median of its ±¼-octave neighbourhood. dB.
    pub min_prominence_db: f32,
    /// …and lie at most this far below the frame's strongest bin in range. dB.
    pub max_below_top_db: f32,
    /// A track continues to a peak within this distance of its predicted position. Octaves per hop.
    pub max_jump_oct: f32,
    /// A track dies after this long without a peak. Milliseconds.
    pub max_gap_ms: f32,
    /// A sweep's straight segment must last at least this long. Milliseconds.
    pub min_dur_ms: f32,
    /// …travel at least this far. Octaves.
    pub min_travel_oct: f32,
    /// …at least this fast. Octaves per second.
    pub min_slope_oct_s: f32,
    /// …and fit a line in log frequency with at most this RMS residual. Octaves.
    pub max_resid_oct: f32,
    /// Segments are fitted over at most this much track history. Seconds.
    pub fit_max_s: f32,
    /// Share of the segment's hops that must have a peak (tracks bridging gaps are less certain). 0..1.
    pub min_density: f32,
    /// Mean peak prominence over the segment must reach this. dB.
    pub min_mean_prominence_db: f32,
    /// A falling segment that ends below this frequency must have started above `kick_start_hz`
    /// (kick drums' pitch drops end low). Hz.
    pub kick_end_hz: f32,
    /// Hz.
    pub kick_start_hz: f32,
    /// Motion has stopped when the slope over the last `end_window_ms` falls below this × `min_slope_oct_s`.
    pub end_slope_ratio: f32,
    /// Milliseconds.
    pub end_window_ms: f32,
    /// A sweep ends after this long at the latest. Seconds.
    pub max_dur_s: f32,
    /// No new sweep starts within this of the previous end. Milliseconds.
    pub min_gap_ms: f32,
    /// Track noise/filter sweeps (the bump of the spectrum above its running average).
    pub noise_enabled: bool,
    /// Noise-path bands: from this frequency… Hz.
    pub noise_min_hz: f32,
    /// …to this frequency… Hz.
    pub noise_max_hz: f32,
    /// …this wide. Octaves.
    pub noise_band_oct: f32,
    /// Fast smoothing of the band powers. Milliseconds.
    pub noise_fast_ms: f32,
    /// Running average the bump is measured against. Seconds.
    pub noise_slow_s: f32,
    /// The bump must stand this far above the running average… dB.
    pub noise_min_excess_db: f32,
    /// …and this far above the median band's excess. dB.
    pub noise_min_contrast_db: f32,
    /// Noise sweeps: shortest straight segment. Milliseconds.
    pub noise_min_dur_ms: f32,
    /// Octaves.
    pub noise_min_travel_oct: f32,
    /// Octaves per second.
    pub noise_min_slope_oct_s: f32,
    /// Octaves.
    pub noise_max_resid_oct: f32,
    /// Octaves per hop.
    pub noise_max_jump_oct: f32,
    /// Like `end_window_ms`, for noise sweeps (the bump position is coarser). Milliseconds.
    pub noise_end_window_ms: f32,
    /// A sweep is never announced later than this after its start (slow paths confirm within it). Seconds.
    pub max_report_delay_s: f32,
    /// A sweep that continues in the same direction within this of the previous one's end extends it
    /// (the `SweepEnd` is held back this long). Milliseconds.
    pub merge_ms: f32,
    /// Slow tonal sweeps (risers, build-ups): shortest segment. Milliseconds.
    pub slow_min_dur_ms: f32,
    /// Octaves.
    pub slow_min_travel_oct: f32,
    /// Octaves per second.
    pub slow_min_slope_oct_s: f32,
    /// Octaves.
    pub slow_max_resid_oct: f32,
    /// Mean peak prominence. dB.
    pub slow_min_prominence_db: f32,
    /// Milliseconds.
    pub slow_end_window_ms: f32,
    /// Bass dives / power-downs: a longer FFT every few hops, peaks tracked in `bass_min_hz..bass_max_hz`.
    pub bass_enabled: bool,
    /// Bass FFT size at 48 kHz (scaled like `fft_size`). Power of two.
    pub bass_fft_size: usize,
    /// Bass FFT every this many hops.
    pub bass_every_hops: usize,
    /// Hz.
    pub bass_min_hz: f32,
    /// Hz.
    pub bass_max_hz: f32,
    /// Peaks per bass frame.
    pub bass_max_peaks: usize,
    /// Octaves per bass frame.
    pub bass_max_jump_oct: f32,
    /// Shortest bass segment (kick pitch drops are shorter). Milliseconds.
    pub bass_min_dur_ms: f32,
    /// Octaves.
    pub bass_min_travel_oct: f32,
    /// Octaves per second.
    pub bass_min_slope_oct_s: f32,
    /// Octaves.
    pub bass_max_resid_oct: f32,
    /// dB.
    pub bass_min_prominence_db: f32,
    /// Milliseconds.
    pub bass_end_window_ms: f32,
    /// A bass segment's second-half slope must be at least this × its first-half slope (a kick's pitch
    /// envelope decelerates sharply; a dive keeps going). Ratio.
    pub bass_min_late_slope_ratio: f32,
    /// Tonal sweeps that stay inside `vocal_min_hz..vocal_max_hz` must travel at least
    /// `vocal_min_travel_oct` (small sung scoops are not sweeps). Hz.
    pub vocal_min_hz: f32,
    /// Hz.
    pub vocal_max_hz: f32,
    /// Octaves.
    pub vocal_min_travel_oct: f32,
}

/// `[analysis.shapes]` (Phase 10): sounds segmented at onsets in a log-frequency spectrogram, isolated from
/// the running background, described by a pitch- and speed-invariant shape (dominant-frequency contour
/// relative to its start, envelope, spectral profile around the dominant), and clustered online into
/// `Shape { id, contour }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeConfig {
    /// Emit `Shape` events at all.
    pub enabled: bool,
    /// Log-frequency spectrogram range. Hz.
    pub min_hz: f32,
    /// Hz.
    pub max_hz: f32,
    /// Log-frequency bins per octave.
    pub bins_per_octave: usize,
    /// The background a sound is isolated from: per-bin median of this much audio before its onset. Seconds.
    pub background_s: f32,
    /// Foreground = power above this margin × the background. dB.
    pub background_margin_db: f32,
    /// Onsets this close to an open segment's start belong to it. Milliseconds.
    pub merge_ms: f32,
    /// Own onset detector (for tonal sounds the drum streams miss): the mean rise per log bin must
    /// exceed this… dB.
    pub onset_min_rise_db: f32,
    /// …and this × its median over the last second.
    pub onset_ratio: f32,
    /// A segment ends when its foreground level stays this far below its peak… dB.
    pub end_drop_db: f32,
    /// …for this long. Milliseconds.
    pub end_hold_ms: f32,
    /// A segment ends at the next onset when it has already decayed this far below its peak. dB.
    pub next_onset_drop_db: f32,
    /// Sounds shorter than this are not described. Milliseconds.
    pub min_dur_ms: f32,
    /// Sounds are described over at most this long (longer ones are cut here). Seconds.
    pub max_dur_s: f32,
    /// The sound's foreground peak must reach this relative to the background's total power. dB.
    pub min_salience_db: f32,
    /// The dominant component may jump at most this far between frames while a comparable peak stays
    /// near its previous position. Octaves.
    pub max_jump_oct: f32,
    /// A sound is tonal (its contour follows the dominant peak, else the foreground centroid) when the
    /// peak's median prominence over the ±1-octave median is at least this. dB.
    pub tonal_prominence_db: f32,
    /// Distance weights of the contour, envelope and spectral-profile parts.
    pub weight_contour: f32,
    /// See `weight_contour`.
    pub weight_envelope: f32,
    /// See `weight_contour`.
    pub weight_spectrum: f32,
    /// Contour differences are measured in units of this. Octaves.
    pub contour_scale_oct: f32,
    /// Envelope differences in units of this (envelope in 30 dB units). 0..1.
    pub envelope_scale: f32,
    /// Spectral-profile differences in units of this (profile in 30 dB units). 0..1.
    pub spectrum_scale: f32,
    /// Time warp the contour comparison tolerates: DTW band, in steps of the 16-point contour.
    pub dtw_band: usize,
    /// Durations may differ by this factor without penalty (speed invariance). Ratio ≥ 1.
    pub max_speed_ratio: f32,
    /// A sound joins the nearest cluster within this distance, else starts a new one.
    pub threshold: f32,
    /// Early recognition: a known shape matched from the sound's first part within this distance…
    pub prefix_threshold: f32,
    /// …and at least this much closer than to any other known shape…
    pub prefix_margin: f32,
    /// …once at least this much of it has been heard. Milliseconds.
    pub prefix_ms: f32,
    /// …and at least this share of the (stretched) template is covered. 0..1.
    pub prefix_min_frac: f32,
    /// Early matching is tried until this long after the start; later, the sound is reported when it ends. Milliseconds.
    pub report_by_ms: f32,
    /// A cluster gets an id after this many occurrences within `memory_s`.
    pub min_occurrences: usize,
    /// Seconds.
    pub memory_s: f32,
    /// Candidate clusters kept (at most 32 hold an id).
    pub candidates: usize,
    /// Leave out plain drum-loop hits: segments started by a kick/snare/hat onset that last less than
    /// `drum_max_ms`, and clusters that recur like a loop.
    pub exclude_drums: bool,
    /// Milliseconds.
    pub drum_max_ms: f32,
    /// …drum-triggered sounds that are noisy, and sounds whose dominant starts below this (a kick's body). Hz.
    pub drum_min_hz: f32,
    /// A cluster heard at least `loop_max` times within `loop_window_s` is a loop and is not reported. Seconds.
    pub loop_window_s: f32,
    /// See `loop_window_s`.
    pub loop_max: usize,
    /// Contours whose range is below this are flat. Octaves.
    pub flat_oct: f32,
}

/// `[analysis.sections]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionConfig {
    /// Sub must be absent at least this long before its return counts as `SubReturn`. Bars.
    pub sub_return_min_bars: f32,
    /// Tension above which a section counts as a build-up. 0..1.
    pub buildup_tension: f32,
    /// Shortest allowed section. Seconds (hysteresis against flapping).
    pub min_section_s: f32,
}

// ------------------------------------------------------------------------------------------ director

/// `[director]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectorConfig {
    /// Palette at start-up.
    pub palette: Palette,
    /// Mood crossfade time. Seconds.
    pub mood_crossfade_s: f32,
    /// Below this `tempo_conf`, beat-locked behaviour fades to purely reactive. 0..1.
    pub beat_lock_min_conf: f32,
    /// After a confident lock, keep trusting the beat clock for this many bars while the tempo is unchanged,
    /// even if `tempo_conf` sags (breakdowns), so the drop that follows still lands on the beat. Bars; 0 = off.
    pub beat_hold_bars: f32,
    /// Master brightness during breakdowns / build-ups (dynamics budgeting). 0..1.
    pub calm_master: f32,
    /// Master brightness in a steady groove (drops get 1.0). 0..1.
    pub groove_master: f32,
    /// Master brightness while the input is silent. 0..1.
    pub silence_master: f32,
    /// Strobe flash decay time constant. Seconds.
    pub flash_decay_s: f32,
    /// Requested strobe level when a drop lands (`DropStart`), before the `FlashLimiter`. 0..1.
    pub drop_flash_level: f32,
    /// Requested strobe level on beat-locked downbeats during a drop, before the `FlashLimiter`. 0..1.
    pub beat_flash_level: f32,
    /// When the beat clock is not locked: kicks at least this strong flash during a drop. 0..1 (> 1 disables).
    pub kick_flash_min_strength: f32,
    /// How many bars after a drop lands get downbeat flashes (beat-locked) or kick flashes (unlocked). Bars.
    pub drop_flash_bars: u32,
    /// `novelty.delta` above which the repetition ghosts shatter. Roughly 0..1.
    pub shatter_novelty: f32,
    /// Phase 10A: a late event's spawns start at `max(event.time, frame time − late_grace_ms)`, so the
    /// renderer shows (almost) their whole attack instead of skipping the part that is already past.
    /// Milliseconds, ≥ 0 (0 = every late spawn starts exactly at the frame that shows it).
    pub late_grace_ms: f32,
    /// Phase 10A: hit-driven quantities (bass body pulse, beam width / glow, zigzag and laser intensity,
    /// kick bloom) jump up at once and only spring back down. `false` = springs on the rise too (pre-10A).
    pub instant_attack: bool,
    /// Spring stiffness per visual parameter (critically damped). 1/s; higher = snappier.
    pub springs: SpringConfig,
    /// Phase 8: small-drum spotlights, split lasers and busyness; Phase 9: sound-driven sweeps.
    pub accents: AccentConfig,
    /// Phase 10E: impact flashes (`SubReturn`) and song changes. Optional (defaults apply).
    #[serde(default)]
    pub impact: DirectorImpactConfig,
}

/// `[director.impact]` (Phase 10E): what an impact (`SubReturn`) does. The flash still goes through the
/// FlashLimiter like every other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DirectorImpactConfig {
    /// Requested flash level at strength 1 (scaled by strength). 0..1; 0 = impacts never flash.
    pub flash_level: f32,
    /// At most one impact flash per this many bars, unless its strength ≥ `extreme_strength`.
    pub min_gap_bars: f32,
    /// Strength at which the rate limit is skipped. 0..1.
    pub extreme_strength: f32,
    /// An impact at least this strong is section-scale: it (re-)arms the drop-flash window. 0..1.
    pub section_strength: f32,
    /// Length of that window. Bars.
    pub window_bars: u32,
    /// A `Resume` after at least this much silence resets the Director's density / drop state (new song).
    /// Seconds; 0 = never.
    pub song_change_silence_s: f32,
}

impl Default for DirectorImpactConfig {
    fn default() -> Self {
        DirectorImpactConfig {
            flash_level: 1.0,
            min_gap_bars: 2.0,
            extreme_strength: 0.95,
            section_strength: 0.9,
            window_bars: 1,
            song_change_silence_s: 1.5,
        }
    }
}

/// `[director.accents]` (Phase 8): spotlights for small drums, split lasers for motifs and accented hats,
/// and the busyness measure that scales them. Gaps are per-kind rate limits between spawns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccentConfig {
    /// Window of the smoothed hit rate (all percussive events + pattern hits). Seconds, > 0.
    pub busy_window_s: f32,
    /// Hits per beat that count as fully busy (busyness 1). > 0.
    pub busy_hits_per_beat: f32,
    /// Snares weaker than this are ghost snares and get a spotlight (on top of their zigzag). 0..1.
    pub ghost_snare_max_strength: f32,
    /// Busyness above which ordinary hats also get spotlights. 0..1 (> 1 disables).
    pub hat_spot_busy: f32,
    /// Minimum gap between spotlights when not busy / fully busy. Beats (stretched up to 3× in calm sections).
    pub spot_gap_beats_idle: f32,
    /// See `spot_gap_beats_idle`. Beats.
    pub spot_gap_beats_busy: f32,
    /// Hard cap on spotlights. Per second, > 0.
    pub spot_max_per_s: f32,
    /// Busyness above which accented hats and hat pattern hits become split lasers. 0..1 (> 1 disables).
    pub split_busy_min: f32,
    /// Hats at least this strong count as accented. 0..1.
    pub split_hat_strength: f32,
    /// Minimum gap between hat split lasers when just busy / fully busy. Beats.
    pub split_gap_beats_idle: f32,
    /// See `split_gap_beats_idle`. Beats.
    pub split_gap_beats_busy: f32,
    /// Hard cap on split lasers (hats and motifs together). Per second, > 0.
    pub split_max_per_s: f32,
    /// Minimum gap between split lasers of the same motif. Beats.
    pub motif_gap_beats: f32,
    /// Phase 9 sweeps (driven by `SweepStart` / `SweepEnd`): brightness at strength 0 / 1. 0..1.
    pub sweep_intensity_min: f32,
    /// See `sweep_intensity_min`. 0..1.
    pub sweep_intensity_max: f32,
    /// Beam count at strength 0 / 1. 0..8.
    pub sweep_count_min: f32,
    /// See `sweep_count_min`. 0..8.
    pub sweep_count_max: f32,
    /// Swing rate at strength 0 / 1 (sign from the sweep's direction). Cycles per bar, > 0.
    pub sweep_speed_min: f32,
    /// See `sweep_speed_min`. Cycles per bar.
    pub sweep_speed_max: f32,
    /// Angular range of each beam at strength 0 / 1. Radians, 0..π.
    pub sweep_spread_min: f32,
    /// See `sweep_spread_min`. Radians.
    pub sweep_spread_max: f32,
    /// How much intensity and speed build while a sweep holds (× (1 + build) after `sweep_build_s`). ≥ 0.
    pub sweep_build: f32,
    /// Time to reach the full build. Seconds, > 0.
    pub sweep_build_s: f32,
    /// Safety net: a sweep with no `SweepEnd` switches off this long after it started. Seconds, > 0.
    pub sweep_max_s: f32,
    /// Shortest flash: a `SweepEnd` that arrives sooner after the switch-on waits until this. Seconds, ≥ 0.
    pub sweep_min_on_s: f32,
    /// Intensity multiplier in fully calm sections (breakdowns are a bit gentler). 0..1.
    pub sweep_calm_gain: f32,
    /// Phase 9 spot beams (`SpawnKind::SpotBeam`): snares at least this strong fire one (outside calm
    /// sections). 0..1 (> 1 disables).
    pub beam_snare_strength: f32,
    /// Snare pattern hits at least this strong on a backbeat slot fire one. 0..1 (> 1 disables).
    pub beam_pattern_strength: f32,
    /// Snares / pattern hits fire spot beams only while the calm mood weight is at most this. 0..1.
    pub beam_calm_max: f32,
    /// Minimum gap between spot beams when not busy / fully busy. Beats (stretched up to 3× in calm sections).
    pub beam_gap_beats_idle: f32,
    /// See `beam_gap_beats_idle`. Beats.
    pub beam_gap_beats_busy: f32,
    /// Hard cap on spot beams. Per second, > 0.
    pub beam_max_per_s: f32,
    /// Phase 10D density gate. Busyness at which gating starts (density 0 below, 1 at busyness 1). 0..1.
    pub gate_busy_min: f32,
    /// Clutter: the share of real hits that land on 16th slots the groove does *not* hit regularly (less
    /// than half as often as the stream's most-hit slot, over `scatter_bars`). Density rises from 0 at `scatter_min` to full at
    /// `scatter_max` (times the busyness term), so a busy but regular groove (Halcyon) stays ungated. 0..1.
    pub scatter_min: f32,
    /// See `scatter_min`. 0..1.
    pub scatter_max: f32,
    /// Memory of the per-slot hit counts. Bars.
    pub scatter_bars: f32,
    /// At full density an accent needs a strength above this running percentile of its stream's recent
    /// hit strengths (so only the top hits fire). 0..1 (0 = off).
    pub gate_percentile: f32,
    /// Recent hit strengths per stream for that percentile. Count, 4..64.
    pub gate_history: usize,
    /// With a locked beat clock, a hit this close to a beat or an 8th is on the grid. Milliseconds.
    pub grid_tol_ms: f32,
    /// At full density an off-grid hit fires an accent only above this running percentile (exceptionally
    /// strong); otherwise it drives only subtle things (zigzag, laser flicks, beam jitter). 0..1.
    pub offgrid_percentile: f32,
    /// Most accents (flares, spotlights, spot beams, split lasers) on screen at once: sparse / dense. Count.
    pub max_active_sparse: u32,
    /// See `max_active_sparse`. Count.
    pub max_active_dense: u32,
    /// How long an accent counts as on screen for that cap. Seconds.
    pub active_s: f32,
    /// The groove's anchors, a kick on a beat and a snare on a backbeat (locked clock), skip the density
    /// gate and the cap, and a backbeat snare at least this strong always gets its spot beam (same slot →
    /// same beam every bar). 0..1 (> 1 = no anchor beams).
    pub anchor_beam_strength: f32,
    /// A real onset within this of a pattern hit of the same stream (a prediction fired ahead) is merged
    /// into it: impulse = max of both, no second spawn. Milliseconds.
    pub merge_ms: f32,
}

/// `[director.springs]`: critically damped spring stiffness (angular frequency), 1/s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpringConfig {
    /// Lasers: snappy.
    pub lasers: f32,
    /// Zigzags.
    pub zigzag: f32,
    /// Scope and Lissajous.
    pub trace: f32,
    /// Bass body.
    pub bass_body: f32,
    /// Glow, bloom and phosphor: slow.
    pub glow: f32,
    /// Colours / palette crossfades.
    pub color: f32,
}

// ------------------------------------------------------------------------------------------ flash

/// `[flash]`: photosensitivity safety (CLAUDE.md rule 6). Honoured by the one `FlashLimiter`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlashConfig {
    /// Master strobe switch. `false` = no strobes or full-screen flashes anywhere.
    pub strobe_enabled: bool,
    /// Maximum flashes per second (any rolling 1 s window). Default 3.
    pub max_per_second: f32,
    /// Maximum frame-to-frame change in mean screen luminance from a flash. Fraction 0..1.
    pub max_luminance_change: f32,
    /// A flash covering more than this fraction of the screen counts as "large-area" and is capped. 0..1.
    pub large_area_fraction: f32,
    /// Flash level ceiling. 0..1.
    pub max_level: f32,
    /// Apply the brightness limits: `max_luminance_change` (frame-to-frame and large-area) and the
    /// `max_level` ceiling. `false` (not recommended: a risk for photosensitive viewers) lets flashes
    /// reach full level at once. Default `true`.
    #[serde(default = "yes")]
    pub limit_brightness: bool,
    /// Apply the `max_per_second` rolling window. `false` (not recommended: a risk for photosensitive
    /// viewers) leaves only the limiter's technical ceiling (one flash onset per frame, 32 per second).
    /// Default `true`.
    #[serde(default = "yes")]
    pub limit_rate: bool,
}

fn yes() -> bool {
    true
}

// ------------------------------------------------------------------------------------------ palettes

/// `[palettes.*]`: colours per [`Palette`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palettes {
    /// `[palettes.phosphor_green]`
    pub phosphor_green: PaletteColors,
    /// `[palettes.amber]`
    pub amber: PaletteColors,
    /// `[palettes.prodigy]`
    pub prodigy: PaletteColors,
    /// `[palettes.mono_white]`
    pub mono_white: PaletteColors,
}

impl Palettes {
    /// Colours of one palette.
    pub fn get(&self, p: Palette) -> &PaletteColors {
        match p {
            Palette::PhosphorGreen => &self.phosphor_green,
            Palette::Amber => &self.amber,
            Palette::Prodigy => &self.prodigy,
            Palette::MonoWhite => &self.mono_white,
        }
    }
}

// ------------------------------------------------------------------------------------------ render

/// `[render]`: base values the Director modulates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderConfig {
    /// Gaussian beam width (1σ) at 1080p. Pixels.
    pub beam_width_px: f32,
    /// Beam brightness constant k.
    pub beam_k: f32,
    /// Minimum segment length ε. Fraction of the screen height.
    pub beam_min_seg_len: f32,
    /// Phosphor fast τ. Seconds.
    pub phosphor_tau_fast: f32,
    /// Phosphor slow τ range: used when `flow` is 0. Seconds.
    pub phosphor_tau_slow_min: f32,
    /// Phosphor slow τ range: used when `flow` is 1. Seconds.
    pub phosphor_tau_slow_max: f32,
    /// Share of light in the slow component. 0..1.
    pub phosphor_slow_mix: f32,
    /// Bloom mip levels.
    pub bloom_levels: u32,
    /// Base post strengths (`[render.post]`), same meaning as `SceneParams::post`.
    pub post: crate::scene::Post,
    /// Stereoscopic 3D: a picture for each eye. Not in edge mode.
    pub stereo: StereoMode,
    /// How deep the 3D is: 1 = comfortable. 0.05..5.
    pub stereo_strength: f32,
    /// 3D: what appears at the screen, as a share of the way from the eyes to the scope. 0.3..1.5.
    pub stereo_screen: f32,
    /// Hot-reload `.wgsl` files (debug builds only).
    pub hot_reload_shaders: bool,
    /// Phase 14 stage light look (`[render.stage]`).
    #[serde(default)]
    pub stage: StageRenderConfig,
}

/// `[render.stage]`: the look of the Phase 14 stage light (lights through haze). See docs/history/PHASE14A.md.
/// Gains are relative to the renderer's calibrated defaults (1 = default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StageRenderConfig {
    /// Brightness of moving-head and wash beams in the haze. ≥ 0.
    pub beam_gain: f32,
    /// Brightness of laser beams in the haze. ≥ 0.
    pub laser_gain: f32,
    /// Brightness of the fixtures' lenses. ≥ 0.
    pub lens_gain: f32,
    /// Glare around a lens or laser aperture that points at the viewer. ≥ 0.
    pub glare: f32,
    /// Light the beams spill onto the screen where they hit it (z = 0). ≥ 0.
    pub spill: f32,
    /// Laser sparkle where the haze is densest. ≥ 0.
    pub sparkle: f32,
    /// How much the haze billows: 0 = a uniform glow, 1 = strong structure. 0..1.
    pub haze_contrast: f32,
    /// Forward scattering of the haze (Henyey-Greenstein g): how much brighter a beam is when it points
    /// towards the viewer. 0..0.9.
    pub forward_scatter: f32,
    /// Laser beam core diameter. Millimetres.
    pub laser_width_mm: f32,
    /// Share of the hot parts of the stage light (lenses, laser cores) that feeds the bloom (glow, halation). 0..2.
    pub bloom: f32,
    /// Frame rate the `auto` quality tier aims to hold. Frames per second.
    pub auto_target_fps: f32,
}

impl Default for StageRenderConfig {
    fn default() -> Self {
        StageRenderConfig {
            beam_gain: 1.0,
            laser_gain: 1.0,
            lens_gain: 1.0,
            glare: 1.0,
            spill: 1.0,
            sparkle: 1.0,
            haze_contrast: 0.9,
            forward_scatter: 0.45,
            laser_width_mm: 3.0,
            bloom: 0.6,
            auto_target_fps: 60.0,
        }
    }
}

// ------------------------------------------------------------------------------------------ display

/// Display mode (PLAN §3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMode {
    /// Borderless fullscreen on `display.monitor`.
    Fullscreen,
    /// Four click-through strip windows around the screen edge.
    Edge,
    /// Normal window, for debugging.
    Windowed,
}

/// A screen edge for edge mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// Top strip.
    Top,
    /// Bottom strip.
    Bottom,
    /// Left strip.
    Left,
    /// Right strip.
    Right,
}

/// `[display]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayConfig {
    /// Start-up mode.
    pub mode: DisplayMode,
    /// Monitor index for fullscreen / edge modes (0 = primary).
    pub monitor: usize,
    /// Show the egui debug overlay at start-up.
    pub debug_overlay: bool,
    /// Edge mode settings.
    pub edge: EdgeConfig,
    /// After this long silent, drop to `idle_fps` and dim. Seconds.
    pub idle_after_s: f32,
    /// Frame rate while idle. Frames per second.
    pub idle_fps: f32,
    /// Brightness multiplier while idle. 0..1.
    pub idle_dim: f32,
    /// Phase 10A: swapchain present mode preference.
    pub present_mode: PresentPreference,
    /// Phase 10A: most frames queued between the app and the display (wgpu
    /// `desired_maximum_frame_latency`). 1..=3; 1 = lowest latency.
    pub frame_latency: u32,
    /// Phase 10A: frame cap when the present mode doesn't wait for vsync (mailbox). Frames per second;
    /// 0 = twice the monitor's refresh rate.
    pub max_fps: f32,
}

/// Swapchain present mode preference (Phase 10A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentPreference {
    /// Mailbox if the surface supports it (newest frame wins at each vblank; the app paces itself at
    /// `max_fps`), else FIFO-relaxed, else vsync.
    LowLatency,
    /// Plain vsync (FIFO), the pre-10A behaviour.
    Vsync,
}

/// `[display.edge]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeConfig {
    /// Strip thickness. Pixels (physical).
    pub thickness_px: u32,
    /// Which edges get a strip.
    pub edges: Vec<Edge>,
    /// Brightness ceiling in edge mode. 0..1.
    pub intensity_cap: f32,
    /// Pause while a fullscreen app has focus.
    pub pause_when_fullscreen_app: bool,
}

// ------------------------------------------------------------------------------------------ hotkeys

/// `[hotkeys]`: accelerator strings in `global-hotkey` syntax (e.g. `"Ctrl+Alt+M"`). Empty = unbound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HotkeyConfig {
    /// Cycle display mode.
    pub cycle_mode: String,
    /// Toggle strobe on/off.
    pub toggle_strobe: String,
    /// Toggle the debug overlay.
    pub toggle_debug: String,
    /// Next palette.
    pub next_palette: String,
    /// Tempo ×2 (fix an octave error by hand).
    pub tempo_double: String,
    /// Tempo ÷2.
    pub tempo_half: String,
}

/// Render quality of the stage (volumetric) light show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowQuality {
    /// Chosen from the GPU and adjusted by frame time.
    #[default]
    Auto,
    /// Integrated / entry GPUs.
    Low,
    /// The target for an MX450-class GPU at 1080p, 60 fps.
    Medium,
    /// Desktop GPUs.
    High,
}

/// Rig layout preset. Phase 14G: the rig itself comes from [`RigPlacement`] (`[show.rig]`); these names
/// are quick-fill presets for it ([`RigPlacement::preset`]), used by the panel's preset buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigLayout {
    /// A few lasers and moving heads on one truss.
    Minimal,
    /// Club rig: front truss of moving heads, lasers on the floor and truss, washes.
    #[default]
    Club,
    /// Arena rig: more of everything, two trusses.
    Arena,
}

/// Phase 14G: what hangs at one rig position: how many of each fixture kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RigSlot {
    /// Moving-head spotlights (sharp beams that pan and tilt).
    pub spotlights: u8,
    /// Laser projectors.
    pub lasers: u8,
    /// Blinders / flash lamps facing the viewer (twinkly straight-on flashes).
    pub blinders: u8,
    /// Washes (wide soft cones; on the floor they uplight the screen).
    pub washes: u8,
}

impl RigSlot {
    /// Fixtures in this slot.
    pub fn total(&self) -> usize {
        self.spotlights as usize
            + self.lasers as usize
            + self.blinders as usize
            + self.washes as usize
    }
}

/// Phase 14G: `[show.rig]`: which fixtures hang where. Positions, in world terms (see `osc_core::rig`):
/// `top` = the main truss above the screen; `front` = a second truss nearer the viewer (parallax);
/// `floor` = along the bottom of the stage, aimed up; `sides` = a tower each side of the screen
/// (mirrored: the counts are per side, so they count twice). Each position spreads its fixtures evenly
/// across its width, kinds interleaved symmetrically. At most [`RigPlacement::MAX_PER_KIND`] of a kind
/// per slot; more than [`crate::rig::RECOMMENDED_FIXTURES`] in all is allowed but not recommended (slower).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RigPlacement {
    /// Main truss above the screen.
    pub top: RigSlot,
    /// Front truss, nearer the viewer.
    pub front: RigSlot,
    /// Floor, along the bottom, aimed up.
    pub floor: RigSlot,
    /// Side towers (per side; mirrored).
    pub sides: RigSlot,
}

impl RigPlacement {
    /// Most fixtures of one kind in one slot.
    pub const MAX_PER_KIND: u8 = 12;

    /// Fixtures in the whole rig (sides count twice).
    pub fn total(&self) -> usize {
        self.top.total() + self.front.total() + self.floor.total() + 2 * self.sides.total()
    }

    /// The quick-fill presets.
    pub fn preset(layout: RigLayout) -> RigPlacement {
        let s = |spotlights, lasers, blinders, washes| RigSlot {
            spotlights,
            lasers,
            blinders,
            washes,
        };
        match layout {
            RigLayout::Minimal => RigPlacement {
                top: s(2, 0, 2, 0),
                front: s(0, 0, 0, 0),
                floor: s(2, 2, 0, 0),
                sides: s(0, 0, 0, 0),
            },
            RigLayout::Club => RigPlacement::default(),
            // The recommended 24: a second (front) truss of heads and blinders, and a head on each side tower.
            RigLayout::Arena => RigPlacement {
                top: s(6, 2, 0, 0),
                front: s(2, 0, 4, 0),
                floor: s(4, 2, 0, 2),
                sides: s(1, 0, 0, 0),
            },
        }
    }
}

impl Default for RigPlacement {
    /// The Club rig: spotlights and lasers on the truss, flash lamps on the front truss, spotlights,
    /// lasers and uplights on the floor.
    fn default() -> Self {
        let s = |spotlights, lasers, blinders, washes| RigSlot {
            spotlights,
            lasers,
            blinders,
            washes,
        };
        RigPlacement {
            top: s(6, 2, 0, 2),
            front: s(0, 0, 4, 0),
            floor: s(4, 2, 0, 2),
            sides: s(0, 0, 0, 0),
        }
    }
}

/// `[show]`: Phase 14 light show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShowConfig {
    /// Stage (default) / hybrid / scope / classic.
    pub style: crate::rig::ShowStyle,
    /// Legacy (pre-14G): the preset last applied to `rig`. Not read by the desk; kept so older settings
    /// files load and so the panel can show which preset (if any) the rig matches.
    pub layout: RigLayout,
    /// Phase 14G: where the fixtures go (`[show.rig]`).
    pub rig: RigPlacement,
    /// Stage render quality.
    pub quality: ShowQuality,
    /// How much the lights move, 0..1.5 (1 = default).
    pub movement: f32,
    /// Overall light level, 0..1.5 (1 = default).
    pub energy: f32,
    /// Haze density, 0..1.
    pub fog: f32,
    /// Light-show level in edge mode, 0..1 (toned down so the desktop shows through).
    pub edge_intensity: f32,
    /// Phase 14B: the lighting desk's tunables (`[show.desk]`).
    pub desk: DeskConfig,
    /// Phase 14E: each built-in palette's show colours (`[show.colors.<palette>]`).
    pub colors: ShowPalettes,
    /// Phase 15: the Oscilliscape style (`[show.scape]`).
    pub scape: ScapeConfig,
}

/// `[show.scape]`: Phase 15, the Oscilliscape style. All 0..1.5 with 1 = default, unless noted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScapeConfig {
    /// Overall brightness.
    pub brightness: f32,
    /// Orb size.
    pub orb_size: f32,
    /// How much the orbs travel and dance.
    pub motion: f32,
    /// Lightning between orbs on harsh and heavy moments (0 = none).
    pub lightning: f32,
    /// Soft links, motes and floating on gentle moments (0 = none).
    pub softness: f32,
    /// The phosphor ground the orbs float over (0 = none).
    pub landscape: f32,
}

impl Default for ScapeConfig {
    fn default() -> Self {
        ScapeConfig {
            brightness: 1.0,
            orb_size: 1.0,
            motion: 1.0,
            lightning: 1.0,
            softness: 1.0,
            landscape: 1.0,
        }
    }
}

/// Phase 14E: the light show's colours for one built-in palette: per fixture group, 1–4 saturated colours
/// that the desk alternates and chases through (changing on look changes and phrase boundaries).
/// Linear RGB. A custom colour preset's element colours override these (Lasers / SplitLaser → lasers,
/// SpotBeam / Spotlight → heads, Accent → washes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShowColorSet {
    /// Laser colours (floor and truss lasers).
    pub lasers: Vec<[f32; 3]>,
    /// Moving-head colours.
    pub heads: Vec<[f32; 3]>,
    /// Wash and uplight colours (deep washes).
    pub washes: Vec<[f32; 3]>,
}

impl Default for ShowColorSet {
    fn default() -> Self {
        ShowPalettes::default().phosphor_green
    }
}

/// `[show.colors]`: Phase 14E show colours per built-in palette.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShowPalettes {
    /// `[show.colors.phosphor_green]`
    pub phosphor_green: ShowColorSet,
    /// `[show.colors.amber]`
    pub amber: ShowColorSet,
    /// `[show.colors.prodigy]`
    pub prodigy: ShowColorSet,
    /// `[show.colors.mono_white]`
    pub mono_white: ShowColorSet,
}

impl ShowPalettes {
    /// The show colours of one palette.
    pub fn get(&self, p: Palette) -> &ShowColorSet {
        match p {
            Palette::PhosphorGreen => &self.phosphor_green,
            Palette::Amber => &self.amber,
            Palette::Prodigy => &self.prodigy,
            Palette::MonoWhite => &self.mono_white,
        }
    }
}

impl Default for ShowPalettes {
    fn default() -> Self {
        let set = |l: &[[f32; 3]], h: &[[f32; 3]], w: &[[f32; 3]]| ShowColorSet {
            lasers: l.to_vec(),
            heads: h.to_vec(),
            washes: w.to_vec(),
        };
        // Keep in step with config/default.toml.
        ShowPalettes {
            phosphor_green: set(
                &[[0.02, 1.0, 0.06], [0.0, 0.9, 0.55], [0.06, 0.3, 1.0]],
                &[[0.85, 0.95, 1.0], [0.0, 0.75, 1.0], [1.0, 0.04, 0.55]],
                &[[0.0, 0.2, 1.0], [0.0, 0.85, 0.2], [0.3, 0.0, 1.0]],
            ),
            amber: set(
                &[[1.0, 0.02, 0.0], [1.0, 0.3, 0.0], [0.02, 1.0, 0.05]],
                &[[1.0, 0.5, 0.06], [1.0, 0.88, 0.65], [1.0, 0.08, 0.02]],
                &[[1.0, 0.1, 0.0], [0.75, 0.0, 0.12], [1.0, 0.35, 0.0]],
            ),
            prodigy: set(
                &[[0.02, 1.0, 0.04], [1.0, 0.0, 0.03], [0.08, 0.2, 1.0]],
                &[
                    [1.0, 0.0, 0.6],
                    [0.0, 0.8, 1.0],
                    [0.95, 0.95, 1.0],
                    [1.0, 0.42, 0.0],
                ],
                &[[0.45, 0.0, 1.0], [1.0, 0.0, 0.12], [0.0, 0.18, 1.0]],
            ),
            mono_white: set(
                &[[0.9, 0.95, 1.0], [0.25, 0.5, 1.0]],
                &[[1.0, 1.0, 1.0], [0.7, 0.82, 1.0]],
                &[[0.15, 0.3, 1.0], [0.55, 0.65, 1.0]],
            ),
        }
    }
}

/// `[show.desk]`: Phase 14B lighting-desk tunables (physics, modulators, pushes, choreography).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DeskConfig {
    /// Unused since Phase 14F (heads move with eased preset moves, not a spring); kept so older settings
    /// files still load.
    pub head_freq_hz: f32,
    /// Unused since Phase 14F (moves never overshoot); kept so older settings files still load.
    pub head_damping: f32,
    /// Moving-head maximum angular speed: a move is stretched so it never goes faster. rad/s.
    pub head_max_speed: f32,
    /// Unused since Phase 14F; kept so older settings files still load.
    pub head_max_accel: f32,
    /// Phase 14F: a head's move between presets takes this many beats (then it holds still). Phase 14G:
    /// rounded up to whole 8th notes (a move starts on an 8th and lands on the beat), longer if the
    /// speed limit needs it.
    pub move_beats: f32,
    /// Phase 14F: a laser beam's move (converge, split, cross, scan) takes this many beats.
    pub galvo_move_beats: f32,
    /// Phase 14F: in a ripple, each head / beam starts its move this many beats after its neighbour.
    pub ripple_beats: f32,
    /// Phase 14F: a laser stays lit this many beats after its move lands, then decays to black.
    pub hold_beats: f32,
    /// Phase 16: beats between laser moves at least, when the lasers lead. 1..16.
    pub laser_beats: u32,
    /// Phase 16: …and when they support the heads. 1..16.
    pub laser_support_beats: u32,
    /// Phase 16: the share of the time between moves a laser sheet (liquid sky, bass wave) is lit. 0..1.
    pub laser_sheet_share: f32,
    /// Phase 14F: the tunnel's cone opens by this much at full bass. Radians.
    pub tunnel_spread: f32,
    /// Laser pattern (galvo) smoothing natural frequency. Hz.
    pub galvo_hz: f32,
    /// Dimmer attack. Milliseconds.
    pub dimmer_attack_ms: f32,
    /// Dimmer release for heads and lasers. Milliseconds.
    pub dimmer_release_ms: f32,
    /// Dimmer release for washes. Milliseconds.
    pub wash_release_ms: f32,
    /// Unused since Phase 14F (no idle motion: fixtures hold still between moves); kept for old files.
    pub idle_motion: f32,
    /// Unused since Phase 14F (dark fixtures are at 0, no idle glow); kept for old files.
    pub idle_level: f32,
    /// Kick: floor-laser dimmer push, 0..1.
    pub kick_push: f32,
    /// Kick: tunnel-radius kick (added to the spread, radians).
    pub tunnel_kick: f32,
    /// Snare / clap: head dimmer hit, 0..1.
    pub snare_push: f32,
    /// Unused since Phase 14F (no laser flicker); kept so older settings files still load.
    pub hat_twinkle: f32,
    /// A hit's bump (snap on) decays to black with this time constant. Milliseconds.
    pub push_decay_ms: f32,
    /// Unused since Phase 14F (no aim shake); kept so older settings files still load.
    pub shake_rad: f32,
    /// Unused since Phase 14F (no twitches); kept so older settings files still load.
    pub twitch_rad: f32,
    /// Unused since Phase 14F (beam counts are per look); kept so older settings files still load.
    pub rays_per_stream: f32,
    /// Unused since Phase 14F; kept so older settings files still load.
    pub min_rays: f32,
    /// Impact (SubReturn): converge time, then fan-out time. Beats.
    pub converge_beats: f32,
    /// Impact fan-out, in beats.
    pub fanout_beats: f32,
    /// Haze puff decay time constant on a drop. Seconds.
    pub puff_decay_s: f32,
    /// A look lasts at least this many bars.
    pub look_min_bars: u32,
    /// A look lasts at most this many bars.
    pub look_max_bars: u32,
    /// How many recent looks the anti-repetition memory remembers.
    pub memory: u32,
    /// A section change waits until the current look has held this many bars (section detectors flap).
    pub section_hold_bars: u32,
    /// A drop look holds at least this many bars; a repeated drop within them only puffs the haze.
    pub drop_hold_bars: u32,
    /// Edge mode: how strongly beams are steered out towards the screen edges, 0..1.
    pub edge_bias: f32,
    /// Washes take this much of the background colour (the rest is the accent), 0..1.
    pub wash_background_mix: f32,
    /// Sound-rule tints hold for this long before fading. Milliseconds.
    pub tint_hold_ms: f32,
    /// Tempo used for the internal clock when the beat clock is not locked. BPM.
    pub free_bpm: f32,
    /// Phase 14E density budget: how hard the show is driven (0..1) per section, in `Section` order
    /// (intro, groove, breakdown, build-up, drop, outro), before loudness, tension and calm.
    pub section_drive: [f32; 6],
    /// Drive added at full loudness (intro, groove, breakdown, outro).
    pub loud_drive: f32,
    /// Drive added at full tension (build-ups, or any non-drop section while the tension is high).
    pub tension_drive: f32,
    /// Calm music (high flow, low harshness, few onset streams, moderate tempo) cuts the drive by this
    /// much at full calm (and slows the motion), 0..1.
    pub calm_cut: f32,
    /// Budget curve: (drive, share of the rig lit) points, piecewise linear. Fixtures outside the budget
    /// are dark (no idle glow).
    pub budget_curve: Vec<[f32; 2]>,
    /// Fewest fixtures kept lit (the ambient ones), 0..4.
    pub budget_min: f32,
    /// After a drop or a sub return the full rig is up for this many bars.
    pub surge_bars: f32,
    /// Pre-drop dip: the rig pulls down at the end of a building bar once the tension reaches this, 0..1.
    pub dip_tension: f32,
    /// Pre-drop dip: how many beats before the downbeat the rig pulls down.
    pub dip_beats: f32,
    /// Pre-drop dip depth (1 = blackout), 0..1.
    pub dip_depth: f32,
    /// Show colours step to the next colour every this many bars (and on every look change).
    pub color_phrase_bars: u32,
    /// Wash and uplight level (washes light large areas: keep them deep and low), 0..1.
    pub wash_level: f32,
    /// Phase 14G: blinders: a snare (or hat / onset / pattern hit in a busy passage) at least this strong
    /// flashes a lamp, where no runs or beat patterns play (calm or quiet music), 0..1.
    pub blinder_accent: f32,
    /// Phase 14G: blinder flash level, 0..1 (impacts flash at 1; the FlashLimiter's `max_level` caps both).
    pub blinder_level: f32,
    /// Phase 14G: a blinder flash fades to black over about this long. Milliseconds.
    pub blinder_decay_ms: f32,
    /// Phase 14G: blinder twinkle: a lit lamp shimmers by up to ± this share of its level, 0..0.15.
    pub blinder_twinkle: f32,
    /// Phase 14G: at least this long between blinder flashes the desk asks for (impacts excepted; the
    /// FlashLimiter's rate limit applies on top). Milliseconds.
    pub blinder_gap_ms: f32,
    /// Phase 14G: blinders flash only while the show's drive is at least this, 0..1 (impacts excepted).
    pub blinder_min_drive: f32,
    /// Phase 14G: blinder colour (linear RGB; warm tungsten white). A custom preset's Blinders
    /// colour, else its Spotlight colour, overrides it.
    pub blinder_color: [f32; 3],
    /// Phase 14G-1b: blinders ask less often in calm music and quiet sections: the gap between asks is
    /// multiplied by 1 + this × calm (and by 1 + this in intros, breakdowns and outros). ≥ 0.
    pub blinder_calm_slow: f32,
    /// Phase 15B: runs (lamps lit in quick succession) start when the drums get busier than usual and
    /// reach this many weighted hits a second (a snare counts 1, a kick or hat half). Lower = more runs.
    pub blinder_run_density: f32,
    /// Phase 15B: a run lasts at most this many bars. 0 = no runs.
    pub blinder_run_bars: u32,
    /// Phase 15B: blinders play along with the drums while the bass level is at least this, 0..1.
    pub blinder_beat_bass: f32,
    /// Phase 15B: a beat pattern lasts at most this many bars. 0 = no beat patterns.
    pub blinder_beat_bars: u32,
    /// Phase 15B: bars of rest after a beat pattern (a drop or a returning bassline cuts it short).
    pub blinder_rest_bars: u32,
    /// Phase 15B: no runs or beat patterns in music calmer than this (1 = calmest), 0..1.
    pub blinder_calm_max: f32,
    /// Phase 15B: a run or beat pattern holds its lamps lit this long for the next hit, then they fade. ms.
    pub blinder_hold_ms: f32,
    /// Phase 14G-1b: a lit head move holds lit this many beats after it lands, then fades.
    pub head_hold_beats: f32,
    /// Phase 14G-1b: level of a lit head move, 0..1.
    pub head_glow: f32,
    /// Phase 14G-1b: a lit move lights at most this share of the density budget's fixtures (at least
    /// a pair), 0..1.
    pub head_lit_share: f32,
}

impl Default for DeskConfig {
    fn default() -> Self {
        DeskConfig {
            head_freq_hz: 1.4,
            head_damping: 1.0,
            head_max_speed: 9.0,
            head_max_accel: 40.0,
            move_beats: 0.5,
            galvo_move_beats: 0.125,
            ripple_beats: 0.0625,
            hold_beats: 0.35,
            laser_beats: 2,
            laser_support_beats: 4,
            laser_sheet_share: 0.5,
            tunnel_spread: 0.4,
            galvo_hz: 7.0,
            dimmer_attack_ms: 6.0,
            dimmer_release_ms: 160.0,
            wash_release_ms: 650.0,
            idle_motion: 0.15,
            idle_level: 0.12,
            kick_push: 0.65,
            tunnel_kick: 0.22,
            snare_push: 0.9,
            hat_twinkle: 0.35,
            push_decay_ms: 80.0,
            shake_rad: 0.035,
            twitch_rad: 0.06,
            rays_per_stream: 4.5,
            min_rays: 3.0,
            converge_beats: 1.0,
            fanout_beats: 3.0,
            puff_decay_s: 2.5,
            look_min_bars: 8,
            look_max_bars: 12,
            memory: 6,
            section_hold_bars: 2,
            drop_hold_bars: 8,
            edge_bias: 0.6,
            wash_background_mix: 0.25,
            tint_hold_ms: 180.0,
            free_bpm: 120.0,
            section_drive: [0.08, 0.45, 0.04, 0.3, 0.72, 0.08],
            loud_drive: 0.2,
            tension_drive: 0.55,
            calm_cut: 0.55,
            budget_curve: vec![[0.0, 0.07], [0.3, 0.22], [0.7, 0.55], [1.0, 1.0]],
            budget_min: 1.0,
            surge_bars: 4.0,
            dip_tension: 0.4,
            dip_beats: 2.0,
            dip_depth: 0.97,
            color_phrase_bars: 8,
            wash_level: 0.55,
            blinder_accent: 0.75,
            blinder_level: 0.9,
            blinder_decay_ms: 120.0,
            blinder_twinkle: 0.15,
            blinder_gap_ms: 450.0,
            blinder_min_drive: 0.2,
            blinder_color: [1.0, 0.8, 0.55],
            blinder_calm_slow: 5.0,
            blinder_run_density: 3.6,
            blinder_run_bars: 4,
            blinder_beat_bass: 0.5,
            blinder_beat_bars: 8,
            blinder_rest_bars: 8,
            blinder_calm_max: 0.3,
            blinder_hold_ms: 600.0,
            head_hold_beats: 1.25,
            head_glow: 0.8,
            head_lit_share: 0.6,
        }
    }
}

impl Default for ShowConfig {
    fn default() -> Self {
        ShowConfig {
            style: crate::rig::ShowStyle::Stage,
            layout: RigLayout::Club,
            rig: RigPlacement::default(),
            quality: ShowQuality::Auto,
            movement: 1.0,
            energy: 1.0,
            fog: 0.35,
            edge_intensity: 0.45,
            desk: DeskConfig::default(),
            colors: ShowPalettes::default(),
            scape: ScapeConfig::default(),
        }
    }
}

impl Config {
    /// Check invariants serde can't express. Returns every problem found, one per line.
    pub fn validate(&self) -> Result<(), String> {
        let mut errs = Vec::new();
        let a = &self.analysis;
        if a.band_edges_hz.len() != crate::NUM_BANDS + 1 {
            errs.push(format!(
                "analysis.band_edges_hz needs {} values, has {}",
                crate::NUM_BANDS + 1,
                a.band_edges_hz.len()
            ));
        }
        if !a.band_edges_hz.windows(2).all(|w| w[0] < w[1]) {
            errs.push("analysis.band_edges_hz must be strictly increasing".into());
        }
        for (name, n) in [("fft_size", a.fft_size), ("bass_fft_size", a.bass_fft_size)] {
            if !n.is_power_of_two() {
                errs.push(format!("analysis.{name} must be a power of two, is {n}"));
            }
        }
        if a.hop_size == 0 || a.hop_size > a.fft_size {
            errs.push("analysis.hop_size must be in 1..=fft_size".into());
        }
        if a.bass_fft_every == 0 {
            errs.push("analysis.bass_fft_every must be ≥ 1".into());
        }
        let k = &self.cathedral;
        for (name, x, lo, hi) in [
            ("brightness", k.brightness, 0.2, 1.5),
            ("pulse", k.pulse, 0.0, 1.5),
            ("destruction", k.destruction, 0.0, 1.5),
            ("skeleton", k.skeleton, 0.0, 1.5),
            ("majesty", k.majesty, 0.0, 1.5),
            ("land_waves", k.land_waves, 0.0, 2.0),
            ("building_wobble", k.building_wobble, 0.0, 2.0),
            ("target_fps", k.target_fps, 0.0, 360.0),
            ("stereo_strength", k.stereo_strength, 0.05, 5.0),
            ("stereo_screen_m", k.stereo_screen_m, 1.0, 30.0),
            ("fov_deg", k.fov_deg, 50.0, 100.0),
            ("mouse_sensitivity", k.mouse_sensitivity, 0.1, 5.0),
            ("controller_sensitivity", k.controller_sensitivity, 0.1, 5.0),
            ("drone_camera_tilt_deg", k.drone_camera_tilt_deg, 0.0, 60.0),
            ("drone_thrust_g", k.drone_thrust_g, 50.0, 5000.0),
            ("drone_mass_g", k.drone_mass_g, 25.0, 700.0),
            ("drone_rc_rate", k.drone_rc_rate, 0.01, 2.55),
            ("drone_super_rate", k.drone_super_rate, 0.0, 0.99),
            ("drone_expo", k.drone_expo, 0.0, 1.0),
            ("walk_speed", k.walk_speed, 1.0, 12.0),
            ("shake", k.shake, 0.0, 1.5),
            ("tour_after_s", k.tour_after_s, 0.0, 3600.0),
        ] {
            if !(lo..=hi).contains(&x) {
                errs.push(format!("cathedral.{name} must be in {lo}..={hi}"));
            }
        }
        let r = &self.render;
        for (name, x, lo, hi) in [
            ("stereo_strength", r.stereo_strength, 0.05, 5.0),
            ("stereo_screen", r.stereo_screen, 0.3, 1.5),
        ] {
            if !(lo..=hi).contains(&x) {
                errs.push(format!("render.{name} must be in {lo}..={hi}"));
            }
        }
        let mut order: Vec<char> = k.radio_channels.to_ascii_uppercase().chars().collect();
        order.sort_unstable();
        if order != ['A', 'E', 'R', 'T'] {
            errs.push(format!(
                "cathedral.radio_channels must be the letters A, E, T and R in some order, is {:?}",
                k.radio_channels
            ));
        }
        if k.alcove_colors.len() > crate::cathedral::NUM_ALCOVES {
            errs.push(format!(
                "cathedral.alcove_colors has {} entries, at most {}",
                k.alcove_colors.len(),
                crate::cathedral::NUM_ALCOVES
            ));
        }
        for (i, c) in k.alcove_colors.iter().enumerate() {
            let hex = c.strip_prefix('#').unwrap_or("");
            if !c.is_empty() && !(hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())) {
                errs.push(format!(
                    "cathedral.alcove_colors[{i}] must be \"#rrggbb\" or \"\", is {c:?}"
                ));
            }
        }
        let v = &a.voices;
        for (name, x, lo, hi) in [
            ("median_time_frames", v.median_time_frames as f32, 3.0, 31.0),
            ("median_freq_bins", v.median_freq_bins as f32, 3.0, 63.0),
            ("kick_top_hz", v.kick_top_hz, 60.0, 250.0),
            ("bass_top_hz", v.bass_top_hz, 100.0, 500.0),
            ("vocal_low_hz", v.vocal_low_hz, 80.0, 400.0),
            ("vocal_high_hz", v.vocal_high_hz, 1000.0, 9000.0),
            ("hats_low_hz", v.hats_low_hz, 3000.0, 9000.0),
            ("drum_gate_ms", v.drum_gate_ms, 10.0, 500.0),
            ("presence_s", v.presence_s, 0.1, 5.0),
            ("presence_offset_db", v.presence_offset_db, -20.0, 20.0),
            ("level_release_ms", v.level_release_ms, 10.0, 1000.0),
            ("onset_decay_ms", v.onset_decay_ms, 10.0, 1000.0),
            ("vocal_bias", v.vocal_bias, 0.0, 4.0),
            ("lead_bias", v.lead_bias, 0.0, 4.0),
            ("pad_bias", v.pad_bias, 0.0, 4.0),
        ] {
            if !(lo..=hi).contains(&x) {
                errs.push(format!(
                    "analysis.voices.{name} must be in {lo}..{hi}, is {x}"
                ));
            }
        }
        if v.kick_top_hz >= v.bass_top_hz {
            errs.push("analysis.voices: need kick_top_hz < bass_top_hz".into());
        }
        let t = &self.tree;
        for (name, v, lo, hi) in [
            ("brightness", t.brightness, 0.0, 1.0),
            ("saturation", t.saturation, 0.0, 1.0),
            ("fps", t.fps, 1.0, 60.0),
            ("glow", t.glow, 0.0, 1.0),
            ("bass", t.bass, 0.0, 2.0),
            ("beams", t.beams, 0.0, 2.0),
            ("sparkle", t.sparkle, 0.0, 2.0),
            ("burst", t.burst, 0.0, 2.0),
        ] {
            if !(lo..=hi).contains(&v) {
                errs.push(format!("tree.{name} must be in {lo}..{hi}, is {v}"));
            }
        }
        self.dmx.check(&mut errs);
        let n = &a.normalisation;
        if !(0.0..1.0).contains(&n.low_percentile)
            || !(n.low_percentile < n.high_percentile && n.high_percentile <= 1.0)
        {
            errs.push(
                "analysis.normalisation: need 0 ≤ low_percentile < high_percentile ≤ 1".into(),
            );
        }
        if n.span_db <= 0.0 || n.update_every_hops == 0 {
            errs.push("analysis.normalisation: need span_db > 0 and update_every_hops ≥ 1".into());
        }
        let o = &a.onset;
        if o.compression <= 0.0 || o.max_gain_db < 0.0 {
            errs.push("analysis.onset: need compression > 0 and max_gain_db ≥ 0".into());
        }
        if o.priority_weights.iter().any(|&w| w <= 0.0) {
            errs.push("analysis.onset.priority_weights must all be > 0".into());
        }
        if a.tempo.min_bpm <= 0.0 || a.tempo.min_bpm >= a.tempo.max_bpm {
            errs.push("analysis.tempo: need 0 < min_bpm < max_bpm".into());
        }
        if a.tempo.update_every_s <= 0.0 || a.tempo.octave_hold_updates == 0 {
            errs.push("analysis.tempo: need update_every_s > 0 and octave_hold_updates ≥ 1".into());
        }
        let dr = &a.impact.drops;
        if !(5.0..=120.0).contains(&dr.window_s)
            || !(100.0..=2000.0).contains(&dr.void_ms)
            || !(1.0..=16.0).contains(&dr.lift_bars)
            || !(0.0..=1.0).contains(&dr.lift_absent)
            || [
                dr.void_scale_db,
                dr.contrast_scale_db,
                dr.void_db,
                dr.out_db,
                dr.min_gap_bars,
            ]
            .iter()
            .any(|x| x.is_nan() || *x <= 0.0)
            || [
                dr.full_level_db,
                dr.history_bars,
                dr.min_void_beats,
                dr.rest_db,
                dr.min_score,
                dr.lift_db,
                dr.unusual_db,
                dr.hit_gap_bars,
            ]
            .iter()
            .any(|x| x.is_nan() || *x < 0.0)
        {
            errs.push("analysis.impact.drops: need window_s 5..120, void_ms 100..2000, lift_bars 1..16, lift_absent 0..1, positive scales, void_db, out_db and min_gap_bars, and nothing negative".into());
        }
        let p = &a.patterns;
        if p.learn_bars <= 0.0
            || p.hit_ratio_hi <= p.hit_ratio_lo
            || p.fast_beats <= 0.0
            || p.slow_bars <= 0.0
        {
            errs.push("analysis.patterns: need learn_bars, fast_beats, slow_bars > 0 and hit_ratio_hi > hit_ratio_lo".into());
        }
        let m = &p.motif;
        if !(0.0 < m.min_hz && m.min_hz < m.max_hz) || m.slice_ms <= 0.0 || m.candidates == 0 {
            errs.push(
                "analysis.patterns.motif: need 0 < min_hz < max_hz, slice_ms > 0, candidates ≥ 1"
                    .into(),
            );
        }
        let w = &a.sweeps;
        if !(0.0 < w.min_hz && w.min_hz < w.max_hz)
            || !(0.0 < w.noise_min_hz && w.noise_min_hz < w.noise_max_hz)
            || w.max_peaks == 0
            || w.bass_max_peaks == 0
            || !w.bass_fft_size.is_power_of_two()
            || !(0.0 < w.bass_min_hz && w.bass_min_hz < w.bass_max_hz)
            || w.noise_band_oct <= 0.0
            || w.fit_max_s <= 0.0
            || w.min_dur_ms <= 0.0
            || w.noise_min_dur_ms <= 0.0
            || w.noise_fast_ms <= 0.0
            || w.noise_slow_s <= 0.0
        {
            errs.push("analysis.sweeps: need 0 < min_hz < max_hz, 0 < noise_min_hz < noise_max_hz, max_peaks ≥ 1 and positive durations".into());
        }
        let sh = &a.shapes;
        if !(0.0 < sh.min_hz && sh.min_hz < sh.max_hz)
            || sh.bins_per_octave == 0
            || sh.bins_per_octave > 24
            || sh.background_s <= 0.0
            || sh.max_dur_s <= 0.0
            || sh.min_dur_ms <= 0.0
            || sh.threshold <= 0.0
            || sh.candidates == 0
            || sh.min_occurrences == 0
            || sh.max_speed_ratio < 1.0
            || sh.weight_contour + sh.weight_envelope + sh.weight_spectrum <= 0.0
            || sh.contour_scale_oct <= 0.0
            || sh.envelope_scale <= 0.0
            || sh.spectrum_scale <= 0.0
        {
            errs.push("analysis.shapes: need 0 < min_hz < max_hz, 1..=24 bins_per_octave, positive durations, scales and threshold, candidates and min_occurrences ≥ 1, max_speed_ratio ≥ 1".into());
        }
        if a.pll.beats_per_bar != 4 {
            errs.push(
                "analysis.pll.beats_per_bar: only 4 is supported (the downbeat templates are 4/4)"
                    .into(),
            );
        }
        let d = &self.director;
        for (name, x) in [
            ("director.calm_master", d.calm_master),
            ("director.groove_master", d.groove_master),
            ("director.silence_master", d.silence_master),
            ("director.drop_flash_level", d.drop_flash_level),
            ("director.beat_flash_level", d.beat_flash_level),
            ("director.beat_lock_min_conf", d.beat_lock_min_conf),
        ] {
            if !(0.0..=1.0).contains(&x) {
                errs.push(format!("{name} must be in 0..1, is {x}"));
            }
        }
        if d.flash_decay_s <= 0.0 {
            errs.push("director.flash_decay_s must be > 0".into());
        }
        if !(0.0..=100.0).contains(&self.audio.capture_buffer_ms) {
            errs.push("audio.capture_buffer_ms must be in 0..100".into());
        }
        let so = &self.audio.sync_out;
        if !(20.0..=1000.0).contains(&so.delay_ms) {
            errs.push("audio.sync_out.delay_ms must be in 20..1000".into());
        }
        if !(0.0..=1000.0).contains(&so.output_latency_ms) {
            errs.push("audio.sync_out.output_latency_ms must be in 0..1000".into());
        }
        if !(0.0..=500.0).contains(&so.output_buffer_ms) {
            errs.push("audio.sync_out.output_buffer_ms must be in 0..500".into());
        }
        if !(1.0..=500.0).contains(&so.resync_ms) {
            errs.push("audio.sync_out.resync_ms must be in 1..500".into());
        }
        if !(0.0..=10_000.0).contains(&so.max_correction_ppm) {
            errs.push("audio.sync_out.max_correction_ppm must be in 0..10000".into());
        }
        if !(1..=3).contains(&self.display.frame_latency) {
            errs.push("display.frame_latency must be 1, 2 or 3".into());
        }
        if !(self.display.max_fps >= 0.0 && self.display.max_fps.is_finite()) {
            errs.push("display.max_fps must be ≥ 0".into());
        }
        if d.mood_crossfade_s < 0.0 {
            errs.push("director.mood_crossfade_s must be ≥ 0".into());
        }
        if !(0.0..=100.0).contains(&d.late_grace_ms) {
            errs.push(format!(
                "director.late_grace_ms must be in 0..100, is {}",
                d.late_grace_ms
            ));
        }
        let a = &d.accents;
        for (name, x) in [
            ("director.accents.busy_window_s", a.busy_window_s),
            ("director.accents.busy_hits_per_beat", a.busy_hits_per_beat),
            ("director.accents.spot_max_per_s", a.spot_max_per_s),
            ("director.accents.split_max_per_s", a.split_max_per_s),
            ("director.accents.beam_max_per_s", a.beam_max_per_s),
        ] {
            if !(x > 0.0 && x.is_finite()) {
                errs.push(format!("{name} must be > 0, is {x}"));
            }
        }
        for (name, x) in [
            (
                "director.accents.spot_gap_beats_idle",
                a.spot_gap_beats_idle,
            ),
            (
                "director.accents.spot_gap_beats_busy",
                a.spot_gap_beats_busy,
            ),
            (
                "director.accents.split_gap_beats_idle",
                a.split_gap_beats_idle,
            ),
            (
                "director.accents.split_gap_beats_busy",
                a.split_gap_beats_busy,
            ),
            ("director.accents.motif_gap_beats", a.motif_gap_beats),
            (
                "director.accents.beam_gap_beats_idle",
                a.beam_gap_beats_idle,
            ),
            (
                "director.accents.beam_gap_beats_busy",
                a.beam_gap_beats_busy,
            ),
        ] {
            if !(x >= 0.0 && x.is_finite()) {
                errs.push(format!("{name} must be ≥ 0, is {x}"));
            }
        }
        for (name, lo, hi, min, max) in [
            (
                "director.accents.sweep_intensity",
                a.sweep_intensity_min,
                a.sweep_intensity_max,
                0.0,
                1.0,
            ),
            (
                "director.accents.sweep_count",
                a.sweep_count_min,
                a.sweep_count_max,
                0.0,
                8.0,
            ),
            (
                "director.accents.sweep_speed",
                a.sweep_speed_min,
                a.sweep_speed_max,
                0.0,
                16.0,
            ),
            (
                "director.accents.sweep_spread",
                a.sweep_spread_min,
                a.sweep_spread_max,
                0.0,
                std::f32::consts::PI,
            ),
        ] {
            if !(lo >= min && lo <= hi && hi <= max) {
                errs.push(format!(
                    "{name}_min / _max must satisfy {min} ≤ min ≤ max ≤ {max}, are {lo} / {hi}"
                ));
            }
        }
        if a.sweep_speed_min.is_nan() || a.sweep_speed_min <= 0.0 {
            errs.push("director.accents.sweep_speed_min must be > 0".into());
        }
        for (name, x, lo, hi) in [
            ("director.accents.sweep_build", a.sweep_build, 0.0, 2.0),
            (
                "director.accents.sweep_build_s",
                a.sweep_build_s,
                1e-3,
                60.0,
            ),
            ("director.accents.sweep_max_s", a.sweep_max_s, 1e-3, 60.0),
            (
                "director.accents.sweep_min_on_s",
                a.sweep_min_on_s,
                0.0,
                1.0,
            ),
            (
                "director.accents.sweep_calm_gain",
                a.sweep_calm_gain,
                0.0,
                1.0,
            ),
            (
                "director.accents.beam_snare_strength",
                a.beam_snare_strength,
                0.0,
                2.0,
            ),
            (
                "director.accents.beam_pattern_strength",
                a.beam_pattern_strength,
                0.0,
                2.0,
            ),
            ("director.accents.beam_calm_max", a.beam_calm_max, 0.0, 1.0),
        ] {
            if !(x >= lo && x <= hi) {
                errs.push(format!("{name} must be in {lo}..={hi}, is {x}"));
            }
        }
        let post = &self.render.post;
        for (name, x, hi) in [
            ("render.post.exposure", post.exposure, 4.0),
            ("render.post.bloom", post.bloom, 4.0),
            ("render.post.halation", post.halation, 4.0),
            ("render.post.haze", post.haze, 1.0),
        ] {
            // Unbounded glow could pulse large areas of the screen outside the FlashLimiter.
            if !(0.0..=hi).contains(&x) {
                errs.push(format!("{name} must be in 0..{hi}, is {x}"));
            }
        }
        self.color.validate_into(&mut errs);
        let sh = &self.show;
        for (name, x, lo, hi) in [
            ("movement", sh.movement, 0.0, 1.5),
            ("energy", sh.energy, 0.0, 1.5),
            ("fog", sh.fog, 0.0, 1.0),
            ("edge_intensity", sh.edge_intensity, 0.0, 1.0),
        ] {
            if !(lo..=hi).contains(&x) {
                errs.push(format!("show.{name} must be in {lo}..={hi}"));
            }
        }
        for (name, x) in [
            ("brightness", sh.scape.brightness),
            ("orb_size", sh.scape.orb_size),
            ("motion", sh.scape.motion),
            ("lightning", sh.scape.lightning),
            ("softness", sh.scape.softness),
            ("landscape", sh.scape.landscape),
        ] {
            if !(0.0..=1.5).contains(&x) {
                errs.push(format!("show.scape.{name} must be in 0..=1.5"));
            }
        }
        for (slot, r) in [
            ("top", &sh.rig.top),
            ("front", &sh.rig.front),
            ("floor", &sh.rig.floor),
            ("sides", &sh.rig.sides),
        ] {
            for (kind, n) in [
                ("spotlights", r.spotlights),
                ("lasers", r.lasers),
                ("blinders", r.blinders),
                ("washes", r.washes),
            ] {
                if n > RigPlacement::MAX_PER_KIND {
                    errs.push(format!(
                        "show.rig.{slot}.{kind} must be at most {}",
                        RigPlacement::MAX_PER_KIND
                    ));
                }
            }
        }
        let d = &sh.desk;
        for (name, x, lo, hi) in [
            ("head_freq_hz", d.head_freq_hz, 0.05, 20.0),
            ("head_damping", d.head_damping, 0.3, 2.0),
            ("head_max_speed", d.head_max_speed, 0.1, 30.0),
            ("head_max_accel", d.head_max_accel, 0.5, 500.0),
            ("galvo_hz", d.galvo_hz, 0.1, 60.0),
            ("dimmer_attack_ms", d.dimmer_attack_ms, 0.0, 500.0),
            ("dimmer_release_ms", d.dimmer_release_ms, 1.0, 5000.0),
            ("wash_release_ms", d.wash_release_ms, 1.0, 10000.0),
            ("idle_motion", d.idle_motion, 0.0, 1.0),
            ("idle_level", d.idle_level, 0.0, 1.0),
            ("push_decay_ms", d.push_decay_ms, 1.0, 5000.0),
            ("move_beats", d.move_beats, 0.02, 16.0),
            ("galvo_move_beats", d.galvo_move_beats, 0.01, 4.0),
            ("ripple_beats", d.ripple_beats, 0.0, 1.0),
            ("hold_beats", d.hold_beats, 0.0, 8.0),
            ("laser_beats", d.laser_beats as f32, 1.0, 16.0),
            (
                "laser_support_beats",
                d.laser_support_beats as f32,
                1.0,
                16.0,
            ),
            ("laser_sheet_share", d.laser_sheet_share, 0.0, 1.0),
            ("tunnel_spread", d.tunnel_spread, 0.0, 1.5),
            (
                "min_rays",
                d.min_rays,
                1.0,
                crate::rig::MAX_LASER_RAYS as f32,
            ),
            ("edge_bias", d.edge_bias, 0.0, 1.0),
            ("wash_background_mix", d.wash_background_mix, 0.0, 1.0),
            ("free_bpm", d.free_bpm, 30.0, 300.0),
            ("loud_drive", d.loud_drive, 0.0, 1.0),
            ("tension_drive", d.tension_drive, 0.0, 1.0),
            ("calm_cut", d.calm_cut, 0.0, 1.0),
            ("budget_min", d.budget_min, 0.0, 4.0),
            ("surge_bars", d.surge_bars, 0.0, 32.0),
            ("dip_tension", d.dip_tension, 0.0, 1.0),
            ("dip_beats", d.dip_beats, 0.0, 4.0),
            ("dip_depth", d.dip_depth, 0.0, 1.0),
            ("wash_level", d.wash_level, 0.0, 1.0),
            ("blinder_accent", d.blinder_accent, 0.0, 1.0),
            ("blinder_level", d.blinder_level, 0.0, 1.0),
            ("blinder_decay_ms", d.blinder_decay_ms, 20.0, 1000.0),
            // Twinkle is a small sparkle on a lit lamp, never a large on/off flicker (rule 6).
            ("blinder_twinkle", d.blinder_twinkle, 0.0, 0.15),
            ("blinder_gap_ms", d.blinder_gap_ms, 0.0, 10000.0),
            ("blinder_min_drive", d.blinder_min_drive, 0.0, 1.0),
            ("blinder_calm_slow", d.blinder_calm_slow, 0.0, 20.0),
            ("blinder_run_density", d.blinder_run_density, 1.0, 20.0),
            ("blinder_run_bars", d.blinder_run_bars as f32, 0.0, 64.0),
            ("blinder_beat_bass", d.blinder_beat_bass, 0.0, 1.5),
            ("blinder_beat_bars", d.blinder_beat_bars as f32, 0.0, 64.0),
            ("blinder_rest_bars", d.blinder_rest_bars as f32, 0.0, 256.0),
            ("blinder_calm_max", d.blinder_calm_max, 0.0, 1.0),
            ("blinder_hold_ms", d.blinder_hold_ms, 50.0, 2000.0),
            ("head_hold_beats", d.head_hold_beats, 0.0, 8.0),
            ("head_glow", d.head_glow, 0.0, 1.0),
            ("head_lit_share", d.head_lit_share, 0.0, 1.0),
        ] {
            if !(lo..=hi).contains(&x) {
                errs.push(format!("show.desk.{name} must be in {lo}..={hi}"));
            }
        }
        if d.section_drive.iter().any(|x| !(0.0..=1.0).contains(x)) {
            errs.push("show.desk.section_drive values must be in 0..=1".into());
        }
        if d.budget_curve.is_empty()
            || d.budget_curve
                .iter()
                .any(|p| !(0.0..=1.0).contains(&p[0]) || !(0.0..=1.0).contains(&p[1]))
            || d.budget_curve.windows(2).any(|w| w[1][0] < w[0][0])
        {
            errs.push(
                "show.desk.budget_curve must be (drive, share) points in 0..=1, drive ascending"
                    .into(),
            );
        }
        if d.blinder_color.iter().any(|x| !(0.0..=4.0).contains(x)) {
            errs.push("show.desk.blinder_color components must be in 0..=4".into());
        }
        if d.color_phrase_bars == 0 {
            errs.push("show.desk.color_phrase_bars must be ≥ 1".into());
        }
        for (name, set) in [
            ("phosphor_green", &sh.colors.phosphor_green),
            ("amber", &sh.colors.amber),
            ("prodigy", &sh.colors.prodigy),
            ("mono_white", &sh.colors.mono_white),
        ] {
            for (g, v) in [
                ("lasers", &set.lasers),
                ("heads", &set.heads),
                ("washes", &set.washes),
            ] {
                if v.len() > 4 || v.iter().flatten().any(|x| !(0.0..=16.0).contains(x)) {
                    errs.push(format!(
                        "show.colors.{name}.{g}: at most 4 colours, components in 0..=16"
                    ));
                }
            }
        }
        if d.look_min_bars == 0 || d.look_min_bars > d.look_max_bars {
            errs.push("show.desk.look_min_bars must be in 1..=look_max_bars".into());
        }
        let f = &self.flash;
        if f.max_per_second <= 0.0 {
            errs.push(
                "flash.max_per_second must be > 0 (use strobe_enabled = false to disable)".into(),
            );
        }
        // Photosensitivity hard cap (CLAUDE.md rule 6, WCAG 2.3.1): the numbers may only make flashing
        // safer. The explicit `limit_brightness` / `limit_rate` opt-outs are the only way past them.
        if f.max_per_second > 3.0 {
            errs.push(
                "flash.max_per_second may not exceed 3 (photosensitivity safety limit)".into(),
            );
        }
        for (name, x, cap) in [
            ("max_luminance_change", f.max_luminance_change, 0.5),
            ("large_area_fraction", f.large_area_fraction, 0.25),
            ("max_level", f.max_level, 0.85),
        ] {
            if x > cap {
                errs.push(format!(
                    "flash.{name} may not exceed {cap} (photosensitivity safety limit)"
                ));
            }
        }
        for (name, x) in [
            ("flash.max_luminance_change", f.max_luminance_change),
            ("flash.large_area_fraction", f.large_area_fraction),
            ("flash.max_level", f.max_level),
        ] {
            if !(0.0..=1.0).contains(&x) {
                errs.push(format!("{name} must be in 0..1, is {x}"));
            }
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs.join("\n"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_config() -> Config {
        toml::from_str(DEFAULT_TOML).expect("config/default.toml parses")
    }

    #[test]
    fn default_toml_parses_and_validates() {
        let c = default_config();
        c.validate().expect("default config is valid");
        assert_eq!(c.analysis.band_edges_hz.len(), crate::NUM_BANDS + 1);
        assert!(c.flash.strobe_enabled);
        assert_eq!(
            c.flash.max_per_second, 3.0,
            "photosensitivity default is 3 flashes/s"
        );
    }

    #[test]
    fn every_rig_preset_validates() {
        for l in [RigLayout::Minimal, RigLayout::Club, RigLayout::Arena] {
            let mut c = default_config();
            c.show.rig = RigPlacement::preset(l);
            c.validate().unwrap_or_else(|e| panic!("{l:?}: {e}"));
        }
        assert_eq!(
            RigPlacement::preset(RigLayout::Club),
            default_config().show.rig
        );
        assert!(
            RigPlacement::preset(RigLayout::Minimal).total()
                < RigPlacement::preset(RigLayout::Club).total()
        );
        assert!(
            RigPlacement::preset(RigLayout::Club).total()
                < RigPlacement::preset(RigLayout::Arena).total()
        );
    }

    #[test]
    fn flash_safety_caps_cannot_be_raised() {
        let mut c = default_config();
        c.flash.max_per_second = 4.0;
        assert!(c.validate().is_err());
        let mut c = default_config();
        c.flash.max_level = 1.0;
        assert!(c.validate().is_err());
        let mut c = default_config();
        c.flash.max_per_second = 1.0; // safer is fine
        assert!(c.validate().is_ok());
        // The opt-outs don't loosen the numeric caps: those still validate as before.
        let mut c = default_config();
        c.flash.limit_brightness = false;
        c.flash.limit_rate = false;
        assert!(c.validate().is_ok());
        c.flash.max_level = 1.0;
        assert!(c.validate().is_err());
    }

    #[test]
    fn flash_limits_default_on() {
        let c = default_config();
        assert!(c.flash.limit_brightness && c.flash.limit_rate);
        // Older settings files without the keys keep the limits on.
        let f: FlashConfig = toml::from_str(
            "strobe_enabled = true\nmax_per_second = 3.0\nmax_luminance_change = 0.5\n\
             large_area_fraction = 0.25\nmax_level = 0.85",
        )
        .unwrap();
        assert!(f.limit_brightness && f.limit_rate);
    }

    #[test]
    fn default_toml_round_trips() {
        let c = default_config();
        let s = toml::to_string(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let bad = DEFAULT_TOML.replace("hop_size = 256", "hop_size = 256\nhop_szie = 128");
        assert!(toml::from_str::<Config>(&bad).is_err());
    }

    #[test]
    fn validate_catches_bad_drop_settings() {
        let mut c: Config = toml::from_str(DEFAULT_TOML).unwrap();
        assert_eq!(c.analysis.impact.drops, DropConfig::default());
        c.analysis.impact.drops.void_scale_db = 0.0;
        assert!(c.validate().unwrap_err().contains("analysis.impact.drops"));
    }

    #[test]
    fn validate_catches_bad_band_edges() {
        let mut c = default_config();
        c.analysis.band_edges_hz.pop();
        assert!(c.validate().is_err());
    }
}
