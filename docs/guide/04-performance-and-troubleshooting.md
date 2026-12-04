# Performance and troubleshooting

## Where the time goes

The viewer's title bar shows the frame rate and the GPU time of every pass in
milliseconds; the same list is printed to the log when the viewer closes.
Measure with a release build and vertical sync off:

```powershell
cargo xtask run --release -- --set app.vsync=false
```

Measured on a Radeon RX 9070 XT, forest stretch of the guided flight, FSR
quality mode:

| Pass | 1600 x 900 | 2560 x 1440 | Scales with |
| --- | --- | --- | --- |
| Sky | 0.05 ms | 0.06 ms | Fixed |
| Cloud maps | 0.29 ms | 0.31 ms | Fixed |
| Ocean waves | 0.80 ms | 0.80 ms | Fixed (simulation resolution) |
| G-buffer | 0.6 ms | 1.4 ms | Triangles in view, render resolution |
| Clouds | 0.01 – 0.4 ms | 0.03 – 0.8 ms | How much sky is visible |
| Trace | 1.7 ms | 4.2 ms | Render resolution, lighting mode |
| Denoise | 0.5 ms | 1.2 ms | Render resolution |
| Water surfaces | 0.1 – 0.7 ms | 0.2 – 1.5 ms | How much water is visible |
| FSR upscale | 0.3 ms | 0.65 ms | Display resolution |
| Bloom, tonemap | 0.06 ms | 0.12 ms | Display resolution |
| **Frame rate** | **about 180 fps** | **about 88 fps** | |

The frame rate is lower than the sum of the passes suggests because the CPU
side (culling, building the frame's draw lists, rebuilding the top-level
acceleration structure) is single-threaded.

## Making it faster

In order of effect:

1. **Lower the upscaling mode.** `--set r.upscaling=balanced` or `performance`.
   Tracing, denoising and the G-buffer all scale with the rendered resolution.
2. **Turn on frame generation.** `--set r.frame_generation=true` doubles the
   displayed rate when the rendered rate is already comfortable.
3. **Stay in hybrid lighting.** The path-traced mode costs about a third more
   tracing time for a nearly identical image outdoors.
4. **Use a release build.**

There are no scalability presets yet.

## Making it look better

1. `--set r.upscaling=native` renders at full resolution with FSR as
   anti-aliasing only.
2. `--set r.lighting=pathtraced --set r.pathtraced.bounces=5` for more bounced
   light in shaded places.
3. For a still image, press `T` if the flight is running, fly to the spot,
   press `P` twice (hybrid → path traced → reference) and wait while the
   noise clears. (Water is not drawn in this mode.)

## Troubleshooting

**`the Direct3D debug layer is unavailable`** (a warning at startup in debug
builds). Direct3D's validation needs the Windows optional feature "Graphics
Tools". Rendering works without it. To install it, run this from an
*administrator* PowerShell:

```powershell
Add-WindowsCapability -Online -Name "Tools.Graphics.DirectX~~~~0.0.1.0"
```

After that, debug builds validate every Direct3D call and report mistakes in
the log; `--no-debug-layer` switches it off again, and `--debug-layer` turns
it on in release builds. **Tarn has not yet been run with validation on**, so
expect it to report things the first time.

**FSR is reported as unavailable, or the image shimmers.** The FSR DLLs were
not staged. Set `FSR_SDK_DIR` in `local.env` to the SDK folder and use
`cargo xtask run` (or `cargo xtask stage`). Without FSR the renderer draws at
window resolution with no temporal anti-aliasing.

**`frame generation needs its own swapchain`** when pressing `G`. Frame
generation has to be chosen at startup: `--set r.frame_generation=true`.

**`frame generation is unavailable`** (a warning, then the viewer carries on
without it). It needs a GPU and driver that support FSR frame generation;
the warning carries FSR's error code.

**The viewer exits saying a file under `assets/polyhaven` is missing.** Run
`cargo xtask assets`. It re-downloads only what is missing or damaged.

**The first start is slow.** The terrain is being generated (about ten
seconds) and the shaders compiled. Both are cached: the terrain in
`assets/cache/`, shaders in `shader-cache/` next to the executable. Deleting
either folder is safe; they are rebuilt.

**The terrain looks wrong after changing `tarn_terrain`.** A cached terrain is
reused only if its description matches, but changes to the generator's code
are not detected. Delete `assets/cache/`.

**A shader edit broke the image.** The log shows the compiler's error with
file and line; the previous working version stays in use until the file
compiles again.

**`cargo fmt` or `cargo clippy` says the component "is not installed for the
toolchain".** See [Getting started](00-getting-started.md#troubleshooting);
use `cargo xtask fmt` and `cargo xtask check`.

**The camera is inside the ground or under water.** The fly camera does not
collide with anything. Hold `E` to rise. Under water is not supported.
