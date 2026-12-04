# 10 — Post-processing and display

> **Design page.** This describes the intended renderer. Where the code differs,
> [11 As built](11-as-built.md) says how.

Everything here runs at display resolution, after FSR Upscaling, which is where
the FSR documentation places these effects.

## Camera model

The camera is a physical one: aperture, shutter time and sensitivity define
exposure (EV100); focal length and sensor size define field of view and depth of
field. Scene lighting is in physical units, so a sunlit landscape and a moonlit
one are both correct without hand-tuning.

## Stages

| Order | Stage | Notes |
| --- | --- | --- |
| 1 | Depth of field | Physically based circle of confusion; gather blur with separate near and far fields |
| 2 | Motion blur | Per-pixel, from the motion vector target; off by default when frame generation is on |
| 3 | Bloom | Progressive downsample and upsample chain; energy conserving, no threshold |
| 4 | Exposure | Histogram-based auto exposure with adaptation speed and compensation, or manual EV |
| 5 | Lens effects | Vignette, optional chromatic aberration and dirt; all default off or subtle |
| 6 | Color grading | Optional 3D lookup table in a log working space |
| 7 | Tonemapping | Display transform: AgX by default, ACES and a neutral curve as alternatives |
| 8 | Output encoding | sRGB, HDR10 (PQ) or scRGB depending on the swapchain |
| 9 | Film grain, dithering | After encoding, to hide banding |

The exposure value computed here is also given to FSR Upscaling when Tarn's
exposure is used instead of the upscaler's automatic one, so both agree.

## HDR output

- The presenter detects display capabilities (peak luminance, color primaries).
- In HDR the display transform maps to the display's actual peak rather than
  clipping at SDR white; paper-white and peak-luminance settings are exposed.
- Frame generation is told the transfer function and luminance range, as its API
  requires.
- UI is composited at a fixed, comfortable brightness in HDR.

## Debug UI

The viewer's interface (`egui`) is drawn into a separate premultiplied-alpha
target and composited by the presenter. Panels:

- **Settings**: integrator, FSR quality mode and version, frame generation,
  per-feature quality.
- **Environment**: time of day, weather, clouds, fog.
- **Terrain and water**: generation parameters with re-run, ocean and river
  controls.
- **Timings**: per-pass GPU time, frame-time graph, memory by category.
- **Graph**: the compiled render graph, with any resource viewable full-screen.
- **Compare**: split-screen against the reference integrator.
- **Console**: cvars and log.

## Captures

- Screenshot in SDR (PNG) or scene-referred HDR (EXR).
- Any render-graph resource to EXR.
- A fixed camera path for repeatable performance and image comparisons.
