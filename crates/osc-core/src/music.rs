//! `MusicState`: the analysis output contract (PLAN §2.3). FROZEN, see the crate docs.
//!
//! Time base: every time in this crate is **stream time** in seconds, `f64`: the number of input
//! sample frames the analyser has consumed, divided by the sample rate. It starts at 0 when the
//! analyser is created and never reads a wall clock. The app maps stream time to wall time.

use serde::{Deserialize, Serialize};

/// Number of log-frequency bands. See [`Band`].
pub const NUM_BANDS: usize = 7;

/// The seven log-frequency bands (PLAN §2.2). Edges are in Hz and live in
/// `config.analysis.band_edges_hz`; the defaults are given per variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    /// 20–60 Hz. Sub bass, reese/808 fundamentals.
    Sub = 0,
    /// 60–150 Hz. Kick body, bass.
    Bass = 1,
    /// 150–400 Hz. Snare body, low mids.
    LowMid = 2,
    /// 400–2000 Hz. Mids, vocals, stabs.
    Mid = 3,
    /// 2–6 kHz. Snare crack, hoovers, harshness.
    HighMid = 4,
    /// 6–12 kHz. Hats, presence.
    Presence = 5,
    /// 12 kHz and up. Air, cymbals.
    Air = 6,
}

impl Band {
    /// All bands, low to high. `Band::ALL[i] as usize == i`.
    pub const ALL: [Band; NUM_BANDS] = [
        Band::Sub,
        Band::Bass,
        Band::LowMid,
        Band::Mid,
        Band::HighMid,
        Band::Presence,
        Band::Air,
    ];

    /// Stable snake_case name, used in CSV columns and config.
    pub const fn name(self) -> &'static str {
        match self {
            Band::Sub => "sub",
            Band::Bass => "bass",
            Band::LowMid => "lowmid",
            Band::Mid => "mid",
            Band::HighMid => "highmid",
            Band::Presence => "presence",
            Band::Air => "air",
        }
    }
}

/// One continuous feature on several time scales (PLAN §2.1).
///
/// Unless a field's docs say otherwise, `value`, `fast` and `slow` are normalised to roughly 0..1
/// with adaptive running-percentile scaling (CLAUDE.md rule 4), so mastering loudness doesn't matter.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Envelope {
    /// Instantaneous (per-hop) normalised value. Unitless, roughly 0..1.
    pub value: f32,
    /// Fast envelope of `value`: attack ~5 ms, release ~60 ms (`config.analysis.envelope`). Roughly 0..1.
    pub fast: f32,
    /// Slow envelope of `value`: time constant ~1 s. Roughly 0..1.
    pub slow: f32,
    /// `fast − slow`. Roughly −1..1; positive means "something new is happening".
    pub delta: f32,
}

/// Continuous onset-detection strength per stream: normalised spectral flux after the adaptive
/// threshold is subtracted. Unitless, 0..1; 0 when below threshold. The discrete hits are
/// [`EventKind::Kick`](crate::EventKind) etc.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct OnsetStrengths {
    /// Sub + bass flux with a sharp attack. 0..1.
    pub kick: f32,
    /// Low-mid body + high-mid noise flux. 0..1.
    pub snare: f32,
    /// Presence + air flux. 0..1.
    pub hat: f32,
    /// Full-spectrum flux. 0..1.
    pub broadband: f32,
}

/// Coarse song section from the section state machine (PLAN §2.3 Character).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    /// Start of a track, before the first groove. Also the state after silence.
    #[default]
    Intro = 0,
    /// Steady groove: drums and bass present, no strong build.
    Groove = 1,
    /// Drums and/or sub stripped back.
    Breakdown = 2,
    /// Rising tension (risers, snare rolls, filter sweeps), sub usually absent.
    BuildUp = 3,
    /// Full energy after a build-up or sub return.
    Drop = 4,
    /// Energy winding down at the end of a track.
    Outro = 5,
}

impl Section {
    /// All sections in index order. `Section::ALL[i] as usize == i`.
    pub const ALL: [Section; 6] = [
        Section::Intro,
        Section::Groove,
        Section::Breakdown,
        Section::BuildUp,
        Section::Drop,
        Section::Outro,
    ];

