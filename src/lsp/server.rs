use super::protocol::*;
use super::*;

pub(super) fn install_command(language: &str) -> Option<&'static str> {
    match language {
        "bash" => Some("npm install -g bash-language-server"),
        "c" | "cpp" => Some("winget install LLVM.LLVM"),
        "csharp" => Some("dotnet tool install --global csharp-ls"),
        "css" | "html" | "json" => Some("npm install -g vscode-langservers-extracted"),
        "go" => Some("go install golang.org/x/tools/gopls@latest"),
        "javascript" | "typescript" | "tsx" => {
            Some("npm install -g typescript typescript-language-server")
        }
        "php" => Some("npm install -g intelephense"),
        "python" => Some("npm install -g pyright"),
        "ruby" => Some("gem install solargraph"),
        "rust" => Some("rustup component add rust-analyzer"),
        "toml" => Some("cargo install taplo-cli --locked"),
        "yaml" => Some("npm install -g yaml-language-server"),
        "powershell" => Some("cargo install pwsh-lsp"),
        _ => None,
    }
}

pub(super) fn server_spec(
    language: &str,
) -> Option<(&'static str, &'static [ServerCommand], &'static str)> {
    const BASH: &[ServerCommand] = &[ServerCommand {
        program: "bash-language-server.cmd",
        args: &["start"],
    }];
    const C: &[ServerCommand] = &[ServerCommand {
        program: "clangd.exe",
        args: &[],
    }];
    const CPP: &[ServerCommand] = &[ServerCommand {
        program: "clangd.exe",
        args: &[],
    }];
    const CSHARP: &[ServerCommand] = &[
        ServerCommand {
            program: "csharp-ls.exe",
            args: &[],
        },
        ServerCommand {
            program: "OmniSharp.exe",
            args: &["--languageserver"],
        },
    ];
    const CSS: &[ServerCommand] = &[ServerCommand {
        program: "vscode-css-language-server.cmd",
        args: &["--stdio"],
    }];
    const DART: &[ServerCommand] = &[ServerCommand {
        program: "dart.exe",
        args: &["language-server", "--protocol=lsp"],
    }];
    const GO: &[ServerCommand] = &[ServerCommand {
        program: "gopls.exe",
        args: &["serve"],
    }];
    const HTML: &[ServerCommand] = &[ServerCommand {
        program: "vscode-html-language-server.cmd",
        args: &["--stdio"],
    }];
    const JAVA: &[ServerCommand] = &[ServerCommand {
        program: "jdtls.cmd",
        args: &[],
    }];
    const JAVASCRIPT: &[ServerCommand] = &[
        ServerCommand {
            program: "typescript-language-server.cmd",
            args: &["--stdio"],
        },
        ServerCommand {
            program: "vtsls.cmd",
            args: &["--stdio"],
        },
    ];
    const JSON: &[ServerCommand] = &[ServerCommand {
        program: "vscode-json-language-server.cmd",
        args: &["--stdio"],
    }];
    const KOTLIN: &[ServerCommand] = &[ServerCommand {
        program: "kotlin-language-server.bat",
        args: &[],
    }];
    const MARKDOWN: &[ServerCommand] = &[ServerCommand {
        program: "marksman.exe",
        args: &["server"],
    }];
    const PHP: &[ServerCommand] = &[
        ServerCommand {
            program: "intelephense.cmd",
            args: &["--stdio"],
        },
        ServerCommand {
            program: "phpactor.cmd",
            args: &["language-server"],
        },
    ];
    const PYTHON: &[ServerCommand] = &[
        ServerCommand {
            program: "pyright-langserver.cmd",
            args: &["--stdio"],
        },
        ServerCommand {
            program: "basedpyright-langserver.cmd",
            args: &["--stdio"],
        },
        ServerCommand {
            program: "pylsp.exe",
            args: &[],
        },
    ];
    const RUBY: &[ServerCommand] = &[ServerCommand {
        program: "solargraph.cmd",
        args: &["stdio"],
    }];
    const RUST: &[ServerCommand] = &[ServerCommand {
        program: "rust-analyzer.exe",
        args: &[],
    }];
    const SQL: &[ServerCommand] = &[ServerCommand {
        program: "sqls.exe",
        args: &[],
    }];
    const SWIFT: &[ServerCommand] = &[ServerCommand {
        program: "sourcekit-lsp.exe",
        args: &[],
    }];
    const TOML: &[ServerCommand] = &[ServerCommand {
        program: "taplo.exe",
        args: &["lsp", "stdio"],
    }];
    const TYPESCRIPT: &[ServerCommand] = JAVASCRIPT;
    const YAML: &[ServerCommand] = &[ServerCommand {
        program: "yaml-language-server.cmd",
        args: &["--stdio"],
    }];
    const POWERSHELL: &[ServerCommand] = &[
        ServerCommand {
            program: "pwsh-lsp.exe",
            args: &[],
        },
        ServerCommand {
            program: "powershell-ls.cmd",
            args: &[],
        },
    ];

    match language {
        "bash" => Some(("shellscript", BASH, "bash-language-server")),
        "c" => Some(("c", C, "clangd")),
        "cpp" => Some(("cpp", CPP, "clangd")),
        "csharp" => Some(("csharp", CSHARP, "csharp-ls or OmniSharp")),
        "css" => Some(("css", CSS, "vscode-langservers-extracted")),
        "dart" => Some(("dart", DART, "Dart SDK")),
        "go" => Some(("go", GO, "gopls")),
        "html" => Some(("html", HTML, "vscode-langservers-extracted")),
        "java" => Some(("java", JAVA, "Eclipse JDT Language Server (jdtls)")),
        "javascript" => Some(("javascript", JAVASCRIPT, "typescript-language-server")),
        "json" => Some(("json", JSON, "vscode-langservers-extracted")),
        "kotlin" => Some(("kotlin", KOTLIN, "kotlin-language-server")),
        "markdown" => Some(("markdown", MARKDOWN, "marksman")),
        "php" => Some(("php", PHP, "intelephense or phpactor")),
        "python" => Some(("python", PYTHON, "pyright or python-lsp-server")),
        "ruby" => Some(("ruby", RUBY, "solargraph")),
        "rust" => Some(("rust", RUST, "rust-analyzer")),
        "sql" => Some(("sql", SQL, "sqls")),
        "swift" => Some(("swift", SWIFT, "SourceKit-LSP")),
        "toml" => Some(("toml", TOML, "taplo")),
        "tsx" => Some(("typescriptreact", TYPESCRIPT, "typescript-language-server")),
        "typescript" => Some(("typescript", TYPESCRIPT, "typescript-language-server")),
        "yaml" => Some(("yaml", YAML, "yaml-language-server")),
        "powershell" => Some(("powershell", POWERSHELL, "pwsh-lsp")),
        _ => None,
    }
}

