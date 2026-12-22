use super::*;

pub(super) fn clamp_document_cursor(document: &mut Document) {
    document.row = document.row.min(document.lines.len().saturating_sub(1));
    document.col = grapheme_boundary_at_or_before(&document.lines[document.row], document.col);
    if document.mode == Mode::Normal && !document.lines[document.row].is_empty() {
        document.col = document
            .col
            .min(last_grapheme_col(&document.lines[document.row]));
    }
    let row = document.row;
    let col = document.col;
    let mode = document.mode;
    document.extra_cursors.retain_mut(|cursor| {
        cursor.row = cursor.row.min(document.lines.len().saturating_sub(1));
        cursor.col = grapheme_boundary_at_or_before(&document.lines[cursor.row], cursor.col);
        if mode == Mode::Normal && !document.lines[cursor.row].is_empty() {
            cursor.col = cursor
                .col
                .min(last_grapheme_col(&document.lines[cursor.row]));
        }
        *cursor != CursorPosition { row, col }
    });
    document.extra_cursors.sort();
    document.extra_cursors.dedup();
    let line_count = document.lines.len();
    document.extra_selections.retain_mut(|(start, end)| {
        for position in [&mut *start, &mut *end] {
            position.row = position.row.min(line_count.saturating_sub(1));
            position.col = grapheme_boundary_at_or_before(
                &document.lines[position.row],
                position.col,
            );
        }
        if start > end {
            std::mem::swap(start, end);
        }
        start != end
    });
    document.extra_selections.sort();
    document.extra_selections.dedup();
}

pub(super) struct CursorEdit {
    pub start: CursorPosition,
    pub end: CursorPosition,
    pub text: String,
    pub primary: bool,
}

pub(super) fn normalized_cursor_position(
    position: CursorPosition,
    lines: &[String],
    mode: Mode,
) -> CursorPosition {
    if lines.is_empty() {
        return CursorPosition { row: 0, col: 0 };
    }
    let row = position.row.min(lines.len() - 1);
    let mut col = grapheme_boundary_at_or_before(&lines[row], position.col);
    if mode == Mode::Normal && !lines[row].is_empty() {
        col = col.min(last_grapheme_col(&lines[row]));
    }
    CursorPosition { row, col }
}

fn step_cursor_position(
    position: CursorPosition,
    key: Key,
    lines: &[String],
    mode: Mode,
) -> CursorPosition {
    let mut position = normalized_cursor_position(position, lines, mode);
    match key {
        Key::ArrowLeft => {
            if position.col > 0 {
                position.col = previous_grapheme_col(&lines[position.row], position.col);
            } else if position.row > 0 {
                position.row -= 1;
                position.col = if mode == Mode::Normal {
                    last_grapheme_col(&lines[position.row])
                } else {
                    lines[position.row].chars().count()
                };
            }
        }
        Key::ArrowRight => {
            let len = lines[position.row].chars().count();
            let next = next_grapheme_col(&lines[position.row], position.col);
            let advance = if mode == Mode::Normal {
                next < len
            } else {
                position.col < len
            };
            if advance {
                position.col = next;
            } else if position.row + 1 < lines.len() {
                position.row += 1;
                position.col = 0;
            }
        }
        Key::ArrowUp => {
            position.row = position.row.saturating_sub(1);
        }
        Key::ArrowDown => {
            position.row = (position.row + 1).min(lines.len().saturating_sub(1));
        }
        Key::Home => position.col = 0,
        Key::End => {
            position.col = lines[position.row].chars().count();
            if mode == Mode::Normal {
                position.col = position.col.saturating_sub(1);
            }
        }
        _ => {}
    }
    normalized_cursor_position(position, lines, mode)
}

pub(super) fn byte_offset_at_col(line: &str, col: usize) -> usize {
    line.char_indices()
        .nth(col)
        .map_or(line.len(), |(index, _)| index)
}

pub(super) fn splice_text_at(
    lines: &mut Vec<String>,
    start: CursorPosition,
    end: CursorPosition,
    text: &str,
) -> CursorPosition {
    if lines.is_empty() {
        lines.push(String::new());
    }
    let start_row = start.row.min(lines.len() - 1);
    let end_row = end.row.min(lines.len() - 1).max(start_row);
    let start_byte = byte_offset_at_col(&lines[start_row], start.col);
    let end_byte = byte_offset_at_col(&lines[end_row], end.col);
    let prefix = lines[start_row][..start_byte].to_owned();
    let suffix = lines[end_row][end_byte..].to_owned();
    let parts: Vec<&str> = text.split('\n').collect();
    let mut replacement: Vec<String> = parts.iter().map(|line| (*line).to_owned()).collect();
    replacement[0].insert_str(0, &prefix);
    let last = replacement.len() - 1;
    replacement[last].push_str(&suffix);
    let row = start_row + last;
    let col = if last == 0 {
        start.col + parts[0].chars().count()
    } else {
        parts[last].chars().count()
    };
    lines.splice(start_row..=end_row, replacement);
    CursorPosition { row, col }
}

