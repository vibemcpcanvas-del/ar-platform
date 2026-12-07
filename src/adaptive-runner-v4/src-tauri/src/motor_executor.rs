//! Real-time `S8` execution loop wiring `MotorRt`, `AuthorityGuard`, `SecretVault`, and `HidDriverTransport`.
//!
//! Safety Invariants (`[INV-01]`–`[INV-05]`, `[STEP-08]`):
//! - Checks `AuthorityGuard::verify_active` before every IME query, keyring read, IOCTL packet,
//!   and wait slice (`ESC` abort or foreground focus loss stops injection within `<= 25ms`).
//! - Performs all keyboard/mouse injection exclusively via kernel `IOCTL_AR_INJECT_*` (zero `SendInput`).
//! - Decrypted secrets reside exclusively inside stack-scoped `Zeroizing<String>` during `S8`.

use zeroize::Zeroizing;

use crate::authority_guard::{AuthorityGuard, ForegroundWindowProbe};
use crate::hid_ioctl::{
    ArKeyPacket, ArMousePacket, HidDriverTransport, KEY_BREAK, KEY_E0, KEY_MAKE,
};
use crate::keyring_store::{parse_secret_token, SecretVault};
use crate::motor_rt::{
    check_target_ime, resolve_ime_action, ImeCheckOutcome, MotorRt, SCANCODE_HANGUL_ENG_TOGGLE,
};
use crate::state_machine::{AbortReason, ActionSequence, ActionStep, MouseButton};

const SCANCODE_LSHIFT: u16 = 0x2A;

const MOUSE_MOVE_ABSOLUTE: u16 = 0x0001;
const MOUSE_VIRTUAL_DESKTOP: u16 = 0x0002;
const MOUSE_LEFT_BUTTON_DOWN: u16 = 0x0001;
const MOUSE_LEFT_BUTTON_UP: u16 = 0x0002;
const MOUSE_RIGHT_BUTTON_DOWN: u16 = 0x0004;
const MOUSE_RIGHT_BUTTON_UP: u16 = 0x0008;

/// Virtual screen geometry and current cursor coordinates in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenGeometry {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: i32,
    pub height: i32,
    pub cursor_x: i32,
    pub cursor_y: i32,
}

impl ScreenGeometry {
    /// Converts pixel `(px, py)` into Windows absolute virtual-desktop `[0..65535]` coordinates.
    pub fn normalize_point(self, px: i32, py: i32) -> (i32, i32) {
        let w = (self.width - 1).max(1) as f64;
        let h = (self.height - 1).max(1) as f64;
        let nx = (((px - self.origin_x) as f64 / w) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32;
        let ny = (((py - self.origin_y) as f64 / h) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32;
        (nx, ny)
    }
}

pub trait ScreenProbe: Send + Sync {
    fn snapshot(&self) -> ScreenGeometry;
}

/// Reads the target window's current screen-space client rectangle immediately before a relative click.
pub trait ClientAreaProbe: Send + Sync {
    fn client_area_screen_rect(
        &self,
        target_hwnd: u64,
    ) -> Result<crate::state_machine::UiRect, AbortReason>;
}

#[cfg(windows)]
pub struct Win32ClientAreaProbe;

#[cfg(windows)]
impl ClientAreaProbe for Win32ClientAreaProbe {
    fn client_area_screen_rect(
        &self,
        target_hwnd: u64,
    ) -> Result<crate::state_machine::UiRect, AbortReason> {
        use windows::Win32::Foundation::{HWND, POINT, RECT};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

        if target_hwnd == 0 {
            return Err(AbortReason::FocusLost);
        }
        let hwnd = HWND(target_hwnd as usize as *mut std::ffi::c_void);
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rect) }.map_err(|_| AbortReason::FocusLost)?;

        let mut top_left = POINT {
            x: rect.left,
            y: rect.top,
        };
        let mut bottom_right = POINT {
            x: rect.right,
            y: rect.bottom,
        };
        if !unsafe { ClientToScreen(hwnd, &mut top_left) }.as_bool() {
            return Err(AbortReason::FocusLost);
        }
        if !unsafe { ClientToScreen(hwnd, &mut bottom_right) }.as_bool() {
            return Err(AbortReason::FocusLost);
        }

        if bottom_right.x <= top_left.x || bottom_right.y <= top_left.y {
            return Err(AbortReason::FocusLost);
        }
        Ok(crate::state_machine::UiRect {
            left: top_left.x,
            top: top_left.y,
            right: bottom_right.x,
            bottom: bottom_right.y,
        })
    }
}

