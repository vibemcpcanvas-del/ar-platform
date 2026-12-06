use ar_posix::{ActionSequenceV1, NormalizedRect, PosixOp};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SCHEMA_VERSION: &str = "ar-posix.v1";
pub const CONTRACT_PATH: &str = "contracts/ar-lint.v1.schema.json";
pub const CONTRACT_SCHEMA_JSON: &str = include_str!("../../../contracts/ar-lint.v1.schema.json");
pub const DEFAULT_MIN_SPAN: u16 = 4;
pub const MIN_KEY_DWELL_MS: u32 = 35;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrictNormalizedRect {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum StrictPosixOp {
    RelClick {
        rect: StrictNormalizedRect,
        button: String,
    },
    TypeAscii {
        text: String,
    },
    TypeSecret {
        alias: String,
    },
    KeyPress {
        make_code: u16,
    },
    KeyDown {
        make_code: u16,
    },
    KeyUp {
        make_code: u16,
    },
    WaitMs {
        ms: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrictActionSequenceV1 {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub ops: Vec<StrictPosixOp>,
}

impl From<StrictNormalizedRect> for NormalizedRect {
    fn from(r: StrictNormalizedRect) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

impl From<StrictPosixOp> for PosixOp {
    fn from(op: StrictPosixOp) -> Self {
        match op {
            StrictPosixOp::RelClick { rect, button } => Self::RelClick {
                rect: rect.into(),
                button,
            },
            StrictPosixOp::TypeAscii { text } => Self::TypeAscii { text },
            StrictPosixOp::TypeSecret { alias } => Self::TypeSecret { alias },
            StrictPosixOp::KeyPress { make_code } => Self::KeyPress { make_code },
            StrictPosixOp::KeyDown { make_code } => Self::KeyDown { make_code },
            StrictPosixOp::KeyUp { make_code } => Self::KeyUp { make_code },
            StrictPosixOp::WaitMs { ms } => Self::WaitMs { ms },
        }
    }
}

impl From<StrictActionSequenceV1> for ActionSequenceV1 {
    fn from(seq: StrictActionSequenceV1) -> Self {
        Self {
            schema_version: seq.schema_version,
            id: seq.id,
            name: seq.name,
            ops: seq.ops.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintViolation {
    pub rule: String,
    pub op_index: Option<usize>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintPassOutput {
    pub schema_version: String,
    pub ok: bool,
    pub command: String,
    pub checks_passed: Vec<String>,
    pub sequence: ActionSequenceV1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintContractOutput {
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
pub struct LintErrorOutput {
    pub schema_version: String,
    pub ok: bool,
    pub errno: String,
    pub error: String,
    pub violations: Vec<LintViolation>,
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

pub fn is_valid_secret_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias.len() <= 64
        && alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn lint_sequence_json(
    raw_json: &str,
    min_span: u16,
) -> Result<LintPassOutput, Vec<LintViolation>> {
    let strict: StrictActionSequenceV1 = serde_json::from_str(raw_json).map_err(|e| {
        vec![LintViolation {
            rule: "schema_strict".to_string(),
            op_index: None,
            message: format!("JSON failed strict ar-posix.v1 schema (deny_unknown_fields): {e}"),
        }]
    })?;

    let mut violations = Vec::new();

    if strict.schema_version != SCHEMA_VERSION {
        violations.push(LintViolation {
            rule: "schema_version".to_string(),
            op_index: None,
            message: format!(
                "expected schema_version `{SCHEMA_VERSION}`, got `{}`",
                strict.schema_version
            ),
        });
    }
    if strict.id.trim().is_empty() {
        violations.push(LintViolation {
            rule: "sequence_id".to_string(),
            op_index: None,
            message: "sequence `id` must be non-empty".to_string(),
        });
    }
    if strict.name.trim().is_empty() {
        violations.push(LintViolation {
            rule: "sequence_name".to_string(),
            op_index: None,
            message: "sequence `name` must be non-empty".to_string(),
        });
    }

    for (idx, op) in strict.ops.iter().enumerate() {
        match op {
            StrictPosixOp::RelClick { rect, button } => {
                if rect.left > 1000 || rect.top > 1000 || rect.right > 1000 || rect.bottom > 1000 {
                    violations.push(LintViolation {
                        rule: "normalized_bounds".to_string(),
                        op_index: Some(idx),
                        message: format!(
                            "rel_click rect ({},{},{},{}) exceeds 0..=1000",
                            rect.left, rect.top, rect.right, rect.bottom
                        ),
                    });
                } else if rect.left > rect.right || rect.top > rect.bottom {
                    violations.push(LintViolation {
                        rule: "ordered_bounds".to_string(),
                        op_index: Some(idx),
                        message: "rel_click rect has inverted bounds".to_string(),
                    });
                } else {
                    let w = rect.right - rect.left;
                    let h = rect.bottom - rect.top;
                    if w < min_span || h < min_span {
                        violations.push(LintViolation {
                            rule: "min_target_span".to_string(),
                            op_index: Some(idx),
                            message: format!(
                                "rel_click target ({w}x{h}) is smaller than minimum span {min_span}"
                            ),
                        });
                    }
                }
                if !matches!(button.as_str(), "left" | "right" | "middle") {
                    violations.push(LintViolation {
                        rule: "click_button".to_string(),
                        op_index: Some(idx),
                        message: format!("unsupported mouse button `{button}`"),
                    });
                }
            }
            StrictPosixOp::TypeAscii { text } => {
                if !text.is_ascii() {
                    violations.push(LintViolation {
                        rule: "ascii_only".to_string(),
                        op_index: Some(idx),
                        message: "type_ascii text contains non-ASCII characters".to_string(),
                    });
                }
                if text.contains("{{") || text.contains("}}") || text.contains("SECRET:") {
                    violations.push(LintViolation {
                        rule: "secret_template_leak".to_string(),
                        op_index: Some(idx),
                        message: "type_ascii text contains `{{SECRET:...}}` template syntax; use `type_secret` instead".to_string(),
                    });
                }
            }
            StrictPosixOp::TypeSecret { alias } => {
                if !is_valid_secret_alias(alias) {
                    violations.push(LintViolation {
                        rule: "secret_alias_format".to_string(),
                        op_index: Some(idx),
                        message: format!(
                            "invalid secret alias `{alias}`: must match ^[a-zA-Z0-9._-]{{1,64}}$ without `{{{{SECRET:...}}}}` wrapper"
                        ),
                    });
                }
            }
            StrictPosixOp::KeyPress { .. } | StrictPosixOp::KeyDown { .. } => {
                match strict.ops.get(idx + 1) {
                    Some(StrictPosixOp::WaitMs { ms }) if *ms < MIN_KEY_DWELL_MS => {
                        violations.push(LintViolation {
                            rule: "overspeed_dwell".to_string(),
                            op_index: Some(idx),
                            message: format!(
                                "key event followed by wait_ms({ms}) violates minimum dwell {MIN_KEY_DWELL_MS}ms"
                            ),
                        });
                    }
                    Some(
                        StrictPosixOp::KeyPress { .. }
                        | StrictPosixOp::KeyDown { .. }
                        | StrictPosixOp::KeyUp { .. },
                    ) => {
                        violations.push(LintViolation {
                            rule: "zero_ms_consecutive_input".to_string(),
                            op_index: Some(idx),
                            message: format!(
                                "consecutive key event without >= {MIN_KEY_DWELL_MS}ms wait_ms"
                            ),
                        });
                    }
                    _ => {}
                }
            }
            StrictPosixOp::KeyUp { .. } => {}
            StrictPosixOp::WaitMs { ms } => {
                if *ms == 0 {
                    violations.push(LintViolation {
                        rule: "zero_ms_wait".to_string(),
                        op_index: Some(idx),
                        message: "wait_ms(0) is forbidden (abnormal 0ms timing)".to_string(),
                    });
                }
            }
        }
    }

    if !violations.is_empty() {
        return Err(violations);
    }

    let sequence: ActionSequenceV1 = strict.into();
    if let Err(errno) = sequence.validate() {
        return Err(vec![LintViolation {
            rule: "ar_posix_validate".to_string(),
            op_index: None,
            message: format!("ActionSequenceV1::validate failed: {errno:?}"),
        }]);
    }

    Ok(LintPassOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: true,
        command: "lint".to_string(),
        checks_passed: vec![
            "schema_strict".to_string(),
            "normalized_bounds".to_string(),
            "min_target_span".to_string(),
            "dwell_timing".to_string(),
            "secret_format".to_string(),
        ],
        sequence,
    })
}

pub fn build_contract_output() -> Result<LintContractOutput, LintViolation> {
    let schema: serde_json::Value =
        serde_json::from_str(CONTRACT_SCHEMA_JSON).map_err(|e| LintViolation {
            rule: "contract_schema".to_string(),
            op_index: None,
            message: format!("embedded contract schema invalid: {e}"),
        })?;
    Ok(LintContractOutput {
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
