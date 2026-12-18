//! osc-lab: offline analysis and rendering lab. Phase 0 skeleton; commands arrive in Phase 1.

use anyhow::{Result, bail};

fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        None | Some("--help") | Some("-h") => {
            println!(
                "osc-lab {} — commands (analyze, render, eval) arrive in Phase 1+",
                osc_core::VERSION
            );
            Ok(())
        }
        Some(cmd) => bail!("unknown command `{cmd}` (not implemented yet)"),
    }
}
