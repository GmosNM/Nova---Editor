use super::*;

fn diagnostic_bucket(severity: u32) -> usize {
    (severity.clamp(1, 4) - 1) as usize
}

fn diagnostic_severity_label(severity: u32) -> &'static str {
    match severity.clamp(1, 4) {
        1 => "Error",
        2 => "Warning",
        3 => "Info",
        _ => "Hint",
    }
}

impl EditorApp {
    pub(super) fn show_welcome(&mut self, ctx: &egui::Context) {
        let mut done = false;
        egui::Window::new("Welcome to Nova")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("Open a folder to browse and search your project.");
                ui.label(format!("Command palette: {}", self.config.keys.command_palette));
                ui.label(format!("Open file: {}     Open folder: {}", self.config.keys.open_file, self.config.keys.open_workspace));
                ui.label(format!("Save: {}     Save As: {}", self.config.keys.save, self.config.keys.save_as));
                ui.label(format!("Find in files: {}     Settings: use the command palette", self.config.keys.find_in_files));
                ui.separator();
                ui.label("Vim mode is on by default: press i to type, Esc to return to normal mode.");
                ui.label("For direct typing, turn off Vim editing mode in Settings.");
                ui.label("Choose Help: Welcome and shortcuts in the command palette to see this again.");
                ui.label("F6 switches focus between the editor and Explorer; Tab moves between controls.");
                done = ui.button("Get started").clicked();
            });
        if done || ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.welcome_open = false;
            self.config.onboarding_complete = true;
            self.base_config.onboarding_complete = true;
            if let Some(directory) = self.config_dir.as_deref() {
                if let Err(error) = save_editor_config(directory, &self.base_config) {
                    self.status = format!("Could not save welcome preference: {error}");
                }
            } else {
                self.status =
                    "Could not save welcome preference: settings directory unavailable".into();
            }
        }
    }

    pub(super) fn show_search_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut options_changed = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("FIND").strong().color(self.palette.muted));
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.search.query)
                    .hint_text("Search this file")
                    .desired_width(260.0),
            );
            add_text_edit_context_menu(&response, ctx, &self.search.query);
            let request_search_focus = self.search.focus_pending;
            if request_search_focus {
                response.request_focus();
                self.search.focus_pending = false;
            }
            self.search.input_focused = response.has_focus() || request_search_focus;

            if response.changed() {
                self.set_search_query(self.search.query.clone());
            }
            if (response.has_focus() || response.lost_focus())
                && ctx.input(|input| input.key_pressed(Key::Enter))
            {
                let backwards = ctx.input(|input| input.modifiers.shift);
                self.navigate_search(backwards);
                response.request_focus();
                self.search.input_focused = true;
            }
            if ui
                .add(egui::Button::new("↑").sense(egui::Sense::CLICK))
                .clicked()
            {
                self.navigate_search(true);
                response.request_focus();
                self.search.input_focused = true;
            }
            if ui
                .add(egui::Button::new("↓").sense(egui::Sense::CLICK))
                .clicked()
            {
                self.navigate_search(false);
                response.request_focus();
                self.search.input_focused = true;
            }
            let match_count = self.search.matches.len();
            let count_text = match self.search.current {
                Some(index) => format!("{} of {match_count}", index + 1),
                None if match_count == 0 && !self.search.query.is_empty() => {
                    "No matches".to_owned()
                }
                None => format!("{match_count} matches"),
            };
            ui.label(RichText::new(count_text).small().color(self.palette.muted));
            if ui
                .add(
                    egui::Button::selectable(
                        self.search.case_sensitive,
                        RichText::new("Aa").strong(),
                    )
                    .sense(egui::Sense::CLICK),
                )
                .on_hover_text("Match case")
                .clicked()
            {
                self.search.case_sensitive = !self.search.case_sensitive;
                options_changed = true;
            }
            if ui
                .add(
                    egui::Button::selectable(
                        self.search.whole_word,
                        RichText::new("ab").strong(),
                    )
                    .sense(egui::Sense::CLICK),
                )
                .on_hover_text("Match whole word")
                .clicked()
            {
                self.search.whole_word = !self.search.whole_word;
                options_changed = true;
            }
            if ui
                .add(
                    egui::Button::selectable(self.search.regex, RichText::new(".*").strong())
                        .sense(egui::Sense::CLICK),
                )
                .on_hover_text("Use regular expression")
                .clicked()
            {
                self.search.regex = !self.search.regex;
                options_changed = true;
            }
            if ui
                .add(egui::Button::new("×").sense(egui::Sense::CLICK))
                .on_hover_text("Close search (Esc)")
                .clicked()
            {
                self.close_search();
            }
        });
        if options_changed {
            self.refresh_search_options();
        }
        ui.horizontal(|ui| {
            ui.label("REPLACE");
            let replacement = ui.add(
                egui::TextEdit::singleline(&mut self.replace_text)
                    .hint_text("Replace with")
                    .desired_width(260.0),
            );
            add_text_edit_context_menu(&replacement, ctx, &self.replace_text);
            self.search.input_focused |= replacement.has_focus();
            if ui
                .add(egui::Button::new("Replace").sense(egui::Sense::CLICK))
                .clicked()
            {
                self.replace_matches(false);
            }
            if ui
                .add(egui::Button::new("Replace all").sense(egui::Sense::CLICK))
                .clicked()
            {
                self.replace_matches(true);
            }
        });
        if self.search.open
            && self.search.input_focused
            && ctx.input(|input| input.key_pressed(Key::Escape))
        {
            self.close_search();
        }
    }

    pub(super) fn replace_matches(&mut self, all: bool) {
        let matches = if all {
            self.search.matches.clone()
        } else {
            self.search
                .current
                .and_then(|index| self.search.matches.get(index))
                .copied()
                .into_iter()
                .collect()
        };
        if matches.is_empty() {
            self.status = "No match to replace".to_owned();
            return;
        }
        self.undo_group_active = false;
        self.record_undo();
        let replacement = self.replace_text.clone();
        for found in matches.iter().rev() {
            self.replace_lsp_range(found.start, found.end, &replacement);
        }
        self.undo_group_active = false;
        self.changed();
        self.status = format!("Replaced {} match(es)", matches.len());
    }

    pub(super) fn show_goto(&mut self, ctx: &egui::Context) {
        let mut visible = self.goto_open;
        let mut go = false;
        egui::Window::new("Go to Line")
            .open(&mut visible)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let response = ui
                    .add(egui::TextEdit::singleline(&mut self.goto_line).hint_text("Line number"));
                add_text_edit_context_menu(&response, ctx, &self.goto_line);
                if self.goto_focus {
                    response.request_focus();
                    self.goto_focus = false;
                }
                go = ui.button("Go").clicked()
                    || (response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if go {
            match self.goto_line.trim().parse::<usize>() {
                Ok(line) if line > 0 && line <= self.lines.len() => {
                    self.row = line - 1;
                    self.col = 0;
                    self.scroll_row = self.row;
                    self.display_scroll_row = self.row as f32;
                    self.wheel_scroll_remainder = 0.0;
                    self.scroll_col = 0;
                    self.selection_anchor = None;
                    self.status = format!("Line {line}");
                    visible = false;
                }
                _ => self.status = format!("Enter a line from 1 to {}", self.lines.len()),
            }
        }
        self.goto_open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn show_open_folder(&mut self, ctx: &egui::Context) {
        let mut visible = self.open_folder_open;
        let mut open = false;
        let mut browse = false;
        egui::Window::new("Open Folder")
            .open(&mut visible)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("Type or paste a folder path:");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.open_folder_path)
                        .desired_width(460.0)
                        .hint_text(r"C:\Users\you\project"),
                );
                add_text_edit_context_menu(&response, ctx, &self.open_folder_path);
                if self.open_folder_focus {
                    response.request_focus();
                    self.open_folder_focus = false;
                }
                let entered =
                    response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                ui.horizontal(|ui| {
                    open = ui.button("Open").clicked() || entered;
                    browse = ui.button("Browse…").clicked();
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if browse {
            visible = false;
            self.browse_workspace();
        } else if open {
            let text = self.open_folder_path.trim().trim_matches('"');
            let path = PathBuf::from(text);
            if text.is_empty() {
                self.status = "Enter a folder path".to_string();
            } else if path.is_dir() {
                visible = false;
                self.open_workspace_path(path);
            } else {
                self.status = format!("Not a folder: {text}");
            }
        }
        self.open_folder_open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn show_recent(&mut self, ctx: &egui::Context) {
        let mut visible = self.recent_open;
        let mut selected_file = None;
        let mut selected_workspace = None;
        egui::Window::new("Recent")
            .open(&mut visible)
            .default_size([500.0, 320.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.strong("Files");
                    if self.recent_files.is_empty() {
                        ui.label("No recent files");
                    }
                    for path in &self.recent_files {
                        if ui.button(path.display().to_string()).clicked() {
                            selected_file = Some(path.clone());
                        }
                    }
                    ui.separator();
                    ui.strong("Workspaces");
                    if self.recent_workspaces.is_empty() {
                        ui.label("No recent workspaces");
                    }
                    for path in &self.recent_workspaces {
                        if ui.button(path.display().to_string()).clicked() {
                            selected_workspace = Some(path.clone());
                        }
                    }
                });
            });
        if let Some(path) = selected_file {
            self.open_path(path);
            visible = false;
        }
        if let Some(path) = selected_workspace {
            self.open_workspace_path(path);
            visible = false;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.recent_open = visible;
    }

    pub(super) fn show_diagnostics(&mut self, ctx: &egui::Context) {
        let mut visible = self.diagnostics_open;
        let mut selected = None;
        let roots = self.workspace.roots().to_vec();
        let active = self
            .file
            .as_ref()
            .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()));
        let mut filters = self.problems_filters;
        let mut workspace_scope = self.problems_workspace_scope;
        let mut all = self.lsp.diagnostics_in_roots(&roots);
        if let Some(active_path) = active.as_ref() {
            all.retain(|(path, _)| path != active_path);
            all.extend(
                self.lsp
                    .diagnostics_for_path(active_path)
                    .into_iter()
                    .map(|diagnostic| (active_path.clone(), diagnostic)),
            );
            all.sort_by(|left, right| {
                left.0
                    .cmp(&right.0)
                    .then(left.1.line.cmp(&right.1.line))
                    .then(left.1.start.cmp(&right.1.start))
                    .then(left.1.severity.cmp(&right.1.severity))
            });
        }
        egui::Window::new("Problems")
            .open(&mut visible)
            .default_size([720.0, 360.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Scope");
                    ui.selectable_value(&mut workspace_scope, false, "Active file");
                    ui.selectable_value(&mut workspace_scope, true, "All workspace folders");
                });
                let scoped: Vec<&(PathBuf, Diagnostic)> = all
                    .iter()
                    .filter(|(path, _)| {
                        workspace_scope || active.as_deref().is_some_and(|active| active == path)
                    })
                    .collect();
                let mut counts = [0usize; 4];
                for (_, diagnostic) in &scoped {
                    counts[diagnostic_bucket(diagnostic.severity)] += 1;
                }
                let names = ["Errors", "Warnings", "Info", "Hints"];
                ui.horizontal_wrapped(|ui| {
                    for index in 0..4 {
                        let label = format!("{} ({})", names[index], counts[index]);
                        if ui
                            .add(egui::Button::selectable(filters[index], label))
                            .clicked()
                        {
                            filters[index] = !filters[index];
                        }
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label("Diagnostics published by language servers; unopened files may not be analyzed.");
                    let mut shown = 0usize;
                    for (path, diagnostic) in &scoped {
                        let bucket = diagnostic_bucket(diagnostic.severity);
                        if !filters[bucket] {
                            continue;
                        }
                        shown += 1;
                        let label = format!(
                            "{}:{}:{}  {}  {}",
                            workspace_relative_label(&roots, path),
                            diagnostic.line + 1,
                            diagnostic.start + 1,
                            diagnostic_severity_label(diagnostic.severity),
                            diagnostic.message
                        );
                        let color = match diagnostic_bucket(diagnostic.severity) {
                            0 => Color32::from_rgb(240, 96, 96),
                            1 => Color32::from_rgb(232, 180, 88),
                            2 => Color32::from_rgb(112, 168, 240),
                            _ => self.palette.muted,
                        };
                        if ui
                            .selectable_label(false, RichText::new(label).color(color))
                            .clicked()
                        {
                            selected = Some((path.clone(), diagnostic.line, diagnostic.start));
                        }
                    }
                    if shown == 0 {
                        if all.is_empty() {
                            ui.label("No workspace diagnostics reported. Open a workspace and a supported file.");
                        } else {
                            ui.label("No problems match the current filters.");
                        }
                    }
                });
            });
        self.problems_filters = filters;
        self.problems_workspace_scope = workspace_scope;
        if let Some((path, line, col)) = selected {
            self.store_active_syntax_state();
            let open_result = self.tabs.open_path(path);
            self.load_active_syntax_state();
            match open_result {
                Ok(_) => {
                    self.adopt_active_tab_in_split();
                    self.reset_search_for_active_document();
                    self.lsp_document_sync_needed = true;
                    self.focus_initialized = false;
                    self.row = (line as usize).min(self.lines.len() - 1);
                    self.col = utf16_column_to_char_index(&self.lines[self.row], col);
                    self.scroll_row = self.row;
                    self.display_scroll_row = self.row as f32;
                    self.wheel_scroll_remainder = 0.0;
                    self.scroll_col = 0;
                    self.editor_focus_pending = true;
                    visible = false;
                }
                Err(error) => self.status = format!("Could not open diagnostic: {error}"),
            }
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.diagnostics_open = visible;
    }

    pub(super) fn show_settings(&mut self, ctx: &egui::Context) {
        let mut visible = self.settings_open;
        let mut save = false;
        egui::Window::new("Settings")
            .open(&mut visible)
            .default_size([500.0, 500.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add(
                        egui::Slider::new(&mut self.settings_draft.font_size, 10.0..=19.0)
                            .text("Font size"),
                    );
                    ui.horizontal(|ui| {
                        ui.label("Theme");
                        ui.selectable_value(
                            &mut self.settings_draft.theme,
                            ThemeChoice::Dark,
                            "Dark",
                        );
                        ui.selectable_value(
                            &mut self.settings_draft.theme,
                            ThemeChoice::Light,
                            "Light",
                        );
                    });
                    ui.checkbox(&mut self.settings_draft.autosave, "Autosave");
                    ui.add(
                        egui::DragValue::new(&mut self.settings_draft.autosave_interval_secs)
                            .range(1..=86400)
                            .prefix("Autosave interval (seconds): "),
                    );
                    ui.checkbox(&mut self.settings_draft.word_wrap, "Word wrap");
                    ui.add(
                        egui::Slider::new(&mut self.settings_draft.indent_size, 1..=8)
                            .text("Indentation (spaces)"),
                    );
                    ui.checkbox(
                        &mut self.settings_draft.format_on_save,
                        "Format on save (requires a language server)",
                    );
                    ui.checkbox(&mut self.settings_draft.inlay_hints, "Inlay hints");
                    ui.checkbox(&mut self.settings_draft.vim_mode, "Vim editing mode");
                    ui.separator();
                    ui.label(RichText::new("Editor appearance and motion").strong());
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.settings_draft.breadcrumbs, "Breadcrumbs");
                        ui.checkbox(&mut self.settings_draft.indent_guides, "Indentation guides");
                        ui.checkbox(&mut self.settings_draft.minimap, "Minimap / overview ruler");
                        ui.checkbox(&mut self.settings_draft.sticky_scroll, "Sticky scroll");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.settings_draft.smooth_scroll, "Smooth scrolling");
                        ui.checkbox(&mut self.settings_draft.smooth_caret, "Smooth cursor motion");
                        ui.checkbox(&mut self.settings_draft.cursor_blink, "Blinking cursor");
                        ui.checkbox(&mut self.settings_draft.reduced_motion, "Reduced motion");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Cursor style");
                        for style in [
                            settings::CursorStyle::Block,
                            settings::CursorStyle::Line,
                            settings::CursorStyle::Underline,
                        ] {
                            ui.selectable_value(
                                &mut self.settings_draft.cursor_style,
                                style,
                                style.label(),
                            );
                        }
                    });
                    ui.label("Reduced motion disables smooth scrolling, smooth cursor motion and cursor blinking.");
                    ui.separator();
                    ui.label("AI provider");
                    let providers = [
                        (settings::AiProvider::GitHubCopilot, "GitHub Copilot"),
                        (settings::AiProvider::Qoder, "Qoder"),
                        (settings::AiProvider::CustomCommand, "Custom command"),
                    ];
                    ui.horizontal(|ui| {
                        for (provider, label) in providers {
                            let active = self.settings_draft.ai.provider == provider;
                            if ui.selectable_label(active, label).clicked() {
                                self.settings_draft.ai.set_provider(provider);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Command");
                        let response =
                            ui.text_edit_singleline(&mut self.settings_draft.ai.command);
                        add_text_edit_context_menu(
                            &response,
                            ui.ctx(),
                            &self.settings_draft.ai.command,
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Arguments");
                        let response =
                            ui.text_edit_singleline(&mut self.settings_draft.ai.arguments);
                        add_text_edit_context_menu(
                            &response,
                            ui.ctx(),
                            &self.settings_draft.ai.arguments,
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Build/check command (optional)");
                        let response =
                            ui.text_edit_singleline(&mut self.settings_draft.ai.build_command);
                        add_text_edit_context_menu(
                            &response,
                            ui.ctx(),
                            &self.settings_draft.ai.build_command,
                        );
                    });
                    ui.label("Custom build commands run in PowerShell at the workspace root and can execute project code.");
                    ui.label("GitHub Copilot CLI default: copilot  -p. Qoder CLI default: qoder  -p. Use {prompt} for a custom argument.");
                    match self.settings_draft.ai.provider {
                        settings::AiProvider::GitHubCopilot => {
                            ui.separator();
                            ui.label(RichText::new("GitHub Copilot sign-in").strong());
                            ui.label("Sign in through your browser. Copilot CLI manages your credentials; Nova does not save them.");
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.ai_chat.login.pending(),
                                        egui::Button::new("Sign in with GitHub"),
                                    )
                                    .clicked()
                                {
                                    self.ai_chat.login.start_browser(&self.settings_draft.ai.command);
                                }
                                if self.ai_chat.login.pending() && ui.button("Cancel sign-in").clicked() {
                                    self.ai_chat.login.cancel();
                                }
                            });
                            if !self.ai_chat.login.message.is_empty() {
                                ui.label(&self.ai_chat.login.message);
                            }
                            if !self.ai_chat.login.details.is_empty() {
                                ui.label("CLI output (if your browser did not open, copy the URL below):");
                                ui.add(
                                    egui::Label::new(&self.ai_chat.login.details).selectable(true),
                                );
                            }
                            ui.label("Copilot CLI may use existing environment tokens before a saved login.");
                        }
                        settings::AiProvider::Qoder => {
                            ui.separator();
                            ui.label(RichText::new("Qoder sign-in").strong());
                            ui.label("Sign in through your browser. Qoder CLI manages your credentials; Nova does not save them.");
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.ai_chat.login.pending(),
                                        egui::Button::new("Sign in with Qoder"),
                                    )
                                    .clicked()
                                {
                                    self.ai_chat
                                        .login
                                        .start_qoder_browser(&self.settings_draft.ai.command);
                                }
                                if self.ai_chat.login.pending() && ui.button("Cancel sign-in").clicked() {
                                    self.ai_chat.login.cancel();
                                }
                            });
                            if !self.ai_chat.login.message.is_empty() {
                                ui.label(&self.ai_chat.login.message);
                            }
                            if !self.ai_chat.login.details.is_empty() {
                                ui.label("CLI output (if your browser did not open, copy the URL below):");
                                ui.add(
                                    egui::Label::new(&self.ai_chat.login.details).selectable(true),
                                );
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.ai_chat.qoder.loading()
                                            && !self.ai_chat.login.pending(),
                                        egui::Button::new("Fetch account info"),
                                    )
                                    .clicked()
                                {
                                    self.ai_chat
                                        .qoder
                                        .fetch(&self.settings_draft.ai.command);
                                }
                            });
                            if !self.ai_chat.qoder.message.is_empty() {
                                ui.label(&self.ai_chat.qoder.message);
                            }
                            if !self.ai_chat.qoder.details.is_empty() {
                                ui.add(
                                    egui::Label::new(&self.ai_chat.qoder.details).selectable(true),
                                );
                            }
                            ui.label("Install Qoder CLI: irm https://qoder.com/install.ps1 | iex");
                            ui.label("Qoder CLI may use an existing QODER_PERSONAL_ACCESS_TOKEN before a saved login.");
                        }
                        settings::AiProvider::CustomCommand => {}
                    }
                    ui.separator();
                    ui.label(RichText::new("Language servers").strong());
                    ui.label("Type checking and import/search settings for all language servers.");
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Type checking");
                        for mode in [
                            settings::TypeCheckingMode::ServerDefault,
                            settings::TypeCheckingMode::Off,
                            settings::TypeCheckingMode::Basic,
                            settings::TypeCheckingMode::Standard,
                            settings::TypeCheckingMode::Strict,
                        ] {
                            ui.selectable_value(
                                &mut self.settings_draft.lsp.type_checking_mode,
                                mode,
                                mode.label(),
                            );
                        }
                    });
                    ui.label("Extra paths (one per line, relative to the workspace or absolute)");
                    let extra_paths_response = ui.add(
                        egui::TextEdit::multiline(&mut self.settings_draft.lsp.extra_paths)
                            .desired_rows(3)
                            .desired_width(460.0)
                            .hint_text("libs\nexternal/stubs"),
                    );
                    add_text_edit_context_menu(
                        &extra_paths_response,
                        ui.ctx(),
                        &self.settings_draft.lsp.extra_paths,
                    );
                    ui.label("Pyright receives python.analysis.typeCheckingMode and extraPaths. Other servers receive typeCheckingMode/extraPaths where supported, and existing extra paths are added as workspace folders.");
                    ui.collapsing("Advanced per-server settings (JSON)", |ui| {
                        ui.label("Optional object keyed by LSP configuration section, for example:");
                        ui.label("{\"rust-analyzer\": {\"checkOnSave\": true}}");
                        let server_settings_response = ui.add(
                            egui::TextEdit::multiline(
                                &mut self.settings_draft.lsp.server_settings,
                            )
                            .desired_rows(4)
                            .desired_width(460.0)
                            .code_editor(),
                        );
                        add_text_edit_context_menu(
                            &server_settings_response,
                            ui.ctx(),
                            &self.settings_draft.lsp.server_settings,
                        );
                    });
                    ui.separator();
                    ui.label(RichText::new("Python interpreter").strong());
                    ui.label("Interpreter used by Pyright for diagnostics and completions.");
                    let workspace_root = self.workspace.root().map(Path::to_path_buf);
                    let detected = lsp::detect_python_environments(
                        workspace_root.as_deref(),
                        self.file.as_deref(),
                    );
                    let selected = self.settings_draft.python.interpreter.trim().to_owned();
                    let selected_text = if selected.is_empty() {
                        "Automatic (detect venv/conda)".to_owned()
                    } else {
                        selected.clone()
                    };
                    egui::ComboBox::from_id_salt("python-interpreter-picker")
                        .width(360.0)
                        .selected_text(selected_text)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    selected.is_empty(),
                                    "Automatic (detect venv/conda)",
                                )
                                .clicked()
                            {
                                self.settings_draft.python.interpreter.clear();
                            }
                            for environment in &detected {
                                let value = environment.interpreter.to_string_lossy().into_owned();
                                let label =
                                    format!("{}  —  {}", environment.label, environment.interpreter.display());
                                let active = selected.eq_ignore_ascii_case(&value);
                                if ui.selectable_label(active, label).clicked() {
                                    self.settings_draft.python.interpreter = value;
                                }
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.label("Path");
                        let path_response = ui.add(
                            egui::TextEdit::singleline(
                                &mut self.settings_draft.python.interpreter,
                            )
                            .hint_text("Leave blank for automatic detection")
                            .desired_width(360.0),
                        );
                        add_text_edit_context_menu(
                            &path_response,
                            ui.ctx(),
                            &self.settings_draft.python.interpreter,
                        );
                    });
                    let configured = self.settings_draft.python.interpreter.trim().to_owned();
                    if let Some(environment) = lsp::resolve_python_environment(
                        workspace_root.as_deref(),
                        self.file.as_deref(),
                        &configured,
                    ) {
                        if !configured.is_empty() && !environment.interpreter.is_file() {
                            ui.label(
                                RichText::new(format!(
                                    "Interpreter not found: {}",
                                    environment.interpreter.display()
                                ))
                                .color(self.palette.accent),
                            );
                        } else {
                            ui.label(format!(
                                "Pyright pythonPath: {}",
                                environment.interpreter.display()
                            ));
                        }
                        if let Some(venv_path) = environment.venv_path {
                            ui.label(format!(
                                "Pyright venvPath: {}",
                                venv_path.display()
                            ));
                        }
                    } else {
                        ui.label(
                            "No virtualenv or conda environment detected; Pyright will search PATH.",
                        );
                    }
                    ui.separator();
                    ui.label(RichText::new("Workspace settings").strong());
                    if let Some(root) = workspace_root.as_deref() {
                        ui.label(format!(
                            "Sparse overrides for this workspace: {}",
                            settings::workspace_settings_path(root).display()
                        ));
                        ui.collapsing("Workspace overrides", |ui| {
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.font_size.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Font size")
                                    .on_hover_text("Override font size for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.font_size = if enabled {
                                        Some(self.settings_draft.font_size)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.font_size.as_mut() {
                                    ui.add(egui::Slider::new(value, 10.0..=19.0).text("workspace"));
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({:.0})",
                                            self.settings_draft.font_size
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.word_wrap.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Word wrap")
                                    .on_hover_text("Override word wrap for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.word_wrap = if enabled {
                                        Some(self.settings_draft.word_wrap)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.word_wrap.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.word_wrap { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.indent_size.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Indentation")
                                    .on_hover_text("Override indentation for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.indent_size = if enabled {
                                        Some(self.settings_draft.indent_size)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.indent_size.as_mut() {
                                    ui.add(egui::Slider::new(value, 1..=8).text("spaces"));
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            self.settings_draft.indent_size
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.format_on_save.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Format on save")
                                    .on_hover_text("Override format on save for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.format_on_save = if enabled {
                                        Some(self.settings_draft.format_on_save)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.format_on_save.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.format_on_save { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.inlay_hints.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Inlay hints")
                                    .on_hover_text("Override inlay hints for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.inlay_hints = if enabled {
                                        Some(self.settings_draft.inlay_hints)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.inlay_hints.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.inlay_hints { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Language server type checking");
                                let current = self.workspace_settings_draft.lsp_type_checking_mode;
                                egui::ComboBox::from_id_salt("workspace-type-checking")
                                    .selected_text(
                                        current
                                            .map(settings::TypeCheckingMode::label)
                                            .unwrap_or("Inherit global"),
                                    )
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(current.is_none(), "Inherit global")
                                            .clicked()
                                        {
                                            self.workspace_settings_draft.lsp_type_checking_mode = None;
                                        }
                                        for mode in [
                                            settings::TypeCheckingMode::ServerDefault,
                                            settings::TypeCheckingMode::Off,
                                            settings::TypeCheckingMode::Basic,
                                            settings::TypeCheckingMode::Standard,
                                            settings::TypeCheckingMode::Strict,
                                        ] {
                                            if ui
                                                .selectable_label(current == Some(mode), mode.label())
                                                .clicked()
                                            {
                                                self.workspace_settings_draft.lsp_type_checking_mode =
                                                    Some(mode);
                                            }
                                        }
                                    });
                            });
                            let mut override_extra =
                                self.workspace_settings_draft.lsp_extra_paths.is_some();
                            if ui
                                .checkbox(&mut override_extra, "Language server extra paths")
                                .on_hover_text("Override extra paths for this workspace")
                                .changed()
                            {
                                self.workspace_settings_draft.lsp_extra_paths = if override_extra {
                                    Some(self.settings_draft.lsp.extra_paths.clone())
                                } else {
                                    None
                                };
                            }
                            if let Some(extra) = self.workspace_settings_draft.lsp_extra_paths.as_mut() {
                                let response = ui.add(
                                    egui::TextEdit::multiline(extra)
                                        .desired_rows(3)
                                        .desired_width(460.0)
                                        .hint_text("libs\nexternal/stubs"),
                                );
                                let current = extra.clone();
                                add_text_edit_context_menu(&response, ui.ctx(), &current);
                            } else {
                                ui.label(
                                    RichText::new("Extra paths: inherited from global settings")
                                        .small()
                                        .color(self.palette.muted),
                                );
                            }
                            let mut override_server =
                                self.workspace_settings_draft.lsp_server_settings.is_some();
                            if ui
                                .checkbox(&mut override_server, "Per-server settings (JSON)")
                                .on_hover_text("Override language server settings for this workspace")
                                .changed()
                            {
                                self.workspace_settings_draft.lsp_server_settings = if override_server {
                                    Some(self.settings_draft.lsp.server_settings.clone())
                                } else {
                                    None
                                };
                            }
                            if let Some(settings_text) =
                                self.workspace_settings_draft.lsp_server_settings.as_mut()
                            {
                                let response = ui.add(
                                    egui::TextEdit::multiline(settings_text)
                                        .desired_rows(4)
                                        .desired_width(460.0)
                                        .code_editor()
                                        .hint_text("{\"rust-analyzer\": {\"checkOnSave\": true}}"),
                                );
                                let current = settings_text.clone();
                                add_text_edit_context_menu(&response, ui.ctx(), &current);
                                ui.label(
                                    RichText::new("Workspace JSON is merged over the global server settings.")
                                        .small()
                                        .color(self.palette.muted),
                                );
                            } else {
                                ui.label(
                                    RichText::new("Per-server settings: inherited from global settings")
                                        .small()
                                        .color(self.palette.muted),
                                );
                            }
                        });
                    } else {
                        ui.label("Open a workspace folder to configure per-workspace overrides.");
                    }
                    ui.separator();
                    ui.label(RichText::new("Terminal").strong());
                    ui.label("Shell profile used for new and restarted terminal sessions.");
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Shell");
                        for shell in [
                            settings::TerminalShell::PowerShell,
                            settings::TerminalShell::Pwsh,
                            settings::TerminalShell::Cmd,
                            settings::TerminalShell::Bash,
                            settings::TerminalShell::Wsl,
                            settings::TerminalShell::Custom,
                        ] {
                            ui.selectable_value(
                                &mut self.settings_draft.terminal.shell,
                                shell,
                                shell.label(),
                            );
                        }
                    });
                    if self.settings_draft.terminal.shell == settings::TerminalShell::Custom {
                        ui.horizontal(|ui| {
                            ui.label("Command line");
                            let response = ui.add(
                                egui::TextEdit::singleline(
                                    &mut self.settings_draft.terminal.custom_command,
                                )
                                .hint_text("program and arguments, e.g. nu.exe")
                                .desired_width(360.0),
                            );
                            add_text_edit_context_menu(
                                &response,
                                ui.ctx(),
                                &self.settings_draft.terminal.custom_command,
                            );
                        });
                    }
                    ui.label(format!(
                        "Command: {}",
                        self.settings_draft.terminal.command_line()
                    ));
                    ui.separator();
                    ui.label("Shortcuts (e.g. Ctrl+S, Shift+F12)");
                    macro_rules! key_field {
                        ($label:literal, $field:ident) => {
                            ui.horizontal(|ui| {
                                ui.label($label);
                                let response =
                                    ui.text_edit_singleline(&mut self.settings_draft.keys.$field);
                                add_text_edit_context_menu(
                                    &response,
                                    ui.ctx(),
                                    &self.settings_draft.keys.$field,
                                );
                            });
                        };
                    }
                    key_field!("Quick open", quick_open);
                    key_field!("Command palette", command_palette);
                    key_field!("Run project", project_run);
                    key_field!("Test project", project_test);
                    key_field!("Find in files", find_in_files);
                    key_field!("Find", search);
                    key_field!("Save", save);
                    key_field!("Save As", save_as);
                    key_field!("Markdown preview", markdown_preview);
                    key_field!("Split editor", split_editor);
                    key_field!("Open file", open_file);
                    key_field!("New tab", new_tab);
                    key_field!("Close tab", close_tab);
                    key_field!("Next tab", next_tab);
                    key_field!("Open workspace", open_workspace);
                    key_field!("Terminal", terminal);
                    key_field!("Undo", undo);
                    key_field!("Redo", redo);
                    key_field!("Completion", completion);
                    key_field!("Hover", hover);
                    key_field!("Definition", definition);
                    key_field!("Signature help", signature_help);
                    key_field!("Rename", rename_symbol);
                    key_field!("References", find_references);
                    key_field!("Go to line", goto_line);
                    key_field!("Format document", format_document);
                    key_field!("Quick fix", quick_fix);
                    key_field!("Word wrap", toggle_wrap);
                    key_field!("Toggle comment", toggle_comment);
                    save = ui.button("Save settings").clicked();
                });
            });
        if save {
            let previous_lsp = self.config.lsp.clone();
            let previous_python = self.config.python.clone();
            let keys = serde_json::to_value(&self.settings_draft.keys);
            let valid = keys
                .ok()
                .and_then(|value| {
                    value.as_object().map(|map| {
                        map.values()
                            .all(|value| value.as_str().is_some_and(valid_shortcut))
                    })
                })
                .unwrap_or(false);
            let server_settings_valid = |text: &str| {
                let trimmed = text.trim();
                trimmed.is_empty()
                    || serde_json::from_str::<std::collections::BTreeMap<String, serde_json::Value>>(
                        trimmed,
                    )
                    .is_ok()
            };
            let workspace_server_valid = self
                .workspace_settings_draft
                .lsp_server_settings
                .as_deref()
                .is_none_or(server_settings_valid);
            if !valid {
                self.status = "Invalid shortcut in settings".to_owned();
            } else if !server_settings_valid(&self.settings_draft.lsp.server_settings) {
                self.status = "Invalid language server settings JSON".to_owned();
            } else if !workspace_server_valid {
                self.status = "Invalid workspace language server settings JSON".to_owned();
            } else if let Some(directory) = self.config_dir.as_deref() {
                match save_editor_config(directory, &self.settings_draft) {
                    Ok(()) => {
                        self.base_config = self.settings_draft.clone();
                        let workspace_root = self.workspace.root().map(Path::to_path_buf);
                        let workspace_result = match workspace_root.as_deref() {
                            Some(root) => settings::save_workspace_settings(
                                root,
                                &self.workspace_settings_draft,
                            ),
                            None => Ok(()),
                        };
                        let apply = |editor: &mut Self| {
                            editor.apply_effective_config();
                            let mut visuals = match editor.config.theme {
                                ThemeChoice::Dark => egui::Visuals::dark(),
                                ThemeChoice::Light => egui::Visuals::light(),
                            };
                            visuals.panel_fill = editor.palette.panel;
                            visuals.window_fill = editor.palette.panel;
                            visuals.extreme_bg_color = editor.palette.bg;
                            ctx.set_visuals(visuals);
                            if editor.config.lsp != previous_lsp
                                || editor.config.python != previous_python
                            {
                                editor.sync_lsp_document();
                            }
                        };
                        match workspace_result {
                            Ok(()) => {
                                if workspace_root.is_some() {
                                    self.workspace_settings = self.workspace_settings_draft.clone();
                                }
                                apply(self);
                                self.status = "Settings saved".to_owned();
                                visible = false;
                            }
                            Err(error) => {
                                apply(self);
                                self.status =
                                    format!("Could not save workspace settings: {error}");
                            }
                        }
                    }
                    Err(error) => self.status = format!("Could not save settings: {error}"),
                }
            } else {
                self.status = "Settings directory is unavailable".to_owned();
            }
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.settings_open = visible;
    }

    pub(super) fn request_editor_action(&mut self, format: bool) {
        self.action_snapshot = Some(self.document_snapshot());
        self.format_on_save_pending = None;
        let sent = if format {
            let tab_size = self.config.indent_size.clamp(1, 16) as u32;
            self.lsp.request_format_with_tab_size(tab_size)
        } else {
            self.lsp.request_quick_fix(self.lsp_cursor_position())
        };
        if sent {
            self.status = if format {
                "Formatting document..."
            } else {
                "Finding code actions..."
            }
            .to_owned();
        } else {
            self.action_snapshot = None;
            self.status = "This action requires an active language server".to_owned();
        }
    }

    pub(super) fn request_organize_imports(&mut self) {
        self.action_snapshot = Some(self.document_snapshot());
        self.format_on_save_pending = None;
        if self.lsp.request_organize_imports() {
            self.status = "Organizing imports...".to_owned();
        } else {
            self.action_snapshot = None;
            self.status = "Organize imports requires an active language server".to_owned();
        }
    }

    pub(super) fn apply_editor_action(
        &mut self,
        edits: Vec<lsp::DocumentEdit>,
    ) -> Result<usize, String> {
        if edits.is_empty() {
            self.action_snapshot = None;
            return Ok(0);
        }
        let snapshot = self.action_snapshot.take();
        self.apply_workspace_edits(edits, snapshot)
    }

    pub(super) fn show_quick_fixes(&mut self, ctx: &egui::Context) {
        let mut visible = self.quick_fixes_open;
        let mut selected = None;
        let mut keep_snapshot = false;
        egui::Window::new("Code actions")
            .open(&mut visible)
            .default_size([520.0, 270.0])
            .show(ctx, |ui| {
                if self.quick_fixes.is_empty() {
                    ui.label("No code actions available at the cursor.");
                }
                for (index, action) in self.quick_fixes.iter().enumerate() {
                    let enabled = action.edits.is_ok() || action.resolvable;
                    let label = if action.kind.is_empty() {
                        action.title.clone()
                    } else {
                        format!("{}  [{}]", action.title, action.kind)
                    };
                    let response = ui.add_enabled(enabled, egui::Button::new(label));
                    if let Err(error) = &action.edits
                        && !action.resolvable
                    {
                        response.on_hover_text(error);
                    } else if response.clicked() {
                        selected = Some(index);
                    }
                }
            });
        if let Some(index) = selected {
            if let Some(action) = self.quick_fixes.get(index).cloned() {
                if action.resolvable {
                    if self.action_snapshot.is_none() {
                        self.action_snapshot = Some(self.document_snapshot());
                    }
                    if self.lsp.resolve_code_action(&action) {
                        self.status = format!("Resolving code action: {}", action.title);
                        keep_snapshot = true;
                    } else {
                        self.status = "Code action requires an active language server".to_owned();
                    }
                } else if let Ok(edits) = action.edits {
                    self.status = match self.apply_editor_action(edits) {
                        Ok(count) => format!("Applied code action to {count} file(s)"),
                        Err(error) => format!("Code action failed: {error}"),
                    };
                }
            }
            visible = false;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if !visible && !keep_snapshot {
            self.action_snapshot = None;
        }
        self.quick_fixes_open = visible;
    }
}
