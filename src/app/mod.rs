mod ai;
mod ai_validation;
mod ai_workspace;
mod application;
mod commands;
mod dialogs;
mod editing;
mod editing_tools;
mod explorer;
mod extension_media;
mod extensions_ui;
mod extensions_bridge;
mod extensions_controllers_ui;
mod extensions_providers;
mod file_icons;
mod files;
mod git;
mod input;
mod input_helpers;
mod layout;
mod lsp_actions;
mod lsp_ui;
mod lsp_diagnostics;
mod pickers;
mod render_helpers;
mod replace_in_files;
mod snippets;
mod split;
mod storage;
mod text_helpers;
mod ui_helpers;
mod view;

#[cfg(test)]
mod benchmarks;
#[cfg(test)]
mod soak_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod feature_tests;
#[cfg(test)]
mod editor_core_tests;
#[cfg(test)]
mod git_tests;
#[cfg(test)]
mod lsp_tests;
#[cfg(test)]
mod task_center_tests;
#[cfg(test)]
mod workspace_tests;

mod outline;
mod release;
mod tab_actions;
mod workspace_search;
mod workspace_ui;
mod lsp_state;
mod lsp_tools;
mod git_workbench;
mod git_workbench_tabs;
mod task_actions;
mod task_runner;
mod task_ui;
mod debug_ui;
mod test_ui;
mod terminal_manager_ui;
mod terminal_settings_ui;

use self::editing::clamp_document_cursor;
use self::editing_tools::{ActiveSnippet, SelectionSnapshot};
use self::lsp_actions::RenamePreview;
use self::lsp_state::LspToolsState;
use self::task_runner::TaskCenterState;
use self::explorer::ExplorerState;
pub(crate) use self::render_helpers::highlight_color;
use self::{
    input_helpers::*, render_helpers::*, storage::*, text_helpers::*, ui_helpers::*,
};
pub(crate) use self::ui_helpers::add_text_edit_context_menu;

use std::{
    cell::RefCell,
    collections::HashMap,
    env, fs,
    fs::OpenOptions,
    io,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Event, FontId, Key, Pos2, Rect, RichText, Sense, Stroke,
    Vec2,
};
use crate::platform::windows::*;
use crate::{language, lsp, markdown, search, settings, syntax, tabs, terminal, workspace};

use lsp::{Diagnostic, LspClient, LspStatus, Position as LspPosition};
use search::SearchState;
use settings::{EditorConfig, SessionDocument, SessionState, ThemeChoice};
use syntax::{HighlightKind, HighlightSpan, SyntaxCacheUpdate, SyntaxHighlighter};
use tabs::{
    BoxSelection, CursorPosition, Document, LineEnding, Mode, Pending, Snapshot, TabManager,
    TextEncoding,
};
use terminal::Terminal;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use workspace::{FileSearchResult, Workspace, WorkspaceEntry};

const BG: Color32 = Color32::from_rgb(15, 17, 23);
const PANEL: Color32 = Color32::from_rgb(22, 25, 34);
const SURFACE: Color32 = Color32::from_rgb(28, 32, 43);
const BORDER: Color32 = Color32::from_rgb(43, 48, 62);
const TEXT: Color32 = Color32::from_rgb(215, 220, 232);
const MUTED: Color32 = Color32::from_rgb(112, 122, 145);
const ACCENT: Color32 = Color32::from_rgb(120, 190, 255);
const INSERT: Color32 = Color32::from_rgb(142, 220, 170);
const KEYWORD: Color32 = Color32::from_rgb(198, 155, 255);
const STRING: Color32 = Color32::from_rgb(215, 180, 125);
const COMMENT: Color32 = Color32::from_rgb(115, 145, 125);
const NUMBER: Color32 = Color32::from_rgb(235, 190, 125);
const TYPE: Color32 = Color32::from_rgb(130, 205, 220);
const SELECTION: Color32 = Color32::from_rgb(54, 75, 105);
const SEARCH_MATCH: Color32 = Color32::from_rgb(105, 78, 35);
const SEARCH_CURRENT_MATCH: Color32 = Color32::from_rgb(150, 100, 30);
#[cfg(test)]
const CHAR_WIDTH: f32 = 9.6;
const LINE_HEIGHT: f32 = 21.0;
const WHEEL_SCROLL_MULTIPLIER: f32 = 3.0;
const GUTTER_FOLD_WIDTH: f32 = 18.0;
const GUTTER_BREAKPOINT_LEFT: f32 = 18.0;
const GUTTER_TEST_LEFT: f32 = 30.0;
const GUTTER_NUMBER_LEFT: f32 = 42.0;
const GUTTER_NUMBER_GAP: f32 = 18.0;
const GUTTER_CODE_PADDING: f32 = 12.0;
const GUTTER_MIN_DIGITS: usize = 4;
const MINIMAP_WIDTH: f32 = 64.0;
const MINIMAP_MIN_VIEWPORT: f32 = 480.0;
const BREADCRUMB_HEIGHT: f32 = 24.0;
const MAX_UNDO_HISTORY_BYTES: usize = 32 * 1024 * 1024;
static NEXT_ATOMIC_SAVE_ID: AtomicU64 = AtomicU64::new(0);

pub(super) enum FormatterRoute {
    Disabled,
    Lsp,
    Extension(Option<String>),
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) bg: Color32,
    pub(crate) panel: Color32,
    pub(crate) surface: Color32,
    pub(crate) border: Color32,
    pub(crate) text: Color32,
    pub(crate) muted: Color32,
    pub(crate) accent: Color32,
    pub(crate) insert: Color32,
    pub(crate) keyword: Color32,
    pub(crate) string: Color32,
    pub(crate) comment: Color32,
    pub(crate) number: Color32,
    pub(crate) type_color: Color32,
    pub(crate) selection: Color32,
    pub(crate) search_match: Color32,
    pub(crate) search_current: Color32,
    pub(crate) bracket_match: Color32,
    pub(crate) error: Color32,
    pub(crate) warning: Color32,
}

#[derive(Clone, Copy)]
pub(super) struct WrappedLine {
    row: usize,
    start_col: usize,
    end_col: usize,
}

#[derive(Clone)]
pub(super) struct HistoryEntry {
    pub(super) path: PathBuf,
    pub(super) label: String,
    pub(super) content: String,
}

#[derive(Clone)]
pub(super) struct ExternalChange {
    pub(super) doc_id: String,
    pub(super) path: PathBuf,
    pub(super) disk_text: Option<String>,
    pub(super) encoding: TextEncoding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FunctionFold {
    start: usize,
    end: usize,
}

const LARGE_DOCUMENT_MAX_LINES: usize = 50_000;
pub(super) const EXTERNAL_DISK_POLL_INTERVAL: Duration = Duration::from_millis(1000);
const UPDATE_AUTO_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const LARGE_DOCUMENT_MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct TabSyntaxState {
    spans: Vec<Vec<HighlightSpan>>,
    folds: Vec<FunctionFold>,
    dirty: bool,
    refresh_ready: Option<Instant>,
    receiver: Option<Receiver<SyntaxCacheUpdate>>,
    in_flight: bool,
    wrapped: Option<WrappedLinesCache>,
    large: bool,
}

#[derive(Clone)]
pub(super) enum WrappedLines {
    Materialized(Rc<[WrappedLine]>),
    Virtual { rows: usize },
}

impl WrappedLines {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Materialized(lines) => lines.len(),
            Self::Virtual { rows } => *rows,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn materialized(&self) -> Option<&[WrappedLine]> {
        match self {
            Self::Materialized(lines) => Some(lines),
            Self::Virtual { .. } => None,
        }
    }

    #[cfg(test)]
    pub(super) fn ptr_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Materialized(left), Self::Materialized(right)) => Rc::ptr_eq(left, right),
            _ => false,
        }
    }

    #[cfg(test)]
    pub(super) fn iter(&self) -> std::vec::IntoIter<WrappedLine> {
        match self {
            Self::Materialized(lines) => lines.to_vec().into_iter(),
            Self::Virtual { rows } => (0..*rows)
                .map(|row| WrappedLine {
                    row,
                    start_col: 0,
                    end_col: 0,
                })
                .collect::<Vec<_>>()
                .into_iter(),
        }
    }

    #[cfg(test)]
    pub(super) fn last(&self) -> Option<WrappedLine> {
        match self {
            Self::Materialized(lines) => lines.last().copied(),
            Self::Virtual { rows } => rows.checked_sub(1).map(|row| WrappedLine {
                row,
                start_col: 0,
                end_col: 0,
            }),
        }
    }
}

