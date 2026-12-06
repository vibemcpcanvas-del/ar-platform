# `adaptive-runner-v4` State Machine Contract (`S0`–`S9`)

This document is the authoritative specification implemented by `src-tauri/src/state_machine.rs` and verified by `proptest` and `fuzz/fuzz_targets/fsm_fuzz.rs`.

## States

| ID | Name | Armed (`g_IsArmed`) | Secret Buffer (`Zeroizing<String>`) |
| :--- | :--- | :---: | :---: |
| `S0` | `DriverConnecting` | `false` | `None` |
| `S1` | `IdleEditing` | `false` | `None` |
| `S2` | `AiMapping` | `false` | `None` |
| `S3` | `DraftReview` | `false` | `None` |
| `S4` | `ApprovedVisualCheck` | `false` | `None` |
| `S5` | `SequenceSaved` | `false` | `None` |
| `S6` | `TargetLocked` | `false` | `None` |
| `S7` | `ArmedTray` | `true` | `None` |
| `S8` | `RealtimeMotorLoop` | `true` | `Some(...)` (volatile only) |
| `S9` | `ErrorLocked` | `false` | `None` |

## Deterministic Transition Table

Any `(State, Event)` pair not listed below returns `Err(TransitionError::InvalidEvent)` with **zero side effects**.

| Current State | Event | Guard | Next State |
| :--- | :--- | :--- | :--- |
| `S0` (`DriverConnecting`) | `EvBootCheck` | `driver_ready == true` | `S1` (`IdleEditing`) |
| `S0` (`DriverConnecting`) | `EvBootCheck` | `driver_ready == false` | `S9` (`ErrorLocked`) |
| `S1` (`IdleEditing`) | `EvRequestAiMap` | — | `S2` (`AiMapping`) |
| `S1` (`IdleEditing`) | `EvLoadSavedSequence` | Saved sequence valid | `S4` (`ApprovedVisualCheck`) |
| `S2` (`AiMapping`) | `EvAiMapSuccess` | Schema valid & no plaintext credentials | `S3` (`DraftReview`) |
| `S2` (`AiMapping`) | `EvAiMapFailed` | — | `S1` (`IdleEditing`) |
| `S3` (`DraftReview`) | `EvApproveSequence` | Draft present | `S4` (`ApprovedVisualCheck`) |
| `S3` (`DraftReview`) | `EvRejectDraft` | — | `S1` (`IdleEditing`) |
| `S4` (`ApprovedVisualCheck`) | `EvSaveSequence` | All `{{SECRET:ALIAS}}` keys exist | `S5` (`SequenceSaved`) |
| `S5` (`SequenceSaved`) | `EvConfirmTargetCheckbox` | `target_hwnd != 0` and non-empty `exe_path` | `S6` (`TargetLocked`) |
| `S6` (`TargetLocked`) | `EvMinimizeToTray` | Target locked | `S7` (`ArmedTray`) |
| `S7` (`ArmedTray`) | `EvTrayRestore` | — | `S6` (`TargetLocked`) |
| `S7` (`ArmedTray`) | `EvCapsLockDown` | `foreground_matches_target == true` | `S8` (`RealtimeMotorLoop`) |
| `S7` (`ArmedTray`) | `EvCapsLockDown` | `foreground_matches_target == false` | `S7` (`ArmedTray`) |
| `S7` (`ArmedTray`) | `EvCapsLockUp` | — | `S7` (`ArmedTray`) |
| `S8` (`RealtimeMotorLoop`) | `EvEngineModulateTick` | — | `S8` (`RealtimeMotorLoop`) |
| `S8` (`RealtimeMotorLoop`) | `EvKernelInjectIoctl` | — | `S8` (`RealtimeMotorLoop`) |
| `S8` (`RealtimeMotorLoop`) | `EvCapsLockUp` | — | `S8` (`RealtimeMotorLoop`) |
| `S8` (`RealtimeMotorLoop`) | `EvSequenceDone` | — | `S7` (`ArmedTray`) |
| `S8` (`RealtimeMotorLoop`) | `EvEmergencyAbort` | — | `S9` (`ErrorLocked`) |
| `S9` (`ErrorLocked`) | `EvUnlockReset` | `driver_handle_valid == true` | `S1` (`IdleEditing`) |

## Verified Invariants (`[INV-01]` – `[INV-05]`)

1. **`[INV-01]` `AuthBypassImpossible`:** No event sequence starting at `S0` can reach `S8` without passing sequentially through `S4`, `S5`, `S6`, and `S7`.
2. **`[INV-02]` `SecretZeroizedOnExit`:** Decrypted secret memory (`Zeroizing<String>`) is `None` in all states `S != S8`.
3. **`[INV-03]` `ArmedFlagConsistency`:** Kernel `g_IsArmed` is `true` if and only if `State` is `S7` or `S8`.
4. **`[INV-04]` `ZeroPersistenceState`:** `StateMachine` and `MotorRt` contain zero calibration coefficients, telemetry counters, or disk history buffers.
5. **`[INV-05]` `RepeatableArmInvariant`:** Transitioning `S8` via `EvSequenceDone` lands in `S7` with `target_hwnd` intact and `g_IsArmed == true`, and `EvCapsLockUp` is valid in both `S7` and `S8`.
