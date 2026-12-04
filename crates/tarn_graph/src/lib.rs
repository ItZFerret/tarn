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
//! Skeleton: **not implemented.** The first pass through the plan drew the
//! frame as a fixed sequence of passes in `tarn_render` instead, which was
//! enough for one pipeline. The graph remains the intended design for when
//! features need to be combined freely; see `docs/design/11-as-built.md`.
