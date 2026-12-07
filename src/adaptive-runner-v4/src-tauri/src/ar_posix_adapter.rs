//! Adapter between the ar-posix contract and the existing fail-closed kernel state machine.

use std::sync::Arc;

use ar_posix::{
    ActionSequenceV1, ArPosixKernel, KernelStatus, PosixErrno, PosixOp, SyscallResponse, WindowInfo,
};

use crate::authority_guard::{AuthorityGuard, ForegroundWindowProbe, Win32ForegroundProbe};
use crate::hid_ioctl::{ArKeyPacket, DriverError, HidDriverTransport, KEY_BREAK, KEY_E0};
use crate::keyring_store::{missing_secret_aliases, os_secret_vault, SecretVault};
use crate::motor_executor::{
    execute_sequence, ClientAreaProbe, ImeProbe, LiveImeProbe, ScreenProbe, Win32ClientAreaProbe,
    Win32ScreenProbe,
};
use crate::sequence_store::{SequenceStore, SequenceStoreError};
use crate::state_machine::{
    AbortReason, ActionSequence, ActionStep, Event, ImePolicy, LockedTarget, MouseButton, State,
    StateMachine,
};
use crate::window_picker::{list_visible_windows, WindowCandidate};

pub trait WindowProvider: Send + Sync {
    fn visible_windows(&self) -> Vec<WindowCandidate>;
}

pub struct LiveWindowProvider;

impl WindowProvider for LiveWindowProvider {
    fn visible_windows(&self) -> Vec<WindowCandidate> {
        list_visible_windows()
    }
}

pub struct ArPosixKernelAdapter {
    fsm: StateMachine,
    guard: AuthorityGuard,
    driver: Arc<dyn HidDriverTransport>,
    vault: Arc<dyn SecretVault>,
    sequence_store: SequenceStore,
    windows: Arc<dyn WindowProvider>,
    target_hwnd: Option<u64>,
}

impl ArPosixKernelAdapter {
    pub fn new(driver: Arc<dyn HidDriverTransport>, target_hwnd: Option<u64>) -> Self {
        Self::with_components(
            driver,
            Arc::from(os_secret_vault()),
            SequenceStore::new(SequenceStore::default_app_dir()),
            Arc::new(LiveWindowProvider),
            target_hwnd,
        )
    }

    pub fn with_components(
        driver: Arc<dyn HidDriverTransport>,
        vault: Arc<dyn SecretVault>,
        sequence_store: SequenceStore,
        windows: Arc<dyn WindowProvider>,
        target_hwnd: Option<u64>,
    ) -> Self {
        let mut fsm = StateMachine::new();
        let _ = fsm.apply(Event::EvBootCheck {
            driver_ready: true,
            failure_reason: None,
        });

        Self {
            fsm,
            guard: AuthorityGuard::new(),
            driver,
            vault,
            sequence_store,
            windows,
            target_hwnd,
        }
    }

    fn state_name(&self) -> &'static str {
        state_name(self.fsm.state())
    }

    fn error<T>(&self, errno: PosixErrno, hint: &'static str) -> SyscallResponse<T> {
        SyscallResponse::err(errno, self.state_name(), Some(hint.to_owned()))
    }

    fn arm_error(&self, errno: PosixErrno, hint: &'static str) -> SyscallResponse<()> {
        self.error(errno, hint)
    }
}

impl ArPosixKernel for ArPosixKernelAdapter {
    fn list_windows(&self) -> SyscallResponse<Vec<WindowInfo>> {
        windows_response(self.windows.visible_windows(), self.state_name())
    }

