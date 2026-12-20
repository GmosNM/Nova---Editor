use super::*;

impl Terminal {
    pub fn show(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, palette: &Palette) {
        self.repaint_wake.set(Some(ctx.clone()));
        self.poll_results();
        self.flush_pending_output();
        if self.last_bell_audio && self.shell_config.bell_behavior == TerminalBellBehavior::Audio {
            unsafe {
                let _ = windows_sys::Win32::System::Diagnostics::Debug::Beep(880, 90);
            }
        }
        self.last_bell_audio = false;
        let tab_info: Vec<(u64, String, bool, String, bool)> = self
            .pty_sessions
            .iter()
            .map(|session| {
                (
                    session.id,
                    session.title.clone(),
                    session.alive,
                    session.profile_color.clone(),
                    session.running_command.is_some(),
                )
            })
            .collect();
        let profiles = self.shell_config.effective_profiles();
        let mut selected_session = None;
        let mut close_session = None;
        let mut request_close_session = None;
        let mut request_close_panel = false;
        let mut duplicate_session = None;
        let mut move_tab = None;
        let mut recolor_session = None;
        let mut rename_request = None;
        let mut add_session = false;
        let mut new_profile_session: Option<String> = None;
        let mut close_panel = false;
        let mut toggle_split = false;
        let active_pty_index = self
            .pty_sessions
            .iter()
            .position(|session| Some(session.id) == self.active_session);
        let mut focus_pending = self.focus_pending;
        let mut input_focused = false;
        let mut consumed_focus = false;
        let panel_rect = ui.max_rect();
        ui.vertical(|ui| {
            egui::Frame::NONE
                .fill(palette.panel)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                        let (badge_rect, badge_response) = ui.allocate_exact_size(
                            egui::Vec2::new(26.0, 26.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(
                            badge_rect,
                            egui::CornerRadius::same(7),
                            terminal_alpha(palette.accent, 28),
                        );
                        ui.painter().rect_stroke(
                            badge_rect.shrink(0.5),
                            egui::CornerRadius::same(7),
                            Stroke::new(1.0, terminal_alpha(palette.accent, 78)),
                            egui::StrokeKind::Inside,
                        );
                        paint_terminal_glyph(
                            ui.painter(),
                            TerminalGlyph::Terminal,
                            badge_rect.center(),
                            palette.accent,
                            0.9,
                        );
                        let _ = badge_response.on_hover_text(
                            "Drag the panel's top edge to resize. Shell sessions run in ConPTY.",
                        );
                        let _ = ui
                            .label(
                                RichText::new("TERMINAL")
                                    .strong()
                                    .size(10.5)
                                    .color(terminal_mix(
                                        palette.muted,
                                        palette.text,
                                        0.38,
                                    )),
                            )
                            .on_hover_text(
                                "Drag the panel's top edge to resize. Shell sessions run in ConPTY.",
                            );
                        ui.add_space(2.0);
                        let (divider, _) = ui.allocate_exact_size(
                            egui::Vec2::new(1.0, 18.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().line_segment(
                            [
                                Pos2::new(divider.center().x, divider.top() + 1.0),
                                Pos2::new(divider.center().x, divider.bottom() - 1.0),
                            ],
                            Stroke::new(1.0, terminal_alpha(palette.border, 210)),
                        );
                        ui.add_space(2.0);
                        let controls_reserve = 206.0;
                        let tab_area_width = (ui.available_width() - controls_reserve).max(0.0);
                        egui::ScrollArea::horizontal()
                            .id_salt("terminal_tabs")
                            .max_width(tab_area_width)
                            .max_height(28.0)
                            .auto_shrink([true, false])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = egui::Vec2::new(4.0, 0.0);
                                    for (id, title, running, tab_color, command_running) in &tab_info {
                                        let active = self.active_session == Some(*id);
                                        let tab_width = (tab_area_width
                                            / tab_info.len().clamp(1, 4) as f32)
                                            .clamp(118.0, 168.0);
                                        let (rect, tab_response) = ui.allocate_exact_size(
                                            egui::Vec2::new(tab_width, 28.0),
                                            egui::Sense::click(),
                                        );
                                        let title_label = title.clone();
                                        tab_response.widget_info(|| {
                                            egui::WidgetInfo::selected(
                                                egui::Role::Button,
                                                ui.is_enabled(),
                                                active,
                                                format!("Terminal {title_label}"),
                                            )
                                        });
                                        let hovered = tab_response.hovered();
                                        let radius = egui::CornerRadius::same(8);
                                        let painter = ui.painter();
                                        if active {
                                            painter.rect_filled(rect, radius, palette.surface);
                                            painter.rect_stroke(
                                                rect.shrink(0.5),
                                                radius,
                                                Stroke::new(
                                                    1.0,
                                                    terminal_alpha(palette.border, 230),
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let underline = Rect::from_min_size(
                                                Pos2::new(
                                                    rect.left() + 12.0,
                                                    rect.bottom() - 2.6,
                                                ),
                                                egui::Vec2::new(
                                                    (rect.width() - 24.0).max(0.0),
                                                    2.0,
                                                ),
                                            );
                                            painter.rect_filled(
                                                underline,
                                                egui::CornerRadius::same(1),
                                                palette.accent,
                                            );
                                        } else if hovered {
                                            painter.rect_filled(
                                                rect,
                                                radius,
                                                terminal_alpha(palette.surface, 155),
                                            );
                                        }
                                        if tab_response.has_focus() {
                                            painter.rect_stroke(
                                                rect,
                                                radius,
                                                Stroke::new(2.0, palette.accent),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        let dot = Pos2::new(rect.left() + 13.0, rect.center().y);
                                        let profile_dot = parse_terminal_color(tab_color);
                                        if *running {
                                            let live_color = profile_dot.unwrap_or(palette.insert);
                                            painter.circle_filled(
                                                dot,
                                                3.5,
                                                terminal_alpha(live_color, 36),
                                            );
                                            painter.circle_filled(dot, 2.2, live_color);
                                            if *command_running {
                                                let ring = Rect::from_center_size(
                                                    dot,
                                                    egui::Vec2::splat(13.0),
                                                );
                                                painter.rect_stroke(
                                                    ring,
                                                    egui::CornerRadius::same(4),
                                                    Stroke::new(
                                                        1.2,
                                                        terminal_alpha(palette.warning, 170),
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                            }
                                        } else if let Some(dot_color) = profile_dot {
                                            painter.circle_filled(dot, 2.4, dot_color);
                                        } else {
                                            painter.circle_stroke(
                                                dot,
                                                2.2,
                                                Stroke::new(1.1, palette.muted),
                                            );
                                        }
                                        let text_color = if active {
                                            palette.text
                                        } else if hovered {
                                            terminal_mix(palette.muted, palette.text, 0.55)
                                        } else {
                                            palette.muted
                                        };
                                        let font = egui::FontId::proportional(12.0);
                                        let max_text = (rect.width() - 49.0).max(0.0);
                                        let title = terminal_truncate_end(
                                            painter,
                                            title,
                                            &font,
                                            max_text,
                                        );
                                        let galley = painter.layout_no_wrap(
                                            title.clone(),
                                            font,
                                            text_color,
                                        );
                                        painter.galley(
                                            Pos2::new(
                                                rect.left() + 22.0,
                                                rect.center().y - galley.size().y / 2.0,
                                            ),
                                            galley,
                                            text_color,
                                        );
                                        let close_center =
                                            Pos2::new(rect.right() - 14.0, rect.center().y);
                                        let close_rect = Rect::from_center_size(
                                            close_center,
                                            egui::Vec2::splat(20.0),
                                        );
                                        let close_response = ui.interact(
                                            close_rect,
                                            egui::Id::unique(("terminal-tab-close", *id)),
                                            egui::Sense::click(),
                                        );
                                        close_response.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::Role::Button,
                                                ui.is_enabled(),
                                                format!("Close terminal {title}"),
                                            )
                                        });
                                        if close_response.has_focus() {
                                            painter.rect_stroke(
                                                close_rect,
                                                egui::CornerRadius::same(5),
                                                Stroke::new(2.0, palette.accent),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if close_response.hovered() {
                                            let danger = Color32::from_rgb(248, 113, 113);
                                            painter.circle_filled(
                                                close_center,
                                                9.0,
                                                terminal_alpha(danger, 28),
                                            );
                                            paint_terminal_glyph(
                                                painter,
                                                TerminalGlyph::Close,
                                                close_center,
                                                danger,
                                                0.68,
                                            );
                                        } else {
                                            paint_terminal_glyph(
                                                painter,
                                                TerminalGlyph::Close,
                                                close_center,
                                                if active {
                                                    terminal_mix(
                                                        palette.muted,
                                                        palette.text,
                                                        0.45,
                                                    )
                                                } else {
                                                    palette.muted
                                                },
                                                0.68,
                                            );
                                        }
                                        tab_response.context_menu(|ui| {
                                            if ui.button("Rename").clicked() {
                                                rename_request = Some(*id);
                                                ui.close();
                                            }
                                            if ui.button("Duplicate").clicked() {
                                                duplicate_session = Some(*id);
                                                ui.close();
                                            }
                                            if ui.button("Move left").clicked() {
                                                move_tab = Some((*id, -1));
                                                ui.close();
                                            }
                                            if ui.button("Move right").clicked() {
                                                move_tab = Some((*id, 1));
                                                ui.close();
                                            }
                                            ui.menu_button("Color", |ui| {
                                                for (label, value) in [
                                                    ("Accent", "#6ea8fe"),
                                                    ("Green", "#34d399"),
                                                    ("Amber", "#fbbf24"),
                                                    ("Red", "#f87171"),
                                                    ("Violet", "#a78bfa"),
                                                    ("Default", ""),
                                                ] {
                                                    if ui.button(label).clicked() {
                                                        recolor_session =
                                                            Some((*id, value.to_owned()));
                                                        ui.close();
                                                    }
                                                }
                                            });
                                            ui.separator();
                                            if ui.button("Close").clicked() {
                                                if *command_running {
                                                    request_close_session = Some(*id);
                                                } else {
                                                    close_session = Some(*id);
                                                }
                                                ui.close();
                                            }
                                        });
                                        if close_response.clicked() {
                                            if *command_running {
                                                request_close_session = Some(*id);
                                            } else {
                                                close_session = Some(*id);
                                            }
                                        } else if tab_response.clicked() {
                                            selected_session = Some(*id);
                                        }
                                    }
                                });
                            });
                        if terminal_icon_button(ui, TerminalGlyph::Plus, "New terminal", 26.0, false, palette)
                            .on_hover_text("New terminal")
                            .clicked()
                        {
                            add_session = true;
                        }
                        ui.menu_button("▾", |ui| {
                            ui.set_min_width(180.0);
                            ui.label(
                                RichText::new("New terminal with profile")
                                    .small()
                                    .strong()
                                    .color(palette.muted),
                            );
                            ui.separator();
                            for profile in &profiles {
                                let label = if profile.display_name().is_empty() {
                                    profile.id.clone()
                                } else {
                                    profile.display_name().to_owned()
                                };
                                let icon = if profile.icon.trim().is_empty() {
                                    String::new()
                                } else {
                                    format!("{} ", profile.icon.trim())
                                };
                                if ui.button(format!("{icon}{label}")).clicked() {
                                    new_profile_session = Some(profile.id.clone());
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text("Choose a terminal profile");
                        if terminal_labeled_button(
                            ui,
                            "Split",
                            TerminalGlyph::Split,
                            self.split,
                            palette,
                        )
                        .on_hover_text("Show two terminal sessions side by side")
                        .clicked()
                        {
                            toggle_split = true;
                        }
                        if terminal_labeled_button(
                            ui,
                            "Find",
                            TerminalGlyph::Find,
                            self.search_open,
                            palette,
                        )
                        .on_hover_text("Search terminal output across visible panes")
                        .clicked()
                        {
                            self.toggle_search();
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.add_space(2.0);
                                if terminal_icon_button(
                                    ui,
                                    TerminalGlyph::Close,
                                    "Hide terminal panel",
                                    26.0,
                                    true,
                                    palette,
                                )
                                .on_hover_text("Hide terminal panel")
                                .clicked()
                                {
                                    if self.any_running_command() {
                                        request_close_panel = true;
                                    } else {
                                        close_panel = true;
                                    }
                                }
                            },
                        );
                    });
                });
            let (header_rule, _) = ui.allocate_exact_size(
                egui::Vec2::new(ui.available_width(), 1.0),
                egui::Sense::hover(),
            );
            ui.painter().rect_filled(
                header_rule,
                0,
                terminal_alpha(palette.border, 195),
            );
            if self.search_open {
                self.show_search_bar(ui, palette);
            } else {
                self.search_focused = false;
                self.sync_search_matches();
            }
            focus_pending = self.focus_pending;

            let secondary_index = if self.split {
                self.split_session
                    .and_then(|id| {
                        self.pty_sessions
                            .iter()
                            .position(|session| session.id == id)
                    })
                    .filter(|index| Some(*index) != active_pty_index)
            } else {
                None
            };
            if let (Some(primary), Some(secondary)) = (active_pty_index, secondary_index) {
                let primary_id = self.pty_sessions[primary].id;
                let secondary_id = self.pty_sessions[secondary].id;
                let (first, second, first_id, second_id) = if primary < secondary {
                    let (left, right) = self.pty_sessions.split_at_mut(secondary);
                    (&mut left[primary], &mut right[0], primary_id, secondary_id)
                } else {
                    let (left, right) = self.pty_sessions.split_at_mut(primary);
                    (&mut left[secondary], &mut right[0], secondary_id, primary_id)
                };
                let mut left_focused = false;
                let mut left_consumed = false;
                let mut right_focused = false;
                let mut right_consumed = false;
                let mut left_activated = false;
                let mut right_activated = false;
                let current_active = self.active_session;
                let first_focus = focus_pending && current_active == Some(first_id);
                let second_focus = focus_pending && current_active == Some(second_id);
                let config_snapshot = self.shell_config.clone();
                let total_width = (ui.available_width() - 10.0).max(240.0);
                let pane_height = ui.available_height().max(120.0);
                let left_width = (total_width * self.split_ratio).clamp(120.0, total_width - 120.0);
                let right_width = (total_width - left_width).max(120.0);
                let mut next_ratio = self.split_ratio;
                let mut drag_origin = self.split_drag_origin;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(left_width, pane_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(left_width);
                            left_activated = show_pty_session(
                                ui,
                                ctx,
                                palette,
                                first,
                                &config_snapshot,
                                first_focus,
                                &mut left_focused,
                                &mut left_consumed,
                            );
                        },
                    );
                    let (divider_rect, divider_response) = ui.allocate_exact_size(
                        egui::Vec2::new(10.0, pane_height),
                        egui::Sense::drag(),
                    );
                    let line_color = if divider_response.hovered() || divider_response.dragged() {
                        palette.accent
                    } else {
                        terminal_alpha(palette.border, 160)
                    };
                    ui.painter().line_segment(
                        [
                            Pos2::new(divider_rect.center().x, divider_rect.top()),
                            Pos2::new(divider_rect.center().x, divider_rect.bottom()),
                        ],
                        Stroke::new(1.0, line_color),
                    );
                    if divider_response.drag_started() {
                        drag_origin = Some(self.split_ratio);
                    }
                    if divider_response.dragged() {
                        let origin = drag_origin.unwrap_or(self.split_ratio);
                        next_ratio = (origin + divider_response.drag_delta().x / total_width)
                            .clamp(0.2, 0.8);
                    }
                    if divider_response.drag_stopped() {
                        drag_origin = None;
                    }
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(right_width, pane_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(right_width);
                            right_activated = show_pty_session(
                                ui,
                                ctx,
                                palette,
                                second,
                                &config_snapshot,
                                second_focus,
                                &mut right_focused,
                                &mut right_consumed,
                            );
                        },
                    );
                });
                if (next_ratio - self.split_ratio).abs() > 0.0001 {
                    self.split_ratio = next_ratio;
                }
                self.split_drag_origin = drag_origin;
                if left_focused || right_focused {
                    input_focused = true;
                }
                if left_consumed || right_consumed {
                    consumed_focus = true;
                }
                if right_activated && current_active != Some(second_id) {
                    selected_session = Some(second_id);
                } else if left_activated && current_active != Some(first_id) {
                    selected_session = Some(first_id);
                }
            } else if let Some(index) = active_pty_index {
                let config_snapshot = self.shell_config.clone();
                let _ = show_pty_session(
                    ui,
                    ctx,
                    palette,
                    &mut self.pty_sessions[index],
                    &config_snapshot,
                    focus_pending,
                    &mut input_focused,
                    &mut consumed_focus,
                );
            } else {
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    let (badge, _) = ui.allocate_exact_size(
                        egui::Vec2::splat(34.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(
                        badge,
                        egui::CornerRadius::same(9),
                        terminal_alpha(palette.accent, 24),
                    );
                    ui.painter().rect_stroke(
                        badge.shrink(0.5),
                        egui::CornerRadius::same(9),
                        Stroke::new(1.0, terminal_alpha(palette.accent, 75)),
                        egui::StrokeKind::Inside,
                    );
                    paint_terminal_glyph(
                        ui.painter(),
                        TerminalGlyph::Terminal,
                        badge.center(),
                        palette.accent,
                        1.15,
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("No active terminal")
                            .strong()
                            .size(13.0)
                            .color(palette.text),
                    );
                    ui.label(
                        RichText::new("Press + to start a shell.")
                            .size(11.5)
                            .color(palette.muted),
                    );
                });
            }
        });
        let top_y = panel_rect.top() + 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(panel_rect.left(), top_y),
                Pos2::new(panel_rect.right(), top_y),
            ],
            Stroke::new(1.0, terminal_alpha(palette.border, 230)),
        );
        let glint_end = (panel_rect.left() + 88.0).min(panel_rect.right());
        ui.painter().line_segment(
            [
                Pos2::new(panel_rect.left() + 10.0, top_y),
                Pos2::new(glint_end, top_y),
            ],
            Stroke::new(1.0, terminal_alpha(palette.accent, 170)),
        );

        self.input_focused = input_focused;
        if consumed_focus {
            self.focus_pending = false;
        }
        if toggle_split {
            self.toggle_split();
        }
        if let Some(id) = selected_session {
            let previous_active = self.active_session;
            if self.split {
                if self.split_session == Some(id) {
                    self.split_session = previous_active.filter(|old| *old != id);
                } else if previous_active != Some(id) && self.split_session.is_none() {
                    self.split_session = previous_active.filter(|old| *old != id);
                }
            }
            self.active_session = Some(id);
            self.focus_pending = true;
        }
        if add_session {
            self.create_pty_session();
        }
        if let Some(profile) = new_profile_session {
            self.create_session_with_profile(&profile);
        }
        if let Some(id) = duplicate_session {
            self.duplicate_session(id);
        }
        if let Some((id, delta)) = move_tab {
            self.move_session(id, delta);
        }
        if let Some((id, color)) = recolor_session {
            self.set_session_color(id, &color);
        }
        if let Some(id) = rename_request {
            let current = self
                .pty_sessions
                .iter()
                .find(|session| session.id == id)
                .map(|session| session.title.clone())
                .unwrap_or_default();
            self.rename_target = Some((id, current));
        }
        if let Some(id) = close_session {
            self.close_session(id);
        }
        if let Some(id) = request_close_session {
            self.pending_close = Some(id);
        }
        if request_close_panel {
            self.pending_close_panel = true;
        }
        if close_panel {
            self.open = false;
            self.input_focused = false;
            self.search_focused = false;
            self.focus_pending = false;
        }

        self.show_terminal_dialogs(ctx, palette);

        if !self.open {
            self.repaint_wake.set(None);
            return;
        }
        let now = Instant::now();
        if let Some(until) = self
            .pty_sessions
            .iter()
            .filter_map(|session| session.bell_flash_until)
            .filter(|until| *until > now)
            .min()
        {
            ctx.request_repaint_after(until.saturating_duration_since(now));
        }
        if self.search_open {
            let ids = self.visible_session_ids();
            let delay = self
                .pty_sessions
                .iter()
                .filter(|session| ids.contains(&session.id) && session.alive && session.search_dirty)
                .filter_map(|session| session.search_computed_at)
                .map(|computed| Duration::from_millis(120).saturating_sub(computed.elapsed()))
                .min();
            if let Some(delay) = delay {
                ctx.request_repaint_after(delay);
            }
        }
    }

    pub(super) fn show_terminal_dialogs(&mut self, ctx: &egui::Context, palette: &Palette) {
        if let Some(id) = self.pending_close {
            let running = self.session_running_command(id);
            let title = self
                .pty_sessions
                .iter()
                .find(|session| session.id == id)
                .map(|session| session.title.clone())
                .unwrap_or_default();
            let mut close = false;
            let mut cancel = false;
            egui::Window::new("Close running terminal?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} is running: {}
Closing the terminal stops its process tree.",
                            title,
                            running.as_deref().unwrap_or("a command")
                        ))
                        .color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Close terminal").clicked() {
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if close {
                self.pending_close = None;
                self.close_session(id);
            } else if cancel {
                self.pending_close = None;
            }
        }
        if self.pending_close_panel {
            let running: Vec<String> = self
                .pty_sessions
                .iter()
                .filter_map(|session| session.running_command.clone())
                .collect();
            let mut close = false;
            let mut cancel = false;
            egui::Window::new("Hide terminal while commands run?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Background commands are still running:
{}",
                            running.join("
")
                        ))
                        .color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Hide terminal").clicked() {
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if close {
                self.pending_close_panel = false;
                self.open = false;
                self.input_focused = false;
                self.search_focused = false;
                self.focus_pending = false;
            } else if cancel {
                self.pending_close_panel = false;
            }
        }
        if let Some((id, mut text)) = self.rename_target.take() {
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Rename terminal tab")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(RichText::new("Tab title").color(palette.muted));
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .desired_width(240.0)
                            .hint_text("Terminal title"),
                    );
                    response.request_focus();
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            save = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                self.rename_session(id, &text);
            } else if !cancel {
                self.rename_target = Some((id, text));
            }
        }
        if let Some(url) = self.url_confirmation.clone() {
            let mut open = false;
            let mut cancel = false;
            egui::Window::new("Open external link?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "This is a non-HTTP link handled by another application:\n{url}"
                        ))
                        .color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Open link").clicked() {
                            open = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if open {
                self.url_confirmation = None;
                if let Some(active) = self.active_session
                    && let Some(session) = self
                        .pty_sessions
                        .iter_mut()
                        .find(|session| session.id == active)
                {
                    session.pending_open = Some(TerminalOpenRequest::Url(url));
                }
            } else if cancel {
                self.url_confirmation = None;
            }
        }
    }
}
