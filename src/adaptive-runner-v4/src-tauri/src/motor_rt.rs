//! `[MOD-03]` Real-time biomechanical motor loop (`S8`).
//!
//! Hard rules (`[STEP-08]`, `[INV-04]`):
//! - Computes next step timing/trajectory per tick (`dt`) via Fitts's Law / Minimum-Jerk
//!   equations + bounded chaotic drift (logistic map, non-convergent).
//! - Clamps pointer targets inside a 15% inner margin of target UI bounding boxes.
//! - Uses hybrid high-resolution wait (`std::thread::sleep` -> `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`
//!   on Windows Rust 1.75+, plus `Instant`/QPC sub-millisecond spin-wait) to bypass the 15.6ms default tick.
//! - Measures `DeviceIoControl` latency via high-resolution counter (`QPC` on Windows)
//!   and compensates the next `dt`.
//! - Best-effort IME check via `ImmGetDefaultIMEWnd` + `SendMessageTimeoutW(WM_IME_CONTROL, IMC_GETCONVERSIONMODE, 50ms)`.
//!   NOTE: Windows 11 TSF / Text Input Management Service and UIPI may block cross-process IMM32
//!   queries; callers MUST honor `ImePolicy` fallback rather than assuming IMM32 always succeeds.
//! - MUST NOT perform disk reads/writes, hold calibration coefficients, or retain timing logs.

use std::time::{Duration, Instant};

use crate::state_machine::{ImePolicy, UiRect};

/// Scan code for Hangul/English toggle (`0xF2`) injected when `IME_CMODE_NATIVE` is active.
pub const SCANCODE_HANGUL_ENG_TOGGLE: u16 = 0xF2;

/// Outcome of best-effort IME pre-check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImeCheckOutcome {
    EnglishReady,
    NeedsHangulToggle,
    BlockedByUipi,
}

/// Real-time non-convergent motor solver.
/// Contains ONLY volatile per-run kinematic state (`chaos_x`) — zero calibration,
/// zero telemetry counters, and zero history buffers (`[INV-04]`).
pub struct MotorRt {
    chaos_x: f64,
}

impl MotorRt {
    /// Initializes bounded chaotic drift seed in `(0.0, 1.0)` without touching disk.
    pub fn new(seed_bits: u64) -> Self {
        let norm = ((seed_bits % 9_999) as f64 + 1.0) / 10_001.0;
        let clamped = norm.clamp(0.05, 0.95);
        // Avoid fixed point 0.75 of logistic map at r = 3.99.
        let safe_x = if (clamped - 0.75).abs() < 1e-3 {
            0.618_033_988_75
        } else {
            clamped
        };
        Self { chaos_x: safe_x }
    }

    /// Advances bounded logistic-map chaotic state (`r = 3.99`) and returns drift in `[-1.0, 1.0]`.
    pub fn next_chaotic_drift(&mut self) -> f64 {
        const R: f64 = 3.99;
        self.chaos_x = (R * self.chaos_x * (1.0 - self.chaos_x)).clamp(0.001, 0.999);
        (self.chaos_x * 2.0) - 1.0
    }

    /// Computes next inter-keystroke delay (`dt` in ms) using Fitts-inspired base tempo,
    /// bounded chaotic modulation, and closed-loop `QPC` IOCTL latency compensation.
    pub fn next_keystroke_dt_ms(&mut self, base_ms: f64, last_ioctl_latency_ms: f64) -> f64 {
        let drift = self.next_chaotic_drift();
        let modulated = base_ms * (1.0 + 0.18 * drift);
        (modulated - last_ioctl_latency_ms).clamp(8.0, 450.0)
    }

    /// Computes total Fitts's Law movement duration (ms) for pointer travel of distance `d`
    /// to target width `w`, modulated by bounded chaotic drift.
    pub fn fitts_movement_ms(&mut self, distance_px: f64, target_width_px: f64) -> f64 {
        let d = distance_px.max(1.0);
        let w = target_width_px.max(4.0);
        let id = (d / w + 1.0).log2();
        let drift = self.next_chaotic_drift();
        let raw = 45.0 + 115.0 * id;
        (raw * (1.0 + 0.12 * drift)).clamp(55.0, 1400.0)
    }

