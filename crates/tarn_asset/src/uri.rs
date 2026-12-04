//! Resolving the URIs glTF uses to point at buffers and images.

use std::fs;
use std::path::{Path, PathBuf};

use tarn_core::Result;

use crate::asset_error;

/// Where a glTF URI points.
pub(crate) enum Target {
    /// A file next to the glTF file.
    File(PathBuf),
    /// Bytes embedded in the URI itself (a base64 `data:` URI).
    Embedded(Vec<u8>),
}

/// Works out what `uri`, found in the glTF file `gltf`, refers to. Relative
/// paths are resolved against `base`, the folder containing the glTF file.
pub(crate) fn resolve(gltf: &Path, base: &Path, uri: &str) -> Result<Target> {
    if let Some(data) = uri.strip_prefix("data:") {
        let payload = data.split_once(";base64,").and_then(|(_, payload)| decode_base64(payload));
        return payload
            .map(Target::Embedded)
            .ok_or_else(|| asset_error(gltf, "a data URI is not valid base64"));
    }
    if uri.contains("://") {
        let scheme = uri.split("://").next().unwrap_or_default();
        return Err(asset_error(gltf, format!("`{scheme}://` URIs are not supported: {uri}")));
    }
    let relative = decode_percent(uri)
        .ok_or_else(|| asset_error(gltf, format!("URI `{uri}` is not valid UTF-8")))?;
    Ok(Target::File(base.join(relative)))
}

/// Reads the bytes `uri` refers to.
pub(crate) fn read(gltf: &Path, base: &Path, uri: &str) -> Result<Vec<u8>> {
    match resolve(gltf, base, uri)? {
        Target::Embedded(bytes) => Ok(bytes),
        Target::File(path) => fs::read(&path).map_err(|error| {
            asset_error(gltf, format!("cannot read `{}`: {error}", path.display()))
        }),
    }
}

/// Decodes standard base64, with or without padding. Returns `None` if the
/// text contains anything else.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for character in text.bytes() {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}

/// Replaces `%XX` escapes (such as `%20` for a space) with the bytes they
/// stand for. Returns `None` if the result is not UTF-8.
fn decode_percent(uri: &str) -> Option<String> {
    let hex = |digit: u8| char::from(digit).to_digit(16).map(|value| value as u8);
    let mut bytes = Vec::with_capacity(uri.len());
    let mut rest = uri.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        match (first, tail) {
            (b'%', [high, low, after @ ..]) if hex(*high).is_some() && hex(*low).is_some() => {
                bytes.push(hex(*high)? << 4 | hex(*low)?);
                rest = after;
            }
            _ => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_known_answers() {
        assert_eq!(decode_base64("").as_deref(), Some(&b""[..]));
        assert_eq!(decode_base64("Zg==").as_deref(), Some(&b"f"[..]));
        assert_eq!(decode_base64("Zm8=").as_deref(), Some(&b"fo"[..]));
        assert_eq!(decode_base64("Zm9v").as_deref(), Some(&b"foo"[..]));
        assert_eq!(decode_base64("Zm9vYmFy").as_deref(), Some(&b"foobar"[..]));
        assert_eq!(decode_base64("+/8=").as_deref(), Some(&[0xfb, 0xff][..]));
        assert_eq!(decode_base64("Zm9v YmFy"), None, "whitespace is not base64");
    }

    #[test]
    fn percent_escapes() {
        assert_eq!(decode_percent("plain.bin").as_deref(), Some("plain.bin"));
        assert_eq!(decode_percent("my%20rock%2Bmoss.bin").as_deref(), Some("my rock+moss.bin"));
        assert_eq!(decode_percent("100%.bin").as_deref(), Some("100%.bin"));
        assert_eq!(decode_percent("%zz").as_deref(), Some("%zz"));
        assert_eq!(decode_percent("%ff"), None, "a lone 0xff byte is not UTF-8");
    }

    #[test]
    fn uris_resolve_to_files_or_embedded_bytes() {
        let (gltf, base) = (Path::new("models/rock.gltf"), Path::new("models"));
        match resolve(gltf, base, "textures/rock%20diff.png").unwrap() {
            Target::File(path) => assert_eq!(path, Path::new("models/textures/rock diff.png")),
            Target::Embedded(_) => panic!("expected a file"),
        }
        match resolve(gltf, base, "data:application/octet-stream;base64,AAEC").unwrap() {
            Target::Embedded(bytes) => assert_eq!(bytes, [0, 1, 2]),
            Target::File(_) => panic!("expected embedded bytes"),
        }
        for unsupported in ["https://example.com/rock.bin", "data:text/plain,hello"] {
            let message = match resolve(gltf, base, unsupported) {
                Err(error) => error.to_string(),
                Ok(_) => panic!("`{unsupported}` should be rejected"),
            };
            assert!(message.contains("rock.gltf"), "{message}");
        }
    }
}
