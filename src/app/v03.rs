use super::*;
use crate::settings::SessionBookmark;
use crate::workspace::{
    self, FileFilter, HealthIssue, IndexedSymbol, SearchFileOptions, WorkspaceIndex,
    WorkspaceTemplate,
};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub(super) struct Bookmark {
    pub id: u64,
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

#[derive(Clone)]
pub(super) struct ClosedTab {
    pub path: Option<PathBuf>,
    pub recovery_name: String,
    pub content: String,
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
    pub const ALL: [Self; 3] = [Self::Single, Self::VerticalSplit, Self::HorizontalSplit];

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
    pub matched: String,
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
    pub query: String,
    pub replacement: String,
    pub options: SearchFileOptions,
    pub include: String,
    pub exclude: String,
    pub open_only: bool,
    pub selection_scope: bool,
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

pub(super) struct V03State {
    pub closed_tabs: Vec<ClosedTab>,
    pub workspace_file: Option<PathBuf>,
    pub workspace_file_settings: settings::WorkspaceSettings,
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
    pub bookmarks: Vec<Bookmark>,
    pub bookmark_next_id: u64,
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

impl Default for V03State {
    fn default() -> Self {
        Self {
            closed_tabs: Vec::new(),
            workspace_file: None,
            workspace_file_settings: settings::WorkspaceSettings::default(),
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
            bookmarks: Vec::new(),
            bookmark_next_id: 1,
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

fn canonical_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn trim_long(mut text: String, max: usize) -> String {
    if text.chars().count() > max {
        text = text.chars().take(max.saturating_sub(1)).collect::<String>() + "…";
    }
    text
}

impl EditorApp {
    // Trust -----------------------------------------------------------------

    pub(super) fn workspace_trusted(&self) -> bool {
        let Some(root) = self.workspace.root() else {
            return true;
        };
        let canonical = canonical_or_self(root);
        self.v03
            .trusted_workspaces
            .iter()
            .any(|trusted| canonical_or_self(trusted) == canonical)
    }

    pub(super) fn approve_workspace_trust(&mut self) {
        let Some(root) = self.workspace.root().map(Path::to_path_buf) else {
            return;
        };
        let canonical = canonical_or_self(&root);
        if !self
            .v03
            .trusted_workspaces
            .iter()
            .any(|trusted| canonical_or_self(trusted) == canonical)
        {
            self.v03.trusted_workspaces.push(canonical.clone());
        }
        self.v03.trust_prompt_open = false;
        self.v03.trust_prompt_root = None;
        self.status = format!("Trusted workspace {}", root.display());
    }

    pub(super) fn revoke_workspace_trust(&mut self) {
        let Some(root) = self.workspace.root() else {
            return;
        };
        let canonical = canonical_or_self(root);
        self.v03
            .trusted_workspaces
            .retain(|trusted| canonical_or_self(trusted) != canonical);
        self.status = "Workspace is now in restricted mode".to_owned();
    }

    pub(super) fn ensure_workspace_trusted(&mut self, feature: &str) -> bool {
        if self.workspace_trusted() {
            return true;
        }
        self.v03.trust_prompt_root = self.workspace.root().map(Path::to_path_buf);
        self.v03.trust_prompt_open = true;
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
        self.v03.trust_prompt_root = Some(root);
        self.v03.trust_prompt_open = true;
    }

    pub(super) fn show_trust_prompt(&mut self, ctx: &egui::Context) {
        if !self.v03.trust_prompt_open {
            return;
        }
        let root = self.v03.trust_prompt_root.clone().or_else(|| {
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
                ui.label(
                    "Untrusted workspaces disable project tasks, AI commands, debug adapters and extension execution. You can still edit files and use trusted-only actions after approval.",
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
            self.v03.trust_prompt_open = false;
            self.v03.trust_prompt_root = None;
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
                self.v03.workspace_file = Some(loaded.path.clone());
                self.v03.workspace_file_settings = loaded.settings;
                self.v03.workspace_name = loaded.name.clone();
                self.on_workspace_roots_changed();
                let roots = self.workspace.roots().to_vec();
                self.v03.sync_workspace_tab(&roots);
                if let Some(root) = self.workspace.root().map(Path::to_path_buf) {
                    remember_recent(&mut self.recent_workspaces, root.clone());
                    let _ = self.terminal.set_working_directory(&root);
                }
                self.tabs.hide_active_pristine_untitled();
                if !self.workspace_trusted() {
                    self.v03.trust_prompt_root = self.workspace.root().map(Path::to_path_buf);
                    self.v03.trust_prompt_open = true;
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
        let name = if self.v03.workspace_name.trim().is_empty() {
            self.workspace
                .name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Workspace".to_owned())
        } else {
            self.v03.workspace_name.trim().to_owned()
        };
        match workspace::save_workspace_file(
            &path,
            &name,
            self.workspace.roots(),
            &self.workspace_settings,
        ) {
            Ok(()) => {
                self.v03.workspace_file = Some(canonical_or_self(&path));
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
            self.v03.workspace_file_path = self.open_folder_path.clone();
        } else if self.v03.workspace_file_path.trim().is_empty() {
            self.v03.workspace_file_path = self
                .workspace
                .root()
                .map(|root| root.join("project.nova-workspace").display().to_string())
                .unwrap_or_default();
        }
        self.v03.workspace_file_open = true;
        self.v03.workspace_file_focus = true;
    }

    pub(super) fn show_workspace_file_dialog(&mut self, ctx: &egui::Context) {
        if !self.v03.workspace_file_open {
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
                    egui::TextEdit::singleline(&mut self.v03.workspace_file_path)
                        .desired_width(460.0)
                        .hint_text("project.nova-workspace"),
                );
                add_text_edit_context_menu(&response, ctx, &self.v03.workspace_file_path);
                if self.v03.workspace_file_focus {
                    response.request_focus();
                    self.v03.workspace_file_focus = false;
                }
                submit = ui.button("Save workspace file").clicked()
                    || (response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if submit {
            let text = self.v03.workspace_file_path.trim().trim_matches('"').to_owned();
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
        self.v03.workspace_file_open = visible;
    }

    pub(super) fn sync_workspace_tabs_from_roots(&mut self) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            return;
        }
        self.v03.sync_workspace_tab(&roots);
    }

    pub(super) fn switch_workspace_tab(&mut self, index: usize) {
        let Some(roots) = self.v03.workspace_tabs.get(index).cloned() else {
            return;
        };
        if roots.is_empty() {
            return;
        }
        match self.workspace.restore_roots(&roots) {
            Ok(()) => {
                self.v03.active_workspace_tab = index;
                self.v03.workspace_file = None;
                self.v03.workspace_file_settings = settings::WorkspaceSettings::default();
                self.on_workspace_roots_changed();
                if let Some(root) = self.workspace.root().map(Path::to_path_buf) {
                    remember_recent(&mut self.recent_workspaces, root.clone());
                    let _ = self.terminal.set_working_directory(&root);
                }
                self.tabs.hide_active_pristine_untitled();
                if !self.workspace_trusted() {
                    self.v03.trust_prompt_root = self.workspace.root().map(Path::to_path_buf);
                    self.v03.trust_prompt_open = true;
                }
                self.status = format!(
                    "Switched workspace tab ({}/{})",
                    index + 1,
                    self.v03.workspace_tabs.len()
                );
            }
            Err(error) => self.status = format!("Could not switch workspace tab: {error}"),
        }
    }

    pub(super) fn close_workspace_tab(&mut self, index: usize) {
        if index >= self.v03.workspace_tabs.len() {
            return;
        }
        self.v03.workspace_tabs.remove(index);
        if self.v03.active_workspace_tab >= self.v03.workspace_tabs.len() {
            self.v03.active_workspace_tab =
                self.v03.workspace_tabs.len().saturating_sub(1);
        }
        if !self.v03.workspace_tabs.is_empty() {
            let target = self.v03.active_workspace_tab;
            self.switch_workspace_tab(target);
        }
    }

    pub(super) fn cycle_workspace_tab(&mut self, delta: isize) {
        if self.v03.workspace_tabs.len() < 2 {
            return;
        }
        let len = self.v03.workspace_tabs.len();
        let next = (self.v03.active_workspace_tab as isize + delta).rem_euclid(len as isize) as usize;
        self.switch_workspace_tab(next);
    }

    pub(super) fn show_workspace_switcher(&mut self, ctx: &egui::Context) {
        if !self.v03.workspace_switcher_open {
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
                if self.v03.workspace_tabs.is_empty() {
                    ui.label("No saved workspace tabs yet");
                }
                for (index, roots) in self.v03.workspace_tabs.iter().enumerate() {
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
                                index == self.v03.active_workspace_tab,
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
                let pinned = self.v03.pinned_workspaces.clone();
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
        self.v03.workspace_switcher_open = visible;
        if let Some(path) = unpin_path {
            self.v03.pinned_workspaces.retain(|item| item != &path);
        }
        if let Some(path) = open_path {
            self.open_workspace_path(path);
            self.v03.workspace_switcher_open = false;
        }
        if let Some(index) = selected {
            self.switch_workspace_tab(index);
            self.v03.workspace_switcher_open = false;
        }
        if let Some(index) = close_index {
            self.close_workspace_tab(index);
        }
    }

    pub(super) fn toggle_workspace_pin(&mut self, path: &Path) {
        let canonical = canonical_or_self(path);
        if let Some(index) = self
            .v03
            .pinned_workspaces
            .iter()
            .position(|item| canonical_or_self(item) == canonical)
        {
            self.v03.pinned_workspaces.remove(index);
        } else {
            self.v03.pinned_workspaces.push(canonical);
        }
    }

    pub(super) fn ordered_recent_workspaces(&self) -> Vec<PathBuf> {
        let mut result = self.v03.pinned_workspaces.clone();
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
        self.v03.health_issues = workspace::workspace_health(self.workspace.roots());
        self.v03.health_open = true;
        self.status = format!(
            "Workspace health: {} finding(s)",
            self.v03.health_issues.len()
        );
    }

    pub(super) fn show_workspace_health(&mut self, ctx: &egui::Context) {
        if !self.v03.health_open {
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
                if self.v03.health_issues.is_empty() {
                    ui.label("No findings. Run the check again after changing files.");
                }
                for issue in &self.v03.health_issues {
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
                if ui.button("Re-run check").clicked() {
                    self.v03.health_issues = workspace::workspace_health(self.workspace.roots());
                }
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.v03.health_open = visible;
    }

    pub(super) fn open_templates_dialog(&mut self) {
        if self.v03.template_path.trim().is_empty() {
            let base = env::current_dir().unwrap_or_else(|_| env::temp_dir());
            self.v03.template_path = base.join("nova-project").display().to_string();
        }
        self.v03.templates_open = true;
    }

    pub(super) fn show_templates_dialog(&mut self, ctx: &egui::Context) {
        if !self.v03.templates_open {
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
                ui.text_edit_singleline(&mut self.v03.template_path);
                ui.label("Project name:");
                ui.text_edit_singleline(&mut self.v03.template_name);
                ui.separator();
                for template in WorkspaceTemplate::ALL {
                    ui.selectable_value(
                        &mut self.v03.template_selected,
                        template,
                        template.label(),
                    );
                }
                ui.separator();
                create = ui.button("Create project").clicked();
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if create {
            let path_text = self.v03.template_path.trim().trim_matches('"').to_owned();
            if path_text.is_empty() {
                self.status = "Enter a destination folder".to_owned();
            } else {
                let path = PathBuf::from(path_text);
                match workspace::create_template(&path, self.v03.template_selected, &self.v03.template_name) {
                    Ok(()) => {
                        self.v03.templates_open = false;
                        self.open_workspace_path(path);
                        self.status = format!("Created project from {}", self.v03.template_selected.label());
                    }
                    Err(error) => self.status = format!("Could not create project: {error}"),
                }
            }
        }
        self.v03.templates_open = visible;
    }

    // Outline ---------------------------------------------------------------

    pub(super) fn toggle_outline(&mut self) {
        self.v03.outline_open = !self.v03.outline_open;
        if self.v03.outline_open {
            self.v03.outline_dirty = true;
            if self.lsp.has_active_document() && self.lsp.request_document_symbols() {
                self.v03.outline_lsp_requested = true;
            }
        }
        self.status = format!(
            "Outline {}",
            if self.v03.outline_open { "shown" } else { "hidden" }
        );
    }

    pub(super) fn apply_outline_lsp_symbols(&mut self, symbols: Vec<lsp::SymbolItem>) {
        if !self.v03.outline_open && !self.symbols_open {
            return;
        }
        self.v03.outline_lsp_symbols = symbols;
        self.v03.outline_lsp_requested = false;
        self.v03.outline_dirty = true;
    }

    pub(super) fn refresh_outline_items(&mut self) {
        let source_id = self.recovery_name.clone();
        let path = self.file.clone().unwrap_or_default();
        if !self.v03.outline_dirty && self.v03.outline_source_id == source_id {
            return;
        }
        self.v03.outline_source_id = source_id;
        self.v03.outline_dirty = false;
        let mut items = Vec::new();
        if !self.v03.outline_lsp_symbols.is_empty() {
            let active_uri = lsp::path_to_uri(&path);
            let active_path = canonical_or_self(&path);
            for symbol in &self.v03.outline_lsp_symbols {
                let same_uri = symbol.location.uri.eq_ignore_ascii_case(&active_uri);
                let same_path = lsp::uri_to_path(&symbol.location.uri)
                    .is_some_and(|symbol_path| canonical_or_self(&symbol_path) == active_path);
                if !same_uri && !same_path {
                    continue;
                }
                items.push(OutlineItem {
                    path: path.clone(),
                    name: symbol.name.clone(),
                    kind: symbol.kind.clone(),
                    container: symbol.container.clone(),
                    row: symbol.location.position.line as usize,
                    col: symbol.location.position.character as usize,
                    depth: symbol.depth,
                });
            }
        }
        if items.is_empty() {
            let text = self.lines.join("\n");
            items = workspace::parse_symbols_in_text(&path, &text)
                .into_iter()
                .map(|symbol| OutlineItem {
                    path: symbol.path,
                    name: symbol.name,
                    kind: symbol.kind,
                    container: symbol.container,
                    row: symbol.row,
                    col: symbol.col,
                    depth: symbol.depth,
                })
                .collect();
        }
        self.v03.outline_items = items;
    }

    pub(super) fn show_outline_panel(&mut self, root_ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.v03.outline_open {
            return;
        }
        if self.v03.outline_lsp_symbols.is_empty()
            && !self.v03.outline_lsp_requested
            && self.lsp.has_active_document()
            && self.lsp.request_document_symbols()
        {
            self.v03.outline_lsp_requested = true;
        }
        self.refresh_outline_items();
        let palette = self.palette;
        let mut jump = None;
        egui::Panel::right("outline-panel")
            .default_size(230.0)
            .min_size(170.0)
            .resizable(true)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(root_ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("OUTLINE")
                            .strong()
                            .size(11.0)
                            .color(palette.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").on_hover_text("Hide outline").clicked() {
                            self.v03.outline_open = false;
                        }
                        if ui
                            .small_button(if self.v03.outline_sort_alpha { "A↓" } else { "↕" })
                            .on_hover_text("Toggle alphabetical sorting")
                            .clicked()
                        {
                            self.v03.outline_sort_alpha = !self.v03.outline_sort_alpha;
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.v03.outline_follow_cursor, "Follow cursor");
                });
                ui.add_space(4.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.v03.outline_filter)
                        .hint_text("Filter symbols")
                        .desired_width(ui.available_width() - 12.0),
                );
                add_text_edit_context_menu(&response, ctx, &self.v03.outline_filter);
                ui.separator();
                let filter = self.v03.outline_filter.trim().to_lowercase();
                let mut items: Vec<(usize, OutlineItem)> = self
                    .v03
                    .outline_items
                    .iter()
                    .cloned()
                    .enumerate()
                    .filter(|(_, item)| {
                        filter.is_empty()
                            || item.name.to_lowercase().contains(&filter)
                            || item.kind.to_lowercase().contains(&filter)
                            || item.container.to_lowercase().contains(&filter)
                    })
                    .collect();
                if self.v03.outline_sort_alpha {
                    items.sort_by(|left, right| {
                        left.1
                            .name
                            .to_lowercase()
                            .cmp(&right.1.name.to_lowercase())
                            .then(left.1.row.cmp(&right.1.row))
                    });
                }
                let current_row = self.row;
                let follow = self.v03.outline_follow_cursor && filter.is_empty();
                let active_item = if follow {
                    self.v03
                        .outline_items
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| item.row <= current_row)
                        .max_by_key(|(index, item)| (item.row, *index))
                        .map(|(_, item)| (item.path.clone(), item.row, item.col))
                } else {
                    None
                };
                egui::ScrollArea::vertical()
                    .id_salt(("outline-list", &self.recovery_name))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.label(
                                RichText::new("No symbols found")
                                    .small()
                                    .color(palette.muted),
                            );
                        }
                        for (_, item) in &items {
                            let is_active = active_item.as_ref().is_some_and(|(path, row, col)| {
                                *row == item.row && *col == item.col && *path == item.path
                            });
                            let indent = 8.0 + item.depth.min(8) as f32 * 10.0;
                            ui.horizontal(|ui| {
                                ui.add_space(indent);
                                let kind = if item.kind.is_empty() {
                                    "sym".to_owned()
                                } else {
                                    item.kind.chars().take(3).collect()
                                };
                                let label = format!("{kind}  {}", item.name);
                                let response = ui.selectable_label(is_active, label);
                                if is_active && follow {
                                    response.scroll_to_me(Some(egui::Align::Center));
                                }
                                if response.clicked() {
                                    jump = Some(item.clone());
                                }
                                if !item.container.is_empty() {
                                    response.on_hover_text(format!(
                                        "{} in {} (line {})",
                                        item.name,
                                        item.container,
                                        item.row + 1
                                    ));
                                }
                            });
                        }
                    });
            });
        if let Some(item) = jump {
            self.jump_to_outline_item(item);
        }
    }

    pub(super) fn jump_to_outline_item(&mut self, item: OutlineItem) {
        if !item.path.as_os_str().is_empty()
            && self.file.as_ref() != Some(&item.path)
            && item.path.exists()
        {
            self.open_path(item.path.clone());
        }
        if self.file.as_ref() == Some(&item.path) || item.path.as_os_str().is_empty() || !item.path.exists() {
            self.clear_extra_cursors();
            self.selection_anchor = None;
            self.row = item.row.min(self.lines.len().saturating_sub(1));
            self.col = item.col.min(self.line_len(self.row));
            self.clamp_cursor();
            self.cursor_follow_pending = true;
            self.editor_focus_pending = true;
            self.status = format!("Outline: {} (line {})", item.name, self.row + 1);
        }
    }

    // Breadcrumbs helpers ---------------------------------------------------

    pub(super) fn breadcrumb_symbol_items(&mut self) -> Vec<(usize, String)> {
        if self.v03.outline_lsp_symbols.is_empty()
            && self.lsp.has_active_document()
            && self.lsp.request_document_symbols()
        {
            self.v03.outline_lsp_requested = true;
            return Vec::new();
        }
        if self.v03.outline_lsp_symbols.is_empty() {
            return Vec::new();
        }
        let file = self.file.clone().unwrap_or_default();
        let active_uri = lsp::path_to_uri(&file);
        let active_path = canonical_or_self(&file);
        let mut symbols: Vec<(usize, usize, String)> = self
            .v03
            .outline_lsp_symbols
            .iter()
            .filter(|symbol| {
                symbol.location.uri.eq_ignore_ascii_case(&active_uri)
                    || lsp::uri_to_path(&symbol.location.uri)
                        .is_some_and(|path| canonical_or_self(&path) == active_path)
            })
            .map(|symbol| {
                (
                    symbol.location.position.line as usize,
                    symbol.depth,
                    symbol.name.clone(),
                )
            })
            .collect();
        symbols.sort_by_key(|(row, depth, _)| (*row, *depth));
        let mut chain: Vec<(usize, String)> = Vec::new();
        for (row, depth, name) in symbols {
            if row > self.row {
                break;
            }
            chain.truncate(depth);
            chain.push((row, name));
        }
        chain
    }

    pub(super) fn file_path_crumbs(&self) -> Vec<(PathBuf, String)> {
        let Some(file) = self.file.as_ref() else {
            return Vec::new();
        };
        let roots = self.workspace.roots();
        let mut crumbs = Vec::new();
        if let Some(root) = roots.iter().find(|root| file.starts_with(root)) {
            let depth = file
                .strip_prefix(root)
                .map(|relative| relative.components().count())
                .unwrap_or(0);
            let mut current = root.clone();
            if let Some(name) = root.file_name() {
                crumbs.push((current.clone(), name.to_string_lossy().into_owned()));
            }
            if depth > 1 {
                if let Ok(relative) = file.strip_prefix(root) {
                    for component in relative.components().take(depth - 1) {
                        current = current.join(component);
                        crumbs.push((
                            current.clone(),
                            component.as_os_str().to_string_lossy().into_owned(),
                        ));
                    }
                }
            }
        }
        crumbs
    }

    // Bookmarks -------------------------------------------------------------

    pub(super) fn toggle_bookmark(&mut self) {
        let path = self.file.clone();
        let row = self.row;
        let existing = self
            .v03
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.path == path && bookmark.row == row && !bookmark.temporary);
        if let Some(index) = existing {
            self.v03.bookmarks.remove(index);
            self.status = format!("Removed bookmark at line {}", row + 1);
            return;
        }
        let id = self.v03.bookmark_next_id;
        self.v03.bookmark_next_id = self.v03.bookmark_next_id.wrapping_add(1).max(1);
        let label = self
            .lines
            .get(row)
            .map(|line| line.trim().chars().take(60).collect::<String>())
            .unwrap_or_default();
        self.v03.bookmarks.push(Bookmark {
            id,
            path,
            row,
            col: self.col,
            label,
            temporary: false,
        });
        self.status = format!("Bookmarked line {}", row + 1);
    }

    pub(super) fn set_temporary_landmark(&mut self) {
        let path = self.file.clone();
        let row = self.row;
        let col = self.col;
        self.v03.bookmarks.retain(|bookmark| !bookmark.temporary);
        let id = self.v03.bookmark_next_id;
        self.v03.bookmark_next_id = self.v03.bookmark_next_id.wrapping_add(1).max(1);
        let label = self
            .lines
            .get(row)
            .map(|line| line.trim().chars().take(60).collect::<String>())
            .unwrap_or_default();
        self.v03.bookmarks.push(Bookmark {
            id,
            path,
            row,
            col,
            label,
            temporary: true,
        });
        self.status = format!("Temporary landmark set at line {}", row + 1);
    }

    pub(super) fn clear_temporary_landmarks(&mut self) {
        self.v03.bookmarks.retain(|bookmark| !bookmark.temporary);
        self.status = "Cleared temporary landmarks".to_owned();
    }

    pub(super) fn open_bookmark(&mut self, bookmark: &Bookmark) {
        if let Some(path) = bookmark.path.clone()
            && self.file.as_ref() != Some(&path)
        {
            self.open_path(path);
        }
        if bookmark.path.is_none() || self.file == bookmark.path {
            self.row = bookmark.row.min(self.lines.len().saturating_sub(1));
            self.col = bookmark.col.min(self.line_len(self.row));
            self.clamp_cursor();
            self.cursor_follow_pending = true;
            self.editor_focus_pending = true;
            self.status = format!("Jumped to bookmark at line {}", self.row + 1);
        }
    }

    pub(super) fn jump_bookmark(&mut self, delta: isize) {
        if self.v03.bookmarks.is_empty() {
            self.status = "No bookmarks in this workspace".to_owned();
            return;
        }
        let current = self
            .v03
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.path == self.file && bookmark.row == self.row);
        let len = self.v03.bookmarks.len() as isize;
        let next = match current {
            Some(index) => (index as isize + delta).rem_euclid(len) as usize,
            None if delta >= 0 => 0,
            None => (len - 1) as usize,
        };
        let bookmark = self.v03.bookmarks[next].clone();
        self.open_bookmark(&bookmark);
    }

    pub(super) fn show_bookmarks_panel(&mut self, ctx: &egui::Context) {
        if !self.v03.bookmark_panel_open {
            return;
        }
        let mut visible = true;
        let mut selected = None;
        let mut remove = None;
        egui::Window::new("Bookmarks")
            .open(&mut visible)
            .default_size([420.0, 300.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Toggle bookmark").clicked() {
                        self.toggle_bookmark();
                    }
                    if ui.button("Set landmark").clicked() {
                        self.set_temporary_landmark();
                    }
                    if ui.button("Clear landmarks").clicked() {
                        self.clear_temporary_landmarks();
                    }
                });
                ui.separator();
                if self.v03.bookmarks.is_empty() {
                    ui.label("No bookmarks. Use Toggle bookmark or Set temporary landmark.");
                }
                for (index, bookmark) in self.v03.bookmarks.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let response = ui.selectable_label(
                            false,
                            format!(
                                "{}  {}",
                                bookmark.display_label(),
                                trim_long(bookmark.label.clone(), 48)
                            ),
                        );
                        if response.clicked() {
                            selected = Some(bookmark.clone());
                        }
                        if ui.small_button("×").clicked() {
                            remove = Some(index);
                        }
                    });
                }
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.v03.bookmark_panel_open = visible;
        if let Some(bookmark) = selected {
            self.open_bookmark(&bookmark);
        }
        if let Some(index) = remove {
            if index < self.v03.bookmarks.len() {
                self.v03.bookmarks.remove(index);
            }
        }
    }

    // Index and symbols -----------------------------------------------------

    pub(super) fn rebuild_index_async(&mut self) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            self.v03.index = WorkspaceIndex::default();
            return;
        }
        self.v03.index_job = Some(pickers::SearchJob::spawn(move |cancel| {
            let mut index = WorkspaceIndex::default();
            index
                .rebuild(&roots, Some(cancel))
                .map_err(|error| error.to_string())?;
            Ok(index)
        }));
    }

    pub(super) fn poll_index_jobs(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.v03.index_job.as_ref().and_then(pickers::SearchJob::poll) {
            self.v03.index_job = None;
            match result {
                Ok(index) => {
                    self.status = format!("Indexed {} files", index.files().len());
                    self.v03.index = index;
                }
                Err(error) => self.status = format!("Indexing failed: {error}"),
            }
            ctx.request_repaint();
        }
        if let Some(result) = self.v03.symbol_job.as_ref().and_then(pickers::SearchJob::poll) {
            self.v03.symbol_job = None;
            match result {
                Ok((index, symbols)) => {
                    let count = symbols.len();
                    self.v03.index = index;
                    self.v03.symbol_results = symbols;
                    self.status = format!("Found {count} workspace symbols");
                }
                Err(error) => self.status = format!("Symbol search failed: {error}"),
            }
            ctx.request_repaint();
        }
        if let Some(result) = self.v03.search_editor_job.as_ref().and_then(pickers::SearchJob::poll) {
            self.v03.search_editor_job = None;
            match result {
                Ok(results) => {
                    let count: usize = results.files.iter().map(|file| file.matches.len()).sum();
                    self.status = format!(
                        "Search editor: {count} match(es) in {} file(s)",
                        results.files.len()
                    );
                    self.v03.search_editor.results = Some(results);
                }
                Err(error) => self.status = format!("Search editor: {error}"),
            }
            ctx.request_repaint();
        }
        if self.v03.index_job.is_some()
            || self.v03.symbol_job.is_some()
            || self.v03.search_editor_job.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    pub(super) fn search_workspace_symbols_async(&mut self, query: String) {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            self.v03.symbol_results.clear();
            return;
        }
        self.v03.symbol_results.clear();
        let mut index = self.v03.index.clone();
        self.v03.symbol_job = Some(pickers::SearchJob::spawn(move |cancel| {
            let mut index = std::mem::take(&mut index);
            if index.roots() != roots.as_slice() {
                index
                    .rebuild(&roots, Some(cancel))
                    .map_err(|error| error.to_string())?;
            } else {
                index
                    .refresh(Some(cancel))
                    .map_err(|error| error.to_string())?;
            }
            let symbols = index.search_symbols(&query, 500);
            Ok((index, symbols))
        }));
    }

    // Search editor ---------------------------------------------------------

    pub(super) fn open_search_editor(&mut self) {
        self.v03.search_editor.open = true;
        self.v03.search_editor.focus_pending = true;
        if self.v03.search_editor.query.is_empty() && !self.find_files_query.is_empty() {
            self.v03.search_editor.query = self.find_files_query.clone();
        }
        self.find_files_open = false;
        self.quick_open_open = false;
        self.close_search();
        self.lsp.close_completion();
    }

    pub(super) fn search_editor_active_selection(&self) -> Option<(PathBuf, usize, usize, usize, usize)> {
        let path = self.file.clone()?;
        let (start, end) = self.selection_range()?;
        if start == end {
            return None;
        }
        Some((path, start.row, start.col, end.row, end.col))
    }

    pub(super) fn run_search_editor(&mut self) {
        let roots = self.picker_roots().unwrap_or_default();
        if roots.is_empty() {
            self.status = "Search editor: Open a workspace folder first".into();
            return;
        }
        let editor = &self.v03.search_editor;
        let query = editor.query.clone();
        if query.is_empty() {
            self.status = "Search editor: Enter a query".into();
            return;
        }
        let replacement = editor.replacement.clone();
        let options = SearchFileOptions {
            regex: editor.regex,
            case_sensitive: editor.case_sensitive,
            whole_word: editor.whole_word,
            multiline: editor.multiline,
        };
        let include = if editor.include.trim().is_empty() {
            self.config.search_include.clone()
        } else {
            editor.include.clone()
        };
        let exclude = if editor.exclude.trim().is_empty() {
            self.config.search_exclude.clone()
        } else {
            editor.exclude.clone()
        };
        let open_only = editor.open_editors_only;
        let selection = if editor.selection_only {
            self.search_editor_active_selection()
        } else {
            None
        };
        if editor.selection_only && selection.is_none() {
            self.status = "Search editor: Select text in the active editor or turn off selection scope".into();
            return;
        }
        let selection_scope = editor.selection_only;
        let open_buffers = self.replacement_open_buffers();
        let query_trimmed = query.trim().to_owned();
        {
            let queries = &mut self.v03.search_editor.queries;
            queries.retain(|item| item != &query);
            queries.insert(0, query.clone());
            queries.truncate(20);
            self.find_files_query = query_trimmed;
        }
        let open_buffers_for_job = open_buffers.clone();
        let roots_for_job = roots.clone();
        self.v03.search_editor.results = None;
        self.v03.search_editor_job = Some(pickers::SearchJob::spawn(move |cancel| {
            build_search_editor_results(
                roots_for_job,
                query,
                replacement,
                options,
                include,
                exclude,
                open_buffers_for_job,
                open_only,
                selection,
                selection_scope,
                Some(cancel),
            )
        }));
    }

    pub(super) fn apply_search_editor_results(&mut self) -> Result<usize, String> {
        let results = self
            .v03
            .search_editor
            .results
            .clone()
            .ok_or("Run the search first")?;
        if results.roots != self.workspace.roots() {
            return Err("Workspace changed; run the search again".into());
        }
        let mut prepared = Vec::new();
        let mut total = 0;
        for file in &results.files {
            let selected: Vec<&SearchEditorMatch> = file
                .matches
                .iter()
                .filter(|item| item.selected)
                .collect();
            if selected.is_empty() {
                continue;
            }
            let disk = fs::read_to_string(&file.path).map_err(|error| {
                format!("Cannot read {}: {error}", file.path.display())
            })?;
            if disk != file.disk {
                return Err(format!(
                    "{} changed since preview; run the search again",
                    file.path.display()
                ));
            }
            let open = self
                .tabs
                .iter()
                .find(|(_, document)| document.file.as_ref() == Some(&file.path));
            let current = match open {
                Some((_, document)) => document.to_text(),
                None => disk.clone(),
            };
            if current != file.original {
                return Err(format!(
                    "{} changed since preview; run the search again",
                    file.path.display()
                ));
            }
            let mut offsets: Vec<&SearchEditorMatch> = selected;
            offsets.sort_by(|left, right| right.byte_start.cmp(&left.byte_start));
            let mut updated = current.clone();
            for item in &offsets {
                if item.byte_end > updated.len() || item.byte_start > item.byte_end {
                    return Err("Match offsets are stale; run the search again".into());
                }
                updated.replace_range(item.byte_start..item.byte_end, &item.replacement);
            }
            total += offsets.len();
            prepared.push((
                file.path.clone(),
                file.original.clone(),
                open.map(|(index, _)| index),
                updated,
            ));
        }
        if total == 0 {
            return Err("Select at least one match".into());
        }
        let original_active = self.tabs.active_index();
        let mut undo_entries = Vec::new();
        for (path, original, index, updated) in prepared {
            if let Some(index) = index {
                self.switch_active_tab(index);
            } else {
                self.store_active_syntax_state();
                self.tabs.new_tab();
                self.load_active_syntax_state();
                *self.tabs.active_mut() =
                    Document::new(Some(path.clone()), original.clone(), String::new());
            }
            self.reset_search_for_active_document();
            self.undo_group_active = false;
            self.record_undo();
            self.tabs.active_mut().lines =
                Document::new(None, updated, String::new()).lines;
            self.clamp_cursor();
            self.changed();
            self.tabs.active_mut().preview = false;
            undo_entries.push((self.file.clone(), original));
        }
        self.switch_active_tab(original_active);
        self.reset_search_for_active_document();
        self.v03
            .replace_undo
            .push(WorkspaceReplaceUndo { entries: undo_entries });
        Ok(total)
    }

    pub(super) fn undo_last_workspace_replace(&mut self) -> bool {
        let Some(undo) = self.v03.replace_undo.pop() else {
            self.status = "No workspace replace to undo".to_owned();
            return false;
        };
        let original_active = self.tabs.active_index();
        let mut restored = 0;
        for (path, content) in undo.entries {
            let index = self
                .tabs
                .iter()
                .find(|(_, document)| document.file == path)
                .map(|(index, _)| index);
            if let Some(index) = index {
                self.switch_active_tab(index);
                self.undo_group_active = false;
                self.record_undo();
                self.tabs.active_mut().lines =
                    Document::new(None, content, String::new()).lines;
                self.clamp_cursor();
                self.changed();
                restored += 1;
            }
        }
        self.switch_active_tab(original_active);
        self.reset_search_for_active_document();
        self.status = format!("Undid workspace replace in {restored} file(s)");
        restored > 0
    }

    pub(super) fn show_search_editor(&mut self, ctx: &egui::Context) {
        if !self.v03.search_editor.open {
            return;
        }
        let mut visible = true;
        let mut run = false;
        let mut apply = false;
        let mut undo = false;
        let mut open_result = None;
        let palette = self.palette;
        egui::Window::new("Search editor")
            .open(&mut visible)
            .default_size([760.0, 520.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Query");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.v03.search_editor.query)
                            .desired_width(360.0)
                            .hint_text("Text or regex"),
                    );
                    add_text_edit_context_menu(&response, ctx, &self.v03.search_editor.query);
                    if self.v03.search_editor.focus_pending {
                        response.request_focus();
                        self.v03.search_editor.focus_pending = false;
                    }
                    if response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                        run = true;
                    }
                    if ui.button("Search").clicked() {
                        run = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Replace");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.v03.search_editor.replacement)
                            .desired_width(360.0)
                            .hint_text("Replacement (supports $1, ${name})"),
                    );
                    add_text_edit_context_menu(&response, ctx, &self.v03.search_editor.replacement);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.v03.search_editor.regex, "Regex");
                    ui.checkbox(&mut self.v03.search_editor.case_sensitive, "Case");
                    ui.checkbox(&mut self.v03.search_editor.whole_word, "Whole word");
                    ui.checkbox(&mut self.v03.search_editor.multiline, "Multiline");
                    ui.checkbox(&mut self.v03.search_editor.open_editors_only, "Open editors");
                    ui.checkbox(&mut self.v03.search_editor.selection_only, "Selection");
                    ui.checkbox(&mut self.v03.search_editor.show_decorations, "Decorations");
                });
                ui.horizontal(|ui| {
                    ui.label("Include");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.v03.search_editor.include)
                            .desired_width(170.0)
                            .hint_text("*.rs, src/**"),
                    );
                    ui.label("Exclude");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.v03.search_editor.exclude)
                            .desired_width(170.0)
                            .hint_text("*.min.js, dist/**"),
                    );
                });
                if !self.v03.search_editor.queries.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Recent:").small().color(self.palette.muted),
                        );
                        let queries = self.v03.search_editor.queries.clone();
                        for (index, query) in queries.into_iter().enumerate() {
                            if ui
                                .small_button(trim_long(query.clone(), 24))
                                .clicked()
                            {
                                self.v03.search_editor.query = query;
                                run = true;
                            }
                            if self.v03.search_editor.queries.len() > 8 && index >= 7 {
                                break;
                            }
                        }
                    });
                }
                ui.separator();
                if self.v03.search_editor_job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Searching...");
                    });
                }
                if let Some(results) = self.v03.search_editor.results.as_mut() {
                    let total: usize = results.files.iter().map(|file| file.matches.len()).sum();
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{total} match(es) in {} file(s); {} binary skipped",
                            results.files.len(),
                            results.skipped_binary
                        ));
                        if ui.button("Apply selected to tabs").clicked() {
                            apply = true;
                        }
                        if ui.button("Undo last workspace replace").clicked() {
                            undo = true;
                        }
                    });
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for file in &mut results.files {
                                let label = results
                                    .roots
                                    .iter()
                                    .find_map(|root| file.path.strip_prefix(root).ok())
                                    .unwrap_or(&file.path)
                                    .display()
                                    .to_string();
                                ui.strong(label);
                                for item in &mut file.matches {
                                    ui.horizontal(|ui| {
                                        ui.checkbox(
                                            &mut item.selected,
                                            format!(
                                                "{}:{}",
                                                item.start_row + 1,
                                                item.start_col + 1
                                            ),
                                        );
                                        if ui
                                            .link(trim_long(item.preview.clone(), 90))
                                            .clicked()
                                        {
                                            open_result = Some((
                                                file.path.clone(),
                                                item.start_row,
                                                item.start_col,
                                            ));
                                        }
                                        if !item.replacement.is_empty() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "→ {}",
                                                    trim_long(item.replacement.clone(), 40)
                                                ))
                                                .color(palette.insert),
                                            );
                                        }
                                    });
                                }
                            }
                        });
                }
                if let Some(error) = self.search_editor_error() {
                    ui.label(RichText::new(error).color(palette.error));
                }
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        let mut messages = Vec::new();
        if run {
            self.run_search_editor();
        }
        if apply {
            match self.apply_search_editor_results() {
                Ok(count) => {
                    messages.push(format!(
                        "Applied {count} replacement(s) to tabs; save to keep changes"
                    ));
                    self.v03.search_editor.results = None;
                }
                Err(error) => messages.push(format!("Search editor: {error}")),
            }
        }
        if undo {
            self.undo_last_workspace_replace();
        }
        if let Some((path, row, col)) = open_result {
            self.open_path(path);
            self.row = row.min(self.lines.len().saturating_sub(1));
            self.col = col.min(self.line_len(self.row));
            self.clamp_cursor();
            self.cursor_follow_pending = true;
        }
        for message in messages {
            self.status = message;
        }
        self.v03.search_editor.open = visible;
        if !visible {
            self.v03.search_editor_job = None;
        }
    }

    fn search_editor_error(&self) -> Option<String> {
        if self.v03.search_editor.results.is_some() || self.v03.search_editor_job.is_some() {
            return None;
        }
        let query = &self.v03.search_editor.query;
        if query.is_empty() || !self.v03.search_editor.regex {
            return None;
        }
        let options = SearchFileOptions {
            regex: true,
            case_sensitive: self.v03.search_editor.case_sensitive,
            whole_word: self.v03.search_editor.whole_word,
            multiline: self.v03.search_editor.multiline,
        };
        workspace::build_search_regex(query, options).err()
    }

    // Closed tabs, pinning, groups -----------------------------------------

    pub(super) fn capture_closed_tab(&mut self, index: usize, still_modified: bool) {
        let Some((_, document)) = self.tabs.iter().find(|(i, _)| *i == index) else {
            return;
        };
        let closed = ClosedTab {
            path: document.file.clone(),
            recovery_name: document.recovery_name.clone(),
            content: document.to_text(),
            row: document.row,
            col: document.col,
            scroll_row: document.scroll_row,
            scroll_col: document.scroll_col,
            modified: still_modified && document.modified,
            encoding: document.encoding,
            line_ending: document.line_ending,
            pinned: document.pinned,
            group: document.group,
        };
        self.v03.closed_tabs.push(closed);
        if self.v03.closed_tabs.len() > 50 {
            self.v03.closed_tabs.remove(0);
        }
    }

    pub(super) fn reopen_closed_tab(&mut self) {
        let Some(closed) = self.v03.closed_tabs.pop() else {
            self.status = "No recently closed tab to reopen".to_owned();
            return;
        };
        self.store_active_syntax_state();
        let mut document = Document::new(
            closed.path.clone(),
            closed.content,
            "Reopened closed tab".to_owned(),
        );
        document.recovery_name = closed.recovery_name;
        document.encoding = closed.encoding;
        document.line_ending = closed.line_ending;
        document.modified = closed.modified;
        document.row = closed.row;
        document.col = closed.col;
        document.scroll_row = closed.scroll_row;
        document.display_scroll_row = closed.scroll_row as f32;
        document.scroll_col = closed.scroll_col;
        document.pinned = closed.pinned;
        document.group = closed.group;
        if self.tabs.len() == 1
            && self.tabs.active().file.is_none()
            && !self.tabs.active().modified
            && self.tabs.active().lines == [String::new()]
        {
            *self.tabs.active_mut() = document;
        } else {
            let index = self.tabs.new_tab();
            *self.tabs.active_mut() = document;
            self.tabs.switch(index);
        }
        clamp_document_cursor(self.tabs.active_mut());
        self.load_active_syntax_state();
        self.adopt_active_tab_in_split();
        self.lsp_document_sync_needed = true;
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        self.tabs.active_mut().preview = false;
        self.status = "Reopened closed tab".to_owned();
    }

    pub(super) fn toggle_pin_active_tab(&mut self) {
        let index = self.tabs.active_index();
        let pinned = !self.tabs.active().pinned;
        self.tabs.set_pinned(index, pinned);
        self.status = format!(
            "{} tab",
            if pinned {
                "Pinned"
            } else {
                "Unpinned"
            }
        );
    }

    pub(super) fn promote_active_preview_tab(&mut self) {
        let index = self.tabs.active_index();
        if self.tabs.active().preview {
            self.tabs.promote_preview(index);
        }
    }

    pub(super) fn close_tab_indices(&mut self, indices: Vec<usize>) -> usize {
        if indices.is_empty() {
            return 0;
        }
        self.store_active_syntax_state();
        let mut closed_ids = Vec::new();
        for index in &indices {
            if let Some((_, document)) = self.tabs.iter().find(|(i, _)| i == index) {
                closed_ids.push(document.recovery_name.clone());
            }
            self.capture_closed_tab(*index, false);
        }
        let removed = self.tabs.close_indices(indices);
        for (_, document) in &removed {
            self.tab_syntax.remove(&document.recovery_name);
        }
        for id in closed_ids {
            self.tab_syntax.remove(&id);
            if let Some(state) = self.tab_syntax.get(&id) {
                let _ = state;
            }
        }
        self.load_active_syntax_state();
        self.repair_split_after_tab_close();
        self.lsp_document_sync_needed = true;
        self.focus_initialized = false;
        self.reset_search_for_active_document();
        removed.len()
    }

    pub(super) fn close_other_tabs(&mut self) {
        let active = self.tabs.active_index();
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(index, document)| *index != active && !document.modified)
            .map(|(index, _)| index)
            .collect();
        let skipped = self
            .tabs
            .iter()
            .filter(|(index, document)| *index != active && document.modified)
            .count();
        let closed = self.close_tab_indices(indices);
        self.status = if skipped > 0 {
            format!("Closed {closed} tab(s); {skipped} unsaved tab(s) kept open")
        } else {
            format!("Closed {closed} other tab(s)")
        };
    }

    pub(super) fn close_tabs_to_right(&mut self) {
        let active = self.tabs.active_index();
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(index, document)| *index > active && !document.modified)
            .map(|(index, _)| index)
            .collect();
        let skipped = self
            .tabs
            .iter()
            .filter(|(index, document)| *index > active && document.modified)
            .count();
        let closed = self.close_tab_indices(indices);
        self.status = if skipped > 0 {
            format!("Closed {closed} tab(s) to the right; {skipped} unsaved kept")
        } else {
            format!("Closed {closed} tab(s) to the right")
        };
    }

    pub(super) fn close_saved_tabs(&mut self) {
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .filter(|(_, document)| document.file.is_some() && !document.modified)
            .map(|(index, _)| index)
            .collect();
        let closed = self.close_tab_indices(indices);
        self.status = format!("Closed {closed} saved tab(s)");
    }

    pub(super) fn move_active_tab(&mut self, delta: isize) {
        let from = self.tabs.active_index();
        let len = self.tabs.len();
        if len < 2 {
            return;
        }
        let to = (from as isize + delta).clamp(0, len as isize - 1) as usize;
        if self.tabs.reorder(from, to) {
            self.status = format!("Moved tab to position {}", to + 1);
        }
    }

    pub(super) fn set_active_tab_group(&mut self, group: u8) {
        let index = self.tabs.active_index();
        self.tabs.set_group(index, group);
        self.status = if group == 0 {
            "Tab group: none".to_owned()
        } else {
            format!("Tab group: {group}")
        };
    }

    pub(super) fn sticky_tab_label(&self, index: usize, many: bool, duplicate_names: bool) -> String {
        let Some((_, document)) = self.tabs.iter().find(|(i, _)| *i == index) else {
            return String::new();
        };
        let title = document.title();
        if !many && !duplicate_names {
            return title;
        }
        let Some(path) = document.file.as_deref() else {
            return title;
        };
        let relative = self
            .workspace
            .roots()
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())
            .unwrap_or(path);
        let components: Vec<String> = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        if components.len() <= 1 {
            return title;
        }
        let take = components.len().min(2);
        let prefix = components[components.len() - take..].join("/");
        let star = if document.modified { " •" } else { "" };
        let pin = if document.pinned { "♢ " } else { "" };
        format!("{pin}{prefix}{star}")
    }

    /// Applies a split layout preset, reusing open tabs or creating one if needed.
    pub(super) fn apply_layout_preset(&mut self, preset: SplitLayoutPreset) {
        match preset {
            SplitLayoutPreset::Single => {
                self.split = None;
                self.split_picker_pending = false;
                self.status = "Layout preset: single editor".to_owned();
            }
            SplitLayoutPreset::VerticalSplit | SplitLayoutPreset::HorizontalSplit => {
                let vertical = preset == SplitLayoutPreset::VerticalSplit;
                if self.split.is_none() {
                    self.toggle_split_editor();
                    self.split_picker_pending = false;
                    self.quick_open_open = false;
                    self.quick_open_job = None;
                }
                if let Some(split) = &mut self.split {
                    split.vertical = vertical;
                }
                self.status = format!("Layout preset: {}", preset.label());
            }
        }
    }

    // Bookmarks persistence helpers ----------------------------------------

    pub(super) fn bookmarks_to_session(&self) -> Vec<SessionBookmark> {
        let roots = self.workspace.roots();
        self.v03
            .bookmarks
            .iter()
            .filter(|bookmark| {
                bookmark
                    .path
                    .as_ref()
                    .is_none_or(|path| roots.iter().any(|root| path.starts_with(root)))
            })
            .map(|bookmark| SessionBookmark {
                path: bookmark.path.clone(),
                row: bookmark.row,
                col: bookmark.col,
                label: bookmark.label.clone(),
                temporary: bookmark.temporary,
            })
            .collect()
    }

    pub(super) fn load_bookmarks_from_session(&mut self, bookmarks: Vec<SessionBookmark>) {
        self.v03.bookmarks = bookmarks
            .into_iter()
            .map(|bookmark| {
                let id = self.v03.bookmark_next_id;
                self.v03.bookmark_next_id = self.v03.bookmark_next_id.wrapping_add(1).max(1);
                Bookmark {
                    id,
                    path: bookmark.path,
                    row: bookmark.row,
                    col: bookmark.col,
                    label: bookmark.label,
                    temporary: bookmark.temporary,
                }
            })
            .collect();
    }

    pub(super) fn search_editor_matches_for(&self, path: Option<&Path>, lines: &[String]) -> Vec<search::TextMatch> {
        if !self.v03.search_editor.show_decorations {
            return Vec::new();
        }
        let Some(path) = path else {
            return Vec::new();
        };
        let Some(results) = self.v03.search_editor.results.as_ref() else {
            return Vec::new();
        };
        let mut offsets = Vec::new();
        for file in &results.files {
            if file.path == path {
                for item in &file.matches {
                    offsets.push(search::TextMatch {
                        start: CursorPosition {
                            row: item.start_row.min(lines.len().saturating_sub(1)),
                            col: item.start_col,
                        },
                        end: CursorPosition {
                            row: item.end_row.min(lines.len().saturating_sub(1)),
                            col: item.end_col,
                        },
                    });
                }
            }
        }
        offsets
    }
    pub(super) fn open_new_window(&mut self) {
        let exe = match env::current_exe() {
            Ok(exe) => exe,
            Err(error) => {
                self.status = format!("Could not locate Nova executable: {error}");
                return;
            }
        };
        let mut command = std::process::Command::new(exe);
        if let Some(root) = self.workspace.root() {
            command.arg(root);
        }
        match command.spawn() {
            Ok(_) => self.status = "Opened new Nova window".to_owned(),
            Err(error) => self.status = format!("Could not open new window: {error}"),
        }
    }

    pub(super) fn toggle_split_orientation(&mut self) {
        if let Some(split) = &mut self.split {
            split.vertical = !split.vertical;
            let label = if split.vertical { "side-by-side" } else { "stacked" };
            self.status = format!("Split orientation: {label}");
        } else {
            self.status = "Open a split editor first".to_owned();
        }
    }

    pub(super) fn toggle_split_minimize(&mut self) {
        let Some(split) = &mut self.split else {
            self.status = "Open a split editor first".to_owned();
            return;
        };
        if split.active_left {
            split.minimized_left = !split.minimized_left;
            if split.minimized_left {
                split.maximized_left = false;
                split.maximized_right = false;
            }
        } else {
            split.minimized_right = !split.minimized_right;
            if split.minimized_right {
                split.maximized_left = false;
                split.maximized_right = false;
            }
        }
        self.status = if split.minimized_left || split.minimized_right {
            "Split pane minimized".to_owned()
        } else {
            "Split pane restored".to_owned()
        };
    }

    pub(super) fn toggle_split_maximize(&mut self) {
        let Some(split) = &mut self.split else {
            self.status = "Open a split editor first".to_owned();
            return;
        };
        if split.active_left {
            split.maximized_left = !split.maximized_left;
            if split.maximized_left {
                split.maximized_right = false;
                split.minimized_left = false;
                split.minimized_right = false;
            }
        } else {
            split.maximized_right = !split.maximized_right;
            if split.maximized_right {
                split.maximized_left = false;
                split.minimized_left = false;
                split.minimized_right = false;
            }
        }
        self.status = if split.maximized_left || split.maximized_right {
            "Split pane maximized".to_owned()
        } else {
            "Split pane restored".to_owned()
        };
    }

    pub(super) fn reveal_active_in_explorer(&mut self) {
        let Some(path) = self.file.clone().or_else(|| self.workspace.root().map(Path::to_path_buf)) else {
            self.status = "Nothing to reveal in the explorer".to_owned();
            return;
        };
        self.explorer.reveal_path(&self.workspace, &path);
        if let Some(root) = self.workspace.root() {
            self.explorer.expand_root(root);
        }
        self.status = format!("Revealed {}", path.display());
    }
}

