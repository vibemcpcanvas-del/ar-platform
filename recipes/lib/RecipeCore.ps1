Set-StrictMode -Version Latest

function Invoke-RecipeNative {
    param(
        [Parameter(Mandatory = $true)][string]$Exe,
        [string[]]$Arguments = @(),
        [AllowNull()][string]$StdinText = $null
    )
    $useStdin = $PSBoundParameters.ContainsKey("StdinText") -and ($null -ne $StdinText)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = ($Arguments | ForEach-Object {
        if ($_ -match '\s') { '"' + $_ + '"' } else { $_ }
    }) -join ' '
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = $useStdin
    $psi.CreateNoWindow = $true

    $proc = [System.Diagnostics.Process]::Start($psi)
    if ($useStdin) {
        $proc.StandardInput.Write($StdinText)
        $proc.StandardInput.Close()
    }
    $stdout = $proc.StandardOutput.ReadToEnd().Trim()
    $stderr = $proc.StandardError.ReadToEnd().Trim()
    $proc.WaitForExit()

    return [pscustomobject]@{
        ExitCode = $proc.ExitCode
        Stdout   = $stdout
        Stderr   = $stderr
    }
}

function Assert-ExactProperties {
    param(
        [Parameter(Mandatory = $true)]$Obj,
        [Parameter(Mandatory = $true)][string[]]$Required,
        [Parameter(Mandatory = $true)][string]$Context
    )
    $actual = @($Obj.PSObject.Properties.Name)
    foreach ($req in $Required) {
        if ($actual -notcontains $req) {
            throw "Schema error in ${Context}: missing required property '$req'"
        }
    }
    foreach ($prop in $actual) {
        if ($Required -notcontains $prop) {
            throw "Schema error in ${Context}: unknown property '$prop' (additionalProperties: false)"
        }
    }
}

function Test-SensorProfileContract {
    param([Parameter(Mandatory = $true)]$Profile)

    Assert-ExactProperties -Obj $Profile -Required @(
        "schema_version", "profile_id", "target_window", "dpi_policy", "capture_mode", "rois", "thresholds"
    ) -Context "ar-sensor-profile.v1"

    if ($Profile.schema_version -ne "ar-sensor-profile.v1") {
        throw "Invalid profile schema_version: $($Profile.schema_version)"
    }
    if ([string]::IsNullOrWhiteSpace($Profile.profile_id)) {
        throw "profile_id must be non-empty"
    }
    if ($Profile.dpi_policy -ne "PerMonitorV2") {
        throw "dpi_policy must be PerMonitorV2, got $($Profile.dpi_policy)"
    }
    if ($Profile.capture_mode -ne "bitblt_with_printwindow_fallback") {
        throw "capture_mode must be bitblt_with_printwindow_fallback, got $($Profile.capture_mode)"
    }

    Assert-ExactProperties -Obj $Profile.target_window -Required @(
        "title_contains", "expected_width", "expected_height", "expected_dpi"
    ) -Context "target_window"

    if ([int]$Profile.target_window.expected_width -le 0 -or [int]$Profile.target_window.expected_height -le 0) {
        throw "target_window expected dimensions must be > 0"
    }

    if (@($Profile.rois).Count -lt 1) {
        throw "rois must contain at least 1 ROI"
    }
    foreach ($roi in $Profile.rois) {
        Assert-ExactProperties -Obj $roi -Required @(
            "id", "rect", "role", "debounce_ticks", "expected_hex", "baseline_sha256"
        ) -Context "roi[$($roi.id)]"

        if (@("minimap", "modal", "rune", "quickslot", "watchdog") -notcontains $roi.role) {
            throw "Invalid ROI role '$($roi.role)' in roi '$($roi.id)'"
        }
        Assert-ExactProperties -Obj $roi.rect -Required @("left", "top", "right", "bottom") -Context "roi[$($roi.id)].rect"
        foreach ($axis in @($roi.rect.left, $roi.rect.top, $roi.rect.right, $roi.rect.bottom)) {
            if ([int]$axis -lt 0 -or [int]$axis -gt 1000) {
                throw "ROI '$($roi.id)' coordinate out of 0..=1000 range"
            }
        }
        if ([int]$roi.rect.left -gt [int]$roi.rect.right -or [int]$roi.rect.top -gt [int]$roi.rect.bottom) {
            throw "ROI '$($roi.id)' has inverted rect bounds"
        }
    }

    Assert-ExactProperties -Obj $Profile.thresholds -Required @(
        "max_stuck_cycles", "loop_interval_ms", "max_runtime_minutes"
    ) -Context "thresholds"
}

