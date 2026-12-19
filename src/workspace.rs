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

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct WorkspaceFile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<crate::settings::WorkspaceSettings>,
}

#[derive(Clone, Debug)]
pub struct LoadedWorkspaceFile {
    pub path: PathBuf,
    pub name: String,
    pub roots: Vec<PathBuf>,
    pub settings: crate::settings::WorkspaceSettings,
}

pub fn is_workspace_file(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("nova-workspace"))
}

pub fn load_workspace_file(path: &Path) -> io::Result<LoadedWorkspaceFile> {
    let path = fs::canonicalize(path)?;
    let contents = fs::read_to_string(&path)?;
    let file: WorkspaceFile = serde_json::from_str(&contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let mut roots = Vec::new();
    for folder in &file.folders {
        let folder_path = Path::new(folder);
        let resolved = if folder_path.is_absolute() {
            folder_path.to_path_buf()
        } else {
            base.join(folder_path)
        };
        match canonical_directory(&resolved) {
            Ok(root) => {
                if !roots.contains(&root) {
                    roots.push(root);
                }
            }
            Err(error) => return Err(io::Error::new(error.kind(), format!("{folder}: {error}"))),
        }
    }
    if roots.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "workspace file has no valid folders",
        ));
    }
    let name = if file.name.trim().is_empty() {
        roots[0]
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Workspace".to_owned())
    } else {
        file.name.clone()
    };
    Ok(LoadedWorkspaceFile {
        path,
        name,
        roots,
        settings: file.settings.unwrap_or_default(),
    })
}

