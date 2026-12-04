//! `cargo xtask stage` and `cargo xtask run`.
//!
//! Tarn's executables load several DLLs at runtime that cargo knows nothing
//! about. Staging copies them into cargo's output folder so the executables find
//! them:
//!
//! | Files | From | To |
//! | --- | --- | --- |
//! | `dxcompiler.dll`, `dxil.dll` | `DXC_DIR`, or the newest Windows SDK | next to the executable |
//! | `D3D12Core.dll`, `d3d12SDKLayers.dll` | the fetched Agility SDK | `D3D12\` next to the executable |
//! | `amd_fidelityfx_*_dx12.dll` | `FSR_SDK_DIR` | next to the executable |
//!
//! The Agility SDK goes in a subfolder because Direct3D requires it to be loaded
//! from a path the executable names explicitly, separate from the system copy.

use std::fs;
use std::path::{Path, PathBuf};

use crate::fetch;
use crate::util::{self, Result};

/// The subfolder, relative to the executable, that holds the Agility SDK.
/// `tarn_rhi` must declare the same path.
const AGILITY_SUBDIR: &str = "D3D12";

/// Copies all runtime DLLs into `target/debug` or `target/release`.
pub(crate) fn stage(release: bool) -> Result<()> {
    let output = util::target_dir().join(if release { "release" } else { "debug" });
    fs::create_dir_all(&output)?;
    let mut copied = 0;
    let mut total = 0;
    let mut copy = |source: &Path, destination: &Path| -> Result<()> {
        total += 1;
        if util::copy_if_changed(source, destination)? {
            copied += 1;
        }
        Ok(())
    };

    // DXC: the HLSL compiler, used at runtime for shader hot reload.
    let dxc = dxc_dir()?;
    for name in ["dxcompiler.dll", "dxil.dll"] {
        copy(&dxc.join(name), &output.join(name))?;
    }

    // DirectX 12 Agility SDK.
    let agility = fetch::agility_bin_dir();
    if !agility.join("D3D12Core.dll").exists() {
        return Err(
            "the Agility SDK has not been downloaded; run `cargo xtask fetch` first".into(),
        );
    }
    for name in ["D3D12Core.dll", "d3d12SDKLayers.dll"] {
        copy(&agility.join(name), &output.join(AGILITY_SUBDIR).join(name))?;
    }

    // AMD FSR. Optional: the renderer reports FSR as unavailable without it.
    match util::setting("FSR_SDK_DIR") {
        Some(sdk) => {
            let signed = Path::new(&sdk)
                .join("Kits")
                .join("FidelityFX")
                .join("signedbin");
            let dlls = fsr_dx12_dlls(&signed)?;
            if dlls.is_empty() {
                return Err(format!("no FSR DirectX 12 DLLs found in {}", signed.display()).into());
            }
            for dll in &dlls {
                let name = dll.file_name().expect("listed files have names");
                copy(dll, &output.join(name))?;
            }
        }
        None => println!(
            "xtask: warning: FSR_SDK_DIR is not set, so AMD FSR DLLs were not staged \
             (see local.env.example)"
        ),
    }

    println!(
        "xtask: staged {total} files into {} ({copied} copied)",
        output.display()
    );
    Ok(())
}

/// Runs the viewer through cargo, passing `viewer_args` to it.
pub(crate) fn run_viewer(release: bool, viewer_args: &[String]) -> Result<()> {
    let mut command = util::cargo();
    command.args(["run", "--package", "viewer"]);
    if release {
        command.arg("--release");
    }
    command.arg("--").args(viewer_args);
    util::run(&mut command, "viewer")
}

/// Finds the folder holding `dxcompiler.dll`: `DXC_DIR` if set, otherwise the
/// newest Windows SDK that has it.
fn dxc_dir() -> Result<PathBuf> {
    if let Some(dir) = util::setting("DXC_DIR") {
        let dir = PathBuf::from(dir);
        return if dir.join("dxcompiler.dll").exists() {
            Ok(dir)
        } else {
            Err(format!(
                "DXC_DIR is set to {} but dxcompiler.dll is not there",
                dir.display()
            )
            .into())
        };
    }

    let program_files = std::env::var_os("ProgramFiles(x86)")
        .ok_or("ProgramFiles(x86) is not set; set DXC_DIR to locate dxcompiler.dll")?;
    let bin = Path::new(&program_files)
        .join("Windows Kits")
        .join("10")
        .join("bin");

    let mut candidates: Vec<(Vec<u32>, PathBuf)> = fs::read_dir(&bin)
        .map_err(|_| {
            format!(
                "no Windows SDK found at {}; install it or set DXC_DIR to a folder containing \
                 dxcompiler.dll",
                bin.display()
            )
        })?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let version = parse_version(entry.file_name().to_str()?)?;
            let dir = entry.path().join("x64");
            dir.join("dxcompiler.dll")
                .exists()
                .then_some((version, dir))
        })
        .collect();
    candidates.sort();

    candidates.pop().map(|(_, dir)| dir).ok_or_else(|| {
        format!(
            "no Windows SDK under {} contains dxcompiler.dll; set DXC_DIR",
            bin.display()
        )
        .into()
    })
}

/// Parses a dotted version such as `10.0.26100.0` so versions sort numerically.
fn parse_version(text: &str) -> Option<Vec<u32>> {
    text.split('.').map(|part| part.parse().ok()).collect()
}

/// Lists the DirectX 12 FSR DLLs in the SDK's signed-binary folder.
fn fsr_dx12_dlls(signed: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(signed)
        .map_err(|error| format!("cannot read FSR SDK folder {}: {error}", signed.display()))?;
    let mut dlls: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_fsr_dx12_dll)
        })
        .collect();
    dlls.sort();
    Ok(dlls)
}

fn is_fsr_dx12_dll(name: &str) -> bool {
    name.starts_with("amd_fidelityfx_") && name.ends_with("_dx12.dll")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_sort_numerically() {
        let mut versions = [
            parse_version("10.0.9.0"),
            parse_version("10.0.26100.0"),
            parse_version("10.0.100.0"),
        ];
        versions.sort();
        assert_eq!(
            versions.last().unwrap().as_deref(),
            Some(&[10, 0, 26100, 0][..])
        );
        assert_eq!(parse_version("x64"), None);
        assert_eq!(parse_version("10.0.x"), None);
    }

    #[test]
    fn only_dx12_fsr_dlls_are_staged() {
        assert!(is_fsr_dx12_dll("amd_fidelityfx_loader_dx12.dll"));
        assert!(is_fsr_dx12_dll("amd_fidelityfx_upscaler_dx12.dll"));
        assert!(!is_fsr_dx12_dll("amd_fidelityfx_upscaler_vk.dll"));
        assert!(!is_fsr_dx12_dll("amd_fidelityfx_loader_dx12.lib"));
        assert!(!is_fsr_dx12_dll("something_dx12.dll"));
    }
}
