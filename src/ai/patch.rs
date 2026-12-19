use crate::ai::safety::{is_within_workspace, validate_write_path};
use similar::{DiffOp, TextDiff};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn split_inclusive(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchHunk {
    pub index: usize,
    pub old_start: usize,
    pub old_end: usize,
    pub new_start: usize,
    pub new_end: usize,
    pub old_lines: Vec<String>,
    pub new_lines: Vec<String>,
    pub accepted: bool,
}

impl PatchHunk {
    pub fn summary(&self) -> String {
        let location = self.old_start + 1;
        if self.old_lines.is_empty() {
            format!("+{} line(s) at line {location}", self.new_lines.len())
        } else if self.new_lines.is_empty() {
            format!("-{} line(s) at line {location}", self.old_lines.len())
        } else {
            format!(
                "~{} line(s) at line {location}",
                self.old_lines.len().max(self.new_lines.len())
            )
        }
    }
}

#[derive(Clone, Debug)]
pub struct FilePatchProposal {
    pub path: PathBuf,
    pub relative: String,
    pub original: Option<String>,
    pub proposed: String,
    pub crlf: bool,
    pub hunks: Vec<PatchHunk>,
    pub stale_reason: Option<String>,
}

impl FilePatchProposal {
    pub fn new(
        workspace: &Path,
        relative: &str,
        original: Option<String>,
        proposed: String,
    ) -> Result<Self, String> {
        let (path, relative) = validate_write_path(workspace, relative)?;
        let crlf = original
            .as_deref()
            .is_some_and(|text| text.contains("\r\n"));
        let original = original.map(|text| normalize_newlines(&text));
        let proposed = normalize_newlines(&proposed);
        let mut proposal = Self {
            path,
            relative,
            original,
            proposed,
            crlf,
            hunks: Vec::new(),
            stale_reason: None,
        };
        proposal.rebuild_hunks();
        Ok(proposal)
    }

    pub fn from_workspace(
        workspace: &Path,
        relative: &str,
        original: Option<&str>,
        proposed: &str,
    ) -> Result<Self, String> {
        Self::new(
            workspace,
            relative,
            original.map(str::to_owned),
            proposed.to_owned(),
        )
    }

    pub fn set_crlf(&mut self, crlf: bool) {
        self.crlf = crlf;
    }

    pub fn is_new_file(&self) -> bool {
        self.original.is_none()
    }

    fn rebuild_hunks(&mut self) {
        self.rebuild_hunks_preserving(&[]);
    }

    fn rebuild_hunks_preserving(&mut self, rejected: &[(usize, usize, Vec<String>)]) {
        let original = self.original.as_deref().unwrap_or("");
        let old_lines = split_inclusive(original);
        let new_lines = split_inclusive(&self.proposed);
        let diff = TextDiff::from_slices(old_lines.as_slice(), new_lines.as_slice());
        self.hunks = diff
            .ops()
            .iter()
            .filter(|op| !matches!(op, DiffOp::Equal { .. }))
            .enumerate()
            .map(|(index, op)| {
                let old_range = op.old_range();
                let new_range = op.new_range();
                let old_hunk_lines: Vec<String> = old_lines[old_range.clone()]
                    .iter()
                    .map(|line| (*line).to_owned())
                    .collect();
                let accepted = !rejected.iter().any(|(start, end, lines)| {
                    old_range.start == *start && old_range.end == *end && old_hunk_lines == *lines
                });
                PatchHunk {
                    index,
                    old_start: old_range.start,
                    old_end: old_range.end,
                    new_start: new_range.start,
                    new_end: new_range.end,
                    old_lines: old_hunk_lines,
                    new_lines: new_lines[new_range.clone()]
                        .iter()
                        .map(|line| (*line).to_owned())
                        .collect(),
                    accepted,
                }
            })
            .collect();
    }

    pub fn update_proposed(&mut self, content: &str) {
        let rejected: Vec<(usize, usize, Vec<String>)> = self
            .hunks
            .iter()
            .filter(|hunk| !hunk.accepted)
            .map(|hunk| (hunk.old_start, hunk.old_end, hunk.old_lines.clone()))
            .collect();
        self.proposed = normalize_newlines(content);
        self.rebuild_hunks_preserving(&rejected);
    }

    pub fn hunk_count(&self) -> usize {
        self.hunks.len()
    }

    pub fn accepted_hunk_count(&self) -> usize {
        self.hunks.iter().filter(|hunk| hunk.accepted).count()
    }

    pub fn set_hunk_accepted(&mut self, index: usize, accepted: bool) -> bool {
        if let Some(hunk) = self.hunks.get_mut(index) {
            hunk.accepted = accepted;
            true
        } else {
            false
        }
    }

    pub fn toggle_hunk(&mut self, index: usize) -> bool {
        if let Some(hunk) = self.hunks.get_mut(index) {
            hunk.accepted = !hunk.accepted;
            true
        } else {
            false
        }
    }

    pub fn accept_all_hunks(&mut self) {
        for hunk in &mut self.hunks {
            hunk.accepted = true;
        }
    }

    pub fn reject_all_hunks(&mut self) {
        for hunk in &mut self.hunks {
            hunk.accepted = false;
        }
    }

    pub fn selected_content(&self) -> String {
        let original = self.original.as_deref().unwrap_or("");
        let old_lines = split_inclusive(original);
        let mut output = String::new();
        let mut cursor = 0_usize;
        for hunk in &self.hunks {
            if hunk.old_start > cursor {
                for line in &old_lines[cursor..hunk.old_start.min(old_lines.len())] {
                    output.push_str(line);
                }
            }
            if hunk.accepted {
                for line in &hunk.new_lines {
                    output.push_str(line);
                }
            } else {
                for line in &old_lines[hunk.old_start.min(old_lines.len())..hunk.old_end.min(old_lines.len())] {
                    output.push_str(line);
                }
            }
            cursor = hunk.old_end.max(cursor);
        }
        if cursor < old_lines.len() {
            for line in &old_lines[cursor..] {
                output.push_str(line);
            }
        }
        output
    }

    pub fn has_selected_changes(&self) -> bool {
        let selected = self.selected_content();
        match &self.original {
            Some(original) => selected != *original,
            None => !selected.is_empty(),
        }
    }

    pub fn is_stale(&self) -> bool {
        self.stale_reason.is_some()
    }

    pub fn revalidate(&mut self, workspace: &Path) -> Result<(), String> {
        let (path, relative) = validate_write_path(workspace, &self.relative)?;
        self.path = path;
        self.relative = relative;
        let stale = match &self.original {
            Some(original) => match fs::read(&self.path) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(text) => {
                        if normalize_newlines(&text) != *original {
                            Some(
                                "File changed on disk after the proposal was created; review the updated contents"
                                    .to_owned(),
                            )
                        } else {
                            if text.contains("\r\n") {
                                self.crlf = true;
                            }
                            None
                        }
                    }
                    Err(_) => Some("File is no longer valid UTF-8 text".to_owned()),
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Some("File was deleted after the proposal was created".to_owned())
                }
                Err(error) => Some(format!("Could not read file before applying: {error}")),
            },
            None => {
                if fs::symlink_metadata(&self.path).is_ok() {
                    Some("A file already exists at this path; no longer safe to create".to_owned())
                } else {
                    None
                }
            }
        };
        match stale {
            Some(reason) => {
                self.stale_reason = Some(reason.clone());
                Err(reason)
            }
            None => {
                self.stale_reason = None;
                Ok(())
            }
        }
    }
}

