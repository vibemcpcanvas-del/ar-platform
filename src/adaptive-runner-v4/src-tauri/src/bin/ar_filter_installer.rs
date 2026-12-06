//! Non-destructive `UpperFilters` installer / uninstaller / restorer for `adaptive-runner-v4`.
//!
//! Design contract:
//! - Uses Win32 SetupAPI (`SetupDiGetClassRegistryPropertyW` / `SetupDiSetClassRegistryPropertyW`,
//!   `SPCRP_UPPERFILTERS = 0x00000011`) on Windows to manipulate `REG_MULTI_SZ` safely.
//! - Keyboard class `{4D36E96B-E325-11CE-BFC1-08002BE10318}`: inserts `ArHidFilter` immediately
//!   BEFORE `kbdclass`.
//! - Mouse class `{4D36E96F-E325-11CE-BFC1-08002BE10318}`: inserts `ArHidFilter` immediately
//!   BEFORE `mouclass`.
//! - Preserves all existing third-party filters (e.g., banking/security/accessibility filters).
//! - Backs up original `REG_MULTI_SZ` arrays to JSON before any write and supports `restore`.
//! - Hard Code 19 guard: aborts immediately before writing if `kbdclass` (or `mouclass`) is
//!   absent from the final array.
//! - Prints an explicit reboot notice after `install`, `uninstall`, or `restore` because PS/2
//!   stacks cannot be stopped/restarted at runtime.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const FILTER_SERVICE_NAME: &str = "ArHidFilter";
pub const KBD_CLASS_DRIVER: &str = "kbdclass";
pub const MOU_CLASS_DRIVER: &str = "mouclass";
pub const DEFAULT_BACKUP_FILE: &str = "ar_upperfilters_backup.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClass {
    Keyboard,
    Mouse,
}

