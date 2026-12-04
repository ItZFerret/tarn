//! The renderer: frame pipeline and feature passes.
//!
//! [`Renderer`] owns the GPU scene (meshes, textures, materials, instances)
//! and draws it each frame: geometry into a G-buffer, ray-traced lighting
//! with a denoiser, a physically based sky with volumetric clouds, the
//! landscape, the ocean and inland water, AMD FSR upscaling, and
//! post-processing onto the back buffer. The passes of a frame are listed in
//! order in `docs/design/11-as-built.md`.
//!
//! Shaders are compiled from the repository's `shaders/` directory and are
//! reloaded live when edited; see [`Pipelines`].
//!
//! Design: `docs/design/04-frame-pipeline.md` through
//! `docs/design/10-post-and-display.md`.

mod clouds;
mod frame;
mod landscape;
mod lighting;
mod ocean;
mod pipelines;
mod post;
mod renderer;
mod scene;
mod sky;
mod targets;

pub use pipelines::{PipelineId, Pipelines, RasterDesc};
pub use post::AutoExposure;
pub use renderer::{
    DebugView, LightingMode, RenderSettings, Renderer, RendererDesc, Upscaling, View,
};
pub use tarn_fsr::Quality as UpscaleQuality;
pub use tarn_fsr::{FrameGenerator, GenerationFrame};
