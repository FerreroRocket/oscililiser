use super::*;
use osc_core::music::NUM_BANDS;
use osc_core::scape::MAX_SCAPE_POINTS;

/// A loud, harsh, busy (or soft and flowing) passage at 150 bpm.
fn music(t: f64, harsh: bool) -> MusicState {
    let beat = t * 2.5;
    let mut s = MusicState {
        time: t,
        tempo_bpm: 150.0,
        tempo_conf: 0.9,
        beat_phase: fract(beat),
        bar_phase: fract(beat / 4.0),
        sub_pitch_hz: 55.0,
        sub_pitch_conf: 0.8,
        section: Section::Groove,
        section_time: t as f32,
        loudness_lufs: if harsh { -5.0 } else { -14.0 },
        ..MusicState::default()
    };
    let hit = (-6.0 * fract(beat)).exp();
    for b in &mut s.bands {
        (b.fast, b.slow) = (0.4 + 0.5 * hit, if harsh { 0.75 } else { 0.5 });
    }
    s.loudness.fast = 0.8;
    s.onsets.kick = hit;
    s.flow.slow = if harsh { 0.25 } else { 0.62 };
    s.harshness.slow = if harsh { 0.65 } else { 0.2 };
    s.jitter.slow = if harsh { 0.6 } else { 0.2 };
    s
}

fn event(kind: EventKind, time: f64) -> Event {
    Event {
        kind,
        strength: 1.0,
        time,
    }
}

/// Run the scape for `secs` at `fps`; `each` sees every resolved frame.
fn run(
    scape: &mut Scape,
    secs: f64,
    fps: f64,
    harsh: bool,
    gate: impl Fn(f64, bool) -> ScapeGate,
    mut each: impl FnMut(f64, &Scape, &ScapeState),
) {
    let voices = VoiceFrame::default();
    let colors = SceneColors::default();
    let mut last = -1.0f64;
    for n in 0..(secs * fps) as usize {
        let t = n as f64 / fps;
        let state = music(t, harsh);
        let mut events = Vec::new();
        for (kind, period, at) in [
            (EventKind::Kick, 0.4, 0.0),
            (EventKind::Snare, 0.8, 0.4),
            (EventKind::Hat, 0.2, 0.1),
            (EventKind::Motif { id: 3 }, 1.6, 0.9),
            (EventKind::SweepStart { rising: true }, 3.2, 1.3),
            (EventKind::SweepEnd, 3.2, 1.9),
            (EventKind::DropStart, 6.4, 3.0),
        ] {
            let k = ((t - at) / period).floor();
            let due = at + k * period;
            if k >= 0.0 && due > last {
                events.push(event(kind, due));
            }
        }
        last = t;
        let mut out = scape.update(&ScapeInput {
            time: t,
            dt: (1.0 / fps) as f32,
            state: &state,
            events: &events,
            voices: &voices,
            colors: &colors,
            master: 1.0,
        });
        let wants = scape.strike_request().is_some();
        scape.resolve(&mut out, gate(t, wants));
        each(t, scape, &out);
    }
}

fn open(_: f64, wants: bool) -> ScapeGate {
    ScapeGate {
        enabled: true,
        granted: wants,
        ceiling: 0.85,
    }
}

fn refused(_: f64, _: bool) -> ScapeGate {
    ScapeGate {
        enabled: true,
        granted: false,
        ceiling: 0.85,
    }
}

fn check(out: &ScapeState) {
    let mut points = 0;
    for s in &out.strokes {
        points += s.points.len();
        assert!(s.points.len() >= 2);
        assert!(
            s.points
                .iter()
                .flatten()
                .all(|x| x.is_finite() && x.abs() < 100.0)
        );
        assert!(s.color.iter().flatten().all(|x| x.is_finite() && *x >= 0.0));
        assert!(s.energy.is_finite() && s.energy >= 0.0 && s.width > 0.0);
    }
    assert!(points <= MAX_SCAPE_POINTS, "{points} points");
    for g in &out.glows {
        assert!(g.position.iter().chain(&g.color).all(|x| x.is_finite()) && g.radius > 0.0);
    }
}

/// Total light of the lightning: energy × peak colour × points.
fn lightning_light(s: &Scape, out: &ScapeState) -> f32 {
    let strokes = out.strokes[s.mark.0..].iter().map(|k| {
        let c = k.color.iter().flatten().fold(0.0f32, |m, &x| m.max(x));
        k.energy * c * k.points.len() as f32
    });
    let glows = out.glows[s.mark.1..]
        .iter()
        .map(|g| 300.0 * (g.color[0] + g.color[1] + g.color[2]));
    strokes.chain(glows).sum()
}

