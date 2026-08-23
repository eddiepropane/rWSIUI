# AGENTS.md — rWSIUI

Agentic coding guidelines for the Rust port. For project context see README.md;
the C++ reference lives in `../VSIUI`.

## Toolchain

- **rustc 1.98** (pinned in `rust-toolchain.toml`), edition 2024
- **wgpu 30.0.1** (hard requirement), **Dear ImGui via dear-imgui-rs 0.17**
- Build system: plain Cargo workspace; SDL3/cimgui compile from source
  (requires cmake, ninja, C compiler, X11/Wayland dev headers)

## Workflow (red/green TDD)

1. Write failing tests for the new behavior (`#[cfg(test)]` module, bottom of file).
2. Confirm red (`cargo test -p rwsui-core <module>`).
3. Implement minimally; confirm green.
4. Gates before commit: `cargo fmt`, `cargo clippy --workspace --all-targets`
   (zero warnings), full `cargo test --workspace`.

## Conventions

- Modules: snake_case files, one subsystem per file; tests live at the bottom.
- Types/traits: PascalCase; functions: snake_case; constants: SCREAMING_SNAKE.
- Errors: `thiserror` enums per subsystem in `error.rs` or module-local;
  `anyhow::Result` only at the `Application`/`main` boundary.
- Logging: use the `log` facade or `crate::logger::{info,warning,error,debug}`;
  never `println!` outside tests and the two demo binding prints.
- Unsafe: confined and documented — `tray.rs` (SDL_tray FFI),
  `input.rs::windows_hook` (Raw Input + message hook), `renderer.rs::new`
  (surface from raw window handles), `ui::init_platform` (upstream contract).
  Every `unsafe fn` body needs explicit `unsafe {}` blocks (edition 2024).
- Threading: all rendering on the main thread; background work only through
  `TaskQueue`; config saves are dispatched off the render thread.

## Subsystem map (C++ → Rust)

| VSIUI | rWSIUI | Notes |
|---|---|---|
| application.* | app.rs | Same init/shutdown order; tray via signal flags |
| vulkan.*      | renderer.rs | wgpu replaces manual swapchain entirely |
| imgui_wrapper.* | ui.rs | Context/platform/renderer kept as separate values |
| logger.*      | logger.rs + windows.rs console | Implements `log::Log` |
| task_queue.*  | task_queue.rs + oneshot.rs | std-only futures, panic isolation |
| input_manager.* | input.rs | Dispatch maps pure/tested; Win32 hook isolated |
| audio_manager.* | audio.rs | Chime synthesis is a pure, unit-tested fn |
| config.*      | config.rs | Reads legacy camelCase keys; writes snake_case |
| (tray inline) | tray.rs | RAII over sdl3-sys until upstream wrapper exists |

## Environment quirks (this machine)

- `.cargo/config.toml` embeds an rpath to the cargo-built SDL3 and exports
  `CPATH/LIBRARY_PATH/PKG_CONFIG_PATH/CMAKE_PREFIX_PATH` for the user-local
  XTest dev prefix (`~/.local/rwsui-xtst`). A system `libxtst-dev` + SDL3 makes
  both unnecessary.
- `multi-viewport` features are enabled on dear-imgui-rs/sdl3 so backend-set
  viewport capability bits pass flag validation; viewports stay inactive
  because `ConfigFlags::VIEWPORTS_ENABLE` is not set.
