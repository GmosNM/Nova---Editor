use super::*;

impl EditorApp {
    pub(super) fn handle_format_result(
        &mut self,
        result: Result<Vec<lsp::DocumentEdit>, String>,
    ) {
        let pending_save = self.format_on_save_pending.take();
        let purpose = std::mem::take(&mut self.lsp_tools.format_purpose);
        let outcome = result.and_then(|edits| self.apply_editor_action(edits));
        match outcome {
            Ok(0) => {
                self.status = if pending_save.is_some() {
                    "Saved (already formatted)".to_owned()
                } else {
                    match purpose {
                        lsp_state::FormatPurpose::OnType => "No on-type edits".to_owned(),
                        lsp_state::FormatPurpose::OnPaste => "Pasted text already formatted".to_owned(),
                        lsp_state::FormatPurpose::Selection => {
                            "Selection is already formatted".to_owned()
                        }
                        lsp_state::FormatPurpose::Save => "Saved (already formatted)".to_owned(),
                        lsp_state::FormatPurpose::Document => "Document is already formatted".to_owned(),
                    }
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
                None => {
                    self.status = match purpose {
                        lsp_state::FormatPurpose::OnType => "Formatted after typing".to_owned(),
                        lsp_state::FormatPurpose::OnPaste => "Formatted pasted text".to_owned(),
                        lsp_state::FormatPurpose::Selection => "Formatted selection".to_owned(),
                        lsp_state::FormatPurpose::Save | lsp_state::FormatPurpose::Document => {
                            "Document formatted".to_owned()
                        }
                    }
                }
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
        self.lsp_tools.format_purpose = if matches!(
            purpose,
            lsp_state::FormatPurpose::OnType | lsp_state::FormatPurpose::OnPaste
        ) {
            purpose
        } else {
            lsp_state::FormatPurpose::Document
        };
    }
}

impl EditorApp {
    fn schedule_pending_work(&self, ctx: &egui::Context, now: Instant) {
        if self.config.autosave {
            let interval = Duration::from_secs(self.config.autosave_interval_secs.max(1));
            let elapsed = now.saturating_duration_since(self.last_autosave);
            ctx.request_repaint_after(interval.saturating_sub(elapsed));
        }
        if self.config.watch_external_files
            && self.tabs.iter().any(|(_, document)| document.file.is_some())
        {
            let elapsed = now.saturating_duration_since(self.last_disk_poll);
            ctx.request_repaint_after(EXTERNAL_DISK_POLL_INTERVAL.saturating_sub(elapsed));
        }
        if self.ai_chat.pending
            || self.ai_chat.event_receiver.is_some()
            || self.ai_workspace.index.is_indexing()
            || self.ai_workspace.commit.loading
            || self.ai_workspace.terminal_suggest.loading
            || self.ai_workspace.ghost.receiver.is_some()
            || self.ai_workspace.ghost.debounce.is_pending()
            || self.ai_chat.login.pending()
            || self.ai_chat.qoder.loading()
            || self.ai_chat.validation.result.is_some()
            || self.ai_chat.run.result.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.update_check_rx.is_some()
            || self.dev_commit_check_rx.is_some()
            || self.dev_build_rx.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(150));
        } else if let Some(remaining) = self.next_update_auto_check_in() {
            ctx.request_repaint_after(remaining);
        }
        if self.quick_open_job.is_some()
            || self.find_files_job.is_some()
            || self.replace_files_job.is_some()
            || self.workspace_state.index_job.is_some()
            || self.workspace_state.symbol_job.is_some()
            || self.workspace_state.search_editor_job.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        if self
            .task_center
            .runner
            .runs
            .iter()
            .any(|run| run.status.is_running())
        {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if self.debug.needs_poll() || self.test_manager.needs_poll() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        if self.test_manager.watch || self.debug.has_active_sessions() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.schedule_git_overview(ctx);
    }
}

fn menu_action(ui: &mut egui::Ui, label: &str, action: commands::Action, pending: &mut Option<commands::Action>) {
    if ui.button(label).clicked() {
        *pending = Some(action);
        ui.close();
    }
}

fn activity_bar_button(
    ui: &mut egui::Ui,
    glyph: &str,
    label: &str,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(34.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, label)
    });
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, egui::CornerRadius::same(8), topbar_alpha(palette.accent, 40));
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(
                    if rtl_ui() { rect.right() - 2.5 } else { rect.left() },
                    rect.top() + 7.0,
                ),
                egui::vec2(2.5, rect.height() - 14.0),
            ),
            egui::CornerRadius::same(1),
            palette.accent,
        );
    } else if response.hovered() {
        painter.rect_filled(rect, egui::CornerRadius::same(8), topbar_alpha(palette.surface, 170));
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(8),
            egui::Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(13.0),
        if active { palette.accent } else { palette.muted },
    );
    response
}

