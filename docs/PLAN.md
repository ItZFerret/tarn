# Implementation plan

Status: **approved 2026-12-03. First pass through every milestone finished
2026-12-04; a second pass the same day closed most of the partials.** The
demo landscape runs end to end. What is still open is named in the table.

| Milestone | State | Open items |
| --- | --- | --- |
| M0 Foundations | Done | — |
| M1 RHI core | Done | Debug layer not exercised (needs Windows Graphics Tools); no DRED |
| M2 Render graph and geometry | Partial | Render graph drives only the post chain; no visibility buffer, meshlets or GPU culling |
| M3 FSR upscaling and display | Done | — |
| M4 Ray tracing and reference | Done | — |
| M5 Hybrid global illumination | Done except the radiance cache | World-space radiance cache (deliberately skipped, see below) |
| M6 Sky, clouds and fog | Done | — |
| M7 Terrain | Mostly done | 16 km regions, GPU generation |
| M8 Water | Mostly done | Waterfalls and white water; ripples are faint |
| M9 Real-time path tracing | Partial | Radiance caches (FSR Radiance Caching is built but compiled out) |
| M10 Frame generation | Done | Pacing measured, not tuned |
| M11 Polish and documentation | Mostly done | Texture streaming; `cargo xtask check` needs clippy installed |

