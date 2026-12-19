use super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct CommitNode {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub date: String,
    pub refs: Vec<RefDecoration>,
    pub subject: String,
    pub body: String,
    pub lane: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RefDecoration {
    pub name: String,
    pub kind: RefKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RefKind {
    Head,
    Branch,
    Remote,
    Tag,
}

pub(crate) fn parse_decorations(raw: &str) -> Vec<RefDecoration> {
    let mut refs = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|part| !part.is_empty()) {
        if let Some(rest) = part.strip_prefix("HEAD -> ") {
            refs.push(RefDecoration {
                name: "HEAD".into(),
                kind: RefKind::Head,
            });
            refs.push(RefDecoration {
                name: rest.to_owned(),
                kind: RefKind::Branch,
            });
        } else if part == "HEAD" {
            refs.push(RefDecoration {
                name: "HEAD".into(),
                kind: RefKind::Head,
            });
        } else if let Some(tag) = part.strip_prefix("tag: ") {
            refs.push(RefDecoration {
                name: tag.to_owned(),
                kind: RefKind::Tag,
            });
        } else if part.contains('/') {
            refs.push(RefDecoration {
                name: part.to_owned(),
                kind: RefKind::Remote,
            });
        } else {
            refs.push(RefDecoration {
                name: part.to_owned(),
                kind: RefKind::Branch,
            });
        }
    }
    refs
}

pub(crate) fn parse_commit_log(bytes: &[u8]) -> Vec<CommitNode> {
    let text = String::from_utf8_lossy(bytes);
    let mut nodes = Vec::new();
    for record in text.split('\x1e') {
        let record = record.trim_start_matches(['\r', '\n']);
        if record.is_empty() {
            continue;
        }
        let mut fields = record.split('\x1f');
        let Some(oid) = fields.next() else {
            continue;
        };
        let oid = oid.trim().to_owned();
        if oid.is_empty() || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let parents = fields
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .filter(|parent| !parent.is_empty())
            .map(str::to_owned)
            .collect();
        let author = fields.next().unwrap_or_default().to_owned();
        let email = fields.next().unwrap_or_default().to_owned();
        let date = fields.next().unwrap_or_default().to_owned();
        let refs = parse_decorations(fields.next().unwrap_or_default());
        let subject = fields.next().unwrap_or_default().to_owned();
        let body = fields.next().unwrap_or_default().trim().to_owned();
        nodes.push(CommitNode {
            oid,
            parents,
            author,
            email,
            date,
            refs,
            subject,
            body,
            lane: 0,
        });
    }
    layout_graph(&mut nodes);
    nodes
}

pub(crate) fn layout_graph(nodes: &mut [CommitNode]) {
    let mut lanes: Vec<Option<String>> = Vec::new();
    for node in nodes {
        let lane = lanes
            .iter()
            .position(|value| value.as_deref() == Some(node.oid.as_str()))
            .unwrap_or_else(|| {
                lanes
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or_else(|| {
                        lanes.push(None);
                        lanes.len() - 1
                    })
            });
        node.lane = lane;
        if lane >= lanes.len() {
            lanes.resize(lane + 1, None);
        }
        let first_parent = node.parents.first().cloned();
        lanes[lane] = first_parent;
        for parent in node.parents.iter().skip(1) {
            if !lanes.iter().any(|value| value.as_deref() == Some(parent.as_str())) {
                if let Some(empty) = lanes.iter().position(Option::is_none) {
                    lanes[empty] = Some(parent.clone());
                } else {
                    lanes.push(Some(parent.clone()));
                }
            }
        }
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
    }
}

pub(crate) fn commit_graph(repo: &Path, limit: usize) -> Result<Vec<CommitNode>, String> {
    let limit = limit.clamp(1, 500).to_string();
    let output = run_git(
        repo,
        &[
            "log",
            "--all",
            "--topo-order",
            "--decorate=short",
            "--date=iso-strict",
            &format!("--max-count={limit}"),
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1f%B%x1e",
        ],
    )?;
    Ok(parse_commit_log(&output))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CommitFileChange {
    pub status: String,
    pub path: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CommitDetails {
    pub node: Option<CommitNode>,
    pub files: Vec<CommitFileChange>,
    pub diff_stat: String,
    pub diff: String,
}

pub(crate) fn parse_commit_files(bytes: &[u8]) -> Vec<CommitFileChange> {
    let mut records = bytes.split(|byte| *byte == 0);
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        if record.is_empty() {
            break;
        }
        let status = String::from_utf8_lossy(record).trim().to_owned();
        let Some(path) = records.next() else {
            break;
        };
        let path = String::from_utf8_lossy(path).into_owned();
        if path.is_empty() {
            continue;
        }
        files.push(CommitFileChange {
            status,
            path,
        });
    }
    files
}

pub(crate) fn commit_details(repo: &Path, oid: &str) -> Result<CommitDetails, String> {
    let oid = resolve_commit(repo, oid)?;
    let log = run_git(
        repo,
        &[
            "show",
            "-s",
            "--decorate=short",
            "--date=iso-strict",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1f%B%x1e",
            &oid,
        ],
    )?;
    let node = parse_commit_log(&log).into_iter().next();
    let files_raw = run_git(
        repo,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-z",
            "--root",
            &oid,
        ],
    )?;
    let files = parse_commit_files(&files_raw);
    let diff_stat = run_git_text(
        repo,
        &["show", "--stat", "--format=", "--no-color", "--no-ext-diff", &oid],
    )?;
    let diff_bytes = run_git(
        repo,
        &[
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--first-parent",
            &oid,
        ],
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
    Ok(CommitDetails {
        node,
        files,
        diff_stat,
        diff,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BlameLine {
    pub line: u32,
    pub original_line: u32,
    pub oid: String,
    pub author: String,
    pub date: String,
    pub summary: String,
    pub filename: String,
    pub content: String,
}

pub(crate) fn format_unix_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let (hour, minute, second) = (time / 3600, (time % 3600) / 60, time % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

pub(crate) fn parse_blame_porcelain(text: &str) -> Vec<BlameLine> {
    let mut lines = Vec::new();
    let mut oid = String::new();
    let mut original_line = 0u32;
    let mut line_number = 0u32;
    let mut author = String::new();
    let mut author_time = None;
    let mut summary = String::new();
    let mut filename = String::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(content) = raw.strip_prefix('\t') {
            lines.push(BlameLine {
                line: line_number,
                original_line,
                oid: oid.clone(),
                author: author.clone(),
                date: author_time
                    .map(format_unix_utc)
                    .unwrap_or_default(),
                summary: summary.clone(),
                filename: filename.clone(),
                content: content.to_owned(),
            });
            oid.clear();
            continue;
        }
        let mut parts = raw.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        if matches!(first.len(), 40 | 64)
            && first.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            oid = first.to_owned();
            original_line = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            line_number = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            author.clear();
            author_time = None;
            summary.clear();
            filename.clear();
            continue;
        }
        if let Some(value) = raw.strip_prefix("author ") {
            author = value.to_owned();
        } else if let Some(value) = raw.strip_prefix("author-time ") {
            author_time = value.trim().parse::<i64>().ok();
        } else if let Some(value) = raw.strip_prefix("summary ") {
            summary = value.to_owned();
        } else if let Some(value) = raw.strip_prefix("filename ") {
            filename = value.to_owned();
        }
    }
    lines
}

pub(crate) fn blame_file(
    repo: &Path,
    path: &str,
    start: Option<u32>,
    end: Option<u32>,
) -> Result<Vec<BlameLine>, String> {
    validate_relative(path)?;
    let mut args = vec!["blame", "--line-porcelain"];
    let range;
    if let (Some(start), Some(end)) = (start, end) {
        if start == 0 || end < start {
            return Err("Invalid blame line range".into());
        }
        range = format!("-L{start},{end}");
        args.push(&range);
    }
    args.push("--");
    args.push(path);
    let output = run_git(repo, &args)?;
    let lines = parse_blame_porcelain(&String::from_utf8_lossy(&output));
    Ok(lines)
}

pub(crate) fn line_history(
    repo: &Path,
    path: &str,
    line: u32,
) -> Result<Vec<CommitNode>, String> {
    validate_relative(path)?;
    if line == 0 {
        return Err("Line numbers start at 1".into());
    }
    let range = format!("-L{line},{line}:{path}");
    let output = run_git(
        repo,
        &[
            "log",
            &range,
            "--no-color",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1e",
        ],
    )?;
    let text = String::from_utf8_lossy(&output);
    let mut nodes = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches(['\r', '\x1e']);
        let Some((candidate, _)) = line.split_once('\x1f') else {
            continue;
        };
        if !matches!(candidate.len(), 40 | 64)
            || !candidate.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            continue;
        }
        let mut fields = line.split('\x1f');
        let Some(oid) = fields.next() else { continue };
        let mut node = CommitNode {
            oid: oid.to_owned(),
            ..CommitNode::default()
        };
        node.parents = fields
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        node.author = fields.next().unwrap_or_default().to_owned();
        node.email = fields.next().unwrap_or_default().to_owned();
        node.date = fields.next().unwrap_or_default().to_owned();
        node.refs = parse_decorations(fields.next().unwrap_or_default());
        node.subject = fields.next().unwrap_or_default().to_owned();
        nodes.push(node);
    }
    layout_graph(&mut nodes);
    Ok(nodes)
}

pub(crate) fn file_history(repo: &Path, path: &str) -> Result<Vec<CommitNode>, String> {
    validate_relative(path)?;
    let output = run_git(
        repo,
        &[
            "log",
            "--follow",
            "--date=iso-strict",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%D%x1f%s%x1f%B%x1e",
            "--",
            path,
        ],
    )?;
    Ok(parse_commit_log(&output))
}
