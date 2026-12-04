//! CPU profiling scopes.
//!
//! Tarn is instrumented for the [Tracy](https://github.com/wolfpld/tracy)
//! profiler. Instrumentation is controlled by the `tracy` cargo feature of this
//! crate:
//!
//! - **Feature off (default):** every item here compiles to nothing. There is no
//!   runtime cost and no C++ toolchain is needed to build.
//! - **Feature on:** scopes are sent to a connected Tracy UI.
//!
//! # Usage
//!
//! ```
//! fn build_frame() {
//!     tarn_core::profile_scope!("build_frame");
//!     // ... work measured until the end of this block ...
//! }
//!
//! tarn_core::profile::start();
//! build_frame();
//! tarn_core::profile::frame_mark();
//! ```
//!
//! GPU timings are separate: they come from timestamp queries in the render
//! graph and are documented with `tarn_graph`.

/// Starts the profiler client. Call once at application startup.
///
/// Does nothing when the `tracy` feature is off.
pub fn start() {
    #[cfg(feature = "tracy")]
    {
        let _ = tracy_client::Client::start();
    }
}

/// Marks the end of a frame, so the profiler can group scopes per frame.
///
/// Does nothing when the `tracy` feature is off.
pub fn frame_mark() {
    #[cfg(feature = "tracy")]
    {
        if let Some(client) = tracy_client::Client::running() {
            client.frame_mark();
        }
    }
}

/// Returns `true` if this build was compiled with profiling instrumentation.
pub const fn enabled() -> bool {
    cfg!(feature = "tracy")
}

/// Measures the time from this statement to the end of the enclosing block.
///
/// The name must be a string literal. Expands to nothing when the `tracy`
/// feature is off.
///
/// ```
/// fn cull_instances() {
///     tarn_core::profile_scope!("cull_instances");
/// }
/// # cull_instances();
/// ```
#[cfg(feature = "tracy")]
#[macro_export]
macro_rules! profile_scope {
    ($name:literal) => {
        let _tarn_profile_scope = $crate::__tracy::span!($name);
    };
}

/// Measures the time from this statement to the end of the enclosing block.
///
/// The name must be a string literal. Expands to nothing when the `tracy`
/// feature is off.
///
/// ```
/// fn cull_instances() {
///     tarn_core::profile_scope!("cull_instances");
/// }
/// # cull_instances();
/// ```
#[cfg(not(feature = "tracy"))]
#[macro_export]
macro_rules! profile_scope {
    ($name:literal) => {};
}

#[cfg(test)]
mod tests {
    #[test]
    fn scopes_compile_and_run() {
        super::start();
        {
            crate::profile_scope!("test_scope");
        }
        super::frame_mark();
    }
}
