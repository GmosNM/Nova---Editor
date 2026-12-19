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
        _ => None,
    }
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

pub(super) fn run_lsp_worker(
    program: PathBuf,
    args: &'static [&'static str],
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
    let mut process = server_process(&program, args);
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
            "workspaceFolders": workspace_folders,
            "capabilities": {
                "experimental": {"serverStatusNotification": true},
                "textDocument": {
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
                    "publishDiagnostics": {"relatedInformation": true, "versionSupport": true}
                },
                "workspace": {
                    "workspaceFolders": true,
                    "configuration": true,
                    "workspaceEdit": {"documentChanges": true},
                    "applyEdit": false,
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
                break;
            }
            Ok(Ok(message)) => {
                handle_server_message(
                    &message,
                    &mut stdin,
                    &events,
                    &uri,
                    &HashMap::new(),
                    &configuration,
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
    let _ = events.send(ClientEvent::Ready(server_name.clone()));

    let mut next_id = 2_u64;
    let mut pending = HashMap::new();
    let mut active_uri = uri.clone();
    let mut open_documents = HashSet::from([uri]);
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
                if let Err(error) = send_message(
                    &mut stdin,
                    &document_change_message(&active_uri, version, &text),
                ) {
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
            Ok(ClientCommand::PullDiagnostics { token, version }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::PullDiagnostics(active_uri.clone(), token, version),
                );
                let params = json!({"textDocument": {"uri": active_uri}});
                if let Err(error) = send_request(&mut stdin, id, "textDocument/diagnostic", params)
                {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::SwitchDocument {
                uri,
                language_id,
                version,
                text,
            }) => {
                pending.clear();
                if active_uri != uri {
                    if open_documents.contains(&active_uri) {
                        let _ = send_message(&mut stdin, &document_close_message(&active_uri));
                        open_documents.remove(&active_uri);
                    }
                }
                let message = if open_documents.contains(&uri) {
                    document_change_message(&uri, version, &text)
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
                pending.insert(id, PendingRequest::Completion(token, uri.clone(), version));
                if let Err(error) = send_request(
                    &mut stdin,
                    id,
                    "textDocument/completion",
                    text_document_position(&active_uri, position, Some(json!({"triggerKind": 1}))),
                ) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::Hover { token, position }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(id, PendingRequest::Hover(token));
                if let Err(error) = send_request(
                    &mut stdin,
                    id,
                    "textDocument/hover",
                    text_document_position(&active_uri, position, None),
                ) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::HoverDefinition { token, position }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(id, PendingRequest::HoverDefinition(token));
                if let Err(error) = send_request(
                    &mut stdin,
                    id,
                    "textDocument/definition",
                    text_document_position(&active_uri, position, None),
                ) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::Definition(position)) => {
                let id = next_id;
                next_id += 1;
                pending.insert(id, PendingRequest::Definition(active_uri.clone()));
                if let Err(error) = send_request(
                    &mut stdin,
                    id,
                    "textDocument/definition",
                    text_document_position(&active_uri, position, None),
                ) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::References {
                token,
                version,
                position,
            }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::References(active_uri.clone(), token, version),
                );
                let mut params = text_document_position(&active_uri, position, None);
                params["context"] = json!({"includeDeclaration": true});
                if let Err(error) = send_request(&mut stdin, id, "textDocument/references", params)
                {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::Rename {
                token,
                version,
                position,
                new_name,
            }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::Rename(active_uri.clone(), token, version),
                );
                let mut params = text_document_position(&active_uri, position, None);
                params["newName"] = json!(new_name);
                if let Err(error) = send_request(&mut stdin, id, "textDocument/rename", params) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::Format {
                token,
                version,
                tab_size,
            }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::Format(active_uri.clone(), token, version),
                );
                let params = json!({"textDocument":{"uri":active_uri},"options":{"tabSize":tab_size,"insertSpaces":true}});
                if let Err(error) = send_request(&mut stdin, id, "textDocument/formatting", params)
                {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::OrganizeImports {
                token,
                version,
                start,
                end,
            }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::OrganizeImports(active_uri.clone(), token, version),
                );
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "range": {"start": {"line": start.line, "character": start.character}, "end": {"line": end.line, "character": end.character}},
                    "context": {
                        "diagnostics": [],
                        "triggerKind": 1,
                        "only": ["source.organizeImports"]
                    }
                });
                if let Err(error) = send_request(&mut stdin, id, "textDocument/codeAction", params)
                {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::InlayHints {
                token,
                version,
                end_line,
            }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::InlayHints(active_uri.clone(), token, version),
                );
                let params = json!({
                    "textDocument": {"uri": active_uri},
                    "range": {
                        "start": {"line": 0, "character": 0},
                        "end": {"line": end_line, "character": 0}
                    }
                });
                if let Err(error) = send_request(&mut stdin, id, "textDocument/inlayHint", params)
                {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::QuickFix {
                token,
                version,
                position,
                diagnostics,
            }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::QuickFix(active_uri.clone(), token, version),
                );
                let point = json!({"line":position.line,"character":position.character});
                let diagnostics: Vec<Value> =
                    diagnostics.iter().map(|item| item.raw.clone()).collect();
                let params = json!({"textDocument":{"uri":active_uri},"range":{"start":point,"end":point},"context":{"diagnostics":diagnostics,"triggerKind":1}});
                if let Err(error) = send_request(&mut stdin, id, "textDocument/codeAction", params)
                {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::ResolveCodeAction {
                token,
                version,
                action,
            }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::CodeActionResolve(active_uri.clone(), token, version),
                );
                if let Err(error) = send_request(&mut stdin, id, "codeAction/resolve", action) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::DocumentSymbols { token, version }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::DocumentSymbols(active_uri.clone(), token, version),
                );
                let params = json!({"textDocument":{"uri":active_uri}});
                if let Err(error) = send_request(&mut stdin, id, "textDocument/documentSymbol", params) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::WorkspaceSymbols { token, query }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(
                    id,
                    PendingRequest::WorkspaceSymbols(active_uri.clone(), token),
                );
                let params = json!({"query": query});
                if let Err(error) = send_request(&mut stdin, id, "workspace/symbol", params) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::SignatureHelp { token, position }) => {
                let id = next_id;
                next_id += 1;
                pending.insert(id, PendingRequest::SignatureHelp(active_uri.clone(), token));
                if let Err(error) = send_request(
                    &mut stdin,
                    id,
                    "textDocument/signatureHelp",
                    json!({
                        "textDocument": {"uri": active_uri},
                        "position": {
                            "line": position.line,
                            "character": position.character
                        },
                        "context": {
                            "triggerKind": 1,
                            "isRetrigger": false
                        }
                    }),
                ) {
                    let _ = events.send(ClientEvent::Error(error.to_string()));
                    pending.remove(&id);
                }
            }
            Ok(ClientCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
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
                    handle_server_message(
                        &message,
                        &mut stdin,
                        &events,
                        &active_uri,
                        &pending,
                        &configuration,
                    );
                    if let Some(id) = message.get("id").and_then(Value::as_u64) {
                        if let Some(request) = pending.remove(&id) {
                            handle_response(request, &message, &events);
                        }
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

        if let Ok(Some(status)) = child.try_wait() {
            let _ = events.send(ClientEvent::Error(format!(
                "{server_name} exited ({status})"
            )));
            return;
        }
    }
}

fn server_process(program: &Path, args: &[&str]) -> Command {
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
