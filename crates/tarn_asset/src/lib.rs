//! Asset import, cooking and streaming.
//!
//! Imports glTF scenes, textures and heightmaps, converts them into the formats
//! the renderer consumes (meshlets, compressed textures), caches the results on
//! disk and loads them asynchronously so the application never blocks.
//!
//! Design: `docs/design/01-architecture.md` and `docs/design/04-frame-pipeline.md`.
//!
//! # Status
//!
//! Skeleton. The implementation lands in milestone **M2** (see `docs/PLAN.md`).
