use anyhow::{bail, Context, Result};
use image::{ImageBuffer, Rgba};
use std::io::Cursor;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS, PW_CLIENTONLY};
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(0x00000002);
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindow,
    IsWindowVisible,
};

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct CapturedClient {
    pub info: WindowInfo,
    pub png_bytes: Vec<u8>,
}

pub fn init_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn list_visible_windows() -> Vec<WindowInfo> {
    unsafe extern "system" fn enum_proc(
        hwnd: HWND,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::BOOL {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return true.into();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        let title = String::from_utf16_lossy(&buf[..copied as usize])
            .trim()
            .to_string();
        if title.is_empty() {
            return true.into();
        }

        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w >= 32 && h >= 32 {
                let out = &mut *(lparam.0 as *mut Vec<WindowInfo>);
                out.push(WindowInfo {
                    hwnd: hwnd.0 as isize,
                    title,
                    width: w as u32,
                    height: h as u32,
                });
            }
        }
        true.into()
    }

    let mut list: Vec<WindowInfo> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            windows::Win32::Foundation::LPARAM(&mut list as *mut _ as isize),
        );
    }
    list
}

pub fn resolve_target_window(
    hwnd_opt: Option<isize>,
    title_sub: Option<&str>,
) -> Result<WindowInfo> {
    let windows = list_visible_windows();
    if let Some(target_hwnd) = hwnd_opt {
        if let Some(found) = windows.into_iter().find(|w| w.hwnd == target_hwnd) {
            return Ok(found);
        }
        bail!("HWND {target_hwnd} 창을 찾을 수 없거나 최소화 상태입니다.");
    }
    if let Some(query) = title_sub {
        let q = query.to_ascii_lowercase();
        if let Some(found) = windows
            .into_iter()
            .find(|w| w.title.to_ascii_lowercase().contains(&q))
        {
            return Ok(found);
        }
        bail!("제목에 '{query}'가 포함된 가시 창을 찾을 수 없습니다.");
    }
    bail!("--hwnd 또는 --title 중 하나를 반드시 지정해야 합니다.");
}

pub fn capture_client_png(info: &WindowInfo) -> Result<CapturedClient> {
    let hwnd = HWND(info.hwnd as *mut _);
    unsafe {
        if !IsWindow(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            bail!(
                "대상 창(HWND {})이 유효하지 않거나 최소화되어 있습니다.",
                info.hwnd
            );
        }

        let w = info.width as i32;
        let h = info.height as i32;
        let hdc_window = GetDC(hwnd);
        if hdc_window.is_invalid() {
            bail!("GetDC 실패 (HWND {})", info.hwnd);
        }

        let hdc_mem = CreateCompatibleDC(hdc_window);
        let hbm = CreateCompatibleBitmap(hdc_window, w, h);
        let old_obj = SelectObject(hdc_mem, hbm);

        // DWM 하드웨어 가속 창(WebView2/Chrome/Electron)까지 포함해 클라이언트 영역 캡처
        let ok = PrintWindow(
            hwnd,
            hdc_mem,
            PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT.0),
        )
        .as_bool();
        if !ok {
            let _ = BitBlt(hdc_mem, 0, 0, w, h, hdc_window, 0, 0, SRCCOPY);
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            hdc_mem,
            hbm,
            0,
            h as u32,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(hdc_mem, old_obj);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(hwnd, hdc_window);

        if lines == 0 {
            bail!("GetDIBits 픽셀 추출 실패");
        }

        // BGRA -> RGBA 변환
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }

        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_raw(info.width, info.height, bgra)
                .context("ImageBuffer 생성 실패")?;

        let mut png_bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .context("PNG 인코딩 실패")?;

        Ok(CapturedClient {
            info: info.clone(),
            png_bytes,
        })
    }
}
