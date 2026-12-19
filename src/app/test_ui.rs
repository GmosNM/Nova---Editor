use super::*;
use crate::debug::DebugState;
use crate::testing::{
    CoverageStatus, DiffLine, StackFrame, TestCase, TestFramework, TestResult, TestScope,
    TestStatus, TestSummary,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum TestDetailTab {
    #[default]
    Details,
    Output,
    Coverage,
}

impl TestDetailTab {
    const ALL: [TestDetailTab; 3] = [TestDetailTab::Details, TestDetailTab::Output, TestDetailTab::Coverage];

    fn label(self) -> &'static str {
        match self {
            Self::Details => "Details",
            Self::Output => "Output",
            Self::Coverage => "Coverage",
        }
    }
}

#[derive(Default)]
pub(super) struct TestUiState {
    pub(super) open: bool,
    pub(super) filter: String,
    pub(super) show_failed_only: bool,
    pub(super) detail_tab: TestDetailTab,
    pub(super) last_feedback: Option<String>,
}

enum TestAction {
    RunAll,
    RunFailed,
    RunScope(TestScope),
    RunTest(String),
    DebugScope(TestScope),
    OpenLocation(PathBuf, usize),
    OpenFrame(StackFrame),
    Select(String),
    SetWatch(bool),
    SetCoverage(bool),
    ExportJunit,
    Refresh,
    NextUncovered,
    SetTab(TestDetailTab),
}

#[allow(clippy::too_many_arguments)]
fn render_test_row(
    ui: &mut egui::Ui,
    test: &TestCase,
    result: Option<&TestResult>,
    selected: bool,
    palette: Palette,
    actions: &mut Vec<TestAction>,
) {
    let status = result.map(|result| result.status).unwrap_or(TestStatus::NotRun);
    let color = test_status_color(status, palette);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        if ui
            .selectable_label(
                selected,
                RichText::new(format!("{} {}", status.symbol(), test.short_name))
                    .monospace()
                    .size(11.0)
                    .color(if selected { palette.accent } else { color }),
            )
            .on_hover_text(format!(
                "{}\n{}:{} — {}",
                test.name,
                test.relative_file,
                test.line,
                status.label()
            ))
            .clicked()
        {
            actions.push(TestAction::Select(test.id.clone()));
        }
        if let Some(duration) = result.and_then(|result| result.duration_ms) {
            ui.label(
                RichText::new(format_failure_ms(duration))
                    .size(10.0)
                    .color(palette.muted),
            );
        }
        if ui
            .small_button("Run")
            .on_hover_text("Run this test")
            .clicked()
        {
            actions.push(TestAction::RunTest(test.id.clone()));
        }
        if ui
            .small_button("Debug")
            .on_hover_text("Debug this test")
            .clicked()
        {
            actions.push(TestAction::DebugScope(TestScope::Test(test.id.clone())));
        }
        if ui
            .small_button("Go")
            .on_hover_text("Open test source")
            .clicked()
        {
            actions.push(TestAction::OpenLocation(test.file.clone(), test.line));
        }
    });
}

fn test_status_color(status: TestStatus, palette: Palette) -> Color32 {
    match status {
        TestStatus::Passed => palette.insert,
        TestStatus::Failed | TestStatus::Errored => palette.error,
        TestStatus::Skipped => palette.warning,
        TestStatus::Running => palette.accent,
        TestStatus::NotRun => palette.muted,
    }
}

fn format_failure_ms(duration_ms: u64) -> String {
    if duration_ms < 1000 {
        format!("{duration_ms} ms")
    } else {
        format!("{:.2} s", duration_ms as f64 / 1000.0)
    }
}

fn coverage_color(status: CoverageStatus, palette: Palette) -> Color32 {
    match status {
        CoverageStatus::Covered => palette.insert,
        CoverageStatus::Uncovered => palette.error,
        CoverageStatus::Partial => palette.warning,
        CoverageStatus::None => palette.muted,
    }
}

