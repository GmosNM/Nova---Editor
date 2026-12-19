use super::*;

fn wait_for_syntax_cache(editor: &mut EditorApp) {
    for _ in 0..1000 {
        editor.refresh_syntax_cache(None);
        if !editor.syntax_dirty {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("syntax cache refresh did not complete");
}

#[test]
fn large_documents_skip_syntax_refresh() {
    let text = "fn example() { let value = 12345; }\n".repeat(50_001);
    let mut editor = EditorApp::new(Some(PathBuf::from("large.rs")), text.into(), String::new());
    editor.syntax_dirty = true;
    editor.syntax_refresh_ready = None;

    editor.refresh_syntax_cache(None);

    assert!(editor.function_folds.is_empty());
    assert!(editor.syntax_spans.iter().all(Vec::is_empty));
    assert!(!editor.syntax_dirty);
    assert!(editor.large_document_mode);
    assert_eq!(editor.syntax_stats.skipped_large_documents, 1);
}

#[test]
fn large_document_byte_threshold_skips_syntax_below_line_limit() {
    let line = "a".repeat(600_000);
    let text = vec![line.as_str(); 8].join("\n");
    let mut editor = EditorApp::new(Some(PathBuf::from("wide.txt")), text, String::new());
    editor.syntax_dirty = true;
    editor.syntax_refresh_ready = None;

    editor.refresh_syntax_cache(None);

    assert!(editor.lines.len() < 50_000);
    assert!(editor.large_document_mode);
    assert_eq!(editor.syntax_stats.skipped_large_documents, 1);
    assert!(editor.function_folds.is_empty());
    assert!(!editor.syntax_dirty);
}

#[test]
fn configurable_indent_applies_to_tab_newlines_and_selections() {
    let mut editor = EditorApp::new(None, "{".into(), String::new());
    editor.config.indent_size = 2;
    editor.mode = Mode::Insert;
    editor.col = 1;
    editor.insert_text("\n");
    assert_eq!(editor.lines, ["{", "  "]);
    editor.handle_key(Key::Tab, egui::Modifiers::NONE, &egui::Context::default());
    assert_eq!(editor.lines[1], "    ");
    editor.change_selected_indent(true);
    assert_eq!(editor.lines[1], "  ");
}

#[test]
fn backspace_removes_one_indent_unit_like_vscode() {
    let mut editor = EditorApp::new(None, "        value".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 8;
    editor.config.indent_size = 4;

    editor.backspace();

    assert_eq!(editor.lines, ["    value"]);
    assert_eq!(editor.col, 4);

    editor.lines = vec!["\tvalue".to_owned()];
    editor.col = 1;
    editor.backspace();
    assert_eq!(editor.lines, ["value"]);
    assert_eq!(editor.col, 0);
}

#[test]
fn shift_tab_dedents_the_current_line() {
    let mut editor = EditorApp::new(None, "    value".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 9;
    editor.config.indent_size = 4;

    editor.handle_key(
        Key::Tab,
        egui::Modifiers {
            shift: true,
            ..Default::default()
        },
        &egui::Context::default(),
    );

    assert_eq!(editor.lines, ["value"]);
    assert_eq!(editor.col, 5);
}

#[test]
fn editor_selection_copy_cut_paste_and_select_all_work() {
    let mut editor = EditorApp::new(None, "one\ntwo\nthree".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.selection_anchor = Some(CursorPosition { row: 0, col: 1 });
    editor.row = 1;
    editor.col = 2;
    assert_eq!(editor.selected_text().as_deref(), Some("ne\ntw"));
    assert_eq!(editor.cut_selection().as_deref(), Some("ne\ntw"));
    assert_eq!(editor.lines, ["oo", "three"]);
    assert_eq!((editor.row, editor.col), (0, 1));
    editor.paste_text("ne\ntw");
    assert_eq!(editor.lines, ["one", "two", "three"]);
    editor.select_all();
    assert_eq!(editor.selected_text().as_deref(), Some("one\ntwo\nthree"));

    let mut visual = EditorApp::new(None, "alpha\nbeta\ngamma".to_owned(), String::new());
    visual.mode = Mode::VisualLine;
    visual.selection_anchor = Some(CursorPosition { row: 0, col: 0 });
    visual.row = 1;
    assert_eq!(visual.selected_text().as_deref(), Some("alpha\nbeta"));
    assert_eq!(visual.cut_selection().as_deref(), Some("alpha\nbeta"));
    assert_eq!(visual.lines, ["gamma"]);
    assert_eq!(visual.mode, Mode::Normal);
}

#[test]
fn non_vim_mode_types_immediately_and_escape_does_not_leave_insert_mode() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.config.vim_mode = false;
    let ctx = egui::Context::default();
    editor.handle_input_events(&[Event::Text("hello".into())], true, &ctx);
    editor.handle_key(Key::Escape, egui::Modifiers::NONE, &ctx);
    editor.handle_input_events(&[Event::Text("!".into())], true, &ctx);
    assert_eq!(editor.lines, ["hello!"]);
    assert_eq!(editor.mode, Mode::Insert);
}

#[test]
fn insert_mode_pairs_delimiters_and_indents_after_open_brace() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.mode = Mode::Insert;
    editor.insert_text("(");
    assert_eq!(editor.lines, ["()"]);
    assert_eq!(editor.col, 1);

    editor.lines = vec!["{}".to_owned()];
    editor.row = 0;
    editor.col = 1;
    editor.insert_newline();
    assert_eq!(editor.lines, ["{", "    ", "}"]);
    assert_eq!(editor.col, 4);
}

#[test]
fn selection_indent_and_comment_toggle_are_undoable() {
    let mut editor = EditorApp::new(
        Some(PathBuf::from("src/main.rs")),
        "first\nsecond".to_owned(),
        String::new(),
    );
    editor.mode = Mode::VisualLine;
    editor.row = 1;
    editor.selection_anchor = Some(CursorPosition { row: 0, col: 0 });
    editor.change_selected_indent(false);
    assert_eq!(editor.lines, ["    first", "    second"]);

    editor.toggle_comment();
    assert_eq!(editor.lines, ["    // first", "    // second"]);
    editor.undo();
    assert_eq!(editor.lines, ["    first", "    second"]);
    editor.change_selected_indent(true);
    assert_eq!(editor.lines, ["first", "second"]);
}

#[test]
fn fuzzy_file_picker_matches_subsequences_and_prefers_contiguous_names() {
    assert!(
        fuzzy_match_score("mnr", "src/main.rs").unwrap()
            > fuzzy_match_score("mnr", "src/many_nested_routes.rs").unwrap()
    );
    assert_eq!(fuzzy_match_score("xyz", "src/main.rs"), None);
    assert_eq!(fuzzy_match_score("", "src/main.rs"), Some(0));
}

#[test]
fn twenty_tabs_fit_flexible_topbar_width() {
    let tabs_width = 1040.0;
    let count = 20;
    let gap = if count > 12 { 3.0 } else { 8.0 };
    let available = tabs_width - gap * (count - 1) as f32;
    let tab_width = (available / count as f32).clamp(12.0, 260.0);
    assert_eq!(tab_width, 49.15);
}

#[test]
fn wrapped_lines_keep_cursor_and_mouse_positions_on_the_logical_line() {
    let mut editor = EditorApp::new(None, "abcdefghij\nnext".to_owned(), String::new());
    editor.word_wrap = true;
    let width = editor.editor_gutter_width() + 24.0 + CHAR_WIDTH * 4.0 + 0.1;
    let wrapped = editor.wrapped_lines(width);
    assert_eq!(
        wrapped
            .iter()
            .map(|line| (line.row, line.start_col, line.end_col))
            .collect::<Vec<_>>(),
        [(0, 0, 4), (0, 4, 8), (0, 8, 10), (1, 0, 4)]
    );

    editor.col = 5;
    assert_eq!(editor.visual_row_for_cursor(&wrapped), 1);
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 120.0));
    let cursor = editor.cursor_from_pointer(
        Pos2::new(
            editor.editor_code_left_offset() + CHAR_WIDTH + 1.0,
            12.0 + LINE_HEIGHT + 5.0,
        ),
        rect,
    );
    assert_eq!(cursor, CursorPosition { row: 0, col: 5 });
}

#[test]
fn wrapped_layout_is_reused_and_invalidated_for_edits_tabs_and_size() {
    let mut editor = EditorApp::new(None, "abcdefghij".to_owned(), String::new());
    editor.word_wrap = true;
    let narrow = editor.editor_gutter_width() + 24.0 + CHAR_WIDTH * 4.0 + 0.1;
    let first = editor.wrapped_lines(narrow);
    assert!(first.ptr_eq(&editor.wrapped_lines(narrow)));
    assert_eq!(first.len(), 3);

    editor.mode = Mode::Insert;
    editor.col = 0;
    editor.insert_text("x");
    let edited = editor.wrapped_lines(narrow);
    assert!(!first.ptr_eq(&edited));
    assert_eq!(edited.last().unwrap().end_col, 11);

    let wide = editor.wrapped_lines(narrow + CHAR_WIDTH * 10.0);
    assert_eq!(wide.len(), 1);
    editor.new_tab();
    assert_eq!(editor.wrapped_lines(narrow).len(), 1);
    assert!(editor.switch_active_tab(0));
    assert_eq!(editor.wrapped_lines(narrow).len(), 3);
    editor.word_wrap = false;
    assert_eq!(editor.wrapped_lines(narrow).len(), 1);
}

#[test]
fn wrapping_preserves_unicode_grapheme_boundaries_at_narrow_widths() {
    for text in ["a中b👩‍💻e\u{301}x", "\u{301}中\tx", "中中a", ""] {
        for columns in 1..=5 {
            let mut editor = EditorApp::new(None, text.to_owned(), String::new());
            editor.word_wrap = true;
            let width = editor.editor_gutter_width() + 24.0 + CHAR_WIDTH * columns as f32 + 0.1;
            let mut expected = Vec::new();
            let len = text.chars().count();
            if len == 0 {
                expected.push((0, 0));
            } else {
                let mut start = 0;
                while start < len {
                    let mut end =
                        char_index_at_visual_col(text, visual_column(text, start) + columns);
                    if end <= start {
                        end = next_grapheme_col(text, start);
                    }
                    expected.push((start, end));
                    start = end;
                }
            }
            assert_eq!(
                editor
                    .wrapped_lines(width)
                    .iter()
                    .map(|line| (line.start_col, line.end_col))
                    .collect::<Vec<_>>(),
                expected,
                "text {text:?}, columns {columns}"
            );
        }
    }
}

#[test]
fn function_folds_preserve_text_reveal_selection_and_reset_after_edit() {
    let text = "fn outer() {\n  fn inner() {\n    work();\n  }\n}\nnext();";
    let mut editor = EditorApp::new(Some(PathBuf::from("main.rs")), text.into(), String::new());
    wait_for_syntax_cache(&mut editor);
    assert_eq!(
        editor.function_folds,
        [
            FunctionFold { start: 0, end: 4 },
            FunctionFold { start: 1, end: 3 }
        ]
    );
    assert!(editor.toggle_function_fold(0));
    assert_eq!(
        editor
            .wrapped_lines(500.0)
            .iter()
            .map(|line| line.row)
            .collect::<Vec<_>>(),
        [0, 5]
    );
    assert_eq!(editor.to_text(), text);
    assert!(!editor.modified);

    editor.row = 5;
    editor.selection_anchor = Some(CursorPosition { row: 0, col: 0 });
    editor.reveal_folded_cursor();
    assert!(editor.folded_functions.is_empty());
    assert_eq!(editor.wrapped_lines(500.0).len(), 6);

    editor.selection_anchor = None;
    assert!(editor.toggle_function_fold(1));
    editor.new_tab();
    wait_for_syntax_cache(&mut editor);
    assert!(editor.folded_functions.is_empty());
    editor.tabs.switch(0);
    editor.reset_search_for_active_document();
    wait_for_syntax_cache(&mut editor);
    assert!(editor.folded_functions.contains(&1));
    editor.row = 1;
    editor.mode = Mode::Insert;
    editor.insert_text("x");
    assert!(editor.folded_functions.is_empty());
    assert!(editor.modified);
}

#[test]
fn navigation_reveals_fold_before_following_edit_in_same_input_batch() {
    let text = "fn main() {\n  first();\n  second();\n}\n";
    let mut editor = EditorApp::new(Some(PathBuf::from("main.rs")), text.into(), String::new());
    wait_for_syntax_cache(&mut editor);
    assert!(editor.toggle_function_fold(0));
    editor.handle_text("jdd");
    assert!(editor.folded_functions.is_empty());
    assert_eq!(editor.lines, ["fn main() {", "  second();", "}", ""]);
}

#[test]
fn gutter_click_toggles_a_function_fold() {
    let text = "fn main() {\n  work();\n}\nnext();";
    let mut editor = EditorApp::new(Some(PathBuf::from("main.rs")), text.into(), String::new());
    editor.config.breadcrumbs = false;
    let ctx = egui::Context::default();
    let origin = std::cell::Cell::new(Pos2::ZERO);
    let frame = |editor: &mut EditorApp, events: Vec<egui::Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                origin.set(ui.next_widget_position());
                editor.show_editor(ui, &ctx);
            },
        );
        output.textures_delta.clear();
    };
    frame(&mut editor, Vec::new());
    wait_for_syntax_cache(&mut editor);
    frame(&mut editor, Vec::new());
    let pos = origin.get() + Vec2::new(9.0, 12.0 + LINE_HEIGHT / 2.0);
    for pressed in [true, false] {
        frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(editor.folded_functions.contains(&0));
    assert_eq!(editor.to_text(), text);
    for pressed in [true, false] {
        frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(editor.folded_functions.is_empty());
}

#[test]
fn windows_fallback_fonts_include_editor_symbols() {
    let ctx = egui::Context::default();
    configure_windows_fonts(&ctx, "", true).expect("load Windows fallback fonts");
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        for font in [FontId::proportional(14.0), FontId::monospace(14.0)] {
            for character in "▾▸↻−×•…ع😀⚡".chars() {
                assert!(
                    ui.fonts_mut(|fonts| fonts.has_glyph(&font, character)),
                    "missing {character:?} in {font:?}"
                );
                let galley = ui.painter().layout_no_wrap(
                    character.to_string(),
                    font.clone(),
                    Color32::WHITE,
                );
                assert!(
                    galley.rows[0]
                        .row
                        .glyphs
                        .iter()
                        .any(|glyph| !glyph.uv_rect.is_nothing()),
                    "invisible {character:?} in {font:?}"
                );
            }
        }
    });
    output.textures_delta.clear();
}

