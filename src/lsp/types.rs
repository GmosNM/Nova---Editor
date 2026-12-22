use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationKind {
    Declaration,
    Implementation,
    TypeDefinition,
}

impl NavigationKind {
    pub fn feature(self) -> &'static str {
        match self {
            Self::Declaration => "declaration",
            Self::Implementation => "implementation",
            Self::TypeDefinition => "type_definition",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Declaration => "Declaration",
            Self::Implementation => "Implementation",
            Self::TypeDefinition => "Type definition",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentHighlight {
    pub start: Position,
    pub end: Position,
    pub kind: u8,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub line: u32,
    pub end_line: u32,
    pub start: u32,
    pub end: u32,
    pub severity: u32,
    pub message: String,
    pub raw: Value,
}

impl Diagnostic {
    pub fn source(&self) -> Option<&str> {
        self.raw.get("source").and_then(Value::as_str)
    }

    pub fn code(&self) -> Option<String> {
        match self.raw.get("code") {
            Some(Value::String(code)) => Some(code.clone()),
            Some(Value::Number(code)) => Some(code.to_string()),
            _ => None,
        }
    }

    pub fn tags(&self) -> Vec<u32> {
        self.raw
            .get("tags")
            .and_then(Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(|tag| tag.as_u64())
                    .filter_map(|tag| u32::try_from(tag).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn is_unnecessary(&self) -> bool {
        self.tags().contains(&1)
    }

    pub fn is_deprecated(&self) -> bool {
        self.tags().contains(&2)
    }

    pub fn related_information(&self) -> Vec<RelatedDiagnostic> {
        self.raw
            .get("relatedInformation")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let uri = item.get("location")?.get("uri")?.as_str()?.to_owned();
                        let range = item.get("location")?.get("range")?;
                        let start = range.get("start")?;
                        let end = range.get("end")?;
                        Some(RelatedDiagnostic {
                            uri,
                            line: u32::try_from(start.get("line")?.as_u64()?).ok()?,
                            start: u32::try_from(start.get("character")?.as_u64()?).ok()?,
                            end_line: u32::try_from(end.get("line")?.as_u64()?).ok()?,
                            end: u32::try_from(end.get("character")?.as_u64()?).ok()?,
                            message: item.get("message")?.as_str()?.to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelatedDiagnostic {
    pub uri: String,
    pub line: u32,
    pub start: u32,
    pub end_line: u32,
    pub end: u32,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerCapabilities {
    pub completion: bool,
    pub hover: bool,
    pub definition: bool,
    pub declaration: bool,
    pub implementation: bool,
    pub type_definition: bool,
    pub document_highlights: bool,
    pub references: bool,
    pub rename: bool,
    pub document_symbols: bool,
    pub workspace_symbols: bool,
    pub code_action: bool,
    pub code_action_resolve: bool,
    pub formatting: bool,
    pub range_formatting: bool,
    pub on_type_formatting: bool,
    pub inlay_hints: bool,
    pub signature_help: bool,
    pub semantic_tokens: bool,
    pub code_lens: bool,
    pub folding_ranges: bool,
    pub document_links: bool,
    pub call_hierarchy: bool,
    pub type_hierarchy: bool,
    pub selection_ranges: bool,
    pub pull_diagnostics: bool,
    pub incremental_sync: bool,
    pub workspace_folders: bool,
    pub execute_command: bool,
    pub semantic_token_types: Vec<String>,
    pub semantic_token_modifiers: Vec<String>,
}

impl ServerCapabilities {
    pub fn supports(&self, feature: &str) -> bool {
        match feature {
            "completion" => self.completion,
            "hover" => self.hover,
            "definition" => self.definition,
            "declaration" => self.declaration,
            "implementation" => self.implementation,
            "type_definition" => self.type_definition,
            "document_highlights" => self.document_highlights,
            "references" => self.references,
            "rename" => self.rename,
            "document_symbols" => self.document_symbols,
            "workspace_symbols" => self.workspace_symbols,
            "code_action" => self.code_action,
            "code_action_resolve" => self.code_action_resolve,
            "formatting" => self.formatting,
            "range_formatting" => self.range_formatting,
            "on_type_formatting" => self.on_type_formatting,
            "inlay_hints" => self.inlay_hints,
            "signature_help" => self.signature_help,
            "semantic_tokens" => self.semantic_tokens,
            "code_lens" => self.code_lens,
            "folding_ranges" => self.folding_ranges,
            "document_links" => self.document_links,
            "call_hierarchy" => self.call_hierarchy,
            "type_hierarchy" => self.type_hierarchy,
            "selection_ranges" => self.selection_ranges,
            "pull_diagnostics" => self.pull_diagnostics,
            "incremental_sync" => self.incremental_sync,
            "workspace_folders" => self.workspace_folders,
            "execute_command" => self.execute_command,
            _ => false,
        }
    }

    pub fn enabled_feature_count(&self) -> usize {
        [
            self.completion,
            self.hover,
            self.definition,
            self.declaration,
            self.implementation,
            self.type_definition,
            self.document_highlights,
            self.references,
            self.rename,
            self.document_symbols,
            self.workspace_symbols,
            self.code_action,
            self.code_action_resolve,
            self.formatting,
            self.range_formatting,
            self.on_type_formatting,
            self.inlay_hints,
            self.signature_help,
            self.semantic_tokens,
            self.code_lens,
            self.folding_ranges,
            self.document_links,
            self.call_hierarchy,
            self.type_hierarchy,
            self.selection_ranges,
            self.pull_diagnostics,
            self.incremental_sync,
            self.workspace_folders,
            self.execute_command,
        ]
        .into_iter()
        .filter(|enabled| *enabled)
        .count()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticToken {
    pub line: u32,
    pub start: u32,
    pub length: u32,
    pub token_type: String,
    pub modifiers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CodeLensItem {
    pub line: u32,
    pub start: u32,
    pub end: u32,
    pub title: String,
    pub command: Option<(String, Vec<Value>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldingRangeItem {
    pub start_line: u32,
    pub end_line: u32,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DocumentLinkItem {
    pub start: Position,
    pub end: Position,
    pub target: Option<String>,
    pub tooltip: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HierarchyItem {
    pub name: String,
    pub kind: String,
    pub detail: String,
    pub uri: String,
    pub position: Position,
    pub raw: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HierarchyCall {
    pub item: HierarchyItem,
    pub from_ranges: Vec<TextEditRange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionRangeItem {
    pub start: Position,
    pub end: Position,
    pub depth: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressState {
    pub token: String,
    pub title: String,
    pub message: Option<String>,
    pub percentage: Option<u32>,
    pub cancellable: bool,
    pub done: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticCounts {
    pub errors: usize,
    pub warnings: usize,
    pub info: usize,
    pub hints: usize,
}

impl DiagnosticCounts {
    pub fn total(self) -> usize {
        self.errors
            .saturating_add(self.warnings)
            .saturating_add(self.info)
            .saturating_add(self.hints)
    }

    pub(super) fn add(&mut self, severity: u32) {
        match severity.clamp(1, 4) {
            1 => self.errors = self.errors.saturating_add(1),
            2 => self.warnings = self.warnings.saturating_add(1),
            3 => self.info = self.info.saturating_add(1),
            _ => self.hints = self.hints.saturating_add(1),
        }
    }

    pub(super) fn add_all(&mut self, diagnostics: &[Diagnostic]) {
        for diagnostic in diagnostics {
            self.add(diagnostic.severity);
        }
    }

    pub(super) fn add_counts(&mut self, other: Self) {
        self.errors = self.errors.saturating_add(other.errors);
        self.warnings = self.warnings.saturating_add(other.warnings);
        self.info = self.info.saturating_add(other.info);
        self.hints = self.hints.saturating_add(other.hints);
    }
}

#[derive(Clone, Debug)]
pub struct CompletionItem {
    pub label: String,
    pub insert_text: String,
    pub filter_text: Option<String>,
    pub edit: Option<TextEditRange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextEditRange {
    pub start: Position,
    pub end: Position,
}

#[derive(Clone, Debug)]
pub struct Location {
    pub uri: String,
    pub position: Position,
}

#[derive(Clone, Debug)]
pub struct DocumentEdit {
    pub uri: String,
    pub version: Option<i32>,
    pub edits: Vec<(TextEditRange, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayHint {
    pub line: u32,
    pub character: u32,
    pub label: String,
    pub kind: u32,
    pub padding_left: bool,
    pub padding_right: bool,
}

#[derive(Clone, Debug)]
pub struct CodeAction {
    pub title: String,
    pub kind: String,
    pub edits: Result<Vec<DocumentEdit>, String>,
    pub resolvable: bool,
    pub raw: Value,
}

#[derive(Clone, Debug)]
pub struct SymbolItem {
    pub name: String,
    pub detail: String,
    pub kind: String,
    pub container: String,
    pub location: Location,
    pub depth: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureHelp {
    pub label: String,
    pub active_range: Option<std::ops::Range<usize>>,
    pub documentation: Option<String>,
    pub parameter_documentation: Option<String>,
    pub active_signature: usize,
    pub signature_count: usize,
}
