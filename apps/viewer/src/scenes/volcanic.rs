//! The volcanic island: an old, deeply eroded shield volcano with sea cliffs
//! and waterfalls on its windward side, and a young cone whose crater holds
//! a lava lake that spills a flow down to the sea. See
//! `TerrainDesc::volcanic_island`.

use std::path::Path;

use tarn::asset::{TextureCache, TextureOptions};
use tarn::prelude::*;
use tarn::props::{self, Prop};
use tarn::terrain::{Landform, ScatterRule, Terrain, TerrainDesc};
use tarn::world;
use tarn::{Effects, Emitter, EmitterKind, GROUND_KINDS, Lava, Waterfall};
use tracing::info;

use super::{Flicker, Foliage, Scene, load_props, roll};
use crate::tour::{Stop, Tour};

/// Forest climbs this high: tropical forest grows far above the temperate
/// tree line, up to where the trade-wind clouds stop.
pub(super) const TREE_LINE: f32 = 950.0;
/// Seed of the lava lake's bursts; its lights flare with them.
const BURST_SEED: u32 = 7;
/// Color of the light lava gives off.
const LAVA_LIGHT: Vec3 = vec3(1.0, 0.36, 0.1);

impl Scene {
    /// The volcanic island. Like [`Scene::island`], needs the Poly Haven
    /// assets in `asset_dir/polyhaven` and caches the generated terrain in
    /// `asset_dir/cache`.
    pub(crate) fn volcanic(
        device: &mut Device,
        renderer: &mut Renderer,
        asset_dir: &Path,
        compress: bool,
    ) -> Result<Self> {
        let terrain =
            world::cached_terrain(&TerrainDesc::volcanic_island(), &asset_dir.join("cache"))?;
        let foliage = Foliage::usual(Landform::Volcanic);
        Self::tropical(device, renderer, &terrain, &foliage, asset_dir, compress)
    }

    /// A scene dressed like [`Scene::volcanic`] (tropical ground, tree
    /// ferns, waterfalls, lava) on any terrain, generated or not, planted as
    /// `foliage` says.
    pub(crate) fn tropical(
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
        let mut layers = world::standard_ground_with(device, renderer, &polyhaven, &textures)?;
        tint_tropical(&mut layers);
        let mut landscape =
            world::landscape_from_terrain_with(terrain, layers, foliage.tree_line);
        foliage.thin_canopy(&mut landscape);
        // Nothing grows on fresh lava or around the active crater.
        let barren = Barren::new(terrain);
        let n = terrain.desc.resolution as usize;
        for (index, mask) in landscape.masks.iter_mut().enumerate() {
            let at = |i: usize| (i as f32 / (n - 1) as f32 - 0.5) * terrain.desc.world_size;
            if barren.contains(at(index % n), at(index / n)) {
                mask[3] = 0;
            }
        }
        landscape.canopy_distance = 900.0;
        renderer.set_landscape(device, &landscape)?;
        populate(device, renderer, terrain, &foliage, &barren, &polyhaven, &textures)?;

        let effects = terrain_effects(terrain);
        info!(
            waterfalls = effects.waterfalls.len(),
            lava = effects.lava.len(),
            emitters = effects.emitters.len(),
            "volcanic effects"
        );
        renderer.set_effects(device, &effects)?;
        let lights = lava_lights(terrain);
        let plain: Vec<Light> = lights.iter().map(|&(light, _)| light).collect();
        renderer.set_lights(device, &plain)?;

        let places = Places::find(terrain);
        info!(
            fall_lip = ?places.fall_lip,
            fall_foot = ?places.fall_foot,
            fall_view = ?places.fall_view,
            vent = ?places.vent,
            vent_radius = places.vent_radius,
            flow_end = ?places.flow.last(),
            summit = ?places.summit,
            "volcanic landmarks"
        );
        for fall in &terrain.waterfalls {
            tracing::debug!(lip = ?fall.points[0], foot = ?fall.points.last(), drop = fall.drop(), width = fall.width, "waterfall");
        }
        Ok(Self {
            camera: Camera::looking_at(places.fall_view, places.fall_middle),
            tour: Some(volcanic_tour(terrain, &places)),
            spinners: Vec::new(),
            lights,
        })
    }
}

