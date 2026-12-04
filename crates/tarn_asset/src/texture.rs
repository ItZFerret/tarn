//! Loading and combining texture images.

use std::path::Path;

use image::ImageReader;
use tarn_core::{Error, Result};
use tarn_rhi::Format;
use tarn_scene::ImageData;

use crate::asset_error;

/// Loads one image file as 8-bit RGBA.
///
/// PNG, JPEG, OpenEXR and Radiance HDR files are supported; the format is
/// detected from the file's contents. Pass `srgb = true` for color data (base
/// color, emissive), which gives [`Format::Rgba8Srgb`], and `false` for
/// everything else (normal, roughness, displacement), which gives
/// [`Format::Rgba8Unorm`]. The pixel values are the file's values either way.
///
/// Grayscale files are expanded to gray RGB, images without alpha get full
/// opacity, 16-bit files are reduced to 8 bits and floating-point files are
/// clamped to 0..1. The result has one mip level; the renderer (or
/// [`ImageData::generate_mips`]) builds the rest.
///
/// ```no_run
/// # fn main() -> tarn_core::Result<()> {
/// let path = std::path::Path::new("assets/polyhaven/snow_02/snow_02_diff_2k.jpg");
/// let albedo = tarn_asset::load_image(path, true)?;
/// assert_eq!(albedo.mips[0].len(), (albedo.width * albedo.height * 4) as usize);
/// # Ok(())
/// # }
/// ```
pub fn load_image(path: &Path, srgb: bool) -> Result<ImageData> {
    let reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|error| asset_error(path, format!("cannot read image: {error}")))?;
    let decoded = reader
        .decode()
        .map_err(|error| asset_error(path, format!("cannot decode image: {error}")))?;
    Ok(rgba8(decoded, srgb).0)
}

/// Decodes an encoded image held in memory. `source` names it in errors.
/// Also returns whether the image had an alpha channel of its own.
pub(crate) fn decode(bytes: &[u8], srgb: bool, source: &Path) -> Result<(ImageData, bool)> {
    let decoded = image::load_from_memory(bytes)
        .map_err(|error| asset_error(source, format!("cannot decode image: {error}")))?;
    Ok(rgba8(decoded, srgb))
}

/// Converts a decoded image to [`ImageData`] and reports whether it had alpha.
fn rgba8(decoded: image::DynamicImage, srgb: bool) -> (ImageData, bool) {
    let has_alpha = decoded.color().has_alpha();
    let pixels = decoded.into_rgba8();
    let format = if srgb { Format::Rgba8Srgb } else { Format::Rgba8Unorm };
    (ImageData::new(pixels.width(), pixels.height(), format, pixels.into_raw()), has_alpha)
}

/// Combines separate ambient-occlusion, roughness and metallic images into the
/// packed layout the renderer samples: R = occlusion, G = roughness,
/// B = metallic, in a linear [`Format::Rgba8Unorm`] image.
///
/// Each input is read from the channel it ends up in (R of `occlusion`, G of
/// `roughness`, B of `metallic`). A grayscale image has the same value in all
/// three, so separate grayscale maps work, and so does passing one glTF
/// metallic-roughness image for both `roughness` and `metallic`.
///
/// A missing input is filled with 1.0, the neutral value: occlusion of 1.0
/// means unoccluded, and roughness and metallic textures are multiplied by the
/// material's factors, so a material without a metallic map keeps
/// `metallic` as its only control. Inputs of different sizes are resampled to
/// the largest.
///
/// Fails if all three inputs are `None` or an input is not 8-bit RGBA.
///
/// ```
/// use tarn_rhi::Format;
/// use tarn_scene::ImageData;
///
/// let roughness = ImageData::solid([200, 200, 200, 255], Format::Rgba8Unorm);
/// let packed = tarn_asset::pack_orm(None, Some(&roughness), None)?;
/// assert_eq!(packed.mips[0], [255, 200, 255, 255]);
/// # Ok::<(), tarn_core::Error>(())
/// ```
pub fn pack_orm(
    occlusion: Option<&ImageData>,
    roughness: Option<&ImageData>,
    metallic: Option<&ImageData>,
) -> Result<ImageData> {
    let inputs = [occlusion, roughness, metallic];
    for image in inputs.into_iter().flatten() {
        check_rgba8(image, "pack_orm")?;
    }
    let size = inputs.into_iter().flatten().fold(None, |size: Option<(u32, u32)>, image| {
        let (width, height) = size.unwrap_or((0, 0));
        Some((width.max(image.width), height.max(image.height)))
    });
    let Some((width, height)) = size else {
        return Err(Error::Asset("pack_orm: no images were given".to_owned()));
    };

    let mut pixels = vec![255u8; width as usize * height as usize * 4];
    for (channel, image) in inputs.into_iter().enumerate() {
        if let Some(image) = image {
            copy_channel(image, channel, &mut pixels, channel, (width, height));
        }
    }
    Ok(ImageData::new(width, height, Format::Rgba8Unorm, pixels))
}

