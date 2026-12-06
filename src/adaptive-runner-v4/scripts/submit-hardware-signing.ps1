<#
.SYNOPSIS
    Zero-touch Microsoft Hardware Dev Center API v2.0 submission & polling script.
    Submits an EV-signed .cab (Attestation) or .hlkx (WHCP) package via Entra ID OAuth2,
    polls until Microsoft signing completes, and downloads the signed driver archive.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$PackagePath,

    [Parameter(Mandatory = $true)]
    [string]$ProductName,

    [Parameter(Mandatory = $true)]
    [string]$OutputZipPath,

    [string]$TenantId = $env:ENTRA_TENANT_ID,
    [string]$ClientId = $env:ENTRA_CLIENT_ID,
    [string]$ClientSecret = $env:ENTRA_CLIENT_SECRET,
    [string]$FirmwareVersion = "4.4.0",
    [string[]]$RequestedSignatures = @("WINDOWS_v100_X64_TH1_FULL", "WINDOWS_v100_X64_NI_FULL", "WINDOWS_v100_X64_GE_FULL"),
    [int]$PollIntervalSeconds = 20,
    [int]$MaxPollMinutes = 45
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $PackagePath -PathType Leaf)) {
    throw "Package not found: $PackagePath"
}
if ([string]::IsNullOrWhiteSpace($TenantId) -or
    [string]::IsNullOrWhiteSpace($ClientId) -or
    [string]::IsNullOrWhiteSpace($ClientSecret)) {
    throw "Missing ENTRA_TENANT_ID, ENTRA_CLIENT_ID, or ENTRA_CLIENT_SECRET."
}

$packageSignature = Get-AuthenticodeSignature -LiteralPath $PackagePath
if ($packageSignature.Status -ne [System.Management.Automation.SignatureStatus]::Valid) {
    throw "Package must have a valid Authenticode signature before Hardware Dev Center submission. Status: $($packageSignature.Status)"
}
$evCodeSigningPolicy = $packageSignature.SignerCertificate.Extensions |
    Where-Object { $_.Oid.Value -eq "2.5.29.32" } |
    Select-Object -First 1
if (-not $evCodeSigningPolicy -or
    $evCodeSigningPolicy.Format($false) -notmatch '(?<![\d.])2\.23\.140\.1\.3(?![\d.])') {
    throw "Package signer certificate does not carry the EV Code Signing policy OID 2.23.140.1.3."
}

$baseUrl = "https://manage.devcenter.microsoft.com/v2.0/my/hardware"

# 1. Obtain Microsoft Entra ID OAuth2 token for Hardware Dev Center API
Write-Host "[1/5] Acquiring Microsoft Entra ID access token..."
$tokenResp = Invoke-RestMethod -Method Post `
    -Uri "https://login.microsoftonline.com/$TenantId/oauth2/token" `
    -ContentType "application/x-www-form-urlencoded" `
    -Body @{
        grant_type    = "client_credentials"
        client_id     = $ClientId
        client_secret = $ClientSecret
        resource      = "https://manage.devcenter.microsoft.com"
    }

$headers = @{
    Authorization  = "Bearer $($tokenResp.access_token)"
    "Content-Type" = "application/json"
}

# 2. Create Product
Write-Host "[2/5] Creating Hardware Dev Center product '$ProductName'..."
$productBody = @{
    productName         = $ProductName
    testHarness         = "attestation"
    announcementDate    = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    deviceMetadataIds   = @()
    firmwareVersion     = $FirmwareVersion
    deviceType          = "external"
    isTestSign          = $false
    isFlightSign        = $false
    requestedSignatures = $RequestedSignatures
} | ConvertTo-Json -Depth 5

$product = Invoke-RestMethod -Method Post -Uri "$baseUrl/products/" -Headers $headers -Body $productBody
$productId = $product.id
Write-Host "      Product ID: $productId"

# 3. Create Submission
Write-Host "[3/5] Creating initial submission..."
$subBody = @{
    name = "$ProductName-submission"
    type = "initial"
} | ConvertTo-Json

$submission = Invoke-RestMethod -Method Post `
    -Uri "$baseUrl/products/$productId/submissions" `
    -Headers $headers `
    -Body $subBody

$submissionId = $submission.id
$uploadUrl = $submission.downloads.items |
    Where-Object { $_.type -eq "initialPackage" } |
    Select-Object -First 1 -ExpandProperty url

if (-not $uploadUrl) {
    $uploadUrl = $submission.uploadUrl
}
if (-not $uploadUrl) {
    throw "Hardware API did not return an Azure Blob SAS upload URL."
}

# 4. Upload EV-signed package to Azure Blob SAS URI & Commit
Write-Host "[4/5] Uploading EV-signed package to Azure Blob Storage and committing..."
Invoke-RestMethod -Method Put `
    -Uri $uploadUrl `
    -InFile $PackagePath `
    -Headers @{
        "x-ms-blob-type" = "BlockBlob"
        "Content-Type"   = "application/octet-stream"
    } | Out-Null

Invoke-RestMethod -Method Post `
    -Uri "$baseUrl/products/$productId/submissions/$submissionId/commit" `
    -Headers $headers | Out-Null

# 5. Poll until signing completes and download Microsoft-signed package
Write-Host "[5/5] Polling submission status (timeout: $MaxPollMinutes min)..."
$deadline = (Get-Date).AddMinutes($MaxPollMinutes)
while ((Get-Date) -lt $deadline) {
    $status = Invoke-RestMethod -Method Get `
        -Uri "$baseUrl/products/$productId/submissions/$submissionId" `
        -Headers $headers

    $step = $status.workflowStatus.currentStep
    $state = $status.workflowStatus.state
    Write-Host "      Step=$step State=$state"

    if ($state -eq "completed") {
        $signedUrl = $status.downloads.items |
            Where-Object { $_.type -eq "signedPackage" } |
            Select-Object -First 1 -ExpandProperty url
        if (-not $signedUrl) {
            throw "Submission completed but signedPackage URL was not found."
        }
        Invoke-WebRequest -Uri $signedUrl -OutFile $OutputZipPath
        if (-not (Test-Path $OutputZipPath) -or (Get-Item $OutputZipPath).Length -eq 0) {
            throw "Downloaded Microsoft-signed driver package is missing or empty: $OutputZipPath"
        }
        Write-Host "Downloaded Microsoft-signed driver package to $OutputZipPath"
        return
    }

    if ($state -eq "failed" -or $state -eq "canceled") {
        $errJson = $status.workflowStatus.messages | ConvertTo-Json -Depth 5
        throw "Hardware Dev Center signing failed ($state): $errJson"
    }

    Start-Sleep -Seconds $PollIntervalSeconds
}

throw "Timed out waiting for Hardware Dev Center signing after $MaxPollMinutes minutes."
