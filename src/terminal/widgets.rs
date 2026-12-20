use super::*;

pub(super) fn terminal_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

pub(super) fn terminal_mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let t = amount.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(from.r(), to.r()),
        mix(from.g(), to.g()),
        mix(from.b(), to.b()),
        mix(from.a(), to.a()),
    )
}

#[derive(Clone, Copy)]
pub(super) enum TerminalGlyph {
    Plus,
    Close,
    Split,
    Find,
    Restart,
    Clear,
    Copy,
    Folder,
    ArrowUp,
    ArrowDown,
    Terminal,
}

pub(super) fn paint_terminal_glyph(
    painter: &egui::Painter,
    glyph: TerminalGlyph,
    center: Pos2,
    color: Color32,
    scale: f32,
) {
    let stroke = Stroke::new(1.35, color);
    let p = |x: f32, y: f32| Pos2::new(center.x + x * scale, center.y + y * scale);
    match glyph {
        TerminalGlyph::Plus => {
            painter.line_segment([p(-4.8, 0.0), p(4.8, 0.0)], stroke);
            painter.line_segment([p(0.0, -4.8), p(0.0, 4.8)], stroke);
        }
        TerminalGlyph::Close => {
            painter.line_segment([p(-3.8, -3.8), p(3.8, 3.8)], stroke);
            painter.line_segment([p(3.8, -3.8), p(-3.8, 3.8)], stroke);
        }
        TerminalGlyph::Split => {
            let left = Rect::from_min_size(p(-6.6, -4.6), egui::Vec2::new(5.4 * scale, 9.2 * scale));
            let right = Rect::from_min_size(p(1.2, -4.6), egui::Vec2::new(5.4 * scale, 9.2 * scale));
            painter.rect_stroke(left, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(right, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
        }
        TerminalGlyph::Find => {
            let circle = p(-1.2, -1.2);
            painter.circle_stroke(circle, 4.0 * scale, stroke);
            painter.line_segment([p(1.8, 1.8), p(5.4, 5.4)], Stroke::new(1.5, color));
        }
        TerminalGlyph::Restart => {
            let radius = 4.8 * scale;
            let start = -0.8_f32;
            let end = 4.2_f32;
            let mut points = Vec::new();
            for index in 0..=20 {
                let angle = start + (end - start) * index as f32 / 20.0;
                points.push(Pos2::new(
                    center.x + angle.cos() * radius,
                    center.y + angle.sin() * radius,
                ));
            }
            painter.add(egui::Shape::line(points, stroke));
            let tip = Pos2::new(center.x + end.cos() * radius, center.y + end.sin() * radius);
            let tangent = egui::Vec2::new(-end.sin(), end.cos());
            let normal = egui::Vec2::new(end.cos(), end.sin());
            let back = tip - tangent * (3.2 * scale);
            painter.line_segment([tip, back + normal * (2.2 * scale)], stroke);
            painter.line_segment([tip, back - normal * (2.2 * scale)], stroke);
        }
        TerminalGlyph::Clear => {
            painter.line_segment([p(-6.0, -3.4), p(6.0, -3.4)], stroke);
            painter.line_segment([p(-2.2, -3.4), p(-1.3, -5.6)], stroke);
            painter.line_segment([p(2.2, -3.4), p(1.3, -5.6)], stroke);
            painter.line_segment([p(-1.3, -5.6), p(1.3, -5.6)], stroke);
            let body = Rect::from_min_max(p(-4.4, -2.6), p(4.4, 5.6));
            painter.rect_stroke(body, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            painter.line_segment([p(-1.5, -0.4), p(-1.5, 3.6)], Stroke::new(1.0, color));
            painter.line_segment([p(1.5, -0.4), p(1.5, 3.6)], Stroke::new(1.0, color));
        }
        TerminalGlyph::Copy => {
            let back = Rect::from_min_size(p(-6.0, -5.6), egui::Vec2::new(8.4 * scale, 10.0 * scale));
            let front = Rect::from_min_size(p(-1.8, -2.0), egui::Vec2::new(8.4 * scale, 10.0 * scale));
            painter.rect_stroke(back, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(front, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
        }
        TerminalGlyph::Folder => {
            let body = Rect::from_center_size(p(0.0, 1.1), egui::Vec2::new(13.0 * scale, 8.2 * scale));
            painter.rect_stroke(body, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![p(-6.5, -3.2), p(-2.0, -3.2), p(-0.6, -1.8), p(6.5, -1.8)],
                stroke,
            ));
        }
        TerminalGlyph::ArrowUp => {
            let stroke = Stroke::new(1.5, color);
            painter.add(egui::Shape::line(
                vec![p(-3.8, 1.3), p(0.0, -2.6), p(3.8, 1.3)],
                stroke,
            ));
        }
        TerminalGlyph::ArrowDown => {
            let stroke = Stroke::new(1.5, color);
            painter.add(egui::Shape::line(
                vec![p(-3.8, -1.3), p(0.0, 2.6), p(3.8, -1.3)],
                stroke,
            ));
        }
        TerminalGlyph::Terminal => {
            let stroke = Stroke::new(1.6, color);
            painter.add(egui::Shape::line(
                vec![p(-4.6, -2.8), p(-1.4, 0.0), p(-4.6, 2.8)],
                stroke,
            ));
            painter.line_segment([p(0.2, 3.2), p(4.8, 3.2)], Stroke::new(1.6, color));
        }
    }
}

pub(super) fn terminal_icon_button(
    ui: &mut egui::Ui,
    glyph: TerminalGlyph,
    label: &str,
    size: f32,
    danger_hover: bool,
    palette: &Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
    });
    let hovered = response.hovered();
    let danger = Color32::from_rgb(248, 113, 113);
    let bg = if response.is_pointer_button_down_on() {
        terminal_alpha(palette.accent, 42)
    } else if hovered {
        if danger_hover {
            terminal_alpha(danger, 30)
        } else {
            palette.surface
        }
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(7), bg);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(7),
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if danger_hover && hovered {
        danger
    } else if hovered {
        palette.text
    } else {
        terminal_mix(palette.muted, palette.text, 0.35)
    };
    paint_terminal_glyph(ui.painter(), glyph, rect.center(), color, size / 26.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn terminal_labeled_button(
    ui: &mut egui::Ui,
    label: &str,
    glyph: TerminalGlyph,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(11.5);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let width = 8.0 + 14.0 + 5.0 + measured.size().x + 9.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 26.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            ui.is_enabled(),
            active,
            label,
        )
    });
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let bg = if active {
        terminal_alpha(palette.accent, 30)
    } else if pressed || hovered {
        palette.surface
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(7), bg);
    }
    if active {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            egui::CornerRadius::same(7),
            Stroke::new(1.0, terminal_alpha(palette.accent, 90)),
            egui::StrokeKind::Inside,
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(7),
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        terminal_mix(palette.muted, palette.text, 0.42)
    };
    paint_terminal_glyph(
        ui.painter(),
        glyph,
        Pos2::new(rect.left() + 8.0 + 7.0, rect.center().y),
        color,
        0.9,
    );
    let galley = if color == Color32::WHITE {
        measured
    } else {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font, color)
    };
    ui.painter().galley(
        Pos2::new(
            rect.left() + 8.0 + 14.0 + 5.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn terminal_search_toggle(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(10.5);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let width = (measured.size().x + 16.0).max(26.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 24.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            ui.is_enabled(),
            active,
            label,
        )
    });
    let hovered = response.hovered();
    let bg = if active {
        terminal_alpha(palette.accent, 34)
    } else if hovered {
        terminal_alpha(palette.bg, 180)
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), bg);
    }
    if active {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            egui::CornerRadius::same(6),
            Stroke::new(1.0, terminal_alpha(palette.accent, 90)),
            egui::StrokeKind::Inside,
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        palette.muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, color);
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn terminal_status_chip(
    ui: &mut egui::Ui,
    label: &str,
    running: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(10.5);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let width = 20.0 + measured.size().x + 9.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 22.0), egui::Sense::hover());
    let bg = if running {
        terminal_alpha(palette.insert, 24)
    } else {
        terminal_alpha(palette.surface, 220)
    };
    let border = if running {
        terminal_alpha(palette.insert, 90)
    } else {
        terminal_alpha(palette.border, 170)
    };
    ui.painter().rect_filled(rect, egui::CornerRadius::same(11), bg);
    ui.painter().rect_stroke(
        rect.shrink(0.5),
        egui::CornerRadius::same(11),
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let dot = Pos2::new(rect.left() + 11.5, rect.center().y);
    let color = if running {
        palette.insert
    } else {
        palette.muted
    };
    if running {
        ui.painter()
            .circle_filled(dot, 4.6, terminal_alpha(palette.insert, 38));
        ui.painter().circle_filled(dot, 2.6, palette.insert);
    } else {
        ui.painter()
            .circle_stroke(dot, 2.6, Stroke::new(1.2, palette.muted));
    }
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    ui.painter().galley(
        Pos2::new(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response
}

pub(super) fn terminal_text_width(painter: &egui::Painter, text: &str, font: &egui::FontId) -> f32 {
    painter
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x
}

pub(super) fn terminal_truncate_end(
    painter: &egui::Painter,
    text: &str,
    font: &egui::FontId,
    max_width: f32,
) -> String {
    if terminal_text_width(painter, text, font) <= max_width {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let candidate = format!("{out}{ch}…");
        if terminal_text_width(painter, &candidate, font) > max_width {
            break;
        }
        out.push(ch);
    }
    format!("{out}…")
}

pub(super) fn terminal_truncate_start(
    painter: &egui::Painter,
    text: &str,
    font: &egui::FontId,
    max_width: f32,
) -> String {
    if terminal_text_width(painter, text, font) <= max_width {
        return text.to_owned();
    }
    let mut tail: Vec<char> = Vec::new();
    for ch in text.chars().rev() {
        let mut candidate = String::from("…");
        candidate.push(ch);
        candidate.extend(tail.iter().rev());
        if terminal_text_width(painter, &candidate, font) > max_width {
            break;
        }
        tail.push(ch);
    }
    let mut out = String::from("…");
    out.extend(tail.iter().rev());
    out
}

pub(super) fn terminal_path_chip(
    ui: &mut egui::Ui,
    path: &str,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(11.0);
    let available = ui.available_width();
    let max_text = (available - 38.0).clamp(0.0, 300.0);
    let display = terminal_truncate_start(ui.painter(), path, &font, max_text);
    let measured = ui
        .painter()
        .layout_no_wrap(display, font.clone(), palette.muted);
    let width = 8.0 + 13.0 + 5.0 + measured.size().x + 8.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 22.0), egui::Sense::hover());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(6), palette.surface);
    }
    paint_terminal_glyph(
        ui.painter(),
        TerminalGlyph::Folder,
        Pos2::new(rect.left() + 8.0 + 6.5, rect.center().y),
        palette.muted,
        0.82,
    );
    ui.painter().galley(
        Pos2::new(
            rect.left() + 8.0 + 13.0 + 5.0,
            rect.center().y - measured.size().y / 2.0,
        ),
        measured,
        palette.muted,
    );
    response
}
