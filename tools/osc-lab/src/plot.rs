//! plots.png: stacked time plots of every MusicState feature, with event ticks.
//!
//! Layout, top to bottom: detected events (one lane per `EventKind`), the annotation's truth
//! (same lanes, plus section spans) if there is one, then one panel per feature. Envelope features
//! show `value` (grey), `fast` (cyan), `slow` (orange) and `delta` (magenta) in one panel.
//! Structural events (drops, sections, silence…) are also drawn as faint vertical lines across every panel.

use crate::analyze::Run;
use crate::annotation::Annotation;
use anyhow::{Result, anyhow};
use osc_core::{EventKind, Section};
use plotters::coord::Shift;
use plotters::prelude::*;
use std::ops::Range;
use std::path::Path;

const WIDTH: u32 = 2400;
const HEADER_H: i32 = 36;
const LANE_H: i32 = 14;
const PANEL_H: i32 = 84;
const AXIS_H: i32 = 34;
const LEFT: i32 = 150;

const BG: RGBColor = RGBColor(12, 14, 17);
const GRID: RGBColor = RGBColor(38, 44, 50);
const TEXT: RGBColor = RGBColor(190, 200, 205);
const SINGLE: RGBColor = RGBColor(90, 255, 120);
const ENV_COLORS: [RGBColor; 4] = [
    RGBColor(120, 125, 130), // value
    RGBColor(80, 220, 255),  // fast
    RGBColor(255, 170, 60),  // slow
    RGBColor(230, 80, 200),  // delta
];

/// One colour per `EventKind::lane()`.
const LANE_COLORS: [RGBColor; 12] = [
    RGBColor(255, 80, 80),   // kick
    RGBColor(255, 220, 80),  // snare
    RGBColor(80, 220, 255),  // hat
    RGBColor(230, 230, 230), // onset
    RGBColor(255, 150, 60),  // crash
    RGBColor(255, 40, 160),  // drop_start
    RGBColor(120, 140, 255), // breakdown_start
    RGBColor(200, 120, 255), // build_up_start
    RGBColor(160, 160, 160), // section_change
    RGBColor(90, 255, 120),  // sub_return
    RGBColor(150, 150, 175), // silence
    RGBColor(200, 255, 200), // resume
];

const SECTION_COLORS: [RGBColor; 6] = [
    RGBColor(90, 90, 110),  // intro
    RGBColor(60, 140, 90),  // groove
    RGBColor(70, 90, 200),  // breakdown
    RGBColor(170, 90, 220), // build_up
    RGBColor(230, 50, 120), // drop
    RGBColor(110, 90, 70),  // outro
];

/// A panel: a title and the columns (with colours) it draws.
struct Panel {
    title: String,
    series: Vec<(usize, RGBColor)>,
}

fn panels(columns: &[String]) -> Vec<Panel> {
    let mut out: Vec<Panel> = Vec::new();
    for (i, name) in columns.iter().enumerate() {
        if name == "time" || name == "frame" {
            continue;
        }
        match name.rsplit_once('.') {
            Some((group, part)) => {
                let k = ["value", "fast", "slow", "delta"]
                    .iter()
                    .position(|p| *p == part)
                    .unwrap_or(0);
                match out.last_mut() {
                    Some(p) if p.title == group => p.series.push((i, ENV_COLORS[k])),
                    _ => out.push(Panel {
                        title: group.to_string(),
                        series: vec![(i, ENV_COLORS[k])],
                    }),
                }
            }
            None => out.push(Panel {
                title: name.clone(),
                series: vec![(i, SINGLE)],
            }),
        }
    }
    out
}

/// Min/max decimation: at most two points per horizontal pixel, so transients survive.
/// " (t0–t1 s)" when plotting a range.
fn range_note(range: Option<&Range<f64>>) -> String {
    range.map_or(String::new(), |r| {
        format!(" (showing {:.1}–{:.1} s)", r.start, r.end)
    })
}

