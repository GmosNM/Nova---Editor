use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use super::{
    coverage::{CoverageReport, CoverageSummary},
    discover::{detected_frameworks, discover_tests},
    junit::junit_xml,
    model::{
        TestCase, TestFramework, TestResult, TestStatus, TestSuiteConfig, TestSummary,
        relative_path,
    },
    parse::parse_output,
};
use crate::debug::{LaunchConfiguration, PathMapping};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestScope {
    All,
    Framework(TestFramework),
    Suite { framework: TestFramework, suite: String },
    File(PathBuf),
    Folder(PathBuf),
    Test(String),
    Failed,
}

impl TestScope {
    pub fn label(&self) -> String {
        match self {
            Self::All => "all tests".into(),
            Self::Framework(framework) => format!("{} tests", framework.label()),
            Self::Suite { suite, .. } => suite.clone(),
            Self::File(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string()),
            Self::Folder(path) => format!("folder {}", path.display()),
            Self::Test(id) => format!("test {id}"),
            Self::Failed => "failed tests".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestPhase {
    Idle,
    Running,
    Passed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
}

impl CommandSpec {
    pub fn display(&self) -> String {
        let args: Vec<String> = self
            .args
            .iter()
            .map(|arg| {
                if arg.contains(' ') {
                    format!("\"{arg}\"")
                } else {
                    arg.clone()
                }
            })
            .collect();
        if args.is_empty() {
            self.program.clone()
        } else {
            format!("{} {}", self.program, args.join(" "))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CoverageOutput {
    Lcov(PathBuf),
    GoCoverprofile(PathBuf),
    Stdout,
}

#[derive(Clone, Debug)]
struct TestJob {
    id: u64,
    label: String,
    scope: TestScope,
    framework: Option<TestFramework>,
    command: CommandSpec,
    test_ids: Vec<String>,
    coverage: Option<CoverageOutput>,
}

struct JobOutput {
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
    success: bool,
    duration_ms: u64,
}

struct RunningJob {
    job: TestJob,
    receiver: Receiver<Result<JobOutput, String>>,
    started: Instant,
}

pub struct TestManager {
    pub tests: Vec<TestCase>,
    pub results: BTreeMap<String, TestResult>,
    pub output: String,
    pub coverage: CoverageReport,
    pub coverage_enabled: bool,
    pub watch: bool,
    pub phase: TestPhase,
    pub feedback: Option<String>,
    pub selected_test: Option<String>,
    pub completed_runs: u64,
    pub root: Option<PathBuf>,
    pub extra_suites: Vec<TestSuiteConfig>,
    last_scope: Option<TestScope>,
    queue: VecDeque<TestJob>,
    active: Option<RunningJob>,
    next_job_id: u64,
    last_total_ms: u64,
    watch_last_scan: Instant,
    watch_fingerprint: u64,
    watch_pending: Option<(Instant, u64)>,
}

impl Default for TestManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TestManager {
    pub fn new() -> Self {
        Self {
            tests: Vec::new(),
            results: BTreeMap::new(),
            output: String::new(),
            coverage: CoverageReport::default(),
            coverage_enabled: false,
            watch: false,
            phase: TestPhase::Idle,
            feedback: None,
            selected_test: None,
            completed_runs: 0,
            root: None,
            extra_suites: Vec::new(),
            last_scope: None,
            queue: VecDeque::new(),
            active: None,
            next_job_id: 1,
            last_total_ms: 0,
            watch_last_scan: Instant::now(),
            watch_fingerprint: 0,
            watch_pending: None,
        }
    }

    pub fn with_workspace(root: Option<PathBuf>, extra_suites: &[TestSuiteConfig]) -> Self {
        let mut manager = Self::new();
        manager.sync_workspace(root, extra_suites);
        manager
    }

    pub fn sync_workspace(&mut self, root: Option<PathBuf>, extra_suites: &[TestSuiteConfig]) {
        let root_changed = match (&self.root, &root) {
            (Some(old), Some(new)) => !same_path(old, new),
            (None, None) => false,
            _ => true,
        };
        let suites_changed = self.extra_suites != extra_suites;
        if root_changed {
            self.root = root;
            self.results.clear();
            self.coverage = CoverageReport::default();
            self.output.clear();
            self.selected_test = None;
            self.phase = TestPhase::Idle;
            self.queue.clear();
            self.active = None;
            self.last_scope = None;
            self.watch_pending = None;
            self.feedback = None;
        }
        if suites_changed {
            self.extra_suites = extra_suites.to_vec();
        }
        if root_changed || suites_changed {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        let discovered = self
            .root
            .as_deref()
            .map(|root| discover_tests(root, &self.extra_suites))
            .unwrap_or_default();
        self.tests = discovered;
        let valid: std::collections::BTreeSet<String> = self.tests.iter().map(|test| test.id.clone()).collect();
        self.results.retain(|id, _| valid.contains(id));
        if self
            .selected_test
            .as_ref()
            .is_some_and(|selected| !valid.contains(selected))
        {
            self.selected_test = None;
        }
        self.watch_fingerprint = self.compute_fingerprint();
        self.watch_last_scan = Instant::now();
        self.watch_pending = None;
        self.feedback = Some(format!("Detected {} tests", self.tests.len()));
    }

    pub fn frameworks(&self) -> Vec<(TestFramework, usize)> {
        detected_frameworks(&self.tests)
    }

    pub fn summary(&self) -> TestSummary {
        TestSummary::of(&self.tests, &self.results)
    }

    pub fn result_for(&self, id: &str) -> Option<&TestResult> {
        self.results.get(id)
    }

    pub fn failed_results(&self) -> Vec<&TestResult> {
        let mut failed: Vec<&TestResult> = self
            .results
            .iter()
            .filter(|(_, result)| result.status.is_problem())
            .map(|(_, result)| result)
            .collect();
        failed.sort_by(|left, right| {
            left.framework
                .cmp(&right.framework)
                .then_with(|| left.relative_file.cmp(&right.relative_file))
                .then_with(|| left.name.cmp(&right.name))
        });
        failed
    }

    pub fn coverage_summary(&self) -> CoverageSummary {
        self.coverage.summary()
    }

    pub fn needs_poll(&self) -> bool {
        self.active.is_some() || !self.queue.is_empty() || self.watch_pending.is_some()
    }

    pub fn is_running(&self) -> bool {
        self.active.is_some() || !self.queue.is_empty()
    }

    pub fn set_coverage_enabled(&mut self, enabled: bool) {
        self.coverage_enabled = enabled;
    }

    pub fn set_watch(&mut self, enabled: bool) {
        self.watch = enabled;
        self.watch_pending = None;
        if enabled {
            self.watch_fingerprint = self.compute_fingerprint();
            self.watch_last_scan = Instant::now();
        }
    }

    pub fn run_all(&mut self) {
        self.run_scope(TestScope::All);
    }

    pub fn rerun_failed(&mut self) {
        self.run_scope(TestScope::Failed);
    }

    pub fn run_test(&mut self, id: &str) {
        self.run_scope(TestScope::Test(id.to_string()));
    }

    pub fn run_scope(&mut self, scope: TestScope) {
        let Some(root) = self.root.clone() else {
            self.feedback = Some("Open a folder before running tests".into());
            return;
        };
        if self.active.is_some() || !self.queue.is_empty() {
            self.feedback = Some("A test run is already in progress".into());
            return;
        }
        let jobs = self.build_jobs(&scope, &root);
        if jobs.is_empty() {
            self.feedback = Some(format!("No tests matched {}", scope.label()));
            return;
        }
        if !matches!(scope, TestScope::Failed) {
            self.last_scope = Some(scope.clone());
        }
        for job in &jobs {
            for id in &job.test_ids {
                if let Some(case) = self.tests.iter().find(|case| &case.id == id) {
                    let mut result = TestResult::from_case(case);
                    result.status = TestStatus::Running;
                    self.results.insert(id.clone(), result);
                }
            }
        }
        self.queue.extend(jobs);
        self.phase = TestPhase::Running;
        self.feedback = Some(format!("Running {}", scope.label()));
        self.output.clear();
        self.watch_pending = None;
        self.start_next_job();
    }

    pub fn poll(&mut self, now: Instant) {
        if let Some(active) = &self.active {
            match active.receiver.try_recv() {
                Ok(result) => {
                    let running = self.active.take().unwrap();
                    self.finish_job(running.job, running.started, result, now);
                    self.start_next_job();
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let running = self.active.take().unwrap();
                    self.finish_job(running.job, running.started, Err("Test process channel closed".into()), now);
                    self.start_next_job();
                }
            }
        } else if !self.queue.is_empty() {
            self.start_next_job();
        }
        self.watch_tick(now);
    }

    pub fn watch_tick(&mut self, now: Instant) {
        if !self.watch {
            self.watch_pending = None;
            return;
        }
        if now.saturating_duration_since(self.watch_last_scan) < Duration::from_millis(350) {
            if let Some((due, fingerprint)) = self.watch_pending {
                if now >= due && fingerprint == self.watch_fingerprint && !self.is_running() {
                    self.watch_pending = None;
                    if let Some(scope) = self.last_scope.clone() {
                        self.run_scope(scope);
                    }
                }
            }
            return;
        }
        self.watch_last_scan = now;
        let fingerprint = self.compute_fingerprint();
        if fingerprint != self.watch_fingerprint {
            self.watch_fingerprint = fingerprint;
            if self.last_scope.is_some() {
                self.watch_pending = Some((now + Duration::from_millis(600), fingerprint));
            }
            return;
        }
        if let Some((due, pending_fingerprint)) = self.watch_pending {
            if now >= due && pending_fingerprint == fingerprint && !self.is_running() {
                self.watch_pending = None;
                if let Some(scope) = self.last_scope.clone() {
                    self.run_scope(scope);
                }
            }
        }
    }

    fn compute_fingerprint(&self) -> u64 {
        let Some(root) = &self.root else {
            return 0;
        };
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut feed = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        let mut files = Vec::new();
        collect_watch_files(root, &mut files);
        files.sort_by_key(|path| relative_path(root, path).to_lowercase());
        for file in files {
            feed(relative_path(root, &file).as_bytes());
            if let Ok(metadata) = fs::metadata(&file) {
                if metadata.len() <= 2 * 1024 * 1024 {
                    if let Ok(bytes) = fs::read(&file) {
                        feed(&bytes);
                    }
                } else {
                    feed(&metadata.len().to_le_bytes());
                }
            }
        }
        hash
    }

    pub fn junit_xml(&self) -> String {
        let suite_name = self
            .root
            .as_ref()
            .and_then(|root| root.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Nova Tests".into());
        let mut ordered: Vec<TestResult> = Vec::new();
        for case in &self.tests {
            ordered.push(
                self.results
                    .get(&case.id)
                    .cloned()
                    .unwrap_or_else(|| TestResult::from_case(case)),
            );
        }
        let mut extras: Vec<&TestResult> = self
            .results
            .iter()
            .filter(|(id, _)| !self.tests.iter().any(|case| &case.id == *id))
            .map(|(_, result)| result)
            .collect();
        extras.sort_by(|left, right| left.name.cmp(&right.name));
        ordered.extend(extras.into_iter().cloned());
        junit_xml(&suite_name, &ordered)
    }

    pub fn export_junit(&self, path: &Path) -> Result<(), String> {
        let xml = self.junit_xml();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let temp = path.with_extension("xml.tmp");
        fs::write(&temp, xml).map_err(|error| error.to_string())?;
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&temp, path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            error.to_string()
        })
    }

    // Job building

    fn targeted_tests(&self, scope: &TestScope) -> Vec<TestCase> {
        match scope {
            TestScope::All => self.tests.clone(),
            TestScope::Framework(framework) => self
                .tests
                .iter()
                .filter(|test| test.framework == *framework)
                .cloned()
                .collect(),
            TestScope::Suite { framework, suite } => self
                .tests
                .iter()
                .filter(|test| test.framework == *framework && test.suite == *suite)
                .cloned()
                .collect(),
            TestScope::File(path) => self
                .tests
                .iter()
                .filter(|test| same_path(&test.file, path))
                .cloned()
                .collect(),
            TestScope::Folder(path) => self
                .tests
                .iter()
                .filter(|test| {
                    let file = test.file.to_string_lossy().replace('\\', "/").to_lowercase();
                    let folder = path.to_string_lossy().replace('\\', "/").to_lowercase();
                    file == folder || file.starts_with(&format!("{folder}/"))
                })
                .cloned()
                .collect(),
            TestScope::Test(id) => self.tests.iter().filter(|test| test.id == *id).cloned().collect(),
            TestScope::Failed => self
                .tests
                .iter()
                .filter(|test| {
                    self.results
                        .get(&test.id)
                        .is_some_and(|result| result.status.is_problem())
                })
                .cloned()
                .collect(),
        }
    }

    fn build_jobs(&mut self, scope: &TestScope, root: &Path) -> Vec<TestJob> {
        let targeted = self.targeted_tests(scope);
        if targeted.is_empty() {
            return Vec::new();
        }
        let single = matches!(scope, TestScope::Test(_) | TestScope::Failed);
        let mut jobs = Vec::new();
        let mut custom_tests: Vec<TestCase> = Vec::new();
        let mut by_framework: BTreeMap<TestFramework, Vec<TestCase>> = BTreeMap::new();
        for test in targeted {
            if self.suite_for_test(&test).is_some() {
                custom_tests.push(test);
            } else {
                by_framework.entry(test.framework).or_default().push(test);
            }
        }
        for (framework, tests) in by_framework {
            let cargo_scoped = framework == TestFramework::Cargo
                && !single
                && matches!(
                    scope,
                    TestScope::File(_) | TestScope::Folder(_) | TestScope::Suite { .. }
                );
            if single || cargo_scoped {
                for test in &tests {
                    if let Some(mut job) = self.framework_job(
                        framework,
                        std::slice::from_ref(test),
                        &TestScope::Test(test.id.clone()),
                        root,
                    ) {
                        if cargo_scoped {
                            job.label = format!("{}: {} :: {}", framework.label(), scope.label(), test.short_name);
                            job.scope = scope.clone();
                        }
                        jobs.push(job);
                    }
                }
            } else {
                let job_scope = if tests.len() == 1 && matches!(scope, TestScope::Test(_)) {
                    TestScope::Test(tests[0].id.clone())
                } else {
                    scope.clone()
                };
                if let Some(job) = self.framework_job(framework, &tests, &job_scope, root) {
                    jobs.push(job);
                }
            }
        }
        let mut custom_by_suite: BTreeMap<String, Vec<TestCase>> = BTreeMap::new();
        for test in custom_tests {
            custom_by_suite.entry(test.suite.clone()).or_default().push(test);
        }
        for (suite_label, tests) in custom_by_suite {
            if single {
                for test in &tests {
                    jobs.extend(self.suite_jobs(&suite_label, std::slice::from_ref(test), Some(&test.short_name), root));
                }
            } else {
                jobs.extend(self.suite_jobs(&suite_label, &tests, None, root));
            }
        }
        jobs
    }

    fn suite_for_test<'a>(&'a self, test: &TestCase) -> Option<&'a TestSuiteConfig> {
        let name = test.suite.strip_prefix("Custom: ")?;
        self.extra_suites.iter().find(|suite| suite.name == name)
    }

    fn suite_jobs(
        &mut self,
        suite_label: &str,
        tests: &[TestCase],
        single: Option<&str>,
        root: &Path,
    ) -> Vec<TestJob> {
        let Some(name) = suite_label.strip_prefix("Custom: ") else {
            return Vec::new();
        };
        let Some(suite) = self.extra_suites.iter().find(|suite| suite.name == name).cloned() else {
            return Vec::new();
        };
        let command_text = suite.command.trim();
        if command_text.is_empty() {
            self.feedback = Some(format!("Test suite '{name}' has no command"));
            return Vec::new();
        }
        let mut tokens = split_command_line(command_text);
        if tokens.is_empty() {
            return Vec::new();
        }
        let program = tokens.remove(0);
        let mut args = tokens;
        if suite.args.is_empty() {
            // full command line already parsed
        } else {
            args = suite.args.clone();
        }
        if let Some(single) = single {
            args.push(single.to_string());
        }
        let cwd = suite
            .cwd
            .as_deref()
            .filter(|cwd| !cwd.trim().is_empty())
            .map(|cwd| expand_path(cwd, root))
            .unwrap_or_else(|| root.to_path_buf());
        let env = suite
            .env
            .iter()
            .map(|(key, value)| (key.clone(), expand_text(value, root)))
            .collect();
        let id = self.next_job_id;
        self.next_job_id += 1;
        let framework = suite.framework.as_deref().map(TestFramework::parse).or(Some(TestFramework::Command));
        let test_ids: Vec<String> = tests.iter().map(|test| test.id.clone()).collect();
        let coverage = if self.coverage_enabled {
            suite.coverage_command.as_ref().filter(|command| !command.trim().is_empty()).map(|_| CoverageOutput::Stdout)
        } else {
            None
        };
        let command = CommandSpec {
            program,
            args,
            cwd,
            env,
        };
        let mut jobs = vec![TestJob {
            id,
            label: format!("{name}{}", single.map(|single| format!(" :: {single}")).unwrap_or_default()),
            scope: TestScope::All,
            framework,
            command,
            test_ids: test_ids.clone(),
            coverage,
        }];
        if self.coverage_enabled {
            if let Some(coverage_command) = suite.coverage_command.as_deref().filter(|command| !command.trim().is_empty()) {
                let mut tokens = split_command_line(coverage_command);
                if !tokens.is_empty() {
                    let program = tokens.remove(0);
                    let id = self.next_job_id;
                    self.next_job_id += 1;
                    let cwd = suite
                        .cwd
                        .as_deref()
                        .filter(|cwd| !cwd.trim().is_empty())
                        .map(|cwd| expand_path(cwd, root))
                        .unwrap_or_else(|| root.to_path_buf());
                    jobs.push(TestJob {
                        id,
                        label: format!("{name} (coverage)"),
                        scope: TestScope::All,
                        framework: None,
                        command: CommandSpec {
                            program,
                            args: tokens.into_iter().chain(suite.coverage_args.iter().cloned()).collect(),
                            cwd,
                            env: suite.env.iter().map(|(key, value)| (key.clone(), expand_text(value, root))).collect(),
                        },
                        test_ids: Vec::new(),
                        coverage: Some(CoverageOutput::Stdout),
                    });
                }
            }
        }
        // Extra coverage jobs are returned alongside the main suite job.
        jobs
    }

    fn framework_job(
        &mut self,
        framework: TestFramework,
        tests: &[TestCase],
        scope: &TestScope,
        root: &Path,
    ) -> Option<TestJob> {
        let single = scope_is_single(scope);
        let test = &tests[0];
        let mut coverage = None;
        let coverage_dir = root.join(".nova");
        let command = match framework {
            TestFramework::Cargo => {
                let filter = if single {
                    Some(test.short_name.clone())
                } else {
                    None
                };
                let specs = if self.coverage_enabled {
                    let _ = fs::create_dir_all(&coverage_dir);
                    let path = coverage_dir.join("coverage.lcov");
                    coverage = Some(CoverageOutput::Lcov(path.clone()));
                    CommandSpec {
                        program: "cargo".into(),
                        args: vec![
                            "llvm-cov".into(),
                            "--lcov".into(),
                            "--output-path".into(),
                            path.to_string_lossy().to_string(),
                            "--no-fail-fast".into(),
                        ],
                        cwd: root.to_path_buf(),
                        env: BTreeMap::new(),
                    }
                } else {
                    let mut args = vec!["test".to_string(), "--no-fail-fast".to_string()];
                    if let Some(filter) = filter {
                        args.push(filter);
                    }
                    CommandSpec {
                        program: "cargo".into(),
                        args,
                        cwd: root.to_path_buf(),
                        env: BTreeMap::new(),
                    }
                };
                specs
            }
            TestFramework::Pytest => {
                let python = python_program(root);
                let mut args = vec!["-m".to_string(), "pytest".to_string(), "-v".to_string()];
                if let Some(target) = python_target(tests, scope, root, true) {
                    args.push(target);
                }
                CommandSpec {
                    program: python,
                    args,
                    cwd: root.to_path_buf(),
                    env: BTreeMap::new(),
                }
            }
            TestFramework::Unittest => {
                let python = python_program(root);
                let mut args = vec!["-m".to_string(), "unittest".to_string()];
                if single {
                    args.push("-v".into());
                    args.push(unittest_target(test));
                } else {
                    match scope {
                        TestScope::File(_) => {
                            args.push("-v".into());
                            args.push(unittest_module(test));
                        }
                        TestScope::Suite { .. } => {
                            args.push("-v".into());
                            for target in unittest_suite_targets(tests) {
                                args.push(target);
                            }
                        }
                        TestScope::Folder(path) => {
                            args.push("discover".into());
                            args.push("-v".into());
                            args.push("-s".into());
                            let relative = relative_path(root, path);
                            args.push(if relative.is_empty() { ".".into() } else { relative });
                            args.push("-t".into());
                            args.push(".".into());
                        }
                        _ => {
                            args.push("-v".into());
                        }
                    }
                }
                CommandSpec {
                    program: python,
                    args,
                    cwd: root.to_path_buf(),
                    env: BTreeMap::new(),
                }
            }
            TestFramework::Jest => {
                let mut args = vec!["jest".to_string(), "--verbose".to_string(), "--colors=false".to_string()];
                if let Some(target) = javascript_target(tests, scope, root) {
                    args.push(target);
                }
                if single {
                    args.push("-t".into());
                    args.push(test.short_name.clone());
                } else if let TestScope::Suite { suite, .. } = scope {
                    args.push("-t".into());
                    args.push(suite.replace(" > ", " "));
                }
                npx_spec(args, root)
            }
            TestFramework::Vitest => {
                let mut args = vec!["vitest".to_string(), "run".to_string(), "--reporter=verbose".to_string()];
                if let Some(target) = javascript_target(tests, scope, root) {
                    args.push(target);
                }
                if single {
                    args.push("-t".into());
                    args.push(test.short_name.clone());
                } else if let TestScope::Suite { suite, .. } = scope {
                    args.push("-t".into());
                    args.push(suite.replace(" > ", " "));
                }
                npx_spec(args, root)
            }
            TestFramework::GoTest => {
                let mut args = vec!["test".to_string(), "-v".to_string(), "-count=1".to_string()];
                let run_filter = if single {
                    Some(format!("^{}$", regex_escape(&test.short_name)))
                } else if matches!(
                    scope,
                    TestScope::File(_) | TestScope::Folder(_) | TestScope::Suite { .. }
                ) {
                    let mut names: Vec<String> = tests
                        .iter()
                        .map(|test| regex_escape(&test.short_name))
                        .collect();
                    names.sort();
                    names.dedup();
                    Some(format!("^({})$", names.join("|")))
                } else {
                    None
                };
                if let Some(filter) = run_filter {
                    args.push("-run".into());
                    args.push(filter);
                }
                if self.coverage_enabled {
                    let _ = fs::create_dir_all(&coverage_dir);
                    let path = coverage_dir.join("coverage.out");
                    args.push(format!("-coverprofile={}", path.to_string_lossy()));
                    args.push("-covermode=count".into());
                    coverage = Some(CoverageOutput::GoCoverprofile(path));
                }
                args.push(go_package_target(tests, scope, root));
                CommandSpec {
                    program: "go".into(),
                    args,
                    cwd: root.to_path_buf(),
                    env: BTreeMap::new(),
                }
            }
            TestFramework::DotNetTest => {
                let mut args = vec![
                    "test".to_string(),
                    "--logger".to_string(),
                    "console;verbosity=normal".to_string(),
                ];
                if single {
                    args.push("--filter".into());
                    args.push(format!("FullyQualifiedName~{}", test.name));
                } else if matches!(
                    scope,
                    TestScope::File(_) | TestScope::Folder(_) | TestScope::Suite { .. }
                ) {
                    let mut names: Vec<String> = tests.iter().map(|test| test.name.clone()).collect();
                    names.sort();
                    names.dedup();
                    if !names.is_empty() {
                        args.push("--filter".into());
                        args.push(
                            names
                                .iter()
                                .map(|name| format!("FullyQualifiedName~{name}"))
                                .collect::<Vec<_>>()
                                .join("|"),
                        );
                    }
                }
                CommandSpec {
                    program: "dotnet".into(),
                    args,
                    cwd: root.to_path_buf(),
                    env: BTreeMap::new(),
                }
            }
            TestFramework::Command => return None,
        };
        let id = self.next_job_id;
        self.next_job_id += 1;
        Some(TestJob {
            id,
            label: format!("{}: {}", framework.label(), scope.label()),
            scope: scope.clone(),
            framework: Some(framework),
            command,
            test_ids: tests.iter().map(|test| test.id.clone()).collect(),
            coverage,
        })
    }

    fn start_next_job(&mut self) {
        if self.active.is_some() {
            return;
        }
        let Some(job) = self.queue.pop_front() else {
            return;
        };
        if let Some(CoverageOutput::Lcov(path) | CoverageOutput::GoCoverprofile(path)) = &job.coverage {
            let _ = fs::remove_file(path);
        }
        let started = Instant::now();
        let spec = &job.command;
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in &spec.env {
            command.env(key, value);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        match command.spawn() {
            Ok(mut child) => {
                let stdout = child.stdout.take();
                let stderr = child.stderr.take();
                let (sender, receiver) = mpsc::channel();
                thread::spawn(move || {
                    let stdout_thread = stdout.map(|mut pipe| {
                        thread::spawn(move || {
                            let mut buffer = Vec::new();
                            let _ = pipe.read_to_end(&mut buffer);
                            buffer
                        })
                    });
                    let stderr_thread = stderr.map(|mut pipe| {
                        thread::spawn(move || {
                            let mut buffer = Vec::new();
                            let _ = pipe.read_to_end(&mut buffer);
                            buffer
                        })
                    });
                    let status = child.wait();
                    let stdout = stdout_thread
                        .and_then(|handle| handle.join().ok())
                        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
                        .unwrap_or_default();
                    let stderr = stderr_thread
                        .and_then(|handle| handle.join().ok())
                        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
                        .unwrap_or_default();
                    let result = match status {
                        Ok(status) => Ok(JobOutput {
                            stdout,
                            stderr,
                            exit_code: status.code(),
                            success: status.success(),
                            duration_ms: started.elapsed().as_millis() as u64,
                        }),
                        Err(error) => Err(format!("Failed to wait for test process: {error}")),
                    };
                    let _ = sender.send(result);
                });
                self.active = Some(RunningJob {
                    job,
                    receiver,
                    started,
                });
            }
            Err(error) => {
                let message = format!("Failed to start {}: {error}", job.command.display());
                self.finish_job(job, started, Err(message), Instant::now());
                self.start_next_job();
            }
        }
    }

    fn finish_job(&mut self, job: TestJob, started: Instant, result: Result<JobOutput, String>, _now: Instant) {
        let (stdout, stderr, success, duration_ms, error_message) = match result {
            Ok(output) => {
                let duration = output.duration_ms.max(started.elapsed().as_millis() as u64);
                (output.stdout, output.stderr, output.success, duration, None)
            }
            Err(error) => (String::new(), String::new(), false, 0, Some(error)),
        };
        self.last_total_ms = self.last_total_ms.saturating_add(duration_ms);
        self.output.push_str(&format!("$ {}\n", job.command.display()));
        if !stdout.is_empty() {
            self.output.push_str(&stdout);
            if !stdout.ends_with('\n') {
                self.output.push('\n');
            }
        }
        if !stderr.is_empty() {
            self.output.push_str(&stderr);
            if !stderr.ends_with('\n') {
                self.output.push('\n');
            }
        }
        if let Some(message) = &error_message {
            self.output.push_str(message);
            self.output.push('\n');
        }
        if self.output.len() > 400_000 {
            let cut = self.output.len() - 200_000;
            let cut = self.output[cut..].find('\n').map(|offset| cut + offset + 1).unwrap_or(cut);
            self.output.drain(..cut);
        }

        if let Some(coverage_output) = &job.coverage {
            match coverage_output {
                CoverageOutput::Lcov(path) => {
                    if let Ok(text) = fs::read_to_string(path) {
                        let mut report = CoverageReport::parse_lcov(&text);
                        report.normalize_paths(&job.command.cwd);
                        self.coverage.merge(report);
                    }
                    let _ = fs::remove_file(path);
                }
                CoverageOutput::GoCoverprofile(path) => {
                    if let Ok(text) = fs::read_to_string(path) {
                        let mut report = CoverageReport::parse_go_coverprofile(&text);
                        report.normalize_paths(&job.command.cwd);
                        self.coverage.merge(report);
                    }
                    let _ = fs::remove_file(path);
                }
                CoverageOutput::Stdout => {
                    let combined = format!("{stdout}\n{stderr}");
                    if combined.contains("SF:") && combined.contains("end_of_record") {
                        let mut report = CoverageReport::parse_lcov(&combined);
                        report.normalize_paths(&job.command.cwd);
                        self.coverage.merge(report);
                    } else if combined.contains("mode:") && combined.contains(".go:") {
                        let mut report = CoverageReport::parse_go_coverprofile(&combined);
                        report.normalize_paths(&job.command.cwd);
                        self.coverage.merge(report);
                    }
                }
            }
        }

        if !job.test_ids.is_empty() {
            if let Some(message) = &error_message {
                self.mark_targets_errored(&job.test_ids, message);
            } else {
                let combined = if stderr.trim().is_empty() {
                    stdout.clone()
                } else {
                    format!("{stdout}\n{stderr}")
                };
                let parsed = job
                    .framework
                    .map(|framework| parse_output(framework, &combined, &job.command.cwd))
                    .unwrap_or_default();
                self.merge_parsed(parsed, &job.test_ids, success, &combined);
            }
        }
        self.phase = if self.active.is_none() && self.queue.is_empty() {
            let failed = self.results.values().any(|result| result.status.is_problem());
            if failed { TestPhase::Failed } else { TestPhase::Passed }
        } else {
            TestPhase::Running
        };
        if self.active.is_none() && self.queue.is_empty() {
            self.completed_runs += 1;
            let summary = self.summary();
            self.feedback = Some(format!(
                "Tests: {} passed, {} failed, {} skipped",
                summary.passed,
                summary.failed + summary.errored,
                summary.skipped
            ));
        }
    }

    fn mark_targets_errored(&mut self, test_ids: &[String], message: &str) {
        for id in test_ids {
            if let Some(case) = self.tests.iter().find(|case| &case.id == id) {
                let mut result = TestResult::from_case(case);
                result.status = TestStatus::Errored;
                result.message = Some(message.to_string());
                result.failure = Some(super::model::FailureDetail::from_parts(Some(message.to_string()), None, None));
                self.results.insert(id.clone(), result);
            }
        }
    }

    fn merge_parsed(&mut self, parsed: Vec<TestResult>, test_ids: &[String], success: bool, combined: &str) {
        let targets: Vec<TestCase> = test_ids
            .iter()
            .filter_map(|id| self.tests.iter().find(|case| &case.id == id).cloned())
            .collect();
        let mut matched: Vec<bool> = vec![false; targets.len()];
        let root = self.root.clone().unwrap_or_default();
        if parsed.is_empty() {
            if success {
                for target in &targets {
                    let mut result = TestResult::from_case(target);
                    result.status = TestStatus::Passed;
                    self.results.insert(target.id.clone(), result);
                }
            } else {
                let message = error_summary(combined);
                for target in &targets {
                    let mut result = TestResult::from_case(target);
                    result.status = TestStatus::Errored;
                    result.message = Some(message.clone());
                    result.failure = Some(super::model::FailureDetail::from_parts(Some(message.clone()), None, None));
                    self.results.insert(target.id.clone(), result);
                }
            }
            return;
        }
        let parsed_count = parsed.len();
        for mut result in parsed {
            let mut found = None;
            for (index, target) in targets.iter().enumerate() {
                if matched[index] {
                    continue;
                }
                if result_matches_target(&result, target) {
                    found = Some(index);
                    break;
                }
            }
            if let Some(index) = found {
                matched[index] = true;
                let target = &targets[index];
                result.id = target.id.clone();
                result.framework = target.framework;
                result.name = target.name.clone();
                result.short_name = target.short_name.clone();
                result.suite = target.suite.clone();
                result.file = target.file.clone();
                result.relative_file = target.relative_file.clone();
                let _ = &root;
                self.results.insert(target.id.clone(), result);
            } else {
                self.results.insert(result.id.clone(), result);
            }
        }
        if parsed_count > 0 {
            for (index, target) in targets.iter().enumerate() {
                if !matched[index] {
                    if let Some(existing) = self.results.get_mut(&target.id) {
                        if existing.status == TestStatus::Running {
                            existing.status = TestStatus::NotRun;
                        }
                    }
                }
            }
        }
    }

    // Uncovered navigation & debugging

    pub fn next_uncovered(&self, path: &Path, line: usize) -> Option<(PathBuf, usize)> {
        self.coverage.next_uncovered_after(path, line)
    }

    #[cfg(test)]
    pub(super) fn planned_commands(&mut self, scope: &TestScope, root: &Path) -> Vec<CommandSpec> {
        self.build_jobs(scope, root)
            .into_iter()
            .map(|job| job.command)
            .collect()
    }

    pub fn debug_configuration(&self, scope: &TestScope) -> Option<LaunchConfiguration> {
        let root = self.root.clone()?;
        let targeted = self.targeted_tests(scope);
        let test = targeted.first()?;
        let name = match scope {
            TestScope::Test(_) => format!("Debug test: {}", test.short_name),
            other => format!("Debug {}: {}", other.label(), test.short_name),
        };
        let mut config = LaunchConfiguration {
            name,
            adapter: test.framework.adapter_id().into(),
            cwd: Some(root.to_string_lossy().to_string()),
            framework: Some(test.framework.id().into()),
            ..Default::default()
        };
        let relative = test.relative_file.clone();
        match test.framework {
            TestFramework::Cargo => {
                config.program = Some("cargo".into());
                config.args = vec!["test".into(), test.short_name.clone(), "--".into(), "--nocapture".into()];
                config.mode = Some("test".into());
            }
            TestFramework::Pytest => {
                config.module = Some("pytest".into());
                config.args = vec!["-v".into(), format!("{relative}::{}", test.short_name)];
                config.mode = Some("test".into());
                config.extra.insert("justMyCode".into(), serde_json::json!(true));
            }
            TestFramework::Unittest => {
                config.module = Some("unittest".into());
                config.args = vec!["-v".into(), unittest_target(test)];
            }
            TestFramework::Jest => {
                config.program = Some("npx".into());
                config.args = vec!["jest".into(), relative, "-t".into(), test.short_name.clone()];
            }
            TestFramework::Vitest => {
                config.program = Some("npx".into());
                config.args = vec!["vitest".into(), "run".into(), relative, "-t".into(), test.short_name.clone()];
            }
            TestFramework::GoTest => {
                config.mode = Some("test".into());
                config.program = Some(go_package_target(&[test.clone()], scope, &root).trim_start_matches("./").to_string());
                config.args = vec!["-run".into(), format!("^{}$", regex_escape(&test.short_name))];
            }
            TestFramework::DotNetTest => {
                config.program = Some("dotnet".into());
                config.args = vec!["test".into(), "--filter".into(), format!("FullyQualifiedName~{}", test.name)];
            }
            TestFramework::Command => {
                let suite = self.suite_for_test(test)?;
                let mut tokens = split_command_line(suite.command.trim());
                if !tokens.is_empty() {
                    config.program = Some(tokens.remove(0));
                    config.args = if suite.args.is_empty() { tokens } else { suite.args.clone() };
                    config.args.push(test.short_name.clone());
                }
                if let Some(cwd) = suite.cwd.as_deref().filter(|cwd| !cwd.trim().is_empty()) {
                    config.cwd = Some(expand_text(cwd, &root));
                }
            }
        }
        if !config.source_maps.is_empty() {
            config.source_maps.retain(|mapping: &PathMapping| mapping.local_root.exists());
        }
        Some(config)
    }
}

fn scope_is_single(scope: &TestScope) -> bool {
    matches!(scope, TestScope::Test(_) | TestScope::Failed)
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.to_string_lossy().replace('\\', "/").to_lowercase()
        == right.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn error_summary(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "Test command failed".into())
}

fn result_matches_target(result: &TestResult, target: &TestCase) -> bool {
    if result.framework != target.framework {
        return false;
    }
    let result_last = result.short_name.rsplit("::").next().unwrap_or(&result.short_name).to_lowercase();
    let target_last = target.short_name.rsplit("::").next().unwrap_or(&target.short_name).to_lowercase();
    let short_match = result.short_name.eq_ignore_ascii_case(&target.short_name)
        || result_last == target_last
        || result.name == target.name;
    if !short_match {
        return false;
    }
    let result_file = result.relative_file.replace('\\', "/").to_lowercase();
    let target_file = target.relative_file.replace('\\', "/").to_lowercase();
    if !result_file.is_empty() && !target_file.is_empty() {
        return result_file == target_file;
    }
    if !result.suite.is_empty() && !target.suite.is_empty() {
        let result_suite = result.suite.to_lowercase();
        let target_suite = target.suite.to_lowercase();
        return result_suite == target_suite
            || target_suite.ends_with(&format!("::{result_suite}"))
            || result_suite.ends_with(&target_suite)
            || result.name.to_lowercase().contains(&target_suite);
    }
    true
}

fn python_program(root: &Path) -> String {
    for candidate in [".venv/Scripts/python.exe", "venv/Scripts/python.exe", ".venv/bin/python", "venv/bin/python"] {
        let path = root.join(candidate);
        if path.exists() {
            return path.to_string_lossy().to_string();
        }
    }
    "python".into()
}

fn python_target(tests: &[TestCase], scope: &TestScope, root: &Path, pytest: bool) -> Option<String> {
    let test = tests.first()?;
    if scope_is_single(scope) {
        if pytest {
            return Some(format!("{}::{}", test.relative_file, test.short_name));
        }
        return Some(unittest_target(test));
    }
    match scope {
        TestScope::File(_) => Some(test.relative_file.clone()),
        TestScope::Folder(path) => {
            let relative = relative_path(root, path);
            if relative.is_empty() { None } else { Some(relative) }
        }
        TestScope::Suite { suite, .. } => {
            let first = test.relative_file.as_str();
            if !tests.iter().all(|test| test.relative_file == first) {
                None
            } else if !suite.trim().is_empty()
                && tests
                    .iter()
                    .all(|test| test.short_name.starts_with(&format!("{suite}::")))
            {
                Some(format!("{first}::{suite}"))
            } else {
                Some(first.to_string())
            }
        }
        TestScope::Framework(_) | TestScope::All => {
            let relative_files: Vec<&str> = tests.iter().map(|test| test.relative_file.as_str()).collect();
            let first = *relative_files.first()?;
            if relative_files.iter().all(|file| *file == first) {
                Some(first.to_string())
            } else {
                None
            }
        }
        TestScope::Test(_) | TestScope::Failed => None,
    }
}

fn unittest_module(test: &TestCase) -> String {
    test.relative_file
        .trim_end_matches(".py")
        .replace(['/', '\\'], ".")
}

fn unittest_target(test: &TestCase) -> String {
    let module = unittest_module(test);
    format!("{module}.{}", test.short_name.replace("::", "."))
}

fn unittest_suite_targets(tests: &[TestCase]) -> Vec<String> {
    let mut targets: Vec<String> = tests.iter().map(unittest_target).collect();
    targets.sort();
    targets.dedup();
    targets
}

fn javascript_target(tests: &[TestCase], scope: &TestScope, root: &Path) -> Option<String> {
    let test = tests.first()?;
    match scope {
        TestScope::Test(_) | TestScope::Failed | TestScope::File(_) => Some(test.relative_file.clone()),
        TestScope::Folder(path) => {
            let relative = relative_path(root, path);
            if relative.is_empty() { None } else { Some(relative) }
        }
        TestScope::Suite { .. } | TestScope::Framework(_) | TestScope::All => {
            let first = &test.relative_file;
            if tests.iter().all(|test| &test.relative_file == first) {
                Some(first.clone())
            } else {
                None
            }
        }
    }
}

fn go_package_target(tests: &[TestCase], scope: &TestScope, root: &Path) -> String {
    if let Some(test) = tests.first() {
        match scope {
            TestScope::Test(_) | TestScope::Failed | TestScope::File(_) | TestScope::Suite { .. } => {
                let parent = Path::new(&test.relative_file)
                    .parent()
                    .map(|parent| parent.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                return if parent.is_empty() { ".".into() } else { format!("./{parent}") };
            }
            TestScope::Folder(path) => {
                let relative = relative_path(root, path);
                return if relative.is_empty() { "./...".into() } else { format!("./{relative}/...") };
            }
            _ => {}
        }
    }
    "./...".into()
}

fn npx_spec(args: Vec<String>, root: &Path) -> CommandSpec {
    #[cfg(windows)]
    let (program, args) = {
        let mut full = vec!["/C".to_string(), "npx".to_string()];
        full.extend(args);
        ("cmd".to_string(), full)
    };
    #[cfg(not(windows))]
    let (program, args) = ("npx".to_string(), args);
    CommandSpec {
        program,
        args,
        cwd: root.to_path_buf(),
        env: BTreeMap::new(),
    }
}

fn regex_escape(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        if "\\.+*?()|[]{}^$".contains(ch) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn expand_text(text: &str, root: &Path) -> String {
    let root_text = root.to_string_lossy().to_string();
    text.replace("${workspaceFolder}", &root_text)
        .replace("${workspaceRoot}", &root_text)
}

fn expand_path(text: &str, root: &Path) -> PathBuf {
    let expanded = expand_text(text, root);
    let path = PathBuf::from(expanded);
    if path.is_absolute() { path } else { root.join(path) }
}

fn split_command_line(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in text.chars() {
        match quote {
            Some(active) => {
                if ch == active {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch.is_whitespace() {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                } else {
                    current.push(ch);
                }
            }
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

const WATCH_SKIPPED_DIRS: &[&str] = &[
    ".git", ".hg", ".svn", "target", "node_modules", "dist", "build", "bin", "obj", "out", ".venv", "venv",
    "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".next", ".nuxt", "coverage", "TestResults",
    ".nova", ".idea", ".vs",
];

fn collect_watch_files(root: &Path, files: &mut Vec<PathBuf>) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((directory, depth)) = stack.pop() {
        if depth > 24 || files.len() >= 20_000 {
            continue;
        }
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {
                    if name.starts_with('.') || WATCH_SKIPPED_DIRS.iter().any(|skip| skip.eq_ignore_ascii_case(&name)) {
                        continue;
                    }
                    stack.push((path, depth + 1));
                }
                Ok(metadata) if metadata.is_file() => files.push(path),
                _ => {}
            }
        }
    }
}