#[test]
fn bracket_matching_handles_nested_and_multiline_pairs() {
    let lines = vec![
        "fn main() {".to_owned(),
        "  let value = (1 + [2]);".to_owned(),
        "}".to_owned(),
    ];
    assert_eq!(
        matching_bracket_pair(&lines, CursorPosition { row: 0, col: 10 }),
        Some((
            CursorPosition { row: 0, col: 10 },
            CursorPosition { row: 2, col: 0 }
        ))
    );
    assert_eq!(
        matching_bracket_pair(&lines, CursorPosition { row: 1, col: 19 }),
        Some((
            CursorPosition { row: 1, col: 19 },
            CursorPosition { row: 1, col: 21 }
        ))
    );
    assert_eq!(
        matching_bracket_pair(&lines, CursorPosition { row: 2, col: 0 }),
        Some((
            CursorPosition { row: 0, col: 10 },
            CursorPosition { row: 2, col: 0 }
        ))
    );
    assert_eq!(
        matching_bracket_pair(
            &["中{[".into(), "x".into()],
            CursorPosition { row: 0, col: 1 }
        ),
        None
    );
}

#[test]
fn configured_open_shortcuts_match_without_modifier_collisions() {
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        shift: true,
        command: true,
        ..Default::default()
    };
    assert!(shortcut_matches(Key::O, ctrl, "Ctrl+O"));
    assert!(shortcut_matches(Key::O, ctrl_shift, "Ctrl+Shift+O"));
    assert!(!shortcut_matches(Key::O, ctrl, "Ctrl+Shift+O"));
}

