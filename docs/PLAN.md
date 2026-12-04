# Implementation plan

Status: **approved 2026-12-03. M0 is complete; M1 is next.**

| Milestone | State |
| --- | --- |
| M0 Foundations | Done |
| M1 RHI core | Next |
| M2 – M11 | Not started |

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

### M3 — FSR Upscaling and the display pipeline (M)

- `tarn_fsr`: loader, `sys` bindings, layout-probe test, capability report,
  message routing.
- Upscaler wrapper: jitter, quality modes, dynamic resolution, reset, mip bias,
  version listing.
- Camera model, auto exposure, bloom, tonemapping, SDR and HDR output.

**Done when:** FSR 4.1 runs in every quality mode with stable, sharp output on a
moving camera; switching to 3.1 works; the SDK's debug checker reports no
warnings; HDR output works on an HDR display.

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

### M5 — Hybrid global illumination (L)

- Indirect diffuse and specular rays, local light sampling.
- World-space radiance cache.
- Full signal set through Ray Regeneration; demodulation and composite.
- Built-in fallback denoiser.
- Checkerboard tracing option.

**Done when:** an interior and an exterior test scene are within an agreed error
of the reference at 60 fps; disabling Ray Regeneration falls back cleanly.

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

### M7 — Terrain (XL)

- Generation stages 1–8 with on-disk caching and per-stage debug views.
- Tiled generation for large regions.
- Quadtree rendering with morphing, terrain BLAS tiles.
- Terrain material: layers, triplanar, height blending, wetness, snow.
- Rock and tree scatter with instanced acceleration structures.

**Done when:** a 16 km generated landscape with recognizable valleys, ridges and
river beds can be flown over at target frame rate with traced shadows and GI, and
no visible LOD popping.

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

### M9 — Real-time path tracing and Radiance Caching (L)

- Multi-bounce real-time integrator sharing the hybrid signal path.
- Cache interface with hash-grid backend.
- FSR Radiance Caching backend (preview API), including self-training.
- Reservoir resampling for many local lights, with decorrelation.

**Done when:** path-traced mode runs the landscape scene at the target frame
rate, and switching cache backends is a runtime toggle.

### M10 — Frame generation and presentation polish (M)

- FSR frame-generation swapchain presenter, UI composition target.
- Frame generation context: configure, prepare, dispatch; async workload.
- Anti-Lag 2.
- Pacing validation, fullscreen and HDR transitions, clean shutdown.

**Done when:** frame generation doubles presented frame rate with stable pacing,
UI text stays sharp, and toggling it at runtime is glitch-free.

### M11 — Polish, performance and documentation (L)

- Performance pass against the frame budget; scalability presets.
- Depth of field, motion blur, color grading.
- Ground cover and grass; mesh LOD improvements.
- Texture streaming with GPU feedback.
- Guide book complete; all examples written; API review for consistency.

**Done when:** the showcase scene meets the performance targets in
[00](design/00-overview.md), `cargo xtask check` is clean, and a newcomer can
follow the guide from install to a rendered landscape.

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
