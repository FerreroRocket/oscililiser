//! The analyser against the synthetic fixtures (PLAN §2.5), with explicit tolerances.

use osc_analysis::Analyzer;
use osc_analysis::fixtures::{self, Fixture};
use osc_core::{Band, Config, Event, EventKind, MusicState};

fn config() -> Config {
    toml::from_str(osc_core::config::DEFAULT_TOML).unwrap()
}

struct Run {
    states: Vec<MusicState>,
    raw: Vec<osc_analysis::RawFeatures>,
    events: Vec<Event>,
    pitch_latency: f64,
}

fn run(fx: &Fixture) -> Run {
    run_scaled(fx, 1.0)
}

fn run_scaled(fx: &Fixture, gain: f32) -> Run {
    let cfg = config();
    let mut a = Analyzer::new(fx.sample_rate, &cfg);
    let block = a.hop_size() * 2;
    let (mut states, mut raw, mut events) = (Vec::new(), Vec::new(), Vec::new());
    let scaled: Vec<f32> = fx.samples.iter().map(|x| x * gain).collect();
    for chunk in scaled.chunks(block) {
        let (s, e) = a.process(chunk);
        events.extend(e);
        if states
            .last()
            .is_none_or(|l: &MusicState| l.frame != s.frame)
        {
            states.push(s);
            raw.push(*a.raw());
        }
    }
    Run {
        states,
        raw,
        events,
        pitch_latency: a.sub_pitch_latency_s(),
    }
}

/// Greedy one-to-one matching of detected vs truth times within `tol` seconds.
/// Returns (true positives, false positives, false negatives, signed offsets of matches).
fn match_times(detected: &[f64], truth: &[f64], tol: f64) -> (usize, usize, usize, Vec<f64>) {
    let mut used = vec![false; detected.len()];
    let mut offsets = Vec::new();
    for &t in truth {
        let best = detected
            .iter()
            .enumerate()
            .filter(|(i, d)| !used[*i] && (*d - t).abs() <= tol)
            .min_by(|a, b| (a.1 - t).abs().total_cmp(&(b.1 - t).abs()));
        if let Some((i, d)) = best {
            used[i] = true;
            offsets.push(d - t);
        }
    }
    let tp = offsets.len();
    (tp, detected.len() - tp, truth.len() - tp, offsets)
}

/// Truth onsets after the analyser's coincidence rule: a hit within `coincidence` of a higher-priority hit
/// (kick > snare > hat > other) is part of that hit, so it is not expected as a separate event.
fn merged_truth(fx: &Fixture, coincidence: f64) -> Vec<(f64, EventKind)> {
    let prio = |k: EventKind| k.lane();
    fx.truth
        .onsets
        .iter()
        .filter(|o| {
            !fx.truth
                .onsets
                .iter()
                .any(|p| prio(p.kind) < prio(o.kind) && (p.time - o.time).abs() <= coincidence)
        })
        .map(|o| (o.time, o.kind))
        .collect()
}

fn truth_times(truth: &[(f64, EventKind)], kind: EventKind) -> Vec<f64> {
    truth.iter().filter(|t| t.1 == kind).map(|t| t.0).collect()
}

fn times(events: &[Event], kind: EventKind) -> Vec<f64> {
    events
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| e.time)
        .collect()
}

#[test]
#[ignore = "diagnostic"]
fn odf_dump() {
    let name = std::env::var("FX").unwrap_or("jungle_170".into());
    let fx = fixtures::all(48_000)
        .into_iter()
        .find(|f| f.name == name)
        .unwrap();
    let r = run(&fx);
    let t_end: f64 = std::env::var("T")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    for (s, raw) in r
        .states
        .iter()
        .zip(&r.raw)
        .take_while(|(s, _)| s.time < t_end)
    {
        let o = raw.onset_odf;
        let t = raw.onset_threshold;
        let ev: Vec<_> = r
            .events
            .iter()
            .filter(|e| (e.time - s.time).abs() < 0.0027)
            .map(|e| e.kind.name())
            .collect();
        let tr: Vec<_> = fx
            .truth
            .onsets
            .iter()
            .filter(|e| (e.time - s.time).abs() < 0.0027)
            .map(|e| e.kind.name())
            .collect();
        let sh = raw.onset_share;
        println!(
            "{:7.4} K {:6.3}/{:6.3} S {:6.3}/{:6.3} H {:6.3}/{:6.3} B {:6.3}/{:6.3} share {:.2} {:.2} {:.2} {:.2} {:?} {:?}",
            s.time,
            o[0],
            t[0],
            o[1],
            t[1],
            o[2],
            t[2],
            o[3],
            t[3],
            sh[0],
            sh[1],
            sh[2],
            sh[3],
            tr,
            ev
        );
    }
}

