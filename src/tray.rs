use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP,
};

use crate::config::AppConfig;
use crate::i18n::{strings, Language};

pub const WM_APP_TRAY: u32 = WM_APP + 1;

pub const CMD_TOGGLE_ENABLED: usize = 1001;
pub const CMD_TOGGLE_STARTUP: usize = 1002;
pub const CMD_LANG_EN: usize = 1003;
pub const CMD_LANG_TR: usize = 1004;
pub const CMD_STEP_2: usize = 1010;
pub const CMD_STEP_4: usize = 1011;
pub const CMD_STEP_5: usize = 1012;
pub const CMD_STEP_10: usize = 1013;
pub const CMD_CHECK_UPDATES: usize = 1020;
pub const CMD_EXIT: usize = 1099;

const TRAY_ICON_ID: u32 = 1;

pub struct TrayIcon {
    hwnd: HWND,
    icon_active: HICON,
    icon_paused: HICON,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, enabled: bool, lang: Language) -> Self {
        let icon_active = create_speaker_icon(true);
        let icon_paused = create_speaker_icon(false);
        let mut tray = Self {
            hwnd,
            icon_active,
            icon_paused,
            added: false,
        };
        tray.add(enabled, lang);
        tray
    }

    pub fn add(&mut self, enabled: bool, lang: Language) {
        let nid = self.build_nid(enabled, lang);
        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        }
    }

    pub fn update(&mut self, enabled: bool, lang: Language) {
        if !self.added {
            self.add(enabled, lang);
            return;
        }
        let nid = self.build_nid(enabled, lang);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_context_menu(hwnd: HWND, config: &AppConfig, startup_enabled: bool) {
        let s = strings(config.language);

        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };

            let status_text = if config.enabled {
                s.status_enabled
            } else {
                s.status_disabled
            };
            append_item(menu, MF_STRING | MF_GRAYED, 0, status_text);

            let toggle_text = if config.enabled {
                s.menu_disable
            } else {
                s.menu_enable
            };
            append_item(menu, MF_STRING, CMD_TOGGLE_ENABLED, toggle_text);

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let startup_flags = if startup_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            append_item(menu, startup_flags, CMD_TOGGLE_STARTUP, s.menu_startup);

            if let Ok(step_menu) = CreatePopupMenu() {
                for (step, cmd) in [
                    (2u8, CMD_STEP_2),
                    (4u8, CMD_STEP_4),
                    (5u8, CMD_STEP_5),
                    (10u8, CMD_STEP_10),
                ] {
                    let flags = if config.volume_step == step {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    };
                    append_item(step_menu, flags, cmd, &format!("{}%", step));
                }
                append_item(menu, MF_POPUP, step_menu.0 as usize, s.menu_step);
            }

            if let Ok(lang_menu) = CreatePopupMenu() {
                let en_flags = if config.language == Language::English {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let tr_flags = if config.language == Language::Turkish {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                append_item(lang_menu, en_flags, CMD_LANG_EN, s.menu_lang_en);
                append_item(lang_menu, tr_flags, CMD_LANG_TR, s.menu_lang_tr);
                append_item(menu, MF_POPUP, lang_menu.0 as usize, s.menu_language);
            }

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            append_item(menu, MF_STRING, CMD_CHECK_UPDATES, s.menu_check_updates);
            append_item(menu, MF_STRING, CMD_EXIT, s.menu_exit);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
        }
    }

    fn build_nid(&self, enabled: bool, lang: Language) -> NOTIFYICONDATAW {
        let s = strings(lang);
        let tip = if enabled {
            s.tooltip_enabled
        } else {
            s.tooltip_disabled
        };

        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: if enabled {
                self.icon_active
            } else {
                self.icon_paused
            },
            ..Default::default()
        };

        let wide_tip: Vec<u16> = OsStr::new(tip).encode_wide().collect();
        let copy_len = wide_tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..copy_len].copy_from_slice(&wide_tip[..copy_len]);
        nid
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.added {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: TRAY_ICON_ID,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !self.icon_active.is_invalid() {
                let _ = DestroyIcon(self.icon_active);
            }
            if !self.icon_paused.is_invalid() {
                let _ = DestroyIcon(self.icon_paused);
            }
        }
    }
}

unsafe fn append_item(
    menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id: usize,
    text: &str,
) {
    let wide: Vec<u16> = OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let _ = AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()));
}

fn create_speaker_icon(active: bool) -> HICON {
    const SIZE: usize = 32;
    let mut pixels = vec![0u32; SIZE * SIZE];

    let speaker_color: u32 = if active { 0xFFE25CFF } else { 0xFF8A8A8A };
    let wave_color: u32 = 0xFFF5C6FF;
    let slash_color: u32 = 0xFFFF5555;

    let mut set_px = |x: i32, y: i32, color: u32| {
        if x >= 0 && x < SIZE as i32 && y >= 0 && y < SIZE as i32 {
            pixels[(y as usize) * SIZE + (x as usize)] = color;
        }
    };

    for y in 11..=20 {
        for x in 4..=9 {
            set_px(x, y, speaker_color);
        }
    }

    for x in 10..=16 {
        let expand = x - 9;
        let top = (11 - expand).max(4);
        let bottom = (20 + expand).min(27);
        for y in top..=bottom {
            set_px(x, y, speaker_color);
        }
    }

    if active {
        let cx = 16.0_f32;
        let cy = 15.5_f32;
        for y in 4..28 {
            for x in 18..30 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dy.abs() <= dx * 1.1
                    && ((dist >= 4.2 && dist <= 6.0) || (dist >= 8.5 && dist <= 10.3))
                {
                    set_px(x, y, wave_color);
                }
            }
        }
    } else {
        for i in 4..28 {
            for t in -1..=1 {
                set_px(i, i + t, slash_color);
            }
        }
    }

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE as i32,
                biHeight: -(SIZE as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(hbm_color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
        }

        let mask_bytes = vec![0u8; (SIZE * SIZE) / 8];
        let hbm_mask = CreateBitmap(
            SIZE as i32,
            SIZE as i32,
            1,
            1,
            Some(mask_bytes.as_ptr() as *const _),
        );

        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&info).unwrap_or_default();

        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        icon
    }
}
