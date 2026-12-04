//! Helpers shared by the xtask commands: paths, settings and process running.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// xtask reports errors as plain messages.
pub(crate) type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

/// The repository root (the folder containing the workspace `Cargo.toml`).
pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the workspace root")
        .to_path_buf()
}

/// Cargo's output folder, honoring `CARGO_TARGET_DIR`.
pub(crate) fn target_dir() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from)
}

/// A `cargo` command that runs in the repository root, using the same cargo
/// binary that launched xtask.
pub(crate) fn cargo() -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root());
    command
}

/// A command for a cargo subcommand that ships with the toolchain, such as `fmt`
/// or `clippy`.
///
/// `cargo fmt` would normally do, but cargo looks for subcommands in
/// `$CARGO_HOME/bin` *before* the toolchain's own folder. On a machine with both
/// a standalone Rust install and a leftover rustup, that finds a rustup proxy for
/// a different toolchain, which may not have the component at all. Running the
/// tool that sits next to the active `cargo` avoids the mix-up.
pub(crate) fn cargo_tool(subcommand: &str) -> Command {
    let cargo = PathBuf::from(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    let sibling = cargo.with_file_name(format!("cargo-{subcommand}{}", env::consts::EXE_SUFFIX));

    let mut command = if sibling.is_file() {
        Command::new(sibling)
    } else {
        Command::new(&cargo)
    };
    command.arg(subcommand).current_dir(root());
    command
}

/// Runs a command to completion and fails if it does not exit successfully.
pub(crate) fn run(command: &mut Command, what: &str) -> Result<()> {
    let status = command
        .status()
        .map_err(|error| format!("could not start {what}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{what} failed ({status})").into())
    }
}

/// Reads a machine-specific setting.
///
/// The environment variable `key` wins; otherwise the `KEY=value` line in the
/// git-ignored `local.env` at the repository root is used. Blank values count as
/// unset.
pub(crate) fn setting(key: &str) -> Option<String> {
    if let Ok(value) = env::var(key)
        && !value.trim().is_empty()
    {
        return Some(value.trim().to_owned());
    }
    let text = fs::read_to_string(root().join("local.env")).ok()?;
    parse_env_file(&text, key)
}

/// Finds `key` in `KEY=value` text. `#` starts a comment line.
fn parse_env_file(text: &str, key: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Copies `source` to `destination` unless the destination already looks
/// identical (same size, not older). Returns whether a copy happened.
///
/// Some of the staged DLLs are tens of megabytes, so skipping unchanged files
/// keeps `cargo xtask run` instant.
pub(crate) fn copy_if_changed(source: &Path, destination: &Path) -> Result<bool> {
    let source_meta = fs::metadata(source)
        .map_err(|error| format!("cannot read {}: {error}", source.display()))?;

    if let Ok(destination_meta) = fs::metadata(destination) {
        let same_size = destination_meta.len() == source_meta.len();
        let not_older = match (destination_meta.modified(), source_meta.modified()) {
            (Ok(destination_time), Ok(source_time)) => destination_time >= source_time,
            _ => false,
        };
        if same_size && not_older {
            return Ok(false);
        }
    }

    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, destination).map_err(|error| {
        format!(
            "cannot copy {} to {}: {error}",
            source.display(),
            destination.display()
        )
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_file_parsing() {
        let text = "# comment\nFSR_SDK_DIR = C:\\sdk\\fsr \n\nEMPTY=\n#DXC_DIR=C:\\no\nA=1=2\n";
        assert_eq!(
            parse_env_file(text, "FSR_SDK_DIR").as_deref(),
            Some("C:\\sdk\\fsr")
        );
        assert_eq!(parse_env_file(text, "EMPTY"), None);
        assert_eq!(
            parse_env_file(text, "DXC_DIR"),
            None,
            "commented-out lines are ignored"
        );
        assert_eq!(parse_env_file(text, "A").as_deref(), Some("1=2"));
        assert_eq!(parse_env_file(text, "MISSING"), None);
    }

    #[test]
    fn copy_if_changed_skips_identical_files() {
        let dir = env::temp_dir().join(format!("tarn-xtask-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.bin");
        let destination = dir.join("nested").join("destination.bin");

        fs::write(&source, b"one").unwrap();
        assert!(
            copy_if_changed(&source, &destination).unwrap(),
            "first copy happens"
        );
        assert!(
            !copy_if_changed(&source, &destination).unwrap(),
            "second copy is skipped"
        );

        fs::write(&source, b"longer contents").unwrap();
        assert!(
            copy_if_changed(&source, &destination).unwrap(),
            "changed size triggers a copy"
        );
        assert_eq!(fs::read(&destination).unwrap(), b"longer contents");

        assert!(copy_if_changed(&dir.join("missing.bin"), &destination).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
