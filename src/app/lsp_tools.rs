use super::*;
use super::lsp_state::*;
use similar::ChangeTag;

impl EditorApp {
    pub(super) fn format_selection(&mut self) {
        match self.formatter_route() {
            FormatterRoute::Disabled => {
                self.status = "Formatting is disabled for this language (formatter: none)".to_owned();
                return;
            }
            FormatterRoute::Extension(only) => {
                if let Err(error) = self.format_active_document_with_extension(only.as_deref()) {
                    self.status = format!("Format failed: {error}");
                }
                return;
            }
            FormatterRoute::Lsp => {}
        }
        let js_range_formatter = !self.active_js_providers("rangeFormatting").is_empty();
        if !self.lsp.has_active_document() && !js_range_formatter {
            self.status = "Format selection requires an active language server or provider".to_owned();
            return;
        }
        let (start_cursor, end_cursor) = self.selection_range().unwrap_or_else(|| {
            let cursor = self.cursor_position();
            (cursor, cursor)
        });
        let start_cursor = if start_cursor == end_cursor {
            CursorPosition {
                row: start_cursor.row,
                col: 0,
            }
        } else {
            start_cursor
        };
        let end_cursor = if start_cursor.row == end_cursor.row && start_cursor.col == end_cursor.col {
            CursorPosition {
                row: end_cursor.row,
                col: self.lines[end_cursor.row].chars().count(),
            }
        } else {
            end_cursor
        };
        let start = self.lsp_position_at(start_cursor);
        let end = self.lsp_position_at(end_cursor);
        self.action_snapshot = Some(self.document_snapshot());
        self.lsp_tools.format_purpose = FormatPurpose::Selection;
        let tab_size = self.active_tab_size().clamp(1, 16) as u32;
        if self.request_format_range_with_providers(start, end, tab_size) {
            self.status = "Formatting selection...".to_owned();
        } else {
            self.action_snapshot = None;
            self.lsp_tools.format_purpose = FormatPurpose::Document;
            self.status = "Format selection is not supported by the active language server or provider"
                .to_owned();
        }
    }

    pub(super) fn maybe_format_on_type(&mut self, ch: &str) {
        let js_provider = !self.active_js_providers("onTypeFormatting").is_empty();
        if !self.config.lsp.format_on_type
            || (!self.lsp.has_active_document() && !js_provider)
        {
            return;
        }
        if self.lsp.completion_open() || self.format_on_save_pending.is_some() {
            return;
        }
        if !js_provider
            && self.lsp.capabilities().enabled_feature_count() > 0
            && !self.lsp.capabilities().on_type_formatting
        {
            return;
        }
        let last = ch.chars().last().unwrap_or(' ');
        if !js_provider && !matches!(last, ';' | '}' | ')' | '\n') {
            return;
        }
        let position = self.lsp_cursor_position();
        let tab_size = self.active_tab_size().clamp(1, 16) as u32;
        let snapshot = self.document_snapshot();
        if self.request_format_on_type_with_providers(position, &last.to_string(), tab_size) {
            self.action_snapshot = Some(snapshot);
            self.lsp_tools.format_purpose = FormatPurpose::OnType;
        }
    }

    pub(super) fn maybe_format_on_paste(&mut self) {
        let js_provider = !self.active_js_providers("formatting").is_empty();
        if !self.config.lsp.format_on_paste
            || (!self.lsp.has_active_document() && !js_provider)
        {
            return;
        }
        if self.format_on_save_pending.is_some() {
            return;
        }
        if !js_provider
            && self.lsp.capabilities().enabled_feature_count() > 0
            && !self.lsp.capabilities().formatting
        {
            return;
        }
        let tab_size = self.active_tab_size().clamp(1, 16) as u32;
        let snapshot = self.document_snapshot();
        if self.request_format_with_providers(tab_size) {
            self.action_snapshot = Some(snapshot);
            self.lsp_tools.format_purpose = FormatPurpose::OnPaste;
        }
    }

    pub(super) fn preview_or_apply_action(
        &mut self,
        title: String,
        edits: Vec<lsp::DocumentEdit>,
    ) -> Result<(), String> {
        if edits.is_empty() {
            self.action_snapshot = None;
            self.lsp_tools.pending_action_title = None;
            self.status = format!("{title}: no changes needed");
            return Ok(());
        }
        let snapshot = self
            .action_snapshot
            .take()
            .unwrap_or_else(|| self.document_snapshot());
        let preview = self.build_rename_preview(edits, snapshot)?;
        self.lsp_tools.edit_preview = Some(EditPreview { title: title.clone(), preview });
        self.lsp_tools.pending_action_title = None;
        self.status = format!("Review {title} changes before applying");
        Ok(())
    }

