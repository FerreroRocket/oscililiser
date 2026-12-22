//! Director behaviour tests (PLAN §3.3, CLAUDE.md rules 2 and 6).

use super::*;
use osc_core::Envelope;
use osc_core::scene::Sweeps;

/// The default config in the Classic style: most tests here look at the spawned accents, which only
/// Classic emits (Phase 14D). [`stage_config`] is the shipped default (Stage).
fn config() -> Config {
    let mut c = stage_config();
    c.show.style = ShowStyle::Classic;
    c
}

fn stage_config() -> Config {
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
    for lane in 0..EventKind::NAMES.len() {
        if rng.f() < 0.15 {
            let kind = match lane {
                8 => EventKind::SectionChange {
                    from: Section::BuildUp,
                    to: Section::Drop,
                },
                12 => EventKind::PatternHit {
                    stream: (rng.next() % 6) as u8,
                },
                13 => EventKind::Motif {
                    id: (rng.next() % 40) as u8,
                },
                14 => EventKind::SweepStart {
                    rising: rng.next() % 2 == 0,
                },
                16 => EventKind::Shape {
                    id: (rng.next() % 40) as u8,
                    contour: osc_core::Contour::from_name(
                        osc_core::Contour::NAMES[(rng.next() % 6) as usize],
                    )
                    .unwrap(),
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
    // Phase 9 sweeps: all zero when off; otherwise the configured ranges (speed signed, up to the build).
    let a = &cfg.director.accents;
    let w = &p.sweeps;
    f("sweeps intensity", w.intensity, 0.0, 1.0);
    if w.intensity == 0.0 {
        assert_eq!(*w, Sweeps::default(), "sweeps off must be all zero");
    } else {
        f(
            "sweeps count",
            w.count,
            a.sweep_count_min.round(),
            a.sweep_count_max.round(),
        );
        f(
            "sweeps |speed|",
            w.speed.abs(),
            a.sweep_speed_min,
            a.sweep_speed_max * (1.0 + a.sweep_build),
        );
        f(
            "sweeps spread",
            w.spread,
            a.sweep_spread_min,
            a.sweep_spread_max,
        );
    }
    f("spot intensity", p.spotlights.intensity, 0.0, 1.0);
    f("spot size", p.spotlights.size, 0.05, 0.12);
    f("spot decay", p.spotlights.decay, 0.12, 0.25);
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

// ---------------------------------------------------------------------------------------- Phase 8

const PERIOD: f64 = 60.0 / 174.0;
const SIXTEENTH: f64 = PERIOD / 4.0;

fn ev(kind: EventKind, strength: f32, time: f64) -> Event {
    Event {
        kind,
        strength,
        time,
    }
}

/// A 174 BPM groove, one bar = 16 slots. `busy`: hats on every 16th (accents on the offbeat 8ths),
/// ghost snares, a rim `Onset` and a snare pattern hit; otherwise a sparse kick / snare / 8th-hat beat
/// with one ghost snare.
fn groove_events(k: u64, busy: bool) -> Vec<(EventKind, f32)> {
    let slot = k % 16;
    let mut out = Vec::new();
    if busy {
        if slot == 0 || slot == 10 {
            out.push((EventKind::Kick, 0.9));
        }
        if slot == 4 || slot == 12 {
            out.push((EventKind::Snare, 0.9));
        }
        if slot == 7 || slot == 15 {
            out.push((EventKind::Snare, 0.3));
        }
        if slot == 13 {
            out.push((EventKind::Onset, 0.4));
        }
        if slot == 6 {
            out.push((EventKind::PatternHit { stream: 1 }, 0.4));
        }
        out.push((EventKind::Hat, if slot % 4 == 2 { 0.85 } else { 0.45 }));
    } else {
        if slot == 0 {
            out.push((EventKind::Kick, 0.9));
        }
        if slot == 8 {
            out.push((EventKind::Snare, 0.9));
        }
        if slot == 14 {
            out.push((EventKind::Snare, 0.3));
        }
        if slot % 4 == 2 {
            out.push((EventKind::Hat, 0.5));
        }
    }
    out
}

/// Run a groove for `secs` from `t0` at 120 fps; returns all frames.
fn run_groove(
    d: &mut Director,
    section: Section,
    t0: f64,
    secs: f64,
    busy: bool,
) -> Vec<SceneParams> {
    let dt = 1.0 / 120.0;
    let mut out = Vec::new();
    let mut next_k = (t0 / SIXTEENTH).ceil() as u64;
    for i in 0..(secs / dt) as usize {
        let t = t0 + i as f64 * dt;
        let mut events = Vec::new();
        while next_k as f64 * SIXTEENTH <= t {
            let at = next_k as f64 * SIXTEENTH;
            for (kind, st) in groove_events(next_k, busy) {
                events.push(ev(kind, st, at));
            }
            next_k += 1;
        }
        out.push(d.direct(&locked(t, section), &events, t, dt as f32));
    }
    out
}

fn count(frames: &[SceneParams], kind: SpawnKind) -> usize {
    frames
        .iter()
        .flat_map(|p| &p.spawns)
        .filter(|s| s.kind == kind)
        .count()
}

fn spawns_of(p: &SceneParams, kind: SpawnKind) -> Vec<Spawn> {
    p.spawns
        .iter()
        .filter(|s| s.kind == kind)
        .copied()
        .collect()
}

#[test]
fn ghost_snares_and_pattern_hits_spawn_spotlights() {
    let cfg = config();
    for kind in [
        EventKind::Snare,
        EventKind::Onset,
        EventKind::PatternHit { stream: 1 },
        EventKind::PatternHit { stream: 3 },
    ] {
        let mut d = Director::new(&cfg);
        let t = 2.0;
        let p = d.direct(
            &locked(t, Section::Groove),
            &[ev(kind, 0.3, t)],
            t,
            1.0 / 60.0,
        );
        let spots = spawns_of(&p, SpawnKind::Spotlight);
        assert_eq!(spots.len(), 1, "{kind:?} → one spotlight");
        assert!(spots[0].strength > 0.05 && spots[0].at == t);
        check_ranges(&p, &cfg);
    }
    // A full-strength snare is no ghost: zigzag only.
    let mut d = Director::new(&cfg);
    let p = d.direct(
        &locked(2.0, Section::Groove),
        &[ev(EventKind::Snare, 0.95, 2.0)],
        2.0,
        1.0 / 60.0,
    );
    assert!(spawns_of(&p, SpawnKind::Spotlight).is_empty());
    assert_eq!(spawns_of(&p, SpawnKind::Zigzag).len(), 1);
}

#[test]
fn pattern_kick_pulses_the_bass_body_without_flashing() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let dt = 1.0 / 60.0;
    let mut base = 0.0;
    for i in 0..120 {
        let t = i as f64 * dt;
        base = d
            .direct(&locked(t, Section::Drop), &[], t, dt as f32)
            .bass_body
            .scale_pulse;
    }
    let t = 120.0 * dt;
    let k = ev(EventKind::PatternHit { stream: 0 }, 1.0, t);
    let mut peak: f32 = 0.0;
    for i in 0..10 {
        let t = t + i as f64 * dt;
        let e = if i == 0 { vec![k] } else { vec![] };
        let p = d.direct(&locked(t, Section::Drop), &e, t, dt as f32);
        peak = peak.max(p.bass_body.scale_pulse);
        assert!(p.spawns.iter().all(|s| s.kind != SpawnKind::Flare));
    }
    assert!(peak > base + 0.002, "pulse {peak} vs {base}");
}

#[test]
fn motif_keeps_its_seed() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let dt = 1.0 / 60.0;
    let mut seeds: Vec<(u8, u32)> = Vec::new();
    for i in 0..600 {
        let t = i as f64 * dt;
        let mut e = Vec::new();
        if i % 90 == 10 {
            // reported a little late, with `time` = the hit
            e.push(ev(EventKind::Motif { id: 3 }, 0.8, t - 0.08));
        }
        if i % 150 == 40 {
            e.push(ev(EventKind::Motif { id: 9 }, 0.8, t - 0.05));
        }
        let p = d.direct(&locked(t, Section::Groove), &e, t, dt as f32);
        for s in spawns_of(&p, SpawnKind::SplitLaser) {
            let id = if i % 90 == 10 { 3 } else { 9 };
            seeds.push((id, s.seed));
        }
    }
    let of = |id: u8| -> Vec<u32> { seeds.iter().filter(|s| s.0 == id).map(|s| s.1).collect() };
    let (a, b) = (of(3), of(9));
    assert!(a.len() >= 5 && b.len() >= 3, "{a:?} {b:?}");
    assert!(a.iter().all(|&s| s == a[0]), "motif 3 seeds {a:?}");
    assert!(b.iter().all(|&s| s == b[0]), "motif 9 seeds {b:?}");
    assert_ne!(a[0], b[0]);
}

#[test]
fn same_slot_in_successive_bars_gets_the_same_seed() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let dt = 1.0 / 120.0;
    let bar = 4.0 * PERIOD;
    // A snare pattern hit on slot 6 and a rim onset on slot 13 of every bar, 6 bars.
    let mut by_slot: std::collections::BTreeMap<u64, Vec<u32>> = Default::default();
    let mut pending: Vec<(f64, EventKind)> = Vec::new();
    for b in 1..7 {
        pending.push((
            b as f64 * bar + 6.0 * SIXTEENTH,
            EventKind::PatternHit { stream: 1 },
        ));
        pending.push((b as f64 * bar + 13.0 * SIXTEENTH, EventKind::Onset));
    }
    for i in 0..(7.5 * bar / dt) as usize {
        let t = i as f64 * dt;
        let e: Vec<Event> = pending
            .iter()
            .filter(|(at, _)| *at <= t && *at > t - dt)
            .map(|&(at, k)| ev(k, 0.4, at))
            .collect();
        let p = d.direct(&locked(t, Section::Groove), &e, t, dt as f32);
        for s in spawns_of(&p, SpawnKind::Spotlight) {
            let slot = ((s.at / SIXTEENTH).round() as u64) % 16;
            by_slot.entry(slot).or_default().push(s.seed);
        }
    }
    assert_eq!(by_slot.len(), 2, "{by_slot:?}");
    for (slot, seeds) in &by_slot {
        assert_eq!(seeds.len(), 6, "slot {slot}: {seeds:?}");
        assert!(
            seeds.iter().all(|&s| s == seeds[0]),
            "slot {slot}: {seeds:?}"
        );
    }
    assert_ne!(by_slot[&6][0], by_slot[&13][0]);
}

#[test]
fn busier_music_spawns_more() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let sparse = run_groove(&mut d, Section::Groove, 0.0, 10.0, false);
    let mut d = Director::new(&cfg);
    let busy = run_groove(&mut d, Section::Groove, 0.0, 10.0, true);
    let (sparse, busy) = (&sparse[600..], &busy[600..]); // after the busyness settles
    let spots = (
        count(sparse, SpawnKind::Spotlight),
        count(busy, SpawnKind::Spotlight),
    );
    let splits = (
        count(sparse, SpawnKind::SplitLaser),
        count(busy, SpawnKind::SplitLaser),
    );
    assert!(spots.1 > 2 * spots.0 && spots.0 > 0, "spotlights {spots:?}");
    assert!(splits.0 == 0 && splits.1 > 5, "split lasers {splits:?}");
    let total = |f: &[SceneParams]| f.iter().map(|p| p.spawns.len()).sum::<usize>();
    assert!(total(busy) > total(sparse));
    let mean = |f: &[SceneParams], g: fn(&SceneParams) -> f32| {
        f.iter().map(g).sum::<f32>() / f.len() as f32
    };
    assert!(mean(busy, |p| p.lasers.count) > mean(sparse, |p| p.lasers.count) + 0.5);
    assert!(mean(busy, |p| p.spotlights.intensity) > mean(sparse, |p| p.spotlights.intensity));
    // Rates in a busy groove stay sane (per second).
    let secs = busy.len() as f32 / 120.0;
    let spot_rate = spots.1 as f32 / secs;
    let split_rate = splits.1 as f32 / secs;
    assert!(
        spot_rate <= cfg.director.accents.spot_max_per_s,
        "{spot_rate} spots/s"
    );
    assert!(
        split_rate <= cfg.director.accents.split_max_per_s,
        "{split_rate} split/s"
    );
    for p in busy {
        check_ranges(p, &cfg);
    }
}

#[test]
fn breakdowns_are_calmer_than_drops_for_accents() {
    let cfg = config();
    let measure = |section: Section| {
        let mut d = Director::new(&cfg);
        let frames = run_groove(&mut d, section, 0.0, 12.0, true);
        let f = &frames[720..];
        let strength: f32 = f
            .iter()
            .flat_map(|p| &p.spawns)
            .filter(|s| matches!(s.kind, SpawnKind::Spotlight | SpawnKind::SplitLaser))
            .map(|s| s.strength)
            .sum();
        let mean = |g: fn(&SceneParams) -> f32| f.iter().map(g).sum::<f32>() / f.len() as f32;
        (
            strength,
            count(f, SpawnKind::Spotlight),
            mean(|p| p.spotlights.intensity),
            mean(|p| p.spotlights.size),
            f.iter().all(|p| p.strobe.level == 0.0),
            f.iter().all(|p| p.sweeps.intensity == 0.0),
        )
    };
    let bd = measure(Section::Breakdown);
    let dr = measure(Section::Drop);
    assert!(bd.0 < 0.6 * dr.0, "spawn strength {bd:?} vs {dr:?}");
    assert!(bd.1 < dr.1, "spotlights {bd:?} vs {dr:?}");
    assert!(bd.2 < dr.2 && bd.3 < dr.3, "{bd:?} vs {dr:?}");
    assert!(bd.4, "accents never strobe in a breakdown");
    assert!(bd.5 && dr.5, "no sweeps without sweep sounds");
}

#[test]
fn accents_never_touch_the_strobe() {
    // A busy groove full of pattern hits and motifs, outside a drop: no flash at all.
    let cfg = config();
    let mut d = Director::new(&cfg);
    let dt = 1.0 / 120.0;
    for i in 0..1200 {
        let t = i as f64 * dt;
        let e = vec![
            ev(
                EventKind::PatternHit {
                    stream: (i % 4) as u8,
                },
                1.0,
                t,
            ),
            ev(EventKind::Motif { id: (i % 16) as u8 }, 1.0, t),
            ev(EventKind::Hat, 1.0, t),
            ev(EventKind::Onset, 1.0, t),
        ];
        let p = d.direct(&locked(t, Section::Groove), &e, t, dt as f32);
        assert_eq!(p.strobe.level, 0.0);
        check_ranges(&p, &cfg);
    }
}

// ---------------------------------------------------------------------------------------- Phase 9

/// Drive `frames` frames at 60 fps from `t0` in `section`; `events(i, t)` gives frame i's events.
fn run_sweeps(
    d: &mut Director,
    section: Section,
    t0: f64,
    frames: usize,
    mut events: impl FnMut(usize, f64) -> Vec<Event>,
) -> Vec<SceneParams> {
    let dt = 1.0 / 60.0;
    (0..frames)
        .map(|i| {
            let t = t0 + i as f64 * dt;
            d.direct(&locked(t, section), &events(i, t), t, dt as f32)
        })
        .collect()
}

#[test]
fn no_sweeps_without_sweep_events() {
    let cfg = config();
    for (section, flow, jitter) in [
        (Section::Groove, 1.0, 0.0),
        (Section::Drop, 0.0, 1.0),
        (Section::Breakdown, 1.0, 0.0),
    ] {
        let mut d = Director::new(&cfg);
        let dt = 1.0 / 60.0;
        for i in 0..600 {
            let t = i as f64 * dt;
            let mut s = locked(t, section);
            s.flow = env(flow);
            s.jitter = env(jitter);
            s.tension = env(1.0);
            let e = vec![ev(EventKind::Hat, 1.0, t), ev(EventKind::Snare, 0.9, t)];
            let p = d.direct(&s, &e, t, dt as f32);
            assert_eq!(p.sweeps, Sweeps::default(), "{section:?} at {t}");
        }
    }
}

#[test]
fn sweep_snaps_on_and_off_with_the_sound() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    // start at frame 60 (reported 0.08 s late), end at frame 120
    let frames = run_sweeps(&mut d, Section::Groove, 0.0, 200, |i, t| match i {
        60 => vec![ev(EventKind::SweepStart { rising: true }, 0.8, t - 0.08)],
        120 => vec![ev(EventKind::SweepEnd, 1.0, t)],
        _ => vec![],
    });
    assert_eq!(frames[59].sweeps.intensity, 0.0);
    let on = frames[60].sweeps;
    assert!(on.intensity >= 0.6, "snaps on in the start frame: {on:?}");
    assert!(on.speed > 0.0, "rising swings up");
    assert!((on.count - 5.0).abs() < 1e-6, "{on:?}"); // 2 + 4·0.8 = 5.2 → 5
    assert!(on.speed >= 1.5 && on.spread >= 0.6);
    // holds (and builds a little) while the sound plays
    for p in &frames[60..120] {
        assert!(p.sweeps.intensity >= on.intensity && p.sweeps.speed >= on.speed);
        check_ranges(p, &cfg);
    }
    assert!(frames[119].sweeps.speed > on.speed, "builds");
    // off in the end frame, and stays off
    for p in &frames[120..] {
        assert_eq!(p.sweeps, Sweeps::default());
    }
}

