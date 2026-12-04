//! AMD FSR Radiance Caching for the real-time integrators (see
//! `RenderSettings::radiance_cache`).
//!
//! The cache is a small neural network that learns, while the game runs,
//! how much light leaves each point of the scene toward each direction. The
//! trace pass ends its paths early and asks the cache for the rest of their
//! light, instead of reprojecting last frame's result or guessing from the
//! sky. A frame with the cache runs:
//!
//! 1. the trace pass (`shaders/lighting/trace.hlsl`), which writes a query
//!    where each path hands over and remembers, per pixel and path, the
//!    query's slot and the weight its answer gets;
//! 2. the training pass (`shaders/gi/radiance_cache_train.hlsl`), which
//!    traces a sparse set of longer paths and writes training samples;
//! 3. the counters pass (`shaders/gi/radiance_cache_counters.hlsl`), which
//!    caps the record counts for the SDK and resets them for the next frame;
//! 4. the SDK, which answers the queries and then learns from the samples;
//! 5. the resolve pass (`shaders/gi/radiance_cache_resolve.hlsl`), which adds
//!    the weighted answers to the noisy signals before they are denoised.
//!
//! The shader side is described in `shaders/gi/radiance_cache.hlsl`. The
//! records travel through staging textures; see [`tarn_fsr::radiance_cache`].
//!
//! The context and its textures are created the first time the cache is
//! used, and again after the render size changes. If the SDK is missing or
//! refuses the GPU, one warning is logged and the frame is lit as without
//! the cache for the rest of the run.
//!
//! **Experimental: off unless built with the `radiance-cache` feature.** The
//! SDK is a preview, and its first run in Tarn hung the GPU (see
//! `HANDOFF.md`). Without the feature only the bindings below exist, so the
//! trace pass's constants keep the layout its shader expects; they always
//! tell it the cache is off, and the cache's shaders are never compiled.

use bytemuck::{Pod, Zeroable};

#[cfg(feature = "radiance-cache")]
mod passes;

#[cfg(feature = "radiance-cache")]
pub(crate) use passes::RadianceCachePasses;

/// Mirrors `RadianceCacheBindings` in `shaders/gi/radiance_cache.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub(crate) struct CacheBindings {
    enabled: u32,
    queries: u32,
    training_inputs: u32,
    training_targets: u32,
    counters: u32,
    max_queries: u32,
    max_training: u32,
    _pad: u32,
    box_min: [f32; 4],
    box_inv_size: [f32; 4],
}

/// What the trace pass needs to hand paths over to the cache.
#[derive(Clone, Copy)]
pub(crate) struct TraceCache {
    /// The cache's records; `enabled` is 0 when the cache is not used.
    pub(crate) bindings: CacheBindings,
    /// Where the trace pass notes each pixel's diffuse and specular query
    /// (writable indices), or `u32::MAX` when the cache is not used.
    pub(crate) handovers: [u32; 2],
}

impl TraceCache {
    /// Bindings that tell the trace pass the cache is off.
    pub(crate) fn disabled() -> Self {
        Self { bindings: CacheBindings::default(), handovers: [u32::MAX; 2] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_match_the_shader_layout() {
        // Two 16-byte rows of indices and counts, then two float4s.
        assert_eq!(std::mem::size_of::<CacheBindings>(), 64);
    }
}
