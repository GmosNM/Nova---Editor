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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CommentSyntax {
    pub language: &'static str,
    pub line: Option<&'static str>,
    pub block: Option<(&'static str, &'static str)>,
}

pub(crate) fn comment_syntax_for_path(path: Option<&Path>) -> CommentSyntax {
    let extension = path
        .and_then(|path| path.extension())
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("rs") => CommentSyntax {
            language: "Rust",
            line: Some("//"),
            block: Some(("/*", "*/")),
        },
        Some("py" | "pyi") => CommentSyntax {
            language: "Python",
            line: Some("#"),
            block: None,
        },
        Some("sh" | "bash" | "zsh" | "fish" | "yml" | "yaml" | "toml" | "rb") => CommentSyntax {
            language: "Shell/config",
            line: Some("#"),
            block: None,
        },
        Some("sql") => CommentSyntax {
            language: "SQL",
            line: Some("--"),
            block: Some(("/*", "*/")),
        },
        Some("html" | "htm" | "xml" | "svg" | "xhtml" | "vue") => CommentSyntax {
            language: "Markup",
            line: None,
            block: Some(("<!--", "-->")),
        },
        Some("css" | "scss" | "less") => CommentSyntax {
            language: "CSS",
            line: Some("//"),
            block: Some(("/*", "*/")),
        },
        Some("lua") => CommentSyntax {
            language: "Lua",
            line: Some("--"),
            block: Some(("--[[", "]]")),
        },
        Some("hs" | "lhs") => CommentSyntax {
            language: "Haskell",
            line: Some("--"),
            block: Some(("{-", "-}")),
        },
        Some("tex") => CommentSyntax {
            language: "TeX",
            line: Some("%"),
            block: None,
        },
        Some("ini" | "cfg") => CommentSyntax {
            language: "INI",
            line: Some(";"),
            block: None,
        },
        Some("js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "c" | "h" | "cc" | "cpp" | "cxx"
        | "hpp" | "java" | "csharp" | "cs" | "go" | "kt" | "kts" | "swift" | "php" | "scala"
        | "dart" | "zig") => CommentSyntax {
            language: "C-style",
            line: Some("//"),
            block: Some(("/*", "*/")),
        },
        Some("json" | "jsonc") => CommentSyntax {
            language: "JSON",
            line: None,
            block: Some(("/*", "*/")),
        },
        _ => CommentSyntax {
            language: "Default",
            line: Some("//"),
            block: Some(("/*", "*/")),
        },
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

fn word_bounds_in_line(line: &str, col: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let col = col.min(chars.len());
    let mut start = col;
    let mut end = col;
    while start > 0 && is_identifier_char(chars[start - 1]) {
        start -= 1;
    }
    while end < chars.len() && is_identifier_char(chars[end]) {
        end += 1;
    }
    if start == end && col < chars.len() && is_identifier_char(chars[col]) {
        end = col + 1;
    }
    if start == end {
        // Also handle cursor placed on the character itself at the end of a word.
        if col > 0 && is_identifier_char(chars[col - 1]) {
            let mut left = col;
            while left > 0 && is_identifier_char(chars[left - 1]) {
                left -= 1;
            }
            let mut right = col;
            while right < chars.len() && is_identifier_char(chars[right]) {
                right += 1;
            }
            return Some((left, right));
        }
        return None;
    }
    // Favor the word immediately to the left when the cursor sits between two words.
    if start == col && col > 0 && is_identifier_char(chars[col - 1]) {
        let mut left = col;
        while left > 0 && is_identifier_char(chars[left - 1]) {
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
        word_bounds_in_line(&self.lines[self.row], col).map(|(start, end)| {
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
            if first.start != first.end {
                self.selection_anchor = Some(first.start);
                self.row = first.end.row;
                self.col = first.end.col;
            } else {
                self.selection_anchor = None;
                self.row = first.start.row;
                self.col = first.start.col;
            }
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

    pub(super) fn jump_snippet_stop(&mut self, forward: bool) -> bool {
        let (next, stop) = {
            let Some(active) = self.active_snippet.as_ref() else {
                return false;
            };
            if active.stops.is_empty() {
                self.active_snippet = None;
                return false;
            }
            let next = if forward {
                active.current + 1
            } else {
                active.current.saturating_sub(1)
            };
            if next >= active.stops.len() {
                self.active_snippet = None;
                self.selection_anchor = None;
                self.status = "Snippet finished".to_owned();
                return true;
            }
            (next, active.stops[next])
        };
        if let Some(active) = self.active_snippet.as_mut() {
            active.current = next;
        }
        self.lsp.close_completion();
        if stop.start == stop.end {
            self.selection_anchor = None;
            self.row = stop.start.row;
            self.col = stop.start.col;
        } else {
            self.selection_anchor = Some(stop.start);
            self.row = stop.end.row;
            self.col = stop.end.col;
        }
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.clamp_cursor();
        self.cursor_follow_pending = true;
        true
    }

    pub(super) fn cancel_snippet(&mut self) {
        self.active_snippet = None;
    }

    pub(super) fn sync_active_snippet(&mut self) {
        if self.active_snippet.is_none() {
            return;
        }
        let doc_id = self.recovery_name.clone();
        if self
            .active_snippet
            .as_ref()
            .is_some_and(|active| active.doc_id != doc_id)
        {
            self.active_snippet = None;
            return;
        }
        let new_text = self.lines.join("\n");
        if self
            .active_snippet
            .as_ref()
            .is_some_and(|active| active.last_text == new_text)
        {
            return;
        }
        let Some(active) = self.active_snippet.as_mut() else {
            return;
        };
        let old_chars: Vec<char> = active.last_text.chars().collect();
        let new_chars: Vec<char> = new_text.chars().collect();
        let mut prefix = 0usize;
        let common = old_chars.len().min(new_chars.len());
        while prefix < common && old_chars[prefix] == new_chars[prefix] {
            prefix += 1;
        }
        let mut suffix = 0usize;
        while suffix < old_chars.len() - prefix
            && suffix < new_chars.len() - prefix
            && old_chars[old_chars.len() - 1 - suffix] == new_chars[new_chars.len() - 1 - suffix]
        {
            suffix += 1;
        }
        let old_end = old_chars.len() - suffix;
        let new_end = new_chars.len() - suffix;
        let map_offset = |offset: usize| -> usize {
            if offset <= prefix {
                offset
            } else if offset >= old_end {
                new_end + (offset - old_end)
            } else {
                new_end
            }
        };
        for stop in &mut active.stops {
            let start = map_offset(offset_of_position_in_text(&active.last_text, stop.start));
            let end = map_offset(offset_of_position_in_text(&active.last_text, stop.end));
            stop.start = position_of_offset_in_text(&new_text, start);
            stop.end = position_of_offset_in_text(&new_text, end.max(start));
        }
        active.last_text = new_text;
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
        let indent_size = self.config.indent_size.clamp(1, 8);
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
        if self.line_ending == ending {
            self.status = match ending {
                LineEnding::Lf => "Line endings are already LF".to_owned(),
                LineEnding::CrLf => "Line endings are already CRLF".to_owned(),
            };
            return;
        }
        self.line_ending = ending;
        self.undo_group_active = false;
        self.changed();
        self.status = match ending {
            LineEnding::Lf => "Converted line endings to LF".to_owned(),
            LineEnding::CrLf => "Converted line endings to CRLF".to_owned(),
        };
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
        comment_syntax_for_path(self.file.as_deref())
    }

    pub(super) fn toggle_comment(&mut self) {
        let metadata = self.comment_metadata();
        let Some(marker) = metadata.line else {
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
        let Some((open_marker, close_marker)) = metadata.block else {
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
