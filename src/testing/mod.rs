pub mod coverage;
pub mod discover;
pub mod junit;
pub mod manager;
pub mod model;
pub mod parse;

#[cfg(test)]
mod tests;

pub use coverage::CoverageStatus;
#[cfg(test)]
pub use discover::discover_tests;
#[cfg(test)]
pub use manager::TestPhase;
pub use manager::{TestManager, TestScope};
#[cfg(test)]
pub use model::FailureDetail;
pub use model::{
    DiffLine, StackFrame, TestCase, TestFramework, TestResult, TestStatus,
    TestSuiteConfig, TestSummary,
};
pub use parse::strip_ansi;
