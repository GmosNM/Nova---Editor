use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use eframe::egui::{self, Color32, RichText};

use crate::{
    Palette, highlight_color,
    syntax::{HighlightSpan, SyntaxHighlighter, language_for_path},
};

#[cfg(test)]
use crate::syntax::HighlightKind;

#[derive(Debug, PartialEq, Eq)]
enum MarkdownBlock {
    Heading {
        level: usize,
        text: String,
    },
    Paragraph(String),
    Code {
        language: String,
        text: String,
    },
    ListItem {
        marker: String,
        text: String,
        indent: usize,
        checked: Option<bool>,
    },
    Quote(String),
    Table {
        headings: Vec<String>,
        alignments: Vec<egui::Align>,
        rows: Vec<Vec<String>>,
    },
    Footnote {
        label: String,
        text: String,
    },
    Details {
        summary: String,
        content: String,
    },
    Rule,
}

#[derive(Default)]
struct MarkdownDocument {
    blocks: Vec<MarkdownBlock>,
    links: HashMap<String, String>,
}

#[derive(Clone, Copy)]
enum RenderMode {
    Documentation,
    Preview,
}

pub fn render(
    ui: &mut egui::Ui,
    markdown: &str,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
) {
    render_blocks(
        ui,
        markdown,
        highlighter,
        palette,
        RenderMode::Documentation,
    );
}

pub fn render_preview(
    ui: &mut egui::Ui,
    markdown: &str,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
) {
    let available_width = ui.available_width();
    let page_width = available_width.min(960.0).max(0.0);
    let page_margin = if page_width < 360.0 {
        6
    } else if page_width < 620.0 {
        18
    } else {
        42
    };
    let content_width = (page_width - f32::from(page_margin * 2) - 2.0).max(1.0);

    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
        egui::Frame::group(ui.style())
            .fill(palette.surface)
            .stroke(egui::Stroke::new(1.0, palette.border))
            .inner_margin(egui::Margin::same(page_margin))
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_min_width(content_width);
                    ui.set_max_width(content_width);
                    ui.spacing_mut().item_spacing.y = 12.0;
                    render_blocks(ui, markdown, highlighter, palette, RenderMode::Preview);
                });
            });
    });
}

pub fn undo_paste_autoindent(markdown: &str, indent_size: usize) -> String {
    // The old paste path copied each resulting line's indentation into the next line.
    let mut generated_indent = String::new();
    let mut restored = String::with_capacity(markdown.len());
    for (index, line) in markdown.split('\n').enumerate() {
        if index > 0 {
            restored.push('\n');
        }
        restored.push_str(line.strip_prefix(&generated_indent).unwrap_or(line));

        let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
        generated_indent.clear();
        generated_indent.push_str(&line[..indent_len]);
        if line.ends_with('{') {
            generated_indent.push_str(&" ".repeat(indent_size.clamp(1, 8)));
        }
    }
    restored
}

fn render_blocks(
    ui: &mut egui::Ui,
    markdown: &str,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
    mode: RenderMode,
) {
    let preview = matches!(mode, RenderMode::Preview);
    let document = parse_document(markdown);
    for (block_index, block) in document.blocks.into_iter().enumerate() {
        match block {
            MarkdownBlock::Heading { level, text } => {
                let size = heading_size(level, mode);
                if preview {
                    ui.add_space(if level == 1 { 18.0 } else { 10.0 });
                }
                render_inline(ui, &text, Some(size), true, palette, &document.links);
                ui.add_space(if preview { 8.0 } else { 3.0 });
            }
            MarkdownBlock::Paragraph(text) => {
                let size = preview.then_some(16.0);
                render_inline(ui, &text, size, false, palette, &document.links);
                ui.add_space(if preview { 10.0 } else { 5.0 });
            }
            MarkdownBlock::Code { language, text } => {
                render_code_block(ui, block_index, &language, &text, highlighter, palette);
                ui.add_space(if preview { 12.0 } else { 5.0 });
            }
            MarkdownBlock::ListItem {
                marker,
                text,
                indent,
                checked,
            } => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if preview {
                        ui.add_space(18.0 + indent.min(12) as f32 * 8.0);
                    }
                    if let Some(mut checked) = checked {
                        ui.add_enabled(false, egui::Checkbox::new(&mut checked, ""));
                    } else {
                        ui.label(RichText::new(marker).color(palette.accent));
                    }
                    let size = preview.then_some(16.0);
                    render_inline_contents(ui, &text, size, false, palette, &document.links);
                });
            }
            MarkdownBlock::Quote(text) => {
                let size = preview.then_some(16.0);
                if preview {
                    egui::Frame::group(ui.style())
                        .fill(palette.bg)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            render_quote(ui, &text, size, palette, &document.links);
                        });
                    ui.add_space(8.0);
                } else {
                    render_quote(ui, &text, size, palette, &document.links);
                    ui.add_space(3.0);
                }
            }
            MarkdownBlock::Rule => {
                ui.separator();
            }
            MarkdownBlock::Table {
                headings,
                alignments,
                rows,
            } => render_table(
                ui,
                block_index,
                &headings,
                &alignments,
                &rows,
                palette,
                &document.links,
            ),
            MarkdownBlock::Footnote { label, text } => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("[{label}] ")).color(palette.accent));
                    render_inline_contents(ui, &text, None, false, palette, &document.links);
                });
            }
            MarkdownBlock::Details { summary, content } => {
                egui::CollapsingHeader::new(summary).show(ui, |ui| {
                    render_blocks(ui, &content, highlighter, palette, mode);
                });
            }
        }
    }
}

