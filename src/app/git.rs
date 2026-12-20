use super::*;
use std::{
    collections::HashMap, os::windows::process::CommandExt, process::Command, sync::mpsc, thread,
};

#[derive(Clone, Debug)]
struct GitEntry {
    status: String,
    path: String,
    original: Option<String>,
}

impl GitEntry {
    fn is_conflicted(&self) -> bool {
        matches!(
            self.status.as_str(),
            "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU"
        )
    }

    fn is_staged(&self) -> bool {
        !self.is_conflicted()
            && self.status != "??"
            && self
                .status
                .as_bytes()
                .first()
                .is_some_and(|code| *code != b' ')
    }
}

#[derive(Clone, Debug)]
struct GitSnapshot {
    repository: PathBuf,
    branch: String,
    branches: Vec<String>,
    merging: bool,
    oid: Option<String>,
    upstream: Option<String>,
    ahead: Option<usize>,
    behind: Option<usize>,
    entries: Vec<GitEntry>,
    outgoing: Vec<String>,
    outgoing_error: Option<String>,
}

#[derive(Default)]
pub(super) struct GitOverview {
    workspace: Option<PathBuf>,
    snapshot: Option<GitSnapshot>,
    decorations: HashMap<PathBuf, GitDecoration>,
    error: Option<String>,
    receiver: Option<mpsc::Receiver<Result<GitSnapshot, String>>>,
    last_checked: Option<Instant>,
    pub(super) refresh_requested: bool,
}

#[derive(Clone)]
pub(super) struct GitDecoration {
    pub label: String,
    pub description: String,
    pub color: Color32,
}

#[derive(Clone)]
struct PushTarget {
    workspace: PathBuf,
    repository: PathBuf,
    branch: String,
    oid: String,
    remote: String,
    remote_ref: String,
}

enum PushResult {
    Prepared(PushTarget),
    Pushed { branch: String, workspace: PathBuf },
}

#[derive(Default)]
pub(super) struct PushState {
    confirmation: Option<PushTarget>,
    receiver: Option<mpsc::Receiver<Result<PushResult, String>>>,
    error: Option<String>,
}

enum GitResult {
    Status(GitSnapshot),
    Diff(String),
    Committed(String),
    Done(String),
}

#[derive(Clone, Copy)]
enum ConflictChoice {
    Ours,
    Theirs,
    MarkResolved,
}

enum GitPanelAction {
    Refresh,
    SwitchBranch(String),
    CreateBranch(String),
    Merge(String),
    AbortMerge,
    Commit,
    StageAll,
    Stage(GitEntry),
    Unstage(GitEntry),
    Diff { entry: GitEntry, staged: bool },
    Resolve { path: String, choice: ConflictChoice },
    Open(PathBuf),
    OpenWorkbench,
}

#[derive(Default)]
pub(super) struct GitPanel {
    pub open: bool,
    workspace: Option<PathBuf>,
    repository: Option<PathBuf>,
    branch: String,
    branches: Vec<String>,
    merge_target: String,
    new_branch: String,
    merging: bool,
    commit_message: String,
    entries: Vec<GitEntry>,
    diff: String,
    error: Option<String>,
    receiver: Option<mpsc::Receiver<Result<GitResult, String>>>,
}

impl GitPanel {
    #[cfg(test)]
    pub(super) fn commit_message(&self) -> &str {
        &self.commit_message
    }

    pub(super) fn set_commit_message(&mut self, message: impl Into<String>) {
        self.commit_message = message.into();
    }
}

fn git_command_output(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    let mut command = Command::new("git");
    command
        .creation_flags(0x0800_0000)
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .env("GIT_PAGER", "cat");
    if args
        .first()
        .is_some_and(|arg| matches!(*arg, "status" | "diff"))
    {
        command.env("GIT_OPTIONAL_LOCKS", "0");
    }
    command
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))
}

fn git_failure_detail(output: &std::process::Output) -> String {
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

fn git_output(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = git_command_output(root, args)?;
    if !output.status.success() {
        return Err(format!(
            "Git failed ({}): {}",
            output.status,
            git_failure_detail(&output)
        ));
    }
    Ok(output.stdout)
}

fn parse_git_status(bytes: &[u8]) -> Result<Vec<GitEntry>, String> {
    let mut records = bytes.split(|byte| *byte == 0);
    let mut entries = Vec::new();
    while let Some(record) = records.next() {
        if record.is_empty() {
            break;
        }
        if record.len() < 4 || record[2] != b' ' {
            return Err("Unexpected Git status output".into());
        }
        let status = String::from_utf8(record[..2].to_vec()).map_err(|error| error.to_string())?;
        let path = String::from_utf8(record[3..].to_vec())
            .map_err(|error| format!("Git path is not UTF-8: {error}"))?;
        let renamed = status.contains('R') || status.contains('C');
        let original = if renamed {
            let record = records
                .next()
                .filter(|value| !value.is_empty())
                .ok_or("Incomplete Git rename")?;
            Some(
                String::from_utf8(record.to_vec())
                    .map_err(|error| format!("Git path is not UTF-8: {error}"))?,
            )
        } else {
            None
        };
        for value in std::iter::once(&path).chain(original.iter()) {
            if value.is_empty()
                || Path::new(value)
                    .components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
            {
                return Err(format!("Git returned an unsafe path: {value}"));
            }
        }
        entries.push(GitEntry {
            status,
            path,
            original,
        });
    }
    Ok(entries)
}

fn git_snapshot(workspace: &Path) -> Result<GitSnapshot, String> {
    let root = String::from_utf8(git_output(workspace, &["rev-parse", "--show-toplevel"])?)
        .map_err(|error| error.to_string())?;
    let root = fs::canonicalize(root.trim_end_matches(['\r', '\n']))
        .map_err(|error| format!("Cannot resolve Git repository: {error}"))?;
    let output = git_output(
        &root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    let mut snapshot = parse_git_snapshot(root, &output)?;
    snapshot.branches = git_branches(&snapshot.repository)?;
    snapshot.merging = git_merge_in_progress(&snapshot.repository);
    if let (Some(ahead), Some(oid)) = (snapshot.ahead, snapshot.oid.as_ref()) {
        if ahead > 0 {
            let range = format!("{}@{{upstream}}...{oid}", snapshot.branch);
            match git_output(
                &snapshot.repository,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-renames",
                    "--name-only",
                    "-z",
                    &range,
                    "--",
                ],
            )
            .and_then(|output| {
                let mut records = Vec::new();
                for path in output
                    .split(|byte| *byte == 0)
                    .filter(|path| !path.is_empty())
                {
                    records.extend_from_slice(b"?? ");
                    records.extend_from_slice(path);
                    records.push(0);
                }
                Ok(parse_git_status(&records)?
                    .into_iter()
                    .map(|entry| entry.path)
                    .collect())
            }) {
                Ok(paths) => snapshot.outgoing = paths,
                Err(error) => {
                    snapshot.outgoing_error =
                        Some(format!("Outgoing file status unavailable: {error}"))
                }
            }
        }
    } else if snapshot.upstream.is_some() {
        snapshot.outgoing_error =
            Some("Upstream tracking data unavailable; check the upstream or fetch.".into());
    }
    Ok(snapshot)
}

fn git_branches(repository: &Path) -> Result<Vec<String>, String> {
    let bytes = git_output(
        repository,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )?;
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    let mut branches: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|branch| !branch.is_empty())
        .map(str::to_owned)
        .collect();
    branches.sort();
    branches.dedup();
    Ok(branches)
}

fn git_merge_in_progress(repository: &Path) -> bool {
    git_output(repository, &["rev-parse", "--git-path", "MERGE_HEAD"])
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|path| {
            let path = PathBuf::from(path.trim());
            let path = if path.is_absolute() {
                path
            } else {
                repository.join(path)
            };
            path.is_file()
        })
        .unwrap_or(false)
}

