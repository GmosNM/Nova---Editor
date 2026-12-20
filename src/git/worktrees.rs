use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorktreeInfo {
    pub path: PathBuf,
    pub head: String,
    pub branch: Option<String>,
    pub bare: bool,
    pub detached: bool,
    pub locked: Option<String>,
    pub prunable: Option<String>,
    pub main: bool,
}

fn same_worktree_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub(crate) fn parse_worktree_list(text: &str) -> Vec<WorktreeInfo> {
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

pub(crate) fn list_worktrees(repo: &Path) -> Result<Vec<WorktreeInfo>, String> {
    let output = run_git_text(repo, &["worktree", "list", "--porcelain"])?;
    Ok(parse_worktree_list(&output))
}

pub(crate) fn create_worktree(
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
    if existing
        .iter()
        .any(|worktree| same_worktree_path(&worktree.path, path))
    {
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

pub(crate) fn remove_worktree(repo: &Path, path: &Path, force: bool) -> Result<OpResult, String> {
    let worktrees = list_worktrees(repo)?;
    let Some(target) = worktrees
        .iter()
        .find(|worktree| same_worktree_path(&worktree.path, path))
    else {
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
