use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SCHEMA_VERSION: &str = "ar-posix.v1";
pub const CONTRACT_PATH: &str = "contracts/ar-drvctl.v1.schema.json";
pub const CONTRACT_SCHEMA_JSON: &str = include_str!("../../../contracts/ar-drvctl.v1.schema.json");
pub const DEVICE_PATH: &str = r"\\.\ArHidFilter";
pub const SERVICE_NAME: &str = "ArHidFilter";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrvctlStatusOutput {
    pub schema_version: String,
    pub ok: bool,
    pub command: String,
    pub device_path: String,
    pub device_openable: bool,
    pub access_denied: bool,
    pub service_name: String,
    pub service_registered: bool,
    pub ready: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrvctlContractOutput {
    pub schema_version: String,
    pub ok: bool,
    pub command: String,
    pub tool: String,
    pub tool_version: String,
    pub contract_path: String,
    pub schema_sha256: String,
    pub schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrvctlErrorOutput {
    pub schema_version: String,
    pub ok: bool,
    pub errno: ar_posix::PosixErrno,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeSnapshot {
    pub device_openable: bool,
    pub access_denied: bool,
    pub service_registered: bool,
    pub detail: String,
}

pub trait DriverProbe {
    fn probe(&self) -> ProbeSnapshot;
}

#[cfg(windows)]
pub struct Win32DriverProbe;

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
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    };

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

#[cfg(not(windows))]
pub struct MockDriverProbe {
    pub snapshot: ProbeSnapshot,
}

#[cfg(not(windows))]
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

#[cfg(not(windows))]
impl DriverProbe for MockDriverProbe {
    fn probe(&self) -> ProbeSnapshot {
        self.snapshot.clone()
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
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

pub fn build_status(probe: &dyn DriverProbe) -> DrvctlStatusOutput {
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

pub fn build_contract() -> Result<DrvctlContractOutput, String> {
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

pub fn default_probe() -> Box<dyn DriverProbe> {
    #[cfg(windows)]
    {
        Box::new(Win32DriverProbe)
    }
    #[cfg(not(windows))]
    {
        Box::new(MockDriverProbe::default())
    }
}
