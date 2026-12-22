use super::*;

pub(super) fn document_open_message(
    uri: &str,
    language_id: &str,
    version: i32,
    text: &str,
) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": uri,
                "languageId": language_id,
                "version": version,
                "text": text
            }
        }
    })
}

pub(super) fn document_change_message(uri: &str, version: i32, text: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didChange",
        "params": {
            "textDocument": {"uri": uri, "version": version},
            "contentChanges": [{"text": text}]
        }
    })
}

fn position_at_char_offset(text: &str, offset: usize) -> Position {
    let mut line = 0_u32;
    let mut character = 0_u32;
    for (index, ch) in text.chars().enumerate() {
        if index >= offset {
            break;
        }
        if ch == '\n' {
            line = line.saturating_add(1);
            character = 0;
        } else {
            character = character.saturating_add(ch.len_utf16() as u32);
        }
    }
    Position { line, character }
}

fn byte_index_at_char_offset(text: &str, offset: usize) -> usize {
    text.char_indices()
        .nth(offset)
        .map(|(index, _)| index)
        .unwrap_or(text.len())
}

pub(super) fn incremental_content_change(previous: &str, next: &str) -> Value {
    let previous_chars: Vec<char> = previous.chars().collect();
    let next_chars: Vec<char> = next.chars().collect();
    let mut prefix = 0_usize;
    while prefix < previous_chars.len()
        && prefix < next_chars.len()
        && previous_chars[prefix] == next_chars[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0_usize;
    while suffix < previous_chars.len().saturating_sub(prefix)
        && suffix < next_chars.len().saturating_sub(prefix)
        && previous_chars[previous_chars.len() - 1 - suffix]
            == next_chars[next_chars.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let previous_end = previous_chars.len().saturating_sub(suffix);
    let next_start_byte = byte_index_at_char_offset(next, prefix);
    let next_end_byte = byte_index_at_char_offset(next, next_chars.len().saturating_sub(suffix));
    let inserted = next[next_start_byte..next_end_byte].to_owned();
    let range = if previous_end == previous_chars.len() {
        json!({
            "start": position_json(position_at_char_offset(previous, prefix)),
            "end": position_json(position_at_char_offset(previous, previous_end))
        })
    } else {
        json!({
            "start": position_json(position_at_char_offset(previous, prefix)),
            "end": position_json(position_at_char_offset(previous, previous_end))
        })
    };
    json!({"range": range, "text": inserted})
}

fn position_json(position: Position) -> Value {
    json!({"line": position.line, "character": position.character})
}

pub(super) fn document_incremental_change_message(
    uri: &str,
    version: i32,
    previous: &str,
    next: &str,
) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didChange",
        "params": {
            "textDocument": {"uri": uri, "version": version},
            "contentChanges": [incremental_content_change(previous, next)]
        }
    })
}

pub(super) fn document_close_message(uri: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didClose",
        "params": {"textDocument": {"uri": uri}}
    })
}

pub(super) fn document_save_message(uri: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didSave",
        "params": {"textDocument": {"uri": uri}}
    })
}

pub(super) fn send_request(
    stdin: &mut impl Write,
    id: u64,
    method: &str,
    params: Value,
) -> io::Result<()> {
    send_message(
        stdin,
        &json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}),
    )
}

pub(super) fn send_message(stdin: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    write!(stdin, "Content-Length: {}\r\n\r\n", body.len())?;
    stdin.write_all(&body)?;
    stdin.flush()
}

pub(super) fn read_server_messages(stdout: impl Read, sender: Sender<Result<Value, String>>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut content_length = None;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => {
                    let _ = sender.send(Err("language server closed stdout".to_owned()));
                    return;
                }
                Ok(_) if line == "\r\n" || line == "\n" => break,
                Ok(_) => {
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        content_length = value.trim().parse::<usize>().ok();
                    }
                }
                Err(error) => {
                    let _ = sender.send(Err(format!(
                        "could not read language server header: {error}"
                    )));
                    return;
                }
            }
        }
        let Some(content_length) = content_length else {
            let _ = sender.send(Err(
                "language server sent no Content-Length header".to_owned()
            ));
            return;
        };
        if content_length > 16 * 1024 * 1024 {
            let _ = sender.send(Err("language server message exceeded 16 MiB".to_owned()));
            return;
        }
        let mut body = vec![0; content_length];
        if let Err(error) = reader.read_exact(&mut body) {
            let _ = sender.send(Err(format!(
                "could not read language server message: {error}"
            )));
            return;
        }
        match serde_json::from_slice(&body) {
            Ok(message) => {
                if sender.send(Ok(message)).is_err() {
                    return;
                }
            }
            Err(error) => {
                let _ = sender.send(Err(format!("invalid language server JSON: {error}")));
                return;
            }
        }
    }
}

#[cfg(test)]
pub(super) fn handle_server_message(
    message: &Value,
    stdin: &mut impl Write,
    events: &impl EventSink,
    uri: &str,
    pending: &HashMap<u64, PendingRequest>,
    configuration: &LspConfiguration,
) {
    handle_server_message_with_folders(
        message,
        stdin,
        events,
        uri,
        pending,
        configuration,
        Value::Null,
    );
}

