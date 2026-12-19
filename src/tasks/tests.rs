use super::*;

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "nova-tasks-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn builtin_detection_covers_ecosystems() {
    let cases: [(&str, &str, &str); 9] = [
        ("Cargo.toml", "[package]\nname=\"x\"\n", "Cargo: test"),
        (
            "package.json",
            r#"{"scripts":{"test":"vitest","build":"vite build","lint":"eslint ."}}"#,
            "npm: test",
        ),
        ("go.mod", "module example.com/x\n", "Go: test"),
        ("pom.xml", "<project/>", "Maven: test"),
        ("build.gradle", "plugins {}\n", "Gradle: test"),
        ("CMakeLists.txt", "cmake_minimum_required(VERSION 3.20)\n", "CMake: build"),
        ("Makefile", "all:\n\techo hi\n", "Make: test"),
        ("Demo.csproj", "<Project/>", "Dotnet: test"),
        ("pyproject.toml", "[project]\nname=\"x\"\n", "Python: pytest"),
    ];
    for (file, content, expected) in cases {
        let root = temp_root("detect");
        fs::write(root.join(file), content).unwrap();
        if file == "package.json" {
            fs::write(root.join("pnpm-lock.yaml"), "lockfileVersion: 9\n").unwrap();
        }
        if file == "Demo.csproj" {
            fs::create_dir_all(root.join("tests")).unwrap();
        }
        let tasks = detect_tasks(&root);
        let names: Vec<&str> = tasks.iter().map(|task| task.name.as_str()).collect();
        if file == "package.json" {
            assert!(names.iter().any(|name| name.contains("test")), "{names:?}");
        } else {
            assert!(names.iter().any(|name| *name == expected), "{file}: {names:?}");
        }
        if file == "pom.xml" || file == "build.gradle" {
            assert!(
                tasks.iter().all(|task| task.problem_matcher == "$java"),
                "{file}: {tasks:?}"
            );
        }
        if file == "CMakeLists.txt" {
            assert!(
                tasks.iter().all(|task| task.problem_matcher == "$cmake"),
                "{file}: {tasks:?}"
            );
        }
        let configurations = build_run_configurations(&tasks);
        assert!(!configurations.is_empty(), "{file}: no run configurations");
        let _ = fs::remove_dir_all(&root);
    }
    let root = temp_root("yarn");
    fs::write(root.join("package.json"), r#"{"scripts":{"test":"jest"}}"#).unwrap();
    fs::write(root.join("yarn.lock"), "").unwrap();
    let tasks = detect_tasks(&root);
    assert!(tasks.iter().any(|task| task.name == "yarn: test"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn problem_matchers_parse_real_compiler_fixtures() {
    let mut rustc = ProblemMatcherEngine::new("$rustc");
    assert!(rustc.feed("error[E0425]: cannot find value `x` in this scope").is_empty());
    let diagnostics = rustc.feed("  --> src\\main.rs:14:9");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].path, PathBuf::from("src\\main.rs"));
    assert_eq!((diagnostics[0].line, diagnostics[0].column), (14, 9));
    assert_eq!(diagnostics[0].severity, TaskSeverity::Error);
    assert!(diagnostics[0].message.contains("E0425"));
    assert!(rustc.feed("warning: unused variable: `y`").is_empty());
    let warning = rustc.feed(" --> src/lib.rs:2:5");
    assert_eq!(warning[0].severity, TaskSeverity::Warning);

    let mut gcc = ProblemMatcherEngine::new("$gcc");
    let gcc_diag = gcc.feed("src/foo.c:12:5: warning: implicit declaration of function 'bar'");
    assert_eq!(gcc_diag.len(), 1);
    assert_eq!(gcc_diag[0].path, PathBuf::from("src/foo.c"));
    assert_eq!(gcc_diag[0].severity, TaskSeverity::Warning);

    let mut tsc = ProblemMatcherEngine::new("$tsc");
    let tsc_diag = tsc.feed("src/app.ts(8,13): error TS2322: Type 'string' is not assignable to type 'number'.");
    assert_eq!(tsc_diag[0].line, 8);
    assert_eq!(tsc_diag[0].column, 13);
    assert!(tsc_diag[0].message.contains("TS2322"));

    let mut python = ProblemMatcherEngine::new("$python");
    assert!(python.feed("Traceback (most recent call last):").is_empty());
    assert!(python.feed("  File \"app.py\", line 7, in <module>").is_empty());
    assert!(python.feed("    run()").is_empty());
    let py_diag = python.feed("ValueError: bad value");
    assert_eq!(py_diag.len(), 1);
    assert_eq!(py_diag[0].path, PathBuf::from("app.py"));
    assert_eq!(py_diag[0].line, 7);
    assert!(py_diag[0].message.contains("bad value"));

    let mut go = ProblemMatcherEngine::new("$go");
    let go_diag = go.feed("./cmd/main.go:9:4: undefined: foo");
    assert_eq!(go_diag.len(), 1);
    assert_eq!(go_diag[0].path, PathBuf::from("./cmd/main.go"));

    let mut msbuild = ProblemMatcherEngine::new("$msbuild");
    let dotnet_diag = msbuild.feed("Program.cs(3,10): error CS1002: ; expected [Demo.csproj]");
    assert_eq!(dotnet_diag.len(), 1);
    assert_eq!(dotnet_diag[0].severity, TaskSeverity::Error);
    assert!(dotnet_diag[0].message.contains("CS1002"));

    let mut eslint = ProblemMatcherEngine::new("$eslint");
    assert!(eslint.feed("src\\view.tsx").is_empty());
    let lint = eslint.feed("  4:2  error  Unexpected any  @typescript-eslint/no-explicit-any");
    assert_eq!(lint.len(), 1);
    assert_eq!(lint[0].line, 4);
    assert!(lint[0].message.contains("no-explicit-any"));

    let mut maven = ProblemMatcherEngine::new("$java");
    let maven_diag = maven.feed(
        "[ERROR] /C:/work/demo/src/main/java/App.java:[12,21] cannot find symbol",
    );
    assert_eq!(maven_diag.len(), 1);
    assert_eq!(
        maven_diag[0].path,
        PathBuf::from("/C:/work/demo/src/main/java/App.java")
    );
    assert_eq!((maven_diag[0].line, maven_diag[0].column), (12, 21));
    assert_eq!(maven_diag[0].severity, TaskSeverity::Error);
    assert!(maven_diag[0].message.contains("cannot find symbol"));
    assert!(maven.feed("[INFO] BUILD FAILURE").is_empty());

    let mut gradle = ProblemMatcherEngine::new("$java");
    let gradle_diag = gradle.feed(
        "C:\\work\\demo\\src\\main\\java\\App.java:9: error: ';' expected",
    );
    assert_eq!(gradle_diag.len(), 1);
    assert_eq!(
        gradle_diag[0].path,
        PathBuf::from("C:\\work\\demo\\src\\main\\java\\App.java")
    );
    assert_eq!(gradle_diag[0].line, 9);
    assert_eq!(gradle_diag[0].column, 1);
    assert_eq!(gradle_diag[0].severity, TaskSeverity::Error);
    assert!(gradle_diag[0].message.contains("expected"));
    let javac_warning = gradle.feed("src/main/java/App.java:4: warning: [deprecation] foo()");
    assert_eq!(javac_warning[0].severity, TaskSeverity::Warning);
    assert_eq!(javac_warning[0].path, PathBuf::from("src/main/java/App.java"));

    let mut cmake = ProblemMatcherEngine::new("$cmake");
    let cmake_diag = cmake.feed(
        "CMake Error at CMakeLists.txt:4 (add_executable):",
    );
    assert_eq!(cmake_diag.len(), 1);
    assert_eq!(cmake_diag[0].path, PathBuf::from("CMakeLists.txt"));
    assert_eq!(cmake_diag[0].line, 4);
    assert_eq!(cmake_diag[0].severity, TaskSeverity::Error);
    assert!(cmake_diag[0].message.contains("add_executable"));
    let cmake_warning = cmake.feed(
        "CMake Warning at src/main.cpp:18 (target_compile_definitions): unused definition",
    );
    assert_eq!(cmake_warning.len(), 1);
    assert_eq!(cmake_warning[0].severity, TaskSeverity::Warning);
    assert_eq!(cmake_warning[0].message, "unused definition");
}

#[test]
fn variables_dependencies_and_process_commands() {
    let root = temp_root("vars");
    fs::write(root.join("hello.txt"), "hi").unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("mode".into(), "release".into());
    let context = TaskVariableContext {
        workspace_root: root.clone(),
        active_file: Some(root.join("src").join("main.rs")),
        inputs,
    };
    let expanded = resolve_variables(
        "${workspaceFolder}|${fileBasename}|${fileBasenameNoExtension}|${fileExtname}|${fileDirname}|${input:mode}|${env:NOVA_TEST_VAR}",
        &context,
    );
    assert!(expanded.starts_with(&root.display().to_string()));
    assert!(expanded.contains("main.rs|main|rs|"));
    assert!(expanded.ends_with("|release|"));
    let tasks = vec![
        TaskDefinition {
            name: "build".into(),
            command: "cargo".into(),
            args: vec!["build".into()],
            group: "build".into(),
            ..TaskDefinition::default()
        },
        TaskDefinition {
            name: "test".into(),
            command: "cargo".into(),
            args: vec!["test".into()],
            depends_on: vec!["build".into()],
            ..TaskDefinition::default()
        },
    ];
    let chain = task_dependency_chain(&tasks, "test").unwrap();
    assert_eq!(
        chain.iter().map(|task| task.name.as_str()).collect::<Vec<_>>(),
        ["build", "test"]
    );
    let cycle = vec![
        TaskDefinition {
            name: "a".into(),
            command: "echo".into(),
            depends_on: vec!["b".into()],
            ..TaskDefinition::default()
        },
        TaskDefinition {
            name: "b".into(),
            command: "echo".into(),
            depends_on: vec!["a".into()],
            ..TaskDefinition::default()
        },
    ];
    assert!(task_dependency_chain(&cycle, "a").is_err());
    let spec = build_task_process(
        &tasks[0],
        TerminalShellName::Cmd,
        &context,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(spec.program, "cmd.exe");
    assert_eq!(spec.args.last().map(String::as_str), Some("cargo build"));
    assert_eq!(spec.cwd, root);
    let _ = fs::remove_dir_all(&root);
}
