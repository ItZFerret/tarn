//! The Direct3D 12 hardware layer.
//!
//! `tarn_rhi` is the only crate (together with `tarn_fsr`) that talks to the
//! graphics API directly. It wraps the device, resources, the bindless
//! descriptor heap, pipelines, acceleration structures and presentation behind
//! a safe Rust interface, and exposes no Direct3D types to the crates above it.
//!
//! Design: `docs/design/02-rhi.md`.
//!
//! # The shape of the API
//!
//! Everything goes through a [`Device`]. Resources are plain [`Handle`]s:
//!
//! ```no_run
//! use tarn_rhi::*;
//!
//! # fn main() -> tarn_core::Result<()> {
//! let mut device = Device::new(&DeviceDesc::default())?;
//! let target = device.create_texture(&TextureDesc::new_2d(
//!     "target",
//!     256,
//!     256,
//!     Format::Rgba8Unorm,
//!     TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
//! ))?;
//!
//! // Record: clear the texture to orange.
//! device.bind_render_targets(
//!     &[ColorTarget { texture: target, load: LoadOp::Clear([1.0, 0.5, 0.0, 1.0]) }],
//!     None,
//! );
//!
//! // Read it back (this submits and waits for the GPU).
//! let pixels = device.read_texture(target)?;
//! assert_eq!(&pixels[..4], &[255, 128, 0, 255]);
//! # Ok(())
//! # }
//! ```
//!
//! # Binding model
//!
//! There are no descriptor sets, tables or vertex layouts. Every texture and
//! buffer view lives in one global heap and is addressed from shaders by index
//! (`ResourceDescriptorHeap[index]`); the index comes from
//! [`Device::texture_srv`], [`Device::texture_uav`], [`Device::buffer_srv`] or
//! [`Device::buffer_uav`]. Shaders receive those indices through three
//! constant blocks: root constants (`b0`, [`Device::set_root_constants`]),
//! frame constants (`b1`) and pass constants (`b2`).
//!
//! # Resource states
//!
//! The device tracks what each resource is currently prepared for and
//! [`Device::transition_texture`] / [`Device::transition_buffer`] change it.
//! Binding render targets, copying and uploading transition automatically;
//! shader access (reading or writing through the bindless heap) must be
//! requested explicitly because the device cannot see which indices a shader
//! will use.

mod commands;
mod descriptors;
mod device;
mod format;
mod memory;
mod pipeline;
mod raytracing;
mod resource;
mod swapchain;
mod timers;
mod util;

pub use commands::{ColorTarget, DepthTarget};
pub use device::{AGILITY_SDK_VERSION, Buffer, Caps, Device, DeviceDesc, Pipeline, Texture};
pub use format::Format;
pub use memory::MemoryStats;
pub use pipeline::ROOT_CONSTANT_COUNT;
pub use raytracing::{BlasGeometry, Tlas, TlasInstance};
pub use resource::{
    BlendMode, BufferDesc, BufferUsage, CullMode, DepthMode, GraphicsPipelineDesc, LoadOp,
    ResourceState, TextureDesc, TextureKind, TextureUsage,
};
pub use swapchain::{DisplayInfo, RawSwapchainParams, Swapchain};
pub use tarn_core::Handle;
pub use timers::{GpuScope, GpuTiming};