#[test]
#[ignore = "diagnostic"]
fn fp_dump() {
    let name = std::env::var("FX").unwrap_or("amen_chopped".into());
    let fx = fixtures::all(48_000)
        .into_iter()
        .find(|f| f.name == name)
        .unwrap();
    let r = run(&fx);
    let kind_filter = std::env::var("KIND").ok();
    let only_fp = std::env::var("FP").is_ok();
    for e in r.events.iter().filter(|e| e.kind.is_percussive()) {
        if kind_filter.as_deref().is_some_and(|k| k != e.kind.name()) {
            continue;
        }
        if only_fp
            && fx
                .truth
                .onsets
                .iter()
                .any(|o| o.kind == e.kind && (o.time - e.time).abs() <= 0.05)
        {
            continue;
        }
        let near = fx
            .truth
            .onsets
            .iter()
            .min_by(|a, b| (a.time - e.time).abs().total_cmp(&(b.time - e.time).abs()));
        let n = near
            .map(|o| format!("{} {:+.1} ms", o.kind.name(), (e.time - o.time) * 1e3))
            .unwrap_or_default();
        println!(
            "{:8.4} {:6} {:.2}   nearest truth: {n}",
            e.time,
            e.kind.name(),
            e.strength
        );
    }
}

#[test]
#[ignore = "diagnostic: cargo test -p osc-analysis --test fixtures -- --ignored --nocapture"]
fn onset_report() {
    for fx in fixtures::all(48_000) {
        let r = run(&fx);
        let merged = merged_truth(&fx, 0.025);
        println!("== {}", fx.name);
        for kind in [
            EventKind::Kick,
            EventKind::Snare,
            EventKind::Hat,
            EventKind::Onset,
        ] {
            let det = times(&r.events, kind);
            let truth = truth_times(&merged, kind);
            if det.is_empty() && truth.is_empty() {
                continue;
            }
            let (tp, fp, fn_, off) = match_times(&det, &truth, 0.05);
            let mean = off.iter().sum::<f64>() / off.len().max(1) as f64;
            let spread = off.iter().map(|o| (o - mean).abs()).fold(0.0, f64::max);
            println!(
                "  {:>6}: det {:3} truth {:3}  tp {tp:3} fp {fp:3} fn {fn_:3}  offset mean {:+6.1} ms, max dev {:5.1} ms",
                kind.name(),
                det.len(),
                truth.len(),
                mean * 1e3,
                spread * 1e3
            );
        }
    }
}

/// Truth sub pitch at `t` (linear interpolation of the keypoints; 0 outside them or between sections).
fn truth_pitch(fx: &Fixture, t: f64) -> Option<f64> {
    let k = &fx.truth.sub_pitch;
    let i = k.windows(2).position(|w| w[0].0 <= t && t <= w[1].0)?;
    let (a, b) = (k[i], k[i + 1]);
    // Keypoint pairs with a jump (different values at a gap, e.g. silence) are not interpolated.
    if b.0 - a.0 > 1.0 && (a.1 - b.1).abs() > 1.0 && fx.truth.sections.len() > 1 {
        let in_gap = fx
            .truth
            .sections
            .iter()
            .any(|s| s.section == osc_core::Section::Breakdown && s.start <= t && t < s.end);
        if in_gap {
            return None;
        }
    }
    let u = (t - a.0) / (b.0 - a.0);
    Some(f64::from(a.1) + u * f64::from(b.1 - a.1))
}

