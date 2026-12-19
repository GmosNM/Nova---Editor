use super::*;

fn uri_matches_fast(left: &str, right: &str) -> bool {
    left == right
        || (left.starts_with("file://")
            && right.starts_with("file://")
            && left.eq_ignore_ascii_case(right))
}

fn paths_match(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
}

impl Default for LspClient {
    fn default() -> Self {
        Self {
            uri: None,
            active_source: None,
            root: None,
            server_program: None,
            server_name: None,
            configuration: LspConfiguration::default(),
            sender: None,
            receiver: None,
            repaint_context: None,
            version: 1,
            document_versions: HashMap::new(),
            completion_token: 0,
            completion_open: false,
            completions: Vec::new(),
            completion_prefix: String::new(),
            diagnostics: Vec::new(),
            workspace_diagnostics: HashMap::new(),
            diagnostic_revision: 0,
            diagnostics_token: 0,
            hover: None,
            hover_token: 0,
            hover_definition: None,
            signature_help: None,
            signature_token: 0,
            signature_active: false,
            definition: None,
            references_token: 0,
            rename_token: 0,
            references: None,
            rename: None,
            action_token: 0,
            format_result: None,
            organize_imports_result: None,
            inlay_token: 0,
            inlay_hints: Vec::new(),
            quick_fix_result: None,
            code_action_resolved: None,
            document_symbols_token: 0,
            workspace_symbols_token: 0,
            document_symbols: None,
            workspace_symbols: None,
            last_error: None,
            last_server_log: None,
            state: LspStatus::NoServer,
            status: "No language server for the current document".to_owned(),
        }
    }
}

impl LspClient {
    pub fn set_repaint_context(&mut self, context: eframe::egui::Context) {
        self.repaint_context = Some(context);
    }

    #[cfg(test)]
    pub(crate) fn set_completions_for_test(&mut self, items: Vec<CompletionItem>) {
        self.completions = items;
        self.completion_open = !self.completions.is_empty();
    }

    #[cfg(test)]
    pub(crate) fn set_inlay_hints_for_test(&mut self, items: Vec<InlayHint>) {
        self.inlay_hints = items;
    }

    #[cfg(test)]
    pub(crate) fn set_diagnostics_for_test(&mut self, items: Vec<Diagnostic>) {
        self.diagnostics = items;
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
    }

    #[cfg(test)]
    pub(crate) fn set_diagnostics_for_path_for_test(&mut self, path: &Path, items: Vec<Diagnostic>) {
        let uri = path_to_uri(path);
        store_workspace_diagnostics(
            &mut self.workspace_diagnostics,
            self.root.clone(),
            uri,
            items,
        );
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
    }

    #[cfg(test)]
    pub(crate) fn signature_connection_for_test(&mut self) -> impl Sized + use<> {
        let (sender, receiver) = mpsc::channel::<ClientCommand>();
        self.uri = Some("file:///C:/test.rs".to_owned());
        self.sender = Some(sender);
        receiver
    }

    #[cfg(test)]
    pub(crate) fn activate_document_for_test(
        &mut self,
        uri: &str,
        language_id: &str,
        source: &str,
    ) -> bool {
        self.activate_document(uri.to_owned(), language_id, source)
    }