#[test]
fn sweep_direction_follows_rising_and_retriggers() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let frames = run_sweeps(&mut d, Section::Drop, 0.0, 120, |i, t| match i {
        10 => vec![ev(EventKind::SweepStart { rising: false }, 0.3, t)],
        40 => vec![ev(EventKind::SweepStart { rising: true }, 1.0, t)],
        _ => vec![],
    });
    let falling = frames[10].sweeps;
    assert!(
        falling.speed < 0.0 && falling.intensity > 0.0,
        "{falling:?}"
    );
    assert!(frames[39].sweeps.speed < 0.0);
    let rising = frames[40].sweeps;
    assert!(rising.speed > 0.0, "a new start flips the direction");
    assert!(
        rising.speed.abs() > falling.speed.abs(),
        "stronger = faster"
    );
    assert!(rising.count > falling.count && rising.spread > falling.spread);
    assert!(rising.intensity > falling.intensity);
    for p in &frames {
        check_ranges(p, &cfg);
    }
}

#[test]
fn sweep_without_an_end_switches_off() {
    let cfg = config();
    let max = cfg.director.accents.sweep_max_s as f64;
    let mut d = Director::new(&cfg);
    let frames = run_sweeps(&mut d, Section::Groove, 0.0, 400, |i, t| {
        if i == 30 {
            vec![ev(EventKind::SweepStart { rising: true }, 0.7, t)]
        } else {
            vec![]
        }
    });
    let start = 30.0 / 60.0;
    for (i, p) in frames.iter().enumerate() {
        let t = i as f64 / 60.0;
        if (t - start - max).abs() < 1e-6 {
            continue;
        }
        let on = t >= start - 1e-9 && t <= start + max;
        assert_eq!(p.sweeps.intensity > 0.0, on, "at {t}");
    }
    // an end with no active sweep is harmless
    let p = d.direct(
        &locked(10.0, Section::Groove),
        &[ev(EventKind::SweepEnd, 1.0, 10.0)],
        10.0,
        1.0 / 60.0,
    );
    assert_eq!(p.sweeps, Sweeps::default());
}

