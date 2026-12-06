//! Windows Credential Manager bridge for `{{SECRET:ALIAS}}` tokens (`[STEP-03]`, `[STEP-05]`, `[INV-02]`).
//!
//! Zero-Persistence Invariant:
//! - Secrets are never cached on disk, in config JSON, or in `UiSnapshot`.
//! - Retrieved secrets live exclusively in `zeroize::Zeroizing<String>` and are scrubbed
//!   immediately on drop or exit from `S8`.

use std::collections::HashMap;
use std::sync::Mutex;

use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

use crate::state_machine::{is_valid_secret_token, ActionSequence, ActionStep};

const TARGET_PREFIX: &str = "AdaptiveRunnerV4/";

#[derive(Debug, Error)]
pub enum KeyringError {
    #[error("invalid secret alias '{0}' (expected 1..=64 chars of [A-Z0-9_-])")]
    InvalidAlias(String),
    #[error("secret '{0}' must not be empty")]
    EmptySecret(String),
    #[error("secret alias '{0}' not found in Windows Credential Manager")]
    NotFound(String),
    #[error("keyring backend error: {0}")]
    Backend(String),
    #[error("OS keyring is only available on Windows")]
    UnsupportedPlatform,
}

/// Validates and normalizes an alias (uppercase ASCII alphanumeric, `_`, `-`).
pub fn validate_alias(alias: &str) -> Result<&str, KeyringError> {
    let trimmed = alias.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(KeyringError::InvalidAlias(alias.to_string()));
    }
    Ok(trimmed)
}

/// Extracts `ALIAS` from `{{SECRET:ALIAS}}`.
pub fn parse_secret_token(token: &str) -> Result<&str, KeyringError> {
    if !is_valid_secret_token(token) {
        return Err(KeyringError::InvalidAlias(token.to_string()));
    }
    Ok(&token["{{SECRET:".len()..token.len() - "}}".len()])
}

/// Collects deduplicated secret aliases referenced by `seq` in encounter order.
pub fn sequence_secret_aliases(seq: &ActionSequence) -> Result<Vec<String>, KeyringError> {
    let mut aliases = Vec::new();
    for step in &seq.steps {
        if let ActionStep::TypeSecret { token } = step {
            let alias = parse_secret_token(token)?.to_string();
            if !aliases.contains(&alias) {
                aliases.push(alias);
            }
        }
    }
    Ok(aliases)
}

/// Abstract secret storage interface enabling fail-closed testing without polluting OS state.
pub trait SecretVault: Send + Sync {
    fn has_secret(&self, alias: &str) -> Result<bool, KeyringError>;
    fn read_secret(&self, alias: &str) -> Result<Zeroizing<String>, KeyringError>;
    fn write_secret(&self, alias: &str, secret: &str) -> Result<(), KeyringError>;
    fn delete_secret(&self, alias: &str) -> Result<(), KeyringError>;
}

/// Returns any aliases referenced in `seq` that are currently absent from `vault`.
pub fn missing_secret_aliases(
    vault: &dyn SecretVault,
    seq: &ActionSequence,
) -> Result<Vec<String>, KeyringError> {
    let mut missing = Vec::new();
    for alias in sequence_secret_aliases(seq)? {
        if !vault.has_secret(&alias)? {
            missing.push(alias);
        }
    }
    Ok(missing)
}

fn target_name_for_alias(alias: &str) -> Result<String, KeyringError> {
    let valid = validate_alias(alias)?;
    Ok(format!("{TARGET_PREFIX}{valid}"))
}

/// Thread-safe volatile memory vault for deterministic tests (never persisted).
#[derive(Default)]
pub struct InMemorySecretVault {
    entries: Mutex<HashMap<String, Zeroizing<String>>>,
}

impl InMemorySecretVault {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretVault for InMemorySecretVault {
    fn has_secret(&self, alias: &str) -> Result<bool, KeyringError> {
        let valid = validate_alias(alias)?;
        Ok(self.entries.lock().unwrap().contains_key(valid))
    }

    fn read_secret(&self, alias: &str) -> Result<Zeroizing<String>, KeyringError> {
        let valid = validate_alias(alias)?;
        self.entries
            .lock()
            .unwrap()
            .get(valid)
            .cloned()
            .ok_or_else(|| KeyringError::NotFound(valid.to_string()))
    }

