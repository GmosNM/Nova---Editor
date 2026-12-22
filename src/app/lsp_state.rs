use super::*;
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

pub(super) struct ExtensionLspInfo {
    pub server: String,
    pub install_command: Option<String>,
    pub install_hint: String,
    pub programs: Vec<String>,
}

pub(super) struct InstallPlan {
    pub language: String,
    pub server: String,
    pub command: Option<String>,
    pub installed_program: Option<PathBuf>,
    pub approved: bool,
}

pub(super) struct LspToolsState {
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
    pub document_highlights_signature: Option<String>,
    pub document_highlights_sent: bool,
    pub document_highlights_due: Option<Instant>,
    pub selection_pending: Option<bool>,
    pub settings_new_ignore_rule: String,
    #[cfg(test)]
    pub install_probe_override: Option<Option<PathBuf>>,
}

impl Default for LspToolsState {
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
            document_highlights_signature: None,
            document_highlights_sent: false,
            document_highlights_due: None,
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
        for rule in &self.lsp_tools.diagnostics_session_ignored {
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
            IgnoreScope::Session => self.lsp_tools.diagnostics_session_ignored.contains(&rule),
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
                    self.lsp_tools.diagnostics_session_ignored.insert(rule.clone());
                } else {
                    self.lsp_tools.diagnostics_session_ignored.remove(&rule);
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
        let source = self.lsp_tools.diagnostic_source_filter.trim().to_ascii_lowercase();
        if !source.is_empty() {
            let matches_source = diagnostic
                .source()
                .is_some_and(|value| value.to_ascii_lowercase().contains(&source));
            if !matches_source {
                return false;
            }
        }
        let text = self.lsp_tools.diagnostic_text_filter.trim().to_ascii_lowercase();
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
                && (self.lsp_tools.show_ignored_diagnostics || !self.diagnostic_is_ignored(diagnostic))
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
}
