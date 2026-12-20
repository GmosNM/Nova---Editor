use super::*;

pub(super) fn rtl_ui() -> bool {
    crate::i18n::text_direction() == "rtl"
}

pub(super) fn rtl_start_align() -> egui::Align {
    if rtl_ui() {
        egui::Align::Max
    } else {
        egui::Align::Min
    }
}

pub(super) fn rtl_horizontal_layout() -> egui::Layout {
    if rtl_ui() {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    }
}

pub(super) fn rtl_end_layout() -> egui::Layout {
    if rtl_ui() {
        egui::Layout::left_to_right(egui::Align::Center)
    } else {
        egui::Layout::right_to_left(egui::Align::Center)
    }
}

pub(super) fn rtl_root_ui<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    if rtl_ui() {
        ui.with_layout(egui::Layout::top_down(egui::Align::Max), add_contents)
            .inner
    } else {
        add_contents(ui)
    }
}

pub(crate) fn add_text_edit_context_menu(
    response: &egui::Response,
    ctx: &egui::Context,
    text: &str,
) {
    let has_selection = egui::TextEdit::load_state(ctx, response.id)
        .and_then(|state| state.cursor.char_range())
        .is_some_and(|range| range.primary.index != range.secondary.index);
    let mut cut = false;
    let mut copy = false;
    let mut paste = false;
    let mut select_all = false;
    response.context_menu(|ui| {
        if ui
            .add_enabled(has_selection, egui::Button::new("Cut"))
            .clicked()
        {
            cut = true;
            ui.close();
        }
        if ui
            .add_enabled(has_selection, egui::Button::new("Copy"))
            .clicked()
        {
            copy = true;
            ui.close();
        }
        if ui.button("Paste").clicked() {
            paste = true;
            ui.close();
        }
        ui.separator();
        if ui.button("Select All").clicked() {
            select_all = true;
            ui.close();
        }
    });
    if cut {
        response.request_focus();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut);
    }
    if copy {
        response.request_focus();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy);
    }
    if paste {
        response.request_focus();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
    if select_all {
        response.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(ctx, response.id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
            state.store(ctx, response.id);
        }
    }
}

pub(super) fn lock_focus_arrows(ctx: &egui::Context, id: egui::Id) {
    ctx.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
}

#[cfg(test)]
pub(super) fn toolbar_button(
    ui: &mut egui::Ui,
    text: impl Into<egui::WidgetText>,
    palette: &Palette,
) -> egui::Response {
    let height = ui
        .available_rect_before_wrap()
        .height()
        .clamp(28.0, 40.0)
        .max(30.0);
    ui.add(
        egui::Button::new(text)
            .sense(egui::Sense::click())
            .fill(palette.surface)
            .stroke(egui::Stroke::new(1.0, palette.border))
            .corner_radius(egui::CornerRadius::same(6))
            .min_size(egui::Vec2::new(0.0, height)),
    )
}

pub(super) fn modern_toggle(
    ui: &mut egui::Ui,
    checked: &mut bool,
    label: &str,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(11.5);
    let label_width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), palette.text)
        .size()
        .x;
    let track_width = 30.0;
    let width = (label_width + 9.0 + track_width + 6.0).min(ui.available_width().max(1.0));
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *checked, label)
    });
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let painter = ui.painter();
    if pressed {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(6),
            topbar_alpha(palette.border, 165),
        );
    } else if hovered {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(6),
            topbar_alpha(palette.surface, 190),
        );
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let text_color = if *checked {
        palette.text
    } else if hovered {
        mix_rgb(palette.muted, palette.text, 0.72)
    } else {
        mix_rgb(palette.muted, palette.text, 0.55)
    };
    let galley = painter.layout_no_wrap(label.to_owned(), font, text_color);
    let rtl = rtl_ui();
    painter.galley(
        Pos2::new(
            if rtl {
                rect.right() - 2.0 - galley.size().x
            } else {
                rect.left() + 2.0
            },
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_color,
    );
    let track = Rect::from_min_size(
        Pos2::new(
            if rtl {
                rect.left() + 2.0
            } else {
                rect.right() - track_width - 2.0
            },
            rect.center().y - 8.0,
        ),
        Vec2::new(track_width, 16.0),
    );
    let track_fill = if *checked {
        palette.accent
    } else {
        topbar_alpha(palette.border, 220)
    };
    painter.rect_filled(track, CornerRadius::same(8), track_fill);
    if !*checked {
        painter.rect_stroke(
            track,
            CornerRadius::same(8),
            Stroke::new(1.0, topbar_alpha(palette.muted, 90)),
            egui::StrokeKind::Inside,
        );
    }
    let knob_x = if *checked != rtl {
        track.right() - 8.0
    } else {
        track.left() + 8.0
    };
    let knob_color = if *checked {
        palette.bg
    } else {
        mix_rgb(palette.muted, palette.text, 0.6)
    };
    painter.circle_filled(Pos2::new(knob_x, track.center().y), 5.4, knob_color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn topbar_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

pub(super) fn mix_rgb(from: Color32, to: Color32, amount: f32) -> Color32 {
    let blend = |a: u8, b: u8| {
        (a as f32 + (b as f32 - a as f32) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        blend(from.r(), to.r()),
        blend(from.g(), to.g()),
        blend(from.b(), to.b()),
    )
}

pub(super) fn topbar_action_button(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(12.5);
    let idle = mix_rgb(palette.muted, palette.text, 0.55);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), idle);
    let width = (measured.size().x + 20.0).max(30.0);
    let (rect, response) = ui.allocate_exact_size(
        egui::Vec2::new(width, 28.0),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
    });
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let painter = ui.painter();
    if active {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(7),
            topbar_alpha(palette.accent, 36),
        );
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(7),
            egui::Stroke::new(1.0, topbar_alpha(palette.accent, 110)),
            egui::StrokeKind::Inside,
        );
    } else if pressed {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(7),
            topbar_alpha(palette.border, 165),
        );
    } else if hovered {
        painter.rect_filled(rect, egui::CornerRadius::same(7), palette.surface);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(7),
            egui::Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        idle
    };
    let galley = painter.layout_no_wrap(label.to_owned(), font, color);
    let pos = egui::Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    painter.galley(pos, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn topbar_divider(ui: &mut egui::Ui, palette: &Palette, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(5.0, 28.0), egui::Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [
            egui::Pos2::new(x, rect.center().y - height * 0.5),
            egui::Pos2::new(x, rect.center().y + height * 0.5),
        ],
        egui::Stroke::new(1.0, topbar_alpha(palette.border, 220)),
    );
}

