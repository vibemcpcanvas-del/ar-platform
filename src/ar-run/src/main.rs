use ar_posix::{ActionSequenceV1, ArPosixKernel, DryRunRecordingKernel, PosixErrno};
use ar_run::bt::{run_bt_session, SensorEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_VERSION: &str = "ar-posix.v1";
const CONTRACT_PATH: &str = "contracts/ar-run.v1.schema.json";
const CONTRACT_SCHEMA_JSON: &str = include_str!("../../../contracts/ar-run.v1.schema.json");
const MAX_RETRIES_CAP: u8 = 3;
const MAX_DIAGNOSTIC_PNGS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunSuccessOutput {
    schema_version: String,
    ok: bool,
    command: String,
    state: String,
    dry_run: bool,
    hwnd: String,
    attempts: u8,
    pre_sha256: Option<String>,
    post_sha256: Option<String>,
    changed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunContractOutput {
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
struct RunErrorOutput {
    schema_version: String,
    ok: bool,
    errno: PosixErrno,
    state: String,
    error: String,
    attempts: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProbeSnapshot {
    is_foreground: bool,
    region_sha256: Option<String>,
    point_hex_color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RunError {
    errno: PosixErrno,
    message: String,
    attempts: u8,
}

impl RunError {
    fn circuit_break(errno: PosixErrno, attempts: u8, message: impl Into<String>) -> Self {
        Self {
            errno,
            message: message.into(),
            attempts,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct RunConfig {
    hwnd: String,
    file: Option<PathBuf>,
    rel_rect: Option<String>,
    rel_point: Option<String>,
    expect_change: bool,
    max_retries: u8,
    dry_run: bool,
    seed: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
struct BtConfig {
    profile: PathBuf,
    tree: PathBuf,
    hwnd: Option<String>,
    dry_run: bool,
    max_cycles: usize,
    seed: u64,
    mock_events: Option<PathBuf>,
    platform_root: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
enum CliCommand {
    Contract,
    Run(RunConfig),
    Bt(BtConfig),
}

fn parse_bt_args<I>(mut iter: I) -> Result<CliCommand, RunError>
where
    I: Iterator<Item = String>,
{
    let mut profile: Option<PathBuf> = None;
    let mut tree: Option<PathBuf> = None;
    let mut hwnd: Option<String> = None;
    let mut dry_run = false;
    let mut max_cycles: usize = 10;
    let mut seed: u64 = 1000;
    let mut mock_events: Option<PathBuf> = None;
    let mut platform_root = env::var_os("AR_PLATFORM_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\ar-platform"));

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--cli" => {}
            "--dry-run" => dry_run = true,
            "--profile" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--profile` requires a path"))?;
                profile = Some(PathBuf::from(val));
            }
            "--tree" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--tree` requires a path"))?;
                tree = Some(PathBuf::from(val));
            }
            "--hwnd" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--hwnd` requires a value"))?;
                hwnd = Some(val);
            }
            "--max-cycles" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--max-cycles` requires an integer"))?;
                max_cycles = val.parse::<usize>().map_err(|e| {
                    RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid `--max-cycles` `{val}`: {e}"))
                })?;
            }
            "--seed" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--seed` requires an integer"))?;
                seed = val.parse::<u64>().map_err(|e| {
                    RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid `--seed` `{val}`: {e}"))
                })?;
            }
            "--mock-events" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--mock-events` requires a JSON path"))?;
                mock_events = Some(PathBuf::from(val));
            }
            "--platform-root" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--platform-root` requires a path"))?;
                platform_root = PathBuf::from(val);
            }
            other => {
                return Err(RunError::circuit_break(
                    PosixErrno::Einval,
                    0,
                    format!("unknown argument for `bt`: `{other}`"),
                ));
            }
        }
    }

    let profile = profile.ok_or_else(|| {
        RunError::circuit_break(PosixErrno::Einval, 0, "`bt` requires `--profile <PATH>`")
    })?;
    let tree = tree.ok_or_else(|| {
        RunError::circuit_break(PosixErrno::Einval, 0, "`bt` requires `--tree <PATH>`")
    })?;

    Ok(CliCommand::Bt(BtConfig {
        profile,
        tree,
        hwnd,
        dry_run,
        max_cycles,
        seed,
        mock_events,
        platform_root,
    }))
}

fn parse_args<I>(args: I) -> Result<CliCommand, RunError>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1).peekable();
    if iter.peek().is_some_and(|a| a == "bt") {
        iter.next();
        return parse_bt_args(iter);
    }
    let mut hwnd: Option<String> = None;
    let mut file: Option<PathBuf> = None;
    let mut rel_rect: Option<String> = None;
    let mut rel_point: Option<String> = None;
    let mut expect_change = false;
    let mut max_retries: u8 = 0;
    let mut dry_run = false;
    let mut seed: Option<u64> = None;
    let mut contract = false;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--cli" => {}
            "--contract" => contract = true,
            "--expect-change" => expect_change = true,
            "--dry-run" => dry_run = true,
            "--hwnd" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--hwnd` requires a value"))?;
                hwnd = Some(val);
            }
            "--file" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--file` requires a path"))?;
                file = Some(PathBuf::from(val));
            }
            "--rel-rect" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--rel-rect` requires x,y,w,h"))?;
                rel_rect = Some(val);
            }
            "--rel-point" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--rel-point` requires x,y"))?;
                rel_point = Some(val);
            }
            "--max-retries" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--max-retries` requires 0..=3"))?;
                let parsed = val.parse::<u8>().map_err(|e| {
                    RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid `--max-retries` `{val}`: {e}"))
                })?;
                if parsed > MAX_RETRIES_CAP {
                    return Err(RunError::circuit_break(
                        PosixErrno::Einval,
                        0,
                        format!("`--max-retries` {parsed} exceeds cap {MAX_RETRIES_CAP}"),
                    ));
                }
                max_retries = parsed;
            }
            "--seed" => {
                let val = iter
                    .next()
                    .ok_or_else(|| RunError::circuit_break(PosixErrno::Einval, 0, "`--seed` requires an integer"))?;
                let parsed = val.parse::<u64>().map_err(|e| {
                    RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid `--seed` `{val}`: {e}"))
                })?;
                seed = Some(parsed);
            }
            other => {
                return Err(RunError::circuit_break(
                    PosixErrno::Einval,
                    0,
                    format!("unknown argument: `{other}`"),
                ));
            }
        }
    }

    if contract {
        return Ok(CliCommand::Contract);
    }

    let hwnd = hwnd.ok_or_else(|| {
        RunError::circuit_break(PosixErrno::Einval, 0, "missing required flag: `--hwnd <id>`")
    })?;
    if expect_change && rel_rect.is_none() && rel_point.is_none() {
        return Err(RunError::circuit_break(
            PosixErrno::Einval,
            0,
            "`--expect-change` requires `--rel-rect` or `--rel-point`",
        ));
    }

    Ok(CliCommand::Run(RunConfig {
        hwnd,
        file,
        rel_rect,
        rel_point,
        expect_change,
        max_retries,
        dry_run,
        seed,
    }))
}

trait LoopDriver {
    fn check_driver_ready(&self) -> Result<(), RunError>;
    fn probe(
        &self,
        hwnd: &str,
        rel_point: Option<&str>,
        rel_rect: Option<&str>,
    ) -> Result<ProbeSnapshot, RunError>;
    fn humanize(&self, raw_json: &str, seed: Option<u64>) -> Result<String, RunError>;
    fn lint(&self, raw_json: &str) -> Result<String, RunError>;
    fn execute(&mut self, hwnd: &str, seq_json: &str, dry_run: bool) -> Result<String, RunError>;
}

struct SubprocessLoopDriver {
    bin_dir: PathBuf,
    dry_kernel: DryRunRecordingKernel,
}

impl SubprocessLoopDriver {
    fn new() -> Self {
        let bin_dir = env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from(r"D:\ar-platform\bin"));
        Self {
            bin_dir,
            dry_kernel: DryRunRecordingKernel::default(),
        }
    }

    fn tool_path(&self, exe: &str) -> PathBuf {
        self.bin_dir.join(exe)
    }

    fn run_piped(&self, exe: &str, args: &[&str], stdin_data: Option<&str>) -> Result<String, RunError> {
        let path = self.tool_path(exe);
        let mut cmd = Command::new(&path);
        cmd.args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if stdin_data.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }

        let mut child = cmd.spawn().map_err(|e| {
            RunError::circuit_break(
                PosixErrno::Enodev,
                0,
                format!("failed to spawn `{}`: {e}", path.display()),
            )
        })?;

        if let Some(data) = stdin_data {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(data.as_bytes()).map_err(|e| {
                    RunError::circuit_break(
                        PosixErrno::Einval,
                        0,
                        format!("failed to write stdin to `{exe}`: {e}"),
                    )
                })?;
            }
        }

        let output = child.wait_with_output().map_err(|e| {
            RunError::circuit_break(
                PosixErrno::Enodev,
                0,
                format!("failed waiting for `{exe}`: {e}"),
            )
        })?;
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            return Err(RunError::circuit_break(
                PosixErrno::Einval,
                0,
                format!("`{exe}` failed (exit={:?}): {stderr}", output.status.code()),
            ));
        }
        Ok(stdout)
    }
}

