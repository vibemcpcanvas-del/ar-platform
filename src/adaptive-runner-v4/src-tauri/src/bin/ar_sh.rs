use std::io::{self, Read};
use std::sync::Arc;

use adaptive_runner_v4::ar_posix_adapter::{windows_response, ArPosixKernelAdapter};
use adaptive_runner_v4::hid_ioctl::{ArHidDriver, DriverError};
use adaptive_runner_v4::window_picker::list_visible_windows;
use ar_posix::{ActionSequenceV1, ArPosixKernel, KernelStatus, PosixErrno, SyscallResponse};
#[cfg(test)]
use ar_posix::WindowInfo;
use serde::Serialize;

enum Command {
    Windows,
    Arm { hwnd: u64 },
    Status,
    Reset,
}

fn main() {
    match parse_command(std::env::args().skip(1)) {
        Ok(Command::Windows) => write_json_line(&windows_response(list_visible_windows(), "S1")),
        Ok(Command::Arm { hwnd }) => write_json_line(&arm_command(hwnd)),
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
        _ => Err(cli_error(
            PosixErrno::Einval,
            "S1",
            "usage: ar-sh windows|status|reset|arm --hwnd <HWND>",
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

fn arm_command(hwnd: u64) -> SyscallResponse<()> {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() {
        return cli_error(PosixErrno::Einval, "S1", "could not read action sequence");
    }
    let sequence = match serde_json::from_str::<ActionSequenceV1>(&input) {
        Ok(sequence) => sequence,
        Err(_) => return cli_error(PosixErrno::Einval, "S1", "invalid action sequence JSON"),
    };
    if sequence.validate().is_err() {
        return cli_error(PosixErrno::Einval, "S1", "invalid action sequence");
    }
    with_kernel(Some(hwnd), |kernel| kernel.arm_sequence(&sequence))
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
        assert!(parse_command(["arm", "--hwnd", "0"].map(str::to_owned)).is_err());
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

    fn arm_from_json<K: ArPosixKernel>(kernel: &mut K, input: &str) -> SyscallResponse<()> {
        let sequence = match serde_json::from_str::<ActionSequenceV1>(input) {
            Ok(sequence) => sequence,
            Err(_) => return cli_error(PosixErrno::Einval, "S1", "invalid action sequence JSON"),
        };
        if sequence.validate().is_err() {
            return cli_error(PosixErrno::Einval, "S1", "invalid action sequence");
        }
        kernel.arm_sequence(&sequence)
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