fn atomic_write_file(path: &Path, content: &str, relative: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Could not resolve parent for {relative}"))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("nova-ai");
    let temporary = parent.join(format!(
        ".{file_name}.nova-ai-{}-{}.tmp",
        std::process::id(),
        ATOMIC_WRITE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    if let Err(error) = fs::write(&temporary, content) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("Could not write {relative}: {error}"));
    }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("Could not write {relative}: {error}"));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedFile {
    pub path: PathBuf,
    pub relative: String,
    pub existed: bool,
    pub previous: Option<String>,
    pub applied: String,
}

#[derive(Clone, Debug)]
pub struct ApplyTransaction {
    pub workspace: PathBuf,
    pub files: Vec<AppliedFile>,
    pub reverted: bool,
}

impl ApplyTransaction {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn revert(&mut self) -> Result<(), String> {
        if self.reverted {
            return Ok(());
        }
        let mut errors = Vec::new();
        for entry in self.files.iter().rev() {
            if !is_within_workspace(&self.workspace, &entry.path) {
                errors.push(format!(
                    "Refusing to revert '{}' outside the workspace",
                    entry.relative
                ));
                continue;
            }
            if entry.existed {
                if let Some(parent) = entry.path.parent() {
                    if let Err(error) = fs::create_dir_all(parent) {
                        errors.push(format!("Could not restore {}: {error}", entry.relative));
                        continue;
                    }
                }
                if let Err(error) = atomic_write_file(
                    &entry.path,
                    entry.previous.as_deref().unwrap_or(""),
                    &entry.relative,
                ) {
                    errors.push(error.replacen("Could not write", "Could not restore", 1));
                }
            } else {
                match fs::remove_file(&entry.path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => errors.push(format!(
                        "Could not remove '{}' while reverting: {error}",
                        entry.relative
                    )),
                }
            }
        }
        if errors.is_empty() {
            self.reverted = true;
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

pub fn apply_proposal_set(
    files: &mut [FilePatchProposal],
    workspace: &Path,
) -> Result<ApplyTransaction, String> {
    if files.is_empty() {
        return Ok(ApplyTransaction {
            workspace: workspace.to_path_buf(),
            files: Vec::new(),
            reverted: false,
        });
    }
    for file in files.iter_mut() {
        file.revalidate(workspace)?;
    }
    let mut planned: Vec<(PathBuf, String, String, bool, Option<String>, String)> = Vec::new();
    for file in files.iter() {
        let selected = file.selected_content();
        if !file.has_selected_changes() {
            continue;
        }
        let mut content = selected;
        if file.crlf {
            content = content.replace('\n', "\r\n");
        }
        let previous = if file.path.exists() {
            Some(
                fs::read_to_string(&file.path)
                    .map_err(|error| format!("Could not read {}: {error}", file.relative))?,
            )
        } else {
            None
        };
        let existed = previous.is_some();
        planned.push((
            file.path.clone(),
            file.relative.clone(),
            content.clone(),
            existed,
            previous,
            content,
        ));
    }
    if planned.is_empty() {
        return Ok(ApplyTransaction {
            workspace: workspace.to_path_buf(),
            files: Vec::new(),
            reverted: false,
        });
    }
    let mut applied: Vec<AppliedFile> = Vec::new();
    for (path, relative, content, existed, previous, applied_content) in planned {
        let write_result = (|| -> Result<(), String> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("Could not create parent for {relative}: {error}"))?;
            }
            atomic_write_file(&path, &content, &relative)
        })();
        if let Err(error) = write_result {
            let mut rollback = ApplyTransaction {
                workspace: workspace.to_path_buf(),
                files: std::mem::take(&mut applied),
                reverted: false,
            };
            let rollback_error = rollback.revert().err();
            return Err(match rollback_error {
                Some(rollback_error) => format!("{error}; rollback also failed: {rollback_error}"),
                None => error,
            });
        }
        applied.push(AppliedFile {
            path,
            relative,
            existed,
            previous,
            applied: applied_content,
        });
    }
    Ok(ApplyTransaction {
        workspace: workspace.to_path_buf(),
        files: applied,
        reverted: false,
    })
}