    pub fn open_document(
        &mut self,
        path: &Path,
        workspace_root: Option<&Path>,
        source: &str,
        configuration: &LspConfiguration,
    ) {
        let uri = path_to_uri(path);
        let root = workspace_root
            .map(Path::to_path_buf)
            .or_else(|| path.parent().map(Path::to_path_buf));
        let language = language_for_path(path);
        let mut configuration = configuration.clone();
        if language.as_deref() != Some("python") {
            configuration.python_environment = None;
        }
        if self.uri.as_deref() == Some(&uri)
            && self.root == root
            && self.sender.is_some()
            && self.configuration == configuration
        {
            if self.active_source.as_deref() != Some(source) {
                self.change_document(source);
            }
            return;
        }

        let Some(language) = language else {
            self.deactivate_document();
            self.status = format!("No language server mapping for {}", path.display());
            return;
        };
        let Some((language_id, candidates, install_hint)) = server_spec(&language) else {
            self.deactivate_document();
            self.status = format!("No language server configured for {language}");
            return;
        };
        let Some((program, args, server_name)) = find_server(candidates) else {
            self.deactivate_document();
            self.status = format!("LSP: install {install_hint} and add it to PATH ({language})");
            return;
        };

        if can_reuse_server(
            self.sender.is_some(),
            self.root.as_deref(),
            self.server_program.as_deref(),
            root.as_deref(),
            program.as_path(),
        ) && self.configuration == configuration
        {
            if self.activate_document(uri.clone(), language_id, source) {
                return;
            }
        }

        if let Some(sender) = self.sender.take() {
            let _ = sender.send(ClientCommand::Shutdown);
        }
        self.receiver = None;
        self.server_program = None;
        self.server_name = None;
        self.root = None;
        self.configuration = LspConfiguration::default();

        self.clear_active_document_state();
        self.workspace_diagnostics.clear();
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
        self.last_error = None;
        self.last_server_log = None;

        self.uri = Some(uri.clone());
        self.active_source = Some(source.to_owned());
        self.root = root.clone();
        let version = self.next_document_version(&uri);
        self.workspace_diagnostics
            .remove(&(root.clone(), canonical_uri(&uri)));
        let (sender, commands) = mpsc::channel();
        let (event_sender, receiver) = mpsc::channel();
        let events = WakingEventSender {
            sender: event_sender,
            context: self.repaint_context.clone(),
        };
        let file_path = path.to_path_buf();
        let language_id = language_id.to_owned();
        let initial_text = source.to_owned();
        let worker_uri = uri.clone();
        let worker_program = program.clone();
        let worker_configuration = configuration.clone();
        thread::spawn(move || {
            run_lsp_worker(
                worker_program,
                args,
                server_name.to_owned(),
                file_path,
                root,
                worker_uri,
                language_id,
                version,
                initial_text,
                worker_configuration,
                commands,
                events,
            );
        });

        self.sender = Some(sender);
        self.receiver = Some(receiver);
        self.server_program = Some(program);
        self.server_name = Some(server_name.to_owned());
        self.configuration = configuration;
        self.status = format!("LSP: starting {server_name}");
        self.state = LspStatus::Connecting;
    }

    pub fn deactivate_document(&mut self) {
        self.clear_active_document_state();
        self.active_source = None;
        self.configuration = LspConfiguration::default();
        self.state = LspStatus::NoServer;
        self.status = "No language server for the current document".to_owned();
        self.last_error = None;
        self.last_server_log = None;
    }

    pub fn has_active_document(&self) -> bool {
        self.uri.is_some() && self.sender.is_some()
    }

    pub fn error_detail(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn server_log_tail(&self) -> Option<&str> {
        self.last_server_log.as_deref()
    }

    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }

    pub fn server_program(&self) -> Option<&Path> {
        self.server_program.as_deref()
    }

    fn clear_active_document_state(&mut self) {
        self.uri = None;
        self.active_source = None;
        self.version = 1;
        self.completion_token += 1;
        self.completion_open = false;
        self.completions.clear();
        self.completion_prefix.clear();
        self.diagnostics.clear();
        self.hover = None;
        self.hover_token += 1;
        self.hover_definition = None;
        self.clear_signature_help();
        self.definition = None;
        self.references_token += 1;
        self.rename_token += 1;
        self.references = None;
        self.rename = None;
        self.action_token += 1;
        self.format_result = None;
        self.organize_imports_result = None;
        self.inlay_token += 1;
        self.inlay_hints.clear();
        self.quick_fix_result = None;
        self.code_action_resolved = None;
        self.document_symbols_token += 1;
        self.workspace_symbols_token += 1;
        self.document_symbols = None;
        self.workspace_symbols = None;
        self.diagnostics_token += 1;
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
    }

    pub(super) fn next_document_version(&mut self, uri: &str) -> i32 {
        let version = self.document_versions.entry(uri.to_owned()).or_insert(0);
        *version = version.saturating_add(1).max(1);
        self.version = *version;
        *version
    }

