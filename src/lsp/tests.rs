use super::*;

#[test]
fn server_events_wake_the_ui_without_periodic_polling() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let context = eframe::egui::Context::default();
    let wakeups = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&wakeups);
    context.set_repaint_observer(move |_| {
        observed.fetch_add(1, Ordering::Relaxed);
    });
    let (sender, receiver) = mpsc::channel();
    let events = WakingEventSender {
        sender,
        context: Some(context),
    };

    let worker_events = events.clone();
    std::thread::spawn(move || {
        worker_events
            .send(ClientEvent::Ready("server".into()))
            .unwrap();
    })
    .join()
    .unwrap();
    assert!(matches!(receiver.try_recv(), Ok(ClientEvent::Ready(_))));
    assert_eq!(wakeups.load(Ordering::Relaxed), 1);
    drop(receiver);
    assert!(events.send(ClientEvent::Ready("server".into())).is_err());
    assert_eq!(wakeups.load(Ordering::Relaxed), 1);
}

#[test]
fn bundled_language_extensions_declare_language_servers() {
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/extensions");
    let rust = crate::extensions::manifest::load_manifest_from_dir(&examples.join("nova-rust"))
        .expect("load rust extension");
    assert!(rust.manifest.validate().is_empty(), "{:?}", rust.manifest.validate());
    assert!(rust.manifest.contributes.lsp.iter().any(|server| {
        server.language == "rust"
            && server.command == "rust-analyzer.exe"
            && server.install_command == "rustup component add rust-analyzer"
    }));
    assert!(rust.manifest.contributes.languages.iter().any(|language| language.id == "rust"));
    let python = crate::extensions::manifest::load_manifest_from_dir(&examples.join("nova-python"))
        .expect("load python extension");
    assert!(python.manifest.validate().is_empty(), "{:?}", python.manifest.validate());
    assert!(python.manifest.contributes.lsp.iter().any(|server| {
        server.language == "python" && server.command == "pyright-langserver.cmd"
    }));
    assert!(python.manifest.contributes.languages.iter().any(|language| language.id == "python"));
}

#[test]
fn status_tracks_server_initialization_indexing_and_errors() {
    let mut client = LspClient::default();
    assert_eq!(client.state, LspStatus::NoServer);
    client.uri = Some("file:///C:/workspace/main.rs".into());
    client.state = LspStatus::Connecting;
    let (events, receiver) = mpsc::channel();
    client.receiver = Some(receiver);
    events
        .send(ClientEvent::Ready("rust-analyzer".into()))
        .unwrap();
    client.poll();
    assert_eq!(client.state, LspStatus::Connected);

    for (health, quiescent, expected) in [
        ("ok", false, LspStatus::Indexing),
        ("ok", true, LspStatus::Connected),
        ("warning", true, LspStatus::Warning),
        ("error", true, LspStatus::Error),
    ] {
        handle_server_message(
            &json!({"method":"experimental/serverStatus", "params":{
                "health": health, "quiescent": quiescent, "message": "details"
            }}),
            &mut Vec::new(),
            &events,
            "file:///C:/workspace/main.rs",
            &HashMap::new(),
            &LspConfiguration::default(),
        );
        client.poll();
        assert_eq!(client.state, expected);
        assert_eq!(client.status, "details");
    }
    client.deactivate_document();
    assert_eq!(client.state, LspStatus::NoServer);
}

#[test]
fn server_logs_do_not_mark_a_running_server_as_failed() {
    let mut client = LspClient::default();
    client.uri = Some("file:///C:/workspace/main.rs".into());
    client.state = LspStatus::Connecting;
    let (events, receiver) = mpsc::channel();
    client.receiver = Some(receiver);
    events
        .send(ClientEvent::Log("loading workspace".into()))
        .unwrap();
    client.poll();
    assert_eq!(client.state, LspStatus::Connecting);
    drop(events);
    client.poll();
    assert_eq!(client.state, LspStatus::Error);
    assert!(client.status.contains("loading workspace"));
}

#[test]
fn queued_typing_discards_obsolete_changes_and_completions() {
    let commands = vec![
        ClientCommand::Change {
            version: 2,
            text: "a".into(),
        },
        ClientCommand::Completion {
            token: 1,
            uri: "file:///C:/test.rs".to_owned(),
            version: 1,
            position: Position::default(),
        },
        ClientCommand::Change {
            version: 3,
            text: "ab".into(),
        },
        ClientCommand::Completion {
            token: 2,
            uri: "file:///C:/test.rs".to_owned(),
            version: 2,
            position: Position::default(),
        },
        ClientCommand::Completion {
            token: 3,
            uri: "file:///C:/test.rs".to_owned(),
            version: 3,
            position: Position::default(),
        },
    ];
    let mut commands = coalesce_commands(commands);
    assert!(
        matches!(commands.pop_front(), Some(ClientCommand::Change { version: 3, text }) if text == "ab")
    );
    assert!(matches!(
        commands.pop_front(),
        Some(ClientCommand::Completion { token: 3, .. })
    ));
    assert!(commands.is_empty());
}

#[test]
fn long_startup_typing_backlog_sends_only_the_latest_change_and_completion() {
    let commands = (1..=500).flat_map(|version| {
        [
            ClientCommand::Change {
                version,
                text: format!("text {version}"),
            },
            ClientCommand::Completion {
                token: version as u64,
                uri: "file:///C:/test.rs".to_owned(),
                version,
                position: Position::default(),
            },
        ]
    });
    let mut commands = coalesce_commands(commands);
    assert_eq!(commands.len(), 2);
    assert!(matches!(
        commands.pop_front(),
        Some(ClientCommand::Change { version: 500, .. })
    ));
    assert!(matches!(
        commands.pop_front(),
        Some(ClientCommand::Completion { token: 500, .. })
    ));
}

#[test]
fn switching_documents_sends_close_before_open() {
    let close = document_close_message("file:///C:/first.rs");
    let open = document_open_message("file:///C:/second.rs", "rust", 1, "fn second() {}\n");
    assert_eq!(close["method"], "textDocument/didClose");
    assert_eq!(
        close["params"]["textDocument"]["uri"],
        "file:///C:/first.rs"
    );
    assert_eq!(open["method"], "textDocument/didOpen");
    assert_eq!(
        open["params"]["textDocument"]["uri"],
        "file:///C:/second.rs"
    );
}

#[test]
fn queued_changes_remain_ordered_across_document_switch_and_hover() {
    let commands = vec![
        ClientCommand::Change {
            version: 2,
            text: "first".into(),
        },
        ClientCommand::SwitchDocument {
            uri: "file:///second.rs".into(),
            language_id: "rust".into(),
            version: 1,
            text: String::new(),
        },
        ClientCommand::Change {
            version: 2,
            text: "second".into(),
        },
        ClientCommand::Hover {
            token: 1,
            position: Position::default(),
        },
        ClientCommand::Change {
            version: 3,
            text: "third".into(),
        },
    ];
    let mut commands = coalesce_commands(commands);
    assert!(
        matches!(commands.pop_front(), Some(ClientCommand::Change { text, .. }) if text == "first")
    );
    assert!(matches!(
        commands.pop_front(),
        Some(ClientCommand::SwitchDocument { .. })
    ));
    assert!(
        matches!(commands.pop_front(), Some(ClientCommand::Change { text, .. }) if text == "second")
    );
    assert!(matches!(
        commands.pop_front(),
        Some(ClientCommand::Hover { .. })
    ));
    assert!(
        matches!(commands.pop_front(), Some(ClientCommand::Change { text, .. }) if text == "third")
    );
    assert!(commands.is_empty());
}

#[test]
fn completion_and_diagnostic_payloads_are_parsed() {
    let items = parse_completions(&json!({
        "items": [{
            "label": "println!",
            "filterText": "println",
            "textEdit": {
                "newText": "println!()",
                "range": {
                    "start": {"line": 2, "character": 1},
                    "end": {"line": 2, "character": 4}
                }
            }
        }]
    }));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].insert_text, "println!()");
    assert_eq!(items[0].filter_text.as_deref(), Some("println"));
    assert_eq!(items[0].edit.unwrap().start.character, 1);

    let diagnostic = parse_diagnostic(&json!({
        "range": {
            "start": {"line": 3, "character": 2},
            "end": {"line": 4, "character": 5}
        },
        "severity": 2,
        "message": "warning"
    }))
    .expect("parse diagnostic");
    assert_eq!(diagnostic.line, 3);
    assert_eq!(diagnostic.end_line, 4);
    assert_eq!(diagnostic.message, "warning");
}