pub fn save_workspace_file(
    path: &Path,
    name: &str,
    roots: &[PathBuf],
    settings: &crate::settings::WorkspaceSettings,
) -> io::Result<()> {
    let target = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let base = target.parent().unwrap_or_else(|| Path::new("."));
    if !base.is_dir() {
        fs::create_dir_all(base)?;
    }
    let folders = roots
        .iter()
        .map(|root| {
            let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
            let canonical_base = fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
            canonical
                .strip_prefix(&canonical_base)
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| canonical.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    let file = WorkspaceFile {
        name: name.to_owned(),
        folders,
        settings: (!settings.is_empty()).then(|| settings.clone()),
    };
    let contents = serde_json::to_vec_pretty(&file)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    fs::write(target, contents)
}

// Glob matching -------------------------------------------------------------

fn glob_segment_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star, mut matched) = (None, 0usize);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            matched = t;
            p += 1;
        } else if let Some(star_index) = star {
            p = star_index + 1;
            matched += 1;
            t = matched;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn glob_parts_match(pattern: &[&str], text: &[&str]) -> bool {
    match (pattern.first(), text.first()) {
        (None, None) => true,
        (Some(&"**"), _) => {
            glob_parts_match(&pattern[1..], text)
                || (!text.is_empty() && glob_parts_match(pattern, &text[1..]))
        }
        (Some(part), Some(candidate)) => {
            glob_segment_matches(part, candidate) && glob_parts_match(&pattern[1..], &text[1..])
        }
        _ => false,
    }
}

fn expand_braces(pattern: &str, output: &mut Vec<String>) {
    if let (Some(open), Some(close)) = (pattern.find('{'), pattern.find('}'))
        && open < close
    {
        let prefix = &pattern[..open];
        let suffix = &pattern[close + 1..];
        for option in pattern[open + 1..close].split(',') {
            let mut next = String::from(prefix);
            next.push_str(option.trim());
            next.push_str(suffix);
            expand_braces(&next, output);
        }
        return;
    }
    output.push(pattern.to_owned());
}

pub fn glob_matches(pattern: &str, relative: &str) -> bool {
    let relative = relative.replace('\\', "/");
    let relative = relative.trim_start_matches("./");
    let mut patterns = Vec::new();
    expand_braces(pattern.trim(), &mut patterns);
    for pattern in patterns {
        let pattern = pattern.replace('\\', "/");
        let pattern = pattern.trim_start_matches("./");
        if pattern.is_empty() {
            continue;
        }
        let has_slash = pattern.contains('/');
        if !has_slash {
            let name = relative.rsplit('/').next().unwrap_or(relative);
            if glob_segment_matches(&pattern, name) {
                return true;
            }
        } else {
            let pattern_parts: Vec<&str> = pattern.split('/').filter(|part| !part.is_empty()).collect();
            let text_parts: Vec<&str> = relative.split('/').filter(|part| !part.is_empty()).collect();
            if glob_parts_match(&pattern_parts, &text_parts) {
                return true;
            }
        }
    }
    false
}

pub fn split_filter_patterns(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFilter {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

impl FileFilter {
    pub fn from_text(include: &str, exclude: &str) -> Self {
        Self {
            include: split_filter_patterns(include),
            exclude: split_filter_patterns(exclude),
        }
    }

    pub fn allows_relative(&self, relative: &str) -> bool {
        if !self.include.is_empty()
            && !self
                .include
                .iter()
                .any(|pattern| glob_matches(pattern, relative))
        {
            return false;
        }
        !self
            .exclude
            .iter()
            .any(|pattern| glob_matches(pattern, relative))
    }

    pub fn allows(&self, roots: &[PathBuf], path: &Path) -> bool {
        let relative = roots
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        self.allows_relative(&relative)
    }

    pub fn retain_files(&self, roots: &[PathBuf], files: Vec<PathBuf>) -> Vec<PathBuf> {
        if self.include.is_empty() && self.exclude.is_empty() {
            return files;
        }
        files
            .into_iter()
            .filter(|path| self.allows(roots, path))
            .collect()
    }
}

// File nesting rules --------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NestingRule {
    pub parent: String,
    pub children: Vec<String>,
}

pub fn parse_nesting_rules(text: &str) -> Vec<NestingRule> {
    text.lines()
        .filter_map(|line| {
            let (parent, children) = line.split_once("->")?;
            let parent = parent.trim();
            if parent.is_empty() {
                return None;
            }
            let children = children
                .split(',')
                .map(str::trim)
                .filter(|child| !child.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            (!children.is_empty()).then(|| NestingRule {
                parent: parent.to_owned(),
                children,
            })
        })
        .collect()
}

/// Returns the parent file name for a nested child in the same directory.
pub fn nested_parent_for<'a>(
    rules: &'a [NestingRule],
    parent_names: &[String],
    name: &str,
) -> Option<&'a str> {
    for rule in rules {
        if glob_segment_matches(&rule.parent, name) {
            continue;
        }
        let parent_matches = parent_names.iter().any(|parent| {
            glob_segment_matches(&rule.parent, parent)
                && rule.children.iter().any(|pattern| glob_segment_matches(pattern, name))
        });
        if !parent_matches {
            continue;
        }
        if rule.children.iter().any(|pattern| glob_segment_matches(pattern, name)) {
            return Some(rule.parent.as_str());
        }
    }
    None
}

pub fn nesting_parent_name(
    rules: &[NestingRule],
    siblings: &[String],
    name: &str,
) -> Option<String> {
    for rule in rules {
        if glob_segment_matches(&rule.parent, name) {
            continue;
        }
        if !rule
            .children
            .iter()
            .any(|pattern| glob_segment_matches(pattern, name))
        {
            continue;
        }
        if let Some(parent) = siblings
            .iter()
            .find(|parent| glob_segment_matches(&rule.parent, parent))
        {
            return Some(parent.clone());
        }
    }
    None
}

// Conflict-safe file operations --------------------------------------------

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(std::path::MAIN_SEPARATOR_STR),
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    normalized
}

fn resolve_for_containment(path: &Path) -> io::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let normalized = normalize_lexical(&absolute);
    let mut existing = normalized.clone();
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        existing.pop();
    }
    let mut resolved = fs::canonicalize(&existing).unwrap_or(existing);
    for name in tail.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

fn ensure_inside_roots(roots: &[PathBuf], path: &Path) -> io::Result<PathBuf> {
    if roots.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is outside the workspace",
        ));
    }
    let resolved = resolve_for_containment(path)?;
    let inside = roots.iter().any(|root| {
        resolve_for_containment(root).is_ok_and(|root| resolved.starts_with(root))
    });
    if !inside {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is outside the workspace",
        ));
    }
    Ok(resolved)
}

