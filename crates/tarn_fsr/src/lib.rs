//! AMD FSR integration.
//!
//! Binds the signed AMD FSR SDK DLLs and wraps them in safe Rust: upscaling,
//! and frame generation with its swapchain. Every feature is optional at
//! runtime: when the DLLs or driver support are missing, creating a wrapper
//! returns an error and the renderer carries on without it.
//!
//! Design: `docs/design/06-fsr-integration.md`.
//!
//! # Status
//!
//! The raw bindings ([`sys`]) and the DLL loader ([`Api`]) cover the whole
//! SDK; the bindings are checked against the SDK headers by
//! `tests/layout.rs`. Of the safe wrappers, upscaling ([`Upscaler`]) and frame
//! generation ([`FrameGenerator`]) exist. The Ray Regeneration denoiser and
//! Radiance Caching are bound in [`sys`] but have no wrapper yet; see
//! `docs/PLAN.md`.

mod frame_generation;
mod loader;
pub mod sys;
mod upscaler;

pub use frame_generation::{FrameGenerator, GenerationFrame};
pub use loader::Api;
pub use upscaler::{Quality, UpscaleFrame, Upscaler};