    fn write_secret(&self, alias: &str, secret: &str) -> Result<(), KeyringError> {
        let valid = validate_alias(alias)?;
        if secret.is_empty() {
            return Err(KeyringError::EmptySecret(valid.to_string()));
        }
        let mut buf = String::with_capacity(secret.len());
        buf.push_str(secret);
        self.entries
            .lock()
            .unwrap()
            .insert(valid.to_string(), Zeroizing::new(buf));
        Ok(())
    }

    fn delete_secret(&self, alias: &str) -> Result<(), KeyringError> {
        let valid = validate_alias(alias)?;
        match self.entries.lock().unwrap().remove(valid) {
            Some(_) => Ok(()),
            None => Err(KeyringError::NotFound(valid.to_string())),
        }
    }
}

#[cfg(windows)]
pub struct Win32SecretVault;

#[cfg(windows)]
impl Win32SecretVault {
    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn is_not_found(err: &windows::core::Error) -> bool {
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        err.code() == windows::core::HRESULT::from_components(1, 7, ERROR_NOT_FOUND.0)
    }
}

#[cfg(windows)]
impl SecretVault for Win32SecretVault {
    fn has_secret(&self, alias: &str) -> Result<bool, KeyringError> {
        match self.read_secret(alias) {
            Ok(secret) => {
                drop(secret);
                Ok(true)
            }
            Err(KeyringError::NotFound(_)) => Ok(false),
            Err(err) => Err(err),
        }
    }

    fn read_secret(&self, alias: &str) -> Result<Zeroizing<String>, KeyringError> {
        use core::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let target = target_name_for_alias(alias)?;
        let target_w = Self::to_wide_null(&target);
        let mut cred_ptr: *mut CREDENTIALW = core::ptr::null_mut();

        let call = unsafe {
            CredReadW(
                PCWSTR(target_w.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &mut cred_ptr,
            )
        };
        if let Err(err) = call {
            if Self::is_not_found(&err) {
                return Err(KeyringError::NotFound(alias.trim().to_string()));
            }
            return Err(KeyringError::Backend(format!("CredReadW failed: {err}")));
        }

        let mut raw = if cred_ptr.is_null() {
            Zeroizing::new(Vec::new())
        } else {
            let cred = unsafe { &*cred_ptr };
            let copied = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                unsafe {
                    core::slice::from_raw_parts(
                        cred.CredentialBlob,
                        cred.CredentialBlobSize as usize,
                    )
                }
                .to_vec()
            };
            unsafe { CredFree(cred_ptr as *const c_void) };
            Zeroizing::new(copied)
        };

        let owned = std::mem::take(&mut *raw);
        let text = String::from_utf8(owned).map_err(|err| {
            let mut bad = err.into_bytes();
            bad.zeroize();
            KeyringError::Backend("stored credential is not valid UTF-8".to_string())
        })?;
        if text.is_empty() {
            return Err(KeyringError::EmptySecret(alias.trim().to_string()));
        }
        Ok(Zeroizing::new(text))
    }