impl EditorApp {
    pub(super) fn show_debug_status_button(&mut self, ui: &mut egui::Ui) {
        let active = self.debug.active();
        let label = match active {
            Some(session) if session.state == DebugState::Stopped => format!("Debug: {}", session.state.label()),
            Some(session) if session.state.active() => format!("Debug: {}", session.state.label()),
            Some(session) if session.state == DebugState::Error => "Debug: Crashed".to_owned(),
            _ => "Debug".to_owned(),
        };
        let color = match active.map(|session| session.state) {
            Some(DebugState::Stopped) => self.palette.warning,
            Some(DebugState::Running | DebugState::Starting) => self.palette.accent,
            Some(DebugState::Error) => self.palette.error,
            _ => self.palette.muted,
        };
        let hover = if let Some(session) = active {
            format!(
                "Debug session '{}' — {}\nClick to {} the debug sidebar",
                session.name,
                session.state.label(),
                if self.debug.sidebar_open { "hide" } else { "show" }
            )
        } else {
            "Debugger\nF5 start/continue · Shift+F5 stop · F11 step into · Shift+F11 step out\nClick to open the debug sidebar".to_owned()
        };
        if status_bar_button(
            ui,
            &label,
            StatusBarIcon::Dot(color),
            Some(color),
            true,
            &self.palette,
        )
        .on_hover_text(hover)
        .clicked()
        {
            self.debug.sidebar_open = !self.debug.sidebar_open;
        }
    }

    pub(super) fn show_test_status_buttons(&mut self, ui: &mut egui::Ui) {
        let summary = self.test_manager.summary();
        let running = self.test_manager.is_running();
        let label = if running {
            "Tests running".to_owned()
        } else if summary.total == 0 {
            "Tests".to_owned()
        } else if summary.failed + summary.errored > 0 {
            format!("Tests {}/{}", summary.passed, summary.total)
        } else {
            format!("Tests {}/{}", summary.passed + summary.skipped, summary.total)
        };
        let color = if running {
            self.palette.accent
        } else if summary.failed + summary.errored > 0 {
            self.palette.error
        } else if summary.total > 0 && summary.passed == summary.total {
            self.palette.insert
        } else {
            self.palette.muted
        };
        let watch_suffix = if self.test_manager.watch { " · watch" } else { "" };
        let hover = format!(
            "Test Explorer{watch_suffix}\nTotal: {}\nPassed: {}\nFailed: {}\nErrored: {}\nSkipped: {}\nNot run: {}\nClick to open Test Explorer",
            summary.total,
            summary.passed,
            summary.failed,
            summary.errored,
            summary.skipped,
            summary.not_run
        );
        if status_bar_button(
            ui,
            &label,
            StatusBarIcon::Dot(color),
            Some(color),
            true,
            &self.palette,
        )
        .on_hover_text(hover)
        .clicked()
        {
            self.test_ui.open = true;
            self.test_ui.detail_tab = TestDetailTab::Details;
        }
        if !self.test_manager.coverage.is_empty() {
            let coverage = self.test_manager.coverage_summary();
            let label = format!("Cov {:.0}%", coverage.line_percent());
            let hover = format!(
                "Coverage\nLine: {:.1}% ({}/{} lines, {} partial)\nBranch: {:.1}% ({}/{})\nClick to open the coverage view",
                coverage.line_percent(),
                coverage.lines_covered,
                coverage.lines_total,
                coverage.lines_partial,
                coverage.branch_percent(),
                coverage.branches_taken,
                coverage.branches_total
            );
            if status_bar_button(
                ui,
                &label,
                StatusBarIcon::Dot(self.palette.insert),
                Some(self.palette.insert),
                true,
                &self.palette,
            )
            .on_hover_text(hover)
            .clicked()
            {
                self.test_ui.open = true;
                self.test_ui.detail_tab = TestDetailTab::Coverage;
            }
        }
    }

