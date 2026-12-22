use super::*;
use crate::extensions::js_bridge::JsProviderRegistration;
use serde_json::{Value, json};

pub(super) fn js_decoration_color(raw: &str) -> Option<egui::Color32> {
    let text = raw.trim();
    if let Some(hex) = text.strip_prefix('#') {
        let parse = |slice: &str| u8::from_str_radix(slice, 16).ok();
        return match hex.len() {
            3 | 4 => {
                let mut channels = [0u8; 4];
                channels[3] = 255;
                for (index, ch) in hex.chars().enumerate() {
                    let digit = ch.to_digit(16)? as u8;
                    channels[index] = digit * 17;
                }
                Some(egui::Color32::from_rgba_unmultiplied(
                    channels[0], channels[1], channels[2], channels[3],
                ))
            }
            6 | 8 => {
                let r = parse(&hex[0..2])?;
                let g = parse(&hex[2..4])?;
                let b = parse(&hex[4..6])?;
                let a = if hex.len() == 8 {
                    parse(&hex[6..8])?
                } else {
                    255
                };
                Some(egui::Color32::from_rgba_unmultiplied(r, g, b, a))
            }
            _ => None,
        };
    }
    let lower = text.to_ascii_lowercase();
    let body = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts = body
        .split(',')
        .filter_map(|part| part.trim().parse::<f32>().ok())
        .collect::<Vec<_>>();
    let (r, g, b) = match parts.as_slice() {
        [r, g, b, ..] => (*r, *g, *b),
        _ => return None,
    };
    let alpha = parts
        .get(3)
        .map(|alpha| {
            if *alpha <= 1.0 {
                (*alpha * 255.0).round()
            } else {
                alpha.round()
            }
        })
        .unwrap_or(255.0)
        .clamp(0.0, 255.0) as u8;
    let channel = |value: f32| value.round().clamp(0.0, 255.0) as u8;
    Some(egui::Color32::from_rgba_unmultiplied(
        channel(r),
        channel(g),
        channel(b),
        alpha,
    ))
}

fn js_position(value: &Value) -> Option<lsp::Position> {
    Some(lsp::Position {
        line: u32::try_from(value.get("line")?.as_u64()?).ok()?,
        character: u32::try_from(value.get("character")?.as_u64()?).ok()?,
    })
}

fn js_range(value: &Value) -> Option<lsp::TextEditRange> {
    Some(lsp::TextEditRange {
        start: js_position(value.get("start")?)?,
        end: js_position(value.get("end")?)?,
    })
}

fn utf16_offset_to_byte(text: &str, target: u64) -> Option<usize> {
    let mut offset = 0u64;
    for (byte, ch) in text.char_indices() {
        if offset == target {
            return Some(byte);
        }
        offset += ch.len_utf16() as u64;
        if offset > target {
            return None;
        }
    }
    (offset == target).then_some(text.len())
}

fn js_location(value: &Value) -> Option<lsp::Location> {
    let uri = value
        .get("uri")
        .and_then(Value::as_str)
        .filter(|uri| !uri.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            value
                .get("path")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
                .map(|path| lsp::path_to_uri(Path::new(path)))
        })?;
    let position = value
        .get("position")
        .and_then(js_position)
        .or_else(|| {
            value
                .get("range")
                .and_then(|range| range.get("start"))
                .and_then(js_position)
        })
        .unwrap_or_default();
    Some(lsp::Location { uri, position })
}

fn js_markup(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) if text.is_empty() => None,
        Value::String(text) => Some(text.clone()),
        Value::Object(object) => object
            .get("value")
            .and_then(Value::as_str)
            .map(str::to_owned),
        _ => Some(value.to_string()),
    }
}

impl EditorApp {
    pub(super) fn js_provider_language(&self) -> Option<String> {
        let path = self.file.as_ref()?;
        Some(self.language_id_for_path(path))
    }

