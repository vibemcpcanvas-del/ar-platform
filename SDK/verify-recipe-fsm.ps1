[CmdletBinding(PositionalBinding = $false)]
param(
    [string]$PlatformRoot = "D:\ar-platform",
    [switch]$Json,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$ExtraArgs
)

$ErrorActionPreference = "Stop"
$emitJson = $Json.IsPresent -or ($ExtraArgs -contains "--json")

$recipeScript = Join-Path $PlatformRoot "recipes\closed-loop-sample.ps1"
$calibrateScript = Join-Path $PlatformRoot "SDK\calibrate-roi.ps1"
$posixCargo = Join-Path $PlatformRoot "src\ar-posix\Cargo.toml"

foreach ($req in @($recipeScript, $calibrateScript, $posixCargo)) {
    if (-not (Test-Path $req)) { throw "Missing required file: $req" }
}

function Invoke-VerifyNative {
    param(
        [string]$Exe,
        [string[]]$Arguments
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = ($Arguments | ForEach-Object {
        if ($_ -match '\s|"') { '"' + ($_.Replace('"', '\"')) + '"' } else { $_ }
    }) -join ' '
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true

    $p = [System.Diagnostics.Process]::Start($psi)
    $stdout = $p.StandardOutput.ReadToEnd().Trim()
    $stderr = $p.StandardError.ReadToEnd().Trim()
    $p.WaitForExit()
    return [pscustomobject]@{
        ExitCode = $p.ExitCode
        Stdout   = $stdout
        Stderr   = $stderr
    }
}

function Invoke-ClosedLoopScenario {
    param(
        [object[]]$Events,
        [int]$MaxCycles,
        [int]$Seed = 2000
    )
    $tmpFile = Join-Path $env:TEMP ("ar-fsm-ev-" + [guid]::NewGuid().ToString("N") + ".json")
    try {
        $evJson = ($Events | ConvertTo-Json -Depth 5 -Compress)
        if ($Events.Count -eq 1) { $evJson = "[$evJson]" }
        Set-Content -Path $tmpFile -Value $evJson -Encoding UTF8 -NoNewline

        $cmd = "& '$recipeScript' -DryRun -MaxCycles $MaxCycles -BaseSeed $Seed -MockEventsJson (Get-Content -Raw '$tmpFile') -PlatformRoot '$PlatformRoot'; exit `$LASTEXITCODE"
        $res = Invoke-VerifyNative -Exe "powershell.exe" -Arguments @("-NoProfile", "-Command", $cmd)
        $parsed = $res.Stdout | ConvertFrom-Json
        return [pscustomobject]@{
            ExitCode = $res.ExitCode
            Report   = $parsed
        }
    }
    finally {
        if (Test-Path $tmpFile) { Remove-Item -Path $tmpFile -Force -ErrorAction SilentlyContinue }
    }
}

function Start-CalibrationWindow {
    param([string]$Title, [string]$HandleFile)
    $script = @"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
`$form = New-Object System.Windows.Forms.Form
`$form.Text = '$Title'
`$form.ClientSize = New-Object System.Drawing.Size(400, 300)
`$form.StartPosition = 'Manual'
`$form.Location = New-Object System.Drawing.Point(100, 100)
`$form.BackColor = [System.Drawing.Color]::FromArgb(30, 60, 90)
`$form.Add_Shown({
    [System.IO.File]::WriteAllText('$HandleFile', `$form.Handle.ToInt64().ToString())
})
[System.Windows.Forms.Application]::Run(`$form)
"@
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
    $proc = Start-Process -FilePath "powershell.exe" -ArgumentList @("-NoProfile", "-STA", "-EncodedCommand", $encoded) -PassThru
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        if (Test-Path $HandleFile) {
            $raw = (Get-Content -Path $HandleFile -Raw).Trim()
            if ($raw -match '^\d+$') {
                return [pscustomobject]@{ Process = $proc; Hwnd = ("0x{0:X}" -f [int64]$raw) }
            }
        }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for calibration window"
}

$calDir = Join-Path $env:TEMP ("ar-cal-" + $PID)
New-Item -ItemType Directory -Path $calDir -Force | Out-Null
$calWin = $null

try {
    # Calibration check against isolated local WinForms test window
    $calWin = Start-CalibrationWindow -Title "ar-recipe-test-window" -HandleFile (Join-Path $calDir "cal.hwnd")
    $calOut = (& $calibrateScript -TitleContains "ar-recipe-test-window" -Name "minimap_roi" -Rect "20,20,160,100" -Role "minimap" -PlatformRoot $PlatformRoot | Out-String).Trim()
    $calObj = $calOut | ConvertFrom-Json
    $calibrationPass = ($calObj.id -eq "minimap_roi") -and
                       ($calObj.baseline_sha256 -match '^[0-9a-f]{64}$') -and
                       ($calObj.expected_hex -match '^#[0-9A-F]{6}$') -and
                       ($calObj.client_rect.width -gt 0)

    # Scenario 1: P4 left/right boundary patrol + DryRunRecordingKernel + dwell >= 35ms
    $ev1 = @(
        @{ is_foreground = $true; minimap_x = 180 },
        @{ is_foreground = $true; minimap_x = 500 },
        @{ is_foreground = $true; minimap_x = 820 },
        @{ is_foreground = $true; minimap_x = 450 }
    )
    $s1 = Invoke-ClosedLoopScenario -Events $ev1 -MaxCycles 4 -Seed 3000
    $dryRunRes = Invoke-VerifyNative -Exe "cargo" -Arguments @("test", "--manifest-path", $posixCargo, "dry_run_recording_kernel")
    $pass1 = ($s1.ExitCode -eq 0) -and
             ($s1.Report.ok -eq $true) -and
             ($s1.Report.min_dwell_ms -ge 35) -and
             (@($s1.Report.directions_used) -contains "right") -and
             (@($s1.Report.directions_used) -contains "left") -and
             ($dryRunRes.ExitCode -eq 0)

    # Scenario 2: P0 0-tick focus loss -> immediate S9 (retries = 0)
    $ev2 = @(
        @{ is_foreground = $true; minimap_x = 500 },
        @{ is_foreground = $false; minimap_x = 500 },
        @{ is_foreground = $true; minimap_x = 500 }
    )
    $s2 = Invoke-ClosedLoopScenario -Events $ev2 -MaxCycles 3 -Seed 3100
    $lastLog2 = $s2.Report.audit_log[-1]
    $pass2 = ($s2.ExitCode -eq 22) -and
             ($s2.Report.state -eq "S9") -and
             ($s2.Report.halted_tier -eq "P0") -and
             ($s2.Report.cycles_executed -eq 2) -and
             ($lastLog2.hsm_state -eq "AbortedS9") -and
             ($s2.Report.volatile_secrets_wiped -eq $true) -and
             ($s2.Report.hid_queue_cleared -eq $true)

    # Scenario 3: P1 > P3 preemption (3-tick rune while skill_due=true -> HITL pause, zero auto-CAPTCHA)
    $ev3 = @(
        @{ is_foreground = $true; minimap_x = 500; rune_detected = $false; skill_due = $false },
        @{ is_foreground = $true; minimap_x = 500; rune_detected = $false; skill_due = $false },
        @{ is_foreground = $true; minimap_x = 500; rune_detected = $true; skill_due = $false },
        @{ is_foreground = $true; minimap_x = 500; rune_detected = $true; skill_due = $false },
        @{ is_foreground = $true; minimap_x = 500; target_x = 500; rune_detected = $true; skill_due = $true }
    )
    $s3 = Invoke-ClosedLoopScenario -Events $ev3 -MaxCycles 5 -Seed 3200
    $p3Deployed = @($s3.Report.audit_log | Where-Object { $_.tier -eq "P3" }).Count
    $pass3 = ($s3.ExitCode -eq 0) -and
             ($s3.Report.state -eq "HITL_PAUSE") -and
             ($s3.Report.halted_tier -eq "P1") -and
             ($s3.Report.preempted_p3 -eq $true) -and
             ($s3.Report.hitl_required -eq $true) -and
             ($s3.Report.auto_captcha_attempted -eq $false) -and
             ($p3Deployed -eq 0)

    # Scenario 4: P2 3-cycle stuck -> max 2 unstuck attempts -> S9 circuit breaker
    $ev4 = @(
        @{ is_foreground = $true; minimap_x = 500; coord_unchanged = $true },
        @{ is_foreground = $true; minimap_x = 500; coord_unchanged = $true },
        @{ is_foreground = $true; minimap_x = 500; coord_unchanged = $true },
        @{ is_foreground = $true; minimap_x = 500; coord_unchanged = $true },
        @{ is_foreground = $true; minimap_x = 500; coord_unchanged = $true }
    )
    $s4 = Invoke-ClosedLoopScenario -Events $ev4 -MaxCycles 5 -Seed 3300
    $pass4 = ($s4.ExitCode -eq 22) -and
             ($s4.Report.state -eq "S9") -and
             ($s4.Report.halted_tier -eq "P2") -and
             ($s4.Report.p2_retries -eq 2)

    # Scenario 5: 1-tick transient noise immunity -> steady P4 completion
    $ev5 = @(
        @{ is_foreground = $true; minimap_x = 400 },
        @{ is_foreground = $true; minimap_x = 450; rune_detected = $true },
        @{ is_foreground = $true; minimap_x = 500; rune_detected = $false },
        @{ is_foreground = $true; minimap_x = 550; modal_detected = $true },
        @{ is_foreground = $true; minimap_x = 600; modal_detected = $false },
        @{ is_foreground = $true; minimap_x = 650 }
    )
    $s5 = Invoke-ClosedLoopScenario -Events $ev5 -MaxCycles 6 -Seed 3400
    $pass5 = ($s5.ExitCode -eq 0) -and
             ($s5.Report.ok -eq $true) -and
             ($s5.Report.state -eq "COMPLETED") -and
             ($null -eq $s5.Report.halted_tier) -and
             ($s5.Report.cycles_executed -eq 6)

    $allOk = $calibrationPass -and $pass1 -and $pass2 -and $pass3 -and $pass4 -and $pass5

    $summary = [ordered]@{
        schema_version   = "recipe-fsm-eval.v1"
        all_ok           = $allOk
        roi_calibration  = $calibrationPass
        scenarios_passed = (@($pass1, $pass2, $pass3, $pass4, $pass5) | Where-Object { $_ }).Count
        scenarios_total  = 5
        scenarios        = [ordered]@{
            s1_p4_patrol_pipe_and_dwell = $pass1
            s2_p0_focus_loss_0tick_s9   = $pass2
            s3_p1_preempts_p3_hitl      = $pass3
            s4_p2_stuck_retries_s9      = $pass4
            s5_1tick_noise_ignored_p4   = $pass5
        }
    }

    if ($emitJson) {
        $summary | ConvertTo-Json -Depth 4 -Compress
    } else {
        $summary | ConvertTo-Json -Depth 4
    }

    if (-not $allOk) { exit 1 }
}
finally {
    if ($calWin -and $calWin.Process -and -not $calWin.Process.HasExited) {
        Stop-Process -Id $calWin.Process.Id -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path $calDir) {
        Remove-Item -Path $calDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
