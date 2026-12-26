//! DLSS super resolution for the Cathedral (`cathedral.dlss`).
//!
//! DLSS needs extensions on the Vulkan instance and device, so both are made here: [`instance`], then
//! [`Graphics::device`], then [`Session::upscaler`] for the renderer. Without the cargo feature `dlss` the
//! same functions exist and say so, so that callers need no `cfg`. See NVIDIA's licence: a program built
//! with the feature ships `nvngx_dlss.dll` and the notices beside it.

#[cfg(feature = "dlss")]
mod ngx;
#[cfg(feature = "dlss")]
pub use ngx::{Graphics, Session, instance};

#[cfg(not(feature = "dlss"))]
mod absent;
#[cfg(not(feature = "dlss"))]
pub use absent::{Graphics, Session, instance};
