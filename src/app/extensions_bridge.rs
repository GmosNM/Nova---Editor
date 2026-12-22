use super::*;
use crate::extensions::js_bridge::{
    JsDocumentInput, JsEditorInput, JsFileOperation, JsPendingKind, JsRange, JsSelection,
};
use serde_json::json;

enum TreeUiAction {
    Toggle {
        view_id: String,
        item_key: String,
        expand: bool,
    },
    Command {
        extension_id: String,
        command: String,
    },
}

fn render_extension_tree_items(
    ui: &mut egui::Ui,
    view: &crate::extensions::js_bridge::JsTreeView,
    parent_key: &str,
    depth: usize,
    bridge: &JsBridgeUiState,
    palette: &Palette,
    actions: &mut Vec<TreeUiAction>,
) {
    if depth > 32 {
        ui.label(RichText::new("Tree depth limit reached").color(palette.muted));
        return;
    }
    let cache_key = (view.id.clone(), parent_key.to_owned());
    if let Some(error) = bridge.tree_errors.get(&cache_key) {
        ui.colored_label(palette.error, format!("Tree view error: {error}"));
        return;
    }
    let Some(items) = bridge.tree_cache.get(&cache_key) else {
        ui.label(RichText::new("Loading...").color(palette.muted));
        return;
    };
    if items.is_empty() {
        if depth == 0 {
            ui.label(RichText::new("No items").color(palette.muted));
        }
        return;
    }
    for item in items {
        let item_key = (view.id.clone(), item.key.clone());
        let has_children = item.collapsible_state > 0;
        let expanded = bridge.tree_expanded.contains(&item_key);
        ui.horizontal(|ui| {
            if has_children {
                let arrow = if expanded { "▾" } else { "▸" };
                if ui.small_button(arrow).clicked() {
                    actions.push(TreeUiAction::Toggle {
                        view_id: view.id.clone(),
                        item_key: item.key.clone(),
                        expand: !expanded,
                    });
                }
            } else {
                ui.add_space(18.0);
            }
            let label = if item.description.trim().is_empty() {
                item.label.clone()
            } else {
                format!("{}  {}", item.label, item.description)
            };
            let label = if label.trim().is_empty() {
                "(unnamed)".to_owned()
            } else {
                label
            };
            let response = ui.selectable_label(false, label);
            let response = if item.tooltip.trim().is_empty() {
                response
            } else {
                response.on_hover_text(&item.tooltip)
            };
            if response.clicked()
                && let Some(command) = item.command.as_deref()
                && !command.trim().is_empty()
            {
                actions.push(TreeUiAction::Command {
                    extension_id: view.extension_id.clone(),
                    command: command.to_owned(),
                });
            }
        });
        if has_children && expanded {
            render_extension_tree_items(
                ui,
                view,
                &item.key,
                depth + 1,
                bridge,
                palette,
                actions,
            );
        }
    }
}

#[derive(Default)]
pub(super) struct JsBridgeUiState {
    pub active_id: Option<String>,
    loaded_id: Option<String>,
    pub quick_pick_query: String,
    pub quick_pick_index: usize,
    pub quick_pick_focus_pending: bool,
    pub quick_pick_checked: Vec<usize>,
    pub input_value: String,
    pub input_focus_pending: bool,
    pub message_focus_pending: bool,
    pub selected_output_channel: Option<String>,
    pub extension_terminals: std::collections::BTreeMap<String, u64>,
    extension_terminal_started: std::collections::BTreeSet<String>,
    extension_terminal_cwd: std::collections::BTreeMap<String, String>,
    extension_terminal_pid: std::collections::BTreeMap<String, u32>,
    extension_active_terminal: Option<String>,
    extension_debug_started: std::collections::BTreeSet<u64>,
    extension_debug_active: Option<u64>,
    pub webview_ui: std::collections::BTreeMap<String, crate::extensions::webview::WebviewUiState>,
    pub webview_views_open: bool,
    pub webview_views_seen: std::collections::BTreeSet<String>,
    pub webview_view_errors: std::collections::BTreeMap<String, String>,
    pub tree_views_open: bool,
    pub tree_views_seen: std::collections::BTreeSet<String>,
    pub tree_expanded: std::collections::BTreeSet<(String, String)>,
    pub tree_cache: std::collections::BTreeMap<(String, String), Vec<crate::extensions::js_bridge::JsTreeItem>>,
    pub tree_errors: std::collections::BTreeMap<(String, String), String>,
    pub scm_panel_open: bool,
    pub scm_seen: std::collections::BTreeSet<String>,
    pub scm_drafts: std::collections::BTreeMap<String, String>,
    pub scm_input_seen: std::collections::BTreeMap<String, String>,
    pub tests_panel_open: bool,
    pub tests_seen: std::collections::BTreeSet<String>,
    pub next_test_run: u64,
    pub chat_panel_open: bool,
    pub chat_seen: std::collections::BTreeSet<String>,
    pub chat_prompt: String,
    pub chat_participant: Option<String>,
    pub next_chat_request: u64,
    pub notebooks_panel_open: bool,
    pub notebooks_seen: std::collections::BTreeSet<String>,
    pub notebook_controllers: std::collections::BTreeMap<String, String>,
    pub auth_panel_open: bool,
    pub auth_seen: std::collections::BTreeSet<String>,
}

impl JsBridgeUiState {
    pub(super) fn dialog_active(
        &self,
        extensions: &crate::extensions::ExtensionManager,
    ) -> bool {
        let Some(id) = self.active_id.as_deref() else {
            return false;
        };
        extensions.js_pending_request(id).is_some_and(|pending| {
            pending.result.is_none()
                && matches!(
                    pending.kind,
                    JsPendingKind::Message { .. }
                        | JsPendingKind::QuickPick { .. }
                        | JsPendingKind::InputBox { .. }
                )
        })
    }
}

fn char_col_to_utf16(line: &str, char_col: usize) -> u32 {
    line.chars()
        .take(char_col)
        .map(|ch| ch.len_utf16() as u32)
        .sum()
}

fn cursor_to_js_position(lines: &[String], cursor: CursorPosition) -> (u32, u32) {
    let line = lines.get(cursor.row).map(String::as_str).unwrap_or("");
    (
        cursor.row as u32,
        char_col_to_utf16(line, cursor.col),
    )
}

fn js_position_to_cursor(lines: &[String], line: u32, character: u32) -> CursorPosition {
    let row = (line as usize).min(lines.len().saturating_sub(1));
    let col = utf16_column_to_char_index(lines.get(row).map(String::as_str).unwrap_or(""), character);
    CursorPosition { row, col }
}

fn selection_for_cursor(
    lines: &[String],
    anchor: CursorPosition,
    active: CursorPosition,
) -> JsSelection {
    let (anchor_line, anchor_character) = cursor_to_js_position(lines, anchor);
    let (active_line, active_character) = cursor_to_js_position(lines, active);
    JsSelection {
        anchor_line,
        anchor_character,
        active_line,
        active_character,
    }
}

fn js_selection_to_cursor(lines: &[String], selection: &JsSelection) -> (CursorPosition, CursorPosition) {
    (
        js_position_to_cursor(lines, selection.anchor_line, selection.anchor_character),
        js_position_to_cursor(lines, selection.active_line, selection.active_character),
    )
}

impl EditorApp {
    pub(super) fn language_id_for_path(&self, path: &Path) -> String {
        self.extension_language_for_path(path)
            .or_else(|| {
                path.extension()
                    .and_then(|extension| extension.to_str())
                    .map(|extension| extension.to_ascii_lowercase())
            })
            .unwrap_or_else(|| "plaintext".to_owned())
    }

