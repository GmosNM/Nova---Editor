use super::*;
use super::lsp_state::{FormatPurpose, HierarchyKind, IgnoreScope};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn temp_dir(tag: &str) -> PathBuf {
    let directory = env::temp_dir().join(format!(
        "nova-lsp-{tag}-{}-{}",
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

fn editor_with_dir(config_dir: &Path) -> EditorApp {
    fs::create_dir_all(config_dir).unwrap();
    EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        test_config(),
        Some(config_dir.to_path_buf()),
    )
}

fn editor_for_file(
    file: PathBuf,
    source: String,
    config_dir: &Path,
    config: EditorConfig,
) -> EditorApp {
    fs::create_dir_all(config_dir).unwrap();
    EditorApp::new_with_config(
        Some(file),
        source,
        String::new(),
        config,
        Some(config_dir.to_path_buf()),
    )
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap()
}

fn pos(row: usize, col: usize) -> CursorPosition {
    CursorPosition { row, col }
}

fn select_chars(editor: &mut EditorApp, start: CursorPosition, end: CursorPosition) {
    editor.selection_anchor = Some(start);
    editor.row = end.row;
    editor.col = end.col;
}

fn cleanup(path: &Path) {
    for _ in 0..100 {
        if fs::remove_dir_all(path).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!path.exists(), "temporary directory still locked: {}", path.display());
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

fn painted_texts(output: &egui::FullOutput) -> Vec<String> {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_shape_text(&clipped.shape, &mut texts);
    }
    texts
}

fn render_window(
    editor: &mut EditorApp,
    mut render: impl FnMut(&mut EditorApp, &egui::Context),
) -> String {
    let ctx = egui::Context::default();
    let raw_input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(1280.0, 900.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw_input.clone(), |ui| render(editor, ui.ctx()));
    output.textures_delta.clear();
    output = ctx.run_ui(raw_input, |ui| render(editor, ui.ctx()));
    output.textures_delta.clear();
    painted_texts(&output).join("\n")
}

fn diag(
    line: u32,
    start: u32,
    end: u32,
    severity: u32,
    message: &str,
    source: &str,
    code: &str,
    tags: Vec<u32>,
    related: serde_json::Value,
) -> Diagnostic {
    Diagnostic {
        line,
        end_line: line + if message.contains('\n') { 1 } else { 0 },
        start,
        end,
        severity,
        message: message.to_owned(),
        raw: serde_json::json!({
            "source": source,
            "code": code,
            "tags": tags,
            "relatedInformation": related,
        }),
    }
}

fn fixture_diag_error(uri: &str) -> Diagnostic {
    diag(
        0,
        3,
        10,
        1,
        "mismatched types\nexpected u32",
        "fixture-ls",
        "E001",
        vec![1],
        serde_json::json!([{
            "location": {
                "uri": uri,
                "range": {
                    "start": { "line": 0, "character": 3 },
                    "end": { "line": 0, "character": 10 }
                }
            },
            "message": "declared here"
        }]),
    )
}

fn fixture_diag_warning() -> Diagnostic {
    diag(1, 4, 9, 2, "unused variable", "linter", "W002", vec![2], serde_json::Value::Null)
}

fn fixture_diag_info() -> Diagnostic {
    diag(1, 12, 13, 3, "inferred type", "fixture-ls", "H003", Vec::new(), serde_json::Value::Null)
}

fn pump_editor_lsp(editor: &mut EditorApp) {
    editor.flush_lsp_document_sync();
    editor.lsp.poll();
    editor.sync_document_features();
    editor.poll_lsp_tools();
    editor.sync_lsp_diagnostics();
}

fn wait_editor_lsp(
    editor: &mut EditorApp,
    label: &str,
    mut ready: impl FnMut(&EditorApp) -> bool,
) {
    for _ in 0..3000 {
        pump_editor_lsp(editor);
        if ready(editor) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "timed out waiting for {label}: state={:?}, status={}, error={:?}, logs={:?}",
        editor.lsp.state,
        editor.status,
        editor.lsp.error_detail(),
        editor.lsp.server_logs()
    );
}

fn wait_lsp_take<T>(
    editor: &mut EditorApp,
    label: &str,
    mut take: impl FnMut(&mut LspClient) -> Option<T>,
) -> T {
    for _ in 0..3000 {
        pump_editor_lsp(editor);
        if let Some(value) = take(&mut editor.lsp) {
            return value;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "timed out waiting for {label}: state={:?}, status={}, error={:?}",
        editor.lsp.state,
        editor.status,
        editor.lsp.error_detail()
    );
}

struct FixtureEnv {
    base: PathBuf,
    root: PathBuf,
    file: PathBuf,
    log: PathBuf,
}

fn fixture_env(tag: &str) -> FixtureEnv {
    let base = temp_dir(tag);
    let root = base.join("workspace");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("main.rs");
    fs::write(&file, "fn fixture() {}\nlet value = 1;\n").unwrap();
    let log = base.join("transcript.jsonl");
    FixtureEnv {
        base,
        root,
        file: canonical(&file),
        log,
    }
}

fn fixture_editor(env: &FixtureEnv) -> EditorApp {
    let config_dir = env.base.join("config");
    fs::create_dir_all(&config_dir).unwrap();
    let source = fs::read_to_string(&env.file).unwrap();
    let mut editor = EditorApp::new_with_config(
        Some(env.file.clone()),
        source,
        String::new(),
        test_config(),
        Some(config_dir),
    );
    editor.workspace.open(&env.root).unwrap();
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("lsp_fixture.ps1");
    let script_arg: &'static str =
        Box::leak(script.to_string_lossy().into_owned().into_boxed_str());
    let log_arg: &'static str =
        Box::leak(env.log.to_string_lossy().into_owned().into_boxed_str());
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
    wait_editor_lsp(&mut editor, "fixture connect", |editor| {
        editor.lsp.state == LspStatus::Connected
            && editor.lsp.diagnostics().len() == 3
            && editor.visible_problem_locations().len() == 3
    });
    editor
}

fn transcript_messages(path: &Path) -> Vec<serde_json::Value> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("fixture transcript line is JSON"))
        .collect()
}

#[test]
fn ignored_diagnostic_rules_match_source_and_code() {
    let diagnostic = lsp::Diagnostic {
        line: 0,
        end_line: 0,
        start: 0,
        end: 1,
        severity: 1,
        message: "unused".to_owned(),
        raw: serde_json::json!({
            "source": "clippy",
            "code": "E0308"
        }),
    };
    let keys = lsp_state::diagnostic_rule_keys(&diagnostic);
    assert!(keys.contains(&"source:clippy".to_owned()));
    assert!(keys.contains(&"code:e0308".to_owned()));
}

#[test]
fn language_profiles_drive_comments_indentation_brackets_and_word_selection() {
    let cases: &[(&str, &str, &str, Option<&str>, Option<(&str, &str)>)] = &[
        ("main.rs", "rust", "Rust", Some("//"), Some(("/*", "*/"))),
        ("script.py", "python", "Python", Some("#"), None),
        ("app.ts", "typescript", "TypeScript", Some("//"), Some(("/*", "*/"))),
        ("app.js", "javascript", "JavaScript", Some("//"), Some(("/*", "*/"))),
        ("main.go", "go", "Go", Some("//"), Some(("/*", "*/"))),
        ("main.c", "c", "C", Some("//"), Some(("/*", "*/"))),
        ("main.cpp", "cpp", "C++", Some("//"), Some(("/*", "*/"))),
        ("Program.cs", "csharp", "C#", Some("//"), Some(("/*", "*/"))),
        ("Main.java", "java", "Java", Some("//"), Some(("/*", "*/"))),
        ("data.json", "json", "JSON", None, Some(("/*", "*/"))),
        ("config.yaml", "yaml", "YAML", Some("#"), None),
        ("Cargo.toml", "toml", "TOML", Some("#"), None),
        ("README.md", "markdown", "Markdown", None, Some(("<!--", "-->"))),
        ("index.html", "html", "HTML", None, Some(("<!--", "-->"))),
        ("style.css", "css", "CSS", None, Some(("/*", "*/"))),
        ("query.sql", "sql", "SQL", Some("--"), Some(("/*", "*/"))),
        ("script.sh", "bash", "Shell (bash)", Some("#"), None),
        ("script.ps1", "powershell", "PowerShell", Some("#"), Some(("<#", "#>"))),
        ("script.rb", "ruby", "Ruby", Some("#"), None),
    ];
    let profiles = EditorApp::new(None, String::new(), String::new());
    assert!(profiles.language_profile_count() >= 28);
    for (path, id, label, line, block) in cases {
        let path = Path::new(path);
        let profile = profiles.language_profile_for_path(Some(path));
        assert_eq!(profile.id, *id, "{path:?}");
        assert_eq!(profile.label, *label, "{path:?}");
        assert!(profile.formatter.is_some(), "{path:?} needs a formatter hint");
        let syntax = profiles.comment_metadata_for_path(Some(path));
        assert_eq!(syntax.language, *label, "{path:?}");
        assert_eq!(syntax.line.as_deref(), *line, "{path:?}");
        assert_eq!(
            syntax.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str())),
            *block,
            "{path:?}"
        );
    }
    assert_eq!(profiles.language_profile_for_path(None).id, "plaintext");
    let xml = profiles.comment_metadata_for_path(Some(Path::new("layout.xml")));
    assert_eq!(
        (xml.language.as_str(), xml.line.as_deref(), xml.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        ("XML", None, Some(("<!--", "-->")))
    );
    let unknown = profiles.comment_metadata_for_path(Some(Path::new("notes.xyz")));
    assert_eq!(
        (unknown.language.as_str(), unknown.line.as_deref(), unknown.block.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))),
        ("Plain Text", Some("//"), Some(("/*", "*/")))
    );
    assert!(profiles.language_profile_for_path(Some(Path::new("style.css")))
        .is_word_char('-'));
    assert!(profiles.language_profile_for_path(Some(Path::new("app.js")))
        .is_word_char('$'));
    assert!(!profiles.language_profile_for_path(Some(Path::new("main.rs")))
        .is_word_char('-'));

    let mut python = EditorApp::new(
        Some(PathBuf::from("script.py")),
        "def greet():".to_owned(),
        String::new(),
    );
    python.mode = Mode::Insert;
    python.row = 0;
    python.col = python.lines[0].chars().count();
    python.insert_newline();
    assert_eq!(python.lines, ["def greet():", "    "]);
    assert_eq!(python.col, 4);

    let mut go = EditorApp::new(
        Some(PathBuf::from("main.go")),
        "func main() {".to_owned(),
        String::new(),
    );
    go.mode = Mode::Insert;
    go.row = 0;
    go.col = go.lines[0].chars().count();
    go.insert_newline();
    assert_eq!(go.lines, ["func main() {", "\t"]);
    assert_eq!(go.col, 1);

    let mut json = EditorApp::new(
        Some(PathBuf::from("data.json")),
        String::new(),
        String::new(),
    );
    json.mode = Mode::Insert;
    json.insert_text("{");
    assert_eq!(json.lines, ["{}"]);
    assert_eq!(json.col, 1);
    json.insert_text("(");
    assert_eq!(json.lines, ["{(}"]);
    assert_eq!(json.col, 2);
    json.insert_text("}");
    assert_eq!(json.lines, ["{(}"]);
    assert_eq!(json.col, 3);

    let mut css = EditorApp::new(
        Some(PathBuf::from("style.css")),
        "my-font color".to_owned(),
        String::new(),
    );
    css.row = 0;
    css.col = 3;
    assert!(css.select_word_at_cursor());
    assert_eq!(css.selected_text().as_deref(), Some("my-font"));

    let mut js = EditorApp::new(
        Some(PathBuf::from("app.js")),
        "const $value = 1".to_owned(),
        String::new(),
    );
    js.row = 0;
    js.col = 8;
    assert!(js.select_word_at_cursor());
    assert_eq!(js.selected_text().as_deref(), Some("$value"));

    let mut ps = EditorApp::new(
        Some(PathBuf::from("script.ps1")),
        "$env-name = 1".to_owned(),
        String::new(),
    );
    ps.row = 0;
    ps.col = 4;
    assert!(ps.select_word_at_cursor());
    assert_eq!(ps.selected_text().as_deref(), Some("$env-name"));

    let mut rust = EditorApp::new(
        Some(PathBuf::from("main.rs")),
        "foo-bar".to_owned(),
        String::new(),
    );
    rust.row = 0;
    rust.col = 1;
    assert!(rust.select_word_at_cursor());
    assert_eq!(rust.selected_text().as_deref(), Some("foo"));

    let mut comment_css = EditorApp::new(
        Some(PathBuf::from("style.css")),
        "  color: red;  ".to_owned(),
        String::new(),
    );
    comment_css.toggle_comment();
    assert_eq!(
        comment_css.status,
        "CSS has no line comment syntax — use block comment toggle"
    );
    assert_eq!(comment_css.lines, ["  color: red;  "]);
    comment_css.toggle_block_comment();
    assert_eq!(comment_css.lines, ["  /* color: red; */  "]);
    assert_eq!(comment_css.status, "Added block comment (/* … */)");
    assert_eq!(comment_css.selected_text().as_deref(), Some("color: red;"));
    comment_css.toggle_block_comment();
    assert_eq!(comment_css.lines, ["  color: red;  "]);
    assert_eq!(comment_css.status, "Removed block comment (/* … */)");
    assert_eq!(comment_css.selected_text().as_deref(), Some("color: red;"));
}

