//! Block compression: storing textures in the GPU's BC formats, which take a
//! quarter of the memory of 8-bit RGBA.

use std::borrow::Cow;

use glam::Vec3;
use intel_tex_2::{RgSurface, RgbaSurface, bc5, bc7};
use rayon::prelude::*;
use tarn_rhi::Format;
use tarn_scene::ImageData;

/// Describes the encoder and its settings. It is part of every
/// [`CacheKey`](crate::CacheKey), so changing it here makes caches compress
/// everything again: change it whenever the same input would compress to
/// different bytes (another encoder, other settings, other mip filters).
pub(crate) const ENCODER_VERSION: &str =
    "tarn bc v1: intel_tex_2 0.5 BC7 basic, BC5; box-filtered mips, renormalized normals";

/// Block rows each parallel task encodes.
const STRIP_BLOCK_ROWS: usize = 8;

/// What a texture holds, which decides how [`block_compress`] stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureKind {
    /// Color: base color or emissive, with optional opacity in alpha. Stored
    /// as BC7 in the image's own color space ([`Format::Bc7Srgb`] or
    /// [`Format::Bc7Unorm`]).
    Color,
    /// A tangent-space normal map. Stored as [`Format::Bc5Unorm`], which
    /// keeps only X (red) and Y (green): blue reads as 0, and shaders rebuild
    /// Z as `sqrt(1 - x² - y²)`.
    Normal,
    /// Any other linear data, such as packed occlusion, roughness and
    /// metallic. Stored as [`Format::Bc7Unorm`].
    Data,
}

impl TextureKind {
    /// The block-compressed format that an image of `format` holding this
    /// kind of data is stored in, or `None` if `format` is not 8-bit RGBA.
    ///
    /// ```
    /// use tarn_asset::TextureKind;
    /// use tarn_rhi::Format;
    ///
    /// assert_eq!(TextureKind::Color.compressed_format(Format::Rgba8Srgb), Some(Format::Bc7Srgb));
    /// assert_eq!(TextureKind::Normal.compressed_format(Format::Rgba8Unorm), Some(Format::Bc5Unorm));
    /// assert_eq!(TextureKind::Data.compressed_format(Format::Rgba16Float), None);
    /// ```
    pub fn compressed_format(self, format: Format) -> Option<Format> {
        if !matches!(format, Format::Rgba8Unorm | Format::Rgba8Srgb) {
            return None;
        }
        Some(match (self, format) {
            (TextureKind::Normal, _) => Format::Bc5Unorm,
            (_, Format::Rgba8Srgb) => Format::Bc7Srgb,
            _ => Format::Bc7Unorm,
        })
    }
}

