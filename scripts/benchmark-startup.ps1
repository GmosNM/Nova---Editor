[CmdletBinding()]
param(
    [string]$ExePath = "",
    [int]$ColdRuns = 1,
    [int]$WarmRuns = 3,
    [double]$WarmBudgetMs = 1000,
    [double]$ColdTargetMs = 3000,
    [int]$TimeoutSeconds = 30,
    [string]$OutputJson = "",
    [string]$OutputMarkdown = "",
    [switch]$ReportOnly
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$culture = [System.Globalization.CultureInfo]::InvariantCulture

if ($ColdRuns -lt 0 -or $WarmRuns -lt 1) {
    throw "ColdRuns must be >= 0 and WarmRuns must be >= 1"
}
if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $ExePath = Join-Path $repoRoot "target\release\Nova.exe"
}
$exe = (Resolve-Path -LiteralPath $ExePath).Path
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Nova executable not found: $exe"
}

function Write-Utf8File {
    param([string]$TargetPath, [string]$Content)
    $full = [System.IO.Path]::GetFullPath($TargetPath)
    $parent = Split-Path -Parent $full
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
    [System.IO.File]::WriteAllText($full, $Content, $utf8NoBom)
}

function Remove-TempDir {
    param([string]$TargetPath)
    for ($attempt = 0; $attempt -lt 10; $attempt++) {
        if (-not (Test-Path -LiteralPath $TargetPath)) {
            return
        }
        try {
            Remove-Item -LiteralPath $TargetPath -Recurse -Force -ErrorAction Stop
            return
        } catch {
            Start-Sleep -Milliseconds 100
        }
    }
}

function Get-StartupLogElapsedValues {
    param([string]$DataDir)
    $values = @()
    $logPath = Join-Path $DataDir "logs\nova.log"
    if (-not (Test-Path -LiteralPath $logPath -PathType Leaf)) {
        return $values
    }
    try {
        $lines = [System.IO.File]::ReadAllLines($logPath)
    } catch {
        return $values
    }
    foreach ($line in $lines) {
        if ($line -notmatch '"category":"startup"') {
            continue
        }
        try {
            $record = $line | ConvertFrom-Json
        } catch {
            continue
        }
        if ($record.category -eq "startup" -and $record.message -eq "first frame ready" -and $record.fields.elapsed_ms) {
            [double]$parsed = 0
            if ([double]::TryParse([string]$record.fields.elapsed_ms, [System.Globalization.NumberStyles]::Float, $culture, [ref]$parsed)) {
                $values += $parsed
            }
        }
    }
    return $values
}

function Get-StartupLogTail {
    param([string]$DataDir, [int]$MaxLines = 20)
    $logPath = Join-Path $DataDir "logs\nova.log"
    if (-not (Test-Path -LiteralPath $logPath -PathType Leaf)) {
        return "No startup log at $logPath"
    }
    try {
        $lines = [System.IO.File]::ReadAllLines($logPath)
    } catch {
        return "Unable to read startup log ${logPath}: $($_.Exception.Message)"
    }
    if ($lines.Count -eq 0) {
        return "Startup log is empty: $logPath"
    }
    $start = [Math]::Max(0, $lines.Count - $MaxLines)
    return "Last $($lines.Count - $start) line(s) of ${logPath}:`n" + ($lines[$start..($lines.Count - 1)] -join "`n")
}

function Measure-NovaStartup {
    param([string]$Executable, [string]$DataDir)
    if (-not (Test-Path -LiteralPath $DataDir)) {
        New-Item -ItemType Directory -Path $DataDir -Force | Out-Null
    }
    $escapedDir = $DataDir.Replace('"', '\"')
    $startInfo = New-Object System.Diagnostics.ProcessStartInfo
    $startInfo.FileName = $Executable
    $startInfo.Arguments = "--new-instance --data-dir ""$escapedDir"""
    $startInfo.UseShellExecute = $false
    $startInfo.RedirectStandardError = $true
    $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
    $process = [System.Diagnostics.Process]::Start($startInfo)
    if (-not $process) {
        throw "Failed to start Nova: $Executable"
    }
    $stderrTask = $process.StandardError.ReadToEndAsync()
    $baselineLogCount = @(Get-StartupLogElapsedValues -DataDir $DataDir).Count
    $windowMs = $null
    $firstFrameTotalMs = $null
    $logElapsedMs = $null
    try {
        while ($stopwatch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
            if ($null -eq $windowMs) {
                $process.Refresh()
                if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
                    $windowMs = $stopwatch.Elapsed.TotalMilliseconds
                }
            }
            if ($null -eq $logElapsedMs) {
                $values = @(Get-StartupLogElapsedValues -DataDir $DataDir)
                if ($values.Count -gt $baselineLogCount) {
                    $logElapsedMs = [double]$values[$values.Count - 1]
                    $firstFrameTotalMs = $stopwatch.Elapsed.TotalMilliseconds
                }
            }
            if ($null -ne $windowMs -and $null -ne $logElapsedMs) {
                break
            }
            if ($process.HasExited) {
                $stderr = ""
                try {
                    if ($stderrTask.Wait(1000)) {
                        $stderr = $stderrTask.Result
                    }
                } catch {
                }
                $detail = "Nova exited before startup measurement completed (exit code $($process.ExitCode))."
                $detail += "`n" + (Get-StartupLogTail -DataDir $DataDir)
                if (-not [string]::IsNullOrWhiteSpace($stderr)) {
                    $detail += "`nStderr:`n" + $stderr.TrimEnd()
                }
                throw $detail
            }
            Start-Sleep -Milliseconds 5
        }
        if ($null -eq $windowMs -or $null -eq $logElapsedMs) {
            $detail = "Timed out after $TimeoutSeconds seconds waiting for Nova startup (window=$windowMs, firstFrame=$logElapsedMs)."
            $detail += "`n" + (Get-StartupLogTail -DataDir $DataDir)
            throw $detail
        }
        return [pscustomobject]@{
            process_to_window_ms = [Math]::Round($windowMs, 1)
            process_to_first_frame_ms = [Math]::Round($firstFrameTotalMs, 1)
            app_first_frame_ms = [Math]::Round($logElapsedMs, 1)
        }
    } finally {
        if ($process) {
            try {
                if (-not $process.HasExited) {
                    $null = $process.CloseMainWindow()
                    if (-not $process.WaitForExit(5000)) {
                        $process.Kill()
                        $null = $process.WaitForExit(5000)
                    }
                }
            } finally {
                $process.Dispose()
            }
        }
    }
}