pub fn move_path(roots: &[PathBuf], source: &Path, destination: &Path) -> io::Result<()> {
    let source = ensure_inside_roots(roots, source)?;
    let destination = ensure_inside_roots(roots, destination)?;
    if source == destination {
        return Ok(());
    }
    if let Some(parent) = destination.parent()
        && !parent.exists()
    {
        fs::create_dir_all(parent)?;
    }
    if destination.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination already exists",
        ));
    }
    fs::rename(&source, &destination)
}

pub fn copy_path(roots: &[PathBuf], source: &Path, destination: &Path) -> io::Result<()> {
    let source = ensure_inside_roots(roots, source)?;
    let destination = ensure_inside_roots(roots, destination)?;
    if destination.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination already exists",
        ));
    }
    if source.is_dir() {
        copy_dir_recursive(&source, &destination)
    } else {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&source, &destination).map(|_| ())
    }
}

fn copy_dir_recursive(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn duplicate_path(roots: &[PathBuf], source: &Path) -> io::Result<PathBuf> {
    let source = ensure_inside_roots(roots, source)?;
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let (stem, extension) = if source.is_dir() {
        (name.as_str(), None)
    } else {
        let path = Path::new(&name);
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.clone());
        let extension = path.extension().map(|ext| ext.to_string_lossy().into_owned());
        return duplicate_named(parent, &stem, extension.as_deref());
    };
    duplicate_named(parent, stem, extension)
}

fn duplicate_named(parent: &Path, stem: &str, extension: Option<&str>) -> io::Result<PathBuf> {
    for index in 1..10_000 {
        let suffix = if index == 1 {
            " copy".to_owned()
        } else {
            format!(" copy {index}")
        };
        let name = match extension {
            Some(extension) => format!("{stem}{suffix}.{extension}"),
            None => format!("{stem}{suffix}"),
        };
        let candidate = parent.join(name);
        if candidate.exists() {
            continue;
        }
        // Use the source matching the requested duplicate name.
        let original_name = match extension {
            Some(extension) => format!("{stem}.{extension}"),
            None => stem.to_owned(),
        };
        let source = parent.join(original_name);
        if source.is_dir() {
            copy_dir_recursive(&source, &candidate)?;
        } else {
            fs::copy(&source, &candidate)?;
        }
        return Ok(candidate);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not find an available duplicate name",
    ))
}

// Multiline search and regex replacement ------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchFileOptions {
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub multiline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultilineMatch {
    pub start_row: usize,
    pub start_col: usize,
    pub end_row: usize,
    pub end_col: usize,
    pub matched: String,
}

pub fn build_search_regex(query: &str, options: SearchFileOptions) -> Result<regex::Regex, String> {
    if query.is_empty() {
        return Err("Enter a search query".into());
    }
    let mut pattern = if options.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    if options.whole_word {
        pattern = format!(r"\b(?:{pattern})\b");
    }
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .dot_matches_new_line(options.multiline)
        .multi_line(options.multiline)
        .build()
        .map_err(|error| format!("Invalid pattern: {error}"))
}