#[test]
fn stays_finite_and_within_the_point_budget() {
    for harsh in [true, false] {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        let mut most = 0;
        run(&mut s, 8.0, 60.0, harsh, open, |_, _, out| {
            check(out);
            most = most.max(out.strokes.iter().map(|k| k.points.len()).sum::<usize>());
        });
        println!("harsh {harsh}: at most {most} points");
        assert!(most > 4000);
    }
}

#[test]
fn deterministic() {
    let go = || {
        let mut s = Scape::new(&ScapeConfig::default(), 1.6);
        let mut last = ScapeState::default();
        run(&mut s, 4.0, 60.0, true, open, |_, _, o| last = o.clone());
        last
    };
    assert_eq!(go(), go());
}

#[test]
fn hostile_input_stays_finite() {
    let bad = [f32::NAN, f32::INFINITY, -1e30, 1e30, 0.0];
    let mut s = Scape::new(&ScapeConfig::default(), f32::NAN);
    let mut voices = VoiceFrame {
        valid: true,
        ..VoiceFrame::default()
    };
    for n in 0..200usize {
        let x = bad[n % bad.len()];
        let y = bad[(n / 5) % bad.len()];
        for i in 0..NUM_VOICES {
            let v = &mut voices.voices[i];
            (v.level, v.presence, v.onset) = (x, y, x);
            (v.pitch_hz, v.pitch_conf, v.brightness) = (y, x, y);
            voices.rate[i] = x;
            voices.left[i][n] = x;
            voices.right[i][n / 2] = y;
        }
        voices.harmony = x;
        let mut colors = SceneColors::default();
        colors.elements[n % osc_core::ElementSlot::COUNT] = [x, y, x];
        // The Director sanitises MusicState, but huge numbers get through.
        let mut state = music(n as f64 / 60.0, n % 2 == 0);
        state.tempo_bpm = if n % 3 == 0 { 1e30 } else { 0.0 };
        state.bands[n % NUM_BANDS].fast = 1e30;
        let mut out = s.update(&ScapeInput {
            time: f64::from(x),
            dt: y,
            state: &state,
            events: &[Event {
                kind: EventKind::DropStart,
                strength: x,
                time: f64::from(x),
            }],
            voices: &voices,
            colors: &colors,
            master: x,
        });
        s.resolve(
            &mut out,
            ScapeGate {
                enabled: true,
                granted: true,
                ceiling: x,
            },
        );
        check(&out);
    }
}

/// Rule 6: without a permit the lightning's light never jumps, whatever the music does.
#[test]
fn no_sudden_lightning_without_a_permit() {
    for edge in [false, true] {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        s.set_edge(edge);
        let mut before = [0.0f32; ARCS];
        let mut most = 0.0f32;
        run(&mut s, 12.0, 60.0, true, refused, |t, s, _| {
            assert_eq!(s.strike.level, 0.0, "a strike without a permit at {t}");
            for (a, b) in s.arcs.iter().zip(&mut before) {
                // From dark to full takes at least 250 ms.
                assert!(a.level - *b <= 1.0 / 60.0 / 0.25 + 1e-4, "jump at {t}");
                *b = a.level;
                most = most.max(a.level);
            }
        });
        assert!(most > 0.3, "the arcs do crawl ({most})");
    }
}

/// A strike comes up only in a granted frame, and only ever fades after it.
#[test]
fn strikes_need_a_grant_and_then_only_fade() {
    for edge in [false, true] {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        s.set_edge(edge);
        let granted = std::cell::Cell::new(false);
        let last = std::cell::Cell::new(-9.0);
        let gate = |t: f64, wants: bool| {
            let ok = wants && t - last.get() > 0.5;
            if ok {
                last.set(t);
            }
            granted.set(ok);
            ScapeGate {
                enabled: true,
                granted: ok,
                ceiling: 0.6,
            }
        };
        let mut before = 0.0;
        let (mut strikes, mut brightest, mut crawl) = (0, 0.0f32, 0.0f32);
        run(&mut s, 12.0, 60.0, true, gate, |_, s, out| {
            if granted.get() {
                strikes += 1;
            } else {
                assert!(s.strike.level <= before, "rose without a grant");
            }
            assert!(s.strike.level <= 0.6, "over the ceiling");
            before = s.strike.level;
            let l = lightning_light(s, out);
            if s.strike.level > 0.3 {
                brightest = brightest.max(l);
            } else if s.strike.level == 0.0 {
                crawl = crawl.max(l);
            }
        });
        assert!(strikes >= 4, "{strikes} strikes");
        assert!(
            brightest > 2.0 * crawl,
            "a strike shows: {brightest} vs {crawl}"
        );
    }
}

