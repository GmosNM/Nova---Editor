use std::collections::BTreeMap;

/// Editor state used to evaluate `when` clauses on extension menus, keybindings
/// and views. Unknown keys are absent (falsy) so expressions degrade safely.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextState {
    pub editor_focused: bool,
    pub editor_text_focus: bool,
    pub explorer_focused: bool,
    pub terminal_focused: bool,
    pub debug_active: bool,
    pub is_windows: bool,
    pub is_mac: bool,
    pub is_linux: bool,
    pub is_web: bool,
    pub has_workspace: bool,
    pub workspace_trusted: bool,
    pub in_workspace: bool,
    pub is_untitled: bool,
    pub resource_scheme: Option<String>,
    pub resource_extname: Option<String>,
    pub resource_language: Option<String>,
    pub resource_filename: Option<String>,
    pub resource_dirname: Option<String>,
    pub custom: BTreeMap<String, String>,
}

impl ContextState {
    pub fn platform_default() -> Self {
        Self {
            is_windows: cfg!(target_os = "windows"),
            is_mac: cfg!(target_os = "macos"),
            is_linux: cfg!(target_os = "linux"),
            ..Self::default()
        }
    }

    fn value(&self, key: &str) -> Option<String> {
        if let Some(value) = self.custom.get(key) {
            return Some(value.clone());
        }
        let flag = |value: bool| Some(if value { "true" } else { "false" }.to_owned());
        match key {
            "editorFocus" => flag(self.editor_focused),
            "editorTextFocus" | "textInputFocus" => flag(self.editor_text_focus),
            "explorerViewletFocus" | "filesExplorerFocus" | "explorerFocus" => {
                flag(self.explorer_focused)
            }
            "terminalFocus" => flag(self.terminal_focused),
            "inDebugMode" => flag(self.debug_active),
            "isWindows" => flag(self.is_windows),
            "isMac" | "isMacOS" => flag(self.is_mac),
            "isLinux" => flag(self.is_linux),
            "isWeb" => flag(self.is_web),
            "workspaceFolderCount" => {
                if self.has_workspace {
                    Some("1".to_owned())
                } else {
                    Some("0".to_owned())
                }
            }
            "hasWorkspace" | "workspaceFolderExists" => flag(self.has_workspace),
            "workspaceTrusted" | "isWorkspaceTrusted" => flag(self.workspace_trusted),
            "resourceIsInWorkspace" | "inWorkspace" => flag(self.in_workspace),
            "resourceIsUntitled" | "isUntitled" => flag(self.is_untitled),
            "resourceScheme" => self.resource_scheme.clone(),
            "resourceExtname" => self.resource_extname.clone(),
            "resourceLanguage" | "editorLangId" => self.resource_language.clone(),
            "resourceFilename" => self.resource_filename.clone(),
            "resourceDirname" => self.resource_dirname.clone(),
            _ => None,
        }
    }

