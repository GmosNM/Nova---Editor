use super::*;

impl EditorApp {
    pub(super) fn wrapped_lines(&self, viewport_width: f32) -> Rc<[WrappedLine]> {
        let char_width = self.editor_char_width();
        if let Some(cache) = self.wrapped_lines_cache.borrow().as_ref()
            && cache.viewport_width == viewport_width
            && cache.char_width == char_width
            && cache.word_wrap == self.word_wrap
        {
            return Rc::clone(&cache.lines);
        }
        let max_columns =
            ((viewport_width - GUTTER_WIDTH - 24.0).max(char_width) / char_width).floor() as usize;
        let mut wrapped = Vec::new();
        let mut hidden_until = None;
        let mut folds = self.function_folds.iter().peekable();
        for (row, line) in self.lines.iter().enumerate() {
            while folds.peek().is_some_and(|fold| fold.start < row) {
                folds.next();
            }
            if hidden_until.is_some_and(|end| row <= end) {
                continue;
            }
            if let Some(fold) = folds.peek()
                && fold.start == row
                && self.folded_functions.contains(&row)
            {
                hidden_until = Some(fold.end);
            }
            let line_len = line.chars().count();
            if !self.word_wrap || line_len == 0 {
                wrapped.push(WrappedLine {
                    row,
                    start_col: 0,
                    end_col: line_len,
                });
                continue;
            }
            let mut graphemes = line.graphemes(true).peekable();
            let mut start_col = 0;
            while graphemes.peek().is_some() {
                let mut width = 0usize;
                let mut end_col = start_col;
                while let Some(grapheme) = graphemes.peek() {
                    let next_width = width.saturating_add(grapheme_width(grapheme));
                    if next_width > max_columns && end_col > start_col {
                        break;
                    }
                    width = next_width;
                    end_col += grapheme.chars().count();
                    graphemes.next();
                    if width > max_columns {
                        break;
                    }
                }
                wrapped.push(WrappedLine {
                    row,
                    start_col,
                    end_col,
                });
                start_col = end_col;
            }
        }
        let wrapped: Rc<[WrappedLine]> = wrapped.into();
        let wrapped_cache = WrappedLinesCache {
            viewport_width,
            char_width,
            word_wrap: self.word_wrap,
            lines: Rc::clone(&wrapped),
        };
        *self.wrapped_lines_cache.borrow_mut() = Some(wrapped_cache);
        wrapped
    }

    pub(super) fn reveal_folded_cursor(&mut self) {
        let start = self
            .selection_anchor
            .map_or(self.row, |anchor| anchor.row.min(self.row));
        let end = self
            .selection_anchor
            .map_or(self.row, |anchor| anchor.row.max(self.row));
        let hidden: Vec<usize> = self
            .function_folds
            .iter()
            .filter(|fold| fold.start < end && start <= fold.end)
            .map(|fold| fold.start)
            .collect();
        let mut changed = false;
        for start in hidden {
            changed |= self.folded_functions.remove(&start);
        }
        if changed {
            self.invalidate_wrapped_lines_cache();
        }
    }

    pub(super) fn toggle_function_fold(&mut self, row: usize) -> bool {
        let Some(fold) = self
            .function_folds
            .iter()
            .find(|fold| fold.start == row)
            .copied()
        else {
            return false;
        };
        if !self.folded_functions.remove(&row) {
            self.folded_functions.insert(row);
            self.selection_anchor = None;
            if self.mode == Mode::VisualLine {
                self.mode = Mode::Normal;
            }
            if self.row > row && self.row <= fold.end {
                self.row = row;
                self.col = 0;
            }
        }
        self.invalidate_wrapped_lines_cache();
        true
    }

    pub(super) fn visual_row_for_cursor(&self, wrapped: &[WrappedLine]) -> usize {
        let last = wrapped.len().saturating_sub(1);
        wrapped
            .iter()
            .position(|segment| {
                segment.row == self.row
                    && (self.col < segment.end_col
                        || (segment.end_col == self.line_len(segment.row)
                            && self.col <= segment.end_col))
            })
            .unwrap_or(last)
    }

