# 09 — Water: ocean, rivers and lakes

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

Water has three jobs: **move** convincingly (simulation), **look** right
(optics), and **belong** to the landscape (it meets the shore, follows the river
bed, wets the bank). All three bodies of water share one surface shader and one
optical model; they differ in where their motion comes from.

## Simulation layers

| Layer | Scale | Method | Where |
| --- | --- | --- | --- |
| Spectral waves | Meters to kilometers | Inverse FFT of a wind-driven wave spectrum | Ocean, large lakes |
| River flow | Meters to hundreds of meters | Flow field from terrain hydrology, flow-advected waves | Rivers, streams |
| Interactive near-field | Centimeters to tens of meters | Shallow-water height-field simulation in a window around the camera | Everywhere near the viewer |
| Detail ripples | Centimeters | Scrolling and flow-advected normal detail, wind gusts | Everywhere |

The layers add: displacement and normals from each are summed in the water
surface pass.

## Ocean

### Waves

- Spectrum: JONSWAP/TMA with directional spreading, following Horvath's 2015
  survey; parameters are wind speed, wind direction, fetch, depth and swell.
- Four cascades with different patch sizes (roughly 4 m to 2 km) so both chop and
  long swell are resolved without visible tiling.
- Each frame, on the async compute queue: evolve the spectrum in time, inverse
  FFT, output displacement (three-component, so crests sharpen), surface
  derivatives, and the Jacobian used for foam.
- **Foam**: where the surface folds (Jacobian below a threshold) foam is
  injected into a persistent foam texture that advects and decays, giving
  streaks that linger behind breaking crests.

### Shore interaction

Using the terrain's shoreline distance field and water depth:

- Deep-water waves are attenuated and their wavelength shortened as depth
  decreases.
- Shore-aligned breaking waves are added in the surf zone, with foam and a wet
  sand band that advances and retreats.
- The near-field shallow-water layer takes over at the waterline so water runs up
  the beach instead of clipping through it.

### Geometry

A quadtree of grid patches centered on the camera, displaced in the mesh shader,
with finer patches near the viewer and geomorphing between levels. Beyond the
displacement range the surface is flat with normals only.

For ray tracing, a displaced grid around the camera is rebuilt into a BLAS each
frame; farther out a flat surface with the normal field suffices. This lets other
objects see the ocean in reflections and lets the path tracer treat water as real
geometry.

## Rivers and lakes

Generated from the terrain's hydrology ([08](08-terrain.md)), so they exist
wherever water would actually collect.

- **River geometry**: a ribbon mesh along each river-graph edge, width and depth
  from discharge, banks fitted to the carved bed. Confluences and deltas are
  meshed from the graph.
- **Flow field**: velocity derived from slope, depth and channel shape, refined by
  a 2D shallow-water solve per river segment at generation time and baked to a
  flow map. Obstacles (boulders) deflect it.
- **Surface motion**: normal and displacement detail advected along the flow with
  the two-phase flow-map technique (after Vlachos's water flow work), wave
  amplitude scaled by speed.
- **White water**: foam and spray where the flow is fast and steep (rapids), below
  drops, and around obstacles; waterfalls are meshed where the bed drops sharply
  and emit mist into the volumetric fog.
- **Lakes**: flat surfaces at the fill level with wind-driven spectral waves at
  reduced amplitude, calm zones in sheltered areas from a terrain wind-shadow
  estimate.

## Interactive near-field simulation

A scrolling grid (default 512 × 512 covering about 100 m) solves the shallow-water
equations on top of the terrain height, in the spirit of Chentanez and Müller's
2010 work:

- Receives boundary input from ocean waves and river flow, so it blends into them
  at its edges.
- Responds to objects: anything flagged as a water interactor displaces water and
  leaves wakes and ripples.
- Handles wetting and drying, so water floods and drains across uneven ground and
  beaches.
- Outputs height and velocity added to the surface, plus foam where the flow is
  turbulent.

## Optics

One water surface shader for all bodies, evaluated after opaque lighting:

- **Reflection**: one traced ray per pixel against the scene and sky, including
  clouds. Because water is smooth this is nearly noise-free; roughness from
  small-scale waves beyond the pixel footprint widens the lobe correctly at
  distance.
- **Refraction**: one traced ray into the water to the bed, bent by the surface
  normal.
- **Absorption and scattering**: the refracted light is attenuated per wavelength
  over the distance travelled, using measured-style coefficients for water types
  (clear ocean, coastal, river silt, glacial melt). Single scattering toward the
  viewer and from the sun gives the glowing turquoise of shallow water and the
  green translucency of wave crests.
- **Foam**: a diffuse layer over the surface with its own texture and coverage.
- **Caustics**: light patterns on the bed from the wave normals, projected along
  the refracted sun direction and attenuated with depth.
- **Fresnel and sun glitter**: correct at grazing angles, with normal-distribution
  filtering so distant sparkle neither aliases nor vanishes.

Water writes depth, motion vectors and the "water" material type so FSR Upscaling,
Frame Generation and the denoiser handle it as a surface.

### Underwater

When the camera is below the surface: the volume absorbs and scatters with the
same coefficients, the surface shows total internal reflection outside Snell's
window, light shafts come through the waves, and the waterline across the lens is
handled where the camera straddles the surface.

### Reference

In the reference integrator water is a true dielectric interface over an
absorbing, scattering medium, path traced. Real-time caustics, absorption and
scattering are tuned against it.

## Interface

```rust
pub struct OceanDesc {
    pub sea_level: f32,
    pub wind_speed: f32,          // m/s at 10 m
    pub wind_direction: f32,
    pub fetch_km: f32,
    pub swell: Option<Swell>,
    pub water_type: WaterType,    // optical preset
    pub foam: FoamSettings,
}
```

Rivers and lakes take their geometry from the terrain and expose `WaterType` and
flow-speed scaling. Wave height at a point can be queried on the CPU for buoyancy.

## Quality and cost controls

FFT resolution per cascade (256 or 512), cascade count, near-field grid size,
reflection and refraction ray toggles (refraction can fall back to screen-space
lookup), caustics on or off, water BLAS extent.

## Debug views

Each cascade's displacement and Jacobian, foam texture, flow field, shallow-water
height and velocity, depth and absorption distance, shoreline distance.

## References

- Tessendorf, *Simulating Ocean Water*, 2001.
- Horvath, *Empirical Directional Wave Spectra for Computer Graphics*, 2015.
- Vlachos, *Water Flow in Portal 2*, 2010.
- Chentanez and Müller, *Real-Time Simulation of Large Bodies of Water with Small
  Scale Details*, 2010.
