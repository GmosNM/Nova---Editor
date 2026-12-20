use super::*;
use super::workspace_ui::*;
use crate::settings::SessionBookmark;
use crate::workspace::{FileFilter, SearchFileOptions};

impl EditorApp {

    // Closed tabs, pinning, groups -----------------------------------------

    pub(super) fn capture_closed_tab(&mut self, index: usize, still_modified: bool) {
        let Some((_, document)) = self.tabs.iter().find(|(i, _)| *i == index) else {
            return;
        };
        let content = (document.file.is_none() || document.modified).then(|| document.to_text());
        let closed = ClosedTab {
            path: document.file.clone(),
            recovery_name: document.recovery_name.clone(),
            content,
            row: document.row,
            col: document.col,
            scroll_row: document.scroll_row,
            scroll_col: document.scroll_col,
            modified: still_modified && document.modified,
            encoding: document.encoding,
            line_ending: document.line_ending,
            pinned: document.pinned,
            group: document.group,
        };
        self.workspace_state.closed_tabs.push(closed);
        if self.workspace_state.closed_tabs.len() > 50 {
            self.workspace_state.closed_tabs.remove(0);
        }
        let mut retained_bytes: usize = self
            .workspace_state
            .closed_tabs
            .iter()
            .map(|tab| tab.content.as_ref().map_or(0, String::len))
            .sum();
        while retained_bytes > MAX_CLOSED_TAB_CONTENT_BYTES
            && self.workspace_state.closed_tabs.len() > 1
        {
            let removed = self.workspace_state.closed_tabs.remove(0);
            retained_bytes = retained_bytes.saturating_sub(
                removed.content.as_ref().map_or(0, String::len),
            );
        }
    }

    pub(super) fn reopen_closed_tab(&mut self) {
        let Some(mut closed) = self.workspace_state.closed_tabs.pop() else {
            self.status = "No recently closed tab to reopen".to_owned();
            return;
        };
        let content = match closed.content.take() {
            Some(content) => content,
            None => {
                let Some(path) = closed.path.clone() else {
                    self.workspace_state.closed_tabs.push(closed);
                    self.status = "Could not reopen closed tab: missing content".to_owned();
                    return;
                };
                match fs::read(&path) {
                    Ok(bytes) => tabs::decode_bytes(&bytes).0,
                    Err(error) => {
                        self.workspace_state.closed_tabs.push(closed);
                        self.status = format!(
                            "Could not reopen {}: {error}",
                            path.display()
                        );
                        return;
                    }
                }
            }
        };
        self.store_active_syntax_state();
        let mut document = Document::new(
            closed.path.clone(),
            content,
            "Reopened closed tab".to_owned(),
        );
        document.recovery_name = closed.recovery_name;
        document.encoding = closed.encoding;
        document.line_ending = closed.line_ending;
        document.modified = closed.modified;
        document.row = closed.row;
        document.col = closed.col;
        document.scroll_row = closed.scroll_row;
        document.display_scroll_row = closed.scroll_row as f32;
        document.scroll_col = closed.scroll_col;
        document.pinned = closed.pinned;
        document.group = closed.group;
        if self.tabs.len() == 1
            && self.tabs.active().file.is_none()
            && !self.tabs.active().modified
            && self.tabs.active().lines == [String::new()]
        {
            *self.tabs.active_mut() = document;
        } else {
            let index = self.tabs.new_tab();
            *self.tabs.active_mut() = document;
            self.tabs.switch(index);
        }
        clamp_document_cursor(self.tabs.active_mut());
        self.load_active_syntax_state();
        self.adopt_active_tab_in_split();
        self.lsp_document_sync_needed = true;
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        self.tabs.active_mut().preview = false;
        self.status = "Reopened closed tab".to_owned();
    }

    pub(super) fn toggle_pin_active_tab(&mut self) {
        let index = self.tabs.active_index();
        let pinned = !self.tabs.active().pinned;
        self.tabs.set_pinned(index, pinned);
        self.status = format!(
            "{} tab",
            if pinned {
                "Pinned"
            } else {
                "Unpinned"
            }
        );
    }

    pub(super) fn promote_active_preview_tab(&mut self) {
        let index = self.tabs.active_index();
        if self.tabs.active().preview {
            self.tabs.promote_preview(index);
        }
    }

