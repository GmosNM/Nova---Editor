use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use super::manifest::*;
use crate::settings::{ThemeChoice, ThemeOverrides};

pub fn convert_package(root: &Path, package: &Value) -> Result<LoadedManifest, String> {
    let object = package
        .as_object()
        .ok_or_else(|| "package.json must contain a JSON object".to_owned())?;
    let nls = load_nls_map(root);
    let name = string_field(object.get("name"));
    if name.is_empty() {
        return Err("package.json is missing 'name'".to_owned());
    }
    let display_name = resolve_nls(&string_field(object.get("displayName")), &nls);
    let publisher = {
        let publisher = string_field(object.get("publisher"));
        if publisher.is_empty() {
            "local".to_owned()
        } else {
            publisher
        }
    };
    let version = {
        let version = string_field(object.get("version"));
        if version.is_empty() {
            "0.1.0".to_owned()
        } else {
            version
        }
    };
    let description = resolve_nls(&string_field(object.get("description")), &nls);
    let mut warnings = Vec::new();

    if let Some(engine) = object
        .get("engines")
        .and_then(|engines| engines.get("vscode"))
        .and_then(Value::as_str)
        && !engine.trim().is_empty()
    {
        warnings.push(format!(
            "Declared VS Code engine '{engine}'; Nova imports declarative contributions only."
        ));
    }

    let nova = object.get("nova");
    let explicit_capabilities = nova
        .and_then(|nova| nova.get("capabilities"))
        .and_then(Value::as_array)
        .is_some();
    let mut capabilities = Vec::new();
    if let Some(values) = nova.and_then(|nova| nova.get("capabilities")).and_then(Value::as_array)
    {
        for value in values {
            let Some(text) = value.as_str() else {
                continue;
            };
            match text {
                "workspaceRead" => capabilities.push(Capability::WorkspaceRead),
                "workspaceWrite" => capabilities.push(Capability::WorkspaceWrite),
                "network" => capabilities.push(Capability::Network),
                "process" => capabilities.push(Capability::Process),
                "ui" => capabilities.push(Capability::Ui),
                other => {
                    return Err(format!("Unknown Nova capability '{other}' in package.json"));
                }
            }
        }
    }
    let network_allowlist = nova
        .and_then(|nova| nova.get("networkAllowlist"))
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut main = nova
        .and_then(|nova| nova.get("main"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(js_main) = object.get("main").and_then(Value::as_str) {
        let lower = js_main.to_ascii_lowercase();
        if main.is_none() && (lower.ends_with(".wasm") || lower.ends_with(".wat")) {
            main = Some(js_main.to_owned());
        } else if !lower.ends_with(".wasm") && !lower.ends_with(".wat") {
            warnings.push(format!(
                "JavaScript/Node entry point '{js_main}' cannot run in Nova's sandboxed WASM host; declarative contributions were imported."
            ));
        }
    }

    let activation_events = object
        .get("activationEvents")
        .and_then(Value::as_array)
        .map(|events| {
            events
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut categories = object
        .get("categories")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .take(6)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if categories.is_empty()
        && let Some(values) = nova
            .and_then(|nova| nova.get("categories"))
            .and_then(Value::as_array)
    {
        categories = values
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .take(6)
            .map(str::to_owned)
            .collect();
    }
    let mut dependencies = BTreeMap::new();
    if let Some(entries) = object
        .get("extensionDependencies")
        .and_then(Value::as_array)
    {
        for entry in entries.iter().filter_map(Value::as_str) {
            let entry = entry.trim();
            if !entry.is_empty() {
                dependencies.insert(entry.to_ascii_lowercase(), String::new());
            }
        }
    }
    if let Some(entries) = nova
        .and_then(|nova| nova.get("dependencies"))
        .and_then(Value::as_object)
    {
        for (dependency, requirement) in entries {
            let minimum = requirement
                .as_str()
                .or_else(|| requirement.get("version").and_then(Value::as_str))
                .unwrap_or_default()
                .trim()
                .to_owned();
            dependencies.insert(dependency.to_ascii_lowercase(), minimum);
        }
    }
    if !dependencies.is_empty() {
        warnings.push(
            "Imported extension dependencies; install and enable those extensions in Nova to activate this package."
                .to_owned(),
        );
    }

    let contributes_value = object.get("contributes");
    let mut contributes = Contributions::default();
    if let Some(contributes_value) = contributes_value {
        if let Some(commands) = contributes_value.get("commands").and_then(Value::as_array) {
            for command in commands {
                let id = string_field(command.get("command"));
                if id.is_empty() {
                    continue;
                }
                contributes.commands.push(CommandContribution {
                    command: id,
                    title: localized_text(command.get("title"), &nls),
                    category: localized_text(command.get("category"), &nls),
                    shortcut: String::new(),
                });
            }
        }
        if let Some(keybindings) = contributes_value.get("keybindings").and_then(Value::as_array) {
            for binding in keybindings {
                let command = string_field(binding.get("command"));
                let key = match binding.get("key") {
                    Some(Value::String(key)) => key.clone(),
                    Some(Value::Array(keys)) => keys
                        .iter()
                        .find_map(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    _ => String::new(),
                };
                if command.is_empty() || key.trim().is_empty() {
                    continue;
                }
                let when = string_field(binding.get("when"));
                if when.contains("resourceScheme") || when.contains("isMac") || when.contains("isLinux") {
                    warnings.push(format!(
                        "Keybinding for '{command}' uses VS Code platform conditions ('{when}'); imported unconditionally."
                    ));
                }
                contributes.keybindings.push(KeybindingContribution {
                    command,
                    key: key.trim().to_owned(),
                    when,
                });
            }
        }
        if let Some(menus) = contributes_value.get("menus").and_then(Value::as_object) {
            for (menu, entries) in menus {
                if let Some(entries) = entries.as_array() {
                    for entry in entries {
                        let command = string_field(entry.get("command"));
                        if command.is_empty() || command == "vscode" || command.starts_with("workbench.") {
                            continue;
                        }
                        contributes.menus.push(MenuContribution {
                            command,
                            menu: menu.clone(),
                            group: string_field(entry.get("group")),
                            when: string_field(entry.get("when")),
                        });
                    }
                }
            }
        }
        let configuration_entries: Vec<&Value> = match contributes_value.get("configuration") {
            Some(Value::Array(entries)) => entries.iter().collect(),
            Some(value @ Value::Object(_)) => vec![value],
            _ => Vec::new(),
        };
        for entry in configuration_entries {
            if contributes.configuration.title.is_empty() {
                contributes.configuration.title = localized_text(entry.get("title"), &nls);
            }
            if let Some(properties) = entry.get("properties").and_then(Value::as_object) {
                for (key, property) in properties {
                    contributes.configuration.properties.insert(
                        key.clone(),
                        parse_config_property(property, &nls),
                    );
                }
            }
        }
        if let Some(status_bar) = contributes_value.get("statusBar").and_then(Value::as_array) {
            for item in status_bar {
                contributes.status_bar.push(StatusBarContribution {
                    id: string_field(item.get("id")),
                    text: string_field(item.get("text")),
                    tooltip: string_field(item.get("tooltip")),
                    alignment: match string_field(item.get("alignment")).as_str() {
                        "right" => StatusAlignment::Right,
                        _ => StatusAlignment::Left,
                    },
                    command: string_field(item.get("command")),
                    priority: item.get("priority").and_then(Value::as_i64).unwrap_or(0) as i32,
                });
            }
        }
        if let Some(external_formatters) = nova
            .and_then(|nova| nova.get("externalFormatters"))
            .and_then(Value::as_array)
        {
            for formatter in external_formatters {
                let language = string_field(formatter.get("language"));
                let command = string_field(formatter.get("command"));
                if language.trim().is_empty() || command.trim().is_empty() {
                    warnings.push(
                        "Nova external formatter entry is missing language or command; skipped."
                            .to_owned(),
                    );
                    continue;
                }
                let args = formatter
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                contributes.external_formatters.push(ExternalFormatterContribution {
                    language,
                    command,
                    args,
                });
            }
        }
        if let Some(languages) = contributes_value.get("languages").and_then(Value::as_array) {
            for language in languages {
                let id = string_field(language.get("id"));
                if id.is_empty() {
                    continue;
                }
                let mut contribution = LanguageContribution {
                    id: id.clone(),
                    label: language
                        .get("aliases")
                        .and_then(Value::as_array)
                        .and_then(|aliases| aliases.iter().find_map(Value::as_str))
                        .map(|alias| resolve_nls(alias, &nls))
                        .unwrap_or_else(|| id.clone()),
                    extensions: language
                        .get("extensions")
                        .and_then(Value::as_array)
                        .map(|extensions| {
                            extensions
                                .iter()
                                .filter_map(Value::as_str)
                                .map(|ext| ext.trim_start_matches('.').to_ascii_lowercase())
                                .filter(|ext| !ext.is_empty())
                                .collect()
                        })
                        .unwrap_or_default(),
                    filenames: language
                        .get("filenames")
                        .and_then(Value::as_array)
                        .map(|names| {
                            names
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default(),
                    ..Default::default()
                };
                if let Some(config_path) = language.get("configuration").and_then(Value::as_str) {
                    match resolve_package_path(root, config_path) {
                        Some(path) => match fs::read_to_string(&path)
                            .ok()
                            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                        {
                            Some(config) => {
                                contribution.line_comment = config
                                    .get("comments")
                                    .and_then(|comments| comments.get("lineComment"))
                                    .and_then(Value::as_str)
                                    .map(str::to_owned);
                                if let Some(pair) = config
                                    .get("comments")
                                    .and_then(|comments| comments.get("blockComment"))
                                    .and_then(Value::as_array)
                                {
                                    let start = pair.first().and_then(Value::as_str).unwrap_or("");
                                    let end = pair.get(1).and_then(Value::as_str).unwrap_or("");
                                    if !start.is_empty() && !end.is_empty() {
                                        contribution.block_comment = Some(BlockCommentContribution {
                                            start: start.to_owned(),
                                            end: end.to_owned(),
                                        });
                                    }
                                }
                                if let Some(tab_size) = config
                                    .get("tabSize")
                                    .or_else(|| config.get("indentation"))
                                    .and_then(Value::as_u64)
                                {
                                    contribution.tab_size = Some(tab_size as usize);
                                }
                            }
                            None => warnings.push(format!(
                                "Could not parse language configuration '{config_path}' for '{id}'"
                            )),
                        },
                        None => warnings.push(format!(
                            "Language configuration '{config_path}' for '{id}' is missing or outside the package"
                        )),
                    }
                }
                contributes.languages.push(contribution);
            }
        }
        if let Some(grammars) = contributes_value.get("grammars").and_then(Value::as_array) {
            for grammar in grammars {
                let language = string_field(grammar.get("language"));
                let path = string_field(grammar.get("path"));
                let scope_name = string_field(grammar.get("scopeName"));
                if language.is_empty() || path.is_empty() {
                    continue;
                }
                if resolve_package_path(root, &path).is_none() {
                    warnings.push(format!(
                        "Grammar file '{path}' for '{language}' is missing or escapes the package; skipped."
                    ));
                    continue;
                }
                contributes.grammars.push(GrammarContribution {
                    language,
                    scope_name,
                    path,
                });
            }
        }
        if let Some(themes) = contributes_value.get("themes").and_then(Value::as_array) {
            for theme in themes {
                let label = localized_text(theme.get("label"), &nls);
                let id = slug_id(&label);
                let Some(path) = theme.get("path").and_then(Value::as_str) else {
                    warnings.push(format!("Theme '{label}' has no path; skipped."));
                    continue;
                };
                match load_vscode_json(root, path) {
                    Some(theme_json) => {
                        let ui_theme = theme_json
                            .get("type")
                            .and_then(Value::as_str)
                            .or_else(|| theme.get("uiTheme").and_then(Value::as_str))
                            .unwrap_or("vs-dark");
                        contributes.themes.push(import_vscode_theme(
                            &id, &label, ui_theme, &theme_json,
                        ));
                    }
                    None => warnings.push(format!(
                        "Theme file '{path}' is missing, invalid or outside the package; skipped."
                    )),
                }
            }
        }
        if let Some(icon_themes) = contributes_value.get("iconThemes").and_then(Value::as_array) {
            for icon_theme in icon_themes {
                let label = localized_text(icon_theme.get("label"), &nls);
                let raw_id = string_field(icon_theme.get("id"));
                let id = if raw_id.trim().is_empty() {
                    slug_id(&label)
                } else {
                    raw_id.trim().to_ascii_lowercase()
                };
                let label = if label.trim().is_empty() {
                    id.clone()
                } else {
                    label
                };
                let Some(path) = icon_theme.get("path").and_then(Value::as_str) else {
                    warnings.push(format!("Icon theme '{label}' has no path; skipped."));
                    continue;
                };
                match load_vscode_json(root, path) {
                    Some(theme_json) => {
                        let mut mappings = BTreeMap::new();
                        if let Some(extensions) =
                            theme_json.get("fileExtensions").and_then(Value::as_object)
                        {
                            for (extension, definition) in extensions {
                                let definition_id = definition.as_str().unwrap_or_default();
                                let badge = vscode_icon_badge(definition_id, extension);
                                mappings.insert(
                                    extension.trim_start_matches('.').to_ascii_lowercase(),
                                    badge,
                                );
                            }
                        }
                        if let Some(names) = theme_json.get("fileNames").and_then(Value::as_object) {
                            for (name, definition) in names {
                                let definition_id = definition.as_str().unwrap_or_default();
                                let badge = vscode_icon_badge(definition_id, name);
                                mappings.insert(name.to_ascii_lowercase(), badge);
                            }
                        }
                        contributes.icon_themes.push(IconThemeContribution {
                            id,
                            label,
                            mappings,
                            path: path.trim().to_owned(),
                        });
                    }
                    None => warnings.push(format!(
                        "Icon theme file '{path}' is missing, invalid or outside the package; skipped."
                    )),
                }
            }
        }
        if let Some(snippets) = contributes_value.get("snippets").and_then(Value::as_array) {
            for snippet_file in snippets {
                let language = string_field(snippet_file.get("language"));
                let Some(path) = snippet_file.get("path").and_then(Value::as_str) else {
                    continue;
                };
                let Some(resolved) = resolve_package_path(root, path) else {
                    warnings.push(format!(
                        "Snippet file '{path}' is missing or outside the package; skipped."
                    ));
                    continue;
                };
                let Ok(text) = fs::read_to_string(&resolved) else {
                    warnings.push(format!("Snippet file '{path}' could not be read; skipped."));
                    continue;
                };
                if text.len() > MAX_MANIFEST_BYTES {
                    warnings.push(format!("Snippet file '{path}' is too large; skipped."));
                    continue;
                }
                let Ok(json) = serde_json::from_str::<Value>(&text) else {
                    warnings.push(format!("Snippet file '{path}' is not valid JSON; skipped."));
                    continue;
                };
                if let Some(entries) = json.as_object() {
                    for (name, entry) in entries {
                        let prefix = match entry.get("prefix") {
                            Some(Value::String(prefix)) => prefix.clone(),
                            Some(Value::Array(items)) => items
                                .iter()
                                .find_map(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                            _ => name.clone(),
                        };
                        let body = match entry.get("body") {
                            Some(Value::String(body)) => SnippetBody::Text(body.clone()),
                            Some(Value::Array(lines)) => SnippetBody::Lines(
                                lines
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_owned)
                                    .collect(),
                            ),
                            _ => continue,
                        };
                        if prefix.trim().is_empty() || body.text().is_empty() {
                            continue;
                        }
                        let scope = entry
                            .get("scope")
                            .and_then(Value::as_str)
                            .map(|scope| {
                                scope
                                    .split([',', ' '])
                                    .find(|part| !part.trim().is_empty())
                                    .unwrap_or_default()
                                    .trim()
                                    .to_owned()
                            })
                            .filter(|scope| !scope.is_empty())
                            .unwrap_or_else(|| language.clone());
                        contributes.snippets.push(SnippetContribution {
                            language: scope,
                            prefix,
                            description: string_field(entry.get("description")),
                            body,
                        });
                    }
                }
            }
        }
    }

    if let Some(entries) = nova
        .and_then(|nova| nova.get("debugAdapters"))
        .and_then(Value::as_array)
    {
        for entry in entries {
            match serde_json::from_value::<DebugAdapterContribution>(entry.clone()) {
                Ok(adapter) => contributes.debug_adapters.push(adapter),
                Err(error) => warnings.push(format!(
                    "Nova debug adapter entry could not be parsed: {error}"
                )),
            }
        }
    }
    if let Some(entries) = nova
        .and_then(|nova| nova.get("taskProviders"))
        .and_then(Value::as_array)
    {
        for entry in entries {
            match serde_json::from_value::<TaskProviderContribution>(entry.clone()) {
                Ok(provider) => contributes.task_providers.push(provider),
                Err(error) => warnings.push(format!(
                    "Nova task provider entry could not be parsed: {error}"
                )),
            }
        }
    }
    if let Some(debuggers) = contributes_value
        .and_then(|contributes| contributes.get("debuggers"))
        .and_then(Value::as_array)
    {
        for debugger in debuggers {
            let id = string_field(debugger.get("type"));
            if id.trim().is_empty()
                || contributes
                    .debug_adapters
                    .iter()
                    .any(|adapter| adapter.id.eq_ignore_ascii_case(&id))
            {
                continue;
            }
            let label = {
                let label = localized_text(debugger.get("label"), &nls);
                if label.trim().is_empty() {
                    id.clone()
                } else {
                    label
                }
            };
            let program = string_field(debugger.get("program"));
            let runtime = match debugger.get("runtime") {
                Some(Value::String(runtime)) => runtime.clone(),
                _ => String::new(),
            };
            let command = if !program.trim().is_empty() {
                program
            } else {
                runtime
            };
            let lower = command.to_ascii_lowercase();
            if command.trim().is_empty()
                || lower.ends_with(".js")
                || lower.ends_with(".mjs")
                || lower.ends_with(".cjs")
                || lower.ends_with(".ts")
            {
                warnings.push(format!(
                    "Debugger '{id}' uses a JavaScript entry point and cannot run in Nova's process host; add a nova.debugAdapters entry with a native DAP command to enable it."
                ));
                continue;
            }
            let languages = debugger
                .get("languages")
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut launch_configurations = Vec::new();
            if let Some(attributes) = debugger
                .get("configurationAttributes")
                .and_then(Value::as_object)
            {
                for (request, attribute) in attributes {
                    let Some(properties) = attribute.get("properties").and_then(Value::as_object)
                    else {
                        continue;
                    };
                    let default_string = |key: &str| {
                        properties
                            .get(key)
                            .and_then(|property| property.get("default"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    let program_default = default_string("program");
                    let cwd_default = default_string("cwd");
                    if program_default.is_empty() && cwd_default.is_empty() {
                        continue;
                    }
                    launch_configurations.push(DebugConfigurationContribution {
                        name: format!("{label}: {request}"),
                        request: request.clone(),
                        program: program_default,
                        cwd: cwd_default,
                        mode: default_string("mode"),
                        ..Default::default()
                    });
                }
            }
            contributes.debug_adapters.push(DebugAdapterContribution {
                id,
                label,
                languages,
                command,
                args: Vec::new(),
                install_hint: String::new(),
                launch_configurations,
            });
        }
    }
    if !contributes.task_providers.is_empty()
        && contributes
            .task_providers
            .iter()
            .all(|provider| provider.tasks.is_empty())
        && !capabilities.contains(&Capability::Process)
        && !explicit_capabilities
    {
        warnings.push(
            "Task providers declare no runnable tasks; add tasks so Nova can schedule them."
                .to_owned(),
        );
    }

    if !contributes.lsp.is_empty()
        && !capabilities.contains(&Capability::Process)
        && !explicit_capabilities
    {
        capabilities.push(Capability::Process);
        warnings.push(
            "Process capability was inferred for contributed language servers; review it before installing."
                .to_owned(),
        );
    }
    if (!contributes.lsp.is_empty()
        || !contributes.debug_adapters.is_empty()
        || !contributes.task_providers.is_empty())
        && !capabilities.contains(&Capability::Process)
        && !explicit_capabilities
    {
        capabilities.push(Capability::Process);
        warnings.push(
            "Process capability was inferred for contributed language servers, debug adapters or task providers; review it before installing."
                .to_owned(),
        );
    }

    let manifest = ExtensionManifest {
        name,
        display_name,
        publisher,
        version,
        description,
        api_version: EXTENSION_API_VERSION,
        main,
        capabilities,
        network_allowlist,
        activation_events,
        categories,
        dependencies,
        contributes,
    };
    Ok(LoadedManifest {
        manifest,
        format: PackageFormat::VsCode,
        warnings,
    })
}

fn string_field(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn load_nls_map(root: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(bytes) = fs::read(root.join("package.nls.json")) else {
        return map;
    };
    if bytes.len() > MAX_MANIFEST_BYTES {
        return map;
    }
    let Ok(Value::Object(entries)) = serde_json::from_slice::<Value>(&bytes) else {
        return map;
    };
    for (key, value) in entries {
        if let Some(text) = value.as_str() {
            map.insert(key, text.to_owned());
        }
    }
    map
}

fn resolve_nls(text: &str, nls: &BTreeMap<String, String>) -> String {
    let trimmed = text.trim();
    if let Some(key) = trimmed.strip_prefix('%').and_then(|rest| rest.strip_suffix('%'))
        && let Some(resolved) = nls.get(key)
    {
        return resolved.clone();
    }
    text.to_owned()
}

fn localized_text(value: Option<&Value>, nls: &BTreeMap<String, String>) -> String {
    match value {
        Some(Value::String(text)) => resolve_nls(text, nls),
        Some(Value::Object(map)) => {
            let text = map
                .get("value")
                .and_then(Value::as_str)
                .or_else(|| map.values().find_map(Value::as_str))
                .unwrap_or_default();
            resolve_nls(text, nls)
        }
        _ => String::new(),
    }
}

fn parse_config_property(property: &Value, nls: &BTreeMap<String, String>) -> ConfigPropertySchema {
    let kind = match property.get("type") {
        Some(Value::String(kind)) => kind.clone(),
        Some(Value::Array(kinds)) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|kind| *kind != "null")
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    };
    ConfigPropertySchema {
        kind,
        default: property.get("default").cloned(),
        description: {
            let description = resolve_nls(&string_field(property.get("description")), nls);
            if description.is_empty() {
                resolve_nls(&string_field(property.get("markdownDescription")), nls)
            } else {
                description
            }
        },
        enum_values: property
            .get("enum")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        minimum: property.get("minimum").and_then(Value::as_f64),
        maximum: property.get("maximum").and_then(Value::as_f64),
    }
}

fn slug_id(label: &str) -> String {
    let mut id = String::new();
    let mut last_dash = false;
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            id.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !id.is_empty() {
            id.push('-');
            last_dash = true;
        }
    }
    let trimmed = id.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "imported".to_owned()
    } else {
        trimmed
    }
}

fn normalize_hex(raw: &str) -> Option<String> {
    let hex = raw.trim().trim_start_matches('#');
    if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_ascii_lowercase()))
    } else {
        None
    }
}

const MAX_VSCODE_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_THEME_INCLUDE_DEPTH: usize = 8;

fn strip_jsonc(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut uncommented = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            uncommented.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            uncommented.push(byte);
            index += 1;
            continue;
        }
        if byte == b'/' && index + 1 < bytes.len() {
            if bytes[index + 1] == b'/' {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
                    index += 1;
                }
                continue;
            }
            if bytes[index + 1] == b'*' {
                index += 2;
                while index + 1 < bytes.len()
                    && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    index += 1;
                }
                index = if index + 1 < bytes.len() {
                    index + 2
                } else {
                    bytes.len()
                };
                uncommented.push(b' ');
                continue;
            }
        }
        uncommented.push(byte);
        index += 1;
    }
    let mut cleaned = Vec::with_capacity(uncommented.len());
    let mut index = 0;
    in_string = false;
    escaped = false;
    while index < uncommented.len() {
        let byte = uncommented[index];
        if in_string {
            cleaned.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            cleaned.push(byte);
            index += 1;
            continue;
        }
        if byte == b',' {
            let mut next = index + 1;
            while next < uncommented.len() && uncommented[next].is_ascii_whitespace() {
                next += 1;
            }
            if next < uncommented.len()
                && (uncommented[next] == b'}' || uncommented[next] == b']')
            {
                index += 1;
                continue;
            }
        }
        cleaned.push(byte);
        index += 1;
    }
    cleaned
}

fn parse_jsonc(text: &str) -> Option<Value> {
    let cleaned = strip_jsonc(text);
    let bytes = cleaned.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&cleaned);
    serde_json::from_slice(bytes).ok()
}

