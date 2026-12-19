//! Simulated two-clock tests: a capture device and an output device on independent, drifting clocks,
//! with callback jitter, driving the real `CaptureSide` / `PlaybackSide`.

use super::*;

/// Channel 0 of the test signal: the capture frame index, scaled (Catmull-Rom reproduces a linear
/// ramp exactly, so the output tells which input frame is being played).
const RAMP_SCALE: f32 = 1e-3;
const SINE_AMP: f32 = 0.5;

#[derive(Clone, Copy)]
struct Sim {
    in_rate: u32,
    out_rate: u32,
    in_ch: usize,
    out_ch: usize,
    /// Capture clock error (fraction, 200e-6 = +200 ppm).
    drift_in: f64,
    /// Output clock error.
    drift_out: f64,
    packet: usize,
    period: usize,
    delay_s: f64,
    /// Peak callback jitter, uniform ±. Seconds.
    jitter_s: f64,
    sine_hz: f64,
}

impl Sim {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Sim {
            in_rate,
            out_rate,
            in_ch: 2,
            out_ch: 2,
            drift_in: 0.0,
            drift_out: 0.0,
            packet: in_rate as usize / 100,
            period: out_rate as usize / 100,
            delay_s: 0.12,
            jitter_s: 0.001,
            sine_hz: 440.0,
        }
    }

    fn params(&self) -> SyncParams {
        SyncParams {
            in_rate: self.in_rate,
            in_channels: self.in_ch,
            out_rate: self.out_rate,
            out_channels: self.out_ch,
            delay_s: self.delay_s,
            max_delay_s: 1.0,
            resync_s: 0.015,
            max_correction: 1e-3,
        }
    }

    fn in_rate_true(&self) -> f64 {
        f64::from(self.in_rate) * (1.0 + self.drift_in)
    }

    fn out_rate_true(&self) -> f64 {
        f64::from(self.out_rate) * (1.0 + self.drift_out)
    }
}

/// One rendered output block.
struct Block<'a> {
    /// True time the first frame is handed to the device. Seconds.
    t0: f64,
    out: &'a [f32],
}

struct Runner {
    sim: Sim,
    cap: CaptureSide,
    play: PlaybackSide,
    handle: SyncHandle,
    k_in: u64,
    m_out: u64,
    rng: u64,
    in_buf: Vec<f32>,
    out_buf: Vec<f32>,
}

impl Runner {
    fn new(sim: Sim) -> Self {
        let (cap, play, handle) = delay_line(sim.params());
        Runner {
            sim,
            cap,
            play,
            handle,
            k_in: 0,
            m_out: 0,
            rng: 0x9E37_79B9_7F4A_7C15,
            in_buf: vec![0.0; sim.packet * sim.in_ch],
            out_buf: vec![0.0; sim.period * sim.out_ch],
        }
    }

    fn jitter(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        let u = (self.rng >> 11) as f64 / (1u64 << 53) as f64;
        (2.0 * u - 1.0) * self.sim.jitter_s
    }

    /// Run until `t_end`. `capture_on(t)` / `output_on(t)` = false simulate a silent loopback
    /// (no packets) or a stalled output device.
    fn run(
        &mut self,
        t_end: f64,
        capture_on: &dyn Fn(f64) -> bool,
        output_on: &dyn Fn(f64) -> bool,
        on_block: &mut dyn FnMut(&Block, &SyncHandle),
    ) {
        let s = self.sim;
        loop {
            let t_in = (self.k_in + 1) as f64 * s.packet as f64 / s.in_rate_true();
            let t_out = self.m_out as f64 * s.period as f64 / s.out_rate_true();
            let t = t_in.min(t_out);
            if t >= t_end {
                return;
            }
            if t_in <= t_out {
                let first = self.k_in * s.packet as u64;
                for f in 0..s.packet {
                    let idx = first + f as u64;
                    for c in 0..s.in_ch {
                        self.in_buf[f * s.in_ch + c] = if c == 0 {
                            idx as f32 * RAMP_SCALE
                        } else {
                            let ph = std::f64::consts::TAU * s.sine_hz * idx as f64
                                / f64::from(s.in_rate);
                            SINE_AMP * ph.sin() as f32
                        };
                    }
                }
                if capture_on(t_in) {
                    let now = t_in + self.jitter();
                    self.cap.push(&self.in_buf, now);
                }
                self.k_in += 1;
            } else {
                if output_on(t_out) {
                    let now = t_out + self.jitter();
                    self.play.render(&mut self.out_buf, now);
                    on_block(
                        &Block {
                            t0: t_out,
                            out: &self.out_buf,
                        },
                        &self.handle,
                    );
                }
                self.m_out += 1;
            }
        }
    }
}