#[test]
fn ignore_scopes_persist_and_update_terminal_mirror() {
    let base = temp_dir("ignore-scopes");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    let main = root.join("main.rs");
    fs::write(&main, "fn main() {}\n").unwrap();
    let main = canonical(&main);
    let mut editor = editor_for_file(
        main.clone(),
        "fn main() {}\n".to_owned(),
        &config_dir,
        test_config(),
    );
    editor.workspace.open(&root).unwrap();
    let warning = fixture_diag_warning();
    editor
        .lsp
        .set_diagnostics_for_path_for_test(&main, vec![warning.clone()]);
    editor.sync_lsp_diagnostics();
    assert!(
        editor
            .terminal
            .pending_output_for_test()
            .contains("[LSP] 1 problem(s), 1 warning(s) in main.rs")
    );

    editor.set_ignore_rule("code:w002", IgnoreScope::Session, true);
    assert_eq!(editor.status, "Ignored diagnostic rule code:w002 (session)");
    assert!(editor.check_ignore_rule("code:w002", IgnoreScope::Session));
    assert!(!editor.check_ignore_rule("code:w002", IgnoreScope::Workspace));
    assert!(!editor.check_ignore_rule("code:w002", IgnoreScope::User));
    assert!(settings::load_workspace_settings(&root).unwrap().is_none());
    editor.sync_lsp_diagnostics();
    assert!(
        editor
            .terminal
            .pending_output_for_test()
            .contains("[LSP] No problems reported in main.rs")
    );
    assert!(editor.visible_problem_locations().is_empty());
    editor.set_ignore_rule("code:w002", IgnoreScope::Session, false);
    assert_eq!(editor.status, "Restored diagnostic rule code:w002 (session)");
    editor.sync_lsp_diagnostics();
    assert_eq!(editor.visible_problem_locations().len(), 1);

    editor.set_ignore_rule("CODE:W002", IgnoreScope::Workspace, true);
    assert_eq!(editor.status, "Ignored diagnostic rule code:w002 (workspace)");
    assert!(editor.check_ignore_rule("code:w002", IgnoreScope::Workspace));
    assert!(!editor.check_ignore_rule("code:w002", IgnoreScope::Session));
    let saved = settings::load_workspace_settings(&root)
        .unwrap()
        .unwrap()
        .diagnostics_ignored
        .unwrap();
    assert!(saved.contains(&"code:w002".to_owned()), "{saved:?}");
    editor.sync_lsp_diagnostics();
    assert!(editor.visible_problem_locations().is_empty());

    let mut reopened = editor_for_file(
        main.clone(),
        "fn main() {}\n".to_owned(),
        &config_dir,
        test_config(),
    );
    reopened.workspace.open(&root).unwrap();
    reopened.reload_workspace_settings();
    assert!(reopened.diagnostic_is_ignored(&warning));
    reopened.set_ignore_rule("code:w002", IgnoreScope::Workspace, false);
    assert_eq!(
        reopened.status,
        "Restored diagnostic rule code:w002 (workspace)"
    );
    let saved = settings::load_workspace_settings(&root)
        .unwrap()
        .unwrap()
        .diagnostics_ignored
        .unwrap();
    assert!(!saved.iter().any(|rule| rule == "code:w002"), "{saved:?}");
    assert!(!reopened.diagnostic_is_ignored(&warning));

    editor.set_ignore_rule("source:linter", IgnoreScope::User, true);
    assert_eq!(editor.status, "Ignored diagnostic rule source:linter (user)");
    assert!(editor.check_ignore_rule("source:linter", IgnoreScope::User));
    let config = load_editor_config(&config_dir).unwrap();
    assert!(
        config
            .lsp
            .diagnostics_ignored
            .contains(&"source:linter".to_owned())
    );
    editor.sync_lsp_diagnostics();
    assert!(editor.visible_problem_locations().is_empty());
    editor.lsp_tools.show_ignored_diagnostics = true;
    editor.sync_lsp_diagnostics();
    assert_eq!(editor.visible_problem_locations().len(), 1);
    assert!(
        editor
            .terminal
            .pending_output_for_test()
            .contains("[LSP] 1 problem(s), 1 warning(s) in main.rs")
    );
    editor.lsp_tools.show_ignored_diagnostics = false;
    editor.set_ignore_rule("source:linter", IgnoreScope::User, false);
    assert_eq!(editor.status, "Restored diagnostic rule source:linter (user)");
    assert!(!editor.check_ignore_rule("source:linter", IgnoreScope::User));
    let config = load_editor_config(&config_dir).unwrap();
    assert!(
        !config
            .lsp
            .diagnostics_ignored
            .contains(&"source:linter".to_owned())
    );

    drop(reopened);
    drop(editor);
    cleanup(&base);
}