fn decimate(
    points: impl Iterator<Item = (f64, f64)>,
    x: &Range<f64>,
    buckets: usize,
) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(buckets * 2);
    type Pt = (f64, f64);
    // (bucket, lowest point, highest point) of the bucket being filled.
    let mut cur: Option<(usize, Pt, Pt)> = None;
    let flush = |out: &mut Vec<(f64, f64)>, lo: (f64, f64), hi: (f64, f64)| {
        if lo.0 <= hi.0 {
            out.extend([lo, hi]);
        } else {
            out.extend([hi, lo]);
        }
    };
    let span = x.end - x.start;
    for (t, y) in points.filter(|p| p.1.is_finite() && x.contains(&p.0)) {
        let b = (((t - x.start) / span) * buckets as f64) as usize;
        match &mut cur {
            Some((cb, lo, hi)) if *cb == b => {
                if y < lo.1 {
                    *lo = (t, y);
                }
                if y > hi.1 {
                    *hi = (t, y);
                }
            }
            _ => {
                if let Some((_, lo, hi)) = cur {
                    flush(&mut out, lo, hi);
                }
                cur = Some((b, (t, y), (t, y)));
            }
        }
    }
    if let Some((_, lo, hi)) = cur {
        flush(&mut out, lo, hi);
    }
    out.dedup();
    out
}

fn font(size: u32) -> TextStyle<'static> {
    ("sans-serif", size).into_font().color(&TEXT)
}