impl V03State {
    pub(super) fn sync_workspace_tab(&mut self, roots: &[PathBuf]) {
        if roots.is_empty() {
            return;
        }
        let normalized: Vec<PathBuf> = roots.iter().map(|root| canonical_or_self(root)).collect();
        if let Some(index) = self.workspace_tabs.iter().position(|tabs| {
            tabs.len() == normalized.len()
                && tabs
                    .iter()
                    .zip(&normalized)
                    .all(|(left, right)| canonical_or_self(left) == *right)
        }) {
            self.active_workspace_tab = index;
            return;
        }
        self.workspace_tabs.push(normalized);
        self.active_workspace_tab = self.workspace_tabs.len() - 1;
    }
}

pub(super) fn build_search_editor_results(
    roots: Vec<PathBuf>,
    query: String,
    replacement: String,
    options: SearchFileOptions,
    include: String,
    exclude: String,
    open_buffers: HashMap<PathBuf, String>,
    open_only: bool,
    selection: Option<(PathBuf, usize, usize, usize, usize)>,
    selection_scope: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<SearchEditorResults, String> {
    let regex = workspace::build_search_regex(&query, options)?;
    let filter = FileFilter::from_text(&include, &exclude);
    let mut workspace = Workspace::default();
    workspace
        .restore_roots(&roots)
        .map_err(|error| error.to_string())?;
    let mut paths = if open_only {
        open_buffers.keys().cloned().collect::<Vec<_>>()
    } else {
        workspace
            .files_cancellable(cancel)
            .map_err(|error| error.to_string())?
    };
    let mut filtered = Vec::new();
    for path in paths.drain(..) {
        let canonical = canonical_or_self(&path);
        if !roots.iter().any(|root| canonical.starts_with(root)) {
            continue;
        }
        if !filter.allows(&roots, &canonical) {
            continue;
        }
        if selection_scope {
            if let Some((selected_path, _, _, _, _)) = selection.as_ref() {
                if canonical != canonical_or_self(selected_path) {
                    continue;
                }
            }
        }
        filtered.push(canonical);
    }
    filtered.sort();
    filtered.dedup();
    let mut files = Vec::new();
    let mut skipped_binary = 0;
    let mut total = 0usize;
    for path in filtered {
        if cancel.is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err("Search cancelled".into());
        }
        let disk = match fs::read_to_string(&path) {
            Ok(text) if !text.contains('\0') => text,
            Ok(_) => {
                skipped_binary += 1;
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                skipped_binary += 1;
                continue;
            }
            Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
        };
        let original = open_buffers
            .get(&path)
            .cloned()
            .unwrap_or_else(|| disk.clone());
        let mut matches = Vec::new();
        let starts = line_starts(&original);
        for captures in regex.captures_iter(&original) {
            let Some(found) = captures.get(0) else { continue };
            if found.start() == found.end() {
                continue;
            }
            let (start_row, start_col) = byte_line_col(&original, found.start(), &starts);
            let (end_row, end_col) = byte_line_col(&original, found.end(), &starts);
            if let Some((_, sel_start_row, sel_start_col, sel_end_row, sel_end_col)) = selection.as_ref()
            {
                let starts_after = (start_row, start_col) >= (*sel_start_row, *sel_start_col);
                let ends_before = (end_row, end_col) <= (*sel_end_row, *sel_end_col);
                if !starts_after || !ends_before {
                    continue;
                }
            }
            let replacement_text = workspace::expand_capture_replacement(&captures, &replacement);
            let before_line = original
                .lines()
                .nth(start_row)
                .unwrap_or("")
                .trim()
                .chars()
                .take(120)
                .collect::<String>();
            matches.push(SearchEditorMatch {
                byte_start: found.start(),
                byte_end: found.end(),
                start_row,
                start_col,
                end_row,
                end_col,
                matched: found.as_str().to_owned(),
                replacement: replacement_text,
                preview: before_line,
                selected: true,
            });
            total += 1;
            if total > 10_000 {
                return Err("More than 10000 matches; narrow the search".into());
            }
        }
        if !matches.is_empty() {
            files.push(SearchEditorFile {
                path,
                original,
                disk,
                matches,
            });
        }
    }
    Ok(SearchEditorResults {
        roots,
        query,
        replacement,
        options,
        include,
        exclude,
        open_only,
        selection_scope,
        files,
        skipped_binary,
    })
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn byte_line_col(text: &str, byte: usize, starts: &[usize]) -> (usize, usize) {
    let line = match starts.binary_search(&byte) {
        Ok(index) => index,
        Err(index) => index.saturating_sub(1),
    };
    let start = starts.get(line).copied().unwrap_or(0);
    let end = byte.min(text.len());
    let column = if start <= end {
        text[start..end].chars().count()
    } else {
        0
    };
    (line, column)
}
