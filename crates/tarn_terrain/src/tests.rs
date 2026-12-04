//! Tests of the whole generator at a small resolution.

use crate::{SEA_LEVEL, ScatterRule, Terrain, TerrainDesc};
use glam::Vec2;
use std::sync::OnceLock;

/// A small description that generates in well under a second.
fn small_desc() -> TerrainDesc {
    TerrainDesc { resolution: 256, erosion_droplets: 40_000, ..TerrainDesc::default() }
}

/// One terrain shared by all tests, generated on first use.
fn terrain() -> &'static Terrain {
    static TERRAIN: OnceLock<Terrain> = OnceLock::new();
    TERRAIN.get_or_init(|| Terrain::generate(&small_desc()))
}

fn is_wet(terrain: &Terrain, i: usize) -> bool {
    terrain.water_surface[i] != f32::NEG_INFINITY
}

/// Indices of the up to eight neighbors of sample `i`.
fn neighbors(terrain: &Terrain, i: usize) -> Vec<usize> {
    terrain.grid().neighbors(i).map(|(j, _)| j).collect()
}

#[test]
fn generation_is_deterministic() {
    let again = Terrain::generate(&small_desc());
    assert!(*terrain() == again, "two runs with the same description differ");
    let other = Terrain::generate(&TerrainDesc { seed: 99, ..small_desc() });
    assert!(terrain().heights != other.heights, "the seed has no effect");
}

#[test]
fn layers_are_complete_and_in_range() {
    let terrain = terrain();
    let samples = 256 * 256;
    assert_eq!(terrain.heights.len(), samples);
    assert_eq!(terrain.water_surface.len(), samples);
    assert_eq!(terrain.water_flow.len(), samples);
    assert_eq!(terrain.wetness.len(), samples);
    assert_eq!(terrain.sediment.len(), samples);
    assert_eq!(terrain.flow_accumulation.len(), samples);
    assert_eq!(terrain.shore_distance.len(), samples);
    assert!(terrain.heights.iter().all(|h| h.is_finite()));
    assert!(terrain.wetness.iter().all(|w| (0.0..=1.0).contains(w)));
    assert!(terrain.sediment.iter().all(|s| (0.0..=1.0).contains(s)));
    assert!(terrain.flow_accumulation.iter().all(|a| a.is_finite() && *a >= 0.0));
    assert!(terrain.shore_distance.iter().all(|d| d.is_finite()));
    assert_eq!(terrain.desc.sea_level, SEA_LEVEL);
}

#[test]
fn landscape_has_mountains_lowlands_and_ocean() {
    let terrain = terrain();
    let highest = terrain.heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let lowest = terrain.heights.iter().copied().fold(f32::INFINITY, f32::min);
    let wanted = terrain.desc.max_height;
    assert!((highest - wanted).abs() < 1.0, "highest peak is {highest} m, not {wanted} m");
    assert!((-110.0..-50.0).contains(&lowest), "deepest sea floor is {lowest} m");
    let land = terrain.heights.iter().filter(|&&h| h > SEA_LEVEL).count();
    let fraction = land as f32 / terrain.heights.len() as f32;
    assert!((0.35..0.75).contains(&fraction), "land fraction is {fraction}");
    // Mountains in the north-east, open sea in the south-west.
    assert!(terrain.height(2000.0, -2000.0) > 300.0);
    assert!(terrain.height(-3400.0, 3400.0) < -30.0);
}

#[test]
fn map_edges_are_below_sea_level() {
    let terrain = terrain();
    let n = terrain.desc.resolution as usize;
    for i in 0..n {
        for edge in [i, (n - 1) * n + i, i * n, i * n + n - 1] {
            assert!(terrain.heights[edge] < SEA_LEVEL, "edge sample {edge} is land");
        }
    }
}

#[test]
fn inland_water_lies_above_its_bed_and_below_its_banks() {
    let terrain = terrain();
    let mut wet = 0;
    for i in 0..terrain.heights.len() {
        if !is_wet(terrain, i) {
            assert_eq!(terrain.water_flow[i], [0.0, 0.0], "flow without water at {i}");
            continue;
        }
        wet += 1;
        let surface = terrain.water_surface[i];
        assert!(surface > SEA_LEVEL, "inland water at or below sea level at {i}");
        assert!(surface > terrain.heights[i], "water surface under the ground at {i}");
        let [vx, vz] = terrain.water_flow[i];
        assert!(vx.hypot(vz) <= 3.01, "flow faster than 3 m/s at {i}");
        for j in neighbors(terrain, i) {
            // A dry neighbor must hold the water in, unless it is sea.
            if !is_wet(terrain, j) && terrain.heights[j] > SEA_LEVEL {
                assert!(
                    terrain.heights[j] >= surface - 0.01,
                    "water at {i} ({surface} m) stands above its bank at {j}"
                );
            }
        }
    }
    assert!(wet > 100, "only {wet} samples of inland water");
}