The **Result** paragraphs under each milestone below describe the *first*
pass. Where they disagree with the [second pass](#second-pass-2026-12-04),
the second pass is current.

## Second pass (2026-12-04)

What the second pass added. Numbers are from the RX 9070 XT, release build;
captures are in the git-ignored `captures/`. Each section below says which
pieces were checked how.

- **M1.** Sampled-only textures created with `TextureUsage::UPLOADED` (every
  material, landscape and overlay texture) are placed in shared 64 MiB heaps
  that are not zeroed, small ones at 4 KiB alignment (`tarn_rhi::memory`).
  71 textures sit in 7 heaps, 375 of 448 MiB used. The image is unchanged
  (difference 1.6/255, the same as two runs of the old build). Render
  targets, storage textures and buffers stay committed, because some rely on
  starting at zero. The egui overlay (Tab) replaces the title-bar readout. A
  pass-constant guard skips a draw whose shader on disk expects more
  constants than the build provides, instead of faulting the GPU. Still not
  run under the debug layer.
- **M2.** `tarn_graph` now runs everything after lighting: FSR upscale, rain
  and snow, depth of field, motion blur, the compare view, bloom, the
  exposure meter and tonemap (6 passes, 12 transient textures served from 12
  pooled GPU textures). Before lighting, the frame is still a fixed sequence.
  Material textures are BC7/BC5 compressed and cached (208 MiB instead of
  832 MiB for the ground). No visibility buffer, meshlets or GPU culling.
- **M3.** HDR10 output (`r.hdr`).
- **M4.** FSR Ray Regeneration as an opt-in denoiser (`r.ray_regeneration`).
  Screenshots can be EXR (`--screenshot x.exr`). Split-screen compare
  (`r.compare`): the right half is the reference path tracer at the same
  camera, converging while the camera holds still. The reference's exposure
  meter was fixed; it had been about three times too dark.
- **M5.** Local lights with reservoir resampling (lanterns and a campfire at
  night). Checkerboard tracing (`r.checkerboard`, on in the low preset):
  trace time 1.57 → 1.22 ms, plus 0.05 ms to fill, difference 1.3/255. The
  **world-space radiance cache was deliberately not built**: the user asked to
  stay away from radiance caching until AMD's is no longer experimental, and
  the hand-written hash grid was set aside with it.
- **M6.** Night sky (moon and stars), volumetric fog with traced light shafts,
  weather (clear to storm and snow, `weather`, J) and seasons (`time.day`, M).
  The reference now **path traces the clouds** (`r.reference.clouds`, about
  37 ms per sample under overcast). Compared with it, the real-time clouds'
  undersides are too bright and too grey under overcast; the reference shows
  darker, bluer bases.
- **M7.** Geometric terrain LOD (coarse tiles at 2, 4, 8 and 16 samples with
  skirts and a screen-space error rule), grass. Still 8 km and generated on
  the CPU.
- **M8.** Caustics, underwater with Snell's window, water in the reference
  path tracer, and **water seen by real-time rays**: a reflected or bounced
  ray that crosses a river, lake or the sea now sees the water's Fresnel
  reflection and glow instead of the bed (+0.32 ms trace). **Interactive
  ripples**: a 128 m wave-equation window follows the camera; R or
  `water.stones` throws stones. The simulation is verified by difference
  images at the impact point, but in clear shallow water the rings are faint
  next to the caustics. Waterfalls came later the same day, with the
  volcanic island (below).
- **M9.** FSR Radiance Caching was integrated, hung the GPU on its first run,
  and is now compiled out behind the off-by-default `radiance-cache` cargo
  feature. Treat it as broken until proven otherwise.
- **M10.** Anti-Lag 2 (`r.antilag`, reported available), egui composited as
  frame generation's UI layer, and a pacing log (`app.pacing_log`). Ten
  seconds at 1600 x 900 on a 360 Hz display: without frame generation, 159 fps
  with p95 8.6 ms between presents; with it, 121 rendered and 243 displayed
  per second, display intervals p50 2.8 ms, p95 5.6 ms, with 99 of 2424
  frames held for three or more refreshes.
- **M11.** Depth of field, motion blur, quality presets (`r.preset`), grass.
  A shader test (`cargo test -p tarn_render --test shaders`) compiles every
  shader. **Not built:** texture streaming. `cargo xtask check` cannot run in
  full because clippy is not installed (`rustup component add clippy`);
  formatting, tests and the documentation build are clean.

## Volcanic island (2026-12-04, afternoon)

At the user's request: a new terrain "reminiscent of Hawaii with waterfalls
and river systems and a beautiful ocean", then "smoke from the volcano" and
"lava and lava bursts". `--set app.scene=volcanic`.

- **Terrain** (`tarn_terrain`, `Landform::Volcanic`,
  `TerrainDesc::volcanic_island`): an old shield with a summit plateau,
  windward sea cliffs and three amphitheater valleys cut after erosion, a
  leeward reef and lagoon, sea stacks, and a young cone with a pit crater.
  Six rivers plus hanging streams. Rivers are split at steep steps into
  reaches and `Waterfall`s with plunge pools. The crater's lake becomes a lava
  `Vent`, and a `LavaFlow` follows the routed flow to the sea, cut in as a
  channel between levees; rivers keep clear of it. The save format is now
  version 5, and cache names include the landform. The coastal island is
  unchanged bit for bit (checked: 0 differing heights).
- **Renderer** (`tarn_render::effects`, `shaders/effects/`): waterfalls,
  lava lakes and flows, and particles (smoke, steam, spray, lava bursts). See
  [11 As built](design/11-as-built.md), 09 Water.
- **Climate**: warmth by latitude (`Calendar::warmth`, 47° temperate to 20°
  tropical): mild all year, evergreen, no autumn, no snow below 4 km.
- **Viewer scene**: tinted ground, tree ferns and undergrowth, no plants on
  the lava or around the crater, lava lights that flare with the bursts, and
  a tour (dawn at the cliffs, the hero waterfall, the crater, the lava's sea
  entry at sunset, night offshore).
- **Checked:** CPU previews and tests. Screenshots of the cliffs and hero
  fall, the crater with a burst in flight, and the sea entry at sunset, all
  in `captures/volcanic_*.png`.
- **Not checked:** the tour end to end, the night views, and performance
  numbers.
- **Known issues:** grass grows right up to the crater rim (the ground masks
  have no "bare rock" signal; the forest mask alone is cleared). The smoke
  column is smooth rather than billowing. Lava lake crust shows faint
  concentric rings from the two-phase advection. Long mountainside cascades
  are drawn as waterfalls. Some falls on gentle slopes sit under the coarse
  terrain LOD at a distance.
- **Two GPU driver resets** happened during the first runs of the effects
  shaders. There were two suspects, neither proven: a ray query traced from
  the particles' vertex shader, and a shadow-ray origin that could become NaN
  on the waterfall ribbons. Both are gone (particles are shadowed by a
  heightmap march; ray origins are checked), and every run since was clean.

## Scene switching (2026-12-04, evening)

At the user's request: "Add scene switching to the panel so I can swap
between the different islands we generate". The panel's first line is now a
scene list (island, volcanic island, test scene). Picking one shows
"Loading…" for a frame, then releases everything on the GPU (renderer,
swapchain, Anti-Lag, device) and creates it afresh in the same window, by the
same code that starts and stops the viewer: the renderer cannot unload a
scene, and starting over leaves nothing of the old one behind. The render
settings, the date, weather and panel's choices carry over, and so does the
hour unless the tour sets it. The camera goes to the new scene's start (on its
tour, if the tour was on, or as `app.tour` says coming from the test scene),
and the latitude follows the scene unless `world.latitude` was set.
`--switch-to <scene>@<frame>` (repeatable) takes the same path in automated
runs, and "viewer ready" now logs the process's video memory
(`Device::video_memory_in_use`).

- **Checked:** one process at a time, frame generation off, all through
  `--switch-to`: test → island; island → volcanic with the panel showing (its
  fonts draw on the new renderer); volcanic → island (latitude back to 47°);
  and island → volcanic → island → volcanic in one run, where the process
  used 2541 MiB of video memory at both island loads and 2367 MiB at both
  volcanic ones, so a switch leaves nothing behind. All exited cleanly, no
  device removal.
- **Not checked:** picking from the list by hand (the runs went in by the
  option, which skips the list but not what it sets off); switching with
  frame generation on, where FSR owns the swapchain (the list is disabled
  then); the debug layer during a switch.
- **Limits:** loading takes 4 to 6 seconds, during which the window does not
  respond. A scene that fails to load (an island without its downloaded
  assets) closes the viewer with the error, as it would at start-up.

## Generated scenes, camera speed and wind (2026-12-04, evening)

