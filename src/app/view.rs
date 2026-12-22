use super::*;
use super::layout::declaration_scopes;
use crate::app::editing::normalized_cursor_position;
use crate::settings::CursorStyle;
use std::{collections::HashMap, thread};

impl EditorApp {
    pub(super) fn show_editor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.config.vim_mode {
            self.mode = Mode::Insert;
        }
        if !self.split_render_inactive {
            self.refresh_syntax_cache(Some(ctx));
            self.reveal_folded_cursor();
            self.animate_scroll(ctx);
            if self.config.breadcrumbs {
                self.show_breadcrumbs(ui);
            }
        }
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.editor_widget_id = Some(response.id);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Editor")
        });
        let minimap_response = self.editor_minimap_rect(rect).map(|minimap| {
            ui.interact(
                minimap,
                egui::Id::unique(("editor_minimap", self.recovery_name.clone())),
                Sense::click_and_drag(),
            )
        });
        if let Some(minimap) = &minimap_response
            && (minimap.clicked() || minimap.dragged())
            && let Some(pos) = minimap.interact_pointer_pos()
        {
            self.scroll_to_minimap(pos.y, rect);
        }
        let pointer_in_minimap = ctx
            .input(|input| input.pointer.hover_pos())
            .zip(self.editor_minimap_rect(rect))
            .is_some_and(|(pos, minimap)| minimap.contains(pos));
        let clicked = response.clicked();
        let wrapped_for_hit = self.wrapped_lines(rect.width());
        let content_top = self.editor_content_top(rect, &wrapped_for_hit);
        let click_line_height = self.editor_line_height();
        let fold_row = response.interact_pointer_pos().and_then(|pos| {
            if pos.x < rect.left()
                || pos.x >= rect.left() + GUTTER_FOLD_WIDTH
                || pointer_in_minimap
                || pos.y < content_top
            {
                return None;
            }
            let visual_row = self.visual_row_at_y(
                pos.y,
                content_top,
                click_line_height,
                wrapped_for_hit.len(),
            )?;
            (visual_row < wrapped_for_hit.len())
                .then(|| self.wrapped_segment(&wrapped_for_hit, visual_row))
                .filter(|segment| segment.start_col == 0)
                .map(|segment| segment.row)
        });
        let clicked_fold = clicked && fold_row.is_some_and(|row| self.toggle_function_fold(row));
        let click_target = if clicked && !pointer_in_minimap {
            response.interact_pointer_pos().and_then(|pos| {
                if pos.y < content_top {
                    return None;
                }
                let visual_row = self.visual_row_at_y(
                    pos.y,
                    content_top,
                    click_line_height,
                    wrapped_for_hit.len(),
                )?;
                (visual_row < wrapped_for_hit.len())
                    .then(|| self.wrapped_segment(&wrapped_for_hit, visual_row).row)
                    .map(|row| (pos, row))
            })
        } else {
            None
        };
        let breakpoint_gutter_row = click_target
            .filter(|(pos, _)| {
                pos.x >= rect.left() + GUTTER_BREAKPOINT_LEFT
                    && pos.x < rect.left() + GUTTER_TEST_LEFT
            })
            .map(|(_, row)| row);
        let test_gutter_row = click_target
            .filter(|(pos, _)| {
                pos.x >= rect.left() + GUTTER_TEST_LEFT
                    && pos.x < rect.left() + GUTTER_NUMBER_LEFT
            })
            .map(|(_, row)| row);
        let lens_click = click_target.and_then(|(pos, row)| {
            let minimap_width = self
                .editor_minimap_rect(rect)
                .map_or(0.0, |minimap| minimap.width());
            let lens_right = rect.right() - minimap_width - 8.0;
            let lens_left = lens_right - 84.0;
            if pos.x < lens_left || pos.x > lens_right {
                return None;
            }
            let path = self.file.as_deref()?;
            self.test_has_test_at_line(path, row + 1)
                .then(|| (row, pos.x > lens_right - 42.0))
        });
        let ctrl_pressed = ctx.input(|input| input.modifiers.ctrl);
        let code_lens_click = if clicked && !pointer_in_minimap {
            click_target.and_then(|(pos, row)| self.code_lens_at_pointer(rect, row, pos))
        } else {
            None
        };
        let link_click = if clicked && ctrl_pressed && !pointer_in_minimap {
            click_target.and_then(|(pos, _)| {
                if pos.x < rect.left() + self.editor_gutter_width() {
                    return None;
                }
                let cursor = self.cursor_from_pointer(pos, rect);
                self.document_link_at(cursor)
            })
        } else {
            None
        };
        if let Some(row) = breakpoint_gutter_row
            && let Some(path) = self.file.clone()
        {
            let edit = ctx.input(|input| input.modifiers.alt || input.modifiers.ctrl);
            self.debug_toggle_breakpoint_at_line(&path, row + 1, edit);
        }
        if let Some(row) = test_gutter_row
            && let Some(path) = self.file.clone()
        {
            let debug = ctx.input(|input| input.modifiers.alt || input.modifiers.ctrl);
            self.test_gutter_click(&path, row, debug);
        }
        if let Some((row, debug)) = lens_click
            && let Some(path) = self.file.clone()
        {
            self.test_gutter_click(&path, row, debug);
        }
        if let Some(lens) = &code_lens_click {
            self.execute_code_lens(lens);
        }
        if let Some(link) = &link_click {
            self.open_document_link(link);
        }
        let clicked_editor_decor = breakpoint_gutter_row.is_some()
            || test_gutter_row.is_some()
            || lens_click.is_some()
            || code_lens_click.is_some()
            || link_click.is_some();
        if response.drag_started() && !pointer_in_minimap {
            response.request_focus();
            if let Some(pos) = response.interact_pointer_pos() {
                if ctx.input(|input| input.modifiers.alt) {
                    self.set_cursor_from_pointer(pos, rect);
                    self.begin_box_selection();
                } else {
                    self.box_selection = None;
                    self.begin_mouse_selection(pos, rect);
                }
            }
        } else if response.dragged() && !pointer_in_minimap {
            if let Some(pos) = response.interact_pointer_pos() {
                if self.box_selection.is_some() {
                    let cursor = normalized_cursor_position(
                        self.cursor_from_pointer(pos, rect),
                        &self.lines,
                        self.mode,
                    );
                    self.extend_box_selection_to(cursor);
                } else {
                    self.extend_mouse_selection(pos, rect);
                }
            }
        } else if clicked && !clicked_fold && !clicked_editor_decor && !pointer_in_minimap {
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
                    self.box_selection = None;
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

        let wheel = self.wheel_scroll_delta(ctx, response.hovered(), rect.height());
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
            && !self.extensions_ui.open
            && self.extensions_ui.review.is_none()
            && !self.extensions_bridge.dialog_active(&self.extensions)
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
        let mut menu_inline = None;
        let mut menu_attach_file = false;
        let mut menu_attach_diagnostics = false;
        let mut menu_attach_diff = false;
        let mut menu_attach_failures = false;
        let menu_extension_items = self.extension_menu_items("editor/context");
        let mut menu_extension_command: Option<(String, String)> = None;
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
            ui.separator();
            ui.menu_button("AI", |ui| {
                let actions = [
                    (
                        crate::ai::assist::InlineActionKind::ExplainSelection,
                        if has_selection { "Explain selection" } else { "Explain symbol at cursor" },
                    ),
                    (
                        crate::ai::assist::InlineActionKind::RefactorSelection,
                        "Refactor selection",
                    ),
                    (
                        crate::ai::assist::InlineActionKind::FixDiagnostic,
                        "Fix diagnostic",
                    ),
                    (
                        crate::ai::assist::InlineActionKind::GenerateTests,
                        "Generate tests",
                    ),
                    (
                        crate::ai::assist::InlineActionKind::DocumentSymbol,
                        "Document symbol",
                    ),
                ];
                for (kind, label) in actions {
                    if ui.button(label).clicked() {
                        menu_inline = Some(kind);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Attach current file to AI context").clicked() {
                    menu_attach_file = true;
                    ui.close();
                }
                if ui.button("Attach diagnostics to AI context").clicked() {
                    menu_attach_diagnostics = true;
                    ui.close();
                }
                if ui.button("Attach Git diff to AI context").clicked() {
                    menu_attach_diff = true;
                    ui.close();
                }
                if ui.button("Attach test failures to AI context").clicked() {
                    menu_attach_failures = true;
                    ui.close();
                }
            });
            if !menu_extension_items.is_empty() {
                ui.separator();
                for item in &menu_extension_items {
                    if ui.button(&item.label).clicked() {
                        menu_extension_command =
                            Some((item.extension_id.clone(), item.command.clone()));
                        ui.close();
                    }
                }
            }
        });
        if let Some((extension_id, command)) = menu_extension_command {
            self.dispatch_extension_command(&extension_id, &command);
        }
        if let Some(kind) = menu_inline {
            self.ai_chat.open = true;
            self.ai_inline_action(kind);
        }
        if menu_attach_file {
            self.ai_attach_current_file();
        }
        if menu_attach_diagnostics {
            self.ai_attach_diagnostics();
        }
        if menu_attach_diff {
            self.ai_attach_git_diff(false, None);
        }
        if menu_attach_failures {
            self.ai_attach_test_failures();
        }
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
            && pos.x >= rect.left() + self.editor_gutter_width()
            && !pointer_in_minimap
            && self
                .editor_minimap_rect(rect)
                .is_none_or(|minimap| !minimap.contains(pos))
            && let hit_wrapped = self.wrapped_lines(rect.width())
            && let hit_top = self.editor_content_top(rect, &hit_wrapped)
            && self
                .visual_row_at_y(
                    pos.y,
                    hit_top,
                    self.editor_line_height(),
                    hit_wrapped.len(),
                )
                .is_some_and(|row| row < hit_wrapped.len())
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
        let hover_time = ctx.input(|input| input.time);
        self.update_mouse_hover(hover_target, hover_anchor, hover_time);
        self.debug_update_hover(hover_target, self.mouse_hover_started_at, hover_time);
        if self.mouse_hover_target.is_some()
            && !self.mouse_hover_requested
            && let Some(started_at) = self.mouse_hover_started_at
        {
            let remaining = (started_at + 0.45 - hover_time).max(0.0);
            ctx.request_repaint_after(Duration::from_secs_f64(remaining));
        }
        if cursor_moved || self.cursor_follow_pending {
            self.ensure_cursor_visible(rect);
            self.cursor_follow_pending = false;
        }
        self.paint_editor(ui, rect, ctx);
        self.paint_ai_ghost_completion(ui, rect);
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
            || self.extensions_ui.open
            || self.extensions_ui.review.is_some()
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
        let cursor_segment = self.wrapped_segment(&wrapped, cursor_visual_row);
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
            + self.editor_code_left_offset()
            + (cursor_column.saturating_sub(if self.word_wrap { 0 } else { self.scroll_col })
                as f32
                + cursor_hint_shift as f32)
                * char_width;
        let sticky_offset =
            self.editor_sticky_rows(&wrapped, self.scroll_row).len() as f32 * line_height;
        let cursor_y = rect.top()
            + 12.0
            + sticky_offset
            + (cursor_visual_row as f32 - self.display_scroll_row) * line_height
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
                                            .sense(egui::Sense::click()),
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
        } else if let Some(hover) = self.debug.hover_text() {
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
                "debug-hover",
                hover_pos,
                "Debug",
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

    pub(super) fn show_breadcrumbs(&mut self, ui: &mut egui::Ui) {
        let file_label = self
            .file
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned());
        let path_crumbs = self.file_path_crumbs();
        let mut symbol_crumbs = self.breadcrumb_symbol_items();
        if symbol_crumbs.is_empty() {
            symbol_crumbs = declaration_scopes(&self.lines, self.row)
                .into_iter()
                .map(|scope| (scope.row, scope.label))
                .collect();
        }
        let mut clicked_row = None;
        let mut reveal_target = None;
        let palette = self.palette;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), BREADCRUMB_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let bar_rect = ui.max_rect();
                ui.painter().rect_filled(bar_rect, 0.0, palette.panel);
                ui.painter().line_segment(
                    [bar_rect.left_bottom(), bar_rect.right_bottom()],
                    egui::Stroke::new(1.0, palette.border),
                );
                ui.spacing_mut().item_spacing.x = 4.0;
                let mut first = true;
                let separator = |ui: &mut egui::Ui, first: &mut bool| {
                    if !*first {
                        ui.label(
                            RichText::new("›")
                                .color(palette.muted)
                                .size(12.0),
                        );
                    }
                    *first = false;
                };
                for (path, label) in &path_crumbs {
                    separator(ui, &mut first);
                    let button = ui.add(
                        egui::Button::new(
                            RichText::new(label).color(palette.muted).size(12.0),
                        )
                        .frame(false),
                    );
                    if button.clicked() {
                        reveal_target = Some(path.clone());
                    }
                }
                separator(ui, &mut first);
                let file_button = ui.add(
                    egui::Button::new(
                        RichText::new(&file_label)
                            .color(if symbol_crumbs.is_empty() {
                                palette.text
                            } else {
                                palette.muted
                            })
                            .size(12.0),
                    )
                    .frame(false),
                );
                if file_button.clicked()
                    && let Some(file) = self.file.clone()
                {
                    reveal_target = Some(file);
                }
                let last_symbol = symbol_crumbs.len().saturating_sub(1);
                for (index, (row, label)) in symbol_crumbs.iter().enumerate() {
                    separator(ui, &mut first);
                    let color = if index == last_symbol {
                        palette.text
                    } else {
                        palette.muted
                    };
                    let button = ui.add(
                        egui::Button::new(RichText::new(label).color(color).size(12.0))
                            .frame(false),
                    );
                    if button.clicked() {
                        clicked_row = Some(*row);
                    }
                }
            },
        );
        if let Some(path) = reveal_target {
            self.explorer.reveal_path(&self.workspace, &path);
            self.explorer.expand_root(&self.workspace_root_or_parent(&path));
            self.status = format!("Revealed {}", path.display());
        }
        if let Some(row) = clicked_row {
            self.clear_extra_cursors();
            self.selection_anchor = None;
            self.box_selection = None;
            self.extra_selections.clear();
            self.row = row.min(self.lines.len().saturating_sub(1));
            self.col = 0;
            self.clamp_cursor();
            self.cursor_follow_pending = true;
            self.status = format!("Jumped to line {}", self.row + 1);
        }
    }

    fn workspace_root_or_parent(&self, path: &Path) -> PathBuf {
        let roots = self.workspace.roots();
        roots
            .iter()
            .find(|root| path.starts_with(root))
            .cloned()
            .or_else(|| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| path.to_path_buf())
    }

    pub(super) fn refresh_syntax_cache(&mut self, ctx: Option<&egui::Context>) {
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
            if let Some(ctx) = ctx {
                ctx.request_repaint_after(ready.saturating_duration_since(Instant::now()));
            }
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
        let grammars = self.extensions.loaded_grammars(self.workspace_trusted());
        let grammar_fingerprint = path
            .as_deref()
            .and_then(|path| crate::extensions::extension_grammar_for_path(&grammars, path))
            .map(|grammar| grammar.fingerprint.clone())
            .unwrap_or_default();
        let cache_key = syntax::syntax_cache_key_with_grammar(
            path.as_deref(),
            &source,
            &grammar_fingerprint,
        );
        let cache_path = syntax::syntax_cache_path(workspace.as_deref(), &cache_key);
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
        let repaint_context = ctx.cloned();
        thread::spawn(move || {
            let started = Instant::now();
            let mut highlighter = SyntaxHighlighter::default();
            highlighter.set_extension_grammars(grammars);
            let folds = highlighter.function_folds(path.as_deref(), &source);
            let spans = highlighter.highlight_path(path.as_deref(), &source);
            let parse_ms = started.elapsed().as_secs_f64() * 1000.0;
            if let (Ok(folds), Ok(spans)) = (&folds, &spans) {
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
            if let Some(ctx) = repaint_context {
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn paint_editor(&mut self, ui: &egui::Ui, rect: Rect, ctx: &egui::Context) {
        self.refresh_syntax_cache(Some(ctx));
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, self.palette.bg);
        let text_left = rect.left() + self.editor_gutter_width();
        let line_height = self.editor_line_height();
        let char_width = self.editor_char_width();
        let line_number_right =
            rect.left() + GUTTER_NUMBER_LEFT + self.editor_gutter_digits() as f32 * char_width;
        let font = FontId::monospace(self.editor_font_size());
        let wrapped = self.wrapped_lines(rect.width());
        let max_scroll = wrapped
            .len()
            .saturating_sub(visible_editor_rows_for(rect.height(), line_height));
        if self.scroll_row > max_scroll {
            self.scroll_row = max_scroll;
            self.wheel_scroll_remainder = 0.0;
        }
        if self.display_scroll_row > max_scroll as f32 {
            self.display_scroll_row = max_scroll as f32;
        }
        let minimap_rect = self.editor_minimap_rect(rect);
        let minimap_width = minimap_rect.map_or(0.0, |minimap| minimap.width());
        let sticky_rows = self.editor_sticky_rows(&wrapped, self.scroll_row);
        let sticky_height = sticky_rows.len() as f32 * line_height;
        let text_top = rect.top() + 12.0 + sticky_height;
        let visible_rows =
            (((rect.height() - 24.0 - sticky_height).max(line_height)) / line_height) as usize + 2;
        let display_scroll = self.display_scroll_row;
        let bracket_pair = matching_bracket_pair(&self.lines, self.cursor_position());
        let active_folds = self.active_folds();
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
        let large_document = self.large_document_mode;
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
        let pane_js_decorations = self.active_js_decorations();
        let document_highlights = if self.split_render_inactive {
            Vec::new()
        } else {
            self.lsp.document_highlights().to_vec()
        };
        let start_visual = if wrapped.is_empty() {
            0
        } else {
            (display_scroll.floor().max(0.0) as usize).min(wrapped.len() - 1)
        };
        let visible_end = (start_visual + visible_rows).min(wrapped.len());
        let rainbow_colors: HashMap<usize, Vec<Option<Color32>>> =
            if self.config.rainbow_brackets
                && !self.split_render_inactive
                && self.lines.len() <= 20_000
                && !wrapped.is_empty()
            {
                let first_row = self
                    .wrapped_segment(&wrapped, start_visual.min(wrapped.len() - 1))
                    .row;
                let last_row = self
                    .wrapped_segment(&wrapped, visible_end.saturating_sub(1))
                    .row;
                bracket_color_map(&self.lines, first_row, last_row, &self.palette)
            } else {
                HashMap::new()
            };
        let scope_rows = if self.config.highlight_current_scope
            && !self.split_render_inactive
            && !large_document
        {
            super::editing_tools::enclosing_scope(&self.lines, self.cursor_position())
                .map(|(start, end)| (start.row.min(end.row), start.row.max(end.row)))
        } else {
            None
        };
        let search_editor_matches = if !self.split_render_inactive {
            self.search_editor_matches_for(self.file.as_deref(), &self.lines)
        } else {
            Vec::new()
        };
        let active_path = self.file.clone();
        let file_breakpoints: Vec<(usize, bool, bool, bool, bool, bool)> = active_path
            .as_deref()
            .map(|path| {
                self.debug
                    .breakpoints
                    .source
                    .iter()
                    .filter(|breakpoint| crate::debug::same_path(&breakpoint.path, path))
                    .map(|breakpoint| {
                        (
                            breakpoint.line,
                            breakpoint.enabled,
                            breakpoint.verified,
                            breakpoint.is_logpoint(),
                            breakpoint.is_conditional(),
                            breakpoint.is_hit_count(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut line_test_status: HashMap<usize, crate::testing::TestStatus> = HashMap::new();
        if let Some(path) = active_path.as_deref() {
            for test in &self.test_manager.tests {
                if crate::debug::same_path(&test.file, path) {
                    let status = self
                        .test_manager
                        .result_for(&test.id)
                        .map(|result| result.status)
                        .unwrap_or(crate::testing::TestStatus::NotRun);
                    line_test_status
                        .entry(test.line)
                        .and_modify(|existing| *existing = aggregate_test_status(*existing, status))
                        .or_insert(status);
                }
            }
        }
        let coverage_status_by_line: HashMap<usize, crate::testing::CoverageStatus> = active_path
            .as_deref()
            .and_then(|path| self.test_manager.coverage.file(path))
            .map(|file| {
                file.lines
                    .keys()
                    .map(|line| (*line, file.status(*line)))
                    .collect()
            })
            .unwrap_or_default();
        let debug_stop_line = if self.debug.is_paused() {
            active_path.as_deref().and_then(|path| {
                self.debug
                    .selected_frame()
                    .filter(|frame| {
                        frame
                            .source
                            .as_deref()
                            .is_some_and(|source| crate::debug::same_path(source, path))
                    })
                    .map(|frame| frame.line)
            })
        } else {
            None
        };
        let lens_font = FontId::proportional(10.5);
        {
            let ruler_right = rect.right() - minimap_width;
            let ruler_scroll = if self.word_wrap { 0 } else { self.scroll_col };
            for column in self.config.ruler_columns_for_path(self.file.as_deref()) {
                let x = text_left
                    + 12.0
                    + (column.saturating_sub(ruler_scroll)) as f32 * char_width;
                if x >= text_left + 12.0 && x < ruler_right {
                    painter.line_segment(
                        [Pos2::new(x, text_top), Pos2::new(x, rect.bottom())],
                        Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(
                                self.palette.border.r(),
                                self.palette.border.g(),
                                self.palette.border.b(),
                                140,
                            ),
                        ),
                    );
                }
            }
        }
        for visual_row in start_visual..visible_end {
            let segment = self.wrapped_segment(&wrapped, visual_row);
            let row = segment.row;
            let line = &self.lines[row];
            let line_char_len = line.chars().count();
            let row_semantic_colors = self.semantic_colors_for_row(row);
            let row_document_links = self.document_links_on_row(row);
            let row_code_lenses = self.code_lens_items_on_row(row);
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
            let y = text_top + (visual_row as f32 - display_scroll) * line_height;
            let line_rect = Rect::from_min_size(
                Pos2::new(rect.left(), y),
                Vec2::new(rect.width(), line_height),
            );
            let row_diagnostic = diagnostic_for_row(&pane_diagnostics, row);
            if self.config.indent_guides && segment.start_col == 0 && !line.trim().is_empty() {
                let indent_size = self.active_tab_size().max(1);
                let mut leading_cols = 0usize;
                for ch in line.chars() {
                    match ch {
                        ' ' => leading_cols += 1,
                        '\t' => {
                            leading_cols += indent_size - (leading_cols % indent_size);
                        }
                        _ => break,
                    }
                }
                let guide_right = rect.right() - minimap_width;
                let mut guide_col = 0usize;
                while guide_col < leading_cols {
                    let x = text_left
                        + 12.0
                        + (guide_col.saturating_sub(scroll_col)) as f32 * char_width;
                    if x >= text_left + 12.0 && x < guide_right {
                        painter.line_segment(
                            [Pos2::new(x, y), Pos2::new(x, y + line_height)],
                            Stroke::new(1.0, self.palette.border),
                        );
                    }
                    guide_col += indent_size;
                }
            }
            if let Some((scope_start, scope_end)) = scope_rows
                && row >= scope_start
                && row <= scope_end
                && row != self.row
            {
                painter.rect_filled(
                    line_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(
                        self.palette.accent.r(),
                        self.palette.accent.g(),
                        self.palette.accent.b(),
                        16,
                    ),
                );
            }
            for (style, range, _hover) in &pane_js_decorations {
                if range.start_line as usize > row || row > range.end_line as usize {
                    continue;
                }
                let background = super::extensions_providers::js_decoration_color(&style.background);
                let whole_line = style.whole_line;
                let raw_start = if range.start_line as usize == row {
                    utf16_column_to_char_index(line, range.start_character)
                } else {
                    0
                };
                let raw_end = if range.end_line as usize == row {
                    utf16_column_to_char_index(line, range.end_character)
                } else {
                    line_char_len
                };
                if background.is_some() && (whole_line || raw_start < raw_end) {
                    let deco_rect = if whole_line {
                        line_rect
                    } else {
                        let start = raw_start.max(segment.start_col);
                        let end = raw_end.min(segment.end_col);
                        if start >= end {
                            continue;
                        }
                        Rect::from_min_max(
                            Pos2::new(display_x(start), y + 1.0),
                            Pos2::new(display_x(end), y + line_height - 1.0),
                        )
                    };
                    painter.rect_filled(deco_rect, 1.0, background.unwrap_or(self.palette.muted));
                }
                let border_color = super::extensions_providers::js_decoration_color(&style.border_color)
                    .or_else(|| super::extensions_providers::js_decoration_color(&style.border));
                if let Some(border_color) = border_color
                    && !whole_line
                    && raw_start < raw_end
                {
                    let start = raw_start.max(segment.start_col);
                    let end = raw_end.min(segment.end_col);
                    if start < end && style.border.eq_ignore_ascii_case("border") {
                        let deco_rect = Rect::from_min_max(
                            Pos2::new(display_x(start), y + 1.0),
                            Pos2::new(display_x(end), y + line_height - 1.0),
                        );
                        painter.rect_stroke(
                            deco_rect,
                            1.0,
                            Stroke::new(1.0, border_color),
                            egui::StrokeKind::Inside,
                        );
                    } else if start < end {
                        let left = display_x(start);
                        let right = display_x(end);
                        if style.border.eq_ignore_ascii_case("underline") {
                            painter.line_segment(
                                [Pos2::new(left, y + line_height - 2.0), Pos2::new(right, y + line_height - 2.0)],
                                Stroke::new(1.0, border_color),
                            );
                        }
                    }
                }
                if style.whole_line && let Some(border_color) = border_color {
                    painter.line_segment(
                        [Pos2::new(line_rect.left(), y), Pos2::new(line_rect.right(), y)],
                        Stroke::new(1.0, border_color),
                    );
                }
            }
            if row == self.row {
                painter.rect_filled(line_rect, 0.0, self.palette.surface);
                painter.rect_filled(
                    Rect::from_min_size(line_rect.min, Vec2::new(2.0, line_height)),
                    0.0,
                    self.palette.accent,
                );
            }
            if let Some(coverage) = coverage_status_by_line.get(&(row + 1)) {
                let (color, alpha) = match coverage {
                    crate::testing::CoverageStatus::Covered => (self.palette.insert, 26),
                    crate::testing::CoverageStatus::Partial => (self.palette.warning, 40),
                    crate::testing::CoverageStatus::Uncovered => (self.palette.error, 48),
                    crate::testing::CoverageStatus::None => (self.palette.muted, 0),
                };
                if alpha > 0 {
                    painter.rect_filled(
                        line_rect,
                        0.0,
                        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha),
                    );
                }
            }
            if debug_stop_line == Some(row + 1) {
                painter.rect_filled(
                    line_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(
                        self.palette.accent.r(),
                        self.palette.accent.g(),
                        self.palette.accent.b(),
                        22,
                    ),
                );
                painter.rect_filled(
                    Rect::from_min_size(line_rect.min, Vec2::new(3.0, line_height)),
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
                painter.rect_filled(line_rect, 0.0, diagnostic_background_color(diagnostic, &self.palette));
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(text_left - 4.0, y), Vec2::new(3.0, line_height)),
                    0.0,
                    diagnostic_color_for(diagnostic, &self.palette),
                );
            }
            for highlight in &document_highlights {
                let start_row = highlight.start.line as usize;
                let end_row = highlight.end.line as usize;
                if row < start_row || row > end_row {
                    continue;
                }
                let raw_start = if row == start_row {
                    utf16_column_to_char_index(line, highlight.start.character)
                } else {
                    0
                };
                let raw_end = if row == end_row {
                    utf16_column_to_char_index(line, highlight.end.character).max(raw_start + 1)
                } else {
                    line_char_len.max(1)
                };
                if raw_end <= segment.start_col || raw_start >= segment.end_col {
                    continue;
                }
                let highlight_start = raw_start.max(segment.start_col);
                let highlight_end = raw_end.min(segment.end_col).max(highlight_start + 1);
                let base = match highlight.kind {
                    2 => self.palette.insert,
                    3 => self.palette.warning,
                    _ => self.palette.accent,
                };
                let alpha = match highlight.kind {
                    2 => 42,
                    3 => 54,
                    _ => 58,
                };
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(display_x(highlight_start), y + 1.0),
                        Pos2::new(display_x(highlight_end), y + line_height - 1.0),
                    ),
                    1.0,
                    Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha),
                );
            }
            let mut whitespace_selection: Vec<(usize, usize)> = Vec::new();
            if let Some((start, end)) = self.visual_line_range()
                && row >= start
                && row <= end
            {
                whitespace_selection.push((0, line_char_len));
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
                    whitespace_selection.push((
                        local_start - segment.start_col,
                        local_end - segment.start_col,
                    ));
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
            let mut additional_selections = self.box_selection_ranges();
            additional_selections.extend(self.extra_selections.iter().copied());
            for (start, end) in additional_selections {
                let (start, end) = if start <= end {
                    (start, end)
                } else {
                    (end, start)
                };
                if row < start.row || row > end.row || start == end {
                    continue;
                }
                let selection_start = if row == start.row { start.col } else { 0 };
                let selection_end = if row == end.row {
                    end.col
                } else {
                    self.line_len(row)
                };
                let local_start = selection_start.max(segment.start_col);
                let local_end = selection_end.min(segment.end_col);
                if local_start < local_end {
                    whitespace_selection.push((
                        local_start - segment.start_col,
                        local_end - segment.start_col,
                    ));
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
            if !search_editor_matches.is_empty() {
                for found in &search_editor_matches {
                    let touches_row = if found.start.row == found.end.row {
                        found.start.row == row
                    } else {
                        row >= found.start.row && row <= found.end.row
                    };
                    if !touches_row {
                        continue;
                    }
                    let raw_start = if row == found.start.row { found.start.col } else { 0 };
                    let raw_end = if row == found.end.row {
                        found.end.col
                    } else {
                        line.chars().count().max(1)
                    };
                    if raw_end <= segment.start_col || raw_start >= segment.end_col {
                        continue;
                    }
                    let match_start = raw_start.max(segment.start_col);
                    let match_end = raw_end.min(segment.end_col).max(match_start + 1);
                    let left = display_x(match_start);
                    let right = display_x(match_end.min(segment.end_col.max(match_start + 1)));
                    painter.rect_filled(
                        Rect::from_min_max(Pos2::new(left, y), Pos2::new(right, y + line_height)),
                        0.0,
                        self.palette.search_match,
                    );
                }
            }
            if segment.start_col == 0 {
                if active_folds.iter().any(|fold| fold.start == row) {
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
                if let Some(&(_, enabled, verified, logpoint, conditional, hit_count)) =
                    file_breakpoints.iter().find(|breakpoint| breakpoint.0 == row + 1)
                {
                    let color = if !enabled {
                        self.palette.muted
                    } else if logpoint {
                        self.palette.accent
                    } else if verified {
                        self.palette.error
                    } else {
                        self.palette.warning
                    };
                    let center = Pos2::new(
                        rect.left() + (GUTTER_BREAKPOINT_LEFT + GUTTER_TEST_LEFT) * 0.5,
                        y + line_height * 0.5,
                    );
                    if logpoint {
                        let radius = 4.5;
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                center + Vec2::new(0.0, -radius),
                                center + Vec2::new(radius, 0.0),
                                center + Vec2::new(0.0, radius),
                                center + Vec2::new(-radius, 0.0),
                            ],
                            color,
                            Stroke::NONE,
                        ));
                    } else if !enabled || !verified {
                        painter.circle_stroke(center, 4.0, Stroke::new(1.5, color));
                    } else {
                        painter.circle_filled(center, 4.0, color);
                    }
                    if (conditional || hit_count) && enabled && !logpoint {
                        painter.circle_filled(center, 1.5, self.palette.bg);
                    }
                }
                if let Some(status) = line_test_status.get(&(row + 1)) {
                    let color = match status {
                        crate::testing::TestStatus::Passed => self.palette.insert,
                        crate::testing::TestStatus::Failed
                        | crate::testing::TestStatus::Errored => self.palette.error,
                        crate::testing::TestStatus::Running => self.palette.accent,
                        crate::testing::TestStatus::Skipped => self.palette.warning,
                        crate::testing::TestStatus::NotRun => self.palette.muted,
                    };
                    let center = Pos2::new(
                        rect.left() + (GUTTER_TEST_LEFT + GUTTER_NUMBER_LEFT) * 0.5,
                        y + line_height * 0.5,
                    );
                    if matches!(
                        status,
                        crate::testing::TestStatus::NotRun | crate::testing::TestStatus::Skipped
                    ) {
                        painter.circle_stroke(center, 3.0, Stroke::new(1.2, color));
                    } else {
                        painter.circle_filled(center, 3.2, color);
                    }
                }
                let number = (row + 1).to_string();
                painter.text(
                    Pos2::new(line_number_right, y + 2.0),
                    Align2::RIGHT_TOP,
                    number,
                    font.clone(),
                    if row == self.row {
                        self.palette.accent
                    } else {
                        row_diagnostic.map_or(self.palette.muted, |diagnostic| diagnostic_color_for(diagnostic, &self.palette))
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
            let rainbow_slice = rainbow_colors.get(&row).and_then(|colors| {
                (segment.end_col <= colors.len())
                    .then(|| colors[segment.start_col..segment.end_col].to_vec())
            });
            let semantic_slice = row_semantic_colors.as_ref().and_then(|colors| {
                (segment.end_col <= colors.len())
                    .then(|| colors[segment.start_col..segment.end_col].to_vec())
            });
            let char_colors: Option<Vec<Option<Color32>>> =
                match (rainbow_slice, semantic_slice) {
                    (None, None) => None,
                    (Some(colors), None) | (None, Some(colors)) => Some(colors),
                    (Some(mut colors), Some(semantic)) => {
                        for (index, color) in semantic.into_iter().enumerate() {
                            if colors[index].is_none() {
                                colors[index] = color;
                            }
                        }
                        Some(colors)
                    }
                };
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
                self.config.render_whitespace,
                &whitespace_selection,
                char_colors.as_deref(),
                (self.config.render_line_endings
                    && segment.end_col == line_char_len
                    && !self.folded_functions.contains(&row))
                .then_some(self.line_ending),
            );
            for (style, range, _hover) in &pane_js_decorations {
                if range.start_line as usize > row || row > range.end_line as usize {
                    continue;
                }
                if !style.before.is_empty() && range.start_line as usize == row {
                    let col = utf16_column_to_char_index(line, range.start_character)
                        .clamp(segment.start_col, segment.end_col);
                    painter.text(
                        Pos2::new(display_x(col), y + 2.0),
                        Align2::RIGHT_BOTTOM,
                        &style.before,
                        font.clone(),
                        self.palette.muted,
                    );
                }
                if !style.after.is_empty() && range.end_line as usize == row {
                    let col = utf16_column_to_char_index(line, range.end_character)
                        .clamp(segment.start_col, segment.end_col);
                    painter.text(
                        Pos2::new(display_x(col) + char_width, y + 2.0),
                        Align2::LEFT_TOP,
                        &style.after,
                        font.clone(),
                        self.palette.muted,
                    );
                }
            }
            for link in &row_document_links {
                let raw_start = if link.start.line as usize == row {
                    utf16_column_to_char_index(line, link.start.character)
                } else {
                    0
                };
                let raw_end = if link.end.line as usize == row {
                    utf16_column_to_char_index(line, link.end.character)
                } else {
                    line_char_len
                };
                let start = raw_start.max(segment.start_col);
                let end = raw_end.min(segment.end_col);
                if start >= end {
                    continue;
                }
                let left = display_x(start);
                let right = display_x(end);
                painter.line_segment(
                    [
                        Pos2::new(left, y + line_height - 2.5),
                        Pos2::new(right, y + line_height - 2.5),
                    ],
                    Stroke::new(1.0, self.palette.accent),
                );
            }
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
            if debug_stop_line == Some(row + 1)
                && !self.split_render_inactive
                && segment.end_col == line_char_len
                && let Some(path) = active_path.as_deref()
            {
                let values = self.debug.inline_values_for(path, row + 1);
                if !values.is_empty() {
                    let segment_width = visual_column(line, segment.end_col)
                        .saturating_sub(visual_column(line, segment.start_col))
                        .saturating_sub(scroll_col);
                    let total_hint_shift = inlay_shift_before(&segment_hints, usize::MAX);
                    let x = text_left
                        + 12.0
                        + (segment_width as f32 + total_hint_shift as f32 + 1.5) * char_width;
                    let text = format!("  {}", values.join("  "));
                    let galley = painter.layout_no_wrap(text, font.clone(), self.palette.accent);
                    let pill = Rect::from_min_size(Pos2::new(x, y + 2.0), galley.size())
                        .expand2(Vec2::splat(2.0));
                    painter.rect_filled(pill, 3.0, self.palette.panel);
                    painter.rect_stroke(
                        pill,
                        3.0,
                        Stroke::new(1.0, self.palette.border),
                        egui::StrokeKind::Inside,
                    );
                    painter.galley(Pos2::new(x, y + 2.0), galley, self.palette.accent);
                }
            }
            if segment.end_col == line_char_len
                && !self.folded_functions.contains(&row)
                && !row_code_lenses.is_empty()
            {
                let right = super::lsp_ui::code_lens_right_edge(rect, minimap_width);
                let lens_rects = super::lsp_ui::code_lens_rects(
                    &row_code_lenses,
                    right,
                    y,
                    line_height,
                    char_width,
                );
                let pointer_pos = ctx.input(|input| input.pointer.hover_pos());
                let accent_alpha = Color32::from_rgba_unmultiplied(
                    self.palette.accent.r(),
                    self.palette.accent.g(),
                    self.palette.accent.b(),
                    36,
                );
                for (lens_rect, lens) in lens_rects.iter().zip(&row_code_lenses) {
                    let hovered = !self.split_render_inactive
                        && pointer_pos.is_some_and(|pos| lens_rect.contains(pos));
                    if hovered {
                        painter.rect_filled(*lens_rect, 3.0, accent_alpha);
                    }
                    painter.text(
                        lens_rect.center(),
                        Align2::CENTER_CENTER,
                        &lens.title,
                        lens_font.clone(),
                        if hovered {
                            self.palette.accent
                        } else {
                            self.palette.muted
                        },
                    );
                }
            }
            if line_test_status.contains_key(&(row + 1))
                && segment.end_col == line_char_len
                && !self.folded_functions.contains(&row)
            {
                let lens_right = rect.right() - minimap_width - 8.0;
                let lens_left = lens_right - 84.0;
                if lens_left > text_left + 40.0 {
                    let run_rect = Rect::from_min_max(
                        Pos2::new(lens_left, y + 1.0),
                        Pos2::new(lens_right - 42.0, y + line_height - 1.0),
                    );
                    let debug_rect = Rect::from_min_max(
                        Pos2::new(lens_right - 42.0, y + 1.0),
                        Pos2::new(lens_right, y + line_height - 1.0),
                    );
                    let pointer_pos = ctx.input(|input| input.pointer.hover_pos());
                    let run_hovered = !self.split_render_inactive
                        && pointer_pos.is_some_and(|pos| run_rect.contains(pos));
                    let debug_hovered = !self.split_render_inactive
                        && pointer_pos.is_some_and(|pos| debug_rect.contains(pos));
                    let accent_alpha = Color32::from_rgba_unmultiplied(
                        self.palette.accent.r(),
                        self.palette.accent.g(),
                        self.palette.accent.b(),
                        36,
                    );
                    if run_hovered {
                        painter.rect_filled(run_rect, 3.0, accent_alpha);
                    }
                    if debug_hovered {
                        painter.rect_filled(debug_rect, 3.0, accent_alpha);
                    }
                    painter.text(
                        run_rect.center(),
                        Align2::CENTER_CENTER,
                        "Run",
                        lens_font.clone(),
                        if run_hovered {
                            self.palette.accent
                        } else {
                            self.palette.muted
                        },
                    );
                    painter.text(
                        debug_rect.center(),
                        Align2::CENTER_CENTER,
                        "Debug",
                        lens_font.clone(),
                        if debug_hovered {
                            self.palette.accent
                        } else {
                            self.palette.muted
                        },
                    );
                }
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
                    &self.palette,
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
                    Stroke::new(1.5, diagnostic_color_for(diagnostic, &self.palette)),
                );
            }
        }

        if !self.split_render_inactive {
            let cursor_visual_row = self.visual_row_for_cursor(&wrapped);
            let segment = self.wrapped_segment(&wrapped, cursor_visual_row);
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
            let cursor_y = text_top + (cursor_visual_row as f32 - display_scroll) * line_height;
            let target_cursor = Pos2::new(cursor_x, cursor_y);
            let cursor_pos = if self.config.smooth_caret && !self.config.reduced_motion {
                let dt = ctx.input(|input| input.stable_dt).clamp(0.001, 0.05);
                let factor = 1.0 - (-dt * 28.0).exp();
                let render_pos = self.cursor_render_pos.get_or_insert(target_cursor);
                let delta = target_cursor - *render_pos;
                if delta.length() > 0.25 {
                    *render_pos += delta * factor;
                    if (target_cursor - *render_pos).length() > 0.25 {
                        ctx.request_repaint();
                    } else {
                        *render_pos = target_cursor;
                    }
                } else {
                    *render_pos = target_cursor;
                }
                *render_pos
            } else {
                self.cursor_render_pos = Some(target_cursor);
                target_cursor
            };
            let blink_time = ctx.input(|input| input.time);
            let blink = !self.config.cursor_blink
                || self.config.reduced_motion
                || ((blink_time * 2.0) as u64).is_multiple_of(2);
            if self.config.cursor_blink
                && !self.config.reduced_motion
                && ctx.input(|input| input.viewport().focused != Some(false))
            {
                let next_toggle = (blink_time * 2.0).floor() * 0.5 + 0.5;
                ctx.request_repaint_after(Duration::from_secs_f64(
                    (next_toggle - blink_time).max(0.01),
                ));
            }
            if blink {
                let draw_cursor = |position: Pos2, row: usize, col: usize, insert: bool| {
                    let color = if insert {
                        self.palette.insert
                    } else {
                        self.palette.accent
                    };
                    match self.config.cursor_style {
                        CursorStyle::Block => {
                            let cursor_rect = Rect::from_min_size(
                                Pos2::new(position.x, position.y + 1.0),
                                Vec2::new(char_width, line_height - 2.0),
                            );
                            painter.rect_filled(cursor_rect, 1.0, color);
                            if let Some(ch) = self.lines[row].chars().nth(col) {
                                painter.text(
                                    Pos2::new(position.x, position.y + 2.0),
                                    Align2::LEFT_TOP,
                                    ch.to_string(),
                                    font.clone(),
                                    self.palette.bg,
                                );
                            }
                        }
                        CursorStyle::Line => {
                            painter.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(position.x, position.y + 1.0),
                                    Vec2::new(2.0, line_height - 2.0),
                                ),
                                0.0,
                                color,
                            );
                        }
                        CursorStyle::Underline => {
                            painter.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(position.x, position.y + line_height - 3.0),
                                    Vec2::new(char_width, 2.0),
                                ),
                                0.0,
                                color,
                            );
                        }
                    }
                };
                if self.mode == Mode::Insert
                    || self.mode == Mode::Normal
                    || self.mode == Mode::VisualLine
                {
                    draw_cursor(
                        cursor_pos,
                        self.row,
                        self.col,
                        self.mode == Mode::Insert,
                    );
                }
                for position in &self.extra_cursors {
                    let visual_row = self.visual_row_for_position(&wrapped, *position);
                    let extra_segment = self.wrapped_segment(&wrapped, visual_row);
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
                    let y = text_top + (visual_row as f32 - display_scroll) * line_height;
                    draw_cursor(
                        Pos2::new(x, y),
                        position.row,
                        position.col,
                        self.mode == Mode::Insert,
                    );
                }
            }
        }

        for (index, row) in sticky_rows.iter().enumerate() {
            let y = rect.top() + 12.0 + index as f32 * line_height;
            let sticky_rect = Rect::from_min_size(
                Pos2::new(rect.left(), y),
                Vec2::new((rect.width() - minimap_width).max(0.0), line_height),
            );
            painter.rect_filled(sticky_rect, 0.0, self.palette.panel);
            painter.line_segment(
                [sticky_rect.left_bottom(), sticky_rect.right_bottom()],
                Stroke::new(1.0, self.palette.border),
            );
            painter.text(
                Pos2::new(line_number_right, y + 2.0),
                Align2::RIGHT_TOP,
                (row + 1).to_string(),
                font.clone(),
                self.palette.muted,
            );
            painter.text(
                Pos2::new(text_left + 12.0, y + 2.0),
                Align2::LEFT_TOP,
                self.lines.get(*row).map(String::as_str).unwrap_or(""),
                font.clone(),
                self.palette.text,
            );
        }

        if let Some(minimap) = minimap_rect {
            let minimap_painter = ui.painter().with_clip_rect(minimap);
            minimap_painter.rect_filled(minimap, 0.0, self.palette.panel);
            minimap_painter.line_segment(
                [minimap.left_top(), minimap.left_bottom()],
                Stroke::new(1.0, self.palette.border),
            );
            let total = wrapped.len().max(1);
            let stride = ((total as f32 / minimap.height().max(1.0)).ceil() as usize).max(1);
            let marker_base = self.palette.muted.gamma_multiply(0.75);
            for visual_row in (0..wrapped.len()).step_by(stride) {
                let segment = self.wrapped_segment(&wrapped, visual_row);
                let line = &self.lines[segment.row];
                if line.trim().is_empty() {
                    continue;
                }
                let y = minimap.top() + visual_row as f32 / total as f32 * minimap.height();
                let indent = line
                    .chars()
                    .take_while(|ch| *ch == ' ' || *ch == '\t')
                    .count()
                    .min(24) as f32;
                let inner_left = minimap.left() + 3.0;
                let inner_width = (minimap.width() - 6.0).max(1.0);
                let x = inner_left + indent / 24.0 * inner_width * 0.5;
                let line_width = (line.trim().chars().count() as f32 / 80.0)
                    .clamp(0.08, 1.0)
                    * (minimap.right() - 2.0 - x).max(1.0);
                let color = if segment.row == self.row {
                    self.palette.accent
                } else if line.trim_start().starts_with("//")
                    || line.trim_start().starts_with('#')
                {
                    self.palette.comment
                } else {
                    marker_base
                };
                minimap_painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(x, y),
                        Vec2::new(line_width, (minimap.height() / total as f32).clamp(1.0, 3.0)),
                    ),
                    0.0,
                    color,
                );
            }
            let visible_viewport_rows =
                visible_editor_rows_for(rect.height(), line_height).max(1) as f32;
            let viewport_height = (visible_viewport_rows / total as f32 * minimap.height()).max(12.0);
            let viewport_top = (minimap.top()
                + display_scroll / total as f32 * minimap.height())
            .min((minimap.bottom() - viewport_height).max(minimap.top()));
            let viewport_rect = Rect::from_min_size(
                Pos2::new(minimap.left() + 1.0, viewport_top),
                Vec2::new((minimap.width() - 2.0).max(1.0), viewport_height),
            );
            minimap_painter.rect_filled(
                viewport_rect,
                2.0,
                Color32::from_rgba_unmultiplied(
                    self.palette.accent.r(),
                    self.palette.accent.g(),
                    self.palette.accent.b(),
                    32,
                ),
            );
            minimap_painter.rect_stroke(
                viewport_rect,
                2.0,
                Stroke::new(1.0, self.palette.accent),
                egui::StrokeKind::Inside,
            );
            for diagnostic in pane_diagnostics {
                let row = diagnostic.line as usize;
                if row >= total {
                    continue;
                }
                let y = minimap.top() + row as f32 / total as f32 * minimap.height();
                minimap_painter.line_segment(
                    [
                        Pos2::new(minimap.right() - 2.0, y),
                        Pos2::new(minimap.right() - 2.0, y + 2.0),
                    ],
                    Stroke::new(1.5, diagnostic_color_for(diagnostic, &self.palette)),
                );
            }
        }
    }
}

fn aggregate_test_status(
    current: crate::testing::TestStatus,
    next: crate::testing::TestStatus,
) -> crate::testing::TestStatus {
    use crate::testing::TestStatus;
    if matches!(current, TestStatus::Errored) || matches!(next, TestStatus::Errored) {
        TestStatus::Errored
    } else if matches!(current, TestStatus::Failed) || matches!(next, TestStatus::Failed) {
        TestStatus::Failed
    } else if matches!(current, TestStatus::Running) || matches!(next, TestStatus::Running) {
        TestStatus::Running
    } else if matches!(current, TestStatus::Passed) || matches!(next, TestStatus::Passed) {
        TestStatus::Passed
    } else if matches!(current, TestStatus::Skipped) || matches!(next, TestStatus::Skipped) {
        TestStatus::Skipped
    } else {
        TestStatus::NotRun
    }
}
