// Multiline search and regex replacement ------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchFileOptions {
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub multiline: bool,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultilineMatch {
    pub start_row: usize,
    pub start_col: usize,
    pub end_row: usize,
    pub end_col: usize,
    pub matched: String,
}

pub fn build_search_regex(query: &str, options: SearchFileOptions) -> Result<regex::Regex, String> {
    if query.is_empty() {
        return Err("Enter a search query".into());
    }
    let mut pattern = if options.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    if options.whole_word {
        pattern = format!(r"\b(?:{pattern})\b");
    }
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .dot_matches_new_line(options.multiline)
        .multi_line(options.multiline)
        .build()
        .map_err(|error| format!("Invalid pattern: {error}"))
}

#[cfg(test)]
fn byte_to_line_col(text: &str, byte: usize, line_starts: &[usize]) -> (usize, usize) {
    let line = match line_starts.binary_search(&byte) {
        Ok(index) => index,
        Err(index) => index.saturating_sub(1),
    };
    let start = line_starts.get(line).copied().unwrap_or(0);
    (line, text[start..byte.min(text.len())].chars().count())
}

#[cfg(test)]
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

#[cfg(test)]
pub fn find_multiline_matches(
    text: &str,
    query: &str,
    options: SearchFileOptions,
) -> Result<Vec<MultilineMatch>, String> {
    let regex = build_search_regex(query, options)?;
    let starts = line_starts(text);
    let mut matches = Vec::new();
    for found in regex.find_iter(text) {
        if found.start() == found.end() {
            continue;
        }
        let (start_row, start_col) = byte_to_line_col(text, found.start(), &starts);
        let (end_row, end_col) = byte_to_line_col(text, found.end(), &starts);
        matches.push(MultilineMatch {
            start_row,
            start_col,
            end_row,
            end_col,
            matched: found.as_str().to_owned(),
        });
    }
    Ok(matches)
}

pub fn expand_capture_replacement(
    matched: &regex::Captures<'_>,
    replacement: &str,
) -> String {
    let mut output = String::new();
    let chars: Vec<char> = replacement.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '$' if index + 1 < chars.len() => {
                if chars[index + 1] == '$' {
                    output.push('$');
                    index += 2;
                } else if chars[index + 1] == '{' {
                    let mut end = index + 2;
                    let mut name = String::new();
                    while end < chars.len() && chars[end] != '}' {
                        name.push(chars[end]);
                        end += 1;
                    }
                    if end < chars.len() {
                        if let Ok(group) = name.parse::<usize>() {
                            if let Some(value) = matched.get(group) {
                                output.push_str(value.as_str());
                            }
                        } else if let Some(value) = matched.name(&name) {
                            output.push_str(value.as_str());
                        }
                        index = end + 1;
                    } else {
                        output.push('$');
                        index += 1;
                    }
                } else {
                    let mut end = index + 1;
                    while end < chars.len() && chars[end].is_ascii_digit() {
                        end += 1;
                    }
                    if end > index + 1 {
                        let name: String = chars[index + 1..end].iter().collect();
                        if let Ok(group) = name.parse::<usize>() {
                            if let Some(value) = matched.get(group) {
                                output.push_str(value.as_str());
                            }
                        }
                        index = end;
                    } else {
                        output.push('$');
                        index += 1;
                    }
                }
            }
            ch => {
                output.push(ch);
                index += 1;
            }
        }
    }
    output
}

#[cfg(test)]
pub fn replace_with_captures(
    text: &str,
    query: &str,
    replacement: &str,
    options: SearchFileOptions,
) -> Result<(String, usize), String> {
    let regex = build_search_regex(query, options)?;
    let mut output = String::with_capacity(text.len());
    let mut last = 0;
    let mut count = 0;
    for captures in regex.captures_iter(text) {
        let Some(found) = captures.get(0) else { continue };
        if found.start() == found.end() {
            continue;
        }
        output.push_str(&text[last..found.start()]);
        output.push_str(&expand_capture_replacement(&captures, replacement));
        last = found.end();
        count += 1;
    }
    output.push_str(&text[last..]);
    Ok((output, count))
}
