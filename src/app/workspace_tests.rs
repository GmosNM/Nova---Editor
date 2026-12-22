use super::*;
use std::sync::atomic::Ordering;

fn temp_dir(tag: &str) -> PathBuf {
    let directory = env::temp_dir().join(format!(
        "nova-workspace-{tag}-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn test_config() -> EditorConfig {
    let mut config = EditorConfig::default();
    config.format_on_save = false;
    config.autosave = false;
    config.backup_history = false;
    config.onboarding_complete = true;
    config.watch_external_files = false;
    config
}

fn editor_with_config_dir(config_dir: &Path) -> EditorApp {
    fs::create_dir_all(config_dir).unwrap();
    let mut config = test_config();
    config.format_on_save = false;
    EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        config,
        Some(config_dir.to_path_buf()),
    )
}

fn key_event(key: Key, modifiers: egui::Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn run_frame<R>(
    ctx: &egui::Context,
    events: Vec<Event>,
    f: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let mut f = Some(f);
    let mut result = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(1100.0, 760.0),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            result = Some((f.take().unwrap())(ui));
        },
    );
    output.textures_delta.clear();
    result.unwrap()
}

fn poll_jobs_until(
    editor: &mut EditorApp,
    ctx: &egui::Context,
    mut done: impl FnMut(&EditorApp) -> bool,
) {
    for _ in 0..3000 {
        editor.poll_index_jobs(ctx);
        editor.poll_search_jobs(ctx);
        if done(editor) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for background job (status: {})", editor.status);
}

fn tab_index_for(editor: &EditorApp, path: &Path) -> usize {
    editor
        .tabs
        .iter()
        .find(|(_, document)| document.file.as_deref() == Some(path))
        .map(|(index, _)| index)
        .expect("tab for path exists")
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap()
}

#[test]
fn workspace_file_roundtrip_multi_root_and_layered_settings() {
    let base = temp_dir("workspace-file");
    let root_a = base.join("root_a");
    let root_b = base.join("root_b");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    fs::write(root_a.join("Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
    fs::write(root_b.join("README.md"), "# b\n").unwrap();
    fs::create_dir_all(root_a.join(".nova")).unwrap();
    fs::write(
        settings::workspace_settings_path(&root_a),
        r#"{"font_size":14.0,"word_wrap":true,"lsp_server_settings":"{\"a\":1,\"shared\":1}"}"#,
    )
    .unwrap();

    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root_a.clone());
    assert!(editor.workspace_state.trust_prompt_open);
    assert_eq!(editor.config.font_size, 14.0);
    assert!(editor.config.word_wrap);

    editor.add_workspace_folder_path(root_b.clone());
    assert_eq!(editor.workspace.roots().len(), 2);
    editor.workspace_state.workspace_name = "Demo".to_owned();
    editor.workspace_state.workspace_file_settings = settings::WorkspaceSettings {
        font_size: Some(17.0),
        word_wrap: Some(false),
        lsp_server_settings: Some(r#"{"shared":2,"b":2}"#.to_owned()),
        ..Default::default()
    };
    editor.reload_workspace_settings();
    assert_eq!(editor.config.font_size, 14.0);
    assert!(editor.config.word_wrap);
    let server_settings: serde_json::Value =
        serde_json::from_str(&editor.config.lsp.server_settings).unwrap();
    assert_eq!(server_settings["shared"], 1);
    assert_eq!(server_settings["a"], 1);
    assert_eq!(server_settings["b"], 2);

    let workspace_path = base.join("demo.nova-workspace");
    assert!(editor.save_workspace_file(workspace_path.clone()));
    let raw = fs::read_to_string(&workspace_path).unwrap();
    let mut saved: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(saved["version"], workspace::WORKSPACE_FILE_VERSION);
    assert_eq!(saved["name"], "Demo");
    assert_eq!(saved["folders"].as_array().unwrap().len(), 2);
    assert_eq!(saved["folders"][0], "root_a");
    assert_eq!(saved["folders"][1], "root_b");
    let loaded = workspace::load_workspace_file(&workspace_path).unwrap();
    assert_eq!(loaded.name, "Demo");
    assert_eq!(loaded.roots, vec![canonical(&root_a), canonical(&root_b)]);

    saved["settings"]["font_size"] = serde_json::json!(19.0);
    fs::write(&workspace_path, serde_json::to_vec_pretty(&saved).unwrap()).unwrap();
    let mut restored = editor_with_config_dir(&base.join("config2"));
    restored.open_workspace_file(workspace_path.clone());
    assert_eq!(restored.workspace.roots(), &[canonical(&root_a), canonical(&root_b)]);
    assert_eq!(restored.workspace_state.workspace_name, "Demo");
    assert_eq!(
        restored.workspace_state.workspace_file.as_deref(),
        Some(canonical(&workspace_path).as_path())
    );
    assert_eq!(restored.workspace_state.workspace_file_settings.font_size, Some(19.0));
    assert_eq!(restored.config.font_size, 14.0);
    assert!(restored.workspace_state.trust_prompt_open);
    assert!(restored
        .workspace_state
        .workspace_tabs
        .iter()
        .any(|tabs| tabs.len() == 2));

    let mut empty = editor_with_config_dir(&base.join("config3"));
    assert!(!empty.save_workspace_file(base.join("none.nova-workspace")));
    assert!(empty.status.contains("Open a workspace folder first"));
    let _ = fs::remove_dir_all(base);
}

#[test]
fn legacy_workspace_files_migrate_and_future_versions_are_rejected() {
    let base = temp_dir("workspace-migrate");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();

    let legacy_path = base.join("legacy.nova-workspace");
    fs::write(
        &legacy_path,
        r#"{"name":"Legacy","folders":["  root  ","","root/../root"],"settings":{"font_size":15.0}}"#,
    )
    .unwrap();
    let loaded = workspace::load_workspace_file(&legacy_path).unwrap();
    assert_eq!(loaded.name, "Legacy");
    assert_eq!(loaded.roots, vec![canonical(&root)]);
    assert_eq!(loaded.settings.font_size, Some(15.0));

    let mut file: workspace::WorkspaceFile =
        serde_json::from_str(r#"{"folders":["  root  ",""]}"#).unwrap();
    assert_eq!(file.version, 0);
    assert!(file.migrate().unwrap());
    assert_eq!(file.version, workspace::WORKSPACE_FILE_VERSION);
    assert_eq!(file.folders, vec!["root"]);
    assert!(!file.migrate().unwrap());

    let future_path = base.join("future.nova-workspace");
    fs::write(
        &future_path,
        format!(
            r#"{{"version":{},"folders":["root"]}}"#,
            workspace::WORKSPACE_FILE_VERSION + 1
        ),
    )
    .unwrap();
    let error = workspace::load_workspace_file(&future_path).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("newer than supported version"));
    let _ = fs::remove_dir_all(base);
}

#[test]
fn workspace_trust_prompt_gating_and_session_persistence() {
    let base = temp_dir("trust");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("note.txt");
    fs::write(&file, "alpha\nbeta\n").unwrap();
    let config_dir = base.join("config");

    let mut editor = editor_with_config_dir(&config_dir);
    editor.open_workspace_path(root.clone());
    assert!(editor.workspace_state.trust_prompt_open);
    assert!(!editor.workspace_trusted());
    assert!(!editor.ensure_workspace_trusted("AI commands"));
    assert!(editor.status.contains("Restricted mode"));
    assert!(editor.workspace_state.trust_prompt_open);

    let ctx = egui::Context::default();
    run_frame(&ctx, vec![], |ui| {
        let ctx = ui.ctx().clone();
        editor.show_trust_prompt(&ctx);
    });
    assert!(editor.workspace_state.trust_prompt_open);
    run_frame(
        &ctx,
        vec![key_event(Key::Escape, egui::Modifiers::NONE)],
        |ui| {
            let ctx = ui.ctx().clone();
            editor.show_trust_prompt(&ctx);
        },
    );
    assert!(!editor.workspace_state.trust_prompt_open);
    assert!(!editor.workspace_trusted());

    assert!(!editor.ensure_workspace_trusted("project tasks"));
    assert!(editor.workspace_state.trust_prompt_open);
    editor.approve_workspace_trust();
    assert!(editor.workspace_trusted());
    assert!(!editor.workspace_state.trust_prompt_open);
    assert!(editor.ensure_workspace_trusted("project tasks"));

    editor.open_path(file);
    editor.persist_session().unwrap();
    let mut restored = editor_with_config_dir(&config_dir);
    restored.restore_session();
    assert!(restored.workspace_trusted());
    restored.revoke_workspace_trust();
    assert!(!restored.workspace_trusted());
    assert!(restored.status.contains("restricted mode"));
    restored.persist_session().unwrap();
    let mut third = editor_with_config_dir(&config_dir);
    third.restore_session();
    assert!(!third.workspace_trusted());
    let _ = fs::remove_dir_all(base);
}

#[test]
fn restore_trusted_workspaces_matches_session_for_workspace_argument() {
    let base = temp_dir("trust-cli");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let config_dir = base.join("config");
    let mut first = editor_with_config_dir(&config_dir);
    first.open_workspace_path(root.clone());
    first.approve_workspace_trust();
    first.persist_session().unwrap();

    let mut second = editor_with_config_dir(&config_dir);
    second.restore_trusted_workspaces();
    second.open_workspace_path(root.clone());
    assert!(second.workspace_trusted());
    assert!(!second.workspace_state.trust_prompt_open);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn workspace_tabs_cycle_pin_recent_and_switcher() {
    let base = temp_dir("workspace-tabs");
    let root_a = base.join("alpha");
    let root_b = base.join("beta");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root_a.clone());
    assert_eq!(editor.workspace_state.workspace_tabs.len(), 1);
    assert_eq!(editor.workspace_state.active_workspace_tab, 0);
    editor.add_workspace_folder_path(root_b.clone());
    assert_eq!(editor.workspace_state.workspace_tabs.len(), 2);
    assert_eq!(editor.workspace_state.active_workspace_tab, 1);
    assert_eq!(editor.workspace.roots().len(), 2);

    editor.switch_workspace_tab(0);
    assert_eq!(editor.workspace_state.active_workspace_tab, 0);
    assert_eq!(editor.workspace.roots(), &[canonical(&root_a)]);
    editor.cycle_workspace_tab(1);
    assert_eq!(editor.workspace_state.active_workspace_tab, 1);
    assert_eq!(editor.workspace.roots().len(), 2);
    editor.cycle_workspace_tab(1);
    assert_eq!(editor.workspace_state.active_workspace_tab, 0);
    editor.cycle_workspace_tab(-1);
    assert_eq!(editor.workspace_state.active_workspace_tab, 1);

    editor.toggle_workspace_pin(&root_b);
    assert_eq!(
        editor.ordered_recent_workspaces().first().map(|path| canonical(path)),
        Some(canonical(&root_b))
    );
    editor.toggle_workspace_pin(&root_b);
    assert!(editor.workspace_state.pinned_workspaces.is_empty());
    assert!(editor.ordered_recent_workspaces().len() >= 2);

    editor.workspace_state.workspace_switcher_open = true;
    let ctx = egui::Context::default();
    run_frame(
        &ctx,
        vec![key_event(Key::Escape, egui::Modifiers::NONE)],
        |ui| {
            let ctx = ui.ctx().clone();
            editor.show_workspace_switcher(&ctx);
        },
    );
    assert!(!editor.workspace_state.workspace_switcher_open);

    editor.close_workspace_tab(1);
    assert_eq!(editor.workspace_state.workspace_tabs.len(), 1);
    assert_eq!(editor.workspace.roots(), &[canonical(&root_a)]);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn bookmarks_landmarks_jump_and_session_conversion() {
    let base = temp_dir("bookmarks");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("book.txt");
    fs::write(&file, "first line\nsecond line\nthird line\n").unwrap();
    let outside = base.join("outside.txt");
    fs::write(&outside, "outside\n").unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    editor.open_path(file.clone());
    let canonical_file = canonical(&file);

    editor.row = 0;
    editor.col = 1;
    editor.toggle_bookmark();
    assert_eq!(editor.workspace_state.bookmarks.len(), 1);
    assert_eq!(editor.workspace_state.bookmarks[0].label, "first line");
    assert!(editor.workspace_state.bookmarks[0].display_label().starts_with("★ book.txt:1"));
    editor.toggle_bookmark();
    assert!(editor.workspace_state.bookmarks.is_empty());

    editor.row = 1;
    editor.col = 2;
    editor.toggle_bookmark();
    editor.row = 2;
    editor.set_temporary_landmark();
    assert_eq!(editor.workspace_state.bookmarks.len(), 2);
    assert!(editor.workspace_state.bookmarks.iter().any(|bookmark| bookmark.temporary));
    editor.row = 0;
    editor.set_temporary_landmark();
    assert_eq!(editor.workspace_state.bookmarks.len(), 2);
    assert_eq!(
        editor
            .workspace_state
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.temporary)
            .count(),
        1
    );

    let permanent = editor
        .workspace_state
        .bookmarks
        .iter()
        .find(|bookmark| !bookmark.temporary)
        .cloned()
        .unwrap();
    editor.row = 1;
    editor.col = 7;
    editor.open_bookmark(&permanent);
    assert_eq!((editor.row, editor.col), (1, 2));
    editor.jump_bookmark(1);
    assert_eq!(editor.row, 0);
    editor.clear_temporary_landmarks();
    assert_eq!(editor.workspace_state.bookmarks.len(), 1);

    editor.workspace_state.bookmarks.push(workspace_ui::Bookmark {
        path: Some(outside),
        row: 0,
        col: 0,
        label: "outside".to_owned(),
        temporary: false,
    });
    let saved = editor.bookmarks_to_session();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].path.as_deref(), Some(canonical_file.as_path()));
    editor.load_bookmarks_from_session(vec![
        settings::SessionBookmark {
            path: Some(canonical_file.clone()),
            row: 0,
            col: 3,
            label: "first".to_owned(),
            temporary: false,
        },
        settings::SessionBookmark {
            path: None,
            row: 0,
            col: 0,
            label: "scratch".to_owned(),
            temporary: true,
        },
    ]);
    assert_eq!(editor.workspace_state.bookmarks.len(), 2);
    assert!(editor.workspace_state.bookmarks[1].temporary);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn closing_tab_operations_keep_unsaved_and_capture_closed_tabs() {
    let base = temp_dir("close-tabs");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    let c = root.join("c.txt");
    let d = root.join("d.txt");
    for path in [&a, &b, &c, &d] {
        fs::write(path, "line\nsecond\n").unwrap();
    }
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    for path in [&a, &b, &c, &d] {
        editor.open_path(path.clone());
    }
    let c_index = tab_index_for(&editor, &canonical(&c));
    editor.tabs.iter_mut().find(|(index, _)| *index == c_index).unwrap().1.modified = true;
    let b_index = tab_index_for(&editor, &canonical(&b));
    assert!(editor.switch_active_tab(b_index));
    editor.close_tabs_to_right();
    assert_eq!(editor.tabs.len(), 3);
    assert!(editor.status.contains("1 unsaved kept"));
    assert!(editor.tabs.iter().any(|(_, document)| document.file == Some(canonical(&c))));
    assert!(editor.tabs.iter().all(|(_, document)| document.file != Some(canonical(&d))));
    assert!(editor.workspace_state.closed_tabs.last().unwrap().path == Some(canonical(&d)));

    let b_index = tab_index_for(&editor, &canonical(&b));
    assert!(editor.switch_active_tab(b_index));
    editor.close_other_tabs();
    assert_eq!(editor.tabs.len(), 2);
    assert!(editor.status.contains("1 unsaved tab(s) kept open"));

    editor.close_saved_tabs();
    assert_eq!(editor.tabs.len(), 1);
    assert_eq!(editor.tabs.active().file.as_deref(), Some(canonical(&c).as_path()));
    assert!(editor.tabs.active().modified);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn closed_tabs_reload_clean_files_and_bound_retained_content() {
    let base = temp_dir("closed-tab-memory");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    fs::write(&a, "first
").unwrap();
    fs::write(&b, "other
").unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    editor.open_path(a.clone());
    editor.open_path(b.clone());

    let a_index = tab_index_for(&editor, &canonical(&a));
    assert_eq!(editor.close_tab_indices(vec![a_index]), 1);
    let closed = editor.workspace_state.closed_tabs.last().unwrap();
    assert_eq!(closed.path.as_deref(), Some(canonical(&a).as_path()));
    assert!(closed.content.is_none());

    fs::write(&a, "changed on disk
").unwrap();
    editor.reopen_closed_tab();
    assert_eq!(editor.tabs.active().file.as_deref(), Some(canonical(&a).as_path()));
    assert_eq!(editor.lines, ["changed on disk", ""]);

    let big = "x".repeat(5 * 1024 * 1024);
    let b_index = tab_index_for(&editor, &canonical(&b));
    let a_index = tab_index_for(&editor, &canonical(&a));
    for index in [b_index, a_index] {
        let (_, document) = editor.tabs.iter_mut().find(|(i, _)| *i == index).unwrap();
        document.lines = vec![big.clone(), String::new()];
        document.modified = true;
    }
    assert_eq!(editor.close_tab_indices(vec![b_index]), 1);
    let a_index = tab_index_for(&editor, &canonical(&a));
    assert_eq!(editor.close_tab_indices(vec![a_index]), 1);
    assert_eq!(editor.workspace_state.closed_tabs.len(), 1);
    let kept = editor.workspace_state.closed_tabs.last().unwrap();
    assert_eq!(kept.path.as_deref(), Some(canonical(&a).as_path()));
    assert_eq!(kept.content.as_ref().map(String::len), Some(big.len() + 1));
    let _ = fs::remove_dir_all(base);
}

#[test]
fn tab_pin_preview_group_reorder_sticky_and_reopen() {
    let base = temp_dir("tab-state");
    let root = base.join("root");
    let sub_dir = root.join("sub");
    let other_dir = root.join("other");
    fs::create_dir_all(&sub_dir).unwrap();
    fs::create_dir_all(&other_dir).unwrap();
    let sub = sub_dir.join("main.rs");
    let other = other_dir.join("main.rs");
    fs::write(&sub, "fn sub_main() {}\nline\n").unwrap();
    fs::write(&other, "fn other_main() {}\n").unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    editor.open_path(sub.clone());
    editor.open_path(other.clone());

    let other_idx = tab_index_for(&editor, &canonical(&other));
    editor.switch_active_tab(other_idx);
    editor.toggle_pin_active_tab();
    assert!(editor.tabs.active().pinned);
    assert!(!editor.tabs.active().preview);
    editor.set_active_tab_group(2);
    assert_eq!(editor.tabs.active().group, 2);

    let sub_idx = tab_index_for(&editor, &canonical(&sub));
    editor.switch_active_tab(sub_idx);
    assert!(editor.tabs.set_preview(sub_idx, true));
    assert!(editor.tabs.active().preview);
    editor.insert_text("x");
    assert!(!editor.tabs.active().preview);
    assert!(editor.lines[0].starts_with('x'));
    editor.tabs.active_mut().modified = false;
    assert!(editor.tabs.set_preview(sub_idx, true));
    editor.promote_active_preview_tab();
    assert!(!editor.tabs.active().preview);
    assert_eq!(editor.sticky_tab_label(sub_idx, true, true), "sub/main.rs");
    editor.tabs.active_mut().modified = true;
    assert_eq!(editor.sticky_tab_label(sub_idx, true, true), "sub/main.rs •");
    editor.tabs.active_mut().modified = false;

    let order_before: Vec<PathBuf> = editor
        .tabs
        .iter()
        .map(|(_, document)| document.file.clone().unwrap())
        .collect();
    editor.move_active_tab(1);
    let order_after: Vec<PathBuf> = editor
        .tabs
        .iter()
        .map(|(_, document)| document.file.clone().unwrap())
        .collect();
    assert_ne!(order_before, order_after);
    assert_eq!(editor.tabs.active().file.as_deref(), Some(canonical(&sub).as_path()));

    editor.tabs.active_mut().row = 1;
    editor.tabs.active_mut().col = 2;
    editor.tabs.active_mut().group = 3;
    let sub_id = editor.tabs.active().recovery_name.clone();
    let sub_index = tab_index_for(&editor, &canonical(&sub));
    let closed_tabs = editor.workspace_state.closed_tabs.len();
    assert_eq!(editor.close_tab_indices(vec![sub_index]), 1);
    assert_eq!(editor.workspace_state.closed_tabs.len(), closed_tabs + 1);
    editor.reopen_closed_tab();
    let reopened = editor.tabs.active();
    assert_eq!(reopened.file.as_deref(), Some(canonical(&sub).as_path()));
    assert_eq!(reopened.recovery_name, sub_id);
    assert_eq!((reopened.row, reopened.col), (1, 2));
    assert_eq!(reopened.group, 3);
    assert!(!reopened.preview);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn close_other_right_and_saved_tabs_skip_modified_tabs() {
    let base = temp_dir("close-more");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    let c = root.join("c.txt");
    let d = root.join("d.txt");
    for path in [&a, &b, &c, &d] {
        fs::write(path, "first\nsecond\n").unwrap();
    }
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    for path in [&a, &b, &c, &d] {
        editor.open_path(path.clone());
    }
    let c_idx = tab_index_for(&editor, &canonical(&c));
    editor.tabs.iter_mut().find(|(index, _)| *index == c_idx).unwrap().1.modified = true;
    let b_idx = tab_index_for(&editor, &canonical(&b));
    assert!(editor.switch_active_tab(b_idx));
    editor.close_tabs_to_right();
    assert_eq!(editor.tabs.len(), 3);
    assert!(editor.status.contains("1 unsaved kept"));
    assert!(editor.tabs.iter().any(|(_, document)| document.file == Some(canonical(&c))));

    let b_idx = tab_index_for(&editor, &canonical(&b));
    assert!(editor.switch_active_tab(b_idx));
    editor.close_other_tabs();
    assert_eq!(editor.tabs.len(), 2);
    assert!(editor.status.contains("1 unsaved tab(s) kept open"));
    assert!(editor.tabs.iter().any(|(_, document)| document.file == Some(canonical(&c))));
    let c_idx = tab_index_for(&editor, &canonical(&c));
    assert!(editor.switch_active_tab(c_idx));
    editor.close_saved_tabs();
    assert_eq!(editor.tabs.len(), 1);
    assert_eq!(editor.tabs.active().file.as_deref(), Some(canonical(&c).as_path()));
    assert!(editor.tabs.active().modified);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn outline_fallback_lsp_override_breadcrumbs_and_path_crumbs() {
    let base = temp_dir("outline");
    let root = base.join("root");
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let file = src_dir.join("demo.rs");
    fs::write(
        &file,
        "struct Alpha {\n    fn method() {\n    }\n}\nfn beta() {\n}\n",
    )
    .unwrap();
    let other = src_dir.join("other.rs");
    fs::write(&other, "fn elsewhere() {}\n").unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    editor.open_path(file.clone());
    let canonical_file = canonical(&file);

    editor.toggle_outline();
    assert!(editor.workspace_state.outline_open);
    assert!(editor.status.contains("Outline shown"));
    editor.refresh_outline_items();
    let names: Vec<String> = editor
        .workspace_state
        .outline_items
        .iter()
        .map(|item| item.name.clone())
        .collect();
    assert_eq!(names, ["Alpha", "method", "beta"]);
    let method_item = editor
        .workspace_state
        .outline_items
        .iter()
        .find(|item| item.name == "method")
        .cloned()
        .unwrap();
    assert_eq!(method_item.container, "Alpha");
    assert_eq!(method_item.depth, 1);

    let beta = editor
        .workspace_state
        .outline_items
        .iter()
        .find(|item| item.name == "beta")
        .cloned()
        .unwrap();
    assert_eq!(beta.row, 4);
    editor.jump_to_outline_item(beta);
    assert_eq!((editor.row, editor.col), (4, 3));
    assert!(editor.status.contains("beta (line 5)"));

    let crumbs = editor.file_path_crumbs();
    let labels: Vec<String> = crumbs.iter().map(|(_, label)| label.clone()).collect();
    assert_eq!(labels[0], "root");
    assert_eq!(labels[1], "src");
    assert_eq!(crumbs[1].0, canonical(&src_dir));

    let uri = lsp::path_to_uri(&canonical_file);
    let other_uri = lsp::path_to_uri(&canonical(&other));
    editor.apply_outline_lsp_symbols(vec![
        lsp::SymbolItem {
            name: "ImplBlock".to_owned(),
            detail: String::new(),
            kind: "class".to_owned(),
            container: String::new(),
            location: lsp::Location {
                uri: uri.clone(),
                position: lsp::Position { line: 0, character: 0 },
            },
            depth: 0,
        },
        lsp::SymbolItem {
            name: "run".to_owned(),
            detail: String::new(),
            kind: "method".to_owned(),
            container: "ImplBlock".to_owned(),
            location: lsp::Location {
                uri: uri.clone(),
                position: lsp::Position { line: 2, character: 4 },
            },
            depth: 1,
        },
        lsp::SymbolItem {
            name: "elsewhere".to_owned(),
            detail: String::new(),
            kind: "function".to_owned(),
            container: String::new(),
            location: lsp::Location {
                uri: other_uri,
                position: lsp::Position { line: 0, character: 0 },
            },
            depth: 0,
        },
    ]);
    editor.refresh_outline_items();
    let lsp_names: Vec<String> = editor
        .workspace_state
        .outline_items
        .iter()
        .map(|item| item.name.clone())
        .collect();
    assert_eq!(lsp_names, ["ImplBlock", "run"]);

    editor.row = 2;
    let chain: Vec<String> = editor
        .breadcrumb_symbol_items()
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(chain, ["ImplBlock", "run"]);
    editor.row = 0;
    let chain: Vec<String> = editor
        .breadcrumb_symbol_items()
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(chain, ["ImplBlock"]);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn search_editor_regex_replacement_decorations_apply_undo_and_stale_guard() {
    let base = temp_dir("search-editor");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    let binary = root.join("binary.dat");
    fs::write(&a, "let foo = 1;\nlet bar = 2;\n").unwrap();
    fs::write(&b, "let foo = 9;\n").unwrap();
    fs::write(&binary, [0u8, 1, 2, 3]).unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    editor.find_files_query = "seed".to_owned();
    editor.open_search_editor();
    assert!(editor.workspace_state.search_editor.open);
    assert_eq!(editor.workspace_state.search_editor.query, "seed");
    let query = r"let\s+(\w+)\s*=\s*(\d+);".to_owned();
    {
        let search = &mut editor.workspace_state.search_editor;
        search.query = query.clone();
        search.replacement = "$2 = $1;".to_owned();
        search.regex = true;
        search.case_sensitive = true;
        search.whole_word = false;
        search.multiline = false;
        search.include.clear();
        search.exclude.clear();
        search.open_editors_only = false;
        search.selection_only = false;
        search.show_decorations = false;
    }
    editor.run_search_editor();
    assert!(editor.workspace_state.search_editor_job.is_some());
    assert_eq!(editor.workspace_state.search_editor.queries.first(), Some(&query));
    let ctx = egui::Context::default();
    poll_jobs_until(&mut editor, &ctx, |editor| {
        editor.workspace_state.search_editor.results.is_some()
    });
    let results = editor.workspace_state.search_editor.results.clone().unwrap();
    assert_eq!(results.skipped_binary, 1);
    assert_eq!(results.files.len(), 2);
    let a_result = results
        .files
        .iter()
        .find(|file| file.path == canonical(&a))
        .unwrap();
    assert_eq!(a_result.matches.len(), 2);
    assert_eq!(a_result.matches[0].replacement, "1 = foo;");
    assert_eq!(a_result.matches[1].replacement, "2 = bar;");
    let b_result = results
        .files
        .iter()
        .find(|file| file.path == canonical(&b))
        .unwrap();
    assert_eq!(b_result.matches[0].replacement, "9 = foo;");

    let lines = ["let foo = 1;".to_owned(), "let bar = 2;".to_owned()];
    assert!(editor
        .search_editor_matches_for(Some(&canonical(&a)), &lines)
        .is_empty());
    editor.workspace_state.search_editor.show_decorations = true;
    let decorations = editor.search_editor_matches_for(Some(&canonical(&a)), &lines);
    assert_eq!(decorations.len(), 2);
    assert_eq!(decorations[0].start, CursorPosition { row: 0, col: 0 });
    assert_eq!(decorations[0].end, CursorPosition { row: 0, col: 12 });
    assert_eq!(decorations[1].start, CursorPosition { row: 1, col: 0 });

    assert_eq!(editor.apply_search_editor_results().unwrap(), 3);
    let a_tab = tab_index_for(&editor, &canonical(&a));
    editor.switch_active_tab(a_tab);
    assert_eq!(editor.lines, ["1 = foo;", "2 = bar;", ""]);
    assert!(editor.modified);
    assert_eq!(fs::read_to_string(&a).unwrap(), "let foo = 1;\nlet bar = 2;\n");
    assert!(editor.undo_last_workspace_replace());
    assert_eq!(editor.tabs.active().to_text(), "let foo = 1;\nlet bar = 2;\n");

    fs::write(&a, "changed on disk\n").unwrap();
    let error = editor.apply_search_editor_results().unwrap_err();
    assert!(error.contains("changed since preview"));
    run_frame(
        &ctx,
        vec![key_event(Key::Escape, egui::Modifiers::NONE)],
        |ui| {
            let ctx = ui.ctx().clone();
            editor.show_search_editor(&ctx);
        },
    );
    assert!(!editor.workspace_state.search_editor.open);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn search_editor_multiline_selection_scope_and_invalid_regex() {
    let base = temp_dir("search-direct");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let multi = root.join("multi.txt");
    let scoped = root.join("scoped.txt");
    fs::write(&multi, "alpha\nbeta\ngamma\n").unwrap();
    fs::write(&scoped, "foo bar foo\n").unwrap();
    let roots = vec![canonical(&root)];
    let multiline = tab_actions::build_search_editor_results(
        roots.clone(),
        "alpha.*beta".to_owned(),
        "X".to_owned(),
        workspace::SearchFileOptions {
            regex: true,
            case_sensitive: true,
            whole_word: false,
            multiline: true,
        },
        "*.txt".to_owned(),
        String::new(),
        HashMap::new(),
        false,
        None,
        false,
        None,
    )
    .unwrap();
    assert_eq!(multiline.files.len(), 1);
    let found = &multiline.files[0].matches[0];
    assert_eq!((found.start_row, found.start_col), (0, 0));
    assert_eq!((found.end_row, found.end_col), (1, 4));
    assert_eq!(found.replacement, "X");

    let scoped_path = canonical(&scoped);
    let mut open_buffers = HashMap::new();
    open_buffers.insert(scoped_path.clone(), "foo bar foo\n".to_owned());
    let scoped_results = tab_actions::build_search_editor_results(
        roots,
        "foo".to_owned(),
        "baz".to_owned(),
        workspace::SearchFileOptions {
            regex: false,
            case_sensitive: true,
            whole_word: true,
            multiline: false,
        },
        String::new(),
        String::new(),
        open_buffers,
        true,
        Some((scoped_path.clone(), 0, 8, 0, 11)),
        true,
        None,
    )
    .unwrap();
    assert_eq!(scoped_results.files.len(), 1);
    assert_eq!(scoped_results.files[0].path, scoped_path);
    assert_eq!(scoped_results.files[0].matches.len(), 1);
    assert_eq!(scoped_results.files[0].matches[0].byte_start, 8);
    assert_eq!(scoped_results.files[0].matches[0].replacement, "baz");

    assert!(workspace::build_search_regex(
        "(",
        workspace::SearchFileOptions {
            regex: true,
            ..Default::default()
        }
    )
    .is_err());
    let _ = fs::remove_dir_all(base);
}

fn tab_id_for(editor: &EditorApp, path: &Path) -> String {
    editor
        .tabs
        .iter()
        .find(|(_, document)| document.file.as_deref() == Some(path))
        .map(|(_, document)| document.recovery_name.clone())
        .expect("tab for path exists")
}

#[test]
fn quick_open_file_line_symbol_preview_and_split_picker_modes() {
    let base = temp_dir("quick-open");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let a = root.join("a.rs");
    let b = root.join("b.txt");
    let c = root.join("c.txt");
    fs::write(&a, "fn alpha() {}\nfn beta() {}\nline3\n").unwrap();
    fs::write(&b, "hello\n").unwrap();
    fs::write(&c, "world\n").unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    let ctx = egui::Context::default();

    editor.open_quick_open();
    assert!(editor.quick_open_open);
    assert!(editor.quick_open_job.is_some());
    poll_jobs_until(&mut editor, &ctx, |editor| {
        editor.quick_open_job.is_none() && editor.quick_open_files.len() == 3
    });
    assert_eq!(editor.quick_open_files.len(), 3);

    editor.quick_open_query = "txt".to_owned();
    editor.quick_open_index = 0;
    run_frame(
        &ctx,
        vec![key_event(Key::ArrowDown, egui::Modifiers::NONE)],
        |ui| editor.show_quick_open(ui.ctx()),
    );
    assert_eq!(editor.file.as_deref(), Some(canonical(&c).as_path()));
    assert!(editor.tabs.active().preview);
    run_frame(
        &ctx,
        vec![key_event(Key::Escape, egui::Modifiers::NONE)],
        |ui| editor.show_quick_open(ui.ctx()),
    );
    assert!(!editor.quick_open_open);

    editor.open_quick_open();
    poll_jobs_until(&mut editor, &ctx, |editor| {
        editor.quick_open_job.is_none() && editor.quick_open_files.len() == 3
    });
    editor.quick_open_query = "b.txt".to_owned();
    editor.quick_open_index = 0;
    run_frame(
        &ctx,
        vec![key_event(Key::Enter, egui::Modifiers::NONE)],
        |ui| editor.show_quick_open(ui.ctx()),
    );
    assert!(!editor.quick_open_open);
    assert_eq!(editor.file.as_deref(), Some(canonical(&b).as_path()));
    assert!(!editor.tabs.active().preview);

    editor.open_path(a.clone());
    editor.quick_open_open = true;
    editor.quick_open_query = ":3".to_owned();
    editor.quick_open_index = 0;
    run_frame(
        &ctx,
        vec![key_event(Key::Enter, egui::Modifiers::NONE)],
        |ui| editor.show_quick_open(ui.ctx()),
    );
    assert_eq!((editor.row, editor.col), (2, 0));

    editor.quick_open_open = true;
    editor.quick_open_query = "@beta".to_owned();
    editor.quick_open_index = 0;
    run_frame(
        &ctx,
        vec![key_event(Key::Enter, egui::Modifiers::NONE)],
        |ui| editor.show_quick_open(ui.ctx()),
    );
    assert_eq!((editor.row, editor.col), (1, 3));
    assert_eq!(editor.file.as_deref(), Some(canonical(&a).as_path()));

    editor.row = 0;
    editor.col = 0;
    editor.quick_open_open = true;
    editor.quick_open_query = "#beta".to_owned();
    editor.quick_open_index = 0;
    run_frame(&ctx, vec![], |ui| editor.show_quick_open(ui.ctx()));
    assert!(editor.workspace_state.symbol_job.is_some());
    poll_jobs_until(&mut editor, &ctx, |editor| {
        editor.workspace_state.symbol_job.is_none() && !editor.workspace_state.symbol_results.is_empty()
    });
    assert!(editor.status.contains("workspace symbols"));
    assert_eq!(editor.workspace_state.index.files().len(), 3);
    editor.quick_open_open = true;
    editor.quick_open_index = 0;
    run_frame(
        &ctx,
        vec![key_event(Key::Enter, egui::Modifiers::NONE)],
        |ui| editor.show_quick_open(ui.ctx()),
    );
    assert_eq!((editor.row, editor.col), (1, 3));
    assert_eq!(editor.file.as_deref(), Some(canonical(&a).as_path()));

    editor.switch_active_tab(tab_index_for(&editor, &canonical(&a)));
    editor.toggle_split_editor();
    assert!(editor.split.is_some());
    assert!(editor.split_picker_pending);
    assert!(editor.quick_open_open);
    poll_jobs_until(&mut editor, &ctx, |editor| {
        editor.quick_open_job.is_none() && editor.quick_open_files.len() == 3
    });
    editor.quick_open_query = "c.txt".to_owned();
    editor.quick_open_index = 0;
    run_frame(
        &ctx,
        vec![key_event(Key::Enter, egui::Modifiers::NONE)],
        |ui| editor.show_quick_open(ui.ctx()),
    );
    assert!(!editor.split_picker_pending);
    assert!(!editor.quick_open_open);
    let a_id = tab_id_for(&editor, &canonical(&a));
    let c_id = tab_id_for(&editor, &canonical(&c));
    let split = editor.split.as_ref().unwrap();
    assert_eq!(split.left, a_id);
    assert_eq!(split.right, c_id);
    assert!(!split.active_left);
    assert_eq!(editor.file.as_deref(), Some(canonical(&c).as_path()));
    let _ = fs::remove_dir_all(base);
}

#[test]
fn split_presets_orientation_minimize_maximize_and_drop_tab() {
    let base = temp_dir("split");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    let c = root.join("c.txt");
    for path in [&a, &b, &c] {
        fs::write(path, "alpha\nbeta\n").unwrap();
    }
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    editor.toggle_split_orientation();
    assert!(editor.status.contains("Open a split editor first"));
    editor.toggle_split_minimize();
    assert!(editor.status.contains("Open a split editor first"));
    editor.toggle_split_maximize();
    assert!(editor.status.contains("Open a split editor first"));

    for path in [&a, &b, &c] {
        editor.open_path(path.clone());
    }
    let a_idx = tab_index_for(&editor, &canonical(&a));
    let b_idx = tab_index_for(&editor, &canonical(&b));
    let c_idx = tab_index_for(&editor, &canonical(&c));
    let a_id = tab_id_for(&editor, &canonical(&a));
    let b_id = tab_id_for(&editor, &canonical(&b));
    let c_id = tab_id_for(&editor, &canonical(&c));
    editor.switch_active_tab(a_idx);

    editor.apply_layout_preset(workspace_ui::SplitLayoutPreset::HorizontalSplit);
    assert!(editor.split.is_some());
    assert!(!editor.quick_open_open);
    assert!(!editor.split_picker_pending);
    assert!(!editor.split.as_ref().unwrap().vertical);
    assert!(editor.status.contains("Layout preset"));

    let split = editor.split.as_ref().unwrap();
    assert_eq!(split.left, a_id);
    assert_eq!(split.right, b_id);
    assert!(split.vertical == false);
    editor.apply_layout_preset(workspace_ui::SplitLayoutPreset::VerticalSplit);
    assert!(editor.split.as_ref().unwrap().vertical);
    assert_eq!(editor.split.as_ref().unwrap().left, a_id);
    editor.toggle_split_orientation();
    assert!(!editor.split.as_ref().unwrap().vertical);
    assert!(editor.status.contains("stacked"));
    editor.toggle_split_orientation();
    assert!(editor.split.as_ref().unwrap().vertical);
    assert!(editor.status.contains("side-by-side"));

    editor.split.as_mut().unwrap().active_left = true;
    editor.toggle_split_minimize();
    let split = editor.split.as_ref().unwrap();
    assert!(split.minimized_left);
    assert!(!split.maximized_left);
    assert!(!split.maximized_right);
    assert!(editor.status.contains("minimized"));
    editor.toggle_split_minimize();
    assert!(!editor.split.as_ref().unwrap().minimized_left);
    assert!(editor.status.contains("restored"));

    editor.split.as_mut().unwrap().active_left = true;
    editor.toggle_split_maximize();
    let split = editor.split.as_ref().unwrap();
    assert!(split.maximized_left);
    assert!(!split.minimized_left);
    assert!(!split.minimized_right);
    assert!(!split.maximized_right);
    editor.split.as_mut().unwrap().active_left = false;
    editor.toggle_split_maximize();
    let split = editor.split.as_ref().unwrap();
    assert!(!split.maximized_left);
    assert!(split.maximized_right);
    editor.toggle_split_minimize();
    let split = editor.split.as_ref().unwrap();
    assert!(split.minimized_right);
    assert!(!split.maximized_left);
    assert!(!split.maximized_right);

    assert!(editor.drop_tab_into_split(c_idx, true));
    let split = editor.split.as_ref().unwrap();
    assert_eq!(split.left, c_id);
    assert_eq!(split.right, b_id);
    assert!(split.active_left);
    assert!(editor.status.contains("left pane"));
    assert!(editor.drop_tab_into_split(b_idx, false));
    let split = editor.split.as_ref().unwrap();
    assert_eq!(split.left, c_id);
    assert_eq!(split.right, b_id);
    assert!(!split.active_left);
    assert!(editor.status.contains("right pane"));
    assert!(editor.drop_tab_into_split(b_idx, true));
    let split = editor.split.as_ref().unwrap();
    assert_eq!(split.left, b_id);
    assert_eq!(split.right, c_id);

    editor.apply_layout_preset(workspace_ui::SplitLayoutPreset::Single);
    assert!(editor.split.is_none());
    assert!(!editor.drop_tab_into_split(b_idx, true));
    editor.apply_layout_preset(workspace_ui::SplitLayoutPreset::VerticalSplit);
    let split = editor.split.as_ref().unwrap();
    assert!(split.vertical);
    assert_ne!(split.left, split.right);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn workspace_index_async_rebuild_incremental_symbols_and_root_reset() {
    let base = temp_dir("index");
    let root = base.join("root");
    let root_b = base.join("root_b");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    let a = root.join("a.rs");
    let b = root.join("b.py");
    fs::write(&a, "fn alpha() {}\n").unwrap();
    fs::write(&b, "def beta():\n    pass\n").unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.open_workspace_path(root.clone());
    let ctx = egui::Context::default();

    editor.rebuild_index_async();
    assert!(editor.workspace_state.index_job.is_some());
    poll_jobs_until(&mut editor, &ctx, |editor| editor.workspace_state.index_job.is_none());
    assert!(editor.status.contains("Indexed 2 files"));
    assert_eq!(editor.workspace_state.index.files().len(), 2);
    assert_eq!(editor.workspace_state.index.roots(), &[canonical(&root)]);
    assert!(editor.workspace_state.index.symbol_count() >= 2);
    let generation = editor.workspace_state.index.generation();
    assert!(generation > 0);

    let c = root.join("c.ts");
    fs::write(&c, "function gamma() {}\n").unwrap();
    editor.search_workspace_symbols_async("gamma".to_owned());
    assert!(editor.workspace_state.symbol_job.is_some());
    poll_jobs_until(&mut editor, &ctx, |editor| {
        editor.workspace_state.symbol_job.is_none() && !editor.workspace_state.symbol_results.is_empty()
    });
    assert_eq!(editor.workspace_state.index.files().len(), 3);
    assert!(editor.workspace_state.index.generation() > generation);
    assert!(editor.workspace_state.symbol_results.iter().any(|symbol| symbol.name == "gamma"));
    assert_eq!(editor.workspace_state.symbol_results[0].path, canonical(&c));

    let generation = editor.workspace_state.index.generation();
    std::thread::sleep(Duration::from_millis(25));
    fs::write(&a, "fn alpha() {}\nfn delta() {}\n").unwrap();
    editor.search_workspace_symbols_async("delta".to_owned());
    poll_jobs_until(&mut editor, &ctx, |editor| {
        editor.workspace_state.symbol_job.is_none() && !editor.workspace_state.symbol_results.is_empty()
    });
    assert!(editor.workspace_state.symbol_results.iter().any(|symbol| symbol.name == "delta"));
    assert!(editor.workspace_state.index.generation() > generation);
    assert!(editor
        .workspace_state
        .index
        .symbols_for(&canonical(&a))
        .iter()
        .any(|symbol| symbol.name == "delta"));

    editor.add_workspace_folder_path(root_b.clone());
    assert!(editor.workspace_state.index.files().is_empty());
    assert_eq!(editor.workspace_state.index.generation(), 0);
    assert!(editor.workspace_state.symbol_results.is_empty());
    assert!(editor.workspace_state.index_job.is_none());
    assert!(editor.workspace_state.symbol_job.is_none());

    editor.rebuild_index_async();
    poll_jobs_until(&mut editor, &ctx, |editor| editor.workspace_state.index_job.is_none());
    assert_eq!(editor.workspace_state.index.roots().len(), 2);
    editor.remove_workspace_folder(&root_b);
    assert!(editor.workspace_state.index.files().is_empty());
    assert_eq!(editor.workspace_state.index.generation(), 0);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn workspace_index_cache_controls_health_ui_and_per_root_settings_trust() {
    let base = temp_dir("index-cache-ui");
    let root_a = base.join("root-a");
    let root_b = base.join("root-b");
    fs::create_dir_all(root_a.join(".nova")).unwrap();
    fs::create_dir_all(root_b.join(".nova")).unwrap();
    fs::write(
        root_a.join(".nova").join("settings.json"),
        r#"{"font_size":19.0,"word_wrap":true,"search_exclude":"skip-a"}"#,
    )
    .unwrap();
    fs::write(
        root_b.join(".nova").join("settings.json"),
        r#"{"font_size":21.0,"word_wrap":false,"search_exclude":"skip-b"}"#,
    )
    .unwrap();
    let a_file = root_a.join("a.rs");
    let b_file = root_b.join("b.rs");
    fs::write(&a_file, "pub fn alpha() { helper(); } // TODO: index me\n").unwrap();
    fs::write(&b_file, "fn beta() { alpha(); }\n").unwrap();
    let config_dir = base.join("config");
    let mut editor = editor_with_config_dir(&config_dir);
    editor.open_workspace_path(root_a.clone());
    editor.add_workspace_folder_path(root_b.clone());
    assert_eq!(editor.workspace_state.root_workspace_settings.len(), 2);

    editor.open_path(a_file.clone());
    assert!((editor.config.font_size - 19.0).abs() < 0.01);
    assert!(editor.config.word_wrap);
    editor.open_path(b_file.clone());
    assert!((editor.config.font_size - 21.0).abs() < 0.01);
    assert!(!editor.config.word_wrap);
    editor.open_path(a_file.clone());
    assert!((editor.config.font_size - 19.0).abs() < 0.01);

    assert!(!editor.workspace_trusted());
    editor.set_root_trusted(&root_a, true);
    assert!(editor.root_trusted(&root_a));
    assert!(!editor.root_trusted(&root_b));
    assert!(!editor.workspace_trusted());
    editor.set_root_trusted(&root_b, true);
    assert!(editor.workspace_trusted());
    editor.set_root_trusted(&root_a, false);
    assert!(!editor.workspace_trusted());
    editor.approve_workspace_trust();
    assert!(editor.workspace_trusted());
    assert!(editor.root_trusted(&root_a));

    let ctx = egui::Context::default();
    editor.refresh_index_async();
    poll_jobs_until(&mut editor, &ctx, |editor| editor.workspace_state.index_job.is_none());
    assert_eq!(editor.workspace_state.index.files().len(), 2);
    assert_eq!(editor.workspace_state.index.references_for("alpha", 10).len(), 1);
    assert_eq!(editor.workspace_state.index.diagnostics(10).len(), 1);
    let cache_path = editor
        .workspace_state
        .index
        .cache_status()
        .cache_path
        .clone()
        .expect("cache path");
    assert!(cache_path.starts_with(config_dir.join("index-cache")));
    assert!(cache_path.is_file());
    assert!(editor.workspace_state.index.cache_status().saved_to_cache);

    editor.workspace_state.index_reference_query = "alpha".to_owned();
    editor.open_index_status();
    run_frame(&ctx, vec![], |ui| {
        let ctx = ui.ctx().clone();
        editor.show_index_status(&ctx);
    });
    assert!(editor.workspace_state.index_status_open);
    run_frame(
        &ctx,
        vec![key_event(Key::Escape, egui::Modifiers::NONE)],
        |ui| {
            let ctx = ui.ctx().clone();
            editor.show_index_status(&ctx);
        },
    );
    assert!(!editor.workspace_state.index_status_open);

    let mut restored = editor_with_config_dir(&config_dir);
    restored.open_workspace_path(root_a.clone());
    restored.add_workspace_folder_path(root_b.clone());
    let ctx = egui::Context::default();
    restored.refresh_index_async();
    poll_jobs_until(&mut restored, &ctx, |editor| editor.workspace_state.index_job.is_none());
    assert!(restored.workspace_state.index.cache_status().loaded_from_cache);
    assert_eq!(restored.workspace_state.index.cache_status().cache_hits, 2);
    assert_eq!(restored.workspace_state.index.cache_status().scanned_files, 0);

    let generation = restored.workspace_state.index.generation();
    fs::write(&a_file, "pub fn alpha() { helper(); gamma(); }\n").unwrap();
    restored.refresh_index_async();
    poll_jobs_until(&mut restored, &ctx, |editor| editor.workspace_state.index_job.is_none());
    assert!(restored.workspace_state.index.generation() > generation);
    assert_eq!(restored.workspace_state.index.cache_status().scanned_files, 1);
    assert_eq!(restored.workspace_state.index.cache_status().cache_hits, 1);
    assert!(restored.workspace_state.index.diagnostics(10).is_empty());

    restored.clear_index_cache();
    assert!(!cache_path.exists());
    assert!(restored.workspace_state.index.files().is_empty());
    assert!(restored.status.contains("Cleared workspace index cache"));

    restored.workspace_state.index_job = Some(super::pickers::SearchJob::pending_for_test());
    restored.cancel_index_refresh();
    assert!(restored.workspace_state.index_job.is_none());
    assert!(restored.status.contains("cancelled"));
    let _ = fs::remove_dir_all(base);
}

#[test]
fn workspace_health_dialogs_and_project_templates() {
    let base = temp_dir("health-templates");
    let root = base.join("root");
    let git_dir = root.join(".git");
    fs::create_dir_all(&git_dir).unwrap();
    let mut editor = editor_with_config_dir(&base.join("config"));
    editor.run_workspace_health_check();
    assert!(editor.workspace_state.health_open);
    assert_eq!(editor.workspace_state.health_issues.len(), 1);
    assert_eq!(editor.workspace_state.health_issues[0].severity, "error");
    assert!(editor.status.contains("1 finding"));

    editor.open_workspace_path(root.clone());
    editor.run_workspace_health_check();
    assert!(editor.workspace_state.health_open);
    assert!(editor.workspace_state.health_issues.len() >= 3);
    assert!(
        editor
            .workspace_state
            .health_issues
            .iter()
            .any(|issue| issue.severity == "ok" && issue.message.contains("healthy"))
    );
    assert!(
        editor
            .workspace_state
            .health_issues
            .iter()
            .any(|issue| issue.message.contains(".git is excluded"))
    );
    assert!(
        editor
            .workspace_state
            .health_issues
            .iter()
            .any(|issue| issue.message.contains("No project marker"))
    );
    let ctx = egui::Context::default();
    run_frame(
        &ctx,
        vec![key_event(Key::Escape, egui::Modifiers::NONE)],
        |ui| {
            let ctx = ui.ctx().clone();
            editor.show_workspace_health(&ctx);
        },
    );
    assert!(!editor.workspace_state.health_open);

    let missing = base.join("missing");
    let missing_issues = workspace::workspace_health(&[missing]);
    assert_eq!(missing_issues.len(), 1);
    assert_eq!(missing_issues[0].severity, "error");
    assert!(missing_issues[0].message.contains("Workspace folder is missing"));

    editor.open_templates_dialog();
    assert!(editor.workspace_state.templates_open);
    run_frame(
        &ctx,
        vec![key_event(Key::Escape, egui::Modifiers::NONE)],
        |ui| {
            let ctx = ui.ctx().clone();
            editor.show_templates_dialog(&ctx);
        },
    );
    assert!(!editor.workspace_state.templates_open);

    for (index, template) in workspace::WorkspaceTemplate::ALL.into_iter().enumerate() {
        let dir = base.join(format!("template-{index}"));
        workspace::create_template(&dir, template, "My App").unwrap();
        assert!(dir.join(".nova").join("settings.json").is_file());
        match template {
            workspace::WorkspaceTemplate::Empty => {
                assert!(dir.join("README.md").is_file());
            }
            workspace::WorkspaceTemplate::RustBinary => {
                assert!(dir.join("Cargo.toml").is_file());
                assert!(dir.join("src").join("main.rs").is_file());
                assert!(dir.join(".gitignore").is_file());
                let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
                assert!(manifest.contains("name = \"my-app\""));
            }
            workspace::WorkspaceTemplate::PythonPackage => {
                assert!(dir.join("pyproject.toml").is_file());
                assert!(dir.join("my_app").join("__init__.py").is_file());
                assert!(dir.join("my_app").join("__main__.py").is_file());
            }
            workspace::WorkspaceTemplate::NodePackage => {
                assert!(dir.join("package.json").is_file());
                assert!(dir.join("src").join("index.js").is_file());
            }
            workspace::WorkspaceTemplate::WebApp => {
                assert!(dir.join("index.html").is_file());
                assert!(dir.join("style.css").is_file());
                assert!(dir.join("app.js").is_file());
                assert!(fs::read_to_string(dir.join("index.html")).unwrap().contains("My App"));
            }
        }
    }

    let occupied = base.join("occupied");
    fs::create_dir_all(&occupied).unwrap();
    fs::write(occupied.join("existing.txt"), "keep").unwrap();
    let error = workspace::create_template(
        &occupied,
        workspace::WorkspaceTemplate::Empty,
        "Busy",
    )
    .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert!(occupied.join("existing.txt").is_file());
    let _ = fs::remove_dir_all(base);
}

#[test]
fn full_session_persistence_roundtrips_workspace_tabs_bookmarks_and_split() {
    let base = temp_dir("session-full");
    let config_dir = base.join("config");
    let root_a = base.join("root_a");
    let root_b = base.join("root_b");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    let a = root_a.join("a.txt");
    let b = root_a.join("b.txt");
    let c = root_a.join("c.txt");
    fs::write(&a, "zero\none\ntwo\n").unwrap();
    fs::write(&b, "first\nlast\n").unwrap();
    fs::write(&c, "zero\none\ntwo\n").unwrap();

    let mut editor = editor_with_config_dir(&config_dir);
    editor.open_workspace_path(root_a.clone());
    editor.approve_workspace_trust();
    editor.add_workspace_folder_path(root_b.clone());
    editor.approve_workspace_trust();
    editor.toggle_workspace_pin(&root_b);
    editor.workspace_state.workspace_name = "Pinned Session".to_owned();
    editor.workspace_settings.font_size = Some(16.0);
    let workspace_file = base.join("session.nova-workspace");
    assert!(editor.save_workspace_file(workspace_file.clone()));
    editor.open_path(a.clone());
    editor.open_path(b.clone());
    editor.open_path(c.clone());

    let a_idx = tab_index_for(&editor, &canonical(&a));
    let b_idx = tab_index_for(&editor, &canonical(&b));
    let c_idx = tab_index_for(&editor, &canonical(&c));
    let a_id = tab_id_for(&editor, &canonical(&a));
    let c_id = tab_id_for(&editor, &canonical(&c));
    editor.switch_active_tab(b_idx);
    editor.toggle_pin_active_tab();
    editor.set_active_tab_group(2);
    editor.switch_active_tab(a_idx);
    assert!(editor.tabs.set_preview(a_idx, true));
    assert!(editor.tabs.active().preview);
    editor.switch_active_tab(c_idx);
    editor.row = 1;
    editor.col = 1;
    editor.tabs.active_mut().scroll_row = 1;
    editor.tabs.active_mut().scroll_col = 1;
    editor.tabs.active_mut().group = 1;
    editor.toggle_bookmark();
    editor.workspace_state.search_editor.queries = vec!["needle".to_owned(), "other".to_owned()];
    editor.split = Some(split::SplitState {
        left: a_id.clone(),
        right: c_id.clone(),
        active_left: false,
        vertical: false,
        minimized_left: false,
        minimized_right: true,
        maximized_left: false,
        maximized_right: false,
    });

    editor.persist_session().unwrap();
    let raw = fs::read_to_string(config_dir.join("session.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let canonical_workspace_file = canonical(&workspace_file);
    let canonical_a = canonical(&a);
    let canonical_b = canonical(&b);
    let canonical_c = canonical(&c);
    let canonical_root_a = canonical(&root_a);
    let canonical_root_b = canonical(&root_b);
    assert_eq!(
        saved["workspace_file"].as_str(),
        Some(canonical_workspace_file.to_string_lossy().as_ref())
    );
    assert_eq!(saved["workspaces"].as_array().unwrap().len(), 2);
    assert_eq!(saved["workspace_tabs"].as_array().unwrap().len(), 2);
    assert_eq!(saved["active_workspace_tab"].as_u64(), Some(1));
    assert!(saved["trusted_workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .any(|value| value.as_str().map(PathBuf::from).as_deref() == Some(canonical_root_a.as_path())));
    assert!(saved["pinned_workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .any(|value| value.as_str().map(PathBuf::from).as_deref() == Some(canonical_root_b.as_path())));
    assert_eq!(
        saved["search_queries"],
        serde_json::json!(["needle", "other"])
    );
    let bookmarks = saved["bookmarks"].as_array().unwrap();
    assert_eq!(bookmarks.len(), 1);
    assert_eq!(bookmarks[0]["path"].as_str(), Some(canonical_c.to_string_lossy().as_ref()));
    assert_eq!(bookmarks[0]["row"].as_u64(), Some(1));
    assert_eq!(bookmarks[0]["col"].as_u64(), Some(1));
    let split_json = &saved["split"];
    assert_eq!(split_json["active_left"].as_bool(), Some(false));
    assert_eq!(split_json["vertical"].as_bool(), Some(false));
    assert_eq!(split_json["minimized_left"].as_bool(), Some(false));
    assert_eq!(split_json["minimized_right"].as_bool(), Some(true));
    assert_eq!(split_json["maximized_left"].as_bool(), Some(false));
    assert_eq!(split_json["maximized_right"].as_bool(), Some(false));
    let documents = saved["documents"].as_array().unwrap();
    let saved_a = documents
        .iter()
        .find(|doc| doc["path"].as_str() == Some(canonical_a.to_string_lossy().as_ref()))
        .unwrap();
    assert_eq!(saved_a["preview"].as_bool(), Some(true));
    assert_eq!(saved_a["pinned"].as_bool(), Some(false));
    let saved_b = documents
        .iter()
        .find(|doc| doc["path"].as_str() == Some(canonical_b.to_string_lossy().as_ref()))
        .unwrap();
    assert_eq!(saved_b["pinned"].as_bool(), Some(true));
    assert_eq!(saved_b["preview"].as_bool(), Some(false));
    assert_eq!(saved_b["group"].as_u64(), Some(2));
    let saved_c = documents
        .iter()
        .find(|doc| doc["path"].as_str() == Some(canonical_c.to_string_lossy().as_ref()))
        .unwrap();
    assert_eq!(saved_c["row"].as_u64(), Some(1));
    assert_eq!(saved_c["col"].as_u64(), Some(1));
    assert_eq!(saved_c["scroll_row"].as_u64(), Some(1));
    assert_eq!(saved_c["group"].as_u64(), Some(1));

    let mut restored = editor_with_config_dir(&config_dir);
    restored.restore_session();
    assert_eq!(
        restored.workspace.roots(),
        &[canonical_root_a.clone(), canonical_root_b.clone()]
    );
    assert!(restored.workspace_trusted());
    assert_eq!(restored.workspace_state.workspace_file.as_deref(), Some(canonical_workspace_file.as_path()));
    assert_eq!(restored.workspace_state.workspace_name, "Pinned Session");
    assert_eq!(restored.config.font_size, 16.0);
    assert_eq!(restored.workspace_state.workspace_tabs.len(), 2);
    assert_eq!(restored.workspace_state.active_workspace_tab, 1);
    assert_eq!(restored.workspace_state.search_editor.queries, ["needle", "other"]);
    assert!(restored.workspace_state.bookmarks.iter().any(|bookmark| {
        bookmark.path.as_deref() == Some(canonical_c.as_path())
            && bookmark.row == 1
            && bookmark.col == 1
    }));
    assert!(restored.tabs.iter().any(|(_, document)| {
        document.file.as_deref() == Some(canonical_b.as_path())
            && document.pinned
            && !document.preview
            && document.group == 2
    }));
    assert!(restored.tabs.iter().any(|(_, document)| {
        document.file.as_deref() == Some(canonical_a.as_path())
            && document.preview
            && !document.pinned
    }));
    let restored_c = restored
        .tabs
        .iter()
        .find(|(_, document)| document.file.as_deref() == Some(canonical_c.as_path()))
        .map(|(_, document)| document)
        .unwrap();
    assert_eq!((restored_c.row, restored_c.col), (1, 1));
    assert_eq!((restored_c.scroll_row, restored_c.scroll_col), (1, 1));
    assert_eq!(restored_c.group, 1);
    let restored_a_id = tab_id_for(&restored, &canonical_a);
    let restored_c_id = tab_id_for(&restored, &canonical_c);
    let restored_split = restored.split.as_ref().unwrap();
    assert_eq!(restored_split.left, restored_a_id);
    assert_eq!(restored_split.right, restored_c_id);
    assert!(!restored_split.active_left);
    assert!(!restored_split.vertical);
    assert!(!restored_split.minimized_left);
    assert!(restored_split.minimized_right);
    assert!(!restored_split.maximized_left);
    assert!(!restored_split.maximized_right);
    assert_eq!(restored.file.as_deref(), Some(canonical_c.as_path()));
    let _ = fs::remove_dir_all(base);
}
