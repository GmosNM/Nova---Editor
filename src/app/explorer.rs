use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct ExplorerState {
    roots: Vec<PathBuf>,
    active_file: Option<PathBuf>,
    collapsed_roots: HashSet<PathBuf>,
    expanded: HashSet<PathBuf>,
    directories: HashMap<PathBuf, Result<Vec<WorkspaceEntry>, String>>,
    operation: Option<ExplorerOperation>,
    operation_name: String,
    focus_ids: HashSet<egui::Id>,
    root_id: Option<egui::Id>,
}

#[derive(Clone)]
enum ExplorerOperation {
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Delete(PathBuf),
}

impl ExplorerState {
    pub(super) fn operation_open(&self) -> bool {
        self.operation.is_some()
    }

    pub(super) fn has_keyboard_focus(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|memory| {
            memory
                .focused()
                .is_some_and(|id| self.focus_ids.contains(&id))
        })
    }

    pub(super) fn focus_root(&self, ctx: &egui::Context) -> bool {
        if let Some(id) = self.root_id {
            ctx.memory_mut(|memory| memory.request_focus(id));
            true
        } else {
            false
        }
    }

    fn begin_operation(&mut self, operation: ExplorerOperation) {
        self.operation_name = match &operation {
            ExplorerOperation::Rename(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.operation = Some(operation);
    }
}

enum TreeRow {
    Root {
        path: PathBuf,
        name: String,
        collapsed: bool,
    },
    Entry {
        entry: WorkspaceEntry,
        depth: usize,
    },
    Message {
        text: String,
        depth: usize,
        error: bool,
    },
}

enum PendingRow {
    Directory { path: PathBuf, depth: usize },
    Entry { entry: WorkspaceEntry, depth: usize },
}

impl ExplorerState {
    fn sync_roots(&mut self, roots: &[PathBuf], active_file: Option<&Path>) {
        if self.roots != roots {
            *self = Self {
                roots: roots.to_vec(),
                ..Self::default()
            };
        }
        if self.active_file.as_deref() == active_file {
            return;
        }
        self.active_file = active_file.map(Path::to_path_buf);
        if let Some(file) = active_file
            && let Some(root) = roots.iter().find(|root| file.starts_with(root))
        {
            let mut parent = file.parent();
            while let Some(path) = parent {
                if path == root || !path.starts_with(root) {
                    break;
                }
                self.expanded.insert(path.to_path_buf());
                parent = path.parent();
            }
        }
    }

    #[cfg(test)]
    fn sync(&mut self, root: Option<&Path>, active_file: Option<&Path>) {
        let roots: Vec<PathBuf> = root.map(Path::to_path_buf).into_iter().collect();
        self.sync_roots(&roots, active_file);
    }

    fn toggle(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_path_buf());
        }
    }

    fn rows_for_root(&mut self, workspace: &Workspace, root: &Path) -> Vec<TreeRow> {
        let mut rows = Vec::new();
        let mut pending = vec![PendingRow::Directory {
            path: root.to_path_buf(),
            depth: 0,
        }];
        while let Some(item) = pending.pop() {
            match item {
                PendingRow::Entry { entry, depth } => {
                    if entry.is_dir && self.expanded.contains(&entry.path) {
                        pending.push(PendingRow::Directory {
                            path: entry.path.clone(),
                            depth: depth + 1,
                        });
                    }
                    rows.push(TreeRow::Entry { entry, depth });
                }
                PendingRow::Directory { path, depth } => {
                    let result = self.directories.entry(path.clone()).or_insert_with(|| {
                        workspace.entries_in(&path).map_err(|error| error.to_string())
                    });
                    match result {
                        Ok(entries) if entries.is_empty() => rows.push(TreeRow::Message {
                            text: "Empty folder".to_owned(),
                            depth,
                            error: false,
                        }),
                        Ok(entries) => {
                            for entry in entries.iter().rev() {
                                pending.push(PendingRow::Entry {
                                    entry: entry.clone(),
                                    depth,
                                });
                            }
                        }
                        Err(error) => rows.push(TreeRow::Message {
                            text: format!("Cannot read folder: {error}"),
                            depth,
                            error: true,
                        }),
                    }
                }
            }
        }
        rows
    }

    fn visible_rows(&mut self, workspace: &Workspace) -> Vec<TreeRow> {
        let roots = self.roots.clone();
        let mut rows = Vec::new();
        for root in roots {
            let collapsed = self.collapsed_roots.contains(&root);
            let name = root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.display().to_string());
            rows.push(TreeRow::Root {
                path: root.clone(),
                name,
                collapsed,
            });
            if !collapsed {
                rows.extend(self.rows_for_root(workspace, &root));
            }
        }
        rows
    }

    #[cfg(test)]
    fn rows(&mut self, workspace: &Workspace) -> Vec<TreeRow> {
        let Some(root) = self.roots.first().cloned() else {
            return Vec::new();
        };
        self.rows_for_root(workspace, &root)
    }
}

