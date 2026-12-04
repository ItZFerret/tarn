# 00 — Overview

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

## Vision

A renderer that makes large natural landscapes look real and run fast: mountains
shaped by erosion, rivers that follow the terrain they carved, an ocean driven by
wind, clouds that light and shadow the world below, and lighting that is traced
rather than faked. It should be pleasant to use (a small, obvious API), pleasant to
work on (clear layering, hot reload, good debug views) and documented end to end.

## Goals

1. **Visual quality first, measured against ground truth.** A reference path tracer
   lives in the same codebase and renders the same scene. Every real-time technique
   is judged against it.
2. **Performance on real hardware.** GPU-driven rendering, no per-object CPU work in
   the hot path, explicit frame-time budgets, built-in GPU profiling from day one.
3. **One lighting model, three integrators.** Hybrid (raster visibility + traced
   lighting), real-time path tracing, and reference path tracing share one scene,
   one material system and one BSDF library.
4. **Full AMD FSR support.** Upscaling 4.1 (ML) with 3.1 fallback, Frame
   Generation 4 (ML), Ray Regeneration (ML denoiser), Radiance Caching (preview).
5. **Natural-world features are first-class**, not plugins: atmosphere, volumetric
   clouds, procedural terrain, ocean, rivers, lakes.
6. **Intuitive.** A newcomer renders a lit landscape in about twenty lines.
7. **Fully documented.** Every public item has rustdoc; every subsystem has a design
   page and a guide chapter; every shader file states its inputs and outputs.

## Non-goals

- A full game engine. No physics, audio, networking, scripting, editor or ECS.
  Tarn is a renderer library plus a viewer application. Folding it into an engine
  later is possible because the public API is a plain scene description.
- Broad hardware fallback. Tarn requires hardware ray tracing and mesh shaders.
  There is no rasterization-only lighting path.
- Multiple graphics APIs at launch (see decision D1).
- Skinned characters, cloth, hair. Rigid and vertex-animated geometry only until
  the landscape features are complete.

## Target hardware

| | Minimum to run | Development target |
| --- | --- | --- |
| GPU | DirectX 12 Ultimate class (DXR 1.1, mesh shaders, Shader Model 6.6) | AMD Radeon RX 9070 XT (16 GB) |
| OS | Windows 11 | Windows 11 |
| ML upscaling (FSR 4.1) | Radeon RX 6000 series or newer; other GPUs get FSR 3.1 | yes |
| ML frame generation, Ray Regeneration, Radiance Caching | Radeon RX 9000 series or newer | yes |

On GPUs without Ray Regeneration, Tarn falls back to a built-in spatiotemporal
denoiser (lower quality, same inputs). Frame generation falls back to FSR 3.1
frame generation, which runs on any vendor.

## Performance targets

Targets, not measurements. Output 3840x2160, FSR Performance mode (1920x1080
internal), RX 9070 XT.

| Mode | Target | Notes |
| --- | --- | --- |
| Hybrid | 60 fps rendered, 120 fps presented with frame generation | default mode |
| Real-time path tracing | 30–45 fps rendered, 60–90 presented | 1 sample per pixel, radiance cache, Ray Regeneration |
| Reference | not real-time | progressive accumulation to convergence |

Hybrid frame budget (16.6 ms):

| Stage | Budget |
| --- | --- |
| Culling, visibility buffer, material resolve | 2.0 ms |
| Ray-traced shadows, diffuse GI, reflections | 5.0 ms |
| Ray Regeneration denoise | 2.5 ms |
| Sky, clouds, fog | 2.0 ms |
| Water, transparents | 1.5 ms |
| FSR upscale (SDK reference figure: 1.3 ms at 4K on this GPU) | 1.3 ms |
| Post-processing | 1.0 ms |
| Slack | 1.3 ms |

## Key decisions

Each of these is a recommendation that needs approval. Alternatives are listed so
the trade-off is visible.

### D1 — Direct3D 12 only, through the `windows` crate

The FSR SDK 2.4.0 on this machine ships Upscaling and Frame Generation for both
DirectX 12 and Vulkan, but **Ray Regeneration and Radiance Caching are DirectX 12
only** (its readme lists Vulkan as unsupported for both). "Full FSR support" is
therefore only achievable on D3D12. D3D12 also gives first-class DXR and mesh
shaders with mature AMD drivers.

- Cost: Windows only.
- Mitigation: the RHI exposes no D3D12 types upward, so a Vulkan backend (via
  `ash`) can be added later as a second implementation of the same module. It
  would run without Ray Regeneration and Radiance Caching until AMD ships them.
- Rejected: `wgpu` (no access to the native handles and swapchain control FSR
  needs, limited ray tracing); Vulkan-first (loses the two ML ray tracing
  features, which matter most for path tracing quality).

### D2 — Ray tracing hardware is required

One lighting path instead of two. Shadows, global illumination and reflections are
always traced; primary visibility is rasterized in real-time modes because it is
cheaper and gives exact motion vectors. No shadow maps, no screen-space
reflections, no light probes to maintain.

### D3 — HLSL compiled with DXC

HLSL is the native language of D3D12; every DXR and FSR reference is written in
it, and DXC is already installed with the Windows SDK. Shader code is organized
into documented modules with a strict include convention.

- Alternative: Slang (nicer module system, also targets SPIR-V). Worth revisiting
  if a Vulkan backend is ever started. Not chosen now to keep the toolchain small
  and certain.

### D4 — Inline ray queries, not ray tracing pipelines

All tracing uses `RayQuery` inside compute shaders. No shader binding tables, no
hit-group management; materials are fetched from the bindless material table at
the hit point. This keeps one code path for shadows, GI, reflections and the path
tracer.

### D5 — The G-buffer is laid out to match FSR's inputs

Depth, motion vectors, normals/roughness/material-type and the two albedo buffers
use exactly the encodings FSR Upscaling, Frame Generation and Ray Regeneration
expect, so no conversion passes are needed. Details in
[04](04-frame-pipeline.md) and [06](06-fsr-integration.md).

### D6 — Renderer library, not engine

See non-goals. The deliverable is a set of crates plus a viewer app and examples.

## Conventions

- Units: meters, seconds, radians. Photometric units for lights (lux for the sun,
  candela/lumen for local lights), camera exposure in EV100.
- Coordinates: right-handed, Y up.
- Depth: reversed-Z with an infinite far plane.
- World positions are `f64` on the CPU; the GPU works in `f32` relative to the
  camera, so precision holds across tens of kilometers of terrain.
- Color: linear Rec.709 working space, scene-referred HDR until tonemapping.
- Matrices: `glam`, column-major with column vectors.

## Glossary

| Term | Meaning |
| --- | --- |
| RHI | Render hardware interface: Tarn's wrapper over Direct3D 12 |
| DXR | DirectX Raytracing |
| BLAS / TLAS | Bottom-level / top-level acceleration structure |
| Visibility buffer | A render target storing which triangle is visible per pixel, shaded later |
| Meshlet | A small cluster of triangles culled and drawn as a unit by mesh shaders |
| Integrator | The algorithm that computes lighting for a pixel (hybrid, path traced, reference) |
| Signal | One noisy lighting component handed to the denoiser (for example indirect diffuse) |
| Render resolution | The internal resolution before upscaling |
| Display resolution | The resolution presented to the monitor |
