use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSearchResult {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
    pub preview: String,
}

#[derive(Default)]
pub struct Workspace {
    roots: Vec<PathBuf>,
}

fn is_ignored_directory_name(name: &str) -> bool {
    matches!(name, ".git" | "target" | "node_modules" | ".venv" | ".nova")
}

fn canonical_directory(path: &Path) -> io::Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    if !path.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "selected path is not a directory",
        ));
    }
    Ok(path)
}

fn find_matches_in_file(
    path: &Path,
    query: &str,
    limit: usize,
) -> io::Result<Vec<FileSearchResult>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut results = Vec::new();
    if contents.is_ascii() && query.is_ascii() {
        let folded = contents.to_ascii_lowercase();
        for (line, (text, folded)) in contents.lines().zip(folded.lines()).enumerate() {
            for (byte, _) in folded.match_indices(query) {
                results.push(FileSearchResult {
                    path: path.to_path_buf(),
                    line,
                    column: byte,
                    preview: text.trim().to_owned(),
                });
                if results.len() == limit {
                    return Ok(results);
                }
            }
        }
    } else {
        for (line, text) in contents.lines().enumerate() {
            let folded = text.to_lowercase();
            for (byte, _) in folded.match_indices(query) {
                results.push(FileSearchResult {
                    path: path.to_path_buf(),
                    line,
                    column: folded[..byte].chars().count(),
                    preview: text.trim().to_owned(),
                });
                if results.len() == limit {
                    return Ok(results);
                }
            }
        }
    }
    Ok(results)
}

impl Workspace {
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn root(&self) -> Option<&Path> {
        self.roots.first().map(PathBuf::as_path)
    }

    pub fn name(&self) -> Option<&OsStr> {
        self.roots.first().and_then(|root| root.file_name())
    }

    pub fn open(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = canonical_directory(path.as_ref())?;
        self.roots.clear();
        self.roots.push(path);
        Ok(())
    }

