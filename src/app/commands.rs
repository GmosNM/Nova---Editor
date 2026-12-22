use super::*;
use super::editing_tools::CaseTransform;
use super::snippets::SnippetTemplate;

#[derive(Clone)]
pub(super) enum PaletteCommand {
    Builtin(Action),
    ExtensionCommand {
        extension_id: String,
        command: String,
    },
    ExtensionSnippet {
        extension_id: String,
        body: String,
    },
}

#[derive(Default)]
pub(super) struct CommandPalette {
    pub open: bool,
    pub(super) query: String,
    index: usize,
    focus: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    CommandPalette,
    CloseTab,
    NextTab,
    PreviousTab,
    Undo,
    Redo,
    Completion,
    Hover,
    SignatureHelp,
    ToggleWrap,
    OpenFile,
    OpenWorkspace,
    AddWorkspaceFolder,
    QuickOpen,
    FindFiles,
    Find,
    Save,
    SaveAs,
    NewTab,
    Goto,
    Recent,
    Diagnostics,
    Git,
    GitWorkbench,
    Run,
    Test,
    TaskCenter,
    RunTask,
    RerunLastTask,
    StopTask,
    TaskHistory,
    TerminalManager,
    TerminalDiagnostics,
    Settings,
    Terminal,
    Format,
    FormatSelection,
    FixAll,
    RefactorExtract,
    OrganizeImports,
    AutoImport,
    QuickFix,
    Rename,
    References,
    Definition,
    Declaration,
    Implementation,
    TypeDefinition,
    DocumentSymbols,
    WorkspaceSymbols,
    DuplicateLine,
    MoveLineUp,
    MoveLineDown,
    ToggleComment,
    Welcome,
    SplitEditor,
    AiChat,
    AiCancel,
    AiUndoApply,
    AiNewThread,
    AiReindex,
    AiInlineExplain,
    AiInlineFixDiagnostic,
    AiInlineTests,
    AiInlineDocument,
    AiInlineRefactor,
    AiToggleGhostCompletion,
    AiCommitMessage,
    AiTools,
    AiAttachCurrentFile,
    AiAttachDiagnostics,
    AiAttachGitDiff,
    AiAttachTestFailures,
    ExpandSelection,
    ShrinkSelection,
    AddNextOccurrence,
    SelectAllOccurrences,
    TransformCase(CaseTransform),
    SortLinesAscending,
    SortLinesDescending,
    DeduplicateLines,
    TrimTrailingWhitespace,
    TrimWhitespace,
    JoinLines,
    SplitLines,
    ConvertIndentToSpaces,
    ConvertIndentToTabs,
    LineEndingLf,
    LineEndingCrLf,
    LineEndingCr,
    Encoding(TextEncoding),
    ToggleBlockComment,
    InsertSnippet(SnippetTemplate),
    SurroundSelection,
    JumpMatchingBracket,
    CycleWhitespaceRendering,
    ToggleLineEndingMarkers,
    ToggleRainbowBrackets,
    ToggleCurrentScopeHighlight,
    LocalHistory,
    ReloadFromDisk,
    PasteImage,
    ImportSettings,
    ExportSettings,
    SearchEditor,
    SearchInSelection,
    SearchOpenEditors,
    ToggleOutline,
    ToggleBookmarks,
    ToggleBookmark,
    NextBookmark,
    PreviousBookmark,
    SetLandmark,
    ClearLandmarks,
    ReopenClosedTab,
    PinTab,
    CloseOtherTabs,
    CloseTabsRight,
    CloseSavedTabs,
    CycleTabGroup,
    MoveTabLeft,
    MoveTabRight,
    OpenWorkspaceFile,
    SaveWorkspaceFile,
    WorkspaceSwitcher,
    NextWorkspaceTab,
    PreviousWorkspaceTab,
    WorkspaceHealth,
    NewProjectTemplate,
    TrustWorkspace,
    ToggleWorkspaceTrust,
    NewWindow,
    LayoutSingle,
    LayoutVertical,
    LayoutHorizontal,
    ToggleSplitOrientation,
    ToggleSplitMinimize,
    ToggleSplitMaximize,
    RevealActiveInExplorer,
    ToggleExplorerFollowCursor,
    ToggleExplorerHiddenFiles,
    UndoWorkspaceReplace,
    RebuildIndex,
    RefreshIndex,
    CancelIndexRefresh,
    ClearIndexCache,
    IndexStatus,
    NextProblem,
    PreviousProblem,
    CopyDiagnostic,
    ClearDiagnostics,
    LanguageStatus,
    CallHierarchy,
    TypeHierarchy,
    RestartLanguageServer,
    OpenDocumentLink,
    RunCodeLens,
    DebugToggleSidebar,
    DebugStartContinue,
    DebugPause,
    DebugStop,
    DebugRestart,
    DebugStepOver,
    DebugStepInto,
    DebugStepOut,
    DebugRunToCursor,
    DebugToggleBreakpoint,
    DebugEditBreakpoint,
    DebugBreakpoints,
    TestExplorer,
    TestRunAll,
    TestRerunFailed,
    TestRunFile,
    TestDebug,
    TestToggleWatch,
    TestToggleCoverage,
    TestExportJunit,
    TestNextUncovered,
    Extensions,
    LayoutPreset(settings::LayoutPreset),
    ToggleCompactMode,
    CycleNavigationStyle,
    CycleTitleBarStyle,
    CycleIconStyle,
    CopyDiagnostics,
    ExportDiagnostics,
    CheckUpdates,
    RestartUpdate,
    RegisterShell,
    UnregisterShell,
}

#[derive(Clone, Copy)]
pub(super) struct CommandDef {
    pub id: &'static str,
    pub label: &'static str,
    pub default_shortcut: &'static str,
    pub scope: settings::CommandScope,
    pub action: Action,
}

