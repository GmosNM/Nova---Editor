use super::*;
use std::{thread, time::Instant};

#[test]
fn completion_token_and_candidates_match_paths_case_insensitively() {
    let root = std::env::temp_dir().join(format!(
        "nova-terminal-completion-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("Alpha")).unwrap();
    std::fs::create_dir_all(root.join("My Folder")).unwrap();
    std::fs::write(root.join("alpha-file.txt"), "x").unwrap();

    let line: Vec<char> = "cd al".chars().collect();
    let token = current_completion_token(&line, line.len()).unwrap();
    assert_eq!(token.value, "al");
    assert!(token.has_previous_token);
    let candidates = path_completion_candidates(&token, Some(&root)).unwrap();
    let labels: Vec<&str> = candidates
        .iter()
        .map(|candidate| candidate.label.as_str())
        .collect();
    assert_eq!(labels, vec!["Alpha\\", "alpha-file.txt"]);
    assert!(candidates[0].is_dir);
    assert_eq!(candidates[0].replacement, "Alpha\\");
    assert_eq!(candidates[1].replacement, "alpha-file.txt");

    let quoted: Vec<char> = "cd \"my f".chars().collect();
    let quoted_token = current_completion_token(&quoted, quoted.len()).unwrap();
    assert_eq!(quoted_token.value, "my f");
    assert_eq!(quoted_token.quote, Some('"'));
    assert!(quoted_token.quote_open);
    let quoted_candidates = path_completion_candidates(&quoted_token, Some(&root)).unwrap();
    assert_eq!(quoted_candidates.len(), 1);
    assert_eq!(quoted_candidates[0].replacement, "\"My Folder\\");

    let first: Vec<char> = "al".chars().collect();
    let first_token = current_completion_token(&first, first.len()).unwrap();
    assert!(!first_token.has_previous_token);
    assert!(!is_path_completion_context(
        &first_token.value,
        first_token.has_previous_token
    ));
    let dot: Vec<char> = ".\\al".chars().collect();
    let dot_token = current_completion_token(&dot, dot.len()).unwrap();
    assert!(is_path_completion_context(
        &dot_token.value,
        dot_token.has_previous_token
    ));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn completion_directory_matching_uses_cwd_and_supports_quotes() {
    let root = std::env::temp_dir().join(format!(
        "nova-terminal-cwd-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let subdir = root.join("sub dir");
    std::fs::create_dir_all(&subdir).unwrap();
    std::fs::write(subdir.join("report.txt"), "x").unwrap();
    let canonical_root = std::fs::canonicalize(&root).unwrap();
    let canonical_subdir = std::fs::canonicalize(&subdir).unwrap();

    assert_eq!(
        command_changes_directory("cd \"sub dir\"", Some(&canonical_root)),
        Some(canonical_subdir.clone())
    );
    assert_eq!(
        command_changes_directory(
            &format!("Set-Location -LiteralPath '{}'", canonical_subdir.display()),
            None
        ),
        Some(canonical_subdir.clone())
    );
    assert_eq!(
        command_changes_directory("cd ..", Some(&canonical_subdir)),
        Some(canonical_root.clone())
    );
    assert_eq!(
        command_changes_directory("cd $env:TEMP", Some(&canonical_root)),
        None
    );
    let line: Vec<char> = "cd s".chars().collect();
    let token = current_completion_token(&line, line.len()).unwrap();
    let candidates = path_completion_candidates(&token, Some(&canonical_root)).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].replacement, "'sub dir\\");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn terminal_panel_top_border_can_be_dragged_to_resize() {
    let mut terminal = Terminal::default();
    terminal.open = true;
    let ctx = egui::Context::default();
    let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
    let frame = |terminal: &mut Terminal| {
        let mut rect = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 480.0),
                )),
                ..Default::default()
            },
            |ui| rect = terminal.show_panel(ui, &ctx, &palette).rect,
        );
        output.textures_delta.clear();
        rect
    };
    let initial = frame(&mut terminal);
    let stable = frame(&mut terminal);
    assert!(initial.height() >= 150.0);
    assert!(stable.height() >= 150.0);
    assert!((stable.height() - initial.height()).abs() <= 200.0);
}

#[test]
fn utf8_helper_handles_split_chunks() {
    let mut pending = Vec::new();
    let bytes = "世界 ok".as_bytes();
    let first = decode_utf8_chunk(&mut pending, &bytes[..2]);
    assert!(first.is_empty());
    let second = decode_utf8_chunk(&mut pending, &bytes[2..5]);
    let rest = decode_utf8_chunk(&mut pending, &bytes[5..]);
    assert_eq!(format!("{first}{second}{rest}"), "世界 ok");
}

