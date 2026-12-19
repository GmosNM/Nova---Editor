use super::*;

#[test]
#[ignore = "measures split-pane editing performance"]
fn split_file_typing_benchmark() {
    let left = "fn left() { let value = 12345; }\n".repeat(20_000);
    let right = "fn right() { let value = 67890; }\n".repeat(20_000);
    let mut editor = EditorApp::new(None, left, String::new());
    editor.new_tab();
    editor.lines = right.split('\n').map(str::to_owned).collect();
    editor.tabs.switch(0);
    editor.toggle_split_editor();
    editor.quick_open_open = false;
    editor.split_picker_pending = false;
    if let Some(split) = &mut editor.split {
        split.active_left = true;
    }

    let ctx = egui::Context::default();
    for _ in 0..5 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0))),
                events: vec![Event::Text("w".into())],
                ..Default::default()
            },
            |ui| editor.show_split_editor(ui, &ctx),
        );
        output.textures_delta.clear();
    }
    let mut timings = Vec::new();
    for _ in 0..30 {
        let started = Instant::now();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0))),
                events: vec![Event::Text("x".into())],
                ..Default::default()
            },
            |ui| editor.show_split_editor(ui, &ctx),
        );
        output.textures_delta.clear();
        timings.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    timings.sort_by(f64::total_cmp);
    println!(
        "BENCH split_typing_median_ms={:.1} split_typing_max_ms={:.1}",
        timings[timings.len() / 2],
        timings[timings.len() - 1]
    );
}