pub(super) fn command_definitions() -> Vec<CommandDef> {
    use settings::CommandScope::{Editor, Global};
    let mut defs = vec![
        CommandDef { id: "command_palette", label: "Command palette", default_shortcut: "Ctrl+Shift+P", scope: Global, action: Action::CommandPalette },
        CommandDef { id: "close_tab", label: "File: Close tab", default_shortcut: "Ctrl+W", scope: Global, action: Action::CloseTab },
        CommandDef { id: "next_tab", label: "File: Next tab", default_shortcut: "Ctrl+Tab", scope: Global, action: Action::NextTab },
        CommandDef { id: "previous_tab", label: "File: Previous tab", default_shortcut: "Ctrl+Shift+Tab", scope: Global, action: Action::PreviousTab },
        CommandDef { id: "undo", label: "Edit: Undo", default_shortcut: "Ctrl+Z", scope: Editor, action: Action::Undo },
        CommandDef { id: "redo", label: "Edit: Redo", default_shortcut: "Ctrl+Y", scope: Editor, action: Action::Redo },
        CommandDef { id: "completion", label: "Language: Trigger completion", default_shortcut: "Ctrl+Space", scope: Editor, action: Action::Completion },
        CommandDef { id: "hover", label: "Language: Show hover", default_shortcut: "Ctrl+K", scope: Editor, action: Action::Hover },
        CommandDef { id: "signature_help", label: "Language: Signature help", default_shortcut: "Ctrl+Shift+Space", scope: Editor, action: Action::SignatureHelp },
        CommandDef { id: "toggle_wrap", label: "View: Toggle word wrap", default_shortcut: "Alt+Z", scope: Editor, action: Action::ToggleWrap },
        CommandDef { id: "open_file", label: "File: Open file", default_shortcut: "Ctrl+O", scope: Global, action: Action::OpenFile },
        CommandDef { id: "open_workspace", label: "Workspace: Open folder", default_shortcut: "Ctrl+Shift+O", scope: Global, action: Action::OpenWorkspace },
        CommandDef { id: "add_workspace_folder", label: "Workspace: Add folder to workspace", default_shortcut: "", scope: Global, action: Action::AddWorkspaceFolder },
        CommandDef { id: "quick_open", label: "File: Quick open", default_shortcut: "Ctrl+P", scope: Global, action: Action::QuickOpen },
        CommandDef { id: "find_in_files", label: "Search: Find and replace in files", default_shortcut: "Ctrl+Shift+F", scope: Global, action: Action::FindFiles },
        CommandDef { id: "search", label: "Search: Find and replace in current file", default_shortcut: "Ctrl+F", scope: Editor, action: Action::Find },
        CommandDef { id: "save", label: "File: Save", default_shortcut: "Ctrl+S", scope: Global, action: Action::Save },
        CommandDef { id: "save_as", label: "File: Save As", default_shortcut: "Ctrl+Shift+S", scope: Global, action: Action::SaveAs },
        CommandDef { id: "new_tab", label: "File: New tab", default_shortcut: "Ctrl+N", scope: Global, action: Action::NewTab },
        CommandDef { id: "goto_line", label: "Go to line", default_shortcut: "Ctrl+G", scope: Global, action: Action::Goto },
        CommandDef { id: "recent", label: "File: Recent files and workspaces", default_shortcut: "", scope: Global, action: Action::Recent },
        CommandDef { id: "diagnostics", label: "View: Problems (Workspace diagnostics)", default_shortcut: "", scope: Global, action: Action::Diagnostics },
        CommandDef { id: "git", label: "Git: Status, diff and stage", default_shortcut: "", scope: Global, action: Action::Git },
        CommandDef { id: "git_workbench", label: "Git: Open workbench (sync, conflicts, history, branches, stash, worktrees)", default_shortcut: "", scope: Global, action: Action::GitWorkbench },
        CommandDef { id: "project_run", label: "Project: Run", default_shortcut: "Ctrl+Shift+R", scope: Global, action: Action::Run },
        CommandDef { id: "project_test", label: "Project: Test", default_shortcut: "Ctrl+Shift+T", scope: Global, action: Action::Test },
        CommandDef { id: "task_center", label: "Tasks: Open Task Center", default_shortcut: "", scope: Global, action: Action::TaskCenter },
        CommandDef { id: "task_run", label: "Tasks: Run Task", default_shortcut: "Ctrl+Shift+B", scope: Global, action: Action::RunTask },
        CommandDef { id: "task_rerun_last", label: "Tasks: Rerun Last Task", default_shortcut: "", scope: Global, action: Action::RerunLastTask },
        CommandDef { id: "task_stop", label: "Tasks: Stop Running Tasks", default_shortcut: "", scope: Global, action: Action::StopTask },
        CommandDef { id: "task_history", label: "Tasks: Show History", default_shortcut: "", scope: Global, action: Action::TaskHistory },
        CommandDef { id: "settings", label: "Editor: Settings", default_shortcut: "", scope: Global, action: Action::Settings },
        CommandDef { id: "terminal", label: "Terminal: Toggle", default_shortcut: "Ctrl+`", scope: Global, action: Action::Terminal },
        CommandDef { id: "terminal_manager", label: "Terminal: Manage Profiles and Sessions", default_shortcut: "", scope: Global, action: Action::TerminalManager },
        CommandDef { id: "terminal_diagnostics", label: "Terminal: Environment Diagnostics", default_shortcut: "", scope: Global, action: Action::TerminalDiagnostics },
        CommandDef { id: "format_document", label: "Language: Format document", default_shortcut: "Alt+Shift+F", scope: Editor, action: Action::Format },
        CommandDef { id: "format_selection", label: "Language: Format selection", default_shortcut: "", scope: Editor, action: Action::FormatSelection },
        CommandDef { id: "fix_all", label: "Language: Fix all (source action)", default_shortcut: "", scope: Editor, action: Action::FixAll },
        CommandDef { id: "refactor_extract", label: "Language: Refactor extract (source action)", default_shortcut: "", scope: Editor, action: Action::RefactorExtract },
        CommandDef { id: "organize_imports", label: "Language: Organize imports", default_shortcut: "", scope: Editor, action: Action::OrganizeImports },
        CommandDef { id: "auto_import", label: "Language: Auto import (quick fixes)", default_shortcut: "", scope: Editor, action: Action::AutoImport },
        CommandDef { id: "quick_fix", label: "Language: Quick fix", default_shortcut: "Ctrl+.", scope: Editor, action: Action::QuickFix },
        CommandDef { id: "rename_symbol", label: "Language: Rename symbol", default_shortcut: "F2", scope: Editor, action: Action::Rename },
        CommandDef { id: "find_references", label: "Language: Find references", default_shortcut: "Shift+F12", scope: Editor, action: Action::References },
        CommandDef { id: "definition", label: "Language: Go to definition", default_shortcut: "F12", scope: Editor, action: Action::Definition },
        CommandDef { id: "declaration", label: "Language: Go to declaration", default_shortcut: "", scope: Editor, action: Action::Declaration },
        CommandDef { id: "implementation", label: "Language: Go to implementation", default_shortcut: "", scope: Editor, action: Action::Implementation },
        CommandDef { id: "type_definition", label: "Language: Go to type definition", default_shortcut: "", scope: Editor, action: Action::TypeDefinition },
        CommandDef { id: "document_symbols", label: "Language: Document symbols", default_shortcut: "Ctrl+Shift+M", scope: Editor, action: Action::DocumentSymbols },
        CommandDef { id: "workspace_symbols", label: "Language: Workspace symbols", default_shortcut: "Ctrl+T", scope: Global, action: Action::WorkspaceSymbols },
        CommandDef { id: "duplicate_line", label: "Editor: Duplicate line", default_shortcut: "Ctrl+Shift+D", scope: Editor, action: Action::DuplicateLine },
        CommandDef { id: "move_line_up", label: "Editor: Move line up", default_shortcut: "Alt+ArrowUp", scope: Editor, action: Action::MoveLineUp },
        CommandDef { id: "move_line_down", label: "Editor: Move line down", default_shortcut: "Alt+ArrowDown", scope: Editor, action: Action::MoveLineDown },
        CommandDef { id: "toggle_comment", label: "Editor: Toggle comment", default_shortcut: "Ctrl+/", scope: Editor, action: Action::ToggleComment },
        CommandDef { id: "toggle_block_comment", label: "Editor: Toggle block comment", default_shortcut: "Shift+Alt+A", scope: Editor, action: Action::ToggleBlockComment },
        CommandDef { id: "welcome", label: "Help: Welcome and shortcuts", default_shortcut: "", scope: Global, action: Action::Welcome },
        CommandDef { id: "split_editor", label: "Editor: Toggle split", default_shortcut: "Ctrl+\\", scope: Global, action: Action::SplitEditor },
        CommandDef { id: "ai_chat", label: "AI: Toggle chat", default_shortcut: "", scope: Global, action: Action::AiChat },
        CommandDef { id: "ai_cancel", label: "AI: Cancel current request", default_shortcut: "", scope: Global, action: Action::AiCancel },
        CommandDef { id: "ai_undo_apply", label: "AI: Undo last applied edit transaction", default_shortcut: "", scope: Global, action: Action::AiUndoApply },
        CommandDef { id: "ai_new_thread", label: "AI: New conversation thread", default_shortcut: "", scope: Global, action: Action::AiNewThread },
        CommandDef { id: "ai_reindex", label: "AI: Reindex workspace for retrieval", default_shortcut: "", scope: Global, action: Action::AiReindex },
        CommandDef { id: "ai_inline_explain", label: "AI: Explain selection", default_shortcut: "", scope: Editor, action: Action::AiInlineExplain },
        CommandDef { id: "ai_inline_fix_diagnostic", label: "AI: Fix diagnostic at cursor", default_shortcut: "", scope: Editor, action: Action::AiInlineFixDiagnostic },
        CommandDef { id: "ai_inline_tests", label: "AI: Generate tests", default_shortcut: "", scope: Editor, action: Action::AiInlineTests },
        CommandDef { id: "ai_inline_document", label: "AI: Document symbol", default_shortcut: "", scope: Editor, action: Action::AiInlineDocument },
        CommandDef { id: "ai_inline_refactor", label: "AI: Refactor selection", default_shortcut: "", scope: Editor, action: Action::AiInlineRefactor },
        CommandDef { id: "ai_toggle_ghost", label: "AI: Toggle inline ghost completion", default_shortcut: "", scope: Global, action: Action::AiToggleGhostCompletion },
        CommandDef { id: "ai_commit_message", label: "AI: Generate commit message from staged diff", default_shortcut: "", scope: Global, action: Action::AiCommitMessage },
        CommandDef { id: "ai_tools", label: "AI: Open tools (commit message, replace, terminal)", default_shortcut: "", scope: Global, action: Action::AiTools },
        CommandDef { id: "ai_attach_file", label: "AI: Attach current file to context", default_shortcut: "", scope: Editor, action: Action::AiAttachCurrentFile },
        CommandDef { id: "ai_attach_diagnostics", label: "AI: Attach diagnostics to context", default_shortcut: "", scope: Global, action: Action::AiAttachDiagnostics },
        CommandDef { id: "ai_attach_git_diff", label: "AI: Attach working Git diff to context", default_shortcut: "", scope: Global, action: Action::AiAttachGitDiff },
        CommandDef { id: "ai_attach_test_failures", label: "AI: Attach test failures to context", default_shortcut: "", scope: Global, action: Action::AiAttachTestFailures },
        CommandDef { id: "expand_selection", label: "Selection: Expand selection", default_shortcut: "Shift+Alt+Right", scope: Editor, action: Action::ExpandSelection },
        CommandDef { id: "shrink_selection", label: "Selection: Shrink selection", default_shortcut: "Shift+Alt+Left", scope: Editor, action: Action::ShrinkSelection },
        CommandDef { id: "add_next_occurrence", label: "Selection: Add next occurrence", default_shortcut: "Ctrl+D", scope: Editor, action: Action::AddNextOccurrence },
        CommandDef { id: "select_all_occurrences", label: "Selection: Select all occurrences", default_shortcut: "Ctrl+Shift+L", scope: Editor, action: Action::SelectAllOccurrences },
        CommandDef { id: "surround_selection", label: "Editor: Surround selection", default_shortcut: "Shift+Alt+S", scope: Editor, action: Action::SurroundSelection },
        CommandDef { id: "jump_matching_bracket", label: "Editor: Jump to matching bracket", default_shortcut: "Alt+B", scope: Editor, action: Action::JumpMatchingBracket },
        CommandDef { id: "cycle_whitespace_rendering", label: "View: Cycle visible whitespace", default_shortcut: "", scope: Global, action: Action::CycleWhitespaceRendering },
        CommandDef { id: "toggle_line_ending_markers", label: "View: Toggle line-ending markers", default_shortcut: "", scope: Global, action: Action::ToggleLineEndingMarkers },
        CommandDef { id: "toggle_rainbow_brackets", label: "View: Toggle rainbow brackets", default_shortcut: "", scope: Global, action: Action::ToggleRainbowBrackets },
        CommandDef { id: "toggle_current_scope", label: "View: Toggle current-scope highlight", default_shortcut: "", scope: Global, action: Action::ToggleCurrentScopeHighlight },
        CommandDef { id: "sort_lines_ascending", label: "Lines: Sort ascending", default_shortcut: "", scope: Editor, action: Action::SortLinesAscending },
        CommandDef { id: "sort_lines_descending", label: "Lines: Sort descending", default_shortcut: "", scope: Editor, action: Action::SortLinesDescending },
        CommandDef { id: "deduplicate_lines", label: "Lines: Remove duplicate lines", default_shortcut: "", scope: Editor, action: Action::DeduplicateLines },
        CommandDef { id: "trim_trailing_whitespace", label: "Lines: Trim trailing whitespace", default_shortcut: "", scope: Editor, action: Action::TrimTrailingWhitespace },
        CommandDef { id: "trim_whitespace", label: "Lines: Trim leading and trailing whitespace", default_shortcut: "", scope: Editor, action: Action::TrimWhitespace },
        CommandDef { id: "join_lines", label: "Lines: Join lines", default_shortcut: "", scope: Editor, action: Action::JoinLines },
        CommandDef { id: "split_lines", label: "Lines: Split lines at commas or semicolons", default_shortcut: "", scope: Editor, action: Action::SplitLines },
        CommandDef { id: "indent_to_spaces", label: "Indentation: Convert to spaces", default_shortcut: "", scope: Editor, action: Action::ConvertIndentToSpaces },
        CommandDef { id: "indent_to_tabs", label: "Indentation: Convert to tabs", default_shortcut: "", scope: Editor, action: Action::ConvertIndentToTabs },
        CommandDef { id: "line_ending_lf", label: "Line endings: Convert to LF", default_shortcut: "", scope: Editor, action: Action::LineEndingLf },
        CommandDef { id: "line_ending_crlf", label: "Line endings: Convert to CRLF", default_shortcut: "", scope: Editor, action: Action::LineEndingCrLf },
        CommandDef { id: "line_ending_cr", label: "Line endings: Convert to CR", default_shortcut: "", scope: Editor, action: Action::LineEndingCr },
        CommandDef { id: "encoding_utf8", label: "Encoding: Convert to UTF-8", default_shortcut: "", scope: Editor, action: Action::Encoding(TextEncoding::Utf8) },
        CommandDef { id: "encoding_utf8_bom", label: "Encoding: Convert to UTF-8 with BOM", default_shortcut: "", scope: Editor, action: Action::Encoding(TextEncoding::Utf8Bom) },
        CommandDef { id: "encoding_utf16le", label: "Encoding: Convert to UTF-16 LE", default_shortcut: "", scope: Editor, action: Action::Encoding(TextEncoding::Utf16Le) },
        CommandDef { id: "encoding_utf16be", label: "Encoding: Convert to UTF-16 BE", default_shortcut: "", scope: Editor, action: Action::Encoding(TextEncoding::Utf16Be) },
        CommandDef { id: "encoding_latin1", label: "Encoding: Convert to ISO-8859-1", default_shortcut: "", scope: Editor, action: Action::Encoding(TextEncoding::Latin1) },
        CommandDef { id: "local_history", label: "File: Local history and backups", default_shortcut: "", scope: Global, action: Action::LocalHistory },
        CommandDef { id: "reload_from_disk", label: "File: Reload from disk", default_shortcut: "", scope: Global, action: Action::ReloadFromDisk },
        CommandDef { id: "paste_image", label: "Editor: Paste image from clipboard", default_shortcut: "", scope: Editor, action: Action::PasteImage },
        CommandDef { id: "import_settings", label: "Settings: Import from JSON", default_shortcut: "", scope: Global, action: Action::ImportSettings },
        CommandDef { id: "export_settings", label: "Settings: Export to JSON", default_shortcut: "", scope: Global, action: Action::ExportSettings },
        CommandDef { id: "search_editor", label: "Search: Open Search Editor", default_shortcut: "Ctrl+Shift+H", scope: Global, action: Action::SearchEditor },
        CommandDef { id: "search_in_selection", label: "Search: Search Editor in selection", default_shortcut: "", scope: Editor, action: Action::SearchInSelection },
        CommandDef { id: "search_open_editors", label: "Search: Search Editor in open editors", default_shortcut: "", scope: Global, action: Action::SearchOpenEditors },
        CommandDef { id: "toggle_outline", label: "View: Toggle Outline", default_shortcut: "", scope: Global, action: Action::ToggleOutline },
        CommandDef { id: "toggle_bookmarks", label: "View: Toggle Bookmarks panel", default_shortcut: "", scope: Global, action: Action::ToggleBookmarks },
        CommandDef { id: "toggle_bookmark", label: "Bookmarks: Toggle bookmark at cursor", default_shortcut: "F9", scope: Editor, action: Action::ToggleBookmark },
        CommandDef { id: "next_bookmark", label: "Bookmarks: Jump to next bookmark", default_shortcut: "F10", scope: Global, action: Action::NextBookmark },
        CommandDef { id: "previous_bookmark", label: "Bookmarks: Jump to previous bookmark", default_shortcut: "Shift+F10", scope: Global, action: Action::PreviousBookmark },
        CommandDef { id: "set_landmark", label: "Bookmarks: Set temporary landmark", default_shortcut: "", scope: Editor, action: Action::SetLandmark },
        CommandDef { id: "clear_landmarks", label: "Bookmarks: Clear temporary landmarks", default_shortcut: "", scope: Global, action: Action::ClearLandmarks },
        CommandDef { id: "reopen_closed_tab", label: "File: Reopen closed tab", default_shortcut: "Ctrl+Shift+U", scope: Global, action: Action::ReopenClosedTab },
        CommandDef { id: "pin_tab", label: "View: Pin/unpin active tab", default_shortcut: "", scope: Global, action: Action::PinTab },
        CommandDef { id: "close_other_tabs", label: "File: Close other tabs", default_shortcut: "", scope: Global, action: Action::CloseOtherTabs },
        CommandDef { id: "close_tabs_right", label: "File: Close tabs to the right", default_shortcut: "", scope: Global, action: Action::CloseTabsRight },
        CommandDef { id: "close_saved_tabs", label: "File: Close saved tabs", default_shortcut: "", scope: Global, action: Action::CloseSavedTabs },
        CommandDef { id: "cycle_tab_group", label: "View: Cycle tab group", default_shortcut: "", scope: Global, action: Action::CycleTabGroup },
        CommandDef { id: "move_tab_left", label: "View: Move tab left", default_shortcut: "", scope: Global, action: Action::MoveTabLeft },
        CommandDef { id: "move_tab_right", label: "View: Move tab right", default_shortcut: "", scope: Global, action: Action::MoveTabRight },
        CommandDef { id: "open_workspace_file", label: "Workspace: Open workspace file", default_shortcut: "", scope: Global, action: Action::OpenWorkspaceFile },
        CommandDef { id: "save_workspace_file", label: "Workspace: Save workspace file", default_shortcut: "", scope: Global, action: Action::SaveWorkspaceFile },
        CommandDef { id: "workspace_switcher", label: "Workspace: Show workspace switcher", default_shortcut: "", scope: Global, action: Action::WorkspaceSwitcher },
        CommandDef { id: "next_workspace_tab", label: "Workspace: Next workspace tab", default_shortcut: "", scope: Global, action: Action::NextWorkspaceTab },
        CommandDef { id: "previous_workspace_tab", label: "Workspace: Previous workspace tab", default_shortcut: "", scope: Global, action: Action::PreviousWorkspaceTab },
        CommandDef { id: "workspace_health", label: "Workspace: Run health check", default_shortcut: "", scope: Global, action: Action::WorkspaceHealth },
        CommandDef { id: "new_project_template", label: "Workspace: New project from template", default_shortcut: "", scope: Global, action: Action::NewProjectTemplate },
        CommandDef { id: "trust_workspace", label: "Workspace: Manage trust prompt", default_shortcut: "", scope: Global, action: Action::TrustWorkspace },
        CommandDef { id: "toggle_workspace_trust", label: "Workspace: Revoke trust", default_shortcut: "", scope: Global, action: Action::ToggleWorkspaceTrust },
        CommandDef { id: "new_window", label: "File: New window", default_shortcut: "", scope: Global, action: Action::NewWindow },
        CommandDef { id: "layout_single", label: "View: Layout single editor", default_shortcut: "", scope: Global, action: Action::LayoutSingle },
        CommandDef { id: "layout_vertical", label: "View: Layout side-by-side", default_shortcut: "", scope: Global, action: Action::LayoutVertical },
        CommandDef { id: "layout_horizontal", label: "View: Layout stacked", default_shortcut: "", scope: Global, action: Action::LayoutHorizontal },
        CommandDef { id: "toggle_split_orientation", label: "View: Toggle split orientation", default_shortcut: "", scope: Global, action: Action::ToggleSplitOrientation },
        CommandDef { id: "toggle_split_minimize", label: "View: Minimize/restore active split pane", default_shortcut: "", scope: Global, action: Action::ToggleSplitMinimize },
        CommandDef { id: "toggle_split_maximize", label: "View: Maximize/restore active split pane", default_shortcut: "", scope: Global, action: Action::ToggleSplitMaximize },
        CommandDef { id: "reveal_active_in_explorer", label: "Explorer: Reveal active file", default_shortcut: "", scope: Global, action: Action::RevealActiveInExplorer },
        CommandDef { id: "toggle_explorer_follow_cursor", label: "Explorer: Toggle follow active file", default_shortcut: "", scope: Global, action: Action::ToggleExplorerFollowCursor },
        CommandDef { id: "toggle_explorer_hidden_files", label: "Explorer: Toggle hidden files", default_shortcut: "", scope: Global, action: Action::ToggleExplorerHiddenFiles },
        CommandDef { id: "undo_workspace_replace", label: "Search: Undo last workspace replace", default_shortcut: "", scope: Global, action: Action::UndoWorkspaceReplace },
        CommandDef { id: "rebuild_workspace_index", label: "Workspace: Full rebuild of symbol index", default_shortcut: "", scope: Global, action: Action::RebuildIndex },
        CommandDef { id: "refresh_workspace_index", label: "Workspace: Refresh symbol index (incremental cache)", default_shortcut: "", scope: Global, action: Action::RefreshIndex },
        CommandDef { id: "cancel_workspace_index", label: "Workspace: Cancel index refresh", default_shortcut: "", scope: Global, action: Action::CancelIndexRefresh },
        CommandDef { id: "clear_workspace_index_cache", label: "Workspace: Clear index cache", default_shortcut: "", scope: Global, action: Action::ClearIndexCache },
        CommandDef { id: "workspace_index_status", label: "Workspace: Show index health and status", default_shortcut: "", scope: Global, action: Action::IndexStatus },
        CommandDef { id: "next_problem", label: "View: Next problem", default_shortcut: "F8", scope: Global, action: Action::NextProblem },
        CommandDef { id: "previous_problem", label: "View: Previous problem", default_shortcut: "Shift+F8", scope: Global, action: Action::PreviousProblem },
        CommandDef { id: "copy_diagnostic", label: "View: Copy diagnostic at cursor", default_shortcut: "", scope: Editor, action: Action::CopyDiagnostic },
        CommandDef { id: "clear_diagnostics", label: "View: Clear All Diagnostics", default_shortcut: "", scope: Global, action: Action::ClearDiagnostics },
        CommandDef { id: "language_status", label: "Language: Show language status center", default_shortcut: "", scope: Global, action: Action::LanguageStatus },
        CommandDef { id: "call_hierarchy", label: "Language: Show call hierarchy", default_shortcut: "", scope: Editor, action: Action::CallHierarchy },
        CommandDef { id: "type_hierarchy", label: "Language: Show type hierarchy", default_shortcut: "", scope: Editor, action: Action::TypeHierarchy },
        CommandDef { id: "restart_language_server", label: "Language: Restart language server", default_shortcut: "", scope: Global, action: Action::RestartLanguageServer },
        CommandDef { id: "open_document_link", label: "Language: Open document link at cursor", default_shortcut: "", scope: Editor, action: Action::OpenDocumentLink },
        CommandDef { id: "run_code_lens", label: "Language: Run code lens at cursor", default_shortcut: "", scope: Editor, action: Action::RunCodeLens },
        CommandDef { id: "debug_toggle_sidebar", label: "Debug: Toggle debug sidebar", default_shortcut: "", scope: Global, action: Action::DebugToggleSidebar },
        CommandDef { id: "debug_start_continue", label: "Debug: Start / Continue", default_shortcut: "F5", scope: Global, action: Action::DebugStartContinue },
        CommandDef { id: "debug_pause", label: "Debug: Pause", default_shortcut: "", scope: Global, action: Action::DebugPause },
        CommandDef { id: "debug_stop", label: "Debug: Stop", default_shortcut: "Shift+F5", scope: Global, action: Action::DebugStop },
        CommandDef { id: "debug_restart", label: "Debug: Restart", default_shortcut: "Ctrl+Shift+F5", scope: Global, action: Action::DebugRestart },
        CommandDef { id: "debug_step_over", label: "Debug: Step over", default_shortcut: "Alt+F10", scope: Global, action: Action::DebugStepOver },
        CommandDef { id: "debug_step_into", label: "Debug: Step into", default_shortcut: "F11", scope: Global, action: Action::DebugStepInto },
        CommandDef { id: "debug_step_out", label: "Debug: Step out", default_shortcut: "Shift+F11", scope: Global, action: Action::DebugStepOut },
        CommandDef { id: "debug_run_to_cursor", label: "Debug: Run to cursor", default_shortcut: "Shift+F9", scope: Editor, action: Action::DebugRunToCursor },
        CommandDef { id: "debug_toggle_breakpoint", label: "Debug: Toggle breakpoint at cursor", default_shortcut: "Ctrl+F9", scope: Editor, action: Action::DebugToggleBreakpoint },
        CommandDef { id: "debug_edit_breakpoint", label: "Debug: Edit breakpoint at cursor (condition, hit count, logpoint)", default_shortcut: "Alt+F9", scope: Editor, action: Action::DebugEditBreakpoint },
        CommandDef { id: "debug_breakpoints", label: "Debug: Show breakpoints", default_shortcut: "", scope: Global, action: Action::DebugBreakpoints },
        CommandDef { id: "test_explorer", label: "Testing: Show Test Explorer", default_shortcut: "", scope: Global, action: Action::TestExplorer },
        CommandDef { id: "test_run_all", label: "Testing: Run all tests", default_shortcut: "", scope: Global, action: Action::TestRunAll },
        CommandDef { id: "test_rerun_failed", label: "Testing: Rerun failed tests", default_shortcut: "", scope: Global, action: Action::TestRerunFailed },
        CommandDef { id: "test_run_file", label: "Testing: Run tests in current file", default_shortcut: "", scope: Global, action: Action::TestRunFile },
        CommandDef { id: "test_debug", label: "Testing: Debug selected test or current file", default_shortcut: "", scope: Global, action: Action::TestDebug },
        CommandDef { id: "test_toggle_watch", label: "Testing: Toggle watch mode", default_shortcut: "", scope: Global, action: Action::TestToggleWatch },
        CommandDef { id: "test_toggle_coverage", label: "Testing: Toggle coverage", default_shortcut: "", scope: Global, action: Action::TestToggleCoverage },
        CommandDef { id: "test_export_junit", label: "Testing: Export JUnit XML", default_shortcut: "", scope: Global, action: Action::TestExportJunit },
        CommandDef { id: "test_next_uncovered", label: "Testing: Go to next uncovered line", default_shortcut: "", scope: Global, action: Action::TestNextUncovered },
        CommandDef { id: "extensions", label: "Extensions: Open Extension Manager", default_shortcut: "Ctrl+Shift+X", scope: Global, action: Action::Extensions },
        CommandDef { id: "layout_preset_default", label: "View: Layout preset - Default", default_shortcut: "", scope: Global, action: Action::LayoutPreset(settings::LayoutPreset::Default) },
        CommandDef { id: "layout_preset_focus", label: "View: Layout preset - Focus (compact, right panels first)", default_shortcut: "", scope: Global, action: Action::LayoutPreset(settings::LayoutPreset::Focus) },
        CommandDef { id: "layout_preset_classic", label: "View: Layout preset - Classic (menu bar, explorer left)", default_shortcut: "", scope: Global, action: Action::LayoutPreset(settings::LayoutPreset::Classic) },
        CommandDef { id: "toggle_compact_mode", label: "View: Toggle compact mode", default_shortcut: "", scope: Global, action: Action::ToggleCompactMode },
        CommandDef { id: "cycle_navigation_style", label: "View: Cycle navigation style (top bar, activity bar, menu bar)", default_shortcut: "", scope: Global, action: Action::CycleNavigationStyle },
        CommandDef { id: "cycle_title_bar_style", label: "View: Cycle title bar style", default_shortcut: "", scope: Global, action: Action::CycleTitleBarStyle },
        CommandDef { id: "cycle_icon_style", label: "View: Cycle file icon style", default_shortcut: "", scope: Global, action: Action::CycleIconStyle },
        CommandDef { id: "copy_diagnostics", label: "Help: Copy diagnostics", default_shortcut: "", scope: Global, action: Action::CopyDiagnostics },
        CommandDef { id: "export_diagnostics", label: "Help: Export diagnostics bundle", default_shortcut: "", scope: Global, action: Action::ExportDiagnostics },
        CommandDef { id: "check_updates", label: "Help: Check for updates", default_shortcut: "", scope: Global, action: Action::CheckUpdates },
        CommandDef { id: "restart_update", label: "Help: Restart to install update", default_shortcut: "", scope: Global, action: Action::RestartUpdate },
        CommandDef { id: "register_shell", label: "Help: Register file associations and Open with Nova", default_shortcut: "", scope: Global, action: Action::RegisterShell },
        CommandDef { id: "unregister_shell", label: "Help: Unregister shell integration", default_shortcut: "", scope: Global, action: Action::UnregisterShell },
    ];
    for &(label, kind) in CaseTransform::ALL {
        let id = match kind {
            CaseTransform::Upper => "case_upper",
            CaseTransform::Lower => "case_lower",
            CaseTransform::Title => "case_title",
            CaseTransform::Snake => "case_snake",
            CaseTransform::Constant => "case_constant",
            CaseTransform::Kebab => "case_kebab",
            CaseTransform::Camel => "case_camel",
            CaseTransform::Pascal => "case_pascal",
            CaseTransform::Toggle => "case_toggle",
        };
        defs.push(CommandDef { id, label, default_shortcut: "", scope: Editor, action: Action::TransformCase(kind) });
    }
    for (index, template) in SnippetTemplate::ALL.iter().enumerate() {
        const IDS: [&str; 8] = [
            "snippet_function",
            "snippet_for_loop",
            "snippet_if_else",
            "snippet_match",
            "snippet_class",
            "snippet_test",
            "snippet_log",
            "snippet_try_catch",
        ];
        defs.push(CommandDef {
            id: IDS[index],
            label: template.label(),
            default_shortcut: "",
            scope: Editor,
            action: Action::InsertSnippet(*template),
        });
    }
    defs
}