fn heading_size(level: usize, mode: RenderMode) -> f32 {
    match (mode, level) {
        (RenderMode::Preview, 1) => 32.0,
        (RenderMode::Preview, 2) => 26.0,
        (RenderMode::Preview, 3) => 21.0,
        (RenderMode::Preview, _) => 18.0,
        (RenderMode::Documentation, 1) => 20.0,
        (RenderMode::Documentation, 2) => 18.0,
        (RenderMode::Documentation, 3) => 16.0,
        (RenderMode::Documentation, _) => 14.0,
    }
}

fn render_quote(
    ui: &mut egui::Ui,
    text: &str,
    size: Option<f32>,
    palette: &Palette,
    links: &HashMap<String, String>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new("│ ").color(palette.accent));
        render_inline_contents(ui, text, size, false, palette, links);
    });
}

fn render_table(
    ui: &mut egui::Ui,
    block_index: usize,
    headings: &[String],
    alignments: &[egui::Align],
    rows: &[Vec<String>],
    palette: &Palette,
    links: &HashMap<String, String>,
) {
    let width = (ui.available_width() / headings.len() as f32).max(100.0);
    egui::ScrollArea::horizontal()
        .id_salt(("markdown-table-scroll", block_index))
        .show(ui, |ui| {
            egui::Grid::new(("markdown-table", block_index))
                .striped(true)
                .show(ui, |ui| {
                    for row in std::iter::once(headings).chain(rows.iter().map(Vec::as_slice)) {
                        for (cell, alignment) in row.iter().zip(alignments) {
                            ui.with_layout(egui::Layout::top_down(*alignment), |ui| {
                                ui.set_min_width(width);
                                ui.set_max_width(width);
                                render_inline(ui, cell, None, false, palette, links);
                            });
                        }
                        ui.end_row();
                    }
                });
        });
}

fn parse_document(markdown: &str) -> MarkdownDocument {
    let mut document = MarkdownDocument::default();
    let mut paragraph = Vec::new();
    let mut footnotes = Vec::new();
    let lines: Vec<&str> = markdown.lines().collect();
    let mut list_indents = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let raw_line = lines[index];
        let raw_indent = raw_line.len() - raw_line.trim_start_matches(' ').len();
        if !raw_line.trim().is_empty() {
            while list_indents
                .last()
                .is_some_and(|indent| *indent > raw_indent)
            {
                list_indents.pop();
            }
        }
        let list_indent = list_indents.last().copied().unwrap_or(0);
        let line = strip_list_indent(raw_line, list_indent).unwrap_or("");
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start_matches(' ').len();

        if indent < 4
            && trimmed.starts_with("<details>")
            && let Some((summary, content, next_index)) = parse_details(&lines, index, list_indent)
        {
            flush_paragraph(&mut document.blocks, &mut paragraph);
            document
                .blocks
                .push(MarkdownBlock::Details { summary, content });
            index = next_index;
            continue;
        }

        if indent < 4 {
            if let Some((marker, marker_len, language)) = fence_marker(trimmed) {
                flush_paragraph(&mut document.blocks, &mut paragraph);
                let language = language.split_whitespace().next().unwrap_or("").to_owned();
                let mut code = Vec::new();
                index += 1;
                while index < lines.len() {
                    let Some(code_line) = strip_list_indent(lines[index], list_indent) else {
                        break;
                    };
                    let code_indent = code_line.len() - code_line.trim_start_matches(' ').len();
                    if code_indent < 4
                        && let Some((close_marker, close_len, suffix)) =
                            fence_marker(code_line.trim())
                    {
                        if close_marker == marker && close_len >= marker_len && suffix.is_empty() {
                            index += 1;
                            break;
                        }
                    }
                    let leading = code_line.len() - code_line.trim_start_matches(' ').len();
                    code.push(code_line[leading.min(indent)..].to_owned());
                    index += 1;
                }
                document.blocks.push(MarkdownBlock::Code {
                    language,
                    text: code.join("\n"),
                });
                continue;
            }
        }

        if !trimmed.is_empty()
            && (line.starts_with("    ") || line.starts_with('\t'))
            && paragraph.is_empty()
        {
            let mut code = Vec::new();
            while index < lines.len() {
                let Some(current) = strip_list_indent(lines[index], list_indent) else {
                    break;
                };
                if let Some(content) = current
                    .strip_prefix("    ")
                    .or_else(|| current.strip_prefix('\t'))
                {
                    code.push(content.to_owned());
                } else if current.trim().is_empty()
                    && index + 1 < lines.len()
                    && strip_list_indent(lines[index + 1], list_indent)
                        .is_some_and(|next| next.starts_with("    ") || next.starts_with('\t'))
                {
                    code.push(String::new());
                } else {
                    break;
                }
                index += 1;
            }
            document.blocks.push(MarkdownBlock::Code {
                language: String::new(),
                text: code.join("\n"),
            });
            continue;
        }

        if indent < 4
            && let Some((label, value)) = definition(trimmed)
        {
            flush_paragraph(&mut document.blocks, &mut paragraph);
            if let Some(label) = label.strip_prefix('^') {
                footnotes.push(MarkdownBlock::Footnote {
                    label: label.to_owned(),
                    text: value.to_owned(),
                });
            } else if let Some(target) = value.split_whitespace().next() {
                document
                    .links
                    .entry(normalize_reference(label))
                    .or_insert_with(|| target.trim_matches(&['<', '>'][..]).to_owned());
            }
            index += 1;
            continue;
        }

        if trimmed.is_empty() {
            flush_paragraph(&mut document.blocks, &mut paragraph);
        } else if paragraph.is_empty()
            && index + 1 < lines.len()
            && parse_heading(trimmed).is_none()
            && parse_list_item(trimmed).is_none()
            && !is_horizontal_rule(trimmed)
            && let Some(next) = strip_list_indent(lines[index + 1], list_indent)
            && let Some(level) = setext_level(next)
        {
            document.blocks.push(MarkdownBlock::Heading {
                level,
                text: trimmed.to_owned(),
            });
            index += 2;
            continue;
        } else if index + 1 < lines.len()
            && trimmed.contains('|')
            && let Some(next) = strip_list_indent(lines[index + 1], list_indent)
            && let Some(alignments) = table_alignments(next)
        {
            let headings = table_cells(trimmed);
            if headings.len() == alignments.len() {
                flush_paragraph(&mut document.blocks, &mut paragraph);
                index += 2;
                let mut rows = Vec::new();
                while index < lines.len() {
                    let Some(line) = strip_list_indent(lines[index], list_indent) else {
                        break;
                    };
                    if line.trim().is_empty() || !line.contains('|') {
                        break;
                    }
                    let mut row = table_cells(line);
                    row.resize(headings.len(), String::new());
                    row.truncate(headings.len());
                    rows.push(row);
                    index += 1;
                }
                document.blocks.push(MarkdownBlock::Table {
                    headings,
                    alignments,
                    rows,
                });
                continue;
            }
            paragraph.push(trimmed.to_owned());
        } else if let Some((level, heading)) = parse_heading(trimmed) {
            flush_paragraph(&mut document.blocks, &mut paragraph);
            document.blocks.push(MarkdownBlock::Heading {
                level,
                text: heading.to_owned(),
            });
        } else if is_horizontal_rule(trimmed) {
            flush_paragraph(&mut document.blocks, &mut paragraph);
            document.blocks.push(MarkdownBlock::Rule);
        } else if let Some((marker, text)) = parse_list_item(trimmed) {
            flush_paragraph(&mut document.blocks, &mut paragraph);
            list_indents.push(raw_indent + trimmed.len() - text.len());
            let (checked, text) = task_marker(text);
            document.blocks.push(MarkdownBlock::ListItem {
                marker,
                text: text.to_owned(),
                indent: raw_indent,
                checked,
            });
        } else if let Some(quote) = trimmed.strip_prefix("> ") {
            flush_paragraph(&mut document.blocks, &mut paragraph);
            document.blocks.push(MarkdownBlock::Quote(quote.to_owned()));
        } else {
            paragraph.push(trimmed.to_owned());
        }
        index += 1;
    }

    flush_paragraph(&mut document.blocks, &mut paragraph);
    document.blocks.extend(footnotes);
    document
}

