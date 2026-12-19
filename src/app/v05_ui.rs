use super::v05::*;
use super::*;

use std::collections::{HashSet, VecDeque};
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
    workspace: Option<PathBuf>,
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
    error: Option<String>,
    notice: Option<(String, bool)>,
    receiver: Option<mpsc::Receiver<Result<WorkMessage, String>>>,
    pending: Option<ConfirmAction>,
    log: OperationLog,
    selected_remote: String,
    // Changes
    diff_path: Option<String>,
    diff_staged: bool,
    selected_diff: Option<FileDiff>,
    diff_selection: HashSet<(usize, usize)>,
    conflict_path: Option<String>,
    conflict: Option<ConflictDocument>,
    // Commit
    commit_message: String,
    commit_amend: bool,
    commit_signoff: bool,
    commit_coauthor_name: String,
    commit_coauthor_email: String,
    // Branches
    new_branch: String,
    branch_start: String,
    branch_checkout: bool,
    rename_old: String,
    rename_new: String,
    delete_force: bool,
    compare_target: String,
    comparison: Option<BranchComparison>,
    upstream_branch: String,
    upstream_remote: String,
    upstream_remote_branch: String,
    // Tags
    tag_name: String,
    tag_target: String,
    tag_message: String,
    tag_annotated: bool,
    tag_push_remote: String,
    // Stash
    stash_message: String,
    stash_include_untracked: bool,
    // History
    selected_commit: Option<String>,
    details: Option<CommitDetails>,
    blame_path: String,
    blame_start: String,
    blame_end: String,
    blame: Option<(String, Vec<BlameLine>)>,
    history_path: String,
    history_line: String,
    file_history: Option<(String, Vec<CommitNode>)>,
    line_history: Option<(String, u32, Vec<CommitNode>)>,
    reset_rev: String,
    cleanup_count: String,
    cleanup_message: String,
    reword_message: String,
    // Tools
    worktree_path: String,
    worktree_branch: String,
    worktree_create_branch: bool,
    inline: InlineBlameState,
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

    pub(super) fn git_workbench_busy(&self) -> bool {
        self.git_workbench.busy()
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

    pub(super) fn cancel_pending_workbench_action(&mut self) {
        self.git_workbench.pending = None;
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

fn wb_input(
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

fn wb_multiline(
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

fn wb_card(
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

fn wb_text(ui: &mut egui::Ui, text: &str, color: Color32, size: f32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).wrap());
}

fn wb_mono(ui: &mut egui::Ui, text: &str, palette: &Palette) {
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

fn wb_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    dialog_tag(ui, text, color);
}

fn show_sync_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    if let Some(status) = wb.status.clone() {
        wb_card(
            ui,
            palette,
            "REPOSITORY",
            status.operation.as_deref(),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(&status.branch)
                            .strong()
                            .size(14.0)
                            .color(palette.text),
                    );
                    wb_badge(ui, &format!("↑{} ↓{}", status.ahead.unwrap_or(0), status.behind.unwrap_or(0)), palette.accent);
                    if status.dirty() {
                        wb_badge(ui, &format!("{} changed", status.entries.len()), palette.warning);
                    }
                    if status.conflicted_count() > 0 {
                        wb_badge(ui, &format!("{} conflicts", status.conflicted_count()), palette.error);
                    }
                });
                wb_text(
                    ui,
                    &format!(
                        "Upstream: {} · HEAD {}",
                        status.upstream.as_deref().unwrap_or("not configured"),
                        status
                            .oid
                            .as_deref()
                            .map(|oid| &oid[..oid.len().min(12)])
                            .unwrap_or("unborn")
                    ),
                    palette.muted,
                    11.5,
                );
                wb_text(ui, &status.root.display().to_string(), palette.muted, 11.0);
                if let Some(operation) = status.operation.as_deref() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        wb_badge(ui, operation, palette.warning);
                        if dialog_small_button(
                            ui,
                            "Continue",
                            DialogButtonKind::Primary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::Continue(operation.to_owned()));
                        }
                        if dialog_small_button(
                            ui,
                            "Abort operation",
                            DialogButtonKind::Danger,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::Abort(operation.to_owned()));
                        }
                    });
                }
            },
        );
        wb_card(ui, palette, "FETCH & PULL", None, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Remote").size(11.0).color(palette.muted));
                egui::ComboBox::from_id_salt("wb-sync-remote")
                    .selected_text(if wb.selected_remote.is_empty() {
                        "all remotes"
                    } else {
                        wb.selected_remote.as_str()
                    })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(wb.selected_remote.is_empty(), "all remotes").clicked() {
                            wb.selected_remote.clear();
                        }
                        for remote in &wb.remotes {
                            if ui
                                .selectable_label(wb.selected_remote == *remote, remote)
                                .clicked()
                            {
                                wb.selected_remote = remote.clone();
                            }
                        }
                    });
                if dialog_small_button(
                    ui,
                    "Fetch",
                    DialogButtonKind::Primary,
                    !busy,
                    palette,
                )
                .clicked()
                {
                    let remote = (!wb.selected_remote.is_empty())
                        .then(|| wb.selected_remote.clone());
                    *action = Some(WorkAction::Fetch(remote));
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for mode in [PullMode::Merge, PullMode::Rebase, PullMode::FastForwardOnly] {
                    if dialog_small_button(
                        ui,
                        &format!("Pull ({})", mode.label()),
                        DialogButtonKind::Secondary,
                        !busy && status.operation.is_none(),
                        palette,
                    )
                    .on_hover_text(mode.description())
                    .clicked()
                    {
                        *action = Some(WorkAction::Pull(mode));
                    }
                }
            });
            wb_text(
                ui,
                "Fetch updates remote-tracking references without touching your working tree. Pull always asks for confirmation first.",
                palette.muted,
                11.0,
            );
        });
        wb_card(ui, palette, "PUSH & PUBLISH", None, |ui| {
            let has_upstream = status.upstream.is_some();
            let detached = status.branch == "(detached)";
            let has_commit = status.oid.is_some();
            ui.horizontal_wrapped(|ui| {
                if dialog_small_button(
                    ui,
                    "Push",
                    DialogButtonKind::Primary,
                    !busy && has_upstream && !detached && has_commit,
                    palette,
                )
                .on_hover_text(if has_upstream {
                    "Push the current branch to its configured upstream"
                } else {
                    "Configure an upstream first or use Publish branch"
                })
                .clicked()
                {
                    *action = Some(WorkAction::Push {
                        publish: false,
                        remote: None,
                    });
                }
                if dialog_small_button(
                    ui,
                    "Publish branch",
                    DialogButtonKind::Secondary,
                    !busy && !detached && has_commit,
                    palette,
                )
                .on_hover_text("Push the branch and set its upstream tracking branch")
                .clicked()
                {
                    let remote = if wb.selected_remote.is_empty() {
                        Some("origin".into())
                    } else {
                        Some(wb.selected_remote.clone())
                    };
                    *action = Some(WorkAction::Push {
                        publish: true,
                        remote,
                    });
                }
            });
            wb_text(
                ui,
                "Push only sends committed changes and never forces. Publish sets the upstream branch.",
                palette.muted,
                11.0,
            );
        });
        if let Some(warning) = lfs_warning(&wb.lfs, "Pull, push, and checkout") {
            wb_card(ui, palette, "GIT LFS WARNING", None, |ui| {
                wb_text(ui, &warning, palette.warning, 11.5);
            });
        }
        if !wb.auth.warnings.is_empty() {
            wb_card(ui, palette, "AUTHENTICATION NOTES", None, |ui| {
                for warning in &wb.auth.warnings {
                    wb_text(ui, &format!("• {warning}"), palette.warning, 11.5);
                }
                if dialog_small_button(
                    ui,
                    "Open diagnostics",
                    DialogButtonKind::Secondary,
                    true,
                    palette,
                )
                .clicked()
                {
                    wb.tab = GitTab::Tools;
                }
            });
        }
        if !wb.recent_messages.is_empty() {
            wb_card(ui, palette, "RECENT COMMITS", None, |ui| {
                for node in wb.graph.iter().take(5) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(&node.oid[..node.oid.len().min(8)])
                                .monospace()
                                .size(11.0)
                                .color(palette.accent),
                        );
                        wb_text(ui, &node.subject, palette.text, 11.5);
                        if dialog_small_button(
                            ui,
                            "Details",
                            DialogButtonKind::Secondary,
                            true,
                            palette,
                        )
                        .clicked()
                        {
                            wb.tab = GitTab::History;
                            *action = Some(WorkAction::LoadCommit(node.oid.clone()));
                        }
                    });
                }
            });
        }
    } else {
        wb_card(ui, palette, "REPOSITORY", None, |ui| {
            wb_text(ui, "Loading repository status...", palette.muted, 12.0);
        });
    }
}

