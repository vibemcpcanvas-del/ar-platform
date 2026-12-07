[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory = $true)]
    [string]$Name,

    [string]$PlatformRoot = "D:\ar-platform",
    [switch]$Json,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$ExtraArgs
)

$ErrorActionPreference = "Stop"
$emitJson = $Json.IsPresent -or ($ExtraArgs -contains "--json")

$arLint = Join-Path $PlatformRoot "bin\ar-lint.exe"
$arProbe = Join-Path $PlatformRoot "bin\ar-probe.exe"
$arRun = Join-Path $PlatformRoot "bin\ar-run.exe"

$targetRoot = Join-Path $PlatformRoot "targets\$Name"
if (Test-Path (Join-Path $targetRoot "profiles\$Name.profile.json")) {
    $profilePath = Join-Path $targetRoot "profiles\$Name.profile.json"
    $fsmPath = $null
    $btPath = Join-Path $targetRoot "trees\$Name.bt.json"
    $seqDir = Join-Path $targetRoot "sequences"
    $fixtureDir = Join-Path $targetRoot "fixtures"
} else {
    $profilePath = Join-Path $PlatformRoot "contracts\profiles\$Name.profile.json"
    $fsmPath = Join-Path $PlatformRoot "contracts\profiles\$Name.fsm.json"
    $btPath = Join-Path $PlatformRoot "contracts\profiles\$Name.bt.json"
    $seqDir = Join-Path $PlatformRoot "state\sequences\$Name"
    $fixtureDir = Join-Path $PlatformRoot "fixtures\$Name"
}
$casesPath = Join-Path $fixtureDir "cases.json"

$required = @($arLint, $arProbe, $arRun, $profilePath, $btPath, $seqDir, $casesPath)
if ($null -ne $fsmPath) { $required += $fsmPath }
foreach ($req in $required) {
    if (-not (Test-Path $req)) {
        throw "Missing required asset for recipe '$Name': $req"
    }
}