    fn js_document_inputs(&self) -> Vec<JsDocumentInput> {
        self.tabs
            .iter()
            .filter_map(|(_, document)| {
                let path = document.file.clone()?;
                Some(JsDocumentInput {
                    language_id: self.language_id_for_path(&path),
                    path,
                    text: document.lines.join("\n"),
                    is_dirty: document.modified,
                })
            })
            .collect()
    }

    fn js_editor_inputs(&self) -> Vec<JsEditorInput> {
        let active_index = self.tabs.active_index();
        let mut editors = Vec::new();
        for (index, document) in self.tabs.iter() {
            let Some(path) = document.file.clone() else {
                continue;
            };
            let primary_anchor = document.selection_anchor.unwrap_or(CursorPosition {
                row: document.row,
                col: document.col,
            });
            let selection = selection_for_cursor(
                &document.lines,
                primary_anchor,
                CursorPosition {
                    row: document.row,
                    col: document.col,
                },
            );
            let mut selections = vec![selection.clone()];
            for &(start, end) in &document.extra_selections {
                let mut extra = selection_for_cursor(&document.lines, start, end);
                // Extra selections in Nova are ordered ranges, not directional anchors.
                if extra.anchor_line > extra.active_line
                    || (extra.anchor_line == extra.active_line
                        && extra.anchor_character > extra.active_character)
                {
                    std::mem::swap(&mut extra.anchor_line, &mut extra.active_line);
                    std::mem::swap(&mut extra.anchor_character, &mut extra.active_character);
                }
                selections.push(extra);
            }
            let visible_start = document.scroll_row.min(document.lines.len().saturating_sub(1));
            let visible_end = (visible_start + 48).min(document.lines.len().saturating_sub(1));
            let visible_ranges = vec![JsRange {
                start_line: visible_start as u32,
                start_character: 0,
                end_line: visible_end as u32,
                end_character: document
                    .lines
                    .get(visible_end)
                    .map(|line| char_col_to_utf16(line, line.chars().count()))
                    .unwrap_or(0),
            }];
            let tab_size = if index == active_index {
                self.active_tab_size()
            } else {
                self.config.tab_size_for_path(Some(&path))
            }
            .clamp(1, 16) as u32;
            editors.push(JsEditorInput {
                path,
                selection,
                selections,
                visible_ranges,
                tab_size,
                insert_spaces: true,
                view_column: 1,
            });
        }
        editors
    }

    pub(super) fn sync_extension_bridge(&mut self, focused: bool) {
        let roots = self.workspace.roots().to_vec();
        let trusted = self.workspace_trusted();
        let active_path = self.file.clone();
        let documents = self.js_document_inputs();
        let editors = self.js_editor_inputs();
        self.extensions.js_sync_editors(
            &roots,
            trusted,
            focused,
            active_path.as_deref(),
            documents,
            editors,
        );
    }

    pub(super) fn sync_extension_bridge_diagnostics(&mut self) {
        let (_revision, diagnostics) = self.extensions.js_diagnostics_snapshot();
        self.lsp.set_js_diagnostics(diagnostics.into_iter().collect());
    }

    pub(super) fn process_extension_bridge_requests(&mut self) {
        self.apply_js_terminal_actions();
        self.sync_js_terminal_events();
        self.apply_js_task_actions();
        self.apply_js_debug_actions();
        self.sync_js_debug_events();
        for (extension_id, notification) in self.extensions.take_js_webview_restore_notifications()
        {
            self.extensions
                .send_js_notification(&extension_id, &notification);
        }
        for (session_id, extension_id, message) in self.debug.drain_inline_outbound() {
            self.extensions.send_js_notification(
                &extension_id,
                &serde_json::json!({
                    "method": "debug/adapterMessage",
                    "params": { "sessionId": session_id, "message": message },
                }),
            );
        }
        for (session_id, result) in self.extensions.take_js_debug_adapter_replies() {
            self.debug.deliver_inline_message(session_id, result);
        }
        let pending = self.extensions.js_pending_snapshot();
        for request in pending {
            match &request.kind {
                JsPendingKind::ApplyEdit {
                    edits,
                    file_operations,
                } => {
                    let ok = self.apply_js_workspace_edit(edits.clone(), file_operations.clone());
                    self.extensions.resolve_js_pending(&request.id, json!(ok));
                }
                JsPendingKind::SaveDocument { path } => {
                    let path = path.clone();
                    let ok = self.save_document_for_extension(&path);
                    self.extensions.resolve_js_pending(&request.id, json!(ok));
                }
                JsPendingKind::SaveAll => {
                    let ok = self.save_all_for_extension();
                    self.extensions.resolve_js_pending(&request.id, json!(ok));
                }
                JsPendingKind::OpenDialog {
                    title,
                    default_path,
                    can_select_files,
                    can_select_folders,
                    can_select_many,
                    filters,
                } => {
                    let filter_pairs = filters
                        .iter()
                        .map(|filter| (filter.name.clone(), filter.patterns.clone()))
                        .collect::<Vec<_>>();
                    let result = if *can_select_folders && !*can_select_files {
                        let folder_title = if title.trim().is_empty() {
                            "Select Folder"
                        } else {
                            title.as_str()
                        };
                        choose_folder(folder_title).map(|path| path.into_iter().collect::<Vec<_>>())
                    } else {
                        choose_files_with_options(
                            default_path.as_ref(),
                            Some(title.as_str()),
                            &filter_pairs,
                            *can_select_many && *can_select_files,
                        )
                    };
                    let value = match result {
                        Ok(paths) if !paths.is_empty() => json!({
                            "paths": paths
                                .iter()
                                .map(|path| path.display().to_string())
                                .collect::<Vec<_>>()
                        }),
                        Ok(_) => serde_json::Value::Null,
                        Err(error) => {
                            self.extensions.record_extension_log(
                                &request.extension_id,
                                "error",
                                &format!("Open dialog failed: {error}"),
                            );
                            serde_json::Value::Null
                        }
                    };
                    self.extensions.resolve_js_pending(&request.id, value);
                }
                JsPendingKind::SaveDialog {
                    title,
                    default_path,
                    filters,
                } => {
                    let filter_pairs = filters
                        .iter()
                        .map(|filter| (filter.name.clone(), filter.patterns.clone()))
                        .collect::<Vec<_>>();
                    let title = if title.trim().is_empty() {
                        "Save As"
                    } else {
                        title.as_str()
                    };
                    let value = match choose_file_with_options(
                        true,
                        default_path.as_ref(),
                        Some(title),
                        &filter_pairs,
                    ) {
                        Ok(Some(path)) => json!({ "path": path.display().to_string() }),
                        Ok(None) => serde_json::Value::Null,
                        Err(error) => {
                            self.extensions.record_extension_log(
                                &request.extension_id,
                                "error",
                                &format!("Save dialog failed: {error}"),
                            );
                            serde_json::Value::Null
                        }
                    };
                    self.extensions.resolve_js_pending(&request.id, value);
                }
                JsPendingKind::ShowDocument {
                    path,
                    preserve_focus,
                    preview,
                    selection,
                } => {
                    let ok = self.show_document_for_extension(
                        path,
                        *preserve_focus,
                        *preview,
                        selection.clone(),
                    );
                    self.extensions.resolve_js_pending(&request.id, json!(ok));
                }
                _ => {}
            }
        }
        let has_active = self
            .extensions_bridge
            .active_id
            .as_deref()
            .and_then(|id| self.extensions.js_pending_request(id))
            .is_some_and(|pending| pending.result.is_none());
        if has_active {
            return;
        }
        self.extensions_bridge.active_id = None;
        let Some(next) = self.extensions.js_pending_snapshot().into_iter().find(|pending| {
            matches!(
                pending.kind,
                JsPendingKind::Message { .. }
                    | JsPendingKind::QuickPick { .. }
                    | JsPendingKind::InputBox { .. }
            )
        }) else {
            return;
        };
        let id = next.id.clone();
        if self.extensions_bridge.loaded_id.as_deref() != Some(id.as_str()) {
            self.extensions_bridge.loaded_id = Some(id.clone());
            self.extensions_bridge.quick_pick_query.clear();
            self.extensions_bridge.quick_pick_index = 0;
            self.extensions_bridge.quick_pick_checked.clear();
            match &next.kind {
                JsPendingKind::QuickPick {
                    items,
                    can_pick_many,
                    ..
                } => {
                    self.extensions_bridge.quick_pick_focus_pending = true;
                    if *can_pick_many {
                        self.extensions_bridge.quick_pick_checked = items
                            .iter()
                            .enumerate()
                            .filter(|(_, item)| item.picked)
                            .map(|(index, _)| index)
                            .collect();
                    }
                }
                JsPendingKind::InputBox { value, .. } => {
                    self.extensions_bridge.input_value = value.clone();
                    self.extensions_bridge.input_focus_pending = true;
                }
                JsPendingKind::Message { .. } => {
                    self.extensions_bridge.message_focus_pending = true;
                }
                _ => {}
            }
        }
        self.extensions_bridge.active_id = Some(id);
    }

