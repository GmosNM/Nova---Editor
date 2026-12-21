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
    pub(super) fn spawn(work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                work(&worker_cancel)
            })) {
                Ok(result) => result,
                Err(_) => {
                    crate::platform::logging::error(
                        "worker",
                        "background search worker panicked and was isolated",
                    );
                    Err("Background worker failed unexpectedly".into())
                }
            };
            let _ = sender.send(result);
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

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub(super) fn poll(&self) -> Option<Result<T, String>> {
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
        let raw = self.quick_open_query.clone();
        let trimmed = raw.trim_start().to_owned();
        let (mode, rest) = match trimmed.chars().next() {
            Some(':') => (':', trimmed[1..].to_owned()),
            Some('@') => ('@', trimmed[1..].to_owned()),
            Some('#') => ('#', trimmed[1..].to_owned()),
            _ => ('f', trimmed.clone()),
        };
        if mode == '@' {
            self.ensure_outline_lsp_symbols();
            self.refresh_outline_items();
        }
        if mode == '#' && !rest.trim().is_empty() {
            let wanted = rest.trim().to_owned();
            if self.workspace_state.quick_open_symbol_query != wanted {
                self.workspace_state.quick_open_symbol_query = wanted.clone();
                self.search_workspace_symbols_async(wanted);
            }
        }

        #[derive(Clone)]
        enum QuickTarget {
            File(PathBuf),
            Location(PathBuf, usize, usize),
            Line(usize),
        }
        let mut candidates: Vec<(i64, QuickTarget, String)> = Vec::new();
        let recent_rank = |path: &Path| -> i64 {
            self.recent_files
                .iter()
                .position(|recent| {
                    recent == path
                        || fs::canonicalize(recent).ok() == Some(path.to_path_buf())
                })
                .map(|index| 40 - (index as i64).min(35))
                .unwrap_or(0)
        };
        match mode {
            ':' => {
                let line_text = rest.trim();
                let line_number = line_text.parse::<usize>().unwrap_or(1).max(1);
                let max_line = self.lines.len().max(1);
                let line = line_number.min(max_line);
                let query = line_text.to_owned();
                let label = format!("Go to line {}:", line);
                if fuzzy_match_score(&query, &line.to_string()).is_some()
                    || query.is_empty()
                    || line.to_string().starts_with(&query)
                    || "go to line".contains(&query.to_lowercase())
                {
                    candidates.push((100, QuickTarget::Line(line - 1), label));
                }
            }
            '@' => {
                let query = rest.trim().to_owned();
                let path = self.file.clone().unwrap_or_default();
                for item in &self.workspace_state.outline_items {
                    let label = format!("{}  :{}", item.name, item.row + 1);
                    let score = if query.is_empty() {
                        Some(0)
                    } else {
                        fuzzy_match_score(&query, &item.name)
                            .or_else(|| fuzzy_match_score(&query, &label))
                    };
                    if let Some(score) = score {
                        candidates.push((
                            score + ((40usize.saturating_sub(item.depth.min(40))) as i64),
                            QuickTarget::Location(item.path.clone(), item.row, item.col),
                            label,
                        ));
                    }
                }
                if candidates.is_empty() && path.as_os_str().is_empty() {
                    candidates.push((
                        0,
                        QuickTarget::Line(0),
                        "Open a document to search its symbols".to_owned(),
                    ));
                }
            }
            '#' => {
                let query = rest.trim().to_owned();
                if query.is_empty() {
                    candidates.push((
                        0,
                        QuickTarget::Line(0),
                        "Type to search workspace symbols".to_owned(),
                    ));
                } else {
                    for symbol in &self.workspace_state.symbol_results {
                        let display = format!(
                            "{}  {}  :{}",
                            symbol.name,
                            workspace_relative_label(&roots, &symbol.path),
                            symbol.row + 1
                        );
                        let score = fuzzy_match_score(&query, &symbol.name)
                            .map(|score| score + 25)
                            .or_else(|| fuzzy_match_score(&query, &display));
                        if let Some(score) = score {
                            candidates.push((
                                score,
                                QuickTarget::Location(
                                    symbol.path.clone(),
                                    symbol.row,
                                    symbol.col,
                                ),
                                display,
                            ));
                        }
                    }
                    if candidates.is_empty() {
                        candidates.push((
                            0,
                            QuickTarget::Line(0),
                            if self.workspace_state.symbol_job.is_some() {
                                "Searching workspace symbols...".to_owned()
                            } else {
                                "No workspace symbols found".to_owned()
                            },
                        ));
                    }
                }
            }
            _ => {
                let query = rest.trim().to_owned();
                let mut seen: std::collections::HashSet<PathBuf> =
                    std::collections::HashSet::new();
                for path in self
                    .quick_open_files
                    .iter()
                    .chain(self.recent_files.iter())
                {
                    if !seen.insert(path.clone()) {
                        continue;
                    }
                    let display = workspace_relative_label(&roots, path);
                    let base = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| display.clone());
                    let score = if query.is_empty() {
                        Some(0)
                    } else {
                        fuzzy_match_score(&query, &display).map(|mut score| {
                            if !query.contains(['/', '\\'])
                                && let Some(base_score) = fuzzy_match_score(&query, &base)
                            {
                                score = score.max(base_score + 25);
                            }
                            score
                        })
                    };
                    if let Some(score) = score {
                        candidates.push((
                            score + recent_rank(path),
                            QuickTarget::File(path.clone()),
                            display,
                        ));
                    }
                }
                candidates.sort_by(|left, right| {
                    right
                        .0
                        .cmp(&left.0)
                        .then_with(|| left.2.to_lowercase().cmp(&right.2.to_lowercase()))
                });
            }
        }
        if mode != 'f' {
            candidates.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then_with(|| left.2.to_lowercase().cmp(&right.2.to_lowercase()))
            });
        }
        candidates.truncate(100);
        if !candidates.is_empty() {
            self.quick_open_index %= candidates.len();
        } else {
            self.quick_open_index = 0;
        }
        let mut visible = self.quick_open_open;
        let mut selected_target: Option<QuickTarget> = None;
        let mut preview_target: Option<QuickTarget> = None;
        let palette = self.palette;
        egui::Window::new("Quick Open")
            .open(&mut visible)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                if self.quick_open_job.is_some() && mode == 'f' {
                    ui.label("Scanning files...");
                }
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.quick_open_query)
                        .id(egui::Id::unique("quick-open-input"))
                        .hint_text("Type to fuzzy search files · : line · @ symbols · # workspace symbols")
                        .desired_width(460.0),
                );
                add_text_edit_context_menu(&response, ctx, &self.quick_open_query);
                if self.quick_open_focus_pending {
                    response.request_focus();
                    self.quick_open_focus_pending = false;
                }
                if mode != 'f' {
                    ui.label(
                        RichText::new(match mode {
                            ':' => "Go to line mode",
                            '@' => "Document symbols",
                            '#' => "Workspace symbols",
                            _ => "",
                        })
                        .small()
                        .color(palette.muted),
                    );
                }
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (index, (_, target, label)) in candidates.iter().enumerate() {
                            if ui
                                .selectable_label(index == self.quick_open_index, label)
                                .clicked()
                            {
                                selected_target = Some(target.clone());
                            }
                        }
                    });
            });
        let mut arrow_moved = false;
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        } else if ctx.input(|input| input.key_pressed(Key::ArrowDown)) && !candidates.is_empty() {
            self.quick_open_index = (self.quick_open_index + 1) % candidates.len();
            arrow_moved = true;
        } else if ctx.input(|input| input.key_pressed(Key::ArrowUp)) && !candidates.is_empty() {
            self.quick_open_index =
                (self.quick_open_index + candidates.len() - 1) % candidates.len();
            arrow_moved = true;
        } else if ctx.input(|input| input.key_pressed(Key::Enter)) {
            selected_target = candidates
                .get(self.quick_open_index)
                .map(|(_, target, _)| target.clone());
        }
        if arrow_moved && !self.split_picker_pending {
            preview_target = candidates
                .get(self.quick_open_index)
                .map(|(_, target, _)| target.clone());
        }
        if let Some(QuickTarget::File(path) | QuickTarget::Location(path, _, _)) = preview_target {
            if self.file.as_ref() != Some(&path) && path != PathBuf::new() {
                self.open_path_with_preview(path, true);
            }
        }
        if let Some(target) = selected_target {
            self.quick_open_open = false;
            match target {
                QuickTarget::File(path) => {
                    if self.split_picker_pending {
                        self.split_picker_pending = false;
                        self.open_path(path);
                        self.set_split_right_to_active_tab();
                    } else {
                        self.open_path(path);
                    }
                }
                QuickTarget::Location(path, row, col) => {
                    if !path.as_os_str().is_empty() && path.exists() {
                        if self.split_picker_pending {
                            self.split_picker_pending = false;
                            self.open_path(path);
                            self.set_split_right_to_active_tab();
                        } else {
                            self.open_path(path);
                        }
                    }
                    self.row = row.min(self.lines.len().saturating_sub(1));
                    self.col = col.min(self.line_len(self.row));
                    self.clamp_cursor();
                    self.cursor_follow_pending = true;
                    self.editor_focus_pending = true;
                }
                QuickTarget::Line(row) => {
                    self.row = row.min(self.lines.len().saturating_sub(1));
                    self.col = 0;
                    self.clamp_cursor();
                    self.cursor_follow_pending = true;
                    self.editor_focus_pending = true;
                }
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
            self.refresh_syntax_cache(Some(ctx));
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

#[cfg(test)]
mod worker_boundary_tests {
    use super::SearchJob;
    use std::time::{Duration, Instant};

    #[test]
    fn panicking_worker_degrades_to_error_result() {
        let job: SearchJob<()> = SearchJob::spawn(|_| panic!("simulated worker failure"));
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            if let Some(result) = job.poll() {
                break result;
            }
            assert!(Instant::now() < deadline, "worker result never arrived");
            std::thread::sleep(Duration::from_millis(10));
        };
        let message = result.expect_err("panic must become a recoverable error");
        assert!(message.contains("Background worker failed"));
    }
}