/// Rule 6: the orbs flash on the beat, but only in a granted frame, and then only fade.
#[test]
fn orbs_flash_on_the_beat_only_with_a_grant() {
    let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
    run(&mut s, 8.0, 60.0, true, refused, |t, s, _| {
        assert_eq!(s.flash, 0.0, "a flash without a permit at {t}");
    });
    let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
    let (mut before, mut ups) = (0.0, 0);
    let granted = std::cell::Cell::new(false);
    let gate = |_: f64, wants: bool| {
        granted.set(wants);
        ScapeGate {
            enabled: true,
            granted: wants,
            ceiling: 0.6,
        }
    };
    run(&mut s, 8.0, 60.0, true, gate, |t, s, _| {
        if s.flash > before {
            assert!(granted.get(), "rose without a grant at {t}");
            ups += 1;
        }
        assert!(s.flash <= 0.6);
        before = s.flash;
    });
    assert!(ups >= 6, "{ups} flashes");
}

/// A budget of two onsets a second, one of them taken by the drop's strobe: the drop still gets its strike.
#[test]
fn beat_flashes_leave_the_drop_its_strike() {
    let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
    let onsets = std::cell::RefCell::new(Vec::<f64>::new());
    let gate = |t: f64, wants: bool| {
        let mut o = onsets.borrow_mut();
        // `run` drops at 3.0 and 9.4 s.
        if [3.0, 9.4].iter().any(|d| (t - d).abs() < 1.0 / 120.0) {
            o.push(t);
        }
        let ok = wants && o.iter().filter(|x| t - **x < 1.0).count() < 2;
        if ok {
            o.push(t);
        }
        ScapeGate {
            enabled: true,
            granted: ok,
            ceiling: 0.85,
        }
    };
    let mut hit = [false; 2];
    run(&mut s, 11.0, 60.0, true, gate, |t, s, _| {
        for (h, d) in hit.iter_mut().zip([3.0, 9.4]) {
            *h |= (d..d + 0.85).contains(&t) && s.strike.level > 0.6;
        }
    });
    assert_eq!(hit, [true; 2]);
}

/// The figures change with the beat, in size and in shape.
#[test]
fn orbs_change_on_the_beat() {
    let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
    let (mut least, mut most, mut throws) = (f32::MAX, 0.0f32, 0);
    run(&mut s, 8.0, 60.0, true, open, |t, s, _| {
        if t > 2.0 {
            let o = &s.orbs[KICK];
            (least, most) = (least.min(o.radius), most.max(o.radius));
            throws = o.throws;
        }
    });
    assert!(most > 1.4 * least, "{least}..{most}");
    assert!(throws >= 15, "{throws}");
}

/// Strobe off: a strike under way goes dark at once.
#[test]
fn strobe_off_kills_strikes_at_once() {
    for edge in [false, true] {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        s.set_edge(edge);
        let gate = |t: f64, wants: bool| ScapeGate {
            enabled: t < 3.05,
            granted: wants && t < 3.05,
            ceiling: 0.85,
        };
        let mut struck = false;
        run(&mut s, 5.0, 60.0, true, gate, |t, s, _| {
            struck |= t < 3.05 && s.strike.level > 0.3;
            assert!(t < 3.05 || (s.strike.level == 0.0 && s.flash == 0.0));
        });
        assert!(struck);
    }
}

/// The dance is the same at any frame rate.
#[test]
fn frame_rate_independent() {
    let at = |fps: f64| {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        run(&mut s, 6.0, fps, true, open, |_, _, _| {});
        s.orbs.iter().map(Orb::at).collect::<Vec<_>>()
    };
    let base = at(60.0);
    for fps in [30.0, 144.0] {
        for (a, b) in base.iter().zip(at(fps)) {
            assert!(len(sub(*a, b)) < 0.25, "{fps} fps: {a:?} vs {b:?}");
        }
    }
}

