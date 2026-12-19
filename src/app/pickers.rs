use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

pub(super) struct SearchJob<T> {
    receiver: mpsc::Receiver<Result<T, String>>,
    cancel: Arc<AtomicBool>,
}

impl<T: Send + 'static> SearchJob<T> {
    fn spawn(work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(work(&worker_cancel));
        });
        Self { receiver, cancel }
    }

    #[cfg(test)]
    pub(super) fn pending_for_test() -> Self {
        let (_sender, receiver) = mpsc::channel();
        Self {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn poll(&self) -> Option<Result<T, String>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Search worker stopped unexpectedly".into()))
            }
        }
    }
}

impl<T> Drop for SearchJob<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl EditorApp {
    pub(super) fn poll_search_jobs(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.quick_open_job.as_ref().and_then(SearchJob::poll) {
            self.quick_open_job = None;
            match result {
                Ok(files) => self.quick_open_files = files,
                Err(error) => self.status = format!("Could not list files: {error}"),
            }
        }
        if let Some(result) = self.find_files_job.as_ref().and_then(SearchJob::poll) {
            self.find_files_job = None;
            match result {
                Ok(results) => self.find_file_results = results,
                Err(error) => self.status = format!("Find in files failed: {error}"),
            }
        }
        if let Some(result) = self.replace_files_job.as_ref().and_then(SearchJob::poll) {
            self.replace_files_job = None;
            match result {
                Ok(preview) => self.replace_files.preview = Some(preview),
                Err(error) => self.status = format!("Replace in Files: {error}"),
            }
        }
        if self.quick_open_job.is_some()
            || self.find_files_job.is_some()
            || self.replace_files_job.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    pub(super) fn picker_roots(&self) -> io::Result<Vec<PathBuf>> {
        let roots = self.workspace.roots();
        if roots.is_empty() {
            env::current_dir().map(|path| vec![path])
        } else {
            Ok(roots.to_vec())
        }
    }

    pub(super) fn open_quick_open(&mut self) {
        let roots = match self.picker_roots() {
            Ok(roots) => roots,
            Err(error) => {
                self.status = format!("Could not find a folder to search: {error}");
                return;
            }
        };
        self.quick_open_job = Some(SearchJob::spawn(move |cancel| {
            let mut workspace = Workspace::default();
            workspace
                .restore_roots(&roots)
                .map_err(|error| error.to_string())?;
            workspace
                .files_cancellable(Some(cancel))
                .map_err(|error| error.to_string())
        }));
        self.quick_open_files.clear();
        self.quick_open_query.clear();
        self.quick_open_index = 0;
        self.quick_open_focus_pending = true;
        self.quick_open_open = true;
        self.find_files_open = false;
        self.close_search();
        self.lsp.close_completion();
    }

    pub(super) fn open_find_files(&mut self) {
        self.find_files_query.clear();
        self.find_file_results.clear();
        self.find_files_job = None;
        self.replace_files_job = None;
        self.replace_files.preview = None;
        self.find_files_focus_pending = true;
        self.find_files_open = true;
        self.quick_open_open = false;
        self.close_search();
        self.lsp.close_completion();
    }

    pub(super) fn search_workspace_files(&mut self) {
        let roots = match self.picker_roots() {
            Ok(roots) => roots,
            Err(error) => {
                self.status = format!("Could not find a folder to search: {error}");
                return;
            }
        };
        let query = self.find_files_query.clone();
        self.find_file_results.clear();
        self.find_files_job = Some(SearchJob::spawn(move |cancel| {
            let mut workspace = Workspace::default();
            workspace
                .restore_roots(&roots)
                .map_err(|error| error.to_string())?;
            workspace
                .find_in_files_cancellable(&query, Some(cancel))
                .map_err(|error| error.to_string())
        }));
    }

    pub(super) fn show_quick_open(&mut self, ctx: &egui::Context) {
        let roots = self.workspace.roots().to_vec();
        let mut candidates = self
            .quick_open_files
            .iter()
            .filter_map(|path| {
                let display = workspace_relative_label(&roots, path);
                fuzzy_match_score(&self.quick_open_query, &display)
                    .map(|score| (score, path.clone(), display))
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.2.to_lowercase().cmp(&right.2.to_lowercase()))
        });
        candidates.truncate(100);
        if !candidates.is_empty() {
            self.quick_open_index %= candidates.len();
        } else {
            self.quick_open_index = 0;
        }
        let mut visible = self.quick_open_open;
        let mut selected_path = None;
        egui::Window::new("Quick Open")
            .open(&mut visible)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                if self.quick_open_job.is_some() {
                    ui.label("Scanning files...");
                }
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.quick_open_query)
                        .id(egui::Id::unique("quick-open-input"))
                        .hint_text("Type to fuzzy search files")
                        .desired_width(460.0),
                );
                add_text_edit_context_menu(&response, ctx, &self.quick_open_query);
                if self.quick_open_focus_pending {
                    response.request_focus();
                    self.quick_open_focus_pending = false;
                }
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (index, (_, path, label)) in candidates.iter().enumerate() {
                            if ui
                                .selectable_label(index == self.quick_open_index, label)
                                .clicked()
                            {
                                selected_path = Some(path.clone());
                            }
                        }
                    });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        } else if ctx.input(|input| input.key_pressed(Key::ArrowDown)) && !candidates.is_empty() {
            self.quick_open_index = (self.quick_open_index + 1) % candidates.len();
        } else if ctx.input(|input| input.key_pressed(Key::ArrowUp)) && !candidates.is_empty() {
            self.quick_open_index =
                (self.quick_open_index + candidates.len() - 1) % candidates.len();
        } else if ctx.input(|input| input.key_pressed(Key::Enter)) {
            selected_path = candidates
                .get(self.quick_open_index)
                .map(|(_, path, _)| path.clone());
        }
        if let Some(path) = selected_path {
            self.quick_open_open = false;
            if self.split_picker_pending {
                self.split_picker_pending = false;
                self.open_path(path);
                self.set_split_right_to_active_tab();
            } else {
                self.open_path(path);
            }
        } else {
            self.quick_open_open = visible;
        }
        if !self.quick_open_open {
            self.quick_open_job = None;
            self.split_picker_pending = false;
        }
    }

    pub(super) fn show_find_files(&mut self, ctx: &egui::Context, editor_width: f32) {
        let roots = self.workspace.roots().to_vec();
        let mut visible = self.find_files_open;
        let mut selected_result = None;
        egui::Window::new("Find in Files")
            .open(&mut visible)
            .collapsible(false)
            .resizable(true)
            .default_size([620.0, 420.0])
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.find_files_query)
                            .hint_text("Search workspace (case-insensitive)")
                            .desired_width(420.0),
                    );
                    add_text_edit_context_menu(&response, ctx, &self.find_files_query);
                    if self.find_files_focus_pending {
                        response.request_focus();
                        self.find_files_focus_pending = false;
                    }
                    if response.changed() {
                        self.replace_files.preview = None;
                        self.replace_files_job = None;
                        self.find_files_job = None;
                        self.find_file_results.clear();
                    }
                    let find_pressed = (response.has_focus() || response.lost_focus())
                        && ui.input(|input| input.key_pressed(Key::Enter));
                    if find_pressed || ui.button("Find").clicked() {
                        self.search_workspace_files();
                        response.request_focus();
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Replace");
                    let replace_response =
                        ui.text_edit_singleline(&mut self.replace_files.replacement);
                    add_text_edit_context_menu(
                        &replace_response,
                        ctx,
                        &self.replace_files.replacement,
                    );
                    if replace_response.changed() {
                        self.replace_files.preview = None;
                        self.replace_files_job = None;
                    }
                    if ui.button("Preview replacements").clicked() {
                        self.replace_files.preview = None;
                        if !roots.is_empty() {
                            let preview_roots = roots.clone();
                            let query = self.find_files_query.clone();
                            let replacement = self.replace_files.replacement.clone();
                            let open = self.replacement_open_buffers();
                            self.replace_files_job = Some(SearchJob::spawn(move |cancel| {
                                replace_in_files::build_replace_preview(
                                    preview_roots,
                                    query,
                                    replacement,
                                    open,
                                    Some(cancel),
                                )
                            }));
                        } else {
                            self.status = "Replace in Files: Open a workspace folder first".into();
                        }
                    }
                });
                if self.find_files_job.is_some() || self.replace_files_job.is_some() {
                    ui.label("Searching...");
                }
                if self.replace_files.preview.is_some() {
                    self.show_replace_preview(ui);
                    return;
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for result in &self.find_file_results {
                        let label = format!(
                            "{}:{}  {}",
                            workspace_relative_label(&roots, &result.path),
                            result.line + 1,
                            result.preview
                        );
                        if ui.selectable_label(false, label).clicked() {
                            selected_result = Some(result.clone());
                        }
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if let Some(result) = selected_result {
            self.find_files_open = false;
            self.open_path(result.path);
            self.row = result.line.min(self.lines.len().saturating_sub(1));
            self.col = result.column.min(self.line_len(self.row));
            self.refresh_syntax_cache();
            self.reveal_folded_cursor();
            let wrapped = self.wrapped_lines(editor_width);
            self.scroll_row = self.visual_row_for_cursor(&wrapped);
            self.scroll_col = 0;
        } else {
            self.find_files_open = visible;
        }
        if !self.find_files_open {
            self.find_files_job = None;
            self.replace_files_job = None;
        }
    }
}
