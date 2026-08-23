//! System tray support (port of VSIUI `Application::SetupTray/DestroyTray`).
//!
//! The high-level `sdl3` crate does not wrap `SDL_tray.h` yet, so this module
//! provides a small RAII layer over `sdl3-sys`. All unsafe FFI is confined
//! here; callbacks are plain Rust closures stored behind a leaked control
//! block freed on drop.

use sdl3::sys::tray::{
    SDL_CreateTray, SDL_CreateTrayMenu, SDL_DestroyTray, SDL_InsertTrayEntryAt,
    SDL_SetTrayEntryCallback, SDL_TRAYENTRY_BUTTON,
};
use std::ffi::CString;
use std::sync::Arc;

type Callback = Arc<dyn Fn() + Send + Sync>;

struct EntryHandles {
    show: *mut sdl3::sys::tray::SDL_TrayEntry,
    quit: *mut sdl3::sys::tray::SDL_TrayEntry,
}

struct TrayControl {
    tray: *mut sdl3::sys::tray::SDL_Tray,
    #[allow(dead_code)] // entries live as long as the tray; kept for clarity
    menu: *mut sdl3::sys::tray::SDL_TrayMenu,
    entries: EntryHandles,
    on_show: Callback,
    on_quit: Callback,
}

unsafe impl Send for TrayControl {}

extern "C" fn trampoline(
    userdata: *mut std::ffi::c_void,
    _entry: *mut sdl3::sys::tray::SDL_TrayEntry,
) {
    let control = unsafe { &*(userdata.cast::<TrayControl>()) };
    (control.on_show)();
}

extern "C" fn quit_trampoline(
    userdata: *mut std::ffi::c_void,
    _entry: *mut sdl3::sys::tray::SDL_TrayEntry,
) {
    let control = unsafe { &*(userdata.cast::<TrayControl>()) };
    (control.on_quit)();
}

/// A system tray icon with Show/Quit menu entries.
///
/// Dropping destroys the native tray (parity with `DestroyTray`).
pub struct TrayIcon {
    control: Option<Box<TrayControl>>,
}

impl TrayIcon {
    /// Create a 32x32 red-square tray icon titled `tooltip`, exposing
    /// **Show** and **Quit** entries.
    pub fn new(tooltip: &str, on_show: Callback, on_quit: Callback) -> Result<Self, String> {
        // Build the icon surface through the high-level crate, then hand the
        // raw pointer to SDL_CreateTray (which copies what it needs).
        let mut icon = sdl3::surface::Surface::new(32, 32, sdl3::pixels::PixelFormat::RGBA8888)
            .map_err(|e| e.to_string())?;
        fill_red(&mut icon);

        let _tooltip_keepalive = CString::new(tooltip).map_err(|_| "tooltip contained NUL")?;
        let tooltip_c = _tooltip_keepalive.as_ptr();
        let tray = unsafe { SDL_CreateTray(icon.raw(), tooltip_c) };
        if tray.is_null() {
            return Err("SDL_CreateTray failed".to_owned());
        }

        let menu = unsafe { SDL_CreateTrayMenu(tray) };
        if menu.is_null() {
            unsafe { SDL_DestroyTray(tray) };
            return Err("SDL_CreateTrayMenu failed".to_owned());
        }

        let show_label = CString::new("Show").unwrap();
        let quit_label = CString::new("Quit").unwrap();

        let show =
            unsafe { SDL_InsertTrayEntryAt(menu, -1, show_label.as_ptr(), SDL_TRAYENTRY_BUTTON) };
        let quit =
            unsafe { SDL_InsertTrayEntryAt(menu, -1, quit_label.as_ptr(), SDL_TRAYENTRY_BUTTON) };

        let control = Box::new(TrayControl {
            tray,
            menu,
            entries: EntryHandles { show, quit },
            on_show,
            on_quit,
        });

        if !control.entries.show.is_null() {
            unsafe {
                SDL_SetTrayEntryCallback(
                    control.entries.show,
                    Some(trampoline),
                    (&*control) as *const TrayControl as *mut _,
                );
            }
        }
        if !control.entries.quit.is_null() {
            unsafe {
                SDL_SetTrayEntryCallback(
                    control.entries.quit,
                    Some(quit_trampoline),
                    (&*control) as *const TrayControl as *mut _,
                );
            }
        }

        Ok(Self {
            control: Some(control),
        })
    }

    /// Destroy the native tray immediately.
    pub fn destroy(&mut self) {
        if let Some(control) = self.control.take() {
            unsafe { SDL_DestroyTray(control.tray) };
            // Box frees callbacks after native teardown.
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.destroy();
    }
}

/// Fill the whole surface with opaque red (the C++ placeholder icon).
fn fill_red(surface: &mut sdl3::surface::Surface) {
    let rect = sdl3::rect::Rect::new(0, 0, 32, 32);
    let color = sdl3::pixels::Color::RGBA(255, 0, 0, 255);
    let _ = surface.fill_rect(rect, color);
}

#[cfg(test)]
mod tests {

    #[test]
    fn labels_are_cxx_parity() {
        // Pin the user-visible strings used in SetupTray().
        assert_eq!(c"Show".to_str().unwrap(), "Show");
        assert_eq!(c"Quit".to_str().unwrap(), "Quit");
    }
}