fn show_changes_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    if let (Some(path), Some(document)) = (wb.conflict_path.clone(), wb.conflict.clone()) {
        wb_card(
            ui,
            palette,
            "THREE-WAY MERGE EDITOR",
            Some(&format!("{} conflict(s)", document.blocks.len())),
            |ui| {
                wb_text(ui, &format!("File: {path}"), palette.text, 12.0);
                wb_text(
                    ui,
                    "Compare current (ours), common base, and incoming (theirs). Accept each hunk independently, then mark the file resolved.",
                    palette.muted,
                    11.0,
                );
                ui.add_space(4.0);
                for (index, block) in document.blocks.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(palette.bg)
                        .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 160)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                dialog_caps(ui, &format!("HUNK {}", index + 1), palette.warning);
                            });
                            ui.add_space(4.0);
                            ui.columns(3, |columns| {
                                for (column, (title, color, lines)) in columns.iter_mut().zip([
                                    ("CURRENT (OURS)", palette.accent, &block.current),
                                    ("BASE", palette.muted, &block.base),
                                    ("INCOMING (THEIRS)", palette.insert, &block.incoming),
                                ]) {
                                    dialog_caps(column, title, color);
                                    let text = if lines.is_empty() {
                                        "(empty)".to_owned()
                                    } else {
                                        lines.concat()
                                    };
                                    column.add(
                                        egui::Label::new(
                                            RichText::new(text)
                                                .monospace()
                                                .size(10.5)
                                                .color(palette.text),
                                        )
                                        .selectable(true)
                                        .wrap(),
                                    );
                                }
                            });
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                for (label, choice, enabled) in [
                                    ("Accept current", ConflictChoice::Current, true),
                                    ("Accept incoming", ConflictChoice::Incoming, true),
                                    ("Accept base", ConflictChoice::Base, block.has_base),
                                    ("Accept both", ConflictChoice::Both, true),
                                ] {
                                    if dialog_small_button(
                                        ui,
                                        label,
                                        DialogButtonKind::Secondary,
                                        !busy && enabled,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::ResolveConflict {
                                            path: path.clone(),
                                            block: index,
                                            choice,
                                        });
                                    }
                                }
                            });
                        });
                    ui.add_space(5.0);
                }
                if document.blocks.is_empty() {
                    wb_text(
                        ui,
                        "No conflict markers remain. Mark the file resolved to stage it for the operation.",
                        palette.insert,
                        11.5,
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if dialog_small_button(
                        ui,
                        "Mark resolved",
                        DialogButtonKind::Primary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::MarkResolved(path.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Open file",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenFile(path.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Close editor",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        wb.conflict_path = None;
                        wb.conflict = None;
                    }
                });
            },
        );
    }
    let entries = wb.status.as_ref().map(|status| status.entries.clone()).unwrap_or_default();
    wb_card(
        ui,
        palette,
        "WORKING TREE CHANGES",
        Some(&format!("{} file(s)", entries.len())),
        |ui| {
            if entries.is_empty() {
                wb_text(ui, "No changes in the working tree or index.", palette.muted, 12.0);
            }
            for entry in &entries {
                let color = if entry.is_conflicted() {
                    palette.error
                } else if entry.is_untracked() {
                    palette.warning
                } else if entry.is_staged() {
                    palette.insert
                } else {
                    palette.accent
                };
                egui::Frame::NONE
                    .fill(palette.bg)
                    .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 140)))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            wb_badge(ui, entry.status.trim(), color);
                            ui.label(
                                RichText::new(&entry.path)
                                    .strong()
                                    .size(12.0)
                                    .color(palette.text),
                            );
                            if let Some(original) = &entry.original {
                                ui.label(
                                    RichText::new(format!("from {original}"))
                                        .size(11.0)
                                        .color(palette.muted),
                                );
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if dialog_small_button(
                                ui,
                                "Open",
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                *action = Some(WorkAction::OpenFile(entry.path.clone()));
                            }
                            if entry.is_conflicted() {
                                if dialog_small_button(
                                    ui,
                                    "Merge editor",
                                    DialogButtonKind::Primary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::OpenConflict(entry.path.clone()));
                                }
                                if dialog_small_button(
                                    ui,
                                    "Mark resolved",
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::MarkResolved(entry.path.clone()));
                                }
                            } else {
                                if entry.is_staged()
                                    && dialog_small_button(
                                        ui,
                                        "Unstage",
                                        DialogButtonKind::Secondary,
                                        !busy,
                                        palette,
                                    )
                                    .clicked()
                                {
                                    *action = Some(WorkAction::UnstagePath(entry.path.clone()));
                                }
                                if (!entry.is_staged() || entry.is_untracked())
                                    && dialog_small_button(
                                        ui,
                                        "Stage",
                                        DialogButtonKind::Secondary,
                                        !busy,
                                        palette,
                                    )
                                    .clicked()
                                {
                                    *action = Some(WorkAction::StagePath(entry.path.clone()));
                                }
                                if dialog_small_button(
                                    ui,
                                    "Diff",
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::LoadDiff {
                                        path: entry.path.clone(),
                                        staged: false,
                                    });
                                }
                                if entry.is_staged()
                                    && dialog_small_button(
                                        ui,
                                        "Staged diff",
                                        DialogButtonKind::Secondary,
                                        !busy,
                                        palette,
                                    )
                                    .clicked()
                                {
                                    *action = Some(WorkAction::LoadDiff {
                                        path: entry.path.clone(),
                                        staged: true,
                                    });
                                }
                                if dialog_small_button(
                                    ui,
                                    "Discard",
                                    DialogButtonKind::Danger,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::DiscardPath(entry.path.clone()));
                                }
                            }
                        });
                    });
                ui.add_space(5.0);
            }
        },
    );
    if let Some(diff) = wb.selected_diff.clone() {
        let path = wb.diff_path.clone().unwrap_or_else(|| diff.path.clone());
        let staged = wb.diff_staged;
        let mode_label = if staged { "STAGED DIFF" } else { "WORKING TREE DIFF" };
        wb_card(
            ui,
            palette,
            mode_label,
            Some(&format!(
                "{} · {} changed line(s)",
                diff.path,
                diff.changed_line_count()
            )),
            |ui| {
                if diff.binary {
                    wb_text(
                        ui,
                        "Binary file: line-level staging is unavailable. Stage/unstage the whole file from the file list.",
                        palette.warning,
                        11.5,
                    );
                }
                let hunks = diff.hunks.clone();
                for (hunk_index, hunk) in hunks.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(palette.bg)
                        .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 140)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                dialog_caps(
                                    ui,
                                    &format!("HUNK {}", hunk_index + 1),
                                    palette.muted,
                                );
                                wb_text(ui, &hunk.header, palette.muted, 10.5);
                                let all_selected = hunk
                                    .selectable_lines()
                                    .iter()
                                    .all(|line| wb.diff_selection.contains(&(hunk_index, *line)));
                                if dialog_small_button(
                                    ui,
                                    if all_selected { "Clear hunk" } else { "Select hunk" },
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    if all_selected {
                                        wb.diff_selection.retain(|(h, _)| *h != hunk_index);
                                    } else {
                                        for line in hunk.selectable_lines() {
                                            wb.diff_selection.insert((hunk_index, line));
                                        }
                                    }
                                }
                            });
                            ui.add_space(3.0);
                            for (line_index, line) in hunk.lines.iter().enumerate() {
                                match line.kind {
                                    DiffLineKind::Context => {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("  {}", line.text))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(palette.muted),
                                            )
                                            .selectable(true),
                                        );
                                    }
                                    DiffLineKind::Addition | DiffLineKind::Removal => {
                                        let key = (hunk_index, line_index);
                                        let mut checked = wb.diff_selection.contains(&key);
                                        let (prefix, color) = if line.kind == DiffLineKind::Addition {
                                            ("+", palette.insert)
                                        } else {
                                            ("-", palette.error)
                                        };
                                        ui.horizontal(|ui| {
                                            if ui.checkbox(&mut checked, "").changed() {
                                                if checked {
                                                    wb.diff_selection.insert(key);
                                                } else {
                                                    wb.diff_selection.remove(&key);
                                                }
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{prefix}{}",
                                                        line.text
                                                    ))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(color),
                                                )
                                                .selectable(true),
                                            );
                                        });
                                    }
                                    DiffLineKind::NoNewline => {}
                                }
                            }
                            ui.add_space(4.0);
                            let mut selected_now: Vec<usize> = wb
                                .diff_selection
                                .iter()
                                .filter(|(h, _)| *h == hunk_index)
                                .map(|(_, line)| *line)
                                .collect();
                            selected_now.sort_unstable();
                            let hunk_count = hunk.selectable_lines().len();
                            ui.horizontal_wrapped(|ui| {
                                if staged {
                                    if dialog_small_button(
                                        ui,
                                        "Unstage hunk",
                                        DialogButtonKind::Secondary,
                                        !busy && hunk_count > 0,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::UnstageHunk {
                                            path: path.clone(),
                                            hunk: hunk_index,
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        &format!("Unstage selected ({})", selected_now.len()),
                                        DialogButtonKind::Secondary,
                                        !busy && !selected_now.is_empty(),
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::UnstageLines {
                                            path: path.clone(),
                                            selections: vec![(hunk_index, selected_now.clone())],
                                        });
                                    }
                                } else {
                                    if dialog_small_button(
                                        ui,
                                        "Stage hunk",
                                        DialogButtonKind::Secondary,
                                        !busy && hunk_count > 0,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::StageHunk {
                                            path: path.clone(),
                                            hunk: hunk_index,
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        &format!("Stage selected ({})", selected_now.len()),
                                        DialogButtonKind::Primary,
                                        !busy && !selected_now.is_empty(),
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::StageLines {
                                            path: path.clone(),
                                            selections: vec![(hunk_index, selected_now.clone())],
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        "Discard hunk",
                                        DialogButtonKind::Danger,
                                        !busy && hunk_count > 0,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::DiscardHunk {
                                            path: path.clone(),
                                            hunk: hunk_index,
                                            line_count: hunk_count,
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        &format!("Discard selected ({})", selected_now.len()),
                                        DialogButtonKind::Danger,
                                        !busy && !selected_now.is_empty(),
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::DiscardLines {
                                            path: path.clone(),
                                            selections: vec![(hunk_index, selected_now.clone())],
                                            line_count: selected_now.len(),
                                        });
                                    }
                                }
                            });
                        });
                    ui.add_space(5.0);
                }
                ui.horizontal_wrapped(|ui| {
                    let total = diff.changed_line_count();
                    if staged {
                        if dialog_small_button(
                            ui,
                            "Unstage all",
                            DialogButtonKind::Secondary,
                            !busy && total > 0,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::UnstagePath(diff.path.clone()));
                        }
                    } else if dialog_small_button(
                        ui,
                        "Stage all in file",
                        DialogButtonKind::Secondary,
                        !busy && total > 0,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::StagePath(diff.path.clone()));
                    }
                    if !staged
                        && dialog_small_button(
                            ui,
                            "Discard all in file",
                            DialogButtonKind::Danger,
                            !busy && total > 0,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::DiscardPath(diff.path.clone()));
                    }
                });
                if diff.hunks.is_empty() && !diff.binary {
                    wb_text(ui, "No line changes in this diff.", palette.muted, 11.5);
                }
            },
        );
    }
}

