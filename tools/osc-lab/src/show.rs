//! `osc-lab show` (Phase 14B): run Analyzer → Director event stream → Desk over the reference tracks and
//! measure how alive the light show is.
//!
//! Per track (`target/lab/show/summary.md` + `<track>/drop.png`):
//! - **variance**: per-fixture σ of the dimmer and of the aim (radians, from the direction vector) over time;
//! - **correlation** of group dimmers and motion with the features that drive them;
//! - **repetition score**: mean cosine similarity of consecutive 16-bar windows' look + fixture-state
//!   descriptors, mean-centred over the track (1 = identical windows, 0 = unrelated; lower = more varied);
//! - **static fraction**: frames where no light changed at all (overall, and outside breakdowns);
//! - **looks** used per track.
//!
//! Phase 14E (density, contrast, colour):
//! - **lit fixtures per section**: mean count of fixtures with `intensity × master ≥ LIT` per analyser section;
//! - **drop contrast**: the rig's light (Σ intensity × luma(colour) × kind weight, a proxy for what the stage
//!   pass draws) in the 2 s after each drop the analyser reports (DropStart / SubReturn) / in the half bar
//!   before it; and drop frames' light / track mean;
//! - **colour diversity**: distinct hues (30° bins, saturation ≥ 0.25, lit ≥ 0.5 s) per 16-bar window, and
//!   the intensity-weighted mean HSV saturation of lit fixtures;
//! - **activity**: mean Σ intensity × (1 + angular speed in rad/s); the summary prints Halcyon / dnb.
//!
//! Phase 14D: the desk is the Director's own (`SceneParams::rig`, `Director::desk_status`), so events
//! reach it the way the Director schedules them: at their `time` on the frame clock, never earlier.

use crate::{annotation::Annotation, wav};
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::rig::{FixtureKind, MAX_LASER_RAYS, RigState, Vec3, laser_rays};
use osc_core::{Band, Config, Event, MusicState, Section};
use osc_director::Director;
use osc_show::{Group, build_layout};
use plotters::prelude::*;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const ASPECT: f32 = 16.0 / 9.0;
/// A fixture counts as lit from this dimmer (× master) up.
const LIT: f32 = 0.05;
/// Phase 14F: a fixture counts as lit above this (× master) for lit counts and duty cycles.
const LIT_F: f32 = 0.1;

/// One frame's record.
struct Frame {
    t: f64,
    rig: RigState,
    look: Vec<f32>,
    bar: i64,
    section: Section,
    mids: f32,
    bass: f32,
    pad: f32,
    loud: f32,
    harsh: f32,
    /// The analyser's section (what the music is doing).
    music: Section,
    /// Phase 14G: the desk's bar position and beat lock.
    bar_pos: f64,
    locked: bool,
    /// Phase 14G: an event became due (reached the desk) this frame.
    hit: bool,
    /// The FlashLimiter's strobe level.
    strobe: f32,
}

/// Per-track metrics.
struct Metrics {
    name: String,
    seconds: f64,
    sigma_dim: f64,
    sigma_aim: f64,
    min_sigma_aim: f64,
    r_heads_mids: f64,
    r_floor_bass: f64,
    r_wash_pad: f64,
    r_motion_loud: f64,
    r_spread_harsh: f64,
    repetition: f64,
    static_all: f64,
    static_outside_bd: f64,
    looks_used: u32,
    distinct_looks: usize,
    /// Mean lit fixtures per analyser section (index = `Section as usize`); NaN when the section never occurs.
    lit_per_section: [f64; 6],
    lit_mean: f64,
    /// Light in the 2 s after a drop / light in the half bar before it (mean over drops; NaN without drops).
    drop_contrast: f64,
    /// Mean light of drop frames / mean light of the track.
    drop_vs_mean: f64,
    /// Distinct lit hues per 16-bar window (mean).
    hues_per_16: f64,
    /// Intensity-weighted mean HSV saturation of lit fixtures.
    saturation: f64,
    /// Mean Σ intensity × (1 + angular speed, rad/s).
    activity: f64,
    /// Phase 14F: mean / p90 count of fixtures lit above [`LIT_F`] per analyser section.
    lit_f: [(f64, f64); 6],
    /// Phase 14F: (mean, max) duty cycle over the fixtures (share of frames each is lit above [`LIT_F`]),
    /// and the mean per kind (heads, lasers, washes).
    duty: (f64, f64, [f64; 3]),
    /// Phase 14F: high-frequency (> ~4 Hz) angular velocity of the aims, rad/s: (median, RMS) over all
    /// fixture-frames, and the share of fixture-frames where it exceeds 0.1 rad/s (moves and wobble).
    wobble: (f64, f64, f64),
    /// Phase 14F: mean correlation of angular speed between fixtures of the same group.
    coordination: f64,
    /// Phase 14F: share of 2-bar windows in which nothing changed at all.
    frozen_2bar: f64,
    /// Phase 14F: share of laser beam moves that are converge / separate / split / chase (NaN if the desk
    /// doesn't report them).
    beam_share: f64,
    /// Phase 14F: laser beam moves per bar.
    beam_moves_per_bar: f64,
    /// Phase 14G: share of head move starts within 15 ms of a grid point (8th) or a hit, while locked;
    /// and the same over the whole track (unlocked: hits only).
    on_grid: (f64, f64),
    /// Phase 14G: share of lit-head time with angular speed < 0.05 rad/s.
    hold_still: f64,
    /// Phase 14G: share of dimmer rises (≥ 0.2 in a frame) within one frame of an event.
    hit_sync: f64,
    /// Phase 14G: head move starts per head per bar.
    head_moves_per_bar: f64,
    /// Phase 14G: blinder flash onsets per minute, and the most flash onsets (blinders + strobe) in any
    /// rolling second.
    blinders: (f64, usize),
    /// Phase 14G-1b: head duty (share of head-frames lit above `LIT_F`) per analyser section.
    head_duty: [f64; 6],
    /// Phase 14G-1b: share of head moves whose mean dimmer × master during the move is > 0.3.
    lit_moves: f64,
}