#[test]
fn unicode_width_and_cursor_movement_use_grapheme_clusters() {
    let accented_and_cjk = "é中";
    assert_eq!(visual_column(accented_and_cjk, 1), 1);
    assert_eq!(visual_column(accented_and_cjk, 2), 3);
    assert_eq!(visual_column("éع", 2), 2);
    assert_eq!(visual_column("e\u{301}x", 2), 1);
    assert_eq!(visual_column("👩‍💻x", "👩‍💻".chars().count()), 2);

    let mut editor = EditorApp::new(None, "e\u{301}".to_owned(), String::new());
    editor.mode = Mode::Normal;
    editor.col = 2;
    editor.clamp_cursor();
    assert_eq!(editor.col, 0);

    let emoji = "👩‍💻";
    let mut editor = EditorApp::new(None, emoji.to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.move_arrow_horizontal(1);
    assert_eq!(editor.col, emoji.chars().count());
    editor.backspace();
    assert_eq!(editor.lines, [""]);

    let mut editor = EditorApp::new(None, "e\u{301}".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 2;
    editor.backspace();
    assert_eq!(editor.lines, [""]);
}

#[test]
fn insert_mode_typing_is_one_undo_group() {
    let mut editor = EditorApp::new(None, "a".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 1;
    editor.insert_text("b");
    editor.insert_text("c");

    editor.undo();

    assert_eq!(editor.lines, ["a"]);
    assert!(editor.undo.is_empty());
}

#[test]
fn atomic_save_replaces_existing_file_with_complete_content() {
    let directory = std::env::temp_dir().join(format!(
        "tt-atomic-save-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("document.txt");
    fs::write(&path, "old content").unwrap();

    atomic_replace_file(&path, b"new content").unwrap();

    assert_eq!(fs::read_to_string(&path).unwrap(), "new content");
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn autosave_conflict_preserves_external_file_and_recovers_draft() {
    let directory = std::env::temp_dir().join(format!(
        "tt-conflict-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("document.txt");
    fs::write(&path, "original").unwrap();
    let path = fs::canonicalize(path).unwrap();
    let mut editor = EditorApp::new_with_config(
        Some(path.clone()),
        "original".to_owned(),
        String::new(),
        EditorConfig::default(),
        Some(directory.clone()),
    );
    editor.lines[0] = "my draft".to_owned();
    editor.modified = true;
    fs::write(&path, "external").unwrap();
    let error = editor.persist_session().unwrap_err();
    assert!(error.to_string().contains("changed on disk"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "external");
    assert!(editor.modified);
    let mut restored = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        EditorConfig::default(),
        Some(directory.clone()),
    );
    restored.restore_session();
    assert_eq!(restored.lines[0], "my draft");
    assert_eq!(restored.disk_content, None);
    assert!(restored.modified);
    assert!(restored.persist_session().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "external");
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn legacy_settings_and_session_restore_draft_without_overwriting_disk() {
    let directory = env::temp_dir().join(format!(
        "nova-upgrade-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("original.txt");
    let scratch = directory.join("legacy-draft.txt");
    fs::write(&path, "disk content").unwrap();
    fs::write(&scratch, "unsaved draft").unwrap();
    fs::write(
        directory.join("config.json"),
        r#"{"font_size":18,"keys":{"save":"Ctrl+S"}}"#,
    )
    .unwrap();
    let session = serde_json::json!({
        "workspace": null,
        "active_index": 0,
        "documents": [{
            "path": path,
            "scratch": scratch,
            "row": 0,
            "col": 0,
            "scroll_row": 0,
            "scroll_col": 0
        }]
    });
    fs::write(directory.join("session.json"), session.to_string()).unwrap();
    let config = load_editor_config(&directory).unwrap();
    assert_eq!(config.font_size, 18.0);
    assert_eq!(config.indent_size, 4);
    assert!(config.vim_mode);
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        config,
        Some(directory.clone()),
    );
    editor.restore_session();
    assert_eq!(editor.to_text(), "unsaved draft");
    assert!(editor.modified);
    assert_eq!(editor.disk_content, None);
    assert_eq!(fs::read_to_string(&path).unwrap(), "disk content");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn restored_tabs_clamp_stale_cursor_positions() {
    let directory = std::env::temp_dir().join(format!(
        "tt-restore-cursor-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let first = directory.join("first.txt");
    let second = directory.join("second.txt");
    fs::write(&first, "first").unwrap();
    fs::write(&second, "e\u{301}x").unwrap();
    let document = |path, row, col| SessionDocument {
        path: Some(path),
        scratch: None,
        row,
        col,
        scroll_row: 0,
        scroll_col: 0,
        pinned: false,
        preview: false,
        group: 0,
    };
    let session = SessionState {
        documents: vec![
            document(first.clone(), 0, 0),
            document(second.clone(), 99, 99),
        ],
        ..Default::default()
    };
    fs::write(
        directory.join("session.json"),
        serde_json::to_vec(&session).unwrap(),
    )
    .unwrap();
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        EditorConfig::default(),
        Some(directory.clone()),
    );
    editor.restore_session();
    editor.tabs.switch(1);
    assert_eq!(
        editor.lsp_cursor_position(),
        LspPosition {
            line: 0,
            character: 2
        }
    );
    fs::remove_file(first).unwrap();
    fs::remove_file(second).unwrap();
    fs::remove_file(directory.join("session.json")).unwrap();
    fs::remove_dir(directory).unwrap();
}

#[test]
fn replace_all_is_case_insensitive_and_undoable() {
    let mut editor = EditorApp::new(None, "Cat cat\nCAT".to_owned(), String::new());
    editor.open_search();
    editor.set_search_query("cat".to_owned());
    editor.replace_text = "dog".to_owned();
    editor.replace_matches(true);
    assert_eq!(editor.lines, ["dog dog", "dog"]);
    editor.undo();
    assert_eq!(editor.lines, ["Cat cat", "CAT"]);
}

#[test]
fn hover_popup_arrow_keys_scroll_within_content_bounds() {
    let max_offset = Vec2::new(120.0, 200.0);
    assert_eq!(
        scroll_offset_for_key(Vec2::ZERO, max_offset, Key::ArrowDown),
        Some(Vec2::new(0.0, LINE_HEIGHT * 3.0))
    );
    assert_eq!(
        scroll_offset_for_key(Vec2::new(0.0, 190.0), max_offset, Key::ArrowDown),
        Some(Vec2::new(0.0, 200.0))
    );
    assert_eq!(
        scroll_offset_for_key(Vec2::new(10.0, 20.0), max_offset, Key::ArrowUp),
        Some(Vec2::new(10.0, 0.0))
    );
    assert_eq!(scroll_offset_for_key(Vec2::ZERO, max_offset, Key::A), None);
    assert_eq!(
        scroll_offset_for_key(Vec2::ZERO, max_offset, Key::ArrowRight),
        Some(Vec2::new(LINE_HEIGHT * 3.0, 0.0))
    );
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

#[test]
fn ctrl_f_opens_search_without_changing_the_buffer() {
    let mut editor = EditorApp::new(None, "find me".to_owned(), String::new());

    editor.handle_key(
        Key::F,
        egui::Modifiers {
            ctrl: true,
            ..Default::default()
        },
        &egui::Context::default(),
    );

    assert!(editor.search.open);
    assert!(editor.search.focus_pending);
    assert_eq!(editor.lines, ["find me"]);
}

#[test]
fn insert_and_split_unicode_text() {
    let mut editor = EditorApp::new(None, "héllo".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 2;
    editor.insert_text("世界\n");
    assert_eq!(editor.lines, ["hé世界", "llo"]);
    assert_eq!((editor.row, editor.col), (1, 0));
}

#[test]
fn paste_preserves_markdown_indentation_for_preview() {
    let source = "# Lists\n\n- first\n  - nested\n\n## Code Blocks\n\n### Indented Code Block\n\n    fn main() {\n        println!(\"Indented 4 spaces\");\n    }\n\n### Fenced Code Block (Rust)\n\n```rust\nfn main() {\n    run();\n}\n```\n\n### Fenced Code Block with Tildes\n\n~~~markdown\n```json\n{\"nested_fence\": true}\n```\n~~~\n\n## Tables\n";
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.mode = Mode::Insert;
    let context = egui::Context::default();
    let mut output = context.run_ui(
        egui::RawInput {
            events: vec![Event::Paste(source.to_owned())],
            ..Default::default()
        },
        |context| {
            let ctx = context.ctx().clone();
            editor.route_editor_keys_before_controls(&ctx);
            egui::CentralPanel::default().show(context, |ui| {
                editor.show_editor(ui, &ctx);
            });
        },
    );
    output.textures_delta.clear();

    assert_eq!(editor.to_text(), source);
    let text = editor.to_text();
    let palette = editor.palette;
    let mut output = context.run_ui(Default::default(), |context| {
        egui::CentralPanel::default().show(context, |ui| {
            markdown::render_preview(ui, &text, &mut editor.syntax_highlighter, &palette);
        });
    });
    let rendered: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    output.textures_delta.clear();
    assert!(
        rendered
            .iter()
            .any(|text| text == "Fenced Code Block (Rust)")
    );
    assert!(
        rendered
            .iter()
            .any(|text| text == "Fenced Code Block with Tildes")
    );
    assert!(rendered.iter().any(|text| text == "Tables"));
    assert!(rendered.iter().any(|text| text == "    run();"));
    assert!(!rendered.iter().any(|text| text == "## Tables"));
    editor.undo();
    assert_eq!(editor.to_text(), "");
}

#[test]
fn preview_recovers_indentation_added_by_old_paste_behavior() {
    let source = "## Code Blocks\n\n### Indented Code Block\n\n    fn main() {\n        println!(\"Indented 4 spaces\");\n    }\n\n### Fenced Code Block (Rust)\n\n```rust\nfn main() {\n    run();\n}\n```\n\n### Fenced Code Block with Tildes\n\n~~~markdown\n```json\n{\"nested\": true}\n```\n~~~\n\n## Tables\n";
    for indent_size in [2, 4] {
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.mode = Mode::Insert;
        editor.config.indent_size = indent_size;
        editor.insert_text(source);
        let damaged = editor.to_text();
        assert_ne!(damaged, source);

        let recovered = markdown::undo_paste_autoindent(&damaged, indent_size);
        assert_eq!(recovered, source);
        assert_eq!(editor.to_text(), damaged);

        let context = egui::Context::default();
        let palette = editor.palette;
        let mut output = context.run_ui(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                markdown::render_preview(ui, &recovered, &mut editor.syntax_highlighter, &palette);
            });
        });
        let code_boxes = output
            .shapes
            .iter()
            .filter(
                |shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.fill == palette.bg),
            )
            .count();
        let rendered: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        output.textures_delta.clear();
        assert!(code_boxes >= 3);
        assert!(
            rendered
                .iter()
                .any(|text| text == "Fenced Code Block (Rust)")
        );
        assert!(rendered.iter().any(|text| text == "Tables"));
    }
}

#[test]
fn paste_replaces_selection_without_pairing_or_autoindent() {
    let mut editor = EditorApp::new(None, "    one\n    two".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.selection_anchor = Some(CursorPosition { row: 0, col: 4 });
    editor.row = 1;
    editor.col = 7;
    editor.handle_input_events(
        &[Event::Paste("(\r\nx)".to_owned())],
        true,
        &egui::Context::default(),
    );
    assert_eq!(editor.to_text(), "    (\nx)");

    editor.undo();
    assert_eq!(editor.to_text(), "    one\n    two");

    editor.selection_anchor = None;
    editor.row = 0;
    editor.col = 4;
    editor.handle_input_events(
        &[Event::Paste("(".to_owned())],
        true,
        &egui::Context::default(),
    );
    assert_eq!(editor.to_text(), "    (one\n    two");
}

#[test]
fn vim_double_delete_leaves_an_editable_buffer() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.handle_normal_char('d');
    editor.handle_normal_char('d');
    assert_eq!(editor.lines, ["second"]);
    assert_eq!(editor.row, 0);

    editor.handle_normal_char('d');
    editor.handle_normal_char('d');
    assert_eq!(editor.lines, [""]);
}

#[test]
fn large_buffer_keeps_undo_history() {
    let mut editor = EditorApp::new(
        None,
        "x".repeat(MAX_UNDO_HISTORY_BYTES + 1024),
        String::new(),
    );
    editor.mode = Mode::Insert;
    editor.col = editor.lines[0].chars().count();
    editor.insert_text("y");

    assert!(!editor.undo.is_empty());
    editor.undo();
    assert!(editor.lines[0].ends_with('x'));
}

#[test]
fn undo_restores_the_document_and_cursor() {
    let mut editor = EditorApp::new(None, "cat".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 3;
    editor.insert_text("s");
    editor.undo();
    assert_eq!(editor.lines, ["cat"]);
    assert_eq!((editor.row, editor.col), (0, 3));
}

#[test]
fn entering_insert_mode_with_i_does_not_keep_autocomplete_open() {
    let mut editor = EditorApp::new(None, "cat".to_owned(), String::new());
    editor.mode = Mode::Normal;
    editor
        .lsp
        .set_completions_for_test(vec![lsp::CompletionItem {
            label: "cat".to_owned(),
            insert_text: "cat".to_owned(),
            filter_text: None,
            edit: None,
        }]);

    editor.handle_input_events(
        &[Event::Text("i".to_owned())],
        false,
        &egui::Context::default(),
    );

    assert_eq!(editor.mode, Mode::Insert);
    assert_eq!(editor.lines, ["cat"]);
    assert!(!editor.lsp.completion_open());
}

#[test]
fn escape_returns_to_normal_even_if_the_editor_lost_focus() {
    let mut editor = EditorApp::new(None, "cat".to_owned(), String::new());
    editor.handle_input_events(
        &[Event::Text("i".to_owned())],
        false,
        &egui::Context::default(),
    );
    assert_eq!(editor.mode, Mode::Insert);
    let escape = [key_event(Key::Escape, egui::Modifiers::default())];

    editor.handle_input_events(&escape, false, &egui::Context::default());

    assert_eq!(editor.mode, Mode::Normal);
}

#[test]
fn vim_motion_keys_move_cursor_across_lines() {
    let mut editor = EditorApp::new(None, "one\nsecond".to_owned(), String::new());

    editor.handle_normal_char('l');
    assert_eq!((editor.row, editor.col), (0, 1));
    editor.handle_normal_char('j');
    assert_eq!((editor.row, editor.col), (1, 1));
    editor.handle_normal_char('k');
    assert_eq!((editor.row, editor.col), (0, 1));
    editor.handle_normal_char('w');
    assert_eq!((editor.row, editor.col), (1, 0));
    editor.handle_normal_char('$');
    assert_eq!((editor.row, editor.col), (1, 5));
    editor.handle_normal_char('0');
    assert_eq!((editor.row, editor.col), (1, 0));
}

#[test]
fn vim_yank_and_paste_work_before_and_after_the_cursor_line() {
    let mut editor = EditorApp::new(None, "alpha\nbeta".to_owned(), String::new());
    editor.handle_normal_char('y');
    editor.handle_normal_char('y');
    editor.handle_normal_char('p');
    assert_eq!(editor.lines, ["alpha", "alpha", "beta"]);
    assert_eq!(editor.row, 1);

    editor.handle_normal_char('P');
    assert_eq!(editor.lines, ["alpha", "alpha", "alpha", "beta"]);
    assert_eq!(editor.row, 1);
}

#[test]
fn open_line_key_enters_insert_mode_and_keeps_indentation() {
    let mut editor = EditorApp::new(None, "  first\nsecond".to_owned(), String::new());
    editor.handle_normal_char('o');

    assert_eq!(editor.mode, Mode::Insert);
    assert_eq!((editor.row, editor.col), (1, 2));
    assert_eq!(editor.lines, ["  first", "  ", "second"]);

    editor.handle_text("next");
    editor.handle_key(
        Key::Escape,
        egui::Modifiers::default(),
        &egui::Context::default(),
    );
    assert_eq!(editor.lines, ["  first", "  next", "second"]);
    assert_eq!(editor.mode, Mode::Normal);
}

#[test]
fn normal_mode_arrow_keys_move_the_cursor_without_editor_focus() {
    let mut editor = EditorApp::new(None, "abc\nxyz".to_owned(), String::new());
    let context = egui::Context::default();

    editor.handle_input_events(
        &[key_event(Key::ArrowRight, egui::Modifiers::default())],
        false,
        &context,
    );
    assert_eq!((editor.row, editor.col), (0, 1));

    editor.handle_input_events(
        &[key_event(Key::ArrowDown, egui::Modifiers::default())],
        false,
        &context,
    );
    assert_eq!((editor.row, editor.col), (1, 1));
}

#[test]
fn normal_mode_x_deletes_the_character_under_the_cursor_without_focus() {
    let mut editor = EditorApp::new(None, "cat".to_owned(), String::new());
    editor.col = 1;

    editor.handle_input_events(
        &[Event::Text("x".to_owned())],
        false,
        &egui::Context::default(),
    );

    assert_eq!(editor.lines, ["ct"]);
    assert_eq!(editor.col, 1);
}

#[test]
fn normal_mode_x_deletes_an_empty_line_and_keeps_the_buffer_valid() {
    let context = egui::Context::default();
    let mut editor = EditorApp::new(None, "first\n\nlast".to_owned(), String::new());
    editor.row = 1;

    editor.handle_input_events(&[Event::Text("x".to_owned())], false, &context);

    assert_eq!(editor.lines, ["first", "last"]);
    assert_eq!(editor.row, 1);

    let mut trailing = EditorApp::new(None, "\n".to_owned(), String::new());
    trailing.row = 1;
    trailing.handle_input_events(&[Event::Text("x".to_owned())], false, &context);
    assert_eq!(trailing.lines, [""]);
    assert_eq!(trailing.row, 0);

    trailing.undo();
    assert_eq!(trailing.lines, ["", ""]);
}

#[test]
fn shift_arrow_selects_text_and_insert_replaces_the_selection() {
    let mut editor = EditorApp::new(None, "abc".to_owned(), String::new());
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    editor.handle_input_events(
        &[key_event(Key::ArrowRight, shift)],
        false,
        &egui::Context::default(),
    );

    assert_eq!(
        editor.selection_range(),
        Some((
            CursorPosition { row: 0, col: 0 },
            CursorPosition { row: 0, col: 1 }
        ))
    );

    editor.mode = Mode::Insert;
    editor.insert_text("Z");
    assert_eq!(editor.lines, ["Zbc"]);
    assert_eq!(editor.selection_anchor, None);
}

#[test]
fn shift_v_selects_lines_until_escape() {
    let mut editor = EditorApp::new(None, "first\nsecond\nthird".to_owned(), String::new());
    let context = egui::Context::default();

    editor.handle_input_events(&[Event::Text("V".to_owned())], false, &context);
    assert_eq!(editor.mode, Mode::VisualLine);
    assert_eq!(editor.visual_line_range(), Some((0, 0)));

    editor.handle_input_events(&[Event::Text("j".to_owned())], false, &context);
    assert_eq!(editor.visual_line_range(), Some((0, 1)));

    editor.handle_input_events(
        &[key_event(Key::Escape, egui::Modifiers::default())],
        false,
        &context,
    );
    assert_eq!(editor.mode, Mode::Normal);
    assert_eq!(editor.selection_anchor, None);
}

#[test]
fn visual_line_delete_can_be_undone() {
    let mut editor = EditorApp::new(None, "first\nsecond\nthird".to_owned(), String::new());
    editor.handle_normal_char('V');
    editor.handle_visual_line_char('j');
    editor.handle_visual_line_char('d');

    assert_eq!(editor.lines, ["third"]);
    assert_eq!(editor.mode, Mode::Normal);

    editor.undo();
    assert_eq!(editor.lines, ["first", "second", "third"]);
}

#[test]
fn insert_visual_line_and_insert_transitions_return_to_normal() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    let context = egui::Context::default();

    editor.handle_normal_char('i');
    assert_eq!(editor.mode, Mode::Insert);
    editor.handle_text("first");
    editor.handle_key(Key::Escape, egui::Modifiers::default(), &context);
    assert_eq!(editor.mode, Mode::Normal);

    editor.handle_input_events(&[Event::Text("V".to_owned())], false, &context);
    assert_eq!(editor.mode, Mode::VisualLine);
    editor.handle_input_events(
        &[key_event(Key::Escape, egui::Modifiers::default())],
        false,
        &context,
    );
    assert_eq!(editor.mode, Mode::Normal);

    editor.handle_normal_char('a');
    assert_eq!(editor.mode, Mode::Insert);
    editor.handle_text(" second");
    editor.handle_key(Key::Escape, egui::Modifiers::default(), &context);

    assert_eq!(editor.mode, Mode::Normal);
    assert_eq!(editor.lines, ["first second"]);
    assert_eq!(editor.selection_anchor, None);
}

#[test]
fn mouse_wheel_scrolls_three_lines_per_notch_without_moving_the_caret() {
    let contents = (0..30)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, contents, String::new());

    editor.scroll_by_wheel(-LINE_HEIGHT, 120.0, 800.0);

    assert_eq!(editor.scroll_row, 3);
    assert_eq!((editor.row, editor.col), (0, 0));

    editor.scroll_by_wheel(LINE_HEIGHT, 120.0, 800.0);
    assert_eq!(editor.scroll_row, 0);
}

#[test]
fn mouse_wheel_scroll_stays_within_the_document() {
    let contents = (0..10)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, contents, String::new());

    editor.scroll_by_wheel(-100_000.0, 120.0, 800.0);
    assert_eq!(
        editor.scroll_row,
        editor.lines.len() - visible_editor_rows(120.0)
    );

    editor.scroll_by_wheel(100_000.0, 120.0, 800.0);
    assert_eq!(editor.scroll_row, 0);
}

#[test]
fn ctrl_tab_does_not_insert_a_tab_character() {
    let mut editor = EditorApp::new(None, "text".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 4;

    editor.handle_key(
        Key::Tab,
        egui::Modifiers {
            ctrl: true,
            ..Default::default()
        },
        &egui::Context::default(),
    );

    assert_eq!(editor.lines, ["text"]);
    assert_eq!(editor.mode, Mode::Insert);
}

#[test]
fn ctrl_tab_is_left_for_the_tab_switch_shortcut() {
    let mut editor = EditorApp::new(None, "text".to_owned(), String::new());
    editor.mode = Mode::Insert;
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(
            Key::Tab,
            egui::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        )],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!(editor.lines, ["text"]);
    assert!(ctx.input(|input| input.key_pressed(Key::Tab)));
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn gutter_gap_scales_with_font_size_and_line_count() {
    let mut editor = EditorApp::new(None, "fn main() {}\n".to_owned(), String::new());
    let default_code_left = editor.editor_code_left_offset();
    editor.config.font_size = 24.0;
    let large_code_left = editor.editor_code_left_offset();
    assert!(large_code_left > default_code_left);

    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.paint_editor(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 120.0)),
            &ctx,
        );
    });
    output.textures_delta.clear();
    let number = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "1" => Some(text),
            _ => None,
        })
        .expect("line number was not painted");
    let number_right = number.pos.x + number.galley.size().x;
    assert!(large_code_left - number_right >= GUTTER_NUMBER_GAP - 0.5);

    let many_lines = EditorApp::new(None, "x\n".repeat(10_000), String::new());
    assert_eq!(many_lines.editor_gutter_digits(), 5);
    let short = EditorApp::new(None, "x".to_owned(), String::new());
    assert!(many_lines.editor_gutter_width() > short.editor_gutter_width());
}

#[test]
fn mouse_drag_selects_text_and_typing_replaces_it() {
    let mut editor = EditorApp::new(None, "hello world".to_owned(), String::new());
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 240.0));
    let start = Pos2::new(editor.editor_code_left_offset() + CHAR_WIDTH + 1.0, 13.0);
    let end = Pos2::new(editor.editor_code_left_offset() + CHAR_WIDTH * 5.0 + 1.0, 13.0);

    editor.begin_mouse_selection(start, rect);
    editor.extend_mouse_selection(end, rect);

    assert_eq!(
        editor.selection_range(),
        Some((
            CursorPosition { row: 0, col: 1 },
            CursorPosition { row: 0, col: 5 }
        ))
    );

    editor.mode = Mode::Insert;
    editor.insert_text("X");
    assert_eq!(editor.lines, ["hX world"]);
    assert_eq!(editor.selection_anchor, None);
}

#[test]
fn mouse_drag_selects_across_lines_and_normal_mode_x_deletes_selection() {
    let mut editor = EditorApp::new(None, "abc\ndef".to_owned(), String::new());
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 240.0));
    let start = Pos2::new(editor.editor_code_left_offset() + CHAR_WIDTH + 1.0, 13.0);
    let end = Pos2::new(editor.editor_code_left_offset() + CHAR_WIDTH + 1.0, 13.0 + LINE_HEIGHT);

    editor.begin_mouse_selection(start, rect);
    editor.extend_mouse_selection(end, rect);
    assert_eq!(
        editor.selection_range(),
        Some((
            CursorPosition { row: 0, col: 1 },
            CursorPosition { row: 1, col: 1 }
        ))
    );

    editor.handle_normal_char('x');
    assert_eq!(editor.lines, ["aef"]);
    assert_eq!(editor.selection_anchor, None);
}