fn parse_git_snapshot(repository: PathBuf, output: &[u8]) -> Result<GitSnapshot, String> {
    let mut snapshot = GitSnapshot {
        repository,
        branch: String::new(),
        branches: Vec::new(),
        merging: false,
        oid: None,
        upstream: None,
        ahead: None,
        behind: None,
        entries: Vec::new(),
        outgoing: Vec::new(),
        outgoing_error: None,
    };
    let mut records = output.split(|byte| *byte == 0);
    let mut entries = Vec::new();
    while let Some(record) = records.next() {
        if record.is_empty() {
            break;
        }
        if let Some(header) = record.strip_prefix(b"# ") {
            let header = std::str::from_utf8(header).map_err(|error| error.to_string())?;
            if let Some(branch) = header.strip_prefix("branch.head ") {
                snapshot.branch = branch.to_owned();
            } else if let Some(oid) = header.strip_prefix("branch.oid ") {
                if oid != "(initial)" {
                    if !matches!(oid.len(), 40 | 64)
                        || !oid.bytes().all(|byte| byte.is_ascii_hexdigit())
                    {
                        return Err("Invalid Git HEAD object ID".into());
                    }
                    snapshot.oid = Some(oid.to_owned());
                }
            } else if let Some(upstream) = header.strip_prefix("branch.upstream ") {
                snapshot.upstream = Some(upstream.to_owned());
            } else if let Some(counts) = header.strip_prefix("branch.ab ") {
                let mut counts = counts.split_whitespace();
                snapshot.ahead = Some(
                    counts
                        .next()
                        .and_then(|value| value.strip_prefix('+'))
                        .ok_or("Invalid Git ahead count")?
                        .parse()
                        .map_err(|_| "Invalid Git ahead count")?,
                );
                snapshot.behind = Some(
                    counts
                        .next()
                        .and_then(|value| value.strip_prefix('-'))
                        .ok_or("Invalid Git behind count")?
                        .parse()
                        .map_err(|_| "Invalid Git behind count")?,
                );
            }
            continue;
        }
        let kind = record[0];
        if kind == b'!' {
            continue;
        }
        if kind == b'?' {
            let path = record
                .strip_prefix(b"? ")
                .ok_or("Invalid untracked Git entry")?;
            entries.extend_from_slice(b"?? ");
            entries.extend_from_slice(path);
            entries.push(0);
            continue;
        }
        let fields = match kind {
            b'1' => 9,
            b'2' => 10,
            b'u' => 11,
            _ => return Err("Unexpected Git status record".into()),
        };
        let parts: Vec<_> = record.splitn(fields, |byte| *byte == b' ').collect();
        if parts.len() != fields || parts[1].len() != 2 {
            return Err("Invalid Git status record".into());
        }
        entries.extend(
            parts[1]
                .iter()
                .map(|byte| if *byte == b'.' { b' ' } else { *byte }),
        );
        entries.push(b' ');
        entries.extend_from_slice(parts[fields - 1]);
        entries.push(0);
        if kind == b'2' {
            let original = records
                .next()
                .filter(|value| !value.is_empty())
                .ok_or("Incomplete Git rename")?;
            entries.extend_from_slice(original);
            entries.push(0);
        }
    }
    if snapshot.branch.is_empty() {
        return Err("Git did not report a branch".into());
    }
    snapshot.entries = parse_git_status(&entries)?;
    Ok(snapshot)
}

fn git_decoration(status: &str) -> GitDecoration {
    let label = if status == "??" {
        "U"
    } else if matches!(status, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU") {
        "!"
    } else if status.contains('D') {
        "D"
    } else if status.contains('R') {
        "R"
    } else if status.contains('A') {
        "A"
    } else if status.contains('C') {
        "C"
    } else {
        "M"
    };
    let describe = |code| match code {
        b'A' => "added",
        b'M' => "modified",
        b'D' => "deleted",
        b'R' => "renamed",
        b'C' => "copied",
        b'U' => "unmerged",
        b' ' => "none",
        _ => "changed",
    };
    let description = if status == "??" {
        "Untracked (not staged)".to_owned()
    } else if label == "!" {
        "Merge conflict; resolve before committing".to_owned()
    } else {
        let bytes = status.as_bytes();
        format!(
            "Staged: {}; working tree: {}. Only commits can be pushed.",
            describe(bytes[0]),
            describe(bytes[1])
        )
    };
    let color = match label {
        "U" | "A" => Color32::LIGHT_GREEN,
        "!" | "D" => Color32::LIGHT_RED,
        _ => Color32::from_rgb(240, 185, 80),
    };
    GitDecoration {
        label: label.to_owned(),
        description,
        color,
    }
}

fn config_value(root: &Path, key: &str) -> Result<String, String> {
    let bytes = git_output(root, &["config", "--get-all", key])?;
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    let mut lines = text.lines();
    let value = lines
        .next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Missing Git configuration: {key}"))?;
    if lines.next().is_some() {
        return Err(format!(
            "Multiple values for {key}; cannot choose a push target"
        ));
    }
    Ok(value.to_owned())
}

fn resolve_push_target(
    workspace: &Path,
    repository: &Path,
    branch: &str,
    oid: &str,
) -> Result<PushTarget, String> {
    let branch_ref = format!("refs/heads/{branch}");
    git_output(repository, &["check-ref-format", &branch_ref])?;
    let current = String::from_utf8(git_output(
        repository,
        &["symbolic-ref", "--quiet", "--short", "HEAD"],
    )?)
    .map_err(|error| error.to_string())?;
    if current.trim_end_matches(['\r', '\n']) != branch {
        return Err("The current branch changed; refresh and try again".into());
    }
    let current_oid = String::from_utf8(git_output(
        repository,
        &["rev-parse", "--verify", &branch_ref],
    )?)
    .map_err(|error| error.to_string())?;
    if current_oid.trim_end_matches(['\r', '\n']) != oid {
        return Err("The branch changed; refresh and try again".into());
    }
    let remote = config_value(repository, &format!("branch.{branch}.remote"))?;
    let remote_ref = config_value(repository, &format!("branch.{branch}.merge"))?;
    if !remote_ref.starts_with("refs/heads/") {
        return Err("The configured upstream is not a branch".into());
    }
    git_output(repository, &["check-ref-format", &remote_ref])?;
    Ok(PushTarget {
        workspace: workspace.to_path_buf(),
        repository: repository.to_path_buf(),
        branch: branch.to_owned(),
        oid: oid.to_owned(),
        remote,
        remote_ref,
    })
}

fn push_target(target: &PushTarget) -> Result<(), String> {
    let current = resolve_push_target(
        &target.workspace,
        &target.repository,
        &target.branch,
        &target.oid,
    )?;
    if current.remote != target.remote || current.remote_ref != target.remote_ref {
        return Err("The configured upstream changed; confirm the push again".into());
    }
    let refspec = format!("{}:{}", target.oid, target.remote_ref);
    git_output(
        &target.repository,
        &[
            "push",
            "--porcelain",
            "--no-force",
            "--no-mirror",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--",
            &target.remote,
            &refspec,
        ],
    )?;
    Ok(())
}

fn validate_branch_name(repository: &Path, branch: &str) -> Result<(), String> {
    if branch.is_empty() || branch.starts_with('-') || branch == "(detached)" {
        return Err("Invalid branch name".into());
    }
    let reference = format!("refs/heads/{branch}");
    git_output(repository, &["check-ref-format", &reference])?;
    Ok(())
}

fn validate_repo_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || Path::new(path)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(format!("Unsafe repository path: {path}"));
    }
    Ok(())
}

fn git_commit(repository: &Path, message: &str) -> Result<GitResult, String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("Enter a commit message".into());
    }
    git_output(repository, &["commit", "-m", message])?;
    Ok(GitResult::Committed("Committed staged changes".into()))
}

fn git_switch_branch(repository: &Path, branch: &str) -> Result<GitResult, String> {
    validate_branch_name(repository, branch)?;
    let reference = format!("refs/heads/{branch}");
    git_output(repository, &["show-ref", "--verify", "--quiet", &reference])?;
    git_output(repository, &["switch", "--no-guess", branch])?;
    Ok(GitResult::Done(format!("Switched to branch {branch}")))
}

fn git_create_branch(repository: &Path, branch: &str) -> Result<GitResult, String> {
    validate_branch_name(repository, branch)?;
    git_output(repository, &["switch", "--no-guess", "-c", branch])?;
    Ok(GitResult::Done(format!(
        "Created and switched to branch {branch}"
    )))
}

fn git_merge_branch(repository: &Path, branch: &str) -> Result<GitResult, String> {
    validate_branch_name(repository, branch)?;
    let reference = format!("refs/heads/{branch}");
    git_output(repository, &["show-ref", "--verify", "--quiet", &reference])?;
    let output = git_command_output(repository, &["merge", "--no-edit", branch])?;
    if output.status.success() {
        return Ok(GitResult::Done(format!("Merged {branch}")));
    }
    let detail = git_failure_detail(&output);
    let snapshot = git_snapshot(repository)?;
    if snapshot.merging || snapshot.entries.iter().any(GitEntry::is_conflicted) {
        Ok(GitResult::Done(format!(
            "Merge stopped with conflicts: {detail}"
        )))
    } else {
        Err(format!("Git merge failed: {detail}"))
    }
}

