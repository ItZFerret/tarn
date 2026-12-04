//! Post-processing: bloom, automatic exposure and the tone map.
//!
//! The tone map writes whatever the output texture holds: sRGB-encoded SDR
//! for an 8-bit texture, or HDR10 (Rec. 2020, PQ) for a
//! [`Format::R10G10B10A2Unorm`] one, such as an HDR swapchain's back buffer
//! (see [`Swapchain::set_hdr`](tarn_rhi::Swapchain::set_hdr)).

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_rhi::*;
use tarn_shader::ShaderDesc;

use crate::pipelines::{PipelineId, Pipelines, RasterDesc};
use crate::renderer::RenderSettings;

/// Number of halvings in the bloom blur.
const BLOOM_LEVELS: usize = 6;
/// Exposure value (EV100) around dusk, below which auto exposure stops
/// making up the whole difference in brightness.
const DARK_ADAPTATION_EV: f32 = 5.0;

/// How automatic exposure behaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoExposure {
    /// Whether exposure follows scene brightness. When off,
    /// [`RenderSettings::exposure_ev`] is used as is.
    pub enabled: bool,
    /// Darkest exposure value (EV100) the meter may choose.
    pub min_ev: f32,
    /// Brightest exposure value (EV100) the meter may choose.
    pub max_ev: f32,
    /// How quickly exposure adapts, in stops per second per stop of error.
    pub speed: f32,
    /// Bias in stops applied on top of the metered value; positive is brighter.
    pub compensation: f32,
}

impl Default for AutoExposure {
    fn default() -> Self {
        Self { enabled: true, min_ev: -4.0, max_ev: 16.5, speed: 1.6, compensation: 0.0 }
    }
}

/// The post-processing chain's GPU resources.
pub(crate) struct Post {
    /// Progressively halved copies of the frame; `down[0]` is half size.
    down: Vec<Handle<Texture>>,
    /// The blur on the way back up; `up[i]` has the size of `down[i]`.
    up: Vec<Handle<Texture>>,
    sizes: Vec<(u32, u32)>,
    width: u32,
    height: u32,
    meter: Handle<Buffer>,
    meter_readback: Handle<Buffer>,
    /// Whether the meter has been written at least a few frames ago.
    meter_frames: u32,
    /// The exposure value in use, eased toward the metered one.
    adapted_ev: Option<f32>,

    downsample: PipelineId,
    upsample: PipelineId,
    meter_pipeline: PipelineId,
    tonemap: PipelineId,
    tonemap_hdr: PipelineId,
}

impl Post {
    pub(crate) fn new(
        device: &mut Device,
        pipelines: &mut Pipelines,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let downsample = pipelines.compute_with(
            device,
            ShaderDesc::compute("post/bloom.hlsl").define("BLOOM_DOWNSAMPLE", "1"),
        )?;
        let upsample = pipelines.compute(device, "post/bloom.hlsl")?;
        let meter_pipeline = pipelines.compute(device, "post/meter.hlsl")?;
        let tonemap = pipelines
            .raster(device, RasterDesc::fullscreen("post/tonemap.hlsl", Format::Rgba8Unorm))?;
        let mut hdr_desc = RasterDesc::fullscreen("post/tonemap.hlsl", Format::R10G10B10A2Unorm);
        hdr_desc.defines.push(("TONEMAP_HDR".into(), "1".into()));
        let tonemap_hdr = pipelines.raster(device, hdr_desc)?;
        let meter = device.create_buffer(&BufferDesc::structured(
            "exposure meter",
            1,
            4,
            BufferUsage::STORAGE | BufferUsage::SHADER_READ,
        ))?;
        let meter_readback = device.create_buffer(&BufferDesc::raw(
            "exposure meter readback",
            4,
            BufferUsage::READBACK,
        ))?;
        let mut post = Self {
            down: Vec::new(),
            up: Vec::new(),
            sizes: Vec::new(),
            width: 0,
            height: 0,
            meter,
            meter_readback,
            meter_frames: 0,
            adapted_ev: None,
            downsample,
            upsample,
            meter_pipeline,
            tonemap,
            tonemap_hdr,
        };
        post.resize(device, width, height)?;
        Ok(post)
    }

    /// The display size the chain was last sized for.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Recreates the bloom textures for a new display size.
    pub(crate) fn resize(&mut self, device: &mut Device, width: u32, height: u32) -> Result<()> {
        for texture in self.down.drain(..).chain(self.up.drain(..)) {
            device.destroy_texture(texture);
        }
        self.sizes.clear();
        (self.width, self.height) = (width, height);
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        let (mut w, mut h) = (width, height);
        for level in 0..BLOOM_LEVELS {
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
            self.sizes.push((w, h));
            for (list, kind) in [(&mut self.down, "down"), (&mut self.up, "up")] {
                list.push(device.create_texture(&TextureDesc::new_2d(
                    &format!("bloom {kind} {level}"),
                    w,
                    h,
                    Format::Rgba16Float,
                    usage,
                ))?);
            }
        }
        Ok(())
    }

