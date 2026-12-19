use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use super::model::{TestCase, TestFramework, TestSuiteConfig, relative_path};

const MAX_FILES: usize = 20_000;

const SKIPPED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    "dist",
    "build",
    "bin",
    "obj",
    "out",
    ".venv",
    "venv",
    "env",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".next",
    ".nuxt",
    "coverage",
    "TestResults",
    ".nova",
    ".idea",
    ".vs",
];

pub fn discover_tests(root: &Path, extra_suites: &[TestSuiteConfig]) -> Vec<TestCase> {
    let mut files = Vec::new();
    collect_files(root, &mut files);
    let mut tests = Vec::new();
    let mut package_json: Option<String> = None;
    let mut has_pytest_config = false;
    for file in &files {
        let name = file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        if name == "package.json" {
            if let Ok(text) = fs::read_to_string(file) {
                package_json = Some(text);
            }
        }
        if name == "pytest.ini" || name == "conftest.py" {
            has_pytest_config = true;
        } else if (name == "pyproject.toml" || name == "setup.cfg" || name == "tox.ini")
            && fs::read_to_string(file)
                .map(|text| text.to_lowercase().contains("pytest"))
                .unwrap_or(false)
        {
            has_pytest_config = true;
        }
    }
    let js_framework = match package_json.as_deref() {
        Some(text) if text.contains("\"vitest\"") => TestFramework::Vitest,
        Some(text) if text.contains("\"jest\"") => TestFramework::Jest,
        _ => TestFramework::Jest,
    };
    let python_files: Vec<&PathBuf> = files
        .iter()
        .filter(|file| {
            file.file_name()
                .map(|name| name.to_string_lossy().to_string())
                .is_some_and(|name| is_python_test_file(&name))
        })
        .collect();
    let python_framework = if has_pytest_config {
        TestFramework::Pytest
    } else if !python_files.is_empty() {
        let pyproject = root.join("pyproject.toml");
        let uses_pytest = fs::read_to_string(&pyproject)
            .map(|text| text.to_lowercase().contains("pytest"))
            .unwrap_or(false)
            || root.join("pytest.ini").exists()
            || root.join("conftest.py").exists();
        if uses_pytest {
            TestFramework::Pytest
        } else {
            TestFramework::Unittest
        }
    } else {
        TestFramework::Pytest
    };

    for file in &files {
        let name = file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        let extension = file
            .extension()
            .map(|extension| extension.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        if extension == "rs" {
            tests.extend(discover_cargo(root, file, &text));
        } else if extension == "py" && is_python_test_file(&name) {
            tests.extend(discover_python(root, file, &text, python_framework));
        } else if matches!(extension.as_str(), "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts")
            && is_javascript_test_file(&name, file)
        {
            tests.extend(discover_javascript(root, file, &text, js_framework));
        } else if extension == "go" && name.ends_with("_test.go") {
            tests.extend(discover_go(root, file, &text));
        } else if extension == "cs" {
            tests.extend(discover_dotnet(root, file, &text));
        }
    }
    tests.extend(extra_suite_cases(root, extra_suites));

    let mut seen_ids = BTreeSet::new();
    tests.retain(|test| seen_ids.insert(test.id.clone()));
    tests.sort_by(|left, right| {
        left.framework
            .cmp(&right.framework)
            .then_with(|| left.relative_file.to_lowercase().cmp(&right.relative_file.to_lowercase()))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.suite.cmp(&right.suite))
            .then_with(|| left.short_name.cmp(&right.short_name))
    });
    tests
}

fn collect_files(root: &Path, files: &mut Vec<PathBuf>) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((directory, depth)) = stack.pop() {
        if depth > 28 || files.len() >= MAX_FILES {
            continue;
        }
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        children.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()));
        let mut directories = Vec::new();
        for path in children {
            if files.len() >= MAX_FILES {
                break;
            }
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {
                    if name.starts_with('.') || SKIPPED_DIRS.iter().any(|skip| skip.eq_ignore_ascii_case(&name)) {
                        continue;
                    }
                    directories.push((path, depth + 1));
                }
                Ok(metadata) if metadata.is_file() => files.push(path),
                _ => {}
            }
        }
        for child in directories.into_iter().rev() {
            stack.push(child);
        }
    }
    files.sort_by_key(|path| relative_path(root, path).to_lowercase());
}

