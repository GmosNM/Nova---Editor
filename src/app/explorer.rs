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
    show_hidden: bool,
    include_patterns: Vec<String>,
    exclude_patterns: Vec<String>,
    nesting_rules: Vec<workspace::NestingRule>,
    custom_icons: Vec<(String, String)>,
    manual_icons: Vec<(String, String)>,
    configured: bool,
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

    pub(super) fn clear_directories(&mut self) {
        self.directories.clear();
    }

    pub(super) fn expand_root(&mut self, root: &Path) {
        self.collapsed_roots.remove(root);
        self.directories.clear();
    }

    pub(super) fn reveal_path(&mut self, workspace: &Workspace, path: &Path) {
        let Some(root) = workspace
            .roots()
            .iter()
            .find(|root| path.starts_with(root))
            .cloned()
        else {
            return;
        };
        self.collapsed_roots.remove(&root);
        let mut parent = path.parent();
        while let Some(directory) = parent {
            if directory == root || !directory.starts_with(&root) {
                break;
            }
            self.expanded.insert(directory.to_path_buf());
            parent = directory.parent();
        }
        self.directories.clear();
        self.active_file = Some(path.to_path_buf());
    }

    pub(super) fn configure(
        &mut self,
        show_hidden: bool,
        include: &str,
        exclude: &str,
        nesting: &str,
        custom_icons: &str,
    ) {
        if self.configured && self.show_hidden == show_hidden {
            // patterns are short; always recompute to keep config changes immediate
        }
        let split = |text: &str| -> Vec<String> {
            text.split(|c| c == ',' || c == '\n' || c == ';')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let include_patterns = split(include);
        let exclude_patterns = split(exclude);
        let nesting_rules = workspace::parse_nesting_rules(nesting);
        let custom_icons = parse_custom_icons(custom_icons);
        let changed = !self.configured
            || self.show_hidden != show_hidden
            || self.include_patterns != include_patterns
            || self.exclude_patterns != exclude_patterns
            || self.nesting_rules != nesting_rules
            || self.custom_icons != custom_icons;
        self.configured = true;
        self.show_hidden = show_hidden;
        self.include_patterns = include_patterns;
        self.exclude_patterns = exclude_patterns;
        self.nesting_rules = nesting_rules;
        self.custom_icons = custom_icons;
        if changed {
            self.directories.clear();
        }
    }

    pub(super) fn custom_icon<'a>(&'a self, entry: &WorkspaceEntry) -> Option<&'a str> {
        resolve_custom_icon(&self.custom_icons, &entry.name, entry.is_dir)
    }

    pub(super) fn set_manual_icons(&mut self, icons: Vec<(String, String)>) {
        self.manual_icons = icons;
    }

    pub(super) fn manual_icon<'a>(&'a self, entry: &WorkspaceEntry) -> Option<&'a str> {
        resolve_custom_icon(&self.manual_icons, &entry.name, entry.is_dir)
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

pub(super) fn parse_custom_icons(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (left, right) = line.split_once('=')?;
            let pattern = left.trim();
            let icon = right.trim();
            (!pattern.is_empty() && !icon.is_empty())
                .then(|| (pattern.to_owned(), icon.to_owned()))
        })
        .collect()
}

