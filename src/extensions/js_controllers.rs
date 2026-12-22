use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Value, json};

use super::js_bridge::launch_configuration_to_js_value;
use super::ExtensionManager;
use crate::debug::LaunchConfiguration;

const MAX_JS_SCM_CONTROLS: usize = 32;
const MAX_JS_SCM_GROUPS: usize = 128;
const MAX_JS_SCM_RESOURCES: usize = 4000;
const MAX_JS_TEST_CONTROLLERS: usize = 32;
const MAX_JS_TEST_ITEMS: usize = 8000;
const MAX_JS_TEST_PROFILES: usize = 16;
const MAX_JS_AUTH_PROVIDERS: usize = 32;
const MAX_JS_CHAT_PARTICIPANTS: usize = 32;
const MAX_JS_CHAT_REQUESTS: usize = 64;
const MAX_JS_NOTEBOOK_SERIALIZERS: usize = 32;
const MAX_JS_NOTEBOOK_CONTROLLERS: usize = 32;
const MAX_JS_NOTEBOOKS: usize = 64;
const MAX_JS_NOTEBOOK_CELLS: usize = 2048;
const MAX_JS_CUSTOM_EDITORS: usize = 64;
const MAX_JS_WEBVIEW_SERIALIZERS: usize = 64;
const MAX_JS_DEBUG_FACTORIES: usize = 64;

fn clean(value: Option<&Value>, limit: usize) -> String {
    let raw = value
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if raw.chars().count() > limit {
        raw.chars().take(limit).collect()
    } else {
        raw
    }
}

fn clean_text(value: Option<&Value>, limit: usize) -> String {
    let raw = value
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if raw.chars().count() > limit {
        raw.chars().take(limit).collect()
    } else {
        raw
    }
}

fn truncate_text(text: &str, limit: usize) -> String {
    if text.chars().count() > limit {
        text.chars().take(limit).collect()
    } else {
        text.to_string()
    }
}

fn command_from_value(value: Option<&Value>) -> Option<String> {
    let command = match value? {
        Value::String(text) => text.trim().to_string(),
        Value::Object(map) => {
            let id = map
                .get("command")
                .and_then(Value::as_str)
                .or_else(|| map.get("id").and_then(Value::as_str))
                .unwrap_or("")
                .trim()
                .to_string();
            id
        }
        _ => String::new(),
    };
    if command.is_empty() {
        None
    } else if command.chars().count() > 256 {
        Some(command.chars().take(256).collect())
    } else {
        Some(command)
    }
}

#[derive(Clone, Debug)]
pub struct JsScmCommand {
    pub id: String,
    pub title: String,
    pub command: Option<String>,
    pub tooltip: String,
}

#[derive(Clone, Debug)]
pub struct JsScmResource {
    pub handle: String,
    pub label: String,
    pub description: String,
    pub tooltip: String,
    pub command: Option<String>,
    pub decorations: Vec<String>,
    pub context_value: String,
}

#[derive(Clone, Debug)]
pub struct JsScmGroup {
    pub key: String,
    pub id: String,
    pub label: String,
    pub hide_when_empty: bool,
    pub resources: Vec<JsScmResource>,
}

