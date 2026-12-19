use crate::tabs::CursorPosition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMatch {
    pub start: CursorPosition,
    pub end: CursorPosition,
}

#[derive(Default)]
pub struct SearchState {
    pub open: bool,
    pub focus_pending: bool,
    pub input_focused: bool,
    pub query: String,
    pub matches: Vec<TextMatch>,
    pub current: Option<usize>,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

impl SearchState {
    pub fn open(&mut self, lines: &[String], cursor: CursorPosition) -> Option<CursorPosition> {
        self.open = true;
        self.focus_pending = true;
        self.current = None;
        self.refresh(lines);
        if self.query.is_empty() {
            None
        } else {
            self.navigate(cursor, false)
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_pending = false;
        self.input_focused = false;
    }

    pub fn set_query(
        &mut self,
        query: String,
        lines: &[String],
        cursor: CursorPosition,
    ) -> Option<CursorPosition> {
        self.query = query;
        self.current = None;
        self.refresh(lines);
        self.navigate(cursor, false)
    }

    pub fn options(&self) -> SearchOptions {
        SearchOptions {
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            regex: self.regex,
        }
    }

    pub fn refresh(&mut self, lines: &[String]) {
        let previous = self
            .current
            .and_then(|index| self.matches.get(index))
            .copied();
        self.matches = find_text_matches_with_options(lines, &self.query, self.options());
        self.current =
            previous.and_then(|found| self.matches.iter().position(|item| *item == found));
    }

    pub fn reset_for_document(
        &mut self,
        lines: &[String],
        cursor: CursorPosition,
    ) -> Option<CursorPosition> {
        self.current = None;
        self.refresh(lines);
        if self.open && !self.query.is_empty() {
            self.navigate(cursor, false)
        } else {
            None
        }
    }

    pub fn navigate(&mut self, cursor: CursorPosition, backwards: bool) -> Option<CursorPosition> {
        if self.matches.is_empty() {
            self.current = None;
            return None;
        }

        let next = if let Some(current) = self.current {
            if backwards {
                (current + self.matches.len() - 1) % self.matches.len()
            } else {
                (current + 1) % self.matches.len()
            }
        } else if backwards {
            self.matches
                .iter()
                .rposition(|item| item.start < cursor)
                .unwrap_or(self.matches.len() - 1)
        } else {
            self.matches
                .iter()
                .position(|item| item.start >= cursor)
                .unwrap_or(0)
        };
        self.current = Some(next);
        Some(self.matches[next].start)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

pub fn find_text_matches(lines: &[String], query: &str) -> Vec<TextMatch> {
    find_text_matches_with_options(lines, query, SearchOptions::default())
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn word_boundaries(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

pub fn find_text_matches_with_options(
    lines: &[String],
    query: &str,
    options: SearchOptions,
) -> Vec<TextMatch> {
    if query.is_empty() {
        return Vec::new();
    }
    if options.regex {
        let pattern = if options.whole_word {
            format!(r"\b(?:{query})\b")
        } else {
            query.to_owned()
        };
        let Ok(regex) = regex::RegexBuilder::new(&pattern)
            .case_insensitive(!options.case_sensitive)
            .build()
        else {
            return Vec::new();
        };
        return lines
            .iter()
            .enumerate()
            .flat_map(|(row, line)| {
                regex
                    .find_iter(line)
                    .filter(|found| found.start() < found.end())
                    .map(move |found| TextMatch {
                        start: CursorPosition {
                            row,
                            col: line[..found.start()].chars().count(),
                        },
                        end: CursorPosition {
                            row,
                            col: line[..found.end()].chars().count(),
                        },
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }
    if options.case_sensitive {
        return lines
            .iter()
            .enumerate()
            .flat_map(|(row, line)| {
                line.match_indices(query)
                    .filter(|(start, found)| {
                        !options.whole_word || word_boundaries(line, *start, *start + found.len())
                    })
                    .map(move |(start, found)| TextMatch {
                        start: CursorPosition {
                            row,
                            col: line[..start].chars().count(),
                        },
                        end: CursorPosition {
                            row,
                            col: line[..start + found.len()].chars().count(),
                        },
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }

    let query = query.to_lowercase();
    lines
        .iter()
        .enumerate()
        .flat_map(|(row, line)| {
            let mut folded = String::new();
            let mut source_columns = Vec::new();
            for (column, ch) in line.chars().enumerate() {
                for folded_ch in ch.to_lowercase() {
                    folded.push(folded_ch);
                    source_columns.push((column, column + 1));
                }
            }
            folded
                .match_indices(&query)
                .filter(|(byte_start, found)| {
                    !options.whole_word
                        || word_boundaries(&folded, *byte_start, *byte_start + found.len())
                })
                .map(|(byte_start, found)| {
                    let start_folded_col = folded[..byte_start].chars().count();
                    let end_folded_col = start_folded_col + found.chars().count();
                    let start_col = source_columns[start_folded_col].0;
                    let end_col = source_columns[end_folded_col - 1].1;
                    TextMatch {
                        start: CursorPosition {
                            row,
                            col: start_col,
                        },
                        end: CursorPosition { row, col: end_col },
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(row: usize, col: usize) -> CursorPosition {
        CursorPosition { row, col }
    }

    #[test]
    fn finds_and_cycles_matches_in_both_directions() {
        let lines = vec!["pear apple pear".to_owned(), "pear".to_owned()];
        let mut search = SearchState::default();

        let first = search.set_query("pear".to_owned(), &lines, position(0, 0));
        assert_eq!(search.matches.len(), 3);
        assert_eq!(search.current, Some(0));
        assert_eq!(first, Some(position(0, 0)));

        assert_eq!(
            search.navigate(position(0, 0), false),
            Some(position(0, 11))
        );
        assert_eq!(search.current, Some(1));
        assert_eq!(
            search.navigate(position(0, 11), false),
            Some(position(1, 0))
        );
        assert_eq!(search.navigate(position(1, 0), false), Some(position(0, 0)));
        assert_eq!(search.navigate(position(0, 0), true), Some(position(1, 0)));
    }

    #[test]
    fn uses_character_columns_for_unicode_matches() {
        let lines = vec!["café café".to_owned()];
        let mut search = SearchState::default();

        search.set_query("é".to_owned(), &lines, position(0, 0));

        assert_eq!(search.matches.len(), 2);
        assert_eq!(search.matches[0].start, position(0, 3));
        assert_eq!(search.matches[1].start, position(0, 8));
        assert_eq!(search.navigate(position(0, 3), false), Some(position(0, 8)));
    }

    #[test]
    fn search_matches_without_case_sensitivity() {
        let lines = vec!["Rust rust RUST".to_owned()];
        let mut search = SearchState::default();

        search.set_query("rUsT".to_owned(), &lines, position(0, 0));

        assert_eq!(search.matches.len(), 3);
        assert_eq!(search.matches[0].start, position(0, 0));
        assert_eq!(search.matches[2].start, position(0, 10));
    }

    #[test]
    fn empty_and_missing_queries_have_no_matches() {
        let lines = vec!["apple".to_owned()];
        let mut search = SearchState::default();

        assert_eq!(
            search.set_query("missing".to_owned(), &lines, position(0, 0)),
            None
        );
        assert!(search.matches.is_empty());
        assert_eq!(
            search.set_query(String::new(), &lines, position(0, 0)),
            None
        );
        assert!(search.matches.is_empty());
    }

    #[test]
    fn search_options_support_case_whole_word_and_regex() {
        let lines = vec!["Foo foo food".to_owned(), "bar123 baz".to_owned()];
        let mut search = SearchState::default();
        search.case_sensitive = true;
        search.whole_word = true;
        search.set_query("foo".to_owned(), &lines, position(0, 0));
        assert_eq!(search.matches.len(), 1);
        assert_eq!(search.matches[0].start, position(0, 4));
        search.case_sensitive = false;
        search.set_query("foo".to_owned(), &lines, position(0, 0));
        assert_eq!(search.matches.len(), 2);
        assert_eq!(search.matches[0].start, position(0, 0));
        assert_eq!(search.matches[1].start, position(0, 4));

        search.whole_word = false;
        search.regex = true;
        search.set_query(r"[a-z]+(\d+)".to_owned(), &lines, position(0, 0));
        assert_eq!(search.matches.len(), 1);
        assert_eq!(search.matches[0].start, position(1, 0));
        assert_eq!(search.matches[0].end, position(1, 6));

        search.whole_word = true;
        search.set_query(r"[a-z]+(\d+)".to_owned(), &lines, position(0, 0));
        assert_eq!(search.matches.len(), 1);
        search.set_query("(".to_owned(), &lines, position(0, 0));
        assert!(search.matches.is_empty());
    }

}
