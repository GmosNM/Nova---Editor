use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};
use tree_sitter_language_pack::{
    Pack, detect_language_from_path, get_highlights_query, get_injections_query, get_locals_query,
};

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

pub(super) fn syntax_cache_key(path: Option<&Path>, source: &str) -> String {
    let mut hash = 14695981039346656037u64;
    for byte in path
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
        .as_bytes()
    {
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
            .join("tree-sitter")
            .join(format!("{key}.json")),
    )
}

pub struct SyntaxHighlighter {
    pack: Pack,
    configurations: HashMap<String, HighlightConfiguration>,
    highlighter: Highlighter,
}

impl Default for SyntaxHighlighter {
    fn default() -> Self {
        Self {
            pack: Pack::new(),
            configurations: HashMap::new(),
            highlighter: Highlighter::new(),
        }
    }
}

impl SyntaxHighlighter {
    pub fn function_folds(
        &self,
        path: Option<&Path>,
        source: &str,
    ) -> Result<Vec<(usize, usize)>, String> {
        let Some(language) = path.and_then(language_for_path) else {
            return Ok(Vec::new());
        };
        if !matches!(
            language.as_str(),
            "rust"
                | "python"
                | "javascript"
                | "typescript"
                | "tsx"
                | "go"
                | "c"
                | "cpp"
                | "java"
                | "csharp"
        ) || !self.pack.has_parser(&language)
        {
            return Ok(Vec::new());
        }
        let mut parser = self
            .pack
            .parser(&language)
            .map_err(|error| format!("Could not load {language} parser: {error}"))?;
        let tree = parser
            .parse(source)
            .ok_or_else(|| format!("Could not parse {language} for function folding"))?;
        let lines: Vec<&str> = source.split('\n').collect();
        let mut pending = vec![tree.root_node()];
        let mut folds = Vec::new();
        while let Some(node) = pending.pop() {
            if matches!(
                node.kind().as_str(),
                "function_item"
                    | "function_definition"
                    | "function_declaration"
                    | "function_expression"
                    | "method_definition"
                    | "method_declaration"
                    | "constructor_declaration"
                    | "arrow_function"
            ) && let Some(body) = node.child_by_field_name("body")
            {
                let start = node.start_position().row;
                let position = body.end_position();
                let mut end = if position.column == 0 {
                    position.row.saturating_sub(1)
                } else {
                    position.row
                };
                if position.column > 0
                    && lines
                        .get(end)
                        .and_then(|line| line.get(position.column..))
                        .is_some_and(|tail| !tail.trim().is_empty())
                {
                    end = end.saturating_sub(1);
                }
                if end > start {
                    folds.push((start, end));
                }
            }
            for index in 0..node.named_child_count() {
                if let Some(child) = node.named_child(index as u32) {
                    pending.push(child);
                }
            }
        }
        folds.sort_unstable_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
        folds.dedup_by_key(|fold| fold.0);
        Ok(folds)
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
        let path = path.to_string_lossy();
        let Some(language_name) = detect_language_from_path(&path) else {
            return Ok(empty_lines());
        };
        if !self.pack.has_parser(&language_name) {
            return Ok(empty_lines());
        }

        self.configure_language(&language_name)?;
        let configuration = self
            .configurations
            .get(language_name)
            .ok_or_else(|| format!("No Tree-sitter configuration for {language_name}"))?;
        let events = self
            .highlighter
            .highlight(configuration, source.as_bytes(), None, None, |_| None)
            .map_err(|error| format!("Could not highlight {language_name}: {error}"))?;

        let mut active_highlights = Vec::new();
        let mut byte_spans = Vec::new();
        for event in events {
            match event.map_err(|error| format!("Could not highlight {language_name}: {error}"))? {
                HighlightEvent::HighlightStart(highlight) => {
                    active_highlights.push(highlight.0);
                }
                HighlightEvent::HighlightEnd => {
                    if active_highlights.pop().is_none() {
                        return Err("Tree-sitter returned an unmatched highlight end".to_owned());
                    }
                }
                HighlightEvent::Source { start, end } => {
                    if let Some(index) = active_highlights.last() {
                        let name = configuration.names().get(*index).ok_or_else(|| {
                            "Tree-sitter returned an unknown highlight".to_owned()
                        })?;
                        if let Some(kind) = kind_for_capture(name) {
                            byte_spans.push((start, end, kind));
                        }
                    }
                }
            }
        }

        Ok(split_spans_by_line(source, &byte_spans))
    }

    fn configure_language(&mut self, language_name: &str) -> Result<(), String> {
        if self.configurations.contains_key(language_name) {
            return Ok(());
        }

        let language = self
            .pack
            .language_cache_only(language_name)
            .map_err(|error| format!("Could not load {language_name} grammar: {error}"))?;
        let query = get_highlights_query(language_name)
            .ok_or_else(|| format!("No Tree-sitter highlight query for {language_name}"))?;
        let injections = get_injections_query(language_name).unwrap_or("");
        let locals = get_locals_query(language_name).unwrap_or("");
        let mut configuration =
            HighlightConfiguration::new(language, language_name, query, injections, locals)
                .map_err(|error| format!("Invalid {language_name} highlight query: {error}"))?;
        let names: Vec<String> = configuration
            .names()
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        configuration.configure(&names);
        self.configurations
            .insert(language_name.to_owned(), configuration);
        Ok(())
    }
}

