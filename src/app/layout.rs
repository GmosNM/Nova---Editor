use super::*;

impl EditorApp {
    pub(super) fn wrapped_lines(&self, viewport_width: f32) -> WrappedLines {
        let char_width = self.editor_char_width();
        let gutter_width = self.editor_gutter_width();
        if let Some(cache) = self.wrapped_lines_cache.borrow().as_ref()
            && cache.viewport_width == viewport_width
            && cache.char_width == char_width
            && cache.gutter_width == gutter_width
            && cache.word_wrap == self.word_wrap
        {
            return cache.lines.clone();
        }
        let active_folds = self.active_folds();
        let lines = if self.large_document_mode
            && !self.word_wrap
            && active_folds.is_empty()
            && self.folded_functions.is_empty()
        {
            WrappedLines::Virtual {
                rows: self.lines.len(),
            }
        } else {
            let usable_width = viewport_width - self.editor_minimap_width(viewport_width);
            let max_columns = ((usable_width - gutter_width - 2.0 * GUTTER_CODE_PADDING).max(char_width)
                / char_width)
                .floor() as usize;
            let mut wrapped = Vec::new();
            let mut hidden_until = None;
            let mut folds = active_folds.iter().peekable();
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
            WrappedLines::Materialized(Rc::from(wrapped))
        };
        let cache = WrappedLinesCache {
            viewport_width,
            char_width,
            gutter_width,
            word_wrap: self.word_wrap,
            lines: lines.clone(),
        };
        *self.wrapped_lines_cache.borrow_mut() = Some(cache);
        lines
    }

    pub(super) fn wrapped_segment(&self, wrapped: &WrappedLines, visual_row: usize) -> WrappedLine {
        match wrapped {
            WrappedLines::Materialized(lines) => lines
                .get(visual_row)
                .copied()
                .or_else(|| lines.last().copied())
                .unwrap_or(WrappedLine {
                    row: 0,
                    start_col: 0,
                    end_col: 0,
                }),
            WrappedLines::Virtual { rows } => {
                let row = visual_row.min(rows.saturating_sub(1));
                WrappedLine {
                    row,
                    start_col: 0,
                    end_col: self.lines.get(row).map_or(0, |line| line.chars().count()),
                }
            }
        }
    }

