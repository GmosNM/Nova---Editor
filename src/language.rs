use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentStyle {
    Braces,
    Python,
    Shell,
    Ruby,
    Yaml,
    Sql,
    Markup,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanguageProfile {
    pub id: &'static str,
    pub label: &'static str,
    pub line_comment: Option<&'static str>,
    pub block_comment: Option<(&'static str, &'static str)>,
    pub indent: IndentStyle,
    pub prefer_tabs: bool,
    pub pairs: &'static [(char, char)],
    pub extra_word_chars: &'static [char],
    pub formatter: Option<&'static str>,
}

const ALL_PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
];
const CURLY_QUOTE_PAIRS: &[(char, char)] = &[('{', '}'), ('[', ']'), ('"', '"')];
const MARKUP_PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
];
const SQL_PAIRS: &[(char, char)] = &[('(', ')'), ('\'', '\'')];
const JSON_PAIRS: &[(char, char)] = &[('{', '}'), ('[', ']'), ('"', '"')];
const CSS_WORD: &[char] = &['-'];
const JS_WORD: &[char] = &['$'];
const SHELL_WORD: &[char] = &['-'];
const POWERSHELL_WORD: &[char] = &['-', '$'];

pub const DEFAULT_PROFILE: LanguageProfile = LanguageProfile {
    id: "plaintext",
    label: "Plain Text",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: None,
};

pub const RUST: LanguageProfile = LanguageProfile {
    id: "rust",
    label: "Rust",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("rustfmt"),
};

pub const PYTHON: LanguageProfile = LanguageProfile {
    id: "python",
    label: "Python",
    line_comment: Some("#"),
    block_comment: None,
    indent: IndentStyle::Python,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("ruff format"),
};

pub const JAVASCRIPT: LanguageProfile = LanguageProfile {
    id: "javascript",
    label: "JavaScript",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: JS_WORD,
    formatter: Some("prettier"),
};

pub const TYPESCRIPT: LanguageProfile = LanguageProfile {
    id: "typescript",
    label: "TypeScript",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: JS_WORD,
    formatter: Some("prettier"),
};

pub const GO: LanguageProfile = LanguageProfile {
    id: "go",
    label: "Go",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: true,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("gofmt"),
};

pub const C: LanguageProfile = LanguageProfile {
    id: "c",
    label: "C",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("clang-format"),
};

pub const CPP: LanguageProfile = LanguageProfile {
    id: "cpp",
    label: "C++",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("clang-format"),
};

pub const CSHARP: LanguageProfile = LanguageProfile {
    id: "csharp",
    label: "C#",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("dotnet format"),
};

pub const JAVA: LanguageProfile = LanguageProfile {
    id: "java",
    label: "Java",
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("google-java-format"),
};

pub const JSON: LanguageProfile = LanguageProfile {
    id: "json",
    label: "JSON",
    line_comment: None,
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: JSON_PAIRS,
    extra_word_chars: &[],
    formatter: Some("jq"),
};

pub const YAML: LanguageProfile = LanguageProfile {
    id: "yaml",
    label: "YAML",
    line_comment: Some("#"),
    block_comment: None,
    indent: IndentStyle::Yaml,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("prettier"),
};

pub const TOML: LanguageProfile = LanguageProfile {
    id: "toml",
    label: "TOML",
    line_comment: Some("#"),
    block_comment: None,
    indent: IndentStyle::None,
    prefer_tabs: false,
    pairs: CURLY_QUOTE_PAIRS,
    extra_word_chars: &[],
    formatter: Some("taplo"),
};

pub const MARKDOWN: LanguageProfile = LanguageProfile {
    id: "markdown",
    label: "Markdown",
    line_comment: None,
    block_comment: Some(("<!--", "-->")),
    indent: IndentStyle::None,
    prefer_tabs: false,
    pairs: &[('(', ')'), ('[', ']'), ('"', '"')],
    extra_word_chars: &[],
    formatter: Some("prettier"),
};

pub const HTML: LanguageProfile = LanguageProfile {
    id: "html",
    label: "HTML",
    line_comment: None,
    block_comment: Some(("<!--", "-->")),
    indent: IndentStyle::Markup,
    prefer_tabs: false,
    pairs: MARKUP_PAIRS,
    extra_word_chars: &[],
    formatter: Some("prettier"),
};

pub const CSS: LanguageProfile = LanguageProfile {
    id: "css",
    label: "CSS",
    line_comment: None,
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: CSS_WORD,
    formatter: Some("prettier"),
};