    fn apply_js_debug_actions(&mut self) {
        use crate::extensions::js_bridge::JsDebugActionKind;
        let actions = self.extensions.take_js_debug_actions();
        for action in actions {
            match action.kind {
                JsDebugActionKind::Start(config) => {
                    if config.adapter.trim().is_empty() {
                        let existing = self
                            .debug
                            .launch_configs
                            .iter()
                            .find(|candidate| candidate.name.eq_ignore_ascii_case(&config.name))
                            .cloned();
                        if let Some(existing) = existing {
                            self.start_debug_configuration(existing);
                        } else {
                            self.extensions.record_extension_log(
                                &action.extension_id,
                                "error",
                                &format!("Debug configuration `{}` was not found", config.name),
                            );
                        }
                    } else {
                        self.start_debug_configuration(config);
                    }
                }
                JsDebugActionKind::Stop => self.debug_stop_session(),
            }
        }
    }

    fn sync_js_debug_events(&mut self) {
        let mut notifications = Vec::new();
        let mut started = self.extensions_bridge.extension_debug_started.clone();
        let mut live_ids = std::collections::BTreeSet::new();
        let mut terminated = Vec::new();
        for session in &self.debug.sessions {
            if session.state.active() {
                live_ids.insert(session.id);
                if started.insert(session.id) {
                    notifications.push(serde_json::json!({
                        "method": "debug/event",
                        "params": {
                            "event": "started",
                            "session": js_debug_session_value(session),
                        },
                    }));
                }
            } else if started.remove(&session.id) {
                terminated.push(serde_json::json!({
                    "method": "debug/event",
                    "params": {
                        "event": "terminated",
                        "session": js_debug_session_value(session),
                    },
                }));
            }
        }
        started.retain(|id| live_ids.contains(id));
        notifications.extend(terminated);
        let active_now = self.debug.active_session.filter(|id| live_ids.contains(id));
        if active_now != self.extensions_bridge.extension_debug_active {
            self.extensions_bridge.extension_debug_active = active_now;
            let session = active_now.and_then(|id| {
                self.debug
                    .sessions
                    .iter()
                    .find(|session| session.id == id)
                    .map(js_debug_session_value)
            });
            notifications.push(serde_json::json!({
                "method": "debug/event",
                "params": { "event": "active", "session": session },
            }));
        }
        self.extensions_bridge.extension_debug_started = started;
        for notification in notifications {
            self.extensions.broadcast_js_notification(&notification);
        }
    }

    fn apply_js_task_actions(&mut self) {
        let actions = self.extensions.take_js_task_actions();
        for action in actions {
            let spec = action.task;
            let task = crate::settings::TaskDefinition {
                name: spec.name,
                command: spec.command,
                args: spec.args,
                cwd: spec.cwd,
                env: spec.env,
                shell: String::new(),
                group: spec.group,
                problem_matcher: spec.problem_matcher,
                depends_on: spec.depends_on,
                background: spec.background,
            };
            if !task.is_complete() {
                self.extensions.record_extension_log(
                    &action.extension_id,
                    "error",
                    "Task is missing a name or command",
                );
                continue;
            }
            self.task_run_extension_task(task);
        }
    }

    pub(super) fn pump_js_terminal(
        extensions: &mut crate::extensions::ExtensionManager,
        terminal: &mut Terminal,
        bridge: &mut JsBridgeUiState,
    ) {
        Self::apply_js_terminal_actions_with(extensions, terminal, bridge);
        terminal.poll_results();
        Self::sync_js_terminal_events_with(extensions, terminal, bridge);
    }

    fn sync_js_terminal_events(&mut self) {
        Self::sync_js_terminal_events_with(
            &mut self.extensions,
            &mut self.terminal,
            &mut self.extensions_bridge,
        );
    }