#[test]
fn project_session_starts_in_requested_directory_without_changing_existing_session() {
    let directory = std::env::temp_dir();
    let expected = std::fs::canonicalize(&directory).unwrap();
    let mut terminal = Terminal::default();
    terminal.open = true;
    terminal.create_pty_session();
    let first = terminal.active_session.unwrap();
    terminal
        .run_in_new_session(&directory, "Write-Output ('project-dir-' + (Get-Location).Path)")
        .unwrap();
    assert!(terminal.open);
    assert_ne!(terminal.active_session, Some(first));
    let session = terminal.pty_sessions.last_mut().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let displayed = expected
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    let needle_dir = displayed.to_lowercase();
    let mut output = String::new();
    while Instant::now() < deadline {
        session.poll_results();
        output = session.emulator.plain_text();
        let lower = output.to_lowercase();
        if lower.contains("project-dir-") && lower.contains(&needle_dir) {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let lower = output.to_lowercase();
    assert!(
        lower.contains("project-dir-") && lower.contains(&needle_dir),
        "project command did not run in {}: {output}",
        directory.display()
    );
    assert_eq!(terminal.pty_sessions.len(), 2);
}

#[test]
fn interactive_pty_session_runs_commands_resizes_exits_and_restarts() {
    let mut session = PtySession::new(1, Some(std::env::temp_dir()), &TerminalConfig::default());
    let wait_for = |session: &mut PtySession, needle: &str, timeout: Duration| {
        let deadline = Instant::now() + timeout;
        let mut last = String::new();
        while Instant::now() < deadline {
            session.poll_results();
            last = session.emulator.plain_text();
            if last.contains(needle) {
                return last;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("PTY output did not contain {needle:?}: {last}");
    };

    session.send_input(b"Write-Output ('pty-' + 'ready')\r");
    let output = wait_for(&mut session, "pty-ready", Duration::from_secs(20));
    assert!(session.alive, "shell exited early: {output}");

    session.resize(100, 20);
    assert_eq!(session.emulator.cols(), 100);
    assert_eq!(session.emulator.rows(), 20);
    session.send_input(b"Write-Output ('after-' + 'resize')\r");
    wait_for(&mut session, "after-resize", Duration::from_secs(10));

    session.send_input(b"exit\r");
    let deadline = Instant::now() + Duration::from_secs(10);
    while session.alive && Instant::now() < deadline {
        session.poll_results();
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!session.alive, "shell did not exit");

    session.restart();
    assert!(session.alive);
    session.send_input(b"Write-Output ('restart-' + 'ok')\r");
    wait_for(&mut session, "restart-ok", Duration::from_secs(20));
}

#[test]
fn link_tokens_parse_urls_and_file_locations() {
    assert_eq!(
        resolve_link_token("https://example.com/docs?q=1", None),
        Some(TerminalOpenRequest::Url(
            "https://example.com/docs?q=1".to_owned()
        ))
    );
    let (base, line, col) = split_line_col(r"C:\work\main.rs:12:5");
    assert_eq!(base, r"C:\work\main.rs");
    assert_eq!((line, col), (Some(12), Some(5)));
    let (base, line, col) = split_line_col(r"C:\work\main.rs");
    assert_eq!(base, r"C:\work\main.rs");
    assert_eq!((line, col), (None, None));
    let (base, line, _) = split_line_col("src/main.rs:8");
    assert_eq!(base, "src/main.rs");
    assert_eq!(line, Some(8));
    assert_eq!(
        split_line_col("http://localhost:3000"),
        ("http://localhost:3000", None, None)
    );
}

#[test]
fn relative_link_tokens_resolve_against_session_directory() {
    let directory = std::env::temp_dir().join(format!(
        "nova-terminal-link-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("sample.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    let resolved = resolve_link_token("sample.rs:3:2", Some(&directory));
    match resolved {
        Some(TerminalOpenRequest::File { path, line, col }) => {
            assert_eq!(
                path,
                normalize_terminal_path(std::fs::canonicalize(&file).unwrap())
            );
            assert_eq!((line, col), (Some(3), Some(2)));
        }
        other => panic!("unexpected link resolution: {other:?}"),
    }
    assert_eq!(
        resolve_link_token("missing.rs:3", Some(&directory)),
        None
    );
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn shell_profiles_choose_command_lines() {
    assert_eq!(
        TerminalConfig::default().command_line(),
        "powershell.exe -NoLogo"
    );
    let pwsh = TerminalConfig {
        shell: TerminalShell::Pwsh,
        custom_command: String::new(),
        ..TerminalConfig::default()
    };
    assert_eq!(pwsh.command_line(), "pwsh.exe -NoLogo");
    let cmd = TerminalConfig {
        shell: TerminalShell::Cmd,
        custom_command: String::new(),
        ..TerminalConfig::default()
    };
    assert_eq!(cmd.command_line(), "cmd.exe");
    let custom = TerminalConfig {
        shell: TerminalShell::Custom,
        custom_command: "nu.exe --login".to_owned(),
        ..TerminalConfig::default()
    };
    assert_eq!(custom.command_line(), "nu.exe --login");
    assert_eq!(
        shell_display_name(TerminalShell::Custom, &custom.custom_command),
        "nu"
    );
    assert!(terminal_paths_equal(
        Path::new(r"C:\Work\Project"),
        Path::new(r"c:\work\project")
    ));
}

fn test_session(id: u64) -> PtySession {
    let (sender, _requests) = std::sync::mpsc::channel();
    let (_events, receiver) = std::sync::mpsc::channel();
    PtySession {
        id,
        title: format!("test {id}"),
        shell: TerminalShell::PowerShell,
        custom_shell: String::new(),
        shell_label: "test".into(),
        profile_id: "test".into(),
        profile_name: "test".into(),
        profile_color: String::new(),
        profile_icon: String::new(),
        profile_env: BTreeMap::new(),
        remote: false,
        shell_integration: false,
        scrollback_limit: 2000,
        commands: Vec::new(),
        running_command: None,
        command_started: None,
        last_command: None,
        last_exit_code: None,
        boundary_warning: None,
        bell_behavior: TerminalBellBehavior::Visual,
        bell_flash_until: None,
        pending_bell_audio: false,
        pending_paste: None,
        last_prompt_row: None,
        pending_open: None,
        working_directory: None,
        emulator: emulator::TerminalEmulator::new(100, 30),
        pending_utf8: Vec::new(),
        sender,
        receiver,
        wake: pty::PtyWake::default(),
        alive: false,
        received_output: false,
        follow: true,
        focus_pending: false,
        selection: None,
        input_chars: Vec::new(),
        input_cursor: 0,
        completion: None,
        search_matches: Vec::new(),
        search_cache_key: None,
        search_error: None,
        search_dirty: true,
        search_computed_at: None,
        search_current: None,
        scroll_to_row: None,
        task_mode: false,
        task_output_next_row: 0,
        task_finished_reported: false,
        pid: None,
        active_shell_execution: None,
        active_shell_output: String::new(),
        next_shell_execution_id: 1,
        pending_shell_events: Vec::new(),
    }
}

#[test]
fn queued_output_flushes_when_terminal_opens_and_live_output_feeds_active_session() {
    let mut terminal = Terminal::default();
    terminal.emit_output("\r\n\x1b[91m[LSP] error\x1b[0m\r\n");
    assert!(terminal.pending_output_for_test().contains("[LSP] error"));
    terminal.open = true;
    terminal.pty_sessions.push(test_session(1));
    terminal.active_session = Some(1);
    terminal.flush_pending_output();
    assert!(terminal.pending_output_for_test().is_empty());
    assert!(
        terminal.pty_sessions[0]
            .emulator
            .plain_text()
            .contains("[LSP] error")
    );

    terminal.emit_output("live diagnostic");
    assert!(
        terminal.pty_sessions[0]
            .emulator
            .plain_text()
            .contains("live diagnostic")
    );
}

#[test]
fn queued_output_waits_for_new_session_to_receive_initial_shell_output() {
    let mut terminal = Terminal::default();
    let mut session = test_session(1);
    session.alive = true;
    terminal.open = true;
    terminal.pty_sessions.push(session);
    terminal.active_session = Some(1);
    terminal.emit_output("before shell output");
    terminal.flush_pending_output();
    assert!(terminal.pending_output_for_test().contains("before shell output"));
    assert!(
        !terminal.pty_sessions[0]
            .emulator
            .plain_text()
            .contains("before shell output")
    );
    terminal.emit_output("still queued");
    assert!(terminal.pending_output_for_test().contains("still queued"));
    let before_ready = terminal.pty_sessions[0].emulator.plain_text();
    assert!(!before_ready.contains("before shell output"), "{before_ready:?}");
    assert!(!before_ready.contains("still queued"), "{before_ready:?}");

    terminal.pty_sessions[0].received_output = true;
    terminal.flush_pending_output();
    assert!(terminal.pending_output_for_test().is_empty());
    let text = terminal.pty_sessions[0].emulator.plain_text();
    assert!(text.contains("before shell output"));
    assert!(text.contains("still queued"));
}

#[test]
fn terminal_arrow_keys_stay_focused_and_move_completion_selection() {
    let mut terminal = Terminal::default();
    terminal.open = true;
    let mut session = test_session(1);
    session.focus_pending = true;
    session.completion = Some(CompletionState {
        start: 0,
        end: 0,
        candidates: vec![
            PathCandidate {
                label: "first".into(),
                replacement: "first".into(),
                is_dir: false,
            },
            PathCandidate {
                label: "second".into(),
                replacement: "second".into(),
                is_dir: false,
            },
        ],
        selected: 0,
    });
    terminal.pty_sessions.push(session);
    terminal.active_session = Some(1);
    let ctx = egui::Context::default();
    let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
    let frame = |terminal: &mut Terminal, events: Vec<egui::Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let _ = ui.button("focusable decoy");
                terminal.show(ui, &ctx, &palette);
            },
        );
        output.textures_delta.clear();
    };

    frame(&mut terminal, Vec::new());
    let terminal_focus = ctx.memory(|memory| memory.focused()).expect("terminal focus");
    frame(&mut terminal, Vec::new());
    frame(
        &mut terminal,
        vec![egui::Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(terminal_focus));
    assert_eq!(
        terminal.pty_sessions[0]
            .completion
            .as_ref()
            .expect("completion open")
            .selected,
        1
    );
}

#[test]
fn link_token_at_handles_quoted_paths_with_spaces() {
    let directory = std::env::temp_dir().join(format!(
        "nova-terminal-quoted-link-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("my file.txt");
    std::fs::write(&file, "x").unwrap();
    let mut session = PtySession::new(
        1,
        Some(directory.clone()),
        &TerminalConfig::default(),
    );
    session
        .emulator
        .feed(&format!("\"{}\" ok\r\n", file.display()));
    let row = 0;
    let col = 3;
    let (_, _, token) = link_token_at(&session, row, col).expect("quoted token");
    assert_eq!(token, file.display().to_string());
    assert!(matches!(
        resolve_link_token(&token, Some(&directory)),
        Some(TerminalOpenRequest::File { .. })
    ));
    drop(session);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn terminal_search_spans_visible_split_panes_and_clears_hidden_sessions() {
    let mut first = test_session(1);
    first.emulator.feed("alpha one\r\nalpha two\r\n");
    let mut second = test_session(2);
    second.emulator.feed("alpha three\r\n");
    let first_matches = first.emulator.find_matches("alpha", false);
    let second_matches = second.emulator.find_matches("alpha", false);
    assert_eq!(first_matches.len(), 2);
    assert_eq!(second_matches.len(), 1);
    let mut terminal = Terminal::default();
    terminal.open = true;
    terminal.pty_sessions.push(first);
    terminal.pty_sessions.push(second);
    terminal.active_session = Some(1);
    terminal.split = true;
    terminal.split_session = Some(2);
    terminal.search_open = true;
    terminal.search_query = "alpha".to_owned();

    terminal.sync_search_matches();
    assert_eq!(terminal.search_total, 3);
    assert_eq!(terminal.pty_sessions[0].search_matches, first_matches);
    assert_eq!(terminal.pty_sessions[1].search_matches, second_matches);

    terminal.assign_search_current();
    assert_eq!(
        terminal.pty_sessions[0].search_current,
        Some(first_matches[0])
    );
    assert_eq!(
        terminal.pty_sessions[0].scroll_to_row,
        Some(first_matches[0].row)
    );
    assert!(!terminal.pty_sessions[0].follow);
    assert!(terminal.pty_sessions[1].search_current.is_none());

    terminal.search_index = 1;
    terminal.search_needs_scroll = true;
    terminal.sync_search_matches();
    terminal.assign_search_current();
    assert_eq!(
        terminal.pty_sessions[0].search_current,
        Some(first_matches[1])
    );
    assert_eq!(
        terminal.pty_sessions[0].scroll_to_row,
        Some(first_matches[1].row)
    );

    terminal.search_index = 2;
    terminal.search_needs_scroll = true;
    terminal.sync_search_matches();
    terminal.assign_search_current();
    assert!(terminal.pty_sessions[0].search_current.is_none());
    assert_eq!(
        terminal.pty_sessions[1].search_current,
        Some(second_matches[0])
    );
    assert_eq!(
        terminal.pty_sessions[1].scroll_to_row,
        Some(second_matches[0].row)
    );

    terminal.search_index = 3;
    terminal.sync_search_matches();
    assert_eq!(terminal.search_index, 0);
    assert!(terminal.search_needs_scroll);

    terminal.split = false;
    terminal.sync_search_matches();
    assert_eq!(terminal.search_total, 2);
    assert_eq!(terminal.pty_sessions[0].search_matches, first_matches);
    assert!(terminal.pty_sessions[1].search_matches.is_empty());
    assert!(terminal.pty_sessions[1].search_cache_key.is_none());
    assert!(terminal.pty_sessions[1].search_computed_at.is_none());
    assert!(terminal.pty_sessions[1].search_current.is_none());

    terminal.search_query = "two".to_owned();
    terminal.search_index = 1;
    terminal.sync_search_matches();
    assert_eq!(terminal.search_index, 0);
    assert_eq!(terminal.search_total, 1);
    assert_eq!(terminal.pty_sessions[0].search_matches.len(), 1);

    terminal.close_search();
    assert!(!terminal.search_open);
    assert_eq!(terminal.search_total, 0);
    assert!(terminal.pty_sessions[0].search_matches.is_empty());
    assert!(terminal.pty_sessions[0].search_cache_key.is_none());
    assert!(terminal.pty_sessions[0].search_computed_at.is_none());
    assert!(terminal.pty_sessions[0].search_current.is_none());
}

#[test]
fn terminal_search_text_edit_takes_focus_and_updates_query() {
    let mut terminal = Terminal::default();
    terminal.search_open = true;
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(800.0, 200.0));
    let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                terminal.show_search_bar(ui, &palette);
            });
        },
    );
    output.textures_delta.clear();
    let pos = Pos2::new(110.0, 20.0);
    for pressed in [true, false] {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::default(),
                    },
                ],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    terminal.show_search_bar(ui, &palette);
                });
            },
        );
        output.textures_delta.clear();
    }
    assert!(
        ctx.memory(|memory| memory.focused().is_some()),
        "clicking terminal search input did not focus it"
    );
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::Text("token".into())],
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                terminal.show_search_bar(ui, &palette);
            });
        },
    );
    output.textures_delta.clear();
    assert_eq!(terminal.search_query, "token");
    assert!(terminal.search_focused);

    terminal.active_session = Some(1);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                terminal.show_search_bar(ui, &palette);
            });
        },
    );
    output.textures_delta.clear();
    assert!(!terminal.search_open, "Escape should close terminal search");
    assert!(!terminal.search_focused);
    assert!(terminal.focus_pending);
}

