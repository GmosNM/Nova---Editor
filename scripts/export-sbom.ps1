[CmdletBinding()]
param(
    [string]$OutputPath = "",
    [string]$InventoryPath = "",
    [string]$ProjectRoot = ""
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($ProjectRoot)) {
    $ProjectRoot = $repoRoot
}
$ProjectRoot = (Resolve-Path -LiteralPath $ProjectRoot).Path
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Write-Utf8File {
    param([string]$TargetPath, [string]$Content)
    $full = [System.IO.Path]::GetFullPath($TargetPath)
    $parent = Split-Path -Parent $full
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
    [System.IO.File]::WriteAllText($full, $Content, $utf8NoBom)
}

$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargo) {
    throw "cargo was not found in PATH"
}

Push-Location $ProjectRoot
try {
    $raw = & $cargo.Source metadata --locked --format-version 1
    $code = $LASTEXITCODE
} finally {
    Pop-Location
}
if ($code -ne 0) {
    throw "cargo metadata failed with exit code $code"
}
$rawText = (@($raw) -join [Environment]::NewLine).Trim()
if (-not $rawText) {
    throw "cargo metadata returned no output"
}
$metadata = $rawText | ConvertFrom-Json

$cargoToml = Get-Content -LiteralPath (Join-Path $ProjectRoot "Cargo.toml") -Raw
$versionMatch = [regex]::Match($cargoToml, '(?m)^\s*version\s*=\s*"([^"]+)"')
$rootVersion = if ($versionMatch.Success) { $versionMatch.Groups[1].Value } else { "" }
$rootPackage = @($metadata.packages | Where-Object { -not $_.source -and $_.name -eq "Nova" } | Select-Object -First 1)
if ($rootPackage.Count -eq 0) {
    $rootPackage = @($metadata.packages | Where-Object { -not $_.source } | Select-Object -First 1)
}
if ($rootPackage.Count -gt 0) {
    $rootVersion = $rootPackage[0].version
}
if (-not $rootVersion) {
    throw "Could not determine project version"
}