    fn sync_js_terminal_events_with(
        extensions: &mut crate::extensions::ExtensionManager,
        terminal: &mut Terminal,
        bridge: &mut JsBridgeUiState,
    ) {
        let active_session = terminal.active_session_id();
        let panel_open = terminal.open;
        let keys = bridge
            .extension_terminals
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let mut active_key = None;
        let mut events = Vec::new();
        let split_key = |key: &str| {
            key.split_once("::")
                .map(|(extension, local)| (extension.to_string(), local.to_string()))
                .unwrap_or_else(|| (key.to_string(), String::new()))
        };
        for key in keys {
            let Some(&session_id) = bridge.extension_terminals.get(&key) else {
                continue;
            };
            let (extension_id, local_id) = split_key(&key);
            let snapshot = terminal.extension_session_snapshot(session_id);
            match snapshot {
                Some(snapshot) if snapshot.alive => {
                    if !bridge.extension_terminal_started.contains(&key) {
                        let Some(pid) = snapshot.pid else {
                            continue;
                        };
                        bridge.extension_terminal_started.insert(key.clone());
                        events.push((
                            extension_id.clone(),
                            serde_json::json!({
                                "method": "terminal/event",
                                "params": {
                                    "event": "opened",
                                    "id": local_id,
                                    "pid": pid,
                                    "cwd": snapshot.working_directory,
                                },
                            }),
                        ));
                        bridge.extension_terminal_pid.insert(key.clone(), pid);
                        if let Some(cwd) = &snapshot.working_directory {
                            bridge.extension_terminal_cwd.insert(key.clone(), cwd.clone());
                        }
                    } else if let Some(cwd) = &snapshot.working_directory {
                        let changed = bridge
                            .extension_terminal_cwd
                            .get(&key)
                            .is_none_or(|previous| previous != cwd);
                        if changed {
                            bridge.extension_terminal_cwd.insert(key.clone(), cwd.clone());
                            events.push((
                                extension_id.clone(),
                                serde_json::json!({
                                    "method": "terminal/event",
                                    "params": { "event": "cwd", "id": local_id, "cwd": cwd },
                                }),
                            ));
                        }
                    }
                    for shell_event in snapshot.shell_events {
                        let execution = serde_json::json!({
                            "executionId": format!("e{}", shell_event.execution_id),
                            "commandLine": shell_event.command_line,
                            "cwd": shell_event.cwd.as_ref().map(|path| path.display().to_string()),
                            "output": shell_event.output,
                        });
                        let mut params = serde_json::json!({
                            "event": if shell_event.finished { "shellExecutionEnd" } else { "shellExecutionStart" },
                            "id": local_id,
                            "execution": execution,
                        });
                        if shell_event.finished {
                            params["exitCode"] = serde_json::json!(shell_event.exit_code);
                        }
                        events.push((
                            extension_id.clone(),
                            serde_json::json!({
                                "method": "terminal/event",
                                "params": params,
                            }),
                        ));
                    }
                    if panel_open && active_session == Some(session_id) {
                        active_key = Some(key);
                    }
                }
                other => {
                    let exit_code = other.as_ref().and_then(|snapshot| snapshot.exit_code);
                    if let Some(snapshot) = other {
                        for shell_event in snapshot.shell_events {
                            if shell_event.finished {
                                events.push((
                                    extension_id.clone(),
                                    serde_json::json!({
                                        "method": "terminal/event",
                                        "params": {
                                            "event": "shellExecutionEnd",
                                            "id": local_id,
                                            "exitCode": shell_event.exit_code,
                                            "execution": {
                                                "executionId": format!("e{}", shell_event.execution_id),
                                                "commandLine": shell_event.command_line,
                                                "cwd": shell_event.cwd.as_ref().map(|path| path.display().to_string()),
                                                "output": shell_event.output,
                                            },
                                        },
                                    }),
                                ));
                            }
                        }
                    }
                    bridge.extension_terminals.remove(&key);
                    bridge.extension_terminal_cwd.remove(&key);
                    bridge.extension_terminal_pid.remove(&key);
                    if bridge.extension_terminal_started.remove(&key) {
                        events.push((
                            extension_id,
                            serde_json::json!({
                                "method": "terminal/event",
                                "params": { "event": "closed", "id": local_id, "exitCode": exit_code },
                            }),
                        ));
                    }
                }
            }
        }
        if active_key != bridge.extension_active_terminal {
            let previous = bridge.extension_active_terminal.take();
            if let Some(previous) = previous {
                let (extension_id, _) = split_key(&previous);
                if active_key.as_deref() != Some(previous.as_str()) {
                    events.push((
                        extension_id,
                        serde_json::json!({
                            "method": "terminal/event",
                            "params": { "event": "active", "id": null },
                        }),
                    ));
                }
            }
            if let Some(current) = &active_key {
                let (extension_id, local_id) = split_key(current);
                events.push((
                    extension_id,
                    serde_json::json!({
                        "method": "terminal/event",
                        "params": { "event": "active", "id": local_id },
                    }),
                ));
            }
            bridge.extension_active_terminal = active_key;
        }
        for (extension_id, notification) in events {
            extensions.send_js_notification(&extension_id, &notification);
        }
    }

    fn apply_js_terminal_actions(&mut self) {
        Self::apply_js_terminal_actions_with(
            &mut self.extensions,
            &mut self.terminal,
            &mut self.extensions_bridge,
        );
    }

    fn apply_js_terminal_actions_with(
        extensions: &mut crate::extensions::ExtensionManager,
        terminal: &mut Terminal,
        bridge: &mut JsBridgeUiState,
    ) {
        use crate::extensions::js_bridge::{JsTerminalActionKind, JsTerminalSpec};
        let actions = extensions.take_js_terminal_actions();
        if actions.is_empty() {
            return;
        }
        for action in actions {
            let key = format!("{}::{}", action.extension_id, action.local_id);
            match action.kind {
                JsTerminalActionKind::Create(spec) => {
                    if bridge.extension_terminals.contains_key(&key) {
                        continue;
                    }
                    let JsTerminalSpec {
                        name,
                        shell_path,
                        shell_args,
                        cwd,
                        env,
                        color,
                        icon,
                        hide_from_user,
                    } = spec;
                    match terminal.create_extension_session(
                        &name,
                        shell_path.as_deref(),
                        &shell_args,
                        cwd.as_deref(),
                        env,
                        color.as_deref(),
                        icon.as_deref(),
                        hide_from_user,
                    ) {
                        Ok(session_id) => {
                            bridge.extension_terminals.insert(key, session_id);
                        }
                        Err(error) => {
                            extensions.record_extension_log(
                                &action.extension_id,
                                "error",
                                &format!("Terminal `{name}` could not be created: {error}"),
                            );
                        }
                    }
                }
                JsTerminalActionKind::SendText { text, add_new_line } => {
                    if let Some(&session_id) = bridge.extension_terminals.get(&key)
                        && !terminal.send_extension_text(session_id, &text, add_new_line)
                    {
                        extensions.record_extension_log(
                            &action.extension_id,
                            "warning",
                            "Terminal is no longer running; input was not sent",
                        );
                    }
                }
                JsTerminalActionKind::Show { preserve_focus } => {
                    if let Some(&session_id) = bridge.extension_terminals.get(&key) {
                        terminal.show_extension_session(session_id, preserve_focus);
                    }
                }
                JsTerminalActionKind::Hide => {
                    if let Some(&session_id) = bridge.extension_terminals.get(&key) {
                        terminal.hide_extension_session(session_id);
                    }
                }
                JsTerminalActionKind::Rename { title } => {
                    if let Some(&session_id) = bridge.extension_terminals.get(&key) {
                        terminal.rename_session(session_id, &title);
                    }
                }
                JsTerminalActionKind::Dispose => {
                    if let Some(&session_id) = bridge.extension_terminals.get(&key) {
                        terminal.close_session_by_id(session_id);
                    }
                }
            }
        }
    }

    fn save_document_for_extension(&mut self, path: &Path) -> bool {
        let index = self
            .tabs
            .iter()
            .find(|(_, document)| {
                document
                    .file
                    .as_deref()
                    .is_some_and(|open| crate::debug::same_path(open, path))
            })
            .map(|(index, _)| index);
        let Some(index) = index else {
            return false;
        };
        let previous = self.tabs.active_index();
        let switched = index != previous;
        if switched {
            self.switch_active_tab(index);
        }
        let saved = self.save_to_path_with_format(path.to_path_buf(), true);
        if switched {
            self.switch_active_tab(previous);
            self.reset_search_for_active_document();
        }
        saved
    }

    fn save_all_for_extension(&mut self) -> bool {
        let targets: Vec<PathBuf> = self
            .tabs
            .iter()
            .filter_map(|(_, document)| {
                (document.modified)
                    .then(|| document.file.clone())
                    .flatten()
            })
            .collect();
        if targets.is_empty() {
            return true;
        }
        let previous = self.tabs.active_index();
        let mut all_saved = true;
        for path in targets {
            let Some(index) = self
                .tabs
                .iter()
                .find(|(_, document)| document.file.as_ref() == Some(&path))
                .map(|(index, _)| index)
            else {
                continue;
            };
            if index != self.tabs.active_index() {
                self.switch_active_tab(index);
            }
            if !self.save_to_path_with_format(path, true) {
                all_saved = false;
            }
        }
        if previous != self.tabs.active_index() {
            self.switch_active_tab(previous);
            self.reset_search_for_active_document();
        }
        all_saved
    }