fn run_track(config: &Config, path: &Path, fps: f64, out: &Path) -> Result<Metrics> {
    let audio = wav::read(path)?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut analyzer = Analyzer::new(audio.sample_rate, config);
    let hop = analyzer.hop_size();
    // Classic has no rig: measure the default style's desk instead.
    let mut cfg = config.clone();
    if cfg.show.style == osc_core::rig::ShowStyle::Classic {
        cfg.show.style = osc_core::rig::ShowStyle::Stage;
    }
    let mut director = Director::new(&cfg);
    director.set_view(ASPECT, false);
    let groups: Vec<Group> = build_layout(&config.show.rig, ASPECT)
        .iter()
        .map(|s| s.group)
        .collect();

    let mut blocks = audio.samples.chunks(2 * hop);
    let mut state = MusicState::default();
    let mut fresh: Vec<Event> = Vec::new();
    let mut frames = Vec::new();
    let dur = audio.duration();
    let n = (dur * fps) as u64;
    let mut done = false;
    let mut look_log = String::from("time,bar,section,locked,look\n");
    // Drops as the analyser reports them (DropStart / SubReturn, 4 s debounce): what the show reacts to.
    let mut heard_drops: Vec<f64> = Vec::new();
    let mut last_used = 0;
    // Phase 14G: hit times (events that drive lights) not yet due, as the Director schedules them.
    let mut pending_hits: Vec<f64> = Vec::new();
    let mut hit_times: Vec<f64> = Vec::new();
    for i in 0..n {
        let t = i as f64 / fps;
        fresh.clear();
        while !done && state.time < t {
            match blocks.next() {
                Some(b) => {
                    let (s, ev) = analyzer.process(b);
                    state = s;
                    for e in &ev {
                        if matches!(
                            e.kind,
                            osc_core::EventKind::DropStart | osc_core::EventKind::SubReturn
                        ) && e.time.is_finite()
                            && heard_drops.last().is_none_or(|d| e.time - d > 4.0)
                        {
                            heard_drops.push(e.time);
                        }
                    }
                    fresh.extend(ev);
                }
                None => done = true,
            }
        }
        for e in &fresh {
            if is_hit(&e.kind) {
                pending_hits.push(if e.time.is_finite() { e.time } else { t });
            }
        }
        let before = pending_hits.len();
        pending_hits.retain(|&h| {
            if h <= t {
                // When it sounded, and the frame the desk saw it.
                hit_times.push(h.max(t - 1.0 / fps));
                hit_times.push(t);
                false
            } else {
                true
            }
        });
        let hit = pending_hits.len() < before;
        let scene = director.direct(&state, &fresh, t, (1.0 / fps) as f32);
        let rig = scene.rig;
        let st = director.desk_status();
        if st.looks_used != last_used {
            last_used = st.looks_used;
            let _ = writeln!(
                look_log,
                "{t:.2},{},{},{},{}",
                st.bar,
                st.section.name(),
                u8::from(st.locked),
                st.look.name()
            );
        }
        let b = |band: Band| &state.bands[band as usize];
        frames.push(Frame {
            t,
            rig,
            look: st.look.descriptor(),
            bar: st.bar,
            section: st.section,
            mids: (b(Band::LowMid).fast + b(Band::Mid).fast + b(Band::HighMid).fast) / 3.0,
            bass: (b(Band::Sub).fast + b(Band::Bass).fast) * 0.5,
            pad: (b(Band::LowMid).slow + b(Band::Mid).slow) * 0.5,
            loud: state.loudness.slow,
            harsh: state.harshness.slow,
            music: state.section,
            bar_pos: st.bar_pos,
            locked: st.locked,
            hit,
            strobe: scene.strobe.level,
        });
    }
    hit_times.sort_by(|a, b| a.total_cmp(b));
    let looks_used = director.desk_status().looks_used;
    let dir = out.join(&name);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("looks.csv"), look_log)?;

    // ---- drop schematic
    let ann = Annotation::find_for(path).and_then(|a| Annotation::load(&a).ok());
    let drops = heard_drops;
    let bpm = ann
        .as_ref()
        .and_then(|a| a.bpm)
        .filter(|b| *b > 30.0)
        .unwrap_or(state.tempo_bpm.clamp(60.0, 200.0));
    let drop_t = ann
        .as_ref()
        .and_then(|a| a.drops.first().copied())
        .or_else(|| {
            frames
                .iter()
                .find(|f| f.section == Section::Drop)
                .map(|f| f.t)
        })
        .unwrap_or(dur * 0.4);
    let start = ((drop_t + 1.0) * fps) as usize;
    let snaps: Vec<&Frame> = (0..6)
        .filter_map(|k| frames.get(start + k * (fps as usize / 2)))
        .collect();
    if !snaps.is_empty() {
        schematic(&dir.join("drop.png"), &name, &snaps)?;
    }

    let mut m = metrics(name, &frames, &groups, looks_used, dur);
    density_metrics(&mut m, &frames, &drops, f64::from(bpm), fps);
    motion_metrics(&mut m, &frames, &groups, fps);
    grid_metrics(&mut m, &frames, &hit_times, fps);
    let st = director.desk_status();
    let total: u32 = st.beam_moves.iter().sum();
    if total > 0 {
        let good: u32 = st.beam_moves[..4].iter().sum();
        m.beam_share = f64::from(good) / f64::from(total);
        m.beam_moves_per_bar = f64::from(total) / (st.bar.max(1) as f64);
    }
    Ok(m)
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

fn std(v: &[f64]) -> f64 {
    let m = mean(v);
    mean(&v.iter().map(|x| (x - m) * (x - m)).collect::<Vec<_>>()).sqrt()
}

fn corr(x: &[f64], y: &[f64]) -> f64 {
    let (mx, my) = (mean(x), mean(y));
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx) * (a - mx);
        syy += (b - my) * (b - my);
    }
    sxy / (sxx * syy).sqrt().max(1e-12)
}

/// Angle between two unit vectors, from the chord (precise for small angles, unlike `acos` of an f32 dot).
fn angle(a: Vec3, b: Vec3) -> f64 {
    let d: f64 = (0..3)
        .map(|i| (f64::from(a[i]) - f64::from(b[i])).powi(2))
        .sum::<f64>()
        .sqrt();
    2.0 * (d * 0.5).min(1.0).asin()
}

/// Moving average over `w` samples (centred).
fn smooth(v: &[f64], w: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(v.len());
    let mut acc = 0.0;
    let mut q = std::collections::VecDeque::new();
    for &x in v {
        acc += x;
        q.push_back(x);
        if q.len() > w {
            acc -= q.pop_front().unwrap_or(0.0);
        }
        out.push(acc / q.len() as f64);
    }
    out
}