#[test]
#[ignore = "diagnostic"]
fn pitch_report() {
    for name in ["sub_glide", "silence_drop"] {
        let fx = fixtures::all(48_000)
            .into_iter()
            .find(|f| f.name == name)
            .unwrap();
        let r = run(&fx);
        let (mut n, mut ok, mut errs) = (0, 0, Vec::new());
        for (s, raw) in r.states.iter().zip(&r.raw) {
            let t = s.time - r.pitch_latency;
            let Some(truth) = truth_pitch(&fx, t) else {
                continue;
            };
            if t < 0.2 {
                continue;
            }
            n += 1;
            if raw.sub_pitch_hz > 0.0 {
                ok += 1;
                errs.push((f64::from(raw.sub_pitch_hz) - truth).abs());
            }
        }
        errs.sort_by(f64::total_cmp);
        let p = |q: f64| {
            errs.get(((errs.len() as f64 - 1.0) * q) as usize)
                .copied()
                .unwrap_or(f64::NAN)
        };
        println!(
            "{name}: frames {n}, pitched {ok}, |err| p50 {:.3} p90 {:.3} p99 {:.3} max {:.3} Hz",
            p(0.5),
            p(0.9),
            p(0.99),
            p(1.0)
        );
    }
}

// ------------------------------------------------------------------------------------------ assertions

/// Expected onset quality per fixture and kind: (min precision, min recall, max |mean offset| ms,
/// max deviation from that mean ms). Matching window ±50 ms; truth merged by the coincidence rule.
struct OnsetSpec {
    fixture: &'static str,
    kind: EventKind,
    precision: f64,
    recall: f64,
    mean_ms: f64,
    dev_ms: f64,
}

const ONSET_SPECS: &[OnsetSpec] = &[
    // Event times are frame-quantised (hop = 5.33 ms), so a deviation of up to one hop is inherent.
    // Isolated clicks are broadband "other" onsets, every one.
    OnsetSpec {
        fixture: "click_174",
        kind: EventKind::Onset,
        precision: 1.0,
        recall: 1.0,
        mean_ms: 1.5,
        dev_ms: HOP_MS,
    },
    // Clean two-step: every kick and snare, correctly labelled.
    OnsetSpec {
        fixture: "jungle_170",
        kind: EventKind::Kick,
        precision: 1.0,
        recall: 1.0,
        mean_ms: 1.5,
        dev_ms: HOP_MS,
    },
    OnsetSpec {
        fixture: "jungle_170",
        kind: EventKind::Snare,
        precision: 1.0,
        recall: 1.0,
        mean_ms: 1.5,
        dev_ms: HOP_MS,
    },
    // Amen with chopped bars. Known limitations: 32nd-note snare rolls (44 ms apart, about one window)
    // are partly missed; ghost hats are sometimes split off snare tails.
    OnsetSpec {
        fixture: "amen_chopped",
        kind: EventKind::Kick,
        precision: 0.9,
        recall: 0.93,
        mean_ms: 3.0,
        dev_ms: 7.0,
    },
    OnsetSpec {
        fixture: "amen_chopped",
        kind: EventKind::Snare,
        precision: 0.95,
        recall: 0.7,
        mean_ms: 3.0,
        dev_ms: HOP_MS,
    },
    OnsetSpec {
        fixture: "amen_chopped",
        kind: EventKind::Hat,
        precision: 0.75,
        recall: 1.0,
        mean_ms: 2.0,
        dev_ms: HOP_MS,
    },
    // Kick + sustained 45/55 Hz sub. Known limitation: a kick's tail beating against the sub can lift
    // the low end again 25–90 ms later and give a second kick, hence the low kick precision.
    OnsetSpec {
        fixture: "silence_drop",
        kind: EventKind::Kick,
        precision: 0.6,
        recall: 0.9,
        mean_ms: 6.0,
        dev_ms: 15.0,
    },
    OnsetSpec {
        fixture: "silence_drop",
        kind: EventKind::Snare,
        precision: 1.0,
        recall: 0.95,
        mean_ms: 2.0,
        dev_ms: HOP_MS,
    },
];

/// One analysis hop at 48 kHz, in ms (plus rounding slack).
const HOP_MS: f64 = 5.4;