/// Writes an opacity map into the alpha channel of a color image.
///
/// Poly Haven ships foliage opacity as a separate grayscale `alpha` map next
/// to a JPEG diffuse map that cannot hold one; this joins the two so that
/// [`alpha_cutoff`](tarn_scene::Material::alpha_cutoff) has something to test.
/// The opacity is read from the red channel of `alpha` and resampled if the
/// sizes differ. Any extra mip levels of `color` are dropped, because they no
/// longer match.
///
/// Fails if either image is not 8-bit RGBA.
///
/// ```
/// use tarn_rhi::Format;
/// use tarn_scene::ImageData;
///
/// let mut leaf = ImageData::solid([40, 120, 30, 255], Format::Rgba8Srgb);
/// let hole = ImageData::solid([0, 0, 0, 255], Format::Rgba8Unorm);
/// tarn_asset::apply_alpha(&mut leaf, &hole)?;
/// assert_eq!(leaf.mips[0], [40, 120, 30, 0]);
/// # Ok::<(), tarn_core::Error>(())
/// ```
pub fn apply_alpha(color: &mut ImageData, alpha: &ImageData) -> Result<()> {
    check_rgba8(color, "apply_alpha")?;
    check_rgba8(alpha, "apply_alpha")?;
    color.mips.truncate(1);
    let size = (color.width, color.height);
    copy_channel(alpha, 0, &mut color.mips[0], 3, size);
    Ok(())
}

/// Checks that `image` is 8-bit RGBA with a complete first mip level, which is
/// what the pixel loops here index into.
fn check_rgba8(image: &ImageData, operation: &str) -> Result<()> {
    let rgba8 = matches!(image.format, Format::Rgba8Unorm | Format::Rgba8Srgb);
    let expected = image.width as usize * image.height as usize * 4;
    let complete = image.mips.first().is_some_and(|pixels| pixels.len() == expected);
    if rgba8 && complete && expected > 0 {
        Ok(())
    } else {
        Err(Error::Asset(format!(
            "{operation}: expected a non-empty 8-bit RGBA image, got {}x{} {:?}",
            image.width, image.height, image.format
        )))
    }
}

/// Copies channel `from` of `source` into channel `to` of the RGBA8 pixel
/// buffer `target`, which is `size` pixels large. A source of another size is
/// resampled bilinearly.
fn copy_channel(source: &ImageData, from: usize, target: &mut [u8], to: usize, size: (u32, u32)) {
    let texels = &source.mips[0];
    let (width, height) = (size.0 as usize, size.1 as usize);
    let (source_width, source_height) = (source.width as usize, source.height as usize);
    if (source_width, source_height) == (width, height) {
        let pixels = target.as_chunks_mut::<4>().0.iter_mut();
        for (target, source) in pixels.zip(texels.as_chunks::<4>().0) {
            target[to] = source[from];
        }
        return;
    }

    let texel = |x: usize, y: usize| f32::from(texels[(y * source_width + x) * 4 + from]);
    // Maps a target pixel center to the two source texels around it and the
    // weight of the second.
    let taps = |index: usize, target_size: usize, source_size: usize| {
        let position = (index as f32 + 0.5) * source_size as f32 / target_size as f32 - 0.5;
        let low = position.floor().clamp(0.0, (source_size - 1) as f32);
        let high = (low + 1.0).min((source_size - 1) as f32);
        (low as usize, high as usize, (position - low).clamp(0.0, 1.0))
    };
    for (row, pixels) in target.chunks_exact_mut(width * 4).enumerate() {
        let (y0, y1, wy) = taps(row, height, source_height);
        for (column, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x0, x1, wx) = taps(column, width, source_width);
            let top = texel(x0, y0) + (texel(x1, y0) - texel(x0, y0)) * wx;
            let bottom = texel(x0, y1) + (texel(x1, y1) - texel(x0, y1)) * wx;
            pixel[to] = (top + (bottom - top) * wy + 0.5) as u8;
        }
    }
}

