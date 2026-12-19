use super::*;
use similar::ChangeTag;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FormatPurpose {
    #[default]
    Document,
    Save,
    Selection,
    OnType,
    OnPaste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IgnoreScope {
    Session,
    Workspace,
    User,
}

impl IgnoreScope {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Session => "Session",
            Self::Workspace => "Workspace",
            Self::User => "User",
        }
    }
}

pub(super) struct EditPreview {
    pub title: String,
    pub preview: RenamePreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HierarchyKind {
    Call,
    Type,
}

pub(super) struct HierarchyState {
    pub open: bool,
    pub kind: HierarchyKind,
    pub roots: Vec<lsp::HierarchyItem>,
    pub selected: Option<usize>,
    pub incoming: Vec<lsp::HierarchyCall>,
    pub supertypes: Vec<lsp::HierarchyItem>,
    pub loading: bool,
    pub error: Option<String>,
}

impl Default for HierarchyState {
    fn default() -> Self {
        Self {
            open: false,
            kind: HierarchyKind::Call,
            roots: Vec::new(),
            selected: None,
            incoming: Vec::new(),
            supertypes: Vec::new(),
            loading: false,
            error: None,
        }
    }
}

pub(super) struct InstallPlan {
    pub language: String,
    pub server: String,
    pub command: Option<String>,
    pub installed_program: Option<PathBuf>,
    pub approved: bool,
}

pub(super) struct V04State {
    pub language_status_open: bool,
    pub diagnostics_session_ignored: BTreeSet<String>,
    pub show_ignored_diagnostics: bool,
    pub diagnostic_source_filter: String,
    pub diagnostic_text_filter: String,
    pub inline_severity: bool,
    pub format_purpose: FormatPurpose,
    pub pending_action_title: Option<String>,
    pub edit_preview: Option<EditPreview>,
    pub hierarchy: HierarchyState,
    pub install_plan: Option<InstallPlan>,
    pub install_message: Option<String>,
    pub trace_visible: bool,
    pub config_editor_open: bool,
    pub config_editor_draft: String,
    pub document_features_key: Option<String>,
    pub selection_pending: Option<bool>,
    pub settings_new_ignore_rule: String,
    #[cfg(test)]
    pub install_probe_override: Option<Option<PathBuf>>,
}

impl Default for V04State {
    fn default() -> Self {
        Self {
            language_status_open: false,
            diagnostics_session_ignored: BTreeSet::new(),
            show_ignored_diagnostics: false,
            diagnostic_source_filter: String::new(),
            diagnostic_text_filter: String::new(),
            inline_severity: true,
            format_purpose: FormatPurpose::Document,
            pending_action_title: None,
            edit_preview: None,
            hierarchy: HierarchyState::default(),
            install_plan: None,
            install_message: None,
            trace_visible: false,
            config_editor_open: false,
            config_editor_draft: String::new(),
            document_features_key: None,
            selection_pending: None,
            settings_new_ignore_rule: String::new(),
            #[cfg(test)]
            install_probe_override: None,
        }
    }
}

fn normalize_rule(rule: &str) -> String {
    rule.trim().to_ascii_lowercase()
}

pub(super) fn diagnostic_rule_keys(diagnostic: &lsp::Diagnostic) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(source) = diagnostic.source() {
        let source = normalize_rule(source);
        if !source.is_empty() {
            keys.push(format!("source:{source}"));
        }
    }
    if let Some(code) = diagnostic.code() {
        let code = normalize_rule(&code);
        if !code.is_empty() {
            keys.push(format!("code:{code}"));
        }
    }
    keys
}

impl EditorApp {
    pub(super) fn effective_ignored_rules(&self) -> BTreeSet<String> {
        let mut rules = BTreeSet::new();
        for rule in &self.base_config.lsp.diagnostics_ignored {
            let rule = normalize_rule(rule);
            if !rule.is_empty() {
                rules.insert(rule);
            }
        }
        if let Some(workspace) = &self.workspace_settings.diagnostics_ignored {
            for rule in workspace {
                let rule = normalize_rule(rule);
                if !rule.is_empty() {
                    rules.insert(rule);
                }
            }
        }
        for rule in &self.v04.diagnostics_session_ignored {
            let rule = normalize_rule(rule);
            if !rule.is_empty() {
                rules.insert(rule);
            }
        }
        rules
    }