#[derive(Clone)]
struct WrappedLinesCache {
    viewport_width: f32,
    char_width: f32,
    gutter_width: f32,
    word_wrap: bool,
    lines: WrappedLines,
}

#[derive(Clone, Default)]
pub(crate) struct SyntaxStats {
    pub(crate) parsed_documents: usize,
    pub(crate) in_flight: usize,
    pub(crate) cache_hits: usize,
    pub(crate) last_parse_ms: f64,
    pub(crate) skipped_large_documents: usize,
}

pub(crate) fn palette_for(theme: ThemeChoice) -> Palette {
    match theme {
        ThemeChoice::Dark => Palette {
            bg: BG,
            panel: PANEL,
            surface: SURFACE,
            border: BORDER,
            text: TEXT,
            muted: MUTED,
            accent: ACCENT,
            insert: INSERT,
            keyword: KEYWORD,
            string: STRING,
            comment: COMMENT,
            number: NUMBER,
            type_color: TYPE,
            selection: SELECTION,
            search_match: SEARCH_MATCH,
            search_current: SEARCH_CURRENT_MATCH,
            bracket_match: Color32::from_rgb(70, 95, 125),
            error: Color32::from_rgb(240, 95, 95),
            warning: Color32::from_rgb(255, 150, 60),
        },
        ThemeChoice::Light => Palette {
            bg: Color32::from_rgb(250, 251, 253),
            panel: Color32::from_rgb(238, 241, 247),
            surface: Color32::from_rgb(229, 234, 243),
            border: Color32::from_rgb(197, 205, 218),
            text: Color32::from_rgb(37, 43, 55),
            muted: Color32::from_rgb(102, 111, 129),
            accent: Color32::from_rgb(35, 105, 185),
            insert: Color32::from_rgb(35, 135, 85),
            keyword: Color32::from_rgb(125, 58, 160),
            string: Color32::from_rgb(150, 90, 30),
            comment: Color32::from_rgb(76, 125, 85),
            number: Color32::from_rgb(160, 95, 25),
            type_color: Color32::from_rgb(30, 115, 135),
            selection: Color32::from_rgb(194, 215, 245),
            search_match: Color32::from_rgb(255, 227, 155),
            search_current: Color32::from_rgb(250, 192, 88),
            bracket_match: Color32::from_rgb(190, 215, 242),
            error: Color32::from_rgb(205, 55, 55),
            warning: Color32::from_rgb(180, 105, 15),
        },
        ThemeChoice::HighContrast => Palette {
            bg: Color32::from_rgb(0, 0, 0),
            panel: Color32::from_rgb(12, 12, 12),
            surface: Color32::from_rgb(26, 26, 26),
            border: Color32::from_rgb(230, 230, 230),
            text: Color32::from_rgb(255, 255, 255),
            muted: Color32::from_rgb(205, 205, 205),
            accent: Color32::from_rgb(107, 211, 255),
            insert: Color32::from_rgb(126, 255, 168),
            keyword: Color32::from_rgb(255, 160, 255),
            string: Color32::from_rgb(255, 224, 130),
            comment: Color32::from_rgb(170, 255, 190),
            number: Color32::from_rgb(255, 190, 120),
            type_color: Color32::from_rgb(130, 235, 255),
            selection: Color32::from_rgb(0, 82, 155),
            search_match: Color32::from_rgb(120, 85, 0),
            search_current: Color32::from_rgb(190, 120, 0),
            bracket_match: Color32::from_rgb(120, 170, 255),
            error: Color32::from_rgb(255, 110, 110),
            warning: Color32::from_rgb(255, 190, 70),
        },
    }
}

pub(crate) fn palette_with_overrides(theme: ThemeChoice, overrides: &settings::ThemeOverrides) -> Palette {
    let mut palette = palette_for(theme);
    apply_palette_overrides(&mut palette, overrides);
    palette
}

pub(crate) fn palette_with_extension_theme(
    theme: ThemeChoice,
    overrides: &settings::ThemeOverrides,
    ui: &settings::UiCustomization,
    manifests: &[&crate::extensions::manifest::ExtensionManifest],
) -> Palette {
    if !ui.theme_extension.trim().is_empty()
        && let Some((_, contributed)) =
            crate::extensions::theme_contribution(manifests, ui.theme_extension.trim())
    {
        let mut palette = palette_for(contributed.base);
        apply_palette_overrides(&mut palette, &contributed.colors);
        apply_palette_overrides(&mut palette, overrides);
        apply_color_blind_diagnostics(&mut palette, contributed.base, ui.color_blind_palette);
        return palette;
    }
    let mut palette = palette_with_overrides(theme, overrides);
    apply_color_blind_diagnostics(&mut palette, theme, ui.color_blind_palette);
    palette
}

pub(crate) fn apply_color_blind_diagnostics(
    palette: &mut Palette,
    theme: ThemeChoice,
    mode: settings::ColorBlindMode,
) {
    if mode == settings::ColorBlindMode::Standard {
        return;
    }
    let dark = !matches!(theme, ThemeChoice::Light);
    let (error, warning) = match (mode, dark) {
        (settings::ColorBlindMode::Deuteranopia | settings::ColorBlindMode::Protanopia, true) => {
            (Color32::from_rgb(255, 122, 69), Color32::from_rgb(86, 180, 233))
        }
        (settings::ColorBlindMode::Deuteranopia | settings::ColorBlindMode::Protanopia, false) => {
            (Color32::from_rgb(179, 71, 0), Color32::from_rgb(0, 114, 178))
        }
        (settings::ColorBlindMode::Tritanopia, true) => {
            (Color32::from_rgb(255, 105, 180), Color32::from_rgb(255, 217, 102))
        }
        (settings::ColorBlindMode::Tritanopia, false) => {
            (Color32::from_rgb(166, 38, 110), Color32::from_rgb(138, 98, 0))
        }
        (settings::ColorBlindMode::Standard, _) => (palette.error, palette.warning),
    };
    palette.error = error;
    palette.warning = warning;
}

fn effective_theme_choice(
    config: &EditorConfig,
    manifests: &[&crate::extensions::manifest::ExtensionManifest],
) -> ThemeChoice {
    if !config.ui.theme_extension.trim().is_empty()
        && let Some((_, contributed)) =
            crate::extensions::theme_contribution(manifests, config.ui.theme_extension.trim())
    {
        return contributed.base;
    }
    config.theme
}

fn apply_palette_overrides(palette: &mut Palette, overrides: &settings::ThemeOverrides) {
    if let Some(color) = settings::ThemeOverrides::color(&overrides.background) {
        palette.bg = color;
        palette.panel = color.gamma_multiply(1.12);
        palette.surface = color.gamma_multiply(1.22);
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.foreground) {
        palette.text = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.accent) {
        palette.accent = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.selection) {
        palette.selection = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.gutter) {
        palette.muted = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.comment) {
        palette.comment = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.keyword) {
        palette.keyword = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.string) {
        palette.string = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.number) {
        palette.number = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.function) {
        palette.type_color = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.error) {
        palette.error = color;
    }
    if let Some(color) = settings::ThemeOverrides::color(&overrides.warning) {
        palette.warning = color;
    }
}

