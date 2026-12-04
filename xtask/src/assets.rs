//! `cargo xtask assets`: downloads the demo's models and textures.
//!
//! The demo scene is built from photoscanned assets published by
//! [Poly Haven](https://polyhaven.com) under CC0 (public domain). They are too
//! large to keep in the repository, so `assets/manifest.txt` pins exactly which
//! files are needed, and this command fetches them into
//! `assets/polyhaven/<id>/`.
//!
//! Each file is pinned by size and MD5, the checksum Poly Haven publishes for
//! it. A download that does not match is deleted and reported. Files that are
//! already present and match are skipped, so the command can be interrupted and
//! run again, and running it on a complete folder only verifies it.
//!
//! The command also writes `assets/CREDITS.md`, which lists every asset with
//! its authors and license.
//!
//! # Manifest format
//!
//! One record per line; `#` starts a comment line:
//!
//! ```text
//! asset <id> <texture|model> <license> | <name> | <authors>
//! file <path below assets/polyhaven/<id>/> <bytes> <md5> <url>
//! ```
//!
//! A `file` line belongs to the `asset` line above it. To pin another file,
//! copy its size, MD5 and URL from `https://api.polyhaven.com/files/<id>`.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use std::{io, thread};

use md5::{Digest, Md5};

use crate::util::{self, Result};

/// The only host files are downloaded from.
const DOWNLOAD_HOST: &str = "https://dl.polyhaven.org/";

/// What the downloads identify themselves as. Poly Haven asks automated
/// clients for a `User-Agent`; this one names the tool and nothing else.
const USER_AGENT: &str = "tarn-xtask";

/// How many files are downloaded at the same time.
const PARALLEL_DOWNLOADS: usize = 4;

/// One asset of the manifest: a texture set or a model.
#[derive(Debug, PartialEq)]
struct Asset {
    /// Poly Haven's identifier, which is also the folder name.
    id: String,
    /// `texture` or `model`.
    kind: String,
    /// The license, `CC0` for everything on Poly Haven.
    license: String,
    /// The display name.
    name: String,
    /// The credit line.
    authors: String,
    files: Vec<AssetFile>,
}

/// One pinned file of an [`Asset`].
#[derive(Debug, PartialEq)]
struct AssetFile {
    /// Path below the asset's folder, with `/` separators.
    path: String,
    /// Expected size in bytes.
    size: u64,
    /// Expected MD5 as lowercase hex.
    md5: String,
    url: String,
}

/// A file that has to be fetched.
struct Download<'a> {
    asset: &'a Asset,
    file: &'a AssetFile,
    destination: PathBuf,
}

/// Where the manifest lives.
fn manifest_path() -> PathBuf {
    util::root().join("assets").join("manifest.txt")
}

/// The folder the assets are downloaded into.
fn download_dir() -> PathBuf {
    util::root().join("assets").join("polyhaven")
}

/// Downloads every asset file that is missing or does not match the manifest,
/// then writes the credits file and prints a summary.
pub(crate) fn assets() -> Result<()> {
    let started = Instant::now();
    let manifest = manifest_path();
    let text = fs::read_to_string(&manifest)
        .map_err(|error| format!("cannot read {}: {error}", manifest.display()))?;
    let assets = parse_manifest(&text)?;
    let file_count: usize = assets.iter().map(|asset| asset.files.len()).sum();
    let total_bytes: u64 = assets.iter().flat_map(|asset| &asset.files).map(|file| file.size).sum();
    println!(
        "xtask: {} assets, {file_count} files, {} pinned in {}",
        assets.len(),
        megabytes(total_bytes),
        manifest.display()
    );

    // Anything already on disk with the right contents is left alone.
    let mut downloads = Vec::new();
    for asset in &assets {
        for file in &asset.files {
            let destination = download_dir().join(&asset.id).join(&file.path);
            if verify(&destination, file).is_err() {
                downloads.push(Download { asset, file, destination });
            }
        }
    }
    let present = file_count - downloads.len();
    let download_bytes: u64 = downloads.iter().map(|download| download.file.size).sum();
    if !downloads.is_empty() {
        println!(
            "xtask: downloading {} files ({}) from {DOWNLOAD_HOST}",
            downloads.len(),
            megabytes(download_bytes)
        );
    }
    let failures = download_all(&downloads);

    let credits = util::root().join("assets").join("CREDITS.md");
    fs::write(&credits, credits_markdown(&assets))?;

    let downloaded = downloads.len() - failures.len();
    println!(
        "xtask: {present} files already present, {downloaded} downloaded, {} failed ({:.0} s)",
        failures.len(),
        started.elapsed().as_secs_f32()
    );
    println!("xtask: credits written to {}", credits.display());
    if failures.is_empty() {
        println!("xtask: all {file_count} asset files are in {}", download_dir().display());
        Ok(())
    } else {
        let list = failures.join("\n  ");
        Err(format!("{} asset files could not be fetched:\n  {list}", failures.len()).into())
    }
}

