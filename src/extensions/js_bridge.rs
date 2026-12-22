use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::ExtensionManager;
use super::js_controllers::JsControllersState;
use super::js_support;
use super::manifest::{self, Capability};
use crate::debug::{DebugRequestKind, LaunchConfiguration};
use crate::lsp::{Diagnostic, DocumentEdit, Position, TextEditRange, path_to_uri};

const MAX_SYNCED_DOCUMENTS: usize = 128;
const MAX_EDIT_REQUESTS: usize = 32;
const MAX_PENDING_REQUESTS: usize = 32;
const MAX_EDIT_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_EDIT_OPS: usize = 4000;
const MAX_WATCHERS: usize = 128;
const MAX_WATCHER_PATTERNS: usize = 32;
const MAX_PROVIDERS: usize = 512;
const MAX_PROGRESS_ITEMS: usize = 64;
const MAX_WEBVIEWS: usize = 16;
const MAX_WEBVIEW_VIEWS: usize = 32;
const MAX_WEBVIEW_HTML_BYTES: usize = 2 * 1024 * 1024;
const MAX_OUTPUT_CHANNELS: usize = 32;
const MAX_OUTPUT_BYTES: usize = 512 * 1024;
const MAX_TREE_VIEWS: usize = 32;
const MAX_TERMINALS: usize = 32;
const MAX_TERMINAL_ACTIONS: usize = 256;
const MAX_TERMINAL_TEXT_BYTES: usize = 64 * 1024;
const MAX_JS_TASKS: usize = 200;
const MAX_JS_TASK_ACTIONS: usize = 32;
const JS_TASK_CACHE_TTL: Duration = Duration::from_secs(2);
const MAX_JS_DEBUG_PROVIDERS: usize = 32;
const MAX_JS_DEBUG_ACTIONS: usize = 32;
const WATCHER_SCAN_INTERVAL: Duration = Duration::from_millis(1200);
const MAX_WATCHER_EVENTS_PER_SCAN: usize = 200;
const CRASH_WINDOW: Duration = Duration::from_secs(60);
const MAX_CRASH_RESTARTS: usize = 3;

#[derive(Clone, Debug, Default)]
pub struct JsRange {
    pub start_line: u32,
    pub start_character: u32,
    pub end_line: u32,
    pub end_character: u32,
}

#[derive(Clone, Debug, Default)]
pub struct JsSelection {
    pub anchor_line: u32,
    pub anchor_character: u32,
    pub active_line: u32,
    pub active_character: u32,
}

impl JsSelection {
    pub fn to_value(&self) -> Value {
        json!({
            "anchor": { "line": self.anchor_line, "character": self.anchor_character },
            "active": { "line": self.active_line, "character": self.active_character },
        })
    }
}

impl JsRange {
    pub fn to_value(&self) -> Value {
        json!({
            "start": { "line": self.start_line, "character": self.start_character },
            "end": { "line": self.end_line, "character": self.end_character },
        })
    }
}

#[derive(Clone, Debug)]
pub struct JsDocumentInput {
    pub path: PathBuf,
    pub language_id: String,
    pub text: String,
    pub is_dirty: bool,
}

#[derive(Clone, Debug)]
pub struct JsEditorInput {
    pub path: PathBuf,
    pub selection: JsSelection,
    pub selections: Vec<JsSelection>,
    pub visible_ranges: Vec<JsRange>,
    pub tab_size: u32,
    pub insert_spaces: bool,
    pub view_column: u32,
}

#[derive(Clone, Debug)]
struct SyncedDocument {
    path: PathBuf,
    language_id: String,
    text: String,
    version: i64,
    dirty: bool,
}

#[derive(Clone, Debug)]
pub struct JsQuickPickItem {
    pub label: String,
    pub description: String,
    pub detail: String,
    pub kind: i64,
    pub picked: bool,
}

