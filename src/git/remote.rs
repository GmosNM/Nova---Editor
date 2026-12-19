use super::*;

pub(crate) fn list_remotes(repo: &Path) -> Result<Vec<String>, String> {
    let output = run_git_text(repo, &["remote"])?;
    Ok(output
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

pub(crate) fn fetch(repo: &Path, remote: Option<&str>) -> Result<OpResult, String> {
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
pub(crate) enum PullMode {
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

pub(crate) fn pull(repo: &Path, mode: PullMode) -> Result<OpResult, String> {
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

pub(crate) fn current_branch(repo: &Path) -> Result<String, String> {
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

pub(crate) fn push_current(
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

pub(crate) fn existing_branches(repo: &Path) -> Result<Vec<String>, String> {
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

