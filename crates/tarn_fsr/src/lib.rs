//! AMD FSR integration.
//!
//! Binds the signed AMD FSR SDK DLLs and wraps them in safe Rust: upscaling,
//! frame generation with its swapchain, and the Ray Regeneration denoiser.
//! Every feature is optional at runtime: when the DLLs or driver support are
//! missing, creating a wrapper returns an error and the renderer carries on
//! without it.
//!
//! Design: `docs/design/06-fsr-integration.md`.
//!
//! # Status
//!
//! The raw bindings ([`sys`]) and the DLL loader ([`Api`]) cover the whole
//! SDK; the bindings are checked against the SDK headers by
//! `tests/layout.rs`. Of the safe wrappers, upscaling ([`Upscaler`]), frame
//! generation ([`FrameGenerator`]) and Ray Regeneration ([`Denoiser`]) exist.
//! Alongside them are AMD Anti-Lag 2 ([`AntiLag`], which needs no DLL) and
//! a presentation pacing recorder for validating frame generation
//! ([`PacingLog`]).
//! Radiance Caching is wrapped by [`RadianceCache`]; see [`radiance_cache`]
//! for how its data reaches the SDK.

mod antilag;
mod denoiser;
mod frame_generation;
mod loader;
mod pacing;
pub mod radiance_cache;
pub mod sys;
mod upscaler;

pub use antilag::AntiLag;
pub use denoiser::{DenoiseFrame, DenoiseSignal, Denoiser};
pub use frame_generation::{FrameGenerator, GenerationFrame};
pub use loader::Api;
pub use pacing::{IntervalStats, PacingLog, PacingReport, STUTTER_FACTOR};
pub use radiance_cache::{CacheFrame, RadianceCache};
pub use upscaler::{Quality, UpscaleFrame, Upscaler};