function Test-RecipeFsmContract {
    param([Parameter(Mandatory = $true)]$Fsm)

    Assert-ExactProperties -Obj $Fsm -Required @(
        "schema_version", "recipe_id", "sequence_dir", "priorities", "edge_case_guards"
    ) -Context "ar-recipe-fsm.v1"

    if ($Fsm.schema_version -ne "ar-recipe-fsm.v1") {
        throw "Invalid FSM schema_version: $($Fsm.schema_version)"
    }
    Assert-ExactProperties -Obj $Fsm.priorities -Required @("P0", "P1", "P2", "P3", "P4") -Context "priorities"

    Assert-ExactProperties -Obj $Fsm.priorities.P0 -Required @(
        "action", "focus_loss_ticks", "resolution_dpi_change_ticks", "modal_debounce_ticks", "max_retries"
    ) -Context "priorities.P0"
    if ($Fsm.priorities.P0.action -ne "halt_s9_hitl" -or [int]$Fsm.priorities.P0.max_retries -ne 0) {
        throw "P0 must enforce halt_s9_hitl with max_retries=0"
    }
    if ([int]$Fsm.priorities.P0.focus_loss_ticks -ne 0 -or [int]$Fsm.priorities.P0.resolution_dpi_change_ticks -ne 0) {
        throw "P0 focus/resolution change ticks must be 0"
    }

    Assert-ExactProperties -Obj $Fsm.priorities.P1 -Required @(
        "action", "preempts", "debounce_ticks", "auto_captcha_solve"
    ) -Context "priorities.P1"
    if ($Fsm.priorities.P1.action -ne "pause_hitl" -or $Fsm.priorities.P1.auto_captcha_solve -ne $false) {
        throw "P1 must enforce pause_hitl with auto_captcha_solve=false"
    }

    Assert-ExactProperties -Obj $Fsm.priorities.P2 -Required @(
        "action", "stuck_cycles_threshold", "max_retries", "sequence_block"
    ) -Context "priorities.P2"
    if ([int]$Fsm.priorities.P2.max_retries -gt 2) {
        throw "P2 max_retries must be <= 2"
    }

    Assert-ExactProperties -Obj $Fsm.priorities.P3 -Required @(
        "action", "interval_sec", "pre_condition_coord_tolerance", "max_post_verify_failures", "sequence_block", "quickslot_roi_id"
    ) -Context "priorities.P3"
    if ([int]$Fsm.priorities.P3.max_post_verify_failures -gt 2) {
        throw "P3 max_post_verify_failures must be <= 2"
    }

    Assert-ExactProperties -Obj $Fsm.priorities.P4 -Required @(
        "action", "move_right_block", "move_left_block", "minimap_roi_id", "left_bound", "right_bound"
    ) -Context "priorities.P4"

    Assert-ExactProperties -Obj $Fsm.edge_case_guards -Required @(
        "p1_preempts_p3", "pre_deploy_coord_guard", "resolution_dpi_watchdog", "asymmetric_debouncing"
    ) -Context "edge_case_guards"
    if (-not ($Fsm.edge_case_guards.p1_preempts_p3 -and $Fsm.edge_case_guards.pre_deploy_coord_guard -and $Fsm.edge_case_guards.resolution_dpi_watchdog -and $Fsm.edge_case_guards.asymmetric_debouncing)) {
        throw "All edge_case_guards must be true"
    }
}

