//! The error type shared by all Tarn crates.
//!
//! Tarn reports failures as values. Nothing in the renderer panics on a condition
//! the outside world can cause (a missing file, an unsupported GPU, a lost
//! device); those all surface as an [`Error`].

/// Everything that can go wrong inside Tarn.
///
/// The variants are deliberately coarse: they tell the application *what kind* of
/// thing failed so it can decide what to do, while the message carries the
/// detail for a human.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The GPU, driver or operating system lacks something Tarn requires, such as
    /// hardware ray tracing or mesh shaders.
    #[error("unsupported hardware or driver: {0}")]
    Unsupported(String),

    /// A graphics API call failed.
    #[error("graphics device error: {0}")]
    Device(String),

    /// The graphics device was lost (driver crash, GPU removed, driver update).
    /// The renderer must be recreated.
    #[error("graphics device was removed: {0}")]
    DeviceRemoved(String),

    /// A shader failed to compile. The message contains the compiler output.
    #[error("shader compilation failed: {0}")]
    Shader(String),

    /// An asset could not be loaded, decoded or cooked.
    #[error("asset error: {0}")]
    Asset(String),

    /// A setting, console variable or description was invalid.
    #[error("invalid configuration: {0}")]
    Config(String),

    /// A file or other operating-system resource could not be accessed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// A `Result` whose error type defaults to [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_errors_convert() {
        fn fails() -> Result<()> {
            Err(std::io::Error::other("disk on fire"))?;
            Ok(())
        }
        let message = fails().unwrap_err().to_string();
        assert!(message.contains("disk on fire"), "{message}");
    }
}
