use super::task_runner::{TaskCenterTab, TaskInputPrompt};
use super::*;
use crate::settings::{
    RunConfiguration, RunConfigurationKind, TaskDefinition, TaskInput, TerminalProfile,
    TerminalShell,
};
use crate::tasks::TaskRunStatus;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> PathBuf {
    let directory = env::temp_dir().join(format!(
        "nova-task-{tag}-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn cleanup(path: &Path) {
    for _ in 0..100 {
        if fs::remove_dir_all(path).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn test_config() -> EditorConfig {
    let mut config = EditorConfig::default();
    config.format_on_save = false;
    config.autosave = false;
    config.backup_history = false;
    config.onboarding_complete = true;
    config.watch_external_files = false;
    config.python.interpreter.clear();
    config.lsp.extra_paths.clear();
    config.terminal.shell = TerminalShell::Cmd;
    config.terminal.shell_integration = false;
    config
}

fn editor_with_workspace(tag: &str) -> (EditorApp, PathBuf, PathBuf) {
    let base = temp_dir(tag);
    let root = base.join("root");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        test_config(),
        Some(config_dir),
    );
    editor.open_workspace_path(root.clone());
    editor.approve_workspace_trust();
    (editor, base, root)
}

fn cmd_task(name: &str, command: &str) -> TaskDefinition {
    TaskDefinition {
        name: name.into(),
        command: command.into(),
        shell: "cmd".into(),
        ..TaskDefinition::default()
    }
}

fn write_script(root: &Path, name: &str, body: &str) {
    fs::write(root.join(name), format!("@echo off\r\n{body}\r\n")).unwrap();
}

fn poll_tasks(editor: &mut EditorApp, ctx: &egui::Context, mut done: impl FnMut(&EditorApp) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        editor.poll_task_runs(ctx);
        if done(editor) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out polling tasks (status: {})",
            editor.status
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn collect_shape_text(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(text) => out.push(text.galley.job.text.clone()),
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_shape_text(shape, out);
            }
        }
        _ => {}
    }
}

fn painted_texts(output: &egui::FullOutput) -> String {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_shape_text(&clipped.shape, &mut texts);
    }
    texts.join("\n")
}

fn ui_raw_input() -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(1440.0, 1000.0),
        )),
        ..Default::default()
    }
}

fn render_task_ui(editor: &mut EditorApp, ctx: &egui::Context) -> String {
    let raw = ui_raw_input();
    let mut output = ctx.run_ui(raw.clone(), |ui| editor.show_task_ui(ui.ctx()));
    output.textures_delta.clear();
    output = ctx.run_ui(raw, |ui| editor.show_task_ui(ui.ctx()));
    output.textures_delta.clear();
    painted_texts(&output)
}