pub(super) fn prioritize_candidates(
    candidates: &[ServerCommand],
    preferred: Option<&str>,
) -> Vec<ServerCommand> {
    let mut ordered = candidates.to_vec();
    let Some(preferred) = preferred.map(str::trim).filter(|value| !value.is_empty()) else {
        return ordered;
    };
    let preferred_lower = preferred.to_ascii_lowercase();
    ordered.sort_by_key(|candidate| {
        let program = candidate.program.to_ascii_lowercase();
        let stem = candidate
            .program
            .rsplit_once('.')
            .map(|(stem, _)| stem.to_ascii_lowercase())
            .unwrap_or_else(|| program.clone());
        let matches = program == preferred_lower
            || stem == preferred_lower
            || program.contains(&preferred_lower)
            || preferred_lower.contains(&stem);
        if matches { 0 } else { 1 }
    });
    ordered
}

pub(super) fn find_server(
    candidates: &[ServerCommand],
) -> Option<(PathBuf, &'static [&'static str], &'static str)> {
    for candidate in candidates {
        let output = Command::new("where.exe")
            .arg(candidate.program)
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !output.status.success() {
            continue;
        }
        let path = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        if let Some(path) = path {
            return Some((path, candidate.args, candidate.program));
        }
    }
    None
}

pub(super) fn can_reuse_server(
    is_running: bool,
    current_root: Option<&Path>,
    current_program: Option<&Path>,
    requested_root: Option<&Path>,
    requested_program: &Path,
) -> bool {
    is_running && current_root == requested_root && current_program == Some(requested_program)
}

pub(super) fn diagnostic_version_is_current(
    versions: &HashMap<String, i32>,
    uri: &str,
    version: Option<i32>,
) -> bool {
    version.is_none_or(|version| {
        versions
            .iter()
            .find(|(key, _)| same_uri(key, uri))
            .is_none_or(|(_, current)| *current == version)
    })
}

pub(super) fn store_workspace_diagnostics(
    diagnostics: &mut HashMap<(Option<PathBuf>, String), WorkspaceDiagnosticEntry>,
    root: Option<PathBuf>,
    uri: String,
    items: Vec<Diagnostic>,
) {
    let canonical = canonical_uri(&uri);
    let key = (root, canonical.clone());
    if items.is_empty() {
        diagnostics.remove(&key);
    } else {
        let path = uri_to_path(&canonical).map(|path| {
            path.canonicalize().unwrap_or(path)
        });
        diagnostics.insert(
            key,
            WorkspaceDiagnosticEntry { path, items },
        );
    }
}

pub(super) fn coalesce_commands(
    commands: impl IntoIterator<Item = ClientCommand>,
) -> VecDeque<ClientCommand> {
    let mut result: Vec<Option<ClientCommand>> = Vec::new();
    let mut last_change = None;
    let mut last_completion = None;
    let mut last_inlay = None;
    for command in commands {
        match &command {
            ClientCommand::Change { .. } => {
                if let Some(index) = last_change.take() {
                    result[index] = None;
                }
                if let Some(index) = last_completion.take() {
                    result[index] = None;
                }
                if let Some(index) = last_inlay.take() {
                    result[index] = None;
                }
                last_change = Some(result.len());
            }
            ClientCommand::Completion { .. } => {
                if let Some(index) = last_completion.take() {
                    result[index] = None;
                }
                last_completion = Some(result.len());
            }
            ClientCommand::SwitchDocument { .. } => {
                if let Some(index) = last_completion.take() {
                    result[index] = None;
                }
                if let Some(index) = last_inlay.take() {
                    result[index] = None;
                }
                last_change = None;
            }
            ClientCommand::InlayHints { .. } => {
                if let Some(index) = last_inlay.take() {
                    result[index] = None;
                }
                last_inlay = Some(result.len());
                last_change = None;
                last_completion = None;
            }
            _ => {
                last_change = None;
                last_completion = None;
                last_inlay = None;
            }
        }
        result.push(Some(command));
    }
    result.into_iter().flatten().collect()
}

