#![windows_subsystem = "windows"]

mod audio;
mod config;
mod hook;
mod i18n;
mod osd;
mod startup;
mod taskbar;
mod tray;
mod updater;

use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    WPARAM,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, TranslateMessage, MB_ICONINFORMATION,
    MB_OK, MSG, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP,
    WNDCLASSW,
};

use audio::{adjust_volume, AudioActionResult};
use config::AppConfig;
use hook::{MouseHook, WM_APP_TASKBAR_SCROLL};
use i18n::{strings, Language};
use osd::VolumeOsd;
use taskbar::identify_taskbar_target;
use tray::{
    TrayIcon, CMD_CHECK_UPDATES, CMD_EXIT, CMD_LANG_EN, CMD_LANG_TR, CMD_STEP_10, CMD_STEP_2,
    CMD_STEP_4, CMD_STEP_5, CMD_TOGGLE_ENABLED, CMD_TOGGLE_STARTUP, WM_APP_TRAY,
};
use updater::{check_for_updates_async, cleanup_old_exe, WM_APP_QUIT};

const APP_CLASS_NAME: &str = "TaskbarVolumeManagerMainWindow";
const SINGLE_INSTANCE_MUTEX: &str = "Local\\TaskbarVolumeManager_SingleInstance";
const WM_APP_OSD_UPDATE: u32 = WM_APP + 20;

struct ScrollJob {
    pt: POINT,
    delta_notches: f32,
    step_percent: u8,
    master_label: &'static str,
}

struct OsdUpdate {
    pt: POINT,
    is_app_target: bool,
    result: AudioActionResult,
}

struct AppState {
    config: AppConfig,
    tray: TrayIcon,
    hook: MouseHook,
    osd: VolumeOsd,
    job_tx: Sender<ScrollJob>,
    pending_osd: Arc<Mutex<Option<OsdUpdate>>>,
    wm_taskbar_created: u32,
}

thread_local! {
    static APP_STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn log_error(msg: &str) {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let mut path = std::path::PathBuf::from(appdata);
        path.push("TaskbarVolumeManager");
        let _ = std::fs::create_dir_all(&path);
        path.push("error.log");
        let _ = std::fs::write(path, format!("{msg}\n"));
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        log_error(&format!("PANIC: {info}"));
    }));

    let is_restarting = std::env::args().any(|a| a == "--restarting");
    let mutex_name = to_wide(SINGLE_INSTANCE_MUTEX);

    // Wait briefly for the previous instance to exit when restarting after an update.
    let mut mutex_handle = None;
    let max_attempts = if is_restarting { 20 } else { 1 };
    for _ in 0..max_attempts {
        if let Ok(handle) = unsafe { CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())) } {
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                if is_restarting {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    continue;
                }
                let cfg = AppConfig::load();
                let s = strings(cfg.language);
                let title = to_wide(s.update_title);
                let text = to_wide(s.already_running);
                unsafe {
                    MessageBoxW(
                        None,
                        PCWSTR(text.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                return;
            }
            mutex_handle = Some(handle);
            break;
        }
        break;
    }

    cleanup_old_exe();
    run_app();

    if let Some(handle) = mutex_handle {
        unsafe {
            let _ = CloseHandle(handle);
        }
    }
}

