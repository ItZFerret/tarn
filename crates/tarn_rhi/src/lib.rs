//! The Direct3D 12 hardware layer.
//!
//! `tarn_rhi` is the only crate (together with `tarn_fsr`) allowed to talk to the
//! graphics API directly. It wraps the device, queues, resources, the bindless
//! descriptor heap, pipelines, acceleration structures and presentation behind a
//! safe Rust interface, and exposes no Direct3D types to the crates above it.
//!
//! Design: `docs/design/02-rhi.md`.
//!
//! # Status
//!
//! Skeleton. The implementation lands in milestone **M1** (see `docs/PLAN.md`).
