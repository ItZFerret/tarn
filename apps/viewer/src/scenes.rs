//! Built-in scenes.

use std::path::Path;

use tarn::asset::{TextureCache, TextureOptions};
use tarn::prelude::*;
use tarn::props::{self, Prop};
use tarn::terrain::{Landform, ScatterRule, Terrain, TerrainDesc};
use tarn::world;
use tarn::lava_burst_glow;
use tracing::info;

use crate::tour::{Stop, Tour};

mod volcanic;

/// How thickly a landscape is planted: the forest, the undergrowth and the
/// rocks each as a share of the usual amount (0 to 2), and how high the
/// forest climbs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Foliage {
    /// Trees (tree ferns on a volcanic island).
    pub(crate) forest: f32,
    /// Ferns under the trees and in the open.
    pub(crate) undergrowth: f32,
    /// Rocks and boulders.
    pub(crate) rocks: f32,
    /// Altitude in meters above which no forest grows.
    pub(crate) tree_line: f32,
}

impl Foliage {
    /// The usual planting for `landform`.
    pub(crate) fn usual(landform: Landform) -> Self {
        let tree_line = match landform {
            Landform::Volcanic => volcanic::TREE_LINE,
            _ => world::TREE_LINE,
        };
        Self { forest: 1.0, undergrowth: 1.0, rocks: 1.0, tree_line }
    }

    /// `foliage`'s amounts held to 0..=2 (more could fill the GPU's memory
    /// with plants) and its tree line to sea level and above.
    fn clamped(&self) -> Self {
        Self {
            forest: self.forest.clamp(0.0, 2.0),
            undergrowth: self.undergrowth.clamp(0.0, 2.0),
            rocks: self.rocks.clamp(0.0, 2.0),
            tree_line: self.tree_line.max(0.0),
        }
    }

    /// Thins the forest's color on the distant ground (beyond where trees
    /// are drawn) to match a thinner forest.
    fn thin_canopy(&self, landscape: &mut Landscape) {
        if self.forest < 1.0 {
            for mask in &mut landscape.masks {
                mask[3] = (f32::from(mask[3]) * self.forest) as u8;
            }
        }
    }
}

/// A scene the viewer can show: what is in it and where the camera starts.
pub(crate) struct Scene {
    /// Initial camera.
    pub(crate) camera: Camera,
    /// A guided flight around the scene, if it has one.
    pub(crate) tour: Option<Tour>,
    /// Instances that turn over time, with their position and turn rate in
    /// radians per second.
    spinners: Vec<(InstanceId, Vec3, f32)>,
    /// Local lights, and how each of them flickers.
    lights: Vec<(Light, Flicker)>,
}

/// How a scene's light changes over time.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Flicker {
    /// It does not.
    Steady,
    /// A few unrelated wobbles, like fire.
    Fire,
    /// It flares with the lava bursts of the emitter with this seed (see
    /// `lava_burst_glow`), by this much at the height of a large burst.
    Lava(u32, f32),
}

