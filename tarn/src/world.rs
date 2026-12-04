//! Building blocks for natural worlds: turning a generated
//! [`Terrain`] and a folder of scanned ground
//! textures into a [`Landscape`] the renderer can draw.
//!
//! ```no_run
//! use tarn::prelude::*;
//! use tarn::terrain::TerrainDesc;
//! use tarn::world;
//!
//! # fn main() -> tarn::Result<()> {
//! # let (mut device, mut renderer): (Device, Renderer) = unimplemented!();
//! let terrain = world::cached_terrain(&TerrainDesc::default(), "assets/cache".as_ref())?;
//! let layers = world::standard_ground(&mut device, &mut renderer, "assets/polyhaven".as_ref())?;
//! let landscape = world::landscape_from_terrain(&terrain, layers);
//! renderer.set_landscape(&mut device, &landscape)?;
//! # Ok(())
//! # }
//! ```

use std::path::{Path, PathBuf};
use std::time::Instant;

use tarn_asset::{CacheKey, TextureKind, TextureOptions};
use tarn_core::math::*;
use tarn_core::{Error, Result};
use tarn_render::Renderer;
use tarn_rhi::Device;
use tarn_scene::*;
use tarn_terrain::{Terrain, TerrainDesc};
use tracing::{info, warn};

/// Altitude in meters above which [`landscape_from_terrain`] stops growing
/// forest and thins grass out into stones.
pub const TREE_LINE: f32 = 520.0;

/// Generates a terrain, or loads it from `cache_dir` if the same description
/// was generated before. Generation takes around ten seconds; loading takes
/// a fraction of one.
pub fn cached_terrain(desc: &TerrainDesc, cache_dir: &Path) -> Result<Terrain> {
    let file = cache_dir.join(format!(
        "terrain_{}_seed{}_{}.bin",
        desc.landform.name(),
        desc.seed,
        desc.resolution
    ));
    if let Ok(terrain) = Terrain::load(&file) {
        // The file name only covers the seed and resolution; make sure the
        // rest of the description is the one asked for too.
        if terrain.desc == desc.sanitized() {
            info!(file = %file.display(), "loaded cached terrain");
            return Ok(terrain);
        }
    }
    info!(seed = desc.seed, resolution = desc.resolution, "generating terrain");
    let terrain = Terrain::generate_with_progress(desc, &mut |stage| info!("terrain: {stage}"));
    std::fs::create_dir_all(cache_dir)?;
    terrain.save(&file)?;
    Ok(terrain)
}

/// Loads one Poly Haven ground texture set from `dir/<name>/` and uploads it.
/// The displacement map goes into the alpha channel of the color texture.
/// `tile_size` is how many meters of ground one copy covers. `textures` says
/// whether the textures are block-compressed and where they are cached.
pub fn ground_textures(
    device: &mut Device,
    renderer: &mut Renderer,
    dir: &Path,
    name: &str,
    tile_size: f32,
    textures: &TextureOptions,
) -> Result<GroundTextures> {
    let images = decode_ground(dir, name, textures)?;
    upload_ground(device, renderer, images, tile_size)
}

/// The decoded color (with height in alpha), normal and
/// occlusion-roughness-metallic images of one ground texture set.
type GroundImages = [ImageData; 3];

/// What each of [`GroundImages`] holds.
const GROUND_KINDS_OF_IMAGE: [TextureKind; 3] =
    [TextureKind::Color, TextureKind::Normal, TextureKind::Data];

