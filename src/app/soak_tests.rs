use super::*;
use crate::settings::{AiProvider, TerminalShell};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const SOAK_MEMORY_BUDGET_MB: f64 = 256.0;

fn soak_budget() -> Duration {
    let seconds = env::var("NOVA_SOAK_SECONDS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(2 * 60 * 60);
    Duration::from_secs(seconds)
}

fn soak_min_iterations() -> usize {
    env::var("NOVA_SOAK_ITERATIONS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(1)
}

fn temp_dir(tag: &str) -> PathBuf {
    let directory = env::temp_dir().join(format!(
        "nova-soak-{tag}-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn cleanup(path: &Path) {
    for _ in 0..200 {
        if fs::remove_dir_all(path).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = fs::remove_dir_all(path);
}

fn soak_config() -> EditorConfig {
    let mut config = EditorConfig::default();
    config.format_on_save = false;
    config.autosave = false;
    config.backup_history = false;
    config.onboarding_complete = true;
    config.watch_external_files = false;
    config.terminal.shell = TerminalShell::Cmd;
    config.terminal.shell_integration = false;
    config
}

fn process_memory_kb() -> (usize, usize) {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    if ok == 0 {
        return (0, 0);
    }
    (counters.WorkingSetSize / 1024, counters.PagefileUsage / 1024)
}

fn process_handle_count() -> u32 {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let mut handles = 0u32;
    let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
    if ok == 0 { 0 } else { handles }
}

fn frame(editor: &mut EditorApp, ctx: &egui::Context, events: Vec<Event>) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            events,
            ..Default::default()
        },
        |ui| {
            let ctx = ui.ctx().clone();
            editor.show_ui(ui, &ctx);
        },
    );
    output.textures_delta.clear();
}

struct SoakClock {
    started: Instant,
    budget: Duration,
    minimum: usize,
}

impl SoakClock {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            budget: soak_budget(),
            minimum: soak_min_iterations(),
        }
    }

    fn continue_after(&self, iteration: usize) -> bool {
        iteration < self.minimum || self.started.elapsed() < self.budget
    }
}