At the user's request: "Make the free cam shift speed adjustable in the panel
so I can fly around faster, I'd also like to add a terrain generator menu so
I can generate new customizable scenes on the fly with foliage and such
included", and "Add wind options to the original panel as well".

- **Camera:** speed and Shift multiplier sliders (`camera.speed`,
  `camera.boost`).
- **Wind:** `Climate::wind_override` holds the wind's speed and direction
  while the weather changes everything else; the panel's "Set the wind by
  hand", or `wind.speed` and `wind.direction`.
- **Terrain generator** (apps/viewer/src/generator.rs): a window with the
  landform, seed, summit height, erosion, slope limit, sea depth, glaciation,
  rivers, side streams, lake size, forest, undergrowth, rocks, tree line and
  latitude. The terrain is generated on a background thread, then loaded
  through the scene switch as "Generated", dressed as the built-in island of
  its landform (`Scene::coastal`, `Scene::tropical`, planted by `Foliage`).
  Coastal scenes now also draw any waterfalls the terrain has (the built-in
  island has none, and is unchanged: same plants and memory). Size and
  resolution stay at 8 km and 2048 samples, the only ones the renderer has
  been tried with; plants go up to twice the usual. The `gen.*` variables
  give the starting recipe, and `--switch-to generated@N` generates one
  without the panel.
- **Checked:** one process at a time: the island with the wind set to 18 m/s
  (unchanged otherwise); a coastal terrain, seed 42, 2200 m and three rivers
  (generated in 8.9 s while the island kept rendering, then loaded); a
  volcanic one, seed 11, with forest, undergrowth and rocks all at 2× (16
  waterfalls, lava, 455,000 plants; the same video memory as the built-in
  volcanic island); the generator window's layout in a screenshot. No device
  removal.
- **Not checked:** using the window and sliders by hand (the runs went in
  through the `gen.*` variables); the extremes of every slider (lowest
  erosion, highest summits, eight rivers); how the generated scenes look up
  close at length.
- **Limits:** the tour of a generated scene follows the built-in island's
  plan and can pass through trees, so generated scenes start in free flight.
  Each landform keeps its layout, whatever the seed. Generated terrain is
  kept in memory only.

## Level of detail without popping (2026-12-04, evening)

At the user's request: "Come up with a solution for tree and grass lod,
currently trees are heavily noticable pop in same with grass".

- **Trees, rocks and plants:** a level of detail no longer gives way to the
  next at one distance. Over a band beyond its reach (a fifth of the reach,
  `LOD_FADE` in crates/tarn_render/src/scene.rs) the instance is drawn with
  both. A dither threshold, the same for both draws, gives each pixel to one
  of them, and the pattern moves every frame, so FSR's history blends the
  two into a cross-fade. The last level (the tree imposters at 1 to 2.5 km,
  rocks at 420 m and beyond, ferns at 70 m and beyond, all times the
  instance's scale) dissolves into nothing the same way. Every part of a
  prop changes over the same band, so a trunk fades out where the imposter
  that replaces the whole tree fades in. The fade code of each draw goes in
  a buffer beside the draw list (`g_root3` of `gbuffer.hlsl`).
- **Grass:** a blade used to appear at full height wherever the thinning
  with distance let it through. Now it grows out of the ground over the
  last stretch, and sinks back the other way, so the grass thins out at its
  30 m edge instead of blades popping.
- **Checked:** unit tests of the band arithmetic; the shader compile test;
  four runs one at a time with no fault: the island's start view, and three
  of the moving tour approaching the glade, where a close-up of the trees in
  their transition bands shows no stippling. G-buffer time on that frame was
  1.55 ms with the bands (twice) and 1.94 ms with them turned off. The
  extra draws in the bands cost nothing measurable; why the frame was faster
  with them is not understood.
- **Not checked:** how it looks in motion, by eye. A still image cannot show
  popping, and the bands could show as shimmer where FSR's history is cut
  short (fast turns).

## Haze in the land's shadow (2026-12-04, evening)

At the user's request: "Just noticed that the sun glow shows behind
terrain". With the sun low behind a ridge, a bright halo hung in front of
the mountains that hid it.

- **Cause:** the aerial perspective volume (the haze between the camera and
  the scene) let sunlight into the air everywhere except under clouds. The
  air in the land's shadow scattered the sun toward the eye, and with the
  sun near the line of sight the forward-scattering haze made a bright glow
  where only the mountain's dark face should be.
- **Fix:** shaders/sky/aerial_perspective.hlsl now shades the haze's
  sunlight by the land too: once per depth slice it marches the heightmap
  toward the sun (20 steps out to some 4.8 km, soft-edged), skipped above
  every summit (3500 m; no scene can exceed 3000 m) and well off the land. Light scattered more than once is
  left unshaded.
- **Cost:** the Sky pass went from 0.048 ms to 0.124 ms (a first version,
  marching at every step, cost 0.417 ms).
- **Checked:** a dawn view reproducing it (camera at -1450, 350, 270
  looking toward the sun, hour 5.25, clear): before and after are in
  captures/sun_glow_compare.png (a local capture, not in the repository),
  and the glow over the shadowed faces is greatly reduced, not gone. The 9 am start view is unchanged (mean difference 0.25 of 255).
  The test scene, which has no land, runs as before. No fault in any run.
- **Not checked:** the user's own valley view at hour 5.6, and motion. A
  soft halo remains right at the ridge line where the sun disk itself
  shows: probably bloom (not checked with bloom off), and the volume's coarseness (32 x 32 directions)
  blurs the shadow's edge.

## Screenshots from the viewer (2026-12-04, evening)

At the user's request: "Add a screenshot tool so I can capture raw images
and save them to a folder in my pictures folder", then "Make it so
screenshots are upscaled to 4K instead so theyre nice and sharp. Drop the exr
format".

- **Built:** `F12`, or the panel's **Screenshot** button, saves a PNG into
  `Tarn` in the user's Pictures folder (found through Windows, so a
  OneDrive-redirected one is used), named for the local date and time
  (apps/viewer/src/screenshots.rs; `app.screenshot.folder` overrides the
  folder). The picture is rendered for the purpose at 4K (3840 x 2160 for a
  16:9 window; the largest size of the window's shape within that otherwise;
  never smaller than the window) into a texture of its own, so the panel is
  never in it: the renderer is resized, renders 32 frames of the same view
  (camera and time held) so that FSR, the denoiser and the clouds rebuild
  their histories at that size, the last is read back, and the renderer is
  resized back. With frame generation on, the frame on screen is saved
  instead (rendering frames it does not see is untried). A held `F12` takes
  one; none are taken while two are still being written. Files are written
  on a thread of their own; closing the viewer waits for them. The first
  version also saved a raw linear HDR EXR; dropped at the user's request
  (`--screenshot name.exr` still saves one).