fn run_app() {
    let config = AppConfig::load();

    let hinstance: HINSTANCE = unsafe {
        GetModuleHandleW(None)
            .map(HINSTANCE::from)
            .unwrap_or_default()
    };

    let class_wide = to_wide(APP_CLASS_NAME);
    let taskbar_created_wide = to_wide("TaskbarCreated");

    let hwnd = unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(class_wide.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        match CreateWindowExW(
            Default::default(),
            PCWSTR(class_wide.as_ptr()),
            PCWSTR::null(),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                log_error(&format!("CreateWindowExW(main) failed: {e}"));
                return;
            }
        }
    };

    let wm_taskbar_created = unsafe { RegisterWindowMessageW(PCWSTR(taskbar_created_wide.as_ptr())) };
    let tray = TrayIcon::new(hwnd, config.enabled, config.language);
    let hook = match MouseHook::install(hinstance, hwnd, config.enabled) {
        Ok(h) => h,
        Err(e) => {
            log_error(&format!("MouseHook::install failed: {e}"));
            return;
        }
    };
    let osd = match VolumeOsd::new(hinstance) {
        Ok(o) => o,
        Err(e) => {
            log_error(&format!("VolumeOsd::new failed: {e}"));
            return;
        }
    };

    let (job_tx, job_rx) = mpsc::channel::<ScrollJob>();
    let pending_osd: Arc<Mutex<Option<OsdUpdate>>> = Arc::new(Mutex::new(None));

    // Worker thread handles UI Automation and WASAPI calls off the UI/hook thread.
    let worker_osd = Arc::clone(&pending_osd);
    let hwnd_raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }

        let uia: Option<IUIAutomation> =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };

        while let Ok(first_job) = job_rx.recv() {
            let mut total_notches = first_job.delta_notches;
            let mut latest_pt = first_job.pt;
            let mut step_percent = first_job.step_percent;
            let mut master_label = first_job.master_label;

            while let Ok(extra) = job_rx.try_recv() {
                total_notches += extra.delta_notches;
                latest_pt = extra.pt;
                step_percent = extra.step_percent;
                master_label = extra.master_label;
            }

            let target = match &uia {
                Some(automation) => identify_taskbar_target(automation, latest_pt),
                None => taskbar::TaskbarTarget::EmptySpace,
            };

            let is_app_target = matches!(target, taskbar::TaskbarTarget::AppButton { .. });
            let delta = (total_notches * (step_percent as f32)) / 100.0;
            let result = adjust_volume(&target, delta, master_label);

            if let Ok(mut slot) = worker_osd.lock() {
                *slot = Some(OsdUpdate {
                    pt: latest_pt,
                    is_app_target,
                    result,
                });
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut _),
                    WM_APP_OSD_UPDATE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }

        unsafe {
            CoUninitialize();
        }
    });

    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(AppState {
            config,
            tray,
            hook,
            osd,
            job_tx,
            pending_osd,
            wm_taskbar_created,
        });
    });

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    APP_STATE.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Re-add the tray icon if explorer.exe restarts.
    let is_taskbar_created = APP_STATE.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|s| s.wm_taskbar_created != 0 && msg == s.wm_taskbar_created)
    });
    if is_taskbar_created {
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.tray.add(state.config.enabled, state.config.language);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_APP_TASKBAR_SCROLL => {
            let raw_delta = (wparam.0 & 0xFFFF) as u16 as i16;
            let delta_notches = (raw_delta as f32) / 120.0;
            let packed = lparam.0 as u32;
            let x = (packed & 0xFFFF) as u16 as i16 as i32;
            let y = ((packed >> 16) & 0xFFFF) as u16 as i16 as i32;

            APP_STATE.with(|cell| {
                if let Some(state) = cell.borrow().as_ref() {
                    if state.config.enabled {
                        let s = strings(state.config.language);
                        let _ = state.job_tx.send(ScrollJob {
                            pt: POINT { x, y },
                            delta_notches,
                            step_percent: state.config.volume_step,
                            master_label: s.master_volume,
                        });
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_OSD_UPDATE => {
            APP_STATE.with(|cell| {
                if let Some(state) = cell.borrow().as_ref() {
                    let update = state.pending_osd.lock().ok().and_then(|mut g| g.take());
                    if let Some(upd) = update {
                        let s = strings(state.config.language);
                        match upd.result {
                            AudioActionResult::Adjusted {
                                label,
                                volume_percent,
                                muted,
                            } => {
                                let val_text = if muted {
                                    s.muted.to_string()
                                } else {
                                    format!("{}%", volume_percent)
                                };
                                state.osd.show(
                                    upd.pt,
                                    upd.is_app_target,
                                    label,
                                    val_text,
                                    Some(volume_percent),
                                    muted,
                                );
                            }
                            AudioActionResult::NoAudioSession { label } => {
                                state.osd.show(
                                    upd.pt,
                                    upd.is_app_target,
                                    label,
                                    s.no_audio.to_string(),
                                    None,
                                    true,
                                );
                            }
                            AudioActionResult::Error => {}
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let tray_event = (lparam.0 as u32) & 0xFFFF;
            match tray_event {
                WM_LBUTTONUP => {
                    APP_STATE.with(|cell| {
                        if let Some(state) = cell.borrow_mut().as_mut() {
                            state.config.enabled = !state.config.enabled;
                            state.hook.set_enabled(state.config.enabled);
                            state.tray.update(state.config.enabled, state.config.language);
                            state.config.save();
                        }
                    });
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    // Snapshot config so APP_STATE isn't borrowed during TrackPopupMenu's modal loop.
                    let cfg_snapshot = APP_STATE.with(|cell| {
                        cell.borrow().as_ref().map(|state| state.config.clone())
                    });
                    if let Some(cfg) = cfg_snapshot {
                        let startup_on = startup::is_startup_enabled();
                        TrayIcon::show_context_menu(hwnd, &cfg, startup_on);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            let mut should_quit = false;

            APP_STATE.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    match cmd {
                        CMD_TOGGLE_ENABLED => {
                            state.config.enabled = !state.config.enabled;
                            state.hook.set_enabled(state.config.enabled);
                            state.tray.update(state.config.enabled, state.config.language);
                            state.config.save();
                        }
                        CMD_TOGGLE_STARTUP => {
                            let current = startup::is_startup_enabled();
                            startup::set_startup_enabled(!current);
                        }
                        CMD_LANG_EN => {
                            state.config.language = Language::English;
                            state.tray.update(state.config.enabled, state.config.language);
                            state.config.save();
                        }
                        CMD_LANG_TR => {
                            state.config.language = Language::Turkish;
                            state.tray.update(state.config.enabled, state.config.language);
                            state.config.save();
                        }
                        CMD_STEP_2 => {
                            state.config.volume_step = 2;
                            state.config.save();
                        }
                        CMD_STEP_4 => {
                            state.config.volume_step = 4;
                            state.config.save();
                        }
                        CMD_STEP_5 => {
                            state.config.volume_step = 5;
                            state.config.save();
                        }
                        CMD_STEP_10 => {
                            state.config.volume_step = 10;
                            state.config.save();
                        }
                        CMD_CHECK_UPDATES => {
                            check_for_updates_async(hwnd, state.config.language);
                        }
                        CMD_EXIT => {
                            should_quit = true;
                        }
                        _ => {}
                    }
                }
            });

            if should_quit {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_APP_QUIT | WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
