//! The renderer: owns the GPU scene and runs the frame.

use std::cell::Cell;
use std::path::PathBuf;

use tarn_core::math::*;
use tarn_core::{Error, Handle, Result};
use tarn_fsr::{GenerationFrame, Quality, UpscaleFrame, Upscaler};
use tarn_graph::{RenderGraph, TransientPool};
use tarn_rhi::*;
use tarn_scene::*;
use tracing::{info, warn};

use crate::clouds::CloudSystem;
use crate::frame::*;
use crate::landscape::{LandscapeConstants, LandscapeSystem};
use crate::lens::{Lens, LensInputs};
use crate::local_lights::LocalLights;
use crate::ocean::OceanSystem;
use crate::overlay::Overlay;
use crate::pipelines::{PipelineId, Pipelines, RasterDesc};
use crate::post::{AutoExposure, Post, PostFrame};
#[cfg(feature = "radiance-cache")]
use crate::radiance_cache::RadianceCachePasses;
use crate::ray_regeneration::RayRegeneration;
use crate::effects::EffectsSystem;
use crate::ripples::Ripples;
use crate::scene::GpuScene;
use crate::sky::Sky;
use crate::targets::Targets;
use crate::weather::WeatherPasses;

/// Where the renderer finds its shaders and how large its output is.
#[derive(Clone, Debug)]
pub struct RendererDesc {
    /// The directory holding Tarn's HLSL files (the repository's `shaders/`).
    pub shader_dir: PathBuf,
    /// Where compiled shaders are cached, if anywhere.
    pub shader_cache_dir: Option<PathBuf>,
    /// Output width in pixels.
    pub width: u32,
    /// Output height in pixels.
    pub height: u32,
}

/// The viewpoint and time of one frame.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// The camera.
    pub camera: Camera,
    /// Seconds since the application started.
    pub time: f32,
    /// Seconds since the previous frame.
    pub delta_time: f32,
}

/// How the frame is lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightingMode {
    /// Rasterized primary visibility with ray-traced sun shadows, one-bounce
    /// global illumination and reflections, denoised. The real-time default.
    #[default]
    Hybrid,
    /// Real-time path tracing: the hybrid mode's pipeline (rasterized primary
    /// visibility, one sample per pixel, denoised) with whole light paths
    /// traced where the hybrid mode stops after one bounce. Light reaches
    /// deeper into shade and reflections show lit, reflecting surfaces, at
    /// the cost of more rays. See [`RenderSettings::path_bounces`].
    PathTraced,
    /// The progressive reference path tracer. Converges to ground truth while
    /// the camera and scene hold still; every other mode is judged against it.
    Reference,
}

/// How the frame gets from the resolution it is rendered at to the
/// resolution it is displayed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upscaling {
    /// Render at display resolution, without temporal anti-aliasing.
    Off,
    /// Render at a lower resolution (or the same, for
    /// [`UpscaleQuality::NativeAa`](Quality::NativeAa)) and let AMD FSR
    /// reconstruct a sharp, anti-aliased image from several frames. Falls
    /// back to [`Upscaling::Off`] where FSR is unavailable. The reference
    /// renderer always renders at display resolution.
    Fsr(Quality),
}

impl Default for Upscaling {
    fn default() -> Self {
        Upscaling::Fsr(Quality::Quality)
    }
}

/// Which intermediate result to show instead of the final image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugView {
    /// The final image.
    #[default]
    None,
    /// Diffuse albedo.
    Albedo,
    /// World-space shading normals.
    Normals,
    /// Roughness.
    Roughness,
    /// View depth, banded every 10 m.
    Depth,
    /// Motion vectors, amplified.
    Motion,
    /// Denoised sun visibility (shadows).
    SunVisibility,
    /// Denoised indirect diffuse light, before albedo.
    IndirectDiffuse,
    /// Denoised indirect specular light, before albedo.
    IndirectSpecular,
}

/// Settings that can be changed at any time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSettings {
    /// Which integrator lights the frame.
    pub lighting: LightingMode,
    /// Whether the hybrid integrator's output is denoised. Turning this off
    /// shows the raw one-sample-per-pixel signal.
    pub denoise: bool,
    /// Longest path the reference renderer follows, in bounces.
    pub reference_bounces: u32,
    /// Whether the reference renderer path traces the clouds (paths enter
    /// the cloud volume and scatter inside it) rather than compositing the
    /// real-time clouds over its image. Slower per sample, and the ground
    /// truth to judge the real-time clouds against.
    pub reference_clouds: bool,
    /// How many surfaces a path visits after the one on screen in
    /// [`LightingMode::PathTraced`]. One is what the hybrid mode does; three
    /// is close to the reference outdoors.
    pub path_bounces: u32,
    /// Exposure value (EV100) used when automatic exposure is off, and as
    /// its starting point. 15 suits full sun, 12 an overcast day.
    pub exposure_ev: f32,
    /// Automatic exposure.
    pub auto_exposure: AutoExposure,
    /// How much of the blurred frame is mixed back in as glow (0 = none).
    pub bloom: f32,
    /// Tone-curve contrast; 1 is neutral.
    pub contrast: f32,
    /// Color saturation; 1 is neutral.
    pub saturation: f32,
    /// How the frame is brought to display resolution.
    pub upscaling: Upscaling,
    /// Extra sharpening applied by the upscaler, from 0 (none) to 1.
    pub sharpness: f32,
    /// What to display.
    pub debug_view: DebugView,
    /// Samples along each view ray through fog; 0 turns fog off. More
    /// samples mean less noise in thin light shafts.
    pub fog_steps: u32,
    /// Whether fog is shadowed by the scene (light shafts), at the cost of a
    /// ray per fog sample.
    pub fog_shadows: bool,
    /// Trace the real-time integrators' rays for only every other pixel
    /// (a checkerboard that alternates each frame) and fill in the rest from
    /// their neighbors: half the rays, for slightly softer shadows and
    /// lighting. (On the demo it saves about a fifth of the trace pass's
    /// time; rays that are skipped are the cheaper, coherent ones less often
    /// than one would hope.)
    pub checkerboard: bool,
    /// Whether falling rain and snow are drawn.
    pub precipitation: bool,
    /// Whether grass grows on the landscape near the camera.
    pub grass: bool,
    /// Denoise the hybrid integrator with AMD FSR Ray Regeneration instead
    /// of Tarn's own denoiser, where the driver and GPU support it. Falls
    /// back to Tarn's denoiser (with a warning) where they do not.
    pub ray_regeneration: bool,
    /// Let the hybrid and path-traced integrators end their paths early and
    /// look up the rest of the light in AMD FSR Radiance Caching: a small
    /// neural network that learns the scene's lighting while it runs, from a
    /// few longer paths traced each frame. It replaces the reprojection of
    /// last frame's light (hybrid) and shortens paths (path-traced), at
    /// some GPU time and a few hundred megabytes of memory. Needs the FSR
    /// DLLs and a DirectX 12 GPU with shader model 6.6; falls back to
    /// lighting without it (with a warning) where they are missing.
    /// Experimental: exists only with the `radiance-cache` feature.
    #[cfg(feature = "radiance-cache")]
    pub radiance_cache: bool,
    /// Motion blur, as the fraction of the frame time the virtual shutter
    /// is open (0 = off, 0.5 = a film camera's 180° shutter).
    pub motion_blur: f32,
    /// Depth of field, or `None` for everything in focus.
    pub depth_of_field: Option<DepthOfField>,
    /// Split screen: the right half shows the reference path tracer, left
    /// the real-time integrator, divided by a white line. The reference
    /// half starts over whenever the view changes and converges while it
    /// holds still. Ignored when [`lighting`](Self::lighting) is already
    /// the reference.
    pub compare: bool,
    /// How bright an HDR display is driven. Used when the output texture is
    /// HDR10 ([`Format::R10G10B10A2Unorm`](tarn_rhi::Format)); ignored for SDR.
    pub hdr: HdrOutput,
}