#[derive(Clone, Copy)]
pub(super) enum StatusBarIcon {
    None,
    Dot(Color32),
    Branch,
}

#[derive(Clone, Copy)]
enum DiagnosticStatusIcon {
    Error,
    Warning,
    Info,
    Hint,
}

fn draw_diagnostic_status_icon(
    painter: &egui::Painter,
    center: Pos2,
    icon: DiagnosticStatusIcon,
    color: Color32,
) {
    let stroke = Stroke::new(1.35, color);
    match icon {
        DiagnosticStatusIcon::Error => {
            painter.circle_stroke(center, 4.4, stroke);
            let offset = 1.7;
            painter.line_segment(
                [
                    center + Vec2::new(-offset, -offset),
                    center + Vec2::new(offset, offset),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + Vec2::new(offset, -offset),
                    center + Vec2::new(-offset, offset),
                ],
                stroke,
            );
        }
        DiagnosticStatusIcon::Warning => {
            painter.add(egui::Shape::closed_line(
                vec![
                    center + Vec2::new(0.0, -4.9),
                    center + Vec2::new(4.9, 4.1),
                    center + Vec2::new(-4.9, 4.1),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    center + Vec2::new(0.0, -2.0),
                    center + Vec2::new(0.0, 1.0),
                ],
                Stroke::new(1.2, color),
            );
            painter.circle_filled(center + Vec2::new(0.0, 2.8), 0.85, color);
        }
        DiagnosticStatusIcon::Info => {
            painter.circle_stroke(center, 4.4, stroke);
            painter.circle_filled(center + Vec2::new(0.0, -2.4), 0.8, color);
            painter.line_segment(
                [
                    center + Vec2::new(0.0, -0.4),
                    center + Vec2::new(0.0, 2.6),
                ],
                stroke,
            );
        }
        DiagnosticStatusIcon::Hint => {
            painter.circle_stroke(center + Vec2::new(0.0, -1.0), 3.2, stroke);
            painter.line_segment(
                [
                    center + Vec2::new(-1.8, 3.1),
                    center + Vec2::new(1.8, 3.1),
                ],
                Stroke::new(1.2, color),
            );
            painter.line_segment(
                [
                    center + Vec2::new(-1.2, 4.5),
                    center + Vec2::new(1.2, 4.5),
                ],
                Stroke::new(1.2, color),
            );
        }
    }
}

pub(super) fn status_diagnostics_button(
    ui: &mut egui::Ui,
    counts: lsp::DiagnosticCounts,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(11.0);
    let entries = [
        (
            counts.errors,
            palette.error,
            DiagnosticStatusIcon::Error,
        ),
        (
            counts.warnings,
            palette.warning,
            DiagnosticStatusIcon::Warning,
        ),
        (
            counts.info,
            palette.accent,
            DiagnosticStatusIcon::Info,
        ),
        (
            counts.hints,
            mix_rgb(palette.muted, palette.text, 0.35),
            DiagnosticStatusIcon::Hint,
        ),
    ];
    let icon_width = 12.0;
    let icon_gap = 3.0;
    let item_gap = 6.0;
    let mut galleys = Vec::with_capacity(entries.len());
    let mut content_width = 0.0;
    for (count, _, _) in entries {
        let galley = ui.painter().layout_no_wrap(
            count.to_string(),
            font.clone(),
            Color32::WHITE,
        );
        content_width += icon_width + icon_gap + galley.size().x;
        galleys.push(galley);
    }
    content_width += item_gap * (entries.len().saturating_sub(1)) as f32;
    let width = content_width + 16.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!(
                "{} errors, {} warnings, {} info, {} hints",
                counts.errors, counts.warnings, counts.info, counts.hints
            ),
        )
    });
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let painter = ui.painter();
    if pressed {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(6),
            topbar_alpha(palette.border, 165),
        );
    } else if hovered {
        painter.rect_filled(rect, egui::CornerRadius::same(6), palette.surface);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            egui::Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let muted_count = topbar_alpha(mix_rgb(palette.muted, palette.text, 0.45), 155);
    let rtl = rtl_ui();
    let direction = if rtl { -1.0 } else { 1.0 };
    let mut x = if rtl {
        rect.right() - 8.0
    } else {
        rect.left() + 8.0
    };
    for ((count, color, icon), galley) in entries.into_iter().zip(galleys) {
        let color = if count > 0 {
            color
        } else if hovered {
            mix_rgb(palette.muted, palette.text, 0.68)
        } else {
            muted_count
        };
        draw_diagnostic_status_icon(
            painter,
            Pos2::new(x + direction * 5.0, rect.center().y),
            icon,
            color,
        );
        x += direction * (icon_width + icon_gap);
        let text_y = rect.center().y - galley.size().y * 0.5;
        let text_width = galley.size().x;
        let text_x = if rtl { x - text_width } else { x };
        painter.galley(Pos2::new(text_x, text_y), galley, color);
        x += direction * (text_width + item_gap);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn status_bar_button(
    ui: &mut egui::Ui,
    label: &str,
    icon: StatusBarIcon,
    label_color: Option<Color32>,
    enabled: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(11.0);
    let idle = mix_rgb(palette.muted, palette.text, 0.58);
    let base_color = label_color.unwrap_or(idle);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), base_color);
    let icon_width = match icon {
        StatusBarIcon::None => 0.0,
        StatusBarIcon::Dot(_) | StatusBarIcon::Branch => 15.0,
    };
    let width = measured.size().x + icon_width + 16.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::Vec2::new(width, 22.0),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            enabled && ui.is_enabled(),
            label,
        )
    });
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let painter = ui.painter();
    if pressed {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(6),
            topbar_alpha(palette.border, 165),
        );
    } else if hovered {
        painter.rect_filled(rect, egui::CornerRadius::same(6), palette.surface);
    }
    if enabled && response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            egui::Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let text_color = if !enabled {
        topbar_alpha(base_color, 115)
    } else if hovered {
        label_color.unwrap_or(palette.text)
    } else {
        base_color
    };
    let rtl = rtl_ui();
    let direction = if rtl { -1.0 } else { 1.0 };
    let mut x = if rtl {
        rect.right() - 8.0
    } else {
        rect.left() + 8.0
    };
    match icon {
        StatusBarIcon::None => {}
        StatusBarIcon::Dot(dot) => {
            let dot_color = if enabled {
                dot
            } else {
                topbar_alpha(dot, 110)
            };
            painter.circle_filled(
                egui::Pos2::new(x + direction * 3.0, rect.center().y),
                3.0,
                dot_color,
            );
            x += direction * 15.0;
        }
        StatusBarIcon::Branch => {
            let center_y = rect.center().y;
            let stroke = egui::Stroke::new(1.2, text_color);
            painter.line_segment(
                [
                    egui::Pos2::new(x + direction * 1.0, center_y - 4.5),
                    egui::Pos2::new(x + direction * 1.0, center_y + 4.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::Pos2::new(x + direction * 1.0, center_y + 1.5),
                    egui::Pos2::new(x + direction * 5.5, center_y - 2.0),
                ],
                stroke,
            );
            for point in [
                egui::Pos2::new(x + direction * 1.0, center_y - 4.5),
                egui::Pos2::new(x + direction * 1.0, center_y + 4.5),
                egui::Pos2::new(x + direction * 5.5, center_y - 3.0),
            ] {
                painter.circle_filled(point, 1.4, text_color);
            }
            x += direction * 15.0;
        }
    }
    let galley = painter.layout_no_wrap(label.to_owned(), font, text_color);
    let text_x = if rtl { x - galley.size().x } else { x };
    let pos = egui::Pos2::new(text_x, rect.center().y - galley.size().y * 0.5);
    painter.galley(pos, galley, text_color);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub(super) fn status_mode_badge(ui: &mut egui::Ui, label: &str, color: Color32) {
    let font = egui::FontId::proportional(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color);
    let width = galley.size().x + 24.0;
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(width, 20.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(6),
        topbar_alpha(color, 28),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(6),
        egui::Stroke::new(1.0, topbar_alpha(color, 80)),
        egui::StrokeKind::Inside,
    );
    let rtl = rtl_ui();
    painter.circle_filled(
        egui::Pos2::new(
            if rtl {
                rect.right() - 9.0
            } else {
                rect.left() + 9.0
            },
            rect.center().y,
        ),
        2.4,
        color,
    );
    painter.galley(
        egui::Pos2::new(
            if rtl {
                rect.right() - 16.0 - galley.size().x
            } else {
                rect.left() + 16.0
            },
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
}

pub(super) fn settings_nav_button(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    palette: &Palette,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        egui::Vec2::new(ui.available_width(), 32.0),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
    });
    let hovered = response.hovered();
    let painter = ui.painter();
    if active {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(7),
            topbar_alpha(palette.accent, 36),
        );
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(7),
            egui::Stroke::new(1.0, topbar_alpha(palette.accent, 100)),
            egui::StrokeKind::Inside,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::Pos2::new(
                    if rtl_ui() {
                        rect.right() - 4.5
                    } else {
                        rect.left() + 2.0
                    },
                    rect.top() + 7.0,
                ),
                egui::Vec2::new(2.5, rect.height() - 14.0),
            ),
            egui::CornerRadius::same(2),
            palette.accent,
        );
    } else if hovered {
        painter.rect_filled(rect, egui::CornerRadius::same(7), palette.surface);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(7),
            egui::Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        mix_rgb(palette.muted, palette.text, 0.55)
    };
    painter.text(
        egui::Pos2::new(
            if rtl_ui() {
                rect.right() - 13.0
            } else {
                rect.left() + 13.0
            },
            rect.center().y,
        ),
        if rtl_ui() {
            egui::Align2::RIGHT_CENTER
        } else {
            egui::Align2::LEFT_CENTER
        },
        label,
        egui::FontId::proportional(13.0),
        color,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Clone, Copy)]