#[test]
fn diagnostics_filters_panel_clipboard_navigation_and_clear() {
    let base = temp_dir("diagnostics-panel");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    let main_path = root.join("main.rs");
    let other_path = root.join("other.rs");
    fs::write(&main_path, "fn main() {}\nlet value = 1;\n").unwrap();
    fs::write(&other_path, "fn todo() {}\n").unwrap();
    let main_path = canonical(&main_path);
    let other_path = canonical(&other_path);
    let main_uri = lsp::path_to_uri(&main_path);
    let mut editor = editor_for_file(
        main_path.clone(),
        "fn main() {}\nlet value = 1;\n".to_owned(),
        &config_dir,
        test_config(),
    );
    editor.workspace.open(&root).unwrap();
    let error = fixture_diag_error(&main_uri);
    let warning = fixture_diag_warning();
    let info = fixture_diag_info();
    let hint = diag(
        0,
        0,
        4,
        4,
        "todo",
        "linter",
        "H004",
        Vec::new(),
        serde_json::Value::Null,
    );
    editor
        .lsp
        .set_diagnostics_for_path_for_test(&main_path, vec![error.clone(), warning.clone(), info.clone()]);
    editor
        .lsp
        .set_diagnostics_for_path_for_test(&other_path, vec![hint.clone()]);

    let clipboard = editor.diagnostic_clipboard_text(Some(&main_path), &error);
    assert!(clipboard.starts_with(&format!(
        "{}:1:4 [severity=1, source=fixture-ls, code=E001] mismatched types\nexpected u32",
        main_path.display()
    )));
    assert!(clipboard.contains(&format!(
        "\n  related: declared here ({main_uri})"
    )));
    let untitled = editor.diagnostic_clipboard_text(None, &warning);
    assert_eq!(
        untitled,
        "Untitled:2:5 [severity=2, source=linter, code=W002] unused variable\n"
    );

    editor.lsp_tools.diagnostic_source_filter = "linter".to_owned();
    assert!(!editor.diagnostic_passes_filters(&error));
    assert!(editor.diagnostic_passes_filters(&warning));
    assert!(!editor.diagnostic_passes_filters(&info));
    assert!(editor.diagnostic_passes_filters(&hint));
    editor.lsp_tools.diagnostic_source_filter = "FIXTURE".to_owned();
    assert!(editor.diagnostic_passes_filters(&error));
    assert!(!editor.diagnostic_passes_filters(&warning));
    assert!(editor.diagnostic_passes_filters(&info));
    editor.lsp_tools.diagnostic_source_filter.clear();
    editor.lsp_tools.diagnostic_text_filter = "E001".to_owned();
    assert!(editor.diagnostic_passes_filters(&error));
    assert!(!editor.diagnostic_passes_filters(&warning));
    editor.lsp_tools.diagnostic_text_filter = "expected".to_owned();
    assert!(editor.diagnostic_passes_filters(&error));
    editor.lsp_tools.diagnostic_text_filter = "w002".to_owned();
    assert!(editor.diagnostic_passes_filters(&warning));
    assert!(!editor.diagnostic_passes_filters(&error));
    editor.lsp_tools.diagnostic_text_filter.clear();

    assert_eq!(editor.visible_problem_locations().len(), 4);
    editor.problems_filters[1] = false;
    assert_eq!(editor.visible_problem_locations().len(), 3);
    assert!(
        !editor
            .visible_problem_locations()
            .iter()
            .any(|(_, diagnostic)| diagnostic.severity == 2)
    );
    editor.problems_filters[1] = true;
    editor.set_ignore_rule("code:w002", IgnoreScope::Session, true);
    assert_eq!(editor.visible_problem_locations().len(), 3);
    editor.set_ignore_rule("code:w002", IgnoreScope::Session, false);
    assert_eq!(editor.visible_problem_locations().len(), 4);

    editor.sync_lsp_diagnostics();
    let output = editor.terminal.pending_output_for_test().to_owned();
    assert!(output.contains("[LSP] 3 problem(s), 1 error(s), 1 warning(s) in main.rs"));

    editor.diagnostics_open = true;
    editor.problems_workspace_scope = true;
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    for expected in [
        "Problems",
        "Scope",
        "Active file",
        "All workspace folders",
        "Show ignored",
        "Clear workspace diagnostics",
        "Errors (1)",
        "Warnings (1)",
        "Info (1)",
        "Hints (1)",
        "Source",
        "filter by source",
        "Text",
        "message or code",
        "Inline severity styling",
        "Diagnostics published by language servers; unopened files may not be analyzed.",
        "main.rs:1:4  [Error, fixture-ls, E001, unnecessary]  mismatched types  (+1 line(s))",
        "expected u32",
        "Related information (1)",
        "→ declared here (main.rs)",
        "main.rs:2:5  [Warning, linter, W002, deprecated]  unused variable",
        "main.rs:2:13  [Info, fixture-ls, H003]  inferred type",
        "other.rs:1:1  [Hint, linter, H004]  todo",
        "Quick Fix",
        "Copy",
        "Ignore",
    ] {
        assert!(texts.contains(expected), "missing panel text {expected:?}\n{texts}");
    }

    editor.lsp_tools.show_ignored_diagnostics = false;
    editor.lsp_tools.diagnostic_source_filter = "linter".to_owned();
    editor.sync_lsp_diagnostics();
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(texts.contains("Errors (0)"), "{texts}");
    assert!(texts.contains("Warnings (1)"), "{texts}");
    assert!(texts.contains("Info (0)"), "{texts}");
    assert!(texts.contains("main.rs:2:5  [Warning, linter, W002, deprecated]  unused variable"));
    assert!(!texts.contains("mismatched types"));
    editor.lsp_tools.diagnostic_source_filter.clear();
    editor.sync_lsp_diagnostics();

    editor.row = 0;
    editor.col = 0;
    editor.jump_problem(true, false);
    assert_eq!((editor.row, editor.col), (0, 3));
    assert_eq!(editor.file.as_ref(), Some(&main_path));
    editor.jump_problem(true, false);
    assert_eq!((editor.row, editor.col), (1, 4));
    editor.jump_problem(true, false);
    assert_eq!((editor.row, editor.col), (1, 12));
    editor.jump_problem(true, false);
    assert_eq!((editor.row, editor.col), (0, 3));
    editor.jump_problem(false, false);
    assert_eq!((editor.row, editor.col), (1, 12));
    editor.jump_problem(true, true);
    assert_eq!(editor.file.as_ref(), Some(&other_path));
    assert_eq!((editor.row, editor.col), (0, 0));
    editor.open_problem_location(main_path.clone(), 0, 3);
    assert_eq!((editor.row, editor.col), (0, 3));
    assert_eq!(editor.file.as_ref(), Some(&main_path));
    editor.row = 1;
    editor.col = 12;
    editor.jump_problem(true, true);
    assert_eq!(editor.file.as_ref(), Some(&other_path));
    assert_eq!((editor.row, editor.col), (0, 0));
    editor.lsp_tools.diagnostic_source_filter = "nomatch".to_owned();
    editor.jump_problem(true, true);
    assert_eq!(editor.status, "No problems match the current filters");
    editor.lsp_tools.diagnostic_source_filter.clear();
    editor.open_problem_location(main_path.clone(), 0, 3);
    editor.sync_lsp_diagnostics();

    let output_before = editor.terminal.pending_output_for_test().len();
    editor.clear_workspace_diagnostics();
    assert_eq!(editor.status, "Cleared workspace diagnostics");
    assert!(editor.lsp.diagnostics().is_empty());
    assert!(editor.visible_problem_locations().is_empty());
    let emitted = &editor.terminal.pending_output_for_test()[output_before..];
    assert!(emitted.contains("[LSP] Cleared workspace diagnostics"), "{emitted}");
    let output_before = editor.terminal.pending_output_for_test().len();
    editor.sync_lsp_diagnostics();
    let emitted = &editor.terminal.pending_output_for_test()[output_before..];
    assert!(emitted.contains("[LSP] No problems reported in main.rs"), "{emitted}");
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(texts.contains("No workspace diagnostics reported. Open a workspace and a supported file."));
    assert!(texts.contains("Errors (0)"));
    assert!(texts.contains("Warnings (0)"));
    assert!(texts.contains("Info (0)"));
    assert!(texts.contains("Hints (0)"));

    drop(editor);
    cleanup(&base);
}