#[test]
fn onsets_match_truth() {
    let fxs = fixtures::all(48_000);
    let mut failures = Vec::new();
    let mut runs = std::collections::HashMap::new();
    for spec in ONSET_SPECS {
        let fx = fxs.iter().find(|f| f.name == spec.fixture).unwrap();
        let r = runs.entry(spec.fixture).or_insert_with(|| run(fx));
        let det = times(&r.events, spec.kind);
        let truth = truth_times(&merged_truth(fx, 0.025), spec.kind);
        let (tp, fp, fn_, off) = match_times(&det, &truth, 0.05);
        let precision = tp as f64 / (tp + fp).max(1) as f64;
        let recall = tp as f64 / (tp + fn_).max(1) as f64;
        let mean = off.iter().sum::<f64>() / off.len().max(1) as f64;
        let dev = off.iter().map(|o| (o - mean).abs()).fold(0.0, f64::max);
        let line = format!(
            "{} {}: P {precision:.2} (≥{}) R {recall:.2} (≥{}) mean {:+.1} ms (≤{}) dev {:.1} ms (≤{})",
            spec.fixture,
            spec.kind.name(),
            spec.precision,
            spec.recall,
            mean * 1e3,
            spec.mean_ms,
            dev * 1e3,
            spec.dev_ms
        );
        println!("{line}");
        if precision < spec.precision
            || recall < spec.recall
            || mean.abs() * 1e3 > spec.mean_ms
            || dev * 1e3 > spec.dev_ms
        {
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "onset specs failed:\n{}",
        failures.join("\n")
    );
}

#[test]
fn no_onsets_in_steady_or_rising_tones() {
    for (name, max_events) in [("sub_glide", 0), ("noise_riser", 3)] {
        let fx = fixtures::all(48_000)
            .into_iter()
            .find(|f| f.name == name)
            .unwrap();
        let r = run(&fx);
        let n = r.events.iter().filter(|e| e.kind.is_percussive()).count();
        assert!(
            n <= max_events,
            "{name}: {n} percussive events (max {max_events})"
        );
    }
}

fn pitch_errors(fx: &Fixture, r: &Run) -> (usize, Vec<f64>) {
    let mut frames = 0;
    let mut errs = Vec::new();
    for (s, raw) in r.states.iter().zip(&r.raw) {
        let t = s.time - r.pitch_latency;
        let Some(truth) = truth_pitch(fx, t) else {
            continue;
        };
        if t < 0.2 {
            continue;
        }
        frames += 1;
        if raw.sub_pitch_hz > 0.0 {
            errs.push((f64::from(raw.sub_pitch_hz) - truth).abs());
        }
    }
    errs.sort_by(f64::total_cmp);
    (frames, errs)
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * q) as usize]
}

/// A pure sine gliding 40 → 80 Hz: pitched on every frame, within 0.25 Hz of the truth at the window centre.
#[test]
fn sub_pitch_tracks_glide() {
    let fx = fixtures::sub_glide(48_000);
    let r = run(&fx);
    let (frames, errs) = pitch_errors(&fx, &r);
    assert_eq!(errs.len(), frames, "every frame should be pitched");
    assert!(
        quantile(&errs, 1.0) < 0.25,
        "max error {:.3} Hz",
        quantile(&errs, 1.0)
    );
    assert!(r.raw.iter().skip(100).all(|x| x.sub_pitch_conf > 0.9));
    // MusicState carries the same value.
    assert!(
        r.states
            .iter()
            .zip(&r.raw)
            .all(|(s, x)| s.sub_pitch_hz == x.sub_pitch_hz)
    );
}

/// 45 Hz then 55 Hz sub under kicks: pitched on ≥90% of frames (kick attacks mask it briefly), median
/// within 0.3 Hz, 90% within 2.5 Hz (kick sweeps bend it), and unpitched in the silent bars.
#[test]
fn sub_pitch_under_kicks() {
    let fx = fixtures::silence_drop(48_000);
    let r = run(&fx);
    let (frames, errs) = pitch_errors(&fx, &r);
    assert!(
        errs.len() as f64 >= 0.9 * frames as f64,
        "{} of {frames} pitched",
        errs.len()
    );
    assert!(
        quantile(&errs, 0.5) < 0.3,
        "median {:.3}",
        quantile(&errs, 0.5)
    );
    assert!(
        quantile(&errs, 0.9) < 2.5,
        "p90 {:.3}",
        quantile(&errs, 0.9)
    );
    let t_sil = fx.truth.event_time(EventKind::Silence).unwrap();
    let t_drop = fx.truth.event_time(EventKind::Resume).unwrap();
    for (s, x) in r.states.iter().zip(&r.raw) {
        let t = s.time - r.pitch_latency;
        if t > t_sil + 0.2 && t < t_drop - 0.2 {
            assert_eq!(x.sub_pitch_hz, 0.0, "pitched in silence at {t}");
        }
    }
}

