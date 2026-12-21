use super::*;
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after UNIX epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "nova-workspace-{}-{stamp}-{}",
        std::process::id(),
        NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ))
}

#[test]
fn opening_folder_lists_directories_first_and_sorts_entries() {
    let root = temp_dir();
    fs::create_dir_all(root.join("src")).expect("create source folder");
    fs::write(root.join("zeta.rs"), "").expect("create zeta file");
    fs::write(root.join("Alpha.rs"), "").expect("create alpha file");
    let mut workspace = Workspace::default();
    workspace.open(&root).expect("open workspace");

    let entries = workspace.entries().expect("list workspace");
    assert_eq!(
        entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.is_dir))
            .collect::<Vec<_>>(),
        [("src", true), ("Alpha.rs", false), ("zeta.rs", false)]
    );
    fs::remove_dir_all(root).expect("remove test workspace");
}

#[test]
fn find_in_files_searches_recursively_without_case_sensitivity() {
    let root = temp_dir();
    fs::create_dir_all(root.join("src")).expect("create source folder");
    fs::write(root.join("src").join("main.rs"), "fn main() { todo!() }\n")
        .expect("write source file");
    let mut workspace = Workspace::default();
    workspace.open(&root).expect("open workspace");

    let results = workspace.find_in_files("TODO").expect("search workspace");

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].line, 0);
    assert_eq!(results[0].column, 12);
    assert!(results[0].path.ends_with(Path::new("src").join("main.rs")));
    fs::remove_dir_all(root).expect("remove test workspace");
}

