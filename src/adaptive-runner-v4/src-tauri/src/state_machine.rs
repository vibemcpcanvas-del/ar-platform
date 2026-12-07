//! `[MOD-01]` Pure deterministic finite-state machine (`S0`–`S9`).
//!
//! Hard rules:
//! - Owns `State`, `Event`, pure transition logic, and `Zeroizing<String>` secret lifecycle.
//! - MUST NOT call Win32 or kernel I/O APIs directly.
//! - MUST NOT hold calibration coefficients, telemetry counters, or disk history buffers (`[INV-04]`).

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

/// Deterministic states `S0`–`S9` per Section 2.1 of the contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum State {
    /// `S0`: Opening `\\.\ArHidFilter` and verifying `CONNECT_DATA` hook.
    S0DriverConnecting,
    /// `S1`: Driver ready; editing natural language intent or loading saved sequence.
    S1IdleEditing,
    /// `S2`: Awaiting AI JSON step mapping.
    S2AiMapping,
    /// `S3`: Reviewing AI-generated draft steps before approval.
    S3DraftReview,
    /// `S4`: Visual verification locked; secrets masked as `••••`.
    S4ApprovedVisualCheck,
    /// `S5`: Sequence persisted locally and `{{SECRET:ALIAS}}` keyring references validated.
    S5SequenceSaved,
    /// `S6`: Target `HWND` and executable path locked via checkbox.
    S6TargetLocked,
    /// `S7`: Minimized to system tray; kernel filter armed (`g_IsArmed == TRUE`).
    S7ArmedTray,
    /// `S8`: Real-time biomechanical motor loop actively injecting via kernel IOCTL.
    S8RealtimeMotorLoop,
    /// `S9`: Locked on boot failure, non-admin access, ESC abort, or focus loss.
    S9ErrorLocked,
}

impl State {
    /// `[INV-03]`: Kernel `g_IsArmed` is `true` if and only if `State` is `S7` or `S8`.
    #[inline]
    pub const fn expected_kernel_armed(self) -> bool {
        matches!(self, State::S7ArmedTray | State::S8RealtimeMotorLoop)
    }
}

/// IME pre-check fallback policy when UIPI/TSF blocks `WM_IME_CONTROL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImePolicy {
    /// Query IME via `SendMessageTimeoutW`; if blocked, assume English IME.
    AssumeEnglishOnBlock,
    /// Query IME via `SendMessageTimeoutW`; if blocked, abort safely.
    AbortOnBlock,
}

/// Bounding box for safe-zone pointer clamping (15% inner margin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Atomic step inside an approved action sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionStep {
    /// Type non-sensitive text (must never contain raw credential values).
    TypeText { text: String },
    /// Type a secret referenced strictly by `{{SECRET:ALIAS}}`.
    TypeSecret { token: String },
    /// Press a single hardware scan code.
    KeyPress { make_code: u16 },
    /// Press and hold a single hardware scan code (KEY_MAKE).
    KeyDown { make_code: u16 },
    /// Release a single hardware scan code (KEY_BREAK).
    KeyUp { make_code: u16 },
    /// Move pointer into a UI bounding box and click (clamped inside 15% inner margin).
    PointerClick {
        target_box: UiRect,
        button: MouseButton,
    },
    /// Pointer click described in the target client's normalized 0..=1000 coordinates.
    PointerClickNormalized {
        rect: ar_posix::NormalizedRect,
        button: MouseButton,
    },
    /// Explicit dwell pause in milliseconds.
    WaitMs { duration_ms: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
}

/// Deterministic action sequence schema produced in `S2` and locked in `S4`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionSequence {
    pub id: String,
    pub name: String,
    pub assume_english_ime: ImePolicy,
    pub steps: Vec<ActionStep>,
}