fn current_commit_request(wb: &GitWorkbench) -> CommitRequest {
    CommitRequest {
        message: wb.commit_message.clone(),
        amend: wb.commit_amend,
        signoff: wb.commit_signoff,
        coauthor_name: wb.commit_coauthor_name.clone(),
        coauthor_email: wb.commit_coauthor_email.clone(),
    }
}

fn show_commit_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    let status = wb.status.clone().unwrap_or_default();
    let staged = status.staged_count();
    let conflicts = status.conflicted_count();
    wb_card(
        ui,
        palette,
        "COMMIT STAGED CHANGES",
        Some(&format!("{staged} staged · {conflicts} conflicts")),
        |ui| {
            let response = wb_multiline(
                ui,
                &mut wb.commit_message,
                "Commit subject and body",
                4,
                palette,
            );
            if !response.has_focus() {}
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Templates").size(11.0).color(palette.muted));
                for (label, prefix) in builtin_commit_templates() {
                    if dialog_small_button(
                        ui,
                        label,
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        if wb.commit_message.trim().is_empty() {
                            wb.commit_message = prefix.to_owned();
                        } else if !wb.commit_message.starts_with(prefix) {
                            wb.commit_message = format!("{prefix}{}", wb.commit_message);
                        }
                    }
                }
                if wb.commit_template.is_some()
                    && dialog_small_button(
                        ui,
                        "Repository template",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                {
                    if let Some(template) = wb.commit_template.clone() {
                        wb.commit_message = template;
                    }
                }
            });
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut wb.commit_amend, "Amend latest commit");
                ui.checkbox(&mut wb.commit_signoff, "Add sign-off (-s)");
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Co-author name").size(11.0).color(palette.muted));
                wb_input(
                    ui,
                    &mut wb.commit_coauthor_name,
                    "Pair programmer",
                    150.0,
                    palette,
                );
                ui.label(RichText::new("Email").size(11.0).color(palette.muted));
                wb_input(
                    ui,
                    &mut wb.commit_coauthor_email,
                    "pair@example.com",
                    180.0,
                    palette,
                );
            });
            if wb.commit_amend {
                wb_text(
                    ui,
                    "Amend replaces the latest commit. Leave the message empty to keep the existing message.",
                    palette.warning,
                    11.0,
                );
            }
            ui.add_space(6.0);
            let can_commit = !busy
                && conflicts == 0
                && (staged > 0 || wb.commit_amend)
                && (!wb.commit_message.trim().is_empty() || wb.commit_amend);
            let request = current_commit_request(wb);
            ui.horizontal_wrapped(|ui| {
                if dialog_small_button(
                    ui,
                    if wb.commit_amend { "Amend commit" } else { "Commit staged" },
                    DialogButtonKind::Primary,
                    can_commit,
                    palette,
                )
                .clicked()
                {
                    *action = Some(WorkAction::Commit(request.clone()));
                }
                let target_remote = if wb.selected_remote.is_empty() {
                    "origin".to_owned()
                } else {
                    wb.selected_remote.clone()
                };
                let set_upstream = status.upstream.is_none();
                let push_remote = if set_upstream {
                    Some(target_remote.clone())
                } else {
                    None
                };
                let push_target = if set_upstream {
                    target_remote.clone()
                } else {
                    status
                        .upstream
                        .clone()
                        .unwrap_or_else(|| "configured upstream".into())
                };
                if dialog_small_button(
                    ui,
                    "Commit & push",
                    DialogButtonKind::Secondary,
                    can_commit && !wb.commit_amend && status.branch != "(detached)",
                    palette,
                )
                .on_hover_text(format!(
                    "Commit staged changes then push to {push_target}{}",
                    if set_upstream { " and set upstream" } else { "" }
                ))
                .clicked()
                {
                    *action = Some(WorkAction::CommitAndPush {
                        request,
                        remote: push_remote,
                        set_upstream,
                    });
                }
                if dialog_small_button(
                    ui,
                    "Clear message",
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
                {
                    wb.commit_message.clear();
                }
            });
            if conflicts > 0 {
                wb_text(
                    ui,
                    "Resolve all conflicts in the Changes tab before committing.",
                    palette.error,
                    11.5,
                );
            }
        },
    );
    wb_card(ui, palette, "RECENT COMMIT MESSAGES", None, |ui| {
        if wb.recent_messages.is_empty() {
            wb_text(ui, "No recent commits yet.", palette.muted, 11.5);
        }
        for (index, message) in wb.recent_messages.clone().iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("#{}", index + 1))
                        .monospace()
                        .size(10.5)
                        .color(palette.muted),
                );
                let preview: String = message.lines().next().unwrap_or("").chars().take(90).collect();
                if dialog_small_button(
                    ui,
                    &preview,
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .on_hover_text(message.as_str())
                .clicked()
                {
                    wb.commit_message = message.clone();
                }
            });
        }
    });
}

