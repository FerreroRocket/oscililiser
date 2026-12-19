//! Beat-grid pattern memory (Phase 8): `PatternHit` events on the 16th-note slots of the bar that have
//! carried a hit in a stream for the last few bars, where this bar's hit was too quiet (or too buried in
//! a compressed mix) to be detected as an onset.
//!
//! **Learning.** Each onset stream's detection function (ODF, see [`crate::onset`]) is dated back by the
//! stream's detection delay and binned into the 16 slots of the bar given by the beat clock (`bar_phase`;
//! a slot's window is centred on its 16th). When a slot's window closes, its peak ODF is compared with
//! the stream's *local floor* (the median ODF over the last ~beat, at least `floor_odf`): a ratio of
//! `hit_ratio_lo` starts to count as a hit, `hit_ratio_hi` counts fully, and peaks below `hit_min_rel`
//! × the stream's recent peak never count. A slot's *weight* follows these hit values with exponential
//! forgetting (`learn_bars` time constant), so the pattern follows changes within a few bars. Learning
//! needs a confident beat clock (`min_tempo_conf`) and non-silent input.
//!
//! **Prediction.** `decide_ms` after the beat clock passes a slot whose weight is at least
//! `predict_threshold`, a `PatternHit` is emitted with `time` = the slot time from the beat clock, unless:
//! an onset of that stream was detected (or its ODF crossed its detection threshold) within `dedupe_ms`
//! of the slot; less than `min_match` of the pattern's expected hits arrived over the last bar (the
//! pattern stopped or changed); the stream's recent level (`fast_beats`) fell below `collapse_ratio` × its
//! long-term level (`slow_bars`); the input is silent; or the beat clock lost confidence.
//!
//! **Leading predictions (Phase 10D).** For a very regular groove (slot weight ≥ `lead_threshold`, match
//! ≥ `lead_min_match`, a confident beat clock, a stream in `lead_streams`) the slot is reported `lead_ms`
//! *before* its time instead, whether or not this bar's hit will be detected: a `PatternHit` with `time`
//! = the slot time, which the Director holds until then and merges with the real onset if it comes. Such
//! a slot is not reported again at `decide_ms`. At `decide_ms` it is checked: no onset of that stream
//! (and no threshold crossing) within `dedupe_ms` is a miss, and `lead_max_misses` misses in a row stop
//! the stream's leading predictions until it is matched again for a while (`lead_cooldown_bars`). A
//! section change stops them all for `lead_cooldown_bars` at once.
//!
//! Strength = slot weight × the slot's learned energy (peak ODF relative to the stream's recent peak)
//! × min(1, recent/long-term level), so 0..1 and usually 0.2..0.8.
//!
//! Pure and deterministic; no allocation after construction.

use osc_core::config::PatternConfig;
use osc_core::{Event, EventKind, Section};

/// Slots per bar.
pub(crate) const SLOTS: usize = 16;
/// Hops of ODF history for the local floor and the threshold-crossing check.
const HISTORY: usize = 64;
/// Detected onset times remembered per stream.
const RECENT_EVENTS: usize = 8;
/// Leading predictions remembered per stream until they are checked.
const LED: usize = 4;

/// One hop's input.
pub(crate) struct PatternInput<'a> {
    pub time: f64,
    pub silent: bool,
    pub tempo_bpm: f32,
    pub tempo_conf: f32,
    pub bar_phase: f32,
    /// Onset detection function per stream at `time`.
    pub odf: [f32; 4],
    /// Detection threshold per stream at `time` (∞ while learning).
    pub thr: [f32; 4],
    /// Onset events detected this hop (any kinds; percussive ones are used).
    pub events: &'a [Event],
    /// The analyser's current section (a change stops leading predictions).
    pub section: Section,
}

