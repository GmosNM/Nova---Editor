use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConflictChoice {
    Current,
    Incoming,
    Base,
    Both,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConflictBlock {
    pub start_line: usize,
    pub end_line: usize,
    pub current: Vec<String>,
    pub base: Vec<String>,
    pub incoming: Vec<String>,
    pub has_base: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ConflictDocument {
    pub path: String,
    pub lines: Vec<String>,
    pub blocks: Vec<ConflictBlock>,
}

pub(crate) fn parse_conflicts(path: &str, content: &str) -> ConflictDocument {
    let lines: Vec<String> = content.split_inclusive('\n').map(str::to_owned).collect();
    let mut blocks = Vec::new();
    let mut index = 0usize;
    while index < lines.len() {
        let trimmed = lines[index].trim_end_matches(['\r', '\n']);
        if !trimmed.starts_with("<<<<<<<") {
            index += 1;
            continue;
        }
        let start_line = index;
        let mut current = Vec::new();
        let mut base = Vec::new();
        let mut incoming = Vec::new();
        let mut has_base = false;
        let mut section = 0u8;
        index += 1;
        let mut closed = false;
        while index < lines.len() {
            let trimmed = lines[index].trim_end_matches(['\r', '\n']);
            if trimmed.starts_with("|||||||") && section == 0 {
                has_base = true;
                section = 1;
                index += 1;
                continue;
            }
            if trimmed == "=======" && (section == 0 || section == 1) {
                section = 2;
                index += 1;
                continue;
            }
            if trimmed.starts_with(">>>>>>>") && section == 2 {
                closed = true;
                index += 1;
                break;
            }
            match section {
                0 => current.push(lines[index].clone()),
                1 => base.push(lines[index].clone()),
                _ => incoming.push(lines[index].clone()),
            }
            index += 1;
        }
        if closed {
            blocks.push(ConflictBlock {
                start_line,
                end_line: index,
                current,
                base,
                incoming,
                has_base,
            });
        }
    }
    ConflictDocument {
        path: path.to_owned(),
        lines,
        blocks,
    }
}

pub(crate) fn ensure_newline(mut line: Vec<String>) -> Vec<String> {
    if let Some(last) = line.last_mut() {
        if !last.ends_with('\n') {
            last.push('\n');
        }
    }
    line
}

pub(crate) fn resolve_conflict_choice(
    content: &str,
    block_index: usize,
    choice: ConflictChoice,
) -> Result<String, String> {
    let document = parse_conflicts("", content);
    let Some(block) = document.blocks.get(block_index) else {
        return Err("Conflict block no longer exists".into());
    };
    let replacement: Vec<String> = match choice {
        ConflictChoice::Current => block.current.clone(),
        ConflictChoice::Incoming => block.incoming.clone(),
        ConflictChoice::Base => {
            if !block.has_base {
                return Err("This conflict has no common base section".into());
            }
            block.base.clone()
        }
        ConflictChoice::Both => {
            let mut both = block.current.clone();
            both.extend(block.incoming.iter().cloned());
            both
        }
    };
    let mut output = String::new();
    for (index, line) in document.lines.iter().enumerate() {
        if index == block.start_line {
            for line in ensure_newline(replacement.clone()) {
                output.push_str(&line);
            }
        }
        if index < block.start_line || index >= block.end_line {
            output.push_str(line);
        }
    }
    Ok(output)
}

pub(crate) fn resolve_conflict_file(
    repo: &Path,
    path: &str,
    block_index: usize,
    choice: ConflictChoice,
) -> Result<OpResult, String> {
    let target = safe_repo_path(repo, path)?;
    let bytes = fs::read(&target).map_err(|error| format!("Cannot read {path}: {error}"))?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Conflict file is too large for the merge editor".into());
    }
    let content = String::from_utf8_lossy(&bytes).into_owned();
    let resolved = resolve_conflict_choice(&content, block_index, choice)?;
    fs::write(&target, resolved.as_bytes()).map_err(|error| format!("Cannot write {path}: {error}"))?;
    Ok(OpResult::ok(format!(
        "Accepted {} for conflict in {path}",
        match choice {
            ConflictChoice::Current => "current",
            ConflictChoice::Incoming => "incoming",
            ConflictChoice::Base => "base",
            ConflictChoice::Both => "both",
        }
    )))
}

pub(crate) fn load_conflict_document(repo: &Path, path: &str) -> Result<ConflictDocument, String> {
    let target = safe_repo_path(repo, path)?;
    let bytes = fs::read(&target).map_err(|error| format!("Cannot read {path}: {error}"))?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Conflict file is too large for the merge editor".into());
    }
    let content = String::from_utf8_lossy(&bytes).into_owned();
    Ok(parse_conflicts(path, &content))
}

pub(crate) fn mark_conflict_resolved(repo: &Path, path: &str) -> Result<OpResult, String> {
    validate_relative(path)?;
    run_git(repo, &["add", "--", path])?;
    Ok(OpResult::ok(format!("Marked {path} as resolved")))
}
