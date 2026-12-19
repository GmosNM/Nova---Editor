use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Write as _,
    os::windows::process::CommandExt,
    path::Component,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Default)]
pub(super) struct RepoEntry {
    pub status: String,
    pub path: String,
    pub original: Option<String>,
}

impl RepoEntry {
    pub fn is_conflicted(&self) -> bool {
        matches!(
            self.status.as_str(),
            "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU"
        )
    }

    pub fn is_staged(&self) -> bool {
        !self.is_conflicted()
            && self.status != "??"
            && self
                .status
                .as_bytes()
                .first()
                .is_some_and(|code| *code != b' ')
    }

    pub fn is_untracked(&self) -> bool {
        self.status == "??"
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct RepoStatus {
    pub root: PathBuf,
    pub name: String,
    pub branch: String,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: Option<usize>,
    pub behind: Option<usize>,
    pub operation: Option<String>,
    pub entries: Vec<RepoEntry>,
}

impl RepoStatus {
    pub fn conflicted_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_conflicted()).count()
    }

    pub fn staged_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_staged()).count()
    }

    pub fn dirty(&self) -> bool {
        !self.entries.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct OpResult {
    pub message: String,
    pub undo_hint: Option<String>,
    pub warning: bool,
}

impl OpResult {
    fn ok(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            undo_hint: None,
            warning: false,
        }
    }

    fn warn(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            undo_hint: None,
            warning: true,
        }
    }

    fn undo(mut self, hint: impl Into<String>) -> Self {
        self.undo_hint = Some(hint.into());
        self
    }
}

fn git_command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null());
    // `git stash push --include-untracked` fails to clean untracked files when
    // literal pathspecs are enabled globally.
    if !(args.first() == Some(&"stash") && args.get(1) == Some(&"push")) {
        command.arg("--literal-pathspecs");
    }
    command
        .arg("-c")
        .arg("core.quotepath=false")
        .arg("-c")
        .arg("color.ui=false")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .env("GIT_PAGER", "cat")
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("GIT_EDITOR", "true")
        .env("EDITOR", "true");
    command
}

pub(super) fn run_git_raw(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    git_command(root, args)
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))
}

pub(super) fn failure_detail(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    if detail.is_empty() {
        "no diagnostic output".into()
    } else {
        detail.to_owned()
    }
}

pub(super) fn run_git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = run_git_raw(root, args)?;
    if !output.status.success() {
        return Err(format!(
            "Git failed ({}): {}",
            output.status,
            failure_detail(&output)
        ));
    }
    Ok(output.stdout)
}

fn run_git_text(root: &Path, args: &[&str]) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&run_git(root, args)?).into_owned())
}

fn run_git_input(
    root: &Path,
    args: &[&str],
    input: &[u8],
) -> Result<std::process::Output, String> {
    let mut child = git_command(root, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start Git: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input)
            .map_err(|error| format!("Could not send patch to Git: {error}"))?;
    }
    child
        .wait_with_output()
        .map_err(|error| format!("Could not wait for Git: {error}"))
}

fn trim_output(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

fn validate_relative(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.contains('\0')
        || Path::new(path)
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!("Unsafe repository path: {path}"));
    }
    Ok(())
}

fn safe_repo_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    validate_relative(relative)?;
    let root = fs::canonicalize(root)
        .map_err(|error| format!("Cannot resolve repository: {error}"))?;
    let candidate = root.join(relative);
    if candidate.exists() {
        let canonical = fs::canonicalize(&candidate)
            .map_err(|error| format!("Cannot resolve {}: {error}", candidate.display()))?;
        if !canonical.starts_with(&root) {
            return Err(format!("Path escapes repository: {relative}"));
        }
        Ok(canonical)
    } else {
        let parent = candidate
            .parent()
            .ok_or_else(|| format!("Invalid path: {relative}"))?;
        let canonical_parent = fs::canonicalize(parent)
            .map_err(|error| format!("Cannot resolve {}: {error}", parent.display()))?;
        if !canonical_parent.starts_with(&root) {
            return Err(format!("Path escapes repository: {relative}"));
        }
        Ok(candidate)
    }
}

fn validate_ref_name(repo: &Path, kind: &str, name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.starts_with('-')
        || name.chars().any(|ch| ch.is_control())
        || name == "(detached)"
    {
        return Err(format!("Invalid {kind} name"));
    }
    let reference = format!("refs/{kind}/{name}");
    run_git(repo, &["check-ref-format", &reference])?;
    Ok(())
}

fn validate_branch(repo: &Path, name: &str) -> Result<(), String> {
    validate_ref_name(repo, "heads", name)
}

fn validate_tag(repo: &Path, name: &str) -> Result<(), String> {
    validate_ref_name(repo, "tags", name)
}

fn validate_remote(repo: &Path, remote: &str) -> Result<(), String> {
    if remote.is_empty()
        || remote.starts_with('-')
        || remote.chars().any(|ch| ch.is_control() || ch == ':')
    {
        return Err("Invalid remote name".into());
    }
    let reference = format!("refs/remotes/{remote}/placeholder");
    if run_git(repo, &["check-ref-format", &reference]).is_err() {
        return Err("Invalid remote name".into());
    }
    Ok(())
}

pub(super) fn resolve_commit(repo: &Path, revision: &str) -> Result<String, String> {
    let revision = revision.trim();
    if revision.is_empty()
        || revision.starts_with('-')
        || revision.chars().any(|ch| ch.is_control())
    {
        return Err("Invalid Git revision".into());
    }
    let spec = format!("{revision}^{{commit}}");
    let output = run_git_raw(repo, &["rev-parse", "--verify", "--quiet", &spec])?;
    if !output.status.success() {
        return Err(format!("Unknown commit or revision: {revision}"));
    }
    let oid = trim_output(&String::from_utf8_lossy(&output.stdout)).to_owned();
    if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("Git returned an invalid commit ID for {revision}"));
    }
    Ok(oid)
}

fn git_path(repo: &Path, name: &str) -> Option<PathBuf> {
    let output = run_git(repo, &["rev-parse", "--git-path", name]).ok()?;
    let text = String::from_utf8_lossy(&output);
    let path = PathBuf::from(trim_output(&text));
    Some(if path.is_absolute() {
        path
    } else {
        repo.join(path)
    })
}

pub(super) fn operation_state(repo: &Path) -> Option<String> {
    let checks = [
        ("rebase-merge", "REBASE"),
        ("rebase-apply", "REBASE"),
        ("MERGE_HEAD", "MERGE"),
        ("CHERRY_PICK_HEAD", "CHERRY_PICK"),
        ("REVERT_HEAD", "REVERT"),
        ("BISECT_LOG", "BISECT"),
    ];
    for (path, label) in checks {
        if git_path(repo, path).is_some_and(|path| path.exists()) {
            return Some(label.to_owned());
        }
    }
    None
}

pub(super) fn repository_root(workspace: &Path) -> Result<PathBuf, String> {
    let output = run_git(workspace, &["rev-parse", "--show-toplevel"])?;
    let text = String::from_utf8_lossy(&output);
    fs::canonicalize(trim_output(&text))
        .map_err(|error| format!("Cannot resolve Git repository: {error}"))
}