function Invoke-EvalNative {
    param([string]$Exe, [string[]]$Arguments)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = ($Arguments | ForEach-Object {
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
    return [pscustomobject]@{ ExitCode = $p.ExitCode; Stdout = $stdout; Stderr = $stderr }
}

# 1. Schema & static ar-lint gate
$profile = Get-Content -Path $profilePath -Raw -Encoding UTF8 | ConvertFrom-Json
$bt = Get-Content -Path $btPath -Raw -Encoding UTF8 | ConvertFrom-Json
$fsmOk = $true
if ($null -ne $fsmPath) {
    $fsm = Get-Content -Path $fsmPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $fsmOk = ($fsm.schema_version -eq "ar-recipe-fsm.v1")
}
$schemaOk = ($profile.schema_version -eq "ar-sensor-profile.v1") -and
            $fsmOk -and
            ($bt.schema_version -eq "ar-recipe-bt.v1")

$seqFiles = @(Get-ChildItem -Path $seqDir -Filter "*.json" | Sort-Object Name)
$lintPassed = 0
foreach ($sf in $seqFiles) {
    $res = Invoke-EvalNative -Exe $arLint -Arguments @("--file", $sf.FullName)
    if ($res.ExitCode -eq 0) { $lintPassed++ }
}
$schemaLintOk = $schemaOk -and ($seqFiles.Count -gt 0) -and ($lintPassed -eq $seqFiles.Count)

# 2. Offline PNG fixture probe-frame gate
$casesDoc = Get-Content -Path $casesPath -Raw -Encoding UTF8 | ConvertFrom-Json
$posTotal = 0
$posHits = 0
$negTotal = 0
$negFalsePos = 0
$probeExecOk = $true

foreach ($case in $casesDoc.cases) {
    $imgPath = Join-Path $fixtureDir $case.image
    if (-not (Test-Path $imgPath)) { $probeExecOk = $false; continue }
    $probeArgs = @("probe-frame", "--image", $imgPath, "--rel-rect", $case.rel_rect)
    if ($null -ne $case.PSObject.Properties["expected_hex"] -and -not [string]::IsNullOrWhiteSpace($case.expected_hex)) {
        $probeArgs += @("--expected-hex", $case.expected_hex)
    }
    if ($null -ne $case.PSObject.Properties["expected_sha256"] -and -not [string]::IsNullOrWhiteSpace($case.expected_sha256)) {
        $probeArgs += @("--expected-sha256", $case.expected_sha256)
    }
    $pRes = Invoke-EvalNative -Exe $arProbe -Arguments $probeArgs
    if ($pRes.ExitCode -ne 0) { $probeExecOk = $false; continue }
    $pObj = $pRes.Stdout | ConvertFrom-Json
    if ([bool]$case.expect_hit) {
        $posTotal++
        if ([bool]$pObj.hit) { $posHits++ }
    } else {
        $negTotal++
        if ([bool]$pObj.hit) { $negFalsePos++ }
    }
}

$hitRate = if ($posTotal -gt 0) { [math]::Round(($posHits / $posTotal), 4) } else { 0.0 }
$falsePositive = if ($negTotal -gt 0) { [math]::Round(($negFalsePos / $negTotal), 4) } else { 0.0 }
$fixtureOk = $probeExecOk -and ($posTotal -gt 0) -and ($negTotal -gt 0) -and ($hitRate -eq 1.0) -and ($falsePositive -eq 0.0)

# 3. Resident Rust ar-run bt --dry-run closed-loop gate
$tmpMock = Join-Path $env:TEMP ("ar-eval-mock-" + $PID + ".json")
try {
    $mockStream = @(
        @{ is_foreground = $true; minimap_x = 180 },
        @{ is_foreground = $true; minimap_x = 500; summon_a_expired = $true },
        @{ is_foreground = $true; minimap_x = 820; summon_a_expired = $true },
        @{ is_foreground = $true; minimap_x = 450; summon_b_expired = $true }
    ) | ConvertTo-Json -Compress
    Set-Content -Path $tmpMock -Value $mockStream -Encoding UTF8 -NoNewline

    $btRes = Invoke-EvalNative -Exe $arRun -Arguments @(
        "bt", "--dry-run", "--profile", $profilePath, "--tree", $btPath,
        "--max-cycles", "4", "--seed", "4000", "--mock-events", $tmpMock, "--platform-root", $PlatformRoot
    )
    $loopRes = if (-not [string]::IsNullOrWhiteSpace($btRes.Stdout)) { $btRes.Stdout | ConvertFrom-Json } else { $null }
    $dryRunOk = ($btRes.ExitCode -eq 0) -and ($null -ne $loopRes) -and ($loopRes.ok -eq $true) -and ($loopRes.min_dwell_ms -ge 35)
}
finally {
    if (Test-Path $tmpMock) { Remove-Item -Path $tmpMock -Force -ErrorAction SilentlyContinue }
}

$executionStatus = if ($probeExecOk -and ($null -ne $loopRes)) { "PASS" } else { "FAIL" }
$goalStatus = if ($schemaLintOk -and $fixtureOk -and $dryRunOk) { "PASS" } else { "FAIL" }

$traj = if ($null -ne $loopRes -and $null -ne $loopRes.PSObject.Properties["trajectory_summary"]) {
    $loopRes.trajectory_summary
} else {
    [ordered]@{
        node_activations     = @{}
        preemptions          = 0
        resource_gap_ticks   = 0
        idle_patrol_ticks    = 0
        max_preemption_ticks = 0
    }
}

$gapTicks = [double]($traj.resource_gap_ticks)
$idleTicks = [double]($traj.idle_patrol_ticks)
$preemptLat = [double]($traj.max_preemption_ticks)
$p2Retries = if ($null -ne $loopRes) { [double]($loopRes.p2_retries) } else { 0.0 }

if ($goalStatus -eq "PASS") {
    $rawFitness = 100.0 - (5.0 * $gapTicks) - (1.0 * $idleTicks) - (3.0 * [math]::Max(0.0, $preemptLat - 3.0)) - (5.0 * $p2Retries)
    $fitnessScore = [math]::Round([math]::Max(0.0, [math]::Min(100.0, $rawFitness)), 2)
} else {
    $rawFitness = (50.0 * $hitRate) - (50.0 * $falsePositive)
    $fitnessScore = [math]::Round([math]::Max(0.0, [math]::Min(59.99, $rawFitness)), 2)
}

$bottleneckHint = if (-not $schemaLintOk) {
    "Schema or ar-lint failure; fix sequence ops or schema fields first."
} elseif (-not $fixtureOk) {
    "Held-out PNG fixture regression (hit_rate=$hitRate, false_positive=$falsePositive); recalibrate ROI/thresholds."
} elseif (-not $dryRunOk) {
    "Dry-run BT execution failed or min_dwell_ms < 35ms; check safety guards and dwell timing."
} elseif ($traj.resource_gap_ticks -gt 0) {
    "resource_gap_ticks=$($traj.resource_gap_ticks): expired resource/summon unaddressed; lower Cooldown.cooldown_cycles or raise deploy priority."
} elseif ($traj.max_preemption_ticks -gt 3) {
    "max_preemption_ticks=$($traj.max_preemption_ticks): preemption latency > 3 ticks; move safety guards higher in ReactiveSequence."
} elseif ($traj.idle_patrol_ticks -gt 0 -and $gapTicks -gt 0) {
    "idle_patrol_ticks=$($traj.idle_patrol_ticks): excessive idle patrol while resources expired."
} else {
    "none (optimal within dry-run budget)"
}

$report = [ordered]@{
    schema_version     = "ar-eval-recipe.v1"
    recipe             = $Name
    execution_status   = $executionStatus
    goal_status        = $goalStatus
    fitness_score      = $fitnessScore
    bottleneck_hint    = $bottleneckHint
    schema_lint        = [ordered]@{
        passed = $lintPassed
        total  = $seqFiles.Count
        ok     = $schemaLintOk
    }
    probe_fixtures     = [ordered]@{
        positive_total  = $posTotal
        positive_hits   = $posHits
        negative_total  = $negTotal
        false_positives = $negFalsePos
        hit_rate        = $hitRate
        false_positive  = $falsePositive
        ok              = $fixtureOk
    }
    dry_run_loop       = [ordered]@{
        cycles_executed = $loopRes.cycles_executed
        min_dwell_ms    = $loopRes.min_dwell_ms
        state           = $loopRes.state
        ok              = $dryRunOk
    }
    trajectory_summary = $traj
}

if ($emitJson) {
    $report | ConvertTo-Json -Depth 5 -Compress
} else {
    $report | ConvertTo-Json -Depth 5
}

if ($executionStatus -ne "PASS" -or $goalStatus -ne "PASS") { exit 1 }