/// Brightness of HDR output, for [`RenderSettings::hdr`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrOutput {
    /// Nits for a white page (an exposed value of 1): what SDR white would
    /// be. 200 suits a dim room; raise it in a bright one.
    pub paper_white: f32,
    /// The display's peak brightness in nits. The brightest highlights
    /// (the sun, glints on water) roll off toward this. Set it from
    /// [`DisplayInfo::max_luminance`](tarn_rhi::DisplayInfo::max_luminance).
    pub peak: f32,
}

impl Default for HdrOutput {
    fn default() -> Self {
        Self { paper_white: 200.0, peak: 1000.0 }
    }
}

/// A bundle of settings that trades image quality for speed; see
/// [`RenderSettings::with_preset`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    /// For integrated and older GPUs: FSR Performance, checkerboard tracing,
    /// no grass, fog without light shafts.
    Low,
    /// FSR Balanced, everything on.
    Medium,
    /// FSR Quality, everything on. The defaults.
    High,
    /// The path-traced integrator with three bounces, FSR anti-aliasing at
    /// native resolution, finer fog.
    Ultra,
}

impl Preset {
    /// Every preset, from fastest to best looking.
    pub const ALL: [Preset; 4] = [Preset::Low, Preset::Medium, Preset::High, Preset::Ultra];

    /// The preset called `name` ("low", "medium", "high" or "ultra").
    pub fn from_name(name: &str) -> Option<Preset> {
        Self::ALL.into_iter().find(|preset| preset.name().eq_ignore_ascii_case(name))
    }

    /// The preset's name in lower case.
    pub fn name(self) -> &'static str {
        match self {
            Preset::Low => "low",
            Preset::Medium => "medium",
            Preset::High => "high",
            Preset::Ultra => "ultra",
        }
    }
}

impl RenderSettings {
    /// These settings with the ones that cost GPU time set for `preset`.
    /// Exposure, color, debug views and lens settings are kept.
    pub fn with_preset(self, preset: Preset) -> Self {
        let (lighting, quality, fog_steps, fog_shadows, grass) = match preset {
            Preset::Low => (LightingMode::Hybrid, Quality::Performance, 8, false, false),
            Preset::Medium => (LightingMode::Hybrid, Quality::Balanced, 12, true, true),
            Preset::High => (LightingMode::Hybrid, Quality::Quality, 16, true, true),
            Preset::Ultra => (LightingMode::PathTraced, Quality::NativeAa, 24, true, true),
        };
        Self {
            lighting,
            upscaling: Upscaling::Fsr(quality),
            path_bounces: 3,
            fog_steps,
            fog_shadows,
            grass,
            checkerboard: preset == Preset::Low,
            ..self
        }
    }
}

/// A camera lens's focus, for [`RenderSettings::depth_of_field`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthOfField {
    /// Distance to the plane in focus, in meters.
    pub focus_distance: f32,
    /// Aperture as an f-number: smaller is a wider lens opening and a
    /// shallower depth of field. f/2.8 blurs the background strongly.
    pub f_number: f32,
    /// Focal length of the lens in millimeters, for a 36 mm wide sensor.
    /// Longer lenses blur more at the same f-number.
    pub focal_length: f32,
}

impl Default for DepthOfField {
    fn default() -> Self {
        Self { focus_distance: 10.0, f_number: 2.8, focal_length: 50.0 }
    }
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            lighting: LightingMode::Hybrid,
            denoise: true,
            reference_bounces: 8,
            reference_clouds: true,
            path_bounces: 3,
            exposure_ev: 14.0,
            auto_exposure: AutoExposure::default(),
            bloom: 0.045,
            contrast: 1.15,
            saturation: 1.15,
            upscaling: Upscaling::default(),
            sharpness: 0.0,
            debug_view: DebugView::None,
            fog_steps: 16,
            fog_shadows: true,
            checkerboard: false,
            precipitation: true,
            grass: true,
            ray_regeneration: false,
            #[cfg(feature = "radiance-cache")]
            radiance_cache: false,
            motion_blur: 0.5,
            depth_of_field: None,
            compare: false,
            hdr: HdrOutput::default(),
        }
    }
}

/// What the previous frame looked through, for motion vectors.
#[derive(Clone, Copy)]
struct PreviousView {
    view_proj_no_jitter: Mat4,
    camera_position: Vec3,
    jitter: [f32; 2],
}