struct EditorApp {
    tabs: TabManager,
    workspace: Workspace,
    explorer: ExplorerState,
    file_icons: file_icons::FileIconCache,
    terminal: Terminal,
    focus_initialized: bool,
    force_quit: bool,
    welcome_open: bool,
    close_tab_pending: Option<String>,
    split: Option<split::SplitState>,
    search: SearchState,
    lsp: LspClient,
    completion_index: usize,
    completion_view_index: Option<usize>,
    editor_focus_pending: bool,
    editor_widget_id: Option<egui::Id>,
    mouse_hover_target: Option<CursorPosition>,
    mouse_hover_started_at: Option<f64>,
    mouse_hover_requested: bool,
    mouse_hover_suppressed_until_pointer_moves: bool,
    hover_popup_rect: Option<Rect>,
    hover_popup_anchor: Option<Pos2>,
    hover_popup_offset: Vec2,
    hover_popup_max_offset: Vec2,
    syntax_highlighter: SyntaxHighlighter,
    syntax_spans: Vec<Vec<HighlightSpan>>,
    syntax_dirty: bool,
    syntax_cache_receiver: Option<Receiver<SyntaxCacheUpdate>>,
    syntax_cache_in_flight: bool,
    tab_syntax: HashMap<String, TabSyntaxState>,
    syntax_stats: SyntaxStats,
    syntax_refresh_ready: Option<Instant>,
    lsp_change_pending: bool,
    lsp_change_ready: Option<Instant>,
    lsp_document_sync_needed: bool,
    js_features_revision: u64,
    js_features_path: Option<PathBuf>,
    js_command_origins: HashMap<String, String>,
    diagnostics_dirty: bool,
    diagnostics_ready: Option<Instant>,
    large_document_mode: bool,
    inlay_hints_dirty: bool,
    inlay_hints_ready: Option<Instant>,
    routed_editor_keys_this_pass: bool,
    routed_enter_this_pass: bool,
    cursor_follow_pending: bool,
    split_render_side: Option<bool>,
    split_picker_pending: bool,
    split_render_frame: bool,
    split_render_inactive: bool,
    function_folds: Vec<FunctionFold>,
    lsp_function_folds: Vec<FunctionFold>,
    wrapped_lines_cache: RefCell<Option<WrappedLinesCache>>,
    base_config: EditorConfig,
    workspace_settings: settings::WorkspaceSettings,
    workspace_settings_draft: settings::WorkspaceSettings,
    problems_filters: [bool; 4],
    problems_workspace_scope: bool,
    format_on_save_pending: Option<PathBuf>,
    config: EditorConfig,
    config_dir: Option<PathBuf>,
    palette: Palette,
    logo_texture: Option<egui::TextureHandle>,
    last_autosave: Instant,
    quick_open_open: bool,
    quick_open_query: String,
    quick_open_files: Vec<PathBuf>,
    quick_open_index: usize,
    quick_open_focus_pending: bool,
    quick_open_job: Option<pickers::SearchJob<Vec<PathBuf>>>,
    find_files_open: bool,
    find_files_query: String,
    find_file_results: Vec<FileSearchResult>,
    find_files_focus_pending: bool,
    find_files_job: Option<pickers::SearchJob<Vec<FileSearchResult>>>,
    replace_files_job: Option<pickers::SearchJob<replace_in_files::ReplacePreview>>,
    replace_files: replace_in_files::ReplaceFilesState,
    git_panel: git::GitPanel,
    git_overview: git::GitOverview,
    git_push: git::PushState,
    git_workbench: git_workbench::GitWorkbench,
    commands: commands::CommandPalette,
    rename_open: bool,
    rename_name: String,
    rename_focus_pending: bool,
    rename_position: lsp::Position,
    rename_path: Option<PathBuf>,
    rename_snapshot: Option<Vec<(Option<PathBuf>, String)>>,
    references_open: bool,
    references: Vec<lsp::Location>,
    replace_text: String,
    goto_open: bool,
    open_folder_open: bool,
    open_folder_focus: bool,
    open_folder_path: String,
    goto_line: String,
    goto_focus: bool,
    settings_open: bool,
    settings_draft: EditorConfig,
    settings_tab: usize,
    settings_search: String,
    settings_binding_drafts: HashMap<String, String>,
    settings_new_language: String,
    settings_new_language_size: String,
    settings_new_language_key: String,
    history_open: bool,
    history_entries: Vec<HistoryEntry>,
    history_selected: usize,
    external_prompt: Option<ExternalChange>,
    last_disk_poll: Instant,
    recovery_prompt_open: bool,
    recent_open: bool,
    recent_files: Vec<PathBuf>,
    recent_workspaces: Vec<PathBuf>,
    diagnostics_open: bool,
    action_snapshot: Option<Vec<(Option<PathBuf>, String)>>,
    quick_fixes: Vec<lsp::CodeAction>,
    quick_fixes_open: bool,
    symbols_open: bool,
    symbols_workspace: bool,
    symbols_query: String,
    symbols: Vec<lsp::SymbolItem>,
    symbols_focus_pending: bool,
    symbols_sent_query: String,
    rename_preview: Option<RenamePreview>,
    lsp_setup_open: bool,
    word_wrap: bool,
    cursor_render_pos: Option<Pos2>,
    selection_history: Vec<SelectionSnapshot>,
    active_snippet: Option<ActiveSnippet>,
    pending_chord: Option<(String, Instant)>,
    surround_open: bool,
    surround_input: String,
    surround_focus_pending: bool,
    ai_chat: ai::AiChatState,
    ai_workspace: ai_workspace::AiWorkspaceState,
    lsp_diagnostics: lsp_diagnostics::LspDiagnosticBridge,
    workspace_state: workspace_ui::WorkspaceState,
    lsp_tools: LspToolsState,
    task_center: TaskCenterState,
    debug: crate::debug::DebugManager,
    debug_ui: debug_ui::DebugUiState,
    test_manager: crate::testing::TestManager,
    test_ui: test_ui::TestUiState,
    extensions: crate::extensions::ExtensionManager,
    extensions_ui: extensions_ui::ExtensionsUiState,
    extensions_bridge: extensions_bridge::JsBridgeUiState,
    extension_lint_dirty: bool,
    extension_lint_ready: Option<Instant>,
    extension_lint_key: Option<String>,
    extension_revision_seen: u64,
    settings_preview_palette_active: bool,
    update_health_pending: bool,
    update_check_rx: Option<Receiver<Result<crate::platform::updater::UpdateManifest, String>>>,
    dev_commit_check_rx:
        Option<Receiver<Result<crate::platform::updater::DevelopmentCheck, String>>>,
    dev_build_rx: Option<Receiver<crate::platform::updater::DevelopmentBuildEvent>>,
    dev_build_cancel: Option<Arc<AtomicBool>>,
    development_commits: Vec<crate::platform::updater::DevelopmentCommit>,
    development_branches: Vec<String>,
    development_current_branch: String,
    development_build_progress: Option<(u8, u8, String)>,
    development_build_log: Vec<String>,
    last_update_auto_check: Instant,
    release_status: String,
    live_announcement: String,
    live_announcement_serial: u64,
    announced_diagnostics: Option<(usize, usize, usize, usize)>,
}

impl Deref for EditorApp {
    type Target = Document;

    fn deref(&self) -> &Self::Target {
        self.tabs.active()
    }
}

impl DerefMut for EditorApp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.tabs.active_mut()
    }
}

impl EditorApp {
    pub(super) fn invalidate_wrapped_lines_cache(&mut self) {
        self.wrapped_lines_cache.get_mut().take();
    }

    pub(super) fn ensure_logo_texture(&mut self, ctx: &egui::Context) {
        if self.logo_texture.is_none() {
            self.logo_texture = crate::branding::logo_texture(ctx);
        }
    }

    fn editor_font_size(&self) -> f32 {
        self.config
            .font_size_for_path(self.file.as_deref())
            .clamp(8.0, 48.0)
    }

    fn editor_char_width(&self) -> f32 {
        self.editor_font_size() * 0.6
    }

    fn editor_line_height(&self) -> f32 {
        self.editor_font_size() * self.config.line_height.clamp(0.8, 3.0)
    }

    pub(super) fn editor_gutter_digits(&self) -> usize {
        self.lines
            .len()
            .max(1)
            .to_string()
            .len()
            .max(GUTTER_MIN_DIGITS)
    }

    pub(super) fn editor_gutter_width(&self) -> f32 {
        GUTTER_NUMBER_LEFT
            + self.editor_gutter_digits() as f32 * self.editor_char_width()
            + GUTTER_NUMBER_GAP
            - GUTTER_CODE_PADDING
    }

    pub(super) fn editor_code_left_offset(&self) -> f32 {
        self.editor_gutter_width() + GUTTER_CODE_PADDING
    }

    #[cfg(test)]
    fn new(file: Option<PathBuf>, content: String, status: String) -> Self {
        Self::new_with_config(file, content, status, EditorConfig::default(), None)
    }

