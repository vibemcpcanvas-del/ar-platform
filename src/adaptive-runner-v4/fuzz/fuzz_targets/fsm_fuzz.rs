#![no_main]

use adaptive_runner_v4::state_machine::{
    AbortReason, ActionSequence, ActionStep, Event, ImePolicy, State, StateMachine,
};
use libfuzzer_sys::fuzz_target;
use zeroize::Zeroizing;

fn sample_seq() -> ActionSequence {
    ActionSequence {
        id: "fuzz-seq".to_string(),
        name: "Fuzz Sequence".to_string(),
        assume_english_ime: ImePolicy::AssumeEnglishOnBlock,
        steps: vec![
            ActionStep::TypeText {
                text: "hello".to_string(),
            },
            ActionStep::TypeSecret {
                token: "{{SECRET:FUZZ_KEY}}".to_string(),
            },
        ],
    }
}

fuzz_target!(|data: &[u8]| {
    let mut fsm = StateMachine::new();
    let mut seen_s4 = false;
    let mut seen_s5 = false;
    let mut seen_s6 = false;
    let mut seen_s7 = false;

    for &b in data {
        let ev = match b % 18 {
            0 => Event::EvBootCheck {
                driver_ready: true,
                failure_reason: None,
            },
            1 => Event::EvBootCheck {
                driver_ready: false,
                failure_reason: Some(AbortReason::DriverConnectFailed),
            },
            2 => Event::EvRequestAiMap,
            3 => Event::EvAiMapSuccess {
                draft: sample_seq(),
            },
            4 => Event::EvAiMapFailed,
            5 => Event::EvRejectDraft,
            6 => Event::EvApproveSequence,
            7 => Event::EvLoadSavedSequence {
                sequence: sample_seq(),
            },
            8 => Event::EvSaveSequence {
                all_secrets_exist_in_keyring: (b & 1) == 0,
            },
            9 => Event::EvConfirmTargetCheckbox {
                target_hwnd: u64::from((b >> 1) & 0x0F),
                exe_path: r"C:\App\target.exe".to_string(),
            },
            10 => Event::EvMinimizeToTray,
            11 => Event::EvTrayRestore,
            12 => Event::EvCapsLockDown {
                foreground_matches_target: (b & 1) == 0,
                decrypted_secret: Some(Zeroizing::new("secret".to_string())),
            },
            13 => Event::EvCapsLockUp,
            14 => Event::EvEngineModulateTick,
            15 => Event::EvKernelInjectIoctl,
            16 => Event::EvSequenceDone,
            _ => {
                if (b & 1) == 0 {
                    Event::EvEmergencyAbort {
                        reason: AbortReason::PhysicalEscAbort,
                    }
                } else {
                    Event::EvUnlockReset {
                        driver_handle_valid: (b & 2) == 0,
                    }
                }
            }
        };

        let prev_state = fsm.state();
        let prev_armed = fsm.is_armed();

        if fsm.apply(ev).is_ok() {
            match fsm.state() {
                State::S4ApprovedVisualCheck => seen_s4 = true,
                State::S5SequenceSaved if seen_s4 => seen_s5 = true,
                State::S6TargetLocked if seen_s5 => seen_s6 = true,
                State::S7ArmedTray if seen_s6 => seen_s7 = true,
                State::S8RealtimeMotorLoop => {
                    // [INV-01] AuthBypassImpossible
                    assert!(seen_s4 && seen_s5 && seen_s6 && seen_s7);
                }
                _ => {}
            }
            // [INV-02] SecretZeroizedOnExit
            if fsm.state() != State::S8RealtimeMotorLoop {
                assert!(!fsm.has_volatile_secret());
            }
            // [INV-03] ArmedFlagConsistency
            assert_eq!(fsm.is_armed(), fsm.state().expected_kernel_armed());
        } else {
            // Invalid transitions have zero side effects.
            assert_eq!(fsm.state(), prev_state);
            assert_eq!(fsm.is_armed(), prev_armed);
        }
    }
});