    fn arm_sequence(&mut self, sequence: &ActionSequenceV1) -> SyscallResponse<()> {
        if sequence.validate().is_err() {
            return self.arm_error(PosixErrno::Einval, "invalid action sequence");
        }
        if self.fsm.state() != State::S1IdleEditing {
            return self.arm_error(PosixErrno::Eacces, "kernel is not in S1 idle state");
        }
        let Some(target_hwnd) = self.target_hwnd.filter(|hwnd| *hwnd != 0) else {
            return self.arm_error(PosixErrno::Einval, "target HWND is required");
        };

        let Some(target_window) = self
            .windows
            .visible_windows()
            .into_iter()
            .find(|window| window.hwnd == target_hwnd && !window.exe_path.trim().is_empty())
        else {
            return self.arm_error(PosixErrno::Efocus, "target window is unavailable");
        };

        let action_sequence = match convert_sequence(sequence) {
            Ok(sequence) => sequence,
            Err(errno) => return self.arm_error(errno, "action sequence cannot be represented"),
        };
        if action_sequence.validate().is_err() {
            return self.arm_error(PosixErrno::Einval, "invalid action sequence");
        }

        match missing_secret_aliases(&*self.vault, &action_sequence) {
            Ok(missing) if missing.is_empty() => {}
            Ok(_) => {
                return self.arm_error(PosixErrno::Eacces, "a referenced secret is unavailable")
            }
            Err(_) => return self.arm_error(PosixErrno::Einval, "invalid secret alias"),
        }
        if let Err(error) = self.sequence_store.save(&action_sequence) {
            let errno = match error {
                SequenceStoreError::InvalidId(_) | SequenceStoreError::Validation(_) => {
                    PosixErrno::Einval
                }
                SequenceStoreError::Parse { .. } | SequenceStoreError::Io(_) => PosixErrno::Enodev,
            };
            return self.arm_error(errno, "action sequence could not be saved");
        }

        if self
            .fsm
            .apply(Event::EvLoadSavedSequence {
                sequence: action_sequence,
            })
            .is_err()
            || self
                .fsm
                .apply(Event::EvSaveSequence {
                    all_secrets_exist_in_keyring: true,
                })
                .is_err()
            || self
                .fsm
                .apply(Event::EvConfirmTargetCheckbox {
                    target_hwnd,
                    exe_path: target_window.exe_path.clone(),
                })
                .is_err()
        {
            return self.arm_error(PosixErrno::Einval, "kernel state transition failed");
        }

        self.guard.bind_target(LockedTarget {
            hwnd: target_hwnd,
            exe_path: target_window.exe_path,
        });
        if let Err(err) = self.driver.set_armed(true) {
            self.guard.clear_target();
            self.reset_local_state();
            return self.arm_error(driver_errno(&err), "kernel driver could not be armed");
        }
        if self.fsm.apply(Event::EvMinimizeToTray).is_err() {
            let _ = self.driver.set_armed(false);
            self.guard.clear_target();
            self.reset_local_state();
            return self.arm_error(PosixErrno::Einval, "kernel state transition failed");
        }
        SyscallResponse::ok("S7", None)
    }

    fn reset(&mut self) -> SyscallResponse<()> {
        if !matches!(
            self.fsm.state(),
            State::S1IdleEditing | State::S9ErrorLocked
        ) {
            return self.error(PosixErrno::Eacces, "reset is available only in S9 or S1");
        }
        if self.driver.set_armed(false).is_err() {
            return self.error(PosixErrno::Enodev, "kernel driver could not be disarmed");
        }
        if self.fsm.state() == State::S9ErrorLocked
            && self
                .fsm
                .apply(Event::EvUnlockReset {
                    driver_handle_valid: true,
                })
                .is_err()
        {
            return self.error(PosixErrno::Einval, "S9 recovery transition failed");
        }
        self.guard.clear_target();
        self.guard.reset_abort();
        SyscallResponse::ok("S1", None)
    }

    fn status(&self) -> SyscallResponse<KernelStatus> {
        match self.driver.get_armed() {
            Ok(armed) => SyscallResponse::ok(
                self.state_name(),
                Some(KernelStatus {
                    armed,
                    active_sequence_id: self.fsm.sequence().map(|sequence| sequence.id.clone()),
                }),
            ),
            Err(error) => {
                let errno = driver_errno(&error);
                self.error(errno, "kernel status is unavailable")
            }
        }
    }
}

impl ArPosixKernelAdapter {
    pub fn exec_sequence(&mut self, sequence: &ActionSequenceV1) -> SyscallResponse<()> {
        let fg_probe = Win32ForegroundProbe;
        let screen_probe = Win32ScreenProbe;
        let client_area_probe = Win32ClientAreaProbe;
        let ime_probe = LiveImeProbe;
        self.exec_sequence_with_probes(
            sequence,
            &fg_probe,
            &screen_probe,
            &client_area_probe,
            &ime_probe,
        )
    }

