[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory = $true)]
    [string]$Name,

    [Parameter(Mandatory = $true)]
    [string]$Rect,

    [string]$TitleContains = "",
    [string]$Hwnd = "",

    [ValidateSet("minimap", "modal", "rune", "quickslot", "watchdog")]
    [string]$Role = "watchdog",

    [int]$DebounceTicks = 1,
    [string]$PlatformRoot = "D:\ar-platform"
)

$ErrorActionPreference = "Stop"

$arProbe = Join-Path $PlatformRoot "bin\ar-probe.exe"
if (-not (Test-Path $arProbe)) {
    throw "Missing binary: $arProbe"
}

$parts = $Rect.Split(",") | ForEach-Object { [int]$_.Trim() }
if ($parts.Count -ne 4) {
    throw "Rect must be formatted as 'x,y,w,h', got '$Rect'"
}
$rx, $ry, $rw, $rh = $parts[0], $parts[1], $parts[2], $parts[3]
if ($rx -lt 0 -or $ry -lt 0 -or $rw -le 0 -or $rh -le 0 -or ($rx + $rw) -gt 1000 -or ($ry + $rh) -gt 1000) {
    throw "Rect '$Rect' exceeds 0..=1000 normalized bounds"
}

$centerX = [int]($rx + ($rw / 2))
$centerY = [int]($ry + ($rh / 2))
$relPoint = "$centerX,$centerY"

if ([string]::IsNullOrWhiteSpace($Hwnd)) {
    if ([string]::IsNullOrWhiteSpace($TitleContains)) {
        throw "Either -Hwnd or -TitleContains is required"
    }
    $winJson = (& $arProbe windows --title-contains $TitleContains | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) {
        throw "ar-probe windows failed (exit=$LASTEXITCODE)"
    }
    $winObj = $winJson | ConvertFrom-Json
    if (@($winObj.windows).Count -lt 1) {
        throw "No visible window found matching title '$TitleContains'"
    }
    $Hwnd = $winObj.windows[0].hwnd
}

$inspectRaw = (& $arProbe inspect --hwnd $Hwnd --rel-rect $Rect --rel-point $relPoint | Out-String).Trim()
if ($LASTEXITCODE -ne 0) {
    throw "ar-probe inspect failed for HWND $Hwnd (exit=$LASTEXITCODE)"
}
$inspect = $inspectRaw | ConvertFrom-Json

$snippet = [ordered]@{
    id              = $Name
    rect            = [ordered]@{
        left   = $rx
        top    = $ry
        right  = ($rx + $rw)
        bottom = ($ry + $rh)
    }
    role            = $Role
    debounce_ticks  = $DebounceTicks
    expected_hex    = $inspect.point.hex_color
    baseline_sha256 = $inspect.region.sha256
    client_rect     = $inspect.region.client_rect
}

$snippet | ConvertTo-Json -Depth 5