/// The standard ground, recolored for a wet tropical island: lush green
/// grass and forest floor, cliffs of dark basalt furred with moss, black
/// rubble and red earth.
fn tint_tropical(layers: &mut [GroundLayer; GROUND_KINDS]) {
    layers[Ground::Grass as usize].tint = [0.5, 1.1, 0.4];
    layers[Ground::Forest as usize].tint = [0.42, 0.62, 0.3];
    layers[Ground::Cliff as usize].tint = [0.5, 0.58, 0.45];
    layers[Ground::Scree as usize].tint = [0.42, 0.42, 0.44];
    layers[Ground::Pebbles as usize].tint = [0.55, 0.55, 0.57];
    layers[Ground::Mud as usize].tint = [1.15, 0.72, 0.55];
}

/// Where nothing grows: on and beside the lava, and on the active cone's
/// summit around the crater.
struct Barren {
    /// One flag per cell of `CELL` meters.
    cells: Vec<bool>,
    side: usize,
    half: f32,
}

impl Barren {
    const CELL: f32 = 8.0;

    fn new(terrain: &Terrain) -> Self {
        let half = 0.5 * terrain.desc.world_size;
        let side = (terrain.desc.world_size / Self::CELL).ceil() as usize;
        let mut barren = Self { cells: vec![false; side * side], side, half };
        for vent in &terrain.vents {
            barren.stamp(vent.position.xz(), vent.radius + 260.0);
        }
        for flow in &terrain.lava_flows {
            for point in &flow.points {
                barren.stamp(point.xz(), 0.5 * flow.width + 30.0);
            }
        }
        barren
    }

    fn cell(&self, x: f32, z: f32) -> Option<usize> {
        let (cx, cz) = ((x + self.half) / Self::CELL, (z + self.half) / Self::CELL);
        let inside = (0.0..self.side as f32).contains(&cx) && (0.0..self.side as f32).contains(&cz);
        inside.then(|| cz as usize * self.side + cx as usize)
    }

    fn stamp(&mut self, center: Vec2, radius: f32) {
        let reach = (radius / Self::CELL).ceil() as i32 + 1;
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                let at = center + vec2(dx as f32, dz as f32) * Self::CELL;
                if at.distance(center) <= radius {
                    if let Some(cell) = self.cell(at.x, at.y) {
                        self.cells[cell] = true;
                    }
                }
            }
        }
    }

    fn contains(&self, x: f32, z: f32) -> bool {
        self.cell(x, z).is_some_and(|cell| self.cells[cell])
    }
}