#[derive(Clone, Copy)]
struct Stream {
    weight: [f32; SLOTS],
    energy: [f32; SLOTS],
    /// Expected (weight before the update) and matched (weight × hit) per slot, at its last close.
    expected: [f32; SLOTS],
    matched: [f32; SLOTS],
    /// Absolute slot index being accumulated and its peak ODF.
    acc_slot: Option<i64>,
    acc_max: f32,
    /// Decaying recent peak of slot maxima.
    peak: f32,
    /// The last bar's slot maxima (ring by absolute slot).
    slot_max: [f32; SLOTS],
    fast: f32,
    slow: f32,
    recent: [f64; RECENT_EVENTS],
    recent_pos: usize,
    /// This stream's own detected onsets (for checking leading predictions).
    own: [f64; RECENT_EVENTS],
    own_pos: usize,
    /// Absolute slots predicted ahead and not yet checked (`i64::MIN` = empty).
    led: [i64; LED],
    /// Leading predictions in a row that got no real hit.
    misses: u32,
    /// No leading predictions before this absolute bar position.
    lead_blocked_until: f64,
}

impl Default for Stream {
    fn default() -> Stream {
        Stream {
            weight: [0.0; SLOTS],
            energy: [0.0; SLOTS],
            expected: [0.0; SLOTS],
            matched: [0.0; SLOTS],
            acc_slot: None,
            acc_max: 0.0,
            peak: 0.0,
            slot_max: [0.0; SLOTS],
            fast: 0.0,
            slow: 0.0,
            recent: [f64::NEG_INFINITY; RECENT_EVENTS],
            recent_pos: 0,
            own: [f64::NEG_INFINITY; RECENT_EVENTS],
            own_pos: 0,
            led: [i64::MIN; LED],
            misses: 0,
            lead_blocked_until: f64::NEG_INFINITY,
        }
    }
}

impl Stream {
    fn match_ratio(&self) -> f32 {
        let e: f32 = self.expected.iter().sum();
        if e < 1e-3 {
            0.0
        } else {
            self.matched.iter().sum::<f32>() / e
        }
    }
}

pub(crate) struct PatternMemory {
    cfg: PatternConfig,
    hop_s: f64,
    /// Detection delay per stream (ODF peak after the musical onset). Seconds.
    delay: [f64; 4],
    streams: [Stream; 4],
    /// Whole bars elapsed on the beat clock (unwrapped `bar_phase`).
    bar_index: i64,
    prev_bar_phase: f32,
    clock_running: bool,
    last_decided: Option<i64>,
    /// Last absolute slot considered for a leading prediction.
    last_led: Option<i64>,
    section: Section,
    /// Ring of the last `HISTORY` hops: time, ODF and threshold per stream.
    hist_time: [f64; HISTORY],
    hist_odf: [[f32; 4]; HISTORY],
    hist_over: [[bool; 4]; HISTORY],
    hist_pos: usize,
    hist_filled: usize,
    scratch: [f32; HISTORY],
}

impl PatternMemory {
    pub(crate) fn new(cfg: &PatternConfig, hop_s: f64, delay: [f64; 4]) -> PatternMemory {
        PatternMemory {
            cfg: cfg.clone(),
            hop_s,
            delay,
            streams: [Stream::default(); 4],
            bar_index: 0,
            prev_bar_phase: 0.0,
            clock_running: false,
            last_decided: None,
            last_led: None,
            section: Section::Intro,
            hist_time: [f64::NEG_INFINITY; HISTORY],
            hist_odf: [[0.0; 4]; HISTORY],
            hist_over: [[false; 4]; HISTORY],
            hist_pos: 0,
            hist_filled: 0,
            scratch: [0.0; HISTORY],
        }
    }

    /// Learned pattern weight of `stream`'s `slot`. For tests and the lab.
    #[cfg(test)]
    pub(crate) fn weight(&self, stream: usize, slot: usize) -> f32 {
        self.streams[stream].weight[slot]
    }

