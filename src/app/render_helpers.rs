use super::*;

pub(super) fn paint_code_line(
    painter: &egui::Painter,
    line: &str,
    origin: Pos2,
    font: &FontId,
    scroll_col: usize,
    spans: &[HighlightSpan],
    hints: &[(usize, String)],
    palette: &Palette,
    char_width: f32,
) {
    let chars: Vec<char> = line.chars().collect();
    let mut colors = vec![palette.text; chars.len()];
    for span in spans {
        let start = span.start.min(chars.len());
        let end = span.end.min(chars.len());
        if start < end {
            let color = highlight_color(span.kind, palette);
            for item in &mut colors[start..end] {
                *item = color;
            }
        }
    }

    let mut shift = 0usize;
    let mut hint_index = 0usize;
    let mut position = 0usize;
    while position <= chars.len() {
        while hint_index < hints.len() {
            let col = hints[hint_index].0.min(chars.len());
            if col < position {
                hint_index += 1;
                continue;
            }
            if col != position {
                break;
            }
            let text = &hints[hint_index].1;
            let visual = visual_column(line, position);
            painter.text(
                Pos2::new(
                    origin.x + (visual as f32 - scroll_col as f32 + shift as f32) * char_width,
                    origin.y,
                ),
                Align2::LEFT_TOP,
                text,
                font.clone(),
                palette.muted,
            );
            shift += text.chars().count();
            hint_index += 1;
        }
        if position >= chars.len() {
            break;
        }
        let next_hint = hints
            .get(hint_index)
            .map(|(col, _)| (*col).min(chars.len()))
            .unwrap_or(chars.len());
        let stop = next_hint.max(position + 1).min(chars.len());
        let mut run = position;
        while run < stop {
            let mut end = run + 1;
            while end < stop && colors[end] == colors[run] {
                end += 1;
            }
            let start_visual = visual_column(line, run);
            let end_visual = visual_column(line, end);
            if end_visual + shift > scroll_col {
                let text: String = chars[run..end].iter().collect();
                painter.text(
                    Pos2::new(
                        origin.x
                            + (start_visual as f32 - scroll_col as f32 + shift as f32) * char_width,
                        origin.y,
                    ),
                    Align2::LEFT_TOP,
                    text,
                    font.clone(),
                    colors[run],
                );
            }
            run = end;
        }
        position = stop;
    }
}

pub(super) fn row_inlay_hints(
    hints: &[lsp::InlayHint],
    lines: &[String],
    row: usize,
) -> Vec<(usize, String)> {
    let mut result: Vec<(usize, String)> = hints
        .iter()
        .filter(|hint| hint.line as usize == row)
        .map(|hint| {
            let col = lines
                .get(row)
                .map(|line| utf16_column_to_char_index(line, hint.character))
                .unwrap_or(hint.character as usize);
            let mut text = String::new();
            if hint.padding_left {
                text.push(' ');
            }
            text.push_str(&hint.label);
            if hint.padding_right {
                text.push(' ');
            }
            (col, text)
        })
        .collect();
    result.sort_by_key(|(col, _)| *col);
    result
}

pub(super) fn inlay_shift_before(hints: &[(usize, String)], col: usize) -> usize {
    hints
        .iter()
        .filter(|(hint_col, _)| *hint_col < col)
        .map(|(_, text)| text.chars().count())
        .sum()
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
