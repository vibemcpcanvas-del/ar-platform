use ar_posix::PosixErrno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::env;
use std::process;

const SCHEMA_VERSION: &str = "ar-posix.v1";
const CONTRACT_PATH: &str = "contracts/ar-drvctl.v1.schema.json";
const CONTRACT_SCHEMA_JSON: &str = include_str!("../../../contracts/ar-drvctl.v1.schema.json");
const DEVICE_PATH: &str = r"\\.\ArHidFilter";
const SERVICE_NAME: &str = "ArHidFilter";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DrvctlStatusOutput {
    schema_version: String,
    ok: bool,
    command: String,
    device_path: String,
    device_openable: bool,
    access_denied: bool,
    service_name: String,
    service_registered: bool,
    ready: bool,
    detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DrvctlContractOutput {
    schema_version: String,
    ok: bool,
    command: String,
    tool: String,
    tool_version: String,
    contract_path: String,
    schema_sha256: String,
    schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DrvctlErrorOutput {
    schema_version: String,
    ok: bool,
    errno: PosixErrno,
    error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProbeSnapshot {
    device_openable: bool,
    access_denied: bool,
    service_registered: bool,
    detail: String,
}

trait DriverProbe {
    fn probe(&self) -> ProbeSnapshot;
}

#[cfg(windows)]
struct Win32DriverProbe;

#[cfg(windows)]
mod win32_impl {
    use super::{DriverProbe, ProbeSnapshot};
    use windows::core::w;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct RegKeyGuard(HKEY);
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    impl DriverProbe for super::Win32DriverProbe {
        fn probe(&self) -> ProbeSnapshot {
            let mut hkey = HKEY::default();
            let reg_status = unsafe {
                RegOpenKeyExW(
                    HKEY_LOCAL_MACHINE,
                    w!(r"SYSTEM\CurrentControlSet\Services\ArHidFilter"),
                    Some(0),
                    KEY_READ,
                    &mut hkey,
                )
            };
            let service_registered = reg_status.is_ok();
            let _reg_guard = if service_registered {
                Some(RegKeyGuard(hkey))
            } else {
                None
            };

            let access = FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0;
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
            match unsafe {
                CreateFileW(
                    w!(r"\\.\ArHidFilter"),
                    access,
                    share,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            } {
                Ok(handle) => {
                    let _guard = HandleGuard(handle);
                    ProbeSnapshot {
                        device_openable: true,
                        access_denied: false,
                        service_registered,
                        detail: if service_registered {
                            "ArHidFilter device openable and KMDF service registered".to_string()
                        } else {
                            "ArHidFilter device openable but service registry key missing"
                                .to_string()
                        },
                    }
                }
                Err(err) => {
                    let code = err.code().0 as u32 & 0xFFFF;
                    let access_denied = code == ERROR_ACCESS_DENIED.0;
                    let detail = if access_denied {
                        "ArHidFilter device present but access denied (elevation required)"
                            .to_string()
                    } else if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
                        "ArHidFilter device node not present".to_string()
                    } else {
                        format!("CreateFileW(\\\\.\\ArHidFilter) failed: {err}")
                    };
                    ProbeSnapshot {
                        device_openable: false,
                        access_denied,
                        service_registered,
                        detail,
                    }
                }
            }
        }
    }
}

#[cfg(any(test, not(windows)))]
struct MockDriverProbe {
    snapshot: ProbeSnapshot,
}

#[cfg(any(test, not(windows)))]
impl Default for MockDriverProbe {
    fn default() -> Self {
        Self {
            snapshot: ProbeSnapshot {
                device_openable: false,
                access_denied: false,
                service_registered: false,
                detail: "non-Windows headless environment: KMDF driver unavailable".to_string(),
            },
        }
    }
}

#[cfg(any(test, not(windows)))]
impl DriverProbe for MockDriverProbe {
    fn probe(&self) -> ProbeSnapshot {
        self.snapshot.clone()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum CliCommand {
    Status { strict: bool },
    Contract,
}

fn parse_args<I>(args: I) -> Result<CliCommand, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    let first = iter
        .next()
        .ok_or_else(|| "missing subcommand: expected `status` or `--contract`".to_string())?;

    match first.as_str() {
        "--contract" => {
            if let Some(extra) = iter.next() {
                return Err(format!("unexpected argument after `--contract`: `{extra}`"));
            }
            Ok(CliCommand::Contract)
        }
        "status" => {
            let mut strict = false;
            for arg in iter {
                match arg.as_str() {
                    "--cli" => {}
                    "--strict" => strict = true,
                    other => return Err(format!("unknown argument for `status`: `{other}`")),
                }
            }
            Ok(CliCommand::Status { strict })
        }
        other => Err(format!(
            "unknown subcommand `{other}`: expected `status` or `--contract`"
        )),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn build_status(probe: &dyn DriverProbe) -> DrvctlStatusOutput {
    let snap = probe.probe();
    let ready = snap.device_openable && snap.service_registered;
    DrvctlStatusOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: true,
        command: "status".to_string(),
        device_path: DEVICE_PATH.to_string(),
        device_openable: snap.device_openable,
        access_denied: snap.access_denied,
        service_name: SERVICE_NAME.to_string(),
        service_registered: snap.service_registered,
        ready,
        detail: snap.detail,
    }
}

fn build_contract() -> Result<DrvctlContractOutput, String> {
    let schema: serde_json::Value = serde_json::from_str(CONTRACT_SCHEMA_JSON)
        .map_err(|e| format!("embedded contract schema invalid: {e}"))?;
    Ok(DrvctlContractOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: true,
        command: "contract".to_string(),
        tool: env!("CARGO_PKG_NAME").to_string(),
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        contract_path: CONTRACT_PATH.to_string(),
        schema_sha256: sha256_hex(CONTRACT_SCHEMA_JSON.as_bytes()),
        schema,
    })
}

fn emit_error_and_exit(errno: PosixErrno, message: String) -> ! {
    let payload = DrvctlErrorOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: false,
        errno,
        error: message,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        eprintln!("{json}");
    }
    process::exit(errno as i32);
}

fn default_probe() -> Box<dyn DriverProbe> {
    #[cfg(windows)]
    {
        Box::new(Win32DriverProbe)
    }
    #[cfg(not(windows))]
    {
        Box::new(MockDriverProbe::default())
    }
}

fn main() {
    let cmd = match parse_args(env::args()) {
        Ok(c) => c,
        Err(msg) => emit_error_and_exit(PosixErrno::Einval, msg),
    };

    match cmd {
        CliCommand::Contract => match build_contract() {
            Ok(out) => match serde_json::to_string(&out) {
                Ok(json) => println!("{json}"),
                Err(e) => emit_error_and_exit(PosixErrno::Einval, format!("serialization failed: {e}")),
            },
            Err(msg) => emit_error_and_exit(PosixErrno::Einval, msg),
        },
        CliCommand::Status { strict } => {
            let probe = default_probe();
            let status = build_status(probe.as_ref());
            match serde_json::to_string(&status) {
                Ok(json) => println!("{json}"),
                Err(e) => emit_error_and_exit(PosixErrno::Einval, format!("serialization failed: {e}")),
            }
            if strict && !status.ready {
                let errno = if status.access_denied {
                    PosixErrno::Eacces
                } else {
                    PosixErrno::Enodev
                };
                emit_error_and_exit(errno, status.detail);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reports_ready_only_when_device_and_service_present() {
        let ready_probe = MockDriverProbe {
            snapshot: ProbeSnapshot {
                device_openable: true,
                access_denied: false,
                service_registered: true,
                detail: "ok".to_string(),
            },
        };
        let st = build_status(&ready_probe);
        assert!(st.ready);
        assert!(st.device_openable);
        assert!(st.service_registered);

        let missing_probe = MockDriverProbe::default();
        let st_missing = build_status(&missing_probe);
        assert!(!st_missing.ready);
    }

    #[test]
    fn parses_status_strict_and_contract_args() {
        assert_eq!(
            parse_args(["ar-drvctl".into(), "status".into(), "--strict".into()]).unwrap(),
            CliCommand::Status { strict: true }
        );
        assert_eq!(
            parse_args(["ar-drvctl".into(), "--contract".into()]).unwrap(),
            CliCommand::Contract
        );
        assert!(parse_args(["ar-drvctl".into()]).is_err());
    }

    #[test]
    fn denies_unknown_fields_and_matches_contract_schema() {
        let bad = r#"{"schema_version":"ar-posix.v1","ok":true,"command":"status","device_path":"\\\\.\\ArHidFilter","device_openable":false,"access_denied":false,"service_name":"ArHidFilter","service_registered":false,"ready":false,"detail":"x","extra":1}"#;
        assert!(serde_json::from_str::<DrvctlStatusOutput>(bad).is_err());

        let contract = build_contract().unwrap();
        assert_eq!(contract.schema_version, "ar-posix.v1");
        assert_eq!(contract.tool, "ar-drvctl");
        assert_eq!(contract.schema_sha256.len(), 64);
    }
}
