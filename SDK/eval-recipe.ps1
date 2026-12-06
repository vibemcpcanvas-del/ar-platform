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

. (Join-Path $PlatformRoot "recipes\lib\RecipeCore.ps1")

$arLint = Join-Path $PlatformRoot "bin\ar-lint.exe"
$arProbe = Join-Path $PlatformRoot "bin\ar-probe.exe"
$profilePath = Join-Path $PlatformRoot "contracts\profiles\$Name.profile.json"
$fsmPath = Join-Path $PlatformRoot "contracts\profiles\$Name.fsm.json"
$seqDir = Join-Path $PlatformRoot "state\sequences\$Name"
$fixtureDir = Join-Path $PlatformRoot "fixtures\$Name"
$casesPath = Join-Path $fixtureDir "cases.json"

foreach ($req in @($arLint, $arProbe, $profilePath, $fsmPath, $seqDir, $casesPath)) {
    if (-not (Test-Path $req)) {
        throw "Missing required asset for recipe '$Name': $req"
    }
}

# 1. Schema & static ar-lint gate
$profile = Get-Content -Path $profilePath -Raw -Encoding UTF8 | ConvertFrom-Json
$fsm = Get-Content -Path $fsmPath -Raw -Encoding UTF8 | ConvertFrom-Json
Test-SensorProfileContract -Profile $profile
Test-RecipeFsmContract -Fsm $fsm

$seqFiles = @(Get-ChildItem -Path $seqDir -Filter "*.json" | Sort-Object Name)
$lintPassed = 0
foreach ($sf in $seqFiles) {
    $res = Invoke-RecipeNative -Exe $arLint -Arguments @("--file", $sf.FullName)
    if ($res.ExitCode -eq 0) { $lintPassed++ }
}
$schemaLintOk = ($seqFiles.Count -gt 0) -and ($lintPassed -eq $seqFiles.Count)

# 2. Offline PNG fixture probe-frame gate
$casesDoc = Get-Content -Path $casesPath -Raw -Encoding UTF8 | ConvertFrom-Json
$posTotal = 0
$posHits = 0
$negTotal = 0
$negFalsePos = 0
$probeExecOk = $true

foreach ($case in $casesDoc.cases) {
    $imgPath = Join-Path $fixtureDir $case.image
    if (-not (Test-Path $imgPath)) {
        $probeExecOk = $false
        continue
    }
    $probeArgs = @("probe-frame", "--image", $imgPath, "--rel-rect", $case.rel_rect)
    if ($null -ne $case.PSObject.Properties["expected_hex"] -and -not [string]::IsNullOrWhiteSpace($case.expected_hex)) {
        $probeArgs += @("--expected-hex", $case.expected_hex)
    }
    if ($null -ne $case.PSObject.Properties["expected_sha256"] -and -not [string]::IsNullOrWhiteSpace($case.expected_sha256)) {
        $probeArgs += @("--expected-sha256", $case.expected_sha256)
    }
    $pRes = Invoke-RecipeNative -Exe $arProbe -Arguments $probeArgs
    if ($pRes.ExitCode -ne 0) {
        $probeExecOk = $false
        continue
    }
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

# 3. Dry-run closed-loop execution gate
$mockStream = @(
    @{ is_foreground = $true; minimap_x = 180 },
    @{ is_foreground = $true; minimap_x = 500 },
    @{ is_foreground = $true; minimap_x = 820 },
    @{ is_foreground = $true; minimap_x = 450 }
) | ConvertTo-Json -Compress

$loopRes = Invoke-RecipeClosedLoop `
    -PlatformRoot $PlatformRoot `
    -ProfilePath $profilePath `
    -FsmPath $fsmPath `
    -MaxCycles 4 `
    -BaseSeed 4000 `
    -MockEventsJson $mockStream `
    -DryRun

$dryRunOk = ($loopRes.ok -eq $true) -and ($loopRes.exit_code -eq 0) -and ($loopRes.min_dwell_ms -ge 35)

$executionStatus = if ($probeExecOk -and ($null -ne $loopRes)) { "PASS" } else { "FAIL" }
$goalStatus = if ($schemaLintOk -and $fixtureOk -and $dryRunOk) { "PASS" } else { "FAIL" }

$report = [ordered]@{
    schema_version   = "ar-eval-recipe.v1"
    recipe           = $Name
    execution_status = $executionStatus
    goal_status      = $goalStatus
    schema_lint      = [ordered]@{
        passed = $lintPassed
        total  = $seqFiles.Count
        ok     = $schemaLintOk
    }
    probe_fixtures   = [ordered]@{
        positive_total = $posTotal
        positive_hits  = $posHits
        negative_total = $negTotal
        false_positives = $negFalsePos
        hit_rate       = $hitRate
        false_positive = $falsePositive
        ok             = $fixtureOk
    }
    dry_run_loop     = [ordered]@{
        cycles_executed = $loopRes.cycles_executed
        min_dwell_ms    = $loopRes.min_dwell_ms
        state           = $loopRes.state
        ok              = $dryRunOk
    }
}

if ($emitJson) {
    $report | ConvertTo-Json -Depth 5 -Compress
} else {
    $report | ConvertTo-Json -Depth 5
}

if ($executionStatus -ne "PASS" -or $goalStatus -ne "PASS") { exit 1 }