    pub(super) fn resolve_or_preview_action(&mut self, action: &lsp::CodeAction) {
        if action.resolvable {
            if self.action_snapshot.is_none() {
                self.action_snapshot = Some(self.document_snapshot());
            }
            self.lsp_tools.pending_action_title = Some(action.title.clone());
            if !self.lsp.resolve_code_action(action) {
                self.lsp_tools.pending_action_title = None;
                self.action_snapshot = None;
                self.status = "Code action requires an active language server".to_owned();
            }
            return;
        }
        match action.edits.clone() {
            Ok(edits) if edits.is_empty() => {
                let command = action
                    .raw
                    .get("command")
                    .and_then(|command| command.get("command"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                let extension_id = action
                    .raw
                    .get("__jsExtension")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| {
                        command
                            .as_deref()
                            .and_then(|name| self.js_command_origins.get(name).cloned())
                    });
                if let (Some(extension_id), Some(command)) = (extension_id, command) {
                    self.action_snapshot = None;
                    self.lsp_tools.pending_action_title = None;
                    let title = action.title.clone();
                    self.dispatch_extension_command(&extension_id, &command);
                    self.status = format!("Running code action: {title}");
                    return;
                }
                let _ = self.preview_or_apply_action(action.title.clone(), edits);
            }
            Ok(edits) => {
                let _ = self.preview_or_apply_action(action.title.clone(), edits);
            }
            Err(error) => {
                self.action_snapshot = None;
                self.status = format!("Code action failed: {error}");
            }
        }
    }

    pub(super) fn request_source_action_kind(&mut self, kind: &str, label: &str) {
        self.action_snapshot = Some(self.document_snapshot());
        self.format_on_save_pending = None;
        self.lsp_tools.pending_action_title = Some(label.to_owned());
        let start = lsp::Position {
            line: 0,
            character: 0,
        };
        let end = lsp::Position {
            line: self.lines.len().max(1) as u32,
            character: 0,
        };
        let sent = self.request_source_action_with_providers(kind, start, end)
            || self.lsp.request_source_action(kind);
        if sent {
            self.status = format!("{label}...");
        } else {
            self.action_snapshot = None;
            self.lsp_tools.pending_action_title = None;
            self.status = format!("{label} requires an active language server or provider");
        }
    }

    pub(super) fn request_hierarchy(&mut self, kind: HierarchyKind) {
        if !self.lsp.has_active_document() {
            self.status = "Language server unavailable for hierarchy".to_owned();
            return;
        }
        match kind {
            HierarchyKind::Call => {
                if !self.lsp.request_call_hierarchy(self.lsp_cursor_position()) {
                    self.status = "Call hierarchy is not supported here".to_owned();
                    return;
                }
            }
            HierarchyKind::Type => {
                if !self
                    .lsp
                    .request_type_hierarchy(self.lsp_cursor_position())
                {
                    self.status = "Type hierarchy is not supported here".to_owned();
                    return;
                }
            }
        }
        self.lsp_tools.hierarchy = HierarchyState {
            open: true,
            kind,
            roots: Vec::new(),
            selected: None,
            incoming: Vec::new(),
            supertypes: Vec::new(),
            loading: true,
            error: None,
        };
        self.status = match kind {
            HierarchyKind::Call => "Preparing call hierarchy...".to_owned(),
            HierarchyKind::Type => "Preparing type hierarchy...".to_owned(),
        };
    }

    pub(super) fn request_selection_range_expansion(&mut self, outward: bool) {
        let js_provider = !self.active_js_providers("selectionRange").is_empty();
        if (!self.lsp.has_active_document() && !js_provider)
            || (!js_provider
                && self.lsp.capabilities().enabled_feature_count() > 0
                && !self.lsp.capabilities().selection_ranges)
        {
            if outward {
                self.expand_selection();
            } else {
                self.shrink_selection();
            }
            return;
        }
        if self.request_selection_ranges_with_providers(self.lsp_cursor_position(), outward) {
            return;
        }
        if outward {
            self.expand_selection();
        } else {
            self.shrink_selection();
        }
    }

    fn selection_range_cursor(&self, position: lsp::Position) -> CursorPosition {
        let row = (position.line as usize).min(self.lines.len().saturating_sub(1));
        let col = utf16_column_to_char_index(&self.lines[row], position.character);
        CursorPosition { row, col }
    }

    fn apply_selection_range_result(
        &mut self,
        ranges: &[lsp::SelectionRangeItem],
        outward: bool,
    ) {
        let current = self.selection_range().unwrap_or_else(|| {
            let cursor = self.cursor_position();
            (cursor, cursor)
        });
        let current_start = self.lsp_position_at(current.0);
        let current_end = self.lsp_position_at(current.1);
        let contains = |outer: &lsp::SelectionRangeItem, inner_start: lsp::Position, inner_end: lsp::Position| {
            (outer.start.line, outer.start.character) <= (inner_start.line, inner_start.character)
                && (outer.end.line, outer.end.character) >= (inner_end.line, inner_end.character)
        };
        let size = |range: &lsp::SelectionRangeItem| {
            let line_span = range.end.line.saturating_sub(range.start.line);
            let char_span = if line_span == 0 {
                range.end.character.saturating_sub(range.start.character)
            } else {
                range.end.character
            };
            (line_span, char_span)
        };
        let chosen = if outward {
            let mut best: Option<&lsp::SelectionRangeItem> = None;
            for range in ranges {
                if contains(range, current_start, current_end)
                    && ((range.start.line, range.start.character) < (current_start.line, current_start.character)
                        || (range.end.line, range.end.character) > (current_end.line, current_end.character))
                {
                    if best.is_none_or(|best| size(range) < size(best)) {
                        best = Some(range);
                    }
                }
            }
            best
        } else {
            let current_range = lsp::SelectionRangeItem {
                start: current_start,
                end: current_end,
                depth: 0,
            };
            ranges
                .iter()
                .filter(|range| {
                    contains(&current_range, range.start, range.end)
                        && ((range.start.line, range.start.character)
                            > (current_start.line, current_start.character)
                            || (range.end.line, range.end.character)
                                < (current_end.line, current_end.character))
                })
                .max_by_key(|range| size(range))
        };
        let Some(range) = chosen else {
            return;
        };
        let start = self.selection_range_cursor(range.start);
        let end = self.selection_range_cursor(range.end);
        self.row = end.row;
        self.col = end.col;
        self.selection_anchor = Some(start);
        self.clamp_cursor();
        self.cursor_follow_pending = true;
    }

    pub(super) fn sync_document_features(&mut self) {
        let active_path = self.file.clone();
        if self.js_features_path != active_path {
            if self.js_features_path.is_some() {
                self.clear_js_language_features();
            }
            self.js_features_path = active_path.clone();
        }
        let lsp_key = self.lsp.active_document_key();
        let js_available = !self.active_js_providers("semanticTokens").is_empty()
            || !self.active_js_providers("codeLens").is_empty()
            || !self.active_js_providers("foldingRange").is_empty()
            || !self.active_js_providers("documentLink").is_empty();
        let Some((uri, version)) = lsp_key.or_else(|| {
            active_path.as_ref().filter(|_| js_available).map(|path| {
                (
                    lsp::path_to_uri(path),
                    self.js_features_revision as i32,
                )
            })
        }) else {
            self.lsp_tools.document_features_key = None;
            self.lsp_tools.selection_pending = None;
            return;
        };
        let key = format!(
            "{}:{}:{}:{}:{}",
            uri,
            version,
            self.lsp.effective_state().label(),
            self.lsp.capabilities().enabled_feature_count(),
            self.js_features_revision
        );
        if self.lsp_tools.document_features_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.lsp_tools.document_features_key = Some(key);
        self.lsp_tools.selection_pending = None;
        let enabled = self.lsp.capabilities().enabled_feature_count();
        if enabled > 0 {
            if self.lsp.capabilities().semantic_tokens {
                self.lsp.request_semantic_tokens();
            }
            if self.lsp.capabilities().code_lens {
                self.lsp.request_code_lenses();
            }
            if self.lsp.capabilities().folding_ranges {
                self.lsp.request_folding_ranges();
            }
            if self.lsp.capabilities().document_links {
                self.lsp.request_document_links();
            }
        }
        if js_available {
            self.request_js_document_features();
        }
    }

    pub(super) fn request_document_highlights_if_due(&mut self, now: Instant) {
        let lsp_supported =
            self.lsp.has_active_document() && self.lsp.capabilities().document_highlights;
        let js_supported = !self.active_js_providers("documentHighlight").is_empty();
        let Some(path) = self.file.clone().filter(|_| lsp_supported || js_supported) else {
            if self.lsp_tools.document_highlights_signature.take().is_some()
                || !self.lsp.document_highlights().is_empty()
            {
                self.lsp.clear_document_highlights();
            }
            self.lsp_tools.document_highlights_sent = false;
            self.lsp_tools.document_highlights_due = None;
            return;
        };
        let position = self.lsp_cursor_position();
        let version = self
            .lsp
            .active_document_key()
            .map(|(_, version)| version)
            .unwrap_or(0);
        let key = format!(
            "{}:{}:{}:{}:{}:{}",
            path.display(),
            position.line,
            position.character,
            version,
            self.js_features_revision,
            u8::from(lsp_supported),
        );
        if self.lsp_tools.document_highlights_signature.as_deref() != Some(key.as_str()) {
            self.lsp_tools.document_highlights_signature = Some(key);
            self.lsp_tools.document_highlights_sent = false;
            self.lsp_tools.document_highlights_due =
                Some(now + Duration::from_millis(120));
            self.lsp.clear_document_highlights();
        }
        if !self.lsp_tools.document_highlights_sent
            && self
                .lsp_tools
                .document_highlights_due
                .is_some_and(|due| now >= due)
        {
            self.lsp_tools.document_highlights_sent = true;
            self.lsp_tools.document_highlights_due = None;
            self.request_document_highlights_with_providers(position);
        }
    }

    pub(super) fn poll_lsp_tools(&mut self) {
        self.sync_lsp_folding_state();
        if let Some(outward) = self.lsp_tools.selection_pending {
            let ranges = self.lsp.selection_ranges().to_vec();
            if !ranges.is_empty() {
                self.lsp_tools.selection_pending = None;
                self.apply_selection_range_result(&ranges, outward);
            }
        }
        if let Some(result) = self.lsp.take_call_hierarchy_prepared() {
            match result {
                Ok(items) => {
                    self.lsp_tools.hierarchy.loading = false;
                    self.lsp_tools.hierarchy.roots = items;
                    self.lsp_tools.hierarchy.selected = self
                        .lsp_tools
                        .hierarchy
                        .roots
                        .first()
                        .map(|_| 0);
                    if self.lsp_tools.hierarchy.selected.is_some() {
                        let item = self.lsp_tools.hierarchy.roots[0].clone();
                        self.lsp_tools.hierarchy.loading = true;
                        self.lsp.request_incoming_calls(&item);
                    } else {
                        self.lsp_tools.hierarchy.error = Some("No call hierarchy item at cursor".to_owned());
                    }
                }
                Err(error) => {
                    self.lsp_tools.hierarchy.loading = false;
                    self.lsp_tools.hierarchy.error = Some(error);
                }
            }
        }
        if let Some(result) = self.lsp.take_call_hierarchy_incoming() {
            self.lsp_tools.hierarchy.loading = false;
            match result {
                Ok(calls) => {
                    self.lsp_tools.hierarchy.incoming = calls;
                    self.lsp_tools.hierarchy.error = None;
                }
                Err(error) => self.lsp_tools.hierarchy.error = Some(error),
            }
        }
        if let Some(result) = self.lsp.take_type_hierarchy_prepared() {
            match result {
                Ok(items) => {
                    self.lsp_tools.hierarchy.loading = false;
                    self.lsp_tools.hierarchy.roots = items;
                    self.lsp_tools.hierarchy.selected = self
                        .lsp_tools
                        .hierarchy
                        .roots
                        .first()
                        .map(|_| 0);
                    if self.lsp_tools.hierarchy.selected.is_some() {
                        let item = self.lsp_tools.hierarchy.roots[0].clone();
                        self.lsp_tools.hierarchy.loading = true;
                        self.lsp.request_supertypes(&item);
                    } else {
                        self.lsp_tools.hierarchy.error =
                            Some("No type hierarchy item at cursor".to_owned());
                    }
                }
                Err(error) => {
                    self.lsp_tools.hierarchy.loading = false;
                    self.lsp_tools.hierarchy.error = Some(error);
                }
            }
        }
        if let Some(result) = self.lsp.take_type_hierarchy_supertypes() {
            self.lsp_tools.hierarchy.loading = false;
            match result {
                Ok(items) => {
                    self.lsp_tools.hierarchy.supertypes = items;
                    self.lsp_tools.hierarchy.error = None;
                }
                Err(error) => self.lsp_tools.hierarchy.error = Some(error),
            }
        }
        if let Some(result) = self.lsp.take_execute_command() {
            self.status = match result {
                Ok(()) => "Language server command executed".to_owned(),
                Err(error) => format!("Command failed: {error}"),
            };
        }
    }

    pub(super) fn extension_lsp_info_for_language(
        &self,
        language: &str,
    ) -> Option<ExtensionLspInfo> {
        let mut info = ExtensionLspInfo {
            server: String::new(),
            install_command: None,
            install_hint: String::new(),
            programs: Vec::new(),
        };
        for manifest in self.extensions.enabled_manifests() {
            for server in &manifest.contributes.lsp {
                if !server.language.trim().eq_ignore_ascii_case(language.trim()) {
                    continue;
                }
                let name = if server.name.trim().is_empty() {
                    manifest.display_name()
                } else {
                    server.name.trim().to_owned()
                };
                if info.server.is_empty() {
                    info.server = name.clone();
                } else if !info.server.split(" or ").any(|item| item == name) {
                    info.server.push_str(" or ");
                    info.server.push_str(&name);
                }
                if info.install_hint.is_empty() && !server.install_hint.trim().is_empty() {
                    info.install_hint = server.install_hint.trim().to_owned();
                }
                if info.install_command.is_none() && !server.install_command.trim().is_empty() {
                    info.install_command = Some(server.install_command.trim().to_owned());
                }
                if !server.command.trim().is_empty() {
                    info.programs.push(server.command.trim().to_owned());
                }
            }
        }
        if info.server.is_empty() {
            return None;
        }
        Some(info)
    }

    pub(super) fn refresh_install_plan(&mut self) {
        let Some(language) = self.editor_language_id() else {
            self.lsp_tools.install_plan = None;
            return;
        };
        let Some(info) = self.extension_lsp_info_for_language(&language) else {
            self.lsp_tools.install_plan = None;
            return;
        };
        let command = info.install_command.clone();
        #[cfg(test)]
        let probed = match &self.lsp_tools.install_probe_override {
            Some(installed) => installed.clone(),
            None => info.programs.iter().find_map(|program| lsp::find_program(program)),
        };
        #[cfg(not(test))]
        let probed = info.programs.iter().find_map(|program| lsp::find_program(program));
        let installed_program = probed;
        let approved = self
            .base_config
            .lsp
            .approved_server_installs
            .iter()
            .any(|item| item.eq_ignore_ascii_case(&language));
        self.lsp_tools.install_plan = Some(InstallPlan {
            language,
            server: info.server,
            command,
            installed_program,
            approved,
        });
    }

    pub(super) fn set_server_install_approval(&mut self, language: &str, approved: bool) {
        self.base_config
            .lsp
            .approved_server_installs
            .retain(|item| !item.eq_ignore_ascii_case(language));
        if approved {
            self.base_config
                .lsp
                .approved_server_installs
                .push(language.to_owned());
        }
        self.save_base_config();
        if let Some(plan) = self.lsp_tools.install_plan.as_mut()
            && plan.language.eq_ignore_ascii_case(language)
        {
            plan.approved = approved;
        }
        self.status = if approved {
            format!("Approved managed installs for {language}")
        } else {
            format!("Revoked managed install approval for {language}")
        };
    }

    pub(super) fn run_managed_install(&mut self) {
        self.refresh_install_plan();
        let Some(plan) = self.lsp_tools.install_plan.as_ref() else {
            self.status = "No managed install is available for this language".to_owned();
            return;
        };
        let server = plan.server.clone();
        let command = plan.command.clone();
        if !plan.approved {
            self.status = "Approve the install command before running it".to_owned();
            return;
        }
        if plan.installed_program.is_some() {
            self.status = format!("{server} is already installed");
            return;
        }
        let Some(command) = command else {
            self.lsp_tools.install_message =
                Some("No offline install command is available for this server.".to_owned());
            self.status = "Offline fallback: install the server manually and retry LSP".to_owned();
            return;
        };
        self.launch_managed_operation(false, &server, command);
    }

    pub(super) fn run_managed_update(&mut self) {
        self.refresh_install_plan();
        let Some(plan) = self.lsp_tools.install_plan.as_ref() else {
            self.status = "No managed update is available for this language".to_owned();
            return;
        };
        let server = plan.server.clone();
        let command = plan.command.clone();
        if !plan.approved {
            self.status = "Approve the install/update command before running it".to_owned();
            return;
        }
        if plan.installed_program.is_none() {
            self.status = format!("{server} is not installed; run install first");
            return;
        }
        let Some(command) = command else {
            self.lsp_tools.install_message =
                Some("No offline update command is available for this server.".to_owned());
            self.status = "Offline fallback: update the server manually and retry LSP".to_owned();
            return;
        };
        self.launch_managed_operation(true, &server, command);
    }

    fn launch_managed_operation(&mut self, updating: bool, server: &str, command: String) {
        let directory = self
            .workspace
            .root()
            .map(Path::to_path_buf)
            .or_else(|| self.file.as_ref().and_then(|path| path.parent().map(Path::to_path_buf)))
            .or_else(|| env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let noun = if updating { "update" } else { "install" };
        let verb = if updating { "Update" } else { "Install" };
        match self.terminal.run_in_new_session(&directory, &command) {
            Ok(()) => {
                self.terminal.open = true;
                self.lsp_tools.install_message = Some(format!(
                    "Started `{command}` in the terminal. After it finishes, restart the language server."
                ));
                self.status = format!(
                    "{} {server} via terminal",
                    if updating { "Updating" } else { "Installing" }
                );
            }
            Err(error) => {
                self.lsp_tools.install_message = Some(format!(
                    "Offline fallback: could not run {noun} command ({error}). {verb} {server} manually and use Retry LSP."
                ));
                self.status = format!("Managed {noun} failed: {error}");
            }
        }
    }

    pub(super) fn restart_language_server(&mut self) {
        self.action_snapshot = None;
        self.format_on_save_pending = None;
        self.lsp_diagnostics.invalidate_filter_cache();
        if self.lsp.restart() {
            self.lsp_diagnostics.note_restart();
            self.lsp_dirty();
            self.status = "Restarting language server...".to_owned();
        } else {
            self.status = "No active language server to restart".to_owned();
        }
    }

    pub(super) fn lsp_dirty(&mut self) {
        self.lsp_document_sync_needed = true;
        self.inlay_hints_dirty = true;
        self.diagnostics_dirty = true;
        self.diagnostics_ready = None;
    }

    pub(super) fn show_edit_preview(&mut self, ctx: &egui::Context) {
        let Some(preview) = self.lsp_tools.edit_preview.as_ref() else {
            return;
        };
        let stale = preview.preview.snapshot != self.document_snapshot()
            || lsp_actions::preview_disk_stale(&preview.preview).is_some();
        let title = preview.title.clone();
        let mut apply = false;
        let mut cancel = false;
        let palette = self.palette;
        egui::Window::new("Edit preview")
            .collapsible(false)
            .resizable(true)
            .default_size([740.0, 440.0])
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(&title);
                    apply = ui
                        .add_enabled(!stale, egui::Button::new("Apply changes"))
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                if stale {
                    ui.colored_label(
                        Color32::LIGHT_RED,
                        "Documents changed while the action was pending. Cancel and try again.",
                    );
                } else {
                    ui.label("Red: removals   Green: additions. Nothing changes until you apply.");
                }
                ui.separator();
                let preview = self.lsp_tools.edit_preview.as_ref().expect("preview exists");
                egui::ScrollArea::both()
                    .id_salt("edit-preview")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for file in &preview.preview.files {
                            ui.strong(file.path.display().to_string());
                            egui::ScrollArea::vertical()
                                .id_salt(("edit-preview-file", file.path.display().to_string()))
                                .max_height(200.0)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    for (tag, text) in &file.lines {
                                        let (marker, background) = match tag {
                                            ChangeTag::Delete => {
                                                ("-", Color32::from_rgb(90, 38, 42))
                                            }
                                            ChangeTag::Insert => {
                                                ("+", Color32::from_rgb(32, 80, 52))
                                            }
                                            ChangeTag::Equal => (" ", palette.bg),
                                        };
                                        egui::Frame::NONE.fill(background).show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{marker} {}",
                                                        text.trim_end_matches('\n')
                                                    ))
                                                    .monospace()
                                                    .color(if matches!(tag, ChangeTag::Equal) {
                                                        palette.text
                                                    } else {
                                                        Color32::WHITE
                                                    }),
                                                )
                                                .selectable(true),
                                            );
                                        });
                                    }
                                });
                            ui.add_space(8.0);
                        }
                    });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if apply {
            let Some(preview) = self.lsp_tools.edit_preview.take() else {
                return;
            };
            self.status = match self.apply_preview_edits(preview.preview) {
                Ok(count) => format!(
                    "Applied {} to {count} file(s); save tabs to keep changes",
                    preview.title
                ),
                Err(error) => format!("{} failed: {error}", preview.title),
            };
            self.lsp_tools.pending_action_title = None;
        } else if cancel {
            self.lsp_tools.edit_preview = None;
            self.lsp_tools.pending_action_title = None;
            self.action_snapshot = None;
            self.status = format!("{title} cancelled");
        }
        if self.lsp_tools.edit_preview.is_none() {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn show_hierarchy(&mut self, ctx: &egui::Context) {
        if !self.lsp_tools.hierarchy.open {
            return;
        }
        let palette = self.palette;
        let kind = self.lsp_tools.hierarchy.kind;
        let title = match kind {
            HierarchyKind::Call => "Call hierarchy",
            HierarchyKind::Type => "Type hierarchy",
        };
        let mut visible = true;
        let mut open_item: Option<lsp::HierarchyItem> = None;
        let mut request_item: Option<lsp::HierarchyItem> = None;
        egui::Window::new(title)
            .open(&mut visible)
            .default_size([560.0, 380.0])
            .show(ctx, |ui| {
                if self.lsp_tools.hierarchy.loading {
                    ui.label("Loading hierarchy...");
                }
                if let Some(error) = self.lsp_tools.hierarchy.error.clone() {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let roots = self.lsp_tools.hierarchy.roots.clone();
                    for (index, item) in roots.iter().enumerate() {
                        let selected = self.lsp_tools.hierarchy.selected == Some(index);
                        let label = format!(
                            "{}  [{}]{}",
                            item.name,
                            item.kind,
                            if item.detail.is_empty() {
                                String::new()
                            } else {
                                format!("  {}", item.detail)
                            }
                        );
                        if ui.selectable_label(selected, label).clicked() {
                            self.lsp_tools.hierarchy.selected = Some(index);
                            request_item = Some(item.clone());
                        }
                        if ui
                            .small_button("Open")
                            .clicked()
                        {
                            open_item = Some(item.clone());
                        }
                    }
                    ui.separator();
                    match kind {
                        HierarchyKind::Call => {
                            ui.strong(format!(
                                "Incoming calls ({})",
                                self.lsp_tools.hierarchy.incoming.len()
                            ));
                            for call in &self.lsp_tools.hierarchy.incoming {
                                let label = format!(
                                    "{}  [{}]{}",
                                    call.item.name,
                                    call.item.kind,
                                    if call.item.detail.is_empty() {
                                        String::new()
                                    } else {
                                        format!("  {}", call.item.detail)
                                    }
                                );
                                if ui.selectable_label(false, label).clicked() {
                                    open_item = Some(call.item.clone());
                                }
                            }
                        }
                        HierarchyKind::Type => {
                            ui.strong(format!(
                                "Supertypes ({})",
                                self.lsp_tools.hierarchy.supertypes.len()
                            ));
                            for item in &self.lsp_tools.hierarchy.supertypes {
                                let label = format!(
                                    "{}  [{}]{}",
                                    item.name,
                                    item.kind,
                                    if item.detail.is_empty() {
                                        String::new()
                                    } else {
                                        format!("  {}", item.detail)
                                    }
                                );
                                if ui.selectable_label(false, label).clicked() {
                                    open_item = Some(item.clone());
                                }
                            }
                        }
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Open item").clicked() {
                        open_item = self
                            .lsp_tools
                            .hierarchy
                            .selected
                            .and_then(|index| self.lsp_tools.hierarchy.roots.get(index).cloned());
                    }
                    if ui.button("Refresh").clicked() {
                        match kind {
                            HierarchyKind::Call => self.request_hierarchy(HierarchyKind::Call),
                            HierarchyKind::Type => {
                                self.request_hierarchy(HierarchyKind::Type)
                            }
                        }
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if let Some(item) = request_item {
            match kind {
                HierarchyKind::Call => {
                    self.lsp_tools.hierarchy.loading = true;
                    self.lsp.request_incoming_calls(&item);
                }
                HierarchyKind::Type => {
                    self.lsp_tools.hierarchy.loading = true;
                    self.lsp.request_supertypes(&item);
                }
            }
        }
        if let Some(item) = open_item {
            if let Some(path) = lsp::uri_to_path(&item.uri) {
                self.open_problem_location(
                    path,
                    item.position.line,
                    item.position.character,
                );
            }
        }
        self.lsp_tools.hierarchy.open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
        let _ = palette;
    }

    pub(super) fn show_language_status(&mut self, ctx: &egui::Context) {
        if !self.lsp_tools.language_status_open {
            return;
        }
        let palette = self.palette;
        let mut visible = true;
        let state = self.lsp.effective_state();
        let status = self.lsp.effective_status();
        let error = self.lsp.effective_error_detail().map(str::to_owned);
        let server_name = self.lsp.server_name_label();
        let server_program = self.lsp.server_program_label();
        let progress = self.lsp.active_progress_label();
        let recovery_attempts = self.lsp.recovery_attempts();
        let capabilities = self.lsp.capabilities().clone();
        let capability_labels = lsp::server_capability_labels(&capabilities);
        let feature_counts = (
            self.lsp.semantic_tokens().len(),
            self.lsp.code_lenses().len(),
            self.lsp.folding_ranges().len(),
            self.lsp.document_links().len(),
        );
        let folders = self.workspace.roots().to_vec();
        let symbol_cache = self.lsp.workspace_symbol_cache_len();
        let logs = self.lsp.server_logs().to_vec();
        let trace = self.lsp.trace_entries();
        let active_file = self.file.as_ref().map(|path| path.display().to_string());
        let language = self.editor_language_id();
        let language_label = language
            .as_deref()
            .map(dialogs::language_display_name)
            .unwrap_or_else(|| "Not detected".to_owned());
        let profile = self.language_profile_for_path(self.file.as_deref());
        let profile_line = format!(
            "{} · formatter {} · {} · {} profiles available",
            profile.label,
            profile.formatter.as_deref().unwrap_or("none"),
            if profile.prefer_tabs {
                "tabs"
            } else {
                "spaces"
            },
            self.language_profile_count()
        );
        self.refresh_install_plan();
        let plan = self.lsp_tools.install_plan.as_ref().map(|plan| {
            (
                plan.language.clone(),
                plan.server.clone(),
                plan.command.clone(),
                plan.installed_program
                    .as_ref()
                    .map(|path| path.display().to_string()),
                plan.approved,
            )
        });
        let mut restart = false;
        let mut open_settings = false;
        let mut run_install = false;
        let mut run_update = false;
        let mut cancel_requests = false;
        let mut approval_change: Option<(String, bool)> = None;
        egui::Window::new("Language status")
            .open(&mut visible)
            .collapsible(false)
            .default_size([680.0, 620.0])
            .show(ctx, |ui| {
                ui.set_width(640.0);
                ui.horizontal(|ui| {
                    ui.heading("Language status");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(state.label())
                                .strong()
                                .color(match state {
                                    LspStatus::Connected => palette.insert,
                                    LspStatus::Error => palette.error,
                                    LspStatus::NoServer => palette.muted,
                                    _ => palette.warning,
                                }),
                        );
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        language_label,
                        server_name.as_deref().unwrap_or("No server")
                    ))
                    .color(palette.muted),
                );
                ui.label(RichText::new(profile_line).color(palette.muted));
                egui::ScrollArea::vertical()
                    .id_salt("language-status-body")
                    .max_height(530.0)
                    .show(ui, |ui| {
                        ui.separator();
                        ui.strong("Status");
                        ui.label(&status);
                        if let Some(error) = error.as_deref() {
                            ui.colored_label(palette.error, error);
                        }
                        if let Some(progress) = progress.as_deref() {
                            ui.label(format!("Progress: {progress}"));
                        }
                        if recovery_attempts > 0 {
                            ui.label(format!(
                                "Crash recovery attempts: {recovery_attempts}/2"
                            ));
                        }
                        if let Some(file) = active_file.as_deref() {
                            ui.label(format!("File: {file}"));
                        }
                        if let Some(program) = server_program.as_deref() {
                            ui.label(format!("Executable: {program}"));
                        }
                        ui.separator();
                        ui.strong(format!("Capabilities ({})", capability_labels.len()));
                        if capability_labels.is_empty() {
                            ui.label("No advertised capabilities yet.");
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for label in &capability_labels {
                                    ui.label(
                                        RichText::new(*label)
                                            .background_color(palette.surface)
                                            .color(palette.text),
                                    );
                                }
                            });
                        }
                        ui.label(format!(
                            "Document features: {} semantic tokens · {} code lenses · {} folding ranges · {} document links",
                            feature_counts.0,
                            feature_counts.1,
                            feature_counts.2,
                            feature_counts.3
                        ));
                        ui.label(format!(
                            "Workspace folders negotiated: {} · Workspace symbol cache entries: {}",
                            folders.len(),
                            symbol_cache
                        ));
                        for folder in &folders {
                            ui.label(format!("  {}", folder.display()));
                        }
                        ui.separator();
                        ui.strong("Server configuration");
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Open Settings").clicked() {
                                open_settings = true;
                            }
                            if ui.button("Edit LSP JSON").clicked() {
                                self.lsp_tools.config_editor_open = !self.lsp_tools.config_editor_open;
                            }
                            if ui.button("Restart server").clicked() {
                                restart = true;
                            }
                            if ui
                                .add_enabled(
                                    progress.is_some(),
                                    egui::Button::new("Cancel pending requests"),
                                )
                                .clicked()
                            {
                                cancel_requests = true;
                            }
                        });
                        if self.lsp_tools.config_editor_open {
                            if self.lsp_tools.config_editor_draft.is_empty() {
                                self.lsp_tools.config_editor_draft =
                                    self.base_config.lsp.server_settings.clone();
                            }
                            ui.add(
                                egui::TextEdit::multiline(&mut self.lsp_tools.config_editor_draft)
                                    .code_editor()
                                    .desired_rows(6)
                                    .hint_text(r#"{"rust-analyzer": {"checkOnSave": false}}"#),
                            );
                            if ui.button("Save LSP JSON").clicked() {
                                let draft = self.lsp_tools.config_editor_draft.trim().to_owned();
                                if draft.is_empty()
                                    || serde_json::from_str::<serde_json::Value>(&draft).is_ok()
                                {
                                    self.base_config.lsp.server_settings = draft;
                                    self.save_base_config();
                                    self.apply_effective_config();
                                    self.sync_lsp_document();
                                    self.status =
                                        "Saved language server settings".to_owned();
                                } else {
                                    self.status =
                                        "Invalid language server settings JSON".to_owned();
                                }
                            }
                        }
                        ui.separator();
                        ui.strong("Managed server install");
                        if let Some((language, server, command, installed, approved)) = plan {
                            ui.label(format!("Server: {server}"));
                            ui.label(match installed.as_deref() {
                                Some(path) => format!("Installed: {path}"),
                                None => "Not installed on PATH (offline fallback available)"
                                    .to_owned(),
                            });
                            let mut checked = approved;
                            if ui
                                .checkbox(
                                    &mut checked,
                                    "Approve managed install for this language",
                                )
                                .changed()
                            {
                                approval_change = Some((language.clone(), checked));
                            }
                            if let Some(command) = command.as_deref() {
                                ui.label(RichText::new(command).monospace());
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            approved && installed.is_none(),
                                            egui::Button::new("Run install"),
                                        )
                                        .clicked()
                                    {
                                        run_install = true;
                                    }
                                    if ui
                                        .add_enabled(
                                            approved && installed.is_some(),
                                            egui::Button::new("Run update"),
                                        )
                                        .clicked()
                                    {
                                        run_update = true;
                                    }
                                    if ui.button("Copy command").clicked() {
                                        ctx.copy_text(command.to_owned());
                                    }
                                });
                            } else {
                                ui.label(
                                    "No managed install command is available; install manually or configure PATH.",
                                );
                            }
                            if let Some(message) = self.lsp_tools.install_message.clone() {
                                ui.label(message);
                            }
                        } else {
                            ui.label("No extension-contributed language server for the active language.");
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("Logs").clicked() {
                                self.lsp_tools.trace_visible = !self.lsp_tools.trace_visible;
                            }
                        });
                        if self.lsp_tools.trace_visible {
                            ui.strong(format!("Server logs ({})", logs.len()));
                            egui::ScrollArea::vertical()
                                .id_salt("language-status-logs")
                                .max_height(120.0)
                                .show(ui, |ui| {
                                    for line in logs.iter().rev().take(40) {
                                        ui.label(RichText::new(line).monospace());
                                    }
                                });
                            ui.strong(format!("Request trace ({})", trace.len()));
                            egui::ScrollArea::vertical()
                                .id_salt("language-status-trace")
                                .max_height(140.0)
                                .show(ui, |ui| {
                                    for line in trace.iter().rev().take(60) {
                                        ui.label(RichText::new(line).monospace());
                                    }
                                });
                        }
                    });
            });
        if let Some((language, approved)) = approval_change {
            self.set_server_install_approval(&language, approved);
        }
        if run_install {
            self.run_managed_install();
        }
        if run_update {
            self.run_managed_update();
        }
        if cancel_requests {
            if self.lsp.cancel_pending_requests() {
                self.status = "Cancelled pending language server requests".to_owned();
            } else {
                self.status = "No active language server to cancel requests".to_owned();
            }
        }
        if restart {
            self.restart_language_server();
        }
        if open_settings {
            self.settings_draft = self.base_config.clone();
            self.workspace_settings_draft = self.workspace_settings.clone();
            self.settings_open = true;
            self.settings_tab = 5;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.lsp_tools.language_status_open = visible;
    }
}
