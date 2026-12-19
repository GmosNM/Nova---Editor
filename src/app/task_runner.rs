use super::*;
use crate::settings::{RunConfiguration, TaskDefinition};
use crate::tasks::{
    ProblemMatcherEngine, TaskDiagnostic, TaskRunStatus, TaskVariableContext, detect_tasks,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const TASK_OUTPUT_LIMIT: usize = 400_000;
pub(super) const TASK_HISTORY_LIMIT: usize = 60;
pub(super) const TASK_RUN_RETENTION: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TaskCenterTab {
    #[default]
    Tasks,
    Configurations,
    Output,
    History,
    Problems,
}

impl TaskCenterTab {
    pub(super) const ALL: [Self; 5] = [
        Self::Tasks,
        Self::Configurations,
        Self::Output,
        Self::History,
        Self::Problems,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Tasks => "Tasks",
            Self::Configurations => "Configurations",
            Self::Output => "Output",
            Self::History => "History",
            Self::Problems => "Problems",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct TaskHistoryEntry {
    pub name: String,
    pub command_line: String,
    pub status: String,
    pub success: bool,
    pub duration_ms: u64,
    pub started_unix: u64,
}

#[derive(Clone, Debug)]
pub(super) struct TaskEditorState {
    pub index: Option<usize>,
    pub draft: TaskDefinition,
    pub args_text: String,
    pub env_text: String,
    pub depends_text: String,
    pub error: Option<String>,
}

impl TaskEditorState {
    pub(super) fn new(index: Option<usize>, task: TaskDefinition) -> Self {
        let args_text = task.args.join("\n");
        let env_text = task
            .env
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("\n");
        let depends_text = task.depends_on.join(", ");
        Self {
            index,
            draft: task,
            args_text,
            env_text,
            depends_text,
            error: None,
        }
    }

    pub(super) fn to_task(&self) -> Result<TaskDefinition, String> {
        let mut task = self.draft.clone();
        task.name = task.name.trim().to_owned();
        task.command = task.command.trim().to_owned();
        task.cwd = task.cwd.trim().to_owned();
        task.shell = task.shell.trim().to_owned();
        task.group = task.group.trim().to_owned();
        task.problem_matcher = task.problem_matcher.trim().to_owned();
        task.args = self
            .args_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        let mut env = BTreeMap::new();
        for line in self.env_text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("Environment line must be KEY=VALUE: {line}"));
            };
            let key = key.trim();
            if key.is_empty() {
                return Err("Environment variable name cannot be empty".into());
            }
            env.insert(key.to_owned(), value.trim().to_owned());
        }
        task.env = env;
        task.depends_on = self
            .depends_text
            .split(|ch: char| ch == ',' || ch == '\n')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();
        if !task.is_complete() {
            return Err("Task name and command are required".into());
        }
        Ok(task)
    }
}

#[derive(Clone, Debug)]
pub(super) struct TaskInputPrompt {
    pub configuration: RunConfiguration,
    pub values: HashMap<String, String>,
    pub focus_id: Option<String>,
}

impl TaskInputPrompt {
    pub(super) fn new(configuration: RunConfiguration) -> Self {
        let mut values = HashMap::new();
        let focus_id = configuration.inputs.first().map(|input| input.id.clone());
        for input in &configuration.inputs {
            values.insert(input.id.clone(), input.default.clone());
        }
        Self {
            configuration,
            values,
            focus_id,
        }
    }

    #[cfg(test)]
    pub(super) fn inputs(&self) -> &[crate::settings::TaskInput] {
        &self.configuration.inputs
    }

}

pub(super) struct TaskRun {
    pub id: u64,
    pub name: String,
    pub command_line: String,
    pub cwd: PathBuf,
    pub task: TaskDefinition,
    pub status: TaskRunStatus,
    pub output: String,
    pub diagnostics: Vec<TaskDiagnostic>,
    pub matcher_name: String,
    pub terminal_session: Option<u64>,
    pub started: Instant,
    pub duration_ms: u64,
    pub started_unix: u64,
    pub is_background: bool,
    pub stop_requested: bool,
    pub config_name: Option<String>,
    pub context: TaskVariableContext,
    pub pending_tasks: VecDeque<TaskDefinition>,
    pub(super) matcher: ProblemMatcherEngine,
    pub(super) pending_line: String,
}

impl TaskRun {
    pub(super) fn ingest_output(&mut self, text: &str) {
        self.output.push_str(text);
        if self.output.len() > TASK_OUTPUT_LIMIT {
            let mut cut = self.output.len() - TASK_OUTPUT_LIMIT;
            while cut < self.output.len() && !self.output.is_char_boundary(cut) {
                cut += 1;
            }
            self.output.drain(..cut);
        }
        self.pending_line.push_str(text);
        while let Some(index) = self.pending_line.find('\n') {
            let line: String = self.pending_line.drain(..=index).collect();
            let line = line.trim_end_matches(['\r', '\n']);
            if !line.trim().is_empty() {
                let diagnostics = self.matcher.feed(line);
                self.diagnostics.extend(diagnostics);
            }
        }
        if self.pending_line.len() > 8192 {
            self.pending_line.clear();
        }
    }