#[test]
fn completion_results_use_latest_prefix_and_ignore_stale_requests() {
    let mut client = LspClient::default();
    let (command_sender, _commands) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.uri = Some("file:///C:/test.rs".to_owned());
    client.version = 1;
    client.sender = Some(command_sender);
    client.receiver = Some(receiver);

    client.request_completion_for_prefix(Position::default(), "S");
    let stale_token = client.completion_token;
    client.request_completion_for_prefix(Position::default(), "Som");
    let current_token = client.completion_token;
    events
        .send(ClientEvent::Completions {
            token: current_token,
            uri: "file:///C:/test.rs".to_owned(),
            version: 1,
            items: parse_completions(&json!([
                {"label": "Some", "filterText": "Some"},
                {"label": "SomeStruct"},
                {"label": "sort"}
            ])),
        })
        .expect("send completion response");
    events
        .send(ClientEvent::Completions {
            token: stale_token,
            uri: "file:///C:/test.rs".to_owned(),
            version: 1,
            items: parse_completions(&json!([{"label": "SomethingStale"}])),
        })
        .expect("send stale completion response");

    client.poll();

    assert_eq!(
        client
            .completions()
            .iter()
            .map(|item| item.label.as_str())
            .collect::<Vec<_>>(),
        ["Some", "SomeStruct"]
    );
}

#[test]
fn definition_and_signature_help_responses_are_parsed() {
    let definition = parse_location(&json!([{
        "uri": "file:///C:/workspace/lib.rs",
        "range": {
            "start": {"line": 7, "character": 3},
            "end": {"line": 7, "character": 8}
        }
    }]))
    .expect("parse definition");
    assert_eq!(definition.uri, "file:///C:/workspace/lib.rs");
    assert_eq!(
        definition.position,
        Position {
            line: 7,
            character: 3
        }
    );

    let signature = parse_signature_help(&json!({
        "activeSignature": 0,
        "signatures": [{
            "label": "fn greet(name: &str)",
            "documentation": {
                "kind": "markdown",
                "value": "Returns a greeting."
            }
        }]
    }))
    .expect("parse signature help");
    assert_eq!(signature.label, "fn greet(name: &str)");
    assert_eq!(
        signature.documentation.as_deref(),
        Some("Returns a greeting.")
    );
}

#[test]
fn signature_help_highlights_active_parameter_with_utf16_offsets() {
    let signature = parse_signature_help(&json!({
        "activeSignature": 1,
        "activeParameter": 0,
        "signatures": [
            {"label": "f()"},
            {"label": "f(😀: i32, name: &str)", "activeParameter": 1,
             "parameters": [
                {"label": [2, 9]},
                {"label": [11, 21], "documentation": {"kind":"markdown","value":"The **name**."}}
             ]}
        ]
    })).expect("signature");
    assert_eq!(signature.active_signature, 1);
    assert_eq!(signature.signature_count, 2);
    assert_eq!(
        &signature.label[signature.active_range.unwrap()],
        "name: &str"
    );
    assert_eq!(
        signature.parameter_documentation.as_deref(),
        Some("The **name**.")
    );
    assert_eq!(utf16_offset_to_byte("😀x", 1), None);
    assert!(parse_signature_help(&json!({"signatures":[]})).is_none());
    let label = parse_signature_help(&json!({"activeParameter": 0, "signatures":[{
        "label":"f(name: &str)", "parameters":[{"label":"name: &str"}]
    }]}))
    .unwrap();
    assert_eq!(&label.label[label.active_range.unwrap()], "name: &str");
    let malformed = parse_signature_help(&json!({"signatures":[{
        "label":"f(😀)", "parameters":[{"label":[3,4]}]
    }]}))
    .unwrap();
    assert!(malformed.active_range.is_none());
}

#[test]
fn rename_workspace_edits_parse_and_reject_resource_operations() {
    let edit = parse_workspace_edit(&json!({
        "documentChanges": [{
            "textDocument": {"uri": "file:///C:/test.rs", "version": 4},
            "edits": [{"range": {"start":{"line":0,"character":0},
                "end":{"line":0,"character":3}}, "newText":"new"}]
        }]
    }))
    .unwrap();
    assert_eq!(edit[0].version, Some(4));
    assert_eq!(edit[0].edits[0].1, "new");
    assert!(parse_workspace_edit(&json!({"documentChanges":[{"kind":"rename"}]})).is_err());
    assert!(parse_workspace_edit(&json!({"changes":{"file:///C:/test.rs":[{}]}})).is_err());
    assert!(parse_workspace_edit(&json!({"changeAnnotations":{"a":{"label":"x","needsConfirmation":true}},"changes":{"file:///C:/test.rs":[]}})).is_err());
}

