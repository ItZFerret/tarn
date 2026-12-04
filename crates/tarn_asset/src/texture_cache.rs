//! Keeping compressed textures on disk between runs, so that each is only
//! compressed once.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use sha2::{Digest, Sha256};
use tarn_core::{Error, Result};
use tarn_rhi::Format;
use tarn_scene::ImageData;

use crate::asset_error;
use crate::compress::{ENCODER_VERSION, TextureKind, block_compress};

/// The first bytes of every cache file.
const MAGIC: &[u8; 8] = b"TARNTEX1";

/// The formats a cache file can hold; a format's code in the file is its
/// index here.
const FORMATS: [Format; 11] = [
    Format::Rgba8Unorm,
    Format::Rgba8Srgb,
    Format::Bc1Unorm,
    Format::Bc1Srgb,
    Format::Bc3Unorm,
    Format::Bc3Srgb,
    Format::Bc4Unorm,
    Format::Bc5Unorm,
    Format::Bc6hUfloat,
    Format::Bc7Unorm,
    Format::Bc7Srgb,
];

/// A fingerprint of everything a compressed texture is made from: the
/// encoder and its settings, the [`TextureKind`], and the inputs added with
/// the `with_` methods. Two keys are equal only if all of these are.
///
/// Inputs can be files ([`with_file`](Self::with_file): name, size and
/// modification time, which is cheap and lets a cached texture be used
/// without even decoding its sources), pixels
/// ([`with_image`](Self::with_image): the exact content, for images that
/// are made or changed after loading) and free text
/// ([`with_text`](Self::with_text): how the inputs are combined).
///
/// ```
/// use tarn_asset::{CacheKey, TextureKind};
///
/// let color = CacheKey::new(TextureKind::Color).with_text("diffuse");
/// let normal = CacheKey::new(TextureKind::Normal).with_text("diffuse");
/// assert_ne!(color, normal);
/// assert_eq!(color, CacheKey::new(TextureKind::Color).with_text("diffuse"));
/// ```
#[derive(Clone)]
pub struct CacheKey {
    hasher: Sha256,
}

impl CacheKey {
    /// A key for a texture compressed as `kind`, with no inputs yet.
    pub fn new(kind: TextureKind) -> Self {
        let mut key = Self { hasher: Sha256::new() };
        key.field(ENCODER_VERSION.as_bytes());
        key.field(format!("{kind:?}").as_bytes());
        key
    }

    /// Adds a piece of text, such as a description of how the inputs are
    /// combined.
    pub fn with_text(mut self, text: &str) -> Self {
        self.field(text.as_bytes());
        self
    }

    /// Adds a file: its full path, size and modification time, so that the
    /// key changes when the file is replaced or edited. The contents are not
    /// read. Fails if the file does not exist.
    pub fn with_file(mut self, path: &Path) -> Result<Self> {
        let metadata = fs::metadata(path)
            .map_err(|error| asset_error(path, format!("cannot read file: {error}")))?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        let full = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.field(full.to_string_lossy().as_bytes());
        self.field(&metadata.len().to_le_bytes());
        self.field(&modified.to_le_bytes());
        Ok(self)
    }

    /// Adds an image: its size, format and every byte of every mip level.
    pub fn with_image(mut self, image: &ImageData) -> Self {
        self.field(&image.width.to_le_bytes());
        self.field(&image.height.to_le_bytes());
        self.field(format!("{:?}", image.format).as_bytes());
        self.field(&(image.mips.len() as u64).to_le_bytes());
        for level in &image.mips {
            self.field(level);
        }
        self
    }

    /// Hashes one length-prefixed field, so that no two different sequences
    /// of fields hash the same bytes.
    fn field(&mut self, bytes: &[u8]) {
        self.hasher.update((bytes.len() as u64).to_le_bytes());
        self.hasher.update(bytes);
    }

    /// The SHA-256 digest of everything added so far.
    fn digest(&self) -> [u8; 32] {
        self.hasher.clone().finalize().into()
    }
}

impl PartialEq for CacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.digest() == other.digest()
    }
}

impl Eq for CacheKey {}