fn strip_list_indent(line: &str, indent: usize) -> Option<&str> {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    if spaces >= indent {
        Some(&line[indent..])
    } else if line.trim().is_empty() {
        Some("")
    } else {
        None
    }
}

fn definition(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('[')?;
    let (label, value) = rest.split_once("]:")?;
    (!label.is_empty() && !value.trim().is_empty()).then_some((label, value.trim()))
}

fn parse_details(
    lines: &[&str],
    start: usize,
    list_indent: usize,
) -> Option<(String, String, usize)> {
    let mut source = String::new();
    let mut end = start;
    loop {
        let line = strip_list_indent(*lines.get(end)?, list_indent)?;
        if end > start {
            source.push('\n');
        }
        source.push_str(line);
        if line.contains("</details>") {
            break;
        }
        end += 1;
    }
    let (inner, trailing) = source
        .trim_start()
        .strip_prefix("<details>")?
        .split_once("</details>")?;
    if !trailing.trim().is_empty() {
        return None;
    }
    let inner = inner.trim_start();
    let (summary, content) = inner.strip_prefix("<summary>")?.split_once("</summary>")?;
    Some((
        summary.trim().to_owned(),
        content.trim().to_owned(),
        end + 1,
    ))
}

fn normalize_reference(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn setext_level(line: &str) -> Option<usize> {
    let line = line.trim();
    if !line.is_empty() && line.chars().all(|ch| ch == '=') {
        Some(1)
    } else if !line.is_empty() && line.chars().all(|ch| ch == '-') {
        Some(2)
    } else {
        None
    }
}

fn task_marker(text: &str) -> (Option<bool>, &str) {
    if let Some(rest) = text.strip_prefix("[ ] ") {
        (Some(false), rest)
    } else if let Some(rest) = text
        .strip_prefix("[x] ")
        .or_else(|| text.strip_prefix("[X] "))
    {
        (Some(true), rest)
    } else {
        (None, text)
    }
}

fn table_cells(line: &str) -> Vec<String> {
    let line = line.trim().strip_prefix('|').unwrap_or(line.trim());
    let line = if line.ends_with('|')
        && line[..line.len() - 1]
            .chars()
            .rev()
            .take_while(|ch| *ch == '\\')
            .count()
            % 2
            == 0
    {
        &line[..line.len() - 1]
    } else {
        line
    };
    let mut cells = vec![String::new()];
    let mut chars = line.chars().peekable();
    let mut in_code = false;
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            cells.last_mut().unwrap().push('|');
            chars.next();
        } else if ch == '`' {
            in_code = !in_code;
            cells.last_mut().unwrap().push(ch);
        } else if ch == '|' && !in_code {
            cells.push(String::new());
        } else {
            cells.last_mut().unwrap().push(ch);
        }
    }
    cells
        .into_iter()
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn table_alignments(line: &str) -> Option<Vec<egui::Align>> {
    table_cells(line)
        .into_iter()
        .map(|cell| {
            let dashes = cell.trim_matches(':');
            if dashes.len() < 3 || !dashes.chars().all(|ch| ch == '-') {
                return None;
            }
            Some(match (cell.starts_with(':'), cell.ends_with(':')) {
                (true, true) => egui::Align::Center,
                (false, true) => egui::Align::Max,
                _ => egui::Align::Min,
            })
        })
        .collect()
}