pub(super) enum DialogBadgeIcon {
    Code,
    Branch,
    Push,
    Error,
    Check,
    Info,
}

pub(super) fn dialog_frame(palette: &Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.panel)
        .stroke(egui::Stroke::new(
            1.0,
            topbar_alpha(palette.border, 220),
        ))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
}

pub(super) fn dialog_card_frame(palette: &Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.surface)
        .stroke(egui::Stroke::new(
            1.0,
            topbar_alpha(palette.border, 160),
        ))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(12, 10))
}

pub(super) fn dialog_input_frame(palette: &Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.bg)
        .stroke(egui::Stroke::new(
            1.0,
            topbar_alpha(palette.border, 225),
        ))
        .corner_radius(egui::CornerRadius::same(7))
        .inner_margin(egui::Margin::symmetric(9, 7))
}

pub(super) fn dialog_divider(ui: &mut egui::Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(
        egui::Vec2::new(ui.available_width(), 1.0),
        egui::Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, 0, topbar_alpha(palette.border, 190));
}

pub(super) fn dialog_caps(ui: &mut egui::Ui, text: &str, color: Color32) {
    ui.label(RichText::new(text).strong().size(10.0).color(color));
}

fn dialog_button_impl(
    ui: &mut egui::Ui,
    label: &str,
    kind: DialogButtonKind,
    enabled: bool,
    palette: &Palette,
    height: f32,
    min_width: f32,
    font_size: f32,
    padding: f32,
) -> egui::Response {
    let font = egui::FontId::proportional(font_size);
    let measure_color = match kind {
        DialogButtonKind::Primary => palette.bg,
        DialogButtonKind::Danger => Color32::WHITE,
        DialogButtonKind::Secondary | DialogButtonKind::Ghost => palette.text,
    };
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), measure_color);
    let width = (measured.size().x + padding * 2.0).max(min_width);
    let interactive = enabled && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(
        egui::Vec2::new(width, height),
        if interactive {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, interactive, label)
    });
    let hovered = interactive && response.hovered();
    let pressed = interactive && response.is_pointer_button_down_on();
    let radius = if height < 28.0 { 6 } else { 7 };
    let (fill, stroke, text_color) = match kind {
        DialogButtonKind::Primary => {
            if interactive {
                let fill = if pressed {
                    mix_rgb(palette.accent, Color32::BLACK, 0.14)
                } else if hovered {
                    mix_rgb(palette.accent, Color32::WHITE, 0.10)
                } else {
                    palette.accent
                };
                (fill, fill, palette.bg)
            } else {
                (
                    mix_rgb(palette.surface, palette.accent, 0.24),
                    topbar_alpha(palette.accent, 50),
                    topbar_alpha(palette.bg, 145),
                )
            }
        }
        DialogButtonKind::Danger => {
            if interactive {
                let base = palette.error;
                let fill = if pressed {
                    mix_rgb(base, Color32::BLACK, 0.14)
                } else if hovered {
                    mix_rgb(base, Color32::WHITE, 0.10)
                } else {
                    base
                };
                (fill, fill, Color32::WHITE)
            } else {
                (
                    mix_rgb(palette.surface, palette.error, 0.22),
                    topbar_alpha(palette.error, 55),
                    topbar_alpha(palette.muted, 150),
                )
            }
        }
        DialogButtonKind::Secondary => {
            if interactive {
                let fill = if pressed {
                    mix_rgb(palette.surface, palette.border, 0.55)
                } else if hovered {
                    mix_rgb(palette.surface, palette.border, 0.35)
                } else {
                    palette.surface
                };
                let stroke = if hovered {
                    topbar_alpha(palette.accent, 130)
                } else {
                    topbar_alpha(palette.border, 220)
                };
                let text = if hovered {
                    palette.text
                } else {
                    mix_rgb(palette.muted, palette.text, 0.72)
                };
                (fill, stroke, text)
            } else {
                (
                    palette.surface,
                    topbar_alpha(palette.border, 145),
                    topbar_alpha(palette.muted, 150),
                )
            }
        }
        DialogButtonKind::Ghost => {
            if interactive {
                let fill = if pressed {
                    topbar_alpha(palette.border, 150)
                } else if hovered {
                    palette.surface
                } else {
                    Color32::TRANSPARENT
                };
                let text = if hovered {
                    palette.text
                } else {
                    mix_rgb(palette.muted, palette.text, 0.55)
                };
                (fill, Color32::TRANSPARENT, text)
            } else {
                (
                    Color32::TRANSPARENT,
                    Color32::TRANSPARENT,
                    topbar_alpha(palette.muted, 140),
                )
            }
        }
    };
    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, egui::CornerRadius::same(radius), fill);
    }
    if stroke != Color32::TRANSPARENT {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(radius),
            egui::Stroke::new(1.0, stroke),
            egui::StrokeKind::Inside,
        );
    }
    if interactive && response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(radius),
            egui::Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let galley = painter.layout_no_wrap(label.to_owned(), font, text_color);
    painter.galley(
        egui::Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_color,
    );
    if interactive {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub(super) fn dialog_button(
    ui: &mut egui::Ui,
    label: &str,
    kind: DialogButtonKind,
    enabled: bool,
    palette: &Palette,
) -> egui::Response {
    dialog_button_impl(ui, label, kind, enabled, palette, 30.0, 78.0, 12.5, 20.0)
}

pub(super) fn dialog_small_button(
    ui: &mut egui::Ui,
    label: &str,
    kind: DialogButtonKind,
    enabled: bool,
    palette: &Palette,
) -> egui::Response {
    dialog_button_impl(ui, label, kind, enabled, palette, 26.0, 44.0, 11.5, 16.0)
}

pub(super) fn dialog_icon_badge(
    ui: &mut egui::Ui,
    icon: DialogBadgeIcon,
    color: Color32,
    _palette: &Palette,
) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(34.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(9), topbar_alpha(color, 26));
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(9),
        egui::Stroke::new(1.0, topbar_alpha(color, 95)),
        egui::StrokeKind::Inside,
    );
    let center = rect.center();
    let stroke = egui::Stroke::new(1.7, color);
    match icon {
        DialogBadgeIcon::Code => {
            painter.add(egui::Shape::line(
                vec![
                    egui::Pos2::new(center.x - 6.0, center.y - 3.5),
                    egui::Pos2::new(center.x - 9.5, center.y),
                    egui::Pos2::new(center.x - 6.0, center.y + 3.5),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    egui::Pos2::new(center.x + 6.0, center.y - 3.5),
                    egui::Pos2::new(center.x + 9.5, center.y),
                    egui::Pos2::new(center.x + 6.0, center.y + 3.5),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    egui::Pos2::new(center.x + 2.2, center.y - 4.5),
                    egui::Pos2::new(center.x - 2.2, center.y + 4.5),
                ],
                stroke,
            );
        }
        DialogBadgeIcon::Branch => {
            painter.line_segment(
                [
                    egui::Pos2::new(center.x - 4.5, center.y - 5.5),
                    egui::Pos2::new(center.x - 4.5, center.y + 5.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::Pos2::new(center.x - 4.5, center.y + 1.0),
                    egui::Pos2::new(center.x + 4.0, center.y - 2.5),
                ],
                stroke,
            );
            for point in [
                egui::Pos2::new(center.x - 4.5, center.y - 5.5),
                egui::Pos2::new(center.x - 4.5, center.y + 5.5),
                egui::Pos2::new(center.x + 4.5, center.y - 3.0),
            ] {
                painter.circle_filled(point, 1.7, color);
            }
        }
        DialogBadgeIcon::Push => {
            painter.line_segment(
                [
                    egui::Pos2::new(center.x, center.y + 5.5),
                    egui::Pos2::new(center.x, center.y - 4.5),
                ],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    egui::Pos2::new(center.x - 4.0, center.y - 0.5),
                    egui::Pos2::new(center.x, center.y - 4.5),
                    egui::Pos2::new(center.x + 4.0, center.y - 0.5),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    egui::Pos2::new(center.x - 5.5, center.y + 5.5),
                    egui::Pos2::new(center.x + 5.5, center.y + 5.5),
                ],
                stroke,
            );
        }
        DialogBadgeIcon::Error => {
            painter.circle_stroke(center, 7.5, egui::Stroke::new(1.5, color));
            painter.line_segment(
                [
                    egui::Pos2::new(center.x, center.y - 3.5),
                    egui::Pos2::new(center.x, center.y + 1.0),
                ],
                stroke,
            );
            painter.circle_filled(egui::Pos2::new(center.x, center.y + 3.8), 1.2, color);
        }
        DialogBadgeIcon::Check => {
            painter.circle_stroke(center, 7.5, egui::Stroke::new(1.5, color));
            painter.add(egui::Shape::line(
                vec![
                    egui::Pos2::new(center.x - 3.8, center.y + 0.2),
                    egui::Pos2::new(center.x - 1.0, center.y + 3.0),
                    egui::Pos2::new(center.x + 4.2, center.y - 3.0),
                ],
                stroke,
            ));
        }
        DialogBadgeIcon::Info => {
            painter.circle_stroke(center, 7.5, egui::Stroke::new(1.5, color));
            painter.circle_filled(egui::Pos2::new(center.x, center.y - 3.5), 1.2, color);
            painter.line_segment(
                [
                    egui::Pos2::new(center.x, center.y - 0.5),
                    egui::Pos2::new(center.x, center.y + 4.0),
                ],
                stroke,
            );
        }
    }
}