#[test]
fn code_actions_preserve_edit_and_report_unsupported_commands() {
    let actions = parse_code_actions(&json!([
        {"title":"Fix", "edit":{"changes":{"file:///C:/test.rs":[
            {"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"newText":"x"}
        ]}}},
        {"title":"Run", "command":{"command":"server.run"}},
        {"title":"Unavailable", "disabled":{"reason":"Not applicable"}}
    ])).unwrap();
    assert_eq!(actions[0].edits.as_ref().unwrap()[0].edits[0].1, "x");
    assert!(actions[1].edits.is_err());
    assert_eq!(actions[2].edits.as_ref().unwrap_err(), "Not applicable");
}

#[test]
fn formatting_requests_respect_advertised_capabilities() {
    let mut client = LspClient::default();
    let (commands, receiver) = mpsc::channel();
    client.uri = Some("file:///C:/test.rs".into());
    client.sender = Some(commands);
    client.capabilities = ServerCapabilities {
        completion: true,
        ..ServerCapabilities::default()
    };
    assert!(!client.request_format());
    assert!(!client.request_format_range(
        Position::default(),
        Position { line: 0, character: 1 },
        4,
    ));
    assert!(receiver.try_recv().is_err());
    client.capabilities.formatting = true;
    assert!(client.request_format());
    assert!(matches!(
        receiver.try_recv(),
        Ok(ClientCommand::Format { .. })
    ));
}

#[test]
fn formatting_method_not_found_is_treated_as_no_changes() {
    let mut client = LspClient::default();
    let (commands, _commands_receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.uri = Some("file:///C:/test.rs".into());
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    for response in [
        json!({"error":{"code":-32601,"message":"Unhandled method textDocument/formatting"}}),
        json!({"error":{"code":-32603,"message":"Unhandled method textDocument/formatting"}}),
    ] {
        assert!(client.request_format());
        let token = client.action_token;
        let version = client.version;
        handle_response(
            PendingRequest::Format("file:///C:/test.rs".into(), token, version),
            &response,
            &events,
        );
        client.poll();
        assert!(client.take_format().unwrap().unwrap().is_empty());
    }
}

#[test]
fn formatting_response_parses_edits_and_rejects_stale_results() {
    let mut client = LspClient::default();
    let (commands, _receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.uri = Some("file:///C:/test.rs".into());
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    assert!(client.request_format());
    let token = client.action_token;
    let version = client.version;
    handle_response(
        PendingRequest::Format("file:///C:/test.rs".into(), token, version),
        &json!({"result":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"newText":"x"}]}),
        &events,
    );
    client.poll();
    assert_eq!(client.take_format().unwrap().unwrap()[0].edits[0].1, "x");
    assert!(client.request_format());
    let token = client.action_token;
    client.change_document("changed");
    handle_response(
        PendingRequest::Format("file:///C:/test.rs".into(), token, version),
        &json!({"result":[]}),
        &events,
    );
    client.poll();
    assert!(client.take_format().unwrap().is_err());
}

#[test]
fn references_and_rename_responses_reject_stale_document_versions() {
    let mut client = LspClient::default();
    let (commands, _receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.uri = Some("file:///C:/test.rs".into());
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    assert!(client.request_references(Position::default()));
    assert!(client.request_rename(Position::default(), "new".into()));
    let old_version = client.version;
    client.change_document("changed");
    events
        .send(ClientEvent::References {
            uri: "file:///C:/test.rs".into(),
            token: client.references_token,
            version: old_version,
            result: Ok(Vec::new()),
        })
        .unwrap();
    events
        .send(ClientEvent::Rename {
            uri: "file:///C:/test.rs".into(),
            token: client.rename_token,
            version: old_version,
            result: Ok(Vec::new()),
        })
        .unwrap();
    client.poll();
    assert!(client.take_references().unwrap().is_err());
    assert!(client.take_rename().unwrap().is_err());
}

#[test]
fn stale_signature_responses_do_not_reopen_dismissed_help() {
    let mut client = LspClient::default();
    let (commands, _receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.uri = Some("file:///C:/test.rs".into());
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    client.request_signature_help(Position::default());
    let token = client.signature_token;
    client.clear_signature_help();
    events
        .send(ClientEvent::SignatureHelp {
            uri: "file:///C:/test.rs".into(),
            token,
            contents: parse_signature_help(&json!({"signatures":[{"label":"f()"}]})),
        })
        .unwrap();
    client.poll();
    assert!(client.signature_help().is_none());
    assert!(!client.signature_help_active());
}

#[test]
fn hover_and_hover_definition_responses_are_parsed() {
    let (events, receiver) = mpsc::channel();
    let markdown = "```rust\nfn greet(name: &str) -> Result<bool, i32>\n```\nReturns **true**.";
    let hover_result = json!({
        "result": {
            "contents": {
                "kind": "markdown",
                "value": markdown
            }
        }
    });
    handle_response(PendingRequest::Hover(5), &hover_result, &events);

    let definition_result = json!({
        "result": {
            "uri": "file:///C:/workspace/src/lib.rs",
            "range": {
                "start": {"line": 8, "character": 4},
                "end": {"line": 8, "character": 9}
            }
        }
    });
    handle_response(
        PendingRequest::HoverDefinition(5),
        &definition_result,
        &events,
    );

    assert!(matches!(
        receiver.try_recv(),
        Ok(ClientEvent::Hover {
            token: 5,
            contents: Some(contents)
        }) if contents == markdown
    ));
    assert!(matches!(
        receiver.try_recv(),
        Ok(ClientEvent::HoverDefinition {
            token: 5,
            location: Some(location)
        }) if location.uri == "file:///C:/workspace/src/lib.rs"
            && location.position.line == 8
    ));
}

#[test]
fn closed_completion_popup_ignores_late_server_responses() {
    let mut client = LspClient::default();
    let (sender, _commands) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.sender = Some(sender);
    client.receiver = Some(receiver);

    client.request_completion_for_prefix(Position::default(), "");
    client.close_completion();
    events
        .send(ClientEvent::Completions {
            token: 1,
            uri: "file:///C:/test.rs".to_owned(),
            version: 1,
            items: vec![CompletionItem {
                label: "stale".to_owned(),
                insert_text: "stale".to_owned(),
                filter_text: None,
                edit: None,
            }],
        })
        .expect("send late completion response");

    client.poll();

    assert!(!client.completion_open());
    assert!(client.completions().is_empty());
}

#[test]
fn stale_mouse_hover_responses_are_ignored_after_pointer_moves() {
    let mut client = LspClient::default();
    let (command_sender, _commands) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.sender = Some(command_sender);
    client.receiver = Some(receiver);

    client.request_hover_details(Position::default());
    let stale_token = client.hover_token;
    client.clear_hover();
    client.request_hover_details(Position {
        line: 4,
        character: 2,
    });
    let current_token = client.hover_token;
    let location = Location {
        uri: "file:///C:/workspace/src/lib.rs".to_owned(),
        position: Position {
            line: 8,
            character: 4,
        },
    };
    events
        .send(ClientEvent::Hover {
            token: stale_token,
            contents: Some("stale hover".to_owned()),
        })
        .expect("send stale hover");
    events
        .send(ClientEvent::HoverDefinition {
            token: stale_token,
            location: Some(location.clone()),
        })
        .expect("send stale definition");
    events
        .send(ClientEvent::Hover {
            token: current_token,
            contents: Some("current hover".to_owned()),
        })
        .expect("send current hover");
    events
        .send(ClientEvent::HoverDefinition {
            token: current_token,
            location: Some(location.clone()),
        })
        .expect("send current definition");

    client.poll();

    assert_eq!(client.hover(), Some("current hover"));
    assert_eq!(
        client
            .hover_definition()
            .map(|definition| definition.uri.as_str()),
        Some(location.uri.as_str())
    );
}

#[test]
fn completion_lists_keep_all_server_items() {
    let items: Vec<Value> = (0..128)
        .map(|index| json!({"label": format!("completion-{index}")}))
        .collect();

    assert_eq!(parse_completions(&json!(items)).len(), 128);
}

#[test]
fn file_uris_escape_and_restore_path_characters() {
    let path = PathBuf::from(r"C:\workspace\space name\file#1.rs");
    let uri = path_to_uri(&path);
    assert!(uri.starts_with("file:///c:/"));
    assert!(uri.contains("space%20name"));
    assert!(uri.contains("file%231.rs"));
    assert_eq!(uri_to_path(&uri), Some(path));
}

#[test]
fn extended_windows_paths_are_normalized_before_uri_encoding() {
    let drive_path = PathBuf::from(r"\\?\C:\workspace\main.rs");
    assert_eq!(path_to_uri(&drive_path), "file:///c:/workspace/main.rs");
    assert_eq!(
        normalize_windows_extended_path(r"\\?\UNC\server\share\main.rs"),
        r"\\server\share\main.rs"
    );
    assert_eq!(
        uri_to_path("file://server/share/main.rs"),
        Some(PathBuf::from(r"\\server\share\main.rs"))
    );
}

#[test]
fn diagnostics_match_uris_with_different_windows_drive_letter_case() {
    let (events, receiver) = mpsc::channel();
    let mut output = Vec::new();
    handle_server_message(
        &json!({
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": "file:///c:/workspace/main.rs",
                "version": 2,
                "diagnostics": [{
                    "range": {
                        "start": {"line": 0, "character": 0},
                        "end": {"line": 0, "character": 3}
                    },
                    "message": "test diagnostic"
                }]
            }
        }),
        &mut output,
        &events,
        "file:///C:/workspace/main.rs",
        &HashMap::new(),
        &LspConfiguration::default(),
    );

    let Ok(ClientEvent::Diagnostics {
        uri,
        version,
        items,
    }) = receiver.try_recv()
    else {
        panic!("diagnostic URI with a different drive-letter case was ignored");
    };
    assert_eq!(uri, "file:///c:/workspace/main.rs");
    assert_eq!(version, Some(2));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].message, "test diagnostic");
}

#[test]
fn workspace_configuration_passes_python_and_general_language_server_settings() {
    use crate::settings::TypeCheckingMode;
    let (events, _receiver) = mpsc::channel();
    let python = PythonEnvironment {
        label: "venv: .venv".into(),
        interpreter: PathBuf::from(r"C:\workspace\.venv\Scripts\python.exe"),
        venv_path: Some(PathBuf::from(r"C:\workspace")),
    };
    let configuration = LspConfiguration {
        python_environment: Some(python),
        type_checking_mode: TypeCheckingMode::Strict,
        extra_paths: vec![PathBuf::from(r"C:\workspace\libs")],
        server_settings: serde_json::from_value(json!({
            "python": {"analysis": {"diagnosticMode": "workspace"}},
            "rust-analyzer": {"checkOnSave": false}
        }))
        .unwrap(),
        preferred_servers: std::collections::BTreeMap::new(),
    };
    let mut output = Vec::new();
    handle_server_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "workspace/configuration",
            "params": {"items": [
                {"section": "python"},
                {"section": "pyright"},
                {"section": "other"},
                {"section": "rust-analyzer"},
                {"section": "rust-analyzer.checkOnSave"}
            ]}
        }),
        &mut output,
        &events,
        "file:///C:/workspace/main.py",
        &HashMap::new(),
        &configuration,
    );
    let text = String::from_utf8(output).expect("utf8 LSP response");
    let body = text.split_once("\r\n\r\n").expect("LSP response body").1;
    let message: Value = serde_json::from_str(body).expect("JSON LSP response");
    assert_eq!(message["id"], json!(7));
    let result = message["result"]
        .as_array()
        .expect("configuration result array");
    assert_eq!(result.len(), 5);
    assert_eq!(
        result[0]["pythonPath"],
        r"C:\workspace\.venv\Scripts\python.exe"
    );
    assert_eq!(result[0]["venvPath"], r"C:\workspace");
    assert_eq!(result[0]["analysis"]["typeCheckingMode"], "strict");
    assert_eq!(
        result[0]["analysis"]["extraPaths"],
        json!([r"C:\workspace\libs"])
    );
    assert_eq!(result[0]["analysis"]["diagnosticMode"], "workspace");
    assert_eq!(result[1]["typeCheckingMode"], "strict");
    assert_eq!(result[2]["typeCheckingMode"], "strict");
    assert_eq!(result[2]["extraPaths"], json!([r"C:\workspace\libs"]));
    assert_eq!(result[3]["typeCheckingMode"], "strict");
    assert_eq!(result[3]["extraPaths"], json!([r"C:\workspace\libs"]));
    assert_eq!(result[3]["checkOnSave"], false);
    assert_eq!(result[4], false);

    assert_eq!(
        configuration_result(
            &json!({"items": [{"section": "python"}]}),
            &LspConfiguration::default()
        ),
        json!([Value::Null])
    );
}

