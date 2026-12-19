use super::*;

pub(super) fn paint_code_line(
    painter: &egui::Painter,
    line: &str,
    origin: Pos2,
    font: &FontId,
    scroll_col: usize,
    spans: &[HighlightSpan],
    palette: &Palette,
    char_width: f32,
) {
    let chars: Vec<char> = line.chars().collect();
    let mut next = 0;
    for span in spans {
        let start = span.start.min(chars.len()).max(next);
        let end = span.end.min(chars.len());
        if next < start {
            paint_text_span(
                painter,
                line,
                &chars,
                next,
                start,
                palette.text,
                origin,
                font,
                scroll_col,
                char_width,
            );
        }
        if start < end {
            paint_text_span(
                painter,
                line,
                &chars,
                start,
                end,
                highlight_color(span.kind, palette),
                origin,
                font,
                scroll_col,
                char_width,
            );
            next = end;
        }
    }
    if next < chars.len() {
        paint_text_span(
            painter,
            line,
            &chars,
            next,
            chars.len(),
            palette.text,
            origin,
            font,
            scroll_col,
            char_width,
        );
    }
}

pub(super) fn paint_text_span(
    painter: &egui::Painter,
    line: &str,
    chars: &[char],
    start: usize,
    end: usize,
    color: Color32,
    origin: Pos2,
    font: &FontId,
    scroll_col: usize,
    char_width: f32,
) {
    let start_col = visual_column(line, start);
    let end_col = visual_column(line, end);
    if end_col <= scroll_col {
        return;
    }
    let text: String = chars[start..end].iter().collect();
    painter.text(
        Pos2::new(
            origin.x + start_col.saturating_sub(scroll_col) as f32 * char_width,
            origin.y,
        ),
        Align2::LEFT_TOP,
        text,
        font.clone(),
        color,
    );
}

pub(crate) fn highlight_color(kind: HighlightKind, palette: &Palette) -> Color32 {
    match kind {
        HighlightKind::Attribute | HighlightKind::Type => palette.type_color,
        HighlightKind::Boolean | HighlightKind::Constant | HighlightKind::Number => palette.number,
        HighlightKind::Comment => palette.comment,
        HighlightKind::Function | HighlightKind::Operator | HighlightKind::Punctuation => {
            palette.accent
        }
        HighlightKind::Keyword => palette.keyword,
        HighlightKind::String => palette.string,
    }
}

pub(super) fn diagnostic_color(diagnostic: &Diagnostic) -> Color32 {
    match diagnostic.severity {
        1 => Color32::from_rgb(240, 95, 95),
        2 => Color32::from_rgb(255, 150, 60),
        3 => Color32::from_rgb(105, 165, 235),
        4 => Color32::from_rgb(180, 145, 220),
        _ => MUTED,
    }
}

pub(super) fn diagnostic_background_color(diagnostic: &Diagnostic) -> Color32 {
    let color = diagnostic_color(diagnostic);
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28)
}

pub(super) fn diagnostic_for_row(diagnostics: &[Diagnostic], row: usize) -> Option<&Diagnostic> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.line as usize <= row && row <= diagnostic.end_line as usize)
        .min_by_key(|diagnostic| match diagnostic.severity {
            1..=4 => diagnostic.severity,
            _ => u32::MAX,
        })
}

pub(super) fn inline_diagnostic(
    diagnostics: &[Diagnostic],
    segment: WrappedLine,
    line_len: usize,
) -> Option<&Diagnostic> {
    if segment.end_col != line_len {
        return None;
    }
    diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.line as usize == segment.row && !diagnostic.message.trim().is_empty()
        })
        .min_by_key(|diagnostic| match diagnostic.severity {
            1..=4 => diagnostic.severity,
            _ => u32::MAX,
        })
}

pub(super) fn paint_inline_diagnostic(
    painter: &egui::Painter,
    diagnostic: &Diagnostic,
    origin: Pos2,
    right: f32,
    font: &FontId,
) {
    let available = right - origin.x;
    if available <= 0.0 {
        return;
    }
    let message = diagnostic
        .message
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let color = diagnostic_color(diagnostic);
    let layout = |text: String| painter.layout_no_wrap(text, font.clone(), color);
    let full = layout(message.clone());
    if full.size().x <= available {
        painter.galley(origin, full, color);
        return;
    }

    let boundaries: Vec<usize> = message
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(message.len()))
        .collect();
    let mut low = 0;
    let mut high = boundaries.len() - 1;
    while low < high {
        let mid = (low + high + 1) / 2;
        if layout(format!("{}…", &message[..boundaries[mid]])).size().x <= available {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let shortened = layout(format!("{}…", &message[..boundaries[low]]));
    if shortened.size().x <= available {
        painter.galley(origin, shortened, color);
    }
}