/// Sun elevation, in degrees, below which the moon becomes the key light.
const MOON_TAKES_OVER: f32 = -9.0;
/// Color of moonlight: sunlight reflected by grey rock, shown slightly blue
/// the way night vision sees it.
const MOONLIGHT: Vec3 = Vec3::new(0.82, 0.9, 1.0);

/// The exposure FSR is told colors were stored with is relative to this one
/// (EV100 12), which keeps the numbers it works with near 1.
const UPSCALER_REFERENCE_EV: f32 = 12.0;

/// The renderer.
///
/// Add meshes, textures, materials and instances, then call
/// [`render`](Renderer::render) once per frame:
///
/// ```no_run
/// # use tarn_render::*;
/// # use tarn_rhi::*;
/// # use tarn_scene::*;
/// # use tarn_core::math::*;
/// # fn frame(device: &mut Device, renderer: &mut Renderer, back_buffer: tarn_core::Handle<Texture>)
/// # -> tarn_core::Result<()> {
/// let cube = renderer.add_mesh(device, &MeshData::cuboid(Vec3::splat(0.5)))?;
/// let material = renderer.add_material(Material::default());
/// renderer.add_instance(cube, material, Mat4::IDENTITY);
///
/// let view = View {
///     camera: Camera::looking_at(vec3(2.0, 1.5, 3.0), Vec3::ZERO),
///     time: 0.0,
///     delta_time: 1.0 / 60.0,
/// };
/// renderer.render(device, &view, back_buffer)?;
/// # Ok(())
/// # }
/// ```
pub struct Renderer {
    pub(crate) pipelines: Pipelines,
    pub(crate) scene: GpuScene,
    pub(crate) targets: Targets,
    sky: Sky,
    clouds: CloudSystem,
    ocean: OceanSystem,
    landscape: Option<LandscapeSystem>,
    post: Post,
    /// Size of the image handed to [`render`](Renderer::render)'s output.
    display: [u32; 2],
    upscaler: Option<Upscaler>,
    /// Set when FSR could not be started, so it is not retried every frame.
    upscaler_unavailable: bool,
    /// The upscaler's output, at display resolution.
    upscaled: Option<Handle<Texture>>,
    /// Whether the upscaler must forget earlier frames.
    upscale_reset: bool,
    /// Set when frame generation must not blend the next frame with the
    /// one before it.
    generation_reset: bool,
    previous: Option<PreviousView>,
    pub(crate) frame_index: u32,
    /// Whether last frame left lighting history that this frame may reuse.
    pub(crate) has_history: bool,
    /// Samples accumulated by the reference renderer, and what they are of.
    pub(crate) reference_samples: u32,
    reference_key: Option<(Mat4, u64, [u32; 2], Environment, u32, bool)>,

    gbuffer: PipelineId,
    gbuffer_double_sided: PipelineId,
    grass: PipelineId,
    sky_motion: PipelineId,
    pub(crate) trace: PipelineId,
    pub(crate) checkerboard_fill: PipelineId,
    pub(crate) temporal: PipelineId,
    pub(crate) atrous: PipelineId,
    pub(crate) composite: PipelineId,
    pub(crate) path_trace: PipelineId,
    /// The split-screen compare view (`post/compare.hlsl`).
    compare: PipelineId,
    /// AMD FSR Ray Regeneration, the optional replacement for Tarn's denoiser.
    pub(crate) ray_regeneration: RayRegeneration,
    /// AMD FSR Radiance Caching, the optional end of the real-time paths.
    #[cfg(feature = "radiance-cache")]
    pub(crate) radiance_cache: RadianceCachePasses,
    weather: WeatherPasses,
    /// Interactive ripples on the water around the camera.
    ripples: Ripples,
    /// Waterfalls, lava and particles.
    effects: EffectsSystem,
    lens: Lens,
    overlay: Overlay,
    /// The textures that the display passes (upscaling to tone mapping)
    /// keep only for a frame, owned by the render graph.
    graph_pool: TransientPool<Device>,
    /// What the render graph did last, to log when it changes.
    graph_summary: String,
    pub(crate) local_lights: LocalLights,
    /// The last frame before tone mapping and the factor to nits.
    last_hdr: Option<(Handle<Texture>, f32)>,

    /// Settings that can be changed between frames.
    pub settings: RenderSettings,
    /// The sun, the air and (later) clouds and water.
    pub environment: Environment,
}

