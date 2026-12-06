mod core;

use crate::core::{humanize_sequence, HumanizeConfig, DEFAULT_MIN_SPAN};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_VERSION: &str = "ar-posix.v1";
const CONTRACT_PATH: &str = "contracts/ar-humanizer.v1.schema.json";
const CONTRACT_SCHEMA_JSON: &str = include_str!("../../../contracts/ar-humanizer.v1.schema.json");

#[derive(Debug, Serialize)]
struct HumanizerContractOutput {
    schema_version: String,
    ok: bool,
    command: String,
    tool: String,
    tool_version: String,
    contract_path: String,
    schema_sha256: String,
    schema: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct HumanizerErrorOutput {
    schema_version: String,
    ok: bool,
    errno: String,
    error: String,
}

#[derive(Debug, PartialEq, Eq)]
enum CliCommand {
    Contract,
    Filter {
        file: Option<PathBuf>,
        seed: Option<u64>,
        min_span: u16,
        split_key_dwell: bool,
    },
}

fn parse_args<I>(args: I) -> Result<CliCommand, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    let mut file: Option<PathBuf> = None;
    let mut seed: Option<u64> = None;
    let mut min_span: u16 = DEFAULT_MIN_SPAN;
    let mut split_key_dwell = true;
    let mut contract = false;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--cli" => {}
            "--contract" => contract = true,
            "--no-key-split" => split_key_dwell = false,
            "--file" => {
                let val = iter.next().ok_or("`--file` requires a path")?;
                file = Some(PathBuf::from(val));
            }
            "--seed" => {
                let val = iter.next().ok_or("`--seed` requires an integer")?;
                seed = Some(
                    val.parse::<u64>()
                        .map_err(|e| format!("invalid `--seed` `{val}`: {e}"))?,
                );
            }
            "--min-span" => {
                let val = iter.next().ok_or("`--min-span` requires 1..=1000")?;
                let parsed = val
                    .parse::<u16>()
                    .map_err(|e| format!("invalid `--min-span` `{val}`: {e}"))?;
                if parsed == 0 || parsed > 1000 {
                    return Err(format!("`--min-span` must be in 1..=1000, got {parsed}"));
                }
                min_span = parsed;
            }
            other => return Err(format!("unknown argument: `{other}`")),
        }
    }

    if contract {
        return Ok(CliCommand::Contract);
    }

    Ok(CliCommand::Filter {
        file,
        seed,
        min_span,
        split_key_dwell,
    })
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

fn entropy_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0xCAFE_BABE);
    nanos ^ (u64::from(process::id()).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

fn fail_and_exit(error: String) -> ! {
    let payload = HumanizerErrorOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: false,
        errno: "einval".to_string(),
        error,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        eprintln!("{json}");
    }
    process::exit(22);
}

fn main() {
    let cmd = match parse_args(env::args()) {
        Ok(c) => c,
        Err(msg) => fail_and_exit(msg),
    };

    match cmd {
        CliCommand::Contract => {
            let schema: serde_json::Value = match serde_json::from_str(CONTRACT_SCHEMA_JSON) {
                Ok(v) => v,
                Err(e) => fail_and_exit(format!("embedded contract schema invalid: {e}")),
            };
            let out = HumanizerContractOutput {
                schema_version: SCHEMA_VERSION.to_string(),
                ok: true,
                command: "contract".to_string(),
                tool: env!("CARGO_PKG_NAME").to_string(),
                tool_version: env!("CARGO_PKG_VERSION").to_string(),
                contract_path: CONTRACT_PATH.to_string(),
                schema_sha256: sha256_hex(CONTRACT_SCHEMA_JSON.as_bytes()),
                schema,
            };
            match serde_json::to_string(&out) {
                Ok(json) => println!("{json}"),
                Err(e) => fail_and_exit(format!("serialization failed: {e}")),
            }
        }
        CliCommand::Filter {
            file,
            seed,
            min_span,
            split_key_dwell,
        } => {
            let raw = match file {
                Some(path) => match fs::read_to_string(&path) {
                    Ok(s) => s,
                    Err(e) => fail_and_exit(format!("failed to read `{}`: {e}", path.display())),
                },
                None => {
                    let mut buf = String::new();
                    if let Err(e) = io::stdin().read_to_string(&mut buf) {
                        fail_and_exit(format!("failed to read stdin: {e}"));
                    }
                    buf
                }
            };

            let config = HumanizeConfig {
                seed: seed.unwrap_or_else(entropy_seed),
                min_span,
                split_key_dwell,
            };
            let out = match humanize_sequence(&raw, config) {
                Ok(seq) => seq,
                Err(err) => fail_and_exit(err),
            };
            match serde_json::to_string(&out) {
                Ok(json) => println!("{json}"),
                Err(e) => fail_and_exit(format!("serialization failed: {e}")),
            }
        }
    }
}