    fn truthy(&self, key: &str) -> bool {
        match self.value(key) {
            Some(value) => {
                let trimmed = value.trim();
                !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("false")
            }
            None => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    And,
    Or,
    Not,
    LParen,
    RParen,
    Eq,
    Ne,
    Match,
    Word(String),
    Quoted(String),
    Pattern(String),
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        match ch {
            '&' => {
                if chars.get(index + 1) == Some(&'&') {
                    tokens.push(Token::And);
                    index += 2;
                } else {
                    return Err("expected '&&'".to_owned());
                }
            }
            '|' => {
                if chars.get(index + 1) == Some(&'|') {
                    tokens.push(Token::Or);
                    index += 2;
                } else {
                    return Err("expected '||'".to_owned());
                }
            }
            '!' => {
                if chars.get(index + 1) == Some(&'=') {
                    tokens.push(Token::Ne);
                    index += if chars.get(index + 2) == Some(&'=') { 3 } else { 2 };
                } else {
                    tokens.push(Token::Not);
                    index += 1;
                }
            }
            '=' => {
                if chars.get(index + 1) == Some(&'=') {
                    tokens.push(Token::Eq);
                    index += if chars.get(index + 2) == Some(&'=') { 3 } else { 2 };
                } else if chars.get(index + 1) == Some(&'~') {
                    tokens.push(Token::Match);
                    index += 2;
                } else {
                    return Err("expected '==' or '=~'".to_owned());
                }
            }
            '(' => {
                tokens.push(Token::LParen);
                index += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                index += 1;
            }
            '\'' | '"' => {
                let quote = ch;
                index += 1;
                let mut value = String::new();
                let mut closed = false;
                while index < chars.len() {
                    let current = chars[index];
                    if current == '\\' && index + 1 < chars.len() {
                        value.push(chars[index + 1]);
                        index += 2;
                        continue;
                    }
                    if current == quote {
                        closed = true;
                        index += 1;
                        break;
                    }
                    value.push(current);
                    index += 1;
                }
                if !closed {
                    return Err("unterminated string literal".to_owned());
                }
                tokens.push(Token::Quoted(value));
            }
            '/' => {
                index += 1;
                let mut value = String::new();
                let mut closed = false;
                while index < chars.len() {
                    let current = chars[index];
                    if current == '\\' && index + 1 < chars.len() {
                        value.push(current);
                        value.push(chars[index + 1]);
                        index += 2;
                        continue;
                    }
                    if current == '/' {
                        closed = true;
                        index += 1;
                        break;
                    }
                    value.push(current);
                    index += 1;
                }
                if !closed {
                    return Err("unterminated regex literal".to_owned());
                }
                tokens.push(Token::Pattern(value));
            }
            _ => {
                let mut word = String::new();
                while index < chars.len() {
                    let current = chars[index];
                    if current.is_whitespace()
                        || matches!(current, '&' | '|' | '!' | '(' | ')' | '=' | '\'' | '"')
                    {
                        break;
                    }
                    word.push(current);
                    index += 1;
                }
                if word.is_empty() {
                    return Err(format!("unexpected character '{ch}'"));
                }
                tokens.push(Token::Word(word));
            }
        }
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    position: usize,
    context: &'a ContextState,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.position).cloned();
        if token.is_some() {
            self.position += 1;
        }
        token
    }

    fn parse_or(&mut self) -> Result<bool, String> {
        let mut value = self.parse_and()?;
        while matches!(self.peek(), Some(Token::Or)) {
            self.next();
            let right = self.parse_and()?;
            value = value || right;
        }
        Ok(value)
    }

    fn starts_operand(token: &Token) -> bool {
        matches!(token, Token::Not | Token::LParen | Token::Word(_))
    }

    fn parse_and(&mut self) -> Result<bool, String> {
        let mut value = self.parse_unary()?;
        loop {
            if matches!(self.peek(), Some(Token::And)) {
                self.next();
                let right = self.parse_unary()?;
                value = value && right;
            } else if self.peek().is_some_and(Self::starts_operand) {
                let right = self.parse_unary()?;
                value = value && right;
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn parse_unary(&mut self) -> Result<bool, String> {
        if matches!(self.peek(), Some(Token::Not)) {
            self.next();
            return Ok(!self.parse_unary()?);
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<bool, String> {
        match self.next() {
            Some(Token::LParen) => {
                let value = self.parse_or()?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err("missing ')'".to_owned());
                }
                Ok(value)
            }
            Some(Token::Word(key)) => self.parse_term(key),
            Some(other) => Err(format!("unexpected token {other:?}")),
            None => Err("unexpected end of expression".to_owned()),
        }
    }

    fn parse_term(&mut self, key: String) -> Result<bool, String> {
        let operator = match self.peek() {
            Some(Token::Eq) => Some(Token::Eq),
            Some(Token::Ne) => Some(Token::Ne),
            Some(Token::Match) => Some(Token::Match),
            _ => None,
        };
        let Some(operator) = operator else {
            return Ok(self.context.truthy(&key));
        };
        self.next();
        let right = match self.next() {
            Some(Token::Quoted(value)) | Some(Token::Word(value)) => value,
            Some(Token::Pattern(value)) => value,
            Some(other) => return Err(format!("invalid comparison value {other:?}")),
            None => return Err("missing comparison value".to_owned()),
        };
        let Some(left) = self.context.value(&key) else {
            return Ok(operator == Token::Ne);
        };
        let compare = |left: &str, right: &str| {
            if left.eq_ignore_ascii_case("true") || left.eq_ignore_ascii_case("false") {
                left.eq_ignore_ascii_case(right)
            } else if left.eq_ignore_ascii_case(right) {
                true
            } else if let (Ok(left_number), Ok(right_number)) =
                (left.parse::<f64>(), right.parse::<f64>())
            {
                left_number == right_number
            } else if key == "resourceExtname" {
                left.trim_start_matches('.').eq_ignore_ascii_case(right.trim_start_matches('.'))
            } else {
                false
            }
        };
        Ok(match operator {
            Token::Eq => compare(&left, &right),
            Token::Ne => !compare(&left, &right),
            Token::Match => regex::Regex::new(&right)
                .map(|regex| regex.is_match(&left))
                .unwrap_or(false),
            _ => false,
        })
    }
}

/// Evaluates a Nova `when` clause. Empty clauses are always true and
/// malformed clauses evaluate to false.
pub fn evaluate_when(expression: &str, context: &ContextState) -> bool {
    let trimmed = expression.trim();
    if trimmed.is_empty() {
        return true;
    }
    let Ok(tokens) = tokenize(trimmed) else {
        return false;
    };
    let mut parser = Parser {
        tokens: &tokens,
        position: 0,
        context,
    };
    match parser.parse_or() {
        Ok(value) if parser.position == tokens.len() => value,
        _ => false,
    }
}

pub fn validate_when_expression(expression: &str) -> Result<(), String> {
    let trimmed = expression.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let tokens = tokenize(trimmed)?;
    let context = ContextState::default();
    let mut parser = Parser {
        tokens: &tokens,
        position: 0,
        context: &context,
    };
    parser.parse_or()?;
    if parser.position != tokens.len() {
        return Err("unexpected trailing tokens".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ContextState {
        ContextState {
            editor_focused: true,
            editor_text_focus: true,
            explorer_focused: false,
            workspace_trusted: true,
            has_workspace: true,
            resource_scheme: Some("file".into()),
            resource_extname: Some(".rs".into()),
            resource_language: Some("rust".into()),
            resource_filename: Some("main.rs".into()),
            is_windows: true,
            ..ContextState::default()
        }
    }

    #[test]
    fn evaluates_context_booleans_comparisons_and_precedence() {
        let context = sample();
        assert!(evaluate_when("", &context));
        assert!(evaluate_when("editorTextFocus", &context));
        assert!(!evaluate_when("explorerViewletFocus", &context));
        assert!(evaluate_when("!explorerViewletFocus && workspaceTrusted", &context));
        assert!(evaluate_when("explorerViewletFocus || (editorFocus && isWindows)", &context));
        assert!(!evaluate_when("explorerViewletFocus && editorFocus", &context));
        assert!(evaluate_when("resourceExtname == .rs", &context));
        assert!(evaluate_when("resourceLanguage == 'rust'", &context));
        assert!(evaluate_when("resourceScheme == file && resourceFilename != other.txt", &context));
        assert!(evaluate_when("resourceFilename =~ /\\.rs$/", &context));
        assert!(evaluate_when("editorTextFocus && !isMac && isWindows", &context));
        assert!(!evaluate_when("unknownContextKey", &context));
        assert!(!evaluate_when("resourceScheme ==", &context));
        assert!(!evaluate_when("(editorFocus", &context));
        assert!(validate_when_expression("editorFocus && resourceExtname == .rs").is_ok());
        assert!(validate_when_expression("view === gitlens.views.graph").is_ok());
        assert!(evaluate_when("resourceLanguage === 'rust'", &context));
        assert!(evaluate_when("resourceLanguage !== 'python'", &context));
        assert!(!evaluate_when("resourceLanguage !== 'rust'", &context));
        assert!(validate_when_expression("editorFocus &&").is_err());
    }
}
