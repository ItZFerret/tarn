//! The overlay panel (Tab shows and hides it): the scene, frame timings, the
//! camera's speed, the time of day, season, weather and wind, the main
//! render settings and screenshots; and the terrain generator's window. Laid out with egui
//! and drawn by the renderer over the frame ([`Renderer::render_overlay`]).

use tarn::egui::{self, ClippedPrimitive, TexturesDelta};
use tarn::prelude::*;
use tarn::terrain::Landform;
use tarn::{Climate, GpuTiming, Weather};
use winit::event::WindowEvent;
use winit::window::Window;

use crate::generator::Recipe;
use crate::screenshots::{self, Screenshots};

/// The scenes the panel offers: `app.scene` names and how the list shows
/// them.
pub(crate) const SCENES: [(&str, &str); 3] =
    [("island", "Island"), ("volcanic", "Volcanic island"), ("test", "Test scene")];

/// What the panel shows and changes this frame.
pub(crate) struct Panel<'a> {
    /// The scene shown, or about to be loaded (an `app.scene` name).
    pub(crate) scene: &'a mut String,
    /// Whether `scene` is being switched to.
    pub(crate) loading: bool,
    /// Whether the scene can be switched (not with frame generation).
    pub(crate) can_switch: bool,
    /// How the list names the last generated scene, if there is one.
    pub(crate) generated: Option<String>,
    /// The terrain generator's recipe.
    pub(crate) recipe: &'a mut Recipe,
    /// What the generator is doing, while it runs.
    pub(crate) generating: Option<String>,
    /// Set when "Generate" is pressed.
    pub(crate) generate: &'a mut bool,
    /// Flying speed in meters per second, and how many times faster Shift
    /// flies.
    pub(crate) speed: &'a mut f32,
    pub(crate) boost: &'a mut f32,
    pub(crate) settings: &'a mut RenderSettings,
    pub(crate) climate: &'a mut Climate,
    /// Hours of the day that pass per second.
    pub(crate) time_speed: &'a mut f32,
    /// Whether the camera follows the guided flight.
    pub(crate) touring: &'a mut bool,
    /// Smoothed frame time in milliseconds.
    pub(crate) frame_ms: f32,
    pub(crate) timings: &'a [GpuTiming],
    /// Whether the output is HDR10.
    pub(crate) hdr: bool,
    /// Where screenshots go; the panel's button asks for one.
    pub(crate) screenshots: &'a mut Screenshots,
    /// What a screenshot saves.
    pub(crate) screenshot_format: &'a mut screenshots::Format,
}

/// What egui produced for one frame, ready for [`Renderer::render_overlay`].
pub(crate) struct OverlayFrame {
    pub(crate) primitives: Vec<ClippedPrimitive>,
    pub(crate) textures: TexturesDelta,
    pub(crate) pixels_per_point: f32,
}

impl Drop for OverlayFrame {
    /// egui insists (in debug builds) that texture changes are marked as
    /// handled before they are dropped; by now the renderer has applied
    /// them, or the frame they belonged to was abandoned.
    fn drop(&mut self) {
        self.textures.clear();
    }
}

/// The panel's egui state.
pub(crate) struct Overlay {
    context: egui::Context,
    state: egui_winit::State,
    /// Whether the panel is on screen.
    pub(crate) visible: bool,
    /// The weather last picked from the list (an index into
    /// [`Weather::PRESETS`]).
    weather: usize,
    /// Whether the terrain generator's window is open.
    pub(crate) generator_open: bool,
}

impl Overlay {
    pub(crate) fn new(window: &Window, visible: bool) -> Self {
        let context = egui::Context::default();
        context.set_visuals(egui::Visuals::dark());
        let state = egui_winit::State::new(
            context.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        Self { context, state, visible, weather: 0, generator_open: false }
    }

    /// A new panel for `window` that keeps this one's choices. The renderer
    /// that drew this one is gone after a scene switch, and with it egui's
    /// font atlas, which egui sends only to a new context.
    pub(crate) fn reopened(&self, window: &Window) -> Self {
        Self {
            weather: self.weather,
            generator_open: self.generator_open,
            ..Self::new(window, self.visible)
        }
    }

    /// Passes a window event to the panel, and returns whether the panel
    /// used it (so the camera should not).
    pub(crate) fn on_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.visible && self.state.on_window_event(window, event).consumed
    }

