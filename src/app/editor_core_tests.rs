use super::commands::command_definitions;
use super::editing_tools::surround_pair_from_input;
use super::files::{bmp_from_dib, history_diff_lines};
use super::extensions_ui::LanguageExtensionAction;
use super::input_helpers::valid_shortcut;
use super::snippets::{SnippetStop, SnippetTemplate};
use super::*;
use crate::extensions::marketplace::{
    RemoteExtension, RemoteExtensionSource, RemoteLanguage,
};
use similar::ChangeTag;
use std::sync::atomic::Ordering;

fn temp_dir(tag: &str) -> PathBuf {
    let directory = env::temp_dir().join(format!(
        "nova-editor-{tag}-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn default_test_config() -> EditorConfig {
    let mut config = EditorConfig::default();
    config.format_on_save = false;
    config.autosave = false;
    config.backup_history = false;
    config.onboarding_complete = true;
    config
}

fn editor_with_config(directory: &Path, config: EditorConfig) -> EditorApp {
    EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        config,
        Some(directory.to_path_buf()),
    )
}

fn pos(row: usize, col: usize) -> CursorPosition {
    CursorPosition { row, col }
}

fn force_poll(editor: &mut EditorApp) {
    editor.last_disk_poll = Instant::now() - Duration::from_secs(2);
    editor.poll_external_changes();
}

fn press_key(key: Key, modifiers: egui::Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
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

fn painted_texts(output: &egui::FullOutput) -> Vec<String> {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_shape_text(&clipped.shape, &mut texts);
    }
    texts
}

fn make_dib_24() -> Vec<u8> {
    let mut dib = vec![0u8; 44];
    dib[0..4].copy_from_slice(&40u32.to_le_bytes());
    dib[4..8].copy_from_slice(&1i32.to_le_bytes());
    dib[8..12].copy_from_slice(&1i32.to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&24u16.to_le_bytes());
    dib
}

fn stop_text(editor: &EditorApp, stop: &SnippetStop) -> String {
    fn offset(text: &str, row: usize, col: usize) -> usize {
        let mut current_row = 0;
        let mut current_col = 0;
        for (index, ch) in text.chars().enumerate() {
            if current_row == row && current_col == col {
                return index;
            }
            if ch == '\n' {
                current_row += 1;
                current_col = 0;
            } else {
                current_col += 1;
            }
        }
        text.chars().count()
    }
    let joined = editor.lines.join("\n");
    let start = offset(&joined, stop.start.row, stop.start.col);
    let end = offset(&joined, stop.end.row, stop.end.col);
    joined
        .chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}

fn assert_editor_invariants(editor: &EditorApp) {
    assert!(!editor.lines.is_empty(), "lines must never be empty");
    for line in &editor.lines {
        assert!(!line.contains('\n'), "line contains newline: {line:?}");
        assert!(!line.contains('\r'), "line contains carriage return: {line:?}");
    }
    let rows = editor.lines.len();
    let position_ok = |position: CursorPosition| {
        position.row < rows && position.col <= editor.lines[position.row].chars().count()
    };
    assert!(position_ok(editor.cursor_position()));
    if let Some(anchor) = editor.selection_anchor {
        assert!(position_ok(anchor), "selection anchor out of bounds: {anchor:?}");
    }
    for cursor in &editor.extra_cursors {
        assert!(position_ok(*cursor), "extra cursor out of bounds: {cursor:?}");
    }
    for (start, end) in &editor.extra_selections {
        assert!(position_ok(*start), "extra selection start out of bounds: {start:?}");
        assert!(position_ok(*end), "extra selection end out of bounds: {end:?}");
    }
    if let Some(selection) = editor.box_selection {
        assert!(position_ok(selection.anchor), "box anchor out of bounds");
        assert!(position_ok(selection.cursor), "box cursor out of bounds");
    }
}

struct TestRng(u64);

impl TestRng {
    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}

#[test]
fn encodings_roundtrip_and_lossy_latin1_save_status() {
    let text = "café — 世界\nline two\n";
    for encoding in [
        TextEncoding::Utf8,
        TextEncoding::Utf8Bom,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
        TextEncoding::Latin1,
    ] {
        let encoded = tabs::encode_text(text, encoding);
        let (decoded, detected) = tabs::decode_bytes(&encoded);
        assert_eq!(detected, encoding);
        if encoding == TextEncoding::Latin1 {
            assert_eq!(decoded, "café ? ??\nline two\n");
        } else {
            assert_eq!(decoded, text);
        }
    }
    assert_eq!(&tabs::encode_text("hi", TextEncoding::Utf8Bom)[..3], &[0xEF, 0xBB, 0xBF]);
    assert_eq!(&tabs::encode_text("hi", TextEncoding::Utf16Le)[..2], &[0xFF, 0xFE]);
    assert_eq!(&tabs::encode_text("hi", TextEncoding::Utf16Be)[..2], &[0xFE, 0xFF]);
    assert!(!tabs::latin1_is_lossy("café"));
    assert!(tabs::latin1_is_lossy("café —"));

    let directory = temp_dir("encoding");
    let utf16_path = directory.join("utf16.txt");
    fs::write(&utf16_path, tabs::encode_text("hé\r\n", TextEncoding::Utf16Le)).unwrap();
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.open_path(utf16_path.clone());
    assert_eq!(editor.encoding, TextEncoding::Utf16Le);
    assert_eq!(editor.line_ending, LineEnding::CrLf);
    assert_eq!(editor.lines, ["hé", ""]);
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 1;
    editor.insert_text("X");
    assert!(editor.save_to_path_with_format(utf16_path.clone(), false));
    assert!(editor.status.contains("(UTF-16 LE)"));
    assert_eq!(
        fs::read(&utf16_path).unwrap(),
        tabs::encode_text("hXé\r\n", TextEncoding::Utf16Le)
    );

    let bom_path = directory.join("bom.txt");
    fs::write(&bom_path, tabs::encode_text("bom text", TextEncoding::Utf8Bom)).unwrap();
    let mut bom_editor = editor_with_config(&directory, default_test_config());
    bom_editor.open_path(bom_path.clone());
    assert_eq!(bom_editor.encoding, TextEncoding::Utf8Bom);
    bom_editor.mode = Mode::Insert;
    bom_editor.insert_text("!");
    assert!(bom_editor.save_to_path_with_format(bom_path.clone(), false));
    assert!(bom_editor.status.contains("(UTF-8 BOM)"));
    let saved = fs::read(&bom_path).unwrap();
    assert_eq!(&saved[..3], &[0xEF, 0xBB, 0xBF]);
    assert_eq!(&saved[3..], b"!bom text");

    let latin_path = directory.join("latin.txt");
    let mut latin = editor_with_config(&directory, default_test_config());
    latin.lines = vec!["café —".to_owned()];
    latin.mode = Mode::Insert;
    latin.set_encoding(TextEncoding::Latin1);
    assert_eq!(
        latin.status,
        "Converted encoding to ISO-8859-1; characters outside Latin-1 will be saved as ?"
    );
    latin.set_encoding(TextEncoding::Latin1);
    assert_eq!(latin.status, "File encoding is already ISO-8859-1");
    assert!(latin.save_to_path_with_format(latin_path.clone(), false));
    assert!(latin.status.contains("unsupported characters written as ?"));
    assert_eq!(fs::read(&latin_path).unwrap(), b"caf\xE9 ?");

    let mut plain = EditorApp::new(None, "hello".to_owned(), String::new());
    plain.set_encoding(TextEncoding::Utf16Le);
    assert_eq!(plain.status, "Converted encoding to UTF-16 LE");
    assert!(plain.modified);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn line_endings_detect_preserve_and_convert() {
    assert_eq!(tabs::detect_line_ending("a\nb\n"), (LineEnding::Lf, false));
    assert_eq!(tabs::detect_line_ending("a\r\nb"), (LineEnding::CrLf, false));
    assert_eq!(tabs::detect_line_ending("a\rb"), (LineEnding::Cr, false));
    assert_eq!(tabs::detect_line_ending("a\r\nb\n"), (LineEnding::CrLf, true));
    assert_eq!(tabs::detect_line_ending("a\nb\r\n"), (LineEnding::Lf, true));
    assert_eq!(tabs::detect_line_ending(""), (LineEnding::Lf, false));

    let directory = temp_dir("line-endings");
    let crlf_path = directory.join("crlf.txt");
    fs::write(&crlf_path, b"one\r\ntwo\r\n").unwrap();
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.open_path(crlf_path.clone());
    assert_eq!(editor.line_ending, LineEnding::CrLf);
    assert!(!editor.mixed_line_endings);
    assert_eq!(editor.lines, ["one", "two", ""]);
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 0;
    editor.insert_text("X");
    assert!(editor.save_to_path_with_format(crlf_path.clone(), false));
    assert_eq!(fs::read(&crlf_path).unwrap(), b"Xone\r\ntwo\r\n");

    let cr_path = directory.join("cr.txt");
    fs::write(&cr_path, b"a\rb\r").unwrap();
    let mut cr_editor = editor_with_config(&directory, default_test_config());
    cr_editor.open_path(cr_path.clone());
    assert_eq!(cr_editor.line_ending, LineEnding::Cr);
    assert_eq!(cr_editor.lines, ["a", "b", ""]);
    cr_editor.mode = Mode::Insert;
    cr_editor.row = 0;
    cr_editor.col = 1;
    cr_editor.insert_text("X");
    assert!(cr_editor.save_to_path_with_format(cr_path.clone(), false));
    assert_eq!(fs::read(&cr_path).unwrap(), b"aX\rb\r");

    let mixed_path = directory.join("mixed.txt");
    fs::write(&mixed_path, b"a\r\nb\n").unwrap();
    let mut mixed = editor_with_config(&directory, default_test_config());
    mixed.open_path(mixed_path);
    assert_eq!(mixed.line_ending, LineEnding::CrLf);
    assert!(mixed.mixed_line_endings);
    mixed.set_line_ending(LineEnding::CrLf);
    assert_eq!(mixed.status, "Normalized mixed line endings to CRLF");
    assert!(!mixed.mixed_line_endings);
    mixed.set_line_ending(LineEnding::CrLf);
    assert_eq!(mixed.status, "Line endings are already CRLF");
    mixed.set_line_ending(LineEnding::Cr);
    assert_eq!(mixed.status, "Converted line endings to CR");
    assert_eq!(mixed.line_ending, LineEnding::Cr);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn read_only_files_block_save_and_autosave_but_keep_recovery_draft() {
    let directory = temp_dir("readonly");
    let path = directory.join("readonly.txt");
    fs::write(&path, "locked content").unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();

    let mut editor = editor_with_config(&directory, default_test_config());
    editor.open_path(path.clone());
    let canonical = editor.file.clone().unwrap();
    assert!(editor.read_only);
    editor.mode = Mode::Insert;
    editor.insert_text("X");
    let saved = editor.save_to_path_with_format(path.clone(), false);
    let save_status = editor.status.clone();
    let scratch_path = directory.join(&editor.recovery_name);
    let autosave_result = editor.autosave_all().unwrap();
    let autosave_error = autosave_result.map(|error| error.to_string());
    let scratch_exists = scratch_path.is_file();
    let still_modified = editor.modified;
    let disk_unchanged = fs::read_to_string(&path).unwrap();

    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).unwrap();

    assert!(!saved);
    assert_eq!(
        save_status,
        format!("Save failed: {} is read-only", canonical.display())
    );
    assert_eq!(
        autosave_error.as_deref(),
        Some(format!("Autosave skipped: {} is read-only; recovery draft saved", canonical.display()).as_str())
    );
    assert!(scratch_exists);
    assert_eq!(fs::read_to_string(&scratch_path).unwrap(), "Xlocked content");
    assert!(still_modified);
    assert_eq!(disk_unchanged, "locked content");
    assert!(editor.read_only);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn external_watcher_reloads_prompts_keeps_and_handles_deletion() {
    let directory = temp_dir("watcher");
    let path = directory.join("watch.txt");
    fs::write(&path, "disk original").unwrap();
    let config = default_test_config();
    let mut editor = editor_with_config(&directory, config.clone());
    editor.open_path(path.clone());

    fs::write(&path, "disk changed once").unwrap();
    force_poll(&mut editor);
    assert_eq!(editor.lines, ["disk changed once"]);
    assert!(!editor.modified);
    assert!(editor.external_prompt.is_none());
    assert!(editor.status.contains("Reloaded"));
    assert!(editor.status.ends_with("from disk"));

    editor.mode = Mode::Insert;
    editor.lines[0] = "local edit".to_owned();
    editor.modified = true;
    fs::write(&path, "disk changed twice").unwrap();
    force_poll(&mut editor);
    let prompt = editor.external_prompt.as_ref().expect("dirty prompt");
    assert_eq!(prompt.disk_text.as_deref(), Some("disk changed twice"));
    assert_eq!(editor.lines, ["local edit"]);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            events: vec![press_key(Key::Escape, egui::Modifiers::NONE)],
            ..Default::default()
        },
        |ui| editor.show_external_change_dialog(ui.ctx()),
    );
    output.textures_delta.clear();
    assert!(editor.external_prompt.is_none());
    assert_eq!(editor.lines, ["local edit"]);
    assert!(editor.modified);

    fs::write(&path, "disk changed third").unwrap();
    force_poll(&mut editor);
    assert!(editor.external_prompt.is_some());
    editor.resolve_external_change(true);
    assert!(editor.external_prompt.is_none());
    assert_eq!(editor.lines, ["disk changed third"]);
    assert!(!editor.modified);
    assert!(editor.status.contains("Reloaded"));

    fs::remove_file(&path).unwrap();
    force_poll(&mut editor);
    assert!(editor.externally_deleted);
    assert!(editor.disk_stamp.is_none());
    let deletion_prompt = editor.external_prompt.as_ref().expect("deletion prompt");
    assert!(deletion_prompt.disk_text.is_none());
    editor.resolve_external_change(false);
    assert!(editor.external_prompt.is_none());
    assert_eq!(editor.lines, ["disk changed third"]);
    assert!(editor.externally_deleted);

    let manual_path = directory.join("manual.txt");
    fs::write(&manual_path, "manual old").unwrap();
    let mut manual = editor_with_config(&directory, config.clone());
    manual.open_path(manual_path.clone());
    manual.mode = Mode::Insert;
    manual.lines[0] = "manual edits".to_owned();
    manual.modified = true;
    fs::write(&manual_path, "manual disk").unwrap();
    manual.reload_active_from_disk();
    assert_eq!(manual.lines, ["manual disk"]);
    assert!(!manual.modified);
    assert!(manual.status.contains("discarded unsaved edits"));

    let prompt_path = directory.join("prompt.txt");
    fs::write(&prompt_path, "prompt old").unwrap();
    let mut prompt_editor = editor_with_config(
        &directory,
        EditorConfig {
            auto_reload_external: false,
            ..config.clone()
        },
    );
    prompt_editor.open_path(prompt_path.clone());
    fs::write(&prompt_path, "prompt disk").unwrap();
    force_poll(&mut prompt_editor);
    assert!(prompt_editor.external_prompt.is_some());
    assert_eq!(prompt_editor.lines, ["prompt old"]);
    assert!(!prompt_editor.modified);
    prompt_editor.resolve_external_change(false);
    assert_eq!(prompt_editor.lines, ["prompt old"]);

    let disabled_path = directory.join("disabled.txt");
    fs::write(&disabled_path, "disabled old").unwrap();
    let mut disabled = editor_with_config(
        &directory,
        EditorConfig {
            watch_external_files: false,
            ..config
        },
    );
    disabled.open_path(disabled_path.clone());
    fs::write(&disabled_path, "disabled disk").unwrap();
    force_poll(&mut disabled);
    assert_eq!(disabled.lines, ["disabled old"]);
    assert!(disabled.external_prompt.is_none());
    assert!(!disabled.externally_deleted);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn local_history_backups_restore_diff_and_limit() {
    let directory = temp_dir("history");
    let path = directory.join("doc.txt");
    fs::write(&path, "one\r\ntwo\r\n").unwrap();
    let config = EditorConfig {
        backup_history: true,
        backup_limit: 2,
        ..default_test_config()
    };
    let mut editor = editor_with_config(&directory, config);
    editor.open_path(path.clone());
    assert_eq!(editor.line_ending, LineEnding::CrLf);
    editor.mode = Mode::Insert;
    editor.lines = vec!["alpha".to_owned(), "beta".to_owned()];
    editor.changed();
    assert!(editor.save_to_path_with_format(path.clone(), false));
    assert_eq!(fs::read_to_string(&path).unwrap(), "alpha\r\nbeta");
    let mut entries = editor.list_history_entries(&path);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].content, "one\r\ntwo\r\n");
    assert!(entries[0].label.contains("bytes"));

    editor.lines = vec!["second".to_owned()];
    editor.changed();
    assert!(editor.save_to_path_with_format(path.clone(), false));
    editor.lines = vec!["third".to_owned()];
    editor.changed();
    assert!(editor.save_to_path_with_format(path.clone(), false));
    entries = editor.list_history_entries(&path);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].content, "second");
    assert_eq!(entries[1].content, "alpha\r\nbeta");

    editor.open_local_history();
    assert!(editor.history_open);
    assert_eq!(editor.history_entries.len(), 2);
    assert!(editor.status.contains("2 backup(s)"));
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            ..Default::default()
        },
        |ui| editor.show_local_history(ui.ctx()),
    );
    output.textures_delta.clear();
    assert!(editor.history_open);

    editor.restore_history_entry(0);
    assert_eq!(editor.lines, ["second"]);
    assert!(editor.modified);
    assert!(!editor.history_open);
    assert!(editor.status.starts_with("Restored version "));
    editor.undo();
    assert_eq!(editor.lines, ["third"]);

    editor.history_entries = editor.list_history_entries(&path);
    editor.restore_history_entry(1);
    assert_eq!(let_join(&editor.lines), "alpha\nbeta");
    assert_eq!(editor.line_ending, LineEnding::CrLf);
    assert_eq!(editor.to_text(), "alpha\r\nbeta");

    let diff = history_diff_lines("one\ntwo\n", "one\nthree\n");
    assert!(diff.contains(&(ChangeTag::Delete, "two\n")));
    assert!(diff.contains(&(ChangeTag::Insert, "three\n")));
    assert!(diff.contains(&(ChangeTag::Equal, "one\n")));

    let no_backup_dir = temp_dir("history-off");
    let no_backup_path = no_backup_dir.join("plain.txt");
    fs::write(&no_backup_path, "old").unwrap();
    let mut no_backup = editor_with_config(&no_backup_dir, default_test_config());
    no_backup.open_path(no_backup_path.clone());
    no_backup.lines = vec!["new".to_owned()];
    no_backup.changed();
    assert!(no_backup.save_to_path_with_format(no_backup_path.clone(), false));
    assert!(no_backup.list_history_entries(&no_backup_path).is_empty());

    let mut untitled = EditorApp::new(None, "draft".to_owned(), String::new());
    untitled.open_local_history();
    assert!(!untitled.history_open);
    assert_eq!(
        untitled.status,
        "Save the file first to create local history backups"
    );
    fs::remove_dir_all(&no_backup_dir).unwrap();
    fs::remove_dir_all(&directory).unwrap();
}

