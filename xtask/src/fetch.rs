//! `cargo xtask fetch`: downloads pinned third-party binaries.
//!
//! Only one thing is fetched today: the **DirectX 12 Agility SDK**, Microsoft's
//! redistributable Direct3D 12 runtime. Tarn ships it next to the executable so
//! the renderer does not depend on which Direct3D version the operating system
//! happens to have, and because AMD FSR Frame Generation requires it.
//!
//! The package version and its SHA-256 are pinned here. A download whose hash
//! does not match is rejected and deleted.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::util::{self, Result};

/// The Agility SDK release Tarn is built against.
///
/// The middle number is the `D3D12SDKVersion` the executable must declare; keep
/// the constant in `tarn_rhi` in step when changing this.
pub(crate) const AGILITY_VERSION: &str = "1.621.0";

/// SHA-256 of `microsoft.direct3d.d3d12.<AGILITY_VERSION>.nupkg` from nuget.org.
///
/// Verified against the SHA-512 that NuGet publishes in its package catalog.
const AGILITY_SHA256: &str = "560fb6b1904812529fb505a71840674ec1f34bbe48fba47729170370cdaf0141";

/// Where the Agility SDK package is unpacked.
pub(crate) fn agility_dir() -> PathBuf {
    util::root()
        .join("third_party")
        .join("agility-sdk")
        .join(AGILITY_VERSION)
}

/// The folder inside the unpacked package that holds the x64 runtime DLLs.
pub(crate) fn agility_bin_dir() -> PathBuf {
    agility_dir()
        .join("build")
        .join("native")
        .join("bin")
        .join("x64")
}

/// Downloads and unpacks everything that is missing. Does nothing if it is all
/// already present.
pub(crate) fn fetch() -> Result<()> {
    let marker = agility_bin_dir().join("D3D12Core.dll");
    if marker.exists() {
        println!("xtask: Agility SDK {AGILITY_VERSION} already present");
        return Ok(());
    }

    let downloads = util::root().join("third_party").join("downloads");
    fs::create_dir_all(&downloads)?;
    let package = downloads.join(format!("microsoft.direct3d.d3d12.{AGILITY_VERSION}.nupkg"));
    let url =
        format!("https://www.nuget.org/api/v2/package/Microsoft.Direct3D.D3D12/{AGILITY_VERSION}");

    println!("xtask: downloading Agility SDK {AGILITY_VERSION} from nuget.org");
    util::run(
        Command::new("curl.exe")
            .args([
                "--location",
                "--fail",
                "--silent",
                "--show-error",
                "--output",
            ])
            .arg(&package)
            .arg(&url),
        "curl",
    )?;

    let actual = hex(&Sha256::digest(fs::read(&package)?));
    if actual != AGILITY_SHA256 {
        fs::remove_file(&package)?;
        return Err(format!(
            "Agility SDK package hash mismatch\n  expected {AGILITY_SHA256}\n  actual   {actual}\n\
             The download was deleted. If the version was changed on purpose, update \
             AGILITY_SHA256 in xtask/src/fetch.rs."
        )
        .into());
    }

    // A .nupkg is a zip archive; Windows ships a tar.exe that can unpack it.
    let destination = agility_dir();
    if destination.exists() {
        fs::remove_dir_all(&destination)?;
    }
    fs::create_dir_all(&destination)?;
    util::run(
        Command::new("tar.exe")
            .arg("-xf")
            .arg(&package)
            .arg("-C")
            .arg(&destination),
        "tar",
    )?;

    if !marker.exists() {
        return Err(format!("unpacked package does not contain {}", marker.display()).into());
    }
    println!("xtask: Agility SDK unpacked to {}", destination.display());
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_encoding() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
    }

    #[test]
    fn sha256_known_answer() {
        assert_eq!(
            hex(&Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
