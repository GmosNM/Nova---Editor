use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{self, RichText};

use super::EditorApp;
use crate::extensions::js_controllers::{
    JsChatStream, JsNotebookControllerInfo, JsTestController, JsTestItem, JsTestResult,
};

struct TestRow {
    item: JsTestItem,
    depth: usize,
    result: Option<JsTestResult>,
}

fn flatten_test_rows(
    parent: &str,
    depth: usize,
    children: &BTreeMap<String, Vec<JsTestItem>>,
    results: &BTreeMap<String, JsTestResult>,
    out: &mut Vec<TestRow>,
    visited: &mut BTreeSet<String>,
) {
    if depth > 64 {
        return;
    }
    let Some(items) = children.get(parent) else {
        return;
    };
    for item in items {
        if !visited.insert(item.item_id.clone()) {
            continue;
        }
        let id = item.item_id.clone();
        out.push(TestRow {
            item: item.clone(),
            depth,
            result: results.get(&id).cloned(),
        });
        flatten_test_rows(&id, depth + 1, children, results, out, visited);
    }
}

fn result_color(palette: &super::Palette, status: &str) -> egui::Color32 {
    match status {
        "passed" | "done" => palette.insert,
        "failed" | "errored" | "error" => palette.error,
        "skipped" | "queued" => palette.muted,
        "running" => palette.accent,
        _ => palette.text,
    }
}

fn resource_color(palette: &super::Palette, decorations: &[String]) -> egui::Color32 {
    for flag in decorations {
        if let Some(id) = flag.strip_prefix("color:") {
            let lower = id.to_ascii_lowercase();
            if lower.contains("error") || lower.contains("deleted") {
                return palette.error;
            }
            if lower.contains("warning") || lower.contains("modified") || lower.contains("conflict") {
                return palette.warning;
            }
            if lower.contains("added") || lower.contains("untracked") {
                return palette.insert;
            }
        }
    }
    palette.text
}

enum ScmAction {
    Input {
        extension_id: String,
        local_id: String,
        value: String,
    },
    Accept {
        extension_id: String,
        local_id: String,
        value: String,
    },
    Command {
        extension_id: String,
        command: String,
    },
}

enum TestAction {
    Refresh {
        extension_id: String,
        controller_id: String,
    },
    Resolve {
        extension_id: String,
        controller_id: String,
        parent_id: Option<String>,
    },
    Run {
        extension_id: String,
        controller_id: String,
        profile_id: String,
        item_id: Option<String>,
    },
}

enum ChatAction {
    Select {
        key: String,
    },
    Send {
        extension_id: String,
        participant_id: String,
        prompt: String,
        history: Vec<serde_json::Value>,
    },
    Cancel {
        extension_id: String,
        request_id: String,
    },
}

enum NotebookAction {
    SelectController {
        notebook_key: String,
        controller_id: String,
    },
    Execute {
        extension_id: String,
        controller_id: String,
        notebook_key: String,
        cell_index: usize,
    },
}

impl EditorApp {
    pub(super) fn show_extension_controllers(&mut self, ctx: &egui::Context) {
        self.show_extension_scm(ctx);
        self.show_extension_tests(ctx);
        self.show_extension_chat(ctx);
        self.show_extension_notebooks(ctx);
        self.show_extension_auth(ctx);
    }

