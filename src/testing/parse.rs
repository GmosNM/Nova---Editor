use std::path::{Path, PathBuf};

use super::model::{
    FailureDetail, StackFrame, TestCase, TestFramework, TestResult, TestStatus,
};

pub fn parse_output(framework: TestFramework, output: &str, root: &Path) -> Vec<TestResult> {
    let cleaned = strip_ansi(output);
    let mut results = match framework {
        TestFramework::Cargo => parse_cargo(&cleaned, root),
        TestFramework::Pytest => parse_pytest(&cleaned, root),
        TestFramework::Unittest => parse_unittest(&cleaned, root),
        TestFramework::Jest | TestFramework::Vitest => parse_javascript(&cleaned, root, framework),
        TestFramework::GoTest => parse_go(&cleaned, root),
        TestFramework::DotNetTest => parse_dotnet(&cleaned, root),
        TestFramework::Command => parse_generic(&cleaned, root),
    };
    for result in &mut results {
        if result.failure.is_none() && result.status.is_problem() {
            if let Some(message) = result.message.clone() {
                result.failure = Some(FailureDetail::from_parts(Some(message), None, None));
            }
        }
    }
    results
}

pub fn strip_ansi(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if next.is_ascii_alphabetic() {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '\u{7}' || next == '\\' {
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        result.push(ch);
    }
    result
}

fn base_result(
    framework: TestFramework,
    root: &Path,
    file: &Path,
    suite: &str,
    short: &str,
    full: &str,
    status: TestStatus,
) -> TestResult {
    let case = TestCase::new(
        framework,
        full.to_string(),
        short.to_string(),
        suite.to_string(),
        file.to_path_buf(),
        root,
        0,
    );
    let mut result = TestResult::from_case(&case);
    result.status = status;
    result
}

fn resolve_path(root: &Path, raw: &str) -> PathBuf {
    let raw = raw.trim().trim_matches('"').replace('\\', "/");
    let path = PathBuf::from(&raw);
    if path.is_absolute() || raw.len() > 1 && raw.as_bytes()[1] == b':' {
        return PathBuf::from(raw);
    }
    root.join(raw)
}

fn duration_ms_from_label(label: &str) -> Option<u64> {
    let lower = label.to_lowercase();
    if let Some(value) = lower
        .strip_suffix("ms")
        .or_else(|| lower.strip_suffix(" ms"))
        .and_then(|text| text.trim().parse::<f64>().ok())
    {
        return Some(value.round() as u64);
    }
    if let Some(value) = lower
        .strip_suffix('s')
        .and_then(|text| text.trim().parse::<f64>().ok())
    {
        return Some((value * 1000.0).round() as u64);
    }
    None
}

fn split_trailing_duration(text: &str) -> (String, Option<u64>) {
    let trimmed = text.trim_end();
    for (open_char, close_char) in [('(', ')'), ('[', ']')] {
        if let Some(open) = trimmed.rfind(open_char) {
            if trimmed.ends_with(close_char) {
                let inner = &trimmed[open + 1..trimmed.len() - 1];
                if let Some(ms) = duration_ms_from_label(inner) {
                    return (trimmed[..open].trim_end().to_string(), Some(ms));
                }
            }
        }
    }
    (trimmed.to_string(), None)
}

pub fn parse_stack_frames(text: &str, root: &Path) -> Vec<StackFrame> {
    let mut frames = Vec::new();
    for line in text.lines() {
        if let Some(frame) = parse_stack_line(line, root) {
            if !frames.iter().any(|existing: &StackFrame| {
                existing.file == frame.file && existing.line == frame.line && existing.function == frame.function
            }) {
                frames.push(frame);
            }
        }
        if frames.len() >= 32 {
            break;
        }
    }
    frames
}

pub fn parse_stack_line(line: &str, root: &Path) -> Option<StackFrame> {
    let trimmed = strip_ansi(line).trim().to_string();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("File \"") {
        let (path, after) = rest.split_once('"')?;
        let after = after.trim_start_matches(',').trim();
        let after = after.strip_prefix("line ")?;
        let line_number: String = after.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        let function = after
            .split_once("in ")
            .map(|(_, function)| function.trim().to_string())
            .filter(|function| !function.is_empty());
        return Some(StackFrame {
            file: Some(resolve_path(root, path)),
            line: line_number.parse().ok(),
            column: None,
            function,
        });
    }
    if let Some(position) = trimmed.find("panicked at ") {
        let rest = &trimmed[position + "panicked at ".len()..];
        let location = rest.split_whitespace().next().unwrap_or("").trim_end_matches(':');
        if let Some((file, line, column)) = parse_location(location) {
            return Some(StackFrame {
                file: Some(resolve_path(root, &file)),
                line: Some(line),
                column,
                function: None,
            });
        }
    }
    let lowered = trimmed.to_lowercase();
    if lowered.starts_with("thread '") && lowered.contains("panicked at") {
        return None;
    }
    if lowered.starts_with("e   ") || lowered.starts_with("error:") && !lowered.contains(" at ") {
        return None;
    }
    let (body, function_hint) = if let Some(rest) = trimmed.strip_prefix("at ") {
        (rest.trim(), None)
    } else if let Some(rest) = trimmed.strip_prefix("❯ ") {
        (rest.trim(), None)
    } else if let Some(rest) = trimmed.strip_prefix("in ") {
        (rest.trim(), None)
    } else {
        (trimmed.as_str(), None)
    };
    if let Some((open, close)) = paren_group(body) {
        let inner = body[open + 1..close].trim();
        if let Some((file, line, column)) = parse_location(inner) {
            let function = body[..open].trim();
            let function = if function.is_empty() {
                function_hint
            } else {
                Some(function.to_string())
            };
            return Some(StackFrame {
                file: Some(resolve_path(root, &file)),
                line: Some(line),
                column,
                function,
            });
        }
    }
    if let Some((left, function)) = body.split_once(": in ") {
        if let Some((file, line, _)) = parse_location(left) {
            let function = function.split_whitespace().next().map(str::to_string);
            return Some(StackFrame {
                file: Some(resolve_path(root, &file)),
                line: Some(line),
                column: None,
                function,
            });
        }
    }
    let location_part = body.split_whitespace().last()?;
    if !(location_part.contains(':') && (location_part.contains('.') || location_part.contains('/') || location_part.contains('\\') || body.contains("::"))) {
        return None;
    }
    let (file, line, column) = parse_location(location_part)?;
    if file.is_empty() || file.contains("://") || file == "line" {
        return None;
    }
    let function = body[..body.rfind(location_part).unwrap_or(0)].trim().trim_end_matches('-').trim();
    Some(StackFrame {
        file: Some(resolve_path(root, &file)),
        line: Some(line),
        column,
        function: if function.is_empty() {
            None
        } else {
            Some(function.to_string())
        },
    })
}

fn paren_group(text: &str) -> Option<(usize, usize)> {
    let open = text.rfind('(')?;
    let close = text.rfind(')')?;
    if close > open {
        Some((open, close))
    } else {
        None
    }
}

fn parse_location(text: &str) -> Option<(String, usize, Option<usize>)> {
    let trimmed = text.trim().trim_start_matches("(at ").trim_end_matches(')');
    let parts: Vec<&str> = trimmed.rsplitn(3, ':').collect();
    let first = parts.first().copied()?;
    let first_number = !first.is_empty() && first.chars().all(|ch| ch.is_ascii_digit());
    let second = parts.get(1).copied()?;
    let third = parts.get(2).copied();
    if first_number && second.chars().all(|ch| ch.is_ascii_digit()) && !second.is_empty() {
        let column: Option<usize> = first.parse().ok();
        let line = second.parse().ok()?;
        if let Some(path) = third {
            if path.is_empty() {
                let file = second.to_string();
                let line = column?;
                return Some((file, line, None));
            }
            return Some((path.to_string(), line, column));
        }
        return Some((second.to_string(), column?, None));
    }
    if let Some(path) = third {
        if first_number {
            // Windows drive paths without a column: "C:\src\main.rs:12".
            if second.len() == 1 && second.chars().all(|ch| ch.is_ascii_alphabetic()) && (path.starts_with('\\') || path.starts_with('/')) {
                return Some((format!("{second}:{path}"), first.parse().ok()?, None));
            }
            return Some((format!("{path}:{second}"), first.parse().ok()?, None));
        }
    } else if first_number {
        return Some((second.to_string(), first.parse().ok()?, None));
    }
    None
}

// Cargo

fn parse_cargo(output: &str, root: &Path) -> Vec<TestResult> {
    let mut results: Vec<TestResult> = Vec::new();
    let mut blocks: Vec<(String, String)> = Vec::new();
    let lines: Vec<&str> = output.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let trimmed = lines[index].trim();
        if let Some(rest) = trimmed.strip_prefix("test ") {
            if let Some((name, status_part)) = rest.split_once(" ... ") {
                let status_token = status_part.split_whitespace().next().unwrap_or("");
                let status = match status_token {
                    "ok" => Some(TestStatus::Passed),
                    "FAILED" => Some(TestStatus::Failed),
                    "ignored" => Some(TestStatus::Skipped),
                    _ => None,
                };
                if let Some(status) = status {
                    let name = name.trim();
                    if !name.contains(" - ") || name.contains("::") {
                        let short = name.rsplit("::").next().unwrap_or(name);
                        let suite = name
                            .rsplit_once("::")
                            .map(|(suite, _)| suite.to_string())
                            .unwrap_or_default();
                        let mut result = base_result(
                            TestFramework::Cargo,
                            root,
                            Path::new(""),
                            &suite,
                            short,
                            name,
                            status,
                        );
                        if status_token == "ignored" {
                            result.message = Some("ignored".into());
                        }
                        results.push(result);
                    }
                }
            }
        } else if let Some(block_name) = trimmed
            .strip_prefix("---- ")
            .and_then(|rest| rest.strip_suffix(" stdout ----"))
        {
            let mut block = String::new();
            index += 1;
            while index < lines.len() {
                let line = lines[index];
                let trimmed_line = line.trim();
                if trimmed_line.starts_with("---- ") && trimmed_line.ends_with(" stdout ----") {
                    break;
                }
                if trimmed_line == "failures:" || trimmed_line.starts_with("test result:") {
                    break;
                }
                block.push_str(line);
                block.push('\n');
                index += 1;
            }
            blocks.push((block_name.trim().to_string(), block));
            continue;
        }
        index += 1;
    }
    for (name, block) in blocks {
        let detail = cargo_failure_detail(&block, root);
        let short = name.rsplit("::").next().unwrap_or(&name);
        if let Some(result) = results
            .iter_mut()
            .find(|result| result.name == name || result.short_name == short)
        {
            result.status = TestStatus::Failed;
            result.message = detail.message.clone();
            result.failure = Some(detail.clone());
            result.stack_frames = parse_stack_frames(&block, root);
            result.output = Some(block);
        } else {
            let suite = name.rsplit_once("::").map(|(suite, _)| suite.to_string()).unwrap_or_default();
            let mut result = base_result(TestFramework::Cargo, root, Path::new(""), &suite, short, &name, TestStatus::Failed);
            result.message = detail.message.clone();
            result.failure = Some(detail);
            result.stack_frames = parse_stack_frames(&block, root);
            result.output = Some(block);
            results.push(result);
        }
    }
    results
}