pub(super) fn dialog_detail_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    palette: &Palette,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.allocate_ui_with_layout(
            egui::Vec2::new(86.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(86.0);
                ui.set_max_width(86.0);
                ui.add(
                    egui::Label::new(RichText::new(label).size(11.0).color(palette.muted)),
                );
            },
        );
        ui.add(
            egui::Label::new(RichText::new(value).size(12.0).color(palette.text)).wrap(),
        );
    });
}

pub(super) fn dialog_tag(ui: &mut egui::Ui, label: &str, color: Color32) {
    let font = egui::FontId::proportional(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, color);
    let width = (galley.size().x + 14.0).max(26.0);
    let (rect, _) = ui.allocate_exact_size(
        egui::Vec2::new(width, 18.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(5), topbar_alpha(color, 30));
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(5),
        egui::Stroke::new(1.0, topbar_alpha(color, 90)),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        egui::Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
}

pub(super) fn configure_windows_fonts(
    ctx: &egui::Context,
    fallbacks: &str,
    _ligatures: bool,
) -> Result<(), String> {
    let windows = env::var_os("WINDIR").ok_or("Windows font directory is unavailable")?;
    let directory = PathBuf::from(windows).join("Fonts");
    let mut fonts = egui::FontDefinitions::default();
    // Keep only egui's own icon font from the embedded defaults; native Windows
    // fonts replace the bundled text fonts and avoid parsing unused faces.
    for name in ["Hack", "Ubuntu-Light", "NotoEmoji-Regular", "emoji-icon-font"] {
        fonts.font_data.remove(name);
    }
    fonts
        .families
        .insert(egui::FontFamily::Proportional, Vec::new());
    fonts
        .families
        .insert(egui::FontFamily::Monospace, Vec::new());
    let mut loaded_files: Vec<String> = Vec::new();
    let mut errors = Vec::new();
    let ui_path = directory.join("segoeui.ttf");
    match fs::read(&ui_path) {
        Ok(data) => {
            fonts.font_data.insert(
                "windows-ui".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(data)),
            );
            loaded_files.push("segoeui.ttf".to_owned());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push("windows-ui".to_owned());
            }
        }
        Err(error) => errors.push(format!("{}: {error}", ui_path.display())),
    }
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("egui-icons".to_owned());
    }
    let mut configured = Vec::new();
    for (index, fallback) in fallbacks
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .enumerate()
    {
        let filename = match fallback.to_ascii_lowercase().as_str() {
            "cascadia mono" | "cascadia mono regular" => {
                ["CascadiaMono.ttf", "CascadiaCode.ttf"].as_slice()
            }
            "cascadia code" => ["CascadiaCode.ttf", "CascadiaMono.ttf"].as_slice(),
            "consolas" => ["consola.ttf"].as_slice(),
            "segoe ui" => ["segoeui.ttf"].as_slice(),
            "courier new" => ["cour.ttf"].as_slice(),
            "lucida console" => ["lucon.ttf"].as_slice(),
            "jetbrains mono" => ["JetBrainsMono-Regular.ttf"].as_slice(),
            "fira code" => ["FiraCode-Regular.ttf"].as_slice(),
            "source code pro" => ["SourceCodePro-Regular.ttf"].as_slice(),
            _ => {
                let direct = directory.join(fallback);
                let name = direct
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(fallback)
                    .to_ascii_lowercase();
                if direct.is_file() && !loaded_files.contains(&name) {
                    if let Ok(data) = fs::read(&direct) {
                        let key = format!("custom-{index}");
                        fonts.font_data.insert(
                            key.clone(),
                            std::sync::Arc::new(egui::FontData::from_owned(data)),
                        );
                        loaded_files.push(name);
                        configured.push(key);
                    }
                }
                continue;
            }
        };
        if let Some((name, data)) = filename.iter().find_map(|name| {
            let path = directory.join(name);
            fs::read(&path).ok().map(|data| (*name, data))
        }) {
            let lower = name.to_ascii_lowercase();
            if loaded_files.contains(&lower) {
                continue;
            }
            let key = format!("custom-{index}");
            fonts.font_data.insert(
                key.clone(),
                std::sync::Arc::new(egui::FontData::from_owned(data)),
            );
            loaded_files.push(lower);
            configured.push(key);
        }
    }
    if !configured.is_empty() {
        let monospace = fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default();
        for (offset, key) in configured.iter().enumerate() {
            monospace.insert(offset, key.clone());
        }
    }
    ctx.set_fonts(fonts);
    let lazy_fonts = [
        ("windows-symbols", "seguisym.ttf"),
        ("windows-emoji", "seguiemj.ttf"),
    ];
    let mut lazy_paths = Vec::new();
    for (name, filename) in lazy_fonts {
        let path = directory.join(filename);
        if path.is_file() {
            lazy_paths.push((name, path));
        } else {
            errors.push(format!("{}: file not found", path.display()));
        }
    }
    let symbol = std::sync::Arc::new(std::sync::Mutex::new(None::<Option<egui::FontData>>));
    let emoji = std::sync::Arc::new(std::sync::Mutex::new(None::<Option<egui::FontData>>));
    let symbol_path = lazy_paths
        .iter()
        .find(|(name, _)| *name == "windows-symbols")
        .map(|(_, path)| path.clone());
    let emoji_path = lazy_paths
        .iter()
        .find(|(name, _)| *name == "windows-emoji")
        .map(|(_, path)| path.clone());
    ctx.set_font_providers(vec![std::sync::Arc::new(
        move |request: &egui::FallbackRequest<'_>| {
            let character = request.cluster.chars().next()?;
            let use_emoji = matches!(character as u32, 0x1F000..=0x1FAFF);
            let (path, cache, name) = if use_emoji {
                (emoji_path.as_ref()?, &emoji, "windows-emoji")
            } else {
                (symbol_path.as_ref()?, &symbol, "windows-symbols")
            };
            let mut guard = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let data = guard.get_or_insert_with(|| {
                fs::read(path)
                    .ok()
                    .map(egui::FontData::from_owned)
            });
            data.clone().map(|data| {
                egui::FontInsert::new(
                    name,
                    data,
                    vec![egui::InsertFontFamily {
                        family: request.family.clone(),
                        priority: egui::FontPriority::Lowest,
                    }],
                )
            })
        },
    )]);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Some Windows fallback fonts could not be loaded: {}",
            errors.join("; ")
        ))
    }
}

