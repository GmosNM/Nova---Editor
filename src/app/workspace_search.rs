use super::*;
use super::workspace_ui::*;
use super::tab_actions::build_search_editor_results;
use crate::workspace::{SearchFileOptions, WorkspaceIndex};

impl EditorApp {

    // Index and symbols -----------------------------------------------------

    pub(super) fn rebuild_index_async(&mut self) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            self.workspace_state.index = WorkspaceIndex::default();
            return;
        }
        self.workspace_state.index_job = Some(pickers::SearchJob::spawn(move |cancel| {
            let mut index = WorkspaceIndex::default();
            index
                .rebuild(&roots, Some(cancel))
                .map_err(|error| error.to_string())?;
            Ok(index)
        }));
    }

    pub(super) fn poll_index_jobs(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.workspace_state.index_job.as_ref().and_then(pickers::SearchJob::poll) {
            self.workspace_state.index_job = None;
            match result {
                Ok(index) => {
                    self.status = format!("Indexed {} files", index.files().len());
                    self.workspace_state.index = index;
                }
                Err(error) => self.status = format!("Indexing failed: {error}"),
            }
            ctx.request_repaint();
        }
        if let Some(result) = self.workspace_state.symbol_job.as_ref().and_then(pickers::SearchJob::poll) {
            self.workspace_state.symbol_job = None;
            match result {
                Ok((index, symbols)) => {
                    let count = symbols.len();
                    self.workspace_state.index = index;
                    self.workspace_state.symbol_results = symbols;
                    self.status = format!("Found {count} workspace symbols");
                }
                Err(error) => self.status = format!("Symbol search failed: {error}"),
            }
            ctx.request_repaint();
        }
        if let Some(result) = self.workspace_state.search_editor_job.as_ref().and_then(pickers::SearchJob::poll) {
            self.workspace_state.search_editor_job = None;
            match result {
                Ok(results) => {
                    let count: usize = results.files.iter().map(|file| file.matches.len()).sum();
                    self.status = format!(
                        "Search editor: {count} match(es) in {} file(s)",
                        results.files.len()
                    );
                    self.workspace_state.search_editor.results = Some(results);
                }
                Err(error) => self.status = format!("Search editor: {error}"),
            }
            ctx.request_repaint();
        }
        if self.workspace_state.index_job.is_some()
            || self.workspace_state.symbol_job.is_some()
            || self.workspace_state.search_editor_job.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    pub(super) fn search_workspace_symbols_async(&mut self, query: String) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            self.workspace_state.symbol_results.clear();
            return;
        }
        self.workspace_state.symbol_results.clear();
        let mut index = self.workspace_state.index.clone();
        self.workspace_state.symbol_job = Some(pickers::SearchJob::spawn(move |cancel| {
            let mut index = std::mem::take(&mut index);
            if index.roots() != roots.as_slice() {
                index
                    .rebuild(&roots, Some(cancel))
                    .map_err(|error| error.to_string())?;
            } else {
                index
                    .refresh(Some(cancel))
                    .map_err(|error| error.to_string())?;
            }
            let symbols = index.search_symbols(&query, 500);
            Ok((index, symbols))
        }));
    }

    // Search editor ---------------------------------------------------------

    pub(super) fn open_search_editor(&mut self) {
        self.workspace_state.search_editor.open = true;
        self.workspace_state.search_editor.focus_pending = true;
        if self.workspace_state.search_editor.query.is_empty() && !self.find_files_query.is_empty() {
            self.workspace_state.search_editor.query = self.find_files_query.clone();
        }
        self.find_files_open = false;
        self.quick_open_open = false;
        self.close_search();
        self.lsp.close_completion();
    }

    pub(super) fn search_editor_active_selection(&self) -> Option<(PathBuf, usize, usize, usize, usize)> {
        let path = self.file.clone()?;
        let (start, end) = self.selection_range()?;
        if start == end {
            return None;
        }
        Some((path, start.row, start.col, end.row, end.col))
    }

    pub(super) fn run_search_editor(&mut self) {
        let roots = self.picker_roots().unwrap_or_default();
        if roots.is_empty() {
            self.status = "Search editor: Open a workspace folder first".into();
            return;
        }
        let editor = &self.workspace_state.search_editor;
        let query = editor.query.clone();
        if query.is_empty() {
            self.status = "Search editor: Enter a query".into();
            return;
        }
        let replacement = editor.replacement.clone();
        let options = SearchFileOptions {
            regex: editor.regex,
            case_sensitive: editor.case_sensitive,
            whole_word: editor.whole_word,
            multiline: editor.multiline,
        };
        let include = if editor.include.trim().is_empty() {
            self.config.search_include.clone()
        } else {
            editor.include.clone()
        };
        let exclude = if editor.exclude.trim().is_empty() {
            self.config.search_exclude.clone()
        } else {
            editor.exclude.clone()
        };
        let open_only = editor.open_editors_only;
        let selection = if editor.selection_only {
            self.search_editor_active_selection()
        } else {
            None
        };
        if editor.selection_only && selection.is_none() {
            self.status = "Search editor: Select text in the active editor or turn off selection scope".into();
            return;
        }
        let selection_scope = editor.selection_only;
        let open_buffers = self.replacement_open_buffers();
        let query_trimmed = query.trim().to_owned();
        {
            let queries = &mut self.workspace_state.search_editor.queries;
            queries.retain(|item| item != &query);
            queries.insert(0, query.clone());
            queries.truncate(20);
            self.find_files_query = query_trimmed;
        }
        let open_buffers_for_job = open_buffers.clone();
        let roots_for_job = roots.clone();
        self.workspace_state.search_editor.results = None;
        self.workspace_state.search_editor_job = Some(pickers::SearchJob::spawn(move |cancel| {
            build_search_editor_results(
                roots_for_job,
                query,
                replacement,
                options,
                include,
                exclude,
                open_buffers_for_job,
                open_only,
                selection,
                selection_scope,
                Some(cancel),
            )
        }));
    }

    pub(super) fn apply_search_editor_results(&mut self) -> Result<usize, String> {
        let results = self
            .workspace_state
            .search_editor
            .results
            .clone()
            .ok_or("Run the search first")?;
        if results.roots != self.workspace.roots() {
            return Err("Workspace changed; run the search again".into());
        }
        let mut prepared = Vec::new();
        let mut total = 0;
        for file in &results.files {
            let selected: Vec<&SearchEditorMatch> = file
                .matches
                .iter()
                .filter(|item| item.selected)
                .collect();
            if selected.is_empty() {
                continue;
            }
            let disk = fs::read_to_string(&file.path).map_err(|error| {
                format!("Cannot read {}: {error}", file.path.display())
            })?;
            if disk != file.disk {
                return Err(format!(
                    "{} changed since preview; run the search again",
                    file.path.display()
                ));
            }
            let open = self
                .tabs
                .iter()
                .find(|(_, document)| document.file.as_ref() == Some(&file.path));
            let current = match open {
                Some((_, document)) => document.to_text(),
                None => disk.clone(),
            };
            if current != file.original {
                return Err(format!(
                    "{} changed since preview; run the search again",
                    file.path.display()
                ));
            }
            let mut offsets: Vec<&SearchEditorMatch> = selected;
            offsets.sort_by(|left, right| right.byte_start.cmp(&left.byte_start));
            let mut updated = current.clone();
            for item in &offsets {
                if item.byte_end > updated.len() || item.byte_start > item.byte_end {
                    return Err("Match offsets are stale; run the search again".into());
                }
                updated.replace_range(item.byte_start..item.byte_end, &item.replacement);
            }
            total += offsets.len();
            prepared.push((
                file.path.clone(),
                file.original.clone(),
                open.map(|(index, _)| index),
                updated,
            ));
        }
        if total == 0 {
            return Err("Select at least one match".into());
        }
        let original_active = self.tabs.active_index();
        let mut undo_entries = Vec::new();
        for (path, original, index, updated) in prepared {
            if let Some(index) = index {
                self.switch_active_tab(index);
            } else {
                self.store_active_syntax_state();
                self.tabs.new_tab();
                self.load_active_syntax_state();
                *self.tabs.active_mut() =
                    Document::new(Some(path.clone()), original.clone(), String::new());
            }
            self.reset_search_for_active_document();
            self.undo_group_active = false;
            self.record_undo();
            self.tabs.active_mut().lines =
                Document::new(None, updated, String::new()).lines;
            self.clamp_cursor();
            self.changed();
            self.tabs.active_mut().preview = false;
            undo_entries.push((self.file.clone(), original));
        }
        self.switch_active_tab(original_active);
        self.reset_search_for_active_document();
        self.workspace_state
            .replace_undo
            .push(WorkspaceReplaceUndo { entries: undo_entries });
        Ok(total)
    }

    pub(super) fn undo_last_workspace_replace(&mut self) -> bool {
        let Some(undo) = self.workspace_state.replace_undo.pop() else {
            self.status = "No workspace replace to undo".to_owned();
            return false;
        };
        let original_active = self.tabs.active_index();
        let mut restored = 0;
        for (path, content) in undo.entries {
            let index = self
                .tabs
                .iter()
                .find(|(_, document)| document.file == path)
                .map(|(index, _)| index);
            if let Some(index) = index {
                self.switch_active_tab(index);
                self.undo_group_active = false;
                self.record_undo();
                self.tabs.active_mut().lines =
                    Document::new(None, content, String::new()).lines;
                self.clamp_cursor();
                self.changed();
                restored += 1;
            }
        }
        self.switch_active_tab(original_active);
        self.reset_search_for_active_document();
        self.status = format!("Undid workspace replace in {restored} file(s)");
        restored > 0
    }

    pub(super) fn show_search_editor(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.search_editor.open {
            return;
        }
        let mut visible = true;
        let mut run = false;
        let mut apply = false;
        let mut undo = false;
        let mut open_result = None;
        let palette = self.palette;
        egui::Window::new("Search editor")
            .open(&mut visible)
            .default_size([760.0, 520.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Query");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.workspace_state.search_editor.query)
                            .desired_width(360.0)
                            .hint_text("Text or regex"),
                    );
                    add_text_edit_context_menu(&response, ctx, &self.workspace_state.search_editor.query);
                    if self.workspace_state.search_editor.focus_pending {
                        response.request_focus();
                        self.workspace_state.search_editor.focus_pending = false;
                    }
                    if response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                        run = true;
                    }
                    if ui.button("Search").clicked() {
                        run = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Replace");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.workspace_state.search_editor.replacement)
                            .desired_width(360.0)
                            .hint_text("Replacement (supports $1, ${name})"),
                    );
                    add_text_edit_context_menu(&response, ctx, &self.workspace_state.search_editor.replacement);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.workspace_state.search_editor.regex, "Regex");
                    ui.checkbox(&mut self.workspace_state.search_editor.case_sensitive, "Case");
                    ui.checkbox(&mut self.workspace_state.search_editor.whole_word, "Whole word");
                    ui.checkbox(&mut self.workspace_state.search_editor.multiline, "Multiline");
                    ui.checkbox(&mut self.workspace_state.search_editor.open_editors_only, "Open editors");
                    ui.checkbox(&mut self.workspace_state.search_editor.selection_only, "Selection");
                    ui.checkbox(&mut self.workspace_state.search_editor.show_decorations, "Decorations");
                });
                ui.horizontal(|ui| {
                    ui.label("Include");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.workspace_state.search_editor.include)
                            .desired_width(170.0)
                            .hint_text("*.rs, src/**"),
                    );
                    ui.label("Exclude");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.workspace_state.search_editor.exclude)
                            .desired_width(170.0)
                            .hint_text("*.min.js, dist/**"),
                    );
                });
                if !self.workspace_state.search_editor.queries.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Recent:").small().color(self.palette.muted),
                        );
                        let queries = self.workspace_state.search_editor.queries.clone();
                        for (index, query) in queries.into_iter().enumerate() {
                            if ui
                                .small_button(trim_long(query.clone(), 24))
                                .clicked()
                            {
                                self.workspace_state.search_editor.query = query;
                                run = true;
                            }
                            if self.workspace_state.search_editor.queries.len() > 8 && index >= 7 {
                                break;
                            }
                        }
                    });
                }
                ui.separator();
                if self.workspace_state.search_editor_job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Searching...");
                    });
                }
                if let Some(results) = self.workspace_state.search_editor.results.as_mut() {
                    let total: usize = results.files.iter().map(|file| file.matches.len()).sum();
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{total} match(es) in {} file(s); {} binary skipped",
                            results.files.len(),
                            results.skipped_binary
                        ));
                        if ui.button("Apply selected to tabs").clicked() {
                            apply = true;
                        }
                        if ui.button("Undo last workspace replace").clicked() {
                            undo = true;
                        }
                    });
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for file in &mut results.files {
                                let label = results
                                    .roots
                                    .iter()
                                    .find_map(|root| file.path.strip_prefix(root).ok())
                                    .unwrap_or(&file.path)
                                    .display()
                                    .to_string();
                                ui.strong(label);
                                for item in &mut file.matches {
                                    ui.horizontal(|ui| {
                                        ui.checkbox(
                                            &mut item.selected,
                                            format!(
                                                "{}:{}",
                                                item.start_row + 1,
                                                item.start_col + 1
                                            ),
                                        );
                                        if ui
                                            .link(trim_long(item.preview.clone(), 90))
                                            .clicked()
                                        {
                                            open_result = Some((
                                                file.path.clone(),
                                                item.start_row,
                                                item.start_col,
                                            ));
                                        }
                                        if !item.replacement.is_empty() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "→ {}",
                                                    trim_long(item.replacement.clone(), 40)
                                                ))
                                                .color(palette.insert),
                                            );
                                        }
                                    });
                                }
                            }
                        });
                }
                if let Some(error) = self.search_editor_error() {
                    ui.label(RichText::new(error).color(palette.error));
                }
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        let mut messages = Vec::new();
        if run {
            self.run_search_editor();
        }
        if apply {
            match self.apply_search_editor_results() {
                Ok(count) => {
                    messages.push(format!(
                        "Applied {count} replacement(s) to tabs; save to keep changes"
                    ));
                    self.workspace_state.search_editor.results = None;
                }
                Err(error) => messages.push(format!("Search editor: {error}")),
            }
        }
        if undo {
            self.undo_last_workspace_replace();
        }
        if let Some((path, row, col)) = open_result {
            self.open_path(path);
            self.row = row.min(self.lines.len().saturating_sub(1));
            self.col = col.min(self.line_len(self.row));
            self.clamp_cursor();
            self.cursor_follow_pending = true;
        }
        for message in messages {
            self.status = message;
        }
        self.workspace_state.search_editor.open = visible;
        if !visible {
            self.workspace_state.search_editor_job = None;
        }
    }

    fn search_editor_error(&self) -> Option<String> {
        if self.workspace_state.search_editor.results.is_some() || self.workspace_state.search_editor_job.is_some() {
            return None;
        }
        let query = &self.workspace_state.search_editor.query;
        if query.is_empty() || !self.workspace_state.search_editor.regex {
            return None;
        }
        let options = SearchFileOptions {
            regex: true,
            case_sensitive: self.workspace_state.search_editor.case_sensitive,
            whole_word: self.workspace_state.search_editor.whole_word,
            multiline: self.workspace_state.search_editor.multiline,
        };
        workspace::build_search_regex(query, options).err()
    }

}