fn byte_to_line_col(text: &str, byte: usize, line_starts: &[usize]) -> (usize, usize) {
    let line = match line_starts.binary_search(&byte) {
        Ok(index) => index,
        Err(index) => index.saturating_sub(1),
    };
    let start = line_starts.get(line).copied().unwrap_or(0);
    (line, text[start..byte.min(text.len())].chars().count())
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

pub fn find_multiline_matches(
    text: &str,
    query: &str,
    options: SearchFileOptions,
) -> Result<Vec<MultilineMatch>, String> {
    let regex = build_search_regex(query, options)?;
    let starts = line_starts(text);
    let mut matches = Vec::new();
    for found in regex.find_iter(text) {
        if found.start() == found.end() {
            continue;
        }
        let (start_row, start_col) = byte_to_line_col(text, found.start(), &starts);
        let (end_row, end_col) = byte_to_line_col(text, found.end(), &starts);
        matches.push(MultilineMatch {
            start_row,
            start_col,
            end_row,
            end_col,
            matched: found.as_str().to_owned(),
        });
    }
    Ok(matches)
}

pub fn expand_capture_replacement(
    matched: &regex::Captures<'_>,
    replacement: &str,
) -> String {
    let mut output = String::new();
    let chars: Vec<char> = replacement.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '$' if index + 1 < chars.len() => {
                if chars[index + 1] == '$' {
                    output.push('$');
                    index += 2;
                } else if chars[index + 1] == '{' {
                    let mut end = index + 2;
                    let mut name = String::new();
                    while end < chars.len() && chars[end] != '}' {
                        name.push(chars[end]);
                        end += 1;
                    }
                    if end < chars.len() {
                        if let Ok(group) = name.parse::<usize>() {
                            if let Some(value) = matched.get(group) {
                                output.push_str(value.as_str());
                            }
                        } else if let Some(value) = matched.name(&name) {
                            output.push_str(value.as_str());
                        }
                        index = end + 1;
                    } else {
                        output.push('$');
                        index += 1;
                    }
                } else {
                    let mut end = index + 1;
                    while end < chars.len() && chars[end].is_ascii_digit() {
                        end += 1;
                    }
                    if end > index + 1 {
                        let name: String = chars[index + 1..end].iter().collect();
                        if let Ok(group) = name.parse::<usize>() {
                            if let Some(value) = matched.get(group) {
                                output.push_str(value.as_str());
                            }
                        }
                        index = end;
                    } else {
                        output.push('$');
                        index += 1;
                    }
                }
            }
            ch => {
                output.push(ch);
                index += 1;
            }
        }
    }
    output
}

pub fn replace_with_captures(
    text: &str,
    query: &str,
    replacement: &str,
    options: SearchFileOptions,
) -> Result<(String, usize), String> {
    let regex = build_search_regex(query, options)?;
    let mut output = String::with_capacity(text.len());
    let mut last = 0;
    let mut count = 0;
    for captures in regex.captures_iter(text) {
        let Some(found) = captures.get(0) else { continue };
        if found.start() == found.end() {
            continue;
        }
        output.push_str(&text[last..found.start()]);
        output.push_str(&expand_capture_replacement(&captures, replacement));
        last = found.end();
        count += 1;
    }
    output.push_str(&text[last..]);
    Ok((output, count))
}

// Indexing and symbols ------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedSymbol {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    pub container: String,
    pub row: usize,
    pub col: usize,
    pub depth: usize,
}

#[derive(Clone, Default)]
pub struct WorkspaceIndex {
    roots: Vec<PathBuf>,
    files: Vec<PathBuf>,
    stamps: HashMap<PathBuf, (Option<std::time::SystemTime>, u64)>,
    symbols: HashMap<PathBuf, Vec<IndexedSymbol>>,
    pub generation: u64,
}

impl WorkspaceIndex {
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn symbols_for(&self, path: &Path) -> &[IndexedSymbol] {
        self.symbols.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.values().map(Vec::len).sum()
    }

    pub fn rebuild(&mut self, roots: &[PathBuf], cancel: Option<&AtomicBool>) -> io::Result<()> {
        let mut workspace = Workspace::default();
        workspace.restore_roots(roots)?;
        let files = workspace.files_cancellable(cancel)?;
        self.files = files;
        self.roots = workspace.roots().to_vec();
        self.stamps.clear();
        self.symbols.clear();
        self.refresh(cancel)?;
        Ok(())
    }