function Invoke-SequencePipe {
    param(
        [Parameter(Mandatory = $true)][string]$PlatformRoot,
        [Parameter(Mandatory = $true)][string]$BlockPath,
        [Parameter(Mandatory = $true)][int]$Seed,
        [string]$Hwnd = "",
        [switch]$DryRun,
        [switch]$ExecuteLiveArRun
    )
    $arHumanizer = Join-Path $PlatformRoot "bin\ar-humanizer.exe"
    $arLint = Join-Path $PlatformRoot "bin\ar-lint.exe"
    $arRun = Join-Path $PlatformRoot "bin\ar-run.exe"

    $rawJson = Get-Content -Path $BlockPath -Raw -Encoding UTF8
    $humRes = Invoke-RecipeNative -Exe $arHumanizer -Arguments @("--seed", $Seed.ToString()) -StdinText $rawJson
    if ($humRes.ExitCode -ne 0) {
        throw "ar-humanizer failed (exit=$($humRes.ExitCode)): $($humRes.Stderr)"
    }

    $lintRes = Invoke-RecipeNative -Exe $arLint -Arguments @() -StdinText $humRes.Stdout
    if ($lintRes.ExitCode -ne 0) {
        throw "ar-lint failed (exit=$($lintRes.ExitCode)): $($lintRes.Stderr)"
    }
    $lintObj = $lintRes.Stdout | ConvertFrom-Json
    $minDwell = [int]::MaxValue
    foreach ($op in $lintObj.sequence.ops) {
        if ($op.op -eq "wait_ms" -and [int]$op.ms -lt $minDwell) {
            $minDwell = [int]$op.ms
        }
    }
    if ($minDwell -eq [int]::MaxValue) { $minDwell = 35 }
    if ($minDwell -lt 35) {
        throw "Fail-Closed: modulated dwell $minDwell ms < 35 ms"
    }

    $lintSeqJson = $lintObj.sequence | ConvertTo-Json -Depth 10 -Compress
    $runState = if ($DryRun.IsPresent) { "DRY_RUN_RECORDED" } else { "SKIPPED" }
    if ($ExecuteLiveArRun.IsPresent -and -not [string]::IsNullOrWhiteSpace($Hwnd)) {
        $runArgs = @("--hwnd", $Hwnd, "--seed", $Seed.ToString())
        if ($DryRun.IsPresent) { $runArgs = @("--dry-run") + $runArgs }
        $runRes = Invoke-RecipeNative -Exe $arRun -Arguments $runArgs -StdinText $lintSeqJson
        if ($runRes.ExitCode -ne 0) {
            throw "ar-run failed (exit=$($runRes.ExitCode)): $($runRes.Stderr)"
        }
        $runObj = $runRes.Stdout | ConvertFrom-Json
        $runState = $runObj.state
    }

    return [pscustomobject]@{
        block        = (Split-Path $BlockPath -Leaf)
        min_dwell_ms = $minDwell
        run_state    = $runState
        ops_count    = @($lintObj.sequence.ops).Count
    }
}