fn load_vscode_json(root: &Path, relative: &str) -> Option<Value> {
    let resolved = resolve_package_path(root, relative)?;
    let root_canonical = fs::canonicalize(root).ok()?;
    load_vscode_json_path(&root_canonical, &resolved, 0)
}

fn load_vscode_json_path(root: &Path, path: &Path, depth: usize) -> Option<Value> {
    if depth > MAX_THEME_INCLUDE_DEPTH {
        return None;
    }
    let canonical = fs::canonicalize(path).ok()?;
    if !canonical.starts_with(root) || !canonical.is_file() {
        return None;
    }
    if fs::metadata(&canonical).ok()?.len() > MAX_VSCODE_JSON_BYTES as u64 {
        return None;
    }
    let text = fs::read_to_string(&canonical).ok()?;
    let mut value = parse_jsonc(&text)?;
    if let Some(include) = value
        .get("include")
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        let parent = canonical.parent()?;
        let base = load_vscode_json_path(
            root,
            &parent.join(include.replace('\\', "/")),
            depth + 1,
        )?;
        value = merge_theme_json(base, value);
    }
    Some(value)
}

fn merge_theme_json(mut base: Value, overlay: Value) -> Value {
    let (Some(base_object), Some(overlay_object)) = (base.as_object_mut(), overlay.as_object())
    else {
        return overlay;
    };
    for (key, value) in overlay_object {
        if key == "include" {
            continue;
        }
        if key == "colors" {
            if let (Some(base_colors), Some(overlay_colors)) = (
                base_object.get_mut("colors").and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                for (name, color) in overlay_colors {
                    base_colors.insert(name.clone(), color.clone());
                }
            } else {
                base_object.insert(key.clone(), value.clone());
            }
            continue;
        }
        if key == "tokenColors" {
            if let (Some(base_tokens), Some(overlay_tokens)) = (
                base_object
                    .get_mut("tokenColors")
                    .and_then(Value::as_array_mut),
                value.as_array(),
            ) {
                let mut merged = overlay_tokens.clone();
                merged.extend(base_tokens.iter().cloned());
                *base_tokens = merged;
            } else {
                base_object.insert(key.clone(), value.clone());
            }
            continue;
        }
        base_object.insert(key.clone(), value.clone());
    }
    base
}