fn is_python_test_file(name: &str) -> bool {
    name.ends_with(".py") && (name.starts_with("test_") || name.ends_with("_test.py"))
}

fn is_javascript_test_file(name: &str, path: &Path) -> bool {
    let lower = name.to_lowercase();
    let is_test_name = lower.contains(".test.") || lower.contains(".spec.") || lower.contains("_test.") || lower.contains("_spec.");
    let in_test_dir = path
        .parent()
        .and_then(|parent| parent.file_name())
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case("__tests__") || name.to_string_lossy().eq_ignore_ascii_case("tests"))
        .unwrap_or(false);
    is_test_name || (in_test_dir && lower.ends_with(".js"))
}

fn relative_suite(root: &Path, file: &Path) -> String {
    let relative = relative_path(root, file);
    Path::new(&relative)
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .filter(|parent| !parent.is_empty() && parent != ".")
        .unwrap_or_default()
}

fn discover_cargo(root: &Path, file: &Path, text: &str) -> Vec<TestCase> {
    let mut tests = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let suite = relative_suite(root, file);
    let mut index = 0;
    while index < lines.len() {
        let trimmed = lines[index].trim();
        if is_rust_test_attribute(trimmed) {
            let mut cursor = index + 1;
            let mut line_number = None;
            while cursor < lines.len() {
                let candidate = lines[cursor].trim();
                if candidate.starts_with("#[") || candidate.starts_with("//") || candidate.is_empty() {
                    cursor += 1;
                    continue;
                }
                if let Some(name) = rust_fn_name(candidate) {
                    line_number = Some(cursor + 1);
                    let short = name.to_string();
                    let name = if suite.is_empty() {
                        short.clone()
                    } else {
                        format!("{suite}::{short}")
                    };
                    tests.push(TestCase::new(
                        TestFramework::Cargo,
                        name,
                        short,
                        suite.clone(),
                        file.to_path_buf(),
                        root,
                        line_number.unwrap_or(index + 1),
                    ));
                }
                break;
            }
            if line_number.is_some() {
                index = cursor + 1;
                continue;
            }
        }
        index += 1;
    }
    tests
}

fn is_rust_test_attribute(trimmed: &str) -> bool {
    if !trimmed.starts_with("#[") {
        return false;
    }
    let inner = trimmed.trim_start_matches("#[").split(']').next().unwrap_or("").trim();
    let head = inner.split('(').next().unwrap_or("").trim();
    matches!(head, "test" | "tokio::test" | "async_std::test" | "rstest" | "wasm_bindgen_test")
        || head.ends_with("::test")
        || head.starts_with("test_case")
}

fn rust_fn_name(line: &str) -> Option<&str> {
    let position = line.find("fn ")?;
    let before = line[..position].trim();
    if !(before.is_empty()
        || before == "pub"
        || before == "async"
        || before == "pub async"
        || before == "unsafe"
        || before == "pub unsafe"
        || before == "async unsafe"
        || before == "pub async unsafe")
    {
        return None;
    }
    let rest = &line[position + 3..];
    let name: String = rest
        .chars()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
        .collect();
    if name.is_empty() {
        None
    } else {
        // Return a slice of the original line for zero-copy callers.
        Some(&rest[..name.len()])
    }
}

fn discover_python(root: &Path, file: &Path, text: &str, framework: TestFramework) -> Vec<TestCase> {
    let mut tests = Vec::new();
    let mut classes: Vec<(usize, String)> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.chars().take_while(|ch| *ch == ' ' || *ch == '\t').count();
        while classes.last().is_some_and(|(class_indent, _)| *class_indent >= indent) {
            classes.pop();
        }
        if let Some(rest) = trimmed.strip_prefix("class ") {
            let name: String = rest.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect();
            if name.starts_with("Test") {
                classes.push((indent, name));
            }
            continue;
        }
        let fn_part = trimmed
            .strip_prefix("async def ")
            .or_else(|| trimmed.strip_prefix("def "));
        let Some(rest) = fn_part else {
            continue;
        };
        let method: String = rest.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect();
        if !method.starts_with("test") {
            continue;
        }
        let short = match classes.last() {
            Some((_, class)) => format!("{class}::{method}"),
            None => method.clone(),
        };
        let suite = match classes.last() {
            Some((_, class)) => format!("{class}"),
            None => relative_suite(root, file),
        };
        tests.push(TestCase::new(
            framework,
            short.clone(),
            short,
            suite,
            file.to_path_buf(),
            root,
            index + 1,
        ));
    }
    tests
}