    fn activate_document(&mut self, uri: String, language_id: &str, source: &str) -> bool {
        self.clear_active_document_state();
        let version = self.next_document_version(&uri);
        let Some(sender) = self.sender.as_ref() else {
            return false;
        };
        if sender
            .send(ClientCommand::SwitchDocument {
                uri: uri.clone(),
                language_id: language_id.to_owned(),
                version,
                text: source.to_owned(),
            })
            .is_err()
        {
            self.sender = None;
            self.receiver = None;
            self.server_program = None;
            self.server_name = None;
            self.configuration = LspConfiguration::default();
            return false;
        }
        self.uri = Some(uri);
        self.active_source = Some(source.to_owned());
        true
    }

    pub fn change_document(&mut self, source: &str) {
        if self.uri.is_none() {
            return;
        }
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        self.version = self.version.saturating_add(1);
        self.diagnostics_token += 1;
        if let Some(uri) = self.uri.as_ref() {
            self.document_versions.insert(uri.clone(), self.version);
            self.workspace_diagnostics
                .remove(&(self.root.clone(), canonical_uri(uri)));
        }
        self.active_source = Some(source.to_owned());
        self.inlay_token += 1;
        self.inlay_hints.clear();
        if sender
            .send(ClientCommand::Change {
                version: self.version,
                text: source.to_owned(),
            })
            .is_err()
        {
            self.status = "LSP connection stopped".to_owned();
            self.state = LspStatus::Error;
            self.sender = None;
            self.receiver = None;
            self.server_program = None;
            self.server_name = None;
            self.configuration = LspConfiguration::default();
        }
    }

    pub fn request_completion_for_prefix(&mut self, position: Position, prefix: &str) {
        self.completion_token += 1;
        self.completions.clear();
        self.completion_open = false;
        self.completion_prefix = prefix.to_owned();
        if let Some(uri) = self.uri.clone() {
            self.send(ClientCommand::Completion {
                token: self.completion_token,
                uri,
                version: self.version,
                position,
            });
        }
    }

    pub fn request_hover(&mut self, position: Position) {
        self.hover_token += 1;
        self.hover = None;
        self.hover_definition = None;
        self.send(ClientCommand::Hover {
            token: self.hover_token,
            position,
        });
    }

    pub fn request_hover_details(&mut self, position: Position) {
        self.hover_token += 1;
        let token = self.hover_token;
        self.hover = None;
        self.hover_definition = None;
        self.send(ClientCommand::Hover { token, position });
        self.send(ClientCommand::HoverDefinition { token, position });
    }

