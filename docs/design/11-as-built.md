# 11 — As built

Pages 00 to 10 are the *design*: what Tarn is meant to become and why. This
page is the *implementation*: what exists after the first pass through every
milestone and the second pass that closed most partials (2026-12-04), and
where it is simpler than, or different from, the design. When the two
disagree, this page describes the code.

The short version: the design describes a GPU-driven engine with a render
graph. What was built is a smaller renderer that produces the same kind of
image for one landscape. The passes up to and including lighting run in a
fixed order; everything after lighting runs through the `tarn_graph` render
graph. The open items are listed in the [plan](../PLAN.md#what-is-left), and
its [second pass](../PLAN.md#second-pass-2026-12-04) section lists what
changed most recently. Where a page-by-page section below still says
something is missing that the plan's second pass lists as built, the plan is
current.

## The frame, as it runs

Names in **bold** are the GPU timer labels shown in the overlay (Tab) and
logged when the viewer closes. Passes 1 to 13 are a fixed sequence in
`crates/tarn_render/src/renderer.rs`; passes 14 to 21 are declared to the
render graph, which skips the ones whose output nothing reads, gives
transient textures from a pool, and places the transitions.

| # | Pass | Resolution | What it does |
| --- | --- | --- | --- |
| 1 | **Ripples** | 512² cells | Steps the interactive ripple window around the camera |
| 2 | **Sky** | small tables | Atmosphere lookup tables for the current sun |
| 3 | **Cloud maps** | small tables | Cloud shadow map and the sky panorama rays see |
| 4 | **Ocean waves** | 3 x 512² tiles | Spectrum, inverse FFT, displacement, slopes, foam (when there is sea) |
| 5 | **G-buffer** | render | Rasterizes visible instances, terrain and grass; writes albedo, normal, roughness and metalness, emission, motion, depth |
| 6 | **Clouds** | half render | Ray-marched clouds, reconstructed over time |
| 7 | **Trace** | render | One sun shadow ray, one diffuse and one specular ray per pixel (or whole paths in path-traced mode); rays that cross water see it |
| 8 | **Checkerboard fill** | render | Only with `r.checkerboard`: fills the pixels not traced this frame |
| 9 | **Denoise** | render | Temporal accumulation, then an edge-stopping blur, per signal (or FSR Ray Regeneration) |
| 10 | **Local lights** | render | Lanterns and campfire, sampled with reservoir resampling |
| 11 | **Composite** | render | Sun lighting x shadow + indirect x albedo + emission; sky and clouds behind |
| 12 | **Water surfaces** | render | Ocean, rivers and lakes drawn over the lit image with traced reflections |
| 13 | **Fog**, **Under water** | render | Volumetric fog with traced light shafts; the view from below the surface |
| 14 | **FSR upscale** | render → display | Temporal upscaling and anti-aliasing |
| 15 | **Rain and snow** | display | Falling precipitation |
| 16 | **Depth of field** | display | Only with `r.dof` |
| 17 | **Motion blur** | display | Only with `r.motion_blur` above 0 |
| 18 | **Compare** | display | Only with `r.compare`: the reference path tracer on the right half |
| 19 | **Bloom** | display | Blurred highlights |
| 20 | **Exposure meter** | display | Measures the image for automatic exposure |
| 21 | **Tonemap** | display | Exposure, AgX tone curve, SDR or HDR10 output encoding |

In reference mode, passes 7 to 13 are replaced by one progressive
path-tracing pass that accumulates a sample per pixel per frame; it traces
water and, with `r.reference.clouds`, the clouds as well.

After the frame, if frame generation is on, FSR is handed depth and motion
vectors and synthesizes one in-between frame inside its own swapchain.

## Page by page

### 01 Architecture

- The crate layering is as designed, with two exceptions: `tarn_asset` depends
  on `tarn_rhi` (for texture formats), and landscape description types live in
  `tarn_scene` while the facade crate `tarn` wires the terrain generator to
  the renderer (`tarn::world`, `tarn::props`).
- `tarn_graph` is an empty skeleton.
- There are no examples beyond the viewer and `tarn_asset`'s `inspect`.
- Rendering is single-threaded. Loading uses `rayon` (image decoding, terrain
  generation, imposter baking).

### 02 RHI

- Immediate mode: one command list per frame, recorded in order and submitted
  once. No parallel recording.
- Most resources are committed (one allocation each). Textures that are only
  sampled and are uploaded in full (`TextureUsage::UPLOADED`: material,
  landscape and overlay textures) are placed in shared 64 MiB heaps that are
  not zeroed, small ones at 4 KiB alignment (`tarn_rhi::memory`, a first-fit
  free list per heap). Render targets, storage textures and buffers stay
  committed because some of them rely on starting at zero.
- Each pipeline knows the size of the pass constants its shaders read (from
  DXC reflection). A draw or dispatch given fewer is skipped with one error,
  so a build older than the shaders on disk draws an incomplete frame instead
  of faulting the GPU.
- Resource states are tracked per texture and buffer and transitioned
  automatically when a pass declares how it uses them.
- One root signature, one bindless descriptor heap (`ResourceDescriptorHeap`),
  four root constants per draw or dispatch.
- No mesh-shader pipelines.
- The debug layer has not been exercised on this machine (it needs the
  optional Windows "Graphics Tools" feature). Treat D3D12 validation
  cleanliness as unknown.
- The swapchain can be created by a caller-supplied function, which is how the
  FSR frame-generation swapchain is slotted in.

### 03 Render graph and shaders

- The render graph (`tarn_graph`) runs the passes after lighting (see the
  frame table above). Passes declare what they read and write; the graph
  culls passes whose output nothing reads, serves transient textures from a
  pool that survives across frames (cleared on resize), inserts the
  transitions and wraps each pass in a GPU timer. The log line
  `render graph: N of M passes ran; ...` reports it when it changes. The
  passes before and during lighting are still a fixed sequence over targets
  created once per resolution in `tarn_render::targets`.
- `cargo test -p tarn_render --test shaders` compiles every shader entry point
  under `shaders/`.
- The shader toolchain is as designed: HLSL 2021, DXC, Shader Model 6.6, a
  disk cache keyed by a hash of sources and options, and hot reload by watching
  every included file. Edit a file under `shaders/` while the viewer runs and
  the change appears.
- Shared structs are written twice, in Rust and in HLSL, by hand.

### 04 Frame pipeline

- No visibility buffer, meshlets or two-pass GPU culling. Instances are sorted
  into 96 m cells on the CPU; each frame the cells are tested against the view
  frustum and every surviving (mesh, level of detail) group becomes one
  instanced draw. The vertex shader pulls vertices from bindless buffers.
- Levels of detail are whole meshes chosen by projected size. A level can
  carry its own material, which is how a tree turns into an imposter card.
  There is no switch at a single distance: over a band beyond each level's
  reach (a fifth of it) the instance is drawn with both levels, which split
  the pixels between them by a dither pattern that moves every frame, and
  FSR's history blends that into a cross-fade. The last level fades into
  nothing the same way. Grass blades grow out of the ground as they come
  within range instead of appearing whole.
- The G-buffer layout and motion-vector convention match what FSR expects, as
  designed.
- Textures are uncompressed RGBA8 with full mip chains. All of them are
  resident; there is no streaming.
- Positions are world-space `f32`. The 8 km landscape is centered on the
  origin, which keeps precision adequate; there is no camera-relative
  rendering.

### 05 Ray tracing and path tracing

- One bottom-level structure per mesh, built once. The top level is rebuilt
  from scratch every frame. Instances are tagged *land* or *props* so a ray can
  choose to see only the terrain.
- Rays see a simplified level of each tree and rock, not the drawn one.
- Hybrid mode: one bounce. The light at the far end of an indirect ray is the
  sun (traced shadow), the sky, and the previous frame's lit image where the
  hit point was on screen.
- Path-traced mode: the same pass with `bounces` raised; no radiance cache, no
  reservoir resampling, no local lights.
- Denoiser: Tarn's own temporal + a-trous filter. FSR Ray Regeneration is not
  wired up.
- Reference mode: progressive, unbiased, sun and sky only. It composites the
  real-time clouds and does not render water.

### 06 FSR integration

| Feature | State |
| --- | --- |
| Loader, raw bindings, header layout test | Done, whole SDK surface |
| Upscaling (FSR 4.1.2 on this machine) | Done: all quality modes, sharpening, reset, mip bias |
| Frame generation | Works; counters verified, image quality not inspected. No Anti-Lag 2, HDR or UI composition |
| Ray Regeneration | Bound only |
| Radiance Caching | Bound only |

Without the SDK's DLLs the renderer falls back to rendering at display
resolution with no temporal anti-aliasing.

### 07 Sky and clouds

- Atmosphere and clouds are as designed in outline (Hillaire's tables; a
  Nubis-style density model, half-resolution march, temporal reconstruction,
  cloud shadow map).
- The aerial perspective volume shades the haze's sunlight by the land as
  well as the clouds: a short heightmap march toward the sun per depth slice
  (multiple scattering stays unshaded).
- Not built: night sky, a separate volumetric fog with traced light shafts,
  path-traced clouds for the reference, a sky importance map (the sky is
  sampled uniformly by the BSDF, the sun explicitly).

### 08 Terrain

- Generation runs on the CPU, at one resolution (2048² over 8192 m), and is
  cached as a single file under `assets/cache/`. No tiled generation.
- Rendering uses full-resolution mesh tiles with one acceleration structure
  each. No quadtree or morphing.
- The material is evaluated per pixel and per ray hit by the same function,
  so rasterized and traced ground agree.
- Scatter is done at load time on the CPU. Trees have four levels: full model,
  a thinned version, a baked imposter (three upright cards and one flat one,
  with a normal map of the real model), and a coarse proxy for rays. Beyond
  about a kilometer trees are not drawn; the ground takes on the forest
  canopy's colour instead.

### 09 Water

- Ocean simulation as designed (three FFT cascades with foam).
- Ocean geometry is a camera-centered grid that coarsens with distance;
  rivers and lakes are meshes from the hydrology data.
- Water is shaded in a forward pass after lighting and before upscaling. It
  is not part of the G-buffer or the acceleration structure.
- Reflections are traced: all geometry for the first 140 m of the ray, terrain
  only beyond. Refraction bends and tints the image already rendered behind
  the surface.
- Not built at first: caustics, underwater, waterfalls and white water,
  interactive ripples, path-traced water. The second pass added all but
  white water; the volcanic island (below) added waterfalls.
- **Waterfalls, lava and particles** (`tarn_render::effects`,
  `shaders/effects/`) are drawn after the water surfaces, straight into the
  scene color. Waterfalls are ribbons whose streaks scroll in travel time
  and whose motion vectors follow the falling water (so the upscaler keeps
  the streaks). Lava is a cracked crust dragged along by the flow. Smoke,
  steam, spray and lava bursts are stateless billboards whose positions are
  functions of time. None of them is in the acceleration structure. They
  cast no shadows and do not show in reflections or in the reference path
  tracer. Particles are shadowed by a march over the terrain heightmap, not
  by rays: ray queries stay out of vertex shaders (one there was a suspect,
  never proven, in a GPU driver reset during development). The lava's light reaches the scene through local lights that
  the viewer places and flares with the bursts (`lava_burst_glow`).

### 10 Post and display

- Built: automatic exposure, bloom, the AgX tone curve, contrast and
  saturation, SDR output.
- Not built: HDR output, depth of field, motion blur, a colour-grading
  pipeline.

## Things that surprised us

- **Frame generation needs its swapchain from the first frame.** FSR replaces
  the window's swapchain rather than wrapping it, so the choice is made at
  startup (`r.frame_generation`); the G key only pauses and resumes it.
- **Trees dominate everything.** A quarter of a million trees are affordable
  only because the far ones are four quads each, and reflections of them in
  water were noise until rays past 140 m were restricted to terrain coloured
  like canopy.
- **Outdoors, one bounce is nearly enough.** With a single sun and a bright
  sky, the path-traced mode's extra bounces change the image very little. It
  will matter for interiors and local lights, neither of which exist yet.
- **CPU culling was sufficient.** Grouping instances into cells keeps the
  per-frame CPU work to a few thousand box tests, which is why the GPU-driven
  path was never needed for this scene.
