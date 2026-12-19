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