#[test]
fn format_result_statuses_document_on_type_on_paste_and_save() {
    let mut editor = EditorApp::new(None, "let value = 1;".to_owned(), String::new());
    editor.handle_format_result(Ok(Vec::new()));
    assert_eq!(editor.status, "Document is already formatted");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::Document);

    editor.lsp_tools.format_purpose = FormatPurpose::Selection;
    editor.action_snapshot = Some(editor.document_snapshot());
    editor.handle_format_result(Ok(Vec::new()));
    assert_eq!(editor.status, "Selection is already formatted");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::Document);
    assert!(editor.action_snapshot.is_none());

    editor.lsp_tools.format_purpose = FormatPurpose::OnType;
    editor.handle_format_result(Ok(Vec::new()));
    assert_eq!(editor.status, "No on-type edits");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::OnType);

    editor.lsp_tools.format_purpose = FormatPurpose::OnPaste;
    editor.handle_format_result(Ok(Vec::new()));
    assert_eq!(editor.status, "Pasted text already formatted");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::OnPaste);

    editor.lsp_tools.format_purpose = FormatPurpose::Save;
    editor.handle_format_result(Ok(Vec::new()));
    assert_eq!(editor.status, "Saved (already formatted)");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::Document);

    editor.lsp_tools.format_purpose = FormatPurpose::Document;
    editor.handle_format_result(Err("server failed".to_owned()));
    assert_eq!(editor.status, "Format failed: server failed");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::Document);

    let base = temp_dir("format-save");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("main.rs");
    fs::write(&file, "let value = 1;").unwrap();
    let file = canonical(&file);
    let mut saved = editor_for_file(
        file.clone(),
        "let value = 1;".to_owned(),
        &config_dir,
        test_config(),
    );
    saved.workspace.open(&root).unwrap();
    saved.format_on_save_pending = Some(file.clone());
    saved.lsp_tools.format_purpose = FormatPurpose::Save;
    saved.handle_format_result(Err("timed out".to_owned()));
    assert_eq!(saved.status, "Saved (format failed: timed out)");
    assert_eq!(saved.lsp_tools.format_purpose, FormatPurpose::Document);

    saved.lines[0] = "let value = 2;".to_owned();
    saved.modified = true;
    saved.format_on_save_pending = Some(file.clone());
    saved.lsp_tools.format_purpose = FormatPurpose::Save;
    saved.action_snapshot = Some(saved.document_snapshot());
    let edit = lsp::DocumentEdit {
        uri: lsp::path_to_uri(&file),
        version: None,
        edits: vec![(
            lsp::TextEditRange {
                start: LspPosition { line: 0, character: 0 },
                end: LspPosition { line: 0, character: 3 },
            },
            "const".to_owned(),
        )],
    };
    saved.handle_format_result(Ok(vec![edit]));
    assert_eq!(
        saved.status,
        format!("Saved and formatted {}", file.display())
    );
    assert_eq!(saved.lines, ["const value = 2;"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), "const value = 2;");
    assert!(!saved.modified);
    assert_eq!(saved.lsp_tools.format_purpose, FormatPurpose::Document);
    assert!(saved.action_snapshot.is_none());

    drop(saved);
    cleanup(&base);
}