function Get-Median {
    param([double[]]$Values)
    if (-not $Values -or $Values.Count -eq 0) {
        return $null
    }
    $sorted = @($Values | Sort-Object)
    $middle = [int][Math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2 -eq 1) {
        return [double]$sorted[$middle]
    }
    return ([double]$sorted[$middle - 1] + [double]$sorted[$middle]) / 2.0
}

$coldResults = @()
for ($index = 0; $index -lt $ColdRuns; $index++) {
    $dir = Join-Path ([System.IO.Path]::GetTempPath()) ("nova-bench-cold-" + [guid]::NewGuid().ToString("N"))
    try {
        Write-Host "Cold startup run $($index + 1)/$ColdRuns (fresh data directory)"
        $coldResults += Measure-NovaStartup -Executable $exe -DataDir $dir
    } finally {
        Remove-TempDir $dir
    }
}

$warmDir = Join-Path ([System.IO.Path]::GetTempPath()) ("nova-bench-warm-" + [guid]::NewGuid().ToString("N"))
$warmResults = @()
try {
    Write-Host "Warmup launch (initializes isolated data directory)"
    $null = Measure-NovaStartup -Executable $exe -DataDir $warmDir
    for ($index = 0; $index -lt $WarmRuns; $index++) {
        Write-Host "Warm startup run $($index + 1)/$WarmRuns"
        $warmResults += Measure-NovaStartup -Executable $exe -DataDir $warmDir
    }
} finally {
    Remove-TempDir $warmDir
}

function New-Summary {
    param([object[]]$Results, [double]$BudgetMs, [string]$BudgetName)
    $firstFrames = @()
    foreach ($result in $Results) {
        $firstFrames += [double]$result.process_to_first_frame_ms
    }
    $median = Get-Median $firstFrames
    return [ordered]@{
        runs = $Results.Count
        process_to_first_frame_ms = $firstFrames
        process_to_window_ms = @($Results | ForEach-Object { $_.process_to_window_ms })
        app_first_frame_ms = @($Results | ForEach-Object { $_.app_first_frame_ms })
        median_ms = if ($null -eq $median) { $null } else { [Math]::Round($median, 1) }
        budget_name = $BudgetName
        budget_ms = $BudgetMs
        within_budget = if ($null -eq $median) { $true } else { $median -le $BudgetMs }
    }
}

$coldSummary = New-Summary -Results $coldResults -BudgetMs $ColdTargetMs -BudgetName "cold_target"
$warmSummary = New-Summary -Results $warmResults -BudgetMs $WarmBudgetMs -BudgetName "warm_budget"

$report = [ordered]@{
    schema_version = 1
    generated_utc = [DateTime]::UtcNow.ToString("o")
    executable = $exe
    os = [Environment]::OSVersion.VersionString
    logical_processors = [Environment]::ProcessorCount
    cold = $coldSummary
    warm = $warmSummary
    passed = ($coldSummary.within_budget -and $warmSummary.within_budget)
}

if ($OutputJson) {
    Write-Utf8File -TargetPath $OutputJson -Content (($report | ConvertTo-Json -Depth 8) + "`n")
}

$markdown = @()
$markdown += "| Mode | Runs | Process to window (median ms) | Process to first frame (median ms) | App first frame (median ms) | Budget (ms) | Status |"
$markdown += "| --- | ---: | ---: | ---: | ---: | ---: | --- |"
foreach ($entry in @(
    @{ Name = "Cold"; Summary = $coldSummary },
    @{ Name = "Warm"; Summary = $warmSummary }
)) {
    $summary = $entry.Summary
    if ($summary.runs -eq 0) {
        $markdown += "| $($entry.Name) | 0 | - | - | - | $($summary.budget_ms) | SKIPPED |"
        continue
    }
    $windowMedian = [Math]::Round((Get-Median @($summary.process_to_window_ms)), 1)
    $appMedian = [Math]::Round((Get-Median @($summary.app_first_frame_ms)), 1)
    $status = if ($summary.within_budget) { "PASS" } else { "FAIL" }
    $markdown += "| $($entry.Name) | $($summary.runs) | $windowMedian | $($summary.median_ms) | $appMedian | $($summary.budget_ms) | $status |"
}
$markdownText = ($markdown -join "`n") + "`n"
if ($OutputMarkdown) {
    Write-Utf8File -TargetPath $OutputMarkdown -Content $markdownText
}

Write-Host ""
Write-Host $markdownText
if ($OutputJson) {
    Write-Host "JSON report: $OutputJson"
}

if (-not $report.passed) {
    $message = "Startup budget exceeded (warm budget $WarmBudgetMs ms, cold target $ColdTargetMs ms)."
    if ($ReportOnly) {
        Write-Warning $message
    } else {
        throw $message
    }
}