fn group_mean(groups: &[Group], want: &[Group], pick: impl Fn(usize) -> f64) -> f64 {
    let v: Vec<f64> = groups
        .iter()
        .enumerate()
        .filter(|(_, g)| want.contains(g))
        .map(|(i, _)| pick(i))
        .collect();
    mean(&v)
}

fn metrics(name: String, frames: &[Frame], groups: &[Group], looks_used: u32, dur: f64) -> Metrics {
    let nfix = frames.first().map_or(0, |f| usize::from(f.rig.count));
    // variance per fixture
    let mut sd = Vec::new();
    let mut sa = Vec::new();
    for k in 0..nfix {
        let dims: Vec<f64> = frames
            .iter()
            .map(|f| f64::from(f.rig.fixtures[k].intensity))
            .collect();
        sd.push(std(&dims));
        let mut comp = 0.0;
        for c in 0..3 {
            let v: Vec<f64> = frames
                .iter()
                .map(|f| f64::from(f.rig.fixtures[k].direction[c]))
                .collect();
            comp += std(&v).powi(2);
        }
        sa.push(comp.sqrt());
    }
    // correlations
    let heads = [Group::Heads, Group::NearHeads];
    let washes = [Group::Washes, Group::Uplights];
    let series = |want: &[Group]| -> Vec<f64> {
        frames
            .iter()
            .map(|f| group_mean(groups, want, |i| f64::from(f.rig.fixtures[i].intensity)))
            .collect()
    };
    let feat = |g: &dyn Fn(&Frame) -> f32| -> Vec<f64> {
        frames.iter().map(|f| f64::from(g(f))).collect()
    };
    let w = 30; // 0.5 s at 60 fps
    let r_heads_mids = corr(&smooth(&series(&heads), w), &smooth(&feat(&|f| f.mids), w));
    let r_floor_bass = corr(
        &smooth(&series(&[Group::FloorLasers]), w),
        &smooth(&feat(&|f| f.bass), w),
    );
    let r_wash_pad = corr(&smooth(&series(&washes), w), &smooth(&feat(&|f| f.pad), w));
    let speed: Vec<f64> = frames
        .windows(2)
        .map(|p| {
            group_mean(groups, &heads, |i| {
                angle(
                    p[0].rig.fixtures[i].direction,
                    p[1].rig.fixtures[i].direction,
                )
            })
        })
        .collect();
    let loud: Vec<f64> = frames[1..].iter().map(|f| f64::from(f.loud)).collect();
    let r_motion_loud = corr(&smooth(&speed, 120), &loud);
    let spread: Vec<f64> = frames
        .iter()
        .map(|f| {
            group_mean(groups, &[Group::FloorLasers, Group::TrussLasers], |i| {
                f64::from(f.rig.fixtures[i].laser.spread)
            })
        })
        .collect();
    let r_spread_harsh = corr(&smooth(&spread, 120), &feat(&|f| f.harsh));

    // repetition: 16-bar windows
    let mut windows: Vec<(i64, Vec<f64>, usize)> = Vec::new();
    for f in frames {
        let wi = f.bar.div_euclid(16);
        let mut d: Vec<f64> = Vec::new();
        // look one-hot (from the code)
        d.extend(f.look.iter().map(|x| f64::from(*x)));
        for fx in &f.rig.fixtures[..nfix] {
            d.push(f64::from(fx.intensity));
            d.extend(fx.direction.iter().map(|x| f64::from(*x)));
            d.push(f64::from(fx.laser.count) / MAX_LASER_RAYS as f64);
            d.push(f64::from(fx.laser.spread));
        }
        match windows.last_mut() {
            Some((w, acc, n)) if *w == wi => {
                for (a, x) in acc.iter_mut().zip(&d) {
                    *a += x;
                }
                *n += 1;
            }
            _ => windows.push((wi, d, 1)),
        }
    }
    let descs: Vec<Vec<f64>> = windows
        .iter()
        .filter(|w| w.2 > 60)
        .map(|(_, a, n)| a.iter().map(|x| x / *n as f64).collect())
        .collect();
    let repetition = if descs.len() >= 2 {
        let dim = descs[0].len();
        let m: Vec<f64> = (0..dim)
            .map(|k| mean(&descs.iter().map(|d| d[k]).collect::<Vec<_>>()))
            .collect();
        let c: Vec<Vec<f64>> = descs
            .iter()
            .map(|d| d.iter().zip(&m).map(|(x, y)| x - y).collect())
            .collect();
        let cos = |a: &[f64], b: &[f64]| {
            let ab: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
            let aa: f64 = a.iter().map(|x| x * x).sum();
            let bb: f64 = b.iter().map(|x| x * x).sum();
            ab / (aa * bb).sqrt().max(1e-12)
        };
        mean(&c.windows(2).map(|p| cos(&p[0], &p[1])).collect::<Vec<_>>())
    } else {
        f64::NAN
    };

    // static frames
    let mut st_all = 0usize;
    let mut st_out = 0usize;
    let mut n_out = 0usize;
    for p in frames.windows(2) {
        let still = p[0].rig.fixtures[..nfix]
            .iter()
            .zip(&p[1].rig.fixtures[..nfix])
            .all(|(a, b)| {
                angle(a.direction, b.direction) < 1e-4
                    && (a.intensity - b.intensity).abs() < 1e-3
                    && a.laser.rotation == b.laser.rotation
                    && (a.laser.spread - b.laser.spread).abs() < 1e-4
            });
        st_all += usize::from(still);
        if p[1].section != Section::Breakdown {
            n_out += 1;
            st_out += usize::from(still);
        }
    }
    let mut distinct: Vec<Vec<u32>> = frames
        .iter()
        .map(|f| f.look.iter().map(|x| x.to_bits()).collect())
        .collect();
    distinct.sort();
    distinct.dedup();
    Metrics {
        name,
        seconds: dur,
        sigma_dim: mean(&sd),
        sigma_aim: mean(&sa),
        min_sigma_aim: sa.iter().copied().fold(f64::INFINITY, f64::min),
        r_heads_mids,
        r_floor_bass,
        r_wash_pad,
        r_motion_loud,
        r_spread_harsh,
        repetition,
        static_all: st_all as f64 / frames.len().max(2).saturating_sub(1) as f64,
        static_outside_bd: st_out as f64 / n_out.max(1) as f64,
        looks_used,
        distinct_looks: distinct.len(),
        lit_per_section: [f64::NAN; 6],
        lit_mean: f64::NAN,
        drop_contrast: f64::NAN,
        drop_vs_mean: f64::NAN,
        hues_per_16: f64::NAN,
        saturation: f64::NAN,
        activity: f64::NAN,
        lit_f: [(f64::NAN, f64::NAN); 6],
        duty: (f64::NAN, f64::NAN, [f64::NAN; 3]),
        wobble: (f64::NAN, f64::NAN, f64::NAN),
        coordination: f64::NAN,
        frozen_2bar: f64::NAN,
        beam_share: f64::NAN,
        beam_moves_per_bar: f64::NAN,
        on_grid: (f64::NAN, f64::NAN),
        hold_still: f64::NAN,
        hit_sync: f64::NAN,
        head_moves_per_bar: f64::NAN,
        blinders: (f64::NAN, 0),
        head_duty: [f64::NAN; 6],
        lit_moves: f64::NAN,
    }
}

