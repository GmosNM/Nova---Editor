use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResetMode {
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

pub(crate) fn reset_to(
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

pub(crate) fn cherry_pick(repo: &Path, revision: &str) -> Result<OpResult, String> {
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

pub(crate) fn revert_commit(repo: &Path, revision: &str) -> Result<OpResult, String> {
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

pub(crate) fn abort_operation(repo: &Path, state: &str) -> Result<OpResult, String> {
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

pub(crate) fn continue_operation(repo: &Path, state: &str) -> Result<OpResult, String> {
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

pub(crate) fn squash_last(repo: &Path, count: usize, message: &str) -> Result<OpResult, String> {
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

pub(crate) fn reword_last(repo: &Path, message: &str) -> Result<OpResult, String> {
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

pub(crate) fn undo_last_commit_keep_changes(repo: &Path) -> Result<OpResult, String> {
    let old = resolve_commit(repo, "HEAD")?;
    let parent = resolve_commit(repo, "HEAD~1")?;
    run_git(repo, &["reset", "--soft", &parent])?;
    Ok(OpResult::ok("Removed latest commit; its changes are staged").undo(format!(
        "Restore commit: git reset --soft {old}"
    )))
}
