//! Director behaviour tests (PLAN §3.3, CLAUDE.md rules 2 and 6).

use super::*;
use osc_core::Envelope;

fn config() -> Config {
    toml::from_str(osc_core::config::DEFAULT_TOML).expect("default config parses")
}

fn env(x: f32) -> Envelope {
    Envelope {
        value: x,
        fast: x,
        slow: x,
        delta: 0.0,
    }
}

/// A locked 174 BPM state at stream time `t` with beats on multiples of the period.
fn locked(t: f64, section: Section) -> MusicState {
    let period = 60.0 / 174.0;
    let next = ((t / period).floor() + 1.0) * period;
    let beats = t / period;
    MusicState {
        time: t,
        frame: (t * 187.5) as u64,
        tempo_bpm: 174.0,
        tempo_conf: 0.95,
        beat_phase: beats.fract() as f32,
        bar_phase: (beats / 4.0).fract() as f32,
        next_beat_at: next,
        section,
        loudness: env(0.7),
        loudness_lufs: -10.0,
        flow: env(0.5),
        jitter: env(0.5),
        harshness: env(0.3),
        ..Default::default()
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn random_state(rng: &mut Rng, t: f64) -> MusicState {
    let mut row = Vec::new();
    MusicState::default().write_row(&mut row);
    for x in row.iter_mut() {
        *x = (rng.f() * 2.4 - 0.2) as f64;
    }
    // keep the structural columns valid
    row[0] = t;
    let sec = MusicState::column_names()
        .iter()
        .position(|c| c == "section")
        .unwrap();
    row[sec] = (rng.next() % 6) as f64;
    let mut s = MusicState::from_row(&row).unwrap();
    s.tempo_bpm = 60.0 + rng.f() * 140.0;
    s.next_beat_at = t + rng.f() as f64 * 0.5;
    s.loudness_lufs = -70.0 + rng.f() * 70.0;
    s.sub_pitch_hz = rng.f() * 200.0;
    if rng.f() < 0.05 {
        s.jitter.slow = f32::NAN;
        s.tempo_bpm = f32::INFINITY;
    }
    s
}

fn random_events(rng: &mut Rng, t: f64) -> Vec<Event> {
    let mut out = Vec::new();
    for lane in 0..12 {
        if rng.f() < 0.15 {
            let kind = match lane {
                8 => EventKind::SectionChange {
                    from: Section::BuildUp,
                    to: Section::Drop,
                },
                _ => EventKind::parse(EventKind::NAMES[lane], "").unwrap(),
            };
            out.push(Event {
                kind,
                strength: rng.f() * 1.3,
                time: t - rng.f() as f64 * 0.02,
            });
        }
    }
    out
}

/// Every documented range of `SceneParams`.
fn check_ranges(p: &SceneParams, cfg: &Config) {
    let f = |name: &str, x: f32, lo: f32, hi: f32| {
        assert!(x.is_finite(), "{name} not finite: {x}");
        assert!(
            x >= lo - 1e-5 && x <= hi + 1e-5,
            "{name} = {x} outside {lo}..{hi}"
        );
    };
    let inf = f32::INFINITY;
    f("master", p.master, 0.0, 1.0);
    let m = &p.moods;
    let sum = m.flow_scope + m.jitter_zigzag + m.harsh_acid + m.calm + m.drop;
    f("moods sum", sum, 1.0, 1.0);
    for (n, x) in [
        ("flow", m.flow_scope),
        ("jitter", m.jitter_zigzag),
        ("harsh", m.harsh_acid),
        ("calm", m.calm),
        ("drop", m.drop),
    ] {
        f(n, x, 0.0, 1.0);
    }
    for c in [
        p.colors.beam,
        p.colors.flash_tint,
        p.colors.accent,
        p.colors.strobe,
        p.colors.background,
    ] {
        for x in c {
            f("colour", x, 0.0, inf);
        }
    }
    f("beat_phase", p.beat.beat_phase, 0.0, 1.0);
    f("bar_phase", p.beat.bar_phase, 0.0, 1.0);
    f("beat_period", p.beat.beat_period, 1e-3, inf);
    assert!(p.beat.next_beat_at.is_finite());
    f("lock", p.beat.lock, 0.0, 1.0);
    f("tau_fast", p.phosphor.tau_fast, 1e-4, inf);
    f("tau_slow", p.phosphor.tau_slow, 1e-4, inf);
    f("slow_mix", p.phosphor.slow_mix, 0.0, 1.0);
    f("beam width", p.beam.width_px, 1e-3, inf);
    f("beam k", p.beam.k, 0.0, inf);
    f("beam eps", p.beam.min_seg_len, 1e-6, inf);
    f("beam jitter", p.beam.jitter, 0.0, 1.0);
    f("scope intensity", p.scope.intensity, 0.0, 1.0);
    f("scope gain", p.scope.gain, 0.0, inf);
    f("scope thickness", p.scope.thickness, 1.0, inf);
    f("scope trigger", p.scope.trigger_hz, 0.0, inf);
    f("scope periods", p.scope.periods, 1.0, inf);
    f("liss intensity", p.lissajous.intensity, 0.0, 1.0);
    f("liss scale", p.lissajous.scale, 0.0, inf);
    f("liss rot", p.lissajous.rotation, -10.0, 10.0);
    f("zz intensity", p.zigzag.intensity, 0.0, 1.0);
    f("zz amp", p.zigzag.amplitude, 0.0, inf);
    f("zz density", p.zigzag.density, 1.0, inf);
    f("zz sharp", p.zigzag.sharpness, 0.0, 1.0);
    f("zz decay", p.zigzag.decay, 1e-4, inf);
    f("laser intensity", p.lasers.intensity, 0.0, 1.0);
    f("laser fan", p.lasers.fan, 0.0, inf);
    f("laser count", p.lasers.count, 0.0, inf);
    f("laser haze", p.lasers.haze, 0.0, 1.0);
    f("laser decay", p.lasers.decay, 1e-4, inf);
    f("strobe", p.strobe.level, 0.0, cfg.flash.max_level);
    f("scale_pulse", p.bass_body.scale_pulse, 0.0, 0.1);
    f("shake", p.bass_body.shake, 0.0, 0.02);
    f("bulge", p.bass_body.bulge, 0.0, 0.2);
    f("chroma_kick", p.bass_body.chroma_kick, 0.0, inf);
    f("harsh", p.harsh.amount, 0.0, 1.0);
    f("split", p.harsh.split, 1.0, inf);
    f("spread", p.harsh.spread, 0.0, inf);
    f("hue", p.harsh.hue_shift, 0.0, 1.0);
    f("echo", p.echo.intensity, 0.0, 1.0);
    f("ghosts", p.echo.ghosts, 0.0, 4.0);
    f("shatter", p.echo.shatter, 0.0, 1.0);
    let q = &p.post;
    for (n, x, hi) in [
        ("exposure", q.exposure, inf),
        ("bloom", q.bloom, inf),
        ("bloom_radius", q.bloom_radius, 1.0),
        ("curvature", q.curvature, inf),
        ("scanlines", q.scanlines, inf),
        ("mask", q.mask, inf),
        ("halation", q.halation, inf),
        ("vignette", q.vignette, 1.0),
        ("grain", q.grain, inf),
        ("chroma", q.chroma_aberration, inf),
        ("haze", q.haze, 1.0),
    ] {
        f(n, x, 0.0, hi);
    }
    for s in &p.spawns {
        f("spawn strength", s.strength, 0.0, 1.0);
        assert!(s.at.is_finite());
    }
}

#[test]
fn zero_state_is_sane() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    for i in 0..600 {
        let t = i as f64 / 60.0;
        let p = d.direct(
            &MusicState {
                time: t,
                ..Default::default()
            },
            &[],
            t,
            1.0 / 60.0,
        );
        check_ranges(&p, &cfg);
        assert_eq!(p.strobe.level, 0.0, "no flashes without music");
        assert_eq!(p.beat.lock, 0.0);
    }
}

#[test]
fn fuzzed_inputs_stay_in_range() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let mut rng = Rng(0xD12E_C70A);
    let mut t = 0.0;
    for _ in 0..20_000 {
        let dt = 1.0 / (30.0 + rng.f() * 330.0);
        t += dt as f64;
        let s = random_state(&mut rng, t - 0.01);
        let ev = random_events(&mut rng, t);
        let p = d.direct(&s, &ev, t, dt);
        check_ranges(&p, &cfg);
    }
}

