use super::*;

impl EditorApp {
    pub(super) fn handle_key(&mut self, key: Key, modifiers: egui::Modifiers, ctx: &egui::Context) {
        if self.ai_ghost_can_handle_key() && !modifiers.ctrl && !modifiers.alt && !modifiers.shift {
            if key == Key::Tab && self.ai_ghost_accept() {
                return;
            }
            if key == Key::Escape && self.ai_ghost_reject() {
                return;
            }
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("toggle_wrap")) {
            self.base_config.word_wrap = !self.base_config.word_wrap;
            self.scroll_row = 0;
            self.scroll_col = 0;
            if let Some(directory) = self.config_dir.as_deref()
                && let Err(error) = save_editor_config(directory, &self.base_config)
            {
                self.status = format!("Could not save settings: {error}");
            }
            self.apply_effective_config();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("toggle_comment")) {
            self.toggle_comment();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("surround_selection")) {
            self.open_surround_dialog();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("jump_matching_bracket")) {
            self.jump_to_matching_bracket();
            return;
        }
        if key == Key::A && modifiers.ctrl && !modifiers.alt && !modifiers.shift {
            self.select_all();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("add_next_occurrence")) {
            self.add_next_occurrence();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("select_all_occurrences")) {
            self.select_all_occurrences();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("toggle_block_comment")) {
            self.toggle_block_comment();
            return;
        }
        if modifiers.shift && modifiers.alt && !modifiers.ctrl {
            match key {
                Key::ArrowDown => {
                    self.extend_box_selection_vertical(1);
                    return;
                }
                Key::ArrowUp => {
                    self.extend_box_selection_vertical(-1);
                    return;
                }
                Key::ArrowRight if self.box_selection.is_some() => {
                    self.extend_box_selection_horizontal(1);
                    return;
                }
                Key::ArrowLeft if self.box_selection.is_some() => {
                    self.extend_box_selection_horizontal(-1);
                    return;
                }
                _ => {}
            }
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("expand_selection")) {
            self.request_selection_range_expansion(true);
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("shrink_selection")) {
            self.request_selection_range_expansion(false);
            return;
        }
        if key == Key::Escape && self.box_selection.is_some() {
            self.clear_box_selection();
            self.clamp_cursor();
            return;
        }
        if key == Key::C && modifiers.ctrl && modifiers.shift {
            if let Some(text) = self.selected_text() {
                ctx.copy_text(text);
            }
            return;
        }
        if key == Key::V && modifiers.ctrl && modifiers.shift {
            self.editor_focus_pending = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            return;
        }
        if key == Key::Tab
            && (self.selection_range().is_some() || self.mode == Mode::VisualLine)
            && !modifiers.ctrl
            && self.active_snippet.is_none()
        {
            self.change_selected_indent(modifiers.shift);
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("signature_help")) {
            self.lsp.request_signature_help(self.lsp_cursor_position());
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("completion")) {
            self.request_lsp_completion();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("hover")) {
            self.lsp.request_hover(self.lsp_cursor_position());
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("definition")) {
            self.lsp.request_definition(self.lsp_cursor_position());
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("document_symbols")) {
            self.open_document_symbols();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("workspace_symbols")) {
            self.open_workspace_symbols();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("rename_symbol")) {
            self.open_rename();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("find_references")) {
            if self.lsp.request_references(self.lsp_cursor_position()) {
                self.status = "Finding references...".to_owned();
            } else {
                self.status = "Find references requires an active language server".to_owned();
            }
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("format_document")) {
            self.request_editor_action(true);
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("quick_fix")) {
            self.request_editor_action(false);
            return;
        }
        if modifiers.ctrl
            && modifiers.alt
            && !modifiers.shift
            && matches!(key, Key::ArrowDown | Key::ArrowUp)
        {
            self.add_cursor_vertical(if key == Key::ArrowDown { 1 } else { -1 });
            self.status = format!(
                "{} cursor{}",
                self.extra_cursors.len() + 1,
                if self.extra_cursors.is_empty() { "" } else { "s" }
            );
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("duplicate_line")) {
            self.duplicate_lines(true);
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("move_line_up")) {
            self.move_selected_lines(-1);
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("move_line_down")) {
            self.move_selected_lines(1);
            return;
        }
        if self.lsp.completion_open() {
            let count = self.lsp.completions().len();
            match key {
                Key::ArrowDown if count > 0 => {
                    self.completion_index =
                        next_completion_index(self.completion_index, count, true);
                    return;
                }
                Key::ArrowUp if count > 0 => {
                    self.completion_index =
                        next_completion_index(self.completion_index, count, false);
                    return;
                }
                Key::Enter | Key::Tab if !modifiers.ctrl && count > 0 => {
                    self.apply_lsp_completion(self.completion_index.min(count - 1));
                    return;
                }
                Key::Escape => {
                    self.lsp.close_completion();
                    return;
                }
                _ => {}
            }
        }
        if key == Key::Escape && self.lsp.signature_help_active() {
            self.lsp.clear_signature_help();
            return;
        }
        if self.active_snippet.is_some() {
            if key == Key::Tab && !modifiers.ctrl && !modifiers.alt {
                self.jump_snippet_stop(!modifiers.shift);
                return;
            }
            if key == Key::Escape && !modifiers.ctrl && !modifiers.alt {
                self.cancel_snippet();
                return;
            }
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("search")) {
            self.open_search();
            return;
        }
        if modifiers.ctrl && key == Key::Tab {
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("undo")) {
            self.undo();
            return;
        }
        if shortcut_matches(key, modifiers, &self.shortcut_for_id("redo")) {
            self.redo();
            return;
        }

        match self.mode {
            Mode::Command => match key {
                Key::Escape => {
                    self.mode = Mode::Normal;
                    self.command.clear();
                }
                Key::Backspace => {
                    self.command.pop();
                }
                Key::Enter => self.run_command(ctx),
                _ => {}
            },
            Mode::Insert => match key {
                Key::Escape => {
                    if self.config.vim_mode {
                        self.mode = Mode::Normal;
                    }
                    self.clear_extra_cursors();
                    self.undo_group_active = false;
                    self.clamp_cursor();
                }
                Key::Tab if modifiers.shift && self.selection_range().is_none() => {
                    self.change_selected_indent(true);
                }
                Key::Backspace => {
                    let refresh_signature = self.lsp.signature_help_active();
                    let refresh_completion = self.lsp.completion_open()
                        || completion_context_active(&self.lines[self.row], self.col);
                    self.record_undo();
                    self.backspace();
                    if refresh_completion
                        && !completion_prefix(&self.lines[self.row], self.col).is_empty()
                    {
                        self.request_lsp_completion();
                    } else if refresh_completion {
                        self.lsp.close_completion();
                    }
                    if refresh_signature {
                        self.lsp.request_signature_help(self.lsp_cursor_position());
                    }
                }
                Key::Delete => {
                    let refresh_signature = self.lsp.signature_help_active();
                    let refresh_completion = self.lsp.completion_open()
                        || completion_context_active(&self.lines[self.row], self.col);
                    self.record_undo();
                    self.delete_char();
                    if refresh_completion
                        && !completion_prefix(&self.lines[self.row], self.col).is_empty()
                    {
                        self.request_lsp_completion();
                    } else if refresh_completion {
                        self.lsp.close_completion();
                    }
                    if refresh_signature {
                        self.lsp.request_signature_help(self.lsp_cursor_position());
                    }
                }
                Key::Enter | Key::Tab => {
                    let refresh_signature = self.lsp.signature_help_active();
                    if key == Key::Enter {
                        self.insert_text("\n");
                    } else {
                        self.insert_text(&" ".repeat(self.config.indent_size.clamp(1, 8)));
                    }
                    if refresh_signature {
                        self.lsp.request_signature_help(self.lsp_cursor_position());
                    }
                }
                Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Home
                | Key::End => {
                    let refresh_signature = self.lsp.signature_help_active();
                    self.lsp.close_completion();
                    self.move_caret_with_modifiers(key, modifiers, modifiers.shift);
                    if refresh_signature {
                        self.lsp.request_signature_help(self.lsp_cursor_position());
                    }
                }
                _ => {}
            },
            Mode::Normal => match key {
                Key::Escape => {
                    self.pending = None;
                    self.clear_extra_cursors();
                }
                Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Home
                | Key::End => self.move_caret_with_modifiers(key, modifiers, modifiers.shift),
                _ => {}
            },
            Mode::VisualLine => match key {
                Key::Escape => {
                    self.mode = Mode::Normal;
                    self.selection_anchor = None;
                    self.clear_extra_cursors();
                    self.clamp_cursor();
                }
                Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Home
                | Key::End => self.move_caret_with_modifiers(key, modifiers, true),
                _ => {}
            },
        }
    }

