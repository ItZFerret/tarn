//! Small image utilities for checking the renderer's output: cropping a
//! region for a closer look, measuring how far two captures differ,
//! averaging a region's color, and resizing a capture (for the docs).

use image::{Rgba, RgbaImage, imageops};

use crate::util::Result;

/// Dispatches `cargo xtask image <command> ...`.
pub(crate) fn run(args: &[String]) -> Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["crop", input, output, x, y, w, h, rest @ ..] => {
            let scale = rest.first().map_or(Ok(1), |s| s.parse())?;
            let image = image::open(input)?.to_rgba8();
            let region = imageops::crop_imm(&image, x.parse()?, y.parse()?, w.parse()?, h.parse()?);
            enlarge(&region.to_image(), scale).save(output)?;
            Ok(())
        }
        ["resize", input, output, width] => {
            // Lanczos, and RGB so that the result can also be a JPEG.
            let image = image::open(input)?.to_rgb8();
            let width: u32 = width.parse()?;
            let height = (u64::from(image.height()) * u64::from(width) / u64::from(image.width()))
                .max(1) as u32;
            imageops::resize(&image, width, height, imageops::FilterType::Lanczos3).save(output)?;
            Ok(())
        }
        ["compare", a, b, output, rest @ ..] => {
            let (a, b) = (image::open(a)?.to_rgba8(), image::open(b)?.to_rgba8());
            let (a, b, scale) = match rest {
                [x, y, w, h, rest @ ..] => {
                    let (x, y, w, h) = (x.parse()?, y.parse()?, w.parse()?, h.parse()?);
                    (
                        imageops::crop_imm(&a, x, y, w, h).to_image(),
                        imageops::crop_imm(&b, x, y, w, h).to_image(),
                        rest.first().map_or(Ok(1), |s| s.parse())?,
                    )
                }
                _ => (a, b, 1),
            };
            let (a, b) = (enlarge(&a, scale), enlarge(&b, scale));
            let mut canvas = RgbaImage::from_pixel(
                a.width() + b.width() + 8,
                a.height().max(b.height()),
                Rgba([255, 0, 255, 255]),
            );
            imageops::replace(&mut canvas, &a, 0, 0);
            imageops::replace(&mut canvas, &b, i64::from(a.width()) + 8, 0);
            canvas.save(output)?;
            Ok(())
        }
        ["mean", input, x, y, w, h] => {
            let image = image::open(input)?.to_rgba8();
            let region = imageops::crop_imm(&image, x.parse()?, y.parse()?, w.parse()?, h.parse()?)
                .to_image();
            let mut sum = [0.0f64; 3];
            for pixel in region.pixels() {
                for (total, value) in sum.iter_mut().zip(pixel.0) {
                    *total += f64::from(value);
                }
            }
            let count = f64::from(region.width() * region.height()).max(1.0);
            println!("{:.1} {:.1} {:.1}", sum[0] / count, sum[1] / count, sum[2] / count);
            Ok(())
        }
        ["diff", a, b, rest @ ..] => {
            let (a, b) = (image::open(a)?.to_rgba8(), image::open(b)?.to_rgba8());
            if a.dimensions() != b.dimensions() {
                return Err("the images have different sizes".into());
            }
            let mut sum = 0.0f64;
            let mut sum_squares = 0.0f64;
            let mut difference = RgbaImage::new(a.width(), a.height());
            for ((pa, pb), out) in a.pixels().zip(b.pixels()).zip(difference.pixels_mut()) {
                let mut pixel = [0, 0, 0, 255];
                for channel in 0..3 {
                    let delta = f64::from(pa[channel]) - f64::from(pb[channel]);
                    sum += delta.abs();
                    sum_squares += delta * delta;
                    pixel[channel] = (delta.abs() * 8.0).min(255.0) as u8;
                }
                *out = Rgba(pixel);
            }
            let count = f64::from(a.width() * a.height() * 3);
            println!(
                "mean absolute difference {:.3}/255, rms {:.3}/255",
                sum / count,
                (sum_squares / count).sqrt()
            );
            if let Some(output) = rest.first() {
                difference.save(output)?;
            }
            Ok(())
        }
        _ => Err("usage: cargo xtask image crop <in> <out> <x> <y> <w> <h> [scale]\n       \
                  cargo xtask image compare <a> <b> <out> [<x> <y> <w> <h> [scale]]\n       \
                  cargo xtask image diff <a> <b> [<out>]
                         cargo xtask image mean <in> <x> <y> <w> <h>"
            .into()),
    }
}

fn enlarge(image: &RgbaImage, scale: u32) -> RgbaImage {
    if scale <= 1 {
        return image.clone();
    }
    imageops::resize(
        image,
        image.width() * scale,
        image.height() * scale,
        imageops::FilterType::Nearest,
    )
}
