//! Code shared by the Phase 0 spikes. Throwaway: Phase 5 (osc-render) and Phase 7 (osc-app)
//! replace all of it.
#![allow(dead_code)]

pub mod beam;
#[cfg(windows)]
pub mod win32;

/// Tiny `--flag value` parser so the spikes don't need a CLI dependency.
pub struct Args(Vec<String>);

impl Args {
    pub fn from_env() -> Self {
        Self(std::env::args().skip(1).collect())
    }
    pub fn flag(&self, name: &str) -> bool {
        self.0.iter().any(|a| a == name)
    }
    pub fn value<T: std::str::FromStr>(&self, name: &str, default: T) -> T {
        self.0
            .iter()
            .position(|a| a == name)
            .and_then(|i| self.0.get(i + 1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    }
    pub fn string(&self, name: &str, default: &str) -> String {
        self.value(name, default.to_owned())
    }
}

/// Prints the adapter a spike ended up on, in the format SPIKES.md records.
pub fn describe_adapter(adapter: &wgpu::Adapter) -> String {
    let i = adapter.get_info();
    format!(
        "{} ({:?}, {:?}, driver \"{}\" {})",
        i.name, i.backend, i.device_type, i.driver, i.driver_info
    )
}