#[derive(Clone, Debug)]
pub struct JsDialogFilter {
    pub name: String,
    pub patterns: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct JsFileOperation {
    pub kind: String,
    pub path: PathBuf,
    pub new_path: Option<PathBuf>,
    pub overwrite: bool,
    pub recursive: bool,
    pub ignore_if_exists: bool,
    pub ignore_if_not_exists: bool,
}

#[derive(Clone, Debug)]
pub enum JsPendingKind {
    Message {
        severity: String,
        message: String,
        modal: bool,
        detail: String,
        items: Vec<String>,
    },
    QuickPick {
        title: String,
        placeholder: String,
        can_pick_many: bool,
        ignore_focus_out: bool,
        match_on_description: bool,
        match_on_detail: bool,
        items: Vec<JsQuickPickItem>,
    },
    InputBox {
        title: String,
        prompt: String,
        placeholder: String,
        password: bool,
        value: String,
        ignore_focus_out: bool,
    },
    OpenDialog {
        title: String,
        default_path: Option<PathBuf>,
        can_select_files: bool,
        can_select_folders: bool,
        can_select_many: bool,
        filters: Vec<JsDialogFilter>,
    },
    SaveDialog {
        title: String,
        default_path: Option<PathBuf>,
        filters: Vec<JsDialogFilter>,
    },
    ShowDocument {
        path: PathBuf,
        preserve_focus: bool,
        preview: bool,
        selection: Option<JsRange>,
    },
    ApplyEdit {
        edits: Vec<DocumentEdit>,
        file_operations: Vec<JsFileOperation>,
    },
    SaveDocument {
        path: PathBuf,
    },
    SaveAll,
}

#[derive(Clone, Debug)]
pub struct JsPendingRequest {
    pub id: String,
    pub extension_id: String,
    pub kind: JsPendingKind,
    pub result: Option<Value>,
    pub created_at: Instant,
}

#[derive(Clone, Debug)]
pub struct JsProgressInfo {
    pub extension_id: String,
    pub token_id: String,
    pub title: String,
    pub message: String,
    pub cancellable: bool,
}

#[derive(Clone, Debug)]
pub struct JsProviderRegistration {
    pub id: String,
    pub local_id: String,
    pub extension_id: String,
    pub kind: String,
    pub languages: Vec<String>,
    pub trigger_characters: Vec<String>,
    pub legend: Option<Value>,
}

impl JsProviderRegistration {
    pub fn matches_language(&self, language_id: &str) -> bool {
        let wanted = language_id.to_ascii_lowercase();
        self.languages
            .iter()
            .any(|language| language == "*" || language.eq_ignore_ascii_case(&wanted))
    }
}

#[derive(Clone, Debug)]
pub struct JsRevealRequest {
    pub extension_id: String,
    pub path: PathBuf,
    pub range: JsRange,
    pub reveal_type: u32,
}

#[derive(Clone, Debug)]
pub struct JsSelectionRequest {
    pub extension_id: String,
    pub path: PathBuf,
    pub selections: Vec<JsSelection>,
}

#[derive(Clone, Debug, Default)]
pub struct JsDecorationDef {
    pub background: String,
    pub border: String,
    pub border_color: String,
    pub after: String,
    pub before: String,
    pub whole_line: bool,
}

#[derive(Clone, Debug)]
pub struct JsDecorationInstance {
    pub key: String,
    pub range: JsRange,
    pub hover: String,
}

#[derive(Clone, Debug)]
pub struct JsWebviewPanel {
    pub id: String,
    pub extension_id: String,
    pub local_id: String,
    pub title: String,
    pub view_type: String,
    pub html: String,
    pub state: Value,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct JsWebviewView {
    pub id: String,
    pub extension_id: String,
    pub local_id: String,
    pub view_id: String,
    pub title: String,
    pub description: String,
    pub html: String,
    pub resolved: bool,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct JsOutputChannel {
    pub id: String,
    pub extension_id: String,
    pub local_id: String,
    pub name: String,
    pub text: String,
    pub visible: bool,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct JsTreeView {
    pub id: String,
    pub extension_id: String,
    pub local_id: String,
    pub view_id: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct JsTreeItem {
    pub key: String,
    pub label: String,
    pub description: String,
    pub tooltip: String,
    pub collapsible_state: u8,
    pub command: Option<String>,
}

#[derive(Clone, Debug)]
pub struct JsTerminalSpec {
    pub name: String,
    pub shell_path: Option<String>,
    pub shell_args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub hide_from_user: bool,
}

#[derive(Clone, Debug)]
pub enum JsTerminalActionKind {
    Create(JsTerminalSpec),
    SendText { text: String, add_new_line: bool },
    Show { preserve_focus: bool },
    Hide,
    Rename { title: String },
    Dispose,
}

#[derive(Clone, Debug)]
pub struct JsDebugProvider {
    pub extension_id: String,
    pub local_id: String,
    pub debug_type: String,
}

#[derive(Clone, Debug)]
pub enum JsDebugActionKind {
    Start(LaunchConfiguration),
    Stop,
}

#[derive(Clone, Debug)]
pub struct JsDebugAction {
    pub extension_id: String,
    pub kind: JsDebugActionKind,
}

#[derive(Clone, Debug)]
pub struct JsTaskSpec {
    pub extension_id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub group: String,
    pub problem_matcher: String,
    pub depends_on: Vec<String>,
    pub background: bool,
}

#[derive(Clone, Debug)]
pub struct JsTaskAction {
    pub extension_id: String,
    pub task: JsTaskSpec,
}

#[derive(Clone, Debug)]
pub struct JsTerminalAction {
    pub extension_id: String,
    pub local_id: String,
    pub kind: JsTerminalActionKind,
}

#[derive(Clone, Debug)]
struct JsWatcher {
    extension_id: String,
    local_id: String,
    patterns: Vec<String>,
    ignore_create: bool,
    ignore_change: bool,
    ignore_delete: bool,
}

pub struct JsBridgeState {
    pub roots: Vec<PathBuf>,
    pub trusted: bool,
    pub focused: bool,
    documents: BTreeMap<PathBuf, SyncedDocument>,
    last_editors_params: Option<Value>,
    pending: BTreeMap<String, JsPendingRequest>,
    pending_order: VecDeque<String>,
    next_pending: u64,
    providers: BTreeMap<String, JsProviderRegistration>,
    diagnostics: BTreeMap<(String, String), BTreeMap<PathBuf, Vec<Diagnostic>>>,
    pub diagnostics_revision: u64,
    watchers: BTreeMap<String, JsWatcher>,
    watcher_snapshot: BTreeMap<String, (u64, u64)>,
    watcher_initialized: bool,
    watcher_last_scan: Option<Instant>,
    progress: BTreeMap<String, JsProgressInfo>,
    webviews: BTreeMap<String, JsWebviewPanel>,
    webview_views: BTreeMap<String, JsWebviewView>,
    output_channels: BTreeMap<String, JsOutputChannel>,
    tree_views: BTreeMap<String, JsTreeView>,
    pub(crate) controllers: JsControllersState,
    terminals: BTreeSet<String>,
    terminal_actions: VecDeque<JsTerminalAction>,
    task_providers: BTreeMap<String, String>,
    task_cache: Vec<JsTaskSpec>,
    task_cache_at: Option<Instant>,
    task_dirty: bool,
    task_actions: VecDeque<JsTaskAction>,
    debug_providers: BTreeMap<String, JsDebugProvider>,
    debug_actions: VecDeque<JsDebugAction>,
    pub reveals: Vec<JsRevealRequest>,
    pub selection_requests: Vec<JsSelectionRequest>,
    decorations: BTreeMap<String, JsDecorationDef>,
    decoration_instances: BTreeMap<PathBuf, Vec<JsDecorationInstance>>,
    startup_root: Option<PathBuf>,
    startup_trusted: Option<bool>,
    startup_done: bool,
    activated_languages: BTreeSet<String>,
    attempted_events: BTreeSet<String>,
    pub crash_attempts: BTreeMap<String, VecDeque<Instant>>,
    pub restart_requests: BTreeSet<String>,
    pub(super) activating: BTreeSet<String>,
}

impl Default for JsBridgeState {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            trusted: true,
            focused: true,
            documents: BTreeMap::new(),
            last_editors_params: None,
            pending: BTreeMap::new(),
            pending_order: VecDeque::new(),
            next_pending: 0,
            providers: BTreeMap::new(),
            diagnostics: BTreeMap::new(),
            diagnostics_revision: 0,
            watchers: BTreeMap::new(),
            watcher_snapshot: BTreeMap::new(),
            watcher_initialized: false,
            watcher_last_scan: None,
            progress: BTreeMap::new(),
            webviews: BTreeMap::new(),
            webview_views: BTreeMap::new(),
            output_channels: BTreeMap::new(),
            tree_views: BTreeMap::new(),
            controllers: JsControllersState::default(),
            terminals: BTreeSet::new(),
            terminal_actions: VecDeque::new(),
            task_providers: BTreeMap::new(),
            task_cache: Vec::new(),
            task_cache_at: None,
            task_dirty: true,
            task_actions: VecDeque::new(),
            debug_providers: BTreeMap::new(),
            debug_actions: VecDeque::new(),
            reveals: Vec::new(),
            selection_requests: Vec::new(),
            decorations: BTreeMap::new(),
            decoration_instances: BTreeMap::new(),
            startup_root: None,
            startup_trusted: None,
            startup_done: false,
            activated_languages: BTreeSet::new(),
            attempted_events: BTreeSet::new(),
            crash_attempts: BTreeMap::new(),
            restart_requests: BTreeSet::new(),
            activating: BTreeSet::new(),
        }
    }
}

fn canonical(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        if let Some(text) = resolved.to_str() {
            if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = text.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    resolved
}

fn path_key(path: &Path) -> PathBuf {
    let canonical = canonical(path);
    #[cfg(windows)]
    {
        PathBuf::from(canonical.to_string_lossy().to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        canonical
    }
}

fn parse_position(value: Option<&Value>) -> Position {
    let line = value
        .and_then(|value| value.get("line"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32;
    let character = value
        .and_then(|value| value.get("character"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32;
    Position { line, character }
}

fn parse_range(value: Option<&Value>) -> JsRange {
    let start = value.and_then(|value| value.get("start"));
    let end = value.and_then(|value| value.get("end"));
    let start_pos = parse_position(start);
    let end_pos = parse_position(end.or(start));
    JsRange {
        start_line: start_pos.line,
        start_character: start_pos.character,
        end_line: end_pos.line,
        end_character: end_pos.character,
    }
}

fn parse_selection(value: Option<&Value>) -> JsSelection {
    let anchor = parse_position(value.and_then(|value| value.get("anchor")));
    let active = parse_position(value.and_then(|value| value.get("active")));
    JsSelection {
        anchor_line: anchor.line,
        anchor_character: anchor.character,
        active_line: active.line,
        active_character: active.character,
    }
}

fn workspace_folders_json(roots: &[PathBuf]) -> Vec<Value> {
    roots
        .iter()
        .map(|folder| {
            json!({
                "path": folder.display().to_string(),
                "name": folder.file_name().and_then(|name| name.to_str()).unwrap_or("workspace"),
            })
        })
        .collect()
}

fn events_json(roots: &[PathBuf]) -> Vec<String> {
    roots
        .iter()
        .map(|root| root.display().to_string())
        .collect()
}

fn truncate_text(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_string()
    } else {
        value.chars().take(max).collect::<String>()
    }
}

fn truncate_bytes(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_string();
    }
    let mut end = max;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_string()
}

fn truncate_bytes_tail(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_string();
    }
    let mut start = value.len() - max;
    while start < value.len() && !value.is_char_boundary(start) {
        start += 1;
    }
    value[start..].to_string()
}

fn append_bounded_output(buffer: &mut String, text: &str, max: usize) {
    if text.is_empty() {
        return;
    }
    if text.len() >= max {
        *buffer = truncate_bytes_tail(text, max);
        return;
    }
    buffer.push_str(text);
    if buffer.len() > max {
        let excess = buffer.len() - max;
        let mut cut = excess;
        while cut < buffer.len() && !buffer.is_char_boundary(cut) {
            cut += 1;
        }
        buffer.drain(..cut);
    }
}

impl ExtensionManager {
    pub(super) fn bridge(&self) -> &JsBridgeState {
        &self.js_bridge
    }

    pub(super) fn bridge_mut(&mut self) -> &mut JsBridgeState {
        &mut self.js_bridge
    }

    pub fn js_sync_editors(
        &mut self,
        roots: &[PathBuf],
        trusted: bool,
        focused: bool,
        active_path: Option<&Path>,
        documents: Vec<JsDocumentInput>,
        editors: Vec<JsEditorInput>,
    ) {
        let canonical_roots = roots
            .iter()
            .map(|root| canonical(root))
            .collect::<Vec<_>>();
        self.js_bridge.roots = canonical_roots.clone();
        self.js_bridge.trusted = trusted;
        self.js_bridge.focused = focused;

        let mut notifications = Vec::new();
        let mut next_documents = BTreeMap::new();
        for input in documents.into_iter().take(MAX_SYNCED_DOCUMENTS) {
            let key = path_key(&input.path);
            if next_documents.contains_key(&key) {
                continue;
            }
            let path = canonical(&input.path);
            match self.js_bridge.documents.get(&key) {
                Some(existing) => {
                    let mut version = existing.version;
                    let mut dirty = existing.dirty;
                    if input.text != existing.text {
                        version += 1;
                        dirty = input.is_dirty;
                        notifications.push(json!({
                            "method": "documents/change",
                            "params": {
                                "path": path.display().to_string(),
                                "text": input.text,
                                "version": version,
                                "isDirty": input.is_dirty,
                                "changes": [{ "text": input.text }],
                                "reason": 1,
                            }
                        }));
                    }
                    if existing.dirty && !input.is_dirty {
                        dirty = false;
                        notifications.push(json!({
                            "method": "documents/save",
                            "params": { "path": path.display().to_string(), "version": version }
                        }));
                    }
                    next_documents.insert(
                        key,
                        SyncedDocument {
                            path,
                            language_id: existing.language_id.clone(),
                            text: input.text,
                            version,
                            dirty,
                        },
                    );
                }
                None => {
                    notifications.push(json!({
                        "method": "documents/open",
                        "params": {
                            "path": path.display().to_string(),
                            "text": input.text,
                            "version": 1,
                            "languageId": input.language_id,
                            "isDirty": input.is_dirty,
                        }
                    }));
                    next_documents.insert(
                        key,
                        SyncedDocument {
                            path,
                            language_id: input.language_id,
                            text: input.text,
                            version: 1,
                            dirty: input.is_dirty,
                        },
                    );
                }
            }
        }
        let closed = self
            .js_bridge
            .documents
            .keys()
            .filter(|key| !next_documents.contains_key(*key))
            .cloned()
            .collect::<Vec<_>>();
        for key in closed {
            if let Some(previous) = self.js_bridge.documents.remove(&key) {
                notifications.push(json!({
                    "method": "documents/close",
                    "params": { "path": previous.path.display().to_string() }
                }));
            }
        }
        self.js_bridge.documents = next_documents;

        let editors_json = editors
            .iter()
            .take(32)
            .map(|editor| {
                let selections = if editor.selections.is_empty() {
                    vec![editor.selection.clone()]
                } else {
                    editor.selections.clone()
                };
                json!({
                    "path": canonical(&editor.path).display().to_string(),
                    "selection": editor.selection.to_value(),
                    "selections": selections.iter().map(JsSelection::to_value).collect::<Vec<_>>(),
                    "visibleRanges": editor.visible_ranges.iter().map(JsRange::to_value).collect::<Vec<_>>(),
                    "tabSize": editor.tab_size,
                    "insertSpaces": editor.insert_spaces,
                    "viewColumn": editor.view_column,
                })
            })
            .collect::<Vec<_>>();
        let editors_params = json!({
            "activePath": active_path.map(|path| canonical(path).display().to_string()),
            "editors": editors_json,
            "focused": focused,
            "selectionKind": 1,
        });
        let editors_changed = self
            .js_bridge
            .last_editors_params
            .as_ref()
            .is_none_or(|previous| previous != &editors_params);
        if editors_changed {
            self.js_bridge.last_editors_params = Some(editors_params.clone());
            notifications.push(json!({ "method": "editors/sync", "params": editors_params }));
        }
        for notification in notifications {
            self.broadcast_js_notification(&notification);
        }

        self.sync_workspace_notifications();
        self.poll_js_watchers();
    }

    fn sync_workspace_notifications(&mut self) {
        let folders = workspace_folders_json(&self.js_bridge.roots);
        let root_keys = events_json(&self.js_bridge.roots);
        let trusted = self.js_bridge.trusted;
        let ids = self.js_hosts.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            let configuration = self.registry.configuration_values(&id);
            let mut outgoing = None;
            if let Some(host) = self.js_hosts.get_mut(&id) {
                let roots_changed = host.synced_roots != root_keys;
                let trust_changed = host.workspace_trusted != trusted;
                let config_changed = host.synced_configuration.as_ref() != Some(&configuration);
                if roots_changed || trust_changed || config_changed {
                    host.workspace_trusted = trusted;
                    host.synced_roots = root_keys.clone();
                    host.synced_configuration = Some(configuration.clone());
                    outgoing = Some(json!({
                        "method": "workspace/sync",
                        "params": {
                            "trusted": trusted,
                            "folders": folders,
                            "configuration": configuration,
                        }
                    }));
                }
            }
            if let Some(notification) = outgoing {
                if let Some(host) = self.js_hosts.get_mut(&id) {
                    if let Err(error) = host.send_message(&notification) {
                        self.registry
                            .append_log(&id, &[format!("[js-host] ERROR sync failed: {error}")]);
                    }
                }
            }
        }
    }

    pub(crate) fn broadcast_js_notification(&mut self, notification: &Value) {
        let ids = self.js_hosts.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            let error = match self.js_hosts.get_mut(&id) {
                Some(host) => host.send_message(notification).err(),
                None => None,
            };
            if let Some(error) = error {
                self.registry.append_log(
                    &id,
                    &[format!("[js-host] ERROR notification send failed: {error}")],
                );
            }
        }
    }

    pub(crate) fn send_js_notification(&mut self, extension_id: &str, notification: &Value) {
        let error = match self.js_hosts.get_mut(extension_id) {
            Some(host) => host.send_message(notification).err(),
            None => None,
        };
        if let Some(error) = error {
            self.registry.append_log(
                extension_id,
                &[format!("[js-host] ERROR notification send failed: {error}")],
            );
        }
    }

    pub(super) fn js_documents_activation_json(&self) -> Vec<Value> {
        self.js_bridge
            .documents
            .values()
            .map(|document| {
                json!({
                    "path": document.path.display().to_string(),
                    "text": document.text,
                    "languageId": document.language_id,
                    "version": document.version,
                    "isDirty": document.dirty,
                })
            })
            .collect()
    }

    pub(super) fn js_editors_activation_json(&self) -> (Option<String>, Vec<Value>) {
        let Some(params) = &self.js_bridge.last_editors_params else {
            return (None, Vec::new());
        };
        let active = params
            .get("activePath")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let editors = params
            .get("editors")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        (active, editors)
    }

    pub(super) fn js_roots(&self) -> Vec<PathBuf> {
        self.js_bridge.roots.clone()
    }

    pub(super) fn js_workspace_state(&self, extension_id: &str, root: Option<&Path>) -> Value {
        js_support::memento_get(self.registry.root(), extension_id, "workspace", root)
    }

    pub(super) fn js_global_state(&self, extension_id: &str) -> Value {
        js_support::memento_get(self.registry.root(), extension_id, "global", None)
    }

    pub(super) fn handle_bridge_request(
        &mut self,
        extension_id: &str,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        method: &str,
        params: Value,
    ) -> Option<Result<Value, String>> {
        match method {
            "state.update" => Some(self.handle_state_update(extension_id, workspace_root, &params)),
            "secrets.get" => Some(self.handle_secrets_get(extension_id, &params)),
            "secrets.store" => Some(self.handle_secrets_store(extension_id, &params)),
            "secrets.delete" => Some(self.handle_secrets_delete(extension_id, &params)),
            "env.openExternal" => Some(self.handle_open_external(&params)),
            "env.clipboardRead" => Some(
                js_support::clipboard_read_text()
                    .map(|text| json!({ "text": text }))
                    .map_err(|error| format!("clipboard read failed: {error}")),
            ),
            "env.clipboardWrite" => Some(
                js_support::clipboard_write_text(
                    params.get("text").and_then(Value::as_str).unwrap_or(""),
                )
                .map(|_| Value::Null)
                .map_err(|error| format!("clipboard write failed: {error}")),
            ),
            "workspace.findFiles" => Some(
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceRead,
                    workspace_trusted,
                )
                .and_then(|_| self.handle_find_files(workspace_root, &params)),
            ),
            "bridge.poll" => Some(self.handle_bridge_poll(&params)),
            "window.showMessage"
            | "window.showQuickPick"
            | "window.showInputBox"
            | "window.showOpenDialog"
            | "window.showSaveDialog"
            | "window.showTextDocument"
            | "workspace.saveAll" => Some(self.queue_app_request(
                extension_id,
                workspace_trusted,
                method,
                params,
            )),
            "editor.applyEdit" | "editor.applyWorkspaceEdit" | "editor.saveDocument" => Some(
                self.queue_edit_request(extension_id, workspace_trusted, method, params),
            ),
            _ => None,
        }
    }

    fn handle_state_update(
        &mut self,
        extension_id: &str,
        workspace_root: Option<&Path>,
        params: &Value,
    ) -> Result<Value, String> {
        let scope = params.get("scope").and_then(Value::as_str).unwrap_or("global");
        let key = params
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "state.update requires a key".to_string())?;
        let delete = params.get("delete").and_then(Value::as_bool).unwrap_or(false);
        let value = if delete {
            None
        } else {
            Some(params.get("value").cloned().unwrap_or(Value::Null))
        };
        match scope {
            "global" => {
                js_support::memento_update(self.registry.root(), extension_id, "global", None, key, value)?;
            }
            "workspace" => {
                let root = workspace_root
                    .ok_or_else(|| "workspace state requires an open workspace folder".to_string())?;
                js_support::memento_update(
                    self.registry.root(),
                    extension_id,
                    "workspace",
                    Some(root),
                    key,
                    value,
                )?;
            }
            other => return Err(format!("unsupported memento scope `{other}`")),
        }
        Ok(Value::Null)
    }

    fn handle_secrets_get(&mut self, extension_id: &str, params: &Value) -> Result<Value, String> {
        let key = super::js_host::require_param_str(params, "key")?;
        let value = js_support::secret_get(extension_id, &key)?;
        Ok(json!({ "value": value }))
    }

    fn handle_secrets_store(&mut self, extension_id: &str, params: &Value) -> Result<Value, String> {
        let key = super::js_host::require_param_str(params, "key")?;
        let value = params
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| "secrets.store requires a string value".to_string())?;
        js_support::secret_store(extension_id, &key, value)?;
        Ok(Value::Null)
    }

