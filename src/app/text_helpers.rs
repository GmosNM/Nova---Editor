use super::*;

pub(super) fn visual_column(line: &str, char_col: usize) -> usize {
    let byte_col = line
        .char_indices()
        .nth(char_col)
        .map(|(byte, _)| byte)
        .unwrap_or(line.len());
    UnicodeSegmentation::grapheme_indices(line, true)
        .take_while(|(byte, _)| *byte < byte_col)
        .map(|(_, grapheme)| grapheme_width(grapheme))
        .sum()
}

pub(super) fn char_index_at_visual_col(line: &str, target: usize) -> usize {
    let mut width = 0;
    let mut char_index = 0;
    for grapheme in UnicodeSegmentation::graphemes(line, true) {
        let next = width + grapheme_width(grapheme);
        if target < next {
            return char_index;
        }
        width = next;
        char_index += grapheme.chars().count();
    }
    line.chars().count()
}

pub(super) fn grapheme_width(grapheme: &str) -> usize {
    if grapheme == "\t" {
        1
    } else {
        UnicodeWidthStr::width(grapheme)
    }
}

pub(super) fn previous_grapheme_col(line: &str, char_col: usize) -> usize {
    let byte_col = line
        .char_indices()
        .nth(char_col)
        .map(|(byte, _)| byte)
        .unwrap_or(line.len());
    UnicodeSegmentation::grapheme_indices(&line[..byte_col], true)
        .last()
        .map(|(byte, _)| line[..byte].chars().count())
        .unwrap_or(char_col)
}

pub(super) fn next_grapheme_col(line: &str, char_col: usize) -> usize {
    let byte_col = line
        .char_indices()
        .nth(char_col)
        .map(|(byte, _)| byte)
        .unwrap_or(line.len());
    line[byte_col..]
        .graphemes(true)
        .next()
        .map(|grapheme| char_col + grapheme.chars().count())
        .unwrap_or(char_col)
}

pub(super) fn last_grapheme_col(line: &str) -> usize {
    line.grapheme_indices(true)
        .last()
        .map(|(byte, _)| line[..byte].chars().count())
        .unwrap_or(0)
}

pub(super) fn grapheme_boundary_at_or_before(line: &str, char_col: usize) -> usize {
    let mut boundary = 0;
    for grapheme in line.graphemes(true) {
        let next_boundary = boundary + grapheme.chars().count();
        if char_col < next_boundary {
            return boundary;
        }
        boundary = next_boundary;
    }
    boundary
}

pub(super) fn apply_text_edits(
    source: &str,
    edits: &[(lsp::TextEditRange, String)],
) -> Result<String, String> {
    fn offset(source: &str, position: lsp::Position) -> Option<usize> {
        let mut start = 0;
        for (row, line) in source.split('\n').enumerate() {
            if row == position.line as usize {
                let mut units = 0u32;
                for (byte, ch) in line.char_indices() {
                    if units == position.character {
                        return Some(start + byte);
                    }
                    units += ch.len_utf16() as u32;
                    if units > position.character {
                        return None;
                    }
                }
                return (units == position.character).then_some(start + line.len());
            }
            start += line.len() + 1;
        }
        None
    }

    let mut ranges = Vec::with_capacity(edits.len());
    for (range, text) in edits {
        let start = offset(source, range.start).ok_or("Invalid edit start position")?;
        let end = offset(source, range.end).ok_or("Invalid edit end position")?;
        if start > end {
            return Err("Reversed edit range".to_owned());
        }
        ranges.push((start, end, text.replace("\r\n", "\n")));
    }
    ranges.sort_by_key(|(start, end, _)| (*start, *end));
    if ranges
        .windows(2)
        .any(|pair| pair[0].1 > pair[1].0 || pair[0].0 == pair[1].0)
    {
        return Err("Overlapping edit ranges".to_owned());
    }
    let mut result = source.to_owned();
    for (start, end, text) in ranges.into_iter().rev() {
        result.replace_range(start..end, &text);
    }
    Ok(result)
}

