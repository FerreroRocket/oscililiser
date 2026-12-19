//! Rhythm (PLAN §2.3, §2.4): tempo with genre priors and octave hysteresis, a beat PLL with flywheel,
//! downbeat templates (standard and half-time), and next-beat prediction.
//!
//! **Tempo.** Every `update_every_s` the autocorrelation of the last `window_s` of onset envelope is
//! scored by a comb over beat multiples (lags L, 2L, 3L, 4L) for every tempo from `min_bpm` to
//! `max_bpm` in 0.05 BPM steps, times the genre priors (1 + weight inside a prior's range, fading over
//! `prior_margin_bpm` outside it). The estimate's confidence is peakiness × periodicity. Score curves
//! are averaged into a tempo memory (`memory_s`, confidence-weighted) and the tempo is picked from it.
//! Octaves are handled explicitly: the double of the best wins at `double_preference` of its score
//! (half-time grooves report the tactus), and any other tempo must beat the current one by
//! `octave_switch_ratio` for `octave_hold_updates` estimates in a row. Below `min_conf` the tempo holds.
//!
//! **Beat PLL.** On a new tempo or an octave change, the phase is acquired by folding `acquire_s` of
//! envelope over the period. Each kick/snare (weight 1) or hat/other onset (`hat_weight`) within
//! `capture_window` of a predicted beat then pulls the phase (`phase_gain`) and period (`freq_gain`),
//! and the period is drawn towards the estimator's. A half-beat hypothesis compares kick/snare evidence on
//! the beat and the half-beat and shifts the clock when the off-beat wins by `offbeat_switch_ratio`
//! (an off-beat bassline read as kicks can otherwise hold the PLL on the off-beat). A beat counter stays
//! continuous through all of this, so bar positions survive. With nothing locking, the clock
//! flywheels at its last period and the lock decays with `flywheel_decay_s`.
//!
//! **Downbeats.** Kicks and snares within `DOWNBEAT_WINDOW` of a beat accumulate (decaying over
//! `downbeat_memory_bars`) per beat position in the bar. Two templates are scored at each of the four
//! offsets: standard (kick on 1 and 3, snare on 2 and 4) and half-time (kick on 1, snare on 3). The
//! choice, with hysteresis, gives `bar_phase` and `half_time`; its margin over the best other offset
//! gives `downbeat_conf`.
//!
//! Pure and deterministic: driven only by the hop clock and the analyser's onsets.

use osc_core::config::{PllConfig, TempoConfig};
use osc_core::{Event, EventKind};

/// Output of one hop.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rhythm {
    pub tempo_bpm: f32,
    pub tempo_conf: f32,
    pub half_time: bool,
    pub beat_phase: f32,
    pub bar_phase: f32,
    pub downbeat_conf: f32,
    pub next_beat_at: f64,
}

/// Tempo grid step. BPM.
const BPM_STEP: f32 = 0.05;
/// Comb weights for lags L, 2L, 3L, 4L.
const COMB: [f32; 4] = [1.0, 0.8, 0.6, 0.5];
/// Two tempi are "the same" within this ratio.
const SAME_TEMPO: f32 = 0.04;
/// A different downbeat template/offset must score this many times the current one to take over.
const DOWNBEAT_SWITCH: f32 = 1.25;
/// Only hits this close to a beat count as downbeat evidence. Fraction of a beat.
const DOWNBEAT_WINDOW: f32 = 0.12;
/// Scale on the half-time template's score (standard is 1).
const HALF_TIME_PRIOR: f32 = 0.7;
/// Phase bins for acquisition.
const PHASE_BINS: usize = 48;

