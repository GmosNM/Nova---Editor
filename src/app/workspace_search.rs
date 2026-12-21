use super::*;
use super::workspace_ui::*;
use super::tab_actions::build_search_editor_results;
use crate::workspace::{SearchFileOptions, WorkspaceIndex};

fn format_index_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

impl EditorApp {

    // Index and symbols -----------------------------------------------------

    pub(super) fn index_cache_dir(&self) -> Option<PathBuf> {
        self.config_dir
            .clone()
            .or_else(|| app_data_directory().ok())
    }

    fn index_job_result(
        roots: Vec<PathBuf>,
        data_dir: Option<PathBuf>,
        cancel: &AtomicBool,
        force: bool,
        mut index: WorkspaceIndex,
    ) -> Result<WorkspaceIndex, String> {
        let roots_changed = index.roots() != roots.as_slice();
        let refresh_result = if force {
            index.rebuild(&roots, Some(cancel))
        } else if roots_changed {
            index.rebuild_with_cache(&roots, data_dir.as_deref(), Some(cancel))
        } else {
            index.refresh(Some(cancel))
        };
        refresh_result.map_err(|error| {
            if error.kind() == io::ErrorKind::Interrupted {
                "Index refresh cancelled".to_owned()
            } else {
                error.to_string()
            }
        })?;
        if let Some(directory) = data_dir.as_deref()
            && (force
                || roots_changed
                || !index.cache_status().saved_to_cache
                || index.cache_status().scanned_files > 0
                || index.cache_status().removed_files > 0)
        {
            if let Err(error) = index.save_cache(directory) {
                index.note_cache_error(error.to_string());
            }
        }
        Ok(index)
    }

