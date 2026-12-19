use super::*;

#[derive(Clone, Debug)]
pub(super) struct PathCandidate {
    pub(super) label: String,
    pub(super) replacement: String,
    pub(super) is_dir: bool,
}

#[derive(Clone, Debug)]
pub(super) struct CompletionState {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) candidates: Vec<PathCandidate>,
    pub(super) selected: usize,
}

#[derive(Debug)]
pub(super) struct CompletionToken {
    pub(super) start: usize,
    pub(super) value: String,
    pub(super) quote: Option<char>,
    pub(super) quote_open: bool,
    pub(super) has_previous_token: bool,
}


pub(super) fn current_completion_token(chars: &[char], cursor: usize) -> Option<CompletionToken> {
    let cursor = cursor.min(chars.len());
    let mut token_start = 0usize;
    let mut quote: Option<char> = None;
    for index in 0..cursor {
        let ch = chars[index];
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch.is_whitespace() || matches!(ch, '|' | ';' | '&' | '<' | '>') {
            token_start = index + 1;
        }
    }
    let raw = &chars[token_start..cursor];
    let quote_char = raw
        .first()
        .copied()
        .filter(|ch| *ch == '\'' || *ch == '"');
    let (inner, quote_open) = if let Some(q) = quote_char {
        let rest = &raw[1..];
        if !rest.is_empty() && rest.last() == Some(&q) {
            (&rest[..rest.len() - 1], false)
        } else {
            (rest, true)
        }
    } else {
        (raw, false)
    };
    let value: String = if let Some(q) = quote_char {
        let mut result = String::new();
        let mut iter = inner.iter().copied().peekable();
        while let Some(ch) = iter.next() {
            if ch == q {
                if q == '\'' && iter.peek() == Some(&'\'') {
                    iter.next();
                }
                result.push(q);
            } else {
                result.push(ch);
            }
        }
        result
    } else {
        inner.iter().collect()
    };
    let has_previous_token = chars[..token_start]
        .iter()
        .any(|ch| !ch.is_whitespace());
    Some(CompletionToken {
        start: token_start,
        value,
        quote: quote_char,
        quote_open,
        has_previous_token,
    })
}

pub(super) fn is_path_completion_context(value: &str, has_previous_token: bool) -> bool {
    !value.is_empty()
        && (has_previous_token
            || value.contains('\\')
            || value.contains('/')
            || value.starts_with('.'))
}

pub(super) fn split_completion_path(value: &str) -> (&str, &str) {
    match value.rfind(|ch| ch == '\\' || ch == '/') {
        Some(index) => (&value[..=index], &value[index + 1..]),
        None => ("", value),
    }
}