pub(super) fn handle_server_message_with_folders(
    message: &Value,
    stdin: &mut impl Write,
    events: &impl EventSink,
    _uri: &str,
    _pending: &HashMap<u64, PendingRequest>,
    configuration: &LspConfiguration,
    workspace_folders: Value,
) {
    if let Some(method) = message.get("method").and_then(Value::as_str) {
        if let Some(id) = message.get("id") {
            let params = message.get("params").cloned().unwrap_or(Value::Null);
            let result = match method {
                "workspace/configuration" => configuration_result(&params, configuration),
                "workspace/workspaceFolders" => workspace_folders,
                "client/registerCapability"
                | "client/unregisterCapability"
                | "window/workDoneProgress/create"
                | "window/showMessageRequest" => Value::Null,
                "workspace/applyEdit" => json!({"applied": false}),
                _ => Value::Null,
            };
            let _ = send_message(stdin, &json!({"jsonrpc":"2.0", "id":id, "result":result}));
        } else if method == "experimental/serverStatus"
            && let (Some(health), Some(quiescent)) = (
                message["params"]["health"].as_str(),
                message["params"]["quiescent"].as_bool(),
            )
        {
            let _ = events.send(ClientEvent::ServerStatus {
                health: health.to_owned(),
                quiescent,
                message: message["params"]["message"].as_str().map(str::to_owned),
            });
        } else if method == "textDocument/publishDiagnostics"
            && let Some(diagnostic_uri) = message["params"]["uri"].as_str()
        {
            let version = message["params"]["version"]
                .as_i64()
                .and_then(|version| i32::try_from(version).ok());
            let items = message["params"]["diagnostics"]
                .as_array()
                .map(|diagnostics| diagnostics.iter().filter_map(parse_diagnostic).collect())
                .unwrap_or_default();
            let _ = events.send(ClientEvent::Diagnostics {
                uri: diagnostic_uri.to_owned(),
                version,
                items,
            });
        } else if method == "$/progress" {
            let token = match &message["params"]["token"] {
                Value::String(token) => token.clone(),
                Value::Number(token) => token.to_string(),
                _ => return,
            };
            let value = &message["params"]["value"];
            let kind = value.get("kind").and_then(Value::as_str).map(str::to_owned);
            let done = kind.as_deref() == Some("end");
            let _ = events.send(ClientEvent::Progress {
                token,
                kind,
                title: value.get("title").and_then(Value::as_str).map(str::to_owned),
                message: value
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                percentage: value
                    .get("percentage")
                    .and_then(Value::as_u64)
                    .and_then(|percentage| u32::try_from(percentage).ok())
                    .map(|percentage| percentage.min(100)),
                cancellable: value.get("cancellable").and_then(Value::as_bool),
                done,
            });
        } else if matches!(method, "window/logMessage" | "window/showMessage") {
            if let Some(text) = message["params"]["message"].as_str() {
                let _ = events.send(ClientEvent::Log(format!("server: {text}")));
            }
        }
    }
}