fn git_resolve_conflict(
    repository: &Path,
    path: &str,
    choice: ConflictChoice,
) -> Result<GitResult, String> {
    validate_repo_path(path)?;
    match choice {
        ConflictChoice::Ours => {
            git_output(repository, &["checkout", "--ours", "--", path])?;
            git_output(repository, &["add", "--", path])?;
        }
        ConflictChoice::Theirs => {
            git_output(repository, &["checkout", "--theirs", "--", path])?;
            git_output(repository, &["add", "--", path])?;
        }
        ConflictChoice::MarkResolved => {
            git_output(repository, &["add", "-A", "--", path])?;
        }
    }
    Ok(GitResult::Done(format!("Resolved conflict in {path}")))
}

fn git_unstage_entry(repository: &Path, entry: &GitEntry) -> Result<(), String> {
    let mut paths = vec![entry.path.as_str()];
    if let Some(original) = &entry.original {
        paths.push(original);
    }
    let has_head = git_output(repository, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok();
    let mut args = if has_head {
        vec!["reset", "-q", "HEAD", "--"]
    } else {
        vec!["rm", "--cached", "-q", "--"]
    };
    args.extend(paths);
    git_output(repository, &args)?;
    Ok(())
}

fn git_status(workspace: &Path) -> Result<GitResult, String> {
    git_snapshot(workspace).map(GitResult::Status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_renames_and_rejects_unsafe_paths() {
        let entries =
            parse_git_status(b"R  new name.txt\0old name.txt\0?? unicode-\xc3\xa9.txt\0").unwrap();
        assert_eq!(entries[0].path, "new name.txt");
        assert_eq!(entries[0].original.as_deref(), Some("old name.txt"));
        assert_eq!(entries[1].path, "unicode-é.txt");
        assert!(parse_git_status(b"?? ..\\outside.txt\0").is_err());
    }

    #[test]
    fn branch_snapshot_parses_sync_counts_and_file_states() {
        let output = b"# branch.oid 1234567890123456789012345678901234567890\0# branch.head feature/test\0# branch.upstream origin/feature/test\0# branch.ab +3 -2\0\
1 MM N... 100644 100644 100644 a b file name.txt\0\
2 R. N... 100644 100644 100644 a b R100 new name.txt\0old name.txt\0\
u UU N... 100644 100644 100644 100644 a b c conflict.txt\0\
? untracked.txt\0";
        let snapshot = parse_git_snapshot(PathBuf::from("C:\\repo"), output).unwrap();
        assert_eq!(snapshot.branch, "feature/test");
        assert_eq!(snapshot.upstream.as_deref(), Some("origin/feature/test"));
        assert_eq!((snapshot.ahead, snapshot.behind), (Some(3), Some(2)));
        assert_eq!(
            snapshot
                .entries
                .iter()
                .map(|entry| git_decoration(&entry.status).label)
                .collect::<Vec<_>>(),
            ["M", "R", "!", "U"]
        );
        assert_eq!(
            snapshot.entries[1].original.as_deref(),
            Some("old name.txt")
        );
        assert!(
            git_decoration(&snapshot.entries[0].status)
                .description
                .contains("Staged: modified; working tree: modified")
        );
    }

    #[test]
    fn unborn_and_detached_heads_do_not_invent_upstream_counts() {
        let unborn = parse_git_snapshot(
            PathBuf::from("C:\\repo"),
            b"# branch.oid (initial)\0# branch.head master\0",
        )
        .unwrap();
        assert_eq!(unborn.branch, "master");
        assert!(unborn.oid.is_none());
        assert!(unborn.upstream.is_none());
        let detached = parse_git_snapshot(
            PathBuf::from("C:\\repo"),
            b"# branch.oid 1234567890123456789012345678901234567890\0# branch.head (detached)\0",
        )
        .unwrap();
        assert_eq!(detached.branch, "(detached)");
        assert!(detached.ahead.is_none());
    }

    #[test]
    fn commit_branch_switch_merge_and_conflict_resolution_work_in_isolated_repository() {
        let root = env::temp_dir().join(format!(
            "nova-git-flow-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let repo = root.join("repo");
        let template = root.join("template");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&template).unwrap();
        let template_arg = format!("--template={}", template.display());
        git_output(&repo, &["init", "-q", &template_arg]).unwrap();
        git_output(&repo, &["config", "user.name", "Nova test"]).unwrap();
        git_output(&repo, &["config", "user.email", "nova-test@example.invalid"]).unwrap();
        git_output(&repo, &["config", "commit.gpgsign", "false"]).unwrap();

        fs::write(repo.join("base.txt"), "base\n").unwrap();
        git_output(&repo, &["add", "--", "base.txt"]).unwrap();
        let initial_branch = git_snapshot(&repo).unwrap().branch;
        assert!(matches!(
            git_commit(&repo, "initial commit").unwrap(),
            GitResult::Committed(_)
        ));
        let initial = git_snapshot(&repo).unwrap();
        assert!(initial.entries.is_empty());
        assert!(initial.branches.contains(&initial_branch));

        assert!(matches!(
            git_create_branch(&repo, "feature").unwrap(),
            GitResult::Done(_)
        ));
        assert_eq!(git_snapshot(&repo).unwrap().branch, "feature");
        fs::write(repo.join("feature.txt"), "feature\n").unwrap();
        git_output(&repo, &["add", "--", "feature.txt"]).unwrap();
        git_commit(&repo, "feature commit").unwrap();
        assert!(matches!(
            git_switch_branch(&repo, &initial_branch).unwrap(),
            GitResult::Done(_)
        ));
        assert!(!repo.join("feature.txt").exists());
        assert!(matches!(
            git_merge_branch(&repo, "feature").unwrap(),
            GitResult::Done(_)
        ));
        assert!(repo.join("feature.txt").exists());

        assert!(matches!(
            git_create_branch(&repo, "conflict-left").unwrap(),
            GitResult::Done(_)
        ));
        fs::write(repo.join("conflict.txt"), "left\n").unwrap();
        git_output(&repo, &["add", "--", "conflict.txt"]).unwrap();
        git_commit(&repo, "left side").unwrap();
        git_switch_branch(&repo, &initial_branch).unwrap();
        git_create_branch(&repo, "conflict-right").unwrap();
        fs::write(repo.join("conflict.txt"), "right\n").unwrap();
        git_output(&repo, &["add", "--", "conflict.txt"]).unwrap();
        git_commit(&repo, "right side").unwrap();

        let merged = git_merge_branch(&repo, "conflict-left").unwrap();
        assert!(
            matches!(&merged, GitResult::Done(message) if message.contains("conflict")),
            "expected merge conflict result"
        );
        let conflicted = git_snapshot(&repo).unwrap();
        assert!(conflicted.merging);
        let conflict = conflicted
            .entries
            .iter()
            .find(|entry| entry.path == "conflict.txt")
            .expect("conflicted file entry");
        assert!(conflict.is_conflicted());
        assert!(!conflict.is_staged());

        git_resolve_conflict(&repo, "conflict.txt", ConflictChoice::Theirs).unwrap();
        assert_eq!(
            fs::read_to_string(repo.join("conflict.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "left\n"
        );
        let resolved = git_snapshot(&repo).unwrap();
        assert!(resolved.merging);
        assert!(
            resolved
                .entries
                .iter()
                .all(|entry| !entry.is_conflicted())
        );
        assert!(
            resolved
                .entries
                .iter()
                .any(|entry| entry.path == "conflict.txt" && entry.is_staged())
        );
        assert!(matches!(
            git_commit(&repo, "resolve conflict").unwrap(),
            GitResult::Committed(_)
        ));
        let completed = git_snapshot(&repo).unwrap();
        assert!(!completed.merging);
        assert!(completed.entries.is_empty());
        assert!(validate_branch_name(&repo, "--force").is_err());
        assert!(validate_branch_name(&repo, "../outside").is_err());
        assert!(git_switch_branch(&repo, "--force").is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn git_status_diff_and_explicit_stage_in_isolated_repository() {
        let root = env::temp_dir().join(format!(
            "nova-git-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        git_output(&root, &["init", "-q"]).unwrap();
        fs::write(root.join("spaced file.txt"), "hello\n").unwrap();
        let GitResult::Status(snapshot) = git_status(&root).unwrap() else {
            panic!("status expected")
        };
        let repo = snapshot.repository;
        let entries = snapshot.entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].status, "??");
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&root).unwrap();
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            editor.poll_git_overview(&ctx);
            if editor.git_overview.snapshot.is_some() || editor.git_overview.error.is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "Git status timed out");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            editor.git_overview.error.is_none(),
            "{:?}",
            editor.git_overview.error
        );
        assert_eq!(
            editor
                .git_decoration(&repo.join("spaced file.txt"))
                .unwrap()
                .label,
            "U"
        );
        git_output(&repo, &["add", "-A", "--", &entries[0].path]).unwrap();
        let diff = git_output(
            &repo,
            &[
                "diff",
                "--cached",
                "--no-color",
                "--no-ext-diff",
                "--",
                &entries[0].path,
            ],
        )
        .unwrap();
        assert!(String::from_utf8(diff).unwrap().contains("+hello"));
        let GitResult::Status(snapshot) = git_status(&root).unwrap() else {
            panic!("status expected")
        };
        assert!(snapshot.entries[0].status.starts_with('A'));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn confirmed_push_updates_only_the_configured_local_test_remote() {
        let root = env::temp_dir().join(format!(
            "nova-push-test-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let work = root.join("work");
        let remote = root.join("remote.git");
        let template = root.join("empty-template");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir(&template).unwrap();
        let template_arg = format!("--template={}", template.display());
        git_output(
            &root,
            &[
                "init",
                "--bare",
                "-q",
                &template_arg,
                remote.to_str().unwrap(),
            ],
        )
        .unwrap();
        git_output(&work, &["init", "-q", &template_arg]).unwrap();
        git_output(&work, &["symbolic-ref", "HEAD", "refs/heads/feature/nova"]).unwrap();
        fs::write(work.join("tracked.txt"), "committed\n").unwrap();
        git_output(&work, &["add", "--", "tracked.txt"]).unwrap();
        git_output(&work, &[
            "-c", "user.name=Nova test", "-c", "user.email=nova-test@example.invalid",
            "-c", "commit.gpgsign=false", "commit", "-q", "-m",
            "test commit\n\nCo-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
        ]).unwrap();
        let initial = git_snapshot(&work).unwrap();
        assert!(initial.oid.is_some());
        assert!(initial.upstream.is_none());
        git_output(
            &work,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        )
        .unwrap();
        git_output(
            &work,
            &[
                "config",
                &format!("branch.{}.remote", initial.branch),
                "origin",
            ],
        )
        .unwrap();
        git_output(
            &work,
            &[
                "config",
                &format!("branch.{}.merge", initial.branch),
                &format!("refs/heads/{}", initial.branch),
            ],
        )
        .unwrap();
        fs::write(work.join("tracked.txt"), "not committed\n").unwrap();
        fs::write(work.join("new.txt"), "not staged\n").unwrap();
        let snapshot = git_snapshot(&work).unwrap();
        assert!(
            snapshot
                .entries
                .iter()
                .any(|entry| entry.path == "new.txt" && entry.status == "??")
        );
        assert!(
            snapshot
                .entries
                .iter()
                .any(|entry| entry.path == "tracked.txt" && entry.status == " M")
        );
        let workspace = work.canonicalize().unwrap();
        let target = resolve_push_target(
            &workspace,
            &snapshot.repository,
            &snapshot.branch,
            snapshot.oid.as_deref().unwrap(),
        )
        .unwrap();
        push_target(&target).unwrap();
        let pushed = git_output(
            &root,
            &[
                "--git-dir",
                remote.to_str().unwrap(),
                "show",
                &format!("{}:tracked.txt", target.remote_ref),
            ],
        )
        .unwrap();
        assert_eq!(pushed, b"committed\n");
        assert_eq!(
            fs::read_to_string(work.join("tracked.txt")).unwrap(),
            "not committed\n"
        );
        assert!(
            git_snapshot(&work)
                .unwrap()
                .entries
                .iter()
                .any(|entry| entry.path == "new.txt" && entry.status == "??")
        );
        git_output(
            &work,
            &[
                "config",
                &format!("branch.{}.merge", snapshot.branch),
                "refs/heads/other",
            ],
        )
        .unwrap();
        assert!(
            push_target(&target)
                .unwrap_err()
                .contains("upstream changed")
        );
        git_output(
            &work,
            &[
                "config",
                &format!("branch.{}.merge", snapshot.branch),
                &target.remote_ref,
            ],
        )
        .unwrap();
        git_output(&work, &["add", "--", "tracked.txt"]).unwrap();
        git_output(&work, &[
            "-c", "user.name=Nova test", "-c", "user.email=nova-test@example.invalid",
            "-c", "commit.gpgsign=false", "commit", "-q", "-m",
            "outgoing change\n\nCo-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
        ]).unwrap();
        let ahead = git_snapshot(&work).unwrap();
        assert_eq!(ahead.ahead, Some(1));
        assert!(ahead.outgoing_error.is_none(), "{:?}", ahead.outgoing_error);
        assert_eq!(ahead.outgoing, ["tracked.txt"]);
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&work).unwrap();
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            editor.poll_git_overview(&ctx);
            if editor.git_overview.snapshot.is_some() || editor.git_overview.error.is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "Git overview timed out");
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            editor
                .git_decoration(&snapshot.repository.join("tracked.txt"))
                .unwrap()
                .label,
            "↑"
        );
        assert_eq!(
            editor
                .git_decoration(&snapshot.repository.join("new.txt"))
                .unwrap()
                .label,
            "U"
        );
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.horizontal(|ui| editor.show_git_status_buttons(ui, &ctx));
        });
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape, egui::Shape::Text(text) if text.galley.job.text.contains(&ahead.branch)
        )));
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape, egui::Shape::Text(text) if text.galley.job.text.contains("Push")
        )));
        output.textures_delta.clear();
        assert!(push_target(&target).unwrap_err().contains("branch changed"));
        fs::remove_dir_all(root).unwrap();
    }
}