    pub fn request_definition(&mut self, position: Position) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.definition = None;
        self.send(ClientCommand::Definition(position));
        true
    }

    pub fn request_references(&mut self, position: Position) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.references_token += 1;
        self.references = None;
        self.send(ClientCommand::References {
            token: self.references_token,
            version: self.version,
            position,
        });
        true
    }

    pub fn request_rename(&mut self, position: Position, new_name: String) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.rename_token += 1;
        self.rename = None;
        self.send(ClientCommand::Rename {
            token: self.rename_token,
            version: self.version,
            position,
            new_name,
        });
        true
    }

    pub fn request_format(&mut self) -> bool {
        self.request_format_with_tab_size(4)
    }

    pub fn request_format_with_tab_size(&mut self, tab_size: u32) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.action_token += 1;
        self.format_result = None;
        self.send(ClientCommand::Format {
            token: self.action_token,
            version: self.version,
            tab_size: tab_size.clamp(1, 16),
        });
        true
    }

    pub fn request_organize_imports(&mut self) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.action_token += 1;
        self.organize_imports_result = None;
        let end_line = self
            .active_source
            .as_deref()
            .map(|source| source.lines().count().max(1) as u32)
            .unwrap_or(1);
        self.send(ClientCommand::OrganizeImports {
            token: self.action_token,
            version: self.version,
            start: Position::default(),
            end: Position {
                line: end_line,
                character: 0,
            },
        });
        true
    }

    pub fn save_document(&mut self) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.diagnostics_token += 1;
        self.send(ClientCommand::Save);
        true
    }

    pub fn request_diagnostics(&mut self) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.diagnostics_token += 1;
        self.send(ClientCommand::PullDiagnostics {
            token: self.diagnostics_token,
            version: self.version,
        });
        true
    }

    pub fn request_inlay_hints(&mut self) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.inlay_token += 1;
        let end_line = self
            .active_source
            .as_deref()
            .map(|source| source.lines().count().max(1) as u32)
            .unwrap_or(1);
        self.send(ClientCommand::InlayHints {
            token: self.inlay_token,
            version: self.version,
            end_line,
        });
        true
    }

    pub fn inlay_hints(&self) -> &[InlayHint] {
        &self.inlay_hints
    }

    pub fn request_quick_fix(&mut self, position: Position) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.action_token += 1;
        self.quick_fix_result = None;
        let diagnostics = self
            .diagnostics
            .iter()
            .filter(|item| item.line <= position.line && item.end_line >= position.line)
            .cloned()
            .collect();
        self.send(ClientCommand::QuickFix {
            token: self.action_token,
            version: self.version,
            position,
            diagnostics,
        });
        true
    }

    pub fn resolve_code_action(&mut self, action: &CodeAction) -> bool {
        if self.uri.is_none() || self.sender.is_none() || !action.resolvable {
            return false;
        }
        self.action_token += 1;
        self.code_action_resolved = None;
        self.send(ClientCommand::ResolveCodeAction {
            token: self.action_token,
            version: self.version,
            action: action.raw.clone(),
        });
        true
    }

    pub fn request_document_symbols(&mut self) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.document_symbols_token += 1;
        self.document_symbols = None;
        self.send(ClientCommand::DocumentSymbols {
            token: self.document_symbols_token,
            version: self.version,
        });
        true
    }

    pub fn request_workspace_symbols(&mut self, query: String) -> bool {
        if self.uri.is_none() || self.sender.is_none() {
            return false;
        }
        self.workspace_symbols_token += 1;
        self.workspace_symbols = None;
        self.send(ClientCommand::WorkspaceSymbols {
            token: self.workspace_symbols_token,
            query,
        });
        true
    }

    pub fn request_signature_help(&mut self, position: Position) {
        if self.uri.is_none() || self.sender.is_none() {
            return;
        }
        self.signature_token += 1;
        self.signature_active = true;
        self.send(ClientCommand::SignatureHelp {
            token: self.signature_token,
            position,
        });
    }

    pub fn poll(&mut self) {
        let Some(receiver) = self.receiver.as_ref() else {
            return;
        };
        let mut disconnected = false;
        loop {
            match receiver.try_recv() {
                Ok(ClientEvent::Ready(name)) if self.uri.is_some() => {
                    self.status = format!("LSP: {name} connected; project loading may continue");
                    self.state = LspStatus::Connected;
                    self.last_error = None;
                }
                Ok(ClientEvent::Ready(_)) => {}
                Ok(ClientEvent::Log(line)) => {
                    eprintln!("{line}");
                    self.last_server_log = Some(line);
                }
                Ok(ClientEvent::ServerStatus {
                    health,
                    quiescent,
                    message,
                }) if self.uri.is_some() => {
                    self.state = match health.as_str() {
                        "error" => LspStatus::Error,
                        "warning" => LspStatus::Warning,
                        _ if !quiescent => LspStatus::Indexing,
                        _ => LspStatus::Connected,
                    };
                    self.status = message.unwrap_or_else(|| self.state.label().to_owned());
                }
                Ok(ClientEvent::ServerStatus { .. }) => {}
                Ok(ClientEvent::Diagnostics {
                    uri,
                    version,
                    items,
                }) => {
                    if diagnostic_version_is_current(&self.document_versions, &uri, version)
                        && (!self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                            || version.is_none_or(|version| version == self.version))
                    {
                        if self
                            .uri
                            .as_deref()
                            .is_some_and(|active_uri| same_uri(active_uri, &uri))
                        {
                            self.diagnostics = items.clone();
                        }
                        store_workspace_diagnostics(
                            &mut self.workspace_diagnostics,
                            self.root.clone(),
                            uri,
                            items,
                        );
                        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
                    }
                }
                Ok(ClientEvent::PulledDiagnostics {
                    uri,
                    token,
                    version,
                    items,
                }) => {
                    if token == self.diagnostics_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                        && diagnostic_version_is_current(&self.document_versions, &uri, Some(version))
                    {
                        self.diagnostics = items.clone();
                        store_workspace_diagnostics(
                            &mut self.workspace_diagnostics,
                            self.root.clone(),
                            uri,
                            items,
                        );
                        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
                    }
                }
                Ok(ClientEvent::Completions {
                    token,
                    uri,
                    version,
                    items,
                }) => {
                    if token == self.completion_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                    {
                        self.completions = filter_completions(items, &self.completion_prefix);
                        self.completion_open = !self.completions.is_empty();
                    }
                }
                Ok(ClientEvent::Hover { token, contents }) if token == self.hover_token => {
                    self.hover = contents;
                }
                Ok(ClientEvent::HoverDefinition { token, location })
                    if token == self.hover_token =>
                {
                    self.hover_definition = location;
                }
                Ok(ClientEvent::Hover { .. } | ClientEvent::HoverDefinition { .. }) => {}
                Ok(ClientEvent::Definition { uri, location })
                    if self
                        .uri
                        .as_deref()
                        .is_some_and(|active_uri| same_uri(active_uri, &uri)) =>
                {
                    self.definition = location;
                }
                Ok(ClientEvent::References {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.references_token =>
                {
                    self.references = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while finding references; try again".to_owned())
                    });
                }
                Ok(ClientEvent::Rename {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.rename_token =>
                {
                    self.rename = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while rename was pending; try again".to_owned())
                    });
                }
                Ok(ClientEvent::References { .. } | ClientEvent::Rename { .. }) => {}
                Ok(ClientEvent::Format {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.action_token =>
                {
                    self.format_result = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while formatting was pending".to_owned())
                    });
                }
                Ok(ClientEvent::OrganizeImports {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.action_token =>
                {
                    self.organize_imports_result = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while organizing imports".to_owned())
                    });
                }
                Ok(ClientEvent::InlayHints {
                    uri,
                    token,
                    version,
                    items,
                }) => {
                    if token == self.inlay_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                    {
                        self.inlay_hints = items;
                    }
                }
                Ok(ClientEvent::QuickFix {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.action_token =>
                {
                    self.quick_fix_result = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while looking for fixes".to_owned())
                    });
                }
                Ok(ClientEvent::CodeActionResolved {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.action_token =>
                {
                    self.code_action_resolved = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while resolving the action".to_owned())
                    });
                }
                Ok(ClientEvent::DocumentSymbols {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.document_symbols_token =>
                {
                    self.document_symbols = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while loading symbols".to_owned())
                    });
                }
                Ok(ClientEvent::WorkspaceSymbols {
                    uri,
                    token,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.workspace_symbols_token =>
                {
                    self.workspace_symbols = Some(result);
                }
                Ok(ClientEvent::Format { .. }
                    | ClientEvent::OrganizeImports { .. }
                    | ClientEvent::QuickFix { .. }
                    | ClientEvent::CodeActionResolved { .. }
                    | ClientEvent::DocumentSymbols { .. }
                    | ClientEvent::WorkspaceSymbols { .. }) => {}
                Ok(ClientEvent::SignatureHelp {
                    uri,
                    token,
                    contents,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active_uri| same_uri(active_uri, &uri))
                    && token == self.signature_token
                    && self.signature_active =>
                {
                    if contents.is_none() {
                        self.signature_active = false;
                    }
                    self.signature_help = contents;
                }
                Ok(ClientEvent::Definition { .. } | ClientEvent::SignatureHelp { .. }) => {}
                Ok(ClientEvent::Error(error)) => {
                    let status = format!("LSP: {error}");
                    if self.last_error.is_none() {
                        self.last_error = Some(status.clone());
                    }
                    self.status = status;
                    self.state = LspStatus::Error;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.status = self
                        .last_error
                        .as_deref()
                        .map(str::to_owned)
                        .or_else(|| {
                            self.last_server_log
                                .as_deref()
                                .map(|line| format!("LSP: {line}"))
                        })
                        .unwrap_or_else(|| "LSP connection stopped".to_owned());
                    disconnected = true;
                    self.state = LspStatus::Error;
                    break;
                }
            }
        }
        if disconnected {
            self.sender = None;
            self.receiver = None;
            self.server_program = None;
            self.server_name = None;
            self.configuration = LspConfiguration::default();
        }
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn diagnostic_revision(&self) -> u64 {
        self.diagnostic_revision
    }

    pub fn active_path_matches(&self, path: &Path) -> bool {
        let uri = path_to_uri_lexical(path);
        self.uri
            .as_deref()
            .is_some_and(|active| uri_matches_fast(active, &uri))
    }

    pub fn diagnostics_for_path(&self, path: &Path) -> Vec<Diagnostic> {
        for entry in self.workspace_diagnostics.values() {
            if entry
                .path
                .as_deref()
                .is_some_and(|cached| paths_match(cached, path))
            {
                return entry.items.clone();
            }
        }
        let uri = path_to_uri_lexical(path);
        for ((_, cached_uri), entry) in &self.workspace_diagnostics {
            if uri_matches_fast(cached_uri, &uri) {
                return entry.items.clone();
            }
        }
        if self
            .uri
            .as_deref()
            .is_some_and(|active| uri_matches_fast(active, &uri))
        {
            return self.diagnostics.clone();
        }
        Vec::new()
    }

    pub fn status_diagnostic_counts(
        &self,
        roots: &[PathBuf],
        active: Option<&Path>,
    ) -> DiagnosticCounts {
        let mut counts = DiagnosticCounts::default();
        if roots.is_empty() && active.is_none() {
            return counts;
        }
        let mut active_counts = None;
        for entry in self.workspace_diagnostics.values() {
            let cached = entry.path.as_deref();
            let in_roots = cached
                .is_some_and(|path| roots.iter().any(|root| path.starts_with(root)));
            let is_active = cached
                .zip(active)
                .is_some_and(|(cached, active)| paths_match(cached, active));
            if in_roots && !is_active {
                counts.add_all(&entry.items);
            }
            if is_active && active_counts.is_none() {
                let mut entry_counts = DiagnosticCounts::default();
                entry_counts.add_all(&entry.items);
                active_counts = Some(entry_counts);
            }
        }
        let Some(active) = active else {
            return counts;
        };
        if let Some(active_counts) = active_counts {
            counts.add_counts(active_counts);
        } else {
            let uri = path_to_uri_lexical(active);
            let active_matches = self
                .uri
                .as_deref()
                .is_some_and(|active_uri| uri_matches_fast(active_uri, &uri));
            if active_matches {
                counts.add_all(&self.diagnostics);
            }
        }
        counts
    }

    pub fn status_diagnostic_count(&self, roots: &[PathBuf], active: Option<&Path>) -> usize {
        self.status_diagnostic_counts(roots, active).total()
    }

    pub fn workspace_diagnostics(&self, root: &Path) -> Vec<(PathBuf, Diagnostic)> {
        let mut results = Vec::new();
        for ((worker_root, _), entry) in &self.workspace_diagnostics {
            if worker_root.as_deref() != Some(root) {
                continue;
            }
            let Some(path) = entry.path.as_ref() else {
                continue;
            };
            if path.starts_with(root) {
                results.extend(entry.items.iter().cloned().map(|item| (path.clone(), item)));
            }
        }
        results.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then(left.1.line.cmp(&right.1.line))
                .then(left.1.start.cmp(&right.1.start))
        });
        results
    }

    pub fn workspace_diagnostic_count(&self, root: &Path) -> usize {
        self.workspace_diagnostics
            .iter()
            .filter(|((worker_root, _), _)| worker_root.as_deref() == Some(root))
            .map(|(_, entry)| entry.items.len())
            .sum()
    }

    pub fn diagnostics_in_roots(&self, roots: &[PathBuf]) -> Vec<(PathBuf, Diagnostic)> {
        if roots.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        for entry in self.workspace_diagnostics.values() {
            let Some(path) = entry.path.as_ref() else {
                continue;
            };
            if roots.iter().any(|root| path.starts_with(root)) {
                results.extend(entry.items.iter().cloned().map(|item| (path.clone(), item)));
            }
        }
        results.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then(left.1.line.cmp(&right.1.line))
                .then(left.1.start.cmp(&right.1.start))
        });
        results
    }

    pub fn diagnostic_count_in_roots(&self, roots: &[PathBuf]) -> usize {
        if roots.is_empty() {
            return 0;
        }
        self.workspace_diagnostics
            .values()
            .filter(|entry| {
                entry
                    .path
                    .as_deref()
                    .is_some_and(|path| roots.iter().any(|root| path.starts_with(root)))
            })
            .map(|entry| entry.items.len())
            .sum()
    }

    pub fn completions(&self) -> &[CompletionItem] {
        &self.completions
    }

    pub fn completion_open(&self) -> bool {
        self.completion_open
    }

    pub fn close_completion(&mut self) {
        self.completion_token += 1;
        self.completion_open = false;
        self.completions.clear();
        self.completion_prefix.clear();
    }

    #[cfg(test)]
    pub(crate) fn completion_prefix_for_test(&self) -> &str {
        &self.completion_prefix
    }

    pub fn hover(&self) -> Option<&str> {
        self.hover.as_deref()
    }

    pub fn hover_definition(&self) -> Option<&Location> {
        self.hover_definition.as_ref()
    }

    pub fn clear_hover(&mut self) {
        self.hover_token += 1;
        self.hover = None;
        self.hover_definition = None;
    }

    pub fn signature_help(&self) -> Option<&SignatureHelp> {
        self.signature_help.as_ref()
    }

    pub fn signature_help_active(&self) -> bool {
        self.signature_active
    }

    pub fn clear_signature_help(&mut self) {
        self.signature_token += 1;
        self.signature_active = false;
        self.signature_help = None;
    }

    pub fn take_definition(&mut self) -> Option<Location> {
        self.definition.take()
    }

    pub fn take_references(&mut self) -> Option<Result<Vec<Location>, String>> {
        self.references.take()
    }
    pub fn take_rename(&mut self) -> Option<Result<Vec<DocumentEdit>, String>> {
        self.rename.take()
    }
    pub fn take_format(&mut self) -> Option<Result<Vec<DocumentEdit>, String>> {
        self.format_result.take()
    }
    pub fn take_organize_imports(&mut self) -> Option<Result<Vec<CodeAction>, String>> {
        self.organize_imports_result.take()
    }
    pub fn take_quick_fix(&mut self) -> Option<Result<Vec<CodeAction>, String>> {
        self.quick_fix_result.take()
    }
    pub fn take_code_action_resolved(&mut self) -> Option<Result<Vec<DocumentEdit>, String>> {
        self.code_action_resolved.take()
    }
    pub fn take_document_symbols(&mut self) -> Option<Result<Vec<SymbolItem>, String>> {
        self.document_symbols.take()
    }
    pub fn take_workspace_symbols(&mut self) -> Option<Result<Vec<SymbolItem>, String>> {
        self.workspace_symbols.take()
    }
    pub fn document_version_matches(&self, uri: &str, version: i32) -> bool {
        self.document_versions
            .iter()
            .any(|(key, current)| same_uri(key, uri) && *current == version)
    }

    fn send(&mut self, command: ClientCommand) {
        if self.uri.is_none() {
            return;
        }
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        if sender.send(command).is_err() {
            self.status = "LSP connection stopped".to_owned();
            self.state = LspStatus::Error;
            self.sender = None;
            self.receiver = None;
            self.server_program = None;
            self.server_name = None;
            self.configuration = LspConfiguration::default();
        }
    }

    fn stop(&mut self) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(ClientCommand::Shutdown);
        }
        self.receiver = None;
        self.server_program = None;
        self.server_name = None;
        self.configuration = LspConfiguration::default();
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        self.stop();
    }
}
