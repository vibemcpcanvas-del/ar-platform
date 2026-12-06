//! `[MOD-04]` Kernel driver IOCTL client (`\\.\ArHidFilter`).
//!
//! Hard rules:
//! - Opens `\\.\ArHidFilter` with `FILE_FLAG_OVERLAPPED` via `CreateFileW`.
//! - Every `DeviceIoControl` on the overlapped handle passes a valid `OVERLAPPED` struct.
//! - Calls `CancelIoEx(handle, NULL)` before closing the handle so pending cross-thread
//!   `IOCTL_AR_WAIT_TRIGGER` IRPs unwind cleanly without resource leaks.
//! - MUST NOT include Win32 `SendInput` fallback code.

use thiserror::Error;

/// Shared CTL_CODE constants matching `driver/ar_filter_ioctl.h`.
pub const FILE_DEVICE_AR_FILTER: u32 = 0x8000;
const METHOD_BUFFERED: u32 = 0;
const FILE_READ_ACCESS: u32 = 0x0001;
const FILE_WRITE_ACCESS: u32 = 0x0002;

const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

pub const IOCTL_AR_SET_ARMED: u32 = ctl_code(
    FILE_DEVICE_AR_FILTER,
    0x800,
    METHOD_BUFFERED,
    FILE_WRITE_ACCESS,
);
pub const IOCTL_AR_INJECT_KEYBOARD: u32 = ctl_code(
    FILE_DEVICE_AR_FILTER,
    0x801,
    METHOD_BUFFERED,
    FILE_WRITE_ACCESS,
);
pub const IOCTL_AR_INJECT_MOUSE: u32 = ctl_code(
    FILE_DEVICE_AR_FILTER,
    0x802,
    METHOD_BUFFERED,
    FILE_WRITE_ACCESS,
);
pub const IOCTL_AR_WAIT_TRIGGER: u32 = ctl_code(
    FILE_DEVICE_AR_FILTER,
    0x803,
    METHOD_BUFFERED,
    FILE_READ_ACCESS,
);
pub const IOCTL_AR_GET_ARMED: u32 = ctl_code(
    FILE_DEVICE_AR_FILTER,
    0x804,
    METHOD_BUFFERED,
    FILE_READ_ACCESS,
);

pub const AR_TRIGGER_CAPSLOCK: u32 = 1;
pub const AR_TRIGGER_ESC_ABORT: u32 = 2;

pub const KEY_MAKE: u16 = 0x0000;
pub const KEY_BREAK: u16 = 0x0001;
pub const KEY_E0: u16 = 0x0002;

#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArKeyPacket {
    pub make_code: u16,
    pub flags: u16,
}

#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArMousePacket {
    pub flags: u16,
    pub button_flags: u16,
    pub button_data: u16,
    pub last_x: i32,
    pub last_y: i32,
}

#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArTriggerEvent {
    pub event_code: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelTrigger {
    CapsLockDown,
    EscAbort,
}

#[derive(Debug, Error)]
pub enum DriverError {
    #[error("administrator privilege required to open \\.\\ArHidFilter (SDDL_DEVOBJ_SYS_ALL_ADM_ALL): {0}")]
    AccessDenied(String),
    #[error("driver control device unavailable (driver load required): {0}")]
    ConnectFailed(String),
    #[error("kernel IOCTL failed (code={code:#X}, os_err={os_err})")]
    IoctlFailed { code: u32, os_err: u32 },
    #[error("pending kernel IOCTL canceled via CancelIoEx")]
    Canceled,
    #[error("kernel driver is only available on Windows")]
    UnsupportedPlatform,
}

