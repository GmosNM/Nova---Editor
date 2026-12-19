use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TagInfo {
    pub name: String,
    pub oid: String,
    pub object_type: String,
    pub annotated: bool,
    pub message: String,
    pub tagger: String,
}

pub(crate) fn list_tags(repo: &Path) -> Result<Vec<TagInfo>, String> {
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

pub(crate) fn create_tag(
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

pub(crate) fn delete_tag(repo: &Path, name: &str) -> Result<OpResult, String> {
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

pub(crate) fn push_tag(repo: &Path, remote: &str, name: &str) -> Result<OpResult, String> {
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
