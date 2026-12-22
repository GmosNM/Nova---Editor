use super::*;
use similar::{ChangeTag, TextDiff};

pub(super) struct RenamePreview {
    pub documents: Vec<lsp::DocumentEdit>,
    pub snapshot: Vec<(Option<PathBuf>, String)>,
    pub disk_snapshot: Vec<(PathBuf, String)>,
    pub files: Vec<RenamePreviewFile>,
}

pub(super) struct RenamePreviewFile {
    pub path: PathBuf,
    pub lines: Vec<(ChangeTag, String)>,
}

pub(super) fn preview_disk_stale(preview: &RenamePreview) -> Option<String> {
    for (path, expected) in &preview.disk_snapshot {
        let current = match fs::read_to_string(path) {
            Ok(content) => content.replace("\r\n", "\n"),
            Err(error) => {
                return Some(format!(
                    "Cannot verify {} before applying the edit: {error}",
                    path.display()
                ));
            }
        };
        if current != *expected {
            return Some(format!(
                "{} changed on disk since the preview was created; try again",
                path.display()
            ));
        }
    }
    None
}

impl EditorApp {
    pub(super) fn request_lsp_completion(&mut self) {
        self.completion_index = 0;
        self.completion_view_index = None;
        let prefix = completion_prefix(&self.lines[self.row], self.col);
        if !self.request_js_completion(&prefix) {
            self.lsp
                .request_completion_for_prefix(self.lsp_cursor_position(), &prefix);
        }
    }

    pub(super) fn open_lsp_definition(&mut self, location: lsp::Location) {
        self.open_lsp_navigation_location("Definition", location, "definition");
    }

    pub(super) fn open_lsp_navigation(&mut self, kind: lsp::NavigationKind, location: lsp::Location) {
        self.open_lsp_navigation_location(kind.label(), location, kind.label());
    }

    fn open_lsp_navigation_location(
        &mut self,
        label: &str,
        location: lsp::Location,
        error_label: &str,
    ) {
        let Some(path) = lsp::uri_to_path(&location.uri) else {
            self.status = format!("Cannot open {error_label} URI: {}", location.uri);
            return;
        };
        let source_path = self.file.clone();
        if source_path.as_deref() != Some(path.as_path()) {
            self.open_lsp_location_in_split(path.clone(), location.position, label, error_label);
            return;
        }
        self.store_active_syntax_state();
        let open_result = self.tabs.open_path(path.clone());
        self.load_active_syntax_state();
        match open_result {
            Ok(_) => {
                self.reset_search_for_active_document();
                self.lsp_document_sync_needed = true;
                self.row = (location.position.line as usize).min(self.lines.len() - 1);
                self.col =
                    utf16_column_to_char_index(&self.lines[self.row], location.position.character);
                self.selection_anchor = None;
                self.clamp_cursor();
                self.cursor_follow_pending = true;
                self.editor_focus_pending = true;
                self.focus_initialized = false;
                self.status = format!("{label}: {}", path.display());
            }
            Err(error) => self.status = format!("Could not open {error_label}: {error}"),
        }
    }

    pub(super) fn open_rename(&mut self) {
        if !self.lsp.has_active_document() && self.active_js_providers("rename").is_empty() {
            self.status = "Rename requires an active language server or provider".to_owned();
            return;
        }
        self.rename_position = self.lsp_cursor_position();
        self.rename_path = self.file.clone();
        self.rename_name.clear();
        self.rename_focus_pending = true;
        self.rename_open = true;
        self.lsp.close_completion();
        self.lsp.clear_signature_help();
    }

