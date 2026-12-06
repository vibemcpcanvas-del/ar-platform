//! `[MOD-02]` Target window authority guard (`S5`–`S8`).
//!
//! Owns:
//! - Target `HWND` and executable path binding (`[STEP-05]`).
//! - Continuous foreground window verification during `S7`–`S8`.
//! - Atomic emergency abort signaling (`ESC` or focus loss).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::state_machine::{AbortReason, LockedTarget};

/// Abstraction over OS foreground window lookup so tests remain deterministic.
pub trait ForegroundWindowProbe: Send + Sync {
    fn foreground_hwnd(&self) -> u64;
}

/// Live Win32 foreground window probe (`GetForegroundWindow`).
#[cfg(windows)]
pub struct Win32ForegroundProbe;

#[cfg(windows)]
impl ForegroundWindowProbe for Win32ForegroundProbe {
    fn foreground_hwnd(&self) -> u64 {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let hwnd = unsafe { GetForegroundWindow() };
        hwnd.0 as usize as u64
    }
}

#[cfg(not(windows))]
pub struct Win32ForegroundProbe;

#[cfg(not(windows))]
impl ForegroundWindowProbe for Win32ForegroundProbe {
    fn foreground_hwnd(&self) -> u64 {
        0
    }
}

/// Authority guard enforcing that `S8` only runs while the locked `HWND` is foreground
/// and no emergency abort has been signaled.
#[derive(Clone)]
pub struct AuthorityGuard {
    locked: Option<LockedTarget>,
    abort_flag: Arc<AtomicBool>,
}

impl Default for AuthorityGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl AuthorityGuard {
    pub fn new() -> Self {
        Self {
            locked: None,
            abort_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn bind_target(&mut self, target: LockedTarget) {
        self.abort_flag.store(false, Ordering::SeqCst);
        self.locked = Some(target);
    }

    pub fn clear_target(&mut self) {
        self.locked = None;
        self.abort_flag.store(false, Ordering::SeqCst);
    }

    pub fn locked_target(&self) -> Option<&LockedTarget> {
        self.locked.as_ref()
    }

    /// Returns a cloneable atomic handle so the kernel trigger listener can signal `ESC` abort.
    pub fn abort_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.abort_flag)
    }

    pub fn signal_emergency_abort(&self) {
        self.abort_flag.store(true, Ordering::SeqCst);
    }

    pub fn reset_abort(&self) {
        self.abort_flag.store(false, Ordering::SeqCst);
    }

    /// Verifies both abort flag and foreground `HWND == locked.hwnd`.
    pub fn verify_active(&self, probe: &dyn ForegroundWindowProbe) -> Result<(), AbortReason> {
        if self.abort_flag.load(Ordering::SeqCst) {
            return Err(AbortReason::PhysicalEscAbort);
        }
        let Some(target) = &self.locked else {
            return Err(AbortReason::FocusLost);
        };
        if probe.foreground_hwnd() != target.hwnd {
            return Err(AbortReason::FocusLost);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StaticProbe(u64);
    impl ForegroundWindowProbe for StaticProbe {
        fn foreground_hwnd(&self) -> u64 {
            self.0
        }
    }

    #[test]
    fn guard_enforces_hwnd_and_abort() {
        let mut guard = AuthorityGuard::new();
        assert_eq!(
            guard.verify_active(&StaticProbe(42)),
            Err(AbortReason::FocusLost)
        );

        guard.bind_target(LockedTarget {
            hwnd: 42,
            exe_path: r"C:\App\target.exe".to_string(),
        });
        assert_eq!(guard.verify_active(&StaticProbe(42)), Ok(()));
        assert_eq!(
            guard.verify_active(&StaticProbe(99)),
            Err(AbortReason::FocusLost)
        );

        guard.signal_emergency_abort();
        assert_eq!(
            guard.verify_active(&StaticProbe(42)),
            Err(AbortReason::PhysicalEscAbort)
        );
    }
}