/// Rule 4: the same music mastered 20 dB quieter gives the same normalised features (after warm-up).
#[test]
fn normalised_features_ignore_mastering_gain() {
    let fx = fixtures::amen_chopped(48_000);
    let (loud, quiet) = (run_scaled(&fx, 1.0), run_scaled(&fx, 0.1));
    let mut worst = (0.0f32, String::new());
    for (a, b) in loud
        .states
        .iter()
        .zip(&quiet.states)
        .filter(|(a, _)| a.time > 8.0)
    {
        let mut pairs: Vec<(String, f32, f32)> = Band::ALL
            .iter()
            .map(|&band| {
                (
                    band.name().to_string(),
                    a.band(band).fast,
                    b.band(band).fast,
                )
            })
            .collect();
        pairs.extend([
            ("loudness".into(), a.loudness.fast, b.loudness.fast),
            ("centroid".into(), a.centroid.fast, b.centroid.fast),
            ("rolloff".into(), a.rolloff.fast, b.rolloff.fast),
            ("flatness".into(), a.flatness.fast, b.flatness.fast),
            (
                "stereo_width".into(),
                a.stereo_width.fast,
                b.stereo_width.fast,
            ),
        ]);
        for (name, x, y) in pairs {
            if (x - y).abs() > worst.0 {
                worst = ((x - y).abs(), format!("{name} at {:.2} s", a.time));
            }
        }
    }
    assert!(
        worst.0 < 0.02,
        "max difference {:.4} ({})",
        worst.0,
        worst.1
    );
    // Raw loudness is not normalised: it drops by the gain.
    let (la, lb) = (
        loud.raw.last().unwrap().loudness_lufs,
        quiet.raw.last().unwrap().loudness_lufs,
    );
    assert!(((la - lb) - 20.0).abs() < 0.1, "{la} vs {lb}");
}

/// Onset detection still finds the drums 20 dB quieter.
#[test]
fn onsets_survive_quiet_mastering() {
    let fx = fixtures::jungle_170(48_000);
    let r = run_scaled(&fx, 0.1);
    for kind in [EventKind::Kick, EventKind::Snare] {
        let (tp, fp, fn_, _) =
            match_times(&times(&r.events, kind), &fx.truth.onset_times(kind), 0.05);
        assert!(
            fp == 0 && fn_ <= 1,
            "{}: tp {tp} fp {fp} fn {fn_}",
            kind.name()
        );
    }
}

/// The riser gets brighter and stays noisy; the glide stays tonal and in the sub/bass bands.
#[test]
fn tone_features_follow_the_signal() {
    let riser = run(&fixtures::noise_riser(48_000));
    let at = |r: &Run, t: f64| r.raw[r.states.iter().position(|s| s.time >= t).unwrap()];
    let (early, late) = (at(&riser, 1.0).spectral, at(&riser, 9.0).spectral);
    // High-passed white noise is HF-dominated throughout, so the centroid only creeps up; the sweep shows
    // as the low end draining away relative to the top.
    assert!(
        late.centroid_hz > early.centroid_hz + 1000.0,
        "{} → {}",
        early.centroid_hz,
        late.centroid_hz
    );
    assert!(late.rolloff_hz > early.rolloff_hz);
    let tilt = |f: &osc_analysis::SpectralFrame| f.band_db[6] - f.band_db[1];
    assert!(
        tilt(&late) > tilt(&early) + 20.0,
        "air − bass: {} → {}",
        tilt(&early),
        tilt(&late)
    );
    assert!(
        early.flatness > 0.3 && late.flatness > 0.3,
        "{} {}",
        early.flatness,
        late.flatness
    );
    // The raw level rises by most of the riser's 34 dB. (Normalised features read ≈1 throughout: in the
    // first 30 s a monotonic rise is always at its own top. In real music the window holds the last drop.)
    let (l1, l9) = (at(&riser, 1.0).loudness_lufs, at(&riser, 9.0).loudness_lufs);
    assert!(l9 > l1 + 20.0, "{l1} → {l9} LUFS");
    // The riser has slight decorrelation; mono fixtures have none.
    assert!(at(&riser, 5.0).width > 0.0005);

    let glide = run(&fixtures::sub_glide(48_000));
    let g = at(&glide, 6.0);
    assert!(g.spectral.flatness < 0.05, "{}", g.spectral.flatness);
    assert_eq!(g.width, 0.0);
    let db = g.spectral.band_db;
    assert!(db[0].max(db[1]) > db[3] + 40.0, "{db:?}");
    // Empty bands read 0 after normalisation.
    for band in [Band::HighMid, Band::Presence, Band::Air] {
        assert!(
            glide
                .states
                .iter()
                .filter(|s| s.time > 1.0)
                .all(|s| s.band(band).value == 0.0),
            "{} should read empty under a pure sub sine",
            band.name()
        );
    }
}