fn cargo_failure_detail(block: &str, root: &Path) -> FailureDetail {
    let mut message_parts = Vec::new();
    let mut expected = None;
    let mut actual = None;
    for line in block.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("left:") {
            actual = Some(trimmed.trim_start_matches("left:").trim().to_string());
        } else if trimmed.starts_with("right:") {
            expected = Some(trimmed.trim_start_matches("right:").trim().to_string());
        } else if trimmed.starts_with("panicked at ") || trimmed.starts_with("assertion") {
            message_parts.push(trimmed.to_string());
        } else if trimmed.contains("left:") && trimmed.contains("right:") && trimmed.starts_with('(') {
            // legacy: assertion failed: `(left == right)` with values on following lines
        }
    }
    let mut message = message_parts.join("\n");
    if message.is_empty() {
        let first = block
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with("note:"));
        if let Some(first) = first {
            message = first.to_string();
        }
    }
    let _ = root;
    let message = if message.is_empty() { None } else { Some(message) };
    FailureDetail::from_parts(message, expected, actual)
}

// pytest

fn parse_pytest(output: &str, root: &Path) -> Vec<TestResult> {
    let mut results: Vec<TestResult> = Vec::new();
    let lines: Vec<&str> = output.lines().collect();
    for line in &lines {
        let trimmed = strip_ansi(line).trim().to_string();
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        let status = match tokens[1] {
            "PASSED" => Some(TestStatus::Passed),
            "FAILED" => Some(TestStatus::Failed),
            "ERROR" => Some(TestStatus::Errored),
            "SKIPPED" | "XFAIL" => Some(TestStatus::Skipped),
            "XPASS" => Some(TestStatus::Passed),
            _ => None,
        };
        let Some(status) = status else {
            continue;
        };
        let nodeid = tokens[0];
        if !nodeid.contains("::") && !nodeid.ends_with(".py") {
            continue;
        }
        if let Some(result) = pytest_result(nodeid, status, root) {
            results.push(result);
        }
    }
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let trimmed = lines[index].trim();
        if trimmed.starts_with('_') && trimmed.ends_with('_') && trimmed.chars().filter(|ch| *ch == '_').count() >= 5 {
            let title = trimmed.trim_matches('_').trim().to_string();
            let mut block = String::new();
            index += 1;
            while index < lines.len() {
                let line = lines[index];
                let line_trimmed = line.trim();
                if line_trimmed.starts_with('_')
                    && line_trimmed.ends_with('_')
                    && line_trimmed.chars().filter(|ch| *ch == '_').count() >= 5
                    && line_trimmed.len() > 3
                {
                    break;
                }
                if line_trimmed.starts_with("=====") && line_trimmed.ends_with("=====") {
                    break;
                }
                block.push_str(line);
                block.push('\n');
                index += 1;
            }
            if !title.is_empty() {
                blocks.push((title, block));
            }
            continue;
        }
        index += 1;
    }
    for (title, block) in blocks {
        let detail = pytest_failure_detail(&block);
        let short = title.rsplit("::").next().unwrap_or(&title);
        let short = short.rsplit('.').next().unwrap_or(short);
        let candidate = results.iter_mut().find(|result| {
            result.status != TestStatus::Passed
                && (result.short_name == short
                    || result.short_name.ends_with(&format!("::{short}"))
                    || result.name.ends_with(&format!("::{short}"))
                    || result.short_name == title)
        });
        if let Some(result) = candidate {
            if result.status == TestStatus::Skipped {
                continue;
            }
            result.status = TestStatus::Failed;
            result.message = detail.message.clone();
            result.failure = Some(detail);
            result.stack_frames = parse_stack_frames(&block, root);
            result.output = Some(block);
        }
    }
    for line in &lines {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("FAILED ").or_else(|| trimmed.strip_prefix("ERROR ")) {
            if let Some((nodeid, message)) = rest.split_once(" - ") {
                let short = nodeid.rsplit("::").next().unwrap_or(nodeid);
                if let Some(result) = results.iter_mut().find(|result| result.short_name == short || result.name.ends_with(short)) {
                    if result.message.is_none() {
                        result.message = Some(message.trim().to_string());
                    }
                }
            }
        }
    }
    results
}

