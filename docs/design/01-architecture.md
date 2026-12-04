# 01 — Architecture

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

## Workspace layout

A Cargo workspace. Dependencies only point downward in this list.

```
tarn/                      facade crate: the public API most users import
crates/
  tarn_render/             the renderer: frame pipeline and all feature passes
  tarn_terrain/            procedural terrain and hydrology generation
  tarn_asset/              importers (glTF, textures, heightmaps), cooked formats, streaming
  tarn_scene/              World, Camera, lights, environment, GPU scene mirror
  tarn_fsr/                AMD FSR SDK bindings and safe wrappers
  tarn_graph/              render graph
  tarn_shader/             HLSL compilation, cache, hot reload
  tarn_rhi/                Direct3D 12 hardware layer
  tarn_core/               math re-exports, handles, logging, profiling, config, jobs
shaders/                   HLSL sources (see 03)
apps/
  viewer/                  interactive sandbox with the debug UI
examples/                  one small program per feature
xtask/                     build automation (stage DLLs, precompile shaders, docs, checks)
docs/                      design pages, plan, guide book
assets/                    test scenes and generated caches (large files git-ignored)
```

| Crate | Depends on | Owns |
| --- | --- | --- |
| `tarn_core` | — | `glam` re-export, typed handles, `tracing` setup, Tracy zones, cvars |
| `tarn_rhi` | core | device, queues, resources, bindless heap, pipelines, acceleration structures, swapchain |
| `tarn_shader` | core, rhi | DXC invocation, include resolution, permutation keys, disk cache, file watching |
| `tarn_graph` | core, rhi | pass declaration, resource lifetimes, state transitions, transient pooling, timings |
| `tarn_fsr` | core, rhi | FFI to the signed FSR DLLs, feature detection, context lifetime |
| `tarn_scene` | core, rhi | CPU scene description and its GPU mirror (instances, materials, lights, TLAS) |
| `tarn_asset` | core, rhi, scene | import, cook, cache, asynchronous load |
| `tarn_terrain` | core, rhi, shader, graph | heightfield synthesis, erosion, river network, material maps |
| `tarn_render` | all of the above | integrators, sky, clouds, terrain and water rendering, post, the `Renderer` |
| `tarn` | render | re-exports and the prelude |

Rules that keep the layering honest:

- Only `tarn_rhi` and `tarn_fsr` may name `windows::Win32` types or contain
  `unsafe` graphics calls. Everything above them is safe Rust.
- Feature passes never talk to each other directly. They communicate through
  named render-graph resources and the shared frame constants.
- No global mutable state. The `Renderer` owns everything; tests can create
  several.

## Public API

The API is a description of *what is in the world*, not a list of draw calls.

```rust
use tarn::prelude::*;

let mut renderer = Renderer::new(&window, RendererConfig::default())?;
let mut world = World::new();

world.environment = Environment::earth()
    .time_of_day(17.5)
    .cloud_coverage(0.45);

world.terrain = Some(Terrain::generate(TerrainDesc {
    seed: 7,
    size_km: 16.0,
    ..Default::default()
}));
world.ocean = Some(Ocean::new(OceanDesc { wind_speed: 9.0, ..Default::default() }));

let rock = renderer.assets().load_gltf("assets/rock.glb")?;
world.spawn(rock, Transform::from_translation(dvec3(120.0, 34.0, -80.0)));

let mut camera = Camera::perspective(60f32.to_radians()).at(dvec3(0.0, 50.0, 0.0));

loop {
    // application updates world and camera
    renderer.render(&world, &camera)?;
}
```

Principles:

- **Plain data in.** `World`, `Camera`, `Environment`, `Terrain`, `Ocean`, lights
  and materials are ordinary structs with public fields and `Default`.
- **Handles out.** Meshes, textures and materials are referenced by small `Copy`
  handles; the renderer owns the GPU objects.