/// In digital silence every normalised level is 0 and loudness sits on its floor.
#[test]
fn silence_reads_as_nothing() {
    let fx = fixtures::silence_drop(48_000);
    let r = run(&fx);
    let t_sil = fx.truth.event_time(EventKind::Silence).unwrap();
    let t_drop = fx.truth.event_time(EventKind::Resume).unwrap();
    let mid = r
        .states
        .iter()
        .zip(&r.raw)
        .find(|(s, _)| s.time >= (t_sil + t_drop) / 2.0 + 0.5)
        .unwrap();
    assert!(mid.0.silent);
    assert!(
        mid.0.bands.iter().all(|b| b.value == 0.0),
        "{:?}",
        mid.0.bands
    );
    assert_eq!(mid.0.loudness.value, 0.0);
    assert_eq!(mid.1.loudness_lufs, -70.0);
}

#[test]
#[ignore = "diagnostic"]
fn gain_report() {
    for fx in fixtures::all(48_000) {
        let r = run(&fx);
        let g: Vec<f32> = r.raw.iter().map(|x| x.onset_gain_db).collect();
        let n = g.len();
        println!(
            "{:14} gain dB at 25% {:+.1}  50% {:+.1}  end {:+.1}",
            fx.name,
            g[n / 4],
            g[n / 2],
            g[n - 1]
        );
    }
}

/// Noise has no pitch: the riser is pitched on under 1% of frames.
#[test]
fn noise_is_unpitched() {
    let r = run(&fixtures::noise_riser(48_000));
    let active: Vec<_> = r
        .states
        .iter()
        .zip(&r.raw)
        .filter(|(s, _)| s.time > 0.5 && s.time < 10.0)
        .collect();
    let pitched = active.iter().filter(|(_, x)| x.sub_pitch_hz > 0.0).count();
    assert!(
        pitched * 100 < active.len(),
        "{pitched} of {} frames pitched",
        active.len()
    );
}

/// FFT and hop sizes scale with the sample rate, so 44.1 and 96 kHz input meet the 48 kHz expectations
/// (at 96 kHz an unscaled 2048 window is one sub period long and the bass level ripples into kicks),
/// and the same sub pitch.
#[test]
fn sample_rate_does_not_change_the_result() {
    for sr in [44_100, 96_000] {
        let fx = fixtures::silence_drop(sr);
        let r = run(&fx);
        for kind in [EventKind::Kick, EventKind::Snare] {
            let truth = truth_times(&merged_truth(&fx, 0.025), kind);
            let (tp, fp, fn_, _) = match_times(&times(&r.events, kind), &truth, 0.05);
            // Same bar as the 48 kHz specs: kick precision ≥ 0.6 (sub-beating doubles), recall ≥ 0.9.
            let min_precision = if kind == EventKind::Kick { 0.6 } else { 1.0 };
            assert!(
                tp as f64 >= min_precision * (tp + fp) as f64 && tp * 10 >= 9 * truth.len(),
                "{sr} Hz {}: tp {tp} fp {fp} fn {fn_}",
                kind.name()
            );
        }
        let (frames, errs) = pitch_errors(&fx, &r);
        assert!(
            errs.len() as f64 >= 0.9 * frames as f64,
            "{sr} Hz: {} of {frames} pitched",
            errs.len()
        );
        assert!(
            quantile(&errs, 0.5) < 0.3,
            "{sr} Hz: median pitch error {:.3}",
            quantile(&errs, 0.5)
        );
    }
}

// ------------------------------------------------------------------------------------------ rhythm

/// Beats the clock produced: every wrap of `beat_phase`, dated back to phase 0.
fn clock_beats(r: &Run, after: f64) -> Vec<f64> {
    r.states
        .windows(2)
        .filter(|w| w[1].tempo_bpm > 0.0 && w[1].beat_phase < w[0].beat_phase - 0.5)
        .map(|w| w[1].time - f64::from(w[1].beat_phase) * 60.0 / f64::from(w[1].tempo_bpm))
        .filter(|&t| t >= after)
        .collect()
}

