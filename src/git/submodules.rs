use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SubmoduleInfo {
    pub status: String,
    pub oid: String,
    pub path: String,
    pub describe: String,
}

pub(crate) fn parse_submodule_status(text: &str) -> Vec<SubmoduleInfo> {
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

pub(crate) fn submodule_status(repo: &Path) -> Result<Vec<SubmoduleInfo>, String> {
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

pub(crate) fn submodule_update(repo: &Path, path: Option<&str>) -> Result<OpResult, String> {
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
