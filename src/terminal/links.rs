use super::*;

pub(super) fn is_link_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '"' | '\'' | '`' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '|'
        )
}

pub(super) fn link_token_at(session: &PtySession, row: usize, col: usize) -> Option<(usize, usize, String)> {
    let cells = session.emulator.row_at(row)?;
    let cols = session.emulator.cols().min(cells.len());
    if col >= cols {
        return None;
    }
    let chars: Vec<char> = (0..cols)
        .map(|index| {
            let cell = &cells[index];
            if cell.is_continuation() || cell.ch.is_control() {
                ' '
            } else {
                cell.ch
            }
        })
        .collect();
    for quote in ['"', '\''] {
        let positions: Vec<usize> = chars
            .iter()
            .enumerate()
            .filter_map(|(index, ch)| (*ch == quote).then_some(index))
            .collect();
        for pair in positions.chunks_exact(2) {
            let (open, close) = (pair[0], pair[1]);
            if col >= open && col <= close && close > open + 1 {
                let token: String = chars[open + 1..close].iter().collect();
                let trimmed = token.trim();
                if !trimmed.is_empty() {
                    return Some((open + 1, close, trimmed.to_owned()));
                }
            }
        }
    }
    if is_link_delimiter(chars[col]) {
        return None;
    }
    let mut start = col;
    while start > 0 && !is_link_delimiter(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col + 1;
    while end < cols && !is_link_delimiter(chars[end]) {
        end += 1;
    }
    while end > start && matches!(chars[end - 1], '.' | ',' | ':' | '!' | ')' | ']' | '}') {
        end -= 1;
    }
    if end <= start {
        return None;
    }
    let token: String = chars[start..end].iter().collect();
    Some((start, end, token))
}

pub(super) fn split_line_col(token: &str) -> (&str, Option<usize>, Option<usize>) {
    if token.contains("://") {
        return (token, None, None);
    }
    let mut base = token;
    let mut numbers = Vec::new();
    while numbers.len() < 2 {
        let Some((prefix, suffix)) = base.rsplit_once(':') else {
            break;
        };
        let is_number = !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_digit());
        let drive_letter = prefix.len() == 1 && prefix.chars().all(|ch| ch.is_ascii_alphabetic());
        if !is_number || prefix.is_empty() || prefix.ends_with(':') || drive_letter {
            break;
        }
        let Ok(value) = suffix.parse::<usize>() else {
            break;
        };
        numbers.push(value);
        base = prefix;
    }
    match numbers.as_slice() {
        [] => (base, None, None),
        [line] => (base, Some(*line), None),
        [col, line] => (base, Some(*line), Some(*col)),
        _ => (base, None, None),
    }
}

pub(super) fn split_file_fragment(token: &str) -> (&str, Option<&str>) {
    match token.rsplit_once('#') {
        Some((base, fragment)) if !base.is_empty() && !fragment.is_empty() => {
            (base, Some(fragment))
        }
        _ => (token, None),
    }
}

pub(super) fn parse_line_range_fragment(fragment: &str) -> Option<(usize, usize)> {
    let rest = fragment
        .strip_prefix('L')
        .or_else(|| fragment.strip_prefix('l'))?;
    if let Some((start, end)) = rest.split_once('-') {
        let end = end.strip_prefix('L').or_else(|| end.strip_prefix('l')).unwrap_or(end);
        let start = start.parse::<usize>().ok()?;
        let end = end.parse::<usize>().ok()?;
        (start > 0 && end >= start).then_some((start, end))
    } else {
        let line = rest.parse::<usize>().ok()?;
        (line > 0).then_some((line, line))
    }
}

