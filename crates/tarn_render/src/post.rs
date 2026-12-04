//! Post-processing: bloom, automatic exposure and the tone map, as passes of
//! the frame's render graph (the bloom chain's textures are the graph's).
//!
//! The tone map writes whatever the output texture holds: sRGB-encoded SDR
//! for an 8-bit texture, or HDR10 (Rec. 2020, PQ) for a
//! [`Format::R10G10B10A2Unorm`] one, such as an HDR swapchain's back buffer
//! (see [`Swapchain::set_hdr`](tarn_rhi::Swapchain::set_hdr)).

use std::cell::Cell;

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_graph::{Access, RenderGraph, TextureId};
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

/// The post-processing chain's pipelines and the exposure meter.
pub(crate) struct Post {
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

/// What the post-processing passes work on.
pub(crate) struct PostFrame<'a> {
    /// The frame before bloom and tone mapping, at display resolution.
    pub(crate) hdr: TextureId,
    /// What `hdr` still has to be multiplied by (1 if it is already exposed).
    pub(crate) exposure: f32,
    /// Where the tone-mapped image goes; left ready to present.
    pub(crate) output: TextureId,
    /// The display size, in pixels.
    pub(crate) size: (u32, u32),
    /// Receives the texture behind `hdr` once the graph runs, for
    /// [`Renderer::hdr_frame`](crate::Renderer::hdr_frame).
    pub(crate) resolved_hdr: &'a Cell<Option<Handle<Texture>>>,
}

impl Post {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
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
        Ok(Self {
            meter,
            meter_readback,
            meter_frames: 0,
            adapted_ev: None,
            downsample,
            upsample,
            meter_pipeline,
            tonemap,
            tonemap_hdr,
        })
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

