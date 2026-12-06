//! Declarative `ActionSequence` JSON persistence and deterministic intent parser (`S1`–`S5`).
//!
//! Zero-Persistence Invariant (`[INV-04]`):
//! - Saves ONLY validated `ActionSequence` definitions (`{{SECRET:ALIAS}}` tokens only).
//! - MUST NOT store decrypted secrets, telemetry counters, timestamps, or timing logs.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

use crate::keyring_store::validate_alias;
use crate::state_machine::{ActionSequence, ActionStep, ImePolicy, MouseButton, UiRect};

#[derive(Debug, Error)]
pub enum SequenceStoreError {
    #[error("invalid sequence id '{0}' (expected 1..=64 chars of [A-Za-z0-9_-])")]
    InvalidId(String),
    #[error("sequence validation failed: {0}")]
    Validation(String),
    #[error("intent parse error on line {line}: {reason}")]
    Parse { line: usize, reason: String },
    #[error("storage error: {0}")]
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SequenceSummary {
    pub id: String,
    pub name: String,
    pub step_count: usize,
}

/// Validates sequence filenames to prevent directory traversal.
pub fn validate_sequence_id(id: &str) -> Result<&str, SequenceStoreError> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(SequenceStoreError::InvalidId(id.to_string()));
    }
    Ok(trimmed)
}

/// Filesystem repository for declarative `ActionSequence` definitions.
pub struct SequenceStore {
    root: PathBuf,
}

impl SequenceStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn default_app_dir() -> PathBuf {
        let env_home = std::env::var_os("AR_PLATFORM_HOME");
        let default_platform = Path::new(r"D:\ar-platform");
        Self::resolve_sequences_dir(
            env_home.as_deref(),
            default_platform.is_dir(),
            std::env::var_os("APPDATA").as_deref(),
            std::env::var_os("LOCALAPPDATA").as_deref(),
        )
    }

    pub fn resolve_sequences_dir(
        ar_platform_home: Option<&std::ffi::OsStr>,
        default_platform_exists: bool,
        appdata: Option<&std::ffi::OsStr>,
        local_appdata: Option<&std::ffi::OsStr>,
    ) -> PathBuf {
        if let Some(home) = ar_platform_home.filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join("state").join("sequences");
        }
        if default_platform_exists {
            return PathBuf::from(r"D:\ar-platform").join("state").join("sequences");
        }
        let base = appdata
            .or(local_appdata)
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("AdaptiveRunnerV4").join("sequences")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path_for(&self, id: &str) -> Result<PathBuf, SequenceStoreError> {
        let valid = validate_sequence_id(id)?;
        Ok(self.root.join(format!("{valid}.json")))
    }

    pub fn save(&self, sequence: &ActionSequence) -> Result<PathBuf, SequenceStoreError> {
        validate_sequence_id(&sequence.id)?;
        sequence
            .validate()
            .map_err(|e| SequenceStoreError::Validation(e.to_string()))?;

        fs::create_dir_all(&self.root)
            .map_err(|e| SequenceStoreError::Io(format!("create_dir_all failed: {e}")))?;

        let valid = validate_sequence_id(&sequence.id)?;
        let path = self.path_for(valid)?;
        let json = serde_json::to_string_pretty(sequence)
            .map_err(|e| SequenceStoreError::Validation(e.to_string()))?;
        let tmp_path = self
            .root
            .join(format!(".{valid}.json.tmp.{}", std::process::id()));
        fs::write(&tmp_path, json)
            .map_err(|e| SequenceStoreError::Io(format!("write temp failed: {e}")))?;
        if let Err(err) = fs::rename(&tmp_path, &path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(SequenceStoreError::Io(format!("atomic rename failed: {err}")));
        }
        Ok(path)
    }

    pub fn load(&self, id: &str) -> Result<ActionSequence, SequenceStoreError> {
        let path = self.path_for(id)?;
        let raw = fs::read_to_string(&path)
            .map_err(|e| SequenceStoreError::Io(format!("read failed: {e}")))?;
        let seq: ActionSequence = serde_json::from_str(&raw)
            .map_err(|e| SequenceStoreError::Validation(format!("invalid JSON: {e}")))?;
        if seq.id != id.trim() {
            return Err(SequenceStoreError::Validation(
                "sequence file id mismatch".to_string(),
            ));
        }
        seq.validate()
            .map_err(|e| SequenceStoreError::Validation(e.to_string()))?;
        Ok(seq)
    }

    pub fn list(&self) -> Result<Vec<SequenceSummary>, SequenceStoreError> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let entries = fs::read_dir(&self.root)
            .map_err(|e| SequenceStoreError::Io(format!("read_dir failed: {e}")))?;

        let mut summaries = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                if let Ok(seq) = self.load(stem) {
                    summaries.push(SequenceSummary {
                        id: seq.id,
                        name: seq.name,
                        step_count: seq.steps.len(),
                    });
                }
            }
        }
        summaries.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(summaries)
    }

    pub fn delete(&self, id: &str) -> Result<(), SequenceStoreError> {
        let path = self.path_for(id)?;
        fs::remove_file(path).map_err(|e| SequenceStoreError::Io(format!("remove failed: {e}")))
    }
}

