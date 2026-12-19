use super::*;

pub(crate) fn stage_path(repo: &Path, path: &str) -> Result<OpResult, String> {
    validate_relative(path)?;
    run_git(repo, &["add", "-A", "--", path])?;
    Ok(OpResult::ok(format!("Staged {path}")))
}

pub(crate) fn unstage_path(repo: &Path, path: &str) -> Result<OpResult, String> {
    validate_relative(path)?;
    let has_head = resolve_commit(repo, "HEAD").is_ok();
    if has_head {
        run_git(repo, &["reset", "-q", "HEAD", "--", path])?;
    } else {
        run_git(repo, &["rm", "--cached", "-q", "--ignore-unmatch", "--", path])?;
    }
    Ok(OpResult::ok(format!("Unstaged {path}")))
}

pub(crate) fn discard_path(repo: &Path, path: &str) -> Result<OpResult, String> {
    validate_relative(path)?;
    let status = repo_status(repo)?;
    let Some(entry) = status.entries.iter().find(|entry| entry.path == path) else {
        return Err(format!("{path} has no changes to discard"));
    };
    let old_oid = status.oid.clone();
    let undo = old_oid
        .as_ref()
        .map(|oid| format!("Discarded changes to {path}; recover staged/committed data with git checkout {oid} -- \"{path}\""));
    if entry.is_untracked() {
        let target = safe_repo_path(repo, path)?;
        fs::remove_file(&target).map_err(|error| format!("Discard failed: {error}"))?;
        return Ok(OpResult::ok(format!("Discarded untracked {path}")).maybe_undo(
            format!("Untracked file {path} was permanently deleted; it cannot be recovered from Git"),
        ));
    }
    let mut paths = vec![path.to_owned()];
    if let Some(original) = &entry.original {
        paths.push(original.clone());
    }
    let mut args = vec!["restore", "--source=HEAD", "--staged", "--worktree", "--"];
    args.extend(paths.iter().map(String::as_str));
    run_git(repo, &args)?;
    Ok(OpResult::ok(format!("Discarded changes to {path}"))
        .maybe_undo(undo.unwrap_or_else(|| format!("Restore {path} with git restore {path}"))))
}

pub(crate) trait OpResultExt {
    fn maybe_undo(self, hint: String) -> Self;
}

