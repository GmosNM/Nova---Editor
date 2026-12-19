use super::*;

pub struct ProblemMatcherEngine {
    matcher: String,
    pending_rust: Option<(TaskSeverity, String)>,
    pending_python: Option<(PathBuf, usize)>,
    pending_eslint_path: Option<PathBuf>,
}

impl ProblemMatcherEngine {
    pub fn new(matcher: &str) -> Self {
        Self {
            matcher: matcher.trim().to_ascii_lowercase(),
            pending_rust: None,
            pending_python: None,
            pending_eslint_path: None,
        }
    }

    pub fn matcher_name(&self) -> &str {
        &self.matcher
    }

    pub fn feed(&mut self, line: &str) -> Vec<TaskDiagnostic> {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            return Vec::new();
        }
        let mut diagnostics = Vec::new();
        if self.wants("rust") {
            if let Some((severity, message)) = parse_rust_header(trimmed) {
                self.pending_rust = Some((severity, message));
                return diagnostics;
            }
            if let Some(pending) = self.pending_rust.take() {
                if let Some((path, line_no, column)) = parse_arrow_location(trimmed) {
                    diagnostics.push(TaskDiagnostic {
                        path,
                        line: line_no,
                        column,
                        severity: pending.0,
                        message: pending.1,
                    });
                    return diagnostics;
                }
                // Keep the header pending only across the immediately following arrow line.
            }
        }
        if self.wants("python") {
            if let Some((path, line_no)) = parse_python_file_line(trimmed) {
                self.pending_python = Some((path, line_no));
                return diagnostics;
            }
            if let Some((path, line_no)) = self.pending_python.clone()
                && let Some(message) = parse_python_exception(trimmed)
            {
                self.pending_python = None;
                diagnostics.push(TaskDiagnostic {
                    path,
                    line: line_no,
                    column: 1,
                    severity: TaskSeverity::Error,
                    message,
                });
                return diagnostics;
            }
        }
        if self.wants("eslint") {
            if looks_like_file_path(trimmed) {
                self.pending_eslint_path = Some(PathBuf::from(trimmed.trim()));
                return diagnostics;
            }
            if let Some(path) = self.pending_eslint_path.clone()
                && let Some((line_no, column, severity, message)) =
                    parse_eslint_location(trimmed)
            {
                diagnostics.push(TaskDiagnostic {
                    path,
                    line: line_no,
                    column,
                    severity,
                    message,
                });
                return diagnostics;
            }
        }
        if self.wants_any(&["java", "maven", "gradle"]) {
            if let Some(diagnostic) = parse_bracket_location(trimmed) {
                diagnostics.push(diagnostic);
                return diagnostics;
            }
        }
        if self.wants("cmake") {
            if let Some(diagnostic) = parse_cmake_error(trimmed) {
                diagnostics.push(diagnostic);
                return diagnostics;
            }
        }
        if self.wants("tsc") || self.wants("msbuild") {
            if let Some(diagnostic) = parse_parenthesized_location(trimmed) {
                diagnostics.push(diagnostic);
                return diagnostics;
            }
        }
        if self.wants("go") {
            if let Some(diagnostic) = parse_colon_location(trimmed, true, TaskSeverity::Error) {
                diagnostics.push(diagnostic);
                return diagnostics;
            }
        }
        if self.wants("gcc")
            || self.wants("rust")
            || self.wants("tsc")
            || self.wants_any(&["java", "maven", "gradle"])
        {
            if let Some(diagnostic) = parse_colon_location(trimmed, true, TaskSeverity::Error) {
                diagnostics.push(diagnostic);
                return diagnostics;
            }
            if let Some(diagnostic) = parse_colon_location(trimmed, false, TaskSeverity::Error) {
                diagnostics.push(diagnostic);
                return diagnostics;
            }
        }
        if self.matcher.is_empty() {
            if let Some(diagnostic) = parse_bracket_location(trimmed) {
                return vec![diagnostic];
            }
            if let Some(diagnostic) = parse_cmake_error(trimmed) {
                return vec![diagnostic];
            }
            if let Some(diagnostic) = parse_parenthesized_location(trimmed) {
                return vec![diagnostic];
            }
            if let Some(diagnostic) = parse_colon_location(trimmed, true, TaskSeverity::Error) {
                return vec![diagnostic];
            }
            if let Some(diagnostic) = parse_colon_location(trimmed, false, TaskSeverity::Error) {
                return vec![diagnostic];
            }
        }
        diagnostics
    }

    fn wants(&self, name: &str) -> bool {
        self.matcher.is_empty() || self.matcher.contains(name)
    }

    fn wants_any(&self, names: &[&str]) -> bool {
        self.matcher.is_empty() || names.iter().any(|name| self.matcher.contains(name))
    }
}

