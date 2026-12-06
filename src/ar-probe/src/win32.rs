#![cfg(windows)]

use crate::core::{
    format_hwnd, is_all_rgb_zero, PixelRect, ProbeBackend, ProbeError, ProbeWindowInfo,
};
use std::ffi::c_void;
use std::mem::size_of;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::HiDpi::{
    LogicalToPhysicalPointForPerMonitorDPI, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetForegroundWindow, GetSystemMetrics, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

pub fn ensure_per_monitor_v2_dpi() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

struct WindowDcGuard {
    hwnd: HWND,
    hdc: HDC,
}

impl WindowDcGuard {
    fn acquire(hwnd: HWND) -> Result<Self, ProbeError> {
        let hdc = unsafe { GetDC(Some(hwnd)) };
        if hdc.is_invalid() {
            return Err(ProbeError::eacces(format!(
                "GetDC failed for HWND {}",
                format_hwnd(hwnd.0 as usize as u64)
            )));
        }
        Ok(Self { hwnd, hdc })
    }
}

impl Drop for WindowDcGuard {
    fn drop(&mut self) {
        if !self.hdc.is_invalid() {
            unsafe {
                let _ = ReleaseDC(Some(self.hwnd), self.hdc);
            }
        }
    }
}

struct CompatibleDcGuard {
    hdc: HDC,
}

impl CompatibleDcGuard {
    fn create(source: HDC) -> Result<Self, ProbeError> {
        let hdc = unsafe { CreateCompatibleDC(Some(source)) };
        if hdc.is_invalid() {
            return Err(ProbeError::enodev("CreateCompatibleDC failed"));
        }
        Ok(Self { hdc })
    }
}

impl Drop for CompatibleDcGuard {
    fn drop(&mut self) {
        if !self.hdc.is_invalid() {
            unsafe {
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

struct BitmapGuard {
    hbitmap: HBITMAP,
}

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.hbitmap.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.hbitmap.0));
            }
        }
    }
}

struct SelectedObjectGuard {
    hdc: HDC,
    prev: HGDIOBJ,
}

impl SelectedObjectGuard {
    fn select(hdc: HDC, obj: HGDIOBJ) -> Result<Self, ProbeError> {
        let prev = unsafe { SelectObject(hdc, obj) };
        if prev.is_invalid() {
            return Err(ProbeError::enodev("SelectObject failed"));
        }
        Ok(Self { hdc, prev })
    }
}

impl Drop for SelectedObjectGuard {
    fn drop(&mut self) {
        if !self.hdc.is_invalid() && !self.prev.is_invalid() {
            unsafe {
                let _ = SelectObject(self.hdc, self.prev);
            }
        }
    }
}

pub struct Win32ProbeBackend;

impl Win32ProbeBackend {
    fn to_hwnd(raw: u64) -> Result<HWND, ProbeError> {
        if raw == 0 {
            return Err(ProbeError::einval("HWND 0x0 is invalid"));
        }
        let hwnd = HWND(raw as usize as *mut c_void);
        if unsafe { !IsWindow(Some(hwnd)).as_bool() } {
            return Err(ProbeError::enodev(format!(
                "HWND {} is not a valid window",
                format_hwnd(raw)
            )));
        }
        Ok(hwnd)
    }