#[test]
fn main_river_runs_downhill_through_the_lake_to_the_sea() {
    let terrain = terrain();
    assert!(!terrain.rivers.is_empty(), "no rivers");
    for river in &terrain.rivers {
        assert!(river.points.len() >= 2);
        for pair in river.points.windows(2) {
            assert!(
                pair[1].position.y <= pair[0].position.y,
                "river surface rises from {} to {}",
                pair[0].position.y,
                pair[1].position.y
            );
        }
        for point in &river.points {
            assert!(point.width > 0.0 && point.depth > 0.0 && point.speed >= 0.0);
        }
    }
    let main = &terrain.rivers[0];
    let (source, mouth) = (main.points[0], main.points[main.points.len() - 1]);
    assert_eq!(mouth.position.y, SEA_LEVEL, "the main river does not reach sea level");
    assert!(terrain.height(mouth.position.x, mouth.position.z) < SEA_LEVEL);
    assert!(source.position.y > 60.0, "the main river starts at {} m", source.position.y);
    let length: f32 =
        main.points.windows(2).map(|pair| pair[0].position.distance(pair[1].position)).sum();
    assert!(length > 2000.0, "the main river is only {length} m long");
    // Continuous: every point of the center line is under water.
    for point in &main.points {
        let p = point.position;
        assert!(terrain.water_height(p.x, p.z).is_some(), "dry river bed at {p}");
    }
    // The river crosses the lake at exactly the lake's level.
    let lake = terrain.lakes.iter().max_by(|a, b| a.area.total_cmp(&b.area)).expect("no lake");
    assert!(main.points.iter().any(|point| point.position.y == lake.surface));
    assert!(source.position.y > lake.surface && lake.surface > SEA_LEVEL);
}

#[test]
fn lake_is_large_and_level() {
    let terrain = terrain();
    let grid = terrain.grid();
    let lake = terrain.lakes.iter().max_by(|a, b| a.area.total_cmp(&b.area)).expect("no lake");
    assert!(lake.area > 60_000.0, "the lake covers only {} m2", lake.area);
    assert!(lake.max_depth > 1.0);
    // Flood outward from one lake sample over water at exactly the lake's
    // level: that must cover at least the lake's whole area.
    let start = (0..terrain.heights.len())
        .filter(|&i| terrain.water_surface[i] == lake.surface)
        .min_by(|&a, &b| {
            let distance = |i: usize| {
                let (x, z) = grid.world_of(i);
                Vec2::new(x, z).distance_squared(lake.center)
            };
            distance(a).total_cmp(&distance(b))
        })
        .expect("no sample at the lake's level");
    let mut seen = vec![false; terrain.heights.len()];
    let mut stack = vec![start];
    seen[start] = true;
    let mut count = 0;
    while let Some(i) = stack.pop() {
        count += 1;
        for j in neighbors(terrain, i) {
            if !seen[j] && terrain.water_surface[j] == lake.surface {
                seen[j] = true;
                stack.push(j);
            }
        }
    }
    let flooded = count as f32 * grid.cell * grid.cell;
    assert!(flooded >= lake.area * 0.999, "level water covers {flooded} of {} m2", lake.area);
    // Still water: the lake barely moves.
    let [vx, vz] = terrain.water_flow[grid.nearest(lake.center.x, lake.center.y)];
    assert!(vx.hypot(vz) < 0.5);
}