fn show_branches_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    wb_card(
        ui,
        palette,
        "LOCAL BRANCHES",
        Some(&format!("{} branch(es)", wb.branches.len())),
        |ui| {
            for branch in wb.branches.clone() {
                egui::Frame::NONE
                    .fill(palette.bg)
                    .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 140)))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(&branch.name)
                                    .strong()
                                    .size(12.0)
                                    .color(if branch.current {
                                        palette.accent
                                    } else {
                                        palette.text
                                    }),
                            );
                            if branch.current {
                                wb_badge(ui, "CURRENT", palette.accent);
                            }
                            if let Some(upstream) = &branch.upstream {
                                wb_badge(ui, &format!("tracks {upstream}"), palette.insert);
                            } else {
                                wb_badge(ui, "no upstream", palette.muted);
                            }
                            ui.label(
                                RichText::new(&branch.subject)
                                    .size(11.0)
                                    .color(palette.muted),
                            );
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if !branch.current
                                && dialog_small_button(
                                    ui,
                                    "Checkout",
                                    DialogButtonKind::Primary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                            {
                                *action = Some(WorkAction::CheckoutBranch(branch.name.clone()));
                            }
                            if !branch.current
                                && dialog_small_button(
                                    ui,
                                    "Compare",
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                            {
                                *action = Some(WorkAction::CompareBranch(branch.name.clone()));
                            }
                            if dialog_small_button(
                                ui,
                                "Rename…",
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                wb.rename_old = branch.name.clone();
                                wb.rename_new = branch.name.clone();
                            }
                            if !branch.current
                                && dialog_small_button(
                                    ui,
                                    "Delete",
                                    DialogButtonKind::Danger,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                            {
                                *action = Some(WorkAction::DeleteBranch {
                                    name: branch.name.clone(),
                                    force: wb.delete_force,
                                });
                            }
                            if !branch.current {
                                ui.checkbox(&mut wb.delete_force, "force");
                            }
                        });
                    });
                ui.add_space(5.0);
            }
        },
    );
    wb_card(ui, palette, "CREATE BRANCH", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Name").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.new_branch, "feature/name", 180.0, palette);
            ui.label(RichText::new("Start").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.branch_start, "HEAD, tag, or commit", 170.0, palette);
            ui.checkbox(&mut wb.branch_checkout, "Checkout");
            if dialog_small_button(
                ui,
                "Create branch",
                DialogButtonKind::Primary,
                !busy && !wb.new_branch.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::CreateBranch {
                    name: wb.new_branch.trim().to_owned(),
                    start: (!wb.branch_start.trim().is_empty())
                        .then(|| wb.branch_start.trim().to_owned()),
                    checkout: wb.branch_checkout,
                });
            }
        });
    });
    wb_card(ui, palette, "RENAME BRANCH", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("From").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-rename-old")
                .selected_text(if wb.rename_old.is_empty() {
                    "Select branch"
                } else {
                    wb.rename_old.as_str()
                })
                .show_ui(ui, |ui| {
                    for branch in &wb.branches {
                        if ui
                            .selectable_label(wb.rename_old == branch.name, &branch.name)
                            .clicked()
                        {
                            wb.rename_old = branch.name.clone();
                        }
                    }
                });
            ui.label(RichText::new("To").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.rename_new, "new-name", 180.0, palette);
            if dialog_small_button(
                ui,
                "Rename",
                DialogButtonKind::Secondary,
                !busy
                    && !wb.rename_old.trim().is_empty()
                    && !wb.rename_new.trim().is_empty()
                    && wb.rename_old.trim() != wb.rename_new.trim(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::RenameBranch {
                    old: wb.rename_old.trim().to_owned(),
                    new: wb.rename_new.trim().to_owned(),
                });
            }
        });
    });
    wb_card(ui, palette, "COMPARE WITH BASE", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Target").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-compare-target")
                .selected_text(if wb.compare_target.is_empty() {
                    "Select branch"
                } else {
                    wb.compare_target.as_str()
                })
                .show_ui(ui, |ui| {
                    for branch in &wb.branches {
                        if !branch.current
                            && ui
                                .selectable_label(
                                    wb.compare_target == branch.name,
                                    &branch.name,
                                )
                                .clicked()
                        {
                            wb.compare_target = branch.name.clone();
                        }
                    }
                });
            if dialog_small_button(
                ui,
                "Compare",
                DialogButtonKind::Primary,
                !busy && !wb.compare_target.is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::CompareBranch(wb.compare_target.clone()));
            }
        });
        if let Some(comparison) = &wb.comparison {
            ui.add_space(5.0);
            wb_text(
                ui,
                &format!(
                    "{} vs {} · merge base {} · ahead {} · behind {}",
                    comparison.target,
                    wb.status.as_ref().map(|s| s.branch.as_str()).unwrap_or("HEAD"),
                    &comparison.merge_base[..comparison.merge_base.len().min(12)],
                    comparison.ahead,
                    comparison.behind
                ),
                palette.accent,
                11.5,
            );
            if !comparison.branch_diff_stat.trim().is_empty() {
                wb_text(ui, "Committed branch diff:", palette.muted, 11.0);
                wb_mono(ui, comparison.branch_diff_stat.trim(), palette);
            }
            if !comparison.worktree_diff_stat.trim().is_empty() {
                wb_text(ui, "Working tree vs target:", palette.muted, 11.0);
                wb_mono(ui, comparison.worktree_diff_stat.trim(), palette);
            }
            if !comparison.diff.trim().is_empty() {
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("wb-compare-diff")
                    .max_height(180.0)
                    .show(ui, |ui| wb_mono(ui, comparison.diff.trim(), palette));
            }
        }
    });
    wb_card(ui, palette, "TRACK UPSTREAM", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Branch").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.upstream_branch, "current branch", 150.0, palette);
            ui.label(RichText::new("Remote").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-upstream-remote")
                .selected_text(if wb.upstream_remote.is_empty() {
                    "Select remote"
                } else {
                    wb.upstream_remote.as_str()
                })
                .show_ui(ui, |ui| {
                    for remote in &wb.remotes {
                        if ui
                            .selectable_label(wb.upstream_remote == *remote, remote)
                            .clicked()
                        {
                            wb.upstream_remote = remote.clone();
                        }
                    }
                });
            ui.label(RichText::new("Remote branch").size(11.0).color(palette.muted));
            wb_input(
                ui,
                &mut wb.upstream_remote_branch,
                "branch name",
                160.0,
                palette,
            );
            if dialog_small_button(
                ui,
                "Set upstream",
                DialogButtonKind::Secondary,
                !busy
                    && !wb.upstream_branch.trim().is_empty()
                    && !wb.upstream_remote.is_empty()
                    && !wb.upstream_remote_branch.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::SetUpstream {
                    branch: wb.upstream_branch.trim().to_owned(),
                    remote: wb.upstream_remote.clone(),
                    remote_branch: wb.upstream_remote_branch.trim().to_owned(),
                });
            }
        });
    });
}