#[test]
fn action_previews_are_atomic_and_reject_stale_open_or_closed_documents() {
    let base = temp_dir("action-preview");
    let root = base.join("workspace");
    let config_dir = base.join("config");
    fs::create_dir_all(&root).unwrap();
    let a_path = root.join("a.rs");
    let b_path = root.join("b.rs");
    fs::write(&a_path, "fn rename_me() {}\n").unwrap();
    fs::write(&b_path, "let x = rename_me();\n").unwrap();
    let a_path = canonical(&a_path);
    let b_path = canonical(&b_path);
    let mut editor = editor_for_file(
        a_path.clone(),
        "fn rename_me() {}\n".to_owned(),
        &config_dir,
        test_config(),
    );
    editor.workspace.open(&root).unwrap();
    let a_uri = lsp::path_to_uri(&a_path);
    let b_uri = lsp::path_to_uri(&b_path);
    let edits = vec![
        lsp::DocumentEdit {
            uri: a_uri.clone(),
            version: None,
            edits: vec![(
                lsp::TextEditRange {
                    start: LspPosition { line: 0, character: 3 },
                    end: LspPosition { line: 0, character: 12 },
                },
                "renamed".to_owned(),
            )],
        },
        lsp::DocumentEdit {
            uri: b_uri.clone(),
            version: None,
            edits: vec![(
                lsp::TextEditRange {
                    start: LspPosition { line: 0, character: 8 },
                    end: LspPosition { line: 0, character: 17 },
                },
                "renamed".to_owned(),
            )],
        },
    ];

    editor
        .preview_or_apply_action("Rename".to_owned(), edits.clone())
        .unwrap();
    assert_eq!(editor.status, "Review Rename changes before applying");
    assert!(editor.lsp_tools.edit_preview.is_some());
    assert_eq!(editor.lines.join("\n"), "fn rename_me() {}\n");
    assert_eq!(editor.tabs.len(), 1);
    assert_eq!(fs::read_to_string(&a_path).unwrap(), "fn rename_me() {}\n");
    assert_eq!(fs::read_to_string(&b_path).unwrap(), "let x = rename_me();\n");
    let texts = render_window(&mut editor, |editor, ctx| editor.show_edit_preview(ctx));
    for expected in [
        "Edit preview",
        "Rename",
        "Apply changes",
        "Cancel",
        "Red: removals   Green: additions. Nothing changes until you apply.",
        "- fn rename_me()",
        "+ fn renamed()",
    ] {
        assert!(texts.contains(expected), "missing preview text {expected:?}\n{texts}");
    }

    editor.lines[0].push_str(" // edited");
    let stale = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(
        editor.apply_preview_edits(stale.preview).unwrap_err(),
        "Documents changed before the edit could be applied; try again"
    );
    editor.lines[0] = "fn rename_me() {}".to_owned();

    editor
        .preview_or_apply_action("Rename".to_owned(), edits.clone())
        .unwrap();
    fs::write(&b_path, "let x = rename_me(); // changed on disk\n").unwrap();
    let stale = editor.lsp_tools.edit_preview.take().unwrap();
    let error = editor.apply_preview_edits(stale.preview).unwrap_err();
    assert!(
        error.contains("changed on disk since the preview was created; try again"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(&b_path).unwrap(),
        "let x = rename_me(); // changed on disk\n"
    );
    assert_eq!(editor.lines.join("\n"), "fn rename_me() {}\n");
    fs::write(&b_path, "let x = rename_me();\n").unwrap();

    editor
        .preview_or_apply_action("Rename".to_owned(), edits.clone())
        .unwrap();
    let preview = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(editor.apply_preview_edits(preview.preview).unwrap(), 2);
    assert_eq!(editor.lines.join("\n"), "fn renamed() {}\n");
    assert_eq!(editor.file.as_ref(), Some(&a_path));
    assert_eq!(editor.tabs.len(), 2);
    let b_document = editor
        .tabs
        .iter()
        .find(|(_, document)| document.file.as_ref() == Some(&b_path))
        .map(|(_, document)| document.lines.join("\n"))
        .unwrap();
    assert_eq!(b_document, "let x = renamed();\n");
    assert_eq!(fs::read_to_string(&a_path).unwrap(), "fn rename_me() {}\n");
    assert_eq!(fs::read_to_string(&b_path).unwrap(), "let x = rename_me();\n");

    editor
        .preview_or_apply_action("Nothing".to_owned(), Vec::new())
        .unwrap();
    assert_eq!(editor.status, "Nothing: no changes needed");
    assert!(editor.lsp_tools.edit_preview.is_none());
    assert!(editor.lsp_tools.pending_action_title.is_none());

    let versioned = vec![lsp::DocumentEdit {
        uri: a_uri,
        version: Some(999),
        edits: edits[0].edits.clone(),
    }];
    editor
        .preview_or_apply_action("Rename".to_owned(), versioned)
        .unwrap();
    let preview = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(
        editor.apply_preview_edits(preview.preview).unwrap_err(),
        "A document changed since the language server computed the edits"
    );
    assert_eq!(editor.lines.join("\n"), "fn renamed() {}\n");

    drop(editor);
    cleanup(&base);
}

#[test]
fn managed_install_requires_approval_and_falls_back_offline() {
    let base = temp_dir("managed-install");
    let config_dir = base.join("config");
    let root = base.join("workspace");
    fs::create_dir_all(&root).unwrap();
    let main = root.join("main.rs");
    fs::write(&main, "fn main() {}\n").unwrap();
    let main = canonical(&main);
    let mut editor = editor_for_file(
        main,
        "fn main() {}\n".to_owned(),
        &config_dir,
        test_config(),
    );
    editor.workspace.open(&root).unwrap();
    editor.lsp_tools.install_probe_override = Some(None);
    editor.refresh_install_plan();
    {
        let plan = editor.lsp_tools.install_plan.as_ref().unwrap();
        assert_eq!(plan.language, "rust");
        assert_eq!(plan.server, "rust-analyzer");
        assert_eq!(
            plan.command.as_deref(),
            Some("rustup component add rust-analyzer")
        );
        assert!(plan.installed_program.is_none());
        assert!(!plan.approved);
    }
    editor.run_managed_install();
    assert_eq!(editor.status, "Approve the install command before running it");
    assert!(!editor.terminal.open);

    editor.set_server_install_approval("rust", true);
    assert_eq!(editor.status, "Approved managed installs for rust");
    assert!(editor.lsp_tools.install_plan.as_ref().unwrap().approved);
    let saved = load_editor_config(&config_dir).unwrap();
    assert!(saved.lsp.approved_server_installs.contains(&"rust".to_owned()));

    editor.lsp_tools.install_probe_override = Some(Some(PathBuf::from("C:/mock/rust-analyzer.exe")));
    editor.run_managed_install();
    assert_eq!(editor.status, "rust-analyzer is already installed");

    editor.refresh_install_plan();
    editor.set_server_install_approval("rust", false);
    editor.run_managed_update();
    assert_eq!(
        editor.status,
        "Approve the install/update command before running it"
    );
    editor.set_server_install_approval("rust", true);
    editor.lsp_tools.install_probe_override = Some(None);
    editor.run_managed_update();
    assert_eq!(editor.status, "rust-analyzer is not installed; run install first");

    editor.lsp_tools.install_probe_override = Some(None);
    fs::remove_dir_all(&root).unwrap();
    editor.run_managed_install();
    assert!(
        editor.status.starts_with("Managed install failed:"),
        "{}",
        editor.status
    );
    let message = editor.lsp_tools.install_message.as_deref().unwrap();
    assert!(
        message.contains("Offline fallback: could not run install command"),
        "{message}"
    );

    editor.lsp_tools.language_status_open = true;
    let texts = render_window(&mut editor, |editor, ctx| editor.show_language_status(ctx));
    editor.lsp_tools.language_status_open = false;
    for expected in [
        "Language status",
        "LSP: no server",
        "Rust · No server",
        "formatter rustfmt · spaces",
        "Capabilities (0)",
        "No advertised capabilities yet.",
        "Server: rust-analyzer",
        "Not installed on PATH (offline fallback available)",
        "Approve managed install for this language",
        "Run install",
        "Run update",
        "Cancel pending requests",
    ] {
        assert!(texts.contains(expected), "missing language status text {expected:?}\n{texts}");
    }

    let readme_root = base.join("readme-workspace");
    let readme_config = base.join("readme-config");
    fs::create_dir_all(&readme_root).unwrap();
    let readme = readme_root.join("README.md");
    fs::write(&readme, "# Readme\n").unwrap();
    let readme = canonical(&readme);
    let mut markdown = editor_for_file(
        readme,
        "# Readme\n".to_owned(),
        &readme_config,
        test_config(),
    );
    markdown.workspace.open(&readme_root).unwrap();
    markdown.lsp_tools.install_probe_override = Some(None);
    markdown.refresh_install_plan();
    {
        let plan = markdown.lsp_tools.install_plan.as_ref().unwrap();
        assert_eq!(plan.language, "markdown");
        assert_eq!(plan.server, "marksman");
        assert!(plan.command.is_none());
    }
    markdown.set_server_install_approval("markdown", true);
    markdown.run_managed_install();
    assert_eq!(
        markdown.status,
        "Offline fallback: install the server manually and retry LSP"
    );
    assert_eq!(
        markdown.lsp_tools.install_message.as_deref(),
        Some("No offline install command is available for this server.")
    );

    drop(markdown);
    drop(editor);
    cleanup(&base);
}

#[test]
fn fixture_selection_hierarchy_formatting_and_code_actions() {
    let env = fixture_env("fixture-actions");
    let mut editor = fixture_editor(&env);
    let (uri, version) = editor.lsp.active_document_key().unwrap();
    assert_eq!(version, 1);
    assert!(editor.lsp.document_version_matches(&uri, version));
    assert!(!editor.lsp.document_version_matches(&uri, version + 1));
    let stale_edits = vec![lsp::DocumentEdit {
        uri: uri.clone(),
        version: Some(version + 99),
        edits: vec![(
            lsp::TextEditRange {
                start: LspPosition { line: 0, character: 0 },
                end: LspPosition { line: 0, character: 4 },
            },
            "stale".to_owned(),
        )],
    }];
    editor
        .preview_or_apply_action("Stale".to_owned(), stale_edits)
        .unwrap();
    let preview = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(
        editor.apply_preview_edits(preview.preview).unwrap_err(),
        "A document changed since the language server computed the edits"
    );
    assert_eq!(editor.lines[0], "fn fixture() {}");

    editor.mode = Mode::Insert;
    editor.selection_anchor = None;
    editor.row = 0;
    editor.col = 4;
    editor.request_selection_range_expansion(true);
    wait_editor_lsp(&mut editor, "selection fixture", |editor| {
        editor.lsp_tools.selection_pending.is_none()
            && editor.selected_text().as_deref() == Some("fixture")
    });
    editor.request_selection_range_expansion(true);
    wait_editor_lsp(&mut editor, "selection fn fixture", |editor| {
        editor.lsp_tools.selection_pending.is_none()
            && editor.selected_text().as_deref() == Some("fn fixture")
    });
    editor.request_selection_range_expansion(true);
    wait_editor_lsp(&mut editor, "selection full line", |editor| {
        editor.lsp_tools.selection_pending.is_none()
            && editor.selected_text().as_deref() == Some("fn fixture() {}")
    });
    editor.request_selection_range_expansion(true);
    wait_editor_lsp(&mut editor, "selection expansion stop", |editor| {
        editor.lsp_tools.selection_pending.is_none()
            && editor.selected_text().as_deref() == Some("fn fixture() {}")
    });
    editor.request_selection_range_expansion(false);
    wait_editor_lsp(&mut editor, "selection inward fn fixture", |editor| {
        editor.lsp_tools.selection_pending.is_none()
            && editor.selected_text().as_deref() == Some("fn fixture")
    });
    editor.request_selection_range_expansion(false);
    wait_editor_lsp(&mut editor, "selection inward fixture", |editor| {
        editor.lsp_tools.selection_pending.is_none()
            && editor.selected_text().as_deref() == Some("fixture")
    });
    editor.request_selection_range_expansion(false);
    wait_editor_lsp(&mut editor, "selection shrink stop", |editor| {
        editor.lsp_tools.selection_pending.is_none()
            && editor.selected_text().as_deref() == Some("fixture")
    });

    editor.selection_anchor = None;
    editor.row = 0;
    editor.col = 4;
    editor.request_hierarchy(HierarchyKind::Call);
    assert_eq!(editor.status, "Preparing call hierarchy...");
    assert!(editor.lsp_tools.hierarchy.open);
    wait_editor_lsp(&mut editor, "call hierarchy", |editor| {
        !editor.lsp_tools.hierarchy.loading
            && editor.lsp_tools.hierarchy.roots.len() == 1
            && editor.lsp_tools.hierarchy.incoming.len() == 1
    });
    assert_eq!(editor.lsp_tools.hierarchy.roots[0].name, "fixture");
    assert_eq!(editor.lsp_tools.hierarchy.roots[0].detail, "fn fixture()");
    assert_eq!(editor.lsp_tools.hierarchy.incoming[0].item.name, "caller");
    assert_eq!(editor.lsp_tools.hierarchy.incoming[0].from_ranges.len(), 1);
    let texts = render_window(&mut editor, |editor, ctx| editor.show_hierarchy(ctx));
    for expected in [
        "Call hierarchy",
        "Incoming calls (1)",
        "fixture",
        "caller",
        "Open",
        "Refresh",
    ] {
        assert!(texts.contains(expected), "missing hierarchy text {expected:?}\n{texts}");
    }
    editor.lsp_tools.hierarchy.open = false;

    editor.request_hierarchy(HierarchyKind::Type);
    assert_eq!(editor.status, "Preparing type hierarchy...");
    wait_editor_lsp(&mut editor, "type hierarchy", |editor| {
        !editor.lsp_tools.hierarchy.loading
            && editor.lsp_tools.hierarchy.roots.len() == 1
            && editor.lsp_tools.hierarchy.supertypes.len() == 1
    });
    assert_eq!(editor.lsp_tools.hierarchy.roots[0].name, "Fixture");
    assert_eq!(editor.lsp_tools.hierarchy.roots[0].detail, "struct Fixture");
    assert_eq!(editor.lsp_tools.hierarchy.supertypes[0].name, "Base");
    assert_eq!(editor.lsp_tools.hierarchy.supertypes[0].detail, "trait Base");
    let texts = render_window(&mut editor, |editor, ctx| editor.show_hierarchy(ctx));
    for expected in ["Type hierarchy", "Supertypes (1)", "Base"] {
        assert!(texts.contains(expected), "missing type hierarchy text {expected:?}\n{texts}");
    }
    editor.lsp_tools.hierarchy.open = false;

    editor.selection_anchor = None;
    editor.row = 0;
    editor.col = 0;
    let mut before = editor.lines[0].clone();
    editor.request_editor_action(true);
    assert_eq!(editor.status, "Formatting document...");
    let result = wait_lsp_take(&mut editor, "format document", |lsp| lsp.take_format());
    editor.handle_format_result(result);
    assert_eq!(editor.status, "Document formatted");
    before = format!("formatted{}", &before[4..]);
    assert_eq!(editor.lines[0], before);
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::Document);

    select_chars(&mut editor, pos(0, 0), pos(0, 4));
    editor.format_selection();
    assert_eq!(editor.status, "Formatting selection...");
    let result = wait_lsp_take(&mut editor, "format selection", |lsp| lsp.take_format());
    editor.handle_format_result(result);
    assert_eq!(editor.status, "Formatted selection");
    before = format!("range-formatted{}", &before[4..]);
    assert_eq!(editor.lines[0], before);

    editor.selection_anchor = None;
    editor.row = 0;
    editor.col = 4;
    editor.config.lsp.format_on_type = true;
    editor.maybe_format_on_type(";");
    let result = wait_lsp_take(&mut editor, "format on type", |lsp| lsp.take_format());
    editor.handle_format_result(result);
    assert_eq!(editor.status, "Formatted after typing");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::OnType);
    before = format!("typed-format{}", &before[4..]);
    assert_eq!(editor.lines[0], before);
    editor.lsp_tools.format_purpose = FormatPurpose::Document;

    editor.config.lsp.format_on_paste = true;
    editor.maybe_format_on_paste();
    let result = wait_lsp_take(&mut editor, "format on paste", |lsp| lsp.take_format());
    editor.handle_format_result(result);
    assert_eq!(editor.status, "Formatted pasted text");
    assert_eq!(editor.lsp_tools.format_purpose, FormatPurpose::OnPaste);
    before = format!("formatted{}", &before[4..]);
    assert_eq!(editor.lines[0], before);
    editor.lsp_tools.format_purpose = FormatPurpose::Document;

    editor.selection_anchor = None;
    editor.row = 0;
    editor.col = 4;
    editor.request_editor_action(false);
    assert_eq!(editor.status, "Finding code actions...");
    let actions = wait_lsp_take(&mut editor, "quick fixes", |lsp| lsp.take_quick_fix()).unwrap();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].title, "Fix E001");
    assert_eq!(actions[1].title, "Resolve fixture action");
    assert!(actions[1].resolvable);
    editor.quick_fixes = actions.clone();
    editor.quick_fixes_open = true;
    let texts = render_window(&mut editor, |editor, ctx| editor.show_quick_fixes(ctx));
    for expected in [
        "Code actions",
        "Source actions",
        "Organize imports",
        "Fix all",
        "Refactor extract",
        "Fix E001",
        "Resolve fixture action",
        "All edits are previewed before they are applied.",
    ] {
        assert!(texts.contains(expected), "missing quick fix text {expected:?}\n{texts}");
    }
    editor.quick_fixes_open = false;

    editor.resolve_or_preview_action(&actions[0]);
    assert_eq!(editor.status, "Review Fix E001 changes before applying");
    assert_eq!(editor.lsp_tools.edit_preview.as_ref().unwrap().title, "Fix E001");
    let preview = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(editor.apply_preview_edits(preview.preview).unwrap(), 1);
    before = format!("fixed{}", &before[4..]);
    assert_eq!(editor.lines[0], before);

    editor.resolve_or_preview_action(&actions[1]);
    assert_eq!(
        editor.lsp_tools.pending_action_title.as_deref(),
        Some("Resolve fixture action")
    );
    let resolved =
        wait_lsp_take(&mut editor, "resolve action", |lsp| lsp.take_code_action_resolved()).unwrap();
    assert_eq!(resolved[0].edits[0].1, "resolved");
    let title = editor
        .lsp_tools
        .pending_action_title
        .clone()
        .unwrap_or_else(|| "Code action".to_owned());
    editor.preview_or_apply_action(title, resolved).unwrap();
    assert_eq!(
        editor.status,
        "Review Resolve fixture action changes before applying"
    );
    let preview = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(editor.apply_preview_edits(preview.preview).unwrap(), 1);
    before = format!("resolved{}", &before[4..]);
    assert_eq!(editor.lines[0], before);

    editor.request_organize_imports();
    assert_eq!(editor.status, "Organizing imports...");
    let organized =
        wait_lsp_take(&mut editor, "organize imports", |lsp| lsp.take_organize_imports())
            .unwrap();
    assert_eq!(organized[0].title, "Organize imports");
    let title = organized[0].title.clone();
    let edits = organized[0].edits.clone().unwrap();
    editor.preview_or_apply_action(title, edits).unwrap();
    assert_eq!(editor.status, "Review Organize imports changes before applying");
    let preview = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(editor.apply_preview_edits(preview.preview).unwrap(), 1);
    before = format!("organized{}", &before[4..]);
    assert_eq!(editor.lines[0], before);

    editor.request_source_action_kind("source.fixAll", "Fix all");
    assert_eq!(editor.status, "Fix all...");
    assert_eq!(editor.lsp_tools.pending_action_title.as_deref(), Some("Fix all"));
    let fix_all = wait_lsp_take(&mut editor, "fix all", |lsp| lsp.take_quick_fix()).unwrap();
    assert_eq!(fix_all[0].title, "Fix all");
    editor.resolve_or_preview_action(&fix_all[0]);
    assert_eq!(editor.status, "Review Fix all changes before applying");
    let preview = editor.lsp_tools.edit_preview.take().unwrap();
    assert_eq!(editor.apply_preview_edits(preview.preview).unwrap(), 1);
    before = format!("fixed-all{}", &before[4..]);
    assert_eq!(editor.lines[0], before);

    editor.preview_or_apply_action("Nothing".to_owned(), Vec::new()).unwrap();
    assert_eq!(editor.status, "Nothing: no changes needed");
    assert!(editor.lsp_tools.edit_preview.is_none());
    assert!(editor.lsp_tools.pending_action_title.is_none());

    drop(editor);
    cleanup(&env.base);
}