    /// The exposure value (EV100) to render this frame with: the manual
    /// setting, or the metered value eased over time.
    pub(crate) fn exposure_ev(
        &mut self,
        device: &Device,
        settings: &RenderSettings,
        delta_time: f32,
    ) -> Result<f32> {
        let auto = &settings.auto_exposure;
        if !auto.enabled {
            self.adapted_ev = None;
            return Ok(settings.exposure_ev);
        }
        // The meter's answer takes a few frames to come back from the GPU.
        let mut target = settings.exposure_ev;
        if self.meter_frames >= 3 {
            let bytes = device.peek_buffer(self.meter_readback)?;
            let nits = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            if nits.is_finite() && nits > 0.0 {
                // The exposure that renders the average luminance as middle
                // gray, in photographic terms: EV100 = log2(L * 100 / 12.5).
                target = (nits * 8.0).log2() - auto.compensation;
                // Eyes never adapt fully to the dark, and a night scene
                // exposed like a day one looks like day: below dusk
                // levels only part of the difference is made up.
                if target < DARK_ADAPTATION_EV {
                    target = DARK_ADAPTATION_EV + (target - DARK_ADAPTATION_EV) * 0.7;
                }
            }
        }
        let target = target.clamp(auto.min_ev, auto.max_ev);
        let adapted = match self.adapted_ev {
            Some(current) if self.meter_frames >= 3 => {
                current + (target - current) * (1.0 - (-delta_time * auto.speed).exp())
            }
            _ => target,
        };
        self.adapted_ev = Some(adapted);
        Ok(adapted)
    }

    /// Runs the chain: blurs `hdr` for bloom, meters it, and writes the
    /// tone-mapped result to `output`, leaving it ready to present.
    /// `exposure` is what `hdr` still has to be multiplied by (1 if it is
    /// already exposed).
    pub(crate) fn run(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        settings: &RenderSettings,
        hdr: Handle<Texture>,
        exposure: f32,
        output: Handle<Texture>,
    ) -> Result<()> {
        let bloom = self.bloom(device, pipelines, hdr)?;
        self.meter(device, pipelines)?;
        self.tonemap(device, pipelines, settings, [hdr, bloom], exposure, output)
    }

    fn bloom(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        hdr: Handle<Texture>,
    ) -> Result<Handle<Texture>> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            source: u32,
            other: u32,
            output: u32,
            first: u32,
            inv_source: [f32; 2],
            inv_output: [f32; 2],
        }
        let scope = device.begin_scope("Bloom");
        let inverse = |(w, h): (u32, u32)| [1.0 / w as f32, 1.0 / h as f32];

        let mut source = hdr;
        let mut source_size = (self.width, self.height);
        for level in 0..BLOOM_LEVELS {
            let (target, size) = (self.down[level], self.sizes[level]);
            device.read_textures(&[source]);
            device.write_textures(&[target]);
            device.set_pass_constants(&Pass {
                source: device.texture_srv(source),
                other: u32::MAX,
                output: device.texture_uav(target, 0),
                first: u32::from(level == 0),
                inv_source: inverse(source_size),
                inv_output: inverse(size),
            })?;
            device.dispatch_2d(pipelines.get(self.downsample), size.0, size.1, 8);
            (source, source_size) = (target, size);
        }

        // Back up: each level blends its own detail with the blur below it.
        for level in (0..BLOOM_LEVELS - 1).rev() {
            let (target, size) = (self.up[level], self.sizes[level]);
            device.read_textures(&[source, self.down[level]]);
            device.write_textures(&[target]);
            device.set_pass_constants(&Pass {
                source: device.texture_srv(source),
                other: device.texture_srv(self.down[level]),
                output: device.texture_uav(target, 0),
                first: 0,
                inv_source: inverse(source_size),
                inv_output: inverse(size),
            })?;
            device.dispatch_2d(pipelines.get(self.upsample), size.0, size.1, 8);
            (source, source_size) = (target, size);
        }
        device.read_textures(&[source]);
        device.end_scope(scope);
        Ok(source)
    }

    fn meter(&mut self, device: &mut Device, pipelines: &Pipelines) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            input: u32,
            output: u32,
            _pad: [u32; 2],
        }
        // A level about 1/16 of the frame: already blurred, so 32 x 18
        // samples of it see everything.
        let input = self.down[3];
        device.read_textures(&[input]);
        device.transition_buffer(self.meter, ResourceState::UnorderedAccess);
        device.set_pass_constants(&Pass {
            input: device.texture_srv(input),
            output: device.buffer_uav(self.meter),
            _pad: [0; 2],
        })?;
        device.dispatch(pipelines.get(self.meter_pipeline), [1, 1, 1]);
        device.copy_buffer(self.meter, 0, self.meter_readback, 0, 4);
        self.meter_frames = self.meter_frames.saturating_add(1);
        Ok(())
    }

    fn tonemap(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        settings: &RenderSettings,
        [hdr, bloom]: [Handle<Texture>; 2],
        exposure: f32,
        output: Handle<Texture>,
    ) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            input: u32,
            bloom: u32,
            tonemap: u32,
            _pad: u32,
            saturation: f32,
            contrast: f32,
            bloom_strength: f32,
            exposure: f32,
            paper_white: f32,
            peak: f32,
            _pad2: [f32; 2],
        }
        let scope = device.begin_scope("Tonemap");
        let hdr_output = device.texture_desc(output).format == Format::R10G10B10A2Unorm;
        let pipeline = if hdr_output { self.tonemap_hdr } else { self.tonemap };
        let debugging = settings.debug_view != crate::DebugView::None;
        device.read_textures(&[hdr, bloom]);
        device.bind_render_targets(&[ColorTarget::load(output)], None);
        device.set_pass_constants(&Pass {
            input: device.texture_srv(hdr),
            bloom: device.texture_srv(bloom),
            tonemap: u32::from(!debugging),
            _pad: 0,
            saturation: settings.saturation,
            contrast: settings.contrast,
            bloom_strength: if debugging { 0.0 } else { settings.bloom },
            exposure,
            paper_white: settings.hdr.paper_white.max(1.0),
            peak: settings.hdr.peak.max(settings.hdr.paper_white),
            _pad2: [0.0; 2],
        })?;
        device.bind_pipeline(pipelines.get(pipeline));
        device.draw(3, 1);
        device.transition_texture(output, ResourceState::Present);
        device.end_scope(scope);
        Ok(())
    }
}
