use super::*;

#[derive(Clone)]
pub(super) struct SplitState {
    pub(super) left: String,
    pub(super) right: String,
    pub(super) active_left: bool,
}

impl EditorApp {
    pub(super) fn open_lsp_definition_in_split(&mut self, path: PathBuf, position: lsp::Position) {
        let source_id = self.tabs.active().recovery_name.clone();
        self.store_active_syntax_state();
        match self.tabs.open_path(path.clone()) {
            Ok(_) => {
                self.load_active_syntax_state();
                let target_id = self.tabs.active().recovery_name.clone();
                if let Some(split) = &mut self.split {
                    if split.left == target_id {
                        split.active_left = true;
                    } else {
                        split.right = target_id.clone();
                        split.active_left = false;
                    }
                } else {
                    self.split = Some(SplitState {
                        left: source_id,
                        right: target_id.clone(),
                        active_left: false,
                    });
                }
                self.reset_search_for_active_document();
                self.row = (position.line as usize).min(self.lines.len() - 1);
                self.col = utf16_column_to_char_index(&self.lines[self.row], position.character);
                self.selection_anchor = None;
                self.clamp_cursor();
                self.cursor_follow_pending = true;
                self.editor_focus_pending = true;
                self.focus_initialized = false;
                self.status = format!("Definition: {}", path.display());
                self.lsp_document_sync_needed = true;
            }
            Err(error) => {
                self.load_active_syntax_state();
                self.status = format!("Open definition failed: {error}");
            }
        }
    }

