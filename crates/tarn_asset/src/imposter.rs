//! Imposters: flat stand-ins for models that are far away.
//!
//! Past a few hundred meters a tree is a handful of pixels, and no thinned
//! version of its half a million triangles looks as much like it as a picture
//! does. [`bake_imposter`] takes those pictures: it draws the model from three
//! sides and from above into one texture (colors and opacity) and a matching
//! normal map, and builds a mesh of flat cards that show them, crossed
//! through the model's vertical axis, plus one lying flat for the view from
//! above. Because the normal map holds the model's real surface directions,
//! the cards are lit like the model itself.
//!
//! The pictures are drawn on the CPU, by a small rasterizer in this file, so
//! baking needs no graphics device and can run while loading.

use std::f32::consts::PI;

use glam::{Vec2, Vec3};
use tarn_rhi::Format;
use tarn_scene::{ImageData, MeshData, Vertex};

use crate::texture::preserve_alpha_coverage;

/// The opacity below which an imposter's pixels are cut out: use it as the
/// alpha cutoff of the material that shows [`Imposter::base_color`].
pub const IMPOSTER_ALPHA_CUTOFF: f32 = 0.5;

/// How many side views are taken, evenly spread over half a turn (the other
/// half shows the same cards from behind).
const SIDE_VIEWS: usize = 3;
/// Each pixel of a picture is the average of this many samples per axis.
const SAMPLES: usize = 3;
/// The cards are this much larger than the model, which leaves an empty
/// border in each picture so that neighbors do not bleed into each other.
const MARGIN: f32 = 1.05;
/// Opacity is the covered fraction of a pixel times this. Above one, thin
/// foliage is pictured a little fuller than it is, which is how a tree reads
/// from far away (the eye does not resolve the gaps between twigs).
const FILL: f32 = 1.6;
/// Height of the flat card, as a fraction of the model's height.
const DISC_HEIGHT: f32 = 0.3;

/// One piece of the model to picture: geometry and how its surface looks.
#[derive(Clone, Copy, Debug)]
pub struct ImposterSource<'a> {
    /// The geometry, in the model's space.
    pub mesh: &'a MeshData,
    /// Base color (linear RGB) and opacity, multiplied with the texture.
    pub base_color: [f32; 4],
    /// Base color texture with opacity in alpha (8-bit RGBA), if any.
    pub texture: Option<&'a ImageData>,
    /// Pixels less opaque than this are holes. `None` means opaque.
    pub alpha_cutoff: Option<f32>,
    /// How many times the texture repeats across the mesh's UV range.
    pub uv_scale: f32,
}

/// A baked imposter: see [`bake_imposter`].
#[derive(Clone, Debug)]
pub struct Imposter {
    /// The cards. Each is present twice, facing either way, so draw them
    /// single-sided.
    pub mesh: MeshData,
    /// The pictures: color (sRGB) with opacity in alpha, to be cut out at
    /// [`IMPOSTER_ALPHA_CUTOFF`]. Has a full mip chain.
    pub base_color: ImageData,
    /// Tangent-space normal map matching [`base_color`](Self::base_color).
    pub normal: ImageData,
}

/// One picture: where the camera stands and which part of the texture it
/// fills.
struct View {
    /// To the camera's right, up, and from the model toward the camera.
    right: Vec3,
    up: Vec3,
    toward: Vec3,
    /// The point at the center of the picture.
    origin: Vec3,
    /// Half the pictured width and height in meters.
    half: Vec2,
    /// The picture's place in the texture: x, y, width, height in pixels.
    rect: [usize; 4],
}

/// The texture being drawn, in linear color.
struct Atlas {
    width: usize,
    color: Vec<Vec3>,
    normal: Vec<Vec3>,
    /// Covered fraction of each pixel.
    coverage: Vec<f32>,
}

/// Decodes one 8-bit sRGB channel value to linear.
fn srgb_to_linear(value: u8) -> f32 {
    let encoded = f32::from(value) / 255.0;
    if encoded <= 0.04045 { encoded / 12.92 } else { ((encoded + 0.055) / 1.055).powf(2.4) }
}