fn fence_marker(line: &str) -> Option<(char, usize, &str)> {
    let marker = line.chars().next()?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let marker_len = line.chars().take_while(|ch| *ch == marker).count();
    (marker_len >= 3).then(|| (marker, marker_len, line[marker_len..].trim()))
}

fn parse_heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|ch| *ch == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &line[level..];
    rest.starts_with(char::is_whitespace)
        .then(|| (level, rest.trim()))
}

fn is_horizontal_rule(line: &str) -> bool {
    let mut chars = line.chars().filter(|ch| !ch.is_whitespace());
    let Some(marker @ ('-' | '*' | '_')) = chars.next() else {
        return false;
    };
    chars.all(|ch| ch == marker) && line.chars().filter(|ch| *ch == marker).count() >= 3
}

fn parse_list_item(line: &str) -> Option<(String, &str)> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(text) = line.strip_prefix(marker) {
            return Some(("• ".to_owned(), text));
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        let rest = &line[digits..];
        let marker_len = rest
            .chars()
            .next()
            .filter(|ch| matches!(ch, '.' | ')'))
            .map_or(0, |_| 1);
        if marker_len > 0 && rest[marker_len..].starts_with(' ') {
            return Some((
                format!("{} ", &line[..digits + marker_len]),
                rest[marker_len + 1..].trim_start(),
            ));
        }
    }
    None
}

fn flush_paragraph(blocks: &mut Vec<MarkdownBlock>, lines: &mut Vec<String>) {
    if !lines.is_empty() {
        blocks.push(MarkdownBlock::Paragraph(lines.join(" ")));
        lines.clear();
    }
}

fn render_inline(
    ui: &mut egui::Ui,
    text: &str,
    size: Option<f32>,
    strong: bool,
    palette: &Palette,
    links: &HashMap<String, String>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        render_inline_contents(ui, text, size, strong, palette, links);
    });
}

fn render_inline_contents(
    ui: &mut egui::Ui,
    text: &str,
    size: Option<f32>,
    strong: bool,
    palette: &Palette,
    links: &HashMap<String, String>,
) {
    let mut rest = text;
    while !rest.is_empty() {
        let marker = ["**", "__", "~~", "`", "*", "_", "[", "!", "<", "\\"]
            .iter()
            .filter_map(|marker| rest.find(marker).map(|index| (index, *marker)))
            .min_by_key(|(index, marker)| (*index, usize::MAX - marker.len()));

        let Some((index, marker)) = marker else {
            add_text(ui, rest, size, strong, palette);
            break;
        };
        if index > 0 {
            add_text(ui, &rest[..index], size, strong, palette);
            rest = &rest[index..];
        }

        if marker == "\\" {
            if let Some(next) = rest[1..]
                .chars()
                .next()
                .filter(|ch| ch.is_ascii_punctuation())
            {
                add_text(ui, &rest[1..1 + next.len_utf8()], size, strong, palette);
                rest = &rest[1 + next.len_utf8()..];
                continue;
            }
        } else if marker == "`" {
            if let Some((content, consumed)) = parse_inline_code(rest) {
                let rich = RichText::new(content)
                    .monospace()
                    .color(palette.type_color)
                    .background_color(palette.bg);
                ui.label(size.map_or(rich.clone(), |size| rich.size(size)));
                rest = &rest[consumed..];
            } else {
                let count = rest.bytes().take_while(|byte| *byte == b'`').count();
                add_text(ui, &rest[..count], size, strong, palette);
                rest = &rest[count..];
            }
            continue;
        } else if marker == "!" && rest.starts_with("![") {
            if let Some((label, _, consumed)) = parse_link(&rest[1..], links) {
                ui.label(
                    RichText::new(format!("[Image: {label} — preview unavailable]"))
                        .color(palette.muted),
                );
                rest = &rest[consumed + 1..];
                continue;
            }
        } else if marker == "[" {
            if let Some(end) = rest.find(']')
                && let Some(label) = rest[1..end].strip_prefix('^')
            {
                ui.label(
                    RichText::new(format!("[{label}]"))
                        .small()
                        .color(palette.accent),
                );
                rest = &rest[end + 1..];
                continue;
            }
            if let Some((label, target, consumed)) = parse_link(rest, links) {
                render_link(ui, label, &target, palette);
                rest = &rest[consumed..];
                continue;
            }
        } else if marker == "<" {
            if let Some(end) = rest.find('>') {
                let target = &rest[1..end];
                if target.starts_with("https://") || target.starts_with("http://") {
                    render_link(ui, target, target, palette);
                    rest = &rest[end + 1..];
                    continue;
                }
            }
        } else if !matches!(marker, "!" | "<" | "\\")
            && let Some(end) = rest[marker.len()..].find(marker)
        {
            let content_start = marker.len();
            let content_end = content_start + end;
            let content = &rest[content_start..content_end];
            let rich = match marker {
                "**" | "__" => RichText::new(content).strong().color(palette.text),
                "~~" => RichText::new(content).strikethrough().color(palette.muted),
                _ => RichText::new(content).italics().color(palette.text),
            };
            ui.label(size.map_or(rich.clone(), |size| rich.size(size)));
            rest = &rest[content_end + marker.len()..];
            continue;
        }

        add_text(ui, marker, size, strong, palette);
        rest = &rest[marker.len()..];
    }
}