#[test]
fn terminal_search_escape_returns_focus_to_active_pane() {
    let mut terminal = Terminal::default();
    terminal.open = true;
    terminal.pty_sessions = vec![test_session(1), test_session(2)];
    terminal.active_session = Some(2);
    terminal.split_session = Some(1);
    terminal.split = true;
    terminal.search_open = true;
    terminal.search_focus_requested = true;
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(1000.0, 700.0));
    let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
    let frame = |terminal: &mut Terminal, events: Vec<egui::Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                terminal.show_panel(ui, &ctx, &palette);
            },
        );
        output.textures_delta.clear();
    };
    frame(&mut terminal, Vec::new());
    frame(&mut terminal, vec![egui::Event::Text("token".into())]);
    assert_eq!(terminal.search_query, "token");
    assert!(terminal.search_focused);
    let search_focus = ctx.memory(|memory| memory.focused()).expect("search focus");
    frame(
        &mut terminal,
        vec![egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(!terminal.search_open, "Escape should close terminal search");
    assert!(terminal.input_focused, "terminal input should be focused after Escape");
    let pane_focus = ctx.memory(|memory| memory.focused());
    assert!(pane_focus.is_some());
    assert_ne!(pane_focus, Some(search_focus));
    frame(&mut terminal, Vec::new());
    frame(&mut terminal, vec![egui::Event::Text("after".into())]);
    assert!(terminal.input_focused);
    assert_eq!(ctx.memory(|memory| memory.focused()), pane_focus);
}

#[test]
fn terminal_search_throttles_live_output_and_recomputes_when_dirty() {
    let mut session = test_session(7);
    session.alive = true;
    session.emulator.feed("needle first\r\n");
    session.refresh_search("needle", false);
    assert_eq!(session.search_matches.len(), 1);
    assert!(!session.search_dirty);
    assert!(session.search_computed_at.is_some());

    session.emulator.feed("needle second\r\n");
    session.search_dirty = true;
    session.refresh_search("needle", false);
    assert_eq!(
        session.search_matches.len(),
        1,
        "throttled refresh keeps the previous matches briefly"
    );
    assert!(
        session.search_dirty,
        "dirty search stays queued until the throttle window passes"
    );

    session.search_computed_at = Some(Instant::now() - Duration::from_millis(250));
    session.refresh_search("needle", false);
    assert_eq!(session.search_matches.len(), 2);
    assert!(!session.search_dirty);
    let refreshed_at = session.search_computed_at;

    session.refresh_search("needle", false);
    assert_eq!(session.search_matches.len(), 2);
    assert_eq!(session.search_computed_at, refreshed_at);

    session.resize(80, 20);
    assert!(session.search_dirty);
    assert!(session.search_matches.is_empty());
    assert!(session.search_computed_at.is_none());
    session.refresh_search("needle", false);
    assert_eq!(session.search_matches.len(), 2);
}

fn collect_terminal_text(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(text) => out.push(text.galley.job.text.clone()),
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_terminal_text(shape, out);
            }
        }
        _ => {}
    }
}

