<#
.SYNOPSIS
    One-click GitHub push helper for vibemcpcanvas-del/adaptive-runner-v4.
    Works both inside an existing git clone AND in a freshly extracted ZIP folder.
#>
[CmdletBinding()]
param(
    [string]$RepoUrl = "https://github.com/vibemcpcanvas-del/adaptive-runner-v4.git",
    [string]$Branch = "main",
    [string]$CommitMessage = "feat(driver): add mouse callback hook, flush timer DPC, and dynamic UnitId tracking"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Move to the directory containing this script
Set-Location -Path $PSScriptRoot

if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    Write-Error "Git is not installed or not in PATH. Install Git for Windows first."
    exit 1
}

Write-Host "=== adaptive-runner-v4 GitHub Push ===" -ForegroundColor Cyan

# Optional PAT input (leave blank if Git Credential Manager is already signed in)
$patSecure = Read-Host "GitHub PAT (이미 로그인되어 있으면 그냥 Enter)" -AsSecureString
$bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($patSecure)
$patPlain = [Runtime.InteropServices.Marshal]::PtrToStringAuto($bstr)
[Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr)

$askPassScript = $null
if (-not [string]::IsNullOrWhiteSpace($patPlain)) {
    $askPassScript = Join-Path $env:TEMP ("ar_git_askpass_" + [Guid]::NewGuid().ToString("N") + ".cmd")
    $escapedPat = $patPlain.Replace("%", "%%")
    @(
        "@echo off"
        "echo %~1 | findstr /I ""Username"" >nul"
        "if %errorlevel%==0 ("
        "  echo vibemcpcanvas-del"
        ") else ("
        "  echo $escapedPat"
        ")"
    ) | Set-Content -Path $askPassScript -Encoding ASCII
    $env:GIT_ASKPASS = $askPassScript
    $env:GIT_TERMINAL_PROMPT = "0"
}

try {
    # Ensure git user.name and user.email exist so commit never fails
    $gitName = git config user.name 2>$null
    if ([string]::IsNullOrWhiteSpace($gitName)) {
        git config user.name "vibemcpcanvas-del"
    }
    $gitEmail = git config user.email 2>$null
    if ([string]::IsNullOrWhiteSpace($gitEmail)) {
        git config user.email "vibemcpcanvas-del@users.noreply.github.com"
    }

    # If extracted into a fresh folder without .git, attach cleanly to origin/main history
    if (-not (Test-Path (Join-Path $PSScriptRoot ".git"))) {
        Write-Host "[1/4] Initializing repository and linking remote history..." -ForegroundColor Yellow
        git init -b $Branch | Out-Null
        git remote add origin $RepoUrl
        git fetch origin $Branch
        git reset --soft "origin/$Branch"
    } else {
        Write-Host "[1/4] Using existing local Git repository..." -ForegroundColor Yellow
        $existingOrigin = git remote get-url origin 2>$null
        if ([string]::IsNullOrWhiteSpace($existingOrigin)) {
            git remote add origin $RepoUrl
        }
    }

    Write-Host "[2/4] Staging files..." -ForegroundColor Yellow
    git add -A

    $status = git status --porcelain
    if ([string]::IsNullOrWhiteSpace($status)) {
        Write-Host "No local file changes to commit. Pushing current HEAD..." -ForegroundColor Green
    } else {
        $customMsg = Read-Host "Commit message (기본값 사용 시 Enter)"
        if (-not [string]::IsNullOrWhiteSpace($customMsg)) {
            $CommitMessage = $customMsg
        }
        Write-Host "[3/4] Committing: $CommitMessage" -ForegroundColor Yellow
        git commit -m $CommitMessage
    }

    Write-Host "[4/4] Pushing to origin/$Branch..." -ForegroundColor Yellow
    git push -u origin $Branch

    Write-Host "`nPush completed successfully!" -ForegroundColor Green
}
finally {
    if ($askPassScript -and (Test-Path $askPassScript)) {
        Remove-Item -LiteralPath $askPassScript -Force -ErrorAction SilentlyContinue
    }
    Remove-Item Env:\GIT_ASKPASS -ErrorAction SilentlyContinue
    Remove-Item Env:\GIT_TERMINAL_PROMPT -ErrorAction SilentlyContinue
    $patPlain = $null
}