/// Maps JSON or line-oriented DSL commands into a validated `ActionSequence`.
///
/// Supported directives and commands (one per line, `#` comments ignored):
/// - `id: <sequence-id>` / `name: <display-name>`
/// - `ime: assume_english | abort_on_block`
/// - `type <ascii text>`
/// - `secret <ALIAS>` or `secret {{SECRET:ALIAS}}`
/// - `key <ENTER|TAB|SPACE|BACKSPACE|ESC|F1..F12|UP|DOWN|LEFT|RIGHT|0xHEX>`
/// - `click <left>,<top>,<right>,<bottom> [left|right]`
/// - `wait <ms>`
pub fn map_intent_to_sequence(raw_intent: &str) -> Result<ActionSequence, SequenceStoreError> {
    let trimmed = raw_intent.trim();
    if trimmed.is_empty() {
        return Err(SequenceStoreError::Parse {
            line: 1,
            reason: "intent input must not be empty".to_string(),
        });
    }

    if trimmed.starts_with('{') {
        let seq: ActionSequence = serde_json::from_str(trimmed)
            .map_err(|e| SequenceStoreError::Validation(format!("invalid draft JSON: {e}")))?;
        validate_sequence_id(&seq.id)?;
        seq.validate()
            .map_err(|e| SequenceStoreError::Validation(e.to_string()))?;
        return Ok(seq);
    }

    let mut id = "seq-01".to_string();
    let mut name = "Mapped Sequence".to_string();
    let mut ime = ImePolicy::AbortOnBlock;
    let mut steps = Vec::new();

    for (idx, raw_line) in raw_intent.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(rest) = strip_prefix_ci(line, "id:") {
            id = validate_sequence_id(rest)?.to_string();
            continue;
        }
        if let Some(rest) = strip_prefix_ci(line, "name:") {
            let clean = rest.trim();
            if clean.is_empty() {
                return Err(SequenceStoreError::Parse {
                    line: line_no,
                    reason: "name cannot be empty".to_string(),
                });
            }
            name = clean.to_string();
            continue;
        }
        if let Some(rest) = strip_prefix_ci(line, "ime:") {
            ime = match rest.trim().to_ascii_lowercase().as_str() {
                "assume_english" | "assume_english_on_block" => ImePolicy::AssumeEnglishOnBlock,
                "abort" | "abort_on_block" => ImePolicy::AbortOnBlock,
                other => {
                    return Err(SequenceStoreError::Parse {
                        line: line_no,
                        reason: format!("unknown IME policy '{other}'"),
                    });
                }
            };
            continue;
        }

        let (verb, arg) = split_verb(line);
        match verb.to_ascii_lowercase().as_str() {
            "type" => {
                if arg.is_empty() {
                    return Err(SequenceStoreError::Parse {
                        line: line_no,
                        reason: "type requires non-empty text".to_string(),
                    });
                }
                steps.push(ActionStep::TypeText {
                    text: arg.to_string(),
                });
            }
            "secret" | "type_secret" => {
                let token =
                    normalize_secret_arg(arg).map_err(|reason| SequenceStoreError::Parse {
                        line: line_no,
                        reason,
                    })?;
                steps.push(ActionStep::TypeSecret { token });
            }
            "key" => {
                let make_code =
                    parse_key_make_code(arg).ok_or_else(|| SequenceStoreError::Parse {
                        line: line_no,
                        reason: format!("unsupported key specification '{arg}'"),
                    })?;
                steps.push(ActionStep::KeyPress { make_code });
            }
            "click" => {
                let step = parse_click_step(arg).map_err(|reason| SequenceStoreError::Parse {
                    line: line_no,
                    reason,
                })?;
                steps.push(step);
            }
            "wait" => {
                let duration_ms = arg
                    .trim()
                    .trim_end_matches("ms")
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| SequenceStoreError::Parse {
                        line: line_no,
                        reason: format!("invalid wait duration '{arg}'"),
                    })?;
                steps.push(ActionStep::WaitMs { duration_ms });
            }
            other => {
                return Err(SequenceStoreError::Parse {
                    line: line_no,
                    reason: format!(
                        "unknown step command '{other}' (expected type/secret/key/click/wait or JSON)"
                    ),
                });
            }
        }
    }

    let seq = ActionSequence {
        id,
        name,
        assume_english_ime: ime,
        steps,
    };
    validate_sequence_id(&seq.id)?;
    seq.validate()
        .map_err(|e| SequenceStoreError::Validation(e.to_string()))?;
    Ok(seq)
}

