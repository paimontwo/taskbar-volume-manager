use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, MSLLHOOKSTRUCT,
    WH_MOUSE_LL, WM_APP, WM_MOUSEWHEEL,
};

use crate::taskbar::is_point_on_taskbar;

pub const WM_APP_TASKBAR_SCROLL: u32 = WM_APP + 10;

static HOOK_ENABLED: AtomicBool = AtomicBool::new(true);
static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);

pub struct MouseHook {
    handle: HHOOK,
}

impl MouseHook {
    pub fn install(
        hinstance: HINSTANCE,
        target_hwnd: HWND,
        enabled: bool,
    ) -> windows::core::Result<Self> {
        TARGET_HWND.store(target_hwnd.0 as isize, Ordering::Relaxed);
        HOOK_ENABLED.store(enabled, Ordering::Relaxed);
        let handle =
            unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), hinstance, 0)? };
        Ok(Self { handle })
    }

    pub fn set_enabled(&self, enabled: bool) {
        HOOK_ENABLED.store(enabled, Ordering::Relaxed);
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        if !self.handle.0.is_null() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.handle);
            }
        }
    }
}

// Keep the hook callback non-blocking; actual COM/audio work runs on the worker thread.
unsafe extern "system" fn low_level_mouse_proc(
    n_code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if n_code >= 0 && wparam.0 as u32 == WM_MOUSEWHEEL && HOOK_ENABLED.load(Ordering::Relaxed) {
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        if is_point_on_taskbar(info.pt) {
            let hwnd_raw = TARGET_HWND.load(Ordering::Relaxed);
            if hwnd_raw != 0 {
                let delta = ((info.mouseData >> 16) & 0xFFFF) as u16;
                let packed_pt = (((info.pt.y as i16 as u16) as u32) << 16)
                    | ((info.pt.x as i16 as u16) as u32);
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut _),
                    WM_APP_TASKBAR_SCROLL,
                    WPARAM(delta as usize),
                    LPARAM(packed_pt as isize),
                );
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, n_code, wparam, lparam)
}
