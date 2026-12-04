# Tarn

*Working name. A tarn is a mountain lake — terrain, water and sky in one word.*

Tarn is a custom real-time renderer written in Rust, built for natural landscapes:
ray-traced and path-traced lighting, volumetric clouds, procedurally generated
terrain, simulated oceans and rivers, and the full AMD FSR "Redstone" stack
(ML upscaling, ML frame generation, Ray Regeneration denoising, Radiance Caching).

**Status: milestone M0 (foundations) is complete.** The workspace builds, the
checks pass and the viewer opens a window. Rendering starts with M1; see the
[plan](docs/PLAN.md).

## Quick start

```powershell
cargo xtask fetch
```

```powershell
cargo xtask run
```

The first command downloads the pinned DirectX 12 Agility SDK (once). The second
copies the runtime DLLs into place and starts the viewer. Full instructions are
in the [guide](docs/guide/00-getting-started.md).

## Documents

| Document | What it covers |
| --- | --- |
| [docs/PLAN.md](docs/PLAN.md) | Milestones, exit criteria, prerequisites, risks, decisions |
| [docs/guide](docs/guide/README.md) | How to build, run and use Tarn |
| [00 Overview](docs/design/00-overview.md) | Goals, non-goals, target hardware, key decisions and why |
| [01 Architecture](docs/design/01-architecture.md) | Workspace layout, layering, public API, threading, documentation and testing standards |
| [02 RHI](docs/design/02-rhi.md) | The Direct3D 12 hardware layer |
| [03 Render graph and shaders](docs/design/03-render-graph-and-shaders.md) | Frame graph, shader toolchain, hot reload |
| [04 Frame pipeline](docs/design/04-frame-pipeline.md) | GPU scene, visibility buffer, materials, G-buffer, frame order |
| [05 Ray tracing and path tracing](docs/design/05-ray-tracing-and-path-tracing.md) | Acceleration structures, lighting integrators, denoising, reference mode |
| [06 FSR integration](docs/design/06-fsr-integration.md) | Upscaling, frame generation, Ray Regeneration, Radiance Caching |
| [07 Sky and clouds](docs/design/07-sky-and-clouds.md) | Atmosphere, volumetric clouds, fog |
| [08 Terrain](docs/design/08-terrain.md) | Procedural generation, erosion, hydrology, terrain rendering |
| [09 Water](docs/design/09-water.md) | Ocean, rivers, lakes, interactive simulation |
| [10 Post and display](docs/design/10-post-and-display.md) | Exposure, tonemapping, HDR output, post effects |

## Target machine

Developed and tuned on: AMD Radeon RX 9070 XT, Ryzen 7 7700X, 32 GB RAM, Windows 11,
Rust 1.100 (MSVC), Visual Studio 2026, AMD FSR SDK 2.4.0.
