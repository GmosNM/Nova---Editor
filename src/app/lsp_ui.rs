use super::*;

pub(super) fn semantic_token_color(
    token: &lsp::SemanticToken,
    palette: &Palette,
) -> Color32 {
    let token_type = token.token_type.to_ascii_lowercase();
    let color = match token_type.as_str() {
        "keyword" | "modifier" | "operator" => palette.keyword,
        "string" | "regexp" | "decorator" => palette.string,
        "number" | "boolean" => palette.number,
        "comment" => palette.comment,
        "function" | "method" | "macro" => palette.accent,
        "type" | "class" | "struct" | "enum" | "interface" | "trait" | "namespace"
        | "typeparameter" => palette.type_color,
        "property" | "field" | "enummember" => palette.type_color,
        "variable" | "parameter" => {
            if token.modifiers.iter().any(|item| item == "readonly") {
                palette.muted
            } else {
                palette.text
            }
        }
        _ => palette.text,
    };
    if token.modifiers.iter().any(|item| item == "deprecated") {
        palette.muted
    } else {
        color
    }
}

pub(super) fn code_lens_right_edge(rect: Rect, minimap_width: f32) -> f32 {
    rect.right() - minimap_width - 8.0 - 88.0
}

pub(super) fn code_lens_rects(
    items: &[lsp::CodeLensItem],
    right: f32,
    top: f32,
    line_height: f32,
    char_width: f32,
) -> Vec<Rect> {
    let lens_char = (char_width * 0.62).max(5.5);
    let widths = items
        .iter()
        .map(|item| (item.title.chars().count() as f32 * lens_char + 12.0).max(24.0))
        .collect::<Vec<_>>();
    let total: f32 = widths.iter().sum();
    let mut x = right - total;
    let mut rects = Vec::with_capacity(items.len());
    for width in widths {
        rects.push(Rect::from_min_max(
            Pos2::new(x, top + 1.0),
            Pos2::new(x + width, top + line_height - 1.0),
        ));
        x += width;
    }
    rects
}

impl EditorApp {
    pub(super) fn lsp_ui_active(&self) -> bool {
        !self.split_render_inactive
            && (self
                .file
                .as_deref()
                .is_some_and(|path| self.lsp.active_path_matches(path))
                || self.js_language_features_available())
    }

    pub(super) fn active_folds(&self) -> Vec<FunctionFold> {
        let max_line = self.lines.len().saturating_sub(1);
        let mut folds: Vec<FunctionFold> = Vec::new();
        for fold in self
            .function_folds
            .iter()
            .chain(self.lsp_function_folds.iter())
            .copied()
        {
            if fold.end <= fold.start || fold.start > max_line {
                continue;
            }
            let end = fold.end.min(max_line);
            if let Some(existing) = folds.iter_mut().find(|item| item.start == fold.start) {
                existing.end = existing.end.max(end);
            } else {
                folds.push(FunctionFold {
                    start: fold.start,
                    end,
                });
            }
        }
        folds.sort_by_key(|fold| fold.start);
        folds
    }

