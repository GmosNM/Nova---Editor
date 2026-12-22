use super::editing_tools::{
    CaseTransform, apply_case_transform, convert_line_indentation,
};
use super::layout::declaration_scopes;
use super::snippets::{SnippetContext, SnippetTemplate, expand_snippet};
use super::*;

fn select_chars(
    editor: &mut EditorApp,
    start: CursorPosition,
    end: CursorPosition,
) {
    editor.selection_anchor = Some(start);
    editor.row = end.row;
    editor.col = end.col;
}

fn select_lines(editor: &mut EditorApp, start: usize, end: usize) {
    editor.mode = Mode::VisualLine;
    editor.selection_anchor = Some(CursorPosition { row: start, col: 0 });
    editor.row = end;
    editor.col = 0;
}

#[test]
fn smart_selection_expands_from_word_to_document_and_shrinks_back() {
    let mut editor = EditorApp::new(
        None,
        "let value = call(\"hello world\", 42);\nnext();".to_owned(),
        String::new(),
    );
    editor.row = 0;
    editor.col = 20;
    editor.expand_selection();
    assert_eq!(editor.selected_text().as_deref(), Some("hello"));
    editor.expand_selection();
    assert_eq!(editor.selected_text().as_deref(), Some("hello world"));
    editor.expand_selection();
    assert_eq!(editor.selected_text().as_deref(), Some("\"hello world\""));
    editor.expand_selection();
    assert_eq!(
        editor.selected_text().as_deref(),
        Some("\"hello world\", 42")
    );
    editor.expand_selection();
    assert_eq!(
        editor.selected_text().as_deref(),
        Some("(\"hello world\", 42)")
    );
    editor.expand_selection();
    assert_eq!(
        editor.selected_text().as_deref(),
        Some("let value = call(\"hello world\", 42);")
    );
    editor.expand_selection();
    assert_eq!(
        editor.selected_text().as_deref(),
        Some("let value = call(\"hello world\", 42);\nnext();")
    );
    editor.shrink_selection();
    assert_eq!(
        editor.selected_text().as_deref(),
        Some("let value = call(\"hello world\", 42);")
    );
    editor.shrink_selection();
    assert_eq!(
        editor.selected_text().as_deref(),
        Some("(\"hello world\", 42)")
    );
    editor.shrink_selection();
    assert_eq!(
        editor.selected_text().as_deref(),
        Some("\"hello world\", 42")
    );

    let ctx = egui::Context::default();
    let mods = egui::Modifiers {
        shift: true,
        alt: true,
        ..Default::default()
    };
    let mut shortcut = EditorApp::new(None, "alpha beta".to_owned(), String::new());
    shortcut.row = 0;
    shortcut.col = 7;
    shortcut.handle_key(Key::ArrowRight, mods, &ctx);
    assert_eq!(shortcut.selected_text().as_deref(), Some("beta"));
    shortcut.handle_key(Key::ArrowLeft, mods, &ctx);
    assert_eq!(shortcut.selection_range(), None);
    assert_eq!((shortcut.row, shortcut.col), (0, 7));
}

#[test]
fn add_next_occurrence_and_select_all_occurrences_edit_every_match() {
    let ctx = egui::Context::default();
    let ctrl_d = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };
    let mut editor = EditorApp::new(None, "foo bar foo baz foo".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 0;
    editor.handle_key(Key::D, ctrl_d, &ctx);
    assert_eq!(editor.selected_text().as_deref(), Some("foo"));
    editor.handle_key(Key::D, ctrl_d, &ctx);
    assert_eq!(editor.selected_text().as_deref(), Some("foo\nfoo"));
    editor.handle_key(Key::D, ctrl_d, &ctx);
    assert_eq!(editor.selected_text().as_deref(), Some("foo\nfoo\nfoo"));
    editor.handle_key(Key::D, ctrl_d, &ctx);
    assert_eq!(editor.status, "No more occurrences");
    editor.insert_text("qux");
    assert_eq!(editor.lines, ["qux bar qux baz qux"]);
    editor.undo();
    assert_eq!(editor.lines, ["foo bar foo baz foo"]);

    let mut all = EditorApp::new(
        None,
        "alpha beta alpha gamma alpha".to_owned(),
        String::new(),
    );
    all.mode = Mode::Insert;
    all.row = 0;
    all.col = 14;
    all.select_all_occurrences();
    assert_eq!(all.selection_range(), Some((CursorPosition { row: 0, col: 11 }, CursorPosition { row: 0, col: 16 })));
    assert_eq!(
        all.extra_selections,
        vec![
            (CursorPosition { row: 0, col: 0 }, CursorPosition { row: 0, col: 5 }),
            (CursorPosition { row: 0, col: 23 }, CursorPosition { row: 0, col: 28 }),
        ]
    );
    all.insert_text("ALPHA");
    assert_eq!(all.lines, ["ALPHA beta ALPHA gamma ALPHA"]);

    let mut across_lines = EditorApp::new(
        None,
        "one two\none\nthree one".to_owned(),
        String::new(),
    );
    across_lines.row = 1;
    across_lines.col = 1;
    across_lines.select_all_occurrences();
    assert_eq!(across_lines.selected_text().as_deref(), Some("one\none\none"));
    across_lines.cut_selection();
    assert_eq!(across_lines.lines, [" two", "", "three "]);
}

