# 02 — RHI (Direct3D 12 hardware layer)

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

`tarn_rhi` is a thin, opinionated wrapper. It does not try to be a general
graphics abstraction; it exposes exactly what the renderer needs, in safe Rust,
and hides COM, descriptor bookkeeping and lifetime rules.

## Device

- Adapter selection prefers the discrete GPU with the most dedicated memory.
  (This machine also has an integrated Radeon; it must not be picked.)
- The DirectX 12 Agility SDK is bundled next to the executable. FSR Frame
  Generation 4 requires it, and it decouples Tarn from the OS's inbox D3D12
  version. The executable opts in either through the exported
  `D3D12SDKVersion` / `D3D12SDKPath` symbols or through the
  `ID3D12DeviceFactory` API; whichever proves cleaner from Rust is chosen in M1.
- Required features are checked at startup with a readable error: DXR tier 1.1,
  mesh shaders, Shader Model 6.6, resource binding tier 3.
- Debug builds enable the D3D12 debug layer, GPU-based validation on request, and
  DRED breadcrumbs so a device removal reports which pass was executing.
- Every object can be named; names show up in PIX, RenderDoc and Radeon
  Developer Panel.

## Queues and submission

| Queue | Use |
| --- | --- |
| Graphics | Main frame |
| Compute | Async work that overlaps the frame: ocean FFT, cloud noise, BLAS builds, frame-generation workload |
| Copy | Texture and geometry streaming uploads |

The frame is submitted as several command-list batches rather than one. FSR's
frame-pacing guidance asks for this so presents can be scheduled between batches.

## Resources

- `Buffer`, `Texture`, `Sampler`, `AccelerationStructure` are owned by the device
  and referenced through generational handles (`Handle<Texture>`). Stale handles
  are detected, not dereferenced.
- Destruction is deferred until the GPU has finished the frames that might still
  use the resource.
- Memory comes from a sub-allocating heap allocator (placed resources). Budgets
  are tracked per category (geometry, textures, render targets, acceleration
  structures, FSR) and shown in the viewer.
- Per-frame transient data (constants, instance uploads) uses a linear allocator
  that resets each frame.
- Resource state tracking uses the classic `D3D12_RESOURCE_STATES` model rather
  than enhanced barriers. FSR describes its inputs and performs its internal
  transitions in terms of those states, so staying in one model avoids mixing.
  State changes are planned by the render graph, never written by hand in passes.

## Bindless

One global CBV/SRV/UAV descriptor heap and one sampler heap, bound once per
command list. Shaders index them directly through Shader Model 6.6
`ResourceDescriptorHeap[]`.

- A texture or buffer view is a `u32` index. Indices travel in constant buffers,
  the material table and the instance table.
- One root signature for the whole renderer: a few root constants, a per-frame
  constant buffer, a per-pass constant buffer. No per-shader reflection or
  descriptor-table layout to maintain.
- The heap is split into a persistent region (scene textures, long-lived views)
  with a free list, and a per-frame region for transient views.

```hlsl
// What a shader sees
Texture2D<float4> albedo = ResourceDescriptorHeap[material.albedo_index];
```

## Pipelines

| Kind | Used for |
| --- | --- |
| Mesh-shader graphics | Visibility buffer, terrain, water surface |
| Vertex-shader graphics | Debug drawing, UI |
| Compute | Almost everything else: culling, material resolve, tracing (inline ray queries), denoise glue, clouds, simulation, post |

Pipeline state objects are created asynchronously and cached to disk, keyed by
shader hash and state. A missing pipeline never stalls a frame in the viewer: the
pass is skipped and flagged until the pipeline is ready.

## Ray tracing support

- BLAS build, compaction and refit; TLAS build each frame.
- Builds are batched and budgeted per frame so streaming never causes a spike.
- Scratch memory is pooled.
- Shaders trace with `RayQuery` (DXR 1.1 inline ray tracing). `DispatchRays` and
  shader tables are intentionally not wrapped.

## Swapchain and presentation

The swapchain is created through a small `Presenter` trait with two
implementations:

1. **Plain DXGI** flip-model swapchain, tearing allowed, used when frame
   generation is unavailable.
2. **FSR frame-generation swapchain**, which the FSR SDK creates for the window
   and which implements `IDXGISwapChain4`. It behaves like a normal swapchain,
   handles UI composition and paces generated frames.

Both support SDR (`R8G8B8A8_UNORM`, sRGB), HDR10 (`R10G10B10A2_UNORM`, PQ) and
scRGB (`R16G16B16A16_FLOAT`). Resize, fullscreen transitions and HDR toggling
recreate render targets through the render graph.

## GPU profiling

Every render-graph pass is wrapped in timestamp queries and a named PIX event.
Results are resolved a few frames later and feed the viewer's timing panel, Tracy
GPU zones and performance captures.

## Debug UI support

`egui` is rendered by a small pass in `tarn_render` using a dedicated pipeline
here. The UI is drawn to its **own render target** and handed to the presenter
separately, so frame generation never warps text (see [06](06-fsr-integration.md)).

## What the RHI deliberately does not do

- No automatic resource state tracking outside the render graph.
- No shader reflection.
- No cross-API abstraction. If Vulkan is added later it implements this module's
  public surface; nothing above changes.