/// Every knob at 0 (and at its top) is safe, and does what it says.
#[test]
fn knobs_work() {
    let light = |set: &dyn Fn(&mut ScapeConfig), harsh: bool| {
        let mut c = ScapeConfig::default();
        set(&mut c);
        let mut s = Scape::new(&c, 16.0 / 9.0);
        let (mut sum, mut arcs) = (0.0, 0.0);
        let mut travel = 0.0;
        let mut p = s.orbs[LEAD].at();
        run(&mut s, 6.0, 60.0, harsh, open, |_, s, out| {
            check(out);
            sum += out
                .strokes
                .iter()
                .map(|k| k.energy * k.points.len() as f32)
                .sum::<f32>();
            arcs += lightning_light(s, out);
            travel += len(sub(s.orbs[LEAD].at(), p));
            p = s.orbs[LEAD].at();
        });
        (sum, arcs, travel, s.orbs[BASS].radius)
    };
    let base = light(&|_| {}, true);
    let soft = light(&|_| {}, false);
    assert_eq!(light(&|c| c.brightness = 0.0, true).0, 0.0);
    assert!(light(&|c| c.brightness = 0.5, true).0 < 0.7 * base.0);
    assert!(light(&|c| c.orb_size = 0.0, true).3 < 0.5 * base.3);
    assert!(light(&|c| c.motion = 0.0, true).2 < 0.6 * base.2);
    assert_eq!(light(&|c| c.lightning = 0.0, true).1, 0.0);
    assert!(light(&|c| c.softness = 0.0, false).0 < 0.97 * soft.0);
    assert!(light(&|c| c.landscape = 0.0, true).0 < 0.95 * base.0);
    let top = |c: &mut ScapeConfig| {
        *c = ScapeConfig {
            brightness: 1.5,
            orb_size: 1.5,
            motion: 1.5,
            lightning: 1.5,
            softness: 1.5,
            landscape: 1.5,
        };
    };
    assert!(light(&top, true).0 > base.0);
}

/// Harsh music has lightning and no strands; soft music the other way round.
#[test]
fn harsh_and_soft_differ() {
    let at = |harsh| {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        run(&mut s, 9.0, 60.0, harsh, refused, |_, _, _| {});
        let arcs: f32 = s.arcs.iter().map(|a| a.level).sum();
        let strands: f32 = s.strands.iter().map(|a| a.level).sum();
        (s.softness(), arcs, strands)
    };
    let (hard, soft) = (at(true), at(false));
    assert!(hard.0 < 0.2 && soft.0 > 0.8, "{hard:?} {soft:?}");
    assert!(hard.1 > 0.4 && soft.1 < 0.05, "{hard:?} {soft:?}");
    assert!(soft.2 > 0.5 && soft.2 > 3.0 * hard.2, "{hard:?} {soft:?}");
}

/// Real voices take over from the stand-in: only the orb whose voice sounds blooms.
#[test]
fn valid_voices_drive_the_orbs() {
    let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
    let mut f = VoiceFrame {
        valid: true,
        ..VoiceFrame::default()
    };
    let v = &mut f.voices[VOCAL];
    (v.level, v.presence, v.pitch_hz, v.pitch_conf) = (0.9, 1.0, 220.0, 0.9);
    f.rate[VOCAL] = 12_000.0;
    for n in 0..osc_core::VOICE_WAVE_LEN {
        let x = (n as f32 / 12_000.0 * 220.0 * TAU).sin();
        (f.left[VOCAL][n], f.right[VOCAL][n]) = (x, x);
    }
    let state = music(0.0, true);
    for n in 0..120 {
        let _ = s.update(&ScapeInput {
            time: f64::from(n) / 60.0,
            dt: 1.0 / 60.0,
            state: &state,
            events: &[],
            voices: &f,
            colors: &SceneColors::default(),
            master: 1.0,
        });
    }
    assert!(s.orbs[VOCAL].open > 0.8);
    for i in (0..NUM_VOICES).filter(|&i| i != VOCAL) {
        assert!(s.orbs[i].open < 0.05 && s.orbs[i].light() < 0.4 * s.orbs[VOCAL].light());
    }
    // The wave is triggered: it starts at a rising zero crossing and stands still.
    let m = s.orbs[VOCAL].shape.m;
    assert!(m[0].abs() < 0.15 && m[8] > m[0], "{:?}", &m[..9]);
}

