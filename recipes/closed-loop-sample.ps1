[CmdletBinding(PositionalBinding = $false)]
param(
    [string]$Hwnd = "",
    [string]$ProfilePath = "D:\ar-platform\contracts\profiles\local-test-loop.profile.json",
    [string]$FsmPath = "D:\ar-platform\contracts\profiles\local-test-loop.fsm.json",
    [int]$MaxCycles = 10,
    [int]$BaseSeed = 1000,
    [string]$MockEventsJson = "",
    [switch]$DryRun,
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"
. (Join-Path $PlatformRoot "recipes\lib\RecipeCore.ps1")

$result = Invoke-RecipeClosedLoop `
    -PlatformRoot $PlatformRoot `
    -ProfilePath $ProfilePath `
    -FsmPath $FsmPath `
    -Hwnd $Hwnd `
    -MaxCycles $MaxCycles `
    -BaseSeed $BaseSeed `
    -MockEventsJson $MockEventsJson `
    -DryRun:$DryRun

$result | ConvertTo-Json -Depth 6 -Compress
exit ([int]$result.exit_code)
