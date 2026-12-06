[CmdletBinding(PositionalBinding = $false)]
param(
    [switch]$Json,
    [string]$PlatformRoot = "D:\ar-platform",
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$ExtraArgs
)

$ErrorActionPreference = "Stop"

$emitJson = $Json.IsPresent -or ($ExtraArgs -contains "--json")
$manifestsDir = Join-Path $PlatformRoot "manifests"
$checksumPath = Join-Path $PlatformRoot "contracts\checksums.sha256"

$expectedHashes = @{}
if (Test-Path $checksumPath) {
    foreach ($line in Get-Content $checksumPath) {
        if ($line -match '^([0-9a-fA-F]{64})\s+(.+)$') {
            $rel = $matches[2].Trim().Replace('\', '/')
            $expectedHashes[$rel] = $matches[1].ToLowerInvariant()
        }
    }
}

function Get-TomlStringValue {
    param([string[]]$Lines, [string]$Key, [string]$Section = "")
    $inSection = ($Section -eq "")
    foreach ($raw in $Lines) {
        $line = $raw.Trim()
        if ($line -eq "" -or $line.StartsWith("#")) { continue }
        if ($line -match '^\[(.+)\]$') {
            $inSection = ($matches[1].Trim() -eq $Section)
            continue
        }
        if ($inSection -and $line -match "^$([regex]::Escape($Key))\s*=\s*""(.*)""$") {
            return $matches[1]
        }
    }
    return ""
}

$tools = @()
$allOk = $true
$manifestFiles = Get-ChildItem -Path $manifestsDir -Filter "*.toml" | Sort-Object Name

foreach ($mf in $manifestFiles) {
    $lines = Get-Content -Path $mf.FullName -Encoding UTF8
    $name = Get-TomlStringValue -Lines $lines -Key "name"
    $binaryRel = (Get-TomlStringValue -Lines $lines -Key "binary").Replace('\', '/')
    $role = Get-TomlStringValue -Lines $lines -Key "role"
    $stdinSpec = Get-TomlStringValue -Lines $lines -Key "stdin" -Section "io"
    $stdoutSpec = Get-TomlStringValue -Lines $lines -Key "stdout" -Section "io"

    $binPath = Join-Path $PlatformRoot ($binaryRel.Replace('/', '\'))
    $expected = if ($expectedHashes.ContainsKey($binaryRel)) { $expectedHashes[$binaryRel] } else { $null }
    $actual = if (Test-Path $binPath) { (Get-FileHash -Path $binPath -Algorithm SHA256).Hash.ToLowerInvariant() } else { $null }

    $integrity = if (-not $actual -or -not $expected) {
        $allOk = $false
        "MISSING"
    } elseif ($actual -eq $expected) {
        "PASS"
    } else {
        $allOk = $false
        "MISMATCH"
    }

    $tools += [ordered]@{
        name = $name
        binary = $binaryRel
        role = $role
        stdin = $stdinSpec
        stdout = $stdoutSpec
        expected_sha256 = $expected
        actual_sha256 = $actual
        integrity = $integrity
    }
}

$catalog = [ordered]@{
    schema_version = "catalog.v1"
    platform_root = $PlatformRoot
    all_ok = $allOk
    tools = $tools
}

if ($emitJson) {
    $catalog | ConvertTo-Json -Depth 5 -Compress
} else {
    Write-Output "=== AR-Platform Asset Catalog ($PlatformRoot) ==="
    foreach ($t in $tools) {
        Write-Output ("[{0}] {1} ({2})" -f $t.integrity, $t.name, $t.binary)
        Write-Output ("  role   : {0}" -f $t.role)
        Write-Output ("  stdin  : {0}" -f $t.stdin)
        Write-Output ("  stdout : {0}" -f $t.stdout)
        Write-Output ("  sha256 : {0}" -f $t.actual_sha256)
    }
    Write-Output ("Overall Integrity: {0}" -f $(if ($allOk) { "PASS" } else { "FAIL" }))
}

if (-not $allOk) { exit 1 }
