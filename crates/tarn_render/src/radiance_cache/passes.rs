//! The radiance cache's context, staging textures and passes; compiled only
//! with the experimental `radiance-cache` feature.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;
use tarn_core::{Handle, Result};
use tarn_fsr::radiance_cache::{
    COUNTER_WORDS, INPUT_WORDS, OUTPUT_WORDS, STAGING_ROW_WORDS, staging_rows,
};
use tarn_fsr::{CacheFrame, RadianceCache};
use tarn_rhi::*;
use tracing::{info, warn};

use super::{CacheBindings, TraceCache};
use crate::frame::FrameConstants;
use crate::pipelines::{PipelineId, Pipelines};
use crate::renderer::Renderer;
use crate::targets::GBufferIndices;

/// Training samples the cache learns from per frame. AMD's guide suggests
/// 1 to 5% of the pixels; this is about 3.5% at 1280 x 720, the render size
/// of FSR Quality at 1080p, and what AMD's sample uses there.
const MAX_TRAINING: u32 = 32768;

/// Training samples one training path is expected to write, for sizing the
/// training pass so its paths fill most of [`MAX_TRAINING`] without running
/// out. Paths visit at most five trainable surfaces, and outdoors most leave
/// for the sky after one or two.
const SAMPLES_PER_PATH: u32 = 3;

/// Half the width of the box the cache covers when there is no landscape to
/// take its size from, in meters, around the world origin.
const DEFAULT_HALF_EXTENT: f32 = 1024.0;

/// Query slots are stored in a float per pixel, which holds integers up to
/// 2^24 exactly.
const MAX_QUERIES: u32 = 1 << 24;

impl TraceCache {
    /// Whether the trace pass hands paths over to the cache this frame.
    pub(crate) fn enabled(&self) -> bool {
        self.bindings.enabled != 0
    }
}

/// The textures the cache's passes and the SDK exchange records through.
struct Staging {
    queries: Handle<Texture>,
    predictions: Handle<Texture>,
    training_inputs: Handle<Texture>,
    training_targets: Handle<Texture>,
    /// What the trace and training passes count.
    counters: Handle<Texture>,
    /// The counts, capped, as the SDK reads them.
    sdk_counters: Handle<Texture>,
    /// Per pixel, for the diffuse and the specular path: the weight of the
    /// cache's answer (rgb) and the query's slot or -1 (alpha).
    handovers: [Handle<Texture>; 2],
}

impl Staging {
    fn new(device: &mut Device, size: [u32; 2], max_queries: u32) -> Result<Self> {
        let usage = TextureUsage::STORAGE | TextureUsage::SAMPLED;
        let mut created = Vec::new();
        let result = (|| -> Result<Self> {
            let mut texture = |name: &str, width, height, format| -> Result<Handle<Texture>> {
                let texture = device
                    .create_texture(&TextureDesc::new_2d(name, width, height, format, usage))?;
                created.push(texture);
                Ok(texture)
            };
            let mut staging = |name: &str, records, words| {
                texture(name, STAGING_ROW_WORDS, staging_rows(records, words), Format::R32Uint)
            };
            Ok(Self {
                queries: staging("radiance cache queries", max_queries, INPUT_WORDS)?,
                predictions: staging("radiance cache predictions", max_queries, OUTPUT_WORDS)?,
                training_inputs: staging(
                    "radiance cache training inputs",
                    MAX_TRAINING,
                    INPUT_WORDS,
                )?,
                training_targets: staging(
                    "radiance cache training targets",
                    MAX_TRAINING,
                    OUTPUT_WORDS,
                )?,
                counters: texture("radiance cache counters", COUNTER_WORDS, 1, Format::R32Uint)?,
                sdk_counters: texture(
                    "radiance cache SDK counters",
                    COUNTER_WORDS,
                    1,
                    Format::R32Uint,
                )?,
                handovers: [
                    texture(
                        "radiance cache diffuse handover",
                        size[0],
                        size[1],
                        Format::Rgba32Float,
                    )?,
                    texture(
                        "radiance cache specular handover",
                        size[0],
                        size[1],
                        Format::Rgba32Float,
                    )?,
                ],
            })
        })();
        if result.is_err() {
            for texture in created {
                device.destroy_texture(texture);
            }
        }
        result
    }

    fn all(&self) -> [Handle<Texture>; 8] {
        [
            self.queries,
            self.predictions,
            self.training_inputs,
            self.training_targets,
            self.counters,
            self.sdk_counters,
            self.handovers[0],
            self.handovers[1],
        ]
    }
}

/// The radiance cache's context, textures and passes, and what the renderer
/// remembers about them.
pub(crate) struct RadianceCachePasses {
    cache: Option<RadianceCache>,
    staging: Option<Staging>,
    /// The render size the context and textures were made for.
    size: [u32; 2],
    /// Set when the cache could not be created or failed, so the frame is lit
    /// without it for the rest of the run instead of retrying every frame.
    unavailable: bool,
    /// Whether the counters have been zeroed since the textures were made.
    counting: bool,
    /// The box the cache covers, as lowest corner and size. When it changes,
    /// what the network learned refers to other places, so it starts over.
    bounds: Option<(Vec3, Vec3)>,
    train: PipelineId,
    counters: PipelineId,
    resolve: PipelineId,
}

