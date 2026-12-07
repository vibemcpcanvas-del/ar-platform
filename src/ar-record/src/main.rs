const SCHEMA_VERSION_V1: &str = "ar-posix.v1";
use ar_record::core::{
    compile_recording, BuildMetadata, CompileConfig, DEFAULT_MAX_BLOCK_MS, DEFAULT_MIN_BLOCK_MS,
    DEFAULT_MIN_DWELL_MS,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

const CONTRACT_PATH: &str = "contracts/ar-record.v1.schema.json";
const EMBEDDED_SCHEMA: &str = include_str!("../../../contracts/ar-record.v1.schema.json");

#[derive(Serialize)]
struct RecordErrorOutput {
    schema_version: &'static str,
    ok: bool,
    errno: i32,
    error: String,
}

#[derive(Serialize)]
struct RecordContractOutput {
    schema_version: &'static str,
    ok: bool,
    command: &'static str,
    tool: &'static str,
    tool_version: &'static str,
    contract_path: &'static str,
    schema_sha256: String,
    schema: serde_json::Value,
}

#[derive(Serialize)]
struct RecordCompileOutput {
    schema_version: &'static str,
    ok: bool,
    command: &'static str,
    recording_id: String,
    blocks_written: usize,
    dwell_clamped_count: u32,
    min_dwell_ms: u32,
    block_durations_ms: Vec<u32>,
    tree_file: String,
    block_files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    build_metadata: Option<BuildMetadata>,
}

fn fail_and_exit(msg: impl Into<String>) -> ! {
    let out = RecordErrorOutput {
        schema_version: SCHEMA_VERSION_V1,
        ok: false,
        errno: 22,
        error: msg.into(),
    };
    eprintln!(
        "{}",
        serde_json::to_string(&out).unwrap_or_else(|_| {
            r#"{"schema_version":"ar-posix.v1","ok":false,"errno":22,"error":"serialization error"}"#.to_string()
        })
    );
    process::exit(22);
}

fn emit_contract() {
    let mut hasher = Sha256::new();
    hasher.update(EMBEDDED_SCHEMA.as_bytes());
    let sha = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let schema: serde_json::Value =
        serde_json::from_str(EMBEDDED_SCHEMA).unwrap_or(serde_json::Value::Null);
    let out = RecordContractOutput {
        schema_version: SCHEMA_VERSION_V1,
        ok: true,
        command: "contract",
        tool: "ar-record",
        tool_version: env!("CARGO_PKG_VERSION"),
        contract_path: CONTRACT_PATH,
        schema_sha256: sha,
        schema,
    };
    println!("{}", serde_json::to_string(&out).unwrap());
}

fn run_compile(args: &[String]) {
    let mut input: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut tree_id = String::from("recorded-recipe");
    let mut sequence_dir = String::from("state/sequences/recorded-recipe");
    let mut seed: u64 = 4000;
    let mut min_block_ms: u32 = DEFAULT_MIN_BLOCK_MS;
    let mut max_block_ms: u32 = DEFAULT_MAX_BLOCK_MS;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                if i >= args.len() {
                    fail_and_exit("--input requires a path");
                }
                input = Some(PathBuf::from(&args[i]));
            }
            "--out-dir" => {
                i += 1;
                if i >= args.len() {
                    fail_and_exit("--out-dir requires a directory");
                }
                out_dir = Some(PathBuf::from(&args[i]));
            }
            "--tree-id" => {
                i += 1;
                if i >= args.len() {
                    fail_and_exit("--tree-id requires a value");
                }
                tree_id = args[i].clone();
            }
            "--sequence-dir" => {
                i += 1;
                if i >= args.len() {
                    fail_and_exit("--sequence-dir requires a value");
                }
                sequence_dir = args[i].clone();
            }
            "--seed" => {
                i += 1;
                if i >= args.len() {
                    fail_and_exit("--seed requires u64");
                }
                seed = args[i]
                    .parse::<u64>()
                    .unwrap_or_else(|_| fail_and_exit("invalid --seed"));
            }
            "--min-block-ms" => {
                i += 1;
                if i >= args.len() {
                    fail_and_exit("--min-block-ms requires u32");
                }
                min_block_ms = args[i]
                    .parse::<u32>()
                    .unwrap_or_else(|_| fail_and_exit("invalid --min-block-ms"));
            }
            "--max-block-ms" => {
                i += 1;
                if i >= args.len() {
                    fail_and_exit("--max-block-ms requires u32");
                }
                max_block_ms = args[i]
                    .parse::<u32>()
                    .unwrap_or_else(|_| fail_and_exit("invalid --max-block-ms"));
            }
            other => fail_and_exit(format!("unknown argument `{other}`")),
        }
        i += 1;
    }

    let input_path = input.unwrap_or_else(|| fail_and_exit("--input is required"));
    let out_path = out_dir.unwrap_or_else(|| fail_and_exit("--out-dir is required"));

    let raw = fs::read_to_string(&input_path)
        .unwrap_or_else(|e| fail_and_exit(format!("failed to read `{}`: {e}", input_path.display())));

    let cfg = CompileConfig {
        seed,
        min_dwell_ms: DEFAULT_MIN_DWELL_MS,
        min_block_ms,
        max_block_ms,
    };

    let compiled = compile_recording(&raw, &tree_id, &sequence_dir, cfg)
        .unwrap_or_else(|e| fail_and_exit(e));

    // Only write outputs after every block has passed ar-lint inside compile_recording.
    write_outputs(&out_path, &tree_id, &compiled).unwrap_or_else(|e| fail_and_exit(e));
}

fn write_outputs(
    out_dir: &Path,
    tree_id: &str,
    compiled: &ar_record::core::CompileResult,
) -> Result<(), String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create `{}`: {e}", out_dir.display()))?;

    let mut block_files = Vec::new();
    let mut block_durations_ms = Vec::new();
    for b in &compiled.blocks {
        let p = out_dir.join(&b.file_name);
        let json = serde_json::to_string_pretty(&b.sequence).map_err(|e| e.to_string())?;
        fs::write(&p, format!("{json}\n"))
            .map_err(|e| format!("failed to write `{}`: {e}", p.display()))?;
        block_files.push(p.to_string_lossy().replace('\\', "/"));
        block_durations_ms.push(b.duration_ms);
    }

    let tree_path = out_dir.join(format!("{tree_id}.bt.json"));
    let tree_json = serde_json::to_string_pretty(&compiled.bt_tree).map_err(|e| e.to_string())?;
    fs::write(&tree_path, format!("{tree_json}\n"))
        .map_err(|e| format!("failed to write `{}`: {e}", tree_path.display()))?;

    let out = RecordCompileOutput {
        schema_version: SCHEMA_VERSION_V1,
        ok: true,
        command: "compile",
        recording_id: compiled.recording_id.clone(),
        blocks_written: compiled.blocks.len(),
        dwell_clamped_count: compiled.dwell_clamped_count,
        min_dwell_ms: compiled.min_dwell_ms,
        block_durations_ms,
        tree_file: tree_path.to_string_lossy().replace('\\', "/"),
        block_files,
        build_metadata: compiled.build_metadata.clone(),
    };
    println!("{}", serde_json::to_string(&out).unwrap());
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        fail_and_exit("usage: ar-record --contract | ar-record compile --input <PATH> --out-dir <DIR>");
    }
    match args[0].as_str() {
        "--contract" => {
            if args.len() != 1 {
                fail_and_exit("--contract does not accept extra arguments");
            }
            emit_contract();
        }
        "compile" => run_compile(&args[1..]),
        other => fail_and_exit(format!("unknown subcommand `{other}`")),
    }
}