pub(super) fn apply_cursor_edits(
    lines: &mut Vec<String>,
    mut edits: Vec<CursorEdit>,
) -> (Option<CursorPosition>, Vec<CursorPosition>) {
    edits.sort_by(|left, right| {
        (left.start.row, left.start.col).cmp(&(right.start.row, right.start.col))
    });
    let mut line_shift: isize = 0;
    let mut boundary_orig_row = usize::MAX;
    let mut boundary_current_row = 0usize;
    let mut col_delta: isize = 0;
    let mut primary_result = None;
    let mut extras = Vec::new();
    let mut last_end: Option<CursorPosition> = None;
    for edit in edits {
        if last_end.is_some_and(|end| edit.start < end) {
            continue;
        }
        if last_end == Some(edit.start)
            && edit.start == edit.end
            && last_end == Some(edit.end)
            && boundary_orig_row == edit.start.row
        {
            continue;
        }
        let map = |position: CursorPosition| -> CursorPosition {
            if position.row == boundary_orig_row {
                CursorPosition {
                    row: boundary_current_row,
                    col: (position.col as isize + col_delta).max(0) as usize,
                }
            } else if position.row > boundary_orig_row {
                CursorPosition {
                    row: position.row.saturating_add_signed(line_shift),
                    col: position.col,
                }
            } else {
                position
            }
        };
        let start = map(edit.start);
        let end = map(edit.end);
        let result = splice_text_at(lines, start, end, &edit.text);
        line_shift = result.row as isize - edit.end.row as isize;
        boundary_orig_row = edit.end.row;
        boundary_current_row = result.row;
        col_delta = result.col as isize - edit.end.col as isize;
        if edit.primary {
            primary_result = Some(result);
        } else {
            extras.push(result);
        }
        last_end = Some(edit.end);
    }
    (primary_result, extras)
}

impl EditorApp {
    pub(super) fn line_len(&self, row: usize) -> usize {
        self.lines[row].chars().count()
    }

    pub(super) fn cursor_position(&self) -> CursorPosition {
        CursorPosition {
            row: self.row,
            col: self.col,
        }
    }

    pub(super) fn selection_range(&self) -> Option<(CursorPosition, CursorPosition)> {
        let anchor = self.selection_anchor?;
        let cursor = self.cursor_position();
        if anchor == cursor {
            None
        } else if anchor < cursor {
            Some((anchor, cursor))
        } else {
            Some((cursor, anchor))
        }
    }

    pub(super) fn visual_line_range(&self) -> Option<(usize, usize)> {
        if self.mode != Mode::VisualLine {
            return None;
        }
        let anchor_row = self.selection_anchor?.row;
        Some((anchor_row.min(self.row), anchor_row.max(self.row)))
    }

    pub(super) fn selected_line_range(&self) -> (usize, usize) {
        self.visual_line_range()
            .or_else(|| {
                self.selection_range()
                    .map(|(start, end)| (start.row, end.row))
            })
            .unwrap_or((self.row, self.row))
    }

    pub(super) fn selection_text_range(&self, start: CursorPosition, end: CursorPosition) -> String {
        let start_byte = self.byte_index(start.row, start.col);
        let end_byte = self.byte_index(end.row, end.col);
        if start.row == end.row {
            return self.lines[start.row][start_byte..end_byte].to_owned();
        }
        let mut text = String::new();
        text.push_str(&self.lines[start.row][start_byte..]);
        for row in start.row + 1..end.row {
            text.push('\n');
            text.push_str(&self.lines[row]);
        }
        text.push('\n');
        text.push_str(&self.lines[end.row][..end_byte]);
        text
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        if self.box_selection.is_some() {
            return self.box_selected_text();
        }
        if let Some((start, end)) = self.visual_line_range() {
            return Some(self.lines[start..=end].join("\n"));
        }
        let primary = self.selection_range()?;
        let mut texts = vec![self.selection_text_range(primary.0, primary.1)];
        for &(start, end) in &self.extra_selections {
            texts.push(self.selection_text_range(start, end));
        }
        Some(texts.join("\n"))
    }

