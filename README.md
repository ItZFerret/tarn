# Tarn

*Working name. A tarn is a mountain lake — terrain, water and sky in one word.*

Tarn is a custom real-time renderer written in Rust for natural landscapes:
ray-traced lighting, a real-time path-traced mode and a reference path tracer,
a physically based sky with volumetric clouds, a procedurally generated and
eroded island with forests, an FFT-simulated ocean, a river and a lake, and AMD
FSR 4 upscaling and frame generation. It targets Direct3D 12 on Windows 11.

**Status:** two passes through every milestone of the [plan](docs/PLAN.md)
are finished and the demo landscape runs end to end, with weather, seasons and
night. A few milestones are still *partial*; the plan's status table and
[As built](docs/design/11-as-built.md) say exactly what is and is not there.

## Run the demo

```powershell
cargo xtask fetch
```

```powershell
cargo xtask assets
```

```powershell
cargo xtask run --release
```

The first command downloads the pinned DirectX 12 Agility SDK. The second
downloads the demo's models and textures (about 450 MB of CC0 scans from Poly
Haven). The third builds and starts the viewer. The first start generates the
terrain, which takes around ten seconds; later starts load it from a cache.

The viewer opens on a guided flight around the island: in from the sea at
dawn, up the river to the lake, under the trees, over the forest and among the
peaks, with the sun climbing as it goes.

| Key | Effect |
| --- | --- |
| `T` | Take over the camera, or hand it back to the guided flight |
| `W` `A` `S` `D`, `Q` `E` | Move; down and up |
| Right mouse button | Hold to look around |
| `Shift` / `Ctrl` | Move faster / slower |
| `Tab` | Settings panel on / off |
| `P` | Lighting: hybrid → path traced → reference |
| `G` | Pause or resume FSR frame generation (needs `--set r.frame_generation=true`) |
| `N` | Denoiser on / off |
| `K` / `L` | An hour earlier / later |
| `M` | A month later (the seasons) |
| `J` | Next weather: clear, fair, cloudy, overcast, foggy, rain, storm, snow |
| `R` | Throw a stone into the water ten meters ahead |
| `F1` – `F9` | Final image, then debug views: albedo, normals, roughness, depth, motion, sun shadow, indirect diffuse, indirect specular |
| `[` `]` | Darker / brighter |
| `X` | Automatic exposure on / off |
| `F12` | Screenshot (PNG and raw HDR EXR, without the panel) into `Pictures\Tarn` |
| `Esc` | Quit |

Things to try:

```powershell
cargo xtask run --release -- --set r.frame_generation=true
```

```powershell
cargo xtask run --release -- --set r.lighting=pathtraced
```

```powershell
cargo xtask run --release -- --set app.tour=false --set time.hour=19.5 --set weather=storm
```

More in the guide: [the demo](docs/guide/02-the-demo.md) and
[every setting](docs/guide/01-cvars-and-logging.md).

## What is in it

| Area | Built | Not built yet |
| --- | --- | --- |
| Lighting | Traced sun shadows, one-bounce diffuse and specular GI, own denoiser or FSR Ray Regeneration; local lights with reservoir resampling; real-time multi-bounce path tracing; progressive reference path tracer with a split-screen compare view | Radiance caches (FSR Radiance Caching is built but compiled out) |
| AMD FSR | FSR 4 upscaling in every quality mode; frame generation; Ray Regeneration; Anti-Lag 2 | Radiance Caching (experimental) |
| Sky | Physically based atmosphere, sun and moon, stars, volumetric clouds with shadows, volumetric fog with light shafts, weather and seasons | — |
| Terrain | CPU generation with fluvial, thermal and hydraulic erosion and hydrology; geometric LOD; layered scanned materials; 250,000 trees with LODs and baked imposters; grass | GPU generation, regions beyond 8 km |
| Water | FFT ocean with foam and shore interaction; river and lake with flow; traced reflections, refraction, absorption; caustics; underwater; interactive ripples; water in rays and in the reference | Waterfalls and white water |
| Display | Automatic exposure, bloom, AgX tone mapping, HDR10 output, depth of field, motion blur, quality presets | Texture streaming |

Measured on a Radeon RX 9070 XT, release build, FSR quality mode, before
frame generation: after the first pass, about 180 fps at 1600 x 900 and about
88 fps at 2560 x 1440 in the forest stretch of the flight. The second pass
added fog, grass, local lights and water in rays; at 1600 x 900 the places it
was tested in run at about 110 to 160 fps. The settings panel (Tab) shows the
cost of every pass.

## Documents

| Document | What it covers |
| --- | --- |
| [docs/PLAN.md](docs/PLAN.md) | Milestones, what each delivered, what is left |
| [docs/guide](docs/guide/README.md) | How to build, run and use Tarn |
| [11 As built](docs/design/11-as-built.md) | The renderer as it actually is, against the design |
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

Pages 00 to 10 are the design and describe more than is built; page 11 is the
honest account. The API reference is `cargo xtask doc --open`. Every shader
under `shaders/` starts with a plain-language explanation of what it does.

## Assets

The demo's models and textures are from [Poly Haven](https://polyhaven.com),
licensed CC0. They are downloaded by `cargo xtask assets`, not committed;
[assets/CREDITS.md](assets/CREDITS.md) lists every asset and its authors.

## Target machine

Developed and tuned on: AMD Radeon RX 9070 XT, Ryzen 7 7700X, 32 GB RAM, Windows 11,
Rust 1.100 (MSVC), Visual Studio 2026, AMD FSR SDK 2.4.0.