pub(super) fn resolve_custom_icon<'a>(
    custom_icons: &'a [(String, String)],
    name: &str,
    is_dir: bool,
) -> Option<&'a str> {
    if is_dir {
        return None;
    }
    let lower = name.to_lowercase();
    let extension = Path::new(name)
        .extension()
        .map(|ext| ext.to_string_lossy().to_lowercase());
    custom_icons.iter().find_map(|(pattern, icon)| {
        let lower_pattern = pattern.to_lowercase();
        if lower == lower_pattern
            || lower.ends_with(&format!(".{}", lower_pattern.trim_start_matches('.')))
            || extension.as_deref() == Some(lower_pattern.trim_start_matches('.'))
            || workspace::glob_matches(pattern, name)
        {
            Some(icon.as_str())
        } else {
            None
        }
    })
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
                    let result: Result<Vec<WorkspaceEntry>, String> = match self.directories.get(&path) {
                        Some(cached) => cached.clone(),
                        None => {
                            let computed = workspace
                                .entries_in(&path)
                                .map_err(|error| error.to_string());
                            self.directories.insert(path.clone(), computed.clone());
                            computed
                        }
                    };
                    let root = self
                        .roots
                        .iter()
                        .find(|candidate| path.starts_with(candidate))
                        .cloned();
                    let hide_hidden = !self.show_hidden;
                    let include_patterns = &self.include_patterns;
                    let exclude_patterns = &self.exclude_patterns;
                    let nesting_rules = &self.nesting_rules;
                    match &result {
                        Ok(entries) => {
                            let visible: Vec<WorkspaceEntry> = entries
                                .iter()
                                .filter(|entry| {
                                    if hide_hidden && entry.name.starts_with('.') {
                                        return false;
                                    }
                                    if !entry.is_dir {
                                        let relative = root
                                            .as_ref()
                                            .and_then(|root| entry.path.strip_prefix(root).ok())
                                            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                                            .unwrap_or_else(|| entry.name.clone());
                                        if exclude_patterns
                                            .iter()
                                            .any(|pattern| workspace::glob_matches(pattern, &relative))
                                        {
                                            return false;
                                        }
                                        if !include_patterns.is_empty()
                                            && !include_patterns
                                                .iter()
                                                .any(|pattern| workspace::glob_matches(pattern, &relative))
                                        {
                                            return false;
                                        }
                                    }
                                    true
                                })
                                .cloned()
                                .collect();
                            if visible.is_empty() {
                                rows.push(TreeRow::Message {
                                    text: "Empty folder".to_owned(),
                                    depth,
                                    error: false,
                                });
                                continue;
                            }
                            let sibling_names: Vec<String> =
                                visible.iter().map(|entry| entry.name.clone()).collect();
                            let mut parents: Vec<Option<usize>> = vec![None; visible.len()];
                            for (index, entry) in visible.iter().enumerate() {
                                if entry.is_dir || nesting_rules.is_empty() {
                                    continue;
                                }
                                if let Some(parent_name) = workspace::nesting_parent_name(
                                    nesting_rules,
                                    &sibling_names,
                                    &entry.name,
                                ) && let Some(parent_index) = visible.iter().position(|candidate| {
                                    candidate.name == parent_name && !candidate.is_dir
                                }) && parent_index != index
                                {
                                    parents[index] = Some(parent_index);
                                }
                            }
                            let mut children: Vec<Vec<usize>> = vec![Vec::new(); visible.len()];
                            let mut roots: Vec<usize> = Vec::new();
                            for (index, parent) in parents.iter().enumerate() {
                                match parent {
                                    Some(parent_index) => children[*parent_index].push(index),
                                    None => roots.push(index),
                                }
                            }
                            fn flatten(
                                index: usize,
                                level: usize,
                                visible: &[WorkspaceEntry],
                                children: &[Vec<usize>],
                                out: &mut Vec<(WorkspaceEntry, usize)>,
                                guard: usize,
                            ) {
                                if guard > visible.len() {
                                    return;
                                }
                                out.push((visible[index].clone(), level));
                                for child in &children[index] {
                                    flatten(*child, level + 1, visible, children, out, guard + 1);
                                }
                            }
                            let mut flattened = Vec::new();
                            for root_index in roots {
                                flatten(
                                    root_index,
                                    0,
                                    &visible,
                                    &children,
                                    &mut flattened,
                                    0,
                                );
                            }
                            let mut flattened = flattened.into_iter().peekable();
                            if flattened.peek().is_none() {
                                rows.push(TreeRow::Message {
                                    text: "Empty folder".to_owned(),
                                    depth,
                                    error: false,
                                });
                            }
                            let ordered: Vec<(WorkspaceEntry, usize)> = flattened.collect();
                            for (entry, level) in ordered.into_iter().rev() {
                                pending.push(PendingRow::Entry {
                                    entry,
                                    depth: depth + level,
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

const EXPLORER_ROW_HEIGHT: f32 = 26.0;

#[derive(Clone, Copy)]
enum ExplorerToolIcon {
    NewFile,
    NewFolder,
    AddFolder,
    Hidden,
    Follow,
    Reveal,
    Collapse,
    Refresh,
}

fn explorer_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn explorer_tool_button(
    ui: &mut egui::Ui,
    icon: ExplorerToolIcon,
    tooltip: &str,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip)
    });
    let hovered = response.hovered();
    let background = rect.shrink(1.0);
    if active || hovered {
        let fill = if active {
            explorer_alpha(palette.accent, 44)
        } else {
            palette.surface
        };
        ui.painter()
            .rect_filled(background, egui::CornerRadius::same(7), fill);
        let border = if active {
            explorer_alpha(palette.accent, 120)
        } else {
            palette.border
        };
        ui.painter().rect_stroke(
            background,
            egui::CornerRadius::same(7),
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            background,
            egui::CornerRadius::same(7),
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        palette.muted
    };
    draw_explorer_tool_icon(ui.painter(), rect.center(), icon, active, color, palette);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn draw_explorer_tool_icon(
    painter: &egui::Painter,
    center: Pos2,
    icon: ExplorerToolIcon,
    active: bool,
    color: Color32,
    palette: &Palette,
) {
    let stroke = Stroke::new(1.5, color);
    match icon {
        ExplorerToolIcon::NewFile => {
            let page = Rect::from_center_size(center + Vec2::new(-1.5, -0.5), Vec2::new(10.0, 13.0));
            painter.rect_stroke(
                page,
                egui::CornerRadius::same(2),
                Stroke::new(1.4, color),
                egui::StrokeKind::Inside,
            );
            let plus = center + Vec2::new(4.5, 4.5);
            let plus_stroke = Stroke::new(1.7, palette.accent);
            painter.line_segment(
                [plus + Vec2::new(-3.0, 0.0), plus + Vec2::new(3.0, 0.0)],
                plus_stroke,
            );
            painter.line_segment(
                [plus + Vec2::new(0.0, -3.0), plus + Vec2::new(0.0, 3.0)],
                plus_stroke,
            );
        }
        ExplorerToolIcon::NewFolder => {
            draw_explorer_folder_glyph(painter, center + Vec2::new(-1.0, -1.0), 14.0, color);
            let plus = center + Vec2::new(4.5, 4.5);
            let plus_stroke = Stroke::new(1.7, palette.accent);
            painter.line_segment(
                [plus + Vec2::new(-3.0, 0.0), plus + Vec2::new(3.0, 0.0)],
                plus_stroke,
            );
            painter.line_segment(
                [plus + Vec2::new(0.0, -3.0), plus + Vec2::new(0.0, 3.0)],
                plus_stroke,
            );
        }
        ExplorerToolIcon::AddFolder => {
            draw_explorer_folder_glyph(
                painter,
                center + Vec2::new(1.5, -3.0),
                11.0,
                explorer_alpha(color, 150),
            );
            draw_explorer_folder_glyph(painter, center + Vec2::new(-1.0, 1.0), 12.0, color);
            let plus = center + Vec2::new(4.5, 4.5);
            let plus_stroke = Stroke::new(1.7, palette.accent);
            painter.line_segment(
                [plus + Vec2::new(-3.0, 0.0), plus + Vec2::new(3.0, 0.0)],
                plus_stroke,
            );
            painter.line_segment(
                [plus + Vec2::new(0.0, -3.0), plus + Vec2::new(0.0, 3.0)],
                plus_stroke,
            );
        }
        ExplorerToolIcon::Hidden => {
            let eye_stroke = Stroke::new(1.4, color);
            let mut top = Vec::new();
            let mut bottom = Vec::new();
            for step in 0..=12 {
                let t = step as f32 / 12.0;
                let x = center.x - 7.0 + 14.0 * t;
                let arch = 1.0 - (2.0 * t - 1.0).powi(2);
                top.push(Pos2::new(x, center.y - 4.4 * arch));
                bottom.push(Pos2::new(x, center.y + 4.4 * arch));
            }
            painter.add(egui::Shape::line(top, eye_stroke));
            painter.add(egui::Shape::line(bottom, eye_stroke));
            painter.circle_filled(center, 1.9, color);
            if !active {
                painter.line_segment(
                    [center + Vec2::new(-6.0, 6.0), center + Vec2::new(6.0, -6.0)],
                    Stroke::new(1.5, color),
                );
            }
        }
        ExplorerToolIcon::Follow => {
            painter.circle_stroke(center, 4.4, Stroke::new(1.4, color));
            painter.circle_filled(center, 1.5, color);
            for direction in [
                Vec2::new(0.0, -1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(-1.0, 0.0),
            ] {
                painter.line_segment(
                    [center + direction * 5.6, center + direction * 7.5],
                    Stroke::new(1.5, color),
                );
            }
        }
        ExplorerToolIcon::Reveal => {
            let arrow = Stroke::new(1.5, color);
            painter.line_segment(
                [center + Vec2::new(-2.5, 2.5), center + Vec2::new(4.5, -4.5)],
                arrow,
            );
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-0.5, -4.5),
                    center + Vec2::new(4.5, -4.5),
                    center + Vec2::new(4.5, 0.5),
                ],
                arrow,
            ));
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-5.0, -0.5),
                    center + Vec2::new(-5.0, 5.0),
                    center + Vec2::new(0.5, 5.0),
                ],
                Stroke::new(1.4, color),
            ));
        }
        ExplorerToolIcon::Collapse => {
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-4.5, -5.0),
                    center + Vec2::new(0.0, -1.5),
                    center + Vec2::new(4.5, -5.0),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-4.5, 5.0),
                    center + Vec2::new(0.0, 1.5),
                    center + Vec2::new(4.5, 5.0),
                ],
                stroke,
            ));
        }
        ExplorerToolIcon::Refresh => {
            let radius = 5.6;
            let start = -0.9;
            let sweep = 5.0;
            let mut points = Vec::new();
            for step in 0..=22 {
                let angle = start + sweep * step as f32 / 22.0;
                points.push(Pos2::new(
                    center.x + angle.cos() * radius,
                    center.y + angle.sin() * radius,
                ));
            }
            painter.add(egui::Shape::line(points, Stroke::new(1.4, color)));
            let end_angle = start + sweep;
            let end = Pos2::new(
                center.x + end_angle.cos() * radius,
                center.y + end_angle.sin() * radius,
            );
            let tangent = Vec2::new(-end_angle.sin(), end_angle.cos());
            let normal = Vec2::new(tangent.y, -tangent.x);
            let back = end - tangent * 3.2;
            painter.line_segment([end, back + normal * 2.4], Stroke::new(1.4, color));
            painter.line_segment([end, back - normal * 2.4], Stroke::new(1.4, color));
        }
    }
}

