use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

use crate::syntax::HighlightKind;

const MAX_GRAMMAR_BYTES: usize = 1024 * 1024;
const MAX_PATTERN_LEN: usize = 8192;
const MAX_PATTERN_DEPTH: usize = 12;
const MAX_ACTIVE_FRAMES: usize = 64;

#[derive(Clone, Debug)]
pub struct ExtensionGrammar {
    pub language: String,
    pub scope_name: String,
    rules: Vec<GrammarRule>,
}

#[derive(Clone, Debug)]
struct GrammarRule {
    pattern: Regex,
    lookahead: Option<Regex>,
    kind: Option<HighlightKind>,
    captures: Vec<(usize, Option<HighlightKind>)>,
    begin: Option<Box<BeginEndRule>>,
}

#[derive(Clone, Debug)]
struct BeginEndRule {
    end: Regex,
    end_kind: Option<HighlightKind>,
    end_captures: Vec<(usize, Option<HighlightKind>)>,
    content_kind: Option<HighlightKind>,
    patterns: Vec<GrammarRule>,
}

struct ActiveFrame<'a> {
    rule: &'a BeginEndRule,
}

enum Event<'a> {
    End(regex::Captures<'a>),
    Rule(&'a GrammarRule, regex::Captures<'a>),
}

pub fn parse_textmate(json_text: &str) -> Result<ExtensionGrammar, String> {
    if json_text.len() > MAX_GRAMMAR_BYTES {
        return Err("grammar file is larger than 1 MiB".to_string());
    }
    let value: Value =
        serde_json::from_str(json_text).map_err(|error| format!("invalid grammar JSON: {error}"))?;
    if !value.is_object() {
        return Err("grammar must be a JSON object".to_string());
    }
    let language = value
        .get("language")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let scope_name = value
        .get("scopeName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let repository = value
        .get("repository")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let patterns = value
        .get("patterns")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut errors = Vec::new();
    let mut stack = Vec::new();
    let rules = compile_patterns(&patterns, &repository, 0, &mut stack, &mut errors);
    if rules.is_empty() {
        return Err(if errors.is_empty() {
            "grammar has no highlight patterns".to_string()
        } else {
            format!("grammar has no valid patterns: {}", errors.join("; "))
        });
    }
    Ok(ExtensionGrammar {
        language,
        scope_name,
        rules,
    })
}

impl ExtensionGrammar {
    pub fn highlight(&self, source: &str) -> Vec<(usize, usize, HighlightKind)> {
        let mut spans = Vec::new();
        let mut frames: Vec<ActiveFrame<'_>> = Vec::new();
        let mut pos = 0usize;
        let max_iterations = source
            .len()
            .saturating_mul(16)
            .clamp(1024, 2_000_000);
        let mut iterations = 0usize;
        while pos <= source.len() {
            iterations += 1;
            if iterations > max_iterations {
                break;
            }
            let (rules, end, end_kind, end_captures, content_kind) =
                if let Some(frame) = frames.last() {
                    (
                        frame.rule.patterns.as_slice(),
                        Some(&frame.rule.end),
                        frame.rule.end_kind,
                        frame.rule.end_captures.as_slice(),
                        frame.rule.content_kind,
                    )
                } else {
                    (self.rules.as_slice(), None, None, &[][..], None)
                };
            match next_event(source, pos, rules, end) {
                None => {
                    if let Some(kind) = content_kind
                        && pos < source.len()
                    {
                        spans.push((pos, source.len(), kind));
                    }
                    break;
                }
                Some(Event::End(captures)) => {
                    let Some(whole) = captures.get(0) else {
                        break;
                    };
                    if let Some(kind) = content_kind
                        && pos < whole.start()
                    {
                        spans.push((pos, whole.start(), kind));
                    }
                    emit_token(&mut spans, &captures, end_kind, end_captures);
                    let Some(next) = advance_pos(source, pos, whole.end()) else {
                        break;
                    };
                    pos = next;
                    frames.pop();
                }
                Some(Event::Rule(rule, captures)) => {
                    let Some(whole) = captures.get(0) else {
                        break;
                    };
                    if let Some(kind) = content_kind
                        && pos < whole.start()
                    {
                        spans.push((pos, whole.start(), kind));
                    }
                    emit_token(&mut spans, &captures, rule.kind, &rule.captures);
                    let Some(next) = advance_pos(source, pos, whole.end()) else {
                        break;
                    };
                    if let Some(begin) = rule.begin.as_deref()
                        && frames.len() < MAX_ACTIVE_FRAMES
                    {
                        frames.push(ActiveFrame { rule: begin });
                    }
                    pos = next;
                }
            }
        }
        spans
    }
}

fn next_event<'a>(
    source: &'a str,
    pos: usize,
    rules: &'a [GrammarRule],
    end: Option<&'a Regex>,
) -> Option<Event<'a>> {
    let mut best: Option<Event<'a>> = None;
    if let Some(end) = end
        && let Some(captures) = end.captures_at(source, pos)
    {
        best = Some(Event::End(captures));
    }
    for rule in rules {
        let Some(captures) = rule.pattern.captures_at(source, pos) else {
            continue;
        };
        let Some(whole) = captures.get(0) else {
            continue;
        };
        if let Some(lookahead) = &rule.lookahead {
            let Some(ahead) = lookahead
                .captures_at(source, whole.end())
                .and_then(|captures| captures.get(0))
            else {
                continue;
            };
            if ahead.start() != whole.end() {
                continue;
            }
        }
        let better = match &best {
            Some(Event::End(current)) => current
                .get(0)
                .is_some_and(|current| whole.start() < current.start()),
            Some(Event::Rule(_, current)) => current
                .get(0)
                .is_some_and(|current| whole.start() < current.start()),
            None => true,
        };
        if better {
            best = Some(Event::Rule(rule, captures));
        }
    }
    best
}

