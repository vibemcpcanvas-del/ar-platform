<#
.SYNOPSIS
    One-click local build, test-sign, and KMDF filter installation script for adaptive-runner-v4.
#>
[CmdletBinding()]
param(
    [switch]$SkipRustTests,
    [switch]$BuildOnly,
    [switch]$AutoReboot
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
Set-Location -Path $PSScriptRoot

function Test-IsAdmin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]$identity
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not $BuildOnly -and -not (Test-IsAdmin)) {
    Write-Host "[!] 드라이버 설치를 위해 관리자 권한으로 스크립트를 다시 시작합니다..." -ForegroundColor Yellow
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"")
    if ($SkipRustTests) { $argList += "-SkipRustTests" }
    if ($AutoReboot) { $argList += "-AutoReboot" }
    Start-Process pwsh -Verb RunAs -ArgumentList $argList
    exit 0
}

Write-Host "=== [1/5] 도구 체인 및 환경 점검 ===" -ForegroundColor Cyan
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust(cargo)가 설치되어 있지 않습니다. https://rustup.rs 에서 먼저 설치하세요."
}

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) {
    throw "Visual Studio Installer(vswhere.exe)를 찾을 수 없습니다."
}

$msbuild = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\MSBuild\Current\Bin\amd64\MSBuild.exe"
if (-not (Test-Path $msbuild)) {
    $msbuild = & $vswhere -all -prerelease -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find MSBuild\**\Bin\amd64\MSBuild.exe | Select-Object -First 1
}
if (-not $msbuild) {
    throw "MSBuild.exe를 찾을 수 없습니다. Visual Studio에서 C++ 데스크톱 개발 워크로드를 설치하세요."
}

# WDK 헤더 미설치 시 NuGet으로 자동 복원
$wdkHeader = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\Include\*\km\ntddk.h" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $wdkHeader) {
    Write-Host "    WDK 로컬 헤더가 없어 NuGet 패키지를 확인합니다..." -ForegroundColor Yellow
    $nugetCmd = Get-Command nuget -ErrorAction SilentlyContinue
    if (-not $nugetCmd) {
        $nugetLocal = Join-Path $env:TEMP "nuget.exe"
        if (-not (Test-Path $nugetLocal)) {
            Invoke-WebRequest -Uri "https://dist.nuget.org/win-x86-commandline/latest/nuget.exe" -OutFile $nugetLocal
        }
        $nugetExe = $nugetLocal
    } else {
        $nugetExe = $nugetCmd.Source
    }
    $msVer = (& $msbuild -version -nologo | Select-Object -Last 1).Trim()
    $wdkPkgVer = if ($msVer -match '^18\.') { "10.0.28000.3231" } else { "10.0.26100.6584" }
    & $nugetExe install Microsoft.Windows.WDK.x64 -Version $wdkPkgVer -ExcludeVersion -OutputDirectory driver/packages -NonInteractive
    if ($LASTEXITCODE -ne 0) { throw "WDK NuGet 패키지 복원 실패 ($wdkPkgVer)" }
}

Write-Host "=== [2/5] Rust 앱 및 설치기 빌드 ===" -ForegroundColor Cyan
if (-not $SkipRustTests) {
    cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --lib
    if ($LASTEXITCODE -ne 0) { throw "Rust 단위 테스트 실패" }
}
cargo build --manifest-path src-tauri/Cargo.toml --release
if ($LASTEXITCODE -ne 0) { throw "Rust 릴리스 빌드 실패" }

Write-Host "=== [3/5] KMDF 필터 드라이버(ar_hid_filter.sys) 빌드 ===" -ForegroundColor Cyan
& $msbuild driver\ar_hid_filter.vcxproj /p:Configuration=Release /p:Platform=x64 /p:SignMode=Off /p:Inf2CatUseLocalTime=true /m
if ($LASTEXITCODE -ne 0) { throw "KMDF 드라이버 MSBuild 실패" }