    pub(super) fn close_tab_indices(&mut self, indices: Vec<usize>) -> usize {
        if indices.is_empty() {
            return 0;
        }
        self.store_active_syntax_state();
        let mut closed_ids = Vec::new();
        for index in &indices {
            if let Some((_, document)) = self.tabs.iter().find(|(i, _)| i == index) {
                closed_ids.push(document.recovery_name.clone());
            }
            self.capture_closed_tab(*index, false);
        }
        let removed = self.tabs.close_indices(indices);
        for (_, document) in &removed {
            self.tab_syntax.remove(&document.recovery_name);
        }
        for id in closed_ids {
            self.tab_syntax.remove(&id);
            if let Some(state) = self.tab_syntax.get(&id) {
                let _ = state;
            }
        }
        self.load_active_syntax_state();
        self.repair_split_after_tab_close();
        self.lsp_document_sync_needed = true;
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        removed.len()
    }

    pub(super) fn close_other_tabs(&mut self) {
        let active = self.tabs.active_index();
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(index, document)| *index != active && !document.modified)
            .map(|(index, _)| index)
            .collect();
        let skipped = self
            .tabs
            .iter()
            .filter(|(index, document)| *index != active && document.modified)
            .count();
        let closed = self.close_tab_indices(indices);
        self.status = if skipped > 0 {
            format!("Closed {closed} tab(s); {skipped} unsaved tab(s) kept open")
        } else {
            format!("Closed {closed} other tab(s)")
        };
    }

    pub(super) fn close_tabs_to_right(&mut self) {
        let active = self.tabs.active_index();
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(index, document)| *index > active && !document.modified)
            .map(|(index, _)| index)
            .collect();
        let skipped = self
            .tabs
            .iter()
            .filter(|(index, document)| *index > active && document.modified)
            .count();
        let closed = self.close_tab_indices(indices);
        self.status = if skipped > 0 {
            format!("Closed {closed} tab(s) to the right; {skipped} unsaved kept")
        } else {
            format!("Closed {closed} tab(s) to the right")
        };
    }

    pub(super) fn close_saved_tabs(&mut self) {
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(_, document)| document.file.is_some() && !document.modified)
            .map(|(index, _)| index)
            .collect();
        let closed = self.close_tab_indices(indices);
        self.status = format!("Closed {closed} saved tab(s)");
    }

    pub(super) fn move_active_tab(&mut self, delta: isize) {
        let from = self.tabs.active_index();
        let len = self.tabs.len();
        if len < 2 {
            return;
        }
        let to = (from as isize + delta).clamp(0, len as isize - 1) as usize;
        if self.tabs.reorder(from, to) {
            self.status = format!("Moved tab to position {}", to + 1);
        }
    }

    pub(super) fn set_active_tab_group(&mut self, group: u8) {
        let index = self.tabs.active_index();
        self.tabs.set_group(index, group);
        self.status = if group == 0 {
            "Tab group: none".to_owned()
        } else {
            format!("Tab group: {group}")
        };
    }

    pub(super) fn sticky_tab_label(&self, index: usize, many: bool, duplicate_names: bool) -> String {
        let Some((_, document)) = self.tabs.iter().find(|(i, _)| *i == index) else {
            return String::new();
        };
        let title = document.title();
        if !many && !duplicate_names {
            return title;
        }
        let Some(path) = document.file.as_deref() else {
            return title;
        };
        let relative = self
            .workspace
            .roots()
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())
            .unwrap_or(path);
        let components: Vec<String> = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        if components.len() <= 1 {
            return title;
        }
        let take = components.len().min(2);
        let prefix = components[components.len() - take..].join("/");
        let star = if document.modified { " •" } else { "" };
        let pin = if document.pinned { "♢ " } else { "" };
        format!("{pin}{prefix}{star}")
    }

    /// Applies a split layout preset, reusing open tabs or creating one if needed.
    pub(super) fn apply_layout_preset(&mut self, preset: SplitLayoutPreset) {
        match preset {
            SplitLayoutPreset::Single => {
                self.split = None;
                self.split_picker_pending = false;
                self.status = "Layout preset: single editor".to_owned();
            }
            SplitLayoutPreset::VerticalSplit | SplitLayoutPreset::HorizontalSplit => {
                let vertical = preset == SplitLayoutPreset::VerticalSplit;
                if self.split.is_none() {
                    self.toggle_split_editor();
                    self.split_picker_pending = false;
                    self.quick_open_open = false;
                    self.quick_open_job = None;
                }
                if let Some(split) = &mut self.split {
                    split.vertical = vertical;
                }
                self.status = format!("Layout preset: {}", preset.label());
            }
        }
    }

    // Bookmarks persistence helpers ----------------------------------------

    pub(super) fn bookmarks_to_session(&self) -> Vec<SessionBookmark> {
        let roots = self.workspace.roots();
        self.workspace_state
            .bookmarks
            .iter()
            .filter(|bookmark| {
                bookmark
                    .path
                    .as_ref()
                    .is_none_or(|path| roots.iter().any(|root| path.starts_with(root)))
            })
            .map(|bookmark| SessionBookmark {
                path: bookmark.path.clone(),
                row: bookmark.row,
                col: bookmark.col,
                label: bookmark.label.clone(),
                temporary: bookmark.temporary,
            })
            .collect()
    }

    pub(super) fn load_bookmarks_from_session(&mut self, bookmarks: Vec<SessionBookmark>) {
        self.workspace_state.bookmarks = bookmarks
            .into_iter()
            .map(|bookmark| {
                Bookmark {
                    path: bookmark.path,
                    row: bookmark.row,
                    col: bookmark.col,
                    label: bookmark.label,
                    temporary: bookmark.temporary,
                }
            })
            .collect();
    }

    pub(super) fn search_editor_matches_for(&self, path: Option<&Path>, lines: &[String]) -> Vec<search::TextMatch> {
        if !self.workspace_state.search_editor.show_decorations {
            return Vec::new();
        }
        let Some(path) = path else {
            return Vec::new();
        };
        let Some(results) = self.workspace_state.search_editor.results.as_ref() else {
            return Vec::new();
        };
        let mut offsets = Vec::new();
        for file in &results.files {
            if file.path == path {
                for item in &file.matches {
                    offsets.push(search::TextMatch {
                        start: CursorPosition {
                            row: item.start_row.min(lines.len().saturating_sub(1)),
                            col: item.start_col,
                        },
                        end: CursorPosition {
                            row: item.end_row.min(lines.len().saturating_sub(1)),
                            col: item.end_col,
                        },
                    });
                }
            }
        }
        offsets
    }
    pub(super) fn open_new_window(&mut self) {
        let exe = match env::current_exe() {
            Ok(exe) => exe,
            Err(error) => {
                self.status = format!("Could not locate Nova executable: {error}");
                return;
            }
        };
        let mut command = std::process::Command::new(exe);
        if let Some(directory) = self.config_dir.as_deref() {
            command.arg("--data-dir").arg(directory);
        }
        command.arg("--new-window").arg("--new-instance");
        if let Some(root) = self.workspace.root() {
            command.arg(root);
        }
        match command.spawn() {
            Ok(_) => self.status = "Opened new Nova window".to_owned(),
            Err(error) => self.status = format!("Could not open new window: {error}"),
        }
    }

    pub(super) fn toggle_split_orientation(&mut self) {
        if let Some(split) = &mut self.split {
            split.vertical = !split.vertical;
            let label = if split.vertical { "side-by-side" } else { "stacked" };
            self.status = format!("Split orientation: {label}");
        } else {
            self.status = "Open a split editor first".to_owned();
        }
    }

    pub(super) fn toggle_split_minimize(&mut self) {
        let Some(split) = &mut self.split else {
            self.status = "Open a split editor first".to_owned();
            return;
        };
        if split.active_left {
            split.minimized_left = !split.minimized_left;
            if split.minimized_left {
                split.maximized_left = false;
                split.maximized_right = false;
            }
        } else {
            split.minimized_right = !split.minimized_right;
            if split.minimized_right {
                split.maximized_left = false;
                split.maximized_right = false;
            }
        }
        self.status = if split.minimized_left || split.minimized_right {
            "Split pane minimized".to_owned()
        } else {
            "Split pane restored".to_owned()
        };
    }

    pub(super) fn toggle_split_maximize(&mut self) {
        let Some(split) = &mut self.split else {
            self.status = "Open a split editor first".to_owned();
            return;
        };
        if split.active_left {
            split.maximized_left = !split.maximized_left;
            if split.maximized_left {
                split.maximized_right = false;
                split.minimized_left = false;
                split.minimized_right = false;
            }
        } else {
            split.maximized_right = !split.maximized_right;
            if split.maximized_right {
                split.maximized_left = false;
                split.minimized_left = false;
                split.minimized_right = false;
            }
        }
        self.status = if split.maximized_left || split.maximized_right {
            "Split pane maximized".to_owned()
        } else {
            "Split pane restored".to_owned()
        };
    }

    pub(super) fn reveal_active_in_explorer(&mut self) {
        let Some(path) = self.file.clone().or_else(|| self.workspace.root().map(Path::to_path_buf)) else {
            self.status = "Nothing to reveal in the explorer".to_owned();
            return;
        };
        self.explorer.reveal_path(&self.workspace, &path);
        if let Some(root) = self.workspace.root() {
            self.explorer.expand_root(root);
        }
        self.status = format!("Revealed {}", path.display());
    }
}