    pub(super) fn sync_lsp_folding_state(&mut self) {
        let folds = if self.config.lsp.folding_ranges
            && self.lsp_ui_active()
            && !self.large_document_mode
        {
            let max_line = self.lines.len().saturating_sub(1);
            self.lsp
                .folding_ranges()
                .iter()
                .filter_map(|range| {
                    let start = range.start_line as usize;
                    let end = (range.end_line as usize).min(max_line);
                    (start < end && start <= max_line).then_some(FunctionFold { start, end })
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        if folds != self.lsp_function_folds {
            self.lsp_function_folds = folds;
            self.invalidate_wrapped_lines_cache();
        }
    }

    pub(super) fn semantic_colors_for_row(&self, row: usize) -> Option<Vec<Option<Color32>>> {
        if !self.config.lsp.semantic_tokens
            || !self.lsp_ui_active()
            || self.large_document_mode
            || self.lines.len() > 20_000
        {
            return None;
        }
        let line = self.lines.get(row)?;
        let tokens = self
            .lsp
            .semantic_tokens()
            .iter()
            .filter(|token| token.line as usize == row);
        let char_len = line.chars().count();
        let mut colors = vec![None; char_len];
        let mut found = false;
        for token in tokens {
            let start = utf16_column_to_char_index(line, token.start);
            let end =
                utf16_column_to_char_index(line, token.start.saturating_add(token.length));
            if start >= end || start >= char_len {
                continue;
            }
            let color = semantic_token_color(token, &self.palette);
            for entry in colors.iter_mut().take(end.min(char_len)).skip(start) {
                *entry = Some(color);
            }
            found = true;
        }
        found.then_some(colors)
    }

    pub(super) fn document_links_on_row(&self, row: usize) -> Vec<lsp::DocumentLinkItem> {
        if !self.config.lsp.document_links || !self.lsp_ui_active() {
            return Vec::new();
        }
        let Some(line) = self.lines.get(row) else {
            return Vec::new();
        };
        self.lsp
            .document_links()
            .iter()
            .filter(|link| link.start.line as usize == row)
            .filter_map(|link| {
                let mut link = link.clone();
                let line_len = line.chars().count() as u32;
                link.start.character = link.start.character.min(line_len);
                if link.end.line as usize != row {
                    link.end.character = line_len;
                } else {
                    link.end.character = link.end.character.min(line_len);
                }
                (link.end.character > link.start.character).then_some(link)
            })
            .collect()
    }

    pub(super) fn document_link_at(
        &self,
        position: CursorPosition,
    ) -> Option<lsp::DocumentLinkItem> {
        if !self.config.lsp.document_links || !self.lsp_ui_active() {
            return None;
        }
        for link in self.lsp.document_links() {
            let start_line = link.start.line as usize;
            let end_line = link.end.line as usize;
            let Some(start_text) = self.lines.get(start_line) else {
                continue;
            };
            let Some(end_text) = self.lines.get(end_line) else {
                continue;
            };
            let start = CursorPosition {
                row: start_line,
                col: utf16_column_to_char_index(start_text, link.start.character),
            };
            let end = CursorPosition {
                row: end_line,
                col: utf16_column_to_char_index(end_text, link.end.character),
            };
            if position >= start && position < end {
                return Some(link.clone());
            }
        }
        None
    }

    pub(super) fn code_lens_items_on_row(&self, row: usize) -> Vec<lsp::CodeLensItem> {
        if !self.config.lsp.code_lens || !self.lsp_ui_active() {
            return Vec::new();
        }
        self.lsp
            .code_lenses()
            .iter()
            .filter(|lens| lens.line as usize == row)
            .cloned()
            .collect()
    }

    pub(super) fn code_lens_at_pointer(
        &self,
        rect: Rect,
        row: usize,
        pos: Pos2,
    ) -> Option<lsp::CodeLensItem> {
        let items = self.code_lens_items_on_row(row);
        if items.is_empty() {
            return None;
        }
        let minimap_width = self
            .editor_minimap_rect(rect)
            .map_or(0.0, |minimap| minimap.width());
        let right = code_lens_right_edge(rect, minimap_width);
        let rects = code_lens_rects(
            &items,
            right,
            0.0,
            self.editor_line_height(),
            self.editor_char_width(),
        );
        rects
            .iter()
            .zip(items)
            .find(|(lens_rect, _)| pos.x >= lens_rect.left() && pos.x <= lens_rect.right())
            .map(|(_, item)| item)
    }

    pub(super) fn execute_code_lens(&mut self, lens: &lsp::CodeLensItem) -> bool {
        let Some((command, arguments)) = lens.command.clone() else {
            self.status = format!("Code lens: {}", lens.title);
            return false;
        };
        if self.lsp.execute_command(&command, arguments) {
            self.status = format!("Running code lens: {}", lens.title);
            true
        } else if let Some(extension_id) = self.js_command_origins.get(&command).cloned() {
            self.dispatch_extension_command(&extension_id, &command);
            self.status = format!("Running code lens: {}", lens.title);
            true
        } else {
            self.status = format!("Code lens unavailable: {}", lens.title);
            false
        }
    }

    pub(super) fn run_code_lens_at_cursor(&mut self) {
        let lens = self.code_lens_items_on_row(self.row).into_iter().next();
        if let Some(lens) = lens {
            self.execute_code_lens(&lens);
        } else {
            self.status = "No code lens on this line".to_owned();
        }
    }

    pub(super) fn open_document_link_at_cursor(&mut self) {
        let cursor = self.cursor_position();
        if let Some(link) = self.document_link_at(cursor) {
            self.open_document_link(&link);
        } else {
            self.status = "No document link at cursor".to_owned();
        }
    }

    pub(super) fn open_document_link(&mut self, link: &lsp::DocumentLinkItem) {
        let Some(target) = link
            .target
            .as_deref()
            .map(str::trim)
            .filter(|target| !target.is_empty())
        else {
            self.status = "Document link has no target".to_owned();
            return;
        };
        let lower = target.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:")
        {
            self.status = if terminal::open_external_url(target) {
                format!("Opened {target}")
            } else {
                format!("Could not open {target}")
            };
            return;
        }
        let (base, fragment) = target
            .split_once('#')
            .map_or((target, ""), |(base, fragment)| (base, fragment));
        let path = if lower.starts_with("file:") {
            lsp::uri_to_path(base)
        } else {
            let decoded = decode_percent_path(base);
            let path = PathBuf::from(decoded);
            if path.is_absolute() {
                Some(path)
            } else {
                self.file
                    .as_deref()
                    .and_then(Path::parent)
                    .map(|parent| parent.join(&path))
            }
        };
        let Some(path) = path else {
            self.status = format!("Cannot resolve document link: {target}");
            return;
        };
        let path = fs::canonicalize(&path).unwrap_or(path);
        if !path.exists() {
            self.status = format!("Document link target not found: {}", path.display());
            return;
        }
        self.open_path(path.clone());
        if let Some(line) = link_fragment_line(fragment) {
            self.row = line.saturating_sub(1).min(self.lines.len().saturating_sub(1));
            self.col = 0;
            self.selection_anchor = None;
            self.clamp_cursor();
            self.cursor_follow_pending = true;
            self.status = format!("Opened link {}:{}", path.display(), line);
        }
    }
}

fn decode_percent_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            output.push(high * 16 + low);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(super) fn link_fragment_line(fragment: &str) -> Option<usize> {
    let digits = fragment
        .strip_prefix('L')
        .or_else(|| fragment.strip_prefix('l'))
        .unwrap_or(fragment)
        .split(['-', ':'])
        .next()?
        .trim();
    let line = digits.parse::<usize>().ok()?;
    (line > 0).then_some(line)
}