fn advance_pos(source: &str, pos: usize, end: usize) -> Option<usize> {
    if end > pos {
        Some(end)
    } else if pos < source.len() {
        let width = source[pos..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
        Some(pos + width)
    } else {
        None
    }
}

fn emit_token(
    spans: &mut Vec<(usize, usize, HighlightKind)>,
    captures: &regex::Captures<'_>,
    kind: Option<HighlightKind>,
    capture_kinds: &[(usize, Option<HighlightKind>)],
) {
    if let Some(kind) = kind
        && let Some(whole) = captures.get(0)
        && whole.start() < whole.end()
    {
        spans.push((whole.start(), whole.end(), kind));
    }
    for (index, kind) in capture_kinds {
        let Some(kind) = kind else {
            continue;
        };
        let Some(group) = captures.get(*index) else {
            continue;
        };
        if group.start() < group.end() {
            spans.push((group.start(), group.end(), *kind));
        }
    }
}

fn build_regex(pattern: &str) -> Option<Regex> {
    if pattern.is_empty() || pattern.len() > MAX_PATTERN_LEN {
        return None;
    }
    RegexBuilder::new(pattern)
        .multi_line(true)
        .size_limit(2 * 1024 * 1024)
        .build()
        .ok()
}

fn trailing_lookahead(pattern: &str) -> Option<(&str, &str)> {
    let bytes = pattern.as_bytes();
    let mut escaped = false;
    let mut in_class = false;
    let mut candidates = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if escaped {
            escaped = false;
            index += 1;
            continue;
        }
        if byte == b'\\' {
            escaped = true;
            index += 1;
            continue;
        }
        if in_class {
            if byte == b']' {
                in_class = false;
            }
            index += 1;
            continue;
        }
        match byte {
            b'[' => in_class = true,
            b'(' if bytes.get(index + 1) == Some(&b'?') && bytes.get(index + 2) == Some(&b'=') => {
                candidates.push(index);
            }
            _ => {}
        }
        index += 1;
    }
    let start = *candidates.last()?;
    let mut depth = 0usize;
    let mut escaped = false;
    let mut close = None;
    for (offset, byte) in pattern[start..].bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if byte == b'\\' {
            escaped = true;
            continue;
        }
        if byte == b'(' {
            depth += 1;
        } else if byte == b')' {
            depth -= 1;
            if depth == 0 {
                close = Some(start + offset);
                break;
            }
        }
    }
    let close = close?;
    if close + 1 != pattern.len() || start == 0 {
        return None;
    }
    Some((&pattern[..start], &pattern[start + 3..close]))
}

fn compile_patterns(
    patterns: &[Value],
    repository: &Map<String, Value>,
    depth: usize,
    stack: &mut Vec<String>,
    errors: &mut Vec<String>,
) -> Vec<GrammarRule> {
    let mut rules = Vec::new();
    if depth > MAX_PATTERN_DEPTH {
        return rules;
    }
    for value in patterns {
        if let Some(include) = value.get("include").and_then(Value::as_str) {
            let Some(key) = include.strip_prefix('#') else {
                continue;
            };
            if stack.iter().any(|entry| entry == key) {
                continue;
            }
            let Some(entry) = repository.get(key) else {
                continue;
            };
            stack.push(key.to_owned());
            rules.extend(compile_pattern(entry, repository, depth + 1, stack, errors));
            stack.pop();
        } else {
            rules.extend(compile_pattern(value, repository, depth, stack, errors));
        }
    }
    rules
}