#[test]
fn tab_switches_reuse_the_server_only_for_the_same_workspace_and_executable() {
    let root = Path::new(r"C:\workspace");
    let server = Path::new(r"C:\tools\rust-analyzer.exe");
    assert!(can_reuse_server(
        true,
        Some(root),
        Some(server),
        Some(root),
        server,
    ));
    assert!(!can_reuse_server(
        true,
        Some(root),
        Some(server),
        Some(Path::new(r"C:\other")),
        server,
    ));
    assert!(!can_reuse_server(
        true,
        Some(root),
        Some(server),
        Some(root),
        Path::new(r"C:\tools\pyright.exe"),
    ));
    assert!(!can_reuse_server(
        false,
        Some(root),
        Some(server),
        Some(root),
        server,
    ));
}

#[test]
fn document_sync_messages_carry_the_complete_buffer() {
    let source = "fn first() {}\nfn second() {}\n";
    let opened = document_open_message("file:///C:/workspace/main.rs", "rust", 1, source);
    assert_eq!(opened["method"], "textDocument/didOpen");
    assert_eq!(opened["params"]["textDocument"]["text"], source);

    let changed = document_change_message("file:///C:/workspace/main.rs", 2, source);
    assert_eq!(changed["method"], "textDocument/didChange");
    assert_eq!(changed["params"]["contentChanges"][0]["text"], source);

    let saved = document_save_message("file:///C:/workspace/main.rs");
    assert_eq!(saved["method"], "textDocument/didSave");
    assert_eq!(
        saved["params"]["textDocument"]["uri"],
        "file:///C:/workspace/main.rs"
    );
}