fn pytest_result(nodeid: &str, status: TestStatus, root: &Path) -> Option<TestResult> {
    let (file_part, rest) = match nodeid.split_once("::") {
        Some((file, rest)) => (file, Some(rest)),
        None => (nodeid, None),
    };
    let file = resolve_path(root, file_part);
    let segments: Vec<&str> = rest.map(|rest| rest.split("::").collect()).unwrap_or_default();
    let short = segments.last().copied().unwrap_or(file_part);
    let suite = if segments.len() > 1 {
        segments[..segments.len() - 1].join("::")
    } else {
        Path::new(file_part)
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    Some(base_result(TestFramework::Pytest, root, &file, &suite, short, nodeid, status))
}

fn pytest_failure_detail(block: &str) -> FailureDetail {
    let mut message_lines = Vec::new();
    let mut expected = None;
    let mut actual = None;
    for line in block.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix('E') else {
            continue;
        };
        let rest = rest.trim().trim_start_matches("   ").trim();
        if rest.starts_with("assert ") {
            let expression = rest.trim_start_matches("assert ").trim();
            if let Some(result) = parse_comparison(expression) {
                actual = Some(result.0);
                expected = Some(result.1);
            }
            message_lines.push(rest.to_string());
        } else if !rest.is_empty() {
            message_lines.push(rest.to_string());
        }
    }
    let message = if message_lines.is_empty() {
        None
    } else {
        Some(message_lines.join("\n"))
    };
    FailureDetail::from_parts(message, expected, actual)
}

fn parse_comparison(expression: &str) -> Option<(String, String)> {
    for operator in [" == ", " != "] {
        if let Some((left, right)) = expression.split_once(operator) {
            let left = left.trim().trim_start_matches("assert ").trim();
            let right = right.trim();
            if !left.is_empty() && !right.is_empty() && !left.contains('(') {
                return Some((left.to_string(), right.to_string()));
            }
        }
    }
    None
}

// unittest