#[test]
fn fixture_diagnostics_panel_terminal_restart_clear_and_language_status() {
    let env = fixture_env("fixture-diagnostics");
    let mut editor = fixture_editor(&env);
    let output = editor.terminal.pending_output_for_test().to_owned();
    for expected in [
        "[LSP] 3 problem(s), 1 error(s), 1 warning(s) in main.rs",
        "main.rs:1:4 error: mismatched types expected u32",
        "main.rs:2:5 warning: unused variable",
        "main.rs:2:13 info: inferred type",
    ] {
        assert!(output.contains(expected), "missing terminal output {expected:?}\n{output}");
    }
    let visible = editor.visible_problem_locations();
    assert_eq!(visible.len(), 3);
    assert_eq!(visible[0].1.severity, 1);
    assert_eq!(visible[1].1.severity, 2);
    assert_eq!(visible[2].1.severity, 3);
    let clipboard = editor.diagnostic_clipboard_text(Some(&visible[0].0), &visible[0].1);
    assert!(clipboard.starts_with(&format!(
        "{}:1:4 [severity=1, source=fixture-ls, code=E001] mismatched types\nexpected u32",
        visible[0].0.display()
    )));
    assert!(clipboard.contains("\n  related: declared here (file:///"));

    editor.diagnostics_open = true;
    editor.problems_workspace_scope = true;
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    for expected in [
        "Problems",
        "Active file",
        "All workspace folders",
        "Show ignored",
        "Clear workspace diagnostics",
        "Errors (1)",
        "Warnings (1)",
        "Info (1)",
        "Hints (0)",
        "Inline severity styling",
        "main.rs:1:4  [Error, fixture-ls, E001, unnecessary]  mismatched types  (+1 line(s))",
        "expected u32",
        "Related information (1)",
        "→ declared here (main.rs)",
        "main.rs:2:5  [Warning, linter, W002, deprecated]  unused variable",
        "main.rs:2:13  [Info, fixture-ls, H003]  inferred type",
        "Quick Fix",
        "Copy",
        "Ignore",
    ] {
        assert!(texts.contains(expected), "missing panel text {expected:?}\n{texts}");
    }

    let mut output_before = editor.terminal.pending_output_for_test().len();
    editor.problems_filters[1] = false;
    editor.sync_lsp_diagnostics();
    let emitted = editor.terminal.pending_output_for_test()[output_before..].to_owned();
    assert!(
        emitted.contains("[LSP] 2 problem(s), 1 error(s) in main.rs"),
        "{emitted}"
    );
    assert!(emitted.contains("mismatched types expected u32"));
    assert!(emitted.contains("inferred type"));
    assert!(!emitted.contains("unused variable"));
    assert_eq!(editor.visible_problem_locations().len(), 2);
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(texts.contains("main.rs:1:4  [Error, fixture-ls, E001, unnecessary]"));
    assert!(!texts.contains("unused variable"));
    editor.problems_filters[1] = true;
    output_before = editor.terminal.pending_output_for_test().len();
    editor.sync_lsp_diagnostics();
    assert!(
        editor.terminal.pending_output_for_test()[output_before..]
            .contains("[LSP] 3 problem(s), 1 error(s), 1 warning(s) in main.rs")
    );
    assert_eq!(editor.visible_problem_locations().len(), 3);

    output_before = editor.terminal.pending_output_for_test().len();
    editor.lsp_tools.diagnostic_source_filter = "linter".to_owned();
    editor.sync_lsp_diagnostics();
    let emitted = editor.terminal.pending_output_for_test()[output_before..].to_owned();
    assert!(
        emitted.contains("[LSP] 1 problem(s), 1 warning(s) in main.rs"),
        "{emitted}"
    );
    assert!(emitted.contains("unused variable"));
    assert!(!emitted.contains("mismatched types"));
    assert_eq!(editor.visible_problem_locations().len(), 1);
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(texts.contains("Errors (0)"));
    assert!(texts.contains("Warnings (1)"));
    assert!(texts.contains("Info (0)"));
    assert!(texts.contains("main.rs:2:5  [Warning, linter, W002, deprecated]  unused variable"));
    editor.lsp_tools.diagnostic_source_filter.clear();

    output_before = editor.terminal.pending_output_for_test().len();
    editor.lsp_tools.diagnostic_text_filter = "E001".to_owned();
    editor.sync_lsp_diagnostics();
    let emitted = editor.terminal.pending_output_for_test()[output_before..].to_owned();
    assert!(
        emitted.contains("[LSP] 1 problem(s), 1 error(s) in main.rs"),
        "{emitted}"
    );
    assert!(emitted.contains("mismatched types expected u32"));
    assert_eq!(editor.visible_problem_locations().len(), 1);
    editor.lsp_tools.diagnostic_text_filter.clear();
    editor.sync_lsp_diagnostics();
    assert_eq!(editor.visible_problem_locations().len(), 3);

    output_before = editor.terminal.pending_output_for_test().len();
    editor.set_ignore_rule("code:w002", IgnoreScope::Session, true);
    editor.sync_lsp_diagnostics();
    let emitted = editor.terminal.pending_output_for_test()[output_before..].to_owned();
    assert!(emitted.contains("[LSP] 2 problem(s), 1 error(s) in main.rs"), "{emitted}");
    assert!(!emitted.contains("unused variable"));
    assert_eq!(editor.visible_problem_locations().len(), 2);
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(texts.contains("1 ignored"));
    assert!(texts.contains("Warnings (0)"));
    assert!(texts.contains("Info (1)"));
    assert!(!texts.contains("unused variable"));
    editor.lsp_tools.show_ignored_diagnostics = true;
    output_before = editor.terminal.pending_output_for_test().len();
    editor.sync_lsp_diagnostics();
    assert!(
        editor.terminal.pending_output_for_test()[output_before..]
            .contains("[LSP] 3 problem(s), 1 error(s), 1 warning(s) in main.rs")
    );
    assert_eq!(editor.visible_problem_locations().len(), 3);
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(texts.contains("1 ignored"));
    assert!(texts.contains("Warnings (1)"));
    assert!(texts.contains("main.rs:2:5  [Warning, linter, W002, deprecated, ignored]  unused variable"));
    editor.lsp_tools.show_ignored_diagnostics = false;
    editor.set_ignore_rule("code:w002", IgnoreScope::Session, false);
    output_before = editor.terminal.pending_output_for_test().len();
    editor.sync_lsp_diagnostics();
    assert_eq!(editor.terminal.pending_output_for_test().len(), output_before);
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(!texts.contains("1 ignored"));

    editor.lsp_tools.install_probe_override = Some(None);
    editor.lsp_tools.language_status_open = true;
    let texts = render_window(&mut editor, |editor, ctx| editor.show_language_status(ctx));
    editor.lsp_tools.language_status_open = false;
    for expected in [
        "Language status",
        "Rust · fixture-ls",
        "LSP: connected",
        "formatter rustfmt · spaces",
        "Capabilities (",
        "semantic tokens",
        "code lens",
        "folding ranges",
        "document links",
        "call hierarchy",
        "type hierarchy",
        "selection ranges",
        "incremental sync",
        "Workspace folders negotiated: 1",
        "Server: rust-analyzer",
        "Not installed on PATH (offline fallback available)",
        "Approve managed install for this language",
        "Edit LSP JSON",
        "Restart server",
    ] {
        assert!(texts.contains(expected), "missing language status text {expected:?}\n{texts}");
    }

    let output_before_restart = editor.terminal.pending_output_for_test().len();
    let revision = editor.lsp.diagnostic_revision();
    editor.action_snapshot = Some(editor.document_snapshot());
    editor.format_on_save_pending = Some(env.file.clone());
    editor.restart_language_server();
    assert_eq!(editor.status, "Restarting language server...");
    assert!(editor.action_snapshot.is_none());
    assert!(editor.format_on_save_pending.is_none());
    wait_editor_lsp(&mut editor, "restart fixture", |editor| {
        editor.lsp.state == LspStatus::Connected
            && editor.lsp.diagnostics().len() == 3
            && editor.lsp.diagnostic_revision() > revision
            && editor.visible_problem_locations().len() == 3
    });
    for _ in 0..10 {
        pump_editor_lsp(&mut editor);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        editor.terminal.pending_output_for_test().len(),
        output_before_restart,
        "restart emitted transient or duplicate terminal diagnostics: {:?}",
        &editor.terminal.pending_output_for_test()[output_before_restart..]
    );
    let initializes = transcript_messages(&env.log)
        .iter()
        .filter(|message| message["method"] == "initialize")
        .count();
    assert!(initializes >= 2, "expected re-initialize after restart, got {initializes}");

    let output_before_clear = editor.terminal.pending_output_for_test().len();
    editor.clear_workspace_diagnostics();
    assert_eq!(editor.status, "Cleared workspace diagnostics");
    assert!(editor.lsp.diagnostics().is_empty());
    assert!(editor.visible_problem_locations().is_empty());
    let emitted = editor.terminal.pending_output_for_test()[output_before_clear..].to_owned();
    assert!(emitted.contains("[LSP] Cleared workspace diagnostics"), "{emitted}");
    let output_before_sync = editor.terminal.pending_output_for_test().len();
    editor.sync_lsp_diagnostics();
    let emitted = editor.terminal.pending_output_for_test()[output_before_sync..].to_owned();
    assert!(emitted.contains("[LSP] No problems reported in main.rs"), "{emitted}");
    let texts = render_window(&mut editor, |editor, ctx| editor.show_diagnostics(ctx));
    assert!(texts.contains("No workspace diagnostics reported. Open a workspace and a supported file."));
    assert!(texts.contains("Errors (0)"));
    assert!(texts.contains("Warnings (0)"));
    assert!(texts.contains("Info (0)"));
    assert!(texts.contains("Hints (0)"));

    drop(editor);
    cleanup(&env.base);
}