    fn new_with_config(
        file: Option<PathBuf>,
        content: String,
        status: String,
        config: EditorConfig,
        config_dir: Option<PathBuf>,
    ) -> Self {
        let extension_root = config_dir
            .as_deref()
            .map(|directory| directory.join("extensions"))
            .unwrap_or_else(|| {
                app_data_directory()
                    .map(|directory| directory.join("extensions"))
                    .unwrap_or_else(|_| env::temp_dir().join("Nova").join("extensions"))
            });
        let extensions = crate::extensions::ExtensionManager::new_with_bundled(extension_root);
        let mut syntax_highlighter = SyntaxHighlighter::default();
        syntax_highlighter.set_extension_grammars(extensions.loaded_grammars(true));
        let active_manifests: Vec<&crate::extensions::manifest::ExtensionManifest> = extensions
            .active_extensions(true)
            .into_iter()
            .map(|extension| &extension.manifest)
            .collect();
        let palette = palette_with_extension_theme(
            config.theme,
            &config.theme_overrides,
            &config.ui,
            &active_manifests,
        );
        drop(active_manifests);
        let task_state = task_runner::TaskCenterState::new(config_dir.as_deref());
        let auto_check_updates = config.updates.auto_check;
        let mut app = Self {
            tabs: TabManager::new(Document::new(file, content, status)),
            workspace: Workspace::default(),
            explorer: ExplorerState::default(),
            file_icons: file_icons::FileIconCache::default(),
            terminal: Terminal::with_config(config.terminal.clone()),
            focus_initialized: false,
            force_quit: false,
            welcome_open: false,
            close_tab_pending: None,
            split: None,
            search: SearchState::default(),
            lsp: LspClient::default(),
            completion_index: 0,
            completion_view_index: None,
            editor_focus_pending: false,
            editor_widget_id: None,
            mouse_hover_target: None,
            mouse_hover_started_at: None,
            mouse_hover_requested: false,
            mouse_hover_suppressed_until_pointer_moves: false,
            hover_popup_rect: None,
            hover_popup_anchor: None,
            hover_popup_offset: Vec2::ZERO,
            hover_popup_max_offset: Vec2::ZERO,
            syntax_highlighter,
            syntax_spans: Vec::new(),
            syntax_dirty: true,
            syntax_cache_receiver: None,
            syntax_cache_in_flight: false,
            tab_syntax: HashMap::new(),
            syntax_stats: SyntaxStats::default(),
            syntax_refresh_ready: None,
            lsp_change_pending: false,
            lsp_change_ready: None,
            lsp_document_sync_needed: false,
            js_features_revision: 0,
            js_features_path: None,
            js_command_origins: HashMap::new(),
            diagnostics_dirty: false,
            diagnostics_ready: None,
            large_document_mode: false,
            inlay_hints_dirty: true,
            inlay_hints_ready: None,
            routed_editor_keys_this_pass: false,
            routed_enter_this_pass: false,
            cursor_follow_pending: false,
            split_render_side: None,
            split_picker_pending: false,
            split_render_frame: false,
            split_render_inactive: false,
            function_folds: Vec::new(),
            lsp_function_folds: Vec::new(),
            wrapped_lines_cache: RefCell::new(None),
            word_wrap: config.word_wrap,
            cursor_render_pos: None,
            base_config: config.clone(),
            workspace_settings: settings::WorkspaceSettings::default(),
            workspace_settings_draft: settings::WorkspaceSettings::default(),
            problems_filters: [true; 4],
            problems_workspace_scope: true,
            format_on_save_pending: None,
            config: config.clone(),
            git_workbench: git_workbench::GitWorkbench::new(config_dir.as_deref()),
            config_dir,
            palette,
            logo_texture: None,
            last_autosave: Instant::now(),
            quick_open_open: false,
            quick_open_query: String::new(),
            quick_open_files: Vec::new(),
            quick_open_index: 0,
            quick_open_focus_pending: false,
            quick_open_job: None,
            find_files_open: false,
            find_files_query: String::new(),
            find_file_results: Vec::new(),
            find_files_focus_pending: false,
            find_files_job: None,
            replace_files_job: None,
            replace_files: replace_in_files::ReplaceFilesState::default(),
            git_panel: git::GitPanel::default(),
            git_overview: git::GitOverview::default(),
            git_push: git::PushState::default(),
            commands: commands::CommandPalette::default(),
            rename_open: false,
            rename_name: String::new(),
            rename_focus_pending: false,
            rename_position: lsp::Position::default(),
            rename_path: None,
            rename_snapshot: None,
            references_open: false,
            references: Vec::new(),
            replace_text: String::new(),
            goto_open: false,
            open_folder_open: false,
            open_folder_focus: false,
            open_folder_path: String::new(),
            goto_line: String::new(),
            goto_focus: false,
            settings_open: false,
            settings_draft: config.clone(),
            settings_tab: 0,
            settings_search: String::new(),
            settings_binding_drafts: HashMap::new(),
            settings_new_language: String::new(),
            settings_new_language_size: String::new(),
            settings_new_language_key: String::new(),
            history_open: false,
            history_entries: Vec::new(),
            history_selected: 0,
            external_prompt: None,
            last_disk_poll: Instant::now(),
            recovery_prompt_open: false,
            recent_open: false,
            recent_files: Vec::new(),
            recent_workspaces: Vec::new(),
            diagnostics_open: false,
            action_snapshot: None,
            quick_fixes: Vec::new(),
            quick_fixes_open: false,
            symbols_open: false,
            symbols_workspace: false,
            symbols_query: String::new(),
            symbols: Vec::new(),
            symbols_focus_pending: false,
            symbols_sent_query: String::new(),
            rename_preview: None,
            lsp_setup_open: false,
            selection_history: Vec::new(),
            active_snippet: None,
            pending_chord: None,
            surround_open: false,
            surround_input: String::new(),
            surround_focus_pending: false,
            ai_chat: ai::AiChatState::default(),
            ai_workspace: ai_workspace::AiWorkspaceState::default(),
            lsp_diagnostics: lsp_diagnostics::LspDiagnosticBridge::default(),
            workspace_state: workspace_ui::WorkspaceState::default(),
            lsp_tools: LspToolsState::default(),
            task_center: task_state,
            debug: crate::debug::DebugManager::new(),
            debug_ui: debug_ui::DebugUiState::default(),
            test_manager: crate::testing::TestManager::new(),
            test_ui: test_ui::TestUiState::default(),
            extensions,
            extensions_ui: {
                let mut state = extensions_ui::ExtensionsUiState::default();
                state.remote_catalog_url = config.extensions.catalog_url.trim().to_string();
                state.remote_show_media = config.extensions.show_media;
                state
            },
            extensions_bridge: extensions_bridge::JsBridgeUiState::default(),
            extension_lint_dirty: false,
            extension_lint_ready: None,
            extension_lint_key: None,
            extension_revision_seen: 0,
            settings_preview_palette_active: false,
            update_health_pending: false,
            update_check_rx: None,
            dev_commit_check_rx: None,
            dev_build_rx: None,
            dev_build_cancel: None,
            development_commits: Vec::new(),
            development_branches: Vec::new(),
            development_current_branch: String::new(),
            development_build_progress: None,
            development_build_log: Vec::new(),
            last_update_auto_check: Instant::now(),
            release_status: String::new(),
            live_announcement: String::new(),
            live_announcement_serial: 0,
            announced_diagnostics: None,
        };
        if auto_check_updates {
            app.start_update_check_from_config();
        }
        app
    }

    fn snapshot(&self) -> Snapshot {
        self.snapshot_with_size(self.snapshot_memory_bytes())
    }

    fn snapshot_memory_bytes(&self) -> usize {
        self.lines.iter().map(String::capacity).sum::<usize>()
            + self.lines.len() * std::mem::size_of::<String>()
    }

    fn snapshot_with_size(&self, memory_bytes: usize) -> Snapshot {
        Snapshot {
            lines: Arc::from(self.lines.clone()),
            row: self.row,
            col: self.col,
            selection_anchor: self.selection_anchor,
            extra_cursors: self.extra_cursors.clone(),
            extra_selections: self.extra_selections.clone(),
            box_selection: self.box_selection,
            memory_bytes,
        }
    }

    fn record_undo(&mut self) {
        if self.mode == Mode::Insert && self.undo_group_active {
            return;
        }
        let memory_bytes = self.snapshot_memory_bytes();
        self.clear_redo_history();
        if memory_bytes > MAX_UNDO_HISTORY_BYTES {
            self.undo_group_active = self.mode == Mode::Insert;
            self.status =
                "Undo history uses bounded incremental memory for large buffers".to_owned();
        }
        let snapshot = self.snapshot_with_size(memory_bytes);
        self.undo.push(snapshot);
        self.history_bytes += memory_bytes;
        if self.mode == Mode::Insert {
            self.undo_group_active = true;
        }
        self.trim_history();
    }

    fn clear_redo_history(&mut self) {
        let redo_bytes = self
            .redo
            .iter()
            .map(|snapshot| snapshot.memory_bytes)
            .sum::<usize>();
        self.history_bytes = self.history_bytes.saturating_sub(redo_bytes);
        self.redo.clear();
    }

    fn store_history_snapshot(&mut self, snapshot: Snapshot, store_in_undo: bool) {
        self.history_bytes += snapshot.memory_bytes;
        let stack = if store_in_undo {
            &mut self.undo
        } else {
            &mut self.redo
        };
        stack.push(snapshot);
        if stack.len() > 200 {
            let removed = stack.remove(0);
            self.history_bytes = self.history_bytes.saturating_sub(removed.memory_bytes);
        }
        self.trim_history();
    }