/// Encodes a linear channel value as 8-bit sRGB.
fn linear_to_srgb(linear: f32) -> u8 {
    let linear = linear.clamp(0.0, 1.0);
    let encoded =
        if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0 + 0.5) as u8
}

/// The nearest texel of mip `level` of `image` at `uv` (repeating), as
/// linear color and opacity.
fn texel(image: &ImageData, uv: Vec2, level: usize) -> [f32; 4] {
    let level = level.min(image.mips.len() - 1);
    let width = (image.width as usize >> level).max(1);
    let height = (image.height as usize >> level).max(1);
    let x = ((uv.x.rem_euclid(1.0) * width as f32) as usize).min(width - 1);
    let y = ((uv.y.rem_euclid(1.0) * height as f32) as usize).min(height - 1);
    let pixel = &image.mips[level][(y * width + x) * 4..][..4];
    let channel = |value: u8| match image.format {
        Format::Rgba8Srgb => srgb_to_linear(value),
        _ => f32::from(value) / 255.0,
    };
    [channel(pixel[0]), channel(pixel[1]), channel(pixel[2]), f32::from(pixel[3]) / 255.0]
}

/// Twice the signed area of the triangle `a`, `b`, `c`.
fn edge(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b - a).perp_dot(c - a)
}

impl Atlas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            color: vec![Vec3::ZERO; width * height],
            normal: vec![Vec3::Z; width * height],
            coverage: vec![0.0; width * height],
        }
    }

    /// Draws `sources` as seen in `view` into the view's part of the texture.
    fn draw(&mut self, sources: &[ImposterSource<'_>], view: &View) {
        let [left, top, tile_width, tile_height] = view.rect;
        let (width, height) = (tile_width * SAMPLES, tile_height * SAMPLES);
        let mut depth = vec![f32::NEG_INFINITY; width * height];
        let mut color = vec![Vec3::ZERO; width * height];
        let mut normal = vec![Vec3::ZERO; width * height];

        let to_screen = |position: Vec3| {
            let offset = position - view.origin;
            Vec2::new(
                (offset.dot(view.right) / view.half.x * 0.5 + 0.5) * width as f32,
                (0.5 - offset.dot(view.up) / view.half.y * 0.5) * height as f32,
            )
        };
        for source in sources {
            let texture = source.texture.filter(|image| {
                matches!(image.format, Format::Rgba8Srgb | Format::Rgba8Unorm)
                    && !image.mips.is_empty()
            });
            let cutoff = source.alpha_cutoff.unwrap_or(0.0);
            let tint = Vec3::from_slice(&source.base_color[..3]);
            for triangle in source.mesh.indices.as_chunks::<3>().0 {
                let corners: [&Vertex; 3] =
                    [0, 1, 2].map(|corner| &source.mesh.vertices[triangle[corner] as usize]);
                let screen = corners.map(|vertex| to_screen(Vec3::from(vertex.position)));
                let area = edge(screen[0], screen[1], screen[2]);
                if area.abs() < 1e-8 {
                    continue;
                }
                let low = screen[0].min(screen[1]).min(screen[2]).floor().max(Vec2::ZERO);
                let high = screen[0].max(screen[1]).max(screen[2]).ceil();
                let (x0, y0) = (low.x as usize, low.y as usize);
                let (x1, y1) = ((high.x as usize).min(width), (high.y as usize).min(height));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let uvs = corners.map(|vertex| Vec2::from(vertex.uv) * source.uv_scale);
                // The mip level whose texels are about the size of a sample.
                let level = texture.map_or(0, |image| {
                    let texels = edge(uvs[0], uvs[1], uvs[2]).abs()
                        * image.width as f32
                        * image.height as f32;
                    (0.5 * (texels / area.abs()).max(1.0).log2()) as usize
                });
                let depths = corners.map(|vertex| Vec3::from(vertex.position).dot(view.toward));
                let normals = corners.map(|vertex| Vec3::from(vertex.normal));
                for y in y0..y1 {
                    for x in x0..x1 {
                        let center = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let a = edge(screen[1], screen[2], center) / area;
                        let b = edge(screen[2], screen[0], center) / area;
                        let c = 1.0 - a - b;
                        if a < 0.0 || b < 0.0 || c < 0.0 {
                            continue;
                        }
                        let index = y * width + x;
                        let distance = a * depths[0] + b * depths[1] + c * depths[2];
                        if distance <= depth[index] {
                            continue;
                        }
                        let mut surface = [tint.x, tint.y, tint.z, source.base_color[3]];
                        if let Some(image) = texture {
                            let sampled = texel(image, a * uvs[0] + b * uvs[1] + c * uvs[2], level);
                            for (value, sampled) in surface.iter_mut().zip(sampled) {
                                *value *= sampled;
                            }
                        }
                        if surface[3] < cutoff {
                            continue;
                        }
                        // The surface direction in the picture's own frame,
                        // turned to face the camera (foliage has two sides).
                        let world = (a * normals[0] + b * normals[1] + c * normals[2])
                            .normalize_or(view.toward);
                        let mut local = Vec3::new(
                            world.dot(view.right),
                            world.dot(view.up),
                            world.dot(view.toward),
                        );
                        if local.z < 0.0 {
                            local = -local;
                        }
                        depth[index] = distance;
                        color[index] = Vec3::new(surface[0], surface[1], surface[2]);
                        normal[index] = local;
                    }
                }
            }
        }

        // Average the samples of each pixel.
        for y in 0..tile_height {
            for x in 0..tile_width {
                let (mut covered, mut sum, mut direction) = (0.0f32, Vec3::ZERO, Vec3::ZERO);
                for sample_y in 0..SAMPLES {
                    let row = (y * SAMPLES + sample_y) * width + x * SAMPLES;
                    for index in row..row + SAMPLES {
                        if depth[index] > f32::NEG_INFINITY {
                            covered += 1.0;
                            sum += color[index];
                            direction += normal[index];
                        }
                    }
                }
                if covered > 0.0 {
                    let pixel = (top + y) * self.width + left + x;
                    self.color[pixel] = sum / covered;
                    self.normal[pixel] = direction.normalize_or(Vec3::Z);
                    self.coverage[pixel] = covered / (SAMPLES * SAMPLES) as f32;
                }
            }
        }
    }
}

