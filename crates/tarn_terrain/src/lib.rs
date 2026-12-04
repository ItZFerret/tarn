//! Procedural terrain and hydrology generation.
//!
//! Turns a seed and a description into a landscape: layered noise shaped by
//! fluvial, hydraulic and thermal erosion, followed by a hydrology pass that
//! finds where water flows and collects. The result is height data, surface
//! material maps, and the river network and lakes that the water renderer draws.
//!
//! Design: `docs/design/08-terrain.md`.
//!
//! # Status
//!
//! Skeleton. The implementation lands in milestone **M7** (see `docs/PLAN.md`).