fn parse_unittest(output: &str, root: &Path) -> Vec<TestResult> {
    let mut results: Vec<TestResult> = Vec::new();
    let lines: Vec<&str> = output.lines().collect();
    for line in &lines {
        let trimmed = line.trim();
        let Some((left, right)) = trimmed.split_once(" ... ") else {
            continue;
        };
        if left.contains(' ') && !left.contains('(') {
            // combined test runner uses "test (module) ... ok"
        }
        let status_token = right.split_whitespace().next().unwrap_or("");
        let status = match status_token {
            "ok" => Some(TestStatus::Passed),
            "FAIL" => Some(TestStatus::Failed),
            "ERROR" => Some(TestStatus::Errored),
            "skipped" => Some(TestStatus::Skipped),
            _ => None,
        };
        let Some(status) = status else {
            continue;
        };
        let (short, full) = match left.split_once(" (") {
            Some((short, full)) => (short.trim().to_string(), full.trim_end_matches(')').to_string()),
            None => (left.to_string(), left.to_string()),
        };
        let parts: Vec<&str> = full.split('.').collect();
        let (suite, file_guess) = if parts.len() >= 3 {
            let module = parts[..parts.len() - 2].join(".");
            (
                parts[parts.len() - 2].to_string(),
                root.join(format!("{}.py", module.replace('.', "/"))),
            )
        } else if parts.len() == 2 {
            (String::new(), root.join(format!("{}.py", parts[0].replace('.', "/"))))
        } else {
            (String::new(), root.join(format!("{full}.py")))
        };
        let mut result = base_result(TestFramework::Unittest, root, &file_guess, &suite, &short, &full, status);
        if status == TestStatus::Skipped {
            result.message = Some(right.trim_start_matches("skipped").trim().to_string());
        }
        results.push(result);
    }
    let mut index = 0;
    while index < lines.len() {
        let trimmed = lines[index].trim();
        let header = trimmed
            .strip_prefix("FAIL: ")
            .or_else(|| trimmed.strip_prefix("ERROR: "));
        if let Some(header) = header {
            let is_error = trimmed.starts_with("ERROR:");
            let mut block = String::new();
            index += 1;
            let mut skipped_rule = false;
            while index < lines.len() {
                let line = lines[index];
                let line_trimmed = line.trim();
                if line_trimmed.starts_with("=====") {
                    break;
                }
                if line_trimmed.starts_with("-----") {
                    if !skipped_rule && block.is_empty() {
                        skipped_rule = true;
                        index += 1;
                        continue;
                    }
                    break;
                }
                block.push_str(line);
                block.push('\n');
                index += 1;
            }
            let (short, full) = match header.split_once(" (") {
                Some((short, full)) => (short.trim(), full.trim_end_matches(')')),
                None => (header.trim(), header.trim()),
            };
            let frames = parse_stack_frames(&block, root);
            let message = block
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with("Traceback"))
                .last()
                .map(str::to_string);
            let (actual, expected) = message
                .as_deref()
                .and_then(|message| {
                    message
                        .strip_prefix("AssertionError:")
                        .or_else(|| message.strip_prefix("ValueError:"))
                })
                .map(str::trim)
                .and_then(parse_inequality)
                .map(|(actual, expected)| (Some(actual), Some(expected)))
                .unwrap_or((None, None));
            let detail = FailureDetail::from_parts(message.clone(), expected, actual);
            let target = results.iter_mut().find(|result| {
                result.short_name == short || result.name == full || result.name.ends_with(&format!(".{short}"))
            });
            if let Some(result) = target {
                result.status = if is_error { TestStatus::Errored } else { TestStatus::Failed };
                result.message = message;
                result.failure = Some(detail);
                result.stack_frames = frames;
                result.output = Some(block);
            }
            continue;
        }
        index += 1;
    }
    results
}

fn parse_inequality(text: &str) -> Option<(String, String)> {
    for operator in [" != ", " == "] {
        if let Some((left, right)) = text.split_once(operator) {
            return Some((left.trim().to_string(), right.trim().to_string()));
        }
    }
    None
}

// Jest / Vitest