/// Tree ferns under the forest, smaller ferns through it and out into the
/// open, and mossy rocks along the streams and the coast.
fn populate(
    device: &mut Device,
    renderer: &mut Renderer,
    terrain: &Terrain,
    foliage: &Foliage,
    barren: &Barren,
    polyhaven: &Path,
    textures: &TextureOptions,
) -> Result<()> {
    const MODELS: [&str; 4] = ["fern_02", "rock_moss_set_01", "rock_moss_set_02", "boulder_01"];
    info!("loading models");
    let paths: Vec<_> =
        MODELS.iter().map(|name| polyhaven.join(name).join(format!("{name}_2k.gltf"))).collect();
    let mut models = std::collections::HashMap::new();
    for (name, model) in MODELS.iter().zip(world::load_models(&paths)) {
        models.insert(*name, model?);
    }
    let density = |x: f32, z: f32| {
        if barren.contains(x, z) {
            0.0
        } else {
            world::forest_density_below(terrain, x, z, foliage.tree_line)
        }
    };

    let ferns = load_props(device, renderer, &mut models, "fern_02", &props::PLANTS, textures)?;
    let place_ferns = |renderer: &mut Renderer, rule: &ScatterRule, seed: u64, open: f32| {
        let mut placed = 0;
        if rule.density <= 0.0 {
            return placed;
        }
        for spot in terrain.scatter(rule, seed) {
            let (x, z) = (spot.position.x, spot.position.z);
            // Thick under the forest, a few out in the open.
            let here = density(x, z);
            if barren.contains(x, z) || roll(spot.position, 4.0 + seed as f32) > here.max(open) {
                continue;
            }
            let fern = &ferns[(roll(spot.position, 5.0) * ferns.len() as f32) as usize % ferns.len()];
            // Big ferns stand up straight; small ones follow the slope.
            let lean = if spot.scale > 2.0 { 0.25 } else { 1.0 };
            let tilt = Quat::from_rotation_arc(Vec3::Y, Vec3::Y.lerp(spot.normal, lean).normalize());
            let world_from_fern = Mat4::from_scale_rotation_translation(
                Vec3::splat(spot.scale),
                tilt * Quat::from_rotation_y(spot.rotation),
                spot.position,
            );
            props::place_with(renderer, fern, world_from_fern);
            placed += 1;
        }
        placed
    };
    // Tree ferns: the forest itself.
    let tree_ferns = place_ferns(
        renderer,
        &ScatterRule {
            min_altitude: 3.0,
            max_altitude: foliage.tree_line,
            max_slope: 40f32.to_radians(),
            density: 0.014 * foliage.forest,
            min_spacing: 2.6,
            min_water_distance: 3.0,
            min_scale: 2.6,
            max_scale: 4.4,
            ..ScatterRule::default()
        },
        41,
        0.0,
    );
    let undergrowth = place_ferns(
        renderer,
        &ScatterRule {
            min_altitude: 2.0,
            max_altitude: foliage.tree_line + 120.0,
            max_slope: 42f32.to_radians(),
            density: 0.03 * foliage.undergrowth,
            min_spacing: 0.8,
            cluster_scale: 14.0,
            cluster_threshold: 0.45,
            min_water_distance: 1.5,
            min_scale: 0.9,
            max_scale: 2.0,
            ..ScatterRule::default()
        },
        42,
        0.06 * foliage.undergrowth.min(1.0),
    );

    let mut rocks: Vec<Prop> = Vec::new();
    for name in ["rock_moss_set_01", "rock_moss_set_02", "boulder_01"] {
        rocks.extend(load_props(device, renderer, &mut models, name, &props::ROCKS, textures)?);
    }
    let mut placed_rocks = 0;
    let mut place_rocks = |renderer: &mut Renderer, rule: &ScatterRule, seed: u64, near_water: f32| {
        if foliage.rocks <= 0.0 {
            return;
        }
        let rule = ScatterRule { density: rule.density * foliage.rocks, ..rule.clone() };
        for spot in terrain.scatter(&rule, seed) {
            let (x, z) = (spot.position.x, spot.position.z);
            if near_water > 0.0 && world::shore_distance(terrain, x, z) > near_water {
                continue;
            }
            let rock = &rocks[(roll(spot.position, 3.0) * rocks.len() as f32) as usize % rocks.len()];
            let tilt = Quat::from_rotation_arc(Vec3::Y, spot.normal.lerp(Vec3::Y, 0.4).normalize());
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
    // Boulders along the streams, around the plunge pools and on the coast.
    place_rocks(
        renderer,
        &ScatterRule {
            min_altitude: 0.3,
            max_slope: 42f32.to_radians(),
            density: 0.03,
            min_spacing: 1.2,
            cluster_scale: 25.0,
            cluster_threshold: 0.5,
            min_scale: 0.4,
            max_scale: 1.8,
            ..ScatterRule::default()
        },
        23,
        8.0,
    );
    // Loose groups over the hills.
    place_rocks(
        renderer,
        &ScatterRule {
            min_altitude: 1.5,
            max_slope: 38f32.to_radians(),
            density: 0.002,
            min_spacing: 1.5,
            cluster_scale: 70.0,
            cluster_threshold: 0.6,
            min_scale: 0.5,
            max_scale: 2.0,
            ..ScatterRule::default()
        },
        21,
        0.0,
    );
    info!(tree_ferns, undergrowth, rocks = placed_rocks, "volcanic island populated");
    Ok(())
}

/// Waterfalls with spray at their feet, the lava lake with its smoke and
/// bursts, and the lava flow with steam where it reaches the sea.
pub(super) fn terrain_effects(terrain: &Terrain) -> Effects {
    let mut effects = Effects::default();
    for (index, fall) in terrain.waterfalls.iter().enumerate() {
        effects.waterfalls.push(Waterfall {
            points: fall.points.clone(),
            width: fall.width,
            speed: fall.speed,
        });
        if let Some(&foot) = fall.points.last() {
            effects.emitters.push(Emitter {
                kind: EmitterKind::Mist,
                position: foot,
                radius: (1.5 * fall.width).max(6.0),
                strength: (fall.drop() / 60.0).clamp(0.3, 2.0),
                seed: 100 + index as u32,
            });
        }
    }
    for vent in &terrain.vents {
        effects.lava.push(Lava::Lake { center: vent.position, radius: vent.radius });
        effects.emitters.push(Emitter {
            kind: EmitterKind::Smoke,
            position: vent.position,
            radius: 0.6 * vent.radius,
            strength: 1.0,
            seed: 1,
        });
        effects.emitters.push(Emitter {
            kind: EmitterKind::LavaBursts,
            position: vent.position,
            radius: 0.5 * vent.radius,
            strength: 1.0,
            seed: BURST_SEED,
        });
    }
    let sea = terrain.desc.sea_level;
    for (index, flow) in terrain.lava_flows.iter().enumerate() {
        effects.lava.push(Lava::Flow { points: flow.points.clone(), width: flow.width });
        if let Some(&end) = flow.points.last().filter(|end| end.y <= sea + 1.0) {
            effects.emitters.push(Emitter {
                kind: EmitterKind::Steam,
                position: vec3(end.x, sea, end.z),
                radius: 30.0,
                strength: 1.0,
                seed: 3 + index as u32,
            });
        }
    }
    effects
}

/// Lights for the glow of the lava: one over the lake, flaring with its
/// bursts, and a string of them down the flow.
fn lava_lights(terrain: &Terrain) -> Vec<(Light, Flicker)> {
    use std::f32::consts::PI;
    let mut lights = Vec::new();
    for vent in &terrain.vents {
        // A lake of mostly crusted lava averages a few hundred nits; as a
        // light, that is its area times that.
        let intensity = 250.0 * PI * vent.radius * vent.radius;
        let position = vent.position + Vec3::Y * (0.15 * vent.radius).max(15.0);
        let mut light =
            Light::point(position, LAVA_LIGHT, intensity, (0.2 * vent.radius).min(40.0));
        // By its brightness it would reach across the whole island, and
        // every shadow ray toward it would cross kilometers of forest. Its
        // light matters on the crater and the cone; the plume's glow is
        // drawn by the particles themselves.
        light.range = vent.radius + 600.0;
        lights.push((light, Flicker::Lava(BURST_SEED, 1.5)));
    }
    const SPACING: f32 = 120.0;
    for flow in &terrain.lava_flows {
        let mut since = SPACING * 0.5;
        for pair in flow.points.windows(2) {
            since += pair[0].distance(pair[1]);
            if since < SPACING {
                continue;
            }
            since = 0.0;
            let intensity = 150.0 * flow.width * SPACING;
            let mut light = Light::point(pair[1] + Vec3::Y * 5.0, LAVA_LIGHT, intensity, 3.0);
            light.range = 120.0;
            lights.push((light, Flicker::Lava(BURST_SEED, 0.0)));
        }
    }
    lights
}

/// Landmarks the camera and the tour are placed by.
struct Places {
    /// The biggest waterfall: a view of it from out in front, and the
    /// middle of its drop.
    fall_view: Vec3,
    fall_middle: Vec3,
    fall_lip: Vec3,
    fall_foot: Vec3,
    /// Horizontal direction the biggest fall faces.
    fall_facing: Vec2,
    /// Highest point of the island.
    summit: Vec3,
    /// Center of the lava lake's surface, and its radius.
    vent: Vec3,
    vent_radius: f32,
    /// The lava flow's course, from the crater to the sea.
    flow: Vec<Vec3>,
}

impl Places {
    fn find(terrain: &Terrain) -> Self {
        let surface = |x: f32, z: f32| surface_height(terrain, x, z);
        let half = terrain.desc.world_size * 0.45;
        let peak = (0..128 * 128)
            .map(|index| vec2((index % 128) as f32, (index / 128) as f32) / 127.0 * 2.0 * half - half)
            .max_by(|a, b| terrain.height(a.x, a.y).total_cmp(&terrain.height(b.x, b.y)))
            .unwrap_or(Vec2::ZERO);
        let summit = vec3(peak.x, terrain.height(peak.x, peak.y), peak.y);
        let (vent, vent_radius) = terrain
            .vents
            .first()
            .map_or((summit, 50.0), |vent| (vent.position, vent.radius));
        let flow = terrain.lava_flows.first().map_or_else(Vec::new, |flow| flow.points.clone());

        // The tallest fall that really falls: some are long cascades down a
        // mountainside, which make a poor centerpiece.
        let run = |fall: &tarn::terrain::Waterfall| {
            let (lip, foot) = (fall.points[0], fall.points[fall.points.len() - 1]);
            lip.xz().distance(foot.xz())
        };
        let fall = terrain
            .waterfalls
            .iter()
            .filter(|fall| fall.points.len() >= 2 && run(fall) < 0.6 * fall.drop())
            .max_by(|a, b| a.drop().total_cmp(&b.drop()))
            .or_else(|| {
                terrain.waterfalls.iter().filter(|fall| fall.points.len() >= 2).max_by(|a, b| {
                    (a.drop() / run(a).max(1.0)).total_cmp(&(b.drop() / run(b).max(1.0)))
                })
            });
        let (fall_lip, fall_foot, fall_middle) = match fall {
            Some(fall) => (
                fall.points[0],
                fall.points[fall.points.len() - 1],
                fall.points[fall.points.len() / 2],
            ),
            None => (summit, summit, summit),
        };
        // Falls face away from the rock they leave; when one drops nearly
        // straight down, away from the summit will do.
        let fall_facing = (fall_foot - fall_lip)
            .xz()
            .try_normalize()
            .filter(|_| fall_foot.xz().distance(fall_lip.xz()) > 5.0)
            .or_else(|| (fall_foot.xz() - peak).try_normalize())
            .unwrap_or(Vec2::X);
        let drop = fall_lip.y - fall_foot.y;
        let eye = fall_foot.xz() + fall_facing * (220.0 + 0.8 * drop);
        let fall_view =
            vec3(eye.x, (surface(eye.x, eye.y) + 40.0).max(fall_foot.y + 0.3 * drop), eye.y);
        Self {
            fall_view,
            fall_middle,
            fall_lip,
            fall_foot,
            fall_facing,
            summit,
            vent,
            vent_radius,
            flow,
        }
    }
}

/// The surface under a point: land, river, lake or sea.
fn surface_height(terrain: &Terrain, x: f32, z: f32) -> f32 {
    let land = terrain.height(x, z);
    terrain.water_height(x, z).map_or(land, |water| water.max(land)).max(terrain.desc.sea_level)
}

/// The guided flight: along the windward sea cliffs at dawn, in to the
/// biggest waterfall, up over the cliffs to the crater and its lava lake,
/// down the lava flow to where it meets the sea at sunset, and out to sea
/// to watch the volcano glow at night.
fn volcanic_tour(terrain: &Terrain, places: &Places) -> Tour {
    let surface = |x: f32, z: f32| surface_height(terrain, x, z);
    let above = |xz: Vec2, height: f32| vec3(xz.x, surface(xz.x, xz.y) + height, xz.y);
    let stop = |position, target, hour, seconds| Stop { position, target, hour, seconds };
    let facing = places.fall_facing;
    let across = vec2(-facing.y, facing.x);
    let foot = places.fall_foot.xz();
    let lip = places.fall_lip.xz();
    let vent = places.vent.xz();
    let summit = places.summit.xz();
    // From the summit out to the young cone, and on past it.
    let toward_cone = (vent - summit).normalize_or(Vec2::X);

    // The flow: a point a fraction of the way down it, and its end.
    let along_flow = |fraction: f32| match places.flow.len() {
        0 => places.vent,
        count => places.flow[((count - 1) as f32 * fraction) as usize],
    };
    let flow_end = along_flow(1.0);
    let flow_heading = (flow_end - along_flow(0.85)).xz().normalize_or(toward_cone);
    let flow_side = vec2(-flow_heading.y, flow_heading.x);

    let stops = vec![
        // Out at sea in front of the cliffs at dawn.
        stop(
            above(foot + facing * 1600.0 + across * 500.0, 45.0),
            places.fall_middle,
            6.0,
            12.0,
        ),
        // Toward the biggest waterfall.
        stop(places.fall_view, places.fall_middle, 7.2, 12.0),
        // Close beside it, spray drifting past.
        stop(
            above(foot + facing * 110.0 + across * 60.0, 25.0),
            places.fall_middle,
            8.4,
            11.0,
        ),
        // Up the curtain and over the lip.
        stop(
            above(lip + facing * 60.0, 60.0),
            above(lip - facing * 400.0, 0.0),
            9.6,
            11.0,
        ),
        // Across the old volcano toward the smoking cone.
        stop(
            above(summit + across * 300.0, 160.0),
            places.vent + Vec3::Y * 150.0,
            11.5,
            13.0,
        ),
        // Over the crater rim, looking down onto the lava lake.
        stop(
            above(vent - toward_cone * (places.vent_radius + 260.0), 140.0),
            places.vent,
            14.0,
            14.0,
        ),
        // Down along the lava flow.
        stop(
            above(along_flow(0.35).xz() + flow_side * 140.0, 70.0),
            along_flow(0.7),
            16.5,
            12.0,
        ),
        // Where the lava meets the sea, at sunset.
        stop(
            above(flow_end.xz() + flow_heading * 320.0 + flow_side * 160.0, 35.0),
            flow_end + Vec3::Y * 15.0,
            18.7,
            13.0,
        ),
        // Out to sea at night, the volcano glowing.
        stop(
            above(flow_end.xz() + flow_heading * 1600.0 - flow_side * 400.0, 90.0),
            places.vent + Vec3::Y * 100.0,
            21.5,
            14.0,
        ),
    ];
    Tour::new(stops, |x, z| surface(x, z) + 4.0, 6.0)
}