    pub(super) fn ignored_rule_signature(&self) -> String {
        self.effective_ignored_rules()
            .into_iter()
            .collect::<Vec<_>>()
            .join("|")
    }

    pub(super) fn diagnostic_is_ignored(&self, diagnostic: &lsp::Diagnostic) -> bool {
        let rules = self.effective_ignored_rules();
        diagnostic_rule_keys(diagnostic)
            .iter()
            .any(|key| rules.contains(key))
    }

    pub(super) fn check_ignore_rule(&self, rule: &str, scope: IgnoreScope) -> bool {
        let rule = normalize_rule(rule);
        match scope {
            IgnoreScope::Session => self.v04.diagnostics_session_ignored.contains(&rule),
            IgnoreScope::Workspace => self
                .workspace_settings
                .diagnostics_ignored
                .as_ref()
                .is_some_and(|rules| rules.iter().any(|item| normalize_rule(item) == rule)),
            IgnoreScope::User => self
                .base_config
                .lsp
                .diagnostics_ignored
                .iter()
                .any(|item| normalize_rule(item) == rule),
        }
    }

    pub(super) fn set_ignore_rule(&mut self, rule: &str, scope: IgnoreScope, ignore: bool) {
        let rule = normalize_rule(rule);
        if rule.is_empty() {
            return;
        }
        match scope {
            IgnoreScope::Session => {
                if ignore {
                    self.v04.diagnostics_session_ignored.insert(rule.clone());
                } else {
                    self.v04.diagnostics_session_ignored.remove(&rule);
                }
            }
            IgnoreScope::Workspace => {
                let mut rules = self
                    .workspace_settings
                    .diagnostics_ignored
                    .clone()
                    .unwrap_or_default();
                let mut draft_rules = self
                    .workspace_settings_draft
                    .diagnostics_ignored
                    .clone()
                    .unwrap_or_default();
                if ignore {
                    if !rules.iter().any(|item| normalize_rule(item) == rule) {
                        rules.push(rule.clone());
                    }
                    if !draft_rules.iter().any(|item| normalize_rule(item) == rule) {
                        draft_rules.push(rule.clone());
                    }
                } else {
                    rules.retain(|item| normalize_rule(item) != rule);
                    draft_rules.retain(|item| normalize_rule(item) != rule);
                }
                self.workspace_settings.diagnostics_ignored = Some(rules.clone());
                self.workspace_settings_draft.diagnostics_ignored = Some(draft_rules);
                if let Some(root) = self.workspace.root() {
                    let _ = settings::save_workspace_settings(root, &self.workspace_settings);
                }
            }
            IgnoreScope::User => {
                if ignore {
                    if !self
                        .base_config
                        .lsp
                        .diagnostics_ignored
                        .iter()
                        .any(|item| normalize_rule(item) == rule)
                    {
                        self.base_config.lsp.diagnostics_ignored.push(rule.clone());
                    }
                } else {
                    self.base_config
                        .lsp
                        .diagnostics_ignored
                        .retain(|item| normalize_rule(item) != rule);
                }
                self.save_base_config();
            }
        }
        self.apply_effective_config();
        self.lsp_diagnostics.invalidate_filter_cache();
        self.status = format!(
            "{} diagnostic rule {} ({})",
            if ignore { "Ignored" } else { "Restored" },
            rule,
            scope.label().to_ascii_lowercase()
        );
    }

    pub(super) fn diagnostic_passes_filters(&self, diagnostic: &lsp::Diagnostic) -> bool {
        let source = self.v04.diagnostic_source_filter.trim().to_ascii_lowercase();
        if !source.is_empty() {
            let matches_source = diagnostic
                .source()
                .is_some_and(|value| value.to_ascii_lowercase().contains(&source));
            if !matches_source {
                return false;
            }
        }
        let text = self.v04.diagnostic_text_filter.trim().to_ascii_lowercase();
        if !text.is_empty() {
            let code = diagnostic.code().unwrap_or_default().to_ascii_lowercase();
            let haystack = format!(
                "{} {} {}",
                diagnostic.message.to_ascii_lowercase(),
                code,
                diagnostic
                    .source()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
            );
            if !haystack.contains(&text) {
                return false;
            }
        }
        true
    }

