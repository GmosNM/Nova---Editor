use crate::git::*;
use super::*;
use super::git_workbench_tabs::*;

use std::collections::HashSet;
use std::thread;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum GitTab {
    #[default]
    Sync,
    Changes,
    Commit,
    Branches,
    Tags,
    Stash,
    History,
    Tools,
}

const GIT_TABS: [GitTab; 8] = [
    GitTab::Sync,
    GitTab::Changes,
    GitTab::Commit,
    GitTab::Branches,
    GitTab::Tags,
    GitTab::Stash,
    GitTab::History,
    GitTab::Tools,
];

impl GitTab {
    fn label(self) -> &'static str {
        match self {
            Self::Sync => "Sync",
            Self::Changes => "Changes",
            Self::Commit => "Commit",
            Self::Branches => "Branches",
            Self::Tags => "Tags",
            Self::Stash => "Stash",
            Self::History => "History",
            Self::Tools => "Tools",
        }
    }
}

#[derive(Default)]
pub(super) struct LoadedData {
    repo: Option<PathBuf>,
    status: Option<RepoStatus>,
    branches: Vec<BranchInfo>,
    tags: Vec<TagInfo>,
    stashes: Vec<StashEntry>,
    graph: Vec<CommitNode>,
    remotes: Vec<String>,
    worktrees: Vec<WorktreeInfo>,
    submodules: Vec<SubmoduleInfo>,
    lfs: LfsStatus,
    auth: AuthDiagnostics,
    repositories: Vec<RepoStatus>,
    recent_messages: Vec<String>,
    commit_template: Option<String>,
    warnings: Vec<String>,
}

pub(super) enum WorkMessage {
    Loaded(Box<LoadedData>),
    Diff {
        path: String,
        staged: bool,
        diff: FileDiff,
    },
    Commit(CommitDetails),
    Blame {
        path: String,
        lines: Vec<BlameLine>,
    },
    FileHistory {
        path: String,
        nodes: Vec<CommitNode>,
    },
    LineHistory {
        path: String,
        line: u32,
        nodes: Vec<CommitNode>,
    },
    Conflict(ConflictDocument),
    ConflictUpdated {
        result: OpResult,
        document: ConflictDocument,
    },
    Compared(BranchComparison),
    Op {
        label: String,
        result: OpResult,
    },
}

pub(super) enum WorkAction {
    Refresh,
    Fetch(Option<String>),
    Pull(PullMode),
    Push {
        publish: bool,
        remote: Option<String>,
    },
    Continue(String),
    Abort(String),
    StagePath(String),
    UnstagePath(String),
    DiscardPath(String),
    OpenFile(String),
    LoadDiff {
        path: String,
        staged: bool,
    },
    StageHunk {
        path: String,
        hunk: usize,
    },
    UnstageHunk {
        path: String,
        hunk: usize,
    },
    DiscardHunk {
        path: String,
        hunk: usize,
        line_count: usize,
    },
    StageLines {
        path: String,
        selections: Vec<(usize, Vec<usize>)>,
    },
    UnstageLines {
        path: String,
        selections: Vec<(usize, Vec<usize>)>,
    },
    DiscardLines {
        path: String,
        selections: Vec<(usize, Vec<usize>)>,
        line_count: usize,
    },
    Commit(CommitRequest),
    CommitAndPush {
        request: CommitRequest,
        remote: Option<String>,
        set_upstream: bool,
    },
    CheckoutBranch(String),
    CreateBranch {
        name: String,
        start: Option<String>,
        checkout: bool,
    },
    RenameBranch {
        old: String,
        new: String,
    },
    DeleteBranch {
        name: String,
        force: bool,
    },
    CompareBranch(String),
    SetUpstream {
        branch: String,
        remote: String,
        remote_branch: String,
    },
    CreateTag {
        name: String,
        target: Option<String>,
        message: Option<String>,
    },
    DeleteTag(String),
    PushTag {
        remote: String,
        name: String,
    },
    SaveStash {
        message: String,
        include_untracked: bool,
    },
    ApplyStash(String),
    PopStash(String),
    DropStash(String),
    LoadCommit(String),
    LoadBlame {
        path: String,
        start: Option<u32>,
        end: Option<u32>,
    },
    LoadFileHistory(String),
    LoadLineHistory {
        path: String,
        line: u32,
    },
    OpenConflict(String),
    ResolveConflict {
        path: String,
        block: usize,
        choice: ConflictChoice,
    },
    MarkResolved(String),
    CherryPick(String),
    Revert(String),
    Reset {
        rev: String,
        mode: ResetMode,
    },
    Squash {
        count: usize,
        message: String,
    },
    Reword(String),
    UndoLastCommit,
    CreateWorktree {
        path: PathBuf,
        branch: String,
        create_branch: bool,
    },
    RemoveWorktree(PathBuf),
    OpenFolder(PathBuf),
    SelectRepo(PathBuf),
    UpdateSubmodule(Option<String>),
    OpenSubmodule(String),
    CopyText(String),
}

pub(super) struct ConfirmAction {
    title: String,
    summary: String,
    details: Vec<String>,
    confirm_label: String,
    danger: bool,
    action: WorkAction,
}

struct ConfirmMeta {
    title: String,
    summary: String,
    details: Vec<String>,
    confirm_label: String,
    danger: bool,
}

#[derive(Default)]
pub(super) struct InlineBlameState {
    requested_path: Option<PathBuf>,
    requested_line: u32,
    line: Option<BlameLine>,
    receiver: Option<mpsc::Receiver<(PathBuf, u32, Option<BlameLine>)>>,
}

pub(super) struct GitWorkbench {
    pub open: bool,
    pub tab: GitTab,
    pub(super) workspace: Option<PathBuf>,
    pub(super) repo: Option<PathBuf>,
    pub(super) status: Option<RepoStatus>,
    pub(super) branches: Vec<BranchInfo>,
    pub(super) tags: Vec<TagInfo>,
    pub(super) stashes: Vec<StashEntry>,
    pub(super) graph: Vec<CommitNode>,
    pub(super) remotes: Vec<String>,
    pub(super) worktrees: Vec<WorktreeInfo>,
    pub(super) submodules: Vec<SubmoduleInfo>,
    pub(super) lfs: LfsStatus,
    pub(super) auth: AuthDiagnostics,
    pub(super) repositories: Vec<RepoStatus>,
    pub(super) recent_messages: Vec<String>,
    pub(super) commit_template: Option<String>,
    pub(super) warnings: Vec<String>,
    pub(super) error: Option<String>,
    pub(super) notice: Option<(String, bool)>,
    pub(super) receiver: Option<mpsc::Receiver<Result<WorkMessage, String>>>,
    pub(super) pending: Option<ConfirmAction>,
    pub(super) log: OperationLog,
    pub(super) selected_remote: String,
    // Changes
    pub(super) diff_path: Option<String>,
    pub(super) diff_staged: bool,
    pub(super) selected_diff: Option<FileDiff>,
    pub(super) diff_selection: HashSet<(usize, usize)>,
    pub(super) conflict_path: Option<String>,
    pub(super) conflict: Option<ConflictDocument>,
    // Commit
    pub(super) commit_message: String,
    pub(super) commit_amend: bool,
    pub(super) commit_signoff: bool,
    pub(super) commit_coauthor_name: String,
    pub(super) commit_coauthor_email: String,
    // Branches
    pub(super) new_branch: String,
    pub(super) branch_start: String,
    pub(super) branch_checkout: bool,
    pub(super) rename_old: String,
    pub(super) rename_new: String,
    pub(super) delete_force: bool,
    pub(super) compare_target: String,
    pub(super) comparison: Option<BranchComparison>,
    pub(super) upstream_branch: String,
    pub(super) upstream_remote: String,
    pub(super) upstream_remote_branch: String,
    // Tags
    pub(super) tag_name: String,
    pub(super) tag_target: String,
    pub(super) tag_message: String,
    pub(super) tag_annotated: bool,
    pub(super) tag_push_remote: String,
    // Stash
    pub(super) stash_message: String,
    pub(super) stash_include_untracked: bool,
    // History
    pub(super) selected_commit: Option<String>,
    pub(super) details: Option<CommitDetails>,
    pub(super) blame_path: String,
    pub(super) blame_start: String,
    pub(super) blame_end: String,
    pub(super) blame: Option<(String, Vec<BlameLine>)>,
    pub(super) history_path: String,
    pub(super) history_line: String,
    pub(super) file_history: Option<(String, Vec<CommitNode>)>,
    pub(super) line_history: Option<(String, u32, Vec<CommitNode>)>,
    pub(super) reset_rev: String,
    pub(super) cleanup_count: String,
    pub(super) cleanup_message: String,
    pub(super) reword_message: String,
    // Tools
    pub(super) worktree_path: String,
    pub(super) worktree_branch: String,
    pub(super) worktree_create_branch: bool,
    pub(super) inline: InlineBlameState,
}