pub(crate) struct RhythmTracker {
    tcfg: TempoConfig,
    pcfg: PllConfig,
    hop_s: f64,
    update_hops: u64,
    /// Onset envelope ring (one value per hop) and the stream time of each value.
    env: Vec<f32>,
    env_pos: usize,
    env_filled: usize,
    hops: u64,
    /// Scratch.
    centred: Vec<f32>,
    acf: Vec<f32>,
    scores: Vec<f32>,
    /// Confidence-weighted running average of `scores` (tempo memory).
    memory: Vec<f32>,
    /// Current tempo hypothesis. BPM (0 = none).
    tempo: f32,
    est_conf: f32,
    /// Challenger and how many updates in a row it has won.
    challenger: f32,
    challenger_wins: u32,
    /// Beat clock: beat `anchor_index` falls at `anchor_time`; beats are `period` apart. Seconds.
    period: f64,
    anchor_time: f64,
    anchor_index: i64,
    running: bool,
    /// Lock quality 0..1, and when it was last updated by a matched onset.
    lock: f32,
    last_match: f64,
    /// Per beat-in-bar position: decaying kick and snare weights.
    kicks: [f32; 4],
    snares: [f32; 4],
    last_downbeat_update: f64,
    /// Decaying kick/snare evidence on the beat and on the half-beat.
    on_beat: f32,
    off_beat: f32,
    /// Current downbeat choice: (offset of beat 1 in the beat counter mod 4, half-time?).
    bar_choice: (usize, bool),
    last_offbeat_update: f64,
    /// Envelope weight per stream (kick, snare, hat, other).
    pub(crate) weights: [f32; 4],
    out: Rhythm,
}

impl RhythmTracker {
    pub(crate) fn new(tcfg: &TempoConfig, pcfg: &PllConfig, hop_s: f64) -> RhythmTracker {
        let n = ((f64::from(tcfg.window_s) / hop_s).round() as usize).max(16);
        let max_lag = n - 1;
        RhythmTracker {
            tcfg: tcfg.clone(),
            pcfg: pcfg.clone(),
            hop_s,
            update_hops: ((f64::from(tcfg.update_every_s) / hop_s).round() as u64).max(1),
            env: vec![0.0; n],
            env_pos: 0,
            env_filled: 0,
            hops: 0,
            centred: vec![0.0; n],
            acf: vec![0.0; max_lag + 1],
            scores: Vec::new(),
            memory: Vec::new(),
            tempo: 0.0,
            est_conf: 0.0,
            challenger: 0.0,
            challenger_wins: 0,
            period: 0.0,
            anchor_time: 0.0,
            anchor_index: 0,
            running: false,
            lock: 0.0,
            last_match: 0.0,
            kicks: [0.0; 4],
            snares: [0.0; 4],
            last_downbeat_update: 0.0,
            on_beat: 0.0,
            bar_choice: (0, false),
            off_beat: 0.0,
            last_offbeat_update: 0.0,
            weights: tcfg.envelope_weights,
            out: Rhythm::default(),
        }
    }

    /// One hop: `env` is the onset envelope of the frame whose onsets sit around `env_time`;
    /// `events` are the onsets decided this hop (times already corrected to the musical onset);
    /// `time` is the stream time at the end of the hop.
    pub(crate) fn update(&mut self, time: f64, env: f32, events: &[Event]) -> Rhythm {
        self.env[self.env_pos] = env.max(0.0);
        self.env_pos = (self.env_pos + 1) % self.env.len();
        self.env_filled = (self.env_filled + 1).min(self.env.len());
        self.hops += 1;

        if self.hops % self.update_hops == 0 && self.env_filled * 2 >= self.env.len() {
            self.estimate_tempo(time);
        }
        if self.running {
            for e in events {
                self.on_onset(e);
            }
            // Flywheel: confidence decays while nothing locks.
            let idle = (time - self.last_match).max(0.0) - 2.0 * self.period;
            if idle > 0.0 {
                let decay = (-(self.hop_s) / f64::from(self.pcfg.flywheel_decay_s)).exp() as f32;
                self.lock *= decay;
            }
        }
        self.publish(time);
        self.out
    }

    // ---------------------------------------------------------------- tempo

    fn lag_of(&self, bpm: f32) -> f32 {
        (60.0 / f64::from(bpm) / self.hop_s) as f32
    }

    fn acf_at(&self, lag: f32) -> f32 {
        let i = lag.floor() as usize;
        if i + 1 >= self.acf.len() {
            return 0.0;
        }
        let f = lag - i as f32;
        self.acf[i] * (1.0 - f) + self.acf[i + 1] * f
    }