fn parse_javascript(output: &str, root: &Path, framework: TestFramework) -> Vec<TestResult> {
    let mut results: Vec<TestResult> = Vec::new();
    let mut current_file = PathBuf::new();
    let mut describes: Vec<(usize, String)> = Vec::new();
    let mut pending_header_failure: Option<(PathBuf, String, String)> = None;
    let mut failure_blocks: Vec<(String, String)> = Vec::new();
    let mut active_block: Option<(String, String)> = None;
    let lines: Vec<&str> = output.lines().collect();
    for line in &lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = line.chars().take_while(|ch| *ch == ' ' || *ch == '\t').count();
        while describes.last().is_some_and(|(entry_indent, _)| *entry_indent >= indent) {
            describes.pop();
        }
        if let Some(rest) = trimmed.strip_prefix("PASS ").or_else(|| trimmed.strip_prefix("FAIL ")) {
            let rest_trimmed = rest.trim();
            let parts: Vec<&str> = rest_trimmed.split(" > ").collect();
            let file_token = parts[0].split_whitespace().next().unwrap_or("");
            if file_token.contains('.') || file_token.contains('/') || file_token.contains('\\') {
                current_file = resolve_path(root, file_token);
            }
            if trimmed.starts_with("FAIL ") && parts.len() > 1 && rest_trimmed.contains(" > ") {
                let names: Vec<&str> = rest_trimmed.split(" > ").map(str::trim).collect();
                let file_token = names[0].split_whitespace().last().unwrap_or(names[0]);
                let suite_name = names[1..names.len() - 1].join(" > ");
                let short = names[names.len() - 1].to_string();
                pending_header_failure = Some((resolve_path(root, file_token), suite_name, short));
            }
            continues_without_clearing(true);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('●') {
            if let Some((title, block)) = active_block.take() {
                failure_blocks.push((title, block));
            }
            active_block = Some((rest.trim().to_string(), String::new()));
            continue;
        }
        if let Some((_, block)) = active_block.as_mut() {
            if trimmed.starts_with("Test Suites:") || trimmed.starts_with("Tests:") || trimmed.starts_with("Snapshots:") {
                // summary starts after failure blocks
            } else {
                block.push_str(line);
                block.push('\n');
                continue;
            }
        }
        let symbol_status = line
            .chars()
            .find(|ch| matches!(ch, '✓' | '✔' | '×' | '✕' | '✗' | '○' | '↓'))
            .filter(|symbol| *symbol != '↓')
            .map(|symbol| match symbol {
                '✓' | '✔' => (TestStatus::Passed, symbol),
                '×' | '✕' | '✗' => (TestStatus::Failed, symbol),
                _ => (TestStatus::Skipped, symbol),
            });
        if let Some((status, symbol)) = symbol_status {
            let Some(position) = trimmed.find(symbol) else {
                continue;
            };
            let after = trimmed[position + symbol.len_utf8()..].trim();
            let (label, duration) = split_trailing_duration(after);
            if label.is_empty() {
                continue;
            }
            let chain: Vec<&str> = describes.iter().map(|(_, name)| name.as_str()).collect();
            let full = if chain.is_empty() {
                label.clone()
            } else {
                format!("{} > {label}", chain.join(" > "))
            };
            let suite = if chain.is_empty() {
                relative_file_label(root, &current_file)
            } else {
                chain.join(" > ")
            };
            let mut result = base_result(framework, root, &current_file, &suite, &label, &full, status);
            result.duration_ms = duration;
            results.push(result);
            continue;
        }
        if trimmed.starts_with("at ") || trimmed.starts_with('❯') || trimmed.starts_with("//") {
            continue;
        }
        if trimmed.starts_with("Test Files")
            || trimmed.starts_with("Test Suites:")
            || trimmed.starts_with("Tests:")
            || trimmed.starts_with("Snapshots:")
            || trimmed.starts_with("Time:")
            || trimmed.starts_with("Ran all")
            || trimmed.starts_with("Duration")
            || trimmed.starts_with("Start at")
            || trimmed.starts_with("console.")
            || trimmed.starts_with("Error:")
            || trimmed.starts_with("TypeError:")
            || trimmed.starts_with("AssertionError:")
            || trimmed.starts_with("expect(")
            || trimmed.starts_with("Expected")
            || trimmed.starts_with("Received")
            || trimmed.starts_with("Number of calls")
        {
            continue;
        }
        if let Some(block_title) = trimmed.strip_suffix(") {") {
            let _ = block_title;
        }
        if trimmed.ends_with('{') || trimmed.ends_with("=> {") || (!trimmed.contains('(') && !trimmed.contains(')')) {
            describes.push((indent, trimmed.to_string()));
        }
    }
    if let Some((title, block)) = active_block.take() {
        failure_blocks.push((title, block));
    }
    for (title, block) in failure_blocks {
        let detail = javascript_failure_detail(&block);
        let short = title
            .split(" › ")
            .last()
            .unwrap_or(&title)
            .split(" > ")
            .last()
            .unwrap_or(&title)
            .trim()
            .to_string();
        if let Some(result) = results.iter_mut().find(|result| {
            result.short_name == short || title.ends_with(&format!("› {}", result.short_name))
        }) {
            result.status = TestStatus::Failed;
            if result.message.is_none() {
                result.message = detail.message.clone();
            }
            result.failure = Some(detail);
            result.stack_frames = parse_stack_frames(&block, root);
            result.output = Some(block);
        }
    }
    if let Some((file, suite, short)) = pending_header_failure {
        if !results.iter().any(|result| result.status.is_problem() && result.short_name == short) {
            let mut detail = FailureDetail::default();
            let mut frames = Vec::new();
            for line in &lines {
                let trimmed = line.trim();
                let decoded = trimmed
                    .strip_prefix("AssertionError: ")
                    .or_else(|| trimmed.strip_prefix("Error: "))
                    .or_else(|| trimmed.strip_prefix("TypeError: "));
                if let Some(decoded) = decoded {
                    if looks_like_js_expectation(decoded) {
                        let (actual, expected) = parse_js_expectation(decoded);
                        detail = FailureDetail::from_parts(Some(decoded.to_string()), expected, actual);
                    } else if detail.message.is_none() {
                        detail = FailureDetail::from_parts(Some(decoded.to_string()), None, None);
                    }
                }
                if let Some(frame) = parse_stack_line(trimmed, root) {
                    frames.push(frame);
                }
            }
            detail.diff = FailureDetail::from_parts(detail.message.clone(), detail.expected.clone(), detail.actual.clone()).diff;
            let full = if suite.is_empty() { short.clone() } else { format!("{suite} > {short}") };
            let mut result = base_result(framework, root, &file, &suite, &short, &full, TestStatus::Failed);
            result.message = detail.message.clone();
            result.failure = Some(detail);
            result.stack_frames = frames;
            results.push(result);
        }
    }
    results
}

fn continues_without_clearing(_value: bool) {}