fn terminal_painted_text(output: &egui::FullOutput) -> String {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_terminal_text(&clipped.shape, &mut texts);
    }
    texts.join("\n")
}

#[test]
fn terminal_regex_search_reports_matches_and_invalid_patterns() {
    let mut session = test_session(1);
    session.emulator.feed("Alpha 12\r\nbeta 7\r\nalpha 99\r\n");
    session.refresh_search_with(r"alpha\s+\d+", false, true);
    assert!(session.search_error.is_none());
    assert_eq!(session.search_matches.len(), 2);

    session.search_dirty = true;
    session.refresh_search_with("(", false, true);
    assert!(session.search_matches.is_empty());
    assert!(
        session
            .search_error
            .as_deref()
            .is_some_and(|error| error.contains("Invalid search regex"))
    );

    session.search_dirty = true;
    session.refresh_search_with("alpha", true, false);
    assert!(session.search_error.is_none());
    assert_eq!(session.search_matches.len(), 1);

    session.search_dirty = true;
    session.refresh_search_with("", true, false);
    assert!(session.search_matches.is_empty());
    assert!(session.search_error.is_none());
}

#[test]
fn terminal_links_support_ranges_anchors_file_uris_and_confirmation() {
    let directory = std::env::temp_dir().join(format!(
        "nova-terminal-links-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("sample.rs");
    std::fs::write(&file, "fn main() {\n    let value = 1;\n}\n").unwrap();
    let canonical = normalize_terminal_path(std::fs::canonicalize(&file).unwrap());

    assert_eq!(
        resolve_link_token("https://example.com/docs", Some(&directory)),
        Some(TerminalOpenRequest::Url(
            "https://example.com/docs".to_owned()
        ))
    );
    assert_eq!(
        resolve_link_token("ssh://host/repo", Some(&directory)),
        Some(TerminalOpenRequest::ConfirmUrl(
            "ssh://host/repo".to_owned()
        ))
    );
    match resolve_link_token("sample.rs#L1-L3", Some(&directory)) {
        Some(TerminalOpenRequest::FileRange {
            path,
            start_line,
            start_col,
            end_line,
        }) => {
            assert_eq!(path, canonical);
            assert_eq!((start_line, start_col, end_line), (1, None, 3));
        }
        other => panic!("unexpected range resolution: {other:?}"),
    }
    match resolve_link_token("sample.rs:2-3", Some(&directory)) {
        Some(TerminalOpenRequest::FileRange {
            path,
            start_line,
            end_line,
            ..
        }) => {
            assert_eq!(path, canonical);
            assert_eq!((start_line, end_line), (2, 3));
        }
        other => panic!("unexpected colon range resolution: {other:?}"),
    }
    match resolve_link_token("sample.rs#main", Some(&directory)) {
        Some(TerminalOpenRequest::FileAnchor { path, anchor }) => {
            assert_eq!(path, canonical);
            assert_eq!(anchor, "main");
        }
        other => panic!("unexpected anchor resolution: {other:?}"),
    }
    let display = canonical.to_string_lossy().replace('\\', "/");
    let uri = format!("file:///{display}");
    match resolve_link_token(&uri, Some(&directory)) {
        Some(TerminalOpenRequest::File { path, line, col }) => {
            assert_eq!(path, canonical);
            assert_eq!((line, col), (None, None));
        }
        other => panic!("unexpected file uri resolution: {other:?}"),
    }

    let mut terminal = Terminal::default();
    terminal.request_url_confirmation("ssh://host/repo".into());
    assert_eq!(terminal.pending_url_confirmation(), Some("ssh://host/repo"));
    let ctx = egui::Context::default();
    let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 600.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw.clone(), |_| terminal.show_terminal_dialogs(&ctx, &palette));
    output.textures_delta.clear();
    output = ctx.run_ui(raw, |_| terminal.show_terminal_dialogs(&ctx, &palette));
    output.textures_delta.clear();
    let text = terminal_painted_text(&output);
    assert!(text.contains("Open external link?"), "{text}");
    assert!(text.contains("ssh://host/repo"), "{text}");
    terminal.set_shell_config(TerminalConfig::default());
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn paste_normalizes_newlines_bracketed_paste_and_confirmation_modal() {
    let mut session = test_session(1);
    let mut plain = Vec::new();
    paste_into_session(&mut session, "one\r\ntwo\nthree", false, false, &mut plain);
    assert_eq!(plain, b"one\rtwo\rthree");
    assert_eq!(session.input_chars.iter().collect::<String>(), "three");

    let mut bracketed = Vec::new();
    paste_into_session(
        &mut session,
        "first\r\nsecond",
        true,
        false,
        &mut bracketed,
    );
    assert!(bracketed.starts_with(b"\x1b[200~first\rsecond\x1b[201~"));

    session.emulator.feed("\x1b[?1049h");
    let before: String = session.input_chars.iter().collect();
    let mut alt = Vec::new();
    paste_into_session(&mut session, "full\r\nscreen", true, true, &mut alt);
    assert_eq!(alt, b"\x1b[200~full\rscreen\x1b[201~");
    assert_eq!(session.input_chars.iter().collect::<String>(), before);

    let mut terminal = Terminal::default();
    terminal.open = true;
    let mut pending = test_session(2);
    pending.pending_paste = Some("alpha\nbeta".into());
    terminal.pty_sessions.push(pending);
    terminal.active_session = Some(2);
    let ctx = egui::Context::default();
    let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 600.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw.clone(), |ui| {
        let _ = terminal.show_panel(ui, &ctx, &palette);
    });
    output.textures_delta.clear();
    output = ctx.run_ui(raw, |ui| {
        let _ = terminal.show_panel(ui, &ctx, &palette);
    });
    output.textures_delta.clear();
    let text = terminal_painted_text(&output);
    assert!(text.contains("Paste multiple lines?"), "{text}");
    assert!(text.contains("Pasting 2 lines"), "{text}");
}

#[test]
fn terminal_profiles_apply_env_cwd_remote_warning_and_startup_hints() {
    use crate::settings::{TerminalProfile, TerminalShell};
    let root = std::env::temp_dir().join(format!(
        "nova-terminal-profiles-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let root = normalize_terminal_path(std::fs::canonicalize(&root).unwrap());
    let sub = root.join("sub");
    let sub_canonical = normalize_terminal_path(std::fs::canonicalize(&sub).unwrap());
    let root_canonical = root.clone();

    let mut config = TerminalConfig::default();
    config.shell_integration = false;
    config.profiles = vec![
        TerminalProfile {
            id: "dev".into(),
            name: "Cmd Dev".into(),
            shell: TerminalShell::Cmd,
            args: "/Q".into(),
            cwd: "sub".into(),
            env: BTreeMap::from([("NOVA_PROFILE_TEST".into(), "yes".into())]),
            icon: "$".into(),
            color: "#34d399".into(),
            remote: false,
            custom_command: String::new(),
        },
        TerminalProfile {
            id: "second".into(),
            name: "Second".into(),
            shell: TerminalShell::Cmd,
            ..TerminalProfile::default()
        },
    ];
    config.default_profile = "dev".into();
    assert!(config.validate_profiles().is_ok());
    assert_eq!(config.active_profile(None).id, "dev");
    assert_eq!(config.active_profile(Some("SECOND")).id, "second");
    let dev = config.active_profile(Some("dev"));
    assert_eq!(dev.command_line_with(&config), "cmd.exe /Q");
    assert!(!dev.uses_remote_filesystem());
    let wsl = TerminalProfile {
        id: "wsl".into(),
        name: "WSL".into(),
        shell: TerminalShell::Wsl,
        ..TerminalProfile::default()
    };
    assert!(wsl.uses_remote_filesystem());

    let session = PtySession::new_with_profile(1, Some(root.clone()), &config, Some("dev"));
    assert!(session.alive);
    assert_eq!(session.profile_id, "dev");
    assert_eq!(session.profile_name, "Cmd Dev");
    assert_eq!(session.profile_color, "#34d399");
    assert_eq!(session.working_directory.as_deref(), Some(sub_canonical.as_path()));
    assert_eq!(
        session.profile_env.get("NOVA_PROFILE_TEST").map(String::as_str),
        Some("yes")
    );
    assert!(session.boundary_warning.is_none());
    drop(session);

    let mut bad_cwd_config = config.clone();
    bad_cwd_config.profiles[0].cwd = "missing-directory".into();
    let bad_cwd = PtySession::new_with_profile(
        2,
        Some(root.clone()),
        &bad_cwd_config,
        Some("dev"),
    );
    assert_eq!(
        bad_cwd.working_directory.as_deref(),
        Some(root_canonical.as_path())
    );
    assert!(
        bad_cwd
            .emulator
            .plain_text()
            .contains("profile cwd 'missing-directory' was not found"),
        "{}",
        bad_cwd.emulator.plain_text()
    );
    drop(bad_cwd);

    let mut remote_config = config.clone();
    remote_config.profiles[0].remote = true;
    remote_config.profiles[0].cwd = String::new();
    let remote = PtySession::new_with_profile(3, Some(root.clone()), &remote_config, Some("dev"));
    assert!(
        remote
            .boundary_warning
            .as_deref()
            .is_some_and(|warning| warning.contains("Remote filesystem"))
    );
    drop(remote);

    let mut broken_config = config.clone();
    broken_config.profiles = vec![TerminalProfile {
        id: "broken".into(),
        name: "Broken".into(),
        shell: TerminalShell::Custom,
        custom_command: "nova-missing-shell-binary-xyz --login".into(),
        ..TerminalProfile::default()
    }];
    broken_config.default_profile = "broken".into();
    let mut broken = PtySession::new_with_profile(
        4,
        Some(root.clone()),
        &broken_config,
        Some("broken"),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while broken.alive && Instant::now() < deadline {
        broken.poll_results();
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!broken.alive);
    let text = broken.emulator.plain_text();
    assert!(text.contains("[Terminal error:"), "{text}");
    assert!(text.contains("custom shell command"), "{text}");
    assert!(terminal_startup_hint(TerminalShell::Pwsh, false).contains("PowerShell 7"));
    assert!(terminal_startup_hint(TerminalShell::Wsl, true).contains("WSL"));
    drop(broken);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn terminal_bell_visual_audio_and_off_modes() {
    let mut session = test_session(1);
    session.emulator.feed("\x07");
    session.poll_results();
    assert!(session.bell_flash_until.is_some());
    assert!(!session.pending_bell_audio);

    let mut audio = test_session(2);
    audio.bell_behavior = TerminalBellBehavior::Audio;
    audio.emulator.feed("\x07");
    audio.poll_results();
    assert!(audio.pending_bell_audio);
    assert!(audio.bell_flash_until.is_none());

    let mut terminal = Terminal::default();
    terminal.pty_sessions.push(audio);
    terminal.active_session = Some(2);
    terminal.poll_results();
    assert!(terminal.take_bell_audio());
    assert!(!terminal.take_bell_audio());

    let mut off = test_session(3);
    off.bell_behavior = TerminalBellBehavior::Off;
    off.emulator.feed("\x07");
    off.poll_results();
    assert!(off.bell_flash_until.is_none());
    assert!(!off.pending_bell_audio);
}

#[test]
fn terminal_tabs_split_ratio_persist_and_restore_session() {
    use crate::settings::{SessionTerminalTab, TerminalProfile, TerminalShell};
    let root = std::env::temp_dir().join(format!(
        "nova-terminal-restore-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let root = normalize_terminal_path(std::fs::canonicalize(&root).unwrap());
    let sub = root.join("sub");
    let sub_canonical = normalize_terminal_path(std::fs::canonicalize(&sub).unwrap());
    let mut config = TerminalConfig::default();
    config.shell_integration = false;
    config.profiles = vec![
        TerminalProfile {
            id: "one".into(),
            name: "Tab One".into(),
            shell: TerminalShell::Cmd,
            ..TerminalProfile::default()
        },
        TerminalProfile {
            id: "two".into(),
            name: "Tab Two".into(),
            shell: TerminalShell::Cmd,
            ..TerminalProfile::default()
        },
    ];
    config.default_profile = "one".into();
    let mut terminal = Terminal::with_config(config);
    let tabs = vec![
        SessionTerminalTab {
            profile_id: "one".into(),
            title: "Saved title".into(),
            color: "#34d399".into(),
            cwd: Some(sub.clone()),
        },
        SessionTerminalTab {
            profile_id: "two".into(),
            title: "Second title".into(),
            color: "#f87171".into(),
            cwd: None,
        },
    ];
    assert!(terminal.restore_session(&tabs, 1, true, Some(0.65)));
    assert_eq!(terminal.pty_sessions.len(), 2);
    assert_eq!(terminal.active_session, Some(2));
    assert_eq!(terminal.split_session, Some(1));
    assert!(terminal.split);
    assert!((terminal.split_ratio - 0.65).abs() < 0.001);
    assert_eq!(terminal.pty_sessions[0].title, "Saved title");
    assert_eq!(terminal.pty_sessions[0].profile_id, "one");
    assert_eq!(terminal.pty_sessions[0].profile_color, "#34d399");
    assert_eq!(
        terminal.pty_sessions[0].working_directory.as_deref(),
        Some(sub_canonical.as_path())
    );
    assert_eq!(terminal.pty_sessions[1].title, "Second title");
    assert_eq!(terminal.pty_sessions[1].profile_id, "two");
    let saved = terminal.tab_states();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].title, "Saved title");
    assert_eq!(saved[0].profile_id, "one");
    assert_eq!(saved[0].color, "#34d399");
    assert_eq!(saved[0].cwd.as_deref(), Some(sub_canonical.as_path()));
    assert_eq!(terminal.active_tab_index(), 1);
    assert!(terminal.split_enabled());

    terminal.rename_session(1, "  Renamed tab  ");
    terminal.set_session_color(1, "#a78bfa");
    assert!(terminal.move_session(2, -1));
    assert_eq!(terminal.pty_sessions[0].profile_id, "two");
    assert_eq!(terminal.pty_sessions[1].title, "Renamed tab");
    assert_eq!(terminal.pty_sessions[1].profile_color, "#a78bfa");
    assert!(terminal.focus_session(1));
    assert_eq!(terminal.active_session, Some(1));
    let duplicate = terminal.duplicate_session(1).unwrap();
    assert_eq!(terminal.pty_sessions.len(), 3);
    assert_eq!(terminal.active_session, Some(duplicate));
    assert_eq!(
        terminal
            .pty_sessions
            .iter()
            .find(|session| session.id == duplicate)
            .unwrap()
            .profile_id,
        "one"
    );
    assert!(terminal.close_session_by_id(2));
    assert_eq!(terminal.pty_sessions.len(), 2);
    terminal.set_split_ratio(4.0);
    assert!((terminal.split_ratio() - 0.8).abs() < 0.001);
    terminal.set_split_ratio(0.1);
    assert!((terminal.split_ratio() - 0.2).abs() < 0.001);
    let remaining: Vec<u64> = terminal.pty_sessions.iter().map(|session| session.id).collect();
    for id in remaining {
        assert!(terminal.close_session_by_id(id));
    }
    assert!(!terminal.open);
    assert!(terminal.active_session.is_none());
    assert!(!terminal.split);
    assert!(!terminal.restore_session(&[], 0, true, Some(0.3)));
    assert!(terminal.split);
    assert!((terminal.split_ratio() - 0.3).abs() < 0.001);
    drop(terminal);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn powershell_integration_works_without_script_execution_policy() {
    let setup = shell_integration_setup(TerminalShell::PowerShell).unwrap();
    assert!(!setup.contains("nova-prompt.ps1"));
    assert!(!setup.starts_with('.'));
    assert!(setup.contains("function global:prompt"));
    let probe = format!("{setup}; $out = prompt; [Console]::Out.Write($out)");
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-ExecutionPolicy",
            "Restricted",
            "-Command",
            &probe,
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("]133;A\\"), "{stdout:?}");
    assert!(stdout.contains("]133;B\\"), "{stdout:?}");
    assert!(stdout.contains("file://localhost/"), "{stdout:?}");
}

fn decode_base64(input: &str) -> Vec<u8> {
    let mut decoded = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            decoded.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    decoded
}

#[test]
fn powershell_shell_integration_launches_with_encoded_command() {
    let setup = shell_integration_setup(TerminalShell::PowerShell).unwrap();
    let config = TerminalConfig::default();
    let (command_line, via_launch) =
        shell_integration_command_line(TerminalShell::PowerShell, config.command_line());
    assert!(via_launch);
    assert!(command_line.starts_with("powershell.exe -NoLogo -NoExit -EncodedCommand "));
    let encoded = command_line
        .rsplit_once(" -EncodedCommand ")
        .unwrap()
        .1;
    let decoded = decode_base64(encoded);
    assert_eq!(decoded.len() % 2, 0);
    let units: Vec<u16> = decoded
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    assert_eq!(String::from_utf16(&units).unwrap(), setup);

    let (cmd_line, cmd_via_launch) =
        shell_integration_command_line(TerminalShell::Cmd, "cmd.exe".to_owned());
    assert!(!cmd_via_launch);
    assert_eq!(cmd_line, "cmd.exe");
}

#[test]
fn powershell_integration_starts_silently_without_echoing_setup() {
    let mut config = TerminalConfig::default();
    config.shell_integration = true;
    config.shell = TerminalShell::PowerShell;
    let mut session = PtySession::new_with_profile(7, Some(std::env::temp_dir()), &config, None);
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        session.poll_results();
        if session.last_prompt_row.is_some() && session.working_directory.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let text = session.emulator.plain_text();
    assert!(session.alive, "{text}");
    assert!(session.last_prompt_row.is_some(), "{text}");
    assert!(session.working_directory.is_some(), "{text}");
    assert!(!text.contains("function global:prompt"), "{text}");
    assert!(!text.contains("EncodedCommand"), "{text}");
    assert!(!text.contains("133;"), "{text}");
    drop(session);
}

#[test]
fn cmd_shell_integration_marks_prompt_boundaries_and_cwd_without_leaks() {
    use crate::settings::TerminalProfile;
    let mut config = TerminalConfig::default();
    config.shell = TerminalShell::Cmd;
    config.shell_integration = true;
    config.profiles = vec![TerminalProfile {
        id: "cmd-int".into(),
        name: "Cmd Integration".into(),
        shell: TerminalShell::Cmd,
        ..TerminalProfile::default()
    }];
    config.default_profile = "cmd-int".into();
    let mut session =
        PtySession::new_with_profile(1, Some(std::env::temp_dir()), &config, Some("cmd-int"));
    let deadline = Instant::now() + Duration::from_secs(20);
    while session.alive && Instant::now() < deadline {
        session.poll_results();
        if session.last_prompt_row.is_some()
            && session.working_directory.is_some()
            && session.emulator.plain_text().contains("PS ")
        {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(session.alive, "{}", session.emulator.plain_text());
    assert!(session.last_prompt_row.is_some());
    assert!(session.working_directory.is_some());
    assert!(session.profile_env.get("PROMPT").is_some());

    session.input_text("echo NOVA_CMD_MARKER");
    session.input_execute();
    session.send_input(b"echo NOVA_CMD_MARKER\r");
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        session.poll_results();
        if session.emulator.plain_text().contains("NOVA_CMD_MARKER")
            && session
                .commands
                .iter()
                .any(|record| record.command.contains("NOVA_CMD_MARKER"))
        {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let text = session.emulator.plain_text();
    assert!(text.contains("NOVA_CMD_MARKER"), "{text}");
    assert!(!text.contains("133;"), "{text}");
    assert!(!text.contains("file://"), "{text}");
    let record = session
        .commands
        .iter()
        .find(|record| record.command.contains("NOVA_CMD_MARKER"))
        .unwrap_or_else(|| panic!("no command record: {:?}", session.commands));
    assert!(record.success);
    assert!(record.exit_code.is_none());
    assert!(record.duration_ms.is_some());
    drop(session);
}

#[test]
fn profile_templates_expand_workspace_variables_for_cwd_and_env() {
    use crate::settings::{TerminalProfile, TerminalShell};
    let root = std::env::temp_dir().join(format!(
        "nova-terminal-template-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let sub_canonical = normalize_terminal_path(std::fs::canonicalize(&sub).unwrap());
    let root_text = root.display().to_string();
    let mut config = TerminalConfig::default();
    config.shell_integration = false;
    config.profiles = vec![TerminalProfile {
        id: "templated".into(),
        name: "Templated".into(),
        shell: TerminalShell::Cmd,
        cwd: "${workspaceFolder}\\sub".into(),
        env: BTreeMap::from([
            ("NOVA_WS".into(), "${workspaceFolder}".into()),
            ("NOVA_WS_ROOT".into(), "${workspaceRoot}".into()),
            ("NOVA_WS_SUB".into(), "${workspaceFolder}\\sub".into()),
        ]),
        ..TerminalProfile::default()
    }];
    config.default_profile = "templated".into();
    let session =
        PtySession::new_with_profile(1, Some(root.clone()), &config, Some("templated"));
    assert!(session.alive);
    assert_eq!(
        session.working_directory.as_deref(),
        Some(sub_canonical.as_path())
    );
    assert_eq!(
        session.profile_env.get("NOVA_WS").map(String::as_str),
        Some(root_text.as_str())
    );
    assert_eq!(
        session.profile_env.get("NOVA_WS_ROOT").map(String::as_str),
        Some(root_text.as_str())
    );
    assert_eq!(
        session.profile_env.get("NOVA_WS_SUB").map(String::as_str),
        Some(format!("{root_text}\\sub").as_str())
    );
    assert_eq!(
        expand_profile_template("${workspaceFolder}|${workspaceRoot}", Some(&root)),
        format!("{root_text}|{root_text}")
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bash_and_wsl_shell_integration_emit_command_start_marker() {
    let bash = shell_integration_setup(TerminalShell::Bash).unwrap();
    assert!(bash.starts_with("source '"));
    assert!(bash.ends_with("/nova-prompt.sh'"));
    let script_path = std::env::temp_dir()
        .join("nova-shell-integration")
        .join("nova-prompt.sh");
    let script = std::fs::read_to_string(&script_path).unwrap();
    assert!(script.contains("PROMPT_COMMAND=__nova_prompt_command"));
    assert!(script.contains("PS0="));
    assert!(script.contains(r"\033]133;C\033\\"));
    assert!(script.contains(r"\033]133;D;%s\033\\"));
    assert!(script.contains(r"\033]7;file://"));
    let wsl = shell_integration_setup(TerminalShell::Wsl).unwrap();
    assert!(wsl.starts_with("source '/mnt/"), "{wsl}");
    assert!(wsl.ends_with("/nova-prompt.sh'"), "{wsl}");
}

#[test]
fn resolve_program_in_uses_path_pathext_and_direct_paths() {
    let root = std::env::temp_dir().join(format!(
        "nova-terminal-resolve-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let tool = tools.join("novatool.exe");
    std::fs::write(&tool, "stub").unwrap();
    let script = tools.join("run.cmd");
    std::fs::write(&script, "@echo off").unwrap();

    assert_eq!(
        resolve_program_in(
            "novatool",
            &format!("\"{}\";missing", tools.display()),
            ".exe;.bat",
            None
        ),
        Some(tool.clone())
    );
    assert_eq!(
        resolve_program_in("\"novatool\"", tools.to_string_lossy().as_ref(), ".exe", None)
            .as_deref()
            .map(|path| path.to_string_lossy().to_ascii_lowercase()),
        Some(tool.to_string_lossy().to_ascii_lowercase())
    );
    assert_eq!(
        resolve_program_in("run.cmd", "", ".exe", Some(&tools))
            .as_deref()
            .map(|path| path.to_string_lossy().to_string()),
        Some(script.to_string_lossy().to_string())
    );
    assert_eq!(resolve_program_in("run", "", ".cmd", None), None);
    assert_eq!(
        resolve_program_in(
            &tools.join("run").to_string_lossy(),
            "",
            ".cmd",
            None
        )
        .as_deref()
        .map(|path| path.to_string_lossy().to_string()),
        Some(script.to_string_lossy().to_string())
    );
    assert_eq!(resolve_program_in("missing-tool-xyz", tools.to_string_lossy().as_ref(), ".EXE", None), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn terminal_environment_report_surfaces_profile_diagnostics() {
    use crate::settings::{TerminalProfile, TerminalShell};
    let root = std::env::temp_dir().join(format!(
        "nova-terminal-report-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let sub_canonical = normalize_terminal_path(std::fs::canonicalize(&sub).unwrap());
    let executable = root.join("nova-diag-shell.exe");
    std::fs::write(&executable, "stub").unwrap();
    let command = format!("{} --flag", executable.display());
    let mut config = TerminalConfig::default();
    config.shell_integration = false;
    config.profiles = vec![TerminalProfile {
        id: "diag".into(),
        name: "Diag".into(),
        shell: TerminalShell::Custom,
        custom_command: command.clone(),
        cwd: "${workspaceFolder}\\sub".into(),
        env: BTreeMap::from([(
            "NOVA_DIAG_TOKEN".into(),
            "supersecret-env-value".into(),
        )]),
        remote: true,
        ..TerminalProfile::default()
    }];
    config.default_profile = "diag".into();
    let report = terminal_environment_report(&config, None, Some(root.clone()));
    assert_eq!(report.profile_id, "diag");
    assert_eq!(report.profile_name, "Diag");
    let item = |label: &str| {
        report
            .items
            .iter()
            .find(|item| item.label == label)
            .unwrap_or_else(|| panic!("missing item {label}: {:?}", report.items))
    };
    assert_eq!(item("Executable").level, TerminalDiagnosticLevel::Ok);
    assert_eq!(item("Executable").value, executable.display().to_string());
    assert_eq!(item("Working directory").level, TerminalDiagnosticLevel::Ok);
    assert_eq!(
        item("Working directory").value,
        sub_canonical.display().to_string()
    );
    assert_eq!(item("Shell integration").level, TerminalDiagnosticLevel::Info);
    assert_eq!(item("Shell integration").value, "Disabled");
    assert!(item("Profile environment").value.contains("NOVA_DIAG_TOKEN"));
    assert!(!format!("{report:?}").contains("supersecret-env-value"));
    assert_eq!(item("Filesystem boundary").level, TerminalDiagnosticLevel::Warning);
    assert!(item("Filesystem boundary").value.contains("remote"));
    assert!(report.items.iter().any(|item| item.label == "Startup hint"));
    assert!(report.items.iter().any(|item| item.label == "PATH"));
    assert_eq!(item("Profile configuration").level, TerminalDiagnosticLevel::Ok);

    let mut broken = config.clone();
    broken.profiles[0].remote = false;
    broken.profiles[0].custom_command = "nova-missing-shell-binary-xyz.exe".into();
    let broken_report = terminal_environment_report(&broken, Some("diag"), Some(root.clone()));
    let executable_item = broken_report
        .items
        .iter()
        .find(|item| item.label == "Executable")
        .unwrap();
    assert_eq!(executable_item.level, TerminalDiagnosticLevel::Error);
    assert!(executable_item.value.contains("Not found"));
    assert!(
        executable_item
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("Hint:"))
    );
    let _ = std::fs::remove_dir_all(&root);
}
