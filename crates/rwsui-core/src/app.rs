//! Application orchestrator (port of VSIUI `src/core/application.*`).
//!
//! Owns every subsystem and enforces the strict init/shutdown ordering.
//! Field declaration order equals drop order — graphics/UI objects are
//! listed before the SDL window they reference.

use crate::audio::AudioManager;
use crate::config::Config;
use crate::input::InputManager;
use crate::logger;
use crate::renderer::Renderer;
use crate::task_queue::TaskQueue;
use crate::tray::TrayIcon;
use crate::ui;
use crate::vsync::{PresentMode, pace_plan};
use crate::window as win;
use crate::windows::{self, UiState};
use dear_imgui_rs::Context;
use dear_imgui_sdl3::Sdl3PlatformBackend;
use dear_imgui_wgpu::WgpuRenderer;
use sdl3::event::{Event, WindowEvent};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const WINDOW_TITLE: &str = "rWSIUI";
/// Debounce for minimize-to-tray right after restore (C++ parity).
const RESTORE_DEBOUNCE: Duration = Duration::from_millis(500);

#[derive(Default)]
struct TraySignals {
    show_requested: AtomicBool,
    quit_requested: AtomicBool,
}

pub struct Application {
    // --- dropped first (reference the window via raw handles) ---
    renderer: Option<Renderer>,
    imgui: Option<Context>,
    platform: Option<Sdl3PlatformBackend>,
    wgpu_renderer: Option<WgpuRenderer>,
    tray: Option<TrayIcon>,
    audio: Option<AudioManager>,

    // --- pure-Rust subsystems ---
    task_queue: Option<TaskQueue>,
    config: Config,
    config_path: PathBuf,
    ui_state: UiState,
    input: InputManager,
    tray_signals: Arc<TraySignals>,

    // loop bookkeeping
    last_restore: Instant,
    last_frame: Instant,
    pixel_size: (u32, u32),

    // --- dropped last ---
    window: Option<sdl3::video::Window>,
    _video: sdl3::VideoSubsystem,
    _sdl: sdl3::Sdl,
}

impl Application {
    /// Ordered initialization mirroring the C++ sequence:
    /// TaskQueue → Config → SDL → Audio → Window → Renderer → UI →
    /// Show → Tray → Input.
    pub fn new() -> Result<Self, anyhow::Error> {
        logger::init();
        logger::info("Application: Bootstrapping framework infrastructure");

        let task_queue = TaskQueue::new();

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let config_path = exe_dir.join("config.json");
        let config = Config::load(&config_path).unwrap_or_else(|e| {
            logger::warning(format!("Config load failed ({e}); using defaults"));
            Config::default()
        });

        // SDL context: video + gamepad + audio.
        let sdl = sdl3::init()?;
        sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
        let video = sdl.video()?;
        let audio_sys = sdl.audio()?;

        // Audio is optional (parity): failures degrade to warnings.
        let audio_manager = AudioManager::new(&audio_sys);
        if !audio_manager.is_available() {
            logger::warning("AudioManager: Audio subsystem unavailable — continuing without audio");
        }

        // HiDPI-aware hidden window (anti-flash pattern).
        let scale = win::primary_content_scale(&video);
        let mut window = win::create_window(&video, WINDOW_TITLE, scale)?;
        window.set_position(
            sdl3::video::WindowPos::Centered,
            sdl3::video::WindowPos::Centered,
        );

        // Renderer + surface configuration from persisted VSync preference.
        let mut renderer = Renderer::new(&window)?;
        renderer.set_present_mode(PresentMode::from_config(config.vsync_mode));
        let format = renderer.format();

        // Dear ImGui (platform + wgpu renderer backends).
        // SAFETY: `window` outlives the platform backend by field drop order.
        #[allow(unsafe_op_in_unsafe_fn)]
        let imgui_ctx = || -> Result<(Context, Sdl3PlatformBackend, WgpuRenderer), ui::UiError> {
            let mut ctx = ui::create_context(scale);
            let platform = unsafe { ui::init_platform(&mut ctx, &window) }?;
            let wgpu_renderer = ui::init_renderer(
                renderer.device_clone(),
                renderer.queue_clone(),
                format,
                &mut ctx,
            )?;
            Ok((ctx, platform, wgpu_renderer))
        }();
        let (imgui, platform, wgpu_renderer) = imgui_ctx?;

        // Show only after rendering is ready (no flash).
        if !config.start_minimized_to_tray {
            window.show();
        }

        // System tray with shared signal flags.
        let tray_signals = Arc::new(TraySignals::default());
        let tray = match TrayIcon::new(
            WINDOW_TITLE,
            {
                let signals = Arc::clone(&tray_signals);
                Arc::new(move || signals.show_requested.store(true, Ordering::Relaxed))
            },
            {
                let signals = Arc::clone(&tray_signals);
                Arc::new(move || signals.quit_requested.store(true, Ordering::Relaxed))
            },
        ) {
            Ok(tray) => Some(tray),
            Err(e) => {
                logger::warning(format!("Tray unavailable: {e}"));
                None
            }
        };

        // Input manager + demo bindings (F10 global key, Start gamepad button).
        let mut input = InputManager::new();
        input.initialize(&window);
        input.bind_global_key(0x79, {
            Arc::new(|| println!("Global action triggered via Keyboard (F10)!"))
        });
        input.bind_gamepad_button(
            sdl3::gamepad::Button::Start,
            Arc::new(|| println!("Global action triggered via Gamepad (Start)!")),
        );

        Ok(Self {
            renderer: Some(renderer),
            imgui: Some(imgui),
            platform: Some(platform),
            wgpu_renderer: Some(wgpu_renderer),
            tray,
            audio: Some(audio_manager),
            task_queue: Some(task_queue),
            config,
            config_path,
            ui_state: UiState::default(),
            input,
            tray_signals,
            last_restore: Instant::now() - RESTORE_DEBOUNCE,
            last_frame: Instant::now(),
            pixel_size: window.size_in_pixels(),
            window: Some(window),
            _video: video,
            _sdl: sdl,
        })
    }