impl DeviceClass {
    pub const fn anchor_driver(self) -> &'static str {
        match self {
            DeviceClass::Keyboard => KBD_CLASS_DRIVER,
            DeviceClass::Mouse => MOU_CLASS_DRIVER,
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            DeviceClass::Keyboard => "Keyboard ({4D36E96B-E325-11CE-BFC1-08002BE10318})",
            DeviceClass::Mouse => "Mouse ({4D36E96F-E325-11CE-BFC1-08002BE10318})",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpperFiltersBackup {
    pub keyboard_upper_filters: Vec<String>,
    pub mouse_upper_filters: Vec<String>,
}

#[derive(Debug, Error)]
pub enum InstallerError {
    #[error("safety abort (Code 19 protection): required class driver '{anchor}' missing from final {class_name} UpperFilters")]
    MissingAnchorDriver {
        anchor: &'static str,
        class_name: &'static str,
    },
    #[error("I/O error on backup file '{path}': {source}")]
    BackupIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid backup JSON: {0}")]
    BackupJson(#[from] serde_json::Error),
    #[error("pre-flight abort (Code 19 protection): service 'HKLM\\SYSTEM\\CurrentControlSet\\Services\\{service}' is not registered; install driver INF first")]
    ServiceNotRegistered { service: &'static str },
    #[error("Windows SetupAPI error ({op}): {detail}")]
    SetupApi { op: &'static str, detail: String },
    #[error("SetupAPI registry operations require Windows (run as Administrator)")]
    UnsupportedPlatform,
}

/// Validates that the anchor class driver (`kbdclass` / `mouclass`) exists in `filters`
/// before any registry write (Code 19 protection).
pub fn guard_anchor_present(class: DeviceClass, filters: &[String]) -> Result<(), InstallerError> {
    let anchor = class.anchor_driver();
    let has_anchor = filters.iter().any(|s| s.eq_ignore_ascii_case(anchor));
    if !has_anchor {
        return Err(InstallerError::MissingAnchorDriver {
            anchor,
            class_name: class.display_name(),
        });
    }
    Ok(())
}

/// Non-destructively computes the updated `REG_MULTI_SZ` list with `filter_name` positioned
/// immediately before `class.anchor_driver()` while preserving all third-party filters.
/// Idempotent when `filter_name` is already directly before the anchor.
pub fn plan_install(
    class: DeviceClass,
    current: &[String],
    filter_name: &str,
) -> Result<Vec<String>, InstallerError> {
    guard_anchor_present(class, current)?;

    // Remove any existing occurrence of our own filter so misordered tail entries are relocated
    // cleanly without touching any third-party filter.
    let mut cleaned: Vec<String> = current
        .iter()
        .filter(|entry| !entry.eq_ignore_ascii_case(filter_name))
        .cloned()
        .collect();

    let anchor = class.anchor_driver();
    let anchor_pos = cleaned
        .iter()
        .position(|entry| entry.eq_ignore_ascii_case(anchor))
        .ok_or(InstallerError::MissingAnchorDriver {
            anchor,
            class_name: class.display_name(),
        })?;

    cleaned.insert(anchor_pos, filter_name.to_string());
    guard_anchor_present(class, &cleaned)?;
    Ok(cleaned)
}

/// Precisely removes only `filter_name` while preserving `kbdclass`/`mouclass` and all
/// third-party filters.
pub fn plan_uninstall(
    class: DeviceClass,
    current: &[String],
    filter_name: &str,
) -> Result<Vec<String>, InstallerError> {
    let updated: Vec<String> = current
        .iter()
        .filter(|entry| !entry.eq_ignore_ascii_case(filter_name))
        .cloned()
        .collect();
    guard_anchor_present(class, &updated)?;
    Ok(updated)
}

/// Encodes a `Vec<String>` as a UTF-16 `REG_MULTI_SZ` buffer (double-NUL terminated).
pub fn encode_multi_sz_utf16(entries: &[String]) -> Vec<u16> {
    let mut out = Vec::new();
    for entry in entries {
        if entry.is_empty() {
            continue;
        }
        out.extend(entry.encode_utf16());
        out.push(0);
    }
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

/// Decodes a UTF-16 `REG_MULTI_SZ` buffer into non-empty strings.
pub fn decode_multi_sz_utf16(raw: &[u16]) -> Vec<String> {
    let mut result = Vec::new();
    let mut start = 0usize;
    while start < raw.len() {
        if raw[start] == 0 {
            break;
        }
        let end = raw[start..]
            .iter()
            .position(|&c| c == 0)
            .map(|rel| start + rel)
            .unwrap_or(raw.len());
        if end > start {
            result.push(String::from_utf16_lossy(&raw[start..end]));
        }
        start = end + 1;
    }
    result
}

pub fn write_backup(path: &Path, backup: &UpperFiltersBackup) -> Result<(), InstallerError> {
    let json = serde_json::to_string_pretty(backup)?;
    fs::write(path, json).map_err(|source| InstallerError::BackupIo {
        path: path.display().to_string(),
        source,
    })
}

pub fn read_backup(path: &Path) -> Result<UpperFiltersBackup, InstallerError> {
    let json = fs::read_to_string(path).map_err(|source| InstallerError::BackupIo {
        path: path.display().to_string(),
        source,
    })?;
    let backup: UpperFiltersBackup = serde_json::from_str(&json)?;
    guard_anchor_present(DeviceClass::Keyboard, &backup.keyboard_upper_filters)?;
    guard_anchor_present(DeviceClass::Mouse, &backup.mouse_upper_filters)?;
    Ok(backup)
}

#[cfg(windows)]
mod win_setupapi {
    use super::*;
    use windows::core::GUID;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiGetClassRegistryPropertyW, SetupDiSetClassRegistryPropertyW, SPCRP_UPPERFILTERS,
    };
    use windows::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER};
    use windows::Win32::System::Registry::REG_MULTI_SZ;

    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    };

    pub fn verify_service_registered(service_name: &'static str) -> Result<(), InstallerError> {
        let subkey: Vec<u16> = format!("SYSTEM\\CurrentControlSet\\Services\\{service_name}\0")
            .encode_utf16()
            .collect();
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if status.is_err() {
            return Err(InstallerError::ServiceNotRegistered {
                service: service_name,
            });
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        Ok(())
    }

    const GUID_DEVCLASS_KEYBOARD: GUID = GUID::from_u128(0x4D36E96B_E325_11CE_BFC1_08002BE10318);
    const GUID_DEVCLASS_MOUSE: GUID = GUID::from_u128(0x4D36E96F_E325_11CE_BFC1_08002BE10318);

    fn class_guid(class: DeviceClass) -> GUID {
        match class {
            DeviceClass::Keyboard => GUID_DEVCLASS_KEYBOARD,
            DeviceClass::Mouse => GUID_DEVCLASS_MOUSE,
        }
    }

    pub fn read_upper_filters(class: DeviceClass) -> Result<Vec<String>, InstallerError> {
        let guid = class_guid(class);
        let mut required_bytes = 0u32;
        let mut reg_type = 0u32;

        let probe = unsafe {
            SetupDiGetClassRegistryPropertyW(
                &guid,
                SPCRP_UPPERFILTERS,
                Some(&mut reg_type),
                &mut [],
                Some(&mut required_bytes),
                None,
                None,
            )
        };

        if let Err(err) = probe {
            let last = unsafe { GetLastError() };
            if last != ERROR_INSUFFICIENT_BUFFER {
                return Err(InstallerError::SetupApi {
                    op: "SetupDiGetClassRegistryPropertyW(probe)",
                    detail: err.to_string(),
                });
            }
        }

        if required_bytes == 0 {
            return Ok(Vec::new());
        }

        let mut buf = vec![0u8; required_bytes as usize];
        unsafe {
            SetupDiGetClassRegistryPropertyW(
                &guid,
                SPCRP_UPPERFILTERS,
                Some(&mut reg_type),
                &mut buf,
                Some(&mut required_bytes),
                None,
                None,
            )
        }
        .map_err(|e| InstallerError::SetupApi {
            op: "SetupDiGetClassRegistryPropertyW(read)",
            detail: e.to_string(),
        })?;

        if reg_type != REG_MULTI_SZ.0 {
            return Err(InstallerError::SetupApi {
                op: "SetupDiGetClassRegistryPropertyW(type)",
                detail: format!("expected REG_MULTI_SZ ({}), got {reg_type}", REG_MULTI_SZ.0),
            });
        }

        let utf16: Vec<u16> = buf
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        Ok(decode_multi_sz_utf16(&utf16))
    }

    pub fn write_upper_filters(
        class: DeviceClass,
        filters: &[String],
    ) -> Result<(), InstallerError> {
        guard_anchor_present(class, filters)?;

        let guid = class_guid(class);
        let utf16 = encode_multi_sz_utf16(filters);
        let mut bytes = Vec::with_capacity(utf16.len() * 2);
        for word in utf16 {
            bytes.extend_from_slice(&word.to_le_bytes());
        }

        unsafe {
            SetupDiSetClassRegistryPropertyW(&guid, SPCRP_UPPERFILTERS, Some(&bytes), None, None)
        }
        .map_err(|e| InstallerError::SetupApi {
            op: "SetupDiSetClassRegistryPropertyW",
            detail: e.to_string(),
        })
    }
}

#[cfg(not(windows))]
mod win_setupapi {
    use super::*;

    pub fn verify_service_registered(_service_name: &'static str) -> Result<(), InstallerError> {
        Err(InstallerError::UnsupportedPlatform)
    }

    pub fn read_upper_filters(_class: DeviceClass) -> Result<Vec<String>, InstallerError> {
        Err(InstallerError::UnsupportedPlatform)
    }

    pub fn write_upper_filters(
        _class: DeviceClass,
        _filters: &[String],
    ) -> Result<(), InstallerError> {
        Err(InstallerError::UnsupportedPlatform)
    }
}

fn print_usage() {
    eprintln!("Usage:");
    eprintln!("  ar-filter-installer status");
    eprintln!("  ar-filter-installer install [--keyboard-only] [--backup <path>]");
    eprintln!("  ar-filter-installer uninstall [--keyboard-only]");
    eprintln!("  ar-filter-installer restore [--backup <path>]");
}

fn print_reboot_notice() {
    println!();
    println!(
        "[REBOOT REQUIRED] PS/2 keyboard/mouse stacks cannot be stopped or restarted at runtime."
    );
    println!("Please reboot Windows so the updated UpperFilters order takes effect safely.");
}

fn run_cli() -> Result<(), InstallerError> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return Ok(());
    };

    let keyboard_only = args.iter().any(|a| a == "--keyboard-only");
    let backup_path = args
        .windows(2)
        .find(|w| w[0] == "--backup")
        .map(|w| PathBuf::from(&w[1]))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BACKUP_FILE));