fn discover_javascript(root: &Path, file: &Path, text: &str, framework: TestFramework) -> Vec<TestCase> {
    let mut tests = Vec::new();
    let mut depth: usize = 0;
    let mut describes: Vec<(usize, String)> = Vec::new();
    let suite_dir = relative_suite(root, file);
    for (index, line) in text.lines().enumerate() {
        let start_depth = depth;
        while describes.last().is_some_and(|(entry_depth, _)| *entry_depth > start_depth) {
            describes.pop();
        }
        let opens = line.chars().filter(|ch| *ch == '{').count();
        let closes = line.chars().filter(|ch| *ch == '}').count();
        let end_depth = start_depth + opens - closes.min(start_depth + opens);
        let trimmed = line.trim();
        if let Some((_, name)) = parse_javascript_describe(trimmed) {
            describes.push((end_depth.max(start_depth + 1), name));
        } else if let Some(name) = parse_javascript_test(trimmed) {
            let chain: Vec<&str> = describes.iter().map(|(_, name)| name.as_str()).collect();
            let suite = if chain.is_empty() {
                if suite_dir.is_empty() { file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default() } else { suite_dir.clone() }
            } else {
                chain.join(" > ")
            };
            let full_name = if chain.is_empty() {
                name.clone()
            } else {
                format!("{} > {name}", chain.join(" > "))
            };
            tests.push(TestCase::new(
                framework,
                full_name,
                name,
                suite,
                file.to_path_buf(),
                root,
                index + 1,
            ));
        }
        depth = end_depth;
    }
    tests
}

fn string_literal_after(line: &str, marker: &str) -> Option<(String, usize)> {
    let position = line.find(marker)?;
    let after = &line[position + marker.len()..];
    let quote_offset = after.find(['"', '\'', '`'])?;
    let quote = after.as_bytes()[quote_offset] as char;
    let rest = &after[quote_offset + 1..];
    let mut value = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else if ch == quote {
            return Some((value, position));
        } else {
            value.push(ch);
        }
    }
    None
}

fn parse_javascript_describe(line: &str) -> Option<(&'static str, String)> {
    if line.starts_with("//") || line.starts_with('*') {
        return None;
    }
    for marker in ["describe(", "describe.only(", "describe.skip(", "describe.concurrent("] {
        if let Some((name, _)) = string_literal_after(line, marker) {
            if marker == "describe(" && !valid_js_prefix(line, marker) {
                continue;
            }
            return Some(("describe", name));
        }
    }
    None
}

fn parse_javascript_test(line: &str) -> Option<String> {
    if line.starts_with("//") || line.starts_with('*') {
        return None;
    }
    for marker in [
        "it(",
        "test(",
        "it.only(",
        "it.skip(",
        "it.todo(",
        "test.only(",
        "test.skip(",
        "test.concurrent(",
    ] {
        if let Some((name, _)) = string_literal_after(line, marker) {
            if marker.starts_with("it(") && !valid_js_prefix(line, marker) {
                continue;
            }
            if marker.starts_with("test(") && !valid_js_prefix(line, marker) {
                continue;
            }
            return Some(name);
        }
    }
    None
}

fn valid_js_prefix(line: &str, marker: &str) -> bool {
    let Some(position) = line.find(marker) else {
        return false;
    };
    if position == 0 {
        return true;
    }
    let before = line[..position].trim_end();
    before.is_empty() || before.ends_with(['.', ';', '}', ')']) || before.ends_with("await") || before.ends_with("return")
}

fn discover_go(root: &Path, file: &Path, text: &str) -> Vec<TestCase> {
    let mut tests = Vec::new();
    let package = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("package ").map(|rest| rest.trim().to_string()))
        .unwrap_or_else(|| "main".into());
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("func Test") else {
            continue;
        };
        let Some(paren) = rest.find('(') else {
            continue;
        };
        let suffix = &rest[..paren];
        if suffix.chars().next().is_some_and(|ch| ch.is_lowercase()) {
            continue;
        }
        let name = format!("Test{suffix}");
        let suite = format!("{package} ({})", relative_suite(root, file));
        tests.push(TestCase::new(
            TestFramework::GoTest,
            name.clone(),
            name,
            suite,
            file.to_path_buf(),
            root,
            index + 1,
        ));
    }
    tests
}