impl Default for GitWorkbench {
    fn default() -> Self {
        Self {
            open: false,
            tab: GitTab::Sync,
            workspace: None,
            repo: None,
            status: None,
            branches: Vec::new(),
            tags: Vec::new(),
            stashes: Vec::new(),
            graph: Vec::new(),
            remotes: Vec::new(),
            worktrees: Vec::new(),
            submodules: Vec::new(),
            lfs: LfsStatus::default(),
            auth: AuthDiagnostics::default(),
            repositories: Vec::new(),
            recent_messages: Vec::new(),
            commit_template: None,
            warnings: Vec::new(),
            error: None,
            notice: None,
            receiver: None,
            pending: None,
            log: OperationLog::default(),
            selected_remote: String::new(),
            diff_path: None,
            diff_staged: false,
            selected_diff: None,
            diff_selection: HashSet::new(),
            conflict_path: None,
            conflict: None,
            commit_message: String::new(),
            commit_amend: false,
            commit_signoff: false,
            commit_coauthor_name: String::new(),
            commit_coauthor_email: String::new(),
            new_branch: String::new(),
            branch_start: String::new(),
            branch_checkout: true,
            rename_old: String::new(),
            rename_new: String::new(),
            delete_force: false,
            compare_target: String::new(),
            comparison: None,
            upstream_branch: String::new(),
            upstream_remote: String::new(),
            upstream_remote_branch: String::new(),
            tag_name: String::new(),
            tag_target: String::new(),
            tag_message: String::new(),
            tag_annotated: false,
            tag_push_remote: String::new(),
            stash_message: String::new(),
            stash_include_untracked: false,
            selected_commit: None,
            details: None,
            blame_path: String::new(),
            blame_start: String::new(),
            blame_end: String::new(),
            blame: None,
            history_path: String::new(),
            history_line: String::new(),
            file_history: None,
            line_history: None,
            reset_rev: "HEAD~1".into(),
            cleanup_count: "2".into(),
            cleanup_message: String::new(),
            reword_message: String::new(),
            worktree_path: String::new(),
            worktree_branch: String::new(),
            worktree_create_branch: false,
            inline: InlineBlameState::default(),
        }
    }
}

impl GitWorkbench {
    pub(super) fn new(config_dir: Option<&Path>) -> Self {
        Self {
            log: OperationLog::load(config_dir),
            ..Self::default()
        }
    }

    pub(super) fn confirmation_open(&self) -> bool {
        self.pending.is_some()
    }

    fn busy(&self) -> bool {
        self.receiver.is_some()
    }
}

fn load_workbench_data(
    roots: Vec<PathBuf>,
    requested_repo: Option<PathBuf>,
) -> Result<WorkMessage, String> {
    let mut repositories = discover_repositories(&roots);
    if let Some(repo) = requested_repo.as_ref() {
        let canonical = fs::canonicalize(repo).unwrap_or_else(|_| repo.clone());
        if !repositories.contains(&canonical) {
            repositories.insert(0, canonical);
        }
    }
    let active = requested_repo
        .clone()
        .map(|repo| fs::canonicalize(&repo).unwrap_or(repo))
        .or_else(|| {
            roots
                .iter()
                .find(|root| repository_root(root).is_ok())
                .and_then(|root| repository_root(root).ok())
        })
        .or_else(|| repositories.first().cloned());
    let mut data = LoadedData {
        repo: active.clone(),
        ..LoadedData::default()
    };
    for repo in repositories.iter().take(64) {
        match repo_status(repo) {
            Ok(status) => data.repositories.push(status),
            Err(error) => data.warnings.push(format!("{}: {error}", repo.display())),
        }
    }
    let Some(repo) = active else {
        return Ok(WorkMessage::Loaded(Box::new(data)));
    };
    let status = repo_status(&repo)?;
    data.remotes = list_remotes(&repo).unwrap_or_default();
    data.branches = list_branches(&repo).unwrap_or_default();
    data.tags = list_tags(&repo).unwrap_or_default();
    data.stashes = list_stashes(&repo).unwrap_or_default();
    data.graph = commit_graph(&repo, 120).unwrap_or_default();
    data.worktrees = list_worktrees(&repo).unwrap_or_default();
    data.submodules = submodule_status(&repo).unwrap_or_default();
    data.lfs = lfs_status(&repo);
    data.auth = diagnose_auth(&repo).unwrap_or_default();
    data.recent_messages = recent_commit_messages(&repo, 12).unwrap_or_default();
    data.commit_template = commit_template(&repo);
    data.status = Some(status);
    Ok(WorkMessage::Loaded(Box::new(data)))
}