#[cfg(test)]
pub(super) fn visible_editor_rows(viewport_height: f32) -> usize {
    visible_editor_rows_for(viewport_height, LINE_HEIGHT)
}

pub(super) fn visible_editor_rows_for(viewport_height: f32, line_height: f32) -> usize {
    ((viewport_height - 24.0).max(line_height) / line_height) as usize
}

pub(super) fn show_workspace_entry_tooltip(
    ui: &mut egui::Ui,
    entry: &WorkspaceEntry,
    palette: &Palette,
) {
    let kind = if entry.is_dir {
        "Folder".to_owned()
    } else {
        entry.path.extension().map_or_else(
            || "File".to_owned(),
            |extension| format!("{} file", extension.to_string_lossy().to_uppercase()),
        )
    };
    ui.set_min_width(250.0);
    ui.set_max_width(360.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(if entry.is_dir { "▸" } else { "·" })
                .size(20.0)
                .color(if entry.is_dir {
                    palette.accent
                } else {
                    palette.text
                }),
        );
        ui.vertical(|ui| {
            ui.label(RichText::new(&entry.name).strong().color(palette.text));
            ui.label(RichText::new(kind).small().color(palette.muted));
        });
    });
    ui.separator();
    ui.label(
        RichText::new(entry.path.display().to_string())
            .small()
            .color(palette.muted),
    );
    ui.add_space(3.0);
    ui.label(
        RichText::new(if entry.is_dir {
            "Click to expand or collapse this folder"
        } else {
            "Click to open this file"
        })
        .small()
        .color(palette.accent),
    );
}