impl Scene {
    /// A small material test: a spinning textured cube and a row of spheres
    /// from rough to smooth and dielectric to metal, on a checkered floor.
    pub(crate) fn test_scene(device: &mut Device, renderer: &mut Renderer) -> Result<Self> {
        let checker = renderer.add_texture(
            device,
            &ImageData::checker(512, 8, [225, 225, 220, 255], [70, 90, 110, 255]),
        )?;
        let crate_pattern = renderer.add_texture(
            device,
            &ImageData::checker(256, 4, [230, 150, 60, 255], [250, 235, 200, 255]),
        )?;

        let floor_mesh = renderer.add_mesh(device, &MeshData::plane(40.0, 1, 20.0))?;
        let floor = renderer.add_material(Material {
            base_color_texture: Some(checker),
            roughness: 0.7,
            ..Material::default()
        });
        renderer.add_instance(floor_mesh, floor, Mat4::IDENTITY);

        let cube_mesh = renderer.add_mesh(device, &MeshData::cuboid(Vec3::splat(0.75)))?;
        let cube_material = renderer.add_material(Material {
            base_color_texture: Some(crate_pattern),
            roughness: 0.5,
            ..Material::default()
        });
        let cube_position = vec3(0.0, 1.3, 0.0);
        let cube =
            renderer.add_instance(cube_mesh, cube_material, Mat4::from_translation(cube_position));

        let sphere_mesh = renderer.add_mesh(device, &MeshData::sphere(0.45, 48))?;
        for row in 0..2 {
            for column in 0..7 {
                let material = renderer.add_material(Material {
                    base_color: if row == 0 {
                        [0.85, 0.15, 0.12, 1.0]
                    } else {
                        [0.95, 0.75, 0.35, 1.0]
                    },
                    roughness: 0.05 + column as f32 / 6.0 * 0.9,
                    metallic: row as f32,
                    ..Material::default()
                });
                let position = vec3((column as f32 - 3.0) * 1.2, 0.45, 2.2 + row as f32 * 1.2);
                renderer.add_instance(sphere_mesh, material, Mat4::from_translation(position));
            }
        }

        Ok(Self {
            camera: Camera::looking_at(vec3(4.5, 3.2, 7.5), vec3(0.0, 0.8, 1.0)),
            tour: None,
            spinners: vec![(cube, cube_position, 0.6)],
            lights: Vec::new(),
        })
    }

    /// The demo landscape: a mountainous island with a river and a lake,
    /// surrounded by sea.
    ///
    /// Needs the Poly Haven assets in `asset_dir/polyhaven` (`cargo xtask
    /// assets` downloads them). The terrain is generated on the first run
    /// and cached in `asset_dir/cache`. With `compress`, material textures
    /// are block-compressed and cached in `asset_dir/cache/textures`.
    pub(crate) fn island(
        device: &mut Device,
        renderer: &mut Renderer,
        asset_dir: &Path,
        compress: bool,
    ) -> Result<Self> {
        let terrain = world::cached_terrain(&TerrainDesc::default(), &asset_dir.join("cache"))?;
        let foliage = Foliage::usual(Landform::Coastal);
        Self::coastal(device, renderer, &terrain, &foliage, asset_dir, compress)
    }

    /// A scene dressed like [`Scene::island`] (temperate forest, lanterns
    /// round the lake) on any terrain, generated or not, planted as
    /// `foliage` says. Waterfalls the terrain has are drawn too.
    pub(crate) fn coastal(
        device: &mut Device,
        renderer: &mut Renderer,
        terrain: &Terrain,
        foliage: &Foliage,
        asset_dir: &Path,
        compress: bool,
    ) -> Result<Self> {
        let foliage = foliage.clamped();
        let textures = TextureOptions {
            compress,
            cache: Some(TextureCache::new(asset_dir.join("cache").join("textures"))),
        };
        let polyhaven = asset_dir.join("polyhaven");
        let layers = world::standard_ground_with(device, renderer, &polyhaven, &textures)?;
        let mut landscape = world::landscape_from_terrain_with(terrain, layers, foliage.tree_line);
        foliage.thin_canopy(&mut landscape);
        // Trees are drawn out to about this far; beyond it the ground takes
        // on the color of the forest.
        landscape.canopy_distance = 1300.0;
        renderer.set_landscape(device, &landscape)?;
        populate_island(device, renderer, terrain, &foliage, &polyhaven, &textures)?;
        if !terrain.waterfalls.is_empty() {
            let effects = volcanic::terrain_effects(terrain);
            info!(waterfalls = effects.waterfalls.len(), "waterfalls");
            renderer.set_effects(device, &effects)?;
        }
        let lights = island_lights(device, renderer, terrain)?;
        info!(lights = lights.len(), "island ready");

        // Start on the hills above the lake, looking down the valley to the sea.
        let lake = terrain.lakes.first().map_or(Vec2::ZERO, |lake| lake.center);
        let eye = vec2(lake.x + 520.0, lake.y - 420.0);
        let position = vec3(eye.x, terrain.height(eye.x, eye.y) + 60.0, eye.y);
        let target = vec3(lake.x - 200.0, terrain.height(lake.x, lake.y), lake.y + 200.0);
        Ok(Self {
            camera: Camera::looking_at(position, target),
            tour: Some(island_tour(terrain)),
            spinners: Vec::new(),
            lights,
        })
    }