fn always(_: f64) -> bool {
    true
}

/// Actual delay of a block's first frame, from its ramp value: play time − capture time. Seconds.
/// `None` while silent or fading.
fn actual_delay(sim: &Sim, b: &Block) -> Option<f64> {
    let v = b.out[0];
    if v <= 0.0 {
        return None;
    }
    let idx = f64::from(v) / f64::from(RAMP_SCALE);
    Some(b.t0 - (idx + 1.0) / sim.in_rate_true())
}

/// Largest |second difference| of channel `ch` across consecutive blocks between `from` and `to`.
struct Curvature {
    ch: usize,
    from: f64,
    to: f64,
    prev: [f32; 2],
    n: usize,
    max: f32,
    at: f64,
}

impl Curvature {
    fn new(ch: usize, from: f64, to: f64) -> Self {
        Curvature {
            ch,
            from,
            to,
            prev: [0.0; 2],
            n: 0,
            max: 0.0,
            at: 0.0,
        }
    }

    fn feed(&mut self, b: &Block, out_ch: usize) {
        if b.t0 < self.from || b.t0 > self.to {
            self.n = 0;
            return;
        }
        for (i, f) in b.out.chunks_exact(out_ch).enumerate() {
            let x = f[self.ch];
            if self.n >= 2 {
                let d2 = (x - 2.0 * self.prev[1] + self.prev[0]).abs();
                if d2 > self.max {
                    self.max = d2;
                    self.at = b.t0 + i as f64 / 48_000.0;
                }
            }
            self.prev = [self.prev[1], x];
            self.n += 1;
        }
    }
}

/// Second difference of the clean sine at the output rate: the bound a click-free output stays near.
fn sine_d2(sim: &Sim) -> f32 {
    let w = std::f64::consts::TAU * sim.sine_hz / f64::from(sim.out_rate);
    (f64::from(SINE_AMP) * w * w) as f32
}

fn steady_state(drift_ppm: f64) {
    let mut sim = Sim::new(48_000, 48_000);
    sim.drift_in = drift_ppm * 1e-6;
    sim.drift_out = -drift_ppm * 0.25e-6; // the other device drifts a little the other way
    let mut r = Runner::new(sim);
    let settle = 30.0;
    let (mut lo, mut hi, mut n) = (f64::INFINITY, f64::NEG_INFINITY, 0usize);
    let mut stats_at_settle = None;
    let (mut corr_sum, mut corr_n) = (0.0, 0usize);
    r.run(600.0, &always, &always, &mut |b, h| {
        if b.t0 < settle {
            return;
        }
        if stats_at_settle.is_none() {
            stats_at_settle = Some(h.stats());
        }
        corr_sum += h.stats().correction_ppm;
        corr_n += 1;
        if let Some(d) = actual_delay(&sim, b) {
            lo = lo.min(d);
            hi = hi.max(d);
            n += 1;
        }
    });
    let st = r.handle.stats();
    let at = stats_at_settle.unwrap();
    println!(
        "drift {drift_ppm:+} ppm: delay {:.3}..{:.3} ms over {n} blocks, correction {:.1} ppm, {st:?}",
        lo * 1e3,
        hi * 1e3,
        st.correction_ppm
    );
    assert!(n > 50_000, "too few measured blocks: {n}");
    assert!(
        (lo - sim.delay_s).abs() <= 0.002 && (hi - sim.delay_s).abs() <= 0.002,
        "delay left D ± 2 ms: {:.3}..{:.3} ms",
        lo * 1e3,
        hi * 1e3
    );
    assert_eq!(
        (st.underruns, st.skips, st.holds, st.dropped_frames),
        (at.underruns, at.skips, at.holds, 0),
        "no glitches after settling"
    );
    // The loop found the drift: +200 ppm capture vs −50 ppm output → ≈ +250 ppm on average.
    let expect = drift_ppm * 1.25;
    let mean = corr_sum / corr_n as f64;
    println!("mean correction {mean:.1} ppm (expected {expect})");
    assert!(
        (mean - expect).abs() < 5.0,
        "correction {mean} ppm, expected ≈ {expect}"
    );
}

#[test]
fn steady_state_holds_delay_with_plus_200ppm_drift_for_10_minutes() {
    steady_state(200.0);
}