    match cmd {
        "status" => {
            let kbd = win_setupapi::read_upper_filters(DeviceClass::Keyboard)?;
            let mou = win_setupapi::read_upper_filters(DeviceClass::Mouse)?;
            println!("Keyboard UpperFilters: {:?}", kbd);
            println!("Mouse    UpperFilters: {:?}", mou);
        }
        "install" => {
            win_setupapi::verify_service_registered(FILTER_SERVICE_NAME)?;
            let kbd_orig = win_setupapi::read_upper_filters(DeviceClass::Keyboard)?;
            let mou_orig = win_setupapi::read_upper_filters(DeviceClass::Mouse)?;

            write_backup(
                &backup_path,
                &UpperFiltersBackup {
                    keyboard_upper_filters: kbd_orig.clone(),
                    mouse_upper_filters: mou_orig.clone(),
                },
            )?;
            println!(
                "Saved original UpperFilters backup to {}",
                backup_path.display()
            );

            let kbd_next = plan_install(DeviceClass::Keyboard, &kbd_orig, FILTER_SERVICE_NAME)?;
            win_setupapi::write_upper_filters(DeviceClass::Keyboard, &kbd_next)?;
            println!("Updated Keyboard UpperFilters: {:?}", kbd_next);

            if !keyboard_only {
                let mou_next = plan_install(DeviceClass::Mouse, &mou_orig, FILTER_SERVICE_NAME)?;
                win_setupapi::write_upper_filters(DeviceClass::Mouse, &mou_next)?;
                println!("Updated Mouse    UpperFilters: {:?}", mou_next);
            }
            print_reboot_notice();
        }
        "uninstall" => {
            let kbd_orig = win_setupapi::read_upper_filters(DeviceClass::Keyboard)?;
            let kbd_next = plan_uninstall(DeviceClass::Keyboard, &kbd_orig, FILTER_SERVICE_NAME)?;
            win_setupapi::write_upper_filters(DeviceClass::Keyboard, &kbd_next)?;
            println!("Updated Keyboard UpperFilters: {:?}", kbd_next);

            if !keyboard_only {
                let mou_orig = win_setupapi::read_upper_filters(DeviceClass::Mouse)?;
                let mou_next = plan_uninstall(DeviceClass::Mouse, &mou_orig, FILTER_SERVICE_NAME)?;
                win_setupapi::write_upper_filters(DeviceClass::Mouse, &mou_next)?;
                println!("Updated Mouse    UpperFilters: {:?}", mou_next);
            }
            print_reboot_notice();
        }
        "restore" => {
            let backup = read_backup(&backup_path)?;
            win_setupapi::write_upper_filters(
                DeviceClass::Keyboard,
                &backup.keyboard_upper_filters,
            )?;
            win_setupapi::write_upper_filters(DeviceClass::Mouse, &backup.mouse_upper_filters)?;
            println!(
                "Restored Keyboard UpperFilters: {:?}",
                backup.keyboard_upper_filters
            );
            println!(
                "Restored Mouse    UpperFilters: {:?}",
                backup.mouse_upper_filters
            );
            print_reboot_notice();
        }
        _ => print_usage(),
    }