#[test]
fn task_runner_captures_output_problems_and_history_persists() {
    let (mut editor, base, root) = editor_with_workspace("runner");
    let ctx = egui::Context::default();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src").join("main.rs"),
        "fn main() {\n    let value = 1;\n    broken_line();\n}\n",
    )
    .unwrap();
    write_script(
        &root,
        "diagnose.cmd",
        "echo nova-task-ok\r\necho src\\main.rs(3,5): error CS1002: broken thing [demo]",
    );
    write_script(&root, "fail.cmd", "echo failing task\r\nexit /b 7");
    editor.workspace_settings.tasks = vec![
        TaskDefinition {
            name: "diagnose".into(),
            command: format!("{}\\diagnose.cmd", root.display()),
            shell: "cmd".into(),
            problem_matcher: "$msbuild".into(),
            ..TaskDefinition::default()
        },
        cmd_task("failing", &format!("{}\\fail.cmd", root.display())),
    ];

    editor.task_start_task_by_name("diagnose");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 1
    });
    let run = editor.task_center.runner.runs.last().unwrap();
    assert_eq!(run.status, TaskRunStatus::Success);
    assert!(run.output.contains("nova-task-ok"), "{}", run.output);
    assert_eq!(run.diagnostics.len(), 1, "{:?}", run.diagnostics);
    let diagnostic = run.diagnostics[0].clone();
    assert_eq!(diagnostic.line, 3);
    assert_eq!(diagnostic.column, 5);
    assert!(diagnostic.path.ends_with(Path::new("src").join("main.rs")));
    assert_eq!(editor.task_center.history[0].name, "diagnose");
    assert_eq!(editor.task_center.history[0].status, "Success");
    assert!(editor.task_center.history[0].success);
    assert!(editor.task_center.runner.unread_completions >= 1);
    assert!(editor.status.contains("diagnose succeeded"), "{}", editor.status);

    editor.task_open_diagnostic(diagnostic);
    let opened = fs::canonicalize(root.join("src").join("main.rs")).unwrap();
    assert_eq!(editor.file.as_deref(), Some(opened.as_path()));
    assert_eq!(editor.row, 2);
    assert_eq!(editor.col, 4);

    editor.task_start_task_by_name("failing");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 2
    });
    let failed = editor.task_center.runner.runs.last().unwrap();
    assert_eq!(failed.status, TaskRunStatus::Failed(7));
    assert_eq!(editor.task_center.history[0].status, "Failed (7)");
    assert!(!editor.task_center.history[0].success);
    assert_eq!(editor.task_center.runner.last_task_name.as_deref(), Some("failing"));
    assert!(editor.task_center.history.len() == 2);

    editor.task_rerun_last_task();
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 3
    });
    assert_eq!(editor.task_center.history[0].name, "failing");
    assert_eq!(editor.task_center.history.len(), 3);

    let history_path = base.join("config").join("task_history.json");
    assert!(history_path.is_file());
    let reopened = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        test_config(),
        Some(base.join("config")),
    );
    assert_eq!(reopened.task_center.history.len(), 3);
    assert_eq!(reopened.task_center.history[0].name, "failing");
    assert!(reopened.task_center.history[0].started_unix > 0);
    editor.task_open_task_center(TaskCenterTab::Output);
    assert_eq!(editor.task_center.runner.unread_completions, 0);
    cleanup(&base);
}

#[test]
fn powershell_task_runs_in_embedded_terminal_session() {
    let (mut editor, base, _root) = editor_with_workspace("ps-embedded");
    let ctx = egui::Context::default();
    editor.config.terminal.shell = TerminalShell::PowerShell;
    editor.workspace_settings.tasks = vec![TaskDefinition {
        name: "ps-task".into(),
        command: "Write-Output 'nova-ps-task'; exit 3".into(),
        shell: "powershell".into(),
        ..TaskDefinition::default()
    }];
    editor.task_start_task_by_name("ps-task");
    assert!(editor.terminal.open, "task should open the embedded terminal");
    assert!(
        editor
            .terminal
            .session_infos()
            .iter()
            .any(|session| session.title == "ps-task"),
        "task should create an embedded terminal session"
    );
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 1
    });
    let run = editor.task_center.runner.runs.last().unwrap();
    assert_eq!(run.status, TaskRunStatus::Failed(3));
    assert!(run.output.contains("nova-ps-task"), "{}", run.output);
    assert!(
        editor
            .terminal
            .session_infos()
            .iter()
            .any(|session| session.title == "ps-task" && !session.alive)
    );
    cleanup(&base);
}

