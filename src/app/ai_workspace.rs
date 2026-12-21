use super::*;
use crate::ai::assist::{
    CompletionDebounce, CommitMessagePreview, InlineActionKind, SearchReplaceOptions,
    command_suggestion_prompt, inline_action_prompt, parse_command_suggestion, sanitize_completion,
};
use crate::ai::context::{
    ContextAttachment, DiagnosticItem, attachment_for_diagnostics,
    attachment_for_file, attachment_for_folder, attachment_for_git_diff_filtered,
    attachment_for_symbol_checked, attachment_for_terminal_selection,
    attachment_for_test_failures,
};
use crate::ai::patch::AiApplyHistory;
#[cfg(test)]
use crate::ai::patch::FilePatchProposal;
use crate::ai::provider::{CancelFlag, ProviderRequest, ProviderResponse, complete};
use crate::ai::safety::{AuditEntry, CommandRisk, CommandSuggestion, log_action, read_audit};
use crate::ai::threads::{AiMemory, AiThreadStore};
use crate::ai::{AiIndexState, ContextBundle, ContextManager, IndexOptions, IndexStatus};
use crate::settings::{AiChatMessage, AiChatRole, AiWorkflowKind};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread;

pub(super) struct AiCommitState {
    pub receiver: Option<Receiver<Result<(ProviderResponse, String), String>>>,
    pub cancel: Option<CancelFlag>,
    pub loading: bool,
    pub preview: Option<CommitMessagePreview>,
    pub error: Option<String>,
}

impl Default for AiCommitState {
    fn default() -> Self {
        Self {
            receiver: None,
            cancel: None,
            loading: false,
            preview: None,
            error: None,
        }
    }
}

pub(super) struct AiReplaceForm {
    pub find: String,
    pub replacement: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub error: Option<String>,
}

impl Default for AiReplaceForm {
    fn default() -> Self {
        Self {
            find: String::new(),
            replacement: String::new(),
            regex: false,
            case_sensitive: true,
            whole_word: false,
            error: None,
        }
    }
}

pub(super) struct AiTerminalSuggestState {
    pub goal: String,
    pub include_terminal: bool,
    pub receiver: Option<Receiver<Result<(CommandSuggestion, ProviderResponse), String>>>,
    pub cancel: Option<CancelFlag>,
    pub loading: bool,
    pub suggestion: Option<CommandSuggestion>,
    pub error: Option<String>,
}

impl Default for AiTerminalSuggestState {
    fn default() -> Self {
        Self {
            goal: String::new(),
            include_terminal: true,
            receiver: None,
            cancel: None,
            loading: false,
            suggestion: None,
            error: None,
        }
    }
}

pub(super) struct AiGhostCompletion {
    pub key: String,
    pub text: String,
    pub document_id: String,
    pub row: usize,
    pub col: usize,
}

pub(super) struct AiGhostState {
    pub debounce: CompletionDebounce,
    pub last_key: Option<String>,
    pub current_key: Option<String>,
    pub requested_key: Option<String>,
    pub pending_key: Option<String>,
    pub receiver: Option<Receiver<Result<ProviderResponse, String>>>,
    pub cancel: Option<CancelFlag>,
    pub ghost: Option<AiGhostCompletion>,
    pub rejected_key: Option<String>,
    pub generation: u64,
}

impl Default for AiGhostState {
    fn default() -> Self {
        Self {
            debounce: CompletionDebounce::new(Duration::from_millis(400)),
            last_key: None,
            current_key: None,
            requested_key: None,
            pending_key: None,
            receiver: None,
            cancel: None,
            ghost: None,
            rejected_key: None,
            generation: 0,
        }
    }
}

#[derive(Default)]
pub(super) struct AiWorkspaceState {
    pub root: Option<PathBuf>,
    pub index: AiIndexState,
    pub index_excluded: String,
    pub threads: AiThreadStore,
    pub threads_root: Option<PathBuf>,
    pub threads_error: Option<String>,
    pub memory: AiMemory,
    pub memory_opted_in: bool,
    pub memory_root: Option<PathBuf>,
    pub attachments: ContextManager,
    pub last_context: Option<ContextBundle>,
    pub audit: Vec<AuditEntry>,
    pub show_threads: bool,
    pub show_context: bool,
    pub show_workflows: bool,
    pub show_tools: bool,
    pub show_memory: bool,
    pub show_audit: bool,
    pub thread_query: String,
    pub thread_rename: Option<(u64, String)>,
    pub thread_delete_confirm: Option<u64>,
    pub workflow_kind: AiWorkflowKind,
    pub workflow_input: String,
    pub memory_input: String,
    pub proposal_edits: HashMap<String, String>,
    pub editing_proposal: Option<String>,
    pub apply_history: AiApplyHistory,
    pub commit: AiCommitState,
    pub replace: AiReplaceForm,
    pub terminal_suggest: AiTerminalSuggestState,
    pub ghost: AiGhostState,
}

impl EditorApp {
    pub(super) fn sync_ai_workspace(&mut self) {
        let root = self.workspace.root().map(Path::to_path_buf);
        if self.ai_workspace.root != root {
            self.ai_workspace.root = root.clone();
            self.cancel_ai_pending_work();
            if let Some(cancel) = self.ai_workspace.commit.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            if let Some(cancel) = self.ai_workspace.terminal_suggest.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.ai_workspace.attachments.clear();
            self.ai_workspace.last_context = None;
            self.ai_workspace.proposal_edits.clear();
            self.ai_workspace.editing_proposal = None;
            self.ai_workspace.apply_history.clear();
            self.ai_workspace.commit = AiCommitState::default();
            self.ai_workspace.replace = AiReplaceForm::default();
            self.ai_workspace.terminal_suggest = AiTerminalSuggestState::default();
            self.ai_workspace.audit.clear();
            self.ai_workspace.threads_error = None;
            self.ai_workspace.threads = AiThreadStore::default();
            self.ai_workspace.threads_root = None;
            self.ai_workspace.memory = AiMemory::default();
            self.ai_workspace.memory_root = None;
            self.ai_workspace.memory_opted_in = self.config.ai.memory_opt_in;
            self.ai_workspace.thread_rename = None;
            self.ai_workspace.thread_delete_confirm = None;
            self.ai_workspace.thread_query.clear();
            self.ai_chat.messages.clear();
            self.ai_ghost_cancel();
            if let Some(root) = root.clone() {
                match AiThreadStore::load(&root) {
                    Ok(store) => {
                        self.ai_workspace.threads = store;
                        self.ai_workspace.threads_root = Some(root.clone());
                        if let Some(thread) = self.ai_workspace.threads.active() {
                            self.ai_chat.messages = thread.messages.clone();
                        }
                    }
                    Err(error) => {
                        self.ai_workspace.threads_error = Some(error);
                        self.ai_workspace.threads_root = Some(root.clone());
                    }
                }
                self.ai_workspace.audit = read_audit(&root);
                self.ai_workspace.memory_opted_in = self.config.ai.memory_opt_in;
                self.reload_ai_memory();
                self.rebuild_ai_index();
            } else {
                self.ai_workspace.index.rebuild(None, IndexOptions::default());
                self.ai_workspace.index_excluded.clear();
            }
        } else if self.ai_workspace.memory_opted_in != self.config.ai.memory_opt_in {
            self.ai_workspace.memory_opted_in = self.config.ai.memory_opt_in;
            self.reload_ai_memory();
        }
        if self.ai_workspace.root.is_some() && self.ai_workspace.threads_root.is_none() {
            let root = self.ai_workspace.root.clone();
            if let Some(root) = root {
                match AiThreadStore::load(&root) {
                    Ok(store) => {
                        if let Some(thread) = store.active() {
                            if self.ai_chat.messages.is_empty() {
                                self.ai_chat.messages = thread.messages.clone();
                            }
                        }
                        self.ai_workspace.threads = store;
                        self.ai_workspace.threads_root = Some(root);
                    }
                    Err(error) => {
                        self.ai_workspace.threads_error = Some(error);
                        self.ai_workspace.threads_root = Some(root);
                    }
                }
            }
        }
    }

    pub(super) fn ai_toggle_inline_completion(&mut self) {
        let enabled = !self.config.ai.inline_completion;
        self.config.ai.inline_completion = enabled;
        self.base_config.ai.inline_completion = enabled;
        if self.settings_open {
            self.settings_draft.ai.inline_completion = enabled;
        }
        if let Some(directory) = self.ai_workspace_root_settings()
            && let Err(error) = save_editor_config(&directory, &self.base_config)
        {
            self.status = format!("Could not save inline completion setting: {error}");
            return;
        }
        if !enabled {
            self.ai_ghost_cancel();
        }
        self.status = if enabled {
            "Inline AI ghost completion enabled".to_owned()
        } else {
            "Inline AI ghost completion disabled".to_owned()
        };
    }

    fn ai_workspace_root_settings(&self) -> Option<PathBuf> {
        self.config_dir.clone()
    }

    pub(super) fn reload_ai_memory(&mut self) {
        let Some(root) = self.ai_workspace.root.clone() else {
            self.ai_workspace.memory = AiMemory::default();
            self.ai_workspace.memory_root = None;
            return;
        };
        if self.config.ai.memory_opt_in {
            match AiMemory::load(&root) {
                Ok(memory) => {
                    self.ai_workspace.memory = memory;
                    self.ai_workspace.memory_root = Some(root);
                }
                Err(error) => {
                    self.status = format!("Could not load AI memory: {error}");
                    self.ai_workspace.memory = AiMemory::default();
                    self.ai_workspace.memory_root = Some(root);
                }
            }
        } else {
            self.ai_workspace.memory = AiMemory::default();
            self.ai_workspace.memory_root = None;
        }
    }

    pub(super) fn save_ai_memory(&mut self) {
        let Some(root) = self.ai_workspace.root.clone() else {
            return;
        };
        if !self.config.ai.memory_opt_in {
            return;
        }
        if let Err(error) = self.ai_workspace.memory.save(&root) {
            self.status = format!("Could not save AI memory: {error}");
        }
    }

