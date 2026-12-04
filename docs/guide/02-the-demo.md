# The demo

The viewer's default scene is an island: mountains in the north-east, forested
foothills, a river that runs from the mountains through a lake to a bay, and
open sea to the south-west. Everything on it is generated or scattered by
Tarn; only the ground textures, trees, rocks and ferns are scanned assets.

```powershell
cargo xtask run --release
```

(Use `--release` for anything you want to judge by frame rate. The debug build
runs the same code with the renderer's own crates lightly optimized.)

## The guided flight

The viewer starts on a looping flight of about a minute and a half:

| Leg | What to look at |
| --- | --- |
| Out at sea, dawn | Ocean swell, foam, the island's silhouette through haze, low sun on the clouds |
| Into the bay | Waves damping in the shallows, shore foam, wet sand, reflections of the hills |
| Up the river | Flowing water, traced reflections of the banks and trees |
| The lake | Still water mirroring forest and peaks |
| Under the trees | Full-detail firs, ferns, soft traced shadows and bounced light on the forest floor |
| Over the forest | A quarter of a million trees, most of them imposters |
| Among the peaks | Erosion gullies, scree, snow, cloud shadows moving over the land |
| Back down the valley | The whole landscape with the sea beyond |

The sun rises from 9° to 42° over the flight and drops back at the end.

- `T` takes the camera over where the flight is, and `T` again hands it back.
- `--set app.tour=false` starts with the camera in your hands.
- `--set app.tour_start=40` starts 40 seconds into the flight.

## Flying yourself

| Key | Effect |
| --- | --- |
| `W` `A` `S` `D` | Forward, left, back, right |
| `Q` `E` | Down, up |
| Right mouse button | Hold and drag to look |
| `Shift` | Ten times faster (the island is 8 km across) |
| `Ctrl` | Five times slower |

The panel's "Camera" section sets the flying speed and how many times faster
`Shift` makes it; `camera.speed` (default 6 m/s) and `camera.boost` (default
10) set them from the start.

The camera is not stopped by the ground or the water. Below the surface you
see the water from underneath: the sky through Snell's window, and light
fading with depth.

To start somewhere specific, give a position and a point to look at, in
meters (`x` east, `y` up, `z` south, the island's center at the origin):

```powershell
cargo xtask run --release -- --camera 100,190,-500,300,100,-700
```

Places worth visiting: the river mouth near `(-534, 870)`, the lake near
`(68, 31)` with its surface at 38 m, a forest glade near `(250, -670)`, the
river's source near `(1619, -722)`.

## Lighting modes

`P` cycles through three, and `r.lighting` chooses the one to start with.

| Mode | `r.lighting` | What it is |
| --- | --- | --- |
| Hybrid | `hybrid` | The default. Rasterized surfaces; traced sun shadows; one traced bounce of diffuse and specular light; denoised |
| Path traced | `pathtraced` | The same, but each traced ray carries on for `r.pathtraced.bounces` surfaces (default 3). Costs about a third more tracing time |
| Reference | `reference` | A progressive path tracer with no shortcuts, water and clouds included. Noisy at first; hold the camera still and it converges. The guided flight's motion does not suit it: press `T` first |

Outdoors under one sun the hybrid and path-traced modes look almost the same.
That is expected: the first bounce carries nearly all the light.

To see the real-time image and the reference side by side, set `r.compare`
(or tick "Compare with reference" in the panel): the right half of the screen
becomes the reference path tracer at the same camera, converging while the
camera holds still. `r.reference.clouds=false` composites the real-time
clouds into the reference instead of path tracing them, which converges several
times faster under heavy cloud.

`r.checkerboard` traces only half the pixels each frame, alternating, and
fills in the rest from their neighbors: about a fifth less tracing time for a
slightly softer image. The low preset turns it on.

`N` turns the denoiser off so you can see the raw one-sample-per-pixel
signal. `F7`, `F8` and `F9` show the denoised sun shadow, indirect diffuse and
indirect specular light on their own; `F1` returns to the final image.

## Upscaling

By default the frame is rendered at two thirds of the window's resolution and
AMD FSR reconstructs the full image.

| `r.upscaling` | Rendered at |
| --- | --- |
| `off` | Window resolution, no temporal anti-aliasing (shimmers) |
| `native` | Window resolution, FSR anti-aliasing only |
| `quality` | 67% (default) |
| `balanced` | 59% |
| `performance` | 50% |
| `ultra` | 33% |

`r.sharpness` (0 to 1) adds FSR's sharpening pass. The log line
`AMD FSR upscaling enabled version=...` says which FSR version the SDK chose.

## Frame generation

```powershell
cargo xtask run --release -- --set r.frame_generation=true
```

FSR then shows one generated frame between every two rendered ones. The title
bar reports the *rendered* frame rate followed by "rendered, twice that
shown". `G` pauses and resumes generation.

- It has to be chosen at startup because FSR supplies the window's swapchain.
- It adds latency, and it is at its best when the rendered rate is already
  above 60 fps.
- It was verified by FSR's own frame counters, not by eye. If you see
  ghosting or uneven pacing, that is worth reporting; `G` gives you an
  immediate comparison.

## Time of day, seasons and weather

These apply when you are flying yourself (the guided flight sets the hour on
its own). The settings panel (`Tab`) has sliders for all of them.

| Setting | Default | Try |
| --- | --- | --- |
| `time.hour` | 9 | `6` for sunrise, `19.5` for dusk, `23` for the moon and stars |
| `time.speed` | 0 | `0.5` for half an hour per second |
| `time.day` | 174 | Day of the year: `20` for winter snow, `290` for autumn colours |
| `world.latitude` | 47 | `0` for a tropical sun overhead, `65` for long low days |
| `weather` | `fair` | `clear`, `cloudy`, `overcast`, `foggy`, `rain`, `storm`, `snow` |
| `weather.auto` | 0 | `60` to let the weather change by itself about once a minute |
| `wind.speed` | -1 (the weather's) | `15` for a strong wind whatever the weather |
| `wind.direction` | 45 | Compass bearing the wind blows toward, with `wind.speed` |
| `ocean.choppiness` | 1 | `0` for rounded swell |

Under the weather list, "Set the wind by hand" takes the wind away from the
weather: its speed and the direction it blows toward then stay as you set
them while the weather changes everything else. The wind bends the grass and
trees and drives the clouds, the waves and the rain.

`K` and `L` move the clock an hour back or forward, `M` jumps a month ahead,
and `J` steps to the next weather, changing over a few seconds.

```powershell
cargo xtask run --release -- --set app.tour=false --set time.hour=19.5 --set weather=storm
```

`[` and `]` make the image darker or brighter, and `X` switches automatic
exposure off and on.

## Ripples

`R` throws a stone into the water ten meters ahead of the camera, and
`water.stones` throws one every so many seconds. The rings spread through a
128 m window of water that follows the camera. They show best at a low angle
over open water; in clear shallow water, looking down, the caustics on the
bed outshine them.

## Screenshots

`F12`, or **Screenshot** in the panel, saves the frame on screen, without the
panel, into a `Tarn` folder in your Pictures folder (wherever Windows keeps
it, OneDrive included), named for the date and time:
`tarn-2026-12-04-120121.png`. The panel's **Screenshots** section picks what
is saved and opens the folder:

| `app.screenshot.format` | Saves |
| --- | --- |
| `both` (default) | Both of the below, under the same name |
| `png` | The picture as shown: 8-bit sRGB, after bloom and tone mapping |
| `exr` | The raw frame: linear Rec. 709 color in nits, 32-bit float, before bloom and tone mapping (motion blur and depth of field, when on, are already in it) |

The raw EXR is for grading or tone mapping elsewhere. Its values are real
luminances (a clear sky is a few thousand nits, the sun's disk millions), so
an editor shows it as white until you lower its exposure. It is large: about
16 bytes a pixel, some 130 MB at 4K, which a OneDrive-synced Pictures folder
will upload. `app.screenshot.folder` saves somewhere else instead. With HDR10
output the PNG is converted back to SDR, with `r.hdr.paper_white` as white.
The files are written on a thread of their own, so the frame only stalls for
reading the image back from the GPU.

For repeatable captures from the command line:

```powershell
cargo xtask run --release -- --frames 300 --camera -1700,6,2100,0,250,0 --screenshot captures/sea.png
```

renders 300 frames (enough for the clouds, exposure and denoiser to settle),
saves the last one and exits. `captures/` is ignored by git.

Two captures can be compared side by side, or measured against each other:

```powershell
cargo xtask image compare captures/a.png captures/b.png captures/ab.png
```

```powershell
cargo xtask image diff captures/a.png captures/b.png
```

## The volcanic island

`--set app.scene=volcanic` loads a second, tropical island (latitude 20°
unless `world.latitude` says otherwise). It is an old shield volcano worn into
sea cliffs and amphitheater valleys on its windward (north-east) side, with
waterfalls dropping off them into plunge pools and several rivers. A young
cone in the east holds a lava lake that throws up a burst of glowing lava
every few seconds, smokes, and spills a lava flow down to the sea, where it
steams. The forest is tree ferns. The terrain is generated on the first run
(`TerrainDesc::volcanic_island`) and cached next to the island's.

The tour starts at dawn off the cliffs, flies in to the tallest waterfall and
up over its lip, crosses to the crater, follows the lava down to the sea at
sunset, and ends offshore at night with the volcano glowing.

## Switching scenes

The list at the top of the settings panel (`Tab`) switches between the
island, the volcanic island and the test scene. The new scene loads in the
same window in a few seconds (the window does not respond meanwhile), keeping
the date, weather and render settings, and the time of day if you are flying
yourself. On the guided flight, the new scene's flight starts from the
beginning. The list is greyed out with frame generation on. If a scene cannot
load (its assets are missing), the viewer closes with the error.

For automated runs, `--switch-to volcanic@120` switches after 120 frames; give
it more than once to switch again later.

## Generating new scenes

"Terrain generator…" in the panel opens a window for making a new landscape:

| Section | Settings |
| --- | --- |
| Landform | Coastal (a mountain range, a river and a lake, fir forest) or volcanic (a tropical island with sea cliffs, waterfalls, lava and tree ferns), and the seed (`Random` picks one) |
| Land | Highest summit, erosion (more cuts deeper valleys and takes longer), the steepest slope loose ground holds (lower gives smoother hills), sea depth, glaciation (coastal) |
| Water | Rivers, side streams per river, the lake's size (coastal) |
| Plants | Forest, undergrowth and rocks, each 0 to 2 times the usual, and the tree line |
| Climate | Latitude: 47° temperate, 20° tropical |

`Generate` builds the terrain in the background in about ten seconds, while
the current scene keeps running, and then loads it as the scene "Generated" in
the list, with its plants, rivers, waterfalls and (on a volcanic island) lava.
It stays in the list until the next one is generated; it is not saved to
disk. Changing the landform resets the other settings to that landform's
usual ones, and "Usual settings" does so on purpose. Every landscape is 8 km
across, and each landform keeps its layout (a coastal island's mountains
are always in the north-east); the seed and the settings change the shapes.

A generated scene starts with the camera in your hands. Its guided flight
follows the built-in island's plan and may pass through trees or hills.

The `gen.*` variables set the window's starting values (`--list-cvars` shows
them), and `--switch-to generated@5` generates a scene from them without the
panel:

```powershell
cargo xtask run --release -- --set gen.landform=volcanic --set gen.seed=11 --set gen.forest=2 --switch-to generated@5
```

## The test scene

`--set app.scene=test` loads a small material test scene (a checkered floor,
a spinning cube, and a grid of spheres from rough to smooth and plastic to
metal) that starts instantly and needs no downloaded assets. It is the
quickest place to try a shader edit: change a file under `shaders/` while the
viewer runs and the image updates.

## Known rough edges

- Trees, rocks and plants dissolve from one level of detail to the next
  instead of switching. Flying very fast you may still see the dissolve as a
  shimmer at a tree's transition distance.
- Under overcast skies the real-time clouds' undersides are lighter and
  greyer than the path-traced ones in the reference (`r.compare` shows it).
- Stone ripples are faint in clear, shallow water.
- From high up, the largest ocean waves can be seen to repeat.
- A few scanned boulders are a warmer colour than the ground they sit on.
- Snow only appears on the highest peaks.
