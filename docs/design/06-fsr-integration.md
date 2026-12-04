# 06 — AMD FSR integration

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

Based on the **AMD FSR SDK 2.4.0 "Redstone"** found at
the folder `FSR_SDK_DIR` names (see `local.env.example`). Facts in this page come from that
SDK's documentation and headers.

## What the SDK provides

| Technique | Version | DX12 | Vulkan | Hardware |
| --- | --- | --- | --- | --- |
| FSR Upscaling (ML) | 4.1.2 | yes | yes | Radeon RX 6000 series and newer |
| FSR Super Resolution (analytic) | 3.1.6 | yes | yes | Any vendor |
| FSR Frame Generation (ML) | 4.0.2 | yes | yes | Radeon RX 9000 series and newer |
| FSR Frame Generation (analytic) | 3.1.6 | yes | yes | Any vendor |
| Frame Generation swapchain | 4.0.0 / 3.1.7 | yes | yes | — |
| FSR Ray Regeneration (ML denoiser) | 1.2.1 | yes | **no** | Radeon RX 9000 series and newer |
| FSR Radiance Caching (preview) | — | yes | **no** | Radeon RX 9000 series and newer |

The last two rows are why Tarn targets DirectX 12.

## How Tarn binds it (`tarn_fsr`)

The FSR API is five C functions (`ffxCreateContext`, `ffxDestroyContext`,
`ffxConfigure`, `ffxQuery`, `ffxDispatch`) exported by a signed loader DLL.
Arguments are chains of descriptor structs, each starting with a type tag and a
`pNext` pointer. AMD recommends loading the DLL at runtime.

```
tarn_fsr
  sys/         #[repr(C)] structs and constants transcribed from the SDK headers
  loader       loads amd_fidelityfx_loader_dx12.dll, resolves the five functions
  upscale      safe wrapper: Upscaler
  framegen     safe wrapper: FrameGenerator and the swapchain presenter
  denoise      safe wrapper: RayRegeneration
  radiance     safe wrapper: RadianceCache
  capabilities what is available on this GPU and driver
```

- **No C++ build step.** Bindings are hand-written Rust. A layout test compiles a
  tiny probe from the real headers with MSVC and asserts that every struct's size
  and field offsets match, so a transcription mistake fails `cargo test` instead
  of corrupting memory.
- **DLL staging.** `cargo xtask stage` copies the signed DLLs from the SDK
  (located through an `FSR_SDK_DIR` setting) next to the executable. The SDK stays
  outside the repository.
- **Runtime detection.** At startup Tarn queries which providers exist (the SDK
  returns versions shipped with the app and newer ones provided by the driver)
  and builds a capability report. Each wrapper is optional; if a DLL or provider
  is missing the feature is reported as unavailable and the fallback is used.
- **Version policy.** No version override by default, so driver-delivered
  improvements are picked up automatically, as the SDK recommends. The viewer
  lists all versions (driver-provided ones marked) for testing.
- **Messages.** The SDK's debug callback is routed into Tarn's log, and debug
  checking is enabled in development builds.

## Upscaling

FSR Upscaling replaces temporal anti-aliasing entirely. There is no separate TAA.

| Requirement | Tarn |
| --- | --- |
| Color in linear space, HDR | Scene color is linear HDR; `HIGH_DYNAMIC_RANGE` set |
| Depth, single float | D32F reversed-Z, infinite far; `DEPTH_INVERTED` and `DEPTH_INFINITE` set |
| Motion vectors, no jitter | UV-space, jitter-free; `motionVectorScale` = render size |
| Exposure | Auto-exposure flag by default; Tarn's own exposure can be supplied instead |
| Jitter | Sequence queried from the SDK, applied to projection and to traced ray origins |
| Texture mip bias | `log2(render / display) − 1` applied to material sampling |
| Reset on camera cut | Wired to the render graph's history invalidation |
| Reactive / transparency masks | Queried per version; FSR 4 does not need them, FSR 3.1 gets them generated |
| Frame time | Passed in milliseconds |

Quality modes use AMD's names and ratios: Native AA (1.0x), Quality (1.5x),
Balanced (1.7x), Performance (2.0x), Ultra Performance (3.0x). Dynamic resolution
is supported through the corresponding context flag. Sharpening uses the
upscaler's built-in pass.