fn decode_ground(dir: &Path, name: &str, textures: &TextureOptions) -> Result<GroundImages> {
    let file = |kind: &str| -> PathBuf { dir.join(name).join(format!("{name}_{kind}_2k.jpg")) };
    let [diffuse_file, height_file, normal_file, arm_file] =
        ["diff", "disp", "nor_gl", "arm"].map(file);

    // A cached set is found by its source files' names, sizes and dates,
    // without decoding anything.
    let cache = textures.cache.as_ref().filter(|_| textures.compress);
    let keys = match cache {
        Some(_) => Some([
            CacheKey::new(TextureKind::Color)
                .with_text("ground: color, displacement in alpha")
                .with_file(&diffuse_file)?
                .with_file(&height_file)?,
            CacheKey::new(TextureKind::Normal)
                .with_text("ground: normal")
                .with_file(&normal_file)?,
            CacheKey::new(TextureKind::Data)
                .with_text("ground: occlusion, roughness, metallic")
                .with_file(&arm_file)?,
        ]),
        None => None,
    };
    if let (Some(cache), Some(keys)) = (cache, &keys)
        && let [Some(albedo), Some(normal), Some(arm)] = keys.each_ref().map(|key| cache.load(key))
    {
        return Ok([albedo, normal, arm]);
    }

    let mut albedo = tarn_asset::load_image(&diffuse_file, true)?;
    let height = tarn_asset::load_image(&height_file, false)?;
    tarn_asset::apply_alpha(&mut albedo, &height)?;
    let normal = tarn_asset::load_image(&normal_file, false)?;
    let arm = tarn_asset::load_image(&arm_file, false)?;
    let mut images = [albedo, normal, arm];
    for (index, image) in images.iter_mut().enumerate() {
        // Building mip chains (and compressing) is the slow part; doing it
        // here keeps it on the loading threads.
        let compressed = textures
            .compress
            .then(|| tarn_asset::block_compress(image, GROUND_KINDS_OF_IMAGE[index]))
            .flatten();
        match compressed {
            Some(compressed) => {
                if let (Some(cache), Some(keys)) = (cache, &keys)
                    && let Err(error) = cache.store(&keys[index], &compressed)
                {
                    warn!(%error, "cannot cache a compressed ground texture");
                }
                *image = compressed;
            }
            None => image.generate_mips(),
        }
    }
    Ok(images)
}

/// The GPU memory a texture with all its mip levels takes, and what it
/// would take as 8-bit RGBA, in bytes.
pub(crate) fn texture_memory(image: &ImageData) -> (usize, usize) {
    let stored = image.mips.iter().map(Vec::len).sum();
    let rgba8 = (0..image.mips.len() as u32)
        .map(|level| {
            let (width, height) = ((image.width >> level).max(1), (image.height >> level).max(1));
            width as usize * height as usize * 4
        })
        .sum();
    (stored, rgba8)
}

/// Bytes in a mebibyte, for log messages.
pub(crate) const MIB: f64 = 1024.0 * 1024.0;

fn upload_ground(
    device: &mut Device,
    renderer: &mut Renderer,
    [albedo, normal, arm]: GroundImages,
    tile_size: f32,
) -> Result<GroundTextures> {
    let textures = GroundTextures {
        albedo: renderer.add_texture(device, &albedo)?,
        normal: renderer.add_texture(device, &normal)?,
        arm: renderer.add_texture(device, &arm)?,
        tile_size,
    };
    // Release the upload memory before the next set.
    device.flush()?;
    Ok(textures)
}

/// The texture sets [`standard_ground`] loads: name, and the tile size in
/// meters each is used at.
const GROUND_SETS: [(&str, f32); 13] = [
    ("leafy_grass", 2.4),
    ("aerial_grass_rock", 28.0),
    ("forrest_ground_01", 2.6),
    ("rock_face_03", 4.5),
    ("aerial_rocks_02", 60.0),
    ("gray_rocks", 2.6),
    ("rocky_terrain_02", 90.0),
    ("coast_sand_01", 6.0),
    ("aerial_beach_01", 34.0),
    ("river_small_rocks", 2.9),
    ("snow_02", 3.0),
    ("snow_field_aerial", 80.0),
    ("brown_mud_leaves_01", 2.0),
];

/// Loads the ground textures Tarn's landscapes are designed around from a
/// folder of Poly Haven assets (`cargo xtask assets` downloads them), and
/// returns one layer per [`Ground`] kind.
///
/// The textures stay 8-bit RGBA; [`standard_ground_with`] can compress them.
/// The files are decoded on several threads; expect a few seconds.
pub fn standard_ground(
    device: &mut Device,
    renderer: &mut Renderer,
    dir: &Path,
) -> Result<[GroundLayer; GROUND_KINDS]> {
    standard_ground_with(device, renderer, dir, &TextureOptions::uncompressed())
}