fn run(seq: &[(MusicState, Vec<Event>, f64, f32)]) -> Vec<SceneParams> {
    let mut d = Director::new(&config());
    seq.iter()
        .map(|(s, e, t, dt)| d.direct(s, e, *t, *dt))
        .collect()
}

#[test]
fn deterministic() {
    let mut rng = Rng(42);
    let mut seq = Vec::new();
    let mut t = 0.0;
    for _ in 0..3000 {
        let dt = 1.0 / 144.0;
        t += dt as f64;
        seq.push((random_state(&mut rng, t), random_events(&mut rng, t), t, dt));
    }
    assert_eq!(run(&seq), run(&seq));
}

/// On DropStart with high tension, the strobe fires within one frame of the predicted beat.
#[test]
fn drop_strobe_lands_on_the_predicted_beat() {
    let cfg = config();
    for (fps, early) in [(60.0, 0.03), (144.0, 0.015), (240.0, 0.0), (60.0, -0.02)] {
        let mut d = Director::new(&cfg);
        let dt = 1.0 / fps;
        let period = 60.0 / 174.0;
        let beat_at = 40.0 * period; // a downbeat
        let mut first_flash = None;
        let mut t = beat_at - 4.0;
        let mut sent = false;
        while t < beat_at + 1.0 {
            let mut s = locked(t, Section::BuildUp);
            s.tension = env(0.85);
            let mut ev = Vec::new();
            // The detector reports the drop `early` s before the beat (negative: late).
            if !sent && t >= beat_at - early {
                ev.push(Event {
                    kind: EventKind::DropStart,
                    strength: 1.0,
                    time: beat_at - early,
                });
                sent = true;
            }
            let p = d.direct(&s, &ev, t, dt as f32);
            if p.strobe.level > 0.0 && first_flash.is_none() {
                first_flash = Some(t);
            }
            t += dt;
        }
        let first = first_flash.expect("drop flashed");
        // A drop reported after the beat can only flash once it is known.
        let due = beat_at.max(beat_at - early);
        assert!(
            first >= beat_at - 1e-9 && first - due <= dt + 1e-9,
            "fps {fps}, early {early}: flash at {first:.4}, beat at {beat_at:.4}"
        );
    }
}

