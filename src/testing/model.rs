use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TestFramework {
    Cargo,
    Pytest,
    Unittest,
    Jest,
    Vitest,
    GoTest,
    DotNetTest,
    Command,
}

impl TestFramework {
    pub const ALL: [TestFramework; 8] = [
        Self::Cargo,
        Self::Pytest,
        Self::Unittest,
        Self::Jest,
        Self::Vitest,
        Self::GoTest,
        Self::DotNetTest,
        Self::Command,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Cargo => "cargo",
            Self::Pytest => "pytest",
            Self::Unittest => "unittest",
            Self::Jest => "jest",
            Self::Vitest => "vitest",
            Self::GoTest => "go",
            Self::DotNetTest => "dotnet",
            Self::Command => "command",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cargo => "Cargo",
            Self::Pytest => "pytest",
            Self::Unittest => "unittest",
            Self::Jest => "Jest",
            Self::Vitest => "Vitest",
            Self::GoTest => "Go test",
            Self::DotNetTest => ".NET test",
            Self::Command => "Command",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text.trim().to_lowercase().as_str() {
            "cargo" | "rust" => Self::Cargo,
            "pytest" => Self::Pytest,
            "unittest" => Self::Unittest,
            "jest" => Self::Jest,
            "vitest" => Self::Vitest,
            "go" | "gotest" | "go test" => Self::GoTest,
            "dotnet" | "dotnettest" | ".net" => Self::DotNetTest,
            _ => Self::Command,
        }
    }

    pub fn adapter_id(self) -> &'static str {
        match self {
            Self::Cargo => "lldb-dap",
            Self::Pytest | Self::Unittest => "debugpy",
            Self::Jest | Self::Vitest => "js-debug",
            Self::GoTest => "dlv",
            Self::DotNetTest => "netcoredbg",
            Self::Command => "lldb-dap",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestStatus {
    NotRun,
    Running,
    Passed,
    Failed,
    Skipped,
    Errored,
}

impl TestStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotRun => "Not run",
            Self::Running => "Running",
            Self::Passed => "Passed",
            Self::Failed => "Failed",
            Self::Skipped => "Skipped",
            Self::Errored => "Errored",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::NotRun => "○",
            Self::Running => "…",
            Self::Passed => "✓",
            Self::Failed => "✕",
            Self::Skipped => "⊘",
            Self::Errored => "!",
        }
    }

    pub fn is_problem(self) -> bool {
        matches!(self, Self::Failed | Self::Errored)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCase {
    pub id: String,
    pub framework: TestFramework,
    pub name: String,
    pub short_name: String,
    pub suite: String,
    pub file: PathBuf,
    pub relative_file: String,
    pub line: usize,
}

impl TestCase {
    pub fn new(
        framework: TestFramework,
        name: impl Into<String>,
        short_name: impl Into<String>,
        suite: impl Into<String>,
        file: PathBuf,
        root: &Path,
        line: usize,
    ) -> Self {
        let relative_file = relative_path(root, &file);
        let name = name.into();
        let short_name = short_name.into();
        let suite = suite.into();
        let id = stable_test_id(framework, &relative_file, &suite, &short_name);
        Self {
            id,
            framework,
            name,
            short_name,
            suite,
            file,
            relative_file,
            line,
        }
    }
}

pub fn relative_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let mut text = relative.to_string_lossy().replace('\\', "/");
    while let Some(stripped) = text.strip_prefix("./") {
        text = stripped.to_string();
    }
    text
}

pub fn stable_test_id(framework: TestFramework, relative_file: &str, suite: &str, short_name: &str) -> String {
    let normalized_path = relative_file
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_lowercase();
    let key = format!(
        "{}|{}|{}|{}",
        framework.id(),
        normalized_path,
        suite.trim().to_lowercase(),
        short_name.trim().to_lowercase()
    );
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:016x}", hash)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrame {
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub function: Option<String>,
}