    /// Refreshes only new or changed files, keeping unchanged symbol caches.
    pub fn refresh(&mut self, cancel: Option<&AtomicBool>) -> io::Result<bool> {
        if self.roots.is_empty() {
            return Ok(false);
        }
        let mut workspace = Workspace::default();
        workspace.restore_roots(&self.roots)?;
        let mut discovered = workspace.files_cancellable(cancel)?;
        discovered.sort();
        discovered.dedup();
        let discovered_set: HashSet<&PathBuf> = discovered.iter().collect();
        let previous: HashSet<PathBuf> = self.files.iter().cloned().collect();
        let removed: Vec<PathBuf> = previous
            .iter()
            .filter(|path| !discovered_set.contains(path))
            .cloned()
            .collect();
        for path in &removed {
            self.stamps.remove(path);
            self.symbols.remove(path);
        }
        let mut changed = !removed.is_empty() || discovered.len() != self.files.len();
        let mut added = 0usize;
        for path in &discovered {
            if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "index cancelled"));
            }
            if !previous.contains(path) {
                added += 1;
                changed = true;
            }
            let stamp = fs::metadata(path)
                .ok()
                .map(|metadata| (metadata.modified().ok(), metadata.len()));
            let previous_stamp = self.stamps.get(path).copied();
            if previous_stamp == stamp && self.symbols.contains_key(path) {
                continue;
            }
            self.stamps.insert(path.clone(), stamp.unwrap_or((None, 0)));
            self.symbols
                .insert(path.clone(), scan_file_symbols(path).unwrap_or_default());
            changed = true;
        }
        if changed {
            self.files = discovered;
            self.generation = self.generation.wrapping_add(1);
        }
        let _ = added;
        Ok(changed)
    }

    pub fn refresh_symbols_for(&mut self, path: &Path) -> bool {
        let stamp = fs::metadata(path)
            .ok()
            .map(|metadata| (metadata.modified().ok(), metadata.len()));
        if self.stamps.get(path).copied() == stamp && self.symbols.contains_key(path) {
            return false;
        }
        if !self.files.iter().any(|candidate| candidate == path) {
            return false;
        }
        self.stamps.insert(path.to_path_buf(), stamp.unwrap_or((None, 0)));
        self.symbols
            .insert(path.to_path_buf(), scan_file_symbols(path).unwrap_or_default());
        true
    }

    pub fn search_symbols(&mut self, query: &str, limit: usize) -> Vec<IndexedSymbol> {
        let query = query.trim().to_lowercase();
        let files = self.files.clone();
        for path in &files {
            self.refresh_symbols_for(path);
        }
        let mut results = Vec::new();
        for path in &files {
            if let Some(symbols) = self.symbols.get(path) {
                for symbol in symbols {
                    if query.is_empty() || symbol.name.to_lowercase().contains(&query) {
                        results.push(symbol.clone());
                        if results.len() >= limit {
                            return results;
                        }
                    }
                }
            }
        }
        results
    }
}

fn symbol_kind_keyword(word: &str) -> Option<&'static str> {
    Some(match word {
        "fn" | "def" | "function" => "function",
        "struct" | "class" | "interface" | "type" | "enum" | "trait" | "impl" | "protocol"
        | "record" | "object" | "union" | "mod" | "module" | "namespace" => "type",
        "const" | "static" | "let" | "var" => "constant",
        _ => return None,
    })
}

fn symbol_name_after(line: &str, keyword: &str) -> Option<String> {
    let rest = line.split_once(keyword)?.1.trim_start();
    let rest = rest
        .trim_start_matches(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '@');
    let name: String = rest
        .chars()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_' || *ch == '-' || *ch == '.')
        .collect();
    (!name.is_empty()).then_some(name)
}

pub fn parse_symbols_in_text(path: &Path, text: &str) -> Vec<IndexedSymbol> {
    let mut symbols = Vec::new();
    let mut containers: Vec<(usize, String)> = Vec::new();
    for (row, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') && !trimmed.starts_with("#[")
        {
            continue;
        }
        let indent = line
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .map(|ch| if ch == '\t' { 4 } else { 1 })
            .sum::<usize>();
        while containers.last().is_some_and(|(level, _)| indent <= *level) {
            containers.pop();
        }
        let words: Vec<&str> = trimmed
            .trim_start_matches("pub ")
            .trim_start_matches("async ")
            .trim_start_matches("export ")
            .trim_start_matches("default ")
            .trim_start_matches("static ")
            .split(|ch: char| ch.is_whitespace() || ch == '(' || ch == '<' || ch == ':')
            .collect();
        let mut kind = None;
        let mut name = None;
        let mut keyword_index = 0;
        for (index, word) in words.iter().enumerate() {
            let word = word.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '_');
            if let Some(found_kind) = symbol_kind_keyword(word) {
                kind = Some(found_kind);
                keyword_index = index;
                name = symbol_name_after(trimmed, word);
                if name.is_some() {
                    break;
                }
            }
        }
        let (Some(kind), Some(name)) = (kind, name) else {
            continue;
        };
        if matches!(kind, "constant")
            && !(trimmed.contains("=>") || trimmed.contains("= function") || trimmed.contains("= ("))
        {
            continue;
        }
        let col = line.find(&name).map(|byte| line[..byte].chars().count()).unwrap_or(indent);
        let container = containers.last().map(|(_, name)| name.clone()).unwrap_or_default();
        let depth = containers.len();
        let symbol = IndexedSymbol {
            path: path.to_path_buf(),
            name: name.clone(),
            kind: kind.to_owned(),
            container,
            row,
            col,
            depth,
        };
        symbols.push(symbol);
        if trimmed.ends_with('{') || trimmed.ends_with(':') || trimmed.contains("=> {") {
            containers.push((indent, name));
        }
        let _ = keyword_index;
    }
    symbols
}