#[test]
fn run_configuration_runs_dependencies_prelaunch_inputs_env_and_cwd() {
    let (mut editor, base, root) = editor_with_workspace("config");
    let ctx = egui::Context::default();
    let sub = root.join("sub");
    fs::create_dir_all(&sub).unwrap();
    write_script(&root, "pre.cmd", ">>chain.log echo pre");
    write_script(&root, "dep.cmd", ">>chain.log echo dep");
    write_script(
        &root,
        "main.cmd",
        ">>chain.log echo main %~1\r\n>>chain.log echo env=%MODE%\r\n>>chain.log cd",
    );
    editor.workspace_settings.tasks = vec![
        cmd_task("prelaunch", &format!("{}\\pre.cmd", root.display())),
        cmd_task("dep", &format!("{}\\dep.cmd", root.display())),
        TaskDefinition {
            name: "main".into(),
            command: format!("{}\\main.cmd", root.display()),
            args: vec!["${input:mode}".into()],
            depends_on: vec!["dep".into()],
            shell: "cmd".into(),
            ..TaskDefinition::default()
        },
    ];
    let mut configuration = RunConfiguration {
        name: "Main Config".into(),
        kind: RunConfigurationKind::Run,
        task: "main".into(),
        cwd: "sub".into(),
        pre_launch_task: "prelaunch".into(),
        inputs: vec![TaskInput {
            id: "mode".into(),
            prompt: "Build mode".into(),
            default: "debug".into(),
        }],
        ..RunConfiguration::default()
    };
    configuration
        .env
        .insert("MODE".into(), "${input:mode}".into());

    editor.task_start_configuration_prompt(configuration);
    let prompt = editor.task_center.input_prompt.as_ref().unwrap();
    assert_eq!(prompt.values.get("mode").map(String::as_str), Some("debug"));
    assert_eq!(prompt.inputs().len(), 1);
    editor
        .task_center
        .input_prompt
        .as_mut()
        .unwrap()
        .values
        .insert("mode".into(), "release".into());
    editor.task_submit_input_prompt();
    assert!(editor.task_center.input_prompt.is_none());
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 3
    });
    let names: Vec<&str> = editor
        .task_center
        .history
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, vec!["main", "dep", "prelaunch"]);
    assert!(editor.task_center.history.iter().all(|entry| entry.success));
    let log = fs::read_to_string(sub.join("chain.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines[0], "pre");
    assert_eq!(lines[1], "dep");
    assert!(lines[2].contains("main release"), "{log}");
    assert!(lines[3].contains("env=release"), "{log}");
    assert!(lines[4].to_ascii_lowercase().ends_with("\\sub"), "{log}");
    for run in &editor.task_center.runner.runs {
        assert_eq!(run.cwd, fs::canonicalize(&sub).unwrap());
        assert_eq!(run.config_name.as_deref(), Some("Main Config"));
    }
    assert_eq!(
        editor
            .task_center
            .runner
            .last_configuration
            .as_ref()
            .map(|(configuration, values)| {
                (
                    configuration.name.as_str(),
                    values.get("mode").map(String::as_str),
                )
            }),
        Some(("Main Config", Some("release")))
    );
    cleanup(&base);
}

#[test]
fn failed_dependency_stops_remaining_chain_tasks() {
    let (mut editor, base, root) = editor_with_workspace("chainfail");
    let ctx = egui::Context::default();
    write_script(&root, "boom.cmd", "exit /b 5");
    write_script(&root, "after.cmd", ">after.txt echo should-not-run");
    editor.workspace_settings.tasks = vec![
        cmd_task("boom", &format!("{}\\boom.cmd", root.display())),
        TaskDefinition {
            name: "after".into(),
            command: format!("{}\\after.cmd", root.display()),
            depends_on: vec!["boom".into()],
            shell: "cmd".into(),
            ..TaskDefinition::default()
        },
    ];
    editor.task_start_task_by_name("after");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 1
    });
    assert_eq!(editor.task_center.history[0].name, "boom");
    assert!(!editor.task_center.history[0].success);
    assert!(!root.join("after.txt").exists());
    assert!(editor.task_center.runner.runs.iter().all(|run| run.pending_tasks.is_empty()));
    assert!(
        editor
            .task_center
            .task_feedback
            .as_deref()
            .is_some_and(|feedback| feedback.contains("Stopped remaining tasks"))
    );
    cleanup(&base);
}

#[test]
fn background_task_restarts_stops_and_tracks_running_counts() {
    let (mut editor, base, root) = editor_with_workspace("background");
    let ctx = egui::Context::default();
    write_script(
        &root,
        "server.cmd",
        "echo started\r\nping -n 30 127.0.0.1 >nul",
    );
    editor.workspace_settings.tasks = vec![TaskDefinition {
        name: "server".into(),
        command: format!("{}\\server.cmd", root.display()),
        shell: "cmd".into(),
        background: true,
        ..TaskDefinition::default()
    }];
    editor.task_start_task_by_name("server");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor
            .task_center
            .runner
            .runs
            .last()
            .is_some_and(|run| run.output.contains("started"))
    });
    assert_eq!(editor.task_center.running_count(), 1);
    assert_eq!(editor.task_center.running_background_count(), 1);
    let first_id = editor.task_center.runner.runs.last().unwrap().id;
    let first_started = Instant::now();

    editor.task_restart_run(first_id);
    poll_tasks(&mut editor, &ctx, |editor| {
        editor
            .task_center
            .runner
            .runs
            .last()
            .is_some_and(|run| run.id != first_id && run.output.contains("started"))
    });
    let second_id = editor.task_center.runner.runs.last().unwrap().id;
    assert_ne!(first_id, second_id);
    assert_eq!(editor.task_center.selected_run, Some(second_id));
    assert_eq!(editor.task_center.task_tab, TaskCenterTab::Output);
    assert!(first_started.elapsed() < Duration::from_secs(15));

    editor.task_stop_run(second_id);
    poll_tasks(&mut editor, &ctx, |editor| editor.task_center.running_count() == 0);
    let stopped = editor
        .task_center
        .runner
        .runs
        .iter()
        .find(|run| run.id == second_id)
        .unwrap();
    assert_eq!(stopped.status, TaskRunStatus::Stopped);
    assert!(stopped.stop_requested);
    assert!(editor.task_center.history.iter().any(|entry| entry.name == "server"));
    assert_eq!(editor.task_center.running_background_count(), 0);
    cleanup(&base);
}

