use super::*;
use super::task_runner::*;
use crate::settings::{self, RunConfiguration, TaskDefinition};
use crate::tasks::{
    ProblemMatcherEngine, TaskDiagnostic, TaskRunStatus, TaskVariableContext, TerminalShellName,
    build_run_configurations, build_task_process, detect_tasks, task_dependency_chain,
    task_input_map,
};
use crate::terminal::TerminalTaskSpec;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

impl EditorApp {
    pub(super) fn task_all_tasks(&mut self) -> Vec<TaskDefinition> {
        let root = self.workspace.root().map(Path::to_path_buf);
        self.task_center.refresh_detected(root.as_deref());
        let mut tasks = self.workspace_settings.tasks.clone();
        for task in &self.task_center.detected {
            if task.is_complete()
                && !tasks
                    .iter()
                    .any(|existing| existing.name.eq_ignore_ascii_case(&task.name))
            {
                tasks.push(task.clone());
            }
        }
        for task_spec in self.extensions.js_tasks() {
            let task = TaskDefinition {
                name: task_spec.name,
                command: task_spec.command,
                args: task_spec.args,
                cwd: task_spec.cwd,
                env: task_spec.env,
                shell: String::new(),
                group: task_spec.group,
                problem_matcher: task_spec.problem_matcher,
                depends_on: task_spec.depends_on,
                background: task_spec.background,
            };
            if task.is_complete()
                && !tasks
                    .iter()
                    .any(|existing| existing.name.eq_ignore_ascii_case(&task.name))
            {
                tasks.push(task);
            }
        }
        for (_, provider) in self.extensions.task_providers(self.workspace_trusted()) {
            for contribution in &provider.tasks {
                let task = TaskDefinition {
                    name: contribution.name.clone(),
                    command: contribution.command.clone(),
                    args: contribution.args.clone(),
                    cwd: contribution.cwd.clone(),
                    group: contribution.group.clone(),
                    problem_matcher: contribution.problem_matcher.clone(),
                    depends_on: contribution.depends_on.clone(),
                    background: contribution.background,
                    ..TaskDefinition::default()
                };
                if task.is_complete()
                    && !tasks
                        .iter()
                        .any(|existing| existing.name.eq_ignore_ascii_case(&task.name))
                {
                    tasks.push(task);
                }
            }
        }
        tasks
    }

    pub(super) fn task_run_configurations(&mut self, tasks: &[TaskDefinition]) -> Vec<RunConfiguration> {
        let mut configurations = self.workspace_settings.run_configurations.clone();
        for configuration in build_run_configurations(tasks) {
            if !configurations
                .iter()
                .any(|existing| existing.name.eq_ignore_ascii_case(&configuration.name))
            {
                configurations.push(configuration);
            }
        }
        configurations
    }

