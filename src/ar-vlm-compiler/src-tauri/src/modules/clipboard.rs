use anyhow::{bail, Context, Result};
use std::ptr::copy_nonoverlapping;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

pub fn copy_text_to_clipboard(text: &str) -> Result<()> {
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(HWND::default()).context("OpenClipboard failed")?;
        let _ = EmptyClipboard();

        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, byte_len).context("GlobalAlloc failed")?;
        let pointer = GlobalLock(memory) as *mut u16;
        if pointer.is_null() {
            let _ = CloseClipboard();
            bail!("GlobalLock failed");
        }
        copy_nonoverlapping(wide.as_ptr(), pointer, wide.len());
        let _ = GlobalUnlock(memory);

        if SetClipboardData(CF_UNICODETEXT, HANDLE(memory.0)).is_err() {
            let _ = CloseClipboard();
            bail!("SetClipboardData failed");
        }
        let _ = CloseClipboard();
    }
    Ok(())
}
