use std::collections::VecDeque;

use eframe::egui::Color32;
use unicode_width::UnicodeWidthChar;

use super::ansi::{self, Style as AnsiStyle};
use crate::Palette;

pub(super) const DEFAULT_SCROLLBACK_LIMIT: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColorSpec {
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct CellStyle {
    pub(super) foreground: Option<ColorSpec>,
    pub(super) background: Option<ColorSpec>,
    pub(super) underline: bool,
    pub(super) italic: bool,
    pub(super) inverse: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) ch: char,
    pub(super) style: CellStyle,
    pub(super) width: u8,
}

impl Cell {
    fn blank() -> Self {
        Self {
            ch: ' ',
            style: CellStyle::default(),
            width: 1,
        }
    }

    fn blank_with_style(style: CellStyle) -> Self {
        Self {
            ch: ' ',
            style: CellStyle {
                foreground: None,
                background: style.background,
                ..CellStyle::default()
            },
            width: 1,
        }
    }

    pub(super) fn is_continuation(&self) -> bool {
        self.width == 0
    }

    fn is_default_blank(&self) -> bool {
        self.ch == ' ' && self.width == 1 && self.style == CellStyle::default()
    }
}

fn trim_scrollback_row(mut line: Vec<Cell>) -> Vec<Cell> {
    let mut end = line.len();
    while end > 0 && line[end - 1].is_default_blank() {
        end -= 1;
    }
    line.truncate(end);
    line.shrink_to_fit();
    line
}

pub(super) fn to_ansi_style(style: CellStyle, dark: bool) -> AnsiStyle {
    let resolve = |spec| match spec {
        ColorSpec::Indexed(index) => ansi::indexed_color(index, dark),
        ColorSpec::Rgb(red, green, blue) => Color32::from_rgb(red, green, blue),
    };
    AnsiStyle {
        foreground: style.foreground.map(resolve),
        background: style.background.map(resolve),
        underline: style.underline,
        italic: style.italic,
        inverse: style.inverse,
    }
}