#[test]
fn box_selection_selects_columns_and_edits_every_row() {
    let mut editor = EditorApp::new(None, "abcd\nefgh\nijkl".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 1;
    editor.begin_box_selection();
    editor.extend_box_selection_to(CursorPosition { row: 2, col: 3 });
    assert_eq!(
        editor.box_selection_ranges(),
        vec![
            (CursorPosition { row: 0, col: 1 }, CursorPosition { row: 0, col: 3 }),
            (CursorPosition { row: 1, col: 1 }, CursorPosition { row: 1, col: 3 }),
            (CursorPosition { row: 2, col: 1 }, CursorPosition { row: 2, col: 3 }),
        ]
    );
    assert_eq!(editor.selected_text().as_deref(), Some("bc\nfg\njk"));
    editor.insert_text("X");
    assert!(editor.box_selection.is_none());
    assert_eq!(editor.lines, ["aXd", "eXh", "iXl"]);
    editor.undo();
    assert_eq!(editor.lines, ["abcd", "efgh", "ijkl"]);

    let mut keyboard = EditorApp::new(None, "abcd\nefgh\nijkl".to_owned(), String::new());
    keyboard.mode = Mode::Normal;
    keyboard.row = 0;
    keyboard.col = 2;
    let ctx = egui::Context::default();
    let mods = egui::Modifiers {
        shift: true,
        alt: true,
        ..Default::default()
    };
    keyboard.handle_key(Key::ArrowDown, mods, &ctx);
    keyboard.handle_key(Key::ArrowDown, mods, &ctx);
    let box_sel = keyboard.box_selection.as_ref().unwrap();
    assert_eq!(box_sel.anchor, CursorPosition { row: 0, col: 2 });
    assert_eq!(box_sel.cursor, CursorPosition { row: 2, col: 2 });
    keyboard.handle_key(Key::ArrowRight, mods, &ctx);
    keyboard.handle_key(Key::Escape, egui::Modifiers::NONE, &ctx);
    assert!(keyboard.box_selection.is_none());
}

#[test]
fn snippet_parser_expands_placeholders_choices_variables_and_escapes() {
    let expansion = expand_snippet(
        "let ${1:value} = ${2|one,two|};\n// ${3:line} $TM_FILENAME_BASE $TM_FILENAME $TM_SELECTED_TEXT \\$ \\\\\n$0",
        &SnippetContext {
            file_name: "demo.rs",
            selected_text: "picked",
            indent: "",
        },
    );
    assert_eq!(
        expansion.text,
        "let value = one;\n// line demo demo.rs picked $ \\\n"
    );
    assert_eq!(
        expansion
            .stops
            .iter()
            .map(|stop| (stop.index, stop.start, stop.end))
            .collect::<Vec<_>>(),
        vec![
            (
                1,
                CursorPosition { row: 0, col: 4 },
                CursorPosition { row: 0, col: 9 }
            ),
            (
                2,
                CursorPosition { row: 0, col: 12 },
                CursorPosition { row: 0, col: 15 }
            ),
            (
                3,
                CursorPosition { row: 1, col: 3 },
                CursorPosition { row: 1, col: 7 }
            ),
            (
                0,
                CursorPosition { row: 2, col: 0 },
                CursorPosition { row: 2, col: 0 }
            ),
        ]
    );

    let indented = expand_snippet(
        "start\n${1:nested}",
        &SnippetContext {
            file_name: "a.py",
            selected_text: "",
            indent: "  ",
        },
    );
    assert_eq!(indented.text, "start\n  nested");
    assert_eq!(
        indented.stops[0].start,
        CursorPosition { row: 1, col: 2 }
    );
    assert_eq!(indented.stops[0].end, CursorPosition { row: 1, col: 8 });

    for template in SnippetTemplate::ALL {
        assert!(template.label().starts_with("Snippet:"));
        for extension in [Some("rs"), Some("py"), Some("ts"), None] {
            let body = template.body(extension);
            assert!(!body.is_empty());
            assert!(body.contains('$'));
            let expanded = expand_snippet(
                body,
                &SnippetContext {
                    file_name: "file.rs",
                    selected_text: "",
                    indent: "",
                },
            );
            assert!(!expanded.text.contains("${"));
            assert!(expanded.stops.iter().any(|stop| stop.index == 0));
        }
    }
}

#[test]
fn snippet_insertion_typing_and_tab_navigation_update_stops() {
    let ctx = egui::Context::default();
    let mut editor = EditorApp::new(
        Some(PathBuf::from("main.rs")),
        "fn main() {\n    \n}".to_owned(),
        String::new(),
    );
    editor.mode = Mode::Insert;
    editor.row = 1;
    editor.col = 4;
    assert!(editor.insert_snippet_template(SnippetTemplate::Function));
    assert_eq!(editor.active_snippet.as_ref().map(|snippet| snippet.current), Some(0));
    assert_eq!(editor.selected_text().as_deref(), Some("name"));
    assert!(editor.lines[1].starts_with("    fn name(args) {"));
    editor.insert_text("run");
    assert!(editor.lines[1].contains("fn run(args) {"));

    editor.handle_key(Key::Tab, egui::Modifiers::NONE, &ctx);
    assert_eq!(editor.selected_text().as_deref(), Some("args"));
    editor.handle_key(
        Key::Tab,
        egui::Modifiers {
            shift: true,
            ..Default::default()
        },
        &ctx,
    );
    assert_eq!(editor.selected_text().as_deref(), Some("run"));
    editor.handle_key(Key::Tab, egui::Modifiers::NONE, &ctx);
    assert_eq!(editor.selected_text().as_deref(), Some("args"));
    editor.handle_key(Key::Tab, egui::Modifiers::NONE, &ctx);
    assert_eq!(editor.selected_text(), None);
    assert!(editor.active_snippet.is_some());
    editor.handle_key(Key::Tab, egui::Modifiers::NONE, &ctx);
    assert!(editor.active_snippet.is_none());
    assert_eq!(editor.status, "Snippet finished");

    let mut cancelled = EditorApp::new(None, String::new(), String::new());
    cancelled.mode = Mode::Insert;
    assert!(cancelled.insert_snippet("value = ${1:thing};$0"));
    assert!(cancelled.active_snippet.is_some());
    cancelled.handle_key(Key::Escape, egui::Modifiers::NONE, &ctx);
    assert!(cancelled.active_snippet.is_none());
}

#[test]
fn line_tools_sort_deduplicate_trim_join_and_split() {
    let mut editor = EditorApp::new(
        None,
        "b  \na\nb  \n c\na".to_owned(),
        String::new(),
    );
    select_lines(&mut editor, 0, 4);
    editor.sort_selected_lines(false);
    assert_eq!(editor.lines, [" c", "a", "a", "b  ", "b  "]);
    editor.undo();
    assert_eq!(editor.lines, ["b  ", "a", "b  ", " c", "a"]);
    select_lines(&mut editor, 0, 4);
    editor.sort_selected_lines(true);
    assert_eq!(editor.lines, ["b  ", "b  ", "a", "a", " c"]);
    editor.undo();
    select_lines(&mut editor, 0, 4);
    editor.deduplicate_selected_lines();
    assert_eq!(editor.lines, ["b  ", "a", " c"]);
    assert_eq!(editor.status, "Removed 2 duplicate lines");
    assert!(!editor.undo.is_empty());
    editor.undo();

    let mut trim = EditorApp::new(None, "  a  \n b \n".to_owned(), String::new());
    select_lines(&mut trim, 0, 1);
    trim.trim_selected_lines(false);
    assert_eq!(trim.lines, ["  a", " b", ""]);
    trim.undo();
    select_lines(&mut trim, 0, 1);
    trim.trim_selected_lines(true);
    assert_eq!(trim.lines, ["a", "b", ""]);

    let mut join = EditorApp::new(None, "foo\n  bar\n\nbaz".to_owned(), String::new());
    select_lines(&mut join, 0, 3);
    join.join_selected_lines();
    assert_eq!(join.lines, ["foo bar baz"]);
    join.undo();
    join.mode = Mode::Normal;
    join.selection_anchor = None;
    join.row = 0;
    join.col = 1;
    join.join_selected_lines();
    assert_eq!(join.lines, ["foo bar", "", "baz"]);

    let mut split = EditorApp::new(
        None,
        "  one, two, three\nfour; five; six".to_owned(),
        String::new(),
    );
    select_lines(&mut split, 0, 1);
    split.split_selected_lines();
    assert_eq!(
        split.lines,
        [
            "  one", "  two", "  three", "four", "five", "six"
        ]
    );
}

#[test]
fn indentation_and_line_ending_conversion_work() {
    assert_eq!(convert_line_indentation("    x", true, 4), "\tx");
    assert_eq!(convert_line_indentation("\tx", false, 4), "    x");
    assert_eq!(convert_line_indentation("\t  x", true, 4), "\t  x");
    assert_eq!(convert_line_indentation("    x", false, 4), "    x");

    let mut editor = EditorApp::new(None, "    a\n    b\n".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.selection_anchor = Some(CursorPosition { row: 0, col: 0 });
    editor.row = 1;
    editor.col = 5;
    editor.convert_indentation(true);
    assert_eq!(editor.lines, ["\ta", "\tb", ""]);
    assert_eq!(editor.col, 2);
    editor.undo();
    assert_eq!(editor.lines, ["    a", "    b", ""]);

    let mut lines = EditorApp::new(None, "a\r\nb\r\n".to_owned(), String::new());
    assert_eq!(lines.line_ending, LineEnding::CrLf);
    lines.set_line_ending(LineEnding::Lf);
    assert_eq!(lines.line_ending, LineEnding::Lf);
    assert_eq!(lines.to_text(), "a\nb\n");
    assert_eq!(lines.status, "Converted line endings to LF");
    lines.set_line_ending(LineEnding::Lf);
    assert_eq!(lines.status, "Line endings are already LF");
    lines.set_line_ending(LineEnding::CrLf);
    assert_eq!(lines.to_text(), "a\r\nb\r\n");
}

#[test]
fn case_transforms_cover_all_styles_and_multi_selection() {
    assert_eq!(apply_case_transform("helloWorld", CaseTransform::Snake), "hello_world");
    assert_eq!(apply_case_transform("HTTPResponse", CaseTransform::Snake), "http_response");
    assert_eq!(apply_case_transform("hello_world", CaseTransform::Constant), "HELLO_WORLD");
    assert_eq!(apply_case_transform("hello_world", CaseTransform::Kebab), "hello-world");
    assert_eq!(apply_case_transform("hello_world", CaseTransform::Camel), "helloWorld");
    assert_eq!(apply_case_transform("hello_world", CaseTransform::Pascal), "HelloWorld");
    assert_eq!(apply_case_transform("Hello World", CaseTransform::Title), "Hello World");
    assert_eq!(apply_case_transform("AbC d", CaseTransform::Upper), "ABC D");
    assert_eq!(apply_case_transform("AbC d", CaseTransform::Lower), "abc d");
    assert_eq!(apply_case_transform("AbC d", CaseTransform::Toggle), "aBc D");
    assert_eq!(apply_case_transform("one\ntwo", CaseTransform::Snake), "one\ntwo");
    assert_eq!(CaseTransform::ALL.len(), 9);
    for (label, _) in CaseTransform::ALL {
        assert!(!label.is_empty());
    }

    let mut editor = EditorApp::new(None, "foo_bar foo_bar".to_owned(), String::new());
    editor.mode = Mode::Insert;
    select_chars(
        &mut editor,
        CursorPosition { row: 0, col: 0 },
        CursorPosition { row: 0, col: 7 },
    );
    editor.add_next_occurrence();
    assert_eq!(editor.selected_text().as_deref(), Some("foo_bar\nfoo_bar"));
    editor.transform_case(CaseTransform::Camel);
    assert_eq!(editor.lines, ["fooBar fooBar"]);
    assert_eq!(editor.selected_text().as_deref(), Some("fooBar\nfooBar"));
}

#[test]
fn comment_metadata_and_line_and_block_comments() {
    let profiles = EditorApp::new(None, String::new(), String::new());
    let rust = profiles.comment_metadata_for_path(Some(Path::new("src/main.rs")));
    assert_eq!(
        (rust.language.as_str(), rust.line.as_deref(), rust.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        ("Rust", Some("//"), Some(("/*", "*/")))
    );
    let python = profiles.comment_metadata_for_path(Some(Path::new("script.py")));
    assert_eq!(
        (python.line.as_deref(), python.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        (Some("#"), None)
    );
    let html = profiles.comment_metadata_for_path(Some(Path::new("index.html")));
    assert_eq!(
        (html.line.as_deref(), html.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        (None, Some(("<!--", "-->")))
    );
    let sql = profiles.comment_metadata_for_path(Some(Path::new("query.sql")));
    assert_eq!(
        (sql.line.as_deref(), sql.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        (Some("--"), Some(("/*", "*/")))
    );
    let lua = profiles.comment_metadata_for_path(Some(Path::new("init.lua")));
    assert_eq!(
        (lua.line.as_deref(), lua.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        (Some("--"), Some(("--[[", "]]")))
    );
    let json = profiles.comment_metadata_for_path(Some(Path::new("data.json")));
    assert_eq!(
        (json.line.as_deref(), json.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        (None, Some(("/*", "*/")))
    );
    let default = profiles.comment_metadata_for_path(None);
    assert_eq!(
        (default.line.as_deref(), default.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        (Some("//"), Some(("/*", "*/")))
    );

    let mut python_editor = EditorApp::new(
        Some(PathBuf::from("script.py")),
        "value = 1\nvalue = 2".to_owned(),
        String::new(),
    );
    select_lines(&mut python_editor, 0, 1);
    python_editor.toggle_comment();
    assert_eq!(python_editor.lines, ["# value = 1", "# value = 2"]);
    assert!(python_editor.status.contains("(#)"));
    python_editor.toggle_comment();
    assert_eq!(python_editor.lines, ["value = 1", "value = 2"]);

    let mut markup = EditorApp::new(
        Some(PathBuf::from("index.html")),
        "<div>hi</div>".to_owned(),
        String::new(),
    );
    markup.toggle_comment();
    assert_eq!(markup.lines, ["<div>hi</div>"]);
    assert!(markup.status.contains("no line comment"));
    select_chars(
        &mut markup,
        CursorPosition { row: 0, col: 5 },
        CursorPosition { row: 0, col: 7 },
    );
    markup.toggle_block_comment();
    assert_eq!(markup.lines, ["<div><!-- hi --></div>"]);
    assert_eq!(markup.selected_text().as_deref(), Some("hi"));
    markup.toggle_block_comment();
    assert_eq!(markup.lines, ["<div>hi</div>"]);
    assert_eq!(markup.selected_text().as_deref(), Some("hi"));

    let mut rust_editor = EditorApp::new(
        Some(PathBuf::from("main.rs")),
        "  hello  ".to_owned(),
        String::new(),
    );
    rust_editor.row = 0;
    rust_editor.col = 3;
    rust_editor.toggle_block_comment();
    assert_eq!(rust_editor.lines, ["  /* hello */  "]);
    assert_eq!(rust_editor.selected_text().as_deref(), Some("hello"));
    rust_editor.toggle_block_comment();
    assert_eq!(rust_editor.lines, ["  hello  "]);
    assert_eq!(rust_editor.selected_text().as_deref(), Some("hello"));

    let mut wrapped = EditorApp::new(
        Some(PathBuf::from("main.rs")),
        "/* hello */".to_owned(),
        String::new(),
    );
    wrapped.mode = Mode::Insert;
    select_chars(
        &mut wrapped,
        CursorPosition { row: 0, col: 0 },
        CursorPosition { row: 0, col: 11 },
    );
    wrapped.toggle_block_comment();
    assert_eq!(wrapped.lines, ["hello"]);
    assert_eq!(wrapped.selected_text().as_deref(), Some("hello"));
}

#[test]
fn editor_appearance_settings_minimap_sticky_scroll_and_scopes() {
    let defaults: EditorConfig = serde_json::from_str("{}").unwrap();
    assert!(defaults.breadcrumbs);
    assert!(defaults.indent_guides);
    assert!(defaults.minimap);
    assert!(defaults.sticky_scroll);
    assert!(defaults.smooth_scroll);
    assert!(defaults.smooth_caret);
    assert!(defaults.cursor_blink);
    assert!(!defaults.reduced_motion);
    assert_eq!(defaults.cursor_style, settings::CursorStyle::Block);
    let encoded = serde_json::to_string(&defaults).unwrap();
    let decoded: EditorConfig = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.cursor_style, settings::CursorStyle::Block);
    assert_eq!(settings::CursorStyle::Line.label(), "Line");
    assert_eq!(settings::CursorStyle::Underline.label(), "Underline");

    let content = format!(
        "impl Demo {{\n    fn first() {{\n        let x = 1;\n    }}\n}}\nfn top() {{}}\n{}",
        "line\n".repeat(30)
    );
    let mut editor = EditorApp::new(Some(PathBuf::from("main.rs")), content, String::new());
    let scopes = declaration_scopes(&editor.lines, 2);
    assert_eq!(
        scopes
            .iter()
            .map(|scope| (scope.row, scope.label.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "impl Demo"), (1, "fn first()")]
    );

    assert_eq!(editor.editor_minimap_width(MINIMAP_MIN_VIEWPORT), MINIMAP_WIDTH);
    assert_eq!(editor.editor_minimap_width(MINIMAP_MIN_VIEWPORT - 1.0), 0.0);
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
    let minimap = editor.editor_minimap_rect(rect).unwrap();
    assert_eq!(minimap.width(), MINIMAP_WIDTH);
    assert_eq!(minimap.right(), rect.right());
    editor.config.minimap = false;
    assert!(editor.editor_minimap_rect(rect).is_none());
    editor.config.minimap = true;

    editor.function_folds = vec![FunctionFold { start: 1, end: 3 }];
    let wrapped = editor.wrapped_lines(rect.width());
    assert_eq!(editor.editor_sticky_rows(&wrapped, 0), Vec::<usize>::new());
    assert_eq!(editor.editor_sticky_rows(&wrapped, 2), vec![1]);
    editor.config.sticky_scroll = false;
    assert!(editor.editor_sticky_rows(&wrapped, 2).is_empty());
    editor.config.sticky_scroll = true;
    editor.scroll_row = 2;
    editor.display_scroll_row = 2.0;
    let content_top = editor.editor_content_top(rect, &wrapped);
    assert_eq!(content_top, rect.top() + 12.0 + editor.editor_line_height());
    assert_eq!(
        editor.visual_row_at_y(
            content_top,
            content_top,
            editor.editor_line_height(),
            wrapped.len()
        ),
        Some(2)
    );

    editor.config.smooth_scroll = false;
    editor.scroll_row = 0;
    editor.display_scroll_row = 0.0;
    editor.scroll_by_wheel(-editor.editor_line_height() * 2.0, 600.0, 800.0);
    assert!(editor.scroll_row > 0);
    assert_eq!(editor.display_scroll_row, editor.scroll_row as f32);
    editor.config.smooth_scroll = true;
    editor.config.reduced_motion = true;
    editor.display_scroll_row = 0.0;
    let ctx = egui::Context::default();
    editor.animate_scroll(&ctx);
    assert_eq!(editor.display_scroll_row, editor.scroll_row as f32);
}

#[test]
fn multi_occurrence_backspace_and_follow_up_typing_edit_all_matches() {
    let ctx = egui::Context::default();
    let ctrl_d = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };
    let mut editor = EditorApp::new(None, "cat dog cat yak cat".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 0;
    editor.handle_key(Key::D, ctrl_d, &ctx);
    editor.handle_key(Key::D, ctrl_d, &ctx);
    editor.handle_key(Key::D, ctrl_d, &ctx);
    editor.backspace();
    assert_eq!(editor.lines, [" dog  yak "]);
    assert!(editor.extra_selections.is_empty());

    let mut typed = EditorApp::new(None, "cat dog cat yak cat".to_owned(), String::new());
    typed.mode = Mode::Insert;
    typed.row = 0;
    typed.col = 0;
    typed.handle_key(Key::D, ctrl_d, &ctx);
    typed.handle_key(Key::D, ctrl_d, &ctx);
    typed.handle_key(Key::D, ctrl_d, &ctx);
    typed.insert_text("fox");
    typed.insert_text("!");
    assert_eq!(typed.lines, ["fox! dog fox! yak fox!"]);
}

#[test]
fn box_selection_cut_and_minimap_scroll_work() {
    let mut editor = EditorApp::new(None, "abc\ndef\nghi".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 1;
    editor.begin_box_selection();
    editor.extend_box_selection_to(CursorPosition { row: 1, col: 3 });
    editor.extend_box_selection_to(CursorPosition { row: 1, col: 3 });
    assert_eq!(editor.selected_text().as_deref(), Some("bc\nef"));
    let cut = editor.cut_selection();
    assert_eq!(cut.as_deref(), Some("bc\nef"));
    assert_eq!(editor.lines, ["a", "d", "ghi"]);

    let content = "line\n".repeat(200);
    let mut scrolled = EditorApp::new(None, content, String::new());
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 420.0));
    scrolled.scroll_row = 0;
    scrolled.display_scroll_row = 0.0;
    scrolled.scroll_to_minimap(rect.bottom() - 2.0, rect);
    assert!(scrolled.scroll_row > 100);
    assert_eq!(scrolled.display_scroll_row, scrolled.scroll_row as f32);
    scrolled.scroll_to_minimap(rect.top(), rect);
    assert_eq!(scrolled.scroll_row, 0);
}

#[test]
fn editor_renders_new_view_features_without_panicking() {
    let ctx = egui::Context::default();
    let text = "impl Demo {\n    fn first() {\n        let value = 42;\n        // note\n    }\n}\nfn tail() {}\n".repeat(4);
    let mut editor = EditorApp::new(Some(PathBuf::from("main.rs")), text, String::new());
    editor.function_folds = vec![FunctionFold { start: 0, end: 5 }];
    editor.scroll_row = 2;
    editor.display_scroll_row = 2.0;
    editor.mode = Mode::Insert;
    editor.row = 2;
    editor.col = 8;
    editor.extra_selections = vec![(
        CursorPosition { row: 2, col: 0 },
        CursorPosition { row: 2, col: 4 },
    )];
    editor.cursor_render_pos = None;
    for (style, reduced) in [
        (settings::CursorStyle::Block, false),
        (settings::CursorStyle::Line, false),
        (settings::CursorStyle::Underline, true),
    ] {
        editor.config.cursor_style = style;
        editor.config.reduced_motion = reduced;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::new(0.0, 0.0),
                    Vec2::new(1000.0, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                editor.show_editor(ui, &ctx);
            },
        );
        output.textures_delta.clear();
    }
    assert!(editor.config.breadcrumbs);
    assert!(editor.editor_minimap_rect(Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(1000.0, 700.0)
    ))
    .is_some());
}


fn mouse_wheel_frame(
    ctx: &egui::Context,
    editor: &mut EditorApp,
    pointer: Pos2,
    wheel_lines: Option<f32>,
    split: bool,
) {
    let mut events = vec![Event::PointerMoved(pointer)];
    if let Some(delta_y) = wheel_lines {
        events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, delta_y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::default(),
        });
    }
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(1000.0, 650.0),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            if split {
                editor.show_split_editor(ui, ctx);
            } else {
                editor.show_editor(ui, ctx);
            }
        },
    );
    output.textures_delta.clear();
}

fn append_editor_tab(editor: &mut EditorApp, name: &str, content: String, lines_count: usize) {
    editor.store_active_syntax_state();
    editor.tabs.new_tab();
    editor.load_active_syntax_state();
    editor.file = Some(PathBuf::from(name));
    editor.recovery_name = format!(
        "feature-test-{}-{}-{}.txt",
        name,
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    );
    editor.lines = content.split('\n').map(str::to_owned).collect();
    assert_eq!(editor.lines.len(), lines_count);
    editor.line_ending = LineEnding::Lf;
    editor.modified = false;
    editor.disk_content = Some(content);
    editor.row = 0;
    editor.col = 0;
    editor.scroll_row = 0;
    editor.display_scroll_row = 0.0;
    editor.wheel_scroll_remainder = 0.0;
    editor.syntax_dirty = true;
    editor.syntax_refresh_ready = None;
    editor.invalidate_wrapped_lines_cache();
}

#[test]
fn mouse_wheel_events_scroll_full_notches_and_animate_to_target() {
    let content = (0..160)
        .map(|row| format!("line {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, content, String::new());
    editor.mode = Mode::Insert;
    editor.config.breadcrumbs = false;
    let ctx = egui::Context::default();
    mouse_wheel_frame(&ctx, &mut editor, Pos2::new(300.0, 300.0), None, false);
    assert_eq!(editor.scroll_row, 0);

    mouse_wheel_frame(
        &ctx,
        &mut editor,
        Pos2::new(300.0, 300.0),
        Some(-1.0),
        false,
    );
    assert_eq!(editor.scroll_row, 3);
    assert!(editor.display_scroll_row < 3.0);
    for _ in 0..20 {
        mouse_wheel_frame(&ctx, &mut editor, Pos2::new(300.0, 300.0), None, false);
    }
    assert_eq!(editor.display_scroll_row, 3.0);

    editor.scroll_by_wheel(-2.0, 600.0, 1000.0);
    assert_eq!(editor.scroll_row, 3);
    editor.scroll_by_wheel(-editor.editor_line_height() * 2.0, 600.0, 1000.0);
    assert_eq!(editor.scroll_row, 9);
}

#[test]
fn split_pane_wheel_scroll_preserves_box_selection_and_animates_inactive_pane() {
    let left_content = (0..160)
        .map(|row| format!("left {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let right_content = (0..160)
        .map(|row| format!("right {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, left_content, String::new());
    editor.mode = Mode::Insert;
    editor.config.breadcrumbs = false;
    let left_id = editor.recovery_name.clone();
    append_editor_tab(&mut editor, "right.py", right_content, 160);
    let right_id = editor.recovery_name.clone();
    assert!(editor.switch_active_tab(0));
    editor.row = 1;
    editor.col = 1;
    editor.scroll_row = 10;
    editor.display_scroll_row = 10.0;
    editor.begin_box_selection();
    editor.extend_box_selection_to(CursorPosition { row: 2, col: 4 });
    assert!(editor.box_selection.is_some());
    editor.split = Some(super::split::SplitState {
        left: left_id.clone(),
        right: right_id.clone(),
        active_left: true,
        vertical: true,
        minimized_left: false,
        minimized_right: false,
        maximized_left: false,
        maximized_right: false,
    });

    let ctx = egui::Context::default();
    mouse_wheel_frame(&ctx, &mut editor, Pos2::new(250.0, 300.0), None, true);
    assert!(editor.box_selection.is_some());
    assert_eq!(editor.box_selection_ranges().len(), 2);
    assert_eq!(editor.display_scroll_row, 10.0);
    assert_eq!(editor.tabs.active().recovery_name, left_id);

    mouse_wheel_frame(
        &ctx,
        &mut editor,
        Pos2::new(750.0, 300.0),
        Some(-1.0),
        true,
    );
    let right_scroll = editor
        .tabs
        .iter()
        .find(|(_, document)| document.recovery_name == right_id)
        .map(|(_, document)| document.scroll_row)
        .unwrap();
    let left_scroll = editor
        .tabs
        .iter()
        .find(|(_, document)| document.recovery_name == left_id)
        .map(|(_, document)| document.scroll_row)
        .unwrap();
    assert_eq!(right_scroll, 3);
    assert_eq!(left_scroll, 10);
    assert_eq!(editor.tabs.active().recovery_name, left_id);
    assert!(editor.box_selection.is_some());
    for _ in 0..20 {
        mouse_wheel_frame(&ctx, &mut editor, Pos2::new(750.0, 300.0), None, true);
    }
    let right_display = editor
        .tabs
        .iter()
        .find(|(_, document)| document.recovery_name == right_id)
        .map(|(_, document)| document.display_scroll_row)
        .unwrap();
    assert_eq!(right_display, 3.0);
    assert!(editor.box_selection.is_some());
}

#[test]
fn multi_tab_editing_over_hundred_lines_preserves_isolated_state() {
    let make_content = |tag: &str| {
        (0..150)
            .map(|row| {
                if row == 149 {
                    format!("print('{tag} tail')")
                } else {
                    format!("def {tag}_{row}(value): return value + {row}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let first = make_content("alpha");
    let mut editor = EditorApp::new(None, first, String::new());
    editor.mode = Mode::Insert;
    editor.config.breadcrumbs = false;
    append_editor_tab(&mut editor, "beta.py", make_content("beta"), 150);
    append_editor_tab(&mut editor, "gamma.py", make_content("gamma"), 150);
    assert_eq!(editor.tabs.len(), 3);

    assert!(editor.switch_active_tab(0));
    editor.row = 120;
    editor.col = editor.lines[120].chars().count();
    editor.insert_text(" # edited alpha");
    assert!(editor.lines[120].ends_with("# edited alpha"));
    editor.row = 149;
    editor.col = editor.lines[149].chars().count();
    editor.insert_text("\n# tail alpha");
    assert_eq!(editor.lines.len(), 151);

    assert!(editor.switch_active_tab(1));
    editor.row = 130;
    editor.col = 0;
    editor.insert_text("# beta header\n");
    assert_eq!(editor.lines[130], "# beta header");
    assert!(editor.lines[131].starts_with("def beta_130"));
    assert_eq!(editor.lines.len(), 151);

    assert!(editor.switch_active_tab(2));
    editor.row = 140;
    editor.col = editor.lines[140].chars().count();
    editor.insert_text("  # gamma note");
    assert!(editor.lines[140].ends_with("# gamma note"));
    editor.scroll_row = 77;
    editor.display_scroll_row = 77.0;

    assert!(editor.switch_active_tab(0));
    assert!(editor.lines[120].ends_with("# edited alpha"));
    assert_eq!(editor.lines.len(), 151);
    assert_eq!(editor.scroll_row, 0);
    editor.undo();
    assert_eq!(editor.lines.len(), 150);
    assert!(!editor.lines[120].ends_with("# edited alpha"));

    assert!(editor.switch_active_tab(1));
    assert_eq!(editor.lines[130], "# beta header");
    assert_eq!(editor.lines.len(), 151);
    assert!(editor.lines[131].starts_with("def beta_130"));

    assert!(editor.switch_active_tab(2));
    assert!(editor.lines[140].ends_with("# gamma note"));
    assert_eq!(editor.scroll_row, 77);
    assert_eq!(editor.display_scroll_row, 77.0);
}

#[test]
fn fractional_mouse_wheel_deltas_accumulate_and_units_scale_correctly() {
    let content = (0..200)
        .map(|row| format!("line {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, content, String::new());
    editor.mode = Mode::Insert;
    let line_height = editor.editor_line_height();
    editor.scroll_by_wheel(-0.2 * line_height, 600.0, 1000.0);
    assert_eq!(editor.scroll_row, 0);
    assert!(editor.wheel_scroll_remainder < 0.0);
    editor.scroll_by_wheel(-0.2 * line_height, 600.0, 1000.0);
    assert_eq!(editor.scroll_row, 1);

    editor.scroll_row = 0;
    editor.display_scroll_row = 0.0;
    editor.wheel_scroll_remainder = 0.0;
    editor.scroll_by_wheel(0.2 * line_height, 600.0, 1000.0);
    editor.scroll_by_wheel(0.2 * line_height, 600.0, 1000.0);
    assert_eq!(editor.scroll_row, 0);
    assert_eq!(editor.wheel_scroll_remainder, 0.0);
    editor.scroll_by_wheel(-0.2 * line_height, 600.0, 1000.0);
    assert_eq!(editor.scroll_row, 0);
    editor.scroll_by_wheel(-0.2 * line_height, 600.0, 1000.0);
    assert_eq!(editor.scroll_row, 1);

    let ctx = egui::Context::default();
    let wheel_delta = |unit, delta_y, modifiers| {
        let mut value = 0.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![Event::MouseWheel {
                    unit,
                    delta: Vec2::new(0.0, delta_y),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers,
                }],
                ..Default::default()
            },
            |_| {
                value = editor.wheel_scroll_delta(&ctx, true, 600.0);
            },
        );
        output.textures_delta.clear();
        value
    };
    assert!((wheel_delta(egui::MouseWheelUnit::Line, -1.0, egui::Modifiers::NONE) + line_height).abs() < 0.01);
    assert!(
        (wheel_delta(egui::MouseWheelUnit::Point, -line_height, egui::Modifiers::NONE)
            + line_height / WHEEL_SCROLL_MULTIPLIER)
            .abs()
            < 0.01
    );
    assert!(
        (wheel_delta(egui::MouseWheelUnit::Page, -1.0, egui::Modifiers::NONE)
            + 600.0 / WHEEL_SCROLL_MULTIPLIER)
            .abs()
            < 0.01
    );
    assert_eq!(
        wheel_delta(
            egui::MouseWheelUnit::Line,
            -1.0,
            egui::Modifiers {
                ctrl: true,
                ..Default::default()
            }
        ),
        0.0
    );
}

#[test]
fn quitting_active_tab_repairs_split_and_preserves_remaining_syntax_state() {
    let mut editor = EditorApp::new(None, "first".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.config.breadcrumbs = false;
    let first_id = editor.recovery_name.clone();
    append_editor_tab(&mut editor, "second.txt", "second".to_owned(), 1);
    let second_id = editor.recovery_name.clone();
    append_editor_tab(&mut editor, "third.txt", "third".to_owned(), 1);
    let third_id = editor.recovery_name.clone();

    assert!(editor.switch_active_tab(0));
    editor.syntax_spans = vec![Vec::new(); 1];
    editor.function_folds = vec![FunctionFold { start: 0, end: 0 }];
    editor.syntax_dirty = false;
    assert!(editor.switch_active_tab(1));
    editor.syntax_spans = vec![Vec::new(); 2];
    editor.function_folds = vec![FunctionFold { start: 0, end: 1 }];
    editor.syntax_dirty = false;
    assert!(editor.switch_active_tab(2));
    editor.syntax_spans = vec![Vec::new(); 3];
    editor.function_folds = vec![FunctionFold { start: 0, end: 2 }];
    editor.syntax_dirty = false;

    assert!(editor.switch_active_tab(1));
    assert_eq!(editor.syntax_spans.len(), 2);
    editor.split = Some(super::split::SplitState {
        left: first_id.clone(),
        right: second_id.clone(),
        active_left: false,
        vertical: false,
        minimized_left: false,
        minimized_right: false,
        maximized_left: false,
        maximized_right: false,
    });
    editor.command = "q!".to_owned();
    let ctx = egui::Context::default();
    editor.run_command(&ctx);

    assert_eq!(editor.tabs.len(), 2);
    assert_eq!(editor.tabs.active().recovery_name, third_id);
    assert_eq!(editor.syntax_spans.len(), 3);
    assert_eq!(editor.function_folds, vec![FunctionFold { start: 0, end: 2 }]);
    assert!(!editor.syntax_dirty);
    let split = editor.split.as_ref().expect("split survives tab close");
    assert_eq!(split.left, first_id);
    assert_eq!(split.right, third_id);
    assert!(!split.active_left);
}

#[test]
fn split_tab_adoption_does_not_duplicate_panes() {
    let mut editor = EditorApp::new(None, "alpha".to_owned(), String::new());
    let alpha_id = editor.recovery_name.clone();
    append_editor_tab(&mut editor, "beta.txt", "beta".to_owned(), 1);
    let beta_id = editor.recovery_name.clone();
    append_editor_tab(&mut editor, "gamma.txt", "gamma".to_owned(), 1);
    let gamma_id = editor.recovery_name.clone();
    editor.split = Some(super::split::SplitState {
        left: alpha_id.clone(),
        right: beta_id.clone(),
        active_left: true,
        vertical: false,
        minimized_left: false,
        minimized_right: false,
        maximized_left: false,
        maximized_right: false,
    });

    assert!(editor.switch_active_tab(1));
    editor.adopt_active_tab_in_split();
    let split = editor.split.as_ref().unwrap();
    assert_eq!(split.left, alpha_id);
    assert_eq!(split.right, beta_id);
    assert!(!split.active_left);

    assert!(editor.switch_active_tab(2));
    editor.adopt_active_tab_in_split();
    let split = editor.split.as_ref().unwrap();
    assert_eq!(split.left, alpha_id);
    assert_eq!(split.right, gamma_id);
    assert!(!split.active_left);
}

#[test]
fn split_inactive_pane_click_activates_pane_and_moves_caret() {
    let left_content = (0..160)
        .map(|row| format!("left {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let right_content = (0..160)
        .map(|row| format!("right {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, left_content, String::new());
    editor.mode = Mode::Insert;
    editor.config.breadcrumbs = false;
    let left_id = editor.recovery_name.clone();
    append_editor_tab(&mut editor, "right.txt", right_content, 160);
    let right_id = editor.recovery_name.clone();
    assert!(editor.switch_active_tab(0));
    editor.split = Some(super::split::SplitState {
        left: left_id.clone(),
        right: right_id.clone(),
        active_left: true,
        vertical: true,
        minimized_left: false,
        minimized_right: false,
        maximized_left: false,
        maximized_right: false,
    });

    let ctx = egui::Context::default();
    let frame = |editor: &mut EditorApp, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(1000.0, 650.0),
                )),
                events,
                ..Default::default()
            },
            |ui| editor.show_split_editor(ui, &ctx),
        );
        output.textures_delta.clear();
    };
    frame(&mut editor, Vec::new());
    let pos = Pos2::new(750.0, 320.0);
    for pressed in [true, false] {
        frame(
            &mut editor,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(editor.tabs.active().recovery_name, right_id);
    assert!(!editor.split.as_ref().unwrap().active_left);
    assert!(editor.row > 0);
    let left_row = editor
        .tabs
        .iter()
        .find(|(_, document)| document.recovery_name == left_id)
        .unwrap()
        .1
        .row;
    assert_eq!(left_row, 0);
}

#[test]
fn painting_clamps_oversized_scroll_and_clears_wheel_remainder() {
    let content = (0..200)
        .map(|row| format!("line {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = EditorApp::new(None, content, String::new());
    editor.mode = Mode::Insert;
    editor.config.breadcrumbs = false;
    editor.scroll_row = 199;
    editor.display_scroll_row = 199.0;
    editor.wheel_scroll_remainder = 0.4;
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(1000.0, 650.0),
            )),
            ..Default::default()
        },
        |ui| editor.show_editor(ui, &ctx),
    );
    output.textures_delta.clear();
    assert!(editor.scroll_row < 199);
    assert_eq!(editor.display_scroll_row, editor.scroll_row as f32);
    assert_eq!(editor.wheel_scroll_remainder, 0.0);
}
