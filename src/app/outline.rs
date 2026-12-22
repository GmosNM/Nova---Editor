use super::*;
use super::workspace_ui::*;

impl EditorApp {
    // Outline ---------------------------------------------------------------

    pub(super) fn toggle_outline(&mut self) {
        self.workspace_state.outline_open = !self.workspace_state.outline_open;
        if self.workspace_state.outline_open {
            self.workspace_state.outline_dirty = true;
            self.ensure_outline_lsp_symbols();
        }
        self.status = format!(
            "Outline {}",
            if self.workspace_state.outline_open { "shown" } else { "hidden" }
        );
    }

    pub(super) fn ensure_outline_lsp_symbols(&mut self) {
        let lsp_key = self.lsp.active_document_key();
        let js_available = !self.active_js_providers("documentSymbol").is_empty();
        let Some((uri, _version)) = lsp_key.or_else(|| {
            self.file.as_ref().filter(|_| js_available).map(|path| {
                (lsp::path_to_uri(path), self.js_features_revision as i32)
            })
        }) else {
            self.workspace_state.outline_lsp_key = None;
            self.workspace_state.outline_lsp_requested = false;
            return;
        };
        let key = format!(
            "{}:{}:{}:{}",
            uri,
            self.lsp.effective_state().label(),
            self.lsp.capabilities().enabled_feature_count(),
            self.js_features_revision
        );
        if self.workspace_state.outline_lsp_key.as_deref() == Some(key.as_str()) {
            return;
        }
        if self.request_document_symbols_with_providers() {
            self.workspace_state.outline_lsp_key = Some(key);
            self.workspace_state.outline_lsp_requested = true;
        }
    }

    pub(super) fn apply_outline_lsp_symbols(&mut self, symbols: Vec<lsp::SymbolItem>) {
        self.workspace_state.outline_lsp_symbols = symbols;
        self.workspace_state.outline_lsp_requested = false;
        self.workspace_state.outline_dirty = true;
    }

    pub(super) fn refresh_outline_items(&mut self) {
        let source_id = self.recovery_name.clone();
        let path = self.file.clone().unwrap_or_default();
        if !self.workspace_state.outline_dirty && self.workspace_state.outline_source_id == source_id {
            return;
        }
        self.workspace_state.outline_source_id = source_id;
        self.workspace_state.outline_dirty = false;
        let mut items = Vec::new();
        if !self.workspace_state.outline_lsp_symbols.is_empty() {
            let active_uri = lsp::path_to_uri(&path);
            let active_path = canonical_or_self(&path);
            for symbol in &self.workspace_state.outline_lsp_symbols {
                let same_uri = symbol.location.uri.eq_ignore_ascii_case(&active_uri);
                let same_path = lsp::uri_to_path(&symbol.location.uri)
                    .is_some_and(|symbol_path| canonical_or_self(&symbol_path) == active_path);
                if !same_uri && !same_path {
                    continue;
                }
                items.push(OutlineItem {
                    path: path.clone(),
                    name: symbol.name.clone(),
                    kind: symbol.kind.clone(),
                    container: symbol.container.clone(),
                    row: symbol.location.position.line as usize,
                    col: symbol.location.position.character as usize,
                    depth: symbol.depth,
                });
            }
        }
        if items.is_empty() {
            let text = self.lines.join("\n");
            items = workspace::parse_symbols_in_text(&path, &text)
                .into_iter()
                .map(|symbol| OutlineItem {
                    path: symbol.path,
                    name: symbol.name,
                    kind: symbol.kind,
                    container: symbol.container,
                    row: symbol.row,
                    col: symbol.col,
                    depth: symbol.depth,
                })
                .collect();
        }
        self.workspace_state.outline_items = items;
    }