Placement follows the SDK guidance: denoising and render-resolution effects
before the upscaler; bloom, depth of field, motion blur, tonemapping, grain after.

## Frame generation

Three parts:

1. **Swapchain.** The SDK creates the swapchain for the window and returns an
   object implementing `IDXGISwapChain4`. Tarn's presenter wraps it. With frame
   generation off it still presents (one extra copy) and still composites UI, so
   there is a single presentation path.
2. **Frame generation context.** Each frame, in the mandatory order: configure,
   prepare (depth, motion vectors, jitter, camera position and basis vectors),
   dispatch. Frame ids increase by exactly one.
3. **UI.** The debug UI is rendered to its own premultiplied-alpha target and
   given to the swapchain, which blends it over real and generated frames. Text
   is never interpolated.

Also handled: the same depth and motion-vector flags as upscaling, HDR transfer
function and luminance range, async-compute execution of the interpolation
workload, the DirectX 12 Agility SDK requirement, and clean shutdown order
(frame generation disabled and drained before the swapchain context is
destroyed).

Latency: frame generation adds latency by design. The SDK bundles AMD Anti-Lag 2;
integrating it is included in the frame-generation milestone.

## Ray Regeneration

A decoupled ML denoiser: it denoises, then FSR Upscaling anti-aliases and
upscales. Requirements: RX 9000 series, DirectX 12, Shader Model 6.6, Windows 11.

Signals Tarn enables at context creation:

| Signal | Source |
| --- | --- |
| Dominant light visibility | Sun or moon shadow ray |
| Direct diffuse, direct specular | Local lights |
| Indirect diffuse, indirect specular | Traced GI and reflections |
| Ambient occlusion (optional) | Diffuse ray hit distance |

Guide inputs, all straight from the G-buffer (decision D5):

| Input | Encoding expected by the SDK | Tarn target |
| --- | --- | --- |
| Linear depth | Signed linear view depth | `linear_depth` |
| Motion vectors | xy: previous UV − current UV; z: previous − current linear depth; scale (1, 1, 1) | `motion` |
| Normals | xy octahedral, z linear roughness, w material type / 3 | `normal_roughness` |
| Diffuse albedo | Hardware sRGB with the non-encoded flag | `diffuse_albedo` |
| Specular albedo | Same | `specular_albedo` |
| View and projection | Row-major storage with row vectors, which is byte-identical to `glam`'s column-major, column-vector matrices, so they copy directly; projection is unjittered | frame constants |
| Camera position delta, jitter, frame index | — | frame constants |

Rules taken from the SDK's best-practice section and enforced in the integrators:
radiance is demodulated by first-bounce albedo; noise is white, not blue; every
moving thing writes motion vectors; material types are used sparingly to stop
cross-material blending; resampling techniques must decorrelate their samples.

## Radiance Caching (preview)

An online-trained neural cache for the path tracer. Each frame the path tracer
writes two lists into structured buffers that Tarn allocates:

- **training samples**: surface point, normal, view direction, albedo, roughness,
  and the radiance estimate from a sparse set of longer paths;
- **queries**: one per pixel at the vertex where the path has spread enough to
  terminate.

The SDK trains on the first and fills in predicted radiance for the second; Tarn
multiplies each prediction by the path's throughput and adds it to the frame.
Self-training (using the cache's own predictions to extend training paths) is
supported as the two-pass variant described in the SDK.

Because this is a preview API, it sits behind the same cache interface as Tarn's
hash-grid cache and can be switched at runtime. It is a late milestone and marked
experimental.

## Fallbacks at a glance

| Feature | Preferred | Fallback |
| --- | --- | --- |
| Upscaling and anti-aliasing | FSR 4.1 | FSR 3.1 (chosen automatically by the SDK) |
| Frame generation | FSR FG 4 | FSR FG 3.1, or off |
| Denoising | Ray Regeneration | Built-in spatiotemporal denoiser |
| Path termination cache | FSR Radiance Caching | World-space hash cache |

## Licensing note

The SDK's signed binaries and headers are used as distributed. Before any public
release of Tarn, the SDK license terms for redistributing the DLLs must be
reviewed; nothing in this design depends on modifying them.