fn parse_inline_code(text: &str) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let opening = bytes.iter().take_while(|byte| **byte == b'`').count();
    if opening == 0 {
        return None;
    }
    let mut index = opening;
    while index < bytes.len() {
        if bytes[index] != b'`' {
            index += 1;
            continue;
        }
        let end = index
            + bytes[index..]
                .iter()
                .take_while(|byte| **byte == b'`')
                .count();
        if end - index == opening {
            let mut content = text[opening..index].replace('\n', " ");
            if content.starts_with(' ')
                && content.ends_with(' ')
                && content.chars().any(|ch| ch != ' ')
            {
                content.pop();
                content.remove(0);
            }
            return Some((content, end));
        }
        index = end;
    }
    None
}

fn parse_link<'a>(
    text: &'a str,
    links: &HashMap<String, String>,
) -> Option<(&'a str, String, usize)> {
    let label_end = text.find(']')?;
    let label = &text[1..label_end];
    let rest = &text[label_end + 1..];
    if let Some(rest) = rest.strip_prefix('(') {
        let end = rest.find(')')?;
        let target = rest[..end]
            .split_whitespace()
            .next()?
            .trim_matches(&['<', '>'][..]);
        Some((label, target.to_owned(), label_end + end + 3))
    } else if let Some(rest) = rest.strip_prefix('[') {
        let end = rest.find(']')?;
        let reference = if end == 0 { label } else { &rest[..end] };
        let target = links.get(&normalize_reference(reference))?;
        Some((label, target.clone(), label_end + end + 3))
    } else {
        let target = links.get(&normalize_reference(label))?;
        Some((label, target.clone(), label_end + 1))
    }
}

fn render_link(ui: &mut egui::Ui, label: &str, target: &str, palette: &Palette) {
    let text = RichText::new(label).color(palette.accent).underline();
    if target.starts_with("https://") || target.starts_with("http://") {
        ui.hyperlink_to(text, target);
    } else {
        ui.label(text).on_hover_text(target);
    }
}

fn add_text(ui: &mut egui::Ui, text: &str, size: Option<f32>, strong: bool, palette: &Palette) {
    let rich = if strong {
        RichText::new(text).strong().color(palette.text)
    } else {
        RichText::new(text).color(palette.text)
    };
    ui.label(size.map_or(rich.clone(), |size| rich.size(size)));
}

fn render_code_block(
    ui: &mut egui::Ui,
    block_index: usize,
    language: &str,
    source: &str,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
) {
    let path = language_path(language);
    let spans = if let Some(path) = path.as_deref() {
        match highlighter.highlight_path(Some(path), source) {
            Ok(spans) => spans,
            Err(error) => {
                ui.colored_label(
                    Color32::LIGHT_RED,
                    format!("Syntax highlighting failed: {error}"),
                );
                vec![Vec::new(); source.split('\n').count()]
            }
        }
    } else {
        vec![Vec::new(); source.split('\n').count()]
    };
    let lines: Vec<&str> = source.split('\n').collect();

    egui::Frame::group(ui.style())
        .fill(palette.bg)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_width(ui.available_width());
                if !language.is_empty() {
                    ui.label(
                        RichText::new(language.to_ascii_uppercase())
                            .small()
                            .strong()
                            .color(palette.muted),
                    );
                    ui.add_space(5.0);
                }
                egui::ScrollArea::horizontal()
                    .id_salt(("markdown-code", block_index))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (index, line) in lines.iter().enumerate() {
                            render_code_line(
                                ui,
                                line,
                                spans.get(index).map_or(&[], Vec::as_slice),
                                palette,
                            );
                        }
                    });
            });
        });
}

fn render_code_line(ui: &mut egui::Ui, line: &str, spans: &[HighlightSpan], palette: &Palette) {
    let chars: Vec<char> = line.chars().collect();
    let mut job = egui::text::LayoutJob::default();
    let mut next = 0;
    for span in spans {
        let start = span.start.max(next).min(chars.len());
        let end = span.end.min(chars.len());
        if next < start {
            add_code_text(&mut job, &chars, next, start, palette.text);
        }
        if start < end {
            add_code_text(
                &mut job,
                &chars,
                start,
                end,
                highlight_color(span.kind, palette),
            );
            next = end;
        }
    }
    if next < chars.len() {
        add_code_text(&mut job, &chars, next, chars.len(), palette.text);
    }
    if chars.is_empty() {
        add_code_text(&mut job, &[' '], 0, 1, palette.text);
    }
    ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
}

fn add_code_text(
    job: &mut egui::text::LayoutJob,
    chars: &[char],
    start: usize,
    end: usize,
    color: Color32,
) {
    let start = start.min(chars.len());
    let end = end.min(chars.len()).max(start);
    let text: String = chars[start..end].iter().collect();
    job.append(
        &text,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::monospace(14.0),
            color,
            ..Default::default()
        },
    );
}

