use super::model::{TestResult, TestStatus};

pub fn junit_xml(suite_name: &str, results: &[TestResult]) -> String {
    let tests = results.len();
    let failures = results.iter().filter(|result| result.status == TestStatus::Failed).count();
    let errors = results.iter().filter(|result| result.status == TestStatus::Errored).count();
    let skipped = results.iter().filter(|result| result.status == TestStatus::Skipped).count();
    let time: f64 = results
        .iter()
        .filter_map(|result| result.duration_ms)
        .sum::<u64>() as f64
        / 1000.0;
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(&format!(
        "<testsuites tests=\"{tests}\" failures=\"{failures}\" errors=\"{errors}\" skipped=\"{skipped}\" time=\"{time:.3}\">\n"
    ));
    xml.push_str(&format!(
        "  <testsuite name=\"{}\" tests=\"{tests}\" failures=\"{failures}\" errors=\"{errors}\" skipped=\"{skipped}\" time=\"{time:.3}\">\n",
        escape_xml(suite_name)
    ));
    for result in results {
        let classname = if result.suite.trim().is_empty() {
            suite_name.to_string()
        } else {
            result.suite.clone()
        };
        let time_seconds = result.duration_ms.unwrap_or(0) as f64 / 1000.0;
        xml.push_str(&format!(
            "    <testcase classname=\"{}\" name=\"{}\" time=\"{time_seconds:.3}\"",
            escape_xml(&classname),
            escape_xml(&result.name)
        ));
        let body = failure_body(result);
        match result.status {
            TestStatus::Failed => {
                xml.push_str(&format!(">\n      <failure message=\"{}\">{}</failure>\n    </testcase>\n", escape_xml(&failure_message(result)), escape_xml(&body)));
            }
            TestStatus::Errored => {
                xml.push_str(&format!(">\n      <error message=\"{}\">{}</error>\n    </testcase>\n", escape_xml(&failure_message(result)), escape_xml(&body)));
            }
            TestStatus::Skipped => {
                xml.push_str(&format!(">\n      <skipped message=\"{}\"/>\n    </testcase>\n", escape_xml(&failure_message(result))));
            }
            _ => {
                xml.push_str("/>\n");
            }
        }
    }
    xml.push_str("  </testsuite>\n</testsuites>\n");
    xml
}

fn failure_message(result: &TestResult) -> String {
    if let Some(message) = result.message.as_deref().filter(|message| !message.trim().is_empty()) {
        return message.lines().next().unwrap_or(message).trim().to_string();
    }
    if let Some(failure) = &result.failure {
        if let Some(message) = failure.message.as_deref().filter(|message| !message.trim().is_empty()) {
            return message.lines().next().unwrap_or(message).trim().to_string();
        }
        if let (Some(expected), Some(actual)) = (&failure.expected, &failure.actual) {
            return format!("expected {expected}, got {actual}");
        }
    }
    result.status.label().to_string()
}

fn failure_body(result: &TestResult) -> String {
    let mut parts = Vec::new();
    if let Some(failure) = &result.failure {
        if let Some(message) = &failure.message {
            parts.push(message.clone());
        }
        if let Some(expected) = &failure.expected {
            parts.push(format!("expected: {expected}"));
        }
        if let Some(actual) = &failure.actual {
            parts.push(format!("actual: {actual}"));
        }
    }
    for frame in &result.stack_frames {
        parts.push(format!("at {}", frame.label()));
    }
    if let Some(output) = &result.output {
        parts.push(output.trim().to_string());
    }
    if parts.is_empty() {
        if let Some(message) = &result.message {
            parts.push(message.clone());
        }
    }
    parts.join("\n")
}

fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            ch if ch.is_control() && !matches!(ch, '\n' | '\r' | '\t') => {}
            ch => escaped.push(ch),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::model::FailureDetail;

    #[test]
    fn junit_xml_exports_counts_failures_errors_skips_and_escapes_text() {
        let mut passed = TestResult::synthetic(crate::testing::model::TestFramework::Cargo, "adds", TestStatus::Passed);
        passed.suite = "math".into();
        passed.duration_ms = Some(15);
        let mut failed = TestResult::synthetic(crate::testing::model::TestFramework::Cargo, "breaks <x>", TestStatus::Failed);
        failed.message = Some("assertion \"x\" failed".into());
        failed.failure = Some(FailureDetail::from_parts(Some("values differ".into()), Some("3".into()), Some("2".into())));
        failed.stack_frames = vec![crate::testing::model::StackFrame {
            file: Some(std::path::PathBuf::from("src/lib.rs")),
            line: Some(12),
            column: Some(5),
            function: Some("tests::breaks".into()),
        }];
        let mut skipped = TestResult::synthetic(crate::testing::model::TestFramework::Cargo, "slow", TestStatus::Skipped);
        skipped.message = Some("ignored".into());
        let xml = junit_xml("Nova & Tests", &[passed, failed, skipped]);
        assert!(xml.starts_with("<?xml version=\"1.0\""));
        assert!(xml.contains("tests=\"3\""));
        assert!(xml.contains("failures=\"1\""));
        assert!(xml.contains("skipped=\"1\""));
        assert!(xml.contains("<testsuite name=\"Nova &amp; Tests\""));
        assert!(xml.contains("name=\"breaks &lt;x&gt;\""));
        assert!(xml.contains("<failure message=\"assertion &quot;x&quot; failed\">"));
        assert!(xml.contains("expected: 3"));
        assert!(xml.contains("at tests::breaks (src/lib.rs:12)"));
        assert!(xml.contains("<skipped message=\"ignored\"/>"));
        assert!(xml.contains("time=\"0.015\""));
    }
}