/// Adds the card that shows `view`'s picture to `mesh`: a rectangle facing
/// the view's camera and, if `both_sides`, a second one facing away, which
/// shows the same picture mirrored.
fn add_card(mesh: &mut MeshData, view: &View, atlas: (usize, usize), both_sides: bool) {
    let [x, y, width, height] = view.rect;
    let (u0, u1) = (x as f32 / atlas.0 as f32, (x + width) as f32 / atlas.0 as f32);
    let (v0, v1) = (y as f32 / atlas.1 as f32, (y + height) as f32 / atlas.1 as f32);
    let across = view.right * view.half.x;
    let along = view.up * view.half.y;
    let corners = [
        (view.origin - across - along, [u0, v1]),
        (view.origin + across - along, [u1, v1]),
        (view.origin + across + along, [u1, v0]),
        (view.origin - across + along, [u0, v0]),
    ];
    // The tangent follows the picture's horizontal axis on both faces; the
    // sign in `w` keeps "up" in the normal map pointing up on the back face,
    // whose normal is reversed.
    let faces = [(view.toward, 1.0, [0, 1, 2, 0, 2, 3]), (-view.toward, -1.0, [0, 2, 1, 0, 3, 2])];
    for (normal, sign, order) in faces.into_iter().take(if both_sides { 2 } else { 1 }) {
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(corners.iter().map(|&(position, uv)| Vertex {
            position: position.to_array(),
            normal: normal.to_array(),
            tangent: [view.right.x, view.right.y, view.right.z, sign],
            uv,
        }));
        mesh.indices.extend(order.iter().map(|corner| base + corner));
    }
}