fn parse_severity(text: &str) -> TaskSeverity {
    let lower = text.to_ascii_lowercase();
    if lower.contains("warn") {
        TaskSeverity::Warning
    } else if lower.contains("info") || lower.contains("note") {
        TaskSeverity::Info
    } else {
        TaskSeverity::Error
    }
}

fn parse_rust_header(line: &str) -> Option<(TaskSeverity, String)> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"^(error|warning)(?:\[([A-Za-z0-9_]+)\])?:\s*(.+)$").unwrap()
    });
    let captures = pattern.captures(line)?;
    let severity = parse_severity(&captures[1]);
    let code = captures.get(2).map(|value| format!("[{}] ", value.as_str()));
    let message = format!("{}{}", code.unwrap_or_default(), captures[3].trim());
    Some((severity, message))
}

fn parse_arrow_location(line: &str) -> Option<(PathBuf, usize, usize)> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(r"^-->\s*(.+):(\d+):(\d+)$").unwrap());
    let captures = pattern.captures(line.trim())?;
    Some((
        PathBuf::from(&captures[1]),
        captures[2].parse().ok()?,
        captures[3].parse().ok()?,
    ))
}

fn parse_bracket_location(line: &str) -> Option<TaskDiagnostic> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"^\s*\[(ERROR|WARNING|INFO|WARN)\]\s+(.+?):\[(\d+),(\d+)\]\s*(.+)$").unwrap()
    });
    let captures = pattern.captures(line)?;
    let path = PathBuf::from(captures[2].trim());
    if !looks_like_diagnostic_path(&path) {
        return None;
    }
    let message = captures[5].trim();
    if message.is_empty() {
        return None;
    }
    Some(TaskDiagnostic {
        path,
        line: captures[3].parse().ok()?,
        column: captures[4].parse().ok()?,
        severity: parse_severity(&captures[1]),
        message: message.to_owned(),
    })
}

fn parse_cmake_error(line: &str) -> Option<TaskDiagnostic> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"^CMake (Error|Warning) at (.+):(\d+) \(([^)]+)\):\s*(.*)$").unwrap()
    });
    let captures = pattern.captures(line.trim())?;
    let path = PathBuf::from(captures[2].trim());
    if !looks_like_diagnostic_path(&path) {
        return None;
    }
    let severity = parse_severity(&captures[1]);
    let command = captures[4].trim();
    let tail = captures[5].trim();
    let message = if tail.is_empty() {
        format!("CMake {} in {}", severity.label(), command)
    } else {
        tail.to_owned()
    };
    Some(TaskDiagnostic {
        path,
        line: captures[3].parse().ok()?,
        column: 1,
        severity,
        message,
    })
}

fn parse_parenthesized_location(line: &str) -> Option<TaskDiagnostic> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(
            r"^(.+)\((\d+),(\d+)\):\s*(error|warning|info|note)\s*(?:([A-Za-z]+\d+)\s*:)?\s*(.+)$",
        )
        .unwrap()
    });
    let captures = pattern.captures(line.trim())?;
    let severity = parse_severity(&captures[4]);
    let code = captures.get(5).map(|value| format!("{}: ", value.as_str()));
    Some(TaskDiagnostic {
        path: PathBuf::from(&captures[1]),
        line: captures[2].parse().ok()?,
        column: captures[3].parse().ok()?,
        severity,
        message: format!("{}{}", code.unwrap_or_default(), captures[6].trim()),
    })
}