- **Settings are one struct.** `RenderSettings` holds the integrator choice, FSR
  quality mode, frame generation toggle and per-feature quality levels. It can be
  changed at any time, serialized to RON, and edited live in the viewer.
- **Errors are values.** Fallible calls return `Result<_, tarn::Error>`. Device
  removal is reported, not panicked on.
- **Everything has a debug view.** Any render-graph resource can be shown
  full-screen by name from the viewer.

## Frame lifecycle

```
application thread                         worker threads
──────────────────                         ──────────────
renderer.render(&world, &camera)
  1. extract   World diff → GPU scene updates (instances, materials, lights)
  2. prepare   streaming requests, BLAS builds, terrain tile LOD ──► asset / build jobs
  3. build     every feature adds its passes to the render graph
  4. compile   cull unused passes, schedule, plan transitions and memory
  5. record    passes record command lists ───────────────────────► parallel recording
  6. submit    several command-list batches per frame
  7. present   through the FSR frame-generation swapchain
```

Threading model: the application calls `render` from one thread. Inside, pass
recording fans out over a `rayon` pool; asset decoding, BLAS builds and terrain
tile generation run as background jobs and are picked up when finished. The
application never blocks on streaming. The FSR frame-generation swapchain runs two
threads of its own for pacing and presentation.

## Dependencies

Versions current on crates.io at the time of writing.

| Purpose | Crate |
| --- | --- |
| Direct3D 12, DXGI, DXC | `windows` 0.101 |
| Window and input | `winit` (latest stable) |
| Math | `glam` 0.34 |
| FSR DLL loading | `libloading` 0.9 |
| Debug UI | `egui` 0.38 with a small renderer written on the RHI |
| Parallelism | `rayon` 1.12 |
| Profiling | `tracy-client` 0.19 plus GPU timestamp queries |
| Logging | `tracing` 0.1 |
| Mesh import and processing | `gltf` 1.4, `meshopt` 0.7, `mikktspace` 0.3 |
| Images | `image` 0.25, `ddsfile` 0.6, `exr` 1.74 |
| Plumbing | `bytemuck`, `bitflags`, `slotmap`, `thiserror`, `serde`, `ron`, `notify` |

GPU memory allocation starts with `gpu-allocator` if its `windows` version range
is compatible, otherwise a small in-house block allocator in `tarn_rhi`. This is
checked in milestone M1.

## Documentation standard

- `#![deny(missing_docs)]` in every library crate. A public item without a doc
  comment does not compile.
- Each module opens with a "how this works" section: the idea, the data flow, a
  reference to the paper or talk it follows.
- Each HLSL file opens with a header listing its purpose, entry points, inputs,
  outputs and units.
- `docs/design/` (these pages) records *why*. `docs/guide/` is a user-facing book
  written alongside each milestone: getting started, one chapter per feature,
  tuning and troubleshooting.
- Every feature ships a runnable example in `examples/`.
- `cargo xtask doc` builds rustdoc and the guide; `cargo xtask check` runs
  formatting, clippy, tests and the doc build.

## Testing

| Kind | What it catches |
| --- | --- |
| Unit tests | CPU math: packing, noise, wave spectra, erosion steps, hydrology |
| FFI layout tests | Size and field offsets of every FSR struct, checked against a probe compiled from the SDK headers with MSVC |
| Shader tests | Small compute dispatches with CPU readback (BSDF energy conservation, encode/decode round trips) |
| Golden images | Headless renders compared against stored references and against the reference path tracer |
| Performance captures | Per-pass GPU timings logged for a fixed camera path and compared between commits |

## Configuration and tooling

- **Cvars**: named, typed, documented runtime variables (`r.clouds.steps`) settable
  from the viewer console, config files or code.
- **Hot reload**: shaders always; settings always; textures and meshes in the viewer.
- **Captures**: one key writes the current frame's graph, timings and any named
  resource to disk as EXR for inspection.