    fn show_document_for_extension(
        &mut self,
        path: &Path,
        preserve_focus: bool,
        preview: bool,
        range: Option<JsRange>,
    ) -> bool {
        if !path.exists() {
            return false;
        }
        let already_open = self
            .tabs
            .iter()
            .any(|(_, document)| {
                document
                    .file
                    .as_deref()
                    .is_some_and(|open| crate::debug::same_path(open, path))
            });
        if already_open {
            let index = self
                .tabs
                .iter()
                .find(|(_, document)| {
                    document
                        .file
                        .as_deref()
                        .is_some_and(|open| crate::debug::same_path(open, path))
                })
                .map(|(index, _)| index);
            if let Some(index) = index {
                self.switch_active_tab(index);
            }
        } else {
            self.open_path_with_preview(path.to_path_buf(), preview);
            if self.file.is_none() {
                return false;
            }
        }
        if let Some(range) = range {
            let anchor = js_position_to_cursor(&self.lines, range.start_line, range.start_character);
            let active = js_position_to_cursor(&self.lines, range.end_line, range.end_character);
            self.selection_anchor = (anchor != active).then_some(anchor);
            self.row = active.row;
            self.col = active.col;
            self.clamp_cursor();
            self.focus_initialized = false;
        }
        self.cursor_follow_pending = true;
        if !preserve_focus {
            self.editor_focus_pending = true;
        }
        true
    }

    fn apply_js_workspace_edit(
        &mut self,
        edits: Vec<lsp::DocumentEdit>,
        file_operations: Vec<JsFileOperation>,
    ) -> bool {
        struct PreparedEdit {
            path: PathBuf,
            result: String,
            open_index: Option<usize>,
        }
        let mut prepared = Vec::new();
        for document in edits {
            let Some(path) = lsp::uri_to_path(&document.uri) else {
                self.status = "Extension edit failed: unsupported URI".to_owned();
                return false;
            };
            let open = self
                .tabs
                .iter()
                .find(|(_, doc)| {
                    doc.file
                        .as_deref()
                        .is_some_and(|open| crate::debug::same_path(open, &path))
                })
                .map(|(index, doc)| (index, doc.lines.join("\n")));
            let (source, open_index) = match open {
                Some((index, source)) => (source, Some(index)),
                None => {
                    let source = if path.exists() {
                        match fs::read_to_string(&path) {
                            Ok(content) => content.replace("\r\n", "\n"),
                            Err(error) => {
                                self.status = format!("Extension edit failed: {error}");
                                return false;
                            }
                        }
                    } else {
                        String::new()
                    };
                    (source, None)
                }
            };
            let result = match apply_text_edits(&source, &document.edits) {
                Ok(result) => result,
                Err(error) => {
                    self.status = format!("Extension edit failed: {error}");
                    return false;
                }
            };
            if prepared.iter().any(|item: &PreparedEdit| item.path == path) {
                self.status = "Extension edit failed: duplicate document edits".to_owned();
                return false;
            }
            let path = fs::canonicalize(&path).unwrap_or(path);
            prepared.push(PreparedEdit {
                path,
                result,
                open_index,
            });
        }
        let original = self.tabs.active_index();
        for item in prepared {
            if let Some(index) = item.open_index {
                if index != self.tabs.active_index() {
                    self.switch_active_tab(index);
                }
                self.undo_group_active = false;
                self.record_undo();
                self.lines = item.result.split('\n').map(str::to_owned).collect();
                self.clamp_cursor();
                self.undo_group_active = false;
                self.selection_anchor = None;
                self.extra_cursors.clear();
                self.extra_selections.clear();
                self.changed();
            } else {
                let result = match fs::write(&item.path, item.result.as_bytes()) {
                    Ok(()) => Ok(()),
                    Err(error) => Err(error),
                };
                if let Err(error) = result {
                    self.status = format!(
                        "Extension edit failed for {}: {error}",
                        item.path.display()
                    );
                    self.switch_active_tab(original);
                    return false;
                }
            }
        }
        if original != self.tabs.active_index() {
            self.switch_active_tab(original);
            self.reset_search_for_active_document();
        }
        for operation in file_operations {
            if let Err(error) = self.apply_js_file_operation(&operation) {
                self.status = format!("Extension file operation failed: {error}");
                return false;
            }
        }
        true
    }

