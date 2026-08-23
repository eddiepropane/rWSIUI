//! Application windows: port of VSIUI `Application::RenderUI` and
//! `Logger::DrawConsole`.

use crate::logger::{self, LogLevel};
use crate::vsync;
use dear_imgui_rs::Ui;

/// Per-frame UI state mirrored from the C++ Application members.
pub struct UiState {
    pub show_demo_window: bool,
    pub show_about_window: bool,
    pub show_log_console: bool,
    pub clear_rgb: [f32; 3],
    pub frame_counter: i32,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            show_demo_window: true,
            show_about_window: false,
            show_log_console: true,
            clear_rgb: [0.45, 0.55, 0.60],
            frame_counter: 0,
        }
    }
}

/// Signals produced by the frame's widgets that the app must act on.
pub struct FrameActions {
    /// VSync mode index chosen in the combo (already validated 0..=2).
    pub vsync_mode: Option<i32>,
    pub target_fps_changed: bool,
    pub config_dirty: bool,
    pub dispatch_heavy_task: bool,
}

impl FrameActions {
    fn none() -> Self {
        Self {
            vsync_mode: None,
            target_fps_changed: false,
            config_dirty: false,
            dispatch_heavy_task: false,
        }
    }
}

/// Build all application windows for this frame.
///
/// `refresh_hz` comes from the app's SDL display query (0.0 when unknown).
pub fn draw(
    ui: &Ui,
    state: &mut UiState,
    config: &mut crate::config::Config,
    refresh_hz: f32,
) -> FrameActions {
    let mut actions = FrameActions::none();

    if state.show_demo_window {
        ui.show_demo_window(&mut state.show_demo_window);
    }

    if state.show_about_window {
        let version = sdl3::version::version();
        ui.window("About")
            .opened(&mut state.show_about_window)
            .build(|| {
                ui.text("rWSIUI — wgpu + SDL3 + ImGui Foundation");
                ui.text(format!("SDL3 {version}"));
            });
    }

    ui.window("Hello, world!").build(|| {
        ui.text("This is some useful text.");
        ui.checkbox("Demo Window", &mut state.show_demo_window);
        ui.checkbox("Another Window", &mut state.show_about_window);
        ui.checkbox("Debug Log Console", &mut state.show_log_console);

        ui.separator();
        ui.text("Background Worker Pool Demonstration");
        if ui.button("Dispatch Heavy Task to Worker Thread") {
            actions.dispatch_heavy_task = true;
        }
        if ui.is_item_hovered() {
            ui.set_tooltip(
                "Offloads a sleep simulation to the background worker thread.\n\
                 Observe that the UI and framerate remain completely responsive!",
            );
        }

        ui.separator();
        ui.text("Display & VSync Settings (VRR Optimized)");

        let refresh_rate = if refresh_hz > 0.0 { refresh_hz } else { 0.0 };
        if refresh_hz > 0.0 {
            ui.text(format!("Primary Monitor Refresh Rate: {refresh_rate:.1} Hz"));
        } else {
            ui.text("Primary Monitor Refresh Rate: unknown");
        }

        // VSync combo — C++ uses an int; we adapt through a usize index.
        const VSYNC_ITEMS: [&str; 3] =
            ["Standard VSync (FIFO)", "Fast VSync (Mailbox)", "VSync Off (Immediate)"];
        let mut selected =
            (config.vsync_mode.clamp(0, VSYNC_ITEMS.len() as i32 - 1)) as usize;
        if ui.combo("VSync Mode", &mut selected, &VSYNC_ITEMS, |item: &&str| std::borrow::Cow::from(*item)) {
            config.vsync_mode = selected as i32;
            actions.vsync_mode = Some(selected as i32);
            actions.config_dirty = true;
        }
        if ui.is_item_hovered() {
            ui.set_tooltip(
                "Mailbox provides unthrottled rendering with zero tearing \
                 (ideal for Fast VSync).\nStandard FIFO locks to monitor refresh rate.\n\
                 Immediate disables VSync (minimum latency but tears).",
            );
        }

        let fps_format: dear_imgui_rs::NumericFormat<i32> = if config.target_fps == 0 {
            "%d".try_into().expect("valid numeric format")
        } else {
            "%d FPS".try_into().expect("valid numeric format")
        };
        if ui
            .slider_config("Target FPS Cap", 0, 360)
            .display_format(fps_format)
            .build(&mut config.target_fps)
        {
            actions.target_fps_changed = true;
            actions.config_dirty = true;
        }
        if ui.is_item_hovered() {
            ui.set_tooltip(
                "Set to 0 for unlimited framerate.\nFor VRR (G-Sync/FreeSync) displays in \
                 Mailbox mode, capping FPS slightly below max refresh rate\nprevents maxing \
                 out monitor refresh rate and reduces GPU/CPU load while maintaining low latency.",
            );
        }

        if let Some(vrr_fps) = vsync::vrr_optimal_fps(refresh_rate) {
            if ui.button("Set VRR Optimal Cap") {
                config.target_fps = vrr_fps as i32;
                actions.target_fps_changed = true;
                actions.config_dirty = true;
            }
            if ui.is_item_hovered() {
                ui.set_tooltip(format!(
                    "Sets FPS cap to {vrr_fps} (Max Refresh - 3) to stay perfectly within the VRR window."
                ));
            }
        }

        ui.separator();

        if ui.checkbox("Minimize to Tray", &mut config.minimize_to_tray)
            || ui.checkbox("Close to Tray", &mut config.close_to_tray)
            || ui.checkbox("Start Minimized to Tray", &mut config.start_minimized_to_tray)
        {
            actions.config_dirty = true;
        }
        ui.separator();

        let mut r = state.clear_rgb[0];
        let mut g = state.clear_rgb[1];
        let mut b = state.clear_rgb[2];
        ui.slider_f32("red", &mut r, 0.0, 1.0);
        ui.same_line();
        ui.slider_f32("green", &mut g, 0.0, 1.0);
        ui.same_line();
        ui.slider_f32("blue", &mut b, 0.0, 1.0);
        state.clear_rgb = [r, g, b];

        if ui.button("Button") {
            state.frame_counter += 1;
        }
        ui.same_line();
        ui.text(format!("counter = {}", state.frame_counter));

        // Guard against division by zero (WR-03).
        let framerate = ui.io().framerate();
        if framerate > 0.0 {
            ui.text(format!(
                "Application average {:.3} ms/frame ({:.1} FPS)",
                1000.0 / framerate,
                framerate
            ));
        } else {
            ui.text("Application average N/A ms/frame (calculating FPS...)");
        }
    });

    draw_log_console(ui, state);

    actions
}