fn draw_explorer_chevron(painter: &egui::Painter, center: Pos2, expanded: bool, color: Color32) {
    let points = if expanded {
        vec![
            center + Vec2::new(-3.5, -1.6),
            center + Vec2::new(0.0, 1.9),
            center + Vec2::new(3.5, -1.6),
        ]
    } else {
        vec![
            center + Vec2::new(-1.6, -3.5),
            center + Vec2::new(1.9, 0.0),
            center + Vec2::new(-1.6, 3.5),
        ]
    };
    painter.add(egui::Shape::line(points, Stroke::new(1.6, color)));
}

fn draw_explorer_folder_glyph(
    painter: &egui::Painter,
    center: Pos2,
    width: f32,
    color: Color32,
) {
    let height = width * 0.74;
    let left = center.x - width * 0.5;
    let top = center.y - height * 0.5;
    let fill = explorer_alpha(color, 48);
    let tab = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width * 0.42, height * 0.32));
    let body = Rect::from_min_size(
        Pos2::new(left, top + height * 0.22),
        Vec2::new(width, height * 0.78),
    );
    painter.rect_filled(tab, egui::CornerRadius::same(1), fill);
    painter.rect_filled(body, egui::CornerRadius::same(2), fill);
    painter.rect_stroke(
        body,
        egui::CornerRadius::same(2),
        Stroke::new(1.3, color),
        egui::StrokeKind::Inside,
    );
}

pub(super) fn draw_explorer_file_badge(
    painter: &egui::Painter,
    center: Pos2,
    label: &str,
    color: Color32,
) {
    let rect = Rect::from_center_size(center, Vec2::new(22.0, 18.0));
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(4),
        explorer_alpha(color, 36),
    );
    let font_size = if label.chars().count() > 3 { 7.0 } else { 8.5 };
    painter.text(
        center,
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(font_size),
        color,
    );
}