fn compile_pattern(
    value: &Value,
    repository: &Map<String, Value>,
    depth: usize,
    stack: &mut Vec<String>,
    errors: &mut Vec<String>,
) -> Vec<GrammarRule> {
    if depth > MAX_PATTERN_DEPTH {
        return Vec::new();
    }
    if let Some(include) = value.get("include").and_then(Value::as_str) {
        if let Some(key) = include.strip_prefix('#')
            && !stack.iter().any(|entry| entry == key)
            && let Some(entry) = repository.get(key)
        {
            stack.push(key.to_owned());
            let rules = compile_pattern(entry, repository, depth + 1, stack, errors);
            stack.pop();
            return rules;
        }
        return Vec::new();
    }
    if let Some(pattern) = value.get("match").and_then(Value::as_str) {
        let (regex, lookahead) = match trailing_lookahead(pattern) {
            Some((prefix, ahead)) => match (build_regex(prefix), build_regex(ahead)) {
                (Some(regex), Some(lookahead)) => (regex, Some(lookahead)),
                _ => {
                    push_rule_error(errors, "match", pattern);
                    return Vec::new();
                }
            },
            None => match build_regex(pattern) {
                Some(regex) => (regex, None),
                None => {
                    push_rule_error(errors, "match", pattern);
                    return Vec::new();
                }
            },
        };
        let kind = value
            .get("name")
            .and_then(Value::as_str)
            .and_then(scope_kind);
        let captures = parse_captures(value.get("captures"));
        return vec![GrammarRule {
            pattern: regex,
            lookahead,
            kind,
            captures,
            begin: None,
        }];
    }
    if let Some(begin) = value.get("begin").and_then(Value::as_str) {
        let Some(begin_regex) = build_regex(begin) else {
            push_rule_error(errors, "begin", begin);
            return Vec::new();
        };
        let Some(end) = value.get("end").and_then(Value::as_str) else {
            push_rule_error(errors, "begin", "missing end pattern");
            return Vec::new();
        };
        let Some(end_regex) = build_regex(end) else {
            push_rule_error(errors, "end", end);
            return Vec::new();
        };
        let kind = value
            .get("name")
            .and_then(Value::as_str)
            .and_then(scope_kind);
        let content_kind = value
            .get("contentName")
            .and_then(Value::as_str)
            .and_then(scope_kind)
            .or(kind);
        let captures = parse_captures(value.get("captures"));
        let end_captures = parse_captures(value.get("endCaptures"));
        let nested_values = value
            .get("patterns")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let nested = compile_patterns(nested_values, repository, depth + 1, stack, errors);
        return vec![GrammarRule {
            pattern: begin_regex,
            lookahead: None,
            kind,
            captures,
            begin: Some(Box::new(BeginEndRule {
                end: end_regex,
                end_kind: kind,
                end_captures,
                content_kind,
                patterns: nested,
            })),
        }];
    }
    if let Some(patterns) = value.get("patterns").and_then(Value::as_array) {
        return compile_patterns(patterns, repository, depth + 1, stack, errors);
    }
    Vec::new()
}

fn push_rule_error(errors: &mut Vec<String>, kind: &str, pattern: &str) {
    if errors.len() >= 20 {
        return;
    }
    let snippet: String = pattern.chars().take(80).collect();
    errors.push(format!("unsupported {kind} pattern `{snippet}`"));
}

fn parse_captures(value: Option<&Value>) -> Vec<(usize, Option<HighlightKind>)> {
    let Some(object) = value.and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut captures = Vec::new();
    for (key, item) in object {
        let Ok(index) = key.parse::<usize>() else {
            continue;
        };
        let scope = item.get("name").and_then(Value::as_str).unwrap_or("");
        if let Some(kind) = scope_kind(scope) {
            captures.push((index, Some(kind)));
        }
    }
    captures.sort_by_key(|(index, _)| *index);
    captures.dedup_by_key(|(index, _)| *index);
    captures
}