impl EditorApp {
    pub(super) fn shortcut_for_id(&self, id: &str) -> String {
        if let Some(binding) = self.config.keys.custom.get(id) {
            return binding.clone();
        }
        if let Some(binding) = self.config.keys.binding_for(id) {
            return binding;
        }
        command_definitions()
            .into_iter()
            .find(|definition| definition.id == id)
            .map(|definition| definition.default_shortcut.to_owned())
            .unwrap_or_default()
    }

    pub(super) fn open_surround_dialog(&mut self) {
        self.surround_open = true;
        self.surround_input.clear();
        self.surround_focus_pending = true;
        self.lsp.close_completion();
    }

    pub(super) fn show_surround_dialog(&mut self, ctx: &egui::Context) {
        if !self.surround_open {
            return;
        }
        let mut open = self.surround_open;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Surround selection")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("Brackets, quotes or two characters (e.g. ( ), \" \", < >)");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.surround_input)
                        .hint_text("(")
                        .desired_width(220.0),
                );
                if self.surround_focus_pending {
                    response.request_focus();
                    self.surround_focus_pending = false;
                }
                ui.horizontal(|ui| {
                    if ui.button("Surround").clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Enter)) {
            apply = true;
        }
        if cancel || ctx.input(|input| input.key_pressed(Key::Escape)) {
            open = false;
        }
        self.surround_open = open;
        if apply {
            match super::editing_tools::surround_pair_from_input(&self.surround_input) {
                Some((open, close)) => {
                    self.surround_open = false;
                    self.surround_selection_with(&open, &close);
                    self.editor_focus_pending = true;
                }
                None => {
                    self.status = "Enter a bracket, quote or two characters to surround with"
                        .to_owned();
                }
            }
        }
    }

    pub(super) fn cycle_whitespace_rendering(&mut self) {
        let next = match self.base_config.render_whitespace {
            settings::RenderWhitespace::None => settings::RenderWhitespace::Selection,
            settings::RenderWhitespace::Selection => settings::RenderWhitespace::All,
            settings::RenderWhitespace::All => settings::RenderWhitespace::None,
        };
        self.base_config.render_whitespace = next;
        self.save_base_config();
        self.apply_effective_config();
        self.status = format!("Visible whitespace: {}", next.label());
    }

    pub(super) fn save_base_config(&mut self) {
        if let Some(directory) = self.config_dir.as_deref()
            && let Err(error) = save_editor_config(directory, &self.base_config)
        {
            self.status = format!("Could not save settings: {error}");
        }
    }

    pub(super) fn toggle_line_ending_markers(&mut self) {
        self.base_config.render_line_endings = !self.base_config.render_line_endings;
        self.save_base_config();
        self.apply_effective_config();
        self.status = format!(
            "Line-ending markers {}",
            if self.config.render_line_endings { "on" } else { "off" }
        );
    }

    pub(super) fn toggle_rainbow_brackets(&mut self) {
        self.base_config.rainbow_brackets = !self.base_config.rainbow_brackets;
        self.save_base_config();
        self.apply_effective_config();
        self.status = format!(
            "Rainbow brackets {}",
            if self.config.rainbow_brackets { "on" } else { "off" }
        );
    }

    pub(super) fn toggle_current_scope_highlight(&mut self) {
        self.base_config.highlight_current_scope = !self.base_config.highlight_current_scope;
        self.save_base_config();
        self.apply_effective_config();
        self.status = format!(
            "Current-scope highlight {}",
            if self.config.highlight_current_scope { "on" } else { "off" }
        );
    }
}