#[test]
fn search_honors_gitignore_and_nested_ignore_negations() {
    let root = temp_dir();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    fs::write(root.join("src").join(".ignore"), "*.tmp\n!keep.tmp\n").unwrap();
    for path in [
        "hidden.log",
        "src\\skip.tmp",
        "src\\keep.tmp",
        "src\\code.rs",
    ] {
        fs::write(root.join(path), "needle").unwrap();
    }
    let mut workspace = Workspace::default();
    workspace.open(&root).unwrap();
    let results = workspace.find_in_files("needle").unwrap();
    let names = results
        .iter()
        .map(|result| {
            result
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(names, ["code.rs", "keep.tmp"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn parallel_search_preserves_order_and_unicode_columns() {
    let root = temp_dir();
    fs::create_dir_all(&root).unwrap();
    for index in 0..80 {
        let content = if index % 10 == 0 {
            format!("line {index} Needle here\n")
        } else {
            format!("line {index} no match\n")
        };
        fs::write(root.join(format!("file-{index:03}.rs")), content).unwrap();
    }
    fs::write(root.join("file-089.rs"), "α Needle\n").unwrap();
    let mut workspace = Workspace::default();
    workspace.open(&root).unwrap();

    let results = workspace.find_in_files("needle").unwrap();

    let names: Vec<_> = results
        .iter()
        .map(|result| result.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let mut expected: Vec<_> = (0..80)
        .filter(|index| index % 10 == 0)
        .map(|index| format!("file-{index:03}.rs"))
        .collect();
    expected.push("file-089.rs".to_owned());
    expected.sort();
    assert_eq!(names, expected);
    let unicode = results.last().unwrap();
    assert_eq!(unicode.column, 2);
    assert_eq!(unicode.preview, "α Needle");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn listings_skip_internal_cache_and_build_directories() {
    let root = temp_dir();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join(".nova").join("cache").join("tree-sitter")).unwrap();
    fs::create_dir_all(root.join("target").join("debug")).unwrap();
    fs::write(root.join("src").join("main.rs"), "needle").unwrap();
    fs::write(
        root.join(".nova")
            .join("cache")
            .join("tree-sitter")
            .join("main.json"),
        "needle",
    )
    .unwrap();
    fs::write(root.join("target").join("debug").join("out.rs"), "needle").unwrap();
    let mut workspace = Workspace::default();
    workspace.open(&root).unwrap();

    let entries = workspace.entries().unwrap();
    assert_eq!(
        entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(),
        ["src"]
    );
    let files = workspace.files_cancellable(None).unwrap();
    assert_eq!(files, [fs::canonicalize(root.join("src").join("main.rs")).unwrap()]);
    let results = workspace.find_in_files("needle").unwrap();
    assert_eq!(results.len(), 1);
    assert!(results[0].path.ends_with(Path::new("src").join("main.rs")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn cancelled_walk_stops_without_returning_partial_results() {
    let root = temp_dir();
    fs::create_dir(&root).unwrap();
    let mut workspace = Workspace::default();
    workspace.open(&root).unwrap();
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        workspace
            .files_cancellable(Some(&cancelled))
            .unwrap_err()
            .kind(),
        io::ErrorKind::Interrupted
    );
    fs::remove_dir(root).unwrap();
}

#[test]
fn workspace_name_is_the_selected_folder_name() {
    let root = temp_dir();
    fs::create_dir_all(&root).expect("create workspace");
    let mut workspace = Workspace::default();

    workspace.open(&root).expect("open workspace");

    assert_eq!(workspace.name(), root.file_name());
    fs::remove_dir_all(root).expect("remove test workspace");
}

#[test]
fn tree_lists_nested_folders_without_changing_the_root() {
    let root = temp_dir();
    fs::create_dir_all(root.join("src")).expect("create source folder");
    let mut workspace = Workspace::default();
    workspace.open(&root).expect("open workspace");
    let source = root.join("src");

    assert!(
        workspace
            .entries_in(&source)
            .expect("list nested folder")
            .is_empty()
    );
    assert_eq!(
        workspace.root(),
        Some(fs::canonicalize(&root).unwrap().as_path())
    );
    fs::remove_dir_all(root).expect("remove test workspace");
}

#[test]
fn tree_rejects_paths_outside_the_workspace() {
    let root = temp_dir();
    let outside = temp_dir();
    fs::create_dir_all(&root).expect("create workspace");
    fs::create_dir_all(&outside).expect("create outside directory");
    let mut workspace = Workspace::default();
    workspace.open(&root).expect("open workspace");

    let error = workspace
        .entries_in(&outside)
        .expect_err("outside path must be rejected");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    fs::remove_dir_all(root).expect("remove test workspace");
    fs::remove_dir_all(outside).expect("remove test outside directory");
}

#[test]
fn selecting_a_workspace_file_opens_it_in_a_separate_tab() {
    let root = temp_dir();
    fs::create_dir_all(&root).expect("create workspace");
    fs::write(root.join("main.rs"), "fn main() {}").expect("write source file");
    let mut workspace = Workspace::default();
    workspace.open(&root).expect("open workspace");
    let file = workspace
        .entries()
        .expect("list workspace")
        .into_iter()
        .find(|entry| entry.name == "main.rs")
        .expect("find source file");
    let mut tabs = crate::tabs::TabManager::new(crate::tabs::Document::new(
        None,
        "unsaved draft".to_owned(),
        String::new(),
    ));

    tabs.open_path(file.path).expect("open workspace file");

    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs.active().lines, ["fn main() {}"]);
    tabs.switch(0);
    assert_eq!(tabs.active().lines, ["unsaved draft"]);
    fs::remove_dir_all(root).expect("remove test workspace");
}

#[test]
fn restore_roots_skips_missing_folders_and_deduplicates() {
    let first = temp_dir();
    let second = temp_dir();
    let missing = temp_dir();
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let mut workspace = Workspace::default();

    workspace
        .restore_roots(&[
            first.clone(),
            missing.clone(),
            first.clone(),
            second.clone(),
        ])
        .expect("restore should keep valid folders");

    assert_eq!(
        workspace.roots(),
        [
            fs::canonicalize(&first).unwrap(),
            fs::canonicalize(&second).unwrap()
        ]
    );
    assert!(workspace.restore_roots(&[missing.clone()]).is_err());
    assert_eq!(
        workspace.roots().len(),
        2,
        "failed restore must keep existing roots"
    );
    fs::remove_dir_all(first).unwrap();
    fs::remove_dir_all(second).unwrap();
}
#[test]
fn glob_filters_support_braces_globs_and_multi_root_relative_paths() {
    assert!(glob_matches("*.rs", "src/main.rs"));
    assert!(glob_matches("src/**/*.rs", "src/main.rs"));
    assert!(glob_matches("src/**/mod.rs", "src/a/b/mod.rs"));
    assert!(!glob_matches("src/**/*.rs", "docs/main.rs"));
    assert!(glob_matches("*.{rs,md}", "notes/readme.md"));
    assert!(glob_matches("file?.txt", "dir/file1.txt"));
    assert!(!glob_matches("file?.txt", "dir/file12.txt"));

    let filter = FileFilter::from_text(" src/**, *.md ", "*.log, src/generated/**");
    assert!(filter.allows_relative("src/lib.rs"));
    assert!(filter.allows_relative("docs/readme.md"));
    assert!(!filter.allows_relative("src/debug.log"));
    assert!(!filter.allows_relative("src/generated/out.rs"));
    assert!(!filter.allows_relative("Cargo.toml"));

    let root_a = temp_dir();
    let root_b = temp_dir();
    let roots = vec![root_a.clone(), root_b.clone()];
    assert!(filter.allows(&roots, &root_a.join("src").join("lib.rs")));
    assert!(filter.allows(&roots, &root_b.join("docs").join("guide.md")));
    assert!(!filter.allows(&roots, &root_b.join("other.txt")));
    let files = vec![
        root_a.join("src").join("a.rs"),
        root_b.join("skip.bin"),
        root_b.join("docs").join("guide.md"),
    ];
    assert_eq!(
        filter.retain_files(&roots, files.clone()),
        [
            root_a.join("src").join("a.rs"),
            root_b.join("docs").join("guide.md")
        ]
    );
    assert_eq!(FileFilter::default().retain_files(&roots, files.clone()), files);
}

#[test]
fn move_copy_and_duplicate_paths_are_conflict_safe() {
    let base = temp_dir();
    let root = base.join("root");
    let outside = base.join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let root = fs::canonicalize(&root).unwrap();
    let roots = vec![root.clone()];

    let file = root.join("a.txt");
    fs::write(&file, "alpha").unwrap();
    let moved = root.join("sub").join("moved.txt");
    move_path(&roots, &file, &moved).unwrap();
    assert!(!file.exists());
    assert_eq!(fs::read_to_string(&moved).unwrap(), "alpha");

    let b = root.join("b.txt");
    fs::write(&b, "beta").unwrap();
    let copy = root.join("copy").join("b.txt");
    copy_path(&roots, &b, &copy).unwrap();
    assert_eq!(fs::read_to_string(&copy).unwrap(), "beta");
    assert_eq!(
        copy_path(&roots, &b, &copy).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );

    let dir = root.join("dir");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("inner.txt"), "inside").unwrap();
    copy_path(&roots, &dir, &root.join("dir_copy")).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("dir_copy").join("inner.txt")).unwrap(),
        "inside"
    );
    assert_eq!(
        duplicate_path(&roots, &b).unwrap(),
        fs::canonicalize(&root).unwrap().join("b copy.txt")
    );
    assert!(root.join("b copy.txt").is_file());
    assert!(duplicate_path(&roots, &b).unwrap().ends_with("b copy 2.txt"));
    assert!(duplicate_path(&roots, &dir).unwrap().ends_with("dir copy"));
    assert!(root.join("dir copy").join("inner.txt").is_file());
    assert_eq!(
        move_path(&roots, &moved, &b).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );

    let evil = outside.join("evil.txt");
    fs::write(&evil, "evil").unwrap();
    assert_eq!(
        copy_path(&roots, &evil, &root.join("steal.txt"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    let traversal = root.join("..").join("escaped.txt");
    assert_eq!(
        move_path(&roots, &b, &traversal).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(!base.join("escaped.txt").exists());
    assert_eq!(
        copy_path(&roots, &b, &root.join("..").join("escaped-copy.txt"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(!base.join("escaped-copy.txt").exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn multiline_search_and_capture_replacements_handle_groups() {
    let text = "start Foo\nBar end\nabc-42 abc-7\n";
    let options = SearchFileOptions {
        regex: true,
        case_sensitive: true,
        whole_word: false,
        multiline: true,
    };
    let matches = find_multiline_matches(text, r"Foo.*?end", options).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!((matches[0].start_row, matches[0].start_col), (0, 6));
    assert_eq!((matches[0].end_row, matches[0].end_col), (1, 7));
    assert_eq!(matches[0].matched, "Foo\nBar end");
    assert!(find_multiline_matches(
        text,
        r"Foo.*?end",
        SearchFileOptions {
            multiline: false,
            ..options
        }
    )
    .unwrap()
    .is_empty());

    let (replaced, count) = replace_with_captures(
        "x abc-42 y abc-7",
        r"(?P<word>[a-z]+)-(\d+)",
        "${word}:$2 $$ $9 ${missing}",
        options,
    )
    .unwrap();
    assert_eq!(count, 2);
    assert_eq!(replaced, "x abc:42 $   y abc:7 $  ");

    let literal = SearchFileOptions::default();
    assert_eq!(
        replace_with_captures("a.b.c", ".", "X", literal).unwrap(),
        ("aXbXc".to_owned(), 2)
    );
    let whole = SearchFileOptions {
        whole_word: true,
        ..literal
    };
    assert_eq!(
        replace_with_captures("foo food FOO", "foo", "bar", whole).unwrap(),
        ("bar food bar".to_owned(), 2)
    );
    let error = build_search_regex("(", SearchFileOptions {
        regex: true,
        ..literal
    })
    .unwrap_err();
    assert!(error.contains("Invalid pattern"));
    assert!(build_search_regex("", literal).is_err());
}

#[test]
fn workspace_index_rebuilds_refreshes_and_searches_incrementally() {
    let root = temp_dir();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::write(root.join("target").join("ignored.rs"), "fn ignored() {}\n").unwrap();
    let a = root.join("a.rs");
    let b = root.join("b.py");
    fs::write(&a, "struct Alpha {\n    fn run() {}\n}\nfn beta() {}\n").unwrap();
    fs::write(&b, "class Gamma:\n    def delta(self):\n        pass\n").unwrap();
    let canonical_root = fs::canonicalize(&root).unwrap();
    let canonical_a = fs::canonicalize(&a).unwrap();
    let canonical_b = fs::canonicalize(&b).unwrap();
    let mut index = WorkspaceIndex::default();
    index.rebuild(&[root.clone()], None).unwrap();
    assert_eq!(index.roots(), [canonical_root.clone()]);
    assert_eq!(index.files().len(), 2);
    assert!(index.files().contains(&canonical_a));
    assert!(!index.files().iter().any(|path| path.ends_with("ignored.rs")));
    let names: Vec<_> = index
        .symbols_for(&canonical_a)
        .iter()
        .map(|symbol| symbol.name.as_str())
        .collect();
    assert_eq!(names, ["Alpha", "run", "beta"]);
    let run = index
        .symbols_for(&canonical_a)
        .iter()
        .find(|symbol| symbol.name == "run")
        .unwrap();
    assert_eq!(run.container, "Alpha");
    assert_eq!(run.depth, 1);
    assert!(
        index
            .symbols_for(&canonical_b)
            .iter()
            .any(|symbol| symbol.name == "delta" && symbol.container == "Gamma")
    );
    assert!(index.symbol_count() >= 5);

    let generation = index.generation();
    assert!(generation > 0);
    assert!(!index.refresh(None).unwrap());
    assert_eq!(index.generation(), generation);
    let found = index.search_symbols("RUN", 10);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, canonical_a);
    assert_eq!(index.search_symbols("", 1).len(), 1);

    let c = root.join("c.ts");
    fs::write(&c, "function gamma() {}\n").unwrap();
    assert!(index.refresh(None).unwrap());
    assert_eq!(index.files().len(), 3);
    assert!(index.generation() > generation);
    assert!(index.search_symbols("gamma", 10).iter().any(|symbol| symbol.name == "gamma"));

    let generation = index.generation();
    fs::write(&a, "struct Alpha {\n    fn run() {}\n}\nfn beta() {}\nfn delta() {}\n").unwrap();
    assert!(index.refresh(None).unwrap());
    assert!(index.generation() > generation);
    assert!(
        index
            .symbols_for(&canonical_a)
            .iter()
            .any(|symbol| symbol.name == "delta")
    );

    fs::remove_file(&b).unwrap();
    assert!(index.refresh(None).unwrap());
    assert_eq!(index.files().len(), 2);
    assert!(index.symbols_for(&canonical_b).is_empty());

    let cancelled = AtomicBool::new(true);
    assert_eq!(
        index
            .rebuild(&[root.clone()], Some(&cancelled))
            .unwrap_err()
            .kind(),
        io::ErrorKind::Interrupted
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_index_persists_cache_references_diagnostics_and_invalidates() {
    let root = temp_dir();
    let cache_dir = temp_dir();
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();
    fs::write(
        root.join("a.rs"),
        "pub fn alpha() {\n    let value = helper(); // TODO: fix alpha\n}\n",
    )
    .unwrap();
    fs::write(root.join("b.rs"), "fn beta() {\n    alpha();\n}\n").unwrap();
    fs::write(root.join("large.rs"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    let canonical_root = fs::canonicalize(&root).unwrap();
    let canonical_a = fs::canonicalize(root.join("a.rs")).unwrap();
    let canonical_b = fs::canonicalize(root.join("b.rs")).unwrap();

    let mut index = WorkspaceIndex::default();
    index
        .rebuild_with_cache(&[root.clone()], Some(&cache_dir), None)
        .unwrap();
    assert!(!index.cache_status().loaded_from_cache);
    assert_eq!(index.files().len(), 3);
    let alpha = index
        .symbols_for(&canonical_a)
        .iter()
        .find(|symbol| symbol.name == "alpha")
        .unwrap();
    assert_eq!(alpha.visibility, "public");
    assert!(alpha.signature.contains("pub fn alpha"));
    let helper_refs = index.references_for("helper", 10);
    assert_eq!(helper_refs.len(), 1);
    assert_eq!(helper_refs[0].kind, "call");
    assert_eq!(helper_refs[0].path, canonical_a);
    let alpha_refs = index.references_for("alpha", 10);
    assert_eq!(alpha_refs.len(), 1);
    assert_eq!(alpha_refs[0].path, canonical_b);
    let diagnostics = index.diagnostics(10);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "TODO");
    assert!(diagnostics[0].message.contains("fix alpha"));
    let metadata = index.metadata_for_path(&canonical_a).unwrap();
    assert_eq!(metadata.language, "rust");
    assert_eq!(metadata.lines, 3);
    assert_eq!(index.metadata_for_path(&canonical_b).unwrap().language, "rust");
    let health = index.health();
    assert_eq!(health.files, 3);
    assert_eq!(health.skipped_files, 1);
    assert_eq!(health.symbols, 2);
    assert_eq!(health.references, 3);
    assert_eq!(health.diagnostics, 1);
    assert_eq!(health.roots.len(), 1);
    assert_eq!(health.roots[0].root, canonical_root);
    assert_eq!(health.roots[0].files, 3);
    assert_eq!(health.roots[0].symbols, 2);
    assert_eq!(health.roots[0].diagnostics, 1);

    let cache_path = index.save_cache(&cache_dir).unwrap();
    assert!(cache_path.starts_with(cache_dir.join("index-cache")));
    assert!(cache_path.is_file());
    assert!(index.cache_status().saved_to_cache);

    let mut restored = WorkspaceIndex::default();
    restored
        .rebuild_with_cache(&[root.clone()], Some(&cache_dir), None)
        .unwrap();
    assert!(restored.cache_status().loaded_from_cache);
    assert_eq!(restored.cache_status().cache_hits, 3);
    assert_eq!(restored.cache_status().scanned_files, 0);
    assert_eq!(restored.cache_status().cache_misses, 0);
    assert_eq!(restored.references_for("helper", 10).len(), 1);
    assert_eq!(restored.diagnostics(10).len(), 1);

    let mut other = WorkspaceIndex::default();
    other.set_roots_for_test(vec![root.clone()]);
    assert!(!other.load_cache(&cache_dir.join("missing"), None));

    let generation = restored.generation();
    fs::write(
        root.join("a.rs"),
        "pub fn alpha() {\n    let value = helper();\n}\nfn gamma() { alpha(); }\n",
    )
    .unwrap();
    assert!(restored.refresh(None).unwrap());
    assert!(restored.generation() > generation);
    assert_eq!(restored.cache_status().scanned_files, 1);
    assert_eq!(restored.cache_status().cache_misses, 1);
    assert_eq!(restored.cache_status().cache_hits, 2);
    assert!(restored.references_for("gamma", 10).is_empty());
    assert_eq!(restored.references_for("alpha", 10).len(), 2);
    assert!(restored.diagnostics(10).is_empty());
    assert!(
        restored
            .symbols_for(&canonical_a)
            .iter()
            .any(|symbol| symbol.name == "gamma")
    );
    let generation = restored.generation();
    fs::write(
        root.join("a.rs"),
        "pub fn alpha() {}\nfn gamma() { alpha(); }\nfn epsilon() {}\n",
    )
    .unwrap();
    assert!(restored.refresh_symbols_for(&canonical_a));
    assert!(restored.generation() > generation);
    assert!(
        restored
            .symbols_for(&canonical_a)
            .iter()
            .any(|symbol| symbol.name == "epsilon")
    );
    assert!(!restored.refresh_symbols_for(&canonical_a));
    assert!(!restored.refresh_symbols_for(Path::new("missing-file.rs")));

    fs::write(root.join("c.py"), "# TODO: python\ndef delta():\n    pass\n").unwrap();
    assert!(restored.refresh(None).unwrap());
    assert_eq!(restored.files().len(), 4);
    assert!(restored.references_for("delta", 10).is_empty());
    assert_eq!(restored.diagnostics(10).len(), 1);
    assert_eq!(restored.diagnostics(10)[0].code, "TODO");

    fs::remove_file(root.join("b.rs")).unwrap();
    assert!(restored.refresh(None).unwrap());
    assert_eq!(restored.files().len(), 3);
    assert_eq!(restored.references_for("alpha", 10).len(), 1);
    assert!(!restored.files().contains(&canonical_b));

    assert!(restored.invalidate_path(&canonical_a));
    assert!(!restored.invalidate_path(&canonical_a));
    restored.save_cache(&cache_dir).unwrap();
    assert!(restored.invalidate_cache(&cache_dir).unwrap());
    assert!(!cache_path.exists());
    assert!(!restored.cache_status().loaded_from_cache);

    fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
    fs::write(&cache_path, b"{broken").unwrap();
    let mut broken = WorkspaceIndex::default();
    broken.set_roots_for_test(vec![root.clone()]);
    assert!(!broken.load_cache(&cache_dir, None));
    assert!(broken.cache_status().last_error.is_some());
    assert!(
        WorkspaceIndex::default()
            .rebuild_with_cache(&[root.clone()], Some(&cache_dir), None)
            .is_ok()
    );

    let cancelled = AtomicBool::new(true);
    assert_eq!(
        restored.refresh(Some(&cancelled)).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(cache_dir).unwrap();
}

#[test]
fn workspace_index_100k_files_meets_navigation_and_invalidation_budgets() {
    let roots = vec![PathBuf::from("C:\\synthetic-workspace")];
    let mut index = synthetic_index_for_test(&roots, 100_000);
    assert_eq!(index.files().len(), 100_000);
    assert_eq!(index.symbol_count(), 200_000);

    let started = std::time::Instant::now();
    let found = index.search_symbols("Symbol99999", 10);
    let search_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Symbol99999");
    assert!(
        search_ms <= 1500.0,
        "100k symbol navigation took {search_ms:.1} ms (budget 1500 ms)"
    );

    let started = std::time::Instant::now();
    let references = index.references_for("helper_42", 10);
    let reference_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(references.len(), 10);
    assert!(references.iter().all(|reference| reference.name == "helper_42"));
    assert!(
        reference_ms <= 750.0,
        "100k reference lookup took {reference_ms:.1} ms (budget 750 ms)"
    );

    let started = std::time::Instant::now();
    let diagnostics = index.diagnostics(20);
    let diagnostics_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(diagnostics.len(), 20);
    assert!(
        diagnostics_ms <= 750.0,
        "100k diagnostics query took {diagnostics_ms:.1} ms (budget 750 ms)"
    );

    let started = std::time::Instant::now();
    for number in 0..10_000 {
        let path = roots[0]
            .join(format!("folder-{}", number / 1000))
            .join(format!("file-{number}.rs"));
        assert!(index.invalidate_path(&path));
    }
    let invalidate_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert!(
        invalidate_ms <= 1000.0,
        "10k index cache invalidations took {invalidate_ms:.1} ms (budget 1000 ms)"
    );
    let health = index.health();
    assert_eq!(health.files, 100_000);
    assert_eq!(health.symbols, 200_000);
    assert_eq!(health.roots[0].files, 100_000);
    println!(
        "BENCH index_100k_search_ms={search_ms:.1} index_100k_references_ms={reference_ms:.1} index_100k_diagnostics_ms={diagnostics_ms:.1} index_100k_invalidate_10k_ms={invalidate_ms:.1}"
    );
}

#[test]
fn workspace_health_reports_missing_roots_markers_and_ignored_folders() {
    let empty = workspace_health(&[]);
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].severity, "error");
    assert!(empty[0].message.contains("No workspace folder"));

    let missing = temp_dir();
    let issues = workspace_health(&[missing]);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, "error");
    assert!(issues[0].message.contains("missing"));

    let root = temp_dir();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    let issues = workspace_health(&[root.clone()]);
    assert_eq!(issues[0].severity, "ok");
    assert!(issues[0].message.contains("healthy"));
    assert!(issues.iter().any(|issue| issue.message.contains(".git is excluded")));
    assert!(issues.iter().any(|issue| issue.message.contains("target is excluded")));
    assert!(issues.iter().all(|issue| issue.severity == "ok" || issue.severity == "info"));

    let bare = temp_dir();
    fs::create_dir_all(&bare).unwrap();
    let issues = workspace_health(&[bare.clone()]);
    assert!(issues.iter().any(|issue| issue.message.contains("No project marker")));

    let occupied = temp_dir();
    fs::create_dir_all(&occupied).unwrap();
    fs::write(occupied.join("keep.txt"), "keep").unwrap();
    let error = create_template(&occupied, WorkspaceTemplate::Empty, "Busy").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(occupied.join("keep.txt").is_file());
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(bare).unwrap();
    fs::remove_dir_all(occupied).unwrap();
}