#[test]
fn mouse_dragging_backwards_keeps_selection_ordered() {
    let mut editor = EditorApp::new(None, "abcdef".to_owned(), String::new());
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 240.0));
    let start = Pos2::new(editor.editor_code_left_offset() + CHAR_WIDTH * 5.0 + 1.0, 13.0);
    let end = Pos2::new(editor.editor_code_left_offset() + CHAR_WIDTH * 2.0 + 1.0, 13.0);

    editor.begin_mouse_selection(start, rect);
    editor.extend_mouse_selection(end, rect);

    assert_eq!(
        editor.selection_range(),
        Some((
            CursorPosition { row: 0, col: 2 },
            CursorPosition { row: 0, col: 5 }
        ))
    );
}

#[test]
fn mouse_hover_maps_pointer_to_the_correct_utf16_position() {
    let editor = EditorApp::new(None, "a😀f()\nnext".to_owned(), String::new());
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 240.0));
    let pointer = Pos2::new(
        rect.left() + editor.editor_code_left_offset() + CHAR_WIDTH * 3.5,
        rect.top() + 12.0 + LINE_HEIGHT * 0.5,
    );

    let cursor = editor.cursor_from_pointer(pointer, rect);

    assert_eq!(cursor, CursorPosition { row: 0, col: 2 });
    assert_eq!(
        editor.lsp_position_at(cursor),
        LspPosition {
            line: 0,
            character: 3
        }
    );
}

#[test]
fn utf16_columns_map_to_unicode_character_indices() {
    let line = "a😀é";

    assert_eq!(utf16_column_to_char_index(line, 0), 0);
    assert_eq!(utf16_column_to_char_index(line, 1), 1);
    assert_eq!(utf16_column_to_char_index(line, 3), 2);
    assert_eq!(utf16_column_to_char_index(line, 4), 3);
}

#[test]
fn rename_edits_handle_utf16_multiline_and_reject_invalid_ranges() {
    let pos = |line, character| LspPosition { line, character };
    let edit = |start, end, text: &str| (lsp::TextEditRange { start, end }, text.to_owned());
    let source = "😀 old\nold";
    assert_eq!(
        apply_text_edits(
            source,
            &[
                edit(pos(1, 0), pos(1, 3), "new"),
                edit(pos(0, 3), pos(0, 6), "new")
            ]
        )
        .unwrap(),
        "😀 new\nnew"
    );
    assert!(apply_text_edits(source, &[edit(pos(0, 1), pos(0, 3), "x")]).is_err());
    assert!(
        apply_text_edits(
            source,
            &[
                edit(pos(0, 3), pos(0, 6), "x"),
                edit(pos(0, 4), pos(0, 6), "y")
            ]
        )
        .is_err()
    );
}

#[test]
fn signature_help_refreshes_during_editing_and_escape_dismisses_it() {
    let mut editor = EditorApp::new(None, "call".to_owned(), String::new());
    let _connection = editor.lsp.signature_connection_for_test();
    editor.mode = Mode::Insert;
    editor.col = 4;
    let ctx = egui::Context::default();
    editor.handle_input_events(&[Event::Text("(".to_owned())], true, &ctx);
    assert!(editor.lsp.signature_help_active());
    editor.handle_input_events(&[Event::Text("x".to_owned())], true, &ctx);
    assert!(editor.lsp.signature_help_active());
    editor.handle_key(Key::ArrowLeft, egui::Modifiers::default(), &ctx);
    assert!(editor.lsp.signature_help_active());
    editor.handle_key(Key::Escape, egui::Modifiers::default(), &ctx);
    assert!(!editor.lsp.signature_help_active());
    assert_eq!(editor.mode, Mode::Insert);
}