    pub(super) fn set_ai_memory_opt_in(&mut self, enabled: bool) {
        if let Some(root) = self.workspace.root().map(Path::to_path_buf) {
            let mut workspace = settings::load_workspace_settings(&root)
                .ok()
                .flatten()
                .unwrap_or_default();
            workspace
                .ai
                .get_or_insert_with(Default::default)
                .memory_opt_in = Some(enabled);
            match settings::save_workspace_settings(&root, &workspace) {
                Ok(()) => {
                    self.workspace_settings = workspace.clone();
                    self.workspace_settings_draft = workspace.clone();
                    self.set_root_workspace_settings(&root, workspace);
                    self.apply_effective_config();
                    self.status = if enabled {
                        "Workspace AI memory enabled".to_owned()
                    } else {
                        "Workspace AI memory disabled".to_owned()
                    };
                }
                Err(error) => {
                    self.status = format!("Could not save workspace AI memory setting: {error}");
                    return;
                }
            }
        } else {
            self.base_config.ai.memory_opt_in = enabled;
            self.config.ai.memory_opt_in = enabled;
            if let Some(directory) = self.ai_workspace_root_settings()
                && let Err(error) = save_editor_config(&directory, &self.base_config)
            {
                self.status = format!("Could not save AI memory setting: {error}");
                return;
            }
        }
        self.ai_workspace.memory_opted_in = enabled;
        self.reload_ai_memory();
        let _ = log_action(
            self.ai_workspace.root.as_deref(),
            "memory-opt-in",
            "workspace",
            "allowed",
            if enabled { "enabled" } else { "disabled" },
        );
        self.refresh_ai_audit();
    }

    pub(super) fn rebuild_ai_index(&mut self) {
        let root = self.workspace.root().map(Path::to_path_buf);
        let excluded = self.config.ai.excluded_paths.clone();
        self.ai_workspace.index_excluded = excluded.clone();
        let options = IndexOptions {
            excluded_paths: excluded,
            ..IndexOptions::default()
        };
        self.ai_workspace.index.rebuild(root, options);
    }

    pub(super) fn refresh_ai_audit(&mut self) {
        self.ai_workspace.audit = self
            .workspace
            .root()
            .map(read_audit)
            .unwrap_or_default();
    }

    pub(super) fn ai_log_action(&mut self, action: &str, target: &str, outcome: &str, detail: &str) {
        let root = self.workspace.root().map(Path::to_path_buf);
        let _ = log_action(root.as_deref(), action, target, outcome, detail);
        self.refresh_ai_audit();
    }

    pub(super) fn ai_record_message(&mut self, role: AiChatRole, content: &str) {
        let Some(root) = self.ai_workspace.root.clone() else {
            return;
        };
        if self.ai_workspace.threads.active().is_none() {
            self.ai_workspace.threads.ensure_active();
        }
        self.ai_workspace.threads.append_message(AiChatMessage {
            role,
            content: content.to_owned(),
        });
        if let Err(error) = self.ai_workspace.threads.save(&root) {
            self.ai_workspace.threads_error = Some(error);
        }
        self.ai_workspace.threads_root = Some(root);
    }

    pub(super) fn ai_clear_conversation(&mut self) {
        self.sync_ai_workspace();
        self.cancel_ai_pending_work();
        self.ai_chat.messages.clear();
        if self.ai_workspace.threads.clear_active()
            && let Some(root) = self.ai_workspace.root.clone()
            && let Err(error) = self.ai_workspace.threads.save(&root)
        {
            self.ai_workspace.threads_error = Some(error.clone());
            self.status = format!("Could not save cleared AI conversation: {error}");
            return;
        }
        self.status = "Cleared AI conversation".to_owned();
    }

    pub(super) fn ai_new_thread(&mut self) {
        self.sync_ai_workspace();
        self.cancel_ai_pending_work();
        let Some(root) = self.ai_workspace.root.clone() else {
            self.ai_chat.messages.clear();
            return;
        };
        self.ai_workspace.threads.create_thread(None);
        if let Err(error) = self.ai_workspace.threads.save(&root) {
            self.ai_workspace.threads_error = Some(error);
        }
        self.ai_chat.messages.clear();
        self.ai_chat.review = None;
        self.ai_workspace.thread_rename = None;
        self.ai_ghost_cancel();
        self.status = "Started a new AI thread".to_owned();
    }

    pub(super) fn ai_select_thread(&mut self, id: u64) {
        self.sync_ai_workspace();
        if self.ai_workspace.threads.active_id == Some(id) {
            return;
        }
        if !self.ai_workspace.threads.set_active(id) {
            return;
        }
        self.cancel_ai_pending_work();
        if let Some(root) = self.ai_workspace.root.clone()
            && let Err(error) = self.ai_workspace.threads.save(&root)
        {
            self.ai_workspace.threads_error = Some(error);
        }
        self.ai_chat.messages = self
            .ai_workspace
            .threads
            .active()
            .map(|thread| thread.messages.clone())
            .unwrap_or_default();
        self.ai_chat.review = None;
        self.ai_workspace.editing_proposal = None;
        self.ai_ghost_cancel();
    }

    pub(super) fn ai_rename_thread(&mut self, id: u64, title: &str) {
        self.sync_ai_workspace();
        if self.ai_workspace.threads.rename(id, title) {
            if let Some(root) = self.ai_workspace.root.clone()
                && let Err(error) = self.ai_workspace.threads.save(&root)
            {
                self.ai_workspace.threads_error = Some(error.clone());
                self.status = format!("Could not save AI thread rename: {error}");
            } else {
                self.status = "Renamed AI thread".to_owned();
            }
        }
        self.ai_workspace.thread_rename = None;
    }

    pub(super) fn ai_delete_thread(&mut self, id: u64) {
        self.sync_ai_workspace();
        let active_deleted = self.ai_workspace.threads.active_id == Some(id);
        if self.ai_workspace.threads.delete(id) {
            if active_deleted {
                self.cancel_ai_pending_work();
            }
            if self.ai_workspace.threads.active().is_none() {
                self.ai_workspace.threads.ensure_active();
            }
            if let Some(root) = self.ai_workspace.root.clone()
                && let Err(error) = self.ai_workspace.threads.save(&root)
            {
                self.ai_workspace.threads_error = Some(error);
            }
            self.ai_chat.messages = self
                .ai_workspace
                .threads
                .active()
                .map(|thread| thread.messages.clone())
                .unwrap_or_default();
            self.ai_chat.review = None;
            self.status = "Deleted AI thread".to_owned();
        }
        self.ai_workspace.thread_delete_confirm = None;
    }

    pub(super) fn ai_export_thread(&mut self, id: u64) {
        self.sync_ai_workspace();
        let Some(markdown) = self.ai_workspace.threads.export_thread_markdown(id) else {
            self.status = "AI thread not found".to_owned();
            return;
        };
        self.ai_write_export(&format!("thread-{id}.md"), &markdown);
    }

    pub(super) fn ai_export_all_threads(&mut self) {
        self.sync_ai_workspace();
        let markdown = self.ai_workspace.threads.export_all_markdown();
        if markdown.trim().is_empty() {
            self.status = "No AI threads to export".to_owned();
            return;
        }
        self.ai_write_export("threads.md", &markdown);
    }

    fn ai_write_export(&mut self, name: &str, content: &str) {
        let Some(root) = self.ai_workspace.root.clone() else {
            self.status = "Open a workspace to export AI threads".to_owned();
            return;
        };
        let directory = root.join(".nova").join("ai").join("exports");
        if let Err(error) = fs::create_dir_all(&directory) {
            self.status = format!("Could not create AI export folder: {error}");
            return;
        }
        let path = directory.join(name);
        match fs::write(&path, content) {
            Ok(()) => {
                self.status = format!("Exported AI thread to {}", path.display());
                self.ai_log_action("thread-export", &path.display().to_string(), "allowed", name);
            }
            Err(error) => self.status = format!("Could not export AI thread: {error}"),
        }
    }

    pub(super) fn ai_context_excluded_paths(&self) -> String {
        self.config.ai.excluded_paths.clone()
    }

    fn ai_add_attachment(&mut self, attachment: ContextAttachment) {
        let id = self
            .ai_workspace
            .attachments
            .add(attachment.kind, attachment.label, attachment.content);
        self.ai_workspace.last_context = None;
        self.status = format!("Attached context #{id}");
    }