/// [`standard_ground`], with `textures` saying whether the textures are
/// block-compressed and where compressed textures are cached.
///
/// Compressed, the ground takes a quarter of the memory. Compressing takes
/// several seconds on the first run; with a cache, later runs read the
/// compressed textures instead of decoding the source files, which is
/// faster than loading uncompressed.
///
/// ```no_run
/// use tarn::asset::TextureOptions;
/// use tarn::prelude::*;
/// use tarn::world;
///
/// # fn main() -> tarn::Result<()> {
/// # let (mut device, mut renderer): (Device, Renderer) = unimplemented!();
/// let textures = TextureOptions::cached("assets/cache/textures");
/// let layers = world::standard_ground_with(
///     &mut device,
///     &mut renderer,
///     "assets/polyhaven".as_ref(),
///     &textures,
/// )?;
/// # let _ = layers;
/// # Ok(())
/// # }
/// ```
pub fn standard_ground_with(
    device: &mut Device,
    renderer: &mut Renderer,
    dir: &Path,
    textures: &TextureOptions,
) -> Result<[GroundLayer; GROUND_KINDS]> {
    info!(dir = %dir.display(), compress = textures.compress, "loading ground textures");
    let started = Instant::now();
    let decoded: Vec<Result<GroundImages>> = std::thread::scope(|scope| {
        let workers: Vec<_> = GROUND_SETS
            .iter()
            .map(|(name, _)| scope.spawn(move || decode_ground(dir, name, textures)))
            .collect();
        workers
            .into_iter()
            .map(|worker| {
                worker.join().unwrap_or_else(|_| {
                    Err(Error::Asset("a texture loading thread panicked".into()))
                })
            })
            .collect()
    });
    let decode_seconds = started.elapsed().as_secs_f32();
    let mut sets = Vec::with_capacity(GROUND_SETS.len());
    let (mut memory, mut rgba8_memory) = (0, 0);
    for (images, (_, tile_size)) in decoded.into_iter().zip(GROUND_SETS) {
        let images = images?;
        for (stored, rgba8) in images.iter().map(texture_memory) {
            (memory, rgba8_memory) = (memory + stored, rgba8_memory + rgba8);
        }
        sets.push(upload_ground(device, renderer, images, tile_size)?);
    }
    info!(
        decode_seconds,
        total_seconds = started.elapsed().as_secs_f32(),
        mib = (memory as f64 / MIB).round(),
        rgba8_mib = (rgba8_memory as f64 / MIB).round(),
        "ground textures ready"
    );
    let set = |name: &str| {
        let index = GROUND_SETS.iter().position(|(set, _)| *set == name).expect("a listed set");
        sets[index]
    };
    // The same textures at a larger size, for kinds without an aerial scan.
    let enlarged = |name: &str, tile_size: f32| GroundTextures { tile_size, ..set(name) };

    let plain = [1.0; 3];
    let mut layers = [GroundLayer { near: sets[0], far: sets[0], tint: plain }; GROUND_KINDS];
    // The scans are of autumn lawns and mossy ground; the tint turns them
    // into the green of a meadow in summer.
    layers[Ground::Grass as usize] = GroundLayer {
        near: set("leafy_grass"),
        far: set("aerial_grass_rock"),
        tint: [0.62, 1.05, 0.5],
    };
    layers[Ground::Forest as usize] = GroundLayer {
        near: set("forrest_ground_01"),
        far: enlarged("forrest_ground_01", 11.0),
        // Needle litter in the shade of the trees, with moss in it.
        tint: [0.5, 0.66, 0.36],
    };
    // Cooled a little: the scans are warm, sunlit granite.
    layers[Ground::Cliff as usize] = GroundLayer {
        near: set("rock_face_03"),
        far: set("aerial_rocks_02"),
        tint: [0.9, 0.95, 1.0],
    };
    layers[Ground::Scree as usize] =
        GroundLayer { near: set("gray_rocks"), far: set("rocky_terrain_02"), tint: plain };
    layers[Ground::Sand as usize] =
        GroundLayer { near: set("coast_sand_01"), far: set("aerial_beach_01"), tint: plain };
    layers[Ground::Pebbles as usize] = GroundLayer {
        near: set("river_small_rocks"),
        far: enlarged("river_small_rocks", 13.0),
        tint: plain,
    };
    layers[Ground::Snow as usize] =
        GroundLayer { near: set("snow_02"), far: set("snow_field_aerial"), tint: plain };
    layers[Ground::Mud as usize] = GroundLayer {
        near: set("brown_mud_leaves_01"),
        far: enlarged("brown_mud_leaves_01", 9.0),
        tint: plain,
    };
    Ok(layers)
}