#[test]
fn workspace_rename_validates_all_files_before_editing_and_is_undoable() {
    let directory = std::env::temp_dir().join(format!(
        "tt-rename-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let first = directory.join("one.txt");
    let second = directory.join("two.txt");
    fs::write(&first, "old\r\n").unwrap();
    fs::write(&second, "old\r\n").unwrap();
    let first = fs::canonicalize(first).unwrap();
    let second = fs::canonicalize(second).unwrap();
    let mut editor = EditorApp::new(Some(first.clone()), "old\r\n".to_owned(), String::new());
    let make_edit = |path: &Path, end| lsp::DocumentEdit {
        uri: lsp::path_to_uri(path),
        version: None,
        edits: vec![(
            lsp::TextEditRange {
                start: LspPosition {
                    line: 0,
                    character: 0,
                },
                end: LspPosition {
                    line: 0,
                    character: end,
                },
            },
            "new".to_owned(),
        )],
    };
    let snapshot = editor.document_snapshot();
    assert!(
        editor
            .build_rename_preview(
                vec![make_edit(&first, 3), make_edit(&second, 99)],
                snapshot.clone(),
            )
            .is_err()
    );
    assert_eq!(editor.lines[0], "old");
    assert_eq!(editor.tabs.len(), 1);
    let snapshot = editor.document_snapshot();
    let edits = vec![make_edit(&first, 3), make_edit(&second, 3)];
    let preview = editor.build_rename_preview(edits.clone(), snapshot.clone()).unwrap();
    assert_eq!(preview.files.len(), 2);
    assert_eq!(editor.apply_workspace_edits(edits, Some(snapshot)).unwrap(), 2);
    assert_eq!(editor.lines[0], "new");
    assert!(editor.modified);
    assert_eq!(fs::read_to_string(&first).unwrap(), "old\r\n");
    assert_eq!(editor.tabs.iter().nth(1).unwrap().1.to_text(), "new\r\n");
    editor.undo();
    assert_eq!(editor.lines[0], "old");
    fs::remove_file(first).unwrap();
    fs::remove_file(second).unwrap();
    fs::remove_dir(directory).unwrap();
}

#[test]
fn workspace_edit_preview_rejects_stale_closed_file_and_open_document_changes() {
    let directory = std::env::temp_dir().join(format!(
        "tt-rename-stale-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let open_path = directory.join("open.txt");
    let closed_path = directory.join("closed.txt");
    fs::write(&open_path, "open\n").unwrap();
    fs::write(&closed_path, "closed\n").unwrap();
    let open_path = fs::canonicalize(open_path).unwrap();
    let closed_path = fs::canonicalize(closed_path).unwrap();
    let mut editor = EditorApp::new(Some(open_path.clone()), "open\n".to_owned(), String::new());
    let edit = |path: &Path| lsp::DocumentEdit {
        uri: lsp::path_to_uri(path),
        version: None,
        edits: vec![(
            lsp::TextEditRange {
                start: LspPosition {
                    line: 0,
                    character: 0,
                },
                end: LspPosition {
                    line: 0,
                    character: 4,
                },
            },
            "edited".to_owned(),
        )],
    };

    let edits = vec![edit(&open_path), edit(&closed_path)];
    let snapshot = editor.document_snapshot();
    let preview = editor
        .build_rename_preview(edits.clone(), snapshot.clone())
        .unwrap();
    assert_eq!(preview.disk_snapshot.len(), 1);
    fs::write(&closed_path, "external\n").unwrap();
    let error = editor.apply_preview_edits(preview).unwrap_err();
    assert!(error.contains("changed on disk"), "{error}");
    assert_eq!(editor.lines[0], "open");
    assert_eq!(editor.tabs.len(), 1);
    assert_eq!(fs::read_to_string(&open_path).unwrap(), "open\n");
    assert_eq!(fs::read_to_string(&closed_path).unwrap(), "external\n");

    let preview = editor
        .build_rename_preview(edits, snapshot)
        .unwrap();
    editor.lines[0] = "changed".to_owned();
    let error = editor.apply_preview_edits(preview).unwrap_err();
    assert!(error.contains("Documents changed"), "{error}");
    assert_eq!(editor.tabs.len(), 1);
    assert_eq!(fs::read_to_string(&open_path).unwrap(), "open\n");
    fs::remove_file(open_path).unwrap();
    fs::remove_file(closed_path).unwrap();
    fs::remove_dir(directory).unwrap();
}

#[test]
fn lsp_completion_ranges_use_utf16_edits_and_word_prefix_fallback() {
    let lines = vec!["let value".to_owned()];
    let cursor = CursorPosition { row: 0, col: 8 };
    let edit = lsp::TextEditRange {
        start: LspPosition {
            line: 0,
            character: 4,
        },
        end: LspPosition {
            line: 0,
            character: 8,
        },
    };

    assert_eq!(
        lsp_completion_range(Some(edit), &lines, cursor),
        (
            CursorPosition { row: 0, col: 4 },
            CursorPosition { row: 0, col: 8 }
        )
    );
    assert_eq!(
        lsp_completion_range(None, &lines, cursor),
        (
            CursorPosition { row: 0, col: 4 },
            CursorPosition { row: 0, col: 8 }
        )
    );
}

#[test]
fn lsp_completion_replaces_unicode_multiline_range_and_can_be_undone() {
    let mut editor = EditorApp::new(None, "a😀z\nkeep".to_owned(), String::new());
    editor.col = 2;
    let edit = lsp::TextEditRange {
        start: LspPosition {
            line: 0,
            character: 1,
        },
        end: LspPosition {
            line: 0,
            character: 3,
        },
    };
    let (start, end) = lsp_completion_range(Some(edit), &editor.lines, editor.cursor_position());

    editor.record_undo();
    editor.replace_lsp_range(start, end, "value\r\ncontinued");
    editor.changed();

    assert_eq!(editor.lines, ["avalue", "continuedz", "keep"]);
    assert_eq!((editor.row, editor.col), (1, 9));
    editor.undo();
    assert_eq!(editor.lines, ["a😀z", "keep"]);
    assert_eq!((editor.row, editor.col), (0, 2));
}

#[test]
fn automatic_completion_triggers_after_identifiers_and_lsp_trigger_characters() {
    for text in ["r", "7", "_", "é", ".", ":", "'"] {
        assert!(
            should_auto_complete_after_text(text),
            "expected completion after {text:?}"
        );
    }
    for text in [" ", ";", "(", "\n"] {
        assert!(
            !should_auto_complete_after_text(text),
            "unexpected completion after {text:?}"
        );
    }
}

#[test]
fn completion_request_prefix_refreshes_after_each_typed_letter() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.mode = Mode::Insert;
    let ctx = egui::Context::default();

    editor.handle_input_events(&[Event::Text("S".to_owned())], true, &ctx);
    assert_eq!(editor.lsp.completion_prefix_for_test(), "S");
    editor.handle_input_events(&[Event::Text("o".to_owned())], true, &ctx);

    assert_eq!(editor.lines, ["So"]);
    assert_eq!(editor.lsp.completion_prefix_for_test(), "So");
    assert_eq!(completion_prefix("module::Some", 12), "Some");
    assert_eq!(completion_prefix("value.", 6), "");
}

#[test]
fn completion_context_updates_after_backspace() {
    assert!(completion_context_active("value.", 6));
    assert!(completion_context_active("module::", 8));
    assert!(!completion_context_active("value ", 6));
    assert!(!completion_context_active("value", 0));
}

#[test]
fn completion_selection_wraps_and_handles_unfocused_tab() {
    assert_eq!(next_completion_index(0, 3, false), 2);
    assert_eq!(next_completion_index(2, 3, true), 0);
    assert_eq!(next_completion_index(5, 0, true), 0);
    assert!(should_handle_unfocused_editor_key(Key::Tab, true));
    assert!(should_handle_unfocused_editor_key(Key::Enter, true));
    assert!(should_handle_unfocused_editor_key(Key::ArrowDown, false));
    assert!(!should_handle_unfocused_editor_key(Key::Tab, false));
}

#[test]
fn arrow_navigation_is_consumed_before_toolbar_focus_can_change() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 1;
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::ArrowUp, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!((editor.row, editor.col), (0, 0));
    assert!(editor.editor_focus_pending);
    assert!(!ctx.input(|input| input.key_pressed(Key::ArrowUp)));
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn arrow_navigation_is_not_consumed_from_the_ai_chat_input() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 1;
    editor.ai_chat.input_focused = true;
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::ArrowUp, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!((editor.row, editor.col), (1, 0));
    assert!(ctx.input(|input| input.key_pressed(Key::ArrowUp)));
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn arrow_navigation_is_not_consumed_from_the_terminal_input() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 1;
    editor.terminal.input_focused = true;
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::ArrowUp, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!((editor.row, editor.col), (1, 0));
    assert!(ctx.input(|input| input.key_pressed(Key::ArrowUp)));
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn command_palette_and_git_keep_navigation_out_of_the_editor() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 1;
    for palette in [true, false] {
        let ctx = egui::Context::default();
        editor.commands.open = palette;
        editor.git_panel.open = !palette;
        ctx.begin_pass(egui::RawInput {
            events: vec![key_event(Key::ArrowUp, egui::Modifiers::default())],
            ..Default::default()
        });
        editor.route_editor_keys_before_controls(&ctx);
        assert_eq!(editor.row, 1);
        assert!(ctx.input(|input| input.key_pressed(Key::ArrowUp)));
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
    }
}

#[test]
fn insert_mode_arrow_up_navigates_completion_without_moving_caret() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 1;
    editor.col = 2;
    editor.lsp.set_completions_for_test(vec![
        lsp::CompletionItem {
            label: "first".to_owned(),
            insert_text: "first".to_owned(),
            filter_text: None,
            edit: None,
        },
        lsp::CompletionItem {
            label: "second".to_owned(),
            insert_text: "second".to_owned(),
            filter_text: None,
            edit: None,
        },
        lsp::CompletionItem {
            label: "third".to_owned(),
            insert_text: "third".to_owned(),
            filter_text: None,
            edit: None,
        },
    ]);
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::ArrowUp, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!(editor.completion_index, 2);
    assert_eq!((editor.row, editor.col), (1, 2));
    assert!(editor.lsp.completion_open());
    assert!(editor.editor_focus_pending);
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn tab_accepts_selected_completion_instead_of_first_item() {
    let mut editor = EditorApp::new(None, "Some".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 4;
    editor.lsp.set_completions_for_test(vec![
        lsp::CompletionItem {
            label: "SomeFirst".to_owned(),
            insert_text: "SomeFirst".to_owned(),
            filter_text: None,
            edit: None,
        },
        lsp::CompletionItem {
            label: "SomeSelected".to_owned(),
            insert_text: "SomeSelected".to_owned(),
            filter_text: None,
            edit: None,
        },
    ]);
    editor.completion_index = 1;
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::Tab, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!(editor.lines, ["SomeSelected"]);
    assert!(!editor.lsp.completion_open());
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn insert_mode_arrow_down_navigates_completion_without_moving_caret() {
    let mut editor = EditorApp::new(None, "second\nthird".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 6;
    editor.lsp.set_completions_for_test(vec![
        lsp::CompletionItem {
            label: "first".to_owned(),
            insert_text: "first".to_owned(),
            filter_text: None,
            edit: None,
        },
        lsp::CompletionItem {
            label: "second".to_owned(),
            insert_text: "second".to_owned(),
            filter_text: None,
            edit: None,
        },
        lsp::CompletionItem {
            label: "third".to_owned(),
            insert_text: "third".to_owned(),
            filter_text: None,
            edit: None,
        },
    ]);
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::ArrowDown, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!(editor.completion_index, 1);
    assert_eq!((editor.row, editor.col), (0, 6));
    assert!(editor.lsp.completion_open());
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn insert_mode_arrow_down_scrolls_viewport_to_follow_cursor() {
    let contents = (0..30)
        .map(|row| format!("line {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, contents, String::new());
    editor.mode = Mode::Insert;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(600.0, 120.0));

    for _ in 0..20 {
        editor.move_caret(Key::ArrowDown, false);
    }
    editor.ensure_cursor_visible(rect);

    assert_eq!(editor.row, 20);
    assert!(editor.scroll_row > 0);
    assert!(editor.scroll_row <= editor.row);
}

#[test]
fn enter_accepts_completion_once_without_inserting_newline() {
    let mut editor = EditorApp::new(None, "So".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 2;
    editor
        .lsp
        .set_completions_for_test(vec![lsp::CompletionItem {
            label: "Some".to_owned(),
            insert_text: "Some".to_owned(),
            filter_text: Some("So".to_owned()),
            edit: None,
        }]);
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::Enter, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);
    editor.handle_input_events(
        &[key_event(Key::Enter, egui::Modifiers::default())],
        true,
        &ctx,
    );

    assert_eq!(editor.lines, ["Some"]);
    assert!(!editor.lsp.completion_open());
}

#[test]
fn enter_accepts_completion_and_does_not_process_text_newline_twice() {
    let mut editor = EditorApp::new(None, "So".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 2;
    editor
        .lsp
        .set_completions_for_test(vec![lsp::CompletionItem {
            label: "Some".to_owned(),
            insert_text: "Some".to_owned(),
            filter_text: Some("So".to_owned()),
            edit: None,
        }]);
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![
            Event::Text("\n".to_owned()),
            key_event(Key::Enter, egui::Modifiers::default()),
        ],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);
    let events = ctx.input(|input| input.events.clone());
    editor.handle_input_events(&events, true, &ctx);

    assert_eq!(editor.lines, ["Some"]);
    assert!(!editor.lsp.completion_open());
}

#[test]
fn insert_mode_tab_accepts_completion_without_focus_traversal() {
    let mut editor = EditorApp::new(None, "S".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 1;
    editor
        .lsp
        .set_completions_for_test(vec![lsp::CompletionItem {
            label: "Some".to_owned(),
            insert_text: "Some".to_owned(),
            filter_text: Some("Some".to_owned()),
            edit: None,
        }]);
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::Tab, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!(editor.lines, ["Some"]);
    assert!(!editor.lsp.completion_open());
    assert!(editor.editor_focus_pending);
    assert!(!ctx.input(|input| input.key_pressed(Key::Tab)));
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn insert_mode_tab_inserts_indentation_without_moving_focus() {
    let mut editor = EditorApp::new(None, "xy".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.col = 1;
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        events: vec![key_event(Key::Tab, egui::Modifiers::default())],
        ..Default::default()
    });

    editor.route_editor_keys_before_controls(&ctx);

    assert_eq!(editor.lines, ["x    y"]);
    assert_eq!(editor.col, 5);
    assert!(editor.editor_focus_pending);
    assert!(!ctx.input(|input| input.key_pressed(Key::Tab)));
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
}

#[test]
fn go_to_definition_moves_cursor_and_requests_viewport_follow() {
    let directory = std::env::temp_dir().join(format!(
        "tt-definition-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("definition.rs");
    fs::write(&path, "fn first() {}\n\nfn target() {}\n").unwrap();
    let path = fs::canonicalize(path).unwrap();
    let mut editor = EditorApp::new(None, "fn main() {}\n".to_owned(), String::new());

    editor.open_lsp_definition(lsp::Location {
        uri: lsp::path_to_uri(&path),
        position: lsp::Position {
            line: 2,
            character: 3,
        },
    });

    assert_eq!(editor.file.as_deref(), Some(path.as_path()));
    assert_eq!((editor.row, editor.col), (2, 3));
    assert!(editor.cursor_follow_pending);
    assert!(editor.editor_focus_pending);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn hover_text_includes_the_definition_file_and_line() {
    let location = lsp::Location {
        uri: "file:///C:/workspace/src/lib.rs".to_owned(),
        position: LspPosition {
            line: 8,
            character: 4,
        },
    };

    let text = format_hover_text("fn example()", Some(&location));

    assert!(text.contains("fn example()"));
    assert!(text.contains(r"C:\workspace\src\lib.rs:9"));
}

#[test]
fn hover_popup_position_stays_inside_the_viewport() {
    let screen = Rect::from_min_size(Pos2::new(100.0, 80.0), Vec2::new(800.0, 600.0));
    let popup_size = Vec2::new(500.0, 400.0);

    let position = fit_popup_position(
        screen,
        Pos2::new(screen.right(), screen.bottom()),
        popup_size,
    );

    assert!(position.x >= screen.left() + 8.0);
    assert!(position.y >= screen.top() + 8.0);
    assert!(position.x + popup_size.x <= screen.right() - 8.0);
    assert!(position.y + popup_size.y <= screen.bottom() - 8.0);
}

#[test]
fn diagnostic_lines_show_the_highest_severity_and_distinct_colors() {
    let diagnostics = [
        Diagnostic {
            line: 1,
            end_line: 2,
            start: 0,
            end: 4,
            severity: 2,
            message: "warning".to_owned(),
            raw: serde_json::Value::Null,
        },
        Diagnostic {
            line: 1,
            end_line: 1,
            start: 0,
            end: 2,
            severity: 1,
            message: "error".to_owned(),
            raw: serde_json::Value::Null,
        },
        Diagnostic {
            line: 2,
            end_line: 2,
            start: 0,
            end: 1,
            severity: 3,
            message: "information".to_owned(),
            raw: serde_json::Value::Null,
        },
    ];

    assert_eq!(
        diagnostic_for_row(&diagnostics, 1).map(|diagnostic| diagnostic.severity),
        Some(1)
    );
    assert_eq!(
        diagnostic_for_row(&diagnostics, 2).map(|diagnostic| diagnostic.severity),
        Some(2)
    );
    assert!(diagnostic_for_row(&diagnostics, 3).is_none());
    assert_eq!(
        diagnostic_color(&diagnostics[0]),
        Color32::from_rgb(255, 150, 60)
    );
    assert_ne!(
        diagnostic_color(&diagnostics[0]),
        diagnostic_color(&diagnostics[1])
    );
}

#[test]
fn inline_diagnostics_appear_once_on_the_last_wrapped_segment() {
    let diagnostic = |line, end_line, severity, message: &str| Diagnostic {
        line,
        end_line,
        start: 0,
        end: 1,
        severity,
        message: message.to_owned(),
        raw: serde_json::Value::Null,
    };
    let diagnostics = [
        diagnostic(0, 1, 2, "warning"),
        diagnostic(0, 0, 1, "error"),
        diagnostic(1, 1, 3, "other"),
    ];
    let segment = WrappedLine {
        row: 0,
        start_col: 0,
        end_col: 4,
    };
    assert!(inline_diagnostic(&diagnostics, segment, 8).is_none());
    assert_eq!(
        inline_diagnostic(
            &diagnostics,
            WrappedLine {
                start_col: 4,
                end_col: 8,
                ..segment
            },
            8
        )
        .map(|item| item.message.as_str()),
        Some("error")
    );
    assert_eq!(
        inline_diagnostic(
            &diagnostics,
            WrappedLine {
                row: 1,
                end_col: 4,
                ..segment
            },
            4
        )
        .map(|item| item.message.as_str()),
        Some("other")
    );
}

#[test]
fn editor_paints_inline_error_message_after_code() {
    let mut editor = EditorApp::new(None, "let x = ;".to_owned(), String::new());
    editor.lsp.set_diagnostics_for_test(vec![Diagnostic {
        line: 0,
        end_line: 0,
        start: 8,
        end: 9,
        severity: 1,
        message: "expected expression\nmore details".to_owned(),
        raw: serde_json::Value::Null,
    }]);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.paint_editor(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 100.0)),
            &ctx,
        );
    });
    output.textures_delta.clear();
    assert!(output.shapes.iter().any(|shape| matches!(
        &shape.shape,
        egui::Shape::Text(text) if text.galley.job.text == "expected expression more details"
    )));
}

#[test]
fn inline_error_is_shortened_to_fit_without_covering_code() {
    let mut editor = EditorApp::new(None, "let x = ;".to_owned(), String::new());
    editor.lsp.set_diagnostics_for_test(vec![Diagnostic {
        line: 0,
        end_line: 0,
        start: 8,
        end: 9,
        severity: 1,
        message: "expected a very long expression".to_owned(),
        raw: serde_json::Value::Null,
    }]);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.paint_editor(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(250.0, 100.0)),
            &ctx,
        );
    });
    output.textures_delta.clear();
    assert!(output.shapes.iter().any(|shape| matches!(
        &shape.shape,
        egui::Shape::Text(text) if text.galley.job.text.starts_with("ex")
            && text.galley.job.text.ends_with('…')
            && text.pos.x > editor.editor_code_left_offset() + 9.0 * CHAR_WIDTH
            && text.pos.x + text.galley.size().x <= 242.0
    )));
}

#[test]
fn wrapped_line_shows_inline_diagnostic_only_after_its_final_segment() {
    let mut editor = EditorApp::new(None, "123456789".to_owned(), String::new());
    editor.word_wrap = true;
    editor.lsp.set_diagnostics_for_test(vec![Diagnostic {
        line: 0,
        end_line: 0,
        start: 0,
        end: 1,
        severity: 1,
        message: "bad".to_owned(),
        raw: serde_json::Value::Null,
    }]);
    let width = editor.editor_gutter_width() + 24.0 + CHAR_WIDTH * 7.0 + 0.1;
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.paint_editor(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 100.0)),
            &ctx,
        );
    });
    output.textures_delta.clear();
    let messages: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "bad" => Some(text.pos.y),
            _ => None,
        })
        .collect();
    assert_eq!(messages, [14.0 + LINE_HEIGHT]);
}