    fn handle_secrets_delete(&mut self, extension_id: &str, params: &Value) -> Result<Value, String> {
        let key = super::js_host::require_param_str(params, "key")?;
        js_support::secret_delete(extension_id, &key)?;
        Ok(Value::Null)
    }

    fn handle_open_external(&mut self, params: &Value) -> Result<Value, String> {
        let raw = super::js_host::require_param_str(params, "uri")?;
        let lower = raw.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")) {
            return Err("env.openExternal only allows http, https, and mailto URIs".to_string());
        }
        if raw.len() > 8192 {
            return Err("env.openExternal URI is too long".to_string());
        }
        let opened = crate::terminal::open_external_url(&raw);
        Ok(json!({ "opened": opened }))
    }

    fn handle_find_files(
        &mut self,
        workspace_root: Option<&Path>,
        params: &Value,
    ) -> Result<Value, String> {
        let root = workspace_root
            .map(canonical)
            .ok_or_else(|| "workspace.findFiles requires an open workspace folder".to_string())?;
        let include = params
            .get("include")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|pattern| !pattern.is_empty())
                    .take(MAX_WATCHER_PATTERNS)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let include = if include.is_empty() {
            vec!["**/*".to_string()]
        } else {
            include
        };
        let exclude = params
            .get("exclude")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|pattern| !pattern.is_empty())
                    .take(MAX_WATCHER_PATTERNS)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let max_results = params
            .get("maxResults")
            .and_then(Value::as_u64)
            .map(|value| value.min(5_000) as usize)
            .unwrap_or(2_000)
            .max(1);
        let files = js_support::find_files_in_workspace(&root, &include, &exclude, max_results)
            .into_iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>();
        Ok(json!({ "files": files }))
    }

    fn handle_bridge_poll(&mut self, params: &Value) -> Result<Value, String> {
        let id = params.get("id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() {
            return Ok(json!({ "value": null }));
        }
        let Some(pending) = self.js_bridge.pending.get(id) else {
            return Ok(json!({ "value": null }));
        };
        if let Some(value) = pending.result.clone() {
            self.js_bridge.pending.remove(id);
            self.js_bridge.pending_order.retain(|item| item != id);
            return Ok(json!({ "value": value }));
        }
        Ok(json!({ "pending": true }))
    }

    fn queue_app_request(
        &mut self,
        extension_id: &str,
        workspace_trusted: bool,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        if method == "window.showMessage" {
            let items = params
                .get("items")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .take(20)
                        .map(|item| truncate_text(item, 256))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let modal = params
                .get("options")
                .and_then(|options| options.get("modal"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let severity = match params.get("severity").and_then(Value::as_str).unwrap_or("info") {
                "warning" => "warning",
                "error" => "error",
                _ => "info",
            };
            let message = truncate_text(
                params.get("message").and_then(Value::as_str).unwrap_or(""),
                4096,
            );
            if items.is_empty() && !modal {
                if !message.is_empty() {
                    self.js_notifications.push(super::js_host::JsNotification {
                        extension_id: extension_id.to_string(),
                        level: severity.to_string(),
                        message: message.clone(),
                    });
                    self.registry
                        .append_log(extension_id, &[format!("[{severity}] {message}")]);
                }
                return Ok(json!({ "value": null }));
            }
            let detail = truncate_text(
                params
                    .get("options")
                    .and_then(|options| options.get("detail"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                8192,
            );
            let kind = JsPendingKind::Message {
                severity: severity.to_string(),
                message: message.clone(),
                modal,
                detail,
                items,
            };
            let pending_id = self.insert_pending(extension_id, kind)?;
            if !message.is_empty() {
                self.registry
                    .append_log(extension_id, &[format!("[{severity}] {message}")]);
            }
            return Ok(json!({ "pendingId": pending_id }));
        }
        if method == "window.showQuickPick" {
            let items = params
                .get("items")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .take(500)
                        .map(|item| JsQuickPickItem {
                            label: truncate_text(
                                item.get("label").and_then(Value::as_str).unwrap_or(""),
                                512,
                            ),
                            description: truncate_text(
                                item.get("description").and_then(Value::as_str).unwrap_or(""),
                                512,
                            ),
                            detail: truncate_text(
                                item.get("detail").and_then(Value::as_str).unwrap_or(""),
                                512,
                            ),
                            kind: item.get("kind").and_then(Value::as_i64).unwrap_or(0),
                            picked: item.get("picked").and_then(Value::as_bool).unwrap_or(false),
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let kind = JsPendingKind::QuickPick {
                title: truncate_text(params.get("title").and_then(Value::as_str).unwrap_or(""), 256),
                placeholder: truncate_text(
                    params.get("placeHolder").and_then(Value::as_str).unwrap_or(""),
                    512,
                ),
                can_pick_many: params.get("canPickMany").and_then(Value::as_bool).unwrap_or(false),
                ignore_focus_out: params
                    .get("ignoreFocusOut")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                match_on_description: params
                    .get("matchOnDescription")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                match_on_detail: params
                    .get("matchOnDetail")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                items,
            };
            let pending_id = self.insert_pending(extension_id, kind)?;
            return Ok(json!({ "pendingId": pending_id }));
        }
        if method == "window.showInputBox" {
            let kind = JsPendingKind::InputBox {
                title: truncate_text(params.get("title").and_then(Value::as_str).unwrap_or(""), 256),
                prompt: truncate_text(params.get("prompt").and_then(Value::as_str).unwrap_or(""), 1024),
                placeholder: truncate_text(
                    params.get("placeHolder").and_then(Value::as_str).unwrap_or(""),
                    512,
                ),
                password: params.get("password").and_then(Value::as_bool).unwrap_or(false),
                value: truncate_text(params.get("value").and_then(Value::as_str).unwrap_or(""), 4096),
                ignore_focus_out: params
                    .get("ignoreFocusOut")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            let pending_id = self.insert_pending(extension_id, kind)?;
            return Ok(json!({ "pendingId": pending_id }));
        }
        if method == "window.showOpenDialog" {
            let can_select_files = params
                .get("canSelectFiles")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let can_select_folders = params
                .get("canSelectFolders")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !can_select_files && !can_select_folders {
                return Err("showOpenDialog requires selecting files or folders".to_string());
            }
            let default_path = params
                .get("defaultPath")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(|path| PathBuf::from(truncate_text(path, 4096)));
            let kind = JsPendingKind::OpenDialog {
                title: truncate_text(params.get("title").and_then(Value::as_str).unwrap_or(""), 256),
                default_path,
                can_select_files,
                can_select_folders,
                can_select_many: params
                    .get("canSelectMany")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                filters: parse_dialog_filters(&params),
            };
            let pending_id = self.insert_pending(extension_id, kind)?;
            return Ok(json!({ "pendingId": pending_id }));
        }
        if method == "window.showSaveDialog" {
            let default_path = params
                .get("defaultPath")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(|path| PathBuf::from(truncate_text(path, 4096)));
            let kind = JsPendingKind::SaveDialog {
                title: truncate_text(params.get("title").and_then(Value::as_str).unwrap_or(""), 256),
                default_path,
                filters: parse_dialog_filters(&params),
            };
            let pending_id = self.insert_pending(extension_id, kind)?;
            return Ok(json!({ "pendingId": pending_id }));
        }
        if method == "window.showTextDocument" {
            self.require_extension_capability(
                extension_id,
                Capability::WorkspaceRead,
                workspace_trusted,
            )?;
            let raw = super::js_host::require_param_str(&params, "path")?;
            let path = PathBuf::from(raw);
            let selection = params
                .get("selection")
                .filter(|value| !value.is_null())
                .map(|value| parse_range(Some(value)));
            let kind = JsPendingKind::ShowDocument {
                path,
                preserve_focus: params
                    .get("preserveFocus")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                preview: params.get("preview").and_then(Value::as_bool).unwrap_or(true),
                selection,
            };
            let pending_id = self.insert_pending(extension_id, kind)?;
            return Ok(json!({ "pendingId": pending_id }));
        }
        if method == "workspace.saveAll" {
            self.require_extension_capability(
                extension_id,
                Capability::WorkspaceWrite,
                workspace_trusted,
            )?;
            let pending_id = self.insert_pending(extension_id, JsPendingKind::SaveAll)?;
            return Ok(json!({ "pendingId": pending_id }));
        }
        Err(format!("unsupported extension host request `{method}`"))
    }

    fn queue_edit_request(
        &mut self,
        extension_id: &str,
        workspace_trusted: bool,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.require_extension_capability(
            extension_id,
            Capability::WorkspaceWrite,
            workspace_trusted,
        )?;
        match method {
            "editor.saveDocument" => {
                let raw = super::js_host::require_param_str(&params, "path")?;
                let pending_id = self.insert_pending(
                    extension_id,
                    JsPendingKind::SaveDocument {
                        path: PathBuf::from(raw),
                    },
                )?;
                Ok(json!({ "pendingId": pending_id }))
            }
            "editor.applyEdit" => {
                let edits = parse_edit_payload(&params)?;
                if edits.is_empty() {
                    return Ok(json!({ "value": true }));
                }
                let pending_id = self.insert_pending(
                    extension_id,
                    JsPendingKind::ApplyEdit {
                        edits,
                        file_operations: Vec::new(),
                    },
                )?;
                Ok(json!({ "pendingId": pending_id }))
            }
            "editor.applyWorkspaceEdit" => {
                let (edits, file_operations) = parse_workspace_edit_payload(&params)?;
                if edits.is_empty() && file_operations.is_empty() {
                    return Ok(json!({ "value": true }));
                }
                let pending_id = self.insert_pending(
                    extension_id,
                    JsPendingKind::ApplyEdit {
                        edits,
                        file_operations,
                    },
                )?;
                Ok(json!({ "pendingId": pending_id }))
            }
            _ => Err(format!("unsupported edit request `{method}`")),
        }
    }

    fn insert_pending(&mut self, extension_id: &str, kind: JsPendingKind) -> Result<String, String> {
        if self.js_bridge.pending.len() >= MAX_PENDING_REQUESTS {
            return Err("too many pending extension UI requests".to_string());
        }
        self.js_bridge.next_pending = self.js_bridge.next_pending.wrapping_add(1);
        let id = format!("p{}", self.js_bridge.next_pending);
        self.js_bridge.pending.insert(
            id.clone(),
            JsPendingRequest {
                id: id.clone(),
                extension_id: extension_id.to_string(),
                kind,
                result: None,
                created_at: Instant::now(),
            },
        );
        self.js_bridge.pending_order.push_back(id.clone());
        Ok(id)
    }

    pub fn js_pending_snapshot(&self) -> Vec<JsPendingRequest> {
        self.js_bridge
            .pending_order
            .iter()
            .filter_map(|id| self.js_bridge.pending.get(id))
            .filter(|pending| pending.result.is_none())
            .cloned()
            .collect()
    }

    pub fn js_pending_request(&self, id: &str) -> Option<JsPendingRequest> {
        self.js_bridge.pending.get(id).cloned()
    }

    pub(super) fn has_pending_js_requests(&self, extension_id: &str) -> bool {
        self.js_bridge.pending.values().any(|pending| {
            pending.extension_id == extension_id && pending.result.is_none()
        })
    }

    pub fn resolve_js_pending(&mut self, id: &str, value: Value) -> bool {
        if let Some(pending) = self.js_bridge.pending.get_mut(id) {
            pending.result = Some(value);
            true
        } else {
            false
        }
    }

    pub fn cancel_js_pending(&mut self, id: &str) -> bool {
        self.resolve_js_pending(id, Value::Null)
    }

    pub(super) fn cleanup_js_extension_state(&mut self, extension_id: &str) {
        let pending_ids = self
            .js_bridge
            .pending
            .iter()
            .filter(|(_, pending)| pending.extension_id == extension_id)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in pending_ids {
            self.js_bridge.pending.remove(&id);
            self.js_bridge.pending_order.retain(|item| item != &id);
        }
        self.js_bridge
            .watchers
            .retain(|_, watcher| watcher.extension_id != extension_id);
        self.js_bridge
            .providers
            .retain(|_, provider| provider.extension_id != extension_id);
        self.js_bridge
            .diagnostics
            .retain(|(ext, _), _| ext != extension_id);
        self.js_bridge.diagnostics_revision = self.js_bridge.diagnostics_revision.wrapping_add(1);
        self.js_bridge
            .progress
            .retain(|_, progress| progress.extension_id != extension_id);
        self.js_bridge
            .webviews
            .retain(|_, panel| panel.extension_id != extension_id);
        self.js_bridge
            .webview_views
            .retain(|_, view| view.extension_id != extension_id);
        self.js_bridge
            .output_channels
            .retain(|_, channel| channel.extension_id != extension_id);
        self.js_bridge
            .tree_views
            .retain(|_, view| view.extension_id != extension_id);
        let prefix = format!("{extension_id}::");
        let terminal_keys = self
            .js_bridge
            .terminals
            .iter()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect::<Vec<_>>();
        self.js_bridge.terminals.retain(|key| !key.starts_with(&prefix));
        self.js_bridge
            .terminal_actions
            .retain(|action| action.extension_id != extension_id);
        for key in terminal_keys {
            if let Some(local_id) = key.strip_prefix(&prefix) {
                self.js_bridge.terminal_actions.push_back(JsTerminalAction {
                    extension_id: extension_id.to_string(),
                    local_id: local_id.to_string(),
                    kind: JsTerminalActionKind::Dispose,
                });
            }
        }
        self.js_bridge
            .task_providers
            .retain(|_, owner| owner != extension_id);
        self.js_bridge
            .task_cache
            .retain(|task| task.extension_id != extension_id);
        self.js_bridge
            .task_actions
            .retain(|action| action.extension_id != extension_id);
        self.js_bridge
            .debug_providers
            .retain(|_, provider| provider.extension_id != extension_id);
        self.js_bridge
            .debug_actions
            .retain(|action| action.extension_id != extension_id);
        self.js_bridge.task_dirty = true;
        self.js_bridge
            .decorations
            .retain(|key, _| !key.starts_with(&format!("{extension_id}::")));
        for instances in self.js_bridge.decoration_instances.values_mut() {
            instances.retain(|item| !item.key.starts_with(&format!("{extension_id}::")));
        }
        self.js_bridge
            .reveals
            .retain(|request| request.extension_id != extension_id);
        self.js_bridge
            .selection_requests
            .retain(|request| request.extension_id != extension_id);
        self.js_bridge.restart_requests.remove(extension_id);
        self.js_bridge.controllers.cleanup(extension_id);
    }

    pub(super) fn handle_js_bridge_notification(
        &mut self,
        extension_id: &str,
        workspace_trusted: bool,
        method: &str,
        params: Value,
    ) -> bool {
        match method {
            "languages/registerProvider" => {
                self.handle_register_provider(extension_id, &params);
                true
            }
            "languages/unregisterProvider" => {
                let local = params.get("id").and_then(Value::as_str).unwrap_or("");
                self.js_bridge
                    .providers
                    .remove(&format!("{extension_id}::{local}"));
                true
            }
            "diagnostics/publish" => {
                self.handle_diagnostics_publish(extension_id, &params);
                true
            }
            "workspace/watchFiles" => {
                if self
                    .require_extension_capability(
                        extension_id,
                        Capability::WorkspaceRead,
                        workspace_trusted,
                    )
                    .is_err()
                {
                    return true;
                }
                self.handle_watch_files(extension_id, &params);
                true
            }
            "workspace/unwatchFiles" => {
                let local = params.get("id").and_then(Value::as_str).unwrap_or("");
                self.js_bridge
                    .watchers
                    .remove(&format!("{extension_id}::{local}"));
                true
            }
            "progress/start" => {
                self.handle_progress_start(extension_id, &params);
                true
            }
            "progress/report" => {
                let token = params.get("tokenId").and_then(Value::as_str).unwrap_or("");
                if let Some(progress) = self.js_bridge.progress.get_mut(token) {
                    progress.message = truncate_text(
                        params.get("message").and_then(Value::as_str).unwrap_or(""),
                        512,
                    );
                }
                true
            }
            "progress/end" => {
                let token = params.get("tokenId").and_then(Value::as_str).unwrap_or("");
                self.js_bridge.progress.remove(token);
                true
            }
            "editor/reveal" => {
                let Some(raw) = params.get("path").and_then(Value::as_str) else {
                    return true;
                };
                if raw.is_empty() {
                    return true;
                }
                self.js_bridge.reveals.push(JsRevealRequest {
                    extension_id: extension_id.to_string(),
                    path: PathBuf::from(raw),
                    range: parse_range(params.get("range")),
                    reveal_type: params.get("revealType").and_then(Value::as_u64).unwrap_or(0) as u32,
                });
                if self.js_bridge.reveals.len() > 64 {
                    self.js_bridge.reveals.remove(0);
                }
                true
            }
            "editor/setSelection" => {
                let Some(raw) = params.get("path").and_then(Value::as_str) else {
                    return true;
                };
                if raw.is_empty() {
                    return true;
                }
                let selections = params
                    .get("selections")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().take(32).map(|item| parse_selection(Some(item))).collect())
                    .unwrap_or_default();
                self.js_bridge.selection_requests.push(JsSelectionRequest {
                    extension_id: extension_id.to_string(),
                    path: PathBuf::from(raw),
                    selections,
                });
                if self.js_bridge.selection_requests.len() > 64 {
                    self.js_bridge.selection_requests.remove(0);
                }
                true
            }
            "editor/show" => {
                let Some(raw) = params.get("path").and_then(Value::as_str) else {
                    return true;
                };
                if raw.is_empty() {
                    return true;
                }
                self.js_bridge.reveals.push(JsRevealRequest {
                    extension_id: extension_id.to_string(),
                    path: PathBuf::from(raw),
                    range: JsRange::default(),
                    reveal_type: 1,
                });
                true
            }
            "editor/options" => true,
            "editor.createDecoration" => {
                let key = params.get("key").and_then(Value::as_str).unwrap_or("");
                if key.is_empty() {
                    return true;
                }
                let def = JsDecorationDef {
                    background: params
                        .get("backgroundColor")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    border: params
                        .get("border")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    border_color: params
                        .get("borderColor")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    after: truncate_text(
                        params.get("after").and_then(Value::as_str).unwrap_or(""),
                        128,
                    ),
                    before: truncate_text(
                        params.get("before").and_then(Value::as_str).unwrap_or(""),
                        128,
                    ),
                    whole_line: params
                        .get("isWholeLine")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                };
                self.js_bridge
                    .decorations
                    .insert(format!("{extension_id}::{key}"), def);
                true
            }
            "editor.disposeDecoration" => {
                let key = params.get("key").and_then(Value::as_str).unwrap_or("");
                let full = format!("{extension_id}::{key}");
                self.js_bridge.decorations.remove(&full);
                for instances in self.js_bridge.decoration_instances.values_mut() {
                    instances.retain(|item| item.key != full);
                }
                true
            }
            "editor.setDecorations" => {
                let key = params.get("key").and_then(Value::as_str).unwrap_or("");
                let Some(raw) = params.get("path").and_then(Value::as_str) else {
                    return true;
                };
                if key.is_empty() {
                    return true;
                }
                let full = format!("{extension_id}::{key}");
                let path = path_key(Path::new(raw));
                let instances = params
                    .get("ranges")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .take(2000)
                            .map(|item| JsDecorationInstance {
                                key: full.clone(),
                                range: parse_range(item.get("range")),
                                hover: truncate_text(
                                    item.get("hoverMessage").and_then(Value::as_str).unwrap_or(""),
                                    1024,
                                ),
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let entry = self
                    .js_bridge
                    .decoration_instances
                    .entry(path.clone())
                    .or_default();
                entry.retain(|item| item.key != full);
                entry.extend(instances);
                if entry.is_empty() {
                    self.js_bridge.decoration_instances.remove(&path);
                }
                true
            }
            "webview/create" | "webview/update" => {
                self.handle_webview_update(extension_id, &params);
                true
            }
            "webview/dispose" => {
                let local = params.get("id").and_then(Value::as_str).unwrap_or("");
                self.js_bridge
                    .webviews
                    .remove(&format!("{extension_id}::{local}"));
                true
            }
            "webview/message" | "webviewView/message" => true,
            "webviewView/register" | "webviewView/update" => {
                self.handle_webview_view_update(extension_id, method, &params);
                true
            }
            "webviewView/dispose" => {
                let local = params.get("id").and_then(Value::as_str).unwrap_or("");
                self.js_bridge
                    .webview_views
                    .remove(&format!("{extension_id}::{local}"));
                true
            }
            "output/create" | "output/append" | "output/replace" | "output/clear"
            | "output/show" | "output/hide" | "output/dispose" => {
                self.handle_output_notification(extension_id, method, &params);
                true
            }
            "debug/registerProvider" | "debug/unregisterProvider" => {
                let local = params.get("id").and_then(Value::as_str).unwrap_or("");
                if !local.is_empty() {
                    let key = format!("{extension_id}::{local}");
                    if method == "debug/registerProvider" {
                        let debug_type = truncate_text(
                            params
                                .get("debugType")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .trim(),
                            128,
                        );
                        if !debug_type.is_empty()
                            && (self.js_bridge.debug_providers.contains_key(&key)
                                || self.js_bridge.debug_providers.len() < MAX_JS_DEBUG_PROVIDERS)
                        {
                            self.js_bridge.debug_providers.insert(
                                key,
                                JsDebugProvider {
                                    extension_id: extension_id.to_string(),
                                    local_id: local.to_string(),
                                    debug_type,
                                },
                            );
                        }
                    } else {
                        self.js_bridge.debug_providers.remove(&key);
                    }
                }
                true
            }
            "debug/start" | "debug/stop" => {
                if let Err(error) = self.require_extension_capability(
                    extension_id,
                    Capability::Process,
                    workspace_trusted,
                ) {
                    self.registry
                        .append_log(extension_id, &[format!("[debug] ERROR {error}")]);
                    return true;
                }
                let kind = if method == "debug/start" {
                    let Some(config) = parse_js_launch_configuration(
                        params.get("config").unwrap_or(&Value::Null),
                    ) else {
                        self.registry.append_log(
                            extension_id,
                            &["[debug] WARN debug configuration requires a name".to_string()],
                        );
                        return true;
                    };
                    JsDebugActionKind::Start(config)
                } else {
                    JsDebugActionKind::Stop
                };
                if self.js_bridge.debug_actions.len() >= MAX_JS_DEBUG_ACTIONS {
                    self.js_bridge.debug_actions.pop_front();
                }
                self.js_bridge.debug_actions.push_back(JsDebugAction {
                    extension_id: extension_id.to_string(),
                    kind,
                });
                true
            }
            "tasks/registerProvider" | "tasks/unregisterProvider" => {
                let local = params.get("id").and_then(Value::as_str).unwrap_or("");
                if !local.is_empty() {
                    let key = format!("{extension_id}::{local}");
                    if method == "tasks/registerProvider" {
                        self.js_bridge
                            .task_providers
                            .insert(key, extension_id.to_string());
                    } else {
                        self.js_bridge.task_providers.remove(&key);
                    }
                    self.js_bridge.task_dirty = true;
                }
                true
            }
            "tasks/execute" => {
                if let Err(error) = self.require_extension_capability(
                    extension_id,
                    Capability::Process,
                    workspace_trusted,
                ) {
                    self.registry
                        .append_log(extension_id, &[format!("[tasks] ERROR {error}")]);
                    return true;
                }
                let spec = params
                    .get("task")
                    .and_then(|task| parse_js_task_spec(extension_id, task));
                let Some(task) = spec else {
                    self.registry.append_log(
                        extension_id,
                        &["[tasks] WARN task execution requires a command task".to_string()],
                    );
                    return true;
                };
                if self.js_bridge.task_actions.len() >= MAX_JS_TASK_ACTIONS {
                    self.js_bridge.task_actions.pop_front();
                }
                self.js_bridge.task_actions.push_back(JsTaskAction {
                    extension_id: extension_id.to_string(),
                    task,
                });
                true
            }
            "terminal/create" | "terminal/sendText" | "terminal/show" | "terminal/hide"
            | "terminal/rename" | "terminal/dispose" => {
                if let Err(error) = self.require_extension_capability(
                    extension_id,
                    Capability::Process,
                    workspace_trusted,
                ) {
                    self.registry
                        .append_log(extension_id, &[format!("[terminal] ERROR {error}")]);
                    return true;
                }
                self.handle_terminal_notification(extension_id, method, &params);
                true
            }
            "tree/register" => {
                self.handle_tree_register(extension_id, &params);
                true
            }
            "tree/unregister" => {
                let local = params.get("id").and_then(Value::as_str).unwrap_or("");
                self.js_bridge
                    .tree_views
                    .remove(&format!("{extension_id}::{local}"));
                true
            }
            _ => {
                self.handle_controllers_notification(
                    extension_id,
                    workspace_trusted,
                    method,
                    &params,
                )
            }
        }
    }

    fn handle_webview_update(&mut self, extension_id: &str, params: &Value) {
        let Some(local) = params
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let key = format!("{extension_id}::{local}");
        if !self.js_bridge.webviews.contains_key(&key) && self.js_bridge.webviews.len() >= MAX_WEBVIEWS {
            self.registry.append_log(
                extension_id,
                &["[webview] WARN webview limit reached; panel was not created".to_string()],
            );
            return;
        }
        let html = truncate_bytes(
            params.get("html").and_then(Value::as_str).unwrap_or(""),
            MAX_WEBVIEW_HTML_BYTES,
        );
        let title = truncate_text(
            params.get("title").and_then(Value::as_str).unwrap_or("Webview"),
            256,
        );
        let view_type = truncate_text(
            params.get("viewType").and_then(Value::as_str).unwrap_or("webview"),
            128,
        );
        let previous = self.js_bridge.webviews.get(&key);
        let previous_revision = previous.map(|panel| panel.revision).unwrap_or(0);
        let state = params
            .get("state")
            .cloned()
            .or_else(|| previous.map(|panel| panel.state.clone()))
            .unwrap_or(Value::Null);
        self.js_bridge.webviews.insert(
            key.clone(),
            JsWebviewPanel {
                id: key,
                extension_id: extension_id.to_string(),
                local_id: local.to_string(),
                title: if title.trim().is_empty() {
                    "Webview".to_string()
                } else {
                    title
                },
                view_type,
                html,
                state,
                revision: previous_revision.wrapping_add(1),
            },
        );
    }

    fn handle_webview_view_update(&mut self, extension_id: &str, method: &str, params: &Value) {
        let Some(local) = params
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let key = format!("{extension_id}::{local}");
        if !self.js_bridge.webview_views.contains_key(&key)
            && self.js_bridge.webview_views.len() >= MAX_WEBVIEW_VIEWS
        {
            self.registry.append_log(
                extension_id,
                &["[webview] WARN webview view limit reached; provider was not registered"
                    .to_string()],
            );
            return;
        }
        let previous = self.js_bridge.webview_views.get(&key).cloned();
        let html = truncate_bytes(
            params.get("html").and_then(Value::as_str).unwrap_or(""),
            MAX_WEBVIEW_HTML_BYTES,
        );
        let view_id = truncate_text(
            params
                .get("viewId")
                .and_then(Value::as_str)
                .or_else(|| previous.as_ref().map(|view| view.view_id.as_str()))
                .unwrap_or("webviewView"),
            128,
        );
        let title = truncate_text(
            params
                .get("title")
                .and_then(Value::as_str)
                .or_else(|| previous.as_ref().map(|view| view.title.as_str()))
                .unwrap_or(""),
            256,
        );
        let description = truncate_text(
            params
                .get("description")
                .and_then(Value::as_str)
                .or_else(|| previous.as_ref().map(|view| view.description.as_str()))
                .unwrap_or(""),
            512,
        );
        let resolved = previous.as_ref().is_some_and(|view| view.resolved);
        let revision = previous
            .as_ref()
            .map(|view| view.revision)
            .unwrap_or(0)
            .wrapping_add(1);
        let has_html = params.get("html").and_then(Value::as_str).is_some();
        self.js_bridge.webview_views.insert(
            key.clone(),
            JsWebviewView {
                id: key,
                extension_id: extension_id.to_string(),
                local_id: local.to_string(),
                view_id,
                title: if title.trim().is_empty() {
                    if method == "webviewView/register" {
                        "Webview View".to_string()
                    } else {
                        previous
                            .as_ref()
                            .map(|view| view.title.clone())
                            .unwrap_or_else(|| "Webview View".to_string())
                    }
                } else {
                    title
                },
                description,
                html: if has_html {
                    html
                } else {
                    previous.map(|view| view.html).unwrap_or_default()
                },
                resolved,
                revision,
            },
        );
    }

    fn handle_output_notification(&mut self, extension_id: &str, method: &str, params: &Value) {
        let Some(local) = params
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let key = format!("{extension_id}::{local}");
        match method {
            "output/create" => {
                if !self.js_bridge.output_channels.contains_key(&key)
                    && self.js_bridge.output_channels.len() >= MAX_OUTPUT_CHANNELS
                {
                    return;
                }
                let name = truncate_text(
                    params.get("name").and_then(Value::as_str).unwrap_or("Output"),
                    128,
                );
                self.js_bridge.output_channels.insert(
                    key.clone(),
                    JsOutputChannel {
                        id: key,
                        extension_id: extension_id.to_string(),
                        local_id: local.to_string(),
                        name: if name.trim().is_empty() {
                            "Output".to_string()
                        } else {
                            name
                        },
                        text: String::new(),
                        visible: false,
                        revision: 1,
                    },
                );
            }
            "output/append" => {
                if let Some(channel) = self.js_bridge.output_channels.get_mut(&key) {
                    let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                    append_bounded_output(&mut channel.text, text, MAX_OUTPUT_BYTES);
                    channel.revision = channel.revision.wrapping_add(1);
                }
            }
            "output/replace" => {
                if let Some(channel) = self.js_bridge.output_channels.get_mut(&key) {
                    let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                    channel.text = truncate_bytes_tail(text, MAX_OUTPUT_BYTES);
                    channel.revision = channel.revision.wrapping_add(1);
                }
            }
            "output/clear" => {
                if let Some(channel) = self.js_bridge.output_channels.get_mut(&key) {
                    channel.text.clear();
                    channel.revision = channel.revision.wrapping_add(1);
                }
            }
            "output/show" => {
                if let Some(channel) = self.js_bridge.output_channels.get_mut(&key) {
                    channel.visible = true;
                    channel.revision = channel.revision.wrapping_add(1);
                }
            }
            "output/hide" => {
                if let Some(channel) = self.js_bridge.output_channels.get_mut(&key) {
                    channel.visible = false;
                    channel.revision = channel.revision.wrapping_add(1);
                }
            }
            "output/dispose" => {
                self.js_bridge.output_channels.remove(&key);
            }
            _ => {}
        }
    }

    fn handle_terminal_notification(&mut self, extension_id: &str, method: &str, params: &Value) {
        let Some(local_id) = params
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let key = format!("{extension_id}::{local_id}");
        let action = match method {
            "terminal/create" => {
                if self.js_bridge.terminals.contains(&key) {
                    return;
                }
                if self.js_bridge.terminals.len() >= MAX_TERMINALS {
                    self.registry.append_log(
                        extension_id,
                        &["[terminal] WARN terminal limit reached; terminal was not created".to_string()],
                    );
                    return;
                }
                let name = truncate_text(
                    params
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or("Nova Terminal"),
                    128,
                );
                let shell_path = params
                    .get("shellPath")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(|path| truncate_text(path, 4096));
                let shell_args = params
                    .get("shellArgs")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .take(32)
                            .map(|arg| truncate_text(arg, 1024))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let cwd = params
                    .get("cwd")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(|path| PathBuf::from(truncate_text(path, 4096)));
                let env = params
                    .get("env")
                    .and_then(Value::as_object)
                    .map(|env| {
                        env.iter()
                            .take(64)
                            .filter_map(|(key, value)| {
                                let key = key.trim();
                                let value = value.as_str()?;
                                if key.is_empty() {
                                    return None;
                                }
                                Some((
                                    truncate_text(key, 128),
                                    truncate_text(value, 4096),
                                ))
                            })
                            .collect::<BTreeMap<_, _>>()
                    })
                    .unwrap_or_default();
                let color = params
                    .get("color")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|color| !color.is_empty())
                    .map(|color| truncate_text(color, 32));
                let icon = params
                    .get("icon")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|icon| !icon.is_empty())
                    .map(|icon| truncate_text(icon, 64));
                let hide_from_user = params
                    .get("hideFromUser")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.js_bridge.terminals.insert(key);
                JsTerminalActionKind::Create(JsTerminalSpec {
                    name,
                    shell_path,
                    shell_args,
                    cwd,
                    env,
                    color,
                    icon,
                    hide_from_user,
                })
            }
            "terminal/sendText" => {
                if !self.js_bridge.terminals.contains(&key) {
                    return;
                }
                let text = truncate_bytes(
                    params.get("text").and_then(Value::as_str).unwrap_or(""),
                    MAX_TERMINAL_TEXT_BYTES,
                );
                JsTerminalActionKind::SendText {
                    text,
                    add_new_line: params
                        .get("addNewLine")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                }
            }
            "terminal/show" => {
                if !self.js_bridge.terminals.contains(&key) {
                    return;
                }
                JsTerminalActionKind::Show {
                    preserve_focus: params
                        .get("preserveFocus")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                }
            }
            "terminal/hide" => {
                if !self.js_bridge.terminals.contains(&key) {
                    return;
                }
                JsTerminalActionKind::Hide
            }
            "terminal/rename" => {
                if !self.js_bridge.terminals.contains(&key) {
                    return;
                }
                let title = truncate_text(
                    params.get("title").and_then(Value::as_str).unwrap_or(""),
                    128,
                );
                if title.trim().is_empty() {
                    return;
                }
                JsTerminalActionKind::Rename { title }
            }
            "terminal/dispose" => {
                if !self.js_bridge.terminals.remove(&key) {
                    return;
                }
                JsTerminalActionKind::Dispose
            }
            _ => return,
        };
        if self.js_bridge.terminal_actions.len() >= MAX_TERMINAL_ACTIONS {
            self.js_bridge.terminal_actions.pop_front();
        }
        self.js_bridge.terminal_actions.push_back(JsTerminalAction {
            extension_id: extension_id.to_string(),
            local_id: local_id.to_string(),
            kind: action,
        });
    }

    fn handle_tree_register(&mut self, extension_id: &str, params: &Value) {
        let Some(local) = params
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let key = format!("{extension_id}::{local}");
        if !self.js_bridge.tree_views.contains_key(&key)
            && self.js_bridge.tree_views.len() >= MAX_TREE_VIEWS
        {
            return;
        }
        let view_id = truncate_text(
            params.get("viewId").and_then(Value::as_str).unwrap_or("extension.view"),
            128,
        );
        let title = truncate_text(
            params
                .get("title")
                .and_then(Value::as_str)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or(&view_id),
            128,
        );
        self.js_bridge.tree_views.insert(
            key.clone(),
            JsTreeView {
                id: key,
                extension_id: extension_id.to_string(),
                local_id: local.to_string(),
                view_id,
                title,
            },
        );
    }

    fn handle_register_provider(&mut self, extension_id: &str, params: &Value) {
        if self.js_bridge.providers.len() >= MAX_PROVIDERS {
            return;
        }
        let local = params.get("id").and_then(Value::as_str).unwrap_or("");
        let kind = params.get("kind").and_then(Value::as_str).unwrap_or("");
        if local.is_empty() || kind.is_empty() {
            return;
        }
        let languages = params
            .get("languages")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .take(64)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| vec!["*".to_string()]);
        let trigger_characters = params
            .get("triggerCharacters")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .take(32)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let legend = params.get("legend").filter(|value| !value.is_null()).cloned();
        let id = format!("{extension_id}::{local}");
        self.js_bridge.providers.insert(
            id.clone(),
            JsProviderRegistration {
                id,
                local_id: local.to_string(),
                extension_id: extension_id.to_string(),
                kind: kind.to_string(),
                languages,
                trigger_characters,
                legend,
            },
        );
    }

    fn handle_diagnostics_publish(&mut self, extension_id: &str, params: &Value) {
        let collection = params
            .get("collection")
            .and_then(Value::as_str)
            .unwrap_or("default")
            .to_string();
        let mut by_path: BTreeMap<PathBuf, Vec<Diagnostic>> = BTreeMap::new();
        if let Some(entries) = params.get("entries").and_then(Value::as_array) {
            for entry in entries.iter().take(500) {
                let Some(path) = entry.get("path").and_then(Value::as_str) else {
                    continue;
                };
                if path.is_empty() {
                    continue;
                }
                let diagnostics = entry
                    .get("diagnostics")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let parsed = js_support::parse_js_diagnostics(Path::new(path), &diagnostics);
                for (item_path, diagnostic) in parsed {
                    by_path.entry(item_path).or_default().push(diagnostic);
                }
            }
        }
        for items in by_path.values_mut() {
            items.sort_by(|left, right| {
                left.line
                    .cmp(&right.line)
                    .then(left.start.cmp(&right.start))
                    .then(left.severity.cmp(&right.severity))
                    .then_with(|| left.message.cmp(&right.message))
            });
        }
        if by_path.is_empty() {
            self.js_bridge.diagnostics.remove(&(extension_id.to_string(), collection));
        } else {
            self.js_bridge
                .diagnostics
                .insert((extension_id.to_string(), collection), by_path);
        }
        self.js_bridge.diagnostics_revision = self.js_bridge.diagnostics_revision.wrapping_add(1);
    }

    pub fn js_diagnostics_snapshot(&self) -> (u64, BTreeMap<PathBuf, Vec<Diagnostic>>) {
        let mut result: BTreeMap<PathBuf, (PathBuf, Vec<Diagnostic>)> = BTreeMap::new();
        for by_path in self.js_bridge.diagnostics.values() {
            for (path, items) in by_path {
                result
                    .entry(path_key(path))
                    .or_insert_with(|| (path.clone(), Vec::new()))
                    .1
                    .extend(items.iter().cloned());
            }
        }
        (
            self.js_bridge.diagnostics_revision,
            result
                .into_values()
                .map(|(path, items)| (path, items))
                .collect(),
        )
    }

    fn handle_watch_files(&mut self, extension_id: &str, params: &Value) {
        if self.js_bridge.watchers.len() >= MAX_WATCHERS {
            return;
        }
        let local = params.get("id").and_then(Value::as_str).unwrap_or("");
        if local.is_empty() {
            return;
        }
        let patterns = params
            .get("patterns")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|pattern| !pattern.is_empty())
                    .take(MAX_WATCHER_PATTERNS)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if patterns.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        self.js_bridge.watchers.insert(
            key,
            JsWatcher {
                extension_id: extension_id.to_string(),
                local_id: local.to_string(),
                patterns,
                ignore_create: params.get("ignoreCreate").and_then(Value::as_bool).unwrap_or(false),
                ignore_change: params.get("ignoreChange").and_then(Value::as_bool).unwrap_or(false),
                ignore_delete: params.get("ignoreDelete").and_then(Value::as_bool).unwrap_or(false),
            },
        );
    }

    fn handle_progress_start(&mut self, extension_id: &str, params: &Value) {
        if self.js_bridge.progress.len() >= MAX_PROGRESS_ITEMS {
            return;
        }
        let token = params.get("tokenId").and_then(Value::as_str).unwrap_or("");
        if token.is_empty() {
            return;
        }
        self.js_bridge.progress.insert(
            token.to_string(),
            JsProgressInfo {
                extension_id: extension_id.to_string(),
                token_id: token.to_string(),
                title: truncate_text(params.get("title").and_then(Value::as_str).unwrap_or(""), 256),
                message: String::new(),
                cancellable: params.get("cancellable").and_then(Value::as_bool).unwrap_or(true),
            },
        );
    }

    pub fn js_progress_items(&self) -> Vec<JsProgressInfo> {
        self.js_bridge.progress.values().cloned().collect()
    }

    pub fn cancel_js_progress(&mut self, token_id: &str) -> bool {
        let Some(progress) = self.js_bridge.progress.get(token_id).cloned() else {
            return false;
        };
        self.send_js_notification(
            &progress.extension_id,
            &json!({ "method": "progress/cancel", "params": { "tokenId": token_id } }),
        );
        true
    }

    pub fn js_webview_panels(&self) -> Vec<JsWebviewPanel> {
        self.js_bridge.webviews.values().cloned().collect()
    }

    pub fn send_js_webview_message(&mut self, id: &str, message: Value) -> bool {
        let Some(panel) = self.js_bridge.webviews.get(id).cloned() else {
            return false;
        };
        self.send_js_notification(
            &panel.extension_id,
            &json!({
                "method": "webview/receiveMessage",
                "params": { "id": panel.local_id, "message": message },
            }),
        );
        true
    }

    pub fn send_js_webview_view_message(&mut self, id: &str, message: Value) -> bool {
        let Some(view) = self.js_bridge.webview_views.get(id).cloned() else {
            return false;
        };
        self.send_js_notification(
            &view.extension_id,
            &json!({
                "method": "webviewView/receiveMessage",
                "params": { "id": view.local_id, "message": message },
            }),
        );
        true
    }

    pub fn close_js_webview(&mut self, id: &str) -> bool {
        let Some(panel) = self.js_bridge.webviews.remove(id) else {
            return false;
        };
        if let Some(serializer) = self.js_bridge.controllers.webview_serializers.values().find(|serializer| {
            serializer.extension_id == panel.extension_id
                && serializer.view_type.eq_ignore_ascii_case(&panel.view_type)
        }) {
            let key = serializer.key.clone();
            self.save_js_webview_state(&panel.extension_id, &panel.view_type, &panel.state);
            self.js_bridge.controllers.webview_restores_sent.remove(&key);
        }
        self.send_js_notification(
            &panel.extension_id,
            &json!({
                "method": "webview/closed",
                "params": { "id": panel.local_id },
            }),
        );
        true
    }

    pub fn take_js_terminal_actions(&mut self) -> Vec<JsTerminalAction> {
        self.js_bridge.terminal_actions.drain(..).collect()
    }

    pub fn take_js_debug_actions(&mut self) -> Vec<JsDebugAction> {
        self.js_bridge.debug_actions.drain(..).collect()
    }

    pub fn has_js_debug_provider(&self, extension_id: &str, debug_type: &str) -> bool {
        self.js_bridge.debug_providers.values().any(|provider| {
            provider.extension_id.eq_ignore_ascii_case(extension_id)
                && provider.debug_type.eq_ignore_ascii_case(debug_type)
        })
    }

    pub fn resolve_js_debug_configuration(
        &mut self,
        config: &LaunchConfiguration,
    ) -> Result<Option<LaunchConfiguration>, String> {
        let extension_adapter = config
            .adapter
            .trim()
            .strip_prefix("ext:")
            .and_then(|rest| rest.split_once(':'));
        let explicit_type = config
            .extra
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let wanted_type = explicit_type
            .or_else(|| extension_adapter.map(|(_, adapter_id)| adapter_id))
            .unwrap_or_else(|| config.adapter_id());
        let providers = self
            .js_bridge
            .debug_providers
            .values()
            .filter(|provider| {
                if let Some((extension_id, _)) = extension_adapter
                    && !provider.extension_id.eq_ignore_ascii_case(extension_id)
                {
                    return false;
                }
                provider.debug_type.eq_ignore_ascii_case(wanted_type)
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut current = config.clone();
        for provider in providers {
            let mut payload = launch_configuration_to_js_value(&current);
            if let Some(object) = payload.as_object_mut() {
                object.insert("type".to_string(), json!(provider.debug_type));
            }
            let result = self.request_js_host(
                &provider.extension_id,
                "debug/resolveConfiguration",
                json!({
                    "providerId": provider.local_id,
                    "config": payload,
                }),
                Duration::from_secs(5),
            )?;
            if result.get("resolve").and_then(Value::as_bool) == Some(false) {
                return Ok(None);
            }
            if let Some(resolved) = result.get("config")
                && resolved.is_object()
            {
                current = apply_js_launch_configuration(&current, resolved);
            }
        }
        Ok(Some(current))
    }

    pub fn take_js_task_actions(&mut self) -> Vec<JsTaskAction> {
        self.js_bridge.task_actions.drain(..).collect()
    }

    pub fn js_tasks(&mut self) -> Vec<JsTaskSpec> {
        let stale = self.js_bridge.task_dirty
            || self
                .js_bridge
                .task_cache_at
                .is_none_or(|at| at.elapsed() >= JS_TASK_CACHE_TTL);
        if stale {
            let mut extensions = self
                .js_bridge
                .task_providers
                .values()
                .cloned()
                .collect::<Vec<_>>();
            extensions.sort();
            extensions.dedup();
            let mut cache = Vec::new();
            for extension_id in extensions {
                let Ok(result) = self.request_js_host(
                    &extension_id,
                    "tasks/provideTasks",
                    json!({}),
                    Duration::from_secs(5),
                ) else {
                    continue;
                };
                for item in result
                    .get("tasks")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .take(MAX_JS_TASKS)
                {
                    if let Some(task) = parse_js_task_spec(&extension_id, item) {
                        cache.push(task);
                    }
                }
            }
            self.js_bridge.task_cache = cache;
            self.js_bridge.task_cache_at = Some(Instant::now());
            self.js_bridge.task_dirty = false;
        }
        self.js_bridge.task_cache.clone()
    }

    pub fn js_webview_views(&self) -> Vec<JsWebviewView> {
        self.js_bridge.webview_views.values().cloned().collect()
    }

    pub fn resolve_js_webview_view(&mut self, id: &str) -> Result<(), String> {
        let view = self
            .js_bridge
            .webview_views
            .get(id)
            .cloned()
            .ok_or_else(|| "webview view is no longer registered".to_string())?;
        if view.resolved {
            return Ok(());
        }
        let result = self.request_js_host(
            &view.extension_id,
            "webviewView/resolve",
            json!({ "providerId": view.local_id }),
            Duration::from_secs(5),
        )?;
        if result.get("resolved").and_then(Value::as_bool) == Some(false) {
            return Err("webview view provider was disposed before resolving".to_string());
        }
        if let Some(entry) = self.js_bridge.webview_views.get_mut(id) {
            entry.resolved = true;
        }
        Ok(())
    }

    pub fn js_output_channels(&self) -> Vec<JsOutputChannel> {
        self.js_bridge.output_channels.values().cloned().collect()
    }

    pub fn set_js_output_channel_visible(&mut self, id: &str, visible: bool) {
        if let Some(channel) = self.js_bridge.output_channels.get_mut(id) {
            channel.visible = visible;
        }
    }

    pub fn clear_js_output_channel(&mut self, id: &str) {
        if let Some(channel) = self.js_bridge.output_channels.get_mut(id) {
            channel.text.clear();
            channel.revision = channel.revision.wrapping_add(1);
        }
    }

    pub fn js_tree_views(&self) -> Vec<JsTreeView> {
        self.js_bridge.tree_views.values().cloned().collect()
    }

    pub fn js_tree_children(
        &mut self,
        view_id: &str,
        parent_key: Option<&str>,
    ) -> Result<Vec<JsTreeItem>, String> {
        let view = self
            .js_bridge
            .tree_views
            .get(view_id)
            .cloned()
            .ok_or_else(|| "tree view is no longer registered".to_string())?;
        let result = self.request_js_host(
            &view.extension_id,
            "tree/getChildren",
            json!({
                "providerId": view.local_id,
                "elementKey": parent_key,
            }),
            Duration::from_secs(5),
        )?;
        let items = result
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(items
            .into_iter()
            .take(500)
            .map(|item| JsTreeItem {
                key: item
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                label: truncate_text(
                    item.get("label").and_then(Value::as_str).unwrap_or(""),
                    256,
                ),
                description: truncate_text(
                    item.get("description").and_then(Value::as_str).unwrap_or(""),
                    256,
                ),
                tooltip: truncate_text(
                    item.get("tooltip").and_then(Value::as_str).unwrap_or(""),
                    1024,
                ),
                collapsible_state: item
                    .get("collapsibleState")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(2) as u8,
                command: item
                    .get("command")
                    .and_then(Value::as_str)
                    .filter(|command| !command.is_empty())
                    .map(str::to_owned),
            })
            .collect())
    }

    pub fn js_providers_for(
        &self,
        kind: &str,
        language_id: &str,
    ) -> Vec<JsProviderRegistration> {
        self.js_bridge
            .providers
            .values()
            .filter(|provider| provider.kind == kind && provider.matches_language(language_id))
            .cloned()
            .collect()
    }

    pub fn js_provider(&self, id: &str) -> Option<JsProviderRegistration> {
        self.js_bridge.providers.get(id).cloned()
    }

    pub fn js_trigger_characters(&self, kind: &str, language_id: &str) -> Vec<String> {
        let mut result = Vec::new();
        for provider in self.js_providers_for(kind, language_id) {
            for character in provider.trigger_characters {
                if !result.contains(&character) {
                    result.push(character);
                }
            }
        }
        result
    }

    pub fn js_invoke_provider(
        &mut self,
        provider_id: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let provider = self
            .js_bridge
            .providers
            .get(provider_id)
            .cloned()
            .ok_or_else(|| format!("language provider `{provider_id}` is not registered"))?;
        let extension_id = provider.extension_id.clone();
        let mut params = params;
        if let Some(object) = params.as_object_mut() {
            object.insert("providerId".to_string(), json!(provider.local_id));
        }
        let timeout = Duration::from_secs(10);
        self.request_js_host(&extension_id, method, params, timeout)
    }

    pub fn js_decorations_for_path(
        &self,
        path: &Path,
    ) -> Vec<(JsDecorationDef, JsRange, String)> {
        let key = path_key(path);
        let mut result = Vec::new();
        if let Some(instances) = self.js_bridge.decoration_instances.get(&key) {
            for instance in instances {
                if let Some(style) = self.js_bridge.decorations.get(&instance.key) {
                    result.push((style.clone(), instance.range.clone(), instance.hover.clone()));
                }
            }
        }
        result
    }

    pub(super) fn poll_js_activation<F: FnMut(&mut ExtensionManager) + ?Sized>(
        &mut self,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        pump: &mut F,
    ) {
        let root = workspace_root.map(canonical);
        let root_changed = self.js_bridge.startup_root != root;
        let trust_changed = self.js_bridge.startup_trusted != Some(workspace_trusted);
        if root_changed || trust_changed {
            self.js_bridge.startup_root = root.clone();
            self.js_bridge.startup_trusted = Some(workspace_trusted);
            self.js_bridge.startup_done = false;
            self.js_bridge.activated_languages.clear();
            self.js_bridge.attempted_events.clear();
        }
        let roots = self.js_bridge.roots.clone();
        let languages = self
            .js_bridge
            .documents
            .values()
            .map(|document| document.language_id.to_ascii_lowercase())
            .collect::<BTreeSet<_>>();
        let installed = self.registry.installed().cloned().collect::<Vec<_>>();
        let mut candidates = Vec::new();
        for extension in &installed {
            if !extension.enabled {
                continue;
            }
            if !extension
                .manifest
                .main
                .as_deref()
                .is_some_and(manifest::is_javascript_entry_point)
            {
                continue;
            }
            if !extension.manifest.activation_allowed(workspace_trusted) {
                continue;
            }
            candidates.push(extension.clone());
        }
        if !self.js_bridge.startup_done {
            self.js_bridge.startup_done = true;
            for extension in &candidates {
                let events = &extension.manifest.activation_events;
                let startup = !events.is_empty()
                    && events.iter().any(|event| {
                        let event = event.trim();
                        event == "*" || event == "onStartupFinished"
                    });
                let contains_match = events.iter().any(|event| {
                    let event = event.trim();
                    if let Some(pattern) = event.strip_prefix("workspaceContains:") {
                        roots
                            .iter()
                            .any(|root| js_support::workspace_contains(root, pattern.trim()))
                    } else {
                        false
                    }
                });
                if startup || contains_match {
                    let key = format!(
                        "{}|{}|startup",
                        root.as_ref().map(|path| path.display().to_string()).unwrap_or_default(),
                        extension.id()
                    );
                    if self.js_bridge.attempted_events.insert(key) {
                        self.try_event_activation(
                            extension,
                            root.as_deref(),
                            workspace_trusted,
                            "onStartupFinished",
                            pump,
                        );
                    }
                }
            }
        }
        let new_languages = languages
            .iter()
            .filter(|language| !self.js_bridge.activated_languages.contains(*language))
            .cloned()
            .collect::<Vec<_>>();
        for language in new_languages {
            self.js_bridge.activated_languages.insert(language.clone());
            let event_name = format!("onLanguage:{language}");
            for extension in &candidates {
                let matches = extension.manifest.activation_events.iter().any(|event| {
                    let event = event.trim();
                    event == "*" || event.eq_ignore_ascii_case(&event_name)
                });
                if !matches {
                    continue;
                }
                let key = format!(
                    "{}|{}|{}",
                    root.as_ref().map(|path| path.display().to_string()).unwrap_or_default(),
                    extension.id(),
                    event_name
                );
                if self.js_bridge.attempted_events.insert(key) {
                    self.try_event_activation(
                        extension,
                        root.as_deref(),
                        workspace_trusted,
                        &event_name,
                        pump,
                    );
                }
            }
        }
    }

    fn try_event_activation<F: FnMut(&mut ExtensionManager) + ?Sized>(
        &mut self,
        extension: &super::registry::InstalledExtension,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        event: &str,
        pump: &mut F,
    ) {
        if let Err(error) = self.activate_js_host_internal_with_pump(
            extension,
            workspace_root,
            workspace_trusted,
            event,
            pump,
        ) {
            self.registry.append_log(
                &extension.id(),
                &[format!("[activate] ERROR activation event `{event}` failed: {error}")],
            );
        }
    }

    pub(super) fn poll_js_watchers(&mut self) {
        if self.js_bridge.watchers.is_empty() || self.js_bridge.roots.is_empty() {
            self.js_bridge.watcher_snapshot.clear();
            self.js_bridge.watcher_initialized = false;
            return;
        }
        let now = Instant::now();
        if self
            .js_bridge
            .watcher_last_scan
            .is_some_and(|last| now.duration_since(last) < WATCHER_SCAN_INTERVAL)
        {
            return;
        }
        self.js_bridge.watcher_last_scan = Some(now);
        let roots = self.js_bridge.roots.clone();
        let mut current: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for root in &roots {
            for path in js_support::find_files_in_workspace(
                root,
                &["**/*".to_string()],
                &[],
                4_000,
            ) {
                let Ok(metadata) = std::fs::metadata(&path) else {
                    continue;
                };
                let modified = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|duration| duration.as_millis() as u64)
                    .unwrap_or(0);
                let key = path_key(&path).display().to_string();
                current.insert(key, (modified, metadata.len()));
            }
        }
        let initialized = self.js_bridge.watcher_initialized;
        let previous = std::mem::take(&mut self.js_bridge.watcher_snapshot);
        if !initialized {
            self.js_bridge.watcher_snapshot = current;
            self.js_bridge.watcher_initialized = true;
            return;
        }
        let mut events: Vec<(String, PathBuf)> = Vec::new();
        for (key, (modified, len)) in &current {
            match previous.get(key) {
                None => events.push(("create".to_string(), PathBuf::from(key))),
                Some((old_modified, old_len)) if old_modified != modified || old_len != len => {
                    events.push(("change".to_string(), PathBuf::from(key)))
                }
                _ => {}
            }
        }
        for key in previous.keys() {
            if !current.contains_key(key) {
                events.push(("delete".to_string(), PathBuf::from(key)));
            }
        }
        self.js_bridge.watcher_snapshot = current;
        if events.len() > MAX_WATCHER_EVENTS_PER_SCAN {
            events.truncate(MAX_WATCHER_EVENTS_PER_SCAN);
        }
        if events.is_empty() {
            return;
        }
        let watchers = self.js_bridge.watchers.values().cloned().collect::<Vec<_>>();
        let roots = self.js_bridge.roots.clone();
        let mut notifications: Vec<(String, Value)> = Vec::new();
        for (kind, path) in events {
            // Prefer the canonical path for the event payload.
            let event_path = std::fs::canonicalize(&path).unwrap_or(path.clone());
            let actual_key = path_key(&event_path);
            let relative = roots.iter().find_map(|root| {
                let root_key = path_key(root);
                if actual_key.starts_with(&root_key) {
                    Some(
                        actual_key
                            .strip_prefix(&root_key)
                            .ok()
                            .map(|rest| rest.to_string_lossy().trim_start_matches(['/', '\\']).replace('\\', "/")),
                    )
                } else {
                    None
                }
                .flatten()
                .filter(|relative| !relative.is_empty())
            });
            let Some(relative) = relative else {
                continue;
            };
            for watcher in &watchers {
                if !js_support::glob_matches_any(&watcher.patterns, &relative) {
                    continue;
                }
                let ignored = match kind.as_str() {
                    "create" => watcher.ignore_create,
                    "change" => watcher.ignore_change,
                    _ => watcher.ignore_delete,
                };
                if ignored {
                    continue;
                }
                notifications.push((
                    watcher.extension_id.clone(),
                    json!({
                        "method": "watcher/event",
                        "params": {
                            "id": watcher.local_id,
                            "type": kind,
                            "path": event_path.display().to_string(),
                        }
                    }),
                ));
            }
        }
        for (extension_id, notification) in notifications {
            self.send_js_notification(&extension_id, &notification);
        }
    }

    pub fn drain_js_reveals(&mut self) -> Vec<JsRevealRequest> {
        std::mem::take(&mut self.js_bridge.reveals)
    }

    pub fn drain_js_selection_requests(&mut self) -> Vec<JsSelectionRequest> {
        std::mem::take(&mut self.js_bridge.selection_requests)
    }

    pub(super) fn record_js_crash(&mut self, extension_id: &str) -> bool {
        let now = Instant::now();
        let attempts = self
            .js_bridge
            .crash_attempts
            .entry(extension_id.to_string())
            .or_default();
        while attempts
            .front()
            .is_some_and(|time| now.duration_since(*time) > CRASH_WINDOW)
        {
            attempts.pop_front();
        }
        attempts.push_back(now);
        if attempts.len() <= MAX_CRASH_RESTARTS {
            self.js_bridge.restart_requests.insert(extension_id.to_string());
            true
        } else {
            false
        }
    }
}

fn parse_edit_payload(params: &Value) -> Result<Vec<DocumentEdit>, String> {
    let Some(edits) = params.get("edits").and_then(Value::as_array) else {
        return Err("editor.applyEdit requires an edits array".to_string());
    };
    let mut result = Vec::new();
    let mut total_ops = 0usize;
    let mut total_bytes = 0usize;
    for batch in edits.iter().take(MAX_EDIT_REQUESTS) {
        let Some(path) = batch.get("path").and_then(Value::as_str) else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        let version = batch
            .get("version")
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok());
        let mut text_edits = Vec::new();
        if let Some(items) = batch.get("edits").and_then(Value::as_array) {
            for edit in items {
                if total_ops >= MAX_EDIT_OPS {
                    return Err("edit request contains too many operations".to_string());
                }
                total_ops += 1;
                let range = parse_range(edit.get("range"));
                let new_text = edit
                    .get("newText")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                total_bytes = total_bytes.saturating_add(new_text.len());
                if total_bytes > MAX_EDIT_TEXT_BYTES {
                    return Err("edit request text is too large".to_string());
                }
                text_edits.push((
                    TextEditRange {
                        start: Position {
                            line: range.start_line,
                            character: range.start_character,
                        },
                        end: Position {
                            line: range.end_line,
                            character: range.end_character,
                        },
                    },
                    new_text,
                ));
            }
        }
        if !text_edits.is_empty() {
            result.push(DocumentEdit {
                uri: path_to_uri(Path::new(path)),
                version,
                edits: text_edits,
            });
        }
    }
    Ok(result)
}

fn parse_dialog_filters(params: &Value) -> Vec<JsDialogFilter> {
    let Some(filters) = params.get("filters").and_then(Value::as_object) else {
        return Vec::new();
    };
    filters
        .iter()
        .take(16)
        .filter_map(|(name, patterns)| {
            let patterns = patterns
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|pattern| !pattern.is_empty())
                        .take(32)
                        .map(|pattern| truncate_text(pattern, 128))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if patterns.is_empty() {
                None
            } else {
                Some(JsDialogFilter {
                    name: truncate_text(name, 64),
                    patterns,
                })
            }
        })
        .collect()
}

fn parse_workspace_edit_payload(params: &Value) -> Result<(Vec<DocumentEdit>, Vec<JsFileOperation>), String> {
    let mut result = Vec::new();
    let mut total_ops = 0usize;
    let mut total_bytes = 0usize;
    if let Some(changes) = params.get("changes").and_then(Value::as_object) {
        if changes.len() > 200 {
            return Err("workspace edit touches too many files".to_string());
        }
        for (path, edits) in changes {
            let Some(items) = edits.as_array() else {
                continue;
            };
            let mut text_edits = Vec::new();
            for edit in items {
                if total_ops >= MAX_EDIT_OPS {
                    return Err("workspace edit contains too many operations".to_string());
                }
                total_ops += 1;
                let range = parse_range(edit.get("range"));
                let new_text = edit
                    .get("newText")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                total_bytes = total_bytes.saturating_add(new_text.len());
                if total_bytes > MAX_EDIT_TEXT_BYTES {
                    return Err("workspace edit text is too large".to_string());
                }
                text_edits.push((
                    TextEditRange {
                        start: Position {
                            line: range.start_line,
                            character: range.start_character,
                        },
                        end: Position {
                            line: range.end_line,
                            character: range.end_character,
                        },
                    },
                    new_text,
                ));
            }
            if !text_edits.is_empty() {
                result.push(DocumentEdit {
                    uri: path_to_uri(Path::new(path)),
                    version: None,
                    edits: text_edits,
                });
            }
        }
    }
    let mut file_operations = Vec::new();
    if let Some(operations) = params.get("fileOperations").and_then(Value::as_array) {
        for operation in operations.iter().take(100) {
            let kind = operation
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let path = operation
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !matches!(kind.as_str(), "create" | "delete" | "rename") || path.is_empty() {
                continue;
            }
            let new_path = operation
                .get("newPath")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
            if kind == "rename" && new_path.is_none() {
                continue;
            }
            file_operations.push(JsFileOperation {
                kind,
                path: PathBuf::from(path),
                new_path,
                overwrite: operation.get("overwrite").and_then(Value::as_bool).unwrap_or(false),
                recursive: operation.get("recursive").and_then(Value::as_bool).unwrap_or(false),
                ignore_if_exists: operation
                    .get("ignoreIfExists")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                ignore_if_not_exists: operation
                    .get("ignoreIfNotExists")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }
    Ok((result, file_operations))
}

pub(crate) fn launch_configuration_debug_type(config: &LaunchConfiguration) -> String {
    config
        .extra
        .get("type")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            config
                .adapter
                .trim()
                .strip_prefix("ext:")
                .and_then(|rest| rest.split_once(':'))
                .map(|(_, id)| id.to_string())
        })
        .unwrap_or_else(|| config.adapter_id().to_string())
}

pub(crate) fn launch_configuration_to_js_value(config: &LaunchConfiguration) -> Value {
    let mut object = serde_json::Map::new();
    for (key, value) in &config.extra {
        object.insert(key.clone(), value.clone());
    }
    object.insert("name".into(), json!(config.name));
    object.insert("request".into(), json!(config.request_name()));
    object.insert(
        "type".into(),
        json!(launch_configuration_debug_type(config)),
    );
    if let Some(program) = &config.program {
        object.insert("program".into(), json!(program));
    }
    if let Some(module) = &config.module {
        object.insert("module".into(), json!(module));
    }
    if !config.args.is_empty() {
        object.insert("args".into(), json!(config.args));
    }
    if let Some(cwd) = &config.cwd {
        object.insert("cwd".into(), json!(cwd));
    }
    if !config.env.is_empty() {
        object.insert("env".into(), json!(config.env));
    }
    if config.stop_on_entry {
        object.insert("stopOnEntry".into(), json!(true));
    }
    if let Some(console) = &config.console {
        object.insert("console".into(), json!(console));
    }
    if let Some(task) = &config.pre_launch_task {
        object.insert("preLaunchTask".into(), json!(task));
    }
    if let Some(pid) = config.attach_pid {
        object.insert("processId".into(), json!(pid));
    }
    if config.privileged {
        object.insert("privileged".into(), json!(true));
    }
    if let Some(framework) = &config.framework {
        object.insert("framework".into(), json!(framework));
    }
    if let Some(mode) = &config.mode {
        object.insert("mode".into(), json!(mode));
    }
    Value::Object(object)
}

fn apply_js_launch_configuration(
    base: &LaunchConfiguration,
    value: &Value,
) -> LaunchConfiguration {
    let Some(object) = value.as_object() else {
        return base.clone();
    };
    let mut config = base.clone();
    if let Some(name) = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        config.name = truncate_text(name, 256);
    }
    if let Some(request) = object.get("request").and_then(Value::as_str) {
        config.request = if request.eq_ignore_ascii_case("attach") {
            DebugRequestKind::Attach
        } else {
            DebugRequestKind::Launch
        };
    }
    if object.contains_key("program") {
        config.program = object
            .get("program")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| truncate_text(value, 4096));
    }
    if object.contains_key("module") {
        config.module = object
            .get("module")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| truncate_text(value, 4096));
    }
    if let Some(args) = object.get("args").and_then(Value::as_array) {
        config.args = args
            .iter()
            .take(256)
            .filter_map(Value::as_str)
            .map(|arg| truncate_text(arg, 2048))
            .collect();
    }
    if object.contains_key("cwd") {
        config.cwd = object
            .get("cwd")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| truncate_text(value, 4096));
    }
    if let Some(env) = object.get("env").and_then(Value::as_object) {
        config.env = env
            .iter()
            .take(64)
            .filter_map(|(key, value)| {
                let key = key.trim();
                let value = value.as_str()?;
                if key.is_empty() {
                    return None;
                }
                Some((truncate_text(key, 128), truncate_text(value, 4096)))
            })
            .collect();
    }
    if let Some(stop) = object.get("stopOnEntry").and_then(Value::as_bool) {
        config.stop_on_entry = stop;
    }
    if object.contains_key("console") {
        config.console = object
            .get("console")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| truncate_text(value, 128));
    }
    if object.contains_key("preLaunchTask") {
        config.pre_launch_task = object
            .get("preLaunchTask")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| truncate_text(value, 256));
    }
    if object.contains_key("processId") {
        config.attach_pid = object
            .get("processId")
            .and_then(Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok());
    }
    if let Some(privileged) = object.get("privileged").and_then(Value::as_bool) {
        config.privileged = privileged;
    }
    if object.contains_key("framework") {
        config.framework = object
            .get("framework")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| truncate_text(value, 64));
    }
    if object.contains_key("mode") {
        config.mode = object
            .get("mode")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| truncate_text(value, 64));
    }
    let known = [
        "name",
        "request",
        "type",
        "program",
        "module",
        "args",
        "cwd",
        "env",
        "stopOnEntry",
        "console",
        "preLaunchTask",
        "processId",
        "privileged",
        "framework",
        "mode",
        "adapter",
        "sourceMaps",
    ];
    let mut extra = BTreeMap::new();
    for (key, value) in object {
        if !known.contains(&key.as_str()) {
            extra.insert(key.clone(), value.clone());
        }
    }
    if let Some(debug_type) = object.get("type").and_then(Value::as_str) {
        extra.insert("type".to_string(), json!(debug_type));
    }
    config.extra = extra;
    config
}