/// Block-compresses an 8-bit RGBA image, with all its mip levels, into the
/// format [`TextureKind::compressed_format`] names.
///
/// The GPU cannot generate the mip levels of a compressed texture, so they
/// are made here. An image with one level gets the full chain, built like
/// [`ImageData::generate_mips`] builds it; an image that already has its
/// levels keeps them (so a chain from
/// [`preserve_alpha_coverage`](crate::preserve_alpha_coverage) survives).
/// Normal maps are the exception: their chain is always rebuilt from level 0,
/// averaging directions and scaling each back to unit length, which the
/// two-channel format needs to rebuild Z correctly.
///
/// Color and data whose level 0 has any alpha below 255 keep their alpha;
/// otherwise the alpha channel is dropped and reads as 1.
///
/// Returns `None` if the image cannot be compressed: it is not 8-bit RGBA,
/// the sides of level 0 are not multiples of 4 (which Direct3D requires of
/// block-compressed textures), or a level has the wrong size.
///
/// The work is spread over the rayon thread pool.
///
/// ```
/// use tarn_asset::{TextureKind, block_compress};
/// use tarn_rhi::Format;
/// use tarn_scene::ImageData;
///
/// let image = ImageData::checker(64, 8, [200, 30, 30, 255], [20, 20, 20, 255]);
/// let compressed = block_compress(&image, TextureKind::Color).unwrap();
/// assert_eq!(compressed.format, Format::Bc7Srgb);
/// // 64 x 64 down to 1 x 1, at one byte per pixel (and 16 bytes for each
/// // level smaller than a block).
/// assert_eq!(compressed.mips.len(), 7);
/// assert_eq!(compressed.mips[0].len(), 64 * 64);
/// assert_eq!(compressed.mips[6].len(), 16);
/// ```
pub fn block_compress(image: &ImageData, kind: TextureKind) -> Option<ImageData> {
    let format = kind.compressed_format(image.format)?;
    let (width, height) = (image.width, image.height);
    if width == 0 || height == 0 || !width.is_multiple_of(4) || !height.is_multiple_of(4) {
        return None;
    }
    let level_0 = image.mips.first()?;
    if level_0.len() != width as usize * height as usize * 4 {
        return None;
    }
    let levels: Cow<'_, [Vec<u8>]> = match kind {
        TextureKind::Normal => Cow::Owned(normal_levels(level_0, width, height)),
        _ if image.mips.len() == 1 => {
            let mut full = ImageData::new(width, height, image.format, level_0.clone());
            full.generate_mips();
            Cow::Owned(full.mips)
        }
        _ => Cow::Borrowed(&image.mips),
    };
    let sizes: Vec<(u32, u32)> =
        (0..levels.len() as u32).map(|level| level_size(width, height, level)).collect();
    let complete = levels
        .iter()
        .zip(&sizes)
        .all(|(pixels, &(width, height))| pixels.len() == width as usize * height as usize * 4);
    if !complete {
        return None;
    }
    let alpha = kind != TextureKind::Normal
        && level_0.as_chunks::<4>().0.par_iter().any(|pixel| pixel[3] != 255);
    let mips = levels
        .par_iter()
        .zip(&sizes)
        .map(|(pixels, &(width, height))| encode_level(pixels, width, height, format, alpha))
        .collect();
    Some(ImageData { width, height, format, mips })
}

/// The size of mip level `level` of an image whose level 0 is `width` x `height`.
fn level_size(width: u32, height: u32, level: u32) -> (u32, u32) {
    ((width >> level).max(1), (height >> level).max(1))
}

/// Builds the mip chain of a normal map from its level 0: each level is the
/// 2x2 average of the one above, and every vector is scaled to unit length.
/// The result is 8-bit RGBA, with Z in blue and full alpha.
fn normal_levels(pixels: &[u8], width: u32, height: u32) -> Vec<Vec<u8>> {
    let decode = |pixel: &[u8; 4]| {
        let value = |channel: usize| f32::from(pixel[channel]) / 255.0 * 2.0 - 1.0;
        Vec3::new(value(0), value(1), value(2)).normalize_or(Vec3::Z)
    };
    let encode = |vectors: &[Vec3]| -> Vec<u8> {
        let byte = |value: f32| ((value * 0.5 + 0.5) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        vectors.par_iter().flat_map_iter(|v| [byte(v.x), byte(v.y), byte(v.z), 255]).collect()
    };

    let mut vectors: Vec<Vec3> = pixels.as_chunks::<4>().0.par_iter().map(decode).collect();
    let (mut width, mut height) = (width as usize, height as usize);
    let mut levels = vec![encode(&vectors)];
    while width > 1 || height > 1 {
        let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
        let source = &vectors;
        let next: Vec<Vec3> = (0..next_width * next_height)
            .into_par_iter()
            .map(|index| {
                let (x, y) = (index % next_width, index / next_width);
                let (x0, x1) = ((x * 2).min(width - 1), (x * 2 + 1).min(width - 1));
                let (y0, y1) = ((y * 2).min(height - 1), (y * 2 + 1).min(height - 1));
                let texel = |x: usize, y: usize| source[y * width + x];
                (texel(x0, y0) + texel(x1, y0) + texel(x0, y1) + texel(x1, y1))
                    .normalize_or(Vec3::Z)
            })
            .collect();
        levels.push(encode(&next));
        vectors = next;
        (width, height) = (next_width, next_height);
    }
    levels
}

/// Encodes one 8-bit RGBA mip level of `width` x `height` pixels as `format`
/// (BC5 or BC7). `alpha` keeps the alpha channel of BC7.
fn encode_level(pixels: &[u8], width: u32, height: u32, format: Format, alpha: bool) -> Vec<u8> {
    let (padded_width, padded_height) = (width.next_multiple_of(4), height.next_multiple_of(4));
    let padded = pad_to_blocks(pixels, width, height);
    let (size, block_row_bytes) = format.level_size(width, height);
    let mut blocks = vec![0u8; size];
    let strips = blocks.par_chunks_mut(block_row_bytes * STRIP_BLOCK_ROWS).enumerate();
    if format == Format::Bc5Unorm {
        let red_green: Vec<u8> =
            padded.as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1]]).collect();
        let stride = padded_width as usize * 2;
        strips.for_each(|(strip, output)| {
            let rows = output.len() / block_row_bytes * 4;
            let start = strip * STRIP_BLOCK_ROWS * 4 * stride;
            let surface = RgSurface {
                data: &red_green[start..start + rows * stride],
                width: padded_width,
                height: rows as u32,
                stride: stride as u32,
            };
            bc5::compress_blocks_into(&surface, output);
        });
    } else {
        let stride = padded_width as usize * 4;
        strips.for_each(|(strip, output)| {
            let rows = output.len() / block_row_bytes * 4;
            let start = strip * STRIP_BLOCK_ROWS * 4 * stride;
            let surface = RgbaSurface {
                data: &padded[start..start + rows * stride],
                width: padded_width,
                height: rows as u32,
                stride: stride as u32,
            };
            let settings =
                if alpha { bc7::alpha_basic_settings() } else { bc7::opaque_basic_settings() };
            bc7::compress_blocks_into(&settings, &surface, output);
        });
    }
    debug_assert_eq!(padded.len(), padded_width as usize * padded_height as usize * 4);
    blocks
}

