use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::syntax::language_for_path;

mod client;
mod config;
mod protocol;
mod python;
mod server;
mod uri;

pub fn install_command_for_language(language: &str) -> Option<&'static str> {
    install_command(language)
}

pub fn server_installed_program(language: &str) -> Option<PathBuf> {
    let (_, candidates, _) = server_spec(language)?;
    find_server(candidates).map(|(path, _, _)| path)
}

pub fn server_setup_hint(language: &str) -> Option<(&'static str, Option<&'static str>)> {
    let (_, _, hint) = server_spec(language)?;
    Some((hint, install_command(language)))
}

pub fn server_capability_labels(capabilities: &ServerCapabilities) -> Vec<&'static str> {
    let mut labels = Vec::new();
    let mut push = |enabled: bool, label: &'static str| {
        if enabled {
            labels.push(label);
        }
    };
    push(capabilities.completion, "completion");
    push(capabilities.hover, "hover");
    push(capabilities.definition, "definition");
    push(capabilities.declaration, "declaration");
    push(capabilities.implementation, "implementation");
    push(capabilities.type_definition, "type definition");
    push(capabilities.document_highlights, "document highlights");
    push(capabilities.references, "references");
    push(capabilities.rename, "rename");
    push(capabilities.document_symbols, "document symbols");
    push(capabilities.workspace_symbols, "workspace symbols");
    push(capabilities.code_action, "code actions");
    push(capabilities.code_action_resolve, "code action resolve");
    push(capabilities.formatting, "formatting");
    push(capabilities.range_formatting, "range formatting");
    push(capabilities.on_type_formatting, "format on type");
    push(capabilities.inlay_hints, "inlay hints");
    push(capabilities.signature_help, "signature help");
    push(capabilities.semantic_tokens, "semantic tokens");
    push(capabilities.code_lens, "code lens");
    push(capabilities.folding_ranges, "folding ranges");
    push(capabilities.document_links, "document links");
    push(capabilities.call_hierarchy, "call hierarchy");
    push(capabilities.type_hierarchy, "type hierarchy");
    push(capabilities.selection_ranges, "selection ranges");
    push(capabilities.pull_diagnostics, "pull diagnostics");
    push(capabilities.incremental_sync, "incremental sync");
    push(capabilities.workspace_folders, "workspace folders");
    push(capabilities.execute_command, "execute command");
    labels
}

pub use config::{LspConfiguration, resolve_lsp_configuration};
use protocol::*;
#[cfg(test)]
use python::PythonEnvironment;
pub use python::{detect_python_environments, resolve_python_environment};
use server::*;
use uri::normalize_windows_extended_path;
pub(crate) use uri::path_to_uri;
pub use uri::uri_to_path;
use uri::{canonical_uri, same_uri};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
mod events;
mod types;
#[cfg(test)]
mod tests;

pub use types::*;
use events::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LspStatus {
    NoServer,
    Connecting,
    Connected,
    Indexing,
    Warning,
    Error,
}

impl LspStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::NoServer => "LSP: no server",
            Self::Connecting => "LSP: connecting",
            Self::Connected => "LSP: connected",
            Self::Indexing => "LSP: indexing",
            Self::Warning => "LSP: warning",
            Self::Error => "LSP: error",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LanguageServerGuide {
    pub server: &'static str,
    pub install_command: Option<&'static str>,
}

pub fn language_server_guide(language: &str) -> Option<LanguageServerGuide> {
    let (_, _, server) = server_spec(language)?;
    Some(LanguageServerGuide {
        server,
        install_command: server::install_command(language),
    })
}

enum PendingRequest {
    Completion(u64, String, i32),
    Hover(u64),
    HoverDefinition(u64),
    Definition(String),
    Navigation(String, NavigationKind),
    DocumentHighlights(String, u64, i32),
    References(String, u64, i32),
    Rename(String, u64, i32),
    Format(String, u64, i32),
    OrganizeImports(String, u64, i32),
    QuickFix(String, u64, i32),
    InlayHints(String, u64, i32),
    CodeActionResolve(String, u64, i32),
    DocumentSymbols(String, u64, i32),
    WorkspaceSymbols(String, u64),
    SignatureHelp(String, u64),
    PullDiagnostics(String, u64, i32),
    SemanticTokens(String, u64, i32, ServerCapabilities),
    CodeLens(String, u64, i32),
    FoldingRanges(String, u64, i32),
    DocumentLinks(String, u64, i32),
    SelectionRanges(String, u64, i32),
    CallHierarchyPrepare(String, u64, i32),
    CallHierarchyIncoming(String, u64, i32),
    TypeHierarchyPrepare(String, u64, i32),
    TypeHierarchySupertypes(String, u64, i32),
    ExecuteCommand(String, u64, i32),
}

trait EventSink {
    fn send(&self, event: ClientEvent) -> Result<(), mpsc::SendError<ClientEvent>>;
}

#[cfg(test)]
impl EventSink for Sender<ClientEvent> {
    fn send(&self, event: ClientEvent) -> Result<(), mpsc::SendError<ClientEvent>> {
        Sender::send(self, event)
    }
}

#[derive(Clone)]
struct WakingEventSender {
    sender: Sender<ClientEvent>,
    context: Option<eframe::egui::Context>,
}

