use std::io::{self, Read};
use std::sync::Arc;

use adaptive_runner_v4::ar_posix_adapter::{windows_response, ArPosixKernelAdapter};
use adaptive_runner_v4::hid_ioctl::{ArHidDriver, DriverError};
use adaptive_runner_v4::state_machine::{ActionSequence as InternalActionSequence, ActionStep, MouseButton};
use adaptive_runner_v4::window_picker::list_visible_windows;
use ar_posix::{
    ActionSequenceV1, ArPosixKernel, KernelStatus, PosixErrno, PosixOp, SyscallResponse,
};
#[cfg(test)]
use ar_posix::WindowInfo;
use serde::Serialize;

enum Command {
    Windows,
    Arm { hwnd: u64 },
    Exec { hwnd: u64 },
    Status,
    Reset,
}

fn main() {
    match parse_command(std::env::args().skip(1)) {
        Ok(Command::Windows) => write_json_line(&windows_response(list_visible_windows(), "S1")),
        Ok(Command::Arm { hwnd }) => write_json_line(&arm_command(hwnd)),
        Ok(Command::Exec { hwnd }) => write_json_line(&exec_command(hwnd)),
        Ok(Command::Status) => write_json_line(&status_command()),
        Ok(Command::Reset) => write_json_line(&reset_command()),
        Err(response) => write_json_line(&response),
    }
}

fn parse_command(args: impl IntoIterator<Item = String>) -> Result<Command, SyscallResponse<()>> {
    let args = args.into_iter().collect::<Vec<_>>();
    match args.as_slice() {
        [command] if command == "windows" => Ok(Command::Windows),
        [command] if command == "status" => Ok(Command::Status),
        [command] if command == "reset" => Ok(Command::Reset),
        [command, flag, value] if command == "arm" && flag == "--hwnd" => parse_hwnd(value)
            .map(|hwnd| Command::Arm { hwnd })
            .ok_or_else(|| cli_error(PosixErrno::Einval, "S1", "invalid target HWND")),
        [command, flag, value, exec_flag]
            if command == "arm" && flag == "--hwnd" && exec_flag == "--execute" =>
        {
            parse_hwnd(value)
                .map(|hwnd| Command::Exec { hwnd })
                .ok_or_else(|| cli_error(PosixErrno::Einval, "S1", "invalid target HWND"))
        }
        [command, flag, value] if command == "exec" && flag == "--hwnd" => parse_hwnd(value)
            .map(|hwnd| Command::Exec { hwnd })
            .ok_or_else(|| cli_error(PosixErrno::Einval, "S1", "invalid target HWND")),
        _ => Err(cli_error(
            PosixErrno::Einval,
            "S1",
            "usage: ar-sh windows|status|reset|arm --hwnd <HWND> [--execute]|exec --hwnd <HWND>",
        )),
    }
}

fn parse_hwnd(value: &str) -> Option<u64> {
    let parsed = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .map(|hex| u64::from_str_radix(hex, 16).ok())
        .unwrap_or_else(|| value.parse::<u64>().ok())?;
    (parsed != 0).then_some(parsed)
}