    pub(super) fn reveal_folded_cursor(&mut self) {
        let start = self
            .selection_anchor
            .map_or(self.row, |anchor| anchor.row.min(self.row));
        let end = self
            .selection_anchor
            .map_or(self.row, |anchor| anchor.row.max(self.row));
        let hidden: Vec<usize> = self
            .active_folds()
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
            .active_folds()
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

    pub(super) fn visual_row_for_position(
        &self,
        wrapped: &WrappedLines,
        position: CursorPosition,
    ) -> usize {
        let last = wrapped.len().saturating_sub(1);
        let Some(lines) = wrapped.materialized() else {
            return position.row.min(last);
        };
        lines
            .iter()
            .position(|segment| {
                segment.row == position.row
                    && (position.col < segment.end_col
                        || (segment.end_col == self.line_len(segment.row)
                            && position.col <= segment.end_col))
            })
            .unwrap_or(last)
    }

    pub(super) fn visual_row_for_cursor(&self, wrapped: &WrappedLines) -> usize {
        self.visual_row_for_position(wrapped, self.cursor_position())
    }

    pub(super) fn editor_minimap_width(&self, viewport_width: f32) -> f32 {
        if self.config.minimap && viewport_width >= MINIMAP_MIN_VIEWPORT {
            MINIMAP_WIDTH
        } else {
            0.0
        }
    }

    pub(super) fn editor_minimap_rect(&self, rect: Rect) -> Option<Rect> {
        let width = self.editor_minimap_width(rect.width());
        (width > 0.0).then(|| {
            Rect::from_min_max(
                Pos2::new(rect.right() - width, rect.top()),
                rect.right_bottom(),
            )
        })
    }

    pub(super) fn editor_sticky_rows(&self, wrapped: &WrappedLines, scroll_row: usize) -> Vec<usize> {
        if wrapped.materialized().is_none()
            || !self.config.sticky_scroll
            || wrapped.is_empty()
            || scroll_row == 0
        {
            return Vec::new();
        }
        let top_row = self
            .wrapped_segment(wrapped, scroll_row.min(wrapped.len() - 1))
            .row;
        let mut rows: Vec<usize> = self
            .active_folds()
            .iter()
            .filter(|fold| fold.start < top_row && top_row <= fold.end)
            .map(|fold| fold.start)
            .collect();
        if rows.is_empty() {
            rows = declaration_scopes(&self.lines, top_row)
                .into_iter()
                .map(|scope| scope.row)
                .collect();
        }
        rows.sort_unstable();
        rows.dedup();
        if rows.len() > 2 {
            rows = rows.split_off(rows.len() - 2);
        }
        rows
    }

    pub(super) fn editor_content_top(&self, rect: Rect, wrapped: &WrappedLines) -> f32 {
        let sticky = self.editor_sticky_rows(wrapped, self.scroll_row).len();
        rect.top() + 12.0 + sticky as f32 * self.editor_line_height()
    }

    pub(super) fn visual_row_at_y(
        &self,
        y: f32,
        content_top: f32,
        line_height: f32,
        wrapped_len: usize,
    ) -> Option<usize> {
        if y < content_top || wrapped_len == 0 {
            return None;
        }
        let row = (self.display_scroll_row + ((y - content_top) / line_height).floor()).max(0.0)
            as usize;
        Some(row.min(wrapped_len - 1))
    }

    pub(super) fn animate_scroll(&mut self, ctx: &egui::Context) {
        let target = self.scroll_row as f32;
        if !self.config.smooth_scroll || self.config.reduced_motion {
            self.display_scroll_row = target;
            return;
        }
        let difference = target - self.display_scroll_row;
        if difference.abs() <= 0.02 {
            self.display_scroll_row = target;
            return;
        }
        let dt = ctx.input(|input| input.stable_dt).clamp(0.001, 0.05);
        let factor = 1.0 - (-dt * 30.0).exp();
        self.display_scroll_row += difference * factor;
        if (target - self.display_scroll_row).abs() <= 0.02 {
            self.display_scroll_row = target;
        } else {
            ctx.request_repaint();
        }
    }

    pub(super) fn scroll_to_minimap(&mut self, pointer_y: f32, rect: Rect) {
        let Some(minimap) = self.editor_minimap_rect(rect) else {
            return;
        };
        let wrapped = self.wrapped_lines(rect.width());
        let line_height = self.editor_line_height();
        let visible_rows = visible_editor_rows_for(rect.height(), line_height);
        let max_scroll = wrapped.len().saturating_sub(visible_rows);
        if wrapped.is_empty() || max_scroll == 0 {
            self.scroll_row = 0;
            self.display_scroll_row = 0.0;
            self.wheel_scroll_remainder = 0.0;
            return;
        }
        let fraction = ((pointer_y - minimap.top()) / minimap.height().max(1.0)).clamp(0.0, 1.0);
        let target = if wrapped.len() <= visible_rows.max(1) {
            0
        } else {
            (fraction * (wrapped.len() - visible_rows) as f32).round() as usize
        };
        self.scroll_row = target.min(max_scroll);
        self.display_scroll_row = self.scroll_row as f32;
        self.wheel_scroll_remainder = 0.0;
    }

    pub(super) fn cursor_from_pointer(&self, pos: Pos2, rect: Rect) -> CursorPosition {
        let line_height = self.editor_line_height();
        let wrapped = self.wrapped_lines(rect.width());
        let content_top = self.editor_content_top(rect, &wrapped);
        let y = (pos.y - content_top).max(0.0);
        let visual_row = (self.display_scroll_row + (y / line_height).floor())
            .max(0.0) as usize;
        let visual_row = visual_row.min(wrapped.len().saturating_sub(1));
        let segment = self.wrapped_segment(&wrapped, visual_row);
        let x = (pos.x - rect.left() - self.editor_code_left_offset()).max(0.0);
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
        let usable_width = rect.width() - self.editor_minimap_width(rect.width());
        let visible_cols =
            ((usable_width - self.editor_gutter_width() - 2.0 * GUTTER_CODE_PADDING).max(char_width)
                / char_width) as usize;
        let previous_scroll = self.scroll_row;
        if cursor_visual_row < self.scroll_row {
            self.scroll_row = cursor_visual_row;
        } else if cursor_visual_row >= self.scroll_row + visible_rows {
            self.scroll_row = cursor_visual_row + 1 - visible_rows;
        }
        if self.scroll_row != previous_scroll {
            self.display_scroll_row = self.scroll_row as f32;
            self.wheel_scroll_remainder = 0.0;
        }
        if self.word_wrap {
            self.scroll_col = 0;
            return;
        }
        let segment = self.wrapped_segment(&wrapped, cursor_visual_row);
        let visual_col = visual_column(&self.lines[self.row], self.col)
            - visual_column(&self.lines[self.row], segment.start_col);
        if visual_col < self.scroll_col {
            self.scroll_col = visual_col;
        } else if visual_col >= self.scroll_col + visible_cols {
            self.scroll_col = visual_col + 1 - visible_cols;
        }
    }

    pub(super) fn wheel_scroll_delta(
        &self,
        ctx: &egui::Context,
        hovered: bool,
        viewport_height: f32,
    ) -> f32 {
        if !hovered {
            return 0.0;
        }
        let line_height = self.editor_line_height();
        ctx.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                        ..
                    } if !modifiers.ctrl && !modifiers.command => Some(match unit {
                        egui::MouseWheelUnit::Line => delta.y * line_height,
                        egui::MouseWheelUnit::Point => delta.y / WHEEL_SCROLL_MULTIPLIER,
                        egui::MouseWheelUnit::Page => {
                            delta.y * viewport_height / WHEEL_SCROLL_MULTIPLIER
                        }
                    }),
                    _ => None,
                })
                .sum()
        })
    }

    pub(super) fn scroll_by_wheel(
        &mut self,
        delta_y: f32,
        viewport_height: f32,
        viewport_width: f32,
    ) {
        let line_height = self.editor_line_height();
        let scaled =
            delta_y / line_height * WHEEL_SCROLL_MULTIPLIER + self.wheel_scroll_remainder;
        let line_delta = scaled.trunc();
        self.wheel_scroll_remainder = scaled - line_delta;
        let max_scroll = self
            .wrapped_lines(viewport_width)
            .len()
            .saturating_sub(visible_editor_rows_for(viewport_height, line_height));
        let raw = self.scroll_row as isize - line_delta as isize;
        self.scroll_row = raw.clamp(0, max_scroll as isize) as usize;
        if raw < 0 || raw > max_scroll as isize {
            self.wheel_scroll_remainder = 0.0;
        }
        if !self.config.smooth_scroll || self.config.reduced_motion {
            self.display_scroll_row = self.scroll_row as f32;
        }
    }
}