/// How densely forested a spot is, from 0 (open) to 1 (thick forest).
///
/// Forest grows on gentle, dry ground between the beach and the tree line,
/// in large irregular stands with clearings between them.
pub fn forest_density(terrain: &Terrain, x: f32, z: f32) -> f32 {
    forest_density_below(terrain, x, z, TREE_LINE)
}

/// [`forest_density`] with the tree line at `tree_line` meters instead of
/// [`TREE_LINE`]: tropical forest, for one, climbs much higher.
pub fn forest_density_below(terrain: &Terrain, x: f32, z: f32, tree_line: f32) -> f32 {
    let height = terrain.height(x, z);
    let slope = terrain.slope(x, z).to_degrees();
    let n = terrain.desc.resolution as usize;
    let nearest = |v: f32| {
        ((v / terrain.desc.world_size + 0.5) * (n - 1) as f32).round().clamp(0.0, (n - 1) as f32)
            as usize
    };
    let shore = terrain.shore_distance[nearest(z) * n + nearest(x)];
    let stands = fbm(vec2(x, z) / 520.0, 4);
    let altitude =
        smoothstep(4.0, 14.0, height) * (1.0 - smoothstep(tree_line - 140.0, tree_line, height));
    let gentle = 1.0 - smoothstep(26.0, 36.0, slope);
    let dry = smoothstep(5.0, 16.0, shore);
    // Thresholding the noise leaves clearings; forest gets rarer with height.
    let cover = smoothstep(0.42, 0.56, stands + 0.12 - 0.25 * (height / tree_line).clamp(0.0, 1.0));
    altitude * gentle * dry * cover
}

/// Distance in meters from a spot to the nearest shore of any water (sea,
/// lake or river): positive on dry land, negative under water.
pub fn shore_distance(terrain: &Terrain, x: f32, z: f32) -> f32 {
    let n = terrain.desc.resolution as usize;
    let nearest = |v: f32| {
        ((v / terrain.desc.world_size + 0.5) * (n - 1) as f32).round().clamp(0.0, (n - 1) as f32)
            as usize
    };
    terrain.shore_distance[nearest(z) * n + nearest(x)]
}