impl EditorApp {
    pub(super) fn refresh_explorer(&mut self) {
        self.explorer.directories.clear();
        if self.ai_workspace.root.is_some() {
            self.ai_workspace.index.dirty = true;
        }
        self.request_git_refresh();
    }

    pub(super) fn show_explorer(&mut self, ui: &mut egui::Ui) -> (bool, bool) {
        let roots = self.workspace.roots().to_vec();
        self.explorer.focus_ids.clear();
        self.explorer.root_id = None;
        let active_file = self.file.clone();
        self.explorer.sync_roots(&roots, active_file.as_deref());
        let show_hidden = self
            .workspace_state
            .explorer_hidden_override
            .unwrap_or(self.config.explorer_show_hidden);
        let mut custom_icons = self.config.custom_icons.clone();
        self.explorer.set_manual_icons(parse_custom_icons(&self.config.custom_icons));
        let extension_icons = self
            .extensions
            .icon_mappings(&self.config.ui.icon_theme, self.workspace_trusted());
        for (pattern, badge) in extension_icons {
            if pattern.trim().is_empty() || badge.trim().is_empty() {
                continue;
            }
            if !custom_icons.is_empty() && !custom_icons.ends_with('\n') {
                custom_icons.push('\n');
            }
            custom_icons.push_str(&format!("{pattern}={badge}"));
        }
        let icon_theme = self.config.ui.icon_theme.clone();
        let workspace_trusted = self.workspace_trusted();
        self.file_icons
            .sync(ui.ctx(), &self.extensions, &icon_theme, workspace_trusted);
        self.explorer.configure(
            show_hidden,
            &self.config.explorer_include,
            &self.config.explorer_exclude,
            &self.config.file_nesting,
            &custom_icons,
        );
        if self.workspace_state.explorer_follow_cursor {
            self.explorer.active_file = None;
            self.explorer.sync_roots(&roots, active_file.as_deref());
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(
                RichText::new("EXPLORER")
                    .strong()
                    .size(11.0)
                    .color(self.palette.muted),
            );
            ui.with_layout(rtl_end_layout(), |ui| {
                ui.add_space(6.0);
                if explorer_tool_button(
                    ui,
                    ExplorerToolIcon::Refresh,
                    "Refresh explorer",
                    false,
                    &self.palette,
                )
                .clicked()
                {
                    self.refresh_explorer();
                }
                if explorer_tool_button(
                    ui,
                    ExplorerToolIcon::Collapse,
                    "Collapse folders",
                    false,
                    &self.palette,
                )
                .clicked()
                {
                    self.explorer.expanded.clear();
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let toolbar_width = (ui.available_width() - 8.0).max(80.0);
            egui::Frame::NONE
                .fill(explorer_alpha(self.palette.surface, 150))
                .stroke(Stroke::new(
                    1.0,
                    explorer_alpha(self.palette.border, 180),
                ))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(5, 5))
                .show(ui, |ui| {
                    ui.set_width((toolbar_width - 10.0).max(40.0));
                    ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(root) = roots.first().cloned() {
                            if explorer_tool_button(
                                ui,
                                ExplorerToolIcon::NewFile,
                                "New file",
                                false,
                                &self.palette,
                            )
                            .clicked()
                            {
                                self.explorer
                                    .begin_operation(ExplorerOperation::NewFile(root.clone()));
                            }
                            if explorer_tool_button(
                                ui,
                                ExplorerToolIcon::NewFolder,
                                "New folder",
                                false,
                                &self.palette,
                            )
                            .clicked()
                            {
                                self.explorer
                                    .begin_operation(ExplorerOperation::NewFolder(root));
                            }
                        }
                        if explorer_tool_button(
                            ui,
                            ExplorerToolIcon::AddFolder,
                            "Add folder to workspace",
                            false,
                            &self.palette,
                        )
                        .clicked()
                        {
                            self.add_workspace_folder();
                        }
                        let (separator, _) =
                            ui.allocate_exact_size(Vec2::new(1.0, 18.0), Sense::hover());
                        ui.painter().line_segment(
                            [
                                Pos2::new(separator.center().x, separator.center().y - 8.0),
                                Pos2::new(separator.center().x, separator.center().y + 8.0),
                            ],
                            Stroke::new(1.0, self.palette.border),
                        );
                        if explorer_tool_button(
                            ui,
                            ExplorerToolIcon::Hidden,
                            if show_hidden {
                                "Hide hidden files"
                            } else {
                                "Show hidden files"
                            },
                            show_hidden,
                            &self.palette,
                        )
                        .clicked()
                        {
                            self.workspace_state.explorer_hidden_override = Some(!show_hidden);
                            self.explorer.clear_directories();
                        }
                        if explorer_tool_button(
                            ui,
                            ExplorerToolIcon::Follow,
                            "Follow active file",
                            self.workspace_state.explorer_follow_cursor,
                            &self.palette,
                        )
                        .clicked()
                        {
                            self.workspace_state.explorer_follow_cursor = !self.workspace_state.explorer_follow_cursor;
                        }
                        if explorer_tool_button(
                            ui,
                            ExplorerToolIcon::Reveal,
                            "Reveal active file",
                            false,
                            &self.palette,
                        )
                        .clicked()
                        {
                            self.reveal_active_in_explorer();
                        }
                    });
                });
        });
        ui.add_space(8.0);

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
        let explorer_extension_items = self.extension_menu_items("explorer/context");
        let mut explorer_extension_command: Option<(String, String)> = None;
        let mut selected = None;
        let mut pending_workspace_action = None;
        let available = ui.available_rect_before_wrap();
        let rows_bottom =
            (available.top() + rows.len() as f32 * EXPLORER_ROW_HEIGHT).min(available.bottom());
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
            if !explorer_extension_items.is_empty() {
                ui.separator();
                for item in &explorer_extension_items {
                    if ui.button(&item.label).clicked() {
                        explorer_extension_command =
                            Some((item.extension_id.clone(), item.command.clone()));
                        ui.close();
                    }
                }
            }
        });
        let tree_salt = self.explorer.roots.clone();
        let mut duplicate_path: Option<PathBuf> = None;
        let mut open_terminal_dir: Option<PathBuf> = None;
        let mut dir_rects: Vec<(PathBuf, egui::Rect)> = Vec::new();
        let mut drop_move: Option<(PathBuf, PathBuf, bool)> = None;
        let mut reveal_path: Option<PathBuf> = None;
        egui::ScrollArea::vertical()
            .id_salt(("explorer-tree", tree_salt))
            .auto_shrink([false, false])
            .show_rows(ui, EXPLORER_ROW_HEIGHT, rows.len(), |ui, range| {
                for row in &rows[range] {
                    match row {
                        TreeRow::Root {
                            path,
                            name,
                            collapsed,
                        } => {
                            let root_path = path.clone();
                            let (row_rect, root_response) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), EXPLORER_ROW_HEIGHT),
                                Sense::click(),
                            );
                            root_response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    ui.is_enabled(),
                                    format!(
                                        "Workspace folder {}",
                                        name
                                    ),
                                )
                            });
                            let root_response = root_response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(
                                    path.display()
                                        .to_string()
                                        .trim_start_matches("\\\\?\\")
                                        .to_owned(),
                                );
                            if self.explorer.root_id.is_none() {
                                self.explorer.root_id = Some(root_response.id);
                            }
                            dir_rects.push((path.clone(), row_rect));
                            self.explorer.focus_ids.insert(root_response.id);
                            let painter = ui.painter().with_clip_rect(row_rect);
                            let root_background = Rect::from_min_max(
                                Pos2::new(row_rect.left() + 4.0, row_rect.top() + 1.0),
                                Pos2::new(row_rect.right() - 4.0, row_rect.bottom() - 1.0),
                            );
                            if root_response.hovered() || root_response.is_pointer_button_down_on() {
                                painter.rect_filled(
                                    root_background,
                                    egui::CornerRadius::same(6),
                                    self.palette.surface,
                                );
                            }
                            if root_response.has_focus() {
                                painter.rect_stroke(
                                    root_background,
                                    egui::CornerRadius::same(6),
                                    Stroke::new(2.0, self.palette.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let y = row_rect.center().y;
                            draw_explorer_chevron(
                                &painter,
                                Pos2::new(row_rect.left() + 17.5, y),
                                !*collapsed,
                                self.palette.muted,
                            );
                            let folder_center = Pos2::new(row_rect.left() + 36.5, y);
                            let folder_painted = if matches!(
                                self.config.ui.icon_style,
                                settings::IconStyle::Badges
                            ) {
                                if let Some(paint) = self.file_icons.folder_icon(
                                    ui.ctx(),
                                    name,
                                    !*collapsed,
                                    true,
                                ) {
                                    let accent = self.palette.accent;
                                    self.file_icons.paint(
                                        &painter,
                                        folder_center,
                                        paint,
                                        accent,
                                        16.0,
                                    );
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            };
                            if !folder_painted {
                                draw_explorer_folder_glyph(
                                    &painter,
                                    folder_center,
                                    14.0,
                                    self.palette.accent,
                                );
                            }
                            painter.text(
                                Pos2::new(row_rect.left() + 55.0, y),
                                Align2::LEFT_CENTER,
                                name,
                                FontId::proportional(13.5),
                                self.palette.text,
                            );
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
                                if ui.button("Open terminal here").clicked() {
                                    open_terminal_dir = Some(root_path.clone());
                                    ui.close();
                                }
                                if ui.button("Copy path").clicked() {
                                    ui.ctx().copy_text(
                                        root_path
                                            .display()
                                            .to_string()
                                            .trim_start_matches("\\\\?\\")
                                            .to_owned(),
                                    );
                                    ui.close();
                                }
                                if ui.button("Refresh").clicked() {
                                    self.explorer.clear_directories();
                                    ui.close();
                                }
                                if ui.button("Remove folder from workspace").clicked() {
                                    pending_workspace_action =
                                        Some(WorkspaceTreeAction::RemoveFolder(root_path.clone()));
                                    ui.close();
                                }
                                if !explorer_extension_items.is_empty() {
                                    ui.separator();
                                    for item in &explorer_extension_items {
                                        if ui.button(&item.label).clicked() {
                                            explorer_extension_command = Some((
                                                item.extension_id.clone(),
                                                item.command.clone(),
                                            ));
                                            ui.close();
                                        }
                                    }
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
                            let multi_selected = self.workspace_state.explorer_selected.contains(&entry.path);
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
                                Vec2::new(ui.available_width(), EXPLORER_ROW_HEIGHT),
                                Sense::click_and_drag(),
                            );
                            self.explorer.focus_ids.insert(response.id);
                            if entry.is_dir {
                                dir_rects.push((entry.path.clone(), rect));
                            }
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
                                    if ui.button("Open terminal here").clicked() {
                                        open_terminal_dir = Some(entry.path.clone());
                                        ui.close();
                                    }
                                    ui.separator();
                                } else if ui.button("Open").clicked() {
                                    selected = Some(entry.clone());
                                    ui.close();
                                }
                                if ui.button("Reveal in explorer").clicked() {
                                    reveal_path = Some(entry.path.clone());
                                    ui.close();
                                }
                                if ui.button("Duplicate").clicked() {
                                    duplicate_path = Some(entry.path.clone());
                                    ui.close();
                                }
                                if ui.button("Copy path").clicked() {
                                    ui.ctx().copy_text(
                                        entry
                                            .path
                                            .display()
                                            .to_string()
                                            .trim_start_matches("\\\\?\\")
                                            .to_owned(),
                                    );
                                    ui.close();
                                }
                                if ui.button("Copy relative path").clicked() {
                                    let relative = roots
                                        .iter()
                                        .find_map(|root| entry.path.strip_prefix(root).ok())
                                        .map(|path| path.to_string_lossy().replace('\\', "/"))
                                        .unwrap_or_else(|| entry.name.clone());
                                    ui.ctx().copy_text(relative);
                                    ui.close();
                                }
                                ui.separator();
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
                                if !explorer_extension_items.is_empty() {
                                    ui.separator();
                                    for item in &explorer_extension_items {
                                        if ui.button(&item.label).clicked() {
                                            explorer_extension_command = Some((
                                                item.extension_id.clone(),
                                                item.command.clone(),
                                            ));
                                            ui.close();
                                        }
                                    }
                                }
                            });
                            let painter = ui.painter().with_clip_rect(rect);
                            let row_background = Rect::from_min_max(
                                Pos2::new(rect.left() + 4.0, rect.top() + 1.0),
                                Pos2::new(rect.right() - 4.0, rect.bottom() - 1.0),
                            );
                            if selected_file || multi_selected || response.hovered() {
                                painter.rect_filled(
                                    row_background,
                                    egui::CornerRadius::same(6),
                                    if selected_file || multi_selected {
                                        self.palette.selection
                                    } else {
                                        self.palette.surface
                                    },
                                );
                            }
                            if response.has_focus() {
                                painter.rect_stroke(
                                    row_background,
                                    egui::CornerRadius::same(6),
                                    Stroke::new(2.0, self.palette.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if selected_file || multi_selected {
                                painter.rect_filled(
                                    Rect::from_min_size(
                                        Pos2::new(
                                            row_background.left() + 2.0,
                                            row_background.top() + 5.0,
                                        ),
                                        Vec2::new(2.5, row_background.height() - 10.0),
                                    ),
                                    egui::CornerRadius::same(2),
                                    self.palette.accent,
                                );
                            }
                            for level in 0..*depth {
                                let x = rect.left() + 17.5 + level as f32 * 14.0;
                                painter.line_segment(
                                    [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                                    Stroke::new(
                                        1.0,
                                        explorer_alpha(self.palette.border, 170),
                                    ),
                                );
                            }
                            let x = rect.left() + 12.0 + *depth as f32 * 14.0;
                            let y = rect.center().y;
                            let icon_style = self.config.ui.icon_style;
                            if entry.is_dir {
                                draw_explorer_chevron(
                                    &painter,
                                    Pos2::new(x + 5.5, y),
                                    expanded,
                                    self.palette.muted,
                                );
                                let folder_center = Pos2::new(x + 24.5, y);
                                let themed = if matches!(
                                    icon_style,
                                    settings::IconStyle::Badges
                                ) {
                                    self.file_icons.folder_icon(
                                        ui.ctx(),
                                        &entry.name,
                                        expanded,
                                        false,
                                    )
                                } else {
                                    None
                                };
                                if let Some(paint) = themed {
                                    let accent = self.palette.accent;
                                    self.file_icons.paint(
                                        &painter,
                                        folder_center,
                                        paint,
                                        accent,
                                        16.0,
                                    );
                                } else {
                                    draw_explorer_folder_glyph(
                                        &painter,
                                        folder_center,
                                        14.0,
                                        self.palette.accent,
                                    );
                                }
                            } else {
                                match icon_style {
                                    settings::IconStyle::Hidden => {
                                        painter.circle_filled(
                                            Pos2::new(x + 24.5, y),
                                            1.5,
                                            self.palette.muted,
                                        );
                                    }
                                    style => {
                                        let manual =
                                            self.explorer.manual_icon(entry).map(str::to_owned);
                                        let themed = if manual.is_none()
                                            && matches!(style, settings::IconStyle::Badges)
                                        {
                                            self.file_icons.file_icon(
                                                ui.ctx(),
                                                &entry.path,
                                                &entry.name,
                                            )
                                        } else {
                                            None
                                        };
                                        let center = Pos2::new(x + 24.5, y);
                                        if let Some(paint) = themed {
                                            let accent = self.palette.accent;
                                            self.file_icons.paint(
                                                &painter,
                                                center,
                                                paint,
                                                accent,
                                                16.0,
                                            );
                                        } else {
                                            let (icon, icon_color) = if let Some(custom) = manual
                                                .as_deref()
                                                .or_else(|| self.explorer.custom_icon(entry))
                                            {
                                                (custom, self.palette.accent)
                                            } else {
                                                workspace_entry_icon(entry)
                                            };
                                            let icon_color = if matches!(
                                                style,
                                                settings::IconStyle::Minimal
                                            ) {
                                                self.palette.muted
                                            } else {
                                                icon_color
                                            };
                                            draw_explorer_file_badge(
                                                &painter,
                                                center,
                                                icon,
                                                icon_color,
                                            );
                                        }
                                    }
                                }
                            }
                            let badge_width = if decoration.is_some() || unsaved {
                                44.0
                            } else {
                                0.0
                            };
                            painter
                                .with_clip_rect(Rect::from_min_max(
                                    rect.min,
                                    Pos2::new(
                                        (rect.right() - badge_width).max(rect.left()),
                                        rect.bottom(),
                                    ),
                                ))
                                .text(
                                    Pos2::new(x + 43.0, y),
                                    Align2::LEFT_CENTER,
                                    &entry.name,
                                    FontId::proportional(13.0),
                                    self.palette.text,
                                );
                            if let Some(item) = &decoration {
                                painter.text(
                                    Pos2::new(rect.right() - 10.0, y),
                                    Align2::RIGHT_CENTER,
                                    &item.label,
                                    FontId::monospace(11.0),
                                    item.color,
                                );
                            }
                            if unsaved {
                                painter.circle_filled(
                                    Pos2::new(
                                        rect.right()
                                            - if decoration.is_some() { 38.0 } else { 13.0 },
                                        y,
                                    ),
                                    2.4,
                                    self.palette.text,
                                );
                            }
                            let clicked = response.clicked();
                            let multi_modifier = ui.input(|input| {
                                input.modifiers.ctrl
                                    || input.modifiers.command
                                    || input.modifiers.shift
                            });
                            if response.drag_started() {
                                self.workspace_state.explorer_drag = Some(entry.path.clone());
                                self.workspace_state.explorer_drag_copy = ui.input(|input| {
                                    input.modifiers.ctrl || input.modifiers.command
                                });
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
                                if multi_modifier {
                                    if let Some(position) = self
                                        .workspace_state
                                        .explorer_selected
                                        .iter()
                                        .position(|path| path == &entry.path)
                                    {
                                        self.workspace_state.explorer_selected.remove(position);
                                    } else {
                                        self.workspace_state.explorer_selected.push(entry.path.clone());
                                    }
                                } else {
                                    self.workspace_state.explorer_selected = vec![entry.path.clone()];
                                    selected = Some(entry.clone());
                                }
                            }
                            let _ = clicked;
                        }

                        TreeRow::Message { text, depth, error } => {
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), EXPLORER_ROW_HEIGHT),
                                Sense::hover(),
                            );
                            ui.painter().with_clip_rect(rect).text(
                                Pos2::new(
                                    rect.left() + 43.0 + *depth as f32 * 14.0,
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
        if ui.ctx().input(|input| input.pointer.any_released())
            && let Some(source) = self.workspace_state.explorer_drag.take()
        {
            if let Some(pointer) = ui.ctx().input(|input| input.pointer.interact_pos())
                && let Some((directory, _)) = dir_rects
                    .iter()
                    .rev()
                    .find(|(_, rect)| rect.contains(pointer))
            {
                drop_move = Some((
                    source,
                    directory.clone(),
                    self.workspace_state.explorer_drag_copy,
                ));
            }
            self.workspace_state.explorer_drag_copy = false;
        }
        if let Some((source, directory, copy)) = drop_move
            && let Some(name) = source.file_name()
        {
            let destination = directory.join(name);
            if destination != source {
                let roots = self.workspace.roots().to_vec();
                let result = if copy {
                    workspace::copy_path(&roots, &source, &destination)
                } else {
                    workspace::move_path(&roots, &source, &destination)
                };
                match result {
                    Ok(()) => {
                        if !copy {
                            let source_prefix = source.canonicalize().unwrap_or(source.clone());
                            for (_, document) in self.tabs.iter_mut() {
                                if let Some(file) = document.file.as_ref()
                                    && let Ok(relative) = file.strip_prefix(&source_prefix)
                                {
                                    let remapped = if relative.as_os_str().is_empty() {
                                        destination.clone()
                                    } else {
                                        destination.join(relative)
                                    };
                                    document.file = Some(remapped);
                                }
                            }
                            if let Some(active) = self.file.clone()
                                && let Ok(relative) = active.strip_prefix(&source_prefix)
                            {
                                self.file = Some(if relative.as_os_str().is_empty() {
                                    destination.clone()
                                } else {
                                    destination.join(relative)
                                });
                            }
                        }
                        self.status = format!(
                            "{} {} to {}",
                            if copy { "Copied" } else { "Moved" },
                            source.display(),
                            directory.display()
                        );
                        self.refresh_explorer();
                    }
                    Err(error) => {
                        self.status = format!(
                            "{} failed: {error}",
                            if copy { "Copy" } else { "Move" }
                        );
                    }
                }
            }
        }
        if let Some(path) = duplicate_path {
            match workspace::duplicate_path(self.workspace.roots(), &path) {
                Ok(target) => {
                    self.status = format!("Duplicated to {}", target.display());
                    self.refresh_explorer();
                }
                Err(error) => self.status = format!("Duplicate failed: {error}"),
            }
        }
        if let Some(directory) = open_terminal_dir {
            if let Err(error) = self.terminal.set_working_directory(&directory) {
                self.status = format!("Terminal directory failed: {error}");
            } else {
                if !self.terminal.open {
                    self.toggle_terminal();
                }
                self.status = format!("Terminal opened in {}", directory.display());
            }
        }
        if let Some(path) = reveal_path {
            self.explorer.reveal_path(&self.workspace, &path);
            self.workspace_state.explorer_selected = vec![path.clone()];
            self.refresh_explorer();
        }
        match pending_workspace_action {
            Some(WorkspaceTreeAction::AddFolder) => self.add_workspace_folder(),
            Some(WorkspaceTreeAction::RemoveFolder(path)) => {
                self.remove_workspace_folder(&path)
            }
            None => {}
        }
        if let Some((extension_id, command)) = explorer_extension_command {
            if let Err(error) = self.run_extension_command(&extension_id, &command) {
                self.status = format!("{extension_id}: {error}");
            }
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
    #[test]
    fn filters_hidden_files_include_exclude_and_custom_icons() {
        let root = temp_dir();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("keep.rs"), "").unwrap();
        fs::write(root.join("skip.log"), "").unwrap();
        fs::write(root.join(".env"), "").unwrap();
        fs::write(root.join("docs").join("readme.md"), "").unwrap();
        let mut workspace = Workspace::default();
        workspace.open(&root).unwrap();
        let root_path = workspace.root().unwrap().to_path_buf();
        let mut state = ExplorerState::default();
        state.sync(Some(&root_path), None);

        state.configure(true, "", "", "", "");
        let names: Vec<_> = entries(state.rows(&workspace))
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["docs", ".env", "keep.rs", "skip.log"]);

        state.configure(false, "", "", "", "");
        let hidden_filtered: Vec<_> = entries(state.rows(&workspace))
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(!hidden_filtered.contains(&".env".to_owned()));

        state.configure(false, "*.rs, docs/**", "*.log", "", "");
        let filtered: Vec<_> = entries(state.rows(&workspace))
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(filtered.contains(&"keep.rs".to_owned()));
        assert!(!filtered.contains(&"skip.log".to_owned()));
        assert!(!filtered.contains(&".env".to_owned()));
        state.toggle(&root_path.join("docs"));
        let expanded: Vec<_> = entries(state.rows(&workspace))
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(expanded.contains(&"readme.md".to_owned()));

        state.configure(false, "", "", "", "*.rs=RS\nreadme.md=MD");
        let root_entries = workspace.entries_in(&root_path).unwrap();
        let keep = root_entries.iter().find(|entry| entry.name == "keep.rs").unwrap();
        let docs = root_entries.iter().find(|entry| entry.name == "docs").unwrap();
        assert_eq!(state.custom_icon(keep), Some("RS"));
        assert_eq!(state.custom_icon(docs), None);
        let doc_entries = workspace.entries_in(&root_path.join("docs")).unwrap();
        let readme = doc_entries
            .iter()
            .find(|entry| entry.name == "readme.md")
            .unwrap();
        assert_eq!(state.custom_icon(readme), Some("MD"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nesting_rules_group_children_under_their_parent() {
        let root = temp_dir();
        fs::create_dir_all(&root).unwrap();
        for name in ["Cargo.toml", "package.json", "package-lock.json", "tsconfig.json"] {
            fs::write(root.join(name), "").unwrap();
        }
        let mut workspace = Workspace::default();
        workspace.open(&root).unwrap();
        let root_path = workspace.root().unwrap().to_path_buf();
        let mut state = ExplorerState::default();
        state.sync(Some(&root_path), None);
        state.configure(
            true,
            "",
            "",
            "package.json -> package-lock.json, tsconfig.json",
            "",
        );
        assert_eq!(
            entries(state.rows(&workspace)),
            [
                ("Cargo.toml".into(), 0),
                ("package.json".into(), 0),
                ("package-lock.json".into(), 1),
                ("tsconfig.json".into(), 1),
            ]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn multi_root_relative_filters_and_reveal_path() {
        let root_a = temp_dir();
        let root_b = temp_dir();
        let outside = temp_dir();
        fs::create_dir_all(root_a.join("src")).unwrap();
        fs::create_dir_all(root_a.join("docs")).unwrap();
        fs::create_dir_all(root_b.join("src").join("nested")).unwrap();
        fs::write(root_a.join("src").join("app.rs"), "").unwrap();
        fs::write(root_a.join("docs").join("guide.md"), "").unwrap();
        fs::write(root_b.join("src").join("lib.rs"), "").unwrap();
        let deep_path = root_b.join("src").join("nested").join("deep.rs");
        fs::write(&deep_path, "").unwrap();
        let deep = fs::canonicalize(&deep_path).unwrap();
        let mut workspace = Workspace::default();
        workspace
            .restore_roots(&[root_a.clone(), root_b.clone()])
            .unwrap();
        let roots = workspace.roots().to_vec();
        let mut state = ExplorerState::default();
        state.sync_roots(&roots, None);
        state.configure(true, "src/**", "*.md", "", "");
        state.toggle(&roots[0].join("src"));
        state.toggle(&roots[1].join("src"));
        let rows_a = entries(state.rows_for_root(&workspace, &roots[0]));
        assert!(rows_a.contains(&("app.rs".to_owned(), 1)));
        assert!(!rows_a.iter().any(|(name, _)| name == "guide.md"));
        let rows_b = entries(state.rows_for_root(&workspace, &roots[1]));
        assert!(rows_b.contains(&("lib.rs".to_owned(), 1)));

        state.collapsed_roots.insert(roots[1].clone());
        state.reveal_path(&workspace, &deep);
        assert!(!state.collapsed_roots.contains(&roots[1]));
        assert!(state.expanded.contains(&roots[1].join("src")));
        assert!(state.expanded.contains(&roots[1].join("src").join("nested")));
        assert!(
            state
                .visible_rows(&workspace)
                .iter()
                .any(|row| matches!(row, TreeRow::Entry { entry, .. } if entry.path == deep))
        );
        let expanded_before = state.expanded.clone();
        let collapsed_before = state.collapsed_roots.clone();
        state.reveal_path(&workspace, &outside.join("elsewhere.txt"));
        assert_eq!(state.expanded, expanded_before);
        assert_eq!(state.collapsed_roots, collapsed_before);
        fs::remove_dir_all(root_a).unwrap();
        fs::remove_dir_all(root_b).unwrap();
    }

}
