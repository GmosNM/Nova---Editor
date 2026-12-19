use super::*;

impl eframe::App for EditorApp {
    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root_ui.ctx().clone();
        self.poll_ai_chat();
        self.poll_ai_validation();
        self.poll_ai_run();
        self.ai_chat.login.poll();
        self.ai_chat.qoder.poll();
        if let Some(command) = self.ai_chat.login.take_qoder_success() {
            self.ai_chat.qoder.fetch(&command);
        }
        self.poll_search_jobs(&ctx);
        let previous_lsp_state = self.lsp.state;
        let previous_lsp_diagnostics = self.lsp.diagnostic_revision();
        self.lsp.poll();
        if (self.lsp.state != previous_lsp_state
            || self.lsp.diagnostic_revision() != previous_lsp_diagnostics)
            && self.config.inlay_hints
            && self.lsp.has_active_document()
        {
            self.inlay_hints_dirty = true;
            self.inlay_hints_ready = Some(Instant::now() + Duration::from_millis(120));
        }
        self.flush_lsp_change_if_due();
        self.request_inlay_hints_if_due();
        self.request_diagnostics_if_due();
        let now = Instant::now();
        if self.lsp_change_pending {
            ctx.request_repaint_after(
                self.lsp_change_ready
                    .map(|ready| ready.saturating_duration_since(now))
                    .unwrap_or(Duration::ZERO),
            );
        }
        if self.inlay_hints_dirty && self.config.inlay_hints {
            ctx.request_repaint_after(
                self.inlay_hints_ready
                    .map(|ready| ready.saturating_duration_since(now))
                    .unwrap_or(Duration::ZERO),
            );
        }
        if self.diagnostics_dirty {
            ctx.request_repaint_after(
                self.diagnostics_ready
                    .map(|ready| ready.saturating_duration_since(now))
                    .unwrap_or(Duration::ZERO),
            );
        }
        self.sync_lsp_diagnostics();
        self.poll_git_panel(&ctx);
        self.poll_git_overview(&ctx);
        self.poll_git_push();
        self.autosave_if_due();
        self.route_editor_keys_before_controls(&ctx);
        if let Some(location) = self.lsp.take_definition() {
            self.open_lsp_definition(location);
        }
        if let Some(result) = self.lsp.take_references() {
            match result {
                Ok(references) => {
                    self.status = format!("Found {} references", references.len());
                    self.references = references;
                    self.references_open = true;
                }
                Err(error) => self.status = format!("Find references failed: {error}"),
            }
        }
        if let Some(result) = self.lsp.take_rename() {
            match result {
                Ok(documents) => match self.rename_snapshot.take() {
                    Some(snapshot) => match self.build_rename_preview(documents, snapshot) {
                        Ok(preview) => {
                            self.rename_preview = Some(preview);
                            self.status = "Review the rename preview before applying it".to_owned();
                        }
                        Err(error) => {
                            self.status = format!("Rename failed: {error}");
                        }
                    },
                    None => {
                        self.status = "Rename cancelled: active document changed".to_owned();
                    }
                },
                Err(error) => {
                    self.rename_snapshot = None;
                    self.status = format!("Rename failed: {error}");
                }
            }
        }
        if let Some(result) = self.lsp.take_format() {
            let pending_save = self.format_on_save_pending.take();
            let outcome = result.and_then(|edits| self.apply_editor_action(edits));
            match outcome {
                Ok(0) => {
                    self.status = if pending_save.is_some() {
                        "Saved (already formatted)".to_owned()
                    } else {
                        "Document is already formatted".to_owned()
                    };
                }
                Ok(_) => match pending_save {
                    Some(path) => {
                        let previous = self.tabs.active_index();
                        let target = self
                            .tabs
                            .iter()
                            .find(|(_, document)| document.file.as_ref() == Some(&path))
                            .map(|(index, _)| index);
                        let mut saved = false;
                        if let Some(index) = target {
                            let switched = index != previous;
                            if switched {
                                self.switch_active_tab(index);
                            }
                            saved = self.save_to_path_with_format(path.clone(), false);
                            if saved {
                                self.status = format!("Saved and formatted {}", path.display());
                            }
                            if switched {
                                self.switch_active_tab(previous);
                                self.reset_search_for_active_document();
                            }
                        }
                        if !saved && self.status.starts_with("Saved ") {
                            self.status = format!("Saved {}", path.display());
                        }
                        if target.is_none() {
                            self.status = "Document formatted".to_owned();
                        }
                    }
                    None => self.status = "Document formatted".to_owned(),
                },
                Err(error) => {
                    self.status = if pending_save.is_some() {
                        format!("Saved (format failed: {error})")
                    } else {
                        format!("Format failed: {error}")
                    };
                }
            }
            self.action_snapshot = None;
        }
        if let Some(result) = self.lsp.take_organize_imports() {
            match result {
                Ok(actions) => {
                    let action = actions
                        .iter()
                        .find(|action| {
                            action.kind.to_ascii_lowercase().contains("organizeimports")
                                && (action.edits.is_ok() || action.resolvable)
                        })
                        .or_else(|| actions.iter().find(|action| action.edits.is_ok()))
                        .or_else(|| actions.first());
                    match action {
                        Some(action) if action.resolvable => {
                            if self.lsp.resolve_code_action(action) {
                                self.status = format!("Organizing imports: {}", action.title);
                            } else {
                                self.action_snapshot = None;
                                self.status = "Organize imports requires an active language server"
                                    .to_owned();
                            }
                        }
                        Some(action) => match action.edits.clone() {
                            Ok(edits) => {
                                self.status = match self.apply_editor_action(edits) {
                                    Ok(0) => "Imports are already organized".to_owned(),
                                    Ok(count) => {
                                        format!("Organized imports in {count} file(s)")
                                    }
                                    Err(error) => {
                                        self.action_snapshot = None;
                                        format!("Organize imports failed: {error}")
                                    }
                                };
                            }
                            Err(error) => {
                                self.action_snapshot = None;
                                self.status = format!("Organize imports failed: {error}");
                            }
                        },
                        None => {
                            self.action_snapshot = None;
                            self.status =
                                "No organize imports action is available for this file".to_owned();
                        }
                    }
                }
                Err(error) => {
                    self.action_snapshot = None;
                    self.status = format!("Organize imports failed: {error}");
                }
            }
        }
        if let Some(result) = self.lsp.take_quick_fix() {
            match result {
                Ok(actions) => {
                    self.quick_fixes = actions;
                    self.quick_fixes_open = true;
                }
                Err(error) => {
                    self.status = format!("Code actions failed: {error}");
                    self.action_snapshot = None;
                }
            }
        }
        if let Some(result) = self.lsp.take_code_action_resolved() {
            self.status = match result.and_then(|edits| self.apply_editor_action(edits)) {
                Ok(count) => format!("Applied code action to {count} file(s)"),
                Err(error) => {
                    self.action_snapshot = None;
                    format!("Code action failed: {error}")
                }
            };
        }
        if let Some(result) = self.lsp.take_document_symbols() {
            match result {
                Ok(symbols) => {
                    if !self.symbols_workspace {
                        self.symbols = symbols;
                        self.status = format!("Loaded {} document symbols", self.symbols.len());
                    }
                }
                Err(error) => {
                    if !self.symbols_workspace {
                        self.symbols_open = false;
                        self.status = format!("Document symbols failed: {error}");
                    }
                }
            }
        }
        if let Some(result) = self.lsp.take_workspace_symbols() {
            match result {
                Ok(symbols) => {
                    if self.symbols_workspace {
                        self.symbols = symbols;
                        self.status = format!("Found {} workspace symbols", self.symbols.len());
                    }
                }
                Err(error) => {
                    if self.symbols_workspace {
                        self.status = format!("Workspace symbols failed: {error}");
                    }
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(450));
        let reverse_tab_binding = format!("Shift+{}", self.config.keys.next_tab);
        let modal_open = self.commands.open
            || self.close_tab_pending.is_some()
            || self.welcome_open
            || self.explorer.operation_open()
            || self.git_panel.open
            || self.git_push_confirmation_open()
            || self.quick_open_open
            || self.find_files_open
            || self.rename_open
            || self.references_open
            || self.goto_open
            || self.settings_open
            || self.recent_open
            || self.diagnostics_open
            || self.quick_fixes_open
            || self.symbols_open
            || self.rename_preview.is_some()
            || self.lsp_setup_open;
        if !modal_open && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::F6)) {
            if self.explorer.has_keyboard_focus(&ctx) {
                if let Some(id) = self.editor_widget_id {
                    ctx.memory_mut(|memory| memory.request_focus(id));
                }
            } else if self.explorer.focus_root(&ctx) {
                self.focus_initialized = true;
            }
        }
        if !modal_open {
            if shortcut_pressed(&ctx, &self.config.keys.command_palette) {
                self.open_command_palette();
            } else if shortcut_pressed(&ctx, &self.config.keys.markdown_preview) {
                self.toggle_markdown_preview();
            } else if shortcut_pressed(&ctx, &self.config.keys.split_editor) {
                self.toggle_split_editor();
            } else if shortcut_pressed(&ctx, &self.config.keys.project_run) {
                self.run_project(false);
            } else if shortcut_pressed(&ctx, &self.config.keys.project_test) {
                self.run_project(true);
            }
        }
        let shortcuts = if modal_open || self.commands.open {
            [false; 9]
        } else {
            [
                shortcut_pressed(&ctx, &self.config.keys.new_tab),
                shortcut_pressed(&ctx, &self.config.keys.close_tab),
                shortcut_pressed(&ctx, &self.config.keys.next_tab)
                    || shortcut_pressed(&ctx, &reverse_tab_binding),
                shortcut_pressed(&ctx, &self.config.keys.search),
                shortcut_pressed(&ctx, &self.config.keys.terminal),
                shortcut_pressed(&ctx, &self.config.keys.quick_open),
                shortcut_pressed(&ctx, &self.config.keys.find_in_files),
                shortcut_pressed(&ctx, &self.config.keys.open_file),
                shortcut_pressed(&ctx, &self.config.keys.open_workspace),
            ]
        };
        if !self.search.input_focused
            && !self.terminal.input_focused
            && !self.terminal.search_focused
            && !self.ai_chat.input_focused
            && !self.goto_open
            && !self.settings_open
            && !self.recent_open
            && !self.quick_open_open
            && !self.find_files_open
            && !self.rename_open
            && !self.references_open
            && !self.symbols_open
            && self.rename_preview.is_none()
            && !self.commands.open
            && !self.git_panel.open
            && !self.git_push_confirmation_open()
            && shortcut_pressed(&ctx, &self.config.keys.goto_line)
        {
            self.goto_line.clear();
            self.goto_focus = true;
            self.goto_open = true;
        }
        if shortcuts[4] {
            self.toggle_terminal();
        } else if shortcuts[8] {
            self.open_workspace();
        } else if shortcuts[7] {
            self.open_file();
        } else if shortcuts[5] {
            self.open_quick_open();
        } else if shortcuts[6] {
            self.open_find_files();
        } else if shortcuts[3] {
            self.open_search();
        } else if shortcuts[0] {
            self.new_tab();
        } else if shortcuts[1] {
            self.close_active_tab();
        } else if shortcuts[2] {
            let backwards = ctx.input(|input| input.modifiers.shift);
            self.store_active_syntax_state();
            self.tabs.switch_relative(if backwards { -1 } else { 1 });
            self.load_active_syntax_state();
            self.adopt_active_tab_in_split();
            self.focus_initialized = false;
            self.reset_search_for_active_document();
        }
        if self.search.open && ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.close_search();
        }

        let close_requested = ctx.input(|input| input.viewport().close_requested());
        let has_modified_tabs = self.tabs.iter().any(|(_, document)| document.modified);
        if close_requested && has_modified_tabs && !self.force_quit {
            if confirm_discard() {
                self.force_quit = true;
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        } else if close_requested && !has_modified_tabs && !self.force_quit {
            if let Err(error) = self.persist_session() {
                self.status = format!("Could not save session: {error}");
            }
        }

        let mut open_workspace_requested = false;
        let mut open_file_requested = false;
        egui::Panel::top("topbar")
            .default_size(48.0)
            .min_size(48.0)
            .max_size(48.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(self.palette.panel))
            .show(root_ui, |ui| {
                let window_width = ctx.content_rect().width();
                let compact = window_width < 980.0;
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("N")
                            .color(self.palette.accent)
                            .strong()
                            .size(20.0),
                    );
                    if window_width >= 820.0 {
                        ui.label(
                            RichText::new("NOVA")
                                .color(self.palette.text)
                                .strong()
                                .size(15.0),
                        );
                    }
                    ui.separator();
                    let labels: Vec<(usize, String, Option<git::GitDecoration>)> = self
                        .tabs
                        .iter()
                        .filter(|(index, _)| self.tabs.is_tab_visible(*index))
                        .map(|(index, document)| {
                            (
                                index,
                                document.title(),
                                document
                                    .file
                                    .as_deref()
                                    .and_then(|path| self.git_decoration(path))
                                    .cloned(),
                            )
                        })
                        .collect();
                    let mut close_tab = None;
                    let wide_tools = window_width >= 1400.0;
                    let tabs_width = tab_strip_width(window_width, compact, self.is_markdown());
                    ui.group(|ui| {
                        ui.set_min_width(tabs_width);
                        ui.set_max_width(tabs_width);
                        ui.horizontal(|ui| {
                            let mut visible_labels = labels.as_slice();
                            if labels.len() > 20 {
                                let active_position = labels
                                    .iter()
                                    .position(|(index, _, _)| *index == self.tabs.active_index())
                                    .unwrap_or(0);
                                let start = active_position
                                    .saturating_sub(9)
                                    .min(labels.len().saturating_sub(20));
                                visible_labels = &labels[start..start + 20];
                            }
                            let visible_count = visible_labels.len().clamp(1, 20);
                            let gap = if visible_count > 12 { 3.0 } else { 8.0 };
                            let available =
                                tabs_width - gap * (visible_count.saturating_sub(1)) as f32;
                            let tab_width = (available / visible_count as f32).clamp(12.0, 260.0);
                            for (index, title, decoration) in visible_labels {
                                let index = *index;
                                let label = match &decoration {
                                    Some(item) => format!("{title}  {}", item.label),
                                    None => title.to_string(),
                                };
                                let max_chars = if tab_width >= 180.0 { 24 } else { 14 };
                                let short_label = if label.chars().count() > max_chars {
                                    format!(
                                        "{}…",
                                        label
                                            .chars()
                                            .take(max_chars.saturating_sub(1))
                                            .collect::<String>()
                                    )
                                } else {
                                    label
                                };
                                let active = index == self.tabs.active_index();
                                let (tab_rect, tab_response) = ui.allocate_exact_size(
                                    egui::Vec2::new(tab_width, 40.0),
                                    egui::Sense::CLICK,
                                );
                                let tab_bg = if active {
                                    self.palette.surface.gamma_multiply(1.08)
                                } else if tab_response.hovered() {
                                    self.palette.surface
                                } else {
                                    self.palette.panel
                                };
                                ui.painter().rect_filled(
                                    tab_rect,
                                    egui::CornerRadius::same(6),
                                    tab_bg,
                                );
                                if active {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            tab_rect.left_top(),
                                            egui::Vec2::new(2.0, tab_rect.height()),
                                        ),
                                        egui::CornerRadius::same(2),
                                        self.palette.accent,
                                    );
                                }
                                ui.painter().text(
                                    tab_rect.left_top() + egui::Vec2::new(12.0, 9.0),
                                    egui::Align2::LEFT_TOP,
                                    short_label,
                                    egui::FontId::proportional(13.0),
                                    if active {
                                        self.palette.text
                                    } else {
                                        self.palette.muted
                                    },
                                );
                                let close_size = (tab_width * 0.28).clamp(10.0, 20.0);
                                let close_rect = egui::Rect::from_min_size(
                                    tab_rect.right_top() - egui::Vec2::new(24.0, -4.0),
                                    egui::Vec2::splat(close_size),
                                );
                                let close_response = ui.interact(
                                    close_rect,
                                    egui::Id::unique(("topbar-close-tab", index)),
                                    egui::Sense::CLICK,
                                );
                                ui.painter().text(
                                    close_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "×",
                                    egui::FontId::proportional(14.0),
                                    if close_response.hovered() {
                                        self.palette.text
                                    } else {
                                        self.palette.muted
                                    },
                                );
                                let mut response = tab_response;
                                if let Some(item) = &decoration {
                                    response = response.on_hover_text(&item.description);
                                }
                                if response.clicked() && self.activate_split_tab(index) {
                                    if let Some(split) = &mut self.split {
                                        let id = self.tabs.active().recovery_name.clone();
                                        if split.active_left {
                                            split.left = id;
                                        } else {
                                            split.right = id;
                                        }
                                    }
                                    self.focus_initialized = false;
                                    self.reset_search_for_active_document();
                                }
                                if close_response.clicked() {
                                    close_tab = Some(index);
                                }
                            }
                        });
                    });
                    if let Some(index) = close_tab {
                        self.close_tab(index);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let commands_label = if compact { "..." } else { "Commands" };
                        if toolbar_button(ui, commands_label, &self.palette)
                            .on_hover_text(format!(
                                "Command palette ({})",
                                self.config.keys.command_palette
                            ))
                            .clicked()
                        {
                            self.open_command_palette();
                        }
                        if toolbar_button(ui, "Settings", &self.palette).clicked() {
                            self.settings_draft = self.base_config.clone();
                            self.workspace_settings_draft = self.workspace_settings.clone();
                            self.settings_open = true;
                        }
                        if toolbar_button(
                            ui,
                            if self.ai_chat.open { "AI ✓" } else { "AI" },
                            &self.palette,
                        )
                        .on_hover_text("Toggle AI chat")
                        .clicked()
                        {
                            self.toggle_ai_chat();
                        }
                        if !compact
                            && toolbar_button(
                                ui,
                                if self.split.is_some() {
                                    "Split ✓"
                                } else {
                                    "Split"
                                },
                                &self.palette,
                            )
                            .on_hover_text(format!(
                                "Split editor ({})",
                                self.config.keys.split_editor
                            ))
                            .clicked()
                        {
                            self.toggle_split_editor();
                        }
                        if !compact
                            && self.is_markdown()
                            && toolbar_button(
                                ui,
                                if self.markdown_preview {
                                    "Preview ✓"
                                } else {
                                    "Preview"
                                },
                                &self.palette,
                            )
                            .on_hover_text(format!(
                                "Markdown preview ({})",
                                self.config.keys.markdown_preview
                            ))
                            .clicked()
                        {
                            self.toggle_markdown_preview();
                        }
                        if wide_tools
                            && toolbar_button(ui, "Format", &self.palette)
                                .on_hover_text("Format document with the language server")
                                .clicked()
                        {
                            self.request_editor_action(true);
                        }
                        if wide_tools
                            && toolbar_button(ui, "Quick fix", &self.palette)
                                .on_hover_text("Find fixes at the cursor")
                                .clicked()
                        {
                            self.request_editor_action(false);
                        }
                        if !compact && toolbar_button(ui, "Recent", &self.palette).clicked() {
                            self.recent_open = true;
                        }
                        if !compact
                            && toolbar_button(
                                ui,
                                if self.terminal.open {
                                    "Terminal ✓"
                                } else {
                                    "Terminal"
                                },
                                &self.palette,
                            )
                            .on_hover_text("Toggle terminal (Ctrl+`)")
                            .clicked()
                        {
                            self.toggle_terminal();
                        }
                        if toolbar_button(ui, if compact { "Open" } else { "Open" }, &self.palette)
                            .on_hover_text(format!("Open file ({})", self.config.keys.open_file))
                            .clicked()
                        {
                            open_file_requested = true;
                        }
                        if window_width >= 900.0
                            && toolbar_button(ui, "Workspace", &self.palette)
                                .on_hover_text(format!(
                                    "Open workspace ({})",
                                    self.config.keys.open_workspace
                                ))
                                .clicked()
                        {
                            open_workspace_requested = true;
                        }
                    });
                });
            });

        let terminal_was_open = self.terminal.open;
        if self.terminal.open {
            self.terminal.show_panel(root_ui, &ctx, &self.palette);
            if let Some(request) = self.terminal.take_open_request() {
                self.handle_terminal_open_request(request);
            }
        } else {
            self.terminal.input_focused = false;
            self.terminal.search_focused = false;
        }
        if terminal_was_open && !self.terminal.open {
            self.focus_initialized = false;
        }

        egui::Panel::left("explorer")
            .default_size(if ctx.content_rect().width() < 900.0 {
                180.0
            } else {
                235.0
            })
            .min_size(if ctx.content_rect().width() < 900.0 {
                120.0
            } else {
                150.0
            })
            .resizable(true)
            .frame(egui::Frame::NONE.fill(self.palette.panel))
            .show(root_ui, |ui| {
                let (workspace, file) = self.show_explorer(ui);
                open_workspace_requested |= workspace;
                open_file_requested |= file;
            });
        if open_workspace_requested {
            self.open_workspace();
        }
        if open_file_requested {
            self.open_file();
        }
        self.show_ai_chat(root_ui, &ctx);
        egui::Panel::bottom("status")
            .default_size(30.0)
            .min_size(30.0)
            .max_size(30.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(self.palette.surface))
            .show(root_ui, |ui| {
                let status_window_width = ctx.content_rect().width();
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.0);
                    let (mode_name, mode_color) = match self.mode {
                        Mode::Normal => ("NORMAL", self.palette.accent),
                        Mode::Insert => ("INSERT", self.palette.insert),
                        Mode::Command => ("COMMAND", Color32::from_rgb(242, 189, 95)),
                        Mode::VisualLine => ("VISUAL LINE", Color32::from_rgb(242, 189, 95)),
                    };
                    ui.label(
                        RichText::new(mode_name)
                            .strong()
                            .size(10.0)
                            .color(mode_color),
                    );
                    ui.add_space(14.0);
                    let lsp_color = match self.lsp.state {
                        LspStatus::NoServer => self.palette.muted,
                        LspStatus::Connecting | LspStatus::Indexing | LspStatus::Warning => {
                            Color32::from_rgb(240, 185, 80)
                        }
                        LspStatus::Connected => self.palette.insert,
                        LspStatus::Error => Color32::LIGHT_RED,
                    };
                    let lsp_label = if status_window_width >= 900.0 {
                        self.lsp.state.label().to_owned()
                    } else {
                        "●".to_owned()
                    };
                    if toolbar_button(
                        ui,
                        RichText::new(lsp_label).small().color(lsp_color),
                        &self.palette,
                    )
                    .on_hover_text(format!(
                        "{}{}{}\\n{}: completion\\n{}: hover\\n{}: definition\\n{}: signature help\\n{}: rename symbol\\n{}: find references",
                        self.lsp.status,
                        self.lsp.error_detail().map(|error| format!("\\nError: {error}")).unwrap_or_default(),
                        self.lsp.server_log_tail().map(|log| format!("\\nLast log: {log}")).unwrap_or_default(),
                        self.config.keys.completion,
                        self.config.keys.hover,
                        self.config.keys.definition,
                        self.config.keys.signature_help,
                        self.config.keys.rename_symbol,
                        self.config.keys.find_references
                    ))
                    .clicked()
                    {
                        self.lsp_setup_open = true;
                    }
                    ui.add_space(if status_window_width >= 900.0 { 14.0 } else { 6.0 });
                    if self.lsp.state == LspStatus::Error
                        && status_window_width >= 900.0
                    {
                        let error_label = self
                            .lsp
                            .error_detail()
                            .unwrap_or(&self.lsp.status);
                        ui.add_sized(
                            [260.0, 20.0],
                            egui::Label::new(
                                RichText::new(error_label)
                                    .small()
                                    .color(Color32::LIGHT_RED),
                            )
                            .truncate(),
                        )
                        .on_hover_text(error_label);
                        ui.add_space(10.0);
                    }
                    if status_window_width >= 720.0 {
                        let state = if self.syntax_stats.in_flight > 0 {
                            format!(
                                "TS: parsing {}",
                                self.syntax_stats.in_flight
                            )
                        } else if self.large_document_mode {
                            "TS: large-file mode".to_owned()
                        } else {
                            format!(
                                "TS: {:.1} ms",
                                self.syntax_stats.last_parse_ms
                            )
                        };
                        let response = toolbar_button(
                            ui,
                            RichText::new(state)
                                .small()
                                .color(self.palette.muted),
                            &self.palette,
                        )
                        .on_hover_text(format!(
                            "Tree-sitter statistics\nParsed documents: {}\nCache hits: {}\nLarge documents skipped: {}\nLast parse: {:.1} ms",
                            self.syntax_stats.parsed_documents,
                            self.syntax_stats.cache_hits,
                            self.syntax_stats.skipped_large_documents,
                            self.syntax_stats.last_parse_ms
                        ));
                        let _ = response;
                    }
                    let reserve = if status_window_width < 900.0 {
                        150.0
                    } else if self.workspace.root().is_some() {
                        355.0
                    } else {
                        175.0
                    };
                    let status_width = (ui.available_width() - reserve).max(0.0);
                    if self.mode == Mode::Command {
                        ui.add_sized([status_width, 20.0], egui::Label::new(RichText::new(format!(":{}", self.command)).color(self.palette.text)).truncate());
                    } else {
                        let status_text = display_status(&self.status);
                        ui.add_sized([status_width, 20.0], egui::Label::new(RichText::new(&status_text).small().color(self.palette.muted)).truncate()).on_hover_text(&status_text);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(12.0);
                        self.show_git_status_buttons(ui, &ctx);
                        ui.add_space(8.0);
                        if status_window_width >= 720.0 {
                            ui.label(
                                RichText::new(format!("Ln {}, Col {}", self.row + 1, self.col + 1))
                                    .small()
                                    .color(self.palette.text),
                            );
                            ui.add_space(16.0);
                            ui.label(RichText::new("UTF-8").small().color(self.palette.muted));
                        }
                        let diagnostic_count = self.lsp.status_diagnostic_count(
                            self.workspace.roots(),
                            self.file.as_deref(),
                        );
                        if diagnostic_count > 0 {
                            ui.add_space(12.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("{diagnostic_count} issue(s)"))
                                            .small()
                                            .color(Color32::from_rgb(240, 185, 80)),
                                    )
                                    .sense(egui::Sense::CLICK),
                                )
                                .on_hover_text("Open diagnostics")
                                .clicked()
                            {
                                self.diagnostics_open = true;
                            }
                        }
                    });
                });
            });

        let editor_width = egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(self.palette.bg))
            .show(root_ui, |ui| {
                if self.search.open && !self.reviewing_ai_change() {
                    self.show_search_bar(ui, &ctx);
                } else {
                    self.search.input_focused = false;
                }
                if self.quick_open_open || self.find_files_open {
                    ui.centered_and_justified(|ui| {
                        ui.label("Use the dialog to open a file or search the workspace.");
                    });
                } else if self.reviewing_ai_change() {
                    self.show_ai_review(ui);
                } else {
                    if self.split.is_some() {
                        self.show_split_editor(ui, &ctx);
                    } else {
                        self.show_active_document(ui, &ctx);
                    }
                }
            })
            .response
            .rect
            .width();

        if self.quick_open_open {
            self.show_quick_open(&ctx);
        }
        if self.welcome_open {
            self.show_welcome(&ctx);
        }
        if self.close_tab_pending.is_some() {
            self.show_close_tab_dialog(&ctx);
        }
        if self.find_files_open {
            self.show_find_files(&ctx, editor_width);
        }
        if self.commands.open {
            self.show_command_palette(&ctx);
        }
        if self.git_panel.open {
            self.show_git_panel(&ctx);
        }
        if self.git_push_confirmation_open() {
            self.show_push_dialog(&ctx);
        }
        if self.rename_open {
            self.show_rename(&ctx);
        }
        if self.references_open {
            self.show_references(&ctx);
        }
        if self.goto_open {
            self.show_goto(&ctx);
        }
        if self.open_folder_open {
            self.show_open_folder(&ctx);
        }
        if self.settings_open {
            self.show_settings(&ctx);
        }
        if self.recent_open {
            self.show_recent(&ctx);
        }
        if self.diagnostics_open {
            self.show_diagnostics(&ctx);
        }
        if self.quick_fixes_open {
            self.show_quick_fixes(&ctx);
        }
        if self.symbols_open {
            self.show_symbols(&ctx);
        }
        if self.rename_preview.is_some() {
            self.show_rename_preview(&ctx);
        }
        if self.lsp_setup_open {
            let lsp_status = self.lsp.status.clone();
            let lsp_error = self.lsp.error_detail().map(str::to_owned);
            let lsp_log = self.lsp.server_log_tail().map(str::to_owned);
            let mut retry_lsp = false;
            egui::Window::new("Language server setup")
                .open(&mut self.lsp_setup_open)
                .default_width(500.0)
                .show(&ctx, |ui| {
                    ui.label(&lsp_status);
                    if let Some(error) = lsp_error.as_deref() {
                        ui.separator();
                        ui.label(
                            RichText::new(error)
                                .color(Color32::LIGHT_RED)
                                .strong(),
                        );
                    }
                    if let Some(log) = lsp_log.as_deref() {
                        ui.separator();
                        ui.label(RichText::new("Server log").strong());
                        egui::ScrollArea::vertical()
                            .max_height(180.0)
                            .show(ui, |ui| {
                                ui.label(RichText::new(log).monospace().small());
                            });
                    }
                    ui.separator();
                    ui.label("Install the server named above using its official instructions and make it available on PATH. Restart Nova, then open a supported file and its workspace.");
                    ui.label("Rust with rustup: run `rustup component add rust-analyzer` in a terminal. For other Rust installations, install rust-analyzer using that distribution's instructions.");
                    ui.label("Check the LSP status after reopening. Indexing may take time for large projects.");
                    if ui
                        .add(egui::Button::new("Retry LSP").sense(egui::Sense::CLICK))
                        .clicked()
                    {
                        retry_lsp = true;
                    }
                });
            if retry_lsp {
                self.sync_lsp_document();
                self.status = "Retrying language server".to_owned();
            }
        }
    }
}

