[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [ValidateSet("stable", "beta")]
    [string]$Channel = "stable",
    [string]$Notes = "",
    [Parameter(Mandatory = $true)]
    [string]$Url,
    [Parameter(Mandatory = $true)]
    [string]$PackagePath,
    [Parameter(Mandatory = $true)]
    [string]$PrivateKeyPath,
    [string]$ExePath = "",
    [string]$OutputDir = "",
    [string]$ManifestPath = "",
    [string]$TrustedKeysPath = ""
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

if ($Version -notmatch '^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$') {
    throw "Invalid update version '$Version'"
}
if (-not $Url.StartsWith("https://", [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "Update URL must use https://"
}
if ($Url -match '\s') {
    throw "Update URL must not contain whitespace"
}

if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $ExePath = Join-Path $repoRoot "target\release\Nova.exe"
}
$exe = (Resolve-Path -LiteralPath $ExePath).Path
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Nova executable for signing CLI not found: $exe"
}

$package = (Resolve-Path -LiteralPath $PackagePath).Path
if (-not (Test-Path -LiteralPath $package -PathType Leaf)) {
    throw "Update package not found: $package"
}
$packageInfo = Get-Item -LiteralPath $package
if ($packageInfo.Length -le 0 -or $packageInfo.Length -gt 256MB) {
    throw "Update package size must be between 1 byte and 256 MB"
}

$privateKey = (Resolve-Path -LiteralPath $PrivateKeyPath).Path
if (-not (Test-Path -LiteralPath $privateKey -PathType Leaf)) {
    throw "Update private key not found: $privateKey"
}

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $repoRoot "dist"
}
$outputFull = [System.IO.Path]::GetFullPath($OutputDir)
New-Item -ItemType Directory -Path $outputFull -Force | Out-Null

if ([string]::IsNullOrWhiteSpace($ManifestPath)) {
    $ManifestPath = Join-Path $outputFull "update-$Channel.json"
}
if ([string]::IsNullOrWhiteSpace($TrustedKeysPath)) {
    $TrustedKeysPath = Join-Path $outputFull "update-trusted-keys.json"
}
$manifestFull = [System.IO.Path]::GetFullPath($ManifestPath)
$keysFull = [System.IO.Path]::GetFullPath($TrustedKeysPath)
foreach ($parent in @((Split-Path -Parent $manifestFull), (Split-Path -Parent $keysFull))) {
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
}

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function ConvertTo-NativeArgument {
    param([string]$Value)
    if ($null -eq $Value) {
        $Value = ""
    }
    if ($Value.Length -eq 0) {
        return '""'
    }
    if ($Value -notmatch '[\s"]') {
        return $Value
    }
    $builder = New-Object System.Text.StringBuilder
    [void]$builder.Append([char]34)
    $backslashes = 0
    foreach ($character in $Value.ToCharArray()) {
        if ($character -eq [char]92) {
            $backslashes++
        } elseif ($character -eq [char]34) {
            if ($backslashes -gt 0) {
                [void]$builder.Append([char]92, $backslashes * 2 + 1)
            } else {
                [void]$builder.Append([char]92)
            }
            [void]$builder.Append([char]34)
            $backslashes = 0
        } else {
            if ($backslashes -gt 0) {
                [void]$builder.Append([char]92, $backslashes)
                $backslashes = 0
            }
            [void]$builder.Append($character)
        }
    }
    if ($backslashes -gt 0) {
        [void]$builder.Append([char]92, $backslashes * 2)
    }
    [void]$builder.Append([char]34)
    return $builder.ToString()
}

function Invoke-NovaCli {
    param([string[]]$Arguments, [string]$Description)
    $argumentLine = ($Arguments | ForEach-Object { ConvertTo-NativeArgument $_ }) -join " "
    $startInfo = New-Object System.Diagnostics.ProcessStartInfo
    $startInfo.FileName = $exe
    $startInfo.Arguments = $argumentLine
    $startInfo.UseShellExecute = $false
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.CreateNoWindow = $true
    $process = [System.Diagnostics.Process]::Start($startInfo)
    if (-not $process) {
        throw "$Description could not start: $exe"
    }
    try {
        $outTask = $process.StandardOutput.ReadToEndAsync()
        $errTask = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(300000)) {
            try { $process.Kill() } catch { }
            throw "$Description timed out"
        }
        $stdout = $outTask.Result
        $stderr = $errTask.Result
        $code = $process.ExitCode
    } finally {
        $process.Dispose()
    }
    $text = (@($stdout, $stderr) | Where-Object { $_ }) -join [Environment]::NewLine
    $text = $text.Trim()
    if ($code -ne 0) {
        throw "$Description failed (exit code $code): $text"
    }
    if ($text) {
        Write-Host $text
    }
    return $text
}

$template = [ordered]@{
    version = $Version
    channel = $Channel
    notes = $Notes
    url = $Url
    sha256 = (-join (("0") * 64))
    size = 1
    signature = ""
    key_id = ""
    public_key = ""
}
$templateJson = $template | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText($manifestFull, $templateJson + "`n", $utf8NoBom)

Invoke-NovaCli -Arguments @("update", "sign", $manifestFull, "--key", $privateKey, "--package", $package) -Description "update sign" | Out-Null

$signed = Get-Content -LiteralPath $manifestFull -Raw | ConvertFrom-Json
if (-not $signed.signature -or -not $signed.public_key -or -not $signed.key_id) {
    throw "Signed manifest is missing signature metadata: $manifestFull"
}
if ($signed.sha256 -notmatch '^[0-9a-fA-F]{64}$') {
    throw "Signed manifest has an invalid sha256: $($signed.sha256)"
}
if ($signed.size -ne $packageInfo.Length) {
    throw "Signed manifest size $($signed.size) does not match package size $($packageInfo.Length)"
}

$keyMap = [ordered]@{}
$keyMap[$signed.key_id] = [ordered]@{ public_key = $signed.public_key }
$trusted = [ordered]@{
    keys = $keyMap
}
$trustedJson = $trusted | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($keysFull, $trustedJson + "`n", $utf8NoBom)

Invoke-NovaCli -Arguments @("update", "verify", $manifestFull, "--trusted-keys", $keysFull) -Description "update verify" | Out-Null

Write-Host "Signed manifest: $manifestFull"
Write-Host "Trusted key: $($signed.public_key) (key id $($signed.key_id))"
Write-Host "Trusted keys file: $keysFull"