#[test]
fn task_auto_save_before_tasks_respects_setting() {
    let (mut editor, base, root) = editor_with_workspace("autosave");
    let ctx = egui::Context::default();
    let file = root.join("note.txt");
    fs::write(&file, "original").unwrap();
    editor.workspace_settings.tasks = vec![cmd_task("noop", "rem noop")];

    editor.open_path(file.clone());
    editor.mode = Mode::Insert;
    editor.insert_text("changed-");
    editor.tabs.active_mut().modified = true;
    assert!(editor.modified);
    editor.config.tasks.auto_save_before_tasks = true;
    editor.task_start_task_by_name("noop");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 1
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), "changed-original");
    assert!(!editor.tabs.active().modified);

    let file_two = root.join("note-two.txt");
    fs::write(&file_two, "original-two").unwrap();
    editor.open_path(file_two.clone());
    editor.mode = Mode::Insert;
    editor.insert_text("unsaved-");
    editor.tabs.active_mut().modified = true;
    assert!(editor.modified);
    editor.config.tasks.auto_save_before_tasks = false;
    editor.task_start_task_by_name("noop");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 2
    });
    assert_eq!(fs::read_to_string(&file_two).unwrap(), "original-two");
    assert!(editor.tabs.active().modified);
    cleanup(&base);
}

#[test]
fn untrusted_workspace_blocks_tasks_until_trusted() {
    let base = temp_dir("trust");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        test_config(),
        Some(base.join("config")),
    );
    editor.open_workspace_path(root);
    assert!(editor.workspace_state.trust_prompt_open);
    editor.workspace_settings.tasks = vec![cmd_task("blocked", "echo nope")];
    editor.task_start_task_by_name("blocked");
    assert!(editor.task_center.runner.runs.is_empty());
    assert!(editor.workspace_state.trust_prompt_open);
    assert!(
        editor.status.contains("Restricted mode"),
        "{}",
        editor.status
    );
    let ctx = egui::Context::default();
    editor.approve_workspace_trust();
    editor.task_start_task_by_name("blocked");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 1
    });
    assert!(editor.task_center.history[0].success);
    cleanup(&base);
}