    pub(super) fn show_test_explorer(&mut self, ctx: &egui::Context) {
        if !self.test_ui.open {
            return;
        }
        let palette = self.palette;
        let mut visible = self.test_ui.open;
        let mut actions: Vec<TestAction> = Vec::new();
        let manager = &self.test_manager;
        let ui_state = &mut self.test_ui;
        egui::Window::new("Test Explorer")
            .open(&mut visible)
            .collapsible(false)
            .default_size([980.0, 620.0])
            .min_size([720.0, 420.0])
            .show(ctx, |ui| {
                let summary: TestSummary = manager.summary();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!manager.is_running(), egui::Button::new("Run All"))
                        .clicked()
                    {
                        actions.push(TestAction::RunAll);
                    }
                    let failed_count = summary.failed + summary.errored;
                    if ui
                        .add_enabled(
                            !manager.is_running() && failed_count > 0,
                            egui::Button::new(format!("Rerun Failed ({failed_count})")),
                        )
                        .clicked()
                    {
                        actions.push(TestAction::RunFailed);
                    }
                    let mut watch = manager.watch;
                    if ui.checkbox(&mut watch, "Watch").on_hover_text("Rerun after workspace edits").changed() {
                        actions.push(TestAction::SetWatch(watch));
                    }
                    let mut coverage = manager.coverage_enabled;
                    if ui
                        .checkbox(&mut coverage, "Coverage")
                        .on_hover_text("Collect line and branch coverage")
                        .changed()
                    {
                        actions.push(TestAction::SetCoverage(coverage));
                    }
                    if ui.button("Export JUnit").clicked() {
                        actions.push(TestAction::ExportJunit);
                    }
                    if ui.button("Refresh").clicked() {
                        actions.push(TestAction::Refresh);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} tests · {} passed · {} failed · {} errored · {} skipped · {} not run",
                            summary.total,
                            summary.passed,
                            summary.failed,
                            summary.errored,
                            summary.skipped,
                            summary.not_run
                        ))
                        .size(11.0)
                        .color(if summary.failed + summary.errored > 0 {
                            palette.error
                        } else {
                            palette.muted
                        }),
                    );
                    if let Some(feedback) = manager.feedback.as_deref() {
                        ui.label(RichText::new(feedback).size(11.0).color(palette.muted));
                    }
                });
                ui.add_space(4.0);
                ui.separator();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(470.0, 500.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut ui_state.filter)
                                        .hint_text("Filter tests")
                                        .desired_width(280.0),
                                );
                                ui.checkbox(&mut ui_state.show_failed_only, "Failed only");
                            });
                            ui.add_space(2.0);
                            egui::ScrollArea::vertical()
                                .id_salt("test-explorer-tree")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let filter = ui_state.filter.trim().to_lowercase();
                                    let matches_filter = |test: &TestCase, result: Option<&TestResult>| {
                                        let status = result.map(|result| result.status).unwrap_or(TestStatus::NotRun);
                                        if ui_state.show_failed_only && !status.is_problem() {
                                            return false;
                                        }
                                        filter.is_empty()
                                            || test.name.to_lowercase().contains(&filter)
                                            || test.relative_file.to_lowercase().contains(&filter)
                                            || test.framework.label().to_lowercase().contains(&filter)
                                    };
                                    if manager.tests.is_empty() {
                                        ui.label(
                                            RichText::new("No tests detected in this workspace. Add tests or configure custom test suites in .nova/settings.json.")
                                                .size(11.5)
                                                .color(palette.muted),
                                        );
                                    }
                                    for framework in TestFramework::ALL {
                                        let framework_tests: Vec<&TestCase> = manager
                                            .tests
                                            .iter()
                                            .filter(|test| test.framework == framework)
                                            .collect();
                                        if framework_tests.is_empty() {
                                            continue;
                                        }
                                        egui::CollapsingHeader::new(
                                            RichText::new(format!(
                                                "{} ({})",
                                                framework.label(),
                                                framework_tests.len()
                                            ))
                                            .strong()
                                            .size(12.0)
                                            .color(palette.text),
                                        )
                                        .id_salt(("test-framework", framework.id()))
                                        .default_open(true)
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.add_space(8.0);
                                                if ui.small_button("Run framework").clicked() {
                                                    actions.push(TestAction::RunScope(TestScope::Framework(framework)));
                                                }
                                                if ui.small_button("Debug framework").clicked() {
                                                    actions.push(TestAction::DebugScope(TestScope::Framework(framework)));
                                                }
                                            });
                                            let mut files: Vec<&str> = framework_tests
                                                .iter()
                                                .map(|test| test.relative_file.as_str())
                                                .collect();
                                            files.sort_unstable();
                                            files.dedup();
                                            for relative in files {
                                                let file_tests: Vec<&TestCase> = framework_tests
                                                    .iter()
                                                    .copied()
                                                    .filter(|test| test.relative_file == relative)
                                                    .collect();
                                                let Some(first) = file_tests.first() else {
                                                    continue;
                                                };
                                                let visible_tests: Vec<&TestCase> = file_tests
                                                    .iter()
                                                    .copied()
                                                    .filter(|test| matches_filter(test, manager.result_for(&test.id)))
                                                    .collect();
                                                if visible_tests.is_empty() && (!filter.is_empty() || ui_state.show_failed_only) {
                                                    continue;
                                                }
                                                egui::CollapsingHeader::new(
                                                    RichText::new(format!(
                                                        "{} ({})",
                                                        relative,
                                                        file_tests.len()
                                                    ))
                                                    .size(11.5)
                                                    .color(palette.accent),
                                                )
                                                .id_salt(("test-file", framework.id(), relative))
                                                .default_open(true)
                                                .show(ui, |ui| {
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.add_space(8.0);
                                                        if ui.small_button("Run file").clicked() {
                                                            actions.push(TestAction::RunScope(TestScope::File(
                                                                first.file.clone(),
                                                            )));
                                                        }
                                                        if ui.small_button("Debug file").clicked() {
                                                            actions.push(TestAction::DebugScope(TestScope::File(
                                                                first.file.clone(),
                                                            )));
                                                        }
                                                        if let Some(folder) = first.file.parent() {
                                                            if ui.small_button("Run folder").clicked() {
                                                                actions.push(TestAction::RunScope(TestScope::Folder(
                                                                    folder.to_path_buf(),
                                                                )));
                                                            }
                                                            if ui.small_button("Debug folder").clicked() {
                                                                actions.push(TestAction::DebugScope(TestScope::Folder(
                                                                    folder.to_path_buf(),
                                                                )));
                                                            }
                                                        }
                                                    });
                                                    let mut suites: Vec<&str> = visible_tests
                                                        .iter()
                                                        .map(|test| test.suite.as_str())
                                                        .collect();
                                                    suites.sort_unstable();
                                                    suites.dedup();
                                                    for suite in suites {
                                                        let suite_tests: Vec<&TestCase> = visible_tests
                                                            .iter()
                                                            .copied()
                                                            .filter(|test| test.suite == suite)
                                                            .collect();
                                                        let suite_label = if suite.is_empty() {
                                                            relative.to_string()
                                                        } else {
                                                            suite.to_string()
                                                        };
                                                        egui::CollapsingHeader::new(
                                                            RichText::new(format!(
                                                                "{} ({})",
                                                                suite_label,
                                                                suite_tests.len()
                                                            ))
                                                            .size(11.0)
                                                            .color(palette.muted),
                                                        )
                                                        .id_salt(("test-suite", framework.id(), relative, suite))
                                                        .default_open(true)
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                ui.add_space(16.0);
                                                                let run_enabled = !suite.is_empty();
                                                                if ui
                                                                    .add_enabled(run_enabled, egui::Button::new("Run suite").small())
                                                                    .clicked()
                                                                {
                                                                    actions.push(TestAction::RunScope(TestScope::Suite {
                                                                        framework,
                                                                        suite: suite.to_string(),
                                                                    }));
                                                                }
                                                                if ui
                                                                    .add_enabled(run_enabled, egui::Button::new("Debug suite").small())
                                                                    .clicked()
                                                                {
                                                                    actions.push(TestAction::DebugScope(TestScope::Suite {
                                                                        framework,
                                                                        suite: suite.to_string(),
                                                                    }));
                                                                }
                                                            });
                                                            for test in suite_tests {
                                                                let result = manager.result_for(&test.id);
                                                                render_test_row(
                                                                    ui,
                                                                    test,
                                                                    result,
                                                                    manager.selected_test.as_deref() == Some(test.id.as_str()),
                                                                    palette,
                                                                    &mut actions,
                                                                );
                                                            }
                                                        });
                                                    }
                                                });
                                            }
                                        });
                                    }
                                });
                        },
                    );
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            for tab in TestDetailTab::ALL {
                                let selected = ui_state.detail_tab == tab;
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(tab.label())
                                            .size(11.5)
                                            .color(if selected { palette.accent } else { palette.muted }),
                                    )
                                    .clicked()
                                {
                                    actions.push(TestAction::SetTab(tab));
                                }
                            }
                        });
                        ui.separator();
                        match ui_state.detail_tab {
                            TestDetailTab::Details => {
                                render_test_details(
                                    ui,
                                    manager,
                                    palette,
                                    &mut actions,
                                );
                            }
                            TestDetailTab::Output => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Test output")
                                            .strong()
                                            .size(11.5)
                                            .color(palette.text),
                                    );
                                });
                                egui::ScrollArea::both()
                                    .id_salt("test-output-view")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        if manager.output.trim().is_empty() {
                                            ui.label(
                                                RichText::new("Run tests to see command output here.")
                                                    .size(11.5)
                                                    .color(palette.muted),
                                            );
                                        } else {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&manager.output)
                                                        .monospace()
                                                        .size(10.5)
                                                        .color(palette.text),
                                                )
                                                .extend(),
                                            );
                                        }
                                    });
                            }
                            TestDetailTab::Coverage => {
                                render_coverage_view(ui, manager, palette, &mut actions);
                            }
                        }
                    });
                });
            });
        self.test_ui.open = visible;
        for action in actions {
            self.apply_test_action(action);
        }
    }

    fn apply_test_action(&mut self, action: TestAction) {
        match action {
            TestAction::RunAll => self.test_run_scope(TestScope::All),
            TestAction::RunFailed => self.test_run_scope(TestScope::Failed),
            TestAction::RunScope(scope) => self.test_run_scope(scope),
            TestAction::RunTest(id) => {
                if self.ensure_workspace_trusted("project tasks and debug commands") {
                    self.test_manager.selected_test = Some(id.clone());
                    self.test_manager.run_test(&id);
                    self.test_ui.open = true;
                }
            }
            TestAction::DebugScope(scope) => self.test_debug_scope(scope),
            TestAction::OpenLocation(path, line) => {
                let _ = self.open_problem_location(path, line.saturating_sub(1) as u32, 0);
            }
            TestAction::OpenFrame(frame) => {
                if let (Some(path), Some(line)) = (frame.file, frame.line) {
                    let _ = self.open_problem_location(path, line.saturating_sub(1) as u32, 0);
                }
            }
            TestAction::Select(id) => {
                self.test_manager.selected_test = Some(id);
                self.test_ui.detail_tab = TestDetailTab::Details;
            }
            TestAction::SetWatch(enabled) => {
                self.test_manager.set_watch(enabled);
                self.status = format!("Test watch mode {}", if enabled { "on" } else { "off" });
            }
            TestAction::SetCoverage(enabled) => {
                self.test_manager.set_coverage_enabled(enabled);
                self.status = format!("Test coverage {}", if enabled { "on" } else { "off" });
            }
            TestAction::ExportJunit => self.test_export_junit(),
            TestAction::Refresh => {
                self.test_manager.refresh();
                if let Some(feedback) = self.test_manager.feedback.clone() {
                    self.status = feedback;
                }
                self.test_ui.open = true;
            }
            TestAction::NextUncovered => self.test_next_uncovered(),
            TestAction::SetTab(tab) => self.test_ui.detail_tab = tab,
        }
    }

    pub(super) fn test_run_scope(&mut self, scope: TestScope) {
        if !self.ensure_workspace_trusted("project tasks and debug commands") {
            return;
        }
        self.test_manager.run_scope(scope);
        if let Some(feedback) = self.test_manager.feedback.clone() {
            self.status = feedback;
        }
    }

    pub(super) fn test_open_explorer(&mut self) {
        self.test_ui.open = true;
        self.test_ui.detail_tab = TestDetailTab::Details;
    }

    pub(super) fn test_has_test_at_line(&self, path: &Path, line: usize) -> bool {
        self.test_manager
            .tests
            .iter()
            .any(|test| test.line == line && crate::debug::same_path(&test.file, path))
    }

    pub(super) fn test_gutter_click(&mut self, path: &Path, row: usize, debug: bool) {
        let line = row + 1;
        let Some(test) = self
            .test_manager
            .tests
            .iter()
            .find(|test| test.line == line && crate::debug::same_path(&test.file, path))
            .cloned()
        else {
            self.status = "No test starts at this line".to_owned();
            return;
        };
        self.test_ui.open = true;
        if debug {
            self.test_debug_scope(TestScope::Test(test.id));
        } else {
            self.test_run_scope(TestScope::Test(test.id));
        }
    }

    pub(super) fn test_run_all(&mut self) {
        self.test_ui.open = true;
        self.test_run_scope(TestScope::All);
    }

    pub(super) fn test_rerun_failed(&mut self) {
        self.test_ui.open = true;
        self.test_run_scope(TestScope::Failed);
    }

    pub(super) fn test_run_current_file(&mut self) {
        let Some(path) = self.file.clone() else {
            self.status = "Open a test file first".to_owned();
            return;
        };
        self.test_run_scope(TestScope::File(path));
    }

    pub(super) fn test_debug_scope(&mut self, scope: TestScope) {
        if !self.ensure_workspace_trusted("project tasks and debug commands") {
            return;
        }
        match self.test_manager.debug_configuration(&scope) {
            Some(config) => self.start_debug_configuration(config),
            None => {
                self.status = format!("No debug configuration for {}", scope.label());
            }
        }
    }

    pub(super) fn test_debug_selected_or_current(&mut self) {
        if let Some(id) = self.test_manager.selected_test.clone() {
            self.test_debug_scope(TestScope::Test(id));
        } else if let Some(path) = self.file.clone() {
            self.test_debug_scope(TestScope::File(path));
        } else {
            self.test_debug_scope(TestScope::All);
        }
    }

    pub(super) fn test_export_junit(&mut self) {
        let Some(root) = self.root_dir() else {
            self.status = "Open a workspace folder before exporting JUnit results".to_owned();
            return;
        };
        let path = root.join(".nova").join("test-results.xml");
        match self.test_manager.export_junit(&path) {
            Ok(()) => {
                self.status = format!("Exported JUnit results to {}", path.display());
                self.test_manager.feedback = Some(format!("Exported {}", path.display()));
            }
            Err(error) => {
                self.status = format!("JUnit export failed: {error}");
                self.test_manager.feedback = Some(format!("Export failed: {error}"));
            }
        }
    }

    fn root_dir(&self) -> Option<PathBuf> {
        self.workspace.root().map(Path::to_path_buf)
    }

    pub(super) fn test_next_uncovered(&mut self) {
        let Some(path) = self.file.clone() else {
            self.status = "Open a source file to navigate coverage".to_owned();
            return;
        };
        if self.test_manager.coverage.is_empty() {
            self.status = "No coverage data yet: enable Coverage and run tests".to_owned();
            return;
        }
        match self.test_manager.next_uncovered(&path, self.row + 1) {
            Some((target, line)) => {
                let _ = self.open_problem_location(target, line.saturating_sub(1) as u32, 0);
            }
            None => self.status = "No uncovered lines found".to_owned(),
        }
    }

    pub(super) fn test_toggle_watch(&mut self) {
        let next = !self.test_manager.watch;
        self.test_manager.set_watch(next);
        self.status = format!("Test watch mode {}", if next { "on" } else { "off" });
    }

    pub(super) fn test_toggle_coverage(&mut self) {
        let next = !self.test_manager.coverage_enabled;
        self.test_manager.set_coverage_enabled(next);
        self.status = format!("Test coverage {}", if next { "on" } else { "off" });
    }

}