pub const SQL: LanguageProfile = LanguageProfile {
    id: "sql",
    label: "SQL",
    line_comment: Some("--"),
    block_comment: Some(("/*", "*/")),
    indent: IndentStyle::Sql,
    prefer_tabs: false,
    pairs: SQL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("sqlfmt"),
};

pub const BASH: LanguageProfile = LanguageProfile {
    id: "bash",
    label: "Bash",
    line_comment: Some("#"),
    block_comment: None,
    indent: IndentStyle::Shell,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: SHELL_WORD,
    formatter: Some("shfmt"),
};

pub const POWERSHELL: LanguageProfile = LanguageProfile {
    id: "powershell",
    label: "PowerShell",
    line_comment: Some("#"),
    block_comment: Some(("<#", "#>")),
    indent: IndentStyle::Braces,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: POWERSHELL_WORD,
    formatter: Some("Invoke-Formatter"),
};

pub const RUBY: LanguageProfile = LanguageProfile {
    id: "ruby",
    label: "Ruby",
    line_comment: Some("#"),
    block_comment: None,
    indent: IndentStyle::Ruby,
    prefer_tabs: false,
    pairs: ALL_PAIRS,
    extra_word_chars: &[],
    formatter: Some("rubocop -A"),
};

pub const ALL_PROFILES: &[&LanguageProfile] = &[
    &RUST,
    &PYTHON,
    &JAVASCRIPT,
    &TYPESCRIPT,
    &GO,
    &C,
    &CPP,
    &CSHARP,
    &JAVA,
    &JSON,
    &YAML,
    &TOML,
    &MARKDOWN,
    &HTML,
    &CSS,
    &SQL,
    &BASH,
    &POWERSHELL,
    &RUBY,
];

pub fn profile_for_language(language: &str) -> Option<&'static LanguageProfile> {
    let language = language.to_ascii_lowercase();
    Some(match language.as_str() {
        "rust" | "rs" => &RUST,
        "python" | "py" | "python3" => &PYTHON,
        "javascript" | "js" | "jsx" | "mjs" | "cjs" => &JAVASCRIPT,
        "typescript" | "ts" | "tsx" => &TYPESCRIPT,
        "go" | "golang" => &GO,
        "c" | "h" => &C,
        "cpp" | "c++" | "cxx" | "cc" | "hpp" | "hxx" => &CPP,
        "csharp" | "c_sharp" | "c#" | "cs" => &CSHARP,
        "java" => &JAVA,
        "json" | "jsonc" => &JSON,
        "yaml" | "yml" => &YAML,
        "toml" => &TOML,
        "markdown" | "md" | "mdx" => &MARKDOWN,
        "html" | "htm" | "xhtml" | "vue" | "svelte" => &HTML,
        "css" | "scss" | "less" => &CSS,
        "sql" | "postgres" | "postgresql" | "mysql" | "sqlite" => &SQL,
        "bash" | "sh" | "shell" | "zsh" | "fish" => &BASH,
        "powershell" | "ps1" | "pwsh" | "psm1" | "psd1" => &POWERSHELL,
        "ruby" | "rb" => &RUBY,
        _ => return None,
    })
}

pub fn profile_for_extension(extension: &str) -> Option<&'static LanguageProfile> {
    profile_for_language(extension)
}

pub fn profile_for_path(path: Option<&Path>) -> &'static LanguageProfile {
    path.and_then(|path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .and_then(profile_for_extension)
    })
    .unwrap_or(&DEFAULT_PROFILE)
}

impl LanguageProfile {
    pub fn closing_for(&self, ch: char) -> Option<char> {
        self.pairs
            .iter()
            .find(|(open, _)| *open == ch)
            .map(|(_, close)| *close)
    }

    pub fn is_closing(&self, ch: char) -> bool {
        self.pairs.iter().any(|(open, close)| *close == ch && *open != ch)
    }

    pub fn is_word_char(&self, ch: char) -> bool {
        ch.is_alphanumeric() || ch == '_' || self.extra_word_chars.contains(&ch)
    }

    pub fn indent_unit(&self, indent_size: usize) -> String {
        let indent_size = indent_size.clamp(1, 8);
        if self.prefer_tabs {
            "\t".to_owned()
        } else {
            " ".repeat(indent_size)
        }
    }

