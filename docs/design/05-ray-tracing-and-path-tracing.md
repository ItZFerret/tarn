# 05 — Ray tracing and path tracing

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

## Acceleration structures

| Structure | Policy |
| --- | --- |
| Static mesh BLAS | Built once, high-quality, compacted, shared by all instances of the mesh |
| Deforming mesh BLAS | Refit each frame, rebuilt periodically |
| Terrain tile BLAS | Built when a tile's LOD is generated; one LOD level per tile matching rasterization |
| Ocean BLAS | A displaced grid around the camera rebuilt each frame; a flat plane beyond |
| Vegetation | Instanced BLASes; alpha-tested leaves resolved in the ray query loop |
| TLAS | Rebuilt every frame from the instance table |

Instance masks separate categories (opaque, alpha-tested, water, terrain,
first-person-only, sky-visible-only) so each ray type traverses only what it
needs. Build work is budgeted per frame and runs on the async compute queue.

## One way to trace

All rays use `RayQuery` in compute shaders (`shaders/trace/`):

- `trace_visibility(ray)` — any-hit shadow and occlusion rays, alpha-tested
  candidates evaluated inline.
- `trace_closest(ray) -> Hit` — returns instance id, triangle id, barycentrics.
- `resolve_hit(Hit) -> Surface` — the same material evaluation the raster resolve
  uses, with texture level of detail from ray cones.

There are no hit shaders and no shader tables. A new material kind is added in
one place and immediately works for raster, shadows, reflections, GI and the path
tracer.

## Sampling

- Random numbers: a per-pixel, per-frame hashed sequence (white noise). The Ray
  Regeneration guidance prefers uncorrelated white noise over blue noise.
- BSDF sampling: GGX visible-normal sampling, cosine-weighted diffuse, lobe
  selection by estimated energy.
- Light sampling: the sun as a disc with its true angular size; the sky by an
  importance map built from the atmosphere model; local lights through a light
  grid, upgraded to reservoir resampling (ReSTIR DI) as a later milestone, with
  sample decorrelation as the denoiser documentation advises.
- Combination: multiple importance sampling everywhere a surface can be reached
  by both BSDF and light sampling.

## Hybrid integrator

Per pixel, at render resolution:

| Component | How | Signal |
| --- | --- | --- |
| Sun and moon | Analytic lighting multiplied by one shadow ray through the light's disc | Dominant light visibility |
| Local lights | One stochastically chosen light, one shadow ray | Direct diffuse, direct specular |
| Indirect diffuse | One cosine-weighted ray; hit is lit directly and continued from the radiance cache | Indirect diffuse |
| Indirect specular | One GGX-sampled ray; rough surfaces reuse the diffuse result | Indirect specular |
| Ambient occlusion | Derived from the diffuse ray's hit distance | Ambient occlusion (optional) |

An optional checkerboard mode traces indirect rays for half the pixels each frame;
Ray Regeneration has built-in checkerboard reconstruction for this.

### World-space radiance cache

A spatial hash keyed by quantized position, normal and level of detail stores
outgoing diffuse radiance. Each frame a sparse set of rays updates it; indirect
ray hits read it instead of tracing further. This gives effectively unlimited
bounces for one extra lookup, works across a whole landscape with no probe
placement, and follows the approach of AMD's GI-1.0. A cvar disables it for
debugging, as the denoiser guide recommends.

## Real-time path tracing integrator

- Primary hit from the G-buffer; up to N bounces (default 3) with next-event
  estimation at every vertex and Russian roulette.
- Path termination into a radiance cache once the path has spread enough. Two
  cache backends behind one interface:
  - the world-space hash cache above (always available);
  - **AMD FSR Radiance Caching**, a neural cache trained online from the frame's
    own paths (preview in SDK 2.4.0, RX 9000 series, see
    [06](06-fsr-integration.md)).
- Emits the same demodulated direct/indirect diffuse/specular signals as hybrid.
- Volumes (clouds, fog) remain ray-marched and composited in real-time modes.

## Signals and demodulation

Radiance signals are written **without first-bounce albedo**, as Ray Regeneration
requires; the albedo goes in the G-buffer's `diffuse_albedo` and `specular_albedo`
and is multiplied back in the composite pass:

```
color = (direct_diffuse  + indirect_diffuse ) * diffuse_albedo
      + (direct_specular + indirect_specular) * specular_albedo
      + sun_analytic * dominant_light_visibility
      + emissive
```

Specular albedo uses the pre-integrated environment BRDF approximation from the
SDK's best-practice section, so the same function serves the G-buffer and the
integrators.

## Denoising

A `Denoiser` interface with two implementations:

| Implementation | Availability | Notes |
| --- | --- | --- |
| FSR Ray Regeneration 1.2 | Radeon RX 9000+, DX12, Windows 11 | ML denoiser; primary path |
| Built-in spatiotemporal filter | Everywhere | Variance-guided à-trous filter with temporal accumulation; lower quality, same inputs and outputs |

The denoiser does not resolve jitter or anti-alias; FSR Upscaling does that
afterwards, which is the pairing AMD recommends.

## Reference integrator

The ground truth. Same scene, same BSDFs, no approximations:

- Primary rays from a thin-lens camera with a pixel reconstruction filter.
- Unbiased path tracing, unlimited bounces with Russian roulette.
- Participating media: delta tracking through the same cloud density field and
  atmosphere the real-time paths use, so clouds, fog and underwater scattering
  have a true reference.
- Progressive accumulation in 32-bit float; converges while the camera is still;
  writes EXR.
- No radiance cache, no denoiser, no upscaler.

Uses:

1. **Validation.** Golden-image tests compare hybrid and real-time path tracing
   against it.
2. **Debugging.** A split-screen view in the viewer shows real-time against
   reference.
3. **Stills.** High-quality screenshots.

It is built early (milestone M4) precisely so later features have something to be
measured against.

## Debug views

Ray count heat map, bounce depth, radiance cache cells and age, each raw signal
before and after denoising, the denoiser's own debug views, shadow ray hit
distance, instance masks, acceleration-structure LOD.