    fn trim_history(&mut self) {
        while self.undo.len() > 200 {
            let removed = self.undo.remove(0);
            self.history_bytes = self.history_bytes.saturating_sub(removed.memory_bytes);
        }
        while self.redo.len() > 200 {
            let removed = self.redo.remove(0);
            self.history_bytes = self.history_bytes.saturating_sub(removed.memory_bytes);
        }
        while self.undo.len() > 1 && self.history_bytes > MAX_UNDO_HISTORY_BYTES {
            let removed = self.undo.remove(0);
            self.history_bytes = self.history_bytes.saturating_sub(removed.memory_bytes);
        }
        while self.redo.len() > 1 && self.history_bytes > MAX_UNDO_HISTORY_BYTES {
            let removed = self.redo.remove(0);
            self.history_bytes = self.history_bytes.saturating_sub(removed.memory_bytes);
        }
    }

    fn changed(&mut self) {
        self.promote_active_preview_tab();
        self.sync_active_snippet();
        self.modified = true;
        self.js_features_revision = self.js_features_revision.wrapping_add(1);
        let active_id = self.tabs.active().recovery_name.clone();
        self.tab_syntax.remove(&active_id);
        self.syntax_dirty = true;
        self.syntax_refresh_ready = Some(Instant::now() + Duration::from_millis(24));
        self.folded_functions.clear();
        self.invalidate_wrapped_lines_cache();
        if self.search.open {
            self.search.refresh(&self.tabs.active().lines);
        }
        let large = self.is_large_document();
        if self.lsp.has_active_document() {
            if large {
                self.lsp_change_pending = true;
                self.lsp_change_ready = Some(Instant::now() + Duration::from_millis(180));
            } else {
                let text = self.lines.join("\n");
                self.lsp.change_document(&text);
            }
            self.diagnostics_dirty = true;
            self.diagnostics_ready = Some(
                Instant::now() + Duration::from_millis(if large { 450 } else { 350 }),
            );
        }
        self.inlay_hints_dirty = true;
        self.inlay_hints_ready = Some(Instant::now() + Duration::from_millis(220));
        self.lsp.close_completion();
        self.dismiss_mouse_hover_until_pointer_moves();
        self.lsp.clear_signature_help();
    }

    pub(super) fn is_large_document(&mut self) -> bool {
        let mut large = self.lines.len() > LARGE_DOCUMENT_MAX_LINES;
        if !large {
            let configured = self
                .config
                .large_file_mode_mb
                .clamp(1, 2048)
                .saturating_mul(1024 * 1024) as usize;
            let byte_limit = LARGE_DOCUMENT_MAX_BYTES.min(configured);
            let mut bytes = self.lines.len().saturating_sub(1);
            for line in &self.lines {
                bytes = bytes.saturating_add(line.len());
                if bytes > byte_limit {
                    large = true;
                    break;
                }
            }
        }
        self.large_document_mode = large;
        large
    }

    fn flush_lsp_change_if_due(&mut self) {
        if !self.lsp_change_pending {
            return;
        }
        if let Some(ready) = self.lsp_change_ready
            && Instant::now() < ready
        {
            return;
        }
        self.lsp_change_pending = false;
        self.lsp_change_ready = None;
        if self.lsp.has_active_document() {
            let text = self.lines.join("\n");
            self.lsp.change_document(&text);
        }
    }

    fn request_inlay_hints_if_due(&mut self) {
        if !self.config.inlay_hints || self.file.is_none() {
            self.inlay_hints_dirty = false;
            return;
        }
        if !self.inlay_hints_dirty {
            return;
        }
        if let Some(ready) = self.inlay_hints_ready
            && Instant::now() < ready
        {
            return;
        }
        self.inlay_hints_dirty = false;
        self.inlay_hints_ready = None;
        self.request_inlay_hints_with_providers();
    }

    fn request_diagnostics_if_due(&mut self) {
        if !self.diagnostics_dirty || !self.lsp.has_active_document() {
            self.diagnostics_dirty = false;
            self.diagnostics_ready = None;
            return;
        }
        if self.lsp_change_pending {
            return;
        }
        if let Some(ready) = self.diagnostics_ready
            && Instant::now() < ready
        {
            return;
        }
        self.diagnostics_dirty = false;
        self.diagnostics_ready = None;
        self.lsp.request_diagnostics();
    }

    pub(super) fn active_tab_size(&self) -> usize {
        let explicit = self
            .active_language_key()
            .and_then(|key| self.config.language_settings.get(&key))
            .and_then(|language| language.tab_size);
        if let Some(size) = explicit {
            return size.clamp(1, 16);
        }
        if let Some(size) = self
            .active_extension_language()
            .and_then(|language| language.tab_size.or(language.indent_size))
        {
            return size.clamp(1, 16);
        }
        self.config
            .tab_size_for_path(self.file.as_deref())
            .clamp(1, 16)
    }

