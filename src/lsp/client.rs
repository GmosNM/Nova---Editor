use super::*;

fn uri_matches_fast(left: &str, right: &str) -> bool {
    left == right
        || (left.starts_with("file://")
            && right.starts_with("file://")
            && left.eq_ignore_ascii_case(right))
}

fn paths_match(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    let left_text = normalize_windows_extended_path(&left.to_string_lossy());
    let right_text = normalize_windows_extended_path(&right.to_string_lossy());
    if left_text.eq_ignore_ascii_case(&right_text) {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => {
            let left = normalize_windows_extended_path(&left.to_string_lossy());
            let right = normalize_windows_extended_path(&right.to_string_lossy());
            left.eq_ignore_ascii_case(&right)
        }
        _ => false,
    }
}

fn path_is_within(path: &Path, root: &Path) -> bool {
    if path.starts_with(root) {
        return true;
    }
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(path), Ok(root)) => path.starts_with(&root),
        _ => false,
    }
}

#[derive(Clone)]
struct ResolvedServer {
    program: PathBuf,
    args: Vec<String>,
    name: String,
    language_id: String,
}

#[derive(Clone, Copy)]
enum RequestTarget {
    Primary,
    Peer(usize),
}

fn merge_capabilities(target: &mut ServerCapabilities, source: &ServerCapabilities) {
    target.completion |= source.completion;
    target.hover |= source.hover;
    target.definition |= source.definition;
    target.declaration |= source.declaration;
    target.implementation |= source.implementation;
    target.type_definition |= source.type_definition;
    target.document_highlights |= source.document_highlights;
    target.references |= source.references;
    target.rename |= source.rename;
    target.document_symbols |= source.document_symbols;
    target.workspace_symbols |= source.workspace_symbols;
    target.code_action |= source.code_action;
    target.code_action_resolve |= source.code_action_resolve;
    target.formatting |= source.formatting;
    target.range_formatting |= source.range_formatting;
    target.on_type_formatting |= source.on_type_formatting;
    target.inlay_hints |= source.inlay_hints;
    target.signature_help |= source.signature_help;
    target.semantic_tokens |= source.semantic_tokens;
    target.code_lens |= source.code_lens;
    target.folding_ranges |= source.folding_ranges;
    target.document_links |= source.document_links;
    target.call_hierarchy |= source.call_hierarchy;
    target.type_hierarchy |= source.type_hierarchy;
    target.selection_ranges |= source.selection_ranges;
    target.pull_diagnostics |= source.pull_diagnostics;
    target.incremental_sync |= source.incremental_sync;
    target.workspace_folders |= source.workspace_folders;
    target.execute_command |= source.execute_command;
    for token_type in &source.semantic_token_types {
        if !target.semantic_token_types.contains(token_type) {
            target.semantic_token_types.push(token_type.clone());
        }
    }
    for modifier in &source.semantic_token_modifiers {
        if !target.semantic_token_modifiers.contains(modifier) {
            target.semantic_token_modifiers.push(modifier.clone());
        }
    }
}

fn supports_server_feature(capabilities: &ServerCapabilities, feature: &str) -> bool {
    capabilities.enabled_feature_count() == 0 || capabilities.supports(feature)
}

fn preference_rank(server: &ResolvedServer, preferred: Option<&str>) -> u8 {
    let Some(preferred) = preferred.map(str::trim).filter(|value| !value.is_empty()) else {
        return 0;
    };
    let preferred = preferred.to_ascii_lowercase();
    let name = server.name.to_ascii_lowercase();
    let program = server
        .program
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let stem = program
        .rsplit_once('.')
        .map(|(value, _)| value)
        .unwrap_or(program.as_str());
    if preferred == name || preferred == program || preferred == stem {
        0
    } else if name.contains(&preferred)
        || preferred.contains(&name)
        || program.contains(&preferred)
        || preferred.contains(stem)
    {
        1
    } else {
        2
    }
}

impl Default for LspClient {
    fn default() -> Self {
        Self {
            uri: None,
            active_source: None,
            root: None,
            server_program: None,
            server_name: None,
            extension_servers: Vec::new(),
            diagnostics_suppressed: false,
            configuration: LspConfiguration::default(),
            #[cfg(test)]
            server_override: None,
            open_request: None,
            capabilities: ServerCapabilities::default(),
            progress: Vec::new(),
            trace: VecDeque::new(),
            server_logs: Vec::new(),
            recovery_attempts: 0,
            sender: None,
            receiver: None,
            peers: Vec::new(),
            aggregate_capabilities: ServerCapabilities::default(),
            merged_diagnostics: Vec::new(),
            servers_dirty: false,
            repaint_context: None,
            version: 1,
            document_versions: HashMap::new(),
            completion_token: 0,
            completion_open: false,
            completions: Vec::new(),
            completion_prefix: String::new(),
            diagnostics: Vec::new(),
            extension_diagnostics: None,
            js_diagnostics: Vec::new(),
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
            navigation: None,
            document_highlights_token: 0,
            document_highlights: Vec::new(),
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
            workspace_symbol_cache: HashMap::new(),
            workspace_symbol_query: String::new(),
            document_symbols: None,
            workspace_symbols: None,
            semantic_tokens_token: 0,
            semantic_tokens: Vec::new(),
            code_lens_token: 0,
            code_lenses: Vec::new(),
            folding_ranges_token: 0,
            folding_ranges: Vec::new(),
            document_links_token: 0,
            document_links: Vec::new(),
            selection_ranges_token: 0,
            selection_ranges: Vec::new(),
            call_hierarchy_token: 0,
            call_hierarchy_prepared: None,
            call_hierarchy_incoming: None,
            type_hierarchy_token: 0,
            type_hierarchy_prepared: None,
            type_hierarchy_supertypes: None,
            execute_command_token: 0,
            execute_command_result: None,
            last_error: None,
            last_server_log: None,
            state: LspStatus::NoServer,
            status: "No language server for the current document".to_owned(),
        }
    }
}

fn update_progress_list(
    progress_list: &mut Vec<ProgressState>,
    token: String,
    kind: Option<&str>,
    title: Option<String>,
    message: Option<String>,
    percentage: Option<u32>,
    cancellable: Option<bool>,
    done: bool,
) {
    if done || kind == Some("end") {
        progress_list.retain(|progress| progress.token != token);
    } else if let Some(existing) = progress_list.iter_mut().find(|progress| progress.token == token)
    {
        if let Some(title) = title {
            existing.title = title;
        }
        if message.is_some() {
            existing.message = message;
        }
        if percentage.is_some() {
            existing.percentage = percentage;
        }
        if let Some(cancellable) = cancellable {
            existing.cancellable = cancellable;
        }
        existing.done = false;
    } else {
        progress_list.push(ProgressState {
            token,
            title: title.unwrap_or_default(),
            message,
            percentage,
            cancellable: cancellable.unwrap_or(false),
            done: false,
        });
    }
}

impl LspClient {
    pub fn set_repaint_context(&mut self, context: eframe::egui::Context) {
        self.repaint_context = Some(context);
    }

    pub fn set_extension_servers(&mut self, mut servers: Vec<ExtensionLspServer>) -> bool {
        servers.sort_by(|left, right| {
            left.language
                .cmp(&right.language)
                .then(left.program.cmp(&right.program))
                .then(left.name.cmp(&right.name))
                .then(left.args.cmp(&right.args))
                .then(left.file_extensions.cmp(&right.file_extensions))
                .then(left.install_hint.cmp(&right.install_hint))
        });
        servers.dedup();
        if self.extension_servers == servers {
            return false;
        }
        self.extension_servers = servers;
        self.servers_dirty = true;
        true
    }

    pub fn set_diagnostics_suppressed(&mut self, suppressed: bool) {
        if self.diagnostics_suppressed == suppressed {
            return;
        }
        self.diagnostics_suppressed = suppressed;
        if suppressed {
            let had_diagnostics = !self.diagnostics.is_empty()
                || self
                    .peers
                    .iter()
                    .any(|peer| !peer.active_diagnostics.is_empty());
            if had_diagnostics {
                self.diagnostics.clear();
                for peer in &mut self.peers {
                    peer.active_diagnostics.clear();
                }
                self.rebuild_merged_diagnostics();
                self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
            }
            self.diagnostics_token = self.diagnostics_token.wrapping_add(1);
        }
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
    pub(crate) fn set_capabilities_for_test(&mut self, capabilities: ServerCapabilities) {
        self.capabilities = capabilities;
    }

    #[cfg(test)]
    pub(crate) fn signature_connection_for_test(&mut self) -> impl Sized + use<> {
        let (sender, receiver) = mpsc::channel::<ClientCommand>();
        self.uri = Some("file:///C:/test.rs".to_owned());
        self.sender = Some(sender);
        receiver
    }

    #[cfg(test)]
    pub(crate) fn set_server_override_for_test(
        &mut self,
        program: PathBuf,
        args: &'static [&'static str],
        server_name: &'static str,
    ) {
        self.server_override = Some((program, args, server_name));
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
        self.open_document_internal(path, workspace_root, source, configuration, false);
    }