    pub(super) fn cut_selection(&mut self) -> Option<String> {
        if self.box_selection.is_some() {
            let text = self.box_selected_text();
            self.edit_box_selection(None);
            if let Some(text) = text.as_ref() {
                self.yank = text.clone();
            }
            return text;
        }
        if !self.extra_selections.is_empty() {
            let text = self.selected_text()?;
            self.record_undo();
            self.delete_multi_selections();
            self.undo_group_active = false;
            self.changed();
            self.yank = text.clone();
            return Some(text);
        }
        if let Some((start, end)) = self.visual_line_range() {
            self.record_undo();
            let text = self.lines[start..=end].join("\n");
            self.yank = text.clone();
            self.lines.drain(start..=end);
            if self.lines.is_empty() {
                self.lines.push(String::new());
            }
            self.row = start.min(self.lines.len() - 1);
            self.col = 0;
            self.selection_anchor = None;
            self.mode = Mode::Normal;
            self.clamp_cursor();
            self.changed();
            return Some(text);
        }
        let text = self.selected_text()?;
        if self.selection_range().is_some() {
            self.record_undo();
            self.remove_selection();
            self.changed();
            return Some(text);
        }
        None
    }

    pub(super) fn add_extra_cursor(&mut self, position: CursorPosition) {
        self.selection_history.clear();
        let primary = self.cursor_position();
        if position == primary || self.extra_cursors.contains(&position) {
            return;
        }
        self.extra_cursors.push(position);
        self.extra_cursors.sort();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = None;
    }

    pub(super) fn add_cursor_vertical(&mut self, delta: isize) {
        let mut base = self.cursor_position();
        for _ in 0..64 {
            let row = base.row.saturating_add_signed(delta);
            if row == base.row || row >= self.lines.len() {
                return;
            }
            let candidate = normalized_cursor_position(
                CursorPosition {
                    row,
                    col: base.col,
                },
                &self.lines,
                self.mode,
            );
            if candidate != self.cursor_position() && !self.extra_cursors.contains(&candidate) {
                self.add_extra_cursor(candidate);
                return;
            }
            base = candidate;
        }
    }

    pub(super) fn clear_extra_cursors(&mut self) {
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
    }