pub fn scan_file_symbols(path: &Path) -> io::Result<Vec<IndexedSymbol>> {
    const MAX_SYMBOL_FILE_BYTES: u64 = 1024 * 1024;
    if fs::metadata(path)?.len() > MAX_SYMBOL_FILE_BYTES {
        return Ok(Vec::new());
    }
    let contents = match fs::read_to_string(path) {
        Ok(contents) if !contents.contains('\0') => contents,
        Ok(_) => return Ok(Vec::new()),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(parse_symbols_in_text(path, &contents))
}

pub fn workspace_symbol_search(
    roots: &[PathBuf],
    query: &str,
    cancel: Option<&AtomicBool>,
) -> io::Result<Vec<IndexedSymbol>> {
    let mut workspace = Workspace::default();
    workspace.restore_roots(roots)?;
    let mut results = Vec::new();
    for path in workspace.files_cancellable(cancel)? {
        if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
        }
        for symbol in scan_file_symbols(&path).unwrap_or_default() {
            if query.trim().is_empty()
                || symbol
                    .name
                    .to_lowercase()
                    .contains(&query.trim().to_lowercase())
            {
                results.push(symbol);
                if results.len() >= 500 {
                    return Ok(results);
                }
            }
        }
    }
    Ok(results)
}

// Workspace health and templates -------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HealthIssue {
    pub severity: &'static str,
    pub message: String,
}

pub fn workspace_health(roots: &[PathBuf]) -> Vec<HealthIssue> {
    let mut issues = Vec::new();
    if roots.is_empty() {
        issues.push(HealthIssue {
            severity: "error",
            message: "No workspace folder is open".to_owned(),
        });
        return issues;
    }
    for root in roots {
        if !root.is_dir() {
            issues.push(HealthIssue {
                severity: "error",
                message: format!("Workspace folder is missing: {}", root.display()),
            });
            continue;
        }
        let has_marker = ["Cargo.toml", "package.json", "pyproject.toml", "go.mod", "README.md"]
            .iter()
            .any(|name| root.join(name).is_file());
        if !has_marker {
            issues.push(HealthIssue {
                severity: "info",
                message: format!("No project marker or README found in {}", root.display()),
            });
        }
        for ignored in [".git", "target", "node_modules", ".venv", ".nova"] {
            let path = root.join(ignored);
            if path.is_dir() {
                let name = ignored;
                issues.push(HealthIssue {
                    severity: "info",
                    message: format!("{name} is excluded from search in {}", root.display()),
                });
            }
        }
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with('\u{fffd}') || name.contains('\u{fffd}') {
                    issues.push(HealthIssue {
                        severity: "warning",
                        message: format!("Non-UTF-8 path name in {}", root.display()),
                    });
                }
            }
        }
    }
    if issues.iter().all(|issue| issue.severity == "info") {
        issues.insert(0, HealthIssue {
            severity: "ok",
            message: format!("Workspace looks healthy ({} folder(s))", roots.len()),
        });
    }
    issues
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceTemplate {
    Empty,
    RustBinary,
    PythonPackage,
    NodePackage,
    WebApp,
}