fn mean_over(
    d: &mut Director,
    section: Section,
    from: f64,
    secs: f64,
    f: impl Fn(&SceneParams) -> f32,
) -> f32 {
    let dt = 1.0 / 60.0;
    let n = (secs / dt) as usize;
    let mut sum = 0.0;
    for i in 0..n {
        let t = from + i as f64 * dt;
        let p = d.direct(&locked(t, section), &[], t, dt as f32);
        sum += f(&p);
    }
    sum / n as f32
}

#[test]
fn breakdowns_are_calm_and_drops_are_bright() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let groove = mean_over(&mut d, Section::Groove, 0.0, 8.0, |p| p.master);
    let breakdown = mean_over(&mut d, Section::Breakdown, 8.0, 8.0, |p| p.master);
    let drop = mean_over(&mut d, Section::Drop, 16.0, 8.0, |p| p.master);
    assert!(
        breakdown < groove - 0.1,
        "breakdown {breakdown} vs groove {groove}"
    );
    assert!(drop > groove + 0.05, "drop {drop} vs groove {groove}");
    let calm = mean_over(&mut d, Section::Breakdown, 24.0, 8.0, |p| p.moods.calm);
    assert!(calm > 0.6, "calm mood in a breakdown: {calm}");
    let flashes = mean_over(&mut d, Section::Breakdown, 32.0, 8.0, |p| p.strobe.level);
    assert_eq!(flashes, 0.0, "no strobes in a breakdown");
}

#[test]
fn drop_has_beat_locked_flashes_within_limits() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let dt = 1.0 / 120.0;
    let mut prev = 0.0;
    let mut rising = false;
    let mut onsets = 0;
    for i in 0..(10.0 / dt) as usize {
        let t = i as f64 * dt;
        let p = d.direct(&locked(t, Section::Drop), &[], t, dt as f32);
        if p.strobe.level > prev + 1e-3 && !rising {
            onsets += 1;
        }
        rising = p.strobe.level > prev + 1e-3;
        prev = p.strobe.level;
    }
    // One flash per downbeat for the first `drop_flash_bars` bars only.
    let bars = cfg.director.drop_flash_bars as usize;
    assert!(
        (bars.saturating_sub(1)..=bars).contains(&onsets),
        "{onsets} beat-locked flashes, expected about {bars}"
    );
}

fn hostile(d: &mut Director, fps: f64, secs: f64, seed: u64) -> Vec<SceneParams> {
    let mut rng = Rng(seed);
    let dt = 1.0 / fps;
    let mut out = Vec::new();
    for i in 0..(secs * fps) as usize {
        let t = i as f64 * dt;
        let mut s = locked(t, Section::Drop);
        s.tension = env(1.0);
        s.onsets.kick = 1.0;
        let ev: Vec<Event> = [
            EventKind::DropStart,
            EventKind::SubReturn,
            EventKind::Kick,
            EventKind::Crash,
        ]
        .into_iter()
        .map(|kind| Event {
            kind,
            strength: 1.0,
            time: t - rng.f() as f64 * 0.01,
        })
        .collect();
        out.push(d.direct(&s, &ev, t, dt as f32));
    }
    out
}

