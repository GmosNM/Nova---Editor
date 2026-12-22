use super::*;
use crate::workspace::{self, HealthIssue, IndexedSymbol, WorkspaceIndex, WorkspaceTemplate};

#[derive(Clone, Debug)]
pub(super) struct Bookmark {
    pub path: Option<PathBuf>,
    pub row: usize,
    pub col: usize,
    pub label: String,
    pub temporary: bool,
}

impl Bookmark {
    pub(super) fn display_label(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned());
        format!("{} {}:{}", if self.temporary { "◇" } else { "★" }, name, self.row + 1)
    }
}

pub(super) const MAX_CLOSED_TAB_CONTENT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct ClosedTab {
    pub path: Option<PathBuf>,
    pub recovery_name: String,
    pub content: Option<String>,
    pub row: usize,
    pub col: usize,
    pub scroll_row: usize,
    pub scroll_col: usize,
    pub modified: bool,
    pub encoding: tabs::TextEncoding,
    pub line_ending: tabs::LineEnding,
    pub pinned: bool,
    pub group: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SplitLayoutPreset {
    Single,
    VerticalSplit,
    HorizontalSplit,
}

impl SplitLayoutPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "Single editor",
            Self::VerticalSplit => "Side-by-side (vertical split)",
            Self::HorizontalSplit => "Stacked (horizontal split)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OutlineItem {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    pub container: String,
    pub row: usize,
    pub col: usize,
    pub depth: usize,
}

#[derive(Clone, Debug)]
pub(super) struct SearchEditorMatch {
    pub byte_start: usize,
    pub byte_end: usize,
    pub start_row: usize,
    pub start_col: usize,
    pub end_row: usize,
    pub end_col: usize,
    pub replacement: String,
    pub preview: String,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub(super) struct SearchEditorFile {
    pub path: PathBuf,
    pub original: String,
    pub disk: String,
    pub matches: Vec<SearchEditorMatch>,
}

#[derive(Clone, Debug)]
pub(super) struct SearchEditorResults {
    pub roots: Vec<PathBuf>,
    pub files: Vec<SearchEditorFile>,
    pub skipped_binary: usize,
}

#[derive(Default)]
pub(super) struct SearchEditorState {
    pub open: bool,
    pub query: String,
    pub replacement: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub multiline: bool,
    pub include: String,
    pub exclude: String,
    pub open_editors_only: bool,
    pub selection_only: bool,
    pub show_decorations: bool,
    pub queries: Vec<String>,
    pub results: Option<SearchEditorResults>,
    pub focus_pending: bool,
}

#[derive(Clone, Debug)]
pub(super) struct WorkspaceReplaceUndo {
    pub entries: Vec<(Option<PathBuf>, String)>,
}

pub(super) struct WorkspaceState {
    pub closed_tabs: Vec<ClosedTab>,
    pub workspace_file: Option<PathBuf>,
    pub workspace_file_settings: settings::WorkspaceSettings,
    pub root_workspace_settings: Vec<(PathBuf, settings::WorkspaceSettings)>,
    pub workspace_name: String,
    pub workspace_tabs: Vec<Vec<PathBuf>>,
    pub active_workspace_tab: usize,
    pub pinned_workspaces: Vec<PathBuf>,
    pub trusted_workspaces: Vec<PathBuf>,
    pub trust_prompt_open: bool,
    pub trust_prompt_root: Option<PathBuf>,
    pub workspace_file_open: bool,
    pub workspace_file_path: String,
    pub workspace_file_focus: bool,
    pub workspace_switcher_open: bool,
    pub health_open: bool,
    pub health_issues: Vec<HealthIssue>,
    pub index_status_open: bool,
    pub index_reference_query: String,
    pub templates_open: bool,
    pub template_selected: WorkspaceTemplate,
    pub template_path: String,
    pub template_name: String,
    pub outline_open: bool,
    pub outline_follow_cursor: bool,
    pub outline_sort_alpha: bool,
    pub outline_filter: String,
    pub outline_items: Vec<OutlineItem>,
    pub outline_source_id: String,
    pub outline_dirty: bool,
    pub outline_lsp_symbols: Vec<lsp::SymbolItem>,
    pub outline_lsp_requested: bool,
    pub outline_lsp_key: Option<String>,
    pub bookmarks: Vec<Bookmark>,
    pub bookmark_panel_open: bool,
    pub quick_open_symbol_query: String,
    pub index: WorkspaceIndex,
    pub index_job: Option<pickers::SearchJob<WorkspaceIndex>>,
    pub symbol_results: Vec<IndexedSymbol>,
    pub symbol_job: Option<pickers::SearchJob<(WorkspaceIndex, Vec<IndexedSymbol>)>>,
    pub search_editor: SearchEditorState,
    pub search_editor_job: Option<pickers::SearchJob<SearchEditorResults>>,
    pub explorer_selected: Vec<PathBuf>,
    pub explorer_drag: Option<PathBuf>,
    pub explorer_drag_copy: bool,
    pub explorer_follow_cursor: bool,
    pub explorer_hidden_override: Option<bool>,
    pub replace_undo: Vec<WorkspaceReplaceUndo>,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        Self {
            closed_tabs: Vec::new(),
            workspace_file: None,
            workspace_file_settings: settings::WorkspaceSettings::default(),
            root_workspace_settings: Vec::new(),
            workspace_name: String::new(),
            workspace_tabs: Vec::new(),
            active_workspace_tab: 0,
            pinned_workspaces: Vec::new(),
            trusted_workspaces: Vec::new(),
            trust_prompt_open: false,
            trust_prompt_root: None,
            workspace_file_open: false,
            workspace_file_path: String::new(),
            workspace_file_focus: false,
            workspace_switcher_open: false,
            health_open: false,
            health_issues: Vec::new(),
            index_status_open: false,
            index_reference_query: String::new(),
            templates_open: false,
            template_selected: WorkspaceTemplate::RustBinary,
            template_path: String::new(),
            template_name: String::new(),
            outline_open: false,
            outline_follow_cursor: true,
            outline_sort_alpha: false,
            outline_filter: String::new(),
            outline_items: Vec::new(),
            outline_source_id: String::new(),
            outline_dirty: true,
            outline_lsp_symbols: Vec::new(),
            outline_lsp_requested: false,
            outline_lsp_key: None,
            bookmarks: Vec::new(),
            bookmark_panel_open: false,
            quick_open_symbol_query: String::new(),
            index: WorkspaceIndex::default(),
            index_job: None,
            symbol_results: Vec::new(),
            symbol_job: None,
            search_editor: SearchEditorState::default(),
            search_editor_job: None,
            explorer_selected: Vec::new(),
            explorer_drag: None,
            explorer_drag_copy: false,
            explorer_follow_cursor: true,
            explorer_hidden_override: None,
            replace_undo: Vec::new(),
        }
    }
}