pub fn language_for_path(path: &Path) -> Option<String> {
    detect_language_from_path(&path.to_string_lossy()).map(str::to_owned)
}

fn kind_for_capture(name: &str) -> Option<HighlightKind> {
    match name.split('.').next()? {
        "attribute" => Some(HighlightKind::Attribute),
        "boolean" => Some(HighlightKind::Boolean),
        "comment" => Some(HighlightKind::Comment),
        "constant" => Some(HighlightKind::Constant),
        "function" => Some(HighlightKind::Function),
        "keyword" => Some(HighlightKind::Keyword),
        "number" => Some(HighlightKind::Number),
        "operator" => Some(HighlightKind::Operator),
        "punctuation" => Some(HighlightKind::Punctuation),
        "string" => Some(HighlightKind::String),
        "type" | "constructor" | "tag" => Some(HighlightKind::Type),
        _ => None,
    }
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
    fn detects_languages_by_filename_extension() {
        for (path, expected) in [
            ("main.rs", "rust"),
            ("script.py", "python"),
            ("app.ts", "typescript"),
            ("view.html", "html"),
            ("data.json", "json"),
        ] {
            assert_eq!(
                language_for_path(Path::new(path)).as_deref(),
                Some(expected)
            );
        }
        assert_eq!(language_for_path(Path::new("notes.unknown")), None);
    }

    #[test]
    fn bundled_languages_are_highlightable_without_network_access() {
        let mut highlighter = SyntaxHighlighter::default();
        for (path, source) in [
            ("script.sh", "echo hello"),
            ("main.c", "int main() { return 0; }"),
            ("main.cpp", "int main() { return 0; }"),
            ("main.cs", "class Main { static void Run() {} }"),
            ("style.css", "body { color: red; }"),
            ("main.dart", "void main() {}"),
            ("main.go", "package main\nfunc main() {}"),
            ("index.html", "<div>Hello</div>"),
            (
                "Main.java",
                "class Main { public static void main(String[] args) {} }",
            ),
            ("app.js", "const answer = 42;"),
            ("data.json", r#"{"ready": true}"#),
            ("Main.kt", "fun main() {}"),
            ("README.md", "# Heading"),
            ("index.php", "<?php echo 'hello';"),
            ("script.py", "def greet():\n    return 'hello'"),
            ("main.rb", "def greet\n  'hello'\nend"),
            ("main.rs", "fn main() { let answer = 42; }"),
            ("query.sql", "select 1;"),
            ("main.swift", "func main() {}"),
            ("Cargo.toml", "name = 'editor'"),
            ("app.tsx", "const App = () => <div />;"),
            ("app.ts", "const answer: number = 42;"),
            ("config.yaml", "ready: true"),
        ] {
            let path = Path::new(path);
            let language = language_for_path(path).expect("known language extension");
            assert!(
                highlighter.pack.has_parser(&language),
                "expected bundled parser for {language}"
            );
            let spans = highlighter
                .highlight_path(Some(path), source)
                .expect("highlight source");
            assert_eq!(spans.len(), source.split('\n').count());
        }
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
    fn function_folding_uses_syntax_not_braces_in_strings_or_comments() {
        let highlighter = SyntaxHighlighter::default();
        let rust = "fn outer() {\n    let x = \"}\";\n    fn inner() {\n        println!(\"{\");\n    }\n}\nfn next() {}";
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("main.rs")), rust)
                .unwrap(),
            [(0, 5), (2, 4)]
        );
        let python = "def greet(name):\n    return name\n\nprint('done')";
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("script.py")), python)
                .unwrap(),
            [(0, 1)]
        );
        let js = "function f() {\n  return 1;\n}\nconst other = 2;";
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("app.js")), js)
                .unwrap(),
            [(0, 2)]
        );
        let same_line = "fn first() {\n  work();\n} fn second() {}";
        assert_eq!(
            highlighter
                .function_folds(Some(Path::new("main.rs")), same_line)
                .unwrap(),
            [(0, 1)]
        );
        assert!(highlighter.function_folds(None, rust).unwrap().is_empty());
    }

    #[test]
    fn function_folding_supports_bundled_language_grammars() {
        let highlighter = SyntaxHighlighter::default();
        for (path, source, expected) in [
            (
                "main.go",
                "package main\nfunc f() {\n println(1)\n}\n",
                (1, 3),
            ),
            ("main.c", "int f() {\n return 1;\n}\n", (0, 2)),
            ("main.cpp", "int f() {\n return 1;\n}\n", (0, 2)),
            (
                "Main.java",
                "class Main {\n void f() {\n  go();\n }\n}",
                (1, 3),
            ),
            (
                "Main.cs",
                "class Main {\n void F() {\n  Go();\n }\n}",
                (1, 3),
            ),
            ("app.ts", "function f(): number {\n return 1;\n}", (0, 2)),
            ("app.tsx", "function F() {\n return <div/>;\n}", (0, 2)),
        ] {
            assert_eq!(
                highlighter
                    .function_folds(Some(Path::new(path)), source)
                    .unwrap(),
                [expected],
                "{path}"
            );
        }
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
