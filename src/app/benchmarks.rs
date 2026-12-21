use super::*;

const TYPING_MEDIAN_BUDGET_MS: f64 = 8.0;
const PROJECT_LISTING_BUDGET_MS: f64 = 250.0;
const PROJECT_SEARCH_BUDGET_MS: f64 = 500.0;
const IDLE_CPU_BUDGET_PERCENT: f64 = 3.0;
const IDLE_FRAME_WORK_BUDGET_PERCENT: f64 = 5.0;
const MEMORY_GROWTH_BUDGET_KB: usize = 128 * 1024;
const LEAK_GROWTH_BUDGET_KB: usize = 16 * 1024;
const HANDLE_GROWTH_BUDGET: u32 = 16;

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
    let median = timings[timings.len() / 2];
    assert!(
        median <= TYPING_MEDIAN_BUDGET_MS,
        "split-file typing median {median:.2} ms exceeds {TYPING_MEDIAN_BUDGET_MS} ms"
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
    assert!(
        listing_time.as_secs_f64() * 1000.0 <= PROJECT_LISTING_BUDGET_MS,
        "project listing {:.2} ms exceeds {PROJECT_LISTING_BUDGET_MS} ms",
        listing_time.as_secs_f64() * 1000.0
    );
    assert!(
        search_time.as_secs_f64() * 1000.0 <= PROJECT_SEARCH_BUDGET_MS,
        "project search {:.2} ms exceeds {PROJECT_SEARCH_BUDGET_MS} ms",
        search_time.as_secs_f64() * 1000.0
    );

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
    let median = timings[timings.len() / 2];
    assert!(
        median <= TYPING_MEDIAN_BUDGET_MS,
        "large-file typing median {median:.2} ms exceeds {TYPING_MEDIAN_BUDGET_MS} ms"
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
    assert!(
        median <= TYPING_MEDIAN_BUDGET_MS,
        "ten-thousand-line typing median {median:.2} ms exceeds {TYPING_MEDIAN_BUDGET_MS} ms"
    );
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
    assert!(
        median <= TYPING_MEDIAN_BUDGET_MS,
        "100 MiB typing median {median:.2} ms exceeds {TYPING_MEDIAN_BUDGET_MS} ms"
    );
}

fn process_cpu_seconds() -> f64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut creation: FILETIME = unsafe { std::mem::zeroed() };
    let mut exit: FILETIME = unsafe { std::mem::zeroed() };
    let mut kernel: FILETIME = unsafe { std::mem::zeroed() };
    let mut user: FILETIME = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return 0.0;
    }
    let ticks = |time: FILETIME| {
        (((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64) as f64 / 10_000_000.0
    };
    ticks(kernel) + ticks(user)
}

fn process_memory_kb() -> (usize, usize, usize) {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    if ok == 0 {
        return (0, 0, 0);
    }
    (
        counters.WorkingSetSize / 1024,
        counters.PeakWorkingSetSize / 1024,
        counters.PagefileUsage / 1024,
    )
}

fn process_handle_count() -> u32 {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let mut handles = 0u32;
    let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
    if ok == 0 { 0 } else { handles }
}

#[test]
#[ignore = "prints process and font-atlas memory breakdown"]
fn ui_memory_profile_benchmark() {
    let root = env::temp_dir().join(format!(
        "nova-memory-profile-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let app_data = root.join("app-data");
    let workspace_root = root.join("workspace");
    fs::create_dir_all(&app_data).unwrap();
    fs::create_dir_all(&workspace_root).unwrap();
    let path = workspace_root.join("sample.py");
    fs::write(
        &path,
        "def greet(name: str) -> str:\n    return f'hello {name}'\n".repeat(80),
    )
    .unwrap();
    let config = EditorConfig::default();
    let base = process_memory_kb();
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        config,
        Some(app_data.clone()),
    );
    let after_app = process_memory_kb();
    let ctx = egui::Context::default();
    configure_windows_fonts(&ctx, &editor.config.font_fallbacks, false).unwrap();
    editor.config.onboarding_complete = true;
    editor.welcome_open = false;
    editor.config.backup_history = false;
    editor.mode = Mode::Insert;
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
    let mut clock = 0.0;
    let mut run_frames = |editor: &mut EditorApp, frames: usize| {
        for _ in 0..frames {
            clock += 0.1;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(clock),
                    ..Default::default()
                },
                |ui| {
                    let ctx = ui.ctx().clone();
                    editor.show_ui(ui, &ctx);
                },
            );
            output.textures_delta.clear();
        }
    };
    run_frames(&mut editor, 5);
    let (resolution, fill, galleys) = ctx.fonts(|fonts| {
        (
            fonts.font_image_resolution(),
            fonts.font_atlas_fill_ratio(),
            fonts.num_galleys_in_cache(),
        )
    });
    let after_ui = process_memory_kb();
    editor.workspace.open(&workspace_root).unwrap();
    editor.open_path(path.clone());
    run_frames(&mut editor, 10);
    let (resolution2, fill2, galleys2) = ctx.fonts(|fonts| {
        (
            fonts.font_image_resolution(),
            fonts.font_atlas_fill_ratio(),
            fonts.num_galleys_in_cache(),
        )
    });
    let after_workspace = process_memory_kb();
    println!(
        "BENCH memory_profile base_rss={} app_rss={} ui_rss={} workspace_rss={} | base_priv={} app_priv={} ui_priv={} workspace_priv={} | atlas={:?} fill={:.3} galleys={} | atlas_ws={:?} fill={:.3} galleys={}",
        base.0,
        after_app.0,
        after_ui.0,
        after_workspace.0,
        base.2,
        after_app.2,
        after_ui.2,
        after_workspace.2,
        resolution,
        fill,
        galleys,
        resolution2,
        fill2,
        galleys2,
    );
    let rss_growth = after_workspace.0.saturating_sub(base.0);
    let private_growth = after_workspace.2.saturating_sub(base.2);
    assert!(
        rss_growth <= MEMORY_GROWTH_BUDGET_KB,
        "UI workspace RSS growth {rss_growth} KB exceeds {MEMORY_GROWTH_BUDGET_KB} KB"
    );
    assert!(
        private_growth <= MEMORY_GROWTH_BUDGET_KB,
        "UI workspace private growth {private_growth} KB exceeds {MEMORY_GROWTH_BUDGET_KB} KB"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
#[ignore = "measures idle full-UI CPU usage and tab lifecycle memory stability"]
fn idle_cpu_and_memory_leak_benchmark() {
    let root = env::temp_dir().join(format!(
        "nova-idle-benchmark-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let app_data = root.join("app-data");
    let workspace_root = root.join("workspace");
    fs::create_dir_all(&app_data).unwrap();
    fs::create_dir_all(&workspace_root).unwrap();
    let path = workspace_root.join("sample.txt");
    let content = "fn example() { let value = 12345; }\n".repeat(1000);
    fs::write(&path, &content).unwrap();

    let mut config = EditorConfig::default();
    config.onboarding_complete = true;
    config.format_on_save = false;
    config.backup_history = false;
    config.updates.auto_check = false;
    let mut editor = EditorApp::new_with_config(
        None,
        String::new(),
        String::new(),
        config,
        Some(app_data.clone()),
    );
    editor.workspace.open(&workspace_root).unwrap();
    editor.open_path(path.clone());
    editor.mode = Mode::Insert;

    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
    let ctx = egui::Context::default();
    let run_frame = |editor: &mut EditorApp,
                     time: f64,
                     events: Vec<Event>|
     -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                let ctx = ui.ctx().clone();
                editor.show_ui(ui, &ctx);
            },
        );
        output.textures_delta.clear();
        output
    };

    let mut clock = 0.0;
    for _ in 0..5 {
        clock += 0.1;
        let output = run_frame(&mut editor, clock, Vec::new());
        drop(output);
    }

    let handles_before = process_handle_count();
    let memory_before = process_memory_kb();
    let cpu_before = process_cpu_seconds();
    let wall_started = Instant::now();
    let mut frames = 0usize;
    let mut frame_ms = Vec::new();
    let mut delays_ms = Vec::new();
    let idle_window = Duration::from_secs(3);
    while wall_started.elapsed() < idle_window && frames < 2_000 {
        let elapsed = wall_started.elapsed();
        let started = Instant::now();
        let output = run_frame(&mut editor, clock + elapsed.as_secs_f64(), Vec::new());
        frame_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        frames += 1;
        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .unwrap_or(Duration::MAX);
        delays_ms.push(if delay == Duration::MAX {
            999_999.0
        } else {
            delay.as_secs_f64() * 1000.0
        });
        let remaining = idle_window.saturating_sub(wall_started.elapsed());
        let sleep_for = if delay == Duration::MAX {
            remaining
        } else {
            delay.min(remaining)
        };
        if !sleep_for.is_zero() {
            std::thread::sleep(sleep_for);
        }
    }
    let idle_wall = wall_started.elapsed();
    clock += idle_wall.as_secs_f64();
    let idle_cpu = process_cpu_seconds() - cpu_before;
    let cpu_percent = if idle_wall.as_secs_f64() > 0.0 {
        idle_cpu / idle_wall.as_secs_f64() * 100.0
    } else {
        0.0
    };
    let frame_work_total_ms: f64 = frame_ms.iter().sum();
    let frame_work_percent = if idle_wall.as_secs_f64() > 0.0 {
        frame_work_total_ms / (idle_wall.as_secs_f64() * 1000.0) * 100.0
    } else {
        0.0
    };
    frame_ms.sort_by(f64::total_cmp);
    delays_ms.sort_by(f64::total_cmp);
    let memory_after_idle = process_memory_kb();
    let handles_after_idle = process_handle_count();
    println!(
        "BENCH idle_ui window_s={:.2} frames={} cpu_ms={:.2} cpu_percent={:.2} frame_work_total_ms={:.2} frame_work_percent={:.2} frame_median_ms={:.2} frame_max_ms={:.2} repaint_delay_min_ms={:.1} repaint_delay_median_ms={:.1} repaint_delay_max_ms={:.1} rss_kb={} private_kb={} handles={}",
        idle_wall.as_secs_f64(),
        frames,
        idle_cpu * 1000.0,
        cpu_percent,
        frame_work_total_ms,
        frame_work_percent,
        frame_ms[frame_ms.len() / 2],
        frame_ms[frame_ms.len() - 1],
        delays_ms[0],
        delays_ms[delays_ms.len() / 2],
        delays_ms[delays_ms.len() - 1],
        memory_after_idle.0,
        memory_after_idle.2,
        handles_after_idle,
    );
    assert!(
        cpu_percent <= IDLE_CPU_BUDGET_PERCENT,
        "idle CPU {cpu_percent:.2}% exceeds {IDLE_CPU_BUDGET_PERCENT}%"
    );
    assert!(
        frame_work_percent <= IDLE_FRAME_WORK_BUDGET_PERCENT,
        "idle frame work {frame_work_percent:.2}% exceeds {IDLE_FRAME_WORK_BUDGET_PERCENT}%"
    );
    assert!(
        handles_after_idle <= handles_before.saturating_add(HANDLE_GROWTH_BUDGET),
        "idle handle count grew from {handles_before} to {handles_after_idle}"
    );

    let baseline = process_memory_kb();
    let baseline_handles = process_handle_count();
    let mut run_open_close_cycles = |editor: &mut EditorApp, cycles: usize| {
        for index in 0..cycles {
            editor.open_path(path.clone());
            clock += 0.016;
            let output = run_frame(editor, clock, Vec::new());
            drop(output);
            editor.close_active_tab();
            if index % 25 == 0 {
                clock += 0.016;
                let output = run_frame(editor, clock, Vec::new());
                drop(output);
            }
        }
        for _ in 0..5 {
            clock += 0.016;
            let output = run_frame(editor, clock, Vec::new());
            drop(output);
        }
    };
    let mut batch_memory = Vec::new();
    let mut batch_handles = Vec::new();
    for _ in 0..4 {
        run_open_close_cycles(&mut editor, 100);
        batch_memory.push(process_memory_kb());
        batch_handles.push(process_handle_count());
    }
    println!(
        "BENCH leak_check cycles_per_batch=100 rss_kb_baseline={} rss_kb_after=[{}] private_kb_baseline={} private_kb_after=[{}] handles_baseline={} handles_after=[{}] idle_handles_before={} idle_handles_after={}",
        baseline.0,
        batch_memory
            .iter()
            .map(|memory| memory.0.to_string())
            .collect::<Vec<_>>()
            .join(","),
        baseline.2,
        batch_memory
            .iter()
            .map(|memory| memory.2.to_string())
            .collect::<Vec<_>>()
            .join(","),
        baseline_handles,
        batch_handles
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(","),
        handles_before,
        handles_after_idle,
    );
    let last_private_kb = batch_memory.last().map_or(baseline.2, |memory| memory.2);
    let last_handles = batch_handles.last().copied().unwrap_or(baseline_handles);
    assert!(
        last_private_kb <= baseline.2.saturating_add(LEAK_GROWTH_BUDGET_KB),
        "tab lifecycle private memory grew from {} KB to {last_private_kb} KB",
        baseline.2
    );
    assert!(
        last_handles <= baseline_handles.saturating_add(HANDLE_GROWTH_BUDGET),
        "tab lifecycle handle count grew from {baseline_handles} to {last_handles}"
    );
    assert_eq!(editor.tabs.len(), 1);
    fs::remove_dir_all(&root).unwrap();
    let _ = (memory_before, handles_before);
}

#[test]
#[ignore = "measures Git status, diff, stage, commit, and history latency against published targets"]
fn git_operations_latency_benchmark() {
    const GIT_CYCLE_MEDIAN_TARGET_MS: f64 = 1500.0;
    const GIT_STATUS_MEDIAN_TARGET_MS: f64 = 400.0;
    const GIT_DIFF_MEDIAN_TARGET_MS: f64 = 400.0;
    const GIT_STAGE_MEDIAN_TARGET_MS: f64 = 250.0;
    const GIT_COMMIT_MEDIAN_TARGET_MS: f64 = 300.0;
    const GIT_HISTORY_MEDIAN_TARGET_MS: f64 = 400.0;
    const CYCLES: usize = 12;
    const WARMUP_CYCLES: usize = 2;

    let base = env::temp_dir().join(format!(
        "nova-git-benchmark-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let repo = base.join("repo");
    let template = base.join("template");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&template).unwrap();
    let template_arg = format!("--template={}", template.display());
    let git = |args: &[&str]| {
        crate::git::run_git(&repo, args).expect("git setup command succeeds");
    };
    git(&["init", "-q", "-b", "main", &template_arg]);
    git(&["config", "user.name", "Nova benchmark"]);
    git(&["config", "user.email", "nova-benchmark@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.autocrlf", "false"]);
    let path = repo.join("file.txt");
    fs::write(
        &path,
        (0..200)
            .map(|line| format!("line {line}: baseline content\n"))
            .collect::<String>(),
    )
    .unwrap();
    git(&["add", "-A"]);
    let commit = |message: &str| {
        let output = crate::git::run_git_raw(
            &repo,
            &[
                "-c",
                "user.name=Nova benchmark",
                "-c",
                "user.email=nova-benchmark@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                message,
            ],
        )
        .expect("git commit runs");
        assert!(
            output.status.success(),
            "git commit failed: {}",
            crate::git::failure_detail(&output)
        );
    };
    commit("initial benchmark commit");

    let mut status_ms = Vec::with_capacity(CYCLES);
    let mut diff_ms = Vec::with_capacity(CYCLES);
    let mut stage_ms = Vec::with_capacity(CYCLES);
    let mut commit_ms = Vec::with_capacity(CYCLES);
    let mut history_ms = Vec::with_capacity(CYCLES);
    let mut cycle_ms = Vec::with_capacity(CYCLES);
    for iteration in 0..(WARMUP_CYCLES + CYCLES) {
        let cycle_started = Instant::now();
        fs::write(
            &path,
            (0..200)
                .map(|line| {
                    if line == 42 || line == 120 {
                        format!("line {line}: changed at cycle {iteration}\n")
                    } else {
                        format!("line {line}: baseline content\n")
                    }
                })
                .collect::<String>(),
        )
        .unwrap();

        let started = Instant::now();
        let status = crate::git::repo_status(&repo).expect("status succeeds");
        let status_elapsed = started.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(status.entries.len(), 1);

        let started = Instant::now();
        let diff = crate::git::file_diff(&repo, "file.txt", false).expect("diff succeeds");
        let diff_elapsed = started.elapsed().as_secs_f64() * 1000.0;
        assert!(!diff.hunks.is_empty());

        let started = Instant::now();
        crate::git::stage_path(&repo, "file.txt").expect("stage succeeds");
        let stage_elapsed = started.elapsed().as_secs_f64() * 1000.0;

        let started = Instant::now();
        let staged = crate::git::file_diff(&repo, "file.txt", true).expect("staged diff succeeds");
        let staged_elapsed = started.elapsed().as_secs_f64() * 1000.0;
        assert!(!staged.hunks.is_empty());
        let diff_elapsed = diff_elapsed.max(staged_elapsed);

        let started = Instant::now();
        commit(&format!("benchmark cycle {iteration}"));
        let commit_elapsed = started.elapsed().as_secs_f64() * 1000.0;

        let started = Instant::now();
        let history = crate::git::commit_graph(&repo, 100).expect("history succeeds");
        let history_elapsed = started.elapsed().as_secs_f64() * 1000.0;
        assert!(history.len() >= 2);

        let started = Instant::now();
        let clean = crate::git::repo_status(&repo).expect("clean status succeeds");
        let clean_elapsed = started.elapsed().as_secs_f64() * 1000.0;
        assert!(clean.entries.is_empty());
        let status_elapsed = status_elapsed.max(clean_elapsed);
        let cycle_elapsed = cycle_started.elapsed().as_secs_f64() * 1000.0;

        if iteration >= WARMUP_CYCLES {
            status_ms.push(status_elapsed);
            diff_ms.push(diff_elapsed);
            stage_ms.push(stage_elapsed);
            commit_ms.push(commit_elapsed);
            history_ms.push(history_elapsed);
            cycle_ms.push(cycle_elapsed);
        }
    }

    fn summarize(samples: &mut Vec<f64>) -> (f64, f64) {
        samples.sort_by(f64::total_cmp);
        (samples[samples.len() / 2], samples[samples.len() - 1])
    }
    let (status_median, status_max) = summarize(&mut status_ms);
    let (diff_median, diff_max) = summarize(&mut diff_ms);
    let (stage_median, stage_max) = summarize(&mut stage_ms);
    let (commit_median, commit_max) = summarize(&mut commit_ms);
    let (history_median, history_max) = summarize(&mut history_ms);
    let (cycle_median, cycle_max) = summarize(&mut cycle_ms);
    println!(
        "BENCH git_status_median_ms={:.2} git_status_max_ms={:.2} git_diff_median_ms={:.2} git_diff_max_ms={:.2} git_stage_median_ms={:.2} git_stage_max_ms={:.2} git_commit_median_ms={:.2} git_commit_max_ms={:.2} git_history_median_ms={:.2} git_history_max_ms={:.2} git_cycle_median_ms={:.2} git_cycle_max_ms={:.2} cycles={}",
        status_median,
        status_max,
        diff_median,
        diff_max,
        stage_median,
        stage_max,
        commit_median,
        commit_max,
        history_median,
        history_max,
        cycle_median,
        cycle_max,
        CYCLES
    );
    assert!(
        status_median <= GIT_STATUS_MEDIAN_TARGET_MS,
        "git status median {status_median:.2} ms exceeds {GIT_STATUS_MEDIAN_TARGET_MS} ms"
    );
    assert!(
        diff_median <= GIT_DIFF_MEDIAN_TARGET_MS,
        "git diff median {diff_median:.2} ms exceeds {GIT_DIFF_MEDIAN_TARGET_MS} ms"
    );
    assert!(
        stage_median <= GIT_STAGE_MEDIAN_TARGET_MS,
        "git stage median {stage_median:.2} ms exceeds {GIT_STAGE_MEDIAN_TARGET_MS} ms"
    );
    assert!(
        commit_median <= GIT_COMMIT_MEDIAN_TARGET_MS,
        "git commit median {commit_median:.2} ms exceeds {GIT_COMMIT_MEDIAN_TARGET_MS} ms"
    );
    assert!(
        history_median <= GIT_HISTORY_MEDIAN_TARGET_MS,
        "git history median {history_median:.2} ms exceeds {GIT_HISTORY_MEDIAN_TARGET_MS} ms"
    );
    assert!(
        cycle_median <= GIT_CYCLE_MEDIAN_TARGET_MS,
        "git cycle median {cycle_median:.2} ms exceeds {GIT_CYCLE_MEDIAN_TARGET_MS} ms"
    );
    for _ in 0..100 {
        if fs::remove_dir_all(&base).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