- **Fixed on the way:** a debug build of the viewer panicked on the first
  frame with the panel on (egui asserts that texture changes are marked as
  handled before they are dropped; the viewer never did). Seen with this
  change in place; that it happened before it too is inferred from the code,
  not reproduced. Release builds compile that assertion out.
- **Checked:** unit tests (the 4K size for several window shapes, file
  names never reused, the Pictures folder found: the OneDrive-redirected one
  on this machine); a run of the guided flight in a 1600 x 900 window with a
  capture forced at frame 20 (a temporary line, removed): a 3840 x 2160 PNG
  with no panel, sharp at full size (tree silhouettes clean, no ghosting or
  stipple), in 0.9 s with a debug build; the renderer went back to
  1067 x 600 upscaled to 1600 x 900 and the run finished without fault.
- **Not checked:** pressing `F12` itself and the panel's buttons by hand; a
  save into the real Pictures folder (the runs used a scratch folder); HDR10
  output on screen (the 4K target is 8-bit, so the tone mapper takes its SDR
  path); frame generation; the reference path tracer, which would get only
  32 samples at 4K; whether fewer than 32 frames would do.

Each milestone below has a **Result** paragraph saying what was built and
where it departs from the plan. [11 As built](design/11-as-built.md) describes
the renderer as it actually is, page by page against the design.

The plan is ordered so that every milestone ends with something visible on
screen, and so that the things everything else depends on (correct motion
vectors, the upscaler, a ground-truth renderer) exist early.

## Decisions to approve

These are explained in [00 Overview](design/00-overview.md). Approving the plan
approves them; any can be changed before work starts.

| # | Decision | Recommendation | Main alternative |
| --- | --- | --- | --- |
| D1 | Graphics API | Direct3D 12 only (Windows 11). The only API where the SDK provides Ray Regeneration and Radiance Caching | Vulkan: portable, but loses those two |
| D2 | Hardware floor | Ray tracing and mesh shaders required; no raster-only lighting | Add shadow-map and screen-space fallbacks (roughly doubles lighting work) |
| D3 | Shading language | HLSL with DXC | Slang |
| D4 | Tracing style | Inline ray queries in compute shaders | Ray tracing pipelines with hit shaders |
| D5 | G-buffer layout | Matches FSR input encodings exactly | — |
| D6 | Scope | Renderer library, viewer and examples; not a game engine | Add ECS, physics, editor (not planned) |
| D7 | Name | "Tarn" as a working name, `tarn_*` crates | Any name you prefer; cheap to change now |

## Prerequisites needing your go-ahead

The first three rows were approved and done in M0. The rest are requested when
their milestone starts.

| Item | Source | Why |
| --- | --- | --- |
| `git init` in this folder | local | Version control from the first commit |
| DirectX 12 Agility SDK | Microsoft NuGet package | Required by FSR Frame Generation 4; pins the D3D12 runtime |
| Rust crates listed in [01](design/01-architecture.md) | crates.io | Dependencies |
| Test scenes (Khronos glTF samples such as Sponza) | Khronos GitHub | Something to render before terrain exists |
| Optional: newer DXC release | Microsoft GitHub | The Windows SDK's DXC is already installed and is enough to start |
| Optional: Tracy profiler UI | GitHub | Viewing CPU/GPU profiles |

