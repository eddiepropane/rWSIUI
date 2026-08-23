# rVSIUI

**Rust (wgpu)-SDL3-ImGui UI** — idiomatic Rust port of [VSIUI](../VSIUI), a stable
cross-platform GUI foundation.

| Component | C++ original | rVSIUI |
|-----------|--------------|--------|
| Language   | C++20        | Rust 2024 (rustc 1.98) |
| Graphics   | Vulkan 1.4 + ImGui vulkan backend | **wgpu 30.0.1** |
| UI         | Dear ImGui 1.92.7 | Dear ImGui 1.92.x via `dear-imgui-rs` |
| Windowing  | SDL3 3.4.8   | `sdl3` 0.18 (SDL3 built from source by cargo) |
| Config     | nlohmann/json| `serde` + `serde_json` |

## Feature parity (v1.0)

- [x] wgpu rendering pipeline with surface/swapchain management (resize → reconfigure)
- [x] Dear ImGui integration with wgpu renderer (docking-capable 1.92 bindings)
- [x] VRR-optimized frame pacing (Mailbox presentation + sleep/spin FPS cap)
- [x] Present-mode switching: FIFO / Mailbox / Immediate (live, from the UI)
- [x] Exclusive/non-exclusive input capture; gamepad buttons via SDL events
- [x] Global keyboard capture via Win32 Raw Input (`#[cfg(windows)]`; other platforms warn)
- [x] System tray with minimize-to-tray, close-to-tray, Show/Quit entries (SDL_tray)
- [x] Procedural audio — dual-tone C5/E5 chime on tray actions (graceful if no device)
- [x] JSON configuration persistence (4-space pretty print, per-field tolerant load)
- [x] Thread-safe ring-buffer logger (1000 msgs) with in-app console:
      filters, auto-scroll, copy-to-clipboard, clear
- [x] Background task queue: FIFO single worker, future results, panic isolation,
      drain-on-shutdown

## Layout

```
crates/
├── rvsui-core/          # Foundation library (all subsystems)
│   └── src/
│       ├── app.rs       # Application orchestrator (ordered lifecycle)
│       ├── renderer.rs  # wgpu surface/device/frame pipeline
│       ├── ui.rs        # dear-imgui context/platform/renderer wiring + theme
│       ├── windows.rs   # Demo/About/Hello windows + debug log console
│       ├── window.rs    # HiDPI SDL3 window creation
│       ├── audio.rs     # Chime synthesis (pure fn) + SDL stream playback
│       ├── input.rs     # Binding maps + gamepad events (+ Win32 raw input)
│       ├── tray.rs      # RAII wrapper over sdl3-sys tray API
│       ├── logger.rs    # Ring buffer + log facade implementation
│       ├── config.rs    # serde config with graceful fallbacks
│       ├── task_queue.rs# Worker thread with oneshot futures
│       ├── oneshot.rs   # std-only oneshot channel (Future receiver)
│       ├── vsync.rs     # Present-mode mapping + pacing math (pure fns)
│       └── executor.rs  # Tiny block_on for adapter requests/tests
└── rvsui/               # Binary entry point
```

## Build & run

Prerequisites: rustup (1.98 toolchain is pinned via `rust-toolchain.toml`),
a C toolchain + CMake+Ninja (SDL3 and cimgui build from source), and X11/Wayland
dev packages (`libxkbcommon-dev libxcursor-dev libxrandr-dev libxi-dev
libxfixes-dev` at minimum; Wayland optional).

```bash
cargo run            # debug build + launch
cargo test           # 47 unit tests (pure-logic subsystems, red/green TDD)
cargo clippy --workspace --all-targets   # zero warnings expected
```

The binary embeds an rpath to the cargo-built SDL3 (`.cargo/config.toml`),
mirroring the C++ project's post-build DLL copy step. A system SDL3 install
makes that section unnecessary.

## Design notes

- **wgpu owns the swapchain.** The ~450 lines of manual Vulkan instance /
  device / swapchain / semaphore management in VSIUI collapse into surface
  configuration; resize handling becomes reconfigure-on-`Outdated`, and VSync
  modes map 1:1 onto `PresentMode::{Fifo, Mailbox, Immediate}`.
- **Testability first.** All decision logic (config fallbacks, pacing math,
  present-mode selection, binding dispatch, chime synthesis, queue semantics,
  ring-buffer eviction) lives in dependency-free pure modules covered by unit
  tests before integration.
- **Borrow-model alignment.** The ImGui `Context`, SDL3 platform backend, and
  wgpu renderer are separate values because `PendingFrame<'_>` borrows the
  context while the renderer records draw commands — the same split used by
  the upstream `dear-imgui-rs` examples.
- **Ordered lifecycle.** Field declaration order equals drop order;
  `Application::shutdown()` mirrors the C++ teardown sequence explicitly
  (workers → audio → tray → ImGui renderer → platform → context → wgpu →
  window → SDL).

MIT licensed, like the original.
