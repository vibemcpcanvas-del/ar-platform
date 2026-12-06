[CmdletBinding(PositionalBinding = $false)]
param(
    [string]$Hwnd = "",
    [string]$ProfilePath = "D:\ar-platform\contracts\profiles\local-test-loop.profile.json",
    [string]$TreePath = "D:\ar-platform\contracts\profiles\local-test-loop.bt.json",
    [int]$MaxCycles = 10,
    [int]$BaseSeed = 1000,
    [string]$MockEventsJson = "",
    [switch]$DryRun,
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"
$arRun = Join-Path $PlatformRoot "bin\ar-run.exe"
if (-not (Test-Path $arRun)) { throw "Missing binary: $arRun" }

$argsList = @(
    "bt",
    "--profile", $ProfilePath,
    "--tree", $TreePath,
    "--max-cycles", $MaxCycles.ToString(),
    "--seed", $BaseSeed.ToString(),
    "--platform-root", $PlatformRoot
)
if ($DryRun.IsPresent) { $argsList += "--dry-run" }
if (-not [string]::IsNullOrWhiteSpace($Hwnd)) { $argsList += @("--hwnd", $Hwnd) }

$tmpMock = $null
try {
    if (-not [string]::IsNullOrWhiteSpace($MockEventsJson)) {
        $tmpMock = Join-Path $env:TEMP ("ar-bt-mock-" + [guid]::NewGuid().ToString("N") + ".json")
        Set-Content -Path $tmpMock -Value $MockEventsJson -Encoding UTF8 -NoNewline
        $argsList += @("--mock-events", $tmpMock)
    }

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $arRun
    $psi.Arguments = ($argsList | ForEach-Object {
        if ($_ -match '\s') { '"' + $_ + '"' } else { $_ }
    }) -join ' '
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true

    $p = [System.Diagnostics.Process]::Start($psi)
    $stdout = $p.StandardOutput.ReadToEnd().Trim()
    $stderr = $p.StandardError.ReadToEnd().Trim()
    $p.WaitForExit()

    if (-not [string]::IsNullOrWhiteSpace($stdout)) {
        Write-Output $stdout
    } elseif (-not [string]::IsNullOrWhiteSpace($stderr)) {
        Write-Output $stderr
    }
    exit $p.ExitCode
}
finally {
    if ($tmpMock -and (Test-Path $tmpMock)) {
        Remove-Item -Path $tmpMock -Force -ErrorAction SilentlyContinue
    }
}
