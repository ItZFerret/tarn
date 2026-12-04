//! The scene description and its GPU mirror.
//!
//! Applications describe what is in the world with plain data: instances,
//! materials, lights, a camera and an environment. This crate holds those types
//! and keeps the matching GPU tables (instances, meshes, materials, lights and
//! the top-level acceleration structure) up to date incrementally.
//!
//! Design: `docs/design/04-frame-pipeline.md`.
//!
//! # Status
//!
//! Skeleton. The implementation lands in milestone **M2** (see `docs/PLAN.md`).
