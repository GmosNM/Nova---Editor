use super::*;

pub(super) fn show_pty_session(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    palette: &Palette,
    session: &mut PtySession,
    config: &TerminalConfig,
    global_focus_pending: bool,
    input_focused: &mut bool,
    consumed_focus: &mut bool,
) -> bool {
    let mut copy_all = false;
    let mut restart = false;
    let mut rerun_last = false;
    let mut toolbar_action = false;
    let mut pane_activated = false;
    let last_record = session.last_command_record().cloned();
    let boundary_warning = session.boundary_warning.clone();
    let shell_title = session.emulator.title().to_owned();
    let shell_label = session.shell_label.clone();
    let directory_text = session.working_directory.as_deref().map(|directory| {
        normalize_terminal_path(directory.to_path_buf())
            .display()
            .to_string()
    });
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::new(4.0, 2.0);
        ui.add_space(10.0);
        let status_label = if session.alive {
            "Running"
        } else {
            shell_label.as_str()
        };
        let status = terminal_status_chip(ui, status_label, session.alive, palette);
        if !shell_title.is_empty() {
            let _ = status.on_hover_text(format!("Shell title: {shell_title}"));
        }
        let (separator, _) = ui.allocate_exact_size(
            egui::Vec2::new(1.0, 14.0),
            egui::Sense::hover(),
        );
        ui.painter().line_segment(
            [
                Pos2::new(separator.center().x, separator.top() + 1.0),
                Pos2::new(separator.center().x, separator.bottom() - 1.0),
            ],
            Stroke::new(1.0, terminal_alpha(palette.border, 180)),
        );
        if terminal_labeled_button(
            ui,
            "Restart",
            TerminalGlyph::Restart,
            false,
            palette,
        )
        .on_hover_text(format!(
            "Kill this shell and start a new {shell_label} in the terminal directory"
        ))
        .clicked()
        {
            restart = true;
        }
        if terminal_labeled_button(ui, "Clear", TerminalGlyph::Clear, false, palette)
            .on_hover_text("Clear the terminal screen and scrollback")
            .clicked()
        {
            session.emulator.clear();
            session.selection = None;
            session.completion = None;
            session.invalidate_search();
            toolbar_action = true;
        }
        if terminal_labeled_button(ui, "Copy", TerminalGlyph::Copy, false, palette)
            .on_hover_text("Copy selected text, or all terminal text without color codes")
            .clicked()
        {
            copy_all = true;
            toolbar_action = true;
        }
        if let Some(record) = last_record.as_ref() {
            let success = record.success;
            let marker = if success { "✓" } else { "✗" };
            let duration = record
                .duration_ms
                .map(|ms| format!(" {ms}ms"))
                .unwrap_or_default();
            let color = if success {
                palette.insert
            } else {
                Color32::from_rgb(248, 113, 113)
            };
            let label = ui
                .label(RichText::new(format!("{marker}{duration}")).size(10.5).color(color))
                .on_hover_text(format!(
                    "Last command: {} ({} -> {})",
                    record.command,
                    if success { "success" } else { "failed" },
                    record
                        .exit_code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "unknown".into())
                ));
            let _ = label;
            if terminal_labeled_button(ui, "Rerun", TerminalGlyph::Restart, false, palette)
                .on_hover_text("Run the last command again")
                .clicked()
            {
                rerun_last = true;
            }
        }
        if let Some(path) = directory_text.as_deref()
            && ui.available_width() > 100.0
        {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                let _ = terminal_path_chip(ui, path, palette).on_hover_text(path);
            });
        }
    });
    if restart {
        session.restart();
    }
    if rerun_last {
        let _ = session.rerun_last();
    }
    if toolbar_action || restart || rerun_last {
        session.focus_pending = true;
    }
    if copy_all {
        let text = session
            .selected_text()
            .unwrap_or_else(|| session.emulator.plain_text());
        ctx.copy_text(text);
    }
    if restart || toolbar_action || copy_all || rerun_last {
        pane_activated = true;
    }

    if let Some(warning) = boundary_warning.as_deref() {
        ui.add_space(2.0);
        egui::Frame::NONE
            .outer_margin(egui::Margin::symmetric(10, 2))
            .fill(terminal_alpha(Color32::from_rgb(240, 185, 80), 22))
            .stroke(Stroke::new(
                1.0,
                terminal_alpha(Color32::from_rgb(240, 185, 80), 110),
            ))
            .corner_radius(egui::CornerRadius::same(7))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(warning)
                        .size(10.0)
                        .color(Color32::from_rgb(240, 185, 80)),
                );
            });
    }
    let mut terminal_focused = false;
    let frame_output = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(Stroke::new(1.0, terminal_alpha(palette.border, 210)))
        .outer_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 4,
            bottom: 10,
        })
        .inner_margin(egui::Margin::symmetric(12, 10))
        .corner_radius(egui::CornerRadius::same(10))
        .show(ui, |ui| {
            let font = egui::FontId::monospace(config.font_size.clamp(6.0, 48.0));
            let m_galley =
                ui.painter()
                    .layout_no_wrap("M".to_owned(), font.clone(), palette.text);
            let mg_galley =
                ui.painter()
                    .layout_no_wrap("Mg".to_owned(), font.clone(), palette.text);
            let cell_width = m_galley.size().x.max(1.0);
            let row_height = (mg_galley.size().y + 1.0).max(1.0);
            let available_width = (ui.available_width() - 14.0).max(cell_width * 8.0);
            let available_height = ui.available_height().clamp(row_height * 4.0, 1200.0);
            let cols = ((available_width / cell_width).floor() as usize).max(2);
            let rows = ((available_height / row_height).floor() as usize).max(1);
            let view_height = rows as f32 * row_height;
            if session.emulator.cols() != cols || session.emulator.rows() != rows {
                session.resize(cols, rows);
            }
            let request_focus = session.focus_pending || global_focus_pending;
            let mut focused_now = false;
            let mut consumed = false;
            let mut completion_anchor: Option<Pos2> = None;

            let scroll_output = egui::ScrollArea::vertical()
                .id_salt(("terminal_pty", session.id))
                .max_height(view_height)
                .min_scrolled_height(view_height)
                .auto_shrink([false, false])
                .stick_to_bottom(session.follow)
                .show(ui, |ui| {
                    let total_rows = session.emulator.total_rows().max(1);
                    let content_width = (cols as f32 * cell_width).max(ui.available_width());
                    let content_size =
                        egui::Vec2::new(content_width, total_rows as f32 * row_height);
                    let (rect, _) =
                        ui.allocate_exact_size(content_size, egui::Sense::hover());
                    let response = ui.interact(
                        rect,
                        egui::Id::unique(("terminal_pty_content", session.id)),
                        egui::Sense::click_and_drag(),
                    );
                    if let Some(target_row) = session.scroll_to_row.take() {
                        let target_rect = Rect::from_min_size(
                            Pos2::new(rect.min.x, rect.min.y + target_row as f32 * row_height),
                            egui::Vec2::new(content_width, row_height),
                        );
                        ui.scroll_to_rect(target_rect, Some(egui::Align::Center));
                    }
                    let pointer_pressed =
                        response.hovered() && ctx.input(|input| input.pointer.any_pressed());
                    let clicked = response.clicked();
                    let modifiers = ctx.input(|input| input.modifiers);
                    let ctrl_held = modifiers.ctrl || modifiers.command;
                    let pointer_to_terminal = |pos: Pos2| TerminalPoint {
                        row: (((pos.y - rect.min.y) / row_height).floor() as isize)
                            .clamp(0, total_rows.saturating_sub(1) as isize)
                            as usize,
                        col: (((pos.x - rect.min.x) / cell_width).floor() as isize)
                            .clamp(0, cols.saturating_sub(1) as isize)
                            as usize,
                    };
                    if clicked || pointer_pressed {
                        pane_activated = true;
                    }
                    if clicked && ctrl_held {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let point = pointer_to_terminal(pos);
                            if let Some((_, _, token)) = link_token_at(session, point.row, point.col)
                                && let Some(request) =
                                    resolve_link_token(&token, session.working_directory.as_deref())
                            {
                                session.pending_open = Some(request);
                            }
                        }
                        session.completion = None;
                    }
                    if response.drag_started() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let point = pointer_to_terminal(pos);
                            session.selection = Some(TerminalSelection {
                                anchor: point,
                                focus: point,
                            });
                            session.completion = None;
                        }
                    } else if response.dragged() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let point = pointer_to_terminal(pos);
                            if let Some(selection) = session.selection.as_mut() {
                                selection.focus = point;
                            } else {
                                session.selection = Some(TerminalSelection {
                                    anchor: point,
                                    focus: point,
                                });
                            }
                        }
                    }
                    if config.copy_on_select && response.drag_stopped()
                        && let Some(text) = session.selected_text()
                    {
                        ctx.copy_text(text);
                    }
                    if clicked || pointer_pressed || request_focus {
                        response.request_focus();
                        session.focus_pending = false;
                        if request_focus {
                            consumed = true;
                        }
                    }
                    ctx.memory_mut(|memory| {
                        memory.set_focus_lock_filter(
                            response.id,
                            egui::EventFilter {
                                tab: true,
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: true,
                            },
                        );
                    });
                    if clicked && !response.dragged() {
                        session.selection = None;
                        session.completion = None;
                    }
                    let focused =
                        response.has_focus() || request_focus || pointer_pressed || clicked;
                    focused_now = focused;

                    let clip = ui.clip_rect().intersect(rect);
                    let painter = ui.painter().with_clip_rect(clip);
                    painter.rect_filled(clip, 0.0, palette.bg);
                    if clip.is_positive() {
                        let first_row = (((clip.min.y - rect.min.y) / row_height).floor()
                            as isize)
                            .max(0) as usize;
                        let last_row = ((((clip.max.y - rect.min.y) / row_height).ceil()
                            as isize)
                            .max(0) as usize)
                            .min(total_rows);
                        for row_index in first_row..last_row {
                            let Some(cells) = session.emulator.row_at(row_index) else {
                                continue;
                            };
                            let y = rect.min.y + row_index as f32 * row_height;
                            let limit = cells.len().min(cols);
                            for col in 0..limit {
                                let cell = &cells[col];
                                if cell.is_continuation() {
                                    continue;
                                }
                                let (_, background) =
                                    emulator::resolved_cell_colors(cell.style, palette);
                                if background != Color32::TRANSPARENT {
                                    let width = cell.width.max(1) as f32;
                                    let x = rect.min.x + col as f32 * cell_width;
                                    painter.rect_filled(
                                        Rect::from_min_size(
                                            Pos2::new(x, y),
                                            egui::Vec2::new(cell_width * width, row_height),
                                        ),
                                        0.0,
                                        background,
                                    );
                                }
                            }
                            let highlight_start = session
                                .search_matches
                                .partition_point(|found| found.row < row_index);
                            for found in session.search_matches[highlight_start..]
                                .iter()
                                .take_while(|found| found.row == row_index)
                            {
                                let highlight = if session.search_current == Some(*found) {
                                    Color32::from_rgba_unmultiplied(
                                        palette.accent.r(),
                                        palette.accent.g(),
                                        palette.accent.b(),
                                        150,
                                    )
                                } else {
                                    Color32::from_rgba_unmultiplied(255, 205, 80, 80)
                                };
                                painter.rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(
                                            rect.min.x + found.start_col as f32 * cell_width,
                                            y,
                                        ),
                                        Pos2::new(
                                            rect.min.x + found.end_col as f32 * cell_width,
                                            y + row_height,
                                        ),
                                    ),
                                    0.0,
                                    highlight,
                                );
                            }
                            if let Some((selection_start, selection_end)) =
                                session.selected_columns(row_index)
                            {
                                painter.rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(
                                            rect.min.x + selection_start as f32 * cell_width,
                                            y,
                                        ),
                                        Pos2::new(
                                            rect.min.x + selection_end as f32 * cell_width,
                                            y + row_height,
                                        ),
                                    ),
                                    0.0,
                                    Color32::from_rgba_unmultiplied(
                                        palette.selection.r(),
                                        palette.selection.g(),
                                        palette.selection.b(),
                                        175,
                                    ),
                                );
                            }
                            let mut col = 0usize;
                            while col < limit {
                                let cell = &cells[col];
                                if cell.is_continuation() {
                                    col += 1;
                                    continue;
                                }
                                if cell.width != 1 {
                                    if !cell.ch.is_control() {
                                        let (foreground, _) =
                                            emulator::resolved_cell_colors(cell.style, palette);
                                        paint_terminal_text(
                                            &painter,
                                            Pos2::new(
                                                rect.min.x + col as f32 * cell_width,
                                                y,
                                            ),
                                            &cell.ch.to_string(),
                                            &font,
                                            foreground,
                                            cell.style.underline,
                                            cell.style.italic,
                                        );
                                    }
                                    col += 1;
                                    continue;
                                }
                                let (foreground, _) =
                                    emulator::resolved_cell_colors(cell.style, palette);
                                let style_key =
                                    (foreground, cell.style.underline, cell.style.italic);
                                let start_col = col;
                                let mut text = String::new();
                                while col < limit {
                                    let current = &cells[col];
                                    if current.is_continuation() {
                                        col += 1;
                                        continue;
                                    }
                                    if current.width != 1 {
                                        break;
                                    }
                                    let (current_foreground, _) =
                                        emulator::resolved_cell_colors(current.style, palette);
                                    if (
                                        current_foreground,
                                        current.style.underline,
                                        current.style.italic,
                                    ) != style_key
                                    {
                                        break;
                                    }
                                    text.push(if current.ch.is_control() {
                                        ' '
                                    } else {
                                        current.ch
                                    });
                                    col += 1;
                                }
                                paint_terminal_text(
                                    &painter,
                                    Pos2::new(rect.min.x + start_col as f32 * cell_width, y),
                                    &text,
                                    &font,
                                    style_key.0,
                                    style_key.1,
                                    style_key.2,
                                );
                            }
                        }
                        if response.hovered()
                            && ctrl_held
                            && let Some(pos) = ctx.pointer_hover_pos()
                        {
                            let point = pointer_to_terminal(pos);
                            if let Some((link_start, link_end, token)) =
                                link_token_at(session, point.row, point.col)
                                && resolve_link_token(&token, session.working_directory.as_deref())
                                    .is_some()
                            {
                                let y = rect.min.y
                                    + (point.row + 1) as f32 * row_height
                                    - 1.0;
                                painter.line_segment(
                                    [
                                        Pos2::new(
                                            rect.min.x + link_start as f32 * cell_width,
                                            y,
                                        ),
                                        Pos2::new(rect.min.x + link_end as f32 * cell_width, y),
                                    ],
                                    Stroke::new(1.5, palette.accent),
                                );
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                        }
                        if session.emulator.cursor_visible()
                            && let Some(cursor_row) = session.emulator.cursor_absolute_row()
                            && cursor_row >= first_row
                            && cursor_row < last_row
                            && let Some((_, cursor_col)) = session.emulator.cursor(0)
                        {
                            let cursor_rect = Rect::from_min_size(
                                Pos2::new(
                                    rect.min.x + cursor_col as f32 * cell_width,
                                    rect.min.y + cursor_row as f32 * row_height,
                                ),
                                egui::Vec2::new(cell_width, row_height),
                            );
                            match config.cursor_style {
                                TerminalCursorStyle::Block => {
                                    if focused {
                                        painter.rect_filled(
                                            cursor_rect,
                                            0.0,
                                            Color32::from_rgba_unmultiplied(
                                                palette.accent.r(),
                                                palette.accent.g(),
                                                palette.accent.b(),
                                                90,
                                            ),
                                        );
                                        painter.rect_stroke(
                                            cursor_rect.shrink(0.5),
                                            1.0,
                                            Stroke::new(1.5, palette.accent),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else {
                                        painter.rect_stroke(
                                            cursor_rect.shrink(0.5),
                                            1.0,
                                            Stroke::new(1.0, palette.muted),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                }
                                TerminalCursorStyle::Bar => {
                                    let bar = Rect::from_min_size(
                                        cursor_rect.min,
                                        egui::Vec2::new(2.0, cursor_rect.height()),
                                    );
                                    painter.rect_filled(
                                        bar,
                                        0.0,
                                        if focused {
                                            palette.accent
                                        } else {
                                            palette.muted
                                        },
                                    );
                                }
                                TerminalCursorStyle::Underline => {
                                    let underline = Rect::from_min_size(
                                        Pos2::new(
                                            cursor_rect.left(),
                                            cursor_rect.bottom() - 2.0,
                                        ),
                                        egui::Vec2::new(cursor_rect.width(), 2.0),
                                    );
                                    painter.rect_filled(
                                        underline,
                                        0.0,
                                        if focused {
                                            palette.accent
                                        } else {
                                            palette.muted
                                        },
                                    );
                                }
                            }
                            if config.bell_behavior == TerminalBellBehavior::Visual
                                && session
                                    .bell_flash_until
                                    .is_some_and(|until| Instant::now() < until)
                            {
                                painter.rect_stroke(
                                    clip,
                                    0.0,
                                    Stroke::new(2.5, Color32::from_rgb(240, 185, 80)),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                    }

                    if focused {
                        let mut input_bytes: Vec<u8> = Vec::new();
                        let mut copy_requested = false;
                        let application_cursor = session.emulator.application_cursor();
                        let bracketed_paste = session.emulator.bracketed_paste();
                        let alt_active = session.emulator.alt_active();
                        let events = ctx.input(|input| input.events.clone());
                        for event in &events {
                            match event {
                                egui::Event::Text(text) => {
                                    input_bytes.extend_from_slice(text.as_bytes());
                                    if !alt_active {
                                        session.input_text(text);
                                    }
                                }
                                egui::Event::Paste(text) => {
                                    let multiline =
                                        text.contains('\n') || text.contains('\r');
                                    if config.multiline_paste_confirm && multiline {
                                        session.pending_paste = Some(text.clone());
                                    } else {
                                        paste_into_session(
                                            session,
                                            text,
                                            bracketed_paste,
                                            alt_active,
                                            &mut input_bytes,
                                        );
                                    }
                                }
                                egui::Event::Copy => {
                                    if let Some(text) = session.selected_text() {
                                        ctx.copy_text(text);
                                    } else {
                                        input_bytes.push(0x03);
                                        if !alt_active {
                                            session.reset_input_line();
                                        }
                                    }
                                }
                                egui::Event::Cut => {
                                    input_bytes.push(0x18);
                                }
                                egui::Event::Key {
                                    key,
                                    pressed: true,
                                    modifiers,
                                    ..
                                } => {
                                    if modifiers.ctrl && modifiers.shift && *key == Key::C {
                                        copy_requested = true;
                                        continue;
                                    }
                                    if modifiers.ctrl && modifiers.shift && *key == Key::V {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                                        continue;
                                    }
                                    if session.completion.is_some()
                                        && !modifiers.ctrl
                                        && !modifiers.alt
                                    {
                                        match key {
                                            Key::ArrowDown => {
                                                session.move_completion_selection(1);
                                                continue;
                                            }
                                            Key::ArrowUp => {
                                                session.move_completion_selection(-1);
                                                continue;
                                            }
                                            Key::Tab if !modifiers.shift => {
                                                if session.complete_on_tab() {
                                                    continue;
                                                }
                                            }
                                            Key::Escape => {
                                                session.completion = None;
                                                continue;
                                            }
                                            _ => {}
                                        }
                                    }
                                    if *key == Key::Tab
                                        && !modifiers.ctrl
                                        && !modifiers.alt
                                        && !modifiers.shift
                                    {
                                        if !alt_active && session.complete_on_tab() {
                                            continue;
                                        }
                                    }
                                    if !alt_active {
                                        match key {
                                            Key::Backspace => session.input_backspace(),
                                            Key::Delete => session.input_delete(),
                                            Key::ArrowLeft
                                                if !modifiers.ctrl && !modifiers.alt =>
                                            {
                                                session.input_left()
                                            }
                                            Key::ArrowRight
                                                if !modifiers.ctrl && !modifiers.alt =>
                                            {
                                                session.input_right()
                                            }
                                            Key::Home if !modifiers.ctrl && !modifiers.alt => {
                                                session.input_home()
                                            }
                                            Key::End if !modifiers.ctrl && !modifiers.alt => {
                                                session.input_end()
                                            }
                                            Key::ArrowUp | Key::ArrowDown
                                                if !modifiers.ctrl && !modifiers.alt =>
                                            {
                                                session.reset_input_line()
                                            }
                                            Key::Enter => session.input_execute(),
                                            _ => {}
                                        }
                                        if modifiers.ctrl
                                            && !modifiers.alt
                                            && !modifiers.shift
                                            && *key == Key::C
                                        {
                                            session.reset_input_line();
                                        }
                                    }
                                    if let Some(bytes) = encode_terminal_key(
                                        *key,
                                        *modifiers,
                                        application_cursor,
                                    ) {
                                        input_bytes.extend_from_slice(&bytes);
                                    }
                                }
                                _ => {}
                            }
                        }
                        if !input_bytes.is_empty() {
                            session.send_input(&input_bytes);
                        }
                        if copy_requested {
                            let text = session
                                .selected_text()
                                .unwrap_or_else(|| session.emulator.plain_text());
                            ctx.copy_text(text);
                        }
                        ctx.input_mut(|input| {
                            input.events.retain(|event| {
                                !matches!(
                                    event,
                                    egui::Event::Text(_)
                                        | egui::Event::Paste(_)
                                        | egui::Event::Copy
                                        | egui::Event::Cut
                                        | egui::Event::Key { .. }
                                )
                            });
                        });
                    }

                    if session.completion.is_some()
                        && session.emulator.cursor_visible()
                        && let Some(cursor_row) = session.emulator.cursor_absolute_row()
                        && let Some((_, cursor_col)) = session.emulator.cursor(0)
                    {
                        let cursor_x = rect.min.x + cursor_col as f32 * cell_width;
                        let cursor_y = rect.min.y + cursor_row as f32 * row_height;
                        let visible = cursor_y >= clip.min.y - row_height
                            && cursor_y <= clip.max.y + row_height;
                        completion_anchor = Some(if visible {
                            Pos2::new(cursor_x, cursor_y + row_height)
                        } else {
                            Pos2::new(rect.min.x, clip.bottom())
                        });
                    }

                    let has_selection = session
                        .selection
                        .is_some_and(|selection| selection.anchor != selection.focus);
                    let mut menu_copy = false;
                    let mut menu_copy_all = false;
                    let mut menu_paste = false;
                    let mut menu_select_all = false;
                    let mut menu_clear = false;
                    if config.right_click == TerminalRightClick::Paste && response.secondary_clicked() {
                        menu_paste = true;
                    }
                    if config.right_click == TerminalRightClick::ContextMenu {
                    response.context_menu(|ui| {
                        if ui
                            .add_enabled(has_selection, egui::Button::new("Copy"))
                            .clicked()
                        {
                            menu_copy = true;
                            ui.close();
                        }
                        if ui.button("Copy All").clicked() {
                            menu_copy_all = true;
                            ui.close();
                        }
                        if ui.button("Paste").clicked() {
                            menu_paste = true;
                            ui.close();
                        }
                        if ui.button("Select All").clicked() {
                            menu_select_all = true;
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Clear").clicked() {
                            menu_clear = true;
                            ui.close();
                        }
                    });
                    }
                    if menu_copy {
                        if let Some(text) = session.selected_text() {
                            ctx.copy_text(text);
                        }
                        session.focus_pending = true;
                        focused_now = true;
                    }
                    if menu_copy_all {
                        ctx.copy_text(session.emulator.plain_text());
                        session.focus_pending = true;
                        focused_now = true;
                    }
                    if menu_paste {
                        session.completion = None;
                        session.focus_pending = true;
                        focused_now = true;
                        response.request_focus();
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    if menu_select_all {
                        session.completion = None;
                        session.selection = Some(TerminalSelection {
                            anchor: TerminalPoint { row: 0, col: 0 },
                            focus: TerminalPoint {
                                row: total_rows.saturating_sub(1),
                                col: cols.saturating_sub(1),
                            },
                        });
                        session.focus_pending = true;
                        focused_now = true;
                    }
                    if menu_clear {
                        session.emulator.clear();
                        session.selection = None;
                        session.completion = None;
                        session.invalidate_search();
                        session.focus_pending = true;
                        focused_now = true;
                    }
                });

            if let Some(anchor) = completion_anchor
                && let Some(completion) = session.completion.as_ref()
            {
                let candidates: Vec<(String, bool)> = completion
                    .candidates
                    .iter()
                    .map(|candidate| (candidate.label.clone(), candidate.is_dir))
                    .collect();
                let selected = completion.selected.min(candidates.len().saturating_sub(1));
                if !candidates.is_empty() {
                    let screen = ctx.content_rect();
                    let width = 340.0_f32.min((screen.width() - 16.0).max(160.0));
                    let height = 220.0_f32.min((screen.height() - 16.0).max(80.0));
                    let x = anchor.x.clamp(
                        screen.left() + 8.0,
                        (screen.right() - width - 8.0).max(screen.left() + 8.0),
                    );
                    let y = anchor.y.clamp(
                        screen.top() + 8.0,
                        (screen.bottom() - height - 8.0).max(screen.top() + 8.0),
                    );
                    let mut clicked_candidate = None;
                    egui::Area::new(egui::Id::unique(("terminal-completion", session.id)))
                        .order(egui::Order::Foreground)
                        .fixed_pos(Pos2::new(x, y))
                        .show(ctx, |ui| {
                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                ui.set_width(width - 16.0);
                                ui.label(
                                    RichText::new("Path completion")
                                        .small()
                                        .strong()
                                        .color(palette.accent),
                                );
                                ui.separator();
                                egui::ScrollArea::vertical()
                                    .id_salt(("terminal-completion-list", session.id))
                                    .max_height(170.0)
                                    .show(ui, |ui| {
                                        for (index, (label, is_dir)) in
                                            candidates.iter().enumerate()
                                        {
                                            let text = if *is_dir {
                                                format!("▸ {label}")
                                            } else {
                                                format!("· {label}")
                                            };
                                            let item = ui.add(
                                                egui::Button::selectable(index == selected, text)
                                                    .sense(egui::Sense::click()),
                                            );
                                            if index == selected {
                                                ui.scroll_to_rect(
                                                    item.rect,
                                                    Some(egui::Align::Center),
                                                );
                                            }
                                            if item.clicked() {
                                                clicked_candidate = Some(index);
                                            }
                                        }
                                    });
                            });
                        });
                    if let Some(index) = clicked_candidate {
                        session.accept_completion_at(index);
                        session.focus_pending = true;
                        focused_now = true;
                    }
                }
            }

            if focused_now {
                *input_focused = true;
                terminal_focused = true;
            }
            if consumed {
                *consumed_focus = true;
            }
            let content_fits =
                scroll_output.content_size.y <= scroll_output.inner_rect.height() + 0.5;
            let at_bottom = content_fits
                || scroll_output.state.clamped_offset().y + scroll_output.inner_rect.height()
                    >= scroll_output.content_size.y - row_height;
            session.follow = at_bottom;
        });
    if session.pending_paste.is_some() {
        let mut confirm = false;
        let mut cancel = false;
        let text_preview = session
            .pending_paste
            .as_deref()
            .unwrap_or_default()
            .lines()
            .take(4)
            .collect::<Vec<_>>()
            .join("\n");
        let line_count = session
            .pending_paste
            .as_deref()
            .unwrap_or_default()
            .lines()
            .count();
        egui::Window::new("Paste multiple lines?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Pasting {line_count} lines can run multiple commands immediately."
                    ))
                    .color(palette.text),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(text_preview)
                            .monospace()
                            .size(11.0)
                            .color(palette.muted),
                    )
                    .truncate(),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Paste").clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if confirm
            && let Some(text) = session.pending_paste.take()
        {
            let mut bytes = Vec::new();
            let bracketed = session.emulator.bracketed_paste();
            let alt_active = session.emulator.alt_active();
            paste_into_session(session, &text, bracketed, alt_active, &mut bytes);
            session.send_input(&bytes);
            session.focus_pending = true;
        } else if cancel {
            session.pending_paste = None;
            session.focus_pending = true;
        }
    }
    if terminal_focused {
        let outer = frame_output.response.rect;
        let card_rect = Rect::from_min_max(
            Pos2::new(outer.left() + 11.0, outer.top() + 5.0),
            Pos2::new(outer.right() - 11.0, outer.bottom() - 11.0),
        );
        ui.painter().rect_stroke(
            card_rect,
            egui::CornerRadius::same(10),
            Stroke::new(1.0, terminal_alpha(palette.accent, 115)),
            egui::StrokeKind::Inside,
        );
    }
    pane_activated
}

pub(super) fn parse_terminal_color(value: &str) -> Option<Color32> {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color32::from_rgb(red, green, blue))
}

pub(super) fn paint_terminal_text(
    painter: &egui::Painter,
    pos: Pos2,
    text: &str,
    font: &egui::FontId,
    foreground: Color32,
    underline: bool,
    italic: bool,
) {
    if text.is_empty() || text.trim().is_empty() {
        return;
    }
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: foreground,
            italics: italic,
            underline: if underline {
                Stroke::new(1.0, foreground)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        },
    );
    let galley = painter.layout_job(job);
    painter.galley(pos, galley, foreground);
}