/// Makes an imposter of a model: pictures of it from three sides and from
/// above, and the mesh of flat cards that shows them. Drawn instead of the
/// model once it is far away, the cards cost a handful of triangles and look
/// solid from every direction.
///
/// `sources` are the model's pieces, in one common space with Y up; the
/// imposter's mesh is in the same space, so it can replace the model in
/// place. Each side picture is `tile` pixels wide and twice as tall, the top
/// picture `tile` square, and the whole texture `4 * tile` by `2 * tile`.
/// Returns `None` if there is no geometry.
///
/// ```
/// use tarn_asset::{ImposterSource, bake_imposter};
/// use tarn_scene::MeshData;
///
/// let ball = MeshData::sphere(1.0, 24);
/// let source = ImposterSource {
///     mesh: &ball,
///     base_color: [0.8, 0.1, 0.1, 1.0],
///     texture: None,
///     alpha_cutoff: None,
///     uv_scale: 1.0,
/// };
/// let imposter = bake_imposter(&[source], 32).unwrap();
/// assert_eq!((imposter.base_color.width, imposter.base_color.height), (128, 64));
/// // Three upright cards with two faces each, and one lying flat.
/// assert_eq!(imposter.mesh.triangle_count(), 14);
/// ```
pub fn bake_imposter(sources: &[ImposterSource<'_>], tile: u32) -> Option<Imposter> {
    let tile = tile.clamp(8, 1024) as usize;
    let positions =
        || sources.iter().flat_map(|source| &source.mesh.vertices).map(|v| Vec3::from(v.position));
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for position in positions() {
        (min, max) = (min.min(position), max.max(position));
    }
    if min.x > max.x {
        return None;
    }
    let center = (min + max) * 0.5;
    let radius =
        positions().map(|p| Vec2::new(p.x - center.x, p.z - center.z).length()).fold(0.0, f32::max)
            * MARGIN;
    let half_height = (max.y - min.y) * 0.5 * MARGIN;
    if radius <= 0.0 || half_height <= 0.0 {
        return None;
    }

    let (width, height) = (4 * tile, 2 * tile);
    let mut atlas = Atlas::new(width, height);
    let mut mesh = MeshData::default();
    for side in 0..SIDE_VIEWS {
        let angle = side as f32 * PI / SIDE_VIEWS as f32;
        let toward = Vec3::new(angle.sin(), 0.0, angle.cos());
        let view = View {
            right: Vec3::Y.cross(toward),
            up: Vec3::Y,
            toward,
            origin: center,
            half: Vec2::new(radius, half_height),
            rect: [side * tile, 0, tile, 2 * tile],
        };
        atlas.draw(sources, &view);
        add_card(&mut mesh, &view, (width, height), true);
    }
    let above = View {
        right: Vec3::X,
        up: Vec3::NEG_Z,
        toward: Vec3::Y,
        origin: Vec3::new(center.x, min.y + DISC_HEIGHT * (max.y - min.y), center.z),
        half: Vec2::splat(radius),
        rect: [SIDE_VIEWS * tile, 0, tile, tile],
    };
    atlas.draw(sources, &above);
    add_card(&mut mesh, &above, (width, height), false);

    // Empty pixels take the average color, so that the smaller mip levels,
    // which mix them with their neighbors, do not darken the edges.
    let covered: f32 = atlas.coverage.iter().sum();
    let average = atlas
        .color
        .iter()
        .zip(&atlas.coverage)
        .map(|(color, weight)| *color * *weight)
        .sum::<Vec3>()
        / covered.max(1e-6);
    let mut colors = Vec::with_capacity(width * height * 4);
    let mut normals = Vec::with_capacity(width * height * 4);
    for ((color, normal), coverage) in atlas.color.iter().zip(&atlas.normal).zip(&atlas.coverage) {
        let color = if *coverage > 0.0 { *color } else { average };
        colors.extend([
            linear_to_srgb(color.x),
            linear_to_srgb(color.y),
            linear_to_srgb(color.z),
            ((coverage * FILL).min(1.0) * 255.0 + 0.5) as u8,
        ]);
        let encoded = (*normal * 0.5 + 0.5) * 255.0 + 0.5;
        normals.extend([encoded.x as u8, encoded.y as u8, encoded.z as u8, 255]);
    }
    let (width, height) = (width as u32, height as u32);
    let mut base_color = ImageData::new(width, height, Format::Rgba8Srgb, colors);
    preserve_alpha_coverage(&mut base_color, IMPOSTER_ALPHA_CUTOFF);
    let normal = ImageData::new(width, height, Format::Rgba8Unorm, normals);
    Some(Imposter { mesh, base_color, normal })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(image: &ImageData, x: u32, y: u32) -> [u8; 4] {
        let index = ((y * image.width + x) * 4) as usize;
        image.mips[0][index..index + 4].try_into().unwrap()
    }

    #[test]
    fn a_ball_is_pictured_from_every_side() {
        let ball = MeshData::sphere(1.0, 48);
        let source = ImposterSource {
            mesh: &ball,
            base_color: [1.0, 0.0, 0.0, 1.0],
            texture: None,
            alpha_cutoff: None,
            uv_scale: 1.0,
        };
        let imposter = bake_imposter(&[source], 64).unwrap();
        assert_eq!(imposter.base_color.mips.len(), 9);
        // The middle of each picture is solid red and faces the camera; its
        // corners are empty.
        for (x, y) in [(32, 64), (96, 64), (160, 64), (224, 32)] {
            assert_eq!(pixel(&imposter.base_color, x, y), [255, 0, 0, 255], "at {x},{y}");
            let normal = pixel(&imposter.normal, x, y);
            assert!(normal[2] > 250 && normal[0].abs_diff(128) < 6 && normal[1].abs_diff(128) < 6);
        }
        assert_eq!(pixel(&imposter.base_color, 1, 1)[3], 0);
        assert_eq!(pixel(&imposter.base_color, 255, 127)[3], 0);
        // Toward the top of a side picture the ball's surface faces up.
        let upper = pixel(&imposter.normal, 32, 64 - 45);
        assert!(upper[1] > 190, "{upper:?}");
        // To the right of the middle it faces right.
        let right = pixel(&imposter.normal, 32 + 24, 64);
        assert!(right[0] > 190, "{right:?}");
    }

    #[test]
    fn cards_face_their_cameras() {
        let ball = MeshData::sphere(2.0, 16);
        let source = ImposterSource {
            mesh: &ball,
            base_color: [1.0; 4],
            texture: None,
            alpha_cutoff: None,
            uv_scale: 1.0,
        };
        let mesh = bake_imposter(&[source], 16).unwrap().mesh;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| &mesh.vertices[triangle[i] as usize]);
            let [pa, pb, pc] = [a, b, c].map(|vertex| Vec3::from(vertex.position));
            let facing = (pb - pa).cross(pc - pa).normalize();
            assert!(facing.dot(Vec3::from(a.normal)) > 0.99, "winding matches the normal");
            // The bitangent the renderer derives points up the picture.
            let tangent = Vec3::from_slice(&a.tangent[..3]);
            let bitangent = Vec3::from(a.normal).cross(tangent) * a.tangent[3];
            let up = if a.normal[1] > 0.5 { Vec3::NEG_Z } else { Vec3::Y };
            assert!(bitangent.dot(up) > 0.99);
        }
        // The cards span the ball plus a margin.
        let (min, max) = mesh.bounds();
        assert!((max.y - min.y) > 4.0 && (max.y - min.y) < 4.5);
    }

    #[test]
    fn nothing_gives_no_imposter() {
        assert!(bake_imposter(&[], 32).is_none());
    }
}
