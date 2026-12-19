use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StashEntry {
    pub selector: String,
    pub oid: String,
    pub message: String,
    pub date: String,
}

pub(crate) fn list_stashes(repo: &Path) -> Result<Vec<StashEntry>, String> {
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

pub(crate) fn stash_index(selector: &str) -> Result<usize, String> {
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

pub(crate) fn stash_ref(selector: &str) -> Result<String, String> {
    Ok(format!("stash@{{{}}}", stash_index(selector)?))
}

pub(crate) fn stash_save(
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

pub(crate) fn stash_apply(repo: &Path, selector: &str) -> Result<OpResult, String> {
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

pub(crate) fn stash_pop(repo: &Path, selector: &str) -> Result<OpResult, String> {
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

pub(crate) fn stash_drop(repo: &Path, selector: &str) -> Result<OpResult, String> {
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