    /// Advances the scene's animation to `time` seconds.
    pub(crate) fn update(
        &mut self,
        device: &mut Device,
        renderer: &mut Renderer,
        time: f32,
    ) -> Result<()> {
        for &(instance, position, rate) in &self.spinners {
            let rotation =
                Quat::from_rotation_y(time * rate) * Quat::from_rotation_x(time * rate * 0.7);
            renderer.set_transform(instance, Mat4::from_rotation_translation(rotation, position));
        }
        if self.lights.iter().any(|&(_, flicker)| flicker != Flicker::Steady) {
            let lights: Vec<Light> = self
                .lights
                .iter()
                .enumerate()
                .map(|(index, &(light, flicker))| match flicker {
                    Flicker::Steady => light,
                    Flicker::Fire => {
                        // A few unrelated wobbles, never quite repeating.
                        let t = time + index as f32 * 1.7;
                        let wobble = (t * 7.3).sin() * 0.08
                            + (t * 13.1).sin() * 0.06
                            + (t * 2.9).sin() * 0.1;
                        let mut flame = light;
                        flame.intensity *= 1.0 + wobble;
                        flame.position.y += wobble * 0.15;
                        flame
                    }
                    Flicker::Lava(seed, flare) => {
                        // A slow seethe, and a flare with each burst.
                        let t = time + index as f32 * 2.3;
                        let seethe = (t * 0.9).sin() * 0.05 + (t * 2.3).sin() * 0.03;
                        let mut glow = light;
                        glow.intensity *= 1.0 + seethe + flare * lava_burst_glow(seed, time);
                        glow
                    }
                })
                .collect();
            renderer.set_lights(device, &lights)?;
        }
        Ok(())
    }
}