    fn apply_js_file_operation(&mut self, operation: &JsFileOperation) -> Result<(), String> {
        let path = &operation.path;
        match operation.kind.as_str() {
            "create" => {
                if path.exists() {
                    if operation.ignore_if_exists {
                        return Ok(());
                    }
                    if !operation.overwrite {
                        return Err(format!("{} already exists", path.display()));
                    }
                }
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent)
                        .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
                }
                fs::write(path, b"")
                    .map_err(|error| format!("could not create {}: {error}", path.display()))?;
                Ok(())
            }
            "delete" => {
                if !path.exists() {
                    if operation.ignore_if_not_exists {
                        return Ok(());
                    }
                    return Err(format!("{} does not exist", path.display()));
                }
                if path.is_dir() {
                    if operation.recursive {
                        fs::remove_dir_all(path)
                    } else {
                        fs::remove_dir(path)
                    }
                } else {
                    fs::remove_file(path)
                }
                .map_err(|error| format!("could not delete {}: {error}", path.display()))
            }
            "rename" => {
                let Some(new_path) = operation.new_path.as_deref() else {
                    return Err("rename is missing the destination path".to_owned());
                };
                if !path.exists() {
                    return Err(format!("{} does not exist", path.display()));
                }
                if new_path.exists() {
                    if operation.ignore_if_exists {
                        return Ok(());
                    }
                    if !operation.overwrite {
                        return Err(format!("{} already exists", new_path.display()));
                    }
                }
                if let Some(parent) = new_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent)
                        .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
                }
                fs::rename(path, new_path)
                    .map_err(|error| format!("could not rename {}: {error}", path.display()))?;
                for (_, document) in self.tabs.iter_mut() {
                    if document
                        .file
                        .as_deref()
                        .is_some_and(|open| crate::debug::same_path(open, path))
                    {
                        document.file = Some(new_path.to_path_buf());
                    }
                }
                Ok(())
            }
            other => Err(format!("unsupported file operation `{other}`")),
        }
    }

    pub(super) fn apply_extension_reveals_and_selections(&mut self) {
        for request in self.extensions.drain_js_selection_requests() {
            let Some(index) = self
                .tabs
                .iter()
                .find(|(_, document)| {
                    document
                        .file
                        .as_deref()
                        .is_some_and(|open| crate::debug::same_path(open, &request.path))
                })
                .map(|(index, _)| index)
            else {
                continue;
            };
            if index != self.tabs.active_index() {
                self.switch_active_tab(index);
            }
            let Some(first) = request.selections.first().cloned() else {
                continue;
            };
            let primary = js_selection_to_cursor(&self.lines, &first);
            self.selection_anchor = (primary.0 != primary.1).then_some(primary.0);
            self.row = primary.1.row;
            self.col = primary.1.col;
            self.extra_selections.clear();
            for selection in request.selections.iter().skip(1) {
                let (anchor, active) = js_selection_to_cursor(&self.lines, selection);
                let (start, end) = if anchor <= active {
                    (anchor, active)
                } else {
                    (active, anchor)
                };
                if start != end {
                    self.extra_selections.push((start, end));
                }
            }
            self.clamp_cursor();
            self.cursor_follow_pending = true;
            self.editor_focus_pending = true;
            self.focus_initialized = false;
        }
        for request in self.extensions.drain_js_reveals() {
            let index = self
                .tabs
                .iter()
                .find(|(_, document)| {
                    document
                        .file
                        .as_deref()
                        .is_some_and(|open| crate::debug::same_path(open, &request.path))
                })
                .map(|(index, _)| index);
            let Some(index) = index else {
                if request.path.exists() {
                    self.open_path(request.path.clone());
                }
                continue;
            };
            if index != self.tabs.active_index() {
                self.switch_active_tab(index);
            }
            let position = js_position_to_cursor(
                &self.lines,
                request.range.start_line,
                request.range.start_character,
            );
            if request.reveal_type <= 1 {
                self.selection_anchor = None;
                self.row = position.row;
                self.col = position.col;
                self.clamp_cursor();
            }
            let visible_rows = 32usize;
            if request.reveal_type == 2 {
                self.scroll_row = position.row.saturating_sub(visible_rows / 2);
            } else if position.row < self.scroll_row {
                self.scroll_row = position.row;
            } else if position.row >= self.scroll_row + visible_rows {
                self.scroll_row = position.row.saturating_sub(visible_rows / 2);
            }
            self.display_scroll_row = self.scroll_row as f32;
            self.wheel_scroll_remainder = 0.0;
            if request.reveal_type == 1 {
                self.cursor_follow_pending = true;
            }
        }
    }

    pub(super) fn show_extensions_bridge_dialogs(&mut self, ctx: &egui::Context) {
        let Some(id) = self.extensions_bridge.active_id.clone() else {
            return;
        };
        let Some(pending) = self.extensions.js_pending_request(&id) else {
            self.extensions_bridge.active_id = None;
            return;
        };
        if pending.result.is_some() {
            self.extensions_bridge.active_id = None;
            self.extensions_bridge.loaded_id = None;
            return;
        }
        let mut resolution: Option<serde_json::Value> = None;
        match &pending.kind {
            JsPendingKind::Message {
                severity,
                message,
                modal,
                detail,
                items,
            } => {
                let title = match severity.as_str() {
                    "error" => "Extension Error",
                    "warning" => "Extension Warning",
                    _ => "Extension Message",
                };
                let mut visible = true;
                egui::Window::new(title)
                    .open(&mut visible)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label(RichText::new(message).strong());
                        if !detail.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(detail).color(self.palette.muted));
                        }
                        ui.label(
                            RichText::new(format!("From {}", pending.extension_id))
                                .size(10.0)
                                .color(self.palette.muted),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            for (index, item) in items.iter().enumerate() {
                                let response = ui.button(item);
                                if *modal && self.extensions_bridge.message_focus_pending {
                                    response.request_focus();
                                }
                                if response.clicked() {
                                    resolution = Some(json!(index));
                                }
                            }
                            if items.is_empty() {
                                let response = ui.button("Close");
                                if *modal && self.extensions_bridge.message_focus_pending {
                                    response.request_focus();
                                }
                                if response.clicked() {
                                    resolution = Some(serde_json::Value::Null);
                                }
                            }
                        });
                    });
                if ctx.input(|input| input.key_pressed(Key::Escape))
                    || ctx.input(|input| input.key_pressed(Key::Enter) && items.is_empty())
                    || !visible
                {
                    resolution = Some(serde_json::Value::Null);
                }
                self.extensions_bridge.message_focus_pending = false;
            }
            JsPendingKind::QuickPick {
                title,
                placeholder,
                can_pick_many,
                match_on_description,
                match_on_detail,
                items,
                ..
            } => {
                let query = self.extensions_bridge.quick_pick_query.to_ascii_lowercase();
                let filtered: Vec<usize> = items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        if query.is_empty() {
                            return true;
                        }
                        item.label.to_ascii_lowercase().contains(&query)
                            || (*match_on_description
                                && item.description.to_ascii_lowercase().contains(&query))
                            || (*match_on_detail
                                && item.detail.to_ascii_lowercase().contains(&query))
                    })
                    .map(|(index, _)| index)
                    .collect();
                if self.extensions_bridge.quick_pick_index >= filtered.len() {
                    self.extensions_bridge.quick_pick_index = filtered.len().saturating_sub(1);
                }
                let window_title = if title.trim().is_empty() {
                    "Quick Pick".to_owned()
                } else {
                    title.clone()
                };
                let mut visible = true;
                egui::Window::new(window_title)
                    .open(&mut visible)
                    .collapsible(false)
                    .resizable(false)
                    .default_width(480.0)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.extensions_bridge.quick_pick_query)
                                .hint_text(if placeholder.trim().is_empty() {
                                    "Type to filter"
                                } else {
                                    placeholder.as_str()
                                })
                                .desired_width(f32::INFINITY),
                        );
                        if self.extensions_bridge.quick_pick_focus_pending {
                            response.request_focus();
                            self.extensions_bridge.quick_pick_focus_pending = false;
                        }
                        if !query.is_empty() && self.extensions_bridge.quick_pick_index < filtered.len() {
                            // Keep the highlighted entry valid as the query shrinks.
                        }
                        if filtered.is_empty() {
                            ui.label(RichText::new("No matching items").color(self.palette.muted));
                        }
                        egui::ScrollArea::vertical()
                            .max_height(280.0)
                            .show(ui, |ui| {
                                for (position, &original_index) in filtered.iter().enumerate() {
                                    let item = &items[original_index];
                                    let active =
                                        position == self.extensions_bridge.quick_pick_index;
                                    ui.horizontal(|ui| {
                                        if *can_pick_many {
                                            let mut checked = self
                                                .extensions_bridge
                                                .quick_pick_checked
                                                .contains(&original_index);
                                            if ui.checkbox(&mut checked, "").changed() {
                                                if checked {
                                                    self.extensions_bridge
                                                        .quick_pick_checked
                                                        .push(original_index);
                                                } else {
                                                    self.extensions_bridge
                                                        .quick_pick_checked
                                                        .retain(|index| *index != original_index);
                                                }
                                            }
                                        }
                                        let label = if item.description.is_empty() {
                                            item.label.clone()
                                        } else {
                                            format!("{}  {}", item.label, item.description)
                                        };
                                        if ui.selectable_label(active, label).clicked() {
                                            self.extensions_bridge.quick_pick_index = position;
                                            if !*can_pick_many {
                                                resolution = Some(json!(original_index));
                                            }
                                        }
                                    });
                                    if !item.detail.is_empty() {
                                        ui.label(
                                            RichText::new(&item.detail)
                                                .size(10.0)
                                                .color(self.palette.muted),
                                        );
                                    }
                                }
                            });
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("Accept").clicked() {
                                resolution = Some(if *can_pick_many {
                                    json!(self.extensions_bridge.quick_pick_checked)
                                } else {
                                    filtered
                                        .get(self.extensions_bridge.quick_pick_index)
                                        .map(|index| json!(index))
                                        .unwrap_or(serde_json::Value::Null)
                                });
                            }
                            if ui.button("Cancel").clicked() {
                                resolution = Some(serde_json::Value::Null);
                            }
                        });
                    });
                let up = ctx.input(|input| input.key_pressed(Key::ArrowUp));
                let down = ctx.input(|input| input.key_pressed(Key::ArrowDown));
                if up && !filtered.is_empty() {
                    self.extensions_bridge.quick_pick_index =
                        self.extensions_bridge.quick_pick_index.saturating_sub(1);
                }
                if down && !filtered.is_empty() {
                    self.extensions_bridge.quick_pick_index =
                        (self.extensions_bridge.quick_pick_index + 1).min(filtered.len() - 1);
                }
                if resolution.is_none()
                    && !filtered.is_empty()
                    && ctx.input(|input| input.key_pressed(Key::Enter))
                {
                    resolution = Some(if *can_pick_many {
                        json!(self.extensions_bridge.quick_pick_checked)
                    } else {
                        json!(filtered[self.extensions_bridge.quick_pick_index])
                    });
                }
                if ctx.input(|input| input.key_pressed(Key::Escape)) || !visible {
                    resolution = Some(serde_json::Value::Null);
                }
            }
            JsPendingKind::InputBox {
                title,
                prompt,
                placeholder,
                password,
                ..
            } => {
                let window_title = if title.trim().is_empty() {
                    "Input".to_owned()
                } else {
                    title.clone()
                };
                let mut visible = true;
                let mut enter = false;
                egui::Window::new(window_title)
                    .open(&mut visible)
                    .collapsible(false)
                    .resizable(false)
                    .default_width(420.0)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        if !prompt.is_empty() {
                            ui.label(prompt);
                        }
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.extensions_bridge.input_value)
                                .hint_text(placeholder.as_str())
                                .password(*password)
                                .desired_width(f32::INFINITY),
                        );
                        if self.extensions_bridge.input_focus_pending {
                            response.request_focus();
                            self.extensions_bridge.input_focus_pending = false;
                        }
                        add_text_edit_context_menu(
                            &response,
                            ctx,
                            &self.extensions_bridge.input_value,
                        );
                        enter = response.lost_focus()
                            && ui.input(|input| input.key_pressed(Key::Enter));
                        ui.horizontal(|ui| {
                            if ui.button("OK").clicked() {
                                resolution = Some(json!(self.extensions_bridge.input_value));
                            }
                            if ui.button("Cancel").clicked() {
                                resolution = Some(serde_json::Value::Null);
                            }
                        });
                    });
                if resolution.is_none()
                    && (enter || ctx.input(|input| input.key_pressed(Key::Enter)))
                {
                    resolution = Some(json!(self.extensions_bridge.input_value));
                }
                if ctx.input(|input| input.key_pressed(Key::Escape)) || !visible {
                    resolution = Some(serde_json::Value::Null);
                }
            }
            _ => {
                self.extensions_bridge.active_id = None;
                return;
            }
        }
        if let Some(value) = resolution {
            self.extensions.resolve_js_pending(&id, value);
            self.extensions_bridge.active_id = None;
            self.extensions_bridge.loaded_id = None;
            self.editor_focus_pending = true;
            ctx.request_repaint();
        }
    }

    pub(super) fn show_extension_webviews(&mut self, ctx: &egui::Context) {
        let panels = self.extensions.js_webview_panels();
        let ids: std::collections::BTreeSet<String> =
            panels.iter().map(|panel| panel.id.clone()).collect();
        self.extensions_bridge
            .webview_ui
            .retain(|id, _| ids.contains(id));
        if panels.is_empty() {
            return;
        }
        let mut close = Vec::new();
        let mut pending_messages: Vec<(String, Vec<serde_json::Value>)> = Vec::new();
        for panel in panels {
            let mut visible = true;
            let title = if panel.title.trim().is_empty() {
                "Extension Webview".to_owned()
            } else {
                panel.title.clone()
            };
            let mut actions = Vec::new();
            egui::Window::new(title)
                .id(egui::Id::unique(("extension-webview", &panel.id)))
                .open(&mut visible)
                .resizable(true)
                .default_size([760.0, 540.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} · {}", panel.extension_id, panel.view_type))
                                .size(10.0)
                                .color(self.palette.muted),
                        );
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt(("extension-webview-scroll", &panel.id))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let state = self
                                .extensions_bridge
                                .webview_ui
                                .entry(panel.id.clone())
                                .or_default();
                            actions = crate::extensions::webview::render_interactive(
                                ui,
                                &panel.html,
                                &self.palette,
                                state,
                            );
                        });
                });
            if !visible {
                close.push(panel.id);
            } else if !actions.is_empty() {
                pending_messages.push((panel.id.clone(), actions));
            }
        }
        for (id, messages) in pending_messages {
            for message in messages {
                self.extensions.send_js_webview_message(&id, message);
            }
        }
        for id in close {
            self.extensions.close_js_webview(&id);
        }
    }

    pub(super) fn show_extension_output_channels(&mut self, ctx: &egui::Context) {
        let channels: Vec<_> = self
            .extensions
            .js_output_channels()
            .into_iter()
            .filter(|channel| channel.visible)
            .collect();
        if channels.is_empty() {
            self.extensions_bridge.selected_output_channel = None;
            return;
        }
        if !channels.iter().any(|channel| {
            self.extensions_bridge.selected_output_channel.as_deref() == Some(channel.id.as_str())
        }) {
            self.extensions_bridge.selected_output_channel = Some(channels[0].id.clone());
        }
        let selected_id = self
            .extensions_bridge
            .selected_output_channel
            .clone()
            .unwrap_or_default();
        let mut visible = true;
        let mut select: Option<String> = None;
        let mut clear: Option<String> = None;
        let mut hide: Option<String> = None;
        egui::Window::new("Output")
            .id(egui::Id::unique("extension-output-channels"))
            .open(&mut visible)
            .resizable(true)
            .default_size([760.0, 360.0])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for channel in &channels {
                        let title = if channel.name.trim().is_empty() {
                            "Output"
                        } else {
                            channel.name.as_str()
                        };
                        if ui
                            .selectable_label(selected_id == channel.id, title)
                            .clicked()
                        {
                            select = Some(channel.id.clone());
                        }
                    }
                });
                ui.separator();
                if let Some(channel) = channels.iter().find(|channel| channel.id == selected_id) {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} · {}", channel.extension_id, channel.name))
                                .size(10.0)
                                .color(self.palette.muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Hide").clicked() {
                                hide = Some(channel.id.clone());
                            }
                            if ui.small_button("Clear").clicked() {
                                clear = Some(channel.id.clone());
                            }
                        });
                    });
                    ui.separator();
                    let empty = channel.text.is_empty();
                    let text = if empty {
                        "(no output)".to_owned()
                    } else {
                        channel.text.clone()
                    };
                    egui::ScrollArea::both()
                        .id_salt(("extension-output-scroll", &channel.id))
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let color = if empty {
                                self.palette.muted
                            } else {
                                self.palette.text
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text).monospace().size(12.0).color(color),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                }
            });
        if let Some(id) = select {
            self.extensions_bridge.selected_output_channel = Some(id);
        }
        if let Some(id) = clear {
            self.extensions.clear_js_output_channel(&id);
        }
        if let Some(id) = hide {
            self.extensions.set_js_output_channel_visible(&id, false);
            if self.extensions_bridge.selected_output_channel.as_deref() == Some(id.as_str()) {
                self.extensions_bridge.selected_output_channel = None;
            }
        }
        if !visible {
            for channel in &channels {
                self.extensions
                    .set_js_output_channel_visible(&channel.id, false);
            }
            self.extensions_bridge.selected_output_channel = None;
        }
    }

    pub(super) fn show_extension_webview_views(&mut self, ctx: &egui::Context) {
        let views = self.extensions.js_webview_views();
        let ids: std::collections::BTreeSet<String> =
            views.iter().map(|view| view.id.clone()).collect();
        let has_new_view = ids
            .iter()
            .any(|id| !self.extensions_bridge.webview_views_seen.contains(id));
        self.extensions_bridge
            .webview_views_seen
            .retain(|id| ids.contains(id));
        self.extensions_bridge
            .webview_view_errors
            .retain(|id, _| ids.contains(id));
        if has_new_view {
            self.extensions_bridge
                .webview_views_seen
                .extend(ids.iter().cloned());
            if !ids.is_empty() {
                self.extensions_bridge.webview_views_open = true;
            }
        }
        if views.is_empty() || !self.extensions_bridge.webview_views_open {
            if views.is_empty() {
                self.extensions_bridge.webview_ui.clear();
            }
            return;
        }
        for view in &views {
            if view.resolved
                || self.extensions_bridge.webview_view_errors.contains_key(&view.id)
            {
                continue;
            }
            if let Err(error) = self.extensions.resolve_js_webview_view(&view.id) {
                self.extensions_bridge
                    .webview_view_errors
                    .insert(view.id.clone(), error);
            }
        }
        let views = self.extensions.js_webview_views();
        let view_ids: std::collections::BTreeSet<String> =
            views.iter().map(|view| view.id.clone()).collect();
        let panel_ids: std::collections::BTreeSet<String> = self
            .extensions
            .js_webview_panels()
            .into_iter()
            .map(|panel| panel.id)
            .collect();
        self.extensions_bridge
            .webview_ui
            .retain(|id, _| view_ids.contains(id) || panel_ids.contains(id));
        let mut visible = true;
        let mut pending_messages: Vec<(String, Vec<serde_json::Value>)> = Vec::new();
        egui::Window::new("Extension Webview Views")
            .id(egui::Id::unique("extension-webview-views"))
            .open(&mut visible)
            .resizable(true)
            .default_size([420.0, 520.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("extension-webview-views-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for view in &views {
                            let title = if view.title.trim().is_empty() {
                                view.view_id.clone()
                            } else {
                                view.title.clone()
                            };
                            let title = if title.trim().is_empty() {
                                "Webview View".to_owned()
                            } else {
                                title
                            };
                            let mut actions = Vec::new();
                            egui::CollapsingHeader::new(RichText::new(title).strong())
                                .id_salt(("extension-webview-view", &view.id))
                                .default_open(true)
                                .show(ui, |ui| {
                                    if !view.description.trim().is_empty() {
                                        ui.label(
                                            RichText::new(&view.description)
                                                .size(11.0)
                                                .color(self.palette.muted),
                                        );
                                    }
                                    if let Some(error) =
                                        self.extensions_bridge.webview_view_errors.get(&view.id)
                                    {
                                        ui.colored_label(
                                            self.palette.error,
                                            format!("Webview view error: {error}"),
                                        );
                                    } else if !view.resolved && view.html.is_empty() {
                                        ui.label(
                                            RichText::new("Resolving...")
                                                .color(self.palette.muted),
                                        );
                                    } else if view.html.trim().is_empty() {
                                        ui.label(
                                            RichText::new("(empty webview)")
                                                .color(self.palette.muted),
                                        );
                                    } else {
                                        let state = self
                                            .extensions_bridge
                                            .webview_ui
                                            .entry(view.id.clone())
                                            .or_default();
                                        actions = crate::extensions::webview::render_interactive(
                                            ui,
                                            &view.html,
                                            &self.palette,
                                            state,
                                        );
                                    }
                                });
                            if !actions.is_empty() {
                                pending_messages.push((view.id.clone(), actions));
                            }
                        }
                    });
            });
        for (id, messages) in pending_messages {
            for message in messages {
                self.extensions.send_js_webview_view_message(&id, message);
            }
        }
        if !visible {
            self.extensions_bridge.webview_views_open = false;
        }
    }

    fn load_extension_tree_children(&mut self, view_id: &str, parent_key: &str) {
        let key = (view_id.to_owned(), parent_key.to_owned());
        if self.extensions_bridge.tree_cache.contains_key(&key)
            || self.extensions_bridge.tree_errors.contains_key(&key)
        {
            return;
        }
        let parent = if parent_key.is_empty() {
            None
        } else {
            Some(parent_key)
        };
        match self.extensions.js_tree_children(view_id, parent) {
            Ok(items) => {
                self.extensions_bridge.tree_errors.remove(&key);
                self.extensions_bridge.tree_cache.insert(key, items);
            }
            Err(error) => {
                self.extensions_bridge.tree_errors.insert(key, error);
            }
        }
    }

    pub(super) fn show_extension_tree_views(&mut self, ctx: &egui::Context) {
        let views = self.extensions.js_tree_views();
        let ids: std::collections::BTreeSet<String> =
            views.iter().map(|view| view.id.clone()).collect();
        let has_new_view = ids
            .iter()
            .any(|id| !self.extensions_bridge.tree_views_seen.contains(id));
        self.extensions_bridge
            .tree_views_seen
            .retain(|id| ids.contains(id));
        if has_new_view {
            self.extensions_bridge
                .tree_views_seen
                .extend(ids.iter().cloned());
            if !ids.is_empty() {
                self.extensions_bridge.tree_views_open = true;
            }
        }
        self.extensions_bridge
            .tree_cache
            .retain(|(view, _), _| ids.contains(view));
        self.extensions_bridge
            .tree_errors
            .retain(|(view, _), _| ids.contains(view));
        self.extensions_bridge
            .tree_expanded
            .retain(|(view, _)| ids.contains(view));
        if views.is_empty() {
            return;
        }
        if !self.extensions_bridge.tree_views_open {
            return;
        }
        for view in &views {
            self.load_extension_tree_children(&view.id, "");
        }
        let mut visible = true;
        let mut actions: Vec<TreeUiAction> = Vec::new();
        egui::Window::new("Extension Views")
            .id(egui::Id::unique("extension-tree-views"))
            .open(&mut visible)
            .resizable(true)
            .default_size([320.0, 440.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("extension-tree-views-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for view in &views {
                            let title = if view.title.trim().is_empty() {
                                view.view_id.clone()
                            } else {
                                view.title.clone()
                            };
                            let title = if title.trim().is_empty() {
                                "Extension View".to_owned()
                            } else {
                                title
                            };
                            egui::CollapsingHeader::new(RichText::new(title).strong())
                                .id_salt(("extension-tree-view", &view.id))
                                .default_open(true)
                                .show(ui, |ui| {
                                    render_extension_tree_items(
                                        ui,
                                        view,
                                        "",
                                        0,
                                        &self.extensions_bridge,
                                        &self.palette,
                                        &mut actions,
                                    );
                                });
                        }
                    });
            });
        if !visible {
            self.extensions_bridge.tree_views_open = false;
        }
        for action in actions {
            match action {
                TreeUiAction::Toggle {
                    view_id,
                    item_key,
                    expand,
                } => {
                    let key = (view_id.clone(), item_key.clone());
                    if expand {
                        self.extensions_bridge.tree_expanded.insert(key);
                        self.load_extension_tree_children(&view_id, &item_key);
                    } else {
                        self.extensions_bridge.tree_expanded.remove(&key);
                    }
                }
                TreeUiAction::Command {
                    extension_id,
                    command,
                } => {
                    self.dispatch_extension_command(&extension_id, &command);
                }
            }
        }
    }

    pub(super) fn show_extension_progress(&mut self, ctx: &egui::Context) {
        let items = self.extensions.js_progress_items();
        if items.is_empty() {
            return;
        }
        let mut cancel: Option<String> = None;
        egui::Area::new(egui::Id::unique("extension-progress-area"))
            .anchor(Align2::RIGHT_TOP, Vec2::new(-12.0, 44.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(self.palette.panel)
                    .stroke(Stroke::new(1.0, self.palette.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        for item in &items {
                            ui.horizontal(|ui| {
                                let title = if item.title.trim().is_empty() {
                                    format!("{}: working", item.extension_id)
                                } else if item.message.trim().is_empty() {
                                    item.title.clone()
                                } else {
                                    format!("{}: {}", item.title, item.message)
                                };
                                ui.label(RichText::new(title).size(11.5));
                                if item.cancellable && ui.small_button("Cancel").clicked() {
                                    cancel = Some(item.token_id.clone());
                                }
                            });
                        }
                    });
            });
        if let Some(token) = cancel {
            self.extensions.cancel_js_progress(&token);
        }
    }
}


fn js_debug_session_value(session: &crate::debug::DebugSession) -> serde_json::Value {
    let parameters = serde_json::json!({
        "id": session.id.to_string(),
        "type": crate::extensions::js_bridge::launch_configuration_debug_type(&session.config),
        "name": session.config.name,
        "configuration": crate::extensions::js_bridge::launch_configuration_to_js_value(&session.config),
    });
    parameters
}