impl RadianceCachePasses {
    /// Compiles the passes. The context and its textures are created the
    /// first time the cache is used.
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        Ok(Self {
            cache: None,
            staging: None,
            size: [0; 2],
            unavailable: false,
            counting: false,
            bounds: None,
            train: pipelines.compute(device, "gi/radiance_cache_train.hlsl")?,
            counters: pipelines.compute(device, "gi/radiance_cache_counters.hlsl")?,
            resolve: pipelines.compute(device, "gi/radiance_cache_resolve.hlsl")?,
        })
    }

    /// Drops the context and destroys the textures, to be made again at the
    /// next render size. The GPU must be done with them.
    pub(crate) fn release(&mut self, device: &mut Device) {
        self.cache = None;
        if let Some(staging) = self.staging.take() {
            for texture in staging.all() {
                device.destroy_texture(texture);
            }
        }
        self.counting = false;
        self.bounds = None;
    }

    /// Whether the cache can serve a frame of `size` pixels, creating the
    /// context and textures if there are none yet.
    fn ready(&mut self, device: &mut Device, size: [u32; 2]) -> bool {
        if self.unavailable {
            return false;
        }
        if self.cache.is_some() && self.staging.is_some() && self.size == size {
            return true;
        }
        // Only reached at the first use or after `release`, so the GPU is
        // not using what is replaced.
        self.release(device);
        let max_queries = (2 * size[0] * size[1]).min(MAX_QUERIES);
        let created = RadianceCache::new(device, max_queries, MAX_TRAINING).and_then(|cache| {
            let staging = Staging::new(device, size, cache.max_queries())?;
            Ok((cache, staging))
        });
        match created {
            Ok((cache, staging)) => {
                info!(
                    version = cache.provider(),
                    matrix_cores = cache.uses_matrix_cores(),
                    queries = cache.max_queries(),
                    training = cache.max_training(),
                    "AMD FSR Radiance Caching enabled"
                );
                self.cache = Some(cache);
                self.staging = Some(staging);
                self.size = size;
                true
            }
            Err(error) => {
                warn!("{error}; lighting without FSR Radiance Caching");
                self.unavailable = true;
                false
            }
        }
    }
}

/// The box the cache covers: the landscape, from a little below sea level
/// to half its width above, or a default box around the origin without
/// one. Points outside it are lit as without the cache.
fn cache_bounds(frame: &FrameConstants) -> (Vec3, Vec3) {
    let half = if frame.terrain_extent.w > 0.0 && frame.terrain_extent.x > 0.0 {
        frame.terrain_extent.x
    } else {
        DEFAULT_HALF_EXTENT
    };
    let low = vec3(-half, -0.125 * half, -half);
    (low, vec3(2.0 * half, half, 2.0 * half))
}

impl Renderer {
    /// Prepares the radiance cache for this frame's trace pass, if the
    /// settings ask for it and the cache is available. Returns what the
    /// trace pass binds; disabled bindings when the cache is not used.
    pub(crate) fn prepare_radiance_cache(
        &mut self,
        device: &mut Device,
        frame: &FrameConstants,
    ) -> Result<TraceCache> {
        let size = [self.targets.width, self.targets.height];
        if !self.settings.radiance_cache || !self.radiance_cache.ready(device, size) {
            return Ok(TraceCache::disabled());
        }
        let passes = &mut self.radiance_cache;
        let (Some(cache), Some(staging)) = (&passes.cache, &passes.staging) else {
            return Ok(TraceCache::disabled());
        };

        if !passes.counting {
            counters_pass(device, &self.pipelines, passes.counters, staging, cache, true)?;
            passes.counting = true;
        }
        let (low, extent) = cache_bounds(frame);
        let bindings = CacheBindings {
            enabled: 1,
            queries: device.texture_uav(staging.queries, 0),
            training_inputs: device.texture_uav(staging.training_inputs, 0),
            training_targets: device.texture_uav(staging.training_targets, 0),
            counters: device.texture_uav(staging.counters, 0),
            max_queries: cache.max_queries(),
            max_training: cache.max_training(),
            _pad: 0,
            box_min: low.extend(0.0).to_array(),
            box_inv_size: extent.recip().extend(0.0).to_array(),
        };
        device.write_textures(&[staging.queries, staging.counters]);
        device.write_textures(&staging.handovers);
        let handovers = staging.handovers.map(|texture| device.texture_uav(texture, 0));
        Ok(TraceCache { bindings, handovers })
    }