/// Loads several models at once, each on its own thread, with the mip
/// chains of their textures already built. `paths` are glTF files.
pub fn load_models(paths: &[PathBuf]) -> Vec<Result<tarn_asset::Model>> {
    std::thread::scope(|scope| {
        let workers: Vec<_> = paths
            .iter()
            .map(|path| {
                scope.spawn(move || {
                    let mut model = tarn_asset::load_gltf(path)?;
                    // Foliage keeps its density in the distance only if the
                    // small mip levels are as opaque as the large ones.
                    for material in &model.materials {
                        if let (Some(cutoff), Some(texture)) =
                            (material.alpha_cutoff, material.base_color_texture)
                        {
                            tarn_asset::preserve_alpha_coverage(
                                &mut model.images[texture].data,
                                cutoff,
                            );
                        }
                    }
                    for image in &mut model.images {
                        image.data.generate_mips();
                    }
                    Ok(model)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| Err(Error::Asset("a model loading thread panicked".into())))
            })
            .collect()
    })
}

/// Converts a generated terrain into the landscape the renderer draws,
/// covered with `layers`.
pub fn landscape_from_terrain(terrain: &Terrain, layers: [GroundLayer; GROUND_KINDS]) -> Landscape {
    landscape_from_terrain_with(terrain, layers, TREE_LINE)
}

/// [`landscape_from_terrain`] with forest up to `tree_line` meters (see
/// [`forest_density_below`]).
pub fn landscape_from_terrain_with(
    terrain: &Terrain,
    layers: [GroundLayer; GROUND_KINDS],
    tree_line: f32,
) -> Landscape {
    let n = terrain.desc.resolution as usize;
    let size = terrain.desc.world_size;
    let position = |index: usize| {
        let (ix, iz) = (index % n, index / n);
        let at = |i: usize| (i as f32 / (n - 1) as f32 - 0.5) * size;
        (at(ix), at(iz))
    };
    let to_byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let masks = (0..n * n)
        .map(|index| {
            let (x, z) = position(index);
            [
                to_byte(terrain.wetness[index]),
                to_byte(terrain.sediment[index]),
                Landscape::encode_shore_distance(terrain.shore_distance[index]),
                to_byte(forest_density_below(terrain, x, z, tree_line)),
            ]
        })
        .collect();
    let has_water = terrain.water_surface.iter().any(|surface| surface.is_finite());
    Landscape {
        resolution: terrain.desc.resolution,
        world_size: size,
        heights: terrain.heights.clone(),
        masks,
        layers,
        tree_line,
        canopy_distance: 0.0,
        water: has_water.then(|| InlandWater {
            surface: terrain.water_surface.clone(),
            flow: terrain.water_flow.clone(),
        }),
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A repeatable pseudo-random value in 0..1 for a grid point.
fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth noise in 0..1 that changes about once per unit of `p`.
fn value_noise(p: Vec2) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (x, y) = (cell.x as i32, cell.y as i32);
    let top = hash(x, y) + (hash(x + 1, y) - hash(x, y)) * u.x;
    let bottom = hash(x, y + 1) + (hash(x + 1, y + 1) - hash(x, y + 1)) * u.x;
    top + (bottom - top) * u.y
}

/// Several octaves of [`value_noise`], still in 0..1.
pub(crate) fn fbm(p: Vec2, octaves: u32) -> f32 {
    let (mut sum, mut weight, mut amplitude, mut frequency) = (0.0, 0.0, 1.0, 1.0);
    for octave in 0..octaves {
        sum += value_noise(p * frequency + Vec2::splat(octave as f32 * 19.7)) * amplitude;
        weight += amplitude;
        amplitude *= 0.5;
        frequency *= 2.1;
    }
    sum / weight
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_stays_in_range_and_varies() {
        let values: Vec<f32> =
            (0..400).map(|i| fbm(vec2(i as f32 * 0.37, i as f32 * 0.11 - 20.0), 4)).collect();
        assert!(values.iter().all(|value| (0.0..=1.0).contains(value)));
        let (min, max) = values.iter().fold((1.0f32, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
        assert!(max - min > 0.3, "{min}..{max}");
    }

    #[test]
    fn landscape_matches_the_terrain() {
        let desc = TerrainDesc { resolution: 96, erosion_droplets: 2000, ..TerrainDesc::default() };
        let terrain = Terrain::generate(&desc);
        let textures = GroundTextures {
            albedo: TextureId(0),
            normal: TextureId(0),
            arm: TextureId(0),
            tile_size: 2.0,
        };
        let landscape = landscape_from_terrain(
            &terrain,
            [GroundLayer { near: textures, far: textures, tint: [1.0; 3] }; GROUND_KINDS],
        );
        assert!(landscape.is_consistent());
        assert_eq!(landscape.heights, terrain.heights);
        // No forest in the sea or on the peaks.
        for (index, mask) in landscape.masks.iter().enumerate() {
            let height = terrain.heights[index];
            if !(0.0..TREE_LINE).contains(&height) {
                assert_eq!(mask[3], 0, "forest at {height} m");
            }
        }
    }
}
