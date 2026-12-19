use super::*;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskSeverity {
    Error,
    Warning,
    Info,
}

impl TaskSeverity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct TaskDiagnostic {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
    pub severity: TaskSeverity,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskRunStatus {
    #[default]
    Running,
    Success,
    Failed(i32),
    Stopped,
}

impl TaskRunStatus {
    pub fn label(self) -> String {
        match self {
            Self::Running => "Running".into(),
            Self::Success => "Success".into(),
            Self::Failed(code) => format!("Failed ({code})"),
            Self::Stopped => "Stopped".into(),
        }
    }

    pub fn is_running(self) -> bool {
        matches!(self, Self::Running)
    }

    pub fn is_success(self) -> bool {
        matches!(self, Self::Success)
    }
}

pub fn detect_tasks(root: &Path) -> Vec<TaskDefinition> {
    let mut tasks = Vec::new();
    let mut push = |task: TaskDefinition| {
        if task.is_complete()
            && !tasks
                .iter()
                .any(|existing: &TaskDefinition| existing.name.eq_ignore_ascii_case(&task.name))
        {
            tasks.push(task);
        }
    };

    if root.join("Cargo.toml").is_file() {
        for (name, command, args, group, matcher) in [
            ("Cargo: build", "cargo", vec!["build"], "build", "$rustc"),
            ("Cargo: run", "cargo", vec!["run"], "build", "$rustc"),
            ("Cargo: check", "cargo", vec!["check"], "build", "$rustc"),
            ("Cargo: test", "cargo", vec!["test"], "test", "$rustc"),
            ("Cargo: clippy", "cargo", vec!["clippy"], "lint", "$rustc"),
        ] {
            push(TaskDefinition {
                name: name.into(),
                command: command.into(),
                args: args.into_iter().map(str::to_owned).collect(),
                group: group.into(),
                problem_matcher: matcher.into(),
                ..TaskDefinition::default()
            });
        }
    }

    let package = root.join("package.json");
    if package.is_file() {
        let manager = if root.join("pnpm-lock.yaml").is_file() {
            "pnpm"
        } else if root.join("yarn.lock").is_file() {
            "yarn"
        } else if root.join("bun.lockb").is_file() || root.join("bun.lock").is_file() {
            "bun"
        } else {
            "npm"
        };
        let mut scripts = Vec::new();
        if let Ok(contents) = fs::read_to_string(&package)
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&contents)
            && let Some(object) = value.get("scripts").and_then(|scripts| scripts.as_object())
        {
            scripts = object.keys().cloned().collect();
            scripts.sort();
        }
        if scripts.is_empty() {
            scripts = vec!["build".into(), "test".into()];
        }
        for script in scripts.clone() {
            let group = if script.contains("test") {
                "test"
            } else if script.contains("lint") {
                "lint"
            } else if script.contains("bench") {
                "bench"
            } else {
                "build"
            };
            let matcher = if scripts.iter().any(|name| name == "eslint")
                || script.contains("lint")
            {
                "$eslint"
            } else {
                "$tsc"
            };
            let runner = if manager == "npm" && script == "test" {
                "npm".to_owned()
            } else {
                manager.to_owned()
            };
            let args = if manager == "npm" && script == "test" {
                vec!["test".into()]
            } else {
                vec!["run".into(), script.clone()]
            };
            push(TaskDefinition {
                name: format!("{}: {script}", manager),
                command: runner,
                args,
                group: group.into(),
                problem_matcher: matcher.into(),
                ..TaskDefinition::default()
            });
        }
    }

    if root.join("pyproject.toml").is_file()
        || root.join("requirements.txt").is_file()
        || root.join("setup.py").is_file()
        || root.join("pytest.ini").is_file()
        || root.join("main.py").is_file()
        || root.join("app.py").is_file()
    {
        if root.join("pytest.ini").is_file()
            || root.join("pyproject.toml").is_file()
            || root.join("tests").is_dir()
        {
            push(TaskDefinition {
                name: "Python: pytest".into(),
                command: "python".into(),
                args: vec!["-m".into(), "pytest".into()],
                group: "test".into(),
                problem_matcher: "$python".into(),
                ..TaskDefinition::default()
            });
        }
        push(TaskDefinition {
            name: "Python: unittest".into(),
            command: "python".into(),
            args: vec!["-m".into(), "unittest".into(), "discover".into()],
            group: "test".into(),
            problem_matcher: "$python".into(),
            ..TaskDefinition::default()
        });
        if root.join("main.py").is_file() {
            push(TaskDefinition {
                name: "Python: run main.py".into(),
                command: "python".into(),
                args: vec!["main.py".into()],
                group: "build".into(),
                problem_matcher: "$python".into(),
                ..TaskDefinition::default()
            });
        }
    }