fn tab_strip_width(window_width: f32, compact: bool, markdown: bool) -> f32 {
    let toolbar_buttons = 3
        + usize::from(window_width >= 900.0)
        + if compact {
            0
        } else {
            3 + usize::from(markdown)
        }
        + if window_width >= 1400.0 { 2 } else { 0 };
    (window_width - 150.0 - toolbar_buttons as f32 * 90.0).clamp(120.0, 1500.0)
}

fn display_status(status: &str) -> String {
    status
        .replace("\\\\?\\UNC\\", "\\\\")
        .replace("\\\\?\\", "")
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn tabs_never_overlap_toolbar() {
        for width in (600..=3840).step_by(20) {
            let width = width as f32;
            let compact = width < 980.0;
            for markdown in [false, true] {
                let tabs = tab_strip_width(width, compact, markdown);
                let buttons = 3
                    + usize::from(width >= 900.0)
                    + if compact {
                        0
                    } else {
                        3 + usize::from(markdown)
                    }
                    + if width >= 1400.0 { 2 } else { 0 };
                assert!((120.0..=1500.0).contains(&tabs));
                if width >= 1000.0 {
                    assert!(
                        tabs + buttons as f32 * 90.0 <= width,
                        "tabs overlap toolbar at width {width}"
                    );
                }
            }
        }
    }

    #[test]
    fn tab_strip_grows_with_window() {
        assert!(tab_strip_width(1800.0, false, false) > tab_strip_width(1100.0, false, false));
    }

    #[test]
    fn status_strips_extended_path_prefix() {
        assert_eq!(display_status(r"Saved \\?\C:\a\b.py"), r"Saved C:\a\b.py");
        assert_eq!(display_status(r"\\?\UNC\srv\share\f"), r"\\srv\share\f");
        assert_eq!(display_status("Line 3"), "Line 3");
    }
}