fn luma(c: [f32; 3]) -> f64 {
    f64::from(0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2])
}

/// HSV hue (degrees) and saturation of a linear colour.
fn hue_sat(c: [f32; 3]) -> (f64, f64) {
    let (r, g, b) = (f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    if mx <= 1e-6 {
        return (0.0, 0.0);
    }
    let d = mx - mn;
    let s = d / mx;
    if d <= 1e-9 {
        return (0.0, s);
    }
    let h = if mx == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s)
}

/// The rig's light this frame: a proxy for what the stage pass draws (Σ dimmer × luma(colour) × master,
/// lasers weighted by √rays / 3, washes × 1.5 for their area).
fn light(rig: &RigState) -> f64 {
    let n = usize::from(rig.count);
    rig.fixtures[..n]
        .iter()
        .map(|f| {
            let w = match f.kind {
                FixtureKind::Laser => (f64::from(f.laser.count.max(1))).sqrt() / 3.0,
                FixtureKind::Wash => 1.5,
                _ => 1.0,
            };
            f64::from(f.intensity) * luma(f.color) * w
        })
        .sum::<f64>()
        * f64::from(rig.master)
}

fn lit_count(rig: &RigState) -> usize {
    rig.fixtures[..usize::from(rig.count)]
        .iter()
        .filter(|f| f.intensity * rig.master >= LIT)
        .count()
}

/// Phase 14E: density per section, drop contrast, colour diversity, activity.
fn density_metrics(m: &mut Metrics, frames: &[Frame], drops: &[f64], bpm: f64, fps: f64) {
    // lit per section
    let mut acc = [(0.0f64, 0usize); 6];
    for f in frames {
        let k = (f.music as usize).min(5);
        acc[k].0 += lit_count(&f.rig) as f64;
        acc[k].1 += 1;
    }
    for (o, (s, n)) in m.lit_per_section.iter_mut().zip(acc) {
        *o = if n > 0 { s / n as f64 } else { f64::NAN };
    }
    m.lit_mean = mean(
        &frames
            .iter()
            .map(|f| lit_count(&f.rig) as f64)
            .collect::<Vec<_>>(),
    );

    // drop contrast
    let lights: Vec<f64> = frames.iter().map(|f| light(&f.rig)).collect();
    let at = |t: f64| ((t * fps).round().max(0.0) as usize).min(lights.len());
    let half_bar = 2.0 * 60.0 / bpm;
    let ratios: Vec<f64> = drops
        .iter()
        .filter_map(|&d| {
            let pre = &lights[at(d - half_bar)..at(d)];
            let post = &lights[at(d)..at(d + 2.0)];
            (!pre.is_empty() && !post.is_empty()).then(|| mean(post) / mean(pre).max(1e-3))
        })
        .collect();
    m.drop_contrast = if ratios.is_empty() {
        f64::NAN
    } else {
        mean(&ratios)
    };
    let drop_l: Vec<f64> = frames
        .iter()
        .zip(&lights)
        .filter(|(f, _)| f.music == Section::Drop)
        .map(|(_, l)| *l)
        .collect();
    m.drop_vs_mean = if drop_l.is_empty() {
        f64::NAN
    } else {
        mean(&drop_l) / mean(&lights).max(1e-6)
    };

    // colour diversity
    let mut windows: Vec<(i64, [usize; 12])> = Vec::new();
    let (mut sat_sum, mut sat_w) = (0.0, 0.0);
    for f in frames {
        let wi = f.bar.div_euclid(16);
        if windows.last().is_none_or(|w| w.0 != wi) {
            windows.push((wi, [0; 12]));
        }
        let bins = &mut windows.last_mut().expect("pushed").1;
        let mut seen = [false; 12];
        for fx in &f.rig.fixtures[..usize::from(f.rig.count)] {
            let lvl = fx.intensity * f.rig.master;
            if lvl < LIT {
                continue;
            }
            let (h, s) = hue_sat(fx.color);
            sat_sum += s * f64::from(lvl);
            sat_w += f64::from(lvl);
            if s >= 0.25 {
                seen[((h / 30.0) as usize).min(11)] = true;
            }
        }
        for (b, s) in bins.iter_mut().zip(seen) {
            *b += usize::from(s);
        }
    }
    let need = (0.5 * fps) as usize;
    let per: Vec<f64> = windows
        .iter()
        .map(|w| w.1.iter().filter(|&&n| n >= need).count() as f64)
        .collect();
    m.hues_per_16 = mean(&per);
    m.saturation = sat_sum / sat_w.max(1e-9);

    // activity
    let act: Vec<f64> = frames
        .windows(2)
        .map(|p| {
            let n = usize::from(p[1].rig.count);
            p[1].rig.fixtures[..n]
                .iter()
                .zip(&p[0].rig.fixtures[..n])
                .map(|(b, a)| {
                    let w = angle(a.direction, b.direction) * fps;
                    f64::from(b.intensity * p[1].rig.master) * (1.0 + w)
                })
                .sum::<f64>()
        })
        .collect();
    m.activity = mean(&act);
}

fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Phase 14F: lit counts (mean, p90) per section, duty cycles, wobble, coordination, frozen 2-bar windows.
fn motion_metrics(m: &mut Metrics, frames: &[Frame], groups: &[Group], fps: f64) {
    let nfix = frames.first().map_or(0, |f| usize::from(f.rig.count));
    let lit = |f: &Frame, k: usize| f.rig.fixtures[k].intensity * f.rig.master > LIT_F;
    // lit per section
    let mut per: [Vec<f64>; 6] = Default::default();
    for f in frames {
        per[(f.music as usize).min(5)].push((0..nfix).filter(|&k| lit(f, k)).count() as f64);
    }
    for (o, v) in m.lit_f.iter_mut().zip(per.iter_mut()) {
        *o = if v.is_empty() {
            (f64::NAN, f64::NAN)
        } else {
            (mean(v), quantile(v, 0.9))
        };
    }
    // duty
    let duty: Vec<f64> = (0..nfix)
        .map(|k| frames.iter().filter(|f| lit(f, k)).count() as f64 / frames.len().max(1) as f64)
        .collect();
    let kinds = [
        FixtureKind::MovingHead,
        FixtureKind::Laser,
        FixtureKind::Wash,
    ];
    let mut by_kind = [f64::NAN; 3];
    if let Some(f0) = frames.first() {
        for (o, kind) in by_kind.iter_mut().zip(kinds) {
            let v: Vec<f64> = (0..nfix)
                .filter(|&k| f0.rig.fixtures[k].kind == kind)
                .map(|k| duty[k])
                .collect();
            *o = if v.is_empty() { f64::NAN } else { mean(&v) };
        }
    }
    m.duty = (
        mean(&duty),
        duty.iter().copied().fold(0.0, f64::max),
        by_kind,
    );
    // wobble: angular velocity of each aim (3 components of d(direction)/dt), minus its own moving
    // average over ~1/8 s (a box filter whose first null is at fps / w ≈ 8 Hz, −3 dB at ≈ 3.5 Hz), so what
    // is left is the energy above ~4 Hz.
    let w = ((fps / 8.0).round() as usize).max(3) | 1;
    let mut hf_all: Vec<f64> = Vec::new();
    let mut speeds: Vec<Vec<f64>> = Vec::with_capacity(nfix);
    for k in 0..nfix {
        let mut comp: [Vec<f64>; 3] = Default::default();
        for p in frames.windows(2) {
            for (c, v) in comp.iter_mut().enumerate() {
                v.push(
                    f64::from(
                        p[1].rig.fixtures[k].direction[c] - p[0].rig.fixtures[k].direction[c],
                    ) * fps,
                );
            }
        }
        let n = comp[0].len();
        let mut hf = vec![0.0; n];
        for v in &comp {
            // centred moving average
            let half = w / 2;
            let mut pre = vec![0.0; n + 1];
            for (i, x) in v.iter().enumerate() {
                pre[i + 1] = pre[i] + x;
            }
            for (i, (h, x)) in hf.iter_mut().zip(v).enumerate() {
                let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
                let avg = (pre[b] - pre[a]) / (b - a) as f64;
                *h += (x - avg).powi(2);
            }
        }
        hf_all.extend(hf.iter().map(|x| x.sqrt()));
        speeds.push(
            (0..n)
                .map(|i| (comp[0][i].powi(2) + comp[1][i].powi(2) + comp[2][i].powi(2)).sqrt())
                .collect(),
        );
    }
    let rms = (hf_all.iter().map(|x| x * x).sum::<f64>() / hf_all.len().max(1) as f64).sqrt();
    let share = hf_all.iter().filter(|x| **x > 0.1).count() as f64 / hf_all.len().max(1) as f64;
    m.wobble = (quantile(&mut hf_all, 0.5), rms, share);
    // coordination: correlation of angular speed between fixtures of a moving group (heads, near heads,
    // floor lasers, truss lasers), mean over pairs.
    let mut cs = Vec::new();
    for g in [
        Group::Heads,
        Group::NearHeads,
        Group::FloorLasers,
        Group::TrussLasers,
    ] {
        let idx: Vec<usize> = (0..nfix.min(groups.len()))
            .filter(|&k| groups[k] == g)
            .collect();
        // Speed envelopes smoothed over 0.4 s: wider than a ripple's even per-fixture delay (≤ ~0.2 s,
        // and it alternates direction), far narrower than the gaps between independent moves. Pairs that
        // never move have no correlation and are skipped.
        let sw = ((fps * 0.4).round() as usize).max(1);
        for (a, &i) in idx.iter().enumerate() {
            for &j in &idx[a + 1..] {
                let (x, y) = (smooth(&speeds[i], sw), smooth(&speeds[j], sw));
                if std(&x) > 1e-4 && std(&y) > 1e-4 {
                    cs.push(corr(&x, &y));
                }
            }
        }
    }
    m.coordination = mean(&cs);
    // frozen 2-bar windows
    let mut win: Vec<(i64, bool)> = Vec::new();
    for p in frames.windows(2) {
        let wi = p[1].bar.div_euclid(2);
        let changed = p[0].rig.fixtures[..nfix]
            .iter()
            .zip(&p[1].rig.fixtures[..nfix])
            .any(|(a, b)| {
                a.direction != b.direction
                    || (a.intensity - b.intensity).abs() > 1e-3
                    || a.laser.mask != b.laser.mask
                    || a.laser.beams != b.laser.beams
                    || (a.laser.spread - b.laser.spread).abs() > 1e-4
            });
        match win.last_mut() {
            Some((w0, c)) if *w0 == wi => *c |= changed,
            _ => win.push((wi, changed)),
        }
    }
    if std::env::var_os("OSC_FROZEN_DEBUG").is_some() {
        for w in win.iter().filter(|w| !w.1) {
            let t = frames
                .iter()
                .find(|f| f.bar.div_euclid(2) == w.0)
                .map_or(0.0, |f| f.t);
            eprintln!("frozen 2-bar window at {t:.1} s");
        }
    }
    m.frozen_2bar = win.iter().filter(|w| !w.1).count() as f64 / win.len().max(1) as f64;
}

/// Phase 14G: events that light or move things (drum hits, onsets, accents), not bookkeeping.
fn is_hit(k: &osc_core::EventKind) -> bool {
    use osc_core::EventKind as K;
    !matches!(
        k,
        K::Silence
            | K::Resume
            | K::SectionChange { .. }
            | K::BuildUpStart
            | K::BreakdownStart
            | K::SweepEnd
    )
}