fn render_test_details(
    ui: &mut egui::Ui,
    manager: &crate::testing::TestManager,
    palette: Palette,
    actions: &mut Vec<TestAction>,
) {
    let Some(selected_id) = manager.selected_test.as_deref() else {
        ui.label(
            RichText::new("Select a test to inspect its status, failure diff, stack frames and output. Use Run All to start a test run.")
                .size(11.5)
                .color(palette.muted),
        );
        return;
    };
    let Some(test) = manager.tests.iter().find(|test| test.id == selected_id) else {
        ui.label(RichText::new("Selected test is no longer in the workspace.").color(palette.muted));
        return;
    };
    let result = manager.result_for(selected_id);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(&test.name)
                .strong()
                .monospace()
                .size(12.5)
                .color(palette.text),
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!(
                "{} · {}:{}",
                test.framework.label(),
                test.relative_file,
                test.line
            ))
            .size(11.0)
            .color(palette.muted),
        );
        if let Some(result) = result {
            ui.label(
                RichText::new(result.status.label())
                    .strong()
                    .size(11.0)
                    .color(test_status_color(result.status, palette)),
            );
            if let Some(duration) = result.duration_ms {
                ui.label(
                    RichText::new(format_failure_ms(duration))
                        .size(11.0)
                        .color(palette.muted),
                );
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Run test").clicked() {
            actions.push(TestAction::RunTest(test.id.clone()));
        }
        if ui.button("Debug test").clicked() {
            actions.push(TestAction::DebugScope(TestScope::Test(test.id.clone())));
        }
        if ui.button("Run file").clicked() {
            actions.push(TestAction::RunScope(TestScope::File(test.file.clone())));
        }
        if ui.button("Debug file").clicked() {
            actions.push(TestAction::DebugScope(TestScope::File(test.file.clone())));
        }
        if ui.button("Go to source").clicked() {
            actions.push(TestAction::OpenLocation(test.file.clone(), test.line));
        }
    });
    ui.separator();
    let Some(result) = result else {
        ui.label(RichText::new("Not run yet.").size(11.5).color(palette.muted));
        return;
    };
    egui::ScrollArea::vertical()
        .id_salt("test-details")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(message) = result.message.as_deref().filter(|message| !message.trim().is_empty()) {
                ui.label(
                    RichText::new(message)
                        .monospace()
                        .size(11.0)
                        .color(if result.status.is_problem() { palette.error } else { palette.muted }),
                );
                ui.add_space(4.0);
            }
            if let Some(failure) = result.failure.as_ref() {
                if let Some(message) = failure.message.as_deref().filter(|message| !message.trim().is_empty()) {
                    ui.label(
                        RichText::new(message)
                            .strong()
                            .size(11.5)
                            .color(palette.error),
                    );
                }
                if !failure.diff.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Expected / actual diff")
                            .strong()
                            .size(11.0)
                            .color(palette.text),
                    );
                    egui::Frame::NONE
                        .fill(palette.bg)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            for row in &failure.diff {
                                let color = match row {
                                    DiffLine::Equal(_) => palette.muted,
                                    DiffLine::Delete(_) => palette.error,
                                    DiffLine::Insert(_) => palette.insert,
                                };
                                ui.label(
                                    RichText::new(format!("{} {}", row.marker(), row.text()))
                                        .monospace()
                                        .size(11.0)
                                        .color(color),
                                );
                            }
                        });
                } else if failure.expected.is_some() || failure.actual.is_some() {
                    egui::Frame::NONE
                        .fill(palette.bg)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            if let Some(expected) = failure.expected.as_deref() {
                                ui.label(RichText::new(format!("- {expected}")).monospace().size(11.0).color(palette.error));
                            }
                            if let Some(actual) = failure.actual.as_deref() {
                                ui.label(RichText::new(format!("+ {actual}")).monospace().size(11.0).color(palette.insert));
                            }
                        });
                }
            }
            if !result.stack_frames.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Stack trace")
                        .strong()
                        .size(11.0)
                        .color(palette.text),
                );
                for frame in &result.stack_frames {
                    let clickable = frame.file.is_some() && frame.line.is_some();
                    let label = frame.label();
                    if clickable {
                        if ui.link(RichText::new(&label).monospace().size(11.0)).clicked() {
                            actions.push(TestAction::OpenFrame(frame.clone()));
                        }
                    } else {
                        ui.label(RichText::new(label).monospace().size(11.0).color(palette.muted));
                    }
                }
            }
            if let Some(output) = result.output.as_deref().filter(|output| !output.trim().is_empty()) {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Captured output")
                        .strong()
                        .size(11.0)
                        .color(palette.text),
                );
                ui.label(
                    RichText::new(output)
                        .monospace()
                        .size(10.5)
                        .color(palette.muted),
                );
            }
        });
}

