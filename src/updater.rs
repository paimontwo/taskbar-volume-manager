use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, PostMessageW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_YESNO, WM_APP,
};

use crate::i18n::{strings, Language};

pub const WM_APP_QUIT: u32 = WM_APP + 30;

const GITHUB_API_URL: &str =
    "https://api.github.com/repos/paimontwo/taskbar-volume-manager/releases/latest";
const ASSET_NAME: &str = "TaskbarVolumeManager.exe";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

// Clean up the previous executable left behind after a self-update.
pub fn cleanup_old_exe() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_exe_path(&exe);
        let _ = fs::remove_file(old);
    }
}

fn old_exe_path(exe: &PathBuf) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

fn new_exe_path(exe: &PathBuf) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    exe.with_file_name(name)
}

pub fn check_for_updates_async(hwnd: HWND, lang: Language) {
    if UPDATE_BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let hwnd_raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        run_update_check(HWND(hwnd_raw as *mut _), lang);
        UPDATE_BUSY.store(false, Ordering::SeqCst);
    });
}

fn run_update_check(hwnd: HWND, lang: Language) {
    let s = strings(lang);

    let Some(body_bytes) = http_get_bytes(GITHUB_API_URL) else {
        show_msg(s.update_title, s.update_error, MB_OK | MB_ICONERROR);
        return;
    };
    let Ok(json) = String::from_utf8(body_bytes) else {
        show_msg(s.update_title, s.update_error, MB_OK | MB_ICONERROR);
        return;
    };

    let Some(tag) = extract_json_string(&json, "tag_name") else {
        show_msg(s.update_title, s.update_error, MB_OK | MB_ICONERROR);
        return;
    };

    if !is_newer_version(&tag, CURRENT_VERSION) {
        let msg = s
            .update_up_to_date
            .replace("{version}", CURRENT_VERSION);
        show_msg(s.update_title, &msg, MB_OK | MB_ICONINFORMATION);
        return;
    }

    let Some(download_url) = extract_asset_download_url(&json, ASSET_NAME) else {
        show_msg(s.update_title, s.update_error, MB_OK | MB_ICONERROR);
        return;
    };

    let prompt = s
        .update_available
        .replace("{latest}", tag.trim_start_matches('v'))
        .replace("{current}", CURRENT_VERSION);

    if show_msg(s.update_title, &prompt, MB_YESNO | MB_ICONINFORMATION) != IDYES {
        return;
    }

    let Some(exe_bytes) = http_get_bytes(&download_url) else {
        show_msg(s.update_title, s.update_download_failed, MB_OK | MB_ICONERROR);
        return;
    };

    // Basic PE header check so an error page can never replace the binary.
    if exe_bytes.len() < 50_000 || !exe_bytes.starts_with(b"MZ") {
        show_msg(s.update_title, s.update_download_failed, MB_OK | MB_ICONERROR);
        return;
    }

    if apply_self_update(&exe_bytes).is_ok() {
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_QUIT, WPARAM(0), LPARAM(0));
        }
    } else {
        show_msg(s.update_title, s.update_download_failed, MB_OK | MB_ICONERROR);
    }
}

fn apply_self_update(new_bytes: &[u8]) -> std::io::Result<()> {
    let current_exe = std::env::current_exe()?;
    let new_path = new_exe_path(&current_exe);
    let old_path = old_exe_path(&current_exe);

    fs::write(&new_path, new_bytes)?;
    let _ = fs::remove_file(&old_path);

    // Windows allows renaming a running executable, then moving the new one into its place.
    fs::rename(&current_exe, &old_path)?;
    if let Err(e) = fs::rename(&new_path, &current_exe) {
        let _ = fs::rename(&old_path, &current_exe);
        let _ = fs::remove_file(&new_path);
        return Err(e);
    }

    let _ = Command::new(&current_exe).arg("--restarting").spawn();
    Ok(())
}

fn show_msg(
    title: &str,
    text: &str,
    flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE,
) -> windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_RESULT {
    let title_w = to_wide(title);
    let text_w = to_wide(text);
    unsafe { MessageBoxW(None, PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), flags) }
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let clean = clean.split('-').next().unwrap_or(clean);
    let mut parts = clean.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let key_pos = json.find(&needle)?;
    let after_key = &json[key_pos + needle.len()..];
    let colon_pos = after_key.find(':')?;
    let after_colon = after_key[colon_pos + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let rest = &after_colon[1..];
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_asset_download_url(json: &str, asset_name: &str) -> Option<String> {
    let mut slice = json;
    let needle = "\"browser_download_url\"";
    while let Some(pos) = slice.find(needle) {
        let candidate_slice = &slice[pos..];
        if let Some(url) = extract_json_string(candidate_slice, "browser_download_url") {
            if url.ends_with(asset_name) {
                return Some(url);
            }
        }
        slice = &slice[pos + needle.len()..];
    }
    None
}

fn http_get_bytes(url: &str) -> Option<Vec<u8>> {
    let url_wide = to_wide(url);
    let mut host_buf = [0u16; 256];
    let mut path_buf = [0u16; 2048];
    let mut comps = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: windows::core::PWSTR(host_buf.as_mut_ptr()),
        dwHostNameLength: host_buf.len() as u32,
        lpszUrlPath: windows::core::PWSTR(path_buf.as_mut_ptr()),
        dwUrlPathLength: path_buf.len() as u32,
        ..Default::default()
    };

    unsafe {
        WinHttpCrackUrl(&url_wide[..url_wide.len() - 1], 0, &mut comps).ok()?;
        let is_https = url.starts_with("https://");
        let port = comps.nPort;

        let ua = to_wide(&format!("TaskbarVolumeManager/{CURRENT_VERSION}"));
        let session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return None;
        }

        let host_slice = &host_buf[..comps.dwHostNameLength as usize];
        let mut host_z = host_slice.to_vec();
        host_z.push(0);

        let connect = WinHttpConnect(session, PCWSTR(host_z.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return None;
        }

        let path_slice = &path_buf[..comps.dwUrlPathLength as usize];
        let mut path_z = path_slice.to_vec();
        path_z.push(0);

        let verb = to_wide("GET");
        let flags = if is_https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path_z.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return None;
        }

        let mut result = None;
        if WinHttpSendRequest(request, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(request, std::ptr::null_mut()).is_ok()
        {
            let mut status_code: u32 = 0;
            let mut status_size = std::mem::size_of::<u32>() as u32;
            let status_ok = WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_code as *mut u32 as *mut _),
                &mut status_size,
                std::ptr::null_mut(),
            )
            .is_ok()
                && status_code == 200;

            if status_ok {
                let mut data = Vec::new();
                loop {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                        break;
                    }
                    let mut chunk = vec![0u8; avail as usize];
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        request,
                        chunk.as_mut_ptr() as *mut _,
                        avail,
                        &mut read,
                    )
                    .is_err()
                        || read == 0
                    {
                        break;
                    }
                    data.extend_from_slice(&chunk[..read as usize]);
                }
                result = Some(data);
            }
        }

        let _ = WinHttpCloseHandle(request);
        let _ = WinHttpCloseHandle(connect);
        let _ = WinHttpCloseHandle(session);
        result
    }
}