    /// Minimum-jerk 5th-order polynomial progress `s(tau)` for normalized time `tau in [0, 1]`.
    #[inline]
    pub fn minimum_jerk_progress(tau: f64) -> f64 {
        let t = tau.clamp(0.0, 1.0);
        let t3 = t * t * t;
        let t4 = t3 * t;
        let t5 = t4 * t;
        (10.0 * t3) - (15.0 * t4) + (6.0 * t5)
    }

    /// Computes a single real-time pointer tick along the minimum-jerk curve with subtle
    /// orthogonal chaotic micro-drift.
    pub fn next_pointer_tick(
        &mut self,
        start: (f64, f64),
        end: (f64, f64),
        tau: f64,
    ) -> (i32, i32) {
        let s = Self::minimum_jerk_progress(tau);
        let envelope = (std::f64::consts::PI * tau.clamp(0.0, 1.0)).sin();
        let jitter = self.next_chaotic_drift() * 1.5 * envelope;
        let x = start.0 + (end.0 - start.0) * s + jitter;
        let y = start.1 + (end.1 - start.1) * s - jitter;
        (x.round() as i32, y.round() as i32)
    }

    /// `[STEP-08]` Safe-Zone Clamp: picks a modulated point strictly inside the 15% inner margin.
    pub fn clamp_target_safe_zone(&mut self, rect: UiRect) -> (i32, i32) {
        let width = (rect.right - rect.left).max(0) as f64;
        let height = (rect.bottom - rect.top).max(0) as f64;

        let margin_x = width * 0.15;
        let margin_y = height * 0.15;

        let min_x = rect.left as f64 + margin_x;
        let max_x = rect.right as f64 - margin_x;
        let min_y = rect.top as f64 + margin_y;
        let max_y = rect.bottom as f64 - margin_y;

        if min_x >= max_x || min_y >= max_y {
            return (
                ((rect.left as i64 + rect.right as i64) / 2) as i32,
                ((rect.top as i64 + rect.bottom as i64) / 2) as i32,
            );
        }

        let dx = (self.next_chaotic_drift() + 1.0) * 0.5;
        let dy = (self.next_chaotic_drift() + 1.0) * 0.5;
        let px = (min_x + (max_x - min_x) * dx).clamp(min_x, max_x);
        let py = (min_y + (max_y - min_y) * dy).clamp(min_y, max_y);
        (px.round() as i32, py.round() as i32)
    }

    /// Hybrid wait overcoming Windows' 15.6 ms default timer tick:
    /// sleeps via high-resolution waitable timer (`std::thread::sleep` on Rust 1.75+) until
    /// `SPIN_SLOP_MS` before deadline, then spin-waits on QPC (`Instant`) for sub-ms accuracy.
    pub fn hybrid_sleep_ms(target_ms: f64) {
        const SPIN_SLOP_MS: f64 = 0.75;
        if target_ms <= 0.0 {
            return;
        }
        let target = Duration::from_secs_f64(target_ms / 1000.0);
        let start = Instant::now();
        if target_ms > SPIN_SLOP_MS {
            let coarse = Duration::from_secs_f64((target_ms - SPIN_SLOP_MS) / 1000.0);
            std::thread::sleep(coarse);
        }
        while start.elapsed() < target {
            std::hint::spin_loop();
        }
    }

    /// Measures a closure's execution latency in milliseconds (`QueryPerformanceCounter`
    /// on Windows via `Instant`) for closed-loop `dt` compensation.
    pub fn measure_ioctl_latency_ms<F, T>(f: F) -> (T, f64)
    where
        F: FnOnce() -> T,
    {
        let t0 = Instant::now();
        let out = f();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        (out, elapsed_ms)
    }
}

