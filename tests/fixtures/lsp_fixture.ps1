param(
    [Parameter(Mandatory = $true)][string]$LogPath,
    [string]$Mode = 'full'
)

$ErrorActionPreference = 'Stop'
$utf8 = New-Object System.Text.UTF8Encoding($false)
$stdin = [Console]::OpenStandardInput()
$stdout = [Console]::OpenStandardOutput()

function Read-Message($stream) {
    $headers = @{}
    while ($true) {
        $line = ''
        while ($true) {
            $value = $stream.ReadByte()
            if ($value -lt 0) { return $null }
            if ($value -eq 10) { break }
            if ($value -ne 13) { $line += [char]$value }
        }
        if ($line -eq '') { break }
        $parts = $line.Split(':', 2)
        if ($parts.Length -eq 2) {
            $headers[$parts[0].Trim().ToLowerInvariant()] = $parts[1].Trim()
        }
    }
    if (-not $headers.ContainsKey('content-length')) { return $null }
    $length = [int]$headers['content-length']
    $buffer = New-Object byte[] $length
    $read = 0
    while ($read -lt $length) {
        $count = $stream.Read($buffer, $read, $length - $read)
        if ($count -le 0) { return $null }
        $read += $count
    }
    return $utf8.GetString($buffer)
}

function Send-Message($message) {
    $json = $message | ConvertTo-Json -Depth 30 -Compress
    $body = $utf8.GetBytes($json)
    $headerText = "Content-Length: $($body.Length)`r`n`r`n"
    $header = [Text.Encoding]::ASCII.GetBytes($headerText)
    $stdout.Write($header, 0, $header.Length)
    $stdout.Write($body, 0, $body.Length)
    $stdout.Flush()
}

function Send-Response($id, $result) {
    Send-Message @{ jsonrpc = '2.0'; id = $id; result = $result }
}

function Send-Notification($method, $params) {
    Send-Message @{ jsonrpc = '2.0'; method = $method; params = $params }
}

function Range($startLine, $startChar, $endLine, $endChar) {
    return @{
        start = @{ line = $startLine; character = $startChar }
        end = @{ line = $endLine; character = $endChar }
    }
}

function Edit($startLine, $startChar, $endLine, $endChar, $text) {
    return @{ range = (Range $startLine $startChar $endLine $endChar); newText = $text }
}

function Changes($uri, $edits) {
    return @{ changes = @{ $uri = @($edits) } }
}

function FixtureDiagnostics($uri) {
    if ($Mode -eq 'core') {
        return @(
            @{
                range = (Range 0 3 0 10)
                severity = 1
                code = 'CORE1'
                source = 'fixture-core'
                message = 'core diagnostic'
            }
        )
    }
    if ($Mode -eq 'secondary') {
        return @(
            @{
                range = (Range 1 4 1 9)
                severity = 2
                code = 'SEC1'
                source = 'fixture-secondary'
                message = 'secondary diagnostic'
            }
        )
    }
    $first = @{
        range = (Range 0 3 1 3)
        severity = 1
        code = 'E001'
        source = 'fixture-ls'
        tags = @(1)
        message = "mismatched types`nexpected u32"
        relatedInformation = @(
            @{
                location = @{ uri = $uri; range = (Range 0 3 0 10) }
                message = 'declared here'
            }
        )
    }
    $second = @{
        range = (Range 1 4 1 9)
        severity = 2
        code = 'W002'
        source = 'linter'
        tags = @(2)
        message = 'unused variable'
    }
    $third = @{
        range = (Range 1 12 1 13)
        severity = 3
        code = 'H003'
        source = 'fixture-ls'
        message = 'inferred type'
    }
    return @($first, $second, $third)
}

$documentUri = ''
$documentVersion = 0
$documentText = ''
$sessionLog = $LogPath

