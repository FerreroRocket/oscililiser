//! oscililiser desktop app. Phase 0 skeleton: the spikes live in `examples/`.

use anyhow::Result;

fn main() -> Result<()> {
    println!(
        "oscililiser {} (Phase 0 skeleton). Try the spikes: cargo run -p osc-app --example loopback",
        osc_core::VERSION
    );
    Ok(())
}