#[test]
fn very_short_sweep_still_flashes() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    // start and end arrive in the same frame (a whip reported late)
    let frames = run_sweeps(&mut d, Section::Groove, 0.0, 30, |i, t| {
        if i == 5 {
            vec![
                ev(EventKind::SweepStart { rising: false }, 0.9, t - 0.1),
                ev(EventKind::SweepEnd, 1.0, t - 0.02),
            ]
        } else {
            vec![]
        }
    });
    let on: Vec<bool> = frames.iter().map(|p| p.sweeps.intensity > 0.0).collect();
    let n = on.iter().filter(|&&x| x).count();
    let min_frames = (cfg.director.accents.sweep_min_on_s * 60.0).round() as usize;
    assert!(on[5], "on in the start frame");
    assert!(n >= min_frames && n <= min_frames + 1, "{n} frames on");
}

#[test]
fn breakdown_sweeps_are_gentler() {
    let cfg = config();
    let level = |section: Section| {
        let mut d = Director::new(&cfg);
        let frames = run_sweeps(&mut d, section, 0.0, 400, |i, t| {
            if i == 360 {
                vec![ev(EventKind::SweepStart { rising: true }, 0.8, t)]
            } else {
                vec![]
            }
        });
        frames[360].sweeps.intensity
    };
    let (bd, dr) = (level(Section::Breakdown), level(Section::Drop));
    assert!(bd < dr && bd > 0.6 * dr, "{bd} vs {dr}");
}

#[test]
fn sweeps_are_deterministic_and_stop_on_silence() {
    let cfg = config();
    let script = |i: usize, t: f64| match i % 50 {
        3 => vec![ev(
            EventKind::SweepStart {
                rising: i % 100 < 50,
            },
            0.6,
            t - 0.05,
        )],
        30 => vec![ev(EventKind::SweepEnd, 1.0, t)],
        _ => vec![],
    };
    let a = run_sweeps(&mut Director::new(&cfg), Section::Groove, 0.0, 500, script);
    let b = run_sweeps(&mut Director::new(&cfg), Section::Groove, 0.0, 500, script);
    assert_eq!(a, b);
    let mut d = Director::new(&cfg);
    run_sweeps(&mut d, Section::Groove, 0.0, 10, |i, t| {
        if i == 0 {
            vec![ev(EventKind::SweepStart { rising: true }, 1.0, t)]
        } else {
            vec![]
        }
    });
    let mut s = locked(0.2, Section::Groove);
    s.silent = true;
    assert_eq!(d.direct(&s, &[], 0.2, 1.0 / 60.0).sweeps, Sweeps::default());
}

#[test]
fn strong_snares_and_motifs_fire_spot_beams() {
    let cfg = config();
    let a = &cfg.director.accents;
    // Busy drop: strong snares on 2 and 4 → spot beams, rate-limited, fewer than spotlights.
    let mut d = Director::new(&cfg);
    let drop = run_groove(&mut d, Section::Drop, 0.0, 12.0, true);
    let f = &drop[240..];
    let beams = count(f, SpawnKind::SpotBeam);
    let spots = count(f, SpawnKind::Spotlight);
    let secs = f.len() as f32 / 120.0;
    assert!(beams > 5, "{beams} spot beams");
    assert!(beams < spots, "beams {beams} vs spots {spots}");
    assert!(
        beams as f32 / secs <= a.beam_max_per_s,
        "{beams} in {secs} s"
    );
    // gaps respect the busy gap (1 beat) at least
    let times: Vec<f64> = f
        .iter()
        .flat_map(|p| spawns_of(p, SpawnKind::SpotBeam))
        .map(|s| s.at)
        .collect();
    for w in times.windows(2) {
        assert!(
            w[1] - w[0] >= a.beam_gap_beats_busy as f64 * PERIOD - 2e-3,
            "{w:?}"
        );
    }
    for p in f {
        check_ranges(p, &cfg);
        assert!(p.strobe.level == 0.0 || p.moods.drop > 0.5);
    }
    // Breakdown: snares don't fire beams.
    let mut d = Director::new(&cfg);
    let bd = run_groove(&mut d, Section::Breakdown, 0.0, 12.0, true);
    assert_eq!(count(&bd[600..], SpawnKind::SpotBeam), 0);
}

#[test]
fn spot_beam_seeds_are_stable() {
    let cfg = config();
    // the same motif always gets the same beam
    let mut d = Director::new(&cfg);
    let mut seeds = Vec::new();
    for k in 0..8 {
        let t = 1.0 + k as f64 * 2.0;
        let p = d.direct(
            &locked(t, Section::Groove),
            &[ev(EventKind::Motif { id: 5 }, 0.8, t)],
            t,
            1.0 / 60.0,
        );
        seeds.extend(spawns_of(&p, SpawnKind::SpotBeam).iter().map(|s| s.seed));
    }
    assert_eq!(seeds.len(), 8);
    assert!(seeds.iter().all(|&s| s == seeds[0]));
    // a backbeat snare pattern hit in successive bars gets the same beam
    let mut d = Director::new(&cfg);
    let bar = 4.0 * PERIOD;
    let mut seeds = Vec::new();
    for k in 0..4 {
        let t = 10.0 * bar + k as f64 * bar + PERIOD; // beat 2
        let p = d.direct(
            &locked(t, Section::Drop),
            &[ev(EventKind::PatternHit { stream: 1 }, 0.9, t)],
            t,
            1.0 / 60.0,
        );
        seeds.extend(spawns_of(&p, SpawnKind::SpotBeam).iter().map(|s| s.seed));
    }
    assert_eq!(seeds.len(), 4, "{seeds:?}");
    assert!(seeds.iter().all(|&s| s == seeds[0]));
}

// ---------------------------------------------------------------------------- Phase 10A: event scheduling

/// Frames at 120 fps over `[t0, t1)`, a locked groove; `deliver(frame time)` gives the events that arrive
/// in that frame.
fn run_scheduled(
    d: &mut Director,
    t0: f64,
    t1: f64,
    mut deliver: impl FnMut(f64) -> Vec<Event>,
) -> Vec<SceneParams> {
    let dt = 1.0 / 120.0;
    let n = ((t1 - t0) / dt) as usize;
    (0..n)
        .map(|i| {
            let t = t0 + i as f64 * dt;
            d.direct(&locked(t, Section::Groove), &deliver(t), t, dt as f32)
        })
        .collect()
}

#[test]
fn a_future_event_waits_for_its_time() {
    let mut d = Director::new(&config());
    let hit = 1.1;
    let mut sent = false;
    let frames = run_scheduled(&mut d, 0.0, 1.5, |t| {
        if !sent && t >= 1.0 {
            sent = true;
            vec![ev(EventKind::Snare, 0.9, hit)]
        } else {
            vec![]
        }
    });
    let first = frames
        .iter()
        .find(|p| !spawns_of(p, SpawnKind::Zigzag).is_empty())
        .expect("the snare fires");
    assert!(
        first.time >= hit,
        "fired at {} before its time {hit}",
        first.time
    );
    assert!(
        first.time < hit + 1.0 / 120.0 + 1e-9,
        "fired late: {}",
        first.time
    );
    let z = spawns_of(first, SpawnKind::Zigzag)[0];
    assert!(
        (z.at - hit).abs() < 1e-9,
        "on-time spawn keeps its time: {}",
        z.at
    );
    assert_eq!(count(&frames, SpawnKind::Zigzag), 1, "delivered once");
}