#[cfg(not(windows))]
pub struct Win32ClientAreaProbe;

#[cfg(not(windows))]
impl ClientAreaProbe for Win32ClientAreaProbe {
    fn client_area_screen_rect(
        &self,
        _target_hwnd: u64,
    ) -> Result<crate::state_machine::UiRect, AbortReason> {
        Err(AbortReason::FocusLost)
    }
}

/// Maps the center of a normalized rectangle to one live client-area screen pixel.
pub fn normalized_rect_center_to_screen(
    rect: ar_posix::NormalizedRect,
    client_area: crate::state_machine::UiRect,
) -> Result<crate::state_machine::UiRect, ar_posix::PosixErrno> {
    rect.validate().map_err(|_| ar_posix::PosixErrno::Einval)?;
    let width = client_area.right - client_area.left;
    let height = client_area.bottom - client_area.top;
    if width <= 0 || height <= 0 {
        return Err(ar_posix::PosixErrno::Efocus);
    }

    let center_x = (rect.left as f64 + rect.right as f64) / 2.0;
    let center_y = (rect.top as f64 + rect.bottom as f64) / 2.0;
    let x = client_area.left + (center_x * (width - 1) as f64 / 1000.0).round() as i32;
    let y = client_area.top + (center_y * (height - 1) as f64 / 1000.0).round() as i32;
    Ok(crate::state_machine::UiRect {
        left: x,
        top: y,
        right: x,
        bottom: y,
    })
}

pub trait ImeProbe: Send + Sync {
    fn query(&self, target_hwnd: u64) -> ImeCheckOutcome;
}

#[cfg(windows)]
pub struct Win32ScreenProbe;

#[cfg(windows)]
impl ScreenProbe for Win32ScreenProbe {
    fn snapshot(&self) -> ScreenGeometry {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
            SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        };

        unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if vw > 0 && vh > 0 {
                ScreenGeometry {
                    origin_x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                    origin_y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                    width: vw,
                    height: vh,
                    cursor_x: pt.x,
                    cursor_y: pt.y,
                }
            } else {
                ScreenGeometry {
                    origin_x: 0,
                    origin_y: 0,
                    width: GetSystemMetrics(SM_CXSCREEN).max(1),
                    height: GetSystemMetrics(SM_CYSCREEN).max(1),
                    cursor_x: pt.x,
                    cursor_y: pt.y,
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub struct Win32ScreenProbe;

#[cfg(not(windows))]
impl ScreenProbe for Win32ScreenProbe {
    fn snapshot(&self) -> ScreenGeometry {
        ScreenGeometry {
            origin_x: 0,
            origin_y: 0,
            width: 1920,
            height: 1080,
            cursor_x: 0,
            cursor_y: 0,
        }
    }
}

pub struct LiveImeProbe;

impl ImeProbe for LiveImeProbe {
    fn query(&self, target_hwnd: u64) -> ImeCheckOutcome {
        check_target_ime(target_hwnd)
    }
}

/// Runs a complete `ActionSequence` inside `S8`, returning `Err(AbortReason)` immediately on abort.
pub fn execute_sequence(
    sequence: &ActionSequence,
    seed_bits: u64,
    driver: &dyn HidDriverTransport,
    guard: &AuthorityGuard,
    fg_probe: &dyn ForegroundWindowProbe,
    screen_probe: &dyn ScreenProbe,
    client_area_probe: &dyn ClientAreaProbe,
    ime_probe: &dyn ImeProbe,
    vault: &dyn SecretVault,
) -> Result<(), AbortReason> {
    guard.verify_active(fg_probe)?;

    let mut motor = MotorRt::new(seed_bits);
    let mut last_latency_ms = 0.0_f64;
    let mut ime_checked = false;

    for step in &sequence.steps {
        guard.verify_active(fg_probe)?;

        match step {
            ActionStep::TypeText { text } => {
                ensure_english_ime(
                    &mut ime_checked,
                    sequence,
                    driver,
                    guard,
                    fg_probe,
                    ime_probe,
                    &mut motor,
                    &mut last_latency_ms,
                )?;
                inject_ascii_text(
                    text,
                    driver,
                    guard,
                    fg_probe,
                    &mut motor,
                    &mut last_latency_ms,
                )?;
            }
            ActionStep::TypeSecret { token } => {
                ensure_english_ime(
                    &mut ime_checked,
                    sequence,
                    driver,
                    guard,
                    fg_probe,
                    ime_probe,
                    &mut motor,
                    &mut last_latency_ms,
                )?;
                let alias = parse_secret_token(token).map_err(|_| AbortReason::IoctlFailure)?;
                let secret: Zeroizing<String> = vault
                    .read_secret(alias)
                    .map_err(|_| AbortReason::IoctlFailure)?;
                inject_ascii_text(
                    secret.as_str(),
                    driver,
                    guard,
                    fg_probe,
                    &mut motor,
                    &mut last_latency_ms,
                )?;
            }
            ActionStep::KeyPress { make_code } => {
                last_latency_ms = inject_scancode_tap(
                    *make_code,
                    driver,
                    guard,
                    fg_probe,
                    &mut motor,
                    last_latency_ms,
                )?;
            }
            ActionStep::KeyDown { make_code } => {
                last_latency_ms = inject_scancode_edge(
                    *make_code,
                    true,
                    driver,
                    guard,
                    fg_probe,
                )?;
            }
            ActionStep::KeyUp { make_code } => {
                last_latency_ms = inject_scancode_edge(
                    *make_code,
                    false,
                    driver,
                    guard,
                    fg_probe,
                )?;
            }
            ActionStep::PointerClick { target_box, button } => {
                last_latency_ms = inject_pointer_click(
                    *target_box,
                    *button,
                    driver,
                    guard,
                    fg_probe,
                    screen_probe,
                    &mut motor,
                    last_latency_ms,
                )?;
            }
            ActionStep::PointerClickNormalized { rect, button } => {
                let target_hwnd = guard
                    .locked_target()
                    .map(|target| target.hwnd)
                    .ok_or(AbortReason::FocusLost)?;
                let live_client_area = client_area_probe.client_area_screen_rect(target_hwnd)?;
                let target_box = normalized_rect_center_to_screen(*rect, live_client_area)
                    .map_err(|_| AbortReason::IoctlFailure)?;
                last_latency_ms = inject_pointer_click(
                    target_box,
                    *button,
                    driver,
                    guard,
                    fg_probe,
                    screen_probe,
                    &mut motor,
                    last_latency_ms,
                )?;
            }
            ActionStep::WaitMs { duration_ms } => {
                interruptible_wait_ms(guard, fg_probe, *duration_ms as f64)?;
            }
        }
    }

    guard.verify_active(fg_probe)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn ensure_english_ime(
    ime_checked: &mut bool,
    sequence: &ActionSequence,
    driver: &dyn HidDriverTransport,
    guard: &AuthorityGuard,
    fg_probe: &dyn ForegroundWindowProbe,
    ime_probe: &dyn ImeProbe,
    motor: &mut MotorRt,
    last_latency_ms: &mut f64,
) -> Result<(), AbortReason> {
    if *ime_checked {
        return Ok(());
    }
    let locked_hwnd = guard
        .locked_target()
        .map(|t| t.hwnd)
        .ok_or(AbortReason::FocusLost)?;
    let outcome = ime_probe.query(locked_hwnd);
    let need_toggle = resolve_ime_action(outcome, sequence.assume_english_ime)
        .map_err(|()| AbortReason::ImeBlocked)?;
    if need_toggle {
        *last_latency_ms = inject_scancode_tap(
            SCANCODE_HANGUL_ENG_TOGGLE,
            driver,
            guard,
            fg_probe,
            motor,
            *last_latency_ms,
        )?;
        interruptible_wait_ms(guard, fg_probe, 25.0)?;
    }
    *ime_checked = true;
    Ok(())
}

fn inject_ascii_text(
    text: &str,
    driver: &dyn HidDriverTransport,
    guard: &AuthorityGuard,
    fg_probe: &dyn ForegroundWindowProbe,
    motor: &mut MotorRt,
    last_latency_ms: &mut f64,
) -> Result<(), AbortReason> {
    for ch in text.chars() {
        guard.verify_active(fg_probe)?;
        let (make_code, shift) = ascii_to_scancode(ch).ok_or(AbortReason::IoctlFailure)?;

        if shift {
            let (res, lat) = MotorRt::measure_ioctl_latency_ms(|| {
                driver.inject_keyboard(ArKeyPacket {
                    make_code: SCANCODE_LSHIFT,
                    flags: KEY_MAKE,
                })
            });
            *last_latency_ms = lat;
            res.map_err(|_| AbortReason::IoctlFailure)?;
            MotorRt::hybrid_sleep_ms(6.0);
        }

        let key_res =
            inject_scancode_tap(make_code, driver, guard, fg_probe, motor, *last_latency_ms);

        if shift {
            // Release Shift even if typing aborted mid-chord to avoid a stuck Shift key.
            let (up_res, lat) = MotorRt::measure_ioctl_latency_ms(|| {
                driver.inject_keyboard(ArKeyPacket {
                    make_code: SCANCODE_LSHIFT,
                    flags: KEY_BREAK,
                })
            });
            *last_latency_ms = lat;
            if key_res.is_ok() {
                up_res.map_err(|_| AbortReason::IoctlFailure)?;
            }
        }
        *last_latency_ms = key_res?;

        let dt = motor.next_keystroke_dt_ms(62.0, *last_latency_ms);
        interruptible_wait_ms(guard, fg_probe, dt)?;
    }
    Ok(())
}

fn inject_scancode_edge(
    make_code: u16,
    is_make: bool,
    driver: &dyn HidDriverTransport,
    guard: &AuthorityGuard,
    fg_probe: &dyn ForegroundWindowProbe,
) -> Result<f64, AbortReason> {
    guard.verify_active(fg_probe)?;
    let ext = if is_extended_make_code(make_code) {
        KEY_E0
    } else {
        0
    };
    let edge_flag = if is_make { KEY_MAKE } else { KEY_BREAK };
    let (res, lat) = MotorRt::measure_ioctl_latency_ms(|| {
        driver.inject_keyboard(ArKeyPacket {
            make_code,
            flags: edge_flag | ext,
        })
    });
    res.map_err(|_| AbortReason::IoctlFailure)?;
    Ok(lat)
}

fn inject_scancode_tap(
    make_code: u16,
    driver: &dyn HidDriverTransport,
    guard: &AuthorityGuard,
    fg_probe: &dyn ForegroundWindowProbe,
    motor: &mut MotorRt,
    last_latency_ms: f64,
) -> Result<f64, AbortReason> {
    guard.verify_active(fg_probe)?;
    let ext = if is_extended_make_code(make_code) {
        KEY_E0
    } else {
        0
    };

    let (down_res, down_lat) = MotorRt::measure_ioctl_latency_ms(|| {
        driver.inject_keyboard(ArKeyPacket {
            make_code,
            flags: KEY_MAKE | ext,
        })
    });
    down_res.map_err(|_| AbortReason::IoctlFailure)?;

    let hold_ms = motor.next_keystroke_dt_ms(28.0, down_lat).clamp(10.0, 65.0);
    let wait_res = interruptible_wait_ms(guard, fg_probe, hold_ms);

    let (up_res, up_lat) = MotorRt::measure_ioctl_latency_ms(|| {
        driver.inject_keyboard(ArKeyPacket {
            make_code,
            flags: KEY_BREAK | ext,
        })
    });
    wait_res?;
    up_res.map_err(|_| AbortReason::IoctlFailure)?;
    let _ = last_latency_ms;
    Ok(up_lat)
}

#[allow(clippy::too_many_arguments)]
fn inject_pointer_click(
    target_box: crate::state_machine::UiRect,
    button: MouseButton,
    driver: &dyn HidDriverTransport,
    guard: &AuthorityGuard,
    fg_probe: &dyn ForegroundWindowProbe,
    screen_probe: &dyn ScreenProbe,
    motor: &mut MotorRt,
    mut last_latency_ms: f64,
) -> Result<f64, AbortReason> {
    guard.verify_active(fg_probe)?;
    let geom = screen_probe.snapshot();
    let (tx, ty) = motor.clamp_target_safe_zone(target_box);
    let start = (geom.cursor_x as f64, geom.cursor_y as f64);
    let end = (tx as f64, ty as f64);

    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let distance = (dx * dx + dy * dy).sqrt();
    let width = (target_box.right - target_box.left).abs().max(4) as f64;
    let total_ms = motor.fitts_movement_ms(distance, width);
    let steps = ((total_ms / 8.0).ceil() as usize).clamp(4, 180);
    let slice_ms = (total_ms / steps as f64).clamp(4.0, 25.0);

    for i in 1..=steps {
        guard.verify_active(fg_probe)?;
        let tau = i as f64 / steps as f64;
        let (px, py) = if i == steps {
            (tx, ty)
        } else {
            motor.next_pointer_tick(start, end, tau)
        };
        let (nx, ny) = geom.normalize_point(px, py);
        let (res, lat) = MotorRt::measure_ioctl_latency_ms(|| {
            driver.inject_mouse(ArMousePacket {
                flags: MOUSE_MOVE_ABSOLUTE | MOUSE_VIRTUAL_DESKTOP,
                button_flags: 0,
                button_data: 0,
                last_x: nx,
                last_y: ny,
            })
        });
        last_latency_ms = lat;
        res.map_err(|_| AbortReason::IoctlFailure)?;
        if i < steps {
            interruptible_wait_ms(guard, fg_probe, slice_ms)?;
        }
    }

    guard.verify_active(fg_probe)?;
    let (final_nx, final_ny) = geom.normalize_point(tx, ty);
    let (down_flag, up_flag) = match button {
        MouseButton::Left => (MOUSE_LEFT_BUTTON_DOWN, MOUSE_LEFT_BUTTON_UP),
        MouseButton::Right => (MOUSE_RIGHT_BUTTON_DOWN, MOUSE_RIGHT_BUTTON_UP),
    };

    let (down_res, down_lat) = MotorRt::measure_ioctl_latency_ms(|| {
        driver.inject_mouse(ArMousePacket {
            flags: MOUSE_MOVE_ABSOLUTE | MOUSE_VIRTUAL_DESKTOP,
            button_flags: down_flag,
            button_data: 0,
            last_x: final_nx,
            last_y: final_ny,
        })
    });
    down_res.map_err(|_| AbortReason::IoctlFailure)?;

    let dwell = motor.next_keystroke_dt_ms(32.0, down_lat).clamp(12.0, 75.0);
    let wait_res = interruptible_wait_ms(guard, fg_probe, dwell);

    let (up_res, up_lat) = MotorRt::measure_ioctl_latency_ms(|| {
        driver.inject_mouse(ArMousePacket {
            flags: MOUSE_MOVE_ABSOLUTE | MOUSE_VIRTUAL_DESKTOP,
            button_flags: up_flag,
            button_data: 0,
            last_x: final_nx,
            last_y: final_ny,
        })
    });
    wait_res?;
    up_res.map_err(|_| AbortReason::IoctlFailure)?;
    let _ = last_latency_ms;
    Ok(up_lat)
}

fn interruptible_wait_ms(
    guard: &AuthorityGuard,
    fg_probe: &dyn ForegroundWindowProbe,
    total_ms: f64,
) -> Result<(), AbortReason> {
    let mut remaining = total_ms.max(0.0);
    while remaining > 0.0 {
        guard.verify_active(fg_probe)?;
        let chunk = remaining.min(25.0);
        MotorRt::hybrid_sleep_ms(chunk);
        remaining -= chunk;
    }
    guard.verify_active(fg_probe)?;
    Ok(())
}

fn is_extended_make_code(make_code: u16) -> bool {
    matches!(make_code, 0x47 | 0x48 | 0x4B | 0x4D | 0x4F | 0x50 | 0x53)
}

/// Maps printable US-QWERTY ASCII plus newline/tab to `(set1_make_code, shift_required)`.
pub fn ascii_to_scancode(ch: char) -> Option<(u16, bool)> {
    let pair = match ch {
        'a' => (0x1E, false),
        'A' => (0x1E, true),
        'b' => (0x30, false),
        'B' => (0x30, true),
        'c' => (0x2E, false),
        'C' => (0x2E, true),
        'd' => (0x20, false),
        'D' => (0x20, true),
        'e' => (0x12, false),
        'E' => (0x12, true),
        'f' => (0x21, false),
        'F' => (0x21, true),
        'g' => (0x22, false),
        'G' => (0x22, true),
        'h' => (0x23, false),
        'H' => (0x23, true),
        'i' => (0x17, false),
        'I' => (0x17, true),
        'j' => (0x24, false),
        'J' => (0x24, true),
        'k' => (0x25, false),
        'K' => (0x25, true),
        'l' => (0x26, false),
        'L' => (0x26, true),
        'm' => (0x32, false),
        'M' => (0x32, true),
        'n' => (0x31, false),
        'N' => (0x31, true),
        'o' => (0x18, false),
        'O' => (0x18, true),
        'p' => (0x19, false),
        'P' => (0x19, true),
        'q' => (0x10, false),
        'Q' => (0x10, true),
        'r' => (0x13, false),
        'R' => (0x13, true),
        's' => (0x1F, false),
        'S' => (0x1F, true),
        't' => (0x14, false),
        'T' => (0x14, true),
        'u' => (0x16, false),
        'U' => (0x16, true),
        'v' => (0x2F, false),
        'V' => (0x2F, true),
        'w' => (0x11, false),
        'W' => (0x11, true),
        'x' => (0x2D, false),
        'X' => (0x2D, true),
        'y' => (0x15, false),
        'Y' => (0x15, true),
        'z' => (0x2C, false),
        'Z' => (0x2C, true),
        '1' => (0x02, false),
        '!' => (0x02, true),
        '2' => (0x03, false),
        '@' => (0x03, true),
        '3' => (0x04, false),
        '#' => (0x04, true),
        '4' => (0x05, false),
        '$' => (0x05, true),
        '5' => (0x06, false),
        '%' => (0x06, true),
        '6' => (0x07, false),
        '^' => (0x07, true),
        '7' => (0x08, false),
        '&' => (0x08, true),
        '8' => (0x09, false),
        '*' => (0x09, true),
        '9' => (0x0A, false),
        '(' => (0x0A, true),
        '0' => (0x0B, false),
        ')' => (0x0B, true),
        '-' => (0x0C, false),
        '_' => (0x0C, true),
        '=' => (0x0D, false),
        '+' => (0x0D, true),
        '\t' => (0x0F, false),
        '[' => (0x1A, false),
        '{' => (0x1A, true),
        ']' => (0x1B, false),
        '}' => (0x1B, true),
        '\n' | '\r' => (0x1C, false),
        ';' => (0x27, false),
        ':' => (0x27, true),
        '\'' => (0x28, false),
        '"' => (0x28, true),
        '`' => (0x29, false),
        '~' => (0x29, true),
        '\\' => (0x2B, false),
        '|' => (0x2B, true),
        ',' => (0x33, false),
        '<' => (0x33, true),
        '.' => (0x34, false),
        '>' => (0x34, true),
        '/' => (0x35, false),
        '?' => (0x35, true),
        ' ' => (0x39, false),
        _ => return None,
    };
    Some(pair)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::*;
    use crate::hid_ioctl::{DriverError, KernelTrigger};
    use crate::keyring_store::InMemorySecretVault;
    use crate::state_machine::{ImePolicy, LockedTarget, UiRect};

    #[derive(Default)]
    struct MockDriver {
        keys: Mutex<Vec<ArKeyPacket>>,
        mice: Mutex<Vec<ArMousePacket>>,
    }

    impl HidDriverTransport for MockDriver {
        fn set_armed(&self, _armed: bool) -> Result<(), DriverError> {
            Ok(())
        }
        fn get_armed(&self) -> Result<bool, DriverError> {
            Ok(false)
        }
        fn inject_keyboard(&self, packet: ArKeyPacket) -> Result<(), DriverError> {
            self.keys.lock().unwrap().push(packet);
            Ok(())
        }
        fn inject_mouse(&self, packet: ArMousePacket) -> Result<(), DriverError> {
            self.mice.lock().unwrap().push(packet);
            Ok(())
        }
        fn wait_trigger(&self) -> Result<KernelTrigger, DriverError> {
            Err(DriverError::Canceled)
        }
        fn cancel_pending_io(&self) {}
    }

    struct MockFg {
        hwnd: u64,
    }

    impl ForegroundWindowProbe for MockFg {
        fn foreground_hwnd(&self) -> u64 {
            self.hwnd
        }
    }

    struct MockScreen;
    impl ScreenProbe for MockScreen {
        fn snapshot(&self) -> ScreenGeometry {
            ScreenGeometry {
                origin_x: 0,
                origin_y: 0,
                width: 1920,
                height: 1080,
                cursor_x: 10,
                cursor_y: 10,
            }
        }
    }

    struct MockClientArea;

    impl ClientAreaProbe for MockClientArea {
        fn client_area_screen_rect(&self, _target_hwnd: u64) -> Result<UiRect, AbortReason> {
            Ok(UiRect {
                left: 100,
                top: 100,
                right: 900,
                bottom: 700,
            })
        }
    }

    struct FixedIme(ImeCheckOutcome);
    impl ImeProbe for FixedIme {
        fn query(&self, _hwnd: u64) -> ImeCheckOutcome {
            self.0
        }
    }

    #[test]
    fn executes_sequence_with_ime_toggle_secret_and_click() {
        let driver = MockDriver::default();
        let mut guard = AuthorityGuard::new();
        guard.bind_target(LockedTarget {
            hwnd: 777,
            exe_path: "C:\\App\\Portal.exe".to_string(),
        });
        let fg = MockFg { hwnd: 777 };
        let vault = InMemorySecretVault::new();
        vault.write_secret("PIN", "A1").unwrap();

        let seq = ActionSequence {
            id: "seq1".to_string(),
            name: "Run".to_string(),
            assume_english_ime: ImePolicy::AbortOnBlock,
            steps: vec![
                ActionStep::PointerClick {
                    target_box: UiRect {
                        left: 100,
                        top: 200,
                        right: 300,
                        bottom: 400,
                    },
                    button: MouseButton::Left,
                },
                ActionStep::TypeSecret {
                    token: "{{SECRET:PIN}}".to_string(),
                },
                ActionStep::KeyPress { make_code: 0x1C },
            ],
        };

        execute_sequence(
            &seq,
            42,
            &driver,
            &guard,
            &fg,
            &MockScreen,
            &MockClientArea,
            &FixedIme(ImeCheckOutcome::NeedsHangulToggle),
            &vault,
        )
        .unwrap();

        let keys = driver.keys.lock().unwrap();
        let mice = driver.mice.lock().unwrap();
        assert!(mice.len() >= 6);
        let last_mouse = mice.last().unwrap();
        let button_flags = last_mouse.button_flags;
        assert_eq!(button_flags, MOUSE_LEFT_BUTTON_UP);

        // Hangul toggle make+break comes before secret 'A' (LShift + 'a') and '1', then Enter.
        let make_codes: Vec<u16> = keys.iter().map(|k| k.make_code).collect();
        assert_eq!(make_codes[0], SCANCODE_HANGUL_ENG_TOGGLE);
        assert_eq!(make_codes[1], SCANCODE_HANGUL_ENG_TOGGLE);
        assert!(make_codes.contains(&SCANCODE_LSHIFT));
        assert!(make_codes.contains(&0x1E)); // 'A'
        assert!(make_codes.contains(&0x02)); // '1'
        assert_eq!(*make_codes.last().unwrap(), 0x1C);
    }

    #[test]
    fn aborts_on_uipi_when_policy_is_abort_on_block() {
        let driver = MockDriver::default();
        let mut guard = AuthorityGuard::new();
        guard.bind_target(LockedTarget {
            hwnd: 55,
            exe_path: "C:\\App\\target.exe".to_string(),
        });
        let fg = MockFg { hwnd: 55 };
        let seq = ActionSequence {
            id: "seq1".to_string(),
            name: "Run".to_string(),
            assume_english_ime: ImePolicy::AbortOnBlock,
            steps: vec![ActionStep::TypeText {
                text: "hi".to_string(),
            }],
        };

        let err = execute_sequence(
            &seq,
            9,
            &driver,
            &guard,
            &fg,
            &MockScreen,
            &MockClientArea,
            &FixedIme(ImeCheckOutcome::BlockedByUipi),
            &InMemorySecretVault::new(),
        )
        .unwrap_err();
        assert_eq!(err, AbortReason::ImeBlocked);
        assert!(driver.keys.lock().unwrap().is_empty());
    }

    struct AbortingFg {
        hwnd: u64,
        flag: AtomicBool,
    }

    impl ForegroundWindowProbe for AbortingFg {
        fn foreground_hwnd(&self) -> u64 {
            if self.flag.load(Ordering::Acquire) {
                999
            } else {
                self.hwnd
            }
        }
    }

    #[test]
    fn aborts_immediately_when_emergency_flag_set() {
        let driver = MockDriver::default();
        let mut guard = AuthorityGuard::new();
        guard.bind_target(LockedTarget {
            hwnd: 10,
            exe_path: "C:\\App\\target.exe".to_string(),
        });
        guard.signal_emergency_abort();

        let fg = AbortingFg {
            hwnd: 10,
            flag: AtomicBool::new(false),
        };
        let seq = ActionSequence {
            id: "seq1".to_string(),
            name: "Run".to_string(),
            assume_english_ime: ImePolicy::AssumeEnglishOnBlock,
            steps: vec![ActionStep::TypeText {
                text: "abcdef".to_string(),
            }],
        };

        let err = execute_sequence(
            &seq,
            1,
            &driver,
            &guard,
            &fg,
            &MockScreen,
            &MockClientArea,
            &FixedIme(ImeCheckOutcome::EnglishReady),
            &InMemorySecretVault::new(),
        )
        .unwrap_err();
        assert_eq!(err, AbortReason::PhysicalEscAbort);
        assert!(driver.keys.lock().unwrap().is_empty());

        guard.reset_abort();
        fg.flag.store(true, Ordering::Release);
        let focus_err = execute_sequence(
            &seq,
            1,
            &driver,
            &guard,
            &fg,
            &MockScreen,
            &MockClientArea,
            &FixedIme(ImeCheckOutcome::EnglishReady),
            &InMemorySecretVault::new(),
        )
        .unwrap_err();
        assert_eq!(focus_err, AbortReason::FocusLost);
        assert!(driver.keys.lock().unwrap().is_empty());
    }

    struct RecordingClientArea {
        calls: AtomicUsize,
    }

    impl ClientAreaProbe for RecordingClientArea {
        fn client_area_screen_rect(&self, target_hwnd: u64) -> Result<UiRect, AbortReason> {
            assert_eq!(target_hwnd, 777);
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(UiRect {
                left: 100,
                top: 100,
                right: 900,
                bottom: 700,
            })
        }
    }

    #[test]
    fn normalized_click_queries_live_client_area_and_uses_its_screen_position() {
        let driver = MockDriver::default();
        let mut guard = AuthorityGuard::new();
        guard.bind_target(LockedTarget {
            hwnd: 777,
            exe_path: "C:\\App\\Portal.exe".to_string(),
        });
        let client_area = RecordingClientArea {
            calls: AtomicUsize::new(0),
        };
        let sequence = ActionSequence {
            id: "relative-click".to_string(),
            name: "Relative click".to_string(),
            assume_english_ime: ImePolicy::AssumeEnglishOnBlock,
            steps: vec![ActionStep::PointerClickNormalized {
                rect: ar_posix::NormalizedRect {
                    left: 250,
                    top: 250,
                    right: 750,
                    bottom: 750,
                },
                button: MouseButton::Left,
            }],
        };

        execute_sequence(
            &sequence,
            42,
            &driver,
            &guard,
            &MockFg { hwnd: 777 },
            &MockScreen,
            &client_area,
            &FixedIme(ImeCheckOutcome::EnglishReady),
            &InMemorySecretVault::new(),
        )
        .unwrap();

        assert_eq!(client_area.calls.load(Ordering::SeqCst), 1);
        let mice = driver.mice.lock().unwrap();
        let final_packet = mice.last().unwrap();
        let final_x = final_packet.last_x;
        let final_y = final_packet.last_y;
        assert_eq!(final_x, (500_f64 / 1919.0 * 65535.0).round() as i32);
        assert_eq!(final_y, (400_f64 / 1079.0 * 65535.0).round() as i32);
    }

    #[test]
    fn normalized_rect_center_maps_inclusive_boundaries_to_client_pixels() {
        let area = UiRect {
            left: -200,
            top: 50,
            right: 800,
            bottom: 650,
        };
        let center = normalized_rect_center_to_screen(
            ar_posix::NormalizedRect {
                left: 0,
                top: 0,
                right: 1000,
                bottom: 1000,
            },
            area,
        )
        .unwrap();
        assert_eq!((center.left, center.top), (300, 350));

        let top_left = normalized_rect_center_to_screen(
            ar_posix::NormalizedRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            area,
        )
        .unwrap();
        assert_eq!((top_left.left, top_left.top), (-200, 50));
    }
}