    pub fn exec_sequence_with_probes(
        &mut self,
        sequence: &ActionSequenceV1,
        fg_probe: &dyn ForegroundWindowProbe,
        screen_probe: &dyn ScreenProbe,
        client_area_probe: &dyn ClientAreaProbe,
        ime_probe: &dyn ImeProbe,
    ) -> SyscallResponse<()> {
        let arm_resp = self.arm_sequence(sequence);
        if !arm_resp.ok {
            return arm_resp;
        }

        if let Err(reason) = self.guard.verify_active(fg_probe) {
            return self.abort_exec_to_s9(reason);
        }

        if self
            .fsm
            .apply(Event::EvCapsLockDown {
                foreground_matches_target: true,
                decrypted_secret: None,
            })
            .is_err()
        {
            return self.abort_exec_to_s9(AbortReason::FocusLost);
        }

        let Some(action_seq) = self.fsm.sequence().cloned() else {
            return self.abort_exec_to_s9(AbortReason::IoctlFailure);
        };

        let seed_bits = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(4000, |d| d.as_nanos() as u64);

        match execute_sequence(
            &action_seq,
            seed_bits,
            &*self.driver,
            &self.guard,
            fg_probe,
            screen_probe,
            client_area_probe,
            ime_probe,
            &*self.vault,
        ) {
            Ok(()) => {
                let _ = self.fsm.apply(Event::EvSequenceDone);
                let _ = self.driver.set_armed(false);
                self.guard.clear_target();
                SyscallResponse::ok("S7", None)
            }
            Err(reason) => self.abort_exec_to_s9(reason),
        }
    }

    fn abort_exec_to_s9(&mut self, reason: AbortReason) -> SyscallResponse<()> {
        for make_code in [75u16, 77, 72, 80] {
            let _ = self.driver.inject_keyboard(ArKeyPacket {
                make_code,
                flags: KEY_BREAK | KEY_E0,
            });
        }
        let _ = self.fsm.apply(Event::EvEmergencyAbort { reason });
        let _ = self.driver.set_armed(false);
        self.guard.clear_target();
        let (errno, hint) = match reason {
            AbortReason::FocusLost => (PosixErrno::Efocus, "target window lost focus"),
            AbortReason::PhysicalEscAbort => (PosixErrno::Eintr, "aborted by physical ESC key"),
            AbortReason::IoctlFailure | AbortReason::DriverConnectFailed => {
                (PosixErrno::Enodev, "kernel IOCTL injection failed")
            }
            AbortReason::NonAdminPrivilege => (PosixErrno::Eacces, "insufficient privilege"),
            AbortReason::ImeBlocked => (PosixErrno::Efocus, "IME check blocked"),
        };
        SyscallResponse::err(errno, "S9", Some(hint.to_owned()))
    }

    fn reset_local_state(&mut self) {
        let mut fsm = StateMachine::new();
        let _ = fsm.apply(Event::EvBootCheck {
            driver_ready: true,
            failure_reason: None,
        });
        self.fsm = fsm;
    }
}

pub fn convert_sequence(sequence: &ActionSequenceV1) -> Result<ActionSequence, PosixErrno> {
    sequence.validate()?;
    let steps = sequence
        .ops
        .iter()
        .map(|operation| match operation {
            PosixOp::RelClick { rect, button } => Ok(ActionStep::PointerClickNormalized {
                rect: *rect,
                button: parse_button(button)?,
            }),
            PosixOp::TypeAscii { text } => Ok(ActionStep::TypeText { text: text.clone() }),
            PosixOp::TypeSecret { alias } => {
                let alias =
                    crate::keyring_store::validate_alias(alias).map_err(|_| PosixErrno::Einval)?;
                Ok(ActionStep::TypeSecret {
                    token: format!("{{{{SECRET:{alias}}}}}"),
                })
            }
            PosixOp::KeyPress { make_code } => Ok(ActionStep::KeyPress {
                make_code: *make_code,
            }),
            PosixOp::KeyDown { make_code } => Ok(ActionStep::KeyDown {
                make_code: *make_code,
            }),
            PosixOp::KeyUp { make_code } => Ok(ActionStep::KeyUp {
                make_code: *make_code,
            }),
            PosixOp::WaitMs { ms } => Ok(ActionStep::WaitMs { duration_ms: *ms }),
        })
        .collect::<Result<Vec<_>, PosixErrno>>()?;
    Ok(ActionSequence {
        id: sequence.id.clone(),
        name: sequence.name.clone(),
        assume_english_ime: ImePolicy::AssumeEnglishOnBlock,
        steps,
    })
}

