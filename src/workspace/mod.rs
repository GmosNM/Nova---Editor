use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use serde::{Deserialize, Serialize};

mod files;
mod filters;
mod health;
mod multiline;
mod path_ops;
mod symbols;
mod templates;
#[cfg(test)]
mod tests;

pub use files::*;
pub use filters::*;
pub use health::*;
pub use multiline::*;
pub use path_ops::*;
pub use symbols::*;
pub use templates::*;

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

    #[cfg(test)]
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
