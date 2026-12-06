[CmdletBinding()]
param(
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"
$guiExe = Join-Path $PlatformRoot "bin\adaptive-runner-v4.exe"
if (-not (Test-Path $guiExe)) {
    throw "Missing GUI binary: $guiExe"
}

Start-Process -FilePath $guiExe -WorkingDirectory $PlatformRoot -Verb RunAs