pub fn windows_response(
    mut candidates: Vec<WindowCandidate>,
    state: impl Into<String>,
) -> SyscallResponse<Vec<WindowInfo>> {
    candidates.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.hwnd.cmp(&b.hwnd))
            .then_with(|| a.exe_path.cmp(&b.exe_path))
    });
    let windows = candidates
        .into_iter()
        .map(|candidate| WindowInfo {
            hwnd: format!("0x{:X}", candidate.hwnd),
            title: candidate.title,
            process_name: candidate
                .exe_path
                .rsplit(['\\', '/'])
                .next()
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        })
        .collect();
    SyscallResponse::ok(state, Some(windows))
}

fn parse_button(button: &str) -> Result<MouseButton, PosixErrno> {
    match button {
        "left" => Ok(MouseButton::Left),
        "right" => Ok(MouseButton::Right),
        _ => Err(PosixErrno::Einval),
    }
}

fn driver_errno(error: &DriverError) -> PosixErrno {
    match error {
        DriverError::AccessDenied(_) => PosixErrno::Eacces,
        DriverError::Canceled => PosixErrno::Eintr,
        DriverError::ConnectFailed(_)
        | DriverError::IoctlFailed { .. }
        | DriverError::UnsupportedPlatform => PosixErrno::Enodev,
    }
}