#[test]
fn task_editor_validates_persists_edits_and_deletes_definitions() {
    let (mut editor, base, root) = editor_with_workspace("editor");
    editor.task_edit_task(None, TaskDefinition::default());
    {
        let state = editor.task_center.task_editor.as_mut().unwrap();
        state.draft.name = "persist".into();
        state.draft.command = "echo".into();
        state.draft.shell = "cmd".into();
        state.draft.group = "build".into();
        state.draft.problem_matcher = "$msbuild".into();
        state.draft.background = true;
        state.args_text = "one\ntwo".into();
        state.env_text = "A=1\nB=two".into();
        state.depends_text = "".into();
    }
    editor.task_save_task_editor();
    assert!(editor.task_center.task_editor.is_none(), "{:?}", editor.task_center.task_feedback);
    let saved = editor.workspace_settings.tasks.first().cloned().unwrap();
    assert_eq!(saved.name, "persist");
    assert_eq!(saved.args, vec!["one", "two"]);
    assert_eq!(saved.env.get("A").map(String::as_str), Some("1"));
    assert_eq!(saved.env.get("B").map(String::as_str), Some("two"));
    assert_eq!(saved.problem_matcher, "$msbuild");
    assert!(saved.background);
    let on_disk = settings::load_workspace_settings(&root).unwrap().unwrap();
    assert_eq!(on_disk.tasks.len(), 1);
    assert_eq!(on_disk.tasks[0].name, "persist");
    assert!(root.join(".nova").join("settings.json").is_file());

    editor.task_edit_task(None, saved.clone());
    editor.task_save_task_editor();
    assert!(
        editor
            .task_center
            .task_editor
            .as_ref()
            .and_then(|state| state.error.as_deref())
            .is_some_and(|error| error.contains("Duplicate task name"))
    );
    editor.task_center.task_editor = None;

    editor.task_edit_task(None, TaskDefinition::default());
    {
        let state = editor.task_center.task_editor.as_mut().unwrap();
        state.draft.name = "broken-dep".into();
        state.draft.command = "echo".into();
        state.depends_text = "missing-task".into();
    }
    editor.task_save_task_editor();
    assert!(
        editor
            .task_center
            .task_editor
            .as_ref()
            .and_then(|state| state.error.as_deref())
            .is_some_and(|error| error.contains("Dependency 'missing-task'"))
    );
    editor.task_center.task_editor = None;

    editor.task_edit_task(None, TaskDefinition::default());
    {
        let state = editor.task_center.task_editor.as_mut().unwrap();
        state.draft.name = "bad-env".into();
        state.draft.command = "echo".into();
        state.env_text = "NO_EQUALS".into();
    }
    editor.task_save_task_editor();
    assert!(
        editor
            .task_center
            .task_editor
            .as_ref()
            .and_then(|state| state.error.as_deref())
            .is_some_and(|error| error.contains("KEY=VALUE"))
    );
    editor.task_center.task_editor = None;

    editor.task_edit_task(
        Some(0),
        TaskDefinition {
            name: "renamed".into(),
            command: "echo".into(),
            shell: "cmd".into(),
            ..TaskDefinition::default()
        },
    );
    editor.task_save_task_editor();
    assert_eq!(editor.workspace_settings.tasks.len(), 1);
    assert_eq!(editor.workspace_settings.tasks[0].name, "renamed");
    assert_eq!(editor.workspace_settings.tasks[0].args.len(), 0);

    editor.task_delete_task(0);
    assert!(editor.workspace_settings.tasks.is_empty());
    let after_delete = settings::load_workspace_settings(&root).unwrap().unwrap();
    assert!(after_delete.tasks.is_empty());
    cleanup(&base);
}

