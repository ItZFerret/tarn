//! Generates the default terrain and writes PNG previews of it, so the
//! landscape can be judged without starting the renderer.
//!
//! ```text
//! cargo run -p tarn_terrain --example preview
//! ```
//!
//! Images go to `captures/terrain/` in the workspace root (git-ignored):
//!
//! - `relief.png`: hill-shaded map colored by height, with water in blue.
//! - `relief_lake.png`: the same at full resolution around the lake.
//! - `wetness.png`, `sediment.png`: the material masks.
//! - `flow_accumulation.png`: drained area on a logarithmic scale.
//! - `oblique_coast.png`, `oblique_valley.png`, `oblique_lake.png`,
//!   `oblique_shore.png`: software-rendered perspective views.
//!
//! Pass a seed as the first argument to preview another landscape. Three
//! more numbers, `x z half_extent` in meters, also write a close-up of that
//! square to `relief_crop.png`. Put `volcanic` first to preview the volcanic
//! island instead (`preview volcanic [seed [x z half_extent]]`); its relief
//! maps mark waterfalls in white and lava in orange.

use glam::{Vec2, Vec3, Vec3Swizzles};
use image::{Rgb, RgbImage};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tarn_terrain::{SEA_LEVEL, Terrain, TerrainDesc};

/// Direction toward the sun used for all shading.
const SUN: Vec3 = Vec3::new(-0.62, 0.52, 0.34);

fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn to_rgb(color: Vec3) -> Rgb<u8> {
    let c = color.clamp(Vec3::ZERO, Vec3::ONE).powf(1.0 / 2.2) * 255.0;
    Rgb([c.x as u8, c.y as u8, c.z as u8])
}

/// Color of dry ground from its height, steepness and material masks.
fn ground_color(terrain: &Terrain, x: f32, z: f32, max_height: f32) -> Vec3 {
    let height = terrain.height(x, z);
    let slope = terrain.slope(x, z);
    let i = sample_index(terrain, x, z);
    let grass =
        mix(Vec3::new(0.16, 0.27, 0.07), Vec3::new(0.30, 0.30, 0.12), height / (0.45 * max_height));
    let rock = Vec3::new(0.30, 0.28, 0.26);
    let gravel = Vec3::new(0.46, 0.41, 0.33);
    let sand = Vec3::new(0.66, 0.58, 0.40);
    let snow = Vec3::new(0.90, 0.92, 0.95);
    let mut color = mix(grass, rock, (slope.to_degrees() - 28.0) / 12.0);
    color = mix(color, rock, (height - 0.5 * max_height) / (0.2 * max_height));
    color = mix(color, gravel, terrain.sediment[i] * 0.8);
    color = mix(color, sand, terrain.sediment[i] * (1.0 - (height - 1.0) / 4.0));
    let snow_line = ((height - 0.78 * max_height) / (0.06 * max_height)).clamp(0.0, 1.0);
    color = mix(color, snow, snow_line * (1.0 - (slope.to_degrees() - 40.0) / 15.0));
    color * (1.0 - 0.35 * terrain.wetness[i])
}

fn sample_index(terrain: &Terrain, x: f32, z: f32) -> usize {
    let n = terrain.desc.resolution as usize;
    let to_cell = |v: f32| {
        let cells = (v / terrain.desc.world_size + 0.5) * (n - 1) as f32;
        cells.round().clamp(0.0, (n - 1) as f32) as usize
    };
    to_cell(z) * n + to_cell(x)
}