/// Pure transport trait allowing deterministic unit tests without any `SendInput` fallback.
pub trait HidDriverTransport: Send + Sync {
    fn set_armed(&self, armed: bool) -> Result<(), DriverError>;
    fn get_armed(&self) -> Result<bool, DriverError>;
    fn inject_keyboard(&self, packet: ArKeyPacket) -> Result<(), DriverError>;
    fn inject_mouse(&self, packet: ArMousePacket) -> Result<(), DriverError>;
    fn wait_trigger(&self) -> Result<KernelTrigger, DriverError>;
    fn cancel_pending_io(&self);
}

/// Live Windows KMDF driver handle (`\\.\ArHidFilter`).
#[cfg(windows)]
pub struct ArHidDriver {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for ArHidDriver {}
#[cfg(windows)]
unsafe impl Sync for ArHidDriver {}

#[cfg(windows)]
impl ArHidDriver {
    pub fn open() -> Result<Self, DriverError> {
        use windows::core::w;
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };

        let handle = unsafe {
            CreateFileW(
                w!("\\\\.\\ArHidFilter"),
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|e| {
            use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
            let access_denied_hr =
                windows::core::HRESULT::from_components(1, 7, ERROR_ACCESS_DENIED.0);
            if e.code() == access_denied_hr {
                DriverError::AccessDenied(e.to_string())
            } else {
                DriverError::ConnectFailed(e.to_string())
            }
        })?;

        Ok(Self { handle })
    }

    fn send_overlapped_ioctl<I, O>(
        &self,
        code: u32,
        input: Option<&I>,
        mut output: Option<&mut O>,
    ) -> Result<(), DriverError> {
        use std::ffi::c_void;
        use std::mem::size_of;
        use windows::Win32::Foundation::{GetLastError, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED};
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
        use windows::Win32::System::IO::{DeviceIoControl, GetOverlappedResult, OVERLAPPED};

        struct ScopedEvent(windows::Win32::Foundation::HANDLE);
        impl Drop for ScopedEvent {
            fn drop(&mut self) {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(self.0);
                }
            }
        }

        let event = ScopedEvent(
            unsafe { CreateEventW(None, true, false, None) }
                .map_err(|e| DriverError::ConnectFailed(e.to_string()))?,
        );

        let mut overlapped = OVERLAPPED::default();
        overlapped.hEvent = event.0;

        let (in_ptr, in_len) = match input {
            Some(v) => ((v as *const I) as *const c_void, size_of::<I>() as u32),
            None => (std::ptr::null(), 0),
        };
        let (out_ptr, out_len) = match output.as_deref_mut() {
            Some(v) => ((v as *mut O) as *mut c_void, size_of::<O>() as u32),
            None => (std::ptr::null_mut(), 0),
        };

        let mut bytes_returned = 0u32;
        let res = unsafe {
            DeviceIoControl(
                self.handle,
                code,
                Some(in_ptr),
                in_len,
                Some(out_ptr),
                out_len,
                Some(&mut bytes_returned),
                Some(&mut overlapped),
            )
        };

        if let Err(err) = res {
            let last_err = unsafe { GetLastError() };
            if last_err == ERROR_IO_PENDING {
                unsafe {
                    WaitForSingleObject(event.0, INFINITE);
                }
                let wait_res = unsafe {
                    GetOverlappedResult(self.handle, &overlapped, &mut bytes_returned, true)
                };
                let wait_err = unsafe { GetLastError() };
                if let Err(e) = wait_res {
                    if wait_err == ERROR_OPERATION_ABORTED {
                        return Err(DriverError::Canceled);
                    }
                    return Err(DriverError::IoctlFailed {
                        code,
                        os_err: e.code().0 as u32,
                    });
                }
                return Ok(());
            }
            if last_err == ERROR_OPERATION_ABORTED {
                return Err(DriverError::Canceled);
            }
            return Err(DriverError::IoctlFailed {
                code,
                os_err: err.code().0 as u32,
            });
        }

        Ok(())
    }
}