pub(super) fn parse_colon_line_range(token: &str) -> (&str, Option<(usize, usize)>) {
    if token.contains("://") {
        return (token, None);
    }
    let Some((prefix, suffix)) = token.rsplit_once(':') else {
        return (token, None);
    };
    if prefix.is_empty() || prefix.ends_with(':') || suffix.is_empty() {
        return (token, None);
    }
    if let Some((start, end)) = suffix.split_once('-')
        && start.chars().all(|ch| ch.is_ascii_digit())
        && end.chars().all(|ch| ch.is_ascii_digit())
        && !start.is_empty()
        && !end.is_empty()
    {
        if let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>())
            && start > 0
            && end >= start
        {
            return (prefix, Some((start, end)));
        }
    }
    (token, None)
}

pub(super) fn uri_scheme(token: &str) -> Option<&str> {
    let (scheme, rest) = token.split_once(':')?;
    if scheme.is_empty() || rest.is_empty() && !token.ends_with(':') {
        return None;
    }
    if scheme.len() == 1 && scheme.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return None;
    }
    let valid = scheme
        .chars()
        .enumerate()
        .all(|(index, ch)| {
            if index == 0 {
                ch.is_ascii_alphabetic()
            } else {
                ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')
            }
        });
    if !valid {
        return None;
    }
    let hierarchical = rest.starts_with("//");
    let simple = scheme.eq_ignore_ascii_case("mailto")
        || scheme.eq_ignore_ascii_case("tel")
        || scheme.eq_ignore_ascii_case("sms")
        || scheme.eq_ignore_ascii_case("urn");
    (hierarchical || simple).then_some(scheme)
}

pub(super) fn resolve_link_token(token: &str, working_directory: Option<&Path>) -> Option<TerminalOpenRequest> {
    let token = token.trim_matches(|ch| matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\''));
    if token.is_empty() {
        return None;
    }
    let lower = token.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(TerminalOpenRequest::Url(token.to_owned()));
    }
    if let Some(scheme) = uri_scheme(token) {
        if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
            return Some(TerminalOpenRequest::Url(token.to_owned()));
        }
        if scheme.eq_ignore_ascii_case("file") {
            let rest = token
                .split_once(':')
                .map(|(_, value)| value)
                .unwrap_or_default();
            let path_part = rest.trim_start_matches("//").trim_start_matches("localhost");
            let decoded = path_part.replace('/', "\\");
            let candidate = if decoded.len() >= 3
                && decoded.as_bytes()[0] == b'\\'
                && decoded.as_bytes()[2] == b':'
            {
                PathBuf::from(&decoded[1..])
            } else {
                PathBuf::from(decoded)
            };
            if let Ok(canonical) = std::fs::canonicalize(&candidate)
                && canonical.is_file()
            {
                return Some(TerminalOpenRequest::File {
                    path: normalize_terminal_path(canonical),
                    line: None,
                    col: None,
                });
            }
        }
        return Some(TerminalOpenRequest::ConfirmUrl(token.to_owned()));
    }
    let (base, line, col) = split_line_col(token);
    let (range_base, colon_range) = parse_colon_line_range(base);
    let (path_text, fragment) = split_file_fragment(range_base);
    if path_text.is_empty() {
        return None;
    }
    let candidate = Path::new(path_text);
    let full = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        working_directory?.join(candidate)
    };
    let canonical = std::fs::canonicalize(&full).ok()?;
    if !canonical.is_file() {
        return None;
    }
    let path = normalize_terminal_path(canonical);
    if let Some((start, end)) = colon_range {
        return Some(TerminalOpenRequest::FileRange {
            path,
            start_line: start,
            start_col: None,
            end_line: end,
        });
    }
    if let Some(fragment) = fragment {
        if let Some((start, end)) = parse_line_range_fragment(fragment) {
            return Some(TerminalOpenRequest::FileRange {
                path,
                start_line: start,
                start_col: col,
                end_line: end,
            });
        }
        if line.is_none() {
            return Some(TerminalOpenRequest::FileAnchor {
                path,
                anchor: fragment.to_owned(),
            });
        }
    }
    Some(TerminalOpenRequest::File { path, line, col })
}

pub fn open_external_url(url: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    result as usize > 32
}