    fn comb(&self, bpm: f32) -> f32 {
        let lag = self.lag_of(bpm);
        let mut s = 0.0;
        let mut wsum = 0.0;
        for (k, w) in COMB.iter().enumerate() {
            let l = lag * (k + 1) as f32;
            if (l as usize) + 1 < self.acf.len() {
                s += w * self.acf_at(l);
                wsum += w;
            }
        }
        if wsum > 0.0 { s / wsum } else { 0.0 }
    }

    fn prior(&self, bpm: f32) -> f32 {
        let m = self.tcfg.prior_margin_bpm.max(1e-3);
        1.0 + self
            .tcfg
            .priors
            .iter()
            .map(|p| {
                let outside = (p.min_bpm - bpm).max(bpm - p.max_bpm).max(0.0);
                p.weight * (1.0 - outside / m).max(0.0)
            })
            .sum::<f32>()
    }

    /// Prior-weighted comb score.
    fn score(&self, bpm: f32) -> f32 {
        if bpm < self.tcfg.min_bpm || bpm > self.tcfg.max_bpm {
            return 0.0;
        }
        self.comb(bpm).max(0.0) * self.prior(bpm)
    }

    fn estimate_tempo(&mut self, time: f64) {
        // Centre the envelope (oldest first) and autocorrelate.
        let n = self.env_filled;
        let start = (self.env_pos + self.env.len() - n) % self.env.len();
        let mean = self.env.iter().sum::<f32>() / self.env.len() as f32;
        for i in 0..n {
            self.centred[i] = self.env[(start + i) % self.env.len()] - mean;
        }
        let x = &self.centred[..n];
        let r0: f32 = x.iter().map(|v| v * v).sum();
        if r0 <= 1e-9 {
            self.est_conf = 0.0;
            return;
        }
        let max_lag = (self.lag_of(self.tcfg.min_bpm) * 4.0).ceil() as usize + 1;
        for lag in 0..self.acf.len() {
            self.acf[lag] = if lag <= max_lag && lag < n {
                // Unbiased: normalise by the overlap so long lags aren't penalised.
                let s: f32 = x[..n - lag].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum();
                s / r0 * n as f32 / (n - lag) as f32
            } else {
                0.0
            };
        }

        // Score the whole grid.
        let steps = ((self.tcfg.max_bpm - self.tcfg.min_bpm) / BPM_STEP).round() as usize + 1;
        let mut scores = std::mem::take(&mut self.scores);
        scores.clear();
        scores.extend((0..steps).map(|i| self.score(self.bpm_at(i))));
        let (peak_i, peak) = scores
            .iter()
            .copied()
            .enumerate()
            .fold((0, 0.0f32), |a, b| if b.1 > a.1 { b } else { a });
        let mean_score = scores.iter().sum::<f32>() / scores.len() as f32;
        // Confidence = how peaky the curve is × how periodic the envelope is at the peak.
        let peakiness = if peak > 0.0 {
            (1.0 - mean_score / peak).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let periodicity =
            (self.comb(self.bpm_at(peak_i)) / self.tcfg.full_periodicity.max(1e-3)).clamp(0.0, 1.0);
        self.est_conf = peakiness * periodicity;

        // Tempo memory: average the peak-normalised score curves, each weighted by its confidence,
        // so a sparse intro or an irregular build-up can't outvote a steady groove.
        if self.memory.len() != steps {
            self.memory = vec![0.0; steps];
        }
        let a = (-f64::from(self.tcfg.update_every_s) / f64::from(self.tcfg.memory_s.max(1e-3)))
            .exp() as f32;
        let w = if peak > 0.0 {
            (1.0 - a) * self.est_conf / peak
        } else {
            0.0
        };
        for (m, s) in self.memory.iter_mut().zip(&scores) {
            *m = a * *m + w * s;
        }
        self.scores = scores;
        if self.est_conf < self.tcfg.min_conf {
            return; // no rhythm to speak of: hold the current tempo
        }

        let (best_i, best) = self
            .memory
            .iter()
            .copied()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .expect("grid is non-empty");
        if best <= 0.0 {
            return;
        }
        // Explicit double hypothesis: a half-time groove's strongest period is two beats long.
        let (best_i, best) = {
            let double = self.bpm_at(best_i) * 2.0;
            let di = ((double - self.tcfg.min_bpm) / BPM_STEP).round() as usize;
            match (di.saturating_sub(4)..(di + 5).min(steps))
                .map(|i| (i, self.memory[i]))
                .max_by(|a, b| a.1.total_cmp(&b.1))
            {
                Some((i, s))
                    if double <= self.tcfg.max_bpm && s >= self.tcfg.double_preference * best =>
                {
                    (i, s)
                }
                _ => (best_i, best),
            }
        };
        // Parabolic refinement of the best grid point.
        let mut best_bpm = self.bpm_at(best_i);
        if best_i > 0 && best_i + 1 < steps {
            let (a, b, c) = (self.memory[best_i - 1], best, self.memory[best_i + 1]);
            let d = a - 2.0 * b + c;
            if d < 0.0 {
                best_bpm += BPM_STEP * (0.5 * (a - c) / d).clamp(-0.5, 0.5);
            }
        }

        if self.tempo == 0.0 {
            self.set_tempo(best_bpm, time, true);
            return;
        }
        // Follow the current hypothesis locally (it may drift), then compare with the best.
        let current = self.refine_near(self.tempo);
        if (best_bpm / current - 1.0).abs() < SAME_TEMPO {
            self.challenger_wins = 0;
            self.set_tempo(best_bpm, time, false);
            return;
        }
        if best > self.tcfg.octave_switch_ratio * self.mem_score(current) {
            if (best_bpm / self.challenger - 1.0).abs() < SAME_TEMPO {
                self.challenger_wins += 1;
            } else {
                self.challenger = best_bpm;
                self.challenger_wins = 1;
            }
            if self.challenger_wins >= self.tcfg.octave_hold_updates {
                self.challenger_wins = 0;
                self.set_tempo(best_bpm, time, true);
                return;
            }
        } else {
            self.challenger_wins = 0;
        }
        self.set_tempo(current, time, false);
    }

    fn bpm_at(&self, i: usize) -> f32 {
        self.tcfg.min_bpm + i as f32 * BPM_STEP
    }

    /// Tempo-memory score at `bpm` (linear interpolation on the grid).
    fn mem_score(&self, bpm: f32) -> f32 {
        let x = (bpm - self.tcfg.min_bpm) / BPM_STEP;
        if x < 0.0 || self.memory.is_empty() {
            return 0.0;
        }
        let i = x.floor() as usize;
        if i + 1 >= self.memory.len() {
            return self.memory.last().copied().unwrap_or(0.0);
        }
        let f = x - i as f32;
        self.memory[i] * (1.0 - f) + self.memory[i + 1] * f
    }

    /// Best tempo-memory score within ±SAME_TEMPO of `bpm`.
    fn refine_near(&self, bpm: f32) -> f32 {
        let lo = bpm * (1.0 - SAME_TEMPO);
        let steps = ((2.0 * SAME_TEMPO * bpm) / BPM_STEP) as usize;
        (0..=steps)
            .map(|i| lo + i as f32 * BPM_STEP)
            .max_by(|a, b| self.mem_score(*a).total_cmp(&self.mem_score(*b)))
            .unwrap_or(bpm)
    }

    fn set_tempo(&mut self, bpm: f32, time: f64, reacquire: bool) {
        let period = 60.0 / f64::from(bpm);
        let octave_change = self.tempo > 0.0 && (bpm / self.tempo - 1.0).abs() >= SAME_TEMPO;
        self.tempo = bpm;
        if !self.running || reacquire || octave_change {
            self.acquire(period, time);
        } else {
            // Draw the PLL's period towards the estimator's.
            self.period += 0.2 * (period - self.period);
        }
    }

    // ---------------------------------------------------------------- beat clock

    /// Set the period and find the phase by folding the recent envelope over it.
    fn acquire(&mut self, period: f64, time: f64) {
        let n = (((f64::from(self.pcfg.acquire_s)) / self.hop_s) as usize).min(self.env_filled);
        let mut bins = [0.0f32; PHASE_BINS];
        for k in 0..n {
            let idx = (self.env_pos + self.env.len() - 1 - k) % self.env.len();
            let t = self.env_time(time, k);
            let ph = (t / period).rem_euclid(1.0);
            bins[((ph * PHASE_BINS as f64) as usize).min(PHASE_BINS - 1)] += self.env[idx];
        }
        // Smooth circularly over ±1 bin and take the peak.
        let best = (0..PHASE_BINS)
            .max_by(|&a, &b| {
                let s = |i: usize| {
                    bins[(i + PHASE_BINS - 1) % PHASE_BINS]
                        + 2.0 * bins[i]
                        + bins[(i + 1) % PHASE_BINS]
                };
                s(a).total_cmp(&s(b))
            })
            .unwrap_or(0);
        let phase = (best as f64 + 0.5) / PHASE_BINS as f64;
        // Beat at phase `phase` nearest before `time`; keep the beat counter continuous.
        let k = ((time / period) - phase).floor();
        let new_anchor = (k + phase) * period;
        if self.running {
            let beats = ((new_anchor - self.anchor_time) / period).round() as i64;
            self.anchor_index += beats;
        }
        self.period = period;
        self.anchor_time = new_anchor;
        self.running = true;
        self.lock = self.lock.max(0.3);
        self.last_match = time;
    }

    /// Stream time of the envelope value `k` hops before the newest, corrected for the detection lag.
    fn env_time(&self, time: f64, k: usize) -> f64 {
        time - (k as f64) * self.hop_s - f64::from(self.tcfg.envelope_lag_s)
    }

    fn on_onset(&mut self, e: &Event) {
        let w = match e.kind {
            EventKind::Kick | EventKind::Snare => 1.0,
            EventKind::Hat | EventKind::Onset => self.pcfg.hat_weight,
            _ => return,
        } * e.strength.clamp(0.05, 1.0);
        let p = self.period;
        if matches!(e.kind, EventKind::Kick | EventKind::Snare) {
            self.weigh_offbeat(e);
        }
        let n = ((e.time - self.anchor_time) / p).round();
        let predicted = self.anchor_time + n * p;
        let err = ((e.time - predicted) / p) as f32;
        let cw = self.pcfg.capture_window;
        if err.abs() > cw {
            return;
        }
        // Phase and period corrections, scaled by the onset's weight.
        self.anchor_time = predicted + f64::from(self.pcfg.phase_gain * w * err) * p;
        self.anchor_index += n as i64;
        let max_step = 0.02 * self.period;
        self.period += (f64::from(self.pcfg.freq_gain * w * err) * p).clamp(-max_step, max_step);
        let quality = 1.0 - err.abs() / cw;
        self.lock += 0.1 * w * (quality - self.lock);
        self.last_match = self.last_match.max(e.time);

        // Downbeat evidence: only hits on the beat (a kick on "3-and-a" is syncopation, not beat 3).
        if matches!(e.kind, EventKind::Kick | EventKind::Snare) && err.abs() <= DOWNBEAT_WINDOW {
            let tau = f64::from(self.pcfg.downbeat_memory_bars) * 4.0 * p;
            let decay = (-(e.time - self.last_downbeat_update).max(0.0) / tau).exp() as f32;
            for v in self.kicks.iter_mut().chain(self.snares.iter_mut()) {
                *v *= decay;
            }
            self.last_downbeat_update = e.time;
            let pos = self.anchor_index.rem_euclid(4) as usize;
            if e.kind == EventKind::Kick {
                self.kicks[pos] += w;
            } else {
                self.snares[pos] += w;
            }
        }
    }

    /// Half-beat hypothesis: the PLL can lock to an off-beat bassline (read as kicks) and can't leave
    /// it on its own, since the true beats sit half a period away, outside its capture window.
    fn weigh_offbeat(&mut self, e: &Event) {
        let p = self.period;
        let ph = ((e.time - self.anchor_time) / p).rem_euclid(1.0) as f32;
        let cw = self.pcfg.capture_window;
        let w = if e.kind == EventKind::Snare {
            self.pcfg.snare_beat_weight
        } else {
            1.0
        } * e.strength.clamp(0.05, 1.0);
        let tau = f64::from(self.pcfg.downbeat_memory_bars) * 4.0 * p;
        let decay = (-(e.time - self.last_offbeat_update).max(0.0) / tau).exp() as f32;
        self.last_offbeat_update = self.last_offbeat_update.max(e.time);
        self.on_beat *= decay;
        self.off_beat *= decay;
        if ph.min(1.0 - ph) <= cw {
            self.on_beat += w;
        } else if (ph - 0.5).abs() <= cw {
            self.off_beat += w;
        }
        let r = self.pcfg.offbeat_switch_ratio;
        if self.off_beat > 4.0 && self.off_beat > r * self.on_beat {
            // Move to the half-beat; beat numbering continues (the next beat is the shifted one).
            self.anchor_time += 0.5 * p;
            std::mem::swap(&mut self.on_beat, &mut self.off_beat);
            // Downbeat evidence was gathered on the wrong grid.
            self.kicks = [0.0; 4];
            self.snares = [0.0; 4];
        }
    }

    /// (offset of beat 1, half-time?, confidence). The choice has hysteresis: another template and
    /// offset takes over only when it scores `DOWNBEAT_SWITCH`× the current one, so `bar_phase` and
    /// `half_time` don't flicker as the evidence wobbles.
    fn downbeat(&mut self) -> (usize, bool, f32) {
        let (k, s) = (&self.kicks, &self.snares);
        let at = |a: &[f32; 4], o: usize, i: usize| a[(o + i) % 4];
        // [offset][standard, half-time]
        let mut score = [[0.0f32; 2]; 4];
        for (o, sc) in score.iter_mut().enumerate() {
            sc[0] = at(k, o, 0) + 0.5 * at(k, o, 2) + at(s, o, 1) + at(s, o, 3)
                - 0.5 * (at(s, o, 0) + at(s, o, 2));
            // Half-time must win clearly: a standard bar whose 2 or 4 is weak looks half-time too.
            sc[1] = HALF_TIME_PRIOR
                * (at(k, o, 0) + 2.0 * at(s, o, 2)
                    - 0.5 * (at(s, o, 1) + at(s, o, 3) + at(s, o, 0)));
        }
        let total: f32 = k.iter().chain(s.iter()).sum();
        let mut best = (0, 0);
        for o in 0..4 {
            for h in 0..2 {
                if score[o][h] > score[best.0][best.1] {
                    best = (o, h);
                }
            }
        }
        let (co, ch) = (self.bar_choice.0, usize::from(self.bar_choice.1));
        let current = score[co][ch];
        if best != (co, ch)
            && score[best.0][best.1] > DOWNBEAT_SWITCH * current.max(0.0) + 0.05 * total
        {
            self.bar_choice = (best.0, best.1 == 1);
        }
        let (o, h) = (self.bar_choice.0, usize::from(self.bar_choice.1));
        let mine = score[o][h];
        let rival = (0..4)
            .filter(|&x| x != o)
            .flat_map(|x| score[x])
            .fold(0.0f32, f32::max);
        let conf = if total > 0.0 && mine > 0.0 {
            ((mine - rival) / total).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (o, self.bar_choice.1, conf)
    }

    fn publish(&mut self, time: f64) {
        if !self.running || self.tempo == 0.0 {
            self.out = Rhythm::default();
            return;
        }
        let p = self.period;
        let beats = (time - self.anchor_time) / p;
        let whole = beats.floor();
        let beat_phase = (beats - whole) as f32;
        let index = self.anchor_index + whole as i64;
        let (offset, half_time, downbeat_conf) = self.downbeat();
        let in_bar = (index - offset as i64).rem_euclid(4) as f32;
        let lock = self.lock.clamp(0.0, 1.0);
        self.out = Rhythm {
            tempo_bpm: (60.0 / p) as f32,
            tempo_conf: (self.est_conf.max(0.5 * lock) * lock)
                .sqrt()
                .clamp(0.0, 1.0),
            half_time,
            beat_phase,
            bar_phase: (in_bar + beat_phase) / 4.0,
            downbeat_conf: downbeat_conf * lock,
            next_beat_at: self.anchor_time + (whole + 1.0) * p,
        };
    }
}