    /// Stable index (used as the CSV encoding).
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Inverse of [`Section::index`].
    pub fn from_index(i: usize) -> Option<Section> {
        Section::ALL.get(i).copied()
    }

    /// Stable snake_case name.
    pub const fn name(self) -> &'static str {
        match self {
            Section::Intro => "intro",
            Section::Groove => "groove",
            Section::Breakdown => "breakdown",
            Section::BuildUp => "build_up",
            Section::Drop => "drop",
            Section::Outro => "outro",
        }
    }

    /// Inverse of [`Section::name`].
    pub fn from_name(name: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// The analyser's understanding of the music at one hop (≈190 updates/s at 48 kHz, hop 256).
///
/// Every field is documented with units and range. Fields the current analyser does not compute yet
/// stay at their [`Default`] (zero / `Intro`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct MusicState {
    // ---------------------------------------------------------------- timing
    /// Stream time at the **end** of the hop this state describes. Seconds since the analyser started, ≥ 0.
    pub time: f64,
    /// Number of hops processed so far, counting this one. 1 for the first state.
    pub frame: u64,
    /// True while the input is below the silence threshold (`config.audio.silence_threshold_db`)
    /// for longer than `config.audio.silence_hold_s`.
    pub silent: bool,

    // ---------------------------------------------------------------- energy and tone
    /// Normalised energy per band, indexed by [`Band`] (`bands[Band::Sub as usize]`). Each 0..1 with envelopes.
    pub bands: [Envelope; NUM_BANDS],
    /// Short-term loudness, normalised 0..1 with envelopes.
    pub loudness: Envelope,
    /// Short-term loudness before normalisation, roughly LUFS-weighted. dB (LUFS), about −70..0; −70 in silence.
    pub loudness_lufs: f32,
    /// Bass fundamental frequency (8192-point FFT harmonic sum + low-passed autocorrelation).
    /// Hz, about 20..200; 0 when there is no pitched bass.
    pub sub_pitch_hz: f32,
    /// Confidence in `sub_pitch_hz`. 0..1.
    pub sub_pitch_conf: f32,
    /// Spectral centroid ("brightness"), normalised 0..1 with envelopes.
    pub centroid: Envelope,
    /// Spectral rolloff (85% energy frequency), normalised 0..1 with envelopes.
    pub rolloff: Envelope,
    /// Spectral flatness (0 = pure tone, 1 = white noise), 0..1 with envelopes.
    pub flatness: Envelope,
    /// Side/Mid energy ratio, normalised 0..1 with envelopes. 0 = mono, 1 = very wide.
    pub stereo_width: Envelope,

    // ---------------------------------------------------------------- rhythm
    /// Continuous onset strength per stream, 0..1. Discrete hits arrive as [`crate::Event`]s.
    pub onsets: OnsetStrengths,
    /// Estimated tempo in BPM, about 60..200 (genre priors favour 160–180 and 125–150). 0 when unknown.
    /// This is the *tactus* the PLL locks to; see `half_time`.
    pub tempo_bpm: f32,
    /// Confidence in `tempo_bpm` (and so in the beat clock). 0..1. Beat-locked visuals fade out as this drops.
    pub tempo_conf: f32,
    /// True when the groove is *felt* at half of `tempo_bpm` (typical jungle / DnB half-time).
    pub half_time: bool,
    /// Position within the current beat. 0..1, 0 = on the beat. Keeps flywheeling through breakdowns.
    pub beat_phase: f32,
    /// Position within the current 4-beat bar. 0..1, 0 = on the downbeat.
    pub bar_phase: f32,
    /// Confidence that `bar_phase == 0` really is beat 1 (kick-on-1, snare-on-2/4 templates). 0..1.
    pub downbeat_conf: f32,
    /// Predicted stream time of the next beat, seconds. ≥ `time` when the beat clock is running; 0 when unknown.
    pub next_beat_at: f64,

    // ---------------------------------------------------------------- character
    /// "It feels jittery": IOI entropy, onset density, off-grid onsets, flux variance. 0..1 with envelopes.
    pub jitter: Envelope,
    /// "It flows": spectral stability, sustained energy, low onset density, smooth glides. 0..1 with envelopes.
    /// Independent of `jitter`; they do not sum to 1.
    pub flow: Envelope,
    /// Harshness: high-band flatness, roughness, crest-factor collapse, presence/mid ratio. 0..1 with envelopes.
    pub harshness: Envelope,
    /// Similarity of the current bar to bars N−1, N−2, N−4 (a loop is repeating). 0..1 with envelopes.
    pub repetition: Envelope,
    /// Foote checkerboard novelty on the bar self-similarity matrix; spikes at section changes. 0..1 with envelopes.
    pub novelty: Envelope,
    /// Rising energy/centroid slope over a phrase, snare-roll density, sub absent while the rest rises. 0..1 with envelopes.
    pub tension: Envelope,
    /// Current section from the section state machine.
    pub section: Section,
    /// Time since the current section began. Seconds, ≥ 0.
    pub section_time: f32,
}

