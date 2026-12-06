use ar_lint::{
    build_contract_output, lint_sequence_json, LintErrorOutput, LintViolation, DEFAULT_MIN_SPAN,
    SCHEMA_VERSION,
};
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process;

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
