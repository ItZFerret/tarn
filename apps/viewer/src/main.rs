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
mod options;
mod scenes;
mod tour;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use tarn::log::Level;
use tarn::prelude::*;
use tracing::{error, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use controls::Controls;
use options::Options;
use scenes::Scene;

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
    reference_bounces: CVar<i32>,
    path_bounces: CVar<i32>,
    debug_view: CVar<i32>,
    upscaling: CVar<String>,
    frame_generation: CVar<bool>,
    sharpness: CVar<f32>,
    exposure: CVar<f32>,
    auto_exposure: CVar<bool>,
    sun_elevation: CVar<f32>,
    sun_azimuth: CVar<f32>,
    haze: CVar<f32>,
    cloud_coverage: CVar<f32>,
    ocean: CVar<bool>,
    ocean_level: CVar<f32>,
    ocean_wind: CVar<f32>,
    ocean_wind_direction: CVar<f32>,
    ocean_choppiness: CVar<f32>,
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
                "What to show: island (the demo landscape) or test (material test scene)",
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
            path_bounces: cvars.register(
                "r.pathtraced.bounces",
                3,
                "Surfaces a path visits after the one on screen in the pathtraced integrator",
            ),
            reference_bounces: cvars.register(
                "r.reference.bounces",
                8,
                "Longest path the reference path tracer follows",
            ),
            debug_view: cvars.register(
                "r.debug_view",
                0,
                "Debug view: 0 off, 1 albedo, 2 normals, 3 roughness, 4 depth, 5 motion,                  6 sun visibility, 7 indirect diffuse, 8 indirect specular",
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
            sun_elevation: cvars.register(
                "sun.elevation",
                38.0,
                "Angle of the sun above the horizon in degrees",
            ),
            sun_azimuth: cvars.register(
                "sun.azimuth",
                135.0,
                "Compass direction of the sun in degrees (0 = north, 90 = east)",
            ),
            haze: cvars.register("sky.haze", 1.5, "Haze density (1 = very clear day)"),
            cloud_coverage: cvars.register(
                "clouds.coverage",
                0.42,
                "Fraction of the sky covered by clouds (0 = none)",
            ),
            ocean: cvars.register("ocean.enabled", false, "Fill the world with sea"),
            ocean_level: cvars.register("ocean.level", 0.0, "Height of calm water in meters"),
            ocean_wind: cvars.register(
                "ocean.wind",
                9.0,
                "Wind speed over the sea in meters per second",
            ),
            ocean_wind_direction: cvars.register(
                "ocean.wind_direction",
                60.0,
                "Compass direction the wind blows toward in degrees",
            ),
            ocean_choppiness: cvars.register(
                "ocean.choppiness",
                1.0,
                "How sharply wave crests peak (0 = rounded)",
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
    /// Whether the camera is on the scene's guided flight.
    touring: bool,
    started: Instant,
    last_frame: Instant,
    frames: u64,
    /// Smoothed frame time in milliseconds, for the title bar.
    frame_ms: f32,
    last_title_update: Instant,
    /// The first error raised inside an event callback, reported after the
    /// loop ends (event callbacks cannot return errors themselves).
    failure: Option<Box<dyn Error>>,
}

impl Viewer {
    fn create_graphics(
        &mut self,
        event_loop: &ActiveEventLoop,
    ) -> Result<Graphics, Box<dyn Error>> {
        tarn::profile_scope!("create_graphics");
        let width = self.cvars.get(self.settings.width).max(1);
        let height = self.cvars.get(self.settings.height).max(1);
        let attributes = Window::default_attributes()
            .with_title(self.cvars.get(self.settings.title))
            .with_inner_size(LogicalSize::new(width, height));
        let window = event_loop.create_window(attributes)?;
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
        renderer.settings.debug_view =
            debug_view_from_index(self.cvars.get(self.settings.debug_view));
        renderer.settings.exposure_ev = self.cvars.get(self.settings.exposure);
        renderer.settings.auto_exposure.enabled = self.cvars.get(self.settings.auto_exposure);
        renderer.environment.sun.elevation =
            self.cvars.get(self.settings.sun_elevation).to_radians();
        renderer.environment.sun.azimuth = self.cvars.get(self.settings.sun_azimuth).to_radians();
        renderer.environment.atmosphere.haze_density = self.cvars.get(self.settings.haze);
        renderer.environment.clouds.coverage = self.cvars.get(self.settings.cloud_coverage);
        let ocean = &mut renderer.environment.ocean;
        ocean.enabled = self.cvars.get(self.settings.ocean);
        ocean.sea_level = self.cvars.get(self.settings.ocean_level);
        ocean.wind_speed = self.cvars.get(self.settings.ocean_wind);
        ocean.wind_direction = self.cvars.get(self.settings.ocean_wind_direction).to_radians();
        ocean.choppiness = self.cvars.get(self.settings.ocean_choppiness);
        let scene = match self.cvars.get(self.settings.scene).as_str() {
            "test" => Scene::test_scene(&mut device, &mut renderer)?,
            "island" => {
                // The island sits in the sea unless told otherwise.
                if !self.options.cvar_overrides.iter().any(|(name, _)| name == "ocean.enabled") {
                    renderer.environment.ocean.enabled = true;
                }
                Scene::island(&mut device, &mut renderer, &find_asset_dir(&executable_dir)?)?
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
        info!(width, height, "viewer ready");
        Ok(Graphics { renderer, swapchain, generator, device, scene, window })
    }

    fn frame(&mut self) -> Result<bool, Box<dyn Error>> {
        tarn::profile_scope!("frame");
        let Some(graphics) = &mut self.graphics else {
            return Ok(true);
        };
        let Graphics { renderer, swapchain, generator, device, scene, window } = graphics;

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
                let (camera, sun_elevation) =
                    tour.sample(time + self.cvars.get(self.settings.tour_start));
                self.camera = camera;
                renderer.environment.sun.elevation = sun_elevation;
            }
            _ => {
                self.controls.update_camera(&mut self.camera, delta);
                // Back to the time of day that was asked for.
                renderer.environment.sun.elevation =
                    self.cvars.get(self.settings.sun_elevation).to_radians();
            }
        }
        if self.cvars.get(self.settings.animate) {
            scene.update(renderer, time);
        }
        let view = View { camera: self.camera, time, delta_time: delta };
        renderer.render(device, &view, swapchain.current())?;
        if let Some(generator) = generator {
            let frame = renderer.generation_frame(&view);
            generator.prepare(device, frame.as_ref())?;
        }

        self.frames += 1;
        let last_frame = self.options.frames.is_some_and(|limit| self.frames >= limit)
            || self.options.exit_after.is_some_and(|limit| self.started.elapsed() >= limit);
        if last_frame && let Some(path) = &self.options.screenshot {
            let (width, height) = swapchain.size();
            let pixels = device.read_texture(swapchain.current())?;
            save_png(path, width, height, pixels)?;
            info!("saved {}", path.display());
        }

        device.submit()?;
        swapchain.present(device)?;

        if self.last_title_update.elapsed() > Duration::from_millis(500) {
            self.last_title_update = Instant::now();
            let gpu: String = device
                .gpu_timings()
                .iter()
                .filter(|timing| timing.depth == 0)
                .map(|timing| format!("  {} {:.2}", timing.name, timing.milliseconds))
                .collect();
            let generating = generator.as_ref().is_some_and(|generator| generator.active());
            window.set_title(&format!(
                "{} | {:.1} fps{} ({:.2} ms) | GPU ms:{gpu}",
                self.cvars.get(self.settings.title),
                1000.0 / self.frame_ms.max(0.001),
                if generating { " rendered, twice that shown" } else { "" },
                self.frame_ms,
            ));
        }
        Ok(!last_frame)
    }

    fn shut_down(&mut self) {
        let Some(graphics) = self.graphics.take() else {
            return;
        };
        let Graphics { renderer, swapchain, generator, mut device, window, .. } = graphics;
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
        drop(device);
        drop(window);
    }
}

impl ApplicationHandler for Viewer {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.graphics.is_some() {
            return;
        }
        match self.create_graphics(event_loop) {
            Ok(graphics) => {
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
                    KeyCode::F1 => settings.debug_view = DebugView::None,
                    KeyCode::F2 => settings.debug_view = DebugView::Albedo,
                    KeyCode::F3 => settings.debug_view = DebugView::Normals,
                    KeyCode::F4 => settings.debug_view = DebugView::Roughness,
                    KeyCode::F5 => settings.debug_view = DebugView::Depth,
                    KeyCode::F6 => settings.debug_view = DebugView::Motion,
                    KeyCode::F7 => settings.debug_view = DebugView::SunVisibility,
                    KeyCode::F8 => settings.debug_view = DebugView::IndirectDiffuse,
                    KeyCode::F9 => settings.debug_view = DebugView::IndirectSpecular,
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
                        None => info!(
                            "frame generation needs its own swapchain: start with                              --set r.frame_generation=true"
                        ),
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
                    _ => {}
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.controls.mouse_button(button, state == ElementState::Pressed);
            }
            WindowEvent::Focused(false) => self.controls.release_all(),
            WindowEvent::RedrawRequested => {
                tarn::profile::frame_mark();
                match self.frame() {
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

    if options.list_cvars {
        for cvar in cvars.iter() {
            println!("{:<24} = {:<16} {}", cvar.name(), cvar.value().to_string(), cvar.help());
        }
        return Ok(());
    }

    let event_loop = EventLoop::new()?;
    let mut viewer = Viewer {
        cvars,
        settings,
        options,
        graphics: None,
        controls: Controls::default(),
        camera: Camera::default(),
        touring: false,
        started: Instant::now(),
        last_frame: Instant::now(),
        frames: 0,
        frame_ms: 16.0,
        last_title_update: Instant::now(),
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