    fn launch_worker(
        &self,
        program: PathBuf,
        args: Vec<String>,
        server_name: String,
        file_path: PathBuf,
        root: Option<PathBuf>,
        uri: String,
        language_id: String,
        version: i32,
        source: String,
        configuration: LspConfiguration,
    ) -> (Sender<ClientCommand>, Receiver<ClientEvent>) {
        let (sender, commands) = mpsc::channel();
        let (event_sender, receiver) = mpsc::channel();
        let events = WakingEventSender {
            sender: event_sender,
            context: self.repaint_context.clone(),
        };
        thread::spawn(move || {
            run_lsp_worker(
                program,
                args,
                server_name,
                file_path,
                root,
                uri,
                language_id,
                version,
                source,
                configuration,
                commands,
                events,
            );
        });
        (sender, receiver)
    }

    fn open_document_internal(
        &mut self,
        path: &Path,
        workspace_root: Option<&Path>,
        source: &str,
        configuration: &LspConfiguration,
        recovering: bool,
    ) {
        let uri = path_to_uri(path);
        let workspace_root_owned = workspace_root.map(Path::to_path_buf);
        let root = workspace_root_owned
            .clone()
            .or_else(|| path.parent().map(Path::to_path_buf));
        let mut language = language_for_path(path);
        let matching_path_server = self
            .extension_servers
            .iter()
            .find(|server| extension_server_matches_path(server, path))
            .cloned();
        if let Some(server) = matching_path_server.as_ref() {
            let unsupported_builtin = language
                .as_deref()
                .is_some_and(|language| server_spec(language).is_none());
            let known_extension_language = language.as_deref().is_some_and(|language| {
                self.extension_servers
                    .iter()
                    .any(|candidate| candidate.language.eq_ignore_ascii_case(language))
            });
            if language.is_none() || (unsupported_builtin && !known_extension_language) {
                language = Some(server.language.clone());
            }
        }
        let mut configuration = configuration.clone();
        if language.as_deref() != Some("python") {
            configuration.python_environment = None;
        }
        if !recovering {
            self.recovery_attempts = 0;
        }
        if !self.servers_dirty
            && self.uri.as_deref() == Some(&uri)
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
        let extension_candidates: Vec<ExtensionLspServer> = self
            .extension_servers
            .iter()
            .filter(|server| server.language.eq_ignore_ascii_case(&language))
            .cloned()
            .collect();
        let extension_requested = !extension_candidates.is_empty();
        let builtin_spec = server_spec(&language).map(|(language_id, candidates, hint)| {
            (
                language_id,
                candidates,
                hint,
                prioritize_candidates(candidates, configuration.preferred_server(&language)),
            )
        });
        if !extension_requested && builtin_spec.is_none() {
            self.deactivate_document();
            self.status = format!("No language server configured for {language}");
            return;
        }
        let language_id = builtin_spec
            .as_ref()
            .map(|(language_id, _, _, _)| *language_id)
            .unwrap_or(language.as_str());
        let install_hint = builtin_spec
            .as_ref()
            .map(|(_, _, hint, _)| *hint)
            .unwrap_or("the extension language server");
        let mut resolved: Vec<ResolvedServer> = Vec::new();
        let mut missing_extension: Option<ExtensionLspServer> = None;
        for server in &extension_candidates {
            if let Some(program) = find_extension_server(server) {
                resolved.push(ResolvedServer {
                    program,
                    args: server.args.clone(),
                    name: server.name.clone(),
                    language_id: language_id.to_owned(),
                });
            } else if missing_extension.is_none() {
                missing_extension = Some(server.clone());
            }
        }
        if extension_requested && resolved.is_empty() {
            self.deactivate_document();
            if let Some(server) = missing_extension.as_ref() {
                let hint = if server.install_hint.trim().is_empty() {
                    server.name.as_str()
                } else {
                    server.install_hint.trim()
                };
                self.status = format!(
                    "LSP: extension server `{}` command `{}` not found ({hint})",
                    server.name, server.program
                );
            }
            return;
        }
        #[cfg(test)]
        let test_override = if extension_requested {
            None
        } else {
            self.server_override.clone().map(|(program, args, name)| ResolvedServer {
                program,
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                name: name.to_owned(),
                language_id: language_id.to_owned(),
            })
        };
        #[cfg(test)]
        let use_builtin = extension_requested || test_override.is_none();
        #[cfg(not(test))]
        let use_builtin = true;
        let builtin_resolved = if use_builtin {
            builtin_spec
                .as_ref()
                .and_then(|(spec_language_id, _, _, ordered)| {
                    find_server(ordered).map(|(program, args, name)| ResolvedServer {
                        program,
                        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                        name: name.to_owned(),
                        language_id: (*spec_language_id).to_owned(),
                            })
                })
        } else {
            None
        };
        #[cfg(test)]
        let builtin_resolved = if let Some(spec) = test_override {
            resolved.push(spec);
            None
        } else {
            builtin_resolved
        };
        if let Some(spec) = builtin_resolved {
            resolved.push(spec);
        }
        if resolved.is_empty() {
            self.deactivate_document();
            if let Some(server) = missing_extension.as_ref().or(extension_candidates.first()) {
                let hint = if server.install_hint.trim().is_empty() {
                    server.name.as_str()
                } else {
                    server.install_hint.trim()
                };
                self.status = format!(
                    "LSP: extension server `{}` command `{}` not found ({hint})",
                    server.name, server.program
                );
            } else {
                self.status = format!("LSP: install {install_hint} and add it to PATH ({language})");
            }
            return;
        }
        if let Some(preferred) = configuration.preferred_server(&language) {
            resolved.sort_by_key(|server| preference_rank(server, Some(preferred)));
        }
        let mut deduped: Vec<ResolvedServer> = Vec::new();
        for server in resolved {
            if !deduped.iter().any(|existing| {
                existing.program == server.program
                    && existing.args == server.args
                    && existing.name == server.name
            }) {
                deduped.push(server);
            }
        }
        resolved = deduped;
        let primary = resolved.remove(0);
        let plan_matches = self.peers.len() == resolved.len()
            && self.peers.iter().zip(resolved.iter()).all(|(peer, spec)| {
                peer.program == spec.program
                    && peer.args == spec.args
                    && peer.name == spec.name
                    && peer.language_id == spec.language_id
            });

        if can_reuse_server(
            self.sender.is_some(),
            self.root.as_deref(),
            self.server_program.as_deref(),
            root.as_deref(),
            primary.program.as_path(),
        ) && self.configuration == configuration
            && plan_matches
        {
            if self.activate_document(uri.clone(), &primary.language_id, source) {
                self.servers_dirty = false;
                return;
            }
        }

        if let Some(sender) = self.sender.take() {
            let _ = sender.send(ClientCommand::Shutdown);
        }
        self.stop_peers();
        self.receiver = None;
        self.server_program = None;
        self.server_name = None;
        self.root = None;
        self.configuration = LspConfiguration::default();

        self.clear_active_document_state();
        self.workspace_symbol_cache.clear();
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
        self.capabilities = ServerCapabilities::default();
        self.aggregate_capabilities = ServerCapabilities::default();
        self.merged_diagnostics.clear();
        self.progress.clear();
        self.last_error = None;
        self.last_server_log = None;
        let request = ActiveDocumentRequest {
            path: path.to_path_buf(),
            workspace_root: workspace_root_owned,
            configuration: configuration.clone(),
        };
        self.open_request = Some(request.clone());

        self.uri = Some(uri.clone());
        self.active_source = Some(source.to_owned());
        self.root = root.clone();
        let version = self.next_document_version(&uri);
        self.workspace_diagnostics
            .remove(&(root.clone(), canonical_uri(&uri)));
        let (sender, receiver) = self.launch_worker(
            primary.program.clone(),
            primary.args,
            primary.name.clone(),
            path.to_path_buf(),
            root.clone(),
            uri.clone(),
            primary.language_id.clone(),
            version,
            source.to_owned(),
            configuration.clone(),
        );
        self.sender = Some(sender);
        self.receiver = Some(receiver);
        self.server_program = Some(primary.program);
        self.server_name = Some(primary.name.clone());
        self.configuration = configuration.clone();
        self.status = format!("LSP: starting {}", primary.name);
        self.state = LspStatus::Connecting;

        let mut peers = Vec::new();
        for spec in resolved {
            let (sender, receiver) = self.launch_worker(
                spec.program.clone(),
                spec.args.clone(),
                spec.name.clone(),
                path.to_path_buf(),
                root.clone(),
                uri.clone(),
                spec.language_id.clone(),
                version,
                source.to_owned(),
                configuration.clone(),
            );
            peers.push(PeerServer {
                name: spec.name.clone(),
                program: spec.program,
                args: spec.args,
                language_id: spec.language_id,
                root: root.clone(),
                configuration: configuration.clone(),
                sender: Some(sender),
                receiver: Some(receiver),
                capabilities: ServerCapabilities::default(),
                progress: Vec::new(),
                recovery_attempts: 0,
                state: LspStatus::Connecting,
                status: format!("LSP: starting {}", spec.name),
                last_error: None,
                last_server_log: None,
                open_request: Some(request.clone()),
                active_diagnostics: Vec::new(),
                workspace_diagnostics: HashMap::new(),
            });
        }
        self.peers = peers;
        self.servers_dirty = false;
        self.recompute_aggregate_capabilities();
        self.rebuild_merged_diagnostics();
    }

    fn stop_peers(&mut self) {
        for peer in self.peers.drain(..) {
            if let Some(sender) = peer.sender {
                let _ = sender.send(ClientCommand::Shutdown);
            }
        }
        self.recompute_aggregate_capabilities();
        self.rebuild_merged_diagnostics();
    }

