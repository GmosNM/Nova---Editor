use super::*;
use crate::app::editing::normalized_cursor_position;
use std::{collections::HashMap, thread};

impl EditorApp {
    pub(super) fn show_editor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.config.vim_mode {
            self.mode = Mode::Insert;
        }
        if !self.split_render_inactive {
            self.refresh_syntax_cache();
            self.reveal_folded_cursor();
        }
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.editor_widget_id = Some(response.id);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Editor")
        });
        let clicked = response.clicked();
        let fold_row = response.interact_pointer_pos().and_then(|pos| {
            if pos.x < rect.left() || pos.x >= rect.left() + 18.0 || pos.y < rect.top() + 12.0 {
                return None;
            }
            let visual_row = self.scroll_row
                + ((pos.y - rect.top() - 12.0) / self.editor_line_height()).floor() as usize;
            let wrapped = self.wrapped_lines(rect.width());
            wrapped
                .get(visual_row)
                .filter(|segment| segment.start_col == 0)
                .map(|segment| segment.row)
        });
        let clicked_fold = clicked && fold_row.is_some_and(|row| self.toggle_function_fold(row));
        if response.drag_started() {
            response.request_focus();
            if let Some(pos) = response.interact_pointer_pos() {
                self.begin_mouse_selection(pos, rect);
            }
        } else if response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.extend_mouse_selection(pos, rect);
            }
        } else if clicked && !clicked_fold {
            response.request_focus();
            let mut active_tab_changed = false;
            if let Some(is_left) = self.split_render_side
                && let Some(split) = &mut self.split
            {
                split.active_left = is_left;
                let pane_id = if is_left {
                    split.left.clone()
                } else {
                    split.right.clone()
                };
                let pane_index = self
                    .tabs
                    .iter()
                    .find(|(_, document)| document.recovery_name == pane_id)
                    .map(|(index, _)| index);
                if let Some(index) = pane_index
                    && self.tabs.active_index() != index
                {
                    active_tab_changed = self.activate_split_tab(index);
                }
            }
            if active_tab_changed {
                self.reset_search_for_active_document();
            }
            let ctrl_click = ctx.input(|input| input.modifiers.ctrl);
            if ctrl_click {
                if let Some(pos) = response.interact_pointer_pos() {
                    let cursor = normalized_cursor_position(
                        self.cursor_from_pointer(pos, rect),
                        &self.lines,
                        self.mode,
                    );
                    self.selection_anchor = None;
                    if let Some(index) = self
                        .extra_cursors
                        .iter()
                        .position(|extra| *extra == cursor)
                    {
                        self.extra_cursors.remove(index);
                    } else if cursor != self.cursor_position() {
                        self.add_extra_cursor(cursor);
                    }
                }
            } else {
                if self.mode == Mode::VisualLine {
                    self.mode = Mode::Normal;
                }
                self.selection_anchor = None;
                self.clear_extra_cursors();
                if let Some(pos) = response.interact_pointer_pos() {
                    self.set_cursor_from_pointer(pos, rect);
                }
            }
        }
        if !self.focus_initialized {
            if !self.terminal.input_focused && !self.terminal.search_focused {
                response.request_focus();
            }
            self.focus_initialized = true;
        }

        let wheel = ctx.input(|input| {
            if response.hovered() {
                input.smooth_scroll_delta.y
            } else {
                0.0
            }
        });
        if wheel != 0.0 {
            self.scroll_by_wheel(wheel, rect.height(), rect.width());
        }

        let previous_cursor = self.cursor_position();
        let save_shortcut = shortcut_pressed(ctx, &self.config.keys.save);
        let save_as_shortcut = shortcut_pressed(ctx, &self.config.keys.save_as);
        let terminal_shortcut = shortcut_pressed(ctx, &self.config.keys.terminal);
        let open_shortcut = shortcut_pressed(ctx, &self.config.keys.open_file);
        let open_workspace_shortcut = shortcut_pressed(ctx, &self.config.keys.open_workspace);
        let events = ctx.input(|input| input.events.clone());
        if !self.search.input_focused
            && self.close_tab_pending.is_none()
            && !self.explorer.has_keyboard_focus(ctx)
            && !self.welcome_open
            && !self.explorer.operation_open()
            && !self.terminal.input_focused
            && !self.terminal.search_focused
            && !self.ai_chat.input_focused
            && !self.quick_open_open
            && !self.find_files_open
            && !self.rename_open
            && !self.references_open
            && !self.goto_open
            && !self.open_folder_open
            && !self.settings_open
            && !self.recent_open
            && !self.diagnostics_open
            && !self.quick_fixes_open
            && !self.symbols_open
            && self.rename_preview.is_none()
            && !self.lsp_setup_open
            && !self.commands.open
            && !self.git_panel.open
            && !self.git_push_confirmation_open()
            && !shortcut_pressed(ctx, &self.config.keys.command_palette)
            && !shortcut_pressed(ctx, &self.config.keys.project_run)
            && !shortcut_pressed(ctx, &self.config.keys.project_test)
            && !terminal_shortcut
            && !open_shortcut
            && !open_workspace_shortcut
        {
            if save_as_shortcut {
                self.save_as();
            } else if save_shortcut {
                self.save_file();
            } else if self.split_render_side.is_none_or(|is_left| {
                self.split
                    .as_ref()
                    .is_some_and(|split| split.active_left == is_left)
            }) {
                let split_pane_active = self.split_render_side.is_none_or(|is_left| {
                    self.split
                        .as_ref()
                        .is_some_and(|split| split.active_left == is_left)
                });
                self.handle_input_events(&events, response.has_focus() || split_pane_active, ctx);
            }
        }

        let has_selection =
            self.selection_range().is_some() || self.visual_line_range().is_some();
        let mut menu_cut = false;
        let mut menu_copy = false;
        let mut menu_paste = false;
        let mut menu_select_all = false;
        response.context_menu(|ui| {
            if ui
                .add_enabled(has_selection, egui::Button::new("Cut"))
                .clicked()
            {
                menu_cut = true;
                ui.close();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Copy"))
                .clicked()
            {
                menu_copy = true;
                ui.close();
            }
            if ui.button("Paste").clicked() {
                menu_paste = true;
                ui.close();
            }
            ui.separator();
            if ui.button("Select All").clicked() {
                menu_select_all = true;
                ui.close();
            }
        });
        if menu_cut {
            if let Some(text) = self.cut_selection() {
                ctx.copy_text(text);
            }
            response.request_focus();
            self.editor_focus_pending = true;
        }
        if menu_copy {
            if let Some(text) = self.selected_text() {
                ctx.copy_text(text);
            }
            response.request_focus();
            self.editor_focus_pending = true;
        }
        if menu_paste {
            response.request_focus();
            self.editor_focus_pending = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        if menu_select_all {
            self.select_all();
            response.request_focus();
            self.editor_focus_pending = true;
        }

        let cursor_moved = previous_cursor != self.cursor_position();
        if cursor_moved {
            if self.mouse_hover_target.is_none() {
                self.lsp.clear_hover();
            }
            if clicked || response.dragged() {
                self.lsp.clear_signature_help();
            }
        }
        let pointer_moved = ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, Event::PointerMoved(_)))
        });
        if pointer_moved {
            self.mouse_hover_suppressed_until_pointer_moves = false;
        }
        self.reveal_folded_cursor();
        let pointer_pos = ctx.input(|input| input.pointer.hover_pos());
        let wrapped_rows = self.wrapped_lines(rect.width());
        let pointer_over_hover = self
            .hover_popup_rect
            .is_some_and(|rect| pointer_pos.is_some_and(|pos| rect.contains(pos)));
        let hover_target = if self.mouse_hover_suppressed_until_pointer_moves {
            None
        } else if pointer_over_hover {
            self.mouse_hover_target
        } else if response.hovered()
            && !response.dragged()
            && let Some(pos) = pointer_pos
            && pos.x >= rect.left() + GUTTER_WIDTH
            && pos.y >= rect.top() + 12.0
            && (self.scroll_row
                + ((pos.y - rect.top() - 12.0) / self.editor_line_height()).floor() as usize)
                < wrapped_rows.len()
        {
            Some(self.cursor_from_pointer(pos, rect))
        } else {
            None
        };
        let hover_anchor = if pointer_over_hover {
            self.hover_popup_anchor
        } else {
            pointer_pos.filter(|_| hover_target.is_some())
        };
        self.update_mouse_hover(hover_target, hover_anchor, ctx.input(|input| input.time));
        if cursor_moved || self.cursor_follow_pending {
            self.ensure_cursor_visible(rect);
            self.cursor_follow_pending = false;
        }
        self.paint_editor(ui, rect, ctx);
        self.show_lsp_overlays(ctx, rect);
        let split_pane_active = self.split_render_side.is_none_or(|is_left| {
            self.split
                .as_ref()
                .is_some_and(|split| split.active_left == is_left)
        });
        if split_pane_active
            && !self.editor_focus_blocked(ctx)
            && (self.editor_focus_pending
                || (self.mode == Mode::Insert
                    && !self.search.open
                    && !self.search.input_focused
                    && !self.terminal.input_focused
                    && !self.terminal.search_focused
                    && !self.ai_chat.input_focused))
        {
            response.request_focus();
            self.editor_focus_pending = false;
        }
        lock_focus_arrows(ctx, response.id);
    }

    fn editor_focus_blocked(&self, ctx: &egui::Context) -> bool {
        self.search.open
            || self.reviewing_ai_change()
            || self.close_tab_pending.is_some()
            || (self.markdown_preview && self.is_markdown())
            || self.explorer.has_keyboard_focus(ctx)
            || self.welcome_open
            || self.explorer.operation_open()
            || self.search.input_focused
            || self.terminal.input_focused
            || self.terminal.search_focused
            || self.ai_chat.input_focused
            || self.quick_open_open
            || self.find_files_open
            || self.rename_open
            || self.references_open
            || self.goto_open
            || self.open_folder_open
            || self.settings_open
            || self.recent_open
            || self.diagnostics_open
            || self.quick_fixes_open
            || self.symbols_open
            || self.rename_preview.is_some()
            || self.lsp_setup_open
            || self.commands.open
            || self.git_panel.open
            || self.git_push_confirmation_open()
    }

    pub(super) fn show_lsp_overlays(&mut self, ctx: &egui::Context, rect: Rect) {
        if self.split_render_inactive {
            return;
        }
        if let Some(is_left) = self.split_render_side
            && let Some(split) = &self.split
            && split.active_left != is_left
        {
            return;
        }
        let screen = ctx.content_rect();
        let char_width = self.editor_char_width();
        let line_height = self.editor_line_height();
        let wrapped = self.wrapped_lines(rect.width());
        let cursor_visual_row = self.visual_row_for_cursor(&wrapped);
        let cursor_segment = wrapped[cursor_visual_row];
        let cursor_column = visual_column(&self.lines[self.row], self.col).saturating_sub(
            visual_column(&self.lines[self.row], cursor_segment.start_col),
        );
        let cursor_hint_shift: usize = if self.config.inlay_hints {
            row_inlay_hints(self.lsp.inlay_hints(), &self.lines, self.row)
                .into_iter()
                .filter(|(col, _)| {
                    *col >= cursor_segment.start_col
                        && *col < self.col
                        && (*col < cursor_segment.end_col
                            || *col == cursor_segment.end_col
                                && cursor_segment.end_col == self.lines[self.row].chars().count())
                })
                .map(|(_, text)| text.chars().count())
                .sum()
        } else {
            0
        };
        let cursor_x = rect.left()
            + GUTTER_WIDTH
            + 12.0
            + (cursor_column.saturating_sub(if self.word_wrap { 0 } else { self.scroll_col })
                as f32
                + cursor_hint_shift as f32)
                * char_width;
        let cursor_y = rect.top()
            + 12.0
            + cursor_visual_row.saturating_sub(self.scroll_row) as f32 * line_height
            + line_height;
        let popup_pos = Pos2::new(
            cursor_x.clamp(screen.left(), (screen.right() - 320.0).max(screen.left())),
            cursor_y.clamp(screen.top(), (screen.bottom() - 260.0).max(screen.top())),
        );

        if self.lsp.completion_open() {
            let items = self.lsp.completions().to_vec();
            if !items.is_empty() {
                let selected = self.completion_index.min(items.len() - 1);
                let selection_changed = self.completion_view_index != Some(selected);
                let mut activate = None;
                egui::Area::new(egui::Id::unique("lsp-completion-popup"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(popup_pos)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_min_width(280.0);
                            egui::ScrollArea::vertical()
                                .max_height(240.0)
                                .show(ui, |ui| {
                                    for (index, item) in items.iter().enumerate() {
                                        let response = ui.add(
                                            egui::Button::selectable(
                                                index == selected,
                                                item.label.clone(),
                                            )
                                            .sense(egui::Sense::CLICK),
                                        );
                                        if index == selected && selection_changed {
                                            ui.scroll_to_rect(
                                                response.rect,
                                                Some(egui::Align::Center),
                                            );
                                        }
                                        if response.clicked() {
                                            activate = Some(index);
                                        }
                                    }
                                });
                        });
                    });
                if let Some(index) = activate {
                    self.apply_lsp_completion(index);
                    self.completion_view_index = None;
                } else {
                    self.completion_view_index = Some(selected);
                }
            } else {
                self.completion_view_index = None;
            }
        } else {
            self.completion_view_index = None;
        }

        if let Some(hover) = self.lsp.hover().map(str::to_owned) {
            let hover = format_hover_text(&hover, self.lsp.hover_definition());
            let hover_pos = self.hover_popup_anchor.map_or(popup_pos, |anchor| {
                Pos2::new(
                    (anchor.x + 14.0)
                        .clamp(screen.left(), (screen.right() - 440.0).max(screen.left())),
                    (anchor.y + 14.0)
                        .clamp(screen.top(), (screen.bottom() - 260.0).max(screen.top())),
                )
            });
            let popup = show_lsp_text(
                ctx,
                "lsp-hover",
                hover_pos,
                "Hover",
                &hover,
                self.hover_popup_offset,
                &mut self.syntax_highlighter,
                &self.palette,
            );
            self.hover_popup_rect = Some(popup.rect);
            self.hover_popup_offset = popup.offset;
            self.hover_popup_max_offset = popup.max_offset;
        } else {
            self.hover_popup_rect = None;
            self.hover_popup_anchor = None;
            self.hover_popup_offset = Vec2::ZERO;
            self.hover_popup_max_offset = Vec2::ZERO;
        }
        if let Some(signature) = self.lsp.signature_help().cloned() {
            let position = if self.lsp.completion_open() {
                Pos2::new(popup_pos.x, (cursor_y - 320.0).max(screen.top()))
            } else {
                popup_pos + Vec2::new(0.0, 8.0)
            };
            show_signature_help(
                ctx,
                position,
                &signature,
                &mut self.syntax_highlighter,
                &self.palette,
            );
        }
    }

    pub(super) fn refresh_syntax_cache(&mut self) {
        if let Some(receiver) = self.syntax_cache_receiver.as_ref() {
            let mut update = None;
            let mut disconnected = false;
            loop {
                match receiver.try_recv() {
                    Ok(candidate) => update = Some(candidate),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if let Some(update) = update {
                self.syntax_cache_in_flight = false;
                self.syntax_cache_receiver = None;
                self.syntax_stats.in_flight = self.syntax_stats.in_flight.saturating_sub(1);
                if update.source == self.lines.join("\n") {
                    match update.folds {
                        Ok(folds) => {
                            self.function_folds = folds
                                .into_iter()
                                .map(|(start, end)| FunctionFold { start, end })
                                .collect();
                        }
                        Err(error) => {
                            self.function_folds.clear();
                            self.status = format!("Function folding failed: {error}");
                        }
                    }
                    match update.spans {
                        Ok(spans) => {
                            self.syntax_spans = spans;
                        }
                        Err(error) => {
                            self.syntax_spans.clear();
                            self.status = format!("Syntax highlighting failed: {error}");
                        }
                    }
                    self.syntax_dirty = false;
                    self.syntax_stats.parsed_documents =
                        self.syntax_stats.parsed_documents.saturating_add(1);
                    self.syntax_stats.last_parse_ms = update.parse_ms;
                }
            } else if disconnected {
                self.syntax_cache_in_flight = false;
                self.syntax_cache_receiver = None;
                self.syntax_stats.in_flight = self.syntax_stats.in_flight.saturating_sub(1);
                self.syntax_dirty = true;
            }
        }

        if !self.syntax_dirty {
            return;
        }
        if let Some(ready) = self.syntax_refresh_ready
            && Instant::now() < ready
        {
            return;
        }
        self.syntax_refresh_ready = None;

        if self.is_large_document() {
            self.function_folds.clear();
            self.syntax_spans.clear();
            self.syntax_dirty = false;
            self.syntax_stats.skipped_large_documents =
                self.syntax_stats.skipped_large_documents.saturating_add(1);
            return;
        }

        if self.syntax_cache_in_flight {
            return;
        }

        let source = self.lines.join("\n");
        let path = self.tabs.active().file.clone();
        let workspace = self.workspace.root().map(Path::to_path_buf);
        let cache_path = syntax::syntax_cache_path(
            workspace.as_deref(),
            &syntax::syntax_cache_key(path.as_deref(), &source),
        );
        if let Some(cache_path) = cache_path.as_deref()
            && let Ok(bytes) = std::fs::read(cache_path)
            && let Ok(cache) =
                serde_json::from_slice::<(Vec<(usize, usize)>, Vec<Vec<HighlightSpan>>)>(&bytes)
        {
            self.function_folds = cache
                .0
                .into_iter()
                .map(|(start, end)| FunctionFold { start, end })
                .collect();
            self.syntax_spans = cache.1;
            self.syntax_dirty = false;
            self.syntax_stats.cache_hits = self.syntax_stats.cache_hits.saturating_add(1);
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.syntax_cache_receiver = Some(receiver);
        self.syntax_cache_in_flight = true;
        self.syntax_stats.in_flight = self.syntax_stats.in_flight.saturating_add(1);
        let cache_workspace = workspace.clone();
        thread::spawn(move || {
            let started = Instant::now();
            let mut highlighter = SyntaxHighlighter::default();
            let folds = highlighter.function_folds(path.as_deref(), &source);
            let spans = highlighter.highlight_path(path.as_deref(), &source);
            let parse_ms = started.elapsed().as_secs_f64() * 1000.0;
            if let (Ok(folds), Ok(spans)) = (&folds, &spans) {
                let cache_key = syntax::syntax_cache_key(path.as_deref(), &source);
                if let Some(cache_path) = cache_workspace
                    .as_deref()
                    .and_then(|root| syntax::syntax_cache_path(Some(root), &cache_key))
                {
                    if let Some(parent) = cache_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if let Ok(bytes) = serde_json::to_vec(&(folds, spans)) {
                        let _ = std::fs::write(cache_path, bytes);
                    }
                }
            }
            let _ = sender.send(SyntaxCacheUpdate {
                source,
                folds,
                spans,
                parse_ms,
            });
        });
    }

    pub(super) fn paint_editor(&mut self, ui: &egui::Ui, rect: Rect, ctx: &egui::Context) {
        self.refresh_syntax_cache();
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, self.palette.bg);
        let text_left = rect.left() + GUTTER_WIDTH;
        let text_top = rect.top() + 12.0;
        let line_height = self.editor_line_height();
        let char_width = self.editor_char_width();
        let visible_rows = ((rect.height() - 24.0).max(line_height) / line_height) as usize + 1;
        let font = FontId::monospace(self.editor_font_size());
        let wrapped = self.wrapped_lines(rect.width());
        let bracket_pair = matching_bracket_pair(&self.lines, self.cursor_position());
        let inlay_by_row: HashMap<u32, Vec<(usize, String)>> = if self.config.inlay_hints
            && !self.split_render_inactive
        {
            let mut grouped: HashMap<u32, Vec<(usize, String)>> = HashMap::new();
            let mut rows: Vec<usize> = self
                .lsp
                .inlay_hints()
                .iter()
                .map(|hint| hint.line as usize)
                .filter(|row| *row < self.lines.len())
                .collect();
            rows.sort_unstable();
            rows.dedup();
            for row in rows {
                grouped.insert(
                    row as u32,
                    row_inlay_hints(self.lsp.inlay_hints(), &self.lines, row),
                );
            }
            grouped
        } else {
            HashMap::new()
        };
        self.scroll_row = self.scroll_row.min(wrapped.len().saturating_sub(1));
        let owned_diagnostics;
        let pane_diagnostics: &[Diagnostic] = if let Some(path) = self.file.as_deref() {
            if self.lsp.active_path_matches(path) {
                self.lsp.diagnostics()
            } else {
                owned_diagnostics = self.lsp.diagnostics_for_path(path);
                &owned_diagnostics
            }
        } else {
            self.lsp.diagnostics()
        };
        for visual_row in self.scroll_row..(self.scroll_row + visible_rows).min(wrapped.len()) {
            let segment = wrapped[visual_row];
            let row = segment.row;
            let line = &self.lines[row];
            let line_char_len = line.chars().count();
            let segment_hints: Vec<(usize, String)> = if self.folded_functions.contains(&row) {
                Vec::new()
            } else {
                inlay_by_row
                    .get(&(row as u32))
                    .map(|hints| {
                        hints
                            .iter()
                            .filter(|(col, _)| {
                                *col >= segment.start_col
                                    && (*col < segment.end_col
                                        || (*col == segment.end_col
                                            && segment.end_col == line_char_len))
                            })
                            .map(|(col, text)| (col - segment.start_col, text.clone()))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let segment_hint_shift =
                |col: usize| inlay_shift_before(&segment_hints, col) as f32 * char_width;
            let scroll_col = if self.word_wrap { 0 } else { self.scroll_col };
            let display_x = |col: usize| {
                let column = visual_column(line, col)
                    .saturating_sub(visual_column(line, segment.start_col))
                    .saturating_sub(scroll_col);
                text_left
                    + 12.0
                    + column as f32 * char_width
                    + segment_hint_shift(col - segment.start_col)
            };
            let start_byte = self.byte_index(row, segment.start_col);
            let end_byte = self.byte_index(row, segment.end_col);
            let segment_text = &line[start_byte..end_byte];
            let y = text_top + (visual_row - self.scroll_row) as f32 * line_height;
            let line_rect = Rect::from_min_size(
                Pos2::new(rect.left(), y),
                Vec2::new(rect.width(), line_height),
            );
            let row_diagnostic = diagnostic_for_row(&pane_diagnostics, row);
            if row == self.row {
                painter.rect_filled(line_rect, 0.0, self.palette.surface);
                painter.rect_filled(
                    Rect::from_min_size(line_rect.min, Vec2::new(2.0, line_height)),
                    0.0,
                    self.palette.accent,
                );
            }
            if let Some((left, right)) = bracket_pair {
                for position in [left, right] {
                    if position.row == row
                        && position.col >= segment.start_col
                        && position.col < segment.end_col
                    {
                        let x = display_x(position.col);
                        painter.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(x, y),
                                Vec2::new(char_width, line_height),
                            ),
                            1.0,
                            self.palette.bracket_match,
                        );
                    }
                }
            }
            if let Some(diagnostic) = row_diagnostic {
                painter.rect_filled(line_rect, 0.0, diagnostic_background_color(diagnostic));
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(text_left - 4.0, y), Vec2::new(3.0, line_height)),
                    0.0,
                    diagnostic_color(diagnostic),
                );
            }
            if let Some((start, end)) = self.visual_line_range()
                && row >= start
                && row <= end
            {
                painter.rect_filled(line_rect, 0.0, self.palette.selection);
            } else if let Some((start, end)) = self.selection_range()
                && row >= start.row
                && row <= end.row
            {
                let selection_start = if row == start.row { start.col } else { 0 };
                let selection_end = if row == end.row {
                    end.col
                } else {
                    self.line_len(row)
                };
                let local_start = selection_start.max(segment.start_col);
                let local_end = selection_end.min(segment.end_col);
                if local_start < local_end {
                    let left = display_x(local_start);
                    let mut right = display_x(local_end);
                    if row < end.row && local_end == segment.end_col {
                        right += char_width;
                    }
                    painter.rect_filled(
                        Rect::from_min_max(Pos2::new(left, y), Pos2::new(right, y + line_height)),
                        0.0,
                        self.palette.selection,
                    );
                }
            }
            if self.search.open && !self.split_render_inactive {
                for (index, found) in self.search.matches.iter().enumerate() {
                    if found.start.row != row
                        || found.end.col <= segment.start_col
                        || found.start.col >= segment.end_col
                    {
                        continue;
                    }
                    let match_start = found.start.col.max(segment.start_col);
                    let match_end = found.end.col.min(segment.end_col);
                    let left = display_x(match_start);
                    let right = display_x(match_end);
                    painter.rect_filled(
                        Rect::from_min_max(Pos2::new(left, y), Pos2::new(right, y + line_height)),
                        0.0,
                        if self.search.current == Some(index) {
                            self.palette.search_current
                        } else {
                            self.palette.search_match
                        },
                    );
                }
            }
            if segment.start_col == 0 {
                if self.function_folds.iter().any(|fold| fold.start == row) {
                    let center = Pos2::new(rect.left() + 9.0, y + line_height * 0.5);
                    let points = if self.folded_functions.contains(&row) {
                        [
                            center + Vec2::new(-2.0, -4.0),
                            center + Vec2::new(2.0, 0.0),
                            center + Vec2::new(-2.0, 4.0),
                        ]
                    } else {
                        [
                            center + Vec2::new(-4.0, -2.0),
                            center + Vec2::new(0.0, 2.0),
                            center + Vec2::new(4.0, -2.0),
                        ]
                    };
                    painter.add(egui::Shape::line(
                        points.to_vec(),
                        Stroke::new(1.5, self.palette.muted),
                    ));
                }
                let number = format!("{:>4}", row + 1);
                painter.text(
                    Pos2::new(rect.left() + 19.0, y + 2.0),
                    Align2::LEFT_TOP,
                    number,
                    font.clone(),
                    if row == self.row {
                        self.palette.accent
                    } else {
                        row_diagnostic.map_or(self.palette.muted, diagnostic_color)
                    },
                );
            }
            let local_spans = self
                .syntax_spans
                .get(row)
                .into_iter()
                .flatten()
                .filter_map(|span| {
                    let start = span.start.max(segment.start_col);
                    let end = span.end.min(segment.end_col);
                    (start < end).then(|| HighlightSpan {
                        start: start - segment.start_col,
                        end: end - segment.start_col,
                        kind: span.kind,
                    })
                })
                .collect::<Vec<_>>();
            paint_code_line(
                &painter,
                segment_text,
                Pos2::new(text_left + 12.0, y + 2.0),
                &font,
                if self.word_wrap { 0 } else { self.scroll_col },
                &local_spans,
                &segment_hints,
                &self.palette,
                char_width,
            );
            if self.folded_functions.contains(&row)
                && segment.end_col == line_char_len
                && inline_diagnostic(&pane_diagnostics, segment, line_char_len).is_none()
            {
                let column = visual_column(line, segment.end_col)
                    .saturating_sub(visual_column(line, segment.start_col))
                    .saturating_sub(scroll_col);
                painter.text(
                    Pos2::new(
                        text_left + 12.0 + (column as f32 + 2.0) * char_width,
                        y + 2.0,
                    ),
                    Align2::LEFT_TOP,
                    "...",
                    font.clone(),
                    self.palette.muted,
                );
            }
            if let Some(diagnostic) =
                inline_diagnostic(&pane_diagnostics, segment, line_char_len)
            {
                let segment_width = visual_column(line, segment.end_col)
                    .saturating_sub(visual_column(line, segment.start_col))
                    .saturating_sub(scroll_col);
                let total_hint_shift = inlay_shift_before(&segment_hints, usize::MAX);
                let x = text_left
                    + 12.0
                    + (segment_width as f32 + total_hint_shift as f32 + 2.0) * char_width;
                paint_inline_diagnostic(
                    &painter,
                    diagnostic,
                    Pos2::new(x, y + 2.0),
                    rect.right() - 8.0,
                    &font,
                );
            }
            for diagnostic in pane_diagnostics.iter().filter(|diagnostic| {
                diagnostic.line as usize <= row && row <= diagnostic.end_line as usize
            }) {
                let diagnostic_start = if diagnostic.line as usize == row {
                    utf16_column_to_char_index(line, diagnostic.start)
                } else {
                    0
                };
                let diagnostic_end = if diagnostic.end_line as usize == row {
                    utf16_column_to_char_index(line, diagnostic.end)
                } else {
                    self.line_len(row)
                };
                let start_col = diagnostic_start.max(segment.start_col);
                let end_col = diagnostic_end.min(segment.end_col);
                if start_col >= end_col {
                    continue;
                }
                let left = display_x(start_col);
                let right = display_x(end_col);
                painter.line_segment(
                    [
                        Pos2::new(left, y + line_height - 2.0),
                        Pos2::new(right, y + line_height - 2.0),
                    ],
                    Stroke::new(1.5, diagnostic_color(diagnostic)),
                );
            }
        }

        if !self.split_render_inactive {
            let cursor_visual_row = self.visual_row_for_cursor(&wrapped);
            let segment = wrapped[cursor_visual_row];
            let cursor_visual_col = visual_column(&self.lines[self.row], self.col)
                .saturating_sub(visual_column(&self.lines[self.row], segment.start_col));
            let cursor_x = text_left
                + 12.0
                + (cursor_visual_col
                    .saturating_sub(if self.word_wrap { 0 } else { self.scroll_col }))
                    as f32
                    * char_width;
            let cursor_inlay_shift: usize = if self.config.inlay_hints
                && !self.folded_functions.contains(&self.row)
            {
                let line_len = self.lines[self.row].chars().count();
                row_inlay_hints(self.lsp.inlay_hints(), &self.lines, self.row)
                    .into_iter()
                    .filter(|(col, _)| {
                        *col >= segment.start_col
                            && (*col < segment.end_col
                                || (*col == segment.end_col && segment.end_col == line_len))
                    })
                    .filter(|(col, _)| *col < self.col)
                    .map(|(_, text)| text.chars().count())
                    .sum()
            } else {
                0
            };
            let cursor_x = cursor_x + cursor_inlay_shift as f32 * char_width;
            let cursor_y =
                text_top + cursor_visual_row.saturating_sub(self.scroll_row) as f32 * line_height;
            let blink = ((ctx.input(|input| input.time) * 2.0) as u64).is_multiple_of(2);
            if blink {
                if self.mode == Mode::Insert {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(cursor_x, cursor_y + 1.0),
                            Vec2::new(2.0, line_height - 2.0),
                        ),
                        0.0,
                        self.palette.insert,
                    );
                } else if self.mode == Mode::Normal || self.mode == Mode::VisualLine {
                    let cursor_rect = Rect::from_min_size(
                        Pos2::new(cursor_x, cursor_y + 1.0),
                        Vec2::new(char_width, line_height - 2.0),
                    );
                    painter.rect_filled(cursor_rect, 1.0, self.palette.accent);
                    if let Some(ch) = self.lines[self.row].chars().nth(self.col) {
                        painter.text(
                            Pos2::new(cursor_x, cursor_y + 2.0),
                            Align2::LEFT_TOP,
                            ch.to_string(),
                            font.clone(),
                            self.palette.bg,
                        );
                    }
                }
                for position in &self.extra_cursors {
                    let visual_row = wrapped
                        .iter()
                        .position(|segment| {
                            segment.row == position.row
                                && position.col >= segment.start_col
                                && (position.col < segment.end_col
                                    || segment.end_col == self.line_len(position.row))
                        })
                        .unwrap_or(cursor_visual_row);
                    let extra_segment = wrapped[visual_row];
                    let visual_col = visual_column(&self.lines[position.row], position.col)
                        .saturating_sub(visual_column(
                            &self.lines[position.row],
                            extra_segment.start_col,
                        ));
                    let extra_hint_shift: usize = if self.config.inlay_hints
                        && !self.folded_functions.contains(&position.row)
                    {
                        let extra_line_len = self.lines[position.row].chars().count();
                        row_inlay_hints(self.lsp.inlay_hints(), &self.lines, position.row)
                            .into_iter()
                            .filter(|(col, _)| {
                                *col >= extra_segment.start_col
                                    && (*col < extra_segment.end_col
                                        || (*col == extra_segment.end_col
                                            && extra_segment.end_col == extra_line_len))
                            })
                            .filter(|(col, _)| *col < position.col)
                            .map(|(_, text)| text.chars().count())
                            .sum()
                    } else {
                        0
                    };
                    let x = text_left
                        + 12.0
                        + (visual_col
                            .saturating_sub(if self.word_wrap { 0 } else { self.scroll_col })
                            as f32
                            + extra_hint_shift as f32)
                            * char_width;
                    let y =
                        text_top + visual_row.saturating_sub(self.scroll_row) as f32 * line_height;
                    if self.mode == Mode::Insert {
                        painter.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(x, y + 1.0),
                                Vec2::new(2.0, line_height - 2.0),
                            ),
                            0.0,
                            self.palette.insert,
                        );
                    } else {
                        painter.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(x, y + 1.0),
                                Vec2::new(char_width, line_height - 2.0),
                            ),
                            1.0,
                            self.palette.accent,
                        );
                    }
                }
            }
        }
    }
}