pub(super) fn resolved_cell_colors(style: CellStyle, palette: &Palette) -> (Color32, Color32) {
    ansi::resolved_colors(to_ansi_style(style, palette.bg.r() < 128), palette)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ShellIntegrationEvent {
    PromptStart,
    CommandInputStart,
    CommandExecuted,
    CommandFinished(Option<i32>),
    DirectoryChanged(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SearchMatch {
    pub(super) row: usize,
    pub(super) start_col: usize,
    pub(super) end_col: usize,
}

struct Buffer {
    lines: Vec<Vec<Cell>>,
    scrollback: VecDeque<Vec<Cell>>,
    cursor_row: usize,
    cursor_col: usize,
    saved_row: usize,
    saved_col: usize,
    saved_style: CellStyle,
    last_char: char,
}

impl Buffer {
    fn new(rows: usize, cols: usize) -> Self {
        Self {
            lines: blank_grid(rows, cols),
            scrollback: VecDeque::new(),
            cursor_row: 0,
            cursor_col: 0,
            saved_row: 0,
            saved_col: 0,
            saved_style: CellStyle::default(),
            last_char: ' ',
        }
    }

    fn reset(&mut self, rows: usize, cols: usize) {
        self.lines = blank_grid(rows, cols);
        self.scrollback.clear();
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.saved_row = 0;
        self.saved_col = 0;
        self.saved_style = CellStyle::default();
        self.last_char = ' ';
    }
}

fn parse_osc7_directory(rest: &str) -> Option<String> {
    let trimmed = rest.trim().trim_matches('"');
    let decoded = percent_decode(trimmed);
    if let Some(without_scheme) = decoded.strip_prefix("file://") {
        let (authority, raw_path) = match without_scheme.find('/') {
            Some(index) => (&without_scheme[..index], &without_scheme[index..]),
            None => (without_scheme, ""),
        };
        let path = if raw_path.is_empty() {
            authority
        } else if raw_path.len() >= 4
            && raw_path.as_bytes()[0] == b'/'
            && raw_path.as_bytes()[1].is_ascii_alphabetic()
            && raw_path.as_bytes()[2] == b':'
        {
            &raw_path[1..]
        } else {
            raw_path
        };
        if path.is_empty() {
            None
        } else {
            Some(path.to_owned())
        }
    } else if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(value) = u8::from_str_radix(&text[index + 1..index + 3], 16)
        {
            output.push(value);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn blank_row(cols: usize) -> Vec<Cell> {
    vec![Cell::blank(); cols.max(1)]
}

fn blank_grid(rows: usize, cols: usize) -> Vec<Vec<Cell>> {
    (0..rows.max(1)).map(|_| blank_row(cols)).collect()
}

pub(super) struct TerminalEmulator {
    cols: usize,
    rows: usize,
    main: Buffer,
    alt: Buffer,
    alt_active: bool,
    style: CellStyle,
    scroll_top: usize,
    scroll_bottom: usize,
    wrap_pending: bool,
    cursor_visible: bool,
    insert_mode: bool,
    auto_wrap: bool,
    application_cursor: bool,
    bracketed_paste: bool,
    title: String,
    pending: String,
    responses: String,
    scroll_up_total: usize,
    scrollback_limit: usize,
    bell_count: u64,
    shell_events: Vec<ShellIntegrationEvent>,
    current_directory: Option<String>,
}

impl TerminalEmulator {
    pub(super) fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        Self {
            cols,
            rows,
            main: Buffer::new(rows, cols),
            alt: Buffer::new(rows, cols),
            alt_active: false,
            style: CellStyle::default(),
            scroll_top: 0,
            scroll_bottom: rows - 1,
            wrap_pending: false,
            cursor_visible: true,
            insert_mode: false,
            auto_wrap: true,
            application_cursor: false,
            bracketed_paste: false,
            title: String::new(),
            pending: String::new(),
            responses: String::new(),
            scroll_up_total: 0,
            scrollback_limit: DEFAULT_SCROLLBACK_LIMIT,
            bell_count: 0,
            shell_events: Vec::new(),
            current_directory: None,
        }
    }

    pub(super) fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback_limit = limit.clamp(500, 200_000);
        while self.main.scrollback.len() > self.scrollback_limit {
            self.main.scrollback.pop_front();
        }
    }

    #[cfg(test)]
    pub(super) fn scrollback_limit(&self) -> usize {
        self.scrollback_limit
    }

    pub(super) fn take_shell_events(&mut self) -> Vec<ShellIntegrationEvent> {
        std::mem::take(&mut self.shell_events)
    }

    #[cfg(test)]
    pub(super) fn current_directory(&self) -> Option<&str> {
        self.current_directory.as_deref()
    }

    pub(super) fn take_bell_count(&mut self) -> u64 {
        std::mem::take(&mut self.bell_count)
    }

    pub(super) fn cols(&self) -> usize {
        self.cols
    }

    pub(super) fn rows(&self) -> usize {
        self.rows
    }

    pub(super) fn title(&self) -> &str {
        &self.title
    }

    pub(super) fn application_cursor(&self) -> bool {
        self.application_cursor
    }

    pub(super) fn bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }

    pub(super) fn alt_active(&self) -> bool {
        self.alt_active
    }

    pub(super) fn take_response(&mut self) -> String {
        std::mem::take(&mut self.responses)
    }

    pub(super) fn emit_system_output(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.alt_active {
            self.feed(text);
            return;
        }
        let saved_row = self.main.cursor_row;
        let saved_col = self.main.cursor_col;
        let saved_style = self.style;
        let saved_wrap = self.wrap_pending;
        let insertion_row = self
            .main
            .lines
            .iter()
            .rposition(|line| {
                line.iter().any(|cell| {
                    cell.ch != ' '
                        || cell.style.background.is_some()
                        || cell.style.inverse
                })
            })
            .map_or(0, |row| row + 1);
        let clean = text
            .strip_prefix("\r\n")
            .or_else(|| text.strip_prefix('\n'))
            .unwrap_or(text);
        let scrolled_before = self.scroll_up_total;
        self.main.cursor_row = insertion_row.min(self.rows - 1);
        self.main.cursor_col = 0;
        self.wrap_pending = false;
        self.style = CellStyle::default();
        if insertion_row >= self.rows {
            self.line_feed();
        }
        self.feed(clean);
        let scrolled = self.scroll_up_total.saturating_sub(scrolled_before);
        self.main.cursor_row = saved_row.saturating_sub(scrolled).min(self.rows - 1);
        self.main.cursor_col = saved_col.min(self.cols - 1);
        self.style = saved_style;
        self.wrap_pending = saved_wrap;
    }

    #[cfg(test)]
    pub(super) fn max_scrollback(&self) -> usize {
        if self.alt_active {
            0
        } else {
            self.main.scrollback.len()
        }
    }

    pub(super) fn total_rows(&self) -> usize {
        if self.alt_active {
            self.alt.lines.len()
        } else {
            self.main.scrollback.len() + self.main.lines.len()
        }
    }

    pub(super) fn row_at(&self, index: usize) -> Option<&[Cell]> {
        if self.alt_active {
            return self.alt.lines.get(index).map(Vec::as_slice);
        }
        let scrollback_len = self.main.scrollback.len();
        if index < scrollback_len {
            self.main.scrollback.get(index).map(Vec::as_slice)
        } else {
            self.main
                .lines
                .get(index - scrollback_len)
                .map(Vec::as_slice)
        }
    }

    pub(super) fn cursor_absolute_row(&self) -> Option<usize> {
        if self.alt_active {
            Some(self.alt.cursor_row.min(self.rows - 1))
        } else {
            Some(
                self.main.scrollback.len() + self.main.cursor_row.min(self.main.lines.len() - 1),
            )
        }
    }

    #[cfg(test)]
    pub(super) fn display_row(&self, display_row: usize, scroll_offset: usize) -> Option<&[Cell]> {
        if display_row >= self.rows {
            return None;
        }
        if self.alt_active {
            return self.alt.lines.get(display_row).map(Vec::as_slice);
        }
        let scrollback_len = self.main.scrollback.len();
        let total = scrollback_len + self.main.lines.len();
        let offset = scroll_offset.min(scrollback_len);
        let end = total.saturating_sub(offset);
        let start = end.saturating_sub(self.rows);
        let index = start + display_row;
        if index < scrollback_len {
            self.main.scrollback.get(index).map(Vec::as_slice)
        } else {
            self.main
                .lines
                .get(index - scrollback_len)
                .map(Vec::as_slice)
        }
    }

    pub(super) fn cursor(&self, scroll_offset: usize) -> Option<(usize, usize)> {
        if !self.alt_active && scroll_offset > 0 {
            return None;
        }
        let buffer = self.active();
        Some((
            buffer.cursor_row.min(self.rows - 1),
            buffer.cursor_col.min(self.cols - 1),
        ))
    }

    pub(super) fn cursor_visible(&self) -> bool {
        self.cursor_visible
    }

    pub(super) fn selected_text(
        &self,
        start_row: usize,
        start_col: usize,
        end_row: usize,
        end_col: usize,
    ) -> Option<String> {
        let total = self.total_rows();
        if total == 0 {
            return None;
        }
        let mut start_row = start_row.min(total - 1);
        let mut end_row = end_row.min(total - 1);
        let mut start_col = start_col;
        let mut end_col = end_col;
        if (start_row, start_col) > (end_row, end_col) {
            std::mem::swap(&mut start_row, &mut end_row);
            std::mem::swap(&mut start_col, &mut end_col);
        }
        let cols = self.cols.max(1);
        let mut lines = Vec::new();
        for row in start_row..=end_row {
            let Some(cells) = self.row_at(row) else {
                continue;
            };
            let mut from = if row == start_row {
                start_col.min(cols.saturating_sub(1))
            } else {
                0
            };
            if from > 0
                && cells
                    .get(from)
                    .is_some_and(|cell| cell.is_continuation())
            {
                from -= 1;
            }
            let to = if row == end_row {
                end_col.saturating_add(1).min(cols)
            } else {
                cols
            };
            let mut line = String::new();
            for cell in cells.iter().skip(from).take(to.saturating_sub(from)) {
                if !cell.is_continuation() {
                    line.push(if cell.ch.is_control() { ' ' } else { cell.ch });
                }
            }
            lines.push(line.trim_end_matches(' ').to_owned());
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("
"))
        }
    }

    pub(super) fn row_text(&self, index: usize) -> Option<String> {
        let line = self.row_at(index)?;
        let mut end = line.len();
        while end > 0 && line[end - 1].ch == ' ' && !line[end - 1].is_continuation() {
            end -= 1;
        }
        let mut text = String::new();
        for cell in &line[..end] {
            if cell.is_continuation() {
                continue;
            }
            text.push(if cell.ch.is_control() { ' ' } else { cell.ch });
        }
        Some(text)
    }

    pub(super) fn plain_text(&self) -> String {
        let mut output = String::new();
        let push_row = |line: &[Cell], output: &mut String| {
            let mut end = line.len();
            while end > 0 && line[end - 1].ch == ' ' && !line[end - 1].is_continuation() {
                end -= 1;
            }
            for cell in &line[..end] {
                if !cell.is_continuation() {
                    output.push(cell.ch);
                }
            }
            output.push('\n');
        };
        if self.alt_active {
            for line in &self.alt.lines {
                push_row(line, &mut output);
            }
        } else {
            for line in &self.main.scrollback {
                push_row(line, &mut output);
            }
            for line in &self.main.lines {
                push_row(line, &mut output);
            }
        }
        output
    }

    pub(super) fn clear(&mut self) {
        let rows = self.rows;
        let cols = self.cols;
        self.main.reset(rows, cols);
        self.alt.reset(rows, cols);
        self.alt_active = false;
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.wrap_pending = false;
        self.pending.clear();
    }

    pub(super) fn find_matches(&self, query: &str, case_sensitive: bool) -> Vec<SearchMatch> {
        let fold = |ch: char| {
            if case_sensitive {
                ch
            } else {
                ch.to_lowercase().next().unwrap_or(ch)
            }
        };
        let needle: Vec<char> = query.chars().map(fold).collect();
        if needle.is_empty() {
            return Vec::new();
        }
        let mut matches = Vec::new();
        for row in 0..self.total_rows() {
            let Some(cells) = self.row_at(row) else {
                continue;
            };
            let mut row_chars: Vec<(char, usize)> = Vec::with_capacity(cells.len());
            for (col, cell) in cells.iter().enumerate() {
                if cell.is_continuation() {
                    continue;
                }
                let ch = if cell.ch.is_control() { ' ' } else { cell.ch };
                row_chars.push((fold(ch), col));
            }
            if row_chars.len() < needle.len() {
                continue;
            }
            let mut index = 0;
            while index + needle.len() <= row_chars.len() {
                let is_match = needle
                    .iter()
                    .enumerate()
                    .all(|(offset, expected)| row_chars[index + offset].0 == *expected);
                if is_match {
                    let start_col = row_chars[index].1;
                    let last_col = row_chars[index + needle.len() - 1].1;
                    let width = cells
                        .get(last_col)
                        .map(|cell| cell.width.max(1) as usize)
                        .unwrap_or(1);
                    matches.push(SearchMatch {
                        row,
                        start_col,
                        end_col: last_col + width,
                    });
                    index += needle.len();
                } else {
                    index += 1;
                }
            }
        }
        matches
    }

    pub(super) fn find_matches_regex(
        &self,
        query: &str,
        case_sensitive: bool,
    ) -> Result<Vec<SearchMatch>, String> {
        let pattern = regex::RegexBuilder::new(query)
            .case_insensitive(!case_sensitive)
            .build()
            .map_err(|error| format!("Invalid search regex: {error}"))?;
        let mut matches = Vec::new();
        for row in 0..self.total_rows() {
            let Some(cells) = self.row_at(row) else {
                continue;
            };
            let mut text = String::new();
            let mut columns = Vec::new();
            for (col, cell) in cells.iter().enumerate() {
                if cell.is_continuation() {
                    continue;
                }
                let ch = if cell.ch.is_control() { ' ' } else { cell.ch };
                text.push(ch);
                columns.push((col, cell.width.max(1) as usize));
            }
            for found in pattern.find_iter(&text) {
                if found.start() == found.end() {
                    continue;
                }
                let start_char = text[..found.start()].chars().count();
                let end_byte = found.end();
                let end_char = text[..end_byte].chars().count().saturating_sub(1);
                let Some(&(start_col, _)) = columns.get(start_char) else {
                    continue;
                };
                let Some(&(last_col, width)) = columns.get(end_char) else {
                    continue;
                };
                matches.push(SearchMatch {
                    row,
                    start_col,
                    end_col: last_col + width,
                });
            }
        }
        Ok(matches)
    }

    pub(super) fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(2);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let old_cols = self.cols;
        let old_rows = self.rows;
        self.cols = cols;
        self.rows = rows;
        if rows < old_rows {
            while self.main.lines.len() > rows && self.main.cursor_row >= rows {
                if self.main.lines.is_empty() {
                    break;
                }
                let line = trim_scrollback_row(self.main.lines.remove(0));
                self.main.scrollback.push_back(line);
                while self.main.scrollback.len() > self.scrollback_limit {
                    self.main.scrollback.pop_front();
                }
                self.main.cursor_row = self.main.cursor_row.saturating_sub(1);
                self.main.saved_row = self.main.saved_row.saturating_sub(1);
            }
        }
        Self::resize_buffer(&mut self.main, cols, rows, old_cols);
        Self::resize_buffer(&mut self.alt, cols, rows, old_cols);
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.wrap_pending = false;
    }

    fn resize_buffer(buffer: &mut Buffer, cols: usize, rows: usize, old_cols: usize) {
        buffer.lines.truncate(rows);
        while buffer.lines.len() < rows {
            buffer.lines.push(blank_row(cols));
        }
        for line in &mut buffer.lines {
            if cols < old_cols {
                line.truncate(cols);
            }
            line.resize(cols, Cell::blank());
            if line[cols - 1].is_continuation() && cols >= 2 {
                line[cols - 2] = Cell::blank();
                line[cols - 1] = Cell::blank();
            }
        }
        buffer.cursor_row = buffer.cursor_row.min(rows - 1);
        buffer.cursor_col = buffer.cursor_col.min(cols - 1);
        buffer.saved_row = buffer.saved_row.min(rows - 1);
        buffer.saved_col = buffer.saved_col.min(cols - 1);
    }

    fn active(&self) -> &Buffer {
        if self.alt_active { &self.alt } else { &self.main }
    }

    fn active_mut(&mut self) -> &mut Buffer {
        if self.alt_active {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    pub(super) fn feed(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut input = std::mem::take(&mut self.pending);
        input.push_str(text);
        let bytes = input.as_bytes();
        let mut cursor = 0usize;
        while cursor < bytes.len() {
            match bytes[cursor] {
                0x1b => {
                    if cursor + 1 >= bytes.len() {
                        break;
                    }
                    match bytes[cursor + 1] {
                        b'[' => {
                            let mut end = cursor + 2;
                            while end < bytes.len() && (0x30..=0x3f).contains(&bytes[end]) {
                                end += 1;
                            }
                            let params_end = end;
                            while end < bytes.len() && (0x20..=0x2f).contains(&bytes[end]) {
                                end += 1;
                            }
                            let intermediates_end = end;
                            if end >= bytes.len() {
                                break;
                            }
                            let final_byte = bytes[end] as char;
                            if !(0x40..=0x7e).contains(&bytes[end]) {
                                cursor += 2;
                                continue;
                            }
                            let params_raw = &input[cursor + 2..params_end];
                            let (private, params) = match params_raw.chars().next() {
                                Some(marker @ ('?' | '>' | '<' | '=' | '!')) => {
                                    (Some(marker), &params_raw[marker.len_utf8()..])
                                }
                                _ => (None, params_raw),
                            };
                            let intermediates = &input[params_end..intermediates_end];
                            self.handle_csi(private, params, intermediates, final_byte);
                            cursor = end + 1;
                        }
                        b']' => {
                            let start = cursor + 2;
                            let mut end = start;
                            let mut terminator = 0usize;
                            while end < bytes.len() {
                                if bytes[end] == 0x07 {
                                    terminator = 1;
                                    break;
                                }
                                if bytes[end] == 0x1b && bytes.get(end + 1) == Some(&b'\\') {
                                    terminator = 2;
                                    break;
                                }
                                end += 1;
                            }
                            if terminator == 0 {
                                break;
                            }
                            if let Ok(content) = std::str::from_utf8(&bytes[start..end]) {
                                self.handle_osc(content);
                            }
                            cursor = end + terminator;
                        }
                        b'P' | b'X' | b'^' | b'_' => {
                            let start = cursor + 2;
                            let mut end = start;
                            let mut found = false;
                            while end + 1 < bytes.len() {
                                if bytes[end] == 0x1b && bytes[end + 1] == b'\\' {
                                    found = true;
                                    break;
                                }
                                end += 1;
                            }
                            if !found {
                                break;
                            }
                            cursor = end + 2;
                        }
                        b'(' | b')' | b'*' | b'+' => {
                            if cursor + 2 >= bytes.len() {
                                break;
                            }
                            cursor += 3;
                        }
                        other => {
                            self.handle_escape(other);
                            cursor += 2;
                        }
                    }
                }
                0x0a | 0x0b | 0x0c => {
                    self.line_feed();
                    cursor += 1;
                }
                0x0d => {
                    self.carriage_return();
                    cursor += 1;
                }
                0x07 => {
                    self.bell_count = self.bell_count.saturating_add(1);
                    cursor += 1;
                }
                0x08 => {
                    self.backspace();
                    cursor += 1;
                }
                0x09 => {
                    self.tab();
                    cursor += 1;
                }
                byte if byte < 0x20 || byte == 0x7f => {
                    cursor += 1;
                }
                _ => {
                    let Some(ch) = input[cursor..].chars().next() else {
                        break;
                    };
                    self.write_char(ch);
                    cursor += ch.len_utf8();
                }
            }
        }
        self.pending = input[cursor..].to_owned();
    }

    fn handle_escape(&mut self, byte: u8) {
        match byte {
            b'7' => self.save_cursor(),
            b'8' => self.restore_cursor(),
            b'D' => self.line_feed(),
            b'M' => self.reverse_index(),
            b'E' => {
                self.carriage_return();
                self.line_feed();
            }
            b'c' => self.reset(),
            _ => {}
        }
    }

    fn handle_osc(&mut self, content: &str) {
        let Some((command, rest)) = content.split_once(';') else {
            return;
        };
        match command {
            "0" | "2" => {
                let cleaned: String = rest
                    .chars()
                    .filter(|ch| !ch.is_control())
                    .take(120)
                    .collect();
                if !cleaned.is_empty() {
                    self.title = cleaned;
                }
            }
            "7" => {
                if let Some(path) = parse_osc7_directory(rest) {
                    self.current_directory = Some(path.clone());
                    self.shell_events
                        .push(ShellIntegrationEvent::DirectoryChanged(path));
                }
            }
            "9" => {
                if let Some(path) = parse_osc7_directory(rest) {
                    self.current_directory = Some(path.clone());
                    self.shell_events
                        .push(ShellIntegrationEvent::DirectoryChanged(path));
                }
            }
            "133" => {
                let event = match rest.chars().next() {
                    Some('A') => Some(ShellIntegrationEvent::PromptStart),
                    Some('B') => Some(ShellIntegrationEvent::CommandInputStart),
                    Some('C') => Some(ShellIntegrationEvent::CommandExecuted),
                    Some('D') => {
                        let code = rest
                            .strip_prefix('D')
                            .map(|tail| tail.trim_start_matches(';').trim())
                            .filter(|tail| !tail.is_empty())
                            .and_then(|tail| tail.parse::<i32>().ok());
                        Some(ShellIntegrationEvent::CommandFinished(code))
                    }
                    _ => None,
                };
                if let Some(event) = event {
                    self.shell_events.push(event);
                }
            }
            _ => {}
        }
    }

    fn handle_csi(
        &mut self,
        private: Option<char>,
        params: &str,
        _intermediates: &str,
        final_byte: char,
    ) {
        if final_byte == 'm' && private.is_none() {
            apply_cell_sgr(&mut self.style, params);
            return;
        }
        let values = csi_values(params);
        match final_byte {
            '@' => self.insert_chars(csi_param(&values, 0, 1)),
            'A' => self.move_up(csi_param(&values, 0, 1)),
            'B' => self.move_down(csi_param(&values, 0, 1)),
            'C' => self.move_right(csi_param(&values, 0, 1)),
            'D' => self.move_left(csi_param(&values, 0, 1)),
            'E' => {
                self.move_down(csi_param(&values, 0, 1));
                self.carriage_return();
            }
            'F' => {
                self.move_up(csi_param(&values, 0, 1));
                self.carriage_return();
            }
            'G' | '`' => {
                let col = csi_param(&values, 0, 1)
                    .saturating_sub(1)
                    .min(self.cols - 1);
                self.active_mut().cursor_col = col;
                self.wrap_pending = false;
            }
            'H' | 'f' => {
                let row = csi_param(&values, 0, 1)
                    .saturating_sub(1)
                    .min(self.rows - 1);
                let col = csi_param(&values, 1, 1)
                    .saturating_sub(1)
                    .min(self.cols - 1);
                let active = self.active_mut();
                active.cursor_row = row;
                active.cursor_col = col;
                self.wrap_pending = false;
            }
            'J' => self.erase_display(csi_zero(&values, 0)),
            'K' => self.erase_line(csi_zero(&values, 0)),
            'L' => self.insert_lines(csi_param(&values, 0, 1)),
            'M' => self.delete_lines(csi_param(&values, 0, 1)),
            'P' => self.delete_chars(csi_param(&values, 0, 1)),
            'S' => self.scroll_up(csi_param(&values, 0, 1)),
            'T' => self.scroll_down(csi_param(&values, 0, 1)),
            'X' => self.erase_chars(csi_param(&values, 0, 1)),
            'Z' => {
                let count = csi_param(&values, 0, 1);
                let col = self.active().cursor_col.saturating_sub(count * 8);
                self.active_mut().cursor_col = col;
                self.wrap_pending = false;
            }
            'a' => {
                let count = csi_param(&values, 0, 1);
                let col = (self.active().cursor_col + count).min(self.cols - 1);
                self.active_mut().cursor_col = col;
                self.wrap_pending = false;
            }
            'b' => {
                let count = csi_param(&values, 0, 1).min(10_000);
                let ch = self.active().last_char;
                for _ in 0..count {
                    self.write_char(ch);
                }
            }
            'c' => {
                if private == Some('>') {
                    self.responses.push_str("\x1b[>0;10;1c");
                } else {
                    self.responses.push_str("\x1b[?1;2c");
                }
            }
            'd' => {
                let row = csi_param(&values, 0, 1)
                    .saturating_sub(1)
                    .min(self.rows - 1);
                self.active_mut().cursor_row = row;
                self.wrap_pending = false;
            }
            'e' => {
                let count = csi_param(&values, 0, 1);
                let row = (self.active().cursor_row + count).min(self.rows - 1);
                self.active_mut().cursor_row = row;
                self.wrap_pending = false;
            }
            'g' => {}
            'h' => self.set_modes(private, &values, true),
            'l' => self.set_modes(private, &values, false),
            'n' => match csi_zero(&values, 0) {
                5 => self.responses.push_str("\x1b[0n"),
                6 => {
                    let active = self.active();
                    let reply = format!(
                        "\x1b[{}{};{}R",
                        if private == Some('?') { "?" } else { "" },
                        active.cursor_row + 1,
                        active.cursor_col + 1
                    );
                    self.responses.push_str(&reply);
                }
                _ => {}
            },
            'r' => {
                let top = csi_param(&values, 0, 1)
                    .saturating_sub(1)
                    .min(self.rows - 1);
                let bottom = csi_param(&values, 1, self.rows)
                    .saturating_sub(1)
                    .min(self.rows - 1);
                if top <= bottom {
                    self.scroll_top = top;
                    self.scroll_bottom = bottom;
                }
                let active = self.active_mut();
                active.cursor_row = 0;
                active.cursor_col = 0;
                self.wrap_pending = false;
            }
            's' => {
                if private.is_none() {
                    self.save_cursor();
                }
            }
            'u' => {
                if private.is_none() {
                    self.restore_cursor();
                }
            }
            'q' | 't' => {}
            _ => {}
        }
    }

    fn set_modes(&mut self, private: Option<char>, values: &[u16], enable: bool) {
        for &value in values {
            if private == Some('?') {
                match value {
                    1 => self.application_cursor = enable,
                    7 => self.auto_wrap = enable,
                    25 => self.cursor_visible = enable,
                    47 => self.switch_alt(enable, false),
                    1047 => self.switch_alt(enable, true),
                    1048 => {
                        if enable {
                            self.save_cursor();
                        } else {
                            self.restore_cursor();
                        }
                    }
                    1049 => {
                        if enable {
                            self.save_cursor();
                            self.switch_alt(true, true);
                        } else {
                            self.switch_alt(false, true);
                            self.restore_cursor();
                        }
                    }
                    2004 => self.bracketed_paste = enable,
                    _ => {}
                }
            } else if value == 4 {
                self.insert_mode = enable;
            }
        }
    }

    fn switch_alt(&mut self, enable: bool, reset_alt: bool) {
        if enable && !self.alt_active {
            self.alt_active = true;
            if reset_alt {
                self.alt.reset(self.rows, self.cols);
            }
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
            self.wrap_pending = false;
        } else if !enable && self.alt_active {
            self.alt_active = false;
            if reset_alt {
                self.alt.reset(self.rows, self.cols);
            }
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
            self.wrap_pending = false;
        }
    }

    fn reset(&mut self) {
        let rows = self.rows;
        let cols = self.cols;
        self.main.reset(rows, cols);
        self.alt.reset(rows, cols);
        self.alt_active = false;
        self.style = CellStyle::default();
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.wrap_pending = false;
        self.cursor_visible = true;
        self.insert_mode = false;
        self.auto_wrap = true;
        self.application_cursor = false;
        self.bracketed_paste = false;
        self.title.clear();
        self.pending.clear();
    }

    fn save_cursor(&mut self) {
        let style = self.style;
        let active = self.active_mut();
        active.saved_row = active.cursor_row;
        active.saved_col = active.cursor_col;
        active.saved_style = style;
    }

    fn restore_cursor(&mut self) {
        let (row, col, style) = {
            let active = self.active();
            (
                active.saved_row.min(self.rows - 1),
                active.saved_col.min(self.cols - 1),
                active.saved_style,
            )
        };
        let active = self.active_mut();
        active.cursor_row = row;
        active.cursor_col = col;
        self.style = style;
        self.wrap_pending = false;
    }

    fn write_char(&mut self, ch: char) {
        let Some(raw_width) = ch.width() else {
            return;
        };
        if raw_width == 0 {
            return;
        }
        let width = if raw_width >= 2 { 2 } else { 1 };
        if self.wrap_pending && self.auto_wrap {
            self.line_feed();
            self.active_mut().cursor_col = 0;
            self.wrap_pending = false;
        }
        if width == 2 && self.cols >= 2 {
            let col = self.active().cursor_col;
            if col + 1 >= self.cols && self.auto_wrap {
                self.line_feed();
                self.active_mut().cursor_col = 0;
                self.wrap_pending = false;
            }
        }
        let (row, col) = {
            let active = self.active();
            (active.cursor_row, active.cursor_col.min(self.cols - 1))
        };
        let width = if width == 2 && col + 1 >= self.cols {
            1
        } else {
            width
        };
        let cols = self.cols;
        let style = self.style;
        let insert_mode = self.insert_mode;
        let auto_wrap = self.auto_wrap;
        {
            let active = self.active_mut();
            let line = &mut active.lines[row];
            if col > 0 && line[col].is_continuation() {
                line[col - 1] = Cell::blank();
            }
            for target in col..(col + width).min(cols) {
                if line[target].width == 2 && target + 1 < cols {
                    line[target + 1] = Cell::blank();
                }
            }
            if insert_mode {
                for _ in 0..width {
                    line.pop();
                    line.insert(col, Cell::blank());
                }
            }
            line[col] = Cell {
                ch,
                style,
                width: width as u8,
            };
            if width == 2 && col + 1 < cols {
                line[col + 1] = Cell {
                    ch: ' ',
                    style,
                    width: 0,
                };
            }
            active.last_char = ch;
            if col + width >= cols {
                active.cursor_col = cols - 1;
                self.wrap_pending = auto_wrap;
            } else {
                active.cursor_col = col + width;
                self.wrap_pending = false;
            }
        }
    }

    fn carriage_return(&mut self) {
        self.active_mut().cursor_col = 0;
        self.wrap_pending = false;
    }

    fn backspace(&mut self) {
        let col = self.active().cursor_col.saturating_sub(1);
        self.active_mut().cursor_col = col;
        self.wrap_pending = false;
    }

    fn tab(&mut self) {
        let col = self.active().cursor_col;
        let next = ((col / 8) + 1) * 8;
        self.active_mut().cursor_col = next.min(self.cols - 1);
        self.wrap_pending = false;
    }

    fn line_feed(&mut self) {
        let row = self.active().cursor_row;
        if row == self.scroll_bottom && row >= self.scroll_top {
            self.scroll_up(1);
        } else if row + 1 < self.rows {
            self.active_mut().cursor_row = row + 1;
        }
        self.wrap_pending = false;
    }

    fn reverse_index(&mut self) {
        let row = self.active().cursor_row;
        if row == self.scroll_top && row <= self.scroll_bottom {
            self.scroll_down(1);
        } else if row > 0 {
            self.active_mut().cursor_row = row - 1;
        }
        self.wrap_pending = false;
    }

    fn scroll_up(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        let count = count.clamp(1, bottom - top + 1);
        let cols = self.cols;
        let alt_active = self.alt_active;
        let mut removed = Vec::new();
        {
            let buffer = if alt_active {
                &mut self.alt
            } else {
                &mut self.main
            };
            for _ in 0..count {
                if top == 0 && !alt_active {
                    removed.push(buffer.lines.remove(top));
                } else {
                    buffer.lines.remove(top);
                }
                buffer.lines.insert(bottom, blank_row(cols));
            }
        }
        if !alt_active {
            self.scroll_up_total = self.scroll_up_total.saturating_add(count);
            self.main
                .scrollback
                .extend(removed.into_iter().map(trim_scrollback_row));
            while self.main.scrollback.len() > self.scrollback_limit {
                self.main.scrollback.pop_front();
            }
        }
    }

    fn scroll_down(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        let count = count.clamp(1, bottom - top + 1);
        let cols = self.cols;
        let buffer = if self.alt_active {
            &mut self.alt
        } else {
            &mut self.main
        };
        for _ in 0..count {
            buffer.lines.remove(bottom);
            buffer.lines.insert(top, blank_row(cols));
        }
    }

    fn move_up(&mut self, count: usize) {
        let row = self.active().cursor_row;
        let top = if row >= self.scroll_top {
            self.scroll_top
        } else {
            0
        };
        let active = self.active_mut();
        active.cursor_row = row.saturating_sub(count).max(top);
        self.wrap_pending = false;
    }

    fn move_down(&mut self, count: usize) {
        let row = self.active().cursor_row;
        let bottom = if row <= self.scroll_bottom {
            self.scroll_bottom
        } else {
            self.rows - 1
        };
        let active = self.active_mut();
        active.cursor_row = (row + count).min(bottom);
        self.wrap_pending = false;
    }

    fn move_left(&mut self, count: usize) {
        let col = self.active().cursor_col;
        let active = self.active_mut();
        active.cursor_col = col.saturating_sub(count);
        self.wrap_pending = false;
    }

    fn move_right(&mut self, count: usize) {
        let col = self.active().cursor_col;
        let last = self.cols - 1;
        let active = self.active_mut();
        active.cursor_col = (col + count).min(last);
        self.wrap_pending = false;
    }

    fn erase_display(&mut self, mode: usize) {
        let (row, col) = {
            let active = self.active();
            (active.cursor_row, active.cursor_col)
        };
        match mode {
            0 => {
                self.erase_row_range(row, col, self.cols);
                for line_row in row + 1..self.rows {
                    self.erase_row_range(line_row, 0, self.cols);
                }
            }
            1 => {
                for line_row in 0..row {
                    self.erase_row_range(line_row, 0, self.cols);
                }
                self.erase_row_range(row, 0, col + 1);
            }
            2 => {
                for line_row in 0..self.rows {
                    self.erase_row_range(line_row, 0, self.cols);
                }
            }
            3 => self.main.scrollback.clear(),
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: usize) {
        let (row, col) = {
            let active = self.active();
            (active.cursor_row, active.cursor_col)
        };
        match mode {
            0 => self.erase_row_range(row, col, self.cols),
            1 => self.erase_row_range(row, 0, col + 1),
            2 => self.erase_row_range(row, 0, self.cols),
            _ => {}
        }
    }

    fn erase_row_range(&mut self, row: usize, start: usize, end: usize) {
        if row >= self.rows {
            return;
        }
        let cols = self.cols;
        let start = start.min(cols);
        let end = end.min(cols);
        if start >= end {
            return;
        }
        let blank = Cell::blank_with_style(self.style);
        let active = self.active_mut();
        let line = &mut active.lines[row];
        for cell in &mut line[start..end] {
            *cell = blank;
        }
        if start > 0 && start < cols && line[start].is_continuation() {
            line[start - 1] = Cell::blank();
        }
        if end > 0 && end < cols && line[end].is_continuation() {
            line[end - 1] = Cell::blank();
        }
    }

    fn erase_chars(&mut self, count: usize) {
        let (row, col) = {
            let active = self.active();
            (active.cursor_row, active.cursor_col)
        };
        let end = (col + count).min(self.cols);
        self.erase_row_range(row, col, end);
    }

    fn insert_chars(&mut self, count: usize) {
        let (row, col) = {
            let active = self.active();
            (active.cursor_row, active.cursor_col)
        };
        let cols = self.cols;
        let count = count.min(cols - col);
        let blank = Cell::blank_with_style(self.style);
        let active = self.active_mut();
        let line = &mut active.lines[row];
        for _ in 0..count {
            line.pop();
            line.insert(col, blank);
        }
    }

    fn delete_chars(&mut self, count: usize) {
        let (row, col) = {
            let active = self.active();
            (active.cursor_row, active.cursor_col)
        };
        let cols = self.cols;
        let count = count.min(cols - col);
        let blank = Cell::blank_with_style(self.style);
        let active = self.active_mut();
        let line = &mut active.lines[row];
        for _ in 0..count {
            line.remove(col);
            line.push(blank);
        }
    }

    fn insert_lines(&mut self, count: usize) {
        let row = self.active().cursor_row;
        let top = self.scroll_top;
        let bottom = self.scroll_bottom;
        if row < top || row > bottom {
            return;
        }
        let count = count.min(bottom - row + 1);
        let cols = self.cols;
        let active = self.active_mut();
        for _ in 0..count {
            active.lines.insert(row, blank_row(cols));
            active.lines.remove(bottom + 1);
        }
        self.wrap_pending = false;
    }

    fn delete_lines(&mut self, count: usize) {
        let row = self.active().cursor_row;
        let top = self.scroll_top;
        let bottom = self.scroll_bottom;
        if row < top || row > bottom {
            return;
        }
        let count = count.min(bottom - row + 1);
        let cols = self.cols;
        let active = self.active_mut();
        for _ in 0..count {
            active.lines.remove(row);
            active.lines.insert(bottom, blank_row(cols));
        }
        self.wrap_pending = false;
    }
}

fn csi_values(params: &str) -> Vec<u16> {
    if params.is_empty() {
        return Vec::new();
    }
    params
        .split(';')
        .map(|part| part.parse::<u16>().unwrap_or(0))
        .collect()
}

fn csi_param(values: &[u16], index: usize, default: usize) -> usize {
    match values.get(index).copied() {
        None | Some(0) => default,
        Some(value) => value as usize,
    }
}

fn csi_zero(values: &[u16], index: usize) -> usize {
    values.get(index).copied().unwrap_or(0) as usize
}

fn apply_cell_sgr(style: &mut CellStyle, params: &str) {
    let parsed = params
        .split(';')
        .map(|value| {
            if value.is_empty() {
                Some(0)
            } else {
                value.parse::<u16>().ok()
            }
        })
        .collect::<Vec<_>>();
    if parsed.iter().any(Option::is_none) {
        return;
    }
    let values: Vec<u16> = parsed.into_iter().flatten().collect();
    let mut index = 0;
    while index < values.len() {
        match values[index] {
            0 => *style = CellStyle::default(),
            3 => style.italic = true,
            4 => style.underline = true,
            7 => style.inverse = true,
            23 => style.italic = false,
            24 => style.underline = false,
            27 => style.inverse = false,
            30..=37 => {
                style.foreground = Some(ColorSpec::Indexed((values[index] - 30) as u8));
            }
            40..=47 => {
                style.background = Some(ColorSpec::Indexed((values[index] - 40) as u8));
            }
            90..=97 => {
                style.foreground = Some(ColorSpec::Indexed((values[index] - 90 + 8) as u8));
            }
            100..=107 => {
                style.background = Some(ColorSpec::Indexed((values[index] - 100 + 8) as u8));
            }
            39 => style.foreground = None,
            49 => style.background = None,
            38 | 48 => {
                let background = values[index] == 48;
                let (color, consumed) = match values.get(index + 1) {
                    Some(5) if values.get(index + 2).is_some_and(|value| *value <= 255) => {
                        (Some(ColorSpec::Indexed(values[index + 2] as u8)), 2)
                    }
                    Some(2)
                        if values
                            .get(index + 2..index + 5)
                            .is_some_and(|values| values.iter().all(|value| *value <= 255)) =>
                    {
                        (
                            Some(ColorSpec::Rgb(
                                values[index + 2] as u8,
                                values[index + 3] as u8,
                                values[index + 4] as u8,
                            )),
                            4,
                        )
                    }
                    _ => (None, values.len() - index - 1),
                };
                if let Some(color) = color {
                    if background {
                        style.background = Some(color);
                    } else {
                        style.foreground = Some(color);
                    }
                }
                index += consumed;
            }
            _ => {}
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_text(emulator: &TerminalEmulator, row: usize, offset: usize) -> String {
        emulator
            .display_row(row, offset)
            .unwrap()
            .iter()
            .filter(|cell| !cell.is_continuation())
            .map(|cell| cell.ch)
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    #[test]
    fn cursor_positioning_erase_and_sgr_are_applied() {
        let mut emulator = TerminalEmulator::new(12, 4);
        emulator.feed("old text\x1b[2J\x1b[31m\x1b[3;5Hhello\x1b[0m");
        assert_eq!(row_text(&emulator, 2, 0), "    hello");
        assert_eq!(row_text(&emulator, 0, 0), "");
        let cell = emulator.display_row(2, 0).unwrap()[4];
        assert_eq!(cell.ch, 'h');
        assert!(cell.style.foreground.is_some());
    }

    #[test]
    fn wrapping_scrolls_into_scrollback_and_offsets_are_viewable() {
        let mut emulator = TerminalEmulator::new(5, 2);
        emulator.feed("abcde");
        assert_eq!(row_text(&emulator, 0, 0), "abcde");
        emulator.feed("f\r\ng");
        assert_eq!(row_text(&emulator, 0, 0), "f");
        assert_eq!(row_text(&emulator, 1, 0), "g");
        assert_eq!(emulator.max_scrollback(), 1);
        assert_eq!(row_text(&emulator, 0, 1), "abcde");
        assert!(emulator.cursor(1).is_none());
        assert!(emulator.cursor(0).is_some());
    }

    #[test]
    fn system_output_appends_below_prompt_and_restores_cursor() {
        let mut emulator = TerminalEmulator::new(30, 4);
        emulator.feed("PS> typed\r\nold error\r\n");
        emulator.feed("\x1b[1;9H");
        emulator.emit_system_output("\r\n\x1b[32m[LSP] notice\x1b[0m\r\n");
        assert_eq!(row_text(&emulator, 0, 0), "PS> typed");
        assert_eq!(row_text(&emulator, 1, 0), "old error");
        assert_eq!(row_text(&emulator, 2, 0), "[LSP] notice");
        assert_eq!(emulator.cursor(0), Some((0, 8)));
    }

    #[test]
    fn alternate_screen_restores_main_content_and_cursor() {
        let mut emulator = TerminalEmulator::new(10, 3);
        emulator.feed("main\x1b[2;4H");
        emulator.feed("\x1b[?1049h\x1b[2J\x1b[HALT");
        assert_eq!(row_text(&emulator, 0, 0), "ALT");
        emulator.feed("\x1b[?1049l");
        assert_eq!(row_text(&emulator, 0, 0), "main");
        assert_eq!(emulator.cursor(0), Some((1, 3)));
    }

    #[test]
    fn scrolling_region_line_editing_and_cursor_queries_work() {
        let mut emulator = TerminalEmulator::new(8, 4);
        emulator.feed("a\r\nb\r\nc\r\nd");
        emulator.feed("\x1b[2;3r\x1b[2;1H\x1b[Lnew");
        assert_eq!(row_text(&emulator, 0, 0), "a");
        assert_eq!(row_text(&emulator, 1, 0), "new");
        assert_eq!(row_text(&emulator, 2, 0), "b");
        assert_eq!(row_text(&emulator, 3, 0), "d");
        emulator.feed("\x1b[1;1H\x1b[6n");
        assert_eq!(emulator.take_response(), "\x1b[1;1R");
        emulator.feed("\x1b[3;1H\x1b[1K");
        assert_eq!(row_text(&emulator, 2, 0), "");
    }

    #[test]
    fn osc_title_is_consumed_and_plain_text_excludes_escapes() {
        let mut emulator = TerminalEmulator::new(10, 2);
        emulator.feed("\x1b]0;Build shell\x07hello");
        assert_eq!(emulator.title(), "Build shell");
        assert_eq!(row_text(&emulator, 0, 0), "hello");
        assert!(emulator.plain_text().starts_with("hello\n"));
    }

    #[test]
    fn selection_text_trims_trailing_spaces_and_joins_rows() {
        let mut emulator = TerminalEmulator::new(10, 3);
        emulator.feed("hello   \r\nworld");
        assert_eq!(
            emulator.selected_text(0, 1, 1, 2).as_deref(),
            Some("ello\nwor")
        );
        assert_eq!(emulator.selected_text(0, 0, 0, 9).as_deref(), Some("hello"));
        assert_eq!(emulator.selected_text(0, 0, 0, 4).as_deref(), Some("hello"));
        assert_eq!(emulator.selected_text(2, 0, 2, 4), None);
    }

    #[test]
    fn resize_preserves_scrollback_and_clamps_cursor() {
        let mut emulator = TerminalEmulator::new(5, 2);
        emulator.feed("one\r\ntwo\r\nthree");
        assert_eq!(row_text(&emulator, 0, 0), "two");
        assert_eq!(row_text(&emulator, 1, 0), "three");
        emulator.resize(8, 3);
        assert_eq!(row_text(&emulator, 2, 0), "");
        emulator.feed("\x1b[1;1Hone");
        assert_eq!(row_text(&emulator, 0, 0), "one");
        assert_eq!(emulator.cols(), 8);
        assert_eq!(emulator.rows(), 3);
    }

    #[test]
    fn shell_integration_events_and_osc7_paths_are_parsed_without_marker_leaks() {
        let mut emulator = TerminalEmulator::new(40, 6);
        emulator.feed("\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\");
        emulator.feed("cargo build\r\n\x1b]133;C\x1b\\");
        emulator.feed("finished\r\n\x1b]133;D;7\x1b\\");
        emulator.feed("\x1b]7;file://localhost/C:/Users/Nova%20Dev/project\x07");
        emulator.feed("\x1b]9;file://wslhost/home/dev/repo\x1b\\");
        let events = emulator.take_shell_events();
        assert_eq!(
            events,
            vec![
                ShellIntegrationEvent::PromptStart,
                ShellIntegrationEvent::CommandInputStart,
                ShellIntegrationEvent::CommandExecuted,
                ShellIntegrationEvent::CommandFinished(Some(7)),
                ShellIntegrationEvent::DirectoryChanged(
                    "C:/Users/Nova Dev/project".into()
                ),
                ShellIntegrationEvent::DirectoryChanged("/home/dev/repo".into()),
            ]
        );
        assert_eq!(emulator.current_directory(), Some("/home/dev/repo"));
        let plain = emulator.plain_text();
        assert!(plain.contains("$ cargo build"), "{plain}");
        assert!(plain.contains("finished"), "{plain}");
        assert!(!plain.contains("133;"), "{plain}");
        assert!(!plain.contains("file://"), "{plain}");

        emulator.feed("\x1b]133;D;0\x07");
        assert_eq!(
            emulator.take_shell_events(),
            vec![ShellIntegrationEvent::CommandFinished(Some(0))]
        );
        emulator.feed("\x1b]133;D\x1b\\");
        assert_eq!(
            emulator.take_shell_events(),
            vec![ShellIntegrationEvent::CommandFinished(None)]
        );
    }

    #[test]
    fn markers_inside_alt_screen_do_not_corrupt_fullscreen_content() {
        let mut emulator = TerminalEmulator::new(20, 4);
        emulator.feed("shell prompt\r\n");
        emulator.feed("\x1b[?1049h\x1b[2J\x1b[H\x1b]133;A\x1b\\TUI top");
        emulator.feed("\x1b[2;1H\x1b]7;file:///tmp/inside\x1b\\body\x1b]133;D;1\x1b\\");
        assert!(emulator.alt_active());
        assert_eq!(row_text(&emulator, 0, 0), "TUI top");
        assert_eq!(row_text(&emulator, 1, 0), "body");
        assert_eq!(
            emulator.take_shell_events(),
            vec![
                ShellIntegrationEvent::PromptStart,
                ShellIntegrationEvent::DirectoryChanged("/tmp/inside".into()),
                ShellIntegrationEvent::CommandFinished(Some(1)),
            ]
        );
        emulator.feed("\x1b[?1049l");
        assert_eq!(row_text(&emulator, 0, 0), "shell prompt");
        assert!(!emulator.alt_active());
    }

    #[test]
    fn scrollback_limit_trims_oldest_rows_and_clamps_range() {
        let mut emulator = TerminalEmulator::new(8, 2);
        emulator.set_scrollback_limit(10);
        assert_eq!(emulator.scrollback_limit(), 500);
        emulator.set_scrollback_limit(999_999);
        assert_eq!(emulator.scrollback_limit(), 200_000);
        emulator.set_scrollback_limit(3);
        assert_eq!(emulator.scrollback_limit(), 500);
        for index in 0..520 {
            emulator.feed(&format!("line-{index:03}\r\n"));
        }
        assert_eq!(emulator.max_scrollback(), 500);
        assert_eq!(row_text(&emulator, 0, 0), "line-519");
        assert_eq!(row_text(&emulator, 0, 500), "line-019");
        assert_eq!(emulator.scrollback_limit(), 500);
    }

    #[test]
    fn regex_search_matches_across_scrollback_and_reports_invalid_patterns() {
        let mut emulator = TerminalEmulator::new(30, 2);
        emulator.feed("build 12\r\nwarning: code 7\r\nERROR: code 99\r\n");
        let case_sensitive = emulator.find_matches_regex("code\\s+\\d+", true).unwrap();
        assert_eq!(case_sensitive.len(), 2);
        let insensitive = emulator
            .find_matches_regex("error:\\s+code\\s+\\d+", false)
            .unwrap();
        assert_eq!(insensitive.len(), 1);
        assert!(emulator.find_matches_regex("(", true).is_err());
        assert!(emulator.find_matches("", true).is_empty());
    }
    #[test]
    fn scrollback_rows_trim_default_trailing_blanks() {
        let mut emulator = TerminalEmulator::new(80, 2);
        emulator.feed("short\r\n\r\nline2\r\n");
        let scrollback_row = emulator.row_at(0).unwrap();
        assert_eq!(scrollback_row.len(), 5);
        assert_eq!(
            scrollback_row.iter().map(|cell| cell.ch).collect::<String>(),
            "short"
        );
        assert_eq!(emulator.row_at(1).unwrap().len(), 0);
        assert_eq!(emulator.selected_text(0, 0, 2, 80).as_deref(), Some("short\n\nline2"));
        assert_eq!(emulator.find_matches("short", true).len(), 1);
    }
}