pub(super) fn workspace_entry_icon(entry: &WorkspaceEntry) -> (&'static str, Color32) {
    if entry.is_dir {
        return ("▸", ACCENT);
    }

    let file_name = entry.name.to_ascii_lowercase();
    if matches!(
        file_name.as_str(),
        "dockerfile" | "containerfile"
    ) {
        return ("DKR", Color32::from_rgb(90, 165, 235));
    }
    if matches!(file_name.as_str(), "makefile" | "gnumakefile") {
        return ("MK", Color32::from_rgb(215, 145, 90));
    }
    if matches!(file_name.as_str(), "license" | "licence") {
        return ("LIC", Color32::from_rgb(190, 175, 110));
    }
    if file_name == ".gitignore" || file_name == ".gitattributes" || file_name == ".gitmodules" {
        return ("GIT", Color32::from_rgb(235, 130, 90));
    }
    if file_name == ".env" || file_name.starts_with(".env.") {
        return ("ENV", Color32::from_rgb(220, 190, 95));
    }
    match entry
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" => ("RS", Color32::from_rgb(240, 145, 90)),
        "py" => ("PY", Color32::from_rgb(90, 165, 235)),
        "js" | "jsx" | "mjs" | "cjs" => ("JS", Color32::from_rgb(240, 205, 90)),
        "ts" | "tsx" => ("TS", Color32::from_rgb(85, 155, 230)),
        "md" | "markdown" => ("MD", Color32::from_rgb(150, 175, 210)),
        "json" => ("{}", Color32::from_rgb(230, 190, 90)),
        "toml" | "yaml" | "yml" => ("CFG", Color32::from_rgb(190, 145, 225)),
        "html" | "htm" => ("<>", Color32::from_rgb(235, 135, 85)),
        "css" | "scss" | "sass" => ("CSS", Color32::from_rgb(100, 160, 235)),
        "go" => ("GO", Color32::from_rgb(95, 205, 210)),
        "java" => ("JV", Color32::from_rgb(225, 125, 105)),
        "kt" | "kts" => ("KT", Color32::from_rgb(155, 135, 235)),
        "scala" | "sc" => ("SC", Color32::from_rgb(225, 105, 105)),
        "groovy" | "gradle" => ("GRV", Color32::from_rgb(115, 180, 165)),
        "c" => ("C", Color32::from_rgb(115, 160, 220)),
        "h" => ("H", Color32::from_rgb(115, 160, 220)),
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => {
            ("C++", Color32::from_rgb(115, 160, 220))
        }
        "cs" => ("C#", Color32::from_rgb(130, 175, 110)),
        "fs" | "fsx" => ("FS", Color32::from_rgb(110, 165, 210)),
        "vb" => ("VB", Color32::from_rgb(135, 155, 215)),
        "rb" => ("RB", Color32::from_rgb(225, 105, 115)),
        "php" => ("PHP", Color32::from_rgb(145, 145, 205)),
        "swift" => ("SW", Color32::from_rgb(240, 140, 95)),
        "dart" => ("DA", Color32::from_rgb(85, 195, 205)),
        "lua" => ("LUA", Color32::from_rgb(90, 120, 225)),
        "r" => ("R", Color32::from_rgb(95, 155, 225)),
        "ex" | "exs" => ("EX", Color32::from_rgb(165, 120, 200)),
        "erl" | "hrl" => ("ERL", Color32::from_rgb(205, 115, 155)),
        "hs" => ("HS", Color32::from_rgb(170, 140, 220)),
        "clj" | "cljs" | "cljc" | "edn" => ("CLJ", Color32::from_rgb(125, 195, 125)),
        "vue" => ("VUE", Color32::from_rgb(95, 195, 145)),
        "svelte" => ("SV", Color32::from_rgb(235, 115, 85)),
        "astro" => ("AS", Color32::from_rgb(215, 130, 190)),
        "zig" => ("ZIG", Color32::from_rgb(235, 190, 90)),
        "nim" => ("NIM", Color32::from_rgb(235, 200, 115)),
        "ps1" | "psm1" | "psd1" => ("PS", Color32::from_rgb(100, 155, 225)),
        "sh" | "bash" | "zsh" | "fish" => ("$>", Color32::from_rgb(130, 195, 140)),
        "bat" | "cmd" => ("BAT", Color32::from_rgb(150, 185, 140)),
        "sql" => ("DB", Color32::from_rgb(185, 145, 225)),
        "xml" | "xsd" | "xsl" => ("XML", Color32::from_rgb(215, 145, 100)),
        "ini" | "cfg" | "conf" | "properties" => ("CFG", Color32::from_rgb(190, 145, 225)),
        "env" => ("ENV", Color32::from_rgb(220, 190, 95)),
        "lock" => ("LCK", Color32::from_rgb(165, 165, 175)),
        "wasm" | "wat" => ("WASM", Color32::from_rgb(155, 125, 215)),
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "ico" => {
            ("IMG", Color32::from_rgb(185, 145, 225))
        }
        "pdf" => ("PDF", Color32::from_rgb(225, 105, 95)),
        "zip" | "gz" | "tar" | "7z" | "rar" => ("ZIP", Color32::from_rgb(205, 175, 105)),
        "mp3" | "wav" | "flac" | "ogg" => ("AUD", Color32::from_rgb(150, 195, 130)),
        "mp4" | "mov" | "mkv" | "webm" => ("VID", Color32::from_rgb(145, 155, 225)),
        "ttf" | "otf" | "woff" | "woff2" => ("FNT", Color32::from_rgb(185, 150, 205)),
        "txt" | "log" | "text" => ("TXT", MUTED),
        _ => ("FILE", MUTED),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PopupScrollState {
    pub(super) rect: Rect,
    pub(super) offset: Vec2,
    pub(super) max_offset: Vec2,
}

pub(super) fn show_signature_help(
    ctx: &egui::Context,
    position: Pos2,
    signature: &lsp::SignatureHelp,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
) {
    let screen = ctx.content_rect();
    let size = Vec2::new(
        (screen.width() - 16.0).clamp(0.0, 720.0),
        (screen.height() - 16.0).clamp(0.0, 300.0),
    );
    egui::Area::new(egui::Id::unique("lsp-signature"))
        .order(egui::Order::Foreground)
        .fixed_pos(fit_popup_position(screen, position, size))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(size.x);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Signature").strong().color(palette.accent));
                    if signature.signature_count > 1 {
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                signature.active_signature + 1,
                                signature.signature_count
                            ))
                            .small()
                            .color(palette.muted),
                        );
                    }
                });
                egui::ScrollArea::both()
                    .id_salt("signature-content")
                    .max_width(size.x)
                    .max_height(size.y)
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        let mut job = egui::text::LayoutJob::default();
                        let normal = egui::TextFormat {
                            font_id: FontId::monospace(14.0),
                            color: palette.text,
                            ..Default::default()
                        };
                        if let Some(range) = &signature.active_range {
                            job.append(&signature.label[..range.start], 0.0, normal.clone());
                            let mut active = normal.clone();
                            active.color = palette.accent;
                            active.background = palette.bracket_match;
                            job.append(&signature.label[range.clone()], 0.0, active);
                            job.append(&signature.label[range.end..], 0.0, normal);
                        } else {
                            job.append(&signature.label, 0.0, normal);
                        }
                        ui.label(job);
                        if let Some(documentation) = signature.parameter_documentation.as_deref()
                            && !documentation.is_empty()
                        {
                            ui.separator();
                            markdown::render(ui, documentation, highlighter, palette);
                        }
                        if let Some(documentation) = signature.documentation.as_deref()
                            && !documentation.is_empty()
                            && signature.parameter_documentation.as_deref() != Some(documentation)
                        {
                            ui.separator();
                            markdown::render(ui, documentation, highlighter, palette);
                        }
                    });
            });
        });
}

