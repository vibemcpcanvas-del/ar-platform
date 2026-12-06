[CmdletBinding()]
param(
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"
$toolName = "ar-probe"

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

$srcExe = Join-Path $PSScriptRoot "..\target\release\$toolName.exe"
if (-not (Test-Path $srcExe)) {
    $srcExe = Join-Path $PSScriptRoot "target\release\$toolName.exe"
}
if (-not (Test-Path $srcExe)) { throw "Built binary not found: $srcExe" }

$dstExe = Join-Path $binDir "$toolName.exe"
$tmpExe = "$dstExe.tmp.$PID"
Copy-Item -Path $srcExe -Destination $tmpExe -Force
Move-Item -Path $tmpExe -Destination $dstExe -Force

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