/// Bar starts the clock produced: wraps of `bar_phase`.
fn clock_bars(r: &Run, after: f64) -> Vec<f64> {
    r.states
        .windows(2)
        .filter(|w| w[1].tempo_bpm > 0.0 && w[1].bar_phase < w[0].bar_phase - 0.5)
        .map(|w| w[1].time - f64::from(w[1].bar_phase) * 240.0 / f64::from(w[1].tempo_bpm))
        .filter(|&t| t >= after)
        .collect()
}

fn truth_grid(fx: &Fixture, every_beats: f64, after: f64) -> Vec<f64> {
    let t0 = fx.truth.first_downbeat.unwrap();
    let p = 60.0 / f64::from(fx.truth.bpm.unwrap()) * every_beats;
    let end = fx.samples.len() as f64 / 2.0 / f64::from(fx.sample_rate);
    (0..)
        .map(|k| t0 + k as f64 * p)
        .skip_while(|&t| t < after)
        .take_while(|&t| t < end - 0.1)
        .collect()
}

fn f_measure(est: &[f64], truth: &[f64], tol: f64) -> f64 {
    let (tp, fp, fn_, _) = match_times(est, truth, tol);
    2.0 * tp as f64 / (2 * tp + fp + fn_).max(1) as f64
}

/// Tempo, beats, downbeats and half-time on every fixture with a beat (PLAN §2.3 Rhythm).
#[test]
fn beat_clock_locks_to_fixtures() {
    // (fixture, bar-start F minimum (None: no downbeat evidence), half_time expected)
    let specs: [(&str, Option<f64>, bool); 5] = [
        ("click_174", None, false),
        ("jungle_170", Some(0.9), false),
        ("halftime_174", Some(0.9), true),
        ("amen_chopped", Some(0.9), false),
        ("silence_drop", Some(0.9), false),
    ];
    let fxs = fixtures::all(48_000);
    let mut failures = Vec::new();
    for (name, bar_min, half) in specs {
        let fx = fxs.iter().find(|f| f.name == name).unwrap();
        let r = run(fx);
        let bpm = fx.truth.bpm.unwrap();
        let settled: Vec<&MusicState> = r.states.iter().filter(|s| s.time >= 8.0).collect();
        let mut tempi: Vec<f32> = settled.iter().map(|s| s.tempo_bpm).collect();
        tempi.sort_by(f32::total_cmp);
        let median = tempi[tempi.len() / 2];
        let beat_f = f_measure(&clock_beats(&r, 5.0), &truth_grid(fx, 1.0, 5.0), 0.07);
        let bar_f = f_measure(&clock_bars(&r, 8.0), &truth_grid(fx, 4.0, 8.0), 0.07);
        let half_share =
            settled.iter().filter(|s| s.half_time).count() as f64 / settled.len() as f64;
        let line = format!(
            "{name}: tempo {median:.2} (truth {bpm}), beat F {beat_f:.3}, bar F {bar_f:.3}, half_time {:.0} %",
            100.0 * half_share
        );
        println!("{line}");
        let half_ok = if half {
            half_share >= 0.8
        } else {
            half_share <= 0.1
        };
        if (median - bpm).abs() > 1.0
            || beat_f < 0.95
            || bar_min.is_some_and(|m| bar_f < m)
            || !half_ok
        {
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "rhythm specs failed:\n{}",
        failures.join("\n")
    );
}

/// Through the two silent bars of `silence_drop` the clock keeps running (flywheel) with falling
/// confidence, and the drop lands on its beats without re-locking.
#[test]
fn beat_clock_flywheels_through_silence() {
    let fx = fixtures::silence_drop(48_000);
    let r = run(&fx);
    let silence = fx
        .truth
        .events
        .iter()
        .find(|e| e.kind == EventKind::Silence)
        .unwrap()
        .time;
    let drop = fx
        .truth
        .events
        .iter()
        .find(|e| e.kind == EventKind::Resume)
        .unwrap()
        .time;
    let at = |t: f64| r.states.iter().find(|s| s.time >= t).unwrap();
    let (before, end_of_gap) = (at(silence - 0.05), at(drop - 0.02));
    assert!(end_of_gap.tempo_bpm > 0.0, "clock stopped in the silence");
    assert!(
        end_of_gap.tempo_conf < before.tempo_conf,
        "confidence should decay in the silence: {} → {}",
        before.tempo_conf,
        end_of_gap.tempo_conf
    );
    // Beats predicted inside the silence and the first bar of the drop are on the grid.
    let est: Vec<f64> = clock_beats(&r, silence)
        .into_iter()
        .filter(|&t| t < drop + 1.4)
        .collect();
    let truth: Vec<f64> = truth_grid(&fx, 1.0, silence)
        .into_iter()
        .filter(|&t| t < drop + 1.4)
        .collect();
    let f = f_measure(&est, &truth, 0.04);
    assert!(
        f >= 0.95,
        "flywheel beats F {f:.3} (±40 ms)\nest {est:?}\ntruth {truth:?}"
    );
}

/// `next_beat_at` is a prediction: always ahead of `time`, and on a true beat.
#[test]
fn next_beat_at_predicts_the_beat() {
    let fx = fixtures::amen_chopped(48_000);
    let r = run(&fx);
    let grid = truth_grid(&fx, 1.0, 0.0);
    let settled: Vec<&MusicState> = r.states.iter().filter(|s| s.time >= 8.0).collect();
    let mut ok = 0;
    for s in &settled {
        assert!(
            s.next_beat_at >= s.time,
            "next_beat_at {} < time {}",
            s.next_beat_at,
            s.time
        );
        assert!(s.next_beat_at - s.time <= 60.0 / f64::from(s.tempo_bpm) + 1e-6);
        let err = grid
            .iter()
            .map(|g| (g - s.next_beat_at).abs())
            .fold(f64::INFINITY, f64::min);
        if err <= 0.03 {
            ok += 1;
        }
    }
    let share = ok as f64 / settled.len() as f64;
    assert!(
        share >= 0.95,
        "next_beat_at within ±30 ms of a true beat on {:.1} % of hops",
        100.0 * share
    );
}

/// Phase 10D: deciding ownership early (`early_hops`) must keep who owns each hit, including the
/// kick + snare / hat coincidences of the drum fixtures, and must report the kick earlier.
#[test]
fn early_ownership_decision_keeps_owners_and_reports_kicks_sooner() {
    // (event, stream time of the hop that reported it)
    let analyse = |cfg: &Config, fx: &Fixture| {
        let mut a = Analyzer::new(fx.sample_rate, cfg);
        let mut out = Vec::new();
        for chunk in fx.samples.chunks(a.hop_size() * 2) {
            let (s, e) = a.process(chunk);
            out.extend(
                e.into_iter()
                    .filter(|e| e.kind.is_percussive())
                    .map(|e| (e, s.time)),
            );
        }
        out
    };
    let early = config();
    let mut late = config();
    late.analysis.onset.early_hops = [99; 4]; // always wait the whole coincidence window
    let (mut lags_early, mut lags_late) = (Vec::new(), Vec::new());
    for fx in [
        fixtures::jungle_170(48_000),
        fixtures::amen_chopped(48_000),
        fixtures::silence_drop(48_000),
    ] {
        let (a, b) = (analyse(&early, &fx), analyse(&late, &fx));
        // Same hits, same owners (event times are exact, so match on time and kind).
        let same = a
            .iter()
            .filter(|(e, _)| {
                b.iter()
                    .any(|(f, _)| f.kind == e.kind && (f.time - e.time).abs() < 1e-6)
            })
            .count();
        assert!(
            same * 100 >= 98 * a.len().max(b.len()),
            "{}: {} of {} / {} events agree",
            fx.name,
            same,
            a.len(),
            b.len()
        );
        let kick_lags = |v: &[(Event, f64)]| -> Vec<f64> {
            v.iter()
                .filter(|(e, _)| e.kind == EventKind::Kick)
                .map(|(e, r)| r - e.time)
                .collect()
        };
        lags_early.extend(kick_lags(&a));
        lags_late.extend(kick_lags(&b));
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    assert!(
        mean(&lags_early) + 0.005 <= mean(&lags_late),
        "kick report lag {:.1} ms early vs {:.1} ms",
        1e3 * mean(&lags_early),
        1e3 * mean(&lags_late)
    );
}