fn show_tags_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    wb_card(
        ui,
        palette,
        "TAGS",
        Some(&format!("{} tag(s)", wb.tags.len())),
        |ui| {
            if wb.tags.is_empty() {
                wb_text(ui, "No tags in this repository.", palette.muted, 11.5);
            }
            for tag in wb.tags.clone() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(
                        ui,
                        if tag.annotated { "ANNOTATED" } else { "LIGHTWEIGHT" },
                        if tag.annotated { palette.insert } else { palette.accent },
                    );
                    ui.label(
                        RichText::new(&tag.name)
                            .strong()
                            .size(12.0)
                            .color(palette.text),
                    );
                    ui.label(
                        RichText::new(&tag.oid[..tag.oid.len().min(10)])
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if !tag.message.is_empty() {
                        ui.label(
                            RichText::new(&tag.message).size(11.0).color(palette.muted),
                        );
                    }
                    if !wb.tag_push_remote.is_empty()
                        && dialog_small_button(
                            ui,
                            "Push",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::PushTag {
                            remote: wb.tag_push_remote.clone(),
                            name: tag.name.clone(),
                        });
                    }
                    if dialog_small_button(
                        ui,
                        "Delete",
                        DialogButtonKind::Danger,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::DeleteTag(tag.name.clone()));
                    }
                });
            }
        },
    );
    wb_card(ui, palette, "CREATE TAG", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Name").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.tag_name, "v1.0.0", 130.0, palette);
            ui.label(RichText::new("Target").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.tag_target, "HEAD (default)", 170.0, palette);
            ui.checkbox(&mut wb.tag_annotated, "Annotated");
            if dialog_small_button(
                ui,
                "Create tag",
                DialogButtonKind::Primary,
                !busy && !wb.tag_name.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::CreateTag {
                    name: wb.tag_name.trim().to_owned(),
                    target: (!wb.tag_target.trim().is_empty())
                        .then(|| wb.tag_target.trim().to_owned()),
                    message: wb
                        .tag_annotated
                        .then(|| wb.tag_message.trim().to_owned())
                        .filter(|message| !message.is_empty()),
                });
            }
        });
        if wb.tag_annotated {
            ui.add_space(4.0);
            wb_multiline(ui, &mut wb.tag_message, "Annotation message", 2, palette);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Push remote").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-tag-push-remote")
                .selected_text(if wb.tag_push_remote.is_empty() {
                    "Select remote"
                } else {
                    wb.tag_push_remote.as_str()
                })
                .show_ui(ui, |ui| {
                    for remote in &wb.remotes {
                        if ui
                            .selectable_label(wb.tag_push_remote == *remote, remote)
                            .clicked()
                        {
                            wb.tag_push_remote = remote.clone();
                        }
                    }
                });
        });
    });
}

fn show_stash_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    wb_card(ui, palette, "SAVE STASH", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            wb_input(
                ui,
                &mut wb.stash_message,
                "Stash message (optional)",
                260.0,
                palette,
            );
            ui.checkbox(&mut wb.stash_include_untracked, "Include untracked");
            if dialog_small_button(
                ui,
                "Save stash",
                DialogButtonKind::Primary,
                !busy,
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::SaveStash {
                    message: wb.stash_message.trim().to_owned(),
                    include_untracked: wb.stash_include_untracked,
                });
            }
        });
    });
    wb_card(
        ui,
        palette,
        "STASH LIST",
        Some(&format!("{} stash(es)", wb.stashes.len())),
        |ui| {
            if wb.stashes.is_empty() {
                wb_text(ui, "No stashes saved.", palette.muted, 11.5);
            }
            for stash in wb.stashes.clone() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(ui, &stash.selector, palette.accent);
                    wb_text(ui, &stash.message, palette.text, 11.5);
                    ui.label(
                        RichText::new(&stash.date).size(10.5).color(palette.muted),
                    );
                    if dialog_small_button(
                        ui,
                        "Apply",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::ApplyStash(stash.selector.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Pop",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::PopStash(stash.selector.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Drop",
                        DialogButtonKind::Danger,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::DropStash(stash.selector.clone()));
                    }
                });
                ui.add_space(3.0);
            }
        },
    );
}