Already present on this machine: Rust 1.100 (MSVC), Visual Studio 2026, Windows
SDK 10.0.26100 with DXC, AMD FSR SDK 2.4.0 (in Downloads; it will be referenced
in place, with its signed DLLs copied into the build output).

## Milestones

Sizes are relative effort: S, M, L, XL.

### M0 — Foundations (S)

- Repository, workspace, crate skeletons, lint and format configuration,
  `#![deny(missing_docs)]`.
- `xtask`: `check`, `doc`, `stage` (DXC, Agility SDK and FSR DLLs into the output
  directory).
- Logging, Tracy zones, cvar system, error type.
- Guide book skeleton.

**Done when:** `cargo xtask check` passes on an empty-but-documented workspace and
the viewer opens a window.

**Result:** done. Notes for later milestones:

- The Agility SDK is pinned at 1.621.0 (`D3D12SDKVersion` 621) and staged into a
  `D3D12\` folder next to the executable; `tarn_rhi` must declare the same
  version and path in M1.
- Cargo 1.100 warns about unused dependencies, so skeleton crates declare a
  dependency only when they first use it. The allowed layering is still the
  table in [01](design/01-architecture.md).
- This machine has a leftover rustup in `%USERPROFILE%\.cargo\bin` that shadows
  `cargo fmt` and `cargo clippy`. `cargo xtask check` and `cargo xtask fmt` work
  around it; plain `cargo fmt` does not work here.
- The optional Tracy profiling feature builds with Visual Studio 2026.

### M1 — RHI core (L)

- Device with Agility SDK, adapter selection, debug layer, feature checks.
- Queues, command lists, fences, deferred destruction, memory allocator.
- Buffers, textures, samplers, bindless heap, single root signature.
- Shader compilation through DXC, disk cache, hot reload.
- Graphics, mesh-shader and compute pipelines.
- Plain DXGI presenter, resize, GPU timers, `egui` overlay.

**Done when:** a textured, bindless-sampled mesh spins on screen; editing its
shader updates the image live; the overlay shows GPU timings; the debug layer is
silent.

**Result:** done, in a deliberately simpler shape than planned.

- `tarn_rhi` is an immediate-mode layer: one command list per frame, handles
  into pools, automatic resource-state tracking, deferred destruction, a
  bindless descriptor heap behind a single root signature, GPU timers.
- Resources are *committed* (one allocation each). No sub-allocator was needed
  at this scale, so the `gpu-allocator` risk never came up.
- Shaders compile through DXC with a disk cache and hot reload (`tarn_shader`).
- Graphics and compute pipelines exist; mesh-shader pipelines do not, because
  M2 ended up not needing them.
- **No overlay.** The window title shows the frame rate and per-pass GPU
  timings, and the timings are logged when the viewer closes. `egui` was not
  integrated.
- **The debug layer has not been run.** Windows' optional "Graphics Tools"
  feature is not installed on this machine and installing it needs
  administrator rights. The code path exists (`--debug-layer`); the "debug
  layer is silent" criterion is therefore **unverified**. See the guide's
  troubleshooting chapter for the one-line install.

### M2 — Render graph and geometry (L)

- Render graph: declaration, culling, transient pool, transitions, histories,
  parallel recording, viewer introspection.
- Rust-to-HLSL shared struct generation.
- GPU scene: instance, mesh, meshlet, material tables; incremental updates.
- glTF import, meshlet building, texture compression and cache.
- Two-pass GPU culling, visibility buffer, material resolve, G-buffer in its
  final layout, motion vectors.
- Simple analytic sun and constant ambient, basic tonemap.

**Done when:** Sponza-class scenes render through the visibility buffer with
correct materials, every G-buffer target is viewable, and motion vectors are
verified by a reprojection-error debug view.

**Result:** partial. The image-producing parts are done; the planned
GPU-driven architecture was replaced by a simpler one.

- **No render graph.** `tarn_graph` is still a skeleton. The frame is a fixed
  sequence of passes written out in `tarn_render::frame`, with resource states
  tracked by the RHI. This was enough for one fixed pipeline and is the largest
  structural gap against the design.
- **No visibility buffer, meshlets or GPU culling.** Geometry is rasterized
  straight into the G-buffer by an ordinary vertex shader that pulls vertices
  from bindless buffers. Instances are grouped into 96 m cells and culled
  against the view frustum on the CPU; each surviving group is one instanced
  draw at the level of detail its distance calls for.
- GPU scene tables (instances, meshes, materials) are bindless and shared by
  rasterization and ray tracing, as planned. The structs are mirrored by hand
  in Rust and HLSL; there is no generator.
- glTF import is in `tarn_asset` (own accessor reading on top of the `gltf`
  crate's JSON parsing, parallel image decoding). Textures are uploaded as
  uncompressed RGBA8 with mip chains; there is no BC7 compression or texture
  cache.
- The G-buffer is in its final layout with motion vectors, and every target
  has a debug view (F2–F9). There is no reprojection-error view; motion
  vectors were verified through FSR and the denoiser instead.
- The test content is CC0 scans from Poly Haven rather than Sponza.

### M3 — FSR Upscaling and the display pipeline (M)

- `tarn_fsr`: loader, `sys` bindings, layout-probe test, capability report,
  message routing.
- Upscaler wrapper: jitter, quality modes, dynamic resolution, reset, mip bias,
  version listing.
- Camera model, auto exposure, bloom, tonemapping, SDR and HDR output.

**Done when:** FSR 4.1 runs in every quality mode with stable, sharp output on a
moving camera; switching to 3.1 works; the SDK's debug checker reports no
warnings; HDR output works on an HDR display.

**Result:** done except HDR.

- `tarn_fsr` loads the SDK's signed DLLs at run time, binds the whole API by
  hand (`sys`), and checks every struct's size and field offsets against the
  real headers with a compiled C++ probe (`tests/layout.rs`).
- `Upscaler` wraps FSR upscaling: jitter sequence, native / quality / balanced /
  performance / ultra-performance modes, sharpening, history reset, texture mip
  bias. On this machine the SDK selects **FSR 4.1.2**.
- Automatic exposure (a center-weighted log-average meter), bloom and the AgX
  tone curve are in.
- **SDR only.** HDR10 / scRGB output was not built.
- Dynamic resolution and choosing an older FSR version by hand are not exposed.

### M4 — Ray tracing core and the reference path tracer (L)

- BLAS build, compaction, refit; per-frame TLAS; build budgeting.
- Ray query helpers, hit resolution shared with raster material evaluation.
- BSDF library with shader unit tests.
- **Reference integrator**: progressive path tracing, sun and constant sky, EXR
  output, split-screen compare view.
- Traced sun shadows in the real-time path.
- Ray Regeneration wrapper, first with the dominant-light-visibility signal.

**Done when:** the reference renderer converges to a clean image of the test
scene; real-time traced sun shadows denoised by Ray Regeneration match it in
penumbra shape and contact.

**Result:** done except Ray Regeneration.

- One acceleration structure per mesh, built once; the top level is rebuilt
  every frame from the instance list. No compaction, refit or build budgeting
  (nothing in the demo deforms).
- Inline ray queries everywhere; a ray hit and a rasterized pixel evaluate the
  same material code.
- The reference integrator is a progressive path tracer (`r.lighting=reference`,
  or P twice in the viewer). It writes PNG screenshots, not EXR, and there is no
  split-screen compare view; comparisons are made with
  `cargo xtask image compare`.
- Real-time sun shadows are traced and denoised by Tarn's **own** denoiser.
  **FSR Ray Regeneration is bound but not integrated**: the wrapper was not
  written.

### M5 — Hybrid global illumination (L)

- Indirect diffuse and specular rays, local light sampling.
- World-space radiance cache.
- Full signal set through Ray Regeneration; demodulation and composite.
- Built-in fallback denoiser.
- Checkerboard tracing option.

**Done when:** an interior and an exterior test scene are within an agreed error
of the reference at 60 fps; disabling Ray Regeneration falls back cleanly.

**Result:** partial.

- One diffuse and one specular indirect ray per pixel, demodulated, denoised
  (temporal accumulation, then an edge-stopping a-trous filter) and composited.
- Light arriving at the end of a ray comes from the sun, the sky, and last
  frame's lit image where the hit point is on screen; a sky-based ambient
  estimate otherwise. This stands in for the planned world-space radiance cache.
- **No local lights**: the sun and sky are the only light sources.
- No checkerboard tracing; no numeric error metric was agreed or measured. The
  hybrid image was compared by eye against the reference in the outdoor test
  scene and the landscape. No interior scene was built.

### M6 — Sky, clouds and fog (L)

- Atmosphere tables, sky rendering, aerial perspective, time of day, night sky.
- Sky as a light for all integrators (importance map).
- Cloud noise generation, weather map, ray march, temporal reconstruction,
  cloud shadow map.
- Volumetric fog with traced light shafts.
- Reference: path-traced atmosphere and clouds.

**Done when:** a full day cycle with changing cloud cover looks right, cloud
shadows move across the scene consistently in raster and traced lighting, and
the real-time clouds are compared against the path-traced ones.

**Result:** mostly done.

- Physically based atmosphere after Hillaire (transmittance, multiple
  scattering, sky-view and aerial-perspective tables), sun elevation and
  azimuth, haze. The sky lights every integrator.
- Volumetric clouds after Nubis / Frostbite: generated Perlin-Worley noise,
  weather coverage, half-resolution ray march with temporal reconstruction,
  and a cloud shadow map that rasterized and traced lighting both read.
- Aerial perspective gives distance haze. **There is no separate volumetric
  fog and no traced light shafts.**
- **No night sky** (no stars or moon); the sun going below the horizon simply
  gets dark.
- The reference path tracer composites the real-time clouds instead of path
  tracing them, so clouds have no ground truth to compare against.

### M7 — Terrain (XL)

- Generation stages 1–8 with on-disk caching and per-stage debug views.
- Tiled generation for large regions.
- Quadtree rendering with morphing, terrain BLAS tiles.
- Terrain material: layers, triplanar, height blending, wetness, snow.
- Rock and tree scatter with instanced acceleration structures.

**Done when:** a 16 km generated landscape with recognizable valleys, ridges and
river beds can be flown over at target frame rate with traced shadows and GI, and
no visible LOD popping.

**Result:** mostly done, at 8 km rather than 16 km.

- `tarn_terrain` generates an 8192 m coastal mountain landscape on the CPU at
  2048 x 2048 samples: base landform, stream-power fluvial erosion, thermal
  erosion, droplet hydraulic erosion, hydrology, a river through a lake to the
  sea, material masks and scatter. Deterministic, about ten seconds, cached on
  disk afterwards.
- The ground is drawn as **full-resolution tiles** that are ordinary meshes
  with their own acceleration structures. There is no quadtree, morphing or
  geometric LOD; at this size none was needed for frame rate.
- Terrain material: eight ground kinds blended per pixel from slope, altitude
  and four masks, with scanned Poly Haven textures, distance-dependent tiling
  to hide repetition, side projection (triplanar) on rock faces, wet ground near
  water, and a canopy colour for distant forest.
- Scatter: about 250,000 trees, 29,000 rocks and 250,000 ferns. Trees and
  rocks have LOD chains (thinned cards, vertex clustering) ending in a baked
  imposter for trees; rays see a simplified level.
- **LOD switches** used to show as pops when flying fast. Since 2026-12-04
  they dissolve over a band (see "Level of detail without popping" above).
  The mid-distance tree level still looks thinner than the others.

### M8 — Water (XL)

- Ocean: spectrum, FFT cascades, displacement, foam, geometry, water BLAS.
- Water optics: traced reflection and refraction, absorption and scattering,
  caustics, underwater.
- Shoreline interaction using terrain data.
- Rivers and lakes from the hydrology graph: meshes, flow maps, white water,
  waterfalls.
- Interactive shallow-water window.
- Reference: path-traced water.

**Done when:** ocean, a river from source to mouth, and a lake are in one scene;
waves meet the beach without clipping; an object dropped in water makes ripples;
real-time water is compared against the reference.

**Result:** partial. Ocean, river and lake are in one scene and look good from
above the surface; the interactive and optical extras are not built.

- Ocean: wind-driven spectrum, three FFT cascades simulated on the GPU,
  displacement with choppy crests, persistent foam from breaking waves, shore
  foam and wave damping in shallow water from the terrain's depth.
- Rivers and lakes: surface meshes built from the hydrology, carrying the
  current's velocity so ripples drift downstream.
- Optics: traced mirror reflections (all geometry near the camera, terrain
  only beyond 140 m), refraction of the image behind the surface, depth-based
  absorption and scattering, sun glint with roughness from unresolved ripples.
- Water is a **forward pass drawn after lighting**. It is not in the G-buffer
  or the acceleration structure, so it casts no shadows, does not appear in
  other reflections, and **is absent from the reference path tracer**.
- **Not built:** caustics, underwater rendering (the camera must stay above
  water), waterfalls and white water, the interactive shallow-water window.
- From high altitude the ocean's largest cascade can be seen to repeat.

### M9 — Real-time path tracing and Radiance Caching (L)

- Multi-bounce real-time integrator sharing the hybrid signal path.
- Cache interface with hash-grid backend.
- FSR Radiance Caching backend (preview API), including self-training.
- Reservoir resampling for many local lights, with decorrelation.

**Done when:** path-traced mode runs the landscape scene at the target frame
rate, and switching cache backends is a runtime toggle.

**Result:** partial: the integrator only.

- `r.lighting=pathtraced` (P in the viewer) extends each indirect ray into a
  full path: sun sampling at every hit, lobe selection as in the reference,
  Russian roulette, `r.pathtraced.bounces` (default 3) surfaces deep. It shares
  the hybrid mode's signals, denoiser and composite.
- It runs the landscape well inside the frame budget (see the measurements
  under M11).
- **No radiance cache of either kind** (hash grid or FSR Radiance Caching) and
  **no reservoir resampling**. The end of a path falls back to the same
  screen-history lookup as the hybrid mode. Outdoors, with one sun and the
  sky, the two modes look nearly identical; the difference would show indoors.

### M10 — Frame generation and presentation polish (M)

- FSR frame-generation swapchain presenter, UI composition target.
- Frame generation context: configure, prepare, dispatch; async workload.
- Anti-Lag 2.
- Pacing validation, fullscreen and HDR transitions, clean shutdown.

**Done when:** frame generation doubles presented frame rate with stable pacing,
UI text stays sharp, and toggling it at runtime is glitch-free.

**Result:** partial: frame generation works; the polish around it is not done.

- `FrameGenerator` creates FSR's frame-generation swapchain in place of the
  window's own, configures and dispatches the generation context each frame,
  and shuts down in the order the SDK requires. Start the viewer with
  `--set r.frame_generation=true`; G toggles it while running.
- **Verified by counters only**: over test runs FSR reported one generated
  frame per rendered frame (873 of each in a five-second run) and shut down
  cleanly. Generated frames cannot be captured by the screenshot path, so
  their image quality and pacing were **not inspected**. Please judge it by
  eye.
- **Not built:** Anti-Lag 2, a UI composition target (there is no UI), HDR,
  asynchronous workloads, pacing measurements. Resizing the window while
  frame generation is on is implemented but untested.

### M11 — Polish, performance and documentation (L)

- Performance pass against the frame budget; scalability presets.
- Depth of field, motion blur, color grading.
- Ground cover and grass; mesh LOD improvements.
- Texture streaming with GPU feedback.
- Guide book complete; all examples written; API review for consistency.

**Done when:** the showcase scene meets the performance targets in
[00](design/00-overview.md), `cargo xtask check` is clean, and a newcomer can
follow the guide from install to a rendered landscape.

**Result:** partial.

- The showcase is the island with a guided flight: out at sea at dawn, into
  the bay, up the river to the lake, under the trees, over the forest, among
  the peaks and back, with the sun rising as it goes. It starts by default;
  T hands the camera over.
- `cargo xtask check` is clean (formatting, clippy with warnings as errors,
  all tests, documentation build with broken links as errors).
- The guide covers install, the demo, settings, using the library and
  troubleshooting.
- Measured on the target machine (RX 9070 XT), release build, FSR quality
  mode, forest stretch of the flight:

  | Output | Rendered at | Mode | Frame rate |
  | --- | --- | --- | --- |
  | 1600 x 900 | 1067 x 600 | hybrid | about 180 fps |
  | 1600 x 900 | 1067 x 600 | path traced, 3 bounces | about 170 fps |
  | 2560 x 1440 | 1707 x 960 | hybrid | about 88 fps |

- **Not built:** depth of field, motion blur, colour grading beyond contrast
  and saturation, grass and ground cover, texture streaming, scalability
  presets, examples beyond the viewer.

## What is left

In rough order of value for the look and the architecture:

1. Verify under the D3D12 debug layer once Graphics Tools is installed, and
   add DRED breadcrumbs so a GPU fault names the pass.
2. Real-time cloud multiple scattering, which the path-traced clouds show to
   be too bright under overcast.
3. Smoother LOD transitions (cross-fade), and a better mid-distance tree.
4. A radiance cache, once FSR Radiance Caching is no longer experimental
   (this is what would make the path-traced mode earn its name indoors).
5. The rest of the render graph (the passes before lighting), then the
   visibility buffer, meshlets and GPU culling, once scenes outgrow the
   CPU-culled path.
6. GPU terrain generation and 16 km regions.
7. Texture streaming, once textures no longer fit comfortably (today about
   375 MiB of a 16 GB card).
8. Stronger ripples in shallow water. Waterfalls exist now, on the volcanic
   island only; most of its 16 "falls" are steep cascades down 40° slopes
   rather than free-falling curtains, which the ribbon shader treats alike.

## Dependency order

```
M0 → M1 → M2 → M3 → M4 → M5 ─┬→ M6 ─┬→ M7 → M8
                              │      │
                              └──────┴→ M9 → M10 → M11