impl Renderer {
    /// Creates a renderer. Compiles every shader, which takes a few seconds
    /// the first time and is instant afterwards if a cache directory is set.
    pub fn new(device: &mut Device, desc: &RendererDesc) -> Result<Self> {
        let mut pipelines = Pipelines::new(desc.shader_dir.clone(), desc.shader_cache_dir.clone())?;
        let gbuffer_desc = |cull| RasterDesc {
            shader: "geometry/gbuffer.hlsl".into(),
            defines: Vec::new(),
            color_formats: Targets::GBUFFER_FORMATS.to_vec(),
            depth_format: Some(Format::D32Float),
            depth: DepthMode::TestAndWrite,
            cull,
            blend: BlendMode::Opaque,
        };
        let gbuffer = pipelines.raster(device, gbuffer_desc(CullMode::Back))?;
        let gbuffer_double_sided = pipelines.raster(device, gbuffer_desc(CullMode::None))?;
        let grass = pipelines.raster(
            device,
            RasterDesc { shader: "terrain/grass.hlsl".into(), ..gbuffer_desc(CullMode::None) },
        )?;
        let sky_motion = pipelines.raster(
            device,
            RasterDesc {
                shader: "geometry/sky_motion.hlsl".into(),
                defines: Vec::new(),
                color_formats: vec![Targets::GBUFFER_FORMATS[3]],
                depth_format: Some(Format::D32Float),
                depth: DepthMode::Equal,
                cull: CullMode::None,
                blend: BlendMode::Opaque,
            },
        )?;
        let trace = pipelines.compute(device, "lighting/trace.hlsl")?;
        let checkerboard_fill = pipelines.compute(device, "lighting/checkerboard_fill.hlsl")?;
        let temporal = pipelines.compute(device, "denoise/temporal.hlsl")?;
        let atrous = pipelines.compute(device, "denoise/atrous.hlsl")?;
        let composite = pipelines.compute(device, "lighting/composite.hlsl")?;
        let path_trace = pipelines.compute(device, "reference/path_trace.hlsl")?;
        let compare = pipelines.compute(device, "post/compare.hlsl")?;
        let ray_regeneration = RayRegeneration::new(device, &mut pipelines)?;
        #[cfg(feature = "radiance-cache")]
        let radiance_cache = RadianceCachePasses::new(device, &mut pipelines)?;
        let post = Post::new(device, &mut pipelines)?;

        let sky = Sky::new(device, &mut pipelines)?;
        let clouds =
            CloudSystem::new(device, &mut pipelines, desc.width.max(1), desc.height.max(1))?;

        let ocean = OceanSystem::new(device, &mut pipelines)?;
        let weather = WeatherPasses::new(device, &mut pipelines)?;
        let ripples = Ripples::new(device, &mut pipelines)?;
        let effects = EffectsSystem::new(device, &mut pipelines)?;
        let lens = Lens::new(device, &mut pipelines)?;
        let overlay = Overlay::new(device, &mut pipelines)?;
        let local_lights = LocalLights::new(device, &mut pipelines)?;

        Ok(Self {
            pipelines,
            sky,
            clouds,
            ocean,
            landscape: None,
            scene: GpuScene::new(device)?,
            targets: Targets::new(device, desc.width.max(1), desc.height.max(1))?,
            display: [desc.width.max(1), desc.height.max(1)],
            upscaler: None,
            upscaler_unavailable: false,
            upscaled: None,
            upscale_reset: true,
            generation_reset: true,
            previous: None,
            frame_index: 0,
            has_history: false,
            reference_samples: 0,
            reference_key: None,
            gbuffer,
            gbuffer_double_sided,
            grass,
            sky_motion,
            trace,
            checkerboard_fill,
            temporal,
            atrous,
            composite,
            path_trace,
            compare,
            ray_regeneration,
            #[cfg(feature = "radiance-cache")]
            radiance_cache,
            weather,
            ripples,
            effects,
            lens,
            overlay,
            graph_pool: TransientPool::new(),
            graph_summary: String::new(),
            local_lights,
            last_hdr: None,
            post,
            settings: RenderSettings::default(),
            environment: Environment::default(),
        })
    }

    /// The last rendered frame before bloom and tone mapping, at display
    /// resolution (an `Rgba16Float` texture), and the factor that turns its
    /// values into luminance in nits (cd/m²). Read it with
    /// [`Device::read_texture`] after [`render`](Self::render) to save an
    /// HDR image; the next `render` may reuse the texture. `None` before the
    /// first frame.
    pub fn hdr_frame(&self) -> Option<(Handle<Texture>, f32)> {
        self.last_hdr
    }

    /// Drops something into the water at world `position` (only x and z
    /// matter): it pushes a patch `radius` meters wide `depth` meters down,
    /// and ripples spread from there. Ripples are simulated in a window
    /// about 128 m wide that follows the camera; drops outside it are lost.
    /// A stone the size of a fist is about `radius` 0.15, `depth` 0.05.
    pub fn drop_into_water(&mut self, position: Vec3, radius: f32, depth: f32) {
        self.ripples.drop_at(position.xz(), radius, depth);
    }

    /// Replaces the waterfalls, lava and particle sources drawn with
    /// `effects`. The light that lava gives off is not included: add local
    /// lights for it (see [`set_lights`](Self::set_lights)).
    pub fn set_effects(&mut self, device: &mut Device, effects: &Effects) -> Result<()> {
        self.effects.set(device, effects)
    }

    /// Replaces the local lights (lamps, lanterns, fires) with `lights`.
    /// Call it again whenever one moves or changes; it is cheap for a few
    /// hundred lights.
    pub fn set_lights(&mut self, device: &mut Device, lights: &[Light]) -> Result<()> {
        self.local_lights.set(device, lights)
    }

    /// Draws an [`egui`] user interface over `output` (the texture just
    /// passed to [`render`](Self::render)): `primitives` and `textures` as
    /// `egui::Context::tessellate` and `egui::FullOutput::textures_delta`
    /// give them, at `pixels_per_point` pixels per egui point. Leaves
    /// `output` ready to present. On an HDR10 output, white UI is shown at
    /// [`HdrOutput::paper_white`].
    pub fn render_overlay(
        &mut self,
        device: &mut Device,
        output: Handle<Texture>,
        primitives: &[egui::ClippedPrimitive],
        textures: &egui::TexturesDelta,
        pixels_per_point: f32,
    ) -> Result<()> {
        self.overlay.paint(
            device,
            &self.pipelines,
            output,
            (primitives, textures, pixels_per_point),
            self.settings.hdr,
            false,
        )
    }

    /// Draws an [`egui`] user interface into `layer`, a texture of its own,
    /// instead of over the frame: as [`render_overlay`](Self::render_overlay)
    /// does, but `layer` is cleared to transparent first and left in the
    /// [`ResourceState::ShaderRead`]
    /// state, holding sRGB-encoded color with premultiplied alpha.
    ///
    /// This is for frame generation: draw into
    /// [`FrameGenerator::ui_layer`](tarn_fsr::FrameGenerator::ui_layer), and
    /// the frame-generation swapchain blends the interface over every frame
    /// it shows instead of interpolating it with the scene.
    pub fn render_overlay_layer(
        &mut self,
        device: &mut Device,
        layer: Handle<Texture>,
        primitives: &[egui::ClippedPrimitive],
        textures: &egui::TexturesDelta,
        pixels_per_point: f32,
    ) -> Result<()> {
        self.overlay.paint(
            device,
            &self.pipelines,
            layer,
            (primitives, textures, pixels_per_point),
            self.settings.hdr,
            true,
        )
    }