    pub(super) fn show_rename(&mut self, ctx: &egui::Context) {
        let mut visible = self.rename_open;
        let mut submit = false;
        egui::Window::new("Rename Symbol")
            .open(&mut visible)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.rename_name)
                        .hint_text("New symbol name")
                        .desired_width(320.0),
                );
                add_text_edit_context_menu(&response, ctx, &self.rename_name);
                if self.rename_focus_pending {
                    response.request_focus();
                    self.rename_focus_pending = false;
                }
                submit = ui.button("Rename").clicked()
                    || (response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if submit {
            let name = self.rename_name.trim().to_owned();
            if name.is_empty() {
                self.status = "Enter a new symbol name".to_owned();
            } else if self.rename_path != self.file {
                self.status = "Rename cancelled: active document changed".to_owned();
                visible = false;
            } else {
                self.rename_snapshot = Some(self.document_snapshot());
                if self.request_rename_with_providers(self.rename_position, name) {
                    self.status = "Requesting rename...".to_owned();
                } else {
                    self.rename_snapshot = None;
                    self.status = "Rename requires an active language server or provider".to_owned();
                }
                visible = false;
            }
        }
        self.rename_open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn document_snapshot(&self) -> Vec<(Option<PathBuf>, String)> {
        self.tabs
            .iter()
            .map(|(_, doc)| (doc.file.clone(), doc.lines.join("\n")))
            .collect()
    }

    pub(super) fn build_rename_preview(
        &mut self,
        documents: Vec<lsp::DocumentEdit>,
        snapshot: Vec<(Option<PathBuf>, String)>,
    ) -> Result<RenamePreview, String> {
        let mut files = Vec::new();
        let mut disk_snapshot = Vec::new();
        for document in &documents {
            let path = lsp::uri_to_path(&document.uri)
                .ok_or_else(|| format!("Unsupported rename URI: {}", document.uri))?;
            let path = fs::canonicalize(&path)
                .map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
            let source = match self
                .tabs
                .iter()
                .find(|(_, doc)| doc.file.as_ref() == Some(&path))
            {
                Some((_, doc)) => doc.lines.join("\n"),
                None => {
                    let content = fs::read_to_string(&path)
                        .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
                    let normalized = content.replace("\r\n", "\n");
                    if !disk_snapshot.iter().any(|(existing, _)| *existing == path) {
                        disk_snapshot.push((path.clone(), normalized.clone()));
                    }
                    normalized
                }
            };
            let result = apply_text_edits(&source, &document.edits)
                .map_err(|error| format!("Cannot rename in {}: {error}", path.display()))?;
            let lines = TextDiff::from_lines(&source, &result)
                .iter_all_changes()
                .map(|change| (change.tag(), change.to_string()))
                .collect();
            files.push(RenamePreviewFile { path, lines });
        }
        Ok(RenamePreview {
            documents,
            snapshot,
            disk_snapshot,
            files,
        })
    }

    pub(super) fn show_rename_preview(&mut self, ctx: &egui::Context) {
        let Some(preview) = self.rename_preview.as_ref() else {
            return;
        };
        let stale =
            preview.snapshot != self.document_snapshot() || preview_disk_stale(preview).is_some();
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Rename preview")
            .collapsible(false)
            .resizable(true)
            .default_size([720.0, 420.0])
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Rename preview");
                    apply = ui
                        .add_enabled(!stale, egui::Button::new("Apply rename"))
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                if stale {
                    ui.colored_label(
                        Color32::LIGHT_RED,
                        "Documents changed while the rename was pending. Cancel and try again.",
                    );
                } else {
                    ui.label("Red: removals   Green: additions. Nothing changes until you apply.");
                }
                ui.separator();
                let preview = self.rename_preview.as_ref().expect("preview exists");
                egui::ScrollArea::both()
                    .id_salt("rename-preview")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for file in &preview.files {
                            ui.strong(file.path.display().to_string());
                            let line_height = self.editor_line_height();
                            egui::ScrollArea::vertical()
                                .id_salt(("rename-preview-file", file.path.display().to_string()))
                                .max_height(180.0)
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
                                            ChangeTag::Equal => (" ", self.palette.bg),
                                        };
                                        egui::Frame::NONE.fill(background).show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.set_min_height(line_height);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{marker} {}",
                                                        text.trim_end_matches('\n')
                                                    ))
                                                    .monospace()
                                                    .color(if matches!(tag, ChangeTag::Equal) {
                                                        self.palette.text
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
            let Some(preview) = self.rename_preview.take() else {
                return;
            };
            self.status = match self.apply_preview_edits(preview) {
                Ok(count) => {
                    format!("Renamed symbol in {count} file(s); save tabs to keep changes")
                }
                Err(error) => format!("Rename failed: {error}"),
            };
            self.rename_snapshot = None;
        } else if cancel {
            self.rename_preview = None;
            self.rename_snapshot = None;
            self.status = "Rename cancelled".to_owned();
        }
        if self.rename_preview.is_none() {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn open_document_symbols(&mut self) {
        if !self.request_document_symbols_with_providers() {
            self.status = "Document symbols require an active language server or provider".to_owned();
            return;
        }
        self.symbols_workspace = false;
        self.symbols_query.clear();
        self.symbols_sent_query.clear();
        self.symbols.clear();
        self.symbols_open = true;
        self.symbols_focus_pending = true;
        self.status = "Loading document symbols...".to_owned();
        self.lsp.close_completion();
        self.lsp.clear_signature_help();
    }

    pub(super) fn open_workspace_symbols(&mut self) {
        if !self.request_workspace_symbols_with_providers(String::new()) {
            self.status = "Workspace symbols require an active language server or provider".to_owned();
            return;
        }
        self.symbols_workspace = true;
        self.symbols_query.clear();
        self.symbols_sent_query.clear();
        self.symbols.clear();
        self.symbols_open = true;
        self.symbols_focus_pending = true;
        self.status = "Loading workspace symbols...".to_owned();
        self.lsp.close_completion();
        self.lsp.clear_signature_help();
    }

    pub(super) fn show_symbols(&mut self, ctx: &egui::Context) {
        let mut visible = self.symbols_open;
        let mut selected = None;
        let mut search = false;
        let title = if self.symbols_workspace {
            "Workspace symbols"
        } else {
            "Document symbols"
        };
        egui::Window::new(title)
            .open(&mut visible)
            .default_size([560.0, 380.0])
            .show(ctx, |ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.symbols_query)
                        .hint_text(if self.symbols_workspace {
                            "Filter workspace symbols and press Enter"
                        } else {
                            "Filter document symbols"
                        })
                        .desired_width(if self.symbols_workspace {
                            ui.available_width() - 80.0
                        } else {
                            ui.available_width()
                        }),
                );
                add_text_edit_context_menu(&response, ctx, &self.symbols_query);
                if self.symbols_focus_pending {
                    response.request_focus();
                    self.symbols_focus_pending = false;
                }
                if self.symbols_workspace {
                    ui.horizontal(|ui| {
                        search = ui.button("Search workspace").clicked()
                            || (response.lost_focus()
                                && ui.input(|input| input.key_pressed(Key::Enter)));
                    });
                }
                ui.separator();
                if self.symbols.is_empty() {
                    ui.label("No symbols found.");
                }
                let query = self.symbols_query.to_lowercase();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (index, symbol) in self.symbols.iter().enumerate() {
                        if !self.symbols_workspace
                            && !query.is_empty()
                            && !symbol.name.to_lowercase().contains(&query)
                            && !symbol.container.to_lowercase().contains(&query)
                        {
                            continue;
                        }
                        let mut label = String::new();
                        if self.symbols_workspace {
                            let path = lsp::uri_to_path(&symbol.location.uri)
                                .and_then(|path| {
                                    self.workspace
                                        .root()
                                        .and_then(|root| path.strip_prefix(root).ok().map(Path::to_path_buf))
                                        .or(Some(path))
                                })
                                .map(|path| path.display().to_string())
                                .unwrap_or_else(|| symbol.location.uri.clone());
                            label.push_str(&format!("{}:{}  ", path, symbol.location.position.line + 1));
                        } else {
                            label.push_str(&"  ".repeat(symbol.depth));
                        }
                        label.push_str(&symbol.name);
                        if !symbol.detail.is_empty() {
                            label.push_str(&format!("  {}", symbol.detail));
                        }
                        label.push_str(&format!("  [{}]", symbol.kind));
                        if ui.selectable_label(false, label).clicked() {
                            selected = Some(index);
                        }
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if search && self.symbols_workspace {
            let query = self.symbols_query.trim().to_owned();
            if query != self.symbols_sent_query {
                self.symbols_sent_query = query.clone();
                if self.request_workspace_symbols_with_providers(query) {
                    self.status = "Searching workspace symbols...".to_owned();
                }
            }
        }
        if let Some(index) = selected {
            visible = false;
            if let Some(symbol) = self.symbols.get(index).cloned() {
                self.open_lsp_definition(symbol.location);
            }
        }
        self.symbols_open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn apply_preview_edits(&mut self, preview: RenamePreview) -> Result<usize, String> {
        if let Some(stale) = preview_disk_stale(&preview) {
            return Err(stale);
        }
        self.apply_workspace_edits(preview.documents, Some(preview.snapshot))
    }

    pub(super) fn apply_workspace_edits(
        &mut self,
        documents: Vec<lsp::DocumentEdit>,
        snapshot: Option<Vec<(Option<PathBuf>, String)>>,
    ) -> Result<usize, String> {
        if snapshot.as_ref() != Some(&self.document_snapshot()) {
            return Err("Documents changed before the edit could be applied; try again".to_owned());
        }
        let mut prepared = Vec::new();
        for document in documents {
            if document
                .version
                .is_some_and(|version| !self.lsp.document_version_matches(&document.uri, version))
            {
                return Err(
                    "A document changed since the language server computed the edits".to_owned(),
                );
            }
            let path = lsp::uri_to_path(&document.uri)
                .ok_or_else(|| format!("Unsupported rename URI: {}", document.uri))?;
            let path = std::fs::canonicalize(&path)
                .map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
            if prepared.iter().any(
                |(existing, _, _, _): &(PathBuf, String, Option<usize>, Option<String>)| {
                    *existing == path
                },
            ) {
                return Err(format!("Duplicate rename edits for {}", path.display()));
            }
            let open = self
                .tabs
                .iter()
                .find(|(_, doc)| doc.file.as_ref() == Some(&path));
            let (source, index, original_content) = if let Some((index, doc)) = open {
                (doc.lines.join("\n"), Some(index), None)
            } else {
                let content = std::fs::read_to_string(&path)
                    .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
                (content.replace("\r\n", "\n"), None, Some(content))
            };
            let result = apply_text_edits(&source, &document.edits)
                .map_err(|error| format!("Cannot rename in {}: {error}", path.display()))?;
            prepared.push((path, result, index, original_content));
        }
        let original = self.tabs.active_index();
        let count = prepared.len();
        for (path, result, index, original_content) in prepared {
            if let Some(index) = index {
                self.switch_active_tab(index);
            } else if let Some(content) = original_content {
                self.store_active_syntax_state();
                self.tabs.new_tab();
                self.load_active_syntax_state();
                *self.tabs.active_mut() = Document::new(Some(path), content, String::new());
            }
            self.reset_search_for_active_document();
            self.undo_group_active = false;
            self.record_undo();
            self.lines = result.split('\n').map(str::to_owned).collect();
            self.clamp_cursor();
            self.undo_group_active = false;
            self.changed();
        }
        self.switch_active_tab(original);
        self.reset_search_for_active_document();
        Ok(count)
    }

    pub(super) fn show_references(&mut self, ctx: &egui::Context) {
        let mut visible = self.references_open;
        let mut selected = None;
        egui::Window::new("References")
            .open(&mut visible)
            .default_size([600.0, 320.0])
            .show(ctx, |ui| {
                if self.references.is_empty() {
                    ui.label("No references found.");
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for location in &self.references {
                        let path = lsp::uri_to_path(&location.uri)
                            .map(|path| path.display().to_string())
                            .unwrap_or_else(|| location.uri.clone());
                        if ui
                            .selectable_label(
                                false,
                                format!(
                                    "{}:{}:{}",
                                    path,
                                    location.position.line + 1,
                                    location.position.character + 1
                                ),
                            )
                            .clicked()
                        {
                            selected = Some(location.clone());
                        }
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if let Some(location) = selected {
            visible = false;
            self.open_lsp_definition(location);
        }
        self.references_open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn apply_lsp_completion(&mut self, index: usize) {
        let Some(item) = self.lsp.completions().get(index).cloned() else {
            return;
        };
        let (start, end) = lsp_completion_range(item.edit, &self.lines, self.cursor_position());

        self.record_undo();
        self.replace_lsp_range(start, end, &item.insert_text);
        self.changed();
        self.lsp.close_completion();
        self.mode = Mode::Insert;
        self.undo_group_active = false;
        self.editor_focus_pending = true;
    }

    pub(super) fn replace_lsp_range(
        &mut self,
        start: CursorPosition,
        end: CursorPosition,
        text: &str,
    ) {
        let start_byte = self.byte_index(start.row, start.col);
        let end_byte = self.byte_index(end.row, end.col);
        let prefix = self.lines[start.row][..start_byte].to_owned();
        let suffix = self.lines[end.row][end_byte..].to_owned();
        let normalized_text = text.replace("\r\n", "\n");
        let mut replacement: Vec<String> = normalized_text
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
            .collect();
        replacement[0].insert_str(0, &prefix);
        let last = replacement.len() - 1;
        replacement[last].push_str(&suffix);
        let inserted_lines: Vec<&str> = normalized_text.split('\n').collect();
        self.lines.splice(start.row..=end.row, replacement);
        self.row = start.row + inserted_lines.len() - 1;
        self.col = if inserted_lines.len() == 1 {
            start.col + inserted_lines[0].chars().count()
        } else {
            inserted_lines.last().map_or(0, |line| line.chars().count())
        };
        self.selection_anchor = None;
        self.clamp_cursor();
    }
}