    fn write_secret(&self, alias: &str, secret: &str) -> Result<(), KeyringError> {
        use windows::core::PWSTR;
        use windows::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        let valid = validate_alias(alias)?;
        if secret.is_empty() {
            return Err(KeyringError::EmptySecret(valid.to_string()));
        }

        let target = target_name_for_alias(valid)?;
        let mut target_w = Self::to_wide_null(&target);
        let mut user_w = Self::to_wide_null("adaptive-runner-v4");
        let mut blob = Zeroizing::new(secret.as_bytes().to_vec());
        let blob_len = u32::try_from(blob.len()).map_err(|_| {
            KeyringError::Backend("secret exceeds Windows Credential size limit".to_string())
        })?;

        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target_w.as_mut_ptr()),
            CredentialBlobSize: blob_len,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user_w.as_mut_ptr()),
            ..Default::default()
        };

        unsafe { CredWriteW(&cred, 0) }
            .map_err(|err| KeyringError::Backend(format!("CredWriteW failed: {err}")))
    }

    fn delete_secret(&self, alias: &str) -> Result<(), KeyringError> {
        use windows::core::PCWSTR;
        use windows::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let target = target_name_for_alias(alias)?;
        let target_w = Self::to_wide_null(&target);
        match unsafe { CredDeleteW(PCWSTR(target_w.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(err) if Self::is_not_found(&err) => {
                Err(KeyringError::NotFound(alias.trim().to_string()))
            }
            Err(err) => Err(KeyringError::Backend(format!("CredDeleteW failed: {err}"))),
        }
    }
}

#[cfg(not(windows))]
pub struct UnsupportedSecretVault;

#[cfg(not(windows))]
impl SecretVault for UnsupportedSecretVault {
    fn has_secret(&self, alias: &str) -> Result<bool, KeyringError> {
        validate_alias(alias)?;
        Err(KeyringError::UnsupportedPlatform)
    }

    fn read_secret(&self, alias: &str) -> Result<Zeroizing<String>, KeyringError> {
        validate_alias(alias)?;
        Err(KeyringError::UnsupportedPlatform)
    }

    fn write_secret(&self, alias: &str, _secret: &str) -> Result<(), KeyringError> {
        validate_alias(alias)?;
        Err(KeyringError::UnsupportedPlatform)
    }

    fn delete_secret(&self, alias: &str) -> Result<(), KeyringError> {
        validate_alias(alias)?;
        Err(KeyringError::UnsupportedPlatform)
    }
}

/// Returns the OS-backed fail-closed Credential Manager vault (no plaintext disk fallback).
pub fn os_secret_vault() -> Box<dyn SecretVault> {
    #[cfg(windows)]
    {
        Box::new(Win32SecretVault)
    }
    #[cfg(not(windows))]
    {
        Box::new(UnsupportedSecretVault)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state_machine::{ImePolicy, UiRect};

    #[test]
    fn alias_validation_rejects_bad_inputs() {
        assert!(validate_alias("OPERATOR_PIN").is_ok());
        assert!(validate_alias("API-KEY-2").is_ok());
        assert!(validate_alias("").is_err());
        assert!(validate_alias("lowercase").is_err());
        assert!(validate_alias("BAD/PATH").is_err());
        assert!(validate_alias("HAS SPACE").is_err());
    }

    #[test]
    fn token_extraction_and_dedup_work() {
        assert_eq!(
            parse_secret_token("{{SECRET:OPERATOR_PIN}}").unwrap(),
            "OPERATOR_PIN"
        );
        assert!(parse_secret_token("plaintext").is_err());

        let seq = ActionSequence {
            id: "s1".to_string(),
            name: "n1".to_string(),
            assume_english_ime: ImePolicy::AssumeEnglishOnBlock,
            steps: vec![
                ActionStep::TypeSecret {
                    token: "{{SECRET:PIN_A}}".to_string(),
                },
                ActionStep::PointerClick {
                    target_box: UiRect {
                        left: 0,
                        top: 0,
                        right: 100,
                        bottom: 40,
                    },
                    button: crate::state_machine::MouseButton::Left,
                },
                ActionStep::TypeSecret {
                    token: "{{SECRET:PIN_A}}".to_string(),
                },
                ActionStep::TypeSecret {
                    token: "{{SECRET:PIN_B}}".to_string(),
                },
            ],
        };
        assert_eq!(
            sequence_secret_aliases(&seq).unwrap(),
            vec!["PIN_A".to_string(), "PIN_B".to_string()]
        );
    }

    #[test]
    fn in_memory_vault_roundtrip_and_missing_report() {
        let vault = InMemorySecretVault::new();
        assert!(!vault.has_secret("OPERATOR_PIN").unwrap());
        assert!(vault.write_secret("OPERATOR_PIN", "").is_err());
        vault.write_secret("OPERATOR_PIN", "9402").unwrap();
        assert!(vault.has_secret("OPERATOR_PIN").unwrap());
        assert_eq!(vault.read_secret("OPERATOR_PIN").unwrap().as_str(), "9402");

        let seq = ActionSequence {
            id: "s1".to_string(),
            name: "Login".to_string(),
            assume_english_ime: ImePolicy::AbortOnBlock,
            steps: vec![
                ActionStep::TypeSecret {
                    token: "{{SECRET:OPERATOR_PIN}}".to_string(),
                },
                ActionStep::TypeSecret {
                    token: "{{SECRET:BACKUP_PIN}}".to_string(),
                },
            ],
        };
        assert_eq!(
            missing_secret_aliases(&vault, &seq).unwrap(),
            vec!["BACKUP_PIN".to_string()]
        );

        vault.delete_secret("OPERATOR_PIN").unwrap();
        assert!(!vault.has_secret("OPERATOR_PIN").unwrap());
    }
}