#[test]
fn steady_state_holds_delay_with_minus_200ppm_drift_for_10_minutes() {
    steady_state(-200.0);
}

#[test]
fn sine_has_no_discontinuities_through_drift_correction() {
    for drift in [200e-6, -200e-6] {
        let mut sim = Sim::new(48_000, 48_000);
        sim.drift_in = drift;
        sim.sine_hz = 440.0;
        let mut r = Runner::new(sim);
        // From after the first fade-in, through the whole convergence of the drift loop.
        let mut curv = Curvature::new(1, 0.5, 60.0);
        r.run(60.0, &always, &always, &mut |b, _| curv.feed(b, sim.out_ch));
        let bound = sine_d2(&sim);
        println!(
            "drift {drift:e}: max |d²| {:.5} at {:.3} s (clean sine {bound:.5})",
            curv.max, curv.at
        );
        assert!(
            curv.max < bound * 1.05,
            "discontinuity {} > {}",
            curv.max,
            bound
        );
        let st = r.handle.stats();
        assert_eq!((st.underruns, st.skips, st.holds), (0, 0, 0));
    }
}

#[test]
fn underrun_fades_out_and_recovers() {
    let mut sim = Sim::new(48_000, 48_000);
    sim.drift_in = 150e-6;
    let mut r = Runner::new(sim);
    let gap = |t: f64| !(20.0..20.3).contains(&t);
    let mut curv = Curvature::new(1, 1.0, 30.0);
    let mut late = Vec::new();
    let mut silent_blocks = 0;
    r.run(30.0, &gap, &always, &mut |b, _| {
        curv.feed(b, sim.out_ch);
        // The buffered D plays out first, then silence until the capture resumes and D is buffered.
        if (20.0..20.6).contains(&b.t0) && b.out.iter().all(|x| *x == 0.0) {
            silent_blocks += 1;
        }
        if b.t0 > 22.0
            && let Some(d) = actual_delay(&sim, b)
        {
            late.push(d);
        }
    });
    let st = r.handle.stats();
    println!(
        "underrun: {st:?}, max |d²| {:.5} at {:.3} s, {silent_blocks} silent blocks",
        curv.max, curv.at
    );
    assert_eq!(st.underruns, 1);
    assert!(
        silent_blocks >= 28,
        "the gap is filled with silence: {silent_blocks}"
    );
    // The fade adds a little curvature on top of the sine, never a click (a hard stop is ≈ 0.5).
    assert!(curv.max < 0.01, "click at the underrun: {}", curv.max);
    assert!(late.len() > 700);
    for d in late {
        assert!((d - sim.delay_s).abs() <= 0.002, "delay {d} after recovery");
    }
}

#[test]
fn overrun_skips_with_a_crossfade_and_recovers() {
    let mut sim = Sim::new(48_000, 48_000);
    sim.drift_in = -100e-6;
    let mut r = Runner::new(sim);
    // The output device stalls for 200 ms: the ring fills 200 ms beyond D.
    let stall = |t: f64| !(20.0..20.2).contains(&t);
    let mut curv = Curvature::new(1, 1.0, 30.0);
    let mut late = Vec::new();
    r.run(30.0, &always, &stall, &mut |b, _| {
        // Curvature across the stall itself isn't ours (the device played nothing); restart there.
        if (20.0..20.21).contains(&b.t0) {
            curv.n = 0;
        }
        curv.feed(b, sim.out_ch);
        if b.t0 > 21.0
            && let Some(d) = actual_delay(&sim, b)
        {
            late.push(d);
        }
    });
    let st = r.handle.stats();
    println!(
        "overrun: {st:?}, max |d²| {:.5} at {:.3} s",
        curv.max, curv.at
    );
    assert_eq!((st.skips, st.underruns, st.dropped_frames), (1, 0, 0));
    assert!(curv.max < 0.01, "click at the skip: {}", curv.max);
    assert!(late.len() > 800);
    for d in late {
        assert!((d - sim.delay_s).abs() <= 0.002, "delay {d} after the skip");
    }
}

#[test]
fn full_ring_drops_capture_frames_and_recovers() {
    let mut sim = Sim::new(48_000, 48_000);
    sim.delay_s = 0.1;
    let mut r = Runner::new(sim);
    // Output gone for 3 s: more than the ring holds (max delay 1 s + 1 s).
    let stall = |t: f64| !(10.0..13.0).contains(&t);
    let mut late = Vec::new();
    r.run(20.0, &always, &stall, &mut |b, _| {
        if b.t0 > 14.0
            && let Some(d) = actual_delay(&sim, b)
        {
            late.push(d);
        }
    });
    let st = r.handle.stats();
    println!("full ring: {st:?}");
    assert!(st.dropped_frames > 0);
    assert!(st.skips >= 1);
    for d in late {
        assert!(
            (d - sim.delay_s).abs() <= 0.002,
            "delay {d} after the full ring"
        );
    }
}

