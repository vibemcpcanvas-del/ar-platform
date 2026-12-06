//! Enumerates top-level visible application windows for the `S5 -> S6` target lock picker.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowCandidate {
    pub hwnd: u64,
    pub title: String,
    pub exe_path: String,
}

#[cfg(windows)]
pub fn list_visible_windows() -> Vec<WindowCandidate> {
    use windows::core::{BOOL, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct CollectCtx {
        self_pid: u32,
        items: Vec<WindowCandidate>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut CollectCtx) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }

        let mut title_buf = [0u16; 256];
        let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
        if title_len <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&title_buf[..title_len as usize])
            .trim()
            .to_string();
        if title.is_empty() {
            return BOOL(1);
        }

        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 || pid == ctx.self_pid {
            return BOOL(1);
        }

        let Ok(proc_handle) =
            (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            return BOOL(1);
        };

        let mut exe_buf = [0u16; 520];
        let mut exe_len = exe_buf.len() as u32;
        let query_res = unsafe {
            QueryFullProcessImageNameW(
                proc_handle,
                PROCESS_NAME_WIN32,
                PWSTR(exe_buf.as_mut_ptr()),
                &mut exe_len,
            )
        };
        let _ = unsafe { CloseHandle(proc_handle) };

        if query_res.is_ok() && exe_len > 0 {
            let exe_path = String::from_utf16_lossy(&exe_buf[..exe_len as usize]);
            ctx.items.push(WindowCandidate {
                hwnd: hwnd.0 as usize as u64,
                title,
                exe_path,
            });
        }
        BOOL(1)
    }

    let mut ctx = CollectCtx {
        self_pid: std::process::id(),
        items: Vec::new(),
    };
    let _ = unsafe {
        EnumWindows(
            Some(enum_proc),
            LPARAM(&mut ctx as *mut CollectCtx as isize),
        )
    };
    ctx.items
        .sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    ctx.items
}

#[cfg(not(windows))]
pub fn list_visible_windows() -> Vec<WindowCandidate> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_visible_windows_returns_valid_entries() {
        let windows = list_visible_windows();
        for w in &windows {
            assert_ne!(w.hwnd, 0);
            assert!(!w.title.is_empty());
            assert!(!w.exe_path.is_empty());
        }
    }
}