/// Any of the sorted `times` within `lo..=hi`?
fn any_in(times: &[f64], lo: f64, hi: f64) -> bool {
    let i = times.partition_point(|&x| x < lo);
    times.get(i).is_some_and(|&x| x <= hi)
}

/// Phase 14G: on-grid move starts, hold-still and hit-synced dimmer rises.
/// - A head *move start* is a frame where its aim changes after a frame where it didn't. The move began
///   between the two frames, so it is on the grid when an 8th-note grid point of the desk's clock (while
///   locked) or a hit lies within [previous frame − 15 ms, this frame + 15 ms].
/// - *hold still*: lit head-frames (dimmer × master > `LIT_F`) whose angular speed is < 0.05 rad/s.
/// - *hit sync*: dimmer rises of ≥ 0.2 in one frame (any fixture) on a frame where an event became due or
///   the frame after.
fn grid_metrics(m: &mut Metrics, frames: &[Frame], hits: &[f64], fps: f64) {
    let nfix = frames.first().map_or(0, |f| usize::from(f.rig.count));
    let tol = 0.015;
    // 8th grid points of the desk's clock (interpolated between frames).
    let mut grid = Vec::new();
    for p in frames.windows(2) {
        let (x0, x1) = (p[0].bar_pos * 8.0, p[1].bar_pos * 8.0);
        if p[1].locked && x1.floor() > x0.floor() && x1 > x0 {
            let g = x0.floor() + 1.0;
            grid.push(p[0].t + (g - x0) / (x1 - x0) * (p[1].t - p[0].t));
        }
    }
    let (mut starts_l, mut on_l, mut starts, mut on) = (0usize, 0usize, 0usize, 0usize);
    let (mut lit, mut still) = (0usize, 0usize);
    let (mut rises, mut synced) = (0usize, 0usize);
    let mut heads = 0usize;
    let mut duty = [(0usize, 0usize); 6];
    let (mut moves, mut lit_moves) = (0usize, 0usize);
    for k in 0..nfix {
        let mut in_move: Option<(f64, usize)> = None;
        let is_head = frames[0].rig.fixtures[k].kind == FixtureKind::MovingHead;
        heads += usize::from(is_head);
        let mut was = true;
        for (i, p) in frames.windows(2).enumerate() {
            let (a, b) = (&p[0].rig.fixtures[k], &p[1].rig.fixtures[k]);
            let lv = |f: &Frame, x: &osc_core::rig::Fixture| x.intensity * f.rig.master;
            if lv(&p[1], b) - lv(&p[0], a) >= 0.2 {
                rises += 1;
                synced += usize::from(p[1].hit || p[0].hit);
            }
            if !is_head {
                continue;
            }
            let ang = angle(a.direction, b.direction);
            let sec = (p[1].music as usize).min(5);
            duty[sec].1 += 1;
            if lv(&p[1], b) > LIT_F {
                lit += 1;
                duty[sec].0 += 1;
                still += usize::from(ang * fps < 0.05);
            }
            let moving = ang > 1e-6;
            match (moving, in_move.as_mut()) {
                (true, Some(m)) => {
                    m.0 += f64::from(lv(&p[1], b));
                    m.1 += 1;
                }
                (true, None) => in_move = Some((f64::from(lv(&p[1], b)), 1)),
                (false, Some(m)) => {
                    moves += 1;
                    lit_moves += usize::from(m.0 / m.1 as f64 > 0.3);
                    in_move = None;
                }
                (false, None) => {}
            }
            if moving && !was && i > 0 {
                let (lo, hi) = (p[0].t - tol, p[1].t + tol);
                let h = any_in(hits, lo, hi);
                starts += 1;
                on += usize::from(h || any_in(&grid, lo, hi));
                if !(h || any_in(&grid, lo, hi)) && std::env::var_os("OSC_GRID_DEBUG").is_some() {
                    eprintln!(
                        "off-grid move start: fixture {k} at {:.3} s (locked {})",
                        p[1].t, p[1].locked
                    );
                }
                if p[1].locked {
                    starts_l += 1;
                    on_l += usize::from(h || any_in(&grid, lo, hi));
                }
            }
            was = moving;
        }
    }
    let r = |a: usize, b: usize| {
        if b == 0 {
            f64::NAN
        } else {
            a as f64 / b as f64
        }
    };
    m.on_grid = (r(on_l, starts_l), r(on, starts));
    for (o, (a, b)) in m.head_duty.iter_mut().zip(duty) {
        *o = r(a, b);
    }
    m.lit_moves = r(lit_moves, moves);
    m.hold_still = r(still, lit);
    m.hit_sync = r(synced, rises);
    let bars = frames.last().map_or(0.0, |f| f.bar_pos).max(1.0);
    m.head_moves_per_bar = starts as f64 / heads.max(1) as f64 / bars;
    // Flash onsets: a blinder rising by more than its twinkle can (≥ 0.3, or from dark), and the strobe
    // starting to rise.
    let mut onsets: Vec<f64> = Vec::new();
    let mut blinder_onsets = 0usize;
    let mut rising = false;
    for p in frames.windows(2) {
        let b = (0..nfix).any(|k| {
            let (a, b) = (&p[0].rig.fixtures[k], &p[1].rig.fixtures[k]);
            b.kind == FixtureKind::Blinder
                && b.intensity > 0.0
                && (a.intensity == 0.0 || b.intensity - a.intensity >= 0.3)
        });
        let up = p[1].strobe > p[0].strobe + 1e-3;
        if b {
            blinder_onsets += 1;
            onsets.push(p[1].t);
        }
        if up && !rising {
            onsets.push(p[1].t);
        }
        rising = up;
    }
    onsets.sort_by(|a, b| a.total_cmp(b));
    let max_1s = (0..onsets.len())
        .map(|i| onsets[i..].partition_point(|&t| t < onsets[i] + 1.0))
        .max()
        .unwrap_or(0);
    let mins = frames.last().map_or(1.0, |f| f.t / 60.0).max(1e-3);
    m.blinders = (blinder_onsets as f64 / mins, max_1s);
}