pub fn import_vscode_theme(
    id: &str,
    label: &str,
    ui_theme: &str,
    theme: &Value,
) -> ThemeContribution {
    let base = match ui_theme.to_ascii_lowercase().as_str() {
        "vs" | "light" | "hc-light" => {
            if ui_theme.eq_ignore_ascii_case("hc-light") {
                ThemeChoice::HighContrast
            } else {
                ThemeChoice::Light
            }
        }
        "hc-black" | "highcontrast" => ThemeChoice::HighContrast,
        _ => ThemeChoice::Dark,
    };
    let mut colors = ThemeOverrides::default();
    if let Some(theme_colors) = theme.get("colors").and_then(Value::as_object) {
        let pick = |keys: &[&str]| -> Option<String> {
            keys.iter().find_map(|key| {
                theme_colors
                    .get(*key)
                    .and_then(Value::as_str)
                    .and_then(normalize_hex)
            })
        };
        colors.background = pick(&["editor.background"]);
        colors.foreground = pick(&["editor.foreground", "foreground"]);
        colors.accent = pick(&["focusBorder", "button.background", "activityBar.activeBorder"]);
        colors.selection = pick(&["editor.selectionBackground"]);
        colors.gutter = pick(&["editorLineNumber.foreground", "editorLineNumber.activeForeground"]);
        colors.error = pick(&["editorError.foreground", "errorForeground"]);
        colors.warning = pick(&["editorWarning.foreground", "editorWarning.foreground"]);
    }
    if let Some(token_colors) = theme.get("tokenColors").and_then(Value::as_array) {
        for token in token_colors {
            let Some(settings) = token.get("settings") else {
                continue;
            };
            let Some(color) = settings.get("foreground").and_then(Value::as_str).and_then(normalize_hex) else {
                continue;
            };
            let scopes: Vec<String> = match token.get("scope") {
                Some(Value::String(scope)) => {
                    scope.split(',').map(|part| part.trim().to_owned()).collect()
                }
                Some(Value::Array(scopes)) => scopes
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            for scope in &scopes {
                let lower = scope.to_ascii_lowercase();
                if lower.contains("comment") && colors.comment.is_none() {
                    colors.comment = Some(color.clone());
                } else if (lower == "keyword" || lower.starts_with("keyword.")) && colors.keyword.is_none() {
                    colors.keyword = Some(color.clone());
                } else if (lower == "string" || lower.starts_with("string.")) && colors.string.is_none() {
                    colors.string = Some(color.clone());
                } else if lower.contains("constant.numeric") && colors.number.is_none() {
                    colors.number = Some(color.clone());
                } else if lower.starts_with("entity.name.function") && colors.function.is_none() {
                    colors.function = Some(color.clone());
                }
            }
        }
    }
    ThemeContribution {
        id: id.to_owned(),
        label: if label.trim().is_empty() {
            id.to_owned()
        } else {
            label.to_owned()
        },
        base,
        colors,
    }
}

fn vscode_icon_badge(definition_id: &str, key: &str) -> String {
    let lower = definition_id.to_ascii_lowercase();
    let table = [
        ("rust", "RS"),
        ("python", "PY"),
        ("javascript", "JS"),
        ("typescript", "TS"),
        ("markdown", "MD"),
        ("json", "{}"),
        ("go", "GO"),
        ("java", "JV"),
        ("html", "HT"),
        ("css", "CSS"),
        ("shell", "SH"),
        ("yaml", "CFG"),
        ("toml", "CFG"),
        ("image", "IMG"),
        ("svg", "SVG"),
        ("font", "FNT"),
        ("lock", "LCK"),
        ("git", "GIT"),
        ("docker", "DKR"),
        ("text", "TXT"),
    ];
    for (needle, badge) in table {
        if lower.contains(needle) {
            return badge.to_owned();
        }
    }
    let clean = key.trim_start_matches(['.', '*']);
    let clean = clean.split('.').next().unwrap_or(clean);
    let uppercase: String = clean
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(3)
        .collect::<String>()
        .to_ascii_uppercase();
    if uppercase.is_empty() {
        "FILE".to_owned()
    } else {
        uppercase
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-vscode-import-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn imports_declarative_contributions_and_warns_about_js_entry_points() {
        let dir = temp_dir("declarative");
        fs::write(
            dir.join("snippets.json"),
            r#"{"log":{"prefix":"clog","body":["console.log($1);","$0"],"description":"Log","scope":"javascript"}}"#,
        )
        .unwrap();
        fs::write(
            dir.join("lang.json"),
            r#"{"comments":{"lineComment":"//","blockComment":["/*","*/"]}}"#,
        )
        .unwrap();
        fs::write(
            dir.join("syntax.json"),
            r#"{"name":"x","scopeName":"source.x","patterns":[]}"#,
        )
        .unwrap();
        fs::write(
            dir.join("theme.json"),
            r##"{
                "type":"dark",
                "colors":{"editor.background":"#101010","editor.foreground":"#eeeeee","focusBorder":"#ff8800"},
                "tokenColors":[{"scope":"comment","settings":{"foreground":"#777777"}},{"scope":"keyword","settings":{"foreground":"#cc66ff"}}]
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join("icons.json"),
            r#"{"iconDefinitions":{"_file_rust":{"iconPath":"./rust.svg"}},"fileExtensions":{"rs":"_file_rust"}}"#,
        )
        .unwrap();
        let package = json!({
            "name": "vscode-sample",
            "displayName": "VS Code Sample",
            "publisher": "acme",
            "version": "1.4.0",
            "engines": {"vscode": "^1.90.0"},
            "main": "./out/extension.js",
            "activationEvents": ["onCommand:acme.hello"],
            "contributes": {
                "commands": [{"command":"acme.hello","title":{"value":"Hello"},"category":"Sample"}],
                "keybindings": [{"command":"acme.hello","key":"ctrl+alt+h"}],
                "menus": {"commandPalette":[{"command":"acme.hello","when":"editorTextFocus"}]},
                "configuration": {"title":"Sample","properties":{"sample.enabled":{"type":"boolean","default":true,"description":"Enable"}}},
                "languages": [{"id":"xsl","aliases":["XSL"],"extensions":[".xsl"],"configuration":"./lang.json"}],
                "grammars": [{"language":"xsl","scopeName":"source.x","path":"./syntax.json"}],
                "snippets": [{"language":"javascript","path":"./snippets.json"}],
                "themes": [{"id":"sample","label":"Sample Theme","path":"./theme.json","uiTheme":"vs-dark"}],
                "iconThemes": [{"id":"sample-icons","label":"Sample Icons","path":"./icons.json"}]
            }
        });
        let loaded = convert_package(&dir, &package).unwrap();
        assert_eq!(loaded.format, PackageFormat::VsCode);
        assert!(loaded.warnings.iter().any(|warning| warning.contains("JavaScript")));
        assert!(loaded.manifest.main.is_none());
        assert_eq!(loaded.manifest.id(), "acme.vscode-sample");
        assert_eq!(loaded.manifest.contributes.commands[0].label(), "Sample: Hello");
        assert_eq!(loaded.manifest.contributes.configuration.properties.len(), 1);
        assert_eq!(loaded.manifest.contributes.languages[0].tab_size, None);
        assert_eq!(
            loaded.manifest.contributes.languages[0].line_comment.as_deref(),
            Some("//")
        );
        assert_eq!(loaded.manifest.contributes.themes[0].colors.comment.as_deref(), Some("#777777"));
        assert_eq!(loaded.manifest.contributes.themes[0].colors.keyword.as_deref(), Some("#cc66ff"));
        assert_eq!(loaded.manifest.contributes.themes[0].colors.accent.as_deref(), Some("#ff8800"));
        assert_eq!(loaded.manifest.contributes.icon_themes[0].id, "sample-icons");
        assert_eq!(loaded.manifest.contributes.icon_themes[0].label, "Sample Icons");
        assert_eq!(loaded.manifest.contributes.icon_themes[0].path, "./icons.json");
        assert_eq!(loaded.manifest.contributes.icon_themes[0].mappings.get("rs").map(String::as_str), Some("RS"));
        assert_eq!(loaded.manifest.contributes.snippets[0].prefix, "clog");
        assert_eq!(loaded.manifest.contributes.snippets[0].body.text(), "console.log($1);\n$0");
        assert!(loaded.manifest.validate().is_empty(), "{:?}", loaded.manifest.validate());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn imports_v2_debug_adapters_task_providers_categories_and_dependencies() {
        let dir = temp_dir("v2");
        let package = json!({
            "name": "v2-sample",
            "publisher": "acme",
            "version": "2.0.0",
            "categories": ["Programming Languages", "Debuggers"],
            "extensionDependencies": ["acme.Base"],
            "contributes": {
                "commands": [{"command":"acme.v2.run","title":"Run","when":"editorTextFocus && resourceLanguage == sample"}],
                "debuggers": [{
                    "type": "native",
                    "label": "Native Debug",
                    "languages": ["sample"],
                    "program": "native-dap",
                    "configurationAttributes": {
                        "launch": {
                            "properties": {
                                "program": {"default": "${workspaceFolder}/main.sample"},
                                "cwd": {"default": "${workspaceFolder}"}
                            }
                        }
                    }
                }, {
                    "type": "js-debug",
                    "label": "JS Debug",
                    "program": "./out/debug.js"
                }]
            },
            "nova": {
                "dependencies": { "acme.base": "1.2.0" },
                "debugAdapters": [{
                    "id": "nova-dap",
                    "label": "Nova DAP",
                    "languages": ["sample"],
                    "command": "nova-dap",
                    "args": ["--stdio"],
                    "launchConfigurations": [{ "name": "Nova: attach", "request": "attach" }]
                }],
                "taskProviders": [{
                    "id": "sample-tasks",
                    "label": "Sample Tasks",
                    "languages": ["sample"],
                    "tasks": [{ "name": "Sample: check", "command": "samplec", "args": ["--check"], "group": "build" }]
                }]
            }
        });
        let loaded = convert_package(&dir, &package).unwrap();
        assert_eq!(loaded.format, PackageFormat::VsCode);
        assert!(
            loaded
                .warnings
                .iter()
                .any(|warning| warning.contains("Debugger 'js-debug' uses a JavaScript entry point")),
            "{:?}",
            loaded.warnings
        );
        assert!(
            loaded
                .warnings
                .iter()
                .any(|warning| warning.contains("Process capability was inferred")),
            "{:?}",
            loaded.warnings
        );
        assert_eq!(
            loaded.manifest.categories,
            vec!["Programming Languages".to_string(), "Debuggers".to_string()]
        );
        assert_eq!(loaded.manifest.dependencies.get("acme.base").map(String::as_str), Some("1.2.0"));
        assert!(loaded.manifest.capabilities.contains(&Capability::Process));
        let adapters = &loaded.manifest.contributes.debug_adapters;
        assert_eq!(adapters.len(), 2);
        assert_eq!(adapters[0].id, "nova-dap");
        assert_eq!(adapters[0].launch_configurations[0].request, "attach");
        let native = adapters.iter().find(|adapter| adapter.id == "native").unwrap();
        assert_eq!(native.command, "native-dap");
        assert_eq!(native.launch_configurations[0].name, "Native Debug: launch");
        assert_eq!(native.launch_configurations[0].cwd, "${workspaceFolder}");
        let tasks = &loaded.manifest.contributes.task_providers[0].tasks;
        assert_eq!(tasks[0].name, "Sample: check");
        assert_eq!(tasks[0].args, vec!["--check"]);
        assert!(loaded.manifest.validate().is_empty(), "{:?}", loaded.manifest.validate());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn imports_jsonc_theme_files_with_contains_and_includes() {
        let dir = temp_dir("jsonc-theme");
        fs::create_dir_all(dir.join("themes")).unwrap();
        fs::write(
            dir.join("themes/base.json"),
            r##"{
                // Base theme
                "type": "dark",
                "colors": {"editor.background": "#101010", "editor.foreground": "#eeeeee",},
                "tokenColors": [
                    {"scope": "comment", "settings": {"foreground": "#777777"}},
                    {"scope": "keyword", "settings": {"foreground": "#cc66ff"}},
                ],
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join("themes/ocean.json"),
            r##"{
                /* inherit base colors */
                "include": "./base.json",
                "colors": {"editor.background": "#202020", "editor.foreground": "#f0f0f0",},
                "tokenColors": [
                    {"scope": "keyword", "settings": {"foreground": "#ff8800"}},
                ],
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join("icons.json"),
            r##"{
                // JSONC icon theme
                "fileExtensions": {"rs": "_file_rust",},
            }"##,
        )
        .unwrap();
        let package = json!({
            "name": "jsonc-theme",
            "publisher": "acme",
            "version": "1.0.0",
            "contributes": {
                "themes": [{"label": "Ocean JSONC", "path": "./themes/ocean.json", "uiTheme": "vs-dark"}],
                "iconThemes": [{"id": "jsonc-icons", "label": "JSONC Icons", "path": "./icons.json"}]
            }
        });
        let loaded = convert_package(&dir, &package).unwrap();
        assert_eq!(loaded.manifest.contributes.themes.len(), 1);
        let theme = &loaded.manifest.contributes.themes[0];
        assert_eq!(theme.label, "Ocean JSONC");
        assert_eq!(theme.colors.background.as_deref(), Some("#202020"));
        assert_eq!(theme.colors.foreground.as_deref(), Some("#f0f0f0"));
        assert_eq!(theme.colors.comment.as_deref(), Some("#777777"));
        assert_eq!(theme.colors.keyword.as_deref(), Some("#ff8800"));
        assert_eq!(loaded.manifest.contributes.icon_themes.len(), 1);
        assert_eq!(
            loaded.manifest.contributes.icon_themes[0]
                .mappings
                .get("rs")
                .map(String::as_str),
            Some("RS")
        );
        assert!(
            loaded.manifest.validate().is_empty(),
            "{:?}",
            loaded.manifest.validate()
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn jsonc_theme_include_cannot_escape_package() {
        let dir = temp_dir("jsonc-escape");
        let outside = dir.parent().unwrap().join(format!(
            "{}-outside.json",
            dir.file_name().unwrap().to_string_lossy()
        ));
        fs::write(
            &outside,
            r##"{"type":"dark","colors":{"editor.background":"#123456"}}"##,
        )
        .unwrap();
        fs::write(
            dir.join("theme.json"),
            r##"{"include":"../outside.json"}"##,
        )
        .unwrap();
        let package = json!({
            "name": "escape-theme",
            "publisher": "acme",
            "version": "1.0.0",
            "contributes": {
                "themes": [{"label": "Escape", "path": "./theme.json", "uiTheme": "vs-dark"}]
            }
        });
        let loaded = convert_package(&dir, &package).unwrap();
        assert!(loaded.manifest.contributes.themes.is_empty());
        assert!(
            loaded
                .warnings
                .iter()
                .any(|warning| warning.contains("Theme file") && warning.contains("skipped")),
            "{:?}",
            loaded.warnings
        );
        let _ = fs::remove_file(&outside);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn imports_theme_preview_palette_and_validates_colors() {
        let theme = import_vscode_theme(
            "ocean",
            "Ocean",
            "vs",
            &json!({"colors": {"editor.background": "#fafafa", "editor.selectionBackground": "not-a-color"}}),
        );
        assert_eq!(theme.base, ThemeChoice::Light);
        assert_eq!(theme.colors.background.as_deref(), Some("#fafafa"));
        assert_eq!(theme.colors.selection, None);
        let mut manifest = ExtensionManifest {
            name: "theme".into(),
            publisher: "acme".into(),
            capabilities: vec![],
            ..Default::default()
        };
        manifest.contributes.themes.push(ThemeContribution {
            id: "bad".into(),
            label: "Bad".into(),
            base: ThemeChoice::Dark,
            colors: ThemeOverrides {
                keyword: Some("nope".into()),
                ..Default::default()
            },
        });
        assert!(manifest.validate().iter().any(|error| error.contains("invalid color")));
    }
}
