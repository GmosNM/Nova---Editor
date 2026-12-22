function Resolve-NovaNodeExecutable {
    param([string]$NodePath = "")
    $candidate = $null
    if (-not [string]::IsNullOrWhiteSpace($NodePath)) {
        $candidate = (Resolve-Path -LiteralPath $NodePath).Path
        if (Test-Path -LiteralPath $candidate -PathType Container) {
            $candidate = Join-Path $candidate "node.exe"
        }
    } elseif (-not [string]::IsNullOrWhiteSpace($env:NOVA_NODE)) {
        $candidate = $env:NOVA_NODE.Trim()
    } else {
        $command = Get-Command node.exe -ErrorAction SilentlyContinue
        if (-not $command) {
            $command = Get-Command node -ErrorAction SilentlyContinue
        }
        if ($command) {
            $candidate = $command.Source
        }
    }
    if ([string]::IsNullOrWhiteSpace($candidate) -or -not (Test-Path -LiteralPath $candidate -PathType Leaf)) {
        throw "Node.js runtime not found. Install Node.js LTS, set NOVA_NODE, or pass -NodePath <node.exe>."
    }
    $candidate = (Resolve-Path -LiteralPath $candidate).Path
    try {
        $execPath = & $candidate -p "process.execPath" 2>$null
        if ($LASTEXITCODE -eq 0 -and $execPath) {
            $resolved = (($execPath | Select-Object -First 1).ToString()).Trim()
            if ($resolved -and (Test-Path -LiteralPath $resolved -PathType Leaf)) {
                $candidate = (Resolve-Path -LiteralPath $resolved).Path
            }
        }
    } catch {
    }
    return $candidate
}

function Add-NovaNodePayload {
    param(
        [Parameter(Mandatory = $true)][string]$ExePath,
        [Parameter(Mandatory = $true)][string]$NodeExePath
    )
    if (-not [BitConverter]::IsLittleEndian) {
        throw "Embedded Node.js payload requires a little-endian build host"
    }
    $exeFull = (Resolve-Path -LiteralPath $ExePath).Path
    $nodeFull = (Resolve-Path -LiteralPath $NodeExePath).Path
    if (-not (Test-Path -LiteralPath $nodeFull -PathType Leaf)) {
        throw "Node executable not found: $nodeFull"
    }
    $existing = [System.IO.File]::OpenRead($exeFull)
    try {
        if ($existing.Length -ge 8) {
            [void]$existing.Seek(-8, [System.IO.SeekOrigin]::End)
            $magicBuffer = New-Object byte[] 8
            if ($existing.Read($magicBuffer, 0, 8) -eq 8 -and
                [System.Text.Encoding]::ASCII.GetString($magicBuffer) -eq "NOVAPL01") {
                throw "$exeFull already contains an embedded Node.js payload"
            }
        }
    } finally {
        $existing.Dispose()
    }
    $exeStream = [System.IO.File]::Open(
        $exeFull,
        [System.IO.FileMode]::Append,
        [System.IO.FileAccess]::Write,
        [System.IO.FileShare]::Read
    )
    try {
        $start = $exeStream.Position
        $nodeStream = [System.IO.File]::OpenRead($nodeFull)
        try {
            $nodeLength = [int64]$nodeStream.Length
            if ($nodeLength -le 0) {
                throw "Node executable is empty: $nodeFull"
            }
            $sha = [System.Security.Cryptography.SHA256]::Create()
            try {
                $hashBytes = $sha.ComputeHash($nodeStream)
            } finally {
                $sha.Dispose()
            }
            [void]$nodeStream.Seek(0, [System.IO.SeekOrigin]::Begin)
            $deflate = New-Object System.IO.Compression.DeflateStream(
                $exeStream,
                [System.IO.Compression.CompressionLevel]::Optimal,
                $true
            )
            try {
                $nodeStream.CopyTo($deflate)
                $deflate.Flush()
            } finally {
                $deflate.Dispose()
            }
        } finally {
            $nodeStream.Dispose()
        }
        $compressedLength = [int64]($exeStream.Position - $start)
        $trailer = New-Object byte[] 56
        [BitConverter]::GetBytes($compressedLength).CopyTo($trailer, 0)
        [BitConverter]::GetBytes([int64]$nodeLength).CopyTo($trailer, 8)
        [Array]::Copy($hashBytes, 0, $trailer, 16, 32)
        $magic = [System.Text.Encoding]::ASCII.GetBytes("NOVAPL01")
        [Array]::Copy($magic, 0, $trailer, 48, 8)
        $exeStream.Write($trailer, 0, $trailer.Length)
        $exeStream.Flush($true)
    } finally {
        $exeStream.Dispose()
    }
    return [pscustomobject]@{
        NodePath = $nodeFull
        OriginalBytes = $nodeLength
        CompressedBytes = $compressedLength
        Sha256 = ([BitConverter]::ToString($hashBytes)).Replace("-", "").ToLowerInvariant()
    }
}
