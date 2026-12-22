//! Rubbish in, sane numbers out.
mod common;

use osc_cathedral::{Conductor, Controls, Input};
use osc_core::{Event, EventKind, MusicState, Section, VoiceFrame};

#[test]
fn survives_nonsense() {
    let mut conductor = Conductor::new(&common::config());
    let mut x = 0x1234_5678_u64;
    let mut rand = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 40) as f32 / (1u64 << 24) as f32
    };
    let columns = MusicState::column_names().len();
    let mut time = 0.0;
    for i in 0..6000 {
        let odd = [f32::NAN, f32::INFINITY, -f32::INFINITY, -5.0, 1e30];
        let mut row = vec![0.0f64; columns];
        for v in &mut row {
            *v = if rand() < 0.15 {
                f64::from(odd[(rand() * 5.0) as usize % 5])
            } else {
                f64::from(rand() * 2.0)
            };
        }
        // Columns that must be whole numbers.
        let names = MusicState::column_names();
        for (v, n) in row.iter_mut().zip(&names) {
            if n == "section" {
                *v = f64::from((rand() * 6.0) as u32 % 6);
            }
            if n == "tempo_bpm" && rand() < 0.8 {
                *v = 174.0;
            }
            if n == "silent" {
                *v = f64::from(u8::from(rand() < 0.05));
            }
        }
        let state = MusicState::from_row(&row).unwrap();
        time += f64::from(rand() / 30.0);
        if i % 997 == 996 {
            time -= 20.0; // seek
        }
        let kinds = [
            EventKind::Kick,
            EventKind::Snare,
            EventKind::Hat,
            EventKind::DropStart,
            EventKind::SubReturn,
            EventKind::Crash,
            EventKind::Resume,
            EventKind::PatternHit { stream: 3 },
            EventKind::SectionChange {
                from: Section::Groove,
                to: Section::Drop,
            },
        ];
        let events: Vec<Event> = (0..(rand() * 3.0) as usize)
            .map(|_| Event {
                kind: kinds[(rand() * 9.0) as usize % 9],
                strength: if rand() < 0.1 { f32::NAN } else { rand() * 2.0 },
                time: if rand() < 0.05 {
                    f64::NAN
                } else {
                    time + f64::from(rand() - 0.5)
                },
            })
            .collect();
        let mut voices = VoiceFrame {
            valid: rand() < 0.5,
            harmony: f32::NAN,
            ..Default::default()
        };
        for v in &mut voices.voices {
            v.onset = rand() * 3.0;
            v.presence = if rand() < 0.1 { f32::NAN } else { rand() };
        }
        if i % 500 == 0 {
            conductor.set_controls(Controls {
                strobe_enabled: rand() < 0.5,
                world: None,
                whole: [None, Some(true), Some(false)][(rand() * 3.0) as usize % 3],
                skeleton: [None, Some(true), Some(false)][(rand() * 3.0) as usize % 3],
            });
        }
        let s = conductor.update(&Input {
            time: if rand() < 0.01 { f64::NAN } else { time },
            dt: if rand() < 0.02 {
                f32::NAN
            } else {
                rand() / 20.0
            },
            state: &state,
            events: &events,
            voices: &voices,
            eye: [f32::NAN, 1.7, rand() * -60.0],
        });
        let text = format!("{s:?}");
        assert!(
            !text.contains("NaN") && !text.contains("inf"),
            "{i}: {text}"
        );
        assert!(s.alcoves.iter().all(|a| (0.0..=1.5).contains(&a.level)));
        assert!((0.0..=1.0).contains(&s.skeleton) && (0.0..=1.0).contains(&s.strobe));
        assert!(s.broken.zones.iter().all(|z| (0.0..=1.0).contains(&z.out)));
    }
}