#[test]
#[ignore = "generates a large project and measures performance"]
fn large_file_typing_and_project_search() {
    let root = env::temp_dir().join(format!(
        "nova-benchmark-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    for folder in 0..20 {
        let directory = root.join(format!("project-{folder}"));
        fs::create_dir(&directory).unwrap();
        for file in 0..100 {
            fs::write(
                directory.join(format!("file-{file}.rs")),
                "fn example() { let value = 12345; }\n".repeat(30),
            )
            .unwrap();
        }
    }
    let content = "fn example() { let value = 12345; }\n".repeat(50_000);
    fs::write(root.join("large.rs"), &content).unwrap();
    let mut workspace = Workspace::default();
    workspace.open(&root).unwrap();
    let listing_started = Instant::now();
    let listed = workspace.files_cancellable(None).unwrap();
    let listing_time = listing_started.elapsed();
    assert_eq!(listed.len(), 2001);
    let search_started = Instant::now();
    let results = workspace
        .find_in_files_cancellable("not-present-in-project", None)
        .unwrap();
    let search_time = search_started.elapsed();
    assert!(results.is_empty());

    let mut editor = EditorApp::new(Some(root.join("large.rs")), content, String::new());
    editor.mode = Mode::Insert;
    let ctx = egui::Context::default();
    let frame = |editor: &mut EditorApp, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                events,
                ..Default::default()
            },
            |ui| editor.show_editor(ui, &ctx),
        );
        output.textures_delta.clear();
    };
    frame(&mut editor, Vec::new());
    for _ in 0..5 {
        frame(&mut editor, vec![Event::Text("w".into())]);
    }
    let mut timings = Vec::new();
    for _ in 0..30 {
        let started = Instant::now();
        frame(&mut editor, vec![Event::Text("x".into())]);
        timings.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    timings.sort_by(f64::total_cmp);
    assert!(
        editor.lines[0].starts_with('w')
            || editor.lines[0].starts_with('x')
            || editor.lines[0].starts_with('f')
    );
    println!(
        "BENCH listing_ms={:.1} search_ms={:.1} scan_ms={:.1} typing_median_ms={:.1} typing_max_ms={:.1} files=2001 large_lines=50000 large_bytes={}",
        listing_time.as_secs_f64() * 1000.0,
        search_time.as_secs_f64() * 1000.0,
        (search_time.saturating_sub(listing_time)).as_secs_f64() * 1000.0,
        timings[timings.len() / 2],
        timings[timings.len() - 1],
        editor.to_text().len()
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[ignore = "profiles pyproj multi-tab and split scrolling"]
fn pyproj_multi_tab_and_split_scroll_profile() {
    let root = std::env::var_os("NOVA_PROFILE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::current_dir()
                .ok()
                .and_then(|dir| dir.parent().map(|parent| parent.join("pyproj")))
                .unwrap_or_else(|| PathBuf::from("pyproj"))
        });
    let names = ["logic.py", "ui.py", "main.py"];
    let paths: Vec<PathBuf> = names
        .iter()
        .map(|name| root.join(name))
        .filter(|path| path.is_file())
        .collect();
    if paths.len() < 3 {
        println!("SKIP pyproj files missing under {}", root.display());
        return;
    }
    let first = fs::read_to_string(&paths[0]).unwrap();
    let mut editor = EditorApp::new(
        Some(paths[0].clone()),
        first,
        format!("Opened {}", paths[0].display()),
    );
    for path in &paths[1..] {
        editor.store_active_syntax_state();
        editor.tabs.open_path(path.clone()).unwrap();
        editor.load_active_syntax_state();
    }
    for index in 0..paths.len() {
        editor.switch_active_tab(index);
        editor.syntax_dirty = true;
        editor.syntax_refresh_ready = None;
    }
    editor.switch_active_tab(0);
    editor.mode = Mode::Insert;
    editor.config.breadcrumbs = false;

    let ctx = egui::Context::default();
    let run = |editor: &mut EditorApp,
               split: bool,
               pointer: Pos2,
               wheel_lines: Option<f32>,
               ctx: &egui::Context| -> f64 {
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
        let started = Instant::now();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0))),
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
        started.elapsed().as_secs_f64() * 1000.0
    };
    for _ in 0..10 {
        run(&mut editor, false, Pos2::new(400.0, 350.0), None, &ctx);
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    for _ in 0..5 {
        run(&mut editor, false, Pos2::new(400.0, 350.0), None, &ctx);
    }

    let mut timings = Vec::new();
    for _ in 0..30 {
        timings.push(run(&mut editor, false, Pos2::new(400.0, 350.0), None, &ctx));
    }
    timings.sort_by(f64::total_cmp);
    println!(
        "PROFILE tabs={} active_lines={} syntax_dirty={} idle_median_ms={:.2} idle_max_ms={:.2}",
        paths.len(),
        editor.lines.len(),
        editor.syntax_dirty,
        timings[timings.len() / 2],
        timings[timings.len() - 1]
    );

    // Real mouse wheel event: one notch should move 3 lines and animate smoothly.
    editor.scroll_row = 10;
    editor.display_scroll_row = 10.0;
    let wheel_ms = run(
        &mut editor,
        false,
        Pos2::new(400.0, 350.0),
        Some(-1.0),
        &ctx,
    );
    assert_eq!(editor.scroll_row, 13);
    let mut trace = vec![editor.display_scroll_row];
    let mut scroll_timings = vec![wheel_ms];
    for _ in 0..16 {
        scroll_timings.push(run(
            &mut editor,
            false,
            Pos2::new(400.0, 350.0),
            None,
            &ctx,
        ));
        trace.push(editor.display_scroll_row);
    }
    scroll_timings.sort_by(f64::total_cmp);
    println!(
        "PROFILE single_wheel target={} display={:.2} median_ms={:.2} max_ms={:.2} trace={:?}",
        editor.scroll_row,
        editor.display_scroll_row,
        scroll_timings[scroll_timings.len() / 2],
        scroll_timings[scroll_timings.len() - 1],
        &trace[..trace.len().min(8)]
    );

    // Split view: active tab left, another tab inactive right.
    if editor.tabs.active_index() != 0 {
        editor.switch_active_tab(0);
    }
    editor.scroll_row = 10;
    editor.display_scroll_row = 10.0;
    let left_id = editor.tabs.active().recovery_name.clone();
    let right_id = editor.tabs.iter().nth(1).unwrap().1.recovery_name.clone();
    editor.split = Some(super::split::SplitState {
        left: left_id.clone(),
        right: right_id.clone(),
        active_left: true,
        vertical: false,
        minimized_left: false,
        minimized_right: false,
        maximized_left: false,
        maximized_right: false,
    });
    for _ in 0..5 {
        run(&mut editor, true, Pos2::new(250.0, 350.0), None, &ctx);
    }
    let split_idle = run(&mut editor, true, Pos2::new(250.0, 350.0), None, &ctx);
    let right_before = editor
        .tabs
        .iter()
        .find(|(_, doc)| doc.recovery_name == right_id)
        .unwrap()
        .1
        .scroll_row;
    let split_wheel = run(
        &mut editor,
        true,
        Pos2::new(900.0, 350.0),
        Some(-1.0),
        &ctx,
    );
    let right_after = editor
        .tabs
        .iter()
        .find(|(_, doc)| doc.recovery_name == right_id)
        .unwrap()
        .1
        .scroll_row;
    assert_eq!(right_after, right_before + 3);
    let mut split_trace = vec![editor
        .tabs
        .iter()
        .find(|(_, doc)| doc.recovery_name == right_id)
        .unwrap()
        .1
        .display_scroll_row];
    let mut split_timings = vec![split_wheel];
    for _ in 0..16 {
        split_timings.push(run(
            &mut editor,
            true,
            Pos2::new(900.0, 350.0),
            None,
            &ctx,
        ));
        split_trace.push(editor
            .tabs
            .iter()
            .find(|(_, doc)| doc.recovery_name == right_id)
            .unwrap()
            .1
            .display_scroll_row);
    }
    split_timings.sort_by(f64::total_cmp);
    println!(
        "PROFILE split idle_ms={:.2} wheel_ms={:.2} median_ms={:.2} max_ms={:.2} right_before={} right_after={} trace={:?}",
        split_idle,
        split_wheel,
        split_timings[split_timings.len() / 2],
        split_timings[split_timings.len() - 1],
        right_before,
        right_after,
        &split_trace[..split_trace.len().min(8)]
    );

    // Edit each real pyproj tab in memory and save one to a temp copy.
    editor.split = None;
    assert!(editor.switch_active_tab(0));
    let logic_lines = editor.lines.len();
    editor.row = logic_lines / 2;
    editor.col = editor.lines[editor.row].chars().count();
    editor.insert_text("\n# nova profile edit");
    assert!(editor.lines[logic_lines / 2 + 1].contains("nova profile edit"));

    assert!(editor.switch_active_tab(1));
    let ui_lines = editor.lines.len();
    editor.row = ui_lines - 1;
    editor.col = editor.lines[editor.row].chars().count();
    editor.insert_text("\n# ui profile edit");
    assert!(editor.lines[ui_lines].contains("ui profile edit"));

    assert!(editor.switch_active_tab(2));
    editor.row = editor.lines.len() - 1;
    editor.col = editor.lines[editor.row].chars().count();
    editor.insert_text("  # main profile edit");
    assert!(editor.lines[editor.row].contains("main profile edit"));

    assert!(editor.switch_active_tab(0));
    assert!(editor.lines[logic_lines / 2 + 1].contains("nova profile edit"));
    let temp_dir = env::temp_dir().join(format!(
        "nova-pyproj-profile-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&temp_dir).unwrap();
    let expected = [
        ("logic.py", "nova profile edit"),
        ("ui.py", "ui profile edit"),
        ("main.py", "main profile edit"),
    ];
    let mut saved_bytes = 0;
    let mut overall_undo = 0;
    for (index, (name, marker)) in expected.iter().enumerate() {
        assert!(editor.switch_active_tab(index));
        assert!(editor.to_text().contains(marker));
        let save_path = temp_dir.join(name);
        assert!(editor.save_to_path_with_format(save_path.clone(), false));
        let saved = fs::read_to_string(&save_path).unwrap();
        assert!(saved.contains(marker));
        if *name == "logic.py" {
            assert!(saved.contains("nova profile edit"));
        } else {
            assert!(!saved.contains("nova profile edit"));
        }
        assert_eq!(saved, editor.to_text());
        saved_bytes += saved.len();
        overall_undo += editor.undo.len();
    }
    assert!(editor.switch_active_tab(0));
    assert!(editor.lines[logic_lines / 2 + 1].contains("nova profile edit"));
    fs::remove_dir_all(&temp_dir).unwrap();
    println!(
        "PROFILE editing lines logic={} ui={} main={} undo_entries={} saved_bytes={}",
        editor.lines.len(),
        ui_lines,
        paths.len(),
        overall_undo,
        saved_bytes
    );
}

#[test]
#[ignore = "measures 10k-line typing frame budget"]
fn ten_thousand_line_typing_budget() {
    let line = "fn example() { let value = 12345; }\n";
    let content = line.repeat(10_000);
    let line_count = content.lines().count();
    let byte_count = content.len();
    let mut editor = EditorApp::new(Some(PathBuf::from("bench.rs")), content, String::new());
    editor.mode = Mode::Insert;
    let ctx = egui::Context::default();
    let frame = |editor: &mut EditorApp, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0))),
                events,
                ..Default::default()
            },
            |ui| editor.show_editor(ui, &ctx),
        );
        output.textures_delta.clear();
    };
    frame(&mut editor, Vec::new());
    for _ in 0..5 {
        frame(&mut editor, vec![Event::Text("w".into())]);
    }
    let mut timings = Vec::new();
    for _ in 0..30 {
        let started = Instant::now();
        frame(&mut editor, vec![Event::Text("x".into())]);
        timings.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    timings.sort_by(f64::total_cmp);
    let median = timings[timings.len() / 2];
    let max = timings[timings.len() - 1];
    println!(
        "BENCH typing_10k_lines lines={} bytes={} median_ms={:.2} max_ms={:.2} median_fps={:.1} large_mode={}",
        line_count,
        byte_count,
        median,
        max,
        1000.0 / median.max(0.001),
        editor.large_document_mode
    );
    assert!(editor.lines[0].starts_with('w') || editor.lines[0].starts_with('x'));
}