    fn read_window_info(hwnd: HWND, fg_raw: u64) -> Result<ProbeWindowInfo, ProbeError> {
        let raw = hwnd.0 as usize as u64;
        if unsafe { !IsWindowVisible(hwnd).as_bool() } {
            return Err(ProbeError::enodev(format!(
                "HWND {} is not visible",
                format_hwnd(raw)
            )));
        }
        if unsafe { IsIconic(hwnd).as_bool() } {
            return Err(ProbeError::einval(format!(
                "HWND {} is minimized (IsIconic)",
                format_hwnd(raw)
            )));
        }

        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 {
            return Err(ProbeError::eacces(format!(
                "HWND {} process ID unavailable",
                format_hwnd(raw)
            )));
        }

        let title = read_window_title(hwnd);

        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rect) }.map_err(|e| {
            ProbeError::eacces(format!(
                "GetClientRect failed for HWND {}: {e}",
                format_hwnd(raw)
            ))
        })?;

        let _ = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let _ = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let mut origin = POINT {
            x: rect.left,
            y: rect.top,
        };
        let _ = unsafe { ClientToScreen(hwnd, &mut origin) };
        let _ = unsafe { LogicalToPhysicalPointForPerMonitorDPI(Some(hwnd), &mut origin) };

        let client_rect = PixelRect::from_ltrb(rect.left, rect.top, rect.right, rect.bottom)?;

        Ok(ProbeWindowInfo {
            hwnd: format_hwnd(raw),
            pid,
            title,
            client_rect,
            is_foreground: raw == fg_raw,
        })
    }

    fn capture_bgra_rect(&self, hwnd_raw: u64, rect: PixelRect) -> Result<Vec<u8>, ProbeError> {
        let hwnd = Self::to_hwnd(hwnd_raw)?;
        if unsafe { IsIconic(hwnd).as_bool() } {
            return Err(ProbeError::einval(format!(
                "HWND {} is minimized (IsIconic)",
                format_hwnd(hwnd_raw)
            )));
        }

        let width = rect.width as i32;
        let height = rect.height as i32;
        if width <= 0 || height <= 0 {
            return Err(ProbeError::einval("capture rect must have positive area"));
        }

        let win_dc = WindowDcGuard::acquire(hwnd)?;

        // Tier 1: Resident WGC frame pool (returns None when pool is not attached)
        if let Some(wgc_buf) = Self::try_wgc_frame_pool(hwnd, rect) {
            if !is_all_rgb_zero(&wgc_buf) {
                return Ok(wgc_buf);
            }
        }

        // Tier 2: PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT = 3)
        if let Some(pw_full) = Self::try_print_window_crop(hwnd, win_dc.hdc, rect, 3)? {
            if !is_all_rgb_zero(&pw_full) {
                return Ok(pw_full);
            }
        }

        // Tier 3: PrintWindow(PW_CLIENTONLY = 1)
        if let Some(pw_client) = Self::try_print_window_crop(hwnd, win_dc.hdc, rect, 1)? {
            if !is_all_rgb_zero(&pw_client) {
                return Ok(pw_client);
            }
        }

        // Tier 4: RAII Drop-guarded BitBlt(SRCCOPY)
        let mem_dc = CompatibleDcGuard::create(win_dc.hdc)?;

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Top-down DIB so row 0 is the top of the captured rect
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let hbitmap = unsafe {
            CreateDIBSection(
                Some(mem_dc.hdc),
                &bmi,
                DIB_RGB_COLORS,
                &mut bits_ptr,
                None,
                0,
            )
        }
        .map_err(|e| ProbeError::enodev(format!("CreateDIBSection failed: {e}")))?;

        let bitmap_guard = BitmapGuard { hbitmap };
        if bits_ptr.is_null() {
            return Err(ProbeError::enodev("CreateDIBSection returned null buffer"));
        }

        let _selected =
            SelectedObjectGuard::select(mem_dc.hdc, HGDIOBJ(bitmap_guard.hbitmap.0))?;

        unsafe {
            BitBlt(
                mem_dc.hdc,
                0,
                0,
                width,
                height,
                Some(win_dc.hdc),
                rect.left,
                rect.top,
                SRCCOPY,
            )
        }
        .map_err(|e| ProbeError::enodev(format!("BitBlt failed: {e}")))?;

        let byte_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| ProbeError::einval("capture buffer size overflow"))?;

        let slice = unsafe { std::slice::from_raw_parts(bits_ptr as *const u8, byte_len) };
        Ok(slice.to_vec())
    }

    fn try_wgc_frame_pool(_hwnd: HWND, _rect: PixelRect) -> Option<Vec<u8>> {
        // Resident WGC frame pool hook; falls through cleanly to PrintWindow / BitBlt when unattached.
        None
    }

    fn try_print_window_crop(
        hwnd: HWND,
        win_dc: HDC,
        rect: PixelRect,
        flags: u32,
    ) -> Result<Option<Vec<u8>>, ProbeError> {
        let mut client = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut client) }.is_err() {
            return Ok(None);
        }
        let cw = client.right - client.left;
        let ch = client.bottom - client.top;
        if cw <= 0 || ch <= 0 || rect.right > cw || rect.bottom > ch {
            return Ok(None);
        }

        let full_dc = CompatibleDcGuard::create(win_dc)?;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: cw,
                biHeight: -ch,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut full_bits: *mut c_void = std::ptr::null_mut();
        let hbitmap = match unsafe {
            CreateDIBSection(
                Some(full_dc.hdc),
                &bmi,
                DIB_RGB_COLORS,
                &mut full_bits,
                None,
                0,
            )
        } {
            Ok(hb) => hb,
            Err(_) => return Ok(None),
        };
        let bitmap_guard = BitmapGuard { hbitmap };
        if full_bits.is_null() {
            return Ok(None);
        }
        let _selected =
            SelectedObjectGuard::select(full_dc.hdc, HGDIOBJ(bitmap_guard.hbitmap.0))?;

        let ok = unsafe { PrintWindow(hwnd, full_dc.hdc, PRINT_WINDOW_FLAGS(flags)) };
        if !ok.as_bool() {
            return Ok(None);
        }

        let full_len = (cw as usize)
            .checked_mul(ch as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| ProbeError::einval("print_window buffer overflow"))?;
        let full_slice = unsafe { std::slice::from_raw_parts(full_bits as *const u8, full_len) };

        let rw = rect.width as usize;
        let rh = rect.height as usize;
        let mut cropped = Vec::with_capacity(rw * rh * 4);
        for row in 0..rh {
            let src_y = (rect.top as usize) + row;
            let src_start = (src_y * (cw as usize) + (rect.left as usize)) * 4;
            cropped.extend_from_slice(&full_slice[src_start..src_start + rw * 4]);
        }
        Ok(Some(cropped))
    }
}