    /// Changes the output size. Render targets are recreated at the start
    /// of the next frame.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.display = [width.max(1), height.max(1)];
    }

    /// The resolution the scene is rendered at, before upscaling.
    pub fn render_size(&self) -> [u32; 2] {
        [self.targets.width, self.targets.height]
    }

    /// The name of the AMD FSR version upscaling the frame, if any.
    pub fn upscaler_name(&self) -> Option<&str> {
        self.upscaler.as_ref().map(Upscaler::provider)
    }

    /// Brings render targets and the upscaler in line with the display size
    /// and the upscaling setting. Does nothing when they already are.
    fn configure(&mut self, device: &mut Device) -> Result<()> {
        let [width, height] = self.display;
        let quality = match (self.settings.upscaling, self.settings.lighting) {
            (Upscaling::Fsr(quality), LightingMode::Hybrid | LightingMode::PathTraced)
                if !self.upscaler_unavailable =>
            {
                Some(quality)
            }
            _ => None,
        };
        let render = quality.map_or((width, height), |quality| quality.render_size(width, height));
        let targets_fit = (self.targets.width, self.targets.height) == render;
        let upscaler_fits = match (&self.upscaler, quality) {
            (Some(upscaler), Some(_)) => upscaler.display_size() == self.display,
            (None, None) => true,
            _ => false,
        };
        if targets_fit && upscaler_fits {
            return Ok(());
        }

        // The GPU may still be using what is about to be replaced.
        device.flush()?;
        self.upscaler = None;
        self.ray_regeneration.release();
        #[cfg(feature = "radiance-cache")]
        self.radiance_cache.release(device);
        if let Some(texture) = self.upscaled.take() {
            device.destroy_texture(texture);
        }
        if !targets_fit {
            self.targets.destroy(device);
            self.targets = Targets::new(device, render.0, render.1)?;
            self.clouds.resize(device, render.0, render.1)?;
        }
        // Its textures have the old sizes; it would free them by itself
        // after a few frames.
        self.graph_pool.clear(device);
        self.previous = None;
        self.has_history = false;
        self.reference_key = None;
        self.upscale_reset = true;
        self.generation_reset = true;

        if quality.is_some() {
            match Upscaler::new(device, [render.0, render.1], self.display) {
                Ok(upscaler) => {
                    info!(
                        version = upscaler.provider(),
                        render_width = render.0,
                        render_height = render.1,
                        display_width = width,
                        display_height = height,
                        "AMD FSR upscaling enabled"
                    );
                    self.upscaler = Some(upscaler);
                    self.upscaled = Some(device.create_texture(&TextureDesc::new_2d(
                        "upscaled color",
                        width,
                        height,
                        Format::Rgba16Float,
                        TextureUsage::STORAGE | TextureUsage::SAMPLED,
                    ))?);
                }
                Err(error) => {
                    warn!("{error}; rendering without upscaling");
                    self.upscaler_unavailable = true;
                    return self.configure(device);
                }
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Scene
    // ---------------------------------------------------------------------

    /// Uploads a mesh.
    pub fn add_mesh(&mut self, device: &mut Device, mesh: &MeshData) -> Result<MeshId> {
        self.scene.add_mesh(device, mesh, true)
    }

    /// Uploads a mesh that is only ever drawn as a level of detail of another
    /// mesh (see [`set_mesh_lods`](Self::set_mesh_lods)). It gets no
    /// ray-tracing acceleration structure, which saves memory and loading
    /// time, and so cannot be instanced itself.
    pub fn add_lod_mesh(&mut self, device: &mut Device, mesh: &MeshData) -> Result<MeshId> {
        self.scene.add_mesh(device, mesh, false)
    }

    /// Gives a mesh levels of detail. From then on, an instance of `mesh` is
    /// drawn with the first entry of `lods` whose distance (in meters, for an
    /// instance at scale one) is farther than the instance is from the
    /// camera, and not at all beyond the last. `mesh` itself is still what
    /// rays hit, so it should be one of the cheaper levels.
    ///
    /// ```no_run
    /// # use tarn_render::*;
    /// # use tarn_scene::*;
    /// # fn example(renderer: &mut Renderer, [full, medium, coarse]: [MeshId; 3]) {
    /// // Full detail to 30 m, medium to 150 m, coarse to 1 km, then nothing.
    /// renderer.set_mesh_lods(medium, &[(full, 30.0), (medium, 150.0), (coarse, 1000.0)]);
    /// # }
    /// ```
    pub fn set_mesh_lods(&mut self, mesh: MeshId, lods: &[(MeshId, f32)]) {
        self.scene.set_mesh_lods(mesh, lods);
    }

    /// Draws `mesh` with `material` whatever material its instance has. For
    /// a level of detail that needs textures of its own, such as an imposter
    /// (see `tarn::asset::bake_imposter`): give the imposter's mesh its
    /// material here, then list it in [`set_mesh_lods`](Self::set_mesh_lods).
    pub fn set_mesh_material(&mut self, mesh: MeshId, material: MaterialId) {
        self.scene.set_mesh_material(mesh, material);
    }

    /// Uploads a texture, generating its mip chain if it has none.
    pub fn add_texture(&mut self, device: &mut Device, image: &ImageData) -> Result<TextureId> {
        self.scene.add_texture(device, image, "texture")
    }

    /// Registers a material.
    pub fn add_material(&mut self, material: Material) -> MaterialId {
        self.scene.add_material(material)
    }

    /// Replaces a material's parameters.
    pub fn set_material(&mut self, id: MaterialId, material: Material) {
        self.scene.set_material(id, material);
    }

    /// Reads back a material's parameters.
    pub fn material(&self, id: MaterialId) -> &Material {
        self.scene.material(id)
    }

    /// Gives the world its ground: uploads a landscape and adds it to the
    /// scene. A renderer holds one landscape; a second call is an error.
    ///
    /// This uploads a mesh and an acceleration structure for every tile of
    /// the heightfield and blocks until the GPU has them, which takes about a
    /// second for a 2048 x 2048 landscape.
    pub fn set_landscape(&mut self, device: &mut Device, landscape: &Landscape) -> Result<()> {
        if self.landscape.is_some() {
            return Err(Error::Config("the renderer already has a landscape".into()));
        }
        self.landscape = Some(LandscapeSystem::new(device, &mut self.scene, landscape)?);
        Ok(())
    }

    /// Places a mesh in the world. `world` maps mesh space to world space and
    /// may translate, rotate and uniformly scale.
    pub fn add_instance(&mut self, mesh: MeshId, material: MaterialId, world: Mat4) -> InstanceId {
        self.scene.add_instance(mesh, material, world)
    }

    /// Moves an instance. Motion vectors follow automatically.
    pub fn set_transform(&mut self, instance: InstanceId, world: Mat4) {
        self.scene.set_transform(instance, world);
    }

    /// Removes an instance from the world.
    pub fn remove_instance(&mut self, instance: InstanceId) {
        self.scene.remove_instance(instance);
    }

    /// What FSR frame generation needs to know about the frame
    /// [`render`](Self::render) just drew with `view`: pass it to
    /// [`FrameGenerator::prepare`](tarn_fsr::FrameGenerator::prepare).
    ///
    /// `None` when that frame has no depth and motion vectors to interpolate
    /// with, which is the case for the reference path tracer.
    pub fn generation_frame(&mut self, view: &View) -> Option<GenerationFrame> {
        let previous = self.previous?;
        if self.settings.lighting == LightingMode::Reference {
            self.generation_reset = true;
            return None;
        }
        let camera = &view.camera;
        let world_from_view = camera.view().inverse();
        let axis = |axis: Vec4| axis.truncate().to_array();
        let frame = GenerationFrame {
            depth: self.targets.depth,
            motion: self.targets.motion,
            render_size: [self.targets.width, self.targets.height],
            jitter: previous.jitter,
            delta_time: view.delta_time,
            near: camera.near,
            fov_y: camera.fov_y,
            reset: self.generation_reset,
            camera: [
                camera.position.to_array(),
                axis(world_from_view.x_axis),
                axis(world_from_view.y_axis),
                axis(-world_from_view.z_axis),
            ],
        };
        self.generation_reset = false;
        Some(frame)
    }

    /// How many samples per pixel the reference renderer has accumulated for
    /// the current view. Zero in other lighting modes, unless the compare
    /// view ([`RenderSettings::compare`]) runs it alongside.
    pub fn reference_samples(&self) -> u32 {
        match self.settings.lighting {
            LightingMode::Reference => self.reference_samples,
            LightingMode::Hybrid | LightingMode::PathTraced if self.settings.compare => {
                self.reference_samples
            }
            LightingMode::Hybrid | LightingMode::PathTraced => 0,
        }
    }

    /// Starts the reference renderer's average over when anything it
    /// renders has changed since the last sample.
    fn restart_reference_if_changed(&mut self, view_proj_no_jitter: Mat4) {
        let key = (
            view_proj_no_jitter,
            self.scene.instance_generation,
            [self.targets.width, self.targets.height],
            self.environment,
            self.settings.reference_bounces,
            self.settings.reference_clouds,
        );
        if self.reference_key != Some(key) {
            self.reference_key = Some(key);
            self.reference_samples = 0;
        }
    }

    // ---------------------------------------------------------------------
    // Frame
    // ---------------------------------------------------------------------

    /// Renders one frame into `output` (normally the swapchain's current back
    /// buffer) and leaves it ready to present.
    pub fn render(
        &mut self,
        device: &mut Device,
        view: &View,
        output: Handle<Texture>,
    ) -> Result<()> {
        if self.pipelines.poll(device) > 0 {
            // Any shader may have changed, including the ones behind cached results.
            self.sky.invalidate();
            self.clouds.invalidate();
            self.ocean.invalidate();
            self.reference_key = None;
        }
        self.configure(device)?;
        self.scene.sync(device)?;

        let (width, height) = (self.targets.width, self.targets.height);
        let [display_width, display_height] = self.display;
        let camera = &view.camera;
        let view_matrix = camera.view();
        let proj_no_jitter = camera.projection(display_width as f32 / display_height as f32);
        // The upscaler asks for each frame to be rendered a fraction of a
        // pixel off, in a repeating pattern; over several frames that shows
        // it more of the scene than any one frame holds.
        let jitter = match &mut self.upscaler {
            Some(upscaler) => upscaler.jitter(self.frame_index, width),
            None => [0.0; 2],
        };
        let jitter_shift =
            vec3(2.0 * jitter[0] / width as f32, -2.0 * jitter[1] / height as f32, 0.0);
        let proj = Mat4::from_translation(jitter_shift) * proj_no_jitter;
        let view_proj = proj * view_matrix;
        let view_proj_no_jitter = proj_no_jitter * view_matrix;
        let mip_bias = match (&self.upscaler, self.settings.upscaling) {
            (Some(_), Upscaling::Fsr(quality)) => quality.mip_bias(),
            _ => 0.0,
        };
        let previous = self.previous.unwrap_or(PreviousView {
            view_proj_no_jitter,
            camera_position: camera.position,
            jitter,
        });
        let exposure =
            exposure_from_ev100(self.post.exposure_ev(device, &self.settings, view.delta_time)?);
        let environment = &self.environment;
        let sun = &environment.sun;
        let moon = &environment.moon;
        // The key light, the one that casts shadows: the sun, or once it
        // is well below the horizon, the moon. (By then the sun's light is
        // gone from the sky, so the switch is not seen.)
        let moonlit = sun.elevation < MOON_TAKES_OVER.to_radians();
        let (key_direction, key_illuminance, key_radius) = if moonlit {
            let illuminance = MOONLIGHT * moon.full_illuminance * moon.brightness();
            (moon.direction(), illuminance, moon.angular_radius)
        } else {
            (sun.direction(), sun.color * sun.illuminance, sun.angular_radius)
        };
        let moon_solid_angle = std::f32::consts::TAU * (1.0 - moon.angular_radius.cos());
        let surfaces = &environment.surfaces;
        let precipitation = &environment.precipitation;
        let fog = &environment.fog;
        let ocean = self.environment.ocean;
        let landscape = self
            .landscape
            .as_ref()
            .map_or(LandscapeConstants::NONE, |landscape| landscape.constants(device));
        let inland_water = self.landscape.as_ref().and_then(LandscapeSystem::water);
        let atmosphere = &self.environment.atmosphere;
        let [transmittance_lut, multiscatter_lut, sky_view_lut, aerial_volume] =
            self.sky.indices(device);
        let cloud_constants = self.clouds.begin_frame(
            device,
            &self.environment.clouds,
            camera.position,
            view.delta_time,
        );
        let [instance_buffer, mesh_buffer, material_buffer] = self.scene.table_indices(device);
        let (light_buffer, light_count) = self.local_lights.constants(device);
        let (ripple_heights, ripple_window) =
            self.ripples.next_window(device, camera.position.xz());
        let constants = FrameConstants {
            view_proj,
            inv_view_proj: view_proj.inverse(),
            view_proj_no_jitter,
            prev_view_proj_no_jitter: previous.view_proj_no_jitter,
            view: view_matrix,
            inv_view: view_matrix.inverse(),
            proj,
            inv_proj: proj.inverse(),
            camera_position: camera.position.extend(camera.near),
            prev_camera_position: previous.camera_position.extend(0.0),
            sun_direction: key_direction.extend(key_radius.cos()),
            sun_illuminance: key_illuminance.extend(key_radius),
            render_size: size_vector(width, height),
            display_size: size_vector(display_width, display_height),
            jitter: vec4(jitter[0], jitter[1], previous.jitter[0], previous.jitter[1]),
            time: view.time,
            delta_time: view.delta_time,
            frame_index: self.frame_index,
            exposure,
            instance_buffer,
            mesh_buffer,
            material_buffer,
            tlas: self.scene.tlas_index(device),
            mip_bias,
            terrain_heights: landscape.heights,
            terrain_masks: landscape.masks,
            terrain_layers: landscape.layers,
            transmittance_lut,
            multiscatter_lut,
            sky_view_lut,
            aerial_volume,
            atmosphere: vec4(
                atmosphere.air_density,
                atmosphere.haze_density,
                atmosphere.ozone,
                atmosphere.haze_range,
            ),
            cloud_base_noise: cloud_constants.textures[0],
            cloud_detail_noise: cloud_constants.textures[1],
            cloud_shadow_map: cloud_constants.textures[2],
            cloud_environment: cloud_constants.textures[3],
            cloud_layer: cloud_constants.layer,
            cloud_wind: cloud_constants.wind,
            cloud_shadow: cloud_constants.shadow,
            ocean: vec4(
                ocean.sea_level,
                f32::from(u8::from(ocean.enabled)),
                // Exact as a float: bindless indices are far below 2^24.
                self.ocean.constants_srv(device).map_or(-1.0, |index| index as f32),
                0.0,
            ),
            water_absorption: ocean.absorption.extend(0.0),
            water_scatter: ocean.scatter.extend(0.0),
            terrain_extent: landscape.extent,
            terrain_params: landscape.params,
            moon_direction: moon.direction().extend(moon.angular_radius.cos()),
            moon_radiance: (MOONLIGHT * moon.full_illuminance / moon_solid_angle)
                .extend(moon.phase),
            celestial: sun.direction().extend(f32::from(u8::from(moonlit))),
            night_sky: vec4(
                environment.night_sky.star_brightness,
                environment.night_sky.rotation,
                environment.night_sky.latitude,
                precipitation.lightning,
            ),
            season: vec4(surfaces.greenness, surfaces.autumn, surfaces.snow, surfaces.snow_line),
            weather: vec4(
                precipitation.rain,
                precipitation.snow,
                surfaces.wetness,
                surfaces.puddles,
            ),
            fog: vec4(fog.density, fog.base, fog.thickness.max(1.0), 0.0),
            wind: precipitation.wind.extend(0.0).extend(0.0),
            inland_water_level: landscape.water_level,
            light_buffer,
            light_count,
            ripple_heights,
            ripple_window,
        };
        device.set_frame_constants(&constants)?;
        self.ripples.step(device, &self.pipelines, camera.position.xz(), view.delta_time)?;
        self.sky.update(device, &self.pipelines, atmosphere)?;
        self.clouds.prepare(device, &self.pipelines)?;
        self.ocean.simulate(
            device,
            &self.pipelines,
            &ocean,
            [view.time, view.delta_time],
            (camera.position.y - ocean.sea_level, inland_water.is_some()),
        )?;
        self.scene.cull(device, &view_proj_no_jitter, camera.position)?;

        let lit = match self.settings.lighting {
            LightingMode::Hybrid | LightingMode::PathTraced => {
                self.gbuffer_pass(device);
                let clouds =
                    self.clouds.render(device, &self.pipelines, Some(self.targets.depth))?;
                self.hybrid_lighting(device, clouds, &constants)?;
                self.ocean.render(
                    device,
                    &self.pipelines,
                    &self.targets,
                    clouds,
                    (&ocean, inland_water),
                )?;
                self.effects.render(
                    device,
                    &self.pipelines,
                    &self.targets,
                    self.ocean.simulated(),
                    view.time,
                )?;
                if self.environment.fog.density > 0.0 && self.settings.fog_steps > 0 {
                    self.weather.fog(
                        device,
                        &self.pipelines,
                        [self.targets.depth, self.targets.scene_color],
                        self.settings.fog_steps,
                        self.settings.fog_shadows,
                    )?;
                }
                // (Waves reach a meter or two above sea level.)
                let near_sea = ocean.enabled && camera.position.y < ocean.sea_level + 2.0;
                if near_sea || inland_water.is_some() {
                    self.weather.underwater(
                        device,
                        &self.pipelines,
                        [self.targets.depth, self.targets.scene_color],
                    )?;
                }
                if self.settings.compare {
                    // The reference half, from the same cloud layer.
                    self.restart_reference_if_changed(view_proj_no_jitter);
                    self.reference_lighting(device, clouds)?;
                }
                // Already multiplied by the exposure when it was stored.
                (self.targets.scene_color, 1.0)
            }
            LightingMode::Reference => {
                // Any change to what is being rendered restarts the average.
                self.restart_reference_if_changed(view_proj_no_jitter);
                let clouds = self.clouds.render(device, &self.pipelines, None)?;
                self.reference_lighting(device, clouds)?;
                self.has_history = false;
                // The running average is kept in nits so that it survives
                // exposure changes.
                (self.targets.accumulation, exposure)
            }
        };
        // From here on the frame is a render graph: upscaling, rain and
        // snow, lens effects, bloom, the exposure meter and the tone map.
        let (lit, remaining_exposure) = lit;
        let resolved_hdr = Cell::new(None);
        let mut graph = RenderGraph::new();
        let depth = graph.import_texture("depth", self.targets.depth);
        let motion = graph.import_texture("motion vectors", self.targets.motion);
        let output_id = graph.import_texture("output", output);
        let mut hdr = graph.import_texture("lit scene", lit);
        let mut hdr_texture = lit;
        if let (Some(upscaler), Some(upscaled)) = (self.upscaler.as_mut(), self.upscaled) {
            let frame = UpscaleFrame {
                color: lit,
                depth: self.targets.depth,
                motion: self.targets.motion,
                output: upscaled,
                render_size: [width, height],
                jitter,
                delta_time: view.delta_time,
                pre_exposure: exposure / exposure_from_ev100(UPSCALER_REFERENCE_EV),
                near: camera.near,
                fov_y: camera.fov_y,
                reset: self.upscale_reset,
                sharpness: self.settings.sharpness,
            };
            let color = hdr;
            hdr = graph.import_texture("upscaled color", upscaled);
            hdr_texture = upscaled;
            graph
                .pass("FSR upscale")
                .read(color)
                .read(depth)
                .read(motion)
                .write(hdr)
                .run(move |pass| upscaler.upscale(pass.backend(), &frame));
            self.upscale_reset = false;
        }
        // (Not over the reference renderer's running average, which would
        // keep every frame's drops.)
        let falling = self.environment.precipitation.rain + self.environment.precipitation.snow;
        let reference = self.settings.lighting == LightingMode::Reference;
        if self.settings.precipitation && falling > 0.0 && !reference {
            let (weather, pipelines, color) = (&self.weather, &self.pipelines, hdr);
            graph.pass("Rain and snow").read(depth).write(color).run(move |pass| {
                let textures = [pass.texture(depth), pass.texture(color)];
                weather.precipitation(pass.backend(), pipelines, textures)
            });
        }
        let size = {
            let desc = device.texture_desc(hdr_texture);
            (desc.width, desc.height)
        };
        if !reference {
            let inputs = LensInputs { depth, motion, size };
            hdr = self.lens.add_passes(&mut graph, &self.pipelines, &self.settings, hdr, &inputs);
        }
        if self.settings.compare && !reference {
            let compare = (&self.pipelines, self.compare);
            add_compare_pass(&mut graph, compare, self.targets.accumulation, hdr, size);
        }
        let frame = PostFrame {
            hdr,
            exposure: remaining_exposure,
            output: output_id,
            size,
            resolved_hdr: &resolved_hdr,
        };
        self.post.add_passes(&mut graph, &self.pipelines, &self.settings, frame);
        let report = graph.execute(device, &mut self.graph_pool)?;
        let summary = report.to_string();
        if summary != self.graph_summary {
            info!("render graph: {summary}");
            self.graph_summary = summary;
        }
        self.last_hdr = resolved_hdr.get().map(|texture| (texture, remaining_exposure / exposure));

        self.previous =
            Some(PreviousView { view_proj_no_jitter, camera_position: camera.position, jitter });
        self.frame_index = self.frame_index.wrapping_add(1);
        Ok(())
    }

    fn gbuffer_pass(&mut self, device: &mut Device) {
        let scope = device.begin_scope("G-buffer");
        let targets = &self.targets;
        device.bind_render_targets(
            &targets.gbuffer().map(ColorTarget::clear),
            Some(DepthTarget { texture: targets.depth, clear: true }),
        );
        {
            let draw_list = self.scene.draw_list(device);
            let fade_list = self.scene.fade_list(device);
            for batch in &self.scene.batches {
                let mesh = &self.scene.meshes[batch.mesh.0 as usize];
                device.bind_pipeline(self.pipelines.get(if batch.double_sided {
                    self.gbuffer_double_sided
                } else {
                    self.gbuffer
                }));
                device.set_root_constants(&[draw_list, batch.first, batch.mesh.0, fade_list]);
                device.bind_index_buffer(mesh.indices);
                device.draw_indexed(mesh.index_count, 0, batch.count);
            }
        }
        if self.settings.grass && self.landscape.is_some() {
            // See shaders/terrain/grass.hlsl: a square of tiles 4 m across
            // reaching past the grass's 30 m range, with up to 3072 blades
            // (192 per square meter) in each, of 15 vertices each.
            const TILES_ACROSS: u32 = 17;
            const BLADES_PER_TILE: u32 = 3072;
            device.bind_pipeline(self.pipelines.get(self.grass));
            device.set_root_constants(&[TILES_ACROSS, BLADES_PER_TILE]);
            device.draw(BLADES_PER_TILE * 15, TILES_ACROSS * TILES_ACROSS);
        }
        // Motion vectors for the pixels nothing was drawn to.
        device.bind_render_targets(
            &[ColorTarget::load(targets.motion)],
            Some(DepthTarget { texture: targets.depth, clear: false }),
        );
        device.bind_pipeline(self.pipelines.get(self.sky_motion));
        device.draw(3, 1);
        device.end_scope(scope);
    }
}

/// Adds the split-screen compare view's pass: the reference renderer's
/// `average` over the right half of `color` (display resolution, `size`).
fn add_compare_pass<'a>(
    graph: &mut RenderGraph<'a, Device>,
    (pipelines, pipeline): (&'a Pipelines, PipelineId),
    average: Handle<Texture>,
    color: tarn_graph::TextureId,
    size: (u32, u32),
) {
    #[repr(C)]
    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    struct Pass {
        color: u32,
        reference: u32,
        split: f32,
        _pad0: f32,
        size: [f32; 2],
        _pad1: [f32; 2],
    }
    let reference = graph.import_texture("reference average", average);
    graph.pass("Compare").read(reference).write(color).run(move |pass| {
        let (color, reference) = (pass.texture(color), pass.texture(reference));
        let device = pass.backend();
        device.set_pass_constants(&Pass {
            color: device.texture_uav(color, 0),
            reference: device.texture_srv(reference),
            split: 0.5,
            _pad0: 0.0,
            size: [size.0 as f32, size.1 as f32],
            _pad1: [0.0; 2],
        })?;
        device.dispatch_2d(pipelines.get(pipeline), size.0, size.1, 8);
        Ok(())
    });
}