#[test]
#[ignore = "measures ~100 MB large-file mode typing responsiveness"]
fn hundred_mb_large_file_typing_budget() {
    let line = "fn example() { let value = 12345; }\n";
    let target_bytes = 100 * 1024 * 1024;
    let repeats = target_bytes / line.len();
    let content = line.repeat(repeats);
    let byte_count = content.len();
    let line_count = content.lines().count();
    let mut editor = EditorApp::new(Some(PathBuf::from("large.rs")), content, String::new());
    editor.mode = Mode::Insert;
    let ctx = egui::Context::default();
    let frame = |editor: &mut EditorApp, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0))),
                events,
                ..Default::default()
            },
            |ui| editor.show_editor(ui, &ctx),
        );
        output.textures_delta.clear();
    };
    frame(&mut editor, Vec::new());
    assert!(editor.large_document_mode);
    let first_started = Instant::now();
    frame(&mut editor, vec![Event::Text("w".into())]);
    let first_edit_ms = first_started.elapsed().as_secs_f64() * 1000.0;
    for _ in 0..5 {
        frame(&mut editor, vec![Event::Text("w".into())]);
    }
    let mut timings = Vec::new();
    for _ in 0..30 {
        let started = Instant::now();
        frame(&mut editor, vec![Event::Text("x".into())]);
        timings.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    timings.sort_by(f64::total_cmp);
    let median = timings[timings.len() / 2];
    let max = timings[timings.len() - 1];
    println!(
        "BENCH typing_100mb lines={} bytes={} huge={} first_edit_ms={:.2} median_ms={:.2} max_ms={:.2} median_fps={:.1}",
        line_count,
        byte_count,
        editor.large_document_mode,
        first_edit_ms,
        median,
        max,
        1000.0 / median.max(0.001)
    );
    assert!(editor.large_document_mode);
    assert!(editor.lines[0].starts_with('w') || editor.lines[0].starts_with('x'));
}
