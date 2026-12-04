//! The Tarn viewer: an interactive sandbox for the renderer.
//!
//! Run it with `cargo xtask run`, which first copies the runtime DLLs into
//! place. Options go after `--`:
//!
//! ```text
//! cargo xtask run -- --set app.window.width=1920 --set app.window.height=1080
//! ```
//!
//! For automated checks the viewer can render a fixed number of frames, save
//! the last one and exit:
//!
//! ```text
//! cargo xtask run -- --frames 30 --screenshot captures/test.png
//! ```

mod controls;
mod generator;
mod options;
mod overlay;
mod scenes;
mod screenshots;
mod tour;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tarn::log::Level;
use tarn::prelude::*;
use tarn::terrain::Landform;
use tracing::{error, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use controls::Controls;
use generator::{Generated, Generation, Recipe, RecipeVars};
use options::Options;
use overlay::{Overlay, Panel};
use scenes::Scene;
use screenshots::Screenshots;

/// Handles to the viewer's own console variables.
struct Settings {
    width: CVar<i32>,
    height: CVar<i32>,
    title: CVar<String>,
    scene: CVar<String>,
    vsync: CVar<bool>,
    animate: CVar<bool>,
    tour: CVar<bool>,
    tour_start: CVar<f32>,
    lighting: CVar<String>,
    denoise: CVar<bool>,
    ray_regeneration: CVar<bool>,
    compare: CVar<bool>,
    checkerboard: CVar<bool>,
    #[cfg(feature = "radiance-cache")]
    radiance_cache: CVar<bool>,
    reference_bounces: CVar<i32>,
    reference_clouds: CVar<bool>,
    path_bounces: CVar<i32>,
    debug_view: CVar<i32>,
    upscaling: CVar<String>,
    frame_generation: CVar<bool>,
    sharpness: CVar<f32>,
    exposure: CVar<f32>,
    auto_exposure: CVar<bool>,
    day: CVar<f32>,
    hour: CVar<f32>,
    time_speed: CVar<f32>,
    latitude: CVar<f32>,
    weather: CVar<String>,
    weather_auto: CVar<f32>,
    wind_speed: CVar<f32>,
    wind_direction: CVar<f32>,
    camera_speed: CVar<f32>,
    camera_boost: CVar<f32>,
    generator_window: CVar<bool>,
    /// The terrain generator's starting recipe.
    recipe: RecipeVars,
    stones: CVar<f32>,
    preset: CVar<String>,
    grass: CVar<bool>,
    fog_steps: CVar<i32>,
    fog_shadows: CVar<bool>,
    precipitation: CVar<bool>,
    motion_blur: CVar<f32>,
    overlay: CVar<bool>,
    hdr: CVar<String>,
    hdr_paper_white: CVar<f32>,
    hdr_peak: CVar<f32>,
    dof: CVar<bool>,
    dof_focus: CVar<f32>,
    dof_f_number: CVar<f32>,
    dof_focal_length: CVar<f32>,
    ocean: CVar<bool>,
    ocean_level: CVar<f32>,
    ocean_choppiness: CVar<f32>,
    compress_textures: CVar<bool>,
    antilag: CVar<bool>,
    pacing_log: CVar<bool>,
    pacing_warmup: CVar<f32>,
    screenshot_format: CVar<String>,
    screenshot_folder: CVar<String>,
}

impl Settings {
    fn register(cvars: &mut CVars) -> Self {
        Self {
            width: cvars.register(
                "app.window.width",
                1600,
                "Initial window width in logical pixels",
            ),
            height: cvars.register(
                "app.window.height",
                900,
                "Initial window height in logical pixels",
            ),
            title: cvars.register("app.window.title", String::from("Tarn Viewer"), "Window title"),
            scene: cvars.register(
                "app.scene",
                String::from("island"),
                "What to show: island (the demo landscape), volcanic (a tropical volcanic island with waterfalls and lava) or test (material test scene)",
            ),
            vsync: cvars.register("app.vsync", true, "Wait for vertical sync when presenting"),
            animate: cvars.register("app.animate", true, "Advance scene animation"),
            tour: cvars.register(
                "app.tour",
                true,
                "Start on the scene's guided flight (T takes over the camera and hands it back)",
            ),
            tour_start: cvars.register(
                "app.tour_start",
                0.0,
                "Seconds into the guided flight to start at",
            ),
            lighting: cvars.register(
                "r.lighting",
                String::from("hybrid"),
                "Integrator: hybrid (real time), pathtraced (real time, whole light paths) or \
                 reference (progressive path tracer)",
            ),
            denoise: cvars.register("r.denoise", true, "Denoise the hybrid integrator's output"),
            checkerboard: cvars.register(
                "r.checkerboard",
                false,
                "Trace every other pixel (alternating each frame) and fill in the rest",
            ),
            compare: cvars.register(
                "r.compare",
                false,
                "Split screen: the right half shows the reference path tracer, converging while still",
            ),
            ray_regeneration: cvars.register(
                "r.ray_regeneration",
                false,
                "Denoise with AMD FSR Ray Regeneration (RDNA, DX12) instead of Tarn's denoiser",
            ),
            #[cfg(feature = "radiance-cache")]
            radiance_cache: cvars.register(
                "r.radiance_cache",
                false,
                "End real-time paths early in AMD FSR Radiance Caching, a neural radiance cache                  that learns the scene's lighting while it runs (DX12)",
            ),
            path_bounces: cvars.register(
                "r.pathtraced.bounces",
                3,
                "Surfaces a path visits after the one on screen in the pathtraced integrator",
            ),
            reference_clouds: cvars.register(
                "r.reference.clouds",
                true,
                "Path trace the clouds in the reference renderer (off: composite the real-time ones)",
            ),
            reference_bounces: cvars.register(
                "r.reference.bounces",
                8,
                "Longest path the reference path tracer follows",
            ),
            debug_view: cvars.register(
                "r.debug_view",
                0,
                concat!(
                    "Debug view: 0 off, 1 albedo, 2 normals, 3 roughness, 4 depth, 5 motion, ",
                    "6 sun visibility, 7 indirect diffuse, 8 indirect specular"
                ),
            ),
            upscaling: cvars.register(
                "r.upscaling",
                String::from("quality"),
                "AMD FSR upscaling: off | native | quality | balanced | performance | ultra",
            ),
            frame_generation: cvars.register(
                "r.frame_generation",
                false,
                "Show an FSR-generated frame between every two rendered ones",
            ),
            sharpness: cvars.register("r.sharpness", 0.0, "Extra FSR sharpening, 0 to 1"),
            exposure: cvars.register(
                "r.exposure",
                14.0,
                "Exposure value (EV100) when automatic exposure is off",
            ),
            auto_exposure: cvars.register(
                "r.auto_exposure",
                true,
                "Adapt exposure to scene brightness",
            ),
            day: cvars.register(
                "time.day",
                174.0,
                "Day of the year, 0 (1 January) to 365: sets the season",
            ),
            hour: cvars.register("time.hour", 9.0, "Local solar time in hours (12 = noon)"),
            time_speed: cvars.register(
                "time.speed",
                0.0,
                "Hours that pass per second (0 = the clock stands still)",
            ),
            latitude: cvars.register(
                "world.latitude",
                47.0,
                "Latitude in degrees (north positive): the sun's path and the climate",
            ),
            weather: cvars.register(
                "weather",
                String::from("fair"),
                "clear | fair | cloudy | overcast | foggy | rain | storm | snow",
            ),
            stones: cvars.register(
                "water.stones",
                0.0,
                "Throw a stone into the water ahead of the camera every this many seconds (0 = never; R throws one)",
            ),
            weather_auto: cvars.register(
                "weather.auto",
                0.0,
                "Change the weather by itself about every this many seconds (0 = never)",
            ),
            wind_speed: cvars.register(
                "wind.speed",
                -1.0,
                "Wind speed in m/s whatever the weather (negative = the weather's own)",
            ),
            wind_direction: cvars.register(
                "wind.direction",
                45.0,
                "Compass bearing in degrees the wind blows toward, with wind.speed",
            ),
            camera_speed: cvars.register(
                "camera.speed",
                6.0,
                "Flying speed in meters per second",
            ),
            camera_boost: cvars.register(
                "camera.boost",
                10.0,
                "How many times faster the camera flies with Shift held",
            ),
            generator_window: cvars.register(
                "app.generator",
                false,
                "Open the terrain generator's window at start-up",
            ),
            recipe: RecipeVars::register(cvars),
            preset: cvars.register(
                "r.preset",
                String::new(),
                concat!(
                    "Quality preset: low | medium | high | ultra; sets r.lighting, r.upscaling, ",
                    "r.pathtraced.bounces, r.fog_steps, r.fog_shadows, r.grass and r.checkerboard ",
                    "(each can still be set after it)"
                ),
            ),
            grass: cvars.register("r.grass", true, "Grow grass on the landscape near the camera"),
            fog_steps: cvars.register(
                "r.fog_steps",
                16,
                "Samples per pixel through fog (0 = no fog); each traces a shadow ray",
            ),
            fog_shadows: cvars.register(
                "r.fog_shadows",
                true,
                "Light shafts: shadow the fog with a ray per sample",
            ),
            precipitation: cvars.register("r.precipitation", true, "Draw falling rain and snow"),
            motion_blur: cvars.register(
                "r.motion_blur",
                0.5,
                "Motion blur: fraction of the frame the shutter is open (0 = off)",
            ),
            screenshot_format: cvars.register(
                "app.screenshot.format",
                "both".to_string(),
                concat!(
                    "What F12 saves: png (the picture as shown) | exr (raw: linear HDR in nits, ",
                    "before bloom and tone mapping) | both"
                ),
            ),
            screenshot_folder: cvars.register(
                "app.screenshot.folder",
                String::new(),
                "Where F12 saves screenshots (empty = a Tarn folder in your Pictures)",
            ),
            overlay: cvars.register(
                "app.overlay",
                true,
                "Show the settings panel (Tab toggles it; off in --frames runs unless set)",
            ),
            hdr: cvars.register(
                "r.hdr",
                "auto".to_string(),
                concat!(
                    "HDR10 output: auto (when Windows has the display in HDR mode) | on | off. ",
                    "Not with frame generation"
                ),
            ),
            hdr_paper_white: cvars.register(
                "r.hdr.paper_white",
                200.0,
                "HDR: brightness of white in nits (what SDR white would be)",
            ),
            hdr_peak: cvars.register(
                "r.hdr.peak",
                0.0,
                "HDR: the display's peak brightness in nits (0 = as the display reports it)",
            ),
            dof: cvars.register("r.dof", false, "Depth of field"),
            dof_focus: cvars.register(
                "r.dof.focus",
                0.0,
                "Focus distance in meters (0 = focus on the center of the screen)",
            ),
            dof_f_number: cvars.register(
                "r.dof.f_number",
                2.8,
                "Aperture f-number: smaller blurs more",
            ),
            dof_focal_length: cvars.register(
                "r.dof.focal_length",
                50.0,
                "Lens focal length in millimeters: longer blurs more",
            ),
            ocean: cvars.register("ocean.enabled", false, "Fill the world with sea"),
            ocean_level: cvars.register("ocean.level", 0.0, "Height of calm water in meters"),
            ocean_choppiness: cvars.register(
                "ocean.choppiness",
                1.0,
                "How sharply wave crests peak (0 = rounded)",
            ),
            compress_textures: cvars.register(
                "asset.compress",
                true,
                "Block-compress material textures (BC7/BC5), cached in assets/cache/textures",
            ),
            antilag: cvars.register(
                "r.antilag",
                true,
                "AMD Anti-Lag 2: lower input latency (AMD GPUs; ignored elsewhere)",
            ),
            pacing_log: cvars.register(
                "app.pacing_log",
                false,
                "Measure present and display pacing and log a summary on exit",
            ),
            pacing_warmup: cvars.register(
                "app.pacing_warmup",
                3.0,
                "Seconds after start-up before app.pacing_log starts measuring",
            ),
        }
    }
}

/// Everything that exists once the window is up.
struct Graphics {
    // Declaration order is drop order: the renderer and swapchain go before
    // the device, and the window outlives them all.
    renderer: Renderer,
    swapchain: Swapchain,
    /// FSR frame generation, when the swapchain was created with it.
    generator: Option<tarn::FrameGenerator>,
    /// AMD Anti-Lag 2, on AMD GPUs. Released before the device.
    anti_lag: Option<tarn::AntiLag>,
    device: Device,
    scene: Scene,
    window: Window,
}

/// The application state driven by the window event loop.
struct Viewer {
    cvars: CVars,
    settings: Settings,
    options: Options,
    graphics: Option<Graphics>,
    controls: Controls,
    camera: Camera,
    /// The date, time of day and weather, which light and dress the scene.
    climate: Climate,
    /// Whether the camera is on the scene's guided flight.
    touring: bool,
    /// The settings panel, once the window exists.
    overlay: Option<Overlay>,
    /// The scene picked in the panel, loaded after the next frame (which
    /// shows that it is loading).
    pending_scene: Option<String>,
    /// The terrain generator's recipe, as the panel last left it.
    recipe: Recipe,
    /// A terrain being generated in the background.
    generation: Option<Generation>,
    /// The last terrain generated: the "generated" scene.
    generated: Option<Arc<Generated>>,
    started: Instant,
    last_frame: Instant,
    frames: u64,
    /// Smoothed frame time in milliseconds, for the title bar.
    frame_ms: f32,
    last_title_update: Instant,
    /// The frame count when Anti-Lag 2 last marked the reading of input, so
    /// that it marks once per frame.
    anti_lag_frame: Option<u64>,
    /// Presentation pacing measurements (`app.pacing_log`), once warmed up.
    pacing: Option<tarn::PacingLog>,
    /// Screenshots taken with F12 or the panel.
    screenshots: Screenshots,
    /// The first error raised inside an event callback, reported after the
    /// loop ends (event callbacks cannot return errors themselves).
    failure: Option<Box<dyn Error>>,
}

impl Viewer {
    /// Creates the device, swapchain, renderer and scene `app.scene` names,
    /// in `window` if given (a scene switch keeps the window), otherwise in a
    /// new one.
    fn create_graphics(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: Option<Window>,
    ) -> Result<Graphics, Box<dyn Error>> {
        tarn::profile_scope!("create_graphics");
        let window = match window {
            Some(window) => window,
            None => {
                let width = self.cvars.get(self.settings.width).max(1);
                let height = self.cvars.get(self.settings.height).max(1);
                let attributes = Window::default_attributes()
                    .with_title(self.cvars.get(self.settings.title))
                    .with_inner_size(LogicalSize::new(width, height));
                event_loop.create_window(attributes)?
            }
        };
        let size = window.inner_size();

        let debug_layer = self.options.debug_layer.unwrap_or(cfg!(debug_assertions));
        let mut device = Device::new(&DeviceDesc { debug_layer })?;
        // A swapchain that generates frames has to be created as one, so
        // the choice is made here; the G key then turns generation on and off.
        let mut generator = None;
        let mut swapchain = None;
        if self.cvars.get(self.settings.frame_generation) {
            match tarn::FrameGenerator::new(&mut device, &window, size.width, size.height) {
                Ok((with_generation, frame_generator)) => {
                    swapchain = Some(with_generation);
                    generator = Some(frame_generator);
                }
                Err(error) => warn!("frame generation is unavailable: {error}"),
            }
        }
        let mut swapchain = match swapchain {
            Some(swapchain) => swapchain,
            None => Swapchain::new(&mut device, &window, size.width, size.height)?,
        };
        swapchain.vsync = self.cvars.get(self.settings.vsync) && self.options.frames.is_none();
        let hdr = self.choose_hdr(&mut device, &mut swapchain, generator.is_some())?;
        // Anti-Lag 2 is set up whatever `r.antilag` says, so that it can be
        // switched on and off while running.
        let anti_lag = match tarn::AntiLag::new(&device) {
            Ok(anti_lag) => {
                info!(
                    enabled = self.cvars.get(self.settings.antilag),
                    "AMD Anti-Lag 2 is available"
                );
                Some(anti_lag)
            }
            Err(error) => {
                info!("{error}; running without it");
                None
            }
        };
        if let (Some(generator), Some(anti_lag)) = (&mut generator, &anti_lag) {
            generator.link_anti_lag(anti_lag);
        }

        let executable_dir =
            std::env::current_exe()?.parent().map(Path::to_path_buf).unwrap_or_default();
        let (width, height) = swapchain.size();
        let mut renderer = Renderer::new(
            &mut device,
            &RendererDesc {
                shader_dir: find_shader_dir(&executable_dir)?,
                shader_cache_dir: Some(executable_dir.join("shader-cache")),
                width,
                height,
            },
        )?;
        renderer.settings.lighting = match self.cvars.get(self.settings.lighting).as_str() {
            "hybrid" => LightingMode::Hybrid,
            "pathtraced" => LightingMode::PathTraced,
            "reference" => LightingMode::Reference,
            other => return Err(format!("r.lighting: unknown integrator '{other}'").into()),
        };
        renderer.settings.denoise = self.cvars.get(self.settings.denoise);
        renderer.settings.ray_regeneration = self.cvars.get(self.settings.ray_regeneration);
        renderer.settings.compare = self.cvars.get(self.settings.compare);
        renderer.settings.checkerboard = self.cvars.get(self.settings.checkerboard);
        #[cfg(feature = "radiance-cache")]
        {
            renderer.settings.radiance_cache = self.cvars.get(self.settings.radiance_cache);
        }
        renderer.settings.upscaling = match self.cvars.get(self.settings.upscaling).as_str() {
            "off" => Upscaling::Off,
            name => Upscaling::Fsr(
                UpscaleQuality::from_name(name)
                    .ok_or_else(|| format!("r.upscaling: unknown mode '{name}'"))?,
            ),
        };
        renderer.settings.sharpness = self.cvars.get(self.settings.sharpness);
        renderer.settings.path_bounces = self.cvars.get(self.settings.path_bounces).max(1) as u32;
        renderer.settings.reference_bounces =
            self.cvars.get(self.settings.reference_bounces).max(0) as u32;
        renderer.settings.reference_clouds = self.cvars.get(self.settings.reference_clouds);
        renderer.settings.debug_view =
            debug_view_from_index(self.cvars.get(self.settings.debug_view));
        renderer.settings.exposure_ev = self.cvars.get(self.settings.exposure);
        renderer.settings.auto_exposure.enabled = self.cvars.get(self.settings.auto_exposure);
        renderer.settings.grass = self.cvars.get(self.settings.grass);
        renderer.settings.fog_steps = self.cvars.get(self.settings.fog_steps).max(0) as u32;
        renderer.settings.fog_shadows = self.cvars.get(self.settings.fog_shadows);
        renderer.settings.precipitation = self.cvars.get(self.settings.precipitation);
        renderer.settings.motion_blur = self.cvars.get(self.settings.motion_blur);
        if let Some(hdr) = hdr {
            renderer.settings.hdr = hdr;
        }
        renderer.settings.depth_of_field =
            self.cvars.get(self.settings.dof).then(|| DepthOfField {
                focus_distance: self.cvars.get(self.settings.dof_focus),
                f_number: self.cvars.get(self.settings.dof_f_number),
                focal_length: self.cvars.get(self.settings.dof_focal_length),
            });
        let ocean = &mut renderer.environment.ocean;
        ocean.enabled = self.cvars.get(self.settings.ocean);
        ocean.sea_level = self.cvars.get(self.settings.ocean_level);
        ocean.choppiness = self.cvars.get(self.settings.ocean_choppiness);
        let scene_name = self.cvars.get(self.settings.scene);
        let overridden =
            |cvar: &str| self.options.cvar_overrides.iter().any(|(name, _)| name == cvar);
        let generated = match scene_name.as_str() {
            "generated" => Some(
                self.generated.clone().ok_or("app.scene: no terrain has been generated yet")?,
            ),
            _ => None,
        };
        // The volcanic island lies in the tropics and a generated scene
        // where its recipe says, unless told otherwise (and the other scenes
        // back at the default latitude, after a switch).
        if !overridden("world.latitude") {
            match (scene_name.as_str(), &generated) {
                (_, Some(generated)) => {
                    self.cvars.set(self.settings.latitude, generated.recipe.latitude);
                }
                ("volcanic", _) => self.cvars.set(self.settings.latitude, 20.0),
                _ => self.cvars.reset("world.latitude")?,
            }
        }
        self.climate = Climate::new(Calendar {
            day_of_year: self.cvars.get(self.settings.day).rem_euclid(365.25),
            hour: self.cvars.get(self.settings.hour).rem_euclid(24.0),
            latitude: self.cvars.get(self.settings.latitude).clamp(-89.0, 89.0).to_radians(),
        });
        let weather_name = self.cvars.get(self.settings.weather);
        let weather = Weather::named(&weather_name)
            .ok_or_else(|| format!("weather: unknown kind of weather '{weather_name}'"))?;
        self.climate.set_weather(weather, 0.0);
        // Start with the ground as that weather would have left it.
        self.climate.settle();
        let auto = self.cvars.get(self.settings.weather_auto);
        self.climate.auto_change = (auto > 0.0).then_some(auto);
        let wind = self.cvars.get(self.settings.wind_speed);
        self.climate.wind_override = (wind >= 0.0)
            .then(|| (wind, self.cvars.get(self.settings.wind_direction).to_radians()));
        let scene = match scene_name.as_str() {
            "test" => Scene::test_scene(&mut device, &mut renderer)?,
            "island" | "volcanic" | "generated" => {
                // Islands sit in the sea unless told otherwise.
                if !overridden("ocean.enabled") {
                    renderer.environment.ocean.enabled = true;
                }
                let asset_dir = find_asset_dir(&executable_dir)?;
                let compress = self.cvars.get(self.settings.compress_textures);
                let (device, renderer) = (&mut device, &mut renderer);
                match (scene_name.as_str(), &generated) {
                    (_, Some(generated)) => {
                        let (terrain, foliage) = (&generated.terrain, &generated.recipe.foliage);
                        match generated.recipe.landform {
                            Landform::Volcanic => Scene::tropical(
                                device, renderer, terrain, foliage, &asset_dir, compress,
                            )?,
                            _ => Scene::coastal(
                                device, renderer, terrain, foliage, &asset_dir, compress,
                            )?,
                        }
                    }
                    ("island", _) => Scene::island(device, renderer, &asset_dir, compress)?,
                    _ => Scene::volcanic(device, renderer, &asset_dir, compress)?,
                }
            }
            other => return Err(format!("app.scene: unknown scene '{other}'").into()),
        };
        self.camera = match self.options.camera {
            Some([x, y, z, tx, ty, tz]) => Camera::looking_at(vec3(x, y, z), vec3(tx, ty, tz)),
            None => scene.camera,
        };
        self.touring = self.cvars.get(self.settings.tour)
            && scene.tour.is_some()
            && self.options.camera.is_none();
        device.flush()?;
        let memory = device.memory_stats();
        info!(
            textures = memory.textures,
            heaps = memory.heaps,
            used_mib = memory.used >> 20,
            reserved_mib = memory.reserved >> 20,
            "placed textures"
        );
        info!(
            width,
            height,
            video_memory_mib = device.video_memory_in_use().map(|bytes| bytes >> 20),
            "viewer ready"
        );
        Ok(Graphics { renderer, swapchain, generator, anti_lag, device, scene, window })
    }

    /// Switches the swapchain to HDR10 if `r.hdr` asks for it and the
    /// display can show it, and returns the HDR brightness to render with
    /// (`None` for SDR).
    fn choose_hdr(
        &self,
        device: &mut Device,
        swapchain: &mut Swapchain,
        generating: bool,
    ) -> Result<Option<HdrOutput>, Box<dyn Error>> {
        let display = swapchain.display_info();
        let wanted = match self.cvars.get(self.settings.hdr).as_str() {
            "auto" => display.is_some_and(|display| display.hdr),
            "on" => true,
            "off" => false,
            other => return Err(format!("r.hdr: expected auto, on or off, not '{other}'").into()),
        };
        if !wanted {
            return Ok(None);
        }
        if generating {
            warn!("HDR output is not available with frame generation; staying in SDR");
            return Ok(None);
        }
        if !swapchain.set_hdr(device, true)? {
            warn!("the swapchain cannot present HDR10; staying in SDR");
            return Ok(None);
        }
        let reported = display.map_or(0.0, |display| display.max_luminance);
        let peak = match self.cvars.get(self.settings.hdr_peak) {
            peak if peak > 0.0 => peak,
            _ if reported > 0.0 => reported,
            _ => 1000.0,
        };
        let paper_white = self.cvars.get(self.settings.hdr_paper_white).max(1.0);
        info!(paper_white, peak, "HDR10 output");
        Ok(Some(HdrOutput { paper_white, peak }))
    }

    fn frame(&mut self) -> Result<bool, Box<dyn Error>> {
        tarn::profile_scope!("frame");
        let Some(graphics) = &mut self.graphics else {
            return Ok(true);
        };
        let Graphics { renderer, swapchain, generator, anti_lag, device, scene, window } = graphics;

        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(true); // minimized
        }
        if (size.width, size.height) != swapchain.size() {
            // Frame generation is set up for one display size.
            if let Some(generator) = generator {
                generator.release_context()?;
            }
            swapchain.resize(device, size.width, size.height)?;
            if let Some(generator) = generator {
                generator.resized(device, swapchain)?;
            }
            renderer.resize(size.width, size.height);
        }

        let now = Instant::now();
        // Automated runs use a fixed time step so their output is repeatable.
        let delta = if self.options.frames.is_some() {
            1.0 / 60.0
        } else {
            (now - self.last_frame).as_secs_f32().min(0.1)
        };
        self.last_frame = now;
        let time = if self.options.frames.is_some() {
            self.frames as f32 / 60.0
        } else {
            (now - self.started).as_secs_f32()
        };
        self.frame_ms += (delta * 1000.0 - self.frame_ms) * 0.05;

        match &scene.tour {
            Some(tour) if self.touring => {
                let (camera, hour) = tour.sample(time + self.cvars.get(self.settings.tour_start));
                self.camera = camera;
                self.climate.calendar.hour = hour;
            }
            _ => {
                self.controls.update_camera(&mut self.camera, delta);
                self.climate.calendar.advance(self.cvars.get(self.settings.time_speed) * delta);
            }
        }
        self.climate.update(delta);
        self.climate.apply(&mut renderer.environment, self.camera.position.y);
        if self.cvars.get(self.settings.animate) {
            scene.update(device, renderer, time)?;
        }
        let stones = self.cvars.get(self.settings.stones);
        if stones > 0.0 && (time / stones).floor() != ((time - delta) / stones).floor() {
            let ahead = self.camera.position + self.camera.forward() * 10.0;
            renderer.drop_into_water(ahead, 0.4, 0.1);
        }
        let view = View { camera: self.camera, time, delta_time: delta };
        self.screenshots.update();
        // The panel is laid out before rendering so that what it changes
        // shows this frame, and drawn over the result.
        let overlay_frame = match &mut self.overlay {
            Some(overlay) => {
                let mut time_speed = self.cvars.get(self.settings.time_speed);
                let current = self.cvars.get(self.settings.scene);
                let shown = self.pending_scene.clone().unwrap_or_else(|| current.clone());
                let mut scene_name = shown.clone();
                let mut generate = false;
                let mut screenshot_format =
                    screenshots::Format::parse(&self.cvars.get(self.settings.screenshot_format))
                        .unwrap_or(screenshots::Format::Both);
                let mut panel = Panel {
                    scene: &mut scene_name,
                    loading: self.pending_scene.is_some(),
                    // Switching recreates the swapchain, which with frame
                    // generation is FSR's own: not tried yet.
                    can_switch: generator.is_none(),
                    generated: self.generated.as_ref().map(|generated| {
                        let recipe = &generated.recipe;
                        let landform = match recipe.landform {
                            Landform::Volcanic => "volcanic",
                            _ => "coastal",
                        };
                        format!("Generated ({landform}, seed {})", recipe.seed)
                    }),
                    recipe: &mut self.recipe,
                    generating: self.generation.as_ref().map(Generation::status),
                    generate: &mut generate,
                    speed: &mut self.controls.speed,
                    boost: &mut self.controls.boost,
                    settings: &mut renderer.settings,
                    climate: &mut self.climate,
                    time_speed: &mut time_speed,
                    touring: &mut self.touring,
                    frame_ms: self.frame_ms,
                    timings: device.gpu_timings(),
                    hdr: swapchain.is_hdr(),
                    screenshots: &mut self.screenshots,
                    screenshot_format: &mut screenshot_format,
                };
                let frame = overlay.run(window, &mut panel);
                self.cvars.set(self.settings.time_speed, time_speed);
                self.cvars.set(self.settings.screenshot_format, screenshot_format.name().to_owned());
                // A scene picked from the list; a freshly generated one
                // reloads even if a generated scene is showing.
                if scene_name != shown {
                    self.pending_scene = (scene_name != current).then_some(scene_name);
                }
                if generate && self.generation.is_none() {
                    info!(recipe = ?self.recipe, "generating a terrain");
                    match Generation::start(self.recipe) {
                        Ok(generation) => self.generation = Some(generation),
                        Err(error) => warn!("could not start the terrain generator: {error}"),
                    }
                }
                self.touring &= scene.tour.is_some();
                frame
            }
            None => None,
        };
        renderer.render(device, &view, swapchain.current())?;
        // A screenshot leaves the panel out: this one frame is drawn without
        // it (egui's texture changes still go through).
        let shooting = std::mem::take(&mut self.screenshots.requested);
        if let Some(frame) = &overlay_frame {
            let primitives: &[_] = if shooting { &[] } else { &frame.primitives };
            let (textures, scale) = (&frame.textures, frame.pixels_per_point);
            match generator {
                // With frame generation the panel goes into a layer of its
                // own, which the swapchain blends over every frame it shows
                // instead of interpolating it with the scene.
                Some(generator) => {
                    let layer = generator.ui_layer(device)?;
                    renderer.render_overlay_layer(device, layer, primitives, textures, scale)?;
                }
                None => {
                    let target = swapchain.current();
                    renderer.render_overlay(device, target, primitives, textures, scale)?;
                }
            }
        }
        if let Some(generator) = generator {
            let frame = renderer.generation_frame(&view);
            generator.prepare(device, frame.as_ref())?;
        }

        if shooting {
            let format =
                screenshots::Format::parse(&self.cvars.get(self.settings.screenshot_format))
                    .unwrap_or(screenshots::Format::Both);
            let png = if format.png() {
                let (width, height) = swapchain.size();
                let mut pixels = device.read_texture(swapchain.current())?;
                if swapchain.is_hdr() {
                    hdr10_to_srgb(&mut pixels, renderer.settings.hdr.paper_white);
                }
                Some((width, height, pixels))
            } else {
                None
            };
            // The raw frame: the HDR image the tone mapper read.
            let exr = match renderer.hdr_frame() {
                Some((hdr, to_nits)) if format.exr() => {
                    let desc = device.texture_desc(hdr);
                    let (width, height, texture_format) = (desc.width, desc.height, desc.format);
                    if texture_format == Format::Rgba16Float {
                        Some((width, height, device.read_texture(hdr)?, to_nits))
                    } else {
                        warn!(?texture_format, "the HDR frame is not RGBA16F; no EXR saved");
                        None
                    }
                }
                _ => None,
            };
            self.screenshots.save(screenshots::Captured { png, exr });
        }

        self.frames += 1;
        let last_frame = self.options.frames.is_some_and(|limit| self.frames >= limit)
            || self.options.exit_after.is_some_and(|limit| self.started.elapsed() >= limit);
        if last_frame && let Some(path) = &self.options.screenshot {
            let is_exr = path.extension().is_some_and(|extension| extension == "exr");
            match renderer.hdr_frame() {
                Some((hdr, to_nits)) if is_exr => {
                    let (width, height) = swapchain.size();
                    let pixels = device.read_texture(hdr)?;
                    save_exr(path, width, height, &pixels, to_nits, false)?;
                }
                _ => {
                    let (width, height) = swapchain.size();
                    let mut pixels = device.read_texture(swapchain.current())?;
                    if swapchain.is_hdr() {
                        hdr10_to_srgb(&mut pixels, renderer.settings.hdr.paper_white);
                    }
                    save_png(path, width, height, pixels)?;
                }
            }
            info!("saved {}", path.display());
        }

        device.submit()?;
        if let Some(anti_lag) = anti_lag {
            // Frame generation needs to know where the rendered frame ends.
            anti_lag.mark_end_of_frame();
        }
        let present_started = Instant::now();
        swapchain.present(device)?;
        if self.cvars.get(self.settings.pacing_log) {
            match &mut self.pacing {
                Some(pacing) => pacing.presented(present_started),
                None => {
                    let warmup = self.cvars.get(self.settings.pacing_warmup).max(0.0);
                    if self.started.elapsed().as_secs_f32() >= warmup {
                        info!("measuring presentation pacing");
                        self.pacing = Some(tarn::PacingLog::new(swapchain));
                    }
                }
            }
        }

        if self.last_title_update.elapsed() > Duration::from_millis(500) {
            self.last_title_update = Instant::now();
            let gpu: String = device
                .gpu_timings()
                .iter()
                .filter(|timing| timing.depth == 0)
                .map(|timing| format!("  {} {:.2}", timing.name, timing.milliseconds))
                .collect();
            let generating = generator.as_ref().is_some_and(|generator| generator.active());
            let calendar = &self.climate.calendar;
            window.set_title(&format!(
                "{} | {} day {:.0} {:02}:{:02} | {:.1} fps{} ({:.2} ms) | GPU ms:{gpu}",
                self.cvars.get(self.settings.title),
                calendar.season_name(),
                calendar.day_of_year,
                calendar.hour.floor(),
                (calendar.hour.fract() * 60.0).floor(),
                1000.0 / self.frame_ms.max(0.001),
                if generating { " rendered, twice that shown" } else { "" },
                self.frame_ms,
            ));
        }
        Ok(!last_frame)
    }

    /// Starts generating a terrain from the panel's recipe in the
    /// background. [`poll_generation`](Self::poll_generation) loads it once
    /// it is ready.
    fn start_generation(&mut self) {
        if self.generation.is_some() {
            return;
        }
        // (The panel's "Generate" button does the same inside `frame`.)
        info!(recipe = ?self.recipe, "generating a terrain");
        match Generation::start(self.recipe) {
            Ok(generation) => self.generation = Some(generation),
            Err(error) => warn!("could not start the terrain generator: {error}"),
        }
    }

    /// Switches to the generated terrain once the generator has finished.
    fn poll_generation(&mut self) {
        if !self.generation.as_ref().is_some_and(Generation::finished) {
            return;
        }
        let Some(generation) = self.generation.take() else {
            return;
        };
        match generation.finish() {
            Ok(generated) => {
                self.generated = Some(Arc::new(generated));
                self.pending_scene = Some(String::from("generated"));
            }
            Err(error) => warn!("{error}"),
        }
    }

    /// Loads the scene picked in the panel in place of the current one.
    ///
    /// Everything on the GPU is released and created afresh, by the same
    /// code that starts and stops the viewer: the renderer has no way to
    /// unload a scene, and starting over leaves nothing of the old one
    /// behind. Only the window, the panel's choices, the render settings,
    /// the date, time and weather carry over.
    fn switch_scene(&mut self, event_loop: &ActiveEventLoop) {
        let Some(name) = self.pending_scene.take() else {
            return;
        };
        let Some(graphics) = self.graphics.take() else {
            return;
        };
        if graphics.generator.is_some() {
            warn!("scenes cannot be switched with frame generation on");
            self.graphics = Some(graphics);
            return;
        }
        info!(scene = %name, "switching scene");
        let settings = graphics.renderer.settings;
        // Keep flying the tour, or flying yourself; coming from a scene with
        // no tour, do as `app.tour` says.
        let touring = match graphics.scene.tour {
            Some(_) => self.touring,
            None => self.cvars.get(self.settings.tour),
        };
        let climate = self.climate.clone();
        let window = self.release(graphics);
        self.cvars.set(self.settings.scene, name);
        // The camera option placed the camera in the first scene.
        self.options.camera = None;
        match self.create_graphics(event_loop, Some(window)) {
            Ok(mut graphics) => {
                graphics.renderer.settings = settings;
                let latitude = self.climate.calendar.latitude;
                self.climate = climate;
                self.climate.calendar.latitude = latitude;
                info!(latitude = latitude.to_degrees(), "scene switched");
                // A generated scene starts in free flight: its tour follows
                // the plan of the built-in island of its kind, which may not
                // suit the new land (it is still there in the panel).
                let generated = self.cvars.get(self.settings.scene) == "generated";
                self.touring = touring && graphics.scene.tour.is_some() && !generated;
                self.overlay = self.overlay.as_ref().map(|overlay| overlay.reopened(&graphics.window));
                self.graphics = Some(graphics);
                self.started = Instant::now();
                self.last_frame = Instant::now();
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn shut_down(&mut self) {
        self.screenshots.finish();
        if let Some(graphics) = self.graphics.take() {
            drop(self.release(graphics));
        }
    }

    /// Releases everything on the GPU, in the order it has to go, and
    /// returns the window.
    fn release(&mut self, graphics: Graphics) -> Window {
        let Graphics { renderer, swapchain, generator, anti_lag, mut device, window, .. } =
            graphics;
        // The pacing log holds on to the swapchain until it finishes.
        if let Some(pacing) = self.pacing.take() {
            let generating = generator.as_ref().is_some_and(|generator| generator.active());
            info!(
                frame_generation = generating,
                vsync = swapchain.vsync,
                anti_lag = anti_lag.as_ref().is_some_and(|anti_lag| anti_lag.enabled()),
                "presentation pacing:\n{}",
                pacing.finish()
            );
        }
        for timing in device.gpu_timings() {
            info!(
                "GPU {:indent$}{}: {:.3} ms",
                "",
                timing.name,
                timing.milliseconds,
                indent = timing.depth as usize * 2
            );
        }
        let errors = device.debug_error_count();
        if errors > 0 {
            warn!(errors, "the Direct3D debug layer reported errors");
            self.failure
                .get_or_insert_with(|| format!("{errors} Direct3D debug-layer errors").into());
        }
        // The FSR contexts in the renderer must not be destroyed while the
        // GPU may still be using them.
        if let Err(error) = device.flush() {
            warn!("while shutting down: {error}");
        }
        drop(renderer);
        let destroyed = match generator {
            Some(generator) => {
                info!(
                    rendered = self.frames,
                    generated = generator.generated_frames(),
                    "frame generation"
                );
                generator.destroy(&mut device, swapchain)
            }
            None => swapchain.destroy(&mut device),
        };
        if let Err(error) = destroyed {
            warn!("while shutting down: {error}");
        }
        // Anti-Lag 2 must be released before the device.
        drop(anti_lag);
        drop(device);
        window
    }
}

impl ApplicationHandler for Viewer {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, _cause: StartCause) {
        // Anti-Lag 2 marks where input is read: here, before this round's
        // keyboard and mouse events arrive, since the frame that follows
        // shows them. Once per rendered frame, and not once the loop is
        // ending (perhaps because the device was lost, when the driver
        // would wait for frames that never finish).
        if event_loop.exiting() || self.failure.is_some() {
            return;
        }
        let Some(Graphics { anti_lag: slot @ Some(_), .. }) = &mut self.graphics else {
            return;
        };
        if self.anti_lag_frame == Some(self.frames) {
            return;
        }
        self.anti_lag_frame = Some(self.frames);
        let enabled = self.cvars.get(self.settings.antilag);
        if let Some(Err(error)) = slot.as_mut().map(|anti_lag| anti_lag.update(enabled, 0)) {
            warn!("{error}; running without it");
            *slot = None;
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.graphics.is_some() {
            return;
        }
        match self.create_graphics(event_loop, None) {
            Ok(graphics) => {
                // Automated runs leave the panel out of their screenshots
                // unless asked for it.
                let asked =
                    self.options.cvar_overrides.iter().any(|(name, _)| name == "app.overlay");
                let visible = self.cvars.get(self.settings.overlay)
                    && (self.options.frames.is_none() || asked);
                let mut overlay = Overlay::new(&graphics.window, visible);
                overlay.generator_open = self.cvars.get(self.settings.generator_window);
                self.overlay = Some(overlay);
                self.graphics = Some(graphics);
                self.started = Instant::now();
                self.last_frame = Instant::now();
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // The panel gets first look at input; what it uses, the camera
        // does not see.
        if let (Some(overlay), Some(graphics)) = (&mut self.overlay, &self.graphics)
            && overlay.on_event(&graphics.window, &event)
            && !matches!(event, WindowEvent::RedrawRequested | WindowEvent::CloseRequested)
        {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(key) = event.physical_key else {
                    return;
                };
                let pressed = event.state == ElementState::Pressed;
                self.controls.key(key, pressed);
                if !pressed {
                    return;
                }
                if key == KeyCode::Escape {
                    return event_loop.exit();
                }
                let Some(graphics) = &mut self.graphics else {
                    return;
                };
                let settings = &mut graphics.renderer.settings;
                match key {
                    KeyCode::Tab => {
                        if let Some(overlay) = &mut self.overlay {
                            overlay.visible = !overlay.visible;
                        }
                    }
                    KeyCode::F1 => settings.debug_view = DebugView::None,
                    KeyCode::F2 => settings.debug_view = DebugView::Albedo,
                    KeyCode::F3 => settings.debug_view = DebugView::Normals,
                    KeyCode::F4 => settings.debug_view = DebugView::Roughness,
                    KeyCode::F5 => settings.debug_view = DebugView::Depth,
                    KeyCode::F6 => settings.debug_view = DebugView::Motion,
                    KeyCode::F7 => settings.debug_view = DebugView::SunVisibility,
                    KeyCode::F8 => settings.debug_view = DebugView::IndirectDiffuse,
                    KeyCode::F9 => settings.debug_view = DebugView::IndirectSpecular,
                    KeyCode::F12 if !event.repeat => self.screenshots.request(),
                    KeyCode::KeyP => {
                        settings.lighting = match settings.lighting {
                            LightingMode::Hybrid => LightingMode::PathTraced,
                            LightingMode::PathTraced => LightingMode::Reference,
                            LightingMode::Reference => LightingMode::Hybrid,
                        }
                    }
                    KeyCode::KeyN => settings.denoise = !settings.denoise,
                    KeyCode::KeyT => self.touring = !self.touring && graphics.scene.tour.is_some(),
                    KeyCode::KeyG => match &mut graphics.generator {
                        Some(generator) => {
                            generator.enabled = !generator.enabled;
                            info!(enabled = generator.enabled, "frame generation");
                        }
                        None => info!(concat!(
                            "frame generation needs its own swapchain: start with ",
                            "--set r.frame_generation=true"
                        )),
                    },
                    // With automatic exposure on, the keys bias the meter;
                    // otherwise they set the exposure directly.
                    KeyCode::BracketLeft => {
                        settings.exposure_ev += 0.25;
                        settings.auto_exposure.compensation -= 0.25;
                    }
                    KeyCode::BracketRight => {
                        settings.exposure_ev -= 0.25;
                        settings.auto_exposure.compensation += 0.25;
                    }
                    KeyCode::KeyX => {
                        settings.auto_exposure.enabled = !settings.auto_exposure.enabled;
                    }
                    KeyCode::KeyK => self.climate.calendar.advance(-1.0),
                    KeyCode::KeyL => self.climate.calendar.advance(1.0),
                    KeyCode::KeyM => {
                        self.climate.calendar.advance(24.0 * 30.5);
                        info!(
                            day = self.climate.calendar.day_of_year,
                            "{}",
                            self.climate.calendar.season_name()
                        );
                    }
                    KeyCode::KeyR => {
                        // A stone, thrown into the water ten meters ahead.
                        let ahead = self.camera.position + self.camera.forward() * 10.0;
                        graphics.renderer.drop_into_water(ahead, 0.4, 0.1);
                    }
                    KeyCode::KeyJ => {
                        let presets = &Weather::PRESETS;
                        let current = presets
                            .iter()
                            .position(|(_, weather)| *weather == self.climate.weather)
                            .unwrap_or(0);
                        let (name, next) = presets[(current + 1) % presets.len()];
                        // Over a few seconds, as real weather would (only faster).
                        self.climate.set_weather(next, 6.0);
                        info!("weather: {name}");
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.controls.mouse_button(button, state == ElementState::Pressed);
            }
            WindowEvent::Focused(false) => self.controls.release_all(),
            WindowEvent::RedrawRequested => {
                tarn::profile::frame_mark();
                if let Some((scene, _)) =
                    self.options.switch_to.iter().find(|(_, at)| *at == self.frames)
                {
                    // Switching to a generated scene before there is one
                    // generates it, from the `gen.*` recipe.
                    if scene == "generated" && self.generated.is_none() {
                        self.start_generation();
                    } else {
                        self.pending_scene = Some(scene.clone());
                    }
                }
                self.poll_generation();
                // A scene picked last frame is loaded after this one, which
                // shows the panel saying so.
                let switching = self.pending_scene.is_some();
                match self.frame() {
                    Ok(true) if switching => self.switch_scene(event_loop),
                    Ok(true) => {}
                    Ok(false) => event_loop.exit(),
                    Err(error) => {
                        self.failure = Some(error);
                        event_loop.exit();
                    }
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.controls.mouse_motion(delta.0 as f32, delta.1 as f32);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        if let Some(graphics) = &self.graphics {
            graphics.window.request_redraw();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.shut_down();
    }
}

/// Finds the `shaders` directory: `TARN_SHADER_DIR` if set, otherwise the
/// nearest `shaders` folder at or above the executable (which finds the
/// repository's copy during development, so edits hot-reload).
fn find_shader_dir(executable_dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    if let Some(dir) = std::env::var_os("TARN_SHADER_DIR") {
        return Ok(dir.into());
    }
    let mut dir = Some(executable_dir);
    while let Some(current) = dir {
        let candidate = current.join("shaders");
        if candidate.join("core").join("frame.hlsl").is_file() {
            return Ok(candidate);
        }
        dir = current.parent();
    }
    Err("could not find the `shaders` directory; set TARN_SHADER_DIR".into())
}

/// Finds the `assets` directory: `TARN_ASSET_DIR` if set, otherwise the
/// nearest `assets` folder at or above the executable.
fn find_asset_dir(executable_dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    if let Some(dir) = std::env::var_os("TARN_ASSET_DIR") {
        return Ok(dir.into());
    }
    let mut dir = Some(executable_dir);
    while let Some(current) = dir {
        let candidate = current.join("assets");
        if candidate.join("manifest.txt").is_file() {
            return Ok(candidate);
        }
        dir = current.parent();
    }
    Err("could not find the `assets` directory; set TARN_ASSET_DIR".into())
}

/// Sets the cvars a quality preset covers to its values.
fn apply_preset(cvars: &mut CVars, settings: &Settings, preset: Preset) {
    let values = RenderSettings::default().with_preset(preset);
    let lighting = match values.lighting {
        LightingMode::Hybrid => "hybrid",
        LightingMode::PathTraced => "pathtraced",
        LightingMode::Reference => "reference",
    };
    cvars.set(settings.lighting, lighting.to_string());
    if let Upscaling::Fsr(quality) = values.upscaling {
        let name = match quality {
            UpscaleQuality::NativeAa => "native",
            UpscaleQuality::Quality => "quality",
            UpscaleQuality::Balanced => "balanced",
            UpscaleQuality::Performance => "performance",
            UpscaleQuality::UltraPerformance => "ultra",
        };
        cvars.set(settings.upscaling, name.to_string());
    }
    cvars.set(settings.path_bounces, values.path_bounces as i32);
    cvars.set(settings.fog_steps, values.fog_steps as i32);
    cvars.set(settings.fog_shadows, values.fog_shadows);
    cvars.set(settings.grass, values.grass);
    cvars.set(settings.checkerboard, values.checkerboard);
}

fn debug_view_from_index(index: i32) -> DebugView {
    match index {
        1 => DebugView::Albedo,
        2 => DebugView::Normals,
        3 => DebugView::Roughness,
        4 => DebugView::Depth,
        5 => DebugView::Motion,
        6 => DebugView::SunVisibility,
        7 => DebugView::IndirectDiffuse,
        8 => DebugView::IndirectSpecular,
        _ => DebugView::None,
    }
}

/// Saves half-float RGBA `pixels` as a 32-bit float EXR, color scaled to
/// nits by `to_nits`. The renderer keeps its own data in alpha; `opaque`
/// writes 1 there instead, as image editors expect of a picture.
fn save_exr(
    path: &Path,
    width: u32,
    height: u32,
    pixels: &[u8],
    to_nits: f32,
    opaque: bool,
) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let values: Vec<f32> = pixels
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            let value = half_to_f32(u16::from_le_bytes(*bytes));
            // Color is scaled to nits; alpha stays as it is unless opaque.
            match index % 4 {
                3 if opaque => 1.0,
                3 => value,
                _ => value * to_nits,
            }
        })
        .collect();
    let image = image::Rgba32FImage::from_raw(width, height, values)
        .ok_or("the frame's pixel data does not match its size")?;
    image.save(path)?;
    Ok(())
}

/// Converts an IEEE half-precision float to single precision.
fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 if mantissa == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + mantissa / 1024.0) * 2f32.powi(exponent - 15),
    }
}

/// Converts HDR10 pixels (Rec. 2020, PQ, 10 bits per channel) in place to
/// 8-bit sRGB, with `paper_white` nits as white, for a screenshot.
fn hdr10_to_srgb(pixels: &mut [u8], paper_white: f32) {
    // Inverse of the PQ curve (SMPTE ST 2084), to nits.
    let pq_decode = |code: u32| {
        let (m1, m2) = (0.159_301_76_f32, 78.843_75_f32);
        let (c1, c2, c3) = (0.835_937_5_f32, 18.851_562_f32, 18.687_5_f32);
        let e = (code as f32 / 1023.0).powf(1.0 / m2);
        let y = ((e - c1).max(0.0) / (c2 - c3 * e)).powf(1.0 / m1);
        y * 10000.0
    };
    // Rec. 2020 to Rec. 709 (the inverse of BT.2087's matrix).
    const REC709: [[f32; 3]; 3] = [
        [1.660_491, -0.587_641, -0.072_850],
        [-0.124_551, 1.132_9, -0.008_349],
        [-0.018_151, -0.100_579, 1.118_73],
    ];
    let srgb = |linear: f32| {
        let c = linear.clamp(0.0, 1.0);
        let encoded = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (encoded * 255.0 + 0.5) as u8
    };
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let packed = u32::from_le_bytes(*pixel);
        let rec2020 = [0, 10, 20].map(|shift| pq_decode((packed >> shift) & 1023) / paper_white);
        let rgb = REC709.map(|row| row.iter().zip(rec2020).map(|(m, c)| m * c).sum::<f32>());
        *pixel = [srgb(rgb[0]), srgb(rgb[1]), srgb(rgb[2]), 255];
    }
}

fn save_png(path: &Path, width: u32, height: u32, pixels: Vec<u8>) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or("the frame's pixel data does not match its size")?;
    image.save(path)?;
    Ok(())
}

fn main() -> ExitCode {
    tarn::log::init(Level::Info);
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = Options::parse(&args)?;
    if options.help {
        print!("{}", options::HELP);
        return Ok(());
    }

    tarn::profile::start();
    info!(
        version = env!("CARGO_PKG_VERSION"),
        profiling = tarn::profile::enabled(),
        "Tarn viewer starting"
    );

    let mut cvars = CVars::new();
    let settings = Settings::register(&mut cvars);
    for (name, value) in &options.cvar_overrides {
        cvars.set_from_str(name, value)?;
    }
    // A preset sets several cvars at once; anything set explicitly wins.
    let preset_name = cvars.get(settings.preset);
    if !preset_name.is_empty() {
        let preset = Preset::from_name(&preset_name)
            .ok_or_else(|| format!("r.preset: unknown '{preset_name}'"))?;
        apply_preset(&mut cvars, &settings, preset);
        for (name, value) in &options.cvar_overrides {
            cvars.set_from_str(name, value)?;
        }
    }

    if options.list_cvars {
        for cvar in cvars.iter() {
            println!("{:<24} = {:<16} {}", cvar.name(), cvar.value().to_string(), cvar.help());
        }
        return Ok(());
    }

    let mut controls = Controls::default();
    controls.speed = cvars.get(settings.camera_speed);
    controls.boost = cvars.get(settings.camera_boost);
    let recipe = settings.recipe.recipe(&cvars);
    let screenshots = Screenshots::new(&cvars.get(settings.screenshot_folder));
    let event_loop = EventLoop::new()?;
    let mut viewer = Viewer {
        cvars,
        settings,
        options,
        graphics: None,
        controls,
        camera: Camera::default(),
        climate: Climate::new(Calendar::default()),
        touring: false,
        overlay: None,
        pending_scene: None,
        recipe,
        generation: None,
        generated: None,
        started: Instant::now(),
        last_frame: Instant::now(),
        frames: 0,
        frame_ms: 16.0,
        last_title_update: Instant::now(),
        anti_lag_frame: None,
        pacing: None,
        screenshots,
        failure: None,
    };
    event_loop.run_app(&mut viewer)?;
    viewer.shut_down();

    match viewer.failure {
        Some(error) => Err(error),
        None => {
            info!(frames = viewer.frames, "Tarn viewer closed");
            Ok(())
        }
    }
}