#[test]
fn palettes_keep_their_family() {
    use osc_core::PaletteColors;
    let hues = |beam: [f32; 3], tint: [f32; 3], accent: [f32; 3]| {
        let p = PaletteColors {
            beam,
            flash_tint: tint,
            accent,
            ..PaletteColors::default()
        };
        Colors::new(&SceneColors::from_palette(&p)).voice
    };
    let which = |c: [f32; 3]| (0..3).max_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap();
    // Green: a colourful scene, every primary leads somewhere.
    let green = hues([0.25, 1.0, 0.35], [0.55, 0.85, 1.0], [0.8, 1.0, 0.4]);
    for k in 0..3 {
        assert!(green.iter().any(|&c| which(c) == k), "{green:?}");
    }
    // Amber: red ≥ green ≥ blue throughout.
    let amber = hues([1.0, 0.55, 0.08], [1.0, 0.85, 0.55], [1.0, 0.3, 0.05]);
    assert!(
        amber.iter().all(|c| c[0] >= c[1] && c[1] >= c[2]),
        "{amber:?}"
    );
    // Mono: cool whites.
    let mono = hues([0.9, 0.95, 1.0], [0.7, 0.8, 1.0], [1.0, 1.0, 1.0]);
    assert!(mono.iter().all(|c| c[2] >= c[0]), "{mono:?}");
}

#[test]
fn a_preset_element_colours_its_orb() {
    let mut sc = SceneColors::default();
    sc.elements[osc_core::ElementSlot::SpotBeam as usize] = [0.0, 0.2, 1.0];
    assert_eq!(Colors::new(&sc).voice[VOCAL], [0.0, 0.2, 1.0]);
}

/// Speed of one frame's geometry (prints; run with --release --nocapture).
#[test]
fn frame_cost() {
    for harsh in [true, false] {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        let t0 = std::time::Instant::now();
        run(&mut s, 10.0, 60.0, harsh, open, |_, _, _| {});
        println!(
            "harsh {harsh}: {:.3} ms/frame",
            t0.elapsed().as_secs_f64() * 1000.0 / 600.0
        );
    }
}

/// The tightest pair on screen: distance between two orbs / the sum of their sizes.
fn tightest(s: &Scape) -> f32 {
    let cam = dance::camera(fract(s.time * 0.02), 1.0, s.aspect);
    let seen = |o: &Orb| {
        let p = o.at();
        let d = p[2] - cam.position[2];
        [p[0] / d, (p[1] - 0.4) / d, o.radius / d]
    };
    let mut least = f32::MAX;
    for (i, a) in s.orbs.iter().enumerate() {
        for b in &s.orbs[i + 1..] {
            let (a, b) = (seen(a), seen(b));
            least = least.min((a[0] - b[0]).hypot(a[1] - b[1]) / (a[2] + b[2]));
        }
    }
    least
}

#[test]
fn settled_orbs_do_not_cover_each_other() {
    for harsh in [true, false] {
        let mut s = Scape::new(&ScapeConfig::default(), 16.0 / 9.0);
        let (mut frames, mut covered, mut least) = (0, 0, f32::MAX);
        run(&mut s, 60.0, 60.0, harsh, open, |t, s, _| {
            if t > 2.0 && s.gather < 0.05 && s.burst < 0.05 && s.formation_age > 1.5 {
                let k = tightest(s);
                frames += 1;
                covered += usize::from(k < 0.95);
                least = least.min(k);
            }
        });
        println!("harsh {harsh}: {covered} of {frames} frames, tightest {least:.2}");
        assert!(frames > 600 && covered * 50 < frames);
        assert!(least > 0.8);
    }
}

#[test]
fn edge_mode_stays_in_the_band() {
    for aspect in [16.0 / 9.0, 21.0 / 9.0, 9.0 / 16.0] {
        for harsh in [true, false] {
            let mut s = Scape::new(&ScapeConfig::default(), aspect);
            s.set_edge(true);
            let half = 0.5 * osc_core::rig::SCREEN_HEIGHT;
            run(&mut s, 12.0, 60.0, harsh, open, |t, _, out| {
                check(out);
                let points = out.strokes.iter().flat_map(|k| &k.points);
                for p in points.chain(out.glows.iter().map(|g| &g.position)) {
                    let e = (p[0].abs() / (half * aspect)).max(p[1].abs() / half);
                    assert!((0.82..1.06).contains(&e), "{e} at {t}");
                }
            });
        }
    }
}

#[test]
fn edge_mode_can_be_left_again() {
    let config = ScapeConfig::default();
    let (mut a, mut b) = (Scape::new(&config, 1.6), Scape::new(&config, 1.6));
    let (mut x, mut y) = (Vec::new(), Vec::new());
    run(&mut a, 2.0, 60.0, true, open, |_, _, out| {
        x.push(out.clone())
    });
    b.set_edge(true);
    b.set_edge(false);
    run(&mut b, 2.0, 60.0, true, open, |_, _, out| {
        y.push(out.clone())
    });
    assert!(x == y);
}
