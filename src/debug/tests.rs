use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::*;

type Inbound = Sender<Result<Value, String>>;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-debug-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn caps() -> Value {
    json!({
        "supportsConfigurationDoneRequest": true,
        "supportsFunctionBreakpoints": true,
        "supportsConditionalBreakpoints": true,
        "supportsHitConditionalBreakpoints": true,
        "supportsLogPoints": true,
        "supportsSetVariable": true,
        "supportsLoadedSourcesRequest": true,
        "supportsRestartRequest": true,
        "supportsCancelRequest": true,
        "supportsEvaluateForHover": true,
        "supportsGotoTargetsRequest": true,
        "exceptionBreakpointFilters": [
            {"filter": "uncaught", "label": "Uncaught Exceptions"},
            {"filter": "raised", "label": "Raised Exceptions"}
        ]
    })
}

fn launch_config(name: &str) -> LaunchConfiguration {
    LaunchConfiguration {
        name: name.into(),
        adapter: "lldb-dap".into(),
        request: DebugRequestKind::Launch,
        program: Some("app.exe".into()),
        args: vec!["--flag".into()],
        ..Default::default()
    }
}

fn recv(outbound: &Receiver<Value>) -> Value {
    outbound
        .recv_timeout(Duration::from_secs(2))
        .expect("expected a DAP request")
}

fn recv_command(outbound: &Receiver<Value>, expected: &str) -> Value {
    let request = recv(outbound);
    assert_eq!(
        request["command"].as_str(),
        Some(expected),
        "unexpected request: {request}"
    );
    request
}

fn respond(inbound: &Inbound, request: &Value, success: bool, body: Value) {
    let mut response = json!({
        "seq": 1,
        "type": "response",
        "request_seq": request["seq"],
        "success": success,
        "command": request["command"],
    });
    if !body.is_null() {
        response["body"] = body;
    }
    if !success {
        response["message"] = json!("fixture failure");
    }
    let _ = inbound.send(Ok(response));
}

fn event(inbound: &Inbound, name: &str, body: Value) {
    let _ = inbound.send(Ok(json!({
        "seq": 1,
        "type": "event",
        "event": name,
        "body": body,
    })));
}

fn settle(session: &mut DebugSession) {
    session.poll(Instant::now());
}

fn started(
    config: LaunchConfiguration,
    breakpoints: &BreakpointState,
) -> (DebugSession, Receiver<Value>, Inbound) {
    let (mut session, outbound, inbound) = DebugSession::in_memory(1, config, breakpoints);
    let initialize = recv_command(&outbound, "initialize");
    assert_eq!(initialize["arguments"]["adapterID"], "lldb-dap");
    assert_eq!(initialize["arguments"]["linesStartAt1"], true);
    respond(&inbound, &initialize, true, caps());
    settle(&mut session);
    let launch = recv_command(&outbound, "launch");
    respond(&inbound, &launch, true, Value::Null);
    settle(&mut session);
    event(&inbound, "initialized", json!({}));
    settle(&mut session);
    loop {
        let request = recv(&outbound);
        let command = request["command"].as_str().unwrap().to_string();
        let body = match command.as_str() {
            "setBreakpoints" => {
                let lines: Vec<usize> = breakpoints
                    .breakpoints_for(Path::new(request["arguments"]["source"]["path"].as_str().unwrap()))
                    .into_iter()
                    .map(|breakpoint| breakpoint.line)
                    .collect();
                json!({
                    "breakpoints": lines.iter().map(|line| json!({"verified": true, "line": line})).collect::<Vec<_>>()
                })
            }
            "setFunctionBreakpoints" => json!({"breakpoints": [{"verified": true}]}),
            _ => Value::Null,
        };
        respond(&inbound, &request, true, body);
        settle(&mut session);
        if command == "configurationDone" {
            break;
        }
    }
    assert_eq!(session.state, DebugState::Running);
    (session, outbound, inbound)
}