#[test]
#[ignore = "long-running soak test; configure NOVA_SOAK_SECONDS and NOVA_SOAK_ITERATIONS"]
fn soak_multi_tab_editing_and_full_ui_frames() {
    let base = temp_dir("edit");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    let mut files = Vec::new();
    for index in 0..12 {
        let path = root.join(format!("file-{index:02}.txt"));
        let content = format!(
            "// soak file {index}\nfn work_{index}() -> usize {{\n{}\n    0\n}}\n",
            (0..120)
                .map(|line| format!("    let value_{line} = {line};"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        fs::write(&path, content).unwrap();
        files.push(path);
    }
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        soak_config(),
        Some(config_dir),
    );
    editor.open_workspace_path(root.clone());
    editor.approve_workspace_trust();
    editor.open_path(files[0].clone());
    assert!(!editor.lines.is_empty());
    for path in &files[1..] {
        editor.open_path(path.clone());
    }
    let tab_count = editor.tabs.len();
    assert_eq!(tab_count, files.len());
    let ctx = egui::Context::default();
    frame(&mut editor, &ctx, Vec::new());

    let clock = SoakClock::new();
    let mut iteration = 0usize;
    let mut warmup_memory = None;
    let mut peak_frame_ms = 0.0_f64;
    let mut max_tabs = tab_count;
    while clock.continue_after(iteration) {
        let tab = iteration % tab_count;
        editor.switch_active_tab(tab);
        editor.mode = Mode::Insert;
        editor.row = (iteration * 7) % editor.lines.len().max(1);
        editor.row = editor.row.min(editor.lines.len().saturating_sub(1));
        editor.col = editor.lines[editor.row].chars().count();
        let marker = format!("/*{iteration}*/");
        let started = Instant::now();
        editor.insert_text(&marker);
        editor.undo();
        editor.redo();
        editor.undo();
        frame(&mut editor, &ctx, Vec::new());
        peak_frame_ms = peak_frame_ms.max(started.elapsed().as_secs_f64() * 1000.0);
        editor.switch_active_tab((tab + 1) % tab_count);
        if iteration % 25 == 0 {
            editor.toggle_split_editor();
            frame(&mut editor, &ctx, Vec::new());
            if editor.split.is_some() {
                editor.toggle_split_editor();
            }
            frame(&mut editor, &ctx, Vec::new());
        }
        max_tabs = max_tabs.max(editor.tabs.len());
        if iteration == 40 {
            warmup_memory = Some(process_memory_kb());
        }
        assert!(editor.tabs.len() >= tab_count);
        iteration += 1;
    }
    let final_memory = process_memory_kb();
    let baseline = warmup_memory.unwrap_or(final_memory);
    let growth_mb = final_memory.1.saturating_sub(baseline.1) as f64 / 1024.0;
    println!(
        "SOAK editing iterations={} seconds={:.1} tabs={} max_tabs={} peak_frame_ms={:.1} rss_mb={} private_mb={} growth_mb={:.1} handles={}",
        iteration,
        clock.started.elapsed().as_secs_f64(),
        editor.tabs.len(),
        max_tabs,
        peak_frame_ms,
        final_memory.0 / 1024,
        final_memory.1 / 1024,
        growth_mb,
        process_handle_count()
    );
    assert_eq!(editor.tabs.len(), tab_count);
    assert!(
        growth_mb < SOAK_MEMORY_BUDGET_MB,
        "editing soak leaked memory: {growth_mb:.1} MB growth after warmup"
    );
    cleanup(&base);
}

#[test]
#[ignore = "long-running soak test; configure NOVA_SOAK_SECONDS and NOVA_SOAK_ITERATIONS"]
fn soak_terminal_session_spawn_output_resize_and_close() {
    let base = temp_dir("terminal");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        soak_config(),
        Some(config_dir),
    );
    editor.open_workspace_path(root.clone());
    editor.approve_workspace_trust();
    let clock = SoakClock::new();
    let mut iteration = 0usize;
    let mut warmup_memory = None;
    let mut warmup_handles = None;
    let mut sessions_created = 0usize;
    let mut peak_sessions = 0usize;
    while clock.continue_after(iteration) {
        let marker = format!("nova-soak-terminal-{iteration}");
        let command_line = format!(
            "cmd.exe /Q /C \"for /L %i in (1,1,8) do @echo {marker}-%i\""
        );
        let spec = terminal::TerminalTaskSpec {
            title: format!("soak-{iteration}"),
            shell_label: "cmd".into(),
            directory: root.clone(),
            command_line,
            env: Default::default(),
        };
        let session_id = editor
            .terminal
            .start_task_session(spec)
            .expect("soak terminal session starts");
        sessions_created += 1;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut output = String::new();
        let finished = loop {
            let update = editor.terminal.poll_task_session(session_id);
            output.push_str(&update.output);
            if let Some(code) = update.finished {
                break code;
            }
            assert!(
                Instant::now() < deadline,
                "soak terminal session {iteration} did not finish: {output}"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(finished, Some(0));
        assert!(
            output.contains(&format!("{marker}-8")),
            "terminal output missing final marker: {output}"
        );
        if iteration % 10 == 0 {
            let ctx = egui::Context::default();
            frame(&mut editor, &ctx, Vec::new());
        }
        assert!(editor.terminal.close_session_by_id(session_id));
        peak_sessions = peak_sessions.max(editor.terminal.session_infos().len());
        if iteration == 15 {
            warmup_memory = Some(process_memory_kb());
            warmup_handles = Some(process_handle_count());
        }
        iteration += 1;
    }
    assert!(editor.terminal.session_infos().is_empty());
    std::thread::sleep(Duration::from_millis(150));
    let final_memory = process_memory_kb();
    let baseline = warmup_memory.unwrap_or(final_memory);
    let growth_mb = final_memory.1.saturating_sub(baseline.1) as f64 / 1024.0;
    let final_handles = process_handle_count();
    let handle_growth = final_handles.saturating_sub(warmup_handles.unwrap_or(final_handles));
    println!(
        "SOAK terminal iterations={} seconds={:.1} sessions_created={} peak_sessions={} rss_mb={} private_mb={} growth_mb={:.1} handles={} growth_handles={}",
        iteration,
        clock.started.elapsed().as_secs_f64(),
        sessions_created,
        peak_sessions,
        final_memory.0 / 1024,
        final_memory.1 / 1024,
        growth_mb,
        final_handles,
        handle_growth
    );
    assert!(peak_sessions <= 1);
    assert!(
        growth_mb < SOAK_MEMORY_BUDGET_MB,
        "terminal soak leaked memory: {growth_mb:.1} MB growth after warmup"
    );
    assert!(
        handle_growth <= 16,
        "terminal soak leaked handles: {handle_growth} handles grew after warmup"
    );
    cleanup(&base);
}

#[test]
#[ignore = "long-running soak test; configure NOVA_SOAK_SECONDS and NOVA_SOAK_ITERATIONS"]
fn soak_git_status_diff_and_commit_cycles() {
    let base = temp_dir("git");
    let repo = base.join("repo");
    let template = base.join("template");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&template).unwrap();
    let template_arg = format!("--template={}", template.display());
    let git = |args: &[&str]| {
        crate::git::run_git(&repo, args).expect("git command succeeds during soak");
    };
    git(&["init", "-q", "-b", "main", &template_arg]);
    git(&["config", "user.name", "Nova soak"]);
    git(&["config", "user.email", "nova-soak@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.autocrlf", "false"]);
    let path = repo.join("file.txt");
    fs::write(&path, "line 0\nline 1\nline 2\n").unwrap();
    git(&["add", "-A"]);
    let commit = |message: &str| {
        let output = crate::git::run_git_raw(
            &repo,
            &[
                "-c",
                "user.name=Nova soak",
                "-c",
                "user.email=nova-soak@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                message,
            ],
        )
        .expect("git commit runs");
        assert!(
            output.status.success(),
            "git commit failed: {}",
            crate::git::failure_detail(&output)
        );
    };
    commit("initial");
    let clock = SoakClock::new();
    let mut iteration = 0usize;
    let mut warmup_memory = None;
    while clock.continue_after(iteration) {
        fs::write(
            &path,
            format!("line 0\nline 1 changed {iteration}\nline 2\nline {iteration}\n"),
        )
        .unwrap();
        let diff = crate::git::file_diff(&repo, "file.txt", false)
            .expect("diff generated during soak");
        assert!(!diff.hunks.is_empty());
        crate::git::stage_path(&repo, "file.txt").expect("stage during soak");
        let staged = crate::git::file_diff(&repo, "file.txt", true).expect("staged diff");
        assert!(!staged.hunks.is_empty());
        commit(&format!("soak commit {iteration}"));
        let status = crate::git::repo_status(&repo).expect("status during soak");
        assert!(status.entries.is_empty(), "clean repo expected after commit");
        if iteration % 20 == 0 {
            let history = crate::git::commit_graph(&repo, 100).expect("history during soak");
            assert!(history.len() >= 2);
            let raw = crate::git::run_git_raw(
                &repo,
                &["gc", "--auto", "--quiet"],
            )
            .expect("git gc runs");
            assert!(raw.status.success());
        }
        if iteration == 15 {
            warmup_memory = Some(process_memory_kb());
        }
        iteration += 1;
    }
    let final_memory = process_memory_kb();
    let baseline = warmup_memory.unwrap_or(final_memory);
    let growth_mb = final_memory.1.saturating_sub(baseline.1) as f64 / 1024.0;
    println!(
        "SOAK git iterations={} seconds={:.1} commits={} rss_mb={} private_mb={} growth_mb={:.1} handles={}",
        iteration,
        clock.started.elapsed().as_secs_f64(),
        iteration + 1,
        final_memory.0 / 1024,
        final_memory.1 / 1024,
        growth_mb,
        process_handle_count()
    );
    assert!(
        growth_mb < SOAK_MEMORY_BUDGET_MB,
        "git soak leaked memory: {growth_mb:.1} MB growth after warmup"
    );
    cleanup(&base);
}

#[test]
#[ignore = "long-running soak test; configure NOVA_SOAK_SECONDS and NOVA_SOAK_ITERATIONS"]
fn soak_lsp_document_sync_and_restart_cycles() {
    let base = temp_dir("lsp");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    let file = root.join("main.rs");
    fs::write(&file, "fn fixture() {}\nlet value = 1;\n").unwrap();
    let file = fs::canonicalize(&file).unwrap();
    let log = base.join("transcript.jsonl");
    let source = fs::read_to_string(&file).unwrap();
    let mut editor = EditorApp::new_with_config(
        Some(file.clone()),
        source,
        String::new(),
        soak_config(),
        Some(config_dir),
    );
    editor.open_workspace_path(root.clone());
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("lsp_fixture.ps1");
    let script_arg: &'static str =
        Box::leak(script.to_string_lossy().into_owned().into_boxed_str());
    let log_arg: &'static str =
        Box::leak(log.to_string_lossy().into_owned().into_boxed_str());
    let args: &'static [&'static str] = Box::leak(
        vec![
            "-NoLogo",
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            script_arg,
            log_arg,
        ]
        .into_boxed_slice(),
    );
    editor
        .lsp
        .set_server_override_for_test(PathBuf::from("powershell.exe"), args, "fixture-ls");
    editor.sync_lsp_document();
    let pump = |editor: &mut EditorApp| {
        editor.flush_lsp_document_sync();
        editor.lsp.poll();
        editor.sync_document_features();
        editor.poll_lsp_tools();
        editor.sync_lsp_diagnostics();
    };
    let wait_connected = |editor: &mut EditorApp, label: &str, min_diagnostics: usize| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            pump(editor);
            if editor.lsp.state == LspStatus::Connected
                && editor.lsp.diagnostics().len() >= min_diagnostics
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {label}: state={:?} status={} error={:?} logs={:?}",
                editor.lsp.state,
                editor.status,
                editor.lsp.error_detail(),
                editor.lsp.server_logs()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_connected(&mut editor, "initial fixture connection", 3);
    let clock = SoakClock::new();
    let mut iteration = 0usize;
    let mut restarts = 0usize;
    let mut warmup_memory = None;
    while clock.continue_after(iteration) {
        editor.insert_text(&format!("// soak edit {iteration}\n"));
        for _ in 0..5 {
            pump(&mut editor);
            std::thread::sleep(Duration::from_millis(5));
        }
        if iteration % 3 == 0 {
            editor.restart_language_server();
            restarts += 1;
            wait_connected(&mut editor, "fixture restart", 3);
        }
        if iteration == 4 {
            warmup_memory = Some(process_memory_kb());
        }
        iteration += 1;
    }
    let final_memory = process_memory_kb();
    let baseline = warmup_memory.unwrap_or(final_memory);
    let growth_mb = final_memory.1.saturating_sub(baseline.1) as f64 / 1024.0;
    let initializes = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["method"] == "initialize")
        .count();
    println!(
        "SOAK lsp iterations={} restarts={} initializes={} seconds={:.1} rss_mb={} private_mb={} growth_mb={:.1} handles={}",
        iteration,
        restarts,
        initializes,
        clock.started.elapsed().as_secs_f64(),
        final_memory.0 / 1024,
        final_memory.1 / 1024,
        growth_mb,
        process_handle_count()
    );
    assert!(initializes >= restarts + 1);
    assert!(
        growth_mb < SOAK_MEMORY_BUDGET_MB,
        "LSP soak leaked memory: {growth_mb:.1} MB growth after warmup"
    );
    editor.lsp.deactivate_document();
    pump(&mut editor);
    cleanup(&base);
}