impl LoopDriver for SubprocessLoopDriver {
    fn check_driver_ready(&self) -> Result<(), RunError> {
        let _ = self.run_piped("ar-drvctl.exe", &["status", "--strict"], None)?;
        Ok(())
    }

    fn probe(
        &self,
        hwnd: &str,
        rel_point: Option<&str>,
        rel_rect: Option<&str>,
    ) -> Result<ProbeSnapshot, RunError> {
        let mut args = vec!["inspect", "--hwnd", hwnd];
        if let Some(pt) = rel_point {
            args.push("--rel-point");
            args.push(pt);
        }
        if let Some(rect) = rel_rect {
            args.push("--rel-rect");
            args.push(rect);
        }
        let raw = self.run_piped("ar-probe.exe", &args, None)?;
        let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
            RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid ar-probe JSON: {e}"))
        })?;
        let is_foreground = val
            .get("window")
            .and_then(|w| w.get("is_foreground"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        let region_sha256 = val
            .get("region")
            .and_then(|r| r.get("sha256"))
            .and_then(|s| s.as_str())
            .map(str::to_string);
        let point_hex_color = val
            .get("point")
            .and_then(|p| p.get("hex_color"))
            .and_then(|s| s.as_str())
            .map(str::to_string);

        Ok(ProbeSnapshot {
            is_foreground,
            region_sha256,
            point_hex_color,
        })
    }

    fn humanize(&self, raw_json: &str, seed: Option<u64>) -> Result<String, RunError> {
        if let Some(s) = seed {
            let s_str = s.to_string();
            self.run_piped("ar-humanizer.exe", &["--seed", &s_str], Some(raw_json))
        } else {
            self.run_piped("ar-humanizer.exe", &[], Some(raw_json))
        }
    }

    fn lint(&self, raw_json: &str) -> Result<String, RunError> {
        let lint_out = self.run_piped("ar-lint.exe", &[], Some(raw_json))?;
        let val: serde_json::Value = serde_json::from_str(&lint_out).map_err(|e| {
            RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid ar-lint JSON: {e}"))
        })?;
        let seq = val.get("sequence").ok_or_else(|| {
            RunError::circuit_break(PosixErrno::Einval, 0, "ar-lint output missing `sequence`")
        })?;
        serde_json::to_string(seq).map_err(|e| {
            RunError::circuit_break(PosixErrno::Einval, 0, format!("sequence re-encode error: {e}"))
        })
    }

    fn execute(&mut self, hwnd: &str, seq_json: &str, dry_run: bool) -> Result<String, RunError> {
        if dry_run {
            let seq: ActionSequenceV1 = serde_json::from_str(seq_json).map_err(|e| {
                RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid sequence JSON: {e}"))
            })?;
            let resp = self.dry_kernel.arm_sequence(&seq);
            if !resp.ok {
                return Err(RunError::circuit_break(
                    resp.errno,
                    0,
                    resp.hint.unwrap_or_else(|| "dry-run arm_sequence failed".to_string()),
                ));
            }
            return Ok(resp.state);
        }
        let raw = self.run_piped("ar-sh.exe", &["arm", "--hwnd", hwnd], Some(seq_json))?;
        let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
            RunError::circuit_break(PosixErrno::Einval, 0, format!("invalid ar-sh JSON: {e}"))
        })?;
        let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let state = val
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("S9")
            .to_string();
        if !ok {
            let hint = val
                .get("hint")
                .and_then(|v| v.as_str())
                .unwrap_or("ar-sh arm failed");
            return Err(RunError::circuit_break(PosixErrno::Enodev, 0, hint));
        }
        Ok(state)
    }
}

