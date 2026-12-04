//! Built-in scenes.

use std::path::Path;

use tarn::prelude::*;
use tarn::props::{self, Prop};
use tarn::terrain::{ScatterRule, Terrain, TerrainDesc};
use tarn::world;
use tracing::info;

use crate::tour::{Stop, Tour};

/// A scene the viewer can show: what is in it and where the camera starts.
pub(crate) struct Scene {
    /// Initial camera.
    pub(crate) camera: Camera,
    /// A guided flight around the scene, if it has one.
    pub(crate) tour: Option<Tour>,
    /// Instances that turn over time, with their position and turn rate in
    /// radians per second.
    spinners: Vec<(InstanceId, Vec3, f32)>,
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
        })
    }

    /// The demo landscape: a mountainous island with a river and a lake,
    /// surrounded by sea.
    ///
    /// Needs the Poly Haven assets in `asset_dir/polyhaven` (`cargo xtask
    /// assets` downloads them). The terrain is generated on the first run
    /// and cached in `asset_dir/cache`.
    pub(crate) fn island(
        device: &mut Device,
        renderer: &mut Renderer,
        asset_dir: &Path,
    ) -> Result<Self> {
        let terrain = world::cached_terrain(&TerrainDesc::default(), &asset_dir.join("cache"))?;
        let layers = world::standard_ground(device, renderer, &asset_dir.join("polyhaven"))?;
        let mut landscape = world::landscape_from_terrain(&terrain, layers);
        // Trees are drawn out to about this far; beyond it the ground takes
        // on the color of the forest.
        landscape.canopy_distance = 1300.0;
        renderer.set_landscape(device, &landscape)?;
        populate_island(device, renderer, &terrain, &asset_dir.join("polyhaven"))?;
        info!("island ready");

        // Start on the hills above the lake, looking down the valley to the sea.
        let lake = terrain.lakes.first().map_or(Vec2::ZERO, |lake| lake.center);
        let eye = vec2(lake.x + 520.0, lake.y - 420.0);
        let position = vec3(eye.x, terrain.height(eye.x, eye.y) + 60.0, eye.y);
        let target = vec3(lake.x - 200.0, terrain.height(lake.x, lake.y), lake.y + 200.0);
        Ok(Self {
            camera: Camera::looking_at(position, target),
            tour: Some(island_tour(&terrain)),
            spinners: Vec::new(),
        })
    }

    /// Advances the scene's animation to `time` seconds.
    pub(crate) fn update(&mut self, renderer: &mut Renderer, time: f32) {
        for &(instance, position, rate) in &self.spinners {
            let rotation =
                Quat::from_rotation_y(time * rate) * Quat::from_rotation_x(time * rate * 0.7);
            renderer.set_transform(instance, Mat4::from_rotation_translation(rotation, position));
        }
    }
}

/// The guided flight around the island: in from the sea at sunrise, up the
/// river to the lake, through the forest, over the mountains and back out.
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
    let stop = |position, target, sun_elevation, seconds| Stop {
        position,
        target,
        sun_elevation,
        seconds,
    };
    let stops = vec![
        // Out at sea, the island on the horizon.
        stop(vec3(-1700.0, 6.0, 2100.0), vec3(0.0, 250.0, 0.0), 9.0, 11.0),
        // Into the bay.
        stop(
            above(mouth.x - 230.0, mouth.y + 210.0, 12.0),
            above(mouth.x, mouth.y, 0.0),
            15.0,
            9.0,
        ),
        // Low over the river mouth, then up the river toward the lake.
        stop(
            above(upstream(0.04).x, upstream(0.04).y, 8.0),
            above(upstream(0.3).x, upstream(0.3).y, 2.0),
            20.0,
            8.0,
        ),
        stop(
            above(upstream(0.35).x, upstream(0.35).y, 9.0),
            above(upstream(0.62).x, upstream(0.62).y, 2.0),
            25.0,
            8.0,
        ),
        stop(
            above(upstream(0.7).x, upstream(0.7).y, 10.0),
            above(upstream(1.0).x, upstream(1.0).y, 2.0),
            29.0,
            8.0,
        ),
        // Out over the lake, the mountains ahead.
        stop(
            above(lake.x - 150.0, lake.y + 90.0, 10.0),
            vec3(lake.x + 830.0, 520.0, lake.y - 630.0),
            33.0,
            10.0,
        ),
        // Down among the trees.
        stop(above(glade.x, glade.y, 4.0), above(290.0, -720.0, 3.5), 38.0, 9.0),
        // Up over the forest.
        stop(vec3(100.0, 190.0, -500.0), vec3(300.0, 100.0, -700.0), 42.0, 10.0),
        // High among the peaks, the whole valley below.
        stop(above(1250.0, -1050.0, 240.0), above(lake.x, lake.y, 0.0), 40.0, 12.0),
        // Back down the valley toward the sea as the day ends.
        stop(
            above(lake.x - 250.0, lake.y + 330.0, 260.0),
            above(mouth.x, mouth.y, 0.0),
            24.0,
            11.0,
        ),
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
) -> Result<Vec<Prop>> {
    let model = models
        .remove(name)
        .ok_or_else(|| Error::Asset(format!("the model `{name}` was not loaded")))?;
    props::upload(device, renderer, &model, detail)
}

/// Covers the island with forest, rocks and undergrowth.
fn populate_island(
    device: &mut Device,
    renderer: &mut Renderer,
    terrain: &Terrain,
    polyhaven: &Path,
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
    let firs = load_props(device, renderer, &mut models, "fir_sapling_medium", &props::TREES)?;
    let rule = ScatterRule {
        min_altitude: 3.0,
        max_altitude: world::TREE_LINE,
        max_slope: 34f32.to_radians(),
        density: 0.02,
        min_spacing: 3.2,
        min_water_distance: 4.0,
        // The scans are of young trees; the forest is grown.
        min_scale: 1.5,
        max_scale: 2.5,
        ..ScatterRule::default()
    };
    let mut trees = 0;
    for spot in terrain.scatter(&rule, 11) {
        let density = world::forest_density(terrain, spot.position.x, spot.position.z);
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
        rocks.extend(load_props(device, renderer, &mut models, name, &props::ROCKS)?);
    }
    let mut placed_rocks = 0;
    let mut place_rocks =
        |renderer: &mut Renderer, rule: &ScatterRule, seed: u64, near_water: f32| {
            for spot in terrain.scatter(rule, seed) {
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
            min_altitude: world::TREE_LINE - 40.0,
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
    let ferns = load_props(device, renderer, &mut models, "fern_02", &props::PLANTS)?;
    let rule = ScatterRule {
        min_altitude: 3.0,
        max_altitude: world::TREE_LINE,
        max_slope: 32f32.to_radians(),
        density: 0.03,
        min_spacing: 0.8,
        cluster_scale: 14.0,
        cluster_threshold: 0.45,
        min_water_distance: 2.0,
        min_scale: 0.9,
        max_scale: 2.0,
        ..ScatterRule::default()
    };
    let mut placed_ferns = 0;
    for spot in terrain.scatter(&rule, 31) {
        let density = world::forest_density(terrain, spot.position.x, spot.position.z);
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
