//! Pipelines built from shader files, recompiled live when the files change.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tarn_core::{Handle, Result};
use tarn_rhi::{BlendMode, CullMode, DepthMode, Device, Format, GraphicsPipelineDesc, Pipeline};
use tarn_shader::{Compiler, ShaderDesc, Stage, Watch};
use tracing::{error, info};

/// How often shader files are checked for changes.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Identifies a pipeline in a [`Pipelines`] collection. Unlike a raw pipeline
/// handle it stays valid when the pipeline is rebuilt after a shader edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipelineId(u32);

/// Describes a rasterization pipeline by its shader file and fixed state.
///
/// The vertex and pixel shaders live in the same file, with entry points
/// `vs_main` and `ps_main`.
#[derive(Clone, Debug)]
pub struct RasterDesc {
    /// Shader file, relative to the shader root.
    pub shader: String,
    /// Preprocessor definitions applied to both stages.
    pub defines: Vec<(String, String)>,
    /// Formats of the color targets.
    pub color_formats: Vec<Format>,
    /// Format of the depth target, if any.
    pub depth_format: Option<Format>,
    /// Depth test behavior.
    pub depth: DepthMode,
    /// Face culling.
    pub cull: CullMode,
    /// Blending.
    pub blend: BlendMode,
}

impl RasterDesc {
    /// A pipeline with one color target, no depth, no culling and no blending:
    /// the usual setup for a full-screen pass.
    pub fn fullscreen(shader: &str, format: Format) -> Self {
        Self {
            shader: shader.to_owned(),
            defines: Vec::new(),
            color_formats: vec![format],
            depth_format: None,
            depth: DepthMode::Off,
            cull: CullMode::None,
            blend: BlendMode::Opaque,
        }
    }
}

enum Recipe {
    Compute(ShaderDesc),
    Raster(RasterDesc),
}

struct Entry {
    recipe: Recipe,
    pipeline: Handle<Pipeline>,
    watch: Watch,
}

/// Every pipeline the renderer uses, with shader hot reload.
///
/// Call [`poll`](Pipelines::poll) once a frame. When a shader file (or
/// anything it includes) changes on disk, the affected pipelines are rebuilt.
/// If the new source fails to compile, the error is logged and the previous
/// pipeline stays in use, so a typo never takes the renderer down.
pub struct Pipelines {
    compiler: Compiler,
    entries: Vec<Entry>,
    last_poll: Instant,
}

impl Pipelines {
    /// Creates an empty collection that compiles shaders from `shader_dir`.
    pub fn new(shader_dir: PathBuf, cache_dir: Option<PathBuf>) -> Result<Self> {
        Ok(Self {
            compiler: Compiler::new(shader_dir, cache_dir)?,
            entries: Vec::new(),
            last_poll: Instant::now(),
        })
    }

    /// Adds a compute pipeline from a shader file whose entry point is `main`.
    pub fn compute(&mut self, device: &mut Device, shader: &str) -> Result<PipelineId> {
        self.compute_with(device, ShaderDesc::compute(shader))
    }

    /// Adds a compute pipeline with a custom entry point or defines.
    pub fn compute_with(&mut self, device: &mut Device, desc: ShaderDesc) -> Result<PipelineId> {
        self.add(device, Recipe::Compute(desc))
    }

    /// Adds a rasterization pipeline.
    pub fn raster(&mut self, device: &mut Device, desc: RasterDesc) -> Result<PipelineId> {
        self.add(device, Recipe::Raster(desc))
    }

    fn add(&mut self, device: &mut Device, recipe: Recipe) -> Result<PipelineId> {
        let (pipeline, dependencies) = build(&self.compiler, device, &recipe)?;
        self.entries.push(Entry { recipe, pipeline, watch: Watch::new(&dependencies) });
        Ok(PipelineId(self.entries.len() as u32 - 1))
    }

    /// The current pipeline for an id.
    pub fn get(&self, id: PipelineId) -> Handle<Pipeline> {
        self.entries[id.0 as usize].pipeline
    }

    /// Rebuilds pipelines whose shader files changed. Returns how many were
    /// rebuilt. Cheap to call every frame: files are checked a few times a
    /// second.
    pub fn poll(&mut self, device: &mut Device) -> usize {
        if self.last_poll.elapsed() < POLL_INTERVAL {
            return 0;
        }
        self.last_poll = Instant::now();
        let mut rebuilt = 0;
        for entry in &mut self.entries {
            if !entry.watch.changed() {
                continue;
            }
            match build(&self.compiler, device, &entry.recipe) {
                Ok((pipeline, dependencies)) => {
                    device.destroy_pipeline(entry.pipeline);
                    entry.pipeline = pipeline;
                    entry.watch = Watch::new(&dependencies);
                    rebuilt += 1;
                }
                Err(error) => error!("shader reload failed, keeping the old version: {error}"),
            }
        }
        if rebuilt > 0 {
            info!(pipelines = rebuilt, "shaders reloaded");
        }
        rebuilt
    }
}

fn build(
    compiler: &Compiler,
    device: &mut Device,
    recipe: &Recipe,
) -> Result<(Handle<Pipeline>, Vec<PathBuf>)> {
    match recipe {
        Recipe::Compute(desc) => {
            let shader = compiler.compile(desc)?;
            let pipeline = device.create_compute_pipeline(&desc.path, &shader.bytes)?;
            device.expect_pass_constants(pipeline, shader.pass_constants);
            Ok((pipeline, shader.dependencies))
        }
        Recipe::Raster(desc) => {
            let stage = |entry: &str, stage| ShaderDesc {
                path: desc.shader.clone(),
                entry: entry.to_owned(),
                stage,
                defines: desc.defines.clone(),
            };
            let vertex = compiler.compile(&stage("vs_main", Stage::Vertex))?;
            let pixel = compiler.compile(&stage("ps_main", Stage::Pixel))?;
            let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
                name: &desc.shader,
                vertex_shader: &vertex.bytes,
                pixel_shader: &pixel.bytes,
                color_formats: &desc.color_formats,
                depth_format: desc.depth_format,
                depth: desc.depth,
                cull: desc.cull,
                blend: desc.blend,
            })?;
            device.expect_pass_constants(pipeline, vertex.pass_constants.max(pixel.pass_constants));
            let mut dependencies = vertex.dependencies;
            dependencies.extend(pixel.dependencies);
            Ok((pipeline, dependencies))
        }
    }
}