    pub(super) fn cursor_from_pointer(&self, pos: Pos2, rect: Rect) -> CursorPosition {
        let top = rect.top() + 12.0;
        let y = (pos.y - top).max(0.0);
        let line_height = self.editor_line_height();
        let wrapped = self.wrapped_lines(rect.width());
        let visual_row = (self.scroll_row + (y / line_height).floor() as usize)
            .min(wrapped.len().saturating_sub(1));
        let segment = wrapped[visual_row];
        let x = (pos.x - rect.left() - GUTTER_WIDTH - 12.0).max(0.0);
        let char_width = self.editor_char_width();
        let line = &self.lines[segment.row];
        let target = visual_column(line, segment.start_col)
            + (if self.word_wrap { 0 } else { self.scroll_col })
            + (x / char_width).floor() as usize;
        let col = if self.config.inlay_hints && !self.split_render_inactive {
            let hints: Vec<(usize, String)> =
                row_inlay_hints(self.lsp.inlay_hints(), &self.lines, segment.row)
                    .into_iter()
                    .filter(|(col, _)| {
                        *col >= segment.start_col
                            && (*col < segment.end_col
                                || (*col == segment.end_col
                                    && segment.end_col == line.chars().count()))
                    })
                    .map(|(col, text)| (col - segment.start_col, text))
                    .collect();
            let mut col = segment.start_col;
            while col < segment.end_col {
                let next = col + 1;
                let next_visual = visual_column(line, next)
                    + inlay_shift_before(&hints, next - segment.start_col);
                if next_visual <= target {
                    col = next;
                } else {
                    break;
                }
            }
            col
        } else {
            let visual_col = target;
            char_index_at_visual_col(&self.lines[segment.row], visual_col)
                .clamp(segment.start_col, segment.end_col)
        };
        CursorPosition {
            row: segment.row,
            col,
        }
    }

    pub(super) fn set_cursor_from_pointer(&mut self, pos: Pos2, rect: Rect) {
        let cursor = self.cursor_from_pointer(pos, rect);
        self.row = cursor.row;
        self.col = cursor.col;
        self.clamp_cursor();
    }

    pub(super) fn begin_mouse_selection(&mut self, pos: Pos2, rect: Rect) {
        if self.mode == Mode::VisualLine {
            self.mode = Mode::Normal;
        }
        self.set_cursor_from_pointer(pos, rect);
        self.selection_anchor = Some(self.cursor_position());
    }

    pub(super) fn extend_mouse_selection(&mut self, pos: Pos2, rect: Rect) {
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.cursor_position());
        }
        self.set_cursor_from_pointer(pos, rect);
    }

    pub(super) fn ensure_cursor_visible(&mut self, rect: Rect) {
        let line_height = self.editor_line_height();
        let char_width = self.editor_char_width();
        let visible_rows = visible_editor_rows_for(rect.height(), line_height);
        let wrapped = self.wrapped_lines(rect.width());
        let cursor_visual_row = self.visual_row_for_cursor(&wrapped);
        let visible_cols =
            ((rect.width() - GUTTER_WIDTH - 24.0).max(char_width) / char_width) as usize;
        if cursor_visual_row < self.scroll_row {
            self.scroll_row = cursor_visual_row;
        } else if cursor_visual_row >= self.scroll_row + visible_rows {
            self.scroll_row = cursor_visual_row + 1 - visible_rows;
        }
        if self.word_wrap {
            self.scroll_col = 0;
            return;
        }
        let segment = wrapped[cursor_visual_row];
        let visual_col = visual_column(&self.lines[self.row], self.col)
            - visual_column(&self.lines[self.row], segment.start_col);
        if visual_col < self.scroll_col {
            self.scroll_col = visual_col;
        } else if visual_col >= self.scroll_col + visible_cols {
            self.scroll_col = visual_col + 1 - visible_cols;
        }
    }

    pub(super) fn scroll_by_wheel(
        &mut self,
        delta_y: f32,
        viewport_height: f32,
        viewport_width: f32,
    ) {
        let line_height = self.editor_line_height();
        let line_delta = (delta_y / line_height * WHEEL_SCROLL_MULTIPLIER).round() as isize;
        let max_scroll = self
            .wrapped_lines(viewport_width)
            .len()
            .saturating_sub(visible_editor_rows_for(viewport_height, line_height));
        self.scroll_row = self
            .scroll_row
            .saturating_sub_signed(line_delta)
            .min(max_scroll);
    }
}
