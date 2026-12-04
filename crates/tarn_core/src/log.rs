//! Logging setup.
//!
//! Tarn logs through the [`tracing`] crate. Library code only *emits* events
//! (`tracing::info!`, `tracing::warn!`, ...); it never decides where they go. An
//! application chooses the destination once at startup, either by calling
//! [`init`] for sensible console output or by installing its own `tracing`
//! subscriber.
//!
//! # Filtering
//!
//! The `TARN_LOG` environment variable overrides the level passed to [`init`]. It
//! uses the `tracing` filter syntax:
//!
//! ```text
//! TARN_LOG=debug                       everything at debug and above
//! TARN_LOG=info,tarn_rhi=trace         info by default, trace for one crate
//! ```

use tracing_subscriber::EnvFilter;

/// How chatty the log should be. Each level includes the ones above it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// Only failures.
    Error,
    /// Failures and things that are probably mistakes.
    Warn,
    /// High-level progress: startup, device selection, feature availability.
    #[default]
    Info,
    /// Detail useful when investigating a problem.
    Debug,
    /// Everything, including per-frame events.
    Trace,
}

impl Level {
    fn as_filter(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
            Level::Trace => "trace",
        }
    }
}

/// Installs a console logger as the process-wide `tracing` subscriber.
///
/// `default_level` applies unless the `TARN_LOG` environment variable is set (see
/// the [module documentation](self)).
///
/// Returns `true` if the logger was installed and `false` if a subscriber was
/// already in place, in which case the existing one is left untouched. Calling
/// this more than once is therefore harmless.
pub fn init(default_level: Level) -> bool {
    let filter = EnvFilter::try_from_env("TARN_LOG")
        .unwrap_or_else(|_| EnvFilter::new(default_level.as_filter()));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .try_init()
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_init_is_harmless() {
        let _ = init(Level::Warn);
        assert!(
            !init(Level::Trace),
            "a second call must not replace the first logger"
        );
    }
}
