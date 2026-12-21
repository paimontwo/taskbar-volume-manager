use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

use crate::taskbar::TaskbarTarget;

#[derive(Debug, Clone)]
pub enum AudioActionResult {
    Adjusted {
        label: String,
        volume_percent: u8,
        muted: bool,
    },
    NoAudioSession {
        label: String,
    },
    Error,
}

pub fn adjust_volume(target: &TaskbarTarget, delta: f32, master_label: &str) -> AudioActionResult {
    let Some(device) = get_default_render_device() else {
        return AudioActionResult::Error;
    };

    match target {
        TaskbarTarget::EmptySpace => adjust_master_volume(&device, delta, master_label),
        TaskbarTarget::AppButton {
            display_name,
            clean_name,
            automation_id,
        } => adjust_app_volume(&device, display_name, clean_name, automation_id, delta),
    }
}

fn get_default_render_device() -> Option<IMMDevice> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()
    }
}

fn adjust_master_volume(device: &IMMDevice, delta: f32, master_label: &str) -> AudioActionResult {
    unsafe {
        let Ok(endpoint) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return AudioActionResult::Error;
        };
        let Ok(current) = endpoint.GetMasterVolumeLevelScalar() else {
            return AudioActionResult::Error;
        };
        let next = (current + delta).clamp(0.0, 1.0);
        if endpoint
            .SetMasterVolumeLevelScalar(next, std::ptr::null())
            .is_err()
        {
            return AudioActionResult::Error;
        }
        if delta > 0.0 {
            let _ = endpoint.SetMute(false, std::ptr::null());
        }
        let muted = endpoint.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        AudioActionResult::Adjusted {
            label: master_label.to_string(),
            volume_percent: (next * 100.0).round() as u8,
            muted,
        }
    }
}

struct AppAudioGroup {
    exe_stem_lower: String,
    exe_path_lower: String,
    friendly_name: String,
    pids: HashSet<u32>,
    sessions: Vec<ISimpleAudioVolume>,
}

fn adjust_app_volume(
    device: &IMMDevice,
    display_name: &str,
    clean_name: &str,
    automation_id: &str,
    delta: f32,
) -> AudioActionResult {
    let groups = collect_audio_groups(device);
    if groups.is_empty() {
        return AudioActionResult::NoAudioSession {
            label: display_name.to_string(),
        };
    }

    let active_pids: HashSet<u32> = groups.iter().flat_map(|g| g.pids.iter().copied()).collect();
    let window_titles = collect_window_titles_for_pids(&active_pids);

    let mut best_idx: Option<usize> = None;
    let mut best_score: i32 = 0;

    for (idx, group) in groups.iter().enumerate() {
        let score = score_group(group, clean_name, automation_id, &window_titles);
        if score > best_score {
            best_score = score;
            best_idx = Some(idx);
        }
    }

    let Some(idx) = best_idx.filter(|_| best_score >= 40) else {
        return AudioActionResult::NoAudioSession {
            label: display_name.to_string(),
        };
    };

    let group = &groups[idx];
    let Some(first) = group.sessions.first() else {
        return AudioActionResult::NoAudioSession {
            label: display_name.to_string(),
        };
    };

    unsafe {
        let Ok(current) = first.GetMasterVolume() else {
            return AudioActionResult::Error;
        };
        let next = (current + delta).clamp(0.0, 1.0);

        for session in &group.sessions {
            let _ = session.SetMasterVolume(next, std::ptr::null());
            if delta > 0.0 {
                let _ = session.SetMute(false, std::ptr::null());
            }
        }

        let muted = first.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let label = if !display_name.is_empty() {
            display_name.to_string()
        } else {
            group.friendly_name.clone()
        };

        AudioActionResult::Adjusted {
            label,
            volume_percent: (next * 100.0).round() as u8,
            muted,
        }
    }
}

// Group active WASAPI sessions by executable name so multi-process apps adjust together.
fn collect_audio_groups(device: &IMMDevice) -> Vec<AppAudioGroup> {
    let mut by_exe: HashMap<String, AppAudioGroup> = HashMap::new();

    unsafe {
        let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return Vec::new();
        };
        let Ok(enumerator) = manager.GetSessionEnumerator() else {
            return Vec::new();
        };
        let Ok(count) = enumerator.GetCount() else {
            return Vec::new();
        };

        for i in 0..count {
            let Ok(control) = enumerator.GetSession(i) else {
                continue;
            };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = control2.GetProcessId() else {
                continue;
            };
            if pid == 0 {
                continue;
            }
            let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                continue;
            };

            let Some(exe_path) = get_process_exe_path(pid) else {
                continue;
            };
            let exe_stem = Path::new(&exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if exe_stem.is_empty() {
                continue;
            }

            let key = exe_stem.to_lowercase();
            let entry = by_exe.entry(key.clone()).or_insert_with(|| {
                let friendly = get_exe_friendly_name(&exe_path).unwrap_or_else(|| exe_stem.clone());
                AppAudioGroup {
                    exe_stem_lower: key,
                    exe_path_lower: exe_path.to_lowercase(),
                    friendly_name: friendly,
                    pids: HashSet::new(),
                    sessions: Vec::new(),
                }
            });
            entry.pids.insert(pid);
            entry.sessions.push(volume);
        }
    }

    by_exe.into_values().collect()
}

