//! `cargo xtask check`, `cargo xtask fmt` and `cargo xtask doc`.

use std::time::Instant;

use crate::util::{self, Result};

/// Runs every quality gate, stopping at the first failure:
/// formatting, clippy with warnings as errors, tests, and the documentation
/// build with warnings as errors.
pub(crate) fn check() -> Result<()> {
    let started = Instant::now();

    step("format");
    util::run(
        util::cargo_tool("fmt").args(["--all", "--check"]),
        "cargo fmt",
    )?;

    step("clippy");
    util::run(
        util::cargo_tool("clippy").args(["--workspace", "--all-targets", "--", "-D", "warnings"]),
        "cargo clippy",
    )?;

    step("test");
    util::run(
        util::cargo().args(["test", "--workspace", "--quiet"]),
        "cargo test",
    )?;

    step("doc");
    build_docs(false)?;

    println!(
        "\nxtask: all checks passed in {:.1}s",
        started.elapsed().as_secs_f32()
    );
    Ok(())
}

/// Formats every crate in the workspace.
pub(crate) fn fmt() -> Result<()> {
    util::run(util::cargo_tool("fmt").arg("--all"), "cargo fmt")
}

/// Builds the API documentation for the workspace's own crates.
pub(crate) fn doc(open: bool) -> Result<()> {
    build_docs(open)?;
    println!(
        "xtask: API docs are in {}",
        util::target_dir().join("doc").display()
    );
    println!(
        "xtask: the guide is in {}",
        util::root().join("docs").join("guide").display()
    );
    Ok(())
}

fn build_docs(open: bool) -> Result<()> {
    let mut command = util::cargo();
    command.args([
        "doc",
        "--workspace",
        "--no-deps",
        "--document-private-items",
    ]);
    if open {
        command.arg("--open");
    }
    // Broken links and missing docs fail the build instead of scrolling past.
    command.env("RUSTDOCFLAGS", "-D warnings");
    util::run(&mut command, "cargo doc")
}

fn step(name: &str) {
    println!("\nxtask: ── {name} ──");
}