    /// One hop. `PatternHit` events are appended to `out`.
    pub(crate) fn update(&mut self, h: &PatternInput, out: &mut Vec<Event>) {
        let c = self.cfg.clone(); // no heap data: a plain copy
        // ---- history and detected onsets
        self.hist_time[self.hist_pos] = h.time;
        self.hist_odf[self.hist_pos] = h.odf;
        self.hist_over[self.hist_pos] = std::array::from_fn(|s| h.odf[s] > h.thr[s]);
        self.hist_pos = (self.hist_pos + 1) % HISTORY;
        self.hist_filled = (self.hist_filled + 1).min(HISTORY);
        for e in h.events.iter().filter(|e| e.kind.is_percussive()) {
            let s = crate::onset::stream_index(e.kind);
            let own = &mut self.streams[s];
            own.own[own.own_pos] = e.time;
            own.own_pos = (own.own_pos + 1) % RECENT_EVENTS;
            let st = &mut self.streams[if c.dedupe_any_stream { 0 } else { s }];
            st.recent[st.recent_pos] = e.time;
            st.recent_pos = (st.recent_pos + 1) % RECENT_EVENTS;
        }
        let section_changed = h.section != self.section;
        self.section = h.section;

        let clock_ok = h.tempo_bpm > 0.0 && h.tempo_conf >= c.min_tempo_conf;
        if h.tempo_bpm <= 0.0 {
            self.clock_running = false;
            self.last_decided = None;
            self.last_led = None;
            for st in &mut self.streams {
                st.acc_slot = None;
                st.led = [i64::MIN; LED];
            }
            return;
        }
        let beat_s = 60.0 / f64::from(h.tempo_bpm);
        let bar_s = 4.0 * beat_s;

        // ---- unwrap the bar clock
        if self.clock_running && h.bar_phase < self.prev_bar_phase - 0.5 {
            self.bar_index += 1;
        } else if self.clock_running && h.bar_phase > self.prev_bar_phase + 0.5 {
            self.bar_index -= 1; // a small backwards correction across the bar line
        }
        self.clock_running = true;
        self.prev_bar_phase = h.bar_phase;
        let abs = self.bar_index as f64 + f64::from(h.bar_phase);
        if section_changed {
            for st in &mut self.streams {
                st.lead_blocked_until = abs + f64::from(c.lead_cooldown_bars);
                st.misses = 0;
            }
        }

        // ---- levels
        let fast_a = (self.hop_s / (f64::from(c.fast_beats) * beat_s)).min(1.0) as f32;
        let slow_a = (self.hop_s / (f64::from(c.slow_bars) * bar_s)).min(1.0) as f32;
        let learn = clock_ok && !h.silent;
        for (s, st) in self.streams.iter_mut().enumerate() {
            st.fast += fast_a * (h.odf[s] - st.fast);
            if !h.silent {
                st.slow += slow_a * (h.odf[s] - st.slow);
            }
        }

        // ---- learning: close slot windows
        let alpha = 1.0 - (-1.0 / c.learn_bars.max(1e-3)).exp();
        let peak_decay = 0.5f32.powf(1.0 / (8.0 * SLOTS as f32));
        for s in 0..4 {
            let pos = abs - self.delay[s] / bar_s;
            let cur = (pos * SLOTS as f64).round() as i64;
            let odf = h.odf[s];
            let prev = self.streams[s].acc_slot;
            match prev {
                Some(a) if a == cur => {
                    let st = &mut self.streams[s];
                    st.acc_max = st.acc_max.max(odf);
                }
                Some(a) => {
                    if (1..=2).contains(&(cur - a)) && learn {
                        let v = self.streams[s].acc_max;
                        let k = a.rem_euclid(SLOTS as i64) as usize;
                        self.streams[s].slot_max[k] = v;
                        let mut sm = self.streams[s].slot_max;
                        let bar_median = *sm.select_nth_unstable_by(SLOTS / 2, f32::total_cmp).1;
                        let floor = self
                            .local_floor(s)
                            .max(c.floor_odf)
                            .max(c.bar_median_ratio * bar_median);
                        let st = &mut self.streams[s];
                        st.peak = (st.peak * peak_decay).max(v);
                        let ratio = v / floor;
                        let mut hit = ((ratio - c.hit_ratio_lo)
                            / (c.hit_ratio_hi - c.hit_ratio_lo))
                            .clamp(0.0, 1.0);
                        if v < c.hit_min_rel * st.peak {
                            hit = 0.0;
                        }
                        st.expected[k] = st.weight[k];
                        st.matched[k] = st.weight[k] * hit;
                        st.weight[k] += alpha * (hit - st.weight[k]);
                        if hit > 0.0 {
                            let e = (v / st.peak.max(1e-6)).clamp(0.0, 1.0);
                            st.energy[k] += alpha.max(0.5 * hit) * (e - st.energy[k]);
                        }
                    }
                    let st = &mut self.streams[s];
                    st.acc_slot = Some(cur);
                    st.acc_max = odf;
                }
                None => {
                    let st = &mut self.streams[s];
                    st.acc_slot = Some(cur);
                    st.acc_max = odf;
                }
            }
        }

        // ---- leading predictions: slots `lead_ms` before their time (Phase 10D)
        if c.lead_ms > 0.0 {
            let lead = abs + f64::from(c.lead_ms) / 1000.0 / bar_s;
            let cur = (lead * SLOTS as f64).floor() as i64;
            let from = match self.last_led {
                Some(l) if (1..=2).contains(&(cur - l)) => Some(l + 1),
                _ => None,
            };
            self.last_led = Some(cur);
            if let Some(from) =
                from.filter(|_| c.enabled && learn && h.tempo_conf >= c.lead_min_tempo_conf)
            {
                for j in from..=cur {
                    let k = j.rem_euclid(SLOTS as i64) as usize;
                    let slot_time = h.time + (j as f64 / SLOTS as f64 - abs) * bar_s;
                    for s in 0..4 {
                        let st = &self.streams[s];
                        let w = st.weight[k];
                        if !c.lead_streams[s]
                            || w < c.lead_threshold
                            || st.match_ratio() < c.lead_min_match
                            || st.fast < c.collapse_ratio * st.slow
                            || st.slow <= 0.0
                            || abs < st.lead_blocked_until
                            || slot_time <= h.time
                        {
                            continue;
                        }
                        let level = (st.fast / st.slow).min(1.0);
                        let strength = (w * st.energy[k] * level).clamp(0.0, 1.0);
                        let st = &mut self.streams[s];
                        if let Some(free) = st.led.iter_mut().min() {
                            *free = j; // overwrite the oldest (or an empty) entry
                        }
                        out.push(Event {
                            kind: EventKind::PatternHit { stream: s as u8 },
                            strength,
                            time: slot_time,
                        });
                    }
                }
            }
        }

        // ---- prediction: decide slots `decide_ms` after their time
        let decide = abs - f64::from(c.decide_ms) / 1000.0 / bar_s;
        let cur = (decide * SLOTS as f64).floor() as i64;
        let from = match self.last_decided {
            Some(l) if (1..=2).contains(&(cur - l)) => l + 1,
            Some(l) if cur == l => {
                return;
            }
            _ => {
                self.last_decided = Some(cur);
                return;
            }
        };
        self.last_decided = Some(cur);
        if !c.enabled || !learn {
            return;
        }
        for j in from..=cur {
            let k = j.rem_euclid(SLOTS as i64) as usize;
            let slot_time = h.time - (abs - j as f64 / SLOTS as f64) * bar_s;
            for s in 0..4 {
                // A slot predicted ahead is only checked: did the real hit come?
                if let Some(e) = self.streams[s].led.iter().position(|&l| l == j) {
                    let hit = self.own_onset_near(s, slot_time);
                    let st = &mut self.streams[s];
                    st.led[e] = i64::MIN;
                    if hit {
                        st.misses = 0;
                    } else {
                        st.misses += 1;
                        if st.misses >= c.lead_max_misses.max(1) {
                            st.misses = 0;
                            st.lead_blocked_until = abs + f64::from(c.lead_cooldown_bars);
                        }
                    }
                    continue;
                }
                let st = &self.streams[s];
                let w = st.weight[k];
                if w < c.predict_threshold
                    || st.match_ratio() < c.min_match
                    || st.fast < c.collapse_ratio * st.slow
                    || st.slow <= 0.0
                {
                    continue;
                }
                if self.onset_near(s, slot_time) {
                    continue;
                }
                let level = (st.fast / st.slow).min(1.0);
                out.push(Event {
                    kind: EventKind::PatternHit { stream: s as u8 },
                    strength: (w * st.energy[k] * level).clamp(0.0, 1.0),
                    time: slot_time.max(0.0),
                });
            }
        }
    }

