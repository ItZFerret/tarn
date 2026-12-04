//! Tarn: a real-time renderer for natural landscapes.
//!
//! This is the crate applications depend on. It re-exports the public API of the
//! workspace so that one `use tarn::prelude::*;` is enough to get started.
//!
//! # Where things are
//!
//! | You want to... | Look at |
//! | --- | --- |
//! | Understand the project | `README.md` and `docs/design/00-overview.md` |
//! | See what is built and what is next | `docs/PLAN.md` |
//! | Learn to use it | `docs/guide/` |
//!
//! # Status
//!
//! Milestone **M0** (foundations). The renderer itself arrives with later
//! milestones; today this crate exposes the foundation types from
//! [`tarn_core`].

pub use tarn_core::{Error, Result, cvar, handle, log, math, profile, profile_scope};

/// The most commonly used items, for glob import.
///
/// ```
/// use tarn::prelude::*;
///
/// let position = dvec3(0.0, 50.0, 0.0);
/// let mut cvars = CVars::new();
/// # let _ = (position, &mut cvars);
/// ```
pub mod prelude {
    pub use tarn_core::math::*;
    pub use tarn_core::{CVar, CVars, Error, Handle, Pool, Result};
}