impl EditorApp {
    pub(super) fn request_git_refresh(&mut self) {
        self.git_overview.refresh_requested = true;
    }

    pub(super) fn git_decoration(&self, path: &Path) -> Option<&GitDecoration> {
        self.git_overview.decorations.get(path)
    }

    pub(super) fn poll_git_overview(&mut self, ctx: &egui::Context) {
        let workspace = self.workspace.root().map(Path::to_path_buf);
        if self.git_overview.workspace != workspace {
            self.git_overview = GitOverview {
                workspace: workspace.clone(),
                ..GitOverview::default()
            };
        }
        let result =
            self.git_overview
                .receiver
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(result) => Some(result),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err("Git status worker stopped unexpectedly".into()))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                });
        if let Some(result) = result {
            self.git_overview.receiver = None;
            match result {
                Ok(mut snapshot) => {
                    self.git_overview.decorations = snapshot
                        .entries
                        .iter()
                        .map(|entry| {
                            (
                                snapshot.repository.join(&entry.path),
                                git_decoration(&entry.status),
                            )
                        })
                        .collect();
                    for path in &snapshot.outgoing {
                        let decoration = self
                            .git_overview
                            .decorations
                            .entry(snapshot.repository.join(path))
                            .or_insert_with(|| GitDecoration {
                                label: String::new(),
                                description: String::new(),
                                color: self.palette.accent,
                            });
                        decoration.label.push('↑');
                        if !decoration.description.is_empty() {
                            decoration.description.push('\n');
                        }
                        decoration.description.push_str("Outgoing committed changes relative to the last known upstream merge base.");
                    }
                    snapshot.entries.clear();
                    snapshot.outgoing.clear();
                    self.git_overview.snapshot = Some(snapshot);
                    self.git_overview.error = None;
                }
                Err(error) => {
                    self.git_overview.snapshot = None;
                    self.git_overview.decorations.clear();
                    self.git_overview.error = Some(error);
                }
            }
        }
        let due = self.git_overview.refresh_requested
            || self
                .git_overview
                .last_checked
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(15));
        if due && self.git_overview.receiver.is_none() {
            if let Some(root) = workspace {
                let (sender, receiver) = mpsc::channel();
                let ctx = ctx.clone();
                self.git_overview.receiver = Some(receiver);
                self.git_overview.last_checked = Some(Instant::now());
                self.git_overview.refresh_requested = false;
                thread::spawn(move || {
                    let _ = sender.send(git_snapshot(&root));
                    ctx.request_repaint();
                });
            }
        }
    }

    pub(super) fn schedule_git_overview(&self, ctx: &egui::Context) {
        let workspace = self.workspace.root().map(Path::to_path_buf);
        if self.git_overview.workspace != workspace {
            ctx.request_repaint();
        } else if self.git_overview.receiver.is_none()
            && let Some(last_checked) = self.git_overview.last_checked
        {
            ctx.request_repaint_after(
                Duration::from_secs(15).saturating_sub(last_checked.elapsed()),
            );
        }
    }

    fn start_push_task(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce() -> Result<PushResult, String> + Send + 'static,
    ) {
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        self.git_push.receiver = Some(receiver);
        thread::spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
    }

    pub(super) fn poll_git_push(&mut self) {
        let result =
            self.git_push
                .receiver
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(result) => Some(result),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err("Git push worker stopped unexpectedly".into()))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                });
        if let Some(result) = result {
            self.git_push.receiver = None;
            match result {
                Ok(PushResult::Prepared(target)) => {
                    if self.workspace.root() == Some(target.workspace.as_path()) {
                        self.git_push.confirmation = Some(target);
                    } else {
                        self.status = "Push cancelled: workspace changed".into();
                    }
                }
                Ok(PushResult::Pushed { branch, workspace }) => {
                    self.status = format!("Pushed {branch} from {}", workspace.display());
                    self.request_git_refresh();
                }
                Err(error) => {
                    self.status = format!("Git push failed: {error}");
                    self.git_push.error = Some(error);
                    self.request_git_refresh();
                }
            }
        }
    }

    pub(super) fn show_git_status_buttons(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(snapshot) = self.git_overview.snapshot.as_ref() else {
            if self.git_overview.workspace.is_some() {
                let label = if self.git_overview.receiver.is_some() {
                    "Git ..."
                } else {
                    "Git ?"
                };
                let tip = self
                    .git_overview
                    .error
                    .as_deref()
                    .unwrap_or("Checking Git status");
                if status_bar_button(
                    ui,
                    label,
                    StatusBarIcon::Dot(self.palette.muted),
                    None,
                    true,
                    &self.palette,
                )
                .on_hover_text(tip)
                .clicked()
                {
                    self.open_git_panel(ctx);
                }
            }
            return;
        };
        let upstream = snapshot
            .upstream
            .clone()
            .unwrap_or_else(|| "No upstream configured".into());
        let outgoing_error = snapshot.outgoing_error.clone();
        let counts = match (snapshot.ahead, snapshot.behind) {
            (Some(ahead), Some(behind)) => format!(" ↑{ahead} ↓{behind}"),
            _ if snapshot.upstream.is_some() => " ↑? ↓?".into(),
            _ => String::new(),
        };
        let branch = if snapshot.branch == "(detached)" {
            "detached HEAD".to_owned()
        } else {
            snapshot.branch.clone()
        };
        let enabled = snapshot.oid.is_some()
            && snapshot.upstream.is_some()
            && snapshot.branch != "(detached)"
            && self.git_push.receiver.is_none()
            && self.git_push.confirmation.is_none()
            && self.git_push.error.is_none()
            && self.git_overview.receiver.is_none();
        let push_tip = if snapshot.branch == "(detached)" {
            "Cannot push a detached HEAD"
        } else if snapshot.oid.is_none() {
            "Create a commit before pushing"
        } else if snapshot.upstream.is_none() {
            "Configure an upstream branch before pushing"
        } else if self.git_push.receiver.is_some() {
            "Git push operation in progress"
        } else {
            "Push the current commit to its configured upstream"
        };
        if status_bar_button(
            ui,
            "↑ Push",
            StatusBarIcon::None,
            None,
            enabled,
            &self.palette,
        )
        .on_hover_text(push_tip)
        .clicked()
        {
            let Some(workspace) = self.git_overview.workspace.clone() else {
                return;
            };
            let repository = snapshot.repository.clone();
            let branch = snapshot.branch.clone();
            let Some(oid) = snapshot.oid.clone() else {
                return;
            };
            self.git_push.error = None;
            self.status = "Checking Git push target...".into();
            self.start_push_task(ctx, move || {
                resolve_push_target(&workspace, &repository, &branch, &oid)
                    .map(PushResult::Prepared)
            });
        }
        let response = status_bar_button(
            ui,
            &format!(
                "{branch}{counts}{}",
                if outgoing_error.is_some() { " !" } else { "" }
            ),
            StatusBarIcon::Branch,
            None,
            true,
            &self.palette,
        )
        .on_hover_text(format!(
            "Upstream: {upstream}\nCounts reflect the last fetch. Click for Git status.{}",
            outgoing_error.map_or_else(String::new, |error| format!("\n{error}"))
        ));
        if response.clicked() {
            self.open_git_panel(ctx);
        }
        self.show_inline_blame_button(ui, ctx);
    }

    pub(super) fn git_push_confirmation_open(&self) -> bool {
        self.git_push.confirmation.is_some() || self.git_push.error.is_some()
    }

    pub(super) fn show_push_dialog(&mut self, ctx: &egui::Context) {
        if let Some(error) = self.git_push.error.clone() {
            let palette = self.palette;
            let mut close = false;
            let mut open_git = false;
            let mut copy_error = false;
            let mut open = true;
            egui::Window::new("Git push failed")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(580.0)
                .frame(dialog_frame(&palette))
                .show(ctx, |ui| {
                    ui.set_width(548.0);
                    ui.horizontal(|ui| {
                        dialog_icon_badge(
                            ui,
                            DialogBadgeIcon::Error,
                            palette.error,
                            &palette,
                        );
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Push failed")
                                    .strong()
                                    .size(17.0)
                                    .color(palette.text),
                            );
                            ui.label(
                                RichText::new("Git could not push the current branch.")
                                    .size(11.5)
                                    .color(palette.muted),
                            );
                        });
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                status_mode_badge(ui, "FAILED", palette.error);
                            },
                        );
                    });
                    ui.add_space(10.0);

                    egui::Frame::NONE
                        .fill(topbar_alpha(palette.error, 20))
                        .stroke(egui::Stroke::new(
                            1.0,
                            topbar_alpha(palette.error, 90),
                        ))
                        .corner_radius(egui::CornerRadius::same(9))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                dialog_caps(ui, "GIT OUTPUT", palette.error);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if dialog_small_button(
                                            ui,
                                            "Copy error",
                                            DialogButtonKind::Secondary,
                                            true,
                                            &palette,
                                        )
                                        .clicked()
                                        {
                                            copy_error = true;
                                        }
                                    },
                                );
                            });
                            ui.add_space(5.0);
                            egui::ScrollArea::vertical()
                                .id_salt("git-push-error-scroll")
                                .max_height(200.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(error.as_str())
                                                .monospace()
                                                .size(11.0)
                                                .color(palette.text),
                                        )
                                        .selectable(true)
                                        .wrap(),
                                    );
                                });
                        });
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Check your remote, upstream branch, credentials, and network connection, then try the push again.",
                            )
                            .size(11.5)
                            .color(palette.muted),
                        )
                        .wrap(),
                    );
                    ui.add_space(10.0);
                    dialog_divider(ui, &palette);
                    ui.add_space(8.0);
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if dialog_button(
                                ui,
                                "Open Git panel",
                                DialogButtonKind::Primary,
                                true,
                                &palette,
                            )
                            .clicked()
                            {
                                open_git = true;
                            }
                            if dialog_button(
                                ui,
                                "Close",
                                DialogButtonKind::Secondary,
                                true,
                                &palette,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                        },
                    );
                });
            if copy_error {
                ctx.copy_text(error);
                self.status = "Copied Git push error".into();
            }
            if open_git {
                self.git_push.error = None;
                self.git_push.confirmation = None;
                self.open_git_panel(ctx);
            } else if close
                || !open
                || ctx.input(|input| input.key_pressed(Key::Escape))
            {
                self.git_push.error = None;
            }
            return;
        }
        let Some(target) = self.git_push.confirmation.clone() else {
            return;
        };
        if self.workspace.root() != Some(target.workspace.as_path()) {
            self.git_push.confirmation = None;
            self.status = "Push cancelled: workspace changed".into();
            return;
        }
        let palette = self.palette;
        let short_oid = &target.oid[..target.oid.len().min(12)];
        let mut confirm = false;
        let mut cancel = false;
        let mut open = true;
        egui::Window::new("Confirm Git push")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(552.0)
            .frame(dialog_frame(&palette))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.horizontal(|ui| {
                    dialog_icon_badge(ui, DialogBadgeIcon::Push, palette.accent, &palette);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Push to remote")
                                .strong()
                                .size(17.0)
                                .color(palette.text),
                        );
                        ui.label(
                            RichText::new("Review the target before Nova uploads this commit.")
                                .size(11.5)
                                .color(palette.muted),
                        );
                    });
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            status_mode_badge(ui, "READY", palette.accent);
                        },
                    );
                });
                ui.add_space(10.0);

                dialog_card_frame(&palette).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    dialog_caps(ui, "PUSH TARGET", palette.muted);
                    ui.add_space(6.0);
                    dialog_detail_row(ui, "Branch", &target.branch, &palette);
                    dialog_detail_row(ui, "Commit", short_oid, &palette);
                    dialog_detail_row(ui, "Remote", &target.remote, &palette);
                    dialog_detail_row(ui, "Remote branch", &target.remote_ref, &palette);
                });
                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(topbar_alpha(palette.accent, 18))
                    .stroke(egui::Stroke::new(
                        1.0,
                        topbar_alpha(palette.accent, 80),
                    ))
                    .corner_radius(egui::CornerRadius::same(9))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(12.0, 18.0),
                                Sense::hover(),
                            );
                            ui.painter().circle_filled(
                                Pos2::new(rect.center().x, rect.center().y),
                                2.4,
                                palette.accent,
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "Only committed changes are pushed. This will not stage or commit files.",
                                    )
                                    .size(12.0)
                                    .color(palette.text),
                                )
                                .wrap(),
                            );
                        });
                    });
                ui.add_space(10.0);
                dialog_divider(ui, &palette);
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialog_button(
                        ui,
                        "Push",
                        DialogButtonKind::Primary,
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        confirm = true;
                    }
                    if dialog_button(
                        ui,
                        "Cancel",
                        DialogButtonKind::Secondary,
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        if confirm {
            self.git_push.confirmation = None;
            self.status = "Pushing Git branch...".into();
            self.start_push_task(ctx, move || {
                push_target(&target)?;
                Ok(PushResult::Pushed {
                    branch: target.branch,
                    workspace: target.workspace,
                })
            });
        } else if cancel
            || !open
            || ctx.input(|input| input.key_pressed(Key::Escape))
        {
            self.git_push.confirmation = None;
        }
    }

    fn start_git_task(
        &mut self,
        ctx: &egui::Context,
        task: impl FnOnce() -> Result<GitResult, String> + Send + 'static,
    ) {
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        self.git_panel.error = None;
        self.git_panel.receiver = Some(receiver);
        thread::spawn(move || {
            let _ = sender.send(task());
            ctx.request_repaint();
        });
    }

    pub(super) fn open_git_panel(&mut self, ctx: &egui::Context) {
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace to use Git".into();
            return;
        };
        self.request_git_refresh();
        self.git_panel = GitPanel {
            open: true,
            workspace: Some(root.clone()),
            ..GitPanel::default()
        };
        self.start_git_task(ctx, move || git_status(&root));
    }

    pub(super) fn poll_git_panel(&mut self, ctx: &egui::Context) {
        if self.git_panel.open && self.git_panel.workspace.as_deref() != self.workspace.root() {
            self.git_panel = GitPanel::default();
            self.status = "Git view closed because the workspace changed".into();
            return;
        }
        let result =
            self.git_panel
                .receiver
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(result) => Some(result),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err("Git worker stopped unexpectedly".into()))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                });
        if let Some(result) = result {
            self.git_panel.receiver = None;
            if self.git_panel.workspace.as_deref() != self.workspace.root() {
                self.git_panel = GitPanel::default();
                self.status = "Git view closed because the workspace changed".into();
                return;
            }
            match result {
                Ok(GitResult::Status(snapshot)) => {
                    self.git_panel.repository = Some(snapshot.repository);
                    self.git_panel.branch = snapshot.branch;
                    self.git_panel.branches = snapshot.branches;
                    self.git_panel.merging = snapshot.merging;
                    if self.git_panel.merge_target.is_empty()
                        || self.git_panel.merge_target == self.git_panel.branch
                        || !self
                            .git_panel
                            .branches
                            .contains(&self.git_panel.merge_target)
                    {
                        self.git_panel.merge_target = self
                            .git_panel
                            .branches
                            .iter()
                            .find(|branch| **branch != self.git_panel.branch)
                            .cloned()
                            .unwrap_or_default();
                    }
                    self.git_panel.entries = snapshot.entries;
                }
                Ok(GitResult::Diff(diff)) => self.git_panel.diff = diff,
                Ok(GitResult::Committed(message)) => {
                    self.git_panel.commit_message.clear();
                    self.finish_git_panel_action(ctx, &message);
                }
                Ok(GitResult::Done(message)) => {
                    self.finish_git_panel_action(ctx, &message);
                }
                Err(error) => self.git_panel.error = Some(error),
            }
        }
    }

    fn finish_git_panel_action(&mut self, ctx: &egui::Context, message: &str) {
        self.status = format!("Git: {message}");
        self.git_panel.error = None;
        self.request_git_refresh();
        if let Some(root) = self.git_panel.workspace.clone() {
            self.start_git_task(ctx, move || git_status(&root));
        }
    }

    fn apply_git_panel_action(&mut self, ctx: &egui::Context, action: GitPanelAction) {
        let Some(root) = self
            .git_panel
            .repository
            .clone()
            .or_else(|| self.git_panel.workspace.clone())
        else {
            self.status = "Git: no repository is open".into();
            return;
        };
        match action {
            GitPanelAction::OpenWorkbench => {
                self.git_panel.open = false;
                self.open_git_workbench(ctx);
            }
            GitPanelAction::Refresh => {
                self.git_panel.error = None;
                self.git_panel.diff.clear();
                self.request_git_refresh();
                self.start_git_task(ctx, move || git_status(&root));
            }
            GitPanelAction::Open(path) => self.open_path(path),
            GitPanelAction::SwitchBranch(branch) => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || git_switch_branch(&root, &branch));
            }
            GitPanelAction::CreateBranch(branch) => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || git_create_branch(&root, &branch));
            }
            GitPanelAction::Merge(branch) => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || git_merge_branch(&root, &branch));
            }
            GitPanelAction::AbortMerge => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || {
                    git_output(&root, &["merge", "--abort"])?;
                    Ok(GitResult::Done("Merge aborted".into()))
                });
            }
            GitPanelAction::Commit => {
                let message = self.git_panel.commit_message.clone();
                self.git_panel.error = None;
                self.start_git_task(ctx, move || git_commit(&root, &message));
            }
            GitPanelAction::StageAll => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || {
                    git_output(&root, &["add", "-A", "--", "."])?;
                    Ok(GitResult::Done("Staged all changes".into()))
                });
            }
            GitPanelAction::Stage(entry) => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || {
                    let mut paths = vec![entry.path.as_str()];
                    if let Some(original) = &entry.original {
                        paths.push(original);
                    }
                    let mut args = vec!["add", "-A", "--"];
                    args.extend(paths);
                    git_output(&root, &args)?;
                    Ok(GitResult::Done(format!("Staged {}", entry.path)))
                });
            }
            GitPanelAction::Unstage(entry) => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || {
                    git_unstage_entry(&root, &entry)?;
                    Ok(GitResult::Done(format!("Unstaged {}", entry.path)))
                });
            }
            GitPanelAction::Diff { entry, staged } => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || {
                    let mut paths = vec![entry.path.as_str()];
                    if let Some(original) = &entry.original {
                        paths.push(original);
                    }
                    if entry.status == "??" && !staged {
                        Ok(GitResult::Diff(
                            "Untracked file: stage it to view its staged Git diff.".into(),
                        ))
                    } else {
                        let mut args = vec!["diff", "--no-color", "--no-ext-diff"];
                        if staged {
                            args.push("--cached");
                        }
                        args.push("--");
                        args.extend(paths);
                        let bytes = git_output(&root, &args)?;
                        let mut text = String::from_utf8_lossy(&bytes).into_owned();
                        if text.len() > 256_000 {
                            let mut end = 256_000;
                            while !text.is_char_boundary(end) {
                                end -= 1;
                            }
                            text.truncate(end);
                            text.push_str("\n[Diff truncated]");
                        }
                        if text.is_empty() {
                            text = "No diff for this selection.".into();
                        }
                        Ok(GitResult::Diff(text))
                    }
                });
            }
            GitPanelAction::Resolve { path, choice } => {
                self.git_panel.error = None;
                self.start_git_task(ctx, move || git_resolve_conflict(&root, &path, choice));
            }
        }
    }

    pub(super) fn show_git_panel(&mut self, ctx: &egui::Context) {
        let mut visible = self.git_panel.open;
        let mut action: Option<GitPanelAction> = None;
        let palette = self.palette;
        let busy = self.git_panel.receiver.is_some();
        let staged_count = self
            .git_panel
            .entries
            .iter()
            .filter(|entry| entry.is_staged())
            .count();
        let conflict_count = self
            .git_panel
            .entries
            .iter()
            .filter(|entry| entry.is_conflicted())
            .count();
        let mut copied_error: Option<String> = None;
        egui::Window::new("Git")
            .open(&mut visible)
            .default_size([920.0, 680.0])
            .min_width(760.0)
            .frame(dialog_frame(&palette))
            .show(ctx, |ui| {
                let panel = &mut self.git_panel;
                let branch_label = match panel.branch.as_str() {
                    "" => "(unknown)",
                    "(detached)" => "detached HEAD",
                    branch => branch,
                };
                let (status_label, status_color) = if busy {
                    ("GIT RUNNING", palette.warning)
                } else if panel.merging {
                    ("MERGING", palette.warning)
                } else if conflict_count > 0 {
                    ("CONFLICTS", palette.warning)
                } else if panel.entries.is_empty() {
                    ("CLEAN", palette.insert)
                } else {
                    ("CHANGES", palette.accent)
                };
                ui.horizontal(|ui| {
                    dialog_icon_badge(
                        ui,
                        DialogBadgeIcon::Branch,
                        palette.accent,
                        &palette,
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Git")
                                .strong()
                                .size(17.0)
                                .color(palette.text),
                        );
                        let subtitle = panel
                            .repository
                            .as_ref()
                            .and_then(|path| path.file_name())
                            .map(|name| {
                                format!("Repository · {}", name.to_string_lossy())
                            })
                            .unwrap_or_else(|| {
                                "Branch, commit, and working tree controls".to_owned()
                            });
                        let subtitle = ui.label(
                            RichText::new(subtitle).size(11.5).color(palette.muted),
                        );
                        if let Some(repository) = panel.repository.as_ref() {
                            subtitle.on_hover_text(repository.display().to_string());
                        }
                    });
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            status_mode_badge(ui, status_label, status_color);
                            if dialog_small_button(
                                ui,
                                "Workbench",
                                DialogButtonKind::Secondary,
                                !busy,
                                &palette,
                            )
                            .on_hover_text(
                                "Open sync, conflict merging, commit, branch, tag, stash, history, worktree, and repository tools",
                            )
                            .clicked()
                            {
                                action = Some(GitPanelAction::OpenWorkbench);
                            }
                        },
                    );
                });
                ui.add_space(8.0);
                dialog_divider(ui, &palette);
                ui.add_space(10.0);

                let body_height = (ui.available_height() - 2.0).max(220.0);
                egui::ScrollArea::vertical()
                    .id_salt("git-panel-body")
                    .max_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        dialog_card_frame(&palette).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                dialog_caps(ui, "BRANCH & MERGE", palette.muted);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if busy {
                                            ui.label(
                                                RichText::new("Running Git...")
                                                    .size(11.0)
                                                    .color(palette.accent),
                                            );
                                        }
                                    },
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Current").size(11.0).color(palette.muted),
                                );
                                ui.add_enabled_ui(!busy, |ui| {
                                    egui::ComboBox::from_id_salt("git-branch-select")
                                        .selected_text(branch_label)
                                        .show_ui(ui, |ui| {
                                            for branch in &panel.branches {
                                                if ui
                                                    .selectable_label(
                                                        *branch == panel.branch,
                                                        branch,
                                                    )
                                                    .clicked()
                                                    && *branch != panel.branch
                                                {
                                                    action = Some(
                                                        GitPanelAction::SwitchBranch(
                                                            branch.clone(),
                                                        ),
                                                    );
                                                }
                                            }
                                        });
                                });
                                if dialog_small_button(
                                    ui,
                                    "Refresh",
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    &palette,
                                )
                                .clicked()
                                {
                                    action = Some(GitPanelAction::Refresh);
                                }
                            });
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("New branch")
                                        .size(11.0)
                                        .color(palette.muted),
                                );
                                let new_branch_response = dialog_input_frame(&palette)
                                    .show(ui, |ui| {
                                        ui.add_enabled(
                                            !busy,
                                            egui::TextEdit::singleline(
                                                &mut panel.new_branch,
                                            )
                                            .frame(egui::Frame::NONE)
                                            .hint_text("feature/name")
                                            .desired_width(170.0),
                                        )
                                    })
                                    .inner;
                                add_text_edit_context_menu(
                                    &new_branch_response,
                                    ui.ctx(),
                                    &panel.new_branch,
                                );
                                let can_create =
                                    !busy && !panel.new_branch.trim().is_empty();
                                let create_clicked = dialog_small_button(
                                    ui,
                                    "Create & switch",
                                    DialogButtonKind::Secondary,
                                    can_create,
                                    &palette,
                                )
                                .clicked();
                                let create = can_create
                                    && (create_clicked
                                        || (new_branch_response.lost_focus()
                                            && ui.input(|input| {
                                                input.key_pressed(Key::Enter)
                                            })));
                                if create {
                                    action = Some(GitPanelAction::CreateBranch(
                                        panel.new_branch.trim().to_owned(),
                                    ));
                                }
                            });
                            let merge_targets: Vec<String> = panel
                                .branches
                                .iter()
                                .filter(|branch| **branch != panel.branch)
                                .cloned()
                                .collect();
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Merge").size(11.0).color(palette.muted),
                                );
                                ui.add_enabled_ui(
                                    !busy && !merge_targets.is_empty() && !panel.merging,
                                    |ui| {
                                        egui::ComboBox::from_id_salt("git-merge-select")
                                            .selected_text(if panel.merge_target.is_empty() {
                                                "Select branch"
                                            } else {
                                                panel.merge_target.as_str()
                                            })
                                            .show_ui(ui, |ui| {
                                                for branch in &merge_targets {
                                                    if ui
                                                        .selectable_label(
                                                            *branch == panel.merge_target,
                                                            branch,
                                                        )
                                                        .clicked()
                                                    {
                                                        panel.merge_target =
                                                            branch.clone();
                                                    }
                                                }
                                            });
                                    },
                                );
                                let can_merge = !busy
                                    && !panel.merging
                                    && !panel.merge_target.is_empty()
                                    && merge_targets.contains(&panel.merge_target);
                                if dialog_small_button(
                                    ui,
                                    "Merge into current",
                                    DialogButtonKind::Secondary,
                                    can_merge,
                                    &palette,
                                )
                                .on_hover_text(
                                    "Merge the selected local branch into the current branch",
                                )
                                .clicked()
                                {
                                    action = Some(GitPanelAction::Merge(
                                        panel.merge_target.clone(),
                                    ));
                                }
                                if panel.merging
                                    && dialog_small_button(
                                        ui,
                                        "Abort merge",
                                        DialogButtonKind::Danger,
                                        !busy,
                                        &palette,
                                    )
                                    .clicked()
                                {
                                    action = Some(GitPanelAction::AbortMerge);
                                }
                            });
                            if panel.merging {
                                let detail = if conflict_count > 0 {
                                    format!(" — {conflict_count} conflicted file(s)")
                                } else {
                                    String::new()
                                };
                                ui.add_space(6.0);
                                egui::Frame::NONE
                                    .fill(topbar_alpha(palette.warning, 18))
                                    .stroke(egui::Stroke::new(
                                        1.0,
                                        topbar_alpha(palette.warning, 85),
                                    ))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "Merge in progress{detail}. Resolve conflicts, stage the resolutions and commit, or abort."
                                                ))
                                                .size(11.5)
                                                .color(palette.text),
                                            )
                                            .wrap(),
                                        );
                                    });
                            }
                        });
                        ui.add_space(8.0);

                        dialog_card_frame(&palette).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                dialog_caps(ui, "COMMIT", palette.muted);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if conflict_count > 0 {
                                            status_mode_badge(
                                                ui,
                                                &format!("{conflict_count} CONFLICTS"),
                                                palette.warning,
                                            );
                                        }
                                        status_mode_badge(
                                            ui,
                                            &format!("{staged_count} STAGED"),
                                            if staged_count > 0 {
                                                palette.accent
                                            } else {
                                                palette.muted
                                            },
                                        );
                                    },
                                );
                            });
                            ui.add_space(6.0);
                            let commit_response = dialog_input_frame(&palette)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(
                                        egui::TextEdit::multiline(
                                            &mut panel.commit_message,
                                        )
                                        .frame(egui::Frame::NONE)
                                        .desired_rows(2)
                                        .desired_width(f32::INFINITY)
                                        .hint_text(
                                            "Commit message (commits staged changes only)",
                                        ),
                                    )
                                })
                                .inner;
                            add_text_edit_context_menu(
                                &commit_response,
                                ui.ctx(),
                                &panel.commit_message,
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                let can_commit = !busy
                                    && !panel.commit_message.trim().is_empty()
                                    && staged_count > 0
                                    && conflict_count == 0;
                                if dialog_small_button(
                                    ui,
                                    "Commit staged",
                                    DialogButtonKind::Primary,
                                    can_commit,
                                    &palette,
                                )
                                .on_hover_text("Commit only the staged changes")
                                .clicked()
                                {
                                    action = Some(GitPanelAction::Commit);
                                }
                                if dialog_small_button(
                                    ui,
                                    "Stage all",
                                    DialogButtonKind::Secondary,
                                    !busy && !panel.entries.is_empty(),
                                    &palette,
                                )
                                .on_hover_text(
                                    "Stage all repository changes, including untracked files",
                                )
                                .clicked()
                                {
                                    action = Some(GitPanelAction::StageAll);
                                }
                            });
                            if let Some(error) = panel.error.as_deref() {
                                ui.add_space(8.0);
                                egui::Frame::NONE
                                    .fill(topbar_alpha(palette.error, 18))
                                    .stroke(egui::Stroke::new(
                                        1.0,
                                        topbar_alpha(palette.error, 85),
                                    ))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            dialog_caps(ui, "GIT ERROR", palette.error);
                                            ui.with_layout(
                                                egui::Layout::right_to_left(
                                                    egui::Align::Center,
                                                ),
                                                |ui| {
                                                    if dialog_small_button(
                                                        ui,
                                                        "Copy",
                                                        DialogButtonKind::Secondary,
                                                        true,
                                                        &palette,
                                                    )
                                                    .clicked()
                                                    {
                                                        copied_error =
                                                            Some(error.to_owned());
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(error)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(palette.text),
                                            )
                                            .selectable(true)
                                            .wrap(),
                                        );
                                    });
                            }
                        });
                        ui.add_space(8.0);

                        ui.horizontal(|ui| {
                            dialog_caps(ui, "CHANGES", palette.muted);
                            if !panel.entries.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "{} file{}",
                                        panel.entries.len(),
                                        if panel.entries.len() == 1 { "" } else { "s" }
                                    ))
                                    .size(11.0)
                                    .color(palette.muted),
                                );
                            }
                        });
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .id_salt("git-files")
                            .max_height(220.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                if panel.entries.is_empty() {
                                    dialog_card_frame(&palette)
                                        .fill(palette.bg)
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(
                                                RichText::new("No changes.")
                                                    .size(12.0)
                                                    .color(palette.muted),
                                            );
                                        });
                                }
                                for entry in &panel.entries {
                                    let status_color = if entry.is_conflicted() {
                                        palette.error
                                    } else if entry.status == "??" {
                                        palette.warning
                                    } else if entry.is_staged() {
                                        palette.insert
                                    } else {
                                        palette.accent
                                    };
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(egui::Stroke::new(
                                            1.0,
                                            topbar_alpha(palette.border, 150),
                                        ))
                                        .corner_radius(egui::CornerRadius::same(8))
                                        .inner_margin(egui::Margin::symmetric(10, 8))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal_wrapped(|ui| {
                                                let code = entry.status.trim();
                                                dialog_tag(
                                                    ui,
                                                    if code.is_empty() { "?" } else { code },
                                                    status_color,
                                                );
                                                ui.label(
                                                    RichText::new(&entry.path)
                                                        .strong()
                                                        .size(12.0)
                                                        .color(palette.text),
                                                );
                                                if let Some(original) = &entry.original {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "from {original}"
                                                        ))
                                                        .size(11.0)
                                                        .color(palette.muted),
                                                    );
                                                }
                                            });
                                            ui.add_space(6.0);
                                            ui.horizontal_wrapped(|ui| {
                                                let enabled = !busy;
                                                if entry.is_conflicted() {
                                                    if dialog_small_button(
                                                        ui,
                                                        "Open",
                                                        DialogButtonKind::Secondary,
                                                        enabled,
                                                        &palette,
                                                    )
                                                    .clicked()
                                                        && let Some(repository) =
                                                            panel.repository.as_ref()
                                                    {
                                                        action = Some(GitPanelAction::Open(
                                                            repository.join(&entry.path),
                                                        ));
                                                    }
                                                    if dialog_small_button(
                                                        ui,
                                                        "Use ours",
                                                        DialogButtonKind::Secondary,
                                                        enabled,
                                                        &palette,
                                                    )
                                                    .on_hover_text(
                                                        "Take the current branch version and stage it",
                                                    )
                                                    .clicked()
                                                    {
                                                        action =
                                                            Some(GitPanelAction::Resolve {
                                                                path: entry.path.clone(),
                                                                choice: ConflictChoice::Ours,
                                                            });
                                                    }
                                                    if dialog_small_button(
                                                        ui,
                                                        "Use theirs",
                                                        DialogButtonKind::Secondary,
                                                        enabled,
                                                        &palette,
                                                    )
                                                    .on_hover_text(
                                                        "Take the merged branch version and stage it",
                                                    )
                                                    .clicked()
                                                    {
                                                        action =
                                                            Some(GitPanelAction::Resolve {
                                                                path: entry.path.clone(),
                                                                choice: ConflictChoice::Theirs,
                                                            });
                                                    }
                                                    if dialog_small_button(
                                                        ui,
                                                        "Mark resolved",
                                                        DialogButtonKind::Secondary,
                                                        enabled,
                                                        &palette,
                                                    )
                                                    .on_hover_text(
                                                        "Stage the file as manually resolved",
                                                    )
                                                    .clicked()
                                                    {
                                                        action =
                                                            Some(GitPanelAction::Resolve {
                                                                path: entry.path.clone(),
                                                                choice: ConflictChoice::MarkResolved,
                                                            });
                                                    }
                                                } else {
                                                    if dialog_small_button(
                                                        ui,
                                                        "Unstaged diff",
                                                        DialogButtonKind::Secondary,
                                                        enabled,
                                                        &palette,
                                                    )
                                                    .clicked()
                                                    {
                                                        action =
                                                            Some(GitPanelAction::Diff {
                                                                entry: entry.clone(),
                                                                staged: false,
                                                            });
                                                    }
                                                    if dialog_small_button(
                                                        ui,
                                                        "Staged diff",
                                                        DialogButtonKind::Secondary,
                                                        enabled,
                                                        &palette,
                                                    )
                                                    .clicked()
                                                    {
                                                        action =
                                                            Some(GitPanelAction::Diff {
                                                                entry: entry.clone(),
                                                                staged: true,
                                                            });
                                                    }
                                                    if dialog_small_button(
                                                        ui,
                                                        "Stage",
                                                        DialogButtonKind::Secondary,
                                                        enabled,
                                                        &palette,
                                                    )
                                                    .clicked()
                                                    {
                                                        action = Some(
                                                            GitPanelAction::Stage(
                                                                entry.clone(),
                                                            ),
                                                        );
                                                    }
                                                    if entry.is_staged()
                                                        && dialog_small_button(
                                                            ui,
                                                            "Unstage",
                                                            DialogButtonKind::Secondary,
                                                            enabled,
                                                            &palette,
                                                        )
                                                        .clicked()
                                                    {
                                                        action = Some(
                                                            GitPanelAction::Unstage(
                                                                entry.clone(),
                                                            ),
                                                        );
                                                    }
                                                }
                                            });
                                        });
                                    ui.add_space(6.0);
                                }
                            });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            dialog_caps(ui, "DIFF", palette.muted);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !panel.diff.is_empty() {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} lines",
                                                panel.diff.lines().count()
                                            ))
                                            .size(11.0)
                                            .color(palette.muted),
                                        );
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);
                        dialog_card_frame(&palette)
                            .fill(palette.bg)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                egui::ScrollArea::both()
                                    .id_salt("git-diff")
                                    .max_height(180.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        if panel.diff.is_empty() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(
                                                        "Select a file diff to preview changes here.",
                                                    )
                                                    .size(11.5)
                                                    .color(palette.muted),
                                                ),
                                            );
                                        } else {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(panel.diff.as_str())
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(palette.text),
                                                )
                                                .selectable(true),
                                            );
                                        }
                                    });
                            });
                    });
            });
        self.git_panel.open = visible;
        if let Some(error) = copied_error {
            ctx.copy_text(error);
            self.status = "Copied Git error".into();
        }
        if let Some(action) = action {
            self.apply_git_panel_action(ctx, action);
        }
    }
}