/// Top-down hill-shaded relief of the square `center +- half_extent`.
fn relief(terrain: &Terrain, center: Vec2, half_extent: f32, size: u32) -> RgbImage {
    let max_height = terrain.desc.max_height;
    let mut pixels = vec![Rgb([0u8; 3]); (size * size) as usize];
    pixels.par_chunks_mut(size as usize).enumerate().for_each(|(row, line)| {
        for (column, pixel) in line.iter_mut().enumerate() {
            let uv = Vec2::new(column as f32 + 0.5, row as f32 + 0.5) / size as f32;
            let p = center + (uv * 2.0 - 1.0) * half_extent;
            let ground = terrain.height(p.x, p.y);
            let shade = 0.35 + 0.75 * terrain.normal(p.x, p.y).dot(SUN.normalize()).max(0.0);
            let color = match terrain.water_height(p.x, p.y) {
                Some(surface) if surface > SEA_LEVEL => mix(
                    Vec3::new(0.10, 0.42, 0.80),
                    Vec3::new(0.02, 0.12, 0.45),
                    (surface - ground) / 6.0,
                ),
                Some(_) => {
                    mix(Vec3::new(0.25, 0.55, 0.62), Vec3::new(0.02, 0.08, 0.22), -ground / 60.0)
                }
                None => ground_color(terrain, p.x, p.y, max_height) * shade,
            };
            *pixel = to_rgb(color);
        }
    });
    image_from(pixels, size, size)
}

/// Marks the waterfalls (white) and lava (orange) on a relief map of the
/// square `center +- half_extent`.
fn mark_features(image: &mut RgbImage, terrain: &Terrain, center: Vec2, half_extent: f32) {
    let size = image.width() as f32;
    let mut dot = |p: Vec3, color: Rgb<u8>| {
        let uv = ((p.xz() - center) / half_extent + 1.0) * 0.5 * size;
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (x, z) = (uv.x as i64 + dx, uv.y as i64 + dz);
            if (0..size as i64).contains(&x) && (0..size as i64).contains(&z) {
                image.put_pixel(x as u32, z as u32, color);
            }
        }
    };
    for lava in &terrain.lava_flows {
        lava.points.iter().for_each(|&p| dot(p, Rgb([255, 110, 20])));
    }
    for vent in &terrain.vents {
        for k in 0..64 {
            let angle = k as f32 / 64.0 * std::f32::consts::TAU;
            let p = vent.position + Vec3::new(angle.cos(), 0.0, angle.sin()) * vent.radius;
            dot(p, Rgb([255, 60, 0]));
        }
    }
    for fall in &terrain.waterfalls {
        fall.points.iter().for_each(|&p| dot(p, Rgb([255, 255, 255])));
    }
}

/// A grayscale image of one per-sample layer, resized to `size`.
fn layer(terrain: &Terrain, size: u32, value: impl Fn(usize) -> f32 + Sync) -> RgbImage {
    let world = terrain.desc.world_size;
    let mut pixels = vec![Rgb([0u8; 3]); (size * size) as usize];
    pixels.par_chunks_mut(size as usize).enumerate().for_each(|(row, line)| {
        for (column, pixel) in line.iter_mut().enumerate() {
            let uv = Vec2::new(column as f32 + 0.5, row as f32 + 0.5) / size as f32;
            let p = (uv - 0.5) * world;
            let v = (value(sample_index(terrain, p.x, p.y)).clamp(0.0, 1.0) * 255.0) as u8;
            *pixel = Rgb([v, v, v]);
        }
    });
    image_from(pixels, size, size)
}

fn image_from(pixels: Vec<Rgb<u8>>, width: u32, height: u32) -> RgbImage {
    let raw: Vec<u8> = pixels.iter().flat_map(|pixel| pixel.0).collect();
    RgbImage::from_raw(width, height, raw).expect("pixel buffer matches the image size")
}

/// Height of whatever a ray would hit at `(x, z)`: water surface or
/// ground. Outside the map there is only sea.
fn top(terrain: &Terrain, x: f32, z: f32) -> (f32, bool) {
    let half = terrain.desc.world_size * 0.5;
    if x.abs() > half || z.abs() > half {
        return (SEA_LEVEL, true);
    }
    match terrain.water_height(x, z) {
        Some(surface) => (surface, true),
        None => (terrain.height(x, z), false),
    }
}