fn let_join(lines: &[String]) -> String {
    lines.join("\n")
}

#[test]
fn crash_recovery_journal_restores_and_resolves_drafts() {
    let directory = temp_dir("recovery");
    let path = directory.join("saved.txt");
    fs::write(&path, "disk original").unwrap();
    let config = default_test_config();
    let mut editor = editor_with_config(&directory, config.clone());
    editor.open_path(path.clone());
    editor.mode = Mode::Insert;
    editor.lines[0] = "unsaved draft".to_owned();
    editor.modified = true;
    editor.row = 0;
    editor.col = 5;
    editor.persist_session().unwrap();
    assert!(directory.join("session.lock").is_file());
    let session: SessionState =
        serde_json::from_slice(&fs::read(directory.join("session.json")).unwrap()).unwrap();
    let scratch = session.documents[0].scratch.clone().expect("scratch path");
    assert!(scratch.is_file());
    assert_eq!(fs::read_to_string(&scratch).unwrap(), "unsaved draft");
    assert_eq!(fs::read_to_string(&path).unwrap(), "disk original");

    let mut restored = editor_with_config(&directory, config.clone());
    restored.restore_session();
    assert_eq!(restored.lines, ["unsaved draft"]);
    assert!(restored.modified);
    assert!(restored.disk_content.is_none());
    assert_eq!((restored.row, restored.col), (0, 5));
    restored.detect_crash_recovery();
    assert!(restored.recovery_prompt_open);
    assert_eq!(
        restored.status,
        "Recovered unsaved drafts after an interrupted session"
    );
    restored.resolve_recovery_prompt(false);
    assert!(!restored.recovery_prompt_open);
    assert!(!directory.join("session.lock").exists());
    assert_eq!(restored.lines, ["unsaved draft"]);
    assert!(restored.modified);

    let mut discard = editor_with_config(&directory, config.clone());
    discard.restore_session();
    assert_eq!(discard.lines, ["unsaved draft"]);
    discard.resolve_recovery_prompt(true);
    assert_eq!(discard.lines, ["disk original"]);
    assert!(!discard.modified);
    assert_eq!(discard.status, "Discarded recovered drafts");
    assert!(!directory.join("session.lock").exists());

    let missing_dir = temp_dir("recovery-missing");
    let missing_path = missing_dir.join("gone.txt");
    fs::write(&missing_path, "was here").unwrap();
    let mut missing = editor_with_config(&missing_dir, config.clone());
    missing.open_path(missing_path.clone());
    missing.lines[0] = "draft survives".to_owned();
    missing.modified = true;
    missing.persist_session().unwrap();
    fs::remove_file(&missing_path).unwrap();
    let mut missing_restored = editor_with_config(&missing_dir, config.clone());
    missing_restored.restore_session();
    assert_eq!(missing_restored.lines, ["draft survives"]);
    assert!(missing_restored.modified);
    missing_restored.resolve_recovery_prompt(true);
    assert_eq!(missing_restored.lines, [""]);
    assert!(!missing_restored.modified);
    assert!(missing_restored.disk_content.is_none());

    let untitled_dir = temp_dir("recovery-untitled");
    let mut untitled = editor_with_config(&untitled_dir, config.clone());
    untitled.lines = vec!["untitled draft".to_owned()];
    untitled.modified = true;
    untitled.persist_session().unwrap();
    let mut untitled_restored = editor_with_config(&untitled_dir, config.clone());
    untitled_restored.restore_session();
    assert_eq!(untitled_restored.lines, ["untitled draft"]);
    assert!(untitled_restored.modified);
    untitled_restored.resolve_recovery_prompt(true);
    assert_eq!(untitled_restored.lines, [""]);
    assert!(!untitled_restored.modified);
    assert_eq!((untitled_restored.row, untitled_restored.col), (0, 0));
    assert!(untitled_restored.selection_anchor.is_none());
    assert!(!untitled_dir.join("session.lock").exists());

    let prompt_dir = temp_dir("recovery-escape");
    let mut prompt_editor = editor_with_config(&prompt_dir, config);
    prompt_editor.lines = vec!["kept draft".to_owned()];
    prompt_editor.modified = true;
    prompt_editor.persist_session().unwrap();
    let mut prompt_restored = editor_with_config(&prompt_dir, default_test_config());
    prompt_restored.restore_session();
    prompt_restored.detect_crash_recovery();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            events: vec![press_key(Key::Escape, egui::Modifiers::NONE)],
            ..Default::default()
        },
        |ui| prompt_restored.show_recovery_prompt(ui.ctx()),
    );
    output.textures_delta.clear();
    assert!(!prompt_restored.recovery_prompt_open);
    assert!(!prompt_dir.join("session.lock").exists());
    assert_eq!(prompt_restored.lines, ["kept draft"]);

    fs::remove_dir_all(&prompt_dir).unwrap();
    fs::remove_dir_all(&untitled_dir).unwrap();
    fs::remove_dir_all(&missing_dir).unwrap();
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn session_restores_split_cursors_scroll_and_terminal_metadata() {
    let directory = temp_dir("session");
    let config = default_test_config();
    let file_a = directory.join("a.txt");
    let file_b = directory.join("b.txt");
    fs::write(&file_a, "alpha").unwrap();
    fs::write(&file_b, "beta").unwrap();
    let mut editor = editor_with_config(&directory, config.clone());
    editor.open_path(file_a.clone());
    let left_id = editor.recovery_name.clone();
    editor.open_path(file_b.clone());
    let right_id = editor.recovery_name.clone();
    assert_eq!(editor.tabs.len(), 2);
    editor.row = 0;
    editor.col = 3;
    editor.scroll_row = 2;
    editor.scroll_col = 1;
    editor.split = Some(split::SplitState {
        left: left_id,
        right: right_id,
        active_left: false,
        vertical: false,
        minimized_left: false,
        minimized_right: false,
        maximized_left: false,
        maximized_right: false,
    });
    editor.terminal.open = true;
    editor.terminal.set_panel_height(321.0);
    let working = directory.join("work");
    fs::create_dir_all(&working).unwrap();
    editor.terminal.set_working_directory(&working).unwrap();
    let expected_working = editor.terminal.working_directory().unwrap();
    let terminal_config = settings::TerminalConfig {
        shell: settings::TerminalShell::Cmd,
        ..editor.config.terminal.clone()
    };
    editor.base_config.terminal = terminal_config.clone();
    editor.config.terminal = terminal_config.clone();
    editor.terminal.set_shell_config(terminal_config);
    editor.persist_session().unwrap();

    let saved: SessionState =
        serde_json::from_slice(&fs::read(directory.join("session.json")).unwrap()).unwrap();
    let saved_split = saved.split.expect("saved split");
    assert_eq!(
        (
            saved_split.left_document,
            saved_split.right_document,
            saved_split.active_left
        ),
        (Some(0), Some(1), false)
    );
    assert_eq!(saved.active_index, 1);
    assert!(saved.terminal_open);
    assert_eq!(saved.terminal_shell, Some(settings::TerminalShell::Cmd));
    assert_eq!(saved.terminal_height, Some(321.0));
    assert_eq!(saved.terminal_cwd.as_deref(), Some(expected_working.as_path()));
    let saved_active = &saved.documents[saved.active_index];
    assert_eq!(
        (
            saved_active.row,
            saved_active.col,
            saved_active.scroll_row,
            saved_active.scroll_col
        ),
        (0, 3, 2, 1)
    );

    let mut restored = editor_with_config(&directory, default_test_config());
    restored.terminal.open = true;
    restored.restore_session();
    assert_eq!(restored.tabs.len(), 2);
    let restored_split = restored.split.as_ref().expect("split restored");
    assert!(!restored_split.active_left);
    let left_index = restored
        .tabs
        .iter()
        .find(|(_, document)| document.recovery_name == restored_split.left)
        .map(|(index, _)| index);
    let right_index = restored
        .tabs
        .iter()
        .find(|(_, document)| document.recovery_name == restored_split.right)
        .map(|(index, _)| index);
    assert_eq!(left_index, Some(0));
    assert_eq!(right_index, Some(1));
    assert_eq!(restored.tabs.active_index(), 1);
    assert_eq!(
        (
            restored.row,
            restored.col,
            restored.scroll_row,
            restored.scroll_col
        ),
        (0, 3, 2, 1)
    );
    assert_eq!(restored.terminal.panel_height(), Some(321.0));
    assert_eq!(restored.terminal.working_directory().as_deref(), Some(expected_working.as_path()));
    assert_eq!(restored.config.terminal.shell, settings::TerminalShell::Cmd);
    assert_eq!(restored.base_config.terminal.shell, settings::TerminalShell::Cmd);
    assert_eq!((restored.row, restored.col), (0, 3));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn drag_drop_opens_files_and_folders() {
    let directory = temp_dir("drop");
    let file = directory.join("drop.txt");
    fs::write(&file, "dropped file").unwrap();
    let folder = directory.join("dropped-folder");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("inner.txt"), "inner").unwrap();
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.handle_dropped_paths(vec![file.clone()]);
    assert_eq!(editor.file, Some(fs::canonicalize(&file).unwrap()));
    assert_eq!(editor.lines, ["dropped file"]);
    editor.handle_dropped_paths(vec![folder.clone()]);
    let canonical_folder = fs::canonicalize(&folder).unwrap();
    assert_eq!(editor.workspace.root(), Some(canonical_folder.as_path()));
    assert!(editor.status.starts_with("Workspace:"));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn paste_image_converts_dib_and_inserts_markdown_or_plain_name() {
    let dib = make_dib_24();
    let bmp = bmp_from_dib(&dib).expect("valid DIB");
    assert_eq!(&bmp[..2], b"BM");
    assert_eq!(u32::from_le_bytes(bmp[2..6].try_into().unwrap()) as usize, bmp.len());
    assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 54);
    assert_eq!(&bmp[14..], &dib[..]);
    assert_eq!(bmp_from_dib(&[]), None);
    assert_eq!(bmp_from_dib(&[0u8; 12]), None);
    assert_eq!(bmp_from_dib(&[12u8; 40]), None);
    assert_eq!(bmp_from_dib(&[0u8; 40]), None);
    let mut truncated = make_dib_24();
    truncated.truncate(20);
    assert_eq!(bmp_from_dib(&truncated), None);
    let mut bad_header_size = make_dib_24();
    bad_header_size[0..4].copy_from_slice(&108u32.to_le_bytes());
    assert_eq!(bmp_from_dib(&bad_header_size), None);
    let mut bitfields = vec![0u8; 40 + 12];
    bitfields[0..4].copy_from_slice(&40u32.to_le_bytes());
    bitfields[14..16].copy_from_slice(&32u16.to_le_bytes());
    bitfields[16..20].copy_from_slice(&3u32.to_le_bytes());
    let bmp = bmp_from_dib(&bitfields).expect("bitfields DIB");
    assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 14 + 40 + 12);
    let mut paletted = vec![0u8; 40 + 8];
    paletted[0..4].copy_from_slice(&40u32.to_le_bytes());
    paletted[14..16].copy_from_slice(&8u16.to_le_bytes());
    paletted[32..36].copy_from_slice(&2u32.to_le_bytes());
    let bmp = bmp_from_dib(&paletted).expect("paletted DIB");
    assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 14 + 40 + 8);

    let directory = temp_dir("paste-image");
    let markdown_path = directory.join("note.md");
    let mut markdown = EditorApp::new_with_config(
        Some(markdown_path),
        String::new(),
        String::new(),
        default_test_config(),
        Some(directory.clone()),
    );
    markdown.mode = Mode::Insert;
    assert!(markdown.save_pasted_image_bytes(&dib));
    assert!(markdown.status.starts_with("Saved pasted image to "));
    let line = markdown.lines[0].clone();
    assert!(line.starts_with("![]("));
    let file_name = line
        .trim_start_matches("![](")
        .trim_end_matches(')')
        .to_owned();
    assert!(file_name.starts_with("pasted-image-"));
    assert!(file_name.ends_with(".bmp"));
    let saved = fs::read(directory.join(&file_name)).unwrap();
    assert_eq!(saved, bmp_from_dib(&dib).unwrap());

    let text_path = directory.join("note.txt");
    let mut plain = EditorApp::new_with_config(
        Some(text_path),
        String::new(),
        String::new(),
        default_test_config(),
        Some(directory.clone()),
    );
    plain.mode = Mode::Insert;
    assert!(plain.save_pasted_image_bytes(&dib));
    assert!(plain.lines[0].starts_with("pasted-image-"));
    assert!(plain.lines[0].ends_with(".bmp"));
    assert!(!plain.lines[0].contains("![]("));

    let insert_count = markdown.lines[0].chars().count();
    assert!(!markdown.save_pasted_image_bytes(&[]));
    assert_eq!(markdown.status, "Clipboard image format is not supported");
    assert_eq!(markdown.lines[0].chars().count(), insert_count);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn selection_aware_undo_redo_groups_typing_and_restores_selection_metadata() {
    let mut editor = EditorApp::new(None, "hello".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.insert_text("a");
    editor.insert_text("b");
    assert_eq!(editor.lines, ["abhello"]);
    assert_eq!((editor.row, editor.col), (0, 2));
    editor.undo();
    assert_eq!(editor.lines, ["hello"]);
    assert_eq!((editor.row, editor.col), (0, 0));
    editor.redo();
    assert_eq!(editor.lines, ["abhello"]);
    assert_eq!((editor.row, editor.col), (0, 2));

    let mut selected = EditorApp::new(None, "alpha beta\ngamma delta".to_owned(), String::new());
    selected.mode = Mode::Insert;
    selected.selection_anchor = Some(pos(0, 0));
    selected.row = 0;
    selected.col = 5;
    selected.insert_text("X");
    assert_eq!(selected.lines, ["X beta", "gamma delta"]);
    assert_eq!(selected.selection_range(), None);
    assert_eq!((selected.row, selected.col), (0, 1));
    selected.undo();
    assert_eq!(selected.lines, ["alpha beta", "gamma delta"]);
    assert_eq!(selected.selection_range(), Some((pos(0, 0), pos(0, 5))));
    assert_eq!((selected.row, selected.col), (0, 5));
    selected.redo();
    assert_eq!(selected.lines, ["X beta", "gamma delta"]);
    assert_eq!(selected.selection_range(), None);

    let mut multi = EditorApp::new(None, "abcd\nefgh".to_owned(), String::new());
    multi.mode = Mode::Insert;
    multi.selection_anchor = Some(pos(0, 1));
    multi.row = 1;
    multi.col = 2;
    multi.extra_selections.push((pos(0, 3), pos(0, 4)));
    multi.extra_cursors.push(pos(1, 4));
    multi.box_selection = Some(BoxSelection {
        anchor: pos(0, 1),
        cursor: pos(1, 2),
        anchor_visual: 1,
        cursor_visual: 2,
    });
    multi.insert_text("Z");
    multi.undo();
    assert_eq!(multi.lines, ["abcd", "efgh"]);
    assert_eq!(multi.selection_range(), Some((pos(0, 1), pos(1, 2))));
    assert_eq!(multi.extra_selections, vec![(pos(0, 3), pos(0, 4))]);
    assert_eq!(multi.extra_cursors, vec![pos(1, 4)]);
    let box_selection = multi.box_selection.expect("box selection restored");
    assert_eq!(box_selection.anchor, pos(0, 1));
    assert_eq!(box_selection.cursor, pos(1, 2));
    assert_eq!(box_selection.anchor_visual, 1);
    assert_eq!(box_selection.cursor_visual, 2);
}

#[test]
fn surround_pair_parsing_and_selection_variants() {
    assert_eq!(surround_pair_from_input("("), Some(("(".to_owned(), ")".to_owned())));
    assert_eq!(surround_pair_from_input("( )"), Some(("(".to_owned(), ")".to_owned())));
    assert_eq!(surround_pair_from_input("(]"), Some(("(".to_owned(), "]".to_owned())));
    assert_eq!(surround_pair_from_input("["), Some(("[".to_owned(), "]".to_owned())));
    assert_eq!(surround_pair_from_input("{"), Some(("{".to_owned(), "}".to_owned())));
    assert_eq!(surround_pair_from_input("<"), Some(("<".to_owned(), ">".to_owned())));
    assert_eq!(surround_pair_from_input("\""), Some(("\"".to_owned(), "\"".to_owned())));
    assert_eq!(surround_pair_from_input("'"), Some(("'".to_owned(), "'".to_owned())));
    assert_eq!(surround_pair_from_input("`"), Some(("`".to_owned(), "`".to_owned())));
    assert_eq!(surround_pair_from_input("ab"), Some(("a".to_owned(), "b".to_owned())));
    assert_eq!(surround_pair_from_input("@"), Some(("@".to_owned(), "@".to_owned())));
    assert_eq!(surround_pair_from_input("   "), None);

    let mut editor = EditorApp::new(None, "a + b".to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.selection_anchor = Some(pos(0, 0));
    editor.row = 0;
    editor.col = 5;
    assert!(editor.surround_selection_with("[", "]"));
    assert_eq!(editor.lines, ["[a + b]"]);
    assert_eq!(editor.selected_text().as_deref(), Some("a + b"));
    assert_eq!(editor.status, "Surrounded 1 selection with [...]");
    editor.undo();
    assert_eq!(editor.lines, ["a + b"]);
    assert_eq!(editor.selected_text().as_deref(), Some("a + b"));

    let mut multiline = EditorApp::new(None, "first\nsecond".to_owned(), String::new());
    multiline.mode = Mode::Insert;
    multiline.selection_anchor = Some(pos(0, 0));
    multiline.row = 1;
    multiline.col = 6;
    assert!(multiline.surround_selection_with("(", ")"));
    assert_eq!(multiline.lines, ["(first", "second)"]);
    assert_eq!(multiline.selected_text().as_deref(), Some("first\nsecond"));
    multiline.undo();
    assert_eq!(multiline.lines, ["first", "second"]);
    assert_eq!(multiline.selection_range(), Some((pos(0, 0), pos(1, 6))));

    let mut multiple = EditorApp::new(None, "one two six".to_owned(), String::new());
    multiple.mode = Mode::Insert;
    multiple.selection_anchor = Some(pos(0, 0));
    multiple.row = 0;
    multiple.col = 3;
    multiple.extra_selections.push((pos(0, 8), pos(0, 11)));
    assert!(multiple.surround_selection_with("(", ")"));
    assert_eq!(multiple.lines, ["(one) two (six)"]);
    assert_eq!(multiple.selection_range(), Some((pos(0, 1), pos(0, 4))));
    assert_eq!(multiple.extra_selections, vec![(pos(0, 11), pos(0, 14))]);
    assert_eq!(multiple.status, "Surrounded 2 selections with (...)");
    multiple.undo();
    assert_eq!(multiple.lines, ["one two six"]);
    assert_eq!(multiple.selection_range(), Some((pos(0, 0), pos(0, 3))));
    assert_eq!(multiple.extra_selections, vec![(pos(0, 8), pos(0, 11))]);

    let mut boxed = EditorApp::new(None, "abcd\nefgh".to_owned(), String::new());
    boxed.mode = Mode::Insert;
    boxed.box_selection = Some(BoxSelection {
        anchor: pos(0, 1),
        cursor: pos(1, 2),
        anchor_visual: 1,
        cursor_visual: 2,
    });
    assert!(boxed.surround_selection_with("(", ")"));
    assert_eq!(boxed.lines, ["a(b)cd", "e(f)gh"]);
    assert_eq!(boxed.selection_range(), Some((pos(0, 2), pos(0, 3))));
    assert_eq!(boxed.extra_selections, vec![(pos(1, 2), pos(1, 3))]);
    assert!(boxed.box_selection.is_none());
    boxed.undo();
    assert_eq!(boxed.lines, ["abcd", "efgh"]);
    assert_eq!(boxed.box_selection.expect("box restored").cursor_visual, 2);

    let mut empty = EditorApp::new(None, String::new(), String::new());
    empty.mode = Mode::Insert;
    assert!(!empty.surround_selection_with("(", ")"));
    assert_eq!(empty.status, "Select text to surround");
    assert!(!empty.surround_selection_with("", ""));
    assert_eq!(empty.status, "Surround needs an opening character");
}

#[test]
fn bracket_jump_and_enclosing_scope() {
    let source = "fn f() {\n    call(1, [2, 3]);\n}";
    let mut editor = EditorApp::new(None, source.to_owned(), String::new());
    editor.mode = Mode::Insert;
    editor.row = 0;
    editor.col = 7;
    assert!(editor.jump_to_matching_bracket());
    assert_eq!((editor.row, editor.col), (2, 0));
    assert_eq!(editor.status, "Jumped to matching bracket at 3:1");
    assert!(editor.jump_to_matching_bracket());
    assert_eq!((editor.row, editor.col), (0, 7));
    editor.row = 1;
    editor.col = 18;
    assert_eq!(editor.lines[1].chars().nth(18), Some(')'));
    assert!(editor.jump_to_matching_bracket());
    assert_eq!((editor.row, editor.col), (1, 8));
    assert_eq!(editor.status, "Jumped to matching bracket at 2:9");
    editor.row = 1;
    editor.col = 0;
    assert!(!editor.jump_to_matching_bracket());
    assert_eq!(editor.status, "No matching bracket at the cursor");

    let lines: Vec<String> = source.split('\n').map(str::to_owned).collect();
    assert_eq!(
        super::editing_tools::enclosing_scope(&lines, pos(1, 0)),
        Some((pos(0, 7), pos(2, 0)))
    );
    assert_eq!(
        super::editing_tools::enclosing_scope(&lines, pos(0, 0)),
        None
    );
    assert_eq!(
        super::editing_tools::enclosing_scope(&lines, pos(1, 17)),
        Some((pos(1, 12), pos(1, 17)))
    );
    let nested = vec![
        "fn f() {".to_owned(),
        "    if x {".to_owned(),
        "        call(1);".to_owned(),
        "    }".to_owned(),
        "}".to_owned(),
    ];
    assert_eq!(
        super::editing_tools::enclosing_scope(&nested, pos(0, 0)),
        None
    );
    assert_eq!(
        super::editing_tools::enclosing_scope(&nested, pos(0, 9)),
        Some((pos(0, 7), pos(4, 0)))
    );
    assert_eq!(
        super::editing_tools::enclosing_scope(&nested, pos(3, 5)),
        Some((pos(0, 7), pos(4, 0)))
    );
    let quoted = vec![
        "fn f() {".to_owned(),
        "    let s = \"(\";".to_owned(),
        "}".to_owned(),
    ];
    assert_eq!(
        super::editing_tools::enclosing_scope(&quoted, pos(2, 0)),
        Some((pos(0, 7), pos(2, 0)))
    );
    assert_eq!(
        super::editing_tools::enclosing_scope(&["plain text".to_owned()], pos(0, 5)),
        None
    );
}

#[test]
fn rainbow_brackets_bidi_safety_whitespace_and_line_markers() {
    let dark = palette_for(ThemeChoice::Dark);
    let light = palette_for(ThemeChoice::Light);
    assert_eq!(rainbow_bracket_color(0, &dark), Color32::from_rgb(255, 121, 121));
    assert_ne!(rainbow_bracket_color(0, &dark), rainbow_bracket_color(0, &light));
    assert_eq!(
        rainbow_bracket_color(6, &dark),
        rainbow_bracket_color(0, &dark)
    );
    let lines = vec!["f(a, [b, {c}])".to_owned(), "\"(\"".to_owned()];
    let map = bracket_color_map(&lines, 0, 1, &dark);
    let row0 = map.get(&0).unwrap();
    assert_eq!(row0[1], Some(rainbow_bracket_color(0, &dark)));
    assert_eq!(row0[5], Some(rainbow_bracket_color(1, &dark)));
    assert_eq!(row0[9], Some(rainbow_bracket_color(2, &dark)));
    assert_eq!(row0[11], row0[9]);
    assert_eq!(row0[13], row0[1]);
    assert_eq!(row0[12], row0[5]);
    assert!(map.get(&1).unwrap().iter().all(Option::is_none));

    assert_eq!(bidi_safe_char('\u{202A}'), '‹');
    assert_eq!(bidi_safe_char('\u{202B}'), '›');
    assert_eq!(bidi_safe_char('\u{202C}'), '×');
    assert_eq!(bidi_safe_char('\u{202D}'), '⟪');
    assert_eq!(bidi_safe_char('\u{202E}'), '⟫');
    assert_eq!(bidi_safe_char('\u{2066}'), '⟨');
    assert_eq!(bidi_safe_char('\u{2067}'), '⟩');
    assert_eq!(bidi_safe_char('\u{2068}'), '⦃');
    assert_eq!(bidi_safe_char('\u{2069}'), '⦄');
    assert_eq!(bidi_safe_char('\u{200E}'), '·');
    assert_eq!(bidi_safe_char('\u{200F}'), '•');
    assert_eq!(bidi_safe_char('\u{061C}'), '∙');
    assert!(line_has_bidi_controls("a\u{202E}b"));
    assert!(!line_has_bidi_controls("plain"));

    let font = FontId::monospace(14.0);
    let render = |line: &str,
                  whitespace: settings::RenderWhitespace,
                  selection: &[(usize, usize)],
                  marker: Option<LineEnding>| {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                paint_code_line(
                    ui.painter(),
                    line,
                    Pos2::new(20.0, 20.0),
                    &font,
                    0,
                    &[],
                    &[],
                    &dark,
                    CHAR_WIDTH,
                    whitespace,
                    selection,
                    None,
                    marker,
                );
            },
        );
        output.textures_delta.clear();
        painted_texts(&output).concat()
    };
    assert_eq!(
        render("a b\tc", settings::RenderWhitespace::All, &[], None),
        "a·b→c"
    );
    assert_eq!(
        render("a b\tc", settings::RenderWhitespace::None, &[], None),
        "a b\tc"
    );
    assert_eq!(
        render("a b", settings::RenderWhitespace::Selection, &[(1, 2)], None),
        "a·b"
    );
    assert_eq!(
        render("a b", settings::RenderWhitespace::Selection, &[], None),
        "a b"
    );
    let bidi_rendered = render("x\u{202E}y", settings::RenderWhitespace::None, &[], None);
    assert_eq!(bidi_rendered, "x⟫y");
    assert!(!bidi_rendered.contains('\u{202E}'));
    assert_eq!(
        render("abc", settings::RenderWhitespace::None, &[], Some(LineEnding::Lf)),
        "abc↵"
    );
    assert_eq!(
        render("abc", settings::RenderWhitespace::None, &[], Some(LineEnding::CrLf)),
        "abc␍␊"
    );
    assert_eq!(
        render("abc", settings::RenderWhitespace::None, &[], Some(LineEnding::Cr)),
        "abc␍"
    );
}