fn relative_file_label(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

fn javascript_failure_detail(block: &str) -> FailureDetail {
    let mut expected = None;
    let mut actual = None;
    let mut message = None;
    for line in block.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Expected:") {
            expected = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("Expected value to equal:") {
            expected = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("Received:") {
            actual = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("Received value:") {
            actual = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("AssertionError:") {
            let rest = rest.trim();
            if looks_like_js_expectation(rest) {
                let (parsed_actual, parsed_expected) = parse_js_expectation(rest);
                actual = parsed_actual;
                expected = parsed_expected;
            }
            message = Some(rest.to_string());
        } else if message.is_none() && !trimmed.is_empty() && !trimmed.starts_with("at ") && !trimmed.starts_with('❯') && !trimmed.starts_with('>') && !trimmed.starts_with('|') {
            if trimmed.starts_with("expect(")
                || trimmed.starts_with("Error:")
                || trimmed.starts_with("TypeError:")
                || trimmed.starts_with("expect")
            {
                message = Some(trimmed.to_string());
            } else if trimmed.contains("toEqual") || trimmed.contains("toBe") {
                message = Some(trimmed.to_string());
            }
        }
    }
    FailureDetail::from_parts(message, expected, actual)
}

fn looks_like_js_expectation(text: &str) -> bool {
    text.contains("expected") && (text.contains(" to be ") || text.contains(" to equal ") || text.contains(" to deeply equal ") || text.contains(" to strictly equal "))
}

fn parse_js_expectation(text: &str) -> (Option<String>, Option<String>) {
    let rest = text
        .strip_prefix("expected ")
        .unwrap_or(text)
        .split(" // ")
        .next()
        .unwrap_or(text);
    for split in [" to be ", " to equal ", " to deeply equal ", " to strictly equal ", " to equal "] {
        if let Some((left, right)) = rest.split_once(split) {
            return (
                Some(left.trim().to_string()),
                Some(right.trim().to_string()),
            );
        }
    }
    (None, None)
}

// Go

fn parse_go(output: &str, root: &Path) -> Vec<TestResult> {
    let mut results = Vec::new();
    let mut diagnostics: Vec<(String, String)> = Vec::new();
    let mut current_test = String::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("--- ") {
            let mut parts = rest.splitn(2, ':');
            let status_token = parts.next().unwrap_or("");
            let rest = parts.next().unwrap_or("").trim();
            let status = match status_token {
                "PASS" => Some(TestStatus::Passed),
                "FAIL" => Some(TestStatus::Failed),
                "SKIP" => Some(TestStatus::Skipped),
                _ => None,
            };
            let Some(status) = status else {
                continue;
            };
            let (name, duration) = split_trailing_duration(rest);
            if name.is_empty() {
                continue;
            }
            let short = name.rsplit('/').next().unwrap_or(&name).to_string();
            let suite = if name.contains('/') {
                name.split('/').next().unwrap_or("").to_string()
            } else {
                String::new()
            };
            let mut result = base_result(TestFramework::GoTest, root, Path::new(""), &suite, &short, &name, status);
            result.duration_ms = duration;
            if status == TestStatus::Failed {
                let related: Vec<&(String, String)> = diagnostics.iter().filter(|(owner, _)| *owner == name).collect();
                if !related.is_empty() {
                    let text = related.iter().map(|(_, line)| line.clone()).collect::<Vec<_>>().join("\n");
                    let detail = go_failure_detail(&text);
                    result.message = detail.message.clone();
                    result.failure = Some(detail);
                    result.stack_frames = parse_stack_frames(&text, root);
                    result.output = Some(text);
                }
            }
            results.push(result);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("=== RUN") {
            current_test = rest.trim().split_whitespace().next().unwrap_or("").to_string();
            continue;
        }
        if trimmed.starts_with("=== ") {
            continue;
        }
        if trimmed.contains("_test.go:") {
            let candidate = trimmed.split_whitespace().next().unwrap_or("");
            if candidate.contains("_test.go:") {
                diagnostics.push((current_test.clone(), trimmed.to_string()));
            }
        }
    }
    for result in &mut results {
        if result.status == TestStatus::Failed && result.failure.is_none() {
            if let Some((_, line)) = diagnostics.iter().find(|(_, line)| line.contains(result.short_name.as_str())) {
                let detail = go_failure_detail(line);
                result.message = detail.message.clone();
                result.failure = Some(detail);
            }
        }
    }
    results
}

fn go_failure_detail(text: &str) -> FailureDetail {
    let mut message_lines = Vec::new();
    let mut expected = None;
    let mut actual = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("at ") {
            continue;
        }
        let content = if let Some(position) = trimmed.find("_test.go:") {
            let after = &trimmed[position + "_test.go:".len()..];
            after
                .split_once(": ")
                .map(|(_, message)| message)
                .unwrap_or(after)
                .to_string()
        } else {
            trimmed.to_string()
        };
        message_lines.push(content.clone());
        if let Some((left, right)) = content.split_once("), want ") {
            let left = left.trim_start_matches("got ").trim_start_matches('(').trim();
            actual = Some(left.trim_end_matches(',').trim().to_string());
            expected = Some(right.trim_end_matches(')').trim().to_string());
        } else if let Some((left, right)) = content.split_once(", want ") {
            actual = Some(left.trim_start_matches("got ").trim().to_string());
            expected = Some(right.trim().to_string());
        } else if let Some((left, right)) = content.split_once("; want ") {
            actual = Some(left.trim_start_matches("got ").trim().to_string());
            expected = Some(right.trim().to_string());
        } else if let Some((left, right)) = content.split_once(", got ") {
            expected = Some(left.trim_start_matches("want ").trim().to_string());
            actual = Some(right.trim().to_string());
        }
    }
    let message = if message_lines.is_empty() {
        None
    } else {
        Some(message_lines.join("\n"))
    };
    FailureDetail::from_parts(message, expected, actual)
}

// dotnet test

fn parse_dotnet(output: &str, root: &Path) -> Vec<TestResult> {
    let mut results: Vec<TestResult> = Vec::new();
    let lines: Vec<&str> = output.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();
        let (status, rest) = if let Some(rest) = trimmed.strip_prefix("Passed ") {
            (Some(TestStatus::Passed), rest)
        } else if let Some(rest) = trimmed.strip_prefix("Failed ") {
            (Some(TestStatus::Failed), rest)
        } else if let Some(rest) = trimmed.strip_prefix("Skipped ") {
            (Some(TestStatus::Skipped), rest)
        } else {
            (None, "")
        };
        let Some(status) = status else {
            index += 1;
            continue;
        };
        let (name_part, duration) = split_trailing_duration(rest.trim());
        let name = name_part.split_whitespace().next().unwrap_or("").to_string();
        if name.is_empty() || name == "!" && rest.trim().is_empty() {
            index += 1;
            continue;
        }
        let parts: Vec<&str> = name.split('.').collect();
        let short = parts.last().copied().unwrap_or(&name).to_string();
        let suite = if parts.len() > 1 {
            parts[..parts.len() - 1].join(".")
        } else {
            String::new()
        };
        let mut result = base_result(TestFramework::DotNetTest, root, Path::new(""), &suite, &short, &name, status);
        result.duration_ms = duration;
        if status == TestStatus::Skipped {
            result.message = Some(rest.trim().to_string());
        }
        if status == TestStatus::Failed && !rest.trim().contains('[') {
            // handled below
        }
        if status == TestStatus::Failed {
            let mut block = String::new();
            let mut cursor = index + 1;
            while cursor < lines.len() {
                let candidate = lines[cursor].trim();
                if candidate.starts_with("Passed ")
                    || candidate.starts_with("Failed ")
                    || candidate.starts_with("Skipped ")
                    || candidate.starts_with("Results File:")
                {
                    break;
                }
                block.push_str(lines[cursor]);
                block.push('\n');
                cursor += 1;
            }
            let detail = dotnet_failure_detail(&block);
            if detail.message.is_some() || detail.expected.is_some() || detail.actual.is_some() || block.contains("Error Message") {
                result.message = detail.message.clone();
                result.failure = Some(detail);
                result.stack_frames = dotnet_stack_frames(&block, root);
                result.output = Some(block);
                index = cursor;
                results.push(result);
                continue;
            }
        }
        results.push(result);
        index += 1;
    }
    results
}

fn dotnet_failure_detail(block: &str) -> FailureDetail {
    let mut message_lines = Vec::new();
    let mut expected = None;
    let mut actual = None;
    let mut capture_message = false;
    for line in block.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Error Message:") {
            capture_message = true;
            continue;
        }
        if trimmed.starts_with("Stack Trace:") {
            capture_message = false;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Expected:") {
            expected = Some(rest.trim().to_string());
            capture_message = false;
        } else if let Some(rest) = trimmed.strip_prefix("Actual:") {
            actual = Some(rest.trim().to_string());
            capture_message = false;
        } else if capture_message && !trimmed.is_empty() {
            message_lines.push(trimmed.to_string());
        }
    }
    let message = if message_lines.is_empty() {
        None
    } else {
        Some(message_lines.join("\n"))
    };
    FailureDetail::from_parts(message, expected, actual)
}