fn internal_to_posix_sequence(seq: &InternalActionSequence) -> Result<ActionSequenceV1, PosixErrno> {
    seq.validate().map_err(|_| PosixErrno::Einval)?;
    let ops = seq
        .steps
        .iter()
        .map(|step| match step {
            ActionStep::TypeText { text } => Ok(PosixOp::TypeAscii { text: text.clone() }),
            ActionStep::TypeSecret { token } => {
                let alias = token
                    .strip_prefix("{{SECRET:")
                    .and_then(|s| s.strip_suffix("}}"))
                    .ok_or(PosixErrno::Einval)?;
                Ok(PosixOp::TypeSecret {
                    alias: alias.to_owned(),
                })
            }
            ActionStep::KeyPress { make_code } => Ok(PosixOp::KeyPress {
                make_code: *make_code,
            }),
            ActionStep::KeyDown { make_code } => Ok(PosixOp::KeyDown {
                make_code: *make_code,
            }),
            ActionStep::KeyUp { make_code } => Ok(PosixOp::KeyUp {
                make_code: *make_code,
            }),
            ActionStep::PointerClickNormalized { rect, button } => Ok(PosixOp::RelClick {
                rect: *rect,
                button: match button {
                    MouseButton::Left => "left".to_owned(),
                    MouseButton::Right => "right".to_owned(),
                },
            }),
            ActionStep::PointerClick { .. } => Err(PosixErrno::Einval),
            ActionStep::WaitMs { duration_ms } => Ok(PosixOp::WaitMs { ms: *duration_ms }),
        })
        .collect::<Result<Vec<_>, PosixErrno>>()?;

    let posix_seq = ActionSequenceV1 {
        schema_version: "ar-posix.v1".to_owned(),
        id: seq.id.clone(),
        name: seq.name.clone(),
        ops,
    };
    posix_seq.validate()?;
    Ok(posix_seq)
}

fn parse_arm_sequence(input: &str) -> Result<ActionSequenceV1, SyscallResponse<()>> {
    if let Ok(internal) = serde_json::from_str::<InternalActionSequence>(input) {
        return internal_to_posix_sequence(&internal)
            .map_err(|_| cli_error(PosixErrno::Einval, "S1", "invalid action sequence"));
    }
    let sequence = serde_json::from_str::<ActionSequenceV1>(input)
        .map_err(|_| cli_error(PosixErrno::Einval, "S1", "invalid action sequence JSON"))?;
    if sequence.validate().is_err() {
        return Err(cli_error(PosixErrno::Einval, "S1", "invalid action sequence"));
    }
    Ok(sequence)
}

#[cfg(test)]
fn arm_from_json<K: ArPosixKernel>(kernel: &mut K, input: &str) -> SyscallResponse<()> {
    match parse_arm_sequence(input) {
        Ok(sequence) => kernel.arm_sequence(&sequence),
        Err(err) => err,
    }
}

fn arm_command(hwnd: u64) -> SyscallResponse<()> {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() {
        return cli_error(PosixErrno::Einval, "S1", "could not read action sequence");
    }
    let sequence = match parse_arm_sequence(&input) {
        Ok(seq) => seq,
        Err(err) => return err,
    };
    with_kernel(Some(hwnd), |kernel| kernel.arm_sequence(&sequence))
}

fn exec_command(hwnd: u64) -> SyscallResponse<()> {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() {
        return cli_error(PosixErrno::Einval, "S1", "could not read action sequence");
    }
    let sequence = match parse_arm_sequence(&input) {
        Ok(seq) => seq,
        Err(err) => return err,
    };
    with_kernel(Some(hwnd), |kernel| kernel.exec_sequence(&sequence))
}

fn status_command() -> SyscallResponse<KernelStatus> {
    with_kernel(None, |kernel| kernel.status())
}

fn reset_command() -> SyscallResponse<()> {
    with_kernel(None, |kernel| kernel.reset())
}

fn with_kernel<T>(
    target_hwnd: Option<u64>,
    operation: impl FnOnce(&mut ArPosixKernelAdapter) -> SyscallResponse<T>,
) -> SyscallResponse<T> {
    match ArHidDriver::open() {
        Ok(driver) => {
            let driver = Arc::new(driver);
            let mut kernel = ArPosixKernelAdapter::new(driver, target_hwnd);
            operation(&mut kernel)
        }
        Err(error) => driver_error_response(&error),
    }
}

fn driver_error_response<T>(error: &DriverError) -> SyscallResponse<T> {
    let errno = match error {
        DriverError::AccessDenied(_) => PosixErrno::Eacces,
        DriverError::Canceled => PosixErrno::Eintr,
        DriverError::ConnectFailed(_)
        | DriverError::IoctlFailed { .. }
        | DriverError::UnsupportedPlatform => PosixErrno::Enodev,
    };
    cli_error(errno, "S0", "kernel driver is unavailable")
}