#[test]
fn format_action_reports_unsupported_language_server_capabilities() {
    let base = temp_dir("unsupported-format");
    let config_dir = base.join("config");
    let mut editor = editor_with_dir(&config_dir);
    let _commands = editor.lsp.signature_connection_for_test();
    editor.lsp.set_capabilities_for_test(lsp::ServerCapabilities {
        completion: true,
        ..Default::default()
    });
    editor.request_editor_action(true);
    assert_eq!(
        editor.status,
        "Formatting is not supported by the active language server"
    );
    assert!(editor.action_snapshot.is_none());
    assert!(editor.format_on_save_pending.is_none());
    drop(editor);
    cleanup(&base);
}

#[test]
fn server_actions_require_an_active_language_server() {
    let base = temp_dir("no-server-actions");
    let config_dir = base.join("config");
    let mut editor = editor_with_dir(&config_dir);
    editor.request_editor_action(true);
    assert_eq!(editor.status, "This action requires an active language server");
    assert!(editor.action_snapshot.is_none());
    editor.request_editor_action(false);
    assert_eq!(editor.status, "This action requires an active language server");
    editor.request_organize_imports();
    assert_eq!(editor.status, "Organize imports requires an active language server or provider");
    assert!(editor.action_snapshot.is_none());
    editor.request_source_action_kind("source.fixAll", "Fix all");
    assert_eq!(editor.status, "Fix all requires an active language server or provider");
    assert!(editor.lsp_tools.pending_action_title.is_none());
    editor.format_selection();
    assert_eq!(editor.status, "Format selection requires an active language server or provider");
    editor.request_hierarchy(HierarchyKind::Call);
    assert_eq!(editor.status, "Language server unavailable for hierarchy");
    editor.request_hierarchy(HierarchyKind::Type);
    assert_eq!(editor.status, "Language server unavailable for hierarchy");
    drop(editor);
    cleanup(&base);
}

