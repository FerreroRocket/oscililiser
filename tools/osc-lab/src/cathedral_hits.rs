//! `osc-lab cathedral-hits`: does the church burst on the drop? Runs the show live (events arrive when the
//! analysis reports them) without drawing, and follows the stones ahead of the walker after every drop.

use crate::cathedral::Source;
use anyhow::Result;
use osc_cathedral::crumble::Role;
use osc_cathedral::{Conductor, Input};
use osc_cathedral_render::flight;
use osc_core::cathedral::{CathedralState, FloorShow, Zone};
use osc_core::{Config, EventKind};
use std::path::Path;

const EYE: [f32; 3] = [0.0, 1.7, -4.0];
/// Milliseconds after the hit at which the stones are looked at.
const AT_MS: [f64; 8] = [50.0, 100.0, 150.0, 200.0, 300.0, 500.0, 1000.0, 2000.0];

pub fn run(input: &Path, config: &Config, fps: f64) -> Result<()> {
    let mut source = Source::open(input, config)?;
    let model = osc_cathedral::build();
    let mut stones = Vec::new();
    for m in &model.modules {
        let first = m.first_piece as usize;
        let its = model.pieces.iter().enumerate();
        for (i, p) in its.skip(first).take(m.piece_count as usize) {
            let still = [Zone::Floor, Zone::Altar]
                .map(|z| z as u32)
                .contains(&p.zone);
            let ahead = p.pos[2] < EYE[2] && p.pos[2] > EYE[2] - 45.0;
            if !still && ahead && i % 5 == 0 {
                stones.push((i as u32, m.role));
            }
        }
    }
    let place = |s: &CathedralState| -> Vec<[f32; 3]> {
        let f = FloorShow::default();
        let of = |&(i, role): &(u32, Role)| {
            flight::pose(&model.pieces[i as usize], i, 1.0, role, &s.broken, &f, EYE).pos
        };
        stones.iter().map(of).collect()
    };
    let off = |a: &[[f32; 3]], b: &[[f32; 3]]| -> (f32, f32) {
        let d = |(a, b): (&[f32; 3], &[f32; 3])| {
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        let n = a.len() as f32;
        let (gone, sum) = a.iter().zip(b).map(d).fold((0.0, 0.0), |(g, s), d| {
            (g + f32::from(u8::from(d > 0.3)), s + d)
        });
        (100.0 * gone / n, sum / n)
    };
    let home: Vec<[f32; 3]> = stones
        .iter()
        .map(|s| model.pieces[s.0 as usize].pos)
        .collect();

    println!(
        "{} stones ahead. Each cell: % moved over 0.3 m since the hit / mean metres",
        stones.len()
    );
    print!("{:>8} {:>6} {:>6}", "hit s", "told", "open%");
    AT_MS
        .iter()
        .for_each(|ms| print!(" {:>10}", format!("+{ms} ms")));
    println!();
    let mut conductor = Conductor::new(config);
    let mut last = CathedralState::default();
    let mut watched: Option<(f64, Vec<[f32; 3]>, usize)> = None;
    let dt = 1.0 / fps;
    for n in 0..(source.duration() * fps) as i64 {
        let t = n as f64 * dt;
        let (music, events) = source.at(t);
        let voices = source.voices();
        let drop = events.iter().find(|e| e.kind == EventKind::DropStart);
        if let Some(e) = drop.filter(|_| watched.is_none()) {
            let before = place(&last);
            let open = off(&before, &home).0;
            print!("{:8.2} {:4.0}ms {open:5.0}%", e.time, (t - e.time) * 1e3);
            watched = Some((e.time, before, 0));
        }
        last = conductor.update(&Input {
            time: t,
            dt: dt as f32,
            state: &music,
            events: &events,
            voices: &voices,
            eye: EYE,
        });
        if let Some((hit, before, k)) = &mut watched {
            while *k < AT_MS.len() && t >= *hit + AT_MS[*k] / 1e3 {
                let (gone, mean) = off(&place(&last), before);
                print!(" {:>10}", format!("{gone:.0}/{mean:.2}"));
                *k += 1;
            }
            if *k == AT_MS.len() {
                println!();
                watched = None;
            }
        }
    }
    Ok(())
}