while ($true) {
    $raw = Read-Message $stdin
    if ($null -eq $raw) { break }
    [IO.File]::AppendAllText($sessionLog, $raw + "`n", $utf8)
    $message = $raw | ConvertFrom-Json
    $method = $message.method
    $id = $message.id

    if (-not $method) {
        continue
    }

    switch ($method) {
        'initialize' {
            $capabilities = @{
                textDocumentSync = @{ openClose = $true; change = 2; save = @{ includeText = $false } }
                completionProvider = @{ triggerCharacters = @('.') }
                hoverProvider = $true
                definitionProvider = $true
                referencesProvider = $true
                renameProvider = $true
                documentSymbolProvider = $true
                workspaceSymbolProvider = $true
                codeActionProvider = @{
                    codeActionKinds = @('quickfix', 'refactor.extract', 'source.organizeImports', 'source.fixAll')
                    resolveProvider = $true
                }
                documentFormattingProvider = $true
                documentRangeFormattingProvider = $true
                documentOnTypeFormattingProvider = @{ firstTriggerCharacter = ';' }
                inlayHintProvider = $true
                signatureHelpProvider = @{ triggerCharacters = @('(') }
                semanticTokensProvider = @{
                    legend = @{
                        tokenTypes = @('keyword', 'function', 'variable', 'string', 'number')
                        tokenModifiers = @('declaration', 'definition', 'readonly')
                    }
                    full = $true
                }
                codeLensProvider = @{ resolveProvider = $false }
                foldingRangeProvider = $true
                documentLinkProvider = @{ resolveProvider = $false }
                callHierarchyProvider = $true
                typeHierarchyProvider = $true
                selectionRangeProvider = $true
                diagnosticProvider = @{ interFileDependencies = $false; workspaceDiagnostics = $false }
                executeCommandProvider = @{ commands = @('fixture.run') }
                workspace = @{ workspaceFolders = @{ supported = $true } }
            }
            if ($Mode -eq 'core') {
                $capabilities.Remove('completionProvider')
                $capabilities.Remove('documentFormattingProvider')
                $capabilities.Remove('documentRangeFormattingProvider')
                $capabilities.Remove('documentOnTypeFormattingProvider')
                $capabilities.Remove('semanticTokensProvider')
            } elseif ($Mode -eq 'secondary') {
                $capabilities = @{
                    textDocumentSync = @{ openClose = $true; change = 2; save = @{ includeText = $false } }
                    completionProvider = @{ triggerCharacters = @('.') }
                    documentFormattingProvider = $true
                    documentRangeFormattingProvider = $true
                    documentOnTypeFormattingProvider = @{ firstTriggerCharacter = ';' }
                    diagnosticProvider = @{ interFileDependencies = $false; workspaceDiagnostics = $false }
                    workspace = @{ workspaceFolders = @{ supported = $true } }
                }
            }
            Send-Notification '$/progress' @{
                token = 'fixture-index'
                value = @{ kind = 'begin'; title = 'Indexing fixture'; message = 'Starting'; percentage = 0; cancellable = $true }
            }
            Send-Response $id @{ capabilities = $capabilities }
            Send-Notification 'window/logMessage' @{ type = 3; message = 'fixture ready' }
        }
        'initialized' {
            Send-Message @{
                jsonrpc = '2.0'
                id = 'cfg-1'
                method = 'workspace/configuration'
                params = @{ items = @(@{ section = 'fixture' }) }
            }
        }
        'textDocument/didOpen' {
            $documentUri = $message.params.textDocument.uri
            $documentVersion = [int]$message.params.textDocument.version
            $documentText = $message.params.textDocument.text
            Send-Notification 'textDocument/publishDiagnostics' @{
                uri = $documentUri
                version = $documentVersion
                diagnostics = @(FixtureDiagnostics $documentUri)
            }
            Send-Notification '$/progress' @{
                token = 'fixture-index'
                value = @{ kind = 'report'; title = 'Indexing fixture'; message = 'Scanning'; percentage = 40; cancellable = $true }
            }
        }
        'textDocument/didChange' {
            $changes = @($message.params.contentChanges)
            $documentVersion = [int]$message.params.textDocument.version
            foreach ($change in $changes) {
                if ($change.PSObject.Properties.Name -contains 'range' -and $change.range) {
                    $lines = $documentText -split "`n", -1
                    $startLine = [int]$change.range.start.line
                    $startChar = [int]$change.range.start.character
                    $endLine = [int]$change.range.end.line
                    $endChar = [int]$change.range.end.character
                    if ($lines.Length -gt $startLine -and $lines.Length -gt $endLine) {
                        $prefix = $lines[$startLine].Substring(0, [Math]::Min($startChar, $lines[$startLine].Length))
                        $suffix = if ($startLine -eq $endLine) {
                            $lines[$endLine].Substring([Math]::Min($endChar, $lines[$endLine].Length))
                        } else {
                            $lines[$endLine].Substring([Math]::Min($endChar, $lines[$endLine].Length))
                        }
                        $before = if ($startLine -gt 0) { ($lines[0..($startLine - 1)] -join "`n") + "`n" } else { '' }
                        if ($startLine -eq $endLine) {
                            $afterLines = if ($endLine -lt ($lines.Length - 1)) { $lines[($endLine + 1)..($lines.Length - 1)] } else { @() }
                            $replacement = $prefix + [string]$change.text + $suffix
                            $updated = $replacement + $(if ($afterLines.Length -gt 0) { "`n" + ($afterLines -join "`n") } else { '' })
                            $documentText = $before + $updated
                        } else {
                            $afterLines = if ($endLine -lt ($lines.Length - 1)) { $lines[($endLine + 1)..($lines.Length - 1)] } else { @() }
                            $updated = $prefix + [string]$change.text + $suffix
                            $documentText = $before + $updated + $(if ($afterLines.Length -gt 0) { "`n" + ($afterLines -join "`n") } else { '' })
                        }
                    }
                } else {
                    $documentText = [string]$change.text
                }
            }
            Send-Notification 'textDocument/publishDiagnostics' @{
                uri = $documentUri
                version = $documentVersion
                diagnostics = @(FixtureDiagnostics $documentUri)
            }
        }
        'textDocument/didSave' {
            Send-Notification '$/progress' @{
                token = 'fixture-index'
                value = @{ kind = 'end'; title = 'Indexing fixture'; message = 'Done'; percentage = 100 }
            }
            Send-Notification 'experimental/serverStatus' @{ health = 'ok'; quiescent = $true; message = 'fixture indexed' }
        }
        'textDocument/didClose' {
        }
        'textDocument/completion' {
            if ($Mode -eq 'secondary') {
                Send-Response $id @{
                    isIncomplete = $false
                    items = @(
                        @{ label = 'secondary_fn'; kind = 3; detail = 'fn secondary_fn()'; insertText = 'secondary_fn'; sortText = 'a' },
                        @{ label = 'secondary_value'; kind = 6; detail = 'let secondary_value'; insertText = 'secondary_value'; sortText = 'b' }
                    )
                }
            } else {
                Send-Response $id @{
                    isIncomplete = $false
                    items = @(
                        @{ label = 'fixture_fn'; kind = 3; detail = 'fn fixture_fn()'; insertText = 'fixture_fn'; sortText = 'a' },
                        @{ label = 'fixture_value'; kind = 6; detail = 'let fixture_value'; insertText = 'fixture_value'; sortText = 'b' }
                    )
                }
            }
        }
        'textDocument/hover' {
            Start-Sleep -Milliseconds 250
            if ($Mode -eq 'core') {
                Send-Response $id @{
                    contents = @{ kind = 'markdown'; value = 'Core hover: fn fixture().' }
                }
            } else {
                Send-Response $id @{
                    contents = @{ kind = 'markdown'; value = 'Fixture hover: fn fixture().' }
                }
            }
        }
        'textDocument/definition' {
            Send-Response $id @{ uri = $documentUri; range = (Range 1 4 1 9) }
        }
        'textDocument/references' {
            Send-Response $id @(
                @{ uri = $documentUri; range = (Range 0 3 0 10) },
                @{ uri = $documentUri; range = (Range 1 4 1 9) }
            )
        }
        'textDocument/rename' {
            Send-Response $id (Changes $documentUri (Edit 0 3 0 10 ([string]$message.params.newName)))
        }
        'textDocument/formatting' {
            if ($Mode -eq 'secondary') {
                Send-Response $id @((Edit 0 0 0 4 'secondary-formatted'))
            } else {
                Send-Response $id @((Edit 0 0 0 4 'formatted'))
            }
        }
        'textDocument/rangeFormatting' {
            if ($Mode -eq 'secondary') {
                Send-Response $id @((Edit 0 0 0 4 'secondary-range-formatted'))
            } else {
                Send-Response $id @((Edit 0 0 0 4 'range-formatted'))
            }
        }
        'textDocument/onTypeFormatting' {
            if ($Mode -eq 'secondary') {
                Send-Response $id @((Edit 0 0 0 4 'secondary-typed-format'))
            } else {
                Send-Response $id @((Edit 0 0 0 4 'typed-format'))
            }
        }
        'textDocument/codeAction' {
            $only = @()
            if ($message.params.context -and $message.params.context.only) {
                $only = @($message.params.context.only)
            }
            if ($only -contains 'source.organizeImports') {
                Send-Response $id @(
                    @{ title = 'Organize imports'; kind = 'source.organizeImports'; edit = (Changes $documentUri (Edit 0 0 0 4 'organized')) }
                )
            } elseif ($only -contains 'source.fixAll') {
                Send-Response $id @(
                    @{ title = 'Fix all'; kind = 'source.fixAll'; edit = (Changes $documentUri (Edit 0 0 0 4 'fixed-all')) }
                )
            } elseif ($only -contains 'refactor.extract') {
                Send-Response $id @(
                    @{ title = 'Extract function'; kind = 'refactor.extract'; data = @{ action = 'extract' } }
                )
            } else {
                Send-Response $id @(
                    @{ title = 'Fix E001'; kind = 'quickfix'; edit = (Changes $documentUri (Edit 0 0 0 4 'fixed')) },
                    @{ title = 'Resolve fixture action'; kind = 'quickfix'; data = @{ action = 'resolve' } }
                )
            }
        }
        'codeAction/resolve' {
            $resolved = @{
                title = [string]$message.params.title
                kind = 'quickfix'
                data = $message.params.data
                edit = (Changes $documentUri (Edit 0 0 0 4 'resolved'))
            }
            Send-Response $id $resolved
        }
        'textDocument/inlayHint' {
            Send-Response $id @(
                @{ position = @{ line = 1; character = 11 }; label = ': i32'; kind = 1; paddingLeft = $true }
            )
        }
        'textDocument/documentSymbol' {
            Send-Response $id @(
                @{
                    name = 'fixture'
                    kind = 12
                    detail = 'fn fixture()'
                    range = (Range 0 0 0 16)
                    selectionRange = (Range 0 3 0 10)
                    children = @()
                }
            )
        }
        'workspace/symbol' {
            Send-Response $id @(
                @{
                    name = 'fixture'
                    kind = 12
                    containerName = 'main'
                    location = @{ uri = $documentUri; range = (Range 0 3 0 10) }
                }
            )
        }
        'textDocument/signatureHelp' {
            Send-Response $id @{
                signatures = @(
                    @{
                        label = 'fn fixture(value: i32)'
                        documentation = 'fixture doc'
                        parameters = @(@{ label = 'value: i32'; documentation = 'the value' })
                    }
                )
                activeSignature = 0
                activeParameter = 0
            }
        }
        'textDocument/semanticTokens/full' {
            Send-Response $id @{ data = @(0, 3, 2, 0, 1, 0, 4, 7, 1, 0, 1, 0, 3, 2, 2) }
        }
        'textDocument/codeLens' {
            Send-Response $id @(
                @{
                    range = (Range 0 3 0 10)
                    command = @{ title = '1 reference'; command = 'fixture.run'; arguments = @() }
                }
            )
        }
        'textDocument/foldingRange' {
            Send-Response $id @(@{ startLine = 0; endLine = 1; kind = 'region' })
        }
        'textDocument/documentLink' {
            Send-Response $id @(
                @{
                    range = (Range 0 0 0 2)
                    target = 'https://example.com/fixture'
                    tooltip = 'fixture link'
                }
            )
        }
        'textDocument/selectionRange' {
            Send-Response $id @(
                @{
                    range = (Range 0 0 0 16)
                    parent = @{
                        range = (Range 0 0 0 10)
                        parent = @{ range = (Range 0 3 0 10) }
                    }
                }
            )
        }
        'textDocument/prepareCallHierarchy' {
            $item = @{
                name = 'fixture'
                kind = 12
                detail = 'fn fixture()'
                uri = $documentUri
                range = (Range 0 0 0 16)
                selectionRange = (Range 0 3 0 10)
            }
            Send-Response $id @($item)
        }
        'callHierarchy/incomingCalls' {
            $from = @{
                name = 'caller'
                kind = 12
                detail = 'fn caller()'
                uri = $documentUri
                range = (Range 1 0 1 13)
                selectionRange = (Range 1 3 1 9)
            }
            Send-Response $id @(
                @{ from = $from; fromRanges = @((Range 1 0 1 6)) }
            )
        }
        'textDocument/prepareTypeHierarchy' {
            $item = @{
                name = 'Fixture'
                kind = 5
                detail = 'struct Fixture'
                uri = $documentUri
                range = (Range 0 0 0 16)
                selectionRange = (Range 0 3 0 10)
            }
            Send-Response $id @($item)
        }
        'typeHierarchy/supertypes' {
            Send-Response $id @(
                @{
                    name = 'Base'
                    kind = 5
                    detail = 'trait Base'
                    uri = $documentUri
                    range = (Range 0 0 0 16)
                    selectionRange = (Range 0 3 0 10)
                }
            )
        }
        'textDocument/diagnostic' {
            Send-Response $id @{ kind = 'full'; items = @(FixtureDiagnostics $documentUri) }
        }
        'workspace/executeCommand' {
            Send-Response $id $null
        }
        'shutdown' {
            Send-Response $id $null
        }
        'exit' {
            break
        }
        default {
            if ($id) {
                Send-Response $id $null
            }
        }
    }
}