fn state_name(state: State) -> &'static str {
    match state {
        State::S0DriverConnecting => "S0",
        State::S1IdleEditing => "S1",
        State::S2AiMapping => "S2",
        State::S3DraftReview => "S3",
        State::S4ApprovedVisualCheck => "S4",
        State::S5SequenceSaved => "S5",
        State::S6TargetLocked => "S6",
        State::S7ArmedTray => "S7",
        State::S8RealtimeMotorLoop => "S8",
        State::S9ErrorLocked => "S9",
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;
    use crate::hid_ioctl::{ArKeyPacket, ArMousePacket, KernelTrigger};
    use crate::keyring_store::InMemorySecretVault;
    use crate::state_machine::AbortReason;

    struct MockDriver {
        armed: AtomicBool,
        wait_calls: AtomicUsize,
        injection_calls: AtomicUsize,
    }

    impl MockDriver {
        fn new() -> Self {
            Self {
                armed: AtomicBool::new(false),
                wait_calls: AtomicUsize::new(0),
                injection_calls: AtomicUsize::new(0),
            }
        }
    }

    impl HidDriverTransport for MockDriver {
        fn set_armed(&self, armed: bool) -> Result<(), DriverError> {
            self.armed.store(armed, Ordering::SeqCst);
            Ok(())
        }
        fn get_armed(&self) -> Result<bool, DriverError> {
            Ok(self.armed.load(Ordering::SeqCst))
        }
        fn inject_keyboard(&self, _packet: ArKeyPacket) -> Result<(), DriverError> {
            self.injection_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn inject_mouse(&self, _packet: ArMousePacket) -> Result<(), DriverError> {
            self.injection_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn wait_trigger(&self) -> Result<KernelTrigger, DriverError> {
            self.wait_calls.fetch_add(1, Ordering::SeqCst);
            Err(DriverError::Canceled)
        }
        fn cancel_pending_io(&self) {}
    }

    struct FixedWindows(Vec<WindowCandidate>);

    impl WindowProvider for FixedWindows {
        fn visible_windows(&self) -> Vec<WindowCandidate> {
            self.0.clone()
        }
    }

    struct TestStore(PathBuf);

    impl TestStore {
        fn new() -> Self {
            static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!(
                "adaptive-runner-ar-posix-{}-{id}",
                std::process::id()
            )))
        }
    }

    impl Drop for TestStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample_sequence() -> ActionSequenceV1 {
        ActionSequenceV1 {
            schema_version: "ar-posix.v1".to_owned(),
            id: "sequence_1".to_owned(),
            name: "Example".to_owned(),
            ops: vec![
                PosixOp::RelClick {
                    rect: ar_posix::NormalizedRect {
                        left: 250,
                        top: 250,
                        right: 750,
                        bottom: 750,
                    },
                    button: "left".to_owned(),
                },
                PosixOp::TypeSecret {
                    alias: "LOGIN_PIN".to_owned(),
                },
            ],
        }
    }

    fn adapter(
        driver: Arc<MockDriver>,
        target_hwnd: Option<u64>,
        store: &TestStore,
    ) -> ArPosixKernelAdapter {
        let vault = InMemorySecretVault::new();
        vault.write_secret("LOGIN_PIN", "secret-value").unwrap();
        ArPosixKernelAdapter::with_components(
            driver,
            Arc::new(vault),
            SequenceStore::new(store.0.clone()),
            Arc::new(FixedWindows(vec![WindowCandidate {
                hwnd: 42,
                title: "Target".to_owned(),
                exe_path: r"C:\Apps\target.exe".to_owned(),
            }])),
            target_hwnd,
        )
    }

    #[test]
    fn posix_sequence_arms_via_s1_to_s7_without_synthesizing_capslock() {
        let driver = Arc::new(MockDriver::new());
        let store = TestStore::new();
        let mut kernel = adapter(Arc::clone(&driver), Some(42), &store);

        let response = kernel.arm_sequence(&sample_sequence());
        assert!(response.ok);
        assert_eq!(response.state, "S7");
        assert!(driver.armed.load(Ordering::SeqCst));
        assert_eq!(driver.wait_calls.load(Ordering::SeqCst), 0);
        assert_eq!(driver.injection_calls.load(Ordering::SeqCst), 0);
        let status = kernel.status();
        assert!(status.ok);
        assert_eq!(
            status.data.unwrap().active_sequence_id.as_deref(),
            Some("sequence_1")
        );
    }

    #[test]
    fn rejects_invalid_sequence_or_unlocked_target_without_arming() {
        let driver = Arc::new(MockDriver::new());
        let store = TestStore::new();
        let mut kernel = adapter(Arc::clone(&driver), Some(900), &store);
        let mut invalid = sample_sequence();
        invalid.schema_version = "ar-posix.v2".to_owned();
        assert_eq!(kernel.arm_sequence(&invalid).errno, PosixErrno::Einval);
        assert_eq!(
            kernel.arm_sequence(&sample_sequence()).errno,
            PosixErrno::Efocus
        );
        assert!(!driver.armed.load(Ordering::SeqCst));
    }

    #[test]
    fn secret_steps_remain_masked_in_the_internal_preview() {
        let action = convert_sequence(&sample_sequence()).unwrap();
        assert!(action.masked_preview().contains(&"TYPE ••••".to_owned()));
        assert!(!action
            .masked_preview()
            .iter()
            .any(|step| step.contains("LOGIN_PIN")));
        assert!(!action
            .masked_preview()
            .iter()
            .any(|step| step.contains("secret-value")));
    }

    #[test]
    fn window_listing_formats_handles_consistently() {
        let driver = Arc::new(MockDriver::new());
        let store = TestStore::new();
        let kernel = adapter(driver, None, &store);
        let response = kernel.list_windows();
        assert!(response.ok);
        let windows = response.data.unwrap();
        assert_eq!(windows[0].hwnd, "0x2A");
        assert_eq!(windows[0].process_name.as_deref(), Some("target.exe"));
    }

    #[test]
    fn reset_clears_s9_state_and_disarms_the_driver() {
        let driver = Arc::new(MockDriver::new());
        let store = TestStore::new();
        let mut kernel = adapter(Arc::clone(&driver), Some(42), &store);
        assert!(kernel.arm_sequence(&sample_sequence()).ok);

        let mut fsm = StateMachine::new();
        let _ = fsm.apply(Event::EvBootCheck {
            driver_ready: true,
            failure_reason: None,
        });
        let _ = fsm.apply(Event::EvLoadSavedSequence {
            sequence: convert_sequence(&sample_sequence()).unwrap(),
        });
        let _ = fsm.apply(Event::EvSaveSequence {
            all_secrets_exist_in_keyring: true,
        });
        let _ = fsm.apply(Event::EvConfirmTargetCheckbox {
            target_hwnd: 42,
            exe_path: r"C:\Apps\target.exe".to_owned(),
        });
        let _ = fsm.apply(Event::EvMinimizeToTray);
        let _ = fsm.apply(Event::EvCapsLockDown {
            foreground_matches_target: true,
            decrypted_secret: None,
        });
        let _ = fsm.apply(Event::EvEmergencyAbort {
            reason: AbortReason::PhysicalEscAbort,
        });
        kernel.fsm = fsm;

        assert_eq!(kernel.reset().state, "S1");
        assert!(!driver.armed.load(Ordering::SeqCst));
        assert_eq!(kernel.fsm.state(), State::S1IdleEditing);
        assert!(kernel.guard.locked_target().is_none());
    }

    #[test]
    fn kmdf_driver_kernel_fails_closed_without_sendinput_fallback() {
        struct DisconnectedTransport {
            access_denied: bool,
        }

        impl HidDriverTransport for DisconnectedTransport {
            fn set_armed(&self, _armed: bool) -> Result<(), DriverError> {
                if self.access_denied {
                    Err(DriverError::AccessDenied(
                        "SDDL_DEVOBJ_SYS_ALL_ADM_ALL".to_owned(),
                    ))
                } else {
                    Err(DriverError::ConnectFailed(
                        "\\\\.\\ArHidFilter missing".to_owned(),
                    ))
                }
            }
            fn get_armed(&self) -> Result<bool, DriverError> {
                Ok(false)
            }
            fn inject_keyboard(&self, _packet: ArKeyPacket) -> Result<(), DriverError> {
                Err(DriverError::ConnectFailed(
                    "\\\\.\\ArHidFilter missing".to_owned(),
                ))
            }
            fn inject_mouse(&self, _packet: ArMousePacket) -> Result<(), DriverError> {
                Err(DriverError::ConnectFailed(
                    "\\\\.\\ArHidFilter missing".to_owned(),
                ))
            }
            fn wait_trigger(&self) -> Result<KernelTrigger, DriverError> {
                Err(DriverError::Canceled)
            }
            fn cancel_pending_io(&self) {}
        }

        let seq = sample_sequence();
        let make_kernel = |access_denied: bool, store: &TestStore| {
            let vault = InMemorySecretVault::new();
            vault.write_secret("LOGIN_PIN", "secret-value").unwrap();
            ArPosixKernelAdapter::with_components(
                Arc::new(DisconnectedTransport { access_denied }),
                Arc::new(vault),
                SequenceStore::new(store.0.clone()),
                Arc::new(FixedWindows(vec![WindowCandidate {
                    hwnd: 42,
                    title: "Target".to_owned(),
                    exe_path: r"C:\Apps\target.exe".to_owned(),
                }])),
                Some(42),
            )
        };

        let store_enodev = TestStore::new();
        let mut enodev_kernel = make_kernel(false, &store_enodev);
        let resp = enodev_kernel.arm_sequence(&seq);
        assert!(!resp.ok);
        assert_eq!(resp.errno, PosixErrno::Enodev);
        assert_eq!(resp.state, "S1");
        assert!(!enodev_kernel.status().data.unwrap().armed);

        let store_eacces = TestStore::new();
        let mut eacces_kernel = make_kernel(true, &store_eacces);
        let resp_eacces = eacces_kernel.arm_sequence(&seq);
        assert!(!resp_eacces.ok);
        assert_eq!(resp_eacces.errno, PosixErrno::Eacces);
        assert_eq!(resp_eacces.state, "S1");
        assert!(!eacces_kernel.status().data.unwrap().armed);
    }
}