impl ActionSequence {
    /// Validates that every `TypeSecret` token strictly follows `{{SECRET:ALIAS}}`
    /// and that no empty alias or empty step list is accepted.
    pub fn validate(&self) -> Result<(), TransitionError> {
        if self.id.trim().is_empty() || self.steps.is_empty() {
            return Err(TransitionError::GuardFailed(
                "sequence id and steps must be non-empty",
            ));
        }
        for step in &self.steps {
            if let ActionStep::TypeSecret { token } = step {
                if !is_valid_secret_token(token) {
                    return Err(TransitionError::GuardFailed(
                        "secret step must use {{SECRET:ALIAS}} token format",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Returns a display-safe copy with all secret tokens masked as `••••` (`[STEP-03]`).
    pub fn masked_preview(&self) -> Vec<String> {
        self.steps
            .iter()
            .map(|step| match step {
                ActionStep::TypeText { text } => format!("TYPE \"{}\"", text),
                ActionStep::TypeSecret { .. } => "TYPE ••••".to_string(),
                ActionStep::KeyPress { make_code } => format!("KEY 0x{:02X}", make_code),
                ActionStep::KeyDown { make_code } => format!("KEY_DOWN 0x{:02X}", make_code),
                ActionStep::KeyUp { make_code } => format!("KEY_UP 0x{:02X}", make_code),
                ActionStep::PointerClick { target_box, button } => format!(
                    "CLICK {:?} [{}, {}, {}, {}]",
                    button, target_box.left, target_box.top, target_box.right, target_box.bottom
                ),
                ActionStep::PointerClickNormalized { rect, button } => format!(
                    "CLICK {:?} [{}, {}, {}, {}]",
                    button, rect.left, rect.top, rect.right, rect.bottom
                ),
                ActionStep::WaitMs { duration_ms } => format!("WAIT {}ms", duration_ms),
            })
            .collect()
    }
}

/// Allocates a fixed-capacity `Zeroizing<String>` up front so heap reallocation
/// never frees an unzeroized intermediate buffer (Section 3.2 hardening).
pub fn preallocated_secret(raw: &str) -> Zeroizing<String> {
    let mut buf = String::with_capacity(raw.len());
    buf.push_str(raw);
    Zeroizing::new(buf)
}

/// Validates strict `{{SECRET:ALIAS}}` syntax where `ALIAS` is `[A-Z0-9_-]+`.
pub fn is_valid_secret_token(token: &str) -> bool {
    let Some(inner) = token
        .strip_prefix("{{SECRET:")
        .and_then(|s| s.strip_suffix("}}"))
    else {
        return false;
    };
    !inner.is_empty()
        && inner
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Target window lock established in `S6`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedTarget {
    pub hwnd: u64,
    pub exe_path: String,
}

/// Reason for entering `S9` (`ErrorLocked`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbortReason {
    DriverConnectFailed,
    NonAdminPrivilege,
    PhysicalEscAbort,
    FocusLost,
    IoctlFailure,
    ImeBlocked,
}

/// Events accepted by the `S0`–`S9` FSM.
#[derive(Debug, Clone)]
pub enum Event {
    EvBootCheck {
        driver_ready: bool,
        failure_reason: Option<AbortReason>,
    },
    EvRequestAiMap,
    EvAiMapSuccess {
        draft: ActionSequence,
    },
    EvAiMapFailed,
    EvRejectDraft,
    EvApproveSequence,
    EvLoadSavedSequence {
        sequence: ActionSequence,
    },
    EvSaveSequence {
        all_secrets_exist_in_keyring: bool,
    },
    EvConfirmTargetCheckbox {
        target_hwnd: u64,
        exe_path: String,
    },
    EvMinimizeToTray,
    EvTrayRestore,
    EvCapsLockDown {
        foreground_matches_target: bool,
        decrypted_secret: Option<Zeroizing<String>>,
    },
    EvCapsLockUp,
    EvEngineModulateTick,
    EvKernelInjectIoctl,
    EvSequenceDone,
    EvEmergencyAbort {
        reason: AbortReason,
    },
    EvUnlockReset {
        driver_handle_valid: bool,
    },
}

/// Side-effect directives emitted by the pure FSM for the shell/kernel layer to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsmEffect {
    None,
    SetKernelArmed(bool),
    IgnoreCapsLockLowBeep,
    PulseTrayReady,
    ShowAbortToast(AbortReason),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TransitionError {
    #[error("invalid event for state {state:?}")]
    InvalidEvent { state: State },
    #[error("transition guard failed: {0}")]
    GuardFailed(&'static str),
}

/// Pure transition function without side effects (`State x Event -> Result<State, TransitionError>`).
pub fn transition(state: State, event: &Event) -> Result<State, TransitionError> {
    match (state, event) {
        (
            State::S0DriverConnecting,
            Event::EvBootCheck {
                driver_ready: true, ..
            },
        ) => Ok(State::S1IdleEditing),
        (
            State::S0DriverConnecting,
            Event::EvBootCheck {
                driver_ready: false,
                ..
            },
        ) => Ok(State::S9ErrorLocked),
        (State::S1IdleEditing, Event::EvRequestAiMap) => Ok(State::S2AiMapping),
        (State::S1IdleEditing, Event::EvLoadSavedSequence { sequence }) => {
            sequence.validate()?;
            Ok(State::S4ApprovedVisualCheck)
        }
        (State::S2AiMapping, Event::EvAiMapSuccess { draft }) => {
            draft.validate()?;
            Ok(State::S3DraftReview)
        }
        (State::S2AiMapping, Event::EvAiMapFailed) => Ok(State::S1IdleEditing),
        (State::S3DraftReview, Event::EvApproveSequence) => Ok(State::S4ApprovedVisualCheck),
        (State::S3DraftReview, Event::EvRejectDraft) => Ok(State::S1IdleEditing),
        (
            State::S4ApprovedVisualCheck,
            Event::EvSaveSequence {
                all_secrets_exist_in_keyring: true,
            },
        ) => Ok(State::S5SequenceSaved),
        (
            State::S4ApprovedVisualCheck,
            Event::EvSaveSequence {
                all_secrets_exist_in_keyring: false,
            },
        ) => Err(TransitionError::GuardFailed(
            "missing {{SECRET:ALIAS}} entry in Windows Credential Manager",
        )),
        (
            State::S5SequenceSaved,
            Event::EvConfirmTargetCheckbox {
                target_hwnd,
                exe_path,
            },
        ) => {
            if *target_hwnd == 0 || exe_path.trim().is_empty() {
                return Err(TransitionError::GuardFailed(
                    "target HWND and executable path must be valid",
                ));
            }
            Ok(State::S6TargetLocked)
        }
        (State::S6TargetLocked, Event::EvMinimizeToTray) => Ok(State::S7ArmedTray),
        (State::S7ArmedTray, Event::EvTrayRestore) => Ok(State::S6TargetLocked),
        (
            State::S7ArmedTray,
            Event::EvCapsLockDown {
                foreground_matches_target: true,
                ..
            },
        ) => Ok(State::S8RealtimeMotorLoop),
        (
            State::S7ArmedTray,
            Event::EvCapsLockDown {
                foreground_matches_target: false,
                ..
            },
        ) => Ok(State::S7ArmedTray),
        (State::S7ArmedTray, Event::EvCapsLockUp) => Ok(State::S7ArmedTray),
        (State::S8RealtimeMotorLoop, Event::EvEngineModulateTick) => Ok(State::S8RealtimeMotorLoop),
        (State::S8RealtimeMotorLoop, Event::EvKernelInjectIoctl) => Ok(State::S8RealtimeMotorLoop),
        (State::S8RealtimeMotorLoop, Event::EvCapsLockUp) => Ok(State::S8RealtimeMotorLoop),
        (State::S8RealtimeMotorLoop, Event::EvSequenceDone) => Ok(State::S7ArmedTray),
        (State::S8RealtimeMotorLoop, Event::EvEmergencyAbort { .. }) => Ok(State::S9ErrorLocked),
        (
            State::S9ErrorLocked,
            Event::EvUnlockReset {
                driver_handle_valid: true,
            },
        ) => Ok(State::S1IdleEditing),
        (
            State::S9ErrorLocked,
            Event::EvUnlockReset {
                driver_handle_valid: false,
            },
        ) => Err(TransitionError::GuardFailed("driver handle invalid")),
        _ => Err(TransitionError::InvalidEvent { state }),
    }
}

/// Stateful FSM container enforcing `[INV-01]`–`[INV-05]` with zero persistence/telemetry fields.
pub struct StateMachine {
    state: State,
    is_armed: bool,
    sequence: Option<ActionSequence>,
    locked_target: Option<LockedTarget>,
    volatile_secret: Option<Zeroizing<String>>,
    last_error: Option<AbortReason>,
}

impl Default for StateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl StateMachine {
    pub fn new() -> Self {
        Self {
            state: State::S0DriverConnecting,
            is_armed: false,
            sequence: None,
            locked_target: None,
            volatile_secret: None,
            last_error: None,
        }
    }

    #[inline]
    pub fn state(&self) -> State {
        self.state
    }

    #[inline]
    pub fn is_armed(&self) -> bool {
        self.is_armed
    }

    #[inline]
    pub fn sequence(&self) -> Option<&ActionSequence> {
        self.sequence.as_ref()
    }

    #[inline]
    pub fn locked_target(&self) -> Option<&LockedTarget> {
        self.locked_target.as_ref()
    }

    #[inline]
    pub fn has_volatile_secret(&self) -> bool {
        self.volatile_secret.is_some()
    }

    #[inline]
    pub fn volatile_secret(&self) -> Option<&str> {
        self.volatile_secret.as_deref().map(String::as_str)
    }

    #[inline]
    pub fn last_error(&self) -> Option<AbortReason> {
        self.last_error
    }

    /// Applies an event atomically. Invalid events return `Err` with **zero side effects**.
    pub fn apply(&mut self, event: Event) -> Result<FsmEffect, TransitionError> {
        let next = transition(self.state, &event)?;
        let prev = self.state;
        let mut effect = FsmEffect::None;

        match (prev, event) {
            (
                State::S0DriverConnecting,
                Event::EvBootCheck {
                    driver_ready: true, ..
                },
            ) => {
                self.last_error = None;
            }
            (
                State::S0DriverConnecting,
                Event::EvBootCheck {
                    driver_ready: false,
                    failure_reason,
                },
            ) => {
                self.last_error = Some(failure_reason.unwrap_or(AbortReason::DriverConnectFailed));
            }
            (State::S1IdleEditing, Event::EvLoadSavedSequence { sequence }) => {
                self.sequence = Some(sequence);
            }
            (State::S2AiMapping, Event::EvAiMapSuccess { draft }) => {
                self.sequence = Some(draft);
            }
            (State::S2AiMapping, Event::EvAiMapFailed)
            | (State::S3DraftReview, Event::EvRejectDraft) => {
                self.sequence = None;
            }
            (
                State::S5SequenceSaved,
                Event::EvConfirmTargetCheckbox {
                    target_hwnd,
                    exe_path,
                },
            ) => {
                self.locked_target = Some(LockedTarget {
                    hwnd: target_hwnd,
                    exe_path,
                });
            }
            (State::S6TargetLocked, Event::EvMinimizeToTray) => {
                self.is_armed = true;
                effect = FsmEffect::SetKernelArmed(true);
            }
            (State::S7ArmedTray, Event::EvTrayRestore) => {
                self.is_armed = false;
                effect = FsmEffect::SetKernelArmed(false);
            }
            (
                State::S7ArmedTray,
                Event::EvCapsLockDown {
                    foreground_matches_target: true,
                    decrypted_secret,
                },
            ) => {
                self.volatile_secret = decrypted_secret;
            }
            (
                State::S7ArmedTray,
                Event::EvCapsLockDown {
                    foreground_matches_target: false,
                    decrypted_secret,
                },
            ) => {
                // Drop any provided secret immediately; never hold secret in S7.
                drop(decrypted_secret);
                self.volatile_secret = None;
                effect = FsmEffect::IgnoreCapsLockLowBeep;
            }
            (State::S8RealtimeMotorLoop, Event::EvSequenceDone) => {
                // Immediately zeroize and drop secret buffer; preserve target_hwnd & is_armed == true.
                self.volatile_secret = None;
                effect = FsmEffect::PulseTrayReady;
            }
            (State::S8RealtimeMotorLoop, Event::EvEmergencyAbort { reason }) => {
                self.volatile_secret = None;
                self.is_armed = false;
                self.last_error = Some(reason);
                effect = FsmEffect::ShowAbortToast(reason);
            }
            (
                State::S9ErrorLocked,
                Event::EvUnlockReset {
                    driver_handle_valid: true,
                },
            ) => {
                self.volatile_secret = None;
                self.is_armed = false;
                self.sequence = None;
                self.locked_target = None;
                self.last_error = None;
                effect = FsmEffect::SetKernelArmed(false);
            }
            _ => {}
        }

        self.state = next;

        // Defensive runtime assertions mirroring [INV-02] and [INV-03].
        debug_assert!(self.state == State::S8RealtimeMotorLoop || self.volatile_secret.is_none());
        debug_assert_eq!(self.is_armed, self.state.expected_kernel_armed());

        Ok(effect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sample_sequence() -> ActionSequence {
        ActionSequence {
            id: "seq-01".to_string(),
            name: "Login Flow".to_string(),
            assume_english_ime: ImePolicy::AssumeEnglishOnBlock,
            steps: vec![
                ActionStep::TypeText {
                    text: "operator".to_string(),
                },
                ActionStep::TypeSecret {
                    token: "{{SECRET:OPERATOR_PIN}}".to_string(),
                },
                ActionStep::KeyPress { make_code: 0x1C },
            ],
        }
    }

    fn arb_event() -> impl Strategy<Value = Event> {
        prop_oneof![
            any::<bool>().prop_map(|driver_ready| Event::EvBootCheck {
                driver_ready,
                failure_reason: Some(AbortReason::DriverConnectFailed),
            }),
            Just(Event::EvRequestAiMap),
            Just(Event::EvAiMapSuccess {
                draft: sample_sequence(),
            }),
            Just(Event::EvAiMapFailed),
            Just(Event::EvRejectDraft),
            Just(Event::EvApproveSequence),
            Just(Event::EvLoadSavedSequence {
                sequence: sample_sequence(),
            }),
            any::<bool>().prop_map(|ok| Event::EvSaveSequence {
                all_secrets_exist_in_keyring: ok,
            }),
            (0u64..=2u64).prop_map(|hwnd| Event::EvConfirmTargetCheckbox {
                target_hwnd: hwnd,
                exe_path: if hwnd == 0 {
                    String::new()
                } else {
                    r"C:\Windows\System32\notepad.exe".to_string()
                },
            }),
            Just(Event::EvMinimizeToTray),
            Just(Event::EvTrayRestore),
            (any::<bool>(), any::<bool>()).prop_map(|(fg, has_secret)| Event::EvCapsLockDown {
                foreground_matches_target: fg,
                decrypted_secret: if has_secret {
                    Some(Zeroizing::new("super-secret-value".to_string()))
                } else {
                    None
                },
            }),
            Just(Event::EvCapsLockUp),
            Just(Event::EvEngineModulateTick),
            Just(Event::EvKernelInjectIoctl),
            Just(Event::EvSequenceDone),
            Just(Event::EvEmergencyAbort {
                reason: AbortReason::PhysicalEscAbort,
            }),
            any::<bool>().prop_map(|valid| Event::EvUnlockReset {
                driver_handle_valid: valid,
            }),
        ]
    }

    proptest! {
        /// `[INV-01]` AuthBypassImpossible:
        /// No event sequence starting at S0 can reach S8 without passing sequentially
        /// through S4, S5, S6, and S7.
        #[test]
        fn inv_01_auth_bypass_impossible(events in prop::collection::vec(arb_event(), 1..80)) {
            let mut fsm = StateMachine::new();
            let mut visited = vec![fsm.state()];

            for ev in events {
                if fsm.apply(ev).is_ok() {
                    visited.push(fsm.state());
                }
            }

            if let Some(s8_idx) = visited.iter().position(|&s| s == State::S8RealtimeMotorLoop) {
                let prefix = &visited[..s8_idx];
                let s4_idx = prefix.iter().position(|&s| s == State::S4ApprovedVisualCheck);
                prop_assert!(s4_idx.is_some(), "reached S8 without S4");
                let s5_idx = prefix[s4_idx.unwrap()..].iter().position(|&s| s == State::S5SequenceSaved).map(|i| i + s4_idx.unwrap());
                prop_assert!(s5_idx.is_some(), "reached S8 without S5 after S4");
                let s6_idx = prefix[s5_idx.unwrap()..].iter().position(|&s| s == State::S6TargetLocked).map(|i| i + s5_idx.unwrap());
                prop_assert!(s6_idx.is_some(), "reached S8 without S6 after S5");
                let s7_idx = prefix[s6_idx.unwrap()..].iter().position(|&s| s == State::S7ArmedTray).map(|i| i + s6_idx.unwrap());
                prop_assert!(s7_idx.is_some(), "reached S8 without S7 after S6");
            }
        }

        /// `[INV-02]` SecretZeroizedOnExit & `[INV-03]` ArmedFlagConsistency:
        /// Decrypted secret is None in all states != S8, and is_armed == (S7 || S8).
        #[test]
        fn inv_02_and_inv_03_secret_and_armed_consistency(events in prop::collection::vec(arb_event(), 1..100)) {
            let mut fsm = StateMachine::new();
            for ev in events {
                let prev_state = fsm.state();
                let prev_armed = fsm.is_armed();
                let prev_secret = fsm.has_volatile_secret();

                match fsm.apply(ev) {
                    Ok(_) => {
                        if fsm.state() != State::S8RealtimeMotorLoop {
                            prop_assert!(!fsm.has_volatile_secret(), "secret leaked outside S8");
                        }
                        prop_assert_eq!(
                            fsm.is_armed(),
                            fsm.state().expected_kernel_armed(),
                            "g_IsArmed mismatch"
                        );
                    }
                    Err(_) => {
                        // Zero side effects on invalid transition.
                        prop_assert_eq!(fsm.state(), prev_state);
                        prop_assert_eq!(fsm.is_armed(), prev_armed);
                        prop_assert_eq!(fsm.has_volatile_secret(), prev_secret);
                    }
                }
            }
        }

        /// `[INV-05]` RepeatableArmInvariant:
        /// Transitioning S8 -> EvSequenceDone lands in S7 with target_hwnd intact,
        /// is_armed == true, secret cleared, and EvCapsLockUp valid in both S7 and S8.
        #[test]
        fn inv_05_repeatable_arm_invariant(target_hwnd in 1u64..u64::MAX) {
            let mut fsm = StateMachine::new();
            let r0 = fsm.apply(Event::EvBootCheck { driver_ready: true, failure_reason: None });
            prop_assert!(r0.is_ok(), "boot check failed");
            let r1 = fsm.apply(Event::EvLoadSavedSequence { sequence: sample_sequence() });
            prop_assert!(r1.is_ok(), "load saved sequence failed");
            let r2 = fsm.apply(Event::EvSaveSequence { all_secrets_exist_in_keyring: true });
            prop_assert!(r2.is_ok(), "save sequence failed");
            let r3 = fsm.apply(Event::EvConfirmTargetCheckbox {
                target_hwnd,
                exe_path: r"C:\App\target.exe".to_string(),
            });
            prop_assert!(r3.is_ok(), "confirm target checkbox failed");
            let r4 = fsm.apply(Event::EvMinimizeToTray);
            prop_assert!(r4.is_ok(), "minimize to tray failed");
            prop_assert_eq!(fsm.state(), State::S7ArmedTray);
            let r5 = fsm.apply(Event::EvCapsLockUp);
            prop_assert!(r5.is_ok(), "capslock up in S7 failed");

            let r6 = fsm.apply(Event::EvCapsLockDown {
                foreground_matches_target: true,
                decrypted_secret: Some(Zeroizing::new("secret".to_string())),
            });
            prop_assert!(r6.is_ok(), "capslock down failed");
            prop_assert_eq!(fsm.state(), State::S8RealtimeMotorLoop);
            prop_assert!(fsm.has_volatile_secret());
            prop_assert!(fsm.apply(Event::EvCapsLockUp).is_ok());

            let eff = fsm.apply(Event::EvSequenceDone).unwrap();
            prop_assert_eq!(eff, FsmEffect::PulseTrayReady);
            prop_assert_eq!(fsm.state(), State::S7ArmedTray);
            prop_assert!(fsm.is_armed());
            prop_assert!(!fsm.has_volatile_secret());
            prop_assert_eq!(fsm.locked_target().map(|t| t.hwnd), Some(target_hwnd));
        }
    }

    #[test]
    fn inv_04_secret_token_validation_blocks_plaintext() {
        assert!(is_valid_secret_token("{{SECRET:PROD_LOGIN}}"));
        assert!(!is_valid_secret_token("plaintext_password"));
        assert!(!is_valid_secret_token("{{SECRET:}}"));
        assert!(!is_valid_secret_token("{{SECRET:bad lower}}"));
    }
}
