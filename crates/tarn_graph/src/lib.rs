//! The render graph.
//!
//! Each frame, features declare passes together with the resources they read and
//! write. The graph culls unused passes, orders the rest, allocates and reuses
//! transient memory, plans resource state transitions, times every pass on the
//! GPU and records independent passes in parallel.
//!
//! Design: `docs/design/03-render-graph-and-shaders.md`.
//!
//! # Status
//!
//! Skeleton. The implementation lands in milestone **M2** (see `docs/PLAN.md`).