    pub(super) fn active_language_key(&self) -> Option<String> {
        let extension = self
            .file
            .as_deref()
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase());
        if let Some(extension) = &extension
            && self.config.language_settings.contains_key(extension)
        {
            return Some(extension.clone());
        }
        self.config
            .language_settings
            .contains_key("*")
            .then(|| "*".to_owned())
    }

    pub(super) fn toggle_word_wrap(&mut self) {
        let key = self.active_language_key();
        let mut handled = false;
        if let Some(key) = key.as_deref()
            && let Some(language) = self.base_config.language_settings.get_mut(key)
            && let Some(current) = language.word_wrap.as_mut()
        {
            *current = !*current;
            handled = true;
        }
        if !handled {
            self.base_config.word_wrap = !self.base_config.word_wrap;
        }
        self.scroll_row = 0;
        self.scroll_col = 0;
        self.save_base_config();
        self.apply_effective_config();
        self.status = format!(
            "Word wrap {}",
            if self.word_wrap { "on" } else { "off" }
        );
    }

    pub(super) fn sync_language_view_settings(&mut self) {
        let wrap = self.config.word_wrap_for_path(self.file.as_deref());
        if self.word_wrap != wrap {
            self.word_wrap = wrap;
            self.invalidate_wrapped_lines_cache();
        }
    }

    pub(super) fn has_extension_formatter_for_active(&self) -> bool {
        let Some(language) = self.editor_language_id() else {
            return false;
        };
        self.extensions
            .formatter_for_language(&language, self.workspace_trusted())
            .is_some()
    }

    pub(super) fn formatter_route(&self) -> FormatterRoute {
        let preference = self
            .config
            .formatter_preference_for_path(self.file.as_deref())
            .map(str::to_owned);
        match preference.as_deref() {
            Some("none") => FormatterRoute::Disabled,
            Some("lsp") => FormatterRoute::Lsp,
            Some("extension") => FormatterRoute::Extension(None),
            Some(extension_id) => FormatterRoute::Extension(Some(extension_id.to_owned())),
            None => {
                let lsp_can_format = self.lsp.has_active_document()
                    && (self.lsp.capabilities().enabled_feature_count() == 0
                        || self.lsp.capabilities().formatting);
                if self.has_extension_formatter_for_active() && !lsp_can_format {
                    FormatterRoute::Extension(None)
                } else {
                    FormatterRoute::Lsp
                }
            }
        }
    }

    pub(super) fn format_active_document_with_extension(
        &mut self,
        only: Option<&str>,
    ) -> Result<bool, String> {
        let source = self.lines.join("\n");
        match self.apply_extension_format(&source, only)? {
            Some((extension_id, formatted)) => {
                if formatted == source {
                    self.status = format!("Document is already formatted ({extension_id})");
                    return Ok(false);
                }
                if self.replace_active_document_text(&formatted) {
                    self.status = format!("Formatted with {extension_id}");
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            None => Err(
                "No extension formatter is available for this language (check that the extension is enabled and the workspace is trusted)"
                    .to_owned(),
            ),
        }
    }

    pub(super) fn workspace_settings_for_path(
        &self,
        path: Option<&Path>,
    ) -> settings::WorkspaceSettings {
        let mut layered = self.workspace_state.workspace_file_settings.clone();
        if let Some(path) = path {
            if let Some((_, root_settings)) = self
                .workspace_state
                .root_workspace_settings
                .iter()
                .filter(|(root, _)| path.starts_with(root))
                .max_by_key(|(root, _)| root.as_os_str().len())
            {
                layered.overlay(root_settings);
                return layered;
            }
        }
        if let Some((_, root_settings)) = self.workspace_state.root_workspace_settings.first() {
            layered.overlay(root_settings);
        }
        layered
    }

    pub(super) fn set_root_workspace_settings(
        &mut self,
        root: &Path,
        settings: settings::WorkspaceSettings,
    ) {
        let canonical = workspace_ui::canonical_or_self(root);
        if let Some((_, existing)) = self
            .workspace_state
            .root_workspace_settings
            .iter_mut()
            .find(|(candidate, _)| workspace_ui::canonical_or_self(candidate) == canonical)
        {
            *existing = settings;
        } else {
            self.workspace_state
                .root_workspace_settings
                .push((canonical, settings));
        }
    }

    pub(super) fn apply_effective_config(&mut self) {
        let previous_vim = self.config.vim_mode;
        let previous_effective_wrap = self.config.word_wrap;
        let layered = self.workspace_settings_for_path(self.file.as_deref());
        self.config = layered.apply_to(&self.base_config);
        let effective_wrap = self
            .config
            .word_wrap_for_path(self.file.as_deref());
        if effective_wrap != previous_effective_wrap
            || self.word_wrap == previous_effective_wrap
        {
            self.word_wrap = effective_wrap;
        }
        if !self.config.smooth_scroll || self.config.reduced_motion {
            self.display_scroll_row = self.scroll_row as f32;
        }
        self.terminal.set_shell_config(self.config.terminal.clone());
        let palette = {
            let manifests = self.active_extension_manifests();
            palette_with_extension_theme(
                self.config.theme,
                &self.config.theme_overrides,
                &self.config.ui,
                &manifests,
            )
        };
        self.palette = palette;
        if previous_vim != self.config.vim_mode {
            for (_, document) in self.tabs.iter_mut() {
                document.mode = if self.config.vim_mode {
                    Mode::Normal
                } else {
                    Mode::Insert
                };
                document.pending = None;
                document.command.clear();
                clamp_document_cursor(document);
            }
        }
        self.inlay_hints_dirty = true;
        self.inlay_hints_ready = None;
        self.lsp.set_diagnostics_suppressed(
            !self
                .config
                .diagnostics_enabled_for_path(self.file.as_deref()),
        );
        self.extension_lint_dirty = true;
        self.extension_lint_ready = Some(Instant::now() + Duration::from_millis(250));
        self.diagnostics_dirty = true;
        self.invalidate_wrapped_lines_cache();
    }

    pub(super) fn reload_workspace_settings(&mut self) {
        let roots = self.workspace.roots().to_vec();
        let mut per_root = Vec::new();
        for root in &roots {
            match settings::load_workspace_settings(root) {
                Ok(Some(loaded)) => per_root.push((root.clone(), loaded)),
                Ok(None) => {}
                Err(error) => {
                    self.status = format!(
                        "Could not load folder settings for {}: {error}",
                        root.display()
                    );
                }
            }
        }
        self.workspace_state.root_workspace_settings = per_root;
        let mut layered = self.workspace_state.workspace_file_settings.clone();
        if let Some((_, root_settings)) = self.workspace_state.root_workspace_settings.first() {
            layered.overlay(root_settings);
        }
        self.workspace_settings = layered;
        self.apply_effective_config();
        self.task_refresh_tasks_on_workspace_change();
        let root = self.workspace.root().map(Path::to_path_buf);
        self.debug
            .sync_workspace(root.clone(), &self.workspace_settings.launch_configurations);
        self.test_manager
            .sync_workspace(root, &self.workspace_settings.test_suites);
    }

    fn open_search(&mut self) {
        self.lsp.close_completion();
        let document = self.tabs.active();
        let cursor = CursorPosition {
            row: document.row,
            col: document.col,
        };
        let target = self.search.open(&document.lines, cursor);
        self.focus_initialized = true;
        self.move_to_search_match(target);
    }

    fn close_search(&mut self) {
        self.search.close();
        self.focus_initialized = false;
    }

    fn toggle_terminal(&mut self) {
        self.terminal.toggle();
        if self.terminal.open {
            self.close_search();
        } else {
            self.focus_initialized = false;
        }
    }

    fn extension_lsp_servers(&self) -> Vec<lsp::ExtensionLspServer> {
        let manifests = self.active_extension_manifests();
        let enabled = self.extensions.enabled_manifests();
        let languages = crate::extensions::language_contributions(&enabled);
        let mut servers = Vec::new();
        for manifest in manifests {
            if !manifest
                .has_capability(crate::extensions::manifest::Capability::Process)
            {
                continue;
            }
            for server in &manifest.contributes.lsp {
                let language = server.language.trim();
                if language.is_empty() || server.command.trim().is_empty() {
                    continue;
                }
                let language_lower = language.to_ascii_lowercase();
                let mut file_extensions = server.file_extensions.clone();
                if file_extensions.is_empty() {
                    for (_, contribution) in &languages {
                        if contribution.id.eq_ignore_ascii_case(language) {
                            file_extensions.extend(contribution.extensions.iter().cloned());
                        }
                    }
                }
                file_extensions = file_extensions
                    .into_iter()
                    .map(|extension| {
                        extension
                            .trim()
                            .trim_start_matches('.')
                            .to_ascii_lowercase()
                    })
                    .filter(|extension| !extension.is_empty())
                    .collect();
                if file_extensions.is_empty()
                    && let Some(dot_extension) = language.strip_prefix('.')
                {
                    file_extensions.push(dot_extension.to_ascii_lowercase());
                }
                let name = if server.name.trim().is_empty() {
                    manifest.display_name()
                } else {
                    server.name.trim().to_owned()
                };
                let language_id = server
                    .language_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or(language)
                    .to_owned();
                servers.push(lsp::ExtensionLspServer {
                    language: language_lower,
                    language_id,
                    program: server.command.clone(),
                    args: server.args.clone(),
                    name,
                    install_hint: server.install_hint.clone(),
                    install_command: server.install_command.clone(),
                    file_extensions,
                });
            }
        }
        servers
    }

    fn sync_lsp_document(&mut self) {
        self.lsp_document_sync_needed = false;
        if let Some(pending) = self.format_on_save_pending.clone()
            && self.file.as_ref() != Some(&pending)
        {
            self.format_on_save_pending = None;
            self.action_snapshot = None;
            if self.status.contains("(formatting...)") {
                self.status = format!("Saved {}", pending.display());
            }
        }
        self.reset_mouse_hover();
        self.lsp_change_pending = false;
        self.lsp_change_ready = None;
        self.inlay_hints_dirty = true;
        self.inlay_hints_ready = Some(Instant::now() + Duration::from_millis(120));
        self.lsp.set_diagnostics_suppressed(
            !self
                .config
                .diagnostics_enabled_for_path(self.file.as_deref()),
        );
        let extension_servers = self.extension_lsp_servers();
        self.lsp.set_extension_servers(extension_servers);
        if let Some(path) = self.file.clone() {
            let source = self.lines.join("\n");
            let workspace_root = self.workspace.root().map(Path::to_path_buf);
            let mut config = self.config.clone();
            if self.workspace.roots().len() > 1 {
                let mut extra = config.lsp.extra_paths.clone();
                for root in self.workspace.roots().iter().skip(1) {
                    let display = root.display().to_string();
                    if !extra.lines().any(|line| line.trim() == display) {
                        if !extra.is_empty() && !extra.ends_with('\n') {
                            extra.push('\n');
                        }
                        extra.push_str(&display);
                    }
                }
                config.lsp.extra_paths = extra;
            }
            let language = self.editor_language_id();
            let configuration = lsp::resolve_lsp_configuration(
                workspace_root.as_deref(),
                Some(path.as_path()),
                language.as_deref(),
                &config,
            );
            self.lsp
                .open_document(&path, workspace_root.as_deref(), &source, &configuration);
        } else {
            self.lsp.deactivate_document();
        }
    }

    fn flush_lsp_document_sync(&mut self) {
        if self.lsp_document_sync_needed {
            self.sync_lsp_document();
        }
    }

    fn lsp_cursor_position(&self) -> LspPosition {
        self.lsp_position_at(self.cursor_position())
    }

    fn lsp_position_at(&self, cursor: CursorPosition) -> LspPosition {
        let character = self.lines[cursor.row]
            .chars()
            .take(cursor.col)
            .map(char::len_utf16)
            .sum::<usize>();
        LspPosition {
            line: cursor.row as u32,
            character: character as u32,
        }
    }

    fn reset_mouse_hover(&mut self) {
        self.mouse_hover_target = None;
        self.mouse_hover_started_at = None;
        self.mouse_hover_requested = false;
        self.hover_popup_rect = None;
        self.hover_popup_anchor = None;
        self.hover_popup_offset = Vec2::ZERO;
        self.hover_popup_max_offset = Vec2::ZERO;
        self.lsp.clear_hover();
        self.debug.clear_hover();
        self.debug_ui.hover_key = None;
    }

    fn dismiss_mouse_hover_until_pointer_moves(&mut self) {
        self.reset_mouse_hover();
        self.mouse_hover_suppressed_until_pointer_moves = true;
    }

    fn update_mouse_hover(
        &mut self,
        target: Option<CursorPosition>,
        anchor: Option<Pos2>,
        time: f64,
    ) {
        let (target, anchor) = if self.mouse_hover_suppressed_until_pointer_moves {
            (None, None)
        } else {
            (target, anchor)
        };
        if self.mouse_hover_target != target {
            self.mouse_hover_target = target;
            self.mouse_hover_started_at = target.map(|_| time);
            self.mouse_hover_requested = false;
            self.hover_popup_anchor = target.and(anchor);
            self.hover_popup_offset = Vec2::ZERO;
            self.hover_popup_max_offset = Vec2::ZERO;
            self.lsp.clear_hover();
        }

        let Some(target) = target else {
            return;
        };
        if !self.mouse_hover_requested
            && !self.debug.is_paused()
            && self
                .mouse_hover_started_at
                .is_some_and(|started_at| time - started_at >= 0.45)
        {
            self.request_hover_with_providers(self.lsp_position_at(target), true);
            self.mouse_hover_requested = true;
        }
    }

    fn route_editor_keys_before_controls(&mut self, ctx: &egui::Context) {
        self.routed_editor_keys_this_pass = false;
        self.routed_enter_this_pass = false;
        if self.search.open
            || self.reviewing_ai_change()
            || self.close_tab_pending.is_some()
            || self.explorer.has_keyboard_focus(ctx)
            || self.welcome_open
            || self.explorer.operation_open()
            || self.search.input_focused
            || self.terminal.input_focused
            || self.terminal.search_focused
            || self.ai_chat.input_focused
            || self.quick_open_open
            || self.find_files_open
            || self.rename_open
            || self.references_open
            || self.goto_open
            || self.open_folder_open
            || self.settings_open
            || self.extensions_ui.open
            || self.extensions_ui.review.is_some()
            || self.recent_open
            || self.diagnostics_open
            || self.quick_fixes_open
            || self.symbols_open
            || self.rename_preview.is_some()
            || self.lsp_setup_open
            || self.commands.open
            || self.git_panel.open
            || self.git_push_confirmation_open()
            || self.git_workbench.open
            || self.git_workbench.confirmation_open()
            || shortcut_pressed(ctx, &self.shortcut_for_id("command_palette"))
            || shortcut_pressed(ctx, &self.shortcut_for_id("project_run"))
            || shortcut_pressed(ctx, &self.shortcut_for_id("project_test"))
        {
            return;
        }

        let insert_mode = self.mode == Mode::Insert;
        let selection_mode = self.selection_range().is_some() || self.mode == Mode::VisualLine;
        let pointer_pos = ctx.input(|input| input.pointer.hover_pos());
        let hover_popup_hovered = self.lsp.hover().is_some()
            && self
                .hover_popup_rect
                .is_some_and(|rect| pointer_pos.is_some_and(|pos| rect.contains(pos)));
        let editor_key_events = ctx.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if matches!(
                        *key,
                        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
                    ) || (insert_mode
                        && !(*key == Key::Tab && modifiers.ctrl)
                        && matches!(
                            *key,
                            Key::Tab
                                | Key::Enter
                                | Key::Escape
                                | Key::Backspace
                                | Key::Delete
                                | Key::Home
                                | Key::End
                                | Key::Space
                        ))
                        || (selection_mode && *key == Key::Tab && !modifiers.ctrl) =>
                    {
                        Some((*key, *modifiers))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        });
        for (key, modifiers) in editor_key_events {
            let count = ctx.input_mut(|input| input.count_and_consume_key(modifiers, key));
            if count > 0 {
                self.routed_editor_keys_this_pass = true;
                if key == Key::Enter {
                    self.routed_enter_this_pass = true;
                }
            }
            let repeats = if matches!(
                key,
                Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::Backspace
                    | Key::Delete
            ) {
                count
            } else if count > 0 {
                1
            } else {
                0
            };
            if hover_popup_hovered && self.mode != Mode::Insert && count > 0 && is_arrow_key(key) {
                for _ in 0..repeats {
                    if let Some(offset) = scroll_offset_for_key(
                        self.hover_popup_offset,
                        self.hover_popup_max_offset,
                        key,
                    ) {
                        self.hover_popup_offset = offset;
                    }
                }
            } else {
                let cursor_before = self.cursor_position();
                for _ in 0..repeats {
                    self.handle_key(key, modifiers, ctx);
                    self.reveal_folded_cursor();
                }
                if cursor_before != self.cursor_position() {
                    self.cursor_follow_pending = true;
                }
            }
            if count > 0 && !(hover_popup_hovered && is_arrow_key(key)) {
                self.editor_focus_pending = true;
            }
        }
    }

    fn set_search_query(&mut self, query: String) {
        let document = self.tabs.active();
        let cursor = CursorPosition {
            row: document.row,
            col: document.col,
        };
        let target = self.search.set_query(query, &document.lines, cursor);
        self.move_to_search_match(target);
    }

    fn refresh_search_options(&mut self) {
        let document = self.tabs.active();
        let cursor = CursorPosition {
            row: document.row,
            col: document.col,
        };
        self.search.current = None;
        self.search.refresh(&document.lines);
        let target = self.search.navigate(cursor, false);
        self.move_to_search_match(target);
    }

    fn reset_search_for_active_document(&mut self) {
        let document = self.tabs.active();
        let cursor = CursorPosition {
            row: document.row,
            col: document.col,
        };
        let target = self.search.reset_for_document(&document.lines, cursor);
        self.move_to_search_match(target);
        self.lsp_document_sync_needed = true;
    }

    fn navigate_search(&mut self, backwards: bool) {
        let document = self.tabs.active();
        let cursor = CursorPosition {
            row: document.row,
            col: document.col,
        };
        let target = self.search.navigate(cursor, backwards);
        self.move_to_search_match(target);
    }

    fn move_to_search_match(&mut self, target: Option<CursorPosition>) {
        if let Some(target) = target {
            self.row = target.row;
            self.col = target.col;
            self.selection_anchor = None;
        }
    }
}

