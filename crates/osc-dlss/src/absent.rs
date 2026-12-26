//! A build without DLSS: nothing here can ever be made.

use osc_cathedral_render::upscale::Upscaler;
use std::convert::Infallible;

/// The instance DLSS needs.
pub struct Graphics {
    pub instance: wgpu::Instance,
    never: Infallible,
}

/// DLSS, ready to make upscalers.
pub struct Session {
    never: Infallible,
}

/// Always an error in this build.
pub fn instance() -> Result<Graphics, String> {
    Err("this build has no DLSS".into())
}

impl Graphics {
    /// A device with DLSS's extensions.
    pub fn device(
        &mut self,
        _adapter: &wgpu::Adapter,
        _desc: &wgpu::DeviceDescriptor<'_>,
    ) -> Result<(wgpu::Device, wgpu::Queue, Session), String> {
        match self.never {}
    }
}

impl Session {
    pub fn upscaler(&self) -> Box<dyn Upscaler> {
        match self.never {}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn says_it_has_no_dlss() {
        assert_eq!(super::instance().err().unwrap(), "this build has no DLSS");
    }
}
