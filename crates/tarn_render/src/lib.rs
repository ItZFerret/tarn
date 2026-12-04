//! The renderer: frame pipeline and feature passes.
//!
//! Owns the `Renderer` and everything it draws each frame: GPU-driven geometry,
//! the lighting integrators (hybrid, path traced, reference), atmosphere and
//! volumetric clouds, terrain and water rendering, and post-processing.
//!
//! Design: `docs/design/04-frame-pipeline.md` through
//! `docs/design/10-post-and-display.md`.
//!
//! # Status
//!
//! Skeleton. Features land from milestone **M2** onward (see `docs/PLAN.md`).
