use super::*;

#[derive(Clone)]
pub(super) struct SplitState {
    pub(super) left: String,
    pub(super) right: String,
    pub(super) active_left: bool,
    pub(super) vertical: bool,
    pub(super) minimized_left: bool,
    pub(super) minimized_right: bool,
    pub(super) maximized_left: bool,
    pub(super) maximized_right: bool,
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
                        vertical: true,
                        minimized_left: false,
                        minimized_right: false,
                        maximized_left: false,
                        maximized_right: false,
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
        self.lsp_function_folds.clear();
        self.invalidate_wrapped_lines_cache();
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
        self.apply_effective_config();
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
            vertical: split.vertical,
            minimized_left: split.minimized_left,
            minimized_right: split.minimized_right,
            maximized_left: split.maximized_left,
            maximized_right: split.maximized_right,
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
            vertical: true,
            minimized_left: false,
            minimized_right: false,
            maximized_left: false,
            maximized_right: false,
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

    pub(super) fn drop_tab_into_split(&mut self, index: usize, is_left: bool) -> bool {
        let Some(id) = self
            .tabs
            .iter()
            .find(|(candidate, _)| *candidate == index)
            .map(|(_, document)| document.recovery_name.clone())
        else {
            return false;
        };
        let Some(split) = &mut self.split else {
            return false;
        };
        if is_left {
            if split.right == id {
                std::mem::swap(&mut split.left, &mut split.right);
            } else {
                split.left = id;
            }
            split.active_left = true;
        } else {
            if split.left == id {
                std::mem::swap(&mut split.left, &mut split.right);
            } else {
                split.right = id;
            }
            split.active_left = false;
        }
        self.activate_split_tab(index);
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        self.status = format!(
            "Moved tab to {} pane",
            if is_left { "left" } else { "right" }
        );
        true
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
                repaired = markdown::undo_paste_autoindent(&text, self.active_tab_size());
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

    fn render_split_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tabs: &[(usize, String, String)],
        split: &SplitState,
        is_left: bool,
        active_left: &mut bool,
        selected: &mut Option<(bool, usize)>,
        action: &mut Option<SplitPaneAction>,
    ) {
        let id = if is_left { &split.left } else { &split.right };
        let other = if is_left { &split.right } else { &split.left };
        let (_, _, title) = tabs
            .iter()
            .find(|(_, candidate, _)| candidate == id)
            .unwrap();
        let maximized = if is_left {
            split.maximized_left
        } else {
            split.maximized_right
        };
        let minimized_self = if is_left {
            split.minimized_left
        } else {
            split.minimized_right
        };
        let minimized_other = if is_left {
            split.minimized_right
        } else {
            split.minimized_left
        };
        let active_side = *active_left == is_left;
        let palette = self.palette;
        ui.push_id(("split-pane", is_left), |ui| {
            let header_width = ui.available_width().max(0.0);
            egui::Frame::NONE
                .fill(palette.panel)
                .stroke(Stroke::new(1.0, topbar_alpha(palette.border, 190)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(7, 4))
                .show(ui, |ui| {
                    ui.set_width((header_width - 14.0).max(0.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 0.0);
                        let action_count: usize = if minimized_other { 4 } else { 3 };
                        let actions_width = action_count as f32 * 26.0
                            + action_count.saturating_sub(1) as f32 * 3.0;
                        let available_for_tab =
                            (ui.available_width() - actions_width - 4.0).max(72.0);
                        let title_font = egui::FontId::proportional(12.0);
                        let idle_text = palette.muted;
                        let measured = ui.painter().layout_no_wrap(
                            title.to_owned(),
                            title_font.clone(),
                            if active_side {
                                palette.text
                            } else {
                                idle_text
                            },
                        );
                        let tab_width = (measured.size().x + 48.0)
                            .min(240.0)
                            .min(available_for_tab)
                            .max(72.0);
                        let (tab_rect, tab_response) =
                            ui.allocate_exact_size(Vec2::new(tab_width, 26.0), Sense::click());
                        tab_response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                title,
                            )
                        });
                        let popup_open = egui::Popup::is_id_open(
                            ui.ctx(),
                            egui::Popup::default_response_id(&tab_response),
                        );
                        let hovered = tab_response.hovered();
                        let painter = ui.painter();
                        let tab_bg = if popup_open {
                            topbar_alpha(palette.accent, 34)
                        } else if hovered {
                            palette.surface
                        } else {
                            topbar_alpha(palette.surface, 140)
                        };
                        painter.rect_filled(tab_rect, CornerRadius::same(7), tab_bg);
                        painter.rect_stroke(
                            tab_rect,
                            CornerRadius::same(7),
                            Stroke::new(
                                1.0,
                                if popup_open || hovered {
                                    topbar_alpha(palette.accent, 120)
                                } else {
                                    topbar_alpha(palette.border, 210)
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if tab_response.has_focus() {
                            painter.rect_stroke(
                                tab_rect,
                                CornerRadius::same(7),
                                Stroke::new(2.0, palette.accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let dot_color = if active_side {
                            palette.accent
                        } else {
                            palette.muted
                        };
                        painter.circle_filled(
                            Pos2::new(tab_rect.left() + 11.0, tab_rect.center().y),
                            2.5,
                            dot_color,
                        );
                        let text_color = if popup_open {
                            palette.accent
                        } else if active_side || hovered {
                            palette.text
                        } else {
                            idle_text
                        };
                        let truncated_title = truncated_split_title(
                            painter,
                            title,
                            title_font,
                            text_color,
                            (tab_rect.width() - 46.0).max(0.0),
                        );
                        painter.galley(
                            Pos2::new(
                                tab_rect.left() + 19.0,
                                tab_rect.center().y - truncated_title.size().y * 0.5,
                            ),
                            truncated_title,
                            text_color,
                        );
                        let chevron_center =
                            Pos2::new(tab_rect.right() - 12.0, tab_rect.center().y);
                        let chevron_color =
                            if active_side || hovered || popup_open {
                                text_color
                            } else {
                                palette.muted
                            };
                        painter.add(egui::Shape::line(
                            vec![
                                chevron_center + Vec2::new(-3.0, -1.5),
                                chevron_center + Vec2::new(0.0, 1.5),
                                chevron_center + Vec2::new(3.0, -1.5),
                            ],
                            Stroke::new(1.3, chevron_color),
                        ));
                        let tab_response =
                            tab_response.on_hover_cursor(egui::CursorIcon::PointingHand);
                        egui::Popup::menu(&tab_response)
                            .frame(
                                egui::Frame::NONE
                                    .fill(palette.panel)
                                    .stroke(Stroke::new(
                                        1.0,
                                        topbar_alpha(palette.border, 220),
                                    ))
                                    .corner_radius(CornerRadius::same(9))
                                    .inner_margin(egui::Margin::same(6)),
                            )
                            .width(tab_rect.width().max(220.0))
                            .layout(egui::Layout::top_down_justified(egui::Align::Min))
                            .show(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                let mut shown = 0usize;
                                for (index, candidate, candidate_title) in tabs {
                                    if candidate == other {
                                        continue;
                                    }
                                    shown += 1;
                                    let selected_candidate = candidate == id;
                                    let (row_rect, row_response) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 27.0),
                                        Sense::click(),
                                    );
                                    row_response.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            ui.is_enabled(),
                                            candidate_title,
                                        )
                                    });
                                    let row_hovered = row_response.hovered();
                                    let painter = ui.painter();
                                    if selected_candidate {
                                        painter.rect_filled(
                                            row_rect,
                                            CornerRadius::same(6),
                                            topbar_alpha(palette.accent, 32),
                                        );
                                        painter.rect_stroke(
                                            row_rect,
                                            CornerRadius::same(6),
                                            Stroke::new(
                                                1.0,
                                                topbar_alpha(palette.accent, 90),
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if row_hovered {
                                        painter.rect_filled(
                                            row_rect,
                                            CornerRadius::same(6),
                                            palette.surface,
                                        );
                                    }
                                    if row_response.has_focus() {
                                        painter.rect_stroke(
                                            row_rect,
                                            CornerRadius::same(6),
                                            Stroke::new(2.0, palette.accent),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let color = if selected_candidate {
                                        palette.accent
                                    } else if row_hovered {
                                        palette.text
                                    } else {
                                        palette.muted
                                    };
                                    if selected_candidate {
                                        painter.circle_filled(
                                            Pos2::new(row_rect.left() + 12.0, row_rect.center().y),
                                            2.5,
                                            palette.accent,
                                        );
                                    }
                                    let galley = truncated_split_title(
                                        painter,
                                        candidate_title,
                                        egui::FontId::proportional(12.0),
                                        color,
                                        (row_rect.width() - 34.0).max(0.0),
                                    );
                                    painter.galley(
                                        Pos2::new(
                                            row_rect.left() + 22.0,
                                            row_rect.center().y - galley.size().y * 0.5,
                                        ),
                                        galley,
                                        color,
                                    );
                                    if row_response.clicked() {
                                        *selected = Some((is_left, *index));
                                        ui.close();
                                    }
                                }
                                if shown == 0 {
                                    ui.label("No other tabs");
                                }
                            });
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0, 0.0);
                                if split_pane_action_button(
                                    ui,
                                    SplitPaneIcon::Swap,
                                    "Swap panes",
                                    false,
                                    &palette,
                                )
                                .clicked()
                                {
                                    *action = Some(SplitPaneAction::Swap);
                                }
                                if minimized_other
                                    && split_pane_action_button(
                                        ui,
                                        SplitPaneIcon::ShowOther(is_left),
                                        "Restore minimized pane",
                                        true,
                                        &palette,
                                    )
                                    .clicked()
                                {
                                    *action = Some(SplitPaneAction::ToggleMin(!is_left));
                                }
                                if split_pane_action_button(
                                    ui,
                                    SplitPaneIcon::Minimize(minimized_self),
                                    "Minimize/restore pane",
                                    minimized_self,
                                    &palette,
                                )
                                .clicked()
                                {
                                    *action = Some(SplitPaneAction::ToggleMin(is_left));
                                }
                                if split_pane_action_button(
                                    ui,
                                    SplitPaneIcon::Maximize(maximized),
                                    "Maximize/restore pane",
                                    maximized,
                                    &palette,
                                )
                                .clicked()
                                {
                                    *action = Some(SplitPaneAction::ToggleMax(is_left));
                                }
                            },
                        );
                    });
                });
        });
        ui.add_space(6.0);
        let index = tabs
            .iter()
            .find(|(_, candidate, _)| candidate == id)
            .map(|(index, _, _)| *index);
        if let Some(index) = index {
            self.switch_active_tab(index);
            self.split_render_side = Some(is_left);
            self.split_render_inactive = *active_left != is_left;
            if self.split_render_inactive {
                let (rect, response) =
                    ui.allocate_exact_size(ui.available_size(), Sense::click());
                if response.clicked() {
                    *active_left = is_left;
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

    pub(super) fn show_split_editor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(split) = self.split.take() else {
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::unique("nova-split-left-rect"), egui::Rect::NOTHING);
                data.insert_temp(egui::Id::unique("nova-split-right-rect"), egui::Rect::NOTHING);
            });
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
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::unique("nova-split-left-rect"), egui::Rect::NOTHING);
                data.insert_temp(egui::Id::unique("nova-split-right-rect"), egui::Rect::NOTHING);
            });
            self.show_active_document(ui, ctx);
            return;
        }

        let previous_active_index = self.tabs.active_index();
        let mut split = split;
        let mut selected = None;
        let mut active_left = split.active_left;
        let mut pending_action: Option<SplitPaneAction> = None;
        self.split_render_frame = true;
        self.split = Some(split.clone());

        let max_left = split.maximized_left && !split.maximized_right;
        let max_right = split.maximized_right && !split.maximized_left;
        let show_left = max_left || (!max_right && !split.minimized_left);
        let show_right = max_right || (!max_left && !split.minimized_right);
        let effective_active_left = if !show_left {
            false
        } else if !show_right {
            true
        } else {
            active_left
        };
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let gap = 2.0_f32;
        let (left_rect, right_rect) = if show_left && show_right {
            if split.vertical {
                let half = ((area.width() - gap) * 0.5).max(0.0);
                (
                    egui::Rect::from_min_size(area.min, Vec2::new(half, area.height())),
                    egui::Rect::from_min_size(
                        Pos2::new(area.left() + half + gap, area.top()),
                        Vec2::new((area.width() - half - gap).max(0.0), area.height()),
                    ),
                )
            } else {
                let half = ((area.height() - gap) * 0.5).max(0.0);
                (
                    egui::Rect::from_min_size(area.min, Vec2::new(area.width(), half)),
                    egui::Rect::from_min_size(
                        Pos2::new(area.left(), area.top() + half + gap),
                        Vec2::new(area.width(), (area.height() - half - gap).max(0.0)),
                    ),
                )
            }
        } else if show_left {
            (area, egui::Rect::NOTHING)
        } else if show_right {
            (egui::Rect::NOTHING, area)
        } else {
            (egui::Rect::NOTHING, egui::Rect::NOTHING)
        };
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("nova-split-left-rect"),
                if show_left { left_rect } else { egui::Rect::NOTHING },
            );
            data.insert_temp(
                egui::Id::unique("nova-split-right-rect"),
                if show_right { right_rect } else { egui::Rect::NOTHING },
            );
        });
        let mut saved_active_left = effective_active_left;
        if show_left {
            ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                ui.set_clip_rect(left_rect);
                self.render_split_pane(
                    ui,
                    ctx,
                    &tabs,
                    &split,
                    true,
                    &mut saved_active_left,
                    &mut selected,
                    &mut pending_action,
                );
            });
        }
        if show_right {
            ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                ui.set_clip_rect(right_rect);
                self.render_split_pane(
                    ui,
                    ctx,
                    &tabs,
                    &split,
                    false,
                    &mut saved_active_left,
                    &mut selected,
                    &mut pending_action,
                );
            });
        }
        if !show_left && !show_right {
            ui.centered_and_justified(|ui| {
                ui.label("Both panes are minimized. Restore a pane from the View menu or command palette.");
            });
        }
        if show_left && show_right {
            if split.vertical {
                ui.painter().line_segment(
                    [
                        Pos2::new(left_rect.right() + gap * 0.5, area.top()),
                        Pos2::new(left_rect.right() + gap * 0.5, area.bottom()),
                    ],
                    Stroke::new(1.0, self.palette.border),
                );
            } else {
                ui.painter().line_segment(
                    [
                        Pos2::new(area.left(), left_rect.bottom() + gap * 0.5),
                        Pos2::new(area.right(), left_rect.bottom() + gap * 0.5),
                    ],
                    Stroke::new(1.0, self.palette.border),
                );
            }
        }
        active_left = saved_active_left;
        split.active_left = active_left;
        self.split = Some(split.clone());
        if let Some(action) = pending_action {
            match action {
                SplitPaneAction::ToggleMin(is_left) => {
                    if is_left {
                        split.minimized_left = !split.minimized_left;
                        if split.minimized_left {
                            split.maximized_left = false;
                            split.maximized_right = false;
                        }
                    } else {
                        split.minimized_right = !split.minimized_right;
                        if split.minimized_right {
                            split.maximized_left = false;
                            split.maximized_right = false;
                        }
                    }
                }
                SplitPaneAction::ToggleMax(is_left) => {
                    if is_left {
                        split.maximized_left = !split.maximized_left;
                        if split.maximized_left {
                            split.maximized_right = false;
                            split.minimized_left = false;
                            split.minimized_right = false;
                        }
                    } else {
                        split.maximized_right = !split.maximized_right;
                        if split.maximized_right {
                            split.maximized_left = false;
                            split.minimized_left = false;
                            split.minimized_right = false;
                        }
                    }
                }
                SplitPaneAction::Swap => {
                    std::mem::swap(&mut split.left, &mut split.right);
                    split.active_left = !split.active_left;
                    std::mem::swap(&mut split.minimized_left, &mut split.minimized_right);
                    std::mem::swap(&mut split.maximized_left, &mut split.maximized_right);
                }
            }
            self.split = Some(split.clone());
        }
        self.split_render_frame = false;

        if let Some((is_left, index)) = selected {
            if let Some((_, id, _)) = tabs.iter().find(|(candidate, _, _)| *candidate == index) {
                if is_left {
                    split.left = id.clone();
                } else {
                    split.right = id.clone();
                }
                split.active_left = is_left;
                self.split = Some(split.clone());
                if self.activate_split_tab(index) {
                    self.focus_initialized = false;
                }
            }
        }
        let final_active_left = self.split.as_ref().is_some_and(|split| split.active_left);
        let active_id = if final_active_left {
            self.split.as_ref().map(|split| split.left.clone())
        } else {
            self.split.as_ref().map(|split| split.right.clone())
        };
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