    /// Trains the cache, has it answer this frame's queries and adds the
    /// answers to `targets.noisy`. Call after a trace pass that was given
    /// enabled bindings by
    /// [`prepare_radiance_cache`](Self::prepare_radiance_cache).
    pub(crate) fn radiance_cache_passes(
        &mut self,
        device: &mut Device,
        frame: &FrameConstants,
        trace: &TraceCache,
    ) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Train {
            gbuffer: GBufferIndices,
            cell: [u32; 2],
            cells: [u32; 2],
            cache: CacheBindings,
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Resolve {
            diffuse: u32,
            specular: u32,
            handovers: [u32; 2],
            predictions: u32,
            max_queries: u32,
            _pad: [u32; 2],
        }

        let passes = &mut self.radiance_cache;
        let (Some(cache), Some(staging)) = (&mut passes.cache, &passes.staging) else {
            return Ok(());
        };
        let targets = &self.targets;
        let (width, height) = (targets.width, targets.height);
        let outer = device.begin_scope("Radiance cache");

        // Training paths, one per cell of the screen.
        let scope = device.begin_scope("Training paths");
        let paths = (MAX_TRAINING / SAMPLES_PER_PATH).max(1);
        let cell = ((width * height).div_ceil(paths) as f32).sqrt().ceil().max(1.0) as u32;
        let cells = [width.div_ceil(cell), height.div_ceil(cell)];
        targets.read_gbuffer(device);
        device.write_textures(&[
            staging.training_inputs,
            staging.training_targets,
            staging.counters,
        ]);
        device.set_pass_constants(&Train {
            gbuffer: targets.gbuffer_indices(device),
            cell: [cell; 2],
            cells,
            cache: trace.bindings,
        })?;
        device.dispatch_2d(self.pipelines.get(passes.train), cells[0], cells[1], 8);
        device.end_scope(scope);

        // Cap the counts, then let the SDK answer and learn.
        let scope = device.begin_scope("FSR Radiance Caching");
        counters_pass(device, &self.pipelines, passes.counters, staging, cache, false)?;
        let bounds = cache_bounds(frame);
        let reset = passes.bounds.is_some_and(|previous| previous != bounds);
        passes.bounds = Some(bounds);
        let result = cache.dispatch(
            device,
            &CacheFrame {
                queries: staging.queries,
                predictions: staging.predictions,
                training_inputs: staging.training_inputs,
                training_targets: staging.training_targets,
                counters: staging.sdk_counters,
                train: true,
                reset,
            },
        );
        device.end_scope(scope);
        if let Err(error) = result {
            device.end_scope(outer);
            return Err(error);
        }

        // Add the answers to the noisy signals.
        let scope = device.begin_scope("Resolve");
        device.read_textures(&[staging.predictions]);
        device.read_textures(&staging.handovers);
        device.write_textures(&[targets.noisy.diffuse, targets.noisy.specular]);
        device.set_pass_constants(&Resolve {
            diffuse: device.texture_uav(targets.noisy.diffuse, 0),
            specular: device.texture_uav(targets.noisy.specular, 0),
            handovers: staging.handovers.map(|texture| device.texture_srv(texture)),
            predictions: device.texture_srv(staging.predictions),
            max_queries: cache.max_queries(),
            _pad: [0; 2],
        })?;
        device.dispatch_2d(self.pipelines.get(passes.resolve), width, height, 8);
        device.end_scope(scope);
        device.end_scope(outer);
        Ok(())
    }

    /// Gives up on the radiance cache for the rest of the run after a frame
    /// failed. The context is kept until the next resize, since earlier
    /// frames on the GPU may still be using it.
    pub(crate) fn radiance_cache_failed(&mut self, error: &tarn_core::Error) {
        warn!("{error}; lighting without FSR Radiance Caching");
        self.radiance_cache.unavailable = true;
    }
}

/// Runs the counters pass: caps the counts for the SDK and zeroes them for
/// the next frame, or with `clear` only zeroes everything.
fn counters_pass(
    device: &mut Device,
    pipelines: &Pipelines,
    pipeline: PipelineId,
    staging: &Staging,
    cache: &RadianceCache,
    clear: bool,
) -> Result<()> {
    #[repr(C)]
    #[derive(Clone, Copy, Pod, Zeroable)]
    struct Counters {
        counters: u32,
        sdk_counters: u32,
        max_queries: u32,
        max_training: u32,
        clear: u32,
        _pad: [u32; 3],
    }
    device.write_textures(&[staging.counters, staging.sdk_counters]);
    device.set_pass_constants(&Counters {
        counters: device.texture_uav(staging.counters, 0),
        sdk_counters: device.texture_uav(staging.sdk_counters, 0),
        max_queries: cache.max_queries(),
        max_training: cache.max_training(),
        clear: u32::from(clear),
        _pad: [0; 3],
    })?;
    device.dispatch(pipelines.get(pipeline), [1, 1, 1]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_fit_a_float() {
        assert!(MAX_QUERIES <= 1 << 24);
        assert!(staging_rows(MAX_QUERIES, INPUT_WORDS) <= 16384);
    }
}