fn workspace_relative_label(roots: &[PathBuf], path: &Path) -> String {
    let canonical_path = fs::canonicalize(path).ok();
    for root in roots {
        let relative = path.strip_prefix(root).ok().or_else(|| {
            canonical_path
                .as_deref()
                .and_then(|canonical| canonical.strip_prefix(root).ok())
        });
        if let Some(relative) = relative {
            if roots.len() > 1 {
                let prefix = root
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| root.display().to_string());
                return format!("{prefix}/{}", relative.display());
            }
            return relative.display().to_string();
        }
    }
    path.display().to_string()
}

static STARTUP_TIMER: OnceLock<Instant> = OnceLock::new();
static STARTUP_REPORTED: AtomicBool = AtomicBool::new(false);

fn report_startup_once() {
    let Some(started) = STARTUP_TIMER.get() else {
        return;
    };
    if STARTUP_REPORTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    crate::platform::logging::log_fields(
        "info",
        "startup",
        "first frame ready",
        &[("elapsed_ms", &format!("{elapsed_ms:.1}"))],
    );
}

fn open_startup_workspace(app: &mut EditorApp, path: PathBuf) {
    if workspace::is_workspace_file(&path) {
        app.open_workspace_file(path);
    } else {
        match app.workspace.open(&path) {
            Ok(()) => {
                app.tabs.hide_active_pristine_untitled();
                app.reload_workspace_settings();
                app.workspace_state.sync_workspace_tab(app.workspace.roots());
                if let Err(error) = app.terminal.set_working_directory(&path) {
                    app.status = format!(
                        "Workspace opened, but terminal directory failed: {error}"
                    );
                }
                if !app.workspace_trusted() {
                    app.workspace_state.trust_prompt_root = Some(path.clone());
                    app.workspace_state.trust_prompt_open = true;
                }
            }
            Err(error) => {
                app.status = format!("Could not open workspace: {error}");
            }
        }
    }
}

