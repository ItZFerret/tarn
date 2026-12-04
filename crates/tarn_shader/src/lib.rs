//! Shader compilation, caching and hot reload.
//!
//! Compiles the HLSL sources under `shaders/` to DXIL with DXC, caches the
//! results on disk by content hash, and recompiles affected shaders when a
//! source or include file changes so edits show up without restarting.
//!
//! Design: `docs/design/03-render-graph-and-shaders.md`.
//!
//! # Status
//!
//! Skeleton. The implementation lands in milestone **M1** (see `docs/PLAN.md`).