#[test]
fn save_and_pull_diagnostics_refresh_without_accepting_stale_responses() {
    let uri = "file:///C:/workspace/main.rs";
    let mut client = LspClient::default();
    client.uri = Some(uri.into());
    client.version = 2;
    client.document_versions.insert(uri.into(), 2);
    let (commands, command_receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    let diagnostic = |message: &str| Diagnostic {
        line: 0,
        end_line: 0,
        start: 0,
        end: 1,
        severity: 1,
        message: message.into(),
        raw: Value::Null,
    };

    assert!(client.request_diagnostics());
    let token = client.diagnostics_token;
    match command_receiver.try_recv().unwrap() {
        ClientCommand::PullDiagnostics {
            token: pulled,
            version,
        } => {
            assert_eq!(pulled, token);
            assert_eq!(version, 2);
        }
        _ => panic!("expected a diagnostic pull"),
    }
    events
        .send(ClientEvent::PulledDiagnostics {
            uri: uri.into(),
            token: token - 1,
            version: 2,
            items: vec![diagnostic("stale pull")],
        })
        .unwrap();
    client.poll();
    assert!(client.diagnostics().is_empty());
    events
        .send(ClientEvent::PulledDiagnostics {
            uri: uri.into(),
            token,
            version: 2,
            items: vec![diagnostic("fresh pull")],
        })
        .unwrap();
    client.poll();
    assert_eq!(client.diagnostics().len(), 1);
    assert_eq!(client.diagnostics()[0].message, "fresh pull");

    assert!(client.request_diagnostics());
    let pull_token = client.diagnostics_token;
    let _ = command_receiver.try_recv().unwrap();
    assert!(client.save_document());
    assert!(matches!(
        command_receiver.try_recv().unwrap(),
        ClientCommand::Save
    ));
    events
        .send(ClientEvent::PulledDiagnostics {
            uri: uri.into(),
            token: pull_token,
            version: 2,
            items: Vec::new(),
        })
        .unwrap();
    client.poll();
    assert_eq!(client.diagnostics().len(), 1);
    assert_eq!(client.diagnostics()[0].message, "fresh pull");

    let parsed = parse_pull_diagnostics(&json!({"kind": "full", "items": [{
        "range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 1}},
        "severity": 1,
        "message": "pulled"
    }]}))
    .unwrap();
    assert_eq!(parsed.len(), 1);
    assert!(parse_pull_diagnostics(&json!({"kind": "unchanged"})).is_none());

    let coalesced = coalesce_commands(vec![
        ClientCommand::Change {
            version: 2,
            text: "a".into(),
        },
        ClientCommand::Save,
        ClientCommand::Change {
            version: 3,
            text: "b".into(),
        },
    ]);
    assert_eq!(coalesced.len(), 3);
}

#[test]
fn document_versions_increase_independently_per_file() {
    let mut client = LspClient::default();
    let first = "file:///C:/workspace/first.rs";
    let second = "file:///C:/workspace/second.rs";

    assert_eq!(client.next_document_version(first), 1);
    assert_eq!(client.next_document_version(first), 2);
    assert_eq!(client.next_document_version(second), 1);
    assert_eq!(client.next_document_version(first), 3);
}

#[test]
fn workspace_diagnostics_discard_stale_publications() {
    let directory = std::env::temp_dir().join(format!(
        "nova-lsp-workspace-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let path = directory.join("other.rs");
    std::fs::write(&path, "fn other() {}").unwrap();
    let root = directory.canonicalize().unwrap();
    let uri = path_to_uri(&path);
    let diagnostic = Diagnostic {
        line: 0,
        end_line: 0,
        start: 0,
        end: 1,
        severity: 1,
        message: "problem".into(),
        raw: Value::Null,
    };
    let mut client = LspClient::default();
    client.document_versions.insert(uri.clone(), 2);
    client.uri = Some(uri.clone());
    client.root = Some(root.clone());
    client.version = 2;
    let (events, receiver) = mpsc::channel();
    client.receiver = Some(receiver);
    events
        .send(ClientEvent::Diagnostics {
            uri: uri.clone(),
            version: Some(1),
            items: vec![diagnostic.clone()],
        })
        .unwrap();
    client.poll();
    assert_eq!(client.workspace_diagnostic_count(&root), 0);
    events
        .send(ClientEvent::Diagnostics {
            uri: uri.clone(),
            version: Some(2),
            items: vec![diagnostic],
        })
        .unwrap();
    client.poll();
    assert_eq!(client.workspace_diagnostics(&root).len(), 1);
    assert_eq!(
        client.workspace_diagnostic_count(&root.join("other-workspace")),
        0
    );
    events
        .send(ClientEvent::Diagnostics {
            uri,
            version: Some(2),
            items: Vec::new(),
        })
        .unwrap();
    client.poll();
    assert_eq!(client.workspace_diagnostic_count(&root), 0);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn server_messages_forward_diagnostics_for_inactive_files() {
    let (events, receiver) = mpsc::channel();
    let mut output = Vec::new();
    handle_server_message(
        &json!({
            "method": "textDocument/publishDiagnostics",
            "params": {"uri": "file:///C:/workspace/other.rs", "diagnostics": []}
        }),
        &mut output,
        &events,
        "file:///C:/workspace/active.rs",
        &HashMap::new(),
        &LspConfiguration::default(),
    );
    assert!(
        matches!(receiver.try_recv(), Ok(ClientEvent::Diagnostics { uri, .. }) if uri.ends_with("other.rs"))
    );
}

#[test]
fn live_diagnostics_ignore_stale_document_versions() {
    let mut client = LspClient::default();
    let current_uri = "file:///C:/workspace/current.rs";
    client.uri = Some(current_uri.to_owned());
    client.version = 2;
    let (events, receiver) = mpsc::channel();
    client.receiver = Some(receiver);
    let make_diagnostic = |severity, message: &str| Diagnostic {
        line: 0,
        end_line: 0,
        start: 0,
        end: 1,
        severity,
        message: message.to_owned(),
        raw: Value::Null,
    };
    events
        .send(ClientEvent::Diagnostics {
            uri: "file:///C:/workspace/other.rs".to_owned(),
            version: Some(2),
            items: vec![make_diagnostic(1, "other file error")],
        })
        .expect("send inactive document diagnostics");
    events
        .send(ClientEvent::Diagnostics {
            uri: current_uri.to_owned(),
            version: Some(1),
            items: vec![make_diagnostic(1, "stale error")],
        })
        .expect("send stale diagnostics");
    events
        .send(ClientEvent::Diagnostics {
            uri: current_uri.to_owned(),
            version: Some(2),
            items: vec![make_diagnostic(2, "current warning")],
        })
        .expect("send current diagnostics");

    client.poll();

    assert_eq!(client.diagnostics().len(), 1);
    assert_eq!(client.diagnostics()[0].message, "current warning");
}

#[test]
fn lsp_server_error_is_not_hidden_by_disconnect() {
    let mut client = LspClient::default();
    let (command_sender, _commands) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.sender = Some(command_sender);
    client.receiver = Some(receiver);
    events
        .send(ClientEvent::Error(
            "rust-analyzer rejected initialize".to_owned(),
        ))
        .expect("send LSP error");
    drop(events);

    client.poll();

    assert_eq!(client.status, "LSP: rust-analyzer rejected initialize");
    assert_eq!(
        client.error_detail(),
        Some("LSP: rust-analyzer rejected initialize")
    );
}

#[test]
fn pyright_percent_encoded_drive_uris_match_active_python_documents() {
    let mut client = LspClient::default();
    let app_uri = "file:///c:/workspace/main.py";
    client.uri = Some(app_uri.to_owned());
    client.version = 1;
    client.document_versions.insert(app_uri.to_owned(), 1);
    let (events, receiver) = mpsc::channel();
    let (commands, _command_receiver) = mpsc::channel();
    client.receiver = Some(receiver);
    client.sender = Some(commands);
    events
        .send(ClientEvent::Diagnostics {
            uri: "file:///c%3A/workspace/main.py".to_owned(),
            version: Some(1),
            items: vec![Diagnostic {
                line: 1,
                end_line: 1,
                start: 18,
                end: 29,
                severity: 1,
                message: "\"missing_var\" is not defined".to_owned(),
                raw: Value::Null,
            }],
        })
        .expect("send pyright diagnostics");

    client.poll();

    assert_eq!(client.diagnostics().len(), 1);
    assert_eq!(
        client.diagnostics()[0].message,
        "\"missing_var\" is not defined"
    );
    assert_eq!(
        client
            .diagnostics_for_path(Path::new(r"C:\workspace\main.py"))
            .len(),
        1
    );

    client.change_document("changed");
    assert!(client.workspace_diagnostics.is_empty());
}

#[test]
fn switching_documents_keeps_known_diagnostics_until_republish() {
    let directory = std::env::temp_dir().join(format!(
        "nova-lsp-retain-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let main_path = directory.join("main.rs");
    let util_path = directory.join("util.rs");
    std::fs::write(&main_path, "fn main() {}").unwrap();
    std::fs::write(&util_path, "fn util() {}").unwrap();
    let root = directory.canonicalize().unwrap();
    let main_path = main_path.canonicalize().unwrap();
    let util_path = util_path.canonicalize().unwrap();
    let main_uri = path_to_uri(&main_path);
    let util_uri = path_to_uri(&util_path);
    let diagnostic = Diagnostic {
        line: 0,
        end_line: 0,
        start: 0,
        end: 1,
        severity: 1,
        message: "problem".into(),
        raw: Value::Null,
    };
    let mut client = LspClient::default();
    let (commands, _command_receiver) = mpsc::channel();
    client.sender = Some(commands);
    client.root = Some(root.clone());
    client.uri = Some(main_uri.clone());
    client.version = 1;
    client.document_versions.insert(main_uri.clone(), 1);
    client.set_diagnostics_for_path_for_test(&main_path, vec![diagnostic]);

    assert!(client.activate_document_for_test(&util_uri, "rust", "fn util() {}"));
    assert_eq!(client.workspace_diagnostic_count(&root), 1);
    assert!(client.activate_document_for_test(&main_uri, "rust", "fn main() {}"));
    assert_eq!(client.workspace_diagnostic_count(&root), 1);
    assert_eq!(client.diagnostics().len(), 0);
    assert_eq!(client.diagnostics_for_path(&main_path).len(), 1);
    assert_eq!(
        client.status_diagnostic_count(std::slice::from_ref(&root), Some(&main_path)),
        1
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn inlay_hints_parse_labels_and_positions() {
    let hints = parse_inlay_hints(&json!([
        {
            "position": {"line": 2, "character": 5},
            "label": ": i32",
            "kind": 1,
            "paddingLeft": true
        },
        {
            "position": {"line": 3, "character": 1},
            "label": [{"value": ": "}, {"value": "String"}],
            "paddingRight": true
        },
        {
            "position": {"line": 4, "character": 0},
            "label": "   "
        },
        {"label": "missing position"}
    ]));
    assert_eq!(hints.len(), 2);
    assert_eq!((hints[0].line, hints[0].character), (2, 5));
    assert_eq!(hints[0].label, ": i32");
    assert!(hints[0].padding_left);
    assert!(!hints[0].padding_right);
    assert_eq!((hints[1].line, hints[1].character), (3, 1));
    assert_eq!(hints[1].label, ": String");
    assert!(!hints[1].padding_left);
    assert!(hints[1].padding_right);
}

#[test]
fn organize_imports_and_inlay_hints_parse_and_reject_stale_events() {
    let uri = "file:///C:/test.rs";
    let mut client = LspClient::default();
    let (commands, _receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.uri = Some(uri.into());
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    client.version = 2;

    assert!(client.request_organize_imports());
    let token = client.action_token;
    let version = client.version;
    handle_response(
        PendingRequest::OrganizeImports(uri.into(), token, version),
        &json!({"result": [{
            "title": "Organize Imports",
            "kind": "source.organizeImports",
            "edit": {"changes": {uri: [{
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                "newText": "use std::fmt;"
            }]}}
        }]}),
        &events,
    );
    client.poll();
    let actions = client.take_organize_imports().unwrap().unwrap();
    assert_eq!(actions.len(), 1);
    assert!(actions[0].kind.contains("organizeImports"));
    assert_eq!(
        actions[0].edits.as_ref().unwrap()[0].edits[0].1,
        "use std::fmt;"
    );

    assert!(client.request_inlay_hints());
    let token = client.inlay_token;
    handle_response(
        PendingRequest::InlayHints(uri.into(), token, version),
        &json!({"result": [{
            "position": {"line": 1, "character": 4},
            "label": ": bool"
        }]}),
        &events,
    );
    client.poll();
    assert_eq!(client.inlay_hints().len(), 1);
    assert_eq!(client.inlay_hints()[0].label, ": bool");

    events
        .send(ClientEvent::InlayHints {
            uri: uri.into(),
            token,
            version: version - 1,
            items: Vec::new(),
        })
        .unwrap();
    client.poll();
    assert_eq!(client.inlay_hints().len(), 1);
}

#[test]
fn status_diagnostic_count_keeps_active_diagnostics_after_edits() {
    let directory = std::env::temp_dir().join(format!(
        "nova-lsp-status-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let file = directory.join("main.rs");
    std::fs::write(&file, "fn main() {}").unwrap();
    let root = directory.canonicalize().unwrap();
    let active = file.canonicalize().unwrap();
    let uri = path_to_uri(&file);
    let diagnostic = Diagnostic {
        line: 0,
        end_line: 0,
        start: 0,
        end: 1,
        severity: 1,
        message: "problem".into(),
        raw: Value::Null,
    };
    let mut client = LspClient::default();
    let (commands, _receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    client.uri = Some(uri.clone());
    client.root = Some(root.clone());
    client.version = 1;
    client.document_versions.insert(uri.clone(), 1);
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    let before = client.diagnostic_revision();
    events
        .send(ClientEvent::Diagnostics {
            uri,
            version: Some(1),
            items: vec![diagnostic.clone(), diagnostic],
        })
        .unwrap();
    client.poll();
    assert!(client.diagnostic_revision() != before);
    assert_eq!(
        client.status_diagnostic_count(std::slice::from_ref(&root), Some(&active)),
        2
    );
    assert_eq!(
        client.status_diagnostic_counts(std::slice::from_ref(&root), Some(&active)),
        DiagnosticCounts {
            errors: 2,
            ..DiagnosticCounts::default()
        }
    );
    client.change_document("fn main() { }");
    assert_eq!(
        client.status_diagnostic_count(std::slice::from_ref(&root), Some(&active)),
        2
    );
    assert_eq!(
        client.status_diagnostic_counts(std::slice::from_ref(&root), Some(&active)),
        DiagnosticCounts {
            errors: 2,
            ..DiagnosticCounts::default()
        }
    );
    std::fs::remove_dir_all(directory).unwrap();
}

fn wait_for_client(
    client: &mut LspClient,
    timeout: Duration,
    what: &str,
    mut ready: impl FnMut(&LspClient) -> bool,
) {
    let deadline = Instant::now() + timeout;
    loop {
        client.poll();
        if ready(client) {
            return;
        }
        if Instant::now() >= deadline {
            let peerdbg: Vec<_> = client
                .peers
                .iter()
                .map(|peer| {
                    (
                        peer.name.clone(),
                        peer.state,
                        peer.status.clone(),
                        peer.active_diagnostics.len(),
                        peer.workspace_diagnostics.len(),
                        peer.sender.is_some(),
                        peer.receiver.is_some(),
                    )
                })
                .collect();
            panic!(
                "timed out waiting for {what}: state={:?} effective={:?} status={} diagnostics={} logs={:?} trace={:?} peers={:?}",
                client.state,
                client.effective_state(),
                client.status,
                client.diagnostics().len(),
                client.server_logs,
                client.trace,
                peerdbg
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for_log(
    path: &Path,
    timeout: Duration,
    what: &str,
    mut ready: impl FnMut(&[Value]) -> bool,
) {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            let messages: Vec<Value> = text
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect();
            if ready(&messages) {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for fixture transcript: {what}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn fixture_server_protocol_transcript_covers_full_language_intelligence() {
    let directory = std::env::temp_dir().join(format!(
        "nova-lsp-fixture-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let file = directory.join("main.rs");
    let source = "fn fixture() {}\nlet value = 1;\n";
    std::fs::write(&file, source).unwrap();
    let log_path = directory.join("transcript.jsonl");
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("lsp_fixture.ps1");
    let script_arg: &'static str =
        Box::leak(script.to_string_lossy().into_owned().into_boxed_str());
    let log_arg: &'static str =
        Box::leak(log_path.to_string_lossy().into_owned().into_boxed_str());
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

    let mut client = LspClient::default();
    client.set_server_override_for_test(PathBuf::from("powershell.exe"), args, "fixture-ls");
    let configuration = LspConfiguration {
        server_settings: serde_json::from_value(json!({"fixture": {"enabled": true}})).unwrap(),
        ..LspConfiguration::default()
    };
    client.open_document(&file, Some(&directory), source, &configuration);
    wait_for_client(&mut client, Duration::from_secs(20), "fixture connect", |client| {
        client.state == LspStatus::Connected && client.diagnostics().len() == 3
    });

    let capabilities = client.capabilities();
    assert!(capabilities.incremental_sync);
    assert!(capabilities.semantic_tokens);
    assert!(capabilities.code_lens);
    assert!(capabilities.folding_ranges);
    assert!(capabilities.document_links);
    assert!(capabilities.call_hierarchy);
    assert!(capabilities.type_hierarchy);
    assert!(capabilities.selection_ranges);
    assert!(capabilities.code_action_resolve);
    assert!(capabilities.range_formatting);
    assert!(capabilities.on_type_formatting);
    assert!(capabilities.pull_diagnostics);
    assert!(capabilities.workspace_folders);
    assert!(capabilities.execute_command);
    let labels = server_capability_labels(capabilities);
    for expected in [
        "semantic tokens",
        "code lens",
        "folding ranges",
        "document links",
        "call hierarchy",
        "type hierarchy",
        "selection ranges",
        "incremental sync",
    ] {
        assert!(labels.contains(&expected), "missing capability label {expected}");
    }
    wait_for_client(&mut client, Duration::from_secs(10), "fixture progress", |client| {
        client.progress().iter().any(|progress| {
            progress.token == "fixture-index" && progress.percentage == Some(40)
        })
    });
    assert!(
        client
            .active_progress_label()
            .is_some_and(|label| label.contains("Indexing fixture"))
    );
    assert!(
        client
            .server_logs()
            .iter()
            .any(|line| line.contains("fixture ready"))
    );

    let diagnostics = client.diagnostics().to_vec();
    let error = diagnostics.iter().find(|d| d.severity == 1).unwrap();
    assert_eq!(error.source(), Some("fixture-ls"));
    assert_eq!(error.code().as_deref(), Some("E001"));
    assert_eq!(error.end_line, 1);
    assert!(error.is_unnecessary());
    assert_eq!(error.related_information().len(), 1);
    assert_eq!(error.related_information()[0].message, "declared here");
    assert!(error.message.contains('\n'));
    assert!(
        diagnostics
            .iter()
            .any(|d| d.severity == 2 && d.is_deprecated() && d.source() == Some("linter"))
    );
    assert!(diagnostics.iter().any(|d| d.severity == 3));

    wait_for_log(&log_path, Duration::from_secs(10), "initialize and configuration", |messages| {
        let initialized = messages.iter().any(|message| {
            message["method"] == "initialize"
                && message["params"]["workspaceFolders"]
                    .as_array()
                    .is_some_and(|folders| !folders.is_empty())
        });
        let configured = messages.iter().any(|message| {
            message["id"] == "cfg-1"
                && message["result"][0]["enabled"] == json!(true)
        });
        initialized && configured
    });

    client.change_document("fn fixture() {}\nlet value = 2;\n");
    wait_for_log(&log_path, Duration::from_secs(10), "incremental didChange", |messages| {
        messages.iter().any(|message| {
            message["method"] == "textDocument/didChange"
                && message["params"]["textDocument"]["version"] == json!(2)
                && message["params"]["contentChanges"][0]["range"]["start"]["line"] == json!(1)
                && message["params"]["contentChanges"][0]["range"]["start"]["character"] == json!(12)
                && message["params"]["contentChanges"][0]["range"]["end"]["character"] == json!(13)
                && message["params"]["contentChanges"][0]["text"] == json!("2")
        })
    });

    client.request_completion_for_prefix(Position { line: 0, character: 3 }, "");
    wait_for_client(&mut client, Duration::from_secs(10), "completion", |client| {
        client.completions().len() == 2
    });
    assert_eq!(client.completions()[0].label, "fixture_fn");

    client.request_hover(Position { line: 0, character: 3 });
    wait_for_log(&log_path, Duration::from_secs(10), "first hover request", |messages| {
        messages
            .iter()
            .any(|message| message["method"] == "textDocument/hover")
    });
    client.request_hover(Position { line: 0, character: 4 });
    wait_for_client(&mut client, Duration::from_secs(10), "hover", |client| {
        client
            .hover()
            .is_some_and(|hover| hover.contains("Fixture hover"))
    });
    assert!(
        client
            .trace_entries()
            .iter()
            .any(|line| line.contains("cancelled textDocument/hover")),
        "{:?}",
        client.trace_entries()
    );

    let hover_cancellations = client
        .trace_entries()
        .iter()
        .filter(|line| line.contains("cancelled textDocument/hover"))
        .count();
    client.request_hover_details(Position { line: 0, character: 3 });
    wait_for_client(
        &mut client,
        Duration::from_secs(10),
        "mouse hover details",
        |client| {
            client
                .hover()
                .is_some_and(|hover| hover.contains("Fixture hover"))
                && client.hover_definition().is_some()
        },
    );
    assert_eq!(
        client
            .trace_entries()
            .iter()
            .filter(|line| line.contains("cancelled textDocument/hover"))
            .count(),
        hover_cancellations,
        "hover details must not cancel the hover request: {:?}",
        client.trace_entries()
    );

    client.request_definition(Position { line: 0, character: 3 });
    wait_for_client(&mut client, Duration::from_secs(10), "definition", |client| {
        client.definition.is_some()
    });
    let definition = client.take_definition().unwrap();
    assert_eq!(definition.position.line, 1);
    assert_eq!(definition.position.character, 4);

    client.request_references(Position { line: 0, character: 3 });
    wait_for_client(&mut client, Duration::from_secs(10), "references", |client| {
        client.references.is_some()
    });
    let references = client.take_references().unwrap().unwrap();
    assert_eq!(references.len(), 2);

    client.request_rename(Position { line: 0, character: 3 }, "renamed".into());
    wait_for_client(&mut client, Duration::from_secs(10), "rename", |client| {
        client.rename.is_some()
    });
    let rename = client.take_rename().unwrap().unwrap();
    assert_eq!(rename.len(), 1);
    assert_eq!(rename[0].edits[0].1, "renamed");

    client.request_signature_help(Position { line: 0, character: 2 });
    wait_for_client(&mut client, Duration::from_secs(10), "signature help", |client| {
        client.signature_help().is_some()
    });
    assert_eq!(
        client.signature_help().unwrap().label,
        "fn fixture(value: i32)"
    );

    client.request_format_with_tab_size(2);
    wait_for_client(&mut client, Duration::from_secs(10), "format", |client| {
        client.format_result.is_some()
    });
    assert_eq!(client.take_format().unwrap().unwrap()[0].edits[0].1, "formatted");

    client.request_format_range(
        Position { line: 0, character: 0 },
        Position { line: 0, character: 4 },
        2,
    );
    wait_for_client(&mut client, Duration::from_secs(10), "range format", |client| {
        client.format_result.is_some()
    });
    assert_eq!(
        client.take_format().unwrap().unwrap()[0].edits[0].1,
        "range-formatted"
    );

    client.request_format_on_type(Position { line: 0, character: 4 }, ";", 2);
    wait_for_client(&mut client, Duration::from_secs(10), "on-type format", |client| {
        client.format_result.is_some()
    });
    assert_eq!(
        client.take_format().unwrap().unwrap()[0].edits[0].1,
        "typed-format"
    );

    client.request_quick_fix(Position { line: 0, character: 4 });
    wait_for_client(&mut client, Duration::from_secs(10), "quick fixes", |client| {
        client.quick_fix_result.is_some()
    });
    let actions = client.take_quick_fix().unwrap().unwrap();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].title, "Fix E001");
    assert!(actions[0].edits.is_ok());
    assert!(actions[1].resolvable);
    client.resolve_code_action(&actions[1]);
    wait_for_client(&mut client, Duration::from_secs(10), "resolve action", |client| {
        client.code_action_resolved.is_some()
    });
    let resolved = client.take_code_action_resolved().unwrap().unwrap();
    assert_eq!(resolved[0].edits[0].1, "resolved");

    client.request_organize_imports();
    wait_for_client(&mut client, Duration::from_secs(10), "organize imports", |client| {
        client.organize_imports_result.is_some()
    });
    let organized = client.take_organize_imports().unwrap().unwrap();
    assert_eq!(organized[0].title, "Organize imports");
    assert_eq!(
        organized[0].edits.as_ref().unwrap()[0].edits[0].1,
        "organized"
    );

    client.request_source_action("source.fixAll");
    wait_for_client(&mut client, Duration::from_secs(10), "fix all", |client| {
        client.quick_fix_result.is_some()
    });
    let fix_all = client.take_quick_fix().unwrap().unwrap();
    assert_eq!(fix_all[0].title, "Fix all");
    assert_eq!(fix_all[0].edits.as_ref().unwrap()[0].edits[0].1, "fixed-all");

    client.request_source_action("refactor.extract");
    wait_for_client(&mut client, Duration::from_secs(10), "extract refactor", |client| {
        client.quick_fix_result.is_some()
    });
    let extract = client.take_quick_fix().unwrap().unwrap();
    assert!(extract[0].resolvable);

    client.request_inlay_hints();
    wait_for_client(&mut client, Duration::from_secs(10), "inlay hints", |client| {
        !client.inlay_hints().is_empty()
    });
    assert_eq!(client.inlay_hints()[0].label, ": i32");
    assert!(client.inlay_hints()[0].padding_left);

    client.request_semantic_tokens();
    wait_for_client(&mut client, Duration::from_secs(10), "semantic tokens", |client| {
        client.semantic_tokens().len() == 3
    });
    let tokens = client.semantic_tokens();
    assert_eq!(tokens[0].token_type, "keyword");
    assert_eq!(tokens[0].modifiers, vec!["declaration".to_owned()]);
    assert_eq!(tokens[1].line, 0);
    assert_eq!(tokens[1].start, 7);
    assert_eq!(tokens[1].token_type, "function");
    assert_eq!(tokens[2].line, 1);
    assert_eq!(tokens[2].start, 0);
    assert_eq!(tokens[2].modifiers, vec!["definition".to_owned()]);

    client.request_code_lenses();
    wait_for_client(&mut client, Duration::from_secs(10), "code lenses", |client| {
        !client.code_lenses().is_empty()
    });
    assert_eq!(client.code_lenses()[0].title, "1 reference");
    assert_eq!(
        client.code_lenses()[0].command.as_ref().unwrap().0,
        "fixture.run"
    );

    client.request_folding_ranges();
    wait_for_client(&mut client, Duration::from_secs(10), "folding ranges", |client| {
        !client.folding_ranges().is_empty()
    });
    assert_eq!(client.folding_ranges()[0].start_line, 0);
    assert_eq!(client.folding_ranges()[0].end_line, 1);

    client.request_document_links();
    wait_for_client(&mut client, Duration::from_secs(10), "document links", |client| {
        !client.document_links().is_empty()
    });
    assert_eq!(
        client.document_links()[0].target.as_deref(),
        Some("https://example.com/fixture")
    );

    client.request_selection_ranges(Position { line: 0, character: 4 });
    wait_for_client(&mut client, Duration::from_secs(10), "selection ranges", |client| {
        client.selection_ranges().len() == 3
    });
    let ranges = client.selection_ranges();
    assert_eq!(ranges[0].depth, 0);
    assert_eq!(ranges[0].end, Position { line: 0, character: 16 });
    assert_eq!(ranges[2].depth, 2);
    assert_eq!(ranges[2].start, Position { line: 0, character: 3 });

    client.request_call_hierarchy(Position { line: 0, character: 4 });
    wait_for_client(&mut client, Duration::from_secs(10), "call hierarchy", |client| {
        client.call_hierarchy_prepared.is_some()
    });
    let call_roots = client.take_call_hierarchy_prepared().unwrap().unwrap();
    assert_eq!(call_roots[0].name, "fixture");
    client.request_incoming_calls(&call_roots[0]);
    wait_for_client(&mut client, Duration::from_secs(10), "incoming calls", |client| {
        client.call_hierarchy_incoming.is_some()
    });
    let calls = client.take_call_hierarchy_incoming().unwrap().unwrap();
    assert_eq!(calls[0].item.name, "caller");
    assert_eq!(calls[0].from_ranges.len(), 1);

    client.request_type_hierarchy(Position { line: 0, character: 4 });
    wait_for_client(&mut client, Duration::from_secs(10), "type hierarchy", |client| {
        client.type_hierarchy_prepared.is_some()
    });
    let type_roots = client.take_type_hierarchy_prepared().unwrap().unwrap();
    assert_eq!(type_roots[0].name, "Fixture");
    client.request_supertypes(&type_roots[0]);
    wait_for_client(&mut client, Duration::from_secs(10), "supertypes", |client| {
        client.type_hierarchy_supertypes.is_some()
    });
    let supertypes = client.take_type_hierarchy_supertypes().unwrap().unwrap();
    assert_eq!(supertypes[0].name, "Base");

    client.request_document_symbols();
    wait_for_client(&mut client, Duration::from_secs(10), "document symbols", |client| {
        client.document_symbols.is_some()
    });
    let symbols = client.take_document_symbols().unwrap().unwrap();
    assert_eq!(symbols[0].name, "fixture");
    assert_eq!(symbols[0].kind, "Function");

    client.request_workspace_symbols("fix".into());
    wait_for_client(&mut client, Duration::from_secs(10), "workspace symbols", |client| {
        client.workspace_symbols.is_some()
    });
    let workspace_symbols = client.take_workspace_symbols().unwrap().unwrap();
    assert_eq!(workspace_symbols[0].name, "fixture");
    assert_eq!(client.workspace_symbol_cache_len(), 1);

    client.execute_command("fixture.run", vec![]);
    wait_for_client(&mut client, Duration::from_secs(10), "execute command", |client| {
        client.execute_command_result.is_some()
    });
    assert!(client.take_execute_command().unwrap().is_ok());

    let revision = client.diagnostic_revision();
    client.request_diagnostics();
    wait_for_client(&mut client, Duration::from_secs(10), "pull diagnostics", |client| {
        client.diagnostic_revision() > revision
    });
    assert_eq!(client.diagnostics().len(), 3);

    client.save_document();
    wait_for_client(&mut client, Duration::from_secs(10), "save and progress end", |client| {
        client.progress().is_empty()
            && client.state == LspStatus::Connected
            && client.status == "fixture indexed"
    });
    assert!(
        client
            .trace_entries()
            .iter()
            .any(|line| line.contains("→ textDocument/semanticTokens/full"))
    );
    assert!(
        client
            .trace_entries()
            .iter()
            .any(|line| line.starts_with("← "))
    );
    wait_for_log(&log_path, Duration::from_secs(10), "didSave", |messages| {
        messages
            .iter()
            .any(|message| message["method"] == "textDocument/didSave")
    });
    let _ = client.take_definition();
    drop(client);
    for _ in 0..100 {
        if std::fs::remove_dir_all(&directory).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!directory.exists());
}

fn multi_server_fixture_server(
    directory: &Path,
    name: &str,
    mode: &str,
) -> (ExtensionLspServer, PathBuf) {
    let log_path = directory.join(format!("{name}-transcript.jsonl"));
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("lsp_fixture.ps1");
    let args = vec![
        "-NoLogo".to_owned(),
        "-NoProfile".to_owned(),
        "-ExecutionPolicy".to_owned(),
        "Bypass".to_owned(),
        "-File".to_owned(),
        script.to_string_lossy().into_owned(),
        log_path.to_string_lossy().into_owned(),
        mode.to_owned(),
    ];
    (
        ExtensionLspServer {
            language: "multi-lang".to_owned(),
            program: "powershell.exe".to_owned(),
            args,
            name: name.to_owned(),
            install_hint: String::new(),
            install_command: String::new(),
            language_id: "multi-lang".to_owned(),
            file_extensions: vec![".multi".to_owned()],
        },
        log_path,
    )
}

fn cleanup_fixture_directory(directory: &Path) {
    for _ in 0..100 {
        if std::fs::remove_dir_all(directory).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!directory.exists());
}

#[test]
fn concurrent_multi_server_lsp_unions_capabilities_merges_diagnostics_and_routes_requests() {
    let directory = std::env::temp_dir().join(format!(
        "nova-lsp-multi-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let file = directory.join("main.multi");
    let source = "fn fixture() {}\nlet value = 1;\n";
    std::fs::write(&file, source).unwrap();
    let (core, core_log) = multi_server_fixture_server(&directory, "fixture-core", "core");
    let (secondary, secondary_log) =
        multi_server_fixture_server(&directory, "fixture-secondary", "secondary");

    let mut client = LspClient::default();
    assert!(client.set_extension_servers(vec![secondary.clone(), core.clone()]));
    assert!(!client.set_extension_servers(vec![core.clone(), secondary.clone()]));
    client.open_document(&file, Some(&directory), source, &LspConfiguration::default());
    wait_for_client(
        &mut client,
        Duration::from_secs(30),
        "both fixture servers connected with merged diagnostics",
        |client| {
            client.effective_state() == LspStatus::Connected && client.diagnostics().len() == 2
        },
    );

    assert_eq!(
        client.server_name_label().as_deref(),
        Some("fixture-core + fixture-secondary")
    );
    assert!(client.effective_status().contains("fixture-core"));
    assert!(client.effective_status().contains("fixture-secondary"));
    let capabilities = client.capabilities();
    assert!(capabilities.hover);
    assert!(capabilities.definition);
    assert!(capabilities.document_symbols);
    assert!(capabilities.completion);
    assert!(capabilities.formatting);
    assert!(capabilities.range_formatting);
    assert!(capabilities.on_type_formatting);
    assert!(!capabilities.semantic_tokens);

    let diagnostics = client.diagnostics().to_vec();
    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.source() == Some("fixture-core") && diagnostic.code().as_deref() == Some("CORE1")
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.source() == Some("fixture-secondary")
            && diagnostic.code().as_deref() == Some("SEC1")
    }));
    assert_eq!(client.diagnostics_for_path(&file).len(), 2);
    let aliased_file = directory.join(".").join("main.multi");
    let aliased_root = directory.join(".");
    assert_eq!(client.diagnostics_for_path(&aliased_file).len(), 2);
    assert_eq!(
        client.status_diagnostic_counts(std::slice::from_ref(&directory), Some(&file)),
        DiagnosticCounts {
            errors: 1,
            warnings: 1,
            ..DiagnosticCounts::default()
        }
    );
    assert_eq!(client.workspace_diagnostic_count(&directory), 2);
    assert_eq!(
        client.status_diagnostic_counts(std::slice::from_ref(&aliased_root), Some(&aliased_file)),
        DiagnosticCounts {
            errors: 1,
            warnings: 1,
            ..DiagnosticCounts::default()
        }
    );
    assert_eq!(client.workspace_diagnostic_count(&aliased_root), 2);

    client.clear_hover();
    client.request_hover(Position {
        line: 0,
        character: 4,
    });
    wait_for_client(&mut client, Duration::from_secs(20), "core hover routed", |client| {
        client
            .hover()
            .is_some_and(|hover| hover.contains("Core hover"))
    });

    client.request_completion_for_prefix(
        Position {
            line: 0,
            character: 4,
        },
        "sec",
    );
    wait_for_client(
        &mut client,
        Duration::from_secs(20),
        "secondary completion routed",
        |client| {
            client
                .completions()
                .iter()
                .any(|item| item.label == "secondary_fn")
        },
    );

    assert!(client.request_format());
    wait_for_client(&mut client, Duration::from_secs(20), "secondary format routed", |client| {
        client.format_result.is_some()
    });
    let format = client.take_format().unwrap().unwrap();
    assert_eq!(format[0].edits[0].1, "secondary-formatted");

    let updated = "fn fixture() {}\nlet value = 2;\n";
    client.change_document(updated);
    for (log_path, label) in [(&core_log, "core"), (&secondary_log, "secondary")] {
        wait_for_log(
            log_path,
            Duration::from_secs(20),
            &format!("{label} didChange broadcast"),
            |messages| {
                messages.iter().any(|message| {
                    message["method"] == "textDocument/didChange"
                        && message["params"]["textDocument"]["version"] == json!(2)
                })
            },
        );
    }
    client.save_document();
    for (log_path, label) in [(&core_log, "core"), (&secondary_log, "secondary")] {
        wait_for_log(
            log_path,
            Duration::from_secs(20),
            &format!("{label} didSave broadcast"),
            |messages| {
                messages
                    .iter()
                    .any(|message| message["method"] == "textDocument/didSave")
            },
        );
    }
    wait_for_client(&mut client, Duration::from_secs(20), "both remain connected", |client| {
        client.effective_state() == LspStatus::Connected && client.diagnostics().len() == 2
    });

    drop(client);
    cleanup_fixture_directory(&directory);
}

#[test]
fn multi_server_lsp_honors_preferred_server_and_arbitrates_missing_capabilities() {
    let directory = std::env::temp_dir().join(format!(
        "nova-lsp-multi-preferred-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let file = directory.join("main.multi");
    let source = "fn fixture() {}\nlet value = 1;\n";
    std::fs::write(&file, source).unwrap();
    let (core, core_log) = multi_server_fixture_server(&directory, "fixture-core", "core");
    let (secondary, secondary_log) =
        multi_server_fixture_server(&directory, "fixture-secondary", "secondary");

    let mut client = LspClient::default();
    client.set_extension_servers(vec![core, secondary]);
    let mut configuration = LspConfiguration::default();
    configuration
        .preferred_servers
        .insert("multi-lang".to_owned(), "fixture-secondary".to_owned());
    client.open_document(&file, Some(&directory), source, &configuration);
    wait_for_client(
        &mut client,
        Duration::from_secs(30),
        "preferred fixture servers connected",
        |client| {
            client.effective_state() == LspStatus::Connected && client.diagnostics().len() == 2
        },
    );

    assert_eq!(
        client.server_name_label().as_deref(),
        Some("fixture-secondary + fixture-core")
    );
    assert!(client.capabilities().completion);
    assert!(client.capabilities().hover);

    assert!(client.request_format());
    wait_for_client(
        &mut client,
        Duration::from_secs(20),
        "preferred server formats",
        |client| client.format_result.is_some(),
    );
    let format = client.take_format().unwrap().unwrap();
    assert_eq!(format[0].edits[0].1, "secondary-formatted");

    client.request_completion_for_prefix(
        Position {
            line: 0,
            character: 4,
        },
        "sec",
    );
    wait_for_client(
        &mut client,
        Duration::from_secs(20),
        "preferred server completes",
        |client| {
            client
                .completions()
                .iter()
                .any(|item| item.label == "secondary_fn")
        },
    );

    client.clear_hover();
    client.request_hover(Position {
        line: 0,
        character: 4,
    });
    wait_for_client(
        &mut client,
        Duration::from_secs(20),
        "peer hover arbitration",
        |client| {
            client
                .hover()
                .is_some_and(|hover| hover.contains("Core hover"))
        },
    );

    let hover_log = std::fs::read_to_string(&core_log).unwrap_or_default();
    let completion_log = std::fs::read_to_string(&secondary_log).unwrap_or_default();
    assert!(hover_log.contains("textDocument/hover"));
    assert!(completion_log.contains("textDocument/completion"));
    assert!(completion_log.contains("textDocument/formatting"));

    drop(client);
    cleanup_fixture_directory(&directory);
}

#[test]
fn cancel_pending_requests_clears_progress_bumps_tokens_and_signals_worker() {
    let mut client = LspClient::default();
    assert!(!client.cancel_pending_requests());
    let (commands, command_receiver) = mpsc::channel();
    let (events, receiver) = mpsc::channel::<ClientEvent>();
    client.sender = Some(commands);
    client.receiver = Some(receiver);
    client.progress.push(ProgressState {
        token: "index".into(),
        title: "Indexing".into(),
        message: None,
        percentage: Some(10),
        cancellable: true,
        done: false,
    });
    client.hover_token = 41;
    client.completion_token = 42;
    assert!(client.cancel_pending_requests());
    match command_receiver.try_recv() {
        Ok(ClientCommand::CancelAll) => {}
        _ => panic!("expected CancelAll command"),
    }
    assert!(client.progress().is_empty());
    assert!(client.active_progress_label().is_none());
    assert!(client.hover_token > 41);
    assert!(client.completion_token > 42);
    drop(events);
}