/// A mutable reference to one scalar field, for the column visitor.
enum FieldMut<'a> {
    F32(&'a mut f32),
    F64(&'a mut f64),
    U64(&'a mut u64),
    Bool(&'a mut bool),
    Section(&'a mut Section),
}

const ENV_PARTS: [&str; 4] = ["value", "fast", "slow", "delta"];

impl MusicState {
    /// Visit every scalar field in the frozen CSV column order. `group` and `part` are static;
    /// the column name is `group` when `part` is empty, else `group.part`.
    fn walk(&mut self, f: &mut impl FnMut(&'static str, &'static str, FieldMut<'_>)) {
        fn env(
            f: &mut impl FnMut(&'static str, &'static str, FieldMut<'_>),
            group: &'static str,
            e: &mut Envelope,
        ) {
            let Envelope {
                value,
                fast,
                slow,
                delta,
            } = e;
            for (part, x) in ENV_PARTS.into_iter().zip([value, fast, slow, delta]) {
                f(group, part, FieldMut::F32(x));
            }
        }
        const BAND_GROUPS: [&str; NUM_BANDS] = [
            "band_sub",
            "band_bass",
            "band_lowmid",
            "band_mid",
            "band_highmid",
            "band_presence",
            "band_air",
        ];

        f("time", "", FieldMut::F64(&mut self.time));
        f("frame", "", FieldMut::U64(&mut self.frame));
        f("silent", "", FieldMut::Bool(&mut self.silent));
        for (group, e) in BAND_GROUPS.into_iter().zip(self.bands.iter_mut()) {
            env(f, group, e);
        }
        env(f, "loudness", &mut self.loudness);
        f("loudness_lufs", "", FieldMut::F32(&mut self.loudness_lufs));
        f("sub_pitch_hz", "", FieldMut::F32(&mut self.sub_pitch_hz));
        f(
            "sub_pitch_conf",
            "",
            FieldMut::F32(&mut self.sub_pitch_conf),
        );
        env(f, "centroid", &mut self.centroid);
        env(f, "rolloff", &mut self.rolloff);
        env(f, "flatness", &mut self.flatness);
        env(f, "stereo_width", &mut self.stereo_width);
        f("onset_kick", "", FieldMut::F32(&mut self.onsets.kick));
        f("onset_snare", "", FieldMut::F32(&mut self.onsets.snare));
        f("onset_hat", "", FieldMut::F32(&mut self.onsets.hat));
        f(
            "onset_broadband",
            "",
            FieldMut::F32(&mut self.onsets.broadband),
        );
        f("tempo_bpm", "", FieldMut::F32(&mut self.tempo_bpm));
        f("tempo_conf", "", FieldMut::F32(&mut self.tempo_conf));
        f("half_time", "", FieldMut::Bool(&mut self.half_time));
        f("beat_phase", "", FieldMut::F32(&mut self.beat_phase));
        f("bar_phase", "", FieldMut::F32(&mut self.bar_phase));
        f("downbeat_conf", "", FieldMut::F32(&mut self.downbeat_conf));
        f("next_beat_at", "", FieldMut::F64(&mut self.next_beat_at));
        env(f, "jitter", &mut self.jitter);
        env(f, "flow", &mut self.flow);
        env(f, "harshness", &mut self.harshness);
        env(f, "repetition", &mut self.repetition);
        env(f, "novelty", &mut self.novelty);
        env(f, "tension", &mut self.tension);
        f("section", "", FieldMut::Section(&mut self.section));
        f("section_time", "", FieldMut::F32(&mut self.section_time));
    }

    /// Column names for a flat (CSV) encoding, in frozen order. Envelopes expand to
    /// `name.value`, `name.fast`, `name.slow`, `name.delta`; bands are `band_<name>.*`.
    pub fn column_names() -> Vec<String> {
        let mut names = Vec::new();
        MusicState::default().walk(&mut |g, p, _| {
            names.push(if p.is_empty() {
                g.to_string()
            } else {
                format!("{g}.{p}")
            })
        });
        names
    }

    /// Append this state as one flat row matching [`MusicState::column_names`].
    /// Booleans encode as 0/1, `section` as [`Section::index`].
    pub fn write_row(&self, out: &mut Vec<f64>) {
        let mut s = *self;
        s.walk(&mut |_, _, field| {
            out.push(match field {
                FieldMut::F32(x) => f64::from(*x),
                FieldMut::F64(x) => *x,
                FieldMut::U64(x) => *x as f64,
                FieldMut::Bool(x) => f64::from(u8::from(*x)),
                FieldMut::Section(x) => x.index() as f64,
            })
        });
    }

    /// Inverse of [`MusicState::write_row`]. `None` if `row` has the wrong length or an invalid section index.
    /// (Used to replay recorded features.csv files into the renderer.)
    pub fn from_row(row: &[f64]) -> Option<MusicState> {
        let mut s = MusicState::default();
        let mut i = 0;
        let mut ok = true;
        s.walk(&mut |_, _, field| {
            let Some(&x) = row.get(i) else {
                ok = false;
                return;
            };
            i += 1;
            match field {
                FieldMut::F32(v) => *v = x as f32,
                FieldMut::F64(v) => *v = x,
                FieldMut::U64(v) => *v = x as u64,
                FieldMut::Bool(v) => *v = x != 0.0,
                FieldMut::Section(v) => match Section::from_index(x as usize) {
                    Some(sec) if x >= 0.0 => *v = sec,
                    _ => ok = false,
                },
            }
        });
        (ok && i == row.len()).then_some(s)
    }

    /// Envelope for one band.
    pub fn band(&self, band: Band) -> &Envelope {
        &self.bands[band as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_and_section_indices_are_stable() {
        for (i, b) in Band::ALL.into_iter().enumerate() {
            assert_eq!(b as usize, i);
        }
        for (i, s) in Section::ALL.into_iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(Section::from_index(i), Some(s));
            assert_eq!(Section::from_name(s.name()), Some(s));
        }
    }

    #[test]
    fn columns_are_unique_and_match_row_length() {
        let names = MusicState::column_names();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "duplicate column names");
        let mut row = Vec::new();
        MusicState::default().write_row(&mut row);
        assert_eq!(row.len(), names.len());
        assert_eq!(names[0], "time");
        assert_eq!(names[3], "band_sub.value");
    }

    #[test]
    fn row_round_trips() {
        let mut s = MusicState {
            time: 12.345,
            frame: 2315,
            silent: true,
            loudness_lufs: -14.0,
            sub_pitch_hz: 43.6,
            tempo_bpm: 174.0,
            half_time: true,
            next_beat_at: 12.5,
            section: Section::BuildUp,
            section_time: 3.25,
            ..Default::default()
        };
        s.bands[Band::Air as usize].delta = -0.25;
        s.tension.slow = 0.75;
        s.onsets.hat = 0.5;
        let mut row = Vec::new();
        s.write_row(&mut row);
        assert_eq!(MusicState::from_row(&row), Some(s));
        assert_eq!(MusicState::from_row(&row[1..]), None);
    }

    /// The frozen column count. If this fails you changed the contract: read the crate docs.
    #[test]
    fn column_count_is_frozen() {
        assert_eq!(MusicState::column_names().len(), 91);
    }
}