#[test]
fn wrapped_highlighted_lines_render_when_spans_are_outside_the_segment() {
    let mut editor = EditorApp::new(None, "123456789012345".to_owned(), String::new());
    editor.word_wrap = true;
    editor.syntax_dirty = false;
    editor.syntax_spans = vec![vec![
        HighlightSpan {
            start: 0,
            end: 3,
            kind: HighlightKind::Keyword,
        },
        HighlightSpan {
            start: 12,
            end: 15,
            kind: HighlightKind::String,
        },
    ]];
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.paint_editor(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(150.0, 100.0)),
            &ctx,
        );
    });
    output.textures_delta.clear();
    assert!(output.shapes.iter().any(|shape| matches!(
        &shape.shape,
        egui::Shape::Text(text) if text.galley.job.text == "123"
    )));
}

#[test]
fn mouse_hover_waits_until_the_pointer_stays_on_a_symbol() {
    let mut editor = EditorApp::new(None, "symbol".to_owned(), String::new());
    let first = CursorPosition { row: 0, col: 0 };
    let next = CursorPosition { row: 0, col: 1 };

    editor.update_mouse_hover(Some(first), Some(Pos2::ZERO), 1.0);
    editor.update_mouse_hover(Some(first), Some(Pos2::ZERO), 1.44);
    assert!(!editor.mouse_hover_requested);

    editor.update_mouse_hover(Some(next), Some(Pos2::ZERO), 1.45);
    assert!(!editor.mouse_hover_requested);
    editor.update_mouse_hover(Some(next), Some(Pos2::ZERO), 1.91);
    assert!(editor.mouse_hover_requested);
}

#[test]
fn editing_dismisses_hover_until_the_pointer_moves() {
    let mut editor = EditorApp::new(None, "symbol".to_owned(), String::new());
    let target = CursorPosition { row: 0, col: 0 };
    editor.update_mouse_hover(Some(target), Some(Pos2::ZERO), 1.0);
    editor.mode = Mode::Insert;

    editor.insert_text("x");

    assert!(editor.mouse_hover_suppressed_until_pointer_moves);
    assert_eq!(editor.mouse_hover_target, None);
    editor.update_mouse_hover(Some(target), Some(Pos2::ZERO), 2.0);
    assert_eq!(editor.mouse_hover_target, None);

    editor.mouse_hover_suppressed_until_pointer_moves = false;
    editor.update_mouse_hover(Some(target), Some(Pos2::ZERO), 2.1);
    assert_eq!(editor.mouse_hover_target, Some(target));
}

#[test]
fn workspace_entries_show_type_specific_badges() {
    let entry = |path: &str, is_dir| WorkspaceEntry {
        path: PathBuf::from(path),
        name: path.to_owned(),
        is_dir,
    };

    assert_eq!(workspace_entry_icon(&entry("main.rs", false)).0, "RS");
    assert_eq!(workspace_entry_icon(&entry("app.ts", false)).0, "TS");
    assert_eq!(workspace_entry_icon(&entry("src", true)).0, "▸");
}

