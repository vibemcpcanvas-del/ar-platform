use ar_posix::{ActionSequenceV1, NormalizedRect, PosixOp};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process;

const SCHEMA_VERSION: &str = "ar-posix.v1";
const CONTRACT_PATH: &str = "contracts/ar-lint.v1.schema.json";
const CONTRACT_SCHEMA_JSON: &str = include_str!("../../../contracts/ar-lint.v1.schema.json");
const DEFAULT_MIN_SPAN: u16 = 4;
const MIN_KEY_DWELL_MS: u32 = 35;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct StrictNormalizedRect {
    left: u16,
    top: u16,
    right: u16,
    bottom: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum StrictPosixOp {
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
struct StrictActionSequenceV1 {
    schema_version: String,
    id: String,
    name: String,
    ops: Vec<StrictPosixOp>,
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
struct LintViolation {
    rule: String,
    op_index: Option<usize>,
    message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LintPassOutput {
    schema_version: String,
    ok: bool,
    command: String,
    checks_passed: Vec<String>,
    sequence: ActionSequenceV1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LintContractOutput {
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
struct LintErrorOutput {
    schema_version: String,
    ok: bool,
    errno: String,
    error: String,
    violations: Vec<LintViolation>,
}

#[derive(Debug, PartialEq, Eq)]
enum CliCommand {
    Contract,
    Lint {
        file: Option<PathBuf>,
        min_span: u16,
    },
}

fn parse_args<I>(args: I) -> Result<CliCommand, LintViolation>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    let mut file: Option<PathBuf> = None;
    let mut min_span: u16 = DEFAULT_MIN_SPAN;
    let mut contract = false;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--cli" => {}
            "--contract" => contract = true,
            "--file" => {
                let val = iter.next().ok_or_else(|| LintViolation {
                    rule: "cli_args".to_string(),
                    op_index: None,
                    message: "`--file` requires a path".to_string(),
                })?;
                file = Some(PathBuf::from(val));
            }
            "--min-span" => {
                let val = iter.next().ok_or_else(|| LintViolation {
                    rule: "cli_args".to_string(),
                    op_index: None,
                    message: "`--min-span` requires an integer in 1..=1000".to_string(),
                })?;
                let parsed = val.parse::<u16>().map_err(|e| LintViolation {
                    rule: "cli_args".to_string(),
                    op_index: None,
                    message: format!("invalid `--min-span` `{val}`: {e}"),
                })?;
                if parsed == 0 || parsed > 1000 {
                    return Err(LintViolation {
                        rule: "cli_args".to_string(),
                        op_index: None,
                        message: format!("`--min-span` must be in 1..=1000, got {parsed}"),
                    });
                }
                min_span = parsed;
            }
            other => {
                return Err(LintViolation {
                    rule: "cli_args".to_string(),
                    op_index: None,
                    message: format!("unknown argument: `{other}`"),
                });
            }
        }
    }

    if contract {
        return Ok(CliCommand::Contract);
    }

    Ok(CliCommand::Lint { file, min_span })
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

fn is_valid_secret_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias.len() <= 64
        && alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn lint_sequence_json(raw_json: &str, min_span: u16) -> Result<LintPassOutput, Vec<LintViolation>> {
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

fn build_contract_output() -> Result<LintContractOutput, LintViolation> {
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

fn fail_and_exit(error: String, violations: Vec<LintViolation>) -> ! {
    let payload = LintErrorOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: false,
        errno: "einval".to_string(),
        error,
        violations,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        eprintln!("{json}");
    }
    process::exit(22);
}

fn main() {
    let cmd = match parse_args(env::args()) {
        Ok(c) => c,
        Err(v) => fail_and_exit(v.message.clone(), vec![v]),
    };

    match cmd {
        CliCommand::Contract => match build_contract_output() {
            Ok(out) => match serde_json::to_string(&out) {
                Ok(json) => println!("{json}"),
                Err(e) => fail_and_exit(format!("serialization failed: {e}"), vec![]),
            },
            Err(v) => fail_and_exit(v.message.clone(), vec![v]),
        },
        CliCommand::Lint { file, min_span } => {
            let raw = match file {
                Some(path) => match fs::read_to_string(&path) {
                    Ok(s) => s,
                    Err(e) => {
                        let msg = format!("failed to read `{}`: {e}", path.display());
                        fail_and_exit(
                            msg.clone(),
                            vec![LintViolation {
                                rule: "io_read".to_string(),
                                op_index: None,
                                message: msg,
                            }],
                        );
                    }
                },
                None => {
                    let mut buf = String::new();
                    if let Err(e) = io::stdin().read_to_string(&mut buf) {
                        let msg = format!("failed to read stdin: {e}");
                        fail_and_exit(
                            msg.clone(),
                            vec![LintViolation {
                                rule: "io_read".to_string(),
                                op_index: None,
                                message: msg,
                            }],
                        );
                    }
                    buf
                }
            };

            match lint_sequence_json(&raw, min_span) {
                Ok(pass) => match serde_json::to_string(&pass) {
                    Ok(json) => println!("{json}"),
                    Err(e) => fail_and_exit(format!("serialization failed: {e}"), vec![]),
                },
                Err(violations) => fail_and_exit(
                    format!("lint failed with {} violation(s)", violations.len()),
                    violations,
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_valid_json() -> String {
        r#"{
            "schema_version": "ar-posix.v1",
            "id": "seq-ok",
            "name": "Valid Sequence",
            "ops": [
                {"op": "rel_click", "rect": {"left": 100, "top": 100, "right": 200, "bottom": 200}, "button": "left"},
                {"op": "wait_ms", "ms": 120},
                {"op": "type_secret", "alias": "login-password"},
                {"op": "key_press", "make_code": 28},
                {"op": "wait_ms", "ms": 45}
            ]
        }"#
        .to_string()
    }

    #[test]
    fn accepts_valid_sequence() {
        let res = lint_sequence_json(&sample_valid_json(), DEFAULT_MIN_SPAN).unwrap();
        assert!(res.ok);
        assert_eq!(res.sequence.id, "seq-ok");
    }

    #[test]
    fn rejects_unknown_fields_and_out_of_bounds() {
        let unknown_field = r#"{
            "schema_version": "ar-posix.v1",
            "id": "seq-1",
            "name": "Bad",
            "extra": 123,
            "ops": []
        }"#;
        let errs = lint_sequence_json(unknown_field, DEFAULT_MIN_SPAN).unwrap_err();
        assert_eq!(errs[0].rule, "schema_strict");

        let oob = r#"{
            "schema_version": "ar-posix.v1",
            "id": "seq-1",
            "name": "Bad",
            "ops": [
                {"op": "rel_click", "rect": {"left": 990, "top": 0, "right": 1001, "bottom": 20}, "button": "left"}
            ]
        }"#;
        let errs = lint_sequence_json(oob, DEFAULT_MIN_SPAN).unwrap_err();
        assert!(errs.iter().any(|v| v.rule == "normalized_bounds"));
    }

    #[test]
    fn rejects_small_target_overspeed_dwell_zero_wait_and_bad_secret() {
        let bad = r#"{
            "schema_version": "ar-posix.v1",
            "id": "seq-bad",
            "name": "Bad Timing and Secret",
            "ops": [
                {"op": "rel_click", "rect": {"left": 100, "top": 100, "right": 101, "bottom": 101}, "button": "left"},
                {"op": "key_press", "make_code": 28},
                {"op": "wait_ms", "ms": 10},
                {"op": "key_press", "make_code": 28},
                {"op": "key_press", "make_code": 29},
                {"op": "wait_ms", "ms": 0},
                {"op": "type_ascii", "text": "{{SECRET:pw}}"},
                {"op": "type_secret", "alias": "{{SECRET:}}"}
            ]
        }"#;
        let errs = lint_sequence_json(bad, DEFAULT_MIN_SPAN).unwrap_err();
        let rules: Vec<&str> = errs.iter().map(|v| v.rule.as_str()).collect();
        assert!(rules.contains(&"min_target_span"));
        assert!(rules.contains(&"overspeed_dwell"));
        assert!(rules.contains(&"zero_ms_consecutive_input"));
        assert!(rules.contains(&"zero_ms_wait"));
        assert!(rules.contains(&"secret_template_leak"));
        assert!(rules.contains(&"secret_alias_format"));
    }

    #[test]
    fn contract_matches_schema_metadata() {
        let contract = build_contract_output().unwrap();
        assert_eq!(contract.schema_version, "ar-posix.v1");
        assert_eq!(contract.tool, "ar-lint");
        assert_eq!(contract.schema_sha256.len(), 64);
    }
}
