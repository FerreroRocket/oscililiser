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
//! Events reach the desk the way the Director schedules them: at their `time` on the frame clock, never
//! earlier (late ones at once).

use crate::{annotation::Annotation, wav};
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::rig::{FixtureKind, MAX_LASER_RAYS, RigState, Vec3, laser_rays};
use osc_core::{Band, Config, Event, MusicState, Section};
use osc_director::Director;
use osc_show::{Desk, Group, build_layout};
use plotters::prelude::*;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const ASPECT: f32 = 16.0 / 9.0;

/// One frame's record.
struct Frame {
    t: f64,
    rig: RigState,
    look: [u8; 10],
    bar: i64,
    section: Section,
    mids: f32,
    bass: f32,
    pad: f32,
    loud: f32,
    harsh: f32,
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
}

fn run_track(config: &Config, path: &Path, fps: f64, out: &Path) -> Result<Metrics> {
    let audio = wav::read(path)?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut analyzer = Analyzer::new(audio.sample_rate, config);
    let hop = analyzer.hop_size();
    let mut director = Director::new(config);
    let mut desk = Desk::new(config, ASPECT);
    let groups: Vec<Group> = build_layout(config.show.layout, ASPECT)
        .iter()
        .map(|s| s.group)
        .collect();

    let mut blocks = audio.samples.chunks(2 * hop);
    let mut state = MusicState::default();
    let mut queue: Vec<Event> = Vec::new();
    let mut fresh: Vec<Event> = Vec::new();
    let mut frames = Vec::new();
    let dur = audio.duration();
    let n = (dur * fps) as u64;
    let mut done = false;
    let mut look_log = String::from("time,bar,section,locked,look\n");
    let mut last_used = 0;
    for i in 0..n {
        let t = i as f64 / fps;
        fresh.clear();
        while !done && state.time < t {
            match blocks.next() {
                Some(b) => {
                    let (s, ev) = analyzer.process(b);
                    state = s;
                    fresh.extend(ev);
                }
                None => done = true,
            }
        }
        queue.extend(fresh.iter().copied());
        let scene = director.direct(&state, &fresh, t, (1.0 / fps) as f32);
        let mut due: Vec<Event> = queue
            .iter()
            .filter(|e| e.time.is_nan() || e.time <= t)
            .copied()
            .collect();
        due.sort_by(|a, b| a.time.total_cmp(&b.time));
        queue.retain(|e| e.time > t);
        let rig = desk.update(t, &state, &due, &scene.scene_colors, false);
        let st = desk.status();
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
            look: st.look.code(),
            bar: st.bar,
            section: st.section,
            mids: (b(Band::LowMid).fast + b(Band::Mid).fast + b(Band::HighMid).fast) / 3.0,
            bass: (b(Band::Sub).fast + b(Band::Bass).fast) * 0.5,
            pad: (b(Band::LowMid).slow + b(Band::Mid).slow) * 0.5,
            loud: state.loudness.slow,
            harsh: state.harshness.slow,
        });
    }
    let looks_used = desk.status().looks_used;
    let dir = out.join(&name);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("looks.csv"), look_log)?;

    // ---- drop schematic
    let drop_t = Annotation::find_for(path)
        .and_then(|a| Annotation::load(&a).ok())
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

    Ok(metrics(name, &frames, &groups, looks_used, dur))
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

fn angle(a: Vec3, b: Vec3) -> f64 {
    f64::from((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0)).acos()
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
        for (field, n) in f.look.iter().zip([6usize, 6, 5, 5, 4, 3, 4, 2, 2, 4]) {
            for k in 0..n {
                d.push(if usize::from(*field) == k { 1.0 } else { 0.0 });
            }
        }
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
    let mut distinct: Vec<[u8; 10]> = frames.iter().map(|f| f.look).collect();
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
    }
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
                    FixtureKind::MovingHead => {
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
    std::fs::write(out.join("summary.md"), &md)?;
    print!("{md}");
    Ok(())
}