    /// Median ODF of `stream` over the history.
    fn local_floor(&mut self, stream: usize) -> f32 {
        let n = self.hist_filled;
        if n == 0 {
            return 0.0;
        }
        for (dst, src) in self.scratch[..n].iter_mut().zip(&self.hist_odf[..n]) {
            *dst = src[stream];
        }
        *self.scratch[..n]
            .select_nth_unstable_by(n / 2, f32::total_cmp)
            .1
    }

    /// Was an onset of `stream` itself detected, or did its ODF cross the detection threshold, within
    /// `dedupe_ms` of `t` (musical time)?
    fn own_onset_near(&self, stream: usize, t: f64) -> bool {
        let tol = f64::from(self.cfg.dedupe_ms) / 1000.0;
        self.streams[stream]
            .own
            .iter()
            .any(|&e| (e - t).abs() <= tol)
            || (0..self.hist_filled).any(|i| {
                self.hist_over[i][stream]
                    && ((self.hist_time[i] - self.delay[stream]) - t).abs() <= tol
            })
    }

    /// Was an onset of `stream` (of any stream with `dedupe_any_stream`) detected, or did its ODF cross the detection threshold, within
    /// `dedupe_ms` of `t` (musical time)?
    fn onset_near(&self, stream: usize, t: f64) -> bool {
        let tol = f64::from(self.cfg.dedupe_ms) / 1000.0;
        let ring = if self.cfg.dedupe_any_stream {
            0
        } else {
            stream
        };
        if self.streams[ring]
            .recent
            .iter()
            .any(|&e| (e - t).abs() <= tol)
        {
            return true;
        }
        (0..self.hist_filled).any(|i| {
            self.hist_over[i][stream] && ((self.hist_time[i] - self.delay[stream]) - t).abs() <= tol
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default config with leading predictions off (the fill-in tests).
    fn cfg() -> PatternConfig {
        let mut c = crate::tests::config().analysis.patterns;
        c.lead_ms = 0.0;
        c
    }

    /// Drive the memory directly with a synthetic beat clock and ODF.
    struct Sim {
        mem: PatternMemory,
        hop_s: f64,
        bpm: f32,
        frame: u64,
        section: Section,
    }

    impl Sim {
        fn new() -> Sim {
            Sim::with(cfg())
        }
        fn with(c: PatternConfig) -> Sim {
            let hop_s = 256.0 / 48_000.0;
            Sim {
                mem: PatternMemory::new(&c, hop_s, [0.0; 4]),
                hop_s,
                bpm: 172.0,
                frame: 0,
                section: Section::Groove,
            }
        }
        fn bar_s(&self) -> f64 {
            240.0 / f64::from(self.bpm)
        }
        /// Run until `end` s. `odf(t)` gives stream 1's ODF; `detected(t)` whether an onset event fires.
        fn run(
            &mut self,
            end: f64,
            odf: impl Fn(f64) -> f32,
            detected: impl Fn(f64) -> bool,
        ) -> Vec<Event> {
            let mut out = Vec::new();
            loop {
                self.frame += 1;
                let t = self.frame as f64 * self.hop_s;
                if t > end {
                    return out;
                }
                let bar_phase = ((t / self.bar_s()).fract()) as f32;
                let v = odf(t);
                let ev = [Event {
                    kind: EventKind::Snare,
                    strength: 1.0,
                    time: t,
                }];
                let events: &[Event] = if detected(t) { &ev } else { &[] };
                self.mem.update(
                    &PatternInput {
                        time: t,
                        silent: false,
                        tempo_bpm: self.bpm,
                        tempo_conf: 0.9,
                        bar_phase,
                        odf: [0.01, v, 0.01, 0.01],
                        thr: [f32::INFINITY, if v > 0.5 { 0.4 } else { 1.0 }, 1.0, 1.0],
                        events,
                        section: self.section,
                    },
                    &mut out,
                );
            }
        }
    }

    /// Hits on slots 0, 4, 6, 10, 12 of every bar (a broken beat); in odd bars at a low level.
    const PATTERN: [usize; 5] = [0, 4, 6, 10, 12];

    fn on_slot(t: f64, bar_s: f64, hop_s: f64) -> Option<(usize, usize)> {
        let x = t / bar_s * SLOTS as f64;
        let j = x.round();
        // The hit's flux lasts two hops starting at the slot.
        let dt = (x - j) * bar_s / SLOTS as f64;
        if (0.0..2.0 * hop_s).contains(&dt) {
            let j = j as usize;
            Some((j / SLOTS, j % SLOTS))
        } else {
            None
        }
    }

    #[test]
    fn fills_quiet_bars_on_time() {
        let mut sim = Sim::new();
        let (bar_s, hop_s) = (sim.bar_s(), sim.hop_s);
        let odf = |t: f64| match on_slot(t, bar_s, hop_s) {
            Some((bar, k)) if PATTERN.contains(&k) => {
                if bar % 2 == 0 {
                    1.0
                } else {
                    0.12
                }
            }
            _ => 0.01,
        };
        let detected = |t: f64| {
            on_slot(t, bar_s, hop_s).is_some_and(|(bar, k)| {
                bar % 2 == 0 && PATTERN.contains(&k) && (t / bar_s * 16.0).fract() < 0.5
            })
        };
        let events = sim.run(16.0 * bar_s, odf, detected);
        // After the pattern is learned (4 bars), every quiet bar's pattern slot gets exactly one PatternHit,
        // on time, and no loud slot or empty slot does.
        let learned = 4.0 * bar_s;
        let mut expected = Vec::new();
        for bar in (5..16).step_by(2) {
            for k in PATTERN {
                expected.push((bar as f64 + k as f64 / 16.0) * bar_s);
            }
        }
        let got: Vec<f64> = events
            .iter()
            .filter(|e| e.time > learned)
            .map(|e| e.time)
            .collect();
        assert_eq!(got.len(), expected.len(), "{got:?}");
        for (g, e) in got.iter().zip(&expected) {
            assert!((g - e).abs() <= hop_s, "PatternHit at {g} vs slot {e}");
        }
        assert!(
            events
                .iter()
                .all(|e| e.kind == EventKind::PatternHit { stream: 1 })
        );
        assert!(
            events
                .iter()
                .all(|e| e.strength > 0.05 && e.strength <= 1.0)
        );
        for k in 0..SLOTS {
            let w = sim.mem.weight(1, k);
            assert_eq!(PATTERN.contains(&k), w > 0.5, "slot {k} weight {w}");
        }
    }

    #[test]
    fn predictions_stop_within_a_bar_when_the_pattern_stops() {
        let mut sim = Sim::new();
        let (bar_s, hop_s) = (sim.bar_s(), sim.hop_s);
        let stop = 12.0 * bar_s;
        // Every hit is quiet (never detected), so PatternHits fire on all of them while the pattern runs.
        let odf = |t: f64| match on_slot(t, bar_s, hop_s) {
            Some((_, k)) if PATTERN.contains(&k) && t < stop => 0.3,
            _ => 0.01,
        };
        let events = sim.run(20.0 * bar_s, odf, |_| false);
        let before = events
            .iter()
            .filter(|e| e.time > stop - 2.0 * bar_s - 0.01 && e.time < stop - 0.01)
            .count();
        assert_eq!(before, 2 * PATTERN.len());
        let last = events.last().unwrap().time;
        assert!(
            last < stop + bar_s,
            "predictions ran on until {last}, pattern stopped at {stop}"
        );
    }

    fn lead_cfg() -> PatternConfig {
        crate::tests::config().analysis.patterns
    }

    /// Snare-stream run where every PATTERN slot is loud and detected until `stop` (then silent drums);
    /// returns (event, stream time of the hop that emitted it).
    fn run_regular(
        sim: &mut Sim,
        end: f64,
        stop: f64,
        section_at: Option<f64>,
    ) -> Vec<(Event, f64)> {
        let (bar_s, hop_s) = (sim.bar_s(), sim.hop_s);
        let mut out = Vec::new();
        loop {
            sim.frame += 1;
            let t = sim.frame as f64 * hop_s;
            if t > end {
                return out;
            }
            if section_at.is_some_and(|s| t >= s) {
                sim.section = Section::Breakdown;
            }
            let hit =
                t < stop && on_slot(t, bar_s, hop_s).is_some_and(|(_, k)| PATTERN.contains(&k));
            let v = if hit { 1.0 } else { 0.01 };
            let ev = [Event {
                kind: EventKind::Snare,
                strength: 1.0,
                time: t,
            }];
            let first = hit && (t / bar_s * 16.0).fract() < 0.5;
            let mut evs = Vec::new();
            sim.mem.update(
                &PatternInput {
                    time: t,
                    silent: false,
                    tempo_bpm: sim.bpm,
                    tempo_conf: 0.9,
                    bar_phase: ((t / bar_s).fract()) as f32,
                    odf: [0.01, v, 0.01, 0.01],
                    thr: [f32::INFINITY, if v > 0.5 { 0.4 } else { 1.0 }, 1.0, 1.0],
                    events: if first { &ev } else { &[] },
                    section: sim.section,
                },
                &mut evs,
            );
            out.extend(evs.into_iter().map(|e| (e, t)));
        }
    }

    #[test]
    fn regular_groove_is_predicted_ahead_at_the_slot_time() {
        let c = lead_cfg();
        let mut sim = Sim::with(c.clone());
        let (bar_s, hop_s) = (sim.bar_s(), sim.hop_s);
        let out = run_regular(&mut sim, 16.0 * bar_s, f64::INFINITY, None);
        let lead = f64::from(c.lead_ms) / 1000.0;
        // After learning, every pattern slot of every bar is reported ahead, once, at the slot time.
        let late: Vec<_> = out
            .iter()
            .filter(|(e, _)| e.time > 10.0 * bar_s + 0.01 && e.time < 15.0 * bar_s + 0.01)
            .collect();
        assert_eq!(late.len(), 5 * PATTERN.len(), "{late:?}");
        for (e, at) in late {
            assert_eq!(e.kind, EventKind::PatternHit { stream: 1 });
            let x = e.time / bar_s * 16.0;
            assert!(
                (x - x.round()).abs() * bar_s / 16.0 < 1e-6,
                "on the slot: {}",
                e.time
            );
            let ahead = e.time - at;
            assert!(
                ahead > lead - hop_s - 1e-9 && ahead <= lead + 1e-9,
                "reported {:.1} ms ahead",
                ahead * 1e3
            );
        }
    }

    #[test]
    fn predictions_stop_after_missed_hits() {
        let c = lead_cfg();
        let mut sim = Sim::with(c.clone());
        let bar_s = sim.bar_s();
        let stop = 12.0 * bar_s; // a break: the drums stop dead
        let out = run_regular(&mut sim, 16.0 * bar_s, stop, None);
        let after = out.iter().filter(|(e, _)| e.time >= stop - 1e-9).count();
        assert!(
            after <= c.lead_max_misses as usize,
            "{after} predictions into the break"
        );
    }

    #[test]
    fn a_section_change_stops_predictions_at_once() {
        let c = lead_cfg();
        let mut sim = Sim::with(c.clone());
        let bar_s = sim.bar_s();
        let change = 12.0 * bar_s + 0.01;
        let out = run_regular(&mut sim, 16.0 * bar_s, f64::INFINITY, Some(change));
        // No leading prediction is reported after the change for `lead_cooldown_bars` (the hits are all
        // detected, so no fill-ins either).
        let cool = change + f64::from(c.lead_cooldown_bars) * bar_s - 0.05;
        let n = out
            .iter()
            .filter(|(_, at)| *at >= change && *at < cool)
            .count();
        assert_eq!(n, 0);
        assert!(out.iter().any(|(_, at)| *at >= cool), "predictions resume");
    }
}
