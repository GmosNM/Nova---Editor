use super::*;

pub(super) fn bidi_safe_char(ch: char) -> char {
    match ch {
        '\u{202A}' => '‹',
        '\u{202B}' => '›',
        '\u{202C}' => '×',
        '\u{202D}' => '⟪',
        '\u{202E}' => '⟫',
        '\u{2066}' => '⟨',
        '\u{2067}' => '⟩',
        '\u{2068}' => '⦃',
        '\u{2069}' => '⦄',
        '\u{200E}' => '·',
        '\u{200F}' => '•',
        '\u{061C}' => '∙',
        ch if is_bidi_control(ch) => '�',
        ch => ch,
    }
}

pub(crate) fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

pub(crate) fn line_has_bidi_controls(line: &str) -> bool {
    line.chars().any(is_bidi_control)
}

pub(super) fn rainbow_bracket_color(depth: usize, palette: &Palette) -> Color32 {
    const RAINBOW: [Color32; 6] = [
        Color32::from_rgb(255, 121, 121),
        Color32::from_rgb(255, 202, 112),
        Color32::from_rgb(130, 220, 130),
        Color32::from_rgb(112, 202, 255),
        Color32::from_rgb(180, 150, 255),
        Color32::from_rgb(255, 150, 220),
    ];
    if palette.bg.r() > 160 {
        const LIGHT_RAINBOW: [Color32; 6] = [
            Color32::from_rgb(190, 45, 45),
            Color32::from_rgb(165, 110, 10),
            Color32::from_rgb(35, 125, 55),
            Color32::from_rgb(25, 105, 170),
            Color32::from_rgb(105, 70, 180),
            Color32::from_rgb(165, 55, 135),
        ];
        LIGHT_RAINBOW[depth % LIGHT_RAINBOW.len()]
    } else {
        RAINBOW[depth % RAINBOW.len()]
    }
}

pub(super) fn bracket_color_map(
    lines: &[String],
    first_row: usize,
    last_row: usize,
    palette: &Palette,
) -> HashMap<usize, Vec<Option<Color32>>> {
    let mut result: HashMap<usize, Vec<Option<Color32>>> = HashMap::new();
    let mut stack: Vec<char> = Vec::new();
    for (row, line) in lines.iter().enumerate().take(last_row.saturating_add(1)) {
        let record = row >= first_row;
        let mut colors: Vec<Option<Color32>> = if record {
            vec![None; line.chars().count()]
        } else {
            Vec::new()
        };
        let mut quote: Option<char> = None;
        let mut escaped = false;
        for (col, ch) in line.chars().enumerate() {
            if let Some(active_quote) = quote {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == active_quote {
                    quote = None;
                }
                continue;
            }
            if matches!(ch, '"' | '\'' | '`') {
                quote = Some(ch);
                continue;
            }
            match ch {
                '(' | '[' | '{' => {
                    if record {
                        colors[col] = Some(rainbow_bracket_color(stack.len(), palette));
                    }
                    stack.push(ch);
                }
                ')' | ']' | '}' => {
                    if stack
                        .last()
                        .is_some_and(|open| closing_bracket(*open) == Some(ch))
                    {
                        stack.pop();
                    }
                    if record {
                        colors[col] = Some(rainbow_bracket_color(stack.len(), palette));
                    }
                }
                _ => {}
            }
        }
        if record {
            result.insert(row, colors);
        }
    }
    result
}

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
    render_whitespace: settings::RenderWhitespace,
    whitespace_selection: &[(usize, usize)],
    char_colors: Option<&[Option<Color32>]>,
    line_marker: Option<LineEnding>,
) {
    let source_chars: Vec<char> = line.chars().collect();
    let line_has_bidi = line_has_bidi_controls(line);
    let mut display_chars = Vec::with_capacity(source_chars.len());
    let mut whitespace_flags = Vec::with_capacity(source_chars.len());
    for (col, ch) in source_chars.iter().copied().enumerate() {
        let selected = whitespace_selection
            .iter()
            .any(|(start, end)| col >= *start && col < *end);
        let show_whitespace = match render_whitespace {
            settings::RenderWhitespace::None => false,
            settings::RenderWhitespace::Selection => selected,
            settings::RenderWhitespace::All => true,
        };
        let display = if line_has_bidi && is_bidi_control(ch) {
            whitespace_flags.push(true);
            bidi_safe_char(ch)
        } else if show_whitespace && ch == ' ' {
            whitespace_flags.push(true);
            '·'
        } else if show_whitespace && ch == '\t' {
            whitespace_flags.push(true);
            '→'
        } else {
            whitespace_flags.push(false);
            ch
        };
        display_chars.push(display);
    }
    let chars = display_chars;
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
    if let Some(overrides) = char_colors {
        for (index, color) in overrides.iter().enumerate().take(colors.len()) {
            if let Some(color) = color {
                colors[index] = *color;
            }
        }
    }
    for (index, whitespace) in whitespace_flags.iter().enumerate() {
        if *whitespace {
            colors[index] = palette.muted;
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
    if let Some(ending) = line_marker {
        let marker = match ending {
            LineEnding::Lf => "↵",
            LineEnding::CrLf => "␍␊",
            LineEnding::Cr => "␍",
        };
        let visual = visual_column(line, chars.len());
        let x = origin.x + (visual as f32 - scroll_col as f32 + shift as f32) * char_width;
        painter.text(
            Pos2::new(x + char_width * 0.25, origin.y),
            Align2::LEFT_TOP,
            marker,
            font.clone(),
            palette.muted,
        );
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

pub(super) fn diagnostic_color_for(diagnostic: &Diagnostic, palette: &Palette) -> Color32 {
    match diagnostic.severity {
        1 => palette.error,
        2 => palette.warning,
        _ => diagnostic_color(diagnostic),
    }
}

pub(super) fn diagnostic_background_color(diagnostic: &Diagnostic, palette: &Palette) -> Color32 {
    let color = diagnostic_color_for(diagnostic, palette);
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
    palette: &Palette,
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
    let color = diagnostic_color_for(diagnostic, palette);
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