/// Extends an 8-bit RGBA image to whole 4x4 blocks by repeating its last
/// column and row. Images that are whole blocks already are borrowed.
fn pad_to_blocks(pixels: &[u8], width: u32, height: u32) -> Cow<'_, [u8]> {
    let (width, height) = (width as usize, height as usize);
    let (padded_width, padded_height) = (width.next_multiple_of(4), height.next_multiple_of(4));
    if (padded_width, padded_height) == (width, height) {
        return Cow::Borrowed(pixels);
    }
    let mut padded = Vec::with_capacity(padded_width * padded_height * 4);
    for y in 0..padded_height {
        let row = &pixels[y.min(height - 1) * width * 4..][..width * 4];
        padded.extend_from_slice(row);
        let last = &row[(width - 1) * 4..];
        for _ in width..padded_width {
            padded.extend_from_slice(last);
        }
    }
    Cow::Owned(padded)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes a BC5 or BC7 level back to 8-bit RGBA (BC5 gives blue 0 and
    /// alpha 255).
    fn decode(format: Format, blocks: &[u8], width: u32, height: u32) -> Vec<u8> {
        let (width, height) = (width as usize, height as usize);
        let blocks_wide = width.div_ceil(4);
        let mut pixels = vec![0u8; width * height * 4];
        for (index, block) in blocks.as_chunks::<16>().0.iter().enumerate() {
            let mut texels = [0u8; 64];
            if format == Format::Bc5Unorm {
                let mut red_green = [0u8; 32];
                bcdec_rs::bc5(block, &mut red_green, 8, false);
                for (texel, rg) in
                    texels.as_chunks_mut::<4>().0.iter_mut().zip(red_green.as_chunks::<2>().0)
                {
                    *texel = [rg[0], rg[1], 0, 255];
                }
            } else {
                bcdec_rs::bc7(block, &mut texels, 16);
            }
            let (block_x, block_y) = (index % blocks_wide * 4, index / blocks_wide * 4);
            for (offset, texel) in texels.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (block_x + offset % 4, block_y + offset / 4);
                if x < width && y < height {
                    pixels[(y * width + x) * 4..][..4].copy_from_slice(texel);
                }
            }
        }
        pixels
    }

    /// A smooth, colorful test picture with some detail.
    fn picture(width: u32, height: u32, alpha: bool) -> ImageData {
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
                let wave = ((u * 19.0).sin() * (v * 13.0).cos() * 0.5 + 0.5) * 255.0;
                let a = if alpha { (u * 255.0) as u8 } else { 255 };
                pixels.extend([(u * 255.0) as u8, (v * 255.0) as u8, wave as u8, a]);
            }
        }
        ImageData::new(width, height, Format::Rgba8Srgb, pixels)
    }

    /// Largest difference of any channel between two RGBA8 buffers, and the
    /// mean absolute difference.
    fn error(a: &[u8], b: &[u8], channels: usize) -> (u8, f32) {
        let pairs = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
        let differences: Vec<u8> = pairs
            .flat_map(|(a, b)| (0..channels).map(move |channel| a[channel].abs_diff(b[channel])))
            .collect();
        let max = differences.iter().copied().max().unwrap_or(0);
        let mean =
            differences.iter().map(|&d| f32::from(d)).sum::<f32>() / differences.len() as f32;
        (max, mean)
    }

    #[test]
    fn color_round_trips_within_bounds() {
        let image = picture(64, 32, false);
        let compressed = block_compress(&image, TextureKind::Color).unwrap();
        assert_eq!(compressed.format, Format::Bc7Srgb);
        assert_eq!((compressed.width, compressed.height), (64, 32));
        assert_eq!(compressed.mips.len(), 7);
        let decoded = decode(compressed.format, &compressed.mips[0], 64, 32);
        let (max, mean) = error(&image.mips[0], &decoded, 4);
        assert!(max <= 16 && mean < 2.5, "max {max}, mean {mean}");
        // Opaque images come back fully opaque.
        assert!(decoded.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));

        // The small levels match the generated mip chain.
        let mut reference = image.clone();
        reference.generate_mips();
        for level in 1..compressed.mips.len() {
            let (width, height) = level_size(64, 32, level as u32);
            let decoded = decode(compressed.format, &compressed.mips[level], width, height);
            // Smaller levels pack more detail into each block (the blue wave
            // is near one cycle per two pixels at 16 x 8), so they lose more.
            let (max, mean) = error(&reference.mips[level], &decoded, 4);
            assert!(max <= 40 && mean < 8.0, "level {level}: max {max}, mean {mean}");
        }
    }

    #[test]
    fn alpha_is_kept_when_present() {
        let image = picture(32, 32, true);
        let compressed = block_compress(&image, TextureKind::Color).unwrap();
        let decoded = decode(compressed.format, &compressed.mips[0], 32, 32);
        let (max, mean) = error(&image.mips[0], &decoded, 4);
        assert!(max <= 24 && mean < 4.5, "max {max}, mean {mean}");
    }

    #[test]
    fn data_stays_linear_and_keeps_given_levels() {
        let mut image = picture(16, 16, false);
        image.format = Format::Rgba8Unorm;
        image.generate_mips();
        // Mark a given level so it can be recognized after the round trip.
        image.mips[1].fill(40);
        let compressed = block_compress(&image, TextureKind::Data).unwrap();
        assert_eq!(compressed.format, Format::Bc7Unorm);
        assert_eq!(compressed.mips.len(), 5);
        let decoded = decode(compressed.format, &compressed.mips[1], 8, 8);
        assert!(decoded.as_chunks::<4>().0.iter().all(|pixel| pixel[..3] == [40; 3]));
    }

    #[test]
    fn normals_round_trip_and_mips_are_renormalized() {
        // A bumpy surface: unit normals tilted by a sine pattern.
        let (width, height) = (32u32, 32u32);
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let tilt =
                    Vec3::new((x as f32 * 0.7).sin() * 0.6, (y as f32 * 0.4).cos() * 0.5, 1.0);
                let n = tilt.normalize() * 0.5 + Vec3::splat(0.5);
                pixels.extend([(n.x * 255.0) as u8, (n.y * 255.0) as u8, (n.z * 255.0) as u8, 255]);
            }
        }
        let image = ImageData::new(width, height, Format::Rgba8Unorm, pixels);
        let compressed = block_compress(&image, TextureKind::Normal).unwrap();
        assert_eq!(compressed.format, Format::Bc5Unorm);
        assert_eq!(compressed.mips.len(), 6);

        let decoded = decode(compressed.format, &compressed.mips[0], width, height);
        let (max, _) = error(&image.mips[0], &decoded, 2);
        assert!(max <= 10, "max {max}");
        // Rebuilding Z from X and Y gives back the original direction.
        let unpack = |value: u8| f32::from(value) / 255.0 * 2.0 - 1.0;
        for (original, stored) in
            image.mips[0].as_chunks::<4>().0.iter().zip(decoded.as_chunks::<4>().0)
        {
            let (x, y) = (unpack(stored[0]), unpack(stored[1]));
            let rebuilt = Vec3::new(x, y, (1.0 - x * x - y * y).max(0.0).sqrt());
            let expected = Vec3::new(unpack(original[0]), unpack(original[1]), unpack(original[2]));
            assert!(rebuilt.dot(expected.normalize()) > 0.995);
        }

        // The average of opposite tilts is straight up, at full length.
        let mut pixels = Vec::new();
        for y in 0..4u32 {
            for x in 0..4u32 {
                pixels.extend(if (x + y).is_multiple_of(2) {
                    [218, 128, 218, 255]
                } else {
                    [37, 128, 218, 255]
                });
            }
        }
        let checker = ImageData::new(4, 4, Format::Rgba8Unorm, pixels);
        let levels = normal_levels(&checker.mips[0], 4, 4);
        assert_eq!(levels.len(), 3);
        for pixel in levels[1].as_chunks::<4>().0 {
            assert!(pixel[0].abs_diff(128) <= 1 && pixel[1].abs_diff(128) <= 1, "{pixel:?}");
            assert!(pixel[2] >= 254, "{pixel:?}");
        }
    }

    #[test]
    fn small_levels_are_padded_to_whole_blocks() {
        let pixels = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let padded = pad_to_blocks(&pixels, 3, 1);
        assert_eq!(padded.len(), 4 * 4 * 4);
        // The last column repeats, and so does the only row.
        assert_eq!(padded[12..16], [9, 10, 11, 12]);
        assert_eq!(padded[16..32], padded[..16]);
        let whole = vec![0u8; 4 * 4 * 4];
        assert!(matches!(pad_to_blocks(&whole, 4, 4), Cow::Borrowed(_)));

        // A 1x1 level is one block that decodes to the pixel.
        let level = encode_level(&[90, 160, 30, 255], 1, 1, Format::Bc7Unorm, false);
        assert_eq!(level.len(), 16);
        let decoded = decode(Format::Bc7Unorm, &level, 1, 1);
        assert!(error(&[90, 160, 30, 255], &decoded, 4).0 <= 2, "{decoded:?}");
    }

    #[test]
    fn large_images_are_encoded_in_strips() {
        // More block rows than one strip holds, and not a whole number of strips.
        let image = picture(8, 4 * (STRIP_BLOCK_ROWS as u32 * 2 + 3), false);
        let compressed = block_compress(&image, TextureKind::Color).unwrap();
        let decoded = decode(compressed.format, &compressed.mips[0], image.width, image.height);
        let (max, mean) = error(&image.mips[0], &decoded, 4);
        assert!(max <= 16 && mean < 2.5, "max {max}, mean {mean}");
    }

    #[test]
    fn images_that_cannot_be_compressed_are_refused() {
        let odd = ImageData::new(6, 4, Format::Rgba8Unorm, vec![0; 6 * 4 * 4]);
        assert!(block_compress(&odd, TextureKind::Data).is_none());
        let float = ImageData::new(4, 4, Format::Rgba32Float, vec![0; 4 * 4 * 16]);
        assert!(block_compress(&float, TextureKind::Color).is_none());
        let truncated = ImageData::new(4, 4, Format::Rgba8Unorm, vec![0; 8]);
        assert!(block_compress(&truncated, TextureKind::Data).is_none());
        let mut broken_chain = ImageData::new(8, 8, Format::Rgba8Unorm, vec![0; 8 * 8 * 4]);
        broken_chain.mips.push(vec![0; 3]);
        assert!(block_compress(&broken_chain, TextureKind::Data).is_none());
    }
}