```

M6 (sky and clouds) can start any time after M4. M10 (frame generation) can be
pulled earlier, any time after M3, if you want to see it sooner.

## Stretch goals (not scheduled)

- Continuous cluster-hierarchy mesh LOD.
- Terrain virtual texture cache.
- Volumetric path tracing of clouds in real-time mode.
- Vulkan backend.
- Weather effects: rain, snow, wet surfaces responding over time.

## Risks

| Risk | Likelihood | Mitigation |
| --- | --- | --- |
| Hand-written FSR bindings drift from the headers | Medium | Layout-probe test compiled from the real headers; bindings regenerated per SDK update |
| Radiance Caching is a preview API and may change or misbehave | High | Behind the cache interface with a working in-house backend; scheduled late |
| Agility SDK opt-in is awkward from a Rust executable | Medium | Two known mechanisms; decided in M1 with a small spike |
| `gpu-allocator` incompatible with the chosen `windows` version | Medium | Small in-house allocator as fallback |
| Frame-generation swapchain constraints (threading, multiple submissions) clash with the RHI | Medium | Presenter abstraction designed for it from M1 |
| Terrain raster and ray-traced LOD disagree, causing shadow artifacts | Medium | Same grid and LOD for both, LOD-scaled ray bias, debug view for BLAS LOD |
| Scope: this is a large project | High | Each milestone is independently demonstrable; XL milestones are split into reviewable steps when they start |
| Real-time techniques look wrong and nobody notices | Medium | Reference path tracer from M4 and golden-image comparisons |
| Driver-specific issues on RDNA 4 with new features | Medium | Debug layer, DRED, GPU-based validation; fallbacks for every FSR feature |

## How we will work

- One milestone at a time. At the start of each, the milestone is broken into
  steps; at the end, its exit criteria are demonstrated in the viewer.
- Design pages are updated when implementation teaches us something. They stay
  the source of truth for *why*.
- Each feature lands with rustdoc, a guide chapter, an example and debug views.
- Commits only when you ask for them.
