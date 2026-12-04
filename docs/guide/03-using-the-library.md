# Using Tarn in your own program

Applications depend on one crate, `tarn`, and usually start with

```rust
use tarn::prelude::*;
```

Every snippet on this page is taken from a documentation example that is
compiled by `cargo xtask check`, so they stay in step with the code. The
viewer (`apps/viewer`) is the complete worked example: `main.rs` is the frame
loop and `scenes.rs` builds both demo scenes.

## The four objects

| Object | What it is | Lives for |
| --- | --- | --- |
| `Device` | The GPU: creates and destroys resources, submits work | The program |
| `Swapchain` | The window's images | The window |
| `Renderer` | The scene on the GPU and the passes that draw it | The program |
| `View` | A camera and the time, passed to `render` | One frame |

There is no global state. You create these, keep them, and pass them to each
other explicitly.

## A frame, start to finish

```rust
let mut device = Device::new(&DeviceDesc::default())?;
let mut swapchain = Swapchain::new(&mut device, &window, 1600, 900)?;
let mut renderer = Renderer::new(
    &mut device,
    &RendererDesc {
        shader_dir: "shaders".into(),
        shader_cache_dir: None,
        width: 1600,
        height: 900,
    },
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

`window` is anything with a Win32 window handle; the viewer uses `winit`.
`shader_dir` must point at this repository's `shaders/` folder: shaders are
compiled when the program starts (and cached on disk if you give a
`shader_cache_dir`).

When the window changes size, call `swapchain.resize(&mut device, w, h)` and
`renderer.resize(w, h)`. Before exiting, call `swapchain.destroy(&mut device)`.

## Scene content

Everything is added through the renderer and identified by a small id.

| Call | Gives you |
| --- | --- |
| `add_mesh(&mut device, &MeshData)` | `MeshId`. `MeshData::cuboid`, `plane` and `sphere` make simple shapes |
| `add_texture(&mut device, &ImageData)` | `TextureId` |
| `add_material(Material)` | `MaterialId`. Base colour, roughness, metalness, emission, optional textures, cutout, two-sidedness |
| `add_instance(mesh, material, Mat4)` | `InstanceId`: one copy of a mesh in the world |
| `set_transform(instance, Mat4)` | Moves an instance; motion vectors follow automatically |
| `remove_instance(instance)` | Removes it |
| `set_material(id, Material)` | Changes a material in place |

Coordinates are right-handed with `+y` up, in meters. Every mesh that is added
also gets a ray-tracing acceleration structure, so shadows, reflections and
bounced light need no extra work.

### Models from files

`tarn::asset::load_gltf` reads a glTF file into a `Model` (meshes, materials,
images) without touching the GPU. `tarn::props` uploads it with levels of
detail and places copies:

```rust
use tarn::props;

let model = tarn::asset::load_gltf("assets/polyhaven/boulder_01/boulder_01_2k.gltf".as_ref())?;
let boulders = props::upload(&mut device, &mut renderer, &model, &props::ROCKS)?;
props::place(&mut renderer, &boulders[0], vec3(10.0, 0.0, -4.0), 0.3, 1.5);
```

`props::ROCKS`, `props::TREES` and `props::PLANTS` are ready-made detail
settings: how much of the model is kept at each distance, which level rays
see, and (for trees) the distance out to which a baked imposter stands in for
the model. Make your own `props::Detail` for other kinds of object.

### Levels of detail by hand

`add_lod_mesh` uploads a simpler version of a mesh and `set_mesh_lods(mesh,
&[(lod, distance), ...])` tells the renderer when to switch to it. The
switch is not sudden: over a band a fifth as long as the distance beyond it,
the two levels dissolve into each other (and the last into nothing).
`set_mesh_material` lets a level use a different material from the instance,
which is how an imposter replaces a tree. `tarn::asset::simplify`,
`thin_cards` and `bake_imposter` make the simpler versions.

## Landscapes

```rust
use tarn::terrain::TerrainDesc;
use tarn::world;

