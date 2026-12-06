[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^[a-z][a-z0-9-]{1,63}$')]
    [string]$Name,

    [Parameter(Mandatory = $true)]
    [string]$Summary,

    [string]$WorkspaceRoot = "D:\ar-platform\src",
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"

$projectDir = Join-Path $WorkspaceRoot $Name
if (Test-Path $projectDir) {
    throw "Target project directory already exists: $projectDir"
}

$arPosixPath = Join-Path $WorkspaceRoot "ar-posix"
if (-not (Test-Path (Join-Path $arPosixPath "Cargo.toml"))) {
    throw "Required contract crate not found at: $arPosixPath"
}

New-Item -ItemType Directory -Path (Join-Path $projectDir "src") -Force | Out-Null

$cargoToml = @"
[package]
name = "$Name"
version = "0.1.0"
edition = "2021"
description = "$($Summary.Replace('"', '\"'))"

[dependencies]
ar-posix = { path = "../ar-posix" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
"@
$cargoToml | Set-Content -Path (Join-Path $projectDir "Cargo.toml") -Encoding UTF8

$mainRs = @'
use ar_posix::{ActionSequenceV1, NormalizedRect, PosixOp};
use std::env;
use std::process;

#[derive(Debug, PartialEq, Eq)]
struct CliArgs {
    cli: bool,
    hwnd: u64,
}

fn parse_hwnd(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|e| format!("invalid hex HWND `{raw}`: {e}"))
    } else {
        trimmed
            .parse::<u64>()
            .map_err(|e| format!("invalid decimal HWND `{raw}`: {e}"))
    }
}

fn parse_args<I>(args: I) -> Result<CliArgs, String>
where
    I: IntoIterator<Item = String>,
{
    let mut cli = false;
    let mut hwnd: Option<u64> = None;
    let mut iter = args.into_iter().skip(1);

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--cli" => cli = true,
            "--hwnd" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--hwnd requires a value".to_string())?;
                hwnd = Some(parse_hwnd(&val)?);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    if !cli {
        return Err("missing required flag: --cli".to_string());
    }
    let hwnd = hwnd.ok_or_else(|| "missing required flag: --hwnd <HWND>".to_string())?;
    Ok(CliArgs { cli, hwnd })
}

fn build_sequence(hwnd: u64) -> ActionSequenceV1 {
    ActionSequenceV1 {
        schema_version: "ar-posix.v1".to_string(),
        id: format!("__TOOL_NAME___{hwnd:x}"),
        name: "__TOOL_SUMMARY__".to_string(),
        ops: vec![PosixOp::RelClick {
            rect: NormalizedRect {
                left: 450,
                top: 450,
                right: 550,
                bottom: 550,
            },
            button: "left".to_string(),
        }],
    }
}

fn main() {
    let parsed = match parse_args(env::args()) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("[__TOOL_NAME__] argument error: {err}");
            process::exit(22);
        }
    };

    eprintln!(
        "[__TOOL_NAME__] generating ActionSequenceV1 for HWND 0x{:x}",
        parsed.hwnd
    );

    let sequence = build_sequence(parsed.hwnd);
    if let Err(errno) = sequence.validate() {
        eprintln!("[__TOOL_NAME__] validation failed: {errno:?}");
        process::exit(22);
    }

    match serde_json::to_string(&sequence) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("[__TOOL_NAME__] serialization failed: {err}");
            process::exit(22);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_and_hex_hwnd() {
        let parsed = parse_args([
            "__TOOL_NAME__".to_string(),
            "--cli".to_string(),
            "--hwnd".to_string(),
            "0x1234".to_string(),
        ])
        .unwrap();
        assert_eq!(parsed, CliArgs { cli: true, hwnd: 0x1234 });
    }

    #[test]
    fn sequence_validates_against_ar_posix_v1() {
        let seq = build_sequence(0x1234);
        assert_eq!(seq.schema_version, "ar-posix.v1");
        assert_eq!(seq.validate(), Ok(()));
    }
}
'@
$mainRs = $mainRs.Replace("__TOOL_NAME__", $Name).Replace("__TOOL_SUMMARY__", $Summary.Replace('"', '\"'))
$mainRs | Set-Content -Path (Join-Path $projectDir "src\main.rs") -Encoding UTF8

$deployPs1 = @'
[CmdletBinding()]
param(
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"
$toolName = "__TOOL_NAME__"
$toolSummary = "__TOOL_SUMMARY__"

Push-Location $PSScriptRoot
try {
    $env:RUSTFLAGS = "-D warnings"
    cargo test
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }

    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
}
finally {
    Pop-Location
}

$binDir = Join-Path $PlatformRoot "bin"
$contractsDir = Join-Path $PlatformRoot "contracts"
$manifestsDir = Join-Path $PlatformRoot "manifests"
New-Item -ItemType Directory -Path $binDir, $contractsDir, $manifestsDir -Force | Out-Null

$srcExe = Join-Path $PSScriptRoot "target\release\$toolName.exe"
if (-not (Test-Path $srcExe)) { throw "Built binary not found: $srcExe" }

$dstExe = Join-Path $binDir "$toolName.exe"
$tmpExe = "$dstExe.tmp.$PID"
Copy-Item -Path $srcExe -Destination $tmpExe -Force
Move-Item -Path $tmpExe -Destination $dstExe -Force

$manifestPath = Join-Path $manifestsDir "$toolName.toml"
$manifest = @"
name = "$toolName"
binary = "bin/$toolName.exe"
role = "$toolSummary"
contract = "contracts/ar-posix.v1.schema.json"

[io]
stdin = "none"
stdout = "ActionSequenceV1 JSON (`schema_version = \"ar-posix.v1\"`) when `--cli` is passed"
stderr = "Progress and diagnostic logs only"

[commands.cli]
args = ["--cli", "--hwnd", "<DECIMAL_OR_0xHEX>"]
stdout_schema = "contracts/ar-posix.v1.schema.json"

[errno]
ok = 0
einval = 22
"@
$tmpManifest = "$manifestPath.tmp.$PID"
$manifest | Set-Content -Path $tmpManifest -Encoding UTF8
Move-Item -Path $tmpManifest -Destination $manifestPath -Force

$checksumPath = Join-Path $contractsDir "checksums.sha256"
$entries = [ordered]@{}
if (Test-Path $checksumPath) {
    foreach ($line in Get-Content $checksumPath) {
        if ($line -match '^([0-9a-fA-F]{64})\s+(.+)$') {
            $entries[$matches[2].Trim()] = $matches[1].ToLowerInvariant()
        }
    }
}
$hash = (Get-FileHash -Path $dstExe -Algorithm SHA256).Hash.ToLowerInvariant()
$entries["bin/$toolName.exe"] = $hash

$lines = $entries.GetEnumerator() | ForEach-Object { "$($_.Value)  $($_.Key)" }
$tmpChecksum = "$checksumPath.tmp.$PID"
($lines -join "`n") + "`n" | Set-Content -Path $tmpChecksum -Encoding UTF8 -NoNewline
Move-Item -Path $tmpChecksum -Destination $checksumPath -Force

Write-Output "Deployed $toolName.exe (sha256=$hash) to $PlatformRoot"
'@
$deployPs1 = $deployPs1.Replace("__TOOL_NAME__", $Name).Replace("__TOOL_SUMMARY__", $Summary.Replace('"', '\"'))
$deployPs1 | Set-Content -Path (Join-Path $projectDir "deploy.ps1") -Encoding UTF8

Write-Output "Scaffolded $Name at $projectDir"