/// The guided flight around the island: in from the sea at sunrise, up the
/// river to the lake, through the forest, over the mountains, back out to
/// sea at sunset and through the night.
fn island_tour(terrain: &Terrain) -> Tour {
    // The surface under a point: land, lake, river or sea.
    let surface = |x: f32, z: f32| {
        let land = terrain.height(x, z);
        terrain.water_height(x, z).map_or(land, |water| water.max(land)).max(terrain.desc.sea_level)
    };
    let above = |x: f32, z: f32, height: f32| vec3(x, surface(x, z) + height, z);
    let lake = terrain.lakes.first().map_or(Vec2::ZERO, |lake| lake.center);
    // The stretch of the main river between the lake and the sea, as points
    // from the mouth upstream.
    let river: Vec<Vec2> = terrain.rivers.first().map_or_else(Vec::new, |river| {
        let points: Vec<Vec2> = river.points.iter().map(|point| point.position.xz()).collect();
        let at_lake = (0..points.len())
            .min_by(|&a, &b| points[a].distance(lake).total_cmp(&points[b].distance(lake)))
            .unwrap_or(0);
        points[at_lake..].iter().rev().copied().collect()
    });
    let mouth = river.first().copied().unwrap_or(vec2(-534.0, 870.0));
    // A point a fraction of the way up the river from the mouth to the lake.
    let upstream = |fraction: f32| match river.len() {
        0 => mouth.lerp(lake, fraction),
        count => river[((count - 1) as f32 * fraction) as usize],
    };
    // Where the flight goes under the trees; everywhere else it stays above them.
    let glade = vec2(250.0, -670.0);
    let treetops = |x: f32, z: f32| {
        let outside = ((vec2(x, z).distance(glade) - 70.0) / 110.0).clamp(0.0, 1.0);
        surface(x, z) + 17.0 * world::forest_density(terrain, x, z) * outside
    };
    // The highest summit, found on a coarse grid.
    let half = terrain.desc.world_size * 0.45;
    let peak = (0..96 * 96)
        .map(|index| vec2((index % 96) as f32, (index / 96) as f32) / 95.0 * 2.0 * half - half)
        .max_by(|a, b| terrain.height(a.x, a.y).total_cmp(&terrain.height(b.x, b.y)))
        .unwrap_or(vec2(1250.0, -1050.0));
    // From the summit toward the lake, and across that.
    let downhill = (lake - peak).normalize_or(Vec2::X);
    let across = vec2(-downhill.y, downhill.x);
    let summit = vec3(peak.x, terrain.height(peak.x, peak.y), peak.y);
    let at = |xz: Vec2, y: f32| vec3(xz.x, y, xz.y);
    let stop = |position, target, hour, seconds| Stop { position, target, hour, seconds };
    let stops = vec![
        // Out at sea at sunrise, the island on the horizon.
        stop(vec3(-1700.0, 6.0, 2100.0), vec3(0.0, 250.0, 0.0), 5.4, 11.0),
        // Into the bay.
        stop(above(mouth.x - 230.0, mouth.y + 210.0, 12.0), above(mouth.x, mouth.y, 0.0), 5.9, 9.0),
        // Low over the river mouth, then up the river toward the lake.
        stop(
            above(upstream(0.04).x, upstream(0.04).y, 8.0),
            above(upstream(0.3).x, upstream(0.3).y, 2.0),
            6.4,
            8.0,
        ),
        stop(
            above(upstream(0.35).x, upstream(0.35).y, 9.0),
            above(upstream(0.62).x, upstream(0.62).y, 2.0),
            6.9,
            8.0,
        ),
        stop(
            above(upstream(0.7).x, upstream(0.7).y, 10.0),
            above(upstream(1.0).x, upstream(1.0).y, 2.0),
            7.3,
            8.0,
        ),
        // Out over the lake, the mountains ahead.
        stop(above(lake.x - 150.0, lake.y + 90.0, 10.0), summit, 7.8, 10.0),
        // Down among the trees.
        stop(above(glade.x, glade.y, 4.0), above(290.0, -720.0, 3.5), 8.6, 9.0),
        // Up over the forest toward the mountains.
        stop(above(100.0, -500.0, 70.0), summit - vec3(0.0, 250.0, 0.0), 9.6, 10.0),
        // Along the summit ridge, rock and snow close by.
        stop(at(peak + downhill * 420.0 + across * 260.0, summit.y + 60.0), summit, 12.5, 11.0),
        // High above the valley, all of it below.
        stop(
            at(peak + downhill * 200.0 - across * 300.0, summit.y + 140.0),
            above(lake.x, lake.y, 0.0),
            15.5,
            12.0,
        ),
        // Back down the valley toward the sea as the day ends.
        stop(
            above(lake.x - 250.0, lake.y + 330.0, 260.0),
            above(mouth.x, mouth.y, 0.0),
            19.4,
            12.0,
        ),
        // Out to sea under the stars, and on through the night to dawn.
        stop(vec3(-1100.0, 70.0, 1500.0), vec3(-1900.0, 160.0, 2500.0), 22.8, 12.0),
    ];
    Tour::new(stops, treetops, 5.0)
}

/// A repeatable pseudo-random value in 0..1 for a position, so that the
/// same spot always gets the same tree.
fn roll(position: Vec3, salt: f32) -> f32 {
    ((position.x * 12.9898 + position.z * 78.233 + salt * 37.719).sin() * 43_758.547).fract().abs()
}