    /// Adds bloom, the exposure meter and the tone map to `graph`.
    pub(crate) fn add_passes<'a>(
        &mut self,
        graph: &mut RenderGraph<'a, Device>,
        pipelines: &'a Pipelines,
        settings: &'a RenderSettings,
        frame: PostFrame<'a>,
    ) {
        let bloom = self.add_bloom(graph, pipelines, &frame);
        self.add_meter(graph, pipelines, bloom.metered, frame.exposure);
        self.add_tonemap(graph, pipelines, settings, [frame.hdr, bloom.result], &frame);
    }

    /// Blurs `frame.hdr` by halving it [`BLOOM_LEVELS`] times and blending
    /// back up, all in one pass.
    fn add_bloom<'a>(
        &self,
        graph: &mut RenderGraph<'a, Device>,
        pipelines: &'a Pipelines,
        frame: &PostFrame<'_>,
    ) -> BloomTextures {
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
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        let level_texture = |graph: &mut RenderGraph<'a, Device>, kind: &str, level, (w, h)| {
            let name = format!("bloom {kind} {level}");
            graph.create_texture(TextureDesc::new_2d(&name, w, h, Format::Rgba16Float, usage))
        };
        // `down[0]` is half size; `up[i]` has the size of `down[i]`.
        let mut sizes = Vec::with_capacity(BLOOM_LEVELS);
        let (mut w, mut h) = frame.size;
        for _ in 0..BLOOM_LEVELS {
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
            sizes.push((w, h));
        }
        let down: Vec<TextureId> = (0..BLOOM_LEVELS)
            .map(|level| level_texture(graph, "down", level, sizes[level]))
            .collect();
        let up: Vec<TextureId> = (0..BLOOM_LEVELS - 1)
            .map(|level| level_texture(graph, "up", level, sizes[level]))
            .collect();
        let result = BloomTextures { result: up[0], metered: down[3] };

        let mut pass = graph.pass("Bloom").read(frame.hdr);
        for &texture in down.iter().chain(&up) {
            pass = pass.write(texture);
        }
        let (hdr, size) = (frame.hdr, frame.size);
        let (downsample, upsample) = (self.downsample, self.upsample);
        pass.run(move |pass| {
            let hdr = pass.texture(hdr);
            let down: Vec<_> = down.iter().map(|&id| pass.texture(id)).collect();
            let up: Vec<_> = up.iter().map(|&id| pass.texture(id)).collect();
            let device = pass.backend();
            let inverse = |(w, h): (u32, u32)| [1.0 / w as f32, 1.0 / h as f32];
            let mut source = hdr;
            let mut source_size = size;
            for level in 0..BLOOM_LEVELS {
                let (target, size) = (down[level], sizes[level]);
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
                device.dispatch_2d(pipelines.get(downsample), size.0, size.1, 8);
                (source, source_size) = (target, size);
            }
            // Back up: each level blends its own detail with the blur below it.
            for level in (0..BLOOM_LEVELS - 1).rev() {
                let (target, size) = (up[level], sizes[level]);
                device.read_textures(&[source, down[level]]);
                device.write_textures(&[target]);
                device.set_pass_constants(&Pass {
                    source: device.texture_srv(source),
                    other: device.texture_srv(down[level]),
                    output: device.texture_uav(target, 0),
                    first: 0,
                    inv_source: inverse(source_size),
                    inv_output: inverse(size),
                })?;
                device.dispatch_2d(pipelines.get(upsample), size.0, size.1, 8);
                (source, source_size) = (target, size);
            }
            Ok(())
        });
        result
    }

    /// Meters `input`, a blurred level about 1/16 of the frame: 32 x 18
    /// samples of it see everything. `exposure` is what the frame still has
    /// to be multiplied by.
    fn add_meter<'a>(
        &mut self,
        graph: &mut RenderGraph<'a, Device>,
        pipelines: &'a Pipelines,
        input: TextureId,
        exposure: f32,
    ) {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            input: u32,
            output: u32,
            remaining_exposure: f32,
            _pad: u32,
        }
        let meter = graph.import_buffer("exposure meter", self.meter);
        let (readback, pipeline) = (self.meter_readback, self.meter_pipeline);
        // (The readback buffer is not the graph's: it never leaves the
        // copy-destination state.)
        graph.pass("Exposure meter").read(input).buffer(meter, Access::Write).run(move |pass| {
            let (input, meter) = (pass.texture(input), pass.buffer(meter));
            let device = pass.backend();
            device.set_pass_constants(&Pass {
                input: device.texture_srv(input),
                output: device.buffer_uav(meter),
                remaining_exposure: exposure,
                _pad: 0,
            })?;
            device.dispatch(pipelines.get(pipeline), [1, 1, 1]);
            device.copy_buffer(meter, 0, readback, 0, 4);
            Ok(())
        });
        self.meter_frames = self.meter_frames.saturating_add(1);
    }

    /// Tone-maps `hdr` plus `bloom` into `frame.output` and leaves it ready
    /// to present.
    fn add_tonemap<'a>(
        &self,
        graph: &mut RenderGraph<'a, Device>,
        pipelines: &'a Pipelines,
        settings: &'a RenderSettings,
        [hdr, bloom]: [TextureId; 2],
        frame: &PostFrame<'a>,
    ) {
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
        let (output, exposure, resolved_hdr) = (frame.output, frame.exposure, frame.resolved_hdr);
        let (sdr_pipeline, hdr_pipeline) = (self.tonemap, self.tonemap_hdr);
        graph.pass("Tonemap").read(hdr).read(bloom).texture(output, Access::RenderTarget).run(
            move |pass| {
                let (hdr, bloom, output) =
                    (pass.texture(hdr), pass.texture(bloom), pass.texture(output));
                resolved_hdr.set(Some(hdr));
                let device = pass.backend();
                let hdr_output = device.texture_desc(output).format == Format::R10G10B10A2Unorm;
                let pipeline = if hdr_output { hdr_pipeline } else { sdr_pipeline };
                let debugging = settings.debug_view != crate::DebugView::None;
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
                Ok(())
            },
        );
    }
}

/// The bloom chain's textures that later passes read.
struct BloomTextures {
    /// The finished blur, at half the display size.
    result: TextureId,
    /// A level about 1/16 of the frame, for the exposure meter.
    metered: TextureId,
}
