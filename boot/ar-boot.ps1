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

$catalogJson = (& $catalogScript --json -PlatformRoot $PlatformRoot | Out-String).Trim()
if ([string]::IsNullOrWhiteSpace($catalogJson)) {
    throw "Pre-boot integrity verification failed: catalog.ps1 produced empty output."
}

try {
    $catalog = $catalogJson | ConvertFrom-Json
}
catch {
    throw "Pre-boot integrity verification failed: invalid catalog JSON ($($_.Exception.Message))."
}

if ($catalog.all_ok -ne $true) {
    $failed = @($catalog.tools | Where-Object { $_.integrity -ne "PASS" } | ForEach-Object {
        "$($_.name) ($($_.binary)): $($_.integrity) [expected=$($_.expected_sha256), actual=$($_.actual_sha256)]"
    })
    $detail = if ($failed.Count -gt 0) { $failed -join "; " } else { "all_ok=$($catalog.all_ok)" }
    throw "Fail-Closed: pre-boot SHA-256 verification failed -> $detail"
}

$guiExe = Join-Path $PlatformRoot "bin\adaptive-runner-v4.exe"
if (-not (Test-Path $guiExe)) {
    throw "Missing GUI binary: $guiExe"
}

$env:AR_PLATFORM_HOME = $PlatformRoot
Start-Process -FilePath $guiExe -WorkingDirectory $PlatformRoot