#[derive(Clone, Copy)]
enum SplitPaneIcon {
    Maximize(bool),
    Minimize(bool),
    ShowOther(bool),
    Swap,
}

fn truncated_split_title(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::text::Galley> {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_width {
        return full;
    }
    let mut truncated = String::new();
    for ch in text.chars() {
        let mut candidate = String::with_capacity(truncated.len() + ch.len_utf8() + 3);
        candidate.push_str(&truncated);
        candidate.push(ch);
        candidate.push('…');
        let galley = painter.layout_no_wrap(candidate, font.clone(), color);
        if galley.size().x > max_width {
            break;
        }
        truncated.push(ch);
    }
    truncated.push('…');
    painter.layout_no_wrap(truncated, font, color)
}

fn draw_split_pane_icon(
    painter: &egui::Painter,
    center: Pos2,
    icon: SplitPaneIcon,
    color: Color32,
) {
    let stroke = Stroke::new(1.35, color);
    match icon {
        SplitPaneIcon::Maximize(maximized) => {
            if maximized {
                let back = Rect::from_min_size(
                    center + Vec2::new(-5.5, -5.5),
                    Vec2::new(8.0, 8.0),
                );
                let front = Rect::from_min_size(
                    center + Vec2::new(-2.0, -2.0),
                    Vec2::new(8.0, 8.0),
                );
                painter.rect_stroke(
                    back,
                    CornerRadius::same(1),
                    stroke,
                    egui::StrokeKind::Inside,
                );
                painter.rect_stroke(
                    front,
                    CornerRadius::same(1),
                    stroke,
                    egui::StrokeKind::Inside,
                );
            } else {
                let frame = Rect::from_center_size(center, Vec2::new(11.0, 11.0));
                painter.rect_stroke(
                    frame,
                    CornerRadius::same(1),
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        SplitPaneIcon::Minimize(minimized) => {
            if minimized {
                painter.add(egui::Shape::line(
                    vec![
                        center + Vec2::new(-2.0, -4.0),
                        center + Vec2::new(2.0, 0.0),
                        center + Vec2::new(-2.0, 4.0),
                    ],
                    stroke,
                ));
            } else {
                painter.line_segment(
                    [center + Vec2::new(-5.0, 0.0), center + Vec2::new(5.0, 0.0)],
                    stroke,
                );
            }
        }
        SplitPaneIcon::ShowOther(other_on_right) => {
            let left = Rect::from_min_size(center + Vec2::new(-5.5, -4.5), Vec2::new(4.5, 9.0));
            let right = Rect::from_min_size(center + Vec2::new(1.0, -4.5), Vec2::new(4.5, 9.0));
            let (visible, hidden) = if other_on_right {
                (right, left)
            } else {
                (left, right)
            };
            painter.rect_filled(visible, CornerRadius::same(1), topbar_alpha(color, 75));
            painter.rect_stroke(
                visible,
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                hidden,
                CornerRadius::same(1),
                Stroke::new(1.0, topbar_alpha(color, 120)),
                egui::StrokeKind::Inside,
            );
        }
        SplitPaneIcon::Swap => {
            let top_y = center.y - 2.4;
            let bottom_y = center.y + 2.4;
            painter.line_segment(
                [
                    Pos2::new(center.x - 4.5, top_y),
                    Pos2::new(center.x + 4.0, top_y),
                ],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(center.x + 1.5, top_y - 2.2),
                    Pos2::new(center.x + 4.0, top_y),
                    Pos2::new(center.x + 1.5, top_y + 2.2),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    Pos2::new(center.x + 4.5, bottom_y),
                    Pos2::new(center.x - 4.0, bottom_y),
                ],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(center.x - 1.5, bottom_y - 2.2),
                    Pos2::new(center.x - 4.0, bottom_y),
                    Pos2::new(center.x - 1.5, bottom_y + 2.2),
                ],
                stroke,
            ));
        }
    }
}

fn split_pane_action_button(
    ui: &mut egui::Ui,
    icon: SplitPaneIcon,
    tooltip: &str,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip)
    });
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let background = rect.shrink(1.0);
    if active || hovered || pressed {
        let fill = if active {
            topbar_alpha(palette.accent, 40)
        } else if pressed {
            topbar_alpha(palette.border, 165)
        } else {
            palette.surface
        };
        ui.painter()
            .rect_filled(background, CornerRadius::same(7), fill);
        if active || hovered {
            ui.painter().rect_stroke(
                background,
                CornerRadius::same(7),
                Stroke::new(
                    1.0,
                    if active {
                        topbar_alpha(palette.accent, 115)
                    } else {
                        topbar_alpha(palette.border, 190)
                    },
                ),
                egui::StrokeKind::Inside,
            );
        }
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            background,
            CornerRadius::same(7),
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered || pressed {
        palette.text
    } else {
        palette.muted
    };
    draw_split_pane_icon(ui.painter(), rect.center(), icon, color);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

#[derive(Clone, Copy)]
enum SplitPaneAction {
    ToggleMin(bool),
    ToggleMax(bool),
    Swap,
}