pub fn scope_kind(scope: &str) -> Option<HighlightKind> {
    let lower = scope.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let first = lower.split('.').next().unwrap_or("");
    match first {
        "comment" => Some(HighlightKind::Comment),
        "string" => Some(HighlightKind::String),
        "keyword" | "storage" => Some(HighlightKind::Keyword),
        "operator" => Some(HighlightKind::Operator),
        "punctuation" => Some(HighlightKind::Punctuation),
        "constant" => {
            if lower.contains("numeric") || lower.contains("number") {
                Some(HighlightKind::Number)
            } else if lower.contains("boolean") {
                Some(HighlightKind::Boolean)
            } else {
                Some(HighlightKind::Constant)
            }
        }
        "entity" => {
            if lower.contains("function") {
                Some(HighlightKind::Function)
            } else if lower.contains("type")
                || lower.contains("class")
                || lower.contains("tag")
                || lower.contains("name")
            {
                Some(HighlightKind::Type)
            } else {
                None
            }
        }
        "support" => {
            if lower.contains("function") {
                Some(HighlightKind::Function)
            } else if lower.contains("class") || lower.contains("type") {
                Some(HighlightKind::Type)
            } else if lower.contains("constant") {
                Some(HighlightKind::Constant)
            } else {
                None
            }
        }
        "variable" => Some(HighlightKind::Attribute),
        "attribute" => Some(HighlightKind::Attribute),
        "number" => Some(HighlightKind::Number),
        "boolean" => Some(HighlightKind::Boolean),
        "function" => Some(HighlightKind::Function),
        "type" | "class" => Some(HighlightKind::Type),
        "invalid" => Some(HighlightKind::Keyword),
        "markup" => {
            if lower.contains("heading") || lower.contains("bold") {
                Some(HighlightKind::Keyword)
            } else if lower.contains("link") || lower.contains("code") {
                Some(HighlightKind::String)
            } else if lower.contains("quote") {
                Some(HighlightKind::Comment)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grammar() -> ExtensionGrammar {
        parse_textmate(
            r##"{
                "scopeName": "source.sample",
                "repository": {
                    "comment": { "match": "#.*$", "name": "comment.line.number-sign" }
                },
                "patterns": [
                    { "include": "#comment" },
                    {
                        "begin": "\"",
                        "end": "\"",
                        "name": "string.quoted.double",
                        "patterns": [
                            { "match": "\\\\.", "name": "constant.character.escape" }
                        ]
                    },
                    { "match": "\\b(fn|let)\\b", "name": "keyword.control" },
                    { "match": "\\b([A-Za-z_][A-Za-z0-9_]*)\\s*(?=\\()", "captures": { "1": { "name": "entity.name.function" } } },
                    { "match": "\\b[0-9]+\\b", "name": "constant.numeric" }
                ]
            }"##,
        )
        .unwrap()
    }

    #[test]
    fn textmate_subset_highlights_keywords_strings_comments_and_captures() {
        let spans = grammar().highlight("fn greet() {\n  # note\n  let x = \"a\\n\" + 42;\n}\n");
        let source = "fn greet() {\n  # note\n  let x = \"a\\n\" + 42;\n}\n";
        let kind_at = |needle: &str| {
            let start = source.find(needle).unwrap();
            spans
                .iter()
                .filter(|(span_start, span_end, _)| *span_start <= start && start < *span_end)
                .map(|(_, _, kind)| *kind)
                .next()
        };
        assert_eq!(kind_at("fn"), Some(HighlightKind::Keyword));
        assert_eq!(kind_at("greet"), Some(HighlightKind::Function));
        assert_eq!(kind_at("# note"), Some(HighlightKind::Comment));
        assert_eq!(kind_at("\"a"), Some(HighlightKind::String));
        assert_eq!(kind_at("42"), Some(HighlightKind::Number));
        assert!(spans.iter().any(|(_, _, kind)| *kind == HighlightKind::Constant));
    }

    #[test]
    fn invalid_patterns_are_skipped_and_empty_grammars_rejected() {
        let parsed = parse_textmate(
            r##"{"patterns":[{"match":"(?<=x)y","name":"keyword"},{"match":"zzz","name":"comment"}]}"##,
        )
        .unwrap();
        assert_eq!(parsed.highlight("zzz").len(), 1);
        assert!(parse_textmate(r##"{"patterns":[{"match":"("}]}"##).is_err());
        assert!(parse_textmate("not json").is_err());
    }

    #[test]
    fn runaway_zero_width_matches_terminate() {
        let parsed = parse_textmate(r##"{"patterns":[{"match":"", "name":"keyword"}]}"##).unwrap_err();
        assert!(parsed.to_string().contains("no valid patterns"));
        let nested = parse_textmate(
            r##"{"patterns":[{"begin":"^","end":"b","name":"string.quoted"}]}"##,
        )
        .unwrap();
        let spans = nested.highlight("aaa");
        assert!(spans.len() <= 4);
    }
}