#[test]
fn dap_lifecycle_sends_breakpoints_conditions_and_configures_session() {
    let dir = temp_dir("lifecycle");
    let file = dir.join("main.rs");
    let mut breakpoints = BreakpointState::default();
    breakpoints.toggle(&file, 12);
    breakpoints.source[0].condition = Some("x > 1".into());
    breakpoints.source[0].hit_condition = Some(">= 2".into());
    breakpoints.source[0].log_message = Some("x={x}".into());
    breakpoints.toggle(&file, 20);
    breakpoints.source[1].enabled = false;
    breakpoints.add_function("main");
    breakpoints.toggle_exception_filter("uncaught", true);

    let (mut session, outbound, inbound) = DebugSession::in_memory(1, launch_config("Cargo"), &breakpoints);
    let initialize = recv_command(&outbound, "initialize");
    assert_eq!(initialize["arguments"]["pathFormat"], "path");
    respond(&inbound, &initialize, true, caps());
    settle(&mut session);
    let launch = recv_command(&outbound, "launch");
    assert_eq!(launch["arguments"]["request"], "launch");
    assert_eq!(launch["arguments"]["program"], "app.exe");
    assert_eq!(launch["arguments"]["args"][0], "--flag");
    assert_eq!(launch["arguments"]["stopOnEntry"], false);
    respond(&inbound, &launch, true, Value::Null);
    settle(&mut session);
    event(&inbound, "initialized", json!({}));
    settle(&mut session);

    let set_breakpoints = recv_command(&outbound, "setBreakpoints");
    let sent = set_breakpoints["arguments"]["breakpoints"].as_array().unwrap();
    assert_eq!(sent.len(), 1, "disabled breakpoints are not sent");
    assert_eq!(sent[0]["line"], 12);
    assert_eq!(sent[0]["condition"], "x > 1");
    assert_eq!(sent[0]["hitCondition"], ">= 2");
    assert_eq!(sent[0]["logMessage"], "x={x}");
    respond(
        &inbound,
        &set_breakpoints,
        true,
        json!({"breakpoints": [{"verified": true, "line": 12}]}),
    );
    settle(&mut session);
    let functions = recv_command(&outbound, "setFunctionBreakpoints");
    assert_eq!(functions["arguments"]["breakpoints"][0]["name"], "main");
    respond(&inbound, &functions, true, json!({"breakpoints": [{"verified": true}]}));
    settle(&mut session);
    let exceptions = recv_command(&outbound, "setExceptionBreakpoints");
    assert_eq!(exceptions["arguments"]["filters"], json!(["uncaught"]));
    respond(&inbound, &exceptions, true, Value::Null);
    settle(&mut session);
    let done = recv_command(&outbound, "configurationDone");
    respond(&inbound, &done, true, Value::Null);

    session.poll(Instant::now());
    assert_eq!(session.state, DebugState::Running);
    assert!(session.capabilities.configuration_done);
    assert!(session.capabilities.log_points);
    assert!(session.breakpoints.source[0].verified);
    assert!(session.breakpoints.function[0].verified);
    let updates = session.take_breakpoint_updates();
    assert_eq!(updates.len(), 1);
    assert!(updates[0].verified);
    assert_eq!(updates[0].line, 12);

    breakpoints.remove(&file, 12);
    session.apply_breakpoints(&breakpoints);
    let updated = recv_command(&outbound, "setBreakpoints");
    assert!(updated["arguments"]["breakpoints"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dap_source_map_paths_apply_to_breakpoints_and_breakpoint_events() {
    let dir = temp_dir("maps");
    let local = dir.join("main.rs");
    let mut breakpoints = BreakpointState::default();
    breakpoints.toggle(&local, 7);
    let mut config = launch_config("Python");
    config.source_maps = vec![PathMapping {
        local_root: dir.clone(),
        remote_root: PathBuf::from("/workspace"),
    }];
    let (mut session, outbound, inbound) = DebugSession::in_memory(1, config, &breakpoints);
    let initialize = recv_command(&outbound, "initialize");
    respond(&inbound, &initialize, true, caps());
    settle(&mut session);
    let launch = recv_command(&outbound, "launch");
    respond(&inbound, &launch, true, Value::Null);
    settle(&mut session);
    event(&inbound, "initialized", json!({}));
    settle(&mut session);
    let set_breakpoints = recv_command(&outbound, "setBreakpoints");
    assert_eq!(
        PathBuf::from(set_breakpoints["arguments"]["source"]["path"].as_str().unwrap()),
        PathBuf::from("/workspace/main.rs")
    );
    respond(
        &inbound,
        &set_breakpoints,
        true,
        json!({"breakpoints": [{"verified": true, "line": 7}]}),
    );
    settle(&mut session);
    session.poll(Instant::now());
    assert!(session.breakpoints.source[0].verified);
    let updates = session.take_breakpoint_updates();
    assert!(updates.iter().any(|update| update.path == local && update.verified));
    event(
        &inbound,
        "breakpoint",
        json!({
            "reason": "changed",
            "breakpoint": {
                "verified": false,
                "line": 7,
                "message": "no executable code",
                "source": {"path": "/workspace/main.rs"}
            }
        }),
    );
    session.poll(Instant::now());
    assert!(!session.breakpoints.source[0].verified);
    assert_eq!(
        session.breakpoints.source[0].adapter_message.as_deref(),
        Some("no executable code")
    );
    let updates = session.take_breakpoint_updates();
    assert!(updates.iter().any(|update| update.path == local && !update.verified));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dap_source_breakpoints_strip_windows_verbatim_prefix() {
    let path = PathBuf::from(r"\\?\C:\work\main.py");
    let mut breakpoints = BreakpointState::default();
    breakpoints.toggle(&path, 12);
    let (mut session, outbound, inbound) = DebugSession::in_memory(1, launch_config("Python"), &breakpoints);
    let initialize = recv_command(&outbound, "initialize");
    respond(&inbound, &initialize, true, caps());
    settle(&mut session);
    let launch = recv_command(&outbound, "launch");
    respond(&inbound, &launch, true, Value::Null);
    settle(&mut session);
    event(&inbound, "initialized", json!({}));
    settle(&mut session);
    let set_breakpoints = recv_command(&outbound, "setBreakpoints");
    assert_eq!(
        set_breakpoints["arguments"]["source"]["path"].as_str(),
        Some(r"C:\work\main.py")
    );
    respond(
        &inbound,
        &set_breakpoints,
        true,
        json!({"breakpoints": [{"verified": true, "line": 12}]}),
    );
    settle(&mut session);
    assert!(session.breakpoints.source[0].verified);
    let update = session.take_breakpoint_updates();
    assert!(update.iter().any(|update| update.path == path && update.verified));
}

#[test]
fn dap_stack_scopes_lazy_variables_watch_hover_console_and_variable_editing() {
    let dir = temp_dir("stack");
    let root = dir.join("local");
    let breakpoints = BreakpointState::default();
    let mut config = launch_config("Python");
    config.source_maps = vec![PathMapping {
        local_root: root.clone(),
        remote_root: PathBuf::from("/workspace"),
    }];
    let (mut session, outbound, inbound) = started(config, &breakpoints);
    assert!(session.capabilities.evaluate_for_hover);

    event(
        &inbound,
        "stopped",
        json!({"reason": "breakpoint", "threadId": 7, "hitBreakpointIds": [3]}),
    );
    session.poll(Instant::now());
    assert_eq!(session.state, DebugState::Stopped);
    assert_eq!(session.stop_reason.as_deref(), Some("breakpoint"));
    assert_eq!(session.hit_breakpoint_ids, vec![3]);
    let threads = recv_command(&outbound, "threads");
    respond(
        &inbound,
        &threads,
        true,
        json!({"threads": [{"id": 7, "name": "main"}, {"id": 8, "name": "worker"}]}),
    );
    let stack = recv_command(&outbound, "stackTrace");
    assert_eq!(stack["arguments"]["threadId"], 7);
    respond(
        &inbound,
        &stack,
        true,
        json!({"stackFrames": [
            {"id": 100, "name": "main", "source": {"path": "/workspace/src/main.rs"}, "line": 10, "column": 3},
            {"id": 101, "name": "helper", "source": {"path": "/workspace/src/lib.rs"}, "line": 4, "column": 1}
        ], "totalFrames": 2}),
    );
    session.poll(Instant::now());
    assert_eq!(session.frames.len(), 2);
    assert_eq!(session.frames[0].source.as_deref(), Some(root.join("src/main.rs").as_path()));
    assert_eq!(session.frames[1].source.as_deref(), Some(root.join("src/lib.rs").as_path()));
    assert_eq!(session.selected_frame, Some(100));
    let scopes = recv_command(&outbound, "scopes");
    assert_eq!(scopes["arguments"]["frameId"], 100);
    respond(
        &inbound,
        &scopes,
        true,
        json!({"scopes": [
            {"name": "Locals", "variablesReference": 1, "expensive": false},
            {"name": "Globals", "variablesReference": 2, "expensive": true}
        ]}),
    );
    session.poll(Instant::now());
    let variables = recv_command(&outbound, "variables");
    assert_eq!(variables["arguments"]["variablesReference"], 1);
    respond(
        &inbound,
        &variables,
        true,
        json!({"variables": [
            {"name": "x", "value": "3", "type": "i32", "variablesReference": 0},
            {"name": "point", "value": "Point { x: 3, y: 4 }", "type": "Point", "variablesReference": 200, "namedVariables": 2}
        ]}),
    );
    session.poll(Instant::now());
    assert!(session.loaded_scopes.contains(&1));
    assert_eq!(session.variable_children(1).len(), 2);
    let inline = session.inline_values_for(&root.join("src/main.rs"), 10);
    assert_eq!(inline, vec!["x = 3".to_string(), "point = Point { x: 3, y: 4 }".to_string()]);
    assert!(session.inline_values_for(&root.join("src/lib.rs"), 10).is_empty());

    session.expand_variable(200);
    let children = recv_command(&outbound, "variables");
    assert_eq!(children["arguments"]["variablesReference"], 200);
    respond(
        &inbound,
        &children,
        true,
        json!({"variables": [
            {"name": "x", "value": "3", "type": "i32", "variablesReference": 0},
            {"name": "y", "value": "4", "type": "i32", "variablesReference": 0}
        ]}),
    );
    session.poll(Instant::now());
    assert_eq!(session.variable_children(200).len(), 2);

    session.add_watch("x + 1");
    let evaluate = recv_command(&outbound, "evaluate");
    assert_eq!(evaluate["arguments"]["expression"], "x + 1");
    assert_eq!(evaluate["arguments"]["context"], "watch");
    assert_eq!(evaluate["arguments"]["frameId"], 100);
    respond(&inbound, &evaluate, true, json!({"result": "4", "type": "i32", "variablesReference": 0}));
    session.poll(Instant::now());
    assert_eq!(session.watch_values[0].value, "4");
    assert_eq!(session.watch_values[0].type_name.as_deref(), Some("i32"));

    session.evaluate_hover("point").unwrap();
    let hover = recv_command(&outbound, "evaluate");
    assert_eq!(hover["arguments"]["context"], "hover");
    respond(
        &inbound,
        &hover,
        true,
        json!({"result": "Point { x: 3, y: 4 }", "type": "Point", "variablesReference": 200}),
    );
    session.poll(Instant::now());
    let text = session.hover_text().unwrap();
    assert!(text.contains("point"));
    assert!(text.contains("Point { x: 3, y: 4 }"));

    session.evaluate_console("x * 2");
    assert_eq!(session.console.last().unwrap().level, ConsoleLevel::Input);
    let repl = recv_command(&outbound, "evaluate");
    assert_eq!(repl["arguments"]["context"], "repl");
    respond(&inbound, &repl, true, json!({"result": "6", "variablesReference": 0}));
    session.poll(Instant::now());
    assert_eq!(session.console.last().unwrap().text, "6");

    session.edit_variable(1, "x", "9").unwrap();
    let set_variable = recv_command(&outbound, "setVariable");
    assert_eq!(set_variable["arguments"]["variablesReference"], 1);
    assert_eq!(set_variable["arguments"]["name"], "x");
    assert_eq!(set_variable["arguments"]["value"], "9");
    respond(&inbound, &set_variable, true, json!({"value": "9", "type": "i32", "variablesReference": 0}));
    session.poll(Instant::now());
    assert_eq!(session.variable_children(1)[0].value, "9");

    session.set_next_statement(101).unwrap();
    let goto = recv_command(&outbound, "goto");
    assert_eq!(goto["arguments"]["threadId"], 7);
    assert_eq!(goto["arguments"]["targetId"], 101);
    respond(&inbound, &goto, true, Value::Null);
    session.poll(Instant::now());
    assert!(session.console.iter().any(|entry| entry.text.contains("Jumped")));

    session.select_frame(101);
    let scopes2 = recv_command(&outbound, "scopes");
    assert_eq!(scopes2["arguments"]["frameId"], 101);
    respond(&inbound, &scopes2, true, json!({"scopes": []}));
    session.poll(Instant::now());
    assert_eq!(session.selected_frame, Some(101));
    assert!(session.scopes.is_empty());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dap_stepping_pause_continue_run_to_cursor_and_loaded_sources() {
    let breakpoints = BreakpointState::default();
    let (mut session, outbound, inbound) = started(launch_config("Go"), &breakpoints);
    event(&inbound, "stopped", json!({"reason": "entry", "threadId": 2}));
    session.poll(Instant::now());
    respond(&inbound, &recv_command(&outbound, "threads"), true, json!({"threads": [{"id": 2, "name": "main"}]}));
    let stack = recv_command(&outbound, "stackTrace");
    respond(&inbound, &stack, true, json!({"stackFrames": [{"id": 5, "name": "main", "line": 1}]}));
    settle(&mut session);
    let scopes = recv_command(&outbound, "scopes");
    respond(&inbound, &scopes, true, json!({"scopes": []}));
    settle(&mut session);
    assert_eq!(session.state, DebugState::Stopped);

    session.next().unwrap();
    let next = recv_command(&outbound, "next");
    assert_eq!(next["arguments"]["threadId"], 2);
    respond(&inbound, &next, true, Value::Null);
    session.poll(Instant::now());
    assert_eq!(session.state, DebugState::Running);
    event(&inbound, "stopped", json!({"reason": "step", "threadId": 2}));
    session.poll(Instant::now());
    let _ = recv(&outbound);
    let _ = recv(&outbound);
    assert_eq!(session.state, DebugState::Stopped);

    session.step_in().unwrap();
    recv_command(&outbound, "stepIn");
    session.poll(Instant::now());
    session.step_out().unwrap();
    recv_command(&outbound, "stepOut");
    session.poll(Instant::now());
    session.pause().unwrap();
    recv_command(&outbound, "pause");
    session.poll(Instant::now());

    event(&inbound, "continued", json!({"threadId": 2}));
    session.poll(Instant::now());
    assert_eq!(session.state, DebugState::Running);
    assert!(session.frames.is_empty());
    assert!(session.hover.is_none());

    event(&inbound, "stopped", json!({"reason": "step", "threadId": 2}));
    session.poll(Instant::now());
    let _ = recv(&outbound);
    let stack = recv_command(&outbound, "stackTrace");
    respond(&inbound, &stack, true, json!({"stackFrames": [{"id": 6, "name": "main", "line": 2}]}));
    settle(&mut session);
    let scopes = recv_command(&outbound, "scopes");
    respond(&inbound, &scopes, true, json!({"scopes": []}));
    settle(&mut session);
    let path = PathBuf::from("src/main.go");
    session.run_to_cursor(&path, 9).unwrap();
    let temp_breakpoints = recv_command(&outbound, "setBreakpoints");
    assert_eq!(temp_breakpoints["arguments"]["breakpoints"][0]["line"], 9);
    let continue_request = recv_command(&outbound, "continue");
    assert_eq!(continue_request["arguments"]["threadId"], 2);

    event(&inbound, "breakpoint", json!({
        "reason": "new",
        "breakpoint": {"verified": true, "line": 7, "source": {"path": path.to_string_lossy()}}
    }));
    session.poll(Instant::now());
    assert!(session.take_breakpoint_updates().iter().any(|update| update.line == 7 && update.verified));

    session.request_loaded_sources();
    let loaded = recv_command(&outbound, "loadedSources");
    respond(&inbound, &loaded, true, json!({"sources": [{"path": path.to_string_lossy()}]}));
    session.poll(Instant::now());
    assert_eq!(session.loaded_sources, vec![path]);

    event(&inbound, "output", json!({"category": "stdout", "output": "\u{1b}[31mhello\u{1b}[0m\n"}));
    event(&inbound, "terminated", json!({}));
    session.poll(Instant::now());
    assert!(session.console.iter().any(|entry| entry.text.contains("hello") && !entry.text.contains('\u{1b}')));
    assert_eq!(session.state, DebugState::Terminated);
}

#[test]
fn dap_timeout_cancels_pending_request_and_session_keeps_responding() {
    let breakpoints = BreakpointState::default();
    let (mut session, outbound, inbound) = started(launch_config("Timeout"), &breakpoints);
    event(&inbound, "stopped", json!({"reason": "entry", "threadId": 1}));
    session.poll(Instant::now());
    let threads = recv_command(&outbound, "threads");
    respond(&inbound, &threads, true, json!({"threads": [{"id": 1, "name": "main"}]}));
    let stack = recv_command(&outbound, "stackTrace");
    respond(&inbound, &stack, true, json!({"stackFrames": [{"id": 1, "name": "main", "line": 1}]}));
    settle(&mut session);
    let scopes = recv_command(&outbound, "scopes");
    respond(&inbound, &scopes, true, json!({"scopes": []}));
    settle(&mut session);

    session.next().unwrap();
    let next = recv_command(&outbound, "next");
    let late = Instant::now() + Duration::from_secs(60);
    session.poll(late);
    let cancel = recv_command(&outbound, "cancel");
    assert_eq!(cancel["arguments"]["requestId"], next["seq"]);
    assert!(session.console.iter().any(|entry| entry.text.contains("timed out")));
    assert_eq!(session.state, DebugState::Stopped);

    respond(&inbound, &next, true, Value::Null);
    session.pause().unwrap();
    let pause = recv_command(&outbound, "pause");
    respond(&inbound, &pause, true, Value::Null);
    session.poll(Instant::now());
    assert!(session.console.iter().any(|entry| entry.text.contains("pause")));
}

#[test]
fn dap_adapter_crash_marks_error_and_restart_recovers() {
    let breakpoints = BreakpointState::default();
    let (mut session, outbound, inbound) = started(launch_config("Crash"), &breakpoints);
    let _ = inbound.send(Err("debug adapter exited unexpectedly".into()));
    session.poll(Instant::now());
    assert_eq!(session.state, DebugState::Error);
    assert!(session.error.as_deref().unwrap_or_default().contains("exited unexpectedly"));
    assert!(session.console.iter().any(|entry| entry.level == ConsoleLevel::Error));

    session.restart().unwrap();
    assert_eq!(session.state, DebugState::Starting);
    assert!(session.error.is_none());
    let initialize = recv_command(&outbound, "initialize");
    respond(&inbound, &initialize, true, caps());
    settle(&mut session);
    let launch = recv_command(&outbound, "launch");
    respond(&inbound, &launch, true, Value::Null);
    settle(&mut session);
    event(&inbound, "initialized", json!({}));
    settle(&mut session);
    loop {
        let request = recv(&outbound);
        let command = request["command"].as_str().unwrap().to_string();
        respond(
            &inbound,
            &request,
            true,
            if command == "setFunctionBreakpoints" {
                json!({"breakpoints": []})
            } else {
                Value::Null
            },
        );
        settle(&mut session);
        if command == "configurationDone" {
            break;
        }
    }
    assert_eq!(session.state, DebugState::Running);
}

#[test]
fn manager_breakpoints_persist_across_workspaces_and_gate_privileged_launches() {
    let dir = temp_dir("manager");
    let file = dir.join("src").join("main.rs");
    let mut attach = launch_config("Attach to process");
    attach.request = DebugRequestKind::Attach;
    attach.attach_pid = Some(42);
    attach.adapter = "definitely-missing-dap-adapter".into();
    let manager = DebugManager::with_workspace(Some(dir.clone()), &[attach.clone()]);
    assert!(manager.pending_safety.is_none());
    let mut manager = manager;
    assert!(manager.toggle_breakpoint(&file, 15));
    assert!(manager.add_function_breakpoint("worker"));
    let original = manager.breakpoints.source[0].clone();
    let mut updated = original.clone();
    updated.condition = Some("ready".into());
    manager.set_breakpoint(&original, updated);
    let saved = dir.join(".nova").join("breakpoints.json");
    assert!(saved.exists());
    let reloaded = DebugManager::with_workspace(Some(dir.clone()), &[attach.clone()]);
    assert_eq!(reloaded.breakpoints.source.len(), 1);
    assert_eq!(reloaded.breakpoints.source[0].condition.as_deref(), Some("ready"));
    assert_eq!(reloaded.breakpoints.function[0].name, "worker");
    assert!(!reloaded.breakpoints.source[0].verified);

    let result = manager.request_start(&attach).unwrap();
    assert!(result.is_none());
    assert!(manager.pending_safety.is_some());
    let error = manager.confirm_pending_safety().unwrap_err();
    assert!(error.contains("not found") || error.contains("not available") || error.contains("definitely-missing"));
    assert!(manager.pending_install.is_some());
    assert!(manager.sessions.is_empty());

    let mut plain = launch_config("Launch");
    plain.adapter = "another-missing-dap-adapter".into();
    let error = manager.start_configuration(&plain).unwrap_err();
    assert!(!error.is_empty());
    assert!(manager.managed_install_command("debugpy").is_some());
    assert!(manager.pending_install.is_some());

    let editor_hover_changed = manager.toggle_breakpoint(&file, 15);
    assert!(!editor_hover_changed);
    assert!(manager.breakpoints.source.is_empty());
    let removed_on_disk = BreakpointState::load(&saved);
    assert!(removed_on_disk.source.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn manager_switches_between_multiple_sessions_and_reports_crashes() {
    let mut manager = DebugManager::new();
    let breakpoints = BreakpointState::default();
    let (first, first_out, first_in) = started(launch_config("First"), &breakpoints);
    let (second, second_out, second_in) = DebugSession::in_memory(2, launch_config("Second"), &breakpoints);
    let _ = recv_command(&second_out, "initialize");
    let first_id = manager.add_session(first);
    let second_id = manager.add_session(second);
    assert_eq!(manager.active_session, Some(second_id));
    manager.select_session(first_id);
    assert_eq!(manager.active().unwrap().name, "First");
    manager.select_session(second_id);
    assert_eq!(manager.active().unwrap().name, "Second");
    assert!(manager.has_active_sessions());
    assert!(manager.needs_poll());

    let _ = second_in.send(Err("adapter crashed".into()));
    manager.poll(Instant::now());
    assert_eq!(manager.active().unwrap().state, DebugState::Error);
    assert!(manager.feedback.as_deref().unwrap_or_default().contains("Second"));
    assert!(manager.restart().is_ok());
    assert_eq!(manager.active().unwrap().state, DebugState::Starting);
    let _ = recv_command(&second_out, "initialize");

    manager.close_session(second_id);
    assert_eq!(manager.active_session, Some(first_id));
    manager.stop().unwrap();
    assert_eq!(manager.active().unwrap().state, DebugState::Terminated);
    assert!(!manager.has_active_sessions());

    let _ = (first_in, first_out);
    let _ = first_id;
}

#[test]
fn extension_adapters_add_launch_configuration_and_report_missing_binary_hint() {
    let root = temp_dir("ext-adapter");
    let mut manager = DebugManager::with_workspace(Some(root.clone()), &[]);
    let adapter = crate::extensions::manifest::DebugAdapterContribution {
        id: "sample-dap".into(),
        label: "Sample DAP".into(),
        languages: vec!["sample".into()],
        command: "missing-sample-dap".into(),
        args: vec!["--stdio".into()],
        install_hint: "Install sample-dap from vendor".into(),
        launch_configurations: vec![crate::extensions::manifest::DebugConfigurationContribution {
            name: "Sample: launch".into(),
            request: "launch".into(),
            program: "${workspaceFolder}/main.sample".into(),
            args: vec!["--debug".into()],
            cwd: "${workspaceFolder}".into(),
            mode: "run".into(),
            framework: "sample".into(),
            console: "internalConsole".into(),
            stop_on_entry: true,
        }],
    };
    manager.set_extension_adapters(vec![("acme.sample".into(), adapter)]);
    let config = manager
        .launch_configs
        .iter()
        .find(|config| config.name == "Sample: launch")
        .expect("contributed launch configuration");
    assert_eq!(config.adapter, "ext:acme.sample:sample-dap");
    assert_eq!(config.program.as_deref(), Some("${workspaceFolder}/main.sample"));
    assert_eq!(config.args, vec!["--debug".to_string()]);
    assert_eq!(config.cwd.as_deref(), Some("${workspaceFolder}"));
    assert_eq!(config.mode.as_deref(), Some("run"));
    assert_eq!(config.framework.as_deref(), Some("sample"));
    assert_eq!(config.console.as_deref(), Some("internalConsole"));
    assert!(config.stop_on_entry);
    let discovery = manager
        .discoveries
        .iter()
        .find(|discovery| discovery.adapter_id == "ext:acme.sample:sample-dap")
        .expect("extension adapter discovery");
    assert!(!discovery.is_available());
    let error = discovery.error.as_deref().unwrap_or_default();
    assert!(error.contains("missing-sample-dap"), "{error}");
    assert!(error.contains("Install sample-dap from vendor"), "{error}");

    // Clearing extension adapters removes the contributed configuration.
    manager.set_extension_adapters(Vec::new());
    assert!(!manager.launch_configs.iter().any(|config| config.name == "Sample: launch"));
    let _ = std::fs::remove_dir_all(root);
}