    pub fn newline_indent(&self, before: &str, after: &str) -> (bool, bool) {
        let before = before.trim_end();
        let after = after.trim_start();
        let keyword_before = before
            .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .rfind(|word| !word.is_empty())
            .unwrap_or("");
        let first_keyword = before
            .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .find(|word| !word.is_empty())
            .unwrap_or("");
        let keyword_after = after
            .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .find(|word| !word.is_empty())
            .unwrap_or("");
        match self.indent {
            IndentStyle::Braces => (before.ends_with('{'), after.starts_with('}')),
            IndentStyle::Python => (before.ends_with(':') && !before.ends_with("::"), false),
            IndentStyle::Shell => (
                before.ends_with('{') || matches!(keyword_before, "then" | "do"),
                after.starts_with('}')
                    || matches!(keyword_after, "fi" | "done" | "esac" | "else" | "elif"),
            ),
            IndentStyle::Ruby => (
                matches!(
                    first_keyword,
                    "def" | "class"
                        | "module"
                        | "if"
                        | "unless"
                        | "while"
                        | "until"
                        | "for"
                        | "case"
                        | "begin"
                ) || matches!(keyword_before, "do"),
                matches!(
                    keyword_after,
                    "end" | "else" | "elsif" | "when" | "rescue" | "ensure"
                ),
            ),
            IndentStyle::Yaml => (before.ends_with(':'), false),
            IndentStyle::Sql => (
                before.ends_with('(')
                    || matches!(
                        keyword_before.to_ascii_uppercase().as_str(),
                        "BEGIN" | "THEN" | "ELSE" | "LOOP"
                    ),
                after.starts_with(')')
                    || matches!(keyword_after.to_ascii_uppercase().as_str(), "END" | "ELSE"),
            ),
            IndentStyle::Markup => {
                let opens = markup_opens_tag(before);
                let closes = after.starts_with("</");
                (opens, closes)
            }
            IndentStyle::None => (false, false),
        }
    }
}

fn markup_opens_tag(before: &str) -> bool {
    let Some(tag_start) = before.rfind('<') else {
        return false;
    };
    let Some(tag) = before.get(tag_start..) else {
        return false;
    };
    let tag = tag.trim_end();
    if !tag.ends_with('>') || tag.starts_with("</") || tag.starts_with("<!") || tag.ends_with("/>") {
        return false;
    }
    let name: String = tag[1..]
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | ':'))
        .collect();
    let name = name.to_ascii_lowercase();
    !name.is_empty()
        && !matches!(
            name.as_str(),
            "area"
                | "base"
                | "br"
                | "col"
                | "embed"
                | "hr"
                | "img"
                | "input"
                | "link"
                | "meta"
                | "param"
                | "source"
                | "track"
                | "wbr"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_class_profiles_cover_roadmap_languages() {
        for (path, id) in [
            ("main.rs", "rust"),
            ("script.py", "python"),
            ("app.ts", "typescript"),
            ("app.js", "javascript"),
            ("main.go", "go"),
            ("main.c", "c"),
            ("main.cpp", "cpp"),
            ("Program.cs", "csharp"),
            ("Main.java", "java"),
            ("data.json", "json"),
            ("config.yaml", "yaml"),
            ("Cargo.toml", "toml"),
            ("README.md", "markdown"),
            ("index.html", "html"),
            ("style.css", "css"),
            ("query.sql", "sql"),
            ("script.sh", "bash"),
            ("script.ps1", "powershell"),
        ] {
            let profile = profile_for_path(Some(Path::new(path)));
            assert_eq!(profile.id, id, "{path}");
            assert!(profile.formatter.is_some(), "{path} needs a formatter hint");
            assert!(
                profile.line_comment.is_some() || profile.block_comment.is_some(),
                "{path} needs comment syntax"
            );
        }
    }

    #[test]
    fn profiles_drive_language_specific_indentation_and_brackets() {
        assert_eq!(PYTHON.newline_indent("def greet():", ""), (true, false));
        assert_eq!(RUBY.newline_indent("if ready", "end"), (true, true));
        assert_eq!(BASH.newline_indent("if ready; then", "fi"), (true, true));
        assert_eq!(YAML.newline_indent("items:", ""), (true, false));
        assert_eq!(SQL.newline_indent("SELECT (", ""), (true, false));
        assert_eq!(HTML.newline_indent("<div>", "</div>"), (true, true));
        assert_eq!(HTML.newline_indent("<br>", ""), (false, false));
        assert_eq!(GO.indent_unit(4), "\t");
        assert_eq!(PYTHON.indent_unit(4), "    ");
        assert_eq!(JSON.closing_for('{'), Some('}'));
        assert_eq!(JSON.closing_for('('), None);
        assert_eq!(SQL.closing_for('\''), Some('\''));
        assert!(CSS.is_word_char('-'));
        assert!(JAVASCRIPT.is_word_char('$'));
        assert!(!RUST.is_word_char('-'));
    }
}