/// No input can push the strobe past the FlashLimiter.
#[test]
fn flash_limits_cannot_be_bypassed() {
    let cfg = config();
    for fps in [30.0, 60.0, 144.0, 360.0] {
        let mut d = Director::new(&cfg);
        let frames = hostile(&mut d, fps, 10.0, fps as u64);
        let mut rises: Vec<f64> = Vec::new();
        let mut prev = 0.0f32;
        let mut prev_rising = false;
        for p in &frames {
            let luma = flash::luma(p.strobe.color).max(0.05);
            assert!(p.strobe.level <= cfg.flash.max_level + 1e-6);
            assert!(p.strobe.level * luma <= cfg.flash.max_luminance_change + 1e-5);
            assert!((p.strobe.level - prev).abs() * luma <= cfg.flash.max_luminance_change + 1e-5);
            let rising = p.strobe.level > prev + 1e-3;
            if rising && !prev_rising {
                rises.push(p.time);
            }
            prev_rising = rising;
            let window = rises.iter().filter(|&&r| r > p.time - 1.0).count();
            assert!(
                window <= cfg.flash.max_per_second as usize,
                "{window} flashes/s at {fps} fps"
            );
            prev = p.strobe.level;
        }
        assert!(!rises.is_empty());
    }
}

#[test]
fn strobe_off_is_honoured_everywhere() {
    let mut cfg = config();
    let mut d = Director::new(&cfg);
    let mut c = d.controls();
    c.strobe_enabled = false;
    d.set_controls(c);
    assert!(
        hostile(&mut d, 60.0, 5.0, 1)
            .iter()
            .all(|p| p.strobe.level == 0.0)
    );

    cfg.flash.strobe_enabled = false;
    let mut d = Director::new(&cfg);
    assert!(
        hostile(&mut d, 60.0, 5.0, 2)
            .iter()
            .all(|p| p.strobe.level == 0.0)
    );

    // Toggled off mid-drop: dark from that frame on.
    let cfg = config();
    let mut d = Director::new(&cfg);
    let on = hostile(&mut d, 60.0, 2.0, 3);
    assert!(on.iter().any(|p| p.strobe.level > 0.0));
    let mut c = d.controls();
    c.strobe_enabled = false;
    d.set_controls(c);
    let t0 = 2.0;
    for i in 0..120 {
        let t = t0 + i as f64 / 60.0;
        let ev = [Event {
            kind: EventKind::DropStart,
            strength: 1.0,
            time: t,
        }];
        assert_eq!(
            d.direct(&locked(t, Section::Drop), &ev, t, 1.0 / 60.0)
                .strobe
                .level,
            0.0
        );
    }
}

#[test]
fn edge_mode_caps_master_and_keeps_flashes_on_the_edges() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let mut c = d.controls();
    c.edge_mode = true;
    c.edge_area = 0.08;
    d.set_controls(c);
    let frames = hostile(&mut d, 60.0, 4.0, 7);
    assert!(
        frames
            .iter()
            .all(|p| p.master <= cfg.display.edge.intensity_cap + 1e-6)
    );
    assert!(frames.iter().all(|p| p.strobe.edge_only));
    assert!(frames.iter().any(|p| p.strobe.level > 0.0));
}

#[test]
fn unlocked_tempo_falls_back_to_reactive_flashes() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let dt = 1.0 / 60.0;
    let mut any = false;
    for i in 0..600 {
        let t = i as f64 * dt;
        let mut s = locked(t, Section::Drop);
        s.tempo_conf = 0.1;
        let p = d.direct(&s, &[], t, dt as f32);
        assert_eq!(p.beat.lock, 0.0);
        any |= p.strobe.level > 0.0;
    }
    assert!(!any, "no beat-locked flashes without a locked beat clock");
    // Strong kicks still flash.
    let mut flashes = 0;
    let mut prev = 0.0;
    let mut rising = false;
    for i in 600..1200 {
        let t = i as f64 * dt;
        let mut s = locked(t, Section::Drop);
        s.tempo_conf = 0.1;
        let mut ev = if i % 30 == 0 {
            vec![Event {
                kind: EventKind::Kick,
                strength: 0.95,
                time: t,
            }]
        } else {
            vec![]
        };
        if i == 600 {
            // a drop lands: opens the drop-flash window
            ev.push(Event {
                kind: EventKind::DropStart,
                strength: 1.0,
                time: t,
            });
        }
        let p = d.direct(&s, &ev, t, dt as f32);
        if p.strobe.level > prev + 1e-3 && !rising {
            flashes += 1;
        }
        rising = p.strobe.level > prev + 1e-3;
        prev = p.strobe.level;
    }
    // The drop flash, then kicks every 0.5 s inside the 4-bar window (≈ 5.5 s at 174 BPM).
    assert!(flashes >= 5, "{flashes} reactive kick flashes");
}

