use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HighlightKind {
    Attribute,
    Boolean,
    Comment,
    Constant,
    Function,
    Keyword,
    Number,
    Operator,
    Punctuation,
    String,
    Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub kind: HighlightKind,
}

pub struct SyntaxCacheUpdate {
    pub source: String,
    pub folds: Result<Vec<(usize, usize)>, String>,
    pub spans: Result<Vec<Vec<HighlightSpan>>, String>,
    pub parse_ms: f64,
}

#[cfg(test)]
pub(super) fn syntax_cache_key(path: Option<&Path>, source: &str) -> String {
    syntax_cache_key_with_grammar(path, source, "")
}

pub(super) fn syntax_cache_key_with_grammar(
    path: Option<&Path>,
    source: &str,
    grammar_fingerprint: &str,
) -> String {
    let mut hash = 14695981039346656037u64;
    for byte in path
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
        .as_bytes()
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    hash ^= 0xff;
    hash = hash.wrapping_mul(1099511628211);
    for byte in grammar_fingerprint.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    for byte in source.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{hash:016x}")
}

pub(super) fn syntax_cache_path(workspace: Option<&Path>, key: &str) -> Option<PathBuf> {
    let root = workspace?;
    Some(
        root.join(".nova")
            .join("cache")
            .join("syntax")
            .join(format!("{key}.json")),
    )
}

pub struct SyntaxHighlighter {
    extension_grammars: Vec<crate::extensions::ContributedGrammar>,
}

impl Default for SyntaxHighlighter {
    fn default() -> Self {
        Self {
            extension_grammars: Vec::new(),
        }
    }
}

impl SyntaxHighlighter {
    pub fn set_extension_grammars(
        &mut self,
        grammars: Vec<crate::extensions::ContributedGrammar>,
    ) {
        self.extension_grammars = grammars;
    }

    pub fn has_grammar_for_language(&self, language: &str) -> bool {
        self.extension_grammars.iter().any(|grammar| {
            grammar.language.eq_ignore_ascii_case(language)
                || grammar.grammar.language.eq_ignore_ascii_case(language)
        })
    }

    pub fn function_folds(
        &self,
        path: Option<&Path>,
        source: &str,
    ) -> Result<Vec<(usize, usize)>, String> {
        let Some(path) = path else {
            return Ok(Vec::new());
        };
        if crate::extensions::extension_grammar_for_path(&self.extension_grammars, path).is_none() {
            return Ok(Vec::new());
        }
        Ok(compute_folds(source))
    }

    pub fn highlight_path(
        &mut self,
        path: Option<&Path>,
        source: &str,
    ) -> Result<Vec<Vec<HighlightSpan>>, String> {
        let empty_lines = || vec![Vec::new(); source.split('\n').count()];
        let Some(path) = path else {
            return Ok(empty_lines());
        };
        let Some(contributed) =
            crate::extensions::extension_grammar_for_path(&self.extension_grammars, path)
        else {
            return Ok(empty_lines());
        };
        let spans = contributed.grammar.highlight(source);
        Ok(split_spans_by_line(source, &spans))
    }
}

fn compute_folds(source: &str) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = source.split('\n').collect();
    let cleaned = sanitize_lines(&lines);
    let mut folds = Vec::new();
    let brace_language = lines.iter().any(|line| {
        let trimmed = line.trim_start();
        !(trimmed.starts_with("def ") || trimmed.starts_with("async def "))
            || trimmed.contains('{')
    });
    if brace_language {
        for (index, line) in lines.iter().enumerate() {
            let clean_line = cleaned.get(index).map(String::as_str).unwrap_or("");
            if !line_opens_function(line, clean_line) || !clean_line.contains('{') {
                continue;
            }
            if let Some((start, end)) = brace_fold(&cleaned, index) {
                folds.push((start, end));
            }
        }
    }
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let is_python_fn = trimmed.starts_with("def ") || trimmed.starts_with("async def ");
        if !is_python_fn {
            continue;
        }
        let base_indent = line.chars().take_while(|ch| *ch == ' ' || *ch == '\t').count();
        let mut end = index;
        for (offset, candidate) in lines.iter().enumerate().skip(index + 1) {
            if candidate.trim().is_empty() {
                continue;
            }
            let indent = candidate
                .chars()
                .take_while(|ch| *ch == ' ' || *ch == '\t')
                .count();
            if indent <= base_indent {
                break;
            }
            end = offset;
        }
        if end > index {
            folds.push((index, end));
        }
    }
    folds.sort_unstable_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
    folds.dedup_by_key(|fold| fold.0);
    folds
}