enum WorkspaceTreeAction {
    AddFolder,
    RemoveFolder(PathBuf),
}

impl EditorApp {
    pub(super) fn refresh_explorer(&mut self) {
        self.explorer.directories.clear();
        self.request_git_refresh();
    }

    pub(super) fn show_explorer(&mut self, ui: &mut egui::Ui) -> (bool, bool) {
        let roots = self.workspace.roots().to_vec();
        self.explorer.focus_ids.clear();
        self.explorer.root_id = None;
        let active_file = self.file.clone();
        self.explorer.sync_roots(&roots, active_file.as_deref());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(
                RichText::new("EXPLORER")
                    .strong()
                    .size(11.0)
                    .color(self.palette.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("↻")
                    .on_hover_text("Refresh explorer")
                    .clicked()
                {
                    self.refresh_explorer();
                }
                if ui
                    .small_button("−")
                    .on_hover_text("Collapse folders")
                    .clicked()
                {
                    self.explorer.expanded.clear();
                }
                if ui
                    .small_button("+W")
                    .on_hover_text("Add folder to workspace")
                    .clicked()
                {
                    self.add_workspace_folder();
                }
                if let Some(root) = roots.first().cloned() {
                    if ui.small_button("+D").on_hover_text("New folder").clicked() {
                        self.explorer
                            .begin_operation(ExplorerOperation::NewFolder(root.clone()));
                    }
                    if ui.small_button("+F").on_hover_text("New file").clicked() {
                        self.explorer
                            .begin_operation(ExplorerOperation::NewFile(root));
                    }
                }
            });
        });
        ui.add_space(6.0);
        ui.separator();

        let Some(root) = roots.first().cloned() else {
            ui.add_space(16.0);
            ui.label(
                RichText::new("No folder open")
                    .small()
                    .color(self.palette.muted),
            );
            ui.add_space(6.0);
            let open_workspace = ui.button("Open Folder").clicked();
            let open_file = ui.button("Open File").clicked();
            return (open_workspace, open_file);
        };

        let rows = self.explorer.visible_rows(&self.workspace);
        let mut selected = None;
        let mut pending_workspace_action = None;
        let available = ui.available_rect_before_wrap();
        let rows_bottom = (available.top() + rows.len() as f32 * 24.0).min(available.bottom());
        let empty_rect = egui::Rect::from_min_max(
            Pos2::new(available.left(), rows_bottom),
            available.right_bottom(),
        );
        let empty_area = ui.interact(
            empty_rect,
            ui.next_auto_id().with("explorer-empty-area"),
            Sense::click(),
        );
        empty_area.context_menu(|ui| {
            if ui.button("New file").clicked() {
                self.explorer
                    .begin_operation(ExplorerOperation::NewFile(root.clone()));
                ui.close();
            }
            if ui.button("New folder").clicked() {
                self.explorer
                    .begin_operation(ExplorerOperation::NewFolder(root.clone()));
                ui.close();
            }
            if ui.button("Add folder to workspace...").clicked() {
                pending_workspace_action = Some(WorkspaceTreeAction::AddFolder);
                ui.close();
            }
        });
        let tree_salt = self.explorer.roots.clone();
        egui::ScrollArea::vertical()
            .id_salt(("explorer-tree", tree_salt))
            .auto_shrink([false, false])
            .show_rows(ui, 24.0, rows.len(), |ui, range| {
                for row in &rows[range] {
                    match row {
                        TreeRow::Root {
                            path,
                            name,
                            collapsed,
                        } => {
                            let root_path = path.clone();
                            let label = format!(
                                "{}  {}",
                                if *collapsed { "▸" } else { "▾" },
                                name
                            );
                            let root_response = ui
                                .add_sized(
                                    [ui.available_width(), 24.0],
                                    egui::Button::new(
                                        RichText::new(label).strong().color(self.palette.text),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(
                                    path.display()
                                        .to_string()
                                        .trim_start_matches("\\\\?\\")
                                        .to_owned(),
                                );
                            if self.explorer.root_id.is_none() {
                                self.explorer.root_id = Some(root_response.id);
                            }
                            self.explorer.focus_ids.insert(root_response.id);
                            root_response.context_menu(|ui| {
                                if ui.button("New file").clicked() {
                                    self.explorer.begin_operation(
                                        ExplorerOperation::NewFile(root_path.clone()),
                                    );
                                    ui.close();
                                }
                                if ui.button("New folder").clicked() {
                                    self.explorer.begin_operation(
                                        ExplorerOperation::NewFolder(root_path.clone()),
                                    );
                                    ui.close();
                                }
                                if ui.button("Add folder to workspace...").clicked() {
                                    pending_workspace_action =
                                        Some(WorkspaceTreeAction::AddFolder);
                                    ui.close();
                                }
                                if ui.button("Remove folder from workspace").clicked() {
                                    pending_workspace_action =
                                        Some(WorkspaceTreeAction::RemoveFolder(root_path.clone()));
                                    ui.close();
                                }
                            });
                            if root_response.clicked() {
                                if *collapsed {
                                    self.explorer.collapsed_roots.remove(path);
                                } else {
                                    self.explorer.collapsed_roots.insert(path.clone());
                                }
                            }
                        }
                        TreeRow::Entry { entry, depth } => {
                            let selected_file = active_file.as_ref() == Some(&entry.path);
                            let decoration = if entry.is_dir {
                                None
                            } else {
                                self.git_decoration(&entry.path).cloned()
                            };
                            let unsaved = !entry.is_dir
                                && self.tabs.iter().any(|(_, document)| {
                                    document.file.as_ref() == Some(&entry.path) && document.modified
                                });
                            let expanded = self.explorer.expanded.contains(&entry.path);
                            let (rect, response) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 24.0),
                                Sense::click(),
                            );
                            self.explorer.focus_ids.insert(response.id);
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    ui.is_enabled(),
                                    format!(
                                        "{} {}",
                                        if entry.is_dir { "Folder" } else { "File" },
                                        entry.name
                                    ),
                                )
                            });
                            response.context_menu(|ui| {
                                if entry.is_dir {
                                    if ui.button("New file").clicked() {
                                        self.explorer.begin_operation(ExplorerOperation::NewFile(
                                            entry.path.clone(),
                                        ));
                                        ui.close();
                                    }
                                    if ui.button("New folder").clicked() {
                                        self.explorer.begin_operation(
                                            ExplorerOperation::NewFolder(entry.path.clone()),
                                        );
                                        ui.close();
                                    }
                                }
                                if ui.button("Rename").clicked() {
                                    self.explorer.begin_operation(ExplorerOperation::Rename(
                                        entry.path.clone(),
                                    ));
                                    ui.close();
                                }
                                if ui.button("Delete...").clicked() {
                                    self.explorer.begin_operation(ExplorerOperation::Delete(
                                        entry.path.clone(),
                                    ));
                                    ui.close();
                                }
                            });
                            let painter = ui.painter().with_clip_rect(rect);
                            if selected_file || response.hovered() {
                                painter.rect_filled(
                                    rect,
                                    0.0,
                                    if selected_file {
                                        self.palette.selection
                                    } else {
                                        self.palette.surface
                                    },
                                );
                            }
                            if selected_file {
                                painter.rect_filled(
                                    Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())),
                                    0.0,
                                    self.palette.accent,
                                );
                            }
                            for level in 0..*depth {
                                let x = rect.left() + 17.0 + level as f32 * 14.0;
                                painter.line_segment(
                                    [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                                    Stroke::new(1.0, self.palette.border),
                                );
                            }
                            let x = rect.left() + 10.0 + *depth as f32 * 14.0;
                            let y = rect.center().y;
                            if entry.is_dir {
                                painter.text(
                                    Pos2::new(x, y),
                                    Align2::LEFT_CENTER,
                                    if expanded { "▾" } else { "▸" },
                                    FontId::proportional(14.0),
                                    self.palette.muted,
                                );
                            }
                            let (icon, icon_color) = if entry.is_dir {
                                ("DIR", self.palette.accent)
                            } else {
                                workspace_entry_icon(entry)
                            };
                            painter.text(
                                Pos2::new(x + 15.0, y),
                                Align2::LEFT_CENTER,
                                icon,
                                FontId::monospace(10.0),
                                icon_color,
                            );
                            let badge_width = if decoration.is_some() || unsaved {
                                42.0
                            } else {
                                0.0
                            };
                            ui.painter()
                                .with_clip_rect(Rect::from_min_max(
                                    rect.min,
                                    Pos2::new(
                                        (rect.right() - badge_width).max(rect.left()),
                                        rect.bottom(),
                                    ),
                                ))
                                .text(
                                    Pos2::new(x + 44.0, y),
                                    Align2::LEFT_CENTER,
                                    &entry.name,
                                    FontId::proportional(13.0),
                                    self.palette.text,
                                );
                            if let Some(item) = &decoration {
                                painter.text(
                                    Pos2::new(rect.right() - 8.0, y),
                                    Align2::RIGHT_CENTER,
                                    &item.label,
                                    FontId::monospace(11.0),
                                    item.color,
                                );
                            }
                            if unsaved {
                                painter.text(
                                    Pos2::new(
                                        rect.right()
                                            - if decoration.is_some() { 33.0 } else { 8.0 },
                                        y,
                                    ),
                                    Align2::RIGHT_CENTER,
                                    "•",
                                    FontId::proportional(12.0),
                                    self.palette.text,
                                );
                            }
                            if response
                                .on_hover_ui(|ui| {
                                    show_workspace_entry_tooltip(ui, entry, &self.palette);
                                    if let Some(item) = &decoration {
                                        ui.label(&item.description);
                                    }
                                    if unsaved {
                                        ui.label("Unsaved editor changes");
                                    }
                                })
                                .clicked()
                            {
                                selected = Some(entry.clone());
                            }
                        }

                        TreeRow::Message { text, depth, error } => {
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 24.0),
                                Sense::hover(),
                            );
                            ui.painter().with_clip_rect(rect).text(
                                Pos2::new(
                                    rect.left() + 25.0 + *depth as f32 * 14.0,
                                    rect.center().y,
                                ),
                                Align2::LEFT_CENTER,
                                text,
                                FontId::proportional(12.0),
                                if *error {
                                    Color32::LIGHT_RED
                                } else {
                                    self.palette.muted
                                },
                            );
                        }
                    }
                }
            });
        match pending_workspace_action {
            Some(WorkspaceTreeAction::AddFolder) => self.add_workspace_folder(),
            Some(WorkspaceTreeAction::RemoveFolder(path)) => {
                self.remove_workspace_folder(&path)
            }
            None => {}
        }
        if let Some(entry) = selected {
            if entry.is_dir {
                self.explorer.toggle(&entry.path);
            } else {
                self.open_path(entry.path);
            }
        }
        self.show_explorer_operation(ui.ctx());
        (false, false)
    }

    fn show_explorer_operation(&mut self, ctx: &egui::Context) {
        let Some(operation) = self.explorer.operation.clone() else {
            return;
        };
        let (title, path) = match &operation {
            ExplorerOperation::NewFile(path) => ("New file", path),
            ExplorerOperation::NewFolder(path) => ("New folder", path),
            ExplorerOperation::Rename(path) => ("Rename", path),
            ExplorerOperation::Delete(path) => ("Delete permanently", path),
        };
        let deleting = matches!(operation, ExplorerOperation::Delete(_));
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(path.display().to_string());
                if deleting {
                    ui.label(
                        "Permanently delete this file or empty folder? This cannot be undone.",
                    );
                } else {
                    ui.label("Name");
                    let name_response =
                        ui.text_edit_singleline(&mut self.explorer.operation_name);
                    add_text_edit_context_menu(
                        &name_response,
                        ui.ctx(),
                        &self.explorer.operation_name,
                    );
                }
                ui.horizontal(|ui| {
                    confirm = ui.button(if deleting { "Delete" } else { "OK" }).clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) || cancel {
            self.explorer.operation = None;
        } else if confirm {
            match self.apply_explorer_operation(&operation) {
                Ok(()) => {
                    self.explorer.operation = None;
                    self.refresh_explorer();
                }
                Err(error) => self.status = format!("{title} failed: {error}"),
            }
        }
    }

    fn apply_explorer_operation(&mut self, operation: &ExplorerOperation) -> io::Result<()> {
        let source = match operation {
            ExplorerOperation::NewFile(path)
            | ExplorerOperation::NewFolder(path)
            | ExplorerOperation::Rename(path)
            | ExplorerOperation::Delete(path) => path,
        };
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no workspace is open",
            ));
        }
        if fs::symlink_metadata(source)?.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "symbolic links cannot be modified here",
            ));
        }
        let canonical = fs::canonicalize(source)?;
        let inside = roots.iter().any(|root| canonical.starts_with(root));
        let is_root = roots.iter().any(|root| canonical == *root);
        if !inside {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "path is outside the workspace",
            ));
        }
        if is_root
            && matches!(
                operation,
                ExplorerOperation::Rename(_) | ExplorerOperation::Delete(_)
            )
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "workspace folders cannot be renamed or deleted",
            ));
        }
        let open_in_path: Vec<(usize, bool)> = self
            .tabs
            .iter()
            .filter(|(_, document)| {
                document
                    .file
                    .as_ref()
                    .is_some_and(|path| path.starts_with(&canonical))
            })
            .map(|(index, document)| (index, document.modified))
            .collect();
        if matches!(operation, ExplorerOperation::Rename(_)) && !open_in_path.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "close open files in this path first",
            ));
        }
        if matches!(operation, ExplorerOperation::Delete(_))
            && open_in_path.iter().any(|(_, modified)| *modified)
        {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "save or close modified files in this path before deleting",
            ));
        }
        let target = if !matches!(operation, ExplorerOperation::Delete(_)) {
            let name = self.explorer.operation_name.trim();
            let mut components = Path::new(name).components();
            if !matches!(components.next(), Some(std::path::Component::Normal(_)))
                || components.next().is_some()
                || name.contains(['/', '\\', ':'])
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "enter a single file or folder name",
                ));
            }
            let parent = match operation {
                ExplorerOperation::NewFile(_) | ExplorerOperation::NewFolder(_) => {
                    canonical.as_path()
                }
                ExplorerOperation::Rename(_) => canonical.parent().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "path has no parent")
                })?,
                ExplorerOperation::Delete(_) => unreachable!(),
            };
            Some(parent.join(name))
        } else {
            None
        };
        match operation {
            ExplorerOperation::NewFile(_) => {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(target.unwrap())?;
            }
            ExplorerOperation::NewFolder(_) => fs::create_dir(target.unwrap())?,
            ExplorerOperation::Rename(_) => {
                let target = target.unwrap();
                if target.exists() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "destination already exists",
                    ));
                }
                fs::rename(&canonical, target)?;
            }
            ExplorerOperation::Delete(_) if canonical.is_dir() => fs::remove_dir(&canonical)?,
            ExplorerOperation::Delete(_) => fs::remove_file(&canonical)?,
        }
        if matches!(operation, ExplorerOperation::Delete(_)) {
            for (index, _) in open_in_path.into_iter().rev() {
                self.close_tab(index);
            }
        }
        self.status = format!(
            "Explorer: {title} complete",
            title = match operation {
                ExplorerOperation::NewFile(_) => "new file",
                ExplorerOperation::NewFolder(_) => "new folder",
                ExplorerOperation::Rename(_) => "rename",
                ExplorerOperation::Delete(_) => "delete",
            }
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn file_operations_validate_names_and_protect_open_files() {
        let root = temp_dir();
        fs::create_dir(&root).unwrap();
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        editor.explorer.operation_name = "../outside".into();
        assert!(
            editor
                .apply_explorer_operation(&ExplorerOperation::NewFile(root.clone()))
                .is_err()
        );
        editor.explorer.operation_name = "file.txt".into();
        editor
            .apply_explorer_operation(&ExplorerOperation::NewFile(root.clone()))
            .unwrap();
        let file = root.join("file.txt");
        editor.tabs.open_path(file.clone()).unwrap();
        editor.explorer.operation_name = "renamed.txt".into();
        assert!(
            editor
                .apply_explorer_operation(&ExplorerOperation::Rename(file.clone()))
                .is_err()
        );
        editor
            .apply_explorer_operation(&ExplorerOperation::Delete(file.clone()))
            .unwrap();
        assert!(!file.exists());
        assert!(editor.file.is_none());
        assert!(
            editor
                .tabs
                .iter()
                .all(|(_, document)| document.file.as_ref() != Some(&file))
        );
        editor.explorer.operation_name = "renamed.txt".into();
        editor
            .apply_explorer_operation(&ExplorerOperation::NewFile(root.clone()))
            .unwrap();
        let file = root.join("renamed.txt");
        fs::write(&file, "keep").unwrap();
        editor.tabs.open_path(file.clone()).unwrap();
        editor.lines[0] = "unsaved".to_owned();
        editor.modified = true;
        assert!(
            editor
                .apply_explorer_operation(&ExplorerOperation::Delete(file.clone()))
                .is_err()
        );
        assert!(file.exists());
        editor.modified = false;
        editor
            .apply_explorer_operation(&ExplorerOperation::Delete(file))
            .unwrap();
        editor.explorer.operation_name = "folder".into();
        editor
            .apply_explorer_operation(&ExplorerOperation::NewFolder(root.clone()))
            .unwrap();
        editor
            .apply_explorer_operation(&ExplorerOperation::Delete(root.join("folder")))
            .unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn refresh_explorer_clears_cached_directories_and_requests_git_refresh() {
        let root = temp_dir();
        fs::create_dir(&root).unwrap();
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        fs::write(root.join("new.txt"), "hello").unwrap();
        editor.explorer.directories.insert(root.clone(), Ok(Vec::new()));
        assert!(editor.explorer.directories.contains_key(&root));
        editor.git_overview.refresh_requested = false;
        editor.refresh_explorer();
        assert!(editor.explorer.directories.is_empty());
        assert!(editor.git_overview.refresh_requested);
        fs::remove_dir_all(root).unwrap();
    }

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "nova-explorer-{}-{stamp}-{}",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn entries(rows: Vec<TreeRow>) -> Vec<(String, usize)> {
        rows.into_iter()
            .filter_map(|row| match row {
                TreeRow::Entry { entry, depth } => Some((entry.name, depth)),
                TreeRow::Root { .. } | TreeRow::Message { .. } => None,
            })
            .collect()
    }

    #[test]
    fn tree_loads_expanded_folders_lazily_and_refreshes() {
        let root = temp_dir();
        fs::create_dir_all(root.join("src").join("nested")).unwrap();
        fs::write(root.join("src").join("main.rs"), "").unwrap();
        fs::write(root.join("README.md"), "").unwrap();
        let mut workspace = Workspace::default();
        workspace.open(&root).unwrap();
        let root_path = workspace.root().unwrap().to_path_buf();
        let src = root_path.join("src");
        let mut state = ExplorerState::default();
        state.sync(Some(&root_path), None);

        assert_eq!(
            entries(state.rows(&workspace)),
            [("src".into(), 0), ("README.md".into(), 0)]
        );
        assert_eq!(state.directories.len(), 1);
        state.toggle(&src);
        assert_eq!(
            entries(state.rows(&workspace)),
            [
                ("src".into(), 0),
                ("nested".into(), 1),
                ("main.rs".into(), 1),
                ("README.md".into(), 0)
            ]
        );
        assert_eq!(state.directories.len(), 2);

        fs::write(root.join("src").join("new.rs"), "").unwrap();
        assert_eq!(entries(state.rows(&workspace)).len(), 4);
        state.directories.clear();
        assert_eq!(
            entries(state.rows(&workspace)),
            [
                ("src".into(), 0),
                ("nested".into(), 1),
                ("main.rs".into(), 1),
                ("new.rs".into(), 1),
                ("README.md".into(), 0)
            ]
        );
        state.toggle(&src);
        assert_eq!(entries(state.rows(&workspace)).len(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn active_file_reveals_ancestors_but_respects_manual_collapse() {
        let root = temp_dir();
        fs::create_dir_all(root.join("src").join("nested")).unwrap();
        let mut workspace = Workspace::default();
        workspace.open(&root).unwrap();
        let root_path = workspace.root().unwrap().to_path_buf();
        let src = root_path.join("src");
        let nested = src.join("nested");
        let file = nested.join("main.rs");
        let mut state = ExplorerState::default();

        state.sync(Some(&root_path), Some(&file));
        assert!(state.expanded.contains(&src));
        assert!(state.expanded.contains(&nested));
        state.toggle(&src);
        state.sync(Some(&root_path), Some(&file));
        assert!(!state.expanded.contains(&src));
        state.sync(Some(&root_path), Some(&nested.join("other.rs")));
        assert!(state.expanded.contains(&src));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn folder_errors_are_visible_and_switching_workspace_resets_state() {
        let root = temp_dir();
        let other = temp_dir();
        fs::create_dir_all(root.join("gone")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let mut workspace = Workspace::default();
        workspace.open(&root).unwrap();
        let root_path = workspace.root().unwrap().to_path_buf();
        let mut state = ExplorerState::default();
        state.sync(Some(&root_path), None);
        state.rows(&workspace);
        fs::remove_dir(root.join("gone")).unwrap();
        state.toggle(&root_path.join("gone"));
        assert!(state.rows(&workspace).iter().any(|row| matches!(
            row,
            TreeRow::Message {
                error: true,
                depth: 1,
                ..
            }
        )));

        workspace.open(&other).unwrap();
        state.sync(workspace.root(), None);
        assert!(state.expanded.is_empty());
        assert!(state.directories.is_empty());
        assert!(matches!(
            state.rows(&workspace).as_slice(),
            [TreeRow::Message {
                error: false,
                depth: 0,
                ..
            }]
        ));
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn clicking_tree_rows_expands_folders_and_opens_files() {
        let root = temp_dir();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src").join("note.txt"), "hello").unwrap();
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&root).unwrap();
        let ctx = egui::Context::default();

        fn frame(
            ctx: &egui::Context,
            editor: &mut EditorApp,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_explorer(ui);
                },
            );
            output.textures_delta.clear();
            output
        }

        fn click_label(ctx: &egui::Context, editor: &mut EditorApp, label: &str) {
            let output = frame(ctx, editor, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + Vec2::new(2.0, 2.0))
                    }
                    _ => None,
                })
                .expect("tree label is visible");
            for pressed in [true, false] {
                let _ = frame(
                    ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        }

        click_label(&ctx, &mut editor, "src");
        click_label(&ctx, &mut editor, "note.txt");
        assert_eq!(
            editor.file.as_deref(),
            Some(
                fs::canonicalize(root.join("src").join("note.txt"))
                    .unwrap()
                    .as_path()
            )
        );
        assert_eq!(editor.lines, ["hello"]);
        fs::remove_dir_all(root).unwrap();
    }
}