function Invoke-RecipeClosedLoop {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$PlatformRoot,
        [Parameter(Mandatory = $true)][string]$ProfilePath,
        [Parameter(Mandatory = $true)][string]$FsmPath,
        [string]$Hwnd = "",
        [int]$MaxCycles = 10,
        [int]$BaseSeed = 1000,
        [string]$MockEventsJson = "",
        [switch]$DryRun
    )

    $arDrvctl = Join-Path $PlatformRoot "bin\ar-drvctl.exe"
    $arProbe = Join-Path $PlatformRoot "bin\ar-probe.exe"
    $arLint = Join-Path $PlatformRoot "bin\ar-lint.exe"

    foreach ($bin in @($arDrvctl, $arProbe, $arLint)) {
        if (-not (Test-Path $bin)) { throw "Missing required binary: $bin" }
    }

    $profile = Get-Content -Path $ProfilePath -Raw -Encoding UTF8 | ConvertFrom-Json
    $fsm = Get-Content -Path $FsmPath -Raw -Encoding UTF8 | ConvertFrom-Json
    Test-SensorProfileContract -Profile $profile
    Test-RecipeFsmContract -Fsm $fsm

    $seqDir = Join-Path $PlatformRoot $fsm.sequence_dir
    $requiredBlocks = @(
        $fsm.priorities.P2.sequence_block,
        $fsm.priorities.P3.sequence_block,
        $fsm.priorities.P4.move_right_block,
        $fsm.priorities.P4.move_left_block
    ) | Select-Object -Unique

    foreach ($blk in $requiredBlocks) {
        $blkPath = Join-Path $seqDir $blk
        if (-not (Test-Path $blkPath)) { throw "Missing sequence block: $blkPath" }
        $lintCheck = Invoke-RecipeNative -Exe $arLint -Arguments @("--file", $blkPath)
        if ($lintCheck.ExitCode -ne 0) {
            throw "Sequence block '$blk' failed ar-lint pre-flight: $($lintCheck.Stderr)"
        }
    }

    if (-not $DryRun.IsPresent) {
        $drvRes = Invoke-RecipeNative -Exe $arDrvctl -Arguments @("status", "--strict")
        if ($drvRes.ExitCode -ne 0) {
            throw "Fail-Closed: ar-drvctl status --strict blocked live execution (exit=$($drvRes.ExitCode)): $($drvRes.Stderr)"
        }
    }

    $useMockEvents = -not [string]::IsNullOrWhiteSpace($MockEventsJson)
    $mockEvents = @()
    if ($useMockEvents) {
        $parsedMock = $MockEventsJson | ConvertFrom-Json
        $mockEvents = @($parsedMock)
    } elseif (-not [string]::IsNullOrWhiteSpace($Hwnd)) {
        $probeInit = Invoke-RecipeNative -Exe $arProbe -Arguments @("inspect", "--hwnd", $Hwnd)
        if ($probeInit.ExitCode -ne 0) {
            throw "Fail-Closed: initial ar-probe inspect failed: $($probeInit.Stderr)"
        }
        $probeObj = $probeInit.Stdout | ConvertFrom-Json
        $cw = [int]$probeObj.window.client_rect.width
        $ch = [int]$probeObj.window.client_rect.height
        if ($cw -ne [int]$profile.target_window.expected_width -or $ch -ne [int]$profile.target_window.expected_height) {
            throw "Fail-Closed (P0): target window resolution ${cw}x${ch} != expected $($profile.target_window.expected_width)x$($profile.target_window.expected_height)"
        }
    }

    $modalStreak = 0
    $p1Streak = 0
    $stuckStreak = 0
    $p2Retries = 0
    $p3Failures = 0
    $lastSkillCycle = -1000
    $direction = "right"
    $directionsUsed = New-Object System.Collections.Generic.List[string]
    $auditLog = New-Object System.Collections.Generic.List[object]
    $minDwellObserved = [int]::MaxValue
    $haltedTier = $null
    $finalState = "COMPLETED"
    $hitlRequired = $false
    $preemptedP3 = $false
    $autoCaptchaAttempted = $false
    $ok = $true
    $exitCode = 0
    $cyclesExecuted = 0

    for ($cycle = 1; $cycle -le $MaxCycles; $cycle++) {
        $ev = $null
        if ($useMockEvents) {
            if (($cycle - 1) -lt $mockEvents.Count) {
                $ev = $mockEvents[$cycle - 1]
            } else {
                $ev = $mockEvents[$mockEvents.Count - 1]
            }
        } else {
            $liveArgs = @("inspect", "--hwnd", $Hwnd)
            $liveProbe = Invoke-RecipeNative -Exe $arProbe -Arguments $liveArgs
            if ($liveProbe.ExitCode -ne 0) {
                $ev = [pscustomobject]@{
                    is_foreground      = $false
                    resolution_changed = $false
                    dpi_changed        = $false
                    modal_detected     = $false
                    rune_detected      = $false
                    threat_detected    = $false
                    coord_unchanged    = $false
                    minimap_x          = 500
                    target_x           = 500
                    skill_due          = $false
                    quickslot_changed  = $true
                }
            } else {
                $po = $liveProbe.Stdout | ConvertFrom-Json
                $resMismatch = ([int]$po.window.client_rect.width -ne [int]$profile.target_window.expected_width) -or
                               ([int]$po.window.client_rect.height -ne [int]$profile.target_window.expected_height)
                $ev = [pscustomobject]@{
                    is_foreground      = [bool]$po.window.is_foreground
                    resolution_changed = $resMismatch
                    dpi_changed        = $false
                    modal_detected     = $false
                    rune_detected      = $false
                    threat_detected    = $false
                    coord_unchanged    = $false
                    minimap_x          = 500
                    target_x           = 500
                    skill_due          = $false
                    quickslot_changed  = $true
                }
            }
        }

        $cyclesExecuted = $cycle

        # Helper to safely read optional bool/int fields on mock event objects
        $isForeground = if ($null -ne $ev.PSObject.Properties["is_foreground"]) { [bool]$ev.is_foreground } else { $true }
        $resChanged = if ($null -ne $ev.PSObject.Properties["resolution_changed"]) { [bool]$ev.resolution_changed } else { $false }
        $dpiChanged = if ($null -ne $ev.PSObject.Properties["dpi_changed"]) { [bool]$ev.dpi_changed } else { $false }
        $modalDetected = if ($null -ne $ev.PSObject.Properties["modal_detected"]) { [bool]$ev.modal_detected } else { $false }
        $runeDetected = if ($null -ne $ev.PSObject.Properties["rune_detected"]) { [bool]$ev.rune_detected } else { $false }
        $threatDetected = if ($null -ne $ev.PSObject.Properties["threat_detected"]) { [bool]$ev.threat_detected } else { $false }
        $coordUnchanged = if ($null -ne $ev.PSObject.Properties["coord_unchanged"]) { [bool]$ev.coord_unchanged } else { $false }
        $minimapX = if ($null -ne $ev.PSObject.Properties["minimap_x"]) { [int]$ev.minimap_x } else { 500 }
        $targetX = if ($null -ne $ev.PSObject.Properties["target_x"]) { [int]$ev.target_x } else { $minimapX }
        $skillDueFlag = if ($null -ne $ev.PSObject.Properties["skill_due"]) { [bool]$ev.skill_due } else { $false }
        $quickslotChanged = if ($null -ne $ev.PSObject.Properties["quickslot_changed"]) { [bool]$ev.quickslot_changed } else { $true }

        # P0: 0-tick focus/resolution/DPI halt; 2-tick modal halt (0 retries)
        if (-not $isForeground -or $resChanged -or $dpiChanged) {
            $reason = if (-not $isForeground) { "focus_loss" } elseif ($resChanged) { "resolution_changed" } else { "dpi_changed" }
            $haltedTier = "P0"
            $finalState = "S9"
            $hitlRequired = $true
            $ok = $false
            $exitCode = 22
            $auditLog.Add([ordered]@{ cycle = $cycle; tier = "P0"; action = "halt_s9_hitl"; reason = $reason; retries = 0 })
            break
        }

        if ($modalDetected) {
            $modalStreak++
            if ($modalStreak -ge [int]$fsm.priorities.P0.modal_debounce_ticks) {
                $haltedTier = "P0"
                $finalState = "S9"
                $hitlRequired = $true
                $ok = $false
                $exitCode = 22
                $auditLog.Add([ordered]@{ cycle = $cycle; tier = "P0"; action = "halt_s9_hitl"; reason = "central_modal_confirmed"; streak = $modalStreak; retries = 0 })
                break
            }
        } else {
            $modalStreak = 0
        }

        $elapsedSec = (($cycle - $lastSkillCycle) * ([double]$profile.thresholds.loop_interval_ms / 1000.0))
        $p3Due = $skillDueFlag -or ($lastSkillCycle -gt -1000 -and $elapsedSec -ge [double]$fsm.priorities.P3.interval_sec)

        # P1: Threat / Rune 3-tick asymmetric debounce (preempts P3, NO auto-CAPTCHA)
        if ($runeDetected -or $threatDetected) {
            $p1Streak++
            if ($p1Streak -ge [int]$fsm.priorities.P1.debounce_ticks) {
                if ($p3Due) { $preemptedP3 = $true }
                $haltedTier = "P1"
                $finalState = "HITL_PAUSE"
                $hitlRequired = $true
                $ok = $true
                $exitCode = 0
                $auditLog.Add([ordered]@{
                    cycle = $cycle
                    tier = "P1"
                    action = "pause_hitl"
                    reason = $(if ($runeDetected) { "rune_detected" } else { "threat_detected" })
                    preempted_p3 = $preemptedP3
                    auto_captcha_attempted = $false
                })
                break
            }
        } else {
            $p1Streak = 0
        }

        # P2: Stuck recovery (3 consecutive cycles unchanged -> max 2 retries -> S9)
        if ($coordUnchanged) {
            $stuckStreak++
        } else {
            $stuckStreak = 0
            $p2Retries = 0
        }

        if ($stuckStreak -ge [int]$fsm.priorities.P2.stuck_cycles_threshold) {
            if ($p2Retries -ge [int]$fsm.priorities.P2.max_retries) {
                $haltedTier = "P2"
                $finalState = "S9"
                $hitlRequired = $true
                $ok = $false
                $exitCode = 22
                $auditLog.Add([ordered]@{ cycle = $cycle; tier = "P2"; action = "halt_s9_circuit_breaker"; retries = $p2Retries })
                break
            }
            $p2Retries++
            $blkPath = Join-Path $seqDir $fsm.priorities.P2.sequence_block
            $pipeRes = Invoke-SequencePipe -PlatformRoot $PlatformRoot -BlockPath $blkPath -Seed ($BaseSeed + $cycle) -Hwnd $Hwnd -DryRun:$DryRun -ExecuteLiveArRun:(-not $useMockEvents)
            if ($pipeRes.min_dwell_ms -lt $minDwellObserved) { $minDwellObserved = $pipeRes.min_dwell_ms }
            $auditLog.Add([ordered]@{ cycle = $cycle; tier = "P2"; action = "unstuck_attempt"; retry = $p2Retries; block = $pipeRes.block; min_dwell_ms = $pipeRes.min_dwell_ms })
            continue
        }

        # P3: Periodic skill deploy + pre_condition coordinate tolerance + quickslot post-verify
        if ($p3Due) {
            $deltaX = [math]::Abs($minimapX - $targetX)
            if ($deltaX -le [int]$fsm.priorities.P3.pre_condition_coord_tolerance) {
                $blkPath = Join-Path $seqDir $fsm.priorities.P3.sequence_block
                $pipeRes = Invoke-SequencePipe -PlatformRoot $PlatformRoot -BlockPath $blkPath -Seed ($BaseSeed + $cycle) -Hwnd $Hwnd -DryRun:$DryRun -ExecuteLiveArRun:(-not $useMockEvents)
                if ($pipeRes.min_dwell_ms -lt $minDwellObserved) { $minDwellObserved = $pipeRes.min_dwell_ms }
                if ($quickslotChanged) {
                    $lastSkillCycle = $cycle
                    $p3Failures = 0
                } else {
                    $p3Failures++
                }
                $auditLog.Add([ordered]@{ cycle = $cycle; tier = "P3"; action = "deploy_skill"; block = $pipeRes.block; quickslot_changed = $quickslotChanged; failures = $p3Failures; min_dwell_ms = $pipeRes.min_dwell_ms })
                continue
            }
        }

        # P4: Default boundary patrol
        if ($minimapX -ge [int]$fsm.priorities.P4.right_bound) {
            $direction = "left"
        } elseif ($minimapX -le [int]$fsm.priorities.P4.left_bound) {
            $direction = "right"
        }
        $directionsUsed.Add($direction)
        $patrolBlock = if ($direction -eq "right") { $fsm.priorities.P4.move_right_block } else { $fsm.priorities.P4.move_left_block }
        $blkPath = Join-Path $seqDir $patrolBlock
        $pipeRes = Invoke-SequencePipe -PlatformRoot $PlatformRoot -BlockPath $blkPath -Seed ($BaseSeed + $cycle) -Hwnd $Hwnd -DryRun:$DryRun -ExecuteLiveArRun:(-not $useMockEvents)
        if ($pipeRes.min_dwell_ms -lt $minDwellObserved) { $minDwellObserved = $pipeRes.min_dwell_ms }
        $auditLog.Add([ordered]@{ cycle = $cycle; tier = "P4"; action = "patrol"; direction = $direction; minimap_x = $minimapX; block = $pipeRes.block; min_dwell_ms = $pipeRes.min_dwell_ms })
    }

    if ($minDwellObserved -eq [int]::MaxValue) { $minDwellObserved = 0 }

    return [pscustomobject]@{
        schema_version         = "ar-recipe-run.v1"
        ok                     = $ok
        exit_code              = $exitCode
        state                  = $finalState
        halted_tier            = $haltedTier
        hitl_required          = $hitlRequired
        preempted_p3           = $preemptedP3
        auto_captcha_attempted = $autoCaptchaAttempted
        cycles_executed        = $cyclesExecuted
        min_dwell_ms           = $minDwellObserved
        p2_retries             = $p2Retries
        directions_used        = @($directionsUsed.ToArray() | Select-Object -Unique)
        audit_log              = $auditLog.ToArray()
    }
}
