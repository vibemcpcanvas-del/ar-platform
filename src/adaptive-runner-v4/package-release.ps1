<#
.SYNOPSIS
    adaptive-runner-v4 소스 코드, 컴파일된 바이너리, 서명된 드라이버, README.md를 묶어
    바탕화면에 adaptive-runner-v4-full-release.zip 파일을 생성합니다.
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
Set-Location -Path $PSScriptRoot

$stageRoot = Join-Path $env:TEMP "adaptive-runner-v4-full-release"
if (Test-Path $stageRoot) { Remove-Item $stageRoot -Recurse -Force }
New-Item -ItemType Directory -Force -Path "$stageRoot\source" | Out-Null
New-Item -ItemType Directory -Force -Path "$stageRoot\install" | Out-Null

Write-Host "[1/4] 전체 소스 코드 복사 중..." -ForegroundColor Cyan
robocopy "." "$stageRoot\source" /E /XD target packages x64 .git /XF *.pdb *.tlog *.obj /NFL /NDL /NJH /NJS /NC /NS | Out-Null

Write-Host "[2/4] 빌드 및 서명 완료된 바이너리 복사 중..." -ForegroundColor Cyan
$binFiles = @(
    "src-tauri\target\release\adaptive-runner-v4.exe",
    "src-tauri\target\release\ar-filter-installer.exe",
    "driver\x64\Release\ar_hid_filter\ar_hid_filter.sys",
    "driver\x64\Release\ar_hid_filter\ar_hid_filter.inf",
    "driver\x64\Release\ar_hid_filter\ar_hid_filter.cat"
)
foreach ($f in $binFiles) {
    if (-not (Test-Path $f -PathType Leaf)) {
        throw "필수 빌드 파일이 없습니다: $f (먼저 build-and-install.ps1을 실행하세요)"
    }
    Copy-Item $f -Destination "$stageRoot\install" -Force
}

Write-Host "[3/4] 원클릭 설치/제거 스크립트 및 README.md 생성 중..." -ForegroundColor Cyan
@'
[CmdletBinding()]
param([switch]$AutoReboot)
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
Set-Location -Path $PSScriptRoot

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    $argsList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"")
    if ($AutoReboot) { $argsList += "-AutoReboot" }
    Start-Process powershell.exe -Verb RunAs -ArgumentList $argsList
    exit 0
}

Write-Host "=== adaptive-runner-v4 Instant Installer ===" -ForegroundColor Cyan

$bcdOut = bcdedit /enum "{current}" | Out-String
$needReboot = $false
if ($bcdOut -notmatch "testsigning\s+Yes") {
    bcdedit /set testsigning on | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "bcdedit /set testsigning on 실패 (BIOS에서 Secure Boot를 먼저 끄세요)." }
    $needReboot = $true
}

$sysPath = Join-Path $PSScriptRoot "ar_hid_filter.sys"
$catPath = Join-Path $PSScriptRoot "ar_hid_filter.cat"
$infPath = Join-Path $PSScriptRoot "ar_hid_filter.inf"

$sig = Get-AuthenticodeSignature -LiteralPath $sysPath
$cert = $sig.SignerCertificate
if (-not $cert) {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=ArHidFilter Portable" -CertStoreLocation "Cert:\CurrentUser\My" -NotAfter (Get-Date).AddYears(3)
    $signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
    if (-not $signtool) { throw "서명되지 않은 드라이버인데 signtool.exe가 없습니다." }
    & $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $sysPath
    & $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $catPath
}

$cerTmp = Join-Path $env:TEMP "ar-portable-signer.cer"
Export-Certificate -Cert $cert -FilePath $cerTmp | Out-Null
Import-Certificate -FilePath $cerTmp -CertStoreLocation "Cert:\LocalMachine\Root" | Out-Null
Import-Certificate -FilePath $cerTmp -CertStoreLocation "Cert:\LocalMachine\TrustedPublisher" | Out-Null

pnputil /add-driver $infPath /install
if ($LASTEXITCODE -ne 0) { throw "pnputil 드라이버 설치 실패" }

& (Join-Path $PSScriptRoot "ar-filter-installer.exe") install
if ($LASTEXITCODE -ne 0) { throw "ar-filter-installer.exe install 실패" }

& (Join-Path $PSScriptRoot "ar-filter-installer.exe") status

Write-Host "`n[OK] 설치 완료!" -ForegroundColor Green
if ($needReboot) {
    Write-Host "[!] testsigning이 새로 활성화되었으므로 재부팅이 필요합니다." -ForegroundColor Yellow
}
if ($AutoReboot) {
    shutdown /r /t 5
} else {
    $ans = Read-Host "지금 재부팅할까요? (Y/N)"
    if ($ans -match '^[Yy]') { shutdown /r /t 3 }
}
'@ | Set-Content -Path "$stageRoot\install\install.ps1" -Encoding UTF8

@'
@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
if %errorlevel% neq 0 (
    echo.
    echo [ERROR] Installation failed. Check the log above.
    pause
    exit /b %errorlevel%
)
pause
'@ | Set-Content -Path "$stageRoot\install\install.bat" -Encoding ascii

@'
@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList '-NoProfile -ExecutionPolicy Bypass -Command \"Set-Location ''%~dp0''; .\ar-filter-installer.exe uninstall; pnputil /delete-driver ar_hid_filter.inf /uninstall; pause\"'"
'@ | Set-Content -Path "$stageRoot\install\uninstall.bat" -Encoding ascii

if (Test-Path "README.md") {
    Copy-Item "README.md" -Destination "$stageRoot\README.md" -Force
}

Write-Host "[4/4] 바탕화면에 ZIP 압축 중..." -ForegroundColor Cyan
$zipOut = Join-Path ([Environment]::GetFolderPath("Desktop")) "adaptive-runner-v4-full-release.zip"
Compress-Archive -Path "$stageRoot\*" -DestinationPath $zipOut -Force
Write-Host "[완료] 생성 경로: $zipOut" -ForegroundColor Green