fn dotnet_stack_frames(block: &str, root: &Path) -> Vec<StackFrame> {
    let mut frames = Vec::new();
    for line in block.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("at ") else {
            continue;
        };
        let (function, located) = match rest.split_once(" in ") {
            Some((function, location)) => (Some(function.trim().to_string()), Some(location.trim())),
            None => (Some(rest.trim().to_string()), None),
        };
        let mut frame = StackFrame {
            file: None,
            line: None,
            column: None,
            function,
        };
        if let Some(location) = located {
            if let Some((path, line_part)) = location.rsplit_once(":line ") {
                let line_number: String = line_part.chars().take_while(|ch| ch.is_ascii_digit()).collect();
                frame.line = line_number.parse().ok();
                frame.file = Some(resolve_path(root, path));
            }
        }
        if !frames.iter().any(|existing: &StackFrame| existing.function == frame.function && existing.line == frame.line) {
            frames.push(frame);
        }
        if frames.len() >= 32 {
            break;
        }
    }
    frames
}

// Generic / TAP

fn parse_generic(output: &str, root: &Path) -> Vec<TestResult> {
    let mut results = Vec::new();
    let mut test_number = 0usize;
    for line in output.lines() {
        let trimmed = strip_ansi(line).trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        let (status, name) = if let Some(rest) = trimmed.strip_prefix("not ok ") {
            test_number += 1;
            (TestStatus::Failed, tap_name(rest))
        } else if let Some(rest) = trimmed.strip_prefix("ok ") {
            test_number += 1;
            (TestStatus::Passed, tap_name(rest))
        } else if let Some(rest) = trimmed.strip_prefix("PASS:") {
            (TestStatus::Passed, rest.trim().to_string())
        } else if let Some(rest) = trimmed.strip_prefix("FAIL:") {
            (TestStatus::Failed, rest.trim().to_string())
        } else if let Some(rest) = trimmed.strip_prefix("SKIP:") {
            (TestStatus::Skipped, rest.trim().to_string())
        } else if trimmed.strip_prefix("PASS ").or_else(|| trimmed.strip_prefix("FAIL ")).or_else(|| trimmed.strip_prefix("SKIP ")).is_some() {
            let (candidate_status, rest) = if trimmed.starts_with("PASS ") {
                (TestStatus::Passed, trimmed.trim_start_matches("PASS "))
            } else if trimmed.starts_with("FAIL ") {
                (TestStatus::Failed, trimmed.trim_start_matches("FAIL "))
            } else {
                (TestStatus::Skipped, trimmed.trim_start_matches("SKIP "))
            };
            if rest.trim().is_empty() || rest.starts_with("(") {
                continue;
            }
            (candidate_status, rest.trim().to_string())
        } else {
            continue;
        };
        let (mut name, directive) = match name.split_once(" # ") {
            Some((name, directive)) => (name.trim().to_string(), Some(directive.trim().to_string())),
            None => (name.trim().to_string(), None),
        };
        let mut status = status;
        if let Some(directive) = directive.as_deref() {
            if directive.to_lowercase().starts_with("skip") {
                status = TestStatus::Skipped;
            }
        }
        if name.is_empty() {
            name = format!("test {}", test_number);
        }
        let short = name.rsplit("::").next().unwrap_or(&name).to_string();
        let suite = name.rsplit_once("::").map(|(suite, _)| suite.to_string()).unwrap_or_default();
        let mut result = base_result(TestFramework::Command, root, Path::new(""), &suite, &short, &name, status);
        result.message = directive;
        results.push(result);
    }
    results
}