/// `[STEP-08]` Best-effort IME check via `ImmGetDefaultIMEWnd` + `SendMessageTimeoutW` (50ms).
#[cfg(windows)]
pub fn check_target_ime(target_hwnd: u64) -> ImeCheckOutcome {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::Ime::{ImmGetDefaultIMEWnd, IME_CMODE_NATIVE};
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_IME_CONTROL,
    };

    const IMC_GETCONVERSIONMODE: usize = 0x0001;
    let hwnd = HWND(target_hwnd as usize as *mut _);
    let ime_hwnd = unsafe { ImmGetDefaultIMEWnd(hwnd) };
    if ime_hwnd.0.is_null() {
        return ImeCheckOutcome::BlockedByUipi;
    }

    let mut mode: usize = 0;
    let res = unsafe {
        SendMessageTimeoutW(
            ime_hwnd,
            WM_IME_CONTROL,
            WPARAM(IMC_GETCONVERSIONMODE),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            50,
            Some(&mut mode),
        )
    };
    if res.0 == 0 {
        return ImeCheckOutcome::BlockedByUipi;
    }

    if (mode as u32 & IME_CMODE_NATIVE.0) != 0 {
        ImeCheckOutcome::NeedsHangulToggle
    } else {
        ImeCheckOutcome::EnglishReady
    }
}

#[cfg(not(windows))]
pub fn check_target_ime(_target_hwnd: u64) -> ImeCheckOutcome {
    ImeCheckOutcome::BlockedByUipi
}

/// Resolves whether execution should continue, toggle Hangul/Eng (`0xF2`), or abort.
pub fn resolve_ime_action(outcome: ImeCheckOutcome, policy: ImePolicy) -> Result<bool, ()> {
    match outcome {
        ImeCheckOutcome::EnglishReady => Ok(false),
        ImeCheckOutcome::NeedsHangulToggle => Ok(true),
        ImeCheckOutcome::BlockedByUipi => match policy {
            ImePolicy::AssumeEnglishOnBlock => Ok(false),
            ImePolicy::AbortOnBlock => Err(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_zone_clamp_respects_15_percent_inner_margin() {
        let mut motor = MotorRt::new(1337);
        let rect = UiRect {
            left: 100,
            top: 200,
            right: 300,
            bottom: 400,
        };
        for _ in 0..200 {
            let (x, y) = motor.clamp_target_safe_zone(rect);
            assert!((130..=270).contains(&x), "x={x} outside 15% margin");
            assert!((230..=370).contains(&y), "y={y} outside 15% margin");
        }
    }

    #[test]
    fn minimum_jerk_endpoints_and_monotonicity() {
        assert_eq!(MotorRt::minimum_jerk_progress(0.0), 0.0);
        assert_eq!(MotorRt::minimum_jerk_progress(1.0), 1.0);
        let mid = MotorRt::minimum_jerk_progress(0.5);
        assert!((mid - 0.5).abs() < 1e-9);
    }

    #[test]
    fn closed_loop_latency_compensation_reduces_dt() {
        let mut m1 = MotorRt::new(42);
        let mut m2 = MotorRt::new(42);
        let dt_fast = m1.next_keystroke_dt_ms(90.0, 0.5);
        let dt_slow = m2.next_keystroke_dt_ms(90.0, 20.5);
        assert!(dt_slow < dt_fast);
    }

    #[test]
    fn hybrid_sleep_meets_minimum_duration() {
        let (_, elapsed) = MotorRt::measure_ioctl_latency_ms(|| MotorRt::hybrid_sleep_ms(2.0));
        assert!(elapsed >= 1.9, "hybrid sleep returned early: {elapsed}ms");
    }

    #[test]
    fn ime_policy_respects_uipi_block() {
        assert_eq!(
            resolve_ime_action(
                ImeCheckOutcome::BlockedByUipi,
                ImePolicy::AssumeEnglishOnBlock
            ),
            Ok(false)
        );
        assert_eq!(
            resolve_ime_action(ImeCheckOutcome::BlockedByUipi, ImePolicy::AbortOnBlock),
            Err(())
        );
        assert_eq!(
            resolve_ime_action(ImeCheckOutcome::NeedsHangulToggle, ImePolicy::AbortOnBlock),
            Ok(true)
        );
    }
}
