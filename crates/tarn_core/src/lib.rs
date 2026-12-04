//! Foundation types shared by every Tarn crate.
//!
//! `tarn_core` sits at the bottom of the workspace and depends on nothing else in
//! it. It provides:
//!
//! | Module | What it gives you |
//! | --- | --- |
//! | [`math`] | The [`glam`] vector and matrix types, re-exported |
//! | [`error`] | The [`Error`] and [`Result`] types used across the renderer |
//! | [`log`] | One-call logging setup built on [`tracing`] |
//! | [`profile`] | CPU profiling scopes that compile to nothing unless the `tracy` feature is on |
//! | [`cvar`] | Named, typed, documented runtime variables ("console variables") |
//! | [`handle`] | Typed generational handles and the pool that hands them out |
//!
//! # Conventions
//!
//! These hold everywhere in Tarn (see `docs/design/00-overview.md`):
//!
//! - Units are meters, seconds and radians.
//! - The coordinate system is right-handed with Y up.
//! - Matrices are column-major with column vectors, as in `glam`.

pub mod cvar;
pub mod error;
pub mod handle;
pub mod log;
pub mod profile;

/// Vector, matrix and quaternion types.
///
/// This is a re-export of [`glam`], so `tarn_core::math::Vec3` and `glam::Vec3`
/// are the same type. Use `f32` types for anything sent to the GPU and the `D`
/// (`f64`) variants such as [`DVec3`](glam::DVec3) for world-space positions.
pub mod math {
    pub use glam::*;
}

pub use cvar::{CVar, CVarValue, CVars};
pub use error::{Error, Result};
pub use handle::{Handle, Pool};

#[cfg(feature = "tracy")]
#[doc(hidden)]
pub use tracy_client as __tracy;
