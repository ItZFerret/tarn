//! Build automation for the Tarn workspace.
//!
//! Run with `cargo xtask <command>` from anywhere in the repository. This is a
//! normal Rust program (the "xtask" convention), so the build needs no scripting
//! language or external build system.
//!
//! | Command | What it does |
//! | --- | --- |
//! | `check` | Formatting, clippy, tests and the documentation build. Must pass before every commit. |
//! | `fmt` | Formats all code. |
//! | `doc` | Builds the API documentation. |
//! | `fetch` | Downloads pinned third-party binaries (the DirectX 12 Agility SDK). |
//! | `assets` | Downloads the pinned CC0 models and textures of the demo (Poly Haven). |
//! | `stage` | Copies runtime DLLs (DXC, Agility SDK, AMD FSR) next to the built executables. |
//! | `run` | Stages, then runs the viewer. |
//! | `image` | Crops, compares and diffs captured screenshots. |
//!
//! Machine-specific paths come from environment variables or the git-ignored
//! `local.env` file at the repository root; see `local.env.example`.

mod assets;
mod check;
mod fetch;
mod image_tools;
mod stage;
mod util;

use std::process::ExitCode;

use util::Result;

const HELP: &str = "\
Tarn build automation

Usage: cargo xtask <command> [options]

Commands:
  check               Run formatting, clippy, tests and the doc build
  fmt                 Format all code
  doc [--open]        Build the API documentation
  fetch               Download pinned third-party binaries (Agility SDK)
  assets              Download the demo's CC0 models and textures (Poly Haven)
  stage [--release]   Copy runtime DLLs next to the built executables
  run [--release] [-- <viewer args>]
                      Stage, then run the viewer
  image crop <in> <out> <x> <y> <w> <h> [scale]
  image compare <a> <b> <out> [<x> <y> <w> <h> [scale]]
  image mean <in> <x> <y> <w> <h>
  image diff <a> <b> [<out>]
  image resize <in> <out> <width>
                      Inspect captured screenshots: enlarge a region, put two
                      captures side by side, or measure how much they differ;
                      or resize one, keeping its shape (.png or .jpg)
  help                Show this message

Settings (environment variable, or a line in local.env):
  FSR_SDK_DIR         Root of the AMD FSR SDK (the folder containing `Kits`)
  DXC_DIR             Folder with dxcompiler.dll and dxil.dll (default: newest Windows SDK)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    let Some((command, rest)) = args.split_first() else {
        print!("{HELP}");
        return Ok(());
    };

    match command.as_str() {
        "check" => {
            expect_no_args(rest)?;
            check::check()
        }
        "fmt" => {
            expect_no_args(rest)?;
            check::fmt()
        }
        "doc" => {
            let open = parse_flag(rest, "--open")?;
            check::doc(open)
        }
        "fetch" => {
            expect_no_args(rest)?;
            fetch::fetch()
        }
        "assets" => {
            expect_no_args(rest)?;
            assets::assets()
        }
        "stage" => {
            let release = parse_flag(rest, "--release")?;
            stage::stage(release)
        }
        "run" => {
            let (ours, viewer_args) = match rest.iter().position(|arg| arg == "--") {
                Some(split) => (&rest[..split], &rest[split + 1..]),
                None => (rest, &[][..]),
            };
            let release = parse_flag(ours, "--release")?;
            stage::stage(release)?;
            stage::run_viewer(release, viewer_args)
        }
        "image" => image_tools::run(rest),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command `{other}`; try `cargo xtask help`").into()),
    }
}

/// Accepts either no arguments or exactly `flag`. Returns whether it was given.
fn parse_flag(args: &[String], flag: &str) -> Result<bool> {
    match args {
        [] => Ok(false),
        [only] if only == flag => Ok(true),
        _ => Err(format!("unexpected arguments {args:?}; the only option here is `{flag}`").into()),
    }
}

fn expect_no_args(args: &[String]) -> Result<()> {
    if args.is_empty() { Ok(()) } else { Err(format!("unexpected arguments {args:?}").into()) }
}