fn active_relative_path(active: Option<&Path>, repo: Option<&Path>) -> String {
    let (Some(active), Some(repo)) = (active, repo) else {
        return String::new();
    };
    let canonical_repo = fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
    let canonical_active =
        fs::canonicalize(active).unwrap_or_else(|_| active.to_path_buf());
    canonical_active
        .strip_prefix(&canonical_repo)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn inline_blame_task(
    workspace: Option<PathBuf>,
    file: PathBuf,
    line: u32,
) -> (PathBuf, u32, Option<BlameLine>) {
    let Some(workspace) = workspace else {
        return (file, line, None);
    };
    let Ok(repo) = repository_root(&workspace) else {
        return (file, line, None);
    };
    let canonical_file = fs::canonicalize(&file).unwrap_or(file.clone());
    let Ok(relative) = canonical_file.strip_prefix(&repo) else {
        return (file, line, None);
    };
    let relative = relative.to_string_lossy().replace('\\', "/");
    let blame = blame_file(&repo, &relative, Some(line), Some(line))
        .ok()
        .and_then(|mut lines| lines.drain(..).next());
    (file, line, blame)
}

impl EditorApp {
    pub(super) fn open_git_workbench(&mut self, ctx: &egui::Context) {
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace to use Git".into();
            return;
        };
        self.request_git_refresh();
        let selected_remote = self.git_workbench.selected_remote.clone();
        let tab = self.git_workbench.tab;
        let log = OperationLog::load(self.config_dir.as_deref());
        self.git_workbench = GitWorkbench {
            open: true,
            tab,
            workspace: Some(root),
            selected_remote,
            log,
            ..GitWorkbench::default()
        };
        self.start_workbench_full_refresh(ctx);
    }

    #[cfg(test)]
    pub(super) fn git_workbench_busy(&self) -> bool {
        self.git_workbench.busy()
    }

    #[cfg(test)]
    pub(super) fn cancel_pending_workbench_action(&mut self) {
        self.git_workbench.pending = None;
    }

    pub(super) fn open_git_workbench_commit(&mut self, ctx: &egui::Context, oid: &str) {
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            return;
        };
        if !self.git_workbench.open {
            self.git_workbench.open = true;
            self.git_workbench.workspace = Some(root);
            self.start_workbench_full_refresh(ctx);
        }
        self.git_workbench.tab = GitTab::History;
        self.git_workbench.selected_commit = Some(oid.to_owned());
        self.git_workbench.details = None;
        let repo = self.git_workbench.repo.clone();
        let oid = oid.to_owned();
        self.spawn_workbench(
            ctx,
            move || {
                let Some(repo) = repo else {
                    return Err("No Git repository is active".into());
                };
                commit_details(&repo, &oid).map(WorkMessage::Commit)
            },
        );
    }

    fn start_workbench_full_refresh(&mut self, ctx: &egui::Context) {
        if self.git_workbench.receiver.is_some() {
            return;
        }
        let roots = self.workspace.roots().to_vec();
        let Some(workspace) = roots.first().cloned() else {
            return;
        };
        self.git_workbench.workspace = Some(workspace);
        let requested = self.git_workbench.repo.clone();
        self.spawn_workbench(ctx, move || load_workbench_data(roots, requested));
        self.request_git_refresh();
    }

    fn spawn_workbench(
        &mut self,
        ctx: &egui::Context,
        task: impl FnOnce() -> Result<WorkMessage, String> + Send + 'static,
    ) {
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        self.git_workbench.receiver = Some(receiver);
        self.git_workbench.error = None;
        thread::spawn(move || {
            let _ = sender.send(task());
            ctx.request_repaint();
        });
    }

    pub(super) fn poll_git_workbench(&mut self, ctx: &egui::Context) {
        self.poll_inline_blame(ctx);
        let workspace = self.workspace.root().map(Path::to_path_buf);
        if self.git_workbench.open && self.git_workbench.workspace != workspace {
            self.git_workbench = GitWorkbench {
                open: false,
                log: self.git_workbench.log.clone(),
                ..GitWorkbench::default()
            };
            self.status = "Git workbench closed because the workspace changed".into();
            return;
        }
        let result = self
            .git_workbench
            .receiver
            .as_ref()
            .and_then(|receiver| match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Git worker stopped unexpectedly".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            });
        let Some(result) = result else {
            return;
        };
        self.git_workbench.receiver = None;
        match result {
            Ok(WorkMessage::Loaded(data)) => self.apply_loaded_workbench(*data),
            Ok(WorkMessage::Diff {
                path,
                staged,
                diff,
            }) => {
                if self.git_workbench.diff_path.as_deref() == Some(path.as_str())
                    && self.git_workbench.diff_staged == staged
                {
                    self.git_workbench.selected_diff = Some(diff);
                    self.git_workbench.diff_selection.clear();
                }
            }
            Ok(WorkMessage::Commit(details)) => {
                if self.git_workbench.selected_commit.as_deref()
                    == details.node.as_ref().map(|node| node.oid.as_str())
                {
                    self.git_workbench.details = Some(details);
                }
            }
            Ok(WorkMessage::Blame { path, lines }) => {
                if self.git_workbench.blame_path.trim() == path {
                    self.git_workbench.blame = Some((path, lines));
                }
            }
            Ok(WorkMessage::FileHistory { path, nodes }) => {
                if self.git_workbench.history_path.trim() == path {
                    self.git_workbench.file_history = Some((path, nodes));
                }
            }
            Ok(WorkMessage::LineHistory { path, line, nodes }) => {
                if self.git_workbench.history_path.trim() == path {
                    self.git_workbench.line_history = Some((path, line, nodes));
                }
            }
            Ok(WorkMessage::Conflict(document)) => {
                if self.git_workbench.conflict_path.as_deref() == Some(document.path.as_str()) {
                    self.git_workbench.conflict = Some(document);
                }
            }
            Ok(WorkMessage::ConflictUpdated { result, document }) => {
                self.apply_workbench_op("Conflict", result);
                if document.blocks.is_empty() {
                    self.git_workbench.conflict = None;
                    self.git_workbench.conflict_path = None;
                } else {
                    self.git_workbench.conflict = Some(document);
                }
                self.start_workbench_full_refresh(ctx);
            }
            Ok(WorkMessage::Compared(comparison)) => {
                self.git_workbench.compare_target = comparison.target.clone();
                self.git_workbench.comparison = Some(comparison);
            }
            Ok(WorkMessage::Op { label, result }) => {
                self.apply_workbench_op(&label, result);
                self.start_workbench_full_refresh(ctx);
            }
            Err(error) => {
                self.git_workbench.error = Some(error);
            }
        }
    }

    fn apply_workbench_op(&mut self, label: &str, result: OpResult) {
        let warning = result.warning;
        self.git_workbench.notice = Some((result.message.clone(), warning));
        self.status = format!("Git: {}", result.message);
        self.git_workbench.selected_diff = None;
        self.git_workbench.diff_path = None;
        self.git_workbench.diff_selection.clear();
        self.git_workbench.conflict = None;
        self.git_workbench.conflict_path = None;
        if let Some(repo) = self.git_workbench.repo.clone() {
            self.git_workbench.log.record(
                &repo,
                label,
                result.message,
                result.undo_hint,
            );
        }
    }

    fn apply_loaded_workbench(&mut self, data: LoadedData) {
        let previous_repo = self.git_workbench.repo.clone();
        let repo_changed = previous_repo != data.repo;
        self.git_workbench.repo = data.repo.clone();
        self.git_workbench.status = data.status;
        self.git_workbench.branches = data.branches;
        self.git_workbench.tags = data.tags;
        self.git_workbench.stashes = data.stashes;
        self.git_workbench.graph = data.graph;
        self.git_workbench.remotes = data.remotes;
        self.git_workbench.worktrees = data.worktrees;
        self.git_workbench.submodules = data.submodules;
        self.git_workbench.lfs = data.lfs;
        self.git_workbench.auth = data.auth;
        self.git_workbench.repositories = data.repositories;
        self.git_workbench.recent_messages = data.recent_messages;
        self.git_workbench.commit_template = data.commit_template;
        self.git_workbench.warnings = data.warnings;
        if self.git_workbench.selected_remote.is_empty()
            || !self
                .git_workbench
                .remotes
                .contains(&self.git_workbench.selected_remote)
        {
            self.git_workbench.selected_remote = self
                .git_workbench
                .remotes
                .iter()
                .find(|remote| remote.as_str() == "origin")
                .or_else(|| self.git_workbench.remotes.first())
                .cloned()
                .unwrap_or_default();
        }
        if self.git_workbench.tag_push_remote.is_empty() {
            self.git_workbench.tag_push_remote = self.git_workbench.selected_remote.clone();
        }
        if self.git_workbench.upstream_remote.is_empty() {
            self.git_workbench.upstream_remote = self.git_workbench.selected_remote.clone();
        }
        if self.git_workbench.upstream_branch.is_empty() {
            if let Some(status) = self.git_workbench.status.as_ref() {
                self.git_workbench.upstream_branch = status.branch.clone();
                if self.git_workbench.upstream_remote_branch.is_empty() {
                    self.git_workbench.upstream_remote_branch = status.branch.clone();
                }
            }
        }
        if self.git_workbench.compare_target.is_empty() {
            self.git_workbench.compare_target = self
                .git_workbench
                .branches
                .iter()
                .find(|branch| !branch.current)
                .map(|branch| branch.name.clone())
                .unwrap_or_default();
        }
        if repo_changed {
            self.git_workbench.selected_diff = None;
            self.git_workbench.diff_path = None;
            self.git_workbench.diff_selection.clear();
            self.git_workbench.conflict = None;
            self.git_workbench.conflict_path = None;
            self.git_workbench.details = None;
            self.git_workbench.blame = None;
            self.git_workbench.file_history = None;
            self.git_workbench.line_history = None;
            self.git_workbench.comparison = None;
            if let Some(status) = self.git_workbench.status.as_ref() {
                self.git_workbench.reset_rev = status
                    .oid
                    .as_ref()
                    .map(|_| "HEAD~1".to_owned())
                    .unwrap_or_else(|| "HEAD".to_owned());
            }
        }
        self.git_workbench.workspace = self.workspace.root().map(Path::to_path_buf);
        self.request_git_refresh();
    }

    pub(super) fn queue_workbench_action(&mut self, ctx: &egui::Context, action: WorkAction) {
        if let Some(meta) = self.git_workbench.confirm_meta(&action) {
            self.git_workbench.pending = Some(ConfirmAction {
                title: meta.title,
                summary: meta.summary,
                details: meta.details,
                confirm_label: meta.confirm_label,
                danger: meta.danger,
                action,
            });
        } else {
            self.execute_workbench_action(ctx, action);
        }
    }

    fn execute_workbench_action(&mut self, ctx: &egui::Context, action: WorkAction) {
        let repo = self.git_workbench.repo.clone();
        macro_rules! require_repo {
            () => {
                match repo.clone() {
                    Some(repo) => repo,
                    None => {
                        self.git_workbench.error = Some("No Git repository is active".into());
                        return;
                    }
                }
            };
        }
        match action {
            WorkAction::Refresh | WorkAction::CopyText(_) => {
                if let WorkAction::CopyText(text) = action {
                    ctx.copy_text(text);
                    self.status = "Copied Git command to clipboard".into();
                } else {
                    self.git_workbench.error = None;
                    self.start_workbench_full_refresh(ctx);
                }
            }
            WorkAction::Fetch(remote) => {
                let repo = require_repo!();
                self.git_workbench.error = None;
                self.spawn_workbench(ctx, move || {
                    let result = fetch(&repo, remote.as_deref())?;
                    Ok(WorkMessage::Op {
                        label: "Fetch".into(),
                        result,
                    })
                });
            }
            WorkAction::Pull(mode) => {
                let repo = require_repo!();
                self.git_workbench.error = None;
                self.spawn_workbench(ctx, move || {
                    let result = pull(&repo, mode)?;
                    Ok(WorkMessage::Op {
                        label: format!("Pull ({})", mode.label()),
                        result,
                    })
                });
            }
            WorkAction::Push { publish, remote } => {
                let repo = require_repo!();
                self.git_workbench.error = None;
                self.spawn_workbench(ctx, move || {
                    let result = if publish {
                        push_current(&repo, remote.as_deref(), true)?
                    } else {
                        push_current(&repo, remote.as_deref(), false)?
                    };
                    Ok(WorkMessage::Op {
                        label: if publish { "Publish branch" } else { "Push" }.into(),
                        result,
                    })
                });
            }
            WorkAction::Continue(state) => {
                let repo = require_repo!();
                self.git_workbench.error = None;
                self.spawn_workbench(ctx, move || {
                    let result = continue_operation(&repo, &state)?;
                    Ok(WorkMessage::Op {
                        label: format!("Continue {}", state),
                        result,
                    })
                });
            }
            WorkAction::Abort(state) => {
                let repo = require_repo!();
                self.git_workbench.error = None;
                self.spawn_workbench(ctx, move || {
                    let result = abort_operation(&repo, &state)?;
                    Ok(WorkMessage::Op {
                        label: format!("Abort {}", state),
                        result,
                    })
                });
            }
            WorkAction::StagePath(path) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = stage_path(&repo, &path)?;
                    Ok(WorkMessage::Op {
                        label: "Stage".into(),
                        result,
                    })
                });
            }
            WorkAction::UnstagePath(path) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = unstage_path(&repo, &path)?;
                    Ok(WorkMessage::Op {
                        label: "Unstage".into(),
                        result,
                    })
                });
            }
            WorkAction::DiscardPath(path) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = discard_path(&repo, &path)?;
                    Ok(WorkMessage::Op {
                        label: "Discard".into(),
                        result,
                    })
                });
            }
            WorkAction::OpenFile(path) => {
                if let Some(repo) = repo {
                    let target = repo.join(&path);
                    if target.exists() {
                        self.open_path(target);
                    } else {
                        self.status = format!("Git: {path} does not exist in the working tree");
                    }
                }
            }
            WorkAction::LoadDiff { path, staged } => {
                let repo = require_repo!();
                self.git_workbench.diff_path = Some(path.clone());
                self.git_workbench.diff_staged = staged;
                self.git_workbench.selected_diff = None;
                self.git_workbench.diff_selection.clear();
                self.spawn_workbench(ctx, move || {
                    let diff = file_diff(&repo, &path, staged)?;
                    Ok(WorkMessage::Diff { path, staged, diff })
                });
            }
            WorkAction::StageHunk { path, hunk } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = stage_hunk(&repo, &path, hunk)?;
                    Ok(WorkMessage::Op {
                        label: "Stage hunk".into(),
                        result,
                    })
                });
            }
            WorkAction::UnstageHunk { path, hunk } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = unstage_hunk(&repo, &path, hunk)?;
                    Ok(WorkMessage::Op {
                        label: "Unstage hunk".into(),
                        result,
                    })
                });
            }
            WorkAction::DiscardHunk { path, hunk, .. } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = discard_hunk(&repo, &path, hunk)?;
                    Ok(WorkMessage::Op {
                        label: "Discard hunk".into(),
                        result,
                    })
                });
            }
            WorkAction::StageLines { path, selections } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = stage_lines(&repo, &path, &selections)?;
                    Ok(WorkMessage::Op {
                        label: "Stage lines".into(),
                        result,
                    })
                });
            }
            WorkAction::UnstageLines { path, selections } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = unstage_lines(&repo, &path, &selections)?;
                    Ok(WorkMessage::Op {
                        label: "Unstage lines".into(),
                        result,
                    })
                });
            }
            WorkAction::DiscardLines { path, selections, .. } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = discard_lines(&repo, &path, &selections)?;
                    Ok(WorkMessage::Op {
                        label: "Discard lines".into(),
                        result,
                    })
                });
            }
            WorkAction::Commit(request) => {
                let repo = require_repo!();
                self.git_workbench.error = None;
                self.spawn_workbench(ctx, move || {
                    let result = commit(&repo, &request)?;
                    Ok(WorkMessage::Op {
                        label: if request.amend { "Amend commit" } else { "Commit" }.into(),
                        result,
                    })
                });
            }
            WorkAction::CommitAndPush {
                request,
                remote,
                set_upstream,
            } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let committed = commit(&repo, &request)?;
                    let result = match push_current(&repo, remote.as_deref(), set_upstream) {
                        Ok(pushed) => OpResult {
                            message: format!("{}; {}", committed.message, pushed.message),
                            undo_hint: committed.undo_hint,
                            warning: pushed.warning,
                        },
                        Err(error) => OpResult {
                            message: format!(
                                "{}; push failed: {error}. The commit was created locally.",
                                committed.message
                            ),
                            undo_hint: committed.undo_hint,
                            warning: true,
                        },
                    };
                    Ok(WorkMessage::Op {
                        label: "Commit and push".into(),
                        result,
                    })
                });
            }
            WorkAction::CheckoutBranch(name) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = checkout_branch(&repo, &name)?;
                    Ok(WorkMessage::Op {
                        label: "Checkout branch".into(),
                        result,
                    })
                });
            }
            WorkAction::CreateBranch {
                name,
                start,
                checkout,
            } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = create_branch(&repo, &name, start.as_deref(), checkout)?;
                    Ok(WorkMessage::Op {
                        label: "Create branch".into(),
                        result,
                    })
                });
            }
            WorkAction::RenameBranch { old, new } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = rename_branch(&repo, &old, &new)?;
                    Ok(WorkMessage::Op {
                        label: "Rename branch".into(),
                        result,
                    })
                });
            }
            WorkAction::DeleteBranch { name, force } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = delete_branch(&repo, &name, force)?;
                    Ok(WorkMessage::Op {
                        label: "Delete branch".into(),
                        result,
                    })
                });
            }
            WorkAction::CompareBranch(target) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    compare_branch(&repo, &target).map(WorkMessage::Compared)
                });
            }
            WorkAction::SetUpstream {
                branch,
                remote,
                remote_branch,
            } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = set_upstream(&repo, &branch, &remote, &remote_branch)?;
                    Ok(WorkMessage::Op {
                        label: "Set upstream".into(),
                        result,
                    })
                });
            }
            WorkAction::CreateTag {
                name,
                target,
                message,
            } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result =
                        create_tag(&repo, &name, target.as_deref(), message.as_deref())?;
                    Ok(WorkMessage::Op {
                        label: "Create tag".into(),
                        result,
                    })
                });
            }
            WorkAction::DeleteTag(name) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = delete_tag(&repo, &name)?;
                    Ok(WorkMessage::Op {
                        label: "Delete tag".into(),
                        result,
                    })
                });
            }
            WorkAction::PushTag { remote, name } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = push_tag(&repo, &remote, &name)?;
                    Ok(WorkMessage::Op {
                        label: "Push tag".into(),
                        result,
                    })
                });
            }
            WorkAction::SaveStash {
                message,
                include_untracked,
            } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = stash_save(&repo, &message, include_untracked)?;
                    Ok(WorkMessage::Op {
                        label: "Save stash".into(),
                        result,
                    })
                });
            }
            WorkAction::ApplyStash(selector) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = stash_apply(&repo, &selector)?;
                    Ok(WorkMessage::Op {
                        label: "Apply stash".into(),
                        result,
                    })
                });
            }
            WorkAction::PopStash(selector) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = stash_pop(&repo, &selector)?;
                    Ok(WorkMessage::Op {
                        label: "Pop stash".into(),
                        result,
                    })
                });
            }
            WorkAction::DropStash(selector) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = stash_drop(&repo, &selector)?;
                    Ok(WorkMessage::Op {
                        label: "Drop stash".into(),
                        result,
                    })
                });
            }
            WorkAction::LoadCommit(oid) => {
                let repo = require_repo!();
                self.git_workbench.selected_commit = Some(oid.clone());
                self.git_workbench.details = None;
                self.spawn_workbench(ctx, move || {
                    commit_details(&repo, &oid).map(WorkMessage::Commit)
                });
            }
            WorkAction::LoadBlame { path, start, end } => {
                let repo = require_repo!();
                self.git_workbench.blame_path = path.clone();
                self.spawn_workbench(ctx, move || {
                    let lines = blame_file(&repo, &path, start, end)?;
                    Ok(WorkMessage::Blame { path, lines })
                });
            }
            WorkAction::LoadFileHistory(path) => {
                let repo = require_repo!();
                self.git_workbench.history_path = path.clone();
                self.spawn_workbench(ctx, move || {
                    let nodes = file_history(&repo, &path)?;
                    Ok(WorkMessage::FileHistory { path, nodes })
                });
            }
            WorkAction::LoadLineHistory { path, line } => {
                let repo = require_repo!();
                self.git_workbench.history_path = path.clone();
                self.spawn_workbench(ctx, move || {
                    let nodes = line_history(&repo, &path, line)?;
                    Ok(WorkMessage::LineHistory { path, line, nodes })
                });
            }
            WorkAction::OpenConflict(path) => {
                let repo = require_repo!();
                self.git_workbench.conflict_path = Some(path.clone());
                self.git_workbench.conflict = None;
                self.spawn_workbench(ctx, move || {
                    load_conflict_document(&repo, &path).map(WorkMessage::Conflict)
                });
            }
            WorkAction::ResolveConflict {
                path,
                block,
                choice,
            } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = resolve_conflict_file(&repo, &path, block, choice)?;
                    let document = load_conflict_document(&repo, &path)?;
                    Ok(WorkMessage::ConflictUpdated { result, document })
                });
            }
            WorkAction::MarkResolved(path) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = mark_conflict_resolved(&repo, &path)?;
                    Ok(WorkMessage::Op {
                        label: "Mark resolved".into(),
                        result,
                    })
                });
            }
            WorkAction::CherryPick(rev) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = cherry_pick(&repo, &rev)?;
                    Ok(WorkMessage::Op {
                        label: "Cherry-pick".into(),
                        result,
                    })
                });
            }
            WorkAction::Revert(rev) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = revert_commit(&repo, &rev)?;
                    Ok(WorkMessage::Op {
                        label: "Revert".into(),
                        result,
                    })
                });
            }
            WorkAction::Reset { rev, mode } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = reset_to(&repo, &rev, mode)?;
                    Ok(WorkMessage::Op {
                        label: format!("Reset ({})", mode.label()),
                        result,
                    })
                });
            }
            WorkAction::Squash { count, message } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = squash_last(&repo, count, &message)?;
                    Ok(WorkMessage::Op {
                        label: "Squash commits".into(),
                        result,
                    })
                });
            }
            WorkAction::Reword(message) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = reword_last(&repo, &message)?;
                    Ok(WorkMessage::Op {
                        label: "Reword commit".into(),
                        result,
                    })
                });
            }
            WorkAction::UndoLastCommit => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = undo_last_commit_keep_changes(&repo)?;
                    Ok(WorkMessage::Op {
                        label: "Undo last commit".into(),
                        result,
                    })
                });
            }
            WorkAction::CreateWorktree {
                path,
                branch,
                create_branch,
            } => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = create_worktree(&repo, &path, &branch, create_branch)?;
                    Ok(WorkMessage::Op {
                        label: "Create worktree".into(),
                        result,
                    })
                });
            }
            WorkAction::RemoveWorktree(path) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = remove_worktree(&repo, &path, false)?;
                    Ok(WorkMessage::Op {
                        label: "Remove worktree".into(),
                        result,
                    })
                });
            }
            WorkAction::OpenFolder(path) => {
                if path.is_dir() {
                    self.git_workbench.open = false;
                    self.open_workspace_path(path);
                } else {
                    self.status = format!("Folder does not exist: {}", path.display());
                }
            }
            WorkAction::SelectRepo(path) => {
                let repo = fs::canonicalize(&path).unwrap_or(path);
                self.git_workbench.repo = Some(repo);
                self.start_workbench_full_refresh(ctx);
            }
            WorkAction::UpdateSubmodule(path) => {
                let repo = require_repo!();
                self.spawn_workbench(ctx, move || {
                    let result = submodule_update(&repo, path.as_deref())?;
                    Ok(WorkMessage::Op {
                        label: "Update submodule".into(),
                        result,
                    })
                });
            }
            WorkAction::OpenSubmodule(path) => {
                if let Some(repo) = repo {
                    let target = repo.join(&path);
                    if target.is_dir() {
                        self.git_workbench.open = false;
                        self.open_workspace_path(target);
                    } else {
                        self.status = format!("Submodule {} is not initialized", path);
                    }
                }
            }
        }
    }

    fn poll_inline_blame(&mut self, ctx: &egui::Context) {
        if let Some(receiver) = self.git_workbench.inline.receiver.take() {
            match receiver.try_recv() {
                Ok((path, line, blame)) => {
                    let active = self.file.clone();
                    let current_line = self.cursor_position().row as u32 + 1;
                    if active.as_deref() == Some(path.as_path())
                        && line == current_line
                        && self.git_workbench.inline.requested_line == line
                    {
                        self.git_workbench.inline.line = blame;
                    } else {
                        // Unrelated or stale result; keep waiting for the current request.
                        if self.git_workbench.inline.requested_path.as_deref()
                            == active.as_deref()
                        {
                            self.git_workbench.inline.receiver = Some(receiver);
                        }
                    }
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.git_workbench.inline.receiver = Some(receiver);
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
        }
        let Some(active) = self.file.clone() else {
            self.git_workbench.inline.requested_path = None;
            self.git_workbench.inline.line = None;
            return;
        };
        let line = self.cursor_position().row as u32 + 1;
        if self.git_workbench.inline.requested_path.as_deref() == Some(active.as_path())
            && self.git_workbench.inline.requested_line == line
        {
            return;
        }
        self.git_workbench.inline.requested_path = Some(active.clone());
        self.git_workbench.inline.requested_line = line;
        self.git_workbench.inline.line = None;
        let workspace = self.workspace.root().map(Path::to_path_buf);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        self.git_workbench.inline.receiver = Some(receiver);
        thread::spawn(move || {
            let result = inline_blame_task(workspace, active, line);
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    pub(super) fn show_inline_blame_button(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let Some(active) = self.file.as_deref() else {
            return;
        };
        if self.git_workbench.inline.requested_path.as_deref() != Some(active) {
            return;
        }
        let Some(blame) = self.git_workbench.inline.line.clone() else {
            return;
        };
        let date = blame.date.split(' ').next().unwrap_or(&blame.date);
        let summary: String = blame.summary.chars().take(32).collect();
        let label = format!("{} · {} · {}", blame.author, date, summary);
        let response = status_bar_button(
            ui,
            &label,
            StatusBarIcon::Dot(self.palette.muted),
            None,
            true,
            &self.palette,
        )
        .on_hover_text(format!(
            "Inline blame for line {}\nCommit {}\n{}\n{}\nClick to open this commit in Git History",
            blame.line, blame.oid, blame.author, blame.summary
        ));
        if response.clicked() && !blame.oid.is_empty() {
            let oid = blame.oid.clone();
            self.open_git_workbench_commit(ctx, &oid);
        }
    }

    pub(super) fn show_git_workbench_ui(&mut self, ctx: &egui::Context) {
        let mut visible = self.git_workbench.open;
        let mut action: Option<WorkAction> = None;
        let palette = self.palette;
        let active_rel = active_relative_path(
            self.file.as_deref(),
            self.git_workbench.repo.as_deref(),
        );
        let busy = self.git_workbench.busy();
        let repo_name = self
            .git_workbench
            .repo
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "No repository".into());
        egui::Window::new("Git Workbench")
            .open(&mut visible)
            .default_size([1080.0, 780.0])
            .min_width(860.0)
            .frame(dialog_frame(&palette))
            .show(ctx, |ui| {
                let wb = &mut self.git_workbench;
                let status = wb.status.as_ref();
                ui.horizontal(|ui| {
                    dialog_icon_badge(ui, DialogBadgeIcon::Branch, palette.accent, &palette);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Git Workbench")
                                .strong()
                                .size(17.0)
                                .color(palette.text),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{repo_name} · complete repository workflow"
                            ))
                            .size(11.5)
                            .color(palette.muted),
                        );
                    });
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let (label, color) = if busy {
                                ("GIT RUNNING", palette.warning)
                            } else if status.and_then(|s| s.operation.as_ref()).is_some() {
                                ("OPERATION", palette.warning)
                            } else if status.is_some_and(|s| s.conflicted_count() > 0) {
                                ("CONFLICTS", palette.warning)
                            } else if status.is_some_and(RepoStatus::dirty) {
                                ("CHANGES", palette.accent)
                            } else if status.is_some() {
                                ("CLEAN", palette.insert)
                            } else {
                                ("NO REPO", palette.muted)
                            };
                            status_mode_badge(ui, label, color);
                        },
                    );
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for tab in GIT_TABS {
                        let selected = wb.tab == tab;
                        if dialog_small_button(
                            ui,
                            tab.label(),
                            if selected {
                                DialogButtonKind::Primary
                            } else {
                                DialogButtonKind::Secondary
                            },
                            !busy,
                            &palette,
                        )
                        .clicked()
                        {
                            wb.tab = tab;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if dialog_small_button(
                            ui,
                            "Refresh",
                            DialogButtonKind::Secondary,
                            !busy,
                            &palette,
                        )
                        .clicked()
                        {
                            action = Some(WorkAction::Refresh);
                        }
                    });
                });
                ui.add_space(6.0);
                dialog_divider(ui, &palette);
                ui.add_space(8.0);
                if let Some((notice, warning)) = wb.notice.as_ref() {
                    let color = if *warning { palette.warning } else { palette.insert };
                    egui::Frame::NONE
                        .fill(topbar_alpha(color, 18))
                        .stroke(egui::Stroke::new(1.0, topbar_alpha(color, 85)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(notice.as_str()).size(11.5).color(palette.text),
                                )
                                .wrap(),
                            );
                        });
                    ui.add_space(6.0);
                }
                if let Some(error) = wb.error.clone() {
                    egui::Frame::NONE
                        .fill(topbar_alpha(palette.error, 18))
                        .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.error, 85)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                dialog_caps(ui, "GIT ERROR", palette.error);
                                if dialog_small_button(
                                    ui,
                                    "Dismiss",
                                    DialogButtonKind::Secondary,
                                    true,
                                    &palette,
                                )
                                .clicked()
                                {
                                    wb.error = None;
                                }
                                if dialog_small_button(
                                    ui,
                                    "Copy",
                                    DialogButtonKind::Secondary,
                                    true,
                                    &palette,
                                )
                                .clicked()
                                {
                                    ctx.copy_text(error.clone());
                                }
                            });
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
                    ui.add_space(6.0);
                }
                if wb.repo.is_none() {
                    dialog_card_frame(&palette).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let message = if busy {
                            "Looking for Git repositories in the workspace..."
                        } else {
                            "No Git repository was found. Open a folder that contains a repository or add a repository folder to the workspace."
                        };
                        ui.label(RichText::new(message).size(12.0).color(palette.muted));
                    });
                    return;
                }
                let body_height = (ui.available_height() - 2.0).max(320.0);
                egui::ScrollArea::vertical()
                    .id_salt("git-workbench-body")
                    .max_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        match wb.tab {
                            GitTab::Sync => show_sync_tab(ui, wb, &palette, busy, &mut action),
                            GitTab::Changes => {
                                show_changes_tab(ui, wb, &palette, busy, &mut action)
                            }
                            GitTab::Commit => {
                                show_commit_tab(ui, wb, &palette, busy, &mut action)
                            }
                            GitTab::Branches => {
                                show_branches_tab(ui, wb, &palette, busy, &mut action)
                            }
                            GitTab::Tags => show_tags_tab(ui, wb, &palette, busy, &mut action),
                            GitTab::Stash => show_stash_tab(ui, wb, &palette, busy, &mut action),
                            GitTab::History => show_history_tab(
                                ui,
                                wb,
                                &palette,
                                busy,
                                &active_rel,
                                &mut action,
                            ),
                            GitTab::Tools => show_tools_tab(
                                ui,
                                wb,
                                &palette,
                                busy,
                                &active_rel,
                                &mut action,
                            ),
                        }
                    });
            });
        self.git_workbench.open = visible;
        if let Some(action) = action {
            self.queue_workbench_action(ctx, action);
        }
        if self.git_workbench.pending.is_some() {
            self.show_git_workbench_confirmation(ctx);
        }
    }

    fn show_git_workbench_confirmation(&mut self, ctx: &egui::Context) {        let Some(pending) = self.git_workbench.pending.as_ref() else {
            return;
        };
        let palette = self.palette;
        let title = pending.title.clone();
        let summary = pending.summary.clone();
        let details = pending.details.clone();
        let confirm_label = pending.confirm_label.clone();
        let danger = pending.danger;
        let mut confirm = false;
        let mut cancel = false;
        let mut open = true;
        let accent = if danger { palette.error } else { palette.accent };
        egui::Window::new(format!("Confirm {title}"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(560.0)
            .frame(dialog_frame(&palette))
            .show(ctx, |ui| {
                ui.set_width(528.0);
                ui.horizontal(|ui| {
                    dialog_icon_badge(
                        ui,
                        if danger {
                            DialogBadgeIcon::Error
                        } else {
                            DialogBadgeIcon::Info
                        },
                        accent,
                        &palette,
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(&title)
                                .strong()
                                .size(17.0)
                                .color(palette.text),
                        );
                        ui.label(
                            RichText::new(if danger {
                                "Review the impact before confirming this destructive action."
                            } else {
                                "Review the target before Nova runs this Git operation."
                            })
                            .size(11.5)
                            .color(palette.muted),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_mode_badge(
                            ui,
                            if danger { "DESTRUCTIVE" } else { "CONFIRM" },
                            accent,
                        );
                    });
                });
                ui.add_space(10.0);
                dialog_card_frame(&palette).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(summary.as_str()).size(12.0).color(palette.text),
                        )
                        .wrap(),
                    );
                    if !details.is_empty() {
                        ui.add_space(6.0);
                        for detail in &details {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("• {detail}"))
                                        .size(11.5)
                                        .color(palette.muted),
                                )
                                .wrap(),
                            );
                        }
                    }
                });
                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(topbar_alpha(accent, 16))
                    .stroke(egui::Stroke::new(1.0, topbar_alpha(accent, 75)))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                RichText::new(if danger {
                                    "Destructive actions cannot always be undone through Git. Nova records an undo hint in the operation log when recovery is possible."
                                } else {
                                    "Nova never forces pushes or deletes. The affected branch, remote, or working tree changes are shown above."
                                })
                                .size(11.5)
                                .color(palette.text),
                            )
                            .wrap(),
                        );
                    });
                ui.add_space(10.0);
                dialog_divider(ui, &palette);
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialog_button(
                        ui,
                        &confirm_label,
                        if danger {
                            DialogButtonKind::Danger
                        } else {
                            DialogButtonKind::Primary
                        },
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
            self.confirm_pending_workbench_action(ctx);
        } else if cancel || !open || ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.git_workbench.pending = None;
        }
    }

    pub(super) fn confirm_pending_workbench_action(&mut self, ctx: &egui::Context) {
        if let Some(pending) = self.git_workbench.pending.take() {
            self.execute_workbench_action(ctx, pending.action);
        }
    }

}