fn simplify_windows_verbatim(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

pub(super) fn canonical_or_self(path: &Path) -> PathBuf {
    let simplified = simplify_windows_verbatim(path);
    fs::canonicalize(&simplified).unwrap_or(simplified)
}

fn trust_paths_equal(left: &Path, right: &Path) -> bool {
    let left = canonical_or_self(left);
    let right = canonical_or_self(right);
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

pub(super) fn trim_long(mut text: String, max: usize) -> String {
    if text.chars().count() > max {
        text = text.chars().take(max.saturating_sub(1)).collect::<String>() + "…";
    }
    text
}

impl EditorApp {
    // Trust -----------------------------------------------------------------

    pub(super) fn root_trusted(&self, root: &Path) -> bool {
        self.workspace_state
            .trusted_workspaces
            .iter()
            .any(|trusted| trust_paths_equal(trusted, root))
    }

    pub(super) fn workspace_trusted(&self) -> bool {
        let roots = self.workspace.roots();
        if roots.is_empty() {
            return true;
        }
        roots.iter().all(|root| self.root_trusted(root))
    }

    pub(super) fn set_root_trusted(&mut self, root: &Path, trusted: bool) {
        let canonical = canonical_or_self(root);
        if trusted {
            if !self.root_trusted(&canonical) {
                self.workspace_state.trusted_workspaces.push(canonical.clone());
            }
        } else {
            self.workspace_state
                .trusted_workspaces
                .retain(|item| !trust_paths_equal(item, root));
        }
        if trusted {
            self.status = format!("Trusted workspace folder {}", root.display());
        } else {
            self.status = format!("Restricted workspace folder {}", root.display());
        }
        if !self.workspace_trusted() {
            self.lsp_document_sync_needed = true;
        }
        if self.workspace_trusted() {
            self.workspace_state.trust_prompt_open = false;
            self.workspace_state.trust_prompt_root = None;
        }
        self.on_extensions_changed();
    }

    pub(super) fn approve_workspace_trust(&mut self) {
        let roots = self.workspace.roots().to_vec();
        for root in &roots {
            let canonical = canonical_or_self(root);
            if !self
                .workspace_state
                .trusted_workspaces
                .iter()
                .any(|trusted| trust_paths_equal(trusted, root))
            {
                self.workspace_state.trusted_workspaces.push(canonical);
            }
        }
        self.workspace_state.trust_prompt_open = false;
        self.workspace_state.trust_prompt_root = None;
        self.status = format!("Trusted workspace ({} folder(s))", roots.len());
        self.on_extensions_changed();
    }

    pub(super) fn revoke_workspace_trust(&mut self) {
        let roots = self.workspace.roots().to_vec();
        for root in &roots {
            self.workspace_state
                .trusted_workspaces
                .retain(|trusted| !trust_paths_equal(trusted, root));
        }
        if !roots.is_empty() {
            self.status = "Workspace is now in restricted mode".to_owned();
        }
        self.on_extensions_changed();
    }

    pub(super) fn ensure_workspace_trusted(&mut self, feature: &str) -> bool {
        if self.workspace_trusted() {
            return true;
        }
        self.workspace_state.trust_prompt_root = self.workspace.root().map(Path::to_path_buf);
        self.workspace_state.trust_prompt_open = true;
        self.status = format!(
            "Restricted mode: trust this workspace to use {feature} (AI, tasks, debug adapters and extensions stay disabled)"
        );
        false
    }

    pub(super) fn open_trust_prompt(&mut self) {
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            self.status = "Open a workspace folder first".to_owned();
            return;
        };
        self.workspace_state.trust_prompt_root = Some(root);
        self.workspace_state.trust_prompt_open = true;
    }

    pub(super) fn show_trust_prompt(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.trust_prompt_open {
            return;
        }
        let root = self.workspace_state.trust_prompt_root.clone().or_else(|| {
            self.workspace.root().map(Path::to_path_buf)
        });
        let mut approve = false;
        let mut dismiss = false;
        egui::Window::new("Workspace trust")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.heading("Restricted mode");
                if let Some(root) = root.as_ref() {
                    ui.label(format!("Workspace: {}", root.display()));
                }
                let roots = self.workspace.roots().to_vec();
                if !roots.is_empty() {
                    ui.label("Folder trust status:");
                    for folder in &roots {
                        let trusted = self.root_trusted(folder);
                        ui.label(format!(
                            "{} {} — {}",
                            if trusted { "[trusted]" } else { "[restricted]" },
                            folder.display(),
                            if trusted { "extensions and tasks enabled" } else { "editing only" }
                        ));
                    }
                }
                ui.label(
                    "Untrusted folders disable project tasks, AI commands, debug adapters and extension execution for their files. You can edit files and trust individual folders from Workspace index.",
                );
                ui.horizontal(|ui| {
                    if ui.button("Trust and enable").clicked() {
                        approve = true;
                    }
                    if ui.button("Keep restricted").clicked() {
                        dismiss = true;
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            dismiss = true;
        }
        if approve {
            self.approve_workspace_trust();
        } else if dismiss {
            self.workspace_state.trust_prompt_open = false;
            self.workspace_state.trust_prompt_root = None;
        }
    }

    // Workspace files and tabs ---------------------------------------------

    pub(super) fn open_workspace_file(&mut self, path: PathBuf) {
        match workspace::load_workspace_file(&path) {
            Ok(loaded) => {
                if let Err(error) = self.workspace.restore_roots(&loaded.roots) {
                    self.status = format!("Could not open workspace file: {error}");
                    return;
                }
                self.workspace_state.workspace_file = Some(loaded.path.clone());
                self.workspace_state.workspace_file_settings = loaded.settings;
                self.workspace_state.workspace_name = loaded.name.clone();
                self.on_workspace_roots_changed();
                let roots = self.workspace.roots().to_vec();
                self.workspace_state.sync_workspace_tab(&roots);
                if let Some(root) = self.workspace.root().map(Path::to_path_buf) {
                    remember_recent(&mut self.recent_workspaces, root.clone());
                    let _ = self.terminal.set_working_directory(&root);
                }
                self.tabs.hide_active_pristine_untitled();
                if !self.workspace_trusted() {
                    self.workspace_state.trust_prompt_root = self.workspace.root().map(Path::to_path_buf);
                    self.workspace_state.trust_prompt_open = true;
                }
                self.status = format!(
                    "Workspace: {} ({})",
                    loaded.name,
                    loaded.path.display()
                );
            }
            Err(error) => self.status = format!("Could not open workspace file: {error}"),
        }
    }

    pub(super) fn save_workspace_file(&mut self, path: PathBuf) -> bool {
        if self.workspace.roots().is_empty() {
            self.status = "Open a workspace folder first".to_owned();
            return false;
        }
        let name = if self.workspace_state.workspace_name.trim().is_empty() {
            self.workspace
                .name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Workspace".to_owned())
        } else {
            self.workspace_state.workspace_name.trim().to_owned()
        };
        match workspace::save_workspace_file(
            &path,
            &name,
            self.workspace.roots(),
            &self.workspace_settings,
        ) {
            Ok(()) => {
                self.workspace_state.workspace_file = Some(canonical_or_self(&path));
                self.status = format!("Saved workspace file {}", path.display());
                true
            }
            Err(error) => {
                self.status = format!("Could not save workspace file: {error}");
                false
            }
        }
    }

    pub(super) fn open_workspace_file_dialog(&mut self) {
        if self.open_folder_path.contains("nova-workspace") {
            self.workspace_state.workspace_file_path = self.open_folder_path.clone();
        } else if self.workspace_state.workspace_file_path.trim().is_empty() {
            self.workspace_state.workspace_file_path = self
                .workspace
                .root()
                .map(|root| root.join("project.nova-workspace").display().to_string())
                .unwrap_or_default();
        }
        self.workspace_state.workspace_file_open = true;
        self.workspace_state.workspace_file_focus = true;
    }

    pub(super) fn show_workspace_file_dialog(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.workspace_file_open {
            return;
        }
        let mut visible = true;
        let mut submit = false;
        egui::Window::new("Save workspace file")
            .open(&mut visible)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("Save the current multi-root workspace as a .nova-workspace file:");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.workspace_state.workspace_file_path)
                        .desired_width(460.0)
                        .hint_text("project.nova-workspace"),
                );
                add_text_edit_context_menu(&response, ctx, &self.workspace_state.workspace_file_path);
                if self.workspace_state.workspace_file_focus {
                    response.request_focus();
                    self.workspace_state.workspace_file_focus = false;
                }
                submit = ui.button("Save workspace file").clicked()
                    || (response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if submit {
            let text = self.workspace_state.workspace_file_path.trim().trim_matches('"').to_owned();
            if text.is_empty() {
                self.status = "Enter a workspace file path".to_owned();
            } else {
                let mut path = PathBuf::from(&text);
                if path.extension().is_none() {
                    path.set_extension("nova-workspace");
                }
                if self.save_workspace_file(path) {
                    visible = false;
                }
            }
        }
        self.workspace_state.workspace_file_open = visible;
    }

    pub(super) fn sync_workspace_tabs_from_roots(&mut self) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            return;
        }
        self.workspace_state.sync_workspace_tab(&roots);
    }

    pub(super) fn switch_workspace_tab(&mut self, index: usize) {
        let Some(roots) = self.workspace_state.workspace_tabs.get(index).cloned() else {
            return;
        };
        if roots.is_empty() {
            return;
        }
        match self.workspace.restore_roots(&roots) {
            Ok(()) => {
                self.workspace_state.active_workspace_tab = index;
                self.workspace_state.workspace_file = None;
                self.workspace_state.workspace_file_settings = settings::WorkspaceSettings::default();
                self.on_workspace_roots_changed();
                if let Some(root) = self.workspace.root().map(Path::to_path_buf) {
                    remember_recent(&mut self.recent_workspaces, root.clone());
                    let _ = self.terminal.set_working_directory(&root);
                }
                self.tabs.hide_active_pristine_untitled();
                if !self.workspace_trusted() {
                    self.workspace_state.trust_prompt_root = self.workspace.root().map(Path::to_path_buf);
                    self.workspace_state.trust_prompt_open = true;
                }
                self.status = format!(
                    "Switched workspace tab ({}/{})",
                    index + 1,
                    self.workspace_state.workspace_tabs.len()
                );
            }
            Err(error) => self.status = format!("Could not switch workspace tab: {error}"),
        }
    }

    pub(super) fn close_workspace_tab(&mut self, index: usize) {
        if index >= self.workspace_state.workspace_tabs.len() {
            return;
        }
        self.workspace_state.workspace_tabs.remove(index);
        if self.workspace_state.active_workspace_tab >= self.workspace_state.workspace_tabs.len() {
            self.workspace_state.active_workspace_tab =
                self.workspace_state.workspace_tabs.len().saturating_sub(1);
        }
        if !self.workspace_state.workspace_tabs.is_empty() {
            let target = self.workspace_state.active_workspace_tab;
            self.switch_workspace_tab(target);
        }
    }

    pub(super) fn cycle_workspace_tab(&mut self, delta: isize) {
        if self.workspace_state.workspace_tabs.len() < 2 {
            return;
        }
        let len = self.workspace_state.workspace_tabs.len();
        let next = (self.workspace_state.active_workspace_tab as isize + delta).rem_euclid(len as isize) as usize;
        self.switch_workspace_tab(next);
    }

    pub(super) fn show_workspace_switcher(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.workspace_switcher_open {
            return;
        }
        let mut visible = true;
        let mut selected = None;
        let mut close_index = None;
        let mut open_path = None;
        let mut unpin_path = None;
        egui::Window::new("Workspace switcher")
            .open(&mut visible)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.label("Workspace tabs");
                if self.workspace_state.workspace_tabs.is_empty() {
                    ui.label("No saved workspace tabs yet");
                }
                for (index, roots) in self.workspace_state.workspace_tabs.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let label = roots
                            .iter()
                            .map(|root| {
                                root.file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| root.display().to_string())
                            })
                            .collect::<Vec<_>>()
                            .join(" + ");
                        if ui
                            .selectable_label(
                                index == self.workspace_state.active_workspace_tab,
                                format!("{}  {label}", index + 1),
                            )
                            .clicked()
                        {
                            selected = Some(index);
                        }
                        if ui.small_button("×").clicked() {
                            close_index = Some(index);
                        }
                    });
                }
                ui.separator();
                ui.label("Pinned recent workspaces");
                let pinned = self.workspace_state.pinned_workspaces.clone();
                if pinned.is_empty() {
                    ui.label("Pin recents from the Recent window");
                }
                for path in pinned {
                    ui.horizontal(|ui| {
                        if ui.button(path.display().to_string()).clicked() {
                            open_path = Some(path.clone());
                        }
                        if ui.small_button("Unpin").clicked() {
                            unpin_path = Some(path.clone());
                        }
                    });
                }
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.workspace_state.workspace_switcher_open = visible;
        if let Some(path) = unpin_path {
            self.workspace_state.pinned_workspaces.retain(|item| item != &path);
        }
        if let Some(path) = open_path {
            self.open_workspace_path(path);
            self.workspace_state.workspace_switcher_open = false;
        }
        if let Some(index) = selected {
            self.switch_workspace_tab(index);
            self.workspace_state.workspace_switcher_open = false;
        }
        if let Some(index) = close_index {
            self.close_workspace_tab(index);
        }
    }

    pub(super) fn toggle_workspace_pin(&mut self, path: &Path) {
        let canonical = canonical_or_self(path);
        if let Some(index) = self
            .workspace_state
            .pinned_workspaces
            .iter()
            .position(|item| canonical_or_self(item) == canonical)
        {
            self.workspace_state.pinned_workspaces.remove(index);
        } else {
            self.workspace_state.pinned_workspaces.push(canonical);
        }
    }

    pub(super) fn ordered_recent_workspaces(&self) -> Vec<PathBuf> {
        let mut result = self.workspace_state.pinned_workspaces.clone();
        for path in &self.recent_workspaces {
            let canonical = canonical_or_self(path);
            if !result
                .iter()
                .any(|pinned| canonical_or_self(pinned) == canonical)
            {
                result.push(path.clone());
            }
        }
        result
    }

    // Health and templates --------------------------------------------------

    pub(super) fn run_workspace_health_check(&mut self) {
        self.workspace_state.health_issues = workspace::workspace_health(self.workspace.roots());
        self.workspace_state.health_open = true;
        self.status = format!(
            "Workspace health: {} finding(s)",
            self.workspace_state.health_issues.len()
        );
    }

    pub(super) fn show_workspace_health(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.health_open {
            return;
        }
        let mut visible = true;
        let palette = self.palette;
        egui::Window::new("Workspace health")
            .open(&mut visible)
            .default_size([520.0, 320.0])
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} workspace folder(s)",
                    self.workspace.roots().len()
                ));
                if self.workspace_state.health_issues.is_empty() {
                    ui.label("No findings. Run the check again after changing files.");
                }
                for issue in &self.workspace_state.health_issues {
                    let color = match issue.severity {
                        "error" => palette.error,
                        "warning" => palette.warning,
                        "ok" => palette.insert,
                        _ => palette.muted,
                    };
                    ui.label(
                        RichText::new(format!("[{}] {}", issue.severity.to_uppercase(), issue.message))
                            .color(color),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Re-run check").clicked() {
                        self.workspace_state.health_issues = workspace::workspace_health(self.workspace.roots());
                    }
                    if ui.button("Index status...").clicked() {
                        self.workspace_state.index_status_open = true;
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.workspace_state.health_open = visible;
    }

    pub(super) fn open_templates_dialog(&mut self) {
        if self.workspace_state.template_path.trim().is_empty() {
            let base = env::current_dir().unwrap_or_else(|_| env::temp_dir());
            self.workspace_state.template_path = base.join("nova-project").display().to_string();
        }
        self.workspace_state.templates_open = true;
    }

    pub(super) fn show_templates_dialog(&mut self, ctx: &egui::Context) {
        if !self.workspace_state.templates_open {
            return;
        }
        let mut visible = true;
        let mut create = false;
        egui::Window::new("New project from template")
            .open(&mut visible)
            .collapsible(false)
            .default_width(460.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("Destination folder (must be new or empty):");
                ui.text_edit_singleline(&mut self.workspace_state.template_path);
                ui.label("Project name:");
                ui.text_edit_singleline(&mut self.workspace_state.template_name);
                ui.separator();
                for template in WorkspaceTemplate::ALL {
                    let selected = self.extensions_ui.template_extension.is_none()
                        && self.workspace_state.template_selected == template;
                    if ui.selectable_label(selected, template.label()).clicked() {
                        self.workspace_state.template_selected = template;
                        self.extensions_ui.template_extension = None;
                    }
                }
                let extension_templates = self.extension_templates();
                if !extension_templates.is_empty() {
                    ui.separator();
                    ui.label(
                        RichText::new("Extension templates")
                            .strong()
                            .size(11.0)
                            .color(self.palette.muted),
                    );
                    for (key, label, description, extension_id) in extension_templates {
                        let selected = self.extensions_ui.template_extension.as_deref()
                            == Some(key.as_str());
                        let response = ui.selectable_label(
                            selected,
                            format!("{label} ({extension_id})"),
                        );
                        if response.clicked() {
                            self.extensions_ui.template_extension = Some(key);
                        }
                        response.on_hover_text(description);
                    }
                }
                ui.separator();
                create = ui.button("Create project").clicked();
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if create {
            let path_text = self.workspace_state.template_path.trim().trim_matches('"').to_owned();
            if path_text.is_empty() {
                self.status = "Enter a destination folder".to_owned();
            } else {
                let path = PathBuf::from(path_text);
                if let Some(key) = self.extensions_ui.template_extension.clone() {
                    let Some(template) = self.extension_template_contribution(&key) else {
                        self.status = "Selected extension template is no longer available".to_owned();
                        self.workspace_state.templates_open = visible;
                        return;
                    };
                    match crate::extensions::create_extension_template(&path, &template) {
                        Ok(created) => {
                            self.workspace_state.templates_open = false;
                            self.open_workspace_path(path);
                            self.status = format!(
                                "Created {} file(s) from extension template {}",
                                created.len(),
                                template.label
                            );
                        }
                        Err(error) => {
                            self.status = format!("Could not create project: {error}");
                        }
                    }
                } else {
                    match workspace::create_template(&path, self.workspace_state.template_selected, &self.workspace_state.template_name) {
                        Ok(()) => {
                            self.workspace_state.templates_open = false;
                            self.open_workspace_path(path);
                            self.status = format!("Created project from {}", self.workspace_state.template_selected.label());
                        }
                        Err(error) => self.status = format!("Could not create project: {error}"),
                    }
                }
            }
        }
        self.workspace_state.templates_open = visible;
    }
}