/// Marches a ray over the terrain. Returns the distance to the first hit.
fn march(terrain: &Terrain, origin: Vec3, dir: Vec3, far: f32) -> Option<f32> {
    let ceiling = terrain.desc.max_height * 1.1;
    let (mut t, mut previous) = (1.0f32, 0.0f32);
    while t < far {
        let p = origin + dir * t;
        if p.y > ceiling && dir.y >= 0.0 {
            return None;
        }
        let (surface, _) = top(terrain, p.x, p.z);
        if p.y < surface {
            let (mut low, mut high) = (previous, t);
            for _ in 0..8 {
                let middle = 0.5 * (low + high);
                let q = origin + dir * middle;
                if q.y < top(terrain, q.x, q.z).0 { high = middle } else { low = middle }
            }
            return Some(high);
        }
        previous = t;
        t += ((p.y - surface) * 0.3).max(1.0 + t * 0.003);
    }
    None
}

/// A perspective view from `eye` toward `target`.
fn oblique(terrain: &Terrain, eye: Vec3, target: Vec3, width: u32, height: u32) -> RgbImage {
    let forward = (target - eye).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    let sun = SUN.normalize();
    let sky =
        |dir: Vec3| mix(Vec3::new(0.70, 0.80, 0.92), Vec3::new(0.25, 0.45, 0.80), dir.y * 2.0);
    let max_height = terrain.desc.max_height;
    let mut pixels = vec![Rgb([0u8; 3]); (width * height) as usize];
    pixels.par_chunks_mut(width as usize).enumerate().for_each(|(row, line)| {
        for (column, pixel) in line.iter_mut().enumerate() {
            let sx = (column as f32 + 0.5) / width as f32 * 2.0 - 1.0;
            let sy = 1.0 - (row as f32 + 0.5) / height as f32 * 2.0;
            let aspect = width as f32 / height as f32;
            let dir = (forward + right * sx * 0.6 * aspect + up * sy * 0.6).normalize();
            let Some(t) = march(terrain, eye, dir, 16000.0) else {
                *pixel = to_rgb(sky(dir));
                continue;
            };
            let p = eye + dir * t;
            let (_, wet) = top(terrain, p.x, p.z);
            let lit = march(terrain, p + Vec3::Y * 0.5, sun, 4000.0).is_none();
            let color = if wet {
                let depth = (p.y - terrain.height(p.x, p.z)).max(0.0);
                let body =
                    mix(Vec3::new(0.10, 0.30, 0.34), Vec3::new(0.01, 0.06, 0.14), depth / 12.0);
                let fresnel = (1.0 - dir.y.abs()).powi(5);
                mix(body, sky(Vec3::new(dir.x, -dir.y, dir.z)), 0.1 + 0.6 * fresnel)
                    * if lit { 1.0 } else { 0.7 }
            } else {
                let normal = terrain.normal(p.x, p.z);
                let direct = if lit { normal.dot(sun).max(0.0) } else { 0.0 };
                ground_color(terrain, p.x, p.z, max_height) * (0.25 + 1.0 * direct)
            };
            *pixel = to_rgb(mix(color, sky(dir), 1.0 - (-t / 30000.0).exp()));
        }
    });
    image_from(pixels, width, height)
}