impl std::fmt::Debug for CacheKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("CacheKey").field(&hex(&self.digest())).finish()
    }
}

/// A folder of compressed textures, one file per [`CacheKey`].
///
/// Files are written whole or not at all, and a file that is damaged, from
/// another version, or stored under another key is ignored, so the folder
/// can be deleted or shared between runs at any time.
///
/// ```
/// use tarn_asset::{CacheKey, TextureCache, TextureKind};
/// use tarn_rhi::Format;
/// use tarn_scene::ImageData;
///
/// # let dir = std::env::temp_dir().join(format!("tarn-doc-cache-{}", std::process::id()));
/// let cache = TextureCache::new(&dir);
/// let key = CacheKey::new(TextureKind::Data).with_text("example");
/// assert!(cache.load(&key).is_none());
/// cache.store(&key, &ImageData::solid([1, 2, 3, 4], Format::Rgba8Unorm))?;
/// assert_eq!(cache.load(&key).unwrap().mips[0], [1, 2, 3, 4]);
/// # std::fs::remove_dir_all(&dir).ok();
/// # Ok::<(), tarn_core::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureCache {
    dir: PathBuf,
}

impl TextureCache {
    /// A cache in `dir`, which is created when the first texture is stored.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The folder the cache keeps its files in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The texture stored under `key`, or `None` if there is none or its file
    /// cannot be read or is damaged.
    pub fn load(&self, key: &CacheKey) -> Option<ImageData> {
        let digest = key.digest();
        let bytes = fs::read(self.file(&digest)).ok()?;
        parse(&bytes, &digest)
    }

    /// Stores `image` under `key`, replacing what was there. The file is
    /// written under a temporary name and then renamed, so that an
    /// interrupted run leaves no half-written texture behind.
    ///
    /// Fails if the folder or file cannot be written, or if the image's
    /// format is not 8-bit RGBA or block-compressed.
    pub fn store(&self, key: &CacheKey, image: &ImageData) -> Result<()> {
        let code = FORMATS.iter().position(|&format| format == image.format).ok_or_else(|| {
            Error::Asset(format!("texture cache: cannot store {:?} images", image.format))
        })?;
        let digest = key.digest();
        let size: usize = image.mips.iter().map(|level| level.len() + 8).sum();
        let mut bytes = Vec::with_capacity(MAGIC.len() + digest.len() + 16 + size);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&digest);
        for value in [code as u32, image.width, image.height, image.mips.len() as u32] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for level in &image.mips {
            bytes.extend_from_slice(&(level.len() as u64).to_le_bytes());
            bytes.extend_from_slice(level);
        }

        fs::create_dir_all(&self.dir)?;
        let file = self.file(&digest);
        let temporary = file.with_extension(format!("tmp{}", std::process::id()));
        fs::write(&temporary, &bytes)?;
        fs::rename(&temporary, &file).inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })?;
        Ok(())
    }

    /// The path of the file for a key's digest.
    fn file(&self, digest: &[u8; 32]) -> PathBuf {
        self.dir.join(format!("{}.tex", hex(digest)))
    }
}

/// Reads a cache file, checking that it is complete and stored under
/// `digest`.
fn parse(bytes: &[u8], digest: &[u8; 32]) -> Option<ImageData> {
    let (magic, rest) = bytes.split_at_checked(MAGIC.len())?;
    let (stored, mut rest) = rest.split_at_checked(digest.len())?;
    if magic != MAGIC || stored != digest {
        return None;
    }
    let mut word = || -> Option<u32> {
        let (value, after) = rest.split_first_chunk::<4>()?;
        rest = after;
        Some(u32::from_le_bytes(*value))
    };
    let (code, width, height, count) = (word()?, word()?, word()?, word()?);
    let format = *FORMATS.get(code as usize)?;
    if count == 0 || count > 32 {
        return None;
    }
    let mut mips = Vec::with_capacity(count as usize);
    for level in 0..count {
        let (length, after) = rest.split_first_chunk::<8>()?;
        let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
        let expected = format.level_size((width >> level).max(1), (height >> level).max(1)).0;
        if length != expected {
            return None;
        }
        let (level, after) = after.split_at_checked(length)?;
        mips.push(level.to_vec());
        rest = after;
    }
    rest.is_empty().then_some(ImageData { width, height, format, mips })
}