#[test]
fn a_late_event_keeps_its_attack() {
    let cfg = config();
    let grace = f64::from(cfg.director.late_grace_ms) / 1000.0;
    for late in [0.02, 0.06, 0.3] {
        let mut d = Director::new(&cfg);
        let mut sent = None;
        let frames = run_scheduled(&mut d, 0.0, 2.0, |t| {
            if sent.is_none() && t >= 1.5 {
                sent = Some(t);
                // A ghost snare (zigzag + spotlight), reported `late` after it happened.
                vec![ev(EventKind::Snare, 0.3, t - late)]
            } else {
                vec![]
            }
        });
        let at_frame = sent.unwrap();
        let p = frames.iter().find(|p| p.time == at_frame).unwrap();
        for kind in [SpawnKind::Zigzag, SpawnKind::Spotlight] {
            let s = spawns_of(p, kind);
            assert_eq!(
                s.len(),
                1,
                "{kind:?} fires in the delivery frame ({late} s late)"
            );
            // The visual start is moved up to (almost) the frame that shows it: the renderer's
            // attack is at age ≤ grace, i.e. ≈ full brightness, not already decayed.
            assert!(
                s[0].at >= at_frame - grace - 1e-9 && s[0].at <= at_frame,
                "{kind:?} at {} for frame {at_frame} ({late} s late)",
                s[0].at
            );
        }
    }
    // With no grace the spawn starts exactly at the frame.
    let mut cfg0 = cfg.clone();
    cfg0.director.late_grace_ms = 0.0;
    let mut d = Director::new(&cfg0);
    let p = d.direct(
        &locked(1.0, Section::Groove),
        &[ev(EventKind::Snare, 0.9, 0.95)],
        1.0,
        0.01,
    );
    assert_eq!(spawns_of(&p, SpawnKind::Zigzag)[0].at, 1.0);
}

#[test]
fn a_late_kick_pulses_the_bass_body_at_full_strength_at_once() {
    let mut d = Director::new(&config());
    let mut sent = None;
    let frames = run_scheduled(&mut d, 0.0, 2.5, |t| {
        if sent.is_none() && t >= 2.0 {
            sent = Some(t);
            vec![ev(EventKind::Kick, 0.9, t - 0.04)]
        } else {
            vec![]
        }
    });
    let i = frames.iter().position(|p| Some(p.time) == sent).unwrap();
    let first = frames[i].bass_body.scale_pulse;
    let before = frames[i - 1].bass_body.scale_pulse;
    let peak = frames[i..]
        .iter()
        .map(|p| p.bass_body.scale_pulse)
        .fold(0.0f32, f32::max);
    assert!(first > before, "the pulse starts in the delivery frame");
    assert!(
        first >= 0.999 * peak,
        "instant attack: first frame {first} vs later peak {peak}"
    );
    assert!(frames[i + 10].bass_body.scale_pulse < first, "it releases");
}

#[test]
fn grid_slot_and_seed_use_the_true_time_when_late() {
    // The same pattern hit, delivered on time or 50 ms late, lights the same spotlight seed.
    let seed = |late: f64| {
        let mut d = Director::new(&config());
        let hit = 2.0 + 6.0 * SIXTEENTH;
        let mut sent = false;
        let frames = run_scheduled(&mut d, 0.0, 3.0, |t| {
            if !sent && t >= hit + late {
                sent = true;
                vec![ev(EventKind::PatternHit { stream: 3 }, 0.4, hit)]
            } else {
                vec![]
            }
        });
        frames
            .iter()
            .flat_map(|p| spawns_of(p, SpawnKind::Spotlight))
            .map(|s| s.seed)
            .next()
            .expect("a spotlight")
    };
    assert_eq!(seed(0.0), seed(0.05));
}

#[test]
fn early_delivery_equals_on_time_delivery_and_is_deterministic() {
    // Events delivered ahead of time (lookahead / prediction) must give exactly the frames that delivering
    // each one in the frame that reaches it gives.
    let hits: Vec<Event> = (0..64)
        .flat_map(|k| {
            groove_events(k, true)
                .into_iter()
                .map(move |(kind, st)| ev(kind, st, 1.0 + k as f64 * SIXTEENTH))
        })
        .collect();
    let early = |d: &mut Director| {
        let mut next = 0;
        run_scheduled(d, 0.0, 4.0, |t| {
            let mut out = Vec::new();
            while next < hits.len() && hits[next].time <= t + 0.3 {
                out.push(hits[next]);
                next += 1;
            }
            out
        })
    };
    let on_time = |d: &mut Director| {
        let mut next = 0;
        run_scheduled(d, 0.0, 4.0, |t| {
            let mut out = Vec::new();
            while next < hits.len() && hits[next].time <= t {
                out.push(hits[next]);
                next += 1;
            }
            out
        })
    };
    let a = early(&mut Director::new(&config()));
    let b = on_time(&mut Director::new(&config()));
    assert_eq!(a, b);
    assert_eq!(a, early(&mut Director::new(&config())));
    assert!(count(&a, SpawnKind::Spotlight) > 0);
}

#[test]
fn a_seek_back_drops_queued_events() {
    let mut d = Director::new(&config());
    d.direct(
        &locked(5.0, Section::Groove),
        &[ev(EventKind::Snare, 0.9, 5.5)],
        5.0,
        0.01,
    );
    // Seek back to 1 s: the queued 5.5 s snare is meaningless now and must never fire.
    let frames = run_scheduled(&mut d, 1.0, 6.0, |_| vec![]);
    assert_eq!(count(&frames, SpawnKind::Zigzag), 0);
}

// ------------------------------------------------------------------ Phase 10D: density gate, prediction

/// The default config with the Phase 10D density gate off (pre-10D accents).
fn ungated() -> Config {
    let mut c = config();
    let a = &mut c.director.accents;
    a.gate_percentile = 0.0;
    a.offgrid_percentile = 0.0;
    a.max_active_sparse = 99;
    a.max_active_dense = 99;
    c
}

const ACCENTS: [SpawnKind; 4] = [
    SpawnKind::Flare,
    SpawnKind::Spotlight,
    SpawnKind::SpotBeam,
    SpawnKind::SplitLaser,
];

fn accents(frames: &[SceneParams]) -> Vec<Spawn> {
    frames
        .iter()
        .flat_map(|p| p.spawns.iter().copied())
        .filter(|s| ACCENTS.contains(&s.kind))
        .collect()
}

/// Share of `spawns` within 30 ms of an 8th of the 174 BPM grid of [`locked`].
fn on_grid_share(spawns: &[Spawn]) -> f64 {
    let eighth = PERIOD / 2.0;
    let on = spawns
        .iter()
        .filter(|s| {
            let x = (s.at / eighth).rem_euclid(1.0);
            x.min(1.0 - x) * eighth <= 0.030
        })
        .count();
    on as f64 / spawns.len().max(1) as f64
}

/// The busy groove plus scattered off-grid hits (a cluttered mix), delivered at their time.
fn run_cluttered(d: &mut Director, secs: f64) -> Vec<SceneParams> {
    let mut rng = Rng(0x10d);
    let mut hits: Vec<Event> = Vec::new();
    let mut k = 0u64;
    while k as f64 * SIXTEENTH < secs {
        let at = k as f64 * SIXTEENTH;
        for (kind, st) in groove_events(k, true) {
            // (only the accented hats: the clutter, not the hat line, is what makes it dense here)
            if kind != EventKind::Hat || st > 0.8 {
                hits.push(ev(kind, st, at));
            }
        }
        // Scattered hits: on ~80 % of the 16ths, 25–60 ms after it (off the 8th grid), any strength.
        if rng.f() < 0.8 {
            let off = 0.025 + 0.035 * f64::from(rng.f());
            let kind = if rng.f() < 0.5 {
                EventKind::Onset
            } else {
                EventKind::Snare
            };
            hits.push(ev(kind, 0.2 + 0.7 * rng.f(), at + off));
        }
        k += 1;
    }
    hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut next = 0;
    run_scheduled(d, 0.0, secs, |t| {
        let mut out = Vec::new();
        while next < hits.len() && hits[next].time <= t {
            out.push(hits[next]);
            next += 1;
        }
        out
    })
}

#[test]
fn dense_cluttered_music_fires_fewer_on_grid_accents() {
    // The synthetic clutter is uniform-ish, so its scatter (≈0.35) is below the default band tuned on
    // the reference tracks; this test checks the mechanism with a band that counts it as dense.
    let mut cfg = config();
    cfg.director.accents.scatter_min = 0.15;
    cfg.director.accents.scatter_max = 0.3;
    let mut dg = Director::new(&cfg);
    let gated = accents(&run_cluttered(&mut dg, 20.0));
    assert!(dg.accent_density() > 0.9, "density {}", dg.accent_density());
    let free = accents(&run_cluttered(&mut Director::new(&ungated()), 20.0));
    let (g, f) = (on_grid_share(&gated), on_grid_share(&free));
    assert!(
        gated.len() * 10 <= free.len() * 7,
        "gated {} accents vs {} ungated",
        gated.len(),
        free.len()
    );
    assert!(
        g >= f + 0.12,
        "on-grid share {g:.2} gated vs {f:.2} ungated"
    );
    // At most the cap of accents on screen at once (accents count `active_s` each).
    let life = f64::from(cfg.director.accents.active_s);
    let max_sim = gated
        .iter()
        .map(|s| {
            gated
                .iter()
                .filter(|o| o.at <= s.at && s.at - o.at < life)
                .count()
        })
        .max()
        .unwrap_or(0);
    assert!(
        max_sim <= cfg.director.accents.max_active_sparse as usize,
        "{max_sim}"
    );
}

