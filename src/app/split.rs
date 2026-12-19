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
        match self.tabs.open_path(path.clone()) {
            Ok(_) => {
                let target_id = self.tabs.active().recovery_name.clone();
                if let Some(split) = &mut self.split {
                    split.left = split.left.clone();
                    split.right = target_id.clone();
                    split.active_left = false;
                } else {
                    self.split = Some(SplitState {
                        left: source_id,
                        right: target_id.clone(),
                        active_left: false,
                    });
                }
                let target_index = self
                    .tabs
                    .iter()
                    .find(|(_, document)| document.recovery_name == target_id)
                    .map(|(index, _)| index);
                if let Some(index) = target_index {
                    self.activate_split_tab(index);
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
                self.sync_lsp_document();
            }
            Err(error) => self.status = format!("Open definition failed: {error}"),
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

    pub(super) fn activate_split_tab(&mut self, index: usize) -> bool {
        if self.tabs.active_index() == index {
            return true;
        }
        if !self.tabs.switch(index) {
            return false;
        }
        self.syntax_spans = Vec::new();
        self.function_folds = Vec::new();
        self.syntax_dirty = true;
        self.syntax_refresh_ready = None;
        self.syntax_cache_receiver = None;
        self.syntax_cache_in_flight = false;
        self.invalidate_wrapped_lines_cache();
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
        let Some(mut split) = self.split.take() else {
            return;
        };
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|(index, document)| (index, document.recovery_name.clone(), document.title()))
            .collect();
        if !tabs.iter().any(|(_, id, _)| *id == split.left)
            || !tabs.iter().any(|(_, id, _)| *id == split.right)
        {
            self.split = Some(split);
            self.show_active_document(ui, ctx);
            return;
        }

        let mut selected = None;
        self.split_render_frame = true;
        ui.columns(2, |columns| {
            let pane_order = if split.active_left { [1, 0] } else { [0, 1] };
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
                    self.activate_split_tab(index);
                    self.split = Some(split.clone());
                    self.split_render_side = Some(is_left);
                    self.split_render_inactive = split.active_left != is_left;
                    if self.split_render_inactive {
                        let (rect, response) =
                            ui.allocate_exact_size(ui.available_size(), Sense::click());
                        if response.clicked() {
                            split.active_left = is_left;
                            if self.activate_split_tab(index) {
                                self.focus_initialized = false;
                            }
                            self.sync_lsp_document();
                        }
                        self.paint_editor(ui, rect, ctx);
                    } else {
                        self.show_editor(ui, ctx);
                    }
                    self.split_render_side = None;
                    self.split_render_inactive = false;
                }
            }
        });

        self.split_render_frame = false;
        if let Some((is_left, index)) = selected {
            if let Some((_, id, _)) = tabs.iter().find(|(candidate, _, _)| *candidate == index) {
                if is_left {
                    split.left = id.clone();
                } else {
                    split.right = id.clone();
                }
                split.active_left = is_left;
                if self.activate_split_tab(index) {
                    self.focus_initialized = false;
                }
            }
        }
        if let Some(split_state) = self.split.take() {
            split = split_state;
        }
        let active_id = if split.active_left {
            &split.left
        } else {
            &split.right
        };
        if let Some((index, _, _)) = tabs.iter().find(|(_, id, _)| id == active_id)
            && self.tabs.active_index() != *index
        {
            self.activate_split_tab(*index);
        }
        self.sync_lsp_document();
        self.split_render_side = None;
        self.split = Some(split);
    }
}