pub(super) fn parse_status_output(repo: &Path, bytes: &[u8]) -> Result<RepoStatus, String> {
    let mut status = RepoStatus {
        root: repo.to_path_buf(),
        name: repo
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| repo.display().to_string()),
        ..RepoStatus::default()
    };
    let mut records = bytes.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        if record.is_empty() {
            break;
        }
        if let Some(header) = record.strip_prefix(b"# ") {
            let header = String::from_utf8_lossy(header);
            if let Some(branch) = header.strip_prefix("branch.head ") {
                status.branch = branch.trim().to_owned();
            } else if let Some(oid) = header.strip_prefix("branch.oid ") {
                let oid = oid.trim();
                if oid != "(initial)"
                    && matches!(oid.len(), 40 | 64)
                    && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    status.oid = Some(oid.to_owned());
                }
            } else if let Some(upstream) = header.strip_prefix("branch.upstream ") {
                status.upstream = Some(upstream.trim().to_owned());
            } else if let Some(counts) = header.strip_prefix("branch.ab ") {
                let mut counts = counts.split_whitespace();
                if let (Some(ahead), Some(behind)) = (counts.next(), counts.next()) {
                    status.ahead = ahead
                        .strip_prefix('+')
                        .and_then(|value| value.parse().ok());
                    status.behind = behind
                        .strip_prefix('-')
                        .and_then(|value| value.parse().ok());
                }
            }
            continue;
        }
        let kind = record[0];
        if kind == b'!' {
            continue;
        }
        if kind == b'?' {
            if let Some(path) = record.strip_prefix(b"? ") {
                let path = String::from_utf8_lossy(path).into_owned();
                validate_relative(&path)?;
                status.entries.push(RepoEntry {
                    status: "??".into(),
                    path,
                    original: None,
                });
            }
            continue;
        }
        let fields = match kind {
            b'1' => 9,
            b'2' => 10,
            b'u' => 11,
            _ => continue,
        };
        let parts: Vec<_> = record.splitn(fields, |byte| *byte == b' ').collect();
        if parts.len() != fields || parts[1].len() != 2 {
            continue;
        }
        let codes: String = parts[1]
            .iter()
            .map(|byte| if *byte == b'.' { ' ' } else { *byte as char })
            .collect();
        let path = String::from_utf8_lossy(parts[fields - 1]).into_owned();
        validate_relative(&path)?;
        let original = if kind == b'2' {
            match records.next().filter(|value| !value.is_empty()) {
                Some(value) => {
                    let original = String::from_utf8_lossy(value).into_owned();
                    validate_relative(&original)?;
                    Some(original)
                }
                None => None,
            }
        } else {
            None
        };
        status.entries.push(RepoEntry {
            status: codes,
            path,
            original,
        });
    }
    if status.branch.is_empty() {
        status.branch = "(detached)".into();
    }
    Ok(status)
}

pub(super) fn repo_status(workspace: &Path) -> Result<RepoStatus, String> {
    let root = repository_root(workspace)?;
    let output = run_git(
        &root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    let mut status = parse_status_output(&root, &output)?;
    status.operation = operation_state(&root);
    Ok(status)
}

fn is_repo_path(path: &Path) -> bool {
    path.join(".git").exists()
}

pub(super) fn discover_repositories(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        let mut stack = vec![(canonical, 0usize)];
        while let Some((directory, depth)) = stack.pop() {
            if found.len() >= 256 {
                break;
            }
            if is_repo_path(&directory) {
                if seen.insert(directory.clone()) {
                    found.push(directory.clone());
                }
                // Keep scanning children for nested repositories only at shallow depth.
                if depth >= 2 {
                    continue;
                }
            }
            let Ok(entries) = fs::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if matches!(
                    name.as_str(),
                    ".git" | "node_modules" | "target" | ".venv" | ".nova" | "dist" | "build"
                ) {
                    continue;
                }
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    stack.push((entry.path(), depth + 1));
                }
            }
        }
    }
    found.sort();
    found
}

pub(super) fn list_remotes(repo: &Path) -> Result<Vec<String>, String> {
    let output = run_git_text(repo, &["remote"])?;
    Ok(output
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

pub(super) fn fetch(repo: &Path, remote: Option<&str>) -> Result<OpResult, String> {
    let mut args = vec!["fetch", "--prune"];
    if let Some(remote) = remote {
        validate_remote(repo, remote)?;
        args.push("--");
        args.push(remote);
    }
    run_git(repo, &args)?;
    Ok(OpResult::ok(remote.map_or_else(
        || "Fetched all remotes and pruned stale references".into(),
        |remote| format!("Fetched {remote} and pruned stale references"),
    )))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PullMode {
    Merge,
    Rebase,
    FastForwardOnly,
}

impl PullMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Merge => "Merge",
            Self::Rebase => "Rebase",
            Self::FastForwardOnly => "Fast-forward only",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Merge => "Merges the upstream branch into the current branch and may create a merge commit.",
            Self::Rebase => "Replays local commits on top of the upstream branch for linear history.",
            Self::FastForwardOnly => "Updates only when the current branch can fast-forward; otherwise stops safely.",
        }
    }
}

pub(super) fn pull(repo: &Path, mode: PullMode) -> Result<OpResult, String> {
    if operation_state(repo).is_some() {
        return Err("Finish or abort the current Git operation before pulling".into());
    }
    let args: Vec<&str> = match mode {
        PullMode::Merge => vec!["pull", "--no-rebase", "--no-edit"],
        PullMode::Rebase => vec!["pull", "--rebase"],
        PullMode::FastForwardOnly => vec!["pull", "--ff-only", "--no-rebase"],
    };
    let output = run_git_raw(repo, &args)?;
    if output.status.success() {
        return Ok(OpResult::ok(format!("Pulled using {}", mode.label())));
    }
    let detail = failure_detail(&output);
    let status = repo_status(repo)?;
    let stopped = status.operation.is_some() || status.conflicted_count() > 0;
    if stopped {
        return Ok(OpResult::warn(format!(
            "Pull stopped with conflicts ({detail}). Resolve them in the merge editor."
        )));
    }
    Err(format!("Git pull failed: {detail}"))
}

fn current_branch(repo: &Path) -> Result<String, String> {
    let branch = trim_output(&run_git_text(
        repo,
        &["symbolic-ref", "--quiet", "--short", "HEAD"],
    )?)
    .to_owned();
    if branch.is_empty() || branch == "HEAD" {
        return Err("HEAD is detached; switch to a branch first".into());
    }
    validate_branch(repo, &branch)?;
    Ok(branch)
}

pub(super) fn push_current(
    repo: &Path,
    remote: Option<&str>,
    set_upstream: bool,
) -> Result<OpResult, String> {
    let branch = current_branch(repo)?;
    if resolve_commit(repo, &branch).is_err() {
        return Err("Create a commit before pushing".into());
    }
    let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
    let mut args = vec![
        "push",
        "--porcelain",
        "--no-force",
        "--no-mirror",
        "--no-follow-tags",
        "--recurse-submodules=no",
    ];
    if set_upstream {
        args.push("--set-upstream");
    }
    let target_remote;
    if set_upstream {
        target_remote = remote.unwrap_or("origin").to_owned();
        validate_remote(repo, &target_remote)?;
    } else if let Some(remote) = remote {
        validate_remote(repo, remote)?;
        target_remote = remote.to_owned();
    } else {
        target_remote = trim_output(&run_git_text(
            repo,
            &["config", "--get", &format!("branch.{branch}.remote")],
        )?)
        .to_owned();
        if target_remote.is_empty() {
            return Err("No upstream configured. Use Publish branch to set one.".into());
        }
    }
    args.push("--");
    args.push(&target_remote);
    args.push(&refspec);
    run_git(repo, &args)?;
    Ok(OpResult::ok(if set_upstream {
        format!("Published {branch} to {target_remote}/{branch}")
    } else {
        format!("Pushed {branch} to {target_remote}")
    }))
}

pub(super) fn existing_branches(repo: &Path) -> Result<Vec<String>, String> {
    let output = run_git_text(
        repo,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )?;
    let mut values: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|branch| !branch.is_empty())
        .map(str::to_owned)
        .collect();
    values.sort();
    values.dedup();
    Ok(values)
}

pub(super) fn validate_branch_for_ui(repo: &Path, branch: &str) -> Result<(), String> {
    validate_branch(repo, branch)
}

pub(super) fn stage_path(repo: &Path, path: &str) -> Result<OpResult, String> {
    validate_relative(path)?;
    run_git(repo, &["add", "-A", "--", path])?;
    Ok(OpResult::ok(format!("Staged {path}")))
}

pub(super) fn unstage_path(repo: &Path, path: &str) -> Result<OpResult, String> {
    validate_relative(path)?;
    let has_head = resolve_commit(repo, "HEAD").is_ok();
    if has_head {
        run_git(repo, &["reset", "-q", "HEAD", "--", path])?;
    } else {
        run_git(repo, &["rm", "--cached", "-q", "--ignore-unmatch", "--", path])?;
    }
    Ok(OpResult::ok(format!("Unstaged {path}")))
}