pub(super) fn utf16_column_to_char_index(line: &str, target: u32) -> usize {
    let mut offset = 0;
    for (index, ch) in line.chars().enumerate() {
        if offset >= target {
            return index;
        }
        offset += ch.len_utf16() as u32;
        if offset > target {
            return index + 1;
        }
    }
    line.chars().count()
}

pub(super) fn matching_bracket_pair(
    lines: &[String],
    cursor: CursorPosition,
) -> Option<(CursorPosition, CursorPosition)> {
    let current = lines.get(cursor.row)?.chars().nth(cursor.col);
    let candidate = current
        .filter(|ch| matches!(ch, '(' | ')' | '[' | ']' | '{' | '}'))
        .map(|ch| (cursor, ch))
        .or_else(|| {
            let col = previous_grapheme_col(&lines[cursor.row], cursor.col);
            lines[cursor.row]
                .chars()
                .nth(col)
                .filter(|ch| matches!(ch, '(' | ')' | '[' | ']' | '{' | '}'))
                .map(|ch| {
                    (
                        CursorPosition {
                            row: cursor.row,
                            col,
                        },
                        ch,
                    )
                })
        })?;

    let is_opening = matches!(candidate.1, '(' | '[' | '{');
    let mut stack = vec![candidate.1];
    if is_opening {
        for (row, line) in lines.iter().enumerate().skip(candidate.0.row) {
            for (col, ch) in line.chars().enumerate().skip(if row == candidate.0.row {
                candidate.0.col + 1
            } else {
                0
            }) {
                if matches!(ch, '(' | '[' | '{') {
                    stack.push(ch);
                } else if matches!(ch, ')' | ']' | '}')
                    && stack
                        .last()
                        .is_some_and(|open| closing_bracket(*open) == Some(ch))
                {
                    stack.pop();
                    if stack.is_empty() {
                        return Some((candidate.0, CursorPosition { row, col }));
                    }
                }
            }
        }
    } else {
        for (row, line) in lines.iter().enumerate().take(candidate.0.row + 1).rev() {
            let end = if row == candidate.0.row {
                candidate.0.col
            } else {
                line.chars().count()
            };
            let end_byte = line
                .char_indices()
                .nth(end)
                .map_or(line.len(), |(byte, _)| byte);
            for (index, ch) in line[..end_byte].chars().rev().enumerate() {
                let col = end - index - 1;
                if matches!(ch, ')' | ']' | '}') {
                    stack.push(ch);
                } else if matches!(ch, '(' | '[' | '{')
                    && stack
                        .last()
                        .is_some_and(|close| closing_bracket(ch) == Some(*close))
                {
                    stack.pop();
                    if stack.is_empty() {
                        return Some((CursorPosition { row, col }, candidate.0));
                    }
                }
            }
        }
    }
    None
}

pub(super) fn closing_bracket(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

pub(super) fn dedent_width(line: &str, indent_size: usize) -> usize {
    if line.starts_with('\t') {
        1
    } else {
        line.bytes()
            .take_while(|byte| *byte == b' ')
            .count()
            .min(indent_size)
    }
}

pub(super) fn lsp_completion_range(
    edit: Option<lsp::TextEditRange>,
    lines: &[String],
    cursor: CursorPosition,
) -> (CursorPosition, CursorPosition) {
    let Some(last_row) = lines.len().checked_sub(1) else {
        return (
            CursorPosition { row: 0, col: 0 },
            CursorPosition { row: 0, col: 0 },
        );
    };
    if let Some(edit) = edit {
        let start_row = (edit.start.line as usize).min(last_row);
        let end_row = (edit.end.line as usize).min(last_row);
        let start = CursorPosition {
            row: start_row,
            col: utf16_column_to_char_index(&lines[start_row], edit.start.character),
        };
        let end = CursorPosition {
            row: end_row,
            col: utf16_column_to_char_index(&lines[end_row], edit.end.character),
        };
        if start <= end {
            return (start, end);
        }
    }

    let row = cursor.row.min(last_row);
    let col = cursor.col.min(lines[row].chars().count());
    let chars: Vec<char> = lines[row].chars().collect();
    let mut start = col;
    while start > 0 && is_word_char(chars[start - 1]) {
        start -= 1;
    }
    (
        CursorPosition { row, col: start },
        CursorPosition { row, col },
    )
}