impl WorkspaceState {
    pub(super) fn sync_workspace_tab(&mut self, roots: &[PathBuf]) {
        if roots.is_empty() {
            return;
        }
        let normalized: Vec<PathBuf> = roots.iter().map(|root| canonical_or_self(root)).collect();
        if let Some(index) = self.workspace_tabs.iter().position(|tabs| {
            tabs.len() == normalized.len()
                && tabs
                    .iter()
                    .zip(&normalized)
                    .all(|(left, right)| canonical_or_self(left) == *right)
        }) {
            self.active_workspace_tab = index;
            return;
        }
        self.workspace_tabs.push(normalized);
        self.active_workspace_tab = self.workspace_tabs.len() - 1;
    }
}

pub(super) fn build_search_editor_results(
    roots: Vec<PathBuf>,
    query: String,
    replacement: String,
    options: SearchFileOptions,
    include: String,
    exclude: String,
    open_buffers: HashMap<PathBuf, String>,
    open_only: bool,
    selection: Option<(PathBuf, usize, usize, usize, usize)>,
    selection_scope: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<SearchEditorResults, String> {
    let regex = workspace::build_search_regex(&query, options)?;
    let filter = FileFilter::from_text(&include, &exclude);
    let mut workspace = Workspace::default();
    workspace
        .restore_roots(&roots)
        .map_err(|error| error.to_string())?;
    let mut paths = if open_only {
        open_buffers.keys().cloned().collect::<Vec<_>>()
    } else {
        workspace
            .files_cancellable(cancel)
            .map_err(|error| error.to_string())?
    };
    let mut filtered = Vec::new();
    for path in paths.drain(..) {
        let canonical = canonical_or_self(&path);
        if !roots.iter().any(|root| canonical.starts_with(root)) {
            continue;
        }
        if !filter.allows(&roots, &canonical) {
            continue;
        }
        if selection_scope {
            if let Some((selected_path, _, _, _, _)) = selection.as_ref() {
                if canonical != canonical_or_self(selected_path) {
                    continue;
                }
            }
        }
        filtered.push(canonical);
    }
    filtered.sort();
    filtered.dedup();
    let mut files = Vec::new();
    let mut skipped_binary = 0;
    let mut total = 0usize;
    for path in filtered {
        if cancel.is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err("Search cancelled".into());
        }
        let disk = match fs::read_to_string(&path) {
            Ok(text) if !text.contains('\0') => text,
            Ok(_) => {
                skipped_binary += 1;
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                skipped_binary += 1;
                continue;
            }
            Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
        };
        let original = open_buffers
            .get(&path)
            .cloned()
            .unwrap_or_else(|| disk.clone());
        let mut matches = Vec::new();
        let starts = line_starts(&original);
        for captures in regex.captures_iter(&original) {
            let Some(found) = captures.get(0) else { continue };
            if found.start() == found.end() {
                continue;
            }
            let (start_row, start_col) = byte_line_col(&original, found.start(), &starts);
            let (end_row, end_col) = byte_line_col(&original, found.end(), &starts);
            if let Some((_, sel_start_row, sel_start_col, sel_end_row, sel_end_col)) = selection.as_ref()
            {
                let starts_after = (start_row, start_col) >= (*sel_start_row, *sel_start_col);
                let ends_before = (end_row, end_col) <= (*sel_end_row, *sel_end_col);
                if !starts_after || !ends_before {
                    continue;
                }
            }
            let replacement_text = workspace::expand_capture_replacement(&captures, &replacement);
            let before_line = original
                .lines()
                .nth(start_row)
                .unwrap_or("")
                .trim()
                .chars()
                .take(120)
                .collect::<String>();
            matches.push(SearchEditorMatch {
                byte_start: found.start(),
                byte_end: found.end(),
                start_row,
                start_col,
                end_row,
                end_col,
                replacement: replacement_text,
                preview: before_line,
                selected: true,
            });
            total += 1;
            if total > 10_000 {
                return Err("More than 10000 matches; narrow the search".into());
            }
        }
        if !matches.is_empty() {
            files.push(SearchEditorFile {
                path,
                original,
                disk,
                matches,
            });
        }
    }
    Ok(SearchEditorResults {
        roots,
        files,
        skipped_binary,
    })
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn byte_line_col(text: &str, byte: usize, starts: &[usize]) -> (usize, usize) {
    let line = match starts.binary_search(&byte) {
        Ok(index) => index,
        Err(index) => index.saturating_sub(1),
    };
    let start = starts.get(line).copied().unwrap_or(0);
    let end = byte.min(text.len());
    let column = if start <= end {
        text[start..end].chars().count()
    } else {
        0
    };
    (line, column)
}