/// Builds the mip chain of a cut-out texture (foliage) so that the same
/// fraction of each level passes the alpha test as of the full image.
///
/// Ordinary mip levels average opacity, so a twig that covers a quarter of
/// its texture ends up a quarter opaque everywhere, fails the alpha test and
/// disappears: trees thin out and vanish with distance. Here the opacity of
/// each smaller level is scaled up until as many of its pixels are at least
/// `cutoff` (0..1) opaque as in the largest level.
///
/// ```
/// use tarn_rhi::Format;
/// use tarn_scene::ImageData;
///
/// // A fine checkerboard of opaque and clear pixels.
/// let mut leaf = ImageData::checker(64, 32, [0, 90, 0, 255], [0, 90, 0, 0]);
/// tarn_asset::preserve_alpha_coverage(&mut leaf, 0.5);
/// // Averaging alone would leave every pixel of the small levels half
/// // opaque; half of them still pass the test instead.
/// let last = &leaf.mips[3];
/// let passing = last.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] >= 128).count();
/// assert!(passing * 4 >= last.len() / 4);
/// ```
pub fn preserve_alpha_coverage(image: &mut ImageData, cutoff: f32) {
    if !matches!(image.format, Format::Rgba8Unorm | Format::Rgba8Srgb) {
        return;
    }
    image.generate_mips();
    let threshold = (cutoff.clamp(0.0, 1.0) * 255.0).ceil().max(1.0);
    let coverage = |pixels: &[u8], scale: f32| {
        let passing = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| f32::from(pixel[3]) * scale >= threshold)
            .count();
        passing as f32 / (pixels.len() / 4).max(1) as f32
    };
    let target = coverage(&image.mips[0], 1.0);
    for level in image.mips.iter_mut().skip(1) {
        // Coverage grows with the scale; find the scale that restores it.
        let (mut low, mut high) = (1.0f32, 16.0f32);
        for _ in 0..12 {
            let middle = 0.5 * (low + high);
            if coverage(level, middle) < target { low = middle } else { high = middle }
        }
        let scale = 0.5 * (low + high);
        for pixel in level.as_chunks_mut::<4>().0 {
            pixel[3] = (f32::from(pixel[3]) * scale).min(255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    fn gray(width: u32, height: u32, values: &[u8]) -> ImageData {
        let pixels = values.iter().flat_map(|&value| [value, value, value, 255]).collect();
        ImageData::new(width, height, Format::Rgba8Unorm, pixels)
    }

    /// One channel of every pixel of an image.
    fn channel(image: &ImageData, channel: usize) -> Vec<u8> {
        image.mips[0].as_chunks::<4>().0.iter().map(|pixel| pixel[channel]).collect()
    }

    #[test]
    fn pack_orm_takes_each_map_from_its_own_channel() {
        let occlusion = gray(2, 1, &[10, 20]);
        let roughness = gray(2, 1, &[30, 40]);
        let metallic = gray(2, 1, &[50, 60]);
        let packed = pack_orm(Some(&occlusion), Some(&roughness), Some(&metallic)).unwrap();
        assert_eq!((packed.width, packed.height, packed.format), (2, 1, Format::Rgba8Unorm));
        assert_eq!(packed.mips, [vec![10, 30, 50, 255, 20, 40, 60, 255]]);
    }

    #[test]
    fn pack_orm_fills_missing_maps_with_one() {
        let roughness = gray(1, 1, &[77]);
        let packed = pack_orm(None, Some(&roughness), None).unwrap();
        assert_eq!(packed.mips[0], [255, 77, 255, 255]);
        let occlusion = gray(1, 1, &[9]);
        assert_eq!(pack_orm(Some(&occlusion), None, None).unwrap().mips[0], [9, 255, 255, 255]);
    }

    #[test]
    fn pack_orm_reads_a_gltf_metallic_roughness_image() {
        // glTF packs roughness in G and metallic in B; R is unrelated data here.
        let metal_rough = ImageData::new(1, 1, Format::Rgba8Unorm, vec![1, 120, 240, 255]);
        let packed = pack_orm(None, Some(&metal_rough), Some(&metal_rough)).unwrap();
        assert_eq!(packed.mips[0], [255, 120, 240, 255]);
    }

    #[test]
    fn pack_orm_resamples_smaller_maps() {
        let occlusion = gray(1, 1, &[100]);
        let roughness = gray(2, 2, &[0, 50, 100, 150]);
        let packed = pack_orm(Some(&occlusion), Some(&roughness), None).unwrap();
        assert_eq!((packed.width, packed.height), (2, 2));
        assert_eq!(channel(&packed, 0), [100; 4]);
        assert_eq!(channel(&packed, 1), [0, 50, 100, 150]);

        // Upsampling a 2x1 ramp to 4x1 interpolates between the two texels.
        let ramp = gray(2, 1, &[0, 200]);
        let wide = gray(4, 1, &[0; 4]);
        let packed = pack_orm(Some(&ramp), Some(&wide), None).unwrap();
        assert_eq!(channel(&packed, 0), [0, 50, 150, 200]);
    }

    #[test]
    fn pack_orm_rejects_bad_input() {
        assert!(matches!(pack_orm(None, None, None), Err(Error::Asset(_))));
        let float = ImageData::new(1, 1, Format::Rgba32Float, vec![0; 16]);
        assert!(matches!(pack_orm(Some(&float), None, None), Err(Error::Asset(_))));
        let truncated = ImageData::new(2, 2, Format::Rgba8Unorm, vec![0; 4]);
        assert!(matches!(pack_orm(None, Some(&truncated), None), Err(Error::Asset(_))));
        let empty = ImageData::new(0, 0, Format::Rgba8Unorm, Vec::new());
        assert!(matches!(pack_orm(None, None, Some(&empty)), Err(Error::Asset(_))));
    }

    #[test]
    fn apply_alpha_writes_opacity_and_drops_stale_mips() {
        let mut color = ImageData::new(2, 1, Format::Rgba8Srgb, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        color.generate_mips();
        assert_eq!(color.mips.len(), 2);
        apply_alpha(&mut color, &gray(2, 1, &[0, 200])).unwrap();
        assert_eq!(color.mips, [vec![1, 2, 3, 0, 4, 5, 6, 200]]);
        assert_eq!(color.format, Format::Rgba8Srgb);

        let float = ImageData::new(1, 1, Format::Rgba32Float, vec![0; 16]);
        assert!(apply_alpha(&mut color, &float).is_err());
    }

    #[test]
    fn load_image_decodes_png_and_jpeg_in_either_color_space() {
        let dir = TempDir::new("load-image");
        let rgb =
            image::RgbImage::from_fn(3, 2, |x, y| image::Rgb([x as u8 * 100, y as u8 * 200, 7]));
        rgb.save(dir.path("color.png")).unwrap();
        let color = load_image(&dir.path("color.png"), true).unwrap();
        assert_eq!((color.width, color.height, color.format), (3, 2, Format::Rgba8Srgb));
        assert_eq!(color.mips.len(), 1);
        assert_eq!(color.mips[0][..8], [0, 0, 7, 255, 100, 0, 7, 255]);
        assert_eq!(color.mips[0][12..16], [0, 200, 7, 255]);

        // The same file as data: same bytes, linear format.
        let data = load_image(&dir.path("color.png"), false).unwrap();
        assert_eq!(data.format, Format::Rgba8Unorm);
        assert_eq!(data.mips, color.mips);

        // 16-bit grayscale becomes gray RGBA8.
        let deep =
            image::ImageBuffer::<image::Luma<u16>, _>::from_pixel(1, 1, image::Luma([0x8000]));
        deep.save(dir.path("height.png")).unwrap();
        assert_eq!(
            load_image(&dir.path("height.png"), false).unwrap().mips[0],
            [128, 128, 128, 255]
        );

        // JPEG is lossy, so only check that a flat color survives roughly. The
        // format is detected from the contents, not the (wrong) extension.
        let flat = image::RgbImage::from_pixel(8, 8, image::Rgb([200, 100, 50]));
        flat.save_with_format(dir.path("flat.png.bin"), image::ImageFormat::Jpeg).unwrap();
        let jpeg = load_image(&dir.path("flat.png.bin"), true).unwrap();
        assert_eq!((jpeg.width, jpeg.height), (8, 8));
        for (channel, expected) in [200i32, 100, 50, 255].into_iter().enumerate() {
            assert!((i32::from(jpeg.mips[0][channel]) - expected).abs() <= 4, "channel {channel}");
        }
    }

    #[test]
    fn load_image_clamps_floating_point_files() {
        let dir = TempDir::new("load-image-float");
        let bright = image::Rgb32FImage::from_pixel(2, 2, image::Rgb([0.5, 4.0, 0.0]));
        for file in ["bright.exr", "bright.hdr"] {
            bright.save(dir.path(file)).unwrap();
            let loaded = load_image(&dir.path(file), false).unwrap();
            assert_eq!((loaded.width, loaded.height, loaded.format), (2, 2, Format::Rgba8Unorm));
            let [red, green, blue, alpha] = loaded.mips[0][..4] else {
                panic!("expected four channels");
            };
            assert!((127..=128).contains(&red), "{file}: half stays half, got {red}");
            assert_eq!((green, blue, alpha), (255, 0, 255), "{file}: values above one clamp");
        }
    }

    #[test]
    fn load_image_reports_the_file_on_failure() {
        let dir = TempDir::new("load-image-errors");
        let missing = load_image(&dir.path("missing.png"), true).unwrap_err().to_string();
        assert!(missing.contains("missing.png"), "{missing}");

        std::fs::write(dir.path("garbage.png"), b"this is not an image").unwrap();
        let garbage = load_image(&dir.path("garbage.png"), true).unwrap_err();
        assert!(matches!(garbage, Error::Asset(_)));
        assert!(garbage.to_string().contains("garbage.png"), "{garbage}");
    }
}
