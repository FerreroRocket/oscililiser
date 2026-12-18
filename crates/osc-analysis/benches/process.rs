//! Cost of `Analyzer::process` per analysis hop.
//!
//! Streams the amen fixture (48 kHz stereo) in one-hop blocks, as the live analysis thread does. The
//! mean over many hops includes the sub-pitch FFT that runs every few hops.
//! CPU share = time per hop / hop duration (256 / 48 000 s = 5.33 ms).
//!
//! `cargo bench -p osc-analysis --bench process`

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use osc_analysis::{Analyzer, fixtures};
use osc_core::config::{Config, DEFAULT_TOML};

fn process(c: &mut Criterion) {
    let cfg: Config = toml::from_str(DEFAULT_TOML).expect("default config parses");
    let fx = fixtures::amen_chopped(48_000);
    let mut analyzer = Analyzer::new(fx.sample_rate, &cfg);
    let hop = analyzer.hop_size();
    // Warm up the normalisers on the first 4 s so the measured second is in steady state.
    let warm = 4 * fx.sample_rate as usize * 2;
    for chunk in fx.samples[..warm].chunks(hop * 2) {
        black_box(analyzer.process(chunk));
    }
    // Then stream the rest of the fixture continuously, one hop per iteration, wrapping at the end.
    let blocks: Vec<&[f32]> = fx.samples[warm..].chunks_exact(hop * 2).collect();
    let mut next = 0;

    let mut g = c.benchmark_group("analyzer");
    g.throughput(Throughput::Elements(1));
    g.bench_function("process_one_hop_48k_stereo", |b| {
        b.iter(|| {
            let out = analyzer.process(black_box(blocks[next]));
            next = (next + 1) % blocks.len();
            out
        });
    });
    g.finish();
}

criterion_group!(benches, process);
criterion_main!(benches);