/// Fetches `downloads` a few at a time. Returns one message per failure.
fn download_all(downloads: &[Download]) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..PARALLEL_DOWNLOADS.min(downloads.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(download) = downloads.get(index) else {
                        break;
                    };
                    let label = format!("{}/{}", download.asset.id, download.file.path);
                    let position = format!("[{}/{}]", index + 1, downloads.len());
                    match fetch(download) {
                        Ok(()) => {
                            let size = megabytes(download.file.size);
                            println!("xtask: {position} {label} ({size})");
                        }
                        Err(error) => {
                            println!("xtask: {position} {label} FAILED: {error}");
                            let mut failures =
                                failures.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                            failures.push(format!("{label}: {error}"));
                        }
                    }
                }
            });
        }
    });
    failures.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Downloads one file next to its destination, checks it against the manifest
/// and only then moves it into place.
fn fetch(download: &Download) -> Result<()> {
    let destination = &download.destination;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut partial = destination.clone().into_os_string();
    partial.push(".part");
    let partial = PathBuf::from(partial);

    let output = Command::new("curl.exe")
        .args(["--location", "--fail", "--silent", "--show-error"])
        .args(["--retry", "3", "--user-agent", USER_AGENT, "--output"])
        .arg(&partial)
        .arg(&download.file.url)
        .output()
        .map_err(|error| format!("could not start curl: {error}"))?;
    if !output.status.success() {
        let _ = fs::remove_file(&partial);
        let message = String::from_utf8_lossy(&output.stderr);
        return Err(format!("curl failed ({}): {}", output.status, message.trim()).into());
    }
    if let Err(error) = verify(&partial, download.file) {
        fs::remove_file(&partial)?;
        return Err(format!("{error}; the download was deleted").into());
    }
    fs::rename(&partial, destination)?;
    Ok(())
}

/// Checks that the file at `path` has the size and MD5 the manifest pins.
fn verify(path: &Path, expected: &AssetFile) -> Result<()> {
    let size = fs::metadata(path)?.len();
    if size != expected.size {
        return Err(format!("size is {size} bytes, expected {}", expected.size).into());
    }
    let mut hasher = Md5::new();
    io::copy(&mut File::open(path)?, &mut hasher)?;
    let actual = hex(&hasher.finalize());
    if actual != expected.md5 {
        return Err(format!("MD5 is {actual}, expected {}", expected.md5).into());
    }
    Ok(())
}