pub(super) struct ScopeEntry {
    pub row: usize,
    pub label: String,
    pub indent: usize,
}

fn scope_declaration_label(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some(first) = words.first() else {
        return false;
    };
    let first = first.trim_start_matches("pub(");
    if matches!(
        first,
        "fn" | "def" | "impl" | "struct" | "enum" | "trait" | "mod" | "class" | "function"
            | "interface" | "namespace" | "object" | "union" | "protocol" | "extension"
    ) {
        return true;
    }
    if matches!(first, "pub" | "async" | "unsafe" | "export" | "default" | "abstract" | "sealed")
    {
        return words.iter().skip(1).any(|word| {
            matches!(
                *word,
                "fn" | "struct" | "enum" | "trait" | "mod" | "class" | "function" | "interface"
                    | "type"
            )
        });
    }
    if first == "const" || first == "let" {
        return line.contains("=>") || line.contains("= function") || line.contains("= (");
    }
    false
}

fn scope_label(line: &str) -> String {
    let trimmed = line.trim();
    let trimmed = trimmed
        .trim_end_matches('{')
        .trim_end_matches(':')
        .trim_end();
    let mut label: String = trimmed.chars().take(64).collect();
    if trimmed.chars().count() > 64 {
        label.push('…');
    }
    label
}

pub(super) fn declaration_scopes(lines: &[String], target_row: usize) -> Vec<ScopeEntry> {
    let mut stack: Vec<ScopeEntry> = Vec::new();
    let last_row = target_row.min(lines.len().saturating_sub(1));
    for (row, line) in lines.iter().enumerate().take(last_row + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        let indent = line
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .map(|ch| if ch == '\t' { 4 } else { 1 })
            .sum::<usize>();
        let declaration = scope_declaration_label(trimmed);
        while stack.last().is_some_and(|scope| indent <= scope.indent) {
            stack.pop();
        }
        if declaration {
            stack.push(ScopeEntry {
                row,
                label: scope_label(line),
                indent,
            });
        }
    }
    stack
}