fn discover_dotnet(root: &Path, file: &Path, text: &str) -> Vec<TestCase> {
    let mut tests = Vec::new();
    let mut pending_attribute = false;
    let mut class_name = String::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(position) = trimmed.find("class ") {
            let after = &trimmed[position + 6..];
            let name: String = after.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect();
            if !name.is_empty() {
                class_name = name;
            }
        }
        if trimmed.starts_with("[Fact") || trimmed.starts_with("[Theory") || trimmed.starts_with("[Test") || trimmed.starts_with("[TestMethod") {
            pending_attribute = true;
            continue;
        }
        if trimmed.starts_with('[') {
            continue;
        }
        if pending_attribute {
            if trimmed.starts_with("//") || trimmed.is_empty() {
                continue;
            }
            if trimmed.contains('(') && !trimmed.contains(" class ") && !trimmed.starts_with("return") {
                if let Some(method) = dotnet_method_name(trimmed) {
                    let suite = if class_name.is_empty() {
                        relative_suite(root, file)
                    } else {
                        class_name.clone()
                    };
                    let full = if class_name.is_empty() {
                        method.clone()
                    } else {
                        format!("{class_name}.{method}")
                    };
                    tests.push(TestCase::new(
                        TestFramework::DotNetTest,
                        full,
                        method,
                        suite,
                        file.to_path_buf(),
                        root,
                        index + 1,
                    ));
                }
            }
            pending_attribute = false;
        }
    }
    tests
}

fn dotnet_method_name(line: &str) -> Option<String> {
    let before_paren = line.split('(').next()?.trim();
    let name: String = before_paren
        .chars()
        .rev()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if name.is_empty() || name == "if" || name == "for" || name == "while" || name == "new" {
        None
    } else {
        Some(name)
    }
}

fn extra_suite_cases(root: &Path, suites: &[TestSuiteConfig]) -> Vec<TestCase> {
    let mut tests = Vec::new();
    for suite in suites {
        let name = suite.name.trim();
        if name.is_empty() {
            continue;
        }
        let framework = suite.framework.as_deref().map(TestFramework::parse).unwrap_or(TestFramework::Command);
        let cwd = suite
            .cwd
            .as_deref()
            .filter(|cwd| !cwd.trim().is_empty())
            .map(|cwd| {
                let expanded = cwd
                    .replace("${workspaceFolder}", &root.to_string_lossy())
                    .replace("${workspaceRoot}", &root.to_string_lossy());
                let path = PathBuf::from(expanded);
                if path.is_absolute() { path } else { root.join(path) }
            })
            .unwrap_or_else(|| root.to_path_buf());
        let suite_label = format!("Custom: {name}");
        if suite.cases.is_empty() {
            let case = TestCase::new(
                framework,
                name,
                name,
                suite_label,
                cwd,
                root,
                0,
            );
            tests.push(case);
        } else {
            for case in &suite.cases {
                let case = case.trim();
                if case.is_empty() {
                    continue;
                }
                tests.push(TestCase::new(
                    framework,
                    case,
                    case,
                    suite_label.clone(),
                    cwd.clone(),
                    root,
                    0,
                ));
            }
        }
    }
    tests
}

pub fn detected_frameworks(tests: &[TestCase]) -> Vec<(TestFramework, usize)> {
    let mut frameworks: Vec<(TestFramework, usize)> = Vec::new();
    for test in tests {
        if let Some((_, count)) = frameworks.iter_mut().find(|(framework, _)| *framework == test.framework) {
            *count += 1;
        } else {
            frameworks.push((test.framework, 1));
        }
    }
    frameworks.sort_by_key(|(framework, _)| *framework);
    frameworks
}

pub fn framework_for_path(path: &Path, tests: &[TestCase]) -> Option<TestFramework> {
    let normalized = path.to_string_lossy().replace('\\', "/").to_lowercase();
    tests
        .iter()
        .find(|test| test.file.to_string_lossy().replace('\\', "/").to_lowercase() == normalized)
        .map(|test| test.framework)
        .or_else(|| {
            let extension = path.extension()?.to_string_lossy().to_lowercase();
            match extension.as_str() {
                "rs" => Some(TestFramework::Cargo),
                "py" => Some(TestFramework::Pytest),
                "js" | "jsx" | "ts" | "tsx" => Some(TestFramework::Jest),
                "go" => Some(TestFramework::GoTest),
                "cs" => Some(TestFramework::DotNetTest),
                _ => None,
            }
        })
}