fn line_opens_function(raw: &str, cleaned: &str) -> bool {
    let trimmed = raw.trim_start();
    if trimmed.starts_with("def ") || trimmed.starts_with("async def ") {
        return false;
    }
    let code = cleaned.trim();
    let lower = code.to_ascii_lowercase();
    if lower.starts_with("if ")
        || lower.starts_with("if(")
        || lower.starts_with("for ")
        || lower.starts_with("for(")
        || lower.starts_with("while ")
        || lower.starts_with("while(")
        || lower.starts_with("switch ")
        || lower.starts_with("switch(")
        || lower.starts_with("catch")
        || lower.starts_with("else")
        || lower.starts_with("do ")
        || lower.starts_with("match ")
        || lower.starts_with("try")
        || lower.starts_with("class ")
        || lower.starts_with("struct ")
        || lower.starts_with("enum ")
        || lower.starts_with("interface ")
        || lower.starts_with("impl ")
        || lower.starts_with("namespace ")
        || lower.starts_with("module ")
    {
        return false;
    }
    if code.contains("fn ")
        || code.contains("func ")
        || code.contains("function ")
        || code.contains("fun ")
        || code.trim_end_matches('{').trim_end().contains('(')
    {
        return code.contains('{');
    }
    false
}

fn brace_fold(cleaned: &[String], start: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut saw_open = false;
    for (offset, line) in cleaned.iter().enumerate().skip(start) {
        let mut closing_tail = false;
        for (index, ch) in line.char_indices() {
            match ch {
                '{' => {
                    depth += 1;
                    saw_open = true;
                }
                '}' => {
                    depth -= 1;
                    if saw_open && depth <= 0 {
                        let tail = line[index + ch.len_utf8()..].trim();
                        if !tail.is_empty() {
                            closing_tail = true;
                        }
                        let end = if closing_tail {
                            offset.saturating_sub(1)
                        } else {
                            offset
                        };
                        return (end > start).then_some((start, end));
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn sanitize_lines(lines: &[&str]) -> Vec<String> {
    let mut result = Vec::with_capacity(lines.len());
    let mut block_comment = false;
    for line in lines {
        let mut out = String::new();
        let chars: Vec<char> = line.chars().collect();
        let mut index = 0usize;
        let mut quote: Option<char> = None;
        let mut escaped = false;
        while index < chars.len() {
            let ch = chars[index];
            if block_comment {
                if ch == '*' && chars.get(index + 1) == Some(&'/') {
                    block_comment = false;
                    index += 2;
                } else {
                    index += 1;
                }
                continue;
            }
            if let Some(active) = quote {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == active {
                    quote = None;
                }
                index += 1;
                continue;
            }
            if ch == '/' && chars.get(index + 1) == Some(&'/') {
                break;
            }
            if ch == '/' && chars.get(index + 1) == Some(&'*') {
                block_comment = true;
                index += 2;
                continue;
            }
            if matches!(ch, '"' | '\'' | '`') {
                quote = Some(ch);
                out.push(' ');
                index += 1;
                continue;
            }
            out.push(ch);
            index += 1;
        }
        result.push(out);
    }
    result
}

fn split_spans_by_line(
    source: &str,
    spans: &[(usize, usize, HighlightKind)],
) -> Vec<Vec<HighlightSpan>> {
    let mut line_starts = vec![0];
    for (index, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            line_starts.push(index + 1);
        }
    }
    let mut lines = vec![Vec::new(); line_starts.len()];

    for &(start, end, kind) in spans {
        let mut row = line_starts
            .partition_point(|line_start| *line_start <= start)
            .saturating_sub(1);

        while row < line_starts.len() {
            let line_start = line_starts[row];
            let next_line_start = line_starts.get(row + 1).copied();
            let line_end = next_line_start.map_or(source.len(), |next| next - 1);
            let span_start = start.max(line_start);
            let span_end = end.min(line_end);
            if span_start < span_end {
                lines[row].push(HighlightSpan {
                    start: source[line_start..span_start].chars().count(),
                    end: source[line_start..span_end].chars().count(),
                    kind,
                });
            }
            if next_line_start.is_none_or(|next| end <= next) {
                break;
            }
            row += 1;
        }
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::grammar::parse_textmate;

    fn highlighter_for(language: &str, extensions: &[&str]) -> SyntaxHighlighter {
        let grammar = parse_textmate(
            r#"{
                "scopeName": "source.sample",
                "patterns": [
                    { "match": "//.*$", "name": "comment.line" },
                    { "begin": "\"", "end": "\"", "name": "string.quoted" },
                    { "match": "\\b(fn|def|function|let|return)\\b", "name": "keyword.control" },
                    { "match": "\\b([A-Za-z_][A-Za-z0-9_]*)\\s*(?=\\()", "captures": { "1": { "name": "entity.name.function" } } },
                    { "match": "\\b[0-9]+\\b", "name": "constant.numeric" }
                ]
            }"#,
        )
        .unwrap();
        let mut highlighter = SyntaxHighlighter::default();
        highlighter.set_extension_grammars(vec![crate::extensions::ContributedGrammar {
            language: language.to_owned(),
            extensions: extensions.iter().map(|ext| (*ext).to_owned()).collect(),
            filenames: Vec::new(),
            fingerprint: "test".to_owned(),
            grammar,
        }]);
        highlighter
    }

    #[test]
    fn syntax_cache_key_changes_with_source_and_path() {
        let rust = Path::new("main.rs");
        let first = syntax_cache_key(Some(rust), "fn main() {}");
        let same = syntax_cache_key(Some(rust), "fn main() {}");
        let changed = syntax_cache_key(Some(rust), "fn other() {}");
        let other_path = syntax_cache_key(Some(Path::new("lib.rs")), "fn main() {}");
        assert_eq!(first, same);
        assert_ne!(first, changed);
        assert_ne!(first, other_path);
    }

    #[test]
    fn unsupported_and_untitled_documents_use_plain_text() {
        let mut highlighter = SyntaxHighlighter::default();
        let spans = highlighter
            .highlight_path(Some(Path::new("notes.unknown")), "plain text")
            .expect("unknown extensions should remain editable");
        assert_eq!(spans, [Vec::new()]);
        let spans = highlighter
            .highlight_path(None, "untitled")
            .expect("untitled documents should remain editable");
        assert_eq!(spans, [Vec::new()]);
    }

    #[test]
    fn extension_grammar_highlights_and_folds_without_builtin_parsers() {
        let mut highlighter = highlighter_for("sample", &["sample"]);
        let source = "fn outer() {\n  let x = \"}\"; // }\n  return x;\n}\n";
        let spans = highlighter
            .highlight_path(Some(Path::new("main.sample")), source)
            .unwrap();
        assert_eq!(spans.len(), 5);
        assert!(spans[0].iter().any(|span| span.kind == HighlightKind::Keyword));
        assert!(spans[0].iter().any(|span| span.kind == HighlightKind::Function));
        assert!(spans[1].iter().any(|span| span.kind == HighlightKind::Comment));
        assert!(spans[1].iter().any(|span| span.kind == HighlightKind::String));
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("main.sample")), source)
                .unwrap(),
            [(0, 3)]
        );
    }

    #[test]
    fn folding_handles_python_indentation_and_ignores_braces_in_strings() {
        let highlighter = highlighter_for("sample", &["sample", "py"]);
        let python = "def greet(name):\n    return name\n\nprint('done')";
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("script.py")), python)
                .unwrap(),
            [(0, 1)]
        );
        let rust = "fn outer() {\n    let x = \"}\";\n    fn inner() {\n        println!(\"{\");\n    }\n}\nfn next() {}";
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("main.sample")), rust)
                .unwrap(),
            [(0, 5), (2, 4)]
        );
        let same_line = "fn first() {\n  work();\n} fn second() {}";
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("main.sample")), same_line)
                .unwrap(),
            [(0, 1)]
        );
    }

    #[test]
    fn splitting_highlight_spans_preserves_unicode_character_columns() {
        let source = "café\nnext";
        let lines = split_spans_by_line(source, &[(3, 5, HighlightKind::String)]);
        assert_eq!(
            lines[0],
            [HighlightSpan {
                start: 3,
                end: 4,
                kind: HighlightKind::String,
            }]
        );
        assert!(lines[1].is_empty());
    }
}
