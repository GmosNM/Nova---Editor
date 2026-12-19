use super::*;

// Glob matching -------------------------------------------------------------

fn glob_segment_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star, mut matched) = (None, 0usize);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            matched = t;
            p += 1;
        } else if let Some(star_index) = star {
            p = star_index + 1;
            matched += 1;
            t = matched;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn glob_parts_match(pattern: &[&str], text: &[&str]) -> bool {
    match (pattern.first(), text.first()) {
        (None, None) => true,
        (Some(&"**"), _) => {
            glob_parts_match(&pattern[1..], text)
                || (!text.is_empty() && glob_parts_match(pattern, &text[1..]))
        }
        (Some(part), Some(candidate)) => {
            glob_segment_matches(part, candidate) && glob_parts_match(&pattern[1..], &text[1..])
        }
        _ => false,
    }
}

fn expand_braces(pattern: &str, output: &mut Vec<String>) {
    if let (Some(open), Some(close)) = (pattern.find('{'), pattern.find('}'))
        && open < close
    {
        let prefix = &pattern[..open];
        let suffix = &pattern[close + 1..];
        for option in pattern[open + 1..close].split(',') {
            let mut next = String::from(prefix);
            next.push_str(option.trim());
            next.push_str(suffix);
            expand_braces(&next, output);
        }
        return;
    }
    output.push(pattern.to_owned());
}

pub fn glob_matches(pattern: &str, relative: &str) -> bool {
    let relative = relative.replace('\\', "/");
    let relative = relative.trim_start_matches("./");
    let mut patterns = Vec::new();
    expand_braces(pattern.trim(), &mut patterns);
    for pattern in patterns {
        let pattern = pattern.replace('\\', "/");
        let pattern = pattern.trim_start_matches("./");
        if pattern.is_empty() {
            continue;
        }
        let has_slash = pattern.contains('/');
        if !has_slash {
            let name = relative.rsplit('/').next().unwrap_or(relative);
            if glob_segment_matches(&pattern, name) {
                return true;
            }
        } else {
            let pattern_parts: Vec<&str> = pattern.split('/').filter(|part| !part.is_empty()).collect();
            let text_parts: Vec<&str> = relative.split('/').filter(|part| !part.is_empty()).collect();
            if glob_parts_match(&pattern_parts, &text_parts) {
                return true;
            }
        }
    }
    false
}

pub fn split_filter_patterns(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFilter {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

impl FileFilter {
    pub fn from_text(include: &str, exclude: &str) -> Self {
        Self {
            include: split_filter_patterns(include),
            exclude: split_filter_patterns(exclude),
        }
    }

    pub fn allows_relative(&self, relative: &str) -> bool {
        if !self.include.is_empty()
            && !self
                .include
                .iter()
                .any(|pattern| glob_matches(pattern, relative))
        {
            return false;
        }
        !self
            .exclude
            .iter()
            .any(|pattern| glob_matches(pattern, relative))
    }

    pub fn allows(&self, roots: &[PathBuf], path: &Path) -> bool {
        let relative = roots
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        self.allows_relative(&relative)
    }

    #[cfg(test)]
    pub fn retain_files(&self, roots: &[PathBuf], files: Vec<PathBuf>) -> Vec<PathBuf> {
        if self.include.is_empty() && self.exclude.is_empty() {
            return files;
        }
        files
            .into_iter()
            .filter(|path| self.allows(roots, path))
            .collect()
    }
}

// File nesting rules --------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NestingRule {
    pub parent: String,
    pub children: Vec<String>,
}

pub fn parse_nesting_rules(text: &str) -> Vec<NestingRule> {
    text.lines()
        .filter_map(|line| {
            let (parent, children) = line.split_once("->")?;
            let parent = parent.trim();
            if parent.is_empty() {
                return None;
            }
            let children = children
                .split(',')
                .map(str::trim)
                .filter(|child| !child.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            (!children.is_empty()).then(|| NestingRule {
                parent: parent.to_owned(),
                children,
            })
        })
        .collect()
}

/// Returns the parent file name for a nested child in the same directory.
pub fn nesting_parent_name(
    rules: &[NestingRule],
    siblings: &[String],
    name: &str,
) -> Option<String> {
    for rule in rules {
        if glob_segment_matches(&rule.parent, name) {
            continue;
        }
        if !rule
            .children
            .iter()
            .any(|pattern| glob_segment_matches(pattern, name))
        {
            continue;
        }
        if let Some(parent) = siblings
            .iter()
            .find(|parent| glob_segment_matches(&rule.parent, parent))
        {
            return Some(parent.clone());
        }
    }
    None
}