/// Loads one Poly Haven model sheet and uploads its variants as props.
fn load_props(
    device: &mut Device,
    renderer: &mut Renderer,
    models: &mut std::collections::HashMap<&str, tarn::asset::Model>,
    name: &str,
    detail: &props::Detail<'_>,
    textures: &TextureOptions,
) -> Result<Vec<Prop>> {
    let model = models
        .remove(name)
        .ok_or_else(|| Error::Asset(format!("the model `{name}` was not loaded")))?;
    props::upload_with(device, renderer, &model, detail, textures)
}

/// Covers the island with forest, rocks and undergrowth.
fn populate_island(
    device: &mut Device,
    renderer: &mut Renderer,
    terrain: &Terrain,
    foliage: &Foliage,
    polyhaven: &Path,
    textures: &TextureOptions,
) -> Result<()> {
    const MODELS: [&str; 6] = [
        "fir_sapling_medium",
        "rock_moss_set_01",
        "rock_moss_set_02",
        "boulder_01",
        "namaqualand_boulder_03",
        "fern_02",
    ];
    info!("loading models");
    let paths: Vec<_> =
        MODELS.iter().map(|name| polyhaven.join(name).join(format!("{name}_2k.gltf"))).collect();
    let mut models = std::collections::HashMap::new();
    for (name, model) in MODELS.iter().zip(world::load_models(&paths)) {
        models.insert(*name, model?);
    }

    // --- Forest ---
    let firs =
        load_props(device, renderer, &mut models, "fir_sapling_medium", &props::TREES, textures)?;
    let tree_line = foliage.tree_line;
    let forest_density = |x: f32, z: f32| world::forest_density_below(terrain, x, z, tree_line);
    let rule = ScatterRule {
        min_altitude: 3.0,
        max_altitude: tree_line,
        max_slope: 34f32.to_radians(),
        density: 0.02 * foliage.forest,
        min_spacing: 3.2,
        min_water_distance: 4.0,
        // The scans are of young trees; the forest is grown.
        min_scale: 1.5,
        max_scale: 2.5,
        ..ScatterRule::default()
    };
    let mut trees = 0;
    let spots = if foliage.forest > 0.0 { terrain.scatter(&rule, 11) } else { Vec::new() };
    for spot in spots {
        let density = forest_density(spot.position.x, spot.position.z);
        // Outside the stands a rare tree stands alone.
        if roll(spot.position, 1.0) > density.max(0.012) {
            continue;
        }
        let fir = &firs[(roll(spot.position, 2.0) * firs.len() as f32) as usize % firs.len()];
        // Trees at the edge of a stand are smaller than those inside it.
        let scale = spot.scale * (0.7 + 0.3 * density);
        let position = spot.position - Vec3::Y * 0.12 * scale;
        props::place(renderer, fir, position, spot.rotation, scale);
        trees += 1;
    }

    // --- Rocks ---
    let mut rocks = Vec::new();
    for name in ["rock_moss_set_01", "rock_moss_set_02", "boulder_01", "namaqualand_boulder_03"] {
        rocks.extend(load_props(device, renderer, &mut models, name, &props::ROCKS, textures)?);
    }
    let mut placed_rocks = 0;
    let mut place_rocks =
        |renderer: &mut Renderer, rule: &ScatterRule, seed: u64, near_water: f32| {
            if foliage.rocks <= 0.0 {
                return;
            }
            let rule = ScatterRule { density: rule.density * foliage.rocks, ..rule.clone() };
            for spot in terrain.scatter(&rule, seed) {
                let (x, z) = (spot.position.x, spot.position.z);
                if near_water > 0.0 && world::shore_distance(terrain, x, z) > near_water {
                    continue;
                }
                let rock =
                    &rocks[(roll(spot.position, 3.0) * rocks.len() as f32) as usize % rocks.len()];
                // Rocks lie on the slope and sit a little way into the ground.
                let tilt =
                    Quat::from_rotation_arc(Vec3::Y, spot.normal.lerp(Vec3::Y, 0.4).normalize());
                let sink = (0.25 * rock.size.y + rock.base.min(0.0).abs()) * spot.scale;
                let world_from_rock = Mat4::from_scale_rotation_translation(
                    Vec3::splat(spot.scale),
                    tilt * Quat::from_rotation_y(spot.rotation),
                    spot.position - spot.normal * sink * 0.5,
                );
                props::place_with(renderer, rock, world_from_rock);
                placed_rocks += 1;
            }
        };
    // Scattered over the hills in loose groups.
    place_rocks(
        renderer,
        &ScatterRule {
            min_altitude: 1.5,
            max_slope: 38f32.to_radians(),
            density: 0.0035,
            min_spacing: 1.5,
            cluster_scale: 70.0,
            cluster_threshold: 0.6,
            min_scale: 0.5,
            max_scale: 2.2,
            ..ScatterRule::default()
        },
        21,
        0.0,
    );
    // Thick on the stony ground above the tree line.
    place_rocks(
        renderer,
        &ScatterRule {
            min_altitude: tree_line - 40.0,
            max_slope: 42f32.to_radians(),
            density: 0.008,
            min_spacing: 1.5,
            cluster_scale: 40.0,
            cluster_threshold: 0.45,
            min_scale: 0.6,
            max_scale: 3.0,
            ..ScatterRule::default()
        },
        22,
        0.0,
    );
    // Along the rivers, the lake and the coast.
    place_rocks(
        renderer,
        &ScatterRule {
            min_altitude: 0.3,
            max_slope: 40f32.to_radians(),
            density: 0.03,
            min_spacing: 1.2,
            cluster_scale: 25.0,
            cluster_threshold: 0.5,
            min_scale: 0.35,
            max_scale: 1.6,
            ..ScatterRule::default()
        },
        23,
        7.0,
    );

    // --- Undergrowth ---
    let ferns = load_props(device, renderer, &mut models, "fern_02", &props::PLANTS, textures)?;
    let rule = ScatterRule {
        min_altitude: 3.0,
        max_altitude: tree_line,
        max_slope: 32f32.to_radians(),
        density: 0.03 * foliage.undergrowth,
        min_spacing: 0.8,
        cluster_scale: 14.0,
        cluster_threshold: 0.45,
        min_water_distance: 2.0,
        min_scale: 0.9,
        max_scale: 2.0,
        ..ScatterRule::default()
    };
    let mut placed_ferns = 0;
    let spots = if foliage.undergrowth > 0.0 { terrain.scatter(&rule, 31) } else { Vec::new() };
    for spot in spots {
        let density = forest_density(spot.position.x, spot.position.z);
        if roll(spot.position, 4.0) > density {
            continue;
        }
        let fern = &ferns[(roll(spot.position, 5.0) * ferns.len() as f32) as usize % ferns.len()];
        let tilt = Quat::from_rotation_arc(Vec3::Y, spot.normal);
        let world_from_fern = Mat4::from_scale_rotation_translation(
            Vec3::splat(spot.scale),
            tilt * Quat::from_rotation_y(spot.rotation),
            spot.position,
        );
        props::place_with(renderer, fern, world_from_fern);
        placed_ferns += 1;
    }
    info!(trees, rocks = placed_rocks, ferns = placed_ferns, "island populated");
    Ok(())
}