    fn recompute_aggregate_capabilities(&mut self) {
        let mut merged = self.capabilities.clone();
        for peer in &self.peers {
            merge_capabilities(&mut merged, &peer.capabilities);
        }
        self.aggregate_capabilities = merged;
    }

    fn rebuild_merged_diagnostics(&mut self) {
        let mut merged = self.diagnostics.clone();
        for peer in &self.peers {
            merged.extend(peer.active_diagnostics.iter().cloned());
        }
        self.merged_diagnostics = merged;
    }

    fn clear_peer_active_diagnostics(&mut self) {
        let mut changed = false;
        for peer in &mut self.peers {
            if !peer.active_diagnostics.is_empty() {
                peer.active_diagnostics.clear();
                changed = true;
            }
        }
        if changed {
            self.rebuild_merged_diagnostics();
        }
    }

    fn has_any_sender(&self) -> bool {
        self.sender.is_some() || self.peers.iter().any(|peer| peer.sender.is_some())
    }

    fn target_for_feature(&self, feature: &str) -> Option<RequestTarget> {
        if self.sender.is_some() && supports_server_feature(&self.capabilities, feature) {
            return Some(RequestTarget::Primary);
        }
        for (index, peer) in self.peers.iter().enumerate() {
            if peer.sender.is_some() && supports_server_feature(&peer.capabilities, feature) {
                return Some(RequestTarget::Peer(index));
            }
        }
        None
    }

    fn supporting_targets(&self, feature: &str) -> Vec<RequestTarget> {
        let mut targets = Vec::new();
        if self.sender.is_some() && supports_server_feature(&self.capabilities, feature) {
            targets.push(RequestTarget::Primary);
        }
        for (index, peer) in self.peers.iter().enumerate() {
            if peer.sender.is_some() && supports_server_feature(&peer.capabilities, feature) {
                targets.push(RequestTarget::Peer(index));
            }
        }
        targets
    }

    fn send_to(&mut self, target: RequestTarget, command: ClientCommand) {
        match target {
            RequestTarget::Primary => self.send(command),
            RequestTarget::Peer(index) => {
                if self.uri.is_none() {
                    return;
                }
                let failed = {
                    let Some(peer) = self.peers.get_mut(index) else {
                        return;
                    };
                    let Some(sender) = peer.sender.as_ref() else {
                        return;
                    };
                    if sender.send(command).is_err() {
                        peer.status = "LSP connection stopped".to_owned();
                        peer.state = LspStatus::Error;
                        peer.sender = None;
                        peer.receiver = None;
                        peer.capabilities = ServerCapabilities::default();
                        peer.progress.clear();
                        peer.configuration = LspConfiguration::default();
                        true
                    } else {
                        false
                    }
                };
                if failed {
                    self.recompute_aggregate_capabilities();
                }
            }
        }
    }

    fn send_to_all(&mut self, command: ClientCommand) {
        self.send(command.clone());
        for index in 0..self.peers.len() {
            self.send_to(RequestTarget::Peer(index), command.clone());
        }
    }

    pub fn deactivate_document(&mut self) {
        self.stop_peers();
        self.clear_active_document_state();
        self.active_source = None;
        self.open_request = None;
        self.capabilities = ServerCapabilities::default();
        self.aggregate_capabilities = ServerCapabilities::default();
        self.progress.clear();
        self.configuration = LspConfiguration::default();
        self.state = LspStatus::NoServer;
        self.status = "No language server for the current document".to_owned();
        self.last_error = None;
        self.last_server_log = None;
    }

    pub fn capabilities(&self) -> &ServerCapabilities {
        if self.peers.is_empty() {
            &self.capabilities
        } else {
            &self.aggregate_capabilities
        }
    }

    pub fn effective_state(&self) -> LspStatus {
        if self.peers.is_empty() {
            return self.state;
        }
        let mut state = LspStatus::NoServer;
        for candidate in std::iter::once(self.state).chain(self.peers.iter().map(|peer| peer.state))
        {
            state = match (state, candidate) {
                (_, LspStatus::Error) | (LspStatus::Error, _) => LspStatus::Error,
                (_, LspStatus::Connecting) | (LspStatus::Connecting, _) => LspStatus::Connecting,
                (_, LspStatus::Indexing) | (LspStatus::Indexing, _) => LspStatus::Indexing,
                (_, LspStatus::Warning) | (LspStatus::Warning, _) => LspStatus::Warning,
                (LspStatus::NoServer, LspStatus::Connected)
                | (LspStatus::Connected, LspStatus::Connected) => LspStatus::Connected,
                (current, _) => current,
            };
        }
        state
    }

    pub fn effective_status(&self) -> String {
        if self.peers.is_empty() {
            return self.status.clone();
        }
        let mut parts: Vec<String> = Vec::new();
        for status in std::iter::once(&self.status).chain(self.peers.iter().map(|peer| &peer.status))
        {
            let status = status.trim();
            if !status.is_empty() && !parts.iter().any(|part| part == status) {
                parts.push(status.to_owned());
            }
        }
        parts.join(" · ")
    }

    pub fn server_name_label(&self) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        for name in std::iter::once(self.server_name.as_deref())
            .chain(self.peers.iter().map(|peer| Some(peer.name.as_str())))
            .flatten()
        {
            let name = name.trim();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        (!names.is_empty()).then(|| names.join(" + "))
    }

    pub fn server_program_label(&self) -> Option<String> {
        let mut programs: Vec<String> = Vec::new();
        for program in std::iter::once(self.server_program.as_deref())
            .chain(self.peers.iter().map(|peer| Some(peer.program.as_path())))
            .flatten()
        {
            let program = program.display().to_string();
            if !program.is_empty() && !programs.contains(&program) {
                programs.push(program);
            }
        }
        (!programs.is_empty()).then(|| programs.join(" · "))
    }

    #[cfg(test)]
    pub fn progress(&self) -> &[ProgressState] {
        &self.progress
    }

    pub fn active_progress_label(&self) -> Option<String> {
        let progress = self
            .progress
            .iter()
            .rev()
            .find(|progress| !progress.done)
            .or_else(|| {
                self.peers
                    .iter()
                    .rev()
                    .find_map(|peer| peer.progress.iter().rev().find(|progress| !progress.done))
            })?;
        let mut label = progress.title.clone();
        if let Some(message) = progress.message.as_deref()
            && !message.trim().is_empty()
        {
            if !label.is_empty() {
                label.push_str(": ");
            }
            label.push_str(message);
        }
        if let Some(percentage) = progress.percentage {
            label.push_str(&format!(" ({percentage}%)"));
        }
        Some(label)
    }

    pub fn cancel_pending_requests(&mut self) -> bool {
        let mut sent = false;
        if let Some(sender) = &self.sender
            && sender.send(ClientCommand::CancelAll).is_ok()
        {
            sent = true;
        }
        for peer in &mut self.peers {
            if let Some(sender) = &peer.sender
                && sender.send(ClientCommand::CancelAll).is_ok()
            {
                sent = true;
            }
            peer.progress.clear();
        }
        if !sent {
            return false;
        }
        self.progress.clear();
        self.diagnostics_token = self.diagnostics_token.wrapping_add(1);
        self.completion_token = self.completion_token.wrapping_add(1);
        self.hover_token = self.hover_token.wrapping_add(1);
        self.signature_token = self.signature_token.wrapping_add(1);
        self.references_token = self.references_token.wrapping_add(1);
        self.rename_token = self.rename_token.wrapping_add(1);
        self.action_token = self.action_token.wrapping_add(1);
        self.inlay_token = self.inlay_token.wrapping_add(1);
        self.document_symbols_token = self.document_symbols_token.wrapping_add(1);
        self.workspace_symbols_token = self.workspace_symbols_token.wrapping_add(1);
        self.semantic_tokens_token = self.semantic_tokens_token.wrapping_add(1);
        self.code_lens_token = self.code_lens_token.wrapping_add(1);
        self.folding_ranges_token = self.folding_ranges_token.wrapping_add(1);
        self.document_links_token = self.document_links_token.wrapping_add(1);
        self.document_highlights_token = self.document_highlights_token.wrapping_add(1);
        self.selection_ranges_token = self.selection_ranges_token.wrapping_add(1);
        self.call_hierarchy_token = self.call_hierarchy_token.wrapping_add(1);
        self.type_hierarchy_token = self.type_hierarchy_token.wrapping_add(1);
        self.execute_command_token = self.execute_command_token.wrapping_add(1);
        true
    }

    pub fn trace_entries(&self) -> Vec<String> {
        self.trace.iter().cloned().collect()
    }

    pub fn server_logs(&self) -> &[String] {
        &self.server_logs
    }

    pub fn recovery_attempts(&self) -> u8 {
        self.peers
            .iter()
            .map(|peer| peer.recovery_attempts)
            .max()
            .unwrap_or(0)
            .max(self.recovery_attempts)
    }

    pub fn active_document_key(&self) -> Option<(String, i32)> {
        self.uri
            .as_ref()
            .map(|uri| (uri.clone(), self.version))
    }

    pub fn workspace_symbol_cache_len(&self) -> usize {
        self.workspace_symbol_cache.len()
    }

