[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string[]]$Path,
    [string]$SignToolPath = "",
    [switch]$Require,
    [switch]$VerifyOnly
)

$ErrorActionPreference = "Stop"

$files = @()
foreach ($item in $Path) {
    $resolved = @(Resolve-Path -Path $item -ErrorAction SilentlyContinue)
    if ($resolved.Count -eq 0) {
        throw "Signing target not found: $item"
    }
    foreach ($match in $resolved) {
        if (-not (Test-Path -LiteralPath $match.Path -PathType Leaf)) {
            throw "Signing target is not a file: $($match.Path)"
        }
        $files += $match.Path
    }
}

$thumbprint = if ($env:NOVA_SIGN_CERT_THUMBPRINT) { $env:NOVA_SIGN_CERT_THUMBPRINT.Trim() } else { "" }
$pfxPath = if ($env:NOVA_SIGN_PFX_PATH) { $env:NOVA_SIGN_PFX_PATH.Trim() } else { "" }
$pfxPassword = if ($null -ne $env:NOVA_SIGN_PFX_PASSWORD) { $env:NOVA_SIGN_PFX_PASSWORD } else { "" }
$timestampUrl = if ($env:NOVA_SIGN_TIMESTAMP_URL) { $env:NOVA_SIGN_TIMESTAMP_URL.Trim() } else { "http://timestamp.digicert.com" }
$certStore = if ($env:NOVA_SIGN_CERT_STORE) { $env:NOVA_SIGN_CERT_STORE.Trim() } else { "CurrentUser" }

if (-not $VerifyOnly) {
    $hasThumbprint = -not [string]::IsNullOrWhiteSpace($thumbprint)
    $hasPfx = -not [string]::IsNullOrWhiteSpace($pfxPath)
    if (-not $hasThumbprint -and -not $hasPfx) {
        if ($Require) {
            throw "Code signing is required, but no certificate was configured. Set NOVA_SIGN_CERT_THUMBPRINT or NOVA_SIGN_PFX_PATH."
        }
        Write-Warning "No code signing certificate configured; leaving $($files.Count) artifact(s) unsigned."
        exit 0
    }
    if ($hasThumbprint -and $hasPfx) {
        throw "Configure either NOVA_SIGN_CERT_THUMBPRINT or NOVA_SIGN_PFX_PATH, not both."
    }
    if ($hasPfx) {
        if (-not (Test-Path -LiteralPath $pfxPath -PathType Leaf)) {
            throw "NOVA_SIGN_PFX_PATH does not point to a file: $pfxPath"
        }
        if ([string]::IsNullOrEmpty($pfxPassword)) {
            throw "NOVA_SIGN_PFX_PASSWORD must be set when using NOVA_SIGN_PFX_PATH."
        }
    }
}

if ([string]::IsNullOrWhiteSpace($SignToolPath)) {
    $command = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if (-not $command) {
        $command = Get-Command signtool -ErrorAction SilentlyContinue
    }
    if ($command) {
        $SignToolPath = $command.Source
    } else {
        $kitRoots = @()
        if (${env:ProgramFiles(x86)}) { $kitRoots += (Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin") }
        if ($env:ProgramFiles) { $kitRoots += (Join-Path $env:ProgramFiles "Windows Kits\10\bin") }
        foreach ($kitRoot in $kitRoots) {
            if (-not (Test-Path -LiteralPath $kitRoot -PathType Container)) {
                continue
            }
            $candidates = @(Get-ChildItem -Path (Join-Path $kitRoot "*\x64\signtool.exe") -ErrorAction SilentlyContinue | Sort-Object FullName -Descending)
            if ($candidates.Count -gt 0) {
                $SignToolPath = $candidates[0].FullName
                break
            }
        }
    }
    if ([string]::IsNullOrWhiteSpace($SignToolPath)) {
        if ($Require -or $VerifyOnly) {
            throw "signtool was not found in PATH or the Windows SDK. Install the Windows SDK or pass -SignToolPath."
        }
        Write-Warning "signtool was not found; leaving $($files.Count) artifact(s) unsigned."
        exit 0
    }
}
if (-not (Test-Path -LiteralPath $SignToolPath -PathType Leaf)) {
    throw "signtool not found: $SignToolPath"
}

foreach ($file in $files) {
    if ($VerifyOnly) {
        Write-Host "Verifying $file"
        & $SignToolPath verify /pa /all $file
        if ($LASTEXITCODE -ne 0) {
            throw "signtool verify failed for $file (exit code $LASTEXITCODE)"
        }
        continue
    }
    Write-Host "Signing $file"
    $signArgs = @("sign", "/fd", "SHA256", "/td", "SHA256", "/tr", $timestampUrl)
    if ($hasThumbprint) {
        if ($certStore -ieq "LocalMachine") {
            $signArgs += "/sm"
        }
        $signArgs += @("/sha1", $thumbprint)
    } else {
        $signArgs += @("/f", $pfxPath, "/p", $pfxPassword)
    }
    $signArgs += $file
    & $SignToolPath @signArgs
    if ($LASTEXITCODE -ne 0) {
        throw "signtool sign failed for $file (exit code $LASTEXITCODE)"
    }
    & $SignToolPath verify /pa /all $file
    if ($LASTEXITCODE -ne 0) {
        throw "signtool verify failed for $file (exit code $LASTEXITCODE)"
    }
}

if ($VerifyOnly) {
    Write-Host "Verified signatures on $($files.Count) artifact(s)."
} else {
    Write-Host "Signed and verified $($files.Count) artifact(s)."
}
