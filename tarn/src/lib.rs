//! Tarn: a real-time renderer for natural landscapes.
//!
//! This is the crate applications depend on. It re-exports the public API of the
//! workspace so that one `use tarn::prelude::*;` is enough to get started.
//!
//! # Where things are
//!
//! | You want to... | Look at |
//! | --- | --- |
//! | Understand the project | `README.md` and `docs/design/00-overview.md` |
//! | See what is built and what is next | `docs/PLAN.md` |
//! | Learn to use it | `docs/guide/` |
//!
//! # A frame, start to finish
//!
//! ```no_run
//! use tarn::prelude::*;
//!
//! # fn main() -> tarn::Result<()> {
//! # let window: winit::window::Window = unimplemented!();
//! let mut device = Device::new(&DeviceDesc::default())?;
//! let mut swapchain = Swapchain::new(&mut device, &window, 1600, 900)?;
//! let mut renderer = Renderer::new(
//!     &mut device,
//!     &RendererDesc {
//!         shader_dir: "shaders".into(),
//!         shader_cache_dir: None,
//!         width: 1600,
//!         height: 900,
//!     },
//! )?;
//!
//! let cube = renderer.add_mesh(&mut device, &MeshData::cuboid(Vec3::splat(0.5)))?;
//! let material = renderer.add_material(Material::default());
//! renderer.add_instance(cube, material, Mat4::IDENTITY);
//!
//! let view = View {
//!     camera: Camera::looking_at(vec3(2.0, 1.5, 3.0), Vec3::ZERO),
//!     time: 0.0,
//!     delta_time: 1.0 / 60.0,
//! };
//! renderer.render(&mut device, &view, swapchain.current())?;
//! device.submit()?;
//! swapchain.present(&device)?;
//! # Ok(())
//! # }
//! ```

/// The immediate-mode UI library whose output
/// [`Renderer::render_overlay`] draws, re-exported so that applications use
/// the same version.
pub use egui;
pub use tarn_core::{Error, Result, cvar, handle, log, math, profile, profile_scope};
pub use tarn_render::{AntiLag, IntervalStats, PacingLog, PacingReport};
pub use tarn_render::{
    AutoExposure, DebugView, DepthOfField, FrameGenerator, GenerationFrame, HdrOutput,
    LightingMode, Preset, RenderSettings, Renderer, RendererDesc, UpscaleQuality, Upscaling, View,
};
pub use tarn_rhi::{Device, DeviceDesc, DisplayInfo, GpuTiming, Swapchain};
pub use tarn_scene::{
    Atmosphere, Calendar, Camera, Climate, Clouds, Effects, Emitter, EmitterKind, Environment, Fog,
    Foliage, GROUND_KINDS, Ground, GroundLayer, GroundTextures, ImageData, InlandWater, InstanceId,
    LAVA_BURST_PERIOD, Landscape, Lava, Light, Material, MaterialId, MeshData, MeshId, Moon,
    NightSky, Ocean, Precipitation, Spot, Sun, Surfaces, TextureId, Vertex, Waterfall, Weather,
    lava_burst_glow,
};

pub mod props;
pub mod world;

/// Procedural terrain generation: see [`world`] for turning the result into
/// something the renderer draws.
pub mod terrain {
    pub use tarn_terrain::*;
}

/// Importing models and images from files.
pub mod asset {
    pub use tarn_asset::*;
}

/// The hardware layer, for applications that record their own GPU work.
pub mod rhi {
    pub use tarn_rhi::*;
}

/// The most commonly used items, for glob import.
///
/// ```
/// use tarn::prelude::*;
///
/// let camera = Camera::looking_at(vec3(0.0, 50.0, 0.0), Vec3::ZERO);
/// let mut cvars = CVars::new();
/// # let _ = (camera, &mut cvars);
/// ```
pub mod prelude {
    pub use tarn_core::math::*;
    pub use tarn_core::{CVar, CVars, Error, Handle, Pool, Result};
    pub use tarn_render::{
        AutoExposure, DebugView, DepthOfField, HdrOutput, LightingMode, Preset, RenderSettings,
        Renderer, RendererDesc, UpscaleQuality, Upscaling, View,
    };
    pub use tarn_rhi::{Device, DeviceDesc, DisplayInfo, Format, Swapchain};
    pub use tarn_scene::{
        Atmosphere, Calendar, Camera, Climate, Clouds, Environment, Fog, Foliage, Ground,
        GroundLayer, GroundTextures, ImageData, InlandWater, InstanceId, Landscape, Light,
        Material, MaterialId, MeshData, MeshId, Moon, NightSky, Ocean, Precipitation, Spot, Sun,
        Surfaces, TextureId, Weather,
    };
}