fn rgb(c: [f32; 3], k: f32) -> RGBColor {
    let m = c[0].max(c[1]).max(c[2]).max(1e-3);
    let s = |x: f32| ((x / m).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 * k.clamp(0.0, 1.0)) as u8;
    RGBColor(s(c[0]), s(c[1]), s(c[2]))
}

/// Top-down (x, z) and front (x, y) views of the rig at a few moments; beams drawn as lines.
fn schematic(path: &Path, name: &str, snaps: &[&Frame]) -> Result<()> {
    let (cw, ch) = (330u32, 330u32);
    let w = cw * snaps.len() as u32;
    let root = BitMapBackend::new(path, (w, ch * 2 + 40)).into_drawing_area();
    root.fill(&RGBColor(8, 9, 12))?;
    let (title, body) = root.split_vertically(40);
    title.draw_text(
        &format!("{name}: rig at the drop (top: from above, z up = screen; bottom: front view)"),
        &("sans-serif", 18)
            .into_font()
            .color(&RGBColor(200, 205, 210)),
        (10, 10),
    )?;
    let rows = body.split_evenly((2, snaps.len()));
    let half_w = osc_core::rig::SCREEN_HEIGHT * 0.5 * ASPECT;
    for (k, f) in snaps.iter().enumerate() {
        for view in 0..2 {
            let area = &rows[view * snaps.len() + k];
            let (yr, ylabel) = if view == 0 {
                (-4.6f32..0.6f32, "z")
            } else {
                (-1.6f32..2.0f32, "y")
            };
            let mut chart = ChartBuilder::on(area)
                .margin(6)
                .caption(
                    format!("t = {:.1} s ({ylabel})", f.t),
                    ("sans-serif", 13)
                        .into_font()
                        .color(&RGBColor(160, 165, 170)),
                )
                .build_cartesian_2d(-half_w * 1.25..half_w * 1.25, yr)?;
            let grey = RGBColor(70, 75, 85);
            if view == 0 {
                chart.draw_series(LineSeries::new(
                    [(-half_w, 0.0), (half_w, 0.0)],
                    grey.stroke_width(3),
                ))?;
                chart.draw_series(std::iter::once(Circle::new((0.0, -4.5), 4, grey.filled())))?;
            } else {
                let h = osc_core::rig::SCREEN_HEIGHT * 0.5;
                chart.draw_series(std::iter::once(Rectangle::new(
                    [(-half_w, -h), (half_w, h)],
                    grey.stroke_width(1),
                )))?;
            }
            let proj = |p: Vec3| {
                if view == 0 {
                    (p[0], p[2])
                } else {
                    (p[0], p[1])
                }
            };
            let mut rays = [[0.0; 3]; MAX_LASER_RAYS];
            for fx in &f.rig.fixtures[..usize::from(f.rig.count)] {
                let col = rgb(fx.color, 0.25 + 0.75 * fx.intensity);
                let p = fx.position;
                let seg = |d: Vec3, l: f32| [p[0] + d[0] * l, p[1] + d[1] * l, p[2] + d[2] * l];
                match fx.kind {
                    FixtureKind::Laser => {
                        let n = laser_rays(fx, &mut rays);
                        for r in &rays[..n] {
                            chart.draw_series(LineSeries::new(
                                [proj(p), proj(seg(*r, 4.0))],
                                col.stroke_width(1),
                            ))?;
                        }
                    }
                    FixtureKind::MovingHead | FixtureKind::Blinder => {
                        chart.draw_series(LineSeries::new(
                            [proj(p), proj(seg(fx.direction, 3.0))],
                            col.stroke_width(3),
                        ))?;
                    }
                    FixtureKind::Wash => {
                        chart.draw_series(LineSeries::new(
                            [proj(p), proj(seg(fx.direction, 1.2))],
                            col.stroke_width(8),
                        ))?;
                    }
                    FixtureKind::Off => {}
                }
                chart.draw_series(std::iter::once(Circle::new(proj(p), 3, WHITE.filled())))?;
            }
        }
    }
    root.present()?;
    Ok(())
}

