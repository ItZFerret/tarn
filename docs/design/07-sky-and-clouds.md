# 07 — Sky, atmosphere, clouds and fog

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

The sky is the main light source of a landscape. It is simulated, not painted:
one physical model drives the sky color, the sun's color at the horizon, the
ambient light on the terrain, the haze over distant mountains, and the light
inside the clouds.

## Environment description

```rust
pub struct Environment {
    pub planet: Planet,            // radius, atmosphere height, ground albedo
    pub atmosphere: Atmosphere,    // Rayleigh, Mie, ozone coefficients and scale heights
    pub sun: CelestialLight,       // direction or time/latitude, illuminance, angular size
    pub moon: CelestialLight,
    pub stars: Stars,
    pub clouds: CloudLayer,        // coverage, type, altitude range, wind, density
    pub fog: Fog,                  // height fog and local volumes
    pub weather: Weather,          // high-level preset blending the above
}
```

`Environment::earth()` gives calibrated Earth defaults. Time of day, latitude and
date can drive the sun and moon directions.

## Atmosphere

Follows Hillaire's 2020 production sky model, which precomputes small lookup
tables every frame so the atmosphere can change continuously (sunset, weather,
altitude).

| Table | Size (typical) | Purpose |
| --- | --- | --- |
| Transmittance | 256 × 64 | Light surviving a path through the atmosphere |
| Multiple scattering | 32 × 32 | Higher-order scattering approximation |
| Sky view | 192 × 108 | Sky radiance for the current camera, non-linear latitude mapping near the horizon |
| Aerial perspective | 32 × 32 × 32 froxels | In-scattering and transmittance applied to scene geometry |

- The sun's color and intensity on the ground come from the transmittance table,
  so sunsets redden the terrain automatically.
- Sky lighting for traced rays: rays that miss geometry sample the sky-view
  table; an importance map built from it drives sky light sampling.
- Works from ground level to space; the camera can climb out of the atmosphere.
- The reference integrator ray-marches the same coefficients directly, giving a
  ground truth for the tables.

## Volumetric clouds

### Density model

Clouds are a procedural density field in an altitude shell, in the style of
Schneider's Nubis work:

- **Weather map** (2D, world-space, scrolling with wind): coverage, cloud type,
  precipitation. Authored, generated from noise, or both. A simple advection step
  lets weather evolve over time.
- **Base shape**: a tiling 3D Perlin–Worley noise, remapped by coverage and a
  height profile chosen by cloud type (stratus, cumulus, cumulonimbus).
- **Detail erosion**: a higher-frequency 3D Worley noise carves the edges, with
  curl noise distorting it for wisps.
- The noise volumes are generated on the GPU at startup and cached on disk.
- A separate high-altitude cirrus layer uses a 2D texture.

### Lighting

- Beer–Lambert extinction with a multiple-scattering approximation (summed
  octaves with reduced extinction and anisotropy).
- A dual-lobe Henyey–Greenstein phase function for the silver lining and
  back-scatter.
- Sun light marched toward the sun with a short cone of samples; a wider
  low-frequency term for ambient light from sky and ground.
- Lightning and moonlight use the same path with different sources.

### Rendering

1. **Ray march** at reduced resolution (quarter by default), with step size
   adapted to density and distance, jittered per frame. Rays stop at opaque
   geometry using the depth buffer.
2. **Temporal reconstruction**: reproject last frame's result using cloud motion
   (wind) and camera motion, update a subset of pixels each frame, reject on
   disocclusion.
3. **Depth-aware upsample** and composite with aerial perspective before FSR
   Upscaling.

### Clouds affect everything else

- **Cloud shadow map**: a top-down transmittance map updated each frame. Terrain,
  water, fog and traced ray hits sample it, so cloud shadows drift across the
  landscape and are consistent between raster and ray-traced lighting.
- **Sky lighting**: clouds are folded into the sky importance map, so an overcast
  sky gives soft, grey ambient light.
- **Reflections**: water and wet surfaces reflect clouds through a low-resolution
  cloud render available to reflection rays.

### Flying through clouds

When the camera enters the shell, the march starts at the camera with finer
steps, and volumetric fog blends into cloud density so there is no seam.

### Reference

The reference integrator path-traces the identical density field with delta
tracking and true multiple scattering. The real-time approximation's parameters
are tuned by comparing against it.

## Volumetric fog and light shafts

A camera-aligned froxel volume (default 160 × 90 × 128, exponential depth
distribution):

- Media: exponential height fog, local fog volumes, cloud density near the shell,
  spray and mist emitted by water features.
- Lighting: sun with cloud shadow and one traced visibility ray per froxel
  (temporally filtered) for true light shafts through trees and mountains; sky
  ambient; local lights.
- Integrated front to back and applied to opaque surfaces, water and
  transparents alike. Shares its scattering model with the aerial perspective
  volume so haze and fog join smoothly.

## Night sky

Star field from a catalogue-like procedural distribution with magnitude and
color, the moon with phase and earthshine, all attenuated by the same atmosphere
model. Exposure adaptation makes them appear as the sun sets.

## Quality and cost controls

| Setting | Effect |
| --- | --- |
| Cloud march resolution | Half, quarter (default), eighth |
| Cloud steps | Primary and light sample counts |
| Temporal update rate | Pixels refreshed per frame |
| Fog volume resolution | Froxel grid size |
| Fog traced visibility | On or off (falls back to cloud shadow map only) |

## Debug views

Weather map, cloud density slice, step count heat map, cloud shadow map, each
atmosphere table, fog froxel slices.
