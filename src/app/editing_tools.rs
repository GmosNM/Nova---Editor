use super::editing::{CursorEdit, apply_cursor_edits, splice_text_at};
use super::snippets::{SnippetContext, SnippetStop, SnippetTemplate, expand_snippet};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SelectionSnapshot {
    pub selection_anchor: Option<CursorPosition>,
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub(super) struct ActiveSnippet {
    pub stops: Vec<SnippetStop>,
    pub current: usize,
    last_text: String,
    doc_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommentSyntax {
    pub language: String,
    pub line: Option<String>,
    pub block: Option<(String, String)>,
}

impl CommentSyntax {
    fn from_static(
        language: &'static str,
        line: Option<&'static str>,
        block: Option<(&'static str, &'static str)>,
    ) -> Self {
        Self {
            language: language.to_owned(),
            line: line.map(str::to_owned),
            block: block.map(|(start, end)| (start.to_owned(), end.to_owned())),
        }
    }
}

pub(crate) fn comment_syntax_for_contribution(
    language: &crate::extensions::manifest::LanguageContribution,
) -> CommentSyntax {
    CommentSyntax {
        language: if language.label.trim().is_empty() {
            language.id.clone()
        } else {
            language.label.clone()
        },
        line: language
            .line_comment
            .clone()
            .filter(|marker| !marker.trim().is_empty()),
        block: language.block_comment.as_ref().and_then(|block| {
            (!block.start.is_empty() && !block.end.is_empty())
                .then(|| (block.start.clone(), block.end.clone()))
        }),
    }
}

pub(crate) fn comment_syntax_for_path(path: Option<&Path>) -> CommentSyntax {
    let extension = path
        .and_then(|path| path.extension())
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    if let Some(profile) = extension
        .as_deref()
        .and_then(crate::language::profile_for_language)
    {
        return CommentSyntax::from_static(
            if profile.id == "html" {
                "Markup"
            } else {
                profile.label
            },
            profile.line_comment,
            profile.block_comment,
        );
    }
    match extension.as_deref() {
        Some("xml" | "svg") => CommentSyntax::from_static("Markup", None, Some(("<!--", "-->"))),
        Some("pyi") => CommentSyntax::from_static("Python", Some("#"), None),
        Some("lua") => CommentSyntax::from_static("Lua", Some("--"), Some(("--[[", "]]"))),
        Some("hs" | "lhs") => {
            CommentSyntax::from_static("Haskell", Some("--"), Some(("{-", "-}")))
        }
        Some("tex") => CommentSyntax::from_static("TeX", Some("%"), None),
        Some("ini" | "cfg") => CommentSyntax::from_static("INI", Some(";"), None),
        Some("kt" | "kts" | "swift" | "php" | "scala" | "dart" | "zig") => {
            CommentSyntax::from_static("C-style", Some("//"), Some(("/*", "*/")))
        }
        _ => CommentSyntax::from_static("Default", Some("//"), Some(("/*", "*/"))),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaseTransform {
    Upper,
    Lower,
    Title,
    Snake,
    Constant,
    Kebab,
    Camel,
    Pascal,
    Toggle,
}

impl CaseTransform {
    pub(crate) const ALL: &'static [(&'static str, CaseTransform)] = &[
        ("Transform to UPPERCASE", CaseTransform::Upper),
        ("Transform to lowercase", CaseTransform::Lower),
        ("Transform to Title Case", CaseTransform::Title),
        ("Transform to snake_case", CaseTransform::Snake),
        ("Transform to CONSTANT_CASE", CaseTransform::Constant),
        ("Transform to kebab-case", CaseTransform::Kebab),
        ("Transform to camelCase", CaseTransform::Camel),
        ("Transform to PascalCase", CaseTransform::Pascal),
        ("Transform to Toggle Case", CaseTransform::Toggle),
    ];
}

fn is_identifier_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn offset_of_position(lines: &[String], position: CursorPosition) -> usize {
    let row = position.row.min(lines.len().saturating_sub(1));
    let mut offset = 0usize;
    for line in &lines[..row] {
        offset += line.chars().count() + 1;
    }
    offset + position.col.min(lines[row].chars().count())
}

fn position_of_offset(lines: &[String], offset: usize) -> CursorPosition {
    let mut remaining = offset;
    for (row, line) in lines.iter().enumerate() {
        let len = line.chars().count();
        if remaining <= len || row + 1 == lines.len() {
            return CursorPosition {
                row,
                col: remaining.min(len),
            };
        }
        remaining -= len + 1;
    }
    CursorPosition { row: 0, col: 0 }
}

fn offset_of_position_in_text(text: &str, position: CursorPosition) -> usize {
    let mut row = 0usize;
    let mut col = 0usize;
    let mut offset = 0usize;
    for ch in text.chars() {
        if row == position.row && col == position.col {
            return offset;
        }
        if ch == '\n' {
            row += 1;
            col = 0;
        } else {
            col += 1;
        }
        offset += 1;
    }
    offset
}

fn position_of_offset_in_text(text: &str, target: usize) -> CursorPosition {
    let mut row = 0usize;
    let mut col = 0usize;
    for (index, ch) in text.chars().enumerate() {
        if index == target {
            break;
        }
        if ch == '\n' {
            row += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    CursorPosition { row, col }
}

fn text_between(lines: &[String], start: CursorPosition, end: CursorPosition) -> String {
    if start >= end {
        return String::new();
    }
    let joined = lines.join("\n");
    let start_offset = offset_of_position(lines, start);
    let end_offset = offset_of_position(lines, end);
    joined
        .chars()
        .skip(start_offset)
        .take(end_offset.saturating_sub(start_offset))
        .collect()
}

fn position_after_text(start: CursorPosition, text: &str) -> CursorPosition {
    let mut row = start.row;
    let mut col = start.col;
    for ch in text.chars() {
        if ch == '\n' {
            row += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    CursorPosition { row, col }
}

pub(crate) fn surround_pair_from_input(input: &str) -> Option<(String, String)> {
    let trimmed = input.trim();
    let mut chars = trimmed.chars().filter(|ch| !ch.is_whitespace());
    let open = chars.next()?;
    let close = chars.next().unwrap_or(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        '"' => '"',
        '\'' => '\'',
        '`' => '`',
        other => other,
    });
    Some((open.to_string(), close.to_string()))
}

pub(crate) fn enclosing_scope(
    lines: &[String],
    cursor: CursorPosition,
) -> Option<(CursorPosition, CursorPosition)> {
    let mut stack: Vec<(char, CursorPosition)> = Vec::new();
    let mut quote: Option<char> = None;
    for (row, line) in lines.iter().enumerate() {
        let mut escaped = false;
        for (col, ch) in line.chars().enumerate() {
            if row == cursor.row && col >= cursor.col {
                break;
            }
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
                '(' | '[' | '{' => stack.push((ch, CursorPosition { row, col })),
                ')' | ']' | '}' => {
                    if stack
                        .last()
                        .is_some_and(|(open, _)| closing_bracket(*open) == Some(ch))
                    {
                        stack.pop();
                    }
                }
                _ => {}
            }
        }
        if row == cursor.row {
            break;
        }
        quote = None;
    }
    let (open_ch, open_pos) = stack.last().copied()?;
    let close_ch = closing_bracket(open_ch)?;
    let mut depth = 1usize;
    let mut quote: Option<char> = None;
    let mut started = false;
    for (row, line) in lines.iter().enumerate().skip(open_pos.row) {
        let mut escaped = false;
        for (col, ch) in line.chars().enumerate() {
            if row == open_pos.row && col <= open_pos.col {
                continue;
            }
            if !started {
                started = true;
            }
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
            if ch == open_ch {
                depth += 1;
            } else if ch == close_ch {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some((open_pos, CursorPosition { row, col }));
                }
            }
        }
        quote = None;
    }
    None
}

fn word_bounds_in_line(line: &str, col: usize, extra: &[char]) -> Option<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let is_word = |ch: char| is_identifier_char(ch) || extra.contains(&ch);
    let col = col.min(chars.len());
    let mut start = col;
    let mut end = col;
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    while end < chars.len() && is_word(chars[end]) {
        end += 1;
    }
    if start == end && col < chars.len() && is_word(chars[col]) {
        end = col + 1;
    }
    if start == end {
        // Also handle cursor placed on the character itself at the end of a word.
        if col > 0 && is_word(chars[col - 1]) {
            let mut left = col;
            while left > 0 && is_word(chars[left - 1]) {
                left -= 1;
            }
            let mut right = col;
            while right < chars.len() && is_word(chars[right]) {
                right += 1;
            }
            return Some((left, right));
        }
        return None;
    }
    // Favor the word immediately to the left when the cursor sits between two words.
    if start == col && col > 0 && is_word(chars[col - 1]) {
        let mut left = col;
        while left > 0 && is_word(chars[left - 1]) {
            left -= 1;
        }
        return Some((left, col));
    }
    Some((start, end))
}

fn candidate_ranges(lines: &[String]) -> Vec<(CursorPosition, CursorPosition)> {
    let text = lines.join("\n");
    let chars: Vec<char> = text.chars().collect();
    let mut candidates = Vec::new();
    let mut line_offsets = Vec::with_capacity(lines.len());
    let mut offset = 0usize;
    for line in lines {
        line_offsets.push(offset);
        offset += line.chars().count() + 1;
    }

    // Identifier words.
    let mut index = 0usize;
    while index < chars.len() {
        if is_identifier_char(chars[index]) && !chars[index].is_whitespace() {
            let start = index;
            while index < chars.len() && is_identifier_char(chars[index]) {
                index += 1;
            }
            candidates.push((
                position_of_offset(lines, start),
                position_of_offset(lines, index),
            ));
        } else {
            index += 1;
        }
    }

    // Balanced brackets.
    let mut stack: Vec<(char, usize)> = Vec::new();
    for (position, &ch) in chars.iter().enumerate() {
        match ch {
            '(' | '[' | '{' => stack.push((ch, position)),
            ')' | ']' | '}' => {
                let expected = match ch {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if let Some(index) = stack.iter().rposition(|(open, _)| *open == expected) {
                    let (_, open_position) = stack.remove(index);
                    candidates.push((
                        position_of_offset(lines, open_position + 1),
                        position_of_offset(lines, position),
                    ));
                    candidates.push((
                        position_of_offset(lines, open_position),
                        position_of_offset(lines, position + 1),
                    ));
                }
            }
            _ => {}
        }
    }

    // Quoted strings on each line, both contents and full literal.
    for (row, line) in lines.iter().enumerate() {
        let line_chars: Vec<char> = line.chars().collect();
        for quote in ['"', '\'', '`'] {
            let mut open: Option<usize> = None;
            let mut escaped = false;
            for (col, &ch) in line_chars.iter().enumerate() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' && quote != '`' {
                    escaped = true;
                    continue;
                }
                if ch == quote {
                    if let Some(start_col) = open.take() {
                        let start = CursorPosition {
                            row,
                            col: start_col + 1,
                        };
                        let end = CursorPosition { row, col };
                        candidates.push((start, end));
                        candidates.push((
                            CursorPosition {
                                row,
                                col: start_col,
                            },
                            CursorPosition { row, col: col + 1 },
                        ));
                    } else {
                        open = Some(col);
                    }
                }
            }
        }
        let _ = line_offsets[row];
    }

    // Lines and whole document.
    for (row, line) in lines.iter().enumerate() {
        candidates.push((
            CursorPosition { row, col: 0 },
            CursorPosition {
                row,
                col: line.chars().count(),
            },
        ));
    }
    if lines.len() > 1 {
        candidates.push((
            CursorPosition { row: 0, col: 0 },
            CursorPosition {
                row: lines.len() - 1,
                col: lines[lines.len() - 1].chars().count(),
            },
        ));
    }
    candidates
}

fn contains_range(
    outer: (CursorPosition, CursorPosition),
    inner: (CursorPosition, CursorPosition),
    strict: bool,
) -> bool {
    if outer.0 > inner.0 || inner.1 > outer.1 {
        return false;
    }
    if strict {
        outer.0 < inner.0 || inner.1 < outer.1
    } else {
        true
    }
}

fn range_size(lines: &[String], range: (CursorPosition, CursorPosition)) -> usize {
    offset_of_position(lines, range.1).saturating_sub(offset_of_position(lines, range.0))
}

impl EditorApp {
    pub(super) fn all_selection_ranges(&self) -> Vec<(CursorPosition, CursorPosition)> {
        let mut ranges = Vec::new();
        if let Some(range) = self.selection_range() {
            ranges.push(range);
        }
        for &(start, end) in &self.extra_selections {
            let range = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            if range.0 != range.1 {
                ranges.push(range);
            }
        }
        ranges.sort();
        ranges.dedup();
        ranges
    }

    pub(super) fn word_range_at_cursor(&self) -> Option<(CursorPosition, CursorPosition)> {
        let col = self.col;
        let extra = language::profile_for_path(self.file.as_deref()).extra_word_chars;
        word_bounds_in_line(&self.lines[self.row], col, extra).map(|(start, end)| {
            (
                CursorPosition {
                    row: self.row,
                    col: start,
                },
                CursorPosition {
                    row: self.row,
                    col: end,
                },
            )
        })
    }

    pub(super) fn select_word_at_cursor(&mut self) -> bool {
        if let Some((start, end)) = self.word_range_at_cursor() {
            self.selection_anchor = Some(start);
            self.row = end.row;
            self.col = end.col;
            self.extra_selections.clear();
            self.box_selection = None;
            self.extra_cursors.clear();
            true
        } else {
            false
        }
    }

    pub(super) fn expand_selection(&mut self) {
        let current = self.selection_range().map(|(start, end)| (start, end));
        let mut candidates = candidate_ranges(&self.lines);
        candidates.retain(|candidate| candidate.0 < candidate.1);
        let next = if let Some(current) = current {
            candidates
                .into_iter()
                .filter(|candidate| contains_range(*candidate, current, true))
                .min_by_key(|candidate| range_size(&self.lines, *candidate))
        } else {
            let cursor = self.cursor_position();
            candidates
                .into_iter()
                .filter(|candidate| contains_range(*candidate, (cursor, cursor), true))
                .min_by_key(|candidate| range_size(&self.lines, *candidate))
        };
        let Some(next) = next else {
            self.status = "Selection cannot expand further".to_owned();
            return;
        };
        self.selection_history.push(SelectionSnapshot {
            selection_anchor: self.selection_anchor,
            row: self.row,
            col: self.col,
        });
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = Some(next.0);
        self.row = next.1.row;
        self.col = next.1.col;
        self.cursor_follow_pending = true;
    }

    pub(super) fn shrink_selection(&mut self) {
        if let Some(previous) = self.selection_history.pop() {
            let last_row = self.lines.len().saturating_sub(1);
            let clamp_soft = |lines: &[String], position: CursorPosition| {
                let row = position.row.min(last_row);
                CursorPosition {
                    row,
                    col: position.col.min(lines[row].chars().count()),
                }
            };
            let clamped_anchor = previous
                .selection_anchor
                .map(|position| clamp_soft(&self.lines, position));
            let clamped = clamp_soft(
                &self.lines,
                CursorPosition {
                    row: previous.row,
                    col: previous.col,
                },
            );
            self.selection_anchor = clamped_anchor;
            self.row = clamped.row;
            self.col = clamped.col;
            self.extra_selections.clear();
            self.extra_cursors.clear();
            self.box_selection = None;
            self.cursor_follow_pending = true;
        } else if self.selection_range().is_some() {
            let (_, end) = self.selection_range().unwrap();
            self.selection_anchor = None;
            self.row = end.row;
            self.col = end.col;
            self.clamp_cursor();
        }
    }

    pub(super) fn add_next_occurrence(&mut self) {
        self.lsp.close_completion();
        if self.selection_range().is_none() {
            if self.select_word_at_cursor() {
                self.status = "Selected word — use Add Next Occurrence for more".to_owned();
                self.cursor_follow_pending = true;
                return;
            }
            self.status = "Place the cursor on a word to add an occurrence".to_owned();
            return;
        }
        let Some(primary) = self.selection_range() else {
            return;
        };
        let primary_offset_end = offset_of_position(&self.lines, primary.1);
        let needle = self.selection_text_range(primary.0, primary.1);
        if needle.is_empty() {
            return;
        }
        let joined = self.lines.join("\n");
        let total_chars = joined.chars().count();
        let mut occupied: Vec<(usize, usize)> = self
            .all_selection_ranges()
            .into_iter()
            .map(|(start, end)| {
                (
                    offset_of_position(&self.lines, start),
                    offset_of_position(&self.lines, end),
                )
            })
            .collect();
        occupied.sort();
        let needle_chars = needle.chars().count();
        let mut search_from = primary_offset_end;
        let mut found = None;
        for _ in 0..=occupied.len() {
            if let Some(start) = find_next_offset(&joined, &needle, search_from, total_chars) {
                let end = start + needle_chars;
                if occupied
                    .iter()
                    .any(|(used_start, used_end)| start < *used_end && *used_start < end)
                {
                    search_from = start + 1;
                    continue;
                }
                found = Some((start, end));
                break;
            }
            if search_from == 0 {
                break;
            }
            search_from = 0;
        }
        let Some((start, end)) = found else {
            self.status = "No more occurrences".to_owned();
            return;
        };
        let range = (
            position_of_offset(&self.lines, start),
            position_of_offset(&self.lines, end),
        );
        if !self.extra_selections.contains(&range) {
            self.extra_selections.push(range);
            self.extra_selections.sort();
        }
        self.box_selection = None;
        self.status = format!(
            "{} occurrence{} selected",
            self.extra_selections.len() + 1,
            if self.extra_selections.is_empty() { "" } else { "s" }
        );
        self.cursor_follow_pending = true;
    }

    pub(super) fn select_all_occurrences(&mut self) {
        self.lsp.close_completion();
        if self.selection_range().is_none() && !self.select_word_at_cursor() {
            self.status = "Place the cursor on a word to select occurrences".to_owned();
            return;
        }
        let Some(primary) = self.selection_range() else {
            return;
        };
        let needle = self.selection_text_range(primary.0, primary.1);
        if needle.is_empty() {
            return;
        }
        let joined = self.lines.join("\n");
        let total_chars = joined.chars().count();
        let needle_chars = needle.chars().count();
        let mut matches = Vec::new();
        let mut from = 0usize;
        while from <= total_chars {
            let Some(start) = find_next_offset(&joined, &needle, from, total_chars) else {
                break;
            };
            matches.push((start, start + needle_chars));
            from = start + needle_chars.max(1);
        }
        if matches.is_empty() {
            return;
        }
        let primary_offset = offset_of_position(&self.lines, primary.0);
        let primary_index = matches
            .iter()
            .position(|(start, _)| *start == primary_offset);
        let primary_match = primary_index
            .map(|index| matches.remove(index))
            .unwrap_or_else(|| matches.remove(0));
        if primary_index.is_none() && matches.is_empty() {
            return;
        }
        let primary_range = (
            position_of_offset(&self.lines, primary_match.0),
            position_of_offset(&self.lines, primary_match.1),
        );
        let count = matches.len() + 1;
        self.selection_anchor = Some(primary_range.0);
        self.row = primary_range.1.row;
        self.col = primary_range.1.col;
        self.extra_cursors.clear();
        self.extra_selections = matches
            .into_iter()
            .map(|(start, end)| {
                (
                    position_of_offset(&self.lines, start),
                    position_of_offset(&self.lines, end),
                )
            })
            .collect();
        self.box_selection = None;
        self.status = format!(
            "{count} occurrence{} selected",
            if count == 1 { "" } else { "s" }
        );
        self.cursor_follow_pending = true;
    }

    pub(super) fn begin_box_selection(&mut self) {
        let cursor = self.cursor_position();
        let visual = visual_column(&self.lines[cursor.row], cursor.col);
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.selection_anchor = None;
        self.box_selection = Some(BoxSelection {
            anchor: cursor,
            cursor,
            anchor_visual: visual,
            cursor_visual: visual,
        });
    }

    pub(super) fn extend_box_selection_to(&mut self, cursor: CursorPosition) {
        if self.box_selection.is_none() {
            self.begin_box_selection();
        }
        let visual = visual_column(&self.lines[cursor.row], cursor.col);
        if let Some(box_selection) = self.box_selection.as_mut() {
            box_selection.cursor = cursor;
            box_selection.cursor_visual = visual;
        }
    }

    pub(super) fn extend_box_selection_vertical(&mut self, delta: isize) {
        if self.box_selection.is_none() {
            self.begin_box_selection();
        }
        let Some(box_selection) = self.box_selection else {
            return;
        };
        let row = box_selection
            .cursor
            .row
            .saturating_add_signed(delta)
            .min(self.lines.len().saturating_sub(1));
        let col = char_index_at_visual_col(&self.lines[row], box_selection.anchor_visual)
            .min(self.lines[row].chars().count());
        if let Some(box_selection) = self.box_selection.as_mut() {
            box_selection.cursor = CursorPosition { row, col };
            box_selection.cursor_visual = box_selection.anchor_visual;
        }
        self.row = row;
        self.col = col;
        self.status = "Column selection".to_owned();
    }

    pub(super) fn extend_box_selection_horizontal(&mut self, delta: isize) {
        if self.box_selection.is_none() {
            self.begin_box_selection();
        }
        let Some(box_selection) = self.box_selection else {
            return;
        };
        let line_len = self.lines[box_selection.cursor.row].chars().count();
        let visual = box_selection
            .cursor_visual
            .saturating_add_signed(delta)
            .min(visual_column(&self.lines[box_selection.cursor.row], line_len));
        let col = char_index_at_visual_col(&self.lines[box_selection.cursor.row], visual)
            .min(line_len);
        if let Some(box_selection) = self.box_selection.as_mut() {
            box_selection.cursor.col = col;
            box_selection.cursor_visual = visual;
        }
        self.col = col;
    }

    pub(super) fn box_selection_ranges(&self) -> Vec<(CursorPosition, CursorPosition)> {
        let Some(box_selection) = self.box_selection else {
            return Vec::new();
        };
        let start_row = box_selection.anchor.row.min(box_selection.cursor.row);
        let end_row = box_selection.anchor.row.max(box_selection.cursor.row);
        let start_visual = box_selection.anchor_visual.min(box_selection.cursor_visual);
        let end_visual = box_selection.anchor_visual.max(box_selection.cursor_visual);
        let mut ranges = Vec::new();
        for row in start_row..=end_row.min(self.lines.len().saturating_sub(1)) {
            let line = &self.lines[row];
            let len = line.chars().count();
            let start_col = char_index_at_visual_col(line, start_visual).min(len);
            let end_col = char_index_at_visual_col(line, end_visual).min(len);
            ranges.push((
                CursorPosition { row, col: start_col },
                CursorPosition {
                    row,
                    col: end_col.max(start_col),
                },
            ));
        }
        ranges
    }

    pub(super) fn box_selected_text(&self) -> Option<String> {
        self.box_selection?;
        let ranges = self.box_selection_ranges();
        if ranges.is_empty() {
            return None;
        }
        let lines: Vec<String> = ranges
            .iter()
            .map(|(start, end)| text_between(&self.lines, *start, *end))
            .collect();
        Some(lines.join("\n"))
    }

    pub(super) fn clear_box_selection(&mut self) {
        self.box_selection = None;
    }

    fn collapse_box_to_cursors(&mut self, text: Option<&str>) -> Option<String> {
        let ranges = self.box_selection_ranges();
        self.box_selection = None;
        if ranges.is_empty() {
            return None;
        }
        let erased: Vec<String> = ranges
            .iter()
            .map(|(start, end)| text_between(&self.lines, *start, *end))
            .collect();
        let primary_row = self.cursor_position().row;
        let mut edits = Vec::new();
        for (start, end) in &ranges {
            let replacement = text.unwrap_or("").replace("\r\n", "\n");
            edits.push(CursorEdit {
                start: *start,
                end: *end,
                text: replacement,
                primary: start.row == primary_row,
            });
        }
        if !edits.iter().any(|edit| edit.primary) {
            if let Some(first) = edits.first_mut() {
                first.primary = true;
            }
        }
        let (primary, extras) = apply_cursor_edits(&mut self.lines, edits);
        if let Some(primary) = primary {
            self.row = primary.row;
            self.col = primary.col;
        }
        self.extra_cursors = extras;
        self.extra_cursors.sort();
        self.extra_cursors.dedup();
        let primary_position = self.cursor_position();
        self.extra_cursors
            .retain(|cursor| *cursor != primary_position);
        self.selection_anchor = None;
        self.extra_selections.clear();
        self.clamp_cursor();
        Some(erased.join("\n"))
    }

    pub(super) fn edit_box_selection(&mut self, text: Option<&str>) -> Option<String> {
        if self.box_selection.is_none() {
            return None;
        }
        self.record_undo();
        let erased = self.collapse_box_to_cursors(text);
        self.changed();
        erased
    }

    pub(super) fn insert_text_multi(&mut self, text: &str) {
        let ranges = self.all_selection_ranges();
        if ranges.is_empty() {
            self.remove_selection();
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let primary = self.selection_range();
        let mut edits = Vec::new();
        for (start, end) in ranges {
            edits.push(CursorEdit {
                start,
                end,
                text: normalized.clone(),
                primary: Some((start, end)) == primary,
            });
        }
        if !edits.iter().any(|edit| edit.primary) {
            if let Some(first) = edits.first_mut() {
                first.primary = true;
            }
        }
        let (primary_result, extras) = apply_cursor_edits(&mut self.lines, edits);
        if let Some(primary) = primary_result {
            self.row = primary.row;
            self.col = primary.col;
        }
        self.extra_cursors = extras;
        self.extra_cursors.sort();
        self.extra_cursors.dedup();
        self.extra_selections.clear();
        self.selection_anchor = None;
        self.clamp_cursor();
    }

    pub(super) fn delete_multi_selections(&mut self) -> bool {
        let ranges = self.all_selection_ranges();
        if ranges.is_empty() {
            return false;
        }
        let primary = self.selection_range();
        let mut edits = Vec::new();
        for (start, end) in ranges {
            edits.push(CursorEdit {
                start,
                end,
                text: String::new(),
                primary: Some((start, end)) == primary,
            });
        }
        if !edits.iter().any(|edit| edit.primary) {
            if let Some(first) = edits.first_mut() {
                first.primary = true;
            }
        }
        let (primary_result, extras) = apply_cursor_edits(&mut self.lines, edits);
        if let Some(primary) = primary_result {
            self.row = primary.row;
            self.col = primary.col;
        }
        self.extra_cursors = extras;
        self.extra_selections.clear();
        self.selection_anchor = None;
        self.clamp_cursor();
        true
    }

    pub(super) fn insert_snippet_template(&mut self, template: SnippetTemplate) -> bool {
        let extension = self
            .file
            .as_ref()
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str());
        let body = template.body(extension);
        self.insert_snippet(body)
    }

    pub(super) fn insert_snippet(&mut self, template: &str) -> bool {
        self.lsp.close_completion();
        if self.box_selection.is_some() {
            self.edit_box_selection(Some(""));
        }
        let cursor = self.cursor_position();
        let (start, end) = self.selection_range().unwrap_or((cursor, cursor));
        let selected_text = text_between(&self.lines, start, end);
        let line = &self.lines[start.row];
        let indent: String = line
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        let file_name = self
            .file
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "untitled".to_owned());
        let expansion = expand_snippet(
            template,
            &SnippetContext {
                file_name: &file_name,
                selected_text: &selected_text,
                indent: &indent,
            },
        );
        if expansion.text.is_empty() && expansion.stops.is_empty() {
            return false;
        }
        self.record_undo();
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = None;
        splice_text_at(&mut self.lines, start, end, &expansion.text);
        let absolute_stops: Vec<SnippetStop> = expansion
            .stops
            .into_iter()
            .map(|stop| {
                let adjust = |position: CursorPosition| CursorPosition {
                    row: start.row + position.row,
                    col: if position.row == 0 {
                        start.col + position.col
                    } else {
                        position.col
                    },
                };
                SnippetStop {
                    index: stop.index,
                    start: adjust(stop.start),
                    end: adjust(stop.end),
                }
            })
            .collect();
        let first = absolute_stops.first().copied();
        self.active_snippet = Some(ActiveSnippet {
            stops: absolute_stops,
            current: 0,
            last_text: self.lines.join("\n"),
            doc_id: self.recovery_name.clone(),
        });
        if let Some(first) = first {
            let first_index = first.index;
            let mirrors: Vec<SnippetStop> = self
                .active_snippet
                .as_ref()
                .map(|snippet| {
                    snippet
                        .stops
                        .iter()
                        .skip(1)
                        .copied()
                        .filter(|stop| stop.index == first_index)
                        .collect()
                })
                .unwrap_or_default();
            self.select_snippet_stop(first, &mirrors);
        }
        self.mode = Mode::Insert;
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
        self.cursor_follow_pending = true;
        self.status = format!(
            "Snippet inserted — Tab moves through {} stop{}",
            self.active_snippet
                .as_ref()
                .map_or(0, |snippet| snippet.stops.len()),
            if self
                .active_snippet
                .as_ref()
                .is_some_and(|snippet| snippet.stops.len() == 1)
            {
                ""
            } else {
                "s"
            }
        );
        true
    }

    fn select_snippet_stop(&mut self, stop: SnippetStop, mirrors: &[SnippetStop]) {
        if stop.start != stop.end {
            self.selection_anchor = Some(stop.start);
            self.row = stop.end.row;
            self.col = stop.end.col;
        } else {
            self.selection_anchor = None;
            self.row = stop.start.row;
            self.col = stop.start.col;
        }
        self.extra_selections.clear();
        self.extra_cursors.clear();
        for mirror in mirrors {
            if mirror.start == mirror.end {
                if mirror.start
                    != (CursorPosition {
                        row: self.row,
                        col: self.col,
                    })
                {
                    self.extra_cursors.push(mirror.start);
                }
            } else {
                self.extra_selections.push((mirror.start, mirror.end));
            }
        }
        self.box_selection = None;
        self.clamp_cursor();
        self.cursor_follow_pending = true;
    }

    pub(super) fn jump_snippet_stop(&mut self, forward: bool) -> bool {
        let (next, stop, mirrors) = {
            let Some(active) = self.active_snippet.as_ref() else {
                return false;
            };
            if active.stops.is_empty() {
                self.active_snippet = None;
                return false;
            }
            let current_pos = active.current.min(active.stops.len() - 1);
            let current_index = active.stops[current_pos].index;
            let next = if forward {
                active.stops.iter().enumerate().skip(current_pos + 1).find_map(|(index, stop)| {
                    (stop.index != current_index).then_some(index)
                })
            } else {
                active.stops[..current_pos]
                    .iter()
                    .rposition(|stop| stop.index != current_index)
            };
            if next.is_none() && forward {
                (usize::MAX, active.stops[current_pos], Vec::new())
            } else if let Some(next) = next {
                let stop = active.stops[next];
                let mirrors = active
                    .stops
                    .iter()
                    .enumerate()
                    .filter(|(index, candidate)| *index != next && candidate.index == stop.index)
                    .map(|(_, candidate)| *candidate)
                    .collect::<Vec<_>>();
                (next, stop, mirrors)
            } else {
                (current_pos, active.stops[current_pos], Vec::new())
            }
        };
        if next == usize::MAX {
            self.active_snippet = None;
            self.selection_anchor = None;
            self.extra_cursors.clear();
            self.extra_selections.clear();
            self.status = "Snippet finished".to_owned();
            return true;
        }
        if let Some(active) = self.active_snippet.as_mut() {
            active.current = next;
        }
        self.lsp.close_completion();
        self.select_snippet_stop(stop, &mirrors);
        true
    }

    pub(super) fn cancel_snippet(&mut self) {
        self.active_snippet = None;
    }

    pub(super) fn sync_active_snippet(&mut self) {
        let Some(mut active) = self.active_snippet.take() else {
            return;
        };
        let doc_id = self.recovery_name.clone();
        if active.doc_id != doc_id {
            return;
        }
        let new_text = self.lines.join("\n");
        if active.last_text == new_text {
            self.active_snippet = Some(active);
            return;
        }
        let old_text = active.last_text.clone();
        let new_chars: Vec<char> = new_text.chars().collect();
        let changes: Vec<(similar::ChangeTag, usize)> = similar::TextDiff::from_chars(&old_text, &new_text)
            .iter_all_changes()
            .map(|change| (change.tag(), change.value().chars().count()))
            .filter(|(_, len)| *len > 0)
            .collect();
        let mut blocks: Vec<(usize, usize, usize, usize)> = Vec::new();
        let mut old_pos = 0usize;
        let mut new_pos = 0usize;
        let mut index = 0usize;
        while index < changes.len() {
            let (tag, len) = changes[index];
            if tag == similar::ChangeTag::Equal {
                old_pos += len;
                new_pos += len;
                index += 1;
                continue;
            }
            let old_start = old_pos;
            let new_start = new_pos;
            let mut deleted = 0usize;
            let mut inserted = 0usize;
            while index < changes.len() && changes[index].0 != similar::ChangeTag::Equal {
                match changes[index].0 {
                    similar::ChangeTag::Delete => deleted += changes[index].1,
                    similar::ChangeTag::Insert => inserted += changes[index].1,
                    similar::ChangeTag::Equal => {}
                }
                index += 1;
            }
            old_pos += deleted;
            new_pos += inserted;
            blocks.push((old_start, old_pos, new_start, new_pos));
        }
        let old_count = old_text.chars().count();
        let map_stop_range = |start_offset: usize, end_offset: usize| -> (usize, usize) {
            let a = start_offset.min(old_count);
            let b = end_offset.max(a).min(old_count);
            let has_deletion_overlap = blocks
                .iter()
                .any(|&(old_start, old_end, _, _)| old_start < old_end && old_start < b && old_end > a);
            let mut start = a as isize;
            let mut end = b as isize;
            for &(old_start, old_end, new_start, new_end) in &blocks {
                if old_start == old_end {
                    let inserted = (new_end - new_start) as isize;
                    if old_start < a {
                        start += inserted;
                    } else if old_start == a && !has_deletion_overlap {
                        start += inserted;
                    }
                    if old_start < b || (old_start == b && (has_deletion_overlap || a == b)) {
                        end += inserted;
                    }
                    continue;
                }
                let delta = (new_end - new_start) as isize - (old_end - old_start) as isize;
                if old_end <= a {
                    start += delta;
                    end += delta;
                } else if old_start >= b {
                    continue;
                } else if old_start < a {
                    start = new_start as isize;
                    if old_end > b {
                        end = new_end as isize;
                    } else {
                        end += delta;
                    }
                } else if old_start == a && old_end > b {
                    end = new_end as isize;
                } else if old_end > b {
                    end = new_end as isize;
                } else {
                    end += delta;
                }
            }
            let final_start = start.clamp(0, new_chars.len() as isize) as usize;
            let final_end = end.clamp(final_start as isize, new_chars.len() as isize) as usize;
            (final_start, final_end)
        };
        for stop in &mut active.stops {
            let old_start = offset_of_position_in_text(&old_text, stop.start);
            let old_end = offset_of_position_in_text(&old_text, stop.end);
            let (start, end) = map_stop_range(old_start, old_end);
            stop.start = position_of_offset_in_text(&new_text, start);
            stop.end = position_of_offset_in_text(&new_text, end.max(start));
        }
        active.last_text = new_text.clone();
        let Some(current_stop) = active.stops.get(active.current).copied() else {
            self.active_snippet = Some(active);
            return;
        };
        let current_start = offset_of_position_in_text(&new_text, current_stop.start);
        let current_end = offset_of_position_in_text(&new_text, current_stop.end).max(current_start);
        let new_value: String = new_chars
            .get(current_start..current_end)
            .unwrap_or(&[])
            .iter()
            .collect();
        let mut mirror_edits: Vec<(usize, usize, String)> = Vec::new();
        for (index, stop) in active.stops.iter().enumerate() {
            if index == active.current || stop.index != current_stop.index {
                continue;
            }
            let start = offset_of_position_in_text(&new_text, stop.start);
            let end = offset_of_position_in_text(&new_text, stop.end).max(start);
            if start < current_end && current_start < end {
                continue;
            }
            if start == current_start && end == current_end {
                continue;
            }
            let existing: String = new_chars
                .get(start..end)
                .unwrap_or(&[])
                .iter()
                .collect();
            if existing == new_value {
                continue;
            }
            mirror_edits.push((start, end, new_value.clone()));
        }
        if mirror_edits.is_empty() {
            self.active_snippet = Some(active);
            return;
        }
        mirror_edits.sort_by_key(|(start, _, _)| *start);
        mirror_edits.dedup_by_key(|(start, end, _)| (*start, *end));
        let map_through_edits = |offset: usize| -> usize {
            let mut delta: isize = 0;
            for (start, end, replacement) in &mirror_edits {
                let replacement_len = replacement.chars().count();
                if offset <= *start {
                    return (offset as isize + delta).max(0) as usize;
                }
                if offset < *end {
                    return (*start as isize + delta + replacement_len as isize).max(0) as usize;
                }
                delta += replacement_len as isize - (*end - *start) as isize;
            }
            (offset as isize + delta).max(0) as usize
        };
        let cursor_position = CursorPosition {
            row: self.row,
            col: self.col,
        };
        let cursor_before = offset_of_position_in_text(&new_text, cursor_position);
        let anchor_before = self
            .selection_anchor
            .map(|anchor| offset_of_position_in_text(&new_text, anchor));
        let mut final_chars = new_chars;
        for (start, end, replacement) in mirror_edits.iter().rev() {
            let start = (*start).min(final_chars.len());
            let end = (*end).min(final_chars.len()).max(start);
            let replacement: Vec<char> = replacement.chars().collect();
            final_chars.splice(start..end, replacement);
        }
        let final_text: String = final_chars.into_iter().collect();
        let cursor_after = map_through_edits(cursor_before);
        let mapped_cursor = position_of_offset_in_text(&final_text, cursor_after);
        self.lines = final_text
            .split('\n')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.row = mapped_cursor.row.min(self.lines.len() - 1);
        self.col = mapped_cursor
            .col
            .min(self.lines[self.row].chars().count());
        self.selection_anchor = anchor_before.map(|anchor| {
            position_of_offset_in_text(&final_text, map_through_edits(anchor))
        });
        for stop in &mut active.stops {
            let start = offset_of_position_in_text(&new_text, stop.start);
            let end = offset_of_position_in_text(&new_text, stop.end).max(start);
            let mapped_start = map_through_edits(start);
            let mapped_end = map_through_edits(end);
            stop.start = position_of_offset_in_text(&final_text, mapped_start);
            stop.end = position_of_offset_in_text(&final_text, mapped_end.max(mapped_start));
        }
        active.last_text = final_text;
        self.active_snippet = Some(active);
        self.extra_cursors.clear();
        self.extra_selections.clear();
        let mirrors: Vec<SnippetStop> = self
            .active_snippet
            .as_ref()
            .and_then(|active| {
                let current_stop = active.stops.get(active.current)?;
                Some(
                    active
                        .stops
                        .iter()
                        .enumerate()
                        .filter(|(index, stop)| {
                            *index != active.current && stop.index == current_stop.index
                        })
                        .map(|(_, stop)| *stop)
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        for stop in mirrors {
            if stop.start == stop.end {
                self.extra_cursors.push(stop.start);
            } else {
                self.extra_selections.push((stop.start, stop.end));
            }
        }
    }

    pub(super) fn sort_selected_lines(&mut self, descending: bool) {
        let (start, end) = self.selected_line_range();
        if start == end {
            self.status = "Select at least two lines to sort".to_owned();
            return;
        }
        self.record_undo();
        self.lines[start..=end].sort();
        if descending {
            self.lines[start..=end].reverse();
        }
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = Some(CursorPosition { row: start, col: 0 });
        self.row = end;
        self.col = self.line_len(end);
        self.undo_group_active = false;
        self.changed();
        self.status = format!("Sorted {} lines", end - start + 1);
    }

    pub(super) fn deduplicate_selected_lines(&mut self) {
        let (start, end) = self.selected_line_range();
        if start == end {
            self.status = "Select at least two lines to deduplicate".to_owned();
            return;
        }
        let mut seen = std::collections::HashSet::new();
        let mut unique = Vec::new();
        for line in &self.lines[start..=end] {
            if seen.insert(line.clone()) {
                unique.push(line.clone());
            }
        }
        let removed = end - start + 1 - unique.len();
        if removed == 0 {
            self.status = "No duplicate lines found".to_owned();
            return;
        }
        self.record_undo();
        let new_end = start + unique.len() - 1;
        self.lines.splice(start..=end, unique);
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = Some(CursorPosition { row: start, col: 0 });
        self.row = new_end;
        self.col = self.line_len(new_end);
        self.undo_group_active = false;
        self.changed();
        self.status = format!(
            "Removed {removed} duplicate line{}",
            if removed == 1 { "" } else { "s" }
        );
    }

    pub(super) fn trim_selected_lines(&mut self, include_leading: bool) {
        let (start, end) = self.selected_line_range();
        let mut changed = false;
        let trimmed: Vec<String> = self.lines[start..=end]
            .iter()
            .map(|line| {
                let result = if include_leading {
                    line.trim()
                } else {
                    line.trim_end()
                };
                if result != line {
                    changed = true;
                }
                result.to_owned()
            })
            .collect();
        if !changed {
            self.status = "No whitespace to trim".to_owned();
            return;
        }
        self.record_undo();
        for (offset, line) in trimmed.into_iter().enumerate() {
            self.lines[start + offset] = line;
        }
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = Some(CursorPosition { row: start, col: 0 });
        self.row = end;
        self.col = self.line_len(end);
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
        self.status = if include_leading {
            "Trimmed whitespace".to_owned()
        } else {
            "Trimmed trailing whitespace".to_owned()
        };
    }

    pub(super) fn join_selected_lines(&mut self) {
        let selection = self.selection_range();
        let (start, end) = match (self.visual_line_range(), selection) {
            (Some((start, end)), _) => (start, end),
            (None, Some((start, end))) if start.row != end.row => (start.row, end.row),
            _ => {
                if self.row + 1 >= self.lines.len() {
                    self.status = "No following line to join".to_owned();
                    return;
                }
                (self.row, self.row + 1)
            }
        };
        if start == end {
            self.status = "Select multiple lines to join".to_owned();
            return;
        }
        self.record_undo();
        let mut joined = self.lines[start].trim_end().to_owned();
        for line in &self.lines[start + 1..=end] {
            let piece = line.trim();
            if piece.is_empty() {
                continue;
            }
            if !joined.is_empty() && !joined.ends_with(' ') {
                joined.push(' ');
            }
            joined.push_str(piece);
        }
        let removed = end - start;
        self.lines.splice(start..=end, [joined]);
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.row = start;
        self.col = self.line_len(start);
        self.selection_anchor = None;
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
        self.status = format!("Joined {} lines", removed + 1);
    }

    pub(super) fn split_selected_lines(&mut self) {
        let (start, end) = self.selected_line_range();
        let mut replacement = Vec::new();
        let mut split_count = 0usize;
        for row in start..=end {
            let line = &self.lines[row];
            let indent: String = line
                .chars()
                .take_while(|ch| *ch == ' ' || *ch == '\t')
                .collect();
            let delimiter = if line.contains(',') {
                Some(',')
            } else if line.contains(';') {
                Some(';')
            } else {
                None
            };
            let Some(delimiter) = delimiter else {
                replacement.push(line.clone());
                continue;
            };
            let pieces: Vec<&str> = line
                .split(delimiter)
                .map(str::trim)
                .filter(|piece| !piece.is_empty())
                .collect();
            if pieces.len() <= 1 {
                replacement.push(line.clone());
                continue;
            }
            split_count += pieces.len() - 1;
            for piece in pieces {
                replacement.push(format!("{indent}{piece}"));
            }
        }
        if split_count == 0 {
            self.status = "No commas or semicolons to split on".to_owned();
            return;
        }
        self.record_undo();
        let new_end = start + replacement.len() - 1;
        self.lines.splice(start..=end, replacement);
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = Some(CursorPosition { row: start, col: 0 });
        self.row = new_end;
        self.col = self.line_len(new_end);
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
        self.status = format!("Split lines into {} lines", new_end - start + 1);
    }

    pub(super) fn convert_indentation(&mut self, use_tabs: bool) {
        let (start, end) = self.selected_line_range();
        let indent_size = self.active_tab_size().clamp(1, 8);
        let mut changed_any = false;
        let converted: Vec<String> = self.lines[start..=end]
            .iter()
            .map(|line| {
                let converted = convert_line_indentation(line, use_tabs, indent_size);
                if converted != *line {
                    changed_any = true;
                }
                converted
            })
            .collect();
        if !changed_any {
            self.status = if use_tabs {
                "Indentation already uses tabs".to_owned()
            } else {
                "Indentation already uses spaces".to_owned()
            };
            return;
        }
        let previous_prefix_delta: Vec<isize> = self.lines[start..=end]
            .iter()
            .zip(converted.iter())
            .map(|(old, new)| {
                leading_whitespace_chars(new) as isize - leading_whitespace_chars(old) as isize
            })
            .collect();
        self.record_undo();
        for (offset, line) in converted.into_iter().enumerate() {
            self.lines[start + offset] = line;
        }
        let adjust = |position: CursorPosition| {
            if (start..=end).contains(&position.row) {
                let delta = previous_prefix_delta[position.row - start];
                CursorPosition {
                    row: position.row,
                    col: position.col.saturating_add_signed(delta),
                }
            } else {
                position
            }
        };
        let cursor = adjust(self.cursor_position());
        self.selection_anchor = self.selection_anchor.map(adjust);
        self.row = cursor.row;
        self.col = cursor.col;
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
        self.status = if use_tabs {
            "Converted indentation to tabs".to_owned()
        } else {
            "Converted indentation to spaces".to_owned()
        };
    }

    pub(super) fn set_line_ending(&mut self, ending: LineEnding) {
        if self.line_ending == ending && !self.mixed_line_endings {
            self.status = format!("Line endings are already {}", ending.label());
            return;
        }
        let had_mixed = self.mixed_line_endings;
        self.line_ending = ending;
        self.mixed_line_endings = false;
        self.undo_group_active = false;
        self.changed();
        self.status = if had_mixed {
            format!("Normalized mixed line endings to {}", ending.label())
        } else {
            format!("Converted line endings to {}", ending.label())
        };
    }

    pub(super) fn set_encoding(&mut self, encoding: TextEncoding) {
        if self.encoding == encoding {
            self.status = format!("File encoding is already {}", encoding.label());
            return;
        }
        if encoding == TextEncoding::Latin1 && tabs::latin1_is_lossy(&self.to_text()) {
            self.status =
                "Converted encoding to ISO-8859-1; characters outside Latin-1 will be saved as ?"
                    .to_owned();
        } else {
            self.status = format!("Converted encoding to {}", encoding.label());
        }
        self.encoding = encoding;
        self.changed();
    }

    pub(super) fn surround_selection_with(&mut self, open: &str, close: &str) -> bool {
        if open.is_empty() && close.is_empty() {
            self.status = "Surround needs an opening character".to_owned();
            return false;
        }
        let mut ranges = if self.box_selection.is_some() {
            self.box_selection_ranges()
                .into_iter()
                .filter(|(start, end)| start != end)
                .collect::<Vec<_>>()
        } else {
            self.all_selection_ranges()
        };
        if ranges.is_empty() && self.select_word_at_cursor() {
            ranges = self.all_selection_ranges();
        }
        if ranges.is_empty() {
            if self.box_selection.is_none() {
                self.status = "Select text to surround".to_owned();
                return false;
            }
            ranges = self
                .box_selection_ranges()
                .into_iter()
                .collect::<Vec<_>>();
        }
        ranges.sort();
        ranges.dedup();
        if ranges.is_empty() {
            self.status = "Select text to surround".to_owned();
            return false;
        }
        let primary = self
            .selection_range()
            .or_else(|| ranges.first().copied())
            .unwrap_or((self.cursor_position(), self.cursor_position()));
        let joined = self.lines.join("\n");
        let mut chars: Vec<char> = joined.chars().collect();
        let open_chars: Vec<char> = open.chars().collect();
        let close_chars: Vec<char> = close.chars().collect();
        let mut offset_ranges: Vec<(usize, usize)> = ranges
            .iter()
            .map(|(start, end)| {
                (
                    offset_of_position_in_text(&joined, *start),
                    offset_of_position_in_text(&joined, *end),
                )
            })
            .collect();
        offset_ranges.sort();
        offset_ranges.dedup();
        let primary_offsets = (
            offset_of_position_in_text(&joined, primary.0),
            offset_of_position_in_text(&joined, primary.1),
        );
        let primary_index = offset_ranges
            .iter()
            .position(|range| *range == primary_offsets)
            .unwrap_or(0);
        self.record_undo();
        self.lsp.close_completion();
        for (start, end) in offset_ranges.iter().rev() {
            let start = *start;
            let end = (*end).min(chars.len()).max(start.min(chars.len()));
            chars.splice(end..end, close_chars.iter().copied());
            chars.splice(start..start, open_chars.iter().copied());
        }
        let final_text: String = chars.into_iter().collect();
        let wrapper_len = open_chars.len() + close_chars.len();
        let mapped_range = |index: usize| -> (CursorPosition, CursorPosition) {
            let (start, end) = offset_ranges[index];
            let before = index.saturating_mul(wrapper_len);
            let new_start = start + before + open_chars.len();
            let new_end = end + before + open_chars.len();
            (
                position_of_offset_in_text(&final_text, new_start),
                position_of_offset_in_text(&final_text, new_end),
            )
        };
        let new_primary = mapped_range(primary_index);
        self.lines = final_text.split('\n').map(str::to_owned).collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.selection_anchor = Some(new_primary.0);
        self.row = new_primary.1.row.min(self.lines.len() - 1);
        self.col = new_primary
            .1
            .col
            .min(self.lines[self.row].chars().count());
        self.extra_selections.clear();
        self.extra_cursors.clear();
        for index in 0..offset_ranges.len() {
            if index == primary_index {
                continue;
            }
            let range = mapped_range(index);
            if range.0 != range.1 {
                self.extra_selections.push(range);
            }
        }
        self.box_selection = None;
        self.undo_group_active = false;
        self.changed();
        self.status = format!(
            "Surrounded {} selection{} with {}...{}",
            offset_ranges.len(),
            if offset_ranges.len() == 1 { "" } else { "s" },
            open,
            close
        );
        true
    }

    pub(super) fn jump_to_matching_bracket(&mut self) -> bool {
        let cursor = self.cursor_position();
        let Some((open, close)) = matching_bracket_pair(&self.lines, cursor) else {
            self.status = "No matching bracket at the cursor".to_owned();
            return false;
        };
        let cursor_offset = offset_of_position(&self.lines, cursor);
        let open_offset = offset_of_position(&self.lines, open);
        let close_offset = offset_of_position(&self.lines, close);
        let target = if cursor_offset <= open_offset {
            close
        } else if cursor_offset == close_offset
            || (cursor.row == close.row && cursor.col == close.col.saturating_add(1))
        {
            open
        } else if (cursor_offset - open_offset) <= (close_offset - cursor_offset) {
            close
        } else {
            open
        };
        self.selection_anchor = None;
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.row = target.row;
        self.col = target.col;
        self.mode = if self.mode == Mode::Normal {
            Mode::Normal
        } else {
            Mode::Insert
        };
        self.cursor_follow_pending = true;
        self.status = format!(
            "Jumped to matching bracket at {}:{}",
            target.row + 1,
            target.col + 1
        );
        true
    }

    pub(super) fn transform_case(&mut self, kind: CaseTransform) {
        self.lsp.close_completion();
        if self.selection_range().is_none() && !self.select_word_at_cursor() {
            self.status = "Select text or place the cursor on a word".to_owned();
            return;
        }
        let mut ranges = self.all_selection_ranges();
        if ranges.is_empty() {
            return;
        }
        let original_primary = self.selection_range();
        ranges.sort();
        let mut entries: Vec<(
            CursorPosition,
            CursorPosition,
            usize,
            usize,
            String,
            bool,
        )> = Vec::new();
        let mut delta: isize = 0;
        for (start, end) in ranges {
            let original = text_between(&self.lines, start, end);
            let transformed = apply_case_transform(&original, kind);
            let original_start = offset_of_position(&self.lines, start);
            let original_end = offset_of_position(&self.lines, end);
            let new_start = (original_start as isize + delta).max(0) as usize;
            let new_len = transformed.chars().count();
            let new_end = new_start + new_len;
            delta += new_len as isize - (original_end - original_start) as isize;
            entries.push((
                start,
                end,
                new_start,
                new_end,
                transformed,
                Some((start, end)) == original_primary,
            ));
        }
        self.record_undo();
        for (start, end, _, _, transformed, _) in entries.iter().rev() {
            splice_text_at(&mut self.lines, *start, *end, transformed);
        }
        let mut results: Vec<(CursorPosition, CursorPosition, bool)> = entries
            .iter()
            .map(|(_, _, new_start, new_end, _, primary)| {
                (
                    position_of_offset(&self.lines, *new_start),
                    position_of_offset(&self.lines, *new_end),
                    *primary,
                )
            })
            .collect();
        results.sort_by_key(|(start, _, _)| *start);
        let primary = results
            .iter()
            .find(|(_, _, primary)| *primary)
            .cloned()
            .unwrap_or_else(|| results[0].clone());
        self.selection_anchor = Some(primary.0);
        self.row = primary.1.row;
        self.col = primary.1.col;
        self.extra_selections = results
            .into_iter()
            .filter(|(start, end, _)| (*start, *end) != (primary.0, primary.1))
            .map(|(start, end, _)| (start, end))
            .collect();
        self.extra_cursors.clear();
        self.box_selection = None;
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
        self.status = "Transformed selection".to_owned();
    }

    pub(super) fn comment_metadata(&self) -> CommentSyntax {
        if let Some(language) = self.active_extension_language()
            && (language.line_comment.is_some() || language.block_comment.is_some())
        {
            return comment_syntax_for_contribution(&language);
        }
        comment_syntax_for_path(self.file.as_deref())
    }

    pub(super) fn toggle_comment(&mut self) {
        let metadata = self.comment_metadata();
        let Some(marker) = metadata.line.as_deref() else {
            self.status = format!(
                "{} has no line comment syntax — use block comment toggle",
                metadata.language
            );
            return;
        };
        let (start, end) = self.selected_line_range();
        let mut saw_comment = false;
        let all_commented = (start..=end).all(|row| {
            let line = self.lines[row].trim_start();
            if line.is_empty() {
                return true;
            }
            let commented = line.starts_with(marker);
            saw_comment |= commented;
            commented
        }) && saw_comment;
        self.record_undo();
        for row in start..=end {
            let line = &mut self.lines[row];
            if all_commented {
                if let Some(index) = line.find(marker) {
                    if line[..index].trim().is_empty() {
                        let end_marker = index + marker.len();
                        let remove_end = if line[end_marker..].starts_with(' ') {
                            end_marker + 1
                        } else {
                            end_marker
                        };
                        line.replace_range(index..remove_end, "");
                    }
                }
            } else {
                let indent = line.len() - line.trim_start().len();
                line.insert_str(indent, &format!("{marker} "));
            }
        }
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.undo_group_active = false;
        self.changed();
        let count = end - start + 1;
        self.status = format!(
            "{} {} line{} ({marker})",
            if all_commented {
                "Uncommented"
            } else {
                "Commented"
            },
            count,
            if count == 1 { "" } else { "s" }
        );
    }

    pub(super) fn toggle_block_comment(&mut self) {
        let metadata = self.comment_metadata();
        let Some((open_marker, close_marker)) = metadata
            .block
            .as_ref()
            .map(|(open, close)| (open.as_str(), close.as_str()))
        else {
            self.status = format!(
                "{} has no block comment syntax — use line comment toggle",
                metadata.language
            );
            return;
        };
        let range = self.selection_range().or_else(|| {
            let line = &self.lines[self.row];
            let chars: Vec<char> = line.chars().collect();
            let start = chars
                .iter()
                .position(|ch| !ch.is_whitespace())
                .unwrap_or(0);
            let end = chars
                .iter()
                .rposition(|ch| !ch.is_whitespace())
                .map_or(start, |index| index + 1);
            Some((
                CursorPosition {
                    row: self.row,
                    col: start,
                },
                CursorPosition {
                    row: self.row,
                    col: end,
                },
            ))
        });
        let Some((start, end)) = range else {
            return;
        };
        let joined = self.lines.join("\n");
        let total_chars = joined.chars().count();
        let start_offset = offset_of_position(&self.lines, start);
        let end_offset = offset_of_position(&self.lines, end);
        let chars: Vec<char> = joined.chars().collect();
        let prefix_text: String = chars[..start_offset].iter().collect();
        let inner_text: String = chars[start_offset..end_offset].iter().collect();
        let suffix_text: String = chars[end_offset..].iter().collect();
        let trimmed_prefix = prefix_text.trim_end();
        let trimmed_suffix = suffix_text.trim_start();

        let already_wrapped = inner_text.starts_with(open_marker)
            && inner_text.ends_with(close_marker)
            && inner_text.chars().count() >= open_marker.chars().count() + close_marker.chars().count();
        let surrounded = trimmed_prefix.ends_with(open_marker)
            && trimmed_suffix.starts_with(close_marker);

        if already_wrapped {
            let inner: String = inner_text
                .chars()
                .skip(open_marker.chars().count())
                .take(
                    inner_text.chars().count()
                        - open_marker.chars().count()
                        - close_marker.chars().count(),
                )
                .collect();
            let inner = inner
                .strip_prefix(' ')
                .and_then(|value| value.strip_suffix(' '))
                .unwrap_or(&inner)
                .to_owned();
            self.record_undo();
            let replaced_end = splice_text_at(&mut self.lines, start, end, &inner);
            self.selection_anchor = Some(start);
            self.row = replaced_end.row;
            self.col = replaced_end.col;
            self.extra_cursors.clear();
            self.extra_selections.clear();
            self.box_selection = None;
            self.undo_group_active = false;
            self.clamp_cursor();
            self.changed();
            self.status = format!("Removed block comment ({open_marker} … {close_marker})");
            return;
        }
        if surrounded {
            let suffix_leading_ws = suffix_text.chars().take_while(|ch| ch.is_whitespace()).count();
            let open_len = open_marker.chars().count();
            let close_len = close_marker.chars().count();
            let open_start_char = trimmed_prefix.chars().count().saturating_sub(open_len);
            let close_start_char = end_offset;
            let close_end_char = (end_offset + suffix_leading_ws + close_len).min(total_chars);
            let close_start = position_of_offset(&self.lines, close_start_char);
            let close_end = position_of_offset(&self.lines, close_end_char);
            let open_start = position_of_offset(&self.lines, open_start_char);
            self.record_undo();
            splice_text_at(&mut self.lines, close_start, close_end, "");
            splice_text_at(&mut self.lines, open_start, start, "");
            let new_end_char = end_offset - (start_offset - open_start_char);
            let new_end = position_of_offset(&self.lines, new_end_char);
            self.selection_anchor = Some(open_start);
            self.row = new_end.row;
            self.col = new_end.col;
            self.extra_cursors.clear();
            self.extra_selections.clear();
            self.box_selection = None;
            self.undo_group_active = false;
            self.clamp_cursor();
            self.changed();
            self.status = format!("Removed block comment ({open_marker} … {close_marker})");
            return;
        }

        let wrapped = format!("{open_marker} {inner_text} {close_marker}");
        self.record_undo();
        let wrapped_end = splice_text_at(&mut self.lines, start, end, &wrapped);
        let open_len = open_marker.chars().count() + 1;
        let selected_start = CursorPosition {
            row: start.row,
            col: start.col + open_len,
        };
        let selected_end = position_after_text(
            selected_start,
            &inner_text,
        );
        self.selection_anchor = Some(selected_start);
        self.row = selected_end.row;
        self.col = selected_end.col;
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
        let _ = wrapped_end;
        self.status = format!("Added block comment ({open_marker} … {close_marker})");
    }
}

fn char_offset_to_byte(text: &str, char_offset: usize) -> usize {
    text.char_indices()
        .nth(char_offset)
        .map_or(text.len(), |(index, _)| index)
}

fn find_next_offset(
    text: &str,
    needle: &str,
    from_char: usize,
    total_chars: usize,
) -> Option<usize> {
    if needle.is_empty() || from_char > total_chars {
        return None;
    }
    let byte_start = char_offset_to_byte(text, from_char);
    if let Some(found) = text[byte_start..].find(needle) {
        let char_offset = text[..byte_start + found].chars().count();
        return Some(char_offset);
    }
    None
}

fn leading_whitespace_chars(line: &str) -> usize {
    line.chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .count()
}

pub(crate) fn convert_line_indentation(line: &str, use_tabs: bool, indent_size: usize) -> String {
    let indent_size = indent_size.clamp(1, 8);
    let indent_end_byte = line
        .char_indices()
        .find(|(_, ch)| *ch != ' ' && *ch != '\t')
        .map_or(line.len(), |(index, _)| index);
    let prefix = &line[..indent_end_byte];
    let rest = &line[indent_end_byte..];
    if use_tabs {
        let mut columns = 0usize;
        for ch in prefix.chars() {
            if ch == '\t' {
                columns += indent_size;
            } else {
                columns += 1;
            }
        }
        let tabs = columns / indent_size;
        let spaces = columns % indent_size;
        format!("{}{}{rest}", "\t".repeat(tabs), " ".repeat(spaces))
    } else {
        let expanded: String = prefix
            .chars()
            .map(|ch| {
                if ch == '\t' {
                    " ".repeat(indent_size)
                } else {
                    ch.to_string()
                }
            })
            .collect();
        format!("{expanded}{rest}")
    }
}

fn split_identifier_words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    for (index, &ch) in chars.iter().enumerate() {
        if !ch.is_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }
        if !current.is_empty() {
            let previous = current.chars().last().unwrap();
            let next = chars.get(index + 1).copied();
            let boundary = (previous.is_lowercase() && ch.is_uppercase())
                || (previous.is_uppercase()
                    && ch.is_uppercase()
                    && next.is_some_and(|next| next.is_lowercase()));
            if boundary {
                words.push(std::mem::take(&mut current));
            }
        }
        current.push(ch);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn capitalize_word(word: &str) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut result = first.to_uppercase().to_string();
    result.push_str(&chars.as_str().to_lowercase());
    result
}

fn transform_single_line(text: &str, kind: CaseTransform) -> String {
    match kind {
        CaseTransform::Upper => text.to_uppercase(),
        CaseTransform::Lower => text.to_lowercase(),
        CaseTransform::Toggle => text
            .chars()
            .map(|ch| {
                if ch.is_uppercase() {
                    ch.to_lowercase().collect::<String>()
                } else if ch.is_lowercase() {
                    ch.to_uppercase().collect::<String>()
                } else {
                    ch.to_string()
                }
            })
            .collect(),
        CaseTransform::Title => {
            let mut result = String::new();
            let mut at_word_start = true;
            for ch in text.chars() {
                if ch.is_alphanumeric() {
                    if at_word_start {
                        result.extend(ch.to_uppercase());
                        at_word_start = false;
                    } else {
                        result.extend(ch.to_lowercase());
                    }
                } else {
                    result.push(ch);
                    at_word_start = true;
                }
            }
            result
        }
        _ => {
            let words = split_identifier_words(text);
            if words.is_empty() {
                return text.to_owned();
            }
            let lower: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
            match kind {
                CaseTransform::Snake => lower.join("_"),
                CaseTransform::Constant => words
                    .iter()
                    .map(|word| word.to_uppercase())
                    .collect::<Vec<_>>()
                    .join("_"),
                CaseTransform::Kebab => lower.join("-"),
                CaseTransform::Camel => {
                    let mut result = lower[0].clone();
                    for word in &lower[1..] {
                        result.push_str(&capitalize_word(word));
                    }
                    result
                }
                CaseTransform::Pascal => words
                    .iter()
                    .map(|word| capitalize_word(word))
                    .collect::<Vec<_>>()
                    .join(""),
                _ => text.to_owned(),
            }
        }
    }
}

pub(crate) fn apply_case_transform(text: &str, kind: CaseTransform) -> String {
    if !text.contains('\n') {
        return transform_single_line(text, kind);
    }
    text.split('\n')
        .map(|line| transform_single_line(line, kind))
        .collect::<Vec<_>>()
        .join("\n")
}
