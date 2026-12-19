use super::*;
use crate::terminal::TerminalOpenRequest;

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
            TerminalOpenRequest::File { path, line, col } => {
                self.open_path(path.clone());
                if self.file.as_deref() == Some(path.as_path()) {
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
        match self.tabs.open_path(path) {
            Ok(_) => {
                self.focus_initialized = false;
                self.reset_search_for_active_document();
                if let Some(path) = self.file.clone() {
                    self.status = format!("Opened {}", path.display());
                    remember_recent(&mut self.recent_files, path);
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
        match self.workspace.open(&path) {
            Ok(()) => {
                self.quick_open_job = None;
                self.find_files_job = None;
                self.replace_files_job = None;
                self.quick_open_files.clear();
                self.find_file_results.clear();
                self.replace_files.preview = None;
                remember_recent(&mut self.recent_workspaces, path.clone());
                self.close_unmodified_tabs_outside(&path);
                self.tabs.hide_active_pristine_untitled();
                self.sync_lsp_document();
                match self.terminal.set_working_directory(&path) {
                    Ok(()) => self.status = format!("Workspace: {}", path.display()),
                    Err(error) => {
                        self.status =
                            format!("Workspace opened, but terminal directory failed: {error}")
                    }
                }
            }
            Err(error) => self.status = format!("Could not open workspace: {error}"),
        }
    }

    fn close_unmodified_tabs_outside(&mut self, root: &Path) {
        let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let stale: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(_, document)| {
                !document.modified
                    && document
                        .file
                        .as_ref()
                        .is_some_and(|file| !file.starts_with(&root))
            })
            .map(|(index, _)| index)
            .collect();
        for index in stale.into_iter().rev() {
            self.tabs.close(index);
        }
        self.focus_initialized = false;
        self.reset_search_for_active_document();
    }

    pub(super) fn new_tab(&mut self) {
        self.tabs.new_tab();
        self.focus_initialized = false;
        self.reset_search_for_active_document();
    }

    pub(super) fn close_active_tab(&mut self) {
        self.close_tab(self.tabs.active_index());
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
        let previous = self.tabs.active_index();
        if choice == CloseChoice::Save {
            self.tabs.switch(index);
            if !self.save_file() {
                self.tabs.switch(previous);
                return false;
            }
            self.tabs.switch(previous);
        }
        self.tabs.close(index);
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
        if self.file.as_ref() == Some(&path) {
            match fs::read_to_string(&path) {
                Ok(disk) if self.disk_content.as_deref() == Some(&disk) => {}
                Ok(_) | Err(_) => {
                    if !confirm_external_overwrite(&path) {
                        self.status = format!("Save cancelled: {} changed on disk", path.display());
                        return false;
                    }
                }
            }
        }
        let content = self.to_text();
        match atomic_replace_file(&path, content.as_bytes()) {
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
                self.modified = false;
                self.syntax_dirty = true;
                self.sync_lsp_document();
                self.status = format!("Saved {}", path.display());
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
            let Some(path) = document.file.as_ref() else {
                continue;
            };
            match fs::read_to_string(path) {
                Ok(disk) if document.disk_content.as_deref() == Some(disk.as_str()) => {}
                Ok(_) => {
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
            match atomic_replace_file(path, content.as_bytes()) {
                Ok(()) => {
                    document.disk_content = Some(content);
                    document.modified = false;
                }
                Err(error) if first_error.is_none() => {
                    first_error = Some(io::Error::new(
                        error.kind(),
                        format!("Autosave failed for {}: {error}", path.display()),
                    ));
                }
                Err(_) => {}
            }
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
            None
        };
        let documents = self
            .tabs
            .iter()
            .map(|(_, document)| SessionDocument {
                path: document.file.clone(),
                scratch: (self.config.autosave && document.modified)
                    .then(|| directory.join(&document.recovery_name)),
                row: document.row,
                col: document.col,
                scroll_row: document.scroll_row,
                scroll_col: document.scroll_col,
            })
            .collect();
        let session = SessionState {
            workspace: self.workspace.root().map(Path::to_path_buf),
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
        };
        let contents = serde_json::to_vec_pretty(&session)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        atomic_replace_file(&directory.join("session.json"), &contents)?;
        autosave_error.map_or(Ok(()), Err)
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
        self.recent_files = session.recent_files;
        self.recent_workspaces = session.recent_workspaces;
        self.ai_chat.messages = session.chat_history;
        if let Some(root) = session.workspace.as_ref()
            && let Err(error) = self.workspace.open(root)
        {
            self.status = format!("Could not restore workspace: {error}");
        }
        let mut restored_indices = Vec::new();
        for saved in session.documents {
            let document = if let Some(path) = saved.path.as_ref() {
                match self.tabs.open_path(path.clone()) {
                    Ok(index) => {
                        restored_indices.push(index);
                        if let Some((_, document)) = self.tabs.iter_mut().find(|(i, _)| *i == index)
                        {
                            if let Some(scratch) = saved.scratch.as_ref() {
                                match fs::read_to_string(scratch) {
                                    Ok(content) => {
                                        let mut recovered = Document::new(
                                            Some(path.clone()),
                                            content,
                                            format!(
                                                "Recovered unsaved draft for {}",
                                                path.display()
                                            ),
                                        );
                                        recovered.disk_content = None;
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
                            document.scroll_col = saved.scroll_col;
                        }
                        continue;
                    }
                    Err(error) => {
                        if let Some(scratch) = saved.scratch.as_ref() {
                            match fs::read_to_string(scratch) {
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
                                    recovered.scroll_col = saved.scroll_col;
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
                match fs::read_to_string(scratch) {
                    Ok(content) => {
                        let mut document =
                            Document::new(None, content, "Restored autosave".to_owned());
                        document.modified = true;
                        document.row = saved.row;
                        document.col = saved.col;
                        document.scroll_row = saved.scroll_row;
                        document.scroll_col = saved.scroll_col;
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
        if let Some(index) = restored_indices.get(session.active_index) {
            self.tabs.switch(*index);
        }
        if let Some(root) = session.workspace.as_ref() {
            self.close_unmodified_tabs_outside(root);
        }
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        if !self.sync_terminal_working_directory() {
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
}