struct PendingMeta {
    method: &'static str,
    started: Instant,
    cancel_key: Option<&'static str>,
}

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

fn cancel_superseded(
    stdin: &mut impl Write,
    pending: &mut HashMap<u64, PendingRequest>,
    pending_meta: &mut HashMap<u64, PendingMeta>,
    key: &'static str,
    events: &impl EventSink,
) {
    let ids: Vec<u64> = pending_meta
        .iter()
        .filter(|(_, meta)| meta.cancel_key == Some(key))
        .map(|(id, _)| *id)
        .collect();
    for id in ids {
        let _ = send_message(
            stdin,
            &json!({"jsonrpc":"2.0", "method":"$/cancelRequest", "params":{"id":id}}),
        );
        pending.remove(&id);
        if let Some(meta) = pending_meta.remove(&id) {
            let _ = events.send(ClientEvent::Trace(format!(
                "cancelled {} (id {id})",
                meta.method
            )));
        }
    }
}

fn cancel_all_pending(
    stdin: &mut impl Write,
    pending: &mut HashMap<u64, PendingRequest>,
    pending_meta: &mut HashMap<u64, PendingMeta>,
    events: &impl EventSink,
) {
    let ids: Vec<u64> = pending_meta.keys().copied().collect();
    for id in ids {
        let _ = send_message(
            stdin,
            &json!({"jsonrpc":"2.0", "method":"$/cancelRequest", "params":{"id":id}}),
        );
        if let Some(meta) = pending_meta.remove(&id) {
            let _ = events.send(ClientEvent::Trace(format!(
                "cancelled {} (id {id})",
                meta.method
            )));
        }
    }
    pending.clear();
}

#[allow(clippy::too_many_arguments)]
fn send_tracked_request(
    stdin: &mut impl Write,
    id: u64,
    method: &'static str,
    params: Value,
    request: PendingRequest,
    cancel_key: Option<&'static str>,
    pending: &mut HashMap<u64, PendingRequest>,
    pending_meta: &mut HashMap<u64, PendingMeta>,
    events: &impl EventSink,
) {
    if let Some(key) = cancel_key {
        cancel_superseded(stdin, pending, pending_meta, key, events);
    }
    let _ = events.send(ClientEvent::Trace(format!("→ {method} (id {id})")));
    match send_request(stdin, id, method, params) {
        Ok(()) => {
            pending.insert(id, request);
            pending_meta.insert(
                id,
                PendingMeta {
                    method,
                    started: Instant::now(),
                    cancel_key,
                },
            );
        }
        Err(error) => {
            let _ = events.send(ClientEvent::Error(error.to_string()));
        }
    }
}

fn expire_pending(
    stdin: &mut impl Write,
    pending: &mut HashMap<u64, PendingRequest>,
    pending_meta: &mut HashMap<u64, PendingMeta>,
    events: &impl EventSink,
) {
    let now = Instant::now();
    let expired: Vec<u64> = pending_meta
        .iter()
        .filter(|(_, meta)| now.duration_since(meta.started) >= REQUEST_TIMEOUT)
        .map(|(id, _)| *id)
        .collect();
    for id in expired {
        let _ = send_message(
            stdin,
            &json!({"jsonrpc":"2.0", "method":"$/cancelRequest", "params":{"id":id}}),
        );
        let method = pending_meta
            .remove(&id)
            .map(|meta| meta.method)
            .unwrap_or("request");
        if let Some(request) = pending.remove(&id) {
            let _ = events.send(ClientEvent::Trace(format!(
                "timeout {method} (id {id})"
            )));
            handle_response(
                request,
                &json!({"error":{"code":-32800, "message":format!("{method} timed out")}}),
                events,
            );
        }
    }
}