    pub(super) fn insert_text_at_cursors(&mut self, text: &str) {
        if self.extra_cursors.is_empty() {
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut edits = Vec::new();
        let selection = self.selection_range();
        let (primary_start, primary_end) = selection.unwrap_or((self.cursor_position(), self.cursor_position()));
        edits.push(CursorEdit {
            start: primary_start,
            end: primary_end,
            text: normalized.clone(),
            primary: true,
        });
        for &position in &self.extra_cursors {
            edits.push(CursorEdit {
                start: position,
                end: position,
                text: normalized.clone(),
                primary: false,
            });
        }
        self.record_undo();
        let (primary, extras) = apply_cursor_edits(&mut self.lines, edits);
        if let Some(primary) = primary {
            self.row = primary.row;
            self.col = primary.col;
        }
        self.extra_cursors = extras;
        self.selection_anchor = None;
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn backspace_at_cursors(&mut self) {
        if self.extra_cursors.is_empty() {
            return;
        }
        let mut positions = self.extra_cursors.clone();
        positions.push(self.cursor_position());
        positions.sort();
        positions.dedup();
        let selection = self.selection_range();
        let mut edits = Vec::new();
        for position in positions {
            let primary = position == self.cursor_position();
            if primary
                && let Some((start, end)) = selection
            {
                edits.push(CursorEdit {
                    start,
                    end,
                    text: String::new(),
                    primary: true,
                });
                continue;
            }
            if position.col > 0 {
                let previous = previous_grapheme_col(&self.lines[position.row], position.col);
                edits.push(CursorEdit {
                    start: CursorPosition {
                        row: position.row,
                        col: previous,
                    },
                    end: position,
                    text: String::new(),
                    primary,
                });
            } else if position.row > 0 {
                let previous_row = position.row - 1;
                let previous_len = self.lines[previous_row].chars().count();
                edits.push(CursorEdit {
                    start: CursorPosition {
                        row: previous_row,
                        col: previous_len,
                    },
                    end: position,
                    text: String::new(),
                    primary,
                });
            } else {
                edits.push(CursorEdit {
                    start: position,
                    end: position,
                    text: String::new(),
                    primary,
                });
            }
        }
        let (primary, extras) = apply_cursor_edits(&mut self.lines, edits);
        if let Some(primary) = primary {
            self.row = primary.row;
            self.col = primary.col;
        }
        self.extra_cursors = extras;
        self.selection_anchor = None;
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn delete_at_cursors(&mut self) {
        if self.extra_cursors.is_empty() {
            return;
        }
        let mut positions = self.extra_cursors.clone();
        positions.push(self.cursor_position());
        positions.sort();
        positions.dedup();
        let selection = self.selection_range();
        let mut edits = Vec::new();
        for position in positions {
            let primary = position == self.cursor_position();
            if primary
                && let Some((start, end)) = selection
            {
                edits.push(CursorEdit {
                    start,
                    end,
                    text: String::new(),
                    primary: true,
                });
                continue;
            }
            let len = self.lines[position.row].chars().count();
            if position.col < len {
                let next = next_grapheme_col(&self.lines[position.row], position.col);
                edits.push(CursorEdit {
                    start: position,
                    end: CursorPosition {
                        row: position.row,
                        col: next,
                    },
                    text: String::new(),
                    primary,
                });
            } else if position.row + 1 < self.lines.len() {
                edits.push(CursorEdit {
                    start: position,
                    end: CursorPosition {
                        row: position.row + 1,
                        col: 0,
                    },
                    text: String::new(),
                    primary,
                });
            } else {
                edits.push(CursorEdit {
                    start: position,
                    end: position,
                    text: String::new(),
                    primary,
                });
            }
        }
        let (primary, extras) = apply_cursor_edits(&mut self.lines, edits);
        if let Some(primary) = primary {
            self.row = primary.row;
            self.col = primary.col;
        }
        self.extra_cursors = extras;
        self.selection_anchor = None;
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn duplicate_lines(&mut self, down: bool) {
        let (start, end) = self.selected_line_range();
        let copies = self.lines[start..=end].to_vec();
        let count = copies.len();
        self.record_undo();
        let insert_at = if down { end + 1 } else { start };
        self.lines.splice(insert_at..insert_at, copies);
        if down {
            self.row = self.row.saturating_add(count);
            if let Some(anchor) = self.selection_anchor.as_mut() {
                anchor.row = anchor.row.saturating_add(count);
            }
        }
        self.extra_cursors.clear();
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn move_selected_lines(&mut self, delta: isize) {
        let (start, end) = self.selected_line_range();
        let len = self.lines.len();
        if len < 2 || (delta < 0 && start == 0) || (delta > 0 && end + 1 >= len) {
            return;
        }
        self.record_undo();
        let count = end - start + 1;
        let moved: Vec<String> = self.lines.drain(start..=end).collect();
        let insert_at = if delta < 0 {
            start - 1
        } else {
            (end + 2).saturating_sub(count).min(self.lines.len())
        };
        self.lines.splice(insert_at..insert_at, moved);
        let shift = if delta < 0 { -1 } else { 1 };
        self.row = self.row.saturating_add_signed(shift);
        if let Some(anchor) = self.selection_anchor.as_mut() {
            anchor.row = anchor.row.saturating_add_signed(shift);
        }
        self.extra_cursors.clear();
        self.undo_group_active = false;
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn select_all(&mut self) {
        self.selection_history.clear();
        self.lsp.close_completion();
        self.cancel_snippet();
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.selection_anchor = Some(CursorPosition { row: 0, col: 0 });
        self.row = self.lines.len().saturating_sub(1);
        self.col = self.line_len(self.row);
        if self.mode == Mode::Normal && self.lines.len() == 1 && self.col == 0 {
            self.selection_anchor = None;
        }
        self.cursor_follow_pending = true;
    }

    pub(super) fn paste_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.mode == Mode::Command {
            self.command.push_str(&normalized);
            return;
        }
        if self.box_selection.is_some() {
            self.edit_box_selection(Some(&normalized));
            return;
        }
        if !self.extra_selections.is_empty() {
            self.record_undo();
            self.insert_text_multi(&normalized);
            self.undo_group_active = false;
            self.changed();
            return;
        }
        if let Some((start, end)) = self.visual_line_range() {
            self.record_undo();
            self.lines.drain(start..=end);
            if self.lines.is_empty() {
                self.lines.push(String::new());
            }
            let insert_row = start.min(self.lines.len());
            let parts: Vec<String> = normalized.split('\n').map(str::to_owned).collect();
            let last_len = parts.last().map_or(0, |line| line.chars().count());
            let count = parts.len();
            self.lines.splice(insert_row..insert_row, parts);
            self.row = (insert_row + count - 1).min(self.lines.len() - 1);
            self.col = last_len;
            self.selection_anchor = None;
            self.mode = Mode::Normal;
            self.clamp_cursor();
            self.changed();
            return;
        }
        let cursor = self.cursor_position();
        let (start, end) = self.selection_range().unwrap_or((cursor, cursor));
        if self.mode != Mode::Insert {
            self.mode = Mode::Insert;
        }
        self.record_undo();
        self.replace_lsp_range(start, end, &normalized);
        self.changed();
    }

    pub(super) fn change_selected_indent(&mut self, dedent: bool) {
        let (start, end) = self.selected_line_range();
        let anchor = self.selection_anchor;
        let indent_size = self.active_tab_size().clamp(1, 8);
        let profile = self.language_profile_for_path(self.file.as_deref());
        let indent = profile.indent_unit(indent_size);
        let indent_width = indent.chars().count();
        let current_delta = if dedent {
            dedent_width(&self.lines[self.row], indent_size)
        } else {
            indent_width
        };
        let removals = (start..=end)
            .map(|row| {
                dedent
                    .then(|| dedent_width(&self.lines[row], indent_size))
                    .unwrap_or(0)
            })
            .collect::<Vec<_>>();
        if dedent && removals.iter().all(|remove| *remove == 0) {
            return;
        }
        self.record_undo();
        for row in start..=end {
            if dedent {
                let remove = removals[row - start];
                if remove > 0 {
                    self.lines[row].drain(..remove);
                }
            } else {
                self.lines[row].insert_str(0, &indent);
            }
        }
        self.col = if dedent {
            self.col.saturating_sub(current_delta)
        } else {
            self.col + indent_width
        };
        self.selection_anchor = anchor.map(|position| {
            let delta = if dedent {
                if (start..=end).contains(&position.row) {
                    removals[position.row - start]
                } else {
                    0
                }
            } else if (start..=end).contains(&position.row) {
                indent_width
            } else {
                0
            };
            CursorPosition {
                row: position.row,
                col: if dedent {
                    position.col.saturating_sub(delta)
                } else {
                    position.col + delta
                },
            }
        });
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn remove_selection(&mut self) -> bool {
        self.selection_history.clear();
        let Some((start, end)) = self.selection_range() else {
            self.selection_anchor = None;
            return false;
        };
        let start_byte = self.byte_index(start.row, start.col);
        let end_byte = self.byte_index(end.row, end.col);
        let prefix = self.lines[start.row][..start_byte].to_owned();
        let suffix = self.lines[end.row][end_byte..].to_owned();
        self.lines.drain(start.row..=end.row);
        self.lines.insert(start.row, prefix + &suffix);
        self.row = start.row;
        self.col = start.col;
        self.selection_anchor = None;
        self.extra_selections.clear();
        self.box_selection = None;
        self.clamp_cursor();
        true
    }

    pub(super) fn byte_index(&self, row: usize, col: usize) -> usize {
        self.lines[row]
            .char_indices()
            .nth(col)
            .map(|(index, _)| index)
            .unwrap_or(self.lines[row].len())
    }

    pub(super) fn clamp_cursor(&mut self) {
        clamp_document_cursor(self.tabs.active_mut());
    }

    pub(super) fn insert_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.mode == Mode::Insert && self.box_selection.is_some() {
            self.edit_box_selection(Some(text));
            return;
        }
        if self.mode == Mode::Insert && !self.extra_selections.is_empty() {
            self.record_undo();
            self.insert_text_multi(text);
            self.undo_group_active = false;
            self.changed();
            return;
        }
        if !self.extra_cursors.is_empty() && self.mode == Mode::Insert {
            self.insert_text_at_cursors(text);
            return;
        }
        if self.mode == Mode::Insert
            && text.chars().count() == 1
            && self.selection_range().is_none()
        {
            let ch = text.chars().next().unwrap();
            let profile = self.language_profile_for_path(self.file.as_deref());
            let closing = profile.closing_for(ch);
            if let Some(closing) = closing {
                self.record_undo();
                let index = self.byte_index(self.row, self.col);
                let row = self.row;
                self.lines[row].insert(index, ch);
                self.lines[row].insert(index + ch.len_utf8(), closing);
                self.col += 1;
                self.changed();
                return;
            }
            if matches!(ch, ')' | ']' | '}') && profile.is_closing(ch) {
                let current = self.byte_index(self.row, self.col);
                if self.lines[self.row][current..].starts_with(ch) {
                    self.col += 1;
                    return;
                }
            }
        }
        self.record_undo();
        self.remove_selection();
        for ch in text.chars() {
            match ch {
                '\r' => {}
                '\n' => self.insert_newline(),
                ch => {
                    let index = self.byte_index(self.row, self.col);
                    let row = self.row;
                    self.lines[row].insert(index, ch);
                    self.col += 1;
                }
            }
        }
        self.changed();
    }

    pub(super) fn insert_newline(&mut self) {
        let base_indent: String = self.lines[self.row]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        let index = self.byte_index(self.row, self.col);
        let profile = self.language_profile_for_path(self.file.as_deref());
        let (opens_block, closes_block) =
            profile.newline_indent(&self.lines[self.row][..index], &self.lines[self.row][index..]);
        let mut indent = base_indent.clone();
        let indent_unit = profile.indent_unit(self.active_tab_size());
        if opens_block {
            indent.push_str(&indent_unit);
        }
        if closes_block && !opens_block && indent.ends_with(&indent_unit) {
            indent.truncate(indent.len() - indent_unit.len());
        }
        let row = self.row;
        let remainder = self.lines[row].split_off(index);
        let next_row = row + 1;
        if opens_block && closes_block {
            self.lines.insert(next_row, indent.clone());
            self.lines
                .insert(next_row + 1, format!("{base_indent}{remainder}"));
            self.row = next_row;
            self.col = indent.chars().count();
            return;
        }
        self.lines.insert(next_row, format!("{indent}{remainder}"));
        self.row = next_row;
        self.col = indent.chars().count();
    }

    pub(super) fn backspace(&mut self) {
        if self.box_selection.is_some() {
            self.edit_box_selection(None);
            return;
        }
        if !self.extra_selections.is_empty() {
            self.record_undo();
            self.delete_multi_selections();
            self.undo_group_active = false;
            self.changed();
            return;
        }
        if !self.extra_cursors.is_empty() {
            self.backspace_at_cursors();
            return;
        }
        if self.selection_range().is_some() {
            self.remove_selection();
            self.changed();
            return;
        }
        if self.col > 0 {
            let current_byte = self.byte_index(self.row, self.col);
            let prefix = &self.lines[self.row][..current_byte];
            if prefix.chars().all(|ch| ch == ' ' || ch == '\t') {
                let indent_size = self.active_tab_size().clamp(1, 8);
                let trailing_indent = prefix
                    .chars()
                    .rev()
                    .take_while(|ch| *ch == ' ' || *ch == '\t')
                    .count();
                if trailing_indent > 0 {
                    let remove_chars = if prefix.ends_with('\t') {
                        1
                    } else {
                        trailing_indent.min(indent_size)
                    };
                    let new_col = self.col.saturating_sub(remove_chars);
                    let start = self.byte_index(self.row, new_col);
                    let row = self.row;
                    self.lines[row].replace_range(start..current_byte, "");
                    self.col = new_col;
                    self.changed();
                    return;
                }
            }
            let previous_col = previous_grapheme_col(&self.lines[self.row], self.col);
            let start = self.byte_index(self.row, previous_col);
            let end = self.byte_index(self.row, self.col);
            let row = self.row;
            self.lines[row].replace_range(start..end, "");
            self.col = previous_col;
        } else if self.row > 0 {
            let row = self.row;
            let previous_row = row - 1;
            let removed = self.lines.remove(row);
            self.row = previous_row;
            self.col = self.line_len(self.row);
            self.lines[previous_row].push_str(&removed);
        } else {
            return;
        }
        self.changed();
    }

    pub(super) fn delete_char(&mut self) {
        if self.box_selection.is_some() {
            self.edit_box_selection(None);
            return;
        }
        if !self.extra_selections.is_empty() {
            self.record_undo();
            self.delete_multi_selections();
            self.undo_group_active = false;
            self.changed();
            return;
        }
        if !self.extra_cursors.is_empty() {
            self.delete_at_cursors();
            return;
        }
        if self.selection_range().is_some() {
            self.remove_selection();
            self.changed();
            return;
        }
        if self.col >= self.line_len(self.row) {
            return;
        }
        let next_col = next_grapheme_col(&self.lines[self.row], self.col);
        let start = self.byte_index(self.row, self.col);
        let end = self.byte_index(self.row, next_col);
        let row = self.row;
        self.lines[row].replace_range(start..end, "");
        self.changed();
        self.clamp_cursor();
    }

    pub(super) fn delete_line(&mut self) {
        self.record_undo();
        self.selection_anchor = None;
        let row = self.row;
        self.yank = self.lines.remove(row);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn delete_visual_lines(&mut self) {
        let Some((start, end)) = self.visual_line_range() else {
            return;
        };
        self.record_undo();
        self.yank = self.lines[start..=end].join("\n");
        self.lines.drain(start..=end);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.row = start.min(self.lines.len() - 1);
        self.col = 0;
        self.selection_anchor = None;
        self.mode = Mode::Normal;
        self.clamp_cursor();
        self.changed();
    }

    pub(super) fn yank_visual_lines(&mut self) {
        let Some((start, end)) = self.visual_line_range() else {
            return;
        };
        self.yank = self.lines[start..=end].join("\n");
        self.selection_anchor = None;
        self.mode = Mode::Normal;
        self.status = format!("Yanked {} line(s)", end - start + 1);
    }

    pub(super) fn move_horizontal(&mut self, delta: isize) {
        for _ in 0..delta.unsigned_abs() {
            self.col = if delta < 0 {
                previous_grapheme_col(&self.lines[self.row], self.col)
            } else {
                next_grapheme_col(&self.lines[self.row], self.col)
            };
        }
        self.clamp_cursor();
    }

    #[cfg(test)]
    pub(super) fn move_arrow_horizontal(&mut self, delta: isize) {
        if delta < 0 {
            if self.col > 0 {
                self.col = previous_grapheme_col(&self.lines[self.row], self.col);
            } else if self.row > 0 {
                self.row -= 1;
                let len = self.line_len(self.row);
                self.col = if self.mode == Mode::Normal {
                    last_grapheme_col(&self.lines[self.row])
                } else {
                    len
                };
            }
        } else {
            let len = self.line_len(self.row);
            let next_col = next_grapheme_col(&self.lines[self.row], self.col);
            let can_advance_on_line = if self.mode == Mode::Normal {
                next_col < len
            } else {
                self.col < len
            };
            if can_advance_on_line {
                self.col = next_col;
            } else if self.row + 1 < self.lines.len() {
                self.row += 1;
                self.col = 0;
            }
        }
        self.clamp_cursor();
    }

    pub(super) fn move_vertical(&mut self, delta: isize) {
        self.row = self
            .row
            .saturating_add_signed(delta)
            .min(self.lines.len().saturating_sub(1));
        self.clamp_cursor();
    }

    #[cfg(test)]
    pub(super) fn move_caret(&mut self, key: Key, extend_selection: bool) {
        self.move_caret_with_modifiers(key, egui::Modifiers::NONE, extend_selection);
    }

    pub(super) fn move_caret_with_modifiers(
        &mut self,
        key: Key,
        modifiers: egui::Modifiers,
        extend_selection: bool,
    ) {
        if self.box_selection.is_some() {
            self.box_selection = None;
        }
        self.extra_selections.clear();
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor_position());
            }
        } else {
            self.selection_anchor = None;
        }

        let document_jump = modifiers.ctrl
            && !modifiers.alt
            && matches!(key, Key::Home | Key::End);
        let (position, extras) = if document_jump {
            let row = if key == Key::Home {
                0
            } else {
                self.lines.len().saturating_sub(1)
            };
            let position = normalized_cursor_position(
                CursorPosition {
                    row,
                    col: if key == Key::Home {
                        0
                    } else {
                        self.lines[row].chars().count()
                    },
                },
                &self.lines,
                self.mode,
            );
            (position, vec![position; self.extra_cursors.len()])
        } else {
            let position = step_cursor_position(
                self.cursor_position(),
                key,
                &self.lines,
                self.mode,
            );
            let extras = self
                .extra_cursors
                .iter()
                .map(|position| step_cursor_position(*position, key, &self.lines, self.mode))
                .collect();
            (position, extras)
        };
        self.row = position.row;
        self.col = position.col;
        self.extra_cursors = extras;
        self.clamp_cursor();
        if self.selection_anchor == Some(self.cursor_position()) {
            self.selection_anchor = None;
        }
    }

    pub(super) fn move_word(&mut self, forward: bool) {
        let profile = self.language_profile_for_path(self.file.as_deref());
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        if forward {
            let mut index = self.col;
            while index < chars.len() && profile.is_word_char(chars[index]) {
                index += 1;
            }
            while index < chars.len() && !profile.is_word_char(chars[index]) {
                index += 1;
            }
            if index >= chars.len() && self.row + 1 < self.lines.len() {
                self.row += 1;
                self.col = 0;
            } else {
                self.col = index.min(chars.len().saturating_sub(1));
            }
        } else {
            let mut index = self.col.saturating_sub(1);
            while index > 0 && !profile.is_word_char(chars[index]) {
                index -= 1;
            }
            while index > 0 && profile.is_word_char(chars[index - 1]) {
                index -= 1;
            }
            self.col = index;
        }
        self.clamp_cursor();
    }

    pub(super) fn open_line(&mut self, above: bool) {
        self.record_undo();
        self.selection_anchor = None;
        let indent: String = self.lines[self.row]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        let target = if above { self.row } else { self.row + 1 };
        self.lines.insert(target, indent.clone());
        self.row = target;
        self.col = indent.chars().count();
        self.mode = Mode::Insert;
        self.undo_group_active = false;
        self.lsp.close_completion();
        self.changed();
    }

    pub(super) fn yank_line(&mut self) {
        self.yank = self.lines[self.row].clone();
        self.status = format!("Yanked line {}", self.row + 1);
    }

    pub(super) fn paste_line(&mut self, above: bool) {
        self.record_undo();
        self.selection_anchor = None;
        let target = if above { self.row } else { self.row + 1 };
        let yank = self.yank.clone();
        self.lines.insert(target, yank);
        self.row = target;
        self.col = 0;
        self.changed();
        self.clamp_cursor();
    }

    pub(super) fn undo(&mut self) {
        if let Some(snapshot) = self.undo.pop() {
            self.history_bytes = self.history_bytes.saturating_sub(snapshot.memory_bytes);
            let current = self.snapshot();
            self.store_history_snapshot(current, false);
            self.lines = snapshot.lines.as_ref().to_vec();
            self.row = snapshot.row;
            self.col = snapshot.col;
            self.selection_anchor = snapshot.selection_anchor;
            self.extra_cursors = snapshot.extra_cursors.clone();
            self.extra_selections = snapshot.extra_selections.clone();
            self.box_selection = snapshot.box_selection;
            self.cancel_snippet();
            self.undo_group_active = false;
            self.changed();
            self.status = "Undo".to_owned();
        }
    }

    pub(super) fn redo(&mut self) {
        if let Some(snapshot) = self.redo.pop() {
            self.history_bytes = self.history_bytes.saturating_sub(snapshot.memory_bytes);
            let current = self.snapshot();
            self.store_history_snapshot(current, true);
            self.lines = snapshot.lines.as_ref().to_vec();
            self.row = snapshot.row;
            self.col = snapshot.col;
            self.selection_anchor = snapshot.selection_anchor;
            self.extra_cursors = snapshot.extra_cursors.clone();
            self.extra_selections = snapshot.extra_selections.clone();
            self.box_selection = snapshot.box_selection;
            self.cancel_snippet();
            self.undo_group_active = false;
            self.changed();
            self.status = "Redo".to_owned();
        }
    }

    pub(super) fn handle_text(&mut self, text: &str) {
        match self.mode {
            Mode::Insert => self.insert_text(text),
            Mode::Command => self.command.push_str(text),
            Mode::Normal => {
                for ch in text.chars() {
                    self.handle_normal_char(ch);
                    self.reveal_folded_cursor();
                }
            }
            Mode::VisualLine => {
                for ch in text.chars() {
                    self.handle_visual_line_char(ch);
                    self.reveal_folded_cursor();
                }
            }
        }
    }

    pub(super) fn handle_normal_char(&mut self, ch: char) {
        if let Some(pending) = self.pending.take() {
            match (pending, ch) {
                (Pending::Delete, 'd') => self.delete_line(),
                (Pending::Yank, 'y') => self.yank_line(),
                (_, _) => {}
            }
            return;
        }
        match ch {
            'i' => {
                self.mode = Mode::Insert;
                self.undo_group_active = false;
                self.lsp.close_completion();
            }
            'a' => {
                if self.col < self.line_len(self.row) {
                    self.col = next_grapheme_col(&self.lines[self.row], self.col);
                }
                self.mode = Mode::Insert;
                self.undo_group_active = false;
                self.lsp.close_completion();
            }
            'o' => self.open_line(false),
            'O' => self.open_line(true),
            'h' => {
                self.selection_anchor = None;
                self.move_horizontal(-1);
            }
            'j' => {
                self.selection_anchor = None;
                self.move_vertical(1);
            }
            'k' => {
                self.selection_anchor = None;
                self.move_vertical(-1);
            }
            'l' => {
                self.selection_anchor = None;
                self.move_horizontal(1);
            }
            'w' => {
                self.selection_anchor = None;
                self.move_word(true);
            }
            'b' => {
                self.selection_anchor = None;
                self.move_word(false);
            }
            '0' => {
                self.selection_anchor = None;
                self.col = 0;
            }
            '$' => {
                self.selection_anchor = None;
                self.col = self.line_len(self.row).saturating_sub(1);
            }
            'x' => {
                if self.selection_range().is_some() {
                    self.record_undo();
                    self.delete_char();
                } else if self.line_len(self.row) == 0 {
                    self.delete_line();
                } else if self.col < self.line_len(self.row) {
                    self.record_undo();
                    self.delete_char();
                }
            }
            'V' => {
                self.mode = Mode::VisualLine;
                self.extra_cursors.clear();
                self.selection_anchor = Some(self.cursor_position());
                self.status = "Visual line selection".to_owned();
            }
            'd' => self.pending = Some(Pending::Delete),
            'y' => self.pending = Some(Pending::Yank),
            'p' => self.paste_line(false),
            'P' => self.paste_line(true),
            ':' => {
                self.mode = Mode::Command;
                self.command.clear();
            }
            'u' => self.undo(),
            _ => {}
        }
    }

    pub(super) fn handle_visual_line_char(&mut self, ch: char) {
        match ch {
            'V' => {
                self.mode = Mode::Normal;
                self.selection_anchor = None;
            }
            'j' => self.move_vertical(1),
            'k' => self.move_vertical(-1),
            'h' => self.move_horizontal(-1),
            'l' => self.move_horizontal(1),
            'd' => self.delete_visual_lines(),
            'y' => self.yank_visual_lines(),
            _ => {}
        }
    }
}