pub(super) fn discard_path(repo: &Path, path: &str) -> Result<OpResult, String> {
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

trait OpResultExt {
    fn maybe_undo(self, hint: String) -> Self;
}

impl OpResultExt for OpResult {
    fn maybe_undo(mut self, hint: String) -> Self {
        self.undo_hint = Some(hint);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DiffLineKind {
    Context,
    Addition,
    Removal,
    NoNewline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
    pub old_number: Option<u32>,
    pub new_number: Option<u32>,
    pub old_cursor: u32,
    pub new_cursor: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DiffHunk {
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
pub(super) struct FileDiff {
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

fn parse_hunk_range(text: &str) -> (u32, u32) {
    let mut parts = text.split(',');
    let start = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let count = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    (start, count)
}

pub(super) fn parse_unified_diff(path: &str, raw: &str, untracked: bool) -> FileDiff {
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

fn parse_hunk_header(line: &str) -> Option<((u32, u32), (u32, u32))> {
    let rest = line.strip_prefix("@@ -")?;
    let mut parts = rest.split(' ');
    let old = parts.next()?;
    let new = parts.next()?.strip_prefix('+')?;
    Some((parse_hunk_range(old), parse_hunk_range(new)))
}

pub(super) fn file_diff(repo: &Path, path: &str, staged: bool) -> Result<FileDiff, String> {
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

fn untracked_diff(repo: &Path, path: &str) -> Result<FileDiff, String> {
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

fn build_selected_patch(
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

pub(super) fn apply_patch(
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

pub(super) fn stage_hunk(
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

pub(super) fn stage_lines(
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

pub(super) fn unstage_hunk(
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

pub(super) fn unstage_lines(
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

pub(super) fn discard_hunk(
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

pub(super) fn discard_lines(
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

#[derive(Clone, Debug, Default)]
pub(super) struct CommitRequest {
    pub message: String,
    pub amend: bool,
    pub signoff: bool,
    pub coauthor_name: String,
    pub coauthor_email: String,
}

pub(super) fn build_commit_message(request: &CommitRequest) -> Result<String, String> {
    let mut message = request.message.trim().to_owned();
    if request.coauthor_name.trim().is_empty() != request.coauthor_email.trim().is_empty() {
        return Err("Enter both co-author name and email".into());
    }
    let name = request.coauthor_name.trim();
    let email = request.coauthor_email.trim();
    for value in [name, email] {
        if value.chars().any(|ch| ch.is_control() || matches!(ch, '<' | '>')) {
            return Err("Co-author fields cannot contain control characters or angle brackets".into());
        }
    }
    if !name.is_empty() {
        let trailer = format!("Co-authored-by: {name} <{email}>");
        if !message.is_empty() {
            if !message.ends_with('\n') {
                message.push('\n');
            }
            if !message.ends_with("\n\n") {
                message.push('\n');
            }
        }
        message.push_str(&trailer);
    }
    if message.is_empty() && !request.amend {
        return Err("Enter a commit message".into());
    }
    Ok(message)
}

pub(super) fn commit(repo: &Path, request: &CommitRequest) -> Result<OpResult, String> {
    let message = build_commit_message(request)?;
    if !request.amend {
        let status = repo_status(repo)?;
        if status.conflicted_count() > 0 {
            return Err("Resolve all conflicts before committing".into());
        }
        if status.staged_count() == 0 {
            return Err("Stage changes before committing".into());
        }
    }
    let old_oid = resolve_commit(repo, "HEAD").ok();
    let mut args = vec!["commit"];
    if request.signoff {
        args.push("--signoff");
    }
    if request.amend {
        args.push("--amend");
    }
    if message.is_empty() {
        if request.amend {
            args.push("--no-edit");
        }
    } else {
        args.push("-m");
        args.push(&message);
    }
    let output = run_git_raw(repo, &args)?;
    if !output.status.success() {
        return Err(format!("Git commit failed: {}", failure_detail(&output)));
    }
    let new_oid = resolve_commit(repo, "HEAD")?;
    let short = &new_oid[..new_oid.len().min(12)];
    let mut result = OpResult::ok(if request.amend {
        format!("Amended commit {short}")
    } else if request.signoff {
        format!("Committed {short} with sign-off")
    } else {
        format!("Committed {short}")
    });
    if let Some(old) = old_oid {
        result.undo_hint = Some(if request.amend {
            format!("Amend replaced {old}. Restore it with git reset --soft {old} after resetting, or inspect git reflog")
        } else {
            format!("Undo keeping changes: git reset --soft {old}")
        });
    }
    Ok(result)
}

pub(super) fn recent_commit_messages(repo: &Path, limit: usize) -> Result<Vec<String>, String> {
    let limit = limit.clamp(1, 50).to_string();
    let output = run_git(
        repo,
        &["log", "-n", &limit, "--format=%B%x1e"],
    )?;
    let text = String::from_utf8_lossy(&output);
    Ok(text
        .split('\x1e')
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(str::to_owned)
        .collect())
}

pub(super) fn commit_template(repo: &Path) -> Option<String> {
    let configured = run_git(repo, &["config", "--get", "commit.template"]).ok()?;
    let path = trim_output(&String::from_utf8_lossy(&configured)).to_owned();
    if path.is_empty() {
        return None;
    }
    let path = PathBuf::from(path);
    let path = if path.is_absolute() {
        path
    } else {
        repo.join(path)
    };
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > 64 * 1024 {
        return None;
    }
    let bytes = fs::read(&path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) fn builtin_commit_templates() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Feature", "feat: "),
        ("Fix", "fix: "),
        ("Refactor", "refactor: "),
        ("Docs", "docs: "),
        ("Test", "test: "),
        ("Chore", "chore: "),
    ]
}

#[derive(Clone, Debug, Default)]
pub(super) struct BranchInfo {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
    pub oid: String,
    pub subject: String,
}

pub(super) fn list_branches(repo: &Path) -> Result<Vec<BranchInfo>, String> {
    let current = current_branch(repo).unwrap_or_default();
    let output = run_git_text(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)%00%(objectname)%00%(upstream:short)%00%(subject)",
            "refs/heads",
        ],
    )?;
    let mut branches: Vec<BranchInfo> = output
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\0');
            let name = parts.next()?.trim().to_owned();
            if name.is_empty() {
                return None;
            }
            Some(BranchInfo {
                current: name == current,
                name,
                oid: parts.next().unwrap_or_default().to_owned(),
                upstream: parts
                    .next()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                subject: parts.next().unwrap_or_default().to_owned(),
            })
        })
        .collect();
    branches.sort_by(|a, b| b.current.cmp(&a.current).then_with(|| a.name.cmp(&b.name)));
    Ok(branches)
}

pub(super) fn create_branch(
    repo: &Path,
    name: &str,
    start_point: Option<&str>,
    checkout: bool,
) -> Result<OpResult, String> {
    validate_branch(repo, name)?;
    if existing_branches(repo)?.iter().any(|branch| branch == name) {
        return Err(format!("Branch {name} already exists"));
    }
    let mut args = vec!["branch"];
    if checkout {
        args = vec!["switch", "--no-guess", "-c", name];
    } else {
        args.push(name);
    }
    let start;
    if let Some(start_point) = start_point.map(str::trim).filter(|value| !value.is_empty()) {
        start = resolve_commit(repo, start_point)?;
        if checkout {
            args = vec!["switch", "--no-guess", "-c", name, &start];
        } else {
            args.push(&start);
        }
    }
    run_git(repo, &args)?;
    Ok(OpResult::ok(if checkout {
        format!("Created and checked out {name}")
    } else {
        format!("Created branch {name}")
    }))
}

pub(super) fn rename_branch(repo: &Path, old: &str, new: &str) -> Result<OpResult, String> {
    validate_branch(repo, old)?;
    validate_branch(repo, new)?;
    if old == new {
        return Err("Branch name is unchanged".into());
    }
    if existing_branches(repo)?.iter().any(|branch| branch == new) {
        return Err(format!("Branch {new} already exists"));
    }
    run_git(repo, &["branch", "-m", old, new])?;
    Ok(OpResult::ok(format!("Renamed branch {old} to {new}")).undo(format!(
        "Rename back: git branch -m \"{new}\" \"{old}\""
    )))
}

pub(super) fn delete_branch(repo: &Path, name: &str, force: bool) -> Result<OpResult, String> {
    validate_branch(repo, name)?;
    let current = current_branch(repo).unwrap_or_default();
    if name == current {
        return Err("Cannot delete the checked out branch".into());
    }
    let branch_oid = resolve_commit(repo, name)?;
    run_git(repo, &["branch", if force { "-D" } else { "-d" }, name])?;
    Ok(OpResult::ok(format!(
        "Deleted branch {name}{}",
        if force { " (force)" } else { "" }
    ))
    .undo(format!("Recreate branch: git branch \"{name}\" {branch_oid}")))
}

pub(super) fn checkout_branch(repo: &Path, name: &str) -> Result<OpResult, String> {
    validate_branch(repo, name)?;
    if !existing_branches(repo)?.iter().any(|branch| branch == name) {
        return Err(format!("Unknown local branch: {name}"));
    }
    run_git(repo, &["switch", "--no-guess", name])?;
    Ok(OpResult::ok(format!("Switched to {name}")))
}

#[derive(Clone, Debug, Default)]
pub(super) struct BranchComparison {
    pub target: String,
    pub merge_base: String,
    pub ahead: usize,
    pub behind: usize,
    pub branch_diff_stat: String,
    pub worktree_diff_stat: String,
    pub diff: String,
}

pub(super) fn compare_branch(repo: &Path, target: &str) -> Result<BranchComparison, String> {
    validate_branch(repo, target)?;
    let target_oid = resolve_commit(repo, target)?;
    let head = resolve_commit(repo, "HEAD")?;
    let merge_base = trim_output(&run_git_text(repo, &["merge-base", &head, &target_oid])?)
        .to_owned();
    let counts = run_git_text(repo, &["rev-list", "--left-right", "--count", &format!("{target_oid}...{head}")])?;
    let mut numbers = counts.split_whitespace();
    let behind = numbers.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let ahead = numbers.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let branch_diff_stat = run_git_text(
        repo,
        &["diff", "--stat", "--no-color", "--no-ext-diff", &format!("{target_oid}...{head}")],
    )?;
    let worktree_diff_stat = run_git_text(
        repo,
        &["diff", "--stat", "--no-color", "--no-ext-diff", &target_oid, "--"],
    )?;
    let diff_bytes = run_git(
        repo,
        &["diff", "--no-color", "--no-ext-diff", &format!("{target_oid}...{head}")],
    )?;
    let mut diff = String::from_utf8_lossy(&diff_bytes).into_owned();
    if diff.len() > 120_000 {
        let mut end = 120_000;
        while !diff.is_char_boundary(end) {
            end -= 1;
        }
        diff.truncate(end);
        diff.push_str("\n[Diff truncated]");
    }
    Ok(BranchComparison {
        target: target.to_owned(),
        merge_base,
        ahead,
        behind,
        branch_diff_stat,
        worktree_diff_stat,
        diff,
    })
}

pub(super) fn set_upstream(
    repo: &Path,
    branch: &str,
    remote: &str,
    remote_branch: &str,
) -> Result<OpResult, String> {
    validate_branch(repo, branch)?;
    validate_remote(repo, remote)?;
    validate_branch(repo, remote_branch)?;
    let upstream = format!("{remote}/{remote_branch}");
    run_git(repo, &["branch", &format!("--set-upstream-to={upstream}"), branch])?;
    Ok(OpResult::ok(format!("Set {branch} to track {upstream}")))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TagInfo {
    pub name: String,
    pub oid: String,
    pub object_type: String,
    pub annotated: bool,
    pub message: String,
    pub tagger: String,
}

pub(super) fn list_tags(repo: &Path) -> Result<Vec<TagInfo>, String> {
    let output = run_git_text(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)%00%(objectname)%00%(objecttype)%00%(subject)%00%(taggername)%00%(taggeremail)",
            "refs/tags",
        ],
    )?;
    let mut tags: Vec<TagInfo> = output
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\0');
            let name = parts.next()?.trim().to_owned();
            if name.is_empty() {
                return None;
            }
            let oid = parts.next().unwrap_or_default().to_owned();
            let object_type = parts.next().unwrap_or_default().to_owned();
            Some(TagInfo {
                annotated: object_type == "tag",
                name,
                oid,
                object_type,
                message: parts.next().unwrap_or_default().to_owned(),
                tagger: parts.next().unwrap_or_default().trim().to_owned(),
            })
        })
        .collect();
    tags.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(tags)
}

pub(super) fn create_tag(
    repo: &Path,
    name: &str,
    target: Option<&str>,
    message: Option<&str>,
) -> Result<OpResult, String> {
    validate_tag(repo, name)?;
    if list_tags(repo)?.iter().any(|tag| tag.name == name) {
        return Err(format!("Tag {name} already exists"));
    }
    let target_oid = match target.map(str::trim).filter(|value| !value.is_empty()) {
        Some(target) => Some(resolve_commit(repo, target)?),
        None => Some(resolve_commit(repo, "HEAD")?),
    };
    let mut args = vec!["tag"];
    let message = message.map(str::trim).filter(|value| !value.is_empty());
    if let Some(message) = message {
        args.extend(["-a", "-m", message]);
    }
    args.push(name);
    if let Some(target_oid) = target_oid.as_deref() {
        args.push(target_oid);
    }
    run_git(repo, &args)?;
    Ok(OpResult::ok(if message.is_some() {
        format!("Created annotated tag {name}")
    } else {
        format!("Created lightweight tag {name}")
    })
    .undo(format!("Delete tag: git tag -d \"{name}\"")))
}

pub(super) fn delete_tag(repo: &Path, name: &str) -> Result<OpResult, String> {
    validate_tag(repo, name)?;
    let oid = run_git_text(repo, &["rev-parse", &format!("refs/tags/{name}")]).ok();
    run_git(repo, &["tag", "-d", name])?;
    let result = OpResult::ok(format!("Deleted tag {name}"));
    Ok(if let Some(oid) = oid {
        result.undo(format!(
            "Recreate tag: git tag \"{name}\" {}",
            trim_output(&oid)
        ))
    } else {
        result
    })
}

pub(super) fn push_tag(repo: &Path, remote: &str, name: &str) -> Result<OpResult, String> {
    validate_remote(repo, remote)?;
    validate_tag(repo, name)?;
    if !list_tags(repo)?.iter().any(|tag| tag.name == name) {
        return Err(format!("Unknown tag: {name}"));
    }
    let refspec = format!("refs/tags/{name}:refs/tags/{name}");
    run_git(
        repo,
        &["push", "--porcelain", "--no-force", "--", remote, &refspec],
    )?;
    Ok(OpResult::ok(format!("Pushed tag {name} to {remote}")))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct StashEntry {
    pub selector: String,
    pub oid: String,
    pub message: String,
    pub date: String,
}

pub(super) fn list_stashes(repo: &Path) -> Result<Vec<StashEntry>, String> {
    let output = run_git(
        repo,
        &[
            "stash",
            "list",
            "--format=%gd%x00%H%x00%gs%x00%ci%x1e",
        ],
    )?;
    let text = String::from_utf8_lossy(&output);
    let mut entries = Vec::new();
    for record in text.split('\x1e') {
        let record = record.trim_matches(['\r', '\n']);
        if record.is_empty() {
            continue;
        }
        let mut parts = record.split('\0');
        let selector = parts.next().unwrap_or_default().trim().to_owned();
        if selector.is_empty() {
            continue;
        }
        entries.push(StashEntry {
            selector,
            oid: parts.next().unwrap_or_default().trim().to_owned(),
            message: parts.next().unwrap_or_default().to_owned(),
            date: parts.next().unwrap_or_default().trim().to_owned(),
        });
    }
    Ok(entries)
}

fn stash_index(selector: &str) -> Result<usize, String> {
    let selector = selector.trim();
    let index = selector
        .strip_prefix("stash@{")
        .and_then(|rest| rest.strip_suffix('}'))
        .ok_or("Invalid stash selector")?;
    if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Invalid stash selector".into());
    }
    index.parse().map_err(|_| "Invalid stash selector".into())
}

fn stash_ref(selector: &str) -> Result<String, String> {
    Ok(format!("stash@{{{}}}", stash_index(selector)?))
}

pub(super) fn stash_save(
    repo: &Path,
    message: &str,
    include_untracked: bool,
) -> Result<OpResult, String> {
    if message.chars().any(|ch| ch.is_control()) {
        return Err("Stash message cannot contain control characters".into());
    }
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("--include-untracked");
    }
    if !message.trim().is_empty() {
        args.extend(["-m", message.trim()]);
    }
    let output = run_git_raw(repo, &args)?;
    if !output.status.success() {
        return Err(format!("Git stash failed: {}", failure_detail(&output)));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    if text.contains("No local changes") {
        return Ok(OpResult::warn(String::from("No local changes to stash")));
    }
    Ok(OpResult::ok("Saved changes to stash"))
}

pub(super) fn stash_apply(repo: &Path, selector: &str) -> Result<OpResult, String> {
    let reference = stash_ref(selector)?;
    let output = run_git_raw(repo, &["stash", "apply", &reference])?;
    if !output.status.success() {
        let detail = failure_detail(&output);
        let status = repo_status(repo)?;
        if status.conflicted_count() > 0 {
            return Ok(OpResult::warn(format!(
                "Stash applied with conflicts: {detail}"
            )));
        }
        return Err(format!("Git stash apply failed: {detail}"));
    }
    Ok(OpResult::ok(format!("Applied {reference}")))
}

pub(super) fn stash_pop(repo: &Path, selector: &str) -> Result<OpResult, String> {
    let reference = stash_ref(selector)?;
    let output = run_git_raw(repo, &["stash", "pop", &reference])?;
    if !output.status.success() {
        let detail = failure_detail(&output);
        let status = repo_status(repo)?;
        if status.conflicted_count() > 0 {
            return Ok(OpResult::warn(format!(
                "Stash pop stopped with conflicts: {detail}"
            )));
        }
        return Err(format!("Git stash pop failed: {detail}"));
    }
    Ok(OpResult::ok(format!("Popped {reference}")))
}

pub(super) fn stash_drop(repo: &Path, selector: &str) -> Result<OpResult, String> {
    let reference = stash_ref(selector)?;
    let oid = list_stashes(repo)?
        .into_iter()
        .find(|entry| entry.selector == reference)
        .map(|entry| entry.oid);
    run_git(repo, &["stash", "drop", &reference])?;
    let result = OpResult::ok(format!("Dropped {reference}"));
    Ok(if let Some(oid) = oid {
        result.undo(format!(
            "Recover dropped stash before garbage collection: git stash apply {oid}"
        ))
    } else {
        result
    })
}

#[derive(Clone, Debug, Default)]
pub(super) struct CommitNode {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub date: String,
    pub refs: Vec<RefDecoration>,
    pub subject: String,
    pub body: String,
    pub lane: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RefDecoration {
    pub name: String,
    pub kind: RefKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RefKind {
    Head,
    Branch,
    Remote,
    Tag,
    Other,
}

pub(super) fn parse_decorations(raw: &str) -> Vec<RefDecoration> {
    let mut refs = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|part| !part.is_empty()) {
        if let Some(rest) = part.strip_prefix("HEAD -> ") {
            refs.push(RefDecoration {
                name: "HEAD".into(),
                kind: RefKind::Head,
            });
            refs.push(RefDecoration {
                name: rest.to_owned(),
                kind: RefKind::Branch,
            });
        } else if part == "HEAD" {
            refs.push(RefDecoration {
                name: "HEAD".into(),
                kind: RefKind::Head,
            });
        } else if let Some(tag) = part.strip_prefix("tag: ") {
            refs.push(RefDecoration {
                name: tag.to_owned(),
                kind: RefKind::Tag,
            });
        } else if part.contains('/') {
            refs.push(RefDecoration {
                name: part.to_owned(),
                kind: RefKind::Remote,
            });
        } else {
            refs.push(RefDecoration {
                name: part.to_owned(),
                kind: RefKind::Branch,
            });
        }
    }
    refs
}

pub(super) fn parse_commit_log(bytes: &[u8]) -> Vec<CommitNode> {
    let text = String::from_utf8_lossy(bytes);
    let mut nodes = Vec::new();
    for record in text.split('\x1e') {
        let record = record.trim_start_matches(['\r', '\n']);
        if record.is_empty() {
            continue;
        }
        let mut fields = record.split('\x1f');
        let Some(oid) = fields.next() else {
            continue;
        };
        let oid = oid.trim().to_owned();
        if oid.is_empty() || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let parents = fields
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .filter(|parent| !parent.is_empty())
            .map(str::to_owned)
            .collect();
        let author = fields.next().unwrap_or_default().to_owned();
        let email = fields.next().unwrap_or_default().to_owned();
        let date = fields.next().unwrap_or_default().to_owned();
        let refs = parse_decorations(fields.next().unwrap_or_default());
        let subject = fields.next().unwrap_or_default().to_owned();
        let body = fields.next().unwrap_or_default().trim().to_owned();
        nodes.push(CommitNode {
            oid,
            parents,
            author,
            email,
            date,
            refs,
            subject,
            body,
            lane: 0,
        });
    }
    layout_graph(&mut nodes);
    nodes
}

fn layout_graph(nodes: &mut [CommitNode]) {
    let mut lanes: Vec<Option<String>> = Vec::new();
    for node in nodes {
        let lane = lanes
            .iter()
            .position(|value| value.as_deref() == Some(node.oid.as_str()))
            .unwrap_or_else(|| {
                lanes
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or_else(|| {
                        lanes.push(None);
                        lanes.len() - 1
                    })
            });
        node.lane = lane;
        if lane >= lanes.len() {
            lanes.resize(lane + 1, None);
        }
        let first_parent = node.parents.first().cloned();
        lanes[lane] = first_parent;
        for parent in node.parents.iter().skip(1) {
            if !lanes.iter().any(|value| value.as_deref() == Some(parent.as_str())) {
                if let Some(empty) = lanes.iter().position(Option::is_none) {
                    lanes[empty] = Some(parent.clone());
                } else {
                    lanes.push(Some(parent.clone()));
                }
            }
        }
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
    }
}

pub(super) fn commit_graph(repo: &Path, limit: usize) -> Result<Vec<CommitNode>, String> {
    let limit = limit.clamp(1, 500).to_string();
    let output = run_git(
        repo,
        &[
            "log",
            "--all",
            "--topo-order",
            "--decorate=short",
            "--date=iso-strict",
            &format!("--max-count={limit}"),
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1f%B%x1e",
        ],
    )?;
    Ok(parse_commit_log(&output))
}

#[derive(Clone, Debug, Default)]
pub(super) struct CommitFileChange {
    pub status: String,
    pub path: String,
    pub original: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct CommitDetails {
    pub node: Option<CommitNode>,
    pub files: Vec<CommitFileChange>,
    pub diff_stat: String,
    pub diff: String,
}

pub(super) fn parse_commit_files(bytes: &[u8]) -> Vec<CommitFileChange> {
    let mut records = bytes.split(|byte| *byte == 0);
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        if record.is_empty() {
            break;
        }
        let status = String::from_utf8_lossy(record).trim().to_owned();
        let Some(path) = records.next() else {
            break;
        };
        let path = String::from_utf8_lossy(path).into_owned();
        if path.is_empty() {
            continue;
        }
        files.push(CommitFileChange {
            status,
            path,
            original: None,
        });
    }
    files
}

pub(super) fn commit_details(repo: &Path, oid: &str) -> Result<CommitDetails, String> {
    let oid = resolve_commit(repo, oid)?;
    let log = run_git(
        repo,
        &[
            "show",
            "-s",
            "--decorate=short",
            "--date=iso-strict",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1f%B%x1e",
            &oid,
        ],
    )?;
    let node = parse_commit_log(&log).into_iter().next();
    let files_raw = run_git(
        repo,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-z",
            "--root",
            &oid,
        ],
    )?;
    let files = parse_commit_files(&files_raw);
    let diff_stat = run_git_text(
        repo,
        &["show", "--stat", "--format=", "--no-color", "--no-ext-diff", &oid],
    )?;
    let diff_bytes = run_git(
        repo,
        &[
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--first-parent",
            &oid,
        ],
    )?;
    let mut diff = String::from_utf8_lossy(&diff_bytes).into_owned();
    if diff.len() > 120_000 {
        let mut end = 120_000;
        while !diff.is_char_boundary(end) {
            end -= 1;
        }
        diff.truncate(end);
        diff.push_str("\n[Diff truncated]");
    }
    Ok(CommitDetails {
        node,
        files,
        diff_stat,
        diff,
    })
}

pub(super) fn merge_base(repo: &Path, left: &str, right: &str) -> Result<String, String> {
    let left = resolve_commit(repo, left)?;
    let right = resolve_commit(repo, right)?;
    Ok(trim_output(&run_git_text(repo, &["merge-base", &left, &right])?).to_owned())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct BlameLine {
    pub line: u32,
    pub original_line: u32,
    pub oid: String,
    pub author: String,
    pub date: String,
    pub summary: String,
    pub filename: String,
    pub content: String,
}

fn format_unix_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let (hour, minute, second) = (time / 3600, (time % 3600) / 60, time % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

pub(super) fn parse_blame_porcelain(text: &str) -> Vec<BlameLine> {
    let mut lines = Vec::new();
    let mut oid = String::new();
    let mut original_line = 0u32;
    let mut line_number = 0u32;
    let mut author = String::new();
    let mut author_time = None;
    let mut summary = String::new();
    let mut filename = String::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(content) = raw.strip_prefix('\t') {
            lines.push(BlameLine {
                line: line_number,
                original_line,
                oid: oid.clone(),
                author: author.clone(),
                date: author_time
                    .map(format_unix_utc)
                    .unwrap_or_default(),
                summary: summary.clone(),
                filename: filename.clone(),
                content: content.to_owned(),
            });
            oid.clear();
            continue;
        }
        let mut parts = raw.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        if matches!(first.len(), 40 | 64)
            && first.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            oid = first.to_owned();
            original_line = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            line_number = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            author.clear();
            author_time = None;
            summary.clear();
            filename.clear();
            continue;
        }
        if let Some(value) = raw.strip_prefix("author ") {
            author = value.to_owned();
        } else if let Some(value) = raw.strip_prefix("author-time ") {
            author_time = value.trim().parse::<i64>().ok();
        } else if let Some(value) = raw.strip_prefix("summary ") {
            summary = value.to_owned();
        } else if let Some(value) = raw.strip_prefix("filename ") {
            filename = value.to_owned();
        }
    }
    lines
}

pub(super) fn blame_file(
    repo: &Path,
    path: &str,
    start: Option<u32>,
    end: Option<u32>,
) -> Result<Vec<BlameLine>, String> {
    validate_relative(path)?;
    let mut args = vec!["blame", "--line-porcelain"];
    let range;
    if let (Some(start), Some(end)) = (start, end) {
        if start == 0 || end < start {
            return Err("Invalid blame line range".into());
        }
        range = format!("-L{start},{end}");
        args.push(&range);
    }
    args.push("--");
    args.push(path);
    let output = run_git(repo, &args)?;
    let lines = parse_blame_porcelain(&String::from_utf8_lossy(&output));
    Ok(lines)
}

pub(super) fn line_history(
    repo: &Path,
    path: &str,
    line: u32,
) -> Result<Vec<CommitNode>, String> {
    validate_relative(path)?;
    if line == 0 {
        return Err("Line numbers start at 1".into());
    }
    let range = format!("-L{line},{line}:{path}");
    let output = run_git(
        repo,
        &[
            "log",
            &range,
            "--no-color",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1e",
        ],
    )?;
    let text = String::from_utf8_lossy(&output);
    let mut nodes = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches(['\r', '\x1e']);
        let Some((candidate, _)) = line.split_once('\x1f') else {
            continue;
        };
        if !matches!(candidate.len(), 40 | 64)
            || !candidate.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            continue;
        }
        let mut fields = line.split('\x1f');
        let Some(oid) = fields.next() else { continue };
        let mut node = CommitNode {
            oid: oid.to_owned(),
            ..CommitNode::default()
        };
        node.parents = fields
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        node.author = fields.next().unwrap_or_default().to_owned();
        node.email = fields.next().unwrap_or_default().to_owned();
        node.date = fields.next().unwrap_or_default().to_owned();
        node.refs = parse_decorations(fields.next().unwrap_or_default());
        node.subject = fields.next().unwrap_or_default().to_owned();
        nodes.push(node);
    }
    layout_graph(&mut nodes);
    Ok(nodes)
}

pub(super) fn file_history(repo: &Path, path: &str) -> Result<Vec<CommitNode>, String> {
    validate_relative(path)?;
    let output = run_git(
        repo,
        &[
            "log",
            "--follow",
            "--date=iso-strict",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1f%B%x1e",
            "--",
            path,
        ],
    )?;
    Ok(parse_commit_log(&output))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

impl ResetMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Soft => "Soft",
            Self::Mixed => "Mixed",
            Self::Hard => "Hard",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Soft => "Moves HEAD only. Staged and working tree changes are kept.",
            Self::Mixed => "Moves HEAD and resets the index. Working tree changes are kept.",
            Self::Hard => "Moves HEAD, resets the index, and permanently deletes working tree changes.",
        }
    }
}

pub(super) fn reset_to(
    repo: &Path,
    revision: &str,
    mode: ResetMode,
) -> Result<OpResult, String> {
    let target = resolve_commit(repo, revision)?;
    let old = resolve_commit(repo, "HEAD")?;
    run_git(
        repo,
        &["reset", match mode {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        }, &target],
    )?;
    let result = OpResult::ok(format!(
        "Reset ({} ) to {}",
        mode.label(),
        &target[..target.len().min(12)]
    ));
    Ok(result.undo(format!(
        "Undo reset: git reset --{} {old}",
        match mode {
            ResetMode::Soft => "soft",
            ResetMode::Mixed => "mixed",
            ResetMode::Hard => "hard",
        }
    )))
}

pub(super) fn cherry_pick(repo: &Path, revision: &str) -> Result<OpResult, String> {
    let oid = resolve_commit(repo, revision)?;
    let output = run_git_raw(repo, &["cherry-pick", "--no-edit", &oid])?;
    if output.status.success() {
        return Ok(OpResult::ok(format!(
            "Cherry-picked {}",
            &oid[..oid.len().min(12)]
        )));
    }
    let detail = failure_detail(&output);
    let status = repo_status(repo)?;
    if status.conflicted_count() > 0 || status.operation.as_deref() == Some("CHERRY_PICK") {
        return Ok(OpResult::warn(format!(
            "Cherry-pick stopped with conflicts: {detail}"
        )));
    }
    Err(format!("Git cherry-pick failed: {detail}"))
}

pub(super) fn revert_commit(repo: &Path, revision: &str) -> Result<OpResult, String> {
    let oid = resolve_commit(repo, revision)?;
    let output = run_git_raw(repo, &["revert", "--no-edit", &oid])?;
    if output.status.success() {
        return Ok(OpResult::ok(format!(
            "Reverted {}",
            &oid[..oid.len().min(12)]
        )));
    }
    let detail = failure_detail(&output);
    let status = repo_status(repo)?;
    if status.conflicted_count() > 0 || status.operation.as_deref() == Some("REVERT") {
        return Ok(OpResult::warn(format!(
            "Revert stopped with conflicts: {detail}"
        )));
    }
    Err(format!("Git revert failed: {detail}"))
}

pub(super) fn abort_operation(repo: &Path, state: &str) -> Result<OpResult, String> {
    let args: &[&str] = match state {
        "MERGE" => &["merge", "--abort"],
        "REBASE" => &["rebase", "--abort"],
        "CHERRY_PICK" => &["cherry-pick", "--abort"],
        "REVERT" => &["revert", "--abort"],
        _ => return Err(format!("No abort action is available for {state}")),
    };
    run_git(repo, args)?;
    Ok(OpResult::ok(format!("Aborted {state}")))
}

pub(super) fn continue_operation(repo: &Path, state: &str) -> Result<OpResult, String> {
    let args: &[&str] = match state {
        "MERGE" => &["commit", "--no-edit"],
        "REBASE" => &["rebase", "--continue"],
        "CHERRY_PICK" => &["cherry-pick", "--continue"],
        "REVERT" => &["revert", "--continue"],
        _ => return Err(format!("No continue action is available for {state}")),
    };
    let output = run_git_raw(repo, args)?;
    if !output.status.success() {
        return Err(format!("Continue failed: {}", failure_detail(&output)));
    }
    Ok(OpResult::ok(format!("Continued {state}")))
}

pub(super) fn squash_last(repo: &Path, count: usize, message: &str) -> Result<OpResult, String> {
    if count < 2 {
        return Err("Choose at least 2 commits to squash".into());
    }
    let message = message.trim();
    if message.is_empty() {
        return Err("Enter a replacement commit message".into());
    }
    let status = repo_status(repo)?;
    if status.dirty() {
        return Err("Commit or stash working tree changes before rewriting history".into());
    }
    let old = resolve_commit(repo, "HEAD")?;
    let target = resolve_commit(repo, &format!("HEAD~{}", count - 1))?;
    run_git(repo, &["reset", "--soft", &target])?;
    let output = run_git_raw(repo, &["commit", "-m", message])?;
    if !output.status.success() {
        let _ = run_git(repo, &["reset", "--soft", &old]);
        return Err(format!(
            "Squash failed and was rolled back: {}",
            failure_detail(&output)
        ));
    }
    Ok(OpResult::ok(format!("Squashed last {count} commits")).undo(format!(
        "Undo squash: git reset --soft {old}"
    )))
}

pub(super) fn reword_last(repo: &Path, message: &str) -> Result<OpResult, String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("Enter the new commit message".into());
    }
    let old = resolve_commit(repo, "HEAD")?;
    let output = run_git_raw(repo, &["commit", "--amend", "-m", message])?;
    if !output.status.success() {
        return Err(format!("Reword failed: {}", failure_detail(&output)));
    }
    Ok(OpResult::ok("Reworded latest commit").undo(format!(
        "Previous commit: {old} (recover with git reset --soft {old})"
    )))
}

pub(super) fn undo_last_commit_keep_changes(repo: &Path) -> Result<OpResult, String> {
    let old = resolve_commit(repo, "HEAD")?;
    let parent = resolve_commit(repo, "HEAD~1")?;
    run_git(repo, &["reset", "--soft", &parent])?;
    Ok(OpResult::ok("Removed latest commit; its changes are staged").undo(format!(
        "Restore commit: git reset --soft {old}"
    )))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConflictChoice {
    Current,
    Incoming,
    Base,
    Both,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ConflictBlock {
    pub start_line: usize,
    pub end_line: usize,
    pub current: Vec<String>,
    pub base: Vec<String>,
    pub incoming: Vec<String>,
    pub has_base: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ConflictDocument {
    pub path: String,
    pub lines: Vec<String>,
    pub blocks: Vec<ConflictBlock>,
}

pub(super) fn parse_conflicts(path: &str, content: &str) -> ConflictDocument {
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

fn ensure_newline(mut line: Vec<String>) -> Vec<String> {
    if let Some(last) = line.last_mut() {
        if !last.ends_with('\n') {
            last.push('\n');
        }
    }
    line
}

pub(super) fn resolve_conflict_choice(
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

pub(super) fn resolve_conflict_file(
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

pub(super) fn load_conflict_document(repo: &Path, path: &str) -> Result<ConflictDocument, String> {
    let target = safe_repo_path(repo, path)?;
    let bytes = fs::read(&target).map_err(|error| format!("Cannot read {path}: {error}"))?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Conflict file is too large for the merge editor".into());
    }
    let content = String::from_utf8_lossy(&bytes).into_owned();
    Ok(parse_conflicts(path, &content))
}

pub(super) fn mark_conflict_resolved(repo: &Path, path: &str) -> Result<OpResult, String> {
    validate_relative(path)?;
    run_git(repo, &["add", "--", path])?;
    Ok(OpResult::ok(format!("Marked {path} as resolved")))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WorktreeInfo {
    pub path: PathBuf,
    pub head: String,
    pub branch: Option<String>,
    pub bare: bool,
    pub detached: bool,
    pub locked: Option<String>,
    pub prunable: Option<String>,
    pub main: bool,
}

pub(super) fn parse_worktree_list(text: &str) -> Vec<WorktreeInfo> {
    let mut worktrees = Vec::new();
    let mut current: Option<WorktreeInfo> = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(path) = line.strip_prefix("worktree ") {
            if let Some(worktree) = current.take() {
                worktrees.push(worktree);
            }
            let main = worktrees.is_empty();
            current = Some(WorktreeInfo {
                path: PathBuf::from(path),
                main,
                ..WorktreeInfo::default()
            });
        } else if let Some(worktree) = current.as_mut() {
            if let Some(head) = line.strip_prefix("HEAD ") {
                worktree.head = head.to_owned();
            } else if let Some(branch) = line.strip_prefix("branch ") {
                worktree.branch = Some(
                    branch
                        .strip_prefix("refs/heads/")
                        .unwrap_or(branch)
                        .to_owned(),
                );
            } else if line == "bare" {
                worktree.bare = true;
            } else if line == "detached" {
                worktree.detached = true;
            } else if let Some(reason) = line.strip_prefix("locked") {
                worktree.locked = Some(reason.trim().to_owned());
            } else if let Some(reason) = line.strip_prefix("prunable") {
                worktree.prunable = Some(reason.trim().to_owned());
            }
        }
    }
    if let Some(worktree) = current {
        worktrees.push(worktree);
    }
    worktrees
}

pub(super) fn list_worktrees(repo: &Path) -> Result<Vec<WorktreeInfo>, String> {
    let output = run_git_text(repo, &["worktree", "list", "--porcelain"])?;
    Ok(parse_worktree_list(&output))
}

pub(super) fn create_worktree(
    repo: &Path,
    path: &Path,
    branch: &str,
    create_branch: bool,
) -> Result<OpResult, String> {
    validate_branch(repo, branch)?;
    if path.exists() {
        return Err(format!("Worktree path already exists: {}", path.display()));
    }
    let path_text = path.to_string_lossy().into_owned();
    if path_text.starts_with('-') {
        return Err("Invalid worktree path".into());
    }
    let existing = list_worktrees(repo)?;
    if existing.iter().any(|worktree| worktree.path == path) {
        return Err("A worktree already uses that path".into());
    }
    let mut args = vec!["worktree", "add"];
    if create_branch {
        if existing_branches(repo)?.iter().any(|value| value == branch) {
            return Err(format!("Branch {branch} already exists"));
        }
        args.extend(["-b", branch]);
    } else if !existing_branches(repo)?.iter().any(|value| value == branch) {
        return Err(format!("Unknown branch: {branch}"));
    }
    args.push(&path_text);
    if !create_branch {
        args.push(branch);
    }
    run_git(repo, &args)?;
    Ok(OpResult::ok(format!(
        "Created worktree {} on {branch}",
        path.display()
    ))
    .undo(format!(
        "Remove worktree: git worktree remove \"{}\"",
        path.display()
    )))
}

pub(super) fn remove_worktree(repo: &Path, path: &Path, force: bool) -> Result<OpResult, String> {
    let worktrees = list_worktrees(repo)?;
    let Some(target) = worktrees.iter().find(|worktree| worktree.path == path) else {
        return Err("Worktree is not registered in this repository".into());
    };
    if target.main {
        return Err("Refusing to remove the main worktree".into());
    }
    let canonical_repo = fs::canonicalize(repo).ok();
    if canonical_repo.as_deref() == fs::canonicalize(path).ok().as_deref() {
        return Err("Refusing to remove the current repository worktree".into());
    }
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    let path_text = path.to_string_lossy().into_owned();
    args.push(&path_text);
    let output = run_git_raw(repo, &args)?;
    if !output.status.success() {
        let detail = failure_detail(&output);
        if !force && (detail.contains("modified or untracked") || detail.contains("use --force")) {
            return Err(format!(
                "Worktree has uncommitted changes or untracked files. Commit, stash, or review them before removal. ({detail})"
            ));
        }
        return Err(format!("Could not remove worktree: {detail}"));
    }
    Ok(OpResult::ok(format!("Removed worktree {}", path.display())))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SubmoduleInfo {
    pub status: String,
    pub oid: String,
    pub path: String,
    pub describe: String,
}

pub(super) fn parse_submodule_status(text: &str) -> Vec<SubmoduleInfo> {
    let mut items = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let Some(first) = line.chars().next() else {
            continue;
        };
        if !matches!(first, ' ' | '+' | '-' | 'U') {
            continue;
        }
        let rest = line[1..].trim_start();
        let mut parts = rest.splitn(3, ' ');
        let Some(oid) = parts.next() else {
            continue;
        };
        let Some(path) = parts.next() else {
            continue;
        };
        let describe = parts
            .next()
            .map(|value| value.trim().trim_matches(['(', ')']).to_owned())
            .unwrap_or_default();
        if path.is_empty() {
            continue;
        }
        items.push(SubmoduleInfo {
            status: first.to_string(),
            oid: oid.to_owned(),
            path: path.to_owned(),
            describe,
        });
    }
    items
}

pub(super) fn submodule_status(repo: &Path) -> Result<Vec<SubmoduleInfo>, String> {
    let output = run_git_raw(repo, &["submodule", "status", "--recursive"])?;
    if !output.status.success() {
        let detail = failure_detail(&output);
        if detail.contains("no submodule mapping") || detail.contains("not a git repository") {
            return Ok(Vec::new());
        }
        return Err(format!("Git submodule status failed: {detail}"));
    }
    Ok(parse_submodule_status(&String::from_utf8_lossy(&output.stdout)))
}

pub(super) fn submodule_update(repo: &Path, path: Option<&str>) -> Result<OpResult, String> {
    let mut args = vec!["submodule", "update", "--init", "--recursive"];
    if let Some(path) = path {
        validate_relative(path)?;
        args.push("--");
        args.push(path);
    }
    run_git(repo, &args)?;
    Ok(OpResult::ok(match path {
        Some(path) => format!("Updated submodule {path}"),
        None => "Updated all submodules".into(),
    }))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LfsStatus {
    pub installed: bool,
    pub version: String,
    pub uses_lfs: bool,
    pub files: Vec<String>,
    pub pointer_files: Vec<String>,
}

pub(super) fn lfs_status(repo: &Path) -> LfsStatus {
    let version_output = Command::new("git")
        .creation_flags(0x0800_0000)
        .arg("lfs")
        .arg("version")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output();
    let (installed, version) = match version_output {
        Ok(output) if output.status.success() => (
            true,
            String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        ),
        _ => (false, String::new()),
    };
    let mut status = LfsStatus {
        installed,
        version,
        ..LfsStatus::default()
    };
    if installed {
        if let Ok(output) = run_git(repo, &["lfs", "ls-files", "--name-only"]) {
            status.files = String::from_utf8_lossy(&output)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            status.uses_lfs = !status.files.is_empty();
        }
    }
    if let Ok(attributes) = run_git(repo, &["ls-files", "-z", ":(glob)**/.gitattributes", ".gitattributes"]) {
        for path in attributes.split(|byte| *byte == 0).filter(|p| !p.is_empty()) {
            let path_text = String::from_utf8_lossy(path).into_owned();
            if validate_relative(&path_text).is_err() {
                continue;
            }
            let full = repo.join(&path_text);
            if let Ok(contents) = fs::read(&full) {
                let text = String::from_utf8_lossy(&contents);
                for line in text.lines() {
                    let line = line.split('#').next().unwrap_or("");
                    if line.contains("filter=lfs") {
                        status.uses_lfs = true;
                    }
                }
            }
        }
    }
    if let Ok(output) = run_git_raw(repo, &["grep", "-Il", "version https://git-lfs.github.com/spec/v1"]) {
        if output.status.success() {
            status.pointer_files = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            if !status.pointer_files.is_empty() {
                status.uses_lfs = true;
            }
        }
    }
    status
}

pub(super) fn lfs_warning(status: &LfsStatus, operation: &str) -> Option<String> {
    if status.uses_lfs && !status.installed {
        Some(format!(
            "This repository uses Git LFS, but Git LFS is not installed. {operation} may leave pointer files unresolved. Install Git LFS or avoid LFS-dependent operations."
        ))
    } else if status.uses_lfs {
        Some(format!(
            "Repository uses Git LFS ({} file(s)). Nova shows pointer status only; {operation} does not download or lock LFS objects automatically.",
            status.files.len()
        ))
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RemoteDiagnostic {
    pub name: String,
    pub url: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct AuthDiagnostics {
    pub remotes: Vec<RemoteDiagnostic>,
    pub credential_helpers: Vec<String>,
    pub ssh_auth_sock_configured: bool,
    pub git_ssh_command: Option<String>,
    pub warnings: Vec<String>,
}

pub(super) fn redact_secret_text(text: &str) -> String {
    let mut value = text.to_owned();
    for key in ["token", "password", "passwd", "secret", "oauth", "access_token"] {
        let needle = format!("{key}=");
        let mut search_from = 0usize;
        loop {
            let lower = value[search_from..].to_ascii_lowercase();
            let Some(relative) = lower.find(&needle) else {
                break;
            };
            let position = search_from + relative;
            let start = position + needle.len();
            let end = value[start..]
                .find(['&', ' ', ';', '"', '\''])
                .map(|offset| start + offset)
                .unwrap_or(value.len());
            if end <= start {
                search_from = start;
                continue;
            }
            if &value[start..end] == "***" {
                search_from = end;
                continue;
            }
            value.replace_range(start..end, "***");
            search_from = start + 3;
        }
    }
    value
}

pub(super) fn redact_remote_url(url: &str) -> (String, String) {
    let trimmed = url.trim();
    let (scheme, _) = trimmed
        .split_once("://")
        .map(|(scheme, rest)| (Some(scheme.to_ascii_lowercase()), rest))
        .unwrap_or((None, trimmed));
    let kind = match scheme.as_deref() {
        Some("http" | "https") => "http",
        Some("ssh") => "ssh",
        Some("git") => "git",
        Some("file") => "file",
        None if trimmed.contains('@') && trimmed.contains(':') => "ssh",
        None if Path::new(trimmed).is_absolute() => "file",
        _ => "other",
    };
    let redacted = if let Some((scheme, rest)) = trimmed.split_once("://") {
        if let Some((userinfo, host)) = rest.split_once('@') {
            if matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
                format!("{scheme}://***@{host}")
            } else {
                let _ = userinfo;
                format!("{scheme}://{rest}")
            }
        } else {
            trimmed.to_owned()
        }
    } else if let Some((user, host)) = trimmed.split_once('@') {
        // scp-like syntax (`git@host:path`): only the username appears, no secret.
        let _ = user;
        format!("{user}@{host}")
    } else {
        trimmed.to_owned()
    };
    let redacted = redact_secret_text(&redacted);
    (redacted, kind.to_owned())
}

pub(super) fn diagnose_auth(repo: &Path) -> Result<AuthDiagnostics, String> {
    let mut diagnostics = AuthDiagnostics::default();
    let remotes = run_git_text(repo, &["remote", "-v"])?;
    let mut seen = HashSet::new();
    for line in remotes.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        let Some(url) = parts.next() else {
            continue;
        };
        if !seen.insert((name.to_owned(), url.to_owned())) {
            continue;
        }
        let (redacted, kind) = redact_remote_url(url);
        diagnostics.remotes.push(RemoteDiagnostic {
            name: name.to_owned(),
            url: redacted,
            kind,
        });
    }
    if let Ok(helpers) = run_git_text(repo, &["config", "--get-all", "credential.helper"]) {
        diagnostics.credential_helpers = helpers
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(redact_secret_text)
            .collect();
    }
    diagnostics.ssh_auth_sock_configured = env::var_os("SSH_AUTH_SOCK").is_some();
    diagnostics.git_ssh_command = env::var("GIT_SSH_COMMAND")
        .ok()
        .map(|value| redact_secret_text(&value));
    let has_http = diagnostics.remotes.iter().any(|remote| remote.kind == "http");
    let has_ssh = diagnostics.remotes.iter().any(|remote| remote.kind == "ssh");
    if has_http && diagnostics.credential_helpers.is_empty() {
        diagnostics.warnings.push(
            "HTTP(S) remotes are configured without a credential helper. Git may prompt or fail in background operations."
                .into(),
        );
    }
    if has_ssh && !diagnostics.ssh_auth_sock_configured && diagnostics.git_ssh_command.is_none() {
        diagnostics.warnings.push(
            "SSH remotes are configured but SSH_AUTH_SOCK is not visible to Nova. Start ssh-agent or configure a key without a passphrase."
                .into(),
        );
    }
    if diagnostics.remotes.is_empty() {
        diagnostics.warnings.push(
            "No remotes configured. Add a remote before fetching, pulling, pushing, or publishing."
                .into(),
        );
    }
    Ok(diagnostics)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct OperationRecord {
    pub timestamp: u64,
    pub repo: String,
    pub action: String,
    pub summary: String,
    pub undo_hint: Option<String>,
}

impl OperationRecord {
    pub fn time_label(&self) -> String {
        format_unix_utc(self.timestamp as i64)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct OperationLog {
    pub records: Vec<OperationRecord>,
    pub path: Option<PathBuf>,
}

impl OperationLog {
    pub fn load(config_dir: Option<&Path>) -> Self {
        let path = config_dir.map(|dir| dir.join("git-operations.json"));
        let records = path
            .as_ref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Vec<OperationRecord>>(&bytes).ok())
            .unwrap_or_default();
        Self { records, path }
    }

    pub fn record(
        &mut self,
        repo: &Path,
        action: impl Into<String>,
        summary: impl Into<String>,
        undo_hint: Option<String>,
    ) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        self.records.push(OperationRecord {
            timestamp,
            repo: repo.display().to_string(),
            action: action.into(),
            summary: summary.into(),
            undo_hint,
        });
        if self.records.len() > 200 {
            let excess = self.records.len() - 200;
            self.records.drain(0..excess);
        }
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.records) {
            let _ = atomic_replace_file(path, &bytes);
        }
    }
}