impl StackFrame {
    pub fn label(&self) -> String {
        let location = match (&self.file, self.line) {
            (Some(file), Some(line)) => format!("{}:{line}", file.display()),
            (Some(file), None) => file.display().to_string(),
            (None, Some(line)) => format!("line {line}"),
            (None, None) => String::new(),
        };
        match (&self.function, location.is_empty()) {
            (Some(function), false) => format!("{function} ({location})"),
            (Some(function), true) => function.clone(),
            (None, _) => location,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffLine {
    Equal(String),
    Delete(String),
    Insert(String),
}

impl DiffLine {
    pub fn text(&self) -> &str {
        match self {
            Self::Equal(text) | Self::Delete(text) | Self::Insert(text) => text,
        }
    }

    pub fn marker(&self) -> &'static str {
        match self {
            Self::Equal(_) => " ",
            Self::Delete(_) => "-",
            Self::Insert(_) => "+",
        }
    }
}

pub fn line_diff(expected: &str, actual: &str) -> Vec<DiffLine> {
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    let rows = expected_lines.len();
    let cols = actual_lines.len();
    let mut table = vec![vec![0usize; cols + 1]; rows + 1];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            table[i][j] = if expected_lines[i] == actual_lines[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut diff = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        if expected_lines[i] == actual_lines[j] {
            diff.push(DiffLine::Equal(expected_lines[i].to_string()));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            diff.push(DiffLine::Delete(expected_lines[i].to_string()));
            i += 1;
        } else {
            diff.push(DiffLine::Insert(actual_lines[j].to_string()));
            j += 1;
        }
    }
    while i < rows {
        diff.push(DiffLine::Delete(expected_lines[i].to_string()));
        i += 1;
    }
    while j < cols {
        diff.push(DiffLine::Insert(actual_lines[j].to_string()));
        j += 1;
    }
    diff
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FailureDetail {
    pub message: Option<String>,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub diff: Vec<DiffLine>,
}

impl FailureDetail {
    pub fn from_parts(message: Option<String>, expected: Option<String>, actual: Option<String>) -> Self {
        let diff = match (&expected, &actual) {
            (Some(expected), Some(actual)) => line_diff(expected, actual),
            (Some(expected), None) => expected
                .lines()
                .map(|line| DiffLine::Delete(line.to_string()))
                .collect(),
            (None, Some(actual)) => actual
                .lines()
                .map(|line| DiffLine::Insert(line.to_string()))
                .collect(),
            (None, None) => Vec::new(),
        };
        Self {
            message,
            expected,
            actual,
            diff,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestResult {
    pub id: String,
    pub framework: TestFramework,
    pub name: String,
    pub short_name: String,
    pub suite: String,
    pub file: PathBuf,
    pub relative_file: String,
    pub status: TestStatus,
    pub duration_ms: Option<u64>,
    pub message: Option<String>,
    pub failure: Option<FailureDetail>,
    pub stack_frames: Vec<StackFrame>,
    pub output: Option<String>,
}

impl TestResult {
    pub fn from_case(test: &TestCase) -> Self {
        Self {
            id: test.id.clone(),
            framework: test.framework,
            name: test.name.clone(),
            short_name: test.short_name.clone(),
            suite: test.suite.clone(),
            file: test.file.clone(),
            relative_file: test.relative_file.clone(),
            status: TestStatus::NotRun,
            duration_ms: None,
            message: None,
            failure: None,
            stack_frames: Vec::new(),
            output: None,
        }
    }

    #[cfg(test)]
    pub fn synthetic(framework: TestFramework, name: &str, status: TestStatus) -> Self {
        Self {
            id: stable_test_id(framework, "", "", name),
            framework,
            name: name.to_string(),
            short_name: name.to_string(),
            suite: String::new(),
            file: PathBuf::new(),
            relative_file: String::new(),
            status,
            duration_ms: None,
            message: None,
            failure: None,
            stack_frames: Vec::new(),
            output: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestSuiteConfig {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framework: Option<String>,
    #[serde(default)]
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coverage_args: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestSummary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub errored: usize,
    pub skipped: usize,
    pub not_run: usize,
    pub running: usize,
}

impl TestSummary {
    pub fn of(cases: &[TestCase], results: &BTreeMap<String, TestResult>) -> Self {
        let mut summary = Self { total: cases.len(), ..Default::default() };
        for case in cases {
            match results.get(&case.id).map(|result| result.status).unwrap_or(TestStatus::NotRun) {
                TestStatus::Passed => summary.passed += 1,
                TestStatus::Failed => summary.failed += 1,
                TestStatus::Errored => summary.errored += 1,
                TestStatus::Skipped => summary.skipped += 1,
                TestStatus::Running => summary.running += 1,
                TestStatus::NotRun => summary.not_run += 1,
            }
        }
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_ids_survive_workspace_moves_and_case_changes() {
        let root_a = Path::new(r"C:\Users\one\proj");
        let root_b = Path::new(r"D:\Moved\proj");
        let case_a = TestCase::new(
            TestFramework::Cargo,
            "tests::parses",
            "parses",
            "tests",
            root_a.join("src").join("lib.rs"),
            root_a,
            12,
        );
        let case_b = TestCase::new(
            TestFramework::Cargo,
            "tests::parses",
            "parses",
            "tests",
            root_b.join("src").join("lib.rs"),
            root_b,
            12,
        );
        assert_eq!(case_a.id, case_b.id);
        let other = TestCase::new(
            TestFramework::Cargo,
            "tests::parses2",
            "parses2",
            "tests",
            root_b.join("src").join("lib.rs"),
            root_b,
            14,
        );
        assert_ne!(case_a.id, other.id);
        assert_eq!(case_a.relative_file, "src/lib.rs");
    }

    #[test]
    fn failure_diff_marks_equal_deleted_and_inserted_lines() {
        let detail = FailureDetail::from_parts(
            Some("values differ".into()),
            Some("alpha\nbeta\ngamma".into()),
            Some("alpha\nBETA\ngamma\ndelta".into()),
        );
        assert_eq!(detail.diff[0], DiffLine::Equal("alpha".into()));
        assert_eq!(detail.diff[1], DiffLine::Delete("beta".into()));
        assert_eq!(detail.diff[2], DiffLine::Insert("BETA".into()));
        assert_eq!(detail.diff[3], DiffLine::Equal("gamma".into()));
        assert_eq!(detail.diff[4], DiffLine::Insert("delta".into()));
        assert_eq!(detail.diff[1].marker(), "-");
    }
}
