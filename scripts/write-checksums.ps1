[CmdletBinding()]
param(
    [string]$Directory = "",
    [string]$OutputFile = "",
    [string[]]$Pattern = @("Nova-*", "NovaSetup.exe", "update-*.json")
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

if ([string]::IsNullOrWhiteSpace($Directory)) {
    $Directory = Join-Path $repoRoot "dist"
}
$dirFull = (Resolve-Path -LiteralPath $Directory).Path
if (-not (Test-Path -LiteralPath $dirFull -PathType Container)) {
    throw "Artifact directory not found: $dirFull"
}
if ([string]::IsNullOrWhiteSpace($OutputFile)) {
    $OutputFile = Join-Path $dirFull "SHA256SUMS.txt"
}
$outputFull = [System.IO.Path]::GetFullPath($OutputFile)

$files = @()
foreach ($file in (Get-ChildItem -LiteralPath $dirFull -File | Sort-Object Name)) {
    if ($file.FullName -ieq $outputFull) {
        continue
    }
    $matched = $false
    foreach ($item in $Pattern) {
        if ($file.Name -like $item) {
            $matched = $true
            break
        }
    }
    if ($matched) {
        $files += $file
    }
}
if ($files.Count -eq 0) {
    throw "No artifacts matched $($Pattern -join ', ') in $dirFull"
}

$lines = @()
foreach ($file in $files) {
    $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $lines += "$hash  $($file.Name)"
}
$content = ($lines -join "`n") + "`n"
[System.IO.File]::WriteAllText($outputFull, $content, $utf8NoBom)
Write-Host "Wrote $($files.Count) checksums to $outputFull"
foreach ($line in $lines) {
    Write-Host $line
}