    pub fn set_extension_diagnostics(&mut self, path: Option<&Path>, mut items: Vec<Diagnostic>) {
        items.sort_by(|left, right| {
            left.line
                .cmp(&right.line)
                .then(left.start.cmp(&right.start))
                .then(left.severity.cmp(&right.severity))
                .then_with(|| left.message.cmp(&right.message))
        });
        let unchanged = match (&self.extension_diagnostics, &path) {
            (Some((cached, existing)), Some(path)) => {
                cached == path
                    && existing.len() == items.len()
                    && existing.iter().zip(items.iter()).all(|(left, right)| {
                        left.line == right.line
                            && left.end_line == right.end_line
                            && left.start == right.start
                            && left.end == right.end
                            && left.severity == right.severity
                            && left.message == right.message
                            && left.raw == right.raw
                    })
            }
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        let next = path.map(|path| (path.to_path_buf(), items));
        self.extension_diagnostics = next;
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
    }

    pub fn extension_diagnostics_for_path(&self, path: &Path) -> Vec<Diagnostic> {
        let mut items: Vec<Diagnostic> = self
            .extension_diagnostics
            .as_ref()
            .filter(|(cached, _)| paths_match(cached, path))
            .map(|(_, items)| items.clone())
            .unwrap_or_default();
        for (cached, cached_items) in &self.js_diagnostics {
            if paths_match(cached, path) {
                items.extend(cached_items.iter().cloned());
            }
        }
        items
    }

    pub fn set_js_diagnostics(&mut self, mut entries: Vec<(PathBuf, Vec<Diagnostic>)>) {
        for (_, items) in &mut entries {
            items.retain(|item| !item.message.trim().is_empty());
            items.sort_by(|left, right| {
                left.line
                    .cmp(&right.line)
                    .then(left.start.cmp(&right.start))
                    .then(left.severity.cmp(&right.severity))
                    .then_with(|| left.message.cmp(&right.message))
            });
        }
        entries.retain(|(_, items)| !items.is_empty());
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        let unchanged = self.js_diagnostics.len() == entries.len()
            && self
                .js_diagnostics
                .iter()
                .zip(entries.iter())
                .all(|((left_path, left_items), (right_path, right_items))| {
                    paths_match(left_path, right_path)
                        && left_items.len() == right_items.len()
                        && left_items.iter().zip(right_items.iter()).all(|(left, right)| {
                            left.line == right.line
                                && left.end_line == right.end_line
                                && left.start == right.start
                                && left.end == right.end
                                && left.severity == right.severity
                                && left.message == right.message
                                && left.raw == right.raw
                        })
                });
        if unchanged {
            return;
        }
        self.js_diagnostics = entries;
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
    }

    pub fn clear_diagnostics(&mut self) {
        self.diagnostics.clear();
        self.extension_diagnostics = None;
        self.js_diagnostics.clear();
        self.workspace_diagnostics.clear();
        for peer in &mut self.peers {
            peer.active_diagnostics.clear();
            peer.workspace_diagnostics.clear();
        }
        self.rebuild_merged_diagnostics();
        self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
    }

    pub fn restart(&mut self) -> bool {
        let Some(request) = self.open_request.as_ref().map(|request| {
            (
                request.path.clone(),
                request.workspace_root.clone(),
                request.configuration.clone(),
            )
        }) else {
            return false;
        };
        let Some(source) = self.active_source.clone() else {
            return false;
        };
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(ClientCommand::Shutdown);
        }
        self.stop_peers();
        self.receiver = None;
        self.uri = None;
        self.root = None;
        self.server_program = None;
        self.server_name = None;
        self.capabilities = ServerCapabilities::default();
        self.aggregate_capabilities = ServerCapabilities::default();
        self.progress.clear();
        self.recovery_attempts = 0;
        self.record_trace("restart requested".to_owned());
        self.open_document_internal(
            &request.0,
            request.1.as_deref(),
            &source,
            &request.2,
            false,
        );
        self.has_any_sender()
    }

    fn record_trace(&mut self, line: String) {
        if self.trace.len() >= 200 {
            self.trace.pop_front();
        }
        self.trace.push_back(line);
    }

    fn maybe_recover(&mut self) -> bool {
        const MAX_RECOVERY_ATTEMPTS: u8 = 2;
        if self.recovery_attempts >= MAX_RECOVERY_ATTEMPTS {
            return false;
        }
        let Some(request) = self.open_request.as_ref().map(|request| {
            (
                request.path.clone(),
                request.workspace_root.clone(),
                request.configuration.clone(),
            )
        }) else {
            return false;
        };
        let Some(source) = self.active_source.clone() else {
            return false;
        };
        self.recovery_attempts = self.recovery_attempts.saturating_add(1);
        self.record_trace(format!(
            "server disconnected; recovery attempt {}",
            self.recovery_attempts
        ));
        self.open_document_internal(
            &request.0,
            request.1.as_deref(),
            &source,
            &request.2,
            true,
        );
        self.has_any_sender()
    }

    fn maybe_recover_peer(&mut self, index: usize) -> bool {
        const MAX_RECOVERY_ATTEMPTS: u8 = 2;
        let Some(uri) = self.uri.clone() else {
            return false;
        };
        let Some(source) = self.active_source.clone() else {
            return false;
        };
        let Some(peer) = self.peers.get(index) else {
            return false;
        };
        if peer.recovery_attempts >= MAX_RECOVERY_ATTEMPTS || peer.open_request.is_none() {
            return false;
        }
        let attempts = peer.recovery_attempts.saturating_add(1);
        let request = peer.open_request.clone().expect("peer open request checked");
        let program = peer.program.clone();
        let args = peer.args.clone();
        let name = peer.name.clone();
        let language_id = peer.language_id.clone();
        let root = peer.root.clone();
        {
            let peer = &mut self.peers[index];
            peer.recovery_attempts = attempts;
            peer.sender = None;
            peer.receiver = None;
            peer.capabilities = ServerCapabilities::default();
            peer.progress.clear();
            peer.configuration = LspConfiguration::default();
            peer.state = LspStatus::Connecting;
            peer.status = format!("LSP: restarting {name}");
            peer.last_error = None;
        }
        self.record_trace(format!(
            "{name} disconnected; recovery attempt {attempts}"
        ));
        let (sender, receiver) = self.launch_worker(
            program,
            args,
            name,
            request.path.clone(),
            root,
            uri,
            language_id,
            self.version,
            source,
            request.configuration.clone(),
        );
        let peer = &mut self.peers[index];
        peer.sender = Some(sender);
        peer.receiver = Some(receiver);
        peer.open_request = Some(request);
        self.recompute_aggregate_capabilities();
        true
    }

    pub fn has_active_document(&self) -> bool {
        self.uri.is_some() && self.has_any_sender()
    }

    pub fn error_detail(&self) -> Option<&str> {
        self.effective_error_detail()
    }

    pub fn effective_error_detail(&self) -> Option<&str> {
        self.last_error
            .as_deref()
            .or_else(|| self.peers.iter().find_map(|peer| peer.last_error.as_deref()))
    }

    pub fn server_log_tail(&self) -> Option<&str> {
        self.last_server_log.as_deref().or_else(|| {
            self.peers
                .iter()
                .rev()
                .find_map(|peer| peer.last_server_log.as_deref())
        })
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
        self.clear_peer_active_diagnostics();
        self.hover = None;
        self.hover_token += 1;
        self.hover_definition = None;
        self.clear_signature_help();
        self.definition = None;
        self.navigation = None;
        self.document_highlights_token += 1;
        self.document_highlights.clear();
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
        self.semantic_tokens_token += 1;
        self.semantic_tokens.clear();
        self.code_lens_token += 1;
        self.code_lenses.clear();
        self.folding_ranges_token += 1;
        self.folding_ranges.clear();
        self.document_links_token += 1;
        self.document_links.clear();
        self.selection_ranges_token += 1;
        self.selection_ranges.clear();
        self.call_hierarchy_token += 1;
        self.call_hierarchy_prepared = None;
        self.call_hierarchy_incoming = None;
        self.type_hierarchy_token += 1;
        self.type_hierarchy_prepared = None;
        self.type_hierarchy_supertypes = None;
        self.execute_command_token += 1;
        self.execute_command_result = None;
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
        self.uri = Some(uri.clone());
        self.active_source = Some(source.to_owned());
        let peer_languages: Vec<String> = self
            .peers
            .iter()
            .map(|peer| peer.language_id.clone())
            .collect();
        for (index, peer_language_id) in peer_languages.into_iter().enumerate() {
            self.send_to(
                RequestTarget::Peer(index),
                ClientCommand::SwitchDocument {
                    uri: uri.clone(),
                    language_id: peer_language_id,
                    version,
                    text: source.to_owned(),
                },
            );
        }
        true
    }

    pub fn change_document(&mut self, source: &str) {
        if self.uri.is_none() || !self.has_any_sender() {
            return;
        }
        self.version = self.version.saturating_add(1);
        self.diagnostics_token += 1;
        if let Some(uri) = self.uri.as_ref() {
            let canonical = canonical_uri(uri);
            self.document_versions.insert(uri.clone(), self.version);
            self.workspace_diagnostics
                .remove(&(self.root.clone(), canonical.clone()));
            for peer in &mut self.peers {
                peer.workspace_diagnostics
                    .remove(&(peer.root.clone(), canonical.clone()));
            }
        }
        self.active_source = Some(source.to_owned());
        self.inlay_token += 1;
        self.inlay_hints.clear();
        self.semantic_tokens_token += 1;
        self.semantic_tokens.clear();
        self.code_lenses.clear();
        self.folding_ranges.clear();
        self.document_links.clear();
        self.document_highlights_token += 1;
        self.document_highlights.clear();
        self.selection_ranges.clear();
        self.workspace_symbol_cache.clear();
        self.send_to_all(ClientCommand::Change {
            version: self.version,
            text: source.to_owned(),
        });
    }

