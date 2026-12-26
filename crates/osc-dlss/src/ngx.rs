//! The real thing, over `dlss_wgpu`.

use dlss_wgpu::super_resolution::{
    DlssSuperResolution, DlssSuperResolutionExposure, DlssSuperResolutionRenderParameters,
};
use dlss_wgpu::{DlssFeatureFlags, DlssPerfQualityMode, DlssSdk, FeatureSupport};
use osc_cathedral_render::upscale::{Frame, Upscaler};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Who NGX is told we are. Random, and ours: keep it.
const PROJECT_ID: Uuid = Uuid::from_u128(0x7c1e5b0a_93d4_4f6e_a2b8_5d0c9e4172f3);
const NVIDIA: u32 = 0x10de;

/// The instance DLSS needs: Vulkan, with its extensions.
pub struct Graphics {
    pub instance: wgpu::Instance,
    support: FeatureSupport,
}

/// DLSS, ready to make upscalers.
pub struct Session {
    sdk: Arc<Mutex<DlssSdk>>,
    adapter: wgpu::Adapter,
}

/// A Vulkan instance with DLSS's extensions.
pub fn instance() -> Result<Graphics, String> {
    let mut support = FeatureSupport::default();
    let desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    let instance = dlss_wgpu::create_instance(PROJECT_ID, &desc, &mut support)
        .map_err(|e| format!("no Vulkan instance for it ({e})"))?;
    Ok(Graphics { instance, support })
}

impl Graphics {
    /// A device with DLSS's extensions on `adapter` (one of [`Graphics::instance`]'s). An error when this
    /// machine can't do super resolution.
    pub fn device(
        &mut self,
        adapter: &wgpu::Adapter,
        desc: &wgpu::DeviceDescriptor<'_>,
    ) -> Result<(wgpu::Device, wgpu::Queue, Session), String> {
        if adapter.get_info().vendor != NVIDIA {
            return Err("it needs an NVIDIA RTX graphics card".into());
        }
        let (device, queue) =
            dlss_wgpu::request_device(PROJECT_ID, adapter, desc, &mut self.support, None)
                .map_err(|e| format!("no Vulkan device for it ({e})"))?;
        if !self.support.super_resolution_supported {
            return Err("the graphics card or its driver doesn't support it".into());
        }
        let sdk = DlssSdk::new(PROJECT_ID, device.clone()).map_err(|e| {
            format!(
                "it needs an NVIDIA RTX card, a current driver and nvngx_dlss.dll beside the program ({e})"
            )
        })?;
        let session = Session {
            sdk,
            adapter: adapter.clone(),
        };
        Ok((device, queue, session))
    }
}

impl Session {
    /// An upscaler for the renderer, to be dropped before the session.
    pub fn upscaler(&self) -> Box<dyn Upscaler> {
        Box::new(Dlss {
            sdk: Arc::clone(&self.sdk),
            adapter: self.adapter.clone(),
            context: None,
        })
    }
}

struct Dlss {
    sdk: Arc<Mutex<DlssSdk>>,
    adapter: wgpu::Adapter,
    /// Made for one output size.
    context: Option<([u32; 2], DlssSuperResolution)>,
}

impl Upscaler for Dlss {
    fn name(&self) -> &'static str {
        "DLSS"
    }

    fn another(&self) -> Box<dyn Upscaler> {
        Box::new(Dlss {
            sdk: Arc::clone(&self.sdk),
            adapter: self.adapter.clone(),
            context: None,
        })
    }

    fn ready(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
    ) -> Result<([u32; 2], [u32; 2]), String> {
        if self.context.as_ref().is_none_or(|(s, _)| *s != size) {
            // The old one goes first: it holds video memory.
            self.context = None;
            let context = DlssSuperResolution::new(
                size,
                DlssPerfQualityMode::Quality,
                DlssFeatureFlags::LowResolutionMotionVectors
                    | DlssFeatureFlags::InvertedDepth
                    | DlssFeatureFlags::HighDynamicRange
                    | DlssFeatureFlags::AutoExposure,
                Arc::clone(&self.sdk),
                device,
                queue,
            )
            .map_err(|e| format!("DLSS can't draw {} x {}: {e}", size[0], size[1]))?;
            self.context = Some((size, context));
        }
        let (_, context) = self.context.as_ref().ok_or("DLSS isn't ready")?;
        let range = context.render_resolution_range();
        Ok((*range.start(), *range.end()))
    }

    fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame<'_>,
    ) -> Result<(), String> {
        let (_, context) = self
            .context
            .as_mut()
            .filter(|(s, _)| *s == frame.size)
            .ok_or("DLSS isn't ready for this size")?;
        let parameters = DlssSuperResolutionRenderParameters {
            color: frame.color,
            depth: frame.depth,
            motion_vectors: frame.motion,
            exposure: DlssSuperResolutionExposure::Automatic,
            bias: None,
            dlss_output: frame.output,
            reset: frame.reset,
            jitter_offset: frame.jitter,
            partial_texture_size: Some(frame.render),
            motion_vector_scale: None,
        };
        // Records the barriers into `encoder`; on an error it is left as usable as it was.
        let dlss = context
            .render(parameters, encoder, &self.adapter)
            .map_err(|e| format!("DLSS failed: {e}"))?;
        // Required, or the behaviour is undefined: what was recorded so far and DLSS's own buffer go in
        // one submit, DLSS's straight after. The caller carries on in a fresh encoder.
        let done = std::mem::replace(
            encoder,
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("after dlss"),
            }),
        );
        queue.submit([done.finish(), dlss]);
        Ok(())
    }
}