impl EditorApp {
    fn show_custom_title_bar(&mut self, root_ui: &mut egui::Ui, ctx: &egui::Context) {
        let style = self.config.ui.title_bar;
        let palette = self.palette;
        let title = self
            .workspace
            .root()
            .and_then(|root| root.file_name())
            .or_else(|| self.file.as_deref().and_then(|path| path.file_name()))
            .map(|name| format!("{} - Nova", name.to_string_lossy()))
            .unwrap_or_else(|| "Nova".to_owned());
        self.ensure_logo_texture(ctx);
        let logo = self.logo_texture.as_ref().map(egui::TextureHandle::id);
        egui::Panel::top("custom-titlebar")
            .exact_size(34.0)
            .min_size(34.0)
            .max_size(34.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(root_ui, |ui| {
                let rect = ui.max_rect();
                let center_y = rect.center().y;
                ui.painter().rect_filled(rect, 0, palette.panel);
                ui.painter().line_segment(
                    [
                        egui::Pos2::new(rect.left(), rect.bottom() - 0.5),
                        egui::Pos2::new(rect.right(), rect.bottom() - 0.5),
                    ],
                    egui::Stroke::new(1.0, palette.border),
                );
                let drag_left;
                let drag_right;
                let rtl = rtl_ui();
                if style == settings::TitleBarStyle::TrafficLights {
                    let controls = [
                        ("close", Color32::from_rgb(255, 95, 86), "Close"),
                        ("minimize", Color32::from_rgb(255, 189, 46), "Minimize"),
                        ("maximize", Color32::from_rgb(39, 201, 63), "Maximize"),
                    ];
                    for (index, (id, color, tip)) in controls.into_iter().enumerate() {
                        let offset = 18.0 + index as f32 * 18.0;
                        let center = egui::Pos2::new(
                            if rtl { rect.right() - offset } else { rect.left() + offset },
                            center_y,
                        );
                        let hit = egui::Rect::from_center_size(center, egui::Vec2::splat(16.0));
                        let response = ui
                            .interact(hit, egui::Id::unique(("nova-title-light", id)), egui::Sense::click())
                            .on_hover_text(tip);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, tip)
                        });
                        let fill = if response.hovered() {
                            color
                        } else {
                            color.gamma_multiply(0.82)
                        };
                        ui.painter().circle_filled(center, 5.6, fill);
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                hit.expand(2.0),
                                egui::CornerRadius::same(5),
                                egui::Stroke::new(2.0, palette.accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if response.clicked() {
                            match id {
                                "close" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                                "minimize" => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                                _ => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true)),
                            }
                        }
                    }
                    let logo_rect = egui::Rect::from_center_size(
                        egui::Pos2::new(
                            if rtl { rect.right() - 73.0 } else { rect.left() + 73.0 },
                            center_y,
                        ),
                        egui::Vec2::splat(20.0),
                    );
                    crate::branding::paint_logo(ui.painter(), logo, logo_rect);
                    ui.painter().text(
                        egui::Pos2::new(
                            if rtl { rect.right() - 89.0 } else { rect.left() + 89.0 },
                            center_y,
                        ),
                        if rtl { egui::Align2::RIGHT_CENTER } else { egui::Align2::LEFT_CENTER },
                        &title,
                        egui::FontId::proportional(12.5),
                        palette.muted,
                    );
                    if rtl {
                        drag_left = rect.left() + 8.0;
                        drag_right = rect.right() - 62.0;
                    } else {
                        drag_left = rect.left() + 62.0;
                        drag_right = rect.right() - 8.0;
                    }
                } else {
                    let buttons = [
                        ("minimize", "–", "Minimize"),
                        ("maximize", "□", "Maximize"),
                        ("close", "×", "Close"),
                    ];
                    for (index, (id, glyph, tip)) in buttons.into_iter().enumerate() {
                        let button_rect = if rtl {
                            egui::Rect::from_min_max(
                                egui::Pos2::new(rect.left() + (2 - index) as f32 * 42.0, rect.top()),
                                egui::Pos2::new(rect.left() + (3 - index) as f32 * 42.0, rect.bottom()),
                            )
                        } else {
                            egui::Rect::from_min_max(
                                egui::Pos2::new(rect.right() - (3 - index) as f32 * 42.0, rect.top()),
                                egui::Pos2::new(rect.right() - (2 - index) as f32 * 42.0, rect.bottom()),
                            )
                        };
                        let response = ui
                            .interact(
                                button_rect,
                                egui::Id::unique(("nova-titlebar-button", id)),
                                egui::Sense::click(),
                            )
                            .on_hover_text(tip);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, tip)
                        });
                        if response.hovered() {
                            let fill = if id == "close" {
                                Color32::from_rgb(196, 43, 28)
                            } else {
                                palette.surface.gamma_multiply(1.2)
                            };
                            ui.painter().rect_filled(button_rect, 0, fill);
                        }
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                button_rect.shrink(2.0),
                                egui::CornerRadius::same(4),
                                egui::Stroke::new(2.0, palette.accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.painter().text(
                            button_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            glyph,
                            egui::FontId::proportional(14.0),
                            palette.text,
                        );
                        if response.clicked() {
                            match id {
                                "close" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                                "minimize" => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                                _ => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true)),
                            }
                        }
                    }
                    let logo_rect = egui::Rect::from_center_size(
                        egui::Pos2::new(
                            if rtl { rect.right() - 18.0 } else { rect.left() + 18.0 },
                            center_y,
                        ),
                        egui::Vec2::splat(20.0),
                    );
                    crate::branding::paint_logo(ui.painter(), logo, logo_rect);
                    ui.painter().text(
                        egui::Pos2::new(
                            if rtl { rect.right() - 34.0 } else { rect.left() + 34.0 },
                            center_y,
                        ),
                        if rtl { egui::Align2::RIGHT_CENTER } else { egui::Align2::LEFT_CENTER },
                        &title,
                        egui::FontId::proportional(12.5),
                        palette.text,
                    );
                    if rtl {
                        drag_left = rect.left() + 126.0;
                        drag_right = rect.right();
                    } else {
                        drag_left = rect.left();
                        drag_right = rect.right() - 126.0;
                    }
                }
                let drag_rect = egui::Rect::from_min_max(
                    egui::Pos2::new(drag_left, rect.top()),
                    egui::Pos2::new(drag_right.max(drag_left + 8.0), rect.bottom()),
                );
                let drag = ui.interact(
                    drag_rect,
                    egui::Id::unique("nova-titlebar-drag"),
                    egui::Sense::click_and_drag(),
                );
                if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                } else if drag.double_clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                }
            });
    }

    fn show_native_menu_bar(&mut self, root_ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut pending: Option<commands::Action> = None;
        let palette = self.palette;
        egui::Panel::top("menubar")
            .exact_size(27.0)
            .min_size(27.0)
            .max_size(27.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(root_ui, |ui| {
                rtl_root_ui(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(2.0, 0.0);
                    ui.add_space(6.0);
                    ui.menu_button("File", |ui| {
                        menu_action(ui, "New Tab", commands::Action::NewTab, &mut pending);
                        menu_action(ui, "Open File...", commands::Action::OpenFile, &mut pending);
                        menu_action(ui, "Open Workspace...", commands::Action::OpenWorkspace, &mut pending);
                        ui.separator();
                        menu_action(ui, "Save", commands::Action::Save, &mut pending);
                        menu_action(ui, "Save As...", commands::Action::SaveAs, &mut pending);
                        ui.separator();
                        menu_action(ui, "Recent Files", commands::Action::Recent, &mut pending);
                        menu_action(ui, "Local History", commands::Action::LocalHistory, &mut pending);
                        ui.separator();
                        menu_action(ui, "Settings", commands::Action::Settings, &mut pending);
                        menu_action(ui, "Close Tab", commands::Action::CloseTab, &mut pending);
                    });
                    ui.menu_button("Edit", |ui| {
                        menu_action(ui, "Undo", commands::Action::Undo, &mut pending);
                        menu_action(ui, "Redo", commands::Action::Redo, &mut pending);
                        ui.separator();
                        menu_action(ui, "Find in File", commands::Action::Find, &mut pending);
                        menu_action(ui, "Find in Files", commands::Action::FindFiles, &mut pending);
                        menu_action(ui, "Quick Open", commands::Action::QuickOpen, &mut pending);
                        ui.separator();
                        menu_action(ui, "Format Document", commands::Action::Format, &mut pending);
                        menu_action(ui, "Format Selection", commands::Action::FormatSelection, &mut pending);
                        menu_action(ui, "Toggle Word Wrap", commands::Action::ToggleWrap, &mut pending);
                        ui.separator();
                        menu_action(ui, "Toggle Comment", commands::Action::ToggleComment, &mut pending);
                        menu_action(ui, "Duplicate Line", commands::Action::DuplicateLine, &mut pending);
                        menu_action(ui, "Move Line Up", commands::Action::MoveLineUp, &mut pending);
                        menu_action(ui, "Move Line Down", commands::Action::MoveLineDown, &mut pending);
                        ui.separator();
                        menu_action(ui, "Command Palette...", commands::Action::CommandPalette, &mut pending);
                    });
                    ui.menu_button("View", |ui| {
                        menu_action(ui, "Command Palette...", commands::Action::CommandPalette, &mut pending);
                        ui.separator();
                        menu_action(ui, "Layout Preset: Default", commands::Action::LayoutPreset(settings::LayoutPreset::Default), &mut pending);
                        menu_action(ui, "Layout Preset: Focus", commands::Action::LayoutPreset(settings::LayoutPreset::Focus), &mut pending);
                        menu_action(ui, "Layout Preset: Classic", commands::Action::LayoutPreset(settings::LayoutPreset::Classic), &mut pending);
                        menu_action(ui, "Toggle Compact Mode", commands::Action::ToggleCompactMode, &mut pending);
                        menu_action(ui, "Cycle Navigation Style", commands::Action::CycleNavigationStyle, &mut pending);
                        menu_action(ui, "Cycle Title Bar Style", commands::Action::CycleTitleBarStyle, &mut pending);
                        menu_action(ui, "Cycle File Icon Style", commands::Action::CycleIconStyle, &mut pending);
                        ui.separator();
                        menu_action(ui, "Single Editor", commands::Action::LayoutSingle, &mut pending);
                        menu_action(ui, "Split Vertically", commands::Action::LayoutVertical, &mut pending);
                        menu_action(ui, "Split Horizontally", commands::Action::LayoutHorizontal, &mut pending);
                        ui.separator();
                        menu_action(ui, "Toggle Outline", commands::Action::ToggleOutline, &mut pending);
                        menu_action(ui, "Toggle AI Chat", commands::Action::AiChat, &mut pending);
                        menu_action(ui, "Toggle Terminal", commands::Action::Terminal, &mut pending);
                    });
                    ui.menu_button("Go", |ui| {
                        menu_action(ui, "Go to Line...", commands::Action::Goto, &mut pending);
                        menu_action(ui, "Go to Definition", commands::Action::Definition, &mut pending);
                        menu_action(ui, "Go to Declaration", commands::Action::Declaration, &mut pending);
                        menu_action(ui, "Go to Implementation", commands::Action::Implementation, &mut pending);
                        menu_action(ui, "Go to Type Definition", commands::Action::TypeDefinition, &mut pending);
                        menu_action(ui, "Find References", commands::Action::References, &mut pending);
                        menu_action(ui, "Rename Symbol", commands::Action::Rename, &mut pending);
                        ui.separator();
                        menu_action(ui, "Document Symbols", commands::Action::DocumentSymbols, &mut pending);
                        menu_action(ui, "Workspace Symbols", commands::Action::WorkspaceSymbols, &mut pending);
                        ui.separator();
                        menu_action(ui, "Next Problem", commands::Action::NextProblem, &mut pending);
                        menu_action(ui, "Previous Problem", commands::Action::PreviousProblem, &mut pending);
                    });
                    ui.menu_button("Run", |ui| {
                        menu_action(ui, "Run Project", commands::Action::Run, &mut pending);
                        menu_action(ui, "Run Tests", commands::Action::Test, &mut pending);
                        menu_action(ui, "Run Task...", commands::Action::RunTask, &mut pending);
                        menu_action(ui, "Task Center", commands::Action::TaskCenter, &mut pending);
                        ui.separator();
                        menu_action(ui, "Start / Continue Debugging", commands::Action::DebugStartContinue, &mut pending);
                        menu_action(ui, "Toggle Debug Sidebar", commands::Action::DebugToggleSidebar, &mut pending);
                        menu_action(ui, "Test Explorer", commands::Action::TestExplorer, &mut pending);
                        ui.separator();
                        menu_action(ui, "Terminal", commands::Action::Terminal, &mut pending);
                    });
                    ui.menu_button("Extensions", |ui| {
                        menu_action(ui, "Extension Manager...", commands::Action::Extensions, &mut pending);
                        menu_action(ui, "UI & Icons Settings", commands::Action::Settings, &mut pending);
                    });
                    ui.menu_button("Help", |ui| {
                        menu_action(ui, "Welcome", commands::Action::Welcome, &mut pending);
                        menu_action(ui, "Workspace Health", commands::Action::WorkspaceHealth, &mut pending);
                        menu_action(ui, "Language Status", commands::Action::LanguageStatus, &mut pending);
                        menu_action(ui, "Workspace Trust", commands::Action::TrustWorkspace, &mut pending);
                        ui.separator();
                        menu_action(ui, "Import Settings...", commands::Action::ImportSettings, &mut pending);
                        menu_action(ui, "Export Settings...", commands::Action::ExportSettings, &mut pending);
                    });
                });
                });
                let bar_rect = ui.max_rect();
                ui.painter().line_segment(
                    [
                        egui::Pos2::new(bar_rect.left(), bar_rect.bottom() - 0.5),
                        egui::Pos2::new(bar_rect.right(), bar_rect.bottom() - 0.5),
                    ],
                    egui::Stroke::new(1.0, palette.border),
                );
            });
        if let Some(action) = pending {
            self.run_action(ctx, action);
        }
    }

    fn show_activity_bar(&mut self, root_ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = self.palette;
        let mut pending: Option<commands::Action> = None;
        let mut toggle_explorer = false;
        let explorer_open = self.config.ui.show_explorer_panel;
        let debug_open = self.debug.sidebar_open;
        let ai_open = self.ai_chat.open;
        let outline_open = self.symbols_open;
        let panel = if rtl_ui() {
            egui::Panel::right("activitybar")
        } else {
            egui::Panel::left("activitybar")
        };
        panel
            .exact_size(44.0)
            .min_size(44.0)
            .max_size(44.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(root_ui, |ui| {
                rtl_root_ui(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(0.0, 4.0);
                    ui.add_space(8.0);
                    if activity_bar_button(ui, "E", "Explorer", explorer_open, &palette)
                        .on_hover_text("Explorer")
                        .clicked()
                    {
                        toggle_explorer = true;
                    }
                    if activity_bar_button(ui, "F", "Search / Find in files", self.find_files_open, &palette)
                        .on_hover_text("Search / Find in files")
                        .clicked()
                    {
                        pending = Some(commands::Action::FindFiles);
                    }
                    if activity_bar_button(ui, "G", "Source control", self.git_panel.open, &palette)
                        .on_hover_text("Source control")
                        .clicked()
                    {
                        pending = Some(commands::Action::Git);
                    }
                    if activity_bar_button(ui, "D", "Run and debug", debug_open, &palette)
                        .on_hover_text("Run and debug")
                        .clicked()
                    {
                        pending = Some(commands::Action::DebugToggleSidebar);
                    }
                    if activity_bar_button(ui, "T", "Test explorer", false, &palette)
                        .on_hover_text("Test explorer")
                        .clicked()
                    {
                        pending = Some(commands::Action::TestExplorer);
                    }
                    if activity_bar_button(ui, "O", "Outline", outline_open, &palette)
                        .on_hover_text("Outline")
                        .clicked()
                    {
                        pending = Some(commands::Action::ToggleOutline);
                    }
                    if activity_bar_button(ui, "A", "AI chat", ai_open, &palette)
                        .on_hover_text("AI chat")
                        .clicked()
                    {
                        pending = Some(commands::Action::AiChat);
                    }
                    ui.add_space(8.0);
                    if activity_bar_button(ui, "X", "Extensions", self.extensions_ui.open, &palette)
                        .on_hover_text("Extensions")
                        .clicked()
                    {
                        pending = Some(commands::Action::Extensions);
                    }
                    if activity_bar_button(ui, "S", "Settings", self.settings_open, &palette)
                        .on_hover_text("Settings")
                        .clicked()
                    {
                        pending = Some(commands::Action::Settings);
                    }
                });
                });
                let bar_rect = ui.max_rect();
                let separator_x = if rtl_ui() {
                    bar_rect.left() + 0.5
                } else {
                    bar_rect.right() - 0.5
                };
                ui.painter().line_segment(
                    [
                        egui::Pos2::new(separator_x, bar_rect.top()),
                        egui::Pos2::new(separator_x, bar_rect.bottom()),
                    ],
                    egui::Stroke::new(1.0, palette.border),
                );
            });
        if toggle_explorer {
            self.base_config.ui.show_explorer_panel = !self.base_config.ui.show_explorer_panel;
            self.save_base_config();
            self.apply_effective_config();
        }
        if let Some(action) = pending {
            self.run_action(ctx, action);
        }
    }


    pub(super) fn show_ui(&mut self, root_ui: &mut egui::Ui, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.ensure_logo_texture(&ctx);
        self.sync_language_view_settings();
        self.flush_lsp_document_sync();
        self.poll_ai_chat();
        self.poll_ai_workspace(&ctx);
        self.poll_ai_validation();
        self.poll_ai_run();
        self.poll_task_runs(&ctx);
        self.poll_update_check();
        self.poll_development_update();
        self.maybe_auto_check_updates();
        self.poll_extensions(&ctx);
        self.ai_chat.login.poll();
        self.ai_chat.qoder.poll();
        if let Some(command) = self.ai_chat.login.take_qoder_success() {
            self.ai_chat.qoder.fetch(&command);
        }
        self.poll_search_jobs(&ctx);
        self.poll_index_jobs(&ctx);
        let previous_lsp_state = self.lsp.effective_state();
        let previous_lsp_diagnostics = self.lsp.diagnostic_revision();
        self.lsp.poll();
        self.sync_document_features();
        self.poll_lsp_tools();
        if (self.lsp.effective_state() != previous_lsp_state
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
        self.request_document_highlights_if_due(now);
        self.debug.poll(now);
        self.test_manager.poll(now);
        if self.debug.feedback != self.debug_ui.last_feedback {
            self.debug_ui.last_feedback = self.debug.feedback.clone();
            if let Some(feedback) = &self.debug.feedback {
                self.status = format!("Debug: {feedback}");
            }
        }
        if self.test_manager.feedback != self.test_ui.last_feedback {
            self.test_ui.last_feedback = self.test_manager.feedback.clone();
            if let Some(feedback) = &self.test_manager.feedback {
                self.status = feedback.clone();
            }
        }
        let selected_debug_frame = self
            .debug
            .selected_frame()
            .filter(|_| self.debug.is_paused())
            .map(|frame| frame.id);
        if selected_debug_frame.is_some() && selected_debug_frame != self.debug_ui.last_revealed_frame {
            self.debug_ui.last_revealed_frame = selected_debug_frame;
            self.debug.sidebar_open = true;
            self.debug_reveal_selected_frame();
        } else if selected_debug_frame.is_none() {
            self.debug_ui.last_revealed_frame = None;
        }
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
        if let Some(due) = self.lsp_tools.document_highlights_due {
            ctx.request_repaint_after(due.saturating_duration_since(now));
        }
        self.run_extension_linter_if_due();
        self.sync_lsp_diagnostics();
        self.poll_git_panel(&ctx);
        self.poll_git_overview(&ctx);
        self.poll_git_push();
        self.poll_git_workbench(&ctx);
        self.autosave_if_due();
        self.poll_external_changes();
        let dropped_paths: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| Some(file.path().to_path_buf()))
                .collect()
        });
        if !dropped_paths.is_empty() {
            self.handle_dropped_paths(dropped_paths);
        }
        self.route_editor_keys_before_controls(&ctx);
        if let Some(location) = self.lsp.take_definition() {
            self.open_lsp_definition(location);
        }
        if let Some((kind, location)) = self.lsp.take_navigation() {
            self.open_lsp_navigation(kind, location);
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
            self.handle_format_result(result);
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
                        Some(action) => {
                            self.resolve_or_preview_action(&action.clone());
                        }
                        None => {
                            self.action_snapshot = None;
                            self.lsp_tools.pending_action_title = None;
                            self.status =
                                "No organize imports action is available for this file".to_owned();
                        }
                    }
                }
                Err(error) => {
                    self.action_snapshot = None;
                    self.lsp_tools.pending_action_title = None;
                    self.status = format!("Organize imports failed: {error}");
                }
            }
        }
        if let Some(result) = self.lsp.take_quick_fix() {
            match result {
                Ok(actions) => {
                    self.quick_fixes = actions;
                    if self.lsp_tools.pending_action_title.is_some() && self.quick_fixes.len() == 1 {
                        let action = self.quick_fixes[0].clone();
                        self.quick_fixes_open = false;
                        self.resolve_or_preview_action(&action);
                    } else {
                        self.quick_fixes_open = true;
                    }
                }
                Err(error) => {
                    self.lsp_tools.pending_action_title = None;
                    self.status = format!("Code actions failed: {error}");
                    self.action_snapshot = None;
                }
            }
        }
        if let Some(result) = self.lsp.take_code_action_resolved() {
            let title = self
                .lsp_tools
                .pending_action_title
                .take()
                .unwrap_or_else(|| "Code action".to_owned());
            match result {
                Ok(edits) => match self.preview_or_apply_action(title, edits) {
                    Ok(()) => {}
                    Err(error) => {
                        self.action_snapshot = None;
                        self.status = format!("Code action failed: {error}");
                    }
                },
                Err(error) => {
                    self.action_snapshot = None;
                    self.status = format!("Code action failed: {error}");
                }
            }
        }
        if let Some(result) = self.lsp.take_document_symbols() {
            match result {
                Ok(symbols) => {
                    self.apply_outline_lsp_symbols(symbols.clone());
                    if !self.symbols_workspace {
                        self.symbols = symbols;
                        self.status = format!("Loaded {} document symbols", self.symbols.len());
                    }
                }
                Err(error) => {
                    self.workspace_state.outline_lsp_requested = false;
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
        let modal_open = self.commands.open
            || self.close_tab_pending.is_some()
            || self.welcome_open
            || self.explorer.operation_open()
            || self.git_panel.open
            || self.git_push_confirmation_open()
            || self.git_workbench.open
            || self.git_workbench.confirmation_open()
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
            || self.lsp_setup_open
            || self.surround_open
            || self.history_open
            || self.external_prompt.is_some()
            || self.recovery_prompt_open
            || self.workspace_state.trust_prompt_open
            || self.workspace_state.workspace_file_open
            || self.workspace_state.workspace_switcher_open
            || self.workspace_state.health_open
            || self.workspace_state.index_status_open
            || self.workspace_state.templates_open
            || self.workspace_state.bookmark_panel_open
            || self.workspace_state.search_editor.open
            || self.lsp_tools.edit_preview.is_some()
            || self.lsp_tools.hierarchy.open
            || self.lsp_tools.language_status_open
            || self.debug.pending_safety.is_some()
            || self.debug.pending_install.is_some()
            || self.debug_ui.editing_breakpoint.is_some()
            || self.debug_ui.variable_edit.is_some()
            || self.extensions_ui.open
            || self.extensions_ui.review.is_some()
            || self.extensions_bridge.dialog_active(&self.extensions)
            || self.task_center.modal_open();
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
            self.handle_global_command_shortcuts(&ctx);
        }
        if self.search.open && ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.close_search();
        }

        let close_requested = ctx.input(|input| input.viewport().close_requested());
        let has_modified_tabs = self.tabs.iter().any(|(_, document)| document.modified);
        if close_requested && has_modified_tabs && !self.force_quit {
            if confirm_discard() {
                self.force_quit = true;
                self.clear_crash_marker();
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        } else if close_requested && !has_modified_tabs && !self.force_quit {
            if let Err(error) = self.persist_session() {
                self.status = format!("Could not save session: {error}");
            } else {
                self.clear_crash_marker();
            }
        }

        let mut open_workspace_requested = false;
        let mut open_file_requested = false;
        if self.config.ui.title_bar.is_custom() {
            self.show_custom_title_bar(root_ui, &ctx);
        }
        if self.config.ui.menu_bar
            || self.config.ui.navigation == settings::NavigationStyle::MenuBar
        {
            self.show_native_menu_bar(root_ui, &ctx);
        }
        let logo = self.logo_texture.as_ref().map(egui::TextureHandle::id);
        egui::Panel::top("topbar")
            .default_size(46.0)
            .min_size(46.0)
            .max_size(46.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(self.palette.panel))
            .show(root_ui, |ui| {
                let window_width = ctx.content_rect().width();
                let compact = window_width < 980.0 || self.config.ui.compact_mode;
                let rtl = rtl_ui();
                rtl_root_ui(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                    ui.add_space(10.0);
                    let (logo_rect, _) = ui.allocate_exact_size(
                        egui::Vec2::splat(28.0),
                        egui::Sense::hover(),
                    );
                    if !crate::branding::paint_logo(ui.painter(), logo, logo_rect) {
                        ui.painter().rect_filled(
                            logo_rect,
                            egui::CornerRadius::same(7),
                            topbar_alpha(self.palette.accent, 36),
                        );
                        ui.painter().rect_stroke(
                            logo_rect,
                            egui::CornerRadius::same(7),
                            egui::Stroke::new(1.0, topbar_alpha(self.palette.accent, 110)),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            logo_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "N",
                            egui::FontId::proportional(14.5),
                            self.palette.accent,
                        );
                    }
                    if window_width >= 820.0 {
                        ui.label(
                            RichText::new("NOVA")
                                .color(self.palette.text)
                                .strong()
                                .size(13.5),
                        );
                    }
                    topbar_divider(ui, &self.palette, 18.0);
                    let visible_tabs: Vec<usize> = self
                        .tabs
                        .iter()
                        .filter(|(index, _)| self.tabs.is_tab_visible(*index))
                        .map(|(index, _)| index)
                        .collect();
                    let many_tabs = visible_tabs.len() > 6;
                    let mut base_counts: HashMap<String, usize> = HashMap::new();
                    for (_, document) in self.tabs.iter() {
                        if let Some(name) = document
                            .file
                            .as_ref()
                            .and_then(|path| path.file_name())
                            .map(|name| name.to_string_lossy().into_owned())
                        {
                            *base_counts.entry(name).or_insert(0) += 1;
                        }
                    }
                    let labels: Vec<(usize, String, Option<git::GitDecoration>, bool, bool, u8)> = self
                        .tabs
                        .iter()
                        .filter(|(index, _)| self.tabs.is_tab_visible(*index))
                        .map(|(index, document)| {
                            let duplicate = document
                                .file
                                .as_ref()
                                .and_then(|path| path.file_name())
                                .map(|name| name.to_string_lossy().into_owned())
                                .is_some_and(|name| base_counts.get(&name).copied().unwrap_or(0) > 1);
                            let mut title = self.sticky_tab_label(index, many_tabs, duplicate);
                            if !many_tabs && !duplicate {
                                if document.pinned {
                                    title = format!("♢ {title}");
                                }
                                if document.preview {
                                    title = format!("◌ {title}");
                                }
                            }
                            (
                                index,
                                title,
                                document
                                    .file
                                    .as_deref()
                                    .and_then(|path| self.git_decoration(path))
                                    .cloned(),
                                document.pinned,
                                document.preview,
                                document.group,
                            )
                        })
                        .collect();
                    let mut close_tab = None;
                    let mut pin_toggle = None;
                    let mut group_set = None;
                    let mut tab_reorder = None;
                    let mut tab_split_drop: Option<(usize, bool)> = None;
                    let mut tab_menu: Option<(usize, &'static str)> = None;
                    let mut tab_rects: Vec<(usize, Rect)> = Vec::new();
                    let wide_tools = window_width >= 1400.0;
                    let tabs_width = tab_strip_width(window_width, compact);
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(tabs_width, 34.0),
                        rtl_horizontal_layout(),
                        |ui| {
                            ui.set_min_width(tabs_width);
                            ui.set_max_width(tabs_width);
                            let mut visible_labels = labels.as_slice();
                            if labels.len() > 20 {
                                let active_position = labels
                                    .iter()
                                    .position(|(index, _, _, _, _, _)| *index == self.tabs.active_index())
                                    .unwrap_or(0);
                                let start = active_position
                                    .saturating_sub(9)
                                    .min(labels.len().saturating_sub(20));
                                visible_labels = &labels[start..start + 20];
                            }
                            let visible_count = visible_labels.len().clamp(1, 20);
                            let gap = if visible_count > 12 { 3.0 } else { 8.0 };
                            ui.spacing_mut().item_spacing = egui::Vec2::new(gap, 0.0);
                            let available =
                                tabs_width - gap * (visible_count.saturating_sub(1)) as f32;
                            let tab_width = (available / visible_count as f32).clamp(12.0, 260.0);
                            for (index, title, decoration, pinned, preview, group) in visible_labels {
                                let index = *index;
                                let label = match &decoration {
                                    Some(item) => format!("{title}  {}", item.label),
                                    None => title.to_string(),
                                };
                                let active = index == self.tabs.active_index();
                                let (tab_rect, tab_response) = ui.allocate_exact_size(
                                    egui::Vec2::new(tab_width, 34.0),
                                    egui::Sense::click_and_drag(),
                                );
                                let tab_a11y_label = label.clone();
                                tab_response.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::Button,
                                        ui.is_enabled(),
                                        active,
                                        tab_a11y_label.clone(),
                                    )
                                });
                                tab_rects.push((index, tab_rect));
                                let hovered = tab_response.hovered();
                                let painter = ui.painter();
                                if active {
                                    painter.rect_filled(
                                        tab_rect,
                                        egui::CornerRadius::same(8),
                                        self.palette.surface.gamma_multiply(1.10),
                                    );
                                    painter.rect_stroke(
                                        tab_rect,
                                        egui::CornerRadius::same(8),
                                        egui::Stroke::new(
                                            1.0,
                                            topbar_alpha(self.palette.border, 230),
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                    painter.rect_filled(
                                        egui::Rect::from_min_size(
                                            Pos2::new(
                                                tab_rect.left() + 10.0,
                                                tab_rect.bottom() - 3.0,
                                            ),
                                            egui::Vec2::new(
                                                (tab_rect.width() - 20.0).max(0.0),
                                                2.0,
                                            ),
                                        ),
                                        egui::CornerRadius::same(1),
                                        self.palette.accent,
                                    );
                                } else if hovered {
                                    painter.rect_filled(
                                        tab_rect,
                                        egui::CornerRadius::same(8),
                                        topbar_alpha(self.palette.surface, 150),
                                    );
                                }
                                if tab_response.has_focus() {
                                    painter.rect_stroke(
                                        tab_rect,
                                        egui::CornerRadius::same(8),
                                        egui::Stroke::new(2.0, self.palette.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                let show_close = tab_width >= 56.0;
                                let close_slot = if show_close { 28.0 } else { 0.0 };
                                let mut text_edge = if rtl {
                                    tab_rect.right() - 11.0
                                } else {
                                    tab_rect.left() + 11.0
                                };
                                if *group > 0 {
                                    let group_color = match *group {
                                        1 => Color32::from_rgb(232, 120, 120),
                                        2 => Color32::from_rgb(120, 200, 150),
                                        3 => Color32::from_rgb(150, 150, 235),
                                        _ => self.palette.muted,
                                    };
                                    let dot_x = if rtl { text_edge - 2.5 } else { text_edge + 2.5 };
                                    ui.painter().circle_filled(
                                        Pos2::new(dot_x, tab_rect.center().y),
                                        2.5,
                                        group_color,
                                    );
                                    text_edge += if rtl { -11.0 } else { 11.0 };
                                }
                                let text_room = if rtl {
                                    (text_edge - tab_rect.left() - close_slot - 8.0).max(0.0)
                                } else {
                                    (tab_rect.right() - close_slot - 8.0 - text_edge).max(0.0)
                                };
                                let max_chars = ((text_room / 7.0).floor() as usize).max(1);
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
                                let text_color = if active {
                                    if *preview {
                                        self.palette.muted
                                    } else {
                                        self.palette.text
                                    }
                                } else if hovered {
                                    self.palette.text
                                } else {
                                    self.palette.muted
                                };
                                let text_clip = if rtl {
                                    egui::Rect::from_min_max(
                                        Pos2::new(
                                            (tab_rect.left() + close_slot + 4.0)
                                                .min(tab_rect.right()),
                                            tab_rect.top(),
                                        ),
                                        tab_rect.max,
                                    )
                                } else {
                                    egui::Rect::from_min_max(
                                        tab_rect.min,
                                        Pos2::new(
                                            (tab_rect.right() - close_slot - 4.0)
                                                .max(tab_rect.left()),
                                            tab_rect.bottom(),
                                        ),
                                    )
                                };
                                ui.painter()
                                    .with_clip_rect(text_clip)
                                    .text(
                                        Pos2::new(text_edge, tab_rect.center().y),
                                        if rtl {
                                            egui::Align2::RIGHT_CENTER
                                        } else {
                                            egui::Align2::LEFT_CENTER
                                        },
                                        short_label,
                                        egui::FontId::proportional(12.5),
                                        text_color,
                                    );
                                let close_response = if show_close {
                                    let close_rect = egui::Rect::from_center_size(
                                        Pos2::new(
                                            if rtl {
                                                tab_rect.left() + 15.0
                                            } else {
                                                tab_rect.right() - 15.0
                                            },
                                            tab_rect.center().y,
                                        ),
                                        egui::Vec2::splat(18.0),
                                    );
                                    let close_response = ui.interact(
                                        close_rect,
                                        egui::Id::unique(("topbar-close-tab", index)),
                                        egui::Sense::click(),
                                    );
                                    close_response.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            ui.is_enabled(),
                                            format!("Close tab {title}"),
                                        )
                                    });
                                    if close_response.has_focus() {
                                        ui.painter().rect_stroke(
                                            close_rect,
                                            egui::CornerRadius::same(5),
                                            egui::Stroke::new(2.0, self.palette.accent),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if close_response.hovered() {
                                        ui.painter().rect_filled(
                                            close_rect,
                                            egui::CornerRadius::same(5),
                                            topbar_alpha(self.palette.text, 30),
                                        );
                                    }
                                    let cross_color = if close_response.hovered() {
                                        self.palette.text
                                    } else {
                                        self.palette.muted
                                    };
                                    let center = close_rect.center();
                                    let arm = 3.2;
                                    let cross_stroke = egui::Stroke::new(1.4, cross_color);
                                    ui.painter().line_segment(
                                        [
                                            Pos2::new(center.x - arm, center.y - arm),
                                            Pos2::new(center.x + arm, center.y + arm),
                                        ],
                                        cross_stroke,
                                    );
                                    ui.painter().line_segment(
                                        [
                                            Pos2::new(center.x - arm, center.y + arm),
                                            Pos2::new(center.x + arm, center.y - arm),
                                        ],
                                        cross_stroke,
                                    );
                                    Some(close_response)
                                } else {
                                    None
                                };
                                let mut response = tab_response;
                                if let Some(item) = &decoration {
                                    response = response.on_hover_text(&item.description);
                                } else {
                                    response = response.on_hover_text(self.sticky_tab_label(
                                        index, true, true,
                                    ));
                                }
                                response.context_menu(|ui| {
                                    if ui
                                        .button(if *pinned { "Unpin tab" } else { "Pin tab" })
                                        .clicked()
                                    {
                                        pin_toggle = Some((index, !*pinned));
                                        ui.close();
                                    }
                                    if ui.button("Reopen closed tab").clicked() {
                                        tab_menu = Some((index, "reopen"));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button("Close").clicked() {
                                        tab_menu = Some((index, "close"));
                                        ui.close();
                                    }
                                    if ui.button("Close others").clicked() {
                                        tab_menu = Some((index, "others"));
                                        ui.close();
                                    }
                                    if ui.button("Close to the right").clicked() {
                                        tab_menu = Some((index, "right"));
                                        ui.close();
                                    }
                                    if ui.button("Close saved tabs").clicked() {
                                        tab_menu = Some((index, "saved"));
                                        ui.close();
                                    }
                                    ui.separator();
                                    ui.menu_button("Group", |ui| {
                                        for (group_value, name) in [
                                            (0u8, "None"),
                                            (1, "Group 1 (red)"),
                                            (2, "Group 2 (green)"),
                                            (3, "Group 3 (blue)"),
                                        ] {
                                            if ui
                                                .selectable_label(*group == group_value, name)
                                                .clicked()
                                            {
                                                group_set = Some((index, group_value));
                                                ui.close();
                                            }
                                        }
                                    });
                                    if ui.button("Move left").clicked() {
                                        tab_menu = Some((index, "left"));
                                        ui.close();
                                    }
                                    if ui.button("Move right").clicked() {
                                        tab_menu = Some((index, "right_move"));
                                        ui.close();
                                    }
                                });
                                if response.drag_started() {
                                    ctx.data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::unique("nova-tab-drag"),
                                            index,
                                        );
                                    });
                                }
                                if response.drag_stopped()
                                    && let Some(from) = ctx.data_mut(|data| {
                                        data.remove_temp::<usize>(egui::Id::unique("nova-tab-drag"))
                                    })
                                    && let Some(pointer) = ctx.input(|input| input.pointer.interact_pos())
                                {
                                    if let Some((to, _)) = tab_rects
                                        .iter()
                                        .find(|(_, rect)| rect.contains(pointer))
                                    {
                                        tab_reorder = Some((from, *to));
                                    } else if self.split.is_some() {
                                        let left_rect = ctx.data(|data| {
                                            data.get_temp::<Rect>(egui::Id::unique("nova-split-left-rect"))
                                        });
                                        let right_rect = ctx.data(|data| {
                                            data.get_temp::<Rect>(egui::Id::unique("nova-split-right-rect"))
                                        });
                                        if left_rect.is_some_and(|rect| rect.contains(pointer)) {
                                            tab_split_drop = Some((from, true));
                                        } else if right_rect.is_some_and(|rect| rect.contains(pointer)) {
                                            tab_split_drop = Some((from, false));
                                        }
                                    }
                                }
                                if response.clicked() && self.activate_split_tab(index) {
                                    self.adopt_active_tab_in_split();
                                    self.focus_initialized = false;
                                    self.reset_search_for_active_document();
                                }
                                if close_response.is_some_and(|response| response.clicked()) {
                                    close_tab = Some(index);
                                }
                            }
                        });
                    if let Some(index) = close_tab {
                        self.close_tab(index);
                    }
                    if let Some((index, pinned)) = pin_toggle {
                        self.tabs.set_pinned(index, pinned);
                        if index == self.tabs.active_index() && pinned {
                            self.tabs.promote_preview(index);
                        }
                    }
                    if let Some((index, group)) = group_set {
                        self.tabs.set_group(index, group);
                    }
                    if let Some((from, to)) = tab_reorder
                        && from != to
                    {
                        self.tabs.reorder(from, to);
                    }
                    if let Some((index, is_left)) = tab_split_drop {
                        self.drop_tab_into_split(index, is_left);
                    }
                    if let Some((index, command)) = tab_menu {
                        match command {
                            "close" => self.close_tab(index),
                            "reopen" => self.reopen_closed_tab(),
                            "others" | "right" | "saved" | "left" | "right_move" => {
                                if self.tabs.active_index() != index {
                                    self.switch_active_tab(index);
                                    self.adopt_active_tab_in_split();
                                    self.focus_initialized = false;
                                    self.reset_search_for_active_document();
                                }
                                match command {
                                    "others" => self.close_other_tabs(),
                                    "right" => self.close_tabs_to_right(),
                                    "saved" => self.close_saved_tabs(),
                                    "left" => self.move_active_tab(-1),
                                    "right_move" => self.move_active_tab(1),
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }
                    ui.with_layout(rtl_end_layout(), |ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::new(4.0, 4.0);
                        ui.add_space(10.0);
                        let commands_label = if compact { "..." } else { "Commands" };
                        if topbar_action_button(ui, commands_label, false, &self.palette)
                            .on_hover_text(format!(
                                "Command palette ({})",
                                self.config.keys.command_palette
                            ))
                            .clicked()
                        {
                            self.open_command_palette();
                        }
                        if topbar_action_button(ui, "Settings", false, &self.palette).clicked() {
                            self.settings_draft = self.base_config.clone();
                            self.workspace_settings_draft = self.workspace_settings.clone();
                            self.settings_open = true;
                        }
                        if topbar_action_button(ui, "AI", self.ai_chat.open, &self.palette)
                            .on_hover_text("Toggle AI chat")
                            .clicked()
                        {
                            self.toggle_ai_chat();
                        }
                        topbar_divider(ui, &self.palette, 16.0);
                        if !compact {
                            if topbar_action_button(
                                ui,
                                "Split",
                                self.split.is_some(),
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
                        }
                        if wide_tools {
                            if topbar_action_button(ui, "Format", false, &self.palette)
                                .on_hover_text("Format document with the language server")
                                .clicked()
                            {
                                self.request_editor_action(true);
                            }
                            if topbar_action_button(ui, "Quick fix", false, &self.palette)
                                .on_hover_text("Find fixes at the cursor")
                                .clicked()
                            {
                                self.request_editor_action(false);
                            }
                            if topbar_action_button(
                                ui,
                                "Outline",
                                self.workspace_state.outline_open,
                                &self.palette,
                            )
                            .on_hover_text("Toggle outline panel")
                            .clicked()
                            {
                                self.toggle_outline();
                            }
                        }
                        if !compact {
                            topbar_divider(ui, &self.palette, 16.0);
                            if wide_tools
                                && topbar_action_button(
                                    ui,
                                    "Search Editor",
                                    false,
                                    &self.palette,
                                )
                                .on_hover_text("Open search editor (Ctrl+Shift+H)")
                                .clicked()
                            {
                                self.open_search_editor();
                            }
                            if topbar_action_button(ui, "Recent", false, &self.palette).clicked() {
                                self.recent_open = true;
                            }
                            if topbar_action_button(
                                ui,
                                "Terminal",
                                self.terminal.open,
                                &self.palette,
                            )
                            .on_hover_text("Toggle terminal (Ctrl+`)")
                            .clicked()
                            {
                                self.toggle_terminal();
                            }
                            topbar_divider(ui, &self.palette, 16.0);
                        }
                        if topbar_action_button(ui, "Open", false, &self.palette)
                            .on_hover_text(format!("Open file ({})", self.config.keys.open_file))
                            .clicked()
                        {
                            open_file_requested = true;
                        }
                        if window_width >= 900.0
                            && topbar_action_button(ui, "Workspace", false, &self.palette)
                                .on_hover_text(format!(
                                    "Open workspace ({})",
                                    self.config.keys.open_workspace
                                ))
                                .clicked()
                        {
                            open_workspace_requested = true;
                        }
                        ui.add_space(8.0);
                    });
                });
                });
                let topbar_rect = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(topbar_rect.left(), topbar_rect.bottom() - 0.5),
                        Pos2::new(topbar_rect.right(), topbar_rect.bottom() - 0.5),
                    ],
                    egui::Stroke::new(1.0, self.palette.border),
                );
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
            self.terminal.set_repaint_context(None);
        }
        if terminal_was_open && !self.terminal.open {
            self.focus_initialized = false;
        }
        if let Some(message) = self.terminal.take_announcement() {
            self.announce(message);
        }

        if self.config.ui.navigation == settings::NavigationStyle::ActivityBar {
            self.show_activity_bar(root_ui, &ctx);
        }
        let explorer_size = if ctx.content_rect().width() < 900.0 {
            180.0
        } else {
            235.0
        };
        let explorer_min = if ctx.content_rect().width() < 900.0 {
            120.0
        } else {
            150.0
        };
        if self.config.ui.show_explorer_panel {
            let explorer_on_left = match self.config.ui.explorer_side {
                settings::PanelSide::Left => !rtl_ui(),
                settings::PanelSide::Right => rtl_ui(),
            };
            let panel = if explorer_on_left {
                egui::Panel::left("explorer")
            } else {
                egui::Panel::right("explorer")
            };
            panel
                .default_size(explorer_size)
                .min_size(explorer_min)
                .resizable(true)
                .frame(egui::Frame::NONE.fill(self.palette.panel))
                .show(root_ui, |ui| {
                    rtl_root_ui(ui, |ui| {
                        let (workspace, file) = self.show_explorer(ui);
                        open_workspace_requested |= workspace;
                        open_file_requested |= file;
                    });
                });
        }
        if open_workspace_requested {
            self.open_workspace();
        }
        if open_file_requested {
            self.open_file();
        }
        for panel in self.config.ui.ordered_right_panels() {
            match panel {
                settings::RightPanel::Outline => self.show_outline_panel(root_ui, &ctx),
                settings::RightPanel::AiChat => self.show_ai_chat(root_ui, &ctx),
                settings::RightPanel::Debug => self.show_debug_side_panel(root_ui),
            }
        }
        let status_bar_config = self.config.ui.status_bar.clone();
        let extension_status_items = self.extension_status_items();
        let mut extension_status_clicked: Option<extensions_ui::ExtensionStatusItem> = None;
        let mut live_region_id: Option<egui::Id> = None;
        let mut diagnostic_announcement: Option<String> = None;
        egui::Panel::bottom("status")
            .default_size(28.0)
            .min_size(28.0)
            .max_size(28.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(self.palette.panel))
            .show(root_ui, |ui| {
                let status_window_width = ctx.content_rect().width();
                rtl_root_ui(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(5.0, 2.0);
                    ui.add_space(10.0);
                    let (mode_name, mode_color) = match self.mode {
                        Mode::Normal => ("NORMAL", self.palette.accent),
                        Mode::Insert => ("INSERT", self.palette.insert),
                        Mode::Command => ("COMMAND", Color32::from_rgb(242, 189, 95)),
                        Mode::VisualLine => ("VISUAL LINE", Color32::from_rgb(242, 189, 95)),
                    };
                    status_mode_badge(ui, mode_name, mode_color);
                    ui.add_space(4.0);
                    let lsp_state = self.lsp.effective_state();
                    let lsp_color = match lsp_state {
                        LspStatus::NoServer => self.palette.muted,
                        LspStatus::Connecting | LspStatus::Indexing | LspStatus::Warning => {
                            Color32::from_rgb(240, 185, 80)
                        }
                        LspStatus::Connected => self.palette.insert,
                        LspStatus::Error => Color32::LIGHT_RED,
                    };
                    let lsp_label = if status_window_width >= 900.0 {
                        lsp_state.label().to_owned()
                    } else {
                        "LSP".to_owned()
                    };
                    if status_bar_config.show_lsp
                        && status_bar_button(
                        ui,
                        &lsp_label,
                        StatusBarIcon::Dot(lsp_color),
                        Some(lsp_color),
                        true,
                        &self.palette,
                    )
                    .on_hover_text(format!(
                        "{}{}{}\n{}: completion\n{}: hover\n{}: definition\n{}: signature help\n{}: rename symbol\n{}: find references\nClick to open language server setup",
                        self.lsp.status,
                        self.lsp.error_detail().map(|error| format!("\nError: {error}")).unwrap_or_default(),
                        self.lsp.server_log_tail().map(|log| format!("\nLast log: {log}")).unwrap_or_default(),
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
                    if status_bar_config.show_language
                        && status_window_width >= 980.0
                    {
                        let language_label = self
                            .active_extension_language()
                            .map(|language| {
                                if language.label.trim().is_empty() {
                                    language.id
                                } else {
                                    language.label.trim().to_string()
                                }
                            })
                            .unwrap_or_else(|| "Plain Text".to_string());
                        if status_bar_button(
                            ui,
                            &language_label,
                            StatusBarIcon::Dot(lsp_color),
                            None,
                            true,
                            &self.palette,
                        )
                        .on_hover_text(format!(
                            "Language: {language_label}\nLanguage status center\nCapabilities, progress, logs, trace, workspace folders, configuration, and managed server install"
                        ))
                        .clicked()
                        {
                            self.lsp_tools.language_status_open = true;
                        }
                    }
                    if lsp_state == LspStatus::Error && status_window_width >= 900.0 {
                        let error_label = self
                            .lsp
                            .effective_error_detail()
                            .map(str::to_owned)
                            .unwrap_or_else(|| self.lsp.effective_status());
                        ui.add_sized(
                            [240.0, 20.0],
                            egui::Label::new(
                                RichText::new(&error_label)
                                    .size(11.0)
                                    .color(Color32::LIGHT_RED),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&error_label);
                        ui.add_space(4.0);
                    }
                    for item in extension_status_items
                        .iter()
                        .filter(|item| item.alignment == crate::extensions::manifest::StatusAlignment::Left)
                    {
                        if status_bar_button(
                            ui,
                            &item.text,
                            StatusBarIcon::Dot(self.palette.accent),
                            None,
                            true,
                            &self.palette,
                        )
                        .on_hover_text(if item.tooltip.trim().is_empty() {
                            format!("{}: {}", item.extension_id, item.id)
                        } else {
                            item.tooltip.clone()
                        })
                        .clicked()
                        {
                            extension_status_clicked = Some(item.clone());
                        }
                    }
                    if status_bar_config.show_ts_stats && status_window_width >= 720.0 {
                        let state = if self.syntax_stats.in_flight > 0 {
                            format!("TS: parsing {}", self.syntax_stats.in_flight)
                        } else if self.large_document_mode {
                            "TS: large-file mode".to_owned()
                        } else {
                            format!("TS: {:.1} ms", self.syntax_stats.last_parse_ms)
                        };
                        let syntax_color = if self.syntax_stats.in_flight > 0
                            || self.large_document_mode
                        {
                            Color32::from_rgb(240, 185, 80)
                        } else {
                            self.palette.muted
                        };
                        status_bar_button(
                            ui,
                            &state,
                            StatusBarIcon::Dot(syntax_color),
                            None,
                            true,
                            &self.palette,
                        )
                        .on_hover_text(format!(
                            "Syntax highlighting statistics\nParsed documents: {}\nCache hits: {}\nLarge documents skipped: {}\nLast parse: {:.1} ms",
                            self.syntax_stats.parsed_documents,
                            self.syntax_stats.cache_hits,
                            self.syntax_stats.skipped_large_documents,
                            self.syntax_stats.last_parse_ms
                        ));
                    }
                    let reserve = if status_window_width < 900.0 {
                        240.0
                    } else if self.workspace.root().is_some() {
                        480.0
                    } else {
                        300.0
                    };
                    let status_width = if status_bar_config.show_status_text {
                        (ui.available_width() - reserve).max(0.0)
                    } else {
                        0.0
                    };
                    if !status_bar_config.show_status_text {
                    } else if self.mode == Mode::Command {
                        ui.add_sized([status_width, 20.0], egui::Label::new(RichText::new(format!(":{}", self.command)).size(11.5).color(self.palette.text)).truncate());
                    } else {
                        let status_text = display_status(&self.status);
                        ui.add_sized([status_width, 20.0], egui::Label::new(RichText::new(&status_text).size(11.0).color(self.palette.muted)).truncate()).on_hover_text(&status_text);
                    }
                    ui.with_layout(rtl_end_layout(), |ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::new(5.0, 2.0);
                        ui.add_space(10.0);
                        for item in extension_status_items
                            .iter()
                            .filter(|item| item.alignment == crate::extensions::manifest::StatusAlignment::Right)
                        {
                            if status_bar_button(
                                ui,
                                &item.text,
                                StatusBarIcon::Dot(self.palette.accent),
                                None,
                                true,
                                &self.palette,
                            )
                            .on_hover_text(if item.tooltip.trim().is_empty() {
                                format!("{}: {}", item.extension_id, item.id)
                            } else {
                                item.tooltip.clone()
                            })
                            .clicked()
                            {
                                extension_status_clicked = Some(item.clone());
                            }
                        }
                        if status_bar_config.show_trust
                            && self.workspace.root().is_some()
                            && !self.workspace_trusted()
                        {
                            if status_bar_button(
                                ui,
                                "RESTRICTED",
                                StatusBarIcon::Dot(self.palette.warning),
                                Some(self.palette.warning),
                                true,
                                &self.palette,
                            )
                            .on_hover_text(
                                "Workspace is untrusted: project tasks, AI commands, debug adapters and extensions are disabled. Click to review trust.",
                            )
                            .clicked()
                            {
                                self.open_trust_prompt();
                            }
                        }
                        if status_bar_config.show_git {
                            self.show_git_status_buttons(ui, &ctx);
                        }
                        if status_bar_config.show_tasks {
                            self.show_task_status_buttons(ui, &ctx);
                        }
                        if status_bar_config.show_tests {
                            self.show_test_status_buttons(ui);
                        }
                        if status_bar_config.show_debug {
                            self.show_debug_status_button(ui);
                        }
                        if status_bar_config.show_cursor && status_window_width >= 720.0 {
                            ui.label(
                                RichText::new(format!("Ln {}, Col {}", self.row + 1, self.col + 1))
                                    .size(11.0)
                                    .color(self.palette.text),
                            );
                            ui.add_space(6.0);
                            let mut status_bits = vec![
                                self.encoding.label().to_owned(),
                                self.line_ending.label().to_owned(),
                            ];
                            if self.mixed_line_endings {
                                status_bits.push("mixed EOL".to_owned());
                            }
                            if self.read_only {
                                status_bits.push("read-only".to_owned());
                            }
                            if self.externally_deleted {
                                status_bits.push("deleted on disk".to_owned());
                            }
                            if self.large_document_mode {
                                status_bits.push("large file mode".to_owned());
                            }
                            ui.label(
                                RichText::new(status_bits.join(" · "))
                                    .size(11.0)
                                    .color(if self.read_only || self.externally_deleted || self.mixed_line_endings {
                                        Color32::from_rgb(240, 185, 80)
                                    } else {
                                        self.palette.muted
                                    }),
                            );
                        }
                        let diagnostic_counts = self.lsp.status_diagnostic_counts(
                            self.workspace.roots(),
                            self.file.as_deref(),
                        );
                        let current_counts = (
                            diagnostic_counts.errors,
                            diagnostic_counts.warnings,
                            diagnostic_counts.info,
                            diagnostic_counts.hints,
                        );
                        if self.announced_diagnostics != Some(current_counts) {
                            if self.announced_diagnostics.is_some() {
                                diagnostic_announcement = Some(format!(
                                    "Diagnostics: {} errors, {} warnings, {} info, {} hints",
                                    diagnostic_counts.errors,
                                    diagnostic_counts.warnings,
                                    diagnostic_counts.info,
                                    diagnostic_counts.hints
                                ));
                            }
                            self.announced_diagnostics = Some(current_counts);
                        }
                        if status_bar_config.show_diagnostics
                            && status_diagnostics_button(ui, diagnostic_counts, &self.palette)
                            .on_hover_text(format!(
                                "Diagnostics\nErrors: {}\nWarnings: {}\nInfo: {}\nHints: {}\nClick to open Problems",
                                diagnostic_counts.errors,
                                diagnostic_counts.warnings,
                                diagnostic_counts.info,
                                diagnostic_counts.hints
                            ))
                            .clicked()
                        {
                            self.diagnostics_open = true;
                        }
                        let (_, live_response) = ui
                            .allocate_exact_size(egui::Vec2::splat(1.0), egui::Sense::hover());
                        live_region_id = Some(live_response.id);
                    });
                });
                });
                let status_rect = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(status_rect.left(), status_rect.top() + 0.5),
                        Pos2::new(status_rect.right(), status_rect.top() + 0.5),
                    ],
                    egui::Stroke::new(1.0, topbar_alpha(self.palette.border, 200)),
                );
            });
        if let Some(item) = extension_status_clicked {
            self.run_extension_status_item(&item);
        }
        if let Some(message) = diagnostic_announcement {
            self.announce(message);
        }

        self.flush_lsp_document_sync();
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
                    self.show_language_extension_banner(ui, &ctx);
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
        if self.git_workbench.open {
            self.show_git_workbench_ui(&ctx);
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
        if self.surround_open {
            self.show_surround_dialog(&ctx);
        }
        if self.history_open {
            self.show_local_history(&ctx);
        }
        if self.recovery_prompt_open {
            self.show_recovery_prompt(&ctx);
        }
        if self.external_prompt.is_some() {
            self.show_external_change_dialog(&ctx);
        }
        if self.workspace_state.trust_prompt_open {
            self.show_trust_prompt(&ctx);
        }
        if self.workspace_state.workspace_file_open {
            self.show_workspace_file_dialog(&ctx);
        }
        if self.workspace_state.workspace_switcher_open {
            self.show_workspace_switcher(&ctx);
        }
        if self.workspace_state.health_open {
            self.show_workspace_health(&ctx);
        }
        if self.workspace_state.index_status_open {
            self.show_index_status(&ctx);
        }
        if self.workspace_state.templates_open {
            self.show_templates_dialog(&ctx);
        }
        if self.workspace_state.bookmark_panel_open {
            self.show_bookmarks_panel(&ctx);
        }
        if self.workspace_state.search_editor.open {
            self.show_search_editor(&ctx);
        }
        if self.lsp_setup_open {
            self.show_lsp_setup(&ctx);
        }
        if self.lsp_tools.language_status_open {
            self.show_language_status(&ctx);
        }
        if self.lsp_tools.edit_preview.is_some() {
            self.show_edit_preview(&ctx);
        }
        if self.lsp_tools.hierarchy.open {
            self.show_hierarchy(&ctx);
        }
        self.show_task_ui(&ctx);
        self.show_debug_windows(&ctx);
        self.show_test_explorer(&ctx);
        self.show_extensions_window(&ctx);
        self.show_extension_review_window(&ctx);
        self.show_extensions_bridge_dialogs(&ctx);
        self.show_extension_webviews(&ctx);
        self.show_extension_webview_views(&ctx);
        self.show_extension_output_channels(&ctx);
        self.show_extension_tree_views(&ctx);
        self.show_extension_controllers(&ctx);
        self.show_extension_progress(&ctx);
        if let Some(id) = live_region_id {
            let label = self.live_announcement.clone();
            let accesskit_ctx = ctx.clone();
            accesskit_ctx.accesskit_node_builder(id, |node| {
                node.set_role(egui::accesskit::Role::Status);
                node.set_live(egui::accesskit::Live::Polite);
                node.set_label(label);
            });
        }
        self.process_forwarded_launches();
        if self.update_health_pending {
            if let Ok(directory) = app_data_directory() {
                if let Err(error) = crate::platform::updater::mark_healthy(&directory) {
                    crate::platform::logging::warn(
                        "updater",
                        &format!("could not persist update health: {error}"),
                    );
                }
            }
            self.update_health_pending = false;
        }
        self.schedule_pending_work(&ctx, Instant::now());
        if ctx.input(|input| !input.events.is_empty()) {
            ctx.request_repaint();
        }
    }
}