pub(super) fn show_lsp_text(
    ctx: &egui::Context,
    id: &str,
    position: Pos2,
    title: &str,
    text: &str,
    scroll_offset: Vec2,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
) -> PopupScrollState {
    let screen = ctx.content_rect();
    let popup_max_size = Vec2::new(
        (screen.width() - 16.0).max(0.0).min(720.0),
        (screen.height() - 16.0).max(0.0).min(560.0),
    );
    let position = fit_popup_position(screen, position, popup_max_size);
    let area = egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(position)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(popup_max_size.x);
                ui.label(RichText::new(title).strong().color(palette.accent));
                ui.separator();
                egui::ScrollArea::both()
                    .id_salt("lsp-text-content")
                    .scroll_offset(scroll_offset)
                    .max_width(popup_max_size.x)
                    .max_height(popup_max_size.y)
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        markdown::render(ui, text, highlighter, palette);
                    })
            })
        });
    let scroll = area.inner.inner;
    PopupScrollState {
        rect: area.response.rect,
        offset: scroll.state.clamped_offset(),
        max_offset: Vec2::new(
            (scroll.content_size.x - scroll.inner_rect.width()).max(0.0),
            (scroll.content_size.y - scroll.inner_rect.height()).max(0.0),
        ),
    }
}

pub(super) fn is_arrow_key(key: Key) -> bool {
    matches!(
        key,
        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
    )
}

pub(super) fn scroll_offset_for_key(offset: Vec2, max_offset: Vec2, key: Key) -> Option<Vec2> {
    let step = LINE_HEIGHT * 3.0;
    let mut next = offset;
    match key {
        Key::ArrowLeft => next.x -= step,
        Key::ArrowRight => next.x += step,
        Key::ArrowUp => next.y -= step,
        Key::ArrowDown => next.y += step,
        _ => return None,
    }
    Some(Vec2::new(
        next.x.clamp(0.0, max_offset.x.max(0.0)),
        next.y.clamp(0.0, max_offset.y.max(0.0)),
    ))
}

pub(super) fn fit_popup_position(screen: Rect, desired: Pos2, max_size: Vec2) -> Pos2 {
    let margin = 8.0;
    let min_x = screen.left() + margin;
    let min_y = screen.top() + margin;
    let max_x = (screen.right() - max_size.x - margin).max(min_x);
    let max_y = (screen.bottom() - max_size.y - margin).max(min_y);
    Pos2::new(desired.x.clamp(min_x, max_x), desired.y.clamp(min_y, max_y))
}
