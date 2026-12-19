use super::*;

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