impl eframe::App for EditorApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        raw_input.max_texture_side = Some(raw_input.max_texture_side.unwrap_or(2048).min(2048));
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root_ui.ctx().clone();
        super::report_startup_once();
        self.show_ui(root_ui, &ctx);
    }
}

fn tab_strip_width(window_width: f32, compact: bool) -> f32 {
    let toolbar_buttons = 3
        + usize::from(window_width >= 900.0)
        + if compact { 0 } else { 3 }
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
            let tabs = tab_strip_width(width, compact);
            let buttons = 3
                + usize::from(width >= 900.0)
                + if compact { 0 } else { 3 }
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

    #[test]
    fn tab_strip_grows_with_window() {
        assert!(tab_strip_width(1800.0, false) > tab_strip_width(1100.0, false));
    }

    #[test]
    fn status_strips_extended_path_prefix() {
        assert_eq!(display_status(r"Saved \\?\C:\a\b.py"), r"Saved C:\a\b.py");
        assert_eq!(display_status(r"\\?\UNC\srv\share\f"), r"\\srv\share\f");
        assert_eq!(display_status("Line 3"), "Line 3");
    }

    #[test]
    fn rtl_locale_mirrors_shell_layout_helpers() {
        let _guard = crate::i18n::TEST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        crate::i18n::configure("en", None);
        assert!(!rtl_ui());
        assert_eq!(rtl_start_align(), egui::Align::Min);
        assert_eq!(
            rtl_horizontal_layout().main_dir(),
            egui::Direction::LeftToRight
        );
        assert_eq!(rtl_end_layout().main_dir(), egui::Direction::RightToLeft);

        crate::i18n::configure("ar", None);
        assert!(rtl_ui());
        assert_eq!(rtl_start_align(), egui::Align::Max);
        assert_eq!(
            rtl_horizontal_layout().main_dir(),
            egui::Direction::RightToLeft
        );
        assert_eq!(rtl_end_layout().main_dir(), egui::Direction::LeftToRight);
        assert!(rtl_horizontal_layout().prefer_right_to_left());

        let context = egui::Context::default();
        let mut mirrored = false;
        let mut output = context.run_ui(Default::default(), |ui| {
            rtl_root_ui(ui, |ui| {
                ui.horizontal(|ui| {
                    let first = ui
                        .allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover())
                        .0;
                    let second = ui
                        .allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover())
                        .0;
                    mirrored = first.left() > second.left();
                });
            });
        });
        output.textures_delta.clear();
        assert!(mirrored, "RTL horizontal flow should place the first item on the right");
        crate::i18n::configure("en", None);
    }

    #[test]
    fn rtl_shell_and_settings_render_in_arabic_locale() {
        let _guard = crate::i18n::TEST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        crate::i18n::configure("ar", None);
        let mut editor = EditorApp::new(None, "hello".to_owned(), String::new());
        editor.settings_open = true;
        editor.settings_draft = editor.base_config.clone();
        editor.settings_tab = 11;
        editor.ai_chat.open = true;
        editor.debug.sidebar_open = true;
        editor.workspace_state.outline_open = true;
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                ..Default::default()
            },
            |ui| {
                let ctx = ui.ctx().clone();
                editor.show_ui(ui, &ctx);
            },
        );
        output.textures_delta.clear();
        crate::i18n::configure("en", None);
    }
}