fn palette_actions() -> Vec<(String, Action)> {
    command_definitions()
        .into_iter()
        .map(|definition| (crate::i18n::command_label(definition.id, definition.label), definition.action))
        .collect()
}

fn project_command(root: &Path, test: bool) -> Result<&'static str, String> {
    if root.join("Cargo.toml").is_file() {
        return Ok(if test { "cargo test" } else { "cargo run" });
    }
    let package = root.join("package.json");
    if package.is_file() {
        let contents = fs::read_to_string(&package)
            .map_err(|error| format!("Cannot read package.json: {error}"))?;
        let package: serde_json::Value = serde_json::from_str(&contents)
            .map_err(|error| format!("Invalid package.json: {error}"))?;
        let script = if test { "test" } else { "start" };
        if package
            .get("scripts")
            .and_then(|scripts| scripts.get(script))
            .and_then(|value| value.as_str())
            .is_some()
        {
            return Ok(if test {
                "npm run test"
            } else {
                "npm run start"
            });
        }
        return Err(format!("package.json has no {script} script"));
    }
    for entry in ["main.py", "app.py", "__main__.py"] {
        if root.join(entry).is_file() {
            return Ok(match (test, entry) {
                (true, _) => "python -m unittest discover",
                (false, "main.py") => "python main.py",
                (false, "app.py") => "python app.py",
                (false, _) => "python __main__.py",
            });
        }
    }
    if test && root.join("pyproject.toml").is_file() {
        return Ok("python -m unittest discover");
    }
    Err("No Cargo.toml, package.json or main.py in the workspace root".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_commands_require_recognized_roots_and_scripts() {
        let root = env::temp_dir().join(format!(
            "nova-project-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        assert!(project_command(&root, false).is_err());
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"test":"echo ok"}}"#,
        )
        .unwrap();
        assert!(
            project_command(&root, false)
                .unwrap_err()
                .contains("no start")
        );
        assert_eq!(project_command(&root, true).unwrap(), "npm run test");
        fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(project_command(&root, false).unwrap(), "cargo run");
        assert_eq!(project_command(&root, true).unwrap(), "cargo test");
        fs::remove_file(root.join("Cargo.toml")).unwrap();
        fs::remove_file(root.join("package.json")).unwrap();
        fs::write(root.join("main.py"), "").unwrap();
        assert_eq!(project_command(&root, false).unwrap(), "python main.py");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn palette_selects_filtered_command_with_enter() {
        let mut editor = EditorApp::new(None, "text".into(), String::new());
        editor.open_command_palette();
        editor.commands.query = "Workspace diagnostics".into();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {
            editor.show_command_palette(&ctx);
        });
        output.textures_delta.clear();
        let input = egui::RawInput {
            events: vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |_| editor.show_command_palette(&ctx));
        output.textures_delta.clear();
        assert!(editor.diagnostics_open);
        assert!(!editor.commands.open);
        assert_eq!(editor.lines, ["text"]);
    }
}