impl GitWorkbench {
    fn confirm_meta(&self, action: &WorkAction) -> Option<ConfirmMeta> {
        let branch = self
            .status
            .as_ref()
            .map(|status| status.branch.clone())
            .unwrap_or_default();
        let upstream = self
            .status
            .as_ref()
            .and_then(|status| status.upstream.clone());
        let repo = self
            .repo
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        match action {
            WorkAction::Pull(mode) => Some(ConfirmMeta {
                title: "Pull changes".into(),
                summary: format!(
                    "Pull into {branch} using {}?",
                    mode.label()
                ),
                details: vec![
                    format!("Repository: {repo}"),
                    format!(
                        "Upstream: {}",
                        upstream.clone().unwrap_or_else(|| "not configured".into())
                    ),
                    format!("Strategy: {}", mode.label()),
                    mode.description().to_owned(),
                    "Conflicts stop the pull and open in the merge editor.".into(),
                ],
                confirm_label: "Pull".into(),
                danger: false,
            }),
            WorkAction::Push { publish, remote } => {
                let target = remote.clone().unwrap_or_else(|| {
                    if *publish {
                        "origin".into()
                    } else {
                        upstream.clone().unwrap_or_else(|| "configured upstream".into())
                    }
                });
                Some(ConfirmMeta {
                    title: if *publish {
                        "Publish branch".into()
                    } else {
                        "Push branch".into()
                    },
                    summary: if *publish {
                        format!("Publish {branch} to {target} and set its upstream?")
                    } else {
                        format!("Push {branch} to {target}?")
                    },
                    details: vec![
                        format!("Repository: {repo}"),
                        format!("Branch: {branch}"),
                        format!("Remote: {target}"),
                        if *publish {
                            "Sets the branch upstream for future pushes and pulls.".into()
                        } else {
                            format!(
                                "Configured upstream: {}",
                                upstream.clone().unwrap_or_else(|| "none".into())
                            )
                        },
                        "Uses a non-forced push of committed changes only.".into(),
                    ],
                    confirm_label: if *publish {
                        "Publish".into()
                    } else {
                        "Push".into()
                    },
                    danger: false,
                })
            }
            WorkAction::DiscardPath(path) => {
                let untracked = self.status.as_ref().is_some_and(|status| {
                    status
                        .entries
                        .iter()
                        .any(|entry| entry.path == *path && entry.is_untracked())
                });
                Some(ConfirmMeta {
                    title: "Discard changes".into(),
                    summary: format!("Discard all changes in {path}?"),
                    details: vec![
                        format!("Repository: {repo}"),
                        format!("File: {path}"),
                        if untracked {
                            "Untracked file will be permanently deleted from disk.".into()
                        } else {
                            "Staged and working tree changes will be reset to HEAD.".into()
                        },
                        "This cannot be undone by Nova unless the content exists in Git or local history."
                            .into(),
                    ],
                    confirm_label: "Discard".into(),
                    danger: true,
                })
            }
            WorkAction::DiscardHunk {
                path,
                hunk,
                line_count,
            } => Some(ConfirmMeta {
                title: "Discard hunk".into(),
                summary: format!("Discard hunk {} in {path}?", hunk + 1),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("File: {path}"),
                    format!("Affected lines: {line_count}"),
                    "Working tree changes in this hunk will be permanently removed.".into(),
                ],
                confirm_label: "Discard hunk".into(),
                danger: true,
            }),
            WorkAction::DiscardLines {
                path,
                line_count,
                selections,
            } => Some(ConfirmMeta {
                title: "Discard selected lines".into(),
                summary: format!("Discard {line_count} selected line(s) in {path}?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("File: {path}"),
                    format!("Selected hunks: {}", selections.len()),
                    "Selected working tree changes will be permanently removed.".into(),
                ],
                confirm_label: "Discard lines".into(),
                danger: true,
            }),
            WorkAction::CommitAndPush {
                remote,
                set_upstream,
                ..
            } => {
                let target = remote.clone().unwrap_or_else(|| {
                    upstream
                        .clone()
                        .unwrap_or_else(|| self.selected_remote.clone())
                });
                Some(ConfirmMeta {
                    title: "Commit and push".into(),
                    summary: format!("Commit staged changes and push {branch} to {target}?"),
                    details: vec![
                        format!("Repository: {repo}"),
                        format!("Branch: {branch}"),
                        format!("Remote: {target}"),
                        format!(
                            "Upstream: {}",
                            if *set_upstream {
                                "will be set to the pushed branch"
                            } else {
                                "existing configured upstream"
                            }
                        ),
                        "If push fails, the local commit remains and the error is shown.".into(),
                    ],
                    confirm_label: "Commit & push".into(),
                    danger: false,
                })
            }
            WorkAction::DeleteBranch { name, force } => Some(ConfirmMeta {
                title: "Delete branch".into(),
                summary: format!("Delete local branch {name}?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Branch: {name}"),
                    if *force {
                        "Force delete will remove the branch even if it has unmerged commits."
                            .into()
                    } else {
                        "Git refuses to delete branches with unmerged commits.".into()
                    },
                    "An undo hint with the old commit ID is recorded in the operation log.".into(),
                ],
                confirm_label: if *force { "Force delete" } else { "Delete branch" }
                    .into(),
                danger: *force,
            }),
            WorkAction::DeleteTag(name) => Some(ConfirmMeta {
                title: "Delete tag".into(),
                summary: format!("Delete local tag {name}?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Tag: {name}"),
                    "Tags already pushed to remotes are not removed remotely.".into(),
                    "An undo hint is recorded in the operation log.".into(),
                ],
                confirm_label: "Delete tag".into(),
                danger: true,
            }),
            WorkAction::PushTag { remote, name } => Some(ConfirmMeta {
                title: "Push tag".into(),
                summary: format!("Push tag {name} to {remote}?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Tag: {name}"),
                    format!("Remote: {remote}"),
                    "A non-forced push sends only this tag reference.".into(),
                ],
                confirm_label: "Push tag".into(),
                danger: false,
            }),
            WorkAction::Abort(state) => Some(ConfirmMeta {
                title: "Abort operation".into(),
                summary: format!("Abort the in-progress {state} operation?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Operation: {state}"),
                    "Any conflict resolutions or progress made during the operation will be discarded."
                        .into(),
                    "Nova restores the repository to the state before the operation started."
                        .into(),
                ],
                confirm_label: "Abort operation".into(),
                danger: true,
            }),
            WorkAction::PopStash(selector) => Some(ConfirmMeta {
                title: "Pop stash".into(),
                summary: format!("Apply {selector} and remove it from the stash list?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Stash: {selector}"),
                    "Applies the stash to the working tree, then drops the entry if no conflict occurs."
                        .into(),
                    "If applying conflicts, the stash entry is kept for later recovery.".into(),
                ],
                confirm_label: "Pop stash".into(),
                danger: true,
            }),
            WorkAction::DropStash(selector) => Some(ConfirmMeta {
                title: "Drop stash".into(),
                summary: format!("Drop {selector}?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Stash: {selector}"),
                    "Dropping removes the stash entry from the stash list.".into(),
                    "An undo hint with the stash commit ID is recorded in the operation log."
                        .into(),
                ],
                confirm_label: "Drop stash".into(),
                danger: true,
            }),
            WorkAction::Revert(rev) => Some(ConfirmMeta {
                title: "Revert commit".into(),
                summary: format!("Create a revert commit for {rev}?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Commit: {rev}"),
                    "Revert applies the inverse changes and commits them; conflicts stop for review."
                        .into(),
                ],
                confirm_label: "Revert".into(),
                danger: false,
            }),
            WorkAction::Reset { rev, mode } => Some(ConfirmMeta {
                title: format!("Reset ({})", mode.label()),
                summary: format!("Reset {branch} to {rev} using {} mode?", mode.label()),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Current branch: {branch}"),
                    format!("Target: {rev}"),
                    mode.description().to_owned(),
                    if *mode == ResetMode::Hard {
                        "Warning: uncommitted tracked changes are permanently discarded."
                            .into()
                    } else {
                        "HEAD will move and the operation log records the previous HEAD for undo."
                            .into()
                    },
                ],
                confirm_label: format!("Reset ({})", mode.label()),
                danger: *mode == ResetMode::Hard,
            }),
            WorkAction::Squash { count, .. } => Some(ConfirmMeta {
                title: "Squash commits".into(),
                summary: format!("Squash the last {count} commits into one?"),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Commits affected: {count}"),
                    "Rewrites local history by soft-resetting and committing again.".into(),
                    "Requires a clean working tree. Undo hint records the previous HEAD.".into(),
                ],
                confirm_label: "Squash".into(),
                danger: true,
            }),
            WorkAction::Reword(message) => Some(ConfirmMeta {
                title: "Reword commit".into(),
                summary: "Rewrite the latest commit message?".into(),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("New message: {}", message.lines().next().unwrap_or("")),
                    "Amends the latest commit and changes its commit ID.".into(),
                ],
                confirm_label: "Reword".into(),
                danger: true,
            }),
            WorkAction::UndoLastCommit => Some(ConfirmMeta {
                title: "Undo last commit".into(),
                summary: "Remove the latest commit and keep its changes staged?".into(),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Branch: {branch}"),
                    "Runs a soft reset to HEAD~1. No working tree files are changed.".into(),
                    "The operation log records an undo hint to restore the commit.".into(),
                ],
                confirm_label: "Undo commit".into(),
                danger: false,
            }),
            WorkAction::RemoveWorktree(path) => Some(ConfirmMeta {
                title: "Remove worktree".into(),
                summary: format!("Remove worktree {}?", path.display()),
                details: vec![
                    format!("Repository: {repo}"),
                    format!("Worktree: {}", path.display()),
                    "Git refuses removal when the worktree has uncommitted or untracked changes."
                        .into(),
                    "The main worktree can never be removed here.".into(),
                ],
                confirm_label: "Remove worktree".into(),
                danger: true,
            }),
            WorkAction::UpdateSubmodule(path) => Some(ConfirmMeta {
                title: "Update submodule".into(),
                summary: match path {
                    Some(path) => format!("Update submodule {path}?"),
                    None => "Update all submodules?".into(),
                },
                details: vec![
                    format!("Repository: {repo}"),
                    format!(
                        "Target: {}",
                        path.clone().unwrap_or_else(|| "all submodules".into())
                    ),
                    "Runs git submodule update --init --recursive; it can change submodule working trees."
                        .into(),
                ],
                confirm_label: "Update".into(),
                danger: false,
            }),
            _ => None,
        }
    }
}

pub(super) fn wb_input(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    palette: &Palette,
) -> egui::Response {
    dialog_input_frame(palette)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(value)
                    .frame(egui::Frame::NONE)
                    .hint_text(hint)
                    .desired_width(width),
            )
        })
        .inner
}

pub(super) fn wb_multiline(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    rows: usize,
    palette: &Palette,
) -> egui::Response {
    dialog_input_frame(palette)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::TextEdit::multiline(value)
                    .frame(egui::Frame::NONE)
                    .hint_text(hint)
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner
}

pub(super) fn wb_card(
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    right: Option<&str>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    dialog_card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            dialog_caps(ui, title, palette.muted);
            if let Some(right) = right {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(right).size(11.0).color(palette.muted));
                });
            }
        });
        ui.add_space(5.0);
        add_contents(ui);
    });
    ui.add_space(8.0);
}

pub(super) fn wb_text(ui: &mut egui::Ui, text: &str, color: Color32, size: f32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).wrap());
}

pub(super) fn wb_mono(ui: &mut egui::Ui, text: &str, palette: &Palette) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .monospace()
                .size(11.0)
                .color(palette.text),
        )
        .selectable(true)
        .wrap(),
    );
}

pub(super) fn wb_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    dialog_tag(ui, text, color);
}