    fn show_extension_scm(&mut self, ctx: &egui::Context) {
        let controls = self.extensions.js_scm_controls();
        let keys: BTreeSet<String> = controls.iter().map(|control| control.key.clone()).collect();
        let has_new = keys
            .iter()
            .any(|key| !self.extensions_bridge.scm_seen.contains(key));
        self.extensions_bridge
            .scm_seen
            .retain(|key| keys.contains(key));
        self.extensions_bridge
            .scm_drafts
            .retain(|key, _| keys.contains(key));
        self.extensions_bridge
            .scm_input_seen
            .retain(|key, _| keys.contains(key));
        if has_new {
            self.extensions_bridge
                .scm_seen
                .extend(keys.iter().cloned());
            if !keys.is_empty() {
                self.extensions_bridge.scm_panel_open = true;
            }
        }
        if controls.is_empty() || !self.extensions_bridge.scm_panel_open {
            return;
        }
        for control in &controls {
            let changed = self
                .extensions_bridge
                .scm_input_seen
                .get(&control.key)
                .is_none_or(|seen| seen != &control.input_value);
            if changed {
                self.extensions_bridge
                    .scm_input_seen
                    .insert(control.key.clone(), control.input_value.clone());
                self.extensions_bridge
                    .scm_drafts
                    .insert(control.key.clone(), control.input_value.clone());
            }
            self.extensions_bridge
                .scm_drafts
                .entry(control.key.clone())
                .or_insert_with(|| control.input_value.clone());
        }
        let palette = self.palette;
        let bridge = &mut self.extensions_bridge;
        let mut visible = true;
        let mut actions: Vec<ScmAction> = Vec::new();
        egui::Window::new("Extension Source Control")
            .id(egui::Id::unique("extension-scm-panel"))
            .open(&mut visible)
            .resizable(true)
            .default_size([620.0, 460.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("extension-scm-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for control in &controls {
                            let title = if control.label.trim().is_empty() {
                                control.id.clone()
                            } else {
                                control.label.clone()
                            };
                            let title = if title.trim().is_empty() {
                                "Source Control".to_owned()
                            } else {
                                title
                            };
                            egui::CollapsingHeader::new(RichText::new(title).strong())
                                .id_salt(("extension-scm-control", &control.key))
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {}",
                                            control.extension_id, control.id
                                        ))
                                        .size(10.0)
                                        .color(palette.muted),
                                    );
                                    if !control.root_uri.trim().is_empty() {
                                        ui.label(
                                            RichText::new(&control.root_uri)
                                                .size(10.0)
                                                .color(palette.muted),
                                        );
                                    }
                                    if !control.status_bar_commands.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            for command in &control.status_bar_commands {
                                                let text = if command.title.trim().is_empty() {
                                                    command.id.as_str()
                                                } else {
                                                    command.title.as_str()
                                                };
                                                let response = ui.small_button(text);
                                                let response = if command.tooltip.trim().is_empty() {
                                                    response
                                                } else {
                                                    response.on_hover_text(&command.tooltip)
                                                };
                                                if response.clicked() {
                                                    actions.push(ScmAction::Command {
                                                        extension_id: control.extension_id.clone(),
                                                        command: command.id.clone(),
                                                    });
                                                }
                                            }
                                        });
                                    }
                                    if control.input_visible {
                                        let draft = bridge
                                            .scm_drafts
                                            .entry(control.key.clone())
                                            .or_default();
                                        ui.horizontal(|ui| {
                                            let width = (ui.available_width() - 92.0).max(96.0);
                                            let edit = ui.add_enabled(
                                                control.input_enabled,
                                                egui::TextEdit::singleline(draft)
                                                    .hint_text(&control.input_placeholder)
                                                    .desired_width(width),
                                            );
                                            if edit.changed() {
                                                actions.push(ScmAction::Input {
                                                    extension_id: control
                                                        .extension_id
                                                        .clone(),
                                                    local_id: control.local_id.clone(),
                                                    value: draft.clone(),
                                                });
                                            }
                                            let enter = edit.lost_focus()
                                                && ui.input(|input| {
                                                    input.key_pressed(egui::Key::Enter)
                                                });
                                            if control.accept_command.is_some() {
                                                let clicked = ui
                                                    .add_enabled(
                                                        control.input_enabled,
                                                        egui::Button::new("Accept"),
                                                    )
                                                    .clicked();
                                                if clicked || enter {
                                                    actions.push(ScmAction::Accept {
                                                        extension_id: control
                                                            .extension_id
                                                            .clone(),
                                                        local_id: control.local_id.clone(),
                                                        value: draft.clone(),
                                                    });
                                                }
                                            }
                                        });
                                    }
                                    for group in &control.groups {
                                        if group.hide_when_empty && group.resources.is_empty() {
                                            continue;
                                        }
                                        let group_label = if group.label.trim().is_empty() {
                                            group.id.clone()
                                        } else {
                                            group.label.clone()
                                        };
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&group_label)
                                                    .strong()
                                                    .size(11.5),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "({})",
                                                    group.resources.len()
                                                ))
                                                .size(10.0)
                                                .color(palette.muted),
                                            );
                                        });
                                        for resource in &group.resources {
                                            let faded = resource
                                                .decorations
                                                .iter()
                                                .any(|flag| flag == "faded");
                                            let strike = resource.decorations.iter().any(|flag| {
                                                flag == "strikethrough"
                                            });
                                            let color = if faded {
                                                palette.muted
                                            } else {
                                                resource_color(&palette, &resource.decorations)
                                            };
                                            let mut text = RichText::new(format!(
                                                "  {}",
                                                resource.label
                                            ))
                                            .size(12.0)
                                            .color(color);
                                            if strike {
                                                text = text.strikethrough();
                                            }
                                            let response = ui
                                                .horizontal(|ui| {
                                                    let response = if resource.command.is_some()
                                                    {
                                                        ui.add(
                                                            egui::Label::new(text)
                                                                .sense(egui::Sense::click()),
                                                        )
                                                    } else {
                                                        ui.label(text)
                                                    };
                                                    if !resource.description.trim().is_empty() {
                                                        ui.label(
                                                            RichText::new(&resource.description)
                                                                .size(10.5)
                                                                .color(palette.muted),
                                                        );
                                                    }
                                                    response
                                                })
                                                .inner;
                                            let response = if resource.tooltip.trim().is_empty() {
                                                response
                                            } else {
                                                response.on_hover_text(&resource.tooltip)
                                            };
                                            if response.clicked()
                                                && let Some(command) = &resource.command
                                            {
                                                actions.push(ScmAction::Command {
                                                    extension_id: control.extension_id.clone(),
                                                    command: command.clone(),
                                                });
                                            }
                                        }
                                    }
                                });
                        }
                    });
            });
        if !visible {
            bridge.scm_panel_open = false;
        }
        for action in actions {
            match action {
                ScmAction::Input {
                    extension_id,
                    local_id,
                    value,
                } => {
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "scm/input",
                            "params": { "id": local_id, "value": value },
                        }),
                    );
                }
                ScmAction::Accept {
                    extension_id,
                    local_id,
                    value,
                } => {
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "scm/acceptInput",
                            "params": { "id": local_id, "value": value },
                        }),
                    );
                }
                ScmAction::Command {
                    extension_id,
                    command,
                } => {
                    self.dispatch_extension_command(&extension_id, &command);
                }
            }
        }
    }

    fn show_extension_tests(&mut self, ctx: &egui::Context) {
        let controllers = self.extensions.js_test_controllers();
        let keys: BTreeSet<String> = controllers
            .iter()
            .map(|controller| controller.key.clone())
            .collect();
        let new_keys: Vec<String> = keys
            .iter()
            .filter(|key| !self.extensions_bridge.tests_seen.contains(*key))
            .cloned()
            .collect();
        self.extensions_bridge
            .tests_seen
            .retain(|key| keys.contains(key));
        if !new_keys.is_empty() {
            self.extensions_bridge
                .tests_seen
                .extend(keys.iter().cloned());
            self.extensions_bridge.tests_panel_open = true;
        }
        if controllers.is_empty() || !self.extensions_bridge.tests_panel_open {
            return;
        }
        struct ControllerView {
            controller: JsTestController,
            rows: Vec<TestRow>,
        }
        let mut views = Vec::new();
        for controller in &controllers {
            let items = self.extensions.js_test_items(&controller.key);
            let mut results = BTreeMap::new();
            for item in &items {
                if let Some(result) = self
                    .extensions
                    .js_test_result(&controller.key, &item.item_id)
                {
                    results.insert(item.item_id.clone(), result);
                }
            }
            let known: BTreeSet<String> =
                items.iter().map(|item| item.item_id.clone()).collect();
            let mut children: BTreeMap<String, Vec<JsTestItem>> = BTreeMap::new();
            for item in &items {
                let parent = item
                    .parent_id
                    .as_ref()
                    .filter(|parent| known.contains(*parent))
                    .cloned()
                    .unwrap_or_default();
                children.entry(parent).or_default().push(item.clone());
            }
            for list in children.values_mut() {
                list.sort_by(|left, right| {
                    left.sort_text
                        .cmp(&right.sort_text)
                        .then_with(|| left.label.cmp(&right.label))
                        .then_with(|| left.item_id.cmp(&right.item_id))
                });
            }
            let mut rows = Vec::new();
            let mut visited = BTreeSet::new();
            flatten_test_rows("", 0, &children, &results, &mut rows, &mut visited);
            views.push(ControllerView {
                controller: controller.clone(),
                rows,
            });
        }
        let palette = self.palette;
        let mut visible = true;
        let mut actions: Vec<TestAction> = Vec::new();
        for key in new_keys {
            if let Some(controller) = controllers.iter().find(|controller| controller.key == key) {
                actions.push(TestAction::Resolve {
                    extension_id: controller.extension_id.clone(),
                    controller_id: controller.local_id.clone(),
                    parent_id: None,
                });
            }
        }
        egui::Window::new("Extension Tests")
            .id(egui::Id::unique("extension-tests-panel"))
            .open(&mut visible)
            .resizable(true)
            .default_size([560.0, 480.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("extension-tests-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for view in &views {
                            let controller = &view.controller;
                            let title = if controller.label.trim().is_empty() {
                                controller.id.clone()
                            } else {
                                controller.label.clone()
                            };
                            let title = if title.trim().is_empty() {
                                "Tests".to_owned()
                            } else {
                                title
                            };
                            egui::CollapsingHeader::new(RichText::new(title).strong())
                                .id_salt(("extension-tests-controller", &controller.key))
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {}",
                                            controller.extension_id, controller.id
                                        ))
                                        .size(10.0)
                                        .color(palette.muted),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.small_button("Refresh").clicked() {
                                            actions.push(TestAction::Refresh {
                                                extension_id: controller.extension_id.clone(),
                                                controller_id: controller.local_id.clone(),
                                            });
                                        }
                                        for profile in &controller.profiles {
                                            let label = if profile.label.trim().is_empty() {
                                                profile.kind.clone()
                                            } else {
                                                profile.label.clone()
                                            };
                                            let label = if label.trim().is_empty() {
                                                "Run".to_owned()
                                            } else {
                                                format!("Run {label}")
                                            };
                                            if ui.small_button(label).clicked() {
                                                actions.push(TestAction::Run {
                                                    extension_id: controller
                                                        .extension_id
                                                        .clone(),
                                                    controller_id: controller
                                                        .local_id
                                                        .clone(),
                                                    profile_id: profile.id.clone(),
                                                    item_id: None,
                                                });
                                            }
                                        }
                                    });
                                    if controller.profiles.is_empty() {
                                        ui.label(
                                            RichText::new("No test run profiles registered")
                                                .size(10.5)
                                                .color(palette.muted),
                                        );
                                    }
                                    let default_profile = controller
                                        .profiles
                                        .iter()
                                        .find(|profile| profile.is_default)
                                        .or_else(|| controller.profiles.first())
                                        .map(|profile| profile.id.clone());
                                    if view.rows.is_empty() {
                                        ui.label(
                                            RichText::new("No tests discovered yet")
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                    }
                                    for row in &view.rows {
                                        let item = &row.item;
                                        ui.horizontal(|ui| {
                                            ui.add_space((row.depth as f32) * 14.0);
                                            let label = if item.label.trim().is_empty() {
                                                item.item_id.as_str()
                                            } else {
                                                item.label.as_str()
                                            };
                                            ui.label(RichText::new(label).size(12.0));
                                            if !item.description.trim().is_empty() {
                                                ui.label(
                                                    RichText::new(&item.description)
                                                        .size(10.5)
                                                        .color(palette.muted),
                                                );
                                            }
                                            if item.busy {
                                                ui.label(
                                                    RichText::new("busy")
                                                        .size(10.0)
                                                        .color(palette.accent),
                                                );
                                            }
                                            if let Some(result) = &row.result
                                                && !result.status.is_empty()
                                            {
                                                ui.label(
                                                    RichText::new(&result.status)
                                                        .size(10.0)
                                                        .color(result_color(
                                                            &palette,
                                                            &result.status,
                                                        )),
                                                );
                                                if let Some(duration) = result.duration_ms {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{duration} ms"
                                                        ))
                                                        .size(10.0)
                                                        .color(palette.muted),
                                                    );
                                                }
                                            }
                                            if item.can_resolve_children
                                                && ui.small_button("Load").clicked()
                                            {
                                                actions.push(TestAction::Resolve {
                                                    extension_id: controller
                                                        .extension_id
                                                        .clone(),
                                                    controller_id: controller
                                                        .local_id
                                                        .clone(),
                                                    parent_id: Some(item.item_id.clone()),
                                                });
                                            }
                                            if let Some(profile_id) = &default_profile
                                                && ui.small_button("Run").clicked()
                                            {
                                                actions.push(TestAction::Run {
                                                    extension_id: controller
                                                        .extension_id
                                                        .clone(),
                                                    controller_id: controller
                                                        .local_id
                                                        .clone(),
                                                    profile_id: profile_id.clone(),
                                                    item_id: Some(item.item_id.clone()),
                                                });
                                            }
                                        });
                                        if let Some(result) = &row.result {
                                            if !result.message.trim().is_empty() {
                                                ui.horizontal(|ui| {
                                                    ui.add_space(
                                                        (row.depth as f32) * 14.0 + 6.0,
                                                    );
                                                    ui.label(
                                                        RichText::new(&result.message)
                                                            .size(10.5)
                                                            .color(result_color(
                                                                &palette,
                                                                &result.status,
                                                            )),
                                                    );
                                                });
                                            }
                                            if !result.output.trim().is_empty() {
                                                ui.horizontal(|ui| {
                                                    ui.add_space(
                                                        (row.depth as f32) * 14.0 + 6.0,
                                                    );
                                                    let text: String = result
                                                        .output
                                                        .chars()
                                                        .take(4096)
                                                        .collect();
                                                    ui.label(
                                                        RichText::new(text)
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(palette.muted),
                                                    );
                                                });
                                            }
                                        }
                                    }
                                });
                        }
                    });
            });
        if !visible {
            self.extensions_bridge.tests_panel_open = false;
        }
        for action in actions {
            match action {
                TestAction::Refresh {
                    extension_id,
                    controller_id,
                } => {
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "tests/refresh",
                            "params": { "controllerId": controller_id },
                        }),
                    );
                }
                TestAction::Resolve {
                    extension_id,
                    controller_id,
                    parent_id,
                } => {
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "tests/resolve",
                            "params": { "controllerId": controller_id, "parentId": parent_id },
                        }),
                    );
                }
                TestAction::Run {
                    extension_id,
                    controller_id,
                    profile_id,
                    item_id,
                } => {
                    self.extensions_bridge.next_test_run =
                        self.extensions_bridge.next_test_run.wrapping_add(1);
                    let run_id = format!(
                        "ui-test-{}",
                        self.extensions_bridge.next_test_run.max(1)
                    );
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "tests/run",
                            "params": {
                                "controllerId": controller_id,
                                "runId": run_id,
                                "profileId": profile_id,
                                "itemId": item_id,
                            },
                        }),
                    );
                }
            }
        }
    }

    fn show_extension_chat(&mut self, ctx: &egui::Context) {
        let participants = self.extensions.js_chat_participants();
        let keys: BTreeSet<String> = participants
            .iter()
            .map(|participant| participant.key.clone())
            .collect();
        let has_new = keys
            .iter()
            .any(|key| !self.extensions_bridge.chat_seen.contains(key));
        self.extensions_bridge
            .chat_seen
            .retain(|key| keys.contains(key));
        if has_new {
            self.extensions_bridge
                .chat_seen
                .extend(keys.iter().cloned());
            if !keys.is_empty() {
                self.extensions_bridge.chat_panel_open = true;
            }
        }
        if participants.is_empty() || !self.extensions_bridge.chat_panel_open {
            return;
        }
        if self
            .extensions_bridge
            .chat_participant
            .as_deref()
            .is_none_or(|selected| !keys.contains(selected))
        {
            let default = participants
                .iter()
                .find(|participant| participant.is_default)
                .or_else(|| participants.first())
                .map(|participant| participant.key.clone());
            self.extensions_bridge.chat_participant = default;
        }
        let streams: Vec<JsChatStream> = self.extensions.js_chat_streams();
        let palette = self.palette;
        let bridge = &mut self.extensions_bridge;
        let mut visible = true;
        let mut actions: Vec<ChatAction> = Vec::new();
        let selected_key = bridge.chat_participant.clone().unwrap_or_default();
        let history: Vec<serde_json::Value> = streams
            .iter()
            .filter(|stream| {
                stream.participant_key == selected_key
                    && stream.status != "running"
                    && stream.status != "cancelled"
            })
            .flat_map(|stream| {
                let mut entries = Vec::new();
                if !stream.prompt.trim().is_empty() {
                    entries.push(serde_json::json!({
                        "role": "user",
                        "content": stream.prompt,
                    }));
                }
                if !stream.response.trim().is_empty() {
                    entries.push(serde_json::json!({
                        "role": "assistant",
                        "content": stream.response,
                    }));
                }
                entries
            })
            .collect();
        egui::Window::new("Extension Chat")
            .id(egui::Id::unique("extension-chat-panel"))
            .open(&mut visible)
            .resizable(true)
            .default_size([620.0, 520.0])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for participant in &participants {
                        let name = if !participant.full_name.trim().is_empty() {
                            participant.full_name.as_str()
                        } else if !participant.name.trim().is_empty() {
                            participant.name.as_str()
                        } else {
                            participant.id.as_str()
                        };
                        let response = ui
                            .selectable_label(
                                bridge.chat_participant.as_deref() == Some(participant.key.as_str()),
                                name,
                            )
                            .on_hover_text(format!(
                                "{} · {}",
                                participant.extension_id, participant.description
                            ));
                        if response.clicked() {
                            actions.push(ChatAction::Select {
                                key: participant.key.clone(),
                            });
                        }
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("extension-chat-scroll")
                    .stick_to_bottom(true)
                    .max_height(340.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut any = false;
                        for stream in &streams {
                            if stream.participant_key != selected_key {
                                continue;
                            }
                            any = true;
                            egui::Frame::new()
                                .fill(palette.surface)
                                .stroke(egui::Stroke::new(1.0, palette.border))
                                .corner_radius(egui::CornerRadius::same(4))
                                .inner_margin(6.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(if stream
                                                .participant_name
                                                .trim()
                                                .is_empty()
                                            {
                                                stream.extension_id.as_str()
                                            } else {
                                                stream.participant_name.as_str()
                                            })
                                            .strong()
                                            .size(11.5),
                                        );
                                        ui.label(
                                            RichText::new(&stream.status)
                                                .size(10.0)
                                                .color(match stream.status.as_str() {
                                                    "done" => palette.insert,
                                                    "error" => palette.error,
                                                    "cancelled" => palette.muted,
                                                    _ => palette.accent,
                                                }),
                                        );
                                        if stream.status == "running"
                                            && ui.small_button("Cancel").clicked()
                                        {
                                            actions.push(ChatAction::Cancel {
                                                extension_id: stream.extension_id.clone(),
                                                request_id: stream.request_id.clone(),
                                            });
                                        }
                                    });
                                    if !stream.prompt.trim().is_empty() {
                                        ui.label(
                                            RichText::new(format!("You: {}", stream.prompt))
                                                .size(12.0),
                                        );
                                    }
                                    if !stream.response.trim().is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&stream.response)
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(palette.text),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    if let Some(error) = &stream.error {
                                        ui.label(
                                            RichText::new(error)
                                                .size(11.0)
                                                .color(palette.error),
                                        );
                                    }
                                });
                        }
                        if !any {
                            ui.label(
                                RichText::new("No messages yet. Send a prompt below.")
                                    .size(11.0)
                                    .color(palette.muted),
                            );
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 78.0).max(96.0);
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut bridge.chat_prompt)
                            .hint_text("Send a chat request...")
                            .desired_width(width),
                    );
                    let enter = edit.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    let clicked = ui.button("Send").clicked();
                    if clicked || enter {
                        let prompt = bridge.chat_prompt.trim().to_string();
                        if !prompt.is_empty() {
                            let selected = bridge.chat_participant.clone();
                            if let Some(participant) = selected.and_then(|key| {
                                participants.iter().find(|participant| participant.key == key)
                            }) {
                                bridge.chat_prompt.clear();
                                actions.push(ChatAction::Send {
                                    extension_id: participant.extension_id.clone(),
                                    participant_id: participant.local_id.clone(),
                                    prompt,
                                    history: history.clone(),
                                });
                            }
                        }
                    }
                });
            });
        if !visible {
            bridge.chat_panel_open = false;
        }
        for action in actions {
            match action {
                ChatAction::Select { key } => {
                    self.extensions_bridge.chat_participant = Some(key);
                }
                ChatAction::Send {
                    extension_id,
                    participant_id,
                    prompt,
                    history,
                } => {
                    self.extensions_bridge.next_chat_request =
                        self.extensions_bridge.next_chat_request.wrapping_add(1);
                    let request_id = format!(
                        "chat-ui-{}",
                        self.extensions_bridge.next_chat_request.max(1)
                    );
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "chat/request",
                            "params": {
                                "requestId": request_id,
                                "participantId": participant_id,
                                "prompt": prompt,
                                "history": history,
                            },
                        }),
                    );
                }
                ChatAction::Cancel {
                    extension_id,
                    request_id,
                } => {
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "chat/cancel",
                            "params": { "requestId": request_id },
                        }),
                    );
                }
            }
        }
    }

    fn show_extension_notebooks(&mut self, ctx: &egui::Context) {
        let notebooks = self.extensions.js_notebooks();
        let controllers = self.extensions.js_notebook_controllers();
        let keys: BTreeSet<String> = notebooks
            .iter()
            .map(|notebook| notebook.key.clone())
            .collect();
        let has_new = keys
            .iter()
            .any(|key| !self.extensions_bridge.notebooks_seen.contains(key));
        self.extensions_bridge
            .notebooks_seen
            .retain(|key| keys.contains(key));
        self.extensions_bridge
            .notebook_controllers
            .retain(|key, _| keys.contains(key));
        if has_new {
            self.extensions_bridge
                .notebooks_seen
                .extend(keys.iter().cloned());
            if !keys.is_empty() {
                self.extensions_bridge.notebooks_panel_open = true;
            }
        }
        if notebooks.is_empty() || !self.extensions_bridge.notebooks_panel_open {
            return;
        }
        let controller_locals: BTreeSet<String> = controllers
            .iter()
            .map(|controller| controller.local_id.clone())
            .collect();
        for notebook in &notebooks {
            let matching: Vec<&JsNotebookControllerInfo> = controllers
                .iter()
                .filter(|controller| {
                    controller
                        .notebook_type
                        .eq_ignore_ascii_case(&notebook.view_type)
                })
                .collect();
            let selected = self
                .extensions_bridge
                .notebook_controllers
                .get(&notebook.key)
                .cloned()
                .unwrap_or_default();
            if selected.is_empty()
                || !controller_locals.contains(&selected)
                || !matching
                    .iter()
                    .any(|controller| controller.local_id == selected)
            {
                let next = matching
                    .first()
                    .map(|controller| controller.local_id.clone())
                    .unwrap_or_default();
                self.extensions_bridge
                    .notebook_controllers
                    .insert(notebook.key.clone(), next);
            }
        }
        let palette = self.palette;
        let mut visible = true;
        let mut actions: Vec<NotebookAction> = Vec::new();
        let selected_map = self.extensions_bridge.notebook_controllers.clone();
        egui::Window::new("Extension Notebooks")
            .id(egui::Id::unique("extension-notebooks-panel"))
            .open(&mut visible)
            .resizable(true)
            .default_size([700.0, 560.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("extension-notebooks-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for notebook in &notebooks {
                            let title = if notebook.title.trim().is_empty() {
                                notebook.view_type.clone()
                            } else if notebook.dirty {
                                format!("{} • (modified)", notebook.title)
                            } else {
                                notebook.title.clone()
                            };
                            let title = if title.trim().is_empty() {
                                "Notebook".to_owned()
                            } else {
                                title
                            };
                            let matching: Vec<&JsNotebookControllerInfo> = controllers
                                .iter()
                                .filter(|controller| {
                                    controller
                                        .notebook_type
                                        .eq_ignore_ascii_case(&notebook.view_type)
                                })
                                .collect();
                            let selected = selected_map
                                .get(&notebook.key)
                                .cloned()
                                .unwrap_or_default();
                            let selected_controller = matching
                                .iter()
                                .find(|controller| controller.local_id == selected)
                                .copied();
                            egui::CollapsingHeader::new(RichText::new(title).strong())
                                .id_salt(("extension-notebook", &notebook.key))
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {} · {}",
                                            notebook.extension_id,
                                            notebook.view_type,
                                            notebook.uri
                                        ))
                                        .size(10.0)
                                        .color(palette.muted),
                                    );
                                    if !matching.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new("Controller:")
                                                    .size(10.5)
                                                    .color(palette.muted),
                                            );
                                            for controller in &matching {
                                                let label = if controller.label.trim().is_empty() {
                                                    controller.id.as_str()
                                                } else {
                                                    controller.label.as_str()
                                                };
                                                if ui
                                                    .selectable_label(
                                                        selected == controller.local_id,
                                                        label,
                                                    )
                                                    .clicked()
                                                {
                                                    actions.push(
                                                        NotebookAction::SelectController {
                                                            notebook_key: notebook.key.clone(),
                                                            controller_id: controller
                                                                .local_id
                                                                .clone(),
                                                        },
                                                    );
                                                }
                                            }
                                        });
                                    } else {
                                        ui.label(
                                            RichText::new(
                                                "No notebook controller is registered for this notebook type.",
                                            )
                                            .size(10.5)
                                            .color(palette.muted),
                                        );
                                    }
                                    for cell in &notebook.cells {
                                        let kind_label = if cell.kind == 1 {
                                            "Markup"
                                        } else {
                                            "Code"
                                        };
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Cell {} · {} · {}",
                                                    if cell.index == 0 {
                                                        1
                                                    } else {
                                                        cell.index + 1
                                                    },
                                                    kind_label,
                                                    if cell.language_id.trim().is_empty() {
                                                        "plaintext"
                                                    } else {
                                                        cell.language_id.as_str()
                                                    }
                                                ))
                                                .strong()
                                                .size(11.0),
                                            );
                                            if cell.running {
                                                ui.label(
                                                    RichText::new("Running...")
                                                        .size(10.5)
                                                        .color(palette.accent),
                                                );
                                            }
                                            if cell.kind == 2
                                                && let Some(controller) = selected_controller
                                                && ui.small_button("Run").clicked()
                                            {
                                                actions.push(NotebookAction::Execute {
                                                    extension_id: controller
                                                        .extension_id
                                                        .clone(),
                                                    controller_id: controller.local_id.clone(),
                                                    notebook_key: notebook.key.clone(),
                                                    cell_index: cell.index,
                                                });
                                            }
                                        });
                                        if cell.value.trim().is_empty() {
                                            ui.label(
                                                RichText::new("(empty cell)")
                                                    .size(10.5)
                                                    .color(palette.muted),
                                            );
                                        } else {
                                            egui::Frame::new()
                                                .fill(palette.surface)
                                                .stroke(egui::Stroke::new(
                                                    1.0,
                                                    palette.border,
                                                ))
                                                .corner_radius(egui::CornerRadius::same(4))
                                                .inner_margin(6.0)
                                                .show(ui, |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&cell.value)
                                                                .monospace()
                                                                .size(11.5)
                                                                .color(palette.text),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                        }
                                        for output in &cell.outputs {
                                            let text: String =
                                                output.chars().take(8192).collect();
                                            egui::Frame::new()
                                                .fill(palette.panel)
                                                .stroke(egui::Stroke::new(
                                                    1.0,
                                                    palette.border,
                                                ))
                                                .corner_radius(egui::CornerRadius::same(4))
                                                .inner_margin(6.0)
                                                .show(ui, |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(text)
                                                                .monospace()
                                                                .size(11.0)
                                                                .color(palette.text),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                        }
                                    }
                                });
                        }
                    });
            });
        if !visible {
            self.extensions_bridge.notebooks_panel_open = false;
        }
        for action in actions {
            match action {
                NotebookAction::SelectController {
                    notebook_key,
                    controller_id,
                } => {
                    self.extensions_bridge
                        .notebook_controllers
                        .insert(notebook_key, controller_id);
                }
                NotebookAction::Execute {
                    extension_id,
                    controller_id,
                    notebook_key,
                    cell_index,
                } => {
                    self.extensions.send_js_notification(
                        &extension_id,
                        &serde_json::json!({
                            "method": "notebooks/executeCell",
                            "params": {
                                "key": notebook_key,
                                "cellIndex": cell_index,
                                "controllerId": controller_id,
                            },
                        }),
                    );
                }
            }
        }
    }

    fn show_extension_auth(&mut self, ctx: &egui::Context) {
        let providers = self.extensions.js_auth_providers();
        let keys: BTreeSet<String> = providers
            .iter()
            .map(|provider| provider.key.clone())
            .collect();
        let has_new = keys
            .iter()
            .any(|key| !self.extensions_bridge.auth_seen.contains(key));
        self.extensions_bridge
            .auth_seen
            .retain(|key| keys.contains(key));
        if has_new {
            self.extensions_bridge
                .auth_seen
                .extend(keys.iter().cloned());
            if !keys.is_empty() {
                self.extensions_bridge.auth_panel_open = true;
            }
        }
        if providers.is_empty() || !self.extensions_bridge.auth_panel_open {
            return;
        }
        let palette = self.palette;
        let mut visible = true;
        let mut requests: Vec<(String, String)> = Vec::new();
        egui::Window::new("Extension Accounts")
            .id(egui::Id::unique("extension-auth-panel"))
            .open(&mut visible)
            .resizable(true)
            .default_size([460.0, 260.0])
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Authentication providers are hosted by their extensions. Sign-in prompts are handled by the extension host.",
                    )
                    .size(10.5)
                    .color(palette.muted),
                );
                ui.separator();
                for provider in &providers {
                    ui.horizontal(|ui| {
                        let label = if provider.label.trim().is_empty() {
                            provider.id.as_str()
                        } else {
                            provider.label.as_str()
                        };
                        ui.label(RichText::new(label).strong().size(12.0));
                        ui.label(
                            RichText::new(format!(
                                "{} · {}",
                                provider.extension_id, provider.id
                            ))
                            .size(10.0)
                            .color(palette.muted),
                        );
                        if ui.small_button("Request Session").clicked() {
                            requests.push((
                                provider.extension_id.clone(),
                                provider.local_id.clone(),
                            ));
                        }
                    });
                }
            });
        if !visible {
            self.extensions_bridge.auth_panel_open = false;
        }
        for (extension_id, provider_id) in requests {
            self.extensions.send_js_notification(
                &extension_id,
                &serde_json::json!({
                    "method": "auth/requestSession",
                    "params": { "providerId": provider_id, "scopes": [] },
                }),
            );
        }
    }
}