#[test]
#[ignore = "long-running soak test; configure NOVA_SOAK_SECONDS and NOVA_SOAK_ITERATIONS"]
fn soak_ai_session_repeated_provider_turns() {
    let base = temp_dir("ai");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    let script = root.join("fake-ai.cmd");
    fs::write(
        &script,
        "@echo off\r\necho {\"type\":\"message\",\"message\":\"soak-ai-response\"}\r\n",
    )
    .unwrap();
    let mut config = soak_config();
    config.ai.provider = AiProvider::CustomCommand;
    config.ai.command = script.to_string_lossy().into_owned();
    config.ai.arguments.clear();
    config.ai.retries = 0;
    config.ai.timeout_secs = 20;
    config.ai.inline_completion = false;
    let mut editor = EditorApp::new_with_config(
        Some(root.join("main.rs")),
        "fn main() {}\n".to_owned(),
        String::new(),
        config,
        Some(config_dir),
    );
    editor.open_workspace_path(root.clone());
    editor.approve_workspace_trust();
    let clock = SoakClock::new();
    let mut iteration = 0usize;
    let mut warmup_memory = None;
    while clock.continue_after(iteration) {
        let before = editor.ai_chat.messages.len();
        editor.ai_chat.input = format!("soak prompt {iteration}");
        editor.send_ai_chat();
        assert!(
            editor.ai_chat.pending,
            "AI request did not start: {}",
            editor.status
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        while editor.ai_chat.pending {
            editor.poll_ai_chat();
            assert!(
                Instant::now() < deadline,
                "AI soak turn {iteration} timed out: {}",
                editor.status
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            editor.ai_chat.messages.len() >= before + 2,
            "AI turn did not record messages: {}",
            editor.status
        );
        assert!(
            editor
                .ai_chat
                .messages
                .last()
                .is_some_and(|message| message.content.contains("soak-ai-response")),
            "AI soak response missing: {:?}",
            editor.ai_chat.messages.last()
        );
        if iteration % 10 == 0 {
            editor.ai_workspace.threads.save(&root).unwrap();
            let reloaded = crate::ai::threads::AiThreadStore::load(&root).unwrap();
            assert!(!reloaded.threads.is_empty());
        }
        if iteration == 10 {
            warmup_memory = Some(process_memory_kb());
        }
        iteration += 1;
    }
    let final_memory = process_memory_kb();
    let baseline = warmup_memory.unwrap_or(final_memory);
    let growth_mb = final_memory.1.saturating_sub(baseline.1) as f64 / 1024.0;
    println!(
        "SOAK ai iterations={} seconds={:.1} messages={} threads={} rss_mb={} private_mb={} growth_mb={:.1} handles={}",
        iteration,
        clock.started.elapsed().as_secs_f64(),
        editor.ai_chat.messages.len(),
        editor.ai_workspace.threads.threads.len(),
        final_memory.0 / 1024,
        final_memory.1 / 1024,
        growth_mb,
        process_handle_count()
    );
    assert!(
        growth_mb < SOAK_MEMORY_BUDGET_MB,
        "AI soak leaked memory: {growth_mb:.1} MB growth after warmup"
    );
    cleanup(&base);
}