impl EditorApp {
    pub(super) fn switch_tab_relative(&mut self, delta: isize) {
        self.store_active_syntax_state();
        self.tabs.switch_relative(delta);
        self.load_active_syntax_state();
        self.adopt_active_tab_in_split();
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        self.lsp_document_sync_needed = true;
    }

    pub(super) fn open_command_palette(&mut self) {
        self.commands.open = true;
        self.commands.query.clear();
        self.commands.index = 0;
        self.commands.focus = true;
        self.lsp.close_completion();
    }

    pub(super) fn run_project(&mut self, test: bool) {
        if !self.ensure_workspace_trusted("project tasks and debug commands") {
            return;
        }
        let python_file = (!test)
            .then(|| self.file.clone())
            .flatten()
            .filter(|path| path.extension().is_some_and(|ext| ext == "py"));
        if python_file.is_some() && self.modified && !self.save_file() {
            return;
        }
        let result = (|| {
            let root = self
                .workspace
                .root()
                .ok_or("Open a workspace folder first")?
                .to_path_buf();
            let command = match python_file.as_ref().and_then(|file| {
                let root = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
                file.strip_prefix(&root).ok().map(Path::to_path_buf)
            }) {
                Some(relative) => format!("python \"{}\"", relative.display()),
                None => project_command(&root, test)?.to_owned(),
            };
            if !self.config.tasks.allows_command(&command) {
                return Err(format!(
                    "Command '{command}' is not allowed by tasks.allowed_commands"
                ));
            }
            self.terminal.run_in_new_session(&root, &command)?;
            Ok::<_, String>(command)
        })();
        self.status = match result {
            Ok(command) => {
                format!("Running {command} in terminal; unsaved editor changes are not included")
            }
            Err(error) => format!("Project command: {error}"),
        };
    }

    pub(super) fn extension_keybinding_hint(
        &self,
        manifest: &crate::extensions::manifest::ExtensionManifest,
        command: &str,
        fallback: &str,
    ) -> String {
        let custom_id = format!("ext:{}:{command}", manifest.id());
        if let Some(binding) = self.config.keys.custom.get(&custom_id) {
            return binding.clone();
        }
        if let Some(binding) = self.config.keys.custom.get(command) {
            return binding.clone();
        }
        manifest
            .contributes
            .keybindings
            .iter()
            .find(|binding| binding.command == command && !binding.key.trim().is_empty())
            .map(|binding| binding.key.clone())
            .unwrap_or_else(|| fallback.to_owned())
    }