    pub(super) fn is_markdown(&self) -> bool {
        self.file
            .as_ref()
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
            })
    }

    pub(super) fn store_active_syntax_state(&mut self) {
        let id = self.tabs.active().recovery_name.clone();
        let state = TabSyntaxState {
            spans: std::mem::take(&mut self.syntax_spans),
            folds: std::mem::take(&mut self.function_folds),
            dirty: self.syntax_dirty,
            refresh_ready: self.syntax_refresh_ready.take(),
            receiver: self.syntax_cache_receiver.take(),
            in_flight: self.syntax_cache_in_flight,
            wrapped: self.wrapped_lines_cache.borrow_mut().take(),
            large: self.large_document_mode,
        };
        self.tab_syntax.insert(id, state);
    }

    pub(super) fn load_active_syntax_state(&mut self) {
        let id = self.tabs.active().recovery_name.clone();
        let state = self.tab_syntax.remove(&id).unwrap_or(TabSyntaxState {
            dirty: true,
            ..TabSyntaxState::default()
        });
        self.syntax_spans = state.spans;
        self.function_folds = state.folds;
        self.syntax_dirty = state.dirty;
        self.syntax_refresh_ready = state.refresh_ready;
        self.syntax_cache_receiver = state.receiver;
        self.syntax_cache_in_flight = state.in_flight;
        *self.wrapped_lines_cache.borrow_mut() = state.wrapped;
        self.large_document_mode = state.large;
    }

    pub(super) fn switch_active_tab(&mut self, index: usize) -> bool {
        if self.tabs.active_index() == index {
            return true;
        }
        self.store_active_syntax_state();
        if !self.tabs.switch(index) {
            self.load_active_syntax_state();
            return false;
        }
        self.load_active_syntax_state();
        if !self.split_render_frame {
            self.lsp_document_sync_needed = true;
        }
        true
    }

    pub(super) fn adopt_active_tab_in_split(&mut self) {
        let active_id = self.tabs.active().recovery_name.clone();
        if let Some(split) = &mut self.split {
            if split.left == active_id {
                split.active_left = true;
            } else if split.right == active_id {
                split.active_left = false;
            } else if split.active_left {
                split.left = active_id;
            } else {
                split.right = active_id;
            }
        }
    }

    pub(super) fn repair_split_after_tab_close(&mut self) {
        let Some(split) = self.split.take() else {
            return;
        };
        let ids: Vec<String> = self
            .tabs
            .iter()
            .map(|(_, document)| document.recovery_name.clone())
            .collect();
        let active_id = self.tabs.active().recovery_name.clone();
        let mut left = split.left;
        let mut right = split.right;
        let left_ok = ids.contains(&left);
        let right_ok = ids.contains(&right);
        if !left_ok || !right_ok || left == right {
            if left_ok && !right_ok {
                right = if active_id != left && ids.contains(&active_id) {
                    active_id
                } else {
                    ids.iter()
                        .find(|candidate| **candidate != left)
                        .cloned()
                        .unwrap_or_default()
                };
            } else if right_ok && !left_ok {
                left = if active_id != right && ids.contains(&active_id) {
                    active_id
                } else {
                    ids.iter()
                        .find(|candidate| **candidate != right)
                        .cloned()
                        .unwrap_or_default()
                };
            } else {
                left = if ids.contains(&active_id) {
                    active_id
                } else {
                    ids.first().cloned().unwrap_or_default()
                };
                right = ids
                    .iter()
                    .find(|candidate| **candidate != left)
                    .cloned()
                    .unwrap_or_default();
            }
        }
        if left.is_empty() || right.is_empty() || left == right {
            return;
        }
        self.split = Some(SplitState {
            left,
            right,
            active_left: split.active_left,
        });
    }

    pub(super) fn activate_split_tab(&mut self, index: usize) -> bool {
        if self.tabs.active_index() == index {
            return true;
        }
        if !self.switch_active_tab(index) {
            return false;
        }
        self.search.input_focused = false;
        true
    }

    pub(super) fn toggle_markdown_preview(&mut self) {
        if self.is_markdown() {
            self.markdown_preview = !self.markdown_preview;
            self.focus_initialized = false;
        } else {
            self.status = "Open a Markdown file to preview it".into();
        }
    }

    pub(super) fn toggle_split_editor(&mut self) {
        if self.split.take().is_some() {
            self.split_picker_pending = false;
            self.focus_initialized = false;
            return;
        }
        let current = self.tabs.active_index();
        let other = self
            .tabs
            .iter()
            .find(|(index, _)| *index != current)
            .map(|(index, _)| index);
        let other = match other {
            Some(index) => index,
            None => {
                let index = self.tabs.new_tab();
                self.tabs.switch(current);
                index
            }
        };
        let left = self.tabs.active().recovery_name.clone();
        let right = self
            .tabs
            .iter()
            .find(|(index, _)| *index == other)
            .unwrap()
            .1
            .recovery_name
            .clone();
        self.split = Some(SplitState {
            left,
            right,
            active_left: true,
        });
        self.activate_split_tab(other);
        if let Some(split) = &mut self.split {
            split.active_left = false;
        }
        self.split_picker_pending = true;
        self.open_quick_open();
        self.focus_initialized = false;
    }

    pub(super) fn set_split_right_to_active_tab(&mut self) {
        if let Some(split) = &mut self.split {
            split.right = self.tabs.active().recovery_name.clone();
            split.active_left = false;
        }
    }

    pub(super) fn show_active_document(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.markdown_preview && self.is_markdown() {
            if shortcut_pressed(ctx, &self.config.keys.save_as) {
                self.save_as();
            } else if shortcut_pressed(ctx, &self.config.keys.save) {
                self.save_file();
            }
            let text = self.lines.join("\n");
            let palette = self.palette;
            let repair_id = egui::Id::unique(("markdown-paste-repair", &self.recovery_name));
            let mut repair_paste = ctx.data_mut(|data| data.get_temp(repair_id).unwrap_or(false));
            if ui
                .checkbox(&mut repair_paste, "Undo old paste indentation in preview")
                .on_hover_text(
                    "Preview-only recovery for a buffer pasted with an older version. Uses the \
                     current indentation width. Turn off for normal Markdown; the file is not changed.",
                )
                .changed()
            {
                ctx.data_mut(|data| data.insert_temp(repair_id, repair_paste));
            }
            let repaired;
            let preview_text = if repair_paste {
                repaired = markdown::undo_paste_autoindent(&text, self.config.indent_size);
                repaired.as_str()
            } else {
                &text
            };
            egui::ScrollArea::vertical()
                .id_salt(("markdown-preview", &self.recovery_name))
                .show(ui, |ui| {
                    markdown::render_preview(
                        ui,
                        preview_text,
                        &mut self.syntax_highlighter,
                        &palette,
                    )
                });
        } else {
            self.show_editor(ui, ctx);
        }
    }

    pub(super) fn show_split_editor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(split) = self.split.take() else {
            return;
        };
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|(index, document)| (index, document.recovery_name.clone(), document.title()))
            .collect();
        if !tabs.iter().any(|(_, id, _)| *id == split.left)
            || !tabs.iter().any(|(_, id, _)| *id == split.right)
            || split.left == split.right
        {
            self.split = None;
            self.show_active_document(ui, ctx);
            return;
        }

        let previous_active_index = self.tabs.active_index();
        let mut selected = None;
        let mut active_left = split.active_left;
        self.split_render_frame = true;
        self.split = Some(split.clone());
        ui.columns(2, |columns| {
            let pane_order = if active_left { [1, 0] } else { [0, 1] };
            for side in pane_order {
                let ui = &mut columns[side];
                let is_left = side == 0;
                let id = if is_left { &split.left } else { &split.right };
                let other = if is_left { &split.right } else { &split.left };
                let (_, _, title) = tabs
                    .iter()
                    .find(|(_, candidate, _)| candidate == id)
                    .unwrap();
                egui::ComboBox::from_id_salt(("split-tabs", side))
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for (index, candidate, title) in &tabs {
                            if candidate != other
                                && ui.selectable_label(candidate == id, title).clicked()
                            {
                                selected = Some((is_left, *index));
                            }
                        }
                    });
                ui.separator();
                let index = tabs
                    .iter()
                    .find(|(_, candidate, _)| candidate == id)
                    .map(|(index, _, _)| *index);
                if let Some(index) = index {
                    self.switch_active_tab(index);
                    self.split_render_side = Some(is_left);
                    self.split_render_inactive = active_left != is_left;
                    if self.split_render_inactive {
                        let (rect, response) =
                            ui.allocate_exact_size(ui.available_size(), Sense::click());
                        if response.clicked() {
                            active_left = is_left;
                            if let Some(split_state) = &mut self.split {
                                split_state.active_left = is_left;
                            }
                            self.selection_anchor = None;
                            self.clear_extra_cursors();
                            if let Some(pos) = response.interact_pointer_pos() {
                                self.set_cursor_from_pointer(pos, rect);
                            }
                            self.focus_initialized = false;
                        }
                        let hovered = ctx
                            .input(|input| input.pointer.hover_pos())
                            .is_some_and(|pos| rect.contains(pos));
                        let wheel = self.wheel_scroll_delta(ctx, hovered, rect.height());
                        if wheel != 0.0 {
                            self.scroll_by_wheel(wheel, rect.height(), rect.width());
                        }
                        self.animate_scroll(ctx);
                        self.paint_editor(ui, rect, ctx);
                    } else {
                        self.show_editor(ui, ctx);
                    }
                    self.split_render_side = None;
                    self.split_render_inactive = false;
                }
            }
            if let Some(split_state) = &mut self.split {
                split_state.active_left = active_left;
            }
        });

        self.split_render_frame = false;
        if let Some((is_left, index)) = selected {
            if let Some((_, id, _)) = tabs.iter().find(|(candidate, _, _)| *candidate == index) {
                if let Some(split_state) = &mut self.split {
                    if is_left {
                        split_state.left = id.clone();
                    } else {
                        split_state.right = id.clone();
                    }
                    split_state.active_left = is_left;
                }
                if self.activate_split_tab(index) {
                    self.focus_initialized = false;
                }
            }
        }
        let active_id = self.split.as_ref().map(|split| {
            if split.active_left {
                split.left.clone()
            } else {
                split.right.clone()
            }
        });
        if let Some(active_id) = active_id
            && let Some((index, _, _)) = tabs.iter().find(|(_, id, _)| *id == active_id)
            && self.tabs.active_index() != *index
        {
            self.switch_active_tab(*index);
        }
        if self.tabs.active_index() != previous_active_index {
            self.focus_initialized = false;
            self.reset_search_for_active_document();
        }
        self.split_render_side = None;
        self.split_render_inactive = false;
    }
}