$pkgDir = Join-Path $PSScriptRoot "driver\x64\Release\ar_hid_filter"
$sysPath = Join-Path $pkgDir "ar_hid_filter.sys"
$catPath = Join-Path $pkgDir "ar_hid_filter.cat"
$infPath = Join-Path $pkgDir "ar_hid_filter.inf"
$installerExe = Join-Path $PSScriptRoot "src-tauri\target\release\ar-filter-installer.exe"
$appExe = Join-Path $PSScriptRoot "src-tauri\target\release\adaptive-runner-v4.exe"

foreach ($reqFile in @($sysPath, $catPath, $infPath, $installerExe, $appExe)) {
    if (-not (Test-Path $reqFile -PathType Leaf)) {
        throw "필수 빌드 산출물이 누락되었습니다: $reqFile"
    }
}

if ($BuildOnly) {
    Write-Host "`n[OK] 빌드 전용 모드 완료. 산출물 경로: $pkgDir" -ForegroundColor Green
    exit 0
}

Write-Host "=== [4/5] 테스트 서명 모드 확인 및 로컬 인증서 서명 ===" -ForegroundColor Cyan
$bcdOut = bcdedit /enum "{current}" | Out-String
$needRebootForTestSigning = $false
if ($bcdOut -notmatch "testsigning\s+Yes") {
    Write-Host "    testsigning 활성화 중..." -ForegroundColor Yellow
    bcdedit /set testsigning on | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "bcdedit /set testsigning on 실패. BIOS에서 Secure Boot가 켜져 있다면 먼저 비활성화해야 합니다."
    }
    $needRebootForTestSigning = $true
}

$cert = Get-ChildItem "Cert:\CurrentUser\My" |
    Where-Object { $_.Subject -eq "CN=ArHidFilter Local Test" -and $_.NotAfter -gt (Get-Date).AddDays(7) } |
    Select-Object -First 1

if (-not $cert) {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=ArHidFilter Local Test" -CertStoreLocation "Cert:\CurrentUser\My" -NotAfter (Get-Date).AddYears(2)
}

$cerFile = Join-Path $env:TEMP "ar-local-test.cer"
Export-Certificate -Cert $cert -FilePath $cerFile | Out-Null
Import-Certificate -FilePath $cerFile -CertStoreLocation "Cert:\LocalMachine\Root" | Out-Null
Import-Certificate -FilePath $cerFile -CertStoreLocation "Cert:\LocalMachine\TrustedPublisher" | Out-Null

$signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName
if (-not $signtool) {
    throw "signtool.exe를 찾을 수 없습니다."
}

& $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $sysPath
if ($LASTEXITCODE -ne 0) { throw "ar_hid_filter.sys 서명 실패" }
& $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $catPath
if ($LASTEXITCODE -ne 0) { throw "ar_hid_filter.cat 서명 실패" }

Write-Host "=== [5/5] PnP 드라이버 및 UpperFilters 등록 ===" -ForegroundColor Cyan
pnputil /add-driver $infPath /install
if ($LASTEXITCODE -ne 0) { throw "pnputil 드라이버 등록 실패" }

& $installerExe install
if ($LASTEXITCODE -ne 0) { throw "ar-filter-installer.exe install 실패" }

& $installerExe status

Write-Host "`n[완료] 드라이버와 앱 빌드 및 필터 등록이 끝났습니다." -ForegroundColor Green
if ($needRebootForTestSigning) {
    Write-Host "[!] testsigning 부팅 옵션이 새로 켜졌으므로 반드시 재부팅해야 드라이버가 로드됩니다." -ForegroundColor Yellow
}

if ($AutoReboot) {
    shutdown /r /t 5
} else {
    $ans = Read-Host "지금 바로 재부팅할까요? (Y/N)"
    if ($ans -match '^[Yy]') {
        shutdown /r /t 3
    } else {
        Write-Host "재부팅 후 관리자 권한으로 실행하세요: Start-Process `"$appExe`" -Verb RunAs" -ForegroundColor Cyan
    }
}