#[test]
fn seeking_backwards_resets_cleanly() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let before = hostile(&mut d, 60.0, 2.0, 11).last().unwrap().strobe.level;
    // A seek never starts a flash; an ongoing one fades out under the slew limit.
    let mut prev = before;
    for i in 0..60 {
        let t = 0.5 + i as f64 / 60.0;
        let p = d.direct(&locked(t, Section::Breakdown), &[], t, 1.0 / 60.0);
        assert!(p.strobe.level <= prev + 1e-6, "seek raised the strobe");
        prev = p.strobe.level;
        check_ranges(&p, &cfg);
    }
    assert_eq!(prev, 0.0);
}

#[test]
fn snare_and_hat_spawn_zigzags_and_lasers() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let t = 1.0;
    let ev = [
        Event {
            kind: EventKind::Snare,
            strength: 0.9,
            time: t,
        },
        Event {
            kind: EventKind::Hat,
            strength: 0.6,
            time: t,
        },
        Event {
            kind: EventKind::SectionChange {
                from: Section::Groove,
                to: Section::Drop,
            },
            strength: 1.0,
            time: t,
        },
    ];
    let p = d.direct(&locked(t, Section::Groove), &ev, t, 1.0 / 60.0);
    let kinds: Vec<SpawnKind> = p.spawns.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&SpawnKind::Zigzag));
    assert!(kinds.contains(&SpawnKind::Laser));
    assert!(kinds.contains(&SpawnKind::ShatterGhosts));
    // seeds differ per event
    assert_ne!(p.spawns[0].seed, p.spawns[1].seed);
}

#[test]
fn harshness_shifts_colour_towards_accent() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let mut last = None;
    for i in 0..600 {
        let t = i as f64 / 60.0;
        let mut s = locked(t, Section::Groove);
        s.harshness = env(1.0);
        s.flow = env(0.0);
        s.jitter = env(0.0);
        last = Some(d.direct(&s, &[], t, 1.0 / 60.0));
    }
    let p = last.unwrap();
    assert!(p.moods.harsh_acid > 0.6, "{:?}", p.moods);
    assert!(p.harsh.amount > 0.5 && p.harsh.split > 2.0);
    let base = cfg.palettes.get(p.palette).beam;
    assert_ne!(p.colors.beam, base);
}

#[test]
fn hot_reload_applies_new_values() {
    let mut cfg = config();
    let mut d = Director::new(&cfg);
    for i in 0..300 {
        let t = i as f64 / 60.0;
        d.direct(&locked(t, Section::Breakdown), &[], t, 1.0 / 60.0);
    }
    cfg.director.calm_master = 0.1;
    d.set_config(&cfg);
    let mut p = None;
    for i in 300..1200 {
        let t = i as f64 / 60.0;
        p = Some(d.direct(&locked(t, Section::Breakdown), &[], t, 1.0 / 60.0));
    }
    assert!(p.unwrap().master < 0.35);
}

#[test]
fn beat_hold_keeps_lock_through_a_breakdown_but_not_a_tempo_change() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let dt = 1.0 / 60.0;
    // 10 s locked groove.
    for i in 0..600 {
        let t = i as f64 * dt;
        d.direct(&locked(t, Section::Groove), &[], t, dt as f32);
    }
    // Breakdown: confidence sags, tempo unchanged → still locked.
    let mut held = true;
    for i in 600..1200 {
        let t = i as f64 * dt;
        let mut s = locked(t, Section::Breakdown);
        s.tempo_conf = 0.1;
        held &= d.direct(&s, &[], t, dt as f32).beat.lock >= 0.8;
    }
    assert!(
        held,
        "lock held through 10 s of breakdown (16 bars at 174 ≈ 22 s)"
    );
    // Same sag but the tempo moved: not held.
    let mut s = locked(20.5, Section::Breakdown);
    s.tempo_conf = 0.1;
    s.tempo_bpm = 140.0;
    assert_eq!(d.direct(&s, &[], 20.5, dt as f32).beat.lock, 0.0);
    // Long after the hold expires: not held.
    let mut s = locked(60.0, Section::Breakdown);
    s.tempo_conf = 0.1;
    assert_eq!(d.direct(&s, &[], 60.0, dt as f32).beat.lock, 0.0);
}