    pub fn request_completion_for_prefix(&mut self, position: Position, prefix: &str) {
        self.completion_token += 1;
        self.completions.clear();
        self.completion_open = false;
        self.completion_prefix = prefix.to_owned();
        if let Some(uri) = self.uri.clone()
            && let Some(target) = self.target_for_feature("completion")
        {
            self.send_to(
                target,
                ClientCommand::Completion {
                    token: self.completion_token,
                    uri,
                    version: self.version,
                    position,
                },
            );
        }
    }

    pub fn request_hover(&mut self, position: Position) {
        self.hover_token += 1;
        self.hover = None;
        self.hover_definition = None;
        if let Some(target) = self.target_for_feature("hover") {
            self.send_to(
                target,
                ClientCommand::Hover {
                    token: self.hover_token,
                    position,
                },
            );
        }
    }

    pub fn request_hover_details(&mut self, position: Position) {
        self.hover_token += 1;
        let token = self.hover_token;
        self.hover = None;
        self.hover_definition = None;
        if let Some(target) = self.target_for_feature("hover") {
            self.send_to(target, ClientCommand::Hover { token, position });
            self.send_to(target, ClientCommand::HoverDefinition { token, position });
        }
    }

    pub fn request_definition(&mut self, position: Position) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("definition") else {
            return false;
        };
        self.definition = None;
        self.send_to(target, ClientCommand::Definition(position));
        true
    }

    pub fn request_navigation(&mut self, kind: NavigationKind, position: Position) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature(kind.feature()) else {
            return false;
        };
        self.navigation = None;
        self.send_to(target, ClientCommand::Navigation { kind, position });
        true
    }

    pub fn request_document_highlights(&mut self, position: Position) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("document_highlights") else {
            return false;
        };
        self.document_highlights_token += 1;
        self.document_highlights.clear();
        let token = self.document_highlights_token;
        let version = self.version;
        self.send_to(
            target,
            ClientCommand::DocumentHighlights {
                token,
                version,
                position,
            },
        );
        true
    }

    pub fn request_references(&mut self, position: Position) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("references") else {
            return false;
        };
        self.references_token += 1;
        self.references = None;
        self.send_to(
            target,
            ClientCommand::References {
                token: self.references_token,
                version: self.version,
                position,
            },
        );
        true
    }

    pub fn request_rename(&mut self, position: Position, new_name: String) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("rename") else {
            return false;
        };
        self.rename_token += 1;
        self.rename = None;
        self.send_to(
            target,
            ClientCommand::Rename {
                token: self.rename_token,
                version: self.version,
                position,
                new_name,
            },
        );
        true
    }

    #[cfg(test)]
    pub fn request_format(&mut self) -> bool {
        self.request_format_with_tab_size(4)
    }

    pub fn request_format_with_tab_size(&mut self, tab_size: u32) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("formatting") else {
            return false;
        };
        self.action_token += 1;
        self.format_result = None;
        self.send_to(
            target,
            ClientCommand::Format {
                token: self.action_token,
                version: self.version,
                tab_size: tab_size.clamp(1, 16),
            },
        );
        true
    }

    pub fn request_format_range(
        &mut self,
        start: Position,
        end: Position,
        tab_size: u32,
    ) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("range_formatting") else {
            if self.capabilities().enabled_feature_count() > 0 {
                self.status = "Language server does not support format selection".to_owned();
            }
            return false;
        };
        self.action_token += 1;
        self.format_result = None;
        self.send_to(
            target,
            ClientCommand::FormatRange {
                token: self.action_token,
                version: self.version,
                tab_size: tab_size.clamp(1, 16),
                start,
                end,
            },
        );
        true
    }

    pub fn request_format_on_type(&mut self, position: Position, ch: &str, tab_size: u32) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("on_type_formatting") else {
            return false;
        };
        self.action_token += 1;
        self.format_result = None;
        self.send_to(
            target,
            ClientCommand::FormatOnType {
                token: self.action_token,
                version: self.version,
                tab_size: tab_size.clamp(1, 16),
                position,
                character: ch.chars().take(1).collect(),
            },
        );
        true
    }

    pub fn request_organize_imports(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("code_action") else {
            return false;
        };
        self.action_token += 1;
        self.organize_imports_result = None;
        let end_line = self
            .active_source
            .as_deref()
            .map(|source| source.lines().count().max(1) as u32)
            .unwrap_or(1);
        self.send_to(
            target,
            ClientCommand::OrganizeImports {
                token: self.action_token,
                version: self.version,
                start: Position::default(),
                end: Position {
                    line: end_line,
                    character: 0,
                },
            },
        );
        true
    }

    pub fn save_document(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        self.diagnostics_token += 1;
        self.send_to_all(ClientCommand::Save);
        true
    }

    pub fn request_diagnostics(&mut self) -> bool {
        if self.diagnostics_suppressed || self.uri.is_none() {
            return false;
        }
        let targets = self.supporting_targets("pull_diagnostics");
        if targets.is_empty() {
            return false;
        }
        self.diagnostics_token += 1;
        for target in targets {
            self.send_to(
                target,
                ClientCommand::PullDiagnostics {
                    token: self.diagnostics_token,
                    version: self.version,
                },
            );
        }
        true
    }

    pub fn request_inlay_hints(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("inlay_hints") else {
            return false;
        };
        self.inlay_token += 1;
        let end_line = self
            .active_source
            .as_deref()
            .map(|source| source.lines().count().max(1) as u32)
            .unwrap_or(1);
        self.send_to(
            target,
            ClientCommand::InlayHints {
                token: self.inlay_token,
                version: self.version,
                end_line,
            },
        );
        true
    }

    pub fn inlay_hints(&self) -> &[InlayHint] {
        &self.inlay_hints
    }

    pub fn request_quick_fix(&mut self, position: Position) -> bool {
        self.request_quick_fix_with_only(position, None)
    }

    pub fn request_quick_fix_with_only(&mut self, position: Position, only: Option<&str>) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("code_action") else {
            return false;
        };
        self.action_token += 1;
        self.quick_fix_result = None;
        let diagnostics = self
            .diagnostics()
            .iter()
            .filter(|item| item.line <= position.line && item.end_line >= position.line)
            .cloned()
            .collect();
        self.send_to(
            target,
            ClientCommand::CodeActionsAt {
                token: self.action_token,
                version: self.version,
                position,
                diagnostics,
                only: only.map(str::to_owned),
            },
        );
        true
    }

    pub fn request_source_action(&mut self, kind: &str) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("code_action") else {
            return false;
        };
        self.action_token += 1;
        self.quick_fix_result = None;
        let end_line = self
            .active_source
            .as_deref()
            .map(|source| source.lines().count().max(1) as u32)
            .unwrap_or(1);
        let diagnostics = self.diagnostics().to_vec();
        self.send_to(
            target,
            ClientCommand::SourceAction {
                token: self.action_token,
                version: self.version,
                kind: kind.to_owned(),
                start: Position::default(),
                end: Position {
                    line: end_line,
                    character: 0,
                },
                diagnostics,
            },
        );
        true
    }

    pub fn resolve_code_action(&mut self, action: &CodeAction) -> bool {
        if self.uri.is_none() || !self.has_any_sender() || !action.resolvable {
            return false;
        }
        let Some(target) = self.target_for_feature("code_action_resolve") else {
            return false;
        };
        self.action_token += 1;
        self.code_action_resolved = None;
        self.send_to(
            target,
            ClientCommand::ResolveCodeAction {
                token: self.action_token,
                version: self.version,
                action: action.raw.clone(),
            },
        );
        true
    }

    pub fn request_document_symbols(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("document_symbols") else {
            return false;
        };
        self.document_symbols_token += 1;
        self.document_symbols = None;
        self.send_to(
            target,
            ClientCommand::DocumentSymbols {
                token: self.document_symbols_token,
                version: self.version,
            },
        );
        true
    }

    pub fn request_workspace_symbols(&mut self, query: String) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("workspace_symbols") else {
            return false;
        };
        self.workspace_symbols_token += 1;
        let cache_key = query.to_lowercase();
        if let Some(cached) = self.workspace_symbol_cache.get(&cache_key) {
            self.workspace_symbols = Some(Ok(cached.clone()));
            return true;
        }
        self.workspace_symbol_query = cache_key;
        self.workspace_symbols = None;
        self.send_to(
            target,
            ClientCommand::WorkspaceSymbols {
                token: self.workspace_symbols_token,
                query,
            },
        );
        true
    }

    pub fn request_semantic_tokens(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("semantic_tokens") else {
            return false;
        };
        self.semantic_tokens_token += 1;
        self.send_to(
            target,
            ClientCommand::SemanticTokens {
                token: self.semantic_tokens_token,
                version: self.version,
            },
        );
        true
    }

    pub fn semantic_tokens(&self) -> &[SemanticToken] {
        &self.semantic_tokens
    }

    pub fn request_code_lenses(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("code_lens") else {
            return false;
        };
        self.code_lens_token += 1;
        self.send_to(
            target,
            ClientCommand::CodeLens {
                token: self.code_lens_token,
                version: self.version,
            },
        );
        true
    }

    pub fn code_lenses(&self) -> &[CodeLensItem] {
        &self.code_lenses
    }

    pub fn request_folding_ranges(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("folding_ranges") else {
            return false;
        };
        self.folding_ranges_token += 1;
        self.send_to(
            target,
            ClientCommand::FoldingRanges {
                token: self.folding_ranges_token,
                version: self.version,
            },
        );
        true
    }

    pub fn folding_ranges(&self) -> &[FoldingRangeItem] {
        &self.folding_ranges
    }

    pub fn request_document_links(&mut self) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("document_links") else {
            return false;
        };
        self.document_links_token += 1;
        self.send_to(
            target,
            ClientCommand::DocumentLinks {
                token: self.document_links_token,
                version: self.version,
            },
        );
        true
    }

    pub fn document_links(&self) -> &[DocumentLinkItem] {
        &self.document_links
    }

    pub fn request_selection_ranges(&mut self, position: Position) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("selection_ranges") else {
            return false;
        };
        self.selection_ranges_token += 1;
        self.selection_ranges.clear();
        self.send_to(
            target,
            ClientCommand::SelectionRanges {
                token: self.selection_ranges_token,
                version: self.version,
                positions: vec![position],
            },
        );
        true
    }

    pub fn selection_ranges(&self) -> &[SelectionRangeItem] {
        &self.selection_ranges
    }

    pub fn request_call_hierarchy(&mut self, position: Position) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("call_hierarchy") else {
            return false;
        };
        self.call_hierarchy_token += 1;
        self.call_hierarchy_prepared = None;
        self.call_hierarchy_incoming = None;
        self.send_to(
            target,
            ClientCommand::CallHierarchyPrepare {
                token: self.call_hierarchy_token,
                version: self.version,
                position,
            },
        );
        true
    }

    pub fn request_incoming_calls(&mut self, item: &HierarchyItem) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("call_hierarchy") else {
            return false;
        };
        self.call_hierarchy_token += 1;
        self.call_hierarchy_incoming = None;
        self.send_to(
            target,
            ClientCommand::CallHierarchyIncoming {
                token: self.call_hierarchy_token,
                version: self.version,
                item: item.raw.clone(),
            },
        );
        true
    }

    pub fn take_call_hierarchy_prepared(&mut self) -> Option<Result<Vec<HierarchyItem>, String>> {
        self.call_hierarchy_prepared.take()
    }

    pub fn take_call_hierarchy_incoming(&mut self) -> Option<Result<Vec<HierarchyCall>, String>> {
        self.call_hierarchy_incoming.take()
    }

    pub fn request_type_hierarchy(&mut self, position: Position) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("type_hierarchy") else {
            return false;
        };
        self.type_hierarchy_token += 1;
        self.type_hierarchy_prepared = None;
        self.type_hierarchy_supertypes = None;
        self.send_to(
            target,
            ClientCommand::TypeHierarchyPrepare {
                token: self.type_hierarchy_token,
                version: self.version,
                position,
            },
        );
        true
    }

    pub fn request_supertypes(&mut self, item: &HierarchyItem) -> bool {
        if self.uri.is_none() || !self.has_any_sender() {
            return false;
        }
        let Some(target) = self.target_for_feature("type_hierarchy") else {
            return false;
        };
        self.type_hierarchy_token += 1;
        self.type_hierarchy_supertypes = None;
        self.send_to(
            target,
            ClientCommand::TypeHierarchySupertypes {
                token: self.type_hierarchy_token,
                version: self.version,
                item: item.raw.clone(),
            },
        );
        true
    }

    pub fn take_type_hierarchy_prepared(&mut self) -> Option<Result<Vec<HierarchyItem>, String>> {
        self.type_hierarchy_prepared.take()
    }

    pub fn take_type_hierarchy_supertypes(&mut self) -> Option<Result<Vec<HierarchyItem>, String>> {
        self.type_hierarchy_supertypes.take()
    }

    pub fn execute_command(&mut self, command: &str, arguments: Vec<Value>) -> bool {
        if self.uri.is_none() || !self.has_any_sender() || command.trim().is_empty() {
            return false;
        }
        let Some(target) = self.target_for_feature("execute_command") else {
            return false;
        };
        self.execute_command_token += 1;
        self.execute_command_result = None;
        self.send_to(
            target,
            ClientCommand::ExecuteCommand {
                token: self.execute_command_token,
                version: self.version,
                command: command.to_owned(),
                arguments,
            },
        );
        true
    }

    pub fn take_execute_command(&mut self) -> Option<Result<(), String>> {
        self.execute_command_result.take()
    }

    pub fn request_signature_help(&mut self, position: Position) {
        if self.uri.is_none() || !self.has_any_sender() {
            return;
        }
        let Some(target) = self.target_for_feature("signature_help") else {
            return;
        };
        self.signature_token += 1;
        self.signature_active = true;
        self.send_to(
            target,
            ClientCommand::SignatureHelp {
                token: self.signature_token,
                position,
            },
        );
    }

    pub fn poll(&mut self) {
        self.poll_primary();
        self.poll_peers();
    }

    fn poll_primary(&mut self) {
        let Some(receiver) = self.receiver.take() else {
            return;
        };
        let mut events = Vec::new();
        let mut disconnected = false;
        loop {
            match receiver.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        self.receiver = Some(receiver);
        for event in events {
            self.handle_primary_event(event);
        }
        if disconnected {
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
            self.state = LspStatus::Error;
            self.sender = None;
            self.receiver = None;
            self.server_program = None;
            self.server_name = None;
            self.capabilities = ServerCapabilities::default();
            self.progress.clear();
            self.configuration = LspConfiguration::default();
            self.recompute_aggregate_capabilities();
            self.rebuild_merged_diagnostics();
            let status = self.status.clone();
            if self.maybe_recover() {
                self.status = format!("LSP: server stopped; recovering ({status})");
            }
        }
    }

    fn poll_peers(&mut self) {
        let mut index = 0;
        while index < self.peers.len() {
            let Some(receiver) = self.peers[index].receiver.take() else {
                index += 1;
                continue;
            };
            let mut events = Vec::new();
            let mut disconnected = false;
            loop {
                match receiver.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            self.peers[index].receiver = Some(receiver);
            for event in events {
                self.handle_peer_event(index, event);
            }
            if disconnected {
                let status = {
                    let peer = &mut self.peers[index];
                    let status = peer
                        .last_error
                        .as_deref()
                        .map(str::to_owned)
                        .or_else(|| {
                            peer.last_server_log
                                .as_deref()
                                .map(|line| format!("LSP: {line}"))
                        })
                        .unwrap_or_else(|| "LSP connection stopped".to_owned());
                    peer.status = status.clone();
                    peer.state = LspStatus::Error;
                    peer.sender = None;
                    peer.receiver = None;
                    peer.capabilities = ServerCapabilities::default();
                    peer.progress.clear();
                    peer.configuration = LspConfiguration::default();
                    status
                };
                self.recompute_aggregate_capabilities();
                if self.maybe_recover_peer(index) {
                    if let Some(peer) = self.peers.get_mut(index) {
                        peer.status = format!("LSP: server stopped; recovering ({status})");
                    }
                }
            }
            index += 1;
        }
    }

    fn handle_primary_event(&mut self, event: ClientEvent) {
        match event {
            ClientEvent::Ready(name) if self.uri.is_some() => {
                self.status = format!("LSP: {name} connected; project loading may continue");
                self.state = LspStatus::Connected;
                self.last_error = None;
            }
            ClientEvent::Ready(_) => {}
            ClientEvent::Log(line) => {
                eprintln!("{line}");
                if self.server_logs.len() >= 50 {
                    self.server_logs.remove(0);
                }
                self.server_logs.push(line.clone());
                self.last_server_log = Some(line);
            }
            ClientEvent::Trace(line) => {
                if self.trace.len() >= 200 {
                    self.trace.pop_front();
                }
                self.trace.push_back(line);
            }
            ClientEvent::Capabilities(capabilities) => {
                self.capabilities = capabilities;
                self.recompute_aggregate_capabilities();
            }
            ClientEvent::Progress {
                token,
                kind,
                title,
                message,
                percentage,
                cancellable,
                done,
            } => {
                update_progress_list(
                    &mut self.progress,
                    token,
                    kind.as_deref(),
                    title,
                    message,
                    percentage,
                    cancellable,
                    done,
                );
            }
            ClientEvent::ServerStatus {
                health,
                quiescent,
                message,
            } if self.uri.is_some() => {
                self.state = match health.as_str() {
                    "error" => LspStatus::Error,
                    "warning" => LspStatus::Warning,
                    _ if !quiescent => LspStatus::Indexing,
                    _ => LspStatus::Connected,
                };
                self.status = message.unwrap_or_else(|| self.state.label().to_owned());
            }
            ClientEvent::ServerStatus { .. } => {}
            ClientEvent::Diagnostics {
                uri,
                version,
                items,
            } => {
                if !self.diagnostics_suppressed
                    && diagnostic_version_is_current(&self.document_versions, &uri, version)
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
                    self.rebuild_merged_diagnostics();
                }
            }
            ClientEvent::PulledDiagnostics {
                uri,
                token,
                version,
                items,
            } => {
                if !self.diagnostics_suppressed
                    && token == self.diagnostics_token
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
                    self.rebuild_merged_diagnostics();
                }
            }
            ClientEvent::Error(error) => {
                let status = format!("LSP: {error}");
                if self.last_error.is_none() {
                    self.last_error = Some(status.clone());
                }
                self.status = status;
                self.state = LspStatus::Error;
            }
            other => self.handle_response_event(other),
        }
    }

    fn handle_peer_event(&mut self, index: usize, event: ClientEvent) {
        match event {
            ClientEvent::Ready(name) => {
                if self.uri.is_some() {
                    if let Some(peer) = self.peers.get_mut(index) {
                        peer.status = format!("LSP: {name} connected; project loading may continue");
                        peer.state = LspStatus::Connected;
                        peer.last_error = None;
                    }
                }
            }
            ClientEvent::Log(line) => {
                eprintln!("{line}");
                if self.server_logs.len() >= 50 {
                    self.server_logs.remove(0);
                }
                self.server_logs.push(line.clone());
                if let Some(peer) = self.peers.get_mut(index) {
                    peer.last_server_log = Some(line);
                }
            }
            ClientEvent::Trace(line) => {
                if self.trace.len() >= 200 {
                    self.trace.pop_front();
                }
                self.trace.push_back(line);
            }
            ClientEvent::Capabilities(capabilities) => {
                if let Some(peer) = self.peers.get_mut(index) {
                    peer.capabilities = capabilities;
                }
                self.recompute_aggregate_capabilities();
            }
            ClientEvent::Progress {
                token,
                kind,
                title,
                message,
                percentage,
                cancellable,
                done,
            } => {
                if let Some(peer) = self.peers.get_mut(index) {
                    update_progress_list(
                        &mut peer.progress,
                        token,
                        kind.as_deref(),
                        title,
                        message,
                        percentage,
                        cancellable,
                        done,
                    );
                }
            }
            ClientEvent::ServerStatus {
                health,
                quiescent,
                message,
            } => {
                if self.uri.is_some() {
                    if let Some(peer) = self.peers.get_mut(index) {
                        peer.state = match health.as_str() {
                            "error" => LspStatus::Error,
                            "warning" => LspStatus::Warning,
                            _ if !quiescent => LspStatus::Indexing,
                            _ => LspStatus::Connected,
                        };
                        peer.status = message.unwrap_or_else(|| peer.state.label().to_owned());
                    }
                }
            }
            ClientEvent::Diagnostics {
                uri,
                version,
                items,
            } => {
                let active = self
                    .uri
                    .as_deref()
                    .is_some_and(|active_uri| same_uri(active_uri, &uri));
                if !self.diagnostics_suppressed
                    && diagnostic_version_is_current(&self.document_versions, &uri, version)
                    && (!active || version.is_none_or(|version| version == self.version))
                {
                    let root = self.root.clone();
                    if let Some(peer) = self.peers.get_mut(index) {
                        if active {
                            peer.active_diagnostics = items.clone();
                        }
                        store_workspace_diagnostics(
                            &mut peer.workspace_diagnostics,
                            root,
                            uri,
                            items,
                        );
                    }
                    self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
                    self.rebuild_merged_diagnostics();
                }
            }
            ClientEvent::PulledDiagnostics {
                uri,
                token,
                version,
                items,
            } => {
                let active = self
                    .uri
                    .as_deref()
                    .is_some_and(|active_uri| same_uri(active_uri, &uri));
                if !self.diagnostics_suppressed
                    && token == self.diagnostics_token
                    && active
                    && version == self.version
                    && diagnostic_version_is_current(&self.document_versions, &uri, Some(version))
                {
                    let root = self.root.clone();
                    if let Some(peer) = self.peers.get_mut(index) {
                        peer.active_diagnostics = items.clone();
                        store_workspace_diagnostics(
                            &mut peer.workspace_diagnostics,
                            root,
                            uri,
                            items,
                        );
                    }
                    self.diagnostic_revision = self.diagnostic_revision.wrapping_add(1);
                    self.rebuild_merged_diagnostics();
                }
            }
            ClientEvent::Error(error) => {
                if let Some(peer) = self.peers.get_mut(index) {
                    let status = format!("LSP: {error}");
                    if peer.last_error.is_none() {
                        peer.last_error = Some(status.clone());
                    }
                    peer.status = status;
                    peer.state = LspStatus::Error;
                }
            }
            other => self.handle_response_event(other),
        }
    }

    fn handle_response_event(&mut self, event: ClientEvent) {
        let event: Result<ClientEvent, TryRecvError> = Ok(event);
        match event {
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
                Ok(ClientEvent::Navigation { uri, kind, location })
                    if self
                        .uri
                        .as_deref()
                        .is_some_and(|active_uri| same_uri(active_uri, &uri)) =>
                {
                    if let Some(location) = location {
                        self.navigation = Some((kind, location));
                    }
                }
                Ok(ClientEvent::DocumentHighlights {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.document_highlights_token =>
                {
                    if version == self.version {
                        self.document_highlights = result.unwrap_or_default();
                    } else {
                        self.document_highlights.clear();
                    }
                }
                Ok(ClientEvent::DocumentHighlights { .. }) => {}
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
                    if let Ok(symbols) = &result {
                        if self.workspace_symbol_cache.len() >= 64 {
                            self.workspace_symbol_cache.clear();
                        }
                        self.workspace_symbol_cache
                            .insert(self.workspace_symbol_query.clone(), symbols.clone());
                    }
                    self.workspace_symbols = Some(result);
                }
                Ok(ClientEvent::SemanticTokens {
                    uri,
                    token,
                    version,
                    items,
                }) => {
                    if token == self.semantic_tokens_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                    {
                        self.semantic_tokens = items;
                    }
                }
                Ok(ClientEvent::CodeLens {
                    uri,
                    token,
                    version,
                    items,
                }) => {
                    if token == self.code_lens_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                    {
                        self.code_lenses = items;
                    }
                }
                Ok(ClientEvent::FoldingRanges {
                    uri,
                    token,
                    version,
                    items,
                }) => {
                    if token == self.folding_ranges_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                    {
                        self.folding_ranges = items;
                    }
                }
                Ok(ClientEvent::DocumentLinks {
                    uri,
                    token,
                    version,
                    items,
                }) => {
                    if token == self.document_links_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                    {
                        self.document_links = items;
                    }
                }
                Ok(ClientEvent::SelectionRanges {
                    uri,
                    token,
                    version,
                    items,
                }) => {
                    if token == self.selection_ranges_token
                        && self
                            .uri
                            .as_deref()
                            .is_some_and(|active| same_uri(active, &uri))
                        && version == self.version
                    {
                        self.selection_ranges = items;
                    }
                }
                Ok(ClientEvent::CallHierarchyPrepared {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.call_hierarchy_token =>
                {
                    self.call_hierarchy_prepared = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while preparing call hierarchy".to_owned())
                    });
                }
                Ok(ClientEvent::CallHierarchyIncoming {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.call_hierarchy_token =>
                {
                    self.call_hierarchy_incoming = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while loading incoming calls".to_owned())
                    });
                }
                Ok(ClientEvent::TypeHierarchyPrepared {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.type_hierarchy_token =>
                {
                    self.type_hierarchy_prepared = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while preparing type hierarchy".to_owned())
                    });
                }
                Ok(ClientEvent::TypeHierarchySupertypes {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.type_hierarchy_token =>
                {
                    self.type_hierarchy_supertypes = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while loading supertypes".to_owned())
                    });
                }
                Ok(ClientEvent::ExecuteCommand {
                    uri,
                    token,
                    version,
                    result,
                }) if self
                    .uri
                    .as_deref()
                    .is_some_and(|active| same_uri(active, &uri))
                    && token == self.execute_command_token =>
                {
                    self.execute_command_result = Some(if version == self.version {
                        result
                    } else {
                        Err("Document changed while running the command".to_owned())
                    });
                }
                Ok(ClientEvent::Format { .. }
                    | ClientEvent::OrganizeImports { .. }
                    | ClientEvent::QuickFix { .. }
                    | ClientEvent::CodeActionResolved { .. }
                    | ClientEvent::DocumentSymbols { .. }
                    | ClientEvent::WorkspaceSymbols { .. }
                    | ClientEvent::CallHierarchyPrepared { .. }
                    | ClientEvent::CallHierarchyIncoming { .. }
                    | ClientEvent::TypeHierarchyPrepared { .. }
                    | ClientEvent::TypeHierarchySupertypes { .. }
                    | ClientEvent::ExecuteCommand { .. }) => {}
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
            _ => {}
        }
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        if self.peers.is_empty() {
            &self.diagnostics
        } else {
            &self.merged_diagnostics
        }
    }

    pub fn diagnostic_revision(&self) -> u64 {
        self.diagnostic_revision
    }

    pub fn active_path_matches(&self, path: &Path) -> bool {
        let uri = path_to_uri(path);
        self.uri
            .as_deref()
            .is_some_and(|active| uri_matches_fast(active, &uri))
    }

    pub fn diagnostics_for_path(&self, path: &Path) -> Vec<Diagnostic> {
        let mut items = self.lsp_diagnostics_for_path(path);
        items.extend(self.extension_diagnostics_for_path(path));
        items
    }

    fn lsp_diagnostics_for_path(&self, path: &Path) -> Vec<Diagnostic> {
        let mut items = Vec::new();
        let mut found = false;
        let maps = std::iter::once(&self.workspace_diagnostics)
            .chain(self.peers.iter().map(|peer| &peer.workspace_diagnostics));
        for map in maps.clone() {
            for entry in map.values() {
                if entry
                    .path
                    .as_deref()
                    .is_some_and(|cached| paths_match(cached, path))
                {
                    found = true;
                    items.extend(entry.items.iter().cloned());
                }
            }
        }
        if found {
            return items;
        }
        let uri = path_to_uri(path);
        for map in maps {
            for ((_, cached_uri), entry) in map {
                if uri_matches_fast(cached_uri, &uri) {
                    found = true;
                    items.extend(entry.items.iter().cloned());
                }
            }
        }
        if found {
            return items;
        }
        if self
            .uri
            .as_deref()
            .is_some_and(|active| uri_matches_fast(active, &uri))
        {
            return self.diagnostics().to_vec();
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
        let mut active_counts = DiagnosticCounts::default();
        let mut active_found = false;
        let maps = std::iter::once(&self.workspace_diagnostics)
            .chain(self.peers.iter().map(|peer| &peer.workspace_diagnostics));
        for map in maps {
            for entry in map.values() {
                let cached = entry.path.as_deref();
                let in_roots = cached
                    .is_some_and(|path| roots.iter().any(|root| path_is_within(path, root)));
                let is_active = cached
                    .zip(active)
                    .is_some_and(|(cached, active)| paths_match(cached, active));
                if in_roots && !is_active {
                    counts.add_all(&entry.items);
                }
                if is_active {
                    active_counts.add_all(&entry.items);
                    active_found = true;
                }
            }
        }
        for (cached, items) in &self.js_diagnostics {
            let in_roots = roots.iter().any(|root| path_is_within(cached, root));
            let is_active = active.is_some_and(|active| paths_match(cached, active));
            if in_roots && !is_active {
                counts.add_all(items);
            }
            if is_active {
                // Added to counts below via extension_diagnostics_for_path.
            }
        }
        let Some(active) = active else {
            return counts;
        };
        let extension_items = self.extension_diagnostics_for_path(active);
        if !extension_items.is_empty() {
            counts.add_all(&extension_items);
        }
        if active_found {
            counts.add_counts(active_counts);
        } else {
            let uri = path_to_uri(active);
            let active_matches = self
                .uri
                .as_deref()
                .is_some_and(|active_uri| uri_matches_fast(active_uri, &uri));
            if active_matches {
                counts.add_all(self.diagnostics());
            }
        }
        counts
    }

    pub fn status_diagnostic_count(&self, roots: &[PathBuf], active: Option<&Path>) -> usize {
        self.status_diagnostic_counts(roots, active).total()
    }

    #[cfg(test)]
    pub fn workspace_diagnostics(&self, root: &Path) -> Vec<(PathBuf, Diagnostic)> {
        let mut results = Vec::new();
        let maps = std::iter::once(&self.workspace_diagnostics)
            .chain(self.peers.iter().map(|peer| &peer.workspace_diagnostics));
        for map in maps {
            for ((worker_root, _), entry) in map {
                if !worker_root
                    .as_deref()
                    .is_some_and(|worker_root| paths_match(worker_root, root))
                {
                    continue;
                }
                let Some(path) = entry.path.as_ref() else {
                    continue;
                };
                if path_is_within(path, root) {
                    results.extend(entry.items.iter().cloned().map(|item| (path.clone(), item)));
                }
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

    #[cfg(test)]
    pub fn workspace_diagnostic_count(&self, root: &Path) -> usize {
        let maps = std::iter::once(&self.workspace_diagnostics)
            .chain(self.peers.iter().map(|peer| &peer.workspace_diagnostics));
        maps.flat_map(|map| map.iter())
            .filter(|((worker_root, _), _)| {
                worker_root
                    .as_deref()
                    .is_some_and(|worker_root| paths_match(worker_root, root))
            })
            .map(|(_, entry)| entry.items.len())
            .sum()
    }

    pub fn diagnostics_in_roots(&self, roots: &[PathBuf]) -> Vec<(PathBuf, Diagnostic)> {
        if roots.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        if let Some((path, items)) = &self.extension_diagnostics
            && roots.iter().any(|root| path_is_within(path, root))
        {
            results.extend(items.iter().cloned().map(|item| (path.clone(), item)));
        }
        for (path, items) in &self.js_diagnostics {
            if roots.iter().any(|root| path_is_within(path, root)) {
                results.extend(items.iter().cloned().map(|item| (path.clone(), item)));
            }
        }
        let maps = std::iter::once(&self.workspace_diagnostics)
            .chain(self.peers.iter().map(|peer| &peer.workspace_diagnostics));
        for map in maps {
            for entry in map.values() {
                let Some(path) = entry.path.as_ref() else {
                    continue;
                };
                if roots.iter().any(|root| path_is_within(path, root)) {
                    results.extend(entry.items.iter().cloned().map(|item| (path.clone(), item)));
                }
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

    pub fn take_navigation(&mut self) -> Option<(NavigationKind, Location)> {
        self.navigation.take()
    }

    pub fn document_highlights(&self) -> &[DocumentHighlight] {
        &self.document_highlights
    }

    pub fn clear_document_highlights(&mut self) {
        self.document_highlights_token += 1;
        self.document_highlights.clear();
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
    pub fn inject_completions(&mut self, items: Vec<CompletionItem>, prefix: &str) {
        self.completion_token += 1;
        self.completion_prefix = prefix.to_owned();
        self.completions = filter_completions(items, prefix);
        self.completion_open = !self.completions.is_empty();
    }

    pub fn inject_hover(&mut self, contents: Option<String>) {
        self.hover_token += 1;
        self.hover = contents;
        self.hover_definition = None;
    }

    pub fn inject_signature_help(&mut self, help: Option<SignatureHelp>) {
        self.signature_token += 1;
        self.signature_active = help.is_some();
        self.signature_help = help;
    }

    pub fn inject_definition(&mut self, location: Option<Location>) {
        self.definition = location;
    }

    pub fn inject_navigation(&mut self, kind: NavigationKind, location: Option<Location>) {
        self.navigation = location.map(|location| (kind, location));
    }

    pub fn inject_document_highlights(&mut self, items: Vec<DocumentHighlight>) {
        self.document_highlights_token += 1;
        self.document_highlights = items;
    }

    pub fn inject_references(&mut self, result: Result<Vec<Location>, String>) {
        self.references_token += 1;
        self.references = Some(result);
    }

    pub fn inject_rename(&mut self, result: Result<Vec<DocumentEdit>, String>) {
        self.rename_token += 1;
        self.rename = Some(result);
    }

    pub fn inject_format(&mut self, result: Result<Vec<DocumentEdit>, String>) {
        self.action_token += 1;
        self.format_result = Some(result);
    }

    pub fn inject_organize_imports(&mut self, result: Result<Vec<CodeAction>, String>) {
        self.action_token += 1;
        self.organize_imports_result = Some(result);
    }

    pub fn inject_quick_fix(&mut self, result: Result<Vec<CodeAction>, String>) {
        self.action_token += 1;
        self.quick_fix_result = Some(result);
    }

    pub fn inject_code_action_resolved(&mut self, result: Result<Vec<DocumentEdit>, String>) {
        self.action_token += 1;
        self.code_action_resolved = Some(result);
    }

    pub fn inject_document_symbols(&mut self, result: Result<Vec<SymbolItem>, String>) {
        self.document_symbols_token += 1;
        self.document_symbols = Some(result);
    }

    pub fn inject_workspace_symbols(&mut self, result: Result<Vec<SymbolItem>, String>) {
        self.workspace_symbols_token += 1;
        if let Ok(symbols) = &result {
            if self.workspace_symbol_cache.len() >= 64 {
                self.workspace_symbol_cache.clear();
            }
            self.workspace_symbol_cache
                .insert(self.workspace_symbol_query.clone(), symbols.clone());
        }
        self.workspace_symbols = Some(result);
    }

    pub fn inject_inlay_hints(&mut self, items: Vec<InlayHint>) {
        self.inlay_token += 1;
        self.inlay_hints = items;
    }

    pub fn inject_semantic_tokens(&mut self, items: Vec<SemanticToken>) {
        self.semantic_tokens_token += 1;
        self.semantic_tokens = items;
    }

    pub fn inject_code_lenses(&mut self, items: Vec<CodeLensItem>) {
        self.code_lens_token += 1;
        self.code_lenses = items;
    }

    pub fn inject_folding_ranges(&mut self, items: Vec<FoldingRangeItem>) {
        self.folding_ranges_token += 1;
        self.folding_ranges = items;
    }

    pub fn inject_document_links(&mut self, items: Vec<DocumentLinkItem>) {
        self.document_links_token += 1;
        self.document_links = items;
    }

    pub fn inject_selection_ranges(&mut self, items: Vec<SelectionRangeItem>) {
        self.selection_ranges_token += 1;
        self.selection_ranges = items;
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
        self.stop_peers();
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