#[test]
fn snippet_mirroring_maps_stops_and_wider_language_templates() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.mode = Mode::Insert;
    assert!(editor.insert_snippet("let ${1:name} = ${1:name} + ${2:value};"));
    assert_eq!(editor.lines, ["let name = name + value;"]);
    assert_eq!(editor.selected_text().as_deref(), Some("name
name"));
    assert_eq!(editor.extra_selections.len(), 1);
    editor.insert_text("count");
    assert_eq!(editor.lines, ["let count = count + value;"]);
    let stop_texts: Vec<String> = editor
        .active_snippet
        .as_ref()
        .unwrap()
        .stops
        .iter()
        .map(|stop| stop_text(&editor, stop))
        .collect();
    assert_eq!(stop_texts, ["count", "count", "value", ""]);
    assert!(editor.jump_snippet_stop(true));
    assert_eq!(editor.selected_text().as_deref(), Some("value"));
    editor.insert_text("42");
    assert_eq!(editor.lines, ["let count = count + 42;"]);
    assert!(editor.jump_snippet_stop(true));
    assert!(editor.active_snippet.is_some());
    assert!(editor.jump_snippet_stop(true));
    assert!(editor.active_snippet.is_none());
    assert_eq!(editor.status, "Snippet finished");
    assert!(!editor.jump_snippet_stop(true));

    let mut tabbed = EditorApp::new(None, String::new(), String::new());
    tabbed.mode = Mode::Insert;
    assert!(tabbed.insert_snippet("${1:first} ${1:first} ${2:second}"));
    tabbed.insert_text("aa");
    assert_eq!(tabbed.lines, ["aa aa second"]);
    assert!(tabbed.jump_snippet_stop(true));
    assert_eq!(tabbed.selected_text().as_deref(), Some("second"));
    tabbed.insert_text("bb");
    assert_eq!(tabbed.lines, ["aa aa bb"]);
    assert!(tabbed.jump_snippet_stop(false));
    assert_eq!(tabbed.selected_text().as_deref(), Some("aa\naa"));
    assert_eq!(tabbed.extra_selections, vec![(pos(0, 0), pos(0, 2))]);

    assert!(SnippetTemplate::Function.body(Some("go")).starts_with("func "));
    assert!(SnippetTemplate::Function.body(Some("java")).starts_with("${3:void}"));
    assert!(SnippetTemplate::Function.body(Some("cs")).contains("${1:Name}"));
    assert!(SnippetTemplate::Function.body(Some("rb")).ends_with("end"));
    assert!(SnippetTemplate::ForLoop.body(Some("rb")).contains(".each do"));
    assert!(SnippetTemplate::Match.body(Some("go")).starts_with("switch "));
    assert!(SnippetTemplate::Match.body(Some("rb")).starts_with("case "));
    assert!(SnippetTemplate::Class.body(Some("cs")).starts_with("class "));
    assert!(SnippetTemplate::Class.body(Some("go")).starts_with("type "));
    assert!(SnippetTemplate::TryCatch.body(Some("py")).starts_with("try:\n"));
    assert!(SnippetTemplate::TryCatch.body(Some("rb")).starts_with("begin\n"));
    assert!(SnippetTemplate::Log.body(Some("cs")).starts_with("Console.WriteLine"));
    assert!(SnippetTemplate::Log.body(Some("go")).starts_with("fmt.Println"));
    assert!(SnippetTemplate::Test.body(Some("go")).contains("Test${1:Name}"));
    assert!(SnippetTemplate::ALL.iter().all(|template| {
        ["rs", "py", "js", "go", "java", "cs", "rb", ""]
            .into_iter()
            .all(|extension| !template.body(Some(extension)).is_empty())
    }));
}

#[test]
fn settings_migration_keybindings_validation_and_conflicts() {
    let defaults = EditorConfig::default();
    let mut config = EditorConfig {
        settings_version: 0,
        line_height: 0.0,
        backup_limit: 0,
        chord_timeout_ms: 0,
        font_fallbacks: String::new(),
        ..EditorConfig::default()
    };
    assert!(config.migrate());
    assert_eq!(config.settings_version, settings::CURRENT_SETTINGS_VERSION);
    assert_eq!(config.line_height, defaults.line_height);
    assert_eq!(config.backup_limit, defaults.backup_limit);
    assert_eq!(config.chord_timeout_ms, defaults.chord_timeout_ms);
    assert_eq!(config.font_fallbacks, defaults.font_fallbacks);
    assert!(!config.migrate());

    assert_eq!(settings::normalize_binding("ctrl+shift+p"), "ctrl+shift+p");
    assert_eq!(settings::normalize_binding("Shift+Control+P"), "ctrl+shift+p");
    assert_eq!(
        settings::normalize_binding("Ctrl+K Ctrl+Shift+S"),
        "ctrl+k ctrl+shift+s"
    );
    assert_eq!(
        settings::normalize_binding("  control+alt+delete  "),
        "alt+ctrl+delete"
    );
    assert_eq!(settings::normalize_binding("cmd+x"), "cmd+x");
    assert_eq!(settings::normalize_binding("   "), "");

    assert!(valid_shortcut("Ctrl+S"));
    assert!(valid_shortcut("Ctrl+K Ctrl+S"));
    assert!(valid_shortcut("Ctrl+K Ctrl+Shift+S"));
    assert!(valid_shortcut("Ctrl+\\"));
    assert!(valid_shortcut("F12"));
    assert!(!valid_shortcut(""));
    assert!(!valid_shortcut("Ctrl+"));
    assert!(!valid_shortcut("Ctrl+Shift"));
    assert!(!valid_shortcut("Ctrl+S Ctrl+O Ctrl+P Ctrl+F"));
    assert!(!valid_shortcut("Ctrl+NotAKey"));

    let defs = command_definitions();
    let ids: std::collections::HashSet<&str> =
        defs.iter().map(|definition| definition.id).collect();
    assert_eq!(ids.len(), defs.len());
    assert!(defs.len() > 20);
    assert!(defs.iter().any(|definition| definition.id == "surround_selection"));
    assert!(defs.iter().any(|definition| definition.id == "jump_matching_bracket"));
    assert!(defs.iter().any(|definition| definition.id == "toggle_rainbow_brackets"));
    assert!(defs.iter().any(|definition| definition.id == "toggle_line_ending_markers"));
    assert!(defs.iter().any(|definition| definition.id == "toggle_current_scope"));
    assert!(defs.iter().any(|definition| definition.id == "cycle_whitespace_rendering"));
    assert_eq!(
        defs.iter()
            .filter(|definition| definition.id == "toggle_comment")
            .count(),
        1
    );
    let pairs: Vec<(&str, &str)> = defs
        .iter()
        .map(|definition| (definition.id, definition.default_shortcut))
        .collect();
    let defaults = settings::Keybindings::default();
    assert!(defaults.conflicts(&pairs).is_empty());

    let mut keys = defaults.clone();
    keys.set_binding("surround_selection", "Alt+S");
    assert_eq!(keys.custom.get("surround_selection").map(String::as_str), Some("Alt+S"));
    assert_eq!(keys.binding_for("surround_selection").as_deref(), Some("Alt+S"));
    keys.reset_binding("surround_selection");
    assert!(!keys.custom.contains_key("surround_selection"));
    assert_eq!(keys.binding_for("surround_selection"), None);
    keys.set_binding("save", "Ctrl+Alt+S");
    assert_eq!(keys.save, "Ctrl+Alt+S");
    keys.reset_binding("save");
    assert_eq!(keys.save, defaults.save);
    keys.set_binding("open_file", "");
    assert_eq!(keys.binding_for("open_file").as_deref(), Some(""));
    keys.reset_binding("open_file");
    keys.set_binding("save", "Ctrl+O");
    let conflicts = keys.conflicts(&pairs);
    let conflict = conflicts
        .iter()
        .find(|(binding, _)| binding == "ctrl+o")
        .expect("open_file/save conflict");
    assert!(conflict.1.contains(&"open_file".to_owned()));
    assert!(conflict.1.contains(&"save".to_owned()));
    keys.reset_all();
    assert_eq!(keys.save, defaults.save);
    assert!(keys.custom.is_empty());
    assert_eq!(settings::CommandScope::default(), settings::CommandScope::Global);
    assert_eq!(settings::CommandScope::Editor.label(), "Editor focused");
    assert_eq!(settings::CommandScope::TextInput.label(), "Text field focused");

    let mut draft = EditorConfig::default();
    let mut workspace = settings::WorkspaceSettings::default();
    assert_eq!(super::dialogs::validate_settings_draft(&draft, &workspace), None);
    draft.keys.set_binding("surround_selection", "Ctrl+");
    assert_eq!(
        super::dialogs::validate_settings_draft(&draft, &workspace),
        Some("Invalid shortcut in settings")
    );
    draft = EditorConfig::default();
    draft.rulers = "0, 80".to_owned();
    assert_eq!(
        super::dialogs::validate_settings_draft(&draft, &workspace),
        Some("Rulers must be comma-separated column numbers (1-2000)")
    );
    draft.rulers = "80, 120, 2000".to_owned();
    assert_eq!(super::dialogs::validate_settings_draft(&draft, &workspace), None);
    draft.rulers = "80, 2001".to_owned();
    assert_eq!(
        super::dialogs::validate_settings_draft(&draft, &workspace),
        Some("Rulers must be comma-separated column numbers (1-2000)")
    );
    draft = EditorConfig::default();
    draft.theme_overrides.background = Some("#12345".to_owned());
    assert_eq!(
        super::dialogs::validate_settings_draft(&draft, &workspace),
        Some("Invalid theme color override (use #RRGGBB)")
    );
    draft.theme_overrides.background = Some("#11223344".to_owned());
    assert_eq!(super::dialogs::validate_settings_draft(&draft, &workspace), None);
    draft = EditorConfig::default();
    draft.language_font_sizes.insert("rs".to_owned(), 100.0);
    assert_eq!(
        super::dialogs::validate_settings_draft(&draft, &workspace),
        Some("Language font size must be between 6 and 96")
    );
    draft.language_font_sizes.insert("rs".to_owned(), 96.0);
    assert_eq!(super::dialogs::validate_settings_draft(&draft, &workspace), None);
    draft = EditorConfig::default();
    draft.lsp.server_settings = "not json".to_owned();
    assert_eq!(
        super::dialogs::validate_settings_draft(&draft, &workspace),
        Some("Invalid language server settings JSON")
    );
    draft.lsp.server_settings = "{}".to_owned();
    assert_eq!(super::dialogs::validate_settings_draft(&draft, &workspace), None);
    workspace.lsp_server_settings = Some("[]".to_owned());
    assert_eq!(
        super::dialogs::validate_settings_draft(&draft, &workspace),
        Some("Invalid workspace language server settings JSON")
    );
    workspace.lsp_server_settings = Some("{\"pyright\":{}}".to_owned());
    assert_eq!(super::dialogs::validate_settings_draft(&draft, &workspace), None);
}

#[test]
fn three_step_chords_and_command_scopes_dispatch() {
    let mut editor = EditorApp::new(None, String::new(), String::new());
    editor.config.keys.set_binding(
        "toggle_rainbow_brackets",
        "Ctrl+Alt+K Ctrl+Alt+Shift+R Ctrl+Alt+X",
    );
    let ctx = egui::Context::default();
    let send = |editor: &mut EditorApp, key: Key, ctrl: bool, alt: bool, shift: bool| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                events: vec![press_key(
                    key,
                    egui::Modifiers {
                        ctrl,
                        alt,
                        shift,
                        ..Default::default()
                    },
                )],
                ..Default::default()
            },
            |ui| editor.handle_global_command_shortcuts(ui.ctx()),
        );
        output.textures_delta.clear();
    };
    send(&mut editor, Key::K, true, true, false);
    assert_eq!(
        editor.pending_chord.as_ref().map(|(prefix, _)| prefix.as_str()),
        Some("alt+ctrl+k")
    );
    assert!(!editor.config.rainbow_brackets);
    send(&mut editor, Key::R, true, true, true);
    assert_eq!(
        editor.pending_chord.as_ref().map(|(prefix, _)| prefix.as_str()),
        Some("alt+ctrl+k alt+ctrl+shift+r")
    );
    assert!(!editor.config.rainbow_brackets);
    send(&mut editor, Key::X, true, true, false);
    assert!(editor.pending_chord.is_none());
    assert!(editor.config.rainbow_brackets);
    assert_eq!(editor.status, "Rainbow brackets on");

    editor
        .config
        .keys
        .set_binding("toggle_rainbow_brackets", "Ctrl+Alt+R");
    editor
        .config
        .keys
        .scopes
        .insert("toggle_rainbow_brackets".to_owned(), settings::CommandScope::Editor);
    send(&mut editor, Key::R, true, true, false);
    assert!(editor.config.rainbow_brackets);
    editor.editor_widget_id = Some(egui::Id::unique("test-editor"));
    send(&mut editor, Key::R, true, true, false);
    assert!(!editor.config.rainbow_brackets);
    assert_eq!(editor.status, "Rainbow brackets off");

    editor
        .config
        .keys
        .scopes
        .insert("toggle_rainbow_brackets".to_owned(), settings::CommandScope::Global);
    editor
        .config
        .keys
        .set_binding("toggle_rainbow_brackets", "Ctrl+K Ctrl+Alt+R");
    editor.pending_chord = Some((
        "ctrl+k".to_owned(),
        Instant::now() - Duration::from_secs(5),
    ));
    send(&mut editor, Key::R, true, true, false);
    assert!(editor.pending_chord.is_none());
    assert!(!editor.config.rainbow_brackets);
}