// ---------------------------------------------------------------------------
// Debug log console (port of Logger::DrawConsole)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ConsoleFilters {
    info: bool,
    warning: bool,
    error: bool,
    debug: bool,
    auto_scroll: bool,
}

impl ConsoleFilters {
    fn new() -> Self {
        Self {
            info: true,
            warning: true,
            error: true,
            debug: true,
            auto_scroll: true,
        }
    }

    fn allows(&self, level: LogLevel) -> bool {
        match level {
            LogLevel::Info => self.info,
            LogLevel::Warning => self.warning,
            LogLevel::Error => self.error,
            LogLevel::Debug => self.debug,
        }
    }
}

fn draw_log_console(ui: &Ui, state: &mut UiState) {
    if !state.show_log_console {
        return;
    }

    let filters_guard =
        CONSOLE_FILTERS.get_or_init(|| std::sync::Mutex::new(ConsoleFilters::new()));
    let mut filters = filters_guard.lock().expect("console filter mutex poisoned");

    ui.window("Debug Console")
        .size([640.0, 480.0], dear_imgui_rs::Condition::FirstUseEver)
        .opened(&mut state.show_log_console)
        .build(|| {
            if ui.button("Clear") {
                logger::clear();
            }
            ui.same_line();
            let copy = ui.button("Copy");
            ui.same_line();
            ui.dummy([12.0, 0.0]);
            ui.same_line();
            ui.checkbox("Info", &mut filters.info);
            ui.same_line();
            ui.checkbox("Warning", &mut filters.warning);
            ui.same_line();
            ui.checkbox("Error", &mut filters.error);
            ui.same_line();
            ui.checkbox("Debug", &mut filters.debug);
            ui.same_line();
            ui.dummy([12.0, 0.0]);
            ui.same_line();
            ui.checkbox("Auto-Scroll", &mut filters.auto_scroll);

            ui.separator();

            let messages = logger::messages();
            let visible = messages.len();

            if copy {
                ui.log_to_clipboard(0u32);
            }

            ui.child_window("ScrollingRegion")
                .size([0.0, -ui.frame_height_with_spacing()])
                .flags(dear_imgui_rs::WindowFlags::HORIZONTAL_SCROLLBAR)
                .build(ui, || {
                    for msg in &messages {
                        if !filters.allows(msg.level) {
                            continue;
                        }
                        let (color, prefix) = match msg.level {
                            LogLevel::Warning => ([1.0, 0.8, 0.2, 1.0], "[WARN] "),
                            LogLevel::Error => ([1.0, 0.3, 0.3, 1.0], "[ERR]  "),
                            LogLevel::Debug => ([0.6, 0.6, 0.6, 1.0], "[DBG]  "),
                            LogLevel::Info => ([1.0, 1.0, 1.0, 1.0], "[INFO] "),
                        };
                        ui.text_colored(color, prefix);
                        ui.same_line();
                        ui.text(&msg.text);
                    }
                });

            if copy {
                ui.log_finish();
            }

            if filters.auto_scroll && ui.scroll_y() >= ui.scroll_max_y() {
                ui.set_scroll_here_y(1.0);
            }

            ui.separator();
            ui.text(format!(
                "Total logged messages: {visible} / {}",
                logger::MAX_MESSAGES
            ));
        });
}

static CONSOLE_FILTERS: std::sync::OnceLock<std::sync::Mutex<ConsoleFilters>> =
    std::sync::OnceLock::new();