    pub(super) fn active_js_decorations(
        &self,
    ) -> Vec<(
        crate::extensions::js_bridge::JsDecorationDef,
        crate::extensions::js_bridge::JsRange,
        String,
    )> {
        self.file
            .as_deref()
            .map(|path| self.extensions.js_decorations_for_path(path))
            .unwrap_or_default()
    }

    pub(super) fn active_js_providers(&self, kind: &str) -> Vec<JsProviderRegistration> {
        let Some(language) = self.js_provider_language() else {
            return Vec::new();
        };
        self.extensions.js_providers_for(kind, &language)
    }

    pub(super) fn js_language_features_available(&self) -> bool {
        let Some(language) = self.js_provider_language() else {
            return false;
        };
        [
            "semanticTokens",
            "semanticTokensRange",
            "codeLens",
            "foldingRange",
            "documentLink",
            "inlayHint",
        ]
        .iter()
        .any(|kind| !self.extensions.js_providers_for(kind, &language).is_empty())
    }

    fn js_document_value(&self, path: &Path) -> Value {
        json!({
            "path": path.display().to_string(),
            "text": self.lines.join("\n"),
            "languageId": self.language_id_for_path(path),
            "version": self.js_features_revision.saturating_add(1),
            "isDirty": self.modified,
        })
    }

    fn js_provider_params(&self, extra: Value) -> Option<Value> {
        let path = self.file.clone()?;
        let mut object = extra.as_object().cloned().unwrap_or_default();
        object.insert("document".to_owned(), self.js_document_value(&path));
        Some(Value::Object(object))
    }

    fn invoke_js_provider_with(
        &mut self,
        kind: &str,
        extra: Value,
    ) -> Option<(String, Result<Value, String>)> {
        let provider = self.active_js_providers(kind).into_iter().next()?;
        let params = self.js_provider_params(extra)?;
        let result = self
            .extensions
            .js_invoke_provider(&provider.id, "language/invoke", params);
        Some((provider.extension_id, result))
    }

    fn parse_js_workspace_edit(value: &Value) -> Result<Vec<lsp::DocumentEdit>, String> {
        let mut documents = Vec::new();
        if let Some(changes) = value.get("changes").and_then(Value::as_object) {
            for (path, edits_value) in changes {
                let Some(edits) = edits_value.as_array() else {
                    continue;
                };
                let mut parsed = Vec::new();
                for edit in edits {
                    let Some(range) = edit.get("range").and_then(js_range) else {
                        return Err("Language provider returned an invalid edit range".to_owned());
                    };
                    let new_text = edit
                        .get("newText")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    parsed.push((range, new_text));
                }
                if parsed.is_empty() {
                    continue;
                }
                let uri = lsp::path_to_uri(Path::new(path));
                documents.push(lsp::DocumentEdit {
                    uri,
                    version: None,
                    edits: parsed,
                });
            }
        }
        let file_operations = value
            .get("fileOperations")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if documents.is_empty() && file_operations > 0 {
            return Err(
                "File operations from language providers are not supported in this flow".to_owned(),
            );
        }
        Ok(documents)
    }