pub(super) fn parse_server_capabilities(value: &Value) -> ServerCapabilities {
    let has_provider = |key: &str| {
        value.get(key).is_some_and(|provider| match provider {
            Value::Bool(enabled) => *enabled,
            Value::Object(_) => true,
            Value::Null => false,
            _ => false,
        })
    };
    let mut capabilities = ServerCapabilities {
        completion: has_provider("completionProvider"),
        hover: has_provider("hoverProvider"),
        definition: has_provider("definitionProvider"),
        declaration: has_provider("declarationProvider"),
        implementation: has_provider("implementationProvider"),
        type_definition: has_provider("typeDefinitionProvider"),
        document_highlights: has_provider("documentHighlightProvider"),
        references: has_provider("referencesProvider"),
        rename: has_provider("renameProvider"),
        document_symbols: has_provider("documentSymbolProvider"),
        workspace_symbols: has_provider("workspaceSymbolProvider"),
        code_action: has_provider("codeActionProvider"),
        formatting: has_provider("documentFormattingProvider"),
        range_formatting: has_provider("documentRangeFormattingProvider"),
        on_type_formatting: has_provider("documentOnTypeFormattingProvider"),
        inlay_hints: has_provider("inlayHintProvider"),
        signature_help: has_provider("signatureHelpProvider"),
        semantic_tokens: has_provider("semanticTokensProvider"),
        code_lens: has_provider("codeLensProvider"),
        folding_ranges: has_provider("foldingRangeProvider"),
        document_links: has_provider("documentLinkProvider"),
        call_hierarchy: has_provider("callHierarchyProvider"),
        type_hierarchy: has_provider("typeHierarchyProvider"),
        selection_ranges: has_provider("selectionRangeProvider"),
        pull_diagnostics: has_provider("diagnosticProvider"),
        execute_command: has_provider("executeCommandProvider"),
        workspace_folders: value
            .get("workspace")
            .and_then(|workspace| workspace.get("workspaceFolders"))
            .and_then(|folders| folders.get("supported"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        ..ServerCapabilities::default()
    };
    capabilities.code_action_resolve = value
        .get("codeActionProvider")
        .and_then(|provider| provider.get("resolveProvider"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    capabilities.incremental_sync = match value.get("textDocumentSync") {
        Some(Value::Number(kind)) => kind.as_u64() == Some(2),
        Some(Value::Object(sync)) => sync.get("change").and_then(Value::as_u64) == Some(2),
        _ => false,
    };
    if let Some(legend) = value
        .get("semanticTokensProvider")
        .and_then(|provider| provider.get("legend"))
    {
        capabilities.semantic_token_types = legend
            .get("tokenTypes")
            .and_then(Value::as_array)
            .map(|types| {
                types
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        capabilities.semantic_token_modifiers = legend
            .get("tokenModifiers")
            .and_then(Value::as_array)
            .map(|modifiers| {
                modifiers
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
    }
    capabilities
}

pub(super) fn parse_semantic_tokens(
    result: &Value,
    capabilities: &ServerCapabilities,
) -> Vec<SemanticToken> {
    let Some(data) = result.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut tokens = Vec::new();
    let mut line = 0_u32;
    let mut start = 0_u32;
    for chunk in data.chunks_exact(5) {
        let values: Vec<u32> = chunk
            .iter()
            .map(|value| value.as_u64().and_then(|value| u32::try_from(value).ok()))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        if values.len() != 5 {
            break;
        }
        let delta_line = values[0];
        let delta_start = values[1];
        if delta_line > 0 {
            line = line.saturating_add(delta_line);
            start = delta_start;
        } else {
            start = start.saturating_add(delta_start);
        }
        let token_type = capabilities
            .semantic_token_types
            .get(values[3] as usize)
            .cloned()
            .unwrap_or_else(|| format!("token{}", values[3]));
        let mut modifiers = Vec::new();
        let modifier_bits = values[4];
        for (index, modifier) in capabilities.semantic_token_modifiers.iter().enumerate() {
            if index < 32 && modifier_bits & (1 << index) != 0 {
                modifiers.push(modifier.clone());
            }
        }
        if values[2] > 0 {
            tokens.push(SemanticToken {
                line,
                start,
                length: values[2],
                token_type,
                modifiers,
            });
        }
    }
    tokens
}

pub(super) fn parse_code_lenses(result: &Value) -> Vec<CodeLensItem> {
    let Some(items) = result.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let range = item.get("range").and_then(parse_range)?;
            let command = item.get("command");
            let title = command
                .and_then(|command| command.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let command = command.and_then(|command| {
                let name = command.get("command").and_then(Value::as_str)?.to_owned();
                let arguments = command
                    .get("arguments")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                Some((name, arguments))
            });
            Some(CodeLensItem {
                line: range.start.line,
                start: range.start.character,
                end: range.end.character,
                title,
                command,
            })
        })
        .collect()
}

pub(super) fn parse_folding_ranges(result: &Value) -> Vec<FoldingRangeItem> {
    let Some(items) = result.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let start_line = item.get("startLine")?.as_u64()? as u32;
            let end_line = item.get("endLine")?.as_u64()? as u32;
            Some(FoldingRangeItem {
                start_line,
                end_line,
                kind: item
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("region")
                    .to_owned(),
            })
        })
        .collect()
}

pub(super) fn parse_document_links(result: &Value) -> Vec<DocumentLinkItem> {
    let Some(items) = result.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let range = item.get("range").and_then(parse_range)?;
            Some(DocumentLinkItem {
                start: range.start,
                end: range.end,
                target: item
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                tooltip: item
                    .get("tooltip")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect()
}

fn collect_selection_range(
    value: &Value,
    depth: usize,
    out: &mut Vec<SelectionRangeItem>,
) {
    let Some(range) = value.get("range").and_then(parse_range) else {
        return;
    };
    out.push(SelectionRangeItem {
        start: range.start,
        end: range.end,
        depth,
    });
    if let Some(parent) = value.get("parent") {
        collect_selection_range(parent, depth + 1, out);
    }
}

pub(super) fn parse_selection_ranges(result: &Value) -> Vec<SelectionRangeItem> {
    let Some(items) = result.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        collect_selection_range(item, 0, &mut out);
    }
    out
}

fn parse_hierarchy_item(value: &Value) -> Option<HierarchyItem> {
    let name = value.get("name")?.as_str()?.to_owned();
    let uri = value.get("uri")?.as_str()?.to_owned();
    let range = value
        .get("selectionRange")
        .or_else(|| value.get("range"))
        .and_then(parse_range)?;
    Some(HierarchyItem {
        name,
        kind: symbol_kind_label(&value["kind"]),
        detail: value
            .get("detail")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        uri,
        position: range.start,
        raw: value.clone(),
    })
}

pub(super) fn parse_hierarchy_items(result: &Value) -> Result<Vec<HierarchyItem>, String> {
    if result.is_null() {
        return Ok(Vec::new());
    }
    let items = result
        .as_array()
        .ok_or_else(|| "Invalid hierarchy response".to_owned())?;
    Ok(items.iter().filter_map(parse_hierarchy_item).collect())
}

pub(super) fn parse_hierarchy_calls(result: &Value) -> Result<Vec<HierarchyCall>, String> {
    if result.is_null() {
        return Ok(Vec::new());
    }
    let items = result
        .as_array()
        .ok_or_else(|| "Invalid call hierarchy response".to_owned())?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let from = parse_hierarchy_item(item.get("from")?)?;
            let from_ranges = item
                .get("fromRanges")
                .and_then(Value::as_array)
                .map(|ranges| ranges.iter().filter_map(parse_range).collect())
                .unwrap_or_default();
            Some(HierarchyCall { item: from, from_ranges })
        })
        .collect())
}

pub(super) fn configuration_result(params: &Value, configuration: &LspConfiguration) -> Value {
    let Some(items) = params.get("items").and_then(Value::as_array) else {
        return Value::Array(Vec::new());
    };
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        let section = item.get("section").and_then(Value::as_str);
        values.push(configuration_for_section(section, configuration));
    }
    Value::Array(values)
}

fn configuration_for_section(section: Option<&str>, configuration: &LspConfiguration) -> Value {
    let Some(section) = section else {
        let mut settings = serde_json::Map::new();
        apply_generic_settings(&mut settings, configuration);
        for (key, value) in &configuration.server_settings {
            settings.insert(key.clone(), value.clone());
        }
        return if settings.is_empty() {
            Value::Null
        } else {
            Value::Object(settings)
        };
    };
    if section.contains('.') {
        return lookup_server_setting(&configuration.server_settings, section)
            .cloned()
            .unwrap_or(Value::Null);
    }

    let mut value = generated_configuration(section, configuration);
    if let Some(overrides) = configuration.server_settings.get(section) {
        if value.is_null() {
            value = overrides.clone();
        } else {
            merge_json(&mut value, overrides);
        }
    }
    value
}

fn generated_configuration(section: &str, configuration: &LspConfiguration) -> Value {
    let mut settings = serde_json::Map::new();
    match section {
        "python" => {
            if let Some(environment) = &configuration.python_environment {
                if !environment.interpreter.as_os_str().is_empty() {
                    settings.insert(
                        "pythonPath".to_owned(),
                        json!(environment.interpreter.to_string_lossy()),
                    );
                }
                if let Some(venv_path) = &environment.venv_path {
                    settings.insert("venvPath".to_owned(), json!(venv_path.to_string_lossy()));
                }
            }
            let mut analysis = serde_json::Map::new();
            if let Some(mode) = configuration.type_checking_mode.server_value() {
                analysis.insert("typeCheckingMode".to_owned(), json!(mode));
            }
            if !configuration.extra_paths.is_empty() {
                analysis.insert(
                    "extraPaths".to_owned(),
                    json!(extra_path_strings(configuration)),
                );
            }
            if !analysis.is_empty() {
                settings.insert("analysis".to_owned(), Value::Object(analysis));
            }
        }
        "pyright" => {
            if let Some(mode) = configuration.type_checking_mode.server_value() {
                settings.insert("typeCheckingMode".to_owned(), json!(mode));
            }
        }
        _ => apply_generic_settings(&mut settings, configuration),
    }
    if settings.is_empty() {
        Value::Null
    } else {
        Value::Object(settings)
    }
}

fn apply_generic_settings(
    settings: &mut serde_json::Map<String, Value>,
    configuration: &LspConfiguration,
) {
    if let Some(mode) = configuration.type_checking_mode.server_value() {
        settings.insert("typeCheckingMode".to_owned(), json!(mode));
    }
    if !configuration.extra_paths.is_empty() {
        settings.insert(
            "extraPaths".to_owned(),
            json!(extra_path_strings(configuration)),
        );
    }
}

fn extra_path_strings(configuration: &LspConfiguration) -> Vec<String> {
    configuration
        .extra_paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

fn lookup_server_setting<'a>(
    settings: &'a std::collections::BTreeMap<String, Value>,
    path: &str,
) -> Option<&'a Value> {
    if let Some(value) = settings.get(path) {
        return Some(value);
    }
    let mut segments = path.split('.');
    let first = segments.next()?;
    let mut current = settings.get(first)?;
    for segment in segments {
        current = current.as_object()?.get(segment)?;
    }
    Some(current)
}

fn merge_json(target: &mut Value, source: &Value) {
    match (target, source) {
        (Value::Object(target), Value::Object(source)) => {
            for (key, value) in source {
                match target.get_mut(key) {
                    Some(existing) => merge_json(existing, value),
                    None => {
                        target.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (target, source) => *target = source.clone(),
    }
}

pub(super) fn handle_response(request: PendingRequest, message: &Value, events: &impl EventSink) {
    if let Some(error_value) = message.get("error") {
        let method_not_found = error_is_method_not_found(error_value);
        let error = error_message(error_value);
        match request {
            PendingRequest::Rename(uri, token, version) => {
                let _ = events.send(ClientEvent::Rename {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::References(uri, token, version) => {
                let _ = events.send(ClientEvent::References {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::Format(uri, token, version) => {
                let result = if method_not_found {
                    Ok(Vec::new())
                } else {
                    Err(error)
                };
                let _ = events.send(ClientEvent::Format {
                    uri,
                    token,
                    version,
                    result,
                });
            }
            PendingRequest::OrganizeImports(uri, token, version) => {
                let _ = events.send(ClientEvent::OrganizeImports {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::InlayHints(uri, token, version) => {
                let _ = events.send(ClientEvent::InlayHints {
                    uri,
                    token,
                    version,
                    items: Vec::new(),
                });
            }
            PendingRequest::QuickFix(uri, token, version) => {
                let _ = events.send(ClientEvent::QuickFix {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::CodeActionResolve(uri, token, version) => {
                let _ = events.send(ClientEvent::CodeActionResolved {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::Navigation(uri, kind) => {
                let _ = events.send(ClientEvent::Navigation {
                    uri,
                    kind,
                    location: None,
                });
            }
            PendingRequest::DocumentHighlights(uri, token, version) => {
                let _ = events.send(ClientEvent::DocumentHighlights {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::DocumentSymbols(uri, token, version) => {
                let _ = events.send(ClientEvent::DocumentSymbols {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::WorkspaceSymbols(uri, token) => {
                let _ = events.send(ClientEvent::WorkspaceSymbols {
                    uri,
                    token,
                    result: Err(error),
                });
            }
            PendingRequest::PullDiagnostics(..) => {}
            PendingRequest::SemanticTokens(uri, token, version, _) => {
                let _ = events.send(ClientEvent::SemanticTokens {
                    uri,
                    token,
                    version,
                    items: Vec::new(),
                });
            }
            PendingRequest::CodeLens(uri, token, version) => {
                let _ = events.send(ClientEvent::CodeLens {
                    uri,
                    token,
                    version,
                    items: Vec::new(),
                });
            }
            PendingRequest::FoldingRanges(uri, token, version) => {
                let _ = events.send(ClientEvent::FoldingRanges {
                    uri,
                    token,
                    version,
                    items: Vec::new(),
                });
            }
            PendingRequest::DocumentLinks(uri, token, version) => {
                let _ = events.send(ClientEvent::DocumentLinks {
                    uri,
                    token,
                    version,
                    items: Vec::new(),
                });
            }
            PendingRequest::SelectionRanges(uri, token, version) => {
                let _ = events.send(ClientEvent::SelectionRanges {
                    uri,
                    token,
                    version,
                    items: Vec::new(),
                });
            }
            PendingRequest::CallHierarchyPrepare(uri, token, version) => {
                let _ = events.send(ClientEvent::CallHierarchyPrepared {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::CallHierarchyIncoming(uri, token, version) => {
                let _ = events.send(ClientEvent::CallHierarchyIncoming {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::TypeHierarchyPrepare(uri, token, version) => {
                let _ = events.send(ClientEvent::TypeHierarchyPrepared {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::TypeHierarchySupertypes(uri, token, version) => {
                let _ = events.send(ClientEvent::TypeHierarchySupertypes {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            PendingRequest::ExecuteCommand(uri, token, version) => {
                let _ = events.send(ClientEvent::ExecuteCommand {
                    uri,
                    token,
                    version,
                    result: Err(error),
                });
            }
            _ => {
                let _ = events.send(ClientEvent::Error(error));
            }
        }
        return;
    }
    let result = message.get("result").cloned().unwrap_or(Value::Null);
    match request {
        PendingRequest::Completion(token, uri, version) => {
            let items = parse_completions(&result);
            let _ = events.send(ClientEvent::Completions {
                token,
                uri,
                version,
                items,
            });
        }
        PendingRequest::Hover(token) => {
            let contents = result.get("contents").and_then(markup_text);
            let _ = events.send(ClientEvent::Hover { token, contents });
        }
        PendingRequest::HoverDefinition(token) => {
            let location = parse_location(&result);
            let _ = events.send(ClientEvent::HoverDefinition { token, location });
        }
        PendingRequest::Definition(uri) => {
            let location = parse_location(&result);
            let _ = events.send(ClientEvent::Definition { uri, location });
        }
        PendingRequest::Navigation(uri, kind) => {
            let location = parse_location(&result);
            let _ = events.send(ClientEvent::Navigation {
                uri,
                kind,
                location,
            });
        }
        PendingRequest::DocumentHighlights(uri, token, version) => {
            let result = if result.is_null() {
                Ok(Vec::new())
            } else if let Some(items) = result.as_array() {
                items
                    .iter()
                    .map(|item| {
                        let range = item
                            .get("range")
                            .and_then(parse_range)
                            .ok_or_else(|| "Invalid document highlight range".to_owned())?;
                        let kind = item
                            .get("kind")
                            .and_then(Value::as_u64)
                            .unwrap_or(1)
                            .clamp(1, 3) as u8;
                        Ok(DocumentHighlight {
                            start: range.start,
                            end: range.end,
                            kind,
                        })
                    })
                    .collect()
            } else {
                Err("Invalid document highlights response".to_owned())
            };
            let _ = events.send(ClientEvent::DocumentHighlights {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::References(uri, token, version) => {
            let result = if result.is_null() {
                Ok(Vec::new())
            } else if let Some(items) = result.as_array() {
                items
                    .iter()
                    .map(|item| {
                        parse_location(item).ok_or_else(|| "Invalid reference location".to_owned())
                    })
                    .collect()
            } else {
                Err("Invalid references response".to_owned())
            };
            let _ = events.send(ClientEvent::References {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::Rename(uri, token, version) => {
            let result = parse_workspace_edit(&result);
            let _ = events.send(ClientEvent::Rename {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::Format(uri, token, version) => {
            let result = if result.is_null() || result.as_array().is_some_and(Vec::is_empty) {
                Ok(Vec::new())
            } else {
                parse_workspace_edit(&json!({"changes":{uri.clone():result}}))
            };
            let _ = events.send(ClientEvent::Format {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::OrganizeImports(uri, token, version) => {
            let result = parse_code_actions(&result);
            let _ = events.send(ClientEvent::OrganizeImports {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::InlayHints(uri, token, version) => {
            let items = parse_inlay_hints(&result);
            let _ = events.send(ClientEvent::InlayHints {
                uri,
                token,
                version,
                items,
            });
        }
        PendingRequest::QuickFix(uri, token, version) => {
            let result = parse_code_actions(&result);
            let _ = events.send(ClientEvent::QuickFix {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::CodeActionResolve(uri, token, version) => {
            let result = if let Some(edit) = result.get("edit") {
                parse_workspace_edit(edit)
            } else if result.get("command").is_some() {
                Err("This action runs a command that Nova cannot execute".to_owned())
            } else {
                Err("The language server returned no edits for this action".to_owned())
            };
            let _ = events.send(ClientEvent::CodeActionResolved {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::DocumentSymbols(uri, token, version) => {
            let result = parse_document_symbols(&result, &uri);
            let _ = events.send(ClientEvent::DocumentSymbols {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::WorkspaceSymbols(uri, token) => {
            let result = parse_workspace_symbols(&result);
            let _ = events.send(ClientEvent::WorkspaceSymbols {
                uri,
                token,
                result,
            });
        }
        PendingRequest::SignatureHelp(uri, token) => {
            let contents = parse_signature_help(&result);
            let _ = events.send(ClientEvent::SignatureHelp {
                uri,
                token,
                contents,
            });
        }
        PendingRequest::PullDiagnostics(uri, token, version) => {
            if let Some(items) = parse_pull_diagnostics(&result) {
                let _ = events.send(ClientEvent::PulledDiagnostics {
                    uri,
                    token,
                    version,
                    items,
                });
            }
        }
        PendingRequest::SemanticTokens(uri, token, version, capabilities) => {
            let items = parse_semantic_tokens(&result, &capabilities);
            let _ = events.send(ClientEvent::SemanticTokens {
                uri,
                token,
                version,
                items,
            });
        }
        PendingRequest::CodeLens(uri, token, version) => {
            let items = parse_code_lenses(&result);
            let _ = events.send(ClientEvent::CodeLens {
                uri,
                token,
                version,
                items,
            });
        }
        PendingRequest::FoldingRanges(uri, token, version) => {
            let items = parse_folding_ranges(&result);
            let _ = events.send(ClientEvent::FoldingRanges {
                uri,
                token,
                version,
                items,
            });
        }
        PendingRequest::DocumentLinks(uri, token, version) => {
            let items = parse_document_links(&result);
            let _ = events.send(ClientEvent::DocumentLinks {
                uri,
                token,
                version,
                items,
            });
        }
        PendingRequest::SelectionRanges(uri, token, version) => {
            let items = parse_selection_ranges(&result);
            let _ = events.send(ClientEvent::SelectionRanges {
                uri,
                token,
                version,
                items,
            });
        }
        PendingRequest::CallHierarchyPrepare(uri, token, version) => {
            let result = parse_hierarchy_items(&result);
            let _ = events.send(ClientEvent::CallHierarchyPrepared {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::CallHierarchyIncoming(uri, token, version) => {
            let result = parse_hierarchy_calls(&result);
            let _ = events.send(ClientEvent::CallHierarchyIncoming {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::TypeHierarchyPrepare(uri, token, version) => {
            let result = parse_hierarchy_items(&result);
            let _ = events.send(ClientEvent::TypeHierarchyPrepared {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::TypeHierarchySupertypes(uri, token, version) => {
            let result = parse_hierarchy_items(&result);
            let _ = events.send(ClientEvent::TypeHierarchySupertypes {
                uri,
                token,
                version,
                result,
            });
        }
        PendingRequest::ExecuteCommand(uri, token, version) => {
            let _ = events.send(ClientEvent::ExecuteCommand {
                uri,
                token,
                version,
                result: Ok(()),
            });
        }
    }
}

pub(super) fn parse_pull_diagnostics(result: &Value) -> Option<Vec<Diagnostic>> {
    let items = result.get("items")?.as_array()?;
    Some(items.iter().filter_map(parse_diagnostic).collect())
}

pub(super) fn text_document_position(
    uri: &str,
    position: Position,
    context: Option<Value>,
) -> Value {
    let mut params = json!({
        "textDocument": {"uri": uri},
        "position": {"line": position.line, "character": position.character}
    });
    if let Some(context) = context {
        params["context"] = context;
    }
    params
}

pub(super) fn parse_completions(result: &Value) -> Vec<CompletionItem> {
    let items = result
        .as_array()
        .or_else(|| result.get("items").and_then(Value::as_array));
    items
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let label = item.get("label")?.as_str()?.to_owned();
            let text_edit = item.get("textEdit");
            let insert_text = text_edit
                .and_then(|edit| edit.get("newText"))
                .and_then(Value::as_str)
                .or_else(|| item.get("insertText").and_then(Value::as_str))
                .unwrap_or(&label)
                .to_owned();
            let range = text_edit
                .and_then(|edit| edit.get("range").or_else(|| edit.get("replace")))
                .and_then(parse_range);
            Some(CompletionItem {
                label,
                insert_text,
                filter_text: item
                    .get("filterText")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                edit: range,
            })
        })
        .collect()
}

pub(super) fn filter_completions(items: Vec<CompletionItem>, prefix: &str) -> Vec<CompletionItem> {
    if prefix.is_empty() {
        return items;
    }
    let prefix = prefix.to_lowercase();
    items
        .into_iter()
        .filter(|item| {
            item.filter_text
                .as_deref()
                .unwrap_or(&item.label)
                .to_lowercase()
                .starts_with(&prefix)
        })
        .collect()
}

pub(super) fn parse_diagnostic(value: &Value) -> Option<Diagnostic> {
    let range = value.get("range")?;
    let start = parse_position(range.get("start")?)?;
    let end = parse_position(range.get("end")?)?;
    Some(Diagnostic {
        line: start.line,
        end_line: end.line,
        start: start.character,
        end: end.character,
        severity: value.get("severity").and_then(Value::as_u64).unwrap_or(1) as u32,
        message: value.get("message")?.as_str()?.to_owned(),
        raw: value.clone(),
    })
}

pub(super) fn parse_location(value: &Value) -> Option<Location> {
    let value = value
        .as_array()
        .and_then(|items| items.first())
        .unwrap_or(value);
    let uri = value
        .get("uri")
        .or_else(|| value.get("targetUri"))?
        .as_str()?
        .to_owned();
    let range = value
        .get("range")
        .or_else(|| value.get("targetSelectionRange"))
        .or_else(|| value.get("targetRange"))?;
    Some(Location {
        uri,
        position: parse_position(range.get("start")?)?,
    })
}

pub(super) fn parse_workspace_edit(value: &Value) -> Result<Vec<DocumentEdit>, String> {
    if value.is_null() {
        return Err("The language server could not rename this symbol".to_owned());
    }
    if value
        .get("changeAnnotations")
        .and_then(Value::as_object)
        .is_some_and(|annotations| {
            annotations.values().any(|annotation| {
                annotation.get("needsConfirmation").and_then(Value::as_bool) == Some(true)
            })
        })
    {
        return Err("Rename requires confirmation of unsupported annotated changes".to_owned());
    }
    let mut documents = Vec::new();
    let parse_edits =
        |uri: &str, version: Option<i32>, edits: &Value| -> Result<DocumentEdit, String> {
            let edits = edits
                .as_array()
                .ok_or("Invalid rename edits")?
                .iter()
                .map(|edit| {
                    let range = edit
                        .get("range")
                        .and_then(parse_range)
                        .ok_or("Invalid rename range")?;
                    let text = edit
                        .get("newText")
                        .and_then(Value::as_str)
                        .ok_or("Invalid rename text")?;
                    Ok((range, text.to_owned()))
                })
                .collect::<Result<Vec<_>, &str>>()?;
            Ok(DocumentEdit {
                uri: uri.to_owned(),
                version,
                edits,
            })
        };
    if let Some(changes) = value.get("changes") {
        for (uri, edits) in changes.as_object().ok_or("Invalid rename changes")? {
            documents.push(parse_edits(uri, None, edits)?);
        }
    }
    if let Some(changes) = value.get("documentChanges") {
        for change in changes
            .as_array()
            .ok_or("Invalid rename document changes")?
        {
            let document = change
                .get("textDocument")
                .ok_or("Rename requires unsupported file operations")?;
            let uri = document
                .get("uri")
                .and_then(Value::as_str)
                .ok_or("Invalid rename document URI")?;
            let version = match document.get("version") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    i32::try_from(value.as_i64().ok_or("Invalid rename version")?)
                        .map_err(|_| "Invalid rename version")?,
                ),
            };
            documents.push(parse_edits(
                uri,
                version,
                change.get("edits").ok_or("Missing rename edits")?,
            )?);
        }
    }
    if documents.is_empty() {
        return Err("The language server returned no rename edits".to_owned());
    }
    Ok(documents)
}

pub(super) fn parse_code_actions(value: &Value) -> Result<Vec<CodeAction>, String> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    value
        .as_array()
        .ok_or_else(|| "Invalid code action response".to_owned())?
        .iter()
        .map(|action| {
            let title = action
                .get("title")
                .and_then(Value::as_str)
                .ok_or_else(|| "Code action has no title".to_owned())?
                .to_owned();
            let kind = action
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let resolvable = action.get("edit").is_none()
                && action.get("disabled").is_none()
                && action.get("data").is_some();
            let edits = if let Some(disabled) = action.get("disabled") {
                Err(disabled
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("Action disabled")
                    .to_owned())
            } else if let Some(edit) = action.get("edit") {
                parse_workspace_edit(edit)
            } else if resolvable {
                Err("Resolving code action...".to_owned())
            } else if action.get("command").is_some() {
                Err("Command-based actions are not supported".to_owned())
            } else {
                Err("This action has no edits".to_owned())
            };
            Ok(CodeAction {
                title,
                kind,
                edits,
                resolvable,
                raw: action.clone(),
            })
        })
        .collect()
}

pub(super) fn parse_inlay_hints(value: &Value) -> Vec<InlayHint> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let position = parse_position(item.get("position")?)?;
            let label = match item.get("label")? {
                Value::String(text) => text.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(|part| part.get("value").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(""),
                _ => return None,
            };
            if label.trim().is_empty() {
                return None;
            }
            Some(InlayHint {
                line: position.line,
                character: position.character,
                label,
                kind: item.get("kind").and_then(Value::as_u64).unwrap_or(0) as u32,
                padding_left: item
                    .get("paddingLeft")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                padding_right: item
                    .get("paddingRight")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

fn symbol_kind_label(value: &Value) -> String {
    match value.as_u64().unwrap_or(0) {
        1 => "File",
        2 => "Module",
        3 => "Namespace",
        4 => "Package",
        5 => "Class",
        6 => "Method",
        7 => "Property",
        8 => "Field",
        9 => "Constructor",
        10 => "Enum",
        11 => "Interface",
        12 => "Function",
        13 => "Variable",
        14 => "Constant",
        15 => "String",
        16 => "Number",
        17 => "Boolean",
        18 => "Array",
        19 => "Object",
        20 => "Key",
        21 => "Null",
        22 => "EnumMember",
        23 => "Struct",
        24 => "Event",
        25 => "Operator",
        26 => "TypeParameter",
        _ => "Symbol",
    }
    .to_owned()
}

fn collect_document_symbol(item: &Value, uri: &str, depth: usize, out: &mut Vec<SymbolItem>) {
    if let Some(location) = item.get("location").and_then(parse_location) {
        if let Some(name) = item.get("name").and_then(Value::as_str) {
            out.push(SymbolItem {
                name: name.to_owned(),
                detail: item
                    .get("detail")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                kind: symbol_kind_label(&item["kind"]),
                container: item
                    .get("containerName")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                location,
                depth,
            });
        }
        return;
    }
    let Some(name) = item.get("name").and_then(Value::as_str) else {
        return;
    };
    let position = item
        .get("selectionRange")
        .or_else(|| item.get("range"))
        .and_then(|range| range.get("start"))
        .and_then(parse_position);
    if let Some(position) = position {
        out.push(SymbolItem {
            name: name.to_owned(),
            detail: item
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            kind: symbol_kind_label(&item["kind"]),
            container: String::new(),
            location: Location {
                uri: uri.to_owned(),
                position,
            },
            depth,
        });
    }
    if let Some(children) = item.get("children").and_then(Value::as_array) {
        for child in children {
            collect_document_symbol(child, uri, depth + 1, out);
        }
    }
}

pub(super) fn parse_document_symbols(value: &Value, uri: &str) -> Result<Vec<SymbolItem>, String> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let items = value
        .as_array()
        .ok_or_else(|| "Invalid document symbols response".to_owned())?;
    let mut symbols = Vec::new();
    for item in items {
        collect_document_symbol(item, uri, 0, &mut symbols);
    }
    Ok(symbols)
}

pub(super) fn parse_workspace_symbols(value: &Value) -> Result<Vec<SymbolItem>, String> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let items = value
        .as_array()
        .ok_or_else(|| "Invalid workspace symbols response".to_owned())?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_owned();
            let location = parse_location(item.get("location")?)?;
            Some(SymbolItem {
                detail: item
                    .get("detail")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                name,
                kind: symbol_kind_label(&item["kind"]),
                container: item
                    .get("containerName")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                location,
                depth: 0,
            })
        })
        .collect())
}

pub(super) fn parse_signature_help(result: &Value) -> Option<SignatureHelp> {
    let signatures = result.get("signatures")?.as_array()?;
    let active = result
        .get("activeSignature")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let active = if active < signatures.len() { active } else { 0 };
    let signature = signatures.get(active)?;
    let label = signature.get("label")?.as_str()?.to_owned();
    let documentation = signature.get("documentation").and_then(markup_text);
    let active_parameter = signature
        .get("activeParameter")
        .and_then(Value::as_u64)
        .or_else(|| result.get("activeParameter").and_then(Value::as_u64))
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(0);
    let parameter = signature
        .get("parameters")
        .and_then(Value::as_array)
        .and_then(|parameters| parameters.get(active_parameter));
    let active_range = parameter
        .and_then(|parameter| parameter.get("label"))
        .and_then(|parameter_label| match parameter_label {
            Value::String(text) if !text.is_empty() => label
                .find(text.as_str())
                .map(|start| start..start + text.len()),
            Value::Array(offsets) if offsets.len() == 2 => {
                let start = utf16_offset_to_byte(&label, offsets[0].as_u64()?)?;
                let end = utf16_offset_to_byte(&label, offsets[1].as_u64()?)?;
                (start < end).then_some(start..end)
            }
            _ => None,
        });
    Some(SignatureHelp {
        label,
        active_range,
        documentation,
        parameter_documentation: parameter
            .and_then(|parameter| parameter.get("documentation"))
            .and_then(markup_text),
        active_signature: active,
        signature_count: signatures.len(),
    })
}

pub(super) fn utf16_offset_to_byte(text: &str, target: u64) -> Option<usize> {
    let mut offset = 0u64;
    for (byte, ch) in text.char_indices() {
        if offset == target {
            return Some(byte);
        }
        offset += ch.len_utf16() as u64;
        if offset > target {
            return None;
        }
    }
    (offset == target).then_some(text.len())
}

pub(super) fn markup_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Object(object) => object
            .get("value")
            .and_then(Value::as_str)
            .map(str::to_owned),
        Value::Array(values) => {
            let texts: Vec<String> = values.iter().filter_map(markup_text).collect();
            (!texts.is_empty()).then(|| texts.join("\n"))
        }
        _ => None,
    }
}

pub(super) fn parse_position(value: &Value) -> Option<Position> {
    Some(Position {
        line: u32::try_from(value.get("line")?.as_u64()?).ok()?,
        character: u32::try_from(value.get("character")?.as_u64()?).ok()?,
    })
}

pub(super) fn parse_range(value: &Value) -> Option<TextEditRange> {
    Some(TextEditRange {
        start: parse_position(value.get("start")?)?,
        end: parse_position(value.get("end")?)?,
    })
}

pub(super) fn error_message(value: &Value) -> String {
    value
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("language server request failed")
        .to_owned()
}

fn error_is_method_not_found(value: &Value) -> bool {
    value.get("code").and_then(Value::as_i64) == Some(-32601)
        || value
            .get("message")
            .and_then(Value::as_str)
            .is_some_and(|message| message.starts_with("Unhandled method textDocument/"))
}