    if root.join("go.mod").is_file() {
        for (name, args, group) in [
            ("Go: build", vec!["build", "./..."], "build"),
            ("Go: test", vec!["test", "./..."], "test"),
            ("Go: run", vec!["run", "."], "build"),
            ("Go: vet", vec!["vet", "./..."], "lint"),
        ] {
            push(TaskDefinition {
                name: name.into(),
                command: "go".into(),
                args: args.into_iter().map(str::to_owned).collect(),
                group: group.into(),
                problem_matcher: "$go".into(),
                ..TaskDefinition::default()
            });
        }
    }

    if root.join("pom.xml").is_file() {
        for (name, args, group) in [
            ("Maven: compile", vec!["compile"], "build"),
            ("Maven: test", vec!["test"], "test"),
            ("Maven: package", vec!["package"], "build"),
        ] {
            push(TaskDefinition {
                name: name.into(),
                command: "mvn".into(),
                args: args.into_iter().map(str::to_owned).collect(),
                group: group.into(),
                problem_matcher: "$java".into(),
                ..TaskDefinition::default()
            });
        }
    }

    if root.join("build.gradle").is_file() || root.join("build.gradle.kts").is_file() {
        let wrapper = if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        };
        for (name, args, group) in [
            ("Gradle: build", vec!["build"], "build"),
            ("Gradle: test", vec!["test"], "test"),
        ] {
            push(TaskDefinition {
                name: name.into(),
                command: wrapper.into(),
                args: args.into_iter().map(str::to_owned).collect(),
                group: group.into(),
                problem_matcher: "$java".into(),
                ..TaskDefinition::default()
            });
        }
    }

    if root.join("CMakeLists.txt").is_file() {
        for (name, command, args, group) in [
            (
                "CMake: configure",
                "cmake",
                vec!["-S".into(), ".".into(), "-B".into(), "build".into()],
                "build",
            ),
            (
                "CMake: build",
                "cmake",
                vec!["--build".into(), "build".into()],
                "build",
            ),
            (
                "CMake: test",
                "ctest",
                vec!["--test-dir".into(), "build".into(), "--output-on-failure".into()],
                "test",
            ),
        ] {
            push(TaskDefinition {
                name: name.into(),
                command: command.into(),
                args,
                group: group.into(),
                problem_matcher: "$cmake".into(),
                ..TaskDefinition::default()
            });
        }
    }

    if root.join("Makefile").is_file() || root.join("makefile").is_file() {
        for (name, args, group) in [
            ("Make: build", vec![], "build"),
            ("Make: test", vec!["test"], "test"),
            ("Make: clean", vec!["clean"], "clean"),
        ] {
            push(TaskDefinition {
                name: name.into(),
                command: "make".into(),
                args: args.into_iter().map(str::to_owned).collect(),
                group: group.into(),
                problem_matcher: "$gcc".into(),
                ..TaskDefinition::default()
            });
        }
    }

    if root.join(".sln").exists()
        || fs::read_dir(root)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry.path().extension().is_some_and(|extension| {
                    extension.to_string_lossy().eq_ignore_ascii_case("csproj")
                        || extension.to_string_lossy().eq_ignore_ascii_case("sln")
                })
            })
    {
        for (name, args, group) in [
            ("Dotnet: build", vec!["build"], "build"),
            ("Dotnet: test", vec!["test"], "test"),
            ("Dotnet: run", vec!["run"], "build"),
        ] {
            push(TaskDefinition {
                name: name.into(),
                command: "dotnet".into(),
                args: args.into_iter().map(str::to_owned).collect(),
                group: group.into(),
                problem_matcher: "$msbuild".into(),
                ..TaskDefinition::default()
            });
        }
    }

    tasks
}
