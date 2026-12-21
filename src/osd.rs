use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, DrawTextW,
    EndPaint, FillRect, GetDC, GetDeviceCaps, GetMonitorInfoW, InvalidateRect, MonitorFromPoint,
    ReleaseDC, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DEFAULT_QUALITY, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_SEMIBOLD, HFONT, LOGPIXELSY, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, GetClassNameW, GetWindowRect,
    IsWindowVisible, KillTimer, RegisterClassW, SetLayeredWindowAttributes, SetTimer, SetWindowPos,
    ShowWindow, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const OSD_CLASS_NAME: &str = "TaskbarVolumeManagerOSD";
const OSD_WIDTH: i32 = 248;
const OSD_HEIGHT: i32 = 58;
const OSD_HIDE_TIMER_ID: usize = 1;
const OSD_HIDE_DELAY_MS: u32 = 1200;

// #E25CFF in Win32 COLORREF (0x00BBGGRR)
const ACCENT_COLORREF: COLORREF = COLORREF(0x00FF5CE2);

#[derive(Default, Clone)]
struct OsdState {
    title: String,
    value_text: String,
    percent: Option<u8>,
    muted: bool,
}

thread_local! {
    static OSD_STATE: RefCell<OsdState> = RefCell::new(OsdState::default());
    static OSD_FONT: RefCell<HFONT> = RefCell::new(HFONT::default());
}

pub struct VolumeOsd {
    hwnd: HWND,
}

impl VolumeOsd {
    pub fn new(hinstance: HINSTANCE) -> windows::core::Result<Self> {
        let class_wide: Vec<u16> = OsStr::new(OSD_CLASS_NAME)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(osd_wnd_proc),
                hInstance: hinstance,
                lpszClassName: PCWSTR(class_wide.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                PCWSTR(class_wide.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                OSD_WIDTH,
                OSD_HEIGHT,
                None,
                None,
                hinstance,
                None,
            )?;

            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 238, LWA_ALPHA);
            let rgn = CreateRoundRectRgn(0, 0, OSD_WIDTH + 1, OSD_HEIGHT + 1, 14, 14);
            let _ = SetWindowRgn(hwnd, rgn, true);

            let font_name: Vec<u16> = OsStr::new("Segoe UI")
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let font = CreateFontW(
                16,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                DEFAULT_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                PCWSTR(font_name.as_ptr()),
            );
            OSD_FONT.with(|f| *f.borrow_mut() = font);

            Ok(Self { hwnd })
        }
    }

    pub fn show(
        &self,
        anchor_pt: POINT,
        is_app_target: bool,
        title: String,
        value_text: String,
        percent: Option<u8>,
        muted: bool,
    ) {
        OSD_STATE.with(|s| {
            let mut state = s.borrow_mut();
            state.title = title;
            state.value_text = value_text;
            state.percent = percent;
            state.muted = muted;
        });

        unsafe {
            let hmon = MonitorFromPoint(anchor_pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (x, y) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                let work = mi.rcWork;
                let margin = 10;
                let desired_x = anchor_pt.x - OSD_WIDTH / 2;
                let clamped_x = desired_x
                    .max(work.left + margin)
                    .min(work.right - OSD_WIDTH - margin);

                let dpi = {
                    let hdc = GetDC(None);
                    let d = if !hdc.is_invalid() {
                        let v = GetDeviceCaps(hdc, LOGPIXELSY);
                        ReleaseDC(None, hdc);
                        v
                    } else {
                        96
                    };
                    d.max(96)
                };
                // Leave room for the taskbar thumbnail preview (~225 logical px) when over an app icon.
                let preview_clearance = (225 * dpi) / 96;

                let desired_y = if anchor_pt.y >= work.bottom {
                    if is_app_target {
                        let fallback_y = work.bottom - preview_clearance - OSD_HEIGHT - margin;
                        let thumb_y = find_taskbar_thumbnail_rect(anchor_pt, work)
                            .map(|thumb| thumb.top - OSD_HEIGHT - margin)
                            .unwrap_or(fallback_y);
                        thumb_y.min(fallback_y).max(work.top + margin)
                    } else {
                        work.bottom - OSD_HEIGHT - margin
                    }
                } else if anchor_pt.y <= work.top {
                    if is_app_target {
                        let fallback_y = work.top + preview_clearance + margin;
                        let thumb_y = find_taskbar_thumbnail_rect(anchor_pt, work)
                            .map(|thumb| thumb.bottom + margin)
                            .unwrap_or(fallback_y);
                        thumb_y.max(fallback_y).min(work.bottom - OSD_HEIGHT - margin)
                    } else {
                        work.top + margin
                    }
                } else {
                    (anchor_pt.y - OSD_HEIGHT / 2)
                        .max(work.top + margin)
                        .min(work.bottom - OSD_HEIGHT - margin)
                };
                (clamped_x, desired_y)
            } else {
                (anchor_pt.x - OSD_WIDTH / 2, anchor_pt.y - OSD_HEIGHT - 16)
            };

            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                OSD_WIDTH,
                OSD_HEIGHT,
                SWP_NOACTIVATE,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(self.hwnd, None, true);
            let _ = KillTimer(self.hwnd, OSD_HIDE_TIMER_ID);
            let _ = SetTimer(self.hwnd, OSD_HIDE_TIMER_ID, OSD_HIDE_DELAY_MS, None);
        }
    }
}