    /// Main loop: poll events → skip when occluded → resize → render → pace.
    pub fn run(&mut self) -> Result<(), anyhow::Error> {
        self.last_frame = Instant::now();
        let mut pump = self._sdl.event_pump()?;

        loop {
            // ---- Events -------------------------------------------------
            for event in pump.poll_iter() {
                if let (Some(platform), Some(imgui)) = (self.platform.as_mut(), self.imgui.as_mut())
                {
                    ui::process_event(platform, imgui, &event)?;
                }
                self.input.process_event(&event);

                match event {
                    Event::Quit { .. } => return Ok(()),
                    Event::Window {
                        window_id,
                        win_event,
                        ..
                    } => {
                        let ours = self.window.as_ref().is_some_and(|w| w.id() == window_id);
                        if !ours {
                            continue;
                        }
                        match win_event {
                            WindowEvent::CloseRequested => {
                                if self.config.close_to_tray {
                                    logger::info("Application: Window closed to tray");
                                    self.play_chime();
                                    if let Some(w) = self.window.as_mut() {
                                        w.hide();
                                    }
                                } else {
                                    return Ok(());
                                }
                            }
                            WindowEvent::Minimized
                                if self.config.minimize_to_tray
                                    && self.last_restore.elapsed() > RESTORE_DEBOUNCE =>
                            {
                                logger::info("Application: Window minimized to tray");
                                self.play_chime();
                                if let Some(w) = self.window.as_mut() {
                                    w.hide();
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }

            // Tray callbacks run off-loop; poll their flags.
            if self.tray_signals.quit_requested.load(Ordering::Relaxed) {
                return Ok(());
            }
            if self
                .tray_signals
                .show_requested
                .swap(false, Ordering::Relaxed)
            {
                self.restore_from_tray();
            }

            // ---- Skip rendering while minimized/hidden ------------------
            {
                let window = self.window.as_ref().expect("window alive during run");
                if window.is_minimized() || self.hidden() {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
            }

            // ---- Resize handling ----------------------------------------
            {
                let size = self
                    .window
                    .as_ref()
                    .expect("window alive during run")
                    .size_in_pixels();
                if size != self.pixel_size
                    && size.0 > 0
                    && size.1 > 0
                    && let Some(renderer) = self.renderer.as_mut()
                {
                    renderer.resize(size.0, size.1);
                    self.pixel_size = size;
                }
            }

            // ---- Frame ---------------------------------------------------
            let delta = self.last_frame.elapsed();
            self.render_frame(delta)?;

            // ---- VRR/target-FPS pacing ------------------------------------
            if self.config.target_fps > 0 {
                let target_ns = 1_000_000_000u64 / self.config.target_fps as u64;
                let elapsed_ns = self.last_frame.elapsed().as_nanos() as u64;
                match pace_plan(elapsed_ns, target_ns) {
                    crate::vsync::Pace::Sleep(ns) => {
                        std::thread::sleep(Duration::from_nanos(ns));
                    }
                    crate::vsync::Pace::Spin(_) => {
                        while (self.last_frame.elapsed().as_nanos() as u64) < target_ns {
                            std::thread::yield_now();
                        }
                    }
                    crate::vsync::Pace::Done => {}
                }
            }
            self.last_frame = Instant::now();
        }
    }

    fn render_frame(&mut self, delta: Duration) -> Result<(), anyhow::Error> {
        // Refresh rate for the VRR widget (best-effort).
        let refresh_hz = self
            ._video
            .get_primary_display()
            .and_then(|d| d.get_mode())
            .map(|m| m.refresh_rate)
            .unwrap_or(0.0);

        // Clear color follows the sliders.
        let [r, g, b] = self.ui_state.clear_rgb;
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_clear_color(wgpu::Color {
                r: r as f64,
                g: g as f64,
                b: b as f64,
                a: 1.0,
            });
        }

        // Split field borrows once: `pending` ties to `imgui` only, while the
        // frame closure needs `wgpu_renderer` and `renderer` mutably.
        let this = &mut *self;
        let renderer = this.renderer.as_mut().expect("renderer alive during run");

        let mut pending = None;
        if let (Some(platform), Some(imgui), Some(wr)) = (
            this.platform.as_mut(),
            this.imgui.as_mut(),
            this.wgpu_renderer.as_ref(),
        ) {
            let frame_ui = ui::begin_frame(platform, imgui, delta.as_secs_f32())?;
            let actions = windows::draw(frame_ui, &mut this.ui_state, &mut this.config, refresh_hz);

            // Heavy-task demo (TASK-01/02 parity).
            if actions.dispatch_heavy_task {
                logger::info("MainThread: Enqueueing heavy computational task...");
                if let Some(queue) = this.task_queue.as_ref() {
                    let _ = queue.spawn(|| {
                        logger::debug(
                            "WorkerThread: Task executing (simulating 1.5s heavy load)...",
                        );
                        std::thread::sleep(Duration::from_millis(1500));
                        logger::info("WorkerThread: Heavy load task completed successfully!");
                    });
                }
            }

            // Live VSync switch + persist settings off the render thread
            // (plans/007 lesson).
            if actions.config_dirty {
                if let Some(mode) = actions.vsync_mode {
                    renderer.set_present_mode(PresentMode::from_config(mode));
                }
                if let Some(queue) = this.task_queue.as_ref() {
                    let snapshot = this.config.clone();
                    let path = this.config_path.clone();
                    let _ = queue.spawn(move || {
                        if let Err(e) = snapshot.save(&path) {
                            logger::error(format!("Failed to save config: {e}"));
                        }
                    });
                }
            }

            pending = Some(ui::finish_frame(imgui, wr)?);
        }

        let wgpu_renderer_mut = this.wgpu_renderer.as_mut();
        renderer.render_frame(move |texture, pass| {
            if let (Some(wr), Some(pending)) = (wgpu_renderer_mut, pending.take()) {
                let extent = dear_imgui_wgpu::FramebufferExtent::from_texture(texture);
                wr.render(pending, pass, extent)?;
            }
            Ok::<(), ui::UiError>(())
        })?;
        Ok(())
    }

    fn play_chime(&self) {
        if let Some(audio) = self.audio.as_ref() {
            audio.play_notification_chime();
        }
    }

    fn hidden(&self) -> bool {
        self.window.as_ref().is_some_and(|w| {
            let flags = w.window_flags();
            (flags.0 & sdl3::sys::video::SDL_WINDOW_HIDDEN.0) != 0
        })
    }

    fn restore_from_tray(&mut self) {
        logger::info("Application: Restored window from system tray");
        self.last_restore = Instant::now();
        if let Some(window) = self.window.as_mut() {
            window.show();
            window.restore();
            window.raise();
        }
    }

    /// Explicit ordered teardown mirroring the C++ shutdown sequence:
    /// workers → audio → tray → ImGui(renderer→platform→ctx) → renderer →
    /// window → SDL.
    pub fn shutdown(mut self) {
        logger::info("Application: Tearing down framework sub-components");
        if let Some(tray) = self.tray.as_mut() {
            tray.destroy();
        }
        if let (Some(wgpu_renderer), Some(platform), Some(imgui)) = (
            self.wgpu_renderer.take(),
            self.platform.take(),
            self.imgui.as_mut(),
        ) && let Err(e) = ui::shutdown(wgpu_renderer, platform, imgui)
        {
            logger::error(format!("ImGui shutdown error: {e}"));
        }
        if let Some(renderer) = self.renderer.take() {
            renderer.shutdown();
        }
        if let Some(audio) = self.audio.as_mut() {
            audio.shutdown();
        }
        if let Some(queue) = self.task_queue.as_mut() {
            queue.shutdown();
        }
        // window/_video/_sdl drop here, in that order.
        drop(self.window.take());
    }
}