    pub fn restore_roots(&mut self, roots: &[PathBuf]) -> io::Result<()> {
        let mut restored = Vec::new();
        let mut first_error = None;
        for root in roots {
            match canonical_directory(root) {
                Ok(root) => {
                    if !restored.contains(&root) {
                        restored.push(root);
                    }
                }
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        if restored.is_empty() {
            return Err(first_error.unwrap_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "saved workspace has no folders",
                )
            }));
        }
        self.roots = restored;
        Ok(())
    }

    pub fn add_root(&mut self, path: impl AsRef<Path>) -> io::Result<bool> {
        let path = canonical_directory(path.as_ref())?;
        if self.roots.contains(&path) {
            return Ok(false);
        }
        self.roots.push(path);
        Ok(true)
    }

    pub fn remove_root(&mut self, path: &Path) -> bool {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let before = self.roots.len();
        self.roots.retain(|root| root != &canonical && root != path);
        self.roots.len() != before
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| path.starts_with(root))
    }

    pub fn entries(&self) -> io::Result<Vec<WorkspaceEntry>> {
        let Some(root) = self.roots.first() else {
            return Ok(Vec::new());
        };
        self.entries_in(root)
    }

    pub fn entries_in(&self, directory: &Path) -> io::Result<Vec<WorkspaceEntry>> {
        if self.roots.is_empty() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no workspace is open"));
        }
        let directory = fs::canonicalize(directory)?;
        if !self.roots.iter().any(|root| directory.starts_with(root)) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "directory is outside the open workspace",
            ));
        }
        let mut entries = Vec::new();
        for result in fs::read_dir(directory)? {
            let entry = result?;
            let file_type = entry.file_type()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if file_type.is_dir() && is_ignored_directory_name(&name) {
                continue;
            }
            entries.push(WorkspaceEntry {
                path: entry.path(),
                name,
                is_dir: file_type.is_dir(),
            });
        }
        entries.sort_by(|left, right| {
            right
                .is_dir
                .cmp(&left.is_dir)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        Ok(entries)
    }

    pub fn files_cancellable(&self, cancel: Option<&AtomicBool>) -> io::Result<Vec<PathBuf>> {
        if self.roots.is_empty() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no workspace is open"));
        }
        let mut files = Vec::new();
        for root in &self.roots {
            let walker = ignore::WalkBuilder::new(root)
                .hidden(false)
                .require_git(false)
                .filter_entry(|entry| {
                    entry.depth() == 0
                        || !entry
                            .file_name()
                            .to_str()
                            .is_some_and(is_ignored_directory_name)
                })
                .build();
            for entry in walker {
                if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "search cancelled",
                    ));
                }
                let entry = entry.map_err(io::Error::other)?;
                if let Some(error) = entry.error() {
                    return Err(io::Error::other(error.to_string()));
                }
                if entry.file_type().is_some_and(|kind| kind.is_file()) {
                    files.push(entry.into_path());
                }
            }
        }
        files.sort();
        files.dedup();
        Ok(files)
    }

    #[cfg(test)]
    pub fn find_in_files(&self, query: &str) -> io::Result<Vec<FileSearchResult>> {
        self.find_in_files_cancellable(query, None)
    }

    pub fn find_in_files_cancellable(
        &self,
        query: &str,
        cancel: Option<&AtomicBool>,
    ) -> io::Result<Vec<FileSearchResult>> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let query = query.to_lowercase();
        let files = self.files_cancellable(cancel)?;
        let workers = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .min(8);
        if files.len() < 64 || workers <= 1 {
            let mut results = Vec::new();
            for path in files {
                if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "search cancelled",
                    ));
                }
                let mut found = find_matches_in_file(&path, &query, 500 - results.len())?;
                results.append(&mut found);
                if results.len() == 500 {
                    break;
                }
            }
            return Ok(results);
        }

        let next = AtomicUsize::new(0);
        let cancelled = AtomicBool::new(false);
        let first_error: Mutex<Option<(usize, io::Error)>> = Mutex::new(None);
        let mut matches: Vec<(usize, FileSearchResult)> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                handles.push(scope.spawn(|| {
                    let mut local = Vec::new();
                    while local.len() < 500 {
                        if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                            cancelled.store(true, Ordering::Relaxed);
                            break;
                        }
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(path) = files.get(index) else {
                            break;
                        };
                        match find_matches_in_file(path, &query, 500 - local.len()) {
                            Ok(found) => {
                                local.extend(found.into_iter().map(|result| (index, result)));
                            }
                            Err(error) => {
                                let mut slot = first_error.lock().unwrap();
                                if slot.as_ref().is_none_or(|(best, _)| index < *best) {
                                    *slot = Some((index, error));
                                }
                                break;
                            }
                        }
                    }
                    local
                }));
            }
            let mut collected = Vec::new();
            for handle in handles {
                collected.extend(handle.join().unwrap_or_default());
            }
            collected
        });
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "search cancelled",
            ));
        }
        if let Some((_, error)) = first_error.into_inner().unwrap() {
            return Err(error);
        }
        matches.sort_by_key(|(index, _)| *index);
        matches.truncate(500);
        Ok(matches.into_iter().map(|(_, result)| result).collect())
    }
}

#[cfg(windows)]
pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};

    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{
            BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
            SHGetPathFromIDListW,
        },
    };

    let title: Vec<u16> = "Open Workspace Folder\0".encode_utf16().collect();
    let mut display_name = vec![0u16; 32_768];
    let browse_info = BROWSEINFOW {
        hwndOwner: null_mut(),
        pidlRoot: null_mut(),
        pszDisplayName: display_name.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
        ..Default::default()
    };
    let item_id = unsafe { SHBrowseForFolderW(&browse_info) };
    if item_id.is_null() {
        return Ok(None);
    }

    let mut path = vec![0u16; 32_768];
    let result = unsafe { SHGetPathFromIDListW(item_id, path.as_mut_ptr()) };
    unsafe {
        CoTaskMemFree(item_id.cast());
    }
    if result == 0 {
        return Err("Could not read the selected folder path.".to_owned());
    }

    let length = path.iter().position(|ch| *ch == 0).unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..length]))))
}

#[cfg(not(windows))]
pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    Err("Folder picking is currently only available on Windows.".to_owned())
}

#[cfg(test)]
mod tests {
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
}
