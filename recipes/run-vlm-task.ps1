[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Hwnd,

    [Parameter(Mandatory = $true)]
    [string]$Goal,

    [string]$OfflinePlan = "",
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"

$vlmExe = Join-Path $PlatformRoot "bin\ar-vlm-compiler.exe"
$arShExe = Join-Path $PlatformRoot "bin\ar-sh.exe"

if (-not (Test-Path $vlmExe)) { throw "Missing binary: $vlmExe" }
if (-not (Test-Path $arShExe)) { throw "Missing binary: $arShExe" }

$vlmArgs = @("--cli", "--hwnd", $Hwnd, "--goal", $Goal)
if ($OfflinePlan -ne "") {
    $vlmArgs += @("--offline-plan", $OfflinePlan)
}

$sequenceJson = & $vlmExe @vlmArgs
if ($LASTEXITCODE -ne 0) {
    throw "ar-vlm-compiler failed with exit code $LASTEXITCODE"
}

$response = $sequenceJson | & $arShExe arm --hwnd $Hwnd
if ($LASTEXITCODE -ne 0) {
    throw "ar-sh arm failed with exit code $LASTEXITCODE"
}

Write-Output $response