fn parse_js_launch_configuration(value: &Value) -> Option<LaunchConfiguration> {
    let object = value.as_object()?;
    let name = truncate_text(
        object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim(),
        256,
    );
    if name.is_empty() {
        return None;
    }
    Some(apply_js_launch_configuration(
        &LaunchConfiguration::default(),
        &Value::Object(object.clone()),
    ))
}

fn parse_js_task_spec(extension_id: &str, value: &Value) -> Option<JsTaskSpec> {
    let name = truncate_text(
        value.get("name").and_then(Value::as_str).unwrap_or("").trim(),
        256,
    );
    let command = truncate_text(
        value
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim(),
        4096,
    );
    if name.is_empty() || command.is_empty() {
        return None;
    }
    let args = value
        .get("args")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .take(128)
                .map(|arg| truncate_text(arg, 2048))
                .collect()
        })
        .unwrap_or_default();
    let cwd = truncate_text(
        value.get("cwd").and_then(Value::as_str).unwrap_or("").trim(),
        4096,
    );
    let env = value
        .get("env")
        .and_then(Value::as_object)
        .map(|env| {
            env.iter()
                .take(64)
                .filter_map(|(key, value)| {
                    let key = key.trim();
                    let value = value.as_str()?;
                    if key.is_empty() {
                        return None;
                    }
                    Some((truncate_text(key, 128), truncate_text(value, 4096)))
                })
                .collect()
        })
        .unwrap_or_default();
    let group = truncate_text(
        value.get("group").and_then(Value::as_str).unwrap_or("").trim(),
        64,
    );
    let problem_matcher = truncate_text(
        value
            .get("problemMatcher")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim(),
        128,
    );
    let depends_on = value
        .get("dependsOn")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .take(32)
                .map(|name| truncate_text(name, 256))
                .collect()
        })
        .unwrap_or_default();
    Some(JsTaskSpec {
        extension_id: extension_id.to_string(),
        name,
        command,
        args,
        cwd,
        env,
        group,
        problem_matcher,
        depends_on,
        background: value
            .get("isBackground")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::ExtensionManager;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova_js_bridge_{}_{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn dialog_requests_parse_options_and_filters() {
        let dir = temp_dir("dialogs");
        let mut manager = ExtensionManager::new(dir.join("registry"));
        let open = manager
            .handle_bridge_request(
                "acme.demo",
                None,
                false,
                "window.showOpenDialog",
                json!({
                    "title": "Pick files",
                    "defaultPath": dir.join("default.txt").display().to_string(),
                    "canSelectFiles": true,
                    "canSelectFolders": false,
                    "canSelectMany": true,
                    "filters": {
                        "Markdown": ["md", "markdown"],
                        "Empty": []
                    }
                }),
            )
            .unwrap()
            .unwrap();
        let open_id = open["pendingId"].as_str().unwrap();
        match manager.js_pending_request(open_id).unwrap().kind {
            JsPendingKind::OpenDialog {
                title,
                default_path,
                can_select_files,
                can_select_folders,
                can_select_many,
                filters,
            } => {
                assert_eq!(title, "Pick files");
                assert_eq!(default_path, Some(dir.join("default.txt")));
                assert!(can_select_files);
                assert!(!can_select_folders);
                assert!(can_select_many);
                assert_eq!(filters.len(), 1);
                assert_eq!(filters[0].name, "Markdown");
                assert_eq!(filters[0].patterns, vec!["md", "markdown"]);
            }
            other => panic!("expected open dialog pending request, got {other:?}"),
        }

        let save = manager
            .handle_bridge_request(
                "acme.demo",
                None,
                false,
                "window.showSaveDialog",
                json!({
                    "title": "Save report",
                    "defaultPath": dir.join("report.md").display().to_string(),
                    "filters": { "Markdown": ["md"] }
                }),
            )
            .unwrap()
            .unwrap();
        let save_id = save["pendingId"].as_str().unwrap();
        match manager.js_pending_request(save_id).unwrap().kind {
            JsPendingKind::SaveDialog {
                title,
                default_path,
                filters,
            } => {
                assert_eq!(title, "Save report");
                assert_eq!(default_path, Some(dir.join("report.md")));
                assert_eq!(filters.len(), 1);
                assert_eq!(filters[0].patterns, vec!["md"]);
            }
            other => panic!("expected save dialog pending request, got {other:?}"),
        }

        let invalid = manager
            .handle_bridge_request(
                "acme.demo",
                None,
                false,
                "window.showOpenDialog",
                json!({ "canSelectFiles": false, "canSelectFolders": false }),
            )
            .unwrap()
            .unwrap_err();
        assert!(invalid.contains("requires selecting files or folders"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_notifications_queue_actions_and_require_process_capability() {
        let dir = temp_dir("terminal");
        let package = dir.join("package");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("extension.json"),
            serde_json::to_vec(&json!({
                "name": "terminal-demo",
                "publisher": "acme",
                "displayName": "Terminal Demo",
                "version": "1.0.0",
                "apiVersion": 2,
                "main": "./extension.js",
                "capabilities": ["process"]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(package.join("extension.js"), "module.exports = {};
").unwrap();
        let mut manager = ExtensionManager::new(dir.join("registry"));
        manager.install(&package, true, false).unwrap();

        assert!(manager.handle_js_bridge_notification(
            "acme.terminal-demo",
            false,
            "terminal/create",
            json!({ "id": "t1", "name": "Denied" }),
        ));
        assert!(manager.take_js_terminal_actions().is_empty());

        assert!(manager.handle_js_bridge_notification(
            "acme.terminal-demo",
            true,
            "terminal/create",
            json!({
                "id": "t1",
                "name": "Build Shell",
                "shellPath": "pwsh.exe",
                "shellArgs": ["-NoLogo", "with space"],
                "cwd": dir.display().to_string(),
                "env": { "NOVA_TEST": "1" },
                "color": "terminal.ansiBlue",
                "icon": "tools",
                "hideFromUser": true
            }),
        ));
        let actions = manager.take_js_terminal_actions();
        assert_eq!(actions.len(), 1);
        match &actions[0].kind {
            JsTerminalActionKind::Create(spec) => {
                assert_eq!(spec.name, "Build Shell");
                assert_eq!(spec.shell_path.as_deref(), Some("pwsh.exe"));
                assert_eq!(spec.shell_args, vec!["-NoLogo", "with space"]);
                assert_eq!(spec.cwd.as_deref(), Some(dir.as_path()));
                assert_eq!(spec.env.get("NOVA_TEST").map(String::as_str), Some("1"));
                assert_eq!(spec.color.as_deref(), Some("terminal.ansiBlue"));
                assert_eq!(spec.icon.as_deref(), Some("tools"));
                assert!(spec.hide_from_user);
            }
            other => panic!("expected create action, got {other:?}"),
        }

        for (method, params) in [
            ("terminal/sendText", json!({ "id": "t1", "text": "cargo test", "addNewLine": true })),
            ("terminal/show", json!({ "id": "t1", "preserveFocus": true })),
            ("terminal/rename", json!({ "id": "t1", "title": "Renamed" })),
            ("terminal/hide", json!({ "id": "t1" })),
            ("terminal/sendText", json!({ "id": "missing", "text": "ignored" })),
        ] {
            assert!(manager.handle_js_bridge_notification("acme.terminal-demo", true, method, params));
        }
        let actions = manager.take_js_terminal_actions();
        assert_eq!(actions.len(), 4);
        assert!(matches!(
            &actions[0].kind,
            JsTerminalActionKind::SendText { text, add_new_line } if text == "cargo test" && *add_new_line
        ));
        assert!(matches!(
            &actions[1].kind,
            JsTerminalActionKind::Show { preserve_focus } if *preserve_focus
        ));
        assert!(matches!(&actions[2].kind, JsTerminalActionKind::Rename { title } if title == "Renamed"));
        assert!(matches!(&actions[3].kind, JsTerminalActionKind::Hide));

        manager.cleanup_js_extension_state("acme.terminal-demo");
        let actions = manager.take_js_terminal_actions();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].local_id, "t1");
        assert!(matches!(actions[0].kind, JsTerminalActionKind::Dispose));

        assert!(manager.handle_js_bridge_notification(
            "acme.terminal-demo",
            true,
            "terminal/create",
            json!({ "id": "t2", "name": "Disposed" }),
        ));
        let _ = manager.take_js_terminal_actions();
        assert!(manager.handle_js_bridge_notification(
            "acme.terminal-demo",
            true,
            "terminal/dispose",
            json!({ "id": "t2" }),
        ));
        let actions = manager.take_js_terminal_actions();
        assert_eq!(actions.len(), 1);
        assert!(matches!(actions[0].kind, JsTerminalActionKind::Dispose));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