#[cfg(windows)]
impl Drop for ArHidDriver {
    fn drop(&mut self) {
        self.cancel_pending_io();
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
impl HidDriverTransport for ArHidDriver {
    fn set_armed(&self, armed: bool) -> Result<(), DriverError> {
        let val: u8 = u8::from(armed);
        self.send_overlapped_ioctl::<u8, u8>(IOCTL_AR_SET_ARMED, Some(&val), None)
    }

    fn get_armed(&self) -> Result<bool, DriverError> {
        let mut armed = 0u8;
        self.send_overlapped_ioctl::<u8, u8>(IOCTL_AR_GET_ARMED, None, Some(&mut armed))?;
        Ok(armed != 0)
    }

    fn inject_keyboard(&self, packet: ArKeyPacket) -> Result<(), DriverError> {
        self.send_overlapped_ioctl::<ArKeyPacket, u8>(IOCTL_AR_INJECT_KEYBOARD, Some(&packet), None)
    }

    fn inject_mouse(&self, packet: ArMousePacket) -> Result<(), DriverError> {
        self.send_overlapped_ioctl::<ArMousePacket, u8>(IOCTL_AR_INJECT_MOUSE, Some(&packet), None)
    }

    fn wait_trigger(&self) -> Result<KernelTrigger, DriverError> {
        let mut ev = ArTriggerEvent { event_code: 0 };
        self.send_overlapped_ioctl::<u8, ArTriggerEvent>(
            IOCTL_AR_WAIT_TRIGGER,
            None,
            Some(&mut ev),
        )?;
        match ev.event_code {
            AR_TRIGGER_CAPSLOCK => Ok(KernelTrigger::CapsLockDown),
            AR_TRIGGER_ESC_ABORT => Ok(KernelTrigger::EscAbort),
            other => Err(DriverError::IoctlFailed {
                code: IOCTL_AR_WAIT_TRIGGER,
                os_err: other,
            }),
        }
    }

    fn cancel_pending_io(&self) {
        unsafe {
            let _ = windows::Win32::System::IO::CancelIoEx(self.handle, None);
        }
    }
}

/// Non-Windows compile stub (returns `UnsupportedPlatform`; zero `SendInput` fallback).
#[cfg(not(windows))]
pub struct ArHidDriver;

#[cfg(not(windows))]
impl ArHidDriver {
    pub fn open() -> Result<Self, DriverError> {
        Err(DriverError::UnsupportedPlatform)
    }
}

#[cfg(not(windows))]
impl HidDriverTransport for ArHidDriver {
    fn set_armed(&self, _armed: bool) -> Result<(), DriverError> {
        Err(DriverError::UnsupportedPlatform)
    }

    fn get_armed(&self) -> Result<bool, DriverError> {
        Err(DriverError::UnsupportedPlatform)
    }

    fn inject_keyboard(&self, _packet: ArKeyPacket) -> Result<(), DriverError> {
        Err(DriverError::UnsupportedPlatform)
    }

    fn inject_mouse(&self, _packet: ArMousePacket) -> Result<(), DriverError> {
        Err(DriverError::UnsupportedPlatform)
    }

    fn wait_trigger(&self) -> Result<KernelTrigger, DriverError> {
        Err(DriverError::UnsupportedPlatform)
    }

    fn cancel_pending_io(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn ioctl_codes_and_packet_sizes_match_c_header() {
        assert_eq!(IOCTL_AR_SET_ARMED, 0x8000_A000);
        assert_eq!(IOCTL_AR_INJECT_KEYBOARD, 0x8000_A004);
        assert_eq!(IOCTL_AR_INJECT_MOUSE, 0x8000_A008);
        assert_eq!(IOCTL_AR_WAIT_TRIGGER, 0x8000_600C);
        assert_eq!(IOCTL_AR_GET_ARMED, 0x8000_6010);
        assert_eq!(size_of::<ArKeyPacket>(), 4);
        assert_eq!(size_of::<ArMousePacket>(), 14);
        assert_eq!(size_of::<ArTriggerEvent>(), 4);
    }
}
