use super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct CommitRequest {
    pub message: String,
    pub amend: bool,
    pub signoff: bool,
    pub coauthor_name: String,
    pub coauthor_email: String,
}

pub(crate) fn build_commit_message(request: &CommitRequest) -> Result<String, String> {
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

pub(crate) fn commit(repo: &Path, request: &CommitRequest) -> Result<OpResult, String> {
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

pub(crate) fn recent_commit_messages(repo: &Path, limit: usize) -> Result<Vec<String>, String> {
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

pub(crate) fn commit_template(repo: &Path) -> Option<String> {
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

pub(crate) fn builtin_commit_templates() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Feature", "feat: "),
        ("Fix", "fix: "),
        ("Refactor", "refactor: "),
        ("Docs", "docs: "),
        ("Test", "test: "),
        ("Chore", "chore: "),
    ]
}