pub(crate) fn run(launch: crate::platform::cli::LaunchRequest) -> eframe::Result {    let _ = STARTUP_TIMER.set(Instant::now());
    install_panic_reporter();
    let startup_target = launch.targets.first().cloned();
    let startup_path = startup_target.as_ref().map(|target| match target {
        crate::platform::cli::OpenTarget::Path(path) => path.clone(),
        crate::platform::cli::OpenTarget::Goto { path, .. } => path.clone(),
    });
    let startup_goto = match startup_target {
        Some(crate::platform::cli::OpenTarget::Goto { line, column, .. }) => Some((line, column)),
        _ => None,
    };
    let extra_targets = launch.targets.iter().skip(1).cloned().collect::<Vec<_>>();
    let restore_on_startup = launch.targets.is_empty();
    let initial_workspace = env::var_os("NOVA_WORKSPACE")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty() && path.is_dir());
    let (config_dir, config, config_error) = match app_data_directory() {
        Ok(directory) => match load_editor_config(&directory) {
            Ok(config) => (Some(directory), config, None),
            Err(error) => (
                Some(directory),
                EditorConfig::default(),
                Some(error.to_string()),
            ),
        },
        Err(error) => (None, EditorConfig::default(), Some(error.to_string())),
    };
    if let Some(directory) = &config_dir {
        crate::platform::logging::update_rotation(
            config.diagnostics.log_max_kb as u64 * 1024,
            config.diagnostics.log_keep_files as usize,
        );
        let endpoint = config.diagnostics.upload_endpoint.trim();
        crate::platform::crash::configure(
            directory,
            config.diagnostics.local_crash_dumps,
            config.diagnostics.upload_opt_in,
            (!endpoint.is_empty()).then_some(endpoint),
        );
        if config.diagnostics.upload_opt_in {
            let upload_dir = directory.clone();
            let endpoint = endpoint.to_owned();
            std::thread::spawn(move || {
                crate::platform::crash::upload_pending(
                    &upload_dir,
                    true,
                    (!endpoint.is_empty()).then_some(endpoint.as_str()),
                );
            });
        }
    }
    let initial_ui_scale = config.ui.ui_scale.clamp(0.75, 2.0);
    let initial_locale = config.ui.locale.clone();
    let (file, content, status, workspace_path) = match startup_path {
        Some(path) if path.is_dir() || workspace::is_workspace_file(&path) => (
            None,
            String::new(),
            format!("Workspace: {}", path.display()),
            Some(path),
        ),
        Some(path) => match fs::read(&path) {
            Ok(bytes) => match fs::canonicalize(&path) {
                Ok(canonical_path) => {
                    let (content, encoding) = tabs::decode_bytes(&bytes);
                    let status = if encoding == TextEncoding::Utf8 {
                        format!("Opened {}", path.display())
                    } else {
                        format!("Opened {} ({})", path.display(), encoding.label())
                    };
                    (Some(canonical_path), content, status, None)
                }
                Err(error) => (
                    None,
                    String::new(),
                    format!("Could not resolve {}: {error}", path.display()),
                    None,
                ),
            },
            Err(error) => (
                None,
                String::new(),
                format!("Could not open {}: {error}", path.display()),
                None,
            ),
        },
        None => (
            None,
            String::new(),
            "Welcome — press i to insert, : for commands".to_owned(),
            None,
        ),
    };
    let (initial_palette, initial_theme) = {
        let extension_root = config_dir
            .as_deref()
            .map(|directory| directory.join("extensions"))
            .unwrap_or_else(|| {
                app_data_directory()
                    .map(|directory| directory.join("extensions"))
                    .unwrap_or_else(|_| env::temp_dir().join("Nova").join("extensions"))
            });
        let manager = crate::extensions::ExtensionManager::new(extension_root);
        let manifests: Vec<&crate::extensions::manifest::ExtensionManifest> = manager
            .active_extensions(true)
            .into_iter()
            .map(|extension| &extension.manifest)
            .collect();
        (
            palette_with_extension_theme(
                config.theme,
                &config.theme_overrides,
                &config.ui,
                &manifests,
            ),
            effective_theme_choice(&config, &manifests),
        )
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Nova")
        .with_decorations(!config.ui.title_bar.is_custom())
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([720.0, 480.0]);
    if let Some(icon) = crate::branding::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Nova",
        options,
        Box::new(move |creation_context| {
            creation_context.egui_ctx.set_zoom_factor(initial_ui_scale);
            crate::i18n::configure(&initial_locale, config_dir.as_deref());
            let palette = initial_palette;
            let mut visuals = match initial_theme {
                ThemeChoice::Dark | ThemeChoice::HighContrast => egui::Visuals::dark(),
                ThemeChoice::Light => egui::Visuals::light(),
            };
            if initial_theme == ThemeChoice::HighContrast {
                visuals.window_stroke = egui::Stroke::new(1.5, palette.border);
                visuals.selection.bg_fill = palette.selection;
                visuals.selection.stroke = egui::Stroke::new(1.0, palette.text);
            }
            visuals.panel_fill = palette.panel;
            visuals.window_fill = palette.panel;
            visuals.extreme_bg_color = palette.bg;
            visuals.widgets.noninteractive.bg_fill = palette.panel;
            visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, palette.border);
            visuals.widgets.inactive.bg_fill = palette.surface;
            visuals.widgets.hovered.bg_fill = palette.surface.gamma_multiply(1.12);
            visuals.widgets.active.bg_fill = palette.surface.gamma_multiply(0.9);
            visuals.widgets.inactive.weak_bg_fill = palette.surface;
            visuals.widgets.hovered.weak_bg_fill = palette.surface.gamma_multiply(1.12);
            visuals.widgets.active.weak_bg_fill = palette.surface.gamma_multiply(0.9);
            for widget in [
                &mut visuals.widgets.noninteractive,
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
                &mut visuals.widgets.open,
            ] {
                widget.corner_radius = egui::CornerRadius::same(6);
                widget.bg_stroke = egui::Stroke::new(1.0, palette.border);
            }
            creation_context.egui_ctx.set_visuals(visuals);
            let egui_theme = match initial_theme {
                ThemeChoice::Dark | ThemeChoice::HighContrast => egui::Theme::Dark,
                ThemeChoice::Light => egui::Theme::Light,
            };
            creation_context.egui_ctx.style_mut_of(egui_theme, |style| {
                style.spacing.item_spacing = egui::Vec2::new(8.0, 6.0);
                style.spacing.button_padding = egui::Vec2::new(10.0, 6.0);
                style.spacing.window_margin = egui::Margin::same(10);
                style.spacing.menu_margin = egui::Margin::same(6);
                style.spacing.interact_size.y = 30.0;
            });
            let mut app = EditorApp::new_with_config(
                file,
                content,
                config_error.as_ref().map_or_else(
                    || status.clone(),
                    |error| format!("{status} | Settings: {error}"),
                ),
                config,
                config_dir,
            );
            app.update_health_pending = true;
            if let Some(path) = app.file.clone()
                && let Ok(bytes) = fs::read(&path)
            {
                let (_, encoding) = tabs::decode_bytes(&bytes);
                app.encoding = encoding;
                app.refresh_disk_stamp();
            }
            if let Some((line, column)) = startup_goto
                && app.file.is_some()
            {
                app.row = line
                    .saturating_sub(1)
                    .min(app.lines.len().saturating_sub(1));
                app.col = column.saturating_sub(1);
                app.selection_anchor = None;
                app.clamp_cursor();
                app.cursor_follow_pending = true;
                app.status = format!(
                    "Opened {}:{line}:{column}",
                    app.file.as_ref().map(|path| path.display().to_string()).unwrap_or_default()
                );
            }
            app.welcome_open = !app.config.onboarding_complete;
            let font_error = configure_windows_fonts(
                &creation_context.egui_ctx,
                &app.config.font_fallbacks,
                app.config.font_ligatures,
            )
            .err();
            app.lsp
                .set_repaint_context(creation_context.egui_ctx.clone());
            if let Some(path) = workspace_path {
                app.restore_trusted_workspaces();
                open_startup_workspace(&mut app, path);
            } else if restore_on_startup {
                app.restore_session();
                app.detect_crash_recovery();
                if app.workspace.root().is_none()
                    && let Some(path) = initial_workspace
                {
                    open_startup_workspace(&mut app, path);
                }
            }
            for target in extra_targets {
                app.open_launch_target(target);
            }
            if app.workspace.root().is_some()
                && !app.workspace_trusted()
                && !app.workspace_state.trust_prompt_open
                && app.recovery_prompt_open == false
            {
                app.workspace_state.trust_prompt_root = app.workspace.root().map(Path::to_path_buf);
                app.workspace_state.trust_prompt_open = true;
            }
            app.sync_terminal_working_directory();
            app.on_extensions_changed();
            app.sync_lsp_document();
            if let Some(error) = font_error {
                app.status = format!("{} | {error}", app.status);
            }
            Ok(Box::new(app))
        }),
    )
}