fn show_history_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    active_rel: &str,
    action: &mut Option<WorkAction>,
) {
    let status_for_graph = wb.status.clone();
    wb_card(
        ui,
        palette,
        "COMMIT GRAPH",
        Some(&format!("{} commit(s)", wb.graph.len())),
        |ui| {
            if let Some(status) = status_for_graph.as_ref() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(ui, &status.branch, palette.accent);
                    wb_badge(
                        ui,
                        &format!(
                            "↑ {} ahead · ↓ {} behind",
                            status.ahead.unwrap_or(0),
                            status.behind.unwrap_or(0)
                        ),
                        if status.upstream.is_some() {
                            palette.insert
                        } else {
                            palette.muted
                        },
                    );
                    if let Some(comparison) = wb.comparison.as_ref() {
                        wb_badge(
                            ui,
                            &format!(
                                "vs {}: {} ahead / {} behind",
                                comparison.target, comparison.ahead, comparison.behind
                            ),
                            palette.warning,
                        );
                    }
                });
                ui.add_space(4.0);
            }
            let merge_base = wb
                .comparison
                .as_ref()
                .map(|comparison| comparison.merge_base.clone());
            if wb.graph.is_empty() {
                wb_text(ui, "No commits yet.", palette.muted, 11.5);
            }
            egui::ScrollArea::vertical()
                .id_salt("wb-graph")
                .max_height(260.0)
                .show(ui, |ui| {
                    for node in wb.graph.clone() {
                        let selected = wb.selected_commit.as_deref() == Some(node.oid.as_str());
                        ui.horizontal_wrapped(|ui| {
                            let lane_indent = "  ".repeat(node.lane.min(8));
                            ui.label(
                                RichText::new(format!("{lane_indent}●"))
                                    .monospace()
                                    .size(11.0)
                                    .color(if selected { palette.accent } else { palette.insert }),
                            );
                            ui.label(
                                RichText::new(&node.oid[..node.oid.len().min(8)])
                                    .monospace()
                                    .size(10.5)
                                    .color(palette.muted),
                            );
                            if merge_base.as_deref() == Some(node.oid.as_str()) {
                                wb_badge(ui, "merge-base", palette.warning);
                            }
                            for reference in &node.refs {
                                let color = match reference.kind {
                                    RefKind::Head => palette.accent,
                                    RefKind::Branch => palette.insert,
                                    RefKind::Remote => palette.keyword,
                                    RefKind::Tag => palette.warning,
                                    RefKind::Other => palette.muted,
                                };
                                let reference_label = if reference.kind == RefKind::Tag {
                                    format!("tag:{}", reference.name)
                                } else {
                                    reference.name.clone()
                                };
                                wb_badge(ui, &reference_label, color);
                            }
                            if dialog_small_button(
                                ui,
                                if selected { "Selected" } else { "Details" },
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                *action = Some(WorkAction::LoadCommit(node.oid.clone()));
                            }
                            ui.label(
                                RichText::new(format!("{} · {}", node.subject, node.author))
                                    .size(11.0)
                                    .color(palette.text),
                            );
                        });
                    }
                });
        },
    );
    if let Some(details) = wb.details.clone() {
        wb_card(
            ui,
            palette,
            "COMMIT DETAILS",
            details.node.as_ref().map(|node| node.oid.as_str()),
            |ui| {
                if let Some(node) = details.node.as_ref() {
                    ui.label(
                        RichText::new(&node.subject)
                            .strong()
                            .size(13.0)
                            .color(palette.text),
                    );
                    wb_text(
                        ui,
                        &format!("{} <{}> · {}", node.author, node.email, node.date),
                        palette.muted,
                        11.5,
                    );
                    wb_text(
                        ui,
                        &format!("Parents: {}", node.parents.join(", ")),
                        palette.muted,
                        11.0,
                    );
                    if !node.body.is_empty() && node.body != node.subject {
                        wb_mono(ui, &node.body, palette);
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if dialog_small_button(
                            ui,
                            "Cherry-pick",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::CherryPick(node.oid.clone()));
                        }
                        if dialog_small_button(
                            ui,
                            "Revert",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::Revert(node.oid.clone()));
                        }
                        if dialog_small_button(
                            ui,
                            "Use for reset",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            wb.reset_rev = node.oid.clone();
                        }
                    });
                }
                if !details.files.is_empty() {
                    ui.add_space(5.0);
                    dialog_caps(ui, "FILES", palette.muted);
                    for file in &details.files {
                        ui.horizontal_wrapped(|ui| {
                            wb_badge(
                                ui,
                                file.status.trim(),
                                if file.status.starts_with('D') {
                                    palette.error
                                } else {
                                    palette.insert
                                },
                            );
                            ui.label(
                                RichText::new(&file.path)
                                    .monospace()
                                    .size(11.0)
                                    .color(palette.text),
                            );
                            if dialog_small_button(
                                ui,
                                "File history",
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                wb.history_path = file.path.clone();
                                *action = Some(WorkAction::LoadFileHistory(file.path.clone()));
                            }
                        });
                    }
                }
                if !details.diff_stat.trim().is_empty() {
                    wb_mono(ui, details.diff_stat.trim(), palette);
                }
                if !details.diff.trim().is_empty() {
                    egui::ScrollArea::both()
                        .id_salt("wb-commit-diff")
                        .max_height(200.0)
                        .show(ui, |ui| wb_mono(ui, details.diff.trim(), palette));
                }
            },
        );
    }
    wb_card(ui, palette, "BLAME VIEW", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Path").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.blame_path, "src/main.rs", 220.0, palette);
            if !active_rel.is_empty()
                && dialog_small_button(
                    ui,
                    &format!("Use active: {active_rel}"),
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
            {
                wb.blame_path = active_rel.to_owned();
            }
            ui.label(RichText::new("Lines").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.blame_start, "start", 60.0, palette);
            wb_input(ui, &mut wb.blame_end, "end", 60.0, palette);
            if dialog_small_button(
                ui,
                "Load blame",
                DialogButtonKind::Primary,
                !busy && !wb.blame_path.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                let start = wb.blame_start.trim().parse::<u32>().ok();
                let end = wb.blame_end.trim().parse::<u32>().ok();
                *action = Some(WorkAction::LoadBlame {
                    path: wb.blame_path.trim().to_owned(),
                    start,
                    end,
                });
            }
        });
        if let Some((path, lines)) = wb.blame.clone() {
            ui.add_space(5.0);
            wb_text(ui, &format!("Blame for {path}"), palette.accent, 11.5);
            egui::ScrollArea::both()
                .id_salt("wb-blame")
                .max_height(220.0)
                .show(ui, |ui| {
                    for line in lines {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("{:>4}", line.line))
                                    .monospace()
                                    .size(10.5)
                                    .color(palette.muted),
                            );
                            if dialog_small_button(
                                ui,
                                &line.oid[..line.oid.len().min(8)],
                                DialogButtonKind::Secondary,
                                !busy && !line.oid.is_empty(),
                                palette,
                            )
                            .on_hover_text(format!(
                                "{} <{}> {} · {}",
                                line.author, line.author, line.date, line.summary
                            ))
                            .clicked()
                            {
                                *action = Some(WorkAction::LoadCommit(line.oid.clone()));
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    line.author,
                                    line.date.split(' ').next().unwrap_or(&line.date)
                                ))
                                .size(10.5)
                                .color(palette.muted),
                            );
                            ui.label(
                                RichText::new(line.content.as_str())
                                    .monospace()
                                    .size(10.5)
                                    .color(palette.text),
                            );
                        });
                    }
                });
        }
    });
    wb_card(ui, palette, "LINE & FILE HISTORY", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Path").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.history_path, "src/main.rs", 220.0, palette);
            if !active_rel.is_empty()
                && dialog_small_button(
                    ui,
                    "Use active file",
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
            {
                wb.history_path = active_rel.to_owned();
            }
            if dialog_small_button(
                ui,
                "File history",
                DialogButtonKind::Primary,
                !busy && !wb.history_path.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::LoadFileHistory(
                    wb.history_path.trim().to_owned(),
                ));
            }
            ui.label(RichText::new("Line").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.history_line, "1", 55.0, palette);
            if dialog_small_button(
                ui,
                "Line history",
                DialogButtonKind::Secondary,
                !busy
                    && !wb.history_path.trim().is_empty()
                    && wb.history_line.trim().parse::<u32>().is_ok(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::LoadLineHistory {
                    path: wb.history_path.trim().to_owned(),
                    line: wb.history_line.trim().parse().unwrap_or(1),
                });
            }
        });
        if let Some((path, nodes)) = wb.file_history.clone() {
            ui.add_space(5.0);
            wb_text(ui, &format!("File history: {path}"), palette.accent, 11.5);
            for node in nodes {
                show_history_node_row(ui, palette, busy, &node, action);
            }
        }
        if let Some((path, line, nodes)) = wb.line_history.clone() {
            ui.add_space(5.0);
            wb_text(
                ui,
                &format!("Line history: {path}:{line}"),
                palette.accent,
                11.5,
            );
            for node in nodes {
                show_history_node_row(ui, palette, busy, &node, action);
            }
        }
    });
    wb_card(ui, palette, "REWRITE & CLEANUP ALTERNATIVES", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Reset target").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.reset_rev, "HEAD~1", 150.0, palette);
            for mode in [ResetMode::Soft, ResetMode::Mixed, ResetMode::Hard] {
                if dialog_small_button(
                    ui,
                    &format!("Reset {}", mode.label()),
                    if mode == ResetMode::Hard {
                        DialogButtonKind::Danger
                    } else {
                        DialogButtonKind::Secondary
                    },
                    !busy && !wb.reset_rev.trim().is_empty(),
                    palette,
                )
                .on_hover_text(mode.description())
                .clicked()
                {
                    *action = Some(WorkAction::Reset {
                        rev: wb.reset_rev.trim().to_owned(),
                        mode,
                    });
                }
            }
        });
        wb_text(
            ui,
            "Interactive-style alternatives: squash recent commits, reword the latest, or remove the latest commit while keeping its changes staged.",
            palette.muted,
            11.0,
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Squash last").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.cleanup_count, "2", 45.0, palette);
            wb_input(
                ui,
                &mut wb.cleanup_message,
                "Replacement commit message",
                250.0,
                palette,
            );
            if dialog_small_button(
                ui,
                "Squash",
                DialogButtonKind::Secondary,
                !busy
                    && wb.cleanup_count.trim().parse::<usize>().is_ok_and(|count| count >= 2)
                    && !wb.cleanup_message.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::Squash {
                    count: wb.cleanup_count.trim().parse().unwrap_or(2),
                    message: wb.cleanup_message.trim().to_owned(),
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Reword latest").size(11.0).color(palette.muted));
            wb_input(
                ui,
                &mut wb.reword_message,
                "New message for HEAD",
                250.0,
                palette,
            );
            if dialog_small_button(
                ui,
                "Reword",
                DialogButtonKind::Secondary,
                !busy && !wb.reword_message.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::Reword(wb.reword_message.trim().to_owned()));
            }
            if dialog_small_button(
                ui,
                "Undo last commit (keep changes)",
                DialogButtonKind::Secondary,
                !busy,
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::UndoLastCommit);
            }
        });
    });
}