#[test]
fn sparse_regular_groove_is_not_gated() {
    let mut a = Director::new(&config());
    let mut b = Director::new(&ungated());
    let ga = accents(&run_groove(&mut a, Section::Groove, 0.0, 20.0, false));
    let gb = accents(&run_groove(&mut b, Section::Groove, 0.0, 20.0, false));
    assert!(!gb.is_empty());
    assert_eq!(ga, gb);
    assert!(a.accent_density() < 0.05, "density {}", a.accent_density());
}

#[test]
fn backbeat_snare_gets_the_same_beam_every_bar_when_dense() {
    // The cluttered mix still lights the groove's backbeat (slots 4 and 12) with its spot beam.
    let frames = run_cluttered(&mut Director::new(&config()), 20.0);
    let beams: Vec<Spawn> = frames
        .iter()
        .flat_map(|p| spawns_of(p, SpawnKind::SpotBeam))
        .filter(|s| s.at > 4.0)
        .collect();
    let backbeats = beams
        .iter()
        .filter(|s| {
            let k = (s.at / SIXTEENTH).round() as u64 % 16;
            (s.at / SIXTEENTH - (s.at / SIXTEENTH).round()).abs() < 1e-6 && (k == 4 || k == 12)
        })
        .count();
    let bars = (20.0 - 4.0) / (16.0 * SIXTEENTH);
    assert!(
        backbeats as f64 >= 1.5 * bars,
        "{backbeats} backbeat beams in {bars:.0} bars"
    );
    // Same slot, same beam.
    let seeds: std::collections::BTreeSet<u32> = beams
        .iter()
        .filter(|s| ((s.at / SIXTEENTH).round() as u64 % 16) == 4)
        .map(|s| s.seed)
        .collect();
    assert_eq!(seeds.len(), 1, "{seeds:?}");
}

#[test]
fn predicted_hit_fires_on_the_slot_and_merges_with_the_real_onset() {
    let slot = 9.0 * PERIOD; // a backbeat
    let run = |predict: bool| {
        let mut d = Director::new(&config());
        let (mut sent_p, mut sent_r) = (!predict, false);
        run_scheduled(&mut d, 0.0, 3.5, |t| {
            let mut out = Vec::new();
            if !sent_p && t >= slot - 0.03 {
                sent_p = true; // reported 30 ms ahead
                out.push(ev(EventKind::PatternHit { stream: 1 }, 0.7, slot));
            }
            if !sent_r && t >= slot + 0.045 {
                sent_r = true; // the real snare, 5 ms after the slot, reported 40 ms later
                out.push(ev(EventKind::Snare, 0.9, slot + 0.005));
            }
            out
        })
    };
    let with = run(true);
    let beams: Vec<Spawn> = with
        .iter()
        .flat_map(|p| spawns_of(p, SpawnKind::SpotBeam))
        .collect();
    assert_eq!(beams.len(), 1, "one visual, not two: {beams:?}");
    assert_eq!(beams[0].at, slot, "fires at the slot time");
    assert_eq!(count(&with, SpawnKind::Spotlight), 0);
    assert_eq!(
        count(&with, SpawnKind::Zigzag),
        1,
        "the real snare keeps its zigzag"
    );
    // The real snare's impulse still lands (strength = max of both).
    assert!(with.iter().any(|p| p.zigzag.intensity > 0.0));
    // Without the prediction the beam comes from the late real snare.
    let without = run(false);
    let late: Vec<Spawn> = without
        .iter()
        .flat_map(|p| spawns_of(p, SpawnKind::SpotBeam))
        .collect();
    assert_eq!(late.len(), 1);
    assert!(late[0].at > slot + 0.02, "late: {}", late[0].at);
}

#[test]
fn gate_and_merge_are_deterministic() {
    let a = run_cluttered(&mut Director::new(&config()), 8.0);
    let b = run_cluttered(&mut Director::new(&config()), 8.0);
    assert_eq!(a, b);
}

// ---------------------------------------------------------------------------------------- Phase 10E

/// Run `secs` of a locked groove (no hits) at 120 fps, delivering `events` (time, kind, strength) at
/// their time; returns every frame with its flash requests.
fn run_with(
    d: &mut Director,
    section: Section,
    secs: f64,
    events: &[(f64, EventKind, f32)],
) -> Vec<(SceneParams, Vec<(FlashRequest, FlashSource)>)> {
    let dt = 1.0 / 120.0;
    let mut out = Vec::new();
    let mut next = 0;
    for i in 0..(secs / dt) as usize {
        let t = i as f64 * dt;
        let mut ev_now = Vec::new();
        while next < events.len() && events[next].0 <= t {
            let (at, kind, st) = events[next];
            ev_now.push(ev(kind, st, at));
            next += 1;
        }
        let p = d.direct(&locked(t, section), &ev_now, t, dt as f32);
        out.push((p, d.flash_requests().to_vec()));
    }
    out
}

/// A strong impact flashes full-screen in a groove (not only in a drop), on its own time.
#[test]
fn impact_flashes_outside_a_drop() {
    let cfg = config();
    let mut d = Director::new(&cfg);
    let frames = run_with(
        &mut d,
        Section::Groove,
        6.0,
        &[(4.0, EventKind::SubReturn, 0.9)],
    );
    let first = frames
        .iter()
        .find(|(p, _)| p.strobe.level > 0.0)
        .map(|(p, _)| p.time)
        .expect("impact flashed");
    assert!((first - 4.0).abs() < 0.02, "flash at {first}");
    let impacts: usize = frames
        .iter()
        .flat_map(|(_, r)| r)
        .filter(|r| r.1 == FlashSource::Impact)
        .count();
    assert_eq!(impacts, 1);
}

/// Impacts closer than `min_gap_bars` don't all flash, unless extreme; every flash still obeys the limiter.
#[test]
fn impact_flashes_are_rate_limited() {
    let cfg = config();
    let bar = 4.0 * 60.0 / 174.0;
    let moderate: Vec<_> = (0..20)
        .map(|k| (1.0 + 0.5 * k as f64, EventKind::SubReturn, 0.7))
        .collect();
    let mut d = Director::new(&cfg);
    let frames = run_with(&mut d, Section::Groove, 12.0, &moderate);
    let times: Vec<f64> = frames
        .iter()
        .flat_map(|(_, r)| r)
        .filter(|r| r.1 == FlashSource::Impact)
        .map(|r| r.0.at)
        .collect();
    assert!(times.len() >= 2, "{times:?}");
    for w in times.windows(2) {
        assert!(
            w[1] - w[0] >= cfg.director.impact.min_gap_bars as f64 * bar - 1e-6,
            "{times:?}"
        );
    }
    // Extreme impacts skip the rate limit (the FlashLimiter still caps what is shown).
    let extreme: Vec<_> = (0..8)
        .map(|k| (1.0 + 0.5 * k as f64, EventKind::SubReturn, 1.0))
        .collect();
    let mut d = Director::new(&cfg);
    let frames = run_with(&mut d, Section::Groove, 6.0, &extreme);
    let n = frames
        .iter()
        .flat_map(|(_, r)| r)
        .filter(|r| r.1 == FlashSource::Impact)
        .count();
    assert_eq!(n, 8);
    let mut prev = 0.0f32;
    let mut onsets = Vec::new();
    for (p, _) in &frames {
        assert!(p.strobe.level <= cfg.flash.max_level + 1e-6);
        if p.strobe.level > prev + 1e-3 && prev <= 1e-3 {
            onsets.push(p.time);
        }
        prev = p.strobe.level;
    }
    for (i, &t) in onsets.iter().enumerate() {
        let in_window = onsets[i..].iter().take_while(|&&u| u - t < 1.0).count();
        assert!(in_window <= cfg.flash.max_per_second as usize);
    }
}

/// The FlashLimiter is the only strobe writer: every request goes through `request_flash`, which hands
/// it to the limiter, and `Strobe::level` comes only from `limiter.step`.
#[test]
fn flash_limiter_is_the_only_strobe_writer() {
    let src = include_str!("lib.rs");
    assert_eq!(
        src.matches(".request(").count(),
        1,
        "one call into the limiter"
    );
    assert_eq!(src.matches("self.limiter.request(req)").count(), 1);
    assert_eq!(
        src.matches("Strobe {").count(),
        1,
        "one place builds the strobe"
    );
    let strobe = &src[src
        .find("let level = self.limiter.step(")
        .expect("limiter step")..];
    let built = &strobe[..strobe.find("Strobe {").unwrap() + 200];
    assert!(
        built.contains("level,"),
        "the strobe level is the limiter's output"
    );
}

/// A long silence then Resume is a new song: the density gate goes back to its start-up state.
/// A short gap keeps it.
#[test]
fn song_change_resets_density_but_a_short_gap_does_not() {
    let mut cfg = config();
    cfg.director.accents.scatter_min = 0.15;
    cfg.director.accents.scatter_max = 0.3;
    for (gap, reset) in [(3.0, true), (0.8, false)] {
        let mut d = Director::new(&cfg);
        run_cluttered(&mut d, 20.0);
        let dense = d.accent_density();
        let dt = 1.0 / 120.0;
        let quiet = |t: f64| MusicState {
            silent: true,
            ..locked(t, Section::Groove)
        };
        let t0 = 20.0;
        d.direct(
            &quiet(t0),
            &[ev(EventKind::Silence, 1.0, t0)],
            t0,
            dt as f32,
        );
        let t1 = t0 + gap;
        d.direct(
            &locked(t1, Section::Groove),
            &[ev(EventKind::Resume, 1.0, t1)],
            t1,
            gap as f32,
        );
        let after = d.accent_density();
        if reset {
            assert!(dense > 0.0 && after == 0.0, "dense {dense} → {after}");
        } else {
            assert!(after > 0.0, "dense {dense} → {after}");
        }
    }
}