fn language_path(language: &str) -> Option<PathBuf> {
    let extension = match language.trim().to_ascii_lowercase().as_str() {
        "rust" | "rs" => "rs",
        "typescript" | "ts" => "ts",
        "tsx" => "tsx",
        "javascript" | "js" => "js",
        "jsx" => "jsx",
        "python" | "py" => "py",
        "c" => "c",
        "cpp" | "c++" => "cpp",
        "csharp" | "c#" | "cs" => "cs",
        "go" => "go",
        "java" => "java",
        "kotlin" | "kt" => "kt",
        "html" => "html",
        "css" => "css",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "bash" | "sh" | "shell" => "sh",
        "markdown" | "md" => "md",
        "php" => "php",
        "ruby" | "rb" => "rb",
        "sql" => "sql",
        "swift" => "swift",
        "dart" => "dart",
        _ => return None,
    };
    let path = PathBuf::from(format!("hover.{extension}"));
    language_for_path(Path::new(&path)).map(|_| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lsp_hover_markdown_into_signature_and_documentation() {
        let blocks = parse_document(
            "## Signature\n\n```rust\nfn check() -> Result<bool, i32>\n```\nReturns `true`.",
        )
        .blocks;

        assert_eq!(
            blocks,
            [
                MarkdownBlock::Heading {
                    level: 2,
                    text: "Signature".to_owned()
                },
                MarkdownBlock::Code {
                    language: "rust".to_owned(),
                    text: "fn check() -> Result<bool, i32>".to_owned()
                },
                MarkdownBlock::Paragraph("Returns `true`.".to_owned())
            ]
        );
    }

    #[test]
    fn rust_hover_signature_highlights_builtin_and_generic_types() {
        let mut highlighter = SyntaxHighlighter::default();
        let source = "fn check(value: &str) -> Result<bool, i32>";
        let path = language_path("rust").expect("Rust fence language");
        let spans = highlighter
            .highlight_path(Some(&path), source)
            .expect("highlight Rust hover signature");

        let chars: Vec<char> = source.chars().collect();
        for type_name in ["str", "Result", "bool", "i32"] {
            let start_byte = source.find(type_name).expect("type name in signature");
            let start = source[..start_byte].chars().count();
            let end = start + type_name.chars().count();
            assert!(
                spans[0].iter().any(|span| {
                    span.kind == HighlightKind::Type && span.start <= start && span.end >= end
                }),
                "expected {type_name} to be type-highlighted in {chars:?}"
            );
        }
    }

    #[test]
    fn maps_common_fenced_language_names_to_highlightable_extensions() {
        assert_eq!(language_path("typescript"), Some(PathBuf::from("hover.ts")));
        assert_eq!(language_path("rust"), Some(PathBuf::from("hover.rs")));
        assert_eq!(language_path("unknown"), None);
    }

    #[test]
    fn preview_renderer_builds_a_page_for_mixed_markdown_blocks() {
        let context = egui::Context::default();
        let mut highlighter = SyntaxHighlighter::default();
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let mut output = context.run_ui(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                render_preview(
                    ui,
                    "# First heading\n\n## Second heading\n\n```rust\nfn main() {\n    run();\n}\n```\n\n| Left | Right |\n| --- | ---: |\n| one | two |\n\n![cat](image.png)",
                    &mut highlighter,
                    &palette,
                );
            });
        });

        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((text.galley.job.text.clone(), text.pos)),
                _ => None,
            })
            .collect();
        output.textures_delta.clear();
        let position = |value: &str| {
            texts
                .iter()
                .find(|(text, _)| text == value)
                .unwrap_or_else(|| panic!("missing {value:?} in {texts:?}"))
                .1
        };
        let first = position("First heading");
        let second = position("Second heading");
        let code = position("fn main() {");
        let indented = position("    run();");
        assert!(first.y < second.y && second.y < code.y && code.y < indented.y);
        assert!((code.x - indented.x).abs() < 1.0);
        let left = position("Left");
        let right = position("Right");
        let one = position("one");
        let two = position("two");
        assert!(left.x < right.x && one.x < two.x && left.y < one.y);
        assert!(texts.iter().any(|(text, _)| text.contains("Image: cat")));
    }

    #[test]
    fn inline_code_renders_in_code_boxes_and_preserves_backticks() {
        let context = egui::Context::default();
        let mut highlighter = SyntaxHighlighter::default();
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let mut output = context.run_ui(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                render_preview(
                    ui,
                    "Use `x < y` and `` `tick` `` with `**literal**`.",
                    &mut highlighter,
                    &palette,
                );
            });
        });
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    text.galley.job.sections[0].format.clone(),
                )),
                _ => None,
            })
            .collect();
        output.textures_delta.clear();
        for expected in ["x < y", "`tick`", "**literal**"] {
            let (_, format) = texts
                .iter()
                .find(|(text, _)| text == expected)
                .unwrap_or_else(|| panic!("missing {expected:?} in {texts:?}"));
            assert_eq!(format.font_id.family, egui::FontFamily::Monospace);
            assert_eq!(format.background, palette.bg);
        }
    }

    #[test]
    fn inline_code_requires_matching_delimiters_and_preserves_space_only_content() {
        assert_eq!(
            parse_inline_code("`` `literal` `` end"),
            Some(("`literal`".into(), 15))
        );
        assert_eq!(parse_inline_code("`   `"), Some(("   ".into(), 5)));
        assert_eq!(parse_inline_code("``unfinished `"), None);
    }

    #[test]
    fn parses_indented_and_fenced_code_without_losing_whitespace() {
        let document = parse_document(
            "    \n    fn main() {\n        run();\n    }\n\n~~~rust ignore\n    let x = 1;\n~~~\n",
        );
        assert_eq!(
            document.blocks,
            [
                MarkdownBlock::Code {
                    language: String::new(),
                    text: "fn main() {\n    run();\n}".into(),
                },
                MarkdownBlock::Code {
                    language: "rust".into(),
                    text: "    let x = 1;".into(),
                }
            ]
        );
    }

    #[test]
    fn fenced_code_supports_indented_fences_and_embedded_fence_markers() {
        let document = parse_document(
            "  ```rust ignore\n  fn main() {\n      run();\n  }\n  ```\n\n~~~markdown\n```json\n{\n  \"nested\": true\n}\n```\n~~~\n\n````text\n```\ninside\n```\n````\n\n## After\n",
        );
        assert_eq!(
            document.blocks,
            [
                MarkdownBlock::Code {
                    language: "rust".into(),
                    text: "fn main() {\n    run();\n}".into(),
                },
                MarkdownBlock::Code {
                    language: "markdown".into(),
                    text: "```json\n{\n  \"nested\": true\n}\n```".into(),
                },
                MarkdownBlock::Code {
                    language: "text".into(),
                    text: "```\ninside\n```".into(),
                },
                MarkdownBlock::Heading {
                    level: 2,
                    text: "After".into(),
                }
            ]
        );
    }

    #[test]
    fn code_examples_and_following_markdown_render_as_separate_blocks() {
        let source = "### Indented Code Block\n\n    fn main() {\n        println!(\"hello\");\n    }\n\n### Fenced Code Block (Rust)\n\n```rust\nfn next() {\n    run();\n}\n```\n\n### Fenced Code Block with Tildes\n\n~~~markdown\n```json\n{\"nested\": true}\n```\n~~~\n\n## Tables\n";
        let document = parse_document(source);
        assert!(
            matches!(&document.blocks[1], MarkdownBlock::Code { language, text }
            if language.is_empty() && text == "fn main() {\n    println!(\"hello\");\n}")
        );
        assert!(
            matches!(&document.blocks[2], MarkdownBlock::Heading { text, .. }
            if text == "Fenced Code Block (Rust)")
        );
        assert!(
            matches!(&document.blocks[3], MarkdownBlock::Code { language, text }
            if language == "rust" && text == "fn next() {\n    run();\n}")
        );
        assert!(
            matches!(&document.blocks[5], MarkdownBlock::Code { language, text }
            if language == "markdown" && text == "```json\n{\"nested\": true}\n```")
        );
        assert!(
            matches!(&document.blocks[6], MarkdownBlock::Heading { text, .. }
            if text == "Tables")
        );

        let context = egui::Context::default();
        let mut highlighter = SyntaxHighlighter::default();
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let mut output = context.run_ui(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                render_preview(ui, source, &mut highlighter, &palette);
            });
        });
        let code_boxes = output
            .shapes
            .iter()
            .filter(
                |shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.fill == palette.bg),
            )
            .count();
        let rendered: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        output.textures_delta.clear();
        assert!(code_boxes >= 3, "expected separate code boxes");
        assert!(
            rendered
                .iter()
                .any(|text| text == "Fenced Code Block (Rust)")
        );
        assert!(rendered.iter().any(|text| text == "Tables"));
        assert!(rendered.iter().any(|text| text == "    run();"));
    }

    #[test]
    fn indented_code_preserves_markdown_syntax_as_literal_text() {
        let document = parse_document(
            "    # A heading in code\n\n    ```rust\n    fn main() {}\n    ```\n\n## Outside\n",
        );
        assert_eq!(
            document.blocks,
            [
                MarkdownBlock::Code {
                    language: String::new(),
                    text: "# A heading in code\n\n```rust\nfn main() {}\n```".into(),
                },
                MarkdownBlock::Heading {
                    level: 2,
                    text: "Outside".into(),
                },
            ]
        );
    }

    #[test]
    fn unfinished_fenced_code_keeps_its_content() {
        let document = parse_document("```unknown\nfirst\n\n  second\n");
        assert_eq!(
            document.blocks,
            [MarkdownBlock::Code {
                language: "unknown".into(),
                text: "first\n\n  second".into(),
            }]
        );
    }

    #[test]
    fn long_code_lines_remain_single_unwrapped_lines() {
        let context = egui::Context::default();
        let mut highlighter = SyntaxHighlighter::default();
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let line = format!("    {}", "long_identifier_".repeat(100));
        let source = format!("```\n{line}\n```");
        let mut output = context.run_ui(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                ui.set_max_width(360.0);
                render_preview(ui, &source, &mut highlighter, &palette);
            });
        });
        let layout = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == line => Some((
                text.galley.rows.len(),
                text.galley.rect.width(),
                shape.clip_rect.width(),
            )),
            _ => None,
        });
        output.textures_delta.clear();
        let (rows, line_width, viewport_width) = layout.expect("long code line is rendered");
        assert_eq!(rows, 1);
        assert!(line_width > viewport_width);
    }

    #[test]
    fn parses_tasks_tables_and_setext_headings() {
        let document = parse_document(
            "Heading\n=======\n\n- [x] Done\n- [ ] Pending\n  - [X] Nested\n\n| A | B | C |\n| :--- | :---: | ---: |\n| one | `a|b` | escaped \\| pipe |\n",
        );
        assert!(
            matches!(&document.blocks[0], MarkdownBlock::Heading { level: 1, text } if text == "Heading")
        );
        assert!(matches!(
            &document.blocks[1],
            MarkdownBlock::ListItem {
                checked: Some(true),
                indent: 0,
                ..
            }
        ));
        assert!(matches!(
            &document.blocks[2],
            MarkdownBlock::ListItem {
                checked: Some(false),
                indent: 0,
                ..
            }
        ));
        assert!(matches!(
            &document.blocks[3],
            MarkdownBlock::ListItem {
                checked: Some(true),
                indent: 2,
                ..
            }
        ));
        assert!(
            matches!(&document.blocks[4], MarkdownBlock::Table { alignments, rows, .. }
            if alignments == &[egui::Align::Min, egui::Align::Center, egui::Align::Max]
            && rows == &[vec!["one", "`a|b`", "escaped | pipe"]])
        );
    }

    #[test]
    fn nested_list_content_does_not_swallow_following_sections_as_code() {
        let document = parse_document(
            "- Outer\n  - Inner\n    Continued paragraph.\n\n    ### Nested heading\n\n    ```rust\n    fn nested() {}\n    ```\n\n## Next section\n\n    actual_indented_code();\n",
        );
        assert!(
            matches!(&document.blocks[2], MarkdownBlock::Paragraph(text) if text == "Continued paragraph.")
        );
        assert!(
            matches!(&document.blocks[3], MarkdownBlock::Heading { level: 3, text } if text == "Nested heading")
        );
        assert!(
            matches!(&document.blocks[4], MarkdownBlock::Code { language, text }
            if language == "rust" && text == "fn nested() {}")
        );
        assert!(
            matches!(&document.blocks[5], MarkdownBlock::Heading { level: 2, text } if text == "Next section")
        );
        assert!(
            matches!(&document.blocks[6], MarkdownBlock::Code { language, text }
            if language.is_empty() && text == "actual_indented_code();")
        );
    }

    #[test]
    fn code_blocks_inside_lists_keep_their_relative_indentation() {
        let document = parse_document(
            "- Item\n\n      indented();\n\n  ```rust\n  fn example() {\n      ```\n  }\n  ```\n\n## After\n",
        );
        assert!(
            matches!(&document.blocks[1], MarkdownBlock::Code { language, text }
            if language.is_empty() && text == "indented();")
        );
        assert!(
            matches!(&document.blocks[2], MarkdownBlock::Code { language, text }
            if language == "rust" && text == "fn example() {\n    ```\n}")
        );
        assert!(
            matches!(&document.blocks[3], MarkdownBlock::Heading { level: 2, text }
            if text == "After")
        );
    }

    #[test]
    fn list_blocks_do_not_consume_dedented_content() {
        let document = parse_document(
            "- Item\n  Continuation\n---\n\n- Table\n  | Header |\n  | --- |\n  | Cell |\n| Outside |\n",
        );
        assert!(matches!(&document.blocks[1], MarkdownBlock::Paragraph(text)
            if text == "Continuation"));
        assert!(matches!(&document.blocks[2], MarkdownBlock::Rule));
        assert!(
            matches!(&document.blocks[4], MarkdownBlock::Table { rows, .. }
            if rows == &[vec!["Cell"]])
        );
        assert!(matches!(&document.blocks[5], MarkdownBlock::Paragraph(text)
            if text == "| Outside |"));
    }

    #[test]
    fn nested_list_continuation_and_later_heading_render_as_text() {
        let context = egui::Context::default();
        let mut highlighter = SyntaxHighlighter::default();
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let mut output = context.run_ui(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                render_preview(
                    ui,
                    "- Outer\n  - Inner\n    Continued paragraph.\n\n    ### Nested heading\n\n## Next section",
                    &mut highlighter,
                    &palette,
                );
            });
        });
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    text.galley.job.sections[0].format.font_id.size,
                    text.pos.y,
                )),
                _ => None,
            })
            .collect();
        output.textures_delta.clear();
        let find = |value: &str| {
            texts
                .iter()
                .find(|(text, _, _)| text == value)
                .unwrap_or_else(|| panic!("missing {value:?} in {texts:?}"))
        };
        let paragraph = find("Continued paragraph.");
        let nested = find("Nested heading");
        let next = find("Next section");
        assert!(paragraph.2 < nested.2 && nested.2 < next.2);
        assert!(nested.1 > paragraph.1 && next.1 > paragraph.1);
    }

    #[test]
    fn resolves_reference_links_and_keeps_footnotes_out_of_paragraphs() {
        let document = parse_document(
            "A [reference][Ref ID] and note[^one].\n\n[ref id]: https://example.com \"title\"\n[^one]: Note text\n",
        );
        assert_eq!(
            parse_link("[reference][Ref ID] rest", &document.links),
            Some(("reference", "https://example.com".into(), 19))
        );
        assert!(
            matches!(&document.blocks[1], MarkdownBlock::Footnote { label, text }
            if label == "one" && text == "Note text")
        );
    }

    #[test]
    fn parses_details_with_summary_but_leaves_other_html_literal() {
        let document = parse_document(
            "<details>\n<summary>More info</summary>\n\n**Details** here.\n</details>\n\n<script>no execution</script>",
        );
        assert!(
            matches!(&document.blocks[0], MarkdownBlock::Details { summary, content }
            if summary == "More info" && content == "**Details** here.")
        );
        assert!(matches!(&document.blocks[1], MarkdownBlock::Paragraph(text)
            if text == "<script>no execution</script>"));
    }
}
