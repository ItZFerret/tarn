//! AMD FSR integration.
//!
//! Binds the signed AMD FSR SDK DLLs and wraps them in safe Rust: ML upscaling
//! with an analytic fallback, frame generation and its swapchain, the Ray
//! Regeneration denoiser and Radiance Caching. Every feature is optional at
//! runtime; a capability report says what the current GPU and driver provide.
//!
//! Design: `docs/design/06-fsr-integration.md`.
//!
//! # Status
//!
//! Skeleton. Upscaling lands in milestone **M3**, Ray Regeneration in **M4**,
//! Radiance Caching in **M9** and frame generation in **M10** (see
//! `docs/PLAN.md`).