    pub(super) fn show_outline_panel(&mut self, root_ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.workspace_state.outline_open {
            return;
        }
        self.ensure_outline_lsp_symbols();
        self.refresh_outline_items();
        let palette = self.palette;
        let mut jump = None;
        let panel = if rtl_ui() {
            egui::Panel::left("outline-panel")
        } else {
            egui::Panel::right("outline-panel")
        };
        panel
            .default_size(230.0)
            .min_size(170.0)
            .resizable(true)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(root_ui, |ui| {
                rtl_root_ui(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("OUTLINE")
                            .strong()
                            .size(11.0)
                            .color(palette.muted),
                    );
                    ui.with_layout(rtl_end_layout(), |ui| {
                        if ui.small_button("×").on_hover_text("Hide outline").clicked() {
                            self.workspace_state.outline_open = false;
                        }
                        if ui
                            .small_button(if self.workspace_state.outline_sort_alpha { "A↓" } else { "↕" })
                            .on_hover_text("Toggle alphabetical sorting")
                            .clicked()
                        {
                            self.workspace_state.outline_sort_alpha = !self.workspace_state.outline_sort_alpha;
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.workspace_state.outline_follow_cursor, "Follow cursor");
                });
                ui.add_space(4.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.workspace_state.outline_filter)
                        .hint_text("Filter symbols")
                        .desired_width(ui.available_width() - 12.0),
                );
                add_text_edit_context_menu(&response, ctx, &self.workspace_state.outline_filter);
                ui.separator();
                let filter = self.workspace_state.outline_filter.trim().to_lowercase();
                let mut items: Vec<(usize, OutlineItem)> = self
                    .workspace_state
                    .outline_items
                    .iter()
                    .cloned()
                    .enumerate()
                    .filter(|(_, item)| {
                        filter.is_empty()
                            || item.name.to_lowercase().contains(&filter)
                            || item.kind.to_lowercase().contains(&filter)
                            || item.container.to_lowercase().contains(&filter)
                    })
                    .collect();
                if self.workspace_state.outline_sort_alpha {
                    items.sort_by(|left, right| {
                        left.1
                            .name
                            .to_lowercase()
                            .cmp(&right.1.name.to_lowercase())
                            .then(left.1.row.cmp(&right.1.row))
                    });
                }
                let current_row = self.row;
                let follow = self.workspace_state.outline_follow_cursor && filter.is_empty();
                let active_item = if follow {
                    self.workspace_state
                        .outline_items
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| item.row <= current_row)
                        .max_by_key(|(index, item)| (item.row, *index))
                        .map(|(_, item)| (item.path.clone(), item.row, item.col))
                } else {
                    None
                };
                egui::ScrollArea::vertical()
                    .id_salt(("outline-list", &self.recovery_name))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.label(
                                RichText::new("No symbols found")
                                    .small()
                                    .color(palette.muted),
                            );
                        }
                        for (_, item) in &items {
                            let is_active = active_item.as_ref().is_some_and(|(path, row, col)| {
                                *row == item.row && *col == item.col && *path == item.path
                            });
                            let indent = 8.0 + item.depth.min(8) as f32 * 10.0;
                            ui.horizontal(|ui| {
                                ui.add_space(indent);
                                let kind = if item.kind.is_empty() {
                                    "sym".to_owned()
                                } else {
                                    item.kind.chars().take(3).collect()
                                };
                                let label = format!("{kind}  {}", item.name);
                                let response = ui.selectable_label(is_active, label);
                                if is_active && follow {
                                    response.scroll_to_me(Some(egui::Align::Center));
                                }
                                if response.clicked() {
                                    jump = Some(item.clone());
                                }
                                if !item.container.is_empty() {
                                    response.on_hover_text(format!(
                                        "{} in {} (line {})",
                                        item.name,
                                        item.container,
                                        item.row + 1
                                    ));
                                }
                            });
                        }
                    });
                });
            });
        if let Some(item) = jump {
            self.jump_to_outline_item(item);
        }
    }

    pub(super) fn jump_to_outline_item(&mut self, item: OutlineItem) {
        if !item.path.as_os_str().is_empty()
            && self.file.as_ref() != Some(&item.path)
            && item.path.exists()
        {
            self.open_path(item.path.clone());
        }
        if self.file.as_ref() == Some(&item.path) || item.path.as_os_str().is_empty() || !item.path.exists() {
            self.clear_extra_cursors();
            self.selection_anchor = None;
            self.row = item.row.min(self.lines.len().saturating_sub(1));
            self.col = item.col.min(self.line_len(self.row));
            self.clamp_cursor();
            self.cursor_follow_pending = true;
            self.editor_focus_pending = true;
            self.status = format!("Outline: {} (line {})", item.name, self.row + 1);
        }
    }

    // Breadcrumbs helpers ---------------------------------------------------

    pub(super) fn breadcrumb_symbol_items(&mut self) -> Vec<(usize, String)> {
        self.ensure_outline_lsp_symbols();
        if self.workspace_state.outline_lsp_symbols.is_empty() {
            return Vec::new();
        }
        let file = self.file.clone().unwrap_or_default();
        let active_uri = lsp::path_to_uri(&file);
        let active_path = canonical_or_self(&file);
        let mut symbols: Vec<(usize, usize, String)> = self
            .workspace_state
            .outline_lsp_symbols
            .iter()
            .filter(|symbol| {
                symbol.location.uri.eq_ignore_ascii_case(&active_uri)
                    || lsp::uri_to_path(&symbol.location.uri)
                        .is_some_and(|path| canonical_or_self(&path) == active_path)
            })
            .map(|symbol| {
                (
                    symbol.location.position.line as usize,
                    symbol.depth,
                    symbol.name.clone(),
                )
            })
            .collect();
        symbols.sort_by_key(|(row, depth, _)| (*row, *depth));
        let mut chain: Vec<(usize, String)> = Vec::new();
        for (row, depth, name) in symbols {
            if row > self.row {
                break;
            }
            chain.truncate(depth);
            chain.push((row, name));
        }
        chain
    }

    pub(super) fn file_path_crumbs(&self) -> Vec<(PathBuf, String)> {
        let Some(file) = self.file.as_ref() else {
            return Vec::new();
        };
        let roots = self.workspace.roots();
        let mut crumbs = Vec::new();
        if let Some(root) = roots.iter().find(|root| file.starts_with(root)) {
            let depth = file
                .strip_prefix(root)
                .map(|relative| relative.components().count())
                .unwrap_or(0);
            let mut current = root.clone();
            if let Some(name) = root.file_name() {
                crumbs.push((current.clone(), name.to_string_lossy().into_owned()));
            }
            if depth > 1 {
                if let Ok(relative) = file.strip_prefix(root) {
                    for component in relative.components().take(depth - 1) {
                        current = current.join(component);
                        crumbs.push((
                            current.clone(),
                            component.as_os_str().to_string_lossy().into_owned(),
                        ));
                    }
                }
            }
        }
        crumbs
    }

    // Bookmarks -------------------------------------------------------------

    pub(super) fn toggle_bookmark(&mut self) {
        let path = self.file.clone();
        let row = self.row;
        let existing = self
            .workspace_state
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.path == path && bookmark.row == row && !bookmark.temporary);
        if let Some(index) = existing {
            self.workspace_state.bookmarks.remove(index);
            self.status = format!("Removed bookmark at line {}", row + 1);
            return;
        }
        let label = self
            .lines
            .get(row)
            .map(|line| line.trim().chars().take(60).collect::<String>())
            .unwrap_or_default();
        self.workspace_state.bookmarks.push(Bookmark {
            path,
            row,
            col: self.col,
            label,
            temporary: false,
        });
        self.status = format!("Bookmarked line {}", row + 1);
    }

    pub(super) fn set_temporary_landmark(&mut self) {
        let path = self.file.clone();
        let row = self.row;
        let col = self.col;
        self.workspace_state.bookmarks.retain(|bookmark| !bookmark.temporary);
        let label = self
            .lines
            .get(row)
            .map(|line| line.trim().chars().take(60).collect::<String>())
            .unwrap_or_default();
        self.workspace_state.bookmarks.push(Bookmark {
            path,
            row,
            col,
            label,
            temporary: true,
        });
        self.status = format!("Temporary landmark set at line {}", row + 1);
    }

    pub(super) fn clear_temporary_landmarks(&mut self) {
        self.workspace_state.bookmarks.retain(|bookmark| !bookmark.temporary);
        self.status = "Cleared temporary landmarks".to_owned();
    }

    pub(super) fn open_bookmark(&mut self, bookmark: &Bookmark) {
        if let Some(path) = bookmark.path.clone()
            && self.file.as_ref() != Some(&path)
        {
            self.open_path(path);
        }
        if bookmark.path.is_none() || self.file == bookmark.path {
            self.row = bookmark.row.min(self.lines.len().saturating_sub(1));
            self.col = bookmark.col.min(self.line_len(self.row));
            self.clamp_cursor();
            self.cursor_follow_pending = true;
            self.editor_focus_pending = true;
            self.status = format!("Jumped to bookmark at line {}", self.row + 1);
        }
    }

    pub(super) fn jump_bookmark(&mut self, delta: isize) {
        if self.workspace_state.bookmarks.is_empty() {
            self.status = "No bookmarks in this workspace".to_owned();
            return;
        }
        let current = self
            .workspace_state
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.path == self.file && bookmark.row == self.row);
        let len = self.workspace_state.bookmarks.len() as isize;
        let next = match current {
            Some(index) => (index as isize + delta).rem_euclid(len) as usize,
            None if delta >= 0 => 0,
            None => (len - 1) as usize,
        };
        let bookmark = self.workspace_state.bookmarks[next].clone();
        self.open_bookmark(&bookmark);
    }

    pub(super) fn show_bookmarks_panel(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.bookmark_panel_open {
            return;
        }
        let mut visible = true;
        let mut selected = None;
        let mut remove = None;
        egui::Window::new("Bookmarks")
            .open(&mut visible)
            .default_size([420.0, 300.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Toggle bookmark").clicked() {
                        self.toggle_bookmark();
                    }
                    if ui.button("Set landmark").clicked() {
                        self.set_temporary_landmark();
                    }
                    if ui.button("Clear landmarks").clicked() {
                        self.clear_temporary_landmarks();
                    }
                });
                ui.separator();
                if self.workspace_state.bookmarks.is_empty() {
                    ui.label("No bookmarks. Use Toggle bookmark or Set temporary landmark.");
                }
                for (index, bookmark) in self.workspace_state.bookmarks.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let response = ui.selectable_label(
                            false,
                            format!(
                                "{}  {}",
                                bookmark.display_label(),
                                trim_long(bookmark.label.clone(), 48)
                            ),
                        );
                        if response.clicked() {
                            selected = Some(bookmark.clone());
                        }
                        if ui.small_button("×").clicked() {
                            remove = Some(index);
                        }
                    });
                }
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.workspace_state.bookmark_panel_open = visible;
        if let Some(bookmark) = selected {
            self.open_bookmark(&bookmark);
        }
        if let Some(index) = remove {
            if index < self.workspace_state.bookmarks.len() {
                self.workspace_state.bookmarks.remove(index);
            }
        }
    }

}
