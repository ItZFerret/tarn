# 03 — Render graph and shaders

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

## Render graph (`tarn_graph`)

Each frame, every feature declares the passes it needs. The graph then decides
order, lifetimes, memory and state transitions. Passes describe *what* they read
and write; they never create targets, issue barriers or care who runs before them.

### Declaring a pass

```rust
graph.add_pass("cloud_march", |b| {
    let depth   = b.read(res::DEPTH);
    let weather = b.read(clouds.weather_map);
    let out     = b.create(res::CLOUDS_QUARTER, TextureDesc::rgba16f(quarter_res));
    b.compute(move |ctx| {
        ctx.bind_pipeline(&pipelines.cloud_march);
        ctx.set_constants(&CloudMarchConstants {
            depth: ctx.srv(depth), weather: ctx.srv(weather), out: ctx.uav(out), ..params
        });
        ctx.dispatch_for(quarter_res, 8);
    });
});
```

### What the graph does

| Step | Result |
| --- | --- |
| Cull | Passes whose outputs nobody consumes are dropped. Turning a feature off needs no special code. |
| Order | Topological order from read/write dependencies. |
| Lifetimes | Transient textures and buffers are allocated from a pool and reused within the frame once dead. |
| Transitions | Resource state changes are computed once and batched at pass boundaries. |
| Async compute | Passes marked `async_compute` are scheduled on the compute queue with the required sync points. |
| Timing | Each pass gets a GPU timer and a named debug event. |
| Recording | Independent passes record in parallel into separate command lists. |

### Resource kinds

- **Transient**: lives within one frame (most render targets).
- **History**: the graph keeps last frame's version available as
  `b.read_history(name)`. Used for temporal accumulation in clouds, water foam,
  the radiance cache. Histories are invalidated together on a camera cut.
- **Imported**: owned elsewhere (swapchain image, scene buffers, FSR outputs).
- **External pass**: a pass whose commands are recorded by a third party. FSR
  dispatches are external passes: the graph transitions their inputs to the states
  FSR expects, hands over the command list, and treats the outputs as written.

### Introspection

The compiled graph can be dumped as a Graphviz file and inspected live in the
viewer: pass list, timings, resource sizes, memory reuse, and any resource shown
full-screen with channel and range controls.

## Shaders (`tarn_shader`, `shaders/`)

### Language and compiler

HLSL 2021, compiled by DXC to DXIL, Shader Model 6.6 or newer. The compiler is
used in-process through the DXC COM interfaces that the `windows` crate already
binds, so no extra compiler crate is required. `dxcompiler.dll` and `dxil.dll`
are staged next to the executable by `xtask`.

### Source layout

```
shaders/
  core/        frame constants, bindless accessors, math, packing, random numbers, color
  bsdf/        the single BSDF library used by every integrator
  scene/       instance, material, light and geometry fetch from the GPU scene
  trace/       ray query helpers, hit resolution, shadow and visibility rays
  geometry/    culling, meshlet rasterization, visibility buffer, material resolve
  lighting/    hybrid integrator, radiance cache, composite
  pathtrace/   real-time and reference path tracer
  sky/         atmosphere LUTs, aerial perspective
  clouds/      noise generation, ray march, temporal reconstruction, shadows
  terrain/     generation (noise, erosion, hydrology) and rendering
  water/       ocean spectrum and FFT, surface shading, rivers, shallow-water simulation
  post/        exposure, bloom, tonemapping, output encoding
  shared/      structs shared with Rust (see below)
```

Conventions:

- Each file starts with a header comment: purpose, entry points, inputs, outputs,
  units, reference.
- Includes go strictly downward: feature folders include `core`, `bsdf`, `scene`,
  `trace`; never each other.
- No global resource declarations. Resources come from bindless indices in the
  pass constants.

### Sharing structs between Rust and HLSL

Structures that cross the boundary (frame constants, instance data, material
data, light data, pass constants) are defined **once in Rust** with a derive
macro that checks layout and emits the matching HLSL into `shaders/shared/` at
build time. A mismatch is a compile error, not a rendering bug.

```rust
#[derive(ShaderStruct)]        // emits shaders/shared/gpu_material.hlsli
#[repr(C)]
pub struct GpuMaterial {
    pub base_color: [f32; 4],
    pub albedo_index: u32,
    pub normal_index: u32,
    // ...
}
```

### Permutations

Variants are selected by a small set of typed defines (for example the integrator
or a quality level). A permutation is compiled on first use, cached on disk by
content hash (source, includes, defines, compiler version), and reused across
runs. Shipping builds precompile everything with `cargo xtask shaders`.

### Hot reload

A file watcher recompiles affected shaders when a source or include changes. On
success the pipeline is swapped at the next frame boundary; on failure the old
pipeline keeps running and the error (file, line, message) appears in the viewer
and the log. Iterating on a cloud shader does not require restarting anything.

### Shader tests

A small harness runs a compute shader on test inputs and reads the result back,
so shader math is unit-tested from `cargo test`: BSDF energy conservation and
reciprocity, sampling routines matching their PDFs, encode/decode round trips,
noise function ranges.