fn strip_prefix_ci<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let head = input.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &input[prefix.len()..])
}

fn split_verb(line: &str) -> (&str, &str) {
    match line.find(char::is_whitespace) {
        Some(pos) => (&line[..pos], line[pos..].trim_start()),
        None => (line, ""),
    }
}

fn normalize_secret_arg(arg: &str) -> Result<String, String> {
    let trimmed = arg.trim();
    if trimmed.is_empty() {
        return Err("secret requires ALIAS or {{SECRET:ALIAS}}".to_string());
    }
    if trimmed.starts_with("{{SECRET:") && trimmed.ends_with("}}") {
        let alias = &trimmed["{{SECRET:".len()..trimmed.len() - "}}".len()];
        validate_alias(alias).map_err(|e| e.to_string())?;
        return Ok(trimmed.to_string());
    }
    let valid = validate_alias(trimmed).map_err(|e| e.to_string())?;
    Ok(format!("{{{{SECRET:{valid}}}}}"))
}

fn parse_click_step(arg: &str) -> Result<ActionStep, String> {
    let mut parts = arg.split_whitespace();
    let coords_raw = parts
        .next()
        .ok_or_else(|| "click requires <left>,<top>,<right>,<bottom>".to_string())?;
    let nums: Vec<i32> = coords_raw
        .split(',')
        .map(|s| s.trim().parse::<i32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("invalid click coordinates '{coords_raw}'"))?;
    if nums.len() != 4 {
        return Err("click requires exactly 4 comma-separated coordinates".to_string());
    }
    let (left, top, right, bottom) = (nums[0], nums[1], nums[2], nums[3]);
    if right <= left || bottom <= top {
        return Err("click bounding box must have right > left and bottom > top".to_string());
    }
    let button = match parts.next().map(|s| s.to_ascii_lowercase()).as_deref() {
        None | Some("left") => MouseButton::Left,
        Some("right") => MouseButton::Right,
        Some(other) => return Err(format!("unsupported mouse button '{other}'")),
    };
    if parts.next().is_some() {
        return Err("unexpected extra arguments on click command".to_string());
    }
    Ok(ActionStep::PointerClick {
        target_box: UiRect {
            left,
            top,
            right,
            bottom,
        },
        button,
    })
}