    pub(super) fn diagnostic_clipboard_text(
        &self,
        path: Option<&Path>,
        diagnostic: &lsp::Diagnostic,
    ) -> String {
        let location = path
            .map(|path| {
                format!(
                    "{}:{}:{}",
                    path.display(),
                    diagnostic.line + 1,
                    diagnostic.start + 1
                )
            })
            .unwrap_or_else(|| {
                format!("Untitled:{}:{}", diagnostic.line + 1, diagnostic.start + 1)
            });
        let mut meta = vec![format!("severity={}", diagnostic.severity)];
        if let Some(source) = diagnostic.source() {
            meta.push(format!("source={source}"));
        }
        if let Some(code) = diagnostic.code() {
            meta.push(format!("code={code}"));
        }
        format!(
            "{location} [{}] {}\n{}",
            meta.join(", "),
            diagnostic.message,
            diagnostic
                .related_information()
                .iter()
                .map(|related| format!("  related: {} ({})", related.message, related.uri))
                .collect::<Vec<_>>()
                .join("\n")
        )
    }

    pub(super) fn clear_workspace_diagnostics(&mut self) {
        self.lsp.clear_diagnostics();
        self.diagnostics_dirty = false;
        self.diagnostics_ready = None;
        self.lsp_diagnostics.invalidate_filter_cache();
        self.terminal.emit_output(
            "\r\n\x1b[36m[LSP] Cleared workspace diagnostics\x1b[0m\r\n",
        );
        self.status = "Cleared workspace diagnostics".to_owned();
    }

    pub(super) fn open_problem_location(
        &mut self,
        path: PathBuf,
        line: u32,
        col: u32,
    ) -> bool {
        self.store_active_syntax_state();
        let open_result = self.tabs.open_path(path);
        self.load_active_syntax_state();
        match open_result {
            Ok(_) => {
                self.adopt_active_tab_in_split();
                self.reset_search_for_active_document();
                self.lsp_document_sync_needed = true;
                self.focus_initialized = false;
                self.row = (line as usize).min(self.lines.len() - 1);
                self.col = utf16_column_to_char_index(&self.lines[self.row], col);
                self.selection_anchor = None;
                self.clamp_cursor();
                self.scroll_row = self.row;
                self.display_scroll_row = self.row as f32;
                self.wheel_scroll_remainder = 0.0;
                self.scroll_col = 0;
                self.editor_focus_pending = true;
                true
            }
            Err(error) => {
                self.status = format!("Could not open diagnostic: {error}");
                false
            }
        }
    }