fn save(image: &RgbImage, dir: &Path, name: &str) {
    let path = dir.join(name);
    image.save(&path).expect("write preview image");
    println!("wrote {}", path.display());
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let volcanic = args.first().is_some_and(|arg| arg == "volcanic");
    if volcanic {
        args.remove(0);
    }
    let base = if volcanic { TerrainDesc::volcanic_island() } else { TerrainDesc::default() };
    let seed = args.first().and_then(|arg| arg.parse().ok());
    let desc = TerrainDesc { seed: seed.unwrap_or(base.seed), ..base };
    let out: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/terrain");
    std::fs::create_dir_all(&out).expect("create output directory");

    let start = Instant::now();
    let mut stage_start = start;
    let mut stage_name = String::new();
    let terrain = Terrain::generate_with_progress(&desc, &mut |stage| {
        if !stage_name.is_empty() {
            println!("  {stage_name:<20} {:6.2} s", stage_start.elapsed().as_secs_f32());
        }
        stage_name = stage.to_owned();
        stage_start = Instant::now();
    });
    println!("  {stage_name:<20} {:6.2} s", stage_start.elapsed().as_secs_f32());
    println!("generated seed {} in {:.2} s", desc.seed, start.elapsed().as_secs_f32());

    // Statistics.
    let (low, high) = terrain
        .heights
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), &h| (low.min(h), high.max(h)));
    let land = terrain.heights.iter().filter(|&&h| h > SEA_LEVEL).count();
    println!("height range      {low:.1} .. {high:.1} m");
    let catchment = terrain.flow_accumulation.iter().copied().fold(0.0, f32::max);
    println!("largest catchment {:.2} km2", catchment / 1.0e6);
    println!("land fraction     {:.1} %", 100.0 * land as f32 / terrain.heights.len() as f32);
    for (index, river) in terrain.rivers.iter().enumerate() {
        let length: f32 =
            river.points.windows(2).map(|pair| pair[0].position.distance(pair[1].position)).sum();
        let (first, last) = (river.points[0], river.points[river.points.len() - 1]);
        let dry = river
            .points
            .iter()
            .filter(|point| terrain.water_height(point.position.x, point.position.z).is_none())
            .count();
        let rising = river.points.windows(2).filter(|p| p[1].position.y > p[0].position.y).count();
        println!(
            "river {index}: {length:.0} m, from ({:.0}, {:.0}) at {:.1} m to ({:.0}, {:.0}) at \
             {:.1} m, width {:.1}..{:.1} m, {dry} dry points, {rising} rising steps",
            first.position.x,
            first.position.z,
            first.position.y,
            last.position.x,
            last.position.z,
            last.position.y,
            first.width,
            last.width,
        );
    }
    for lake in &terrain.lakes {
        println!(
            "lake: surface {:.2} m, area {:.0} m2, center ({:.0}, {:.0}), max depth {:.1} m",
            lake.surface, lake.area, lake.center.x, lake.center.y, lake.max_depth
        );
    }
    for fall in &terrain.waterfalls {
        let top = fall.points[0];
        println!(
            "waterfall: {:.0} m drop at ({:.0}, {:.0}) from {:.0} m, width {:.1} m, {} points{}",
            fall.drop(),
            top.x,
            top.z,
            top.y,
            fall.width,
            fall.points.len(),
            if fall.into_sea { ", into the sea" } else { "" }
        );
    }
    for vent in &terrain.vents {
        let p = vent.position;
        println!("vent: lava at {:.0} m, ({:.0}, {:.0}), radius {:.0} m", p.y, p.x, p.z, vent.radius);
    }
    for lava in &terrain.lava_flows {
        let (first, last) = (lava.points[0], lava.points[lava.points.len() - 1]);
        println!(
            "lava flow: {} points from {:.0} m at ({:.0}, {:.0}) to {:.0} m at ({:.0}, {:.0})",
            lava.points.len(),
            first.y,
            first.x,
            first.z,
            last.y,
            last.x,
            last.z
        );
    }

    if volcanic {
        // Height profiles out from the highest point, every 200 m.
        let n = terrain.desc.resolution as usize;
        let top = (0..terrain.heights.len())
            .max_by(|&a, &b| terrain.heights[a].total_cmp(&terrain.heights[b]))
            .unwrap_or(0);
        let cell = terrain.desc.cell_size();
        let origin = Vec2::new(
            (top % n) as f32 * cell - 0.5 * desc.world_size,
            (top / n) as f32 * cell - 0.5 * desc.world_size,
        );
        for (name, angle) in [("NE", -45.0f32), ("SE", 45.0), ("SW", 135.0), ("NW", -135.0)] {
            let dir = Vec2::from_angle(angle.to_radians());
            let heights: Vec<String> = (0..20)
                .map(|k| origin + dir * (k as f32 * 200.0))
                .map(|p| format!("{:.0}", terrain.height(p.x, p.y)))
                .collect();
            println!("profile {name} from ({:.0}, {:.0}): {}", origin.x, origin.y, heights.join(" "));
        }
    }

    // Images.
    let half = desc.world_size * 0.5;
    let mut map = relief(&terrain, Vec2::ZERO, half, 1400);
    mark_features(&mut map, &terrain, Vec2::ZERO, half);
    save(&map, &out, "relief.png");
    let focus =
        terrain.lakes.iter().max_by(|a, b| a.area.total_cmp(&b.area)).map(|lake| lake.center);
    let focus = focus.unwrap_or(Vec2::ZERO);
    save(&relief(&terrain, focus, 700.0, 1000), &out, "relief_lake.png");
    // Optional close-up: `preview <seed> <x> <z> <half extent>`.
    let numbers: Vec<f32> = args.iter().skip(1).filter_map(|arg| arg.parse().ok()).collect();
    if let [x, z, extent] = numbers[..] {
        let mut crop = relief(&terrain, Vec2::new(x, z), extent, 1000);
        mark_features(&mut crop, &terrain, Vec2::new(x, z), extent);
        save(&crop, &out, "relief_crop.png");
    }
    save(&layer(&terrain, 1024, |i| terrain.wetness[i]), &out, "wetness.png");
    save(&layer(&terrain, 1024, |i| terrain.sediment[i]), &out, "sediment.png");
    let accumulation = |i: usize| (terrain.flow_accumulation[i].max(1.0).log10() - 1.0) / 6.5;
    save(&layer(&terrain, 1024, accumulation), &out, "flow_accumulation.png");

    let (w, h) = (1200, 675);
    if volcanic {
        // The windward cliffs from the sea, and the active cone.
        let eye = Vec3::new(0.42 * desc.world_size, 260.0, -0.36 * desc.world_size);
        let target = Vec3::new(-0.05 * desc.world_size, 400.0, 0.0);
        save(&oblique(&terrain, eye, target, w, h), &out, "oblique_cliffs.png");
        if let Some(vent) = terrain.vents.first() {
            let eye = vent.position + Vec3::new(-900.0, 350.0, -700.0);
            save(&oblique(&terrain, eye, vent.position, w, h), &out, "oblique_crater.png");
        }
    }
    let coast_eye = Vec3::new(-0.3 * desc.world_size, 320.0, 0.36 * desc.world_size);
    let coast_target = Vec3::new(0.15 * desc.world_size, 250.0, -0.15 * desc.world_size);
    save(&oblique(&terrain, coast_eye, coast_target, w, h), &out, "oblique_coast.png");
    if let Some(mouth) = terrain.rivers.first().and_then(|river| river.points.last()) {
        let eye = mouth.position + Vec3::new(-350.0, 220.0, 450.0);
        let target = Vec3::new(focus.x, 150.0, focus.y);
        save(&oblique(&terrain, eye, target, w, h), &out, "oblique_valley.png");
    }
    let shore_eye =
        Vec3::new(focus.x - 320.0, terrain.height(focus.x, focus.y) + 60.0, focus.y + 320.0);
    let shore_target = Vec3::new(focus.x + 900.0, 330.0, focus.y - 900.0);
    save(&oblique(&terrain, shore_eye, shore_target, w, h), &out, "oblique_shore.png");
    let lake_eye =
        Vec3::new(focus.x - 650.0, terrain.height(focus.x, focus.y) + 330.0, focus.y + 650.0);
    let lake_target = Vec3::new(focus.x + 200.0, terrain.height(focus.x, focus.y), focus.y - 200.0);
    save(&oblique(&terrain, lake_eye, lake_target, w, h), &out, "oblique_lake.png");
}
