use super::*;

#[derive(Clone, Copy)]
pub(super) struct ServerCommand {
    pub(super) program: &'static str,
    pub(super) args: &'static [&'static str],
}

#[derive(Clone)]
pub(super) enum ClientCommand {
    Change {
        version: i32,
        text: String,
    },
    SwitchDocument {
        uri: String,
        language_id: String,
        version: i32,
        text: String,
    },
    Save,
    CancelAll,
    PullDiagnostics {
        token: u64,
        version: i32,
    },
    Completion {
        token: u64,
        uri: String,
        version: i32,
        position: Position,
    },
    Hover {
        token: u64,
        position: Position,
    },
    HoverDefinition {
        token: u64,
        position: Position,
    },
    Definition(Position),
    Navigation {
        kind: NavigationKind,
        position: Position,
    },
    DocumentHighlights {
        token: u64,
        version: i32,
        position: Position,
    },
    References {
        token: u64,
        version: i32,
        position: Position,
    },
    Rename {
        token: u64,
        version: i32,
        position: Position,
        new_name: String,
    },
    Format {
        token: u64,
        version: i32,
        tab_size: u32,
    },
    FormatRange {
        token: u64,
        version: i32,
        tab_size: u32,
        start: Position,
        end: Position,
    },
    FormatOnType {
        token: u64,
        version: i32,
        tab_size: u32,
        position: Position,
        character: String,
    },
    OrganizeImports {
        token: u64,
        version: i32,
        start: Position,
        end: Position,
    },
    SourceAction {
        token: u64,
        version: i32,
        kind: String,
        start: Position,
        end: Position,
        diagnostics: Vec<Diagnostic>,
    },
    CodeActionsAt {
        token: u64,
        version: i32,
        position: Position,
        diagnostics: Vec<Diagnostic>,
        only: Option<String>,
    },
    InlayHints {
        token: u64,
        version: i32,
        end_line: u32,
    },
    ResolveCodeAction {
        token: u64,
        version: i32,
        action: Value,
    },
    DocumentSymbols {
        token: u64,
        version: i32,
    },
    WorkspaceSymbols {
        token: u64,
        query: String,
    },
    SignatureHelp {
        token: u64,
        position: Position,
    },
    SemanticTokens {
        token: u64,
        version: i32,
    },
    CodeLens {
        token: u64,
        version: i32,
    },
    FoldingRanges {
        token: u64,
        version: i32,
    },
    DocumentLinks {
        token: u64,
        version: i32,
    },
    SelectionRanges {
        token: u64,
        version: i32,
        positions: Vec<Position>,
    },
    CallHierarchyPrepare {
        token: u64,
        version: i32,
        position: Position,
    },
    CallHierarchyIncoming {
        token: u64,
        version: i32,
        item: Value,
    },
    TypeHierarchyPrepare {
        token: u64,
        version: i32,
        position: Position,
    },
    TypeHierarchySupertypes {
        token: u64,
        version: i32,
        item: Value,
    },
    #[allow(dead_code)]
    ExecuteCommand {
        token: u64,
        version: i32,
        command: String,
        arguments: Vec<Value>,
    },
    Shutdown,
}

pub(super) enum ClientEvent {
    Ready(String),
    Log(String),
    Trace(String),
    Capabilities(ServerCapabilities),
    Progress {
        token: String,
        kind: Option<String>,
        title: Option<String>,
        message: Option<String>,
        percentage: Option<u32>,
        cancellable: Option<bool>,
        done: bool,
    },
    ServerStatus {
        health: String,
        quiescent: bool,
        message: Option<String>,
    },
    Diagnostics {
        uri: String,
        version: Option<i32>,
        items: Vec<Diagnostic>,
    },
    PulledDiagnostics {
        uri: String,
        token: u64,
        version: i32,
        items: Vec<Diagnostic>,
    },
    Completions {
        token: u64,
        uri: String,
        version: i32,
        items: Vec<CompletionItem>,
    },
    Hover {
        token: u64,
        contents: Option<String>,
    },
    HoverDefinition {
        token: u64,
        location: Option<Location>,
    },
    Definition {
        uri: String,
        location: Option<Location>,
    },
    Navigation {
        uri: String,
        kind: NavigationKind,
        location: Option<Location>,
    },
    DocumentHighlights {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<DocumentHighlight>, String>,
    },
    References {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<Location>, String>,
    },
    Rename {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<DocumentEdit>, String>,
    },
    Format {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<DocumentEdit>, String>,
    },
    OrganizeImports {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<CodeAction>, String>,
    },
    InlayHints {
        uri: String,
        token: u64,
        version: i32,
        items: Vec<InlayHint>,
    },
    QuickFix {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<CodeAction>, String>,
    },
    CodeActionResolved {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<DocumentEdit>, String>,
    },
    DocumentSymbols {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<SymbolItem>, String>,
    },
    WorkspaceSymbols {
        uri: String,
        token: u64,
        result: Result<Vec<SymbolItem>, String>,
    },
    SignatureHelp {
        uri: String,
        token: u64,
        contents: Option<SignatureHelp>,
    },
    SemanticTokens {
        uri: String,
        token: u64,
        version: i32,
        items: Vec<SemanticToken>,
    },
    CodeLens {
        uri: String,
        token: u64,
        version: i32,
        items: Vec<CodeLensItem>,
    },
    FoldingRanges {
        uri: String,
        token: u64,
        version: i32,
        items: Vec<FoldingRangeItem>,
    },
    DocumentLinks {
        uri: String,
        token: u64,
        version: i32,
        items: Vec<DocumentLinkItem>,
    },
    SelectionRanges {
        uri: String,
        token: u64,
        version: i32,
        items: Vec<SelectionRangeItem>,
    },
    CallHierarchyPrepared {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<HierarchyItem>, String>,
    },
    CallHierarchyIncoming {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<HierarchyCall>, String>,
    },
    TypeHierarchyPrepared {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<HierarchyItem>, String>,
    },
    TypeHierarchySupertypes {
        uri: String,
        token: u64,
        version: i32,
        result: Result<Vec<HierarchyItem>, String>,
    },
    ExecuteCommand {
        uri: String,
        token: u64,
        version: i32,
        result: Result<(), String>,
    },
    Error(String),
}