fn cli_error<T>(errno: PosixErrno, state: &str, hint: &str) -> SyscallResponse<T> {
    SyscallResponse::err(errno, state, Some(hint.to_owned()))
}

fn write_json_line<T: Serialize>(response: &SyscallResponse<T>) {
    match serde_json::to_string(response) {
        Ok(json) => println!("{json}"),
        Err(_) => println!(
            "{}",
            serde_json::to_string(&SyscallResponse::<()>::err(
                PosixErrno::Enodev,
                "S0",
                Some("response serialization failed".to_owned()),
            ))
            .expect("fixed syscall response is serializable")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct MockKernel {
        arm_calls: Cell<usize>,
    }

    impl ArPosixKernel for MockKernel {
        fn list_windows(&self) -> SyscallResponse<Vec<WindowInfo>> {
            windows_response(Vec::new(), "S1")
        }

        fn arm_sequence(&mut self, _sequence: &ActionSequenceV1) -> SyscallResponse<()> {
            self.arm_calls.set(self.arm_calls.get() + 1);
            SyscallResponse::ok("S7", None)
        }

        fn reset(&mut self) -> SyscallResponse<()> {
            SyscallResponse::ok("S1", None)
        }

        fn status(&self) -> SyscallResponse<KernelStatus> {
            SyscallResponse::ok(
                "S1",
                Some(KernelStatus {
                    armed: false,
                    active_sequence_id: None,
                }),
            )
        }
    }

    fn valid_sequence() -> ActionSequenceV1 {
        ActionSequenceV1 {
            schema_version: "ar-posix.v1".to_owned(),
            id: "cli_test".to_owned(),
            name: "CLI test".to_owned(),
            ops: vec![ar_posix::PosixOp::WaitMs { ms: 10 }],
        }
    }

    #[test]
    fn parses_decimal_and_hexadecimal_handles() {
        assert!(matches!(
            parse_command(["arm", "--hwnd", "42"].map(str::to_owned)),
            Ok(Command::Arm { hwnd: 42 })
        ));
        assert!(matches!(
            parse_command(["arm", "--hwnd", "0x2A"].map(str::to_owned)),
            Ok(Command::Arm { hwnd: 42 })
        ));
        assert!(matches!(
            parse_command(["arm", "--hwnd", "0x2A", "--execute"].map(str::to_owned)),
            Ok(Command::Exec { hwnd: 42 })
        ));
        assert!(matches!(
            parse_command(["exec", "--hwnd", "0x2A"].map(str::to_owned)),
            Ok(Command::Exec { hwnd: 42 })
        ));
        assert!(parse_command(["arm", "--hwnd", "0"].map(str::to_owned)).is_err());
        assert!(parse_command(["exec", "--hwnd", "0"].map(str::to_owned)).is_err());
    }

    #[test]
    fn exec_transitions_s1_s7_s8_s7_and_fails_closed_on_efocus() {
        use adaptive_runner_v4::ar_posix_adapter::WindowProvider;
        use adaptive_runner_v4::authority_guard::ForegroundWindowProbe;
        use adaptive_runner_v4::hid_ioctl::{
            ArKeyPacket, ArMousePacket, DriverError, HidDriverTransport, KernelTrigger, KEY_BREAK,
        };
        use adaptive_runner_v4::keyring_store::InMemorySecretVault;
        use adaptive_runner_v4::motor_executor::{
            ClientAreaProbe, ImeProbe, ScreenGeometry, ScreenProbe,
        };
        use adaptive_runner_v4::motor_rt::ImeCheckOutcome;
        use adaptive_runner_v4::sequence_store::SequenceStore;
        use adaptive_runner_v4::state_machine::{AbortReason, UiRect};
        use adaptive_runner_v4::window_picker::WindowCandidate;
        use std::sync::Mutex;

        #[derive(Default)]
        struct MockDriver {
            armed: Mutex<bool>,
            keys: Mutex<Vec<ArKeyPacket>>,
        }
        impl HidDriverTransport for MockDriver {
            fn set_armed(&self, armed: bool) -> Result<(), DriverError> {
                *self.armed.lock().unwrap() = armed;
                Ok(())
            }
            fn get_armed(&self) -> Result<bool, DriverError> {
                Ok(*self.armed.lock().unwrap())
            }
            fn inject_keyboard(&self, packet: ArKeyPacket) -> Result<(), DriverError> {
                self.keys.lock().unwrap().push(packet);
                Ok(())
            }
            fn inject_mouse(&self, _packet: ArMousePacket) -> Result<(), DriverError> {
                Ok(())
            }
            fn wait_trigger(&self) -> Result<KernelTrigger, DriverError> {
                Ok(KernelTrigger::EscAbort)
            }
            fn cancel_pending_io(&self) {}
        }

        struct MockWindows;
        impl WindowProvider for MockWindows {
            fn visible_windows(&self) -> Vec<WindowCandidate> {
                vec![WindowCandidate {
                    hwnd: 0x42,
                    title: "Test".to_owned(),
                    exe_path: r"C:\test\test.exe".to_owned(),
                }]
            }
        }

        struct MockFg(u64);
        impl ForegroundWindowProbe for MockFg {
            fn foreground_hwnd(&self) -> u64 {
                self.0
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
                    cursor_x: 100,
                    cursor_y: 100,
                }
            }
        }
        struct MockClientArea;
        impl ClientAreaProbe for MockClientArea {
            fn client_area_screen_rect(&self, _hwnd: u64) -> Result<UiRect, AbortReason> {
                Ok(UiRect {
                    left: 0,
                    top: 0,
                    right: 800,
                    bottom: 600,
                })
            }
        }
        struct MockIme;
        impl ImeProbe for MockIme {
            fn query(&self, _hwnd: u64) -> ImeCheckOutcome {
                ImeCheckOutcome::EnglishReady
            }
        }

        let tmp_dir = std::env::temp_dir().join("ar_sh_exec_test_seq");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let seq = ActionSequenceV1 {
            schema_version: "ar-posix.v1".to_owned(),
            id: "exec_test".to_owned(),
            name: "Exec Test".to_owned(),
            ops: vec![
                PosixOp::KeyDown { make_code: 30 },
                PosixOp::WaitMs { ms: 40 },
                PosixOp::KeyUp { make_code: 30 },
            ],
        };

        // 1. Happy path: S1 -> S7 -> S8 -> S7 and disarms driver
        let drv = Arc::new(MockDriver::default());
        let mut adapter = ArPosixKernelAdapter::with_components(
            drv.clone(),
            Arc::new(InMemorySecretVault::default()),
            SequenceStore::new(tmp_dir.clone()),
            Arc::new(MockWindows),
            Some(0x42),
        );
        let ok_resp = adapter.exec_sequence_with_probes(
            &seq,
            &MockFg(0x42),
            &MockScreen,
            &MockClientArea,
            &MockIme,
        );
        assert!(ok_resp.ok);
        assert_eq!(ok_resp.state, "S7");
        assert!(!*drv.armed.lock().unwrap());
        assert_eq!(drv.keys.lock().unwrap().len(), 2);

        // 2. Non-foreground fail-closed: efocus -> S9, disarmed, residual directional KeyUp sent
        let drv2 = Arc::new(MockDriver::default());
        let mut adapter2 = ArPosixKernelAdapter::with_components(
            drv2.clone(),
            Arc::new(InMemorySecretVault::default()),
            SequenceStore::new(tmp_dir.clone()),
            Arc::new(MockWindows),
            Some(0x42),
        );
        let err_resp = adapter2.exec_sequence_with_probes(
            &seq,
            &MockFg(0x999),
            &MockScreen,
            &MockClientArea,
            &MockIme,
        );
        assert!(!err_resp.ok);
        assert_eq!(err_resp.errno, PosixErrno::Efocus);
        assert_eq!(err_resp.state, "S9");
        assert!(!*drv2.armed.lock().unwrap());
        assert!(drv2
            .keys
            .lock()
            .unwrap()
            .iter()
            .any(|k| (k.flags & KEY_BREAK) != 0));
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn arm_json_is_validated_before_the_kernel_call() {
        let mut kernel = MockKernel {
            arm_calls: Cell::new(0),
        };
        let mut invalid = valid_sequence();
        invalid.schema_version = "ar-posix.v2".to_owned();
        let response = arm_from_json(&mut kernel, &serde_json::to_string(&invalid).unwrap());
        assert!(!response.ok);
        assert_eq!(response.errno, PosixErrno::Einval);
        assert_eq!(kernel.arm_calls.get(), 0);

        let response = arm_from_json(
            &mut kernel,
            &serde_json::to_string(&valid_sequence()).unwrap(),
        );
        assert!(response.ok);
        assert_eq!(response.state, "S7");
        assert_eq!(kernel.arm_calls.get(), 1);
    }

    #[test]
    fn arm_accepts_both_internal_steps_and_ar_posix_ops_json() {
        let mut kernel = MockKernel {
            arm_calls: Cell::new(0),
        };

        let posix_json = r#"{
            "schema_version": "ar-posix.v1",
            "id": "lara_posix_test",
            "name": "Lara Posix Test",
            "ops": [
                { "op": "key_down", "make_code": 32 },
                { "op": "wait_ms", "ms": 80 },
                { "op": "key_up", "make_code": 32 }
            ]
        }"#;
        let posix_seq = parse_arm_sequence(posix_json).unwrap();
        let converted = adaptive_runner_v4::ar_posix_adapter::convert_sequence(&posix_seq).unwrap();
        assert_eq!(
            converted.steps,
            vec![
                ActionStep::KeyDown { make_code: 32 },
                ActionStep::WaitMs { duration_ms: 80 },
                ActionStep::KeyUp { make_code: 32 },
            ]
        );
        let resp_posix = arm_from_json(&mut kernel, posix_json);
        assert!(resp_posix.ok);
        assert_eq!(resp_posix.state, "S7");

        let internal_json = r#"{
            "id": "internal_test",
            "name": "Internal Test",
            "assume_english_ime": "AssumeEnglishOnBlock",
            "steps": [
                { "kind": "key_down", "make_code": 30 },
                { "kind": "wait_ms", "duration_ms": 60 },
                { "kind": "key_up", "make_code": 30 }
            ]
        }"#;
        let resp_internal = arm_from_json(&mut kernel, internal_json);
        assert!(resp_internal.ok);
        assert_eq!(resp_internal.state, "S7");
        assert_eq!(kernel.arm_calls.get(), 2);
    }

    #[test]
    fn syscall_responses_render_as_one_deterministic_json_line() {
        let responses = [
            (
                serde_json::to_string(&windows_response(Vec::new(), "S1")).unwrap(),
                r#"{"ok":true,"errno":"ok","state":"S1","data":[],"hint":null}"#,
            ),
            (
                serde_json::to_string(&SyscallResponse::ok(
                    "S1",
                    Some(KernelStatus {
                        armed: false,
                        active_sequence_id: None,
                    }),
                ))
                .unwrap(),
                r#"{"ok":true,"errno":"ok","state":"S1","data":{"armed":false,"active_sequence_id":null},"hint":null}"#,
            ),
            (
                serde_json::to_string(&SyscallResponse::<()>::ok("S7", None)).unwrap(),
                r#"{"ok":true,"errno":"ok","state":"S7","data":null,"hint":null}"#,
            ),
            (
                serde_json::to_string(&SyscallResponse::<()>::err(
                    PosixErrno::Einval,
                    "S1",
                    Some("invalid input".to_owned()),
                ))
                .unwrap(),
                r#"{"ok":false,"errno":"einval","state":"S1","data":null,"hint":"invalid input"}"#,
            ),
        ];

        for (json, expected) in responses {
            assert!(!json.contains('\n'));
            assert!(serde_json::from_str::<serde_json::Value>(&json)
                .unwrap()
                .is_object());
            assert_eq!(json, expected);
        }
    }
}
