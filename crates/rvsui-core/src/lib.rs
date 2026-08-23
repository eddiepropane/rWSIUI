//! rvsui-core — Rust port of the VSIUI GUI foundation.
//!
//! Subsystem modules are added test-first (red/green TDD); see README.md
//! for phase tracking.

mod executor;

pub use executor::block_on;

pub mod app;
pub mod audio;
pub mod config;
pub mod error;
pub mod input;
pub mod logger;
pub mod oneshot;
pub mod renderer;
pub mod task_queue;
pub mod tray;
pub mod ui;
pub mod vsync;
pub mod window;
pub mod windows;
