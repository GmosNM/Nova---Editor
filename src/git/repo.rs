use super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct RepoEntry {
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
pub(crate) struct RepoStatus {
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
pub(crate) struct OpResult {
    pub message: String,
    pub undo_hint: Option<String>,
    pub warning: bool,
}

impl OpResult {
    pub(crate) fn ok(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            undo_hint: None,
            warning: false,
        }
    }

    pub(crate) fn warn(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            undo_hint: None,
            warning: true,
        }
    }

    pub(crate) fn undo(mut self, hint: impl Into<String>) -> Self {
        self.undo_hint = Some(hint.into());
        self
    }
}

pub(crate) fn git_command(root: &Path, args: &[&str]) -> Command {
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

pub(crate) fn run_git_raw(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    git_command(root, args)
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))
}

pub(crate) fn failure_detail(output: &std::process::Output) -> String {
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

pub(crate) fn run_git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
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

pub(crate) fn run_git_text(root: &Path, args: &[&str]) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&run_git(root, args)?).into_owned())
}

pub(crate) fn run_git_input(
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

pub(crate) fn trim_output(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

pub(crate) fn validate_relative(path: &str) -> Result<(), String> {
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

pub(crate) fn safe_repo_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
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

pub(crate) fn validate_ref_name(repo: &Path, kind: &str, name: &str) -> Result<(), String> {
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

pub(crate) fn validate_branch(repo: &Path, name: &str) -> Result<(), String> {
    validate_ref_name(repo, "heads", name)
}

pub(crate) fn validate_tag(repo: &Path, name: &str) -> Result<(), String> {
    validate_ref_name(repo, "tags", name)
}

pub(crate) fn validate_remote(repo: &Path, remote: &str) -> Result<(), String> {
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

pub(crate) fn resolve_commit(repo: &Path, revision: &str) -> Result<String, String> {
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

pub(crate) fn git_path(repo: &Path, name: &str) -> Option<PathBuf> {
    let output = run_git(repo, &["rev-parse", "--git-path", name]).ok()?;
    let text = String::from_utf8_lossy(&output);
    let path = PathBuf::from(trim_output(&text));
    Some(if path.is_absolute() {
        path
    } else {
        repo.join(path)
    })
}

pub(crate) fn operation_state(repo: &Path) -> Option<String> {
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

pub(crate) fn repository_root(workspace: &Path) -> Result<PathBuf, String> {
    let output = run_git(workspace, &["rev-parse", "--show-toplevel"])?;
    let text = String::from_utf8_lossy(&output);
    fs::canonicalize(trim_output(&text))
        .map_err(|error| format!("Cannot resolve Git repository: {error}"))
}

pub(crate) fn parse_status_output(repo: &Path, bytes: &[u8]) -> Result<RepoStatus, String> {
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

pub(crate) fn repo_status(workspace: &Path) -> Result<RepoStatus, String> {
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

pub(crate) fn is_repo_path(path: &Path) -> bool {
    path.join(".git").exists()
}

pub(crate) fn discover_repositories(roots: &[PathBuf]) -> Vec<PathBuf> {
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
