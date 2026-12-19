use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use super::{
    CoverageStatus, TestFramework, TestManager, TestPhase, TestScope, TestStatus, TestSuiteConfig,
    discover_tests,
};

fn temp_workspace(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "nova-testing-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn wait_for<F: Fn(&TestManager) -> bool>(manager: &mut TestManager, predicate: F) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        manager.poll(Instant::now());
        if predicate(manager) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!("timed out waiting for test manager; feedback: {:?}", manager.feedback);
}

#[test]
fn discovery_is_deterministic_and_ids_survive_workspace_moves() {
    let first = temp_workspace("discover-a");
    fs::create_dir_all(first.join("src")).unwrap();
    fs::write(first.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(first.join("pytest.ini"), "[pytest]\n").unwrap();
    fs::write(
        first.join("src/lib.rs"),
        "#[test]\nfn adds_numbers() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn handles_zero() {}\n}\n",
    )
    .unwrap();
    fs::create_dir_all(first.join("pkg")).unwrap();
    fs::write(first.join("pkg/math_test.go"), "package pkg\nfunc TestAdd(t *testing.T) {}\n").unwrap();
    fs::write(
        first.join("test_demo.py"),
        "class TestMath:\n    def test_add(self):\n        pass\n",
    )
    .unwrap();
    let discovered = discover_tests(&first, &[]);
    let again = discover_tests(&first, &[]);
    assert_eq!(discovered, again);
    assert_eq!(discovered.len(), 4);
    assert!(discovered.iter().any(|test| test.framework == TestFramework::Cargo && test.short_name == "adds_numbers"));
    assert!(discovered.iter().any(|test| test.framework == TestFramework::GoTest && test.short_name == "TestAdd"));
    assert!(discovered
        .iter()
        .any(|test| test.framework == TestFramework::Pytest && test.short_name == "TestMath::test_add"));

    let second = temp_workspace("discover-b");
    for relative in ["Cargo.toml", "pytest.ini", "src/lib.rs", "pkg/math_test.go", "test_demo.py"] {
        let target = second.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::copy(first.join(relative), target).unwrap();
    }
    let moved = discover_tests(&second, &[]);
    let ids: Vec<&str> = discovered.iter().map(|test| test.id.as_str()).collect();
    let moved_ids: Vec<&str> = moved.iter().map(|test| test.id.as_str()).collect();
    assert_eq!(ids, moved_ids);
    let _ = fs::remove_dir_all(first);
    let _ = fs::remove_dir_all(second);
}

#[test]
fn custom_suite_runs_in_background_records_results_coverage_and_exports_junit() {
    let root = temp_workspace("run");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "fn add(a: i32, b: i32) -> i32 { a + b }\n").unwrap();
    let lcov = "SF:src/lib.rs\nDA:1,3\nend_of_record\n";
    fs::write(root.join("coverage.lcov"), lcov).unwrap();
    let suite = TestSuiteConfig {
        name: "custom".into(),
        framework: Some("command".into()),
        #[cfg(windows)]
        command: "cmd".into(),
        #[cfg(not(windows))]
        command: "sh".into(),
        #[cfg(windows)]
        args: vec!["/C".into(), "echo PASS alpha".into()],
        #[cfg(not(windows))]
        args: vec!["-c".into(), "echo PASS alpha".into()],
        cwd: None,
        env: BTreeMap::new(),
        cases: vec!["alpha".into()],
        #[cfg(windows)]
        coverage_command: Some("cmd".into()),
        #[cfg(windows)]
        coverage_args: vec!["/C".into(), "type coverage.lcov".into()],
        #[cfg(not(windows))]
        coverage_command: Some("sh".into()),
        #[cfg(not(windows))]
        coverage_args: vec!["-c".into(), "cat coverage.lcov".into()],
    };
    let mut manager = TestManager::with_workspace(Some(root.clone()), &[suite]);
    assert_eq!(manager.tests.len(), 1);
    assert_eq!(manager.tests[0].short_name, "alpha");
    manager.run_all();
    wait_for(&mut manager, |manager| !manager.is_running() && manager.phase != TestPhase::Running);
    let result = manager.result_for(&manager.tests[0].id).unwrap();
    assert_eq!(result.status, TestStatus::Passed, "message: {:?}", result.message);
    assert_eq!(manager.phase, TestPhase::Passed);

    manager.set_coverage_enabled(true);
    manager.run_all();
    wait_for(&mut manager, |manager| !manager.is_running() && manager.phase != TestPhase::Running);
    assert_eq!(manager.coverage.status(Path::new(&root.join("src/lib.rs")), 1), CoverageStatus::Covered);
    assert_eq!(manager.next_uncovered(Path::new(&root.join("src/lib.rs")), 0), None);

    let export = root.join("out/results.xml");
    manager.export_junit(&export).unwrap();
    let xml = fs::read_to_string(export).unwrap();
    assert!(xml.contains("<testsuite"));
    assert!(xml.contains("tests=\"1\""));
    assert!(xml.contains("name=\"alpha\""));

    let config = manager.debug_configuration(&TestScope::Test(manager.tests[0].id.clone())).unwrap();
    assert_eq!(config.adapter, "lldb-dap");
    assert_eq!(config.program.as_deref(), Some("cmd"));
    let _ = fs::remove_dir_all(root);
}