    pub(super) fn show_command_palette(&mut self, ctx: &egui::Context) {
        let query = self.commands.query.clone();
        let mut candidates: Vec<(i64, String, PaletteCommand)> = Vec::new();
        for (label, action) in palette_actions() {
            if let Some(score) = fuzzy_match_score(&query, &label) {
                let shortcut = command_definitions()
                    .into_iter()
                    .find(|definition| definition.action == action)
                    .map(|definition| self.shortcut_for_id(definition.id))
                    .filter(|shortcut| !shortcut.trim().is_empty());
                let label = label.as_str();
                let display = shortcut.map_or_else(
                    || label.to_owned(),
                    |shortcut| format!("{label}    {shortcut}"),
                );
                candidates.push((score, display, PaletteCommand::Builtin(action)));
            }
        }
        let language = self.editor_language_id().unwrap_or_default();
        let manifests = self.active_extension_manifests();
        for manifest in &manifests {
            let extension_id = manifest.id();
            for command in &manifest.contributes.commands {
                let label = command.label();
                let haystack = format!("{label} {extension_id}");
                let Some(score) = fuzzy_match_score(&query, &haystack) else {
                    continue;
                };
                let shortcut = self.extension_keybinding_hint(
                    manifest,
                    &command.command,
                    &command.shortcut,
                );
                let display = if shortcut.trim().is_empty() {
                    format!("{label}  [{extension_id}]")
                } else {
                    format!("{label}  [{extension_id}]    {shortcut}")
                };
                candidates.push((
                    score,
                    display,
                    PaletteCommand::ExtensionCommand {
                        extension_id: extension_id.clone(),
                        command: command.command.clone(),
                    },
                ));
            }
        }
        for (extension_id, snippet) in crate::extensions::extension_snippets(&manifests, &language) {
            let title = if snippet.description.trim().is_empty() {
                snippet.prefix.clone()
            } else {
                format!("{} - {}", snippet.prefix, snippet.description)
            };
            let label = format!("Snippet: {title} [{extension_id}]");
            let best = fuzzy_match_score(&query, &label)
                .or_else(|| fuzzy_match_score(&query, &snippet.prefix).map(|score| score + 10));
            let Some(score) = best else {
                continue;
            };
            candidates.push((
                score,
                label,
                PaletteCommand::ExtensionSnippet {
                    extension_id,
                    body: snippet.body.text(),
                },
            ));
        }
        drop(manifests);
        candidates.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
        self.commands.index = self.commands.index.min(candidates.len().saturating_sub(1));
        let mut visible = self.commands.open;
        let mut selected: Option<PaletteCommand> = None;
        egui::Window::new("Command palette")
            .open(&mut visible)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.commands.query)
                        .hint_text("Type a command")
                        .desired_width(460.0),
                );
                add_text_edit_context_menu(&response, ctx, &self.commands.query);
                if self.commands.focus {
                    response.request_focus();
                    self.commands.focus = false;
                }
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (index, (_, display, command)) in candidates.iter().enumerate() {
                            if ui
                                .selectable_label(index == self.commands.index, display)
                                .clicked()
                            {
                                selected = Some(command.clone());
                            }
                        }
                    });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        } else if ctx.input(|input| input.key_pressed(Key::ArrowDown)) && !candidates.is_empty() {
            self.commands.index = (self.commands.index + 1) % candidates.len();
        } else if ctx.input(|input| input.key_pressed(Key::ArrowUp)) && !candidates.is_empty() {
            self.commands.index = (self.commands.index + candidates.len() - 1) % candidates.len();
        } else if ctx.input(|input| input.key_pressed(Key::Enter)) {
            selected = candidates.get(self.commands.index).map(|item| item.2.clone());
        }
        self.commands.open = visible && selected.is_none();
        if let Some(command) = selected {
            match command {
                PaletteCommand::Builtin(action) => self.run_action(ctx, action),
                PaletteCommand::ExtensionCommand {
                    extension_id,
                    command,
                } => {
                    self.dispatch_extension_command(&extension_id, &command);
                }
                PaletteCommand::ExtensionSnippet { extension_id, body } => {
                    if self.insert_snippet(&body) {
                        self.status = format!("Inserted snippet from {extension_id}");
                    }
                }
            }
        }
    }

    pub(super) fn run_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
                Action::CommandPalette => self.open_command_palette(),
                Action::CloseTab => self.close_active_tab(),
                Action::NextTab => self.switch_tab_relative(1),
                Action::PreviousTab => self.switch_tab_relative(-1),
                Action::Undo => {
                    self.undo();
                }
                Action::Redo => {
                    self.redo();
                }
                Action::Completion => self.request_lsp_completion(),
                Action::Hover => {
                    self.request_hover_with_providers(self.lsp_cursor_position(), false);
                }
                Action::SignatureHelp => {
                    self.request_signature_help_with_providers(self.lsp_cursor_position());
                }
                Action::ToggleWrap => {
                    self.toggle_word_wrap();
                }
                Action::OpenFile => self.open_file(),
                Action::OpenWorkspace => self.open_workspace(),
                Action::AddWorkspaceFolder => self.add_workspace_folder(),
                Action::QuickOpen => self.open_quick_open(),
                Action::FindFiles => self.open_find_files(),
                Action::Find => self.open_search(),
                Action::Save => {
                    self.save_file();
                }
                Action::SaveAs => {
                    self.save_as();
                }
                Action::NewTab => self.new_tab(),
                Action::Goto => {
                    self.goto_line.clear();
                    self.goto_focus = true;
                    self.goto_open = true;
                }
                Action::Recent => self.recent_open = true,
                Action::Diagnostics => self.diagnostics_open = true,
                Action::Git => self.open_git_panel(ctx),
                Action::GitWorkbench => self.open_git_workbench(ctx),
                Action::Run => self.run_project(false),
                Action::Test => self.run_project(true),
                Action::TaskCenter => self.task_open_task_center(super::task_runner::TaskCenterTab::Tasks),
                Action::RunTask => self.task_open_task_center(super::task_runner::TaskCenterTab::Tasks),
                Action::RerunLastTask => self.task_rerun_last_task(),
                Action::StopTask => self.task_stop_all_runs(),
                Action::TaskHistory => self.task_open_task_center(super::task_runner::TaskCenterTab::History),
                Action::TerminalManager => {
                    self.task_center.terminal_manager_open = true;
                    self.task_center.task_feedback = None;
                }
                Action::TerminalDiagnostics => {
                    self.task_center.terminal_diagnostics_open = true;
                    self.task_center.terminal_diagnostics_profile = None;
                    self.task_center.task_feedback = None;
                }
                Action::Settings => {
                    self.settings_draft = self.base_config.clone();
                    self.workspace_settings_draft = self.workspace_settings.clone();
                    self.settings_open = true;
                }
                Action::Terminal => self.toggle_terminal(),
                Action::Format => self.request_editor_action(true),
                Action::FormatSelection => self.format_selection(),
                Action::FixAll => self.request_source_action_kind("source.fixAll", "Fix all"),
                Action::RefactorExtract => {
                    self.request_source_action_kind("refactor.extract", "Refactor extract")
                }
                Action::OrganizeImports => self.request_organize_imports(),
                Action::AutoImport | Action::QuickFix => self.request_editor_action(false),
                Action::Rename => self.open_rename(),
                Action::References => {
                    if self.request_references_with_providers(self.lsp_cursor_position()) {
                        self.status = "Finding references...".into();
                    } else {
                        self.status = "Find references requires an active language server".into();
                    }
                }
                Action::Definition => {
                    if !self.request_definition_with_providers(self.lsp_cursor_position()) {
                        self.status = "Go to definition requires an active language server".into();
                    }
                }
                Action::Declaration => {
                    if !self.request_navigation_with_providers(
                        lsp::NavigationKind::Declaration,
                        self.lsp_cursor_position(),
                    ) {
                        self.status = "Go to declaration requires an active language server or provider".into();
                    }
                }
                Action::Implementation => {
                    if !self.request_navigation_with_providers(
                        lsp::NavigationKind::Implementation,
                        self.lsp_cursor_position(),
                    ) {
                        self.status = "Go to implementation requires an active language server or provider".into();
                    }
                }
                Action::TypeDefinition => {
                    if !self.request_navigation_with_providers(
                        lsp::NavigationKind::TypeDefinition,
                        self.lsp_cursor_position(),
                    ) {
                        self.status = "Go to type definition requires an active language server or provider".into();
                    }
                }
                Action::DocumentSymbols => self.open_document_symbols(),
                Action::WorkspaceSymbols => self.open_workspace_symbols(),
                Action::DuplicateLine => self.duplicate_lines(true),
                Action::MoveLineUp => self.move_selected_lines(-1),
                Action::MoveLineDown => self.move_selected_lines(1),
                Action::ToggleComment => self.toggle_comment(),
                Action::Welcome => self.welcome_open = true,
                Action::SplitEditor => self.toggle_split_editor(),
                Action::AiChat => self.toggle_ai_chat(),
                Action::AiCancel => {
                    self.ai_chat.open = true;
                    self.cancel_ai_request();
                }
                Action::AiUndoApply => self.ai_undo_last_apply(),
                Action::AiNewThread => {
                    self.ai_chat.open = true;
                    self.ai_new_thread();
                }
                Action::AiReindex => {
                    self.ai_chat.open = true;
                    self.rebuild_ai_index();
                    self.status = self.ai_index_status_label();
                }
                Action::AiInlineExplain => {
                    self.ai_chat.open = true;
                    self.ai_inline_action(crate::ai::assist::InlineActionKind::ExplainSelection);
                }
                Action::AiInlineFixDiagnostic => {
                    self.ai_chat.open = true;
                    self.ai_inline_action(crate::ai::assist::InlineActionKind::FixDiagnostic);
                }
                Action::AiInlineTests => {
                    self.ai_chat.open = true;
                    self.ai_inline_action(crate::ai::assist::InlineActionKind::GenerateTests);
                }
                Action::AiInlineDocument => {
                    self.ai_chat.open = true;
                    self.ai_inline_action(crate::ai::assist::InlineActionKind::DocumentSymbol);
                }
                Action::AiInlineRefactor => {
                    self.ai_chat.open = true;
                    self.ai_inline_action(crate::ai::assist::InlineActionKind::RefactorSelection);
                }
                Action::AiToggleGhostCompletion => self.ai_toggle_inline_completion(),
                Action::AiCommitMessage => {
                    self.ai_chat.open = true;
                    self.ai_workspace.show_tools = true;
                    self.ai_start_commit_message();
                }
                Action::AiTools => {
                    self.ai_chat.open = true;
                    self.ai_workspace.show_tools = true;
                }
                Action::AiAttachCurrentFile => self.ai_attach_current_file(),
                Action::AiAttachDiagnostics => self.ai_attach_diagnostics(),
                Action::AiAttachGitDiff => self.ai_attach_git_diff(false, None),
                Action::AiAttachTestFailures => self.ai_attach_test_failures(),
                Action::ExpandSelection => self.expand_selection(),
                Action::ShrinkSelection => self.shrink_selection(),
                Action::AddNextOccurrence => self.add_next_occurrence(),
                Action::SelectAllOccurrences => self.select_all_occurrences(),
                Action::TransformCase(kind) => self.transform_case(kind),
                Action::SortLinesAscending => self.sort_selected_lines(false),
                Action::SortLinesDescending => self.sort_selected_lines(true),
                Action::DeduplicateLines => self.deduplicate_selected_lines(),
                Action::TrimTrailingWhitespace => self.trim_selected_lines(false),
                Action::TrimWhitespace => self.trim_selected_lines(true),
                Action::JoinLines => self.join_selected_lines(),
                Action::SplitLines => self.split_selected_lines(),
                Action::ConvertIndentToSpaces => self.convert_indentation(false),
                Action::ConvertIndentToTabs => self.convert_indentation(true),
                Action::LineEndingLf => self.set_line_ending(LineEnding::Lf),
                Action::LineEndingCrLf => self.set_line_ending(LineEnding::CrLf),
                Action::LineEndingCr => self.set_line_ending(LineEnding::Cr),
                Action::Encoding(encoding) => self.set_encoding(encoding),
                Action::ToggleBlockComment => self.toggle_block_comment(),
                Action::InsertSnippet(template) => {
                    self.insert_snippet_template(template);
                    self.editor_focus_pending = true;
                }
                Action::SurroundSelection => self.open_surround_dialog(),
                Action::JumpMatchingBracket => {
                    self.jump_to_matching_bracket();
                }
                Action::CycleWhitespaceRendering => self.cycle_whitespace_rendering(),
                Action::ToggleLineEndingMarkers => self.toggle_line_ending_markers(),
                Action::ToggleRainbowBrackets => self.toggle_rainbow_brackets(),
                Action::ToggleCurrentScopeHighlight => self.toggle_current_scope_highlight(),
                Action::LocalHistory => self.open_local_history(),
                Action::ReloadFromDisk => self.reload_active_from_disk(),
                Action::PasteImage => self.paste_image_from_clipboard(),
                Action::ImportSettings => {
                    let _ = self.open_settings_import();
                }
                Action::ExportSettings => self.export_settings(),
                Action::SearchEditor => self.open_search_editor(),
                Action::SearchInSelection => {
                    self.workspace_state.search_editor.selection_only = true;
                    self.workspace_state.search_editor.open_editors_only = false;
                    self.open_search_editor();
                }
                Action::SearchOpenEditors => {
                    self.workspace_state.search_editor.selection_only = false;
                    self.workspace_state.search_editor.open_editors_only = true;
                    self.open_search_editor();
                }
                Action::ToggleOutline => self.toggle_outline(),
                Action::ToggleBookmarks => {
                    self.workspace_state.bookmark_panel_open = !self.workspace_state.bookmark_panel_open;
                }
                Action::ToggleBookmark => self.toggle_bookmark(),
                Action::NextBookmark => self.jump_bookmark(1),
                Action::PreviousBookmark => self.jump_bookmark(-1),
                Action::SetLandmark => self.set_temporary_landmark(),
                Action::ClearLandmarks => self.clear_temporary_landmarks(),
                Action::ReopenClosedTab => self.reopen_closed_tab(),
                Action::PinTab => self.toggle_pin_active_tab(),
                Action::CloseOtherTabs => self.close_other_tabs(),
                Action::CloseTabsRight => self.close_tabs_to_right(),
                Action::CloseSavedTabs => self.close_saved_tabs(),
                Action::CycleTabGroup => {
                    let next = (self.tabs.active().group + 1) % 4;
                    self.set_active_tab_group(next);
                }
                Action::MoveTabLeft => self.move_active_tab(-1),
                Action::MoveTabRight => self.move_active_tab(1),
                Action::OpenWorkspaceFile => self.open_workspace_file_dialog(),
                Action::SaveWorkspaceFile => {
                    if let Some(path) = self.workspace_state.workspace_file.clone() {
                        self.save_workspace_file(path);
                    } else {
                        self.open_workspace_file_dialog();
                    }
                }
                Action::WorkspaceSwitcher => {
                    self.workspace_state.workspace_switcher_open = true;
                }
                Action::NextWorkspaceTab => self.cycle_workspace_tab(1),
                Action::PreviousWorkspaceTab => self.cycle_workspace_tab(-1),
                Action::WorkspaceHealth => self.run_workspace_health_check(),
                Action::NewProjectTemplate => self.open_templates_dialog(),
                Action::TrustWorkspace => self.open_trust_prompt(),
                Action::ToggleWorkspaceTrust => {
                    if self.workspace_trusted() {
                        if self.workspace.root().is_some() {
                            self.revoke_workspace_trust();
                        }
                    } else {
                        self.open_trust_prompt();
                    }
                }
                Action::NewWindow => self.open_new_window(),
                Action::LayoutSingle => self.apply_layout_preset(super::workspace_ui::SplitLayoutPreset::Single),
                Action::LayoutVertical => self.apply_layout_preset(super::workspace_ui::SplitLayoutPreset::VerticalSplit),
                Action::LayoutHorizontal => self.apply_layout_preset(super::workspace_ui::SplitLayoutPreset::HorizontalSplit),
                Action::ToggleSplitOrientation => self.toggle_split_orientation(),
                Action::ToggleSplitMinimize => self.toggle_split_minimize(),
                Action::ToggleSplitMaximize => self.toggle_split_maximize(),
                Action::RevealActiveInExplorer => self.reveal_active_in_explorer(),
                Action::ToggleExplorerFollowCursor => {
                    self.workspace_state.explorer_follow_cursor = !self.workspace_state.explorer_follow_cursor;
                    self.status = format!(
                        "Explorer follow active file {}",
                        if self.workspace_state.explorer_follow_cursor { "on" } else { "off" }
                    );
                }
                Action::ToggleExplorerHiddenFiles => {
                    let current = self.workspace_state.explorer_hidden_override.unwrap_or(self.config.explorer_show_hidden);
                    self.workspace_state.explorer_hidden_override = Some(!current);
                    self.explorer.clear_directories();
                    self.status = format!(
                        "Explorer hidden files {}",
                        if !current { "shown" } else { "hidden" }
                    );
                }
                Action::UndoWorkspaceReplace => {
                    self.undo_last_workspace_replace();
                }
                Action::RebuildIndex => self.rebuild_index_async(),
                Action::RefreshIndex => self.refresh_index_async(),
                Action::CancelIndexRefresh => self.cancel_index_refresh(),
                Action::ClearIndexCache => self.clear_index_cache(),
                Action::IndexStatus => self.open_index_status(),
                Action::NextProblem => self.jump_problem(true, true),
                Action::PreviousProblem => self.jump_problem(false, true),
                Action::CopyDiagnostic => {
                    let Some(path) = self.file.clone() else {
                        self.status = "No diagnostic at cursor".to_owned();
                        return;
                    };
                    let diagnostic = self
                        .lsp
                        .diagnostics_for_path(&path)
                        .into_iter()
                        .filter(|diagnostic| !self.diagnostic_is_ignored(diagnostic))
                        .min_by_key(|diagnostic| {
                            let row = self.row as u32;
                            let col = self.col as u32;
                            (
                                diagnostic.line.abs_diff(row),
                                diagnostic.start.abs_diff(col),
                            )
                        });
                    if let Some(diagnostic) = diagnostic {
                        let text = self.diagnostic_clipboard_text(Some(&path), &diagnostic);
                        ctx.copy_text(text);
                        self.status = "Copied diagnostic to clipboard".to_owned();
                    } else {
                        self.status = "No diagnostic at cursor".to_owned();
                    }
                }
                Action::ClearDiagnostics => self.clear_workspace_diagnostics(),
                Action::LanguageStatus => {
                    self.lsp_tools.language_status_open = true;
                }
                Action::CallHierarchy => {
                    self.request_hierarchy(lsp_state::HierarchyKind::Call);
                }
                Action::TypeHierarchy => {
                    self.request_hierarchy(lsp_state::HierarchyKind::Type);
                }
                Action::RestartLanguageServer => self.restart_language_server(),
                Action::OpenDocumentLink => self.open_document_link_at_cursor(),
                Action::RunCodeLens => self.run_code_lens_at_cursor(),
                Action::DebugToggleSidebar => self.debug_toggle_sidebar(),
                Action::DebugStartContinue => self.debug_start_or_continue(),
                Action::DebugPause => self.debug_pause_session(),
                Action::DebugStop => self.debug_stop_session(),
                Action::DebugRestart => self.debug_restart_session(),
                Action::DebugStepOver => self.debug_step_over(),
                Action::DebugStepInto => self.debug_step_into(),
                Action::DebugStepOut => self.debug_step_out(),
                Action::DebugRunToCursor => self.debug_run_to_cursor(),
                Action::DebugToggleBreakpoint => self.debug_toggle_breakpoint_at_cursor(),
                Action::DebugEditBreakpoint => self.debug_edit_breakpoint_at_cursor(),
                Action::DebugBreakpoints => self.debug_open_breakpoints(),
                Action::TestExplorer => self.test_open_explorer(),
                Action::TestRunAll => self.test_run_all(),
                Action::TestRerunFailed => self.test_rerun_failed(),
                Action::TestRunFile => self.test_run_current_file(),
                Action::TestDebug => self.test_debug_selected_or_current(),
                Action::TestToggleWatch => self.test_toggle_watch(),
                Action::TestToggleCoverage => self.test_toggle_coverage(),
                Action::TestExportJunit => self.test_export_junit(),
                Action::TestNextUncovered => self.test_next_uncovered(),
                Action::Extensions => self.open_extension_manager(None),
                Action::LayoutPreset(preset) => {
                    self.base_config.ui.apply_preset(preset);
                    self.save_base_config();
                    self.apply_effective_config();
                    self.status = format!("Layout preset: {}", preset.label());
                }
                Action::ToggleCompactMode => {
                    self.base_config.ui.compact_mode = !self.base_config.ui.compact_mode;
                    self.save_base_config();
                    self.apply_effective_config();
                    self.status = format!(
                        "Compact mode {}",
                        if self.config.ui.compact_mode { "on" } else { "off" }
                    );
                }
                Action::CycleNavigationStyle => {
                    let next = match self.base_config.ui.navigation {
                        settings::NavigationStyle::TopBar => settings::NavigationStyle::ActivityBar,
                        settings::NavigationStyle::ActivityBar => settings::NavigationStyle::MenuBar,
                        settings::NavigationStyle::MenuBar => settings::NavigationStyle::TopBar,
                    };
                    self.base_config.ui.navigation = next;
                    self.base_config.ui.menu_bar = matches!(next, settings::NavigationStyle::MenuBar);
                    self.base_config.ui.layout_preset = settings::LayoutPreset::Custom;
                    self.save_base_config();
                    self.apply_effective_config();
                    self.status = format!("Navigation: {}", next.label());
                }
                Action::CycleTitleBarStyle => {
                    let next = match self.base_config.ui.title_bar {
                        settings::TitleBarStyle::Native => settings::TitleBarStyle::Integrated,
                        settings::TitleBarStyle::Integrated => settings::TitleBarStyle::TrafficLights,
                        settings::TitleBarStyle::TrafficLights => settings::TitleBarStyle::Native,
                    };
                    self.base_config.ui.title_bar = next;
                    self.save_base_config();
                    self.apply_effective_config();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(!next.is_custom()));
                    self.status = format!("Title bar: {}", next.label());
                }
                Action::CycleIconStyle => {
                    let next = match self.base_config.ui.icon_style {
                        settings::IconStyle::Badges => settings::IconStyle::Minimal,
                        settings::IconStyle::Minimal => settings::IconStyle::Hidden,
                        settings::IconStyle::Hidden => settings::IconStyle::Badges,
                    };
                    self.base_config.ui.icon_style = next;
                    self.save_base_config();
                    self.apply_effective_config();
                    self.status = format!("File icons: {}", next.label());
                }
                Action::CopyDiagnostics => self.copy_diagnostics(ctx),
                Action::ExportDiagnostics => self.export_diagnostics_bundle(),
                Action::CheckUpdates => self.start_update_check_from_config(),
                Action::RestartUpdate => self.restart_to_install_update(ctx),
                Action::RegisterShell => self.register_shell_integration(),
                Action::UnregisterShell => self.unregister_shell_integration(),
            }
        }

    pub(super) fn handle_global_command_shortcuts(&mut self, ctx: &egui::Context) {
        let editor_focused = self.editor_widget_id.is_some()
            && ctx.memory(|memory| {
                memory
                    .focused()
                    .is_none_or(|id| Some(id) == self.editor_widget_id)
            });
        let text_input_focused = ctx.memory(|memory| memory.focused().is_some()) && !editor_focused;
        let mut eligible: Vec<(PaletteCommand, String)> = Vec::new();
        for definition in command_definitions() {
            let scope = self
                .config
                .keys
                .scopes
                .get(definition.id)
                .copied()
                .unwrap_or(definition.scope);
            let allowed = match scope {
                settings::CommandScope::Global => true,
                settings::CommandScope::Editor => editor_focused,
                settings::CommandScope::TextInput => text_input_focused,
            };
            if !allowed {
                continue;
            }
            let binding = self.shortcut_for_id(definition.id);
            if binding.trim().is_empty() {
                continue;
            }
            let handled_in_editor = matches!(
                definition.action,
                Action::Find
                    | Action::Format
                    | Action::FormatSelection
                    | Action::QuickFix
                    | Action::Rename
                    | Action::References
                    | Action::Definition
                    | Action::Declaration
                    | Action::Implementation
                    | Action::TypeDefinition
                    | Action::DocumentSymbols
                    | Action::OpenDocumentLink
                    | Action::RunCodeLens
                    | Action::DuplicateLine
                    | Action::MoveLineUp
                    | Action::MoveLineDown
                    | Action::ToggleComment
                    | Action::ToggleBlockComment
                    | Action::ExpandSelection
                    | Action::ShrinkSelection
                    | Action::AddNextOccurrence
                    | Action::SelectAllOccurrences
                    | Action::SurroundSelection
                    | Action::JumpMatchingBracket
                    | Action::InsertSnippet(_)
                    | Action::TransformCase(_)
                    | Action::Undo
                    | Action::Redo
                    | Action::Completion
                    | Action::Hover
                    | Action::SignatureHelp
                    | Action::ToggleWrap
            );
            let single_step = shortcut_steps(&binding).len() == 1;
            if handled_in_editor && editor_focused && single_step {
                continue;
            }
            eligible.push((PaletteCommand::Builtin(definition.action), binding));
        }
        let extension_context = self.extension_context_state(editor_focused, false, false);
        let manifests = self.active_extension_manifests();
        let extension_bindings: Vec<(String, String, String)> = manifests
            .iter()
            .flat_map(|manifest| {
                let extension_id = manifest.id();
                let mut entries = Vec::new();
                for binding in &manifest.contributes.keybindings {
                    let key = binding.key.trim();
                    if key.is_empty() || binding.command.trim().is_empty() {
                        continue;
                    }
                    if !crate::extensions::context::evaluate_when(&binding.when, &extension_context)
                    {
                        continue;
                    }
                    entries.push((extension_id.clone(), binding.command.clone(), key.to_owned()));
                }
                for command in &manifest.contributes.commands {
                    if command.shortcut.trim().is_empty() {
                        continue;
                    }
                    if entries.iter().any(|(_, name, _)| name == &command.command) {
                        continue;
                    }
                    entries.push((
                        extension_id.clone(),
                        command.command.clone(),
                        command.shortcut.clone(),
                    ));
                }
                entries
            })
            .collect();
        drop(manifests);
        for (extension_id, command, fallback) in extension_bindings {
            let manifest_hint = self
                .config
                .keys
                .custom
                .get(&format!("ext:{extension_id}:{command}"))
                .or_else(|| self.config.keys.custom.get(&command))
                .cloned()
                .unwrap_or(fallback);
            if !manifest_hint.trim().is_empty() {
                eligible.push((
                    PaletteCommand::ExtensionCommand {
                        extension_id,
                        command,
                    },
                    manifest_hint,
                ));
            }
        }
        let timeout = Duration::from_millis(self.config.chord_timeout_ms.clamp(100, 10_000));
        let events: Vec<(Key, egui::Modifiers)> = ctx.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });
        let mut chosen: Option<PaletteCommand> = None;
        for (key, modifiers) in events {
            let now = Instant::now();
            if self
                .pending_chord
                .as_ref()
                .is_some_and(|(_, started)| now.duration_since(*started) > timeout)
            {
                self.pending_chord = None;
            }
            if let Some((prefix, _)) = self.pending_chord.clone() {
                let mut matched = false;
                let mut next_pending = None;
                let prefix_steps = prefix.split_whitespace().count();
                for (command, binding) in &eligible {
                    let steps = shortcut_steps(binding);
                    if prefix_steps >= steps.len() {
                        continue;
                    }
                    let normalized: Vec<String> = steps
                        .iter()
                        .map(|step| settings::normalize_binding(step))
                        .collect();
                    let expected_prefix = normalized[..prefix_steps].join(" ");
                    if expected_prefix != prefix {
                        continue;
                    }
                    if shortcut_matches_step(key, modifiers, &steps[prefix_steps]) {
                        matched = true;
                        if prefix_steps + 1 == steps.len() {
                            chosen = Some(command.clone());
                        } else {
                            next_pending =
                                Some(format!("{prefix} {}", normalized[prefix_steps]));
                        }
                        break;
                    }
                }
                if matched {
                    self.pending_chord = next_pending.map(|pending| (pending, now));
                    if chosen.is_some() {
                        break;
                    }
                    continue;
                }
                self.pending_chord = None;
            }
            let mut started_chord = false;
            for (_, binding) in &eligible {
                let steps = shortcut_steps(binding);
                if steps.len() < 2 || !shortcut_matches_step(key, modifiers, steps[0]) {
                    continue;
                }
                self.pending_chord = Some((settings::normalize_binding(steps[0]), now));
                started_chord = true;
                break;
            }
            if started_chord {
                ctx.request_repaint_after(timeout);
                continue;
            }
            for (command, binding) in &eligible {
                let steps = shortcut_steps(binding);
                if steps.len() == 1 && shortcut_matches_step(key, modifiers, steps[0]) {
                    chosen = Some(command.clone());
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        if let Some(command) = chosen {
            self.pending_chord = None;
            match command {
                PaletteCommand::Builtin(action) => self.run_action(ctx, action),
                PaletteCommand::ExtensionCommand {
                    extension_id,
                    command,
                } => {
                    self.dispatch_extension_command(&extension_id, &command);
                }
                PaletteCommand::ExtensionSnippet { extension_id, body } => {
                    if self.insert_snippet(&body) {
                        self.status = format!("Inserted snippet from {extension_id}");
                    }
                }
            }
        }
    }
}