    pub(super) fn handle_input_events(
        &mut self,
        events: &[Event],
        editor_focused: bool,
        ctx: &egui::Context,
    ) {
        if !self.config.vim_mode {
            self.mode = Mode::Insert;
        }
        if !editor_focused {
            for event in events {
                match event {
                    Event::Text(text) if self.mode != Mode::Insert => self.handle_text(text),
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if should_handle_unfocused_editor_key(*key, self.lsp.completion_open()) => {
                        self.handle_key(*key, *modifiers, ctx)
                    }
                    _ => {}
                }
                self.reveal_folded_cursor();
            }
            return;
        }

        let clipboard_targets_editor = ctx.memory(|memory| {
            memory
                .focused()
                .is_none_or(|id| Some(id) == self.editor_widget_id)
        });
        for event in events {
            match event {
                Event::Copy if clipboard_targets_editor => {
                    if let Some(text) = self.selected_text() {
                        ctx.copy_text(text);
                    }
                }
                Event::Cut if clipboard_targets_editor => {
                    if let Some(text) = self.cut_selection() {
                        ctx.copy_text(text);
                    }
                }
                Event::Text(text) => {
                    if self.routed_enter_this_pass && self.mode == Mode::Insert && text == "\n" {
                        continue;
                    }
                    let request_completion =
                        self.mode == Mode::Insert && should_auto_complete_after_text(text);
                    let request_signature = self.mode == Mode::Insert
                        && (self.lsp.signature_help_active()
                            || text.ends_with('(')
                            || text.ends_with(','));
                    self.handle_text(text);
                    if request_completion {
                        self.request_lsp_completion();
                    }
                    if request_signature {
                        self.lsp.request_signature_help(self.lsp_cursor_position());
                    }
                    self.maybe_format_on_type(text);
                }
                Event::Paste(text) if clipboard_targets_editor => {
                    let refresh_signature = self.lsp.signature_help_active();
                    if !text.is_empty() {
                        let was_insert = self.mode == Mode::Insert;
                        self.paste_text(text);
                        if was_insert && self.mode == Mode::Insert {
                            self.request_lsp_completion();
                        }
                        self.maybe_format_on_paste();
                    }
                    if refresh_signature {
                        self.lsp.request_signature_help(self.lsp_cursor_position());
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if !self.routed_editor_keys_this_pass {
                        self.handle_key(*key, *modifiers, ctx);
                    }
                }
                _ => {}
            }
            self.reveal_folded_cursor();
        }
    }

    pub(super) fn run_command(&mut self, ctx: &egui::Context) {
        let command = self.command.trim().to_owned();
        self.command.clear();
        self.mode = Mode::Normal;
        match command.as_str() {
            "w" | "write" => {
                self.save_file();
            }
            "q" | "quit" if !self.modified => {
                if self.tabs.len() > 1 {
                    self.close_active_tab();
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            "q!" | "quit!" => {
                if self.tabs.len() > 1 {
                    self.close_active_tab_discarding();
                } else {
                    self.force_quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            "wq" | "x" => {
                if self.save_file() {
                    if self.tabs.len() > 1 {
                        self.close_active_tab_discarding();
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            "q" | "quit" => self.status = "Unsaved changes — use :wq or :q!".to_owned(),
            _ => self.status = format!("Not an editor command: :{command}"),
        }
    }
}