/// Draw plots.png.
/// Plot `run` over `range` (seconds; default the whole run).
pub fn plot(
    path: &Path,
    title: &str,
    run: &Run,
    ann: Option<&Annotation>,
    range: Option<Range<f64>>,
) -> Result<()> {
    let panels = panels(&run.columns);
    let lanes_h = EventKind::NAMES.len() as i32 * LANE_H + 16;
    let mut heights = vec![lanes_h];
    if ann.is_some() {
        heights.push(lanes_h);
    }
    heights.extend(std::iter::repeat_n(PANEL_H, panels.len()));
    *heights.last_mut().unwrap() += AXIS_H;
    let total_h = HEADER_H + heights.iter().sum::<i32>();

    let root = BitMapBackend::new(path, (WIDTH, total_h as u32)).into_drawing_area();
    root.fill(&BG).map_err(|e| anyhow!("{e}"))?;
    let (header, body) = root.split_vertically(HEADER_H);
    let subtitle = match ann {
        Some(a) => format!(
            "{title}   ·   {:.1} s{}   ·   annotation: {} bpm {}",
            run.duration,
            range_note(range.as_ref()),
            a.file,
            a.bpm.map_or("–".into(), |b| b.to_string())
        ),
        None => format!(
            "{title}   ·   {:.1} s{}   ·   no annotation",
            run.duration,
            range_note(range.as_ref())
        ),
    };
    header
        .draw_text(&subtitle, &font(20), (12, 8))
        .map_err(|e| anyhow!("{e}"))?;

    let mut breaks = Vec::new();
    let mut y = 0;
    for h in &heights[..heights.len() - 1] {
        y += h;
        breaks.push(y);
    }
    let areas = body.split_by_breakpoints(&[] as &[i32], &breaks);

    let dur = range.clone().unwrap_or(0.0..run.duration.max(1e-3));
    let structural: Vec<(f64, EventKind)> = run
        .events
        .iter()
        .filter(|e| !e.kind.is_percussive())
        .map(|e| (e.time, e.kind))
        .collect();

    let mut areas = areas.into_iter();
    let detected: Vec<(f64, EventKind, f32)> = run
        .events
        .iter()
        .map(|e| (e.time, e.kind, e.strength))
        .collect();
    lanes(
        &areas.next().unwrap(),
        "events (detected)",
        &dur,
        &detected,
        &[],
    )?;
    if let Some(a) = ann {
        let truth: Vec<(f64, EventKind, f32)> = a
            .point_events()
            .into_iter()
            .map(|(t, k)| (t, k, 1.0))
            .collect();
        let spans: Vec<(f64, f64, Section)> = a
            .sections
            .iter()
            .map(|s| (s.start_s, s.end_s, s.kind))
            .collect();
        lanes(
            &areas.next().unwrap(),
            "truth (annotation)",
            &dur,
            &truth,
            &spans,
        )?;
    }

    let t_idx = run.columns.iter().position(|c| c == "time").unwrap_or(0);
    let n = panels.len();
    for (k, (panel, area)) in panels.iter().zip(areas).enumerate() {
        feature_panel(&area, panel, run, t_idx, &dur, k + 1 == n, &structural)?;
    }
    root.present().map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

fn lanes(
    area: &DrawingArea<BitMapBackend<'_>, Shift>,
    title: &str,
    dur: &Range<f64>,
    events: &[(f64, EventKind, f32)],
    spans: &[(f64, f64, Section)],
) -> Result<()> {
    let n = EventKind::NAMES.len() as f64;
    let mut chart = ChartBuilder::on(area)
        .margin_right(16)
        .margin_top(4)
        .set_label_area_size(LabelAreaPosition::Left, LEFT)
        .build_cartesian_2d(dur.clone(), -0.5..n - 0.5)
        .map_err(|e| anyhow!("{e}"))?;
    chart
        .configure_mesh()
        .x_labels(24)
        .x_label_formatter(&|_| String::new())
        .y_labels(EventKind::NAMES.len())
        .y_label_formatter(&|y| {
            let i = y.round() as usize;
            EventKind::NAMES
                .get(i)
                .map_or(String::new(), |s| s.to_string())
        })
        .y_label_style(font(11))
        .light_line_style(BG)
        .bold_line_style(GRID)
        .axis_style(GRID)
        .draw()
        .map_err(|e| anyhow!("{e}"))?;
    for &(a, b, s) in spans.iter().filter(|sp| sp.1 > dur.start && sp.0 < dur.end) {
        let (a, b) = (a.max(dur.start), b.min(dur.end));
        let c = SECTION_COLORS[s.index()];
        chart
            .draw_series([Rectangle::new(
                [(a, -0.5), (b, n - 0.5)],
                c.mix(0.18).filled(),
            )])
            .map_err(|e| anyhow!("{e}"))?;
        chart
            .draw_series([Text::new(s.name().to_string(), (a, n - 0.6), font(12))])
            .map_err(|e| anyhow!("{e}"))?;
    }
    chart
        .draw_series(
            events
                .iter()
                .filter(|e| dur.contains(&e.0))
                .map(|&(t, k, s)| {
                    let lane = k.lane() as f64;
                    let c = LANE_COLORS[k.lane() % LANE_COLORS.len()]
                        .mix(0.35 + 0.65 * f64::from(s.clamp(0.0, 1.0)));
                    PathElement::new(vec![(t, lane - 0.42), (t, lane + 0.42)], c.stroke_width(2))
                }),
        )
        .map_err(|e| anyhow!("{e}"))?;
    area.draw_text(title, &font(13), (8, 2))
        .map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

fn feature_panel(
    area: &DrawingArea<BitMapBackend<'_>, Shift>,
    panel: &Panel,
    run: &Run,
    t_idx: usize,
    dur: &Range<f64>,
    last: bool,
    structural: &[(f64, EventKind)],
) -> Result<()> {
    let is_next_beat = panel.title == "next_beat_at";
    let is_section = panel.title == "section";
    let value = |row: &[f64], c: usize| -> f64 {
        if is_next_beat {
            // Plot the time *until* the next beat; the absolute time is just a ramp.
            if row[c] == 0.0 {
                0.0
            } else {
                row[c] - row[t_idx]
            }
        } else {
            row[c]
        }
    };
    let buckets = (WIDTH as i32 - LEFT) as usize;
    let series: Vec<(Vec<(f64, f64)>, RGBColor)> = panel
        .series
        .iter()
        .map(|&(c, color)| {
            let pts = run.rows.iter().map(|r| (r[t_idx], value(r, c)));
            (decimate(pts, dur, buckets), color)
        })
        .collect();

    let (mut lo, mut hi) = series
        .iter()
        .flat_map(|(p, _)| p.iter().map(|q| q.1))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), y| {
            (l.min(y), h.max(y))
        });
    if !lo.is_finite() {
        (lo, hi) = (0.0, 1.0);
    }
    if is_section {
        (lo, hi) = (-0.5, Section::ALL.len() as f64 - 0.5);
    } else if lo >= -1.05 && hi <= 1.05 {
        // Normalised feature: always show at least 0..1 so panels are comparable.
        (lo, hi) = (lo.min(0.0), hi.max(1.0));
    } else if hi - lo < 1e-6 {
        (lo, hi) = (lo - 0.5, hi + 0.5);
    }
    let pad = (hi - lo) * 0.06;
    let (lo, hi) = (lo - pad, hi + pad);

    let mut chart = ChartBuilder::on(area)
        .margin_right(16)
        .margin_top(4)
        .set_label_area_size(LabelAreaPosition::Left, LEFT)
        .set_label_area_size(LabelAreaPosition::Bottom, if last { AXIS_H } else { 0 })
        .build_cartesian_2d(dur.clone(), lo..hi)
        .map_err(|e| anyhow!("{e}"))?;
    chart
        .configure_mesh()
        .x_labels(24)
        .x_label_formatter(&|x| {
            if last && dur.end - dur.start < 30.0 {
                format!("{x:.1}s")
            } else if last {
                format!("{x:.0}s")
            } else {
                String::new()
            }
        })
        .x_label_style(font(12))
        .y_labels(if is_section { Section::ALL.len() } else { 3 })
        .y_label_formatter(&|y| {
            if is_section {
                Section::from_index(y.round().max(0.0) as usize)
                    .map_or(String::new(), |s| s.name().to_string())
            } else {
                format!("{y:.2}")
            }
        })
        .y_label_style(font(11))
        .light_line_style(BG)
        .bold_line_style(GRID)
        .axis_style(GRID)
        .draw()
        .map_err(|e| anyhow!("{e}"))?;

    chart
        .draw_series(structural.iter().map(|&(t, k)| {
            PathElement::new(
                vec![(t, lo), (t, hi)],
                LANE_COLORS[k.lane() % LANE_COLORS.len()].mix(0.45),
            )
        }))
        .map_err(|e| anyhow!("{e}"))?;
    for (pts, color) in series {
        chart
            .draw_series(LineSeries::new(pts, color))
            .map_err(|e| anyhow!("{e}"))?;
    }
    let label = if is_next_beat {
        "next_beat_at − time (s)".to_string()
    } else {
        panel.title.clone()
    };
    area.draw_text(&label, &font(13), (8, 4))
        .map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimate_keeps_extremes() {
        let pts = (0..10_000).map(|i| (i as f64 / 1000.0, if i == 5_001 { 9.0 } else { 0.0 }));
        let d = decimate(pts, &(0.0..10.0), 100);
        assert!(d.len() <= 200);
        assert!(d.iter().any(|p| p.1 == 9.0), "spike lost");
    }

    #[test]
    fn every_column_is_in_a_panel() {
        let cols = osc_core::MusicState::column_names();
        let ps = panels(&cols);
        let n: usize = ps.iter().map(|p| p.series.len()).sum();
        assert_eq!(n, cols.len() - 2); // all but time and frame
        assert!(
            ps.iter()
                .any(|p| p.title == "band_sub" && p.series.len() == 4)
        );
    }
}