/// Lower-case hexadecimal digits of `bytes`.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// How loaders store material textures: block-compressed or as 8-bit RGBA,
/// and where compressed textures are kept between runs.
///
/// The default compresses without a cache.
///
/// ```
/// use tarn_asset::{TextureKind, TextureOptions};
/// use tarn_rhi::Format;
/// use tarn_scene::ImageData;
///
/// let image = ImageData::checker(32, 4, [255; 4], [0, 0, 0, 255]);
/// let compressed = TextureOptions::default().compressed(&image, TextureKind::Color);
/// assert_eq!(compressed.unwrap().format, Format::Bc7Srgb);
/// assert!(TextureOptions::uncompressed().compressed(&image, TextureKind::Color).is_none());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureOptions {
    /// Block-compress textures (see [`block_compress`]). When false, they
    /// stay 8-bit RGBA.
    pub compress: bool,
    /// Where compressed textures are kept between runs. `None` compresses
    /// them on every run.
    pub cache: Option<TextureCache>,
}

impl Default for TextureOptions {
    fn default() -> Self {
        Self { compress: true, cache: None }
    }
}

impl TextureOptions {
    /// Leaves textures as 8-bit RGBA.
    pub fn uncompressed() -> Self {
        Self { compress: false, cache: None }
    }

    /// Compresses textures and keeps them in a [`TextureCache`] in `dir`.
    pub fn cached(dir: impl Into<PathBuf>) -> Self {
        Self { compress: true, cache: Some(TextureCache::new(dir)) }
    }

    /// The block-compressed form of `image` (see [`block_compress`]), taken
    /// from the cache when it has been compressed before. The cache key is
    /// the image's content, so this suits images that are made or changed
    /// after loading.
    ///
    /// Returns `None` when compression is off or the image cannot be
    /// compressed; use the image as it is then. A cache that cannot be
    /// written only makes the next run slower, so that is not an error.
    pub fn compressed(&self, image: &ImageData, kind: TextureKind) -> Option<ImageData> {
        if !self.compress || kind.compressed_format(image.format).is_none() {
            return None;
        }
        let Some(cache) = &self.cache else {
            return block_compress(image, kind);
        };
        let key = CacheKey::new(kind).with_image(image);
        if let Some(cached) = cache.load(&key) {
            return Some(cached);
        }
        let compressed = block_compress(image, kind)?;
        let _ = cache.store(&key, &compressed);
        Some(compressed)
    }