impl Drop for VolumeOsd {
    fn drop(&mut self) {
        unsafe {
            if !self.hwnd.0.is_null() {
                let _ = KillTimer(self.hwnd, OSD_HIDE_TIMER_ID);
                let _ = DestroyWindow(self.hwnd);
            }
            OSD_FONT.with(|f| {
                let font = *f.borrow();
                if !font.is_invalid() {
                    let _ = DeleteObject(font);
                }
            });
        }
    }
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER if wparam.0 == OSD_HIDE_TIMER_ID => {
            let _ = KillTimer(hwnd, OSD_HIDE_TIMER_ID);
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);

            let bg_brush = CreateSolidBrush(COLORREF(0x0026161B));
            let full_rc = RECT {
                left: 0,
                top: 0,
                right: OSD_WIDTH,
                bottom: OSD_HEIGHT,
            };
            FillRect(hdc, &full_rc, bg_brush);
            let _ = DeleteObject(bg_brush);

            let accent_strip_brush = CreateSolidBrush(ACCENT_COLORREF);
            let strip_rc = RECT {
                left: 0,
                top: 0,
                right: OSD_WIDTH,
                bottom: 2,
            };
            FillRect(hdc, &strip_rc, accent_strip_brush);
            let _ = DeleteObject(accent_strip_brush);

            let state = OSD_STATE.with(|s| s.borrow().clone());
            let font = OSD_FONT.with(|f| *f.borrow());
            let old_font = if !font.is_invalid() {
                Some(SelectObject(hdc, font))
            } else {
                None
            };

            SetBkMode(hdc, TRANSPARENT);

            // Skip DrawTextW on empty strings (empty Vec pointer is non-null 0x2).
            if !state.title.is_empty() {
                SetTextColor(hdc, COLORREF(0x00F5F5F5));
                let mut title_wide: Vec<u16> = OsStr::new(&state.title).encode_wide().collect();
                let mut title_rc = RECT {
                    left: 14,
                    top: 10,
                    right: OSD_WIDTH - 76,
                    bottom: 30,
                };
                DrawTextW(
                    hdc,
                    &mut title_wide,
                    &mut title_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }

            if !state.value_text.is_empty() {
                let val_color = if state.percent.is_some() && !state.muted {
                    ACCENT_COLORREF
                } else {
                    COLORREF(0x009E9E9E)
                };
                SetTextColor(hdc, val_color);
                let mut val_wide: Vec<u16> = OsStr::new(&state.value_text).encode_wide().collect();
                let mut val_rc = RECT {
                    left: OSD_WIDTH - 74,
                    top: 10,
                    right: OSD_WIDTH - 14,
                    bottom: 30,
                };
                DrawTextW(
                    hdc,
                    &mut val_wide,
                    &mut val_rc,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }

            let bar_left = 14;
            let bar_right = OSD_WIDTH - 14;
            let bar_top = 38;
            let bar_bottom = 45;
            let track_rc = RECT {
                left: bar_left,
                top: bar_top,
                right: bar_right,
                bottom: bar_bottom,
            };
            let track_brush = CreateSolidBrush(COLORREF(0x00443B3B));
            FillRect(hdc, &track_rc, track_brush);
            let _ = DeleteObject(track_brush);

            if let Some(pct) = state.percent {
                let pct = pct.min(100) as i32;
                let fill_width = ((bar_right - bar_left) * pct) / 100;
                if fill_width > 0 {
                    let fill_rc = RECT {
                        left: bar_left,
                        top: bar_top,
                        right: bar_left + fill_width,
                        bottom: bar_bottom,
                    };
                    let fill_color = if state.muted {
                        COLORREF(0x00777777)
                    } else {
                        ACCENT_COLORREF
                    };
                    let fill_brush = CreateSolidBrush(fill_color);
                    FillRect(hdc, &fill_rc, fill_brush);
                    let _ = DeleteObject(fill_brush);
                }
            }

            if let Some(prev) = old_font {
                SelectObject(hdc, prev);
            }

            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

struct ThumbnailSearch {
    anchor_pt: POINT,
    work: RECT,
    found: Option<RECT>,
}

fn find_taskbar_thumbnail_rect(anchor_pt: POINT, work: RECT) -> Option<RECT> {
    let mut state = ThumbnailSearch {
        anchor_pt,
        work,
        found: None,
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_thumbnail_proc),
            LPARAM(&mut state as *mut ThumbnailSearch as isize),
        );
    }
    state.found
}

unsafe extern "system" fn enum_thumbnail_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut ThumbnailSearch);
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    let mut buf = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut buf) as usize;
    if len == 0 {
        return BOOL(1);
    }
    let class_name = String::from_utf16_lossy(&buf[..len]);

    let is_thumb_class = class_name == "TaskListThumbnailWnd"
        || class_name == "XamlExplorerHostIslandWindow"
        || class_name == "Xaml_WindowedPopupClass";
    if !is_thumb_class {
        return BOOL(1);
    }

    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_err() {
        return BOOL(1);
    }

    let width = rc.right - rc.left;
    let height = rc.bottom - rc.top;
    if width < 40 || height < 40 || height > 450 {
        return BOOL(1);
    }

    let near_x = state.anchor_pt.x >= rc.left - 80 && state.anchor_pt.x <= rc.right + 80;
    let near_bottom = (rc.bottom - state.work.bottom).abs() <= 60;
    let near_top = (rc.top - state.work.top).abs() <= 60;

    if near_x && (near_bottom || near_top) {
        state.found = Some(rc);
        return BOOL(0);
    }

    BOOL(1)
}