    pub(super) fn visible_problem_locations(&self) -> Vec<(PathBuf, lsp::Diagnostic)> {
        let roots = self.workspace.roots().to_vec();
        let active = self
            .file
            .as_ref()
            .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()));
        let mut all = self.lsp.diagnostics_in_roots(&roots);
        if let Some(active_path) = active.as_ref() {
            all.retain(|(path, _)| path != active_path);
            all.extend(
                self.lsp
                    .diagnostics_for_path(active_path)
                    .into_iter()
                    .map(|diagnostic| (active_path.clone(), diagnostic)),
            );
        }
        all.retain(|(_, diagnostic)| {
            let bucket = (diagnostic.severity.clamp(1, 4) - 1) as usize;
            self.problems_filters[bucket]
                && self.diagnostic_passes_filters(diagnostic)
                && (self.v04.show_ignored_diagnostics || !self.diagnostic_is_ignored(diagnostic))
        });
        all.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then(left.1.line.cmp(&right.1.line))
                .then(left.1.start.cmp(&right.1.start))
                .then(left.1.severity.cmp(&right.1.severity))
        });
        all
    }

    pub(super) fn jump_problem(&mut self, forward: bool, workspace_scope: bool) {
        let current_path = self
            .file
            .as_ref()
            .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()));
        let mut locations = self.visible_problem_locations();
        if !workspace_scope {
            if let Some(active) = current_path.as_ref() {
                locations.retain(|(path, _)| path == active);
            }
        }
        if locations.is_empty() {
            self.status = "No problems match the current filters".to_owned();
            return;
        }
        let current = (self.row as u32, self.col as u32);
        let selected = if forward {
            let mut found = None;
            for (path, diagnostic) in &locations {
                let same_file = current_path.as_deref() == Some(path.as_path());
                if same_file
                    && (diagnostic.line, diagnostic.start) > current
                {
                    found = Some((path.clone(), diagnostic.line, diagnostic.start));
                    break;
                }
                if !same_file && current_path.is_none() {
                    found = Some((path.clone(), diagnostic.line, diagnostic.start));
                    break;
                }
            }
            if found.is_none() {
                for (path, diagnostic) in &locations {
                    if current_path.as_deref() != Some(path.as_path()) {
                        found = Some((path.clone(), diagnostic.line, diagnostic.start));
                        break;
                    }
                }
            }
            found.or_else(|| {
                locations
                    .first()
                    .map(|(path, d)| (path.clone(), d.line, d.start))
            })
        } else {
            let mut found = None;
            for (path, diagnostic) in locations.iter().rev() {
                let same_file = current_path.as_deref() == Some(path.as_path());
                if same_file && (diagnostic.line, diagnostic.start) < current {
                    found = Some((path.clone(), diagnostic.line, diagnostic.start));
                    break;
                }
            }
            found.or_else(|| {
                locations
                    .last()
                    .map(|(path, d)| (path.clone(), d.line, d.start))
            })
        };
        if let Some((path, line, col)) = selected {
            self.open_problem_location(path, line, col);
        }
    }

    pub(super) fn format_selection(&mut self) {
        if !self.lsp.has_active_document() {
            self.status = "Format selection requires an active language server".to_owned();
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
        self.v04.format_purpose = FormatPurpose::Selection;
        let tab_size = self.config.indent_size.clamp(1, 16) as u32;
        if self.lsp.request_format_range(start, end, tab_size) {
            self.status = "Formatting selection...".to_owned();
        } else {
            self.action_snapshot = None;
            self.v04.format_purpose = FormatPurpose::Document;
            self.status = "Format selection is not supported by the active language server"
                .to_owned();
        }
    }

    pub(super) fn maybe_format_on_type(&mut self, ch: &str) {
        if !self.config.lsp.format_on_type || !self.lsp.has_active_document() {
            return;
        }
        if self.lsp.completion_open() || self.format_on_save_pending.is_some() {
            return;
        }
        if self.lsp.capabilities().enabled_feature_count() > 0
            && !self.lsp.capabilities().on_type_formatting
        {
            return;
        }
        if !matches!(ch, ";" | "}" | ")" | "\n") {
            return;
        }
        let last = ch.chars().last().unwrap_or(' ');
        if !matches!(last, ';' | '}' | ')' | '\n') {
            return;
        }
        let position = self.lsp_cursor_position();
        let tab_size = self.config.indent_size.clamp(1, 16) as u32;
        let snapshot = self.document_snapshot();
        if self
            .lsp
            .request_format_on_type(position, &last.to_string(), tab_size)
        {
            self.action_snapshot = Some(snapshot);
            self.v04.format_purpose = FormatPurpose::OnType;
        }
    }

    pub(super) fn maybe_format_on_paste(&mut self) {
        if !self.config.lsp.format_on_paste || !self.lsp.has_active_document() {
            return;
        }
        if self.format_on_save_pending.is_some() {
            return;
        }
        if self.lsp.capabilities().enabled_feature_count() > 0
            && !self.lsp.capabilities().formatting
        {
            return;
        }
        let tab_size = self.config.indent_size.clamp(1, 16) as u32;
        let snapshot = self.document_snapshot();
        if self.lsp.request_format_with_tab_size(tab_size) {
            self.action_snapshot = Some(snapshot);
            self.v04.format_purpose = FormatPurpose::OnPaste;
        }
    }

    pub(super) fn preview_or_apply_action(
        &mut self,
        title: String,
        edits: Vec<lsp::DocumentEdit>,
    ) -> Result<(), String> {
        if edits.is_empty() {
            self.action_snapshot = None;
            self.v04.pending_action_title = None;
            self.status = format!("{title}: no changes needed");
            return Ok(());
        }
        let snapshot = self
            .action_snapshot
            .take()
            .unwrap_or_else(|| self.document_snapshot());
        let preview = self.build_rename_preview(edits, snapshot)?;
        self.v04.edit_preview = Some(EditPreview { title: title.clone(), preview });
        self.v04.pending_action_title = None;
        self.status = format!("Review {title} changes before applying");
        Ok(())
    }

    pub(super) fn resolve_or_preview_action(&mut self, action: &lsp::CodeAction) {
        if action.resolvable {
            if self.action_snapshot.is_none() {
                self.action_snapshot = Some(self.document_snapshot());
            }
            self.v04.pending_action_title = Some(action.title.clone());
            if !self.lsp.resolve_code_action(action) {
                self.v04.pending_action_title = None;
                self.action_snapshot = None;
                self.status = "Code action requires an active language server".to_owned();
            }
            return;
        }
        match action.edits.clone() {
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
        self.v04.pending_action_title = Some(label.to_owned());
        if self.lsp.request_source_action(kind) {
            self.status = format!("{label}...");
        } else {
            self.action_snapshot = None;
            self.v04.pending_action_title = None;
            self.status = format!("{label} requires an active language server");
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
        self.v04.hierarchy = HierarchyState {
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
        if !self.lsp.has_active_document()
            || (self.lsp.capabilities().enabled_feature_count() > 0
                && !self.lsp.capabilities().selection_ranges)
        {
            if outward {
                self.expand_selection();
            } else {
                self.shrink_selection();
            }
            return;
        }
        if self
            .lsp
            .request_selection_ranges(self.lsp_cursor_position())
        {
            self.v04.selection_pending = Some(outward);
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
        let Some((uri, version)) = self.lsp.active_document_key() else {
            self.v04.document_features_key = None;
            self.v04.selection_pending = None;
            return;
        };
        let key = format!(
            "{}:{}:{}:{}",
            uri,
            version,
            self.lsp.state.label(),
            self.lsp.capabilities().enabled_feature_count()
        );
        if self.v04.document_features_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.v04.document_features_key = Some(key);
        self.v04.selection_pending = None;
        let enabled = self.lsp.capabilities().enabled_feature_count();
        if enabled == 0 {
            return;
        }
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

    pub(super) fn poll_v04_lsp_results(&mut self) {
        if let Some(outward) = self.v04.selection_pending {
            let ranges = self.lsp.selection_ranges().to_vec();
            if !ranges.is_empty() {
                self.v04.selection_pending = None;
                self.apply_selection_range_result(&ranges, outward);
            }
        }
        if let Some(result) = self.lsp.take_call_hierarchy_prepared() {
            match result {
                Ok(items) => {
                    self.v04.hierarchy.loading = false;
                    self.v04.hierarchy.roots = items;
                    self.v04.hierarchy.selected = self
                        .v04
                        .hierarchy
                        .roots
                        .first()
                        .map(|_| 0);
                    if self.v04.hierarchy.selected.is_some() {
                        let item = self.v04.hierarchy.roots[0].clone();
                        self.v04.hierarchy.loading = true;
                        self.lsp.request_incoming_calls(&item);
                    } else {
                        self.v04.hierarchy.error = Some("No call hierarchy item at cursor".to_owned());
                    }
                }
                Err(error) => {
                    self.v04.hierarchy.loading = false;
                    self.v04.hierarchy.error = Some(error);
                }
            }
        }
        if let Some(result) = self.lsp.take_call_hierarchy_incoming() {
            self.v04.hierarchy.loading = false;
            match result {
                Ok(calls) => {
                    self.v04.hierarchy.incoming = calls;
                    self.v04.hierarchy.error = None;
                }
                Err(error) => self.v04.hierarchy.error = Some(error),
            }
        }
        if let Some(result) = self.lsp.take_type_hierarchy_prepared() {
            match result {
                Ok(items) => {
                    self.v04.hierarchy.loading = false;
                    self.v04.hierarchy.roots = items;
                    self.v04.hierarchy.selected = self
                        .v04
                        .hierarchy
                        .roots
                        .first()
                        .map(|_| 0);
                    if self.v04.hierarchy.selected.is_some() {
                        let item = self.v04.hierarchy.roots[0].clone();
                        self.v04.hierarchy.loading = true;
                        self.lsp.request_supertypes(&item);
                    } else {
                        self.v04.hierarchy.error =
                            Some("No type hierarchy item at cursor".to_owned());
                    }
                }
                Err(error) => {
                    self.v04.hierarchy.loading = false;
                    self.v04.hierarchy.error = Some(error);
                }
            }
        }
        if let Some(result) = self.lsp.take_type_hierarchy_supertypes() {
            self.v04.hierarchy.loading = false;
            match result {
                Ok(items) => {
                    self.v04.hierarchy.supertypes = items;
                    self.v04.hierarchy.error = None;
                }
                Err(error) => self.v04.hierarchy.error = Some(error),
            }
        }
        if let Some(result) = self.lsp.take_execute_command() {
            self.status = match result {
                Ok(()) => "Language server command executed".to_owned(),
                Err(error) => format!("Command failed: {error}"),
            };
        }
    }

    pub(super) fn refresh_install_plan(&mut self) {
        let Some(language) = self
            .file
            .as_ref()
            .and_then(|path| syntax::language_for_path(path))
        else {
            self.v04.install_plan = None;
            return;
        };
        let Some((server, _)) = lsp::server_setup_hint(&language) else {
            self.v04.install_plan = None;
            return;
        };
        let command = lsp::install_command_for_language(&language).map(str::to_owned);
        #[cfg(test)]
        let installed_program = match &self.v04.install_probe_override {
            Some(installed) => installed.clone(),
            None => lsp::server_installed_program(&language),
        };
        #[cfg(not(test))]
        let installed_program = lsp::server_installed_program(&language);
        let approved = self
            .base_config
            .lsp
            .approved_server_installs
            .iter()
            .any(|item| item.eq_ignore_ascii_case(&language));
        self.v04.install_plan = Some(InstallPlan {
            language,
            server: server.to_owned(),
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
        if let Some(plan) = self.v04.install_plan.as_mut()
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
        let Some(plan) = self.v04.install_plan.as_ref() else {
            self.status = "No managed install is available for this language".to_owned();
            return;
        };
        if !plan.approved {
            self.status = "Approve the install command before running it".to_owned();
            return;
        }
        if plan.installed_program.is_some() {
            self.status = format!("{} is already installed", plan.server);
            return;
        }
        let Some(command) = plan.command.clone() else {
            self.v04.install_message =
                Some("No offline install command is available for this server.".to_owned());
            self.status = "Offline fallback: install the server manually and retry LSP".to_owned();
            return;
        };
        let directory = self
            .workspace
            .root()
            .map(Path::to_path_buf)
            .or_else(|| self.file.as_ref().and_then(|path| path.parent().map(Path::to_path_buf)))
            .or_else(|| env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        match self.terminal.run_in_new_session(&directory, &command) {
            Ok(()) => {
                self.terminal.open = true;
                self.v04.install_message = Some(format!(
                    "Started `{command}` in the terminal. After it finishes, restart the language server."
                ));
                self.status = format!("Installing {} via terminal", plan.server);
            }
            Err(error) => {
                self.v04.install_message = Some(format!(
                    "Offline fallback: could not run install command ({error}). Install {} manually and use Retry LSP.",
                    plan.server
                ));
                self.status = format!("Managed install failed: {error}");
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
        let Some(preview) = self.v04.edit_preview.as_ref() else {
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
                let preview = self.v04.edit_preview.as_ref().expect("preview exists");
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
            let Some(preview) = self.v04.edit_preview.take() else {
                return;
            };
            self.status = match self.apply_preview_edits(preview.preview) {
                Ok(count) => format!(
                    "Applied {} to {count} file(s); save tabs to keep changes",
                    preview.title
                ),
                Err(error) => format!("{} failed: {error}", preview.title),
            };
            self.v04.pending_action_title = None;
        } else if cancel {
            self.v04.edit_preview = None;
            self.v04.pending_action_title = None;
            self.action_snapshot = None;
            self.status = format!("{title} cancelled");
        }
        if self.v04.edit_preview.is_none() {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn show_hierarchy(&mut self, ctx: &egui::Context) {
        if !self.v04.hierarchy.open {
            return;
        }
        let palette = self.palette;
        let kind = self.v04.hierarchy.kind;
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
                if self.v04.hierarchy.loading {
                    ui.label("Loading hierarchy...");
                }
                if let Some(error) = self.v04.hierarchy.error.clone() {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let roots = self.v04.hierarchy.roots.clone();
                    for (index, item) in roots.iter().enumerate() {
                        let selected = self.v04.hierarchy.selected == Some(index);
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
                            self.v04.hierarchy.selected = Some(index);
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
                                self.v04.hierarchy.incoming.len()
                            ));
                            for call in &self.v04.hierarchy.incoming {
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
                                self.v04.hierarchy.supertypes.len()
                            ));
                            for item in &self.v04.hierarchy.supertypes {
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
                            .v04
                            .hierarchy
                            .selected
                            .and_then(|index| self.v04.hierarchy.roots.get(index).cloned());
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
                    self.v04.hierarchy.loading = true;
                    self.lsp.request_incoming_calls(&item);
                }
                HierarchyKind::Type => {
                    self.v04.hierarchy.loading = true;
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
        self.v04.hierarchy.open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
        let _ = palette;
    }

    pub(super) fn show_language_status(&mut self, ctx: &egui::Context) {
        if !self.v04.language_status_open {
            return;
        }
        let palette = self.palette;
        let mut visible = true;
        let state = self.lsp.state;
        let status = self.lsp.status.clone();
        let error = self.lsp.error_detail().map(str::to_owned);
        let server_name = self.lsp.server_name().map(str::to_owned);
        let server_program = self
            .lsp
            .server_program()
            .map(|path| path.display().to_string());
        let progress = self.lsp.active_progress_label();
        let recovery_attempts = self.lsp.recovery_attempts();
        let capabilities = self.lsp.capabilities().clone();
        let capability_labels = lsp::server_capability_labels(&capabilities);
        let folders = self.workspace.roots().to_vec();
        let symbol_cache = self.lsp.workspace_symbol_cache_len();
        let logs = self.lsp.server_logs().to_vec();
        let trace = self.lsp.trace_entries();
        let active_file = self.file.as_ref().map(|path| path.display().to_string());
        let language = self
            .file
            .as_ref()
            .and_then(|path| syntax::language_for_path(path));
        let language_label = language
            .as_deref()
            .map(dialogs::language_display_name)
            .unwrap_or_else(|| "Not detected".to_owned());
        let profile = crate::language::profile_for_path(self.file.as_deref());
        let profile_line = format!(
            "{} · formatter {} · {} · {} profiles available",
            profile.label,
            profile.formatter.unwrap_or("none"),
            if profile.prefer_tabs {
                "tabs"
            } else {
                "spaces"
            },
            crate::language::ALL_PROFILES.len()
        );
        self.refresh_install_plan();
        let plan = self.v04.install_plan.as_ref().map(|plan| {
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
        let mut approval_change: Option<(String, bool)> = None;
        egui::Window::new("Language status")
            .open(&mut visible)
            .collapsible(false)
            .default_size([640.0, 520.0])
            .show(ctx, |ui| {
                ui.set_width(600.0);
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
                    .max_height(430.0)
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
                                self.v04.config_editor_open = !self.v04.config_editor_open;
                            }
                            if ui.button("Restart server").clicked() {
                                restart = true;
                            }
                        });
                        if self.v04.config_editor_open {
                            if self.v04.config_editor_draft.is_empty() {
                                self.v04.config_editor_draft =
                                    self.base_config.lsp.server_settings.clone();
                            }
                            ui.add(
                                egui::TextEdit::multiline(&mut self.v04.config_editor_draft)
                                    .code_editor()
                                    .desired_rows(6)
                                    .hint_text(r#"{"rust-analyzer": {"checkOnSave": false}}"#),
                            );
                            if ui.button("Save LSP JSON").clicked() {
                                let draft = self.v04.config_editor_draft.trim().to_owned();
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
                                    if ui.button("Copy command").clicked() {
                                        ctx.copy_text(command.to_owned());
                                    }
                                });
                            } else {
                                ui.label(
                                    "No managed install command is available; install manually or configure PATH.",
                                );
                            }
                            if let Some(message) = self.v04.install_message.clone() {
                                ui.label(message);
                            }
                        } else {
                            ui.label("No built-in server mapping for the active language.");
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("Logs").clicked() {
                                self.v04.trace_visible = !self.v04.trace_visible;
                            }
                        });
                        if self.v04.trace_visible {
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
        self.v04.language_status_open = visible;
    }
}