    pub(super) fn refresh_index_async(&mut self) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            self.status = "Open a workspace folder before refreshing the index".to_owned();
            return;
        }
        if let Some(job) = self.workspace_state.index_job.take() {
            job.cancel();
        }
        let data_dir = self.index_cache_dir();
        let index = std::mem::take(&mut self.workspace_state.index);
        self.workspace_state.index_job = Some(pickers::SearchJob::spawn(move |cancel| {
            Self::index_job_result(roots, data_dir, cancel, false, index)
        }));
        self.status = "Refreshing workspace index...".to_owned();
    }

    pub(super) fn rebuild_index_async(&mut self) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            self.workspace_state.index = WorkspaceIndex::default();
            self.status = "Open a workspace folder before rebuilding the index".to_owned();
            return;
        }
        if let Some(job) = self.workspace_state.index_job.take() {
            job.cancel();
        }
        let data_dir = self.index_cache_dir();
        self.workspace_state.index_job = Some(pickers::SearchJob::spawn(move |cancel| {
            let index = WorkspaceIndex::default();
            Self::index_job_result(roots, data_dir, cancel, true, index)
        }));
        self.status = "Rebuilding workspace symbol index...".to_owned();
    }

    pub(super) fn cancel_index_refresh(&mut self) {
        let had_job = self.workspace_state.index_job.is_some()
            || self.workspace_state.symbol_job.is_some();
        if let Some(job) = self.workspace_state.index_job.take() {
            job.cancel();
        }
        if let Some(job) = self.workspace_state.symbol_job.take() {
            job.cancel();
        }
        if had_job {
            self.status = "Index refresh cancelled".to_owned();
        } else {
            self.status = "No index refresh is running".to_owned();
        }
    }

    pub(super) fn clear_index_cache(&mut self) {
        self.cancel_index_refresh();
        let roots = self.workspace.roots().to_vec();
        let Some(data_dir) = self.index_cache_dir() else {
            self.status = "Could not resolve index cache directory".to_owned();
            return;
        };
        let removed = if roots.is_empty() {
            false
        } else if !self.workspace_state.index.roots().is_empty() {
            match self.workspace_state.index.invalidate_cache(&data_dir) {
                Ok(removed) => removed,
                Err(error) => {
                    self.status = format!("Could not clear index cache: {error}");
                    return;
                }
            }
        } else {
            let path = workspace::workspace_index_cache_path(&data_dir, &roots);
            match fs::remove_file(&path) {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => {
                    self.status = format!("Could not clear index cache: {error}");
                    return;
                }
            }
        };
        self.workspace_state.index = WorkspaceIndex::default();
        self.workspace_state.symbol_results.clear();
        self.status = if removed {
            "Cleared workspace index cache; run Refresh or Rebuild to re-index".to_owned()
        } else {
            "No persisted index cache to clear; in-memory index reset".to_owned()
        };
    }

    pub(super) fn open_index_status(&mut self) {
        self.workspace_state.index_status_open = true;
    }

    pub(super) fn show_index_status(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.index_status_open {
            return;
        }
        let mut visible = true;
        let indexing = self.workspace_state.index_job.is_some();
        let indexing_symbols = self.workspace_state.symbol_job.is_some();
        let palette = self.palette;
        let health = self.workspace_state.index.health();
        let roots = self.workspace.roots().to_vec();
        let mut action: Option<&'static str> = None;
        let mut trust_changes: Vec<(PathBuf, bool)> = Vec::new();
        let mut jump: Option<OutlineItem> = None;
        let diagnostics = self.workspace_state.index.diagnostics(40);
        let active_index_details = self.file.as_ref().map(|path| {
            let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            let metadata = self
                .workspace_state
                .index
                .metadata_for_path(&canonical)
                .cloned();
            let references = self
                .workspace_state
                .index
                .references_for_path(&canonical)
                .len();
            let diagnostics = self
                .workspace_state
                .index
                .diagnostics_for_path(&canonical)
                .to_vec();
            (canonical, metadata, references, diagnostics)
        });
        let reference_query = self.workspace_state.index_reference_query.trim().to_owned();
        let references = if reference_query.is_empty() {
            Vec::new()
        } else {
            self.workspace_state.index.references_for(&reference_query, 50)
        };
        egui::Window::new("Workspace index")
            .open(&mut visible)
            .default_size([640.0, 520.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if indexing || indexing_symbols {
                        ui.spinner();
                        ui.label(
                            RichText::new(if indexing {
                                "Refreshing workspace index on a worker thread..."
                            } else {
                                "Refreshing index during symbol search..."
                            })
                            .strong(),
                        );
                    } else if health.files == 0 {
                        ui.label(RichText::new("Index is empty").color(palette.muted));
                    } else {
                        ui.label(RichText::new("Index is up to date").color(palette.insert).strong());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!indexing && !roots.is_empty(), egui::Button::new("Refresh (incremental)"))
                        .on_hover_text("Load persisted cache, scan only changed files, and save the cache")
                        .clicked()
                    {
                        action = Some("refresh");
                    }
                    if ui
                        .add_enabled(!indexing && !roots.is_empty(), egui::Button::new("Full rebuild"))
                        .on_hover_text("Ignore the disk cache and rescan every workspace file")
                        .clicked()
                    {
                        action = Some("rebuild");
                    }
                    if ui
                        .add_enabled(indexing || indexing_symbols, egui::Button::new("Cancel"))
                        .clicked()
                    {
                        action = Some("cancel");
                    }
                    if ui
                        .add_enabled(!indexing, egui::Button::new("Clear cache"))
                        .on_hover_text("Delete the persisted index cache and reset the in-memory index")
                        .clicked()
                    {
                        action = Some("clear");
                    }
                });
                ui.separator();
                egui::Grid::new("index-health-grid")
                    .num_columns(3)
                    .spacing([18.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Files").color(palette.muted));
                        ui.label(RichText::new(health.files.to_string()).strong());
                        ui.label(
                            RichText::new(format!(
                                "{} skipped · {}",
                                health.skipped_files,
                                format_index_bytes(health.bytes)
                            ))
                            .color(palette.muted),
                        );
                        ui.end_row();
                        ui.label(RichText::new("Symbols").color(palette.muted));
                        ui.label(RichText::new(health.symbols.to_string()).strong());
                        ui.label(
                            RichText::new(format!("{} references", health.references))
                                .color(palette.muted),
                        );
                        ui.end_row();
                        ui.label(RichText::new("Diagnostics").color(palette.muted));
                        ui.label(RichText::new(health.diagnostics.to_string()).strong());
                        ui.label(
                            RichText::new(format!("generation {}", self.workspace_state.index.generation))
                                .color(palette.muted),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                let status = &health.status;
                ui.label(
                    RichText::new(format!(
                        "Cache: {}{} · hits {} · scanned {} · invalidated {} · added {} · removed {} · {} ms",
                        status
                            .cache_path
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_else(|| "not created yet".to_owned()),
                        if status.loaded_from_cache {
                            " (loaded from disk)"
                        } else if status.saved_to_cache {
                            " (saved)"
                        } else {
                            ""
                        },
                        status.cache_hits,
                        status.scanned_files,
                        status.cache_misses,
                        status.added_files,
                        status.removed_files,
                        status.refresh_ms,
                    ))
                    .small()
                    .color(palette.muted),
                );
                if let Some(error) = status.last_error.as_ref() {
                    ui.label(RichText::new(format!("Cache issue: {error}")).small().color(palette.warning));
                }
                ui.separator();
                ui.label(RichText::new("Folders").strong());
                if health.roots.is_empty() {
                    ui.label(RichText::new("No workspace folders are open").color(palette.muted));
                }
                for stats in &health.roots {
                    ui.horizontal_wrapped(|ui| {
                        let trusted = self.root_trusted(&stats.root);
                        let mut checked = trusted;
                        if ui.checkbox(&mut checked, "").on_hover_text("Trust this folder").changed() {
                            trust_changes.push((stats.root.clone(), checked));
                        }
                        ui.label(RichText::new(stats.root.display().to_string()).strong());
                        ui.label(
                            RichText::new(format!(
                                "{} files · {} symbols · {} refs · {} diags{}",
                                stats.files,
                                stats.symbols,
                                stats.references,
                                stats.diagnostics,
                                if stats.skipped_files > 0 {
                                    format!(" · {} skipped", stats.skipped_files)
                                } else {
                                    String::new()
                                }
                            ))
                            .small()
                            .color(palette.muted),
                        );
                        if !trusted {
                            ui.label(RichText::new("restricted").small().color(palette.warning));
                        }
                    });
                }
                ui.separator();
                ui.label(RichText::new("Active file").strong());
                if let Some((path, metadata, references, file_diagnostics)) = active_index_details.as_ref() {
                    ui.label(
                        RichText::new(path.display().to_string())
                            .small()
                            .color(palette.muted),
                    );
                    match metadata {
                        Some(metadata) => {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} lines · {} symbols · {} references · {} diagnostics{}",
                                    metadata.language,
                                    metadata.lines,
                                    metadata.symbols,
                                    references,
                                    file_diagnostics.len(),
                                    metadata
                                        .skipped_reason
                                        .as_ref()
                                        .map(|reason| format!(" · skipped: {reason}"))
                                        .unwrap_or_default()
                                ))
                                .small(),
                            );
                            for diagnostic in file_diagnostics.iter().take(6) {
                                let label = format!(
                                    "[{}] {}:{} {}",
                                    diagnostic.code,
                                    diagnostic.row + 1,
                                    diagnostic.col + 1,
                                    trim_long(diagnostic.message.clone(), 80)
                                );
                                let color = match diagnostic.severity.as_str() {
                                    "error" => palette.error,
                                    "warning" => palette.warning,
                                    _ => palette.muted,
                                };
                                if ui.selectable_label(false, RichText::new(label).color(color)).clicked() {
                                    jump = Some(OutlineItem {
                                        path: diagnostic.path.clone(),
                                        name: diagnostic.code.clone(),
                                        kind: diagnostic.code.clone(),
                                        container: String::new(),
                                        row: diagnostic.row,
                                        col: diagnostic.col,
                                        depth: 0,
                                    });
                                }
                            }
                        }
                        None => {
                            ui.label(
                                RichText::new("Not indexed yet; refresh the index to include this file")
                                    .small()
                                    .color(palette.muted),
                            );
                        }
                    }
                } else {
                    ui.label(RichText::new("No active file").small().color(palette.muted));
                }
                ui.separator();
                ui.label(RichText::new("References lookup").strong());
                ui.add(
                    egui::TextEdit::singleline(&mut self.workspace_state.index_reference_query)
                        .desired_width(260.0)
                        .hint_text("Symbol name to find indexed references"),
                );
                if !reference_query.is_empty() {
                    ui.label(
                        RichText::new(format!("{} reference(s) for {reference_query}", references.len()))
                            .small()
                            .color(palette.muted),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("index-references")
                        .max_height(120.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for reference in &references {
                                let file = reference
                                    .path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                let label = format!(
                                    "{}  {} · {}:{} {}",
                                    reference.kind,
                                    reference.name,
                                    file,
                                    reference.row + 1,
                                    if reference.container.is_empty() {
                                        String::new()
                                    } else {
                                        format!("in {}", reference.container)
                                    }
                                );
                                if ui.selectable_label(false, label).clicked() {
                                    jump = Some(OutlineItem {
                                        path: reference.path.clone(),
                                        name: reference.name.clone(),
                                        kind: reference.kind.clone(),
                                        container: reference.container.clone(),
                                        row: reference.row,
                                        col: reference.col,
                                        depth: 0,
                                    });
                                }
                            }
                        });
                }
                ui.separator();
                ui.label(RichText::new("Index diagnostics").strong());
                if diagnostics.is_empty() {
                    ui.label(RichText::new("No TODO/FIXME markers indexed").small().color(palette.muted));
                }
                egui::ScrollArea::vertical()
                    .id_salt("index-diagnostics")
                    .max_height(140.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for diagnostic in &diagnostics {
                            let color = match diagnostic.severity.as_str() {
                                "error" => palette.error,
                                "warning" => palette.warning,
                                _ => palette.muted,
                            };
                            let file = diagnostic
                                .path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let label = format!(
                                "[{}] {}:{} {} {}",
                                diagnostic.code,
                                file,
                                diagnostic.row + 1,
                                diagnostic.severity,
                                trim_long(diagnostic.message.clone(), 90)
                            );
                            if ui.selectable_label(false, RichText::new(label).color(color)).clicked() {
                                jump = Some(OutlineItem {
                                    path: diagnostic.path.clone(),
                                    name: diagnostic.code.clone(),
                                    kind: diagnostic.code.clone(),
                                    container: String::new(),
                                    row: diagnostic.row,
                                    col: diagnostic.col,
                                    depth: 0,
                                });
                            }
                        }
                    });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.workspace_state.index_status_open = visible;
        for (root, trusted) in trust_changes {
            self.set_root_trusted(&root, trusted);
        }
        match action {
            Some("refresh") => self.refresh_index_async(),
            Some("rebuild") => self.rebuild_index_async(),
            Some("cancel") => self.cancel_index_refresh(),
            Some("clear") => self.clear_index_cache(),
            _ => {}
        }
        if let Some(item) = jump {
            self.jump_to_outline_item(item);
        }
    }

    pub(super) fn poll_index_jobs(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.workspace_state.index_job.as_ref().and_then(pickers::SearchJob::poll) {
            self.workspace_state.index_job = None;
            match result {
                Ok(index) => {
                    let health = index.health();
                    let cache_note = if health.status.loaded_from_cache {
                        " (cache loaded)"
                    } else if health.status.saved_to_cache {
                        " (cache saved)"
                    } else {
                        ""
                    };
                    self.status = format!(
                        "Indexed {} files · {} symbols · {} refs · {} diagnostics in {} ms{cache_note}",
                        health.files,
                        health.symbols,
                        health.references,
                        health.diagnostics,
                        health.status.refresh_ms
                    );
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
        let data_dir = self.index_cache_dir();
        let index = self.workspace_state.index.clone();
        self.workspace_state.symbol_job = Some(pickers::SearchJob::spawn(move |cancel| {
            let mut index = Self::index_job_result(roots.clone(), data_dir, cancel, false, index)?;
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
