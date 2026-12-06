[CmdletBinding(PositionalBinding = $false)]
param(
    [string]$PlatformRoot = "D:\ar-platform",
    [int]$ProbeIterations = 1000,
    [int]$LoopCycles = 100,
    [switch]$Json
)

$ErrorActionPreference = "Stop"

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class SoakNative {
    public const uint GR_GDIOBJECTS = 0;

    [DllImport("user32.dll", SetLastError = true)]
    public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();
}
"@

$binDir = Join-Path $PlatformRoot "bin"
$arProbe = Join-Path $binDir "ar-probe.exe"
$arHumanizer = Join-Path $binDir "ar-humanizer.exe"
$arLint = Join-Path $binDir "ar-lint.exe"
$arRun = Join-Path $binDir "ar-run.exe"
$catalogPs1 = Join-Path $PlatformRoot "SDK\catalog.ps1"

foreach ($req in @($arProbe, $arHumanizer, $arLint, $arRun, $catalogPs1)) {
    if (-not (Test-Path $req)) {
        throw "Missing required tool/script: $req"
    }
}

function Invoke-Native {
    param(
        [string]$Exe,
        [string[]]$Arguments,
        [string]$StdinText = $null
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = ($Arguments | ForEach-Object {
        if ($_ -match '\s') { '"' + $_ + '"' } else { $_ }
    }) -join ' '
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = ($null -ne $StdinText)
    $psi.CreateNoWindow = $true

    $p = [System.Diagnostics.Process]::Start($psi)
    if ($null -ne $StdinText) {
        $p.StandardInput.Write($StdinText)
        $p.StandardInput.Close()
    }
    $stdout = $p.StandardOutput.ReadToEnd().Trim()
    $stderr = $p.StandardError.ReadToEnd().Trim()
    $p.WaitForExit()
    return [pscustomobject]@{
        ExitCode = $p.ExitCode
        Stdout   = $stdout
        Stderr   = $stderr
    }
}

function Start-LocalTestWindow {
    param([string]$Title, [string]$HandleFile)
    $script = @"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
`$form = New-Object System.Windows.Forms.Form
`$form.Text = '$Title'
`$form.Width = 420
`$form.Height = 320
`$form.StartPosition = 'Manual'
`$form.Location = New-Object System.Drawing.Point(80, 80)
`$form.BackColor = [System.Drawing.Color]::FromArgb(24, 32, 48)
`$form.ShowInTaskbar = `$true
`$form.Add_Shown({
    `$form.Activate()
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
                return [pscustomobject]@{
                    Process = $proc
                    Hwnd    = [IntPtr]::new([int64]$raw)
                }
            }
        }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for local test window '$Title' HWND"
}

$fgInfo = $null
$bgInfo = $null
$tempDir = Join-Path $env:TEMP ("ar-soak-" + $PID)
New-Item -ItemType Directory -Path $tempDir -Force | Out-Null

try {
    $fgInfo = Start-LocalTestWindow -Title "ar-soak-fg-window" -HandleFile (Join-Path $tempDir "fg.hwnd")
    $bgInfo = Start-LocalTestWindow -Title "ar-soak-bg-window" -HandleFile (Join-Path $tempDir "bg.hwnd")

    [void][SoakNative]::SetForegroundWindow($fgInfo.Hwnd)
    Start-Sleep -Milliseconds 250

    $fgHwndHex = "0x{0:X}" -f $fgInfo.Hwnd.ToInt64()
    $bgHwndHex = "0x{0:X}" -f $bgInfo.Hwnd.ToInt64()
    $isFgLive = ([SoakNative]::GetForegroundWindow() -eq $fgInfo.Hwnd)

    # 1. ar-probe 1,000-call GDI & memory leak soak
    $fgInfo.Process.Refresh()
    $gdiBefore = [SoakNative]::GetGuiResources($fgInfo.Process.Handle, [SoakNative]::GR_GDIOBJECTS)
    $memBefore = $fgInfo.Process.PrivateMemorySize64

    $probeFailures = 0
    for ($i = 0; $i -lt $ProbeIterations; $i++) {
        $res = Invoke-Native -Exe $arProbe -Arguments @("inspect", "--hwnd", $fgHwndHex, "--rel-point", "500,500", "--rel-rect", "100,100,200,200")
        if ($res.ExitCode -ne 0) {
            $probeFailures++
        }
    }

    $fgInfo.Process.Refresh()
    $gdiAfter = [SoakNative]::GetGuiResources($fgInfo.Process.Handle, [SoakNative]::GR_GDIOBJECTS)
    $memAfter = $fgInfo.Process.PrivateMemorySize64
    $gdiDelta = [int64]$gdiAfter - [int64]$gdiBefore
    $memDeltaMb = [math]::Round((([double]$memAfter - [double]$memBefore) / 1MB), 4)
    $probePass = ($probeFailures -eq 0) -and ($gdiDelta -le 0) -and ($memDeltaMb -le 5.0)

    # 2. ar-run closed-loop 100-cycle soak (--dry-run)
    $sampleSeq = '{"schema_version":"ar-posix.v1","id":"soak-cycle","name":"Soak Cycle","ops":[{"op":"rel_click","rect":{"left":200,"top":200,"right":300,"bottom":300},"button":"left"},{"op":"key_press","make_code":28},{"op":"wait_ms","ms":50}]}'
    $cycleFailures = 0
    $minDwellSeen = [int]::MaxValue

    for ($c = 0; $c -lt $LoopCycles; $c++) {
        $humRes = Invoke-Native -Exe $arHumanizer -Arguments @("--seed", ($c + 1).ToString()) -StdinText $sampleSeq
        if ($humRes.ExitCode -ne 0) { $cycleFailures++; continue }

        $lintRes = Invoke-Native -Exe $arLint -Arguments @() -StdinText $humRes.Stdout
        if ($lintRes.ExitCode -ne 0) { $cycleFailures++; continue }

        $lintObj = $lintRes.Stdout | ConvertFrom-Json
        foreach ($op in $lintObj.sequence.ops) {
            if ($op.op -eq "wait_ms" -and [int]$op.ms -lt $minDwellSeen) {
                $minDwellSeen = [int]$op.ms
            }
        }

        if ($isFgLive) {
            $runRes = Invoke-Native -Exe $arRun -Arguments @("--dry-run", "--hwnd", $fgHwndHex, "--rel-rect", "100,100,200,200", "--seed", ($c + 1).ToString()) -StdinText $sampleSeq
            if ($runRes.ExitCode -ne 0) { $cycleFailures++ }
        }
    }
    if ($minDwellSeen -eq [int]::MaxValue) { $minDwellSeen = 0 }
    $loopPass = ($cycleFailures -eq 0) -and ($minDwellSeen -ge 35)

    # 3. Fault-injection rehearsals (3 cases)
    # 3a: Focus loss -> S9 (exit 22)
    $res3a = Invoke-Native -Exe $arRun -Arguments @("--dry-run", "--hwnd", $bgHwndHex, "--rel-rect", "100,100,200,200") -StdinText $sampleSeq
    $obj3a = $res3a.Stderr | ConvertFrom-Json
    $faultFocusPass = ($res3a.ExitCode -eq 22) -and ($obj3a.state -eq "S9") -and ($obj3a.errno -eq "efocus")

    # 3b: --expect-change unchanged -> retries 3 then S9 (exit 22)
    if ($isFgLive) {
        $res3b = Invoke-Native -Exe $arRun -Arguments @("--dry-run", "--hwnd", $fgHwndHex, "--rel-rect", "100,100,200,200", "--expect-change", "--max-retries", "3") -StdinText $sampleSeq
        $obj3b = $res3b.Stderr | ConvertFrom-Json
        $faultNoChangePass = ($res3b.ExitCode -eq 22) -and ($obj3b.state -eq "S9") -and ($obj3b.attempts -eq 4)
    } else {
        $manifest = Join-Path $PlatformRoot "src\ar-run\Cargo.toml"
        $res3b = Invoke-Native -Exe "cargo" -Arguments @("test", "--manifest-path", $manifest, "expect_change_retries_up_to_max_and_locks_s9_on_no_change")
        $faultNoChangePass = ($res3b.ExitCode -eq 0)
    }

    # 3c: 1-byte tamper of checksums.sha256 in temp copy -> catalog.ps1 --json all_ok: false
    $tamperDir = Join-Path $tempDir "tamper"
    New-Item -ItemType Directory -Path (Join-Path $tamperDir "bin"), (Join-Path $tamperDir "manifests"), (Join-Path $tamperDir "contracts") -Force | Out-Null
    Copy-Item -Path (Join-Path $PlatformRoot "bin\*.exe") -Destination (Join-Path $tamperDir "bin") -Force
    Copy-Item -Path (Join-Path $PlatformRoot "manifests\*.toml") -Destination (Join-Path $tamperDir "manifests") -Force
    Copy-Item -Path (Join-Path $PlatformRoot "contracts\checksums.sha256") -Destination (Join-Path $tamperDir "contracts\checksums.sha256") -Force

    $tamperChecksum = Join-Path $tamperDir "contracts\checksums.sha256"
    $lines = Get-Content $tamperChecksum
    $firstChar = $lines[0].Substring(0, 1)
    $flipped = if ($firstChar -eq "0") { "1" } else { "0" }
    $lines[0] = $flipped + $lines[0].Substring(1)
    ($lines -join "`n") + "`n" | Set-Content -Path $tamperChecksum -Encoding UTF8 -NoNewline

    $tamperRes = Invoke-Native -Exe "powershell.exe" -Arguments @("-NoProfile", "-File", $catalogPs1, "--json", "-PlatformRoot", $tamperDir)
    $tamperObj = $tamperRes.Stdout | ConvertFrom-Json
    $faultTamperPass = ($tamperRes.ExitCode -ne 0) -and ($tamperObj.all_ok -eq $false)

    $allOk = $probePass -and $loopPass -and $faultFocusPass -and $faultNoChangePass -and $faultTamperPass

    $report = [ordered]@{
        schema_version = "soak.v1"
        all_ok = $allOk
        foreground_window_acquired = $isFgLive
        probe_soak = [ordered]@{
            iterations = $ProbeIterations
            failures = $probeFailures
            gdi_before = $gdiBefore
            gdi_after = $gdiAfter
            gdi_delta = $gdiDelta
            mem_delta_mb = $memDeltaMb
            pass = $probePass
        }
        closed_loop_soak = [ordered]@{
            cycles = $LoopCycles
            failures = $cycleFailures
            min_dwell_ms = $minDwellSeen
            pass = $loopPass
        }
        fault_injection = [ordered]@{
            focus_loss_s9 = $faultFocusPass
            expect_change_max_retries_s9 = $faultNoChangePass
            checksum_tamper_blocked = $faultTamperPass
        }
    }

    if ($Json.IsPresent) {
        $report | ConvertTo-Json -Depth 5 -Compress
    } else {
        $report | ConvertTo-Json -Depth 5
    }

    if (-not $allOk) { exit 1 }
}
finally {
    if ($fgInfo -and $fgInfo.Process -and -not $fgInfo.Process.HasExited) {
        Stop-Process -Id $fgInfo.Process.Id -Force -ErrorAction SilentlyContinue
    }
    if ($bgInfo -and $bgInfo.Process -and -not $bgInfo.Process.HasExited) {
        Stop-Process -Id $bgInfo.Process.Id -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path $tempDir) {
        Remove-Item -Path $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
