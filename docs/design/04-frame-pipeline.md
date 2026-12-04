# 04 — Frame pipeline

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

## GPU scene

`tarn_scene` mirrors the `World` into a handful of GPU buffers that every pass
and every traced ray can read.

| Buffer | Contents |
| --- | --- |
| Instance table | Transform (camera-relative), previous transform, mesh id, material id, flags |
| Mesh table | Vertex/index buffer indices, meshlet range, bounds, LOD info |
| Meshlet buffers | Meshlet bounds, cones, vertex and primitive indices |
| Material table | Parameters and bindless texture indices |
| Light table | Local lights; the sun and moon live in frame constants |
| TLAS | One instance per scene instance, same indexing as the instance table |

Updates are incremental: only changed instances are re-uploaded. Because the
instance table and the TLAS share indices, a ray hit and a rasterized pixel
resolve their material through the same code.

## Geometry: GPU-driven visibility buffer

1. **Instance culling** (compute): frustum and occlusion test against last
   frame's hierarchical depth.
2. **Meshlet culling** (in the amplification shader): frustum, backface cone,
   occlusion.
3. **Rasterize** with mesh shaders into the visibility buffer: instance id and
   triangle id per pixel, plus depth.
4. **Second pass**: instances rejected by occlusion in step 1 are re-tested
   against the depth just rendered and drawn if now visible. This two-pass scheme
   has no popping when occluders move.
5. **Material resolve** (compute): for each pixel, fetch the triangle, interpolate
   attributes with analytic derivatives, evaluate the material once, write the
   G-buffer.

Why a visibility buffer: geometry cost is independent of material complexity,
each pixel is shaded exactly once, and dense meshes (rocks, scattered vegetation)
stay cheap. Meshes are split into meshlets at import with `meshopt`.

Alpha-tested geometry (foliage) samples its opacity in the pixel shader of the
visibility pass; everything else has no pixel shader work beyond writing ids.

Terrain and the water surface rasterize through their own mesh-shader pipelines
but write the same targets (see [08](08-terrain.md), [09](09-water.md)).

## Materials

One physically based model, used identically by raster resolve, ray hits and the
path tracer (`shaders/bsdf/`):

- Base: metallic–roughness, GGX with visible-normal sampling, multiple-scattering
  energy compensation, Burley-style diffuse.
- Optional lobes: clear coat, sheen, thin transmission (leaves), emissive.
- Special closures: water (dielectric interface with absorbing medium), snow and
  vegetation subsurface approximations in real time, with true volumetric
  subsurface in the reference integrator.

Materials are data, not code: a parameter block plus texture indices. Procedural
terrain and water materials are additional *material kinds* evaluated by the same
resolve pass.

## G-buffer

Laid out so FSR consumes it directly (decision D5). All at render resolution.

| Target | Format | Contents | Also consumed by |
| --- | --- | --- | --- |
| `depth` | D32F | Reversed-Z, infinite far | FSR Upscaling, Frame Generation |
| `linear_depth` | R32F | Signed linear view-space depth | Ray Regeneration |
| `motion` | RGBA16F | xy: previous UV − current UV, without jitter. z: previous − current linear depth | Upscaling, Frame Generation, Ray Regeneration |
| `normal_roughness` | RGBA16 UNORM | xy: octahedral normal, z: linear roughness, w: material type / 3 | Ray Regeneration |
| `diffuse_albedo` | RGBA8 sRGB | Base color × (1 − metalness) | Ray Regeneration |
| `specular_albedo` | RGBA8 sRGB | Pre-integrated specular reflectance | Ray Regeneration |
| `emissive` | R11G11B10F | Emitted radiance | — |
| `material_misc` | RGBA8 | Material kind, shading flags, ambient-occlusion hint | — |

Motion vectors cover everything that moves, including vertex animation (wind on
foliage, water displacement) and terrain LOD morphing.

The four *material type* values in `normal_roughness.w` stop the denoiser from
blending across unlike surfaces: 0 default, 1 water, 2 vegetation, 3 reserved.

## Frame order

```
                         RENDER RESOLUTION
 ┌──────────────────────────────────────────────────────────────────────┐
 │ simulation      ocean FFT · shallow water · cloud weather   (async)   │
 │ scene update    instance upload · BLAS builds · TLAS build            │
 │ visibility      cull → meshlets → visibility buffer → G-buffer        │
 │ lighting        integrator: hybrid │ path traced   → noisy signals    │
 │ denoise         FSR Ray Regeneration (or built-in fallback)           │
 │ composite       signals × albedo + emissive                           │
 │ sky + clouds    atmosphere, volumetric clouds, aerial perspective     │
 │ water           refraction, reflection, foam, underwater              │
 │ transparents    particles, glass                                      │
 │ fog             volumetric fog and light shafts                       │
 └──────────────────────────────────────────────────────────────────────┘
                              │ FSR Upscaling
                              ▼
                        DISPLAY RESOLUTION
 ┌──────────────────────────────────────────────────────────────────────┐
 │ post            bloom · depth of field · motion blur · exposure       │
 │ tonemap         display transform, SDR or HDR encoding                │
 │ UI              drawn to a separate target                            │
 │ present         FSR Frame Generation swapchain composites UI, paces   │
 └──────────────────────────────────────────────────────────────────────┘
```

Camera jitter comes from FSR's own sequence and is applied to the projection for
rasterization and to the ray origin for traced primary rays, as the SDK requires.

## Integrators

The lighting stage is the only part that differs between modes.

| Integrator | Primary visibility | Lighting | Output |
| --- | --- | --- | --- |
| **Hybrid** (default) | Rasterized | Sun: analytic × traced visibility. Local lights: stochastic traced. Indirect: one diffuse and one specular ray per pixel, further bounces from a world-space radiance cache | Denoiser signals |
| **Path traced** | Rasterized | Full multi-bounce path with next-event estimation and multiple importance sampling, terminated into the radiance cache | Denoiser signals |
| **Reference** | Traced, with lens and pixel filter | Unbiased path tracing, volumes included, progressive accumulation | Final image, no denoiser, no upscaler |

Hybrid and path traced emit the **same signal set**, so everything after the
lighting stage is shared. Details in
[05](05-ray-tracing-and-path-tracing.md).

## Transparency and special surfaces

- **Water** is shaded after opaque composite with traced reflection and
  refraction rays (one each per pixel; water is smooth enough that these need
  little denoising) and writes depth and motion so upscaling and frame generation
  treat it as a surface.
- **Clouds and fog** are volumetric and composited with their own temporal
  reconstruction before upscaling.
- **Particles and glass** are forward-shaded with lighting sampled from the
  radiance cache.

## Level of detail and streaming

- Meshes: discrete LOD chains at first; continuous cluster-hierarchy LOD is a
  stretch goal noted in the plan.
- Textures: mip streaming driven by GPU feedback from the material resolve pass.
- Terrain: quadtree tiles generated and cached on demand.
- Acceleration structures follow the same LOD selection as rasterization, with a
  bias so traced and rasterized surfaces agree.