#[test]
fn document_features_render_fold_and_execute_commands() {
    let env = fixture_env("fixture-document-features");
    let mut editor = fixture_editor(&env);
    wait_editor_lsp(&mut editor, "fixture document features", |editor| {
        editor.lsp.semantic_tokens().len() == 3
            && editor.lsp.code_lenses().len() == 1
            && editor.lsp.folding_ranges().len() == 1
            && editor.lsp.document_links().len() == 1
            && editor
                .active_folds()
                .iter()
                .any(|fold| fold.start == 0 && fold.end == 1)
    });

    let colors = editor
        .semantic_colors_for_row(0)
        .expect("semantic tokens should color the first fixture line");
    assert_eq!(colors[3], Some(editor.palette.keyword));
    assert_eq!(colors[4], Some(editor.palette.keyword));
    assert_eq!(colors[7], Some(editor.palette.accent));
    assert_eq!(colors[2], None);
    assert_eq!(colors[5], None);
    let colors = editor
        .semantic_colors_for_row(1)
        .expect("semantic tokens should color the second fixture line");
    assert_eq!(colors[0], Some(editor.palette.text));

    let link = editor
        .document_link_at(pos(0, 0))
        .expect("document link at start of first line");
    assert_eq!(link.target.as_deref(), Some("https://example.com/fixture"));
    assert!(editor.document_link_at(pos(0, 1)).is_some());
    assert!(editor.document_link_at(pos(0, 2)).is_none());
    assert_eq!(editor.document_links_on_row(0).len(), 1);
    assert!(editor.document_links_on_row(1).is_empty());

    let lenses = editor.code_lens_items_on_row(0);
    assert_eq!(lenses.len(), 1);
    assert_eq!(lenses[0].title, "1 reference");
    assert_eq!(
        lenses[0].command.as_ref().map(|(command, _)| command.as_str()),
        Some("fixture.run")
    );
    editor.mode = Mode::Insert;
    editor.selection_anchor = None;
    editor.row = 0;
    editor.col = 0;
    editor.run_code_lens_at_cursor();
    assert_eq!(editor.status, "Running code lens: 1 reference");
    wait_editor_lsp(&mut editor, "fixture execute command", |editor| {
        editor.status == "Language server command executed"
    });
    assert!(transcript_messages(&env.log).iter().any(|message| {
        message["method"] == "workspace/executeCommand"
            && message["params"]["command"] == "fixture.run"
    }));

    editor.lsp_tools.language_status_open = true;
    let texts = render_window(&mut editor, |editor, ctx| editor.show_language_status(ctx));
    editor.lsp_tools.language_status_open = false;
    assert!(
        texts.contains(
            "Document features: 3 semantic tokens · 1 code lenses · 1 folding ranges · 1 document links"
        ),
        "missing document feature counts\n{texts}"
    );
    let ctx = egui::Context::default();
    let raw_input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 900.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw_input.clone(), |ui| editor.show_editor(ui, &ctx));
    output.textures_delta.clear();
    output = ctx.run_ui(raw_input, |ui| editor.show_editor(ui, &ctx));
    output.textures_delta.clear();
    let texts = painted_texts(&output).join("\n");
    assert!(texts.contains("1 reference"), "code lens not painted\n{texts}");

    let width = 900.0;
    let wrapped = editor.wrapped_lines(width);
    assert!(
        wrapped
            .materialized()
            .is_some_and(|lines| lines.iter().any(|line| line.row == 1))
    );
    assert!(editor.toggle_function_fold(0));
    let wrapped = editor.wrapped_lines(width);
    assert!(
        wrapped
            .materialized()
            .is_some_and(|lines| lines.iter().all(|line| line.row != 1)),
        "LSP folding range should hide collapsed lines"
    );
    assert!(editor.toggle_function_fold(0));
    let wrapped = editor.wrapped_lines(width);
    assert!(
        wrapped
            .materialized()
            .is_some_and(|lines| lines.iter().any(|line| line.row == 1))
    );

    let target = env.root.join("linked.rs");
    fs::write(&target, "alpha\nbeta\ngamma\n").unwrap();
    editor.open_document_link(&lsp::DocumentLinkItem {
        start: LspPosition { line: 2, character: 0 },
        end: LspPosition { line: 2, character: 3 },
        target: Some("linked.rs#L2".to_owned()),
        tooltip: None,
    });
    assert!(
        editor
            .file
            .as_deref()
            .is_some_and(|path| crate::debug::same_path(path, &canonical(&target)))
    );
    assert_eq!(editor.row, 1);
    assert_eq!(editor.status, format!("Opened link {}:2", canonical(&target).display()));

    editor.open_document_link(&lsp::DocumentLinkItem {
        start: LspPosition { line: 0, character: 0 },
        end: LspPosition { line: 0, character: 1 },
        target: Some("missing-file.rs".to_owned()),
        tooltip: None,
    });
    assert!(editor.status.starts_with("Document link target not found:"));

    editor.config.lsp.semantic_tokens = false;
    editor.config.lsp.code_lens = false;
    editor.config.lsp.document_links = false;
    editor.config.lsp.folding_ranges = false;
    editor.sync_lsp_folding_state();
    assert!(editor.semantic_colors_for_row(0).is_none());
    assert!(editor.code_lens_items_on_row(0).is_empty());
    assert!(editor.document_links_on_row(0).is_empty());
    assert!(editor.lsp_function_folds.is_empty());
    drop(editor);
    cleanup(&env.base);
}

#[test]
fn semantic_token_colors_and_link_fragments_cover_modifiers() {
    let mut token = lsp::SemanticToken {
        line: 0,
        start: 0,
        length: 1,
        token_type: "variable".to_owned(),
        modifiers: Vec::new(),
    };
    let editor = EditorApp::new(None, String::new(), String::new());
    let palette = editor.palette;
    assert_eq!(
        super::lsp_ui::semantic_token_color(&token, &palette),
        palette.text
    );
    token.modifiers.push("readonly".to_owned());
    assert_eq!(
        super::lsp_ui::semantic_token_color(&token, &palette),
        palette.muted
    );
    token.token_type = "keyword".to_owned();
    token.modifiers = vec!["deprecated".to_owned()];
    assert_eq!(
        super::lsp_ui::semantic_token_color(&token, &palette),
        palette.muted
    );
    token.token_type = "type".to_owned();
    token.modifiers.clear();
    assert_eq!(
        super::lsp_ui::semantic_token_color(&token, &palette),
        palette.type_color
    );
    assert_eq!(super::lsp_ui::link_fragment_line("L12"), Some(12));
    assert_eq!(super::lsp_ui::link_fragment_line("l12-L15"), Some(12));
    assert_eq!(super::lsp_ui::link_fragment_line("12"), Some(12));
    assert_eq!(super::lsp_ui::link_fragment_line("L0"), None);
    assert_eq!(super::lsp_ui::link_fragment_line("intro"), None);
}