#[test]
fn task_center_editor_prompt_manager_and_status_bar_render_headless() {
    let (mut editor, base, root) = editor_with_workspace("ui");
    let ctx = egui::Context::default();
    write_script(
        &root,
        "ui.cmd",
        "echo ui-output-line\r\necho src\\main.rs(3,5): error CS1002: ui problem [demo]",
    );
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src").join("main.rs"), "fn main() {}\n").unwrap();
    let task = TaskDefinition {
        name: "ui-task".into(),
        command: format!("{}\\ui.cmd", root.display()),
        shell: "cmd".into(),
        group: "test".into(),
        problem_matcher: "$msbuild".into(),
        ..TaskDefinition::default()
    };
    editor.workspace_settings.tasks = vec![task.clone()];
    editor
        .workspace_settings
        .run_configurations
        .push(RunConfiguration {
            name: "UI Config".into(),
            kind: RunConfigurationKind::Test,
            task: "ui-task".into(),
            inputs: Vec::new(),
            ..RunConfiguration::default()
        });
    editor.task_start_task_by_name("ui-task");
    poll_tasks(&mut editor, &ctx, |editor| {
        editor.task_center.running_count() == 0 && editor.task_center.history.len() == 1
    });

    editor.task_open_task_center(TaskCenterTab::Tasks);
    let tasks_text = render_task_ui(&mut editor, &ctx);
    assert!(tasks_text.contains("Task Center"), "{tasks_text}");
    assert!(tasks_text.contains("ui-task"), "{tasks_text}");
    assert!(tasks_text.contains("New task"), "{tasks_text}");
    assert!(tasks_text.contains("Refresh detected"), "{tasks_text}");

    editor.task_open_task_center(TaskCenterTab::Configurations);
    let configs_text = render_task_ui(&mut editor, &ctx);
    assert!(configs_text.contains("UI Config"), "{configs_text}");
    assert!(configs_text.contains("Test"), "{configs_text}");

    editor.task_open_task_center(TaskCenterTab::Output);
    let first_run_id = editor.task_center.runner.runs[0].id;
    editor.task_center.selected_run = Some(first_run_id);
    let output_text = render_task_ui(&mut editor, &ctx);
    assert!(output_text.contains("ui-output-line"), "{output_text}");
    assert!(output_text.contains("Success"), "{output_text}");
    assert!(output_text.contains("Rerun"), "{output_text}");

    editor.task_open_task_center(TaskCenterTab::History);
    let history_text = render_task_ui(&mut editor, &ctx);
    assert!(history_text.contains("ui-task"), "{history_text}");
    assert!(history_text.contains("Clear history"), "{history_text}");

    editor.task_open_task_center(TaskCenterTab::Problems);
    let problems_text = render_task_ui(&mut editor, &ctx);
    assert!(problems_text.contains("CS1002"), "{problems_text}");
    assert!(problems_text.contains("main.rs"), "{problems_text}");

    editor.task_center.task_center_open = false;
    editor.task_edit_task(Some(0), task.clone());
    let edit_text = render_task_ui(&mut editor, &ctx);
    assert!(edit_text.contains("Edit task"), "{edit_text}");
    assert!(edit_text.contains("Arguments (one per line)"), "{edit_text}");
    assert!(edit_text.contains("Save task"), "{edit_text}");
    editor.task_center.task_editor = None;

    let prompt_configuration = RunConfiguration {
        name: "UI Prompt".into(),
        kind: RunConfigurationKind::Run,
        task: "ui-task".into(),
        inputs: vec![TaskInput {
            id: "target".into(),
            prompt: "Choose target".into(),
            default: "all".into(),
        }],
        ..RunConfiguration::default()
    };
    editor.task_center.input_prompt = Some(TaskInputPrompt::new(prompt_configuration));
    let prompt_text = render_task_ui(&mut editor, &ctx);
    assert!(prompt_text.contains("Run UI Prompt"), "{prompt_text}");
    assert!(prompt_text.contains("Choose target"), "{prompt_text}");
    assert!(prompt_text.contains("Run task"), "{prompt_text}");
    editor.task_center.input_prompt = None;

    editor.config.terminal.profiles = vec![TerminalProfile {
        id: "cmd-dev".into(),
        name: "Cmd Dev".into(),
        shell: TerminalShell::Cmd,
        icon: ">".into(),
        color: "#34d399".into(),
        ..TerminalProfile::default()
    }];
    editor.config.terminal.default_profile = "cmd-dev".into();
    editor.task_center.terminal_manager_open = true;
    let manager_text = render_task_ui(&mut editor, &ctx);
    assert!(manager_text.contains("Terminal Manager"), "{manager_text}");
    assert!(manager_text.contains("New terminal:"), "{manager_text}");
    assert!(manager_text.contains("Cmd Dev"), "{manager_text}");
    assert!(manager_text.contains("default profile: cmd-dev"), "{manager_text}");
    editor.task_center.terminal_manager_open = false;

    editor.task_center.terminal_diagnostics_open = true;
    let diagnostics_text = render_task_ui(&mut editor, &ctx);
    assert!(
        diagnostics_text.contains("Terminal Environment Diagnostics"),
        "{diagnostics_text}"
    );
    assert!(diagnostics_text.contains("Executable"), "{diagnostics_text}");
    assert!(
        diagnostics_text.contains("Shell integration"),
        "{diagnostics_text}"
    );
    assert!(
        diagnostics_text.contains("Profile environment"),
        "{diagnostics_text}"
    );
    assert!(
        diagnostics_text.contains("Live terminal sessions"),
        "{diagnostics_text}"
    );
    assert!(diagnostics_text.contains("Cmd Dev"), "{diagnostics_text}");
    editor.task_center.terminal_diagnostics_open = false;

    editor.task_center.runner.unread_completions = 2;
    let raw = ui_raw_input();
    let status_text = {
        let mut texts = String::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(raw.clone(), |ui| {
                ui.horizontal(|ui| {
                    let context = ui.ctx().clone();
                    editor.show_task_status_buttons(ui, &context);
                });
            });
            output.textures_delta.clear();
            texts = painted_texts(&output);
        }
        texts
    };
    assert!(status_text.contains("Tasks 2 done"), "{status_text}");
    cleanup(&base);
}