impl WorkspaceTemplate {
    pub const ALL: [Self; 5] = [
        Self::Empty,
        Self::RustBinary,
        Self::PythonPackage,
        Self::NodePackage,
        Self::WebApp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Empty => "Empty folder with .nova workspace settings",
            Self::RustBinary => "Rust binary (Cargo)",
            Self::PythonPackage => "Python package",
            Self::NodePackage => "Node/TypeScript package",
            Self::WebApp => "Static web app",
        }
    }
}

pub fn create_template(
    root: &Path,
    template: WorkspaceTemplate,
    project_name: &str,
) -> io::Result<()> {
    if root.exists() && fs::read_dir(root)?.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "template destination must be empty or new",
        ));
    }
    fs::create_dir_all(root)?;
    let name = if project_name.trim().is_empty() {
        root.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".to_owned())
    } else {
        project_name.trim().to_owned()
    };
    match template {
        WorkspaceTemplate::Empty => {
            fs::write(root.join("README.md"), format!("# {name}\n"))?;
        }
        WorkspaceTemplate::RustBinary => {
            let crate_name = name
                .chars()
                .map(|ch| if ch.is_alphanumeric() || ch == '_' || ch == '-' { ch } else { '-' })
                .collect::<String>()
                .to_lowercase();
            fs::write(
                root.join("Cargo.toml"),
                format!(
                    "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"
                ),
            )?;
            fs::create_dir_all(root.join("src"))?;
            fs::write(
                root.join("src").join("main.rs"),
                "fn main() {\n    println!(\"Hello from {name}\");\n}\n",
            )?;
            fs::write(root.join(".gitignore"), "/target\n")?;
            fs::write(root.join("README.md"), format!("# {name}\n\nRun with `cargo run`.\n"))?;
        }
        WorkspaceTemplate::PythonPackage => {
            let module = name
                .chars()
                .map(|ch| if ch.is_alphanumeric() || ch == '_' { ch } else { '_' })
                .collect::<String>()
                .to_lowercase();
            fs::create_dir_all(root.join(&module))?;
            fs::write(root.join(&module).join("__init__.py"), "")?;
            fs::write(
                root.join(&module).join("__main__.py"),
                format!("def main() -> None:\n    print(\"Hello from {name}\")\n\n\nif __name__ == \"__main__\":\n    main()\n"),
            )?;
            fs::write(
                root.join("pyproject.toml"),
                format!("[project]\nname = \"{module}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.10\"\n"),
            )?;
            fs::write(root.join("README.md"), format!("# {name}\n\nRun with `python -m {module}`.\n"))?;
        }
        WorkspaceTemplate::NodePackage => {
            fs::write(
                root.join("package.json"),
                format!(
                    "{{\n  \"name\": \"{}\",\n  \"version\": \"0.1.0\",\n  \"private\": true,\n  \"scripts\": {{\n    \"start\": \"node src/index.js\",\n    \"test\": \"node --test\"\n  }}\n}}\n",
                    name.to_lowercase().replace(' ', "-")
                ),
            )?;
            fs::create_dir_all(root.join("src"))?;
            fs::write(
                root.join("src").join("index.js"),
                format!("console.log(\"Hello from {name}\");\n"),
            )?;
            fs::write(root.join(".gitignore"), "node_modules\n")?;
            fs::write(root.join("README.md"), format!("# {name}\n"))?;
        }
        WorkspaceTemplate::WebApp => {
            fs::write(
                root.join("index.html"),
                format!(
                    "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>{name}</title>\n  <link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n  <main>\n    <h1>{name}</h1>\n    <p>Ready to build.</p>\n  </main>\n  <script src=\"app.js\"></script>\n</body>\n</html>\n"
                ),
            )?;
            fs::write(
                root.join("style.css"),
                "body { font-family: system-ui, sans-serif; margin: 2rem; }\n",
            )?;
            fs::write(
                root.join("app.js"),
                "console.log(\"Web app started\");\n",
            )?;
            fs::write(root.join("README.md"), format!("# {name}\n\nOpen `index.html` in a browser.\n"))?;
        }
    }
    let nova = root.join(".nova");
    fs::create_dir_all(&nova)?;
    if !nova.join("settings.json").exists() {
        fs::write(nova.join("settings.json"), "{}\n")?;
    }
    Ok(())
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

}