pub(super) fn resolve_completion_directory(cwd: Option<&Path>, dir_part: &str) -> Option<PathBuf> {
    if dir_part.contains('$') || dir_part.contains('%') {
        return None;
    }
    let cwd = match cwd {
        Some(path) => path.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let base = if dir_part.is_empty() {
        cwd
    } else if let Some(rest) = dir_part.strip_prefix('~') {
        let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
        if rest.is_empty() {
            home
        } else {
            home.join(rest.trim_start_matches(['\\', '/']))
        }
    } else if Path::new(dir_part).is_absolute() {
        PathBuf::from(dir_part)
    } else if dir_part.len() >= 2 && dir_part.as_bytes()[1] == b':' {
        PathBuf::from(dir_part)
    } else {
        cwd.join(dir_part)
    };
    base.is_dir().then_some(base)
}

pub(super) fn needs_shell_quotes(text: &str) -> bool {
    text.chars().any(|ch| {
        ch.is_whitespace()
            || matches!(
                ch,
                '\'' | '"' | '&' | '|' | '<' | '>' | '^' | '(' | ')' | '%' | '$' | ';' | ',' | '='
                    | '`'
            )
    })
}

pub(super) fn completion_replacement(
    path_text: &str,
    is_dir: bool,
    quote: Option<char>,
    quote_open: bool,
) -> String {
    let path_text = if is_dir && !path_text.ends_with(['\\', '/']) {
        format!("{path_text}\\")
    } else {
        path_text.to_owned()
    };
    if quote.is_none() && !needs_shell_quotes(&path_text) {
        return path_text;
    }
    let q = quote.unwrap_or('\'');
    let escaped = if q == '\'' {
        path_text.replace('\'', "''")
    } else {
        path_text
    };
    if is_dir && (quote.is_none() || quote_open) {
        format!("{q}{escaped}")
    } else {
        format!("{q}{escaped}{q}")
    }
}

pub(super) fn path_completion_candidates(
    token: &CompletionToken,
    cwd: Option<&Path>,
) -> Option<Vec<PathCandidate>> {
    let (dir_part, name_prefix) = split_completion_path(&token.value);
    let base = resolve_completion_directory(cwd, dir_part)?;
    let prefix_lower = name_prefix.to_lowercase();
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(&base).ok()? {
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || !name.to_lowercase().starts_with(&prefix_lower) {
            continue;
        }
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir()) || entry.path().is_dir();
        let path_text = format!("{dir_part}{name}");
        let replacement =
            completion_replacement(&path_text, is_dir, token.quote, token.quote_open);
        let label = if is_dir {
            format!("{name}\\")
        } else {
            name
        };
        candidates.push(PathCandidate {
            label,
            replacement,
            is_dir,
        });
    }
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.label.to_lowercase().cmp(&right.label.to_lowercase()))
    });
    Some(candidates)
}

pub(super) fn split_shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_token = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == q {
                if q == '\'' && chars.peek() == Some(&'\'') {
                    current.push('\'');
                    chars.next();
                } else {
                    quote = None;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            has_token = true;
        } else if ch.is_whitespace() {
            if has_token {
                words.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else {
            current.push(ch);
            has_token = true;
        }
    }
    if has_token {
        words.push(current);
    }
    words
}

pub(super) fn command_changes_directory(line: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let words = split_shell_words(line);
    let command = words
        .first()?
        .rsplit(['\\', '/'])
        .next()?
        .to_ascii_lowercase();
    if !matches!(
        command.as_str(),
        "cd" | "chdir" | "sl" | "set-location"
    ) {
        return None;
    }
    let mut target: Option<&str> = None;
    let mut index = 1;
    while index < words.len() {
        let word = &words[index];
        let lower = word.to_ascii_lowercase();
        if matches!(lower.as_str(), "-path" | "-literalpath") {
            if let Some(value) = words.get(index + 1) {
                target = Some(value.as_str());
                index += 2;
                continue;
            }
        }
        if let Some((flag, value)) = word.split_once(':')
            && matches!(
                flag.to_ascii_lowercase().as_str(),
                "-path" | "-literalpath"
            )
            && !value.is_empty()
        {
            target = Some(value);
            index += 1;
            continue;
        }
        if word.starts_with('-') {
            index += 1;
            continue;
        }
        if target.is_none() {
            target = Some(word.as_str());
        }
        index += 1;
    }
    let target = match target {
        Some("-") => return None,
        Some(target) => target,
        None => {
            return std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .filter(|path| path.is_dir());
        }
    };
    if target.contains('$') || target.contains('%') {
        return None;
    }
    let path = if let Some(rest) = target.strip_prefix('~') {
        let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
        if rest.is_empty() {
            home
        } else {
            home.join(rest.trim_start_matches(['\\', '/']))
        }
    } else {
        PathBuf::from(target)
    };
    let candidate = if path.is_absolute() {
        path
    } else {
        cwd.unwrap_or_else(|| Path::new(".")).join(path)
    };
    std::fs::canonicalize(&candidate)
        .ok()
        .filter(|path| path.is_dir())
}
