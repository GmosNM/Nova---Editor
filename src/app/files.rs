use super::*;
use crate::terminal::TerminalOpenRequest;
use crate::workspace::WorkspaceIndex;
use similar::{ChangeTag, TextDiff};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseChoice {
    Save,
    Discard,
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modified_tab_dialog_shows_choices_and_escape_cancels() {
        let mut editor = EditorApp::new(None, "draft".into(), String::new());
        editor.modified = true;
        editor.close_active_tab();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {
            editor.show_close_tab_dialog(&ctx)
        });
        output.textures_delta.clear();
        let output = ctx.run_ui(egui::RawInput::default(), |_| {
            editor.show_close_tab_dialog(&ctx)
        });
        for label in ["Save", "Discard", "Cancel"] {
            assert!(
                output.shapes.iter().any(|shape| matches!(
                    &shape.shape,
                    egui::Shape::Text(text) if text.galley.job.text == label
                )),
                "missing {label}"
            );
        }
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_| editor.show_close_tab_dialog(&ctx),
        );
        output.textures_delta.clear();
        assert!(editor.close_tab_pending.is_none());
        assert_eq!(editor.to_text(), "draft");
        assert!(editor.modified);
    }

    #[test]
    fn closing_modified_tab_supports_cancel_discard_and_save() {
        let directory = env::temp_dir().join(format!(
            "nova-close-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("file.txt");
        fs::write(&path, "original").unwrap();
        let mut editor = EditorApp::new(None, "first".into(), String::new());
        editor.tabs.open_path(path.clone()).unwrap();
        editor.lines[0] = "changed".into();
        editor.modified = true;
        editor.tabs.switch(0);
        assert!(!editor.close_tab_with_choice(1, CloseChoice::Cancel));
        assert_eq!(editor.tabs.len(), 2);
        assert!(editor.close_tab_with_choice(1, CloseChoice::Save));
        assert_eq!(fs::read_to_string(&path).unwrap(), "changed");
        assert_eq!(editor.tabs.active_index(), 0);
        editor.modified = true;
        assert!(editor.close_tab_with_choice(0, CloseChoice::Discard));
        assert!(!editor.modified);
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn save_as_refuses_a_file_open_in_another_tab() {
        let directory = env::temp_dir().join(format!(
            "nova-save-as-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("file.txt");
        fs::write(&path, "original").unwrap();
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.tabs.open_path(path.clone()).unwrap();
        editor.new_tab();
        editor.lines[0] = "other".into();
        editor.modified = true;
        assert!(!editor.save_to_path(path.clone()));
        assert!(editor.modified);
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        let new_path = directory.join("new.txt");
        assert!(editor.save_to_path(new_path.clone()));
        assert_eq!(fs::read_to_string(&new_path).unwrap(), "other");
        assert!(!editor.modified);
        fs::remove_file(path).unwrap();
        fs::remove_file(new_path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}

impl EditorApp {
    pub(super) fn open_file(&mut self) {
        match choose_file(false, None) {
            Ok(Some(path)) => self.open_path(path),
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn handle_terminal_open_request(&mut self, request: TerminalOpenRequest) {
        match request {
            TerminalOpenRequest::Url(url) => {
                if terminal::open_external_url(&url) {
                    self.status = format!("Opened {url}");
                } else {
                    self.status = format!("Could not open {url}");
                }
            }
            TerminalOpenRequest::ConfirmUrl(url) => {
                self.terminal.request_url_confirmation(url.clone());
                self.status = format!("Confirm opening external link: {url}");
            }
            TerminalOpenRequest::FileRange {
                path,
                start_line,
                start_col,
                end_line,
            } => {
                let target = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                self.open_path(target.clone());
                if self.file.as_deref() == Some(target.as_path()) {
                    self.row = start_line.saturating_sub(1).min(self.lines.len().saturating_sub(1));
                    if let Some(col) = start_col {
                        self.col = col.saturating_sub(1);
                    }
                    let end_row = end_line
                        .saturating_sub(1)
                        .min(self.lines.len().saturating_sub(1));
                    self.selection_anchor = Some(CursorPosition { row: self.row, col: self.col });
                    self.row = end_row;
                    self.col = self.lines.get(end_row).map_or(0, |line| line.chars().count());
                    self.clamp_cursor();
                    self.cursor_follow_pending = true;
                    self.editor_focus_pending = true;
                    self.status = format!(
                        "Opened {}:{start_line}-{end_line}",
                        path.display()
                    );
                }
            }
            TerminalOpenRequest::FileAnchor { path, anchor } => {
                let target = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                self.open_path(target.clone());
                if self.file.as_deref() == Some(target.as_path()) {
                    if let Some(line_index) = self.lines.iter().position(|line| {
                        line.contains(&format!("fn {anchor}"))
                            || line.contains(&format!("def {anchor}"))
                            || line.contains(&format!("class {anchor}"))
                            || line.contains(&format!("struct {anchor}"))
                            || line.contains(&format!("function {anchor}"))
                            || line.contains(&anchor)
                    }) {
                        self.row = line_index;
                        self.col = 0;
                    }
                    self.selection_anchor = None;
                    self.clamp_cursor();
                    self.cursor_follow_pending = true;
                    self.editor_focus_pending = true;
                    self.status = format!("Opened {}#{}", path.display(), anchor);
                }
            }
            TerminalOpenRequest::File { path, line, col } => {
                let target = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                self.open_path(target.clone());
                if self.file.as_deref() == Some(target.as_path()) {
                    if let Some(line) = line {
                        self.row = line.saturating_sub(1).min(self.lines.len() - 1);
                    }
                    if let Some(col) = col {
                        self.col = col.saturating_sub(1);
                    }
                    self.selection_anchor = None;
                    self.clamp_cursor();
                    self.cursor_follow_pending = true;
                    self.editor_focus_pending = true;
                    self.status = match (line, col) {
                        (Some(line), Some(col)) => {
                            format!("Opened {}:{line}:{col}", path.display())
                        }
                        (Some(line), None) => format!("Opened {}:{line}", path.display()),
                        _ => format!("Opened {}", path.display()),
                    };
                }
            }
        }
    }

    pub(super) fn open_path(&mut self, path: PathBuf) {
        self.open_path_inner(path, false);
    }

    pub(super) fn process_forwarded_launches(&mut self) {
        for request in crate::platform::instance::take_pending() {
            if request.targets.is_empty() {
                self.status = "Nova is already running".to_owned();
            }
            for target in request.targets {
                self.open_launch_target(target);
            }
        }
    }

    pub(super) fn open_launch_target(&mut self, target: crate::platform::cli::OpenTarget) {
        match target {
            crate::platform::cli::OpenTarget::Path(path) => {
                if path.is_dir() || workspace::is_workspace_file(&path) {
                    self.open_workspace_path(path);
                } else {
                    self.open_path(path);
                }
            }
            crate::platform::cli::OpenTarget::Goto { path, line, column } => {
                self.handle_terminal_open_request(TerminalOpenRequest::File {
                    path,
                    line: Some(line),
                    col: Some(column),
                });
            }
        }
    }

    pub(super) fn open_path_with_preview(&mut self, path: PathBuf, preview: bool) {
        self.open_path_inner(path, preview);
    }

    fn open_path_inner(&mut self, path: PathBuf, preview: bool) {
        self.store_active_syntax_state();
        let open_result = self.tabs.open_path_with_preview(path, preview);
        self.load_active_syntax_state();
        match open_result {
            Ok(_) => {
                self.adopt_active_tab_in_split();
                self.focus_initialized = false;
                self.reset_search_for_active_document();
                self.lsp_document_sync_needed = true;
                self.apply_effective_config();
                if let Some(path) = self.file.clone() {
                    self.status = format!("Opened {}", path.display());
                    if !preview {
                        remember_recent(&mut self.recent_files, path.clone());
                        crate::platform::shell::add_to_recent_docs(&path);
                    }
                    if self.workspace.root().is_none() {
                        self.sync_terminal_working_directory();
                    }
                }
            }
            Err(error) => self.status = format!("Open failed: {error}"),
        }
    }

    pub(super) fn open_workspace(&mut self) {
        if self.open_folder_path.trim().is_empty() {
            self.open_folder_path = self
                .recent_workspaces
                .first()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
        }
        self.open_folder_open = true;
        self.open_folder_focus = true;
    }

    pub(super) fn browse_workspace(&mut self) {
        match workspace::pick_folder() {
            Ok(Some(path)) => self.open_workspace_path(path),
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn open_workspace_path(&mut self, path: PathBuf) {
        if workspace::is_workspace_file(&path) {
            self.open_workspace_file(path);
            return;
        }
        match self.workspace.open(&path) {
            Ok(()) => {
                self.workspace_state.workspace_file = None;
                self.workspace_state.workspace_file_settings = settings::WorkspaceSettings::default();
                self.workspace_state.workspace_name.clear();
                self.on_workspace_roots_changed();
                let root = self.workspace.root().map(Path::to_path_buf).unwrap_or(path);
                remember_recent(&mut self.recent_workspaces, root.clone());
                self.workspace_state.sync_workspace_tab(self.workspace.roots());
                self.on_extensions_changed();
                if !self.workspace_trusted() {
                    self.workspace_state.trust_prompt_root = Some(root.clone());
                    self.workspace_state.trust_prompt_open = true;
                }
                self.tabs.hide_active_pristine_untitled();
                match self.terminal.set_working_directory(&root) {
                    Ok(()) => self.status = format!("Workspace: {}", root.display()),
                    Err(error) => {
                        self.status =
                            format!("Workspace opened, but terminal directory failed: {error}")
                    }
                }
            }
            Err(error) => self.status = format!("Could not open workspace: {error}"),
        }
    }

    pub(super) fn add_workspace_folder(&mut self) {
        match workspace::pick_folder() {
            Ok(Some(path)) => self.add_workspace_folder_path(path),
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn add_workspace_folder_path(&mut self, path: PathBuf) {
        let was_empty = self.workspace.root().is_none();
        match self.workspace.add_root(&path) {
            Ok(true) => {
                remember_recent(&mut self.recent_workspaces, path.clone());
                if was_empty {
                    let roots = self.workspace.roots().to_vec();
                    self.reload_workspace_settings();
                    self.close_unmodified_tabs_outside(&roots);
                    let primary = self.workspace.root().map(Path::to_path_buf);
                    if let Some(primary) = primary {
                        let _ = self.terminal.set_working_directory(&primary);
                    }
                }
                self.quick_open_job = None;
                self.find_files_job = None;
                self.replace_files_job = None;
                self.workspace_state.index = WorkspaceIndex::default();
                self.workspace_state.index_job = None;
                self.workspace_state.symbol_job = None;
                self.workspace_state.symbol_results.clear();
                self.quick_open_files.clear();
                self.find_file_results.clear();
                self.replace_files.preview = None;
                if !was_empty {
                    self.lsp_document_sync_needed = true;
                    self.reload_workspace_settings();
                }
                self.sync_workspace_tabs_from_roots();
                self.status = format!("Added workspace folder: {}", path.display());
            }
            Ok(false) => self.status = format!("Folder is already in the workspace: {}", path.display()),
            Err(error) => self.status = format!("Could not add workspace folder: {error}"),
        }
    }

    pub(super) fn remove_workspace_folder(&mut self, path: &Path) {
        let previous_primary = self.workspace.root().map(Path::to_path_buf);
        if !self.workspace.remove_root(path) {
            self.status = format!("Folder is not in the workspace: {}", path.display());
            return;
        }
        self.refresh_explorer();
        self.quick_open_job = None;
        self.find_files_job = None;
        self.replace_files_job = None;
        self.workspace_state.index = WorkspaceIndex::default();
        self.workspace_state.index_job = None;
        self.workspace_state.symbol_job = None;
        self.workspace_state.symbol_results.clear();
        self.quick_open_files.clear();
        self.find_file_results.clear();
        self.replace_files.preview = None;
        let roots = self.workspace.roots().to_vec();
        if self.workspace.root().is_none() {
            self.workspace_state.root_workspace_settings.clear();
            self.workspace_settings = settings::WorkspaceSettings::default();
            self.apply_effective_config();
        } else {
            self.reload_workspace_settings();
            if self.workspace.root() != previous_primary.as_deref()
                && let Some(primary) = self.workspace.root()
            {
                let _ = self.terminal.set_working_directory(primary);
            }
        }
        if !roots.is_empty() {
            self.close_unmodified_tabs_outside(&roots);
            self.sync_workspace_tabs_from_roots();
        } else {
            self.lsp_document_sync_needed = true;
        }
        self.status = format!("Removed workspace folder: {}", path.display());
    }

    pub(super) fn on_workspace_roots_changed(&mut self) {
        self.quick_open_job = None;
        self.find_files_job = None;
        self.replace_files_job = None;
        self.workspace_state.index = WorkspaceIndex::default();
        self.workspace_state.index_job = None;
        self.workspace_state.symbol_job = None;
        self.workspace_state.symbol_results.clear();
        self.quick_open_files.clear();
        self.find_file_results.clear();
        self.replace_files.preview = None;
        self.reload_workspace_settings();
        let roots = self.workspace.roots().to_vec();
        self.close_unmodified_tabs_outside(&roots);
    }

    fn close_unmodified_tabs_outside(&mut self, roots: &[PathBuf]) {
        let roots: Vec<PathBuf> = roots
            .iter()
            .map(|root| fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()))
            .collect();
        let stale: Vec<(usize, String)> = self
            .tabs
            .iter()
            .filter(|(_, document)| {
                !document.modified
                    && document.file.as_ref().is_some_and(|file| {
                        !roots.iter().any(|root| file.starts_with(root))
                    })
            })
            .map(|(index, document)| (index, document.recovery_name.clone()))
            .collect();
        let mut closed_any = false;
        for (index, id) in stale.into_iter().rev() {
            self.store_active_syntax_state();
            self.tabs.close(index);
            self.tab_syntax.remove(&id);
            self.load_active_syntax_state();
            closed_any = true;
        }
        if closed_any {
            self.repair_split_after_tab_close();
            self.lsp_document_sync_needed = true;
        }
        self.focus_initialized = false;
        self.reset_search_for_active_document();
    }

    pub(super) fn new_tab(&mut self) {
        self.store_active_syntax_state();
        self.tabs.new_tab();
        self.load_active_syntax_state();
        self.adopt_active_tab_in_split();
        self.lsp_document_sync_needed = true;
        self.focus_initialized = false;
        self.reset_search_for_active_document();
    }

    pub(super) fn close_active_tab(&mut self) {
        self.close_tab(self.tabs.active_index());
    }

    pub(super) fn close_active_tab_discarding(&mut self) {
        self.close_tab_with_choice(self.tabs.active_index(), CloseChoice::Discard);
    }

    pub(super) fn close_tab(&mut self, index: usize) {
        let Some((_, document)) = self.tabs.iter().find(|(i, _)| *i == index) else {
            return;
        };
        if document.modified {
            self.close_tab_pending = Some(document.recovery_name.clone());
        } else {
            self.close_tab_with_choice(index, CloseChoice::Discard);
        }
    }

    pub(super) fn show_close_tab_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.close_tab_pending.clone() else {
            return;
        };
        let Some((index, title)) = self
            .tabs
            .iter()
            .find(|(_, document)| document.recovery_name == id)
            .map(|(index, document)| (index, document.title()))
        else {
            self.close_tab_pending = None;
            return;
        };
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("close-modified-tab")).show(ctx, |ui| {
            ui.heading("Unsaved changes");
            ui.label(format!("Save changes to {title} before closing?"));
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(CloseChoice::Save);
                }
                if ui.button("Discard").clicked() {
                    choice = Some(CloseChoice::Discard);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(CloseChoice::Cancel);
                }
            });
        });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            choice = Some(CloseChoice::Cancel);
        }
        if let Some(choice) = choice {
            self.close_tab_pending = None;
            self.close_tab_with_choice(index, choice);
        }
    }

    fn close_tab_with_choice(&mut self, index: usize, choice: CloseChoice) -> bool {
        if choice == CloseChoice::Cancel || index >= self.tabs.len() {
            return false;
        }
        let previous_active = self.tabs.active_index();
        let closing_id = self
            .tabs
            .iter()
            .find(|(candidate, _)| *candidate == index)
            .map(|(_, document)| document.recovery_name.clone());
        if choice == CloseChoice::Save {
            self.switch_active_tab(index);
            if !self.save_file() {
                self.switch_active_tab(previous_active);
                return false;
            }
            self.switch_active_tab(previous_active);
        }
        let still_modified = self
            .tabs
            .iter()
            .find(|(candidate, _)| *candidate == index)
            .is_some_and(|(_, document)| document.modified);
        self.capture_closed_tab(index, still_modified && choice != CloseChoice::Save);
        self.store_active_syntax_state();
        self.tabs.close(index);
        if let Some(id) = closing_id {
            self.tab_syntax.remove(&id);
        }
        self.load_active_syntax_state();
        self.repair_split_after_tab_close();
        self.lsp_document_sync_needed = true;
        self.status = "Closed tab".to_owned();
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        true
    }

    pub(super) fn save_file(&mut self) -> bool {
        let path = match self.file.clone() {
            Some(path) => path,
            None => match choose_file(true, None) {
                Ok(Some(path)) => path,
                Ok(None) => return false,
                Err(error) => {
                    self.status = error;
                    return false;
                }
            },
        };
        self.save_to_path(path)
    }

    pub(super) fn save_as(&mut self) -> bool {
        match choose_file(true, self.file.as_ref()) {
            Ok(Some(path)) => self.save_to_path(path),
            Ok(None) => false,
            Err(error) => {
                self.status = error;
                false
            }
        }
    }

    fn save_to_path(&mut self, path: PathBuf) -> bool {
        self.save_to_path_with_format(path, true)
    }

    pub(super) fn save_to_path_with_format(&mut self, path: PathBuf, allow_format: bool) -> bool {
        if allow_format {
            self.format_on_save_pending = None;
        }
        let path = if path.exists() {
            match fs::canonicalize(&path) {
                Ok(path) => path,
                Err(error) => {
                    self.status = format!("Save failed: {error}");
                    return false;
                }
            }
        } else {
            path
        };
        if self.tabs.iter().any(|(index, document)| {
            index != self.tabs.active_index() && document.file.as_ref() == Some(&path)
        }) {
            self.status = "Save failed: that file is already open in another tab".to_owned();
            return false;
        }
        let mut previous_disk_text = None;
        let existed_on_disk = path.exists();
        if existed_on_disk {
            if fs::metadata(&path).is_ok_and(|metadata| metadata.permissions().readonly()) {
                self.status = format!("Save failed: {} is read-only", path.display());
                return false;
            }
            if let Ok(bytes) = fs::read(&path) {
                previous_disk_text = Some(tabs::decode_bytes(&bytes).0);
            }
        }
        if existed_on_disk && self.file.as_ref() == Some(&path) {
            match fs::read(&path) {
                Ok(bytes) => {
                    let disk = tabs::decode_bytes(&bytes).0;
                    if self.disk_content.as_deref() != Some(disk.as_str())
                        && !confirm_external_overwrite(&path)
                    {
                        self.status = format!("Save cancelled: {} changed on disk", path.display());
                        return false;
                    }
                }
                Err(_) => {
                    if !confirm_external_overwrite(&path) {
                        self.status = format!("Save cancelled: {} changed on disk", path.display());
                        return false;
                    }
                }
            }
        }
        let content = self.to_text();
        let encoded = self.encoded_bytes();
        if self.config.backup_history
            && let Some(previous) = previous_disk_text.as_deref()
            && previous != content
        {
            self.write_backup(&path, previous);
        }
        match atomic_replace_file(&path, &encoded) {
            Ok(()) => {
                let path = match fs::canonicalize(&path) {
                    Ok(path) => path,
                    Err(error) => {
                        self.status = format!("File saved but could not resolve its path: {error}");
                        return false;
                    }
                };
                self.file = Some(path.clone());
                self.disk_content = Some(content);
                self.mixed_line_endings = false;
                self.refresh_disk_stamp();
                self.modified = false;
                self.syntax_dirty = true;
                if self.lsp.has_active_document() {
                    self.sync_lsp_document();
                } else {
                    self.lsp_document_sync_needed = true;
                }
                self.diagnostics_dirty = false;
                self.diagnostics_ready = None;
                self.lsp.save_document();
                let lossy = self.encoding == TextEncoding::Latin1 && tabs::latin1_is_lossy(&self.to_text());
                self.status = if lossy {
                    format!(
                        "Saved {} ({}, unsupported characters written as ?)",
                        path.display(),
                        self.encoding.label()
                    )
                } else {
                    format!("Saved {} ({})", path.display(), self.encoding.label())
                };
                if allow_format
                    && self.config.format_on_save_for_path(Some(&path))
                    && self.file.as_ref() == Some(&path)
                {
                    match self.formatter_route() {
                        FormatterRoute::Disabled => {}
                        FormatterRoute::Extension(only) => {
                            let source = self.lines.join("\n");
                            match self.apply_extension_format(&source, only.as_deref()) {
                                Ok(Some((extension_id, formatted))) if formatted != source => {
                                    if self.replace_active_document_text(&formatted) {
                                        let formatted_saved =
                                            self.save_to_path_with_format(path.clone(), false);
                                        if formatted_saved {
                                            self.status = format!(
                                                "Saved and formatted {} ({extension_id})",
                                                path.display()
                                            );
                                        }
                                    }
                                }
                                Ok(Some((extension_id, _))) => {
                                    self.status = format!(
                                        "Saved {} (already formatted by {extension_id})",
                                        path.display()
                                    );
                                }
                                Ok(None) => {}
                                Err(error) => {
                                    self.status = format!(
                                        "Saved {} (format failed: {error})",
                                        path.display()
                                    );
                                }
                            }
                        }
                        FormatterRoute::Lsp => {
                            let js_format = !self.active_js_providers("formatting").is_empty();
                            if self.lsp.has_active_document() || js_format {
                                self.action_snapshot = Some(self.document_snapshot());
                                let tab_size = self.active_tab_size().clamp(1, 16) as u32;
                                if self.request_format_with_providers(tab_size) {
                                    self.format_on_save_pending = Some(path.clone());
                                    self.lsp_tools.format_purpose = lsp_state::FormatPurpose::Save;
                                    self.status = format!("Saved {} (formatting...)", path.display());
                                } else {
                                    self.action_snapshot = None;
                                }
                            }
                        }
                    }
                }
                if self
                    .ai_workspace
                    .root
                    .as_ref()
                    .is_some_and(|root| path.starts_with(root))
                {
                    self.ai_workspace.index.dirty = true;
                }
                self.workspace_state.index.invalidate_path(&path);
                self.workspace_state.index.refresh_symbols_for(&path);
                self.request_git_refresh();
                true
            }
            Err(error) => {
                self.status = format!("Save failed: {error}");
                false
            }
        }
    }

    pub(super) fn autosave_all(&mut self) -> io::Result<Option<io::Error>> {
        let Some(directory) = self.config_dir.clone() else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "application data directory is unavailable",
            ));
        };
        let mut first_error = None;
        let active_path = self.file.clone();
        let mut saved_active = false;
        let mut wrote_recovery = false;
        for (_, document) in self.tabs.iter_mut() {
            if !document.modified {
                continue;
            }
            let content = document.to_text();
            let scratch = directory.join(&document.recovery_name);
            atomic_replace_file(&scratch, content.as_bytes()).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "Could not save recovery draft {}: {error}",
                        scratch.display()
                    ),
                )
            })?;
            let Some(path) = document.file.clone() else {
                wrote_recovery = true;
                continue;
            };
            if fs::metadata(&path)
                .is_ok_and(|metadata| metadata.permissions().readonly())
            {
                wrote_recovery = true;
                if first_error.is_none() {
                    first_error = Some(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "Autosave skipped: {} is read-only; recovery draft saved",
                            path.display()
                        ),
                    ));
                }
                continue;
            }
            match fs::read(&path) {
                Ok(bytes)
                    if document.disk_content.as_deref()
                        == Some(tabs::decode_bytes(&bytes).0.as_str()) => {}
                Ok(_) => {
                    wrote_recovery = true;
                    if first_error.is_none() {
                        first_error = Some(io::Error::new(
                            io::ErrorKind::Other,
                            format!(
                                "Autosave skipped: {} changed on disk; recovery draft saved",
                                path.display()
                            ),
                        ));
                    }
                    continue;
                }
                Err(error) => {
                    wrote_recovery = true;
                    if first_error.is_none() {
                        first_error = Some(io::Error::new(
                            error.kind(),
                            format!(
                                "Autosave skipped for {}: {error}; recovery draft saved",
                                path.display()
                            ),
                        ));
                    }
                    continue;
                }
            }
            let encoded = tabs::encode_text(&content, document.encoding);
            if document.mixed_line_endings {
                document.mixed_line_endings = false;
            }
            match atomic_replace_file(&path, &encoded) {
                Ok(()) => {
                    document.disk_content = Some(content);
                    document.refresh_disk_stamp();
                    document.modified = false;
                    if active_path.as_deref() == Some(path.as_path()) {
                        saved_active = true;
                    }
                }
                Err(error) if first_error.is_none() => {
                    wrote_recovery = true;
                    first_error = Some(io::Error::new(
                        error.kind(),
                        format!("Autosave failed for {}: {error}", path.display()),
                    ));
                }
                Err(_) => {}
            }
        }
        if saved_active && self.lsp.has_active_document() {
            self.diagnostics_dirty = false;
            self.diagnostics_ready = None;
            self.lsp.save_document();
        }
        if wrote_recovery || saved_active {
            self.write_crash_marker(&directory);
        }
        self.last_autosave = Instant::now();
        Ok(first_error)
    }

    pub(super) fn persist_session(&mut self) -> io::Result<()> {
        let Some(directory) = self.config_dir.clone() else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "application data directory is unavailable",
            ));
        };
        let autosave_error = if self.config.autosave {
            self.autosave_all()?
        } else {
            self.write_recovery_journal(&directory)?;
            None
        };
        let documents = self
            .tabs
            .iter()
            .map(|(_, document)| SessionDocument {
                path: document.file.clone(),
                scratch: document
                    .modified
                    .then(|| directory.join(&document.recovery_name)),
                row: document.row,
                col: document.col,
                scroll_row: document.scroll_row,
                scroll_col: document.scroll_col,
                pinned: document.pinned,
                preview: document.preview,
                group: document.group,
            })
            .collect();
        let tab_ids: Vec<String> = self
            .tabs
            .iter()
            .map(|(_, document)| document.recovery_name.clone())
            .collect();
        let session = SessionState {
            workspace: self.workspace.root().map(Path::to_path_buf),
            workspaces: self.workspace.roots().to_vec(),
            active_index: self.tabs.active_index(),
            documents,
            recent_files: self.recent_files.clone(),
            recent_workspaces: self.recent_workspaces.clone(),
            chat_history: self
                .ai_chat
                .messages
                .iter()
                .filter(|message| message.role != settings::AiChatRole::Output)
                .cloned()
                .collect(),
            split: self.split.as_ref().map(|split| settings::SessionSplit {
                left_document: tab_ids.iter().position(|id| id == &split.left),
                right_document: tab_ids.iter().position(|id| id == &split.right),
                active_left: split.active_left,
                vertical: split.vertical,
                minimized: Some(split.minimized_left || split.minimized_right),
                maximized: Some(split.maximized_left || split.maximized_right),
                minimized_left: Some(split.minimized_left),
                minimized_right: Some(split.minimized_right),
                maximized_left: Some(split.maximized_left),
                maximized_right: Some(split.maximized_right),
            }),
            terminal_open: self.terminal.open,
            terminal_cwd: self.terminal.working_directory(),
            terminal_shell: Some(self.config.terminal.shell),
            terminal_height: self.terminal.panel_height(),
            terminal_split: self.terminal.split_enabled(),
            terminal_split_ratio: Some(self.terminal.split_ratio()),
            terminal_active_tab: self.terminal.active_tab_index(),
            terminal_tabs: self.terminal.tab_states(),
            workspace_file: self.workspace_state.workspace_file.clone(),
            workspace_tabs: self.workspace_state.workspace_tabs.clone(),
            active_workspace_tab: self.workspace_state.active_workspace_tab,
            pinned_workspaces: self.workspace_state.pinned_workspaces.clone(),
            trusted_workspaces: self.workspace_state.trusted_workspaces.clone(),
            bookmarks: self.bookmarks_to_session(),
            search_queries: self.workspace_state.search_editor.queries.clone(),
        };
        let contents = serde_json::to_vec_pretty(&session)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        atomic_replace_file(&directory.join("session.json"), &contents)?;
        if self.tabs.iter().any(|(_, document)| document.modified) {
            self.write_crash_marker(&directory);
        }
        autosave_error.map_or(Ok(()), Err)
    }

    pub(super) fn restore_trusted_workspaces(&mut self) {
        let Some(directory) = self.config_dir.clone() else {
            return;
        };
        let Ok(contents) = fs::read(directory.join("session.json")) else {
            return;
        };
        let Ok(session) = serde_json::from_slice::<SessionState>(&contents) else {
            return;
        };
        self.workspace_state.trusted_workspaces = session.trusted_workspaces;
    }

    pub(super) fn restore_session(&mut self) {
        let Some(directory) = self.config_dir.clone() else {
            return;
        };
        let path = directory.join("session.json");
        let contents = match fs::read(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                self.status = format!("Could not restore session: {error}");
                return;
            }
        };
        let session: SessionState = match serde_json::from_slice(&contents) {
            Ok(session) => session,
            Err(error) => {
                self.status = format!("Could not parse saved session: {error}");
                return;
            }
        };
        let saved_split = session.split.clone();
        let saved_terminal_open = session.terminal_open;
        let saved_terminal_cwd = session.terminal_cwd.clone();
        let saved_terminal_shell = session.terminal_shell;
        let saved_terminal_height = session.terminal_height;
        let saved_terminal_tabs = session.terminal_tabs.clone();
        let saved_terminal_active_tab = session.terminal_active_tab;
        let saved_terminal_split = session.terminal_split;
        let saved_terminal_split_ratio = session.terminal_split_ratio;
        let saved_active_index = session.active_index;
        let saved_workspace_file = session.workspace_file.clone();
        let saved_workspace_tabs = session.workspace_tabs.clone();
        let saved_active_workspace_tab = session.active_workspace_tab;
        let saved_bookmarks = session.bookmarks.clone();
        let saved_search_queries = session.search_queries.clone();
        self.workspace_state.trusted_workspaces = session.trusted_workspaces.clone();
        self.workspace_state.pinned_workspaces = session.pinned_workspaces.clone();
        self.workspace_state.workspace_tabs = saved_workspace_tabs.clone();
        self.workspace_state.active_workspace_tab = saved_active_workspace_tab;
        self.workspace_state.search_editor.queries = saved_search_queries;
        self.recent_files = session.recent_files;
        self.recent_workspaces = session.recent_workspaces;
        self.ai_chat.messages = session.chat_history;
        if !session.workspaces.is_empty() {
            if let Err(error) = self.workspace.restore_roots(&session.workspaces) {
                self.status = format!("Could not restore workspace folders: {error}");
            }
        } else if let Some(root) = session.workspace.as_ref()
            && let Err(error) = self.workspace.open(root)
        {
            self.status = format!("Could not restore workspace: {error}");
        }
        if let Some(workspace_file) = saved_workspace_file {
            self.workspace_state.workspace_file = Some(workspace_file.clone());
            if let Ok(loaded) = workspace::load_workspace_file(&workspace_file) {
                self.workspace_state.workspace_file_settings = loaded.settings;
                self.workspace_state.workspace_name = loaded.name;
                if self.workspace.root().is_none() {
                    let _ = self.workspace.restore_roots(&loaded.roots);
                }
            }
        }
        if self.workspace.root().is_some() {
            self.reload_workspace_settings();
            let roots = self.workspace.roots().to_vec();
            self.workspace_state.sync_workspace_tab(&roots);
        }
        if self.workspace_state.active_workspace_tab >= self.workspace_state.workspace_tabs.len() {
            self.workspace_state.active_workspace_tab = self.workspace_state.workspace_tabs.len().saturating_sub(1);
        }
        self.load_bookmarks_from_session(saved_bookmarks);
        let mut restored_indices = Vec::new();
        for saved in session.documents {
            let document = if let Some(path) = saved.path.as_ref() {
                match self.tabs.open_path(path.clone()) {
                    Ok(index) => {
                        restored_indices.push(index);
                        if let Some((_, document)) = self.tabs.iter_mut().find(|(i, _)| *i == index)
                        {
                            if let Some(scratch) = saved.scratch.as_ref() {
                                match fs::read(scratch).map(|bytes| tabs::decode_bytes(&bytes).0) {
                                    Ok(content) => {
                                        let mut recovered = Document::new(
                                            Some(path.clone()),
                                            content,
                                            format!(
                                                "Recovered unsaved draft for {}",
                                                path.display()
                                            ),
                                        );
                                        recovered.encoding = document.encoding;
                                        recovered.line_ending = document.line_ending;
                                        recovered.mixed_line_endings = document.mixed_line_endings;
                                        recovered.disk_content = None;
                                        recovered.disk_stamp = None;
                                        recovered.read_only = document.read_only;
                                        recovered.modified = true;
                                        *document = recovered;
                                    }
                                    Err(error) => {
                                        document.status = format!(
                                            "Could not recover draft {}: {error}",
                                            scratch.display()
                                        )
                                    }
                                }
                            }
                            document.row = saved.row;
                            document.col = saved.col;
                            document.scroll_row = saved.scroll_row;
                            document.display_scroll_row = saved.scroll_row as f32;
                            document.scroll_col = saved.scroll_col;
                            document.pinned = saved.pinned;
                            document.preview = saved.preview && !saved.pinned;
                            document.group = saved.group;
                        }
                        continue;
                    }
                    Err(error) => {
                        if let Some(scratch) = saved.scratch.as_ref() {
                            match fs::read(scratch).map(|bytes| tabs::decode_bytes(&bytes).0) {
                                Ok(content) => {
                                    let mut recovered = Document::new(
                                        Some(path.clone()),
                                        content,
                                        format!("Recovered draft; original unavailable: {error}"),
                                    );
                                    recovered.disk_content = None;
                                    recovered.modified = true;
                                    recovered.row = saved.row;
                                    recovered.col = saved.col;
                                    recovered.scroll_row = saved.scroll_row;
                                    recovered.display_scroll_row = saved.scroll_row as f32;
                                    recovered.scroll_col = saved.scroll_col;
                                    recovered.pinned = saved.pinned;
                                    recovered.preview = saved.preview && !saved.pinned;
                                    recovered.group = saved.group;
                                    recovered
                                }
                                Err(draft_error) => {
                                    self.status = format!(
                                        "Could not restore {}: {error}; draft: {draft_error}",
                                        path.display()
                                    );
                                    continue;
                                }
                            }
                        } else {
                            self.status = format!("Could not restore {}: {error}", path.display());
                            continue;
                        }
                    }
                }
            } else if let Some(scratch) = saved.scratch.as_ref() {
                match fs::read(scratch).map(|bytes| tabs::decode_bytes(&bytes).0) {
                    Ok(content) => {
                        let mut document =
                            Document::new(None, content, "Restored autosave".to_owned());
                        document.modified = true;
                        document.row = saved.row;
                        document.col = saved.col;
                        document.scroll_row = saved.scroll_row;
                        document.display_scroll_row = saved.scroll_row as f32;
                        document.scroll_col = saved.scroll_col;
                        document.pinned = saved.pinned;
                        document.preview = saved.preview && !saved.pinned;
                        document.group = saved.group;
                        document
                    }
                    Err(error) => {
                        self.status =
                            format!("Could not restore autosave {}: {error}", scratch.display());
                        continue;
                    }
                }
            } else {
                Document::new(None, String::new(), "Restored empty buffer".to_owned())
            };
            if self.tabs.len() == 1
                && self.tabs.active().file.is_none()
                && !self.tabs.active().modified
                && self.tabs.active().lines == [String::new()]
            {
                *self.tabs.active_mut() = document;
                restored_indices.push(0);
            } else {
                let index = self.tabs.new_tab();
                *self.tabs.active_mut() = document;
                restored_indices.push(index);
            }
        }
        for (_, document) in self.tabs.iter_mut() {
            clamp_document_cursor(document);
        }
        if let Some(index) = restored_indices.get(saved_active_index) {
            self.tabs.switch(*index);
        }
        if let Some(split) = saved_split {
            let resolve = |saved: Option<usize>, tabs: &TabManager, restored: &[usize]| -> Option<String> {
                let tab_index = *restored.get(saved?)?;
                tabs.iter()
                    .find(|(index, _)| *index == tab_index)
                    .map(|(_, document)| document.recovery_name.clone())
            };
            let left = resolve(split.left_document, &self.tabs, &restored_indices);
            let right = resolve(split.right_document, &self.tabs, &restored_indices);
            if let (Some(left), Some(right)) = (left, right)
                && left != right
            {
                let active_id = self.tabs.active().recovery_name.clone();
                let active_left = if active_id == right {
                    false
                } else if active_id == left {
                    true
                } else {
                    split.active_left
                };
                self.split = Some(split::SplitState {
                    left: left.clone(),
                    right: right.clone(),
                    active_left,
                    vertical: split.vertical,
                    minimized_left: split.minimized_left.unwrap_or(false),
                    minimized_right: split.minimized_right.unwrap_or(false),
                    maximized_left: split
                        .maximized_left
                        .unwrap_or_else(|| split.maximized.unwrap_or(false)),
                    maximized_right: split.maximized_right.unwrap_or(false),
                });
                if active_id != left && active_id != right {
                    let target = if active_left { left } else { right };
                    let target_index = self
                        .tabs
                        .iter()
                        .find(|(_, document)| document.recovery_name == target)
                        .map(|(index, _)| index);
                    if let Some(index) = target_index {
                        self.tabs.switch(index);
                        self.load_active_syntax_state();
                    }
                }
            }
        }
        if let Some(shell) = saved_terminal_shell {
            self.base_config.terminal.shell = shell;
            self.config.terminal.shell = shell;
            self.terminal.set_shell_config(self.config.terminal.clone());
        }
        if let Some(height) = saved_terminal_height {
            self.terminal.set_panel_height(height);
        }
        let restored_terminal_tabs = self.terminal.restore_session(
            &saved_terminal_tabs,
            saved_terminal_active_tab,
            saved_terminal_split,
            saved_terminal_split_ratio,
        );
        let mut synced_terminal_directory = true;
        if restored_terminal_tabs {
            // Sessions restored their own working directories.
        } else if let Some(cwd) = saved_terminal_cwd.as_deref().filter(|cwd| cwd.is_dir()) {
            let _ = self.terminal.set_working_directory(cwd);
        } else {
            synced_terminal_directory = self.sync_terminal_working_directory();
        }
        if saved_terminal_open && !self.terminal.open {
            self.toggle_terminal();
        }
        if self.workspace.root().is_some() {
            let roots = self.workspace.roots().to_vec();
            self.close_unmodified_tabs_outside(&roots);
        }
        self.focus_initialized = false;
        if self.workspace.root().is_none() {
            self.reset_search_for_active_document();
        }
        if !synced_terminal_directory {
            return;
        }
        if self.tabs.iter().any(|(_, document)| document.modified) {
            self.status = "Recovered unsaved drafts; review and save them".to_owned();
        }
    }

    pub(super) fn sync_terminal_working_directory(&mut self) -> bool {
        let directory = self
            .workspace
            .root()
            .map(Path::to_path_buf)
            .or_else(|| {
                self.file
                    .as_ref()
                    .and_then(|path| path.parent().map(Path::to_path_buf))
            });
        let Some(directory) = directory else {
            return true;
        };
        match self.terminal.set_working_directory(&directory) {
            Ok(()) => true,
            Err(error) => {
                self.status = format!("Terminal directory failed: {error}");
                false
            }
        }
    }

    pub(super) fn autosave_if_due(&mut self) {
        if !self.config.autosave
            || self.last_autosave.elapsed()
                < Duration::from_secs(self.config.autosave_interval_secs.max(1))
        {
            return;
        }
        if let Err(error) = self.persist_session() {
            self.status = format!("{error}");
        }
    }

    fn backup_directory(&self, path: &Path) -> Option<PathBuf> {
        let directory = self.config_dir.as_ref()?;
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let key = canonical.to_string_lossy().to_ascii_lowercase();
        let mut hash = 0xcbf29ce484222325u64;
        for byte in key.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        Some(directory.join("backups").join(format!("{hash:016x}")))
    }

    fn write_backup(&self, path: &Path, content: &str) {
        let Some(directory) = self.backup_directory(path) else {
            return;
        };
        if fs::create_dir_all(&directory).is_err() {
            return;
        }
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let id = NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed);
        let file = directory.join(format!("{millis:013}-{id:010}.bak"));
        if fs::write(&file, content.as_bytes()).is_err() {
            return;
        }
        let limit = self.config.backup_limit.max(1);
        let mut entries: Vec<PathBuf> = fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|entry| entry.extension().and_then(|ext| ext.to_str()) == Some("bak"))
            .collect();
        entries.sort();
        while entries.len() > limit {
            if let Some(oldest) = entries.first().cloned() {
                let _ = fs::remove_file(oldest);
                entries.remove(0);
            }
        }
    }

    pub(super) fn list_history_entries(&self, path: &Path) -> Vec<HistoryEntry> {
        let Some(directory) = self.backup_directory(path) else {
            return Vec::new();
        };
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => return Vec::new(),
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|entry| entry.extension().and_then(|ext| ext.to_str()) == Some("bak"))
            .collect();
        files.sort();
        files.reverse();
        files
            .into_iter()
            .filter_map(|file| {
                let content = fs::read_to_string(&file).ok()?;
                let name = file
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let label = format!("{name}  ({} bytes)", content.len());
                Some(HistoryEntry {
                    path: file,
                    label,
                    content,
                })
            })
            .collect()
    }

    pub(super) fn open_local_history(&mut self) {
        let Some(path) = self.file.clone() else {
            self.status = "Save the file first to create local history backups".to_owned();
            return;
        };
        self.history_entries = self.list_history_entries(&path);
        self.history_selected = 0;
        self.history_open = true;
        self.status = format!(
            "{} backup(s) for {}",
            self.history_entries.len(),
            path.display()
        );
    }

    pub(super) fn restore_history_entry(&mut self, index: usize) {
        let Some(entry) = self.history_entries.get(index).cloned() else {
            return;
        };
        self.record_undo();
        let (line_ending, mixed) = tabs::detect_line_ending(&entry.content);
        self.lines = split_document_text(&entry.content);
        self.line_ending = line_ending;
        self.mixed_line_endings = mixed;
        self.selection_anchor = None;
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.undo_group_active = false;
        self.clamp_cursor();
        self.modified = true;
        self.changed();
        self.history_open = false;
        self.status = format!(
            "Restored version {} from local history",
            entry
                .label
                .split_whitespace()
                .next()
                .unwrap_or("backup")
        );
    }

    pub(super) fn show_local_history(&mut self, ctx: &egui::Context) {
        if !self.history_open {
            return;
        }
        let entries = self.history_entries.clone();
        let mut visible = self.history_open;
        let mut restore = None;
        let mut close = false;
        let current = self.to_text();
        egui::Window::new("Local history")
            .open(&mut visible)
            .default_size([760.0, 460.0])
            .collapsible(false)
            .show(ctx, |ui| {
                if entries.is_empty() {
                    ui.label("No backups recorded yet for this file. Backups are created when a file is saved over an older version.");
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                    return;
                }
                ui.horizontal(|ui| {
                    if ui.button("Restore selected version").clicked() {
                        restore = Some(self.history_selected);
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(220.0);
                        ui.set_max_width(240.0);
                        egui::ScrollArea::vertical()
                            .id_salt("history-list")
                            .max_height(380.0)
                            .show(ui, |ui| {
                                for (index, entry) in entries.iter().enumerate() {
                                    if ui
                                        .selectable_label(
                                            self.history_selected == index,
                                            entry.label.clone(),
                                        )
                                        .on_hover_text(entry.path.display().to_string())
                                        .clicked()
                                    {
                                        self.history_selected = index;
                                    }
                                }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        if let Some(entry) = entries.get(self.history_selected) {
                            ui.label(
                                RichText::new("Diff: current editor vs selected backup")
                                    .strong(),
                            );
                            egui::ScrollArea::both()
                                .id_salt("history-diff")
                                .max_height(380.0)
                                .show(ui, |ui| {
                                    for (tag, line) in history_diff_lines(&entry.content, &current) {
                                        let (prefix, color) = match tag {
                                            ChangeTag::Delete => ("-", Color32::from_rgb(230, 110, 110)),
                                            ChangeTag::Insert => ("+", Color32::from_rgb(120, 205, 135)),
                                            ChangeTag::Equal => (" ", self.palette.muted),
                                        };
                                        ui.label(
                                            RichText::new(format!("{prefix}{line}"))
                                                .monospace()
                                                .color(color),
                                        );
                                    }
                                });
                        }
                    });
                });
            });
        if close {
            visible = false;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.history_open = visible;
        if let Some(index) = restore {
            self.restore_history_entry(index);
        }
    }

    fn write_recovery_journal(&self, directory: &Path) -> io::Result<()> {
        let mut wrote_any = false;
        for (_, document) in self.tabs.iter() {
            if !document.modified {
                continue;
            }
            wrote_any = true;
            let content = document.to_text();
            let scratch = directory.join(&document.recovery_name);
            atomic_replace_file(&scratch, content.as_bytes()).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "Could not save recovery draft {}: {error}",
                        scratch.display()
                    ),
                )
            })?;
        }
        if wrote_any {
            self.write_crash_marker(directory);
        }
        Ok(())
    }

    fn write_crash_marker(&self, directory: &Path) {
        let marker = format!(
            "pid={}\nmodified={}\n",
            std::process::id(),
            self.tabs
                .iter()
                .filter(|(_, document)| document.modified)
                .count()
        );
        let _ = atomic_replace_file(&directory.join("session.lock"), marker.as_bytes());
    }

    pub(super) fn clear_crash_marker(&self) {
        if let Some(directory) = self.config_dir.as_ref() {
            let _ = fs::remove_file(directory.join("session.lock"));
        }
    }

    pub(super) fn detect_crash_recovery(&mut self) {
        let Some(directory) = self.config_dir.as_ref() else {
            return;
        };
        if directory.join("session.lock").is_file() {
            self.recovery_prompt_open = true;
            self.status = "Recovered unsaved drafts after an interrupted session".to_owned();
        }
    }

    pub(super) fn show_recovery_prompt(&mut self, ctx: &egui::Context) {
        if !self.recovery_prompt_open {
            return;
        }
        let modified: Vec<String> = self
            .tabs
            .iter()
            .filter(|(_, document)| document.modified)
            .map(|(_, document)| document.title())
            .collect();
        let mut keep = false;
        let mut discard = false;
        egui::Modal::new(egui::Id::unique("crash-recovery-prompt")).show(ctx, |ui| {
            ui.heading("Recovered session");
            ui.label("Nova found a crash recovery journal from a previous session.");
            if modified.is_empty() {
                ui.label("No unsaved drafts remain; the session was restored cleanly.");
            } else {
                ui.label("Unsaved drafts restored:");
                for title in &modified {
                    ui.label(format!("• {title}"));
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Keep recovered drafts").clicked() {
                    keep = true;
                }
                if !modified.is_empty() && ui.button("Discard recovered drafts").clicked() {
                    discard = true;
                }
            });
        });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            keep = true;
        }
        if keep || discard {
            self.resolve_recovery_prompt(discard);
        }
    }

    pub(super) fn resolve_recovery_prompt(&mut self, discard: bool) {
        if discard {
            for (_, document) in self.tabs.iter_mut() {
                if !document.modified {
                    continue;
                }
                if let Some(path) = document.file.clone() {
                    if let Ok(bytes) = fs::read(&path) {
                        let (content, encoding) = tabs::decode_bytes(&bytes);
                        apply_disk_text(document, &content, encoding);
                    } else {
                        document.lines = vec![String::new()];
                        document.modified = false;
                        document.disk_content = None;
                    }
                } else {
                    document.lines = vec![String::new()];
                    document.modified = false;
                    document.row = 0;
                    document.col = 0;
                    document.selection_anchor = None;
                }
                clamp_document_cursor(document);
            }
            self.syntax_dirty = true;
            self.invalidate_wrapped_lines_cache();
            self.status = "Discarded recovered drafts".to_owned();
        }
        self.recovery_prompt_open = false;
        self.clear_crash_marker();
    }

    pub(super) fn reload_active_from_disk(&mut self) {
        let Some(path) = self.file.clone() else {
            self.status = "Reload from disk requires a saved file".to_owned();
            return;
        };
        match fs::read(&path) {
            Ok(bytes) => {
                let (text, encoding) = tabs::decode_bytes(&bytes);
                let document = self.tabs.active_mut();
                let modified = document.modified;
                apply_disk_text(document, &text, encoding);
                self.syntax_dirty = true;
                self.syntax_spans.clear();
                self.function_folds.clear();
                self.invalidate_wrapped_lines_cache();
                self.lsp_document_sync_needed = true;
                self.status = if modified {
                    format!(
                        "Reloaded {} from disk (discarded unsaved edits)",
                        path.display()
                    )
                } else {
                    format!("Reloaded {} from disk", path.display())
                };
            }
            Err(error) => {
                self.tabs.active_mut().externally_deleted = true;
                self.status = format!("Could not reload {}: {error}", path.display());
            }
        }
    }

    pub(super) fn poll_external_changes(&mut self) {
        if !self.config.watch_external_files {
            return;
        }
        if self.last_disk_poll.elapsed() < EXTERNAL_DISK_POLL_INTERVAL {
            return;
        }
        self.last_disk_poll = Instant::now();
        let candidates: Vec<(String, PathBuf, Option<tabs::DiskStamp>, bool)> = self
            .tabs
            .iter()
            .filter_map(|(_, document)| {
                Some((
                    document.recovery_name.clone(),
                    document.file.clone()?,
                    document.disk_stamp.clone(),
                    document.modified,
                ))
            })
            .collect();
        let auto_reload = self.config.auto_reload_external;
        let mut pending_prompt: Option<ExternalChange> = None;
        let mut last_status = None;
        for (id, path, old_stamp, modified) in candidates {
            let current = tabs::DiskStamp::of_path(&path);
            if current == old_stamp {
                continue;
            }
            match current {
                None => {
                    if let Some((_, document)) = self
                        .tabs
                        .iter_mut()
                        .find(|(_, document)| document.recovery_name == id)
                    {
                        document.disk_stamp = None;
                        document.externally_deleted = true;
                        document.read_only = false;
                    }
                    last_status = Some(format!("{} was deleted on disk", path.display()));
                    if pending_prompt.is_none() {
                        pending_prompt = Some(ExternalChange {
                            doc_id: id,
                            path,
                            disk_text: None,
                            encoding: TextEncoding::Utf8,
                        });
                    }
                }
                Some(stamp) => {
                    let bytes = match fs::read(&path) {
                        Ok(bytes) => bytes,
                        Err(_) => continue,
                    };
                    let (text, encoding) = tabs::decode_bytes(&bytes);
                    let Some((_, document)) = self
                        .tabs
                        .iter_mut()
                        .find(|(_, document)| document.recovery_name == id)
                    else {
                        continue;
                    };
                    let changed = document.disk_content.as_deref() != Some(text.as_str());
                    document.disk_stamp = Some(stamp.clone());
                    document.read_only = stamp.readonly;
                    document.externally_deleted = false;
                    if !changed {
                        continue;
                    }
                    if !modified && auto_reload {
                        apply_disk_text(document, &text, encoding);
                        last_status = Some(format!("Reloaded {} from disk", path.display()));
                        continue;
                    }
                    if pending_prompt.is_none() {
                        pending_prompt = Some(ExternalChange {
                            doc_id: id,
                            path,
                            disk_text: Some(text),
                            encoding,
                        });
                    }
                }
            }
        }
        if let Some(prompt) = pending_prompt {
            if self.external_prompt.is_none() {
                self.external_prompt = Some(prompt);
                self.syntax_dirty = true;
                self.invalidate_wrapped_lines_cache();
            }
        } else if let Some(status) = last_status {
            self.status = status;
        }
    }

    pub(super) fn show_external_change_dialog(&mut self, ctx: &egui::Context) {
        let Some(change) = self.external_prompt.clone() else {
            return;
        };
        let mut reload = false;
        let mut keep = false;
        egui::Modal::new(egui::Id::unique("external-change-prompt")).show(ctx, |ui| {
            ui.heading("File changed on disk");
            match &change.disk_text {
                Some(_) => {
                    ui.label(format!(
                        "{} was modified by another program.",
                        change.path.display()
                    ));
                    ui.label("Reload the disk version or keep your editor buffer.");
                }
                None => {
                    ui.label(format!("{} was deleted on disk.", change.path.display()));
                    ui.label(
                        "You can keep the buffer open and save it again to recreate the file.",
                    );
                }
            }
            ui.horizontal(|ui| {
                if change.disk_text.is_some() && ui.button("Reload from disk").clicked() {
                    reload = true;
                }
                if ui.button("Keep editor version").clicked() {
                    keep = true;
                }
            });
        });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            keep = true;
        }
        if reload || keep {
            self.resolve_external_change(reload);
        }
    }

    pub(super) fn resolve_external_change(&mut self, reload: bool) {
        let Some(change) = self.external_prompt.clone() else {
            return;
        };
        if reload {
            let mut reloaded = false;
            if let Some(disk_text) = change.disk_text.as_deref()
                && let Some((_, document)) = self
                    .tabs
                    .iter_mut()
                    .find(|(_, document)| document.recovery_name == change.doc_id)
            {
                apply_disk_text(document, disk_text, change.encoding);
                reloaded = true;
            }
            if reloaded {
                self.syntax_dirty = true;
                self.invalidate_wrapped_lines_cache();
                self.status = format!("Reloaded {} from disk", change.path.display());
            }
        }
        self.external_prompt = None;
    }

    pub(super) fn handle_dropped_paths(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if path.is_dir() || workspace::is_workspace_file(&path) {
                self.open_workspace_path(path);
            } else {
                self.open_path(path);
            }
        }
    }

    pub(super) fn save_pasted_image_bytes(&mut self, dib: &[u8]) -> bool {
        let Some(bmp) = bmp_from_dib(dib) else {
            self.status = "Clipboard image format is not supported".to_owned();
            return false;
        };
        let base_dir = self
            .file
            .as_ref()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .or_else(|| self.workspace.root().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let id = NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed);
        let file_name = format!("pasted-image-{millis}-{id}.bmp");
        let path = base_dir.join(&file_name);
        if let Err(error) = fs::write(&path, bmp) {
            self.status = format!("Could not save pasted image: {error}");
            return false;
        }
        let insert = if self.is_markdown() {
            format!("![]({file_name})")
        } else {
            file_name
        };
        self.insert_text(&insert);
        self.status = format!("Saved pasted image to {}", path.display());
        true
    }

    pub(super) fn paste_image_from_clipboard(&mut self) {
        match clipboard_dib() {
            Some(dib) => {
                self.save_pasted_image_bytes(&dib);
            }
            None => {
                self.status = "Clipboard does not contain an image".to_owned();
            }
        }
    }

    pub(super) fn import_settings_from_path(&mut self, path: &Path) -> bool {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.status = format!("Could not read settings file: {error}");
                return false;
            }
        };
        let mut config: EditorConfig = match serde_json::from_slice(&bytes) {
            Ok(config) => config,
            Err(error) => {
                self.status = format!("Invalid settings JSON: {error}");
                return false;
            }
        };
        config.migrate();
        if let Some(error) = super::dialogs::validate_settings_draft(
            &config,
            &settings::WorkspaceSettings::default(),
        ) {
            self.status = format!("Invalid settings: {error}");
            return false;
        }
        if let Some(directory) = self.config_dir.as_deref()
            && let Err(error) = save_editor_config(directory, &config)
        {
            self.status = format!("Could not save settings: {error}");
            return false;
        }
        self.base_config = config.clone();
        self.settings_draft = config;
        self.apply_effective_config();
        self.status = format!("Imported settings from {}", path.display());
        true
    }

    pub(super) fn export_settings_to_path(&mut self, path: &Path) -> bool {
        let contents = match serde_json::to_vec_pretty(&self.base_config) {
            Ok(contents) => contents,
            Err(error) => {
                self.status = format!("Could not serialize settings: {error}");
                return false;
            }
        };
        match fs::write(path, contents) {
            Ok(()) => {
                self.status = format!("Exported settings to {}", path.display());
                true
            }
            Err(error) => {
                self.status = format!("Could not export settings: {error}");
                false
            }
        }
    }

    pub(super) fn open_settings_import(&mut self) -> bool {
        match choose_file(false, None) {
            Ok(Some(path)) => self.import_settings_from_path(&path),
            Ok(None) => false,
            Err(error) => {
                self.status = error;
                false
            }
        }
    }

    pub(super) fn import_theme_draft_from_path(&mut self, path: &Path) -> bool {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.status = format!("Could not read theme file: {error}");
                return false;
            }
        };
        let value: serde_json::Value = match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(error) => {
                self.status = format!("Invalid theme JSON: {error}");
                return false;
            }
        };
        if !value.is_object() {
            self.status = "Theme file must be a JSON object".to_owned();
            return false;
        }
        if value.get("theme").is_none()
            && value.get("theme_extension").is_none()
            && value.get("theme_overrides").is_none()
        {
            match serde_json::from_value::<settings::ThemeOverrides>(value) {
                Ok(overrides) => {
                    self.settings_draft.theme_overrides = overrides;
                    self.status = format!(
                        "Imported theme colors {} (preview; Save settings to keep it)",
                        path.display()
                    );
                    return true;
                }
                Err(error) => {
                    self.status = format!("Invalid theme JSON: {error}");
                    return false;
                }
            }
        }
        let theme = value
            .get("theme")
            .cloned()
            .filter(|value| !value.is_null())
            .map(serde_json::from_value::<ThemeChoice>);
        let theme_extension = value
            .get("theme_extension")
            .and_then(|value| value.as_str())
            .map(str::to_owned);
        let theme_overrides = value
            .get("theme_overrides")
            .cloned()
            .filter(|value| !value.is_null())
            .map(serde_json::from_value::<settings::ThemeOverrides>);
        let theme = match theme {
            Some(Ok(theme)) => Some(theme),
            Some(Err(error)) => {
                self.status = format!("Invalid theme choice: {error}");
                return false;
            }
            None => None,
        };
        let theme_overrides = match theme_overrides {
            Some(Ok(overrides)) => Some(overrides),
            Some(Err(error)) => {
                self.status = format!("Invalid theme color overrides: {error}");
                return false;
            }
            None => None,
        };
        if let Some(theme) = theme {
            self.settings_draft.theme = theme;
        }
        if let Some(theme_extension) = theme_extension {
            self.settings_draft.ui.theme_extension = theme_extension;
        }
        if let Some(theme_overrides) = theme_overrides {
            self.settings_draft.theme_overrides = theme_overrides;
        }
        self.status = format!(
            "Imported theme {} (preview; Save settings to keep it)",
            path.display()
        );
        true
    }

    pub(super) fn export_theme_draft_to_path(&mut self, path: &Path) -> bool {
        let value = serde_json::json!({
            "format": "nova-theme/v1",
            "theme": self.settings_draft.theme,
            "theme_extension": self.settings_draft.ui.theme_extension,
            "theme_overrides": self.settings_draft.theme_overrides,
        });
        let contents = match serde_json::to_vec_pretty(&value) {
            Ok(contents) => contents,
            Err(error) => {
                self.status = format!("Could not serialize theme: {error}");
                return false;
            }
        };
        match fs::write(path, contents) {
            Ok(()) => {
                self.status = format!("Exported theme to {}", path.display());
                true
            }
            Err(error) => {
                self.status = format!("Could not export theme: {error}");
                false
            }
        }
    }

    pub(super) fn import_theme_draft(&mut self) {
        match choose_file(false, None) {
            Ok(Some(path)) => {
                self.import_theme_draft_from_path(&path);
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn export_theme_draft(&mut self) {
        let default = self
            .config_dir
            .as_ref()
            .map(|directory| directory.join("nova-theme.json"));
        match choose_file(true, default.as_ref()) {
            Ok(Some(path)) => {
                self.export_theme_draft_to_path(&path);
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn import_icon_draft_from_path(&mut self, path: &Path) -> bool {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.status = format!("Could not read icon theme file: {error}");
                return false;
            }
        };
        let value: serde_json::Value = match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(error) => {
                self.status = format!("Invalid icon theme JSON: {error}");
                return false;
            }
        };
        if !value.is_object() {
            self.status = "Icon theme file must be a JSON object".to_owned();
            return false;
        }
        let icon_theme = value
            .get("icon_theme")
            .or_else(|| value.get("iconTheme"))
            .or_else(|| value.pointer("/ui/icon_theme"));
        let icon_style = value
            .get("icon_style")
            .or_else(|| value.get("iconStyle"))
            .or_else(|| value.pointer("/ui/icon_style"));
        let custom_icons = value.get("custom_icons").or_else(|| value.get("customIcons"));
        if icon_theme.is_none() && icon_style.is_none() && custom_icons.is_none() {
            self.status =
                "Icon theme file must include icon_theme, icon_style or custom_icons".to_owned();
            return false;
        }
        let icon_theme = match icon_theme {
            Some(serde_json::Value::String(text)) => Some(text.trim().to_owned()),
            Some(serde_json::Value::Null) | None => None,
            Some(_) => {
                self.status = "Invalid icon theme JSON: icon_theme must be a string".to_owned();
                return false;
            }
        };
        let icon_style = match icon_style {
            Some(value) if !value.is_null() => match serde_json::from_value::<settings::IconStyle>(value.clone()) {
                Ok(style) => Some(style),
                Err(error) => {
                    self.status = format!("Invalid icon style: {error}");
                    return false;
                }
            },
            _ => None,
        };
        let custom_icons = match custom_icons {
            Some(serde_json::Value::String(text)) => Some(text.clone()),
            Some(serde_json::Value::Null) | None => None,
            Some(_) => {
                self.status = "Invalid icon theme JSON: custom_icons must be a string".to_owned();
                return false;
            }
        };
        if let Some(icon_theme) = icon_theme {
            self.settings_draft.ui.icon_theme = icon_theme;
        }
        if let Some(icon_style) = icon_style {
            self.settings_draft.ui.icon_style = icon_style;
        }
        if let Some(custom_icons) = custom_icons {
            self.settings_draft.custom_icons = custom_icons;
        }
        self.status = format!(
            "Imported icon theme {} (preview; Save settings to keep it)",
            path.display()
        );
        true
    }

    pub(super) fn export_icon_draft_to_path(&mut self, path: &Path) -> bool {
        let value = serde_json::json!({
            "format": "nova-icons/v1",
            "icon_theme": self.settings_draft.ui.icon_theme,
            "icon_style": self.settings_draft.ui.icon_style,
            "custom_icons": self.settings_draft.custom_icons,
        });
        let contents = match serde_json::to_vec_pretty(&value) {
            Ok(contents) => contents,
            Err(error) => {
                self.status = format!("Could not serialize icon theme: {error}");
                return false;
            }
        };
        match fs::write(path, contents) {
            Ok(()) => {
                self.status = format!("Exported icon theme to {}", path.display());
                true
            }
            Err(error) => {
                self.status = format!("Could not export icon theme: {error}");
                false
            }
        }
    }

    pub(super) fn import_icon_draft(&mut self) {
        match choose_file(false, None) {
            Ok(Some(path)) => {
                self.import_icon_draft_from_path(&path);
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn export_icon_draft(&mut self) {
        let default = self
            .config_dir
            .as_ref()
            .map(|directory| directory.join("nova-icons.json"));
        match choose_file(true, default.as_ref()) {
            Ok(Some(path)) => {
                self.export_icon_draft_to_path(&path);
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn export_settings(&mut self) {
        let default = self
            .config_dir
            .as_ref()
            .map(|directory| directory.join("nova-settings.json"));
        match choose_file(true, default.as_ref()) {
            Ok(Some(path)) => {
                self.export_settings_to_path(&path);
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }
}

pub(super) fn history_diff_lines<'a>(backup: &'a str, current: &'a str) -> Vec<(ChangeTag, &'a str)> {
    TextDiff::from_lines(backup, current)
        .iter_all_changes()
        .map(|change| (change.tag(), change.value()))
        .collect()
}

fn split_document_text(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' => lines.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    lines.push(current);
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn apply_disk_text(document: &mut Document, text: &str, encoding: TextEncoding) {
    let (line_ending, mixed) = tabs::detect_line_ending(text);
    document.lines = split_document_text(text);
    document.line_ending = line_ending;
    document.mixed_line_endings = mixed;
    document.encoding = encoding;
    document.disk_content = Some(text.to_owned());
    document.modified = false;
    document.externally_deleted = false;
    document.selection_anchor = None;
    document.extra_cursors.clear();
    document.extra_selections.clear();
    document.box_selection = None;
    document.undo.clear();
    document.redo.clear();
    document.history_bytes = 0;
    document.undo_group_active = false;
    document.refresh_disk_stamp();
    clamp_document_cursor(document);
}

pub(super) fn bmp_from_dib(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?) as usize;
    if header_size < 40 || dib.len() < header_size {
        return None;
    }
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?) as usize;
    let palette_entries = if clr_used > 0 {
        clr_used
    } else if bit_count <= 8 {
        1usize << bit_count.max(1)
    } else {
        0
    };
    let extra_masks = if header_size == 40 {
        match compression {
            3 => 12,
            6 => 16,
            _ => 0,
        }
    } else {
        0
    };
    let offset = 14usize
        .checked_add(header_size)?
        .checked_add(palette_entries.checked_mul(4)?)?
        .checked_add(extra_masks)?;
    let file_size = 14u32.checked_add(u32::try_from(dib.len()).ok()?)?;
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&[0u8; 4]);
    bmp.extend_from_slice(&u32::try_from(offset).ok()?.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

#[cfg(windows)]
fn clipboard_dib() -> Option<Vec<u8>> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_DIB: u32 = 8;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_DIB);
        let result = if handle.is_null() {
            None
        } else {
            let pointer = GlobalLock(handle) as *const u8;
            if pointer.is_null() {
                None
            } else {
                let size = GlobalSize(handle);
                let bytes = if size == 0 {
                    None
                } else {
                    Some(std::slice::from_raw_parts(pointer, size).to_vec())
                };
                GlobalUnlock(handle);
                bytes
            }
        };
        CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
fn clipboard_dib() -> Option<Vec<u8>> {
    None
}