// ------------------------------------------------------------------------------------ Phase 14D: light show

/// A clean (all finite) groove with a steady stream of drum hits, so `sanitize` is the identity.
fn show_seq(frames: usize) -> Vec<(MusicState, Vec<Event>, f64, f32)> {
    let mut rng = Rng(0x14D);
    let dt = 1.0 / 60.0;
    (0..frames)
        .map(|i| {
            let t = i as f64 * f64::from(dt);
            let section = if i > frames / 2 {
                Section::Drop
            } else {
                Section::Groove
            };
            let mut s = locked(t, section);
            s.onsets.kick = if i % 20 == 0 { 0.9 } else { 0.0 };
            let mut ev = Vec::new();
            for (k, kind) in [
                EventKind::Kick,
                EventKind::Snare,
                EventKind::Hat,
                EventKind::Onset,
            ]
            .into_iter()
            .enumerate()
            {
                if rng.f() < 0.08 + 0.04 * k as f32 {
                    ev.push(Event {
                        kind,
                        strength: 0.3 + 0.7 * rng.f(),
                        time: t,
                    });
                }
            }
            if i % 37 == 0 {
                ev.push(Event {
                    kind: EventKind::Motif { id: 3 },
                    strength: 0.8,
                    time: t,
                });
            }
            if i == frames / 3 {
                ev.push(Event {
                    kind: EventKind::SweepStart { rising: true },
                    strength: 0.9,
                    time: t,
                });
            }
            if i == frames / 2 + 1 {
                ev.push(Event {
                    kind: EventKind::DropStart,
                    strength: 1.0,
                    time: t,
                });
            }
            (s, ev, t, dt)
        })
        .collect()
}

fn run_show(cfg: &Config, seq: &[(MusicState, Vec<Event>, f64, f32)]) -> Vec<SceneParams> {
    let mut d = Director::new(cfg);
    seq.iter()
        .map(|(s, e, t, dt)| d.direct(s, e, *t, *dt))
        .collect()
}

fn styled(style: ShowStyle) -> Config {
    let mut c = stage_config();
    c.show.style = style;
    c
}

#[test]
fn the_rig_is_present_only_in_the_rig_styles() {
    let seq = show_seq(240);
    for style in [
        ShowStyle::Stage,
        ShowStyle::Hybrid,
        ShowStyle::Scope,
        ShowStyle::Classic,
    ] {
        let out = run_show(&styled(style), &seq);
        for p in &out {
            assert_eq!(p.rig.style, style);
            if style == ShowStyle::Classic {
                assert_eq!(p.rig.count, 0, "Classic has an empty rig");
            } else {
                assert!(p.rig.count > 0, "{style:?} has a rig");
            }
        }
        if style != ShowStyle::Classic {
            assert!(
                out.iter().any(|p| p.rig.active().count() > 0),
                "{style:?}: some light is lit"
            );
        }
    }
    // The shipped default is Stage.
    assert_eq!(stage_config().show.style, ShowStyle::Stage);
}

fn replaced_by_rig(k: SpawnKind) -> bool {
    !matches!(k, SpawnKind::Zigzag | SpawnKind::ShatterGhosts)
}

/// Classic is exactly the pre-14 output (verified bit for bit against the pre-14D Director when this
/// landed); here: the rig styles differ from it only in the rig, the replaced accents and the sweeps,
/// so the desk feeds nothing back into the rest of the scene.
#[test]
fn classic_is_unchanged_and_the_rig_styles_only_drop_the_replaced_accents() {
    let seq = show_seq(900);
    let classic = run_show(&styled(ShowStyle::Classic), &seq);
    assert!(
        classic
            .iter()
            .flat_map(|p| &p.spawns)
            .any(|s| replaced_by_rig(s.kind)),
        "the sequence exercises the accents"
    );
    assert!(classic.iter().any(|p| p.sweeps.intensity > 0.0));
    for style in [ShowStyle::Stage, ShowStyle::Hybrid, ShowStyle::Scope] {
        let out = run_show(&styled(style), &seq);
        for (c, p) in classic.iter().zip(&out) {
            assert!(p.spawns.iter().all(|s| !replaced_by_rig(s.kind)));
            assert_eq!(p.sweeps.intensity, 0.0);
            let kept: Vec<Spawn> = c
                .spawns
                .iter()
                .filter(|s| !replaced_by_rig(s.kind))
                .copied()
                .collect();
            let mut a = c.clone();
            a.spawns = kept;
            a.sweeps.intensity = 0.0;
            a.rig = p.rig.clone();
            assert_eq!(&a, p, "{style:?} at t {}", c.time);
        }
    }
}

#[test]
fn events_reach_the_desk_at_their_scheduled_time() {
    let cfg = stage_config();
    let seq = show_seq(300);
    let mut d = Director::new(&cfg);
    let mut desk = osc_show::Desk::new(&cfg, DEFAULT_ASPECT);
    // Everything arrives 0.4 s early (a predicted hit), and a drop is announced 1 s ahead.
    let mut arrivals: Vec<Vec<Event>> = vec![Vec::new(); seq.len()];
    for (i, (_, ev, _, _)) in seq.iter().enumerate() {
        arrivals[i.saturating_sub(24)].extend(ev.iter().copied());
    }
    arrivals[10].push(Event {
        kind: EventKind::DropStart,
        strength: 1.0,
        time: 70.0 / 60.0,
    });
    let mut queue: Vec<Event> = Vec::new();
    let mut puff_at = None;
    for (i, (s, _, t, dt)) in seq.iter().enumerate() {
        let p = d.direct(s, &arrivals[i], *t, *dt);
        queue.extend(arrivals[i].iter().copied());
        let mut due: Vec<Event> = queue.iter().filter(|e| e.time <= *t).copied().collect();
        due.sort_by(|a, b| a.time.total_cmp(&b.time));
        queue.retain(|e| e.time > *t);
        let want = desk.update(*t, s, &due, &p.scene_colors, false);
        // Phase 14G: blinders are lit only through the Director's FlashLimiter permits (this desk has
        // none), so compare everything else.
        let mut got = p.rig.clone();
        for f in &mut got.fixtures {
            if f.kind == osc_core::rig::FixtureKind::Blinder {
                f.intensity = 0.0;
            }
        }
        assert_eq!(got, want, "frame {i}");
        if puff_at.is_none() && p.rig.haze.puff > 0.5 {
            puff_at = Some(i);
        }
    }
    assert_eq!(
        puff_at,
        Some(70),
        "the drop's haze puff lands on its frame, not on arrival"
    );
}

#[test]
fn set_view_edge_mode_scales_the_master_and_aspect_rebuilds_the_rig() {
    let cfg = stage_config();
    let seq = show_seq(120);
    let mut full = Director::new(&cfg);
    let mut edge = Director::new(&cfg);
    edge.set_view(DEFAULT_ASPECT, true);
    assert!(edge.controls().edge_mode);
    let (mut a, mut b) = (None, None);
    for (s, e, t, dt) in &seq {
        a = Some(full.direct(s, e, *t, *dt));
        b = Some(edge.direct(s, e, *t, *dt));
    }
    let (a, b) = (a.unwrap(), b.unwrap());
    assert!((a.rig.master - 1.0).abs() < 1e-6);
    assert!((b.rig.master - cfg.show.edge_intensity).abs() < 1e-6);
    edge.set_view(DEFAULT_ASPECT, false);
    assert!(!edge.controls().edge_mode);

    // A wider screen spreads the rig wider (positions follow the screen's world width).
    let mut wide = Director::new(&cfg);
    wide.set_view(32.0 / 9.0, false);
    let (s, e, t, dt) = &seq[0];
    let w = wide.direct(s, e, *t, *dt);
    let n = Director::new(&cfg).direct(s, e, *t, *dt);
    let span = |p: &SceneParams| {
        p.rig.fixtures[..p.rig.count as usize]
            .iter()
            .map(|f| f.position[0].abs())
            .fold(0.0f32, f32::max)
    };
    assert!(span(&w) > 1.3 * span(&n), "{} vs {}", span(&w), span(&n));
}

fn bright_report(master: f32) -> StageReport {
    StageReport {
        mean: 0.8,
        bright_area: 0.6,
        master,
        age: 1,
    }
}

