# 08 — Terrain

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

Two halves: **generation** (`tarn_terrain`), which produces a believable
landscape from a seed, and **rendering** (in `tarn_render`), which draws and
ray-traces it efficiently at any distance.

The guiding idea for generation: real landscapes look the way they do because
water shaped them. So the generator simulates that, and the same simulation
yields the rivers and lakes that [09](09-water.md) renders. Terrain and water are
consistent by construction.

## Generation pipeline

All stages are GPU compute where practical, deterministic for a given seed and
description, and cached on disk.

```
seed + TerrainDesc
   │
   ├─ 1. Base landform        layered noise, domain warping, optional user heightmap or mask
   ├─ 2. Uplift and erosion   stream-power fluvial erosion at coarse scale
   ├─ 3. Hydraulic erosion    shallow-water erosion and deposition at fine scale
   ├─ 4. Thermal erosion      talus slopes, scree
   ├─ 5. Hydrology            depression filling → flow direction → flow accumulation
   ├─ 6. Water bodies         river network, lakes, sea level, shoreline distance
   ├─ 7. Climate              temperature, moisture, snow line
   └─ 8. Surface maps         material weights, scatter densities
   ▼
TerrainData: height, material maps, river graph, lake polygons, flow field, scatter maps
```

| Stage | Method | Notes |
| --- | --- | --- |
| 1 Base landform | fBm, ridged and billowed noise with domain warping; continental mask | Sets large-scale character: alps, hills, plateaus, islands, fjords |
| 2 Fluvial erosion | Stream-power law on a coarse grid with tectonic uplift, after Cordonnier et al. 2016 | Produces dendritic valley networks and ridgelines that noise alone never does |
| 3 Hydraulic erosion | Grid-based shallow-water pipe model with sediment transport, after Mei et al. 2007 | Gullies, alluvial fans, smoothed valley floors |
| 4 Thermal erosion | Slope-limited material slippage | Stable cliffs and scree below them |
| 5 Hydrology | Priority-flood depression filling, steepest-descent flow routing, accumulation | Tells us where water goes and how much |
| 6 Water bodies | Threshold accumulation into a river graph with width and depth from discharge; filled depressions become lakes | Feeds [09](09-water.md); river beds are carved back into the height |
| 7 Climate | Altitude lapse rate, latitude, prevailing wind with rain shadow, distance to water | Drives vegetation and snow |
| 8 Surface maps | Rules on slope, altitude, curvature, moisture, flow | Rock, scree, soil, grass, forest floor, sand, gravel bars, snow, wetness |

### Authoring controls

```rust
pub struct TerrainDesc {
    pub seed: u64,
    pub size_km: f32,              // edge length of the generated region
    pub resolution_m: f32,         // meters per height sample at full detail
    pub landform: Landform,        // preset: Alpine, Highlands, Archipelago, Canyonlands, ...
    pub sea_level: f32,
    pub erosion: ErosionSettings,  // strength and iteration counts per stage
    pub climate: ClimateSettings,
    pub heightmap: Option<Heightmap>, // start from real or hand-made data instead of noise
    pub masks: Vec<PaintMask>,        // user-painted influence on any stage
}
```

Presets give good results with no tuning; every stage's parameters are exposed
for those who want control. Each stage's output can be viewed in the viewer and
re-run in isolation.

### Scale

Generation is tiled. A coarse pass covers the whole region (stages 1, 2, 5, 7) so
rivers and climate are globally consistent; fine passes (stages 3, 4, 8) run per
tile on demand and are cached. A 16 km region at 1 m resolution is never held in
memory at once.

## Rendering

### Geometry

- **Quadtree of tiles** (CDLOD style). Each node is a fixed-size grid mesh whose
  vertices sample the height data at that node's resolution. Selection is by
  screen-space error.
- **Morphing** between levels in the mesh shader removes popping.
- Tiles are culled and drawn through the same visibility-buffer path as other
  geometry, so terrain costs nothing extra in shading.
- **Fine detail** below the height data's resolution comes from material
  displacement near the camera (tessellated within the mesh shader for the
  nearest ring) and from normal detail further out.

### Ray tracing

Each visible tile has a BLAS built from the same grid at the same LOD as its
rasterized mesh, without morphing. A small ray bias scaled by LOD hides the
difference. Distant terrain uses coarser tiles in the TLAS than on screen, since
shadows and GI from far mountains need shape, not detail.

### Material

Terrain is a material kind evaluated in the common resolve pass:

- **Layers** chosen by the surface maps: each layer has albedo, normal, roughness
  and height textures, sampled with triplanar projection on steep slopes.
- **Height-based blending** between layers so rock pokes through soil instead of
  cross-fading.
- **Distance variation**: macro color variation and reduced tiling at range so
  the surface does not look repeated.
- **Dynamic effects**: wetness near water and after rain (darker, smoother), snow
  accumulation by slope and altitude with its own subsurface-style shading,
  shoreline sand and foam line.
- **Virtual texture cache** (stretch goal): composite the layers into cached
  tiles so the resolve pass does a single lookup for distant terrain.

### Scatter

Vegetation, rocks and debris are placed on the GPU from the scatter density
maps: deterministic positions per tile, culled and drawn as ordinary instanced
meshlets, with instanced BLASes for the nearer rings so they cast traced shadows
and appear in reflections. Wind animates foliage in the mesh shader and writes
motion vectors.

Order of implementation: rocks and trees first, ground cover and grass later
(see the plan).

## Data produced for other systems

| Output | Consumer |
| --- | --- |
| River graph, widths, depths, discharge | River meshes and flow in [09](09-water.md) |
| Lake polygons and levels | Lake surfaces |
| Shoreline distance field | Ocean wave attenuation, surf, wet sand |
| Flow field | River flow maps, foam |
| Height queries (CPU) | Application gameplay, camera collision |

## Debug views

Every generation stage, flow accumulation, river graph overlay, material weights,
tile LOD colors, BLAS LOD colors, scatter density.

## References

- Cordonnier et al., *Large Scale Terrain Generation from Tectonic Uplift and
  Fluvial Erosion*, 2016.
- Mei, Decaudin, Hu, *Fast Hydraulic Erosion Simulation and Visualization on
  GPU*, 2007.
- Barnes, Lehman, Mulla, *Priority-Flood: An Optimal Depression-Filling and
  Watershed-Labeling Algorithm*, 2014.
- Strugar, *Continuous Distance-Dependent Level of Detail for Rendering
  Heightmaps*, 2009.