fn render_coverage_view(
    ui: &mut egui::Ui,
    manager: &crate::testing::TestManager,
    palette: Palette,
    actions: &mut Vec<TestAction>,
) {
    let summary = manager.coverage_summary();
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!(
                "Lines {:.1}% ({}/{} · {} partial) · Branches {:.1}% ({}/{})",
                summary.line_percent(),
                summary.lines_covered,
                summary.lines_total,
                summary.lines_partial,
                summary.branch_percent(),
                summary.branches_taken,
                summary.branches_total,
            ))
            .size(11.5)
            .color(palette.text),
        );
        if ui
            .button("Next uncovered")
            .on_hover_text("Jump to the next uncovered line")
            .clicked()
        {
            actions.push(TestAction::NextUncovered);
        }
    });
    if manager.coverage.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("No coverage report yet. Enable Coverage and run tests. LCOV, Go coverprofile and stdout coverage formats are supported.")
                .size(11.5)
                .color(palette.muted),
        );
        return;
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Covered")
            .size(10.5)
            .color(palette.insert),
    );
    ui.separator();
    egui::ScrollArea::both()
        .id_salt("test-coverage-files")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (path, file) in &manager.coverage.files {
                let uncovered = file.uncovered_lines();
                let partial = file.partial_lines();
                let covered = file
                    .lines
                    .values()
                    .filter(|line| line.status() == CoverageStatus::Covered)
                    .count();
                egui::CollapsingHeader::new(
                    RichText::new(format!(
                        "{}  ✓{} ◐{} ✕{}",
                        path.display(),
                        covered,
                        partial.len(),
                        uncovered.len()
                    ))
                    .monospace()
                    .size(10.8)
                    .color(if uncovered.is_empty() && partial.is_empty() {
                        palette.insert
                    } else {
                        palette.warning
                    }),
                )
                .id_salt(("coverage-file", path.to_string_lossy().to_string()))
                .default_open(false)
                .show(ui, |ui| {
                    for (line_number, line) in &file.lines {
                        let status = line.status();
                        let label = format!(
                            "{:>5}  {}  hits {}  {}",
                            line_number,
                            match status {
                                CoverageStatus::Covered => "covered",
                                CoverageStatus::Partial => "partial",
                                CoverageStatus::Uncovered => "uncovered",
                                CoverageStatus::None => "none",
                            },
                            line.hits,
                            line.branches
                                .iter()
                                .map(|branch| format!(
                                    "{}:{}",
                                    branch.branch,
                                    if branch.taken { "taken" } else { "not-taken" }
                                ))
                                .collect::<Vec<_>>()
                                .join(" ")
                        );
                        let color = coverage_color(status, palette);
                        if ui
                            .link(RichText::new(label).monospace().size(10.5).color(color))
                            .clicked()
                        {
                            actions.push(TestAction::OpenLocation(path.clone(), *line_number));
                        }
                    }
                });
            }
        });
}