#[test]
fn live_delay_changes_take_effect_at_once() {
    let sim = Sim::new(48_000, 48_000);
    let mut r = Runner::new(sim);
    let mut seen = Vec::new();
    r.run(10.0, &always, &always, &mut |_, _| {});
    assert!((r.handle.set_delay_s(0.17) - 0.17).abs() < 1e-9);
    r.run(12.0, &always, &always, &mut |b, _| {
        if b.t0 > 11.0
            && let Some(d) = actual_delay(&sim, b)
        {
            seen.push((0.17, d));
        }
    });
    r.handle.set_delay_s(0.07);
    r.run(14.0, &always, &always, &mut |b, _| {
        if b.t0 > 13.0
            && let Some(d) = actual_delay(&sim, b)
        {
            seen.push((0.07, d));
        }
    });
    let st = r.handle.stats();
    assert_eq!((st.holds, st.skips, st.underruns), (1, 1, 0));
    assert!(seen.len() > 150);
    for (want, d) in seen {
        assert!((d - want).abs() <= 0.002, "delay {d}, want {want}");
    }
    // Clamping.
    assert!((r.handle.set_delay_s(0.0) - MIN_DELAY_S).abs() < 1e-9);
    assert!((r.handle.set_delay_s(9.0) - 1.0).abs() < 1e-9);
}

/// 3-parameter sine fit residual over `x` (frequency `w` rad/sample), in dB relative to the amplitude.
#[allow(clippy::needless_range_loop)] // textbook elimination reads clearer with indices
fn sine_fit_residual_db(x: &[f64], w: f64) -> f64 {
    // Normal equations for [sin, cos, 1].
    let mut ata = [[0.0f64; 3]; 3];
    let mut atb = [0.0f64; 3];
    for (n, &y) in x.iter().enumerate() {
        let r = [(w * n as f64).sin(), (w * n as f64).cos(), 1.0];
        for i in 0..3 {
            atb[i] += r[i] * y;
            for j in 0..3 {
                ata[i][j] += r[i] * r[j];
            }
        }
    }
    // Gaussian elimination.
    let mut m = ata;
    let mut v = atb;
    for i in 0..3 {
        for k in i + 1..3 {
            let f = m[k][i] / m[i][i];
            for j in 0..3 {
                m[k][j] -= f * m[i][j];
            }
            v[k] -= f * v[i];
        }
    }
    let mut c = [0.0; 3];
    for i in (0..3).rev() {
        c[i] = (v[i] - (i + 1..3).map(|j| m[i][j] * c[j]).sum::<f64>()) / m[i][i];
    }
    let amp = (c[0] * c[0] + c[1] * c[1]).sqrt();
    let rms = (x
        .iter()
        .enumerate()
        .map(|(n, &y)| {
            let e = y - (c[0] * (w * n as f64).sin() + c[1] * (w * n as f64).cos() + c[2]);
            e * e
        })
        .sum::<f64>()
        / x.len() as f64)
        .sqrt();
    20.0 * (rms / (amp / std::f64::consts::SQRT_2)).log10()
}

fn rate_conversion(in_rate: u32, out_rate: u32) {
    let mut sim = Sim::new(in_rate, out_rate);
    sim.sine_hz = 1000.0;
    // Clean clocks: with jitter the drift loop's small ratio wobble (an inaudible ±tens of ppm FM)
    // would dominate the fixed-frequency fit below. Drift and jitter are covered by the other tests.
    sim.jitter_s = 0.0;
    let mut r = Runner::new(sim);
    let mut ramp = Vec::new();
    let mut sine = Vec::new();
    let mut delays = Vec::new();
    r.run(20.0, &always, &always, &mut |b, _| {
        if b.t0 > 15.0 {
            for f in b.out.chunks_exact(sim.out_ch) {
                ramp.push(f64::from(f[0]) / f64::from(RAMP_SCALE));
                sine.push(f64::from(f[1]));
            }
            if let Some(d) = actual_delay(&sim, b) {
                delays.push(d);
            }
        }
    });
    // Input frames per output frame, from the ramp: the rate ratio (+ the drift correction).
    let n = 4800;
    let span = ramp.len() - 1;
    let step = (ramp[span] - ramp[0]) / span as f64;
    let want = f64::from(in_rate) / f64::from(out_rate);
    assert!((step / want - 1.0).abs() < 5e-6, "step {step}, want {want}");
    let w = std::f64::consts::TAU * sim.sine_hz / f64::from(in_rate) * step;
    let db = sine_fit_residual_db(&sine[..n], w);
    let st = r.handle.stats();
    println!("{in_rate} → {out_rate}: residual {db:.1} dB, step {step:.6}, {st:?}");
    assert!(db < -80.0, "conversion error {db:.1} dB");
    assert!(delays.len() > 400);
    for d in delays {
        assert!((d - sim.delay_s).abs() <= 0.002, "delay {d}");
    }
    assert_eq!((st.underruns, st.skips, st.holds), (0, 0, 0));
}