/// Parses the manifest text. See the module documentation for the format.
fn parse_manifest(text: &str) -> Result<Vec<Asset>> {
    let mut assets: Vec<Asset> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let error = |message: &str| format!("manifest line {}: {message}: `{line}`", number + 1);
        match line.split_once(' ') {
            Some(("asset", rest)) => {
                let mut columns = rest.split('|').map(str::trim);
                let (Some(head), Some(name), Some(authors), None) =
                    (columns.next(), columns.next(), columns.next(), columns.next())
                else {
                    return Err(
                        error("expected `asset <id> <kind> <license> | name | authors`").into()
                    );
                };
                let &[id, kind, license] = &head.split_whitespace().collect::<Vec<_>>()[..] else {
                    return Err(
                        error("expected `<id> <kind> <license>` before the first `|`").into()
                    );
                };
                if !is_safe_name(id) {
                    return Err(error("the asset id must be a plain folder name").into());
                }
                if !matches!(kind, "texture" | "model") {
                    return Err(error("the kind must be `texture` or `model`").into());
                }
                if assets.iter().any(|asset| asset.id == id) {
                    return Err(error("this asset is listed twice").into());
                }
                assets.push(Asset {
                    id: id.to_owned(),
                    kind: kind.to_owned(),
                    license: license.to_owned(),
                    name: name.to_owned(),
                    authors: authors.to_owned(),
                    files: Vec::new(),
                });
            }
            Some(("file", rest)) => {
                let &[path, size, md5, url] = &rest.split_whitespace().collect::<Vec<_>>()[..]
                else {
                    return Err(error("expected `file <path> <bytes> <md5> <url>`").into());
                };
                let Some(asset) = assets.last_mut() else {
                    return Err(error("a `file` line needs an `asset` line above it").into());
                };
                if !path.split('/').all(is_safe_name) {
                    return Err(error("the path must be relative, without `..` or `\\`").into());
                }
                let size: u64 = size.parse().map_err(|_| error("the size is not a number"))?;
                if md5.len() != 32
                    || !md5.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                {
                    return Err(error("the MD5 must be 32 lowercase hex digits").into());
                }
                if !url.starts_with(DOWNLOAD_HOST) {
                    return Err(error("files may only come from dl.polyhaven.org").into());
                }
                if asset.files.iter().any(|file| file.path == path) {
                    return Err(error("this file is listed twice").into());
                }
                asset.files.push(AssetFile {
                    path: path.to_owned(),
                    size,
                    md5: md5.to_owned(),
                    url: url.to_owned(),
                });
            }
            _ => return Err(error("expected an `asset` or `file` line").into()),
        }
    }
    if let Some(asset) = assets.iter().find(|asset| asset.files.is_empty()) {
        return Err(format!("manifest: asset `{}` lists no files", asset.id).into());
    }
    Ok(assets)
}

/// Whether `name` is safe as one path component below the download folder: a
/// plain file or folder name that cannot climb out of it.
fn is_safe_name(name: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    !name.is_empty() && name.bytes().all(plain) && !name.starts_with('.') && !name.ends_with('.')
}

/// The contents of `assets/CREDITS.md`.
fn credits_markdown(assets: &[Asset]) -> String {
    let mut text = String::from(
        "# Asset credits\n\n\
         The models and textures of the Tarn demo come from [Poly Haven](https://polyhaven.com).\n\
         They are licensed [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/): public\n\
         domain, free for any use. Credit is not required; it is given here with thanks.\n\n\
         This file is generated by `cargo xtask assets` from `assets/manifest.txt`; do not edit\n\
         it by hand.\n",
    );
    for (kind, heading) in [("texture", "Textures"), ("model", "Models")] {
        let _ = write!(text, "\n## {heading}\n\n| Asset | Authors | License | Source |\n");
        text.push_str("| --- | --- | --- | --- |\n");
        for asset in assets.iter().filter(|asset| asset.kind == kind) {
            let Asset { id, license, name, authors, .. } = asset;
            let _ = writeln!(
                text,
                "| {name} (`{id}`) | {authors} | {license} | <https://polyhaven.com/a/{id}> |"
            );
        }
    }
    text
}

/// A byte count as megabytes, for messages.
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# comment