#[test]
fn multi_cursor_inserts_and_deletes_at_every_cursor() {
    let mut editor = EditorApp::new(None, "alpha\nbeta\ngamma".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 5;
    editor.add_extra_cursor(CursorPosition { row: 1, col: 4 });
    editor.add_extra_cursor(CursorPosition { row: 2, col: 5 });
    assert_eq!(editor.extra_cursors.len(), 2);

    editor.insert_text("!");
    assert_eq!(editor.lines, ["alpha!", "beta!", "gamma!"]);
    assert_eq!(editor.cursor_position(), CursorPosition { row: 0, col: 6 });
    assert_eq!(editor.extra_cursors.len(), 2);
    editor.undo();
    assert_eq!(editor.lines, ["alpha", "beta", "gamma"]);

    let mut editor = EditorApp::new(None, "alpha!
beta!
gamma!".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 6;
    editor.add_extra_cursor(CursorPosition { row: 1, col: 5 });
    editor.add_extra_cursor(CursorPosition { row: 2, col: 6 });
    editor.backspace();
    assert_eq!(editor.lines, ["alpha", "beta", "gamma"]);
    assert_eq!(editor.cursor_position(), CursorPosition { row: 0, col: 5 });
    assert_eq!(editor.extra_cursors.len(), 2);
}

#[test]
fn duplicate_and_move_lines_work_without_selection() {
    let mut editor = EditorApp::new(None, "one\ntwo\nthree".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 1;
    editor.col = 1;
    editor.duplicate_lines(true);
    assert_eq!(editor.lines, ["one", "two", "two", "three"]);
    assert_eq!(editor.row, 2);

    editor.move_selected_lines(-1);
    assert_eq!(editor.lines, ["one", "two", "two", "three"]);
    assert_eq!(editor.row, 1);
    editor.move_selected_lines(1);
    assert_eq!(editor.lines, ["one", "two", "two", "three"]);
    assert_eq!(editor.row, 2);
    editor.move_selected_lines(1);
    assert_eq!(editor.lines, ["one", "two", "three", "two"]);
    assert_eq!(editor.row, 3);
}


fn test_diagnostic(line: u32, start: u32, severity: u32, message: &str) -> Diagnostic {
    Diagnostic {
        line,
        end_line: line,
        start,
        end: start + 1,
        severity,
        message: message.to_owned(),
        raw: serde_json::Value::Null,
    }
}

#[test]
fn lsp_errors_reach_the_terminal_and_start_one_ai_fix_per_fingerprint() {
    let mut editor = EditorApp::new(None, "let x = ;".to_owned(), String::new());
    editor.config.ai.command = r"Z:\nova-test-no-such-ai.exe".to_owned();
    editor.lsp_diagnostics.auto_fix_enabled = true;
    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(
        0,
        8,
        1,
        "cannot find value `x`\nmore details",
    )]);
    editor.sync_lsp_diagnostics();
    let output = editor.terminal.pending_output_for_test().to_owned();
    assert!(output.contains("[LSP] 1 problem(s), 1 error(s) in Untitled"));
    assert!(output.contains("Untitled:1:9 error: cannot find value `x` more details"));
    assert!(!editor.ai_chat.open);
    assert!(editor.ai_chat.pending_from_lsp);
    assert!(editor.ai_chat.pending);
    assert_eq!(
        editor.ai_chat.messages.last().map(|message| message.content.as_str()),
        Some("Fix 1 LSP error(s) automatically in Untitled")
    );
    assert_eq!(
        editor.ai_chat.messages[0].role,
        settings::AiChatRole::User
    );
    let first_len = editor.ai_chat.messages.len();

    editor.sync_lsp_diagnostics();
    assert_eq!(editor.ai_chat.messages.len(), first_len);
    assert_eq!(editor.terminal.pending_output_for_test(), output);

    let (sender, receiver) = std::sync::mpsc::channel();
    sender
        .send(Ok(r#"{"type":"message","message":"No edit needed"}"#.to_owned()))
        .unwrap();
    editor.ai_chat.receiver = Some(receiver);
    editor.poll_ai_chat();
    assert!(!editor.ai_chat.pending);
    assert!(!editor.ai_chat.pending_from_lsp);
    assert!(editor.ai_chat.open);

    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(
        0,
        8,
        1,
        "expected expression",
    )]);
    editor.sync_lsp_diagnostics();
    assert_eq!(editor.ai_chat.messages.len(), first_len + 2);
    assert_eq!(
        editor.ai_chat.messages.last().map(|message| message.content.as_str()),
        Some("Fix 1 LSP error(s) automatically in Untitled")
    );
    assert!(editor.ai_chat.pending);
    assert!(
        editor
            .terminal
            .pending_output_for_test()
            .contains("Untitled:1:9 error: expected expression")
    );
}

#[test]
fn lsp_terminal_output_uses_file_paths_and_clears_when_fixed() {
    let mut editor = EditorApp::new(Some(PathBuf::from("main.rs")), String::new(), String::new());
    editor.config.ai.command = r"Z:\nova-test-no-such-ai.exe".to_owned();
    assert!(!editor.lsp_diagnostics.auto_fix_enabled);
    editor.lsp.set_diagnostics_for_path_for_test(
        Path::new("main.rs"),
        vec![test_diagnostic(2, 4, 1, "mismatched types")],
    );
    editor.sync_lsp_diagnostics();
    let output = editor.terminal.pending_output_for_test().to_owned();
    assert!(output.contains("main.rs:3:5 error: mismatched types"), "{output}");
    assert!(editor.ai_chat.messages.is_empty());
    assert!(!editor.ai_chat.pending);

    editor
        .lsp
        .set_diagnostics_for_path_for_test(Path::new("main.rs"), Vec::new());
    editor.sync_lsp_diagnostics();
    assert!(
        editor
            .terminal
            .pending_output_for_test()
            .contains("[LSP] No problems reported in main.rs")
    );
}

#[test]
fn lsp_auto_fix_failure_backs_off_and_retries_after_cooldown() {
    let mut editor = EditorApp::new(None, "let x = ;".to_owned(), String::new());
    editor.config.ai.command = r"Z:\nova-test-no-such-ai.exe".to_owned();
    editor.lsp_diagnostics.auto_fix_enabled = true;
    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(0, 8, 1, "first error")]);
    editor.sync_lsp_diagnostics();
    assert!(editor.ai_chat.pending);
    assert!(editor.ai_chat.pending_from_lsp);
    assert!(!editor.ai_chat.open);
    let first_len = editor.ai_chat.messages.len();

    let (sender, receiver) = std::sync::mpsc::channel();
    sender.send(Err("provider failed".to_owned())).unwrap();
    editor.ai_chat.receiver = Some(receiver);
    editor.poll_ai_chat();
    assert!(!editor.ai_chat.pending);
    assert!(!editor.ai_chat.open);
    assert!(editor.lsp_diagnostics.auto_fix_cooldown_until.is_some());

    editor.lsp.set_diagnostics_for_test(Vec::new());
    editor.sync_lsp_diagnostics();
    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(0, 8, 1, "second error")]);
    editor.sync_lsp_diagnostics();
    assert_eq!(editor.ai_chat.messages.len(), first_len + 1);
    assert!(!editor.ai_chat.pending);

    editor.lsp_diagnostics.auto_fix_cooldown_until =
        Some(Instant::now() - Duration::from_secs(1));
    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(0, 8, 1, "third error")]);
    editor.sync_lsp_diagnostics();
    assert!(editor.ai_chat.pending);
    assert!(editor.ai_chat.pending_from_lsp);
    assert_eq!(editor.ai_chat.messages.len(), first_len + 2);
}

#[test]
fn lsp_auto_fix_does_not_retry_same_fingerprint_after_diagnostics_clear() {
    let mut editor = EditorApp::new(None, "let x = ;".to_owned(), String::new());
    editor.config.ai.command = r"Z:\nova-test-no-such-ai.exe".to_owned();
    editor.lsp_diagnostics.auto_fix_enabled = true;
    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(0, 8, 1, "same error")]);
    editor.sync_lsp_diagnostics();
    let first_len = editor.ai_chat.messages.len();
    assert!(editor.ai_chat.pending);
    let (sender, receiver) = std::sync::mpsc::channel();
    sender
        .send(Ok(r#"{"type":"message","message":"No edit needed"}"#.to_owned()))
        .unwrap();
    editor.ai_chat.receiver = Some(receiver);
    editor.poll_ai_chat();
    assert!(!editor.ai_chat.pending);
    let after_reply_len = editor.ai_chat.messages.len();
    assert_eq!(after_reply_len, first_len + 1);

    editor.lsp.set_diagnostics_for_test(Vec::new());
    editor.sync_lsp_diagnostics();
    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(0, 8, 1, "same error")]);
    editor.sync_lsp_diagnostics();
    assert_eq!(editor.ai_chat.messages.len(), after_reply_len);
    assert!(!editor.ai_chat.pending);
}

#[test]
fn lsp_auto_fix_waits_until_ai_is_idle() {
    let mut editor = EditorApp::new(None, "let x = ;".to_owned(), String::new());
    editor.config.ai.command = r"Z:\nova-test-no-such-ai.exe".to_owned();
    editor.lsp_diagnostics.auto_fix_enabled = true;
    editor.ai_chat.pending = true;
    editor.lsp.set_diagnostics_for_test(vec![test_diagnostic(0, 8, 1, "bad")]);
    editor.sync_lsp_diagnostics();
    assert!(editor.ai_chat.messages.is_empty());
    assert!(!editor.ai_chat.has_review());

    editor.ai_chat.pending = false;
    editor.sync_lsp_diagnostics();
    assert!(editor.ai_chat.pending);
    assert_eq!(
        editor.ai_chat.messages.last().map(|message| message.content.as_str()),
        Some("Fix 1 LSP error(s) automatically in Untitled")
    );
}

#[test]
fn editor_and_toolbar_arrows_keep_focus_and_toolbar_buttons_are_mouse_only() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.mode = Mode::Insert;
    let ctx = egui::Context::default();
    let toolbar_sense = std::cell::Cell::new(None);
    let frame = |editor: &mut EditorApp, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                events,
                ..Default::default()
            },
            |ui| {
                let toolbar = ui.horizontal(|ui| {
                    ui.add(egui::Button::new("focusable decoy"));
                    toolbar_button(ui, "Restart", &editor.palette)
                });
                toolbar_sense.set(Some(toolbar.inner.sense));
                editor.show_editor(ui, &ctx);
            },
        );
        output.textures_delta.clear();
    };
    frame(&mut editor, Vec::new());
    let editor_focus = editor.editor_widget_id.expect("editor widget id");
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(editor_focus));
    assert!(!toolbar_sense.get().expect("toolbar sense").is_focusable());
    frame(&mut editor, Vec::new());
    frame(
        &mut editor,
        vec![key_event(Key::ArrowUp, egui::Modifiers::NONE)],
    );
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(editor_focus));
}

#[test]
fn command_palette_keeps_keyboard_focus_and_receives_typed_text() {
    let mut editor = EditorApp::new(None, "first".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.open_command_palette();
    let ctx = egui::Context::default();
    let run = |editor: &mut EditorApp, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_editor(ui, &ctx);
                if editor.commands.open {
                    editor.show_command_palette(&ctx);
                }
            },
        );
        output.textures_delta.clear();
    };
    run(&mut editor, Vec::new());
    run(&mut editor, Vec::new());
    let editor_focus = editor.editor_widget_id.expect("editor widget id");
    let focused = ctx.memory(|memory| memory.focused());
    assert!(focused.is_some());
    assert_ne!(focused, Some(editor_focus));
    run(&mut editor, vec![Event::Text("problems".to_owned())]);
    assert_eq!(editor.commands.query, "problems");
    assert_eq!(editor.lines, ["first"]);
}

#[test]
fn switching_tabs_isolates_syntax_cache_and_large_document_state() {
    let mut editor = EditorApp::new(
        Some(PathBuf::from("first.rs")),
        "fn first() {}\n".to_owned(),
        String::new(),
    );
    let first_id = editor.tabs.active().recovery_name.clone();
    editor.syntax_spans = vec![Vec::new()];
    editor.function_folds = vec![FunctionFold { start: 0, end: 0 }];
    editor.syntax_dirty = false;
    editor.large_document_mode = true;

    editor.new_tab();
    let second_id = editor.tabs.active().recovery_name.clone();
    assert_ne!(first_id, second_id);
    assert!(editor.syntax_spans.is_empty());
    assert!(editor.function_folds.is_empty());
    assert!(editor.syntax_dirty);
    assert!(!editor.large_document_mode);
    assert!(editor.tab_syntax.contains_key(&first_id));

    editor.syntax_spans = vec![Vec::new(); 3];
    editor.function_folds = vec![FunctionFold { start: 0, end: 2 }];
    editor.syntax_dirty = false;
    editor.large_document_mode = true;

    assert!(editor.switch_active_tab(0));
    assert_eq!(editor.syntax_spans.len(), 1);
    assert_eq!(editor.function_folds, vec![FunctionFold { start: 0, end: 0 }]);
    assert!(!editor.syntax_dirty);
    assert!(editor.large_document_mode);
    assert!(!editor.tab_syntax.contains_key(&first_id));
    assert!(editor.tab_syntax.contains_key(&second_id));

    assert!(editor.switch_active_tab(1));
    assert_eq!(editor.syntax_spans.len(), 3);
    assert_eq!(editor.function_folds, vec![FunctionFold { start: 0, end: 2 }]);
    assert!(!editor.syntax_dirty);
    assert!(editor.large_document_mode);
}