#[test]
fn height_queries_interpolate_between_samples() {
    let terrain = terrain();
    let grid = terrain.grid();
    for (ix, iz) in [(0, 0), (17, 200), (128, 128), (254, 31), (255, 255)] {
        let (x, z) = grid.world_pos(ix, iz);
        let stored = terrain.heights[iz * grid.n + ix];
        assert!((terrain.height(x, z) - stored).abs() < 1e-2, "sample ({ix}, {iz})");
    }
    // Half way between two samples is the average of the two.
    let (x, z) = grid.world_pos(100, 90);
    let (a, b) = (terrain.heights[90 * grid.n + 100], terrain.heights[90 * grid.n + 101]);
    assert!((terrain.height(x + 0.5 * grid.cell, z) - 0.5 * (a + b)).abs() < 1e-2);
    // Outside the map the edge value is returned.
    assert!((terrain.height(1.0e6, 0.0) - terrain.height(4096.0, 0.0)).abs() < 1e-3);

    let normal = terrain.normal(1500.0, -1500.0);
    assert!((normal.length() - 1.0).abs() < 1e-4 && normal.y > 0.0);
    let slope = terrain.slope(1500.0, -1500.0);
    assert!((0.0..std::f32::consts::FRAC_PI_2).contains(&slope));
    assert!((slope.cos() - normal.y).abs() < 1e-3, "slope and normal disagree");

    assert_eq!(terrain.water_height(-3400.0, 3400.0), Some(SEA_LEVEL));
    assert_eq!(terrain.water_height(2000.0, -2000.0), None);
}