/// Parses named keys or Set-1 hex scan codes (`0x1C`).
pub fn parse_key_make_code(raw: &str) -> Option<u16> {
    let clean = raw.trim();
    if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        return u16::from_str_radix(hex, 16).ok().filter(|&c| c > 0);
    }
    match clean.to_ascii_uppercase().as_str() {
        "ESC" | "ESCAPE" => Some(0x01),
        "BACKSPACE" | "BS" => Some(0x0E),
        "TAB" => Some(0x0F),
        "ENTER" | "RETURN" => Some(0x1C),
        "SPACE" => Some(0x39),
        "CAPSLOCK" => Some(0x3A),
        "F1" => Some(0x3B),
        "F2" => Some(0x3C),
        "F3" => Some(0x3D),
        "F4" => Some(0x3E),
        "F5" => Some(0x3F),
        "F6" => Some(0x40),
        "F7" => Some(0x41),
        "F8" => Some(0x42),
        "F9" => Some(0x43),
        "F10" => Some(0x44),
        "F11" => Some(0x57),
        "F12" => Some(0x58),
        "UP" => Some(0x48),
        "LEFT" => Some(0x4B),
        "RIGHT" => Some(0x4D),
        "DOWN" => Some(0x50),
        "DELETE" | "DEL" => Some(0x53),
        "HOME" => Some(0x47),
        "END" => Some(0x4F),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intent_dsl_maps_all_step_types() {
        let dsl = "\
            # comment\n\
            id: login-flow\n\
            name: Portal Login\n\
            ime: assume_english\n\
            click 100,200,300,260 left\n\
            type operator\n\
            secret OPERATOR_PIN\n\
            wait 150ms\n\
            key ENTER\n\
        ";
        let seq = map_intent_to_sequence(dsl).unwrap();
        assert_eq!(seq.id, "login-flow");
        assert_eq!(seq.name, "Portal Login");
        assert_eq!(seq.assume_english_ime, ImePolicy::AssumeEnglishOnBlock);
        assert_eq!(seq.steps.len(), 5);
        assert_eq!(
            seq.steps[2],
            ActionStep::TypeSecret {
                token: "{{SECRET:OPERATOR_PIN}}".to_string()
            }
        );
        assert_eq!(seq.steps[4], ActionStep::KeyPress { make_code: 0x1C });
    }

    #[test]
    fn sequence_store_roundtrip_and_path_traversal_block() {
        let dir = std::env::temp_dir().join(format!("ar_v4_seq_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = SequenceStore::new(dir.clone());

        let seq =
            map_intent_to_sequence("id: login_1\nname: Test\ntype user\nsecret PIN_1\nkey TAB")
                .unwrap();
        store.save(&seq).unwrap();

        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "login_1");

        let loaded = store.load("login_1").unwrap();
        assert_eq!(loaded, seq);

        assert!(store.load("../evil").is_err());
        assert!(map_intent_to_sequence("type\n").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_draft_with_raw_secret_fails_validation() {
        let bad_json = r#"{
            "id": "bad",
            "name": "Bad",
            "assume_english_ime": "abort_on_block",
            "steps": [{"kind": "type_secret", "token": "raw-password-leak"}]
        }"#;
        assert!(map_intent_to_sequence(bad_json).is_err());
    }

    #[test]
    fn resolve_sequences_dir_respects_ar_platform_home_and_appdata_fallback() {
        use std::ffi::OsStr;

        let from_env = SequenceStore::resolve_sequences_dir(
            Some(OsStr::new(r"D:\custom-ar")),
            false,
            Some(OsStr::new(r"C:\Users\Test\AppData\Roaming")),
            None,
        );
        assert_eq!(from_env, PathBuf::from(r"D:\custom-ar\state\sequences"));

        let from_default_drive = SequenceStore::resolve_sequences_dir(
            None,
            true,
            Some(OsStr::new(r"C:\Users\Test\AppData\Roaming")),
            None,
        );
        assert_eq!(
            from_default_drive,
            PathBuf::from(r"D:\ar-platform\state\sequences")
        );

        let fallback = SequenceStore::resolve_sequences_dir(
            None,
            false,
            Some(OsStr::new(r"C:\Users\Test\AppData\Roaming")),
            None,
        );
        assert_eq!(
            fallback,
            PathBuf::from(r"C:\Users\Test\AppData\Roaming\AdaptiveRunnerV4\sequences")
        );
    }
}