#[test]
fn settings_import_export_theme_overrides_and_fonts() {
    let directory = temp_dir("settings-io");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.base_config.font_size = 22.0;
    editor.base_config.rulers = "80, 120".to_owned();
    editor.base_config.theme = ThemeChoice::HighContrast;
    editor.base_config.theme_overrides.background = Some("#101010".to_owned());
    editor
        .base_config
        .keys
        .set_binding("surround_selection", "Alt+S");
    editor
        .base_config
        .language_font_sizes
        .insert("py".to_owned(), 18.0);
    let export = directory.join("export.json");
    assert!(editor.export_settings_to_path(&export));
    assert!(editor.status.starts_with("Exported settings to"));
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&export).unwrap()).unwrap();
    assert_eq!(json["font_size"], 22.0);
    assert_eq!(json["rulers"], "80, 120");
    assert_eq!(json["keys"]["custom"]["surround_selection"], "Alt+S");
    assert_eq!(json["theme_overrides"]["background"], "#101010");

    let mut target = editor_with_config(&directory, default_test_config());
    assert!(target.import_settings_from_path(&export));
    assert!(target.status.starts_with("Imported settings from"));
    assert_eq!(target.settings_draft.font_size, 22.0);
    assert_eq!(target.base_config.font_size, 22.0);
    assert_eq!(target.config.font_size, 22.0);
    assert_eq!(target.base_config.theme, ThemeChoice::HighContrast);
    assert_eq!(
        target.config.keys.binding_for("surround_selection").as_deref(),
        Some("Alt+S")
    );
    assert_eq!(target.config.language_font_sizes.get("py"), Some(&18.0));

    let legacy = directory.join("legacy.json");
    fs::write(
        &legacy,
        r#"{"settings_version":0,"font_size":15.0,"line_height":0.0,"backup_limit":0,"chord_timeout_ms":0,"font_fallbacks":""}"#,
    )
    .unwrap();
    let mut migrated = editor_with_config(&directory, default_test_config());
    assert!(migrated.import_settings_from_path(&legacy));
    assert_eq!(migrated.base_config.settings_version, settings::CURRENT_SETTINGS_VERSION);
    assert_eq!(migrated.base_config.line_height, defaults_line_height());
    assert_eq!(migrated.base_config.backup_limit, 20);
    assert_eq!(migrated.base_config.chord_timeout_ms, 1000);
    assert!(!migrated.base_config.font_fallbacks.trim().is_empty());

    let invalid = directory.join("bad.json");
    fs::write(&invalid, "{nope").unwrap();
    let mut bad = editor_with_config(&directory, default_test_config());
    assert!(!bad.import_settings_from_path(&invalid));
    assert!(bad.status.starts_with("Invalid settings JSON:"));
    assert!(!bad.import_settings_from_path(&directory.join("missing.json")));
    assert!(bad.status.starts_with("Could not read settings file:"));

    let invalid_settings = directory.join("invalid-settings.json");
    fs::write(&invalid_settings, r#"{"rulers":"0"}"#).unwrap();
    assert!(!bad.import_settings_from_path(&invalid_settings));
    assert_eq!(
        bad.status,
        "Invalid settings: Rulers must be comma-separated column numbers (1-2000)"
    );
    fs::write(
        &invalid_settings,
        r#"{"language_settings":{"BAD KEY":{"tab_size":4}}}"#,
    )
    .unwrap();
    assert!(!bad.import_settings_from_path(&invalid_settings));
    assert!(bad.status.contains("Invalid language key"));

    let high_contrast = palette_for(ThemeChoice::HighContrast);
    assert_eq!(high_contrast.bg, Color32::from_rgb(0, 0, 0));
    assert_eq!(high_contrast.text, Color32::from_rgb(255, 255, 255));
    assert_eq!(high_contrast.border, Color32::from_rgb(230, 230, 230));
    let overrides = settings::ThemeOverrides {
        background: Some("#102030".to_owned()),
        keyword: Some("#ff0000".to_owned()),
        error: Some("00ff00".to_owned()),
        ..Default::default()
    };
    let overridden = palette_with_overrides(ThemeChoice::Dark, &overrides);
    assert_eq!(overridden.bg, Color32::from_rgb(0x10, 0x20, 0x30));
    assert_eq!(overridden.keyword, Color32::from_rgb(255, 0, 0));
    assert_eq!(overridden.error, Color32::from_rgb(0, 255, 0));
    assert_eq!(
        settings::parse_hex_color("#ff8000"),
        Some(Color32::from_rgb(255, 128, 0))
    );
    assert_eq!(
        settings::parse_hex_color("80ff0000"),
        Some(Color32::from_rgba_unmultiplied(0x80, 0xFF, 0, 0))
    );
    assert_eq!(settings::parse_hex_color("#12345"), None);
    assert_eq!(settings::parse_hex_color("zzzzzz"), None);

    let mut config = default_test_config();
    config.font_size = 15.0;
    config.language_font_sizes.insert("py".to_owned(), 19.0);
    config.language_font_sizes.insert("bad".to_owned(), 200.0);
    assert_eq!(config.font_size_for_path(Some(Path::new("a.py"))), 19.0);
    assert_eq!(config.font_size_for_path(Some(Path::new("A.PY"))), 19.0);
    assert_eq!(config.font_size_for_path(Some(Path::new("a.bad"))), 15.0);
    assert_eq!(config.font_size_for_path(None), 15.0);
    config.rulers = "80, 120;200 0 abc".to_owned();
    assert_eq!(config.ruler_columns(), vec![80, 120, 200]);
    fs::remove_dir_all(&directory).unwrap();
}

fn defaults_line_height() -> f32 {
    EditorConfig::default().line_height
}