#[test]
fn save_and_load_round_trip() {
    let terrain = terrain();
    let dir = std::env::temp_dir().join(format!("tarn_terrain_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("terrain.bin");
    terrain.save(&path).expect("save");
    let loaded = Terrain::load(&path).expect("load");
    assert!(*terrain == loaded, "loaded terrain differs from the saved one");

    // A truncated file and a file with the wrong magic are both rejected.
    let bytes = std::fs::read(&path).expect("read back");
    let truncated = dir.join("truncated.bin");
    std::fs::write(&truncated, &bytes[..bytes.len() - 5]).expect("write");
    assert!(Terrain::load(&truncated).is_err());
    let mut wrong = bytes.clone();
    wrong[0] = b'X';
    let garbage = dir.join("garbage.bin");
    std::fs::write(&garbage, &wrong).expect("write");
    assert!(Terrain::load(&garbage).is_err());
    // A resolution that does not match the amount of data is rejected.
    let mut resized = bytes;
    resized[24..28].copy_from_slice(&512u32.to_le_bytes());
    std::fs::write(&garbage, &resized).expect("write");
    assert!(Terrain::load(&garbage).is_err());
    std::fs::remove_dir_all(&dir).expect("remove temporary directory");
}

#[test]
fn scatter_respects_its_rule() {
    let terrain = terrain();
    let rule = ScatterRule {
        min_altitude: 5.0,
        max_altitude: 400.0,
        max_slope: 25.0_f32.to_radians(),
        density: 0.0008,
        min_spacing: 30.0,
        cluster_scale: 600.0,
        cluster_threshold: 0.4,
        min_water_distance: 40.0,
        min_scale: 0.5,
        max_scale: 2.0,
        bounds: Some((Vec2::new(-3000.0, -3000.0), Vec2::new(3000.0, 2000.0))),
        ..ScatterRule::default()
    };
    let placed = terrain.scatter(&rule, 5);
    assert!(placed.len() > 50, "only {} placements", placed.len());
    assert!(placed == terrain.scatter(&rule, 5), "scatter is not repeatable");
    assert!(placed != terrain.scatter(&rule, 6), "the scatter seed has no effect");
    let grid = terrain.grid();
    for (index, placement) in placed.iter().enumerate() {
        let p = placement.position;
        assert!((p.y - terrain.height(p.x, p.z)).abs() < 1e-3, "not on the ground");
        assert!((5.0..=400.0).contains(&p.y), "altitude {} out of range", p.y);
        assert!(terrain.slope(p.x, p.z) <= rule.max_slope);
        assert!(terrain.water_height(p.x, p.z).is_none(), "placed under water");
        let (gx, gz) = grid.to_grid(p.x, p.z);
        assert!(grid.sample(&terrain.shore_distance, gx, gz) >= rule.min_water_distance);
        assert!((-3000.0..=3000.0).contains(&p.x) && (-3000.0..=2000.0).contains(&p.z));
        assert!((0.5..=2.0).contains(&placement.scale));
        assert!((0.0..std::f32::consts::TAU).contains(&placement.rotation));
        assert!((placement.normal.length() - 1.0).abs() < 1e-4);
        for other in &placed[..index] {
            assert!(p.distance(other.position) >= rule.min_spacing, "placements too close");
        }
    }
    // Without clustering and limits, underwater placement can be allowed.
    let everywhere = ScatterRule { density: 0.00002, allow_underwater: true, ..Default::default() };
    assert!(terrain.scatter(&everywhere, 1).iter().any(|p| p.position.y < SEA_LEVEL));
}

/// A small volcanic island, shared by the tests below.
fn volcanic() -> &'static Terrain {
    static TERRAIN: OnceLock<Terrain> = OnceLock::new();
    TERRAIN.get_or_init(|| {
        Terrain::generate(&TerrainDesc {
            resolution: 512,
            erosion_droplets: 120_000,
            ..TerrainDesc::volcanic_island()
        })
    })
}

#[test]
fn volcanic_island_stands_in_open_sea() {
    let terrain = volcanic();
    let n = terrain.desc.resolution as usize;
    for i in 0..n {
        for edge in [i, (n - 1) * n + i, i * n, i * n + n - 1] {
            assert!(terrain.heights[edge] < SEA_LEVEL, "edge sample {edge} is land");
        }
    }
    let highest = terrain.heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(highest > 0.75 * terrain.desc.max_height, "highest point is {highest} m");
    let land = terrain.heights.iter().filter(|&&h| h > SEA_LEVEL).count();
    let fraction = land as f32 / terrain.heights.len() as f32;
    assert!((0.2..0.6).contains(&fraction), "land fraction is {fraction}");
    // Deep water off the island.
    let lowest = terrain.heights.iter().copied().fold(f32::INFINITY, f32::min);
    assert!(lowest < -0.8 * terrain.desc.ocean_depth, "deepest sea floor is {lowest} m");
}

#[test]
fn volcanic_island_has_several_rivers_and_waterfalls() {
    let terrain = volcanic();
    let to_sea = terrain.rivers.iter().filter(|river| river.points.last().unwrap().position.y <= 0.01);
    assert!(to_sea.count() >= 3, "fewer than three rivers reach the sea");
    for river in &terrain.rivers {
        for pair in river.points.windows(2) {
            assert!(pair[1].position.y <= pair[0].position.y + 1e-4, "a river runs uphill");
        }
    }
    assert!(terrain.waterfalls.len() >= 3, "only {} waterfalls", terrain.waterfalls.len());
    for fall in &terrain.waterfalls {
        assert!(fall.drop() >= 8.0 - 1e-3, "a waterfall drops only {} m", fall.drop());
        assert!(fall.width > 0.0 && fall.speed > 0.0);
        for pair in fall.points.windows(2) {
            assert!(pair[1].y <= pair[0].y + 1e-4, "waterfall water rises");
            assert!(pair[0].distance(pair[1]) < 6.0, "waterfall points too far apart");
        }
        if fall.into_sea {
            assert!(fall.points.last().unwrap().y.abs() < 1e-3, "a fall into the sea ends above it");
        }
    }
    // Inland water lies above its bed, and pools churn no faster than 3.6 m/s.
    for i in 0..terrain.heights.len() {
        if is_wet(terrain, i) {
            assert!(terrain.water_surface[i] > terrain.heights[i], "water under the ground at {i}");
            let [vx, vz] = terrain.water_flow[i];
            assert!(vx.hypot(vz) <= 3.61, "flow too fast at {i}");
        }
    }
}

#[test]
fn volcano_has_a_lava_lake_that_flows_to_the_sea() {
    let terrain = volcanic();
    assert_eq!(terrain.vents.len(), 1, "no lava lake");
    let vent = terrain.vents[0];
    assert!(vent.radius > 50.0 && vent.position.y > 100.0, "{vent:?}");
    // The crater walls rise around the lava.
    assert!(terrain.height(vent.position.x, vent.position.z) < vent.position.y);
    assert!(terrain.water_height(vent.position.x, vent.position.z).is_none(), "the crater holds water");
    assert_eq!(terrain.lava_flows.len(), 1, "no lava flow");
    let lava = &terrain.lava_flows[0];
    for pair in lava.points.windows(2) {
        assert!(pair[1].y <= pair[0].y + 1e-4, "lava runs uphill");
    }
    assert!(lava.points.last().unwrap().y < 1.0, "the lava does not reach the sea");
    // No river runs in the lava's channel.
    let wet = lava
        .points
        .iter()
        .filter(|p| terrain.water_height(p.x, p.z).is_some_and(|level| level > SEA_LEVEL))
        .count();
    assert_eq!(wet, 0, "river water on the lava's course");
}

#[test]
fn volcanic_island_save_and_load_round_trip() {
    let terrain = volcanic();
    let dir = std::env::temp_dir().join(format!("tarn_volcanic_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("terrain.bin");
    terrain.save(&path).expect("save");
    let loaded = Terrain::load(&path).expect("load");
    assert!(*terrain == loaded, "loaded terrain differs from the saved one");
    std::fs::remove_dir_all(&dir).expect("remove temporary directory");
}