/// Lanterns on posts around the lake shore and a campfire in the glade,
/// for the night. Returns the lights, marking the fire's as flickering, and
/// hands them to the renderer.
fn island_lights(
    device: &mut Device,
    renderer: &mut Renderer,
    terrain: &Terrain,
) -> Result<Vec<(Light, Flicker)>> {
    // A lantern's flame shows as a small glowing ball; the light's own ball
    // is a little larger so that the glass does not shadow it.
    const LANTERN_RADIUS: f32 = 0.1;
    const LANTERN_COLOR: Vec3 = vec3(1.0, 0.62, 0.28);
    const LANTERN_CANDELA: f32 = 60.0;
    const FIRE_RADIUS: f32 = 0.3;
    const FIRE_COLOR: Vec3 = vec3(1.0, 0.45, 0.14);
    const FIRE_CANDELA: f32 = 450.0;

    // The emitted radiance that makes a ball of radius `r` shine with
    // `candela` toward the viewer: intensity over its silhouette's area.
    let glow = |color: Vec3, candela: f32, r: f32| {
        (color * candela / (std::f32::consts::PI * r * r)).to_array()
    };
    let flame = renderer.add_mesh(device, &MeshData::sphere(LANTERN_RADIUS, 12))?;
    let flame_material = renderer.add_material(Material {
        base_color: [1.0, 0.8, 0.5, 1.0],
        emissive: glow(LANTERN_COLOR, LANTERN_CANDELA, LANTERN_RADIUS),
        ..Material::default()
    });
    let post = renderer.add_mesh(device, &MeshData::cuboid(vec3(0.05, 0.75, 0.05)))?;
    let wood = renderer.add_material(Material {
        base_color: [0.12, 0.08, 0.05, 1.0],
        roughness: 0.8,
        ..Material::default()
    });

    let mut lights = Vec::new();
    // Around the lake: walk out from its middle until the ground rises out
    // of the water, and stand a lantern a couple of meters up the bank.
    if let Some(lake) = terrain.lakes.first() {
        for step in 0..8 {
            let angle = step as f32 / 8.0 * std::f32::consts::TAU + 0.3;
            let direction = vec2(angle.cos(), angle.sin());
            let Some(shore) = (1..400)
                .map(|meters| lake.center + direction * meters as f32)
                .find(|xz| terrain.height(xz.x, xz.y) > lake.surface + 0.4)
            else {
                continue;
            };
            let at = shore + direction * 2.0;
            let ground = terrain.height(at.x, at.y);
            renderer.add_instance(
                post,
                wood,
                Mat4::from_translation(vec3(at.x, ground + 0.75, at.y)),
            );
            let position = vec3(at.x, ground + 1.62, at.y);
            renderer.add_instance(flame, flame_material, Mat4::from_translation(position));
            let light =
                Light::point(position, LANTERN_COLOR, LANTERN_CANDELA, LANTERN_RADIUS * 1.2);
            lights.push((light, Flicker::Steady));
        }
    }

    // The campfire in the glade the tour flies through, if a generated
    // terrain has dry land there.
    let glade = vec2(250.0, -670.0);
    let ground = terrain.height(glade.x, glade.y);
    if ground < 2.0 || terrain.water_height(glade.x, glade.y).is_some_and(|water| water > ground) {
        let plain: Vec<Light> = lights.iter().map(|&(light, _)| light).collect();
        renderer.set_lights(device, &plain)?;
        return Ok(lights);
    }
    let embers = renderer.add_mesh(device, &MeshData::sphere(FIRE_RADIUS, 16))?;
    let embers_material = renderer.add_material(Material {
        base_color: [1.0, 0.5, 0.2, 1.0],
        emissive: glow(FIRE_COLOR, FIRE_CANDELA, FIRE_RADIUS),
        ..Material::default()
    });
    let fire = vec3(glade.x, ground + 0.15, glade.y);
    renderer.add_instance(
        embers,
        embers_material,
        Mat4::from_scale_rotation_translation(vec3(1.0, 0.5, 1.0), Quat::IDENTITY, fire),
    );
    let light =
        Light::point(fire + vec3(0.0, 0.35, 0.0), FIRE_COLOR, FIRE_CANDELA, FIRE_RADIUS * 1.3);
    lights.push((light, Flicker::Fire));

    let plain: Vec<Light> = lights.iter().map(|&(light, _)| light).collect();
    for light in &plain {
        tracing::debug!(position = ?light.position, "light");
    }
    renderer.set_lights(device, &plain)?;
    Ok(lights)
}
