use super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct BranchInfo {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
    pub subject: String,
}

pub(crate) fn list_branches(repo: &Path) -> Result<Vec<BranchInfo>, String> {
    let current = current_branch(repo).unwrap_or_default();
    let output = run_git_text(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)%00%(upstream:short)%00%(subject)",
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

pub(crate) fn create_branch(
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

pub(crate) fn rename_branch(repo: &Path, old: &str, new: &str) -> Result<OpResult, String> {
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

pub(crate) fn delete_branch(repo: &Path, name: &str, force: bool) -> Result<OpResult, String> {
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

pub(crate) fn checkout_branch(repo: &Path, name: &str) -> Result<OpResult, String> {
    validate_branch(repo, name)?;
    if !existing_branches(repo)?.iter().any(|branch| branch == name) {
        return Err(format!("Unknown local branch: {name}"));
    }
    run_git(repo, &["switch", "--no-guess", name])?;
    Ok(OpResult::ok(format!("Switched to {name}")))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BranchComparison {
    pub target: String,
    pub merge_base: String,
    pub ahead: usize,
    pub behind: usize,
    pub branch_diff_stat: String,
    pub worktree_diff_stat: String,
    pub diff: String,
}

pub(crate) fn compare_branch(repo: &Path, target: &str) -> Result<BranchComparison, String> {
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

pub(crate) fn set_upstream(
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
