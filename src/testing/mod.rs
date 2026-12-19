pub mod coverage;
pub mod discover;
pub mod junit;
pub mod manager;
pub mod model;
pub mod parse;

#[cfg(test)]
mod tests;

pub use coverage::{CoverageReport, CoverageStatus, CoverageSummary, FileCoverage};
pub use discover::{detected_frameworks, discover_tests, framework_for_path};
pub use junit::junit_xml;
pub use manager::{CommandSpec, TestManager, TestPhase, TestScope};
pub use model::{
    DiffLine, FailureDetail, StackFrame, TestCase, TestFramework, TestResult, TestStatus,
    TestSuiteConfig, TestSummary, line_diff, relative_path, stable_test_id,
};
pub use parse::{parse_output, parse_stack_frames, strip_ansi};