fn snapshot_changed(pre: &ProbeSnapshot, post: &ProbeSnapshot) -> bool {
    let hash_changed = match (&pre.region_sha256, &post.region_sha256) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    };
    let color_changed = match (&pre.point_hex_color, &post.point_hex_color) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    };
    hash_changed || color_changed
}

fn execute_closed_loop(
    cfg: &RunConfig,
    raw_seq: &str,
    driver: &mut dyn LoopDriver,
) -> Result<RunSuccessOutput, RunError> {
    if cfg.max_retries > MAX_RETRIES_CAP {
        return Err(RunError::circuit_break(
            PosixErrno::Einval,
            0,
            format!("max_retries {} exceeds cap {MAX_RETRIES_CAP}", cfg.max_retries),
        ));
    }

    if !cfg.dry_run {
        driver.check_driver_ready()?;
    }

    let humanized = driver.humanize(raw_seq, cfg.seed)?;
    let linted = driver.lint(&humanized)?;

    let total_allowed = cfg.max_retries + 1;
    for attempt in 1..=total_allowed {
        let pre = driver.probe(
            &cfg.hwnd,
            cfg.rel_point.as_deref(),
            cfg.rel_rect.as_deref(),
        )?;
        if !pre.is_foreground {
            return Err(RunError::circuit_break(
                PosixErrno::Efocus,
                attempt - 1,
                format!(
                    "S9 circuit breaker: target HWND {} lost foreground focus before attempt {}",
                    cfg.hwnd, attempt
                ),
            ));
        }

        let state = driver.execute(&cfg.hwnd, &linted, cfg.dry_run)?;

        let post = driver.probe(
            &cfg.hwnd,
            cfg.rel_point.as_deref(),
            cfg.rel_rect.as_deref(),
        )?;
        if !post.is_foreground {
            return Err(RunError::circuit_break(
                PosixErrno::Efocus,
                attempt,
                format!(
                    "S9 circuit breaker: target HWND {} lost foreground focus after attempt {}",
                    cfg.hwnd, attempt
                ),
            ));
        }

        let changed = snapshot_changed(&pre, &post);
        if !cfg.expect_change || changed {
            return Ok(RunSuccessOutput {
                schema_version: SCHEMA_VERSION.to_string(),
                ok: true,
                command: "run".to_string(),
                state,
                dry_run: cfg.dry_run,
                hwnd: cfg.hwnd.clone(),
                attempts: attempt,
                pre_sha256: pre.region_sha256,
                post_sha256: post.region_sha256,
                changed,
            });
        }

        if attempt == total_allowed {
            return Err(RunError::circuit_break(
                PosixErrno::Einval,
                attempt,
                format!(
                    "S9 circuit breaker: target region/color unchanged after {attempt} attempt(s)"
                ),
            ));
        }
    }

    Err(RunError::circuit_break(
        PosixErrno::Einval,
        total_allowed,
        "S9 circuit breaker: unexpected loop termination",
    ))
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

fn build_contract_output() -> Result<RunContractOutput, RunError> {
    let schema: serde_json::Value = serde_json::from_str(CONTRACT_SCHEMA_JSON).map_err(|e| {
        RunError::circuit_break(PosixErrno::Einval, 0, format!("contract JSON invalid: {e}"))
    })?;
    Ok(RunContractOutput {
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

fn resolve_diagnostics_dir() -> PathBuf {
    env::var_os("AR_PLATFORM_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\ar-platform"))
        .join("state")
        .join("diagnostics")
}

fn save_diagnostic_png_with_rotation(
    diag_dir: &Path,
    width: u32,
    height: u32,
    rgba: &[u8],
    timestamp_ms: u128,
    max_files: usize,
) -> Result<PathBuf, RunError> {
    fs::create_dir_all(diag_dir).map_err(|e| {
        RunError::circuit_break(
            PosixErrno::Einval,
            0,
            format!("failed to create diagnostics dir `{}`: {e}", diag_dir.display()),
        )
    })?;
    let filename = format!("err_{timestamp_ms}.png");
    let out_path = diag_dir.join(filename);
    let file = File::create(&out_path).map_err(|e| {
        RunError::circuit_break(
            PosixErrno::Einval,
            0,
            format!("failed to create diagnostic PNG `{}`: {e}", out_path.display()),
        )
    })?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| {
        RunError::circuit_break(PosixErrno::Einval, 0, format!("PNG header error: {e}"))
    })?;
    writer.write_image_data(rgba).map_err(|e| {
        RunError::circuit_break(PosixErrno::Einval, 0, format!("PNG write error: {e}"))
    })?;

    let mut entries: Vec<PathBuf> = fs::read_dir(diag_dir)
        .map_err(|e| {
            RunError::circuit_break(PosixErrno::Einval, 0, format!("read_dir failed: {e}"))
        })?
        .filter_map(|e| e.ok().map(|ent| ent.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("err_") && n.ends_with(".png"))
        })
        .collect();
    entries.sort();
    if entries.len() > max_files {
        let excess = entries.len() - max_files;
        for old in entries.into_iter().take(excess) {
            let _ = fs::remove_file(old);
        }
    }
    Ok(out_path)
}

fn save_on_error_frame() {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    // 16x16 diagnostic marker PNG when invoked without live raw framebuffer
    let rgba = vec![0x99u8; 16 * 16 * 4];
    let _ = save_diagnostic_png_with_rotation(
        &resolve_diagnostics_dir(),
        16,
        16,
        &rgba,
        ts,
        MAX_DIAGNOSTIC_PNGS,
    );
}

fn fail_and_exit(err: RunError) -> ! {
    save_on_error_frame();
    let payload = RunErrorOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: false,
        errno: err.errno,
        state: "S9".to_string(),
        error: err.message,
        attempts: err.attempts,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        eprintln!("{json}");
    }
    process::exit(22);
}

