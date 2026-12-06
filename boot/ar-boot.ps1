[CmdletBinding()]
param(
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"

$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
$isAdmin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Start-Process -FilePath "powershell.exe" -Verb RunAs -ArgumentList @(
        "-NoProfile",
        "-ExecutionPolicy", "Bypass",
        "-File", "`"$PSCommandPath`"",
        "-PlatformRoot", "`"$PlatformRoot`""
    )
    exit 0
}

$catalogScript = Join-Path $PlatformRoot "SDK\catalog.ps1"
if (-not (Test-Path $catalogScript)) {
    throw "Catalog script missing: $catalogScript"
}

$catalogJson = & $catalogScript --json -PlatformRoot $PlatformRoot
if ($LASTEXITCODE -ne 0) {
    throw "Pre-boot integrity verification failed (catalog.ps1 exited $LASTEXITCODE)."
}

$catalog = $catalogJson | ConvertFrom-Json
if (-not $catalog.all_ok) {
    throw "Fail-Closed: one or more AR-Platform binaries failed SHA-256 verification."
}

$guiExe = Join-Path $PlatformRoot "bin\adaptive-runner-v4.exe"
if (-not (Test-Path $guiExe)) {
    throw "Missing GUI binary: $guiExe"
}

$env:AR_PLATFORM_HOME = $PlatformRoot
Start-Process -FilePath $guiExe -WorkingDirectory $PlatformRoot