    pub(super) fn task_task_source(&self, name: &str) -> &'static str {
        if self
            .workspace_settings
            .tasks
            .iter()
            .any(|task| task.name.eq_ignore_ascii_case(name))
        {
            "Workspace"
        } else if self
            .extensions
            .task_providers(self.workspace_trusted())
            .iter()
            .flat_map(|(_, provider)| provider.tasks.iter())
            .any(|task| task.name.eq_ignore_ascii_case(name))
        {
            "Extension"
        } else {
            "Detected"
        }
    }

    pub(super) fn task_command_shell(&self) -> TerminalShellName {
        TerminalShellName::from_terminal(self.config.terminal.shell)
    }

    pub(super) fn task_variable_context(
        &self,
        inputs: BTreeMap<String, String>,
    ) -> TaskVariableContext {
        let root = self
            .workspace
            .root()
            .map(Path::to_path_buf)
            .or_else(|| {
                self.file
                    .as_ref()
                    .and_then(|file| file.parent().map(Path::to_path_buf))
            })
            .unwrap_or_else(|| env::current_dir().unwrap_or_default());
        TaskVariableContext {
            workspace_root: root,
            active_file: self.file.clone(),
            inputs,
        }
    }

    fn task_auto_save(&mut self) -> bool {
        if !self.config.tasks.auto_save_before_tasks {
            return true;
        }
        let previous = self.tabs.active_index();
        let dirty: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(_, document)| document.modified && document.file.is_some())
            .map(|(index, _)| index)
            .collect();
        for index in dirty {
            let Some(path) = self
                .tabs
                .iter()
                .find(|(candidate, _)| *candidate == index)
                .and_then(|(_, document)| document.file.clone())
            else {
                continue;
            };
            if !self.switch_active_tab(index) {
                continue;
            }
            if !self.save_to_path_with_format(path, true) {
                if previous != index {
                    self.switch_active_tab(previous);
                    self.reset_search_for_active_document();
                }
                return false;
            }
        }
        if previous != self.tabs.active_index() {
            self.switch_active_tab(previous);
            self.reset_search_for_active_document();
        }
        true
    }

    pub(super) fn task_open_task_center(&mut self, tab: TaskCenterTab) {
        self.task_center.task_center_open = true;
        self.task_center.task_tab = tab;
        self.task_center.task_feedback = None;
        self.task_clear_task_completion_seen();
    }

    pub(super) fn task_clear_task_completion_seen(&mut self) {
        if self.task_center.task_center_open && self.task_center.task_tab == TaskCenterTab::Output {
            self.task_center.runner.unread_completions = 0;
        }
    }

    pub(super) fn task_focus_task_output(&mut self) {
        self.task_center.task_center_open = true;
        self.task_center.task_tab = TaskCenterTab::Output;
        self.task_clear_task_completion_seen();
    }

    pub(super) fn task_run_extension_task(&mut self, task: TaskDefinition) {
        if !self.ensure_workspace_trusted("extension tasks") {
            return;
        }
        let context = self.task_variable_context(BTreeMap::new());
        if let Err(error) = self.task_start_sequence(vec![task], context, None) {
            self.task_report_error(error);
        }
    }

    pub(super) fn task_start_task_by_name(&mut self, name: &str) {
        if !self.ensure_workspace_trusted("project tasks") {
            return;
        }
        let tasks = self.task_all_tasks();
        let sequence = match task_dependency_chain(&tasks, name) {
            Ok(chain) => chain.into_iter().cloned().collect::<Vec<_>>(),
            Err(error) => {
                self.task_report_error(error);
                return;
            }
        };
        let context = self.task_variable_context(BTreeMap::new());
        if let Err(error) = self.task_start_sequence(sequence, context, None) {
            self.task_report_error(error);
        }
    }

    pub(super) fn task_start_configuration_prompt(&mut self, configuration: RunConfiguration) {
        if !self.ensure_workspace_trusted("project tasks") {
            return;
        }
        if configuration.inputs.is_empty() {
            self.task_start_configuration(configuration, HashMap::new());
        } else {
            self.task_center.input_prompt = Some(TaskInputPrompt::new(configuration));
            self.task_center.task_feedback = None;
        }
    }

    pub(super) fn task_submit_input_prompt(&mut self) {
        let Some(prompt) = self.task_center.input_prompt.take() else {
            return;
        };
        let configuration = prompt.configuration;
        let values = prompt.values;
        self.task_start_configuration(configuration, values);
    }

    pub(super) fn task_start_configuration(
        &mut self,
        configuration: RunConfiguration,
        values: HashMap<String, String>,
    ) {
        if !self.ensure_workspace_trusted("project tasks") {
            return;
        }
        let tasks = self.task_all_tasks();
        let Some(target) = tasks
            .iter()
            .find(|task| task.name.eq_ignore_ascii_case(configuration.task.trim()))
            .cloned()
        else {
            self.task_report_error(format!(
                "Run configuration '{}' references unknown task '{}'",
                configuration.name, configuration.task
            ));
            return;
        };
        let mut sequence: Vec<TaskDefinition> = Vec::new();
        let mut push_chain = |name: &str| -> Result<(), String> {
            for task in task_dependency_chain(&tasks, name)? {
                if !sequence
                    .iter()
                    .any(|existing| existing.name.eq_ignore_ascii_case(&task.name))
                {
                    sequence.push(task.clone());
                }
            }
            Ok(())
        };
        if !configuration.pre_launch_task.trim().is_empty() {
            if let Err(error) = push_chain(configuration.pre_launch_task.trim()) {
                self.task_report_error(error);
                return;
            }
        }
        if let Err(error) = push_chain(&target.name) {
            self.task_report_error(error);
            return;
        }
        for task in &mut sequence {
            if !configuration.cwd.trim().is_empty() {
                task.cwd = configuration.cwd.clone();
            }
            for (key, value) in &configuration.env {
                task.env.insert(key.clone(), value.clone());
            }
        }
        let inputs = task_input_map(&configuration, &values);
        let context = self.task_variable_context(inputs);
        let config_name = Some(configuration.name.clone());
        if let Err(error) = self.task_start_sequence(sequence, context, config_name) {
            self.task_report_error(error);
            return;
        }
        self.task_center.runner.last_configuration = Some((configuration, values));
    }

    fn task_start_sequence(
        &mut self,
        sequence: Vec<TaskDefinition>,
        context: TaskVariableContext,
        config_name: Option<String>,
    ) -> Result<(), String> {
        let mut sequence = VecDeque::from(sequence);
        let Some(first) = sequence.pop_front() else {
            return Err("Task sequence is empty".into());
        };
        if !self.task_auto_save() {
            return Err(self.status.clone());
        }
        self.task_spawn_run(first, sequence, context, config_name)?;
        Ok(())
    }

    fn task_spawn_run(
        &mut self,
        task: TaskDefinition,
        pending_tasks: VecDeque<TaskDefinition>,
        context: TaskVariableContext,
        config_name: Option<String>,
    ) -> Result<u64, String> {
        let default_shell = self.task_command_shell();
        let spec = build_task_process(&task, default_shell, &context, &BTreeMap::new())?;
        let command_line = spec.display_command();
        if !self.config.tasks.allows_command(&command_line) {
            return Err(format!(
                "Command '{command_line}' is not allowed by tasks.allowed_commands"
            ));
        }
        let cwd = spec.cwd.clone();
        let shell_label = if task.shell.trim().is_empty() {
            self.config.terminal.shell.short_label().to_owned()
        } else {
            task.shell.trim().to_owned()
        };
        let matcher = ProblemMatcherEngine::new(&task.problem_matcher);
        let matcher_name = matcher.matcher_name().to_owned();
        let terminal_session = self
            .terminal
            .start_task_session(TerminalTaskSpec {
                title: task.name.clone(),
                shell_label,
                directory: cwd.clone(),
                command_line: spec.terminal_command_line(),
                env: spec.env,
            })
            .map_err(|error| format!("Could not start task: {error}"))?;
        let id = self.task_center.runner.next_id;
        self.task_center.runner.next_id += 1;
        let name = task.name.clone();
        let run = TaskRun {
            id,
            name: name.clone(),
            command_line,
            cwd,
            is_background: task.background,
            task,
            status: TaskRunStatus::Running,
            output: String::new(),
            diagnostics: Vec::new(),
            matcher_name,
            terminal_session: Some(terminal_session),
            started: Instant::now(),
            duration_ms: 0,
            started_unix: unix_now(),
            stop_requested: false,
            config_name,
            context,
            pending_tasks,
            matcher,
            pending_line: String::new(),
        };
        self.task_center.runner.runs.push(run);
        self.task_center.runner.active_run = Some(id);
        self.task_center.selected_run = Some(id);
        self.task_center.runner.last_task_name = Some(name.clone());
        self.status = format!("Task {name} started");
        self.task_center.task_feedback = Some(format!("Started {name}"));
        Ok(id)
    }

    fn task_report_error(&mut self, error: String) {
        self.status = format!("Task: {error}");
        self.task_center.task_feedback = Some(error);
    }

    pub(super) fn task_stop_run(&mut self, id: u64) {
        let Some(run) = self.task_center.runner.runs.iter_mut().find(|run| run.id == id) else {
            return;
        };
        if !run.status.is_running() {
            return;
        }
        run.stop_requested = true;
        let session_id = run.terminal_session;
        let name = run.name.clone();
        if let Some(session_id) = session_id {
            self.terminal.stop_task_session(session_id);
        }
        self.status = format!("Stopping {name}");
    }

    pub(super) fn task_stop_all_runs(&mut self) {
        let ids: Vec<u64> = self
            .task_center
            .runner
            .runs
            .iter()
            .filter(|run| run.status.is_running())
            .map(|run| run.id)
            .collect();
        let count = ids.len();
        for id in ids {
            self.task_stop_run(id);
        }
        if count > 0 {
            self.status = format!("Stopping {count} running task(s)");
        } else {
            self.status = "No tasks are running".to_owned();
        }
    }

    pub(super) fn task_restart_run(&mut self, id: u64) {
        let Some(run) = self.task_center.runner.runs.iter().find(|run| run.id == id) else {
            return;
        };
        let task = run.task.clone();
        let context = run.context.clone();
        let config_name = run.config_name.clone();
        let pending = run.pending_tasks.clone();
        self.task_stop_run(id);
        if let Err(error) = self.task_spawn_run(task, pending, context, config_name) {
            self.task_report_error(error);
        } else if let Some(new_id) = self.task_center.runner.active_run {
            self.task_center.selected_run = Some(new_id);
            self.task_center.task_tab = TaskCenterTab::Output;
        }
    }

    pub(super) fn task_rerun_last_task(&mut self) {
        if let Some((configuration, values)) = self.task_center.runner.last_configuration.clone() {
            self.task_start_configuration(configuration, values);
            return;
        }
        let name = self
            .task_center
            .runner
            .last_task_name
            .clone()
            .or_else(|| self.task_center.history.first().map(|entry| entry.name.clone()));
        match name {
            Some(name) => self.task_start_task_by_name(&name),
            None => {
                self.task_center.task_center_open = true;
                self.task_center.task_tab = TaskCenterTab::Tasks;
                self.status = "No task has been run yet".to_owned();
            }
        }
    }

    pub(super) fn task_rerun_history(&mut self, index: usize) {
        let Some(entry) = self.task_center.history.get(index).cloned() else {
            return;
        };
        self.task_start_task_by_name(&entry.name);
    }

    pub(super) fn task_open_diagnostic(&mut self, diagnostic: TaskDiagnostic) {
        let path = if diagnostic.path.is_absolute() {
            diagnostic.path.clone()
        } else {
            let root = self
                .workspace
                .root()
                .map(Path::to_path_buf)
                .or_else(|| self.file.as_ref().and_then(|file| file.parent().map(Path::to_path_buf)))
                .unwrap_or_default();
            root.join(&diagnostic.path)
        };
        if !path.is_file() {
            self.status = format!("Task diagnostic file not found: {}", path.display());
            return;
        }
        let same_file = self.file.as_deref() == Some(path.as_path());
        if !same_file {
            self.store_active_syntax_state();
            let result = self.tabs.open_path(path.clone());
            self.load_active_syntax_state();
            if let Err(error) = result {
                self.status = format!("Could not open diagnostic: {error}");
                return;
            }
            self.adopt_active_tab_in_split();
            self.lsp_document_sync_needed = true;
        }
        let row = diagnostic.line.saturating_sub(1);
        self.row = row.min(self.lines.len().saturating_sub(1));
        let column = diagnostic.column.saturating_sub(1);
        self.col = column.min(self.lines.get(self.row).map(String::len).unwrap_or(0));
        self.selection_anchor = None;
        self.clamp_cursor();
        self.cursor_follow_pending = true;
        self.editor_focus_pending = true;
        self.focus_initialized = false;
        self.status = format!(
            "{}:{}:{} {} — {}",
            path.display(),
            diagnostic.line,
            diagnostic.column,
            diagnostic.severity.label(),
            diagnostic.message
        );
    }

    pub(super) fn task_edit_task(&mut self, index: Option<usize>, task: TaskDefinition) {
        self.task_center.task_editor = Some(TaskEditorState::new(index, task));
    }

    pub(super) fn task_save_task_editor(&mut self) {
        let Some(editor) = self.task_center.task_editor.as_ref() else {
            return;
        };
        let task = match editor.to_task() {
            Ok(task) => task,
            Err(error) => {
                if let Some(editor) = self.task_center.task_editor.as_mut() {
                    editor.error = Some(error);
                }
                return;
            }
        };
        let index = editor.index;
        let mut configured = self.workspace_settings.tasks.clone();
        if let Some(index) = index {
            if index >= configured.len() {
                return;
            }
            configured[index] = task;
        } else {
            configured.push(task);
        }
        if let Some(duplicate) = configured.iter().enumerate().find_map(|(idx, candidate)| {
            let earlier = configured
                .iter()
                .take(idx)
                .any(|existing| existing.name.eq_ignore_ascii_case(&candidate.name));
            earlier.then(|| candidate.name.clone())
        }) {
            if let Some(editor) = self.task_center.task_editor.as_mut() {
                editor.error = Some(format!("Duplicate task name: {duplicate}"));
            }
            return;
        }
        for idx in 0..configured.len() {
            for dependency in configured[idx].depends_on.clone() {
                if !configured
                    .iter()
                    .any(|candidate| candidate.name.eq_ignore_ascii_case(&dependency))
                {
                    if let Some(editor) = self.task_center.task_editor.as_mut() {
                        editor.error = Some(format!(
                            "Dependency '{}' was not found for task '{}'",
                            dependency, configured[idx].name
                        ));
                    }
                    return;
                }
            }
        }
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            if let Some(editor) = self.task_center.task_editor.as_mut() {
                editor.error = Some("Open a workspace folder to save task definitions".into());
            }
            return;
        };
        let mut raw = settings::load_workspace_settings(&root)
            .ok()
            .flatten()
            .unwrap_or_default();
        raw.tasks = configured;
        match settings::save_workspace_settings(&root, &raw) {
            Ok(()) => {
                self.task_center.task_editor = None;
                self.reload_workspace_settings();
                self.task_center.task_feedback = Some("Task saved".into());
                self.status = "Task saved".to_owned();
            }
            Err(error) => {
                if let Some(editor) = self.task_center.task_editor.as_mut() {
                    editor.error = Some(format!("Could not save tasks: {error}"));
                }
            }
        }
    }

    pub(super) fn task_delete_task(&mut self, index: usize) {
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace folder to edit tasks".to_owned();
            return;
        };
        let mut configured = self.workspace_settings.tasks.clone();
        if index >= configured.len() {
            return;
        }
        let removed = configured.remove(index);
        let mut raw = settings::load_workspace_settings(&root)
            .ok()
            .flatten()
            .unwrap_or_default();
        raw.tasks = configured;
        match settings::save_workspace_settings(&root, &raw) {
            Ok(()) => {
                self.reload_workspace_settings();
                self.status = format!("Removed task {}", removed.name);
            }
            Err(error) => self.status = format!("Could not save tasks: {error}"),
        }
    }

    pub(super) fn poll_task_runs(&mut self, ctx: &egui::Context) {
        let mut completions: Vec<(u64, TaskRunStatus)> = Vec::new();
        let mut any_running = false;
        let terminal = &mut self.terminal;
        for run in &mut self.task_center.runner.runs {
            if !run.status.is_running() {
                continue;
            }
            any_running = true;
            let mut finished: Option<Option<i32>> = None;
            if let Some(session_id) = run.terminal_session {
                let update = terminal.poll_task_session(session_id);
                if !update.output.is_empty() {
                    run.ingest_output(&update.output);
                }
                if let Some(code) = update.finished {
                    finished = Some(code);
                }
            } else {
                finished = Some(None);
            }
            if let Some(code) = finished {
                run.flush_pending_line();
                run.duration_ms = run.started.elapsed().as_millis() as u64;
                let status = if run.stop_requested {
                    TaskRunStatus::Stopped
                } else if code == Some(0) {
                    TaskRunStatus::Success
                } else {
                    TaskRunStatus::Failed(code.unwrap_or(-1))
                };
                run.status = status;
                completions.push((run.id, status));
            }
        }
        for (id, status) in completions {
            self.task_complete_run(id, status);
        }
        self.task_trim_runs();
        if any_running {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn task_trim_runs(&mut self) {
        while self.task_center.runner.runs.len() > TASK_RUN_RETENTION {
            let Some(index) = self
                .task_center
                .runner
                .runs
                .iter()
                .position(|run| !run.status.is_running())
            else {
                break;
            };
            let removed = self.task_center.runner.runs.remove(index);
            if let Some(session_id) = removed.terminal_session {
                self.terminal.close_session_by_id(session_id);
            }
            if self.task_center.selected_run == Some(removed.id) {
                self.task_center.selected_run = self
                    .task_center
                    .runner
                    .runs
                    .last()
                    .map(|run| run.id);
            }
            if self.task_center.runner.active_run == Some(removed.id) {
                self.task_center.runner.active_run = self
                    .task_center
                    .runner
                    .runs
                    .iter()
                    .rev()
                    .find(|run| run.status.is_running())
                    .or_else(|| self.task_center.runner.runs.last())
                    .map(|run| run.id);
            }
        }
    }

    fn task_complete_run(&mut self, id: u64, status: TaskRunStatus) {
        let Some(index) = self.task_center.runner.runs.iter().position(|run| run.id == id) else {
            return;
        };
        let name = self.task_center.runner.runs[index].name.clone();
        let command_line = self.task_center.runner.runs[index].command_line.clone();
        let duration_ms = self.task_center.runner.runs[index].duration_ms;
        let started_unix = self.task_center.runner.runs[index].started_unix;
        let is_background = self.task_center.runner.runs[index].is_background;
        self.task_center.history.insert(
            0,
            TaskHistoryEntry {
                name: name.clone(),
                command_line,
                status: status.label(),
                success: status.is_success(),
                duration_ms,
                started_unix,
            },
        );
        self.task_center.history.truncate(TASK_HISTORY_LIMIT);
        let history = self.task_center.history.clone();
        save_task_history(self.task_center.config_dir.as_deref(), &history);
        self.task_center.runner.last_task_name = Some(name.clone());
        self.task_center.runner.last_completion = Some((name.clone(), status));
        self.task_center.runner.unread_completions = self.task_center.runner.unread_completions.saturating_add(1);
        if status.is_success() {
            self.status = format!(
                "Task {name} succeeded in {:.1}s{}",
                duration_ms as f64 / 1000.0,
                if is_background { " (background)" } else { "" }
            );
        } else if let TaskRunStatus::Failed(code) = status {
            self.status = format!(
                "Task {name} failed in {:.1}s (exit code {code})",
                duration_ms as f64 / 1000.0
            );
        } else {
            self.status = format!("Task {name} {}", status.label());
        }
        self.announce(self.status.clone());
        if status.is_success() {
            let next = self.task_center.runner.runs[index].pending_tasks.pop_front();
            if let Some(next) = next {
                let remaining = std::mem::take(&mut self.task_center.runner.runs[index].pending_tasks);
                let context = self.task_center.runner.runs[index].context.clone();
                let config_name = self.task_center.runner.runs[index].config_name.clone();
                if let Err(error) = self.task_spawn_run(next, remaining, context, config_name) {
                    self.task_report_error(error);
                }
            }
        } else if !self.task_center.runner.runs[index].pending_tasks.is_empty() {
            self.task_center.runner.runs[index].pending_tasks.clear();
            self.task_center.task_feedback = Some(format!(
                "Stopped remaining tasks after {name} did not succeed"
            ));
        }
        if self.task_center.task_center_open && self.task_center.task_tab == TaskCenterTab::Output {
            self.task_center.runner.unread_completions = 0;
        }
    }

    pub(super) fn task_refresh_tasks_on_workspace_change(&mut self) {
        let root = self.workspace.root().map(Path::to_path_buf);
        self.task_center.detected_root = root.clone();
        self.task_center.detected = root.as_deref().map(detect_tasks).unwrap_or_default();
        self.task_center.selected_task = None;
        self.task_center.selected_configuration = None;
    }
}