let terrain = world::cached_terrain(&TerrainDesc::default(), "assets/cache".as_ref())?;
let layers = world::standard_ground(&mut device, &mut renderer, "assets/polyhaven".as_ref())?;
let landscape = world::landscape_from_terrain(&terrain, layers);
renderer.set_landscape(&mut device, &landscape)?;
```

- `TerrainDesc` describes the landscape: `seed`, `resolution`, `world_size`,
  how much erosion to run, and so on. The same description always generates
  exactly the same terrain. The layout (mountains north-east, sea south-west,
  one main river through a lake) is fixed; the seed changes the shapes.
- `cached_terrain` generates it (about ten seconds at the default size) or
  loads it from the cache folder if that description was generated before.
- `standard_ground` loads the eight ground materials. `landscape_from_terrain`
  turns heights, masks, rivers and lakes into what the renderer draws.
- The `Terrain` stays useful afterwards: `terrain.height(x, z)`,
  `terrain.water_height(x, z)`, `terrain.rivers`, `terrain.lakes`, and
  `terrain.scatter(&ScatterRule, seed)` for placing things on it:

```rust
use tarn::terrain::{ScatterRule, Terrain, TerrainDesc};

let rocks = terrain.scatter(&ScatterRule { density: 0.0001, ..ScatterRule::default() }, 1);
for rock in &rocks {
    // rock.position, rock.rotation, rock.scale, rock.normal
}
```

`ScatterRule` limits placements by altitude, slope, spacing, distance from
water and a clustering noise. `populate_island` in the viewer's `scenes.rs`
shows trees, rocks and ferns placed this way.

## Sky, sun, clouds and sea

`renderer.environment` is a plain struct you can change at any time:

```rust
renderer.environment.sun.elevation = 12.0_f32.to_radians();
renderer.environment.sun.azimuth = 250.0_f32.to_radians();
renderer.environment.clouds.coverage = 0.6;
renderer.environment.atmosphere.haze_density = 2.0;
renderer.environment.ocean.enabled = true;
renderer.environment.ocean.wind_speed = 12.0;
```

Angles are in radians here (the viewer's `sun.*` settings are in degrees).
The ocean fills the world at `ocean.sea_level`; a landscape's rivers and lakes
come with the landscape.

## Settings

`renderer.settings` is likewise a plain struct:

| Field | What it does |
| --- | --- |
| `lighting` | `LightingMode::Hybrid`, `PathTraced` or `Reference` |
| `path_bounces`, `reference_bounces` | Path lengths for the two path-traced modes |
| `denoise` | The hybrid and path-traced modes' denoiser |
| `upscaling` | `Upscaling::Off` or `Upscaling::Fsr(UpscaleQuality::...)` |
| `sharpness` | FSR sharpening, 0 to 1 |
| `auto_exposure`, `exposure_ev` | Automatic exposure, and the manual value used when it is off |
| `bloom`, `contrast`, `saturation` | The look of the final image |
| `debug_view` | Show one intermediate result instead of the final image |

## Frame generation

Create the swapchain through FSR instead of directly, and tell FSR about each
frame after rendering it:

```rust
let (mut swapchain, mut generator) = tarn::FrameGenerator::new(&mut device, &window, 1600, 900)?;

// Each frame, after renderer.render(..) and before device.submit():
generator.prepare(&mut device, renderer.generation_frame(&view).as_ref())?;

// On exit, instead of swapchain.destroy(..):
generator.destroy(&mut device, swapchain)?;
```

On a resize, call `generator.release_context()`, then `swapchain.resize(..)`,
then `generator.resized(&device, &swapchain)`. `generator.enabled` pauses
and resumes generation. The viewer's `main.rs` shows all of it in place,
including falling back to a plain swapchain when FSR is unavailable.

## Reading the code

- `cargo xtask doc --open` builds the API reference; every public item is
  documented.
- Each shader under `shaders/` begins with an explanation of the technique in
  plain language, with the paper it follows.
- [As built](../design/11-as-built.md) lists the passes of a frame in order
  and says which file each lives in.
