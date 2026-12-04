# Tarn

**A real-time renderer for natural landscapes, written in Rust on Direct3D 12.**

![The coastal island at dawn: a mountain range over the sea, a forested islet and the sun's glitter on the water](docs/images/island.jpg)

Tarn renders whole islands, from the seabed to the summits: procedurally
generated and eroded terrain with rivers, lakes and forests, an FFT ocean, a
physically based sky with volumetric clouds and weather, and ray-traced
lighting. It has a real-time path-traced mode and a reference path tracer to
check itself against, and uses AMD FSR 4 for upscaling and frame generation.

*A tarn is a mountain lake: terrain, water and sky in one word.*

![The volcanic island from the sea: sea cliffs, green ridges and a summit in afternoon light](docs/images/volcanic.jpg)

## Highlights

- **Lighting:** ray-traced sun shadows, one-bounce diffuse and specular global
  illumination with its own denoiser (or FSR Ray Regeneration), many local
  lights through reservoir resampling, a real-time multi-bounce path tracer,
  and a progressive reference path tracer with a split-screen compare view.
- **Sky and weather:** a physically based atmosphere, sun, moon and stars,
  volumetric clouds that cast shadows, volumetric fog with light shafts, rain
  and snow, eight kinds of weather and four seasons on a full day and night
  cycle.
- **Terrain:** generated on the CPU with fluvial, thermal and hydraulic
  erosion and real drainage, then dressed with layered scanned materials,
  hundreds of thousands of trees with baked imposters, rocks, ferns and grass.
  Levels of detail dissolve into each other instead of popping.
- **Water:** an FFT ocean with foam and shoreline interaction; rivers and lakes
  that flow; waterfalls; traced reflections and refraction, absorption,
  caustics, an underwater view, and ripples you can make by throwing stones.
- **Two islands and a generator:** a temperate coastal island with a river and
  a lake, a tropical volcanic island with lava, smoke and waterfalls, and an
  in-app generator that builds new landscapes of either kind from a seed and a
  handful of sliders, in about ten seconds.
- **AMD FSR:** FSR 4 upscaling in every quality mode, frame generation, Ray
  Regeneration and Anti-Lag 2.
- **Display:** automatic exposure, bloom, AgX tone mapping, HDR10 output, depth
  of field, motion blur, quality presets, and 4K screenshots with one key.
- **Built to be read:** every crate is documented, every shader opens with a
  plain-language account of what it does, and the design documents say what
  is built and what is not.

## Requirements

| | |
| --- | --- |
| OS | Windows 11 (Direct3D 12) |
| GPU | DirectX 12 Ultimate (hardware ray tracing and mesh shaders). An AMD Radeon RX 9000 series card for FSR 4 and every other FSR feature |
| Rust | 1.100 or newer, MSVC toolchain |
| Build tools | Visual Studio 2022 or newer with the C++ workload, and a Windows SDK (for the DXC shader compiler) |
| AMD FSR SDK 2.4.0 | Optional but recommended, from AMD's GPUOpen site. Without it Tarn renders at full resolution with no upscaling or frame generation |

## Quick start

Tell Tarn where the FSR SDK is: copy `local.env.example` to `local.env` and
set `FSR_SDK_DIR` (skip this to run without FSR). Then:

```powershell
cargo xtask fetch
```

```powershell
cargo xtask assets
```

```powershell
cargo xtask run --release
```

`fetch` downloads the pinned DirectX 12 Agility SDK. `assets` downloads the
demo's models and textures (about 450 MB of CC0 scans from Poly Haven) and
checks them against their checksums. `run` builds and starts the viewer. The
first start generates the terrain and compiles the shaders, which takes
around ten seconds; both are cached for later starts.

The viewer opens on a guided flight around the island: in from the sea at
dawn, up the river to the lake, under the trees, over the forest and among the
peaks. Press `T` to take the controls, and `Tab` for the settings panel.
[Getting started](docs/guide/00-getting-started.md) has the details.

## Controls

| Key | Effect |
| --- | --- |
| `T` | Take over the camera, or hand it back to the guided flight |
| `W` `A` `S` `D`, `Q` `E` | Move; down and up |
| Right mouse button | Hold to look around |
| `Shift` / `Ctrl` | Move faster / slower (the panel sets both speeds) |
| `Tab` | Settings panel on / off: scenes, the terrain generator, time, weather, wind, render settings and GPU timings |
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
| `F12` | Screenshot: a 4K PNG, without the panel, into `Pictures\Tarn` |
| `Esc` | Quit |

Some things to try:

```powershell
cargo xtask run --release -- --set app.scene=volcanic
```

```powershell
cargo xtask run --release -- --set app.tour=false --set time.hour=19.5 --set weather=storm
```

```powershell
cargo xtask run --release -- --set r.lighting=pathtraced
```

```powershell
cargo xtask run --release -- --set r.frame_generation=true
```

Every setting is a console variable that can be given with `--set` or changed
in the panel; [the guide](docs/guide/01-cvars-and-logging.md) lists them all,
and [The demo](docs/guide/02-the-demo.md) walks through the scenes, the
lighting modes, the generator and screenshots.

## Performance

Measured on a Radeon RX 9070 XT, release build, FSR quality mode, before frame
generation: about 180 fps at 1600 x 900 and 88 fps at 2560 x 1440 in the
forest stretch of the flight after the first pass of work. Later passes added
fog, grass, local lights and water in rays; at 1600 x 900 the places they
were tested in run at about 110 to 160 fps. The panel shows the GPU cost of
every pass, and [Performance and troubleshooting](docs/guide/04-performance-and-troubleshooting.md)
explains what to turn down.

## Using Tarn as a library

The `tarn` crate is the public face of the workspace: a `Device`, a
`Swapchain`, a `Renderer` and a `View` per frame, with no global state.

```rust
use tarn::prelude::*;

let mut device = Device::new(&DeviceDesc::default())?;
let mut swapchain = Swapchain::new(&mut device, &window, 1600, 900)?;
let mut renderer = Renderer::new(
    &mut device,
    &RendererDesc { shader_dir: "shaders".into(), shader_cache_dir: None, width: 1600, height: 900 },
)?;

let cube = renderer.add_mesh(&mut device, &MeshData::cuboid(Vec3::splat(0.5)))?;
let material = renderer.add_material(Material::default());
renderer.add_instance(cube, material, Mat4::IDENTITY);

let view = View {
    camera: Camera::looking_at(vec3(2.0, 1.5, 3.0), Vec3::ZERO),
    time: 0.0,
    delta_time: 1.0 / 60.0,
};
renderer.render(&mut device, &view, swapchain.current())?;
device.submit()?;
swapchain.present(&device)?;
```

[Using Tarn in your own program](docs/guide/03-using-the-library.md) covers
models, landscapes, lights, weather and settings, and the viewer
(`apps/viewer`) is the complete worked example. `cargo xtask doc --open`
builds the API reference.

## Repository layout

| Path | What it holds |
| --- | --- |
| `tarn/` | The public crate: re-exports and the prelude |
| `crates/tarn_core` | Math, errors, logging, profiling, console variables, handles |
| `crates/tarn_rhi` | The Direct3D 12 hardware layer: bindless resources, ray tracing, swapchain, HDR |
| `crates/tarn_graph` | The render graph: pass ordering, culling, barriers, transient textures |
| `crates/tarn_shader` | HLSL compilation with DXC, caching and hot reload |
| `crates/tarn_render` | The frame pipeline and every feature pass |
| `crates/tarn_scene` | The scene description and its GPU mirror |
| `crates/tarn_asset` | glTF import, LODs and imposter baking, texture cooking and block compression |
| `crates/tarn_terrain` | Terrain generation, erosion and hydrology |
| `crates/tarn_fsr` | AMD FSR SDK bindings and safe wrappers |
| `apps/viewer` | The interactive viewer and demo scenes |
| `shaders/` | All HLSL, grouped by feature |
| `xtask/` | Build automation: `cargo xtask help` |
| `docs/` | The plan, the design documents and the user guide |

## Development

```powershell
cargo xtask check
```

runs formatting, clippy, the tests and the documentation build. Shaders reload
while the viewer runs: save an `.hlsl` file and the next frame uses it.
`--frames 300 --screenshot captures/name.png` renders a fixed number of frames
and saves the last one, and `cargo xtask image compare` and `image diff` put
two captures side by side or measure how far apart they are.

## Documentation

| Document | What it covers |
| --- | --- |
| [The guide](docs/guide/README.md) | How to build, run, use and tune Tarn |
| [The plan](docs/PLAN.md) | Milestones, what each delivered, what was checked and what is left |
| [11 As built](docs/design/11-as-built.md) | The renderer as it actually is, page by page against the design |
| [00 Overview](docs/design/00-overview.md) | Goals, non-goals, target hardware, key decisions and why |
| [01 Architecture](docs/design/01-architecture.md) | Workspace layout, layering, public API, threading, documentation and testing standards |
| [02 RHI](docs/design/02-rhi.md) | The Direct3D 12 hardware layer |
| [03 Render graph and shaders](docs/design/03-render-graph-and-shaders.md) | Frame graph, shader toolchain, hot reload |
| [04 Frame pipeline](docs/design/04-frame-pipeline.md) | GPU scene, materials, G-buffer, frame order |
| [05 Ray tracing and path tracing](docs/design/05-ray-tracing-and-path-tracing.md) | Acceleration structures, lighting integrators, denoising, reference mode |
| [06 FSR integration](docs/design/06-fsr-integration.md) | Upscaling, frame generation, Ray Regeneration, Radiance Caching |
| [07 Sky and clouds](docs/design/07-sky-and-clouds.md) | Atmosphere, volumetric clouds, fog |
| [08 Terrain](docs/design/08-terrain.md) | Procedural generation, erosion, hydrology, terrain rendering |
| [09 Water](docs/design/09-water.md) | Ocean, rivers, lakes, interactive simulation |
| [10 Post and display](docs/design/10-post-and-display.md) | Exposure, tone mapping, HDR output, post effects |

Pages 00 to 10 are the design and describe more than is built; page 11 is the
honest account.

## Status

Tarn is a personal project and a work in progress. Every milestone of the plan
has had at least one pass and the demo runs end to end, but some milestones
are partial, and the plan's status table says exactly what is missing. Known
gaps include GPU terrain generation, landscapes beyond 8 km, texture
streaming, and FSR Radiance Caching, which is built but compiled out because
the preview SDK hung the GPU on its first run. It runs only on Windows and
Direct3D 12, and has been tuned on a single machine (Radeon RX 9070 XT,
Ryzen 7 7700X). The crates are not published to crates.io.

## Credits

- Models and textures: [Poly Haven](https://polyhaven.com), CC0. They are
  downloaded by `cargo xtask assets`, not committed;
  [assets/CREDITS.md](assets/CREDITS.md) lists every asset and its authors.
- [AMD FidelityFX SDK](https://gpuopen.com/amd-fidelityfx-sdk/) (MIT) for FSR
  upscaling, frame generation, Ray Regeneration and Anti-Lag 2. The bindings in
  `crates/tarn_fsr` mirror its C headers; the SDK itself is not included.
- The DirectX 12 Agility SDK, fetched from nuget.org by `cargo xtask fetch`.
- Rust crates including [`windows`](https://github.com/microsoft/windows-rs),
  [`winit`](https://github.com/rust-windowing/winit),
  [`egui`](https://github.com/emilk/egui),
  [`glam`](https://github.com/bitshifter/glam-rs) and
  [`image`](https://github.com/image-rs/image).

## License

[MIT](LICENSE).
