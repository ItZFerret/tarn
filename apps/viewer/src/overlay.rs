//! The overlay panel (Tab shows and hides it): frame timings, the time of
//! day, season and weather, and the main render settings, laid out with
//! egui and drawn by the renderer over the frame
//! ([`Renderer::render_overlay`]).

use tarn::egui::{self, ClippedPrimitive, TexturesDelta};
use tarn::prelude::*;
use tarn::{Climate, GpuTiming, Weather};
use winit::event::WindowEvent;
use winit::window::Window;

/// What the panel shows and changes this frame.
pub(crate) struct Panel<'a> {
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
}

/// What egui produced for one frame, ready for [`Renderer::render_overlay`].
pub(crate) struct OverlayFrame {
    pub(crate) primitives: Vec<ClippedPrimitive>,
    pub(crate) textures: TexturesDelta,
    pub(crate) pixels_per_point: f32,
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
        Self { context, state, visible, weather: 0 }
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
        let output = self.context.run_pass(input, |context| {
            egui::Window::new("Tarn")
                .default_pos([12.0, 12.0])
                .default_width(280.0)
                .resizable(false)
                .show(context, |ui| contents(ui, panel, weather));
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

fn contents(ui: &mut egui::Ui, panel: &mut Panel<'_>, weather: &mut usize) {
    ui.label(format!(
        "{:.1} fps ({:.2} ms){}",
        1000.0 / panel.frame_ms.max(0.001),
        panel.frame_ms,
        if panel.hdr { ", HDR10" } else { "" }
    ));
    egui::CollapsingHeader::new("GPU time (ms)").show(ui, |ui| {
        egui::Grid::new("timings").num_columns(2).striped(true).show(ui, |ui| {
            for timing in panel.timings.iter().filter(|timing| timing.depth == 0) {
                ui.label(timing.name);
                ui.label(format!("{:.2}", timing.milliseconds));
                ui.end_row();
            }
        });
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