    fn parse_js_text_edits(value: &Value) -> Vec<(lsp::TextEditRange, String)> {
        value
            .get("edits")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|edit| {
                let range = edit.get("range").and_then(js_range)?;
                let new_text = edit
                    .get("newText")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                Some((range, new_text))
            })
            .collect()
    }

    fn parse_js_code_actions(&mut self, value: &Value, extension_id: &str) -> Vec<lsp::CodeAction> {
        let mut actions = Vec::new();
        for action in value
            .get("actions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let title = action
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if title.is_empty() {
                continue;
            }
            let kind = action
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let command = action
                .get("command")
                .filter(|command| !command.is_null())
                .cloned();
            if let Some(name) = command
                .as_ref()
                .and_then(|command| command.get("command"))
                .and_then(Value::as_str)
            {
                self.js_command_origins
                    .insert(name.to_owned(), extension_id.to_owned());
            }
            let edits = if let Some(disabled) = action
                .get("disabled")
                .filter(|disabled| !disabled.is_null())
                .and_then(Value::as_str)
            {
                Err(disabled.to_owned())
            } else if let Some(edit) = action.get("edit").filter(|edit| !edit.is_null()) {
                Self::parse_js_workspace_edit(edit)
            } else if command.is_some() {
                Ok(Vec::new())
            } else {
                Err("This action has no edits".to_owned())
            };
            let mut raw = action.clone();
            if let Some(object) = raw.as_object_mut() {
                object.insert("__jsExtension".to_owned(), json!(extension_id));
            }
            actions.push(lsp::CodeAction {
                title,
                kind,
                edits,
                resolvable: false,
                raw,
            });
        }
        actions
    }

    fn active_provider_diagnostics(&self) -> Value {
        let Some(path) = self.file.as_ref() else {
            return Value::Array(Vec::new());
        };
        let diagnostics = self.lsp.diagnostics_for_path(path);
        Value::Array(
            diagnostics
                .iter()
                .take(500)
                .map(|diagnostic| {
                    json!({
                        "range": {
                            "start": { "line": diagnostic.line, "character": diagnostic.start },
                            "end": { "line": diagnostic.end_line, "character": diagnostic.end },
                        },
                        "message": diagnostic.message,
                        "severity": diagnostic.severity.saturating_sub(1),
                        "source": diagnostic.source().unwrap_or(""),
                        "code": diagnostic.code().unwrap_or_default(),
                        "tags": diagnostic.tags(),
                    })
                })
                .collect(),
        )
    }

    fn code_action_provider_params(
        &self,
        start: lsp::Position,
        end: lsp::Position,
        only: Option<&str>,
        diagnostics: Value,
    ) -> Value {
        let mut params = json!({
            "range": { "start": { "line": start.line, "character": start.character }, "end": { "line": end.line, "character": end.character } },
            "diagnostics": diagnostics,
            "triggerKind": 1,
        });
        if let Some(only) = only {
            params["only"] = json!([only]);
        }
        params
    }

    pub(super) fn text_triggers_completion(&self, text: &str) -> bool {
        if should_auto_complete_after_text(text) {
            return true;
        }
        let Some(character) = text.chars().last() else {
            return false;
        };
        let Some(language) = self.js_provider_language() else {
            return false;
        };
        self.extensions
            .js_trigger_characters("completion", &language)
            .iter()
            .any(|trigger| trigger.chars().next() == Some(character))
    }

    pub(super) fn request_js_completion(&mut self, prefix: &str) -> bool {
        let position = self.lsp_cursor_position();
        let extra = json!({
            "position": { "line": position.line, "character": position.character },
            "triggerKind": 1,
        });
        let Some((_extension, result)) = self.invoke_js_provider_with("completion", extra) else {
            return false;
        };
        match result {
            Ok(value) => {
                let items = value
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|item| {
                        let label = item.get("label")?.as_str()?.to_owned();
                        let insert_text = item
                            .get("insertText")
                            .and_then(Value::as_str)
                            .unwrap_or(&label)
                            .to_owned();
                        Some(lsp::CompletionItem {
                            label,
                            insert_text,
                            filter_text: item
                                .get("filterText")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            edit: item.get("range").and_then(js_range),
                        })
                    })
                    .collect::<Vec<_>>();
                self.lsp.inject_completions(items, prefix);
            }
            Err(error) => {
                self.lsp.inject_completions(Vec::new(), prefix);
                self.status = format!("Completion provider failed: {error}");
            }
        }
        true
    }

    pub(super) fn request_hover_with_providers(
        &mut self,
        position: lsp::Position,
        details: bool,
    ) -> bool {
        let extra = json!({ "position": { "line": position.line, "character": position.character } });
        if let Some((_extension, result)) = self.invoke_js_provider_with("hover", extra) {
            match result {
                Ok(value) => {
                    let contents = value
                        .get("contents")
                        .and_then(js_markup)
                        .filter(|text| !text.trim().is_empty());
                    self.lsp.inject_hover(contents);
                }
                Err(error) => {
                    self.lsp.inject_hover(None);
                    self.status = format!("Hover provider failed: {error}");
                }
            }
            return true;
        }
        if details {
            self.lsp.request_hover_details(position);
        } else {
            self.lsp.request_hover(position);
        }
        false
    }

    pub(super) fn request_signature_help_with_providers(&mut self, position: lsp::Position) -> bool {
        let extra = json!({
            "position": { "line": position.line, "character": position.character },
            "triggerKind": 1,
        });
        let Some((_extension, result)) = self.invoke_js_provider_with("signatureHelp", extra)
        else {
            self.lsp.request_signature_help(position);
            return false;
        };
        match result {
            Ok(value) if !value.is_null() => {
                let label = value
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                if label.is_empty() {
                    self.lsp.inject_signature_help(None);
                    return true;
                }
                let active_range = value
                    .get("activeRange")
                    .and_then(Value::as_array)
                    .filter(|offsets| offsets.len() == 2)
                    .and_then(|offsets| {
                        let start = offsets[0].as_u64()?;
                        let end = offsets[1].as_u64()?;
                        let start = utf16_offset_to_byte(&label, start)?;
                        let end = utf16_offset_to_byte(&label, end)?;
                        (start < end).then_some(start..end)
                    });
                let help = lsp::SignatureHelp {
                    label,
                    active_range,
                    documentation: value.get("documentation").and_then(js_markup),
                    parameter_documentation: value
                        .get("parameterDocumentation")
                        .and_then(js_markup),
                    active_signature: value
                        .get("activeSignature")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize,
                    signature_count: value
                        .get("signatureCount")
                        .and_then(Value::as_u64)
                        .unwrap_or(1)
                        .max(1) as usize,
                };
                self.lsp.inject_signature_help(Some(help));
            }
            Ok(_) => self.lsp.inject_signature_help(None),
            Err(error) => {
                self.lsp.inject_signature_help(None);
                self.status = format!("Signature help provider failed: {error}");
            }
        }
        true
    }

    fn request_locations_with_providers(
        &mut self,
        kind: &str,
        position: lsp::Position,
        include_declaration: bool,
    ) -> Option<Result<Vec<lsp::Location>, String>> {
        let extra = json!({
            "position": { "line": position.line, "character": position.character },
            "includeDeclaration": include_declaration,
        });
        let (_extension, result) = self.invoke_js_provider_with(kind, extra)?;
        Some(match result {
            Ok(value) => Ok(value
                .get("locations")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(js_location)
                .collect()),
            Err(error) => Err(error),
        })
    }

    pub(super) fn request_definition_with_providers(&mut self, position: lsp::Position) -> bool {
        let Some(result) = self.request_locations_with_providers("definition", position, true)
        else {
            return self.lsp.request_definition(position);
        };
        match result {
            Ok(locations) => self.lsp.inject_definition(locations.into_iter().next()),
            Err(error) => {
                self.lsp.inject_definition(None);
                self.status = format!("Definition provider failed: {error}");
            }
        }
        true
    }

    pub(super) fn request_navigation_with_providers(
        &mut self,
        kind: lsp::NavigationKind,
        position: lsp::Position,
    ) -> bool {
        let provider_kind = match kind {
            lsp::NavigationKind::Declaration => "declaration",
            lsp::NavigationKind::Implementation => "implementation",
            lsp::NavigationKind::TypeDefinition => "typeDefinition",
        };
        let Some(result) = self.request_locations_with_providers(provider_kind, position, true)
        else {
            return self.lsp.request_navigation(kind, position);
        };
        match result {
            Ok(locations) => self.lsp.inject_navigation(kind, locations.into_iter().next()),
            Err(error) => {
                self.lsp.inject_navigation(kind, None);
                self.status = format!("{} provider failed: {error}", kind.label());
            }
        }
        true
    }

    pub(super) fn request_document_highlights_with_providers(
        &mut self,
        position: lsp::Position,
    ) -> bool {
        let extra = json!({
            "position": { "line": position.line, "character": position.character },
        });
        let Some((_extension, result)) = self.invoke_js_provider_with("documentHighlight", extra)
        else {
            return self.lsp.request_document_highlights(position);
        };
        match result {
            Ok(value) => {
                let highlights = value
                    .get("highlights")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|item| {
                        let range = item.get("range").and_then(js_range)?;
                        let kind = item
                            .get("kind")
                            .and_then(Value::as_u64)
                            .unwrap_or(1)
                            .clamp(1, 3) as u8;
                        Some(lsp::DocumentHighlight {
                            start: range.start,
                            end: range.end,
                            kind,
                        })
                    })
                    .collect();
                self.lsp.inject_document_highlights(highlights);
            }
            Err(_) => self.lsp.clear_document_highlights(),
        }
        true
    }

    pub(super) fn request_references_with_providers(&mut self, position: lsp::Position) -> bool {
        let Some(result) = self.request_locations_with_providers("references", position, true)
        else {
            return self.lsp.request_references(position);
        };
        match result {
            Ok(locations) => self.lsp.inject_references(Ok(locations)),
            Err(error) => self.lsp.inject_references(Err(error)),
        }
        true
    }

    pub(super) fn request_rename_with_providers(
        &mut self,
        position: lsp::Position,
        new_name: String,
    ) -> bool {
        let extra = json!({
            "position": { "line": position.line, "character": position.character },
            "newName": new_name,
        });
        let Some((_extension, result)) = self.invoke_js_provider_with("rename", extra) else {
            return self.lsp.request_rename(position, new_name);
        };
        match result {
            Ok(value) => {
                if value.is_null() {
                    self.lsp
                        .inject_rename(Err("Rename provider returned no edits".to_owned()));
                } else {
                    let edit = value.get("edit").unwrap_or(&value);
                    self.lsp.inject_rename(Self::parse_js_workspace_edit(edit));
                }
            }
            Err(error) => self.lsp.inject_rename(Err(error)),
        }
        true
    }

    fn format_edits_for_active(&self, value: &Value) -> Result<Vec<lsp::DocumentEdit>, String> {
        let edits = Self::parse_js_text_edits(value);
        if edits.is_empty() {
            return Ok(Vec::new());
        }
        let Some(path) = self.file.as_ref() else {
            return Err("No active document to format".to_owned());
        };
        Ok(vec![lsp::DocumentEdit {
            uri: lsp::path_to_uri(path),
            version: None,
            edits,
        }])
    }

    pub(super) fn request_format_with_providers(&mut self, tab_size: u32) -> bool {
        let extra = json!({ "tabSize": tab_size, "insertSpaces": true });
        if let Some((_extension, result)) = self.invoke_js_provider_with("formatting", extra) {
            match result {
                Ok(value) => {
                    let edits = self.format_edits_for_active(&value);
                    self.lsp.inject_format(edits);
                }
                Err(error) => self.lsp.inject_format(Err(error)),
            }
            return true;
        }
        self.lsp.request_format_with_tab_size(tab_size)
    }

    pub(super) fn request_format_range_with_providers(
        &mut self,
        start: lsp::Position,
        end: lsp::Position,
        tab_size: u32,
    ) -> bool {
        let extra = json!({
            "range": {
                "start": { "line": start.line, "character": start.character },
                "end": { "line": end.line, "character": end.character },
            },
            "tabSize": tab_size,
            "insertSpaces": true,
        });
        if let Some((_extension, result)) = self.invoke_js_provider_with("rangeFormatting", extra)
        {
            match result {
                Ok(value) => {
                    let edits = self.format_edits_for_active(&value);
                    self.lsp.inject_format(edits);
                }
                Err(error) => self.lsp.inject_format(Err(error)),
            }
            return true;
        }
        self.lsp.request_format_range(start, end, tab_size)
    }

    pub(super) fn request_format_on_type_with_providers(
        &mut self,
        position: lsp::Position,
        ch: &str,
        tab_size: u32,
    ) -> bool {
        let providers = self.active_js_providers("onTypeFormatting");
        if let Some(provider) = providers.into_iter().next() {
            if !provider.trigger_characters.is_empty()
                && !provider.trigger_characters.iter().any(|item| item == ch)
            {
                return false;
            }
            let extra = json!({
                "position": { "line": position.line, "character": position.character },
                "ch": ch,
                "tabSize": tab_size,
                "insertSpaces": true,
            });
            let Some(params) = self.js_provider_params(extra) else {
                return false;
            };
            let result = self
                .extensions
                .js_invoke_provider(&provider.id, "language/invoke", params);
            match result {
                Ok(value) => {
                    let edits = self.format_edits_for_active(&value);
                    self.lsp.inject_format(edits);
                }
                Err(error) => self.lsp.inject_format(Err(error)),
            }
            return true;
        }
        self.lsp
            .request_format_on_type(position, ch, tab_size)
    }

    pub(super) fn request_code_actions_with_providers(
        &mut self,
        position: lsp::Position,
        only: Option<&str>,
    ) -> bool {
        let diagnostics = self.active_provider_diagnostics();
        let extra = self.code_action_provider_params(position, position, only, diagnostics);
        let Some((extension_id, result)) = self.invoke_js_provider_with("codeAction", extra)
        else {
            return false;
        };
        match result {
            Ok(value) => {
                let actions = self.parse_js_code_actions(&value, &extension_id);
                self.lsp.inject_quick_fix(Ok(actions));
            }
            Err(error) => self.lsp.inject_quick_fix(Err(error)),
        }
        true
    }

    pub(super) fn request_source_action_with_providers(
        &mut self,
        kind: &str,
        start: lsp::Position,
        end: lsp::Position,
    ) -> bool {
        let diagnostics = self.active_provider_diagnostics();
        let extra = self.code_action_provider_params(start, end, Some(kind), diagnostics);
        let Some((extension_id, result)) = self.invoke_js_provider_with("codeAction", extra)
        else {
            return false;
        };
        match result {
            Ok(value) => {
                let actions = self.parse_js_code_actions(&value, &extension_id);
                self.lsp.inject_quick_fix(Ok(actions));
            }
            Err(error) => self.lsp.inject_quick_fix(Err(error)),
        }
        true
    }

    pub(super) fn request_organize_imports_with_providers(&mut self) -> bool {
        let diagnostics = self.active_provider_diagnostics();
        let extra = self.code_action_provider_params(
            lsp::Position::default(),
            lsp::Position::default(),
            Some("source.organizeImports"),
            diagnostics,
        );
        let Some((extension_id, result)) = self.invoke_js_provider_with("codeAction", extra)
        else {
            return false;
        };
        match result {
            Ok(value) => {
                let actions = self.parse_js_code_actions(&value, &extension_id);
                self.lsp.inject_organize_imports(Ok(actions));
            }
            Err(error) => self.lsp.inject_organize_imports(Err(error)),
        }
        true
    }

    fn parse_js_symbols(&self, value: &Value) -> Result<Vec<lsp::SymbolItem>, String> {
        let symbols = value
            .get("symbols")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|symbol| {
                let name = symbol.get("name")?.as_str()?.to_owned();
                let path = symbol.get("path").and_then(Value::as_str).unwrap_or("");
                let uri = symbol
                    .get("uri")
                    .and_then(Value::as_str)
                    .filter(|uri| !uri.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        (!path.is_empty()).then(|| lsp::path_to_uri(Path::new(path)))
                    })
                    .unwrap_or_default();
                let position = symbol
                    .get("range")
                    .and_then(|range| range.get("start"))
                    .and_then(js_position)
                    .unwrap_or_default();
                Some(lsp::SymbolItem {
                    name,
                    detail: symbol
                        .get("detail")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    kind: symbol
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    container: symbol
                        .get("container")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    location: lsp::Location { uri, position },
                    depth: symbol
                        .get("depth")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize,
                })
            })
            .collect();
        Ok(symbols)
    }

    pub(super) fn request_document_symbols_with_providers(&mut self) -> bool {
        let Some((_extension, result)) = self.invoke_js_provider_with("documentSymbol", json!({}))
        else {
            return self.lsp.request_document_symbols();
        };
        match result {
            Ok(value) => self.lsp.inject_document_symbols(self.parse_js_symbols(&value)),
            Err(error) => self.lsp.inject_document_symbols(Err(error)),
        }
        true
    }

    pub(super) fn request_workspace_symbols_with_providers(&mut self, query: String) -> bool {
        let extra = json!({ "query": query });
        let Some((_extension, result)) = self.invoke_js_provider_with("workspaceSymbol", extra)
        else {
            return self.lsp.request_workspace_symbols(query);
        };
        match result {
            Ok(value) => self.lsp.inject_workspace_symbols(self.parse_js_symbols(&value)),
            Err(error) => self.lsp.inject_workspace_symbols(Err(error)),
        }
        true
    }

    pub(super) fn request_inlay_hints_with_providers(&mut self) -> bool {
        let last_line = self.lines.len().saturating_sub(1);
        let last_character = self
            .lines
            .last()
            .map(|line| line.encode_utf16().count())
            .unwrap_or(0);
        let extra = json!({
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": last_line, "character": last_character },
            },
        });
        let Some((_extension, result)) = self.invoke_js_provider_with("inlayHint", extra) else {
            return self.lsp.request_inlay_hints();
        };
        match result {
            Ok(value) => {
                let hints = value
                    .get("hints")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|hint| {
                        let position = hint.get("position").and_then(js_position)?;
                        Some(lsp::InlayHint {
                            line: position.line,
                            character: position.character,
                            label: hint.get("label").and_then(Value::as_str)?.to_owned(),
                            kind: hint.get("kind").and_then(Value::as_u64).unwrap_or(0) as u32,
                            padding_left: hint
                                .get("paddingLeft")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            padding_right: hint
                                .get("paddingRight")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        })
                    })
                    .collect();
                self.lsp.inject_inlay_hints(hints);
            }
            Err(error) => {
                self.lsp.inject_inlay_hints(Vec::new());
                self.status = format!("Inlay hints provider failed: {error}");
            }
        }
        true
    }

    pub(super) fn request_selection_ranges_with_providers(
        &mut self,
        position: lsp::Position,
        outward: bool,
    ) -> bool {
        let extra = json!({
            "position": { "line": position.line, "character": position.character },
        });
        let Some((_extension, result)) = self.invoke_js_provider_with("selectionRange", extra)
        else {
            let sent = self.lsp.request_selection_ranges(position);
            if sent {
                self.lsp_tools.selection_pending = Some(outward);
            }
            return sent;
        };
        match result {
            Ok(value) => {
                let ranges = value
                    .get("ranges")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter_map(|(depth, range)| {
                        let range = js_range(range)?;
                        Some(lsp::SelectionRangeItem {
                            start: range.start,
                            end: range.end,
                            depth,
                        })
                    })
                    .collect::<Vec<_>>();
                self.lsp.inject_selection_ranges(ranges);
            }
            Err(error) => self.status = format!("Selection range provider failed: {error}"),
        }
        self.lsp_tools.selection_pending = Some(outward);
        true
    }

    pub(super) fn request_js_document_features(&mut self) {
        let Some(_language) = self.js_provider_language() else {
            return;
        };
        let lsp_enabled = self.lsp.capabilities().enabled_feature_count() > 0;
        if !lsp_enabled || !self.lsp.capabilities().semantic_tokens {
            if let Some((_ext, result)) =
                self.invoke_js_provider_with("semanticTokens", json!({}))
            {
                let tokens = result
                    .ok()
                    .and_then(|value| {
                        value.get("tokens").and_then(Value::as_array).cloned()
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|token| {
                        Some(lsp::SemanticToken {
                            line: token.get("line")?.as_u64()? as u32,
                            start: token.get("start")?.as_u64()? as u32,
                            length: token.get("length")?.as_u64()? as u32,
                            token_type: token.get("tokenType")?.as_str()?.to_owned(),
                            modifiers: token
                                .get("modifiers")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect(),
                        })
                    })
                    .collect();
                self.lsp.inject_semantic_tokens(tokens);
            }
        }
        if !lsp_enabled || !self.lsp.capabilities().code_lens {
            if let Some((ext_id, result)) =
                self.invoke_js_provider_with("codeLens", json!({}))
            {
                let lenses = result
                    .ok()
                    .and_then(|value| value.get("lenses").and_then(Value::as_array).cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|lens| {
                        let range = js_range(lens.get("range")?)?;
                        let title = lens.get("title").and_then(Value::as_str)?.to_owned();
                        let command = lens.get("command").and_then(|command| {
                            let name = command.get("command")?.as_str()?;
                            let args = command
                                .get("arguments")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            Some((name.to_owned(), args))
                        });
                        if let Some((name, _)) = &command {
                            self.js_command_origins
                                .insert(name.clone(), ext_id.clone());
                        }
                        Some(lsp::CodeLensItem {
                            line: range.start.line,
                            start: range.start.character,
                            end: range.end.character,
                            title,
                            command,
                        })
                    })
                    .collect();
                self.lsp.inject_code_lenses(lenses);
            }
        }
        if !lsp_enabled || !self.lsp.capabilities().folding_ranges {
            if let Some((_ext, result)) =
                self.invoke_js_provider_with("foldingRange", json!({}))
            {
                let ranges = result
                    .ok()
                    .and_then(|value| value.get("ranges").and_then(Value::as_array).cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|range| {
                        Some(lsp::FoldingRangeItem {
                            start_line: range.get("start")?.as_u64()? as u32,
                            end_line: range.get("end")?.as_u64()? as u32,
                            kind: range
                                .get("kind")
                                .and_then(Value::as_str)
                                .unwrap_or("region")
                                .to_owned(),
                        })
                    })
                    .collect();
                self.lsp.inject_folding_ranges(ranges);
            }
        }
        if !lsp_enabled || !self.lsp.capabilities().document_links {
            if let Some((_ext, result)) =
                self.invoke_js_provider_with("documentLink", json!({}))
            {
                let links = result
                    .ok()
                    .and_then(|value| value.get("links").and_then(Value::as_array).cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|link| {
                        let range = js_range(link.get("range")?)?;
                        Some(lsp::DocumentLinkItem {
                            start: range.start,
                            end: range.end,
                            target: link
                                .get("target")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            tooltip: link
                                .get("tooltip")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        })
                    })
                    .collect();
                self.lsp.inject_document_links(links);
            }
        }
    }

    pub(super) fn clear_js_language_features(&mut self) {
        self.lsp.inject_semantic_tokens(Vec::new());
        self.lsp.inject_code_lenses(Vec::new());
        self.lsp.inject_folding_ranges(Vec::new());
        self.lsp.inject_document_links(Vec::new());
        self.lsp.inject_selection_ranges(Vec::new());
        self.lsp.inject_inlay_hints(Vec::new());
    }
}