    /// Lays out the panel for this frame, applying whatever the user changed
    /// to `panel`. `None` while the panel is hidden.
    pub(crate) fn run(&mut self, window: &Window, panel: &mut Panel<'_>) -> Option<OverlayFrame> {
        if !self.visible {
            return None;
        }
        let input = self.state.take_egui_input(window);
        let weather = &mut self.weather;
        let generator_open = &mut self.generator_open;
        let output = self.context.run_pass(input, |context| {
            egui::Window::new("Tarn")
                .default_pos([12.0, 12.0])
                .default_width(280.0)
                .resizable(false)
                .show(context, |ui| contents(ui, panel, weather, generator_open));
            egui::Window::new("Terrain generator")
                .open(generator_open)
                .default_pos([320.0, 12.0])
                .default_width(300.0)
                .resizable(false)
                .show(context, |ui| generator(ui, panel));
        });
        self.state.handle_platform_output(window, output.platform_output);
        let primitives = self.context.tessellate(output.shapes, output.pixels_per_point);
        Some(OverlayFrame {
            primitives,
            textures: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
        })
    }
}

fn contents(
    ui: &mut egui::Ui,
    panel: &mut Panel<'_>,
    weather: &mut usize,
    generator_open: &mut bool,
) {
    ui.label(format!(
        "{:.1} fps ({:.2} ms){}",
        1000.0 / panel.frame_ms.max(0.001),
        panel.frame_ms,
        if panel.hdr { ", HDR10" } else { "" }
    ));
    let mut scenes: Vec<(&str, String)> =
        SCENES.iter().map(|&(name, label)| (name, label.to_owned())).collect();
    if let Some(label) = &panel.generated {
        scenes.push(("generated", label.clone()));
    }
    let label = |name: &str| {
        scenes.iter().find(|(scene, _)| *scene == name).map_or(name.to_owned(), |(_, label)| {
            label.clone()
        })
    };
    ui.horizontal(|ui| {
        if !panel.can_switch {
            ui.disable();
        }
        egui::ComboBox::from_label("scene").selected_text(label(panel.scene)).show_ui(ui, |ui| {
            for (name, text) in &scenes {
                if ui.selectable_label(panel.scene == name, text).clicked() {
                    *panel.scene = (*name).to_owned();
                }
            }
        });
        if panel.loading {
            ui.label("Loading…");
        }
    });
    ui.horizontal(|ui| {
        if ui.button("Terrain generator…").clicked() {
            *generator_open = !*generator_open;
        }
        if ui.button("Screenshot (F12)").clicked() {
            panel.screenshots.request();
        }
        if panel.screenshots.busy() {
            ui.spinner();
        }
    });
    egui::CollapsingHeader::new("GPU time (ms)").show(ui, |ui| {
        egui::Grid::new("timings").num_columns(2).striped(true).show(ui, |ui| {
            for timing in panel.timings.iter().filter(|timing| timing.depth == 0) {
                ui.label(timing.name);
                ui.label(format!("{:.2}", timing.milliseconds));
                ui.end_row();
            }
        });
    });

    egui::CollapsingHeader::new("Screenshots").show(ui, |ui| screenshot_settings(ui, panel));

    egui::CollapsingHeader::new("Camera").show(ui, |ui| {
        ui.add(
            egui::Slider::new(panel.speed, 0.5..=300.0)
                .logarithmic(true)
                .text("speed (m/s)"),
        );
        ui.add(egui::Slider::new(panel.boost, 1.0..=100.0).logarithmic(true).text("× with Shift"));
        ui.weak(format!(
            "With Shift: {:.0} m/s ({:.0} km/h)",
            *panel.speed * *panel.boost,
            *panel.speed * *panel.boost * 3.6
        ));
    });

    egui::CollapsingHeader::new("Time and weather").default_open(true).show(ui, |ui| {
        let calendar = &mut panel.climate.calendar;
        ui.add(egui::Slider::new(&mut calendar.hour, 0.0..=23.99).text("hour"));
        let season = format!("day ({})", calendar.season_name());
        ui.add(egui::Slider::new(&mut calendar.day_of_year, 0.0..=365.0).text(season));
        ui.add(egui::Slider::new(panel.time_speed, 0.0..=1.0).text("hours per second"));
        ui.checkbox(panel.touring, "Guided flight");
        let before = *weather;
        egui::ComboBox::from_label("weather").selected_text(Weather::PRESETS[*weather].0).show_ui(
            ui,
            |ui| {
                for (index, (name, _)) in Weather::PRESETS.iter().enumerate() {
                    ui.selectable_value(weather, index, *name);
                }
            },
        );
        if *weather != before {
            // Over a few seconds, as real weather would (only faster).
            panel.climate.set_weather(Weather::PRESETS[*weather].1, 6.0);
        }
        wind(ui, panel.climate);
    });

    egui::CollapsingHeader::new("Rendering").default_open(true).show(ui, |ui| {
        let settings = &mut *panel.settings;
        ui.horizontal(|ui| {
            for preset in Preset::ALL {
                if ui.button(preset.name()).clicked() {
                    *settings = settings.with_preset(preset);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.radio_value(&mut settings.lighting, LightingMode::Hybrid, "hybrid");
            ui.radio_value(&mut settings.lighting, LightingMode::PathTraced, "path traced");
            ui.radio_value(&mut settings.lighting, LightingMode::Reference, "reference");
        });
        let upscaling = match settings.upscaling {
            Upscaling::Off => "off",
            Upscaling::Fsr(UpscaleQuality::NativeAa) => "FSR native AA",
            Upscaling::Fsr(UpscaleQuality::Quality) => "FSR quality",
            Upscaling::Fsr(UpscaleQuality::Balanced) => "FSR balanced",
            Upscaling::Fsr(UpscaleQuality::Performance) => "FSR performance",
            Upscaling::Fsr(UpscaleQuality::UltraPerformance) => "FSR ultra performance",
        };
        egui::ComboBox::from_label("upscaling").selected_text(upscaling).show_ui(ui, |ui| {
            let choices = [
                (Upscaling::Off, "off"),
                (Upscaling::Fsr(UpscaleQuality::NativeAa), "FSR native AA"),
                (Upscaling::Fsr(UpscaleQuality::Quality), "FSR quality"),
                (Upscaling::Fsr(UpscaleQuality::Balanced), "FSR balanced"),
                (Upscaling::Fsr(UpscaleQuality::Performance), "FSR performance"),
            ];
            for (choice, name) in choices {
                ui.selectable_value(&mut settings.upscaling, choice, name);
            }
        });
        ui.checkbox(&mut settings.denoise, "Denoise");
        ui.checkbox(&mut settings.ray_regeneration, "FSR Ray Regeneration");
        ui.checkbox(&mut settings.compare, "Compare with reference (split screen)");
        ui.checkbox(&mut settings.checkerboard, "Checkerboard tracing");
        #[cfg(feature = "radiance-cache")]
        ui.checkbox(&mut settings.radiance_cache, "FSR Radiance Caching");
        ui.checkbox(&mut settings.grass, "Grass");
        ui.checkbox(&mut settings.precipitation, "Rain and snow");
        ui.checkbox(&mut settings.fog_shadows, "Light shafts in fog");
        ui.add(egui::Slider::new(&mut settings.fog_steps, 0..=32).text("fog samples"));
        ui.add(egui::Slider::new(&mut settings.motion_blur, 0.0..=1.0).text("motion blur"));
        ui.add(
            egui::Slider::new(&mut settings.auto_exposure.compensation, -3.0..=3.0)
                .text("exposure (stops)"),
        );
        ui.add(egui::Slider::new(&mut settings.bloom, 0.0..=0.2).text("bloom"));
        let mut focus = settings.depth_of_field.is_some();
        ui.checkbox(&mut focus, "Depth of field");
        match (focus, &mut settings.depth_of_field) {
            (true, Some(lens)) => {
                ui.add(
                    egui::Slider::new(&mut lens.focus_distance, 0.0..=200.0)
                        .text("focus (m, 0 = auto)"),
                );
                ui.add(egui::Slider::new(&mut lens.f_number, 1.0..=22.0).text("f-number"));
            }
            (true, None) => settings.depth_of_field = Some(DepthOfField::default()),
            (false, _) => settings.depth_of_field = None,
        }
    });
    ui.weak("Tab hides this panel");
}

/// The wind: the weather's, or set by hand.
fn screenshot_settings(ui: &mut egui::Ui, panel: &mut Panel<'_>) {
    let format = &mut *panel.screenshot_format;
    egui::ComboBox::from_label("saves").selected_text(format.label()).show_ui(ui, |ui| {
        for choice in screenshots::Format::ALL {
            ui.selectable_value(format, choice, choice.label());
        }
    });
    if format.exr() {
        ui.weak("Raw: linear HDR in nits, before bloom and tone mapping (motion blur and depth of field included).");
    }
    ui.weak(format!("Into {}", panel.screenshots.folder().display()));
    if ui.button("Open folder").clicked() {
        panel.screenshots.open_folder();
    }
    if let Some(status) = &panel.screenshots.status {
        ui.label(status);
    }
}

fn wind(ui: &mut egui::Ui, climate: &mut Climate) {
    let mut by_hand = climate.wind_override.is_some();
    ui.checkbox(&mut by_hand, "Set the wind by hand");
    match (by_hand, &mut climate.wind_override) {
        (true, Some((speed, direction))) => {
            ui.add(egui::Slider::new(speed, 0.0..=30.0).text("wind (m/s)"));
            let mut degrees = direction.to_degrees().rem_euclid(360.0);
            let before = degrees;
            let label = format!("blowing toward {}", compass(degrees));
            ui.add(egui::Slider::new(&mut degrees, 0.0..=359.0).suffix("°").text(label));
            if degrees != before {
                *direction = degrees.to_radians();
            }
        }
        (true, None) => climate.wind_override = Some(climate.wind()),
        (false, _) => {
            climate.wind_override = None;
            let (speed, direction) = climate.wind();
            ui.weak(format!(
                "Wind from the weather: {speed:.0} m/s toward {}",
                compass(direction.to_degrees())
            ));
        }
    }
}

/// The compass point nearest a bearing in degrees.
fn compass(degrees: f32) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    POINTS[((degrees.rem_euclid(360.0) / 45.0).round() as usize) % 8]
}

/// The terrain generator's window.
fn generator(ui: &mut egui::Ui, panel: &mut Panel<'_>) {
    let recipe = &mut *panel.recipe;
    ui.horizontal(|ui| {
        let before = recipe.landform;
        ui.radio_value(&mut recipe.landform, Landform::Coastal, "coastal");
        ui.radio_value(&mut recipe.landform, Landform::Volcanic, "volcanic");
        if recipe.landform != before {
            *recipe = Recipe::usual(recipe.landform, recipe.seed);
        }
    });
    ui.weak(match recipe.landform {
        Landform::Volcanic => "A tropical volcano: sea cliffs, waterfalls, lava, tree ferns",
        _ => "A mountain range and its valleys: a river, a lake, fir forest",
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut recipe.seed).range(0..=99_999));
        ui.label("seed");
        if ui.button("Random").clicked() {
            recipe.seed = Recipe::random_seed();
        }
    });

    ui.separator();
    ui.strong("Land");
    ui.add(egui::Slider::new(&mut recipe.max_height, 200.0..=3000.0).text("highest summit (m)"));
    ui.add(egui::Slider::new(&mut recipe.erosion, 0.25..=2.0).text("erosion"));
    let mut slope = recipe.slope_limit.to_degrees();
    let before = slope;
    ui.add(egui::Slider::new(&mut slope, 20.0..=50.0).suffix("°").text("steepest loose slope"));
    if slope != before {
        recipe.slope_limit = slope.to_radians();
    }
    ui.add(egui::Slider::new(&mut recipe.ocean_depth, 20.0..=400.0).text("sea depth (m)"));
    if recipe.landform != Landform::Volcanic {
        ui.add(egui::Slider::new(&mut recipe.glaciation, 0.0..=2.0).text("glaciation"));
    }

    ui.separator();
    ui.strong("Water");
    ui.add(egui::Slider::new(&mut recipe.rivers, 1..=8).text("rivers"));
    ui.add(egui::Slider::new(&mut recipe.tributaries, 0..=8).text("side streams each"));
    if recipe.landform != Landform::Volcanic {
        let mut hectares = recipe.lake_area / 10_000.0;
        let before = hectares;
        ui.add(egui::Slider::new(&mut hectares, 0.0..=200.0).text("lake (hectares)"));
        if hectares != before {
            recipe.lake_area = hectares * 10_000.0;
        }
    }

    ui.separator();
    ui.strong("Plants");
    let foliage = &mut recipe.foliage;
    ui.add(egui::Slider::new(&mut foliage.forest, 0.0..=2.0).text("forest"));
    ui.add(egui::Slider::new(&mut foliage.undergrowth, 0.0..=2.0).text("undergrowth"));
    ui.add(egui::Slider::new(&mut foliage.rocks, 0.0..=2.0).text("rocks"));
    ui.add(egui::Slider::new(&mut foliage.tree_line, 0.0..=3000.0).text("tree line (m)"));

    ui.separator();
    ui.strong("Climate");
    ui.add(
        egui::Slider::new(&mut recipe.latitude, 0.0..=70.0)
            .suffix("°")
            .text("latitude (47 temperate, 20 tropical)"),
    );

    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Usual settings").clicked() {
            *recipe = Recipe::usual(recipe.landform, recipe.seed);
        }
        let idle = panel.generating.is_none() && panel.can_switch;
        if ui.add_enabled(idle, egui::Button::new("Generate")).clicked() {
            *panel.generate = true;
        }
    });
    match &panel.generating {
        Some(status) => ui.label(format!("Generating: {status}")),
        None if !panel.can_switch => ui.weak("Not available with frame generation on"),
        None => ui.weak("About ten seconds to generate (the current scene keeps running), then a few to load"),
    };
}