#[test]
fn luminance_cap_lowers_master_for_large_bright_light_and_never_raises_it() {
    let cfg = stage_config();
    let seq = show_seq(200);
    let mut plain = Director::new(&cfg);
    let mut capped = Director::new(&cfg);
    let mut small = Director::new(&cfg);
    let mut lowered = 0;
    for (i, (s, e, t, dt)) in seq.iter().enumerate() {
        let p = plain.direct(s, e, *t, *dt);
        if i > 0 {
            capped.set_stage_luminance(bright_report(1.0));
            // A dim, small-area report: nothing to cap.
            small.set_stage_luminance(StageReport {
                mean: 0.05,
                bright_area: 0.01,
                master: 1.0,
                age: 2,
            });
        }
        let c = capped.direct(s, e, *t, *dt);
        let q = small.direct(s, e, *t, *dt);
        assert!(c.rig.master <= p.rig.master + 1e-6, "never raised");
        assert!(q.rig.master <= p.rig.master + 1e-6, "never raised");
        assert_eq!(q.rig.master, p.rig.master, "a dim report changes nothing");
        if i > 0 {
            // Large-area: the mean may not exceed max_luminance_change (0.5 of the measured 0.8 at master 1),
            // scaled by how the scene master moved since.
            assert!(
                c.rig.master < 0.95 * p.rig.master,
                "frame {i}: {}",
                c.rig.master
            );
            lowered += 1;
        }
        // Everything else is untouched; the limiter alone writes the strobe.
        assert_eq!(c.strobe, p.strobe);
        assert_eq!(c.master, p.master);
    }
    assert!(lowered > 0);
}

/// Count frames whose rig master is held at the "can't be large-area" level.
fn dim_frames(cfg: &Config, fps: f32, frames: usize) -> usize {
    let mut d = Director::new(cfg);
    let mut dim = 0;
    for i in 0..frames {
        let t = f64::from(i as f32 / fps);
        // A head sweeping through the eye: large-area bright every other report.
        let large = i % 2 == 0;
        d.set_stage_luminance(StageReport {
            mean: if large { 0.3 } else { 0.05 },
            bright_area: if large { 0.3 } else { 0.0 },
            master: 1.0,
            age: 1 + (i % 2) as u32,
        });
        let p = d.direct(&locked(t, Section::Groove), &[], t, 1.0 / fps);
        if p.rig.master < 0.6 {
            dim += 1;
        }
    }
    dim
}

#[test]
fn large_area_onsets_are_rate_limited_even_with_the_limits_off() {
    let mut on = stage_config();
    on.flash.limit_brightness = false; // isolate the rate rule
    assert!(on.flash.limit_rate);
    // 30 onsets/s against a budget of 3: held dim most of the time.
    assert!(dim_frames(&on, 60.0, 240) > 150);

    let mut off = on.clone();
    off.flash.limit_rate = false;
    // Limits off: only the technical ceiling (32 onsets/s). 30/s passes ...
    assert_eq!(dim_frames(&off, 60.0, 240), 0);
    // ... 72/s does not.
    assert!(dim_frames(&off, 144.0, 576) > 0);
}