fn parse_colon_location(
    line: &str,
    with_column: bool,
    default_severity: TaskSeverity,
) -> Option<TaskDiagnostic> {
    static THREE: OnceLock<Regex> = OnceLock::new();
    static TWO: OnceLock<Regex> = OnceLock::new();
    let pattern = if with_column {
        THREE.get_or_init(|| {
            Regex::new(r"^(.*):(\d+):(\d+):\s*(?:(error|warning|note|info|fatal error)\s*:\s*)?(.+)$")
                .unwrap()
        })
    } else {
        TWO.get_or_init(|| {
            Regex::new(r"^(.*):(\d+):\s*(?:(error|warning|note|info|fatal error)\s*:\s*)?(.+)$")
                .unwrap()
        })
    };
    let captures = pattern.captures(line.trim())?;
    let path = captures[1].trim();
    if path.is_empty() || path.contains("://") || path.len() == 1 && path.ends_with(':') {
        return None;
    }
    if !with_column && path.rsplit(['/', '\\']).next().is_some_and(|name| {
        name.eq_ignore_ascii_case("error") || name.eq_ignore_ascii_case("warning")
    }) {
        return None;
    }
    let path = PathBuf::from(path);
    if !looks_like_diagnostic_path(&path) {
        return None;
    }
    let (line_no, column, severity, message) = if with_column {
        (
            captures[2].parse().ok()?,
            captures[3].parse().ok()?,
            captures
                .get(4)
                .map(|value| parse_severity(value.as_str()))
                .unwrap_or(default_severity),
            captures[5].trim(),
        )
    } else {
        (
            captures[2].parse().ok()?,
            1,
            captures
                .get(3)
                .map(|value| parse_severity(value.as_str()))
                .unwrap_or(default_severity),
            captures[4].trim(),
        )
    };
    if message.is_empty() {
        return None;
    }
    Some(TaskDiagnostic {
        path,
        line: line_no,
        column,
        severity,
        message: message.to_owned(),
    })
}

fn looks_like_diagnostic_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.starts_with("http") || text.starts_with("git@") {
        return false;
    }
    if text.contains('/') || text.contains('\\') {
        return true;
    }
    path.extension()
        .is_some_and(|extension| extension.to_string_lossy().len() <= 8)
}

fn parse_python_file_line(line: &str) -> Option<(PathBuf, usize)> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(r#"^\s*File "(.+)", line (\d+)"#).unwrap());
    let captures = pattern.captures(line)?;
    Some((
        PathBuf::from(&captures[1]),
        captures[2].parse().ok()?,
    ))
}

fn parse_python_exception(line: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(r"^([A-Za-z_][A-Za-z0-9_.]*(?:Error|Exception|Warning)):\s*(.+)$").unwrap());
    let captures = pattern.captures(line.trim())?;
    Some(format!("{}: {}", &captures[1], captures[2].trim()))
}

fn looks_like_file_path(line: &str) -> bool {
    let path = Path::new(line.trim());
    (line.contains('/') || line.contains('\\'))
        && path
            .extension()
            .is_some_and(|extension| {
                matches!(
                    extension.to_string_lossy().to_ascii_lowercase().as_str(),
                    "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "vue" | "svelte"
                )
            })
}

fn parse_eslint_location(line: &str) -> Option<(usize, usize, TaskSeverity, String)> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"^\s*(\d+):(\d+)\s+(error|warning)\s+(.+?)(?:\s{2,}(\S+))?\s*$").unwrap()
    });
    let captures = pattern.captures(line)?;
    let mut message = captures[4].trim().to_owned();
    if let Some(rule) = captures.get(5) {
        message.push_str(&format!(" ({})", rule.as_str()));
    }
    Some((
        captures[1].parse().ok()?,
        captures[2].parse().ok()?,
        parse_severity(&captures[3]),
        message,
    ))
}