fn show_history_node_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    busy: bool,
    node: &CommitNode,
    action: &mut Option<WorkAction>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(&node.oid[..node.oid.len().min(8)])
                .monospace()
                .size(10.5)
                .color(palette.accent),
        );
        ui.label(
            RichText::new(format!("{} · {} · {}", node.subject, node.author, node.date))
                .size(11.0)
                .color(palette.text),
        );
        if dialog_small_button(
            ui,
            "Details",
            DialogButtonKind::Secondary,
            !busy,
            palette,
        )
        .clicked()
        {
            *action = Some(WorkAction::LoadCommit(node.oid.clone()));
        }
    });
}

fn show_tools_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    active_rel: &str,
    action: &mut Option<WorkAction>,
) {
    let _ = active_rel;
    wb_card(
        ui,
        palette,
        "REPOSITORIES OVERVIEW",
        Some(&format!("{} repositor{}", wb.repositories.len(), if wb.repositories.len() == 1 { "y" } else { "ies" })),
        |ui| {
            if wb.repositories.is_empty() {
                wb_text(ui, "No repositories discovered in this workspace.", palette.muted, 11.5);
            }
            for repo in wb.repositories.clone() {
                ui.horizontal_wrapped(|ui| {
                    let active = wb.repo.as_deref() == Some(repo.root.as_path());
                    ui.label(
                        RichText::new(&repo.name)
                            .strong()
                            .size(12.0)
                            .color(if active { palette.accent } else { palette.text }),
                    );
                    wb_badge(ui, &repo.branch, palette.insert);
                    wb_badge(
                        ui,
                        &format!("{} changed", repo.entries.len()),
                        if repo.entries.is_empty() {
                            palette.muted
                        } else {
                            palette.warning
                        },
                    );
                    ui.label(
                        RichText::new(repo.root.display().to_string())
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if !active
                        && dialog_small_button(
                            ui,
                            "Use",
                            DialogButtonKind::Primary,
                            !busy,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::SelectRepo(repo.root.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Open folder",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenFolder(repo.root.clone()));
                    }
                });
            }
            for warning in &wb.warnings {
                wb_text(ui, &format!("• {warning}"), palette.warning, 11.0);
            }
        },
    );
    wb_card(
        ui,
        palette,
        "WORKTREES",
        Some(&format!("{} worktree(s)", wb.worktrees.len())),
        |ui| {
            for worktree in wb.worktrees.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(worktree.path.display().to_string())
                            .strong()
                            .size(11.5)
                            .color(palette.text),
                    );
                    if worktree.main {
                        wb_badge(ui, "MAIN", palette.accent);
                    }
                    if let Some(branch) = &worktree.branch {
                        wb_badge(ui, branch, palette.insert);
                    }
                    if worktree.detached {
                        wb_badge(ui, "DETACHED", palette.warning);
                    }
                    if let Some(locked) = &worktree.locked {
                        wb_badge(ui, &format!("LOCKED {locked}"), palette.warning);
                    }
                    if let Some(prunable) = &worktree.prunable {
                        wb_badge(ui, &format!("PRUNABLE {prunable}"), palette.error);
                    }
                    ui.label(
                        RichText::new(&worktree.head[..worktree.head.len().min(10)])
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if dialog_small_button(
                        ui,
                        "Open",
                        DialogButtonKind::Secondary,
                        !busy && worktree.path.is_dir(),
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenFolder(worktree.path.clone()));
                    }
                    if !worktree.main
                        && dialog_small_button(
                            ui,
                            "Remove",
                            DialogButtonKind::Danger,
                            !busy,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::RemoveWorktree(worktree.path.clone()));
                    }
                });
            }
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("New path").size(11.0).color(palette.muted));
                wb_input(
                    ui,
                    &mut wb.worktree_path,
                    "C:\\worktree-path",
                    200.0,
                    palette,
                );
                ui.label(RichText::new("Branch").size(11.0).color(palette.muted));
                wb_input(ui, &mut wb.worktree_branch, "feature/worktree", 160.0, palette);
                ui.checkbox(&mut wb.worktree_create_branch, "New branch");
                if dialog_small_button(
                    ui,
                    "Create worktree",
                    DialogButtonKind::Primary,
                    !busy
                        && !wb.worktree_path.trim().is_empty()
                        && !wb.worktree_branch.trim().is_empty(),
                    palette,
                )
                .clicked()
                {
                    *action = Some(WorkAction::CreateWorktree {
                        path: PathBuf::from(wb.worktree_path.trim()),
                        branch: wb.worktree_branch.trim().to_owned(),
                        create_branch: wb.worktree_create_branch,
                    });
                }
            });
            wb_text(
                ui,
                "Removal never forces: Git refuses to remove a worktree with uncommitted or untracked changes, and the main worktree is protected.",
                palette.muted,
                11.0,
            );
        },
    );
    wb_card(
        ui,
        palette,
        "SUBMODULES",
        Some(&format!("{} submodule(s)", wb.submodules.len())),
        |ui| {
            if wb.submodules.is_empty() {
                wb_text(ui, "No submodules detected.", palette.muted, 11.5);
            }
            for module in wb.submodules.clone() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(
                        ui,
                        &format!("[{}]", module.status.trim()),
                        if module.status == " " {
                            palette.insert
                        } else {
                            palette.warning
                        },
                    );
                    ui.label(
                        RichText::new(&module.path)
                            .strong()
                            .size(11.5)
                            .color(palette.text),
                    );
                    ui.label(
                        RichText::new(&module.oid[..module.oid.len().min(10)])
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if !module.describe.is_empty() {
                        ui.label(
                            RichText::new(&module.describe)
                                .size(10.5)
                                .color(palette.muted),
                        );
                    }
                    if dialog_small_button(
                        ui,
                        "Update",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::UpdateSubmodule(Some(module.path.clone())));
                    }
                    if dialog_small_button(
                        ui,
                        "Open",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenSubmodule(module.path.clone()));
                    }
                });
            }
            if !wb.submodules.is_empty()
                && dialog_small_button(
                    ui,
                    "Update all submodules",
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
            {
                *action = Some(WorkAction::UpdateSubmodule(None));
            }
        },
    );
    wb_card(ui, palette, "GIT LFS", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            wb_badge(
                ui,
                if wb.lfs.installed { "INSTALLED" } else { "NOT INSTALLED" },
                if wb.lfs.installed {
                    palette.insert
                } else {
                    palette.warning
                },
            );
            if !wb.lfs.version.is_empty() {
                ui.label(
                    RichText::new(&wb.lfs.version)
                        .monospace()
                        .size(11.0)
                        .color(palette.muted),
                );
            }
            wb_badge(
                ui,
                if wb.lfs.uses_lfs { "USES LFS" } else { "NO LFS" },
                if wb.lfs.uses_lfs {
                    palette.accent
                } else {
                    palette.muted
                },
            );
        });
        if wb.lfs.uses_lfs {
            wb_text(
                ui,
                &format!(
                    "Tracked LFS files: {} · pointer files detected: {} · LFS locks/smudge downloads are not supported by Nova.",
                    wb.lfs.files.len(),
                    wb.lfs.pointer_files.len()
                ),
                palette.text,
                11.5,
            );
        }
        if let Some(warning) = lfs_warning(&wb.lfs, "Checkout or pull") {
            wb_text(ui, &warning, palette.warning, 11.5);
        } else {
            wb_text(
                ui,
                "LFS status only inspects files and pointer content; Git LFS operations are delegated to the installed Git LFS extension.",
                palette.muted,
                11.0,
            );
        }
        for file in wb.lfs.files.iter().take(20) {
            wb_mono(ui, file, palette);
        }
        for file in wb.lfs.pointer_files.iter().take(10) {
            wb_text(ui, &format!("Unresolved LFS pointer: {file}"), palette.warning, 11.0);
        }
    });
    wb_card(ui, palette, "CREDENTIALS & SSH DIAGNOSTICS", None, |ui| {
        wb_text(
            ui,
            "Diagnostics never display passwords, tokens, or private key contents. Remote userinfo for HTTP(S) is redacted.",
            palette.muted,
            11.0,
        );
        if wb.auth.remotes.is_empty() {
            wb_text(ui, "No remotes configured.", palette.muted, 11.5);
        }
        for remote in &wb.auth.remotes {
            ui.horizontal_wrapped(|ui| {
                wb_badge(ui, &remote.name, palette.accent);
                wb_badge(ui, &remote.kind.to_uppercase(), palette.muted);
                ui.label(
                    RichText::new(&remote.url)
                        .monospace()
                        .size(11.0)
                        .color(palette.text),
                );
            });
        }
        wb_text(
            ui,
            &format!(
                "Credential helpers: {}",
                if wb.auth.credential_helpers.is_empty() {
                    "none configured".to_owned()
                } else {
                    wb.auth.credential_helpers.join(", ")
                }
            ),
            palette.text,
            11.5,
        );
        wb_text(
            ui,
            &format!(
                "SSH agent socket visible: {} · GIT_SSH_COMMAND: {}",
                if wb.auth.ssh_auth_sock_configured { "yes" } else { "no" },
                wb.auth.git_ssh_command.as_deref().unwrap_or("not set")
            ),
            palette.text,
            11.5,
        );
        for warning in &wb.auth.warnings {
            wb_text(ui, &format!("• {warning}"), palette.warning, 11.5);
        }
    });
    wb_card(
        ui,
        palette,
        "REPOSITORY OPERATION LOG",
        Some(&format!("{} recorded", wb.log.records.len())),
        |ui| {
            if wb.log.records.is_empty() {
                wb_text(ui, "No operations recorded yet.", palette.muted, 11.5);
            }
            let mut shown = VecDeque::new();
            for record in wb.log.records.iter().rev().take(30) {
                shown.push_back(record.clone());
            }
            for record in shown {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(record.time_label())
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    wb_badge(ui, &record.action, palette.accent);
                    wb_text(ui, &record.summary, palette.text, 11.5);
                    ui.label(
                        RichText::new(&record.repo)
                            .size(10.0)
                            .color(palette.muted),
                    );
                });
                if let Some(hint) = &record.undo_hint {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Undo hint: {hint}"))
                                .size(10.5)
                                .color(palette.warning),
                        );
                        if dialog_small_button(
                            ui,
                            "Copy hint",
                            DialogButtonKind::Secondary,
                            true,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::CopyText(hint.clone()));
                        }
                    });
                }
                ui.add_space(3.0);
            }
        },
    );
}