    Ok(())
}

fn main() -> ExitCode {
    match run_cli() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_prepends_before_kbdclass_and_preserves_third_party_filters() {
        let current = vec![
            "ThirdPartySecurityFilter".to_string(),
            "kbdclass".to_string(),
            "OtherUpper".to_string(),
        ];
        let next = plan_install(DeviceClass::Keyboard, &current, FILTER_SERVICE_NAME).unwrap();
        assert_eq!(
            next,
            vec![
                "ThirdPartySecurityFilter".to_string(),
                "ArHidFilter".to_string(),
                "kbdclass".to_string(),
                "OtherUpper".to_string(),
            ]
        );
    }

    #[test]
    fn install_is_idempotent_and_fixes_misordered_tail_entry() {
        let already_ok = vec!["ArHidFilter".to_string(), "kbdclass".to_string()];
        assert_eq!(
            plan_install(DeviceClass::Keyboard, &already_ok, FILTER_SERVICE_NAME).unwrap(),
            already_ok
        );

        let wrong_order = vec!["kbdclass".to_string(), "ArHidFilter".to_string()];
        assert_eq!(
            plan_install(DeviceClass::Keyboard, &wrong_order, FILTER_SERVICE_NAME).unwrap(),
            vec!["ArHidFilter".to_string(), "kbdclass".to_string()]
        );
    }

    #[test]
    fn install_and_uninstall_abort_when_anchor_missing_code_19_guard() {
        let broken = vec!["SomeFilter".to_string()];
        assert!(matches!(
            plan_install(DeviceClass::Keyboard, &broken, FILTER_SERVICE_NAME),
            Err(InstallerError::MissingAnchorDriver {
                anchor: "kbdclass",
                ..
            })
        ));
        assert!(matches!(
            plan_uninstall(DeviceClass::Mouse, &broken, FILTER_SERVICE_NAME),
            Err(InstallerError::MissingAnchorDriver {
                anchor: "mouclass",
                ..
            })
        ));
    }

    #[test]
    fn uninstall_removes_only_ar_hid_filter_preserving_others() {
        let current = vec![
            "TouchEnFilter".to_string(),
            "ArHidFilter".to_string(),
            "kbdclass".to_string(),
        ];
        let next = plan_uninstall(DeviceClass::Keyboard, &current, FILTER_SERVICE_NAME).unwrap();
        assert_eq!(
            next,
            vec!["TouchEnFilter".to_string(), "kbdclass".to_string()]
        );
    }

    #[test]
    fn multi_sz_utf16_roundtrip() {
        let entries = vec!["ArHidFilter".to_string(), "kbdclass".to_string()];
        let encoded = encode_multi_sz_utf16(&entries);
        assert!(encoded.ends_with(&[0, 0]));
        let decoded = decode_multi_sz_utf16(&encoded);
        assert_eq!(decoded, entries);
    }
}