    pub(super) fn ai_attach_current_file(&mut self) {
        self.sync_ai_workspace();
        let Some(workspace) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace before attaching a file".to_owned();
            return;
        };
        let Some(path) = self.file.clone() else {
            self.status = "Open a file before attaching it".to_owned();
            return;
        };
        let content = self.lines.join("\n");
        let excluded = self.ai_context_excluded_paths();
        match attachment_for_file(&workspace, &path, Some(&content), &excluded) {
            Ok(attachment) => self.ai_add_attachment(attachment),
            Err(error) => self.status = error,
        }
    }

    pub(super) fn ai_attach_workspace_folder(&mut self) {
        self.sync_ai_workspace();
        let Some(workspace) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace before attaching a folder".to_owned();
            return;
        };
        let excluded = self.ai_context_excluded_paths();
        match attachment_for_folder(&workspace, &workspace, &excluded) {
            Ok(attachment) => self.ai_add_attachment(attachment),
            Err(error) => self.status = error,
        }
    }

    pub(super) fn ai_attach_symbol_at_cursor(&mut self) {
        self.sync_ai_workspace();
        let Some(workspace) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace before attaching a symbol".to_owned();
            return;
        };
        let Some(path) = self.file.clone() else {
            self.status = "Open a file before attaching a symbol".to_owned();
            return;
        };
        let content = self.lines.join("\n");
        let symbols = workspace::parse_symbols_in_text(&path, &content);
        let symbol = symbols
            .iter()
            .filter(|symbol| symbol.row <= self.row)
            .max_by_key(|symbol| (symbol.depth, symbol.row))
            .or_else(|| symbols.first());
        let Some(symbol) = symbol else {
            self.status = "No symbols found in the current file".to_owned();
            return;
        };
        let excluded = self.ai_context_excluded_paths();
        match attachment_for_symbol_checked(
            &workspace,
            &path,
            &content,
            &symbol.name,
            Some(symbol.row),
            &excluded,
        ) {
            Ok(attachment) => self.ai_add_attachment(attachment),
            Err(error) => self.status = error,
        }
    }

    pub(super) fn ai_attach_diagnostics(&mut self) {
        self.sync_ai_workspace();
        let roots = self.workspace.roots().to_vec();
        let diagnostics = self.lsp.diagnostics_in_roots(&roots);
        if diagnostics.is_empty() {
            self.status = "No diagnostics to attach".to_owned();
            return;
        }
        let root = self.workspace.root().map(Path::to_path_buf);
        let items: Vec<DiagnosticItem> = diagnostics
            .into_iter()
            .take(100)
            .map(|(path, diagnostic)| {
                let relative = root
                    .as_deref()
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                DiagnosticItem {
                    path: relative,
                    line: diagnostic.line as usize,
                    severity: match diagnostic.severity {
                        1 => "error".into(),
                        2 => "warning".into(),
                        3 => "info".into(),
                        _ => "hint".into(),
                    },
                    message: diagnostic.message.clone(),
                }
            })
            .collect();
        match attachment_for_diagnostics(&items) {
            Some(attachment) => self.ai_add_attachment(attachment),
            None => self.status = "No diagnostics to attach".to_owned(),
        }
    }

    pub(super) fn ai_attach_terminal_selection(&mut self) {
        self.sync_ai_workspace();
        let selection = self
            .terminal
            .selected_text()
            .or_else(|| self.terminal.tail_text(4_000));
        let Some(selection) = selection else {
            self.status = "No terminal selection or output to attach".to_owned();
            return;
        };
        match attachment_for_terminal_selection("Terminal", &selection) {
            Some(attachment) => self.ai_add_attachment(attachment),
            None => self.status = "Terminal selection is empty".to_owned(),
        }
    }

    pub(super) fn ai_attach_git_diff(&mut self, staged: bool, path: Option<&str>) {
        self.sync_ai_workspace();
        let Some(workspace) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace before attaching a Git diff".to_owned();
            return;
        };
        let excluded = self.ai_context_excluded_paths();
        match attachment_for_git_diff_filtered(&workspace, staged, path, &excluded) {
            Ok(attachment) => self.ai_add_attachment(attachment),
            Err(error) => self.status = error,
        }
    }

    pub(super) fn ai_attach_test_failures(&mut self) {
        self.sync_ai_workspace();
        let failures = self.test_manager.failed_results();
        match attachment_for_test_failures(&failures) {
            Some(attachment) => self.ai_add_attachment(attachment),
            None => self.status = "No failed test results to attach".to_owned(),
        }
    }

    pub(super) fn ai_clear_attachments(&mut self) {
        self.ai_workspace.attachments.clear();
        self.ai_workspace.last_context = None;
        self.status = "Cleared AI context attachments".to_owned();
    }

    pub(super) fn ai_context_bundle(&self, budget: usize) -> ContextBundle {
        self.ai_workspace
            .attachments
            .build(budget, self.config.ai.redact_secrets)
    }

    pub(super) fn ai_start_commit_message(&mut self) {
        if self.ai_chat.pending || self.ai_workspace.commit.loading {
            return;
        }
        self.sync_ai_workspace();
        if !self.ensure_workspace_trusted("AI commands") {
            return;
        }
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace before generating a commit message".to_owned();
            return;
        };
        let config = self.config.ai.clone();
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.ai_workspace.commit.cancel = Some(cancel.clone());
        self.ai_workspace.commit.receiver = Some(receiver);
        self.ai_workspace.commit.loading = true;
        self.ai_workspace.commit.error = None;
        self.ai_workspace.commit.preview = None;
        thread::spawn(move || {
            let result = (|| -> Result<(ProviderResponse, String), String> {
                let diff = crate::ai::assist::staged_diff(&root)?;
                let (system, prompt) = crate::ai::assist::commit_message_prompt(&diff);
                let request = ProviderRequest::from_config(&config, prompt, system);
                let response = complete(&request, Some(cancel), &mut |_| {})
                    .map_err(|error| error.message)?;
                Ok((response, diff))
            })();
            let _ = sender.send(result);
        });
    }

    pub(super) fn ai_cancel_commit_message(&mut self) {
        if let Some(cancel) = self.ai_workspace.commit.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.ai_workspace.commit.loading = false;
        self.ai_workspace.commit.receiver = None;
        self.status = "Cancelled commit message generation".to_owned();
    }

    fn poll_ai_commit_message(&mut self) {
        let received = self
            .ai_workspace
            .commit
            .receiver
            .as_ref()
            .and_then(|receiver| match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Commit message worker stopped unexpectedly".into()))
                }
            });
        let Some(result) = received else {
            return;
        };
        self.ai_workspace.commit.receiver = None;
        self.ai_workspace.commit.cancel = None;
        self.ai_workspace.commit.loading = false;
        match result {
            Ok((response, diff)) => {
                let message = crate::ai::assist::parse_commit_message(&response.text);
                if message.trim().is_empty() {
                    self.ai_workspace.commit.error =
                        Some("AI returned an empty commit message".into());
                    return;
                }
                let usage = response
                    .usage
                    .as_ref()
                    .map(|usage| usage.summary())
                    .unwrap_or_default();
                self.ai_workspace.commit.preview = Some(CommitMessagePreview::new(&message));
                self.status = "Generated a commit message preview".to_owned();
                let detail = if usage.is_empty() {
                    format!("{} bytes staged diff", diff.len())
                } else {
                    format!("{} bytes staged diff; usage {usage}", diff.len())
                };
                self.ai_log_action("commit-message", "staged diff", "allowed", &detail);
            }
            Err(error) => {
                self.ai_workspace.commit.error = Some(error.clone());
                self.status = error;
            }
        }
    }

    pub(super) fn ai_apply_commit_message(&mut self) {
        let Some(preview) = self.ai_workspace.commit.preview.as_ref() else {
            return;
        };
        if !preview.is_ready() {
            self.status = "Commit message is empty".to_owned();
            return;
        }
        let message = preview.final_message();
        self.git_panel.set_commit_message(message);
        self.status = "Inserted AI commit message into Git commit box".to_owned();
        self.ai_log_action("commit-message", "git commit box", "allowed", "applied preview");
    }

    pub(super) fn ai_preview_search_replace(&mut self) {
        if self.ai_chat.review.is_some() {
            self.status =
                "Apply or discard the current AI changes before creating a new preview".to_owned();
            return;
        }
        self.sync_ai_workspace();
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            self.ai_workspace.replace.error =
                Some("Open a workspace before running search and replace".into());
            return;
        };
        if !self.ensure_workspace_trusted("AI commands") {
            return;
        }
        let find = self.ai_workspace.replace.find.clone();
        if find.is_empty() {
            self.ai_workspace.replace.error = Some("Search text must not be empty".into());
            return;
        }
        let options = SearchReplaceOptions {
            regex: self.ai_workspace.replace.regex,
            case_sensitive: self.ai_workspace.replace.case_sensitive,
            whole_word: self.ai_workspace.replace.whole_word,
        };
        let excluded = self.ai_context_excluded_paths();
        let files = self.workspace.files_cancellable(None).unwrap_or_default();
        let mut relatives: Vec<String> = files
            .iter()
            .filter_map(|path| path.strip_prefix(&root).ok())
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect();
        relatives.sort();
        if let Some(current) = self.file.as_ref() {
            if let Ok(relative) = current.strip_prefix(&root) {
                let relative = relative.to_string_lossy().replace('\\', "/");
                if relatives.iter().any(|candidate| candidate == &relative) {
                    relatives.retain(|candidate| candidate != &relative);
                    relatives.insert(0, relative);
                }
            }
        }
        match crate::ai::assist::search_replace_proposals(
            &root,
            &relatives,
            &find,
            &self.ai_workspace.replace.replacement,
            &options,
            &excluded,
        ) {
            Ok(proposals) => {
                let count = proposals.len();
                self.ai_workspace.replace.error = None;
                self.open_ai_proposal_review(
                    proposals,
                    &format!("Search/replace preview: {count} file(s) matched"),
                );
                self.ai_log_action(
                    "search-replace-preview",
                    &find,
                    "allowed",
                    &format!("{count} file(s)"),
                );
            }
            Err(error) => {
                self.ai_workspace.replace.error = Some(error.clone());
                self.status = error;
            }
        }
    }

    pub(super) fn ai_start_terminal_suggestion(&mut self) {
        if self.ai_chat.pending || self.ai_workspace.terminal_suggest.loading {
            return;
        }
        self.sync_ai_workspace();
        if !self.ensure_workspace_trusted("AI commands") {
            return;
        }
        let goal = self.ai_workspace.terminal_suggest.goal.trim().to_owned();
        if goal.is_empty() {
            self.ai_workspace.terminal_suggest.error =
                Some("Describe the terminal command you need".into());
            return;
        }
        let context = if self.ai_workspace.terminal_suggest.include_terminal {
            self.terminal
                .selected_text()
                .or_else(|| self.terminal.tail_text(3_000))
        } else {
            None
        };
        let cwd = self
            .workspace
            .root()
            .map(|root| root.display().to_string())
            .unwrap_or_else(|| ".".to_owned());
        let shell = self.config.terminal.shell.label();
        let (system, prompt) =
            command_suggestion_prompt(&goal, context.as_deref(), shell, &cwd);
        let config = self.config.ai.clone();
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.ai_workspace.terminal_suggest.cancel = Some(cancel.clone());
        self.ai_workspace.terminal_suggest.receiver = Some(receiver);
        self.ai_workspace.terminal_suggest.loading = true;
        self.ai_workspace.terminal_suggest.error = None;
        self.ai_workspace.terminal_suggest.suggestion = None;
        thread::spawn(move || {
            let request = ProviderRequest::from_config(&config, prompt, system);
            let result = complete(&request, Some(cancel), &mut |_| {})
                .map_err(|error| error.message)
                .and_then(|response| {
                    let suggestion = parse_command_suggestion(&response.text)?;
                    Ok((suggestion, response))
                });
            let _ = sender.send(result);
        });
    }

    pub(super) fn ai_cancel_terminal_suggestion(&mut self) {
        if let Some(cancel) = self.ai_workspace.terminal_suggest.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.ai_workspace.terminal_suggest.loading = false;
        self.ai_workspace.terminal_suggest.receiver = None;
        self.status = "Cancelled terminal command suggestion".to_owned();
    }

    fn poll_ai_terminal_suggestion(&mut self) {
        let received = self
            .ai_workspace
            .terminal_suggest
            .receiver
            .as_ref()
            .and_then(|receiver| match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Terminal suggestion worker stopped unexpectedly".into()))
                }
            });
        let Some(result) = received else {
            return;
        };
        self.ai_workspace.terminal_suggest.receiver = None;
        self.ai_workspace.terminal_suggest.cancel = None;
        self.ai_workspace.terminal_suggest.loading = false;
        match result {
            Ok((suggestion, response)) => {
                let risk = suggestion.risk.label().to_owned();
                let command = suggestion.command.clone();
                self.ai_workspace.terminal_suggest.suggestion = Some(suggestion);
                self.ai_workspace.terminal_suggest.error = None;
                self.status = format!("Suggested command ({risk}) - review and confirm");
                let usage = response
                    .usage
                    .as_ref()
                    .map(|usage| usage.summary())
                    .unwrap_or_default();
                self.ai_log_action(
                    "terminal-suggestion",
                    &command,
                    "proposed",
                    &format!("{risk}; {usage}"),
                );
            }
            Err(error) => {
                self.ai_workspace.terminal_suggest.error = Some(error.clone());
                self.status = error;
            }
        }
    }

    pub(super) fn ai_execute_terminal_suggestion(&mut self) {
        let Some(suggestion) = self.ai_workspace.terminal_suggest.suggestion.clone() else {
            return;
        };
        if !suggestion.requires_confirmation {
            return;
        }
        if matches!(suggestion.risk, CommandRisk::Blocked) {
            self.status = "Blocked commands cannot be executed from AI suggestions".to_owned();
            self.ai_log_action(
                "terminal-execute",
                &suggestion.command,
                "blocked",
                &suggestion.reasons.join("; "),
            );
            return;
        }
        if !self.ensure_workspace_trusted("AI terminal commands") {
            return;
        }
        if !self.config.tasks.allows_command(&suggestion.command) {
            self.status =
                "Command is not allowed by tasks.allowed_commands".to_owned();
            self.ai_log_action(
                "terminal-execute",
                &suggestion.command,
                "blocked",
                "not allowed by tasks.allowed_commands",
            );
            return;
        }
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace before running terminal commands".to_owned();
            return;
        };
        match self
            .terminal
            .run_in_new_session(&root, &suggestion.command)
        {
            Ok(()) => {
                self.terminal.open = true;
                self.status = format!(
                    "Running approved AI command in terminal: {}",
                    suggestion.command
                );
                self.ai_log_action(
                    "terminal-execute",
                    &suggestion.command,
                    "approved",
                    &suggestion.risk.label(),
                );
                self.ai_workspace.terminal_suggest.suggestion = None;
                self.ai_workspace.terminal_suggest.goal.clear();
            }
            Err(error) => {
                self.ai_log_action(
                    "terminal-execute",
                    &suggestion.command,
                    "failed",
                    &error,
                );
                self.status = format!("Could not run suggested command: {error}");
            }
        }
    }

    pub(super) fn ai_reject_terminal_suggestion(&mut self) {
        if let Some(suggestion) = self.ai_workspace.terminal_suggest.suggestion.take() {
            self.ai_log_action(
                "terminal-execute",
                &suggestion.command,
                "rejected",
                "user rejected suggestion",
            );
        }
        self.status = "Rejected AI terminal suggestion".to_owned();
    }

    pub(super) fn ai_undo_last_apply(&mut self) {
        let files = self
            .ai_workspace
            .apply_history
            .latest_undoable()
            .map(|transaction| transaction.files.clone())
            .unwrap_or_default();
        match self.ai_workspace.apply_history.undo_last() {
            Ok(id) => {
                let original_active = self.tabs.active_index();
                let mut reloaded = false;
                for entry in &files {
                    let open_index = self
                        .tabs
                        .iter()
                        .find(|(_, document)| document.file.as_deref() == Some(entry.path.as_path()))
                        .map(|(index, _)| index);
                    if let Some(index) = open_index {
                        self.switch_active_tab(index);
                        if entry.existed {
                            self.reload_active_from_disk();
                        } else {
                            let document = self.tabs.active_mut();
                            document.lines = vec![String::new()];
                            document.disk_content = None;
                            document.modified = false;
                            document.externally_deleted = false;
                            document.selection_anchor = None;
                            document.undo.clear();
                            document.redo.clear();
                            document.history_bytes = 0;
                            document.undo_group_active = false;
                        }
                        reloaded = true;
                    }
                }
                if reloaded {
                    self.switch_active_tab(original_active);
                    self.reset_search_for_active_document();
                    self.focus_initialized = false;
                }
                self.syntax_dirty = true;
                self.syntax_spans.clear();
                self.function_folds.clear();
                self.invalidate_wrapped_lines_cache();
                self.refresh_explorer();
                self.git_overview.refresh_requested = true;
                self.status = format!("Reverted AI edit transaction #{id}");
                self.ai_log_action(
                    "apply-undo",
                    "workspace",
                    "allowed",
                    &format!("transaction {id}"),
                );
            }
            Err(error) => self.status = error,
        }
    }

    pub(super) fn ai_inline_action(&mut self, kind: InlineActionKind) {
        self.sync_ai_workspace();
        if self.ai_chat.pending || self.ai_chat.review.is_some() {
            self.status = "Finish the current AI request or review first".to_owned();
            return;
        }
        let selection = self
            .selected_text()
            .or_else(|| {
                let symbols = self.file.as_deref().map(|path| {
                    workspace::parse_symbols_in_text(path, &self.lines.join("\n"))
                });
                symbols.and_then(|symbols| {
                    symbols
                        .iter()
                        .filter(|symbol| symbol.row <= self.row)
                        .max_by_key(|symbol| symbol.row)
                        .map(|symbol| {
                            self.lines[symbol.row..(symbol.row + 40).min(self.lines.len())]
                                .join("\n")
                        })
                })
            })
            .unwrap_or_default();
        let file_name = self
            .file
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "Untitled".to_owned());
        let diagnostic = self
            .file
            .as_deref()
            .map(|path| {
                self.lsp
                    .diagnostics_for_path(path)
                    .into_iter()
                    .filter(|diagnostic| diagnostic.line as usize == self.row)
                    .map(|diagnostic| {
                        format!("line {}: {}", diagnostic.line + 1, diagnostic.message)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let prompt = inline_action_prompt(
            kind,
            &file_name,
            self.row,
            self.col,
            &selection,
            (!diagnostic.is_empty()).then_some(diagnostic.as_str()),
        );
        let display = kind.label().to_owned();
        if self.submit_ai_request(&prompt, &display, false) {
            self.ai_log_action("inline-action", kind.id(), "allowed", &display);
        }
    }

    pub(super) fn ai_submit_workflow(&mut self) {
        let input = self.ai_workspace.workflow_input.trim().to_owned();
        let mut values = Vec::new();
        if let Some(selection) = self.selected_text() {
            values.push(selection);
        }
        let template_input = if input.is_empty() {
            values.join("\n")
        } else if values.is_empty() {
            input.clone()
        } else {
            format!("{input}\n\n{}", values.join("\n"))
        };
        let expanded = self.config.ai.expand_template(self.ai_workspace.workflow_kind, &template_input);
        let title = self.ai_workspace.workflow_kind.label().to_owned();
        if self.submit_ai_request(&expanded, &title, false) {
            self.ai_workspace.workflow_input.clear();
        }
    }

    pub(super) fn poll_ai_workspace(&mut self, ctx: &egui::Context) {
        self.sync_ai_workspace();
        self.ai_workspace.index.poll();
        if (self.ai_workspace.index.dirty
            || self.ai_workspace.index_excluded != self.config.ai.excluded_paths)
            && !self.ai_workspace.index.is_indexing()
        {
            self.rebuild_ai_index();
        }
        self.poll_ai_commit_message();
        self.poll_ai_terminal_suggestion();
        self.poll_ai_ghost_completion();
        self.tick_ai_ghost_completion(ctx);
    }

    pub(super) fn ai_index_status_label(&self) -> String {
        match &self.ai_workspace.index.status {
            IndexStatus::Idle => "Index idle".into(),
            IndexStatus::Indexing => "Indexing workspace…".into(),
            IndexStatus::Ready(stats) => format!(
                "Indexed {} file(s), {} skipped{}",
                stats.files_indexed,
                stats.files_skipped,
                if stats.truncated { " (truncated)" } else { "" }
            ),
            IndexStatus::Error(error) => format!("Index error: {error}"),
        }
    }

    pub(super) fn ai_retrieval_snippets(
        &self,
        query: &str,
        budget: usize,
    ) -> (String, Vec<String>) {
        let Some(index) = self.ai_workspace.index.index.as_ref() else {
            return (String::new(), Vec::new());
        };
        if query.trim().is_empty() || budget < 128 {
            return (String::new(), Vec::new());
        }
        let (context, hits) = index.context_for_query(query, budget);
        if hits.is_empty() {
            return (String::new(), Vec::new());
        }
        let mut warnings = Vec::new();
        for hit in &hits {
            let Some(document) = index
                .documents()
                .iter()
                .find(|document| document.path == hit.path)
            else {
                continue;
            };
            for warning in crate::ai::safety::injection_warnings(&document.content) {
                let entry = format!("{}: {warning}", hit.relative);
                if !warnings.contains(&entry) {
                    warnings.push(entry);
                }
            }
        }
        (context, warnings)
    }

    pub(super) fn ai_record_injected_context(&mut self, bundle: ContextBundle) {
        self.ai_workspace.last_context = Some(bundle);
    }

    fn ai_ghost_active_key(&self) -> Option<String> {
        if !self.config.ai.inline_completion
            || self.ai_chat.pending
            || self.ai_chat.review.is_some()
            || self.mode != Mode::Insert
            || self.selection_range().is_some()
            || !self.extra_cursors.is_empty()
            || self.search.open
            || self.search.input_focused
            || self.commands.open
            || !self.focus_initialized
        {
            return None;
        }
        let file = self.file.as_ref()?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.recovery_name.hash(&mut hasher);
        self.row.hash(&mut hasher);
        self.col.hash(&mut hasher);
        self.lines.iter().for_each(|line| line.hash(&mut hasher));
        self.lines.len().hash(&mut hasher);
        Some(format!(
            "{}:{}:{}:{:x}",
            file.display(),
            self.row,
            self.col,
            hasher.finish()
        ))
    }

    fn tick_ai_ghost_completion(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let key = self.ai_ghost_active_key();
        if self.ai_workspace.ghost.current_key == key && key.is_some() {
            if self.ai_workspace.ghost.debounce.is_pending() {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
            if !self.ai_workspace.ghost.debounce.take_due(now) {
                return;
            }
            let Some(key) = key else { return };
            if self.ai_workspace.ghost.requested_key.as_deref() == Some(key.as_str())
                || self.ai_workspace.ghost.rejected_key.as_deref() == Some(key.as_str())
                || self.ai_workspace.ghost.receiver.is_some()
            {
                return;
            }
            self.spawn_ai_ghost_completion(key);
            return;
        }
        if self.ai_workspace.ghost.current_key != key {
            self.ai_ghost_cancel();
            self.ai_workspace.ghost.current_key = key.clone();
            self.ai_workspace.ghost.last_key = key.clone();
            self.ai_workspace.ghost.rejected_key = None;
            if let Some(cancel) = self.ai_workspace.ghost.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.ai_workspace.ghost.receiver = None;
            self.ai_workspace.ghost.pending_key = None;
            if key.is_some() {
                self.ai_workspace.ghost.debounce.delay =
                    Duration::from_millis(self.config.ai.inline_completion_debounce_ms.max(50));
                self.ai_workspace.ghost.debounce.schedule(now);
                ctx.request_repaint_after(Duration::from_millis(40));
            } else {
                self.ai_workspace.ghost.debounce.cancel();
            }
        }
    }

    fn spawn_ai_ghost_completion(&mut self, key: String) {
        let Some(path) = self.file.as_deref() else {
            return;
        };
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_owned())
            .unwrap_or_else(|| "Untitled".into());
        let language = language::profile_for_path(Some(path)).label.to_owned();
        let prefix = self.lines[..self.row].join("\n");
        let current_line = &self.lines[self.row];
        let split = self.byte_index(self.row, self.col);
        let before = &current_line[..split];
        let after = &current_line[split..];
        let prefix = if prefix.is_empty() {
            before.to_owned()
        } else {
            format!("{prefix}\n{before}")
        };
        let suffix = if self.row + 1 < self.lines.len() {
            format!("{after}\n{}", self.lines[self.row + 1..].join("\n"))
        } else {
            after.to_owned()
        };
        let (system, prompt) = crate::ai::assist::inline_completion_prompt(
            &file_name,
            &language,
            &prefix,
            &suffix,
            4,
        );
        let request = ProviderRequest::from_config(&self.config.ai, prompt, system);
        let prefix_for_sanitize = before.to_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        self.ai_workspace.ghost.cancel = Some(cancel.clone());
        let (sender, receiver) = mpsc::channel();
        self.ai_workspace.ghost.receiver = Some(receiver);
        self.ai_workspace.ghost.pending_key = Some(key.clone());
        self.ai_workspace.ghost.requested_key = Some(key);
        thread::spawn(move || {
            let result = complete(&request, Some(cancel), &mut |_| {})
                .map_err(|error| error.message)
                .map(|response| {
                    let text = sanitize_completion(&response.text, &prefix_for_sanitize, 4000);
                    match text {
                        Some(text) => ProviderResponse {
                            text,
                            ..response
                        },
                        None => ProviderResponse {
                            text: String::new(),
                            ..response
                        },
                    }
                });
            let _ = sender.send(result);
        });
    }

    fn poll_ai_ghost_completion(&mut self) {
        let received = self
            .ai_workspace
            .ghost
            .receiver
            .as_ref()
            .and_then(|receiver| match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(String::new())),
            });
        let Some(result) = received else {
            return;
        };
        self.ai_workspace.ghost.receiver = None;
        self.ai_workspace.ghost.cancel = None;
        let pending_key = self.ai_workspace.ghost.pending_key.take();
        let current = self.ai_workspace.ghost.current_key.clone();
        if pending_key.is_none() || pending_key != current {
            return;
        }
        match result {
            Ok(response) => {
                let text = response.text;
                if text.is_empty() {
                    return;
                }
                self.ai_workspace.ghost.generation = self.ai_workspace.ghost.generation.wrapping_add(1);
                self.ai_workspace.ghost.ghost = Some(AiGhostCompletion {
                    key: pending_key.unwrap_or_default(),
                    text,
                    document_id: self.recovery_name.clone(),
                    row: self.row,
                    col: self.col,
                });
            }
            Err(_) => {}
        }
    }


    pub(super) fn ai_ghost_cancel(&mut self) {
        if let Some(cancel) = self.ai_workspace.ghost.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.ai_workspace.ghost.receiver = None;
        self.ai_workspace.ghost.ghost = None;
        self.ai_workspace.ghost.pending_key = None;
        self.ai_workspace.ghost.requested_key = None;
        self.ai_workspace.ghost.current_key = None;
        self.ai_workspace.ghost.last_key = None;
        self.ai_workspace.ghost.debounce.cancel();
    }

    pub(super) fn ai_ghost_can_handle_key(&self) -> bool {
        self.ai_workspace.ghost.ghost.as_ref().is_some_and(|ghost| {
            ghost.document_id == self.recovery_name
                && ghost.row == self.row
                && ghost.col == self.col
        })
    }

    pub(super) fn ai_ghost_accept(&mut self) -> bool {
        if !self.ai_ghost_can_handle_key() {
            return false;
        }
        let Some(ghost) = self.ai_workspace.ghost.ghost.take() else {
            return false;
        };
        self.undo_group_active = false;
        self.insert_text(&ghost.text);
        self.undo_group_active = false;
        self.ai_workspace.ghost.rejected_key = Some(ghost.key);
        self.status = "Accepted AI completion".to_owned();
        true
    }

    pub(super) fn ai_ghost_reject(&mut self) -> bool {
        let Some(ghost) = self.ai_workspace.ghost.ghost.take() else {
            return false;
        };
        if let Some(cancel) = self.ai_workspace.ghost.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.ai_workspace.ghost.receiver = None;
        self.ai_workspace.ghost.pending_key = None;
        self.ai_workspace.ghost.rejected_key = Some(ghost.key);
        self.status = "Rejected AI completion".to_owned();
        true
    }

    pub(super) fn paint_ai_ghost_completion(&self, ui: &egui::Ui, rect: Rect) {
        if !self.ai_ghost_can_handle_key() {
            return;
        }
        let Some(ghost) = self.ai_workspace.ghost.ghost.as_ref() else {
            return;
        };
        let Some(cursor) = self.cursor_render_pos else {
            return;
        };
        if !self.split_render_inactive && self.split_render_side.is_some() {
            return;
        }
        let font = egui::FontId::monospace(self.editor_font_size());
        let line_height = self.editor_line_height();
        let painter = ui.painter().with_clip_rect(rect);
        let color = topbar_alpha(self.palette.muted, 170);
        let lines: Vec<&str> = ghost.text.split('\n').collect();
        for (index, line) in lines.iter().enumerate() {
            if line.is_empty() && lines.len() > 1 {
                continue;
            }
            let galley = painter.layout_no_wrap((*line).to_owned(), font.clone(), color);
            let position = if index == 0 {
                cursor
            } else {
                Pos2::new(
                    cursor.x,
                    cursor.y + index as f32 * line_height,
                )
            };
            if position.y > rect.bottom() || position.y + line_height < rect.top() {
                break;
            }
            painter.galley(position, galley, color);
        }
    }
}

