use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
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
    root: Option<PathBuf>,
}

impl Workspace {
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn name(&self) -> Option<&OsStr> {
        self.root.as_deref().and_then(Path::file_name)
    }

    pub fn open(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = fs::canonicalize(path)?;
        if !path.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "selected path is not a directory",
            ));
        }
        self.root = Some(path);
        Ok(())
    }

    pub fn entries(&self) -> io::Result<Vec<WorkspaceEntry>> {
        let Some(root) = self.root.as_deref() else {
            return Ok(Vec::new());
        };
        self.entries_in(root)
    }

    pub fn entries_in(&self, directory: &Path) -> io::Result<Vec<WorkspaceEntry>> {
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no workspace is open"))?;
        let directory = fs::canonicalize(directory)?;
        if !directory.starts_with(root) {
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
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no workspace is open"))?;
        let mut files = Vec::new();
        let walker = ignore::WalkBuilder::new(root)
            .hidden(false)
            .require_git(false)
            .filter_entry(|entry| {
                entry.depth() == 0
                    || !matches!(
                        entry.file_name().to_str(),
                        Some(".git" | "target" | "node_modules" | ".venv")
                    )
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
        files.sort();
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
        let mut results = Vec::new();
        for path in self.files_cancellable(cancel)? {
            if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "search cancelled",
                ));
            }
            let contents = match fs::read_to_string(&path) {
                Ok(contents) => contents,
                Err(error) if error.kind() == io::ErrorKind::InvalidData => continue,
                Err(error) => return Err(error),
            };
            for (line, text) in contents.lines().enumerate() {
                let folded = text.to_lowercase();
                for (byte, _) in folded.match_indices(&query) {
                    results.push(FileSearchResult {
                        path: path.clone(),
                        line,
                        column: folded[..byte].chars().count(),
                        preview: text.trim().to_owned(),
                    });
                    if results.len() == 500 {
                        return Ok(results);
                    }
                }
            }
        }
        Ok(results)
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
}