asset snow_02 texture CC0 | Snow 02 | Rob Tuytel
file snow_02_diff_2k.jpg 123 0123456789abcdef0123456789abcdef https://dl.polyhaven.org/a/snow.jpg
asset fern_02 model CC0 | Fern 02 | Rob Tuytel, Rico Cilliers
file fern_02_2k.gltf 7 00000000000000000000000000000000 https://dl.polyhaven.org/a/fern.gltf
file textures/fern_02_diff_2k.jpg 9 ffffffffffffffffffffffffffffffff https://dl.polyhaven.org/f.jpg
";

    #[test]
    fn manifest_parsing() {
        let assets = parse_manifest(SAMPLE).unwrap();
        assert_eq!(assets.len(), 2);
        assert_eq!(assets[0].id, "snow_02");
        assert_eq!((assets[0].kind.as_str(), assets[0].license.as_str()), ("texture", "CC0"));
        assert_eq!(
            (assets[0].name.as_str(), assets[0].authors.as_str()),
            ("Snow 02", "Rob Tuytel")
        );
        assert_eq!(
            assets[0].files,
            [AssetFile {
                path: "snow_02_diff_2k.jpg".to_owned(),
                size: 123,
                md5: "0123456789abcdef0123456789abcdef".to_owned(),
                url: "https://dl.polyhaven.org/a/snow.jpg".to_owned(),
            }]
        );
        assert_eq!(assets[1].authors, "Rob Tuytel, Rico Cilliers");
        assert_eq!(assets[1].files.len(), 2);
        assert_eq!(assets[1].files[1].path, "textures/fern_02_diff_2k.jpg");
    }

    #[test]
    fn manifest_errors_name_the_line() {
        let md5 = "0123456789abcdef0123456789abcdef";
        let asset = "asset a texture CC0 | A | Someone";
        let bad = [
            format!("file a.jpg 1 {md5} https://dl.polyhaven.org/a.jpg"),
            format!("{asset}\nfile ../a.jpg 1 {md5} https://dl.polyhaven.org/a.jpg"),
            format!("{asset}\nfile /a.jpg 1 {md5} https://dl.polyhaven.org/a.jpg"),
            format!("{asset}\nfile c:\\a.jpg 1 {md5} https://dl.polyhaven.org/a.jpg"),
            format!("{asset}\nfile a.jpg one {md5} https://dl.polyhaven.org/a.jpg"),
            format!("{asset}\nfile a.jpg 1 ABC https://dl.polyhaven.org/a.jpg"),
            format!("{asset}\nfile a.jpg 1 {md5} https://example.com/a.jpg"),
            format!("{asset}\nfile a.jpg 1 {md5}"),
            format!("{asset}\nfile a.jpg 1 {md5} https://dl.polyhaven.org/a.jpg\n{asset}"),
            "asset a texture CC0 | A".to_owned(),
            "asset ../a texture CC0 | A | Someone".to_owned(),
            "asset a sound CC0 | A | Someone".to_owned(),
            "download everything".to_owned(),
            asset.to_owned(),
        ];
        for text in bad {
            let message = parse_manifest(&text).expect_err(&text).to_string();
            assert!(message.contains("manifest"), "{message}");
        }
    }

    #[test]
    fn the_repository_manifest_is_valid() {
        let text = fs::read_to_string(manifest_path()).unwrap();
        let assets = parse_manifest(&text).unwrap();
        assert!(assets.iter().any(|asset| asset.kind == "texture"));
        assert!(assets.iter().any(|asset| asset.kind == "model"));
        assert!(assets.iter().all(|asset| asset.license == "CC0"));
    }

    #[test]
    fn credits_list_every_asset_under_its_kind() {
        let credits = credits_markdown(&parse_manifest(SAMPLE).unwrap());
        let textures = credits.find("## Textures").unwrap();
        let models = credits.find("## Models").unwrap();
        let snow = credits.find("| Snow 02 (`snow_02`) | Rob Tuytel | CC0 |").unwrap();
        let fern =
            credits.find("| Fern 02 (`fern_02`) | Rob Tuytel, Rico Cilliers | CC0 |").unwrap();
        assert!(textures < snow && snow < models && models < fern, "{credits}");
        assert!(credits.contains("<https://polyhaven.com/a/fern_02>"));
    }

    #[test]
    fn verification_checks_size_and_md5() {
        let dir = std::env::temp_dir().join(format!("tarn-xtask-assets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("abc.txt");
        fs::write(&path, b"abc").unwrap();
        let pinned = |size: u64, md5: &str| AssetFile {
            path: "abc.txt".to_owned(),
            size,
            md5: md5.to_owned(),
            url: String::new(),
        };

        // The MD5 of "abc" from RFC 1321.
        let md5 = "900150983cd24fb0d6963f7d28e17f72";
        assert!(verify(&path, &pinned(3, md5)).is_ok());
        let wrong_size = verify(&path, &pinned(4, md5)).unwrap_err().to_string();
        assert!(wrong_size.contains("size is 3 bytes"), "{wrong_size}");
        let wrong_hash = verify(&path, &pinned(3, &"0".repeat(32))).unwrap_err().to_string();
        assert!(wrong_hash.contains(md5), "{wrong_hash}");
        assert!(verify(&dir.join("missing.txt"), &pinned(3, md5)).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn safe_names() {
        for good in ["snow_02", "fern_02_diff_2k.jpg", "a-b.c"] {
            assert!(is_safe_name(good), "{good}");
        }
        for bad in ["", ".", "..", ".hidden", "a/b", "a\\b", "c:", "a b", "trailing."] {
            assert!(!is_safe_name(bad), "{bad}");
        }
    }
}