fn score_group(
    group: &AppAudioGroup,
    clean_name: &str,
    automation_id: &str,
    window_titles: &HashMap<u32, Vec<String>>,
) -> i32 {
    let mut score = 0;

    let clean_lower = clean_name.to_lowercase();
    let friendly_lower = group.friendly_name.to_lowercase();
    let appid_raw = automation_id
        .strip_prefix("Appid:")
        .unwrap_or(automation_id)
        .trim()
        .to_lowercase();

    // AppID / executable path match
    if !appid_raw.is_empty() {
        if appid_raw == group.exe_path_lower || appid_raw == group.exe_stem_lower {
            score = score.max(100);
        } else if appid_raw.ends_with(&format!("\\{}.exe", group.exe_stem_lower)) {
            score = score.max(100);
        } else if appid_raw.contains(&group.exe_stem_lower) && group.exe_stem_lower.len() >= 3 {
            score = score.max(85);
        } else if !friendly_lower.is_empty() && appid_raw.contains(&friendly_lower) {
            score = score.max(80);
        }
    }

    // Window title / PE version metadata match
    if !clean_lower.is_empty() {
        for pid in &group.pids {
            if let Some(titles) = window_titles.get(pid) {
                for title in titles {
                    let t = title.to_lowercase();
                    if t == clean_lower {
                        score = score.max(95);
                    } else if t.contains(&clean_lower) || clean_lower.contains(&t) {
                        score = score.max(85);
                    }
                }
            }
        }

        if clean_lower == friendly_lower || clean_lower == group.exe_stem_lower {
            score = score.max(90);
        } else if !friendly_lower.is_empty()
            && (clean_lower.contains(&friendly_lower) || friendly_lower.contains(&clean_lower))
        {
            score = score.max(75);
        } else if group.exe_stem_lower.len() >= 3
            && (clean_lower.contains(&group.exe_stem_lower)
                || group.exe_stem_lower.contains(&clean_lower))
        {
            score = score.max(70);
        } else {
            let clean_tokens: Vec<&str> = clean_lower
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.len() >= 3)
                .collect();
            let friendly_tokens: Vec<&str> = friendly_lower
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.len() >= 3)
                .collect();

            let shared = clean_tokens
                .iter()
                .filter(|w| friendly_tokens.contains(w) || group.exe_stem_lower.contains(**w))
                .count();
            if shared > 0 {
                score = score.max(45 + (shared as i32 * 10).min(25));
            }
        }
    }

    score
}

fn get_process_exe_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

fn get_exe_friendly_name(exe_path: &str) -> Option<String> {
    let wide_path: Vec<u16> = OsStr::new(exe_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), Some(&mut handle));
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            PCWSTR(wide_path.as_ptr()),
            0,
            size,
            data.as_mut_ptr() as *mut _,
        )
        .is_err()
        {
            return None;
        }

        let mut trans_ptr = std::ptr::null_mut();
        let mut trans_len = 0u32;
        let trans_query: Vec<u16> = OsStr::new("\\VarFileInfo\\Translation")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let (lang, codepage) = if VerQueryValueW(
            data.as_ptr() as *const _,
            PCWSTR(trans_query.as_ptr()),
            &mut trans_ptr,
            &mut trans_len,
        )
        .as_bool()
            && trans_len >= 4
        {
            let pair = std::slice::from_raw_parts(trans_ptr as *const u16, 2);
            (pair[0], pair[1])
        } else {
            (0x0409u16, 0x04B0u16)
        };

        for field in ["FileDescription", "ProductName"] {
            let sub_block = format!("\\StringFileInfo\\{:04x}{:04x}\\{}", lang, codepage, field);
            let sub_wide: Vec<u16> = OsStr::new(&sub_block)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut val_ptr = std::ptr::null_mut();
            let mut val_len = 0u32;
            if VerQueryValueW(
                data.as_ptr() as *const _,
                PCWSTR(sub_wide.as_ptr()),
                &mut val_ptr,
                &mut val_len,
            )
            .as_bool()
                && val_len > 1
            {
                let slice =
                    std::slice::from_raw_parts(val_ptr as *const u16, (val_len - 1) as usize);
                let text = String::from_utf16_lossy(slice).trim().to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }

    None
}

struct EnumWindowsState<'a> {
    target_pids: &'a HashSet<u32>,
    titles: HashMap<u32, Vec<String>>,
}

fn collect_window_titles_for_pids(pids: &HashSet<u32>) -> HashMap<u32, Vec<String>> {
    let mut state = EnumWindowsState {
        target_pids: pids,
        titles: HashMap::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut state as *mut EnumWindowsState as isize),
        );
    }
    state.titles
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut EnumWindowsState);
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if !state.target_pids.contains(&pid) {
        return BOOL(1);
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return BOOL(1);
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(hwnd, &mut buf) as usize;
    if copied > 0 {
        let title = String::from_utf16_lossy(&buf[..copied]);
        state.titles.entry(pid).or_default().push(title);
    }
    BOOL(1)
}