    pub(super) fn flush_pending_line(&mut self) {
        if !self.pending_line.trim().is_empty() {
            let line = std::mem::take(&mut self.pending_line);
            let diagnostics = self.matcher.feed(line.trim_end_matches(['\r', '\n']));
            self.diagnostics.extend(diagnostics);
        } else {
            self.pending_line.clear();
        }
    }

    pub(super) fn elapsed_ms(&self) -> u64 {
        if self.status.is_running() {
            self.started.elapsed().as_millis() as u64
        } else {
            self.duration_ms
        }
    }
}

pub(super) struct TaskRunManager {
    pub runs: Vec<TaskRun>,
    pub active_run: Option<u64>,
    pub last_task_name: Option<String>,
    pub last_completion: Option<(String, TaskRunStatus)>,
    pub unread_completions: usize,
    pub next_id: u64,
    pub(super) last_configuration: Option<(RunConfiguration, HashMap<String, String>)>,
}

impl Default for TaskRunManager {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            active_run: None,
            last_task_name: None,
            last_completion: None,
            unread_completions: 0,
            next_id: 1,
            last_configuration: None,
        }
    }
}

pub(super) struct TaskCenterState {
    pub task_center_open: bool,
    pub task_tab: TaskCenterTab,
    pub task_editor: Option<TaskEditorState>,
    pub task_feedback: Option<String>,
    pub selected_task: Option<String>,
    pub selected_configuration: Option<String>,
    pub selected_run: Option<u64>,
    pub input_prompt: Option<TaskInputPrompt>,
    pub terminal_manager_open: bool,
    pub terminal_diagnostics_open: bool,
    pub terminal_diagnostics_profile: Option<String>,
    pub detected_root: Option<PathBuf>,
    pub detected: Vec<TaskDefinition>,
    pub runner: TaskRunManager,
    pub history: Vec<TaskHistoryEntry>,
    pub(super) config_dir: Option<PathBuf>,
}

impl TaskCenterState {
    pub(super) fn new(config_dir: Option<&Path>) -> Self {
        let history = config_dir
            .map(|dir| load_task_history(&dir.join("task_history.json")))
            .unwrap_or_default();
        Self {
            task_center_open: false,
            task_tab: TaskCenterTab::default(),
            task_editor: None,
            task_feedback: None,
            selected_task: None,
            selected_configuration: None,
            selected_run: None,
            input_prompt: None,
            terminal_manager_open: false,
            terminal_diagnostics_open: false,
            terminal_diagnostics_profile: None,
            detected_root: None,
            detected: Vec::new(),
            runner: TaskRunManager::default(),
            history,
            config_dir: config_dir.map(Path::to_path_buf),
        }
    }

    pub(super) fn modal_open(&self) -> bool {
        self.task_center_open
            || self.task_editor.is_some()
            || self.input_prompt.is_some()
            || self.terminal_manager_open
            || self.terminal_diagnostics_open
    }

    pub(super) fn running_count(&self) -> usize {
        self.runner
            .runs
            .iter()
            .filter(|run| run.status.is_running())
            .count()
    }

    pub(super) fn running_background_count(&self) -> usize {
        self.runner
            .runs
            .iter()
            .filter(|run| run.status.is_running() && run.is_background)
            .count()
    }

    pub(super) fn refresh_detected(&mut self, root: Option<&Path>) {
        let root = root.map(Path::to_path_buf);
        if self.detected_root == root && !self.detected.is_empty() {
            return;
        }
        self.detected_root = root.clone();
        self.detected = root
            .as_deref()
            .map(detect_tasks)
            .unwrap_or_default();
    }
}

fn load_task_history(path: &Path) -> Vec<TaskHistoryEntry> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let mut entries: Vec<TaskHistoryEntry> = serde_json::from_slice(&bytes).unwrap_or_default();
    entries.truncate(TASK_HISTORY_LIMIT);
    entries
}

pub(super) fn save_task_history(config_dir: Option<&Path>, entries: &[TaskHistoryEntry]) {
    let Some(directory) = config_dir else {
        return;
    };
    if let Ok(bytes) = serde_json::to_vec_pretty(entries) {
        let _ = fs::create_dir_all(directory);
        let _ = fs::write(directory.join("task_history.json"), bytes);
    }
}

pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(super) fn save_history_for_editor(editor: &EditorApp, history: &[TaskHistoryEntry]) {
    if let Some(directory) = editor.config_dir.as_ref() {
        if let Ok(bytes) = serde_json::to_vec_pretty(history) {
            let _ = std::fs::create_dir_all(directory);
            let _ = std::fs::write(directory.join("task_history.json"), bytes);
        }
    }
}
