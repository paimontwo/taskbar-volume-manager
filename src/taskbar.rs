use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, UIA_ButtonControlTypeId, UIA_MenuItemControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, WindowFromPoint, GA_ROOT,
};

#[derive(Debug, Clone)]
pub enum TaskbarTarget {
    AppButton {
        display_name: String,
        clean_name: String,
        automation_id: String,
    },
    EmptySpace,
}

pub fn is_point_on_taskbar(pt: POINT) -> bool {
    unsafe {
        let hwnd = WindowFromPoint(pt);
        if hwnd.0.is_null() {
            return false;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        let target = if root.0.is_null() { hwnd } else { root };
        is_taskbar_hwnd(target)
    }
}

fn is_taskbar_hwnd(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return false;
    }
    let class_name = String::from_utf16_lossy(&buf[..len]);
    class_name == "Shell_TrayWnd" || class_name == "Shell_SecondaryTrayWnd"
}

// Inspects the taskbar element under `pt` via UI Automation (supports Win 10 and Win 11).
pub fn identify_taskbar_target(uia: &IUIAutomation, pt: POINT) -> TaskbarTarget {
    let Ok(element) = (unsafe { uia.ElementFromPoint(pt) }) else {
        return TaskbarTarget::EmptySpace;
    };

    let Ok(walker) = (unsafe { uia.ControlViewWalker() }) else {
        return TaskbarTarget::EmptySpace;
    };

    // Walk up a few parents since Win 11 cursors often hit child elements inside the button.
    let mut current: Option<IUIAutomationElement> = Some(element);
    let mut found_button: Option<(String, String, String)> = None;
    let mut in_win10_tasklist = false;

    for _ in 0..8 {
        let Some(elem) = current else {
            break;
        };

        let class_name = unsafe { elem.CurrentClassName() }
            .map(|b| b.to_string())
            .unwrap_or_default();
        let auto_id = unsafe { elem.CurrentAutomationId() }
            .map(|b| b.to_string())
            .unwrap_or_default();
        let name = unsafe { elem.CurrentName() }
            .map(|b| b.to_string())
            .unwrap_or_default();
        let control_type = unsafe { elem.CurrentControlType() }.unwrap_or_default();

        if class_name == "MSTaskListWClass" || class_name == "MSTaskSwWClass" {
            in_win10_tasklist = true;
            break;
        }

        if auto_id.starts_with("Appid:") || class_name.contains("TaskListButton") {
            if !is_system_taskbar_button(&auto_id, &class_name) {
                let clean = clean_button_name(&name);
                if !clean.is_empty() || !auto_id.is_empty() {
                    let display = if !clean.is_empty() {
                        clean.clone()
                    } else {
                        extract_name_from_appid(&auto_id)
                    };
                    return TaskbarTarget::AppButton {
                        display_name: display,
                        clean_name: clean,
                        automation_id: auto_id,
                    };
                }
            }
            return TaskbarTarget::EmptySpace;
        }

        if found_button.is_none()
            && (control_type == UIA_ButtonControlTypeId || control_type == UIA_MenuItemControlTypeId)
            && !is_system_taskbar_button(&auto_id, &class_name)
        {
            found_button = Some((name, auto_id, class_name));
        }

        current = unsafe { walker.GetParentElement(&elem) }.ok();
    }

    if in_win10_tasklist {
        if let Some((name, auto_id, _)) = found_button {
            let clean = clean_button_name(&name);
            if !clean.is_empty() || !auto_id.is_empty() {
                let display = if !clean.is_empty() {
                    clean.clone()
                } else {
                    extract_name_from_appid(&auto_id)
                };
                return TaskbarTarget::AppButton {
                    display_name: display,
                    clean_name: clean,
                    automation_id: auto_id,
                };
            }
        }
    }

    TaskbarTarget::EmptySpace
}

fn is_system_taskbar_button(auto_id: &str, class_name: &str) -> bool {
    let id_lower = auto_id.to_ascii_lowercase();
    let cls_lower = class_name.to_ascii_lowercase();

    const SYSTEM_IDS: &[&str] = &[
        "startbutton",
        "searchbutton",
        "taskviewbutton",
        "widgetsbutton",
        "copilotbutton",
        "systemtrayicon",
        "showdesktopbutton",
        "clockbutton",
        "chevron",
    ];

    SYSTEM_IDS.iter().any(|s| id_lower.contains(s))
        || cls_lower.contains("systemtray")
        || cls_lower.contains("startbutton")
        || cls_lower.contains("experiencebutton")
}

// Strip suffixes like " - 1 running window" or " - 2 çalışan pencere".
fn clean_button_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.rfind(" - ") {
        let suffix = trimmed[idx + 3..].trim();
        let starts_with_digit = suffix.chars().next().is_some_and(|c| c.is_ascii_digit());
        let suffix_lower = suffix.to_lowercase();
        if starts_with_digit
            || suffix_lower.contains("running window")
            || suffix_lower.contains("çalışan pencere")
            || suffix_lower.contains("pinned")
            || suffix_lower.contains("sabitlenmiş")
        {
            return trimmed[..idx].trim().to_string();
        }
    }
    trimmed.to_string()
}

fn extract_name_from_appid(auto_id: &str) -> String {
    let stripped = auto_id.strip_prefix("Appid:").unwrap_or(auto_id).trim();
    if let Some(file_name) = stripped.rsplit(['\\', '/']).next() {
        file_name
            .strip_suffix(".exe")
            .or_else(|| file_name.strip_suffix(".EXE"))
            .unwrap_or(file_name)
            .to_string()
    } else {
        stripped.to_string()
    }
}