fn temp_case(
    framework: TestFramework,
    root: &Path,
    relative_file: &str,
    suite: &str,
    short_name: &str,
) -> super::TestCase {
    let file = root.join(relative_file);
    let name = if framework == TestFramework::DotNetTest && !suite.is_empty() {
        format!("{suite}.{short_name}")
    } else if suite.is_empty() || suite.starts_with("Custom: ") {
        short_name.to_string()
    } else {
        format!("{suite}::{short_name}")
    };
    super::TestCase::new(framework, name, short_name, suite, file, root, 1)
}

#[test]
fn scoped_commands_target_file_folder_suite_and_framework() {
    let root = temp_workspace("scopes");
    let mut manager = TestManager::with_workspace(Some(root.clone()), &[]);

    let cargo_a = temp_case(TestFramework::Cargo, &root, "src/lib.rs", "src", "adds");
    let cargo_b = temp_case(TestFramework::Cargo, &root, "tests/math.rs", "tests", "subtracts");
    manager.tests = vec![cargo_a.clone(), cargo_b.clone()];
    let file_scope = TestScope::File(cargo_a.file.clone());
    let commands = manager.planned_commands(&file_scope, &root);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].program, "cargo");
    assert_eq!(commands[0].args, vec!["test", "--no-fail-fast", "adds"]);
    let folder_scope = TestScope::Folder(root.join("tests"));
    let commands = manager.planned_commands(&folder_scope, &root);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].args, vec!["test", "--no-fail-fast", "subtracts"]);
    let framework_scope = TestScope::Framework(TestFramework::Cargo);
    let commands = manager.planned_commands(&framework_scope, &root);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].args, vec!["test", "--no-fail-fast"]);

    let py_a = temp_case(TestFramework::Unittest, &root, "tests/test_demo.py", "TestMath", "TestMath::test_add");
    let py_b = temp_case(TestFramework::Unittest, &root, "tests/test_demo.py", "TestMath", "TestMath::test_sub");
    manager.tests = vec![py_a.clone(), py_b.clone()];
    let commands = manager.planned_commands(&TestScope::File(py_a.file.clone()), &root);
    assert!(commands[0].args.ends_with(&["tests.test_demo".to_string()]));
    let commands = manager.planned_commands(
        &TestScope::Suite {
            framework: TestFramework::Unittest,
            suite: "TestMath".into(),
        },
        &root,
    );
    assert!(commands[0].args.contains(&"tests.test_demo.TestMath.test_add".to_string()));
    assert!(commands[0].args.contains(&"tests.test_demo.TestMath.test_sub".to_string()));
    let commands = manager.planned_commands(&TestScope::Folder(root.join("tests")), &root);
    assert!(commands[0].args.windows(2).any(|pair| pair[0] == "discover" && pair[1] == "-v"));
    assert!(commands[0].args.windows(2).any(|pair| pair[0] == "-s" && pair[1] == "tests"));

    let pytest_a = temp_case(TestFramework::Pytest, &root, "test_demo.py", "TestMath", "TestMath::test_add");
    manager.tests = vec![pytest_a];
    let commands = manager.planned_commands(
        &TestScope::Suite {
            framework: TestFramework::Pytest,
            suite: "TestMath".into(),
        },
        &root,
    );
    assert_eq!(commands[0].args.last().map(String::as_str), Some("test_demo.py::TestMath"));

    let go_a = temp_case(TestFramework::GoTest, &root, "pkg/math_test.go", "pkg (pkg)", "TestAdd");
    let go_b = temp_case(TestFramework::GoTest, &root, "pkg/math_test.go", "pkg (pkg)", "TestSub");
    manager.tests = vec![go_a.clone(), go_b];
    let commands = manager.planned_commands(&TestScope::File(go_a.file.clone()), &root);
    assert!(commands[0]
        .args
        .windows(2)
        .any(|pair| pair[0] == "-run" && pair[1] == "^(TestAdd|TestSub)$"));
    assert_eq!(commands[0].args.last().map(String::as_str), Some("./pkg"));
    let commands = manager.planned_commands(&TestScope::Folder(root.join("pkg")), &root);
    assert_eq!(commands[0].args.last().map(String::as_str), Some("./pkg/..."));
    let commands = manager.planned_commands(&TestScope::Framework(TestFramework::GoTest), &root);
    assert!(!commands[0].args.contains(&"-run".to_string()));
    assert_eq!(commands[0].args.last().map(String::as_str), Some("./..."));

    let dot_a = temp_case(TestFramework::DotNetTest, &root, "Tests/MathTests.cs", "MathTests", "Adds");
    let dot_b = temp_case(TestFramework::DotNetTest, &root, "Tests/MathTests.cs", "MathTests", "Subtracts");
    manager.tests = vec![dot_a.clone(), dot_b];
    let commands = manager.planned_commands(&TestScope::File(dot_a.file.clone()), &root);
    assert!(commands[0]
        .args
        .windows(2)
        .any(|pair| pair[0] == "--filter"
            && pair[1] == "FullyQualifiedName~MathTests.Adds|FullyQualifiedName~MathTests.Subtracts"));

    let jest_a = temp_case(TestFramework::Jest, &root, "a.test.js", "Math", "adds");
    let jest_b = temp_case(TestFramework::Jest, &root, "a.test.js", "Math", "subtracts");
    manager.tests = vec![jest_a, jest_b];
    let commands = manager.planned_commands(
        &TestScope::Suite {
            framework: TestFramework::Jest,
            suite: "Math".into(),
        },
        &root,
    );
    assert!(commands[0].args.contains(&"a.test.js".to_string()));
    assert!(commands[0].args.windows(2).any(|pair| pair[0] == "-t" && pair[1] == "Math"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn watch_mode_reruns_after_debounced_workspace_change() {
    let root = temp_workspace("watch");
    fs::write(root.join("src.rs"), "fn a() {}\n").unwrap();
    let suite = TestSuiteConfig {
        name: "watchy".into(),
        framework: Some("command".into()),
        #[cfg(windows)]
        command: "cmd".into(),
        #[cfg(windows)]
        args: vec!["/C".into(), "echo PASS watched".into()],
        #[cfg(not(windows))]
        command: "sh".into(),
        #[cfg(not(windows))]
        args: vec!["-c".into(), "echo PASS watched".into()],
        cases: vec!["watched".into()],
        ..Default::default()
    };
    let mut manager = TestManager::with_workspace(Some(root.clone()), &[suite]);
    manager.run_all();
    wait_for(&mut manager, |manager| !manager.is_running() && manager.completed_runs == 1);
    manager.set_watch(true);

    let start = Instant::now();
    let mut changed = false;
    while start.elapsed() < Duration::from_secs(15) {
        if !changed && start.elapsed() > Duration::from_millis(400) {
            fs::write(root.join("src.rs"), "fn a() { let x = 1; }\n").unwrap();
            changed = true;
        }
        manager.poll(Instant::now());
        if manager.completed_runs >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(manager.completed_runs >= 2, "watch mode did not rerun: {}", manager.output);
    let _ = fs::remove_dir_all(root);
}