/// Run over every `*.wav` / `*.flac` in `audio` (two tracks at a time), write the summary.
pub fn run(config: &Config, audio: &Path, out: &Path, fps: f64, only: Option<&str>) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(audio)
        .with_context(|| format!("reading {}", audio.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("wav") || x.eq_ignore_ascii_case("flac"))
        })
        .filter(|p| {
            only.is_none_or(|o| {
                p.to_string_lossy()
                    .to_lowercase()
                    .contains(&o.to_lowercase())
            })
        })
        .collect();
    files.sort();
    let results: Vec<Result<Metrics>> = std::thread::scope(|s| {
        let chunks: Vec<Vec<PathBuf>> = (0..2)
            .map(|k| files.iter().skip(k).step_by(2).cloned().collect())
            .collect();
        let hs: Vec<_> = chunks
            .into_iter()
            .map(|ch| {
                s.spawn(move || {
                    ch.iter()
                        .map(|f| {
                            eprintln!("show: {}", f.display());
                            run_track(config, f, fps, out)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut ms = Vec::new();
    for r in results {
        ms.push(r?);
    }
    ms.sort_by(|a, b| a.name.cmp(&b.name));
    let mut md = String::new();
    writeln!(
        md,
        "# osc-lab show: light-show aliveness ({:?} rig)\n",
        config.show.layout
    )?;
    writeln!(
        md,
        "σdim / σaim: mean per-fixture std of the dimmer / aim (unit-vector components); min σaim = the stillest fixture.\n\
         r(·): correlation (0.5 s smoothing; motion and spread 2 s) of heads↔mids, floor lasers↔bass, washes↔pads, \
         head angular speed↔loudness, laser spread↔harshness.\n\
         rep = mean cosine of consecutive 16-bar windows (mean-centred look + fixture descriptor; lower = more varied).\n\
         static = share of frames in which nothing changed (all / outside breakdowns).\n"
    )?;
    writeln!(
        md,
        "| track | s | σdim | σaim | min σaim | r heads~mids | r floor~bass | r wash~pad | r motion~loud | r spread~harsh | rep | static | static (no bd) | looks | distinct |"
    )?;
    writeln!(
        md,
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )?;
    for m in &ms {
        writeln!(
            md,
            "| {} | {:.0} | {:.3} | {:.3} | {:.3} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.4} | {:.4} | {} | {} |",
            m.name,
            m.seconds,
            m.sigma_dim,
            m.sigma_aim,
            m.min_sigma_aim,
            m.r_heads_mids,
            m.r_floor_bass,
            m.r_wash_pad,
            m.r_motion_loud,
            m.r_spread_harsh,
            m.repetition,
            m.static_all,
            m.static_outside_bd,
            m.looks_used,
            m.distinct_looks
        )?;
    }
    writeln!(
        md,
        "\n## Density, contrast and colour (Phase 14E)\n\n\
         lit = mean fixtures with dimmer × master ≥ {LIT} per analyser section (– = section absent). \
         pre→drop = rig light in the 2 s after a drop / the half bar before it (drops as the analyser reports them: DropStart / SubReturn). \
         drop/mean = light of drop frames / track mean. hues = distinct lit hues (30° bins) per 16 bars. \
         sat = mean saturation of lit fixtures. activity = mean Σ dimmer × (1 + rad/s).\n"
    )?;
    writeln!(
        md,
        "| track | lit intro | lit groove | lit build | lit drop | lit breakdown | lit outro | lit mean | pre→drop | drop/mean | hues/16 bars | sat | activity |"
    )?;
    writeln!(
        md,
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )?;
    let f2 = |x: f64| {
        if x.is_finite() {
            format!("{x:.2}")
        } else {
            "–".to_owned()
        }
    };
    for m in &ms {
        let l = &m.lit_per_section;
        writeln!(
            md,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            m.name,
            f2(l[Section::Intro as usize]),
            f2(l[Section::Groove as usize]),
            f2(l[Section::BuildUp as usize]),
            f2(l[Section::Drop as usize]),
            f2(l[Section::Breakdown as usize]),
            f2(l[Section::Outro as usize]),
            f2(m.lit_mean),
            f2(m.drop_contrast),
            f2(m.drop_vs_mean),
            f2(m.hues_per_16),
            f2(m.saturation),
            f2(m.activity),
        )?;
    }
    writeln!(
        md,
        "\n## Dark stage, hits and moves (Phase 14F)\n\n\
         lit = mean / p90 fixtures with dimmer × master > {LIT_F} per analyser section. duty = share of time a fixture \
         is lit (mean / max over fixtures; heads, lasers, washes). wobble = angular velocity of the aims above ~4 Hz, \
         rad/s (median / RMS over fixture-frames / share of fixture-frames above 0.1 rad/s). coord = mean correlation of angular speed (0.4 s smoothing, so an even ripple counts) between moving fixtures of a group. \
         frozen = share of 2-bar windows with no change. beams = share of laser beam moves that are converge / \
         separate / split / chase, and beam moves per bar.\n"
    )?;
    writeln!(
        md,
        "| track | lit groove | lit build | lit drop | lit breakdown | lit intro | duty mean / max | duty H / L / W | wobble med / rms / share | coord | frozen | beams | moves/bar |"
    )?;
    writeln!(
        md,
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )?;
    let f1 = |x: f64| {
        if x.is_finite() {
            format!("{x:.1}")
        } else {
            "–".to_owned()
        }
    };
    for m in &ms {
        let l = |s: Section| {
            let (a, b) = m.lit_f[s as usize];
            if a.is_finite() {
                format!("{a:.2} / {}", f1(b))
            } else {
                "–".to_owned()
            }
        };
        writeln!(
            md,
            "| {} | {} | {} | {} | {} | {} | {} / {} | {} / {} / {} | {} / {} / {} | {} | {} | {} | {} |",
            m.name,
            l(Section::Groove),
            l(Section::BuildUp),
            l(Section::Drop),
            l(Section::Breakdown),
            l(Section::Intro),
            f2(m.duty.0),
            f2(m.duty.1),
            f2(m.duty.2[0]),
            f2(m.duty.2[1]),
            f2(m.duty.2[2]),
            f2(m.wobble.0),
            f2(m.wobble.1),
            f2(m.wobble.2),
            f2(m.coordination),
            f2(m.frozen_2bar),
            f2(m.beam_share),
            f2(m.beam_moves_per_bar),
        )?;
    }
    writeln!(
        md,
        "\n## Locked moves (Phase 14G)\n\n\
         on_grid = share of head move starts within 15 ms of an 8th-note grid point or a hit (locked / whole track). \
         hold_still = share of lit-head time with angular speed < 0.05 rad/s. hit_sync = share of dimmer rises \
         (≥ 0.2 in a frame) within one frame of an event. moves = head move starts per head per bar. \
         blinders = blinder flash onsets per minute / the most flash onsets (blinders + strobe) in a rolling second. \
         head duty = share of head-frames lit (> {LIT_F}) per analyser section (groove / drop / breakdown / intro). \
         lit moves = share of head moves with mean dimmer × master > 0.3 during the move.\n"
    )?;
    writeln!(
        md,
        "| track | on_grid locked / all | hold_still | hit_sync | moves/head/bar | blinders /min / max per s | head duty G / D / B / I | lit moves |"
    )?;
    writeln!(md, "|---|---:|---:|---:|---:|---:|---:|---:|")?;
    for m in &ms {
        let hd = |s: Section| f2(m.head_duty[s as usize]);
        writeln!(
            md,
            "| {} | {} / {} | {} | {} | {} | {} / {} | {} / {} / {} / {} | {} |",
            m.name,
            f2(m.on_grid.0),
            f2(m.on_grid.1),
            f2(m.hold_still),
            f2(m.hit_sync),
            f2(m.head_moves_per_bar),
            f1(m.blinders.0),
            m.blinders.1,
            hd(Section::Groove),
            hd(Section::Drop),
            hd(Section::Breakdown),
            hd(Section::Intro),
            f2(m.lit_moves),
        )?;
    }
    let act = |pat: &str| {
        let v: Vec<f64> = ms
            .iter()
            .filter(|m| m.name.contains(pat))
            .map(|m| m.activity)
            .collect();
        (!v.is_empty()).then(|| mean(&v))
    };
    if let (Some(h), Some(d)) = (act("Halcyon"), act("C&S")) {
        writeln!(
            md,
            "\nHalcyon / dnb (C&S) activity ratio: **{:.2}** (Halcyon {h:.2}, dnb {d:.2})",
            h / d.max(1e-9)
        )?;
    }
    std::fs::write(out.join("summary.md"), &md)?;
    print!("{md}");
    Ok(())
}