impl EditorApp {
    pub(super) fn show_ai_workspace_controls(&mut self, ui: &mut egui::Ui, palette: &Palette) {
        self.sync_ai_workspace();
        let index_label = self.ai_index_status_label();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(index_label).size(10.5).color(palette.muted));
            if dialog_small_button(ui, "Reindex", DialogButtonKind::Ghost, true, palette).clicked()
            {
                self.rebuild_ai_index();
            }
            let privacy = if self.config.ai.local_only {
                "Local-only mode"
            } else if self.config.ai.redact_secrets {
                "Secrets redacted"
            } else {
                "Redaction off"
            };
            ui.label(
                RichText::new(format!("{privacy} · no telemetry"))
                    .size(10.5)
                    .color(palette.accent),
            );
        });
        egui::CollapsingHeader::new(RichText::new("Conversation threads").size(11.5).color(palette.text))
            .id_salt("ai-threads-section")
            .default_open(self.ai_workspace.show_threads)
            .show(ui, |ui| {
                self.ai_workspace.show_threads = true;
                ui.horizontal(|ui| {
                    if dialog_small_button(ui, "New thread", DialogButtonKind::Secondary, true, palette)
                        .clicked()
                    {
                        self.ai_new_thread();
                    }
                    if dialog_small_button(ui, "Export all", DialogButtonKind::Ghost, true, palette)
                        .clicked()
                    {
                        self.ai_export_all_threads();
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.ai_workspace.thread_query)
                        .hint_text("Search threads")
                        .desired_width(f32::INFINITY),
                );
                let summaries = if self.ai_workspace.thread_query.trim().is_empty() {
                    self.ai_workspace.threads.summaries()
                } else {
                    self.ai_workspace.threads.search(&self.ai_workspace.thread_query)
                };
                let active_id = self.ai_workspace.threads.active_id;
                let mut select = None;
                let mut rename_start = None;
                let mut delete_id = None;
                let mut export_id = None;
                for summary in summaries.iter().take(30) {
                    let active = Some(summary.id) == active_id;
                    ui.horizontal_wrapped(|ui| {
                        let label = if summary.title.trim().is_empty() {
                            format!("Thread {} · {} msg", summary.id, summary.message_count)
                        } else {
                            format!("{} · {} msg", summary.title, summary.message_count)
                        };
                        if ui.selectable_label(active, label).clicked() {
                            select = Some(summary.id);
                        }
                        if dialog_small_button(ui, "Rename", DialogButtonKind::Ghost, true, palette)
                            .clicked()
                        {
                            rename_start = Some((summary.id, summary.title.clone()));
                        }
                        if dialog_small_button(ui, "Export", DialogButtonKind::Ghost, true, palette)
                            .clicked()
                        {
                            export_id = Some(summary.id);
                        }
                        if dialog_small_button(ui, "Delete", DialogButtonKind::Ghost, true, palette)
                            .clicked()
                        {
                            delete_id = Some(summary.id);
                        }
                    });
                    if let Some((id, draft)) = self.ai_workspace.thread_rename.as_mut()
                        && *id == summary.id
                    {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(draft)
                                    .hint_text("Thread title")
                                    .desired_width(140.0),
                            );
                            if dialog_small_button(ui, "Save", DialogButtonKind::Primary, true, palette)
                                .clicked()
                            {
                                select = Some(u64::MAX - summary.id);
                            }
                        });
                    }
                    if self.ai_workspace.thread_delete_confirm == Some(summary.id) {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Delete this thread?")
                                    .size(10.5)
                                    .color(palette.error),
                            );
                            if dialog_small_button(ui, "Confirm", DialogButtonKind::Primary, true, palette)
                                .clicked()
                            {
                                delete_id = Some(summary.id);
                            }
                            if dialog_small_button(ui, "Cancel", DialogButtonKind::Ghost, true, palette)
                                .clicked()
                            {
                                self.ai_workspace.thread_delete_confirm = None;
                            }
                        });
                    }
                }
                if let Some(selected) = select {
                    if selected >= u64::MAX - 1_000_000 {
                        let id = u64::MAX - selected;
                        if let Some((_, title)) = self.ai_workspace.thread_rename.clone() {
                            self.ai_rename_thread(id, &title);
                        }
                    } else {
                        self.ai_select_thread(selected);
                    }
                } else {
                    if let Some(start) = rename_start {
                        self.ai_workspace.thread_rename = Some(start);
                    }
                    if let Some(id) = delete_id {
                        if self.ai_workspace.thread_delete_confirm == Some(id) {
                            self.ai_delete_thread(id);
                        } else {
                            self.ai_workspace.thread_delete_confirm = Some(id);
                        }
                    }
                    if let Some(id) = export_id {
                        self.ai_export_thread(id);
                    }
                }
            });
        let attachment_count = self.ai_workspace.attachments.attachments.len();
        egui::CollapsingHeader::new(
            RichText::new(format!("Context attachments ({attachment_count})"))
                .size(11.5)
                .color(palette.text),
        )
        .id_salt("ai-context-section")
        .default_open(self.ai_workspace.show_context)
        .show(ui, |ui| {
            self.ai_workspace.show_context = true;
            ui.horizontal_wrapped(|ui| {
                if dialog_small_button(ui, "Current file", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_current_file();
                }
                if dialog_small_button(ui, "Workspace folder", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_workspace_folder();
                }
                if dialog_small_button(ui, "Symbol at cursor", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_symbol_at_cursor();
                }
                if dialog_small_button(ui, "Diagnostics", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_diagnostics();
                }
                if dialog_small_button(ui, "Terminal output", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_terminal_selection();
                }
                if dialog_small_button(ui, "Staged diff", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_git_diff(true, None);
                }
                if dialog_small_button(ui, "Working diff", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_git_diff(false, None);
                }
                if dialog_small_button(ui, "Test failures", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_attach_test_failures();
                }
            });
            let mut remove = None;
            for attachment in &self.ai_workspace.attachments.attachments {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(attachment.display_label())
                            .size(10.5)
                            .color(palette.text),
                    );
                    if dialog_small_button(ui, "Remove", DialogButtonKind::Ghost, true, palette)
                        .clicked()
                    {
                        remove = Some(attachment.id);
                    }
                });
            }
            if let Some(id) = remove {
                self.ai_workspace.attachments.remove(id);
                self.ai_workspace.last_context = None;
            }
            if !self.ai_workspace.attachments.is_empty() {
                let preview = self
                    .ai_workspace
                    .attachments
                    .redaction_preview_for(self.config.ai.redact_secrets);
                ui.label(
                    RichText::new(if preview.has_secrets {
                        if preview.redaction_enabled {
                            format!("Secret redaction preview: {}", preview.summary)
                        } else {
                            preview.summary
                        }
                    } else {
                        "Secret scan: no secrets detected".into()
                    })
                    .size(10.5)
                    .color(if preview.has_secrets {
                        palette.error
                    } else {
                        palette.muted
                    }),
                );
                if preview.has_secrets && !preview.preview.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(preview.preview).monospace().size(10.0).color(palette.muted),
                        )
                        .wrap(),
                    );
                }
                if dialog_small_button(ui, "Clear attachments", DialogButtonKind::Ghost, true, palette)
                    .clicked()
                {
                    self.ai_clear_attachments();
                }
            }
            let included = self
                .ai_workspace
                .attachments
                .attachments
                .iter()
                .map(|attachment| attachment.display_label())
                .collect::<Vec<_>>();
            let _ = included;
            if let Some(bundle) = self.ai_workspace.last_context.as_ref() {
                ui.label(
                    RichText::new(format!(
                        "Last request context: {} byte(s) sent from {} byte(s) original",
                        bundle.sent_bytes, bundle.original_bytes
                    ))
                    .size(10.5)
                    .color(palette.muted),
                );
                if let Some(summary) = bundle.redaction_summary.as_ref() {
                    ui.label(
                        RichText::new(summary)
                            .size(10.5)
                            .color(palette.error),
                    );
                }
                if !bundle.omitted.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Omitted for budget: {}",
                            bundle.omitted.join(", ")
                        ))
                        .size(10.5)
                        .color(palette.muted),
                    );
                }
                for warning in &bundle.injection_warnings {
                    ui.label(
                        RichText::new(format!("Prompt-injection warning: {warning}"))
                            .size(10.5)
                            .color(palette.error),
                    );
                }
            }
        });
        egui::CollapsingHeader::new(RichText::new("Workflows").size(11.5).color(palette.text))
            .id_salt("ai-workflows-section")
            .default_open(self.ai_workspace.show_workflows)
            .show(ui, |ui| {
                self.ai_workspace.show_workflows = true;
                ui.horizontal_wrapped(|ui| {
                    for kind in AiWorkflowKind::all() {
                        let active = self.ai_workspace.workflow_kind == kind;
                        if ui.selectable_label(active, kind.label()).clicked() {
                            self.ai_workspace.workflow_kind = kind;
                        }
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.ai_workspace.workflow_input)
                        .hint_text("Input or instruction (selection is included when present)")
                        .desired_width(f32::INFINITY),
                );
                if dialog_small_button(ui, "Run workflow", DialogButtonKind::Secondary, !self.ai_chat.pending, palette)
                    .clicked()
                {
                    self.ai_submit_workflow();
                }
            });
        egui::CollapsingHeader::new(RichText::new("Memory").size(11.5).color(palette.text))
            .id_salt("ai-memory-section")
            .default_open(self.ai_workspace.show_memory)
            .show(ui, |ui| {
                self.ai_workspace.show_memory = true;
                let mut opted_in = self.config.ai.memory_opt_in;
                if modern_toggle(ui, &mut opted_in, "Enable per-workspace AI memory", palette).changed()
                    || opted_in != self.config.ai.memory_opt_in
                {
                    self.set_ai_memory_opt_in(opted_in);
                }
                if self.config.ai.memory_opt_in {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ai_workspace.memory_input)
                                .hint_text("Remember this workspace fact")
                                .desired_width(180.0),
                        );
                        if dialog_small_button(ui, "Add", DialogButtonKind::Secondary, true, palette)
                            .clicked()
                        {
                            let entry = self.ai_workspace.memory_input.clone();
                            if self.ai_workspace.memory.add(&entry) {
                                self.ai_workspace.memory_input.clear();
                                self.save_ai_memory();
                            }
                        }
                    });
                    let mut remove = None;
                    for (index, entry) in self.ai_workspace.memory.entries.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(entry).size(10.5).color(palette.text));
                            if dialog_small_button(ui, "Remove", DialogButtonKind::Ghost, true, palette)
                                .clicked()
                            {
                                remove = Some(index);
                            }
                        });
                    }
                    if let Some(index) = remove {
                        self.ai_workspace.memory.remove(index);
                        self.save_ai_memory();
                    }
                } else {
                    ui.label(
                        RichText::new("Memory is opt-in and stored only inside this workspace.")
                            .size(10.5)
                            .color(palette.muted),
                    );
                }
            });
        egui::CollapsingHeader::new(RichText::new("AI tools").size(11.5).color(palette.text))
            .id_salt("ai-tools-section")
            .default_open(self.ai_workspace.show_tools)
            .show(ui, |ui| {
                self.ai_workspace.show_tools = true;
                dialog_caps(ui, "COMMIT MESSAGE", palette.muted);
                ui.horizontal_wrapped(|ui| {
                    let can_generate =
                        !self.ai_workspace.commit.loading && !self.ai_chat.pending;
                    if dialog_small_button(ui, "From staged diff", DialogButtonKind::Secondary, can_generate, palette)
                        .clicked()
                    {
                        self.ai_start_commit_message();
                    }
                    if self.ai_workspace.commit.loading
                        && dialog_small_button(ui, "Cancel", DialogButtonKind::Ghost, true, palette)
                            .clicked()
                    {
                        self.ai_cancel_commit_message();
                    }
                });
                if let Some(error) = self.ai_workspace.commit.error.as_ref() {
                    ui.label(RichText::new(error).size(10.5).color(palette.error));
                }
                let mut commit_apply = false;
                let mut commit_discard = false;
                if let Some(preview) = self.ai_workspace.commit.preview.as_mut() {
                    let mut edited = preview.message.clone();
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut edited)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    add_text_edit_context_menu(&response, ui.ctx(), &edited);
                    if edited != preview.message {
                        preview.edit(&edited);
                    }
                    let ready = preview.is_ready();
                    ui.horizontal(|ui| {
                        if dialog_small_button(ui, "Use commit message", DialogButtonKind::Primary, ready, palette)
                            .clicked()
                        {
                            commit_apply = true;
                        }
                        if dialog_small_button(ui, "Discard", DialogButtonKind::Ghost, true, palette)
                            .clicked()
                        {
                            commit_discard = true;
                        }
                    });
                }
                if commit_discard {
                    self.ai_workspace.commit.preview = None;
                } else if commit_apply {
                    self.ai_apply_commit_message();
                }
                ui.add_space(4.0);
                dialog_caps(ui, "SEARCH / REPLACE PREVIEW", palette.muted);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ai_workspace.replace.find)
                            .hint_text("Find")
                            .desired_width(110.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ai_workspace.replace.replacement)
                            .hint_text("Replace")
                            .desired_width(110.0),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.ai_workspace.replace.regex, "Regex");
                    ui.checkbox(&mut self.ai_workspace.replace.case_sensitive, "Case");
                    ui.checkbox(&mut self.ai_workspace.replace.whole_word, "Word");
                    if dialog_small_button(ui, "Preview", DialogButtonKind::Secondary, !self.ai_chat.pending, palette)
                        .clicked()
                    {
                        self.ai_preview_search_replace();
                    }
                });
                if let Some(error) = self.ai_workspace.replace.error.as_ref() {
                    ui.label(RichText::new(error).size(10.5).color(palette.error));
                }
                ui.add_space(4.0);
                dialog_caps(ui, "TERMINAL COMMAND SUGGESTION", palette.muted);
                ui.add(
                    egui::TextEdit::singleline(&mut self.ai_workspace.terminal_suggest.goal)
                        .hint_text("Describe a command goal")
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(
                        &mut self.ai_workspace.terminal_suggest.include_terminal,
                        "Include terminal output",
                    );
                    let can_ask = !self.ai_workspace.terminal_suggest.loading && !self.ai_chat.pending;
                    if dialog_small_button(ui, "Suggest", DialogButtonKind::Secondary, can_ask, palette)
                        .clicked()
                    {
                        self.ai_start_terminal_suggestion();
                    }
                    if self.ai_workspace.terminal_suggest.loading
                        && dialog_small_button(ui, "Cancel", DialogButtonKind::Ghost, true, palette)
                            .clicked()
                    {
                        self.ai_cancel_terminal_suggestion();
                    }
                });
                if let Some(error) = self.ai_workspace.terminal_suggest.error.as_ref() {
                    ui.label(RichText::new(error).size(10.5).color(palette.error));
                }
                if let Some(suggestion) = self.ai_workspace.terminal_suggest.suggestion.clone() {
                    ui.label(
                        RichText::new(&suggestion.command)
                            .monospace()
                            .size(11.0)
                            .color(palette.text),
                    );
                    ui.label(
                        RichText::new(format!("{} · {}", suggestion.risk.label(), suggestion.reasons.join(", ")))
                            .size(10.5)
                            .color(match suggestion.risk {
                                CommandRisk::Blocked | CommandRisk::High => palette.error,
                                CommandRisk::Medium => Color32::from_rgb(240, 185, 80),
                                CommandRisk::Low => palette.insert,
                            }),
                    );
                    ui.label(
                        RichText::new(&suggestion.explanation)
                            .size(10.5)
                            .color(palette.muted),
                    );
                    ui.horizontal_wrapped(|ui| {
                        let runnable = !matches!(suggestion.risk, CommandRisk::Blocked);
                        if dialog_small_button(
                            ui,
                            "Run in terminal…",
                            DialogButtonKind::Primary,
                            runnable,
                            palette,
                        )
                        .clicked()
                        {
                            self.ai_execute_terminal_suggestion();
                        }
                        if dialog_small_button(ui, "Reject", DialogButtonKind::Ghost, true, palette)
                            .clicked()
                        {
                            self.ai_reject_terminal_suggestion();
                        }
                    });
                }
            });
        egui::CollapsingHeader::new(
            RichText::new(format!("Audit log ({})", self.ai_workspace.audit.len()))
                .size(11.5)
                .color(palette.text),
        )
        .id_salt("ai-audit-section")
        .default_open(self.ai_workspace.show_audit)
        .show(ui, |ui| {
            self.ai_workspace.show_audit = true;
            ui.horizontal(|ui| {
                if dialog_small_button(ui, "Refresh", DialogButtonKind::Ghost, true, palette).clicked()
                {
                    self.refresh_ai_audit();
                }
                if dialog_small_button(ui, "Undo last AI apply", DialogButtonKind::Ghost, self.ai_workspace.apply_history.can_undo(), palette)
                    .clicked()
                {
                    self.ai_undo_last_apply();
                }
            });
            for entry in self.ai_workspace.audit.iter().rev().take(30) {
                ui.label(
                    RichText::new(format!(
                        "{} · {} · {} · {} · {}",
                        entry.timestamp, entry.action, entry.target, entry.outcome, entry.detail
                    ))
                    .size(10.0)
                    .color(palette.muted),
                );
            }
        });
    }

    pub(super) fn ai_provider_model_summary(&self) -> String {
        let config = &self.config.ai;
        format!(
            "{} · {} · temp {:.1} · ctx {}",
            config.provider.label(),
            config.active_model(),
            config.temperature,
            config.context_tokens
        )
    }

    pub(super) fn ai_settings_presets(&mut self, ui: &mut egui::Ui, palette: &Palette) {
        let current = self.settings_draft.ai.context_preset.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Context preset");
            for (preset, label) in [("compact", "Compact"), ("balanced", "Balanced"), ("deep", "Deep")] {
                let active = current == preset;
                if ui.selectable_label(active, label).clicked() {
                    self.settings_draft.ai.apply_preset(preset);
                }
            }
        });
        ui.label(
            RichText::new(format!(
                "{} context tokens · max {} output tokens",
                self.settings_draft.ai.context_tokens, self.settings_draft.ai.max_tokens
            ))
            .small()
            .color(palette.muted),
        );
    }

    pub(super) fn ai_prompt_templates_ui(&mut self, ui: &mut egui::Ui, palette: &Palette) {
        if self.settings_draft.ai.prompt_templates.is_empty() {
            self.settings_draft.ai.prompt_templates = settings::AiConfig::default().prompt_templates;
        }
        for template in self.settings_draft.ai.prompt_templates.iter_mut() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(template.kind.label())
                        .strong()
                        .color(palette.text),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut template.name)
                        .desired_width(120.0),
                );
            });
            ui.add(
                egui::TextEdit::multiline(&mut template.prompt)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            ui.label(
                RichText::new("Use {input} to place the workflow input.")
                    .small()
                    .color(palette.muted),
            );
        }
        if ui.button("Reset prompt templates").clicked() {
            self.settings_draft.ai.prompt_templates = settings::AiConfig::default().prompt_templates;
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

    fn temp_workspace(label: &str) -> PathBuf {
        loop {
            let directory = std::env::temp_dir().join(format!(
                "nova-ai-workspace-{label}-{}-{}",
                std::process::id(),
                NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&directory) {
                Ok(()) => return fs::canonicalize(directory).unwrap(),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn cleanup(directory: &Path) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match fs::remove_dir_all(directory) {
                Ok(()) => break,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
                Err(error) => panic!("could not remove test workspace: {error}"),
            }
        }
    }

    fn open_workspace(root: &Path) -> EditorApp {
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(root).unwrap();
        editor.sync_ai_workspace();
        editor
    }

    #[test]
    fn proposal_review_supports_partial_hunks_edits_and_workspace_undo() {
        let root = temp_workspace("proposal");
        let path = root.join("main.rs");
        let original = "line1\nline2\nline3\nline4\nline5\n";
        let proposed = "line1\nline2 changed\nline3\nline4\nline5 changed\n";
        fs::write(&path, original).unwrap();
        let mut editor = open_workspace(&root);
        let root = editor.workspace.root().unwrap().to_path_buf();
        let proposal =
            FilePatchProposal::from_workspace(&root, "main.rs", Some(original), proposed).unwrap();
        assert_eq!(proposal.hunk_count(), 2);
        editor.open_ai_proposal_review(vec![proposal], "Created preview");
        let review = editor.ai_chat.review.as_mut().unwrap();
        assert!(review.is_proposal_review());
        review.proposals_mut()[0].update_proposed(
            "line1\nline2 edited\nline3\nline4\nline5 changed\n",
        );
        assert!(review.proposals_mut()[0].set_hunk_accepted(1, false));
        editor.apply_ai_suggestion();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "line1\nline2 edited\nline3\nline4\nline5\n"
        );
        assert!(editor.ai_chat.review.is_none());
        assert_eq!(editor.ai_workspace.apply_history.len(), 1);
        assert!(
            editor
                .ai_workspace
                .audit
                .iter()
                .any(|entry| entry.action == "apply-proposals")
        );
        editor.ai_undo_last_apply();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(
            editor
                .ai_workspace
                .audit
                .iter()
                .any(|entry| entry.action == "apply-undo")
        );
        drop(editor);
        cleanup(&root);
    }

    #[test]
    fn proposal_review_rejects_conflicts_when_files_change_during_review() {
        let root = temp_workspace("conflict");
        let path = root.join("main.rs");
        fs::write(&path, "old\n").unwrap();
        let mut editor = open_workspace(&root);
        let root = editor.workspace.root().unwrap().to_path_buf();
        let proposal =
            FilePatchProposal::from_workspace(&root, "main.rs", Some("old\n"), "new\n").unwrap();
        editor.open_ai_proposal_review(vec![proposal], "Created preview");
        fs::write(&path, "external change\n").unwrap();
        editor.apply_ai_suggestion();
        assert_eq!(fs::read_to_string(&path).unwrap(), "external change\n");
        let review = editor.ai_chat.review.as_ref().unwrap();
        assert!(review.proposals()[0].is_stale());
        assert!(editor.status.contains("changed"));
        drop(editor);
        cleanup(&root);
    }

    #[test]
    fn search_replace_preview_respects_exclusions_and_requires_review() {
        let root = temp_workspace("replace");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("secrets")).unwrap();
        let main = root.join("src").join("main.rs");
        let secret = root.join("secrets").join("token.txt");
        fs::write(&main, "old value\n").unwrap();
        fs::write(&secret, "old secret\n").unwrap();
        let mut editor = open_workspace(&root);
        editor.approve_workspace_trust();
        editor.config.ai.excluded_paths = "secrets/**".into();
        editor.ai_workspace.replace.find = "old".into();
        editor.ai_workspace.replace.replacement = "new".into();
        editor.ai_preview_search_replace();
        let review = editor.ai_chat.review.as_ref().expect("preview review");
        assert_eq!(review.proposals().len(), 1);
        assert_eq!(review.proposals()[0].relative, "src/main.rs");
        assert_eq!(fs::read_to_string(&main).unwrap(), "old value\n");
        editor.apply_ai_suggestion();
        assert_eq!(fs::read_to_string(&main).unwrap(), "new value\n");
        assert_eq!(fs::read_to_string(&secret).unwrap(), "old secret\n");
        drop(editor);
        cleanup(&root);
    }

    #[test]
    fn threads_persist_search_rename_delete_export_and_memory_is_opt_in() {
        let root = temp_workspace("threads");
        let mut editor = open_workspace(&root);
        editor.ai_new_thread();
        editor.ai_rename_thread(1, "Release notes");
        editor.ai_record_message(AiChatRole::User, "deploy needle status");
        editor.ai_record_message(AiChatRole::Assistant, "all systems green");
        assert_eq!(editor.ai_workspace.threads.search("needle").len(), 1);
        let saved = AiThreadStore::load(&root).unwrap();
        assert_eq!(saved.thread(1).unwrap().title, "Release notes");
        assert_eq!(saved.thread(1).unwrap().messages.len(), 2);

        editor.ai_new_thread();
        editor.ai_select_thread(1);
        assert_eq!(editor.ai_chat.messages.len(), 2);
        editor.ai_delete_thread(2);
        assert_eq!(editor.ai_workspace.threads.summaries().len(), 1);
        editor.ai_export_thread(1);
        let export = root.join(".nova").join("ai").join("exports").join("thread-1.md");
        let markdown = fs::read_to_string(&export).unwrap();
        assert!(markdown.contains("Release notes"), "{markdown}");
        assert!(markdown.contains("deploy needle status"), "{markdown}");

        editor.ai_clear_conversation();
        assert!(editor.ai_chat.messages.is_empty());
        let cleared = AiThreadStore::load(&root).unwrap();
        assert!(cleared.thread(1).unwrap().messages.is_empty());
        assert_eq!(cleared.thread(1).unwrap().title, "New chat");

        editor.ai_chat.pending = true;
        let flag: crate::ai::provider::CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        editor.ai_chat.cancel_flag = Some(flag.clone());
        let (validation_cancel, validation_rx) = std::sync::mpsc::channel();
        editor.ai_chat.validation.cancel = Some(validation_cancel);
        let (run_cancel, run_rx) = std::sync::mpsc::channel();
        editor.ai_chat.run.cancel = Some(run_cancel);
        editor.ai_clear_conversation();
        assert!(!editor.ai_chat.pending);
        assert!(flag.load(std::sync::atomic::Ordering::Relaxed));
        assert!(editor.ai_chat.cancel_flag.is_none());
        assert!(validation_rx.try_recv().is_ok());
        assert!(run_rx.try_recv().is_ok());

        editor.set_ai_memory_opt_in(true);
        editor.ai_workspace.memory.add("Always use tabs");
        editor.save_ai_memory();
        editor.ai_workspace.memory = AiMemory::default();
        editor.reload_ai_memory();
        assert_eq!(editor.ai_workspace.memory.entries, ["Always use tabs"]);
        let settings = crate::settings::load_workspace_settings(&root)
            .unwrap()
            .unwrap();
        assert_eq!(
            settings.ai.as_ref().and_then(|ai| ai.memory_opt_in),
            Some(true)
        );
        editor.set_ai_memory_opt_in(false);
        assert!(editor.ai_workspace.memory.entries.is_empty());
        drop(editor);
        cleanup(&root);
    }

    #[test]
    fn context_attachments_preview_and_redact_secrets_before_sending() {
        let root = temp_workspace("context");
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let content = format!("fn main() {{ let token = \"{secret}\"; }}\n");
        let path = root.join("main.rs");
        fs::write(&path, &content).unwrap();
        let path = fs::canonicalize(path).unwrap();
        let mut editor = EditorApp::new(Some(path), content, String::new());
        editor.workspace.open(&root).unwrap();
        editor.sync_ai_workspace();
        editor.config.ai.redact_secrets = true;
        editor.ai_attach_current_file();
        assert_eq!(editor.ai_workspace.attachments.attachments.len(), 1);
        let preview = editor.ai_workspace.attachments.redaction_preview();
        assert!(preview.has_secrets);
        assert!(!preview.preview.contains(secret));
        let bundle = editor.ai_context_bundle(20_000);
        assert!(!bundle.text.contains(secret));
        assert!(bundle.text.contains("[REDACTED"));
        assert!(bundle.redaction_summary.is_some());
        drop(editor);
        cleanup(&root);
    }

    #[test]
    fn ghost_completion_accepts_with_tab_and_rejects_with_escape() {
        let mut editor = EditorApp::new(None, "let x = ".into(), String::new());
        editor.row = 0;
        editor.col = 8;
        editor.ai_workspace.ghost.ghost = Some(AiGhostCompletion {
            key: "ghost-1".into(),
            text: "42;".into(),
            document_id: editor.recovery_name.clone(),
            row: 0,
            col: 8,
        });
        assert!(editor.ai_ghost_can_handle_key());
        let ctx = egui::Context::default();
        editor.handle_key(Key::Tab, egui::Modifiers::NONE, &ctx);
        assert_eq!(editor.lines[0], "let x = 42;");
        assert!(editor.ai_workspace.ghost.ghost.is_none());
        assert!(editor.status.contains("Accepted"));

        let col = editor.col;
        editor.ai_workspace.ghost.ghost = Some(AiGhostCompletion {
            key: "ghost-2".into(),
            text: " // done".into(),
            document_id: editor.recovery_name.clone(),
            row: editor.row,
            col,
        });
        editor.handle_key(Key::Escape, egui::Modifiers::NONE, &ctx);
        assert!(editor.ai_workspace.ghost.ghost.is_none());
        assert_eq!(editor.lines[0], "let x = 42;");
        assert!(editor.status.contains("Rejected"));
    }

    #[test]
    fn terminal_suggestions_block_risky_commands_and_require_approval() {
        let root = temp_workspace("terminal");
        let mut editor = open_workspace(&root);
        let blocked =
            parse_command_suggestion(r#"{"command":"rm -rf /","explanation":"cleanup"}"#).unwrap();
        assert_eq!(blocked.risk, CommandRisk::Blocked);
        editor.ai_workspace.terminal_suggest.suggestion = Some(blocked);
        editor.ai_execute_terminal_suggestion();
        assert!(editor.ai_workspace.terminal_suggest.suggestion.is_some());
        assert!(editor.status.contains("Blocked"));
        assert!(editor.ai_workspace.audit.iter().any(|entry| {
            entry.action == "terminal-execute" && entry.outcome == "blocked"
        }));

        let safe =
            parse_command_suggestion(r#"{"command":"echo hello","explanation":"test"}"#).unwrap();
        assert!(safe.requires_confirmation);
        editor.ai_workspace.terminal_suggest.suggestion = Some(safe);
        editor.ai_reject_terminal_suggestion();
        assert!(editor.ai_workspace.terminal_suggest.suggestion.is_none());
        assert!(editor.ai_workspace.audit.iter().any(|entry| {
            entry.action == "terminal-execute" && entry.outcome == "rejected"
        }));
        drop(editor);
        cleanup(&root);
    }

    #[test]
    fn commit_message_preview_is_editable_before_applying() {
        let root = temp_workspace("commit");
        let mut editor = open_workspace(&root);
        let response = ProviderResponse {
            text: "feat: add parser\n\nExplain the change".into(),
            usage: Some(crate::ai::provider::TokenUsage {
                prompt_tokens: Some(12),
                completion_tokens: Some(4),
                total_tokens: Some(16),
            }),
            provider: crate::settings::AiProvider::GitHubCopilot,
            model: "fixture".into(),
            attempts: 1,
            redaction_summary: None,
        };
        let (sender, receiver) = mpsc::channel();
        sender.send(Ok((response, "+line\n".into()))).unwrap();
        editor.ai_workspace.commit.receiver = Some(receiver);
        editor.ai_workspace.commit.loading = true;
        editor.poll_ai_commit_message();
        let preview = editor
            .ai_workspace
            .commit
            .preview
            .as_mut()
            .expect("commit preview");
        assert_eq!(preview.message, "feat: add parser\n\nExplain the change");
        preview.edit("fix: user edited message");
        editor.ai_apply_commit_message();
        assert_eq!(editor.git_panel.commit_message(), "fix: user edited message");
        assert!(editor.ai_workspace.audit.iter().any(|entry| {
            entry.action == "commit-message" && entry.detail.contains("applied preview")
        }));
        drop(editor);
        cleanup(&root);
    }
}
