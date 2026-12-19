pub mod assist;
pub mod context;
pub mod index;
pub mod patch;
pub mod provider;
pub mod safety;
pub mod threads;

pub use context::{
    ContextAttachment, ContextBundle, ContextKind, ContextManager, RedactionPreview,
    attachment_for_diagnostics, attachment_for_file, attachment_for_folder,
    attachment_for_git_diff, attachment_for_symbol, attachment_for_terminal_selection,
    attachment_for_test_failures, build_context, redaction_preview,
};
pub use assist::{proposal_preview_text, staged_diff};
pub use index::{AiIndex, AiIndexState, IndexOptions, IndexStats, IndexStatus, RetrievalHit};
pub use patch::{AiApplyHistory, ApplyTransaction, FilePatchProposal, PatchHunk, apply_proposal_set};
pub use provider::{
    CancelFlag, ProviderError, ProviderErrorKind, ProviderEvent, ProviderRequest,
    ProviderResponse, TokenUsage, check_privacy, complete, is_local_endpoint,
};
pub use safety::{
    AuditEntry, CommandRisk, CommandSuggestion, SecretFinding, SecretScan, append_audit,
    classify_command, command_suggestion, log_action, read_audit, redact_secrets,
    untrusted_block, untrusted_data_rules, validate_write_path,
};
pub use threads::{
    AiMemory, AiThread, AiThreadStore, AiThreadSummary, export_thread_markdown, threads_path,
};