#[derive(Clone, Debug)]
pub struct JsSourceControl {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub id: String,
    pub label: String,
    pub root_uri: String,
    pub context_value: String,
    pub input_value: String,
    pub input_placeholder: String,
    pub input_visible: bool,
    pub input_enabled: bool,
    pub accept_command: Option<String>,
    pub quick_diff: bool,
    pub status_bar_commands: Vec<JsScmCommand>,
    pub groups: Vec<JsScmGroup>,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct JsTestProfile {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct JsTestController {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub id: String,
    pub label: String,
    pub profiles: Vec<JsTestProfile>,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct JsTestItem {
    pub key: String,
    pub controller_key: String,
    pub extension_id: String,
    pub controller_id: String,
    pub item_id: String,
    pub parent_id: Option<String>,
    pub label: String,
    pub description: String,
    pub sort_text: String,
    pub can_resolve_children: bool,
    pub busy: bool,
    pub uri: String,
    pub range: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct JsTestResult {
    pub status: String,
    pub message: String,
    pub duration_ms: Option<u64>,
    pub output: String,
}

#[derive(Clone, Debug)]
pub struct JsAuthProvider {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub id: String,
    pub label: String,
    pub supports_multiple_accounts: bool,
}

#[derive(Clone, Debug)]
pub struct JsChatParticipant {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub id: String,
    pub name: String,
    pub full_name: String,
    pub description: String,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct JsChatStream {
    pub request_id: String,
    pub extension_id: String,
    pub participant_key: String,
    pub participant_name: String,
    pub prompt: String,
    pub response: String,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct JsNotebookSerializerInfo {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub view_type: String,
    pub filename_patterns: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct JsNotebookControllerInfo {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub id: String,
    pub notebook_type: String,
    pub label: String,
    pub description: String,
    pub detail: String,
    pub supported_languages: Vec<String>,
    pub supports_execution_order: bool,
}

#[derive(Clone, Debug)]
pub struct JsNotebookCell {
    pub index: usize,
    pub kind: u8,
    pub language_id: String,
    pub value: String,
    pub outputs: Vec<String>,
    pub running: bool,
}

#[derive(Clone, Debug)]
pub struct JsNotebookDocument {
    pub key: String,
    pub extension_id: String,
    pub uri: String,
    pub view_type: String,
    pub title: String,
    pub cells: Vec<JsNotebookCell>,
    pub dirty: bool,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct JsCustomEditorProvider {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub view_type: String,
    pub supports_multiple_editors_per_document: bool,
    pub supports_undo_redo: bool,
}

#[derive(Clone, Debug)]
pub struct JsWebviewSerializer {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub view_type: String,
}

#[derive(Clone, Debug)]
pub struct JsDebugAdapterFactory {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub debug_type: String,
}

#[derive(Clone, Debug)]
pub struct JsDebugTrackerFactory {
    pub key: String,
    pub extension_id: String,
    pub local_id: String,
    pub debug_type: String,
}

#[derive(Default)]
pub struct JsControllersState {
    pub scm_controls: BTreeMap<String, JsSourceControl>,
    pub test_controllers: BTreeMap<String, JsTestController>,
    pub test_items: BTreeMap<String, JsTestItem>,
    pub test_results: BTreeMap<String, JsTestResult>,
    pub test_runs: BTreeMap<String, String>,
    pub auth_providers: BTreeMap<String, JsAuthProvider>,
    pub chat_participants: BTreeMap<String, JsChatParticipant>,
    pub chat_streams: BTreeMap<String, JsChatStream>,
    pub chat_order: Vec<String>,
    pub notebook_serializers: BTreeMap<String, JsNotebookSerializerInfo>,
    pub notebook_controllers: BTreeMap<String, JsNotebookControllerInfo>,
    pub notebooks: BTreeMap<String, JsNotebookDocument>,
    pub custom_editors: BTreeMap<String, JsCustomEditorProvider>,
    pub webview_serializers: BTreeMap<String, JsWebviewSerializer>,
    pub webview_restores_sent: BTreeSet<String>,
    pub debug_adapter_factories: BTreeMap<String, JsDebugAdapterFactory>,
    pub debug_tracker_factories: BTreeMap<String, JsDebugTrackerFactory>,
    pub debug_inline_replies: Vec<(u64, Result<Value, String>)>,
}

impl JsControllersState {
    pub fn cleanup(&mut self, extension_id: &str) {
        self.scm_controls
            .retain(|_, control| control.extension_id != extension_id);
        let controller_keys: BTreeSet<String> = self
            .test_controllers
            .iter()
            .filter(|(_, controller)| controller.extension_id == extension_id)
            .map(|(key, _)| key.clone())
            .collect();
        self.test_controllers
            .retain(|_, controller| controller.extension_id != extension_id);
        self.test_items
            .retain(|_, item| item.extension_id != extension_id && !controller_keys.contains(&item.controller_key));
        self.test_results
            .retain(|key, _| !controller_keys.iter().any(|controller| key.starts_with(&format!("{controller}::"))));
        self.test_runs
            .retain(|_, owner| owner != extension_id);
        self.auth_providers
            .retain(|_, provider| provider.extension_id != extension_id);
        self.chat_participants
            .retain(|_, participant| participant.extension_id != extension_id);
        let streams: Vec<String> = self
            .chat_streams
            .iter()
            .filter(|(_, stream)| stream.extension_id == extension_id)
            .map(|(key, _)| key.clone())
            .collect();
        for key in streams {
            self.chat_streams.remove(&key);
        }
        self.chat_order
            .retain(|key| self.chat_streams.contains_key(key));
        self.notebook_serializers
            .retain(|_, serializer| serializer.extension_id != extension_id);
        self.notebook_controllers
            .retain(|_, controller| controller.extension_id != extension_id);
        self.notebooks
            .retain(|_, notebook| notebook.extension_id != extension_id);
        self.custom_editors
            .retain(|_, editor| editor.extension_id != extension_id);
        self.webview_serializers
            .retain(|_, serializer| serializer.extension_id != extension_id);
        self.webview_restores_sent
            .retain(|key| !key.starts_with(&format!("{extension_id}::")));
        self.debug_adapter_factories
            .retain(|_, factory| factory.extension_id != extension_id);
        self.debug_tracker_factories
            .retain(|_, factory| factory.extension_id != extension_id);
    }
}

impl ExtensionManager {
    pub(crate) fn js_scm_controls(&self) -> Vec<JsSourceControl> {
        self.js_bridge.controllers.scm_controls.values().cloned().collect()
    }

    pub(crate) fn js_test_controllers(&self) -> Vec<JsTestController> {
        self.js_bridge
            .controllers
            .test_controllers
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn js_test_items(&self, controller_key: &str) -> Vec<JsTestItem> {
        let mut items: Vec<JsTestItem> = self
            .js_bridge
            .controllers
            .test_items
            .values()
            .filter(|item| item.controller_key == controller_key)
            .cloned()
            .collect();
        items.sort_by(|left, right| {
            left.parent_id
                .cmp(&right.parent_id)
                .then_with(|| left.sort_text.cmp(&right.sort_text))
                .then_with(|| left.label.cmp(&right.label))
        });
        items
    }

    pub(crate) fn js_test_result(&self, controller_key: &str, item_id: &str) -> Option<JsTestResult> {
        self.js_bridge
            .controllers
            .test_results
            .get(&format!("{controller_key}::{item_id}"))
            .cloned()
    }

    pub(crate) fn js_auth_providers(&self) -> Vec<JsAuthProvider> {
        self.js_bridge
            .controllers
            .auth_providers
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn js_chat_participants(&self) -> Vec<JsChatParticipant> {
        self.js_bridge
            .controllers
            .chat_participants
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn js_chat_streams(&self) -> Vec<JsChatStream> {
        self.js_bridge
            .controllers
            .chat_order
            .iter()
            .filter_map(|key| self.js_bridge.controllers.chat_streams.get(key).cloned())
            .collect()
    }

    pub(crate) fn js_notebook_serializers(&self) -> Vec<JsNotebookSerializerInfo> {
        self.js_bridge
            .controllers
            .notebook_serializers
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn js_notebook_controllers(&self) -> Vec<JsNotebookControllerInfo> {
        self.js_bridge
            .controllers
            .notebook_controllers
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn js_notebooks(&self) -> Vec<JsNotebookDocument> {
        self.js_bridge.controllers.notebooks.values().cloned().collect()
    }

    pub(crate) fn js_custom_editors(&self) -> Vec<JsCustomEditorProvider> {
        self.js_bridge.controllers.custom_editors.values().cloned().collect()
    }

    pub(crate) fn js_webview_serializers(&self) -> Vec<JsWebviewSerializer> {
        self.js_bridge
            .controllers
            .webview_serializers
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn take_js_debug_adapter_replies(&mut self) -> Vec<(u64, Result<Value, String>)> {
        std::mem::take(&mut self.js_bridge.controllers.debug_inline_replies)
    }

    pub(crate) fn js_debug_adapter_factories(&self) -> Vec<JsDebugAdapterFactory> {
        self.js_bridge
            .controllers
            .debug_adapter_factories
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn js_debug_tracker_factories(&self) -> Vec<JsDebugTrackerFactory> {
        self.js_bridge
            .controllers
            .debug_tracker_factories
            .values()
            .cloned()
            .collect()
    }

    pub(crate) fn save_js_webview_state(
        &mut self,
        extension_id: &str,
        view_type: &str,
        state: &Value,
    ) {
        let workspace_root = self.js_bridge.roots.first().map(|root| root.as_path());
        let scope = if workspace_root.is_some() { "workspace" } else { "global" };
        let mut all = super::js_support::memento_get(
            self.registry.root(),
            extension_id,
            scope,
            workspace_root,
        )
        .get("__novaWebviewPanels")
        .cloned()
        .unwrap_or_else(|| json!({}));
        if let Some(map) = all.as_object_mut() {
            map.insert(view_type.to_string(), state.clone());
            if map.len() > 64 {
                let excess: Vec<String> = map.keys().skip(64).cloned().collect();
                for key in excess {
                    map.remove(&key);
                }
            }
        }
        let _ = super::js_support::memento_update(
            self.registry.root(),
            extension_id,
            scope,
            workspace_root,
            "__novaWebviewPanels",
            Some(all),
        );
    }

    fn saved_js_webview_state(&self, extension_id: &str, view_type: &str) -> Option<Value> {
        let workspace_root = self.js_bridge.roots.first().map(|root| root.as_path());
        let scope = if workspace_root.is_some() { "workspace" } else { "global" };
        let stored = super::js_support::memento_get(
            self.registry.root(),
            extension_id,
            scope,
            workspace_root,
        );
        stored
            .get("__novaWebviewPanels")
            .and_then(|panels| panels.get(view_type))
            .cloned()
    }

    pub(crate) fn take_js_webview_restore_notifications(&mut self) -> Vec<(String, Value)> {
        let pending: Vec<(String, String, String)> = self
            .js_bridge
            .controllers
            .webview_serializers
            .iter()
            .filter_map(|(key, serializer)| {
                if self
                    .js_bridge
                    .controllers
                    .webview_restores_sent
                    .contains(key)
                {
                    return None;
                }
                self.saved_js_webview_state(&serializer.extension_id, &serializer.view_type)?;
                Some((
                    key.clone(),
                    serializer.extension_id.clone(),
                    serializer.view_type.clone(),
                ))
            })
            .collect();
        let mut notifications = Vec::new();
        for (key, extension_id, view_type) in pending {
            let Some(state) = self.saved_js_webview_state(&extension_id, &view_type) else {
                continue;
            };
            self.js_bridge
                .controllers
                .webview_restores_sent
                .insert(key);
            notifications.push((
                extension_id,
                json!({
                    "method": "webview/deserialize",
                    "params": {
                        "viewType": view_type,
                        "state": state,
                    },
                }),
            ));
        }
        notifications
    }

    pub(crate) fn resolve_js_debug_adapter(
        &mut self,
        config: &LaunchConfiguration,
        workspace_trusted: bool,
    ) -> Option<Result<crate::debug::AdapterDiscovery, String>> {
        let debug_type = config
            .extra
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| {
                config
                    .adapter
                    .trim()
                    .strip_prefix("ext:")
                    .and_then(|rest| rest.split_once(':'))
                    .map(|(_, id)| id.to_string())
            })?;
        let factories: Vec<JsDebugAdapterFactory> = self
            .js_bridge
            .controllers
            .debug_adapter_factories
            .values()
            .filter(|factory| {
                factory.debug_type.eq_ignore_ascii_case(&debug_type)
                    && (config.adapter.trim().is_empty()
                        || config.adapter.starts_with("ext:")
                        || config.adapter.eq_ignore_ascii_case(&debug_type))
            })
            .cloned()
            .collect();
        if factories.is_empty() {
            return None;
        }
        if let Err(error) =
            self.require_extension_capability(&factories[0].extension_id, super::manifest::Capability::Process, workspace_trusted)
        {
            return Some(Err(error));
        }
        let mut payload = launch_configuration_to_js_value(config);
        if let Some(object) = payload.as_object_mut() {
            object.insert("type".to_string(), json!(debug_type));
        }
        let mut last_error = None;
        for factory in factories {
            match self.request_js_host(
                &factory.extension_id,
                "debug/resolveAdapter",
                json!({
                    "factoryId": factory.local_id,
                    "debugType": debug_type,
                    "config": payload,
                }),
                Duration::from_secs(5),
            ) {
                Ok(value) => {
                    if let Some(result) = adapter_discovery_from_js(
                        &factory.extension_id,
                        &debug_type,
                        config,
                        &value,
                    ) {
                        return Some(result);
                    }
                }
                Err(error) => last_error = Some(error),
            }
        }
        last_error.map(Err)
    }

    pub(super) fn handle_controllers_notification(
        &mut self,
        extension_id: &str,
        workspace_trusted: bool,
        method: &str,
        params: &Value,
    ) -> bool {
        match method {
            "scm/create" | "scm/update" => {
                self.handle_scm_update(extension_id, params);
                true
            }
            "scm/dispose" => {
                let local = clean(params.get("id"), 128);
                if !local.is_empty() {
                    self.js_bridge
                        .controllers
                        .scm_controls
                        .remove(&format!("{extension_id}::{local}"));
                }
                true
            }
            "tests/registerController" | "tests/updateController" => {
                self.handle_test_controller_update(extension_id, params);
                true
            }
            "tests/unregisterController" => {
                let local = clean(params.get("controllerId"), 128);
                if !local.is_empty() {
                    let key = format!("{extension_id}::{local}");
                    self.js_bridge.controllers.test_controllers.remove(&key);
                    self.js_bridge
                        .controllers
                        .test_items
                        .retain(|_, item| item.controller_key != key);
                    self.js_bridge
                        .controllers
                        .test_results
                        .retain(|result_key, _| !result_key.starts_with(&format!("{key}::")));
                }
                true
            }
            "tests/items" => {
                self.handle_test_items(extension_id, params);
                true
            }
            "tests/runEvent" => {
                self.handle_test_run_event(extension_id, params);
                true
            }
            "auth/registerProvider" | "auth/updateProvider" => {
                self.handle_auth_provider(extension_id, params);
                true
            }
            "auth/unregisterProvider" => {
                let local = clean(params.get("providerId"), 128);
                if !local.is_empty() {
                    self.js_bridge
                        .controllers
                        .auth_providers
                        .remove(&format!("{extension_id}::{local}"));
                }
                true
            }
            "chat/registerParticipant" | "chat/updateParticipant" => {
                self.handle_chat_participant(extension_id, params);
                true
            }
            "chat/unregisterParticipant" => {
                let local = clean(params.get("participantId"), 128);
                if !local.is_empty() {
                    self.js_bridge
                        .controllers
                        .chat_participants
                        .remove(&format!("{extension_id}::{local}"));
                }
                true
            }
            "chat/stream" => {
                self.handle_chat_stream(extension_id, params);
                true
            }
            "notebooks/registerSerializer" | "notebooks/updateSerializer" => {
                self.handle_notebook_serializer(extension_id, params);
                true
            }
            "notebooks/unregisterSerializer" => {
                let local = clean(params.get("serializerId"), 128);
                if !local.is_empty() {
                    self.js_bridge
                        .controllers
                        .notebook_serializers
                        .remove(&format!("{extension_id}::{local}"));
                }
                true
            }
            "notebooks/registerController" | "notebooks/updateController" => {
                self.handle_notebook_controller(extension_id, params);
                true
            }
            "notebooks/unregisterController" => {
                let local = clean(params.get("controllerId"), 128);
                if !local.is_empty() {
                    self.js_bridge
                        .controllers
                        .notebook_controllers
                        .remove(&format!("{extension_id}::{local}"));
                }
                true
            }
            "notebooks/updateDoc" => {
                self.handle_notebook_doc(extension_id, params);
                true
            }
            "notebooks/closeDoc" => {
                let key = clean(params.get("key"), 256);
                if !key.is_empty() {
                    self.js_bridge
                        .controllers
                        .notebooks
                        .remove(&format!("{extension_id}::{key}"));
                }
                true
            }
            "customEditor/registerProvider" | "customEditor/updateProvider" => {
                self.handle_custom_editor_provider(extension_id, params);
                true
            }
            "customEditor/unregisterProvider" => {
                let local = clean(params.get("id"), 128);
                if !local.is_empty() {
                    self.js_bridge
                        .controllers
                        .custom_editors
                        .remove(&format!("{extension_id}::{local}"));
                }
                true
            }
            "webview/registerSerializer" | "webview/updateSerializer" => {
                self.handle_webview_serializer(extension_id, params);
                true
            }
            "webview/unregisterSerializer" => {
                let local = clean(params.get("id"), 128);
                if !local.is_empty() {
                    let key = format!("{extension_id}::{local}");
                    self.js_bridge
                        .controllers
                        .webview_serializers
                        .remove(&key);
                    self.js_bridge
                        .controllers
                        .webview_restores_sent
                        .remove(&key);
                }
                true
            }
            "debug/registerDescriptorFactory" | "debug/unregisterDescriptorFactory" => {
                let local = clean(params.get("id"), 128);
                if !local.is_empty() {
                    let key = format!("{extension_id}::{local}");
                    if method == "debug/registerDescriptorFactory" {
                        let debug_type = clean(params.get("debugType"), 128);
                        if !debug_type.is_empty()
                            && (self
                                .js_bridge
                                .controllers
                                .debug_adapter_factories
                                .contains_key(&key)
                                || self
                                    .js_bridge
                                    .controllers
                                    .debug_adapter_factories
                                    .len()
                                    < MAX_JS_DEBUG_FACTORIES)
                        {
                            self.js_bridge
                                .controllers
                                .debug_adapter_factories
                                .insert(
                                    key.clone(),
                                    JsDebugAdapterFactory {
                                        key,
                                        extension_id: extension_id.to_string(),
                                        local_id: local,
                                        debug_type,
                                    },
                                );
                        }
                    } else {
                        self.js_bridge
                            .controllers
                            .debug_adapter_factories
                            .remove(&key);
                    }
                }
                true
            }
            "debug/registerTrackerFactory" | "debug/unregisterTrackerFactory" => {
                let local = clean(params.get("id"), 128);
                if !local.is_empty() {
                    let key = format!("{extension_id}::{local}");
                    if method == "debug/registerTrackerFactory" {
                        let debug_type = clean(params.get("debugType"), 128);
                        if !debug_type.is_empty()
                            && (self
                                .js_bridge
                                .controllers
                                .debug_tracker_factories
                                .contains_key(&key)
                                || self
                                    .js_bridge
                                    .controllers
                                    .debug_tracker_factories
                                    .len()
                                    < MAX_JS_DEBUG_FACTORIES)
                        {
                            self.js_bridge
                                .controllers
                                .debug_tracker_factories
                                .insert(
                                    key.clone(),
                                    JsDebugTrackerFactory {
                                        key,
                                        extension_id: extension_id.to_string(),
                                        local_id: local,
                                        debug_type,
                                    },
                                );
                        }
                    } else {
                        self.js_bridge
                            .controllers
                            .debug_tracker_factories
                            .remove(&key);
                    }
                }
                true
            }
            "debug/adapterReply" => {
                if let Some(session_id) = params.get("sessionId").and_then(Value::as_u64) {
                    let result = if let Some(error) = params.get("error").and_then(Value::as_str) {
                        Err(truncate_text(error, 2048))
                    } else {
                        Ok(params.get("message").cloned().unwrap_or(Value::Null))
                    };
                    self.js_bridge
                        .controllers
                        .debug_inline_replies
                        .push((session_id, result));
                }
                true
            }
            "debug/resolveAdapter" => {
                let _ = workspace_trusted;
                true
            }
            _ => false,
        }
    }

    fn handle_scm_update(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("id"), 128);
        if local.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self.js_bridge.controllers.scm_controls.contains_key(&key)
            && self.js_bridge.controllers.scm_controls.len() >= MAX_JS_SCM_CONTROLS
        {
            return;
        }
        let mut raw_groups = params
            .get("groups")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if raw_groups.len() > MAX_JS_SCM_GROUPS {
            raw_groups.truncate(MAX_JS_SCM_GROUPS);
        }
        let mut groups = Vec::new();
        let mut total_resources = 0usize;
        for (group_index, group) in raw_groups.iter().enumerate() {
            let group_key = clean(group.get("key"), 128);
            let group_key = if group_key.is_empty() {
                format!("g{group_index}")
            } else {
                group_key
            };
            let mut resources = Vec::new();
            if let Some(list) = group.get("resources").and_then(Value::as_array) {
                for resource in list {
                    if total_resources >= MAX_JS_SCM_RESOURCES {
                        break;
                    }
                    let handle = clean(resource.get("handle"), 128);
                    if handle.is_empty() {
                        continue;
                    }
                    total_resources += 1;
                    let decorations = resource
                        .get("decorations")
                        .and_then(Value::as_array)
                        .map(|values| {
                            values
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .take(8)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    resources.push(JsScmResource {
                        handle,
                        label: clean(resource.get("label"), 256),
                        description: clean(resource.get("description"), 256),
                        tooltip: clean(resource.get("tooltip"), 512),
                        command: command_from_value(resource.get("command")),
                        decorations,
                        context_value: clean(resource.get("contextValue"), 128),
                    });
                }
            }
            groups.push(JsScmGroup {
                key: group_key,
                id: clean(group.get("id"), 128),
                label: clean(group.get("label"), 128),
                hide_when_empty: group
                    .get("hideWhenEmpty")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                resources,
            });
        }
        let status_bar_commands = params
            .get("statusBarCommands")
            .and_then(Value::as_array)
            .map(|commands| {
                commands
                    .iter()
                    .take(16)
                    .filter_map(|command| {
                        let id = clean(command.get("command"), 256);
                        if id.is_empty() {
                            return None;
                        }
                        Some(JsScmCommand {
                            id: id.clone(),
                            title: clean(command.get("title"), 128),
                            command: Some(id),
                            tooltip: clean(command.get("tooltip"), 256),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let previous_revision = self
            .js_bridge
            .controllers
            .scm_controls
            .get(&key)
            .map(|control| control.revision)
            .unwrap_or(0);
        let control = JsSourceControl {
            key,
            extension_id: extension_id.to_string(),
            local_id: local,
            id: clean(params.get("sourceControlId"), 128),
            label: clean(params.get("label"), 128),
            root_uri: clean(params.get("rootUri"), 1024),
            context_value: clean(params.get("contextValue"), 128),
            input_value: clean_text(params.get("inputValue"), 4096),
            input_placeholder: clean(params.get("inputPlaceholder"), 256),
            input_visible: params
                .get("inputVisible")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            input_enabled: params
                .get("inputEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            accept_command: command_from_value(params.get("acceptCommand")),
            quick_diff: params
                .get("quickDiff")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            status_bar_commands,
            groups,
            revision: previous_revision.wrapping_add(1),
        };
        self.js_bridge.controllers.scm_controls.insert(control.key.clone(), control);
    }

    fn handle_test_controller_update(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("controllerId"), 128);
        if local.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self.js_bridge.controllers.test_controllers.contains_key(&key)
            && self.js_bridge.controllers.test_controllers.len() >= MAX_JS_TEST_CONTROLLERS
        {
            return;
        }
        let profiles = params
            .get("profiles")
            .and_then(Value::as_array)
            .map(|profiles| {
                profiles
                    .iter()
                    .take(MAX_JS_TEST_PROFILES)
                    .filter_map(|profile| {
                        let id = clean(profile.get("id"), 128);
                        if id.is_empty() {
                            return None;
                        }
                        Some(JsTestProfile {
                            id,
                            label: clean(profile.get("label"), 128),
                            kind: clean(profile.get("kind"), 32),
                            is_default: profile
                                .get("isDefault")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let previous_revision = self
            .js_bridge
            .controllers
            .test_controllers
            .get(&key)
            .map(|controller| controller.revision)
            .unwrap_or(0);
        let controller = JsTestController {
            key: key.clone(),
            extension_id: extension_id.to_string(),
            local_id: local.clone(),
            id: clean(params.get("id"), 128),
            label: clean(params.get("label"), 128),
            profiles,
            revision: previous_revision.wrapping_add(1),
        };
        self.js_bridge
            .controllers
            .test_controllers
            .insert(key, controller);
    }

    fn handle_test_items(&mut self, extension_id: &str, params: &Value) {
        let controller_local = clean(params.get("controllerId"), 128);
        if controller_local.is_empty() {
            return;
        }
        let controller_key = format!("{extension_id}::{controller_local}");
        if !self
            .js_bridge
            .controllers
            .test_controllers
            .contains_key(&controller_key)
        {
            return;
        }
        let replace_parent = params
            .get("parentId")
            .and_then(Value::as_str)
            .map(|parent| parent.to_string());
        let replace = params
            .get("replace")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if replace {
            if let Some(parent) = &replace_parent {
                self.js_bridge.controllers.test_items.retain(|_, item| {
                    !(item.controller_key == controller_key && item.parent_id.as_deref() == Some(parent.as_str()))
                });
            } else {
                self.js_bridge
                    .controllers
                    .test_items
                    .retain(|_, item| item.controller_key != controller_key || item.parent_id.is_some());
            }
        }
        let Some(items) = params.get("items").and_then(Value::as_array) else {
            return;
        };
        for item in items {
            if self.js_bridge.controllers.test_items.len() >= MAX_JS_TEST_ITEMS
                && !self
                    .js_bridge
                    .controllers
                    .test_items
                    .contains_key(&format!(
                        "{controller_key}::{}",
                        clean(item.get("id"), 256)
                    ))
            {
                break;
            }
            let item_id = clean(item.get("id"), 256);
            if item_id.is_empty() {
                continue;
            }
            let key = format!("{controller_key}::{item_id}");
            let parent_id = item
                .get("parentId")
                .and_then(Value::as_str)
                .map(str::to_string);
            self.js_bridge
                .controllers
                .test_items
                .insert(
                    key.clone(),
                    JsTestItem {
                        key,
                        controller_key: controller_key.clone(),
                        extension_id: extension_id.to_string(),
                        controller_id: controller_local.clone(),
                        item_id,
                        parent_id,
                        label: clean(item.get("label"), 256),
                        description: clean(item.get("description"), 256),
                        sort_text: clean(item.get("sortText"), 128),
                        can_resolve_children: item
                            .get("canResolveChildren")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        busy: item.get("busy").and_then(Value::as_bool).unwrap_or(false),
                        uri: clean(item.get("uri"), 1024),
                        range: item
                            .get("range")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    },
                );
        }
    }

    fn handle_test_run_event(&mut self, extension_id: &str, params: &Value) {
        let controller_local = clean(params.get("controllerId"), 128);
        let item_id = clean(params.get("itemId"), 256);
        let event = clean(params.get("event"), 32);
        if controller_local.is_empty() {
            return;
        }
        if let Some(run_id) = params
            .get("runId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|run_id| !run_id.is_empty())
        {
            let run_key = format!("{extension_id}::{run_id}");
            if event == "end" {
                self.js_bridge.controllers.test_runs.remove(&run_key);
            } else {
                self.js_bridge
                    .controllers
                    .test_runs
                    .insert(run_key, extension_id.to_string());
            }
        }
        if item_id.is_empty() {
            return;
        }
        let controller_key = format!("{extension_id}::{controller_local}");
        let result_key = format!("{controller_key}::{item_id}");
        let result = self
            .js_bridge
            .controllers
            .test_results
            .entry(result_key)
            .or_default();
        match event.as_str() {
            "started" => {
                result.status = "running".to_string();
                result.message.clear();
                result.output.clear();
                result.duration_ms = None;
            }
            "passed" | "failed" | "skipped" | "errored" => {
                result.status = event;
                result.message = clean_text(params.get("message"), 2048);
                result.duration_ms = params.get("duration").and_then(Value::as_u64);
            }
            "output" => {
                let text = clean_text(params.get("text"), 16_384);
                if !text.is_empty() {
                    if !result.output.is_empty() {
                        result.output.push('\n');
                    }
                    result.output.push_str(&text);
                    if result.output.len() > 64 * 1024 {
                        let mut cut = result.output.len() - 64 * 1024;
                        while !result.output.is_char_boundary(cut) {
                            cut += 1;
                        }
                        result.output = result.output.split_off(cut);
                    }
                }
            }
            "enqueued" => {
                if result.status.is_empty() {
                    result.status = "queued".to_string();
                }
            }
            "end" => {
                if result.status == "running" && result.message.is_empty() {
                    result.status = "done".to_string();
                }
            }
            _ => {}
        }
    }

    fn handle_auth_provider(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("providerId"), 128);
        let provider_id = clean(params.get("id"), 128);
        if local.is_empty() || provider_id.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self.js_bridge.controllers.auth_providers.contains_key(&key)
            && self.js_bridge.controllers.auth_providers.len() >= MAX_JS_AUTH_PROVIDERS
        {
            return;
        }
        self.js_bridge.controllers.auth_providers.insert(
            key.clone(),
            JsAuthProvider {
                key,
                extension_id: extension_id.to_string(),
                local_id: local,
                id: provider_id,
                label: clean(params.get("label"), 128),
                supports_multiple_accounts: params
                    .get("supportsMultipleAccounts")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
        );
    }

    fn handle_chat_participant(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("participantId"), 128);
        if local.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self.js_bridge.controllers.chat_participants.contains_key(&key)
            && self.js_bridge.controllers.chat_participants.len() >= MAX_JS_CHAT_PARTICIPANTS
        {
            return;
        }
        self.js_bridge.controllers.chat_participants.insert(
            key.clone(),
            JsChatParticipant {
                key,
                extension_id: extension_id.to_string(),
                local_id: local,
                id: clean(params.get("id"), 128),
                name: clean(params.get("name"), 128),
                full_name: clean(params.get("fullName"), 128),
                description: clean(params.get("description"), 1024),
                is_default: params
                    .get("isDefault")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
        );
    }

    fn handle_chat_stream(&mut self, extension_id: &str, params: &Value) {
        let request_id = clean(params.get("requestId"), 128);
        if request_id.is_empty() {
            return;
        }
        let event = clean(params.get("event"), 32);
        if event == "start" {
            let participant_id = clean(params.get("participantId"), 128);
            let participant_key = format!("{extension_id}::{participant_id}");
            let participant_name = self
                .js_bridge
                .controllers
                .chat_participants
                .get(&participant_key)
                .map(|participant| {
                    if participant.full_name.trim().is_empty() {
                        participant.name.clone()
                    } else {
                        participant.full_name.clone()
                    }
                })
                .unwrap_or_default();
            while self.js_bridge.controllers.chat_streams.len() >= MAX_JS_CHAT_REQUESTS {
                if let Some(oldest) = self.js_bridge.controllers.chat_order.first().cloned() {
                    self.js_bridge.controllers.chat_order.remove(0);
                    self.js_bridge.controllers.chat_streams.remove(&oldest);
                } else {
                    break;
                }
            }
            self.js_bridge
                .controllers
                .chat_order
                .push(request_id.clone());
            self.js_bridge.controllers.chat_streams.insert(
                request_id.clone(),
                JsChatStream {
                    request_id,
                    extension_id: extension_id.to_string(),
                    participant_key,
                    participant_name,
                    prompt: clean_text(params.get("prompt"), 16_384),
                    response: String::new(),
                    status: "running".to_string(),
                    error: None,
                },
            );
            return;
        }
        let Some(stream) = self
            .js_bridge
            .controllers
            .chat_streams
            .get_mut(&request_id)
        else {
            return;
        };
        match event.as_str() {
            "delta" => {
                let text = clean_text(params.get("text"), 32_768);
                stream.response.push_str(&text);
                if stream.response.len() > 256 * 1024 {
                    let mut cut = stream.response.len() - 256 * 1024;
                    while !stream.response.is_char_boundary(cut) {
                        cut += 1;
                    }
                    stream.response = stream.response.split_off(cut);
                }
            }
            "done" => {
                stream.status = "done".to_string();
            }
            "error" => {
                stream.status = "error".to_string();
                stream.error = Some(clean_text(params.get("message"), 2048));
            }
            "cancelled" => {
                stream.status = "cancelled".to_string();
            }
            _ => {}
        }
    }

    fn handle_notebook_serializer(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("serializerId"), 128);
        let view_type = clean(params.get("viewType"), 128);
        if local.is_empty() || view_type.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self
            .js_bridge
            .controllers
            .notebook_serializers
            .contains_key(&key)
            && self.js_bridge.controllers.notebook_serializers.len() >= MAX_JS_NOTEBOOK_SERIALIZERS
        {
            return;
        }
        let filename_patterns = params
            .get("filenamePatterns")
            .and_then(Value::as_array)
            .map(|patterns| {
                patterns
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|pattern| pattern.chars().take(128).collect::<String>())
                    .take(16)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.js_bridge.controllers.notebook_serializers.insert(
            key.clone(),
            JsNotebookSerializerInfo {
                key,
                extension_id: extension_id.to_string(),
                local_id: local,
                view_type,
                filename_patterns,
            },
        );
    }

    fn handle_notebook_controller(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("controllerId"), 128);
        if local.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self
            .js_bridge
            .controllers
            .notebook_controllers
            .contains_key(&key)
            && self.js_bridge.controllers.notebook_controllers.len() >= MAX_JS_NOTEBOOK_CONTROLLERS
        {
            return;
        }
        let supported_languages = params
            .get("supportedLanguages")
            .and_then(Value::as_array)
            .map(|languages| {
                languages
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .take(32)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.js_bridge.controllers.notebook_controllers.insert(
            key.clone(),
            JsNotebookControllerInfo {
                key,
                extension_id: extension_id.to_string(),
                local_id: local,
                id: clean(params.get("id"), 128),
                notebook_type: clean(params.get("notebookType"), 128),
                label: clean(params.get("label"), 128),
                description: clean(params.get("description"), 256),
                detail: clean(params.get("detail"), 512),
                supported_languages,
                supports_execution_order: params
                    .get("supportsExecutionOrder")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
        );
    }

    fn handle_notebook_doc(&mut self, extension_id: &str, params: &Value) {
        let key = clean(params.get("key"), 256);
        if key.is_empty() {
            return;
        }
        let storage_key = format!("{extension_id}::{key}");
        if !self.js_bridge.controllers.notebooks.contains_key(&storage_key)
            && self.js_bridge.controllers.notebooks.len() >= MAX_JS_NOTEBOOKS
        {
            return;
        }
        let mut cells = Vec::new();
        if let Some(raw_cells) = params.get("cells").and_then(Value::as_array) {
            for (index, cell) in raw_cells.iter().enumerate().take(MAX_JS_NOTEBOOK_CELLS) {
                let outputs = cell
                    .get("outputs")
                    .and_then(Value::as_array)
                    .map(|outputs| {
                        outputs
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|text| text.chars().take(32_768).collect::<String>())
                            .take(64)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                cells.push(JsNotebookCell {
                    index,
                    kind: cell.get("kind").and_then(Value::as_u64).unwrap_or(2) as u8,
                    language_id: clean(cell.get("languageId"), 64),
                    value: clean_text(cell.get("value"), 64 * 1024),
                    outputs,
                    running: cell.get("running").and_then(Value::as_bool).unwrap_or(false),
                });
            }
        }
        let previous_revision = self
            .js_bridge
            .controllers
            .notebooks
            .get(&storage_key)
            .map(|notebook| notebook.revision)
            .unwrap_or(0);
        self.js_bridge.controllers.notebooks.insert(
            storage_key,
            JsNotebookDocument {
                key,
                extension_id: extension_id.to_string(),
                uri: clean(params.get("uri"), 1024),
                view_type: clean(params.get("viewType"), 128),
                title: clean(params.get("title"), 256),
                cells,
                dirty: params.get("dirty").and_then(Value::as_bool).unwrap_or(false),
                revision: previous_revision.wrapping_add(1),
            },
        );
    }

    fn handle_custom_editor_provider(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("id"), 128);
        let view_type = clean(params.get("viewType"), 128);
        if local.is_empty() || view_type.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self
            .js_bridge
            .controllers
            .custom_editors
            .contains_key(&key)
            && self.js_bridge.controllers.custom_editors.len() >= MAX_JS_CUSTOM_EDITORS
        {
            return;
        }
        self.js_bridge.controllers.custom_editors.insert(
            key.clone(),
            JsCustomEditorProvider {
                key,
                extension_id: extension_id.to_string(),
                local_id: local,
                view_type,
                supports_multiple_editors_per_document: params
                    .get("supportsMultipleEditorsPerDocument")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                supports_undo_redo: params
                    .get("supportsUndoRedo")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
        );
    }

    fn handle_webview_serializer(&mut self, extension_id: &str, params: &Value) {
        let local = clean(params.get("id"), 128);
        let view_type = clean(params.get("viewType"), 128);
        if local.is_empty() || view_type.is_empty() {
            return;
        }
        let key = format!("{extension_id}::{local}");
        if !self
            .js_bridge
            .controllers
            .webview_serializers
            .contains_key(&key)
            && self.js_bridge.controllers.webview_serializers.len() >= MAX_JS_WEBVIEW_SERIALIZERS
        {
            return;
        }
        self.js_bridge
            .controllers
            .webview_restores_sent
            .remove(&key);
        self.js_bridge.controllers.webview_serializers.insert(
            key.clone(),
            JsWebviewSerializer {
                key,
                extension_id: extension_id.to_string(),
                local_id: local,
                view_type,
            },
        );
    }
}

fn adapter_discovery_from_js(
    extension_id: &str,
    debug_type: &str,
    config: &LaunchConfiguration,
    value: &Value,
) -> Option<Result<crate::debug::AdapterDiscovery, String>> {
    let descriptor = value.get("descriptor")?;
    if descriptor.is_null() {
        return None;
    }
    let kind = clean(descriptor.get("type"), 32);
    let adapter_id = if config.adapter.trim().is_empty() {
        format!("ext:{extension_id}:{debug_type}")
    } else {
        config.adapter.clone()
    };
    let label = if config.adapter_id().trim().is_empty() {
        debug_type.to_string()
    } else {
        config.adapter_id().to_string()
    };
    let mut discovery = crate::debug::AdapterDiscovery {
        adapter_id,
        label,
        ..Default::default()
    };
    match kind.as_str() {
        "executable" => {
            let command = clean(descriptor.get("command"), 1024);
            if command.is_empty() {
                return Some(Err("Debug adapter executable descriptor requires a command".into()));
            }
            let args = descriptor
                .get("args")
                .and_then(Value::as_array)
                .map(|args| {
                    args.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .take(256)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let env = descriptor
                .get("env")
                .and_then(Value::as_object)
                .map(|env| {
                    env.iter()
                        .filter_map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_string())))
                        .take(64)
                        .collect::<BTreeMap<_, _>>()
                })
                .unwrap_or_default();
            let path_env = std::env::var("PATH").unwrap_or_default();
            let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
            let search_cwd = config
                .cwd
                .as_deref()
                .map(std::path::Path::new);
            match crate::terminal::resolve_program_in(&command, &path_env, &pathext, search_cwd) {
                Some(program) => {
                    discovery.program = Some(program);
                    discovery.args = args;
                    discovery.env = env;
                    discovery.searched = vec![command];
                    Some(Ok(discovery))
                }
                None => {
                    discovery.searched = vec![command.clone()];
                    discovery.error = Some(format!(
                        "Debug adapter executable '{command}' from extension {extension_id} was not found on PATH."
                    ));
                    Some(Ok(discovery))
                }
            }
        }
        "server" => {
            let host = {
                let raw = clean(descriptor.get("host"), 256);
                if raw.is_empty() {
                    "127.0.0.1".to_string()
                } else {
                    raw
                }
            };
            let Some(port) = descriptor.get("port").and_then(Value::as_u64).filter(|port| *port > 0 && *port <= 65535) else {
                return Some(Err("Debug adapter server descriptor requires a valid port".into()));
            };
            discovery.server = Some((host, port as u16));
            Some(Ok(discovery))
        }
        "namedPipe" => {
            let path = clean(descriptor.get("path"), 4096);
            if path.is_empty() {
                return Some(Err("Debug adapter named pipe descriptor requires a path".into()));
            }
            discovery.named_pipe = Some(path);
            Some(Ok(discovery))
        }
        "inline" => {
            discovery.inline = Some(extension_id.to_string());
            Some(Ok(discovery))
        }
        other => Some(Err(format!(
            "Unsupported debug adapter descriptor type '{other}' from extension {extension_id}"
        ))),
    }
}
