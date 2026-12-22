use std::path::Path;

use crate::extensions::manifest::LanguageContribution;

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

impl IndentStyle {
    fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "braces" => Self::Braces,
            "python" => Self::Python,
            "shell" => Self::Shell,
            "ruby" => Self::Ruby,
            "yaml" => Self::Yaml,
            "sql" => Self::Sql,
            "markup" => Self::Markup,
            "none" => Self::None,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Braces => "braces",
            Self::Python => "python",
            Self::Shell => "shell",
            Self::Ruby => "ruby",
            Self::Yaml => "yaml",
            Self::Sql => "sql",
            Self::Markup => "markup",
            Self::None => "none",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageProfile {
    pub id: String,
    pub label: String,
    pub line_comment: Option<String>,
    pub block_comment: Option<(String, String)>,
    pub indent: IndentStyle,
    pub prefer_tabs: bool,
    pub pairs: Vec<(char, char)>,
    pub extra_word_chars: Vec<char>,
    pub formatter: Option<String>,
    pub tab_size: Option<usize>,
    pub indent_size: Option<usize>,
}

fn default_pairs() -> Vec<(char, char)> {
    vec![
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('"', '"'),
        ('\'', '\''),
    ]
}

impl Default for LanguageProfile {
    fn default() -> Self {
        Self {
            id: "plaintext".to_owned(),
            label: "Plain Text".to_owned(),
            line_comment: Some("//".to_owned()),
            block_comment: Some(("/*".to_owned(), "*/".to_owned())),
            indent: IndentStyle::Braces,
            prefer_tabs: false,
            pairs: default_pairs(),
            extra_word_chars: Vec::new(),
            formatter: None,
            tab_size: None,
            indent_size: None,
        }
    }
}

impl LanguageProfile {
    pub fn from_contribution(contribution: &LanguageContribution) -> Self {
        let id = contribution.id.trim().to_owned();
        let label = if contribution.label.trim().is_empty() {
            id.clone()
        } else {
            contribution.label.trim().to_owned()
        };
        let pairs = contribution
            .bracket_pairs
            .as_ref()
            .map(|pairs| {
                pairs
                    .iter()
                    .filter_map(|(open, close)| {
                        Some((open.chars().next()?, close.chars().next()?))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(default_pairs);
        let extra_word_chars = contribution
            .extra_word_chars
            .iter()
            .filter_map(|chars| chars.chars().next())
            .collect();
        Self {
            id,
            label,
            line_comment: contribution
                .line_comment
                .clone()
                .filter(|marker| !marker.trim().is_empty()),
            block_comment: contribution.block_comment.as_ref().and_then(|block| {
                (!block.start.is_empty() && !block.end.is_empty())
                    .then(|| (block.start.clone(), block.end.clone()))
            }),
            indent: contribution
                .indent_style
                .as_deref()
                .and_then(IndentStyle::parse)
                .unwrap_or(IndentStyle::Braces),
            prefer_tabs: contribution.prefer_tabs.unwrap_or(false),
            pairs,
            extra_word_chars,
            formatter: contribution
                .formatter
                .clone()
                .filter(|formatter| !formatter.trim().is_empty()),
            tab_size: contribution.tab_size,
            indent_size: contribution.indent_size,
        }
    }

    pub fn closing_for(&self, ch: char) -> Option<char> {
        self.pairs
            .iter()
            .find(|(open, _)| *open == ch)
            .map(|(_, close)| *close)
    }

    pub fn is_closing(&self, ch: char) -> bool {
        self.pairs
            .iter()
            .any(|(open, close)| *close == ch && *open != ch)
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

/// Resolves a profile for a path from language contributions supplied by
/// extensions. Core only provides the neutral plain-text fallback.
pub fn profile_for_path_from_contributions(
    path: Option<&Path>,
    contributions: &[LanguageContribution],
) -> LanguageProfile {
    let Some(path) = path else {
        return LanguageProfile::default();
    };
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_ascii_lowercase);
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.trim_start_matches('.').to_ascii_lowercase());
    for contribution in contributions {
        if contribution.id.trim().is_empty() {
            continue;
        }
        if let Some(file_name) = &file_name
            && contribution
                .filenames
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(file_name))
        {
            return LanguageProfile::from_contribution(contribution);
        }
        if let Some(extension) = &extension
            && contribution.extensions.iter().any(|candidate| {
                candidate.trim_start_matches('.').eq_ignore_ascii_case(extension)
            })
        {
            return LanguageProfile::from_contribution(contribution);
        }
    }
    LanguageProfile::default()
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

    fn contribution(
        id: &str,
        extensions: &[&str],
        indent_style: &str,
        line_comment: Option<&str>,
        block_comment: Option<(&str, &str)>,
    ) -> LanguageContribution {
        LanguageContribution {
            id: id.to_owned(),
            label: id.to_owned(),
            extensions: extensions.iter().map(|ext| (*ext).to_owned()).collect(),
            line_comment: line_comment.map(str::to_owned),
            block_comment: block_comment.map(|(start, end)| {
                crate::extensions::manifest::BlockCommentContribution {
                    start: start.to_owned(),
                    end: end.to_owned(),
                }
            }),
            indent_style: Some(indent_style.to_owned()),
            ..Default::default()
        }
    }

    #[test]
    fn profiles_come_from_language_contributions() {
        let contributions = vec![
            contribution("python", &[".py"], "python", Some("#"), None),
            contribution("html", &[".html"], "markup", None, Some(("<!--", "-->"))),
        ];
        let python = profile_for_path_from_contributions(Some(Path::new("script.py")), &contributions);
        assert_eq!(python.id, "python");
        assert_eq!(python.newline_indent("def greet():", ""), (true, false));
        assert_eq!(python.indent_unit(4), "    ");
        let html = profile_for_path_from_contributions(Some(Path::new("index.html")), &contributions);
        assert_eq!(html.newline_indent("<div>", "</div>"), (true, true));
        let unknown =
            profile_for_path_from_contributions(Some(Path::new("notes.xyz")), &contributions);
        assert_eq!(unknown.id, "plaintext");
        assert_eq!(unknown.block_comment.as_ref().map(|(a, b)| (a.as_str(), b.as_str())), Some(("/*", "*/")));
    }

    #[test]
    fn contribution_pairs_and_word_chars_are_honoured() {
        let mut css = contribution("css", &[".css"], "braces", None, Some(("/*", "*/")));
        css.extra_word_chars = vec!["-".to_owned()];
        css.bracket_pairs = Some(vec![
            ("(".to_owned(), ")".to_owned()),
            ("\"".to_owned(), "\"".to_owned()),
        ]);
        let profile = LanguageProfile::from_contribution(&css);
        assert!(profile.is_word_char('-'));
        assert_eq!(profile.closing_for('('), Some(')'));
        assert_eq!(profile.closing_for('{'), None);
    }
}
