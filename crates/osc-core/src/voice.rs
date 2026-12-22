//! Phase 15 contract: the music split into **voices** (what each Oscilliscape orb listens to).
//!
//! A [`VoiceFrame`] travels beside `MusicState` and the raw `Waveform`: the analyser fills it only when
//! the Oscilliscape style asks for it (`Analyzer::set_voices_enabled`), so other styles pay nothing.
//! It is `osc-analysis`'s best real-time estimate from masks and bands, not studio stem separation:
//! voices bleed into each other, and every consumer must look right when a voice is empty or wrong.
//!
//! Fixed size, no heap: it can go through a triple buffer without allocating.

/// Stereo points per voice in a [`VoiceFrame`].
pub const VOICE_WAVE_LEN: usize = 512;
/// Number of voices.
pub const NUM_VOICES: usize = 7;

/// One part of the music.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum VoiceKind {
    /// Sub and bassline (sustained low end, kicks removed as well as possible).
    Bass = 0,
    /// Kick drum.
    Kick,
    /// Snare, clap, breaks' mid hits.
    Snare,
    /// Hats, cymbals, shakers.
    Hats,
    /// Singing, rapping, vocal chops: centred, harmonic or formant-like, syllabic.
    Vocal,
    /// Lead melody: guitar, synth lead, stabs, riffs.
    Lead,
    /// Pads, chords, strings, atmospheres: sustained, usually wide.
    Pad,
}

impl VoiceKind {
    /// Every voice, in index order.
    pub const ALL: [VoiceKind; NUM_VOICES] = [
        VoiceKind::Bass,
        VoiceKind::Kick,
        VoiceKind::Snare,
        VoiceKind::Hats,
        VoiceKind::Vocal,
        VoiceKind::Lead,
        VoiceKind::Pad,
    ];

    /// snake_case name.
    pub fn name(self) -> &'static str {
        match self {
            VoiceKind::Bass => "bass",
            VoiceKind::Kick => "kick",
            VoiceKind::Snare => "snare",
            VoiceKind::Hats => "hats",
            VoiceKind::Vocal => "vocal",
            VoiceKind::Lead => "lead",
            VoiceKind::Pad => "pad",
        }
    }

    /// Drums hit; the others sing.
    pub fn is_drum(self) -> bool {
        matches!(self, VoiceKind::Kick | VoiceKind::Snare | VoiceKind::Hats)
    }
}

/// What one voice is doing now. Everything is finite.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Voice {
    /// Loudness now, against this voice's own recent loud level (fast: ~5 ms up, ~80 ms down). 0..1.
    pub level: f32,
    /// Whether the voice is part of the music at the moment (slow, ~1 s; 0 = absent). 0..1.
    pub presence: f32,
    /// Attack strength: jumps up on a new note, word or hit and decays over ~100 ms. 0..1.
    pub onset: f32,
    /// Fundamental. Hz; 0 = unknown (always 0 for drums).
    pub pitch_hz: f32,
    /// How sure `pitch_hz` is. 0..1.
    pub pitch_conf: f32,
    /// Dull 0 .. bright 1, within this voice's own range.
    pub brightness: f32,
    /// Stereo position. −1 (left) .. 1 (right).
    pub pan: f32,
    /// Stereo spread. 0 (mono) .. 1 (wide).
    pub width: f32,
}

/// One snapshot of every voice, with the latest audio of each for its XY trace.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceFrame {
    /// Stream time of the newest wave sample. Seconds. Lags `MusicState::time` by the separation's latency.
    pub time: f64,
    /// False until the analyser has been asked for voices and has produced some (all else is then 0).
    pub valid: bool,
    /// How consonant the pitched voices are together (a chord or harmony is sounding). 0..1.
    pub harmony: f32,
    /// By [`VoiceKind`] index.
    pub voices: [Voice; NUM_VOICES],
    /// Sample rate of each voice's wave (low voices are decimated so the window spans whole periods). Hz.
    pub rate: [f32; NUM_VOICES],
    /// The voice's own audio, oldest first, scaled by a slow follower so a loud passage peaks near ±1.
    pub left: [[f32; VOICE_WAVE_LEN]; NUM_VOICES],
    /// Right channel of the same.
    pub right: [[f32; VOICE_WAVE_LEN]; NUM_VOICES],
}

impl VoiceFrame {
    /// One voice.
    pub fn get(&self, k: VoiceKind) -> &Voice {
        &self.voices[k as usize]
    }
}

impl Default for VoiceFrame {
    fn default() -> Self {
        VoiceFrame {
            time: 0.0,
            valid: false,
            harmony: 0.0,
            voices: [Voice::default(); NUM_VOICES],
            rate: [48_000.0; NUM_VOICES],
            left: [[0.0; VOICE_WAVE_LEN]; NUM_VOICES],
            right: [[0.0; VOICE_WAVE_LEN]; NUM_VOICES],
        }
    }
}