pub(super) fn run_lsp_worker(
    program: PathBuf,
    args: Vec<String>,
    server_name: String,
    file_path: PathBuf,
    root_path: Option<PathBuf>,
    uri: String,
    language_id: String,
    initial_version: i32,
    source: String,
    configuration: LspConfiguration,
    commands: Receiver<ClientCommand>,
    events: WakingEventSender,
) {
    let mut process = server_process(&program, &args);
    process
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(root) = root_path.as_deref() {
        process.current_dir(root);
    } else if let Some(parent) = file_path.parent() {
        process.current_dir(parent);
    }
    let mut child = match process.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = events.send(ClientEvent::Error(format!(
                "could not start {server_name}: {error}"
            )));
            return;
        }
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = events.send(ClientEvent::Error(format!(
            "{server_name} has no stdin pipe"
        )));
        terminate(&mut child);
        return;
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = events.send(ClientEvent::Error(format!(
            "{server_name} has no stdout pipe"
        )));
        terminate(&mut child);
        return;
    };
    if let Some(stderr) = child.stderr.take() {
        let server_events = events.clone();
        let stderr_server_name = server_name.clone();
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                match line {
                    Ok(line) if !line.trim().is_empty() => {
                        let _ = server_events
                            .send(ClientEvent::Log(format!("{stderr_server_name}: {line}")));
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
    }
    let (incoming_sender, incoming) = mpsc::channel();
    thread::spawn(move || read_server_messages(stdout, incoming_sender));

    let root_uri = root_path
        .as_deref()
        .map(path_to_uri)
        .or_else(|| file_path.parent().map(path_to_uri));
    let mut workspace_folder_list = Vec::new();
    if let Some(root_uri) = root_uri.as_ref() {
        workspace_folder_list.push(json!({
            "uri": root_uri,
            "name": root_path
                .as_deref()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "workspace".to_owned())
        }));
    }
    for extra_path in &configuration.extra_paths {
        if !extra_path.is_dir() {
            continue;
        }
        let extra_uri = path_to_uri(extra_path);
        if workspace_folder_list
            .iter()
            .any(|folder| folder.get("uri").and_then(Value::as_str) == Some(extra_uri.as_str()))
        {
            continue;
        }
        workspace_folder_list.push(json!({
            "uri": extra_uri,
            "name": extra_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "extra path".to_owned())
        }));
    }
    let workspace_folders = if workspace_folder_list.is_empty() {
        Value::Null
    } else {
        Value::Array(workspace_folder_list)
    };
    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "processId": std::process::id(),
            "clientInfo": {"name": "Nova", "version": env!("CARGO_PKG_VERSION")},
            "rootUri": root_uri,
            "rootPath": root_path.as_deref().map(|path| path.to_string_lossy().into_owned()),
            "workspaceFolders": workspace_folders.clone(),
            "capabilities": {
                "experimental": {"serverStatusNotification": true},
                "textDocument": {
                    "synchronization": {"didSave": true, "dynamicRegistration": false},
                    "completion": {
                        "completionItem": {
                            "snippetSupport": false,
                            "documentationFormat": ["markdown", "plaintext"]
                        }
                    },
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "definition": {"linkSupport": false},
                    "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                    "codeAction": {
                        "codeActionLiteralSupport": {"codeActionKind": {"valueSet": [
                            "quickfix", "refactor", "refactor.extract", "refactor.inline",
                            "refactor.rewrite", "source", "source.organizeImports", "source.fixAll"
                        ]}},
                        "disabledSupport": true,
                        "dataSupport": true,
                        "resolveSupport": {"properties": ["edit"]}
                    },
                    "signatureHelp": {
                        "signatureInformation": {
                            "documentationFormat": ["markdown", "plaintext"],
                            "parameterInformation": {"labelOffsetSupport": true},
                            "activeParameterSupport": true
                        }
                    },
                    "inlayHint": {"dynamicRegistration": false},
                    "diagnostic": {"dynamicRegistration": false, "relatedDocumentSupport": false},
                    "publishDiagnostics": {"relatedInformation": true, "versionSupport": true},
                    "semanticTokens": {
                        "requests": {"full": true, "range": false},
                        "tokenTypes": [],
                        "tokenModifiers": [],
                        "formats": ["relative"],
                        "overlappingTokenSupport": false,
                        "multilineTokenSupport": false
                    },
                    "codeLens": {"dynamicRegistration": false},
                    "foldingRange": {"lineFoldingOnly": true},
                    "documentLink": {"tooltipSupport": true},
                    "callHierarchy": {"dynamicRegistration": false},
                    "typeHierarchy": {"dynamicRegistration": false},
                    "selectionRange": {"dynamicRegistration": false},
                    "documentFormatting": {"dynamicRegistration": false},
                    "documentRangeFormatting": {"dynamicRegistration": false},
                    "documentOnTypeFormatting": {"dynamicRegistration": false},
                    "rename": {"prepareSupport": false},
                    "references": {"dynamicRegistration": false}
                },
                "workspace": {
                    "workspaceFolders": true,
                    "configuration": true,
                    "workspaceEdit": {"documentChanges": true, "normalizesLineEndings": false},
                    "applyEdit": false,
                    "executeCommand": {"dynamicRegistration": false},
                    "symbol": {"symbolKind": {"valueSet": [1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26]}}
                }
            }
        }
    });
    if let Err(error) = send_message(&mut stdin, &initialize) {
        let _ = events.send(ClientEvent::Error(format!(
            "could not initialize {server_name}: {error}"
        )));
        terminate(&mut child);
        return;
    }

    let initialize_deadline = Instant::now() + Duration::from_secs(30);
    let server_capabilities;
    loop {
        if Instant::now() >= initialize_deadline {
            let _ = events.send(ClientEvent::Error(format!(
                "{server_name} initialization timed out"
            )));
            terminate(&mut child);
            return;
        }
        match incoming.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(message)) if message.get("id") == Some(&json!(1)) => {
                if let Some(error) = message.get("error") {
                    let _ = events.send(ClientEvent::Error(format!(
                        "{server_name} initialization failed: {}",
                        error_message(error)
                    )));
                    terminate(&mut child);
                    return;
                }
                server_capabilities =
                    parse_server_capabilities(&message["result"]["capabilities"]);
                break;
            }
            Ok(Ok(message)) => {
                handle_server_message_with_folders(
                    &message,
                    &mut stdin,
                    &events,
                    &uri,
                    &HashMap::new(),
                    &configuration,
                    workspace_folders.clone(),
                );
            }
            Ok(Err(error)) => {
                let _ = events.send(ClientEvent::Error(error.to_string()));
                terminate(&mut child);
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(Some(status)) = child.try_wait() {
                    let _ = events.send(ClientEvent::Error(format!(
                        "{server_name} exited during initialization ({status})"
                    )));
                    return;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = events.send(ClientEvent::Error(format!(
                    "{server_name} closed its output during initialization"
                )));
                terminate(&mut child);
                return;
            }
        }
    }

    if let Err(error) = send_message(
        &mut stdin,
        &json!({"jsonrpc":"2.0", "method":"initialized", "params":{}}),
    )
    .and_then(|()| {
        send_message(
            &mut stdin,
            &document_open_message(&uri, &language_id, initial_version, &source),
        )
    }) {
        let _ = events.send(ClientEvent::Error(format!(
            "could not open document in {server_name}: {error}"
        )));
        terminate(&mut child);
        return;
    }
    let _ = events.send(ClientEvent::Capabilities(server_capabilities.clone()));
    let _ = events.send(ClientEvent::Ready(server_name.clone()));

    let mut next_id = 2_u64;
    let mut pending = HashMap::new();
    let mut pending_meta = HashMap::new();
    let mut active_uri = uri.clone();
    let mut open_documents = HashSet::from([uri.clone()]);
    let mut document_texts = HashMap::from([(uri, source)]);
    let mut queued_commands = VecDeque::new();
    loop {
        let next_command = match queued_commands.pop_front() {
            Some(command) => Ok(command),
            None => commands
                .recv_timeout(Duration::from_millis(8))
                .map(|first| {
                    queued_commands =
                        coalesce_commands(std::iter::once(first).chain(commands.try_iter()));
                    queued_commands.pop_front().expect("a command was received")
                }),
        };
        match next_command {
            Ok(ClientCommand::Change { version, text }) => {
                let message = if server_capabilities.incremental_sync
                    && let Some(previous) = document_texts.get(&active_uri)
                {
                    document_incremental_change_message(&active_uri, version, previous, &text)
                } else {
                    document_change_message(&active_uri, version, &text)
                };
                document_texts.insert(active_uri.clone(), text);
                if let Err(error) = send_message(&mut stdin, &message) {
                    let _ = events.send(ClientEvent::Error(format!(
                        "could not update {server_name}: {error}"
                    )));
                }
            }
            Ok(ClientCommand::Save) => {
                if let Err(error) = send_message(&mut stdin, &document_save_message(&active_uri))
                {
                    let _ = events.send(ClientEvent::Error(format!(
                        "could not notify {server_name} of save: {error}"
                    )));
                }
            }
            Ok(ClientCommand::CancelAll) => {
                cancel_all_pending(&mut stdin, &mut pending, &mut pending_meta, &events);
            }
            Ok(ClientCommand::PullDiagnostics { token, version }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/diagnostic",
                    json!({"textDocument": {"uri": active_uri}}),
                    PendingRequest::PullDiagnostics(active_uri.clone(), token, version),
                    None,
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::SwitchDocument {
                uri,
                language_id,
                version,
                text,
            }) => {
                cancel_all_pending(&mut stdin, &mut pending, &mut pending_meta, &events);
                if active_uri != uri && open_documents.contains(&active_uri) {
                    let _ = send_message(&mut stdin, &document_close_message(&active_uri));
                    open_documents.remove(&active_uri);
                    document_texts.remove(&active_uri);
                }
                let message = if open_documents.contains(&uri) {
                    if server_capabilities.incremental_sync
                        && let Some(previous) = document_texts.get(&uri)
                    {
                        document_incremental_change_message(&uri, version, previous, &text)
                    } else {
                        document_change_message(&uri, version, &text)
                    }
                } else {
                    document_open_message(&uri, &language_id, version, &text)
                };
                if let Err(error) = send_message(&mut stdin, &message) {
                    let _ = events.send(ClientEvent::Error(format!(
                        "could not activate document in {server_name}: {error}"
                    )));
                    terminate(&mut child);
                    return;
                } else {
                    open_documents.insert(uri.clone());
                    document_texts.insert(uri.clone(), text);
                    active_uri = uri;
                }
            }
            Ok(ClientCommand::Completion {
                token,
                uri,
                version,
                position,
            }) => {
                if uri != active_uri {
                    continue;
                }
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/completion",
                    text_document_position(&active_uri, position, Some(json!({"triggerKind": 1}))),
                    PendingRequest::Completion(token, uri, version),
                    Some("completion"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::Hover { token, position }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/hover",
                    text_document_position(&active_uri, position, None),
                    PendingRequest::Hover(token),
                    Some("hover"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::HoverDefinition { token, position }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/definition",
                    text_document_position(&active_uri, position, None),
                    PendingRequest::HoverDefinition(token),
                    Some("hover_definition"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::Definition(position)) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/definition",
                    text_document_position(&active_uri, position, None),
                    PendingRequest::Definition(active_uri.clone()),
                    None,
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::Navigation { kind, position }) => {
                let id = next_id;
                next_id += 1;
                let method = match kind {
                    NavigationKind::Declaration => "textDocument/declaration",
                    NavigationKind::Implementation => "textDocument/implementation",
                    NavigationKind::TypeDefinition => "textDocument/typeDefinition",
                };
                send_tracked_request(
                    &mut stdin,
                    id,
                    method,
                    text_document_position(&active_uri, position, None),
                    PendingRequest::Navigation(active_uri.clone(), kind),
                    None,
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::DocumentHighlights {
                token,
                version,
                position,
            }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/documentHighlight",
                    text_document_position(&active_uri, position, None),
                    PendingRequest::DocumentHighlights(active_uri.clone(), token, version),
                    Some("document_highlights"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::References {
                token,
                version,
                position,
            }) => {
                let id = next_id;
                next_id += 1;
                let mut params = text_document_position(&active_uri, position, None);
                params["context"] = json!({"includeDeclaration": true});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/references",
                    params,
                    PendingRequest::References(active_uri.clone(), token, version),
                    Some("references"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::Rename {
                token,
                version,
                position,
                new_name,
            }) => {
                let id = next_id;
                next_id += 1;
                let mut params = text_document_position(&active_uri, position, None);
                params["newName"] = json!(new_name);
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/rename",
                    params,
                    PendingRequest::Rename(active_uri.clone(), token, version),
                    Some("rename"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::Format {
                token,
                version,
                tab_size,
            }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"textDocument":{"uri":active_uri},"options":{"tabSize":tab_size,"insertSpaces":true}});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/formatting",
                    params,
                    PendingRequest::Format(active_uri.clone(), token, version),
                    Some("format"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::FormatRange {
                token,
                version,
                tab_size,
                start,
                end,
            }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "range": {
                        "start": {"line": start.line, "character": start.character},
                        "end": {"line": end.line, "character": end.character}
                    },
                    "options": {"tabSize": tab_size, "insertSpaces": true}
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/rangeFormatting",
                    params,
                    PendingRequest::Format(active_uri.clone(), token, version),
                    Some("format"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::FormatOnType {
                token,
                version,
                tab_size,
                position,
                character,
            }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "position": {"line": position.line, "character": position.character},
                    "ch": character,
                    "options": {"tabSize": tab_size, "insertSpaces": true}
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/onTypeFormatting",
                    params,
                    PendingRequest::Format(active_uri.clone(), token, version),
                    Some("format"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::OrganizeImports {
                token,
                version,
                start,
                end,
            }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "range": {"start": {"line": start.line, "character": start.character}, "end": {"line": end.line, "character": end.character}},
                    "context": {
                        "diagnostics": [],
                        "triggerKind": 1,
                        "only": ["source.organizeImports"]
                    }
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/codeAction",
                    params,
                    PendingRequest::OrganizeImports(active_uri.clone(), token, version),
                    Some("actions"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::SourceAction {
                token,
                version,
                kind,
                start,
                end,
                diagnostics,
            }) => {
                let id = next_id;
                next_id += 1;
                let diagnostics: Vec<Value> =
                    diagnostics.iter().map(|item| item.raw.clone()).collect();
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "range": {"start": {"line": start.line, "character": start.character}, "end": {"line": end.line, "character": end.character}},
                    "context": {
                        "diagnostics": diagnostics,
                        "triggerKind": 1,
                        "only": [kind]
                    }
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/codeAction",
                    params,
                    PendingRequest::QuickFix(active_uri.clone(), token, version),
                    Some("actions"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::CodeActionsAt {
                token,
                version,
                position,
                diagnostics,
                only,
            }) => {
                let id = next_id;
                next_id += 1;
                let point = json!({"line":position.line,"character":position.character});
                let diagnostics: Vec<Value> =
                    diagnostics.iter().map(|item| item.raw.clone()).collect();
                let mut context = json!({"diagnostics": diagnostics, "triggerKind": 1});
                if let Some(only) = only {
                    context["only"] = json!([only]);
                }
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "range": {"start": point, "end": point},
                    "context": context
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/codeAction",
                    params,
                    PendingRequest::QuickFix(active_uri.clone(), token, version),
                    Some("actions"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::InlayHints {
                token,
                version,
                end_line,
            }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "range": {
                        "start": {"line": 0, "character": 0},
                        "end": {"line": end_line, "character": 0}
                    }
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/inlayHint",
                    params,
                    PendingRequest::InlayHints(active_uri.clone(), token, version),
                    Some("inlay"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::ResolveCodeAction {
                token,
                version,
                action,
            }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "codeAction/resolve",
                    action,
                    PendingRequest::CodeActionResolve(active_uri.clone(), token, version),
                    Some("resolve"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::DocumentSymbols { token, version }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"textDocument":{"uri":active_uri}});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/documentSymbol",
                    params,
                    PendingRequest::DocumentSymbols(active_uri.clone(), token, version),
                    Some("document_symbols"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::WorkspaceSymbols { token, query }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"query": query});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "workspace/symbol",
                    params,
                    PendingRequest::WorkspaceSymbols(active_uri.clone(), token),
                    Some("workspace_symbols"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::SignatureHelp { token, position }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "position": {
                        "line": position.line,
                        "character": position.character
                    },
                    "context": {
                        "triggerKind": 1,
                        "isRetrigger": false
                    }
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/signatureHelp",
                    params,
                    PendingRequest::SignatureHelp(active_uri.clone(), token),
                    Some("signature"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::SemanticTokens { token, version }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"textDocument": {"uri": active_uri}});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/semanticTokens/full",
                    params,
                    PendingRequest::SemanticTokens(
                        active_uri.clone(),
                        token,
                        version,
                        server_capabilities.clone(),
                    ),
                    Some("semantic_tokens"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::CodeLens { token, version }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"textDocument": {"uri": active_uri}});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/codeLens",
                    params,
                    PendingRequest::CodeLens(active_uri.clone(), token, version),
                    Some("code_lens"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::FoldingRanges { token, version }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"textDocument": {"uri": active_uri}});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/foldingRange",
                    params,
                    PendingRequest::FoldingRanges(active_uri.clone(), token, version),
                    Some("folding_ranges"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::DocumentLinks { token, version }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"textDocument": {"uri": active_uri}});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/documentLink",
                    params,
                    PendingRequest::DocumentLinks(active_uri.clone(), token, version),
                    Some("document_links"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::SelectionRanges {
                token,
                version,
                positions,
            }) => {
                let id = next_id;
                next_id += 1;
                let positions: Vec<Value> = positions
                    .iter()
                    .map(|position| {
                        json!({"line": position.line, "character": position.character})
                    })
                    .collect();
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "positions": positions
                });
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/selectionRange",
                    params,
                    PendingRequest::SelectionRanges(active_uri.clone(), token, version),
                    Some("selection_ranges"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::CallHierarchyPrepare {
                token,
                version,
                position,
            }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/prepareCallHierarchy",
                    text_document_position(&active_uri, position, None),
                    PendingRequest::CallHierarchyPrepare(active_uri.clone(), token, version),
                    Some("call_hierarchy"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::CallHierarchyIncoming {
                token,
                version,
                item,
            }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "callHierarchy/incomingCalls",
                    json!({"item": item}),
                    PendingRequest::CallHierarchyIncoming(active_uri.clone(), token, version),
                    Some("call_hierarchy"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::TypeHierarchyPrepare {
                token,
                version,
                position,
            }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "textDocument/prepareTypeHierarchy",
                    text_document_position(&active_uri, position, None),
                    PendingRequest::TypeHierarchyPrepare(active_uri.clone(), token, version),
                    Some("type_hierarchy"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::TypeHierarchySupertypes {
                token,
                version,
                item,
            }) => {
                let id = next_id;
                next_id += 1;
                send_tracked_request(
                    &mut stdin,
                    id,
                    "typeHierarchy/supertypes",
                    json!({"item": item}),
                    PendingRequest::TypeHierarchySupertypes(active_uri.clone(), token, version),
                    Some("type_hierarchy"),
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::ExecuteCommand {
                token,
                version,
                command,
                arguments,
            }) => {
                let id = next_id;
                next_id += 1;
                let params = json!({"command": command, "arguments": arguments});
                send_tracked_request(
                    &mut stdin,
                    id,
                    "workspace/executeCommand",
                    params,
                    PendingRequest::ExecuteCommand(active_uri.clone(), token, version),
                    None,
                    &mut pending,
                    &mut pending_meta,
                    &events,
                );
            }
            Ok(ClientCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                cancel_all_pending(&mut stdin, &mut pending, &mut pending_meta, &events);
                for uri in open_documents {
                    let _ = send_message(&mut stdin, &document_close_message(&uri));
                }
                let _ = send_request(&mut stdin, next_id, "shutdown", Value::Null);
                let _ = send_message(&mut stdin, &json!({"jsonrpc":"2.0", "method":"exit"}));
                terminate(&mut child);
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        loop {
            match incoming.try_recv() {
                Ok(Ok(message)) => {
                    handle_server_message_with_folders(
                        &message,
                        &mut stdin,
                        &events,
                        &active_uri,
                        &pending,
                        &configuration,
                        workspace_folders.clone(),
                    );
                    if let Some(id) = message.get("id").and_then(Value::as_u64)
                        && let Some(request) = pending.remove(&id)
                    {
                        if let Some(meta) = pending_meta.remove(&id) {
                            let _ = events.send(ClientEvent::Trace(format!(
                                "← {} (id {id}) {} ms",
                                meta.method,
                                meta.started.elapsed().as_millis()
                            )));
                        }
                        handle_response(request, &message, &events);
                    }
                }
                Ok(Err(error)) => {
                    let _ = events.send(ClientEvent::Error(error));
                    terminate(&mut child);
                    return;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    terminate(&mut child);
                    return;
                }
            }
        }
        expire_pending(&mut stdin, &mut pending, &mut pending_meta, &events);

        if let Ok(Some(status)) = child.try_wait() {
            let _ = events.send(ClientEvent::Error(format!(
                "{server_name} exited ({status})"
            )));
            return;
        }
    }
}

pub(super) fn extension_server_matches_path(server: &ExtensionLspServer, path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.trim_start_matches('.').to_ascii_lowercase());
    if let Some(extension) = extension.as_deref()
        && server
            .file_extensions
            .iter()
            .any(|candidate| candidate.trim_start_matches('.').eq_ignore_ascii_case(extension))
    {
        return true;
    }
    false
}

pub(super) fn find_extension_server(server: &ExtensionLspServer) -> Option<PathBuf> {
    let command = server.program.trim();
    if command.is_empty()
        || command.contains(['\r', '\n', '\0', '"'])
        || command.chars().any(|ch| ch.is_control())
    {
        return None;
    }
    let direct = PathBuf::from(command);
    if Path::new(command).is_absolute() {
        return direct.is_file().then_some(direct);
    }
    let output = Command::new("where.exe")
        .arg(command)
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(PathBuf::from)
}

fn server_process(program: &Path, args: &[String]) -> Command {
    let is_script = program.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    });
    let mut command = if is_script {
        let args = args.join(" ");
        let command_line = format!("\"\"{}\" {args}\"", program.display());
        let mut command = Command::new("cmd.exe");
        command.args(["/D", "/S", "/C"]).raw_arg(command_line);
        command
    } else {
        let mut command = Command::new(program);
        command.args(args);
        command
    };
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

pub(super) fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_and_superseded_requests_cancel_over_the_wire_and_trace() {
        let (events, receiver) = mpsc::channel();
        let mut stdin = Vec::new();
        let mut pending = HashMap::new();
        let mut pending_meta = HashMap::new();

        pending.insert(7, PendingRequest::Hover(3));
        pending_meta.insert(
            7,
            PendingMeta {
                method: "textDocument/hover",
                started: Instant::now(),
                cancel_key: Some("hover"),
            },
        );
        pending.insert(9, PendingRequest::Hover(4));
        pending_meta.insert(
            9,
            PendingMeta {
                method: "textDocument/hover",
                started: Instant::now(),
                cancel_key: Some("hover"),
            },
        );
        cancel_superseded(
            &mut stdin,
            &mut pending,
            &mut pending_meta,
            "hover",
            &events,
        );
        assert!(pending.is_empty());
        assert!(pending_meta.is_empty());
        let sent = String::from_utf8_lossy(&stdin).into_owned();
        assert!(sent.contains("$/cancelRequest"));
        assert!(sent.contains("\"id\":7"));
        assert!(sent.contains("\"id\":9"));
        let traced: Vec<String> = receiver
            .try_iter()
            .filter_map(|event| match event {
                ClientEvent::Trace(line) => Some(line),
                _ => None,
            })
            .collect();
        assert!(traced.iter().any(|line| line.contains("cancelled textDocument/hover")));

        let started = Instant::now()
            .checked_sub(REQUEST_TIMEOUT + Duration::from_millis(50))
            .expect("system clock supports subtracting the timeout");
        pending.insert(
            11,
            PendingRequest::Format("file:///C:/main.rs".into(), 5, 1),
        );
        pending_meta.insert(
            11,
            PendingMeta {
                method: "textDocument/formatting",
                started,
                cancel_key: Some("format"),
            },
        );
        expire_pending(&mut stdin, &mut pending, &mut pending_meta, &events);
        assert!(pending.is_empty());
        assert!(pending_meta.is_empty());
        let sent = String::from_utf8_lossy(&stdin).into_owned();
        assert!(sent.contains("\"id\":11"));
        let mut timed_out = false;
        let mut error_event = false;
        for event in receiver.try_iter() {
            match event {
                ClientEvent::Trace(line) if line.contains("timeout textDocument/formatting") => {
                    timed_out = true;
                }
                ClientEvent::Format {
                    result: Err(error), ..
                } if error.contains("timed out") => {
                    error_event = true;
                }
                _ => {}
            }
        }
        assert!(timed_out);
        assert!(error_event);
    }

    #[test]
    fn explicit_cancel_all_cancels_every_pending_request_over_the_wire() {
        let (events, receiver) = mpsc::channel();
        let mut stdin = Vec::new();
        let mut pending = HashMap::new();
        let mut pending_meta = HashMap::new();
        pending.insert(3, PendingRequest::Hover(1));
        pending_meta.insert(
            3,
            PendingMeta {
                method: "textDocument/hover",
                started: Instant::now(),
                cancel_key: Some("hover"),
            },
        );
        pending.insert(5, PendingRequest::SignatureHelp("file:///C:/main.rs".into(), 2));
        pending_meta.insert(
            5,
            PendingMeta {
                method: "textDocument/signatureHelp",
                started: Instant::now(),
                cancel_key: None,
            },
        );
        cancel_all_pending(&mut stdin, &mut pending, &mut pending_meta, &events);
        assert!(pending.is_empty());
        assert!(pending_meta.is_empty());
        let sent = String::from_utf8_lossy(&stdin).into_owned();
        assert!(sent.contains("$/cancelRequest"));
        assert!(sent.contains("\"id\":3"));
        assert!(sent.contains("\"id\":5"));
        let traced: Vec<String> = receiver
            .try_iter()
            .filter_map(|event| match event {
                ClientEvent::Trace(line) => Some(line),
                _ => None,
            })
            .collect();
        assert!(traced.iter().any(|line| line.contains("cancelled textDocument/hover")));
        assert!(
            traced
                .iter()
                .any(|line| line.contains("cancelled textDocument/signatureHelp"))
        );
    }

    #[test]
    fn incremental_changes_use_previous_document_coordinates() {
        let previous = "fn main() {\n    let x = 1;\n}\n";
        let next = "fn main() {\n    let x = 42;\n}\n";
        let change = incremental_content_change(previous, next);
        assert_eq!(change["range"]["start"]["line"], json!(1));
        assert_eq!(change["range"]["start"]["character"], json!(12));
        assert_eq!(change["range"]["end"]["line"], json!(1));
        assert_eq!(change["range"]["end"]["character"], json!(13));
        assert_eq!(change["text"], json!("42"));

        let deleted = incremental_content_change(previous, "fn main() {\n    let x = ;\n}\n");
        assert_eq!(deleted["range"]["start"]["line"], json!(1));
        assert_eq!(deleted["range"]["start"]["character"], json!(12));
        assert_eq!(deleted["range"]["end"]["character"], json!(13));
        assert_eq!(deleted["text"], json!(""));

        let message = document_incremental_change_message(
            "file:///C:/main.rs",
            4,
            previous,
            next,
        );
        assert_eq!(message["method"], json!("textDocument/didChange"));
        assert_eq!(message["params"]["textDocument"]["version"], json!(4));
        assert_eq!(
            message["params"]["contentChanges"][0],
            change,
            "didChange payload should match the audited incremental diff"
        );
    }
}