#[derive(Default)]
pub struct AiApplyHistory {
    next_id: u64,
    transactions: Vec<(u64, ApplyTransaction)>,
}

impl AiApplyHistory {
    pub fn record(&mut self, transaction: ApplyTransaction) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.transactions.push((id, transaction));
        id
    }

    pub fn can_undo(&self) -> bool {
        self.transactions.iter().any(|(_, transaction)| !transaction.reverted)
    }

    pub fn undo_last(&mut self) -> Result<u64, String> {
        for (id, transaction) in self.transactions.iter_mut().rev() {
            if transaction.reverted {
                continue;
            }
            transaction.revert()?;
            return Ok(*id);
        }
        Err("No applied AI edit transaction to undo".into())
    }

    pub fn latest(&self) -> Option<&ApplyTransaction> {
        self.transactions.last().map(|(_, transaction)| transaction)
    }

    pub fn latest_undoable(&self) -> Option<&ApplyTransaction> {
        self.transactions
            .iter()
            .rev()
            .find(|(_, transaction)| !transaction.reverted)
            .map(|(_, transaction)| transaction)
    }

    pub fn len(&self) -> usize {
        self.transactions.len()
    }

    pub fn clear(&mut self) {
        self.transactions.clear();
    }
}

pub fn file_changes_for_review(files: &[FilePatchProposal]) -> Vec<(String, bool, usize, usize)> {
    files
        .iter()
        .map(|file| {
            (
                file.relative.clone(),
                file.is_new_file(),
                file.accepted_hunk_count(),
                file.hunk_count(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-ai-patch-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    #[test]
    fn hunks_can_be_accepted_or_rejected_individually() {
        let workspace = temp_dir("hunks");
        let original = "line1\nline2\nline3\nline4\nline5\n";
        let proposed = "line1\nline2 changed\nline3\nline4\nline5 changed\n";
        let mut proposal =
            FilePatchProposal::new(&workspace, "demo.txt", Some(original.into()), proposed.into())
                .unwrap();
        assert_eq!(proposal.hunk_count(), 2);
        assert_eq!(proposal.selected_content(), proposed);

        assert!(proposal.set_hunk_accepted(1, false));
        assert_eq!(
            proposal.selected_content(),
            "line1\nline2 changed\nline3\nline4\nline5\n"
        );
        assert!(proposal.toggle_hunk(0));
        assert_eq!(proposal.selected_content(), original);
        assert!(!proposal.has_selected_changes());
        proposal.accept_all_hunks();
        assert_eq!(proposal.selected_content(), proposed);
        proposal.reject_all_hunks();
        assert_eq!(proposal.selected_content(), original);
        assert!(!proposal.set_hunk_accepted(99, true));
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn edit_before_apply_rebuilds_hunks_and_preserves_accepted_edits() {
        let workspace = temp_dir("edit");
        fs::write(workspace.join("main.rs"), "fn main() {\n    old();\n}\n").unwrap();
        let mut proposal = FilePatchProposal::new(
            &workspace,
            "main.rs",
            Some(fs::read_to_string(workspace.join("main.rs")).unwrap()),
            "fn main() {\n    from_ai();\n}\n".into(),
        )
        .unwrap();
        assert_eq!(proposal.hunk_count(), 1);
        proposal.update_proposed("fn main() {\n    edited();\n}\n");
        assert_eq!(proposal.hunks[0].new_lines.join(""), "    edited();\n");
        assert!(proposal.hunks[0].accepted);
        let mut set = vec![proposal];
        let transaction = apply_proposal_set(&mut set, &workspace).unwrap();
        assert_eq!(
            fs::read_to_string(workspace.join("main.rs")).unwrap(),
            "fn main() {\n    edited();\n}\n"
        );
        assert_eq!(transaction.files.len(), 1);
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn apply_revalidates_conflicts_and_new_file_collisions() {
        let workspace = temp_dir("conflict");
        let path = workspace.join("notes.txt");
        fs::write(&path, "one\ntwo\n").unwrap();
        let mut existing = FilePatchProposal::new(
            &workspace,
            "notes.txt",
            Some("one\ntwo\n".into()),
            "one\nchanged\n".into(),
        )
        .unwrap();
        let mut new_file = FilePatchProposal::new(
            &workspace,
            "created.txt",
            None,
            "new content\n".into(),
        )
        .unwrap();

        fs::write(&path, "one\ntwo\nthree\n").unwrap();
        let mut set = vec![existing.clone(), new_file.clone()];
        let error = apply_proposal_set(&mut set, &workspace).unwrap_err();
        assert!(error.contains("changed on disk"), "{error}");
        assert!(set[0].is_stale());
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntwo\nthree\n");

        existing.revalidate(&workspace).unwrap_err();
        fs::write(workspace.join("created.txt"), "already here\n").unwrap();
        new_file.revalidate(&workspace).unwrap_err();
        assert!(new_file.stale_reason.as_deref().unwrap().contains("already exists"));
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn apply_groups_files_into_undo_transaction_and_rejects_outside_workspace() {
        let workspace = temp_dir("transaction");
        fs::write(workspace.join("a.txt"), "alpha\r\nbeta\r\n").unwrap();
        fs::write(workspace.join("b.txt"), "keep\nold\n").unwrap();
        let mut files = vec![
            FilePatchProposal::new(
                &workspace,
                "a.txt",
                Some("alpha\r\nbeta\r\n".into()),
                "alpha\nBETA\n".into(),
            )
            .unwrap(),
            FilePatchProposal::new(
                &workspace,
                "b.txt",
                Some("keep\nold\n".into()),
                "keep\nnew\n".into(),
            )
            .unwrap(),
            FilePatchProposal::new(&workspace, "dir/c.txt", None, "created\n".into()).unwrap(),
        ];
        let mut history = AiApplyHistory::default();
        let transaction = apply_proposal_set(&mut files, &workspace).unwrap();
        assert_eq!(transaction.files.len(), 3);
        assert_eq!(fs::read_to_string(workspace.join("a.txt")).unwrap(), "alpha\r\nBETA\r\n");
        assert_eq!(fs::read_to_string(workspace.join("dir/c.txt")).unwrap(), "created\n");
        history.record(transaction);
        assert!(history.can_undo());
        let id = history.undo_last().unwrap();
        assert_eq!(id, 1);
        assert!(!history.can_undo());
        assert_eq!(
            fs::read_to_string(workspace.join("a.txt")).unwrap(),
            "alpha\r\nbeta\r\n"
        );
        assert_eq!(fs::read_to_string(workspace.join("b.txt")).unwrap(), "keep\nold\n");
        assert!(!workspace.join("dir/c.txt").exists());
        assert!(history.undo_last().is_err());

        assert!(FilePatchProposal::new(&workspace, "../escape.txt", None, "x".into()).is_err());
        assert!(FilePatchProposal::new(&workspace, ".git/config", None, "x".into()).is_err());
        assert!(FilePatchProposal::new(&workspace, ".env", None, "x".into()).is_err());
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn update_proposed_preserves_rejected_state_for_matching_hunks() {
        let workspace = temp_dir("reject-preserve");
        let original = "line1\nline2\nline3\nline4\nline5\n";
        fs::write(workspace.join("a.txt"), original).unwrap();
        let mut proposal =
            FilePatchProposal::from_workspace(&workspace, "a.txt", Some(original), "line1\nline2 changed\nline3\nline4\nline5 edited\n")
                .unwrap();
        assert_eq!(proposal.hunks.len(), 2);
        proposal.hunks[0].accepted = false;
        proposal.update_proposed("line1\nline2 updated\nline3\nline4\nline5 edited\n");
        assert_eq!(proposal.hunks.len(), 2);
        assert!(!proposal.hunks[0].accepted);
        assert!(proposal.hunks[1].accepted);
        assert!(proposal.proposed.contains("line2 updated"), "{}", proposal.proposed);
        let selected = proposal.selected_content();
        assert!(selected.contains("line2\n"), "{selected}");
        assert!(!selected.contains("line2 updated"), "{selected}");
        assert!(selected.contains("line5 edited"), "{selected}");
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn apply_preserves_crlf_from_disk_and_rolls_back_partial_writes() {
        let workspace = temp_dir("crlf-rollback");
        fs::write(workspace.join("crlf.txt"), "alpha\r\nbeta\r\n").unwrap();
        let mut proposal = FilePatchProposal::from_workspace(
            &workspace,
            "crlf.txt",
            Some("alpha\nbeta\n"),
            "alpha\nBETA\n",
        )
        .unwrap();
        proposal.set_crlf(true);
        assert!(proposal.crlf);
        let mut files = vec![proposal];
        apply_proposal_set(&mut files, &workspace).unwrap();
        assert_eq!(
            fs::read_to_string(workspace.join("crlf.txt")).unwrap(),
            "alpha\r\nBETA\r\n"
        );
        fs::write(workspace.join("first.txt"), "old\n").unwrap();
        fs::write(workspace.join("blocker"), "file\n").unwrap();
        let mut files = vec![
            FilePatchProposal::new(&workspace, "first.txt", Some("old\n".into()), "new\n".into())
                .unwrap(),
            FilePatchProposal::new(
                &workspace,
                "blocker/child.txt",
                None,
                "child\n".into(),
            )
            .unwrap(),
        ];
        let error = apply_proposal_set(&mut files, &workspace).unwrap_err();
        assert!(!error.is_empty());
        assert_eq!(fs::read_to_string(workspace.join("first.txt")).unwrap(), "old\n");
        assert!(!workspace.join("blocker/child.txt").exists());
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn rejecting_all_hunks_skips_creating_new_file() {
        let workspace = temp_dir("skip-new");
        let mut new_file =
            FilePatchProposal::new(&workspace, "created.txt", None, "line\n".into()).unwrap();
        new_file.reject_all_hunks();
        let mut set = vec![new_file];
        let transaction = apply_proposal_set(&mut set, &workspace).unwrap();
        assert!(transaction.is_empty());
        assert!(!workspace.join("created.txt").exists());
        fs::remove_dir_all(workspace).unwrap();
    }
}