fn tap_name(rest: &str) -> String {
    let rest = rest.trim();
    if let Some((number, tail)) = rest.split_once(' ') {
        if number.chars().all(|ch| ch.is_ascii_digit()) {
            return tail.trim_start_matches("- ").trim().to_string();
        }
    }
    rest.trim_start_matches("- ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statuses(results: &[TestResult]) -> Vec<(String, TestStatus)> {
        results.iter().map(|result| (result.short_name.clone(), result.status)).collect()
    }

    #[test]
    fn cargo_output_parses_results_and_assertion_failures_with_frames() {
        let output = "running 3 tests\ntest tests::adds ... ok\ntest tests::breaks ... FAILED\ntest tests::ignored ... ignored\n\nfailures:\n\n---- tests::breaks stdout ----\nthread 'tests::breaks' panicked at src/lib.rs:12:5:\nassertion `left == right` failed\n  left: 2\n right: 3\nnote: run with `RUST_BACKTRACE=1`\ntest result: FAILED. 1 passed; 1 failed; 1 ignored\n";
        let root = Path::new(r"C:\proj");
        let results = parse_output(TestFramework::Cargo, output, root);
        assert_eq!(statuses(&results), vec![
            ("adds".into(), TestStatus::Passed),
            ("breaks".into(), TestStatus::Failed),
            ("ignored".into(), TestStatus::Skipped),
        ]);
        let failure = results[1].failure.as_ref().unwrap();
        assert_eq!(failure.actual.as_deref(), Some("2"));
        assert_eq!(failure.expected.as_deref(), Some("3"));
        assert!(failure.diff.iter().any(|line| matches!(line, super::super::model::DiffLine::Delete(text) if text == "3")));
        assert_eq!(results[1].stack_frames[0].file.as_ref().unwrap(), &root.join("src/lib.rs"));
        assert_eq!(results[1].stack_frames[0].line, Some(12));
        assert_eq!(results[1].stack_frames[0].column, Some(5));
    }

    #[test]
    fn pytest_output_parses_nodes_failures_expected_actual_and_traceback() {
        let output = "tests/test_math.py::test_adds PASSED [ 33%]\ntests/test_math.py::TestCalc::test_breaks FAILED [ 66%]\ntests/test_math.py::test_skip SKIPPED [100%]\n\n=================================== FAILURES ===================================\n_________________________________ TestCalc.test_breaks __________________________________\n\ntests/test_math.py:12: in test_breaks\n    assert calc.add(1, 1) == 3\nE   assert 2 == 3\ntests/test_math.py:9: in add\n    return a + b\nE   AssertionError: assert 2 == 3\n";
        let root = Path::new(r"C:\proj");
        let results = parse_output(TestFramework::Pytest, output, root);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].status, TestStatus::Passed);
        assert_eq!(results[1].short_name, "test_breaks");
        assert_eq!(results[1].suite, "TestCalc");
        assert_eq!(results[1].status, TestStatus::Failed);
        assert_eq!(results[2].status, TestStatus::Skipped);
        let failure = results[1].failure.as_ref().unwrap();
        assert_eq!(failure.actual.as_deref(), Some("2"));
        assert_eq!(failure.expected.as_deref(), Some("3"));
        assert!(results[1].stack_frames.iter().any(|frame| frame.file.as_ref().unwrap() == &root.join("tests/test_math.py") && frame.line == Some(12) && frame.function.as_deref() == Some("test_breaks")));
    }

    #[test]
    fn unittest_and_jest_and_go_and_dotnet_fixtures_parse() {
        let root = Path::new(r"C:\proj");
        let unittest = "test_ok (tests.test_calc.CalcTests.test_ok) ... ok\ntest_fail (tests.test_calc.CalcTests.test_fail) ... FAIL\n\n======================================================================\nFAIL: test_fail (tests.test_calc.CalcTests.test_fail)\n----------------------------------------------------------------------\nTraceback (most recent call last):\n  File \"C:\\proj\\tests\\test_calc.py\", line 18, in test_fail\n    self.assertEqual(add(1, 1), 3)\nAssertionError: 2 != 3\n";
        let results = parse_output(TestFramework::Unittest, unittest, root);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].status, TestStatus::Passed);
        assert_eq!(results[0].file, root.join("tests/test_calc.py"));
        assert_eq!(results[0].suite, "CalcTests");
        assert_eq!(results[1].status, TestStatus::Failed);
        assert_eq!(results[1].failure.as_ref().unwrap().actual.as_deref(), Some("2"));
        assert_eq!(results[1].failure.as_ref().unwrap().expected.as_deref(), Some("3"));

        let jest = "PASS src/math.test.ts\n  math\n    ✓ adds numbers (5 ms)\n    ✕ subtracts (2 ms)\n\n  ● math › subtracts\n\n    Expected: 3\n    Received: 4\n\n      at Object.<anonymous> (src/math.test.ts:12:15)\n";
        for framework in [TestFramework::Jest, TestFramework::Vitest] {
            let results = parse_output(framework, jest, root);
            assert_eq!(results.len(), 2, "{framework:?}");
            assert_eq!(results[0].status, TestStatus::Passed);
            assert_eq!(results[0].duration_ms, Some(5));
            assert_eq!(results[0].suite, "math");
            assert_eq!(results[1].status, TestStatus::Failed);
            assert_eq!(results[1].failure.as_ref().unwrap().expected.as_deref(), Some("3"));
            assert_eq!(results[1].failure.as_ref().unwrap().actual.as_deref(), Some("4"));
            assert!(results[1].stack_frames.iter().any(|frame| frame.file.as_ref().unwrap() == &root.join("src/math.test.ts") && frame.line == Some(12)));
        }

        let go = "=== RUN   TestAdd\n    add_test.go:10: got 2, want 3\n--- FAIL: TestAdd (0.01s)\n=== RUN   TestSub\n--- PASS: TestSub (0.00s)\n";
        let results = parse_output(TestFramework::GoTest, go, root);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].short_name, "TestAdd");
        assert_eq!(results[0].status, TestStatus::Failed);
        assert_eq!(results[0].duration_ms, Some(10));
        assert_eq!(results[0].failure.as_ref().unwrap().actual.as_deref(), Some("2"));
        assert_eq!(results[0].failure.as_ref().unwrap().expected.as_deref(), Some("3"));
        assert_eq!(results[1].status, TestStatus::Passed);

        let dotnet = "  Passed Calc.Tests.Adds [5 ms]\n  Failed Calc.Tests.Breaks [2 ms]\n  Error Message:\n   Assert.Equal() Failure: Values differ\nExpected: 3\nActual:   4\n  Stack Trace:\n     at Calc.Tests.Breaks() in C:\\proj\\Tests\\CalcTests.cs:line 22\n  Skipped Calc.Tests.Pending\n";
        let results = parse_output(TestFramework::DotNetTest, dotnet, root);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].status, TestStatus::Passed);
        assert_eq!(results[0].duration_ms, Some(5));
        assert_eq!(results[1].status, TestStatus::Failed);
        assert_eq!(results[1].failure.as_ref().unwrap().expected.as_deref(), Some("3"));
        assert_eq!(results[1].failure.as_ref().unwrap().actual.as_deref(), Some("4"));
        assert_eq!(results[1].stack_frames[0].line, Some(22));
        assert_eq!(results[2].status, TestStatus::Skipped);
    }

    #[test]
    fn generic_tap_output_parses_ok_not_ok_and_directives() {
        let root = Path::new(r"C:\proj");
        let results = parse_output(TestFramework::Command, "TAP version 13\nok 1 - build\nnot ok 2 - lint # TODO later\nok 3 - docs # SKIP slow\n", root);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].short_name, "build");
        assert_eq!(results[0].status, TestStatus::Passed);
        assert_eq!(results[1].status, TestStatus::Failed);
        assert_eq!(results[2].status, TestStatus::Skipped);
        let direct = parse_output(TestFramework::Command, "PASS: unit\nFAIL: e2e\n", root);
        assert_eq!(direct.len(), 2);
        assert_eq!(direct[0].short_name, "unit");
        assert_eq!(direct[1].short_name, "e2e");
    }
}
