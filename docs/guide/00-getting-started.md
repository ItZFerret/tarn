# Getting started

## What you need

| Requirement | Notes |
| --- | --- |
| Windows 11 | Tarn uses Direct3D 12 |
| A DirectX 12 Ultimate GPU | Hardware ray tracing and mesh shaders. AMD Radeon RX 9000 series for every FSR feature |
| Rust 1.100 or newer, MSVC toolchain | With `rustfmt` and `clippy` |
| Visual Studio 2022 or newer with the C++ workload | Provides the linker |
| Windows SDK | Provides the DXC shader compiler |
| AMD FSR SDK 2.4.0 | Optional but recommended. Download it from AMD's GPUOpen site |

## First-time setup

1. **Tell Tarn where the FSR SDK is.** Copy `local.env.example` to `local.env`
   and set `FSR_SDK_DIR` to the SDK folder (the one that contains `Kits`).
   `local.env` is not committed, so every machine has its own.

2. **Download the pinned third-party binaries.**

   ```powershell
   cargo xtask fetch
   ```

   This downloads the DirectX 12 Agility SDK from nuget.org into `third_party/`
   and verifies its hash. It only needs to run once.

3. **Download the demo's models and textures.**

   ```powershell
   cargo xtask assets
   ```

   This downloads about 450 MB of CC0 scans from Poly Haven into
   `assets/polyhaven/`, checks each file against the checksums in
   `assets/manifest.txt`, and writes `assets/CREDITS.md`. It can be re-run;
   files that are already present and intact are skipped.

4. **Run the viewer.**

   ```powershell
   cargo xtask run --release
   ```

   This copies the runtime DLLs next to the executable and starts the viewer
   on the demo landscape. The very first start generates the terrain (about
   ten seconds) and compiles the shaders; both are cached. Press `Esc` to
   quit. [The demo](02-the-demo.md) explains what you are looking at and
   what the keys do.

## Everyday commands

| Command | Use it when |
| --- | --- |
| `cargo xtask run` | You want to run the viewer |
| `cargo xtask run --release` | You want to measure performance |
| `cargo xtask run -- <options>` | You want to pass options to the viewer (see below) |
| `cargo xtask check` | Before committing: formatting, lints, tests, doc build |
| `cargo xtask fmt` | You want the code formatted |
| `cargo xtask assets` | The demo's assets are missing or damaged |
| `cargo xtask image ...` | You want to crop, compare or measure screenshots |
| `cargo xtask doc --open` | You want to read the API documentation |
| `cargo xtask stage` | You only want the DLLs copied (for example before debugging in an IDE) |

## Viewer options

| Option | Effect |
| --- | --- |
| `--set <name>=<value>` | Set a console variable. Repeatable |
| `--list-cvars` | Print every console variable with its value and description, then exit |
| `--exit-after <seconds>` | Close automatically; used by automated tests |
| `--frames <count>` | Close after rendering this many frames |
| `--screenshot <file.png>` | Save the last frame before closing (with `--frames` or `--exit-after`) |
| `--camera <x,y,z,tx,ty,tz>` | Start at `x,y,z` looking at `tx,ty,tz` instead of on the guided flight |
| `--debug-layer`, `--no-debug-layer` | Turn Direct3D validation on or off (see [troubleshooting](04-performance-and-troubleshooting.md)) |
| `--help` | Show the options and keys |

Example:

```powershell
cargo xtask run -- --set app.window.width=1920 --set app.window.height=1080
```

## What gets staged, and why

Tarn's executables load a few DLLs that cargo does not know about.
`cargo xtask stage` (run automatically by `cargo xtask run`) puts them in
`target\debug` or `target\release`:

| Files | Purpose | Source |
| --- | --- | --- |
| `dxcompiler.dll`, `dxil.dll` | HLSL shader compiler, used for hot reload | Windows SDK, or `DXC_DIR` |
| `D3D12\D3D12Core.dll`, `D3D12\d3d12SDKLayers.dll` | A pinned Direct3D 12 runtime and its debug layer | Agility SDK from `cargo xtask fetch` |
| `amd_fidelityfx_*_dx12.dll` | AMD FSR upscaling, frame generation, denoising, radiance caching | `FSR_SDK_DIR` |

If `FSR_SDK_DIR` is not set, staging prints a warning and continues; the
renderer then reports FSR features as unavailable and uses its fallbacks.

## Troubleshooting

**`cargo fmt` or `cargo clippy` says the component "is not installed for the
toolchain".** This happens when a rustup installation in `%USERPROFILE%\.cargo\bin`
shadows the tools of a standalone Rust install. `cargo xtask check` avoids the
problem by running the tools that sit next to the active `cargo`. To use
`cargo fmt` directly, either add the component to the rustup toolchain
(`rustup component add rustfmt clippy`) or call `cargo xtask check`.

**`the Agility SDK has not been downloaded`.** Run `cargo xtask fetch`.

**The viewer exits saying a texture or model file was not found.** Run
`cargo xtask assets`.

More in [Performance and troubleshooting](04-performance-and-troubleshooting.md).

**`no Windows SDK found`.** Install the Windows SDK through the Visual Studio
Installer, or set `DXC_DIR` in `local.env` to a folder containing
`dxcompiler.dll` and `dxil.dll`.