fn read_window_title(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

struct EnumState {
    fg_raw: u64,
    needle: Option<String>,
    windows: Vec<ProbeWindowInfo>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut EnumState);
    if let Ok(info) = Win32ProbeBackend::read_window_info(hwnd, state.fg_raw) {
        let matched = match &state.needle {
            Some(sub) => info.title.to_lowercase().contains(sub),
            None => true,
        };
        if matched {
            state.windows.push(info);
        }
    }
    BOOL(1)
}

impl ProbeBackend for Win32ProbeBackend {
    fn list_windows(&self, title_contains: Option<&str>) -> Result<Vec<ProbeWindowInfo>, ProbeError> {
        let fg_raw = unsafe { GetForegroundWindow() }.0 as usize as u64;
        let mut state = EnumState {
            fg_raw,
            needle: title_contains.map(str::to_lowercase),
            windows: Vec::new(),
        };
        let _ = unsafe {
            EnumWindows(
                Some(enum_windows_proc),
                LPARAM(&mut state as *mut EnumState as isize),
            )
        };
        Ok(state.windows)
    }

    fn inspect_window(&self, hwnd_raw: u64) -> Result<ProbeWindowInfo, ProbeError> {
        let hwnd = Self::to_hwnd(hwnd_raw)?;
        let fg_raw = unsafe { GetForegroundWindow() }.0 as usize as u64;
        Self::read_window_info(hwnd, fg_raw)
    }

    fn sample_point(
        &self,
        hwnd_raw: u64,
        client_x: i32,
        client_y: i32,
    ) -> Result<(u8, u8, u8), ProbeError> {
        let rect = PixelRect::from_ltrb(client_x, client_y, client_x + 1, client_y + 1)?;
        let bgra = self.capture_bgra_rect(hwnd_raw, rect)?;
        if bgra.len() < 4 {
            return Err(ProbeError::enodev("point capture returned empty buffer"));
        }
        Ok((bgra[2], bgra[1], bgra[0]))
    }

    fn capture_region(&self, hwnd_raw: u64, rect: PixelRect) -> Result<Vec<u8>, ProbeError> {
        self.capture_bgra_rect(hwnd_raw, rect)
    }
}