fn main() {
    let cmd = match parse_args(env::args()) {
        Ok(c) => c,
        Err(e) => fail_and_exit(e),
    };

    match cmd {
        CliCommand::Contract => match build_contract_output() {
            Ok(out) => match serde_json::to_string(&out) {
                Ok(json) => println!("{json}"),
                Err(e) => fail_and_exit(RunError::circuit_break(
                    PosixErrno::Einval,
                    0,
                    format!("serialization failed: {e}"),
                )),
            },
            Err(e) => fail_and_exit(e),
        },
        CliCommand::Run(cfg) => {
            let raw_seq = match &cfg.file {
                Some(path) => match fs::read_to_string(path) {
                    Ok(s) => s,
                    Err(e) => fail_and_exit(RunError::circuit_break(
                        PosixErrno::Einval,
                        0,
                        format!("failed to read `{}`: {e}", path.display()),
                    )),
                },
                None => {
                    let mut buf = String::new();
                    if let Err(e) = io::stdin().read_to_string(&mut buf) {
                        fail_and_exit(RunError::circuit_break(
                            PosixErrno::Einval,
                            0,
                            format!("failed to read stdin: {e}"),
                        ));
                    }
                    buf
                }
            };
            let mut driver = SubprocessLoopDriver::new();
            match execute_closed_loop(&cfg, &raw_seq, &mut driver) {
                Ok(out) => match serde_json::to_string(&out) {
                    Ok(json) => println!("{json}"),
                    Err(e) => fail_and_exit(RunError::circuit_break(
                        PosixErrno::Einval,
                        out.attempts,
                        format!("serialization failed: {e}"),
                    )),
                },
                Err(e) => fail_and_exit(e),
            }
        }
        CliCommand::Bt(bt_cfg) => {
            let events: Vec<SensorEvent> = match &bt_cfg.mock_events {
                Some(path) => {
                    let raw = match fs::read_to_string(path) {
                        Ok(s) => s,
                        Err(e) => fail_and_exit(RunError::circuit_break(
                            PosixErrno::Einval,
                            0,
                            format!("failed to read mock events `{}`: {e}", path.display()),
                        )),
                    };
                    match serde_json::from_str(raw.trim_start_matches('\u{FEFF}')) {
                        Ok(v) => v,
                        Err(e) => fail_and_exit(RunError::circuit_break(
                            PosixErrno::Einval,
                            0,
                            format!("invalid mock events JSON: {e}"),
                        )),
                    }
                }
                None => vec![SensorEvent {
                    is_foreground: true,
                    resolution_changed: false,
                    dpi_changed: false,
                    esc_abort: false,
                    modal_detected: false,
                    rune_detected: false,
                    threat_detected: false,
                    coord_unchanged: false,
                    minimap_x: 500,
                    target_x: None,
                    skill_due: false,
                    quickslot_changed: true,
                    summon_a_expired: false,
                    summon_b_expired: false,
                }],
            };

            match run_bt_session(
                &bt_cfg.platform_root,
                &bt_cfg.profile,
                &bt_cfg.tree,
                bt_cfg.hwnd.as_deref(),
                &events,
                bt_cfg.max_cycles,
                bt_cfg.seed,
                bt_cfg.dry_run,
            ) {
                Ok(report) => {
                    if let Ok(json) = serde_json::to_string(&report) {
                        println!("{json}");
                    }
                    if report.exit_code != 0 {
                        save_on_error_frame();
                        process::exit(report.exit_code);
                    }
                }
                Err(msg) => fail_and_exit(RunError::circuit_break(PosixErrno::Einval, 0, msg)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct RefCellMockDriver {
        probes: std::cell::RefCell<VecDeque<ProbeSnapshot>>,
        executions: u8,
        dry_kernel: DryRunRecordingKernel,
    }

    impl RefCellMockDriver {
        fn new(probes: Vec<ProbeSnapshot>) -> Self {
            Self {
                probes: std::cell::RefCell::new(probes.into()),
                executions: 0,
                dry_kernel: DryRunRecordingKernel::default(),
            }
        }
    }

    impl LoopDriver for RefCellMockDriver {
        fn check_driver_ready(&self) -> Result<(), RunError> {
            Ok(())
        }
        fn probe(
            &self,
            _hwnd: &str,
            _rel_point: Option<&str>,
            _rel_rect: Option<&str>,
        ) -> Result<ProbeSnapshot, RunError> {
            Ok(self.probes.borrow_mut().pop_front().unwrap())
        }
        fn humanize(&self, raw_json: &str, _seed: Option<u64>) -> Result<String, RunError> {
            Ok(raw_json.to_string())
        }
        fn lint(&self, raw_json: &str) -> Result<String, RunError> {
            Ok(raw_json.to_string())
        }
        fn execute(&mut self, _hwnd: &str, seq_json: &str, dry_run: bool) -> Result<String, RunError> {
            self.executions += 1;
            if dry_run {
                let seq: ActionSequenceV1 = serde_json::from_str(seq_json).unwrap();
                let resp = self.dry_kernel.arm_sequence(&seq);
                return Ok(resp.state);
            }
            Ok("S7".to_string())
        }
    }

    fn sample_seq_json() -> &'static str {
        r#"{"schema_version":"ar-posix.v1","id":"run-1","name":"Run","ops":[{"op":"wait_ms","ms":50}]}"#
    }

    fn base_cfg(expect_change: bool, max_retries: u8) -> RunConfig {
        RunConfig {
            hwnd: "0x1234".to_string(),
            file: None,
            rel_rect: Some("0,0,100,100".to_string()),
            rel_point: None,
            expect_change,
            max_retries,
            dry_run: true,
            seed: Some(1),
        }
    }

    #[test]
    fn aborts_immediately_into_s9_when_not_foreground() {
        let mut drv = RefCellMockDriver::new(vec![ProbeSnapshot {
            is_foreground: false,
            region_sha256: Some("a".repeat(64)),
            point_hex_color: None,
        }]);
        let err = execute_closed_loop(&base_cfg(false, 0), sample_seq_json(), &mut drv).unwrap_err();
        assert_eq!(err.errno, PosixErrno::Efocus);
        assert_eq!(err.attempts, 0);
        assert_eq!(drv.executions, 0);
    }

    #[test]
    fn expect_change_retries_up_to_max_and_locks_s9_on_no_change() {
        let same = ProbeSnapshot {
            is_foreground: true,
            region_sha256: Some("a".repeat(64)),
            point_hex_color: None,
        };
        let mut drv = RefCellMockDriver::new(vec![same.clone(); 8]);
        let err = execute_closed_loop(&base_cfg(true, 3), sample_seq_json(), &mut drv).unwrap_err();
        assert_eq!(err.errno, PosixErrno::Einval);
        assert_eq!(err.attempts, 4);
        assert_eq!(drv.executions, 4);
    }

    #[test]
    fn expect_change_succeeds_when_hash_changes_on_retry() {
        let a = ProbeSnapshot {
            is_foreground: true,
            region_sha256: Some("a".repeat(64)),
            point_hex_color: None,
        };
        let b = ProbeSnapshot {
            is_foreground: true,
            region_sha256: Some("b".repeat(64)),
            point_hex_color: None,
        };
        let mut drv = RefCellMockDriver::new(vec![a.clone(), a.clone(), a, b]);
        let res = execute_closed_loop(&base_cfg(true, 3), sample_seq_json(), &mut drv).unwrap();
        assert!(res.ok);
        assert_eq!(res.attempts, 2);
        assert!(res.changed);
        assert_eq!(res.state, "S7");
        assert_eq!(drv.dry_kernel.recorded_sequences().len(), 2);
    }

    #[test]
    fn rejects_max_retries_over_3_and_verifies_contract() {
        assert!(parse_args([
            "ar-run".into(),
            "--hwnd".into(),
            "0x1234".into(),
            "--max-retries".into(),
            "4".into()
        ])
        .is_err());

        let contract = build_contract_output().unwrap();
        assert_eq!(contract.schema_version, "ar-posix.v1");
        assert_eq!(contract.tool, "ar-run");
        assert_eq!(contract.schema_sha256.len(), 64);
    }

    #[test]
    fn save_on_error_writes_png_and_rotates_to_20_files() {
        let diag_dir = std::env::temp_dir().join(format!("ar-run-diag-{}", std::process::id()));
        let _ = fs::remove_dir_all(&diag_dir);
        let rgba = vec![0x42u8; 4 * 4 * 4];
        for i in 1..=25u128 {
            let ts = 1_700_000_000_000u128 + i;
            save_diagnostic_png_with_rotation(&diag_dir, 4, 4, &rgba, ts, MAX_DIAGNOSTIC_PNGS)
                .unwrap();
        }
        let mut files: Vec<String> = fs::read_dir(&diag_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        files.sort();
        assert_eq!(files.len(), 20);
        assert_eq!(files.first().unwrap(), "err_1700000000006.png");
        assert_eq!(files.last().unwrap(), "err_1700000000025.png");
        let _ = fs::remove_dir_all(&diag_dir);
    }
}
