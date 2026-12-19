use std::collections::HashSet;

use crate::tabs::CursorPosition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnippetStop {
    pub index: usize,
    pub start: CursorPosition,
    pub end: CursorPosition,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SnippetExpansion {
    pub text: String,
    pub stops: Vec<SnippetStop>,
}

#[derive(Clone, Debug)]
pub(crate) struct SnippetContext<'a> {
    pub file_name: &'a str,
    pub selected_text: &'a str,
    pub indent: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnippetTemplate {
    Function,
    ForLoop,
    IfElse,
    Match,
    Class,
    Test,
    Log,
    TryCatch,
}

impl SnippetTemplate {
    pub(crate) const ALL: [Self; 8] = [
        Self::Function,
        Self::ForLoop,
        Self::IfElse,
        Self::Match,
        Self::Class,
        Self::Test,
        Self::Log,
        Self::TryCatch,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Function => "Snippet: Function",
            Self::ForLoop => "Snippet: For loop",
            Self::IfElse => "Snippet: If/else",
            Self::Match => "Snippet: Match/switch",
            Self::Class => "Snippet: Class/struct",
            Self::Test => "Snippet: Test",
            Self::Log => "Snippet: Log",
            Self::TryCatch => "Snippet: Try/catch or match result",
        }
    }

    pub(crate) fn body(self, extension: Option<&str>) -> &'static str {
        let language = Language::from_extension(extension);
        match (self, language) {
            (Self::Function, Language::Rust) => "fn ${1:name}(${2:args}) {\n    ${0}\n}",
            (Self::Function, Language::Python) => "def ${1:name}(${2:args}):\n    ${0:pass}",
            (Self::Function, Language::JavaScript) => {
                "function ${1:name}(${2:args}) {\n    ${0}\n}"
            }
            (Self::Function, Language::Go) => "func ${1:name}(${2:args}) ${3:error} {\n    ${0}\n}",
            (Self::Function, Language::JavaLike) => {
                "${3:void} ${1:name}(${2:args}) {\n    ${0}\n}"
            }
            (Self::Function, Language::CSharp) => {
                "${3:void} ${1:Name}(${2:args}) {\n    ${0}\n}"
            }
            (Self::Function, Language::Ruby) => "def ${1:name}(${2:args})\n  ${0}\nend",
            (Self::Function, Language::Generic) => "${1:function} ${2:name}(${3:args}) {\n    ${0}\n}",
            (Self::ForLoop, Language::Rust) => "for ${1:item} in ${2:iter} {\n    ${0}\n}",
            (Self::ForLoop, Language::Python) => "for ${1:item} in ${2:iterable}:\n    ${0:pass}",
            (Self::ForLoop, Language::JavaScript) => {
                "for (const ${1:item} of ${2:items}) {\n    ${0}\n}"
            }
            (Self::ForLoop, Language::Go) => {
                "for ${1:index}, ${2:item} := range ${3:items} {\n    ${0}\n}"
            }
            (Self::ForLoop, Language::JavaLike | Language::CSharp) => {
                "for (${1:var} ${2:item} : ${3:items}) {\n    ${0}\n}"
            }
            (Self::ForLoop, Language::Ruby) => {
                "${2:items}.each do |${1:item}|\n  ${0}\nend"
            }
            (Self::ForLoop, Language::Generic) => "for (${1:item} : ${2:items}) {\n    ${0}\n}",
            (Self::IfElse, Language::Rust) => {
                "if ${1:condition} {\n    ${2}\n} else {\n    ${0}\n}"
            }
            (Self::IfElse, Language::Python) => {
                "if ${1:condition}:\n    ${2:pass}\nelse:\n    ${0:pass}"
            }
            (Self::IfElse, Language::Ruby) => {
                "if ${1:condition}\n  ${2}\nelse\n  ${0}\nend"
            }
            (Self::IfElse, Language::JavaScript | Language::JavaLike | Language::CSharp | Language::Go | Language::Generic) => {
                "if (${1:condition}) {\n    ${2}\n} else {\n    ${0}\n}"
            }
            (Self::Match, Language::Rust) => {
                "match ${1:value} {\n    ${2:pattern} => ${3:expression},\n    _ => ${0},\n}"
            }
            (Self::Match, Language::Python) => {
                "match ${1:value}:\n    case ${2:pattern}:\n        ${3:pass}\n    case _:\n        ${0:pass}"
            }
            (Self::Match, Language::Go) => {
                "switch ${1:value} {\ncase ${2:value1}:\n    ${3}\ndefault:\n    ${0}\n}"
            }
            (Self::Match, Language::Ruby) => {
                "case ${1:value}\nwhen ${2:pattern}\n  ${3}\nelse\n  ${0}\nend"
            }
            (Self::Match, Language::JavaScript | Language::JavaLike | Language::CSharp | Language::Generic) => {
                "switch (${1:value}) {\n    case ${2:value1}:\n        ${3}\n        break;\n    default:\n        ${0}\n}"
            }
            (Self::Class, Language::Rust) => {
                "struct ${1:Name} {\n    ${2:field}: ${3:Type},\n}"
            }
            (Self::Class, Language::Python) => {
                "class ${1:Name}:\n    def __init__(self, ${2:value}) -> None:\n        ${0:pass}"
            }
            (Self::Class, Language::Go) => {
                "type ${1:Name} struct {\n    ${2:Field} ${3:Type}\n}"
            }
            (Self::Class, Language::JavaLike | Language::CSharp) => {
                "class ${1:Name} {\n    ${2:field}: ${3:Type};\n}"
            }
            (Self::Class, Language::Ruby) => {
                "class ${1:Name}\n  def initialize(${2:value})\n    ${0}\n  end\nend"
            }
            (Self::Class, Language::JavaScript | Language::Generic) => {
                "class ${1:Name} {\n    constructor(${2:args}) {\n        ${0}\n    }\n}"
            }
            (Self::Test, Language::Rust) => {
                "#[test]\nfn ${1:test_name}() {\n    ${0:assert_eq!(left, right);}\n}"
            }
            (Self::Test, Language::Python) => {
                "def test_${1:name}():\n    ${0:assert True}"
            }
            (Self::Test, Language::Go) => {
                "func Test${1:Name}(t *testing.T) {\n    ${0}\n}"
            }
            (Self::Test, Language::Ruby) => {
                "def test_${1:name}\n  ${0:assert true}\nend"
            }
            (Self::Test, Language::JavaScript | Language::JavaLike | Language::CSharp | Language::Generic) => {
                "test('${1:name}', () => {\n    ${0:expect(true).toBe(true);}\n});"
            }
            (Self::Log, Language::Rust) => "println!(\"${1:message}: {:?}\", ${2:value});",
            (Self::Log, Language::Python) => "print(f\"${1:message}: {${2:value}!r}\")",
            (Self::Log, Language::Go) => "fmt.Println(\"${1:message}\", ${2:value})",
            (Self::Log, Language::CSharp) => "Console.WriteLine(\"${1:message}\", ${2:value});",
            (Self::Log, Language::Ruby) => "puts \"${1:message}: #{${2:value}}\"",
            (Self::Log, Language::JavaScript | Language::JavaLike | Language::Generic) => {
                "console.log('${1:message}', ${2:value});"
            }
            (Self::TryCatch, Language::Rust) => {
                "match ${1:result} {\n    Ok(${2:value}) => ${3:value},\n    Err(${4:error}) => ${0:return Err(error.into())},\n}"
            }
            (Self::TryCatch, Language::Python) => {
                "try:\n    ${1:result = operation()}\nexcept ${2:Exception} as ${3:error}:\n    ${0:raise}"
            }
            (Self::TryCatch, Language::Go) => {
                "${1:result}, err := ${2:operation()}\nif err != nil {\n    ${0:return err}\n}"
            }
            (Self::TryCatch, Language::Ruby) => {
                "begin\n  ${1}\nrescue ${2:StandardError} => ${3:error}\n  ${0}\nend"
            }
            (Self::TryCatch, Language::JavaScript | Language::JavaLike | Language::CSharp | Language::Generic) => {
                "try {\n    ${1}\n} catch (${2:error}) {\n    ${0}\n}"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Rust,
    Python,
    JavaScript,
    Go,
    JavaLike,
    CSharp,
    Ruby,
    Generic,
}

impl Language {
    fn from_extension(extension: Option<&str>) -> Self {
        match extension.map(str::to_ascii_lowercase).as_deref() {
            Some("rs") => Self::Rust,
            Some("py" | "pyi") => Self::Python,
            Some("js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs") => Self::JavaScript,
            Some("go") => Self::Go,
            Some("java" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "kt" | "kts" | "swift" | "php") => {
                Self::JavaLike
            }
            Some("cs") => Self::CSharp,
            Some("rb" | "rake") => Self::Ruby,
            _ => Self::Generic,
        }
    }
}

pub(crate) fn expand_snippet(template: &str, ctx: &SnippetContext<'_>) -> SnippetExpansion {
    let chars: Vec<char> = template.chars().collect();
    let mut builder = Builder {
        text: String::new(),
        row: 0,
        col: 0,
        indent: ctx.indent,
        ctx: ctx.clone(),
        stops: Vec::new(),
        stop_indices: HashSet::new(),
    };
    let mut index = 0;
    builder.parse_until(&chars, &mut index, None);
    if !builder.stop_indices.contains(&0) {
        let position = CursorPosition {
            row: builder.row,
            col: builder.col,
        };
        builder.record_stop(0, position, position);
    }
    let mut stops = builder.stops;
    stops.sort_by_key(|stop| (stop.index == 0, stop.index));
    SnippetExpansion {
        text: builder.text,
        stops,
    }
}

struct Builder<'a> {
    text: String,
    row: usize,
    col: usize,
    indent: &'a str,
    ctx: SnippetContext<'a>,
    stops: Vec<SnippetStop>,
    stop_indices: HashSet<usize>,
}

impl Builder<'_> {
    fn position(&self) -> CursorPosition {
        CursorPosition {
            row: self.row,
            col: self.col,
        }
    }

    fn push_text(&mut self, text: &str) {
        for ch in text.chars() {
            if ch == '\n' {
                self.text.push('\n');
                self.row += 1;
                self.col = 0;
                if !self.indent.is_empty() {
                    self.text.push_str(self.indent);
                    self.col = self.indent.chars().count();
                }
            } else {
                self.text.push(ch);
                self.col += 1;
            }
        }
    }

    fn record_stop(&mut self, index: usize, start: CursorPosition, end: CursorPosition) {
        self.stop_indices.insert(index);
        self.stops.push(SnippetStop { index, start, end });
    }

    fn parse_until(&mut self, chars: &[char], index: &mut usize, terminator: Option<char>) {
        let mut nested = 0usize;
        while *index < chars.len() {
            let ch = chars[*index];
            if let Some(terminator) = terminator {
                if ch == terminator && nested == 0 {
                    *index += 1;
                    return;
                }
                if ch == '{' {
                    nested += 1;
                } else if ch == '}' {
                    nested = nested.saturating_sub(1);
                }
            }
            if ch == '\\' {
                if let Some(&next) = chars.get(*index + 1)
                    && matches!(next, '$' | '}' | '{' | '\\' | ',' | '|')
                {
                    self.push_text(&next.to_string());
                    *index += 2;
                    continue;
                }
                self.push_text("\\");
                *index += 1;
                continue;
            }
            if ch == '$' {
                *index += 1;
                self.parse_dollar(chars, index);
                continue;
            }
            self.push_text(&ch.to_string());
            *index += 1;
        }
    }

    fn parse_dollar(&mut self, chars: &[char], index: &mut usize) {
        let Some(&next) = chars.get(*index) else {
            self.push_text("$");
            return;
        };
        if next.is_ascii_digit() {
            let mut value = String::new();
            while let Some(&ch) = chars.get(*index)
                && ch.is_ascii_digit()
            {
                value.push(ch);
                *index += 1;
            }
            let stop = value.parse::<usize>().unwrap_or(0);
            let position = self.position();
            self.record_stop(stop, position, position);
            return;
        }
        if next == '{' {
            *index += 1;
            self.parse_braced(chars, index);
            return;
        }
        if next.is_ascii_alphabetic() || next == '_' {
            let mut name = String::new();
            while let Some(&ch) = chars.get(*index)
                && (ch.is_ascii_alphanumeric() || ch == '_')
            {
                name.push(ch);
                *index += 1;
            }
            let value = self.variable_value(&name);
            self.push_text(&value);
            return;
        }
        self.push_text("$");
    }

    fn parse_braced(&mut self, chars: &[char], index: &mut usize) {
        let Some(&first) = chars.get(*index) else {
            self.push_text("${");
            return;
        };
        if first.is_ascii_digit() {
            let mut value = String::new();
            while let Some(&ch) = chars.get(*index)
                && ch.is_ascii_digit()
            {
                value.push(ch);
                *index += 1;
            }
            let stop = value.parse::<usize>().unwrap_or(0);
            match chars.get(*index) {
                Some(':') => {
                    *index += 1;
                    let start = self.position();
                    self.parse_until(chars, index, Some('}'));
                    let end = self.position();
                    self.record_stop(stop, start, end);
                }
                Some('|') => {
                    *index += 1;
                    let start = self.position();
                    let choice = self.parse_choice(chars, index);
                    self.push_text(&choice);
                    let end = self.position();
                    self.record_stop(stop, start, end);
                }
                Some('}') => {
                    *index += 1;
                    let position = self.position();
                    self.record_stop(stop, position, position);
                }
                _ => {
                    self.push_text("${");
                    self.push_text(&value);
                }
            }
            return;
        }
        if first.is_ascii_alphabetic() || first == '_' {
            let mut name = String::new();
            while let Some(&ch) = chars.get(*index)
                && (ch.is_ascii_alphanumeric() || ch == '_')
            {
                name.push(ch);
                *index += 1;
            }
            let mut default = String::new();
            if chars.get(*index) == Some(&':') {
                *index += 1;
                let start_index = *index;
                let mut depth = 0usize;
                while *index < chars.len() {
                    match chars[*index] {
                        '{' => depth += 1,
                        '}' if depth == 0 => break,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    *index += 1;
                }
                default = chars[start_index..*index].iter().collect();
            }
            if chars.get(*index) == Some(&'}') {
                *index += 1;
            }
            let value = self.variable_value(&name);
            if value.is_empty() {
                self.push_text(&default);
            } else {
                self.push_text(&value);
            }
            return;
        }
        self.push_text("${");
    }

    fn parse_choice(&mut self, chars: &[char], index: &mut usize) -> String {
        let mut first = String::new();
        let mut collecting_first = true;
        let mut pending = String::new();
        while *index < chars.len() {
            let ch = chars[*index];
            if ch == '|' && chars.get(*index + 1) == Some(&'}') {
                *index += 2;
                break;
            }
            if ch == ',' {
                if collecting_first {
                    first = std::mem::take(&mut pending);
                    collecting_first = false;
                } else {
                    pending.clear();
                }
                *index += 1;
                continue;
            }
            pending.push(ch);
            *index += 1;
        }
        if collecting_first {
            pending
        } else {
            first
        }
    }

    fn variable_value(&self, name: &str) -> String {
        match name {
            "TM_FILENAME" => self.ctx.file_name.to_owned(),
            "TM_FILENAME_BASE" => self
                .ctx
                .file_name
                .rsplit_once('.')
                .map_or(self.ctx.file_name, |(base, _)| base)
                .to_owned(),
            "TM_SELECTED_TEXT" => self.ctx.selected_text.to_owned(),
            "CURRENT_YEAR" => "2026".to_owned(),
            _ => String::new(),
        }
    }
}