impl OpResultExt for OpResult {
    fn maybe_undo(mut self, hint: String) -> Self {
        self.undo_hint = Some(hint);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffLineKind {
    Context,
    Addition,
    Removal,
    NoNewline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
    pub old_number: Option<u32>,
    pub new_number: Option<u32>,
    pub old_cursor: u32,
    pub new_cursor: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    pub lines: Vec<DiffLine>,
}

impl DiffHunk {
    pub fn selectable_lines(&self) -> Vec<usize> {
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                matches!(line.kind, DiffLineKind::Addition | DiffLineKind::Removal)
            })
            .map(|(index, _)| index)
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileDiff {
    pub path: String,
    pub header: Vec<String>,
    pub hunks: Vec<DiffHunk>,
    pub raw: String,
    pub binary: bool,
    pub untracked: bool,
}

impl FileDiff {
    pub fn changed_line_count(&self) -> usize {
        self.hunks
            .iter()
            .map(|hunk| hunk.selectable_lines().len())
            .sum()
    }
}

pub(crate) fn parse_hunk_range(text: &str) -> (u32, u32) {
    let mut parts = text.split(',');
    let start = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let count = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    (start, count)
}

pub(crate) fn parse_unified_diff(path: &str, raw: &str, untracked: bool) -> FileDiff {
    let mut diff = FileDiff {
        path: path.to_owned(),
        raw: raw.to_owned(),
        untracked,
        ..FileDiff::default()
    };
    let mut current: Option<DiffHunk> = None;
    let mut old_cursor = 0u32;
    let mut new_cursor = 0u32;
    for line in raw.split('\n') {
        if let Some((old, new)) = parse_hunk_header(line) {
            if let Some(hunk) = current.take() {
                diff.hunks.push(hunk);
            }
            old_cursor = old.0;
            new_cursor = new.0;
            current = Some(DiffHunk {
                header: line.to_owned(),
                old_start: old.0,
                old_count: old.1,
                new_start: new.0,
                new_count: new.1,
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(hunk) = current.as_mut() {
            let Some(prefix) = line.chars().next() else {
                continue;
            };
            let kind = match prefix {
                ' ' => DiffLineKind::Context,
                '+' => DiffLineKind::Addition,
                '-' => DiffLineKind::Removal,
                '\\' => DiffLineKind::NoNewline,
                _ => continue,
            };
            let text = if kind == DiffLineKind::NoNewline {
                line.to_owned()
            } else {
                line[1..].to_owned()
            };
            let (old_number, new_number, old_pos, new_pos) = match kind {
                DiffLineKind::Context => {
                    let result = (Some(old_cursor), Some(new_cursor), old_cursor, new_cursor);
                    old_cursor += 1;
                    new_cursor += 1;
                    result
                }
                DiffLineKind::Removal => {
                    let result = (Some(old_cursor), None, old_cursor, new_cursor);
                    old_cursor += 1;
                    result
                }
                DiffLineKind::Addition => {
                    let result = (None, Some(new_cursor), old_cursor, new_cursor);
                    new_cursor += 1;
                    result
                }
                DiffLineKind::NoNewline => (
                    hunk.lines.last().and_then(|line| line.old_number),
                    hunk.lines.last().and_then(|line| line.new_number),
                    old_cursor,
                    new_cursor,
                ),
            };
            hunk.lines.push(DiffLine {
                kind,
                text,
                old_number,
                new_number,
                old_cursor: old_pos,
                new_cursor: new_pos,
            });
        } else if !line.starts_with("Binary files")
            && !line.starts_with("GIT binary patch")
            && !line.is_empty()
        {
            diff.header.push(line.to_owned());
        }
        if line.starts_with("Binary files") || line.starts_with("GIT binary patch") {
            diff.binary = true;
        }
    }
    if let Some(hunk) = current {
        diff.hunks.push(hunk);
    }
    if raw.contains("Binary files") || raw.contains("GIT binary patch") {
        diff.binary = true;
    }
    diff
}

pub(crate) fn parse_hunk_header(line: &str) -> Option<((u32, u32), (u32, u32))> {
    let rest = line.strip_prefix("@@ -")?;
    let mut parts = rest.split(' ');
    let old = parts.next()?;
    let new = parts.next()?.strip_prefix('+')?;
    Some((parse_hunk_range(old), parse_hunk_range(new)))
}

pub(crate) fn file_diff(repo: &Path, path: &str, staged: bool) -> Result<FileDiff, String> {
    validate_relative(path)?;
    if !staged {
        let status = repo_status(repo)?;
        if let Some(entry) = status
            .entries
            .iter()
            .find(|entry| entry.path == path && entry.is_untracked())
        {
            let _ = entry;
            return untracked_diff(repo, path);
        }
    }
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-renames"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(path);
    let bytes = run_git(repo, &args)?;
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    Ok(parse_unified_diff(path, &raw, false))
}

pub(crate) fn untracked_diff(repo: &Path, path: &str) -> Result<FileDiff, String> {
    let target = safe_repo_path(repo, path)?;
    let bytes = fs::read(&target).map_err(|error| format!("Cannot read {path}: {error}"))?;
    if bytes.contains(&0) {
        let raw = format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\nBinary files /dev/null and b/{path} differ\n"
        );
        return Ok(parse_unified_diff(path, &raw, true));
    }
    let output = run_git_raw(repo, &["diff", "--no-index", "--", "/dev/null", path])?;
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(format!("Git diff failed: {}", failure_detail(&output)));
    }
    let raw = String::from_utf8_lossy(&output.stdout).into_owned();
    let raw = raw.lines().filter(|line| !line.starts_with("warning:")).collect::<Vec<_>>().join("\n");
    Ok(parse_unified_diff(path, &raw, true))
}

pub(crate) fn build_selected_patch(
    diff: &FileDiff,
    selections: &[(usize, Vec<usize>)],
) -> Result<String, String> {
    if diff.binary {
        return Err("Binary diffs cannot be applied line by line".into());
    }
    let mut patch = String::new();
    for header in &diff.header {
        if header.starts_with("@@") {
            continue;
        }
        patch.push_str(header);
        patch.push('\n');
    }
    let mut wrote_hunk = false;
    for (hunk_index, selected) in selections {
        let Some(hunk) = diff.hunks.get(*hunk_index) else {
            return Err("Diff hunk no longer exists; refresh the diff".into());
        };
        let selected: HashSet<usize> = selected.iter().copied().collect();
        let mut cursor = 0usize;
        while cursor < hunk.lines.len() {
            let line = &hunk.lines[cursor];
            let selectable = matches!(
                line.kind,
                DiffLineKind::Addition | DiffLineKind::Removal
            );
            if !selectable || !selected.contains(&cursor) {
                cursor += 1;
                continue;
            }
            let mut group = Vec::new();
            while cursor < hunk.lines.len() {
                let line = &hunk.lines[cursor];
                if matches!(line.kind, DiffLineKind::Addition | DiffLineKind::Removal)
                    && selected.contains(&cursor)
                {
                    group.push(line);
                    cursor += 1;
                } else {
                    break;
                }
            }
            if cursor < hunk.lines.len()
                && hunk.lines[cursor].kind == DiffLineKind::NoNewline
            {
                group.push(&hunk.lines[cursor]);
                cursor += 1;
            }
            let old_count = group
                .iter()
                .filter(|line| line.kind == DiffLineKind::Removal)
                .count() as u32;
            let new_count = group
                .iter()
                .filter(|line| line.kind == DiffLineKind::Addition)
                .count() as u32;
            let first = group[0];
            let old_start = if old_count == 0 {
                first.old_cursor.saturating_sub(1)
            } else {
                group
                    .iter()
                    .find(|line| line.kind == DiffLineKind::Removal)
                    .and_then(|line| line.old_number)
                    .unwrap_or(first.old_cursor)
            };
            let new_start = if new_count == 0 {
                first.new_cursor.saturating_sub(1)
            } else {
                group
                    .iter()
                    .find(|line| line.kind == DiffLineKind::Addition)
                    .and_then(|line| line.new_number)
                    .unwrap_or(first.new_cursor)
            };
            patch.push_str(&format!(
                "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
            ));
            for line in group {
                match line.kind {
                    DiffLineKind::Addition => {
                        patch.push('+');
                        patch.push_str(&line.text);
                        patch.push('\n');
                    }
                    DiffLineKind::Removal => {
                        patch.push('-');
                        patch.push_str(&line.text);
                        patch.push('\n');
                    }
                    DiffLineKind::NoNewline => {
                        patch.push_str(&line.text);
                        patch.push('\n');
                    }
                    DiffLineKind::Context => {}
                }
            }
            wrote_hunk = true;
        }
    }
    if !wrote_hunk {
        return Err("Select at least one changed line".into());
    }
    Ok(patch)
}

pub(crate) fn apply_patch(
    repo: &Path,
    patch: &str,
    cached: bool,
    reverse: bool,
) -> Result<(), String> {
    let mut args = vec!["apply", "--unidiff-zero", "--recount", "--whitespace=nowarn"];
    if cached {
        args.push("--cached");
    }
    if reverse {
        args.push("--reverse");
    }
    args.push("-");
    let output = run_git_input(repo, &args, patch.as_bytes())?;
    if !output.status.success() {
        return Err(format!("Git could not apply patch: {}", failure_detail(&output)));
    }
    Ok(())
}

pub(crate) fn stage_hunk(
    repo: &Path,
    path: &str,
    hunk_index: usize,
) -> Result<OpResult, String> {
    let diff = file_diff(repo, path, false)?;
    let hunk = diff
        .hunks
        .get(hunk_index)
        .ok_or("The selected hunk is no longer available")?;
    let selected = hunk.selectable_lines();
    let patch = build_selected_patch(&diff, &[(hunk_index, selected)])?;
    apply_patch(repo, &patch, true, false)?;
    Ok(OpResult::ok(format!("Staged hunk {hunk_index} of {path}")))
}

pub(crate) fn stage_lines(
    repo: &Path,
    path: &str,
    selections: &[(usize, Vec<usize>)],
) -> Result<OpResult, String> {
    let diff = file_diff(repo, path, false)?;
    let patch = build_selected_patch(&diff, selections)?;
    apply_patch(repo, &patch, true, false)?;
    let count: usize = selections.iter().map(|(_, lines)| lines.len()).sum();
    Ok(OpResult::ok(format!("Staged {count} selected line(s) in {path}")))
}

pub(crate) fn unstage_hunk(
    repo: &Path,
    path: &str,
    hunk_index: usize,
) -> Result<OpResult, String> {
    let diff = file_diff(repo, path, true)?;
    let hunk = diff
        .hunks
        .get(hunk_index)
        .ok_or("The selected staged hunk is no longer available")?;
    let selected = hunk.selectable_lines();
    let patch = build_selected_patch(&diff, &[(hunk_index, selected)])?;
    apply_patch(repo, &patch, true, true)?;
    Ok(OpResult::ok(format!("Unstaged hunk {hunk_index} of {path}")))
}

pub(crate) fn unstage_lines(
    repo: &Path,
    path: &str,
    selections: &[(usize, Vec<usize>)],
) -> Result<OpResult, String> {
    let diff = file_diff(repo, path, true)?;
    let patch = build_selected_patch(&diff, selections)?;
    apply_patch(repo, &patch, true, true)?;
    Ok(OpResult::ok(format!(
        "Unstaged selected lines in {path}"
    )))
}

pub(crate) fn discard_hunk(
    repo: &Path,
    path: &str,
    hunk_index: usize,
) -> Result<OpResult, String> {
    let diff = file_diff(repo, path, false)?;
    let hunk = diff
        .hunks
        .get(hunk_index)
        .ok_or("The selected hunk is no longer available")?;
    let patch = build_selected_patch(&diff, &[(hunk_index, hunk.selectable_lines())])?;
    apply_patch(repo, &patch, false, true)?;
    Ok(OpResult::ok(format!("Discarded hunk {hunk_index} of {path}")))
}

pub(crate) fn discard_lines(
    repo: &Path,
    path: &str,
    selections: &[(usize, Vec<usize>)],
) -> Result<OpResult, String> {
    let diff = file_diff(repo, path, false)?;
    let patch = build_selected_patch(&diff, selections)?;
    apply_patch(repo, &patch, false, true)?;
    Ok(OpResult::ok(format!(
        "Discarded selected lines in {path}"
    )))
}
