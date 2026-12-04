//! The Tarn viewer: an interactive sandbox for the renderer.
//!
//! Run it with `cargo xtask run`, which first copies the runtime DLLs into
//! place. Options go after `--`:
//!
//! ```text
//! cargo xtask run -- --set app.window.width=1920 --set app.window.height=1080
//! ```
//!
//! # Status
//!
//! Milestone M0: the viewer opens a window and runs an event loop. Rendering
//! arrives with milestone M1.

mod options;

use std::error::Error;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use tarn::log::Level;
use tarn::prelude::*;
use tracing::{debug, error, info};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use options::Options;

/// Handles to the viewer's own console variables.
struct Settings {
    width: CVar<i32>,
    height: CVar<i32>,
    title: CVar<String>,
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
            title: cvars.register(
                "app.window.title",
                String::from("Tarn Viewer"),
                "Window title",
            ),
        }
    }
}

/// The application state driven by the window event loop.
struct Viewer {
    cvars: CVars,
    settings: Settings,
    window: Option<Window>,
    started: Instant,
    /// When set, the viewer closes itself after this long. Used by automated
    /// smoke tests.
    exit_after: Option<Duration>,
    /// The first error raised inside an event callback, reported after the loop
    /// ends (event callbacks cannot return errors themselves).
    failure: Option<Box<dyn Error>>,
}

impl ApplicationHandler for Viewer {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        tarn::profile_scope!("create_window");

        let width = self.cvars.get(self.settings.width).max(1);
        let height = self.cvars.get(self.settings.height).max(1);
        let attributes = Window::default_attributes()
            .with_title(self.cvars.get(self.settings.title))
            .with_inner_size(LogicalSize::new(width, height));

        match event_loop.create_window(attributes) {
            Ok(window) => {
                let size = window.inner_size();
                info!(width = size.width, height = size.height, "window created");
                self.window = Some(window);
            }
            Err(error) => {
                self.failure = Some(error.into());
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => event_loop.exit(),
            WindowEvent::Resized(size) => {
                debug!(width = size.width, height = size.height, "window resized");
            }
            WindowEvent::RedrawRequested => tarn::profile::frame_mark(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }
        // Nothing renders yet, so sleep until the next event instead of spinning.
        match self.exit_after {
            Some(limit) if self.started.elapsed() >= limit => {
                info!("exiting after {:.1}s as requested", limit.as_secs_f32());
                event_loop.exit();
            }
            Some(limit) => {
                event_loop.set_control_flow(ControlFlow::WaitUntil(self.started + limit))
            }
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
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
            println!(
                "{:<24} = {:<16} {}",
                cvar.name(),
                cvar.value().to_string(),
                cvar.help()
            );
        }
        return Ok(());
    }

    let event_loop = EventLoop::new()?;
    let mut viewer = Viewer {
        cvars,
        settings,
        window: None,
        started: Instant::now(),
        exit_after: options.exit_after,
        failure: None,
    };
    event_loop.run_app(&mut viewer)?;

    match viewer.failure {
        Some(error) => Err(error),
        None => {
            info!("Tarn viewer closed");
            Ok(())
        }
    }
}
