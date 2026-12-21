use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    time::{Instant, UNIX_EPOCH},
};

// Indexing and symbols ------------------------------------------------------

const MAX_SYMBOL_FILE_BYTES: u64 = 1024 * 1024;
const MAX_REFERENCES_PER_FILE: usize = 4000;
pub const INDEX_CACHE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedSymbol {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    pub container: String,
    pub row: usize,
    pub col: usize,
    pub depth: usize,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub visibility: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedReference {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    pub container: String,
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedDiagnostic {
    pub path: PathBuf,
    pub row: usize,
    pub col: usize,
    pub end_col: usize,
    pub severity: String,
    pub code: String,
    pub message: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileIndexMetadata {
    pub language: String,
    pub bytes: u64,
    pub lines: usize,
    pub symbols: usize,
    pub references: usize,
    pub diagnostics: usize,
    #[serde(default)]
    pub skipped_reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexCacheStatus {
    pub cache_path: Option<PathBuf>,
    pub loaded_from_cache: bool,
    pub saved_to_cache: bool,
    pub cache_hits: usize,
    pub cache_misses: usize,
    pub added_files: usize,
    pub removed_files: usize,
    pub scanned_files: usize,
    pub refresh_ms: u64,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexRootStats {
    pub root: PathBuf,
    pub files: usize,
    pub symbols: usize,
    pub references: usize,
    pub diagnostics: usize,
    pub bytes: u64,
    pub skipped_files: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexHealth {
    pub files: usize,
    pub symbols: usize,
    pub references: usize,
    pub diagnostics: usize,
    pub bytes: u64,
    pub skipped_files: usize,
    pub roots: Vec<IndexRootStats>,
    pub status: IndexCacheStatus,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedFileIndex {
    pub symbols: Vec<IndexedSymbol>,
    pub references: Vec<IndexedReference>,
    pub diagnostics: Vec<IndexedDiagnostic>,
    pub metadata: FileIndexMetadata,
}

#[derive(Serialize, Deserialize)]
struct IndexCacheFile {
    version: u32,
    roots: Vec<PathBuf>,
    files: Vec<CachedIndexedFile>,
}

#[derive(Serialize, Deserialize)]
struct CachedIndexedFile {
    path: PathBuf,
    stamp_ms: Option<u64>,
    stamp_len: u64,
    #[serde(default)]
    symbols: Vec<IndexedSymbol>,
    #[serde(default)]
    references: Vec<IndexedReference>,
    #[serde(default)]
    diagnostics: Vec<IndexedDiagnostic>,
    #[serde(default)]
    metadata: FileIndexMetadata,
}

#[derive(Clone, Default)]
pub struct WorkspaceIndex {
    roots: Vec<PathBuf>,
    files: Vec<PathBuf>,
    stamps: HashMap<PathBuf, (Option<u64>, u64)>,
    symbols: HashMap<PathBuf, Vec<IndexedSymbol>>,
    references: HashMap<PathBuf, Vec<IndexedReference>>,
    diagnostics: HashMap<PathBuf, Vec<IndexedDiagnostic>>,
    metadata: HashMap<PathBuf, FileIndexMetadata>,
    cache: IndexCacheStatus,
    pub generation: u64,
}

pub fn workspace_index_cache_path(data_dir: &Path, roots: &[PathBuf]) -> PathBuf {
    let mut normalized: Vec<String> = roots
        .iter()
        .map(|root| {
            let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            canonical.to_string_lossy().to_ascii_lowercase()
        })
        .collect();
    normalized.sort();
    normalized.dedup();
    let mut hasher = DefaultHasher::new();
    INDEX_CACHE_VERSION.hash(&mut hasher);
    normalized.hash(&mut hasher);
    let hash = hasher.finish();
    data_dir
        .join("index-cache")
        .join(format!("{hash:016x}.json"))
}

fn stamp_from_metadata(metadata: &fs::Metadata) -> (Option<u64>, u64) {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64);
    (modified, metadata.len())
}

fn path_stamp(path: &Path) -> Option<(Option<u64>, u64)> {
    fs::metadata(path).ok().map(|metadata| stamp_from_metadata(&metadata))
}

fn canonical_root_set(roots: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let mut workspace = Workspace::default();
    workspace.restore_roots(roots)?;
    let mut normalized = workspace.roots().to_vec();
    normalized.sort();
    Ok(normalized)
}

impl WorkspaceIndex {
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    #[cfg(test)]
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    #[cfg(test)]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[cfg(test)]
    pub fn symbols_for(&self, path: &Path) -> &[IndexedSymbol] {
        self.symbols.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    #[cfg(test)]
    pub fn symbol_count(&self) -> usize {
        self.symbols.values().map(Vec::len).sum()
    }

    #[cfg(test)]
    pub fn set_roots_for_test(&mut self, roots: Vec<PathBuf>) {
        self.roots = roots;
    }

    pub fn references_for_path(&self, path: &Path) -> &[IndexedReference] {
        self.references.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn diagnostics_for_path(&self, path: &Path) -> &[IndexedDiagnostic] {
        self.diagnostics.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn metadata_for_path(&self, path: &Path) -> Option<&FileIndexMetadata> {
        self.metadata.get(path)
    }

    pub fn cache_status(&self) -> &IndexCacheStatus {
        &self.cache
    }

    pub fn note_cache_error(&mut self, message: String) {
        self.cache.last_error = Some(message);
    }

    pub fn health(&self) -> IndexHealth {
        let mut health = IndexHealth {
            files: self.files.len(),
            status: self.cache.clone(),
            roots: self
                .roots
                .iter()
                .map(|root| IndexRootStats {
                    root: root.clone(),
                    ..IndexRootStats::default()
                })
                .collect(),
            ..IndexHealth::default()
        };
        for path in &self.files {
            let metadata = self.metadata.get(path);
            health.symbols += self.symbols.get(path).map(Vec::len).unwrap_or(0);
            health.references += self.references.get(path).map(Vec::len).unwrap_or(0);
            health.diagnostics += self.diagnostics.get(path).map(Vec::len).unwrap_or(0);
            let bytes = metadata.map(|item| item.bytes).unwrap_or(0);
            let skipped = metadata
                .is_some_and(|item| item.skipped_reason.is_some());
            health.bytes += bytes;
            if skipped {
                health.skipped_files += 1;
            }
            if let Some(stats) = health
                .roots
                .iter_mut()
                .filter(|stats| path.starts_with(&stats.root))
                .max_by_key(|stats| stats.root.as_os_str().len())
            {
                stats.files += 1;
                stats.symbols += self.symbols.get(path).map(Vec::len).unwrap_or(0);
                stats.references += self.references.get(path).map(Vec::len).unwrap_or(0);
                stats.diagnostics += self.diagnostics.get(path).map(Vec::len).unwrap_or(0);
                stats.bytes += bytes;
                if skipped {
                    stats.skipped_files += 1;
                }
            }
        }
        health
    }

    fn clear_entries(&mut self) {
        self.files.clear();
        self.stamps.clear();
        self.symbols.clear();
        self.references.clear();
        self.diagnostics.clear();
        self.metadata.clear();
    }

    /// Full rebuild that ignores any cached symbols on disk.
    pub fn rebuild(&mut self, roots: &[PathBuf], cancel: Option<&AtomicBool>) -> io::Result<bool> {
        let mut workspace = Workspace::default();
        workspace.restore_roots(roots)?;
        self.roots = workspace.roots().to_vec();
        self.clear_entries();
        self.cache = IndexCacheStatus::default();
        self.refresh(cancel)
    }

    /// Loads a persisted cache for the same roots, then refreshes only changed files.
    pub fn rebuild_with_cache(
        &mut self,
        roots: &[PathBuf],
        data_dir: Option<&Path>,
        cancel: Option<&AtomicBool>,
    ) -> io::Result<bool> {
        let mut workspace = Workspace::default();
        workspace.restore_roots(roots)?;
        self.roots = workspace.roots().to_vec();
        self.clear_entries();
        self.cache = IndexCacheStatus::default();
        if let Some(data_dir) = data_dir
            && self.load_cache(data_dir, cancel)
        {
            return self.refresh(cancel);
        }
        self.refresh(cancel)
    }

    pub fn load_cache(&mut self, data_dir: &Path, cancel: Option<&AtomicBool>) -> bool {
        if self.roots.is_empty() {
            return false;
        }
        let path = workspace_index_cache_path(data_dir, &self.roots);
        self.cache.cache_path = Some(path.clone());
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
            Err(error) => {
                self.cache.last_error = Some(format!("Could not read index cache: {error}"));
                return false;
            }
        };
        let parsed: IndexCacheFile = match serde_json::from_slice(&bytes) {
            Ok(parsed) => parsed,
            Err(error) => {
                self.cache.last_error = Some(format!("Ignoring invalid index cache: {error}"));
                return false;
            }
        };
        if parsed.version != INDEX_CACHE_VERSION {
            self.cache.last_error = Some(format!(
                "Ignoring index cache from version {} (expected {})",
                parsed.version, INDEX_CACHE_VERSION
            ));
            return false;
        }
        let Ok(expected_roots) = canonical_root_set(&self.roots) else {
            return false;
        };
        let Ok(mut cached_roots) = canonical_root_set(&parsed.roots) else {
            return false;
        };
        cached_roots.sort();
        if cached_roots != expected_roots {
            self.cache.last_error = Some("Ignoring index cache for a different workspace".into());
            return false;
        }
        let root_set = expected_roots;
        let mut files = Vec::with_capacity(parsed.files.len());
        for entry in parsed.files {
            if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                self.clear_entries();
                self.cache.loaded_from_cache = false;
                self.cache.last_error = Some("Index cache load cancelled".into());
                return false;
            }
            if !root_set.iter().any(|root| entry.path.starts_with(root)) {
                continue;
            }
            files.push(entry.path.clone());
            self.stamps
                .insert(entry.path.clone(), (entry.stamp_ms, entry.stamp_len));
            self.symbols.insert(entry.path.clone(), entry.symbols);
            self.references.insert(entry.path.clone(), entry.references);
            self.diagnostics.insert(entry.path.clone(), entry.diagnostics);
            self.metadata.insert(entry.path.clone(), entry.metadata);
        }
        files.sort();
        files.dedup();
        self.files = files;
        self.cache.loaded_from_cache = true;
        self.cache.last_error = None;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    pub fn save_cache(&mut self, data_dir: &Path) -> io::Result<PathBuf> {
        let mut roots = self.roots.clone();
        roots.sort();
        let path = workspace_index_cache_path(data_dir, &self.roots);
        let cache = IndexCacheFile {
            version: INDEX_CACHE_VERSION,
            roots,
            files: self
                .files
                .iter()
                .map(|path| {
                    let (stamp_ms, stamp_len) =
                        self.stamps.get(path).copied().unwrap_or((None, 0));
                    CachedIndexedFile {
                        path: path.clone(),
                        stamp_ms,
                        stamp_len,
                        symbols: self.symbols.get(path).cloned().unwrap_or_default(),
                        references: self.references.get(path).cloned().unwrap_or_default(),
                        diagnostics: self.diagnostics.get(path).cloned().unwrap_or_default(),
                        metadata: self.metadata.get(path).cloned().unwrap_or_default(),
                    }
                })
                .collect(),
        };
        let bytes = serde_json::to_vec(&cache)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, bytes)?;
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        if let Err(error) = fs::rename(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        self.cache.cache_path = Some(path.clone());
        self.cache.saved_to_cache = true;
        self.cache.last_error = None;
        Ok(path)
    }

    pub fn invalidate_cache(&mut self, data_dir: &Path) -> io::Result<bool> {
        let path = workspace_index_cache_path(data_dir, &self.roots);
        let removed = match fs::remove_file(&path) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        self.cache.cache_path = Some(path);
        self.cache.loaded_from_cache = false;
        self.cache.saved_to_cache = false;
        self.cache.last_error = None;
        Ok(removed)
    }

    pub fn invalidate_path(&mut self, path: &Path) -> bool {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let mut invalidated = false;
        for candidate in [path.to_path_buf(), canonical] {
            if self.stamps.remove(&candidate).is_some() {
                invalidated = true;
            }
        }
        invalidated
    }

    /// Refreshes only new or changed files, keeping unchanged cached entries.
    pub fn refresh(&mut self, cancel: Option<&AtomicBool>) -> io::Result<bool> {
        if self.roots.is_empty() {
            return Ok(false);
        }
        let started = Instant::now();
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
        let removed_count = removed.len();
        for path in &removed {
            self.stamps.remove(path);
            self.symbols.remove(path);
            self.references.remove(path);
            self.diagnostics.remove(path);
            self.metadata.remove(path);
        }
        let mut changed = removed_count > 0 || discovered.len() != self.files.len();
        let mut added = 0usize;
        let mut hits = 0usize;
        let mut misses = 0usize;
        let mut scanned = 0usize;
        for path in &discovered {
            if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "index cancelled"));
            }
            if !previous.contains(path) {
                added += 1;
                changed = true;
            }
            let stamp = path_stamp(path);
            let previous_stamp = self.stamps.get(path).copied();
            let cached_entry = self.symbols.contains_key(path)
                && self.references.contains_key(path)
                && self.diagnostics.contains_key(path)
                && self.metadata.contains_key(path);
            if previous_stamp == stamp && stamp.is_some() && cached_entry {
                hits += 1;
                continue;
            }
            misses += 1;
            scanned += 1;
            self.stamps.insert(path.clone(), stamp.unwrap_or((None, 0)));
            let parsed = scan_file_index(path).unwrap_or_default();
            self.symbols.insert(path.clone(), parsed.symbols);
            self.references.insert(path.clone(), parsed.references);
            self.diagnostics.insert(path.clone(), parsed.diagnostics);
            self.metadata.insert(path.clone(), parsed.metadata);
            changed = true;
        }
        if changed {
            self.files = discovered;
            self.generation = self.generation.wrapping_add(1);
        }
        self.cache.cache_hits = hits;
        self.cache.cache_misses = misses;
        self.cache.added_files = added;
        self.cache.removed_files = removed_count;
        self.cache.scanned_files = scanned;
        self.cache.refresh_ms = started.elapsed().as_millis() as u64;
        Ok(changed)
    }

    pub fn refresh_symbols_for(&mut self, path: &Path) -> bool {
        let stamp = path_stamp(path);
        let cached_entry = self.symbols.contains_key(path)
            && self.references.contains_key(path)
            && self.diagnostics.contains_key(path)
            && self.metadata.contains_key(path);
        if self.stamps.get(path).copied() == stamp && stamp.is_some() && cached_entry {
            return false;
        }
        if !self.files.iter().any(|candidate| candidate == path) {
            return false;
        }
        self.stamps.insert(path.to_path_buf(), stamp.unwrap_or((None, 0)));
        let parsed = scan_file_index(path).unwrap_or_default();
        self.symbols.insert(path.to_path_buf(), parsed.symbols);
        self.references
            .insert(path.to_path_buf(), parsed.references);
        self.diagnostics
            .insert(path.to_path_buf(), parsed.diagnostics);
        self.metadata.insert(path.to_path_buf(), parsed.metadata);
        self.generation = self.generation.wrapping_add(1);
        true
    }

    pub fn search_symbols(&mut self, query: &str, limit: usize) -> Vec<IndexedSymbol> {
        let query = query.trim().to_lowercase();
        let mut results = Vec::new();
        if limit == 0 {
            return results;
        }
        for path in &self.files {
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

    pub fn references_for(&self, name: &str, limit: usize) -> Vec<IndexedReference> {
        let name = name.trim();
        let mut results = Vec::new();
        if name.is_empty() || limit == 0 {
            return results;
        }
        for path in &self.files {
            if let Some(references) = self.references.get(path) {
                for reference in references {
                    if reference.name == name {
                        results.push(reference.clone());
                        if results.len() >= limit {
                            return results;
                        }
                    }
                }
            }
        }
        results
    }

    pub fn diagnostics(&self, limit: usize) -> Vec<IndexedDiagnostic> {
        let mut results: Vec<IndexedDiagnostic> = self
            .files
            .iter()
            .filter_map(|path| self.diagnostics.get(path))
            .flatten()
            .cloned()
            .collect();
        results.sort_by(|left, right| {
            diagnostic_severity_rank(&left.severity)
                .cmp(&diagnostic_severity_rank(&right.severity))
                .then_with(|| left.path.cmp(&right.path))
                .then_with(|| left.row.cmp(&right.row))
                .then_with(|| left.col.cmp(&right.col))
        });
        results.truncate(limit);
        results
    }
}

fn diagnostic_severity_rank(severity: &str) -> u8 {
    match severity {
        "error" => 0,
        "warning" => 1,
        "info" => 2,
        _ => 3,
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

fn symbol_visibility(trimmed: &str) -> String {
    if trimmed.starts_with("pub(") {
        "restricted".to_owned()
    } else if trimmed.starts_with("pub ") {
        "public".to_owned()
    } else if trimmed.starts_with("export ") || trimmed.starts_with("export default ") {
        "exported".to_owned()
    } else if trimmed.starts_with('_') {
        "private".to_owned()
    } else {
        "default".to_owned()
    }
}

fn limit_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        text.chars().take(max.saturating_sub(1)).collect::<String>() + "…"
    }
}

pub fn detect_language_id(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "rs" => "rust",
        "py" | "pyi" => "python",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "ts" | "tsx" => "typescript",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "json" | "jsonc" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "md" | "markdown" => "markdown",
        "html" | "htm" => "html",
        "css" | "scss" | "less" => "css",
        "sql" => "sql",
        "sh" | "bash" | "zsh" => "bash",
        "ps1" | "psm1" => "powershell",
        "rb" => "ruby",
        "xml" | "svg" => "xml",
        _ => "plaintext",
    }
}

pub fn parse_symbols_in_text(path: &Path, text: &str) -> Vec<IndexedSymbol> {
    let mut symbols = Vec::new();
    let mut containers: Vec<(usize, String)> = Vec::new();
    for (row, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('#') && !trimmed.starts_with("#[")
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
        for word in &words {
            let word = word.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '_');
            if let Some(found_kind) = symbol_kind_keyword(word) {
                kind = Some(found_kind);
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
            && !(trimmed.contains("=>")
                || trimmed.contains("= function")
                || trimmed.contains("= ("))
        {
            continue;
        }
        let col = line
            .find(&name)
            .map(|byte| line[..byte].chars().count())
            .unwrap_or(indent);
        let container = containers
            .last()
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        let depth = containers.len();
        let symbol = IndexedSymbol {
            path: path.to_path_buf(),
            name: name.clone(),
            kind: kind.to_owned(),
            container,
            row,
            col,
            depth,
            signature: limit_chars(trimmed, 200),
            visibility: symbol_visibility(trimmed),
        };
        symbols.push(symbol);
        if trimmed.ends_with('{') || trimmed.ends_with(':') || trimmed.contains("=> {") {
            containers.push((indent, name));
        }
    }
    symbols
}

fn strip_line_comment<'a>(line: &'a str, path: &Path) -> &'a str {
    let language = detect_language_id(path);
    if matches!(language, "python" | "ruby" | "yaml" | "toml" | "bash" | "powershell") {
        if let Some(index) = line.find('#')
            && !line[index..].starts_with("#[")
        {
            return &line[..index];
        }
        return line;
    }
    if matches!(language, "plaintext" | "markdown" | "json") {
        return line;
    }
    if let Some(index) = line.find("//") {
        return &line[..index];
    }
    line
}

fn is_identifier_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_' || ch == '@'
}

fn is_identifier_continue(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '-'
}

fn is_reference_keyword(word: &str) -> bool {
    matches!(
        word,
        "as" | "async" | "await" | "break" | "case" | "catch" | "class" | "const" | "continue"
            | "def" | "default" | "do" | "else" | "enum" | "export" | "extends" | "false"
            | "final" | "finally" | "fn" | "for" | "from" | "func" | "function" | "if" | "impl"
            | "import" | "in" | "interface" | "internal" | "is" | "let" | "loop" | "match"
            | "mod" | "module" | "mut" | "namespace" | "new" | "nil" | "none" | "not" | "null"
            | "or" | "package" | "pass" | "private" | "protected" | "pub" | "public" | "return"
            | "self" | "static" | "struct" | "super" | "switch" | "this" | "throw" | "trait"
            | "true" | "try" | "type" | "typeof" | "union" | "unsafe" | "use" | "using" | "var"
            | "void" | "where" | "while" | "with" | "yield"
    )
}

fn collect_references(
    path: &Path,
    text: &str,
    symbols: &[IndexedSymbol],
) -> Vec<IndexedReference> {
    let language = detect_language_id(path);
    let mut declarations: HashSet<(usize, usize)> = HashSet::new();
    for symbol in symbols {
        declarations.insert((symbol.row, symbol.col));
    }
    let mut references = Vec::new();
    let mut containers: Vec<(usize, String)> = Vec::new();
    for (row, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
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
        for symbol in symbols.iter().filter(|symbol| symbol.row == row) {
            if trimmed.ends_with('{') || trimmed.ends_with(':') || trimmed.contains("=> {") {
                containers.push((indent, symbol.name.clone()));
            }
        }
        let code = strip_line_comment(line, path);
        if code.trim_start().starts_with("//") {
            continue;
        }
        let chars: Vec<(usize, char)> = code.char_indices().collect();
        let mut index = 0usize;
        while index < chars.len() {
            if references.len() >= MAX_REFERENCES_PER_FILE {
                break;
            }
            let (byte, ch) = chars[index];
            if ch == '"' || ch == '\'' || ch == '`' {
                let quote = ch;
                index += 1;
                while index < chars.len() {
                    let current = chars[index].1;
                    index += 1;
                    if current == '\\' {
                        index += 1;
                        continue;
                    }
                    if current == quote {
                        break;
                    }
                }
                continue;
            }
            if is_identifier_start(ch) {
                let start_byte = byte;
                let start_col = code[..byte].chars().count();
                let mut end = index + 1;
                while end < chars.len() && is_identifier_continue(chars[end].1) {
                    end += 1;
                }
                let word: String = chars[index..end].iter().map(|(_, ch)| *ch).collect();
                let previous = if index > 0 { Some(chars[index - 1].1) } else { None };
                let mut next_index = end;
                while next_index < chars.len() && chars[next_index].1.is_whitespace() {
                    next_index += 1;
                }
                let next = chars.get(next_index).map(|(_, ch)| *ch);
                index = end;
                if word.len() < 2
                    || is_reference_keyword(&word)
                    || declarations.contains(&(row, start_col))
                {
                    continue;
                }
                if matches!(language, "markdown" | "plaintext") {
                    continue;
                }
                let kind = if next == Some('(') {
                    "call"
                } else if previous == Some('.') {
                    "field"
                } else if word.chars().next().is_some_and(char::is_uppercase) {
                    "type"
                } else {
                    "identifier"
                };
                let container = containers
                    .last()
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default();
                references.push(IndexedReference {
                    path: path.to_path_buf(),
                    name: word,
                    kind: kind.to_owned(),
                    container,
                    row,
                    col: start_col,
                });
                let _ = start_byte;
                continue;
            }
            index += 1;
        }
    }
    references
}

fn collect_diagnostics(path: &Path, text: &str) -> Vec<IndexedDiagnostic> {
    let mut diagnostics = Vec::new();
    for (row, line) in text.lines().enumerate() {
        for (marker, severity) in [
            ("FIXME", "warning"),
            ("TODO", "info"),
            ("XXX", "info"),
            ("HACK", "info"),
        ] {
            if let Some(byte) = line.find(marker) {
                let col = line[..byte].chars().count();
                let end_col = col + marker.chars().count();
                diagnostics.push(IndexedDiagnostic {
                    path: path.to_path_buf(),
                    row,
                    col,
                    end_col,
                    severity: severity.to_owned(),
                    code: marker.to_owned(),
                    message: limit_chars(line.trim(), 180),
                    source: "index".to_owned(),
                });
                break;
            }
        }
    }
    diagnostics
}

pub fn parse_file_index(path: &Path, text: &str) -> ParsedFileIndex {
    let symbols = parse_symbols_in_text(path, text);
    let references = collect_references(path, text, &symbols);
    let diagnostics = collect_diagnostics(path, text);
    let metadata = FileIndexMetadata {
        language: detect_language_id(path).to_owned(),
        bytes: text.len() as u64,
        lines: text.lines().count(),
        symbols: symbols.len(),
        references: references.len(),
        diagnostics: diagnostics.len(),
        skipped_reason: None,
    };
    ParsedFileIndex {
        symbols,
        references,
        diagnostics,
        metadata,
    }
}

pub fn scan_file_index(path: &Path) -> io::Result<ParsedFileIndex> {
    let metadata = fs::metadata(path)?;
    let file_size = metadata.len();
    if file_size > MAX_SYMBOL_FILE_BYTES {
        return Ok(ParsedFileIndex {
            metadata: FileIndexMetadata {
                language: detect_language_id(path).to_owned(),
                bytes: file_size,
                skipped_reason: Some("file exceeds 1 MiB index limit".to_owned()),
                ..FileIndexMetadata::default()
            },
            ..ParsedFileIndex::default()
        });
    }
    let contents = match fs::read_to_string(path) {
        Ok(contents) if !contents.contains('\0') => contents,
        Ok(_) => {
            return Ok(ParsedFileIndex {
                metadata: FileIndexMetadata {
                    language: detect_language_id(path).to_owned(),
                    bytes: file_size,
                    skipped_reason: Some("binary file".to_owned()),
                    ..FileIndexMetadata::default()
                },
                ..ParsedFileIndex::default()
            });
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            return Ok(ParsedFileIndex {
                metadata: FileIndexMetadata {
                    language: detect_language_id(path).to_owned(),
                    bytes: file_size,
                    skipped_reason: Some("non-UTF-8 file".to_owned()),
                    ..FileIndexMetadata::default()
                },
                ..ParsedFileIndex::default()
            });
        }
        Err(error) => return Err(error),
    };
    Ok(parse_file_index(path, &contents))
}

#[cfg(test)]
pub fn synthetic_index_for_test(roots: &[PathBuf], files: usize) -> WorkspaceIndex {
    let mut index = WorkspaceIndex::default();
    index.roots = roots.to_vec();
    index.files.reserve(files);
    index.symbols.reserve(files);
    index.references.reserve(files);
    index.diagnostics.reserve(files.saturating_div(1000));
    index.metadata.reserve(files);
    for number in 0..files {
        let root = roots.get(number % roots.len().max(1)).cloned().unwrap_or_default();
        let path = root
            .join(format!("folder-{}", number / 1000))
            .join(format!("file-{number}.rs"));
        index.files.push(path.clone());
        index.stamps.insert(path.clone(), (Some(number as u64), 256));
        index.symbols.insert(
            path.clone(),
            vec![
                IndexedSymbol {
                    path: path.clone(),
                    name: format!("Symbol{number}"),
                    kind: "function".to_owned(),
                    container: String::new(),
                    row: 0,
                    col: 3,
                    depth: 0,
                    signature: format!("fn Symbol{number}()"),
                    visibility: "default".to_owned(),
                },
                IndexedSymbol {
                    path: path.clone(),
                    name: format!("handler_{number}"),
                    kind: "function".to_owned(),
                    container: String::new(),
                    row: 4,
                    col: 3,
                    depth: 0,
                    signature: format!("fn handler_{number}()"),
                    visibility: "default".to_owned(),
                },
            ],
        );
        index.references.insert(
            path.clone(),
            vec![IndexedReference {
                path: path.clone(),
                name: format!("helper_{}", number % 100),
                kind: "call".to_owned(),
                container: String::new(),
                row: 2,
                col: 4,
            }],
        );
        if number < 1000 {
            index.diagnostics.insert(
                path.clone(),
                vec![IndexedDiagnostic {
                    path: path.clone(),
                    row: 1,
                    col: 0,
                    end_col: 4,
                    severity: "info".to_owned(),
                    code: "TODO".to_owned(),
                    message: "TODO: revisit".to_owned(),
                    source: "index".to_owned(),
                }],
            );
        }
        index.metadata.insert(
            path,
            FileIndexMetadata {
                language: "rust".to_owned(),
                bytes: 256,
                lines: 8,
                symbols: 2,
                references: 1,
                diagnostics: 0,
                skipped_reason: None,
            },
        );
    }
    index.generation = 1;
    index
}