#[test]
fn workspace_folder_changes_close_outside_tabs_without_losing_syntax_state_or_split() {
    let base = std::env::temp_dir().join(format!(
        "tt-workspace-polish-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let root1 = base.join("root1");
    let root2 = base.join("root2");
    fs::create_dir_all(&root1).unwrap();
    fs::create_dir_all(&root2).unwrap();
    let a = root1.join("a.txt");
    let b = root1.join("b.txt");
    let out1 = root2.join("out1.txt");
    let out2 = root2.join("out2.txt");
    for path in [&a, &b, &out1, &out2] {
        fs::write(path, "fn sample() {}\n").unwrap();
    }
    let canonical_a = fs::canonicalize(&a).unwrap();
    let canonical_b = fs::canonicalize(&b).unwrap();
    let canonical_root2 = fs::canonicalize(&root2).unwrap();
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.open_workspace_path(root1.clone());

    editor.open_path(a.clone());
    let a_id = editor.tabs.active().recovery_name.clone();
    editor.syntax_spans = vec![Vec::new()];
    editor.function_folds = vec![FunctionFold { start: 0, end: 0 }];
    editor.syntax_dirty = false;
    editor.large_document_mode = true;

    editor.open_path(b.clone());
    let b_id = editor.tabs.active().recovery_name.clone();
    editor.syntax_spans = vec![Vec::new(); 2];
    editor.function_folds = vec![FunctionFold { start: 0, end: 1 }];
    editor.syntax_dirty = false;
    editor.large_document_mode = false;

    editor.open_path(out1.clone());
    let out1_id = editor.tabs.active().recovery_name.clone();
    editor.syntax_spans = vec![Vec::new(); 3];
    editor.function_folds = vec![FunctionFold { start: 0, end: 2 }];
    editor.syntax_dirty = false;
    editor.large_document_mode = true;

    editor.open_path(out2.clone());
    let out2_id = editor.tabs.active().recovery_name.clone();
    editor.syntax_spans = vec![Vec::new(); 4];
    editor.function_folds = vec![FunctionFold { start: 0, end: 3 }];
    editor.syntax_dirty = false;
    editor.large_document_mode = true;

    editor.add_workspace_folder_path(root2.clone());
    assert_eq!(editor.workspace.roots().len(), 2);
    assert_eq!(editor.tabs.len(), 4);
    editor.add_workspace_folder_path(root2.clone());
    assert!(editor.status.contains("already in the workspace"));
    assert_eq!(editor.workspace.roots().len(), 2);

    editor.split = Some(split::SplitState {
        left: a_id.clone(),
        right: out2_id.clone(),
        active_left: false,
        vertical: false,
        minimized_left: false,
        minimized_right: false,
        maximized_left: false,
        maximized_right: false,
    });
    editor.remove_workspace_folder(&canonical_root2);

    assert_eq!(editor.workspace.roots().len(), 1);
    assert_eq!(editor.tabs.len(), 2);
    assert_eq!(editor.file.as_deref(), Some(canonical_b.as_path()));
    assert_eq!(editor.tabs.active().recovery_name, b_id);
    assert_eq!(editor.syntax_spans.len(), 2);
    assert_eq!(editor.function_folds, vec![FunctionFold { start: 0, end: 1 }]);
    assert!(!editor.syntax_dirty);
    assert!(!editor.large_document_mode);
    assert!(!editor.tab_syntax.contains_key(&out1_id));
    assert!(!editor.tab_syntax.contains_key(&out2_id));
    assert!(!editor.tab_syntax.contains_key(&b_id));
    let stored_a = editor.tab_syntax.get(&a_id).expect("inactive tab keeps state");
    assert_eq!(stored_a.folds, vec![FunctionFold { start: 0, end: 0 }]);
    assert_eq!(stored_a.spans.len(), 1);
    assert!(stored_a.large);
    assert!(!stored_a.dirty);
    let split = editor.split.as_ref().expect("split survives tab cleanup");
    assert_eq!(split.left, a_id);
    assert_eq!(split.right, b_id);
    assert!(editor.tabs.iter().all(|(_, document)| {
        document.file.as_deref() == Some(canonical_a.as_path())
            || document.file.as_deref() == Some(canonical_b.as_path())
    }));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn quick_open_cancel_clears_split_picker_flow() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.quick_open_open = true;
    editor.split_picker_pending = true;
    editor.quick_open_query = "main".to_owned();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            events: vec![key_event(Key::Escape, egui::Modifiers::NONE)],
            ..Default::default()
        },
        |ui| editor.show_quick_open(ui.ctx()),
    );
    output.textures_delta.clear();

    assert!(!editor.quick_open_open);
    assert!(!editor.split_picker_pending);
}

#[test]
fn terminal_file_requests_open_canonical_path_and_jump_to_location() {
    let directory = std::env::temp_dir().join(format!(
        "tt-terminal-open-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let subdir = directory.join("sub");
    fs::create_dir_all(&subdir).unwrap();
    let file = directory.join("target.txt");
    fs::write(&file, "first\nsecond\nthird\n").unwrap();
    let canonical = fs::canonicalize(&file).unwrap();
    let noncanonical = subdir.join("..").join("target.txt");
    let mut editor = EditorApp::new(None, "untitled".to_owned(), String::new());

    editor.handle_terminal_open_request(terminal::TerminalOpenRequest::File {
        path: noncanonical.clone(),
        line: Some(3),
        col: Some(2),
    });

    assert_eq!(editor.file.as_deref(), Some(canonical.as_path()));
    assert_eq!(editor.row, 2);
    assert_eq!(editor.col, 1);
    assert_eq!(editor.status, format!("Opened {}:3:2", noncanonical.display()));
    assert!(editor.selection_anchor.is_none());
    assert!(editor.cursor_follow_pending);
    assert!(editor.editor_focus_pending);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn welcome_completion_saves_base_config_without_workspace_overrides() {
    let base = std::env::temp_dir().join(format!(
        "tt-welcome-save-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let root = base.join("root");
    let config_dir = base.join("config");
    fs::create_dir_all(root.join(".nova")).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        settings::workspace_settings_path(&root),
        r#"{"font_size":22.0,"format_on_save":true}"#,
    )
    .unwrap();
    let mut base_config = EditorConfig::default();
    base_config.font_size = 13.0;
    base_config.format_on_save = false;
    base_config.onboarding_complete = false;
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        base_config,
        Some(config_dir.clone()),
    );
    editor.open_workspace_path(root.clone());
    editor.welcome_open = true;
    assert_eq!(editor.config.font_size, 22.0);
    assert!(editor.config.format_on_save);

    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            events: vec![key_event(Key::Escape, egui::Modifiers::NONE)],
            ..Default::default()
        },
        |ui| editor.show_welcome(ui.ctx()),
    );
    output.textures_delta.clear();

    assert!(!editor.welcome_open);
    let saved = load_editor_config(&config_dir).unwrap();
    assert_eq!(saved.font_size, 13.0);
    assert!(!saved.format_on_save);
    assert!(saved.onboarding_complete);
    assert_eq!(editor.config.font_size, 22.0);
    assert!(editor.config.format_on_save);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn ai_provider_change_saves_base_config_without_workspace_overrides() {
    let base = std::env::temp_dir().join(format!(
        "tt-provider-save-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let root = base.join("root");
    let config_dir = base.join("config");
    fs::create_dir_all(root.join(".nova")).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        settings::workspace_settings_path(&root),
        r#"{"font_size":22.0,"indent_size":2,"format_on_save":false}"#,
    )
    .unwrap();
    let mut base_config = EditorConfig::default();
    base_config.font_size = 13.0;
    base_config.indent_size = 4;
    base_config.format_on_save = true;
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        base_config,
        Some(config_dir.clone()),
    );
    editor.open_workspace_path(root.clone());
    assert_eq!(editor.config.font_size, 22.0);
    assert_eq!(editor.config.indent_size, 2);
    assert!(!editor.config.format_on_save);

    editor.select_ai_provider(settings::AiProvider::Qoder);

    assert_eq!(editor.config.ai.provider, settings::AiProvider::Qoder);
    assert_eq!(editor.base_config.ai.provider, settings::AiProvider::Qoder);
    let saved = load_editor_config(&config_dir).unwrap();
    assert_eq!(saved.ai.provider, settings::AiProvider::Qoder);
    assert_eq!(saved.ai.command, "qoder");
    assert_eq!(saved.font_size, 13.0);
    assert_eq!(saved.indent_size, 4);
    assert!(saved.format_on_save);
    assert_eq!(editor.config.font_size, 22.0);
    fs::remove_dir_all(base).unwrap();
}


#[test]
fn row_inlay_hints_convert_utf16_columns_pad_and_sort() {
    let lines = vec!["a😀b".to_owned()];
    let hints = vec![
        lsp::InlayHint {
            line: 0,
            character: 4,
            label: ": i32".to_owned(),
            kind: 0,
            padding_left: false,
            padding_right: false,
        },
        lsp::InlayHint {
            line: 0,
            character: 1,
            label: "T".to_owned(),
            kind: 0,
            padding_left: true,
            padding_right: true,
        },
        lsp::InlayHint {
            line: 1,
            character: 0,
            label: "ignored".to_owned(),
            kind: 0,
            padding_left: false,
            padding_right: false,
        },
    ];

    let converted = row_inlay_hints(&hints, &lines, 0);

    assert_eq!(
        converted,
        vec![(1, " T ".to_owned()), (3, ": i32".to_owned())]
    );
    assert_eq!(inlay_shift_before(&converted, 0), 0);
    assert_eq!(inlay_shift_before(&converted, 1), 0);
    assert_eq!(inlay_shift_before(&converted, 2), 3);
    assert_eq!(inlay_shift_before(&converted, usize::MAX), 8);
}

#[test]
fn pointer_mapping_accounts_for_inline_inlay_hint_width() {
    let mut editor = EditorApp::new(None, "values".to_owned(), String::new());
    editor.config.inlay_hints = true;
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 240.0));
    let code_left = editor.editor_code_left_offset();
    let pointer_at = |columns: f32| {
        Pos2::new(
            code_left + CHAR_WIDTH * columns + 0.1,
            12.0 + LINE_HEIGHT * 0.5,
        )
    };

    assert_eq!(
        editor.cursor_from_pointer(pointer_at(6.0), rect),
        CursorPosition { row: 0, col: 6 }
    );
    editor.lsp.set_inlay_hints_for_test(vec![lsp::InlayHint {
        line: 0,
        character: 4,
        label: "X".to_owned(),
        kind: 0,
        padding_left: false,
        padding_right: false,
    }]);
    assert_eq!(
        editor.cursor_from_pointer(pointer_at(4.5), rect),
        CursorPosition { row: 0, col: 4 }
    );
    assert_eq!(
        editor.cursor_from_pointer(pointer_at(6.0), rect),
        CursorPosition { row: 0, col: 5 }
    );
}

#[test]
fn editor_paints_inline_inlay_hints_between_characters() {
    let mut editor = EditorApp::new(None, "let value = 1;".to_owned(), String::new());
    editor.config.inlay_hints = true;
    editor.lsp.set_inlay_hints_for_test(vec![lsp::InlayHint {
        line: 0,
        character: 9,
        label: ": i32".to_owned(),
        kind: 0,
        padding_left: false,
        padding_right: false,
    }]);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.paint_editor(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 100.0)),
            &ctx,
        );
    });
    output.textures_delta.clear();
    let hint = output.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.job.text == ": i32" => Some(text.pos),
        _ => None,
    });
    let hint_pos = hint.expect("inlay hint text was not painted");
    assert!(hint_pos.x >= editor.editor_code_left_offset() + 9.0 * CHAR_WIDTH - 1.0);
    assert!(hint_pos.x <= editor.editor_code_left_offset() + 10.0 * CHAR_WIDTH);
}

#[test]
fn ctrl_home_and_ctrl_end_jump_to_document_bounds_and_extend_selection() {
    let mut editor = EditorApp::new(
        None,
        "first\nsecond\nthird".to_owned(),
        String::new(),
    );
    editor.mode = Mode::Insert;
    editor.row = 1;
    editor.col = 3;
    let ctx = egui::Context::default();
    let ctrl = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };

    editor.handle_key(Key::End, ctrl, &ctx);
    assert_eq!(editor.row, 2);
    assert_eq!(editor.col, 5);

    editor.handle_key(
        Key::Home,
        egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        &ctx,
    );
    assert_eq!((editor.row, editor.col), (0, 0));
    assert_eq!(
        editor.selection_anchor,
        Some(CursorPosition { row: 2, col: 5 })
    );
}

#[test]
fn ctrl_home_and_ctrl_end_normalize_vim_normal_cursor() {
    let mut editor = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    editor.mode = Mode::Normal;
    editor.row = 0;
    editor.col = 2;
    let ctx = egui::Context::default();
    let ctrl = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };

    editor.handle_key(Key::End, ctrl, &ctx);
    assert_eq!((editor.row, editor.col), (1, 5));

    editor.handle_key(Key::Home, ctrl, &ctx);
    assert_eq!((editor.row, editor.col), (0, 0));
}


#[test]
fn quick_open_auto_focus_survives_scan_label_disappearing() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.quick_open_open = true;
    editor.quick_open_focus_pending = true;
    editor.quick_open_job = Some(pickers::SearchJob::pending_for_test());
    let ctx = egui::Context::default();
    let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen_rect),
            ..Default::default()
        },
        |ui| editor.show_quick_open(ui.ctx()),
    );
    output.textures_delta.clear();
    assert!(ctx.memory(|memory| memory.focused().is_some()));
    editor.quick_open_job = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen_rect),
            events: vec![Event::Text("util".into())],
            ..Default::default()
        },
        |ui| editor.show_quick_open(ui.ctx()),
    );
    output.textures_delta.clear();
    assert_eq!(editor.quick_open_query, "util");
}