#[test]
fn settings_window_renders_all_sections_and_search_finds_command_labels() {
    let directory = temp_dir("settings-ui");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.settings_open = true;
    let ctx = egui::Context::default();
    for tab in 0..13 {
        editor.settings_tab = tab;
        editor.settings_search.clear();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0))),
                ..Default::default()
            },
            |ui| editor.show_settings(ui.ctx()),
        );
        output.textures_delta.clear();
        assert!(editor.settings_open);
    }
    editor.settings_tab = 0;
    editor.settings_search = "surround".to_owned();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0))),
            ..Default::default()
        },
        |ui| editor.show_settings(ui.ctx()),
    );
    output.textures_delta.clear();
    let texts = painted_texts(&output);
    assert!(texts.iter().any(|text| text == "Editor: Surround selection"));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn settings_shows_and_searches_installed_extension_themes() {
    let directory = temp_dir("settings-themes");
    let extension_dir = directory
        .join("extensions")
        .join("installed")
        .join("acme.theme-pack");
    fs::create_dir_all(&extension_dir).unwrap();
    let manifest = serde_json::json!({
        "name": "theme-pack",
        "displayName": "Acme Theme Pack",
        "publisher": "acme",
        "version": "1.0.0",
        "apiVersion": 2,
        "capabilities": [],
        "contributes": {
            "themes": [{
                "id": "night-ocean",
                "label": "Night Ocean",
                "base": "dark",
                "colors": {"background": "#101820", "foreground": "#e0e0e0"}
            }],
            "iconThemes": [{
                "id": "demo-icons",
                "label": "Demo Icons",
                "mappings": {"rs": "RS"}
            }]
        }
    });
    fs::write(extension_dir.join("extension.json"), manifest.to_string()).unwrap();

    let mut config = default_test_config();
    config.ui.theme_extension = "acme.theme-pack:night-ocean".to_owned();
    config.ui.icon_theme = "acme.theme-pack:demo-icons".to_owned();
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        config,
        Some(directory.clone()),
    );
    editor.settings_open = true;
    editor.settings_tab = 1;
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    let texts = painted_texts(&output);
    assert!(texts.iter().any(|text| text == "Extension color theme"));
    assert!(
        texts.iter().any(|text| text.contains("Night Ocean")),
        "{texts:?}"
    );

    editor.settings_tab = 0;
    editor.settings_search = "night ocean".to_owned();
    output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    let texts = painted_texts(&output);
    assert!(texts.iter().any(|text| text == "Extension color theme"));
    assert!(
        texts.iter().any(|text| text.contains("Night Ocean")),
        "{texts:?}"
    );

    editor.settings_search = "demo icons".to_owned();
    output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    output = ctx.run_ui(raw, |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    let texts = painted_texts(&output);
    assert!(texts.iter().any(|text| text == "Right-side panel order"));
    assert!(!texts.iter().any(|text| text == "Extension color theme"));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn settings_development_mode_shows_commit_controls() {
    let directory = temp_dir("settings-development");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.settings_open = true;
    editor.settings_tab = 12;
    editor.settings_search = "development".to_owned();
    editor.settings_draft.updates.channel =
        crate::platform::updater::UpdateChannel::Development;
    editor.development_commits = vec![crate::platform::updater::DevelopmentCommit {
        hash: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        short_hash: "0123456".to_owned(),
        subject: "Add development mode".to_owned(),
        author: "Nova Dev".to_owned(),
        date: "2026-12-21T00:00:00Z".to_owned(),
    }];
    editor.development_branches = vec!["main".to_owned(), "feature".to_owned()];
    editor.development_current_branch = "main".to_owned();
    editor.development_build_progress =
        Some((2, 4, "Building release executable".to_owned()));
    editor.development_build_log = vec![
        "$ cargo build --locked --release".to_owned(),
        "Compiling nova v1.0.0-rc.4".to_owned(),
    ];
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 2200.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    let texts = painted_texts(&output);
    assert!(texts.iter().any(|text| text == "Check commits"));
    assert!(texts.iter().any(|text| text == "Add commits & build"));
    assert!(texts.iter().any(|text| text == "Cancel build"));
    assert!(texts.iter().any(|text| text == "Restore previous build"));
    assert!(texts.iter().any(|text| text == "Specific commit"));
    assert!(texts.iter().any(|text| text == "Branch"));
    assert!(
        texts
            .iter()
            .any(|text| text == "Run cargo check before building")
    );
    assert!(texts.iter().any(|text| text == "Run cargo test before staging"));
    let scroll_input = egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(Pos2::new(500.0, 400.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -1500.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..raw.clone()
    };
    let mut output = ctx.run_ui(scroll_input, |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    let mut output = ctx.run_ui(raw.clone(), |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    let mut output = ctx.run_ui(raw, |ui| editor.show_settings(ui.ctx()));
    output.textures_delta.clear();
    let texts = painted_texts(&output);
    assert!(texts.iter().any(|text| text == "Build log"));
    assert!(texts.iter().any(|text| text.contains("Building release executable")));
    assert!(
        texts
            .iter()
            .any(|text| text == "$ cargo build --locked --release")
    );
    assert!(texts.iter().any(|text| text.contains("Add development mode")));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn customization_presets_language_overrides_and_validation() {
    let mut ui = settings::UiCustomization::default();
    assert_eq!(ui.ordered_right_panels(), vec![
        settings::RightPanel::Outline,
        settings::RightPanel::AiChat,
        settings::RightPanel::Debug,
    ]);
    ui.apply_preset(settings::LayoutPreset::Focus);
    assert_eq!(ui.layout_preset, settings::LayoutPreset::Focus);
    assert!(!ui.show_explorer_panel);
    assert!(ui.compact_mode);
    assert_eq!(ui.ordered_right_panels()[0], settings::RightPanel::AiChat);
    ui.apply_preset(settings::LayoutPreset::Classic);
    assert!(ui.menu_bar);
    assert_eq!(ui.navigation, settings::NavigationStyle::MenuBar);
    assert!(ui.show_explorer_panel);
    ui.apply_preset(settings::LayoutPreset::Default);
    assert!(!ui.menu_bar);
    assert_eq!(ui.navigation, settings::NavigationStyle::TopBar);

    ui.move_right_panel(settings::RightPanel::Debug, -1);
    assert_eq!(ui.layout_preset, settings::LayoutPreset::Custom);
    assert_eq!(ui.ordered_right_panels()[1], settings::RightPanel::Debug);
    ui.move_right_panel(settings::RightPanel::Debug, -5);
    assert_eq!(ui.ordered_right_panels()[0], settings::RightPanel::Debug);
    ui.right_panel_order = vec![settings::RightPanel::Debug];
    assert_eq!(ui.ordered_right_panels().len(), 3);
    assert!(ui.ordered_right_panels().contains(&settings::RightPanel::AiChat));
    assert!(ui.ordered_right_panels().contains(&settings::RightPanel::Outline));

    let mut status = settings::StatusBarConfig::default();
    assert!(status.show_cursor && status.show_diagnostics);
    status.show_git = false;
    status.hidden_extension_items.insert("nova.nova-samples:samples-hello".to_owned());
    let json = serde_json::to_string(&status).unwrap();
    let restored: settings::StatusBarConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, status);
    assert!(!restored.show_git);

    let mut config = default_test_config();
    let workspace = settings::WorkspaceSettings::default();
    config.language_settings.insert("py".to_owned(), settings::LanguageSettings {
        tab_size: Some(4),
        word_wrap: Some(false),
        rulers: Some("88, 120".to_owned()),
        formatter: Some("lsp".to_owned()),
        diagnostics: Some(true),
        format_on_save: Some(false),
    });
    config.language_settings.insert("*".to_owned(), settings::LanguageSettings {
        tab_size: Some(2),
        ..Default::default()
    });
    assert_eq!(super::dialogs::validate_settings_draft(&config, &workspace), None);
    config.language_settings.get_mut("py").unwrap().tab_size = Some(0);
    assert_eq!(
        super::dialogs::validate_settings_draft(&config, &workspace),
        Some("Invalid per-language editor settings (check tab size, rulers, and formatter)")
    );
    config.language_settings.get_mut("py").unwrap().tab_size = Some(4);
    config.language_settings.get_mut("py").unwrap().rulers = Some("88, 0".to_owned());
    assert_eq!(
        super::dialogs::validate_settings_draft(&config, &workspace),
        Some("Invalid per-language editor settings (check tab size, rulers, and formatter)")
    );
    config.language_settings.get_mut("py").unwrap().rulers = Some("88, 2500".to_owned());
    assert_eq!(
        super::dialogs::validate_settings_draft(&config, &workspace),
        Some("Invalid per-language editor settings (check tab size, rulers, and formatter)")
    );
    config.language_settings.get_mut("py").unwrap().rulers = Some("88, 120".to_owned());
    config.language_settings.get_mut("py").unwrap().formatter = Some("bad formatter".to_owned());
    assert_eq!(
        super::dialogs::validate_settings_draft(&config, &workspace),
        Some("Invalid per-language editor settings (check tab size, rulers, and formatter)")
    );
    config.language_settings.get_mut("py").unwrap().formatter = Some("nova.nova-samples".to_owned());
    assert_eq!(super::dialogs::validate_settings_draft(&config, &workspace), None);
    config.language_settings.insert("BAD KEY".to_owned(), settings::LanguageSettings::default());
    assert_eq!(
        super::dialogs::validate_settings_draft(&config, &workspace),
        Some("Invalid language key (use extension names like py, rs, * or _)")
    );
    config.language_settings.remove("BAD KEY");
    config.language_font_sizes.insert("Bad Key".to_owned(), 14.0);
    assert_eq!(
        super::dialogs::validate_settings_draft(&config, &workspace),
        Some("Invalid language key (use extension names like py, rs, * or _)")
    );
    assert_eq!(settings::normalize_language_key(".PY"), Some("py".to_owned()));
    assert_eq!(settings::normalize_language_key("*"), Some("*".to_owned()));
    assert_eq!(settings::normalize_language_key("c++"), Some("c++".to_owned()));
    assert_eq!(settings::normalize_language_key("bad key"), None);
    assert_eq!(settings::normalize_language_key(""), None);

    let mut custom = settings::UiCustomization::default();
    custom.layout_preset = settings::LayoutPreset::Classic;
    custom.explorer_side = settings::PanelSide::Right;
    custom.navigation = settings::NavigationStyle::ActivityBar;
    custom.title_bar = settings::TitleBarStyle::TrafficLights;
    custom.compact_mode = true;
    custom.icon_style = settings::IconStyle::Minimal;
    custom.icon_theme = "nova.nova-samples:nova-samples-icons".to_owned();
    custom.theme_extension = "nova.nova-samples:nova-samples-dark".to_owned();
    let roundtrip = serde_json::to_string(&custom).unwrap();
    let restored: settings::UiCustomization = serde_json::from_str(&roundtrip).unwrap();
    assert_eq!(restored, custom);
    assert!(restored.title_bar.is_custom());
    assert!(!settings::TitleBarStyle::Native.is_custom());
}

#[test]
fn extension_language_configuration_grammar_menus_and_status_are_wired() {
    let directory = temp_dir("ext-wiring");
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/extensions");
    let package = directory.join("native-demo");
    fs::create_dir_all(package.join("syntaxes")).unwrap();
    fs::write(
        package.join("extension.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "name": "native-demo",
            "publisher": "acme",
            "displayName": "Native Declarative Demo",
            "version": "1.2.0",
            "apiVersion": 2,
            "capabilities": ["ui"],
            "contributes": {
                "commands": [
                    {
                        "command": "acme.demo.hello",
                        "title": "Hello from Nova package",
                        "category": "Demo"
                    }
                ],
                "menus": [
                    {
                        "command": "acme.demo.hello",
                        "menu": "explorer/context",
                        "group": "navigation"
                    }
                ],
                "languages": [
                    {
                        "id": "demo-lang",
                        "label": "Demo Lang",
                        "extensions": [".demo"],
                        "lineComment": "#",
                        "blockComment": { "start": "/*", "end": "*/" }
                    }
                ],
                "grammars": [
                    {
                        "language": "demo-lang",
                        "scopeName": "source.demo",
                        "path": "./syntaxes/demo.tmLanguage.json"
                    }
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        package.join("syntaxes/demo.tmLanguage.json"),
        r##"{
  "scopeName": "source.demo",
  "patterns": [
    { "match": "#.*$", "name": "comment.line.number-sign" },
    {
      "begin": "\"",
      "end": "\"",
      "name": "string.quoted.double",
      "patterns": [
        { "match": "\\\\.", "name": "constant.character.escape" }
      ]
    },
    { "match": "\\b(let|print|if|then|end)\\b", "name": "keyword.control" },
    {
      "match": "\\b([A-Za-z_][A-Za-z0-9_]*)\\s*(?=\\()",
      "captures": { "1": { "name": "entity.name.function" } }
    },
    { "match": "\\b[0-9]+\\b", "name": "constant.numeric" }
  ]
}"##,
    )
    .unwrap();
    let mut registry = crate::extensions::registry::ExtensionRegistry::new(directory.join("extensions"));
    registry.install(&package, true, false).unwrap();
    registry
        .install(&examples.join("nova-samples"), true, false)
        .unwrap();
    drop(registry);

    let mut config = default_test_config();
    config.indent_size = 8;
    let mut demo = EditorApp::new_with_config(
        Some(directory.join("app.demo")),
        "# note\nlet value = \"hi\"\ngreet(value)".to_owned(),
        String::new(),
        config.clone(),
        Some(directory.clone()),
    );
    assert_eq!(
        demo.extension_language_for_path(Path::new("app.demo")).as_deref(),
        Some("demo-lang")
    );
    assert_eq!(demo.editor_language_id().as_deref(), Some("demo-lang"));
    let syntax = demo.comment_metadata();
    assert_eq!(syntax.language, "Demo Lang");
    assert_eq!(syntax.line.as_deref(), Some("#"));
    assert_eq!(
        syntax.block.as_ref().map(|(start, end)| (start.as_str(), end.as_str())),
        Some(("/*", "*/"))
    );
    assert_eq!(demo.active_tab_size(), 8);
    let explorer_menu = demo.extension_menu_items("explorer/context");
    assert_eq!(explorer_menu.len(), 1);
    assert_eq!(explorer_menu[0].label, "Demo: Hello from Nova package");
    assert_eq!(explorer_menu[0].extension_id, "acme.native-demo");
    assert_eq!(explorer_menu[0].command, "acme.demo.hello");
    let spans = demo
        .syntax_highlighter
        .highlight_path(Some(Path::new("app.demo")), &demo.lines.join("\n"))
        .unwrap();
    for kind in [
        HighlightKind::Comment,
        HighlightKind::Keyword,
        HighlightKind::String,
        HighlightKind::Function,
    ] {
        assert!(
            spans.iter().flatten().any(|span| span.kind == kind),
            "missing {kind:?} highlight"
        );
    }

    let mut sample = EditorApp::new_with_config(
        Some(directory.join("main.sample")),
        "print(\"hi\")".to_owned(),
        String::new(),
        config,
        Some(directory.clone()),
    );
    assert_eq!(sample.editor_language_id().as_deref(), Some("sample"));
    let syntax = sample.comment_metadata();
    assert_eq!(syntax.language, "Nova Sample");
    assert_eq!(syntax.line.as_deref(), Some("#"));
    assert_eq!(
        syntax.block.as_ref().map(|(start, end)| (start.as_str(), end.as_str())),
        Some(("/*", "*/"))
    );
    assert_eq!(sample.active_tab_size(), 2);
    let editor_menu = sample.extension_menu_items("editor/context");
    assert!(
        editor_menu
            .iter()
            .any(|item| item.label == "Nova Samples: Say Hello" && item.command == "samples.hello")
    );
    let status_items = sample.extension_status_items();
    assert!(
        status_items
            .iter()
            .any(|item| item.id == "samples-hello" && item.text == "Samples")
    );
    sample
        .config
        .language_settings
        .insert(
            "sample".to_owned(),
            settings::LanguageSettings {
                tab_size: Some(6),
                ..Default::default()
            },
        );
    assert_eq!(sample.active_tab_size(), 6);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn extension_menu_when_context_and_task_providers_drive_editor_state() {
    let directory = temp_dir("ext-context");
    let package = directory.join("contextual-package");
    fs::create_dir_all(&package).unwrap();
    let manifest = serde_json::json!({
        "name": "contextual",
        "publisher": "acme",
        "displayName": "Contextual",
        "version": "1.0.0",
        "apiVersion": 2,
        "capabilities": ["ui", "process"],
        "contributes": {
            "commands": [
                { "command": "acme.context.vp", "title": "Vp Action", "category": "Context" },
                { "command": "acme.context.rs", "title": "Rs Action", "category": "Context" },
                { "command": "acme.context.explorer", "title": "Explorer Action", "category": "Context" }
            ],
            "menus": [
                {
                    "command": "acme.context.vp",
                    "menu": "editor/context",
                    "group": "navigation",
                    "when": "editorTextFocus && resourceExtname == .vp && workspaceTrusted"
                },
                {
                    "command": "acme.context.rs",
                    "menu": "editor/context",
                    "group": "navigation",
                    "when": "editorTextFocus && resourceExtname == .rs"
                },
                {
                    "command": "acme.context.explorer",
                    "menu": "explorer/context",
                    "group": "navigation",
                    "when": "explorerViewletFocus && resourceFilename == 'active.vp'"
                }
            ],
            "keybindings": [
                {
                    "command": "acme.context.vp",
                    "key": "ctrl+alt+v",
                    "when": "editorTextFocus && resourceExtname == .vp"
                },
                {
                    "command": "acme.context.rs",
                    "key": "ctrl+alt+r",
                    "when": "editorTextFocus && resourceExtname == .rs"
                }
            ],
            "taskProviders": [{
                "id": "contextual-tasks",
                "label": "Contextual tasks",
                "languages": ["plaintext"],
                "tasks": [{ "name": "Contextual: Echo", "command": "echo", "args": ["contextual-task"] }]
            }]
        }
    });
    fs::write(package.join("extension.json"), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    let mut registry = crate::extensions::registry::ExtensionRegistry::new(directory.join("extensions"));
    registry.install(&package, true, false).unwrap();
    drop(registry);

    let mut editor = EditorApp::new_with_config(
        Some(directory.join("active.vp")),
        "content".to_owned(),
        String::new(),
        default_test_config(),
        Some(directory.clone()),
    );
    let editor_menu = editor.extension_menu_items("editor/context");
    assert_eq!(editor_menu.len(), 1, "{editor_menu:?}");
    assert_eq!(editor_menu[0].command, "acme.context.vp");
    assert_eq!(editor_menu[0].label, "Context: Vp Action");
    let explorer_menu = editor.extension_menu_items("explorer/context");
    assert_eq!(explorer_menu.len(), 1, "{explorer_menu:?}");
    assert_eq!(explorer_menu[0].command, "acme.context.explorer");
    let context = editor.extension_context_state(true, false, false);
    assert!(context.editor_focused && context.editor_text_focus && !context.explorer_focused);
    assert!(context.workspace_trusted);
    assert_eq!(context.resource_extname.as_deref(), Some(".vp"));
    assert_eq!(context.resource_filename.as_deref(), Some("active.vp"));
    assert!(crate::extensions::context::evaluate_when(
        "editorTextFocus && resourceExtname == .vp",
        &context
    ));
    assert!(!crate::extensions::context::evaluate_when(
        "editorTextFocus && resourceExtname == .rs",
        &context
    ));

    editor.file = Some(directory.join("active.rs"));
    let editor_menu = editor.extension_menu_items("editor/context");
    assert!(
        editor_menu.iter().any(|item| item.command == "acme.context.rs"),
        "{editor_menu:?}"
    );
    assert!(
        editor_menu.iter().any(|item| item.command == "nova.rust.check"),
        "{editor_menu:?}"
    );
    let explorer_menu = editor.extension_menu_items("explorer/context");
    assert!(explorer_menu.is_empty(), "{explorer_menu:?}");

    let tasks = editor.task_all_tasks();
    assert!(
        tasks.iter().any(|task| task.name == "Contextual: Echo" && task.command == "echo"),
        "{tasks:?}"
    );
    assert_eq!(editor.task_task_source("Contextual: Echo"), "Extension");
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn marketplace_search_focuses_query_and_blocks_editor_typing() {
    let directory = temp_dir("marketplace-focus");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.mode = Mode::Insert;
    editor.lines = vec!["draft".to_owned()];
    editor.col = 5;
    editor.open_extension_manager(Some(0));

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
                editor.show_extensions_window(&ctx);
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

    run(&mut editor, vec![Event::Text("d".to_owned())]);
    assert_eq!(editor.extensions_ui.query, "d");
    assert_eq!(editor.lines, ["draft"]);

    editor.extensions_ui.open = false;
    run(&mut editor, Vec::new());
    run(&mut editor, vec![Event::Text("x".to_owned())]);
    assert_eq!(editor.lines, ["draftx"]);
    fs::remove_dir_all(&directory).unwrap();
}

fn remote_language_extension(
    id: &str,
    display_name: &str,
    language_id: &str,
    language_label: &str,
    extensions: &[&str],
    filenames: &[&str],
    downloads: u64,
    verified: bool,
) -> RemoteExtension {
    RemoteExtension {
        id: id.to_owned(),
        publisher: "acme".to_owned(),
        publisher_display: if verified { "Nova".to_owned() } else { "acme".to_owned() },
        name: "lang".to_owned(),
        display_name: display_name.to_owned(),
        description: String::new(),
        version: "1.0.0".to_owned(),
        installs: 0,
        downloads,
        rating: 4.5,
        rating_count: 2,
        verified,
        community: false,
        categories: vec!["Programming Languages".to_owned()],
        languages: vec![RemoteLanguage {
            id: language_id.to_owned(),
            label: language_label.to_owned(),
            extensions: extensions.iter().map(|value| (*value).to_owned()).collect(),
            filenames: filenames.iter().map(|value| (*value).to_owned()).collect(),
        }],
        download_url: "https://github.com/GmosNM/Nova---Editor/releases/download/extensions-v1/demo.novaext".to_owned(),
        sha256: None,
        icon_url: None,
        screenshots: Vec::new(),
        source: RemoteExtensionSource::NovaCatalog,
    }
}

#[test]
fn language_suggestion_offers_disabled_installed_extension_and_clears_after_enable() {
    let directory = temp_dir("language-disabled");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.file = Some(directory.join("main.rs"));
    assert!(editor.language_extension_suggestion().is_none());
    editor.extensions.set_enabled("nova.rust", false).unwrap();
    let suggestion = editor.language_extension_suggestion().expect("disabled rust suggestion");
    assert_eq!(suggestion.trigger, ".rs");
    match suggestion.action {
        LanguageExtensionAction::Enable {
            extension_id,
            display_name,
        } => {
            assert_eq!(extension_id, "nova.rust");
            assert!(!display_name.is_empty());
        }
        other => panic!("expected enable action, got {other:?}"),
    }
    editor.extensions.set_enabled("nova.rust", true).unwrap();
    assert!(editor.language_extension_suggestion().is_none());
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn language_suggestion_prefers_catalog_extension_and_renders_banner() {
    let directory = temp_dir("language-banner");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.file = Some(directory.join("src").join("main.zig"));
    editor.extensions_ui.language_catalog = Some(vec![
        remote_language_extension(
            "acme.zig-low",
            "Zig Basic",
            "zig",
            "Zig",
            &["zig"],
            &[],
            2,
            false,
        ),
        remote_language_extension(
            "acme.zig",
            "Zig Tools",
            "zig",
            "Zig",
            &[".ZIG"],
            &[],
            5,
            true,
        ),
        remote_language_extension(
            "acme.make",
            "Make Tools",
            "make",
            "Make",
            &["mk"],
            &["Makefile"],
            100,
            false,
        ),
    ]);
    let suggestion = editor
        .language_extension_suggestion()
        .expect("zig catalog suggestion");
    assert_eq!(suggestion.language_label, "Zig");
    assert_eq!(suggestion.trigger, ".zig");
    match &suggestion.action {
        LanguageExtensionAction::Download(entry) => {
            assert_eq!(entry.id, "acme.zig");
            assert_eq!(entry.display_name, "Zig Tools");
        }
        other => panic!("expected download action, got {other:?}"),
    }

    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0))),
            ..Default::default()
        },
        |ui| {
            editor.show_language_extension_banner(ui, &ctx);
        },
    );
    let painted = painted_texts(&output).join("\n");
    assert!(painted.contains("Detected Zig (.zig)"), "{painted}");
    assert!(painted.contains("Download Zig Tools"), "{painted}");
    output.textures_delta.clear();

    editor.file = Some(directory.join("Makefile"));
    let make = editor
        .language_extension_suggestion()
        .expect("filename catalog suggestion");
    assert_eq!(make.trigger, "Makefile");
    assert_eq!(make.language_label, "Make");
    match make.action {
        LanguageExtensionAction::Download(entry) => assert_eq!(entry.id, "acme.make"),
        other => panic!("expected make download, got {other:?}"),
    }

    editor.file = Some(directory.join("notes.txt"));
    assert!(editor.language_extension_suggestion().is_none());

    editor.file = Some(directory.join("data.unknownlang"));
    let browse = editor
        .language_extension_suggestion()
        .expect("browse fallback suggestion");
    assert_eq!(browse.trigger, ".unknownlang");
    match browse.action {
        LanguageExtensionAction::Browse { query } => assert_eq!(query, "unknownlang"),
        other => panic!("expected browse action, got {other:?}"),
    }
    editor
        .extensions_ui
        .language_prompt_dismissed
        .insert(browse.key.clone());
    assert!(editor.language_extension_suggestion().is_none());

    editor.file = Some(directory.join("main.zig"));
    let zig = editor.language_extension_suggestion().expect("zig suggestion");
    editor
        .extensions_ui
        .language_prompt_dismissed
        .insert(zig.key);
    assert!(editor.language_extension_suggestion().is_none());
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn theme_editor_draft_import_export_and_preview_palette() {
    let directory = temp_dir("theme-io");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.settings_draft.theme = ThemeChoice::HighContrast;
    editor.settings_draft.theme_overrides.background = Some("#202020".to_owned());
    editor.settings_draft.theme_overrides.keyword = Some("#ff00aa".to_owned());
    editor.settings_draft.ui.theme_extension = "acme.demo:ocean".to_owned();
    let exported = directory.join("nova-theme.json");
    assert!(editor.export_theme_draft_to_path(&exported));
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&exported).unwrap()).unwrap();
    assert_eq!(json["format"], "nova-theme/v1");
    assert_eq!(json["theme"], "highcontrast");
    assert_eq!(json["theme_extension"], "acme.demo:ocean");
    assert_eq!(json["theme_overrides"]["keyword"], "#ff00aa");

    let mut target = editor_with_config(&directory, default_test_config());
    assert!(target.import_theme_draft_from_path(&exported));
    assert_eq!(target.settings_draft.theme, ThemeChoice::HighContrast);
    assert_eq!(target.settings_draft.ui.theme_extension, "acme.demo:ocean");
    assert_eq!(target.settings_draft.theme_overrides.background.as_deref(), Some("#202020"));
    assert_eq!(target.settings_draft.theme_overrides.keyword.as_deref(), Some("#ff00aa"));
    // Import updates the preview draft but leaves saved configuration untouched until Save.
    assert_eq!(target.base_config.theme, settings::EditorConfig::default().theme);
    assert!(target.status.contains("Imported theme"));

    let palette = crate::app::palette_with_extension_theme(
        target.settings_draft.theme,
        &target.settings_draft.theme_overrides,
        &target.settings_draft.ui,
        &[],
    );
    assert_eq!(palette.keyword, settings::parse_hex_color("#ff00aa").unwrap());
    assert_eq!(palette.bg, settings::parse_hex_color("#202020").unwrap());

    let overrides_only = directory.join("overrides.json");
    fs::write(&overrides_only, r##"{"accent":"#112233"}"##).unwrap();
    let mut third = editor_with_config(&directory, default_test_config());
    assert!(third.import_theme_draft_from_path(&overrides_only));
    assert_eq!(third.settings_draft.theme_overrides.accent.as_deref(), Some("#112233"));

    let malformed = directory.join("bad-theme.json");
    fs::write(&malformed, "{not json").unwrap();
    assert!(!third.import_theme_draft_from_path(&malformed));
    assert!(third.status.starts_with("Invalid theme JSON"));
    let array = directory.join("array-theme.json");
    fs::write(&array, "[]").unwrap();
    assert!(!third.import_theme_draft_from_path(&array));
    assert!(third.status.contains("JSON object"));
    let bad_theme = directory.join("bad-choice.json");
    fs::write(&bad_theme, r#"{"theme":"ultraviolet"}"#).unwrap();
    assert!(!third.import_theme_draft_from_path(&bad_theme));
    assert!(third.status.contains("Invalid theme choice"));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn icon_editor_draft_import_export_preview_and_custom_mapping_resolution() {
    let directory = temp_dir("icon-io");
    let mut editor = editor_with_config(&directory, default_test_config());
    editor.settings_draft.ui.icon_theme = "acme.demo:icons".to_owned();
    editor.settings_draft.ui.icon_style = settings::IconStyle::Minimal;
    editor.settings_draft.custom_icons = "*.rs=RX\nDockerfile=DK".to_owned();
    let exported = directory.join("nova-icons.json");
    assert!(editor.export_icon_draft_to_path(&exported));
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&exported).unwrap()).unwrap();
    assert_eq!(json["format"], "nova-icons/v1");
    assert_eq!(json["icon_theme"], "acme.demo:icons");
    assert_eq!(json["custom_icons"], "*.rs=RX\nDockerfile=DK");

    let mut target = editor_with_config(&directory, default_test_config());
    assert!(target.import_icon_draft_from_path(&exported));
    assert_eq!(target.settings_draft.ui.icon_theme, "acme.demo:icons");
    assert_eq!(target.settings_draft.ui.icon_style, settings::IconStyle::Minimal);
    assert_eq!(target.settings_draft.custom_icons, "*.rs=RX\nDockerfile=DK");
    assert!(target.status.contains("Imported icon theme"));
    assert!(target.base_config.custom_icons.is_empty());

    let parsed = crate::app::explorer::parse_custom_icons(&target.settings_draft.custom_icons);
    assert_eq!(
        crate::app::explorer::resolve_custom_icon(&parsed, "main.rs", false),
        Some("RX")
    );
    assert_eq!(
        crate::app::explorer::resolve_custom_icon(&parsed, "Dockerfile", false),
        Some("DK")
    );
    assert_eq!(
        crate::app::explorer::resolve_custom_icon(&parsed, "README.md", false),
        None
    );
    assert_eq!(
        crate::app::explorer::resolve_custom_icon(&parsed, "src", true),
        None
    );

    let nested = directory.join("nested-icons.json");
    fs::write(
        &nested,
        r##"{"ui":{"icon_theme":"acme.nested:set","icon_style":"badges"},"custom_icons":"*.sql=SQL"}"##,
    )
    .unwrap();
    let mut third = editor_with_config(&directory, default_test_config());
    assert!(third.import_icon_draft_from_path(&nested));
    assert_eq!(third.settings_draft.ui.icon_theme, "acme.nested:set");
    assert_eq!(third.settings_draft.ui.icon_style, settings::IconStyle::Badges);
    assert_eq!(third.settings_draft.custom_icons, "*.sql=SQL");

    let malformed = directory.join("bad-icons.json");
    fs::write(&malformed, "{not json").unwrap();
    assert!(!third.import_icon_draft_from_path(&malformed));
    assert!(third.status.starts_with("Invalid icon theme JSON"));
    let wrong_type = directory.join("wrong-icons.json");
    fs::write(&wrong_type, r#"{"icon_theme":42}"#).unwrap();
    assert!(!third.import_icon_draft_from_path(&wrong_type));
    assert!(third.status.contains("icon_theme must be a string"));
    let empty = directory.join("empty-icons.json");
    fs::write(&empty, "{}").unwrap();
    assert!(!third.import_icon_draft_from_path(&empty));
    assert!(third.status.contains("must include icon_theme"));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn large_document_threshold_switches_mode() {
    let mut huge = EditorApp::new(
        None,
        (0..50_001)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\n"),
        String::new(),
    );
    assert!(huge.is_large_document());
    assert!(huge.large_document_mode);
    huge.lines.truncate(100);
    assert!(!huge.is_large_document());
    assert!(!huge.large_document_mode);

    let directory = temp_dir("large-threshold");
    let mut config = default_test_config();
    config.large_file_mode_mb = 1;
    let mut byte_large = EditorApp::new_with_config(
        None,
        "x".repeat(1024 * 1024 + 5),
        String::new(),
        config,
        Some(directory.clone()),
    );
    assert!(byte_large.is_large_document());
    assert!(byte_large.large_document_mode);
    byte_large.lines = vec!["small".to_owned()];
    assert!(!byte_large.is_large_document());
    assert!(!byte_large.large_document_mode);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn randomized_editing_preserves_invariants_and_undo_redo_roundtrips() {
    let initial = "alpha(beta) gamma alpha\ndelta(beta) gamma\nlast line".to_owned();
    let mut editor = EditorApp::new(None, initial.clone(), String::new());
    editor.mode = Mode::Insert;
    let mut rng = TestRng(0x9E37_79B9_7F4A_7C15);
    let inserts = [
        "a", "xyz", "(", "[", "{", "\n", "é", "e\u{301}", "😀", " ", "\t", "foo(", "alpha",
    ];
    let keys = [
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowDown,
        Key::Home,
        Key::End,
    ];
    for _ in 0..140 {
        match rng.below(12) {
            0..=2 => editor.insert_text(inserts[rng.below(inserts.len())]),
            3 => editor.insert_newline(),
            4 => editor.backspace_at_cursors(),
            5 => editor.delete_char(),
            6 => {
                let key = keys[rng.below(keys.len())];
                let extend = rng.below(3) == 0;
                editor.move_caret(key, extend);
            }
            7 => {
                editor.selection_anchor = None;
                editor.extra_cursors.clear();
                editor.extra_selections.clear();
                editor.box_selection = None;
                editor.clamp_cursor();
                editor.select_all_occurrences();
            }
            8 => editor.add_next_occurrence(),
            9 => {
                if editor.selection_range().is_none() {
                    editor.select_word_at_cursor();
                }
                let (open, close) = match rng.below(4) {
                    0 => ("(", ")"),
                    1 => ("[", "]"),
                    2 => ("{", "}"),
                    _ => ("\"", "\""),
                };
                editor.surround_selection_with(open, close);
            }
            10 => {
                if rng.below(2) == 0 {
                    editor.undo();
                } else {
                    editor.redo();
                }
            }
            _ => {
                editor.jump_to_matching_bracket();
            }
        }
        assert_editor_invariants(&editor);
    }
    let final_lines = editor.lines.clone();
    let mut guard = 0;
    while !editor.undo.is_empty() && guard < 500 {
        editor.undo();
        assert_editor_invariants(&editor);
        guard += 1;
    }
    assert_eq!(editor.lines.join("\n"), initial);
    let mut redo_guard = 0;
    while !editor.redo.is_empty() && redo_guard < 500 {
        editor.redo();
        assert_editor_invariants(&editor);
        redo_guard += 1;
    }
    assert_eq!(editor.lines, final_lines);

    let directory = temp_dir("fuzz-save");
    let path = directory.join("roundtrip.txt");
    let mut saved = EditorApp::new_with_config(
        Some(path.clone()),
        "héllo 😀\nsecond line".to_owned(),
        String::new(),
        default_test_config(),
        Some(directory.clone()),
    );
    saved.mode = Mode::Insert;
    saved.set_encoding(TextEncoding::Utf16Le);
    saved.set_line_ending(LineEnding::CrLf);
    assert!(saved.save_to_path_with_format(path.clone(), false));
    let bytes = fs::read(&path).unwrap();
    assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
    let mut reopened = editor_with_config(&directory, default_test_config());
    reopened.open_path(path);
    assert_eq!(reopened.encoding, TextEncoding::Utf16Le);
    assert_eq!(reopened.line_ending, LineEnding::CrLf);
    assert_eq!(reopened.lines, ["héllo 😀", "second line"]);
    assert_eq!(reopened.to_text(), "héllo 😀\r\nsecond line");
    fs::remove_dir_all(&directory).unwrap();
}

const JS_PROVIDERS_FIXTURE: &str = r#"
const nova = require('@nova/api');

exports.activate = function activate(context) {
  const initialUri = nova.window.activeEditor
    ? nova.window.activeEditor.document.uri
    : nova.Uri.file('');

  function activeUri() {
    const editor = nova.window.activeEditor;
    return editor && editor.document ? editor.document.uri : initialUri;
  }

  context.subscriptions.push(
    nova.languages.registerCompletionProvider('javascript', {
      complete(document, position) {
        const item = new nova.CompletionItem('answer', nova.CompletionItemKind.Variable);
        item.detail = 'const answer';
        item.insertText = 'answer';
        return [item];
      }
    }, { triggerCharacters: ['.'] }),
    nova.languages.registerHoverProvider('javascript', {
      hover(document, position) {
        return new nova.Hover(new nova.MarkdownString('**answer** const number'));
      }
    }),
    nova.languages.registerSignatureHelpProvider('javascript', {
      signatureHelp(document, position) {
        const help = new nova.SignatureHelp();
        const signature = new nova.SignatureInformation('log(value)', 'Logs a value');
        signature.parameters.push(new nova.ParameterInformation('value', 'Value to log'));
        help.signatures.push(signature);
        help.activeSignature = 0;
        help.activeParameter = 0;
        return help;
      }
    }, { triggerCharacters: ['('] }),
    nova.languages.registerDefinitionProvider('javascript', {
      definition(document, position) {
        return new nova.Location(document.uri, new nova.Range(0, 6, 0, 12));
      }
    }),
    nova.languages.registerDeclarationProvider('javascript', {
      declaration(document, position) {
        return new nova.Location(document.uri, new nova.Range(0, 0, 0, 5));
      }
    }),
    nova.languages.registerImplementationProvider('javascript', {
      implementation(document, position) {
        return new nova.Location(document.uri, new nova.Range(0, 6, 0, 12));
      }
    }),
    nova.languages.registerTypeDefinitionProvider('javascript', {
      typeDefinition(document, position) {
        return new nova.Location(document.uri, new nova.Range(1, 0, 1, 6));
      }
    }),
    nova.languages.registerDocumentHighlightProvider('javascript', {
      highlights(document, position) {
        return [
          new nova.DocumentHighlight(new nova.Range(0, 6, 0, 12), nova.DocumentHighlightKind.Read),
          new nova.DocumentHighlight(new nova.Range(1, 0, 1, 6), nova.DocumentHighlightKind.Write),
        ];
      }
    }),
    nova.languages.registerReferencesProvider('javascript', {
      references(document, position, referenceContext, token) {
        return [
          new nova.Location(document.uri, new nova.Range(0, 6, 0, 12)),
          new nova.Location(document.uri, new nova.Range(1, 0, 1, 6)),
        ];
      }
    }),
    nova.languages.registerRenameProvider('javascript', {
      rename(document, position, newName, token) {
        const edit = new nova.WorkspaceEdit();
        edit.replace(document.uri, new nova.Range(1, 0, 1, 6), newName);
        return edit;
      }
    }),
    nova.languages.registerFormattingProvider('javascript', {
      formatDocument(document, options, token) {
        return [nova.TextEdit.replace(new nova.Range(0, 0, 0, 5), 'let')];
      }
    }),
    nova.languages.registerRangeFormattingProvider('javascript', {
      formatRange(document, range, options, token) {
        return [nova.TextEdit.replace(range, 'var')];
      }
    }),
    nova.languages.registerOnTypeFormattingProvider('javascript', {
      formatOnType(document, position, ch, options, token) {
        return [nova.TextEdit.insert(position, ';')];
      }
    }, { triggerCharacters: [';'] }),
    nova.languages.registerCodeActionsProvider('javascript', {
      codeActions(document, range, actionContext, token) {
        const fix = new nova.CodeAction('Apply fix', nova.CodeActionKind.QuickFix);
        const fixEdit = new nova.WorkspaceEdit();
        fixEdit.replace(document.uri, new nova.Range(0, 0, 0, 5), 'let');
        fix.edit = fixEdit;

        const run = new nova.CodeAction('Run command action', nova.CodeActionKind.QuickFix);
        run.command = { title: 'Run command action', command: 'demo.codeActionCommand', arguments: [] };

        const organize = new nova.CodeAction('Organize', nova.CodeActionKind.SourceOrganizeImports);
        const organizeEdit = new nova.WorkspaceEdit();
        organizeEdit.replace(document.uri, new nova.Range(0, 0, 0, 5), 'var');
        organize.edit = organizeEdit;

        let actions = [fix, run, organize];
        const only = Array.isArray(actionContext.only) ? actionContext.only[0] : actionContext.only;
        if (only) {
          actions = actions.filter((action) => {
            const kind = action.kind && action.kind.value ? action.kind.value : String(action.kind || '');
            return kind === only || kind.startsWith(only + '.');
          });
        }
        return actions;
      }
    }, { providedCodeActionKinds: [nova.CodeActionKind.QuickFix, nova.CodeActionKind.SourceOrganizeImports] }),
    nova.languages.registerDocumentSymbolProvider('javascript', {
      documentSymbols(document, token) {
        return [
          new nova.DocumentSymbol(
            'answer',
            'const',
            nova.SymbolKind.Variable,
            new nova.Range(0, 0, 0, 17),
            new nova.Range(0, 6, 0, 12)
          ),
        ];
      }
    }),
    nova.languages.registerWorkspaceSymbolProvider({
      workspaceSymbols(query, token) {
        if (!String(query).toLowerCase().includes('ans')) return [];
        return [new nova.SymbolInformation('answer', nova.SymbolKind.Variable, new nova.Range(0, 6, 0, 12), activeUri())];
      }
    }),
    nova.languages.registerCodeLensProvider('javascript', {
      codeLenses(document, token) {
        return [new nova.CodeLens(new nova.Range(0, 0, 0, 5), { title: 'Lens', command: 'demo.lensCommand', arguments: [] })];
      }
    }),
    nova.languages.registerDocumentLinkProvider('javascript', {
      documentLinks(document, token) {
        return [{ range: new nova.Range(0, 6, 0, 12), target: document.uri, tooltip: 'Open declaration' }];
      }
    }),
    nova.languages.registerFoldingRangeProvider('javascript', {
      foldingRanges(document, options, token) {
        return [{ start: 0, end: 1, kind: 'region' }];
      }
    }),
    nova.languages.registerInlayHintsProvider('javascript', {
      inlayHints(document, range, token) {
        return [{ position: new nova.Position(0, 5), label: ': number', kind: 1, paddingLeft: true, paddingRight: false }];
      }
    }),
    nova.languages.registerSelectionRangeProvider('javascript', {
      selectionRanges(document, positions, token) {
        return [{ range: new nova.Range(0, 5, 0, 12) }];
      }
    }),
    nova.languages.registerSemanticTokensProvider('javascript', {
      semanticTokens(document, token) {
        return { data: [0, 0, 5, 0, 0] };
      }
    }, { tokenTypes: ['keyword'], tokenModifiers: [] }),
    nova.commands.register('demo.codeActionCommand', () => 'codeaction-ran'),
    nova.commands.register('demo.lensCommand', () => 'lens-ran'),
    nova.commands.register('demo.decorate', () => {
      const editor = nova.window.activeEditor;
      if (!editor) return 'no-editor';
      const decoration = nova.window.createDecorationType({
        backgroundColor: '#123456',
        after: { contentText: ' <--' },
      });
      context.subscriptions.push(decoration);
      editor.setDecorations(decoration, [new nova.Range(0, 0, 0, 5)]);
      return 'decorated';
    }),
    nova.commands.register('demo.applyEdit', async () => {
      const editor = nova.window.activeEditor;
      if (!editor) return 'no-editor';
      const edit = new nova.WorkspaceEdit();
      edit.replace(editor.document.uri, new nova.Range(0, 0, 0, 5), 'let');
      const applied = await nova.workspace.applyEdit(edit);
      return 'edit-applied:' + (applied ? 'yes' : 'no');
    }),
    nova.commands.register('demo.interactive', async () => {
      const choice = await nova.window.info('Choose?', ['Yes', 'No']);
      return 'chosen:' + String(choice);
    }),
    nova.commands.register('demo.prompt', async () => {
      const name = await nova.window.showInput({ prompt: 'Name?' });
      const pick = await nova.window.showQuickPick(['Alpha', 'Beta'], { placeholder: 'Pick' });
      return 'prompt:' + String(name) + ':' + String(pick);
    })
  );
};

exports.deactivate = function deactivate() {};
"#;

#[test]
fn javascript_language_providers_bridge_into_editor_actions_and_features() {
    if crate::extensions::js_host::find_node_executable().is_err() {
        eprintln!("skipping JS provider integration test: Node.js is not available");
        return;
    }
    fn wait_for_status(editor: &mut EditorApp, ctx: &egui::Context, expected: &str) {
        for _ in 0..1200 {
            editor.poll_extensions(ctx);
            if editor.status == expected {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "timed out waiting for status `{expected}`; last status `{}`, last error {:?}",
            editor.status, editor.extensions.last_error
        );
    }

    let directory = temp_dir("js-providers");
    let workspace = directory.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let source_path = workspace.join("demo.js");
    fs::write(&source_path, "const answer = 1;\nanswer").unwrap();
    let package = directory.join("package");
    fs::create_dir_all(package.join("out")).unwrap();
    fs::write(
        package.join("extension.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "name": "js-providers",
            "publisher": "acme",
            "displayName": "JS Providers",
            "version": "1.0.0",
            "apiVersion": 2,
            "main": "./out/extension.js",
            "capabilities": ["ui", "workspaceRead", "workspaceWrite"],
            "activationEvents": ["onLanguage:javascript"],
            "contributes": {
                "commands": [
                    { "command": "demo.codeActionCommand", "title": "Code Action Command" },
                    { "command": "demo.lensCommand", "title": "Lens Command" },
                    { "command": "demo.decorate", "title": "Decorate" },
                    { "command": "demo.applyEdit", "title": "Apply Edit" },
                    { "command": "demo.interactive", "title": "Interactive" },
                    { "command": "demo.prompt", "title": "Prompt" }
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(package.join("out/extension.js"), JS_PROVIDERS_FIXTURE).unwrap();

    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        default_test_config(),
        Some(directory.clone()),
    );
    editor.open_workspace_path(workspace.clone());
    editor.approve_workspace_trust();
    editor.open_path(source_path.clone());
    editor.extensions.install(&package, true, false).unwrap();
    editor.on_extensions_changed();

    let ctx = egui::Context::default();
    let provider_kinds = [
        "completion",
        "hover",
        "signatureHelp",
        "definition",
        "declaration",
        "implementation",
        "typeDefinition",
        "documentHighlight",
        "references",
        "rename",
        "formatting",
        "rangeFormatting",
        "onTypeFormatting",
        "codeAction",
        "documentSymbol",
        "workspaceSymbol",
        "codeLens",
        "documentLink",
        "foldingRange",
        "semanticTokens",
        "inlayHint",
        "selectionRange",
    ];
    let mut attempts = 0;
    loop {
        editor.poll_extensions(&ctx);
        let missing = provider_kinds
            .iter()
            .copied()
            .filter(|kind| editor.active_js_providers(kind).is_empty())
            .collect::<Vec<_>>();
        if missing.is_empty() {
            break;
        }
        attempts += 1;
        assert!(
            attempts < 1200,
            "timed out waiting for JS providers {missing:?}; status `{}`, last error {:?}",
            editor.status,
            editor.extensions.last_error
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(editor.editor_language_id().as_deref(), Some("javascript"));

    editor.row = 1;
    editor.col = 3;
    assert!(editor.text_triggers_completion("."));
    assert!(editor.request_js_completion("ans"));
    assert!(editor.lsp.completion_open());
    let completions = editor.lsp.completions();
    assert_eq!(completions.len(), 1);
    assert_eq!(completions[0].label, "answer");
    assert_eq!(completions[0].insert_text, "answer");
    editor.lsp.close_completion();

    assert!(editor.request_hover_with_providers(
        lsp::Position {
            line: 1,
            character: 2,
        },
        false,
    ));
    assert_eq!(editor.lsp.hover(), Some("**answer** const number"));

    assert!(editor.request_signature_help_with_providers(lsp::Position {
        line: 1,
        character: 6,
    }));
    let signature = editor.lsp.signature_help().cloned().expect("signature help");
    assert_eq!(signature.label, "log(value)");
    assert_eq!(signature.active_range, Some(4..9));
    assert_eq!(signature.documentation.as_deref(), Some("Logs a value"));
    assert_eq!(
        signature.parameter_documentation.as_deref(),
        Some("Value to log")
    );
    assert_eq!(signature.signature_count, 1);
    assert!(editor.lsp.signature_help_active());

    let query_position = lsp::Position {
        line: 1,
        character: 2,
    };
    assert!(editor.request_definition_with_providers(query_position));
    let definition = editor.lsp.take_definition().expect("definition");
    assert_eq!(
        definition.position,
        lsp::Position {
            line: 0,
            character: 6,
        }
    );
    assert!(definition.uri.to_ascii_lowercase().contains("demo.js"));

    assert!(editor.request_navigation_with_providers(
        lsp::NavigationKind::Declaration,
        query_position,
    ));
    let (kind, declaration) = editor.lsp.take_navigation().expect("declaration");
    assert_eq!(kind, lsp::NavigationKind::Declaration);
    assert_eq!(
        declaration.position,
        lsp::Position {
            line: 0,
            character: 0,
        }
    );
    assert!(editor.request_navigation_with_providers(
        lsp::NavigationKind::Implementation,
        query_position,
    ));
    let (kind, implementation) = editor.lsp.take_navigation().expect("implementation");
    assert_eq!(kind, lsp::NavigationKind::Implementation);
    assert_eq!(
        implementation.position,
        lsp::Position {
            line: 0,
            character: 6,
        }
    );
    assert!(editor.request_navigation_with_providers(
        lsp::NavigationKind::TypeDefinition,
        query_position,
    ));
    let (kind, type_definition) = editor.lsp.take_navigation().expect("type definition");
    assert_eq!(kind, lsp::NavigationKind::TypeDefinition);
    assert_eq!(
        type_definition.position,
        lsp::Position {
            line: 1,
            character: 0,
        }
    );

    assert!(editor.request_document_highlights_with_providers(query_position));
    let highlights = editor.lsp.document_highlights().to_vec();
    assert_eq!(highlights.len(), 2);
    assert_eq!(highlights[0].kind, 2);
    assert_eq!(
        highlights[0].start,
        lsp::Position {
            line: 0,
            character: 6,
        }
    );
    assert_eq!(highlights[1].kind, 3);
    assert_eq!(
        highlights[1].end,
        lsp::Position {
            line: 1,
            character: 6,
        }
    );
    editor.lsp.clear_document_highlights();
    let now = std::time::Instant::now();
    editor.request_document_highlights_if_due(now);
    assert!(editor.lsp.document_highlights().is_empty());
    editor.request_document_highlights_if_due(now + Duration::from_millis(200));
    assert_eq!(editor.lsp.document_highlights().len(), 2);

    assert!(editor.request_references_with_providers(query_position));
    let references = editor.lsp.take_references().expect("references").unwrap();
    assert_eq!(references.len(), 2);
    assert_eq!(
        references[0].position,
        lsp::Position {
            line: 0,
            character: 6,
        }
    );
    assert_eq!(
        references[1].position,
        lsp::Position {
            line: 1,
            character: 0,
        }
    );
    assert!(
        references
            .iter()
            .all(|location| location.uri.to_ascii_lowercase().contains("demo.js"))
    );

    assert!(editor.request_rename_with_providers(query_position, "total".to_owned()));
    let rename = editor.lsp.take_rename().expect("rename").unwrap();
    assert_eq!(rename.len(), 1);
    assert_eq!(rename[0].edits.len(), 1);
    assert_eq!(rename[0].edits[0].1, "total");
    assert_eq!(
        rename[0].edits[0].0.start,
        lsp::Position {
            line: 1,
            character: 0,
        }
    );
    assert_eq!(
        rename[0].edits[0].0.end,
        lsp::Position {
            line: 1,
            character: 6,
        }
    );
    let rename_path = lsp::uri_to_path(&rename[0].uri).expect("rename path");
    assert_eq!(
        fs::canonicalize(&rename_path).unwrap(),
        fs::canonicalize(&source_path).unwrap()
    );

    assert!(editor.request_format_with_providers(2));
    let format = editor.lsp.take_format().expect("format result").unwrap();
    assert_eq!(format.len(), 1);
    assert_eq!(format[0].edits.len(), 1);
    assert_eq!(format[0].edits[0].1, "let");
    assert_eq!(
        format[0].edits[0].0.start,
        lsp::Position {
            line: 0,
            character: 0,
        }
    );
    assert_eq!(
        format[0].edits[0].0.end,
        lsp::Position {
            line: 0,
            character: 5,
        }
    );

    let line_start = lsp::Position {
        line: 0,
        character: 0,
    };
    let line_header_end = lsp::Position {
        line: 0,
        character: 5,
    };
    assert!(editor.request_format_range_with_providers(line_start, line_header_end, 2));
    let ranged = editor.lsp.take_format().expect("range format result").unwrap();
    assert_eq!(ranged[0].edits[0].1, "var");
    assert_eq!(ranged[0].edits[0].0.start, line_start);
    assert_eq!(ranged[0].edits[0].0.end, line_header_end);

    let line_tail = lsp::Position {
        line: 1,
        character: 6,
    };
    assert!(!editor.request_format_on_type_with_providers(line_tail, "x", 2));
    assert!(editor.lsp.take_format().is_none());
    assert!(editor.request_format_on_type_with_providers(line_tail, ";", 2));
    let on_type = editor.lsp.take_format().expect("on-type format result").unwrap();
    assert_eq!(on_type[0].edits.len(), 1);
    assert_eq!(on_type[0].edits[0].1, ";");
    assert_eq!(on_type[0].edits[0].0.start, line_tail);
    assert_eq!(on_type[0].edits[0].0.end, line_tail);

    assert!(editor.request_code_actions_with_providers(query_position, None));
    let actions = editor.lsp.take_quick_fix().expect("quick fix result").unwrap();
    assert_eq!(actions.len(), 3);
    assert_eq!(
        actions
            .iter()
            .map(|action| action.title.as_str())
            .collect::<Vec<_>>(),
        ["Apply fix", "Run command action", "Organize"]
    );
    assert_eq!(actions[0].kind, "quickfix");
    assert_eq!(actions[0].edits.clone().unwrap()[0].edits[0].1, "let");
    assert!(actions[1].edits.clone().unwrap().is_empty());
    assert_eq!(
        actions[1]
            .raw
            .get("command")
            .and_then(|command| command.get("command"))
            .and_then(serde_json::Value::as_str),
        Some("demo.codeActionCommand")
    );

    editor.resolve_or_preview_action(&actions[1]);
    assert_eq!(editor.status, "Running code action: Run command action");
    wait_for_status(&mut editor, &ctx, "codeaction-ran");

    editor.resolve_or_preview_action(&actions[0]);
    assert_eq!(editor.status, "Review Apply fix changes before applying");
    assert!(editor.lsp_tools.edit_preview.is_some());

    assert!(editor.request_organize_imports_with_providers());
    let organize = editor
        .lsp
        .take_organize_imports()
        .expect("organize result")
        .unwrap();
    assert_eq!(organize.len(), 1);
    assert_eq!(organize[0].title, "Organize");
    assert_eq!(organize[0].kind, "source.organizeImports");
    assert_eq!(organize[0].edits.clone().unwrap()[0].edits[0].1, "var");

    assert!(editor.request_document_symbols_with_providers());
    let document_symbols = editor
        .lsp
        .take_document_symbols()
        .expect("document symbol result")
        .unwrap();
    let symbol = document_symbols
        .iter()
        .find(|symbol| symbol.name == "answer")
        .expect("answer symbol");
    assert_eq!(symbol.kind, "Variable");
    assert_eq!(symbol.detail, "const");
    assert_eq!(symbol.location.position, line_start);
    assert_eq!(symbol.depth, 0);

    assert!(editor.request_workspace_symbols_with_providers("ans".to_owned()));
    let workspace_symbols = editor
        .lsp
        .take_workspace_symbols()
        .expect("workspace symbol result")
        .unwrap();
    let workspace_symbol = workspace_symbols
        .iter()
        .find(|symbol| symbol.name == "answer")
        .expect("answer workspace symbol");
    assert_eq!(workspace_symbol.kind, "Variable");
    assert_eq!(
        workspace_symbol.location.position,
        lsp::Position {
            line: 0,
            character: 6,
        }
    );

    assert!(editor.request_inlay_hints_with_providers());
    let hints = editor.lsp.inlay_hints().to_vec();
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].line, 0);
    assert_eq!(hints[0].character, 5);
    assert_eq!(hints[0].label, ": number");
    assert_eq!(hints[0].kind, 1);
    assert!(hints[0].padding_left);
    assert!(!hints[0].padding_right);

    editor.sync_document_features();
    let tokens = editor.lsp.semantic_tokens().to_vec();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].line, 0);
    assert_eq!(tokens[0].start, 0);
    assert_eq!(tokens[0].length, 5);
    assert_eq!(tokens[0].token_type, "keyword");
    assert!(tokens[0].modifiers.is_empty());

    let lenses = editor.lsp.code_lenses().to_vec();
    assert_eq!(lenses.len(), 1);
    assert_eq!(lenses[0].title, "Lens");
    assert_eq!(
        lenses[0].command.as_ref().map(|(name, _)| name.as_str()),
        Some("demo.lensCommand")
    );

    let folds = editor.lsp.folding_ranges().to_vec();
    assert_eq!(folds.len(), 1);
    assert_eq!(folds[0].start_line, 0);
    assert_eq!(folds[0].end_line, 1);
    assert_eq!(folds[0].kind, "region");

    let links = editor.lsp.document_links().to_vec();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].tooltip.as_deref(), Some("Open declaration"));
    assert_eq!(
        links[0].start,
        lsp::Position {
            line: 0,
            character: 6,
        }
    );
    assert_eq!(
        links[0].end,
        lsp::Position {
            line: 0,
            character: 12,
        }
    );
    assert!(
        links[0]
            .target
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase()
            .contains("demo.js")
    );

    editor.sync_lsp_folding_state();
    assert!(
        editor
            .active_folds()
            .contains(&FunctionFold { start: 0, end: 1 })
    );

    let keyword = editor.palette.keyword;
    let colors = editor.semantic_colors_for_row(0).expect("semantic colors");
    assert_eq!(colors[0], Some(keyword));
    assert!(colors[6].is_none());

    assert_eq!(editor.code_lens_items_on_row(0).len(), 1);
    assert!(editor.execute_code_lens(&lenses[0]));
    wait_for_status(&mut editor, &ctx, "lens-ran");
    assert_eq!(editor.code_lens_items_on_row(0).len(), 1);

    let link = editor.document_link_at(pos(0, 8)).expect("document link at cursor");
    assert_eq!(link.tooltip.as_deref(), Some("Open declaration"));
    assert!(editor.document_link_at(pos(0, 0)).is_none());

    editor.row = 0;
    editor.col = 6;
    editor.selection_anchor = None;
    assert!(editor.request_selection_ranges_with_providers(
        lsp::Position {
            line: 0,
            character: 6,
        },
        true,
    ));
    assert_eq!(editor.lsp.selection_ranges().len(), 1);
    editor.poll_lsp_tools();
    assert_eq!(editor.selection_range(), Some((pos(0, 5), pos(0, 12))));

    editor.dispatch_extension_command("acme.js-providers", "demo.decorate");
    wait_for_status(&mut editor, &ctx, "decorated");
    let decorations = editor.active_js_decorations();
    assert_eq!(decorations.len(), 1);
    let (definition, range, hover) = &decorations[0];
    assert_eq!(definition.background, "#123456");
    assert_eq!(definition.after, " <--");
    assert_eq!(range.start_line, 0);
    assert_eq!(range.start_character, 0);
    assert_eq!(range.end_line, 0);
    assert_eq!(range.end_character, 5);
    assert!(hover.is_empty());

    editor.dispatch_extension_command("acme.js-providers", "demo.interactive");
    let mut message_id = None;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        let Some(active_id) = editor.extensions_bridge.active_id.clone() else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        let Some(pending) = editor.extensions.js_pending_request(&active_id) else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        if pending.result.is_some() {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        if let crate::extensions::js_bridge::JsPendingKind::Message {
            severity,
            message,
            items,
            ..
        } = &pending.kind
        {
            assert_eq!(severity, "info");
            assert_eq!(message, "Choose?");
            assert_eq!(items, &vec!["Yes".to_owned(), "No".to_owned()]);
            message_id = Some(active_id);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let message_id = message_id.expect("message request should become active");
    assert!(editor.extensions.resolve_js_pending(&message_id, serde_json::json!(0)));
    wait_for_status(&mut editor, &ctx, "chosen:Yes");

    editor.dispatch_extension_command("acme.js-providers", "demo.prompt");
    let mut saw_input = false;
    let mut saw_pick = false;
    let mut prompt_completed = false;
    for _ in 0..2400 {
        editor.poll_extensions(&ctx);
        if editor.status == "prompt:nova:Beta" {
            prompt_completed = true;
            break;
        }
        if let Some(active_id) = editor.extensions_bridge.active_id.clone()
            && let Some(pending) = editor.extensions.js_pending_request(&active_id)
            && pending.result.is_none()
        {
            match &pending.kind {
                crate::extensions::js_bridge::JsPendingKind::InputBox { prompt, .. } => {
                    assert_eq!(prompt, "Name?");
                    assert!(editor.extensions.resolve_js_pending(&active_id, serde_json::json!("nova")));
                    saw_input = true;
                }
                crate::extensions::js_bridge::JsPendingKind::QuickPick {
                    placeholder, items, ..
                } => {
                    assert_eq!(placeholder, "Pick");
                    let labels = items
                        .iter()
                        .map(|item| item.label.as_str())
                        .collect::<Vec<_>>();
                    assert_eq!(labels, ["Alpha", "Beta"]);
                    assert!(editor.extensions.resolve_js_pending(&active_id, serde_json::json!(1)));
                    saw_pick = true;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        prompt_completed,
        "timed out waiting for prompt completion; status `{}`, last error {:?}",
        editor.status, editor.extensions.last_error
    );
    assert!(saw_input && saw_pick);

    editor.dispatch_extension_command("acme.js-providers", "demo.applyEdit");
    wait_for_status(&mut editor, &ctx, "edit-applied:yes");
    assert_eq!(editor.lines[0], "let answer = 1;");
    assert_eq!(editor.lines[1], "answer");
    assert!(editor.modified);

    editor.extensions.shutdown_all_js_hosts();
    drop(editor);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn bundled_markdown_preview_extension_renders_and_updates_webview_panel() {
    if crate::extensions::js_host::find_node_executable().is_err() {
        eprintln!("skipping Markdown preview extension test: Node.js is not available");
        return;
    }
    let directory = temp_dir("markdown-preview-ext");
    let workspace = directory.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let note_path = workspace.join("note.md");
    fs::write(
        &note_path,
        "# Hello\n\nSome **bold** text and `code`.\n\n## Details\n\n- [ ] First task\n- [x] Done task\n\n| Name | Value |\n| --- | ---: |\n| alpha | 1 |\n",
    )
    .unwrap();
    let package = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/extensions/markdown-preview");

    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        default_test_config(),
        Some(directory.clone()),
    );
    editor.open_workspace_path(workspace.clone());
    editor.approve_workspace_trust();
    editor.open_path(note_path.clone());
    editor.extensions.install(&package, true, false).unwrap();
    editor.on_extensions_changed();

    let ctx = egui::Context::default();
    editor.poll_extensions(&ctx);
    editor.dispatch_extension_command("nova.markdown-preview", "nova.markdown.togglePreview");
    let mut panel = None;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        panel = editor
            .extensions
            .js_webview_panels()
            .into_iter()
            .find(|panel| !panel.html.is_empty());
        if panel.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let panel = panel.unwrap_or_else(|| {
        panic!(
            "timed out waiting for Markdown preview webview; status `{}`, last error {:?}",
            editor.status, editor.extensions.last_error
        )
    });
    assert_eq!(panel.title, "note Preview");
    assert_eq!(panel.view_type, "nova.markdown.preview");
    assert!(panel.html.contains("<h1>Hello</h1>"), "{}", panel.html);
    assert!(panel.html.contains("<strong>bold</strong>"), "{}", panel.html);
    assert!(panel.html.contains("<code>code</code>"), "{}", panel.html);
    assert!(panel.html.contains("<h2>Details</h2>"), "{}", panel.html);
    assert!(panel.html.contains("data-nova-tab=\"preview\""), "{}", panel.html);
    assert!(panel.html.contains("data-nova-tab-panel=\"outline\""), "{}", panel.html);
    assert!(panel.html.contains("data-nova-tab-panel=\"source\""), "{}", panel.html);
    assert!(panel.html.contains("data-nova-message='{\"type\":\"refresh\"}'"), "{}", panel.html);
    assert!(panel.html.contains("data-nova-input=\"task-0\""), "{}", panel.html);
    assert!(panel.html.contains("data-nova-input=\"task-1\""), "{}", panel.html);
    assert!(panel.html.contains("checked"), "{}", panel.html);
    assert!(panel.html.contains("data-nova-goto-tab=\"preview\""), "{}", panel.html);
    assert!(panel.html.contains("<th class=\"align-right\">Value</th>"), "{}", panel.html);
    assert!(!panel.html.contains("<script"));

    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.show_extension_webviews(ui.ctx());
    });
    output.textures_delta.clear();

    assert!(editor.extensions.send_js_webview_message(
        &panel.id,
        serde_json::json!({ "type": "filterOutline", "value": "Details" }),
    ));
    let mut filtered = false;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        if editor
            .extensions
            .js_webview_panels()
            .iter()
            .any(|panel| panel.html.contains("1 of 2 headings"))
        {
            filtered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(filtered, "webview message should filter the outline");

    editor.lines[0] = "# Updated".to_owned();
    let mut updated = false;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        if editor
            .extensions
            .js_webview_panels()
            .iter()
            .any(|panel| panel.html.contains("<h1>Updated</h1>"))
        {
            updated = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(updated, "webview did not refresh after editing Markdown buffer");

    editor.dispatch_extension_command("nova.markdown-preview", "nova.markdown.togglePreview");
    let mut closed = false;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        if editor.extensions.js_webview_panels().is_empty() {
            closed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(closed, "toggle preview should dispose the webview panel");

    editor.extensions.shutdown_all_js_hosts();
    drop(editor);
    fs::remove_dir_all(&directory).unwrap();
}

const JS_SURFACES_FIXTURE: &str = r#"
const nova = require('@nova/api');

let channel;

function activate(context) {
  context.subscriptions.push(
    nova.commands.register('demo.output', () => {
      if (!channel) {
        channel = nova.output.create('Demo Output');
      }
      channel.append('hello ');
      channel.appendLine('world');
      channel.show();
    }),
    nova.commands.register('demo.outputClear', () => {
      if (channel) channel.clear();
    }),
    nova.commands.register('demo.outputHide', () => {
      if (channel) channel.hide();
    }),
    nova.commands.register('demo.treeCommand', () => 'tree-command-ran'),
  );
  const provider = {
    children(element) {
      if (!element) return [{ id: 'root', label: 'Root' }];
      return [{ id: 'child', label: 'Child' }];
    },
    item(element) {
      return {
        label: element.label,
        description: `${element.id}-desc`,
        tooltip: `tip-${element.id}`,
        collapsibleState:
          element.id === 'root'
            ? nova.TreeItemCollapsibleState.Collapsed
            : nova.TreeItemCollapsibleState.None,
        command:
          element.id === 'root'
            ? { command: 'demo.treeCommand', title: 'Run' }
            : undefined,
      };
    },
  };
  context.subscriptions.push(nova.window.registerTreeProvider('demo.tree', provider));
  context.subscriptions.push(
    nova.window.registerWebviewViewProvider('demo.webview', {
      resolve(view) {
        view.description = 'Demo Webview';
        view.webview.html = '<h1>Panel</h1><p>Hello <b>Nova</b></p>';
      },
    }, { title: 'Demo Webview View' }),
  );
  context.subscriptions.push(
    nova.tasks.registerProvider('demo', {
      tasks() {
        return [
          {
            name: 'Demo JS Task',
            type: 'demo',
            execution: { command: 'echo', args: ['hi'] },
            group: 'build',
          },
        ];
      },
    }),
  );
  context.subscriptions.push(
    nova.debug.registerConfigurationProvider('demo', {
      resolve(_folder, config) {
        return { ...config, program: 'resolved-demo', args: ['one'], env: { X: '1' } };
      },
    }),
  );
}

module.exports = { activate, deactivate() {} };
"#;

#[test]
fn js_extension_output_channels_tree_views_and_ui_bridge() {
    if crate::extensions::js_host::find_node_executable().is_err() {
        eprintln!("skipping JS surfaces test: Node.js is not available");
        return;
    }
    let directory = temp_dir("js-surfaces");
    let workspace = directory.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let package = directory.join("package");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("extension.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "name": "js-surfaces",
            "publisher": "acme",
            "displayName": "JS Surfaces",
            "version": "1.0.0",
            "apiVersion": 2,
            "main": "./extension.js",
            "capabilities": ["ui"],
            "activationEvents": [
                "onCommand:demo.output",
                "onCommand:demo.outputClear",
                "onCommand:demo.outputHide",
                "onCommand:demo.treeCommand"
            ],
            "contributes": {
                "commands": [
                    { "command": "demo.output", "title": "Output" },
                    { "command": "demo.outputClear", "title": "Clear Output" },
                    { "command": "demo.outputHide", "title": "Hide Output" },
                    { "command": "demo.treeCommand", "title": "Tree Command" }
                ],
                "views": {
                    "explorer": [
                        { "id": "demo.webview", "name": "Demo Webview View" }
                    ]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(package.join("extension.js"), JS_SURFACES_FIXTURE).unwrap();

    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        default_test_config(),
        Some(directory.clone()),
    );
    editor.open_workspace_path(workspace.clone());
    editor.approve_workspace_trust();
    editor.extensions.install(&package, true, false).unwrap();
    editor.on_extensions_changed();

    let ctx = egui::Context::default();
    editor.poll_extensions(&ctx);
    editor.dispatch_extension_command("acme.js-surfaces", "demo.output");

    let mut channel = None;
    let mut tree = None;
    let mut webview_view = None;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        channel = editor
            .extensions
            .js_output_channels()
            .into_iter()
            .find(|channel| channel.name == "Demo Output");
        if tree.is_none() {
            tree = editor
                .extensions
                .js_tree_views()
                .into_iter()
                .find(|view| view.view_id == "demo.tree");
        }
        if webview_view.is_none() {
            webview_view = editor
                .extensions
                .js_webview_views()
                .into_iter()
                .find(|view| view.view_id == "demo.webview");
        }
        let debug_provider = editor
            .extensions
            .has_js_debug_provider("acme.js-surfaces", "demo");
        let output_ready = channel
            .as_ref()
            .is_some_and(|channel| channel.text == "hello world\n");
        if output_ready && tree.is_some() && webview_view.is_some() && debug_provider {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let channel = channel.unwrap_or_else(|| {
        panic!(
            "timed out waiting for output channel; status `{}`, last error {:?}",
            editor.status, editor.extensions.last_error
        )
    });
    let tree = tree.expect("timed out waiting for tree view registration");
    let mut webview_view =
        webview_view.expect("timed out waiting for webview view provider registration");
    assert_eq!(webview_view.title, "Demo Webview View");
    assert!(!webview_view.resolved);
    editor
        .extensions
        .resolve_js_webview_view(&webview_view.id)
        .unwrap();
    webview_view = editor
        .extensions
        .js_webview_views()
        .into_iter()
        .find(|view| view.view_id == "demo.webview")
        .expect("webview view should remain registered");
    assert!(webview_view.resolved);
    assert_eq!(webview_view.description, "Demo Webview");
    assert_eq!(
        webview_view.html,
        "<h1>Panel</h1><p>Hello <b>Nova</b></p>"
    );
    let tasks = editor.task_all_tasks();
    let js_task = tasks
        .iter()
        .find(|task| task.name == "Demo JS Task")
        .expect("dynamic JavaScript task provider should contribute tasks");
    assert_eq!(js_task.command, "echo");
    assert_eq!(js_task.args, vec!["hi"]);
    assert_eq!(js_task.group, "build");
    assert!(editor.extensions.has_js_debug_provider("acme.js-surfaces", "demo"));
    let resolved_config = editor
        .extensions
        .resolve_js_debug_configuration(&crate::debug::LaunchConfiguration {
            name: "Demo Launch".to_string(),
            adapter: "ext:acme.js-surfaces:demo".to_string(),
            extra: [(
                "type".to_string(),
                serde_json::Value::String("demo".to_string()),
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        })
        .unwrap()
        .expect("debug provider should resolve the configuration");
    assert_eq!(resolved_config.program.as_deref(), Some("resolved-demo"));
    assert_eq!(resolved_config.args, vec!["one"]);
    assert_eq!(resolved_config.env.get("X").map(String::as_str), Some("1"));
    assert_eq!(channel.name, "Demo Output");
    assert_eq!(channel.text, "hello world\n");
    assert!(channel.visible);

    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.show_extension_output_channels(ui.ctx());
    });
    output.textures_delta.clear();

    editor.dispatch_extension_command("acme.js-surfaces", "demo.outputClear");
    let mut cleared = false;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        if editor
            .extensions
            .js_output_channels()
            .iter()
            .any(|channel| channel.text.is_empty())
        {
            cleared = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(cleared, "output.clear should clear the channel text");

    editor.dispatch_extension_command("acme.js-surfaces", "demo.output");
    let mut refilled = false;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        if editor
            .extensions
            .js_output_channels()
            .iter()
            .any(|channel| channel.text == "hello world\n")
        {
            refilled = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(refilled, "output should append after clearing");
    editor.extensions.clear_js_output_channel(&channel.id);
    assert!(
        editor
            .extensions
            .js_output_channels()
            .iter()
            .all(|channel| channel.text.is_empty())
    );

    editor.dispatch_extension_command("acme.js-surfaces", "demo.outputHide");
    let mut hidden = false;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        if editor
            .extensions
            .js_output_channels()
            .iter()
            .all(|channel| !channel.visible)
        {
            hidden = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(hidden, "output.hide should hide the channel");
    editor.extensions.set_js_output_channel_visible(&channel.id, true);
    assert!(
        editor
            .extensions
            .js_output_channels()
            .iter()
            .all(|channel| channel.visible)
    );

    let roots = editor.extensions.js_tree_children(&tree.id, None).unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].label, "Root");
    assert_eq!(roots[0].description, "root-desc");
    assert_eq!(roots[0].tooltip, "tip-root");
    assert_eq!(roots[0].collapsible_state, 1);
    assert_eq!(roots[0].command.as_deref(), Some("demo.treeCommand"));

    let children = editor
        .extensions
        .js_tree_children(&tree.id, Some(roots[0].key.as_str()))
        .unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].label, "Child");
    assert_eq!(children[0].description, "child-desc");
    assert_eq!(children[0].tooltip, "tip-child");
    assert_eq!(children[0].collapsible_state, 0);
    assert!(children[0].command.is_none());

    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.show_extension_tree_views(ui.ctx());
    });
    output.textures_delta.clear();
    editor
        .extensions_bridge
        .tree_expanded
        .insert((tree.id.clone(), roots[0].key.clone()));
    editor.extensions_bridge.tree_cache.insert(
        (tree.id.clone(), roots[0].key.clone()),
        children.clone(),
    );
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.show_extension_tree_views(ui.ctx());
    });
    output.textures_delta.clear();

    editor.dispatch_extension_command(&tree.extension_id, "demo.treeCommand");
    let mut command_ran = false;
    for _ in 0..1200 {
        editor.poll_extensions(&ctx);
        if editor.status == "tree-command-ran" {
            command_ran = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        command_ran,
        "tree command did not run; status `{}`, last error {:?}",
        editor.status, editor.extensions.last_error
    );

    editor.extensions.shutdown_all_js_hosts();
    drop(editor);
    fs::remove_dir_all(&directory).unwrap();
}