#[test]
fn the_show_is_deterministic() {
    let cfg = stage_config();
    let seq = show_seq(400);
    let go = || {
        let mut d = Director::new(&cfg);
        d.set_view(1.6, false);
        seq.iter()
            .enumerate()
            .map(|(i, (s, e, t, dt))| {
                if i % 3 == 0 {
                    d.set_stage_luminance(StageReport {
                        mean: 0.1 + 0.001 * (i % 50) as f32,
                        bright_area: if i % 40 < 5 { 0.4 } else { 0.02 },
                        master: 1.0,
                        age: 1 + (i % 3) as u32,
                    });
                }
                d.direct(s, e, *t, *dt)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(go(), go());
}

#[test]
fn fuzzed_show_inputs_stay_in_range() {
    for style in [ShowStyle::Stage, ShowStyle::Hybrid, ShowStyle::Scope] {
        let mut cfg = styled(style);
        let mut d = Director::new(&cfg);
        let mut rng = Rng(0x14D_F022 ^ style as u64);
        let mut t = 0.0;
        for i in 0..6_000 {
            let dt = 1.0 / (30.0 + rng.f() * 330.0);
            t += dt as f64;
            if rng.f() < 0.01 {
                let aspect = [0.0, f32::NAN, 0.5, 1.0, 2.4, 1.78][(rng.next() % 6) as usize];
                d.set_view(aspect, rng.f() < 0.5);
            }
            if rng.f() < 0.3 {
                let pick = |r: &mut Rng| {
                    [f32::NAN, f32::INFINITY, -1.0, 0.0, 0.3, 2.0][(r.next() % 6) as usize]
                };
                d.set_stage_luminance(StageReport {
                    mean: pick(&mut rng),
                    bright_area: pick(&mut rng),
                    master: pick(&mut rng),
                    age: (rng.next() % 20) as u32,
                });
            }
            if i % 1000 == 999 {
                cfg.flash.limit_rate = !cfg.flash.limit_rate;
                cfg.show.layout = [
                    osc_core::config::RigLayout::Minimal,
                    osc_core::config::RigLayout::Club,
                    osc_core::config::RigLayout::Arena,
                ][(rng.next() % 3) as usize];
                d.set_config(&cfg);
            }
            let s = random_state(&mut rng, t - 0.01);
            let ev = random_events(&mut rng, t);
            let p = d.direct(&s, &ev, t, dt);
            check_ranges(&p, &cfg);
            let r = &p.rig;
            assert!(r.master.is_finite() && (0.0..=1.5).contains(&r.master));
            assert!(r.count as usize <= osc_core::rig::MAX_FIXTURES);
            for f in &r.fixtures[..r.count as usize] {
                for x in f.position.iter().chain(&f.direction).chain(&f.color) {
                    assert!(x.is_finite());
                }
                assert!(f.intensity.is_finite() && f.intensity >= 0.0);
            }
            assert!(r.haze.density.is_finite() && r.haze.puff.is_finite());
            assert!(p.spawns.iter().all(|s| !replaced_by_rig(s.kind)));
        }
    }
}

// ---------------------------------------------------------------------------------------- Phase 14G

/// The blinders' intensities in a frame.
fn blinders(p: &SceneParams) -> Vec<f32> {
    p.rig.fixtures[..usize::from(p.rig.count)]
        .iter()
        .filter(|f| f.kind == osc_core::rig::FixtureKind::Blinder)
        .map(|f| f.intensity)
        .collect()
}

/// Flash onsets per frame: a blinder snapping on (from dark, or rising by more than its twinkle can),
/// and the strobe starting to rise.
fn flash_onsets(frames: &[SceneParams]) -> Vec<f64> {
    let mut out = Vec::new();
    let mut rising = false;
    for w in frames.windows(2) {
        let (a, b) = (blinders(&w[0]), blinders(&w[1]));
        if a.iter()
            .zip(&b)
            .any(|(x, y)| *y > 0.0 && (*x == 0.0 || y - x >= 0.3))
        {
            out.push(w[1].time);
        }
        let up = w[1].strobe.level > w[0].strobe.level + 1e-3;
        if up && !rising {
            out.push(w[1].time);
        }
        rising = up;
    }
    out
}

/// A drop with a busy groove (accented snares, ghost snares, hats) and impacts: blinders flash on the
/// hits, but blinder and strobe onsets together never exceed `max_per_second` in any rolling second, and
/// a blinder never exceeds `max_level`.
#[test]
fn blinders_flash_on_hits_within_the_shared_flash_budget() {
    let cfg = stage_config();
    assert!(
        cfg.show.rig.front.blinders > 0,
        "the default rig has blinders"
    );
    for fps in [60.0, 120.0] {
        let mut d = Director::new(&cfg);
        let dt = 1.0 / fps;
        let mut frames = Vec::new();
        let mut next_k = 0u64;
        for i in 0..(20.0 * fps) as usize {
            let t = i as f64 * dt;
            let mut events = Vec::new();
            while next_k as f64 * SIXTEENTH <= t {
                let at = next_k as f64 * SIXTEENTH;
                for (kind, st) in groove_events(next_k, true) {
                    events.push(ev(kind, st, at));
                }
                // An impact every 4 bars.
                if next_k % 64 == 0 {
                    events.push(ev(EventKind::DropStart, 1.0, at));
                    events.push(ev(EventKind::SubReturn, 1.0, at));
                }
                next_k += 1;
            }
            frames.push(d.direct(&locked(t, Section::Drop), &events, t, dt as f32));
        }
        let onsets = flash_onsets(&frames);
        let lit = frames
            .iter()
            .filter(|p| blinders(p).iter().any(|x| *x > 0.0))
            .count();
        assert!(lit > 0, "{fps} fps: the blinders flash");
        for p in &frames {
            for x in blinders(p) {
                assert!(x <= cfg.flash.max_level + 1e-6, "blinder level {x}");
            }
        }
        for (i, &t) in onsets.iter().enumerate() {
            let n = onsets[i..]
                .iter()
                .take_while(|&&o| o < t + 1.0 - 1e-9)
                .count();
            assert!(
                n <= cfg.flash.max_per_second as usize,
                "{fps} fps: {n} flash onsets (blinders + strobe) in the second from {t}"
            );
        }
        // Hostile input (impacts and kicks every frame) too.
        let mut d = Director::new(&cfg);
        let frames = hostile(&mut d, fps, 6.0, 7);
        let onsets = flash_onsets(&frames);
        for (i, &t) in onsets.iter().enumerate() {
            let n = onsets[i..]
                .iter()
                .take_while(|&&o| o < t + 1.0 - 1e-9)
                .count();
            assert!(
                n <= cfg.flash.max_per_second as usize,
                "hostile: {n} in a second"
            );
        }
    }
}

/// Strobe off (the runtime toggle or the config switch) means no blinder flashes at all, and switching it
/// off mid-flash darkens the lamps on that frame.
#[test]
fn strobe_off_means_no_blinder_flashes() {
    let mut cfg = stage_config();
    let mut d = Director::new(&cfg);
    let mut c = d.controls();
    c.strobe_enabled = false;
    d.set_controls(c);
    let frames = run_groove(&mut d, Section::Drop, 0.0, 8.0, true);
    assert!(frames.iter().all(|p| blinders(p).iter().all(|x| *x == 0.0)));
    assert!(
        hostile(&mut d, 60.0, 3.0, 4)
            .iter()
            .all(|p| blinders(p).iter().all(|x| *x == 0.0))
    );

    cfg.flash.strobe_enabled = false;
    let mut d = Director::new(&cfg);
    assert!(
        hostile(&mut d, 60.0, 3.0, 5)
            .iter()
            .all(|p| blinders(p).iter().all(|x| *x == 0.0))
    );

    // On: the same input flashes them; toggled off mid-flash, they are dark from that frame on.
    let cfg = stage_config();
    let mut d = Director::new(&cfg);
    let on = hostile(&mut d, 60.0, 2.0, 6);
    assert!(on.iter().any(|p| blinders(p).iter().any(|x| *x > 0.0)));
    let lit_at = on
        .iter()
        .rposition(|p| blinders(p).iter().any(|x| *x > 0.0))
        .unwrap_or(0);
    let mut d = Director::new(&cfg);
    let _ = hostile(&mut d, 60.0, (lit_at + 1) as f64 / 60.0, 6);
    let mut c = d.controls();
    c.strobe_enabled = false;
    d.set_controls(c);
    let t = (lit_at + 1) as f64 / 60.0;
    let p = d.direct(
        &locked(t, Section::Drop),
        &[ev(EventKind::SubReturn, 1.0, t)],
        t,
        1.0 / 60.0,
    );
    assert!(blinders(&p).iter().all(|x| *x == 0.0));
}

// ---------------------------------------------------------------------------------------- Phase 15B

/// A bassy two-step groove with a bar of snare 8ths every fourth bar (a fill).
fn fill_events(k: u64) -> Vec<(EventKind, f32)> {
    let slot = k % 16;
    if (k / 16) % 4 == 3 {
        return if slot % 2 == 0 {
            vec![(EventKind::Snare, 0.9)]
        } else {
            Vec::new()
        };
    }
    match slot {
        0 | 10 => vec![(EventKind::Kick, 0.9)],
        4 | 12 => vec![(EventKind::Snare, 0.9)],
        _ => Vec::new(),
    }
}

/// `locked`, with the bass up.
fn bassy(t: f64) -> MusicState {
    let mut s = locked(t, Section::Drop);
    s.bands[Band::Sub as usize] = env(0.8);
    s.bands[Band::Bass as usize] = env(0.8);
    s.flow = env(0.2);
    s
}

/// The blinders' light (Σ intensity × luminance).
fn blinder_light(p: &SceneParams) -> f32 {
    p.rig.fixtures[..usize::from(p.rig.count)]
        .iter()
        .filter(|f| f.kind == osc_core::rig::FixtureKind::Blinder)
        .map(|f| f.intensity * flash::lamp_luma(f.color))
        .sum()
}

/// Did `x` rise 10 % above its lowest value since the last rise?
fn rose(low: &mut f32, x: f32) -> bool {
    let up = x > *low * 1.1001 + 2e-3;
    *low = if up { x } else { low.min(x) };
    up
}

/// Phase 15B: a fill runs the lamps in quick succession and a groove swings them with the drums, on the
/// hits and the grid, while the total light flashes at most twice a second.
#[test]
fn blinders_run_on_fills_and_play_along_with_the_groove() {
    let mut d = Director::new(&stage_config());
    let (mut next_k, mut low, mut prev) = (0u64, 0.0f32, vec![0.0f32; 4]);
    // Per bar: steps, and the lamps they lit.
    let mut bars = vec![(0usize, [false; 4]); 24];
    let mut flashes: Vec<f64> = Vec::new();
    for i in 0..(24.0 * 16.0 * SIXTEENTH * 60.0) as usize {
        let t = i as f64 / 60.0;
        let mut events = Vec::new();
        while next_k as f64 * SIXTEENTH <= t {
            let at = next_k as f64 * SIXTEENTH;
            events.extend(fill_events(next_k).iter().map(|e| ev(e.0, e.1, at)));
            next_k += 1;
        }
        let p = d.direct(&bassy(t), &events, t, 1.0 / 60.0);
        let now = blinders(&p);
        let bar = &mut bars[((t / (16.0 * SIXTEENTH)) as usize).min(23)];
        let up: Vec<usize> = (0..4).filter(|&k| now[k] > prev[k] + 0.3).collect();
        if !up.is_empty() {
            bar.0 += 1;
            up.iter().for_each(|&k| bar.1[k] = true);
            let off = (t / (2.0 * SIXTEENTH)).fract() * 2.0 * SIXTEENTH;
            assert!(
                off < 0.025 || !events.is_empty(),
                "a step off the hits and grid at {t}"
            );
        }
        if rose(&mut low, blinder_light(&p)) {
            flashes.push(t);
        }
        prev = now;
    }
    // The fills (from the second on, when the usual density is known): 8ths at 174 BPM are 5.8 a second.
    for b in [7, 11, 15, 19] {
        assert!(
            bars[b].0 >= 5 && bars[b].1 == [true; 4],
            "bar {b}: {bars:?}"
        );
    }
    let played = (4..24).filter(|&b| bars[b].0 >= 2).count();
    assert!(
        (8..=18).contains(&played),
        "grooves play and rest: {bars:?}"
    );
    for f in &flashes {
        let n = flashes
            .iter()
            .filter(|o| (*f..*f + 1.0).contains(*o))
            .count();
        assert!(n <= 2, "{n} blinder flashes in a second");
    }
}

/// Phase 15B: hits on every frame, drops, seeks, resets, config reloads and any frame rate: the blinders'
/// total light and the strobe together never flash more than `max_per_second` times in a second, and
/// neither does any lamp. Strobe off darkens them all on that frame.
#[test]
fn no_music_can_make_the_blinders_break_the_flash_limits() {
    let cfg = stage_config();
    let max = cfg.flash.max_per_second as usize;
    let (mut steps, mut alls) = (0, 0);
    for seed in 1..=8u64 {
        let mut rng = Rng(seed * 0x9E37);
        let mut d = Director::new(&cfg);
        let (mut now, mut t, mut dt) = (0.0f64, 0.0f64, 1.0 / 60.0);
        let (mut low, mut strobe_low, mut lamp_low) = (0.0, 0.0, [0.0f32; 4]);
        let mut flashes: Vec<f64> = Vec::new();
        let mut lamps: [Vec<f64>; 4] = Default::default();
        let mut mode = 0;
        for i in 0..9000 {
            if i % 150 == 0 {
                dt = 1.0 / (30.0 + 210.0 * f64::from(rng.f()));
                mode = rng.next() % 4;
            }
            now += dt;
            t += dt;
            match rng.next() % 1500 {
                0 => t = f64::from(rng.f()) * 300.0,
                1 => d.reset(),
                2..=8 => d.set_config(&cfg),
                _ => {}
            }
            let p = match mode {
                0 => 1.0,
                1 => 0.02,
                _ => 0.12,
            };
            let mut events = Vec::new();
            for kind in [
                EventKind::Kick,
                EventKind::Snare,
                EventKind::Hat,
                EventKind::Onset,
                EventKind::PatternHit { stream: 1 },
            ] {
                if rng.f() < p {
                    events.push(ev(kind, rng.f(), t));
                }
            }
            if rng.f() < 0.004 {
                events.push(ev(EventKind::DropStart, 1.0, t));
                events.push(ev(EventKind::SubReturn, 1.0, t));
            }
            let off = rng.f() < 0.002;
            let mut c = d.controls();
            c.strobe_enabled = !off;
            d.set_controls(c);
            let s = d.direct(&bassy(t), &events, t, dt as f32);
            let now_lit = blinders(&s);
            if off {
                assert!(now_lit.iter().all(|x| *x == 0.0), "lit with strobe off");
            }
            if rose(&mut low, blinder_light(&s)) {
                flashes.push(now);
                alls += usize::from(now_lit.iter().all(|x| *x > 0.5));
            }
            if rose(&mut strobe_low, s.strobe.level) {
                flashes.push(now);
            }
            for k in 0..4 {
                if rose(&mut lamp_low[k], now_lit[k]) {
                    lamps[k].push(now);
                    steps += 1;
                }
            }
            for list in lamps.iter().chain([&flashes]) {
                let n = list
                    .iter()
                    .rev()
                    .take_while(|&&f| f > now - 1.0 + 1e-9)
                    .count();
                assert!(n <= max, "seed {seed} frame {i}: {n} in a second");
            }
        }
    }
    assert!(
        steps > 1000 && alls > 20,
        "{steps} steps, {alls} all-lamp hits"
    );
}