#[test]
fn converts_44100_to_48000() {
    rate_conversion(44_100, 48_000);
}

#[test]
fn converts_48000_to_44100() {
    rate_conversion(48_000, 44_100);
}

#[test]
fn channel_maps() {
    assert_eq!(
        channel_map(1, 2),
        [
            Src::Ch(0),
            Src::Ch(0),
            Src::Silent,
            Src::Silent,
            Src::Silent,
            Src::Silent,
            Src::Silent,
            Src::Silent
        ]
    );
    assert_eq!(channel_map(2, 1)[0], Src::Mix2(0, 1));
    assert_eq!(
        &channel_map(2, 6)[..6],
        &[
            Src::Ch(0),
            Src::Ch(1),
            Src::Silent,
            Src::Silent,
            Src::Silent,
            Src::Silent
        ]
    );
    assert_eq!(&channel_map(6, 2)[..2], &[Src::Ch(0), Src::Ch(1)]);

    // Mono capture into a stereo output (and stereo into mono) through the real path.
    for (in_ch, out_ch) in [(1, 2), (2, 1)] {
        let (mut cap, mut play, _h) = delay_line(SyncParams {
            in_rate: 48_000,
            in_channels: in_ch,
            out_rate: 48_000,
            out_channels: out_ch,
            delay_s: 0.05,
            max_delay_s: 1.0,
            resync_s: 0.015,
            max_correction: 1e-3,
        });
        let packet: Vec<f32> = (0..480)
            .flat_map(|_| {
                if in_ch == 1 {
                    vec![0.25]
                } else {
                    vec![0.2, 0.4]
                }
            })
            .collect();
        let mut out = vec![0.0; 480 * out_ch];
        let mut last = 0.0;
        for k in 0..100 {
            cap.push(&packet, (k + 1) as f64 * 0.01);
            play.render(&mut out, k as f64 * 0.01 + 0.005);
            last = out[out.len() - 1];
            if out_ch == 2 {
                assert!(out.chunks_exact(2).all(|f| f[0] == f[1]));
            }
        }
        let want = if in_ch == 1 { 0.25 } else { 0.3 };
        assert!((last - want).abs() < 1e-6, "{in_ch}→{out_ch}: {last}");
    }
}

#[test]
fn state_delay_returns_what_is_heard() {
    let mut d = StateDelay::new(1000, 0.004);
    assert!(d.pick(0.0, 0.1).is_none());
    // A snapshot every 10 ms; stream time = wall time + 5 (arbitrary offset).
    for k in 0..100 {
        let t = 5.0 + k as f64 * 0.01;
        d.push(t, t - 5.0, k);
    }
    // Wall 0.995: analysed up to 5.995 (newest 5.99 + 5 ms), heard 5.895.
    let (k, t, at) = d.pick(0.995, 0.1).unwrap();
    assert_eq!(*k, 89);
    assert!((t - 5.89).abs() < 1e-9);
    // `at` is when 5.89 was heard: 5 ms before now.
    assert!((at - 0.99).abs() < 1e-9);
    assert!(d.pick(0.995, 2.0).is_none() || d.hist.front().unwrap().0 <= 5.0);
    // Snapshots closer than the spacing replace the newest one.
    let n = d.hist.len();
    d.push(5.991, 0.991, 100);
    d.push(5.992, 0.992, 101);
    assert_eq!(d.hist.len(), n);
    assert_eq!(d.hist.back().unwrap().1, 101);
    // Stream restart clears the history.
    d.push(0.0, 2.0, 0);
    assert_eq!(d.hist.len(), 1);
}