$lockPath = Join-Path $ProjectRoot "Cargo.lock"
$lockSha256 = ""
if (Test-Path -LiteralPath $lockPath -PathType Leaf) {
    $lockSha256 = (Get-FileHash -LiteralPath $lockPath -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-PackageRef {
    param([object]$Package)
    return "pkg:cargo/$($Package.name)@$($Package.version)"
}

$dependencies = @()
$refById = @{}
$rootRef = ""
foreach ($package in $metadata.packages) {
    if (-not $package.source -and $package.name -eq "Nova") {
        $rootRef = Get-PackageRef $package
        continue
    }
    if (-not $package.source) {
        continue
    }
    $dependencies += $package
}
if (-not $rootRef) {
    $rootRef = "pkg:cargo/Nova@$rootVersion"
}
foreach ($package in $metadata.packages) {
    $refById[$package.id] = if (-not $package.source) { "pkg:cargo/Nova@$($package.version)" } else { Get-PackageRef $package }
}

$components = @()
$inventoryPackages = @()
foreach ($package in ($dependencies | Sort-Object name, version)) {
    $ref = Get-PackageRef $package
    $component = [ordered]@{
        type = "library"
        "bom-ref" = $ref
        name = $package.name
        version = $package.version
        purl = $ref
        scope = "required"
    }
    if ($package.license) {
        if ($package.license -match '^[A-Za-z0-9.+-]+$') {
            $component["licenses"] = @([ordered]@{ license = [ordered]@{ id = $package.license } })
        } else {
            $component["licenses"] = @([ordered]@{ expression = $package.license })
        }
    }
    if ($package.repository) {
        $component["externalReferences"] = @([ordered]@{ type = "vcs"; url = $package.repository })
    }
    if ($package.checksum) {
        $component["hashes"] = @([ordered]@{ alg = "SHA-256"; content = $package.checksum })
    }
    $components += $component

    $inventoryPackages += [ordered]@{
        name = $package.name
        version = $package.version
        license = if ($package.license) { $package.license } else { "" }
        repository = if ($package.repository) { $package.repository } else { "" }
        source = $package.source
        checksum_sha256 = if ($package.checksum) { $package.checksum } else { "" }
    }
}

$dependencyEntries = @()
if ($metadata.resolve -and $metadata.resolve.nodes) {
    foreach ($node in ($metadata.resolve.nodes | Sort-Object id)) {
        $ref = $refById[$node.id]
        if (-not $ref) {
            continue
        }
        $dependsOn = @()
        if ($node.dependencies) {
            foreach ($depId in ($node.dependencies | Sort-Object)) {
                $depRef = $refById[$depId]
                if ($depRef -and $depRef -ne $ref) {
                    $dependsOn += $depRef
                }
            }
        }
        $dependencyEntries += [ordered]@{
            ref = $ref
            dependsOn = @($dependsOn | Sort-Object -Unique)
        }
    }
}

$nativeConptyVersion = "1.25.261218001"
$nativeConptyRef = "pkg:nuget/Microsoft.Windows.Console.ConPTY@$nativeConptyVersion"
$components += [ordered]@{
    type = "library"
    "bom-ref" = $nativeConptyRef
    name = "Microsoft.Windows.Console.ConPTY"
    version = $nativeConptyVersion
    purl = $nativeConptyRef
    scope = "required"
    licenses = @([ordered]@{ license = [ordered]@{ id = "MIT" } })
    externalReferences = @([ordered]@{ type = "vcs"; url = "https://github.com/microsoft/terminal" })
    hashes = @([ordered]@{ alg = "SHA-256"; content = "86e2d70f26646b6d717471d31d3c66651de9c2d96fd3e893a798e1682c9054ed" })
    properties = @(
        [ordered]@{ name = "nova:native:conpty.dll:sha256"; value = "0942fb3251d93a0da10fdb14a67addd841ed884fa2e3198edebcf11a226d6a12" },
        [ordered]@{ name = "nova:native:OpenConsole.exe:sha256"; value = "df8593637a0609b291633c5652bdf887b3d7375c2e68194f56a6593525744980" }
    )
}
$inventoryPackages += [ordered]@{
    name = "Microsoft.Windows.Console.ConPTY"
    version = $nativeConptyVersion
    license = "MIT"
    repository = "https://github.com/microsoft/terminal"
    source = "nuget:Microsoft.Windows.Console.ConPTY@$nativeConptyVersion"
    checksum_sha256 = "86e2d70f26646b6d717471d31d3c66651de9c2d96fd3e893a798e1682c9054ed"
}
$rootDependency = $dependencyEntries | Where-Object { $_.ref -eq $rootRef } | Select-Object -First 1
if ($rootDependency) {
    $rootDependency.dependsOn = @($rootDependency.dependsOn) + $nativeConptyRef
} else {
    $dependencyEntries += [ordered]@{ ref = $rootRef; dependsOn = @($nativeConptyRef) }
}
$dependencyEntries += [ordered]@{ ref = $nativeConptyRef; dependsOn = @() }

$timestamp = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ")
$rootRefResolved = if ($rootRef) { $rootRef } else { "pkg:cargo/Nova@$rootVersion" }
$bom = [ordered]@{
    bomFormat = "CycloneDX"
    specVersion = "1.5"
    version = 1
    metadata = [ordered]@{
        timestamp = $timestamp
        tools = [ordered]@{
            components = @([ordered]@{
                type = "application"
                name = "Nova release tooling"
                version = $rootVersion
            })
        }
        component = [ordered]@{
            type = "application"
            "bom-ref" = $rootRefResolved
            name = "Nova"
            version = $rootVersion
        }
        properties = @([ordered]@{ name = "nova:cargo-lock:sha256"; value = $lockSha256 })
    }
    components = @($components)
    dependencies = @($dependencyEntries)
}

if ([string]::IsNullOrWhiteSpace($OutputPath)) {
    $OutputPath = Join-Path $ProjectRoot "dist\Nova-$rootVersion-sbom.cdx.json"
}
Write-Utf8File -TargetPath $OutputPath -Content (($bom | ConvertTo-Json -Depth 16) + "`n")

if ($InventoryPath) {
    $inventory = [ordered]@{
        schema_version = 1
        generated_utc = $timestamp
        project = [ordered]@{ name = "Nova"; version = $rootVersion }
        cargo_lock_sha256 = $lockSha256
        package_count = $inventoryPackages.Count
        packages = @($inventoryPackages)
    }
    Write-Utf8File -TargetPath $InventoryPath -Content (($inventory | ConvertTo-Json -Depth 12) + "`n")
    Write-Host "Dependency inventory: $InventoryPath"
}

Write-Host "CycloneDX SBOM: $OutputPath ($($components.Count) components)"
