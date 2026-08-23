//! Input capture: action bindings, gamepad events, and global keyboard
//! capture via Win32 Raw Input (port of VSIUI `src/core/input_manager.*`).

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn counter_action(counter: &Arc<AtomicU32>) -> Action {
        let c = Arc::clone(counter);
        Arc::new(move || {
            c.fetch_add(1, Ordering::Relaxed);
        })
    }

    #[test]
    fn bound_key_dispatches_once_per_press() {
        let mut map = BindingMap::<i32>::default();
        let hits = Arc::new(AtomicU32::new(0));
        map.bind(VK_F10_TEST, counter_action(&hits));

        map.dispatch(VK_F10_TEST);
        map.dispatch(VK_F10_TEST);
        assert_eq!(hits.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn unbound_key_is_ignored() {
        let mut map = BindingMap::<i32>::default();
        map.dispatch(0x42); // must not panic
    }

    #[test]
    fn rebound_key_replaces_previous_action() {
        let mut map = BindingMap::<i32>::default();
        let old = Arc::new(AtomicU32::new(0));
        let new = Arc::new(AtomicU32::new(0));
        map.bind(7, counter_action(&old));
        map.bind(7, counter_action(&new));

        map.dispatch(7);
        assert_eq!(old.load(Ordering::Relaxed), 0);
        assert_eq!(new.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn key_and_gamepad_maps_are_independent() {
        // The two maps are separate BindingMap instances by construction;
        // this pins the shared-key-space isolation contract.
        let mut keys = BindingMap::<i32>::default();
        let mut gamepad = BindingMap::<i32>::default();
        let hits = Arc::new(AtomicU32::new(0));
        keys.bind(6, counter_action(&hits));

        gamepad.dispatch(6);
        assert_eq!(
            hits.load(Ordering::Relaxed),
            0,
            "gamepad event must not trigger key binding"
        );

        keys.dispatch(6);
        assert_eq!(hits.load(Ordering::Relaxed), 1);
    }
}

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Virtual key code used by tests (mirrors Win32 `VK_F10`).
pub const VK_F10_TEST: i32 = 0x79;

/// A dispatched input action.
pub type Action = Arc<dyn Fn() + Send + Sync>;

/// Generic action map; kept free of SDL/Win32 types so dispatch logic is
/// unit-testable on every platform.
#[derive(Default)]
pub struct BindingMap<K> {
    actions: HashMap<K, Action>,
}

impl<K: std::hash::Hash + Eq> BindingMap<K> {
    pub fn bind(&mut self, key: K, action: Action) {
        self.actions.insert(key, action);
    }

    pub fn dispatch(&mut self, key: K) {
        if let Some(action) = self.actions.get(&key) {
            action();
        }
    }
}

/// Maps shared between the main-loop event path and (on Windows) the
/// message-hook thread entry point.
#[derive(Default)]
pub struct SharedBindings {
    pub keys: BindingMap<i32>,
    /// Keyed by `SDL_GamepadButton` ordinal (`sdl3::gamepad::Button as i32`).
    pub gamepad: BindingMap<i32>,
}

impl SharedBindings {
    /// Windows-only: invoked from the Win32 message hook.
    #[allow(dead_code)]
    fn dispatch_key_down(bindings: &Arc<Mutex<Self>>, vkey: i32) {
        if let Ok(mut guard) = bindings.lock() {
            guard.keys.dispatch(vkey);
        }
    }

    fn dispatch_gamepad_down(bindings: &Arc<Mutex<Self>>, button: i32) {
        if let Ok(mut guard) = bindings.lock() {
            guard.gamepad.dispatch(button);
        }
    }
}

/// Input manager owning the action maps plus platform global-capture setup.
///
/// Global (background) keyboard capture uses Win32 Raw Input and therefore
/// exists only on Windows; other platforms log a warning at init (parity
/// with the C++ stub). Gamepad bindings work cross-platform via SDL events.
pub struct InputManager {
    bindings: Arc<Mutex<SharedBindings>>,
}

impl Default for InputManager {
    fn default() -> Self {
        Self::new()
    }
}

impl InputManager {
    pub fn new() -> Self {
        Self {
            bindings: Arc::new(Mutex::new(SharedBindings::default())),
        }
    }

    /// Initialize platform capture for `window`.
    pub fn initialize(&mut self, window: &sdl3::video::Window) {
        #[cfg(windows)]
        windows_hook::install(window, Arc::clone(&self.bindings));

        #[cfg(not(windows))]
        {
            let _ = window;
            crate::logger::warning("InputManager: Global keyboard capture requires Windows.");
        }
    }

    /// Bind a global keyboard key (Windows virtual key code, e.g. `VK_F10`).
    pub fn bind_global_key(&mut self, vkey: i32, action: Action) {
        if let Ok(mut guard) = self.bindings.lock() {
            guard.keys.bind(vkey, action);
        }
    }

    /// Bind a global gamepad button.
    pub fn bind_gamepad_button(&mut self, button: sdl3::gamepad::Button, action: Action) {
        if let Ok(mut guard) = self.bindings.lock() {
            guard.gamepad.bind(button as i32, action);
        }
    }

    /// Feed an SDL event into the manager from the main loop.
    pub fn process_event(&self, event: &sdl3::event::Event) {
        if let sdl3::event::Event::ControllerButtonDown { button, .. } = event {
            SharedBindings::dispatch_gamepad_down(&self.bindings, *button as i32);
        }
    }
}

// ---------------------------------------------------------------------------
// Win32 Raw Input backend
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod windows_hook {
    // Win32 API names are kept verbatim for FFI parity.
    #![allow(clippy::upper_case_acronyms)]

    use super::*;
    use sdl3::sys::properties::SDL_GetPointerProperty;
    use sdl3::sys::system::{MSG, SDL_SetWindowsMessageHook};
    use sdl3::sys::video::{SDL_GetWindowProperties, SDL_PROP_WINDOW_WIN32_HWND_POINTER};
    use std::ffi::c_void;

    /// The binding set the message hook dispatches into.
    ///
    /// Installed once during [`InputManager::initialize`]; the hook reads it
    /// on every WM_INPUT. The `Arc` keeps it alive as long as the manager.
    static HOOK_TARGET: std::sync::OnceLock<Arc<Mutex<SharedBindings>>> =
        std::sync::OnceLock::new();

    const WM_INPUT: u32 = 0x00FF;

    unsafe extern "system" {
        fn RegisterRawInputDevices(devices: *const RAWINPUTDEVICE, count: u32, size: u32) -> i32;
        fn GetRawInputData(
            h_raw_input: isize,
            ui_command: u32,
            p_data: *mut u8,
            pcb_size: *mut u32,
            cb_size_header: u32,
        ) -> u32;
    }

    #[derive(Clone, Copy)]
    #[repr(C)]
    struct RAWINPUTDEVICE {
        usage_page: u16,
        usage: u16,
        flags: u32,
        hwnd_target: isize,
    }

    #[derive(Clone, Copy)]
    #[repr(C)]
    struct RAWINPUTHEADER {
        dw_type: u32,
        dw_size: u32,
        h_device: isize,
        w_param: isize,
    }

    #[derive(Clone, Copy)]
    #[repr(C)]
    struct RAWKEYBOARD {
        make_code: u16,
        flags: u16,
        reserved: u16,
        v_key: u16,
        message: u32,
        extra_information: u32,
    }

    #[repr(C)]
    union RawData {
        keyboard: RAWKEYBOARD,
        pad: [u8; 24],
    }

    #[repr(C)]
    struct RAWINPUT {
        header: RAWINPUTHEADER,
        data: RawData,
    }

    const RIM_TYPEKEYBOARD: u32 = 1;
    const RI_KEY_BREAK: u16 = 0x0001;
    const RID_INPUT: u32 = 0x1000_0003;
    const RIDEV_INPUTSINK: u32 = 0x0000_0100;
    const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
    const HID_USAGE_GENERIC_KEYBOARD: u16 = 0x06;

    unsafe extern "C" fn message_hook(_userdata: *mut c_void, msg: *mut MSG) -> bool {
        unsafe {
            if (*msg).message == WM_INPUT {
                handle_raw_input((*msg).lParam);
            }
        }
        true // continue normal SDL processing
    }

    /// SAFETY: `l_param` must be the lParam of the WM_INPUT currently being
    /// processed by the OS window procedure.
    unsafe fn handle_raw_input(l_param: isize) {
        let Some(target) = HOOK_TARGET.get() else {
            return;
        };

        let mut size: u32 = 0;
        unsafe {
            GetRawInputData(
                l_param,
                RID_INPUT,
                std::ptr::null_mut(),
                &mut size,
                std::mem::size_of::<RAWINPUTHEADER>() as u32,
            );
        }
        if size == 0 || size as usize > 1024 {
            return;
        }

        let mut buffer = [0u8; 1024];
        let got = unsafe {
            GetRawInputData(
                l_param,
                RID_INPUT,
                buffer.as_mut_ptr(),
                &mut size,
                std::mem::size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if got != size {
            return;
        }

        let raw = unsafe { &*(buffer.as_ptr().cast::<RAWINPUT>()) };
        if raw.header.dw_type != RIM_TYPEKEYBOARD {
            return;
        }
        // Key-down only: break bit clear (C++ `Flags & RI_KEY_BREAK == 0`).
        let keyboard = unsafe { raw.data.keyboard };
        if keyboard.flags & RI_KEY_BREAK == 0 {
            SharedBindings::dispatch_key_down(target, keyboard.v_key as i32);
        }
    }

    /// Register the keyboard raw-input sink and install the SDL message hook.
    pub(super) fn install(window: &sdl3::video::Window, bindings: Arc<Mutex<SharedBindings>>) {
        let props = unsafe { SDL_GetWindowProperties(window.raw()) };
        let hwnd = unsafe {
            SDL_GetPointerProperty(
                props,
                SDL_PROP_WINDOW_WIN32_HWND_POINTER,
                std::ptr::null_mut(),
            )
        };
        if hwnd.is_null() {
            crate::logger::error("InputManager: Failed to get HWND from SDL_Window");
            return;
        }

        let rid = RAWINPUTDEVICE {
            usage_page: HID_USAGE_PAGE_GENERIC,
            usage: HID_USAGE_GENERIC_KEYBOARD,
            flags: RIDEV_INPUTSINK,
            hwnd_target: hwnd as isize,
        };

        let ok = unsafe {
            RegisterRawInputDevices(&rid, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32)
        };
        if ok == 0 {
            crate::logger::error("InputManager: Failed to register Raw Input Devices");
        } else {
            crate::logger::info("InputManager: Raw Input Devices registered successfully.");
        }

        let _ = HOOK_TARGET.set(bindings);
        unsafe {
            SDL_SetWindowsMessageHook(Some(message_hook), std::ptr::null_mut());
        }
    }
}
