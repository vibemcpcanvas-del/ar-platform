[CmdletBinding()]
param(
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $PlatformRoot)) {
    throw "Platform root not found: $PlatformRoot"
}

$targetProcesses = @(
    "adaptive-runner-v4",
    "ar-sh",
    "ar-probe",
    "ar-vlm-compiler",
    "ar-lint",
    "ar-drvctl",
    "ar-humanizer",
    "ar-run",
    "ar-record"
)

$running = Get-Process -Name $targetProcesses -ErrorAction SilentlyContinue | Select-Object -ExpandProperty ProcessName -Unique
if ($running) {
    $list = ($running | Sort-Object) -join ", "
    throw "Fail-Closed (file-lock guard): running target process(es) detected [$list]. Stop these processes before running sync-origin.ps1 to prevent Windows os error 5 file-lock failures."
}

Push-Location $PlatformRoot
try {
    $dirty = git status --porcelain
    if ($LASTEXITCODE -ne 0) { throw "git status failed" }
    if ($dirty) {
        throw "Fail-Closed: uncommitted local changes detected in $PlatformRoot. Commit or stash before syncing."
    }

    git fetch origin
    if ($LASTEXITCODE -ne 0) { throw "git fetch origin failed" }

    git pull --ff-only origin main
    if ($LASTEXITCODE -ne 0) { throw "git pull --ff-only origin main failed" }
}
finally {
    Pop-Location
}

$srcRoot = Join-Path $PlatformRoot "src"
Push-Location $srcRoot
try {
    $env:RUSTFLAGS = "-D warnings"
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo test --workspace failed" }

    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release --workspace failed" }
}
finally {
    Pop-Location
}

$binDir = Join-Path $PlatformRoot "bin"
$contractsDir = Join-Path $PlatformRoot "contracts"
New-Item -ItemType Directory -Path $binDir, $contractsDir -Force | Out-Null

$releaseDir = Join-Path $srcRoot "target\release"
$binaries = @(
    "adaptive-runner-v4.exe",
    "ar-drvctl.exe",
    "ar-humanizer.exe",
    "ar-lint.exe",
    "ar-probe.exe",
    "ar-record.exe",
    "ar-run.exe",
    "ar-sh.exe",
    "ar-vlm-compiler.exe"
)
$hashes = @()

foreach ($name in $binaries) {
    $srcExe = Join-Path $releaseDir $name
    if (-not (Test-Path $srcExe)) { throw "Built binary missing: $srcExe" }

    $dstExe = Join-Path $binDir $name
    $tmpExe = "$dstExe.tmp.$PID"
    Copy-Item -Path $srcExe -Destination $tmpExe -Force
    Move-Item -Path $tmpExe -Destination $dstExe -Force

    $hash = (Get-FileHash -Path $dstExe -Algorithm SHA256).Hash.ToLowerInvariant()
    $hashes += "$hash  bin/$name"
}

$checksumPath = Join-Path $contractsDir "checksums.sha256"
$tmpChecksum = "$checksumPath.tmp.$PID"
($hashes -join "`n") + "`n" | Set-Content -Path $tmpChecksum -Encoding UTF8 -NoNewline
Move-Item -Path $tmpChecksum -Destination $checksumPath -Force

$catalogJson = (& (Join-Path $PlatformRoot "SDK\catalog.ps1") --json -PlatformRoot $PlatformRoot | Out-String).Trim()
$catalog = $catalogJson | ConvertFrom-Json
if ($catalog.all_ok -ne $true) {
    throw "Fail-Closed: post-sync catalog integrity verification failed."
}

Write-Output "sync-origin completed: all_ok=$($catalog.all_ok), tools=$($catalog.tools.Count)"