impl EventSink for WakingEventSender {
    fn send(&self, event: ClientEvent) -> Result<(), mpsc::SendError<ClientEvent>> {
        self.sender.send(event)?;
        if let Some(context) = &self.context {
            context.request_repaint();
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct WorkspaceDiagnosticEntry {
    path: Option<PathBuf>,
    items: Vec<Diagnostic>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionLspServer {
    pub language: String,
    pub program: String,
    pub args: Vec<String>,
    pub name: String,
    pub install_hint: String,
    pub file_extensions: Vec<String>,
}

#[derive(Clone)]
struct ActiveDocumentRequest {
    path: PathBuf,
    workspace_root: Option<PathBuf>,
    configuration: LspConfiguration,
}

struct PeerServer {
    name: String,
    program: PathBuf,
    args: Vec<String>,
    language_id: String,
    root: Option<PathBuf>,
    configuration: LspConfiguration,
    sender: Option<Sender<ClientCommand>>,
    receiver: Option<Receiver<ClientEvent>>,
    capabilities: ServerCapabilities,
    progress: Vec<ProgressState>,
    recovery_attempts: u8,
    state: LspStatus,
    status: String,
    last_error: Option<String>,
    last_server_log: Option<String>,
    open_request: Option<ActiveDocumentRequest>,
    active_diagnostics: Vec<Diagnostic>,
    workspace_diagnostics: HashMap<(Option<PathBuf>, String), WorkspaceDiagnosticEntry>,
}

pub struct LspClient {
    uri: Option<String>,
    active_source: Option<String>,
    root: Option<PathBuf>,
    server_program: Option<PathBuf>,
    server_name: Option<String>,
    extension_servers: Vec<ExtensionLspServer>,
    diagnostics_suppressed: bool,
    configuration: LspConfiguration,
    #[cfg(test)]
    server_override: Option<(PathBuf, &'static [&'static str], &'static str)>,
    open_request: Option<ActiveDocumentRequest>,
    capabilities: ServerCapabilities,
    progress: Vec<ProgressState>,
    trace: VecDeque<String>,
    server_logs: Vec<String>,
    recovery_attempts: u8,
    sender: Option<Sender<ClientCommand>>,
    receiver: Option<Receiver<ClientEvent>>,
    peers: Vec<PeerServer>,
    aggregate_capabilities: ServerCapabilities,
    merged_diagnostics: Vec<Diagnostic>,
    servers_dirty: bool,
    repaint_context: Option<eframe::egui::Context>,
    version: i32,
    document_versions: HashMap<String, i32>,
    completion_token: u64,
    completion_open: bool,
    completions: Vec<CompletionItem>,
    completion_prefix: String,
    diagnostics: Vec<Diagnostic>,
    extension_diagnostics: Option<(PathBuf, Vec<Diagnostic>)>,
    js_diagnostics: Vec<(PathBuf, Vec<Diagnostic>)>,
    workspace_diagnostics: HashMap<(Option<PathBuf>, String), WorkspaceDiagnosticEntry>,
    diagnostic_revision: u64,
    diagnostics_token: u64,
    hover: Option<String>,
    hover_token: u64,
    hover_definition: Option<Location>,
    signature_help: Option<SignatureHelp>,
    signature_token: u64,
    signature_active: bool,
    definition: Option<Location>,
    navigation: Option<(NavigationKind, Location)>,
    document_highlights_token: u64,
    document_highlights: Vec<DocumentHighlight>,
    references_token: u64,
    rename_token: u64,
    references: Option<Result<Vec<Location>, String>>,
    rename: Option<Result<Vec<DocumentEdit>, String>>,
    action_token: u64,
    format_result: Option<Result<Vec<DocumentEdit>, String>>,
    organize_imports_result: Option<Result<Vec<CodeAction>, String>>,
    inlay_token: u64,
    inlay_hints: Vec<InlayHint>,
    quick_fix_result: Option<Result<Vec<CodeAction>, String>>,
    code_action_resolved: Option<Result<Vec<DocumentEdit>, String>>,
    document_symbols_token: u64,
    workspace_symbols_token: u64,
    workspace_symbol_cache: HashMap<String, Vec<SymbolItem>>,
    workspace_symbol_query: String,
    document_symbols: Option<Result<Vec<SymbolItem>, String>>,
    workspace_symbols: Option<Result<Vec<SymbolItem>, String>>,
    semantic_tokens_token: u64,
    semantic_tokens: Vec<SemanticToken>,
    code_lens_token: u64,
    code_lenses: Vec<CodeLensItem>,
    folding_ranges_token: u64,
    folding_ranges: Vec<FoldingRangeItem>,
    document_links_token: u64,
    document_links: Vec<DocumentLinkItem>,
    selection_ranges_token: u64,
    selection_ranges: Vec<SelectionRangeItem>,
    call_hierarchy_token: u64,
    call_hierarchy_prepared: Option<Result<Vec<HierarchyItem>, String>>,
    call_hierarchy_incoming: Option<Result<Vec<HierarchyCall>, String>>,
    type_hierarchy_token: u64,
    type_hierarchy_prepared: Option<Result<Vec<HierarchyItem>, String>>,
    type_hierarchy_supertypes: Option<Result<Vec<HierarchyItem>, String>>,
    execute_command_token: u64,
    execute_command_result: Option<Result<(), String>>,
    last_error: Option<String>,
    last_server_log: Option<String>,
    pub state: LspStatus,
    pub status: String,
}