    /// [`compressed`](Self::compressed) for several images at once, in
    /// parallel. The results are in the order of `images`.
    pub fn compressed_all(&self, images: &[(&ImageData, TextureKind)]) -> Vec<Option<ImageData>> {
        images.par_iter().map(|&(image, kind)| self.compressed(image, kind)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    fn sample() -> ImageData {
        let mut image = ImageData::checker(16, 4, [10, 200, 30, 255], [90, 0, 250, 255]);
        image.format = Format::Rgba8Unorm;
        image
    }

    #[test]
    fn stored_textures_load_back_unchanged() {
        let dir = TempDir::new("texture-cache-round-trip");
        let cache = TextureCache::new(dir.path("cache"));
        let key = CacheKey::new(TextureKind::Data).with_text("round trip");
        let compressed = block_compress(&sample(), TextureKind::Data).unwrap();
        cache.store(&key, &compressed).unwrap();
        let loaded = cache.load(&key).unwrap();
        assert_eq!((loaded.width, loaded.height, loaded.format), (16, 16, Format::Bc7Unorm));
        assert_eq!(loaded.mips, compressed.mips);
        // Nothing is left under a temporary name.
        let files: Vec<_> = fs::read_dir(cache.dir()).unwrap().collect();
        assert_eq!(files.len(), 1);

        let other = CacheKey::new(TextureKind::Data).with_text("another");
        assert!(cache.load(&other).is_none());
    }

    #[test]
    fn damaged_or_misplaced_files_are_ignored() {
        let dir = TempDir::new("texture-cache-damaged");
        let cache = TextureCache::new(dir.path("cache"));
        let key = CacheKey::new(TextureKind::Color).with_text("damaged");
        cache.store(&key, &block_compress(&sample(), TextureKind::Data).unwrap()).unwrap();
        let file = cache.file(&key.digest());
        let bytes = fs::read(&file).unwrap();

        // Cut short.
        fs::write(&file, &bytes[..bytes.len() - 1]).unwrap();
        assert!(cache.load(&key).is_none());
        // Trailing garbage.
        fs::write(&file, [bytes.as_slice(), &[0]].concat()).unwrap();
        assert!(cache.load(&key).is_none());
        // Another key's file under this key's name.
        let other = CacheKey::new(TextureKind::Color).with_text("other");
        cache.store(&other, &sample()).unwrap();
        fs::copy(cache.file(&other.digest()), &file).unwrap();
        assert!(cache.load(&key).is_none());
        // Not a cache file at all.
        fs::write(&file, b"hello").unwrap();
        assert!(cache.load(&key).is_none());

        let float = ImageData::solid([0; 4], Format::Rgba32Float);
        assert!(matches!(cache.store(&key, &float), Err(Error::Asset(_))));
    }

    #[test]
    fn keys_change_with_every_input() {
        let dir = TempDir::new("texture-cache-keys");
        let path = dir.write("source.png", b"first");
        let key = |kind| CacheKey::new(kind).with_file(&path).unwrap();
        let first = key(TextureKind::Color);
        assert_eq!(first, key(TextureKind::Color));
        assert_ne!(first, key(TextureKind::Normal));
        assert_ne!(first, first.clone().with_text("more"));

        // A different size changes the key, even with the same time.
        fs::write(&path, b"second!").unwrap();
        assert_ne!(first, key(TextureKind::Color));
        let resized = key(TextureKind::Color);
        // A different time changes it too, even with the same size.
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_000_000)).unwrap();
        drop(file);
        assert_ne!(resized, key(TextureKind::Color));

        assert!(CacheKey::new(TextureKind::Data).with_file(&dir.path("missing.png")).is_err());

        // Image keys follow every byte, and fields do not run into each other.
        let image = sample();
        let mut changed = sample();
        changed.mips[0][5] ^= 1;
        let image_key = |image: &ImageData| CacheKey::new(TextureKind::Data).with_image(image);
        assert_eq!(image_key(&image), image_key(&sample()));
        assert_ne!(image_key(&image), image_key(&changed));
        let split = |a: &str, b: &str| CacheKey::new(TextureKind::Data).with_text(a).with_text(b);
        assert_ne!(split("ab", "c"), split("a", "bc"));
    }

    #[test]
    fn options_compress_once_and_then_read_the_cache() {
        let dir = TempDir::new("texture-cache-options");
        let options = TextureOptions::cached(dir.path("cache"));
        let image = sample();
        let first = options.compressed(&image, TextureKind::Data).unwrap();
        assert_eq!(first.format, Format::Bc7Unorm);
        let cache = options.cache.as_ref().unwrap();
        let key = CacheKey::new(TextureKind::Data).with_image(&image);
        let cached = cache.load(&key).unwrap();
        assert_eq!(cached.mips, first.mips);

        // A planted entry proves the second call reads the cache.
        let mips = first.mips.iter().map(|level| vec![7; level.len()]).collect();
        let planted = ImageData { mips, ..first.clone() };
        cache.store(&key, &planted).unwrap();
        assert_eq!(options.compressed(&image, TextureKind::Data).unwrap().mips, planted.mips);

        // Images that cannot be compressed are left alone, and so is
        // everything when compression is off.
        let odd = ImageData::new(6, 6, Format::Rgba8Unorm, vec![0; 6 * 6 * 4]);
        let all =
            options.compressed_all(&[(&odd, TextureKind::Data), (&image, TextureKind::Normal)]);
        assert!(all[0].is_none());
        assert_eq!(all[1].as_ref().unwrap().format, Format::Bc5Unorm);
        assert!(TextureOptions::uncompressed().compressed(&image, TextureKind::Data).is_none());
    }
}
